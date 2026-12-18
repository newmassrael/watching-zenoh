// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The column and the keys of the on-use policy (`OnUse`): memory a
//! table takes from the allocator at its first value, all of it at once, and never moves after.
//!
//! # The column
//!
//! A [`FirstUse`] is made with its count and no memory. The count is kept as how far it lies under
//! the build's bound, so a column of all zero bytes is an empty one of the build's bound
//! ([`ZeroEmpty`]): a zeroed block holds such columns as the session's open would make them, with
//! nothing written. Its first value takes all its count's rows
//! in one allocation, taken and given back by one body for every row type (`take_column`,
//! `give_rows`); it never grows, so a row stays where it was put while it stands, and a value past
//! the count, or one the allocator refuses, is handed back as a value past a fixed table's capacity
//! is. A column never pushed to takes nothing, and a read, a removal or a clear takes nothing either.
//!
//! # The rows of a table
//!
//! A slot map's rows are a [`PagedRows`]: pages taken as a row first reaches each, the list of
//! their places taken with the first. The first page holds one row and each page after it twice the
//! rows of the one before, up to the most rows a power of two counts that fit in one page of memory
//! (`PAGE_BYTES`), which every page after holds. A table of a large count so takes one row at its
//! first row, not all of them nor a whole page, a table that fills takes as few pages as one of
//! full pages would less a few small ones, and its rows still never move. Its metadata column, a
//! word a row, is a [`FirstUse`].
//!
//! # The keys
//!
//! A [`HeapKey`] is one allocation of its own: a header (how many keys hold it, its length and the
//! budget it is counted against) and its bytes. A clone is one holder more and takes nothing; the
//! last holder's drop gives the allocation back, and its bytes to the budget. A key is counted
//! against the session's [`KeyBudget`] as the block the session's key arena would give it
//! ([`block_bytes`]), so a budget of `KEY_ARENA_BYTES` refuses a key where an arena of those bytes
//! whose keys left no free block between them would refuse it, and a key past the session's
//! `MAX_KEYEXPR_BYTES` is too long on both.
//!
//! # One thread
//!
//! As the key arena's, the counts are cells: a [`HeapKey`] and the [`BudgetKeys`] a table holds are
//! neither `Send` nor `Sync`, and are reached by the one thread that holds the session's state. A
//! budget its owner keeps behind a lock is checked as the arena is, in a build with debug
//! assertions: a key counted against it made, shared or let go of with that lock not held fails at
//! once ([`KeyBudget::guard_by_owner_lock`]).
//!
//! # Lifetime
//!
//! Every key points at the budget it is counted against, which neither moves nor is let go of while
//! a key of it lives ([`KeyBudget::keys`]), as a key of the arena points at the arena.

use core::alloc::Layout;
use core::cell::Cell;
use core::fmt;
use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ops::Deref;
use core::ptr::NonNull;
#[cfg(debug_assertions)]
use core::sync::atomic::{AtomicBool, Ordering};

use crate::bounded::{
    drop_row, drop_rows, ByteBacking, CapacityFull, KeyBacking, KeyMaker, KeyUnkept, SeqBacking,
    ZeroEmpty,
};
#[cfg(debug_assertions)]
use crate::key_arena::OwnerLock;
use crate::key_arena::{block_bytes, KeyCounts};
use crate::limit_binding::Quota;
use crate::limits::{MaxKeyexprBytesHeld, SessionLimits};
use crate::row_pool::PeerSlot;

/// The allocation of `rows` rows of `size` bytes each, aligned to `align`; `None` past the address
/// space.
fn rows_layout(size: usize, align: usize, rows: usize) -> Option<Layout> {
    Layout::from_size_align(size.checked_mul(rows)?, align).ok()
}

// The one body the policy takes and gives back its memory through (a column's rows, a key, a place
// a session takes of its own), the heap's for the cooperative runtime and the engine too, so each
// of them is a call of it and not a copy of the allocator's entry. A value owned in one of its
// blocks is re-exported for a crate that names the body only through this policy.
pub use wz_heap::Block;
use wz_heap::{give_block, take_block};

/// The memory of `rows` rows of `size` bytes each, aligned to `align`: one block
/// ([`take_block`]), or `None` where the allocator refuses it, where it is past the address space,
/// or where it is of no bytes (a column of no rows, or of rows of no bytes, takes no memory).
fn take_rows(size: usize, align: usize, rows: usize) -> Option<NonNull<u8>> {
    take_block(rows_layout(size, align, rows)?, false)
}

/// Give back the memory [`take_rows`] took for the same `size`, `align` and `rows`.
///
/// # Safety
/// `at` is what `take_rows` answered for these three, given back once and read by nothing after.
unsafe fn give_rows(at: NonNull<u8>, size: usize, align: usize, rows: usize) {
    if let Some(layout) = rows_layout(size, align, rows) {
        // SAFETY: the caller's contract: `take_rows` took `at` with this layout.
        unsafe { give_block(at, layout) };
    }
}

/// Take a column's rows into `rows`, `count` rows of `size` bytes aligned to `align` at once,
/// and say whether they are taken: rows of no bytes take none and are marked taken by a dangling
/// place, and `false`, nothing taken, where the allocator refuses. One body for every row type,
/// out of line, so a push inlines one compare and reaches it by a call only at its column's first
/// value.
#[inline(never)]
fn take_column(rows: &mut Option<NonNull<u8>>, size: usize, align: usize, count: usize) -> bool {
    if size == 0 {
        *rows = Some(NonNull::dangling());
        return true;
    }
    *rows = take_rows(size, align, count);
    rows.is_some()
}

/// The most values a column of the build's `n` holds: `n`, at most what a `u32` counts.
const fn bound_of(n: usize) -> u32 {
    if n > u32::MAX as usize {
        u32::MAX
    } else {
        n as u32
    }
}

/// Room for one value after the last of the column at `column`, whatever its row type and bound:
/// its rows taken now where none were, all of its count at once, as its first push takes them.
/// `false`, nothing taken, past its count or where the allocator refuses. What a body compiled once
/// for every row type asks of each of two columns it grows as one, before it puts a row in either.
///
/// # Safety
/// `column` points at a live [`FirstUse`] of some `T` and `N`, reached by nothing else during the call, whose
/// `N` is `n` and whose `T` is `size` bytes, not zero, aligned to `align`.
pub(crate) unsafe fn room_for_one_erased(
    column: NonNull<u8>,
    n: usize,
    size: usize,
    align: usize,
) -> bool {
    let column = column.cast::<FirstUse<u8, 0>>().as_ptr();
    // SAFETY: the caller's contract. `FirstUse` is `repr(C)` of fields of no row type, so they lie
    // at the same offsets whatever its row type and bound, and the rows' field is the same type in
    // every one; they are reached through the raw pointer, so no column of another type is named.
    let (len, lowered, rows) = unsafe { ((*column).len, (*column).lowered, &mut (*column).rows) };
    // `lowered` never passes the bound.
    let count = bound_of(n).wrapping_sub(lowered);
    if len >= count {
        return false;
    }
    rows.is_some() || take_column(rows, size, align, count as usize)
}

/// Write one value after the last of the column at `column` by `write`, and count it: the column's
/// first row and the values it holds after. One body for every row type, as
/// [`room_for_one_erased`] is.
///
/// # Safety
/// As [`room_for_one_erased`]'s, with room made for the value by it, and no value put in the
/// column since; `write` writes a whole `T` at the place it is handed and does not unwind.
pub(crate) unsafe fn push_one_erased(
    column: NonNull<u8>,
    size: usize,
    write: unsafe fn(NonNull<u8>),
) -> (NonNull<u8>, usize) {
    let column = column.cast::<FirstUse<u8, 0>>().as_ptr();
    // SAFETY: the caller's contract, the fields reached as in `room_for_one_erased`. Room was made,
    // so the rows are taken and the row at `len` is under the count, the column's and free; rows of
    // some bytes are taken as one block, so the place lies in it.
    unsafe {
        let len = (*column).len;
        let first = (*column).rows.unwrap_unchecked();
        write(first.add((len as usize).wrapping_mul(size)));
        (*column).len = len.wrapping_add(1);
        (first, len.wrapping_add(1) as usize)
    }
}

/// The rows of the column at `column`, `None` before its first value took them, and the values it
/// holds, whatever its row type and bound: what a body compiled once for every row type reads a
/// table's columns by, as [`room_for_one_erased`] grows them.
///
/// # Safety
/// `column` points at a live [`FirstUse`] of some `T` and `N`, which nothing changes during the
/// call.
pub(crate) unsafe fn first_erased(column: NonNull<u8>) -> (Option<NonNull<u8>>, usize) {
    let column = column.cast::<FirstUse<u8, 0>>().as_ptr();
    // SAFETY: the caller's contract, the fields reached as in `room_for_one_erased`.
    unsafe { ((*column).rows, (*column).len as usize) }
}

/// The sequence of the on-use policy: at most `count` values, at most `N`, in rows taken from the
/// allocator at the first value, all at once (see the module).
// `repr(C)`: its fields are of no row type, so they lie at the same offsets for every `T` and `N`,
// and one body grows a column of any of them by its rows' size (`room_for_one_erased`).
#[repr(C)]
pub struct FirstUse<T, const N: usize> {
    /// The rows, once the first value took them (`take_column`, which knows no row type): `None`
    /// before, and a dangling mark for rows of no bytes, which take none.
    rows: Option<NonNull<u8>>,
    /// The rows that hold values: never more than the count.
    len: u32,
    /// How many rows the count lies under the build's bound ([`Self::BOUND`]), never more than the
    /// bound: zero for a column of the bound, so all zero bytes are an empty column of `N`. The
    /// count is the rows the first value takes, and the most values the column holds.
    lowered: u32,
    _owns: PhantomData<T>,
}

// SAFETY: zero bytes are no rows taken (`None`), no value held and a count of the build's bound;
// a column that took no rows and holds no value gives nothing back.
unsafe impl<T, const N: usize> ZeroEmpty for FirstUse<T, N> {}

// SAFETY: the column owns its values and the rows it took, which nothing else reaches, as a `Vec`
// owns its buffer: it may move to another thread when its values may, and be shared when they may be.
unsafe impl<T: Send, const N: usize> Send for FirstUse<T, N> {}
// SAFETY: as `Send`: a shared column hands out shared references to its values only.
unsafe impl<T: Sync, const N: usize> Sync for FirstUse<T, N> {}

impl<T, const N: usize> FirstUse<T, N> {
    /// The most values a column holds: the build's `N`, at most what a `u32` counts.
    const BOUND: u32 = bound_of(N);

    /// A column of at most `rows` values, held to the build's `N`, that has taken no memory; one
    /// of `N` rows is all zero bytes.
    pub const fn counted(rows: usize) -> Self {
        Self {
            rows: None,
            len: 0,
            lowered: Self::lowered_by(rows),
            _owns: PhantomData,
        }
    }

    /// How far a count of `rows`, held to the bound, lies under the bound.
    const fn lowered_by(rows: usize) -> u32 {
        let count = if rows < Self::BOUND as usize {
            rows as u32
        } else {
            Self::BOUND
        };
        // `count` is at most the bound, chosen above.
        Self::BOUND.wrapping_sub(count)
    }

    /// Hold the column to at most `rows` values, under the build's `N`: what an open writes over a
    /// column where it lies, whose zero bytes are a column of the bound. A column that took its rows
    /// keeps the count they were taken for, which their give-back reads.
    pub fn count_to(&mut self, rows: usize) {
        debug_assert!(
            self.rows.is_none(),
            "a column is counted before its first value takes its rows"
        );
        if self.rows.is_some() {
            return;
        }
        self.lowered = Self::lowered_by(rows);
    }

    /// Whether the column took its rows.
    pub fn holds_rows(&self) -> bool {
        self.rows.is_some()
    }

    /// The most values the column holds.
    pub fn count(&self) -> usize {
        // `lowered` never passes the bound.
        Self::BOUND.wrapping_sub(self.lowered) as usize
    }

    /// The rows that hold values.
    #[inline(always)]
    fn len(&self) -> usize {
        self.len as usize
    }

    /// The first row: aligned and not null before the rows are taken too, when no value lies there,
    /// and for rows of no bytes, whose mark is no place of a `T`.
    #[inline(always)]
    fn base(&self) -> NonNull<T> {
        match self.rows {
            Some(rows) if core::mem::size_of::<T>() != 0 => rows.cast::<T>(),
            _ => NonNull::dangling(),
        }
    }

    /// Room for `more` values after the last: the column's rows, taken now where none were, and as
    /// many of them free. `false`, nothing taken, past the count or where the allocator refuses.
    #[inline]
    fn room_for(&mut self, more: usize) -> bool {
        // `len` never passes `count`.
        if more > self.count().wrapping_sub(self.len()) {
            return false;
        }
        if more == 0 || self.rows.is_some() {
            return true;
        }
        let count = self.count();
        take_column(
            &mut self.rows,
            core::mem::size_of::<T>(),
            core::mem::align_of::<T>(),
            count,
        )
    }

    /// The next row, for `write` to build a value in where the column keeps it, counted as held
    /// once `write` returns, and the value built: the column's rows taken now where none were, as a
    /// push takes them. `None`, `write` not called, past the count or where the allocator refuses
    /// the rows. For a value too large to be one of its own in a frame.
    ///
    /// # Safety
    /// `write` leaves a whole `T` in the row it is handed, and does not unwind.
    pub unsafe fn push_in_place(
        &mut self,
        write: impl FnOnce(&mut MaybeUninit<T>),
    ) -> Option<&mut T> {
        if !self.room_for(1) {
            return None;
        }
        // SAFETY: `len < count` and the rows are taken (`room_for`), so the row at `len` is the
        // column's and holds no value; a `MaybeUninit<T>` has the layout of `T`.
        let row = unsafe {
            &mut *self
                .base()
                .as_ptr()
                .add(self.len())
                .cast::<MaybeUninit<T>>()
        };
        write(&mut *row);
        self.len = self.len.wrapping_add(1);
        // SAFETY: the caller's contract: `write` left a whole value in the row.
        Some(unsafe { row.assume_init_mut() })
    }

    /// Drop the values from `len` on. The length is shortened first, so a value whose drop panics
    /// leaks the ones after it rather than letting them be dropped twice.
    fn drop_from(&mut self, len: usize) {
        if len >= self.len() {
            return;
        }
        // `len < self.len`, checked above.
        let tail = self.len().wrapping_sub(len);
        // Below the length, which is a `u32`.
        self.len = len as u32;
        if !core::mem::needs_drop::<T>() {
            return;
        }
        // SAFETY: the `tail` rows from `len` held values of `T`, `size_of::<T>()` bytes apart, which
        // the length no longer covers, so each is dropped here once, by `drop_row::<T>`.
        unsafe {
            drop_rows(
                self.base().as_ptr().add(len).cast::<u8>(),
                tail,
                core::mem::size_of::<T>(),
                drop_row::<T>,
            );
        }
    }
}

impl<T, const N: usize> Drop for FirstUse<T, N> {
    fn drop(&mut self) {
        // SAFETY: the first `len` rows hold values, and nothing reads them after; the rows were
        // taken by `take_column` for the column's count, which never changes, or not at all
        // (`None`), and the place handed is the column's base, aligned for `T` for rows of no
        // bytes too.
        unsafe {
            drop_column(
                self.rows.map(|_| self.base().cast::<u8>()),
                0,
                self.len(),
                self.count(),
                RowFacts::of::<T>(),
            );
        }
    }
}

/// What the one drop of a column ([`drop_column`]) needs of its rows' type: one constant for each
/// type ([`RowFacts::of`]), so a column's drop hands the body one address for all three.
struct RowFacts {
    /// The bytes of a row, which are also the stride between two.
    size: usize,
    /// The alignment the rows were taken with.
    align: usize,
    /// The drop of one row; `None` for a type with no drop, whose rows are given back unread.
    drop: Option<unsafe fn(*mut u8)>,
}

impl RowFacts {
    /// The facts of rows of `T`.
    const fn of<T>() -> &'static Self {
        const {
            &Self {
                size: core::mem::size_of::<T>(),
                align: core::mem::align_of::<T>(),
                drop: if core::mem::needs_drop::<T>() {
                    Some(drop_row::<T> as unsafe fn(*mut u8))
                } else {
                    None
                },
            }
        }
    }
}

/// Drop the values in rows `from..to` of a column and give its rows back; nothing where it took
/// none (`rows` is `None`). One body for every row type, out of line, as `take_column` takes the
/// rows: the drop of a column, of its iterator, and the drop glue of a table of columns each make
/// one call where they inlined a walk and a give-back of their own.
///
/// # Safety
/// `rows` is the column's first row, aligned for the type `row` describes (rows of no bytes
/// too), and taken by `take_column` for `count` rows of it, or `None`; rows `from..to` hold
/// values, which nothing reads after; the rows are given back once and read by nothing after.
#[inline(never)]
unsafe fn drop_column(
    rows: Option<NonNull<u8>>,
    from: usize,
    to: usize,
    count: usize,
    row: &RowFacts,
) {
    let Some(rows) = rows else {
        return;
    };
    if let Some(drop_one) = row.drop {
        // SAFETY: the caller's contract: rows `from..to` lie within the column's `count` rows, so
        // the first of them is within its allocation, or is the aligned base where rows are of no
        // bytes; each holds a value `drop_one` drops, `size` bytes apart.
        unsafe {
            drop_rows(
                rows.as_ptr().add(from.wrapping_mul(row.size)),
                to.wrapping_sub(from),
                row.size,
                drop_one,
            );
        }
    }
    // Rows of no bytes, or none, took no memory.
    if row.size != 0 && count != 0 {
        // SAFETY: the caller's contract: `take_rows` answered `rows` for these three.
        unsafe { give_rows(rows, row.size, row.align, count) };
    }
}

/// The bytes a page of a paged column ([`PagedRows`]) holds at most: one page of the system's
/// memory, so a table's first row takes a page of its rows and not all of its count.
pub(crate) const PAGE_BYTES: usize = 4096;

/// The exponent of [`PAGE_BYTES`], a power of two.
const PAGE_SHIFT: u32 = {
    assert!(PAGE_BYTES.is_power_of_two());
    PAGE_BYTES.trailing_zeros()
};

/// How many rows of `size` bytes, a byte at least, a full page of a paged column holds, as a power
/// of two's exponent: the most that fit in [`PAGE_BYTES`], and one for a row as large or larger,
/// so a place's page and its place in it are read off its bits ([`page_of`]).
#[inline(always)]
pub(crate) const fn page_shift(size: usize) -> u32 {
    // The power of two under `PAGE_BYTES / size` is the page's exponent less the bits of `size`
    // rounded up to a power of two, the log of `2 * size - 1`: no division and no test of zero
    // (the `| 1`, which changes no odd number), as a body handed a row's bytes at run time reads
    // it at every row it finds.
    let bits = (size.wrapping_mul(2).wrapping_sub(1) | 1).ilog2();
    PAGE_SHIFT.saturating_sub(bits)
}

/// The page the row `at` of a paged column lies in, and its place in that page, full pages of
/// `1 << shift` rows: the page `page` holds `1 << min(page, shift)` rows ([`page_size`]).
///
/// Counted from one, the rows before a page that doubles the one before it are one less than a
/// power of two, so a row's page is the log of its count and its place the bits under that power;
/// past the pages that double, every page is full, and a row's page is read off the bits above a
/// full page's. No division and no table, as a row is found at every read of a table.
#[inline(always)]
pub(crate) const fn page_of(at: usize, shift: u32) -> (usize, usize) {
    let counted = at.wrapping_add(1);
    // The `| 1` changes no log of a count of one or more, and spares the test of zero.
    let log = (counted | 1).ilog2();
    let bits = if log < shift { log } else { shift };
    let page = (bits as usize).wrapping_add((counted >> shift).saturating_sub(1));
    (page, counted & (1_usize << bits).wrapping_sub(1))
}

/// [`page_of`] for rows of `size` bytes, a byte at least, its full page [`page_shift`]'s: out of
/// line, the one body every read of a paged column finds a row's page by, so a read is a call
/// where the page's math would be written out at each.
#[inline(never)]
pub(crate) fn locate_row(at: usize, size: usize) -> (usize, usize) {
    page_of(at, page_shift(size))
}

/// The most rows the page `page` of a paged column holds, full pages of `1 << shift` rows: one in
/// the first, twice the one before in each after it, up to a full page.
#[inline(always)]
pub(crate) const fn page_size(page: usize, shift: u32) -> usize {
    1_usize
        << if page < shift as usize {
            page as u32
        } else {
            shift
        }
}

/// The first row of the page `page` of a paged column, full pages of `1 << shift` rows.
const fn page_first(page: usize, shift: u32) -> usize {
    page_size(page, shift)
        .wrapping_mul(1_usize.wrapping_add(page.saturating_sub(shift as usize)))
        .wrapping_sub(1)
}

/// How many pages a paged column of `count` rows lists, full pages of `1 << shift` rows.
const fn pages_of(count: usize, shift: u32) -> usize {
    if count == 0 {
        0
    } else {
        page_of(count.wrapping_sub(1), shift).0.wrapping_add(1)
    }
}

/// How many rows the page `page` of a paged column of `count` rows holds: its size
/// ([`page_size`]) but the last, which holds what is left, so the column takes no row past its
/// count.
const fn page_rows(count: usize, shift: u32, page: usize) -> usize {
    let left = count.saturating_sub(page_first(page, shift));
    let size = page_size(page, shift);
    if left < size {
        left
    } else {
        size
    }
}

/// The layout of the list of a paged column's pages: a place for each, none at first.
fn list_layout(pages: usize) -> Option<Layout> {
    Layout::array::<Option<NonNull<u8>>>(pages).ok()
}

/// The block a paged column takes at its first row: the list of its `pages` places, and after it
/// its first page, `rows` rows of `size` bytes aligned to `align`, and where that page lies in
/// the block. One allocation, so a table's first row takes as many as when its rows were taken
/// whole. `None` past the address space.
fn head_layout(pages: usize, size: usize, align: usize, rows: usize) -> Option<(Layout, usize)> {
    list_layout(pages)?
        .extend(rows_layout(size, align, rows)?)
        .ok()
}

/// The rows' column of a slot map of the on-use policy: at most `count` rows, at most `N`, kept
/// in pages that double from one row to [`page_shift`]'s full page ([`page_of`]), taken from the
/// allocator as a row first reaches each, the list of their places taken with the first, in its
/// block ([`head_layout`]). A page once taken is neither moved nor grown, so a row stays where it
/// was put while it stands, and its place is its page's place and its own in it, one load and the
/// bits of its index away ([`crate::slot_map::Paged`]). Its count and its zero bytes
/// are a [`FirstUse`]'s: all zero bytes are an empty column of the build's bound.
// `repr(C)`: its fields are of no row type, so they lie at the same offsets for every `T` and `N`,
// and one body grows a column of any of them by its rows' size (`room_for_one_paged`).
#[repr(C)]
pub struct PagedRows<T, const N: usize> {
    /// The list of the pages' places, once the first row took it: `None` before; a place is
    /// `None` until a row reaches its page.
    pages: Option<NonNull<Option<NonNull<u8>>>>,
    /// The rows that hold values: never more than the count.
    len: u32,
    /// How many rows the count lies under the build's bound, as a [`FirstUse`]'s.
    lowered: u32,
    _owns: PhantomData<T>,
}

// SAFETY: zero bytes are no list taken (`None`), no value held and a count of the build's bound; a
// column that took no list holds no page and gives nothing back.
unsafe impl<T, const N: usize> ZeroEmpty for PagedRows<T, N> {}

// SAFETY: the column owns its values and the pages it took, which nothing else reaches, as a `Vec`
// owns its buffer.
unsafe impl<T: Send, const N: usize> Send for PagedRows<T, N> {}
// SAFETY: as `Send`: a shared column hands out shared references to its values only.
unsafe impl<T: Sync, const N: usize> Sync for PagedRows<T, N> {}

impl<T, const N: usize> PagedRows<T, N> {
    /// The most values a column holds: the build's `N`, at most what a `u32` counts.
    const BOUND: u32 = bound_of(N);

    /// How many rows a full page holds, as a shift. A row of no bytes is refused by the compiler: a
    /// slot map's rows are an `Option` of its type, of a byte at least.
    pub(crate) const SHIFT: u32 = {
        assert!(
            core::mem::size_of::<T>() != 0,
            "a paged column of rows of no bytes"
        );
        page_shift(core::mem::size_of::<T>())
    };

    /// A column of at most `rows` values, held to the build's `N`, that has taken no memory; one of
    /// `N` rows is all zero bytes.
    pub const fn counted(rows: usize) -> Self {
        Self {
            pages: None,
            len: 0,
            lowered: FirstUse::<T, N>::lowered_by(rows),
            _owns: PhantomData,
        }
    }

    /// Hold the column to at most `rows` values, as [`FirstUse::count_to`] holds one: a column that
    /// took its list keeps the count it was taken for.
    pub fn count_to(&mut self, rows: usize) {
        debug_assert!(
            self.pages.is_none(),
            "a column is counted before its first value takes its pages"
        );
        if self.pages.is_none() {
            self.lowered = FirstUse::<T, N>::lowered_by(rows);
        }
    }

    /// Whether the column took the list of its pages.
    pub fn holds_rows(&self) -> bool {
        self.pages.is_some()
    }

    /// The most values the column holds.
    pub fn count(&self) -> usize {
        // `lowered` never passes the bound.
        Self::BOUND.wrapping_sub(self.lowered) as usize
    }

    /// The rows that hold values.
    pub fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether no row holds a value.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The list of the pages' places, once taken, as the places of pages made: what a column's
    /// rows are read through.
    pub(crate) fn list(&self) -> Option<NonNull<NonNull<u8>>> {
        self.pages.map(NonNull::cast)
    }

    /// The place of the row `at`, among the rows the column made room for.
    fn place(&self, at: usize) -> Option<NonNull<T>> {
        let list = self.pages?;
        let (page, slot) = locate_row(at, core::mem::size_of::<T>());
        // SAFETY: the list holds a place for each of the count's pages, and `at` is under the count.
        let page = unsafe { list.as_ptr().add(page).read() }?;
        // SAFETY: the page was taken for its rows, and `at`'s place in it is under them.
        Some(unsafe { page.cast::<T>().add(slot) })
    }

    /// Room for one value after the last, its page and the list taken now where they were not:
    /// `false`, nothing taken, past the count or where the allocator refuses.
    pub fn room_for_one(&mut self) -> bool {
        // SAFETY: the column is a live `PagedRows` of `T` and `N`, reached by `&mut self` alone,
        // its rows `T`s, of some bytes (`SHIFT`).
        unsafe {
            room_for_one_paged(
                NonNull::from(self).cast(),
                N,
                core::mem::size_of::<T>(),
                core::mem::align_of::<T>(),
            )
        }
    }

    /// Put `value` after the last row; refused, handing it back, where no room was made for it
    /// ([`Self::room_for_one`]).
    pub fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        let at = self.len();
        // The count first: the list holds no place past its pages.
        let Some(place) = (at < self.count()).then(|| self.place(at)).flatten() else {
            return Err(CapacityFull(value));
        };
        // SAFETY: the row at `len` is the column's, under the count, and holds no value.
        unsafe { place.as_ptr().write(value) };
        self.len = self.len.wrapping_add(1);
        Ok(())
    }
}

// A member table's rows up to its bound, made on use (`crate::table_growth::OnUseTable`): the rows
// that hold values are the rows made, each where its page put it.
impl<T, const N: usize> crate::table_growth::FixedRows<T> for PagedRows<T, N> {
    const ON_USE: bool = true;

    unsafe fn init_in(place: &mut MaybeUninit<Self>, _init: impl FnMut(&mut MaybeUninit<T>)) {
        place.write(Self::counted(N));
    }

    fn made(&self) -> usize {
        self.len()
    }

    fn get(&self, at: usize) -> Option<&T> {
        // SAFETY: the column is a live `PagedRows` of `T`, which nothing changes while it is
        // borrowed; a row it finds holds a value, in a page the column owns, borrowed with it.
        unsafe {
            row_paged(NonNull::from(self).cast(), at, core::mem::size_of::<T>())
                .map(|row| &*row.cast::<T>().as_ptr())
        }
    }

    fn get_mut(&mut self, at: usize) -> Option<&mut T> {
        // SAFETY: as `get`'s, the column borrowed exclusively.
        unsafe {
            row_paged(
                NonNull::from(&mut *self).cast(),
                at,
                core::mem::size_of::<T>(),
            )
            .map(|row| &mut *row.cast::<T>().as_ptr())
        }
    }

    // A walk reads each row by the one body that finds a row (`row_paged`): a walk of a slice per
    // page is a nested loop at every walk, each larger than the call.
    fn iter<'r>(&'r self) -> impl Iterator<Item = &'r T>
    where
        T: 'r,
    {
        (0..self.len()).filter_map(move |at| self.get(at))
    }

    fn iter_mut<'r>(&'r mut self) -> impl Iterator<Item = &'r mut T>
    where
        T: 'r,
    {
        let column = NonNull::from(&mut *self).cast::<u8>();
        (0..self.len()).filter_map(move |at| {
            // SAFETY: the column is borrowed exclusively for the walk and no row is put meanwhile;
            // each row under the length holds a value in a page the column owns, and each index is
            // reached once, so no two of the references alias.
            unsafe {
                row_paged(column, at, core::mem::size_of::<T>())
                    .map(|row| &mut *row.cast::<T>().as_ptr())
            }
        })
    }

    unsafe fn make_with(&mut self, init: impl FnOnce(&mut MaybeUninit<T>)) -> Option<usize> {
        let at = self.len();
        // The count first: the list holds no place past its pages.
        if !self.room_for_one() {
            return None;
        }
        let row = self.place(at)?;
        // SAFETY: room was made for the row at the length, in its page, and it holds no value; `init`
        // writes a whole `T` there, the caller's contract, so the length may count it.
        unsafe { init(&mut *row.as_ptr().cast::<MaybeUninit<T>>()) };
        self.len = self.len.wrapping_add(1);
        Some(at)
    }
}

impl<T, const N: usize> Drop for PagedRows<T, N> {
    fn drop(&mut self) {
        let shift = Self::SHIFT;
        // SAFETY: the first `len` rows hold values, and nothing reads them after; the list and the
        // pages were taken by `room_for_one_paged` for the column's count, which never changes once
        // the list is taken.
        unsafe {
            drop_pages(
                self.pages,
                self.len(),
                self.count(),
                shift,
                RowFacts::of::<T>(),
            )
        };
    }
}

/// Room for one row after the last of the paged column at `column`, whatever its row type and
/// bound: the list of its pages taken with the first page where none was, and the page the row
/// lies in where it was not taken. `false`, nothing taken, past its count or where the allocator
/// refuses. One body for every row type, out of line, as [`room_for_one_erased`] is for a
/// [`FirstUse`].
///
/// # Safety
/// `column` points at a live [`PagedRows`] of some `T` and `N`, reached by nothing else during the
/// call, whose `N` is `n` and whose `T` is `size` bytes, not zero, aligned to `align`.
#[inline(never)]
pub(crate) unsafe fn room_for_one_paged(
    column: NonNull<u8>,
    n: usize,
    size: usize,
    align: usize,
) -> bool {
    let column = column.cast::<PagedRows<u8, 0>>().as_ptr();
    // SAFETY: the caller's contract. `PagedRows` is `repr(C)` of fields of no row type, so they lie
    // at the same offsets whatever its row type and bound; they are reached through the raw pointer.
    let (len, lowered, pages) = unsafe { ((*column).len, (*column).lowered, (*column).pages) };
    // `lowered` never passes the bound.
    let count = bound_of(n).wrapping_sub(lowered);
    if len >= count {
        return false;
    }
    let (count, shift) = (count as usize, page_shift(size));
    let Some(list) = pages else {
        // No row was put before the list was taken, so the row at `len` is the first page's.
        let listed = pages_of(count, shift);
        let Some((layout, first)) = head_layout(listed, size, align, page_rows(count, shift, 0))
        else {
            return false;
        };
        let Some(head) = take_block(layout, false) else {
            return false;
        };
        let list = head.cast::<Option<NonNull<u8>>>();
        // SAFETY: the block holds the list's `listed` places from its start and the first page at
        // `first`; a place of no page is `None`, zero bytes. The column is the caller's, as above.
        unsafe {
            list.as_ptr().write_bytes(0, listed);
            list.as_ptr().write(Some(head.add(first)));
            (*column).pages = Some(list);
        }
        return true;
    };
    let (page, _) = page_of(len as usize, shift);
    // SAFETY: the list holds a place for each of the count's pages, and the row at `len` is under the
    // count.
    let place = unsafe { list.as_ptr().add(page) };
    // SAFETY: as above.
    if unsafe { place.read() }.is_none() {
        let Some(rows) = take_rows(size, align, page_rows(count, shift, page)) else {
            return false;
        };
        // SAFETY: as above.
        unsafe { place.write(Some(rows)) };
    }
    true
}

/// The place of the row `at` of the paged column at `column`, whatever its row type and bound,
/// among the rows that hold values: `None` at or past its length. One body for every row type,
/// out of line, as [`room_for_one_paged`] is: a table whose rows a member reaches by its index
/// reads them so at every turn of its session.
///
/// # Safety
/// `column` points at a live [`PagedRows`] of some `T` and `N`, which nothing changes during the
/// call, whose `T` is `size` bytes, not zero.
#[inline(never)]
unsafe fn row_paged(column: NonNull<u8>, at: usize, size: usize) -> Option<NonNull<u8>> {
    let column = column.cast::<PagedRows<u8, 0>>().as_ptr();
    // SAFETY: the caller's contract, the fields reached as in `room_for_one_paged`.
    let (len, pages) = unsafe { ((*column).len as usize, (*column).pages) };
    // The length first: the list holds no place past its pages.
    if at >= len {
        return None;
    }
    let (page, slot) = locate_row(at, size);
    // SAFETY: a row under the length was put, so the list and its page were taken, and its place
    // is under the page's rows.
    unsafe {
        let page = pages?.as_ptr().add(page).read()?;
        Some(page.add(slot.wrapping_mul(size)))
    }
}

/// Write one value after the last of the paged column at `column` by `write`, and count it. One
/// body for every row type, as [`room_for_one_paged`] is.
///
/// # Safety
/// As [`room_for_one_paged`]'s, with room made for the value by it, and no value put in the column
/// since; `write` writes a whole `T` at the place it is handed and does not unwind.
pub(crate) unsafe fn push_one_paged(
    column: NonNull<u8>,
    size: usize,
    write: unsafe fn(NonNull<u8>),
) {
    let column = column.cast::<PagedRows<u8, 0>>().as_ptr();
    // SAFETY: the caller's contract, the fields reached as in `room_for_one_paged`. Room was made,
    // so the list and the page of the row at `len` are taken, the row under the page's rows.
    unsafe {
        let len = (*column).len as usize;
        let (page, slot) = locate_row(len, size);
        let page = (*column)
            .pages
            .unwrap_unchecked()
            .as_ptr()
            .add(page)
            .read()
            .unwrap_unchecked();
        write(page.add(slot.wrapping_mul(size)));
        (*column).len = (*column).len.wrapping_add(1);
    }
}

/// The list of the pages of the paged column at `column`, `None` before its first value took it,
/// whatever its row type and bound: what a body compiled once for every row type reads a table's
/// rows by.
///
/// # Safety
/// `column` points at a live [`PagedRows`] of some `T` and `N`, which nothing changes during the
/// call.
pub(crate) unsafe fn pages_erased(column: NonNull<u8>) -> Option<NonNull<NonNull<u8>>> {
    let column = column.cast::<PagedRows<u8, 0>>().as_ptr();
    // SAFETY: the caller's contract, the field reached as in `room_for_one_paged`.
    unsafe { (*column).pages.map(NonNull::cast) }
}

/// Drop the values of a paged column's first `len` rows and give back its pages and its list, the
/// first page with it; nothing where it took no list. One body for every row type, as
/// [`drop_column`] is.
///
/// # Safety
/// `pages` is the column's list, taken by [`room_for_one_paged`] for `count` rows of the type
/// `row` describes, `1 << shift` to a page, or `None`; its first `len` rows hold values, which
/// nothing reads after; the pages and the list are given back once and read by nothing after.
#[inline(never)]
unsafe fn drop_pages(
    pages: Option<NonNull<Option<NonNull<u8>>>>,
    len: usize,
    count: usize,
    shift: u32,
    row: &RowFacts,
) {
    let Some(list) = pages else {
        return;
    };
    let listed = pages_of(count, shift);
    for page in 0..listed {
        // SAFETY: the caller's contract: the list holds a place for each of its pages.
        let Some(rows) = (unsafe { list.as_ptr().add(page).read() }) else {
            continue;
        };
        // The first page lies in the list's block and is given back with it: none of its own.
        let held = if page == 0 {
            0
        } else {
            page_rows(count, shift, page)
        };
        let values = page_rows(len, shift, page);
        // SAFETY: the caller's contract: the page was taken for its rows of the type, `held` of
        // them in a block of its own, and its first `values` hold values; it is given back once.
        unsafe { drop_column(Some(rows), 0, values, held, row) };
    }
    if let Some((layout, _)) = head_layout(listed, row.size, row.align, page_rows(count, shift, 0))
    {
        // SAFETY: the caller's contract: the list and the first page were taken as this block.
        unsafe { give_block(list.cast(), layout) };
    }
}

impl<T, const N: usize> SeqBacking<T> for FirstUse<T, N> {
    #[inline(always)]
    fn empty() -> Self {
        Self::counted(N)
    }

    fn as_first_use(&mut self) -> Option<NonNull<u8>> {
        Some(NonNull::from(self).cast())
    }

    fn as_slice(&self) -> &[T] {
        // SAFETY: the first `len` rows hold values, and the base is aligned and not null even
        // before the rows are taken, when `len` is zero.
        unsafe { core::slice::from_raw_parts(self.base().as_ptr(), self.len()) }
    }

    fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: as `as_slice`, and `&mut self` makes this the only borrow of them.
        unsafe { core::slice::from_raw_parts_mut(self.base().as_ptr(), self.len()) }
    }

    fn row_place(&mut self, index: usize) -> Option<NonNull<T>> {
        // SAFETY: a row the length covers, inside the rows the column took.
        (index < self.len()).then(|| unsafe { self.base().add(index) })
    }

    fn free_slots(&self) -> usize {
        self.count().wrapping_sub(self.len())
    }

    fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len = self.len.wrapping_sub(1);
        // SAFETY: the row at the old last index held a value, which the length no longer covers,
        // so it is read out once.
        Some(unsafe { self.base().as_ptr().add(self.len()).read() })
    }

    fn retain<F: FnMut(&T) -> bool>(&mut self, mut keep: F) {
        // Each value is asked once, in order: one taken out moves the next to where it stood.
        let mut index = 0usize;
        while let Some(value) = self.as_slice().get(index) {
            if keep(value) {
                index = index.wrapping_add(1);
            } else {
                crate::bounded::SeqGrow::remove(self, index);
            }
        }
    }

    fn clear(&mut self) {
        self.drop_from(0);
    }

    fn truncate(&mut self, len: usize) {
        self.drop_from(len);
    }
}

impl<T, const N: usize> crate::bounded::SeqGrow<T> for FirstUse<T, N> {
    fn remove(&mut self, index: usize) -> T {
        assert!(
            index < self.len(),
            "removal index {index} is past a column of {} values",
            self.len
        );
        // SAFETY: `index < len`: the value at `index` is read out once, and the rows after it, which
        // hold values, move down over it before the length drops by one.
        unsafe {
            let at = self.base().as_ptr().add(index);
            let value = at.read();
            core::ptr::copy(
                at.add(1),
                at,
                self.len().wrapping_sub(index).wrapping_sub(1),
            );
            self.len = self.len.wrapping_sub(1);
            value
        }
    }
    fn make_room(&mut self) -> bool {
        self.room_for(1)
    }
    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        if !self.room_for(1) {
            return Err(CapacityFull(value));
        }
        // SAFETY: `len < count` and the rows are taken, so the row at `len` is the column's and holds
        // no value.
        unsafe { self.base().as_ptr().add(self.len()).write(value) };
        self.len = self.len.wrapping_add(1);
        Ok(())
    }
    fn push_with<F: FnOnce() -> T>(&mut self, make: F) -> bool {
        if !self.room_for(1) {
            return false;
        }
        // SAFETY: as `push`; `make` panicking leaves the row and the length as they were.
        unsafe { self.base().as_ptr().add(self.len()).write(make()) };
        self.len = self.len.wrapping_add(1);
        true
    }
    fn resize(&mut self, len: usize, fill: T) -> Result<(), CapacityFull<()>>
    where
        T: Clone,
    {
        if len > self.len() && !self.room_for(len.wrapping_sub(self.len())) {
            return Err(CapacityFull(()));
        }
        self.drop_from(len);
        while self.len() < len {
            // Within the room made above, so every push is taken.
            if self.push(fill.clone()).is_err() {
                break;
            }
        }
        Ok(())
    }
    fn extend_from_slice(&mut self, src: &[T]) -> Result<(), CapacityFull<()>>
    where
        T: Copy,
    {
        if !self.room_for(src.len()) {
            return Err(CapacityFull(()));
        }
        if src.is_empty() {
            return Ok(());
        }
        // SAFETY: the `src.len()` rows from `len` are the column's, taken and free (checked above),
        // and hold no value; `T: Copy` is copied bitwise. The new length is within `count`, a `u32`.
        unsafe {
            core::ptr::copy_nonoverlapping(
                src.as_ptr(),
                self.base().as_ptr().add(self.len()),
                src.len(),
            );
        }
        self.len = self.len().wrapping_add(src.len()) as u32;
        Ok(())
    }
}

impl<T, const N: usize> IntoIterator for FirstUse<T, N> {
    type Item = T;
    type IntoIter = FirstUseIntoIter<T>;

    fn into_iter(self) -> FirstUseIntoIter<T> {
        // The values and the rows move to the iterator, which drops what it is not asked for and
        // gives the rows back.
        let column = core::mem::ManuallyDrop::new(self);
        FirstUseIntoIter {
            rows: column.rows.map(|_| column.base()),
            next: 0,
            end: column.len(),
            count: column.count(),
            _owns: PhantomData,
        }
    }
}

/// The values of a [`FirstUse`] column, taken out of it in order.
pub struct FirstUseIntoIter<T> {
    rows: Option<NonNull<T>>,
    next: usize,
    end: usize,
    /// The column's count, which its rows were taken for.
    count: usize,
    _owns: PhantomData<T>,
}

// SAFETY: as `FirstUse`'s: the iterator owns the values it has not handed out yet, and the rows.
unsafe impl<T: Send> Send for FirstUseIntoIter<T> {}
// SAFETY: as `Send`; a shared iterator hands out nothing.
unsafe impl<T: Sync> Sync for FirstUseIntoIter<T> {}

impl<T> Iterator for FirstUseIntoIter<T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        if self.next == self.end {
            return None;
        }
        let rows = self.rows?;
        let index = self.next;
        // Below `end`, checked above.
        self.next = self.next.wrapping_add(1);
        // SAFETY: the rows `next..end` hold values this iterator owns; this one is read out once and
        // the cursor has passed it.
        Some(unsafe { rows.as_ptr().add(index).read() })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.end.wrapping_sub(self.next);
        (left, Some(left))
    }
}

impl<T> ExactSizeIterator for FirstUseIntoIter<T> {}

impl<T> Drop for FirstUseIntoIter<T> {
    fn drop(&mut self) {
        // SAFETY: the rows `next..end` hold values no call handed out, which nothing reads after;
        // the rows are the column's base, taken for its count (or none), moved here from it, and
        // given back once.
        unsafe {
            drop_column(
                self.rows.map(NonNull::cast::<u8>),
                self.next,
                self.end,
                self.count,
                RowFacts::of::<T>(),
            );
        }
    }
}

/// Every kind of row a peer writes by its own choice, one for each [`PeerSlot`].
const PEER_SLOTS: [PeerSlot; 7] = [
    PeerSlot::Aliases,
    PeerSlot::Subscribers,
    PeerSlot::Queryables,
    PeerSlot::Tokens,
    PeerSlot::SubRepeats,
    PeerSlot::QueryableRepeats,
    PeerSlot::Interests,
];

/// The session's bound of the rows of `slot`'s kind its peers hold together, as `limits` states
/// it: what a lent session's pool of that kind holds (`peer_tables::PeerPoolRows`), a repeat being
/// an id its kind's table holds.
const fn session_bound(slot: PeerSlot, limits: &SessionLimits) -> Quota {
    match slot {
        PeerSlot::Aliases => limits.session_max_peer_keyexpr_aliases(),
        PeerSlot::Subscribers
        | PeerSlot::Queryables
        | PeerSlot::Tokens
        | PeerSlot::SubRepeats
        | PeerSlot::QueryableRepeats => limits.session_max_remote_decls(),
        PeerSlot::Interests => limits.session_max_inbound_sub_interests(),
    }
}

/// The rows of one kind the peers of a session hold together, across its faces, and the session's
/// bound of them.
struct KindRows {
    bound: Quota,
    held: Cell<usize>,
}

impl KindRows {
    /// No row held, to no bound.
    const fn unbounded() -> Self {
        Self {
            bound: Quota::UNBOUNDED,
            held: Cell::new(0),
        }
    }
}

/// The rows of each kind a peer writes, the session's peers' together: one [`KindRows`] for each
/// [`PeerSlot`], reached by a match on the slot, so no kind is read at a place that may lie past
/// the kinds.
struct PeerRows {
    aliases: KindRows,
    subscribers: KindRows,
    queryables: KindRows,
    tokens: KindRows,
    sub_repeats: KindRows,
    queryable_repeats: KindRows,
    interests: KindRows,
}

impl PeerRows {
    /// No row of any kind held, to no bound.
    const fn unbounded() -> Self {
        Self {
            aliases: KindRows::unbounded(),
            subscribers: KindRows::unbounded(),
            queryables: KindRows::unbounded(),
            tokens: KindRows::unbounded(),
            sub_repeats: KindRows::unbounded(),
            queryable_repeats: KindRows::unbounded(),
            interests: KindRows::unbounded(),
        }
    }

    /// The rows of `slot`'s kind.
    const fn of(&self, slot: PeerSlot) -> &KindRows {
        match slot {
            PeerSlot::Aliases => &self.aliases,
            PeerSlot::Subscribers => &self.subscribers,
            PeerSlot::Queryables => &self.queryables,
            PeerSlot::Tokens => &self.tokens,
            PeerSlot::SubRepeats => &self.sub_repeats,
            PeerSlot::QueryableRepeats => &self.queryable_repeats,
            PeerSlot::Interests => &self.interests,
        }
    }

    /// The rows of `slot`'s kind, to set their bound.
    fn of_mut(&mut self, slot: PeerSlot) -> &mut KindRows {
        match slot {
            PeerSlot::Aliases => &mut self.aliases,
            PeerSlot::Subscribers => &mut self.subscribers,
            PeerSlot::Queryables => &mut self.queryables,
            PeerSlot::Tokens => &mut self.tokens,
            PeerSlot::SubRepeats => &mut self.sub_repeats,
            PeerSlot::QueryableRepeats => &mut self.queryable_repeats,
            PeerSlot::Interests => &mut self.interests,
        }
    }
}

/// The bytes a session's keys may take together and the longest key it keeps: what every
/// [`HeapKey`] made through its [`BudgetKeys`] is counted against (see the module). Beside them,
/// the rows of each kind the session's peers hold together across its faces: the session is the
/// one value every table of a peer reaches, through the handle its keys are made by, so it holds
/// each kind to the session's bound where each table takes rows of its own
/// ([`Self::holding_peer_rows_to`]).
pub struct KeyBudget {
    /// The bytes the keys may take together: the session's `KEY_ARENA_BYTES`.
    bytes: usize,
    /// The bytes the keys held now are counted for.
    used: Cell<usize>,
    /// The most `used` has been.
    peak: Cell<usize>,
    /// The keys refused for want of room.
    refused: Cell<u32>,
    /// The longest key kept: the session's `MAX_KEYEXPR_BYTES`.
    longest: MaxKeyexprBytesHeld,
    /// The rows of each kind the session's peers hold together.
    peer_rows: PeerRows,
    /// The lock the budget's owner keeps it behind ([`Self::guard_by_owner_lock`]), `None` for a
    /// budget no lock guards. Written before a second thread reaches the budget, or by its owner
    /// alone.
    #[cfg(debug_assertions)]
    guard: Cell<Option<OwnerLock>>,
    /// Whether that lock is held now, by any thread.
    #[cfg(debug_assertions)]
    held: AtomicBool,
}

impl KeyBudget {
    /// A budget of `bytes` that keeps keys of at most `longest` bytes, none counted yet, and holds
    /// the rows its peers write to no bound.
    pub fn new(bytes: usize, longest: MaxKeyexprBytesHeld) -> Self {
        Self {
            bytes,
            used: Cell::new(0),
            peak: Cell::new(0),
            refused: Cell::new(0),
            longest,
            peer_rows: PeerRows::unbounded(),
            #[cfg(debug_assertions)]
            guard: Cell::new(None),
            #[cfg(debug_assertions)]
            held: AtomicBool::new(false),
        }
    }

    /// The budget held to `limits`' bounds of the rows the session's peers write together
    /// (`SESSION_MAX_PEER_KEYEXPR_ALIASES`, `SESSION_MAX_REMOTE_DECLS` for each kind of declaration
    /// and of its repeats, `SESSION_MAX_INBOUND_SUB_INTERESTS`): a NEW id a peer's table binds takes
    /// a row of its kind ([`Self::take_peer_row`]), refused past the bound as a lent session's pool
    /// of that kind refuses it, whichever face's table asks.
    pub fn holding_peer_rows_to(mut self, limits: &SessionLimits) -> Self {
        for slot in PEER_SLOTS {
            self.peer_rows.of_mut(slot).bound = session_bound(slot, limits);
        }
        self
    }

    /// Take a row of `slot`'s kind for a NEW id a peer's table binds: `false`, taking nothing,
    /// where the session's peers hold its bound of that kind together already.
    pub fn take_peer_row(&self, slot: PeerSlot) -> bool {
        self.assert_owner_lock();
        let rows = self.peer_rows.of(slot);
        let held = rows.held.get().saturating_add(1);
        if !rows.bound.admits(held) {
            return false;
        }
        rows.held.set(held);
        true
    }

    /// Give back `count` rows of `slot`'s kind: ids a peer's table held were let go of.
    pub fn give_peer_rows(&self, slot: PeerSlot, count: usize) {
        self.assert_owner_lock();
        let rows = self.peer_rows.of(slot);
        rows.held.set(rows.held.get().saturating_sub(count));
    }

    /// The rows of `slot`'s kind the session's peers hold together now.
    pub fn peer_rows(&self, slot: PeerSlot) -> usize {
        self.peer_rows.of(slot).held.get()
    }

    /// Whether the budget keeps a key of `len` bytes: at most the session's `MAX_KEYEXPR_BYTES`.
    pub fn holds_key(&self, len: usize) -> bool {
        self.longest.get().admits(len)
    }

    /// The handle a table makes its keys through, counted against this budget.
    ///
    /// # Safety
    /// The budget neither moves nor is let go of while the handle, a copy of it, or a key made
    /// through one lives.
    pub unsafe fn keys(&self) -> BudgetKeys {
        BudgetKeys(Some(NonNull::from(self)))
    }

    /// What the keys counted against the budget take now, in the terms of a key arena's counts:
    /// `untouched` is the bytes the keys have never reached together.
    pub fn counts(&self) -> KeyCounts {
        KeyCounts {
            bytes: self.bytes,
            used: self.used.get(),
            peak: self.peak.get(),
            untouched: self.bytes.saturating_sub(self.peak.get()),
            refused: self.refused.get(),
        }
    }

    /// Keep the budget behind its owner's one lock from now on, the lock that lies at `at`, as the
    /// key arena is kept ([`KeySpace::guard_by_owner_lock`](crate::key_arena::KeySpace::guard_by_owner_lock)):
    /// in a build with debug assertions a key counted against it made, shared or let go of while
    /// the owner has not marked the lock held ([`Self::owner_lock_taken`]), or on a thread for
    /// which `held_here` answers that it does not hold the lock at `at`, fails at once. Nothing is
    /// kept or checked in a build without debug assertions.
    pub fn guard_by_owner_lock(&self, at: *const (), held_here: fn(*const ()) -> bool) {
        #[cfg(debug_assertions)]
        self.guard.set(Some(OwnerLock { at, held_here }));
        #[cfg(not(debug_assertions))]
        let _ = (at, held_here);
    }

    /// The owner holds the budget alone from here on, with no lock (its state is being let go of,
    /// through an exclusive borrow): no other thread reaches it, so nothing is checked.
    pub fn owner_alone(&self) {
        #[cfg(debug_assertions)]
        self.guard.set(None);
    }

    /// The owner took the lock that guards the budget.
    #[inline]
    pub fn owner_lock_taken(&self) {
        #[cfg(debug_assertions)]
        self.held.store(true, Ordering::Relaxed);
    }

    /// The owner is letting go of the lock that guards the budget.
    #[inline]
    pub fn owner_lock_released(&self) {
        #[cfg(debug_assertions)]
        self.held.store(false, Ordering::Relaxed);
    }

    /// Fail at once, in a build with debug assertions, when a key counted against a budget its
    /// owner's lock guards is made, shared or let go of by a thread that does not hold that lock:
    /// the counts are cells, and a thread that touches them outside the lock races the one that
    /// holds it.
    #[inline]
    fn assert_owner_lock(&self) {
        #[cfg(debug_assertions)]
        if let Some(lock) = self.guard.get() {
            assert!(
                self.held.load(Ordering::Relaxed) && (lock.held_here)(lock.at),
                "a key of a budget its owner's lock guards was touched with that lock not held"
            );
        }
    }

    /// Count `cost` bytes more, or `false`, counting nothing, past the budget.
    fn charge(&self, cost: usize) -> bool {
        self.assert_owner_lock();
        let Some(used) = self
            .used
            .get()
            .checked_add(cost)
            .filter(|used| *used <= self.bytes)
        else {
            return false;
        };
        self.used.set(used);
        self.peak.set(self.peak.get().max(used));
        true
    }

    /// Count `cost` bytes fewer: a key counted for them was let go of, or not made.
    fn refund(&self, cost: usize) {
        self.assert_owner_lock();
        self.used.set(self.used.get().saturating_sub(cost));
    }

    /// Count a key refused for want of room, and say so.
    fn refuse(&self) -> KeyUnkept {
        self.assert_owner_lock();
        self.refused.set(self.refused.get().wrapping_add(1));
        KeyUnkept::NoRoom
    }
}

impl fmt::Debug for KeyBudget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("KeyBudget").field(&self.counts()).finish()
    }
}

/// The header a key's allocation starts with, its bytes right after it.
#[repr(C)]
struct KeyHead {
    /// How many keys hold the allocation: a count at its largest keeps it for good rather than wrap.
    holders: Cell<u32>,
    /// The key's length.
    len: u32,
    /// The budget the key is counted against.
    budget: NonNull<KeyBudget>,
}

/// The allocation of a key of `len` bytes: its header, then its bytes, which start at the header's
/// size, a byte array asking for no more alignment.
fn key_layout(len: usize) -> Option<Layout> {
    let bytes = core::mem::size_of::<KeyHead>().checked_add(len)?;
    Layout::from_size_align(bytes, core::mem::align_of::<KeyHead>()).ok()
}

/// Bytes a row of the on-use policy keeps: an allocation of their own, shared by their clones and
/// given back with their last (see the module). The one holding of the policy: a key is a view of
/// it ([`HeapKey`]), and bytes no one reads as text (an entity's schema) are held as they are.
pub struct HeapBytes {
    /// The allocation, or `None` for no bytes, which take none.
    head: Option<NonNull<KeyHead>>,
}

impl HeapBytes {
    /// `text` as bytes of their own, counted against `budget`: refused as too long past the
    /// budget's longest key, before anything is counted, and as no room, counted, where the budget
    /// or the allocator has none. No bytes take nothing.
    fn make(budget: &KeyBudget, text: &[u8]) -> Result<Self, KeyUnkept> {
        if !budget.holds_key(text.len()) {
            return Err(KeyUnkept::TooLong);
        }
        Self::block_of(budget, text.len(), |at| {
            // SAFETY: `at` starts `text.len()` writable bytes of a new allocation.
            unsafe { core::ptr::copy_nonoverlapping(text.as_ptr(), at, text.len()) }
        })
    }

    /// `len` zero bytes of their own for one row to hold and write (`ByteBacking::room`), counted
    /// against `budget` as a key's are and held to no key's bound.
    #[cfg(feature = "filter-room")]
    fn zeroed(budget: &KeyBudget, len: usize) -> Result<Self, KeyUnkept> {
        Self::block_of(budget, len, |at| {
            // SAFETY: `at` starts `len` writable bytes of a new allocation.
            unsafe { core::ptr::write_bytes(at, 0, len) }
        })
    }

    /// `size` bytes of their own, which `write` writes where they start, or none, writing nothing,
    /// for no bytes: counted against `budget`, and refused, counted, where the budget or the
    /// allocator has no room for them.
    fn block_of(
        budget: &KeyBudget,
        size: usize,
        write: impl FnOnce(*mut u8),
    ) -> Result<Self, KeyUnkept> {
        if size == 0 {
            return Ok(Self { head: None });
        }
        let (Some(cost), Ok(len), Some(layout)) =
            (block_bytes(size), u32::try_from(size), key_layout(size))
        else {
            return Err(budget.refuse());
        };
        if !budget.charge(cost) {
            return Err(budget.refuse());
        }
        // The layout holds the header, so it is of some bytes.
        let Some(head) = take_block(layout, false) else {
            budget.refund(cost);
            return Err(budget.refuse());
        };
        let head = head.cast::<KeyHead>();
        // SAFETY: the allocation is aligned for the header and holds it and `size` bytes after it,
        // none of them read before this write.
        let at = unsafe {
            head.as_ptr().write(KeyHead {
                holders: Cell::new(1),
                len,
                budget: NonNull::from(budget),
            });
            head.as_ptr()
                .cast::<u8>()
                .add(core::mem::size_of::<KeyHead>())
        };
        write(at);
        Ok(Self { head: Some(head) })
    }

    /// The header, while this key holds it.
    fn head(&self) -> Option<&KeyHead> {
        // SAFETY: the allocation lives while any of its holders does, this one among them.
        self.head.map(|head| unsafe { &*head.as_ptr() })
    }

    /// The bytes, where the allocation holds them.
    pub fn as_bytes(&self) -> &[u8] {
        let Some(head) = self.head else {
            return &[];
        };
        // SAFETY: the allocation holds the header and, after it, the `len` bytes it was made from,
        // which nothing writes while a holder lives.
        unsafe {
            let len = (*head.as_ptr()).len as usize;
            let text = head
                .as_ptr()
                .cast::<u8>()
                .add(core::mem::size_of::<KeyHead>());
            core::slice::from_raw_parts(text, len)
        }
    }

    /// The bytes they are counted for against their budget, the block the key arena would give
    /// them; none for no bytes.
    pub fn block_bytes(&self) -> usize {
        self.head()
            .and_then(|head| block_bytes(head.len as usize))
            .unwrap_or(0)
    }
}

impl Clone for HeapBytes {
    fn clone(&self) -> Self {
        if let Some(head) = self.head() {
            // SAFETY: the budget outlives every key counted against it (`KeyBudget::keys`).
            unsafe { head.budget.as_ref() }.assert_owner_lock();
            head.holders.set(head.holders.get().saturating_add(1));
        }
        Self { head: self.head }
    }
}

impl Drop for HeapBytes {
    fn drop(&mut self) {
        let Some(head) = self.head else {
            return;
        };
        let at = head.as_ptr();
        // SAFETY: this key is one of the allocation's holders, so the header is there.
        let (holders, len, budget) = unsafe { ((*at).holders.get(), (*at).len, (*at).budget) };
        // SAFETY: the budget outlives every key counted against it (`KeyBudget::keys`).
        let budget = unsafe { budget.as_ref() };
        budget.assert_owner_lock();
        // A count held at its largest keeps the allocation for good.
        if holders == u32::MAX {
            return;
        }
        if holders > 1 {
            // SAFETY: as above.
            unsafe { (*at).holders.set(holders.wrapping_sub(1)) };
            return;
        }
        let len = len as usize;
        budget.refund(block_bytes(len).unwrap_or(0));
        if let Some(layout) = key_layout(len) {
            // SAFETY: the last holder gives back the block `make` took with this layout, once.
            unsafe { give_block(head.cast::<u8>(), layout) };
        }
    }
}

impl fmt::Debug for HeapBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_bytes(), f)
    }
}

impl ByteBacking for HeapBytes {
    fn as_bytes(&self) -> &[u8] {
        HeapBytes::as_bytes(self)
    }

    #[cfg(feature = "filter-room")]
    fn room(&mut self) -> NonNull<[u8]> {
        let Some(head) = self.head else {
            return NonNull::slice_from_raw_parts(NonNull::dangling(), 0);
        };
        // SAFETY: the allocation holds the header and, after it, its `len` bytes, so the place past
        // the header is inside it and not null.
        unsafe {
            let start = head
                .as_ptr()
                .cast::<u8>()
                .add(core::mem::size_of::<KeyHead>());
            NonNull::slice_from_raw_parts(
                NonNull::new_unchecked(start),
                (*head.as_ptr()).len as usize,
            )
        }
    }
}

/// A key a row of the on-use policy keeps: the bytes of an allocation of their own
/// ([`HeapBytes`]) made from the key's text, read as that text ([`Deref`] to `str`); a clone
/// shares the allocation, which is given back with the last of them.
#[derive(Clone)]
#[repr(transparent)]
pub struct HeapKey(HeapBytes);

impl HeapKey {
    /// The key's text.
    pub fn as_str(&self) -> &str {
        // SAFETY: a key's bytes are those of the `str` it was made from (`BudgetKeys::key`).
        unsafe { core::str::from_utf8_unchecked(self.0.as_bytes()) }
    }

    /// The bytes the key is counted for against its budget, the block the key arena would give it;
    /// none for the empty key.
    pub fn block_bytes(&self) -> usize {
        self.0.block_bytes()
    }
}

impl Deref for HeapKey {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl KeyBacking for HeapKey {
    type Bytes = HeapBytes;

    fn as_str(&self) -> &str {
        HeapKey::as_str(self)
    }
}

impl AsRef<str> for HeapKey {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for HeapKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for HeapKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl PartialEq for HeapKey {
    fn eq(&self, other: &HeapKey) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for HeapKey {}

impl PartialEq<str> for HeapKey {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for HeapKey {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// Where a table of the on-use policy makes the keys its rows keep
/// ([`Storage::Keys`](crate::bounded::Storage::Keys)): the session's [`KeyBudget`], which the table
/// is handed with its count, or none for a table made by `Default`, which keeps no key.
#[derive(Clone, Copy, Debug, Default)]
pub struct BudgetKeys(Option<NonNull<KeyBudget>>);

// SAFETY: the null pointer is `None`, guaranteed for an `Option` of a `NonNull`: a handle of no
// budget, which keeps no key and holds nothing to give back.
unsafe impl ZeroEmpty for BudgetKeys {}

impl BudgetKeys {
    /// The budget the table's keys are counted against, if it was handed one.
    pub fn budget(&self) -> Option<&KeyBudget> {
        // SAFETY: `KeyBudget::keys`'s contract: the budget lives, unmoved, while this handle does.
        self.0.map(|budget| unsafe { &*budget.as_ptr() })
    }

    /// What the keys counted against the budget take now ([`KeyBudget::counts`]), as the key
    /// arena's handle answers for its arena: nothing for a handle of no budget.
    pub fn counts(&self) -> KeyCounts {
        self.budget().map(KeyBudget::counts).unwrap_or_default()
    }

    /// Keep the budget behind its owner's one lock ([`KeyBudget::guard_by_owner_lock`]); a handle
    /// of no budget has nothing to keep.
    pub fn guard_by_owner_lock(&self, at: *const (), held_here: fn(*const ()) -> bool) {
        if let Some(budget) = self.budget() {
            budget.guard_by_owner_lock(at, held_here);
        }
    }

    /// `text`'s canonical form in `dialect` kept as a key of its own, counted against the budget:
    /// an allocation of the form's length written by the canonizer straight from `text`, so no
    /// room is taken for the text itself. Refused, taking nothing, for a text with no form, for a
    /// form past the budget's longest key, and for no room, counted as [`KeyMaker::key`] counts it;
    /// a handle of no budget keeps none.
    pub fn canon_key(
        &self,
        text: &str,
        dialect: crate::keyexpr_canon::KeyexprDialect,
    ) -> Result<HeapKey, crate::bounded::CanonUnkept> {
        use crate::bounded::CanonUnkept;
        let len = crate::keyexpr_canon::canon_len(text, dialect).map_err(CanonUnkept::Refused)?;
        let budget = self
            .budget()
            .ok_or(CanonUnkept::Unkept(KeyUnkept::NoRoom))?;
        if !budget.holds_key(len) {
            return Err(CanonUnkept::Unkept(KeyUnkept::TooLong));
        }
        HeapBytes::block_of(budget, len, |at| {
            // SAFETY: `at` starts `len` writable bytes of a new allocation.
            let room = unsafe { core::slice::from_raw_parts_mut(at, len) };
            // `len` is the form's length, which the pass writes whole into a room of it.
            let written = crate::keyexpr_canon::canonize_into(text, room, dialect);
            debug_assert_eq!(written, Ok(len), "the form fills its allocation");
        })
        .map(HeapKey)
        .map_err(CanonUnkept::Unkept)
    }

    /// The owner holds the budget alone from here on ([`KeyBudget::owner_alone`]).
    pub fn owner_alone(&self) {
        if let Some(budget) = self.budget() {
            budget.owner_alone();
        }
    }

    /// The owner took the lock that guards the budget ([`KeyBudget::owner_lock_taken`]).
    #[inline]
    pub fn owner_lock_taken(&self) {
        if let Some(budget) = self.budget() {
            budget.owner_lock_taken();
        }
    }

    /// The owner is letting go of the lock that guards the budget
    /// ([`KeyBudget::owner_lock_released`]).
    #[inline]
    pub fn owner_lock_released(&self) {
        if let Some(budget) = self.budget() {
            budget.owner_lock_released();
        }
    }
}

impl KeyMaker<HeapKey> for BudgetKeys {
    /// Bytes past the session's `MAX_KEYEXPR_BYTES` are refused before anything is counted, as a
    /// row of the static policy refuses a key past its buffer; bytes the budget or the allocator
    /// has no room for are refused and counted ([`KeyCounts::refused`]). A table handed no budget
    /// keeps none.
    fn bytes(&self, bytes: &[u8]) -> Result<HeapBytes, KeyUnkept> {
        let Some(budget) = self.budget() else {
            return Err(KeyUnkept::NoRoom);
        };
        HeapBytes::make(budget, bytes)
    }

    #[cfg(feature = "filter-room")]
    fn room(&self, len: usize) -> Result<HeapBytes, KeyUnkept> {
        HeapBytes::zeroed(self.budget().ok_or(KeyUnkept::NoRoom)?, len)
    }

    fn key(&self, text: &str) -> Result<HeapKey, KeyUnkept> {
        self.bytes(text.as_bytes()).map(HeapKey)
    }

    type Found<'t> = &'t str;

    fn lookup<'t>(&self, text: &'t str) -> &'t str {
        text
    }

    fn key_found(&self, found: &str) -> Result<HeapKey, KeyUnkept> {
        self.key(found)
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    use super::*;
    use crate::bounded::SeqGrow;
    use crate::limit_binding::{LimitSpec, Quota};
    use crate::limits::SessionLimits;

    /// A full page holds the most rows a power of two counts that fit in one page of memory, one
    /// for a row as large or larger. Turned red by a page past `PAGE_BYTES`, or a shift that is not
    /// the most that fits.
    #[test]
    fn a_page_holds_the_most_rows_of_a_power_of_two_that_fit() {
        assert_eq!(page_shift(1), 12);
        assert_eq!(page_shift(184), 4, "22 fit, 16 are a power of two");
        assert_eq!(page_shift(32), 7);
        assert_eq!(page_shift(2048), 1);
        assert_eq!(page_shift(4096), 0);
        assert_eq!(
            page_shift(5000),
            0,
            "a row past a page is a page of its own"
        );
        for size in 1..=3 * PAGE_BYTES {
            let fit = PAGE_BYTES / size;
            let most = if fit > 1 { fit.ilog2() } else { 0 };
            assert_eq!(page_shift(size), most, "rows of {size} bytes");
        }
    }

    /// A paged column's pages double from one row to a full page, and every page after is full:
    /// a row's page and its place in it are those a walk of the pages in order finds, for every
    /// full page a power of two counts, and a column of a count lists the pages its last row
    /// reaches, the last holding what is left. Turned red by a row read off the wrong page or the
    /// wrong place in it (`page_of`), a page of the wrong size, or a last page past the count.
    #[test]
    fn a_columns_pages_double_from_one_row_to_a_full_page() {
        for shift in 0..=12_u32 {
            let (mut page, mut first, mut size) = (0_usize, 0_usize, 1_usize);
            for at in 0..5_000_usize {
                if at == first + size {
                    page += 1;
                    first = at;
                    size = (2 * size).min(1 << shift);
                }
                assert_eq!(
                    page_of(at, shift),
                    (page, at - first),
                    "row {at}, shift {shift}"
                );
                assert_eq!(page_size(page, shift), size, "page {page}, shift {shift}");
                assert_eq!(page_first(page, shift), first, "page {page}, shift {shift}");
                assert_eq!(
                    pages_of(at + 1, shift),
                    page + 1,
                    "{} rows, shift {shift}",
                    at + 1
                );
                assert_eq!(page_rows(at + 1, shift, page), at + 1 - first);
            }
        }
        // Full pages of 16 rows: pages of 1, 2, 4 and 8 rows hold the first 15, then pages of 16.
        assert_eq!(pages_of(232, 4), 18);
        assert_eq!(
            (
                page_rows(232, 4, 0),
                page_rows(232, 4, 3),
                page_rows(232, 4, 4),
                page_rows(232, 4, 17)
            ),
            (1, 8, 16, 9)
        );
        assert_eq!(pages_of(0, 4), 0);
        assert_eq!(page_rows(0, 4, 0), 0);
        assert_eq!(page_rows(3, 7, 1), 2, "a count under a page takes no more");
        assert_eq!(page_rows(3, 7, 2), 0, "nor a page past its last row");
    }

    /// A value that counts its drops in a cell.
    struct Counted<'a>(&'a Cell<u32>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get().saturating_add(1));
        }
    }

    /// The drops of [`Spaced`] values, and those of them that found their place misaligned: read by
    /// `one_body_drops_every_columns_values_where_they_lie` alone.
    static SPACED_DROPS: AtomicUsize = AtomicUsize::new(0);
    static SPACED_MISALIGNED: AtomicUsize = AtomicUsize::new(0);

    /// A value of no bytes that asks for an alignment of eight and counts its drops, and those
    /// made at a place not aligned for it.
    #[repr(align(8))]
    struct Spaced;

    impl Drop for Spaced {
        fn drop(&mut self) {
            if !(core::ptr::from_mut(self) as usize).is_multiple_of(core::mem::align_of::<Self>()) {
                SPACED_MISALIGNED.fetch_add(1, AtomicOrdering::Relaxed);
            }
            SPACED_DROPS.fetch_add(1, AtomicOrdering::Relaxed);
        }
    }

    /// A budget of `bytes` that keeps keys as long as a session that states nothing does.
    fn budget_of(bytes: usize) -> KeyBudget {
        KeyBudget::new(bytes, SessionLimits::defaults().max_keyexpr_bytes_held())
    }

    /// A column takes no memory until its first value, then all of its count's rows at once, which
    /// never move, and refuses a value past its count though the build's `N` is larger; reading,
    /// popping and clearing an empty column take nothing. Turned red by a column that takes its rows
    /// before a value asks for them, takes one row at a time (the first row moves), or holds to `N`
    /// rather than its count.
    #[test]
    fn a_column_takes_its_rows_at_its_first_value_and_never_moves_them() {
        let mut column = FirstUse::<u64, 8>::counted(3);
        assert_eq!(column.count(), 3);
        assert_eq!(column.free_slots(), 3);
        assert!(column.as_slice().is_empty());
        assert_eq!(column.pop(), None);
        column.clear();
        column.truncate(0);
        assert!(
            !column.holds_rows(),
            "a read, a pop and a clear take nothing"
        );
        assert!(column.push(1).is_ok());
        assert!(column.holds_rows());
        let first: *const u64 = &column.as_slice()[0];
        assert!(column.push(2).is_ok());
        assert!(column.push(3).is_ok());
        assert!(
            core::ptr::eq(&column.as_slice()[0], first),
            "the rows never move"
        );
        match column.push(4) {
            Err(CapacityFull(back)) => assert_eq!(back, 4),
            Ok(()) => panic!("a value went in past the count"),
        }
        assert_eq!(column.as_slice(), &[1, 2, 3]);
        assert_eq!(column.free_slots(), 0);
    }

    /// A column counted past the build's `N` holds `N`, and a column of no rows refuses every value
    /// and takes nothing, an empty slice put in among them. Turned red by a count not held to `N`, or
    /// by a column that takes memory it has no row for.
    #[test]
    fn a_column_holds_its_count_to_the_build_and_one_of_no_rows_takes_nothing() {
        assert_eq!(FirstUse::<u8, 4>::counted(100).count(), 4);
        let mut none = FirstUse::<u8, 4>::counted(0);
        assert!(none.push(1).is_err());
        assert!(!none.make_room());
        assert!(none.extend_from_slice(&[]).is_ok());
        assert!(none.extend_from_slice(&[1]).is_err());
        assert!(none.resize(1, 0).is_err());
        assert!(!none.holds_rows());
    }

    /// A column of all zero bytes is an empty column of the build's bound, as one counted to the
    /// bound is, and the on-use policy's sequences are empty at zero bytes (`ZeroSeqs`), so a zeroed
    /// block holds its tables as the open would make them; a column counted under the bound keeps
    /// its count, and a bound past a `u32` is held to what one counts. Turned red by a count kept as
    /// itself (zero bytes would be a column of no rows) or a lowered count read the wrong way round.
    #[test]
    fn a_column_of_zero_bytes_is_an_empty_one_of_the_builds_bound() {
        fn zero_seqs<P: crate::bounded::ZeroSeqs>() {}
        zero_seqs::<crate::bounded::OnUse>();
        let at_bound = FirstUse::<u64, 8>::counted(8);
        assert_eq!(
            (at_bound.rows, at_bound.len, at_bound.lowered),
            (None, 0, 0),
            "a column of the bound is all zero bytes"
        );
        // SAFETY: `FirstUse` is `ZeroEmpty`: all zero bytes are a valid, empty column.
        let mut zeroed: FirstUse<u64, 8> = unsafe { core::mem::zeroed() };
        assert_eq!(zeroed.count(), 8);
        assert_eq!(zeroed.free_slots(), 8);
        assert!(!zeroed.holds_rows());
        assert!(zeroed.push(7).is_ok());
        assert!(zeroed.holds_rows());
        assert_eq!(zeroed.as_slice(), &[7]);
        let lowered = FirstUse::<u64, 8>::counted(3);
        assert_eq!((lowered.lowered, lowered.count()), (5, 3));
        assert_eq!(FirstUse::<u8, { usize::MAX }>::counted(5).count(), 5);
        // SAFETY: as above.
        let widest: FirstUse<u8, { usize::MAX }> = unsafe { core::mem::zeroed() };
        assert_eq!(widest.count(), u32::MAX as usize);
    }

    /// A zeroed column counted in place holds the count `counted` would have made, and a count of
    /// the bound is all zero bytes still. Turned red by `count_to` reading its count the other way
    /// round from `counted`, or writing a count of the bound as itself.
    #[test]
    fn a_zeroed_column_counted_in_place_is_the_column_counted_would_make() {
        // SAFETY: `FirstUse` is `ZeroEmpty`: all zero bytes are a valid, empty column.
        let mut column: FirstUse<u64, 8> = unsafe { core::mem::zeroed() };
        column.count_to(3);
        let made = FirstUse::<u64, 8>::counted(3);
        assert_eq!((column.lowered, column.count()), (made.lowered, 3));
        assert!(column.push(1).is_ok());
        assert_eq!(column.free_slots(), 2);
        // SAFETY: as above.
        let mut bound: FirstUse<u64, 8> = unsafe { core::mem::zeroed() };
        bound.count_to(100);
        assert_eq!((bound.lowered, bound.count()), (0, 8));
    }

    /// Order, removal and the bulk forms keep the shape every policy's sequence keeps, and the
    /// bulk forms refuse whole: a slice or a resize past the count takes nothing and changes
    /// nothing. Turned red by a refused bulk form that wrote part of itself.
    #[test]
    fn a_column_keeps_order_and_refuses_a_bulk_form_whole() {
        let mut column = FirstUse::<u8, 8>::counted(5);
        assert!(column.extend_from_slice(b"abc").is_ok());
        assert!(
            column.extend_from_slice(b"def").is_err(),
            "six bytes in a column of five"
        );
        assert_eq!(column.as_slice(), b"abc");
        assert!(column.resize(6, b'z').is_err());
        assert_eq!(column.as_slice(), b"abc");
        assert!(column.resize(5, b'z').is_ok());
        assert_eq!(column.as_slice(), b"abczz");
        assert_eq!(column.remove(1), b'b');
        column.retain(|b| *b != b'z');
        assert_eq!(column.as_slice(), b"ac");
        assert!(column.resize(1, b'q').is_ok());
        assert_eq!(column.as_slice(), b"a");
    }

    /// Every value put in a column is dropped once: by a truncation, by the column's drop, and by its
    /// iterator, whether the iterator handed it out or was dropped with it left. Turned red by a drop
    /// that skips a value, drops one twice, or drops a row no value was written to.
    #[test]
    fn every_value_of_a_column_is_dropped_once() {
        let drops = Cell::new(0);
        let mut column = FirstUse::<Counted<'_>, 4>::counted(4);
        for _ in 0..3 {
            assert!(column.push(Counted(&drops)).is_ok());
        }
        column.truncate(1);
        assert_eq!(drops.get(), 2);
        drop(column);
        assert_eq!(drops.get(), 3);

        let mut column = FirstUse::<Counted<'_>, 4>::counted(4);
        for _ in 0..3 {
            assert!(column.push(Counted(&drops)).is_ok());
        }
        let mut values = column.into_iter();
        drop(values.next());
        assert_eq!(drops.get(), 4);
        drop(values);
        assert_eq!(drops.get(), 6);

        let never = FirstUse::<Counted<'_>, 4>::counted(4);
        drop(never.into_iter());
        assert_eq!(drops.get(), 6, "a column that took nothing drops nothing");
    }

    /// The one drop of a column (`drop_column`) drops each value of a type of no bytes once, at a
    /// place aligned for it, whether the column or its iterator drops it, and the facts of a type
    /// with no drop give it no walk. Turned red by a drop handed the rows' mark (a dangling byte)
    /// as their place, by a walk that skips a value or repeats one, or by facts that walk the rows
    /// of a type with no drop.
    #[test]
    fn one_body_drops_every_columns_values_where_they_lie() {
        assert!(RowFacts::of::<u64>().drop.is_none(), "no drop, no walk");
        assert!(RowFacts::of::<Counted<'_>>().drop.is_some());
        assert_eq!(RowFacts::of::<Spaced>().size, 0);
        assert_eq!(RowFacts::of::<Spaced>().align, 8);

        let mut column = FirstUse::<Spaced, 4>::counted(4);
        for _ in 0..3 {
            assert!(column.push(Spaced).is_ok());
        }
        drop(column);
        assert_eq!(SPACED_DROPS.load(AtomicOrdering::Relaxed), 3);

        let mut column = FirstUse::<Spaced, 4>::counted(4);
        for _ in 0..3 {
            assert!(column.push(Spaced).is_ok());
        }
        let mut values = column.into_iter();
        drop(values.next());
        drop(values);
        assert_eq!(SPACED_DROPS.load(AtomicOrdering::Relaxed), 6);
        assert_eq!(
            SPACED_MISALIGNED.load(AtomicOrdering::Relaxed),
            0,
            "every value of no bytes is dropped at a place aligned for it"
        );
    }

    /// The one body that takes rows refuses an allocation past the address space, and one of no
    /// bytes, without asking the allocator. Turned red by an overflow of the rows' bytes that wraps
    /// to a smaller allocation.
    #[test]
    fn rows_past_the_address_space_or_of_no_bytes_are_not_taken() {
        assert!(take_rows(usize::MAX, 8, 2).is_none());
        assert!(take_rows(1, 1, usize::MAX).is_none());
        assert!(take_rows(8, 8, 0).is_none());
    }

    /// The policy's one entry takes a block of the layout, its bytes zero where asked, takes no
    /// block for a layout of no bytes though the allocator has room, and answers the allocator's
    /// refusal as `None`. Turned red by a zeroed take that hands out what the allocator left
    /// there, a block handed out for no bytes, or a refusal answered as a block.
    #[test]
    fn the_policys_entry_takes_a_block_zeroed_where_asked_and_answers_a_refusal() {
        let layout = Layout::from_size_align(64, 16).expect("a layout");
        let at = take_block(layout, false).expect("CONTROL: the allocator has room");
        assert_eq!(at.as_ptr() as usize % 16, 0, "aligned for the layout");
        // SAFETY: a block of 64 bytes, this test's alone, given back once.
        unsafe {
            at.as_ptr().write_bytes(0xa5, 64);
            give_block(at, layout);
        }
        let zeroed = take_block(layout, true).expect("the allocator has room");
        // SAFETY: as above.
        unsafe {
            let bytes = core::slice::from_raw_parts(zeroed.as_ptr(), 64);
            assert!(
                bytes.iter().all(|byte| *byte == 0),
                "a zeroed block reads zero"
            );
            give_block(zeroed, layout);
        }
        let none = Layout::from_size_align(0, 8).expect("a layout");
        assert!(take_block(none, true).is_none(), "no block for no bytes");
        assert!(
            crate::test_heap::refused(|| take_block(layout, false)).is_none(),
            "a refusal is no block"
        );
    }

    /// The one body that takes a column's rows marks rows of no bytes taken without asking the
    /// allocator, takes rows of a size whole, and leaves nothing marked where the allocator
    /// refuses; a column of rows of no bytes reads its values at a place aligned for them. Turned
    /// red by a mark read as a place of a row (`FirstUse::base` casting it), or a refusal marked
    /// taken.
    #[test]
    fn one_body_takes_every_columns_rows_and_marks_rows_of_no_bytes() {
        let mut rows = None;
        assert!(
            take_column(&mut rows, 0, 8, 4),
            "rows of no bytes are taken"
        );
        assert!(rows.is_some(), "and marked");

        let mut refused = None;
        let taken = crate::test_heap::refused(|| take_column(&mut refused, 8, 8, 2));
        assert!(!taken, "a refused allocation is no rows");
        assert!(refused.is_none(), "and marks nothing");

        let mut sized = None;
        assert!(
            take_column(&mut sized, 8, 8, 2),
            "CONTROL: the allocator has room"
        );
        let at = sized.expect("the rows");
        assert_eq!(at.as_ptr() as usize % 8, 0, "aligned for the rows");
        // SAFETY: `take_column` took these rows by `take_rows` of the same three.
        unsafe { give_rows(at, 8, 8, 2) };

        let mut empty = FirstUse::<[u64; 0], 4>::counted(2);
        assert!(empty.push([]).is_ok());
        assert!(empty.push([]).is_ok());
        assert!(empty.holds_rows());
        assert_eq!(empty.as_slice().len(), 2);
        assert_eq!(
            empty.as_slice().as_ptr() as usize % core::mem::align_of::<u64>(),
            0,
            "values of no bytes lie at a place aligned for them"
        );
        assert_eq!(empty.into_iter().count(), 2);
    }

    /// The one body that grows a column of any row type and bound makes room by taking all of its
    /// count's rows at its first value, writes each value at its row's stride and counts it, and
    /// refuses a value past the count, leaving the column as it was. Turned red by a count read
    /// from another bound than the column's, or a value written at another stride.
    #[test]
    fn one_body_grows_a_column_of_any_row_type_and_bound() {
        /// Write a `u64` of 7 at `at`.
        ///
        /// # Safety
        /// `at` is valid for writes of a `u64` and aligned for it.
        unsafe fn write_seven(at: NonNull<u8>) {
            // SAFETY: the caller's contract.
            unsafe { at.cast::<u64>().as_ptr().write(7) };
        }
        let mut column = FirstUse::<u64, 8>::counted(2);
        let at = NonNull::from(&mut column).cast::<u8>();
        let (size, align) = (core::mem::size_of::<u64>(), core::mem::align_of::<u64>());
        for held in 1..=2 {
            // SAFETY: `at` is the live column of `u64`s of the bound 8 above, reached by nothing
            // else while it is grown; room is made before each push.
            let (first, len) = unsafe {
                assert!(
                    room_for_one_erased(at, 8, size, align),
                    "room under the count"
                );
                push_one_erased(at, size, write_seven)
            };
            assert_eq!(len, held);
            assert_eq!(first.as_ptr() as usize % align, 0, "aligned for the rows");
        }
        // SAFETY: as above.
        let past = unsafe { room_for_one_erased(at, 8, size, align) };
        assert!(!past, "no room past the count");
        assert_eq!(column.as_slice(), &[7, 7]);
        assert_eq!(column.count(), 2);
    }

    /// A key reads back whole and is counted as the block the key arena would give it, until it is
    /// let go of. Turned red by a key that copies part of its text, or that is counted for other
    /// bytes than the arena's block.
    #[test]
    fn a_key_reads_back_whole_and_is_counted_as_its_block() {
        let budget = budget_of(256);
        // SAFETY: the budget outlives the handle and every key, all of this test's.
        let keys = unsafe { budget.keys() };
        let key = keys.key("demo/key/one").expect("room for the key");
        assert_eq!(key.as_str(), "demo/key/one");
        assert_eq!(&*key, "demo/key/one");
        let block = block_bytes(12).expect("a short key's block");
        assert_eq!(key.block_bytes(), block);
        assert_eq!(budget.counts().used, block);
        drop(key);
        assert_eq!(budget.counts().used, 0);
        assert_eq!(budget.counts().peak, block);
    }

    /// Bytes no one reads as text are kept as they are, counted as a key's block is, and read back
    /// whole; bytes past the bound are refused before anything is counted, as a key is. Turned red
    /// by bytes read back as other bytes, counted otherwise than a key of their length, or a
    /// refusal that counts.
    #[test]
    fn bytes_are_kept_as_given_and_counted_as_a_keys_block() {
        let budget = budget_of(256);
        // SAFETY: as in the test above.
        let keys = unsafe { budget.keys() };
        let schema = [0xff_u8, 0x00, 0xc3, 0x28];
        let held = KeyMaker::<HeapKey>::bytes(&keys, &schema).expect("room for the bytes");
        assert_eq!(held.as_bytes(), schema);
        let block = block_bytes(schema.len()).expect("a short block");
        assert_eq!((held.block_bytes(), budget.counts().used), (block, block));
        let long = std::vec![0xff_u8; crate::caps::MAX_KEYEXPR_BYTES + 1];
        assert_eq!(
            KeyMaker::<HeapKey>::bytes(&keys, &long).err(),
            Some(KeyUnkept::TooLong)
        );
        assert_eq!(budget.counts().refused, 0, "bytes too long ask no room");
        drop(held);
        assert_eq!(budget.counts().used, 0);
    }

    /// Room is as many zero bytes as were asked for, counted as a key's block is and held to no
    /// key's bound, its holder's to write where it lies; more than the budget has is refused and
    /// counted. Turned red by room not zero, of another length, held to a key's bound, or refused
    /// uncounted.
    #[cfg(feature = "filter-room")]
    #[test]
    fn a_budget_counts_room_of_zero_bytes_past_any_keys_length() {
        let long = crate::caps::MAX_KEYEXPR_BYTES + 1;
        let block = block_bytes(long).expect("a block");
        let budget = budget_of(block);
        // SAFETY: as in the test above.
        let keys = unsafe { budget.keys() };
        let mut held = KeyMaker::<HeapKey>::room(&keys, long).expect("room past a key's bound");
        assert!(held.as_bytes().iter().all(|byte| *byte == 0));
        assert_eq!((held.as_bytes().len(), budget.counts().used), (long, block));
        // SAFETY: the bytes are this frame's alone.
        unsafe { held.room().as_mut() }.fill(0xa5);
        assert!(held.as_bytes().iter().all(|byte| *byte == 0xa5));
        assert_eq!(
            KeyMaker::<HeapKey>::room(&keys, 1).err(),
            Some(KeyUnkept::NoRoom)
        );
        assert_eq!(budget.counts().refused, 1);
        drop(held);
        assert_eq!(budget.counts().used, 0);
    }

    /// A key past the session's `MAX_KEYEXPR_BYTES` is too long, and a key past what the budget has
    /// left is no room, counted; neither takes anything, and the bytes a key gave back are taken
    /// again. Turned red by a refusal that counts bytes, or by a budget that does not get back the
    /// bytes of a key let go of.
    #[test]
    fn a_key_past_the_bound_or_the_budget_is_refused_and_takes_nothing() {
        let one = block_bytes(5).expect("a short key's block");
        let budget = budget_of(one * 2);
        // SAFETY: as in the test above.
        let keys = unsafe { budget.keys() };
        let long = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES + 1);
        assert_eq!(keys.key(&long).err(), Some(KeyUnkept::TooLong));
        assert_eq!(budget.counts().refused, 0, "a key too long asks no room");
        let first = keys.key("aaaaa").expect("room for one");
        let second = keys.key("bbbbb").expect("room for two");
        assert_eq!(keys.key("ccccc").err(), Some(KeyUnkept::NoRoom));
        assert_eq!(budget.counts().used, one * 2);
        assert_eq!(budget.counts().refused, 1);
        drop(first);
        let third = keys
            .key("ccccc")
            .expect("the bytes the first key gave back");
        assert_eq!((second.as_str(), third.as_str()), ("bbbbb", "ccccc"));
    }

    /// A budget keeps keys up to the `MAX_KEYEXPR_BYTES` it was made with, lowered under the build's,
    /// and refuses one byte more as too long; a build whose domain is its own value alone has no
    /// lower bound to state.
    #[test]
    fn a_budget_holds_keys_to_the_bound_it_was_made_with() {
        let mut limits = SessionLimits::defaults();
        if limits.select_max_keyexpr_bytes(Quota::at_most(8)).is_err() {
            assert!(
                <crate::limits::MaxKeyexprBytes as LimitSpec>::DOMAIN.is_singleton(),
                "only a domain of one value refuses a lower bound"
            );
            return;
        }
        let budget = KeyBudget::new(256, limits.max_keyexpr_bytes_held());
        // SAFETY: as in the tests above.
        let keys = unsafe { budget.keys() };
        assert_eq!(keys.key(&"k".repeat(9)).err(), Some(KeyUnkept::TooLong));
        let at = keys.key(&"k".repeat(8)).expect("a key of the bound itself");
        assert_eq!(at.as_str().len(), 8);
    }

    /// A budget held to a session's bounds of what its peers write together takes a row of a kind
    /// for each NEW id up to the kind's bound and refuses the next, taking nothing; a row given back
    /// is taken again; each kind is counted apart, the kinds of the declarations each to the one
    /// bound; a budget made alone refuses no row. Turned red by a kind counted against another's
    /// count or bound (`kind`, `session_bound`), by a refused row that is counted, or by a row
    /// given back that stays held.
    #[test]
    fn a_budget_holds_the_rows_its_peers_write_together_to_the_sessions_bounds() {
        let unbound = budget_of(0);
        for _ in 0..64 {
            assert!(
                unbound.take_peer_row(PeerSlot::Subscribers),
                "CONTROL: a budget made alone holds the rows to no bound"
            );
        }
        let mut limits = SessionLimits::defaults();
        let lowered = limits
            .select_session_max_remote_decls(Quota::at_most(2))
            .and_then(|()| limits.select_session_max_peer_keyexpr_aliases(Quota::at_most(1)));
        if lowered.is_err() {
            assert!(
                <crate::limits::SessionMaxRemoteDecls as LimitSpec>::DOMAIN.is_singleton()
                    || <crate::limits::SessionMaxPeerKeyexprAliases as LimitSpec>::DOMAIN
                        .is_singleton(),
                "only a domain of one value refuses a lower bound"
            );
            return;
        }
        let budget = budget_of(0).holding_peer_rows_to(&limits);
        assert!(budget.take_peer_row(PeerSlot::Subscribers));
        assert!(budget.take_peer_row(PeerSlot::Subscribers));
        assert!(
            !budget.take_peer_row(PeerSlot::Subscribers),
            "a third subscriber is past the session's two"
        );
        assert_eq!(
            budget.peer_rows(PeerSlot::Subscribers),
            2,
            "the refusal took nothing"
        );
        assert!(
            budget.take_peer_row(PeerSlot::Tokens) && budget.take_peer_row(PeerSlot::SubRepeats),
            "each kind is counted apart"
        );
        assert!(budget.take_peer_row(PeerSlot::Aliases));
        assert!(
            !budget.take_peer_row(PeerSlot::Aliases),
            "the aliases are held to their own bound"
        );
        budget.give_peer_rows(PeerSlot::Subscribers, 1);
        assert_eq!(budget.peer_rows(PeerSlot::Subscribers), 1);
        assert!(
            budget.take_peer_row(PeerSlot::Subscribers),
            "a row given back is taken again"
        );
        budget.give_peer_rows(PeerSlot::Tokens, 5);
        assert_eq!(
            budget.peer_rows(PeerSlot::Tokens),
            0,
            "a give back past the held stops at none"
        );
    }

    /// A clone is one more holder and takes nothing; the key lives until its last holder is let go
    /// of, and its bytes go back to the budget then. Turned red by a clone that copies the key, or a
    /// drop that gives the allocation back while a holder remains.
    #[test]
    fn a_shared_key_lives_until_its_last_holder() {
        let budget = budget_of(256);
        // SAFETY: as in the tests above.
        let keys = unsafe { budget.keys() };
        let first = keys.key("shared/key").expect("room for the key");
        let used = budget.counts().used;
        let second = first.clone();
        assert_eq!(budget.counts().used, used, "a clone takes nothing");
        assert_eq!(first, second);
        drop(first);
        assert_eq!(second.as_str(), "shared/key");
        assert_eq!(budget.counts().used, used);
        drop(second);
        assert_eq!(budget.counts().used, 0);
    }

    /// A text's canonical form is kept as an allocation of the form's length, counted against the
    /// budget, so a long text whose form fits takes no room for itself; refused, taking nothing: a
    /// text with no form, a form with no room left, which is counted, and any form of a handle of
    /// no budget. Turned red by `BudgetKeys::canon_key` keeping the text as given or asking room
    /// for the text's length.
    #[test]
    fn a_texts_form_is_kept_at_its_own_length_and_refused_taking_nothing() {
        use crate::bounded::CanonUnkept;
        use crate::keyexpr_canon::KeyexprDialect::Pico;
        let long = alloc::format!("demo/{}x", "$*".repeat(40));
        let budget = budget_of(block_bytes("demo/$*x".len()).expect("short"));
        // SAFETY: as in the tests above.
        let keys = unsafe { budget.keys() };
        let form = keys.canon_key(&long, Pico).expect("the form's length fits");
        assert_eq!(form.as_str(), "demo/$*x");
        assert_eq!(keys.counts().used, form.block_bytes());
        assert_eq!(
            keys.canon_key("demo/$*y", Pico).err(),
            Some(CanonUnkept::Unkept(KeyUnkept::NoRoom))
        );
        assert_eq!(
            keys.canon_key("demo//x", Pico).err(),
            Some(CanonUnkept::Refused(
                crate::keyexpr_canon::KeyexprCanonError::EmptyChunk
            ))
        );
        assert_eq!(keys.counts().refused, 1, "the form with no room alone");
        drop(form);
        assert_eq!(keys.counts().used, 0);
        assert_eq!(
            BudgetKeys::default().canon_key("demo/x", Pico).err(),
            Some(CanonUnkept::Unkept(KeyUnkept::NoRoom))
        );
    }

    /// The empty key takes nothing and reads as empty; a table handed no budget keeps no key, the
    /// empty one among them. Turned red by an empty key that is counted, or by a table with no
    /// budget that keeps a key.
    #[test]
    fn the_empty_key_takes_nothing_and_no_budget_keeps_nothing() {
        let budget = budget_of(0);
        // SAFETY: as in the tests above.
        let keys = unsafe { budget.keys() };
        let empty = keys.key("").expect("the empty key takes no room");
        assert_eq!(empty.as_str(), "");
        assert_eq!(empty.block_bytes(), 0);
        assert_eq!(keys.key("a").err(), Some(KeyUnkept::NoRoom));
        let none = BudgetKeys::default();
        assert!(none.budget().is_none());
        assert_eq!(none.key("a").err(), Some(KeyUnkept::NoRoom));
        assert_eq!(none.key("").err(), Some(KeyUnkept::NoRoom));
    }

    /// A value written where the column keeps it takes the column's rows at the first, as a push
    /// does, and one past the count is refused with its write not called. Turned red by a write in
    /// place that does not make the column's room first (`room_for`), which writes a row before the
    /// rows are taken or past the count.
    #[test]
    fn a_value_written_in_place_takes_the_rows_and_holds_the_count() {
        let mut column = FirstUse::<u64, 4>::counted(2);
        // SAFETY: the write leaves a whole value in its row and cannot unwind.
        let first = unsafe {
            column.push_in_place(|row| {
                row.write(7);
            })
        };
        assert_eq!(first.copied(), Some(7));
        assert!(column.holds_rows());
        let mut called = false;
        // SAFETY: as above, for each write.
        unsafe {
            assert!(column
                .push_in_place(|row| {
                    row.write(8);
                })
                .is_some());
            assert!(
                column
                    .push_in_place(|row| {
                        called = true;
                        row.write(9);
                    })
                    .is_none(),
                "one past the count"
            );
        }
        assert!(!called, "a refused write is not called");
        assert_eq!(column.as_slice(), &[7, 8]);
    }

    /// A column whose first value the heap has no room for hands the value back and takes nothing,
    /// and its next value, the heap having room again, takes the rows; a key the heap has no room
    /// for is no room, counted, with none of its bytes kept against the budget. Turned red by a
    /// column that answers a refused `take_column` as rows taken, or by a key whose refused
    /// allocation leaves its bytes counted (`HeapKey::make` without its `refund`).
    #[test]
    fn what_the_heap_has_no_room_for_is_handed_back_and_takes_nothing() {
        let mut column = FirstUse::<u64, 4>::counted(2);
        let back = crate::test_heap::refused(|| column.push(7));
        assert!(matches!(back, Err(CapacityFull(7))));
        assert!(!column.holds_rows(), "a refused first value takes nothing");
        assert!(column.as_slice().is_empty());
        assert!(column.push(8).is_ok(), "the heap has room again");
        assert_eq!(column.as_slice(), &[8]);

        let budget = budget_of(256);
        // SAFETY: as in the tests above.
        let keys = unsafe { budget.keys() };
        let unkept = crate::test_heap::refused(|| keys.key("demo/full").err());
        assert_eq!(unkept, Some(KeyUnkept::NoRoom));
        assert_eq!(budget.counts().used, 0, "nothing kept against the budget");
        assert_eq!(budget.counts().refused, 1);
    }

    /// An owner whose answer is that every thread holds its lock, which leaves its mark to say
    /// whether the lock is held.
    fn held_by_every_thread(_: *const ()) -> bool {
        true
    }

    /// An owner whose answer is that the calling thread does not hold its lock: the thread runs
    /// beside the one that holds it.
    fn held_by_another_thread(_: *const ()) -> bool {
        false
    }

    /// A budget its owner's lock guards makes, shares and lets go of keys while the owner marks the
    /// lock held; a key let go of after the lock is let go of fails a debug build at once. Turned red
    /// by a key's drop that does not ask its budget's guard (`assert_owner_lock` in `HeapKey`'s
    /// drop).
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "that lock not held")]
    fn a_key_let_go_of_outside_its_budgets_lock_fails() {
        let budget = budget_of(256);
        // SAFETY: as in the tests above.
        let keys = unsafe { budget.keys() };
        keys.guard_by_owner_lock(core::ptr::null(), held_by_every_thread);
        keys.owner_lock_taken();
        let key = keys.key("demo/guarded").expect("room");
        drop(key.clone());
        keys.owner_lock_released();
        drop(key);
    }

    /// A key let go of by a thread that does not hold its budget's lock fails a debug build at
    /// once, though the mark says another thread holds the lock: the race the mark alone misses.
    /// Turned red by a guard that reads the owner's mark and not its answer for the calling thread.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "that lock not held")]
    fn a_key_let_go_of_beside_the_thread_that_holds_its_budgets_lock_fails() {
        let budget = budget_of(256);
        // SAFETY: as in the tests above.
        let keys = unsafe { budget.keys() };
        let key = keys.key("demo/beside").expect("room");
        keys.guard_by_owner_lock(core::ptr::null(), held_by_another_thread);
        keys.owner_lock_taken();
        drop(key);
    }

    /// The CONTROL: keys made, shared and let go of while the lock is marked held, and one let go of
    /// once the owner holds the budget alone, pass, and every byte goes back; the handle reads its
    /// budget's counts, and one of no budget counts nothing. Turned red by a guard that fails a key
    /// touched under the lock, or by an owner alone still checked.
    #[test]
    fn keys_under_their_budgets_lock_or_with_the_owner_alone_pass() {
        let budget = budget_of(256);
        // SAFETY: as in the tests above.
        let keys = unsafe { budget.keys() };
        keys.guard_by_owner_lock(core::ptr::null(), held_by_every_thread);
        keys.owner_lock_taken();
        let key = keys.key("demo/guarded").expect("room");
        let alone = keys.key("demo/alone").expect("room");
        drop(key.clone());
        drop(key);
        keys.owner_lock_released();
        keys.guard_by_owner_lock(core::ptr::null(), held_by_another_thread);
        keys.owner_alone();
        drop(alone);
        assert_eq!(keys.counts().used, 0);
        assert_eq!(
            keys.counts(),
            budget.counts(),
            "the handle reads its budget"
        );
        assert_eq!(BudgetKeys::default().counts(), KeyCounts::default());
    }
}
