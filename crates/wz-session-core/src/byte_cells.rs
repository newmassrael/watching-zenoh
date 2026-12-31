// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Byte storage an image declares and a link borrows: a table of `N` buffers of `SIZE` bytes in
//! a `static`, each lent out by a claim and given back when the claim is dropped.
//!
//! ## Why a link does not own its buffers
//!
//! A link's receive buffer and the buffer its frames are encoded into are each about a batch
//! long. Held by value inside the link's driver they make the driver a few KB, and a driver is a
//! value that is made, moved into a session's slot and moved again on the way: every move is a
//! copy on the stack the node is running on, so the stack the node needs grows with the buffers
//! it moves rather than with anything it computes. Here the buffers stay where the image put
//! them, in `.bss`, and the driver holds a [`ByteBuf`]: a pointer, a length and its table's
//! record, a few words however large the batch is.
//!
//! A table need not be a `static`: one a session lays out in the memory it reserves when it opens
//! ([`LentByteCells`], lent by an [`Arena`](crate::bounded::Arena)) lends its buffers by the same
//! claim, so a link holds the same `ByteBuf` whichever table it took its buffers from.
//!
//! It is also where the size of a buffer is a decision of the image and not of the code that
//! uses it: the same driver serves a 512-byte batch and a 1400-byte one, because the length is a
//! property of the cell it was lent, not a parameter of its type.
//!
//! ## The contract
//!
//! As the session table's (`crate::session_slot`): the table is `Sync` by the profile's rule,
//! stated on the impl, that one cooperative task on one core drives everything that claims from
//! it; a claim and a release are a step of the table's free list, not critical sections. A buffer's bytes
//! are NOT cleared when it is lent or returned: a user writes what it reads back, and a link
//! tracks the length of what it has put in.
//!
//! A table in memory a session reserved names the form of its free list's head ([`CellFlag`]): a
//! cell where one task claims and releases, as above, or an atomic where the last holder of what
//! lies in a cell may let it go on another thread than the one that claims, which a runtime of
//! several threads asks of the cells its shared handles are placed in. Every table, a `static` one
//! too, is a class of chunks of `wz_heap` ([`SharedChunks`]): a claim takes the cell at the head
//! of the free list, the one given back last, and a drop puts it back there.
//!
//! [`LentByteCells`]: crate::byte_cells::LentByteCells
//! [`CellFlag`]: crate::byte_cells::CellFlag

use core::cell::{Cell, UnsafeCell};
use core::marker::PhantomData;
use core::ptr::{addr_of_mut, NonNull};
#[cfg(target_has_atomic = "8")]
use core::sync::atomic::AtomicUsize;
use core::sync::atomic::Ordering;

pub use crate::runtime_cell::{AtomicFlag, CellFlag};
use wz_heap::chunks::{LinkWord, SharedChunks, CLASS_RECORD};

// The model checker's atomics, which a runtime's tests bind where its build binds the core's.
#[cfg(all(feature = "model", any(unix, windows)))]
mod modelled {
    use super::{CountCell, Ordering};
    use wz_host_sync::atomic::AtomicUsize;

    impl CountCell for AtomicUsize {
        const ATOMIC: bool = true;

        fn get(&self, order: Ordering) -> usize {
            self.load(order)
        }

        fn take(&self) -> bool {
            self.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
        }

        fn add(&self) -> usize {
            self.fetch_add(1, Ordering::Relaxed)
        }

        fn sub(&self) -> usize {
            self.fetch_sub(1, Ordering::Release)
        }

        fn settle() {
            wz_host_sync::atomic::fence(Ordering::Acquire);
        }
    }
}

/// The count of the holders of a buffer of a [`CountedByteCells`] table: a `Cell<usize>` where one
/// task holds and lets go, an `AtomicUsize` where a holder may let go on any thread. A count of 0
/// is a free buffer, and its all-zero bytes are that count.
pub trait CountCell: 'static {
    /// Whether the count is an atomic, which a holder on another thread may let go of.
    const ATOMIC: bool;

    /// The count now, read with `order` where it is atomic.
    fn get(&self, order: Ordering) -> usize;

    /// Take the buffer when it is free: `true` when this call moved the count from 0 to 1.
    fn take(&self) -> bool;

    /// One more holder; the count as it was.
    fn add(&self) -> usize;

    /// One holder fewer, let go with `Release` where the count is atomic; the count as it was.
    fn sub(&self) -> usize;

    /// What the caller does next comes after the let-go of every holder whose count it read: a fence
    /// of `Acquire` where the count is atomic.
    fn settle();

    /// One holder fewer of a count whose memory goes with its last holder, and whether this was the
    /// last, who sees all that every other holder did before its own let-go. A holder that reads
    /// itself alone takes no read-modify-write and leaves the count as it is: another holder is made
    /// by a holder, and there is no other to make one. A count that outlives its holders, whose 0 says
    /// free, is let go of by [`Self::sub`].
    #[inline]
    fn let_go(&self) -> bool {
        if self.get(Ordering::Acquire) == 1 {
            return true;
        }
        if self.sub() != 1 {
            return false;
        }
        Self::settle();
        true
    }
}

impl CountCell for Cell<usize> {
    const ATOMIC: bool = false;

    #[inline]
    fn get(&self, _order: Ordering) -> usize {
        Cell::get(self)
    }

    #[inline]
    fn take(&self) -> bool {
        if Cell::get(self) != 0 {
            return false;
        }
        self.set(1);
        true
    }

    #[inline]
    fn add(&self) -> usize {
        let was = Cell::get(self);
        self.set(was.saturating_add(1));
        was
    }

    #[inline]
    fn sub(&self) -> usize {
        let was = Cell::get(self);
        self.set(was.saturating_sub(1));
        was
    }

    #[inline]
    fn settle() {}
}

#[cfg(target_has_atomic = "8")]
impl CountCell for AtomicUsize {
    const ATOMIC: bool = true;

    #[inline]
    fn get(&self, order: Ordering) -> usize {
        self.load(order)
    }

    #[inline]
    fn take(&self) -> bool {
        self.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }

    #[inline]
    fn add(&self) -> usize {
        self.fetch_add(1, Ordering::Relaxed)
    }

    #[inline]
    fn sub(&self) -> usize {
        self.fetch_sub(1, Ordering::Release)
    }

    #[inline]
    fn settle() {
        core::sync::atomic::fence(Ordering::Acquire);
    }
}

/// The head a buffer of a [`CountedByteCells`] table lies behind: the count of its holders and
/// its bytes, with [`RECEIVE_CELL`] set. The layout of the payload block's head of the C ABI, so a
/// payload there may hold a share of a receive buffer as it holds one of a block of its own.
#[repr(C, align(16))]
pub struct CellHead<C: CountCell> {
    /// The holders of the buffer: the link that claimed it while it holds something of its own
    /// there, and each payload that keeps bytes of it. 0 is a free buffer.
    pub refs: C,
    /// The bytes after the head in the buffer's cell, a whole number of heads, with
    /// [`RECEIVE_CELL`] set, as the claim that took the buffer wrote it: read by a holder alone,
    /// before it lets its count go. Whole heads, so a payload block's head reads it by the mask it
    /// reads its own room by.
    pub room: usize,
}

/// The bytes of a [`CellHead`], after which a buffer's bytes lie aligned to 16.
pub const CELL_HEAD: usize = core::mem::size_of::<CellHead<Cell<usize>>>();

/// The bits below a whole number of heads.
const HEAD_MASK: usize = CELL_HEAD - 1;

/// What a length is raised by to hold a head and reach the next whole number of heads.
const HEAD_ROUND_UP: usize = CELL_HEAD + HEAD_MASK;

/// Set in [`CellHead::room`]: the head is a receive buffer's, which goes back to its table when its
/// count reaches 0 and to no other place.
pub const RECEIVE_CELL: usize = 1 << (usize::BITS - 2);

#[cfg(target_has_atomic = "8")]
const _: () = assert!(
    core::mem::size_of::<CellHead<AtomicUsize>>() == CELL_HEAD
        && core::mem::align_of::<CellHead<AtomicUsize>>() == CELL_HEAD
);

/// A table of buffers each laid out behind a [`CellHead`] that counts its holders: the session's
/// receive pool, whose buffers a payload may keep past the read that lent it, as a share of the
/// buffer rather than a copy. A buffer is claimed by moving its count from 0 to 1 and is free again
/// when the last holder lets it go, on any thread where the count is atomic: a buffer with no
/// holder is free, so the table keeps no record and no list beside its heads. Not on a record's
/// flag beside the cells as a [`LentByteCells`] table is: a buffer has several holders, and the
/// count in its head is what says when the last one let it go. Laid out in cells of
/// [`Self::stride_for`] its buffers' length.
///
/// Not a class of a [`ChunkTable`](wz_heap::chunks::ChunkTable): a buffer's last holder may be a
/// payload of the C ABI let go on any thread, which knows the head alone, and a count of 0 is the
/// whole give back, with no lock and no word of the table's beside the head; a free list would ask
/// that holder for the table's place, a word more per buffer of the session's memory.
///
/// A handle, as a lent table is: a copy names the same buffers.
// Laid out alike whatever its flag, so a [`PayloadCell`] names a handle without its flag. Where the
// block a table lies in is a system's pages, its first cell may lie apart from the others
// (`Self::apart`), and the cells' length is counted from the buffers', so the handle is no longer
// for it. Elsewhere a table's cells lie one after another and the length is kept.
#[derive(Debug)]
#[repr(C)]
pub struct CountedByteCells<F: CellFlag = Cell<bool>> {
    /// Where the first cell lies of a table whose cells lie one after another; of one whose first
    /// lies apart, where it would lie right before the others.
    cells: NonNull<u8>,
    size: usize,
    /// Where the first cell lies.
    #[cfg(any(unix, windows))]
    first: NonNull<u8>,
    #[cfg(not(any(unix, windows)))]
    stride: usize,
    count: usize,
    /// How far the table's memory is committed, where the open left part of it for the first use
    /// ([`Self::leave`]).
    #[cfg(wz_rows_late)]
    late: Option<wz_heap::late_commit::SharedRef>,
    form: core::marker::PhantomData<F>,
}

impl<F: CellFlag> Clone for CountedByteCells<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: CellFlag> Copy for CountedByteCells<F> {}

// SAFETY: a buffer is claimed by a read-modify-write of its atomic count and let go by an ordered
// one, so threads that claim and let go through copies of the handle keep one account of each
// buffer's holders; a buffer's bytes are written only by the one holder that claimed it while no
// other holds it, and the memory outlives every copy and every holder (`Self::within`).
unsafe impl<F: AtomicFlag> Send for CountedByteCells<F> {}
// SAFETY: as `Send` above; a shared handle claims and reads counts only.
unsafe impl<F: AtomicFlag> Sync for CountedByteCells<F> {}

impl<F: CellFlag> CountedByteCells<F> {
    /// The length of a cell a counted table of buffers of `size` bytes is laid out in: the head
    /// and the buffer, a whole number of heads; `None` past the address space.
    pub const fn stride_for(size: usize) -> Option<usize> {
        let Some(end) = size.checked_add(HEAD_ROUND_UP) else {
            return None;
        };
        match end.checked_div(CELL_HEAD) {
            Some(heads) => heads.checked_mul(CELL_HEAD),
            None => None,
        }
    }

    /// The counted table of `count` buffers of `size` bytes laid out in cells of
    /// [`Self::stride_for`] them from `cells`, written by nothing here: a head of all zero bytes
    /// is a free buffer's, and a claim writes the rest of the head it takes. `None` for buffers of
    /// no bytes, or of more than the address space holds.
    ///
    /// # Safety
    /// The `count` cells from `cells`, aligned to 16 (an arena's are), are valid for reads and
    /// writes, every byte of their heads zero, laid out for this table alone, and stay so as long
    /// as any copy of the counted table or any buffer it lends.
    pub unsafe fn within(cells: NonNull<u8>, count: usize, size: usize) -> Option<Self> {
        let stride = Self::stride_for(size)?;
        // Counted from the length wherever it is asked (`Self::stride`).
        #[cfg(any(unix, windows))]
        let _ = stride;
        (size != 0).then_some(Self {
            cells,
            size,
            #[cfg(any(unix, windows))]
            first: cells,
            #[cfg(not(any(unix, windows)))]
            stride,
            count,
            #[cfg(wz_rows_late)]
            late: None,
            form: core::marker::PhantomData,
        })
    }

    /// [`Self::within`] with the first cell at `first` and the others one after another from `rest`,
    /// what lies between the two another's: a table whose first buffer alone is used by most of its
    /// owners has it on the page of what is used with it. `None` as there.
    ///
    /// # Safety
    /// As [`Self::within`] for the first cell and for the `count - 1` from `rest`.
    #[cfg(any(unix, windows))]
    pub unsafe fn apart(
        first: NonNull<u8>,
        rest: NonNull<u8>,
        count: usize,
        size: usize,
    ) -> Option<Self> {
        let stride = Self::stride_for(size)?;
        // SAFETY: the caller's, for the cells the table reaches: it reaches none at the place of the
        // first of a run, which `first` names instead.
        let table = unsafe { Self::within(rest, count, size) }?;
        // A cell before the others', which no claim reaches: an address alone, and never null, as a
        // block with a cell before them is not at the start of the address space.
        let cells = NonNull::new(rest.as_ptr().wrapping_sub(stride))?;
        Some(Self {
            cells,
            first,
            ..table
        })
    }

    /// The bytes from one cell to the next.
    #[inline(always)]
    const fn stride(&self) -> usize {
        // Within the address space, as `stride_for` found at the making.
        #[cfg(any(unix, windows))]
        {
            (self.size.wrapping_add(HEAD_MASK) & !HEAD_MASK).wrapping_add(CELL_HEAD)
        }
        #[cfg(not(any(unix, windows)))]
        {
            self.stride
        }
    }

    /// How many cells lie ahead of the run the others lie in: the first of a table whose first lies
    /// apart, none of any other.
    #[cfg(wz_rows_late)]
    #[inline(always)]
    fn ahead(&self) -> usize {
        #[cfg(any(unix, windows))]
        {
            usize::from(self.first != self.cells)
        }
        #[cfg(not(any(unix, windows)))]
        {
            0
        }
    }

    /// Have the table commit the memory of a buffer as a claim first comes to it, where `late` says it
    /// is not committed yet. Said before the table lends one; every copy made after says the same.
    ///
    /// # Safety
    /// `late` was made for the column these cells are, those past the first where it lies apart
    /// (`OpenCommit::column_of_many`), of the block they lie in, and stands as long as any copy of the
    /// table.
    #[cfg(wz_rows_late)]
    pub(crate) unsafe fn leave(&mut self, late: wz_heap::late_commit::SharedRef) {
        self.late = Some(late);
    }

    /// How many buffers, from the first, lie in memory that is committed: no other has a holder.
    #[inline(always)]
    fn reached(&self) -> usize {
        #[cfg(wz_rows_late)]
        if let Some(late) = &self.late {
            let ahead = self.ahead();
            let column = self.count.saturating_sub(ahead);
            return ahead.saturating_add(late.rows().committed_rows(self.stride(), column));
        }
        self.count
    }

    /// Whether no buffer is free: every one has a holder, or each whose memory is committed where the
    /// system had none to give for another.
    #[inline(never)]
    pub fn is_dry(&self) -> bool {
        #[cfg(wz_rows_late)]
        if let Some(late) = &self.late {
            let had = if late.rows().is_refused() {
                self.reached()
            } else {
                self.count
            };
            return self.in_use() >= had;
        }
        self.in_use() >= self.count
    }

    /// A table of no buffer, which lends none: what a lender that refused a table hands out.
    pub const fn none() -> Self {
        Self {
            cells: NonNull::dangling(),
            size: 0,
            #[cfg(any(unix, windows))]
            first: NonNull::dangling(),
            #[cfg(not(any(unix, windows)))]
            stride: CELL_HEAD,
            count: 0,
            #[cfg(wz_rows_late)]
            late: None,
            form: core::marker::PhantomData,
        }
    }

    /// The head of buffer `at`, below the count.
    fn head_at(&self, at: usize) -> NonNull<CellHead<F::Count>> {
        let run = self.cells;
        #[cfg(any(unix, windows))]
        let run = if at == 0 { self.first } else { run };
        let cell = run.as_ptr().wrapping_add(at.wrapping_mul(self.stride()));
        // SAFETY: `at` is below the count, so this is a cell of the table's, which is not null.
        unsafe { NonNull::new_unchecked(cell.cast::<CellHead<F::Count>>()) }
    }

    /// The count of buffer `at`, below the count.
    fn refs(&self, at: usize) -> &F::Count {
        // SAFETY: the head lies in the table's memory, which outlives it, zero where no claim has
        // taken the buffer (`Self::within`), which is a count of 0; only its count is reached
        // through a shared reference.
        unsafe { &(*self.head_at(at).as_ptr()).refs }
    }

    /// Lend a free buffer, its count 1, or `None` when every one has a holder. Out of line, one
    /// body for each form of the flag: the scan is a loop, which each site would carry whole.
    #[inline(never)]
    pub fn claim(&self) -> Option<CountedBuf<F>> {
        let reached = self.reached();
        let taken = (0..reached).find(|&at| self.refs(at).take());
        #[cfg(wz_rows_late)]
        let taken = taken.or_else(|| self.claim_past(reached));
        let head = self.head_at(taken?);
        // SAFETY: the head lies in the table's bytes, and the count this call moved from 0 makes it
        // the buffer's one holder: a holder reads this word only while it holds its count, so
        // nothing reads it now.
        unsafe {
            addr_of_mut!((*head.as_ptr()).room)
                .write(self.stride().wrapping_sub(CELL_HEAD) | RECEIVE_CELL)
        };
        Some(CountedBuf {
            head,
            len: self.size,
        })
    }

    /// Take a buffer at `from` or past it, the memory of the next committed here where no one before has:
    /// `None` where the table has none past it, or the system no memory to give.
    #[cfg(wz_rows_late)]
    #[cold]
    fn claim_past(&self, from: usize) -> Option<usize> {
        let late = self.late.as_ref()?.rows();
        let mut from = from;
        while from < self.count {
            // The column starts at the first cell past those ahead of it, none of which waits.
            let ahead = self.ahead();
            let column = self.head_at(ahead).cast::<u8>();
            let rows = from.saturating_add(1).saturating_sub(ahead);
            let needed = self.stride().saturating_mul(rows);
            // SAFETY: the cells past those are the column `late` was made for (`Self::leave`), whose
            // block stands as they do, and a cell below the count lies in it.
            if !unsafe { late.reach(column, needed) } {
                return None;
            }
            let reached = self.reached();
            if let Some(at) = (from..reached).find(|&at| self.refs(at).take()) {
                return Some(at);
            }
            from = reached;
        }
        None
    }

    /// The length of every buffer.
    pub const fn size(&self) -> usize {
        self.size
    }

    /// How many buffers the table holds.
    pub const fn capacity(&self) -> usize {
        self.count
    }

    /// How many buffers have a holder. Out of line, as [`Self::claim`] is.
    #[inline(never)]
    pub fn in_use(&self) -> usize {
        (0..self.reached())
            .filter(|&at| self.refs(at).get(Ordering::Relaxed) != 0)
            .count()
    }

    /// This handle, as a payload lent from one of the table's buffers names it to a holder that may
    /// keep a share of that buffer ([`PayloadCell`]); `None` for a table whose count is not atomic,
    /// whose buffers no holder on another thread may share.
    pub fn payload_cell(&self) -> Option<PayloadCell<'_>> {
        <F::Count as CountCell>::ATOMIC.then(|| {
            let handle = NonNull::from(self).cast::<u8>().as_ptr();
            // SAFETY: a handle is aligned to a word, so its address with the low bit set is not 0.
            let word = unsafe { NonNull::new_unchecked(handle.wrapping_add(BY_TABLE)) };
            PayloadCell(word, PhantomData)
        })
    }

    /// The head of the buffer whose bytes hold `at`, for a holder that is to share it: `None`
    /// while the table has no other buffer free, so its links can read on beside a share kept, and
    /// for an address in no buffer.
    // Out of line: asked where a payload is kept, never where one is handed.
    #[inline(never)]
    fn shared_head(&self, at: *const u8) -> Option<NonNull<CellHead<F::Count>>> {
        if self.is_dry() {
            return None;
        }
        self.head_of(at)
    }

    /// The head of the buffer whose bytes hold `at`, `None` for an address in no buffer of the
    /// table (a head among them).
    pub fn head_of(&self, at: *const u8) -> Option<NonNull<CellHead<F::Count>>> {
        let cell = self.cell_in(self.cells, at);
        // The run's place before the others is no cell of the table where the first lies apart.
        #[cfg(any(unix, windows))]
        let cell = match self.cell_in(self.first, at) {
            Some(0) => Some(0),
            _ => cell.filter(|cell| *cell > 0),
        };
        cell.map(|cell| self.head_at(cell))
    }

    /// The cell of the table whose buffer holds `at`, of a run of its cells from `run` on.
    fn cell_in(&self, run: NonNull<u8>, at: *const u8) -> Option<usize> {
        let offset = (at as usize).checked_sub(run.as_ptr() as usize)?;
        let cell = offset.checked_div(self.stride())?;
        let within = offset.checked_rem(self.stride())?;
        let in_bytes = within
            .checked_sub(CELL_HEAD)
            .is_some_and(|byte| byte < self.size);
        (cell < self.count && in_bytes).then_some(cell)
    }
}

/// Set in the word of a [`PayloadCell`] that names its buffer's table: a head is aligned to 16 and
/// a table's handle to a word, so neither's address has it.
const BY_TABLE: usize = 1;

/// Where the receive buffer a lent payload lies in is found, in one word: its table
/// ([`CountedByteCells::payload_cell`]), or the buffer's head itself once a holder shares it
/// ([`Self::of_head`]). Which buffer it is, and whether it may be shared, is asked by the holder
/// that keeps the payload ([`Self::head`]): most are read and let go. Named only while the read
/// that lent the payload, or a share, holds the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PayloadCell<'a>(NonNull<u8>, PhantomData<&'a ()>);

impl PayloadCell<'_> {
    /// The buffer behind `head`, which a share of it names.
    pub fn of_head<C: CountCell>(head: NonNull<CellHead<C>>) -> Self {
        Self(head.cast::<u8>(), PhantomData)
    }

    /// The cell a word of [`Self::word`] is of, when it names its buffer by its table: `None` for
    /// the address of a head.
    ///
    /// # Safety
    /// A `word` with its low bit set is one of [`Self::word`], of a cell whose table's handle still
    /// lies where it lay.
    pub unsafe fn by_table(word: NonNull<u8>) -> Option<Self> {
        ((word.as_ptr() as usize) & BY_TABLE != 0).then_some(Self(word, PhantomData))
    }

    /// The word this is, aligned to 16 where it is a head's address and to nothing where it names a
    /// table ([`Self::by_table`]).
    pub fn word(self) -> NonNull<u8> {
        self.0
    }

    /// The head of the buffer that holds the payload at `at`, whose count a holder that keeps the
    /// payload adds itself to and lets go of on any thread: a [`CellHead`] of an atomic count, 16
    /// bytes aligned to 16. `None` while the table has no other buffer free and for a payload in
    /// none of its buffers, which a holder copies.
    ///
    /// # Safety
    /// `F` counts as the flag of the table this was named by does.
    pub unsafe fn head<F: CellFlag>(self, at: *const u8) -> Option<NonNull<CellHead<F::Count>>> {
        if (self.0.as_ptr() as usize) & BY_TABLE == 0 {
            return Some(self.0.cast());
        }
        let handle = self.0.as_ptr().wrapping_sub(BY_TABLE);
        // SAFETY: the handle this was named from, which the lifetime keeps in its place, laid out
        // alike whatever its flag; the caller's for the counts it reads.
        unsafe { &*handle.cast::<CountedByteCells<F>>() }.shared_head(at)
    }
}

/// A buffer a [`CountedByteCells`] table lent, one count of its holders, let go when this drops.
/// Its bytes are written only while it is the one holder ([`Self::is_shared`]).
pub struct CountedBuf<F: CellFlag = Cell<bool>> {
    head: NonNull<CellHead<F::Count>>,
    len: usize,
}

// SAFETY: the count is atomic and let go by an ordered step, so the holder that drops this need not
// be on the thread that claimed it; the bytes move with the claim.
unsafe impl<F: AtomicFlag> Send for CountedBuf<F> {}

impl<F: CellFlag> CountedBuf<F> {
    /// Where the buffer's bytes start, after its head.
    fn base(&self) -> *mut u8 {
        // SAFETY: the bytes follow the head within the table's cell (`CountedByteCells::within`).
        unsafe { self.head.as_ptr().cast::<u8>().add(CELL_HEAD) }
    }

    /// The buffer's bytes, mutably: for its link to read into while no payload keeps bytes of it.
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: the cell's bytes outlive the claim, and `&mut self` is the one borrow of them
        // through this claim; a payload that keeps bytes of the buffer keeps those below the
        // link's start, which its link does not write (`Self::is_shared`).
        unsafe { core::slice::from_raw_parts_mut(self.base(), self.len) }
    }

    /// The buffer's bytes.
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: as `as_mut_slice`, through a shared borrow.
        unsafe { core::slice::from_raw_parts(self.base(), self.len) }
    }

    /// The buffer's bytes, mutably, and the count of its holders beside them: what its link reads
    /// where it writes the bytes, to leave the buffer first while a payload shares it.
    pub fn split(&mut self) -> (&mut [u8], &F::Count) {
        // SAFETY: the bytes follow the head in the cell and the two do not overlap; the bytes are
        // reached through `&mut self` alone, as in `Self::as_mut_slice`, and the count only through
        // a shared reference, as every holder reaches it.
        unsafe {
            (
                core::slice::from_raw_parts_mut(self.base(), self.len),
                &(*self.head.as_ptr()).refs,
            )
        }
    }

    /// The buffer's first byte and its length, for its link to write behind what a payload or a
    /// batch lent reads of it. Valid for as long as the claim is.
    pub fn raw(&self) -> (*mut u8, usize) {
        (self.base(), self.len)
    }

    /// The buffer's head, which a payload that keeps bytes of it counts itself in.
    pub fn head(&self) -> NonNull<CellHead<F::Count>> {
        self.head
    }

    /// Whether a holder beside this one keeps bytes of the buffer, which its link must then not
    /// write below where it has read to.
    pub fn is_shared(&self) -> bool {
        // SAFETY: the head lies in memory that outlives every holder.
        unsafe { self.head.as_ref() }.refs.get(Ordering::Acquire) > 1
    }
}

impl<F: CellFlag> AsMut<[u8]> for CountedBuf<F> {
    fn as_mut(&mut self) -> &mut [u8] {
        self.as_mut_slice()
    }
}

impl<F: CellFlag> Drop for CountedBuf<F> {
    fn drop(&mut self) {
        // SAFETY: the head lies in memory that outlives every holder.
        unsafe { self.head.as_ref() }.refs.sub();
    }
}

/// The link of each cell of a table of byte cells: two bytes. A table's count is the session's
/// limits', not a constant of the build, so every table takes the width the most of them asks
/// for, and a claim and a release read one width in every table.
pub type CellLink = u16;

/// The class of chunks a table of byte cells of the form `F` lends its cells from
/// ([`SharedChunks`]): its free list's head a `Cell` where one task claims and releases, an
/// atomic where a cell may be given back on any thread; its links a [`CellLink`] each.
type CellClass<F> = SharedChunks<<F as CellFlag>::Head, CellLink>;

/// The most cells a table of byte cells holds in any form on this target: what its links name,
/// which no head of its forms names fewer than.
pub const MOST_CELLS: usize = <CellLink as LinkWord>::MOST as usize;

// Every form of a table holds as many cells as its links name.
const _: () = assert!(SharedChunks::<Cell<u32>, CellLink>::MOST == MOST_CELLS);
#[cfg(target_has_atomic = "32")]
const _: () = assert!(SharedChunks::<wz_heap::chunks::NativeHead, CellLink>::MOST == MOST_CELLS);

/// A table of `N` buffers of `SIZE` bytes, to be a `static`:
///
/// ```text
/// static RX: ByteCells<1600, 2> = ByteCells::new();
/// let buf = RX.claim().expect("a free buffer");
/// ```
///
/// Laid as a lent table of one task's form is ([`LentByteCells`]): the class's record, a link
/// ([`CellLink`]) for each cell and the cells from the next multiple of sixteen. Its record's shape is
/// written by its claims, the type naming it, and its list and its links are free as their zero
/// bytes, so every byte of a table of free cells is zero and the table is placed in `.bss`.
#[repr(C, align(16))]
pub struct ByteCells<const SIZE: usize, const N: usize> {
    record: UnsafeCell<[u32; 6]>,
    links: UnsafeCell<[CellLink; N]>,
    cells: Cells<SIZE, N>,
}

/// The cells of a [`ByteCells`] table, from the multiple of sixteen after its links, where a
/// lent table's lie.
#[repr(C, align(16))]
struct Cells<const SIZE: usize, const N: usize>(UnsafeCell<[[u8; SIZE]; N]>);

// SAFETY: the profile's rule, stated in the module documentation: one cooperative task on one
// core claims and releases, and a lent buffer is reached only through the claim that holds it.
unsafe impl<const SIZE: usize, const N: usize> Sync for ByteCells<SIZE, N> {}

impl<const SIZE: usize, const N: usize> ByteCells<SIZE, N> {
    /// A table of free cells, for a `static`. Its bytes are zero, so it is placed in `.bss`.
    pub const fn new() -> Self {
        const {
            assert!(SIZE <= u32::MAX as usize, "a cell's length is a u32");
            assert!(N <= MOST_CELLS, "a cell's place fits its link");
            assert!(
                core::mem::size_of::<[u32; 6]>() == CLASS_RECORD,
                "the record a lent table lays"
            );
            assert!(
                matches!(
                    CellClass::<Cell<bool>>::head_bytes(N),
                    Some(head) if head == core::mem::offset_of!(Self, cells)
                ),
                "the cells where a lent table's lie"
            );
        };
        Self {
            record: UnsafeCell::new([0; 6]),
            links: UnsafeCell::new([0; N]),
            cells: Cells(UnsafeCell::new([[0; SIZE]; N])),
        }
    }

    /// How many buffers the table holds.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// How many buffers are lent.
    pub fn in_use(&self) -> usize {
        self.class().held()
    }

    /// The table as the class its cells are lent from, its shape and its cells' place written:
    /// the type's.
    fn class(&self) -> CellClass<Cell<bool>> {
        let record = self.record.get();
        // SAFETY: the record is the table's own, written only by this task (the profile's rule),
        // and a shape of a `u32` each (`Self::new`); the links and the cells lie where its last
        // two words say, as a lent table's, so the class reads them where they lie. The class is
        // handed the whole table, whose bytes are all in cells, as it reads past the record into
        // the links and the cells.
        unsafe {
            (*record)[2] = SIZE as u32;
            (*record)[3] = N as u32;
            (*record)[4] = core::mem::offset_of!(Self, cells) as u32;
            (*record)[5] = core::mem::offset_of!(Self, links) as u32;
            SharedChunks::at(NonNull::from(self).cast::<u8>())
        }
    }
}

impl<const SIZE: usize, const N: usize> Default for ByteCells<SIZE, N> {
    fn default() -> Self {
        Self::new()
    }
}

/// A table of buffers of some length, whatever it is: what a link takes its buffers from without
/// naming how big they are or how many there are.
pub trait ByteSource {
    /// Lend a free buffer, or `None` when every one is out.
    fn claim(&'static self) -> Option<ByteBuf>;
}

impl<const SIZE: usize, const N: usize> ByteSource for ByteCells<SIZE, N> {
    fn claim(&'static self) -> Option<ByteBuf> {
        let class = self.class();
        let base = class.take_place()?;
        Some(ByteBuf {
            cell: LentCell { class, base },
            len: SIZE,
        })
    }
}

/// A table of `count` buffers of `size` bytes in memory a session reserved when it opened, each
/// lent by a claim as a [`ByteCells`] cell is: its record, its links and its bytes lie in the
/// session's arena, one span where the arena lends the table
/// ([`Arena::lend_byte_cells`](crate::bounded::Arena::lend_byte_cells)) and the record apart from
/// the bytes where a plan laid it out ([`Laid`](crate::bounded::Laid)), so its size is the
/// session's limits' and not a constant of the image.
///
/// A handle, the place of the table's record: a copy names the same table, which is how the stack
/// that opens a session's links holds it while the arena that owns the memory stays with the
/// session. The memory outlives every claim and every copy (the contract of
/// `LentByteCells::over`), and the table keeps the profile's rule of [`ByteCells`] by the form `F`
/// of its free list's head ([`CellFlag::Head`]): with a cell, one task claims and releases; with
/// an atomic, a buffer may be given back on any thread, a claim and a give each one swap of the
/// head. `Send` and `Sync` in the atomic form alone, as its class is.
#[derive(Debug)]
pub struct LentByteCells<F: CellFlag = Cell<bool>> {
    class: CellClass<F>,
    form: PhantomData<F>,
}

impl<F: CellFlag> Clone for LentByteCells<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: CellFlag> Copy for LentByteCells<F> {}

// Two handles are equal when they name the same table. Not derived: a derive would ask
// `F: PartialEq`, and an atomic flag is not.
impl<F: CellFlag> PartialEq for LentByteCells<F> {
    fn eq(&self, other: &Self) -> bool {
        self.class == other.class
    }
}

impl<F: CellFlag> Eq for LentByteCells<F> {}

/// The record of a table of no cell: zero bytes, which no call writes or reads past its shape.
#[repr(C, align(16))]
struct NoCells([u32; 4]);

/// The record of a table of no cell, on a record's alignment.
static NO_CELLS: NoCells = NoCells([0; 4]);

/// The place of the record of a table of no cell.
pub(crate) fn no_cells() -> NonNull<u8> {
    NonNull::from(&NO_CELLS).cast::<u8>()
}

/// Write at `at` the shape of a table of `count` cells of `size` bytes, its list and its links
/// already zero, every cell free: `false`, writing nothing, for a shape no table holds. Untyped:
/// the record is one layout in every form ([`CLASS_RECORD`]), so one body lays a table of any
/// form.
///
/// # Safety
/// `at` is aligned to sixteen and its [`LentByteCells::head_bytes`] and `count * size` bytes are
/// valid for writes and are this table's, zero past its shape.
pub(crate) unsafe fn lay_record(at: NonNull<u8>, size: usize, count: usize) -> bool {
    count <= MOST_CELLS
        // SAFETY: the caller's.
        && unsafe { CellClass::<Cell<bool>>::lay(at, size, count, true) }.is_some()
}

/// Write at `record` the shape of a table of `count` cells of `size` bytes over zeroed memory
/// whose links lie from `links` and whose cells lie from `cells`, its list and its links already zero, every cell free: what [`lay_record`] writes in a span laid
/// whole, with none of its tests, for a table whose plan laid its record apart from its links and
/// its cells ([`crate::bounded::Laid`]).
///
/// # Safety
/// The [`LentByteCells::RECORD_BYTES`] from `record`, the [`LentByteCells::links_bytes`] from `links`
/// and the `count * size` from `cells` are valid for writes, this table's alone and zero, apart from
/// each other in one allocation, `links` and `cells` within a `u32` past `record`, `record` and
/// `cells` aligned to sixteen and `links` to a link; `count` is at most [`MOST_CELLS`], as a plan
/// lays a table out.
pub(crate) unsafe fn write_shape(
    record: NonNull<u8>,
    links: NonNull<u8>,
    cells: NonNull<u8>,
    size: u32,
    count: u32,
) {
    // SAFETY: the caller's, which are `shape_zeroed`'s.
    unsafe { CellClass::<Cell<bool>>::shape_zeroed(record, links, cells, size, count) };
}

impl LentByteCells {
    /// The bytes of a table's record, ahead of its links: the same for every form of its head.
    pub const RECORD_BYTES: usize = CLASS_RECORD;

    /// The bytes of the record and the links of a table of `count` cells: its record, then the
    /// link of each cell ([`CellLink`]), to the next multiple of sixteen, which is where its cells
    /// start in a span laid whole, as aligned as the record. The same in every form. None for a
    /// table of no cell, which lays nothing; `usize::MAX` past what a table holds.
    pub const fn head_bytes(count: usize) -> usize {
        if count == 0 {
            return 0;
        }
        if count > MOST_CELLS {
            return usize::MAX;
        }
        match CellClass::<Cell<bool>>::head_bytes(count) {
            Some(bytes) => bytes,
            None => usize::MAX,
        }
    }

    /// The bytes of the links of a table of `count` cells, to the next multiple of sixteen: where
    /// its cells start past its first link where a plan lays the record apart from them
    /// ([`crate::bounded::Laid`]). The same in every form. `0` for a table of no cell;
    /// `usize::MAX` past what a table holds.
    pub const fn links_bytes(count: usize) -> usize {
        if count > MOST_CELLS {
            return usize::MAX;
        }
        match CellClass::<Cell<bool>>::links_bytes(count) {
            Some(bytes) => bytes,
            None => usize::MAX,
        }
    }
}

impl<F: CellFlag> LentByteCells<F> {
    /// A table of no buffer, which lends none: what a lender that refused a table hands out.
    pub fn none() -> Self {
        // SAFETY: the record of no cell is a `static`.
        unsafe { Self::at_record(no_cells()) }
    }

    /// The table of `count` cells of `size` bytes whose record is written at `at`, the link of
    /// each cell after it and the cells after those ([`Self::head_bytes`]), every one free; a
    /// table of none for a shape no table holds.
    ///
    /// # Safety
    /// `at` is aligned to sixteen, and the [`Self::head_bytes`] and `count * size` bytes from it
    /// are valid for reads and writes, used by nothing but this table, and stay so for as long as
    /// any copy of the table or any buffer it lends lives. The bytes past the record's shape are
    /// zero.
    pub unsafe fn over(at: NonNull<u8>, size: usize, count: usize) -> Self {
        // SAFETY: the caller's, which are `lay_record`'s.
        if unsafe { lay_record(at, size, count) } {
            // SAFETY: laid above, in memory the caller holds as long as the table.
            unsafe { Self::at_record(at) }
        } else {
            Self::none()
        }
    }

    /// The table whose record lies at `record`, laid by [`lay_record`] or the record of no cell
    /// (`no_cells`).
    ///
    /// # Safety
    /// The record lives for as long as any copy of the table or any buffer it lends.
    pub(crate) const unsafe fn at_record(record: NonNull<u8>) -> Self {
        Self {
            // SAFETY: the caller's; the record is one layout in every form.
            class: unsafe { SharedChunks::at(record) },
            form: PhantomData,
        }
    }

    /// Lend a free cell to a holder that keeps where it starts: the cell's first byte and the
    /// claim that gives it back from there ([`PlaceClaim::give`]), or `None` when every one is
    /// out.
    pub fn take(&self) -> Option<(NonNull<u8>, PlaceClaim<F>)> {
        let base = self.class.take_place()?;
        Some((base, PlaceClaim { class: self.class }))
    }

    /// Lend a free buffer, or `None` when every one is out.
    pub fn claim(&self) -> Option<ByteBuf<F>> {
        Some(ByteBuf {
            cell: self.lend()?,
            len: self.class.size(),
        })
    }

    /// [`Self::claim`] for a holder that keeps what it wrote there, and so no length of the buffer's.
    pub fn lend(&self) -> Option<LentCell<F>> {
        Some(LentCell {
            base: self.class.take_place()?,
            class: self.class,
        })
    }

    /// The length of every buffer.
    pub const fn size(&self) -> usize {
        self.class.size()
    }

    /// How many buffers the table holds.
    pub const fn capacity(&self) -> usize {
        self.class.capacity()
    }

    /// The first byte of the table's first buffer, which the others follow; `None` for a table of
    /// none.
    pub fn first(&self) -> Option<NonNull<u8>> {
        self.class.first()
    }

    /// The buffer as far from the table's last as the one at `at` is from its first: what a table lent
    /// from its last buffer down hands out for the one it claimed, and gives back for the one handed in
    /// ([`crate::bounded::Laid::byte_cells_before_links_of`]). Turned twice, a place is itself, so a
    /// place no buffer starts at is turned to another none starts at. `None` for a table of none.
    pub fn turned(&self, at: NonNull<u8>) -> Option<NonNull<u8>> {
        let first = self.first()?.as_ptr();
        let last = self.capacity().wrapping_sub(1).wrapping_mul(self.size());
        let past = (at.as_ptr() as usize).wrapping_sub(first as usize);
        NonNull::new(first.wrapping_add(last.wrapping_sub(past)))
    }

    /// Whether a buffer of the table is free now, taking nothing.
    pub fn has_free(&self) -> bool {
        self.class.has_free()
    }

    /// How many buffers are lent.
    pub fn in_use(&self) -> usize {
        self.class.held()
    }

    /// Take back the buffer that starts at `base`, whose claim its holder kept past the claim's
    /// own life (`core::mem::forget`) and now lets go, as dropping the claim would have: `false`,
    /// changing nothing, when no cell of the table starts at `base` or that cell is not lent.
    ///
    /// # Safety
    /// Nothing uses the buffer's bytes from here: its holder gave them up with this call.
    pub unsafe fn release_at(&self, base: NonNull<u8>) -> bool {
        self.class.give_place(base)
    }
}

/// `len` zero bytes on the heap, or `None` when the heap has no room for them: `vec![0; len]`
/// with no path that ends the program. The one body a link's records, a group's datagram and a raw
/// link's frame are each taken by.
#[cfg(feature = "alloc")]
pub fn zeroed_bytes(len: usize) -> Option<alloc::vec::Vec<u8>> {
    let mut bytes = alloc::vec::Vec::new();
    bytes.try_reserve_exact(len).ok()?;
    // SAFETY: room for `len` bytes was reserved above, and each is written before the length
    // covers it.
    unsafe {
        core::ptr::write_bytes(bytes.as_mut_ptr(), 0, len);
        bytes.set_len(len);
    }
    Some(bytes)
}

/// The count of a [`HeapByteCells`] table of the form `F`: its buffers lent and the holders of
/// the count, each a count of the form's ([`CellFlag::Count`]), in an allocation of its own.
#[cfg(feature = "alloc")]
struct HeapCells<F: CellFlag> {
    /// The handles of the table and the buffers it lent: the last of them gives the allocation
    /// back.
    holders: F::Count,
    /// How many buffers are lent.
    lent: F::Count,
    /// The length of every buffer: where buffers grow, the most a buffer grows to.
    size: usize,
    /// The most buffers lent at once.
    count: usize,
    /// Whether a buffer starts empty and takes room as it is written ([`HeapByteCells::try_growing`]).
    #[cfg(feature = "growing-chains")]
    grows: bool,
}

/// A table of `count` buffers of `size` bytes whose memory the allocator gives: each buffer taken
/// when it is claimed and given back when its claim drops, as a [`LentByteCells`] cell is lent and
/// given back, so a claim is refused where a lent table of the same count refuses it, with every
/// buffer out, whatever memory the buffers lie in; and where the allocator refuses the buffer. A
/// table that lends nothing holds no buffer.
///
/// A handle: a clone names the same table. The count lies in an allocation of its own, taken when
/// the table is made, which every handle and every buffer the table lent holds, so a buffer may
/// outlive the handle it was claimed through and the count stands until the last of them lets go.
/// Its counts are of the form `F`, as a lent table's head is: one task's where one task claims and
/// releases, atomic, and the table `Send` and `Sync`, where handles on several threads claim and
/// let go at once, as the faces of one session stepped by several threads do.
#[cfg(feature = "alloc")]
pub struct HeapByteCells<F: CellFlag = Cell<bool>> {
    at: NonNull<HeapCells<F>>,
}

// SAFETY: in an atomic form every step of either count is one atomic step, a read-modify-write
// while there is another holder to make one, and the last let-go of the holders comes after every
// other holder's `Release` step before it frees the count (`CountCell::let_go`); the other words
// are written once, before any handle exists, and read only after; each buffer lent is its claim's
// alone.
#[cfg(feature = "alloc")]
unsafe impl<F: AtomicFlag> Send for HeapByteCells<F> {}
// SAFETY: as `Send`: a shared handle claims, counts and reads through the atomic counts alone.
#[cfg(feature = "alloc")]
unsafe impl<F: AtomicFlag> Sync for HeapByteCells<F> {}

#[cfg(feature = "alloc")]
impl<F: CellFlag> HeapByteCells<F> {
    /// The bytes the table's count takes of the allocator when the table is made.
    pub const COUNT_BYTES: usize = core::mem::size_of::<HeapCells<F>>();

    /// A table of `count` buffers of `size` bytes, none lent; `None` where the allocator refuses
    /// the table's count.
    pub fn try_new(size: usize, count: usize) -> Option<Self> {
        Self::made(
            size,
            count,
            #[cfg(feature = "growing-chains")]
            false,
        )
    }

    /// A table of `count` buffers, each taking no room when it is claimed and room as it is
    /// written, up to `bound` bytes; `None` where the allocator refuses the table's count. A write
    /// the allocator has no room for is refused as one past the bound is. Upstream's
    /// defragmentation buffer is so: empty when its chain starts and grown by each fragment up to
    /// its capacity (`io/zenoh-transport/src/common/defragmentation.rs` @
    /// `if new_len > self.capacity {`).
    #[cfg(feature = "growing-chains")]
    pub fn try_growing(bound: usize, count: usize) -> Option<Self> {
        Self::made(bound, count, true)
    }

    /// The table's count taken of the allocator and written whole, one holder: this handle.
    fn made(
        size: usize,
        count: usize,
        #[cfg(feature = "growing-chains")] grows: bool,
    ) -> Option<Self> {
        let at = wz_heap::take_block(core::alloc::Layout::new::<HeapCells<F>>(), false)?
            .cast::<HeapCells<F>>();
        let cells = at.as_ptr();
        // SAFETY: `at` was allocated for one `HeapCells`, written whole here before any handle
        // reads it: a count's zero bytes are a count of 0 (`CountCell`), and the words are written.
        unsafe {
            addr_of_mut!((*cells).holders).write_bytes(0, 1);
            addr_of_mut!((*cells).lent).write_bytes(0, 1);
            addr_of_mut!((*cells).size).write(size);
            addr_of_mut!((*cells).count).write(count);
            #[cfg(feature = "growing-chains")]
            addr_of_mut!((*cells).grows).write(grows);
            (*cells).holders.add();
        }
        Some(Self { at })
    }

    /// The table's count.
    fn cells(&self) -> &HeapCells<F> {
        // SAFETY: this handle holds the count, so its allocation stands.
        unsafe { self.at.as_ref() }
    }

    /// Lend a buffer of room for the table's length, none of it written; `None` when every buffer
    /// is out or the allocator refuses the room.
    pub fn claim(&self) -> Option<OwnBuf<F>> {
        let cells = self.cells();
        // An atomic count is counted before the room is taken, so claims made at once never pass
        // the count together; one task's is read and counted once the room is taken.
        let atomic = <F::Count as CountCell>::ATOMIC;
        if atomic {
            if cells.lent.add() >= cells.count {
                cells.lent.sub();
                return None;
            }
        } else if cells.lent.get(Ordering::Relaxed) >= cells.count {
            return None;
        }
        let mut bytes = alloc::vec::Vec::new();
        #[cfg(feature = "growing-chains")]
        let room = if cells.grows { 0 } else { cells.size };
        #[cfg(not(feature = "growing-chains"))]
        let room = cells.size;
        if bytes.try_reserve_exact(room).is_err() {
            if atomic {
                cells.lent.sub();
            }
            return None;
        }
        if !atomic {
            cells.lent.add();
        }
        Some(OwnBuf {
            bytes,
            table: self.clone(),
        })
    }

    /// The length of every buffer.
    pub fn size(&self) -> usize {
        self.cells().size
    }

    /// How many buffers the table lends at once.
    pub fn capacity(&self) -> usize {
        self.cells().count
    }

    /// How many buffers are lent.
    pub fn in_use(&self) -> usize {
        self.cells().lent.get(Ordering::Relaxed)
    }
}

#[cfg(feature = "alloc")]
impl<F: CellFlag> Clone for HeapByteCells<F> {
    fn clone(&self) -> Self {
        self.cells().holders.add();
        Self { at: self.at }
    }
}

#[cfg(feature = "alloc")]
impl<F: CellFlag> Drop for HeapByteCells<F> {
    fn drop(&mut self) {
        if !self.cells().holders.let_go() {
            return;
        }
        // SAFETY: no holder is left, so nothing reads the count again: it was taken by
        // `Self::made` for its layout and is given back once, here.
        unsafe {
            core::ptr::drop_in_place(self.at.as_ptr());
            wz_heap::give_block(
                self.at.cast::<u8>(),
                core::alloc::Layout::new::<HeapCells<F>>(),
            );
        }
    }
}

#[cfg(feature = "alloc")]
impl<F: CellFlag> core::fmt::Debug for HeapByteCells<F> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("HeapByteCells")
            .field("size", &self.size())
            .field("count", &self.capacity())
            .field("lent", &self.in_use())
            .finish()
    }
}

/// A buffer a [`HeapByteCells`] table lent, until it is dropped: what was written in it, in room
/// for the table's length taken when it was claimed, and the count of its table it is out of,
/// given back when it drops, its memory to the allocator with it. `Send` where its table is.
#[cfg(feature = "alloc")]
pub struct OwnBuf<F: CellFlag = Cell<bool>> {
    bytes: alloc::vec::Vec<u8>,
    table: HeapByteCells<F>,
}

#[cfg(feature = "alloc")]
impl<F: CellFlag> OwnBuf<F> {
    /// What was written in the buffer.
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes
    }

    /// What was written in the buffer, to write it anew.
    #[cfg(feature = "reassembly")]
    pub(crate) fn as_mut_slice(&mut self) -> &mut [u8] {
        &mut self.bytes
    }

    /// The room left after what was written: the table's length, which the buffer took room for
    /// when it was claimed or, in a growing table, grows to, less what was written.
    #[cfg(any(test, feature = "reassembly"))]
    fn room(&self) -> usize {
        self.table.size().saturating_sub(self.bytes.len())
    }

    /// Write `bytes` after what was written, in the room the buffer was claimed with; `false`,
    /// nothing written, past it. A buffer of a growing table takes the room as it is written, and
    /// a write the allocator has no room for is refused as well; any other never grows.
    #[cfg(any(test, feature = "reassembly"))]
    pub(crate) fn append(&mut self, bytes: &[u8]) -> bool {
        let start = self.bytes.len();
        if bytes.len() > self.room() {
            return false;
        }
        #[cfg(feature = "growing-chains")]
        if self.bytes.try_reserve(bytes.len()).is_err() {
            return false;
        }
        // The claim reserved the table's length, so the spare capacity holds the room.
        let Some(free) = self.bytes.spare_capacity_mut().get_mut(..bytes.len()) else {
            return false;
        };
        for (to, from) in free.iter_mut().zip(bytes) {
            to.write(*from);
        }
        // SAFETY: the `bytes.len()` bytes after the length are within the capacity and were
        // written above.
        unsafe { self.bytes.set_len(start.wrapping_add(bytes.len())) };
        true
    }

    /// The `want` bytes after what was written, zeroed and counted as written, for a reader to
    /// fill in place; `None`, nothing counted, past the room the buffer was claimed with.
    #[cfg(any(test, feature = "reassembly"))]
    pub(crate) fn lend_tail(&mut self, want: usize) -> Option<&mut [u8]> {
        let start = self.bytes.len();
        if want > self.room() {
            return None;
        }
        #[cfg(feature = "growing-chains")]
        self.bytes.try_reserve(want).ok()?;
        let free = self.bytes.spare_capacity_mut().get_mut(..want)?;
        for byte in free.iter_mut() {
            byte.write(0);
        }
        let end = start.wrapping_add(want);
        // SAFETY: the `want` bytes after the length are within the capacity and were written
        // above.
        unsafe { self.bytes.set_len(end) };
        self.bytes.get_mut(start..end)
    }

    /// Keep the first `len` bytes written, and no more.
    #[cfg(any(test, feature = "reassembly"))]
    pub(crate) fn truncate(&mut self, len: usize) {
        self.bytes.truncate(len);
    }

    /// The bytes written, their memory with them, out of the table: the table's count is given
    /// back at once, and the bytes owe it nothing from here on. Read by the table's chain arena
    /// alone, which only a build with `reassembly` has.
    #[cfg(all(feature = "rx-shared-bytes", feature = "reassembly"))]
    pub(crate) fn into_vec(mut self) -> alloc::vec::Vec<u8> {
        // The claim's drop, which gives the count back, runs on what is left: no bytes.
        core::mem::take(&mut self.bytes)
    }
}

/// What a [`KeptBytes`] of the form `F` holds of the allocator's ([`CellFlag::Own`]): an
/// [`OwnBuf`], or a value none can make in a form whose build lends no heap buffer of that form,
/// whose chains are then handed borrowed.
#[cfg(feature = "alloc")]
pub trait KeptOwn<F: CellFlag>: Sized {
    /// The bytes held.
    fn kept(&self) -> &[u8];

    /// `buf` kept, or handed back where the form keeps none.
    fn keep(buf: OwnBuf<F>) -> Result<Self, OwnBuf<F>>;
}

#[cfg(feature = "alloc")]
impl<F: CellFlag> KeptOwn<F> for OwnBuf<F> {
    fn kept(&self) -> &[u8] {
        self.as_slice()
    }

    fn keep(buf: OwnBuf<F>) -> Result<Self, OwnBuf<F>> {
        Ok(buf)
    }
}

#[cfg(feature = "alloc")]
impl<F: CellFlag> KeptOwn<F> for core::convert::Infallible {
    fn kept(&self) -> &[u8] {
        match *self {}
    }

    fn keep(buf: OwnBuf<F>) -> Result<Self, OwnBuf<F>> {
        Err(buf)
    }
}

#[cfg(feature = "alloc")]
impl<F: CellFlag> Drop for OwnBuf<F> {
    fn drop(&mut self) {
        self.table.cells().lent.sub();
    }
}

/// A cell lent by a table, until it is dropped, its length the table's to say: a word less than a
/// [`ByteBuf`], for the many that are kept and seldom read (a chain's in each row of a group's
/// members), as each read of its bytes asks the table's record, a line its claims write. Of a table
/// of one task's form it is not `Send`: it belongs to the task that claimed it. Of a table of the
/// atomic form it may be given back on another thread.
pub struct LentCell<F: CellFlag = Cell<bool>> {
    /// The class the cell was lent from, whose memory outlives the claim.
    class: CellClass<F>,
    base: NonNull<u8>,
}

// SAFETY: the bytes are reached only through this claim, which moves with them, and the cell is
// given back by a `Release` swap of an atomic head that the table's claims read with an `Acquire`,
// so the thread that drops the claim need not be the one that took it.
unsafe impl<F: AtomicFlag> Send for LentCell<F> {}

impl<F: CellFlag> LentCell<F> {
    /// The cell's bytes, mutably. The claim is the only way to them, so there is no other reference
    /// to alias.
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: a cell of the class is `size` bytes from `base`, in a table whose memory outlives
        // the claim, lent to this claim alone until it drops, and `&mut self` makes this the only
        // borrow of them.
        unsafe { core::slice::from_raw_parts_mut(self.base.as_ptr(), self.class.size()) }
    }

    /// The cell's bytes.
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: as `as_mut_slice`; `&self` lets the caller hold only shared borrows of them.
        unsafe { core::slice::from_raw_parts(self.base.as_ptr(), self.class.size()) }
    }
}

/// A buffer lent by a [`ByteCells`] table or a [`LentByteCells`] one, until it is dropped: a
/// [`LentCell`] and its length beside it, which a read of its bytes takes from the claim alone. It is
/// `Send` where the cell is.
pub struct ByteBuf<F: CellFlag = Cell<bool>> {
    cell: LentCell<F>,
    /// The length of each cell of the table.
    len: usize,
}

impl<F: CellFlag> ByteBuf<F> {
    /// The buffer's bytes, mutably. The claim is the only way to them, so there is no other
    /// reference to alias.
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: the cell is `len` bytes from its `base` (`Self::len`), lent to this claim alone
        // until it drops, and `&mut self` makes this the only borrow of them.
        unsafe { core::slice::from_raw_parts_mut(self.cell.base.as_ptr(), self.len) }
    }

    /// The buffer's bytes.
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: as `as_mut_slice`; `&self` lets the caller hold only shared borrows of them.
        unsafe { core::slice::from_raw_parts(self.cell.base.as_ptr(), self.len) }
    }

    /// The buffer's first byte and its length, for a user that hands the memory on (a frame
    /// encoded in place). Valid for as long as the claim is.
    pub fn raw(&self) -> (*mut u8, usize) {
        (self.cell.base.as_ptr(), self.len)
    }
}

impl<F: CellFlag> AsRef<[u8]> for ByteBuf<F> {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl<F: CellFlag> AsMut<[u8]> for ByteBuf<F> {
    fn as_mut(&mut self) -> &mut [u8] {
        self.as_mut_slice()
    }
}

impl<F: CellFlag> Drop for LentCell<F> {
    fn drop(&mut self) {
        // The cell's free list takes it back by where it starts: a swap of the head, a `Release`
        // where the head is atomic, so the claim that takes the cell next comes after every write
        // this holder made to the bytes.
        let given = self.class.give_place(self.base);
        debug_assert!(given, "a claim's cell is its table's and held");
    }
}

/// A cell a [`LentByteCells`] table lent ([`LentByteCells::take`]) to a holder that keeps where
/// the cell starts, as the head written at a cell's start does: the table alone, one word, where a
/// [`ByteBuf`] keeps the place and the length beside it. Given back by [`Self::give`] with that
/// place; dropped without it, the cell stays lent.
#[must_use = "the cell stays lent until the claim gives it back"]
pub struct PlaceClaim<F: CellFlag = Cell<bool>> {
    class: CellClass<F>,
}

// SAFETY: as `ByteBuf`'s: the cell is given back by a `Release` swap of an atomic head, so the
// thread that gives it back need not be the one that took it.
unsafe impl<F: AtomicFlag> Send for PlaceClaim<F> {}

impl<F: CellFlag> PlaceClaim<F> {
    /// Give back the cell that starts at `base`, as dropping a [`ByteBuf`] does: `false`,
    /// changing nothing, when no lent cell of the table starts there.
    ///
    /// # Safety
    /// `base` is where the cell this claim took starts, and nothing uses its bytes from here.
    pub unsafe fn give(self, base: NonNull<u8>) -> bool {
        self.class.give_place(base)
    }
}

/// Bytes kept past the call that wrote them, where they were written: the first bytes of a buffer
/// a table lent, whose cell is lent to no other claim until this drops, or a buffer a table of the
/// allocator's buffers lent, out of its table's count until this drops and given back to the
/// allocator then. What reads
/// those bytes where they lie may do so for as long as it holds this. A completed reassembly chain
/// is handed up as one when its staging can give its buffer away (`ChainStaging::keep`), `F` the
/// flag of the table the buffer is a cell of. `Send` where the claim it holds is: a claim of an
/// atomic form moves to another thread with it.
pub struct KeptBytes<F: CellFlag = Cell<bool>> {
    held: Held<F>,
}

/// What keeps the bytes of a [`KeptBytes`] where they lie.
enum Held<F: CellFlag> {
    /// The first `len` bytes of a table's cell.
    Cell { cell: LentCell<F>, len: usize },
    /// A buffer of the allocator a table lent, as long as what it keeps.
    #[cfg(feature = "alloc")]
    Own(F::Own),
}

impl<F: CellFlag> KeptBytes<F> {
    /// The first `len` bytes of `cell`, at most the whole cell.
    pub fn of(cell: LentCell<F>, len: usize) -> Self {
        let len = len.min(cell.class.size());
        Self {
            held: Held::Cell { cell, len },
        }
    }

    /// The bytes of `bytes`, kept where they lie: the buffer moves in, not its bytes, and stays
    /// out of its table until this drops.
    #[cfg(feature = "alloc")]
    pub fn own(bytes: F::Own) -> Self {
        Self {
            held: Held::Own(bytes),
        }
    }

    /// The bytes kept.
    pub fn as_slice(&self) -> &[u8] {
        match &self.held {
            Held::Cell { cell, len } => cell.as_slice().get(..*len).unwrap_or_default(),
            #[cfg(feature = "alloc")]
            Held::Own(bytes) => bytes.kept(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_has_atomic = "8")]
    use core::sync::atomic::AtomicBool;

    /// The bytes asked for, each zero, and `None` where the heap has no room: red if the length
    /// is short of the room reserved, a byte is left unwritten, or a refusal ends the program.
    #[cfg(feature = "alloc")]
    #[test]
    fn zeroed_bytes_are_the_length_asked_each_zero_or_none_past_the_heap() {
        let bytes = zeroed_bytes(17).expect("the heap has room for 17 bytes");
        assert_eq!(bytes.len(), 17);
        assert!(bytes.iter().all(|byte| *byte == 0));
        assert_eq!(zeroed_bytes(0).map(|bytes| bytes.len()), Some(0));
        assert!(zeroed_bytes(usize::MAX).is_none());
    }

    #[test]
    fn a_claim_is_lent_until_it_drops_and_the_table_refuses_past_its_cells() {
        static CELLS: ByteCells<8, 2> = ByteCells::new();
        let mut a = CELLS.claim().expect("first");
        let b = CELLS.claim().expect("second");
        assert_eq!(CELLS.in_use(), 2);
        assert!(CELLS.claim().is_none(), "a third claim is refused");
        a.as_mut_slice()[0] = 7;
        assert_eq!(a.raw().1, 8);
        drop(b);
        assert_eq!(CELLS.in_use(), 1);
        let mut again = CELLS.claim().expect("the freed cell");
        assert_eq!(again.as_mut_slice().len(), 8);
        drop(a);
        drop(again);
        assert_eq!(CELLS.in_use(), 0);
    }

    /// A table in memory a session reserved lends its cells as a `static` one does: each to one
    /// claim until the claim drops, none past its count, through any copy of the handle, and the
    /// bytes of one claim are never another's.
    #[test]
    fn a_lent_table_lends_each_cell_to_one_claim_until_it_drops() {
        let mut memory = Memory::zeroed();
        let table = memory.table::<Cell<bool>>(4, 2);
        assert_eq!((table.size(), table.capacity(), table.in_use()), (4, 2, 0));
        let mut a = table.claim().expect("first");
        let mut b = table.claim().expect("second");
        assert_eq!(table.in_use(), 2);
        assert!(table.claim().is_none(), "a third claim is refused");
        a.as_mut_slice().fill(1);
        b.as_mut_slice().fill(2);
        assert_eq!(a.raw().1, 4);
        assert!(a.as_mut_slice().iter().all(|&x| x == 1));
        drop(b);
        assert_eq!(table.in_use(), 1);
        let copy = table;
        let again = copy
            .claim()
            .expect("the freed cell, through a copy of the handle");
        assert_eq!(table.in_use(), 2, "the copy names the same table");
        drop(again);
        drop(a);
        assert_eq!(table.in_use(), 0);
    }

    /// Memory for a counted table in a test, aligned as an arena's cells are.
    #[repr(C, align(16))]
    struct Aligned<const BYTES: usize = 96>([u8; BYTES]);

    /// A buffer of a counted table is free only once its last holder goes: its link's claim and a
    /// share a payload took each hold it, the other buffer is claimed while it is held, and the
    /// table finds the head of the buffer an address lies in. Turned red by a claim that takes a
    /// buffer whose count is not 0 (`CountCell::take`), or a drop that frees the buffer with a
    /// share left (`CountedBuf`'s drop setting the count to 0).
    #[test]
    fn a_counted_buffer_is_free_only_when_its_last_holder_goes() {
        let mut memory = Aligned([0; 96]);
        let stride = CountedByteCells::<Cell<bool>>::stride_for(32).expect("a small stride");
        assert_eq!(stride, 48, "a head and the buffer, whole heads");
        // SAFETY: two cells of `stride` zero bytes aligned to 16, all in this frame, which outlives
        // the table and every claim of it; nothing else claims from it.
        let table = unsafe {
            CountedByteCells::<Cell<bool>>::within(NonNull::from(&mut memory).cast::<u8>(), 2, 32)
        }
        .expect("buffers of bytes");
        assert_eq!((table.size(), table.capacity(), table.in_use()), (32, 2, 0));

        let mut first = table.claim().expect("the first buffer");
        first.as_mut_slice().fill(7);
        let head = first.head();
        // SAFETY: the head lies in `memory`, which outlives this test's every holder.
        let head_ref = unsafe { head.as_ref() };
        assert_eq!(head_ref.room, 32 | RECEIVE_CELL);
        assert!(!first.is_shared(), "CONTROL: its link alone holds it");
        head_ref.refs.add();
        assert!(first.is_shared(), "a payload's share counts");

        let inside = first.as_slice()[5..].as_ptr();
        assert_eq!(table.head_of(inside), Some(head));
        assert_eq!(
            table.head_of(head.as_ptr().cast::<u8>()),
            None,
            "a head holds no byte"
        );
        assert_eq!(
            table.head_of(first.as_slice().as_ptr().wrapping_add(96)),
            None
        );

        drop(first);
        assert_eq!(
            table.in_use(),
            1,
            "the share holds the buffer its link let go"
        );
        let second = table.claim().expect("the other buffer");
        assert_ne!(second.head(), head);
        assert!(
            table.claim().is_none(),
            "the shared buffer is no one's to claim"
        );

        head_ref.refs.sub();
        let again = table.claim().expect("the buffer its last share let go");
        assert_eq!(again.head(), head);
        assert!(
            again.as_slice().iter().all(|&byte| byte == 7),
            "its bytes are as they were"
        );
        drop((second, again));
        assert_eq!(table.in_use(), 0);
    }

    /// What two holders of one count do to it on two threads, over the model checker's atomics.
    #[cfg(all(feature = "model", any(unix, windows)))]
    struct Shared {
        holders: wz_host_sync::atomic::AtomicUsize,
        /// What each holder wrote before its let-go, with no order of its own.
        wrote: [wz_host_sync::atomic::AtomicUsize; 2],
        /// How many let-gos were told they were the last.
        lasts: wz_host_sync::atomic::AtomicUsize,
    }

    #[cfg(all(feature = "model", any(unix, windows)))]
    impl Shared {
        /// A count of the two holders the threads start with.
        fn held_by_two() -> Self {
            use wz_host_sync::atomic::AtomicUsize;
            Self {
                holders: AtomicUsize::new(2),
                wrote: [AtomicUsize::new(0), AtomicUsize::new(0)],
                lasts: AtomicUsize::new(0),
            }
        }

        /// A holder's let-go, of a count no last holder let go of before: the last finds what both
        /// holders wrote.
        fn let_go(&self) {
            assert_eq!(self.lasts.load(Ordering::Relaxed), 0, "a holder is left");
            if CountCell::let_go(&self.holders) {
                self.lasts.fetch_add(1, Ordering::Relaxed);
                let wrote = self.wrote.each_ref().map(|by| by.load(Ordering::Relaxed));
                assert_eq!(wrote, [1, 1], "the last sees what each holder did");
            }
        }

        /// All one holder does: it writes, makes another holder, and both let go.
        fn hold(&self, by: usize) {
            self.wrote[by].store(1, Ordering::Relaxed);
            self.holders.add();
            self.let_go();
            self.let_go();
        }
    }

    /// Two holders on two threads each write, make another holder and let both go, in every order
    /// of those steps and of what each read of the count may see: one let-go is the last, it sees
    /// both writes, and none comes after it. Turned red by a count of 1 read in no order
    /// (`Relaxed`: the last misses a write), by a let-go told it is the last while another holder
    /// is left (two are), or by a last one not told so (none is).
    #[cfg(all(feature = "model", any(unix, windows)))]
    #[test]
    fn one_let_go_of_holders_on_two_threads_is_the_last_and_sees_what_both_did() {
        wz_host_sync::model::check(|| {
            let shared = Shared::held_by_two();
            wz_host_sync::model::scope(|scope| {
                let other = scope.spawn(|| shared.hold(1));
                shared.hold(0);
                other.join();
            });
            assert_eq!(shared.lasts.load(Ordering::Relaxed), 1, "one is the last");
        });
    }

    /// A payload lent from a counted table names the table only where the count is atomic, so a
    /// holder on another thread may let its share go; a table of one task's cells names none, and
    /// its payloads are copied when kept. The buffer's head is found from the name while another
    /// buffer is free, and a head named itself is that head whatever is free. Turned red by a
    /// `payload_cell` that names a table whose count a share on another thread would race, and by a
    /// `shared_head` that answers with every buffer held.
    #[cfg(target_has_atomic = "8")]
    #[test]
    fn a_payload_names_its_buffer_only_in_a_table_of_atomic_counts() {
        let mut atomic_memory = Aligned([0; 96]);
        let mut cell_memory = Aligned([0; 96]);
        // SAFETY: at most two cells of 48 zero bytes, aligned to 16, in this frame, which outlives
        // each table and every claim of it; nothing else claims from either.
        let (atomic, cells) = unsafe {
            (
                CountedByteCells::<AtomicBool>::within(
                    NonNull::from(&mut atomic_memory).cast::<u8>(),
                    2,
                    32,
                )
                .expect("an atomic table"),
                CountedByteCells::<Cell<bool>>::within(
                    NonNull::from(&mut cell_memory).cast::<u8>(),
                    1,
                    32,
                )
                .expect("a table of cells"),
            )
        };
        let shared = atomic.claim().expect("a buffer");
        let at = shared.as_slice()[4..].as_ptr();
        let named = atomic.payload_cell().expect("a table of atomic counts");
        // SAFETY: the table's own flag.
        let head = |cell: PayloadCell<'_>, at| unsafe { cell.head::<AtomicBool>(at) };
        assert_eq!(head(named, at), Some(shared.head()));
        assert_eq!(head(named, NonNull::dangling().as_ptr()), None);
        let other = atomic.claim().expect("the other buffer");
        assert_eq!(head(named, at), None, "no buffer is left to read into");
        let itself = PayloadCell::of_head(shared.head());
        assert_eq!(head(itself, at), Some(shared.head()));
        drop(other);
        assert_eq!(head(named, at), Some(shared.head()));
        // SAFETY: the words of the two cells above, whose table stands.
        let read = |cell: PayloadCell<'_>| unsafe { PayloadCell::by_table(cell.word()) }.is_some();
        assert!(read(named) && !read(itself));
        assert!(cells.payload_cell().is_none());
    }

    /// A counted table lies in cells of whole heads that each hold a head and the buffer, whatever
    /// the buffer's length, and one of buffers of no bytes, or of more than the address space
    /// holds, is none. Turned red by a stride short of a head and its buffer, whose buffers
    /// would run into the next head, or by a `within` that takes no length.
    #[test]
    fn a_counted_table_lies_in_cells_of_whole_heads() {
        for size in [1, 15, 16, 17, 32, 33] {
            let stride = CountedByteCells::<Cell<bool>>::stride_for(size).expect("a small stride");
            assert_eq!(stride % CELL_HEAD, 0, "whole heads for {size}");
            assert!(stride >= CELL_HEAD + size, "a head and {size} bytes");
        }
        let mut memory = Aligned([0; 96]);
        for size in [0, usize::MAX] {
            // SAFETY: the table refused lays nothing out in `memory`.
            let refused = unsafe {
                CountedByteCells::<Cell<bool>>::within(
                    NonNull::from(&mut memory).cast::<u8>(),
                    1,
                    size,
                )
            };
            assert!(refused.is_none(), "buffers of {size} bytes");
        }
    }

    /// A counted table whose first cell lies apart lends it first and the others one after another
    /// from where they start, and finds an address in the buffer it lies in and in none where it lies
    /// between the two, at the place a cell of the others' run would have before them among those.
    /// Turned red by a buffer lent right past the first, or by an address of another's between them
    /// found in one.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_counted_tables_first_cell_may_lie_apart() {
        let mut memory = Aligned([0; 256]);
        let at = NonNull::from(&mut memory).cast::<u8>();
        // SAFETY: three cells of a head and 16 bytes, the first at the start and the others from byte
        // 128 on, aligned to 16 and zero, all in this frame, which outlives the table and every claim
        // of it.
        let table = unsafe { CountedByteCells::<Cell<bool>>::apart(at, at.add(128), 3, 16) }
            .expect("buffers of bytes");
        let held: std::vec::Vec<_> = (0..3).map(|_| table.claim().unwrap()).collect();
        let start = at.as_ptr() as usize;
        let offsets: std::vec::Vec<_> = held
            .iter()
            .map(|buffer| buffer.as_slice().as_ptr() as usize - start)
            .collect();
        assert_eq!(offsets, [16, 144, 176]);
        assert!(table.claim().is_none(), "every one is held");
        for buffer in &held {
            // SAFETY: the head lies in `memory`, which outlives every holder.
            assert_eq!(unsafe { buffer.head().as_ref() }.room, 16 | RECEIVE_CELL);
            assert_eq!(
                table.head_of(buffer.as_slice().as_ptr()),
                Some(buffer.head())
            );
        }
        for between in [32, 48, 96, 112, 127] {
            let at = at.as_ptr().wrapping_add(between);
            assert_eq!(table.head_of(at), None, "byte {between} is another's");
        }
        assert_eq!(table.head_of(at.as_ptr().wrapping_add(192)), None);

        let mut memory = Aligned([0; 256]);
        let at = NonNull::from(&mut memory).cast::<u8>();
        // SAFETY: as above, of one cell and none past it.
        let one = unsafe { CountedByteCells::<Cell<bool>>::apart(at, at.add(128), 1, 16) }
            .expect("a buffer of bytes");
        let _held = one.claim().expect("the first");
        assert!(
            one.claim().is_none(),
            "no cell where the others would start"
        );
        assert_eq!(one.head_of(at.as_ptr().wrapping_add(144)), None);
    }

    /// A counted table is made over zero memory as it lies: its making writes no head, so a page
    /// of it no claim has taken stays unwritten, and the claim that takes a buffer writes the head
    /// whole, again at each claim. Turned red by a `within` that writes the heads, or by a claim
    /// that leaves the room of the head it took unwritten.
    #[test]
    fn a_counted_tables_heads_are_written_by_the_claims_that_take_them() {
        let mut memory = Aligned([0; 96]);
        // SAFETY: two cells of 48 zero bytes aligned to 16, in this frame, which outlives the
        // table and every claim of it; nothing else claims from it.
        let table = unsafe {
            CountedByteCells::<Cell<bool>>::within(NonNull::from(&mut memory).cast::<u8>(), 2, 32)
        }
        .expect("buffers of bytes");
        let first = table.claim().expect("the first buffer");
        // SAFETY: both heads lie in `memory`, which outlives the references.
        let rooms = || unsafe {
            [
                table.head_at(0).as_ref().room,
                table.head_at(1).as_ref().room,
            ]
        };
        assert_eq!(rooms(), [32 | RECEIVE_CELL, 0], "the claimed head alone");
        drop(first);
        // SAFETY: as above, with no buffer held.
        unsafe { addr_of_mut!((*table.head_at(0).as_ptr()).room).write(0) };
        let again = table.claim().expect("the first buffer again");
        assert_eq!(rooms(), [32 | RECEIVE_CELL, 0], "written at each claim");
        drop(again);
    }

    /// A counted table whose memory waits lends the buffers that are committed first, commits a chunk
    /// where none of them is free, and is dry only while the system has none to give for the next: a
    /// claim made once it has takes one. Turned red by a claim that reads the head of a buffer that
    /// waits, by one that commits while a buffer is free, or by a refusal that stands for good.
    /// A table whose first cell lies apart, committed with what it lies beside, commits those past it
    /// alike: turned red by a count of the column that leaves the first out, or takes it in.
    #[cfg(wz_rows_late)]
    #[test]
    fn a_counted_table_commits_a_buffer_as_a_claim_first_comes_to_it() {
        commits_a_buffer_as_a_claim_first_comes_to_it(0);
        #[cfg(any(unix, windows))]
        commits_a_buffer_as_a_claim_first_comes_to_it(1);
    }

    /// The case above of a table `apart` of whose cells, the first or none, lie apart from its column.
    #[cfg(wz_rows_late)]
    fn commits_a_buffer_as_a_claim_first_comes_to_it(apart: usize) {
        use wz_heap::late_commit::{LateBlock, LateRef, OpenCommit, SharedRef, CHUNK, PAGE};
        std::thread_local! {
            static DOOR: Cell<(bool, usize)> = const { Cell::new((true, 0)) };
        }
        unsafe fn door(_at: NonNull<u8>, bytes: usize) -> bool {
            let (gives, given) = DOOR.get();
            if gives {
                DOOR.set((gives, given + bytes));
            }
            gives
        }
        #[repr(C, align(4096))]
        struct Pages([u8; 64 * PAGE]);
        const COUNT: usize = 40;
        let size = PAGE - CELL_HEAD;
        let mut memory = std::boxed::Box::new(Pages([0; 64 * PAGE]));
        let base = NonNull::from(&mut memory.0).cast::<u8>();
        let account = LateBlock::new(door);
        // SAFETY: the block and the account outlive the walk and what it hands back.
        let rows = unsafe {
            let mut walk = OpenCommit::new(base, 0, LateRef::new(NonNull::from(&account)));
            let rows = walk
                .column_of_many(apart * 2 * PAGE, PAGE, COUNT - apart, 2 - apart)
                .expect("the door answers");
            assert!(walk.finish(64 * PAGE));
            rows
        };
        // SAFETY: the cells are zero, those past the first where it lies apart the column the count was
        // made for, and both outlive the table.
        let table = unsafe {
            #[cfg(any(unix, windows))]
            let table = match apart {
                0 => CountedByteCells::<Cell<bool>>::within(base, COUNT, size),
                _ => CountedByteCells::apart(base, base.add(2 * PAGE), COUNT, size),
            };
            #[cfg(not(any(unix, windows)))]
            let table = CountedByteCells::<Cell<bool>>::within(base, COUNT, size);
            let mut table = table.expect("buffers of bytes");
            table.leave(SharedRef::new(NonNull::from(&rows)));
            table
        };
        let opened = DOOR.get().1;
        let mut held: std::vec::Vec<_> =
            (0..2).map(|_| table.claim().expect("committed")).collect();
        assert_eq!(DOOR.get().1, opened, "nothing committed for the first two");
        assert!(!table.is_dry(), "the system was not asked yet");

        DOOR.set((false, opened));
        assert!(table.claim().is_none(), "the system gives none");
        assert!(table.is_dry());
        held.pop();
        assert!(!table.is_dry(), "one was given back");
        held.push(table.claim().expect("the one given back"));

        DOOR.set((true, opened));
        held.push(table.claim().expect("the system gives again"));
        assert_eq!(
            DOOR.get().1,
            opened + CHUNK,
            "a chunk for the first past them"
        );
        while let Some(more) = table.claim() {
            held.push(more);
        }
        assert_eq!((held.len(), table.in_use()), (COUNT, COUNT));
        assert!(table.is_dry());
        let starts: std::collections::BTreeSet<_> = held
            .iter()
            .map(|buffer| buffer.head.as_ptr() as usize)
            .collect();
        assert_eq!(starts.len(), COUNT, "no two holders share one");
    }

    /// A claimed buffer's room is its cell's past the head, a whole number of heads, where its
    /// length is not one: a payload block's head reads it by the mask it reads its own room by,
    /// and the buffer lends its length alone. Turned red by a claim that writes the buffer's length
    /// as its room.
    #[test]
    fn a_claims_room_is_its_cells_whole_heads() {
        let mut memory = Aligned([0; 96]);
        let stride = CountedByteCells::<Cell<bool>>::stride_for(33).expect("a small stride");
        assert_eq!(stride, 64, "CONTROL: a head and 33 bytes, whole heads");
        // SAFETY: one cell of 64 zero bytes aligned to 16, in this frame, which outlives the table
        // and every claim of it; nothing else claims from it.
        let table = unsafe {
            CountedByteCells::<Cell<bool>>::within(NonNull::from(&mut memory).cast::<u8>(), 1, 33)
        }
        .expect("buffers of bytes");
        let buf = table.claim().expect("the buffer");
        // SAFETY: the head lies in `memory`, which outlives the reference.
        let room = unsafe { table.head_at(0).as_ref().room };
        assert_eq!(room, 48 | RECEIVE_CELL);
        assert_eq!(room & (CELL_HEAD - 1), 0, "whole heads");
        assert_eq!(buf.as_slice().len(), 33, "the buffer's own length lent");
        drop(buf);
    }

    /// Kept bytes are the first bytes of their claim, read where the claim lies, at most the whole
    /// buffer, and the cell is lent to no other claim until they drop. Turned red by a keep that
    /// copies the bytes out or lets the cell go while they are held.
    #[test]
    fn kept_bytes_hold_their_cell_until_they_drop() {
        static CELLS: ByteCells<8, 1> = ByteCells::new();
        let mut buf = CELLS.claim().expect("the cell");
        buf.as_mut_slice()
            .copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let base = buf.raw().0.cast_const();
        let kept = KeptBytes::of(buf.cell, 3);
        assert_eq!(kept.as_slice(), &[1, 2, 3]);
        assert_eq!(kept.as_slice().as_ptr(), base, "read where the claim lies");
        assert!(
            CELLS.claim().is_none(),
            "the cell is lent to no other claim"
        );
        drop(kept);
        let whole = KeptBytes::of(CELLS.claim().expect("the cell, given back").cell, 9);
        assert_eq!(whole.as_slice().len(), 8, "at most the whole buffer");
        assert_eq!(
            whole.as_slice(),
            [1, 2, 3, 4, 5, 6, 7, 8],
            "a cell given back is not written"
        );
    }

    /// Kept bytes of a buffer of the allocator are what was written in it, read where the buffer
    /// lies, and the buffer stays out of its table until they drop. Turned red by a keep that
    /// copies them, or one that gives the buffer back to its table while they are held.
    #[cfg(feature = "alloc")]
    #[test]
    fn kept_bytes_of_an_own_buffer_are_read_where_it_lies() {
        let table: HeapByteCells =
            HeapByteCells::try_new(8, 1).expect("the allocator has the count");
        let mut buf = table.claim().expect("the table's one buffer");
        assert!(buf.append(&[5, 6, 7]), "within the buffer's room");
        let base = buf.as_slice().as_ptr();
        let kept: KeptBytes = KeptBytes::own(buf);
        assert_eq!(kept.as_slice(), &[5, 6, 7]);
        assert_eq!(kept.as_slice().as_ptr(), base, "read where the buffer lies");
        assert_eq!(table.in_use(), 1, "kept, the buffer is out of its table");
        drop(kept);
        assert_eq!(table.in_use(), 0, "let go of, it is the table's again");
    }

    /// A buffer of the allocator's is written within the room it was claimed with and never
    /// grows: a write or a lend past the room is refused and writes nothing, a lent tail is zeroed
    /// and counted as written, and every write lies in the bytes the claim took. Turned red by a
    /// write that grows the buffer (`Vec::extend_from_slice`), a refusal that writes part, or a
    /// tail lent with what lay there before.
    #[cfg(feature = "alloc")]
    #[test]
    fn an_own_buffer_is_written_within_its_room_and_never_grows() {
        let table: HeapByteCells =
            HeapByteCells::try_new(4, 1).expect("the allocator has the count");
        let mut buf = table.claim().expect("the table's one buffer");
        assert!(buf.append(&[5, 6, 7]), "CONTROL: within the room");
        let base = buf.as_slice().as_ptr();
        assert!(!buf.append(&[1, 2]), "past the room");
        assert_eq!(buf.as_slice(), &[5, 6, 7], "a refused write writes nothing");
        assert!(
            buf.lend_tail(2).is_none(),
            "a tail past the room is refused"
        );
        let tail = buf.lend_tail(1).expect("the last byte of the room");
        assert_eq!(tail, &[0], "a lent tail is zeroed");
        tail[0] = 9;
        assert_eq!(buf.as_slice(), &[5, 6, 7, 9], "and counted as written");
        buf.truncate(2);
        assert_eq!(buf.as_slice(), &[5, 6]);
        assert!(buf.append(&[1, 2]), "what was given back is room again");
        assert_eq!(buf.as_slice(), &[5, 6, 1, 2]);
        assert_eq!(
            buf.as_slice().as_ptr(),
            base,
            "every write lies where the claim took it"
        );
    }

    /// A buffer of a growing table takes no room when it is claimed and grows as it is written, up
    /// to the table's bound and no further, its count kept as a table of fixed buffers keeps it.
    /// The CONTROL is a table of fixed buffers of the same bound, which takes the whole room at the
    /// claim. Turned red by a growing claim that reserves the bound (`HeapByteCells::claim`), a
    /// write that does not grow (`OwnBuf::append` without the reserve), or a write past the bound
    /// let through.
    #[cfg(feature = "growing-chains")]
    #[test]
    fn a_growing_buffer_takes_room_as_it_is_written_up_to_its_bound() {
        let fixed: HeapByteCells =
            HeapByteCells::try_new(64, 1).expect("the allocator has the count");
        let claimed = fixed.claim().expect("the fixed table's buffer");
        assert!(
            claimed.bytes.capacity() >= 64,
            "CONTROL: a fixed buffer takes its room at the claim"
        );
        let table: HeapByteCells =
            HeapByteCells::try_growing(64, 1).expect("the allocator has the count");
        let mut buf = table.claim().expect("the growing table's buffer");
        assert_eq!(buf.bytes.capacity(), 0, "no room taken at the claim");
        assert!(table.claim().is_none(), "the count holds");
        let chunk = [7u8; 24];
        assert!(buf.append(&chunk));
        assert!(buf.append(&chunk), "the buffer grows past what it held");
        let tail = buf.lend_tail(16).expect("a tail within the bound");
        tail.fill(3);
        assert_eq!(buf.as_slice().len(), 64);
        assert!(!buf.append(&[1]), "past the bound");
        assert!(buf.lend_tail(1).is_none(), "a tail past the bound");
        assert_eq!(&buf.as_slice()[..48], &[7u8; 48][..]);
        assert_eq!(&buf.as_slice()[48..], &[3u8; 16][..]);
        drop(buf);
        assert_eq!(
            table.in_use(),
            0,
            "dropped, the buffer is the table's again"
        );
    }

    /// A table of the allocator's buffers lends as a lent table does: a buffer of room for its
    /// length to each claim, none past its count while its buffers are out, a buffer given back by
    /// its claim's drop, through any clone of the handle; and a buffer outlives the handle it was
    /// claimed through. The CONTROL is the lent table of the same count, which refuses the same
    /// claim. Turned red by a claim past the count (`HeapByteCells::claim`), a buffer whose drop
    /// gives nothing back (`OwnBuf`'s drop), or a count let go of while a buffer holds it.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_heap_table_lends_as_many_buffers_as_a_lent_table_of_its_count() {
        let mut memory = Memory::zeroed();
        let lent = memory.table::<Cell<bool>>(4, 2);
        let table: HeapByteCells =
            HeapByteCells::try_new(4, 2).expect("the allocator has the count");
        assert_eq!((table.size(), table.capacity(), table.in_use()), (4, 2, 0));
        let (_lent_a, _lent_b) = (lent.claim().expect("first"), lent.claim().expect("second"));
        assert!(
            lent.claim().is_none(),
            "CONTROL: the lent table refuses a third"
        );
        let a = table.claim().expect("first");
        assert!(a.as_slice().is_empty(), "nothing written yet");
        let copy = table.clone();
        let b = copy.claim().expect("second, through a clone of the handle");
        assert_eq!(table.in_use(), 2, "the clone names the same table");
        assert!(table.claim().is_none(), "a third claim is refused");
        drop(a);
        assert_eq!(table.in_use(), 1, "a dropped claim is the table's again");
        drop(copy);
        drop(table);
        assert!(b.as_slice().is_empty(), "the buffer outlives every handle");
        drop(b);
    }

    /// A claim kept past its own life is taken back by the address it starts at, once, and an
    /// address no cell starts at, or a cell not lent, is refused and changes nothing. Turned red
    /// by a release that frees the cell an address merely falls inside.
    #[test]
    fn a_kept_claim_is_taken_back_by_where_it_starts() {
        let mut memory = Memory::zeroed();
        let table = memory.table::<Cell<bool>>(4, 2);
        let first = table.claim().expect("first");
        let second = table.claim().expect("second");
        let (base, _) = second.raw();
        core::mem::forget(second);
        let base = NonNull::new(base).expect("a cell's address");
        // SAFETY: the kept claim is given up here and nothing uses its bytes after.
        unsafe {
            let inside = NonNull::new(base.as_ptr().add(1)).expect("an address");
            assert!(!table.release_at(inside), "no cell starts there");
            assert_eq!(table.in_use(), 2);
            assert!(table.release_at(base));
            assert_eq!(table.in_use(), 1);
            assert!(!table.release_at(base), "a cell not lent is refused");
        }
        drop(first);
        assert_eq!(table.in_use(), 0);
    }

    /// A cell taken with no claim around it is lent from the same free list a claim is, counted
    /// as lent, and taken back by where it starts. Turned red by a take that passes the free list
    /// by, or one that leaves the cell free.
    #[test]
    fn a_taken_cell_is_lent_as_a_claimed_one_is() {
        let mut memory = Memory::zeroed();
        let table = memory.table::<Cell<bool>>(4, 2);
        let (taken, held) = table.take().expect("a free cell");
        let claim = table.claim().expect("the other cell");
        assert_ne!(claim.raw().0, taken.as_ptr());
        assert_eq!(table.in_use(), 2);
        assert!(table.take().is_none(), "two cells, both lent");
        // SAFETY: nothing wrote or reads the taken cell.
        assert!(unsafe { held.give(taken) });
        assert_eq!(table.in_use(), 1);
        let (again, held) = table.take().expect("the cell given back last");
        assert_eq!(again, taken);
        let inside = NonNull::new(again.as_ptr().wrapping_add(1)).expect("an address");
        // SAFETY: no cell starts at `inside`, so nothing is given back, and the cell stays lent.
        assert!(!unsafe { held.give(inside) }, "no cell starts there");
        assert_eq!(table.in_use(), 2);
        // SAFETY: the cell's claim was given up above and nothing uses its bytes.
        assert!(unsafe { table.release_at(again) });
        drop(claim);
        assert_eq!(table.in_use(), 0);
    }

    /// Zeroed memory for a test's lent table, aligned as an arena aligns one and long enough for
    /// the record, the flags and the cells of every table these tests lay in it.
    #[repr(C, align(16))]
    struct Memory([u32; 32]);

    impl Memory {
        const fn zeroed() -> Self {
            Self([0; 32])
        }

        /// The table of `count` cells of `size` bytes laid over this memory.
        fn table<F: CellFlag>(&mut self, size: usize, count: usize) -> LentByteCells<F> {
            // SAFETY: zeroed and aligned, in the test's frame, which outlives the table and every
            // claim of it; its 128 bytes hold each table the tests lay.
            unsafe { LentByteCells::over(NonNull::from(&mut self.0).cast::<u8>(), size, count) }
        }
    }

    /// A claim kept past its life is taken back only by the table that lent it and only where a
    /// lent cell starts: an address before the cells, a cell of another table, the end of the
    /// last cell and a cell not lent are each refused and change nothing. Turned red by a release
    /// that takes back an address it merely bounds, or a cell it never lent.
    #[test]
    fn a_release_by_address_refuses_every_place_but_a_lent_cell_of_its_own() {
        let (mut mine, mut theirs) = (Memory::zeroed(), Memory::zeroed());
        let table = mine.table::<Cell<bool>>(8, 2);
        let other = theirs.table::<Cell<bool>>(8, 2);
        let kept = table.claim().expect("a cell");
        let (base, len) = kept.raw();
        core::mem::forget(kept);
        let base = NonNull::new(base).expect("a cell's address");
        let foreign = other.claim().expect("a cell of the other table");
        let elsewhere = NonNull::new(foreign.raw().0).expect("an address");
        // SAFETY: every address below lies in the two tables' memory; none but the kept claim's
        // is taken back, and its bytes are given up at its release.
        unsafe {
            let before = NonNull::new(base.as_ptr().sub(1)).expect("an address");
            let free_cell = NonNull::new(base.as_ptr().add(len)).expect("an address");
            let past = NonNull::new(base.as_ptr().add(2 * len)).expect("an address");
            assert!(!table.release_at(before), "before the cells");
            assert!(!table.release_at(elsewhere), "a cell of another table");
            assert!(!table.release_at(past), "the end of the last cell");
            assert!(!table.release_at(free_cell), "a cell not lent");
            assert_eq!((table.in_use(), other.in_use()), (1, 1));
            assert!(table.release_at(base));
        }
        assert_eq!(table.in_use(), 0);
        drop(foreign);
        assert_eq!(other.in_use(), 0);
    }

    /// A claim takes the cell given back last, and a table refuses only when every cell is lent;
    /// its record and its links lie in front of its cells in either form, the same bytes. Turned
    /// red by a claim that passes over the head of the free list, or a head that is not one
    /// layout in every form.
    #[test]
    fn a_claim_takes_the_cell_given_back_last() {
        let mut memory = Memory::zeroed();
        let table = memory.table::<Cell<bool>>(4, 3);
        let mut claims: std::vec::Vec<ByteBuf> = core::iter::from_fn(|| table.claim()).collect();
        assert_eq!(claims.len(), 3);
        let (first, last) = (claims[0].raw().0, claims[2].raw().0);
        drop(claims.remove(0));
        drop(claims.pop());
        let again = table.claim().expect("the cell given back last");
        assert_eq!(again.raw().0, last);
        let then = table.claim().expect("the cell given back before it");
        assert_eq!(then.raw().0, first);
        assert!(table.claim().is_none(), "three cells, all lent");
        drop((claims, again, then));
        assert_eq!(table.in_use(), 0);
        assert_eq!(
            [1, 4, 5, 256].map(LentByteCells::head_bytes),
            [32, 32, 48, 32 + 512],
            "a record of 24 bytes and a two-byte link a cell, to sixteen"
        );
        assert_eq!(
            [0, 1, 8, 9, 256].map(LentByteCells::links_bytes),
            [0, 16, 16, 32, 512],
            "the links alone, a record's apart from them, to sixteen"
        );
    }

    /// A table of the atomic form may be shared by threads and its buffers sent to them; one of
    /// one task's form neither, which the compiler holds. Turned red by a class whose handle is
    /// `Send` whatever its head.
    #[cfg(target_has_atomic = "8")]
    #[test]
    fn a_table_of_the_atomic_form_is_shared_by_threads() {
        fn shared<T: Send + Sync>() {}
        fn sent<T: Send>() {}
        shared::<LentByteCells<AtomicBool>>();
        sent::<ByteBuf<AtomicBool>>();
    }

    /// Tables of the atomic form reached by two threads, in every schedule and every store each step
    /// may read that the model checker searches.
    #[cfg(feature = "model")]
    mod schedules {
        use super::*;
        use std::sync::atomic::AtomicUsize as Seen;
        use std::sync::Arc;
        use wz_host_sync::atomic::AtomicBool;
        use wz_host_sync::model::{check, scope, switch_point};

        /// Two threads that claim, write, read back and drop at once never hold the one cell
        /// together: each fills its claim with its own byte and finds only that byte in it before
        /// it lets go, and the cell is free when they are done. The CONTROLs are that a claim was
        /// refused in some schedule and served in another. Turned red by a claim that takes a cell
        /// another holds, or a drop that frees a cell before its holder's writes are done.
        #[test]
        fn threads_that_claim_and_drop_at_once_never_share_a_cell() {
            let claims = Arc::new([Seen::new(0), Seen::new(0)]);
            let counted = Arc::clone(&claims);
            check(move || {
                let mut memory = Memory::zeroed();
                let table = memory.table::<AtomicBool>(8, 1);
                let claim_twice = |id: u8| {
                    for _ in 0..2 {
                        let claim = table.claim();
                        counted[usize::from(claim.is_some())].fetch_add(1, Ordering::Relaxed);
                        let Some(mut claim) = claim else { continue };
                        claim.as_mut_slice().fill(id);
                        switch_point();
                        assert!(
                            claim.as_slice().iter().all(|byte| *byte == id),
                            "a cell held by two claims"
                        );
                    }
                };
                scope(|threads| {
                    threads.spawn(|| claim_twice(1));
                    claim_twice(2);
                });
                assert_eq!(table.in_use(), 0);
                assert!(table.claim().is_some(), "the cell is the table's again");
            });
            assert!(
                claims.iter().all(|seen| seen.load(Ordering::Relaxed) > 0),
                "CONTROL: {claims:?}"
            );
        }

        /// A claim dropped on another thread gives its cell back to the table: a claim made beside
        /// the drop is refused or takes that cell, and one made after it takes it. Turned red by a
        /// claim that does not take the cell's flag, or a drop that does not clear it.
        #[test]
        fn a_table_takes_back_a_cell_given_back_on_another_thread() {
            check(|| {
                let mut memory = Memory::zeroed();
                let table = memory.table::<AtomicBool>(4, 2);
                let a = table.claim().expect("first");
                let b = table.claim().expect("second");
                let (first, given_back) = (a.raw().0 as usize, b.raw().0 as usize);
                assert_ne!(first, given_back, "two claims, two cells");
                assert!(table.claim().is_none(), "a third claim is refused");
                scope(|threads| {
                    threads.spawn(move || drop(b));
                    if let Some(beside) = table.claim() {
                        assert_eq!(beside.raw().0 as usize, given_back);
                    }
                });
                assert_eq!(table.in_use(), 1);
                let again = table.claim().expect("the cell given back");
                assert_eq!(again.raw().0 as usize, given_back);
                assert_eq!(table.in_use(), 2);
                drop((again, a));
                assert_eq!(table.in_use(), 0);
            });
        }

        /// A table of the heap keeps one count of its buffers and its holders while two threads
        /// claim and let go through handles of their own at once, as the faces of one session
        /// stepped on two threads do: each thread holds one buffer at most, so every claim is
        /// served, every buffer is the table's again at the end, and the count still refuses a claim
        /// past it. Turned red by a claim that reads the count and adds to it in two steps
        /// (`HeapByteCells::claim`).
        #[cfg(feature = "alloc")]
        #[test]
        fn a_heap_table_keeps_its_count_across_two_threads() {
            check(|| {
                let table: HeapByteCells<AtomicBool> =
                    HeapByteCells::try_new(4, 2).expect("the allocator has the count");
                let handle = table.clone();
                let claim_twice = |handle: HeapByteCells<AtomicBool>| {
                    for _ in 0..2 {
                        drop(handle.claim().expect("two threads, two buffers"));
                    }
                };
                scope(|threads| {
                    threads.spawn(move || claim_twice(handle));
                    claim_twice(table.clone());
                });
                assert_eq!(table.in_use(), 0, "every buffer is the table's again");
                let (a, b) = (table.claim(), table.claim());
                assert!(a.is_some() && b.is_some(), "the count lends both");
                assert!(table.claim().is_none(), "and refuses a third");
                drop((a, b));
                assert_eq!(table.in_use(), 0, "both given back");
            });
        }
    }

    #[test]
    fn two_claims_never_share_bytes() {
        static CELLS: ByteCells<4, 2> = ByteCells::new();
        let mut a = CELLS.claim().unwrap();
        let mut b = CELLS.claim().unwrap();
        a.as_mut_slice().fill(1);
        b.as_mut_slice().fill(2);
        assert!(a.as_mut_slice().iter().all(|&x| x == 1));
        assert!(b.as_mut_slice().iter().all(|&x| x == 2));
    }

    /// A table of free cells is all zero bytes, so a `static` one lies in `.bss`: its claims write
    /// its record's shape, the type naming it. Turned red by a table made with its shape.
    #[test]
    fn a_static_table_of_free_cells_is_zero_bytes() {
        let cells = ByteCells::<8, 4>::new();
        // SAFETY: the table's own fields, read while nothing claims from it; the bytes between
        // them are padding no value holds.
        let fields = unsafe {
            [
                core::slice::from_raw_parts(cells.record.get().cast::<u8>(), CLASS_RECORD),
                core::slice::from_raw_parts(cells.links.get().cast::<u8>(), 4),
                core::slice::from_raw_parts(cells.cells.0.get().cast::<u8>(), 4 * 8),
            ]
        };
        assert!(fields
            .iter()
            .all(|bytes| bytes.iter().all(|&byte| byte == 0)));
        assert_eq!((cells.capacity(), cells.in_use()), (4, 0));
    }

    /// A lent table hands out its cells in order from zeroed memory, lends a cell given back
    /// once the others are lent, and writes nothing in a cell: its bytes are as the holder left
    /// them. Turned red by a give back or a claim that writes a cell's bytes.
    #[test]
    fn a_lent_table_takes_its_cells_in_order_and_writes_none_of_them() {
        let mut memory = Memory::zeroed();
        let table = memory.table::<Cell<bool>>(8, 3);
        let mut claims: std::vec::Vec<ByteBuf> = core::iter::from_fn(|| table.claim()).collect();
        let starts: std::vec::Vec<usize> =
            claims.iter().map(|claim| claim.raw().0 as usize).collect();
        assert_eq!(claims.len(), 3);
        assert_eq!(starts[1] - starts[0], 8, "in order, one after another");
        assert_eq!(starts[2] - starts[1], 8);
        assert_eq!(
            table.first().map(|first| first.as_ptr() as usize),
            Some(starts[0])
        );
        claims[1].as_mut_slice().fill(9);
        drop(claims.remove(1));
        assert!(table.has_free());
        let again = table.claim().expect("the cell given back");
        assert_eq!(again.raw().0 as usize, starts[1]);
        assert_eq!(again.as_slice(), [9; 8]);
        assert!(table.claim().is_none(), "three cells, all lent");
        assert!(!table.has_free());
    }

    /// A table of no cell lends none, counts none and takes nothing back, and no call writes its
    /// record, which lies in read-only memory. Turned red by a call that reads or writes past the
    /// record of a table of no cell.
    #[test]
    fn a_table_of_no_cell_lends_none_and_writes_nothing() {
        let none = LentByteCells::<Cell<bool>>::none();
        assert!(none.claim().is_none() && none.first().is_none());
        assert_eq!((none.size(), none.capacity(), none.in_use()), (0, 0, 0));
        assert!(!none.has_free());
        let mut cell = [0u32; 1];
        // SAFETY: no cell of the table starts there, so nothing is given back.
        assert!(!unsafe { none.release_at(NonNull::from(&mut cell).cast()) });
        assert_eq!(
            none,
            LentByteCells::none(),
            "every table of none is the one record"
        );
    }
}

/// Claims made and dropped by several threads at once, read by the interpreter alone (the `miri`
/// lane), which runs its threads one at a time by a seeded order and tells a byte two of them reach
/// with nothing between them, or memory given back while a thread still holds it: a fact of the
/// memory the model checker, which sees the atomics and not the bytes, cannot see. Clippy compiles it
/// too, so it is kept.
#[cfg(all(test, target_has_atomic = "8"))]
#[cfg(any(miri, clippy))]
mod interpreted {
    use core::ptr::NonNull;
    use core::sync::atomic::AtomicBool;

    use super::LentByteCells;

    /// Zeroed memory for a lent table, aligned as an arena aligns one.
    #[repr(C, align(16))]
    struct Memory([u32; 32]);

    /// Turned red by a claim that takes a cell another thread holds, or a drop that frees a cell
    /// before its holder's writes are done.
    #[test]
    fn threads_that_claim_and_drop_at_once_race_on_no_byte() {
        const CLAIMS: usize = 16;
        let mut memory = Memory([0; 32]);
        // SAFETY: zeroed and aligned, in the test's frame, which outlives the table and every claim
        // of it; its 128 bytes hold a table of two cells of 8 bytes.
        let table: LentByteCells<AtomicBool> =
            unsafe { LentByteCells::over(NonNull::from(&mut memory.0).cast::<u8>(), 8, 2) };
        std::thread::scope(|scope| {
            for id in 1..=3u8 {
                scope.spawn(move || {
                    let mut taken = 0;
                    while taken < CLAIMS {
                        if let Some(mut claim) = table.claim() {
                            claim.as_mut_slice().fill(id);
                            assert!(claim.as_slice().iter().all(|byte| *byte == id));
                            taken += 1;
                        }
                        std::thread::yield_now();
                    }
                });
            }
        });
        assert_eq!(table.in_use(), 0);
    }

    /// Turned red by counts of one task's form under an atomic flag, or a count freed while a
    /// thread's buffer still names it.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_heap_table_let_go_of_by_two_threads_is_freed_once() {
        const CLAIMS: usize = 16;
        let table = super::HeapByteCells::<AtomicBool>::try_new(4, 2).expect("the count's room");
        std::thread::scope(|scope| {
            for _ in 0..2 {
                let handle = table.clone();
                scope.spawn(move || {
                    for _ in 0..CLAIMS {
                        let mut claim = handle.claim().expect("two threads, two buffers");
                        assert!(claim.append(&[7; 4]), "the claimed room");
                    }
                });
            }
            drop(table);
        });
    }
}
