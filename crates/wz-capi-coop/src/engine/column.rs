// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The subscribers whose callbacks share one machine, held as a column of the subscriber's row
//! (`SessionEngine::attach_column`): an advanced subscriber's ordering of its sources. Every entry
//! of the machine is walked under the session's lock: a sample of the row where the dispatch
//! reaches it, every other entry where it is handed to the subscriber (`SessionEngine::walk_column`).
//! What a walk hands on is held in the round as calls of the row, so it keeps one order with the
//! round's samples, and handed with no lock held by the column itself. What the round has no room
//! for is kept by the machine, the round told it is owed, and walked again before a link is read
//! (`Owing::Columns`). A build without the round runs its walks on one thread: what the machine
//! keeps of a walk is handed by the walk's caller as it lets go of the lock.

use core::cell::UnsafeCell;

use wz_capi_port::column::{Ask, Column, Staged};
#[cfg(wz_round)]
use wz_capi_port::column::{AskOn, ColumnOut};
#[cfg(wz_round)]
use wz_session_core::row_callback::RowCallback;
use wz_session_core::sample::EntityGlobalId;
#[cfg(wz_round)]
use wz_session_core::sink::SampleRef;

#[cfg(wz_round)]
use super::SubscriberCall;
use super::SubscriberRow;
#[cfg(wz_round)]
use crate::round::Round;

/// What a subscriber's callback is shown beside what it is handed: whether it sees each sample's
/// timestamp, and the subscriber's machine where its callbacks share one.
pub(crate) struct SubscriberShown {
    expose: bool,
    column: UnsafeCell<Option<Column>>,
}

// SAFETY: the column is written once, under the session's lock, before any record of it is staged
// (`SubscriberRow::attach`); it is read under that lock, or by the hand-out of a record staged
// after the write, which the round's seal and its delivery order after it.
unsafe impl Sync for SubscriberShown {}

impl SubscriberShown {
    /// A subscriber's, shown each sample's timestamp when `expose`, with no column yet.
    pub(crate) fn new(expose: bool) -> Self {
        Self {
            expose,
            column: UnsafeCell::new(None),
        }
    }

    /// Whether the callback sees each sample's timestamp.
    pub(crate) fn exposes(&self) -> bool {
        self.expose
    }
}

impl SubscriberRow {
    /// The machine the row holds as its column; none for a plain subscriber.
    pub(crate) fn column(&self) -> Option<Column> {
        // SAFETY: as `SubscriberShown`'s `Sync`.
        unsafe { *self.shown.column.get() }
    }

    /// Hold `column` as the row's machine.
    ///
    /// # Safety
    /// Under the session's lock, before any record of the column is staged.
    #[cfg(any(wz_round, not(feature = "threads")))]
    pub(crate) unsafe fn attach(&self, column: Column) {
        // SAFETY: the caller's: no call reads the column yet, and the lock is held.
        unsafe { *self.shown.column.get() = Some(column) };
    }
}

/// What a walk of a column stages, held in the round as calls of the column's row, each one taken
/// only while every one before it was: the first the round refuses leaves it and every one after
/// it to the machine, and the round is owed.
#[cfg(wz_round)]
pub(super) struct RoundStaged<'a, 's> {
    round: &'a Round,
    row: &'a SubscriberRow,
    /// The sample the walk hands, lent for the walk: none off a dispatch.
    entry: Option<&'a SampleRef<'s>>,
    /// Whether something staged was left to the machine.
    pub(super) owed: bool,
}

#[cfg(wz_round)]
impl<'a, 's> RoundStaged<'a, 's> {
    /// A walk of `row`'s column, its records held in `round`, handing `entry` when it has one.
    pub(super) fn new(
        round: &'a Round,
        row: &'a SubscriberRow,
        entry: Option<&'a SampleRef<'s>>,
    ) -> Self {
        Self {
            round,
            row,
            entry,
            owed: false,
        }
    }

    /// A call of the row, begun for one record.
    fn call(&self) -> Option<SubscriberCall> {
        RowCallback::begin(self.row).map(SubscriberCall::new)
    }

    /// Hold `out` in the round, unless something before it was left to the machine.
    fn offer(&mut self, out: ColumnOut) -> bool {
        if self.owed {
            return false;
        }
        let Some(call) = self.call() else {
            self.owed = true;
            return false;
        };
        // SAFETY: a column is walked under the session's lock, which the round's writer holds.
        let taken = unsafe { self.round.offer_column(call, out) };
        self.owed = !taken;
        taken
    }
}

#[cfg(wz_round)]
impl Staged for RoundStaged<'_, '_> {
    fn hand_entry(&mut self) -> bool {
        if self.owed {
            return false;
        }
        let Some(sample) = self.entry.take() else {
            return false;
        };
        let Some(call) = self.call() else {
            return false;
        };
        // SAFETY: as `Self::offer`'s; the entry is the first and only record of its own fan-out
        // this walk writes, so it is written whole.
        unsafe { self.round.offer_sample_ref(call, sample, true) };
        true
    }

    fn hand_held(&mut self, at: usize) -> bool {
        self.offer(ColumnOut::Held(at))
    }

    fn tell_miss(&mut self, source: EntityGlobalId, nb: u32) -> bool {
        self.offer(ColumnOut::Miss { source, nb })
    }

    fn ask(&mut self, ask: Ask) -> bool {
        // The entry's key is lent for the walk alone: the machine keeps it for a later round.
        if matches!(ask.on, AskOn::Entry) {
            self.owed = true;
            return false;
        }
        self.offer(ColumnOut::Ask(ask))
    }
}

/// What a walk stages where the build keeps no round: all of it left to the machine, which the
/// walk's caller has hand on, on the walk's one thread, as it lets go of the lock.
#[cfg(not(wz_round))]
pub(super) struct KeepStaged;

#[cfg(not(wz_round))]
impl Staged for KeepStaged {
    fn hand_entry(&mut self) -> bool {
        false
    }

    fn hand_held(&mut self, _at: usize) -> bool {
        false
    }

    fn tell_miss(&mut self, _source: EntityGlobalId, _nb: u32) -> bool {
        false
    }

    fn ask(&mut self, _ask: Ask) -> bool {
        false
    }
}
