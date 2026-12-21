// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of a transport's table: rows of the heap, for the links of a session that lent the
//! table none, and runs of rows a session lent, each laid in that session's storage beside the
//! queues of its links ([`super::LentQueues`]), so the links of a session that lends its rows take
//! nothing of the heap, the rows themselves included.
//!
//! A run is linked into the table by a head at the start of its storage, which keeps what the
//! storage stands by ([`RunKeep`]). The table reaches a run under its own lock alone, from the
//! lend until the last of its links is done after its lender withdrew it: a link the program has
//! not closed keeps its row, and the storage, until the program closes it. The run then retires,
//! and what it kept is given back after the lock ([`Retired`]): the last count of a session's
//! storage may give it back to a memory that calls into the program.
//!
//! A handle names its row's place ([`Place`]) below the count of links ever named, so the table
//! reaches a row by its handle at once, as zenoh-pico's transport holds its peer, rather than by a
//! walk of every row. Each linked run has a tag no other linked run has, its lender's name
//! ([`Lender`]), so a place names one row.

use alloc::vec::Vec;
use core::mem::{align_of, size_of};
use core::ptr::NonNull;

use core::num::NonZeroU8;

use super::{KeepsStorage, Lender, Link, LinkHandle, LinkQueueMemory, Row};
use crate::atomic::{AtomicU32, Ordering};

/// The bits of a handle below the count of links ever named: the place of its row.
const PLACE_BITS: u32 = 24;
/// The bits of a place that hold the row's index in its storage, below the storage's tag.
const INDEX_BITS: u32 = 16;
/// The tag of the heap's rows; a linked run's is one of 1 to [`RUN_TAGS`] no other linked run has
/// ([`Rows::free_tag`]).
const HEAP_TAG: u32 = 0;
/// The tags a run may take: as many runs are linked at once at most.
const RUN_TAGS: u8 = 254;
/// The place no row is reached at: a tag no storage has. A row past the index's bits has it.
const NO_PLACE: u32 = (1 << PLACE_BITS) - 1;

/// Where a row lies: its storage's tag (the heap's, or a lent run's) and its index there, as the
/// low bits of the handle of the link that takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place(u32);

impl Place {
    pub(super) fn at(tag: u32, index: usize) -> Self {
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

/// Which rows of one run may have something to read: input, a link accepted, the answer to an
/// open or the end. A bit is a state of its row and not an event: a program's call that brings the
/// row something raises it, and the read that leaves the row with nothing more lowers it
/// ([`Mark`]), so it stands for as long as there is something to read, whoever reads and however
/// little each read takes. Both are made under the table's lock, so a bit is never lowered over
/// what came beside the read; only the look at it ([`Self::marked`]) is made with no lock. A bit
/// raised with nothing to read (by room alone) costs one read, which lowers it.
///
/// The word has a bit for each of 32 rows. A run of more has no word ([`Run::ready_word`]): a bit
/// rows shared could not be lowered by the read of one, so the table is asked for each of them at
/// every look. The heap's rows have one word ([`Rows`]), whose bits are its first 32 rows': a row
/// past them has none, and the table is asked for it.
pub(crate) struct ReadyWord(AtomicU32);

/// Which word marks the row of a link's handle ([`ReadyWord::marked_in`]).
pub(crate) enum MarkedIn {
    /// The word of the table's rows of the heap.
    Heap,
    /// The word of the run the row lies in, where that run has one.
    Run,
    /// None: a row of the heap past its word's bits.
    Table,
}

impl ReadyWord {
    pub(crate) const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    /// The bit of the row of `handle` in its word.
    fn bit_of(handle: LinkHandle) -> u32 {
        // A run with a word has no row past its bits, and a row of the heap past them no word
        // (`Rows::heap_word`), so no shift wraps.
        1u32.wrapping_shl(Place::of(handle).1 as u32)
    }

    /// Whether the row of `handle` may have something to read, its word this one. One found
    /// marked shows what was written before the mark.
    pub(crate) fn marked(&self, handle: LinkHandle) -> bool {
        self.0.load(Ordering::Acquire) & Self::bit_of(handle) != 0
    }

    /// Which word marks the row of `handle`.
    pub(crate) fn marked_in(handle: LinkHandle) -> MarkedIn {
        match Place::of(handle) {
            (HEAP_TAG, index) if index < u32::BITS as usize => MarkedIn::Heap,
            (HEAP_TAG, _) => MarkedIn::Table,
            _ => MarkedIn::Run,
        }
    }
}

/// Where a row is marked as having something to read: its word, its run's or the heap's, and the
/// row's bit there. A row of the heap past the heap's word's bits, or of a run of more rows than a
/// word has bits, has no word: the table is asked for it.
#[derive(Clone, Copy)]
pub(super) struct Mark {
    word: Option<NonNull<ReadyWord>>,
    bit: u32,
}

impl Mark {
    /// The row of `handle` in the run whose word is `word`.
    pub(super) fn of(word: Option<NonNull<ReadyWord>>, handle: LinkHandle) -> Self {
        Self {
            word,
            bit: ReadyWord::bit_of(handle),
        }
    }

    /// The row may have something to read, after what came is written in it.
    pub(super) fn raise(self) {
        if let Some(word) = self.word() {
            word.0.fetch_or(self.bit, Ordering::Release);
        }
    }

    /// The row was seen with nothing to read, in the hold of the table that saw it so. The order is
    /// the least: a look that finds the bit lowered reads nothing by it.
    pub(super) fn lower(self) {
        if let Some(word) = self.word() {
            word.0.fetch_and(!self.bit, Ordering::Relaxed);
        }
    }

    fn word(&self) -> Option<&ReadyWord> {
        // SAFETY: a mark is made of a linked run under the table's lock and used within the call
        // that made it, while the run stays linked; the word is atomic, so a reach of it beside
        // the table's is sound.
        self.word.map(|word| unsafe { word.as_ref() })
    }
}

/// What a run's storage stands by ([`KeepsStorage`]), its type let go of: the word it was handed
/// over as, kept in the run's head, and the body that gives it back, which the table keeps once
/// for every run, as one engine lends them all.
pub(crate) struct RunKeep {
    word: NonNull<()>,
    let_go: unsafe fn(NonNull<()>),
}

impl RunKeep {
    /// `keep`, handed over to a run: `None` for one that keeps nothing.
    pub(crate) fn of<K: KeepsStorage>(keep: K) -> Option<Self> {
        /// Give back the `K` handed over as `word`.
        ///
        /// # Safety
        /// `word` is what `K::into_word` made, given back once.
        unsafe fn let_go<K: KeepsStorage>(word: NonNull<()>) {
            // SAFETY: as this function states.
            unsafe { K::let_go(word) }
        }
        Some(Self {
            word: keep.into_word()?,
            let_go: let_go::<K>,
        })
    }
}

/// The head of a run of rows a session lent, at the start of the storage, its rows after it.
pub(super) struct Run {
    /// Its rows, each of an index a place holds ([`INDEX_BITS`]).
    len: u16,
    /// The tag of its rows' places, no other linked run's: its lender's name.
    tag: u8,
    /// Whether its lender withdrew it: no link takes a row of it again, and it retires once its
    /// last link is done.
    withdrawn: bool,
    /// The rows of the run whose link had something come since its lender last took them. It lies
    /// in the head's bytes the fields above leave over, so it takes no memory of its own.
    ready: ReadyWord,
    /// The run lent before this one, which the table reaches through this one; on a retired run,
    /// the one retired before it.
    next: Option<NonNull<Run>>,
    /// The memory the run's links take their queues of as each takes its row, and give them back
    /// to when it is free again; `None` where the queues lie in the storage after the rows.
    memory: Option<&'static dyn LinkQueueMemory>,
    /// What the storage stands by, as its word ([`RunKeep`]), given back once the run retires;
    /// `None` for storage its lender keeps itself.
    keep: Option<NonNull<()>>,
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

    /// The ready word in `run`'s head, reached with no reference to the head: the table writes the
    /// head's other fields under its lock while a lender reads the word with none. `None` for a run
    /// of more rows than the word has bits ([`ReadyWord`]).
    ///
    /// # Safety
    /// `run` is the head of a run linked into a table.
    unsafe fn ready_word(run: NonNull<Run>) -> Option<NonNull<ReadyWord>> {
        // SAFETY: fields of the head `run` points to, as this function states, the length written
        // once as the run was linked; no reference to the head is made.
        unsafe {
            ((*run.as_ptr()).len <= u32::BITS as u16)
                .then(|| NonNull::new_unchecked(core::ptr::addr_of_mut!((*run.as_ptr()).ready)))
        }
    }

    /// The rows of `run`.
    ///
    /// # Safety
    /// `run` is the head of a run linked into a table, every row of it written.
    unsafe fn slice(run: NonNull<Run>) -> *mut [Row] {
        // SAFETY: as this function states.
        let len = usize::from(unsafe { run.as_ref() }.len);
        // SAFETY: as this function states.
        core::ptr::slice_from_raw_parts_mut(unsafe { Self::rows(run) }.as_ptr(), len)
    }

    /// The head of `run` and its rows, apart.
    ///
    /// # Safety
    /// `run` is the head of a run linked into a table, every row of it written, and the caller its
    /// one reach for as long as it holds either.
    unsafe fn parts<'a>(run: NonNull<Run>) -> (&'a mut Run, &'a mut [Row]) {
        // The rows first: finding them reads the head's length, and that read would end a
        // reference to the head made before it.
        // SAFETY: as this function states; the rows lie past the head, apart from it.
        let rows = unsafe { &mut *Self::slice(run) };
        // SAFETY: as this function states.
        (unsafe { &mut *run.as_ptr() }, rows)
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
    /// The run of the rows it hands out now, `None` while it is in the heap's.
    run: Option<NonNull<Run>>,
}

impl Walk {
    /// The next row.
    #[inline]
    fn step(&mut self) -> Option<NonNull<Row>> {
        while self.left == 0 {
            let run = self.next?;
            // SAFETY: a run linked into the table (`Rows::walk` begins at its first) is a head
            // written by `Rows::lend`, its storage, which reaches its rows, kept until
            // the run retires.
            let (rows, head) = unsafe { (Run::rows(run), run.as_ref()) };
            self.at = rows.as_ptr();
            self.left = usize::from(head.len);
            self.next = head.next;
            self.run = Some(run);
        }
        let row = NonNull::new(self.at);
        self.at = self.at.wrapping_add(1);
        self.left = self.left.saturating_sub(1);
        row
    }
}

/// Every row of a table: the heap's, then each lent run's, the latest first.
pub(super) struct Rows {
    heap: Vec<Row>,
    lent: Option<NonNull<Run>>,
    /// The runs retired since the last [`Self::take_retired`], whose rows are gone and whose keeps
    /// are still to be given back: a run that keeps nothing is in none, as its lender may let go of
    /// the storage its head lies in once it retires.
    retired: Option<NonNull<Run>>,
    /// What gives back the keep of every run ([`RunKeep`]), as the first lend that kept one
    /// stated it.
    let_go: Option<unsafe fn(NonNull<()>)>,
    /// The word the heap's rows are marked in, as a run's word holds its rows' ([`Run`]): the
    /// first [`u32::BITS`] rows' alone ([`Self::heap_word`]). It lies outside the table, in its
    /// transport's words ([`Self::mark_heap_in`]): every hold reaches the table as its one reach,
    /// and a look reads the word with none, so a word in the table's bytes would be read through a
    /// reach the next hold ended. `None` for a table no transport holds, whose heap rows no look
    /// reads with no hold.
    heap_ready: Option<NonNull<ReadyWord>>,
}

// SAFETY: the runs are the table's alone from the lend until they retire (`Rows::lend`), reached
// through it and moved with it, as the heap's rows are; a keep may be given back on any thread
// (`KeepsStorage`); the heap's word is atomic, and any thread may mark in it.
unsafe impl Send for Rows {}

/// Runs a table retired ([`Rows::take_retired`]), whose keeps are given back as this drops, with
/// no lock of the table held.
#[must_use = "what the runs kept is given back as this drops, after the table's lock"]
pub struct Retired {
    first: Option<NonNull<Run>>,
    let_go: Option<unsafe fn(NonNull<()>)>,
}

impl Retired {
    /// Give back what each of the runs from `first` kept, by `let_go`.
    fn let_go_from(first: Option<NonNull<Run>>, let_go: Option<unsafe fn(NonNull<()>)>) {
        let mut next = first;
        while let Some(run) = next {
            // SAFETY: a run off the table, its rows dropped, reached by this alone; its next and
            // its keep are read out before the keep goes, which may give back the storage the
            // head lies in.
            let keep = unsafe {
                let head = &mut *run.as_ptr();
                next = head.next;
                head.keep.take()
            };
            if let (Some(word), Some(let_go)) = (keep, let_go) {
                // SAFETY: the word a lend kept of the engine whose body `let_go` is
                // (`RunKeep::of`), given back once, here.
                unsafe { let_go(word) };
            }
        }
    }
}

impl Drop for Retired {
    fn drop(&mut self) {
        Self::let_go_from(self.first.take(), self.let_go);
    }
}

impl Rows {
    pub(super) const fn new() -> Self {
        Self {
            heap: Vec::new(),
            lent: None,
            retired: None,
            let_go: None,
            heap_ready: None,
        }
    }

    /// Mark the heap's rows in `word`, which stands for as long as the table is reached through it.
    pub(super) fn mark_heap_in(&mut self, word: NonNull<ReadyWord>) {
        self.heap_ready = Some(word);
    }

    /// The word of the heap's rows, where the row of `handle`, one of the heap, has a bit in it.
    fn heap_word(&self, handle: LinkHandle) -> Option<NonNull<ReadyWord>> {
        self.heap_ready
            .filter(|_| matches!(ReadyWord::marked_in(handle), MarkedIn::Heap))
    }

    /// The word the row of `handle` is marked in, the rows of `lender`'s run or, for `None`, the
    /// heap's.
    pub(super) fn word_of(
        &self,
        lender: Option<Lender>,
        handle: LinkHandle,
    ) -> Option<NonNull<ReadyWord>> {
        match lender {
            Some(lender) => self.ready_of(lender),
            None => self.heap_word(handle),
        }
    }

    /// The heads of the runs from `first` on, the latest first.
    fn runs(first: Option<NonNull<Run>>) -> impl Iterator<Item = NonNull<Run>> {
        core::iter::successors(first, |run| {
            // SAFETY: a run linked into the table is a head written by `Rows::lend`, its storage
            // kept until the run retires.
            unsafe { run.as_ref() }.next
        })
    }

    /// The walk of every row, the heap's from `heap`, their first.
    fn walk(&self, heap: *mut Row) -> Walk {
        Walk {
            at: heap,
            left: self.heap.len(),
            next: self.lent,
            run: None,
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

    /// [`Self::iter_mut`], each row with its word where it has one, its run's or the heap's, whose
    /// bit of the row's [`Mark`] its handle names.
    pub(super) fn iter_marked_mut(
        &mut self,
    ) -> impl Iterator<Item = (&mut Row, Option<NonNull<ReadyWord>>)> {
        let heap_ready = self.heap_ready;
        let heap = self.heap.as_mut_ptr();
        let mut walk = self.walk(heap);
        core::iter::from_fn(move || {
            let row = walk.step()?;
            let word = match walk.run {
                // SAFETY: the walk is in a linked run's rows (`Walk::step`).
                Some(run) => unsafe { Run::ready_word(run) },
                // SAFETY: as `Self::iter` states: the row is written.
                None => heap_ready.filter(|_| {
                    matches!(
                        ReadyWord::marked_in(unsafe { row.as_ref() }.handle),
                        MarkedIn::Heap
                    )
                }),
            };
            // SAFETY: as `Self::iter_mut` states.
            Some((unsafe { &mut *row.as_ptr() }, word))
        })
    }

    /// The row of `handle`; none for 0, which names no link. In line, as [`Self::find_mut`] is:
    /// nearly every call of the table begins with one of the two, so the call is the cost.
    #[inline]
    pub(super) fn find(&self, handle: LinkHandle) -> Option<&Row> {
        let (row, _) = self.reach(self.heap.as_ptr().cast_mut(), handle)?;
        // SAFETY: as `Self::iter` states.
        Some(unsafe { row.as_ref() })
    }

    #[inline]
    pub(super) fn find_mut(&mut self, handle: LinkHandle) -> Option<&mut Row> {
        self.find_marked(handle).map(|(row, _)| row)
    }

    /// [`Self::find_mut`] with where the row's coming is marked ([`Mark`]), found by the one
    /// reach.
    pub(super) fn find_marked(&mut self, handle: LinkHandle) -> Option<(&mut Row, Mark)> {
        let heap = self.heap.as_mut_ptr();
        let (mut row, run) = self.reach(heap, handle)?;
        let word = match run {
            // SAFETY: the run the row was reached in is linked.
            Some(run) => unsafe { Run::ready_word(run) },
            None => self.heap_word(handle),
        };
        let mark = Mark::of(word, handle);
        // SAFETY: as `Self::iter_mut` states; the row is handed out once, for as long as `&mut self`
        // is borrowed.
        Some((unsafe { row.as_mut() }, mark))
    }

    /// The ready word of `lender`'s run, where it has one, while it is linked: it stays where it is
    /// until the run retires, which it does only after its lender withdrew it.
    pub(super) fn ready_of(&self, lender: Lender) -> Option<NonNull<ReadyWord>> {
        // SAFETY: a linked run's head.
        self.run_of(lender)
            .and_then(|run| unsafe { Run::ready_word(run) })
    }

    /// The row of `handle`, the heap's rows from `heap`: the row at the place the handle names
    /// where it holds the handle. A row never moves, and a run's tag is no other linked run's, so
    /// nothing else is looked at. None for 0.
    /// The run it lies in comes with it, `None` for the heap's.
    fn reach(
        &self,
        heap: *mut Row,
        handle: LinkHandle,
    ) -> Option<(NonNull<Row>, Option<NonNull<Run>>)> {
        if handle == 0 {
            return None;
        }
        let (tag, index) = Place::of(handle);
        let (rows, len, run) = if tag == HEAP_TAG {
            (heap, self.heap.len(), None)
        } else {
            let run = Self::runs(self.lent).find(|run| {
                // SAFETY: a linked run's head, written by `Rows::lend`, its storage kept until the
                // run retires.
                u32::from(unsafe { run.as_ref() }.tag) == tag
            })?;
            // SAFETY: as above; the run's storage reaches its rows.
            unsafe {
                (
                    Run::rows(run).as_ptr(),
                    usize::from(run.as_ref().len),
                    Some(run),
                )
            }
        };
        if index >= len {
            return None;
        }
        // SAFETY: `index` is below the rows of the storage, which lie from `rows` on.
        let row = NonNull::new(unsafe { rows.add(index) })?;
        // SAFETY: as `Self::iter` states: the row is written.
        (unsafe { row.as_ref() }.handle == handle).then_some((row, run))
    }

    /// The run `lender` lent, while it is linked.
    fn run_of(&self, lender: Lender) -> Option<NonNull<Run>> {
        Self::runs(self.lent).find(|run| {
            // SAFETY: a linked run's head, written by `Rows::lend`, its storage kept until the run
            // retires.
            unsafe { run.as_ref() }.tag == lender.0.get()
        })
    }

    /// The rows `lender` lent (the heap's for `None`) and the tag that names their place in a
    /// handle (`Place::at`): `None` for a lender whose run is not linked or withdrawn. A row of a
    /// link lies in its lender's rows alone, so a new link's row is looked for there and nowhere
    /// else.
    pub(super) fn region_mut(&mut self, lender: Option<Lender>) -> Option<(u32, &mut [Row])> {
        let Some(lender) = lender else {
            return Some((HEAP_TAG, self.heap.as_mut_slice()));
        };
        let run = self.run_of(lender).filter(|run| {
            // SAFETY: a linked run's head, written by `Rows::lend`.
            !unsafe { run.as_ref() }.withdrawn
        })?;
        // SAFETY: as above; the run's storage reaches its `len` written rows, and `&mut self` is
        // the one reach of them for as long as the slice is borrowed.
        let (rows, len, tag) = unsafe {
            let head = run.as_ref();
            (Run::rows(run).as_ptr(), usize::from(head.len), head.tag)
        };
        // SAFETY: as above.
        let rows = unsafe { core::slice::from_raw_parts_mut(rows, len) };
        Some((u32::from(tag), rows))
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
        let run = self.run_of(lender)?;
        // SAFETY: a linked run's head, written by `Rows::lend`.
        unsafe { run.as_ref() }.memory
    }

    /// The rows of every lent run, free and held alike.
    pub(super) fn lent_len(&self) -> usize {
        Self::runs(self.lent)
            // SAFETY: a linked run's head, written by `Rows::lend`, its storage kept until
            // the run retires.
            .map(|run| usize::from(unsafe { run.as_ref() }.len))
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

    /// Lay `len` rows in the storage at `base`, the link of row `at` made by `link(at)`, after a
    /// head that links them into the table and keeps what `keep` hands it, whose links take their
    /// queues of `memory` where it is one: the lender the rows are lent by, the run's tag. No row
    /// is laid, and `keep` is not asked, for a `len` of 0, nor while every tag is a linked run's
    /// ([`RUN_TAGS`]). Rows past what a place's index holds are not laid.
    ///
    /// # Safety
    /// `base` is aligned to [`crate::bounded::ARENA_ALIGN`] and reaches `Run::ROWS_AT` bytes and
    /// `len` rows after them, valid for writes, and nothing but this table reaches them until the
    /// run retires after [`Self::withdraw`] of its lender, while what `keep` hands over stands.
    pub(super) unsafe fn lend(
        &mut self,
        base: NonNull<u8>,
        len: usize,
        memory: Option<&'static dyn LinkQueueMemory>,
        keep: impl FnOnce() -> Option<RunKeep>,
        mut link: impl FnMut(usize) -> Link,
    ) -> Option<Lender> {
        let len = u16::try_from(len).unwrap_or(u16::MAX);
        let tag = self.free_tag().filter(|_| len != 0)?;
        let run = base.cast::<Run>();
        // SAFETY: as this function states, the storage reaches the run's rows.
        let rows = unsafe { Run::rows(run) };
        for at in 0..usize::from(len) {
            // SAFETY: row `at` is below `len`, inside the storage, aligned as `base` is past a
            // head rounded to a row's alignment.
            unsafe {
                rows.add(at).write(Row {
                    handle: 0,
                    link: link(at),
                });
            }
        }
        let keep = keep().map(|keep| {
            self.let_go = Some(keep.let_go);
            keep.word
        });
        // SAFETY: the head lies at `base`, aligned and inside the storage.
        unsafe {
            run.write(Run {
                len,
                tag: tag.get(),
                withdrawn: false,
                ready: ReadyWord::new(),
                next: self.lent,
                memory,
                keep,
            });
        }
        self.lent = Some(run);
        Some(Lender(tag))
    }

    /// The first tag no linked run has, so a place names one run's row. None while every tag is
    /// taken.
    fn free_tag(&self) -> Option<NonZeroU8> {
        (1..=RUN_TAGS).filter_map(NonZeroU8::new).find(|tag| {
            Self::runs(self.lent).all(|run| {
                // SAFETY: a linked run's head, written by `Rows::lend`, its storage kept until the
                // run retires.
                unsafe { run.as_ref() }.tag != tag.get()
            })
        })
    }

    /// `lender`'s run is withdrawn: no link takes a row of it again, and a link still in one
    /// keeps it, and the storage, until it is done ([`Self::retire_if_done`]). Nothing for a
    /// lender with no run.
    pub(super) fn withdraw(&mut self, lender: Lender) {
        if let Some(run) = self.run_of(lender) {
            // SAFETY: a linked run's head, written by `Rows::lend`, reached by this table alone.
            unsafe { (*run.as_ptr()).withdrawn = true };
        }
    }

    /// Retire `lender`'s run once it is withdrawn and no link holds a row of it: each row, handed
    /// to `gone` first, is dropped where it lies, a block a link took of the run's memory given
    /// back, and the run leaves the table, its keep given back by the next [`Self::take_retired`];
    /// a run that keeps nothing is reached no more. Whether it retired.
    pub(super) fn retire_if_done(&mut self, lender: Lender, mut gone: impl FnMut(&Row)) -> bool {
        let mut slot = &mut self.lent;
        let run = loop {
            let Some(run) = *slot else {
                return false;
            };
            // SAFETY: a linked run's head, written by `Rows::lend`, reached by this table alone.
            let head = unsafe { &mut *run.as_ptr() };
            if head.tag == lender.0.get() {
                break run;
            }
            slot = &mut head.next;
        };
        // SAFETY: the run is linked, every row of it written, and `&mut self` its one reach.
        let (head, rows) = unsafe { Run::parts(run) };
        if !head.withdrawn || rows.iter().any(|row| row.handle != 0) {
            return false;
        }
        *slot = head.next;
        for row in rows.iter_mut() {
            gone(row);
            if let Some(memory) = head.memory {
                row.link.give_back_block(memory);
            }
        }
        // SAFETY: the rows are written, and the run is unlinked, so nothing reaches them after.
        unsafe { core::ptr::drop_in_place(rows) };
        if head.keep.is_some() {
            head.next = self.retired;
            self.retired = Some(run);
        }
        true
    }

    /// The runs retired since the last take, whose keeps go back as what this answers drops.
    pub(super) fn take_retired(&mut self) -> Retired {
        Retired {
            first: self.retired.take(),
            let_go: self.let_go,
        }
    }

    /// How many runs the table lists as retired and not yet taken.
    #[cfg(test)]
    pub(super) fn retired_runs(&self) -> usize {
        Self::runs(self.retired).count()
    }
}

impl Drop for Rows {
    /// The runs still linked when the table goes: their rows are dropped where they lie, a block a
    /// link took of the run's memory given back first, and then what each run and each retired
    /// one kept. The table, which goes, holds no lock of its own then.
    fn drop(&mut self) {
        let mut next = self.lent.take();
        while let Some(run) = next {
            // SAFETY: the run is linked, every row of it written, and the table, which goes, is
            // the one reach of it; it is moved to the retired ones once its rows are gone, where it
            // keeps something.
            unsafe {
                let (head, rows) = Run::parts(run);
                next = head.next;
                if let Some(memory) = head.memory {
                    for row in rows.iter_mut() {
                        row.link.give_back_block(memory);
                    }
                }
                core::ptr::drop_in_place(rows);
                if head.keep.is_none() {
                    continue;
                }
                head.next = self.retired;
            }
            self.retired = Some(run);
        }
        Retired::let_go_from(self.retired.take(), self.let_go);
    }
}
