// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of a transport's table: rows of the heap, for the links of a session that lent the
//! table none, and runs of rows a session lent, each laid in that session's storage beside the
//! queues of its links ([`super::LentQueues`]), so the links of a session that lends its rows take
//! nothing of the heap, the rows themselves included.
//!
//! A run is linked into the table by a head at the start of its storage, which keeps what the
//! storage stands by ([`RunKeep`]) and states where the rows and their queues lie ([`RowsLaid`],
//! [`Parted`]). A row is written by the first link that takes it, so the lend writes the head
//! alone, and a link asks one door for its queue ([`Run::queue_at`]), whether the queue lies in the
//! storage or is the link's own. The table reaches a run under its own lock alone, from the lend
//! until the last of its links is done after its lender withdrew it: a link the program has not
//! closed keeps its row, and the storage, until the program closes it. The run then retires, and
//! what it kept is given back after the lock ([`Retired`]): the last count of a session's storage
//! may give it back to a memory that calls into the program.
//!
//! A handle names its row's place ([`Place`]) below the count of links ever named, so the table
//! reaches a row by its handle at once, as zenoh-pico's transport holds its peer, rather than by a
//! walk of every row. Each linked run has a tag no other linked run has, its lender's name
//! ([`Lender`]), so a place names one row.

use alloc::vec::Vec;
use core::mem::{align_of, size_of};
use core::ptr::NonNull;

use core::num::NonZeroU8;

use super::{FurtherQueues, KeepsStorage, Lender, LinkHandle, Row, RxRing};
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
/// The bit of the links named while every other bit of the word is an open link's
/// ([`ReadyWord`]): raised as each is named and never lowered, so each look at one asks the table.
const SHARED_BIT: u32 = 1 << (u32::BITS - 1);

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

/// Which links of a transport may have something to read: input, a link accepted, the answer to
/// an open or the end. A bit is a state of its link and not an event: a program's call that brings
/// the link something raises it, and the read that leaves it with nothing more lowers it
/// ([`Mark`]), so it stands for as long as there is something to read, whoever reads and however
/// little each read takes. Both are made under the table's lock, so a bit is never lowered over
/// what came beside the read; only the look at it ([`Self::marked`]) is made with no lock. A bit
/// raised with nothing to read (by room alone) costs one read, which lowers it.
///
/// One word marks every link of the transport, whichever rows hold them, the heap's or a run's:
/// the count in a link's handle names its bit ([`Self::bit_of`]), and a link is named by a count
/// whose bit no link open beside it holds ([`Self::count_from`]), so a look finds its link's bit
/// from the transport alone and the read of one link lowers no other's. A link named while every
/// other bit is held takes the shared one ([`SHARED_BIT`]), which is never lowered: each look at
/// it asks the table.
pub(crate) struct ReadyWord(AtomicU32);

impl ReadyWord {
    pub(crate) const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    /// The bit of the link of `handle`: the low five bits of the count above its place, which the
    /// shift alone reads.
    pub(crate) fn bit_of(handle: LinkHandle) -> u32 {
        1u32.wrapping_shl((handle >> PLACE_BITS) as u32)
    }

    /// The count the next link is named by, from `next` on: the first whose bit none of `held`,
    /// the bits of the links open beside it, is, the shared bit aside; where every other is held,
    /// the first on the shared bit.
    pub(super) fn count_from(next: LinkHandle, held: u32) -> LinkHandle {
        let free = !held & !SHARED_BIT;
        let wanted = if free == 0 { SHARED_BIT } else { free };
        // Bit `k` of the turned word is the bit of the count `k` past `next`.
        let skip = wanted.rotate_right(next as u32).trailing_zeros();
        next.wrapping_add(LinkHandle::from(skip))
    }

    /// Whether the row of `handle` may have something to read, its word this one. One found
    /// marked shows what was written before the mark.
    pub(crate) fn marked(&self, handle: LinkHandle) -> bool {
        self.marks() & Self::bit_of(handle) != 0
    }

    /// The word itself, every link's mark in one look.
    pub(crate) fn marks(&self) -> u32 {
        self.0.load(Ordering::Acquire)
    }
}

/// Where a link is marked as having something to read: the word of the transport its table is
/// held through ([`super::HeldTable`]), and the link's bit there.
#[derive(Clone, Copy)]
pub(super) struct Mark<'h> {
    word: &'h ReadyWord,
    bit: u32,
}

impl<'h> Mark<'h> {
    /// The link of `handle`, marked in `word`.
    pub(super) fn of(word: &'h ReadyWord, handle: LinkHandle) -> Self {
        Self {
            word,
            bit: ReadyWord::bit_of(handle),
        }
    }

    /// The row may have something to read, after what came is written in it.
    pub(super) fn raise(self) {
        self.word.0.fetch_or(self.bit, Ordering::Release);
    }

    /// The row was seen with nothing to read, in the hold of the table that saw it so. The order is
    /// the least: a look that finds the bit lowered reads nothing by it. The shared bit stays: a
    /// link beside this one may still have something to read.
    pub(super) fn lower(self) {
        if self.bit != SHARED_BIT {
            self.word.0.fetch_and(!self.bit, Ordering::Relaxed);
        }
    }

    /// The link was named in its row, with nothing to read yet: what the row's last link left
    /// marked is not its own. A link of the shared bit raises it, so each look at it asks the table.
    pub(super) fn anew(self) {
        if self.bit == SHARED_BIT {
            self.raise();
        } else {
            self.lower();
        }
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

/// The rows of a run and where they lie in its storage: the first `bare` of the `len` hold no
/// queue and each of the rest takes one of `queue` bytes.
#[derive(Clone, Copy)]
pub(super) struct RowsLaid {
    pub(super) len: u16,
    pub(super) bare: u16,
    pub(super) queue: u32,
}

impl RowsLaid {
    /// The bytes of the queue a link takes with row `at`.
    fn queue_of(&self, at: usize) -> usize {
        if at < usize::from(self.bare) {
            0
        } else {
            self.queue as usize
        }
    }
}

/// Where the queues of a run lie that has them apart from its rows ([`Run::PARTED`]), after the
/// run's head: the first link's, and those of the links past it.
#[derive(Clone, Copy)]
pub(super) struct Parted {
    pub(super) first: NonNull<u8>,
    pub(super) further: FurtherQueues,
}

/// The head of a run of rows a session lent, at the start of the storage, its rows after it.
pub(super) struct Run {
    /// The run lent before this one, which the table reaches through this one; on a retired run,
    /// the one retired before it.
    next: Option<NonNull<Run>>,
    /// What the storage stands by, as its word ([`RunKeep`]), given back once the run retires;
    /// `None` for storage its lender keeps itself.
    keep: Option<NonNull<()>>,
    /// Its rows, each of an index a place holds ([`INDEX_BITS`]).
    laid: RowsLaid,
    /// How many of its rows are written, from the first on: the ones a link has taken, and those
    /// before them.
    made: u16,
    /// The tag of its rows' places, no other linked run's: its lender's name.
    tag: u8,
    /// [`Self::WITHDRAWN`] and [`Self::PARTED`].
    marks: u8,
}

impl Run {
    /// Its lender withdrew it: no link takes a row of it again, and it retires once its last link
    /// is done.
    const WITHDRAWN: u8 = 1;
    /// A [`Parted`] follows the head, and the rows follow that. A run without the mark has its
    /// queues past its rows, one after another.
    const PARTED: u8 = 1 << 1;

    /// Where a run's rows start in its storage: past its head, on a row's alignment.
    pub(super) const ROWS_AT: usize = size_of::<Run>().next_multiple_of(align_of::<Row>());

    /// Where the [`Parted`] of a run that has one lies, past its head.
    const PARTED_AT: usize = size_of::<Run>().next_multiple_of(align_of::<Parted>());

    /// Where the rows of a parted run start, past what states where its queues lie.
    pub(super) const PARTED_ROWS_AT: usize =
        (Self::PARTED_AT + size_of::<Parted>()).next_multiple_of(align_of::<Row>());

    const fn is_withdrawn(&self) -> bool {
        self.marks & Self::WITHDRAWN != 0
    }

    /// Where the queues of `run` lie, for one that has them apart from its rows.
    ///
    /// # Safety
    /// `run` is the head of a run lent to a table, and no reference to it is held for writing.
    unsafe fn parted(run: NonNull<Run>) -> Option<Parted> {
        // SAFETY: as this function states; a marked head is followed by what `Rows::lend` wrote.
        unsafe {
            (run.as_ref().marks & Self::PARTED != 0).then(|| {
                run.cast::<u8>()
                    .add(Self::PARTED_AT)
                    .cast::<Parted>()
                    .read()
            })
        }
    }

    /// The first of `run`'s rows.
    ///
    /// # Safety
    /// As [`Self::parted`]; the storage of the run reaches its rows.
    unsafe fn rows(run: NonNull<Run>) -> *mut Row {
        // SAFETY: as this function states.
        unsafe {
            let at = if run.as_ref().marks & Self::PARTED != 0 {
                Self::PARTED_ROWS_AT
            } else {
                Self::ROWS_AT
            };
            run.cast::<u8>().add(at).cast::<Row>().as_ptr()
        }
    }

    /// The written rows of `run`.
    ///
    /// # Safety
    /// As [`Self::rows`].
    unsafe fn written(run: NonNull<Run>) -> *mut [Row] {
        // SAFETY: as this function states.
        unsafe {
            core::ptr::slice_from_raw_parts_mut(Self::rows(run), usize::from(run.as_ref().made))
        }
    }

    /// The queue of row `at` of `run`, for the link that takes the row: where the storage holds
    /// it, or a block of its own of the memory the run's further links take theirs of. `None` when
    /// that memory has none to give, and for a row of no queue.
    ///
    /// # Safety
    /// As [`Self::parted`], `at` being below the run's rows, and the row holding no queue.
    unsafe fn queue_at(run: NonNull<Run>, at: usize) -> Option<RxRing> {
        // SAFETY: as this function states.
        let (laid, parted) = unsafe { (run.as_ref().laid, Self::parted(run)) };
        let nth = at.checked_sub(usize::from(laid.bare))?;
        let len = laid.queue as usize;
        let base = match parted {
            None => {
                let past = usize::from(laid.len).wrapping_mul(size_of::<Row>());
                // SAFETY: the storage holds a queue for each row past the bare ones, after the rows.
                unsafe {
                    let rows = NonNull::new_unchecked(Self::rows(run)).cast::<u8>();
                    rows.add(past.wrapping_add(nth.wrapping_mul(len)))
                }
            }
            Some(parted) => match nth.checked_sub(1) {
                None => parted.first,
                Some(past) => match parted.further {
                    // SAFETY: the lender laid a queue there for each row past the first of a queue.
                    FurtherQueues::Here(from) => unsafe { from.add(past.wrapping_mul(len)) },
                    FurtherQueues::Taken(memory) => memory.reserve(len)?,
                },
            },
        };
        Some(RxRing::lent(base, len))
    }

    /// Row `at` of `run` holds no link: a queue that was the link's own goes back to the memory
    /// that gave it ([`Self::queue_at`]). One in the storage stays the row's.
    ///
    /// # Safety
    /// As [`Self::parted`], `row` being the run's row `at`, its link done or gone.
    unsafe fn queue_back(run: NonNull<Run>, at: usize, row: &mut Row) {
        // SAFETY: as this function states.
        let (laid, parted) = unsafe { (run.as_ref().laid, Self::parted(run)) };
        let Some(Parted {
            further: FurtherQueues::Taken(memory),
            ..
        }) = parted
        else {
            return;
        };
        if at <= usize::from(laid.bare) {
            return;
        }
        if let Some((base, len)) = row.link.leave_queue() {
            // SAFETY: `Self::queue_at` took the block of this memory for `len` bytes, and the link
            // let go of it above.
            unsafe { memory.release(base, len) };
        }
    }
}

/// Drop the written rows of `run` where they lie, each handed to `gone` first and its queue given
/// back.
///
/// # Safety
/// `run` is unlinked, and nothing reaches its rows after.
unsafe fn drop_rows(run: NonNull<Run>, mut gone: impl FnMut(&Row)) {
    // SAFETY: as this function states.
    let rows = unsafe { Run::written(run) };
    for (at, row) in unsafe { &mut *rows }.iter_mut().enumerate() {
        gone(row);
        // SAFETY: the run's row `at`, which holds no link after this.
        unsafe { Run::queue_back(run, at, row) };
    }
    // SAFETY: as this function states: the rows are written, and dropped once.
    unsafe { core::ptr::drop_in_place(rows) };
}

/// The free row of `rows` whose queue is the smallest that holds `need` bytes, `queue_of` stating
/// each one's: a listener takes a row of no queue where one is free.
fn least_free(rows: &[Row], need: usize, queue_of: impl Fn(usize, &Row) -> usize) -> Option<usize> {
    rows.iter()
        .enumerate()
        .filter(|(_, row)| row.handle == 0)
        .map(|(at, row)| (at, queue_of(at, row)))
        .filter(|(_, queue)| *queue >= need)
        .min_by_key(|(_, queue)| *queue)
        .map(|(at, _)| at)
}

/// A walk of a table's written rows: the heap's, then each lent run's, the latest first. One walk
/// for every method of the table, whether it reads the rows or writes them, so no method carries
/// a walk of its own.
struct Walk {
    /// The next row, of the `left` the walk has yet to hand out of the rows it is in.
    at: *mut Row,
    left: usize,
    /// The run the walk is in next.
    next: Option<NonNull<Run>>,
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
            let (rows, next) = unsafe { (Run::written(run), run.as_ref().next) };
            self.at = rows.cast::<Row>();
            self.left = rows.len();
            self.next = next;
        }
        let row = NonNull::new(self.at);
        self.at = self.at.wrapping_add(1);
        self.left = self.left.saturating_sub(1);
        row
    }
}

/// The rows of a table: the heap's, then each lent run's, the latest first.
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
}

// SAFETY: the runs are the table's alone from the lend until they retire (`Rows::lend`), reached
// through it and moved with it, as the heap's rows are; a keep may be given back on any thread
// (`KeepsStorage`).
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
        }
    }

    /// The count the next link is named by, from `next` on, on a bit of the word no link a row
    /// holds is marked by where one is free ([`ReadyWord::count_from`]).
    pub(super) fn count_from(&self, next: LinkHandle) -> LinkHandle {
        let held = self
            .iter()
            .filter(|row| row.handle != 0)
            .fold(0, |held, row| held | ReadyWord::bit_of(row.handle));
        ReadyWord::count_from(next, held)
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
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Row> {
        let mut walk = self.walk(self.heap.as_ptr().cast_mut());
        core::iter::from_fn(move || {
            // SAFETY: the row is the heap's or a linked run's, written (`Run::made`), and
            // `&self` reads it for as long as it is borrowed.
            walk.step().map(|row| unsafe { row.as_ref() })
        })
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Row> {
        let heap = self.heap.as_mut_ptr();
        let mut walk = self.walk(heap);
        core::iter::from_fn(move || {
            // SAFETY: the row is the heap's or a linked run's, written (`Run::made`); `&mut self`
            // is the one reach of it for as long as it is borrowed, and the walk hands it out once.
            walk.step().map(|mut row| unsafe { row.as_mut() })
        })
    }

    /// [`Self::iter_mut`], each row with where its link is marked in `word`.
    pub(super) fn iter_marked_mut<'h>(
        &'h mut self,
        word: &'h ReadyWord,
    ) -> impl Iterator<Item = (&'h mut Row, Mark<'h>)> {
        self.iter_mut().map(move |row| {
            let mark = Mark::of(word, row.handle);
            (row, mark)
        })
    }

    /// The row of `handle`; none for 0, which names no link. In line, as [`Self::find_mut`] is:
    /// nearly every call of the table begins with one of the two, so the call is the cost.
    #[inline]
    pub(super) fn find(&self, handle: LinkHandle) -> Option<&Row> {
        let row = self.reach(self.heap.as_ptr().cast_mut(), handle)?;
        // SAFETY: as `Self::iter` states.
        Some(unsafe { row.as_ref() })
    }

    #[inline]
    pub(super) fn find_mut(&mut self, handle: LinkHandle) -> Option<&mut Row> {
        let heap = self.heap.as_mut_ptr();
        let mut row = self.reach(heap, handle)?;
        // SAFETY: as `Self::iter_mut` states; the row is handed out once, for as long as `&mut self`
        // is borrowed.
        Some(unsafe { row.as_mut() })
    }

    /// [`Self::find_mut`] with where the row's coming is marked in `word` ([`Mark`]).
    pub(super) fn find_marked<'h>(
        &'h mut self,
        word: &'h ReadyWord,
        handle: LinkHandle,
    ) -> Option<(&'h mut Row, Mark<'h>)> {
        let row = self.find_mut(handle)?;
        Some((row, Mark::of(word, handle)))
    }

    /// The row of `handle`, the heap's rows from `heap`: the row at the place the handle names
    /// where it holds the handle. A row never moves, and a run's tag is no other linked run's, so
    /// nothing else is looked at. None for 0.
    fn reach(&self, heap: *mut Row, handle: LinkHandle) -> Option<NonNull<Row>> {
        if handle == 0 {
            return None;
        }
        let (tag, index) = Place::of(handle);
        let (rows, len) = if tag == HEAP_TAG {
            (heap, self.heap.len())
        } else {
            let run = Self::runs(self.lent).find(|run| {
                // SAFETY: a linked run's head, written by `Rows::lend`, its storage kept until the
                // run retires.
                u32::from(unsafe { run.as_ref() }.tag) == tag
            })?;
            // SAFETY: as above; the run's storage reaches its rows.
            let rows = unsafe { Run::written(run) };
            (rows.cast::<Row>(), rows.len())
        };
        if index >= len {
            return None;
        }
        // SAFETY: `index` is below the written rows of the storage, which lie from `rows` on.
        let row = NonNull::new(unsafe { rows.add(index) })?;
        // SAFETY: as `Self::iter` states: the row is written.
        (unsafe { row.as_ref() }.handle == handle).then_some(row)
    }

    /// The run `lender` lent, while it is linked.
    fn run_of(&self, lender: Lender) -> Option<NonNull<Run>> {
        Self::runs(self.lent).find(|run| {
            // SAFETY: a linked run's head, written by `Rows::lend`, its storage kept until the run
            // retires.
            unsafe { run.as_ref() }.tag == lender.0.get()
        })
    }

    /// A free row of those `lender` lent (the heap's for `None`) for a link whose queue takes
    /// `need` bytes, the smallest that holds them, and its place: one a link held before, or else
    /// the first of the run no link has taken, written here, its queue with it where the link has
    /// one ([`Run::queue_at`]). `None` where there is none, with no row taken, and for a lender
    /// whose run is not linked or withdrawn. A row of a link lies in its lender's rows alone, so a
    /// new link's row is looked for there and nowhere else.
    pub(super) fn free_row(
        &mut self,
        lender: Option<Lender>,
        need: usize,
    ) -> Option<(Place, &mut Row)> {
        let Some(lender) = lender else {
            let at = least_free(&self.heap, need, |_, row| row.link.rx.capacity())?;
            return self
                .heap
                .get_mut(at)
                .map(|row| (Place::at(HEAP_TAG, at), row));
        };
        let run = self.run_of(lender)?;
        // SAFETY: a linked run's head, written by `Rows::lend`.
        let head = unsafe { run.as_ref() };
        let (laid, tag) = (head.laid, head.tag);
        if head.is_withdrawn() {
            return None;
        }
        let at = loop {
            // SAFETY: the rows are written, and `&mut self` is the one reach of them.
            let rows = unsafe { &*Run::written(run) };
            if let Some(at) = least_free(rows, need, |at, _| laid.queue_of(at)) {
                break at;
            }
            let made = rows.len();
            if made >= usize::from(laid.len) {
                return None;
            }
            // SAFETY: row `made` is below the rows and unwritten, and the head is reached by this
            // table alone.
            unsafe {
                Row::write_over(Run::rows(run).add(made), RxRing::of_none());
                let made = &mut (*run.as_ptr()).made;
                *made = made.wrapping_add(1);
            }
        };
        // SAFETY: a written row of the run, which `&mut self` is the one reach of for as long as
        // it is borrowed.
        let row = unsafe { &mut *Run::rows(run).add(at) };
        if row.link.rx.capacity() < need {
            // SAFETY: the row is below the run's rows, and holds no queue yet.
            row.link.rx = unsafe { Run::queue_at(run, at) }?;
        }
        Some((Place::at(u32::from(tag), at), row))
    }

    /// The row of `handle`, whose link is done, is free: no link holds it, and a queue that was the
    /// link's own is given back ([`Run::queue_back`]).
    pub(super) fn free(&mut self, handle: LinkHandle) {
        let (tag, at) = Place::of(handle);
        let run = u8::try_from(tag)
            .ok()
            .and_then(NonZeroU8::new)
            .and_then(|tag| self.run_of(Lender(tag)));
        if let Some(row) = self.find_mut(handle) {
            row.handle = 0;
            if let Some(run) = run {
                // SAFETY: a linked run's head, and its row `at`, which the handle named.
                unsafe { Run::queue_back(run, at, row) };
            }
        }
    }

    /// The free rows of the heap: no link holds them, and any link of no lender may take one.
    pub(super) fn heap_free(&self) -> usize {
        self.heap.iter().filter(|row| row.handle == 0).count()
    }

    /// A row of the heap, written by `write` where it lies: handed its place once, unwritten,
    /// it writes a whole row there, which the heap then holds. `None` where the heap has no room.
    pub(super) fn push_with(&mut self, write: impl FnOnce(*mut Row)) -> Option<(Place, &mut Row)> {
        let index = self.heap.len();
        self.heap.try_reserve(1).ok()?;
        // SAFETY: room for a row past the last was reserved; `write` writes a whole row there
        // before the length takes it in.
        unsafe {
            write(self.heap.as_mut_ptr().add(index));
            self.heap.set_len(index.saturating_add(1));
        }
        self.heap
            .last_mut()
            .map(|row| (Place::at(HEAP_TAG, index), row))
    }

    /// The rows of every lent run, free and held alike, written or not.
    pub(super) fn lent_len(&self) -> usize {
        Self::runs(self.lent)
            // SAFETY: a linked run's head, written by `Rows::lend`, its storage kept until
            // the run retires.
            .map(|run| usize::from(unsafe { run.as_ref() }.laid.len))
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

    /// Take the storage at `base`, whose rows lie as `laid` states and their queues past them, or
    /// where `parted` states them, as a run: a head there links it into the table and keeps what
    /// `keep` hands it, and each row is written by the first link that takes it
    /// ([`Self::free_row`]). The lender the rows are lent by, the run's tag. Nothing is lent, and `keep` is not asked, for no row, nor while every tag is a
    /// linked run's ([`RUN_TAGS`]).
    ///
    /// # Safety
    /// `base` is aligned to [`crate::bounded::ARENA_ALIGN`], and the storage reaches the head
    /// (`Run::ROWS_AT` bytes, or `Run::PARTED_ROWS_AT` with `parted`) and the rows and the queues
    /// where the two state them, each row on a row's alignment, valid for writes, the queues
    /// written; nothing but this table reaches them until the run retires after
    /// [`Self::withdraw`] of its lender, while what `keep` hands over stands.
    pub(super) unsafe fn lend(
        &mut self,
        base: NonNull<u8>,
        laid: RowsLaid,
        parted: Option<Parted>,
        keep: impl FnOnce() -> Option<RunKeep>,
    ) -> Option<Lender> {
        let tag = self.free_tag().filter(|_| laid.len != 0)?;
        let run = base.cast::<Run>();
        let keep = keep().map(|keep| {
            self.let_go = Some(keep.let_go);
            keep.word
        });
        // SAFETY: the head, and after it what a parted run states of its queues, lie at `base`,
        // aligned and inside the storage.
        unsafe {
            if let Some(parted) = parted {
                base.add(Run::PARTED_AT).cast::<Parted>().write(parted);
            }
            run.write(Run {
                next: self.lent,
                keep,
                laid,
                made: 0,
                tag: tag.get(),
                marks: if parted.is_some() { Run::PARTED } else { 0 },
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
            unsafe { (*run.as_ptr()).marks |= Run::WITHDRAWN };
        }
    }

    /// Whether a free row of `lender`'s run holds a waker its host is still to let go of
    /// ([`Link::holds_owed_waker`]).
    pub(super) fn run_holds_owed_waker(&self, lender: Lender) -> bool {
        self.run_of(lender).is_some_and(|run| {
            // SAFETY: a linked run, whose written rows nothing writes while `self` is read.
            let rows = unsafe { &*Run::written(run) };
            rows.iter().any(|row| row.link.holds_owed_waker())
        })
    }

    /// Retire `lender`'s run once it is withdrawn and no link holds a row of it: each written row,
    /// handed to `gone` first, is dropped where it lies, and the run leaves the table, its keep given
    /// back by the next [`Self::take_retired`]; a run that keeps nothing is reached no more. Whether it retired.
    pub(super) fn retire_if_done(&mut self, lender: Lender, gone: impl FnMut(&Row)) -> bool {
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
        // SAFETY: the rows of a linked run, which `&mut self` is the one reach of.
        let held = unsafe { &*Run::written(run) }
            .iter()
            .any(|row| row.handle != 0);
        // SAFETY: as in the walk above; the rows lie past the head, apart from it.
        let head = unsafe { &mut *run.as_ptr() };
        if !head.is_withdrawn() || held {
            return false;
        }
        let keeps = head.keep.is_some();
        *slot = head.next;
        // SAFETY: the run is unlinked, so nothing reaches its rows after.
        unsafe { drop_rows(run, gone) };
        if keeps {
            // SAFETY: as in the walk above; the head is what the retired list reads of the run.
            unsafe { (*run.as_ptr()).next = self.retired };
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

    /// The rows of the heap, free or not.
    #[cfg(test)]
    pub(super) fn heap_len(&self) -> usize {
        self.heap.len()
    }

    /// How many rows of the lent runs are written.
    #[cfg(test)]
    pub(super) fn lent_made(&self) -> usize {
        self.iter().count().saturating_sub(self.heap.len())
    }

    /// Whether a run is retired and not yet taken.
    pub(super) fn has_retired(&self) -> bool {
        self.retired.is_some()
    }

    /// How many runs the table lists as retired and not yet taken.
    #[cfg(test)]
    pub(super) fn retired_runs(&self) -> usize {
        Self::runs(self.retired).count()
    }
}

impl Drop for Rows {
    /// The runs still linked when the table goes: their written rows are dropped where they lie, a
    /// queue that was a link's own given back, and then what each run and each retired one kept is
    /// given back. The table, which goes, holds no lock of its own then.
    fn drop(&mut self) {
        let mut next = self.lent.take();
        while let Some(run) = next {
            // SAFETY: the run is linked, its first `made` rows written, and the table, which goes,
            // is the one reach of it; it is moved to the retired ones once its rows are gone, where
            // it keeps something.
            unsafe {
                drop_rows(run, |_| ());
                let head = &mut *run.as_ptr();
                next = head.next;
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
