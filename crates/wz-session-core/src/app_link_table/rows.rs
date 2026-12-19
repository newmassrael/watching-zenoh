// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of a transport's table: rows of the heap, for the links of a session that lent the
//! table none, and runs of rows a session lent, each laid in that session's storage beside the
//! queues of its links ([`super::LentQueues`]), so the links of a session that lends its rows take
//! nothing of the heap, the rows themselves included.
//!
//! A run is linked into the table by a head at the start of its storage. The table reaches a run
//! under its own lock alone, from the lend until the lender withdraws it, when a row still holding
//! a link the program has not closed moves to the heap: the link outlives the session's storage,
//! and the program still names it.
//!
//! A handle names its row's place ([`Place`]) below the count of links ever named, so the table
//! reaches a row by its handle at once, as zenoh-pico's transport holds its peer, rather than by a
//! walk of every row; a row a withdraw moved to the heap is the one found by the walk.

use alloc::vec::Vec;
use core::mem::{align_of, size_of};
use core::ptr::NonNull;

use super::{Lender, Link, LinkHandle, LinkQueueMemory, Row};

/// The bits of a handle below the count of links ever named: the place of its row.
const PLACE_BITS: u32 = 24;
/// The bits of a place that hold the row's index in its storage, below the storage's tag.
const INDEX_BITS: u32 = 16;
/// The tag of the heap's rows; a lent run's is 1 to 254 ([`tag_of`]).
const HEAP_TAG: u32 = 0;
/// The place no row is reached at: a tag no storage has. A row past the index's bits has it.
const NO_PLACE: u32 = (1 << PLACE_BITS) - 1;

/// The tag of `lender`'s run in a place. Two runs may share one: the row reached is checked to
/// hold the handle, and one that does not is looked for by the walk.
fn tag_of(lender: Lender) -> u32 {
    u32::try_from(lender.0.get() % 254).map_or(NO_PLACE >> INDEX_BITS, |tag| tag.saturating_add(1))
}

/// Where a row lies: its storage's tag (the heap's, or a lent run's) and its index there, as the
/// low bits of the handle of the link that takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place(u32);

impl Place {
    fn at(tag: u32, index: usize) -> Self {
        match u32::try_from(index) {
            Ok(index) if index < 1 << INDEX_BITS => Self((tag << INDEX_BITS) | index),
            _ => Self(NO_PLACE),
        }
    }

    /// The handle of the `count`th link named, whose row lies here: never 0 for a count from 1.
    pub(super) const fn name(self, count: u64) -> LinkHandle {
        (count << PLACE_BITS) | self.0 as LinkHandle
    }

    /// The place `handle` names: its storage's tag and its index there.
    const fn of(handle: LinkHandle) -> (u32, usize) {
        let place = (handle & ((1 << PLACE_BITS) - 1)) as u32;
        (
            place >> INDEX_BITS,
            (place & ((1 << INDEX_BITS) - 1)) as usize,
        )
    }
}

/// The head of a run of rows a session lent, at the start of the storage, its rows after it.
pub(super) struct Run {
    lender: Lender,
    len: usize,
    /// The run lent before this one, which the table reaches through this one.
    next: Option<NonNull<Run>>,
    /// The memory the run's links take their queues of as each takes its row, and give them back
    /// to when it is free again; `None` where the queues lie in the storage after the rows.
    memory: Option<&'static dyn LinkQueueMemory>,
}

impl Run {
    /// Where a run's rows start in its storage: past its head, on a row's alignment.
    pub(super) const ROWS_AT: usize = size_of::<Run>().next_multiple_of(align_of::<Row>());

    /// The first of `run`'s rows.
    ///
    /// # Safety
    /// `run` is the head of a run lent to a table, whose storage reaches its rows.
    const unsafe fn rows(run: NonNull<Run>) -> NonNull<Row> {
        // SAFETY: the storage of the run reaches `ROWS_AT` bytes past its head and its rows after.
        unsafe { run.cast::<u8>().add(Self::ROWS_AT).cast::<Row>() }
    }

    /// The rows of `run`.
    ///
    /// # Safety
    /// `run` is the head of a run linked into a table, every row of it written.
    unsafe fn slice(run: NonNull<Run>) -> *mut [Row] {
        // SAFETY: as this function states.
        let len = unsafe { run.as_ref() }.len;
        // SAFETY: as this function states.
        core::ptr::slice_from_raw_parts_mut(unsafe { Self::rows(run) }.as_ptr(), len)
    }
}

/// A walk of a table's rows: the heap's, then each lent run's, the latest first. One walk for
/// every method of the table, whether it reads the rows or writes them, so no method carries a
/// walk of its own.
struct Walk {
    /// The next row, of the `left` the walk has yet to hand out of the rows it is in.
    at: *mut Row,
    left: usize,
    /// The run the walk is in next.
    next: Option<NonNull<Run>>,
}

impl Walk {
    #[inline]
    fn next_row(&mut self) -> Option<NonNull<Row>> {
        while self.left == 0 {
            let run = self.next?;
            // SAFETY: a run linked into the table (`Rows::walk` begins at its first) is a head
            // written by `Rows::lend`, its storage, which reaches its rows, lent until its
            // withdraw unlinks it.
            let (rows, head) = unsafe { (Run::rows(run), run.as_ref()) };
            self.at = rows.as_ptr();
            self.left = head.len;
            self.next = head.next;
        }
        let row = NonNull::new(self.at);
        self.at = self.at.wrapping_add(1);
        self.left = self.left.saturating_sub(1);
        row
    }

    /// [`Self::next_row`] out of line, which every walk but the one to a handle's row takes.
    #[inline(never)]
    fn step(&mut self) -> Option<NonNull<Row>> {
        self.next_row()
    }
}

/// Every row of a table: the heap's, then each lent run's, the latest first.
pub(super) struct Rows {
    heap: Vec<Row>,
    lent: Option<NonNull<Run>>,
}

// SAFETY: the runs are the table's alone from the lend until the withdraw (`Rows::lend`), reached
// through it and moved with it, as the heap's rows are.
unsafe impl Send for Rows {}

impl Rows {
    pub(super) const fn new() -> Self {
        Self {
            heap: Vec::new(),
            lent: None,
        }
    }

    /// The heads of the runs from `first` on, the latest first.
    fn runs(first: Option<NonNull<Run>>) -> impl Iterator<Item = NonNull<Run>> {
        core::iter::successors(first, |run| {
            // SAFETY: a run linked into the table is a head written by `Rows::lend`, its storage
            // lent until its withdraw unlinks it.
            unsafe { run.as_ref() }.next
        })
    }

    /// The walk of every row, the heap's from `heap`, their first.
    fn walk(&self, heap: *mut Row) -> Walk {
        Walk {
            at: heap,
            left: self.heap.len(),
            next: self.lent,
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Row> {
        let mut walk = self.walk(self.heap.as_ptr().cast_mut());
        core::iter::from_fn(move || {
            // SAFETY: the row is the heap's or a linked run's, written by `Rows::lend`, and
            // `&self` reads it for as long as it is borrowed.
            walk.step().map(|row| unsafe { row.as_ref() })
        })
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Row> {
        let heap = self.heap.as_mut_ptr();
        let mut walk = self.walk(heap);
        core::iter::from_fn(move || {
            // SAFETY: the row is the heap's or a linked run's, written by `Rows::lend`; `&mut self`
            // is the one reach of it for as long as it is borrowed, and the walk hands it out once.
            walk.step().map(|mut row| unsafe { row.as_mut() })
        })
    }

    /// The row of `handle`; none for 0, which names no link. Out of line, as [`Self::find_mut`]
    /// is: nearly every call of the table begins with one of the two.
    #[inline(never)]
    pub(super) fn find(&self, handle: LinkHandle) -> Option<&Row> {
        let row = self.reach(self.heap.as_ptr().cast_mut(), handle)?;
        // SAFETY: as `Self::iter` states.
        Some(unsafe { row.as_ref() })
    }

    #[inline(never)]
    pub(super) fn find_mut(&mut self, handle: LinkHandle) -> Option<&mut Row> {
        let heap = self.heap.as_mut_ptr();
        let mut row = self.reach(heap, handle)?;
        // SAFETY: as `Self::iter_mut` states; the row is handed out once, for as long as `&mut self`
        // is borrowed.
        Some(unsafe { row.as_mut() })
    }

    /// The row of `handle`, the heap's rows from `heap`: at the place the handle names where the
    /// row there holds it, else by the walk (a row a withdraw moved to the heap, or two runs of one
    /// tag); none for 0.
    fn reach(&self, heap: *mut Row, handle: LinkHandle) -> Option<NonNull<Row>> {
        if handle == 0 {
            return None;
        }
        if let Some(row) = self.at_place(heap, handle) {
            return Some(row);
        }
        let mut walk = self.walk(heap);
        loop {
            let row = walk.next_row()?;
            // SAFETY: as `Self::iter` states.
            if unsafe { row.as_ref() }.handle == handle {
                return Some(row);
            }
        }
    }

    /// The row at the place `handle` names, where it holds `handle`.
    fn at_place(&self, heap: *mut Row, handle: LinkHandle) -> Option<NonNull<Row>> {
        let (tag, index) = Place::of(handle);
        let (rows, len) = if tag == HEAP_TAG {
            (heap, self.heap.len())
        } else {
            let run = Self::runs(self.lent).find(|run| {
                // SAFETY: a linked run's head, written by `Rows::lend`, its storage lent until its
                // withdraw unlinks it.
                tag_of(unsafe { run.as_ref() }.lender) == tag
            })?;
            // SAFETY: as above; the run's storage reaches its rows.
            unsafe { (Run::rows(run).as_ptr(), run.as_ref().len) }
        };
        if index >= len {
            return None;
        }
        // SAFETY: `index` is below the rows of the storage, which lie from `rows` on.
        let row = NonNull::new(unsafe { rows.add(index) })?;
        // SAFETY: as `Self::iter` states: the row is written.
        (unsafe { row.as_ref() }.handle == handle).then_some(row)
    }

    /// Every row, where it lies and the lender of the run it lies in (`None` for the heap's): the
    /// heap's, then each lent run's, the latest first, as [`Self::iter_mut`] walks them.
    pub(super) fn placed_mut(&mut self) -> impl Iterator<Item = (Place, Option<Lender>, &mut Row)> {
        let heap = self.heap.as_mut_ptr();
        let heap_rows = (0..self.heap.len()).map(move |index| {
            // SAFETY: `index` is below the heap's length; `&mut self` is the one reach of the rows
            // for as long as it is borrowed, and each index is handed out once.
            let row = unsafe { &mut *heap.add(index) };
            (Place::at(HEAP_TAG, index), None, row)
        });
        let lent_rows = Self::runs(self.lent).flat_map(|run| {
            // SAFETY: a linked run's head, written by `Rows::lend`, its storage lent until its
            // withdraw unlinks it, and reaching its rows.
            let (lender, len, rows) =
                unsafe { (run.as_ref().lender, run.as_ref().len, Run::rows(run)) };
            (0..len).map(move |index| {
                // SAFETY: `index` is below the run's length, each handed out once, as above.
                let row = unsafe { &mut *rows.as_ptr().add(index) };
                (Place::at(tag_of(lender), index), Some(lender), row)
            })
        });
        heap_rows.chain(lent_rows)
    }

    /// The free rows of the heap: no link holds them, and any link of no lender may take one.
    pub(super) fn heap_free(&self) -> usize {
        self.heap.iter().filter(|row| row.handle == 0).count()
    }

    /// A row of the heap, where it lies.
    pub(super) fn push(&mut self, row: Row) -> Option<(Place, &mut Row)> {
        let index = self.heap.len();
        self.heap.push(row);
        self.heap
            .last_mut()
            .map(|row| (Place::at(HEAP_TAG, index), row))
    }

    /// The memory the links of `lender`'s run take their queues of, where it gives each link its
    /// own; `None` where they lie in its storage, and for a lender with no run.
    pub(super) fn memory_of(&self, lender: Lender) -> Option<&'static dyn LinkQueueMemory> {
        Self::runs(self.lent).find_map(|run| {
            // SAFETY: a linked run's head, written by `Rows::lend`, its storage lent until its
            // withdraw unlinks it.
            let head = unsafe { run.as_ref() };
            (head.lender == lender).then_some(head.memory).flatten()
        })
    }

    /// The rows of every lent run, free and held alike.
    pub(super) fn lent_len(&self) -> usize {
        Self::runs(self.lent)
            // SAFETY: a linked run's head, written by `Rows::lend`, its storage lent until its
            // withdraw unlinks it.
            .map(|run| unsafe { run.as_ref() }.len)
            .sum()
    }

    /// The rows of the heap the table has room for before it must grow.
    pub(super) fn heap_room(&self) -> usize {
        self.heap.capacity()
    }

    /// Take room for `more` rows of the heap beside those it holds.
    pub(super) fn reserve_heap(&mut self, more: usize) {
        self.heap.reserve_exact(more);
    }

    /// Lay `len` rows of `lender`'s in the storage at `base`, the link of row `at` made by
    /// `link(at)`, after a head that links them into the table, whose links take their queues of
    /// `memory` where it is one. No row is laid for a `len` of 0.
    ///
    /// # Safety
    /// `base` is aligned to [`crate::bounded::ARENA_ALIGN`] and reaches `Run::ROWS_AT` bytes and
    /// `len` rows after them, valid for writes, and nothing but this table reaches them until
    /// [`Self::withdraw`] of `lender`.
    pub(super) unsafe fn lend(
        &mut self,
        base: NonNull<u8>,
        lender: Lender,
        len: usize,
        memory: Option<&'static dyn LinkQueueMemory>,
        mut link: impl FnMut(usize) -> Link,
    ) {
        if len == 0 {
            return;
        }
        let run = base.cast::<Run>();
        // SAFETY: as this function states, the storage reaches the run's rows.
        let rows = unsafe { Run::rows(run) };
        for at in 0..len {
            // SAFETY: row `at` is below `len`, inside the storage, aligned as `base` is past a
            // head rounded to a row's alignment.
            unsafe {
                rows.add(at).write(Row {
                    handle: 0,
                    link: link(at),
                });
            }
        }
        // SAFETY: the head lies at `base`, aligned and inside the storage.
        unsafe {
            run.write(Run {
                lender,
                len,
                next: self.lent,
                memory,
            });
        }
        self.lent = Some(run);
    }

    /// Unlink `lender`'s run, after which the table reaches nothing of its storage: a free row of
    /// it goes, and a row still holding a link moves to the heap, its link holding no storage
    /// (`Link::let_go_of_storage`), found by its handle through the walk from then on. Nothing for
    /// a lender with no run.
    pub(super) fn withdraw(&mut self, lender: Lender) {
        let mut slot = &mut self.lent;
        let run = loop {
            let Some(run) = *slot else {
                return;
            };
            // SAFETY: a linked run's head, written by `Rows::lend`, reached by this table alone.
            let head = unsafe { &mut *run.as_ptr() };
            if head.lender == lender {
                *slot = head.next;
                break run;
            }
            slot = &mut head.next;
        };
        // SAFETY: the run was linked until now, its head and rows written by `Rows::lend`.
        let (rows, len, memory) = unsafe {
            let head = run.as_ref();
            (Run::rows(run), head.len, head.memory)
        };
        for at in 0..len {
            // SAFETY: row `at` is below the run's length; each is read or dropped once, here,
            // and the run is unlinked, so nothing reaches it after.
            unsafe {
                let row = rows.add(at);
                if row.as_ref().handle == 0 {
                    row.drop_in_place();
                } else {
                    let mut moved = row.read();
                    match memory {
                        Some(memory) => moved.link.give_back_block(memory),
                        None => moved.link.let_go_of_storage(),
                    }
                    self.heap.push(moved);
                }
            }
        }
    }
}

impl Drop for Rows {
    /// The runs still lent when the table goes: their rows are dropped where they lie, which their
    /// storage still holds until their lenders withdraw them.
    fn drop(&mut self) {
        for run in Self::runs(self.lent) {
            // SAFETY: the run is linked, every row of it written, and the table, which goes, is
            // the one reach of it; a block a link took of the run's memory goes back first.
            unsafe {
                if let Some(memory) = run.as_ref().memory {
                    for row in &mut *Run::slice(run) {
                        row.link.give_back_block(memory);
                    }
                }
                core::ptr::drop_in_place(Run::slice(run));
            }
        }
    }
}
