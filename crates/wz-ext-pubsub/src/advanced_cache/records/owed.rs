// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a cache owes the queries whose links had no room for the whole of their answers, each in a block
//! of its arena, linked from the head of the queue's own block: no sample is copied, and a cache that owes
//! nothing keeps nothing for it.
//!
//! A block of these is none of a queue's samples, so it stays where it is as those are moved together
//! ([`super::draw_in`]), and no put lets go of it.

use core::mem::{align_of, needs_drop, size_of};
use core::num::NonZeroU32;

use wz_heap::tlsf::GRANULE;
use wz_session_core::query_sink::QueryRow;

use super::super::{AnswerLeft, Asked, Span, TimeFilter};
use super::{at, give, join_free, set_next, take, CacheTable, Chain, Effort, RecordQueue};

/// What every such block starts with past its arena's head, whatever its query asked.
#[repr(C)]
struct Head {
    row: QueryRow,
    span: Span,
    /// The query's link may have room since the cache was refused it last.
    ready: bool,
}

#[repr(C)]
struct Owed<F: TimeFilter> {
    head: Head,
    asked: Asked<F>,
}

/// Where the block `id` names keeps what it owes.
fn head_at(table: &CacheTable, id: NonZeroU32) -> *mut Head {
    // SAFETY: a block taken for an `Owed` is longer than its arena's head by one.
    unsafe { at(table.area(), id).cast::<u8>().add(GRANULE) }
        .cast()
        .as_ptr()
}

impl RecordQueue {
    /// Keep `left` for the query `row` names; `false`, keeping nothing, where `table` has no block free
    /// for it.
    pub(in crate::advanced_cache) fn owe<F: TimeFilter>(
        &self,
        table: &mut CacheTable,
        row: QueryRow,
        left: AnswerLeft<F>,
    ) -> bool {
        const {
            assert!(align_of::<Owed<F>>() <= GRANULE && !needs_drop::<Owed<F>>());
        }
        let bytes = GRANULE + size_of::<Owed<F>>();
        let mut effort = Effort::of(bytes);
        let id = loop {
            if let Some((id, _)) = take(table, bytes) {
                break id;
            }
            if !join_free(table, bytes, &mut effort) {
                return false;
            }
        };
        let owed = Owed {
            head: Head {
                row,
                span: left.span,
                ready: false,
            },
            asked: left.asked,
        };
        // SAFETY: the block just taken, as long as this past its arena's head and aligned for it.
        unsafe { head_at(table, id).cast::<Owed<F>>().write(owed) };
        let area = table.area();
        set_next(area, id, Chain::next(area, self.queue));
        set_next(area, self.queue, Some(id));
        true
    }

    /// Call `each` with every block the queue owes by, what it starts with and the block before it, the
    /// queue's own before the first, until it answers.
    fn find_owed<R>(
        &self,
        table: &CacheTable,
        mut each: impl FnMut(NonZeroU32, &mut Head, NonZeroU32) -> Option<R>,
    ) -> Option<R> {
        let mut before = self.queue;
        while let Some(id) = Chain::next(table.area(), before) {
            // SAFETY: written as the block was linked, and reached by the arena's one holder, as here,
            // for this step alone.
            let head = unsafe { &mut *head_at(table, id) };
            if let Some(found) = each(id, head, before) {
                return Some(found);
            }
            before = id;
        }
        None
    }

    /// The block the queue owes the query `row` names by.
    pub(crate) fn owed_to(&self, table: &CacheTable, row: QueryRow) -> Option<NonZeroU32> {
        self.find_owed(table, |id, head, _| (head.row == row).then_some(id))
    }

    /// What the query of the block `id` asked, and what is left of its answer.
    ///
    /// # Safety
    /// `id` was answered by [`Self::owed_to`], and the block written for an `F`.
    pub(in crate::advanced_cache) unsafe fn left_in<'t, F: TimeFilter>(
        &self,
        table: &'t CacheTable,
        id: NonZeroU32,
    ) -> (&'t Asked<F>, Span) {
        // SAFETY: the caller's; nothing writes the block while the arena is borrowed.
        let owed = unsafe { &*head_at(table, id).cast::<Owed<F>>() };
        (&owed.asked, owed.head.span)
    }

    /// Leave the answer of the block `id`, which the queue owes by, at `span`.
    pub(in crate::advanced_cache) fn leave_at(
        &self,
        table: &mut CacheTable,
        id: NonZeroU32,
        span: Span,
    ) {
        // SAFETY: as `Self::find_owed`'s.
        unsafe { (*head_at(table, id)).span = span };
    }

    /// Let go of what the queue owes the query `row` names: whether it owed any.
    pub(crate) fn owes_no_more(&self, table: &mut CacheTable, row: QueryRow) -> bool {
        let found = self.find_owed(table, |id, head, before| {
            (head.row == row).then_some((id, before))
        });
        let Some((id, before)) = found else {
            return false;
        };
        let area = table.area();
        set_next(area, before, Chain::next(area, id));
        // SAFETY: a block taken for this, unlinked above and read no more.
        unsafe { give(table, id) };
        true
    }

    /// Take the readiness of a query that is ready, and the query; with `came` room came for one of those
    /// the queue owes, whichever, so each is ready.
    pub(crate) fn next_ready(&self, table: &mut CacheTable, came: bool) -> Option<QueryRow> {
        if came {
            self.find_owed(table, |_, head, _| {
                head.ready = true;
                None::<()>
            });
        }
        self.find_owed(table, |_, head, _| {
            core::mem::take(&mut head.ready).then_some(head.row)
        })
    }

    /// Let go of what the queue owes one query, and answer it.
    pub(crate) fn owed_at_end(&self, table: &mut CacheTable) -> Option<QueryRow> {
        let row = self.find_owed(table, |_, head, _| Some(head.row))?;
        self.owes_no_more(table, row);
        Some(row)
    }

    /// The queue's oldest sample was let go of: what is left of each answer lies one place nearer the
    /// oldest, and loses the sample where it was not sent yet.
    pub(super) fn owes_one_less(&self, table: &mut CacheTable) {
        self.find_owed(table, |_, head, _| {
            head.span.next = head.span.next.saturating_sub(1);
            head.span.end = head.span.end.saturating_sub(1);
            None::<()>
        });
    }
}

#[cfg(test)]
mod tests;
