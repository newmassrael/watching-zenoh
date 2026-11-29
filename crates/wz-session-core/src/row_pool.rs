// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows the faces of a session keep what their peers write in: for a session of many faces one
//! pool of each kind of row that they share, and for a session of one face a span of that face's
//! own for each table (`docs/c-abi-no-heap-pools.md`, section 4.5).
//!
//! # Why
//!
//! A table a peer writes is bounded for each peer (`MAX_REMOTE_DECLS` and its kin), and a session
//! that holds many peers reserving that bound for each of them reserves its faces times the worst
//! one. zenoh-pico takes each such row from its heap as it comes, with no bound. A pool sized by
//! what the whole session may hold keeps the bound of each peer, reserves the session's sum once,
//! and a peer that declares little leaves its share to the others. A session of one face has no
//! one to share with: its tables take the rows of their bound in spans of their own, laid out as
//! an inline table lays them out, and carry no link and no pool state.
//!
//! # One untyped core, thin typed wrappers
//!
//! Everything a pool and a table do to their rows (taking a row off the free list, linking it into
//! a table, walking, unlinking and compacting, giving rows back, carving spans, counting) is done
//! once, by an untyped core that knows a kind of row only as values: the bytes and alignment of a
//! row in either layout, where a pool's row keeps its link, and how its item is dropped
//! ([`RowShape`]). The core is compiled once for every kind of row and every bound, and its entry
//! points are kept out of line so an optimizer does not copy them back into each caller. A table's
//! bound `N` reaches it as a value.
//!
//! What is typed is thin: a kind ([`Seq`], [`Keyed`]) writes its item into a row, reads it out
//! and lends it, and the wrappers ([`RowPool`], [`RowSpace`], [`PooledRows`]) hand the core its
//! shape and the kind its rows. Every `unsafe` is in this module, each with the invariant it rests on.
//!
//! # Two layouts of one kind of row
//!
//! In a table's own span a row is the item itself, packed as an inline table packs it. In a shared
//! pool a row also carries its link: the next row of the table that holds it and a generation, two
//! `u16`s past the item's fields, in what the item's alignment would leave as padding where there is
//! any. The item's fields lie at the same offsets in both layouts (both are `repr(C)` with the same
//! leading fields), so a kind reaches its item the same way in either.
//!
//! # Rows and handles of a shared pool
//!
//! A row is taken from the free list, or else from the rows no table has touched yet, and given
//! back to the free list. Its generation moves when it is taken and when it is given back, odd
//! while it is held: a [`RowHandle`] names a row and the generation it was taken at, so a handle
//! kept past the row's return names nothing rather than the row's next holder. A row handed out by
//! handle is marked as such, so no handle ever reaches a row a table holds. A pool names its rows
//! by `u16`, so it holds at most [`MAX_POOL_ROWS`], which a session's open holds its limits to.
//!
//! A [`PooledRows`] is one table: in a shared pool the rows it holds, in the order they were pushed,
//! linked through the rows; in a span of its own the rows from the span's start. Either way it is a
//! head of two `u16`s, its first row and its count, and no pointer: it names its rows by index in a
//! space its owner holds once and lends it for each operation ([`PooledRows::lend`]), the arena and
//! index of a textbook arena. A lookup walks the table's own rows, as a scan of an inline table
//! does; clearing the table gives back exactly its rows, one step each.
//!
//! # Who pairs a table with its space
//!
//! A head carries no mark of the space it was attached to: on a target where a `u64` aligns to 4
//! (i386 System V) the inline twin of a keyed table keeps 8 bytes beside its rows and that of a
//! sequence 4, exactly the head's counters, so no byte is left for one. The pairing is its owner's:
//! the one value that holds both the table and the handle that reaches its space (a peer's table of
//! a face, holding the session's key arena, which names the session's rows), which lends that space
//! and no other ([`PooledRows::lend`]'s contract, stated once in that owner). A space of the other
//! form (a pool for a table of a span of its own, or the reverse) is read as none by the core.
//!
//! # Who holds which rows
//!
//! A pool is reached through [`RowPool`], a handle whose copies name the same rows, and any number of
//! tables take rows of it. A span of one table's own is a [`RowSpace`] that is not copied: its owner
//! attaches one table to it, so two tables never lay rows over each other. A session hands its
//! tables either through a [`RowSource`], which hands a pool to every table that asks and an own
//! span to the first. What a table is lent for an operation is a [`RowSpace`] its owner holds; the
//! table keeps no copy of it.
//!
//! # Refusal
//!
//! A push past the table's own bound `N`, past its span's rows, or that its pool has no row for,
//! is refused as a full inline table refuses it, the value handed back. A table counts what it
//! refused exactly as its inline twin does: a keyed table as [`crate::id_map::FixedIdMap`] does
//! ([`crate::id_map::PooledIdMap`]), a sequence not at all, as a [`BoundedVec`] counts nothing. A
//! shared pool counts what it refused ([`RowCounts::refused`]).
//!
//! # Memory, one thread, and the lifetime
//!
//! Every row lies in memory an [`Arena`] lent at a session's open; nothing is allocated after it. As
//! the key arena's ([`crate::key_arena`]): a pool's state is kept in cells, so a [`RowPool`] and every
//! table that holds rows of one are neither `Send` nor `Sync`, and every space a table is lent lives
//! until the memory the arena was made over is given back ([`Arena::over`]'s contract, which every
//! pointer here rests on).
//!
//! [`RowShape`]: crate::row_pool::RowShape
//! [`Seq`]: crate::row_pool::Seq
//! [`Keyed`]: crate::row_pool::Keyed
//! [`RowPool`]: crate::row_pool::RowPool
//! [`RowSpace`]: crate::row_pool::RowSpace
//! [`PooledRows`]: crate::row_pool::PooledRows
//! [`RowHandle`]: crate::row_pool::RowHandle
//! [`MAX_POOL_ROWS`]: crate::row_pool::MAX_POOL_ROWS
//! [`RowSource`]: crate::row_pool::RowSource
//! [`PooledRows::lend`]: crate::row_pool::PooledRows::lend
//! [`BoundedVec`]: crate::bounded::BoundedVec
//! [`RowCounts::refused`]: crate::row_pool::RowCounts::refused
//! [`Arena`]: crate::bounded::Arena
//! [`Arena::over`]: crate::bounded::Arena::over

use core::cell::Cell;
use core::fmt;
use core::marker::PhantomData;
use core::mem::{align_of, needs_drop, offset_of, size_of};
use core::ptr::{self, addr_of, addr_of_mut, NonNull};

#[cfg(feature = "alloc")]
use crate::bounded::SeqBacking;
use crate::bounded::{Arena, BoundedVec, CapacityFull, LendRefused, Storage, ARENA_ALIGN};

/// No row: the end of a list and of the free list.
const NIL: u16 = u16::MAX;

/// The `first` of a table that takes rows of a shared pool and holds none. A pooled head names its
/// first row by the row's index plus one, so such a table is all zero bytes, as an empty table of
/// the region's form is, and the word wraps to [`NIL`] as a row's index (`RawRows::first_row`).
const NO_ROW: u16 = 0;

/// The next row of a row of a shared pool handed out by handle ([`RowPool::take`]): no table links
/// it, and no index of a row is this.
const HANDED: u16 = u16::MAX - 1;

/// The mark of a span of one table's own: its form is this and its rows, and the `first` of a table
/// whose rows lie in one is this alone.
const DENSE: u16 = 0x8000;

/// The `first` of a table handed no space: no pooled head names a row by this, a row's index plus
/// one being at most [`MAX_POOL_ROWS`].
const BARE: u16 = 0x7FFF;

/// The most rows a pool, or a table's own span, holds: a row is named by a `u16` below
/// the bit that marks a span of one table's own, and the largest of those is no row.
pub const MAX_POOL_ROWS: usize = 0x7FFE;

/// What a row of a shared pool carries besides its item: the next row of the table, or of the free
/// list, that holds it, and its generation.
#[derive(Clone, Copy)]
struct Link {
    next: u16,
    generation: u16,
}

/// How a kind of row is laid out, as values: all the core knows of a kind ([`RowKind::SHAPE`]).
///
/// Made by this module's kinds alone, as a constant of each, whose fields are checked when it is
/// made: both layouts start on at most an arena's alignment, and the link lies inside a pool's
/// row, aligned for it, past the item's fields.
pub struct RowShape {
    /// The bytes of a row of a table's own span: the item alone.
    item_bytes: usize,
    /// The alignment of a row of a table's own span; a power of two, at most [`ARENA_ALIGN`].
    item_align: usize,
    /// The bytes of a row of a shared pool: the item's fields and the link, a multiple of the
    /// row's alignment, which is at most [`ARENA_ALIGN`].
    slot_bytes: usize,
    /// Where a pool's row keeps its link, past the item's fields.
    link_at: usize,
    /// Whether a row starts with its id, a `u64` ([`Keyed`]).
    keyed: bool,
    /// Drops the item at a row in place; `None` when the item needs no drop.
    drop: Option<unsafe fn(NonNull<u8>)>,
}

impl RowShape {
    /// The shape of rows that are a `Row` in a table's own span and a `Slot` in a pool, whose link
    /// lies at `link_at`; `same_fields` states that the item's fields lie at the same offsets in
    /// both, which the kind reads off their declarations.
    const fn of<Row, Slot>(
        link_at: usize,
        keyed: bool,
        drop: Option<unsafe fn(NonNull<u8>)>,
        same_fields: bool,
    ) -> Self {
        assert!(
            same_fields,
            "an item's fields lie where they lie in a pool's row"
        );
        assert!(
            align_of::<Row>() <= ARENA_ALIGN && align_of::<Slot>() <= ARENA_ALIGN,
            "a row asks for more alignment than an arena's spans start on"
        );
        let link_end = match link_at.checked_add(size_of::<Link>()) {
            Some(end) => end,
            None => usize::MAX,
        };
        assert!(
            matches!(link_at.checked_rem(align_of::<Link>()), Some(0))
                && link_end <= size_of::<Slot>(),
            "a pool's row keeps its link inside it, aligned for it"
        );
        Self {
            item_bytes: size_of::<Row>(),
            item_align: align_of::<Row>(),
            slot_bytes: size_of::<Slot>(),
            link_at,
            keyed,
            drop,
        }
    }

    /// The bytes a shared pool of `rows` rows takes in an arena: its state, one span, then its
    /// rows. `None` past [`MAX_POOL_ROWS`] or the address space.
    const fn pool_bytes(&self, rows: usize) -> Option<usize> {
        if rows > MAX_POOL_ROWS {
            return None;
        }
        match rows.checked_mul(self.slot_bytes) {
            Some(slots) => match Arena::span(slots) {
                Some(slots) => slots.checked_add(STATE_BYTES),
                None => None,
            },
            None => None,
        }
    }

    /// The bytes a table's own span of `rows` rows takes, not rounded to an arena's spans. `None`
    /// past [`MAX_POOL_ROWS`] or the address space.
    const fn own_bytes(&self, rows: usize) -> Option<usize> {
        if rows > MAX_POOL_ROWS {
            return None;
        }
        rows.checked_mul(self.item_bytes)
    }
}

/// Drop the item the row at `row` holds, where its kind's items need it.
///
/// # Safety
/// The row holds an item of the kind `shape` describes, which nothing reaches after: it is dropped
/// once, here.
unsafe fn drop_item(shape: &RowShape, row: NonNull<u8>) {
    if let Some(drop) = shape.drop {
        // SAFETY: the caller's contract; `drop` is the kind's, made for its rows.
        unsafe { drop(row) }
    }
}

/// The state of a shared pool, kept at the start of the span it was lent, its rows following it
/// at [`STATE_BYTES`]. Its counters are `u16`s, as the pool names its rows by them.
struct PoolState {
    /// How many rows there are.
    rows: u16,
    /// The rows below this have been written a link; none at or past it has.
    top: Cell<u16>,
    /// The first free row below `top`, or [`NIL`].
    free: Cell<u16>,
    /// The rows held.
    used: Cell<u16>,
    /// The most `used` has been.
    peak: Cell<u16>,
    /// The rows refused for want of one, saturating.
    refused: Cell<u16>,
}

/// The bytes a pool's state takes at the start of its span: a whole span of an arena, so its rows
/// start on an arena's alignment.
const STATE_BYTES: usize = match Arena::span(size_of::<PoolState>()) {
    Some(bytes) => bytes,
    // Never taken: the assertion below stops the build that would take it.
    None => usize::MAX,
};

// A pool's state fits the address space, or the build does not compile.
const _: () = assert!(
    Arena::span(size_of::<PoolState>()).is_some(),
    "a pool's state fits the address space"
);

/// A shared pool, as the core reaches it: the start of the span it was lent (`RawSpace::lent_pool`).
///
/// Invariant: `base` is the start of a span an arena lent, aligned to [`ARENA_ALIGN`] and at least
/// the pool's bytes long ([`RowShape::pool_bytes`]), its state written at its start, valid for as
/// long as any handle or table that names it lives (`Arena::over`'s contract), and laid out for one
/// shape, the one every caller of a pool passes.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Pool {
    base: NonNull<u8>,
}

impl Pool {
    /// The pool's state.
    fn state(&self) -> &PoolState {
        // SAFETY: the invariant: the span starts with the state, written when it was lent, aligned
        // for it, and alive; it is reached through shared references alone, its counters cells.
        unsafe { self.base.cast::<PoolState>().as_ref() }
    }

    /// The row at `at`, one a link has been written to.
    fn slot(&self, shape: &RowShape, at: u16) -> NonNull<u8> {
        debug_assert!(at < self.state().top.get(), "a row past those written");
        // SAFETY: `at` is below `top`, at most the pool's rows, so the row lies inside the span:
        // its rows start one state's span from its start, each `slot_bytes` long. The offset is
        // below the pool's bytes, which `RowShape::pool_bytes` summed checked when it was laid,
        // so neither step wraps.
        unsafe {
            self.base.add(
                usize::from(at)
                    .wrapping_mul(shape.slot_bytes)
                    .wrapping_add(STATE_BYTES),
            )
        }
    }

    /// The link of the row at `at`.
    fn link(&self, shape: &RowShape, at: u16) -> Link {
        // SAFETY: the row lies inside the pool (`slot`) and starts on its alignment, which the
        // shape's link offset keeps for a link; the link was written when the row was first taken,
        // before any read, and only the core writes links, by value, apart from the item's fields.
        unsafe {
            self.slot(shape, at)
                .add(shape.link_at)
                .cast::<Link>()
                .read()
        }
    }

    /// Write the link of the row at `at`.
    fn set_link(&self, shape: &RowShape, at: u16, link: Link) {
        // SAFETY: as `link`: the link lies inside the row, apart from the item's fields.
        unsafe {
            self.slot(shape, at)
                .add(shape.link_at)
                .cast::<Link>()
                .write(link)
        }
    }

    /// The row after the one at `at`, in the list or the free list that holds it.
    fn next(&self, shape: &RowShape, at: u16) -> u16 {
        self.link(shape, at).next
    }

    /// Make `next` follow the row at `at`.
    fn set_next(&self, shape: &RowShape, at: u16, next: u16) {
        let mut link = self.link(shape, at);
        link.next = next;
        self.set_link(shape, at, link);
    }

    /// A row off the free list, or else one no table has touched, held from now on with `next` as
    /// what follows it, and the generation it is held at; `None`, counted, when every row is held.
    /// The row holds no item.
    #[inline(never)]
    fn take(&self, shape: &RowShape, next: u16) -> Option<(u16, u16)> {
        let state = self.state();
        let at = match state.free.get() {
            NIL => {
                let top = state.top.get();
                if top == state.rows {
                    state.refused.set(state.refused.get().saturating_add(1));
                    return None;
                }
                // Below `rows`, so one more is a row of the pool.
                state.top.set(top.saturating_add(1));
                self.set_link(
                    shape,
                    top,
                    Link {
                        next: NIL,
                        generation: 0,
                    },
                );
                top
            }
            at => {
                state.free.set(self.next(shape, at));
                at
            }
        };
        let mut link = self.link(shape, at);
        // From even to odd: the row is held. `u16::MAX` is odd, so the parity holds as it wraps.
        link.generation = link.generation.wrapping_add(1);
        link.next = next;
        self.set_link(shape, at, link);
        let used = state.used.get().saturating_add(1);
        state.used.set(used);
        state.peak.set(state.peak.get().max(used));
        Some((at, link.generation))
    }

    /// Put the held row at `at` on the free list.
    ///
    /// # Safety
    /// The row is held, it holds no item (it was moved out or dropped), and no table links to it.
    #[inline(never)]
    unsafe fn release(&self, shape: &RowShape, at: u16) {
        let state = self.state();
        let mut link = self.link(shape, at);
        debug_assert_eq!(link.generation & 1, 1, "a row given back twice");
        link.generation = link.generation.wrapping_add(1);
        link.next = state.free.get();
        self.set_link(shape, at, link);
        state.free.set(at);
        state.used.set(state.used.get().saturating_sub(1));
    }

    /// Whether `handle` names a row handed out by handle and held since.
    fn holds(&self, shape: &RowShape, handle: RowHandle) -> bool {
        if handle.at >= self.state().top.get() {
            return false;
        }
        let link = self.link(shape, handle.at);
        link.next == HANDED && link.generation == handle.generation
    }

    /// What the pool holds now.
    fn counts(&self) -> RowCounts {
        let state = self.state();
        RowCounts {
            rows: usize::from(state.rows),
            used: usize::from(state.used.get()),
            peak: usize::from(state.peak.get()),
            untouched: usize::from(state.rows.saturating_sub(state.top.get())),
            refused: u32::from(state.refused.get()),
        }
    }
}

/// Where the tables of one kind keep their rows, untyped: a shared pool's span, or a table's own.
///
/// Invariant: `at` is the start of memory an arena lent, alive as long as anything names it; for a
/// pool ([`NIL`]) it holds a pool as [`Pool`] states; for an own span ([`DENSE`] and its rows) it is
/// aligned for the rows of the shape it was made for and holds that many of them.
#[derive(Clone, Copy, PartialEq, Eq)]
struct RawSpace {
    /// The pool's state, or the first row of a table's own span.
    at: NonNull<u8>,
    /// [`NIL`] for a shared pool; [`DENSE`] and the rows for a span of one table's own.
    form: u16,
}

impl RawSpace {
    /// No space: neither a pool nor a span. Every table reads it as none, holding nothing in it and
    /// refusing; its address is never read.
    const NONE: Self = Self {
        at: NonNull::dangling(),
        form: 0,
    };

    /// A pool of `rows` rows of `shape`, lent from `arena`, none of them held. Refused, taking
    /// nothing, past what is left or past [`MAX_POOL_ROWS`].
    #[inline(never)]
    fn lent_pool(arena: &mut Arena, shape: &RowShape, rows: usize) -> Result<Self, LendRefused> {
        let at = arena.lend_span(shape.pool_bytes(rows))?;
        // SAFETY: the span is the arena's next, aligned to `ARENA_ALIGN` (at least the state's
        // alignment), `pool_bytes` long and lent to nothing before; `pool_bytes` answered, so `rows`
        // is at most `MAX_POOL_ROWS` and fits the state's counter.
        unsafe {
            at.cast::<PoolState>().as_ptr().write(PoolState {
                rows: rows as u16,
                top: Cell::new(0),
                free: Cell::new(NIL),
                used: Cell::new(0),
                peak: Cell::new(0),
                refused: Cell::new(0),
            });
        }
        Ok(Self { at, form: NIL })
    }

    /// A span of one table's own of `rows` rows of `shape`, lent from `arena`, none of them
    /// holding an item. Refused, taking nothing, past what is left or past [`MAX_POOL_ROWS`].
    #[inline(never)]
    fn lent_own(arena: &mut Arena, shape: &RowShape, rows: usize) -> Result<Self, LendRefused> {
        // The span starts on an arena's alignment, at least the rows' (`RowShape::of`).
        let at = arena.lend_span(shape.own_bytes(rows))?;
        Ok(Self {
            at,
            form: DENSE | rows as u16,
        })
    }

    /// The pool, if this is one.
    fn pool(&self) -> Option<Pool> {
        (self.form == NIL).then_some(Pool { base: self.at })
    }

    /// How many rows there are.
    fn rows(&self) -> usize {
        match self.pool() {
            Some(pool) => usize::from(pool.state().rows),
            None => usize::from(self.form & !DENSE),
        }
    }
}

/// Where a table's rows lie, as the core reaches them.
enum Lay {
    /// Nowhere: the table was handed no space.
    Bare,
    /// A span of its own, its rows from `base`, `rows` of them.
    Own { base: NonNull<u8>, rows: u16 },
    /// A pool it shares.
    Pool(Pool),
}

/// Where a walk over a table stands: the row, and in a shared pool the one before it.
#[derive(Clone, Copy)]
struct Place {
    at: u16,
    prev: u16,
}

/// One table's rows, untyped: the head every [`PooledRows`] is, two counters and no pointer. The
/// head names its rows by index in a space its owner holds once and passes to every operation
/// (`space` below): a table cannot reach its rows without it, and two tables of one owner never
/// carry a copy of where the owner's rows lie.
///
/// Invariant: `first` is [`BARE`] and `len` zero for a table made with no space ([`Self::new`]);
/// [`DENSE`] for a table whose rows are an own span, the first `len` rows of that span holding
/// items; otherwise the table takes rows of a shared pool, `first` the index plus one of the first
/// of the `len` rows it holds, linked in push order, or [`NO_ROW`] while it holds none. A head of
/// all zero bytes is the last: a table made over zeroed memory and handed no space reads a pool
/// as its own and any other space as none. Every row the table holds holds
/// an item of the kind of the shape every caller passes it, in the space every caller passes it: the
/// one the table was attached to ([`Self::attach`]). A space whose form disagrees with the head's
/// (a pool for a dense head, an own span for a pooled one) is read as none: the table holds nothing
/// in it and refuses.
struct RawRows {
    /// [`BARE`], [`DENSE`], or in a shared pool the first row's index plus one, or [`NO_ROW`].
    first: u16,
    len: u16,
}

impl RawRows {
    /// A table of no rows and no space.
    const fn new() -> Self {
        Self {
            first: BARE,
            len: 0,
        }
    }

    /// Where the rows lie in `space`, as this head names them.
    fn lay(&self, space: RawSpace) -> Lay {
        match self.first {
            BARE => Lay::Bare,
            DENSE if space.form & DENSE != 0 && space.form != NIL => Lay::Own {
                base: space.at,
                rows: space.form & !DENSE,
            },
            DENSE => Lay::Bare,
            _ if space.form == NIL => Lay::Pool(Pool { base: space.at }),
            _ => Lay::Bare,
        }
    }

    fn len(&self) -> usize {
        usize::from(self.len)
    }

    /// The first row of a table that takes rows of a shared pool, or [`NIL`] while it holds none.
    fn first_row(&self) -> u16 {
        self.first.wrapping_sub(1)
    }

    /// Name `at` the first row of a table that takes rows of a shared pool, none for [`NIL`].
    fn set_first_row(&mut self, at: u16) {
        self.first = at.wrapping_add(1);
    }

    /// The rows the table holds, as a table of their own in the same pool, and this one left
    /// holding none in the pool: `None`, taking nothing, where its rows lie in a span of its own,
    /// which no second table may hold rows of. Needs no space: a pooled head is its first row and
    /// its count, which the table split off takes as they are.
    fn split_off(&mut self) -> Option<Self> {
        match self.first {
            DENSE => None,
            BARE => Some(Self::new()),
            first => {
                let held = Self {
                    first,
                    len: self.len,
                };
                self.first = NO_ROW;
                self.len = 0;
                Some(held)
            }
        }
    }

    /// Take the rows pushed from here on from `space`. A table already taking rows of a space of
    /// the same form keeps its rows: its owner hands each of its tables one space and no other. A
    /// table that held rows of a space of another form cannot give them back without that space,
    /// which its owner does first ([`Self::clear`]); here they would be forgotten, never reached.
    fn attach(&mut self, space: RawSpace) {
        if space.form != NIL && space.form & DENSE == 0 {
            // No space: nothing to take rows of.
            return;
        }
        // The head of a table that holds none in a space of this form.
        let form = if space.form == NIL { NO_ROW } else { DENSE };
        let same = match self.first {
            BARE => false,
            DENSE => form == DENSE,
            _ => form == NO_ROW,
        };
        if same {
            return;
        }
        debug_assert_eq!(
            self.len, 0,
            "a table attached elsewhere while it holds rows"
        );
        self.first = form;
        self.len = 0;
    }

    /// A row for one more item in `space`, held by the table from now on, or `None` when the
    /// table holds `bound`, its span has no row left, it has no space, or its pool has none, which
    /// the pool counts. A table that counts what it refused ([`crate::id_map::PooledIdMap`])
    /// counts the `None` itself.
    ///
    /// # Safety
    /// `space` is the one the table was attached to, and the caller writes an item of the kind
    /// `shape` describes into the row before anything else reaches the table.
    #[inline(never)]
    unsafe fn reserve(
        &mut self,
        space: RawSpace,
        shape: &RowShape,
        bound: usize,
    ) -> Option<NonNull<u8>> {
        if self.len() >= bound {
            return None;
        }
        let row = match self.lay(space) {
            // SAFETY: `len` is below the span's rows, so the row lies inside the span, past the
            // rows that hold items.
            Lay::Own { base, rows } if self.len < rows => unsafe {
                own_row(base, shape, self.len())
            },
            Lay::Own { .. } | Lay::Bare => return None,
            Lay::Pool(pool) => {
                let (at, _) = pool.take(shape, NIL)?;
                self.append(pool, shape, at);
                pool.slot(shape, at)
            }
        };
        // Below the bound and the span's rows, both at most `MAX_POOL_ROWS`.
        self.len = self.len.saturating_add(1);
        Some(row)
    }

    /// Link the row at `at`, just taken from `pool`, after the table's last.
    fn append(&mut self, pool: Pool, shape: &RowShape, at: u16) {
        let mut last = self.first_row();
        if last == NIL {
            self.set_first_row(at);
            return;
        }
        // No tail is kept: the walk to the last row is over the table's own rows, at most its
        // bound, as a lookup is.
        loop {
            let next = pool.next(shape, last);
            if next == NIL {
                break;
            }
            last = next;
        }
        pool.set_next(shape, last, at);
    }

    /// Where a walk over the rows in `space` starts.
    fn start(&self, space: RawSpace) -> Option<Place> {
        if self.len == 0 {
            return None;
        }
        let at = match self.lay(space) {
            Lay::Own { .. } => 0,
            Lay::Pool(_) => self.first_row(),
            Lay::Bare => return None,
        };
        Some(Place { at, prev: NIL })
    }

    /// The row at a walk's place `at` and that place, `at` moved on to the next: the one step of
    /// every walk over a table, kept out of line so a walk costs each of its callers a call.
    #[inline(never)]
    fn step(
        &self,
        space: RawSpace,
        shape: &RowShape,
        at: &mut Option<Place>,
    ) -> Option<(Place, NonNull<u8>)> {
        let place = (*at)?;
        let (row, next) = match self.lay(space) {
            Lay::Own { base, .. } => {
                let next = place.at.saturating_add(1);
                // SAFETY: a place of a walk is below the table's length, inside its span.
                let row = unsafe { own_row(base, shape, usize::from(place.at)) };
                (row, (next < self.len).then_some(next))
            }
            Lay::Pool(pool) => {
                let next = pool.next(shape, place.at);
                (pool.slot(shape, place.at), (next != NIL).then_some(next))
            }
            Lay::Bare => return None,
        };
        *at = next.map(|next| Place {
            at: next,
            prev: place.at,
        });
        Some((place, row))
    }

    /// The first row `which` accepts and where it lies, each row handed to it once, holding its
    /// item.
    #[inline(never)]
    fn find(
        &self,
        space: RawSpace,
        shape: &RowShape,
        which: &mut dyn FnMut(NonNull<u8>) -> bool,
    ) -> Option<(Place, NonNull<u8>)> {
        let mut at = self.start(space);
        while let Some((place, row)) = self.step(space, shape, &mut at) {
            if which(row) {
                return Some((place, row));
            }
        }
        None
    }

    /// The row of `id` and where it lies: the place and the row [`Self::find`] would hand back for
    /// a row that holds `id`.
    ///
    /// Every received sample whose key a peer named by an id looks its id up here, so the walk is
    /// one loop of the table's layout, read once, with the compare in it: no step out of line and
    /// no call through a predicate for each row.
    ///
    /// # Safety
    /// `shape` is a keyed kind's: every row starts with its id, a `u64`.
    #[inline(never)]
    unsafe fn find_id(
        &self,
        space: RawSpace,
        shape: &RowShape,
        id: u64,
    ) -> Option<(Place, NonNull<u8>)> {
        debug_assert!(shape.keyed, "an id is read off a keyed row alone");
        // SAFETY: the caller's contract; a row the table holds holds an item and starts on its
        // alignment, at least an id's.
        let holds = |row: NonNull<u8>| unsafe { row.cast::<u64>().read() } == id;
        if self.len == 0 {
            return None;
        }
        match self.lay(space) {
            Lay::Own { base, .. } => (0..self.len).find_map(|at| {
                // SAFETY: `at` is below the table's length, so the row lies inside its span and
                // holds an item.
                let row = unsafe { own_row(base, shape, usize::from(at)) };
                let prev = at.checked_sub(1).unwrap_or(NIL);
                holds(row).then_some((Place { at, prev }, row))
            }),
            Lay::Pool(pool) => {
                let (mut at, mut prev) = (self.first_row(), NIL);
                loop {
                    let row = pool.slot(shape, at);
                    if holds(row) {
                        return Some((Place { at, prev }, row));
                    }
                    let next = pool.next(shape, at);
                    if next == NIL {
                        return None;
                    }
                    (prev, at) = (at, next);
                }
            }
            Lay::Bare => None,
        }
    }

    /// Take the row at `place` out of the table, the order of the rest kept, and where the walk
    /// goes next. With `drop` its item is dropped here; a drop that panics leaks the rows from it on
    /// rather than dropping one twice.
    ///
    /// # Safety
    /// `place` is a place of a walk over this table in `space`. Without `drop` its item was moved
    /// out: the row holds none.
    #[inline(never)]
    unsafe fn detach(
        &mut self,
        space: RawSpace,
        shape: &RowShape,
        place: Place,
        drop: bool,
    ) -> Option<Place> {
        match self.lay(space) {
            Lay::Own { base, .. } => {
                let (at, len) = (usize::from(place.at), self.len());
                if drop {
                    self.len = place.at;
                    // SAFETY: the row holds an item, dropped once, and the table no longer counts it.
                    unsafe { drop_item(shape, own_row(base, shape, at)) };
                }
                // A place of a walk is below the length, so the rows after it are `after`, exact.
                let after = len.saturating_sub(at).saturating_sub(1);
                // SAFETY: the rows past `at` up to the old length hold items, inside the span; they
                // move down by one row as bytes, over the row that now holds none. Their bytes are
                // within the span's, which `RowShape::own_bytes` counted checked.
                unsafe {
                    ptr::copy(
                        own_row(base, shape, at.saturating_add(1)).as_ptr(),
                        own_row(base, shape, at).as_ptr(),
                        after.wrapping_mul(shape.item_bytes),
                    );
                }
                self.len = len.saturating_sub(1) as u16;
                (place.at < self.len).then_some(place)
            }
            Lay::Pool(pool) => {
                let next = pool.next(shape, place.at);
                if place.prev == NIL {
                    self.set_first_row(next);
                } else {
                    pool.set_next(shape, place.prev, next);
                }
                self.len = self.len.saturating_sub(1);
                if drop {
                    // SAFETY: the row holds an item, dropped once; no table links to it any more,
                    // and it goes back after, so a drop that panics leaks the row.
                    unsafe { drop_item(shape, pool.slot(shape, place.at)) };
                }
                // SAFETY: the row is held, holds no item now, and no table links to it.
                unsafe { pool.release(shape, place.at) };
                (next != NIL).then_some(Place {
                    at: next,
                    prev: place.prev,
                })
            }
            Lay::Bare => None,
        }
    }

    /// Keep only the rows `keep` accepts, in order, each row handed to it once holding its item;
    /// each other row's item is dropped and the row given back.
    ///
    /// # Safety
    /// `space` is the one the table was attached to.
    #[inline(never)]
    unsafe fn retain(
        &mut self,
        space: RawSpace,
        shape: &RowShape,
        keep: &mut dyn FnMut(NonNull<u8>) -> bool,
    ) {
        let mut at = self.start(space);
        while let Some((place, row)) = self.step(space, shape, &mut at) {
            if !keep(row) {
                // SAFETY: the place is one of this walk, its row holding an item.
                at = unsafe { self.detach(space, shape, place, true) };
            }
        }
    }

    /// Give every row back, each item dropped, as a retain that keeps none: one step for each row
    /// the table holds. A drop that panics leaks the rows after it rather than dropping one twice.
    ///
    /// # Safety
    /// `space` is the one the table was attached to.
    #[inline(never)]
    unsafe fn clear(&mut self, space: RawSpace, shape: &RowShape) {
        // SAFETY: the caller's contract.
        unsafe { self.retain(space, shape, &mut |_: NonNull<u8>| false) };
    }
}

/// Row `at` of an own span at `base`.
///
/// # Safety
/// `at` is at most the span's rows: the row lies inside the span or at its end.
unsafe fn own_row(base: NonNull<u8>, shape: &RowShape, at: usize) -> NonNull<u8> {
    // SAFETY: the caller's contract. The offset is at most the span's bytes, which
    // `RowShape::own_bytes` counted checked when it was carved, so the product does not wrap.
    unsafe { base.add(at.wrapping_mul(shape.item_bytes)) }
}

/// The start and end of `rows` rows of `shape` laid after `from` bytes of a span, aligned for
/// them. `None` past [`MAX_POOL_ROWS`] or the address space.
const fn place(from: usize, shape: &RowShape, rows: usize) -> Option<(usize, usize)> {
    // An alignment is a power of two, so one less is its mask, exact.
    let mask = shape.item_align.saturating_sub(1);
    let start = match from.checked_add(mask) {
        Some(up) => up & !mask,
        None => return None,
    };
    match shape.own_bytes(rows) {
        Some(bytes) => match start.checked_add(bytes) {
            Some(end) => Some((start, end)),
            None => None,
        },
        None => None,
    }
}

/// One span of an arena that several tables' own spans are carved from, each from where the one
/// before ends, aligned for its rows: the tables of one face that share a bound, in one span
/// rounded to an arena's once and not once for each.
pub struct OwnSpans {
    at: NonNull<u8>,
    bytes: usize,
    laid: usize,
}

impl OwnSpans {
    /// Where the rows of a table of `rows` rows of `K` end, laid after `from` bytes of a span: what
    /// a plan of the span adds up, in the order the span is carved. `None` when `from` is, past
    /// [`MAX_POOL_ROWS`], or past the address space.
    pub const fn after<K: RowKind>(from: Option<usize>, rows: usize) -> Option<usize> {
        match from {
            Some(from) => match place(from, K::SHAPE, rows) {
                Some((_, end)) => Some(end),
                None => None,
            },
            None => None,
        }
    }

    /// A span of `bytes` bytes lent from `arena` to carve own spans from. Refused, taking nothing,
    /// past what is left.
    pub fn lent(arena: &mut Arena, bytes: usize) -> Result<Self, LendRefused> {
        let at = arena.lend_span(Some(bytes))?;
        Ok(Self { at, bytes, laid: 0 })
    }

    /// The next table's own span, of `rows` rows of `K`. Refused, carving nothing, past the span
    /// or past [`MAX_POOL_ROWS`].
    #[inline]
    pub fn carve<K: RowKind>(&mut self, rows: usize) -> Result<RowSpace<K>, LendRefused> {
        self.carve_raw(K::SHAPE, rows).map(RowSpace::of)
    }

    #[inline(never)]
    fn carve_raw(&mut self, shape: &RowShape, rows: usize) -> Result<RawSpace, LendRefused> {
        // What is laid is at most the span: `laid` only moves to an end checked against it.
        let left = self.bytes.saturating_sub(self.laid);
        match place(self.laid, shape, rows) {
            Some((start, end)) if end <= self.bytes => {
                self.laid = end;
                // SAFETY: `start` is at most `end`, at most the span's bytes, so the rows lie inside
                // the span the arena lent; `start` is aligned for them, the span's start on an
                // arena's alignment, at least theirs (`RowShape::of`).
                let at = unsafe { self.at.add(start) };
                Ok(RawSpace {
                    at,
                    form: DENSE | rows as u16,
                })
            }
            placed => Err(LendRefused::Exhausted {
                asked: placed.map(|(_, end)| end.saturating_sub(self.laid)),
                left,
            }),
        }
    }
}

/// A kind of row: the layout of its rows, which the core reaches as values ([`Self::SHAPE`]), and
/// how an item is written into a row, read out of it and lent from it, which the typed tables
/// reach through it.
///
/// # Safety
///
/// [`Self::SHAPE`] states the kind's rows as they are: a row of a table's own span is
/// `item_bytes` long and aligned to `item_align`; a pool's row is `slot_bytes` long, with its link
/// at `link_at`; a keyed kind's rows start with their id, a `u64`; and `drop` drops an item where
/// it lies. The item's fields lie at the same offsets in both layouts, below the link, and the
/// methods below touch those fields alone, so a pool may keep the link of a row whose item is not
/// there. A kind is made by this module alone: [`RowShape`] has no constructor outside it.
pub unsafe trait RowKind {
    /// What a table puts in and takes out.
    type Item;
    /// What reading a row hands out.
    type Ref<'a>
    where
        Self: 'a;
    /// What writing a row hands out.
    type Mut<'a>
    where
        Self: 'a;

    /// The kind's rows, as the core lays them out.
    const SHAPE: &'static RowShape;

    /// Write `item` into the row at `row`.
    ///
    /// # Safety
    /// `row` is a row of the kind, in either layout, that holds no item.
    unsafe fn put(row: NonNull<u8>, item: Self::Item);

    /// Read the item out of the row at `row`, which holds none after.
    ///
    /// # Safety
    /// `row` is a row of the kind that holds an item.
    unsafe fn take(row: NonNull<u8>) -> Self::Item;

    /// The item of the row at `row`, to read.
    ///
    /// # Safety
    /// `row` is a row of the kind that holds an item, which nothing writes for `'a`.
    unsafe fn get<'a>(row: NonNull<u8>) -> Self::Ref<'a>
    where
        Self: 'a;

    /// The item of the row at `row`, to write.
    ///
    /// # Safety
    /// `row` is a row of the kind that holds an item, which nothing else reaches for `'a`.
    unsafe fn get_mut<'a>(row: NonNull<u8>) -> Self::Mut<'a>
    where
        Self: 'a;
}

/// Drop the `T` at `row` in place.
///
/// # Safety
/// `row` points at a `T`, which nothing reaches after: it is dropped once, here.
unsafe fn drop_as<T>(row: NonNull<u8>) {
    // SAFETY: the caller's contract.
    unsafe { ptr::drop_in_place(row.cast::<T>().as_ptr()) }
}

/// The kind of row of a sequence of `T` (an interest, a repeat): the item is the value.
pub struct Seq<T> {
    _item: PhantomData<T>,
}

/// A row of a shared pool of [`Seq`]: the value, then its link.
#[repr(C)]
struct SeqSlot<T> {
    item: T,
    link: Link,
}

// SAFETY: a row is the value from its start in either layout (`SeqSlot` is `repr(C)` with the
// value first), the link past it; the methods reach the value alone.
unsafe impl<T> RowKind for Seq<T> {
    type Item = T;
    type Ref<'a>
        = &'a T
    where
        Self: 'a;
    type Mut<'a>
        = &'a mut T
    where
        Self: 'a;

    const SHAPE: &'static RowShape = &RowShape::of::<T, SeqSlot<T>>(
        offset_of!(SeqSlot<T>, link),
        false,
        if needs_drop::<T>() {
            Some(drop_as::<T> as unsafe fn(NonNull<u8>))
        } else {
            None
        },
        offset_of!(SeqSlot<T>, item) == 0,
    );

    #[inline]
    unsafe fn put(row: NonNull<u8>, item: T) {
        // SAFETY: the caller's contract: the row starts with room for a `T`, holding none.
        unsafe { row.cast::<T>().as_ptr().write(item) }
    }

    #[inline]
    unsafe fn take(row: NonNull<u8>) -> T {
        // SAFETY: the caller's contract: the row holds a `T`, read out once.
        unsafe { row.cast::<T>().as_ptr().read() }
    }

    #[inline]
    unsafe fn get<'a>(row: NonNull<u8>) -> &'a T
    where
        Self: 'a,
    {
        // SAFETY: the caller's contract: the value is there and not written for `'a`.
        unsafe { row.cast::<T>().as_ref() }
    }

    #[inline]
    unsafe fn get_mut<'a>(row: NonNull<u8>) -> &'a mut T
    where
        Self: 'a,
    {
        // SAFETY: the caller's contract: the value is there and reached by nothing else.
        unsafe { row.cast::<T>().as_mut() }
    }
}

/// The kind of row of a table keyed by a peer's ids: the item is `(id, value)`.
pub struct Keyed<V> {
    _value: PhantomData<V>,
}

/// A row of a table's own span of [`Keyed`], and the leading fields of a pool's row of it.
#[repr(C)]
struct KeyedRow<V> {
    id: u64,
    value: V,
}

/// A row of a shared pool of [`Keyed`]: [`KeyedRow`]'s fields, then the link, which takes the room
/// the id and the value leave where they leave any (a value of four-byte alignment after an
/// eight-byte id, on a 32-bit core).
#[repr(C)]
struct KeyedSlot<V> {
    id: u64,
    value: V,
    link: Link,
}

/// Drop the value of the keyed row at `row` in place.
///
/// # Safety
/// `row` is a keyed row that holds an item, whose value nothing reaches after.
unsafe fn drop_value<V>(row: NonNull<u8>) {
    // SAFETY: the caller's contract; the value lies where `KeyedRow` puts it in either layout.
    unsafe { ptr::drop_in_place(addr_of_mut!((*row.cast::<KeyedRow<V>>().as_ptr()).value)) }
}

// SAFETY: both layouts are `repr(C)` and start with the id and the value, so those lie at the same
// offsets in either, the id first; the link follows them in a pool's row. The methods reach the
// two fields alone, never a whole `KeyedRow`, whose padding a pool's link may lie in.
unsafe impl<V> RowKind for Keyed<V> {
    type Item = (u64, V);
    type Ref<'a>
        = (u64, &'a V)
    where
        Self: 'a;
    type Mut<'a>
        = (u64, &'a mut V)
    where
        Self: 'a;

    const SHAPE: &'static RowShape = &RowShape::of::<KeyedRow<V>, KeyedSlot<V>>(
        offset_of!(KeyedSlot<V>, link),
        true,
        if needs_drop::<V>() {
            Some(drop_value::<V> as unsafe fn(NonNull<u8>))
        } else {
            None
        },
        offset_of!(KeyedSlot<V>, id) == 0
            && offset_of!(KeyedRow<V>, id) == 0
            && offset_of!(KeyedSlot<V>, value) == offset_of!(KeyedRow<V>, value),
    );

    #[inline]
    unsafe fn put(row: NonNull<u8>, (id, value): (u64, V)) {
        let row = row.cast::<KeyedRow<V>>().as_ptr();
        // SAFETY: the caller's contract: the row holds no item; each field is written once.
        unsafe {
            addr_of_mut!((*row).id).write(id);
            addr_of_mut!((*row).value).write(value);
        }
    }

    #[inline]
    unsafe fn take(row: NonNull<u8>) -> (u64, V) {
        let row = row.cast::<KeyedRow<V>>().as_ptr();
        // SAFETY: the caller's contract: the row holds an item, read out once.
        unsafe { (addr_of!((*row).id).read(), addr_of!((*row).value).read()) }
    }

    #[inline]
    unsafe fn get<'a>(row: NonNull<u8>) -> (u64, &'a V)
    where
        Self: 'a,
    {
        let row = row.cast::<KeyedRow<V>>().as_ptr();
        // SAFETY: the caller's contract: the item is there and not written for `'a`.
        unsafe { (addr_of!((*row).id).read(), &*addr_of!((*row).value)) }
    }

    #[inline]
    unsafe fn get_mut<'a>(row: NonNull<u8>) -> (u64, &'a mut V)
    where
        Self: 'a,
    {
        let row = row.cast::<KeyedRow<V>>().as_ptr();
        // SAFETY: the caller's contract: the item is there and reached by nothing else.
        unsafe { (addr_of!((*row).id).read(), &mut *addr_of_mut!((*row).value)) }
    }
}

/// A row a shared pool handed out ([`RowPool::take`]): where it lies and the generation it was
/// taken at. Once the row is given back the handle names nothing, though another holder takes the
/// row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowHandle {
    at: u16,
    generation: u16,
}

/// What a shared pool holds, as [`RowPool::counts`] reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowCounts {
    /// The rows the pool was lent.
    pub rows: usize,
    /// The rows held now.
    pub used: usize,
    /// The most rows held at once.
    pub peak: usize,
    /// The rows no table has touched since the pool was lent.
    pub untouched: usize,
    /// The rows refused for want of one: the pool was full. Saturates at `u16::MAX`.
    pub refused: u32,
}

/// A pool of rows of one kind the tables of a session's faces share, lent from its arena
/// ([`Arena::lend_pool`]). A handle: copies name the same rows, and each table takes rows of it
/// through a space of its own ([`Self::space`]).
pub struct RowPool<K: RowKind> {
    pool: Pool,
    _kind: PhantomData<*const K>,
}

impl<K: RowKind> Clone for RowPool<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: RowKind> Copy for RowPool<K> {}

impl<K: RowKind> PartialEq for RowPool<K> {
    fn eq(&self, other: &Self) -> bool {
        self.pool == other.pool
    }
}

impl<K: RowKind> Eq for RowPool<K> {}

impl<K: RowKind> RowPool<K> {
    /// A pool of `rows` rows lent from `arena`. Refused, taking nothing, past what is left or past
    /// [`MAX_POOL_ROWS`].
    #[inline]
    pub(crate) fn lent(arena: &mut Arena, rows: usize) -> Result<Self, LendRefused> {
        let raw = RawSpace::lent_pool(arena, K::SHAPE, rows)?;
        Ok(Self {
            pool: Pool { base: raw.at },
            _kind: PhantomData,
        })
    }

    /// Where a table takes rows of this pool: any number of tables may.
    #[inline]
    pub fn space(&self) -> RowSpace<K> {
        RowSpace::of(RawSpace {
            at: self.pool.base,
            form: NIL,
        })
    }

    /// How many rows there are.
    pub fn rows(&self) -> usize {
        usize::from(self.pool.state().rows)
    }

    /// What the pool holds now.
    pub fn counts(&self) -> RowCounts {
        self.pool.counts()
    }

    /// A row holding `item`, or the item back when every row is held, which the pool counts.
    #[inline]
    pub fn take(&self, item: K::Item) -> Result<RowHandle, CapacityFull<K::Item>> {
        let Some((at, generation)) = self.pool.take(K::SHAPE, HANDED) else {
            return Err(CapacityFull(item));
        };
        // SAFETY: the row was just taken, so it is a row of the kind holding no item.
        unsafe { K::put(self.pool.slot(K::SHAPE, at), item) };
        Ok(RowHandle { at, generation })
    }

    /// The item of the row `handle` names, the row back on the free list; `None`, and nothing
    /// done, when the handle names no row held by handle since it was taken.
    #[inline]
    pub fn give_back(&self, handle: RowHandle) -> Option<K::Item> {
        if !self.holds(handle) {
            return None;
        }
        let row = self.pool.slot(K::SHAPE, handle.at);
        // SAFETY: the row is held at the handle's generation and marked as handed out, so it was
        // written an item by `take` and no table links to it; the item is read out once, then the
        // row, holding none, goes back.
        unsafe {
            let item = K::take(row);
            self.pool.release(K::SHAPE, handle.at);
            Some(item)
        }
    }

    /// Whether `handle` names a row held since it was taken.
    pub fn holds(&self, handle: RowHandle) -> bool {
        self.pool.holds(K::SHAPE, handle)
    }
}

impl<K: RowKind> fmt::Debug for RowPool<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RowPool")
            .field("counts", &self.counts())
            .finish()
    }
}

/// Where tables keep their rows, as their owner holds it and lends it to each operation on them
/// ([`PooledRows::lend`]): rows of a pool the tables of many faces share, or a span of one table's
/// own. Not copied: a span of one table's own is lent once ([`Arena::lend_own`]) and its owner
/// attaches one table to it ([`PooledRows::attach`]), so no other lays rows over them.
pub struct RowSpace<K: RowKind> {
    raw: RawSpace,
    _kind: PhantomData<*const K>,
}

impl<K: RowKind> RowSpace<K> {
    /// This space as one of kind `J`'s rows: the same rows where `J` lays its rows out as `K` does,
    /// and no space otherwise, so a space is never read as rows of a kind it was not lent for.
    /// Read by the peer tables' directory, the one place spaces are handed out by kind.
    #[cfg(feature = "peer-row-pools")]
    pub(crate) fn as_kind<J: RowKind>(&self) -> RowSpace<J> {
        let (a, b) = (K::SHAPE, J::SHAPE);
        let same = a.item_bytes == b.item_bytes
            && a.item_align == b.item_align
            && a.slot_bytes == b.slot_bytes
            && a.link_at == b.link_at
            && a.keyed == b.keyed
            && a.drop.is_some() == b.drop.is_some();
        if same {
            RowSpace::of(self.raw)
        } else {
            RowSpace::none()
        }
    }

    /// No space: a table lent it holds nothing and refuses every item, as one attached to none does.
    /// What an owner that was lent no rows of a kind lends its tables of that kind.
    pub const fn none() -> Self {
        Self {
            raw: RawSpace::NONE,
            _kind: PhantomData,
        }
    }

    /// The space at `raw`, made for `K`'s shape.
    fn of(raw: RawSpace) -> Self {
        Self {
            raw,
            _kind: PhantomData,
        }
    }

    /// A span of one table's own of `rows` rows, lent from `arena`. Refused, taking nothing, past
    /// what is left or past [`MAX_POOL_ROWS`].
    #[inline]
    pub(crate) fn lent_own(arena: &mut Arena, rows: usize) -> Result<Self, LendRefused> {
        RawSpace::lent_own(arena, K::SHAPE, rows).map(Self::of)
    }

    /// The bytes one row of a shared pool takes: its item's fields and its link.
    pub const fn slot_bytes() -> usize {
        K::SHAPE.slot_bytes
    }

    /// The bytes one row of a table's own span takes: its item alone.
    pub const fn item_bytes() -> usize {
        K::SHAPE.item_bytes
    }

    /// The alignment a table's own span starts on: its item's.
    pub const fn item_align() -> usize {
        K::SHAPE.item_align
    }

    /// The bytes a shared pool of `rows` rows takes in an [`Arena`]: its state and its rows.
    /// `None` past [`MAX_POOL_ROWS`] or the address space.
    pub const fn pool_bytes(rows: usize) -> Option<usize> {
        K::SHAPE.pool_bytes(rows)
    }

    /// The bytes a table's own span of `rows` rows takes, not rounded to an arena's spans. `None`
    /// past [`MAX_POOL_ROWS`] or the address space.
    pub const fn own_bytes(rows: usize) -> Option<usize> {
        K::SHAPE.own_bytes(rows)
    }

    /// Whether these are rows of a pool the faces share, and not a span of one table's own.
    pub fn is_shared(&self) -> bool {
        self.raw.form == NIL
    }

    /// How many rows there are: the pool's, or the span's.
    pub fn rows(&self) -> usize {
        self.raw.rows()
    }
}

impl<K: RowKind> fmt::Debug for RowSpace<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RowSpace")
            .field("shared", &self.is_shared())
            .field("rows", &self.rows())
            .finish()
    }
}

/// Where the tables of one kind take their rows, untyped ([`RowSource`]).
enum RawSource {
    /// A pool every table that asks takes rows of.
    Pool(Pool),
    /// A span of one table's own, until it is handed out.
    Own(Option<RawSpace>),
}

impl RawSource {
    /// A space for one more table: of the pool, as often as asked; the own span, once.
    #[inline(never)]
    fn hand_out(&mut self) -> Option<RawSpace> {
        match self {
            Self::Pool(pool) => Some(RawSpace {
                at: pool.base,
                form: NIL,
            }),
            Self::Own(own) => own.take(),
        }
    }

    fn counts(&self) -> Option<RowCounts> {
        match self {
            Self::Pool(pool) => Some(pool.counts()),
            Self::Own(_) => None,
        }
    }
}

/// Where the tables of one kind of row of a session take their rows: a pool every table that asks
/// takes rows of, or one table's own span, handed to the first table that asks and to no other.
/// Not copied, so an own span is handed out once.
pub struct RowSource<K: RowKind> {
    raw: RawSource,
    _kind: PhantomData<*const K>,
}

impl<K: RowKind> RowSource<K> {
    fn of(raw: RawSource) -> Self {
        Self {
            raw,
            _kind: PhantomData,
        }
    }

    /// Rows of `pool` for every table that asks.
    pub fn pool(pool: RowPool<K>) -> Self {
        Self::of(RawSource::Pool(pool.pool))
    }

    /// `space` for the first table that asks alone.
    pub fn own(space: RowSpace<K>) -> Self {
        Self::of(RawSource::Own(Some(space.raw)))
    }

    /// A space for one more table: of the pool, as often as asked; the own span, once.
    #[inline]
    pub fn hand_out(&mut self) -> Option<RowSpace<K>> {
        self.raw.hand_out().map(RowSpace::of)
    }

    /// Where the rows lie, whether or not an own span was handed out yet: what the owner that lends
    /// the tables their space for each operation keeps. No space once a kind was refused.
    pub fn space(&self) -> RowSpace<K> {
        match &self.raw {
            RawSource::Pool(pool) => RowSpace::of(RawSpace {
                at: pool.base,
                form: NIL,
            }),
            RawSource::Own(Some(raw)) => RowSpace::of(*raw),
            RawSource::Own(None) => RowSpace::none(),
        }
    }

    /// Whether the tables share these rows.
    pub fn is_shared(&self) -> bool {
        matches!(self.raw, RawSource::Pool(_))
    }

    /// What a shared pool holds now; `None` for a span of one table's own, whose table says what it
    /// holds.
    pub fn counts(&self) -> Option<RowCounts> {
        self.raw.counts()
    }
}

impl<K: RowKind> fmt::Debug for RowSource<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RowSource")
            .field("shared", &self.is_shared())
            .field("counts", &self.counts())
            .finish()
    }
}

/// Lends the rows of a session's kinds from its arena in the order they are asked: for a session of
/// many faces a pool of each kind, for a session of one face each group of kinds one span, the
/// kinds of the group carved from it in order ([`OwnSpans`]). The first refusal is kept and every
/// kind asked after it gets nothing; [`Self::finish`] hands it back. Untyped but for the kind each
/// call names, so the kinds of a set are lent by one body of code.
pub struct RowLender<'a> {
    arena: &'a mut Arena,
    shared: bool,
    span: Option<OwnSpans>,
    refused: Option<LendRefused>,
}

impl<'a> RowLender<'a> {
    /// A lender of shared pools, or with `shared` false of own spans, from `arena`.
    pub fn new(arena: &'a mut Arena, shared: bool) -> Self {
        Self {
            arena,
            shared,
            span: None,
            refused: None,
        }
    }

    /// Start a group of kinds whose own spans lie in one span of `bytes` bytes, as their plan adds
    /// them up ([`OwnSpans::after`]; `None` past the address space, which refuses). Nothing for a
    /// lender of shared pools.
    #[inline(never)]
    pub fn group(&mut self, bytes: Option<usize>) {
        if self.shared || self.refused.is_some() {
            return;
        }
        self.span = None;
        let left = self.arena.bytes().saturating_sub(self.arena.high_water());
        match bytes.map(|bytes| OwnSpans::lent(&mut *self.arena, bytes)) {
            Some(Ok(span)) => self.span = Some(span),
            Some(Err(why)) => self.refused = Some(why),
            None => self.refused = Some(LendRefused::Exhausted { asked: None, left }),
        }
    }

    /// The rows of one more kind `K`, `rows` of them: a pool, or the next own span of the group.
    /// Nothing once a kind was refused.
    #[inline]
    pub fn next<K: RowKind>(&mut self, rows: usize) -> RowSource<K> {
        RowSource::of(self.next_raw(K::SHAPE, rows))
    }

    #[inline(never)]
    fn next_raw(&mut self, shape: &RowShape, rows: usize) -> RawSource {
        if self.refused.is_none() {
            let lent = if self.shared {
                RawSpace::lent_pool(&mut *self.arena, shape, rows)
                    .map(|raw| RawSource::Pool(Pool { base: raw.at }))
            } else {
                match self.span.as_mut() {
                    Some(span) => span
                        .carve_raw(shape, rows)
                        .map(|raw| RawSource::Own(Some(raw))),
                    None => Err(LendRefused::Exhausted {
                        asked: None,
                        left: 0,
                    }),
                }
            };
            match lent {
                Ok(source) => return source,
                Err(why) => self.refused = Some(why),
            }
        }
        RawSource::Own(None)
    }

    /// The first refusal, if any kind was refused.
    pub fn finish(self) -> Result<(), LendRefused> {
        match self.refused {
            Some(why) => Err(why),
            None => Ok(()),
        }
    }
}

/// One table of a kind of row: at most `N` rows, in the order they were pushed, in a pool the
/// session's faces share or in a span of its own. The table is a head, two counters and no
/// pointer: its owner holds the space its rows lie in once ([`RowSpace`]) and lends the table that
/// space for each operation ([`Self::lend`]), so the table cannot reach its rows without it. Made
/// with no space ([`Self::new`], `Default`), it refuses every item as a full table does until it is
/// attached to one ([`Self::attach`]).
///
/// It counts nothing it refused: its inline twin, a [`BoundedVec`] of the static policy, counts
/// nothing either. A table that counts its refusals as its inline twin does
/// ([`crate::id_map::PooledIdMap`]) holds the count beside it. Dropped, it gives nothing back, as
/// it cannot reach its rows: its owner gives them back first ([`LentRows::clear`]), as the owner of
/// an index into an arena does; a table dropped holding rows leaves them held, never reached.
pub struct PooledRows<K: RowKind, const N: usize> {
    raw: RawRows,
    _items: PhantomData<(K, K::Item)>,
}

impl<K: RowKind, const N: usize> PooledRows<K, N> {
    /// A table of no rows and no space. `const`, as an inline table's constructor is.
    pub const fn new() -> Self {
        Self {
            raw: RawRows::new(),
            _items: PhantomData,
        }
    }

    /// Take the rows pushed from here on from `space`, its owner's. A table already taking rows of
    /// a space of the same form keeps them; one that holds rows of a space of another form is
    /// emptied by its owner first ([`LentRows::clear`] with that space).
    #[inline]
    pub fn attach(&mut self, space: &RowSpace<K>) {
        self.raw.attach(space.raw);
    }

    /// The most rows the table holds: the bound of one table, whatever its space has left.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// How many rows the table holds.
    pub fn len(&self) -> usize {
        self.raw.len()
    }

    /// Whether the table holds no row.
    pub fn is_empty(&self) -> bool {
        self.raw.len == 0
    }

    /// The rows the table holds, in their order, as a table of their own that keeps them where
    /// they lie in the pool, and this one left holding none and taking rows of the same pool.
    /// `None`, taking nothing, for a table whose rows lie in a span of its own, which no second
    /// table may hold rows of. The table split off is lent the same space as this one.
    pub fn split_off(&mut self) -> Option<Self> {
        self.raw.split_off().map(|raw| Self {
            raw,
            _items: PhantomData,
        })
    }

    /// The table with its rows, to write: `space` lent to it for as long as the borrow.
    ///
    /// # Safety
    /// `space` is the space this table was attached to ([`Self::attach`]), or one of the same form
    /// whose rows this table holds: its owner's, as the owner keeps each of its tables to one.
    #[inline]
    pub unsafe fn lend<'a>(&'a mut self, space: &RowSpace<K>) -> LentRows<'a, K, N> {
        LentRows {
            raw: &mut self.raw,
            space: space.raw,
            _kind: PhantomData,
        }
    }

    /// The table with its rows, to read: `space` lent to it for as long as the borrow.
    ///
    /// # Safety
    /// As [`Self::lend`]'s.
    #[inline]
    pub unsafe fn lend_ref<'a>(&'a self, space: &RowSpace<K>) -> LentRowsRef<'a, K, N> {
        LentRowsRef {
            raw: &self.raw,
            space: space.raw,
            _kind: PhantomData,
        }
    }
}

impl<K: RowKind, const N: usize> Default for PooledRows<K, N> {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: two `u16`s and a marker: at all zero bytes the head is `NO_ROW` and a count of none, a
// table of a shared pool holding no row, which `Self::attach` keeps for a pool and moves to an own
// span, and which reads a space of another form as none. It holds nothing to drop.
unsafe impl<K: RowKind, const N: usize> crate::bounded::ZeroEmpty for PooledRows<K, N> {}

impl<K: RowKind, const N: usize> fmt::Debug for PooledRows<K, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PooledRows")
            .field("len", &self.raw.len)
            .field("own", &(self.raw.first == DENSE))
            .field("bare", &(self.raw.first == BARE))
            .finish()
    }
}

/// A [`PooledRows`] lent the space its rows lie in, to write ([`PooledRows::lend`]): what every
/// operation on a table's rows is made on.
pub struct LentRows<'a, K: RowKind, const N: usize> {
    raw: &'a mut RawRows,
    space: RawSpace,
    _kind: PhantomData<&'a mut K>,
}

impl<K: RowKind, const N: usize> LentRows<'_, K, N> {
    /// The most rows the table holds.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// How many rows the table holds.
    pub fn len(&self) -> usize {
        self.raw.len()
    }

    /// Whether the table holds no row.
    pub fn is_empty(&self) -> bool {
        self.raw.len == 0
    }

    /// Append `item`, or hand it back: the table holds `N` rows, its span has no row left, it was
    /// handed no space, or its pool has no row left, which the pool counts.
    #[inline]
    pub fn push(&mut self, item: K::Item) -> Result<(), CapacityFull<K::Item>> {
        // SAFETY: the space is the table's (`PooledRows::lend`'s contract), and the row handed back
        // is written at once, before anything else reaches the table.
        match unsafe { self.raw.reserve(self.space, K::SHAPE, N) } {
            Some(row) => {
                // SAFETY: a reserved row is a row of the kind holding no item.
                unsafe { K::put(row, item) };
                Ok(())
            }
            None => Err(CapacityFull(item)),
        }
    }

    /// The rows, in the order they were pushed.
    #[inline]
    pub fn iter(&self) -> Rows<'_, K> {
        Rows {
            raw: &*self.raw,
            space: self.space,
            at: self.raw.start(self.space),
            left: self.raw.len,
            _kind: PhantomData,
        }
    }

    /// The rows, to write, in the order they were pushed.
    #[inline]
    pub fn iter_mut(&mut self) -> RowsMut<'_, K> {
        let raw = &*self.raw;
        RowsMut {
            at: raw.start(self.space),
            left: raw.len,
            raw,
            space: self.space,
            _kind: PhantomData,
        }
    }

    /// Give every row back, each item dropped: one step for each row the table holds.
    #[inline]
    pub fn clear(&mut self) {
        // SAFETY: the space is the table's (`PooledRows::lend`'s contract).
        unsafe { self.raw.clear(self.space, K::SHAPE) };
    }

    /// Take the item of the row at `place` out of the table, the row given back.
    ///
    /// # Safety
    /// `place` is a place of a walk over this table and `row` its row, holding an item.
    #[inline]
    unsafe fn take_at(&mut self, place: Place, row: NonNull<u8>) -> K::Item {
        // SAFETY: the caller's contract: the row holds an item, read out once; the row, holding
        // none, then leaves the table.
        unsafe {
            let item = K::take(row);
            self.raw.detach(self.space, K::SHAPE, place, false);
            item
        }
    }
}

impl<T, const N: usize> LentRows<'_, Seq<T>, N> {
    /// Keep only the values `keep` accepts, in order; each other row is given back.
    #[inline]
    pub fn retain<F: FnMut(&T) -> bool>(&mut self, mut keep: F) {
        // Made outside the block below, whose unsafe context a closure would inherit: the read of
        // a row states its own contract.
        let mut keep_row = |row: NonNull<u8>| {
            // SAFETY: the core hands each row the table holds once, holding its value, which
            // nothing else reaches during the call.
            keep(unsafe { <Seq<T> as RowKind>::get(row) })
        };
        // SAFETY: the space is the table's (`PooledRows::lend`'s contract).
        unsafe {
            self.raw
                .retain(self.space, <Seq<T> as RowKind>::SHAPE, &mut keep_row);
        }
    }

    /// Take the first value `which` accepts out of the table, its row given back.
    #[inline]
    pub fn remove_first<F: FnMut(&T) -> bool>(&mut self, mut which: F) -> Option<T> {
        let (place, row) = self.raw.find(
            self.space,
            <Seq<T> as RowKind>::SHAPE,
            &mut |row: NonNull<u8>| {
                // SAFETY: as `retain`'s.
                which(unsafe { <Seq<T> as RowKind>::get(row) })
            },
        )?;
        // SAFETY: the place and its row were found by a walk over this table.
        Some(unsafe { self.take_at(place, row) })
    }
}

impl<V, const N: usize> LentRows<'_, Keyed<V>, N> {
    /// The value of `id`.
    #[inline]
    pub fn get_id(&self, id: u64) -> Option<&V> {
        // SAFETY: the shape is a keyed kind's.
        let (_, row) = unsafe {
            self.raw
                .find_id(self.space, <Keyed<V> as RowKind>::SHAPE, id)
        }?;
        // SAFETY: the row is one the table holds, holding an item, and the table is borrowed for as
        // long as the reference lives.
        Some(unsafe { <Keyed<V> as RowKind>::get(row) }.1)
    }

    /// The value of `id`, to write.
    #[inline]
    pub fn get_id_mut(&mut self, id: u64) -> Option<&mut V> {
        // SAFETY: the shape is a keyed kind's.
        let (_, row) = unsafe {
            self.raw
                .find_id(self.space, <Keyed<V> as RowKind>::SHAPE, id)
        }?;
        // SAFETY: as `get_id`'s, the table borrowed mutably for as long.
        Some(unsafe { <Keyed<V> as RowKind>::get_mut(row) }.1)
    }

    /// Take the row of `id` out of the table, its row given back, and hand back its value.
    #[inline]
    pub fn remove_id(&mut self, id: u64) -> Option<V> {
        // SAFETY: the shape is a keyed kind's.
        let (place, row) = unsafe {
            self.raw
                .find_id(self.space, <Keyed<V> as RowKind>::SHAPE, id)
        }?;
        // SAFETY: the place and its row were found by a walk over this table.
        Some(unsafe { self.take_at(place, row) }.1)
    }
}

/// A [`PooledRows`] lent the space its rows lie in, to read ([`PooledRows::lend_ref`]).
pub struct LentRowsRef<'a, K: RowKind, const N: usize> {
    raw: &'a RawRows,
    space: RawSpace,
    _kind: PhantomData<&'a K>,
}

impl<K: RowKind, const N: usize> Clone for LentRowsRef<'_, K, N> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: RowKind, const N: usize> Copy for LentRowsRef<'_, K, N> {}

impl<'a, K: RowKind, const N: usize> LentRowsRef<'a, K, N> {
    /// The most rows the table holds.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// How many rows the table holds.
    pub fn len(&self) -> usize {
        self.raw.len()
    }

    /// Whether the table holds no row.
    pub fn is_empty(&self) -> bool {
        self.raw.len == 0
    }

    /// The rows, in the order they were pushed, for as long as the table is lent.
    #[inline]
    pub fn iter(&self) -> Rows<'a, K> {
        Rows {
            raw: self.raw,
            space: self.space,
            at: self.raw.start(self.space),
            left: self.raw.len,
            _kind: PhantomData,
        }
    }
}

impl<'a, V, const N: usize> LentRowsRef<'a, Keyed<V>, N> {
    /// The value of `id`, for as long as the table is lent.
    #[inline]
    pub fn get_id(&self, id: u64) -> Option<&'a V> {
        // SAFETY: the shape is a keyed kind's.
        let (_, row) = unsafe {
            self.raw
                .find_id(self.space, <Keyed<V> as RowKind>::SHAPE, id)
        }?;
        // SAFETY: the row is one the table holds, holding an item, and the table is borrowed for
        // `'a`, so the row is not written or given back meanwhile.
        Some(unsafe { <Keyed<V> as RowKind>::get(row) }.1)
    }
}

/// The rows of a lent table, in the order they were pushed.
pub struct Rows<'a, K: RowKind> {
    raw: &'a RawRows,
    space: RawSpace,
    at: Option<Place>,
    left: u16,
    _kind: PhantomData<&'a K>,
}

impl<'a, K: RowKind> Iterator for Rows<'a, K> {
    type Item = K::Ref<'a>;

    #[inline]
    fn next(&mut self) -> Option<K::Ref<'a>> {
        let (_, row) = self.raw.step(self.space, K::SHAPE, &mut self.at)?;
        self.left = self.left.saturating_sub(1);
        // SAFETY: the row is one the table holds, holding an item, and the table is borrowed for
        // `'a`, so the row is not written or given back meanwhile.
        Some(unsafe { K::get(row) })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (usize::from(self.left), Some(usize::from(self.left)))
    }
}

impl<K: RowKind> ExactSizeIterator for Rows<'_, K> {}

/// The rows of a lent table, to write, in the order they were pushed.
pub struct RowsMut<'a, K: RowKind> {
    /// The table's head, read only: the walk holds the table's mutable borrow for `'a`, and the rows
    /// it hands out lie in the space, not in the head.
    raw: &'a RawRows,
    space: RawSpace,
    at: Option<Place>,
    left: u16,
    _kind: PhantomData<&'a mut K>,
}

impl<'a, K: RowKind> Iterator for RowsMut<'a, K> {
    type Item = K::Mut<'a>;

    #[inline]
    fn next(&mut self) -> Option<K::Mut<'a>> {
        let (_, row) = self.raw.step(self.space, K::SHAPE, &mut self.at)?;
        self.left = self.left.saturating_sub(1);
        // SAFETY: the table is borrowed mutably for `'a` by this walk alone, which visits each row
        // once, so no other reference to the row is handed out meanwhile.
        Some(unsafe { K::get_mut(row) })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (usize::from(self.left), Some(usize::from(self.left)))
    }
}

impl<K: RowKind> ExactSizeIterator for RowsMut<'_, K> {}

/// A table of rows a peer writes, as a storage policy keeps it and lends it ([`Storage::Pooled`]):
/// an inline or growable sequence on the policies that keep their own rows, and on the lent one a
/// [`PooledRows`] of [`Seq`] lent its owner's space ([`LentRows`]). The operations the tables
/// above it need, written once for every policy.
///
/// [`Storage::Pooled`]: crate::bounded::Storage::Pooled
pub trait RowList<T> {
    /// How many values the table holds.
    fn len(&self) -> usize;

    /// Whether the table holds no value.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Append `value`, or hand it back when the table or its space has no room.
    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>>;

    /// The values, in order.
    fn iter<'a>(&'a self) -> impl Iterator<Item = &'a T>
    where
        T: 'a;

    /// The values, mutably, in order.
    fn iter_mut<'a>(&'a mut self) -> impl Iterator<Item = &'a mut T>
    where
        T: 'a;

    /// Keep only the values `keep` accepts, in order.
    fn retain<F: FnMut(&T) -> bool>(&mut self, keep: F);

    /// Take the first value `which` accepts out of the table.
    fn remove_first<F: FnMut(&T) -> bool>(&mut self, which: F) -> Option<T>;

    /// Drop every value.
    fn clear(&mut self);

    /// Take the memory of the table's rows now, where the table takes it at its first value:
    /// `false` where the allocator refuses it. What lets a caller learn that a value would find no
    /// memory before it changes anything else for that value. A table whose rows were laid out when
    /// it was made has its memory: `true`, whether or not a row is free.
    fn take_rows(&mut self) -> bool {
        true
    }
}

impl<T, const N: usize, P: Storage> RowList<T> for BoundedVec<T, N, P> {
    fn len(&self) -> usize {
        <[T]>::len(self)
    }

    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        BoundedVec::push(self, value)
    }

    fn iter<'a>(&'a self) -> impl Iterator<Item = &'a T>
    where
        T: 'a,
    {
        <[T]>::iter(self)
    }

    fn iter_mut<'a>(&'a mut self) -> impl Iterator<Item = &'a mut T>
    where
        T: 'a,
    {
        <[T]>::iter_mut(self)
    }

    fn retain<F: FnMut(&T) -> bool>(&mut self, keep: F) {
        BoundedVec::retain(self, keep);
    }

    fn remove_first<F: FnMut(&T) -> bool>(&mut self, which: F) -> Option<T> {
        let at = <[T]>::iter(self).position(which)?;
        Some(BoundedVec::remove(self, at))
    }

    fn clear(&mut self) {
        BoundedVec::clear(self);
    }
}

impl<T, L: RowList<T> + ?Sized> RowList<T> for &mut L {
    fn len(&self) -> usize {
        L::len(self)
    }

    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        L::push(self, value)
    }

    fn iter<'a>(&'a self) -> impl Iterator<Item = &'a T>
    where
        T: 'a,
    {
        L::iter(self)
    }

    fn iter_mut<'a>(&'a mut self) -> impl Iterator<Item = &'a mut T>
    where
        T: 'a,
    {
        L::iter_mut(self)
    }

    fn retain<F: FnMut(&T) -> bool>(&mut self, keep: F) {
        L::retain(self, keep);
    }

    fn remove_first<F: FnMut(&T) -> bool>(&mut self, which: F) -> Option<T> {
        L::remove_first(self, which)
    }

    fn clear(&mut self) {
        L::clear(self);
    }

    fn take_rows(&mut self) -> bool {
        L::take_rows(self)
    }
}

/// What a table of rows a peer writes answers to a reader for as long as `'a`, the borrow it was
/// lent for: the part of [`RowList`] that writes nothing, which a table lent its owner's space only
/// to read answers too ([`LentRowsRef`]). What it hands out lives for `'a`, not for the reader
/// value.
///
/// A reader is a copy of a shared borrow (`Copy`), so [`Self::into_rows`] takes it by value, as
/// [`crate::id_map::IdRead::into_entries`] does and for its reasons: an iterator taken from `&self`
/// would be tied to the reader value, and a shared reference to a table answers [`RowList::iter`]
/// too.
pub trait RowRead<'a, T: 'a>: Copy {
    /// How many values the table holds.
    fn len(&self) -> usize;

    /// Whether the table holds no value.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The values, in order, for as long as `'a`.
    fn into_rows(self) -> impl Iterator<Item = &'a T> + 'a;
}

impl<'a, T: 'a, L: RowList<T> + ?Sized> RowRead<'a, T> for &'a L {
    fn len(&self) -> usize {
        L::len(*self)
    }

    fn into_rows(self) -> impl Iterator<Item = &'a T> + 'a {
        L::iter(self)
    }
}

impl<'a, T: 'a, const N: usize> RowRead<'a, T> for LentRowsRef<'a, Seq<T>, N> {
    fn len(&self) -> usize {
        LentRowsRef::len(self)
    }

    fn into_rows(self) -> impl Iterator<Item = &'a T> + 'a {
        LentRowsRef::iter(&self)
    }
}

/// A sequence of rows a peer writes as its owner holds it ([`crate::bounded::Storage::Pooled`]),
/// lent the owner's handle `H` (the policy's [`crate::bounded::Storage::Keys`]) for each
/// operation: the sequence itself on the policies that keep their own rows, which need no handle,
/// and on the lent one a [`PooledRows`] lent the space the handle names for its slot.
pub trait PeerSeq<T, H>: Default {
    /// The sequence lent the handle, to write.
    type Mut<'a>: RowList<T>
    where
        Self: 'a,
        H: 'a,
        T: 'a;
    /// The sequence lent the handle, to read: what it hands out lives for the lend.
    type Ref<'a>: RowRead<'a, T>
    where
        Self: 'a,
        H: 'a,
        T: 'a;

    /// The sequence lent `keys` for its slot `slot`, to write.
    ///
    /// # Safety
    /// `keys` is the handle of the owner that holds this sequence, and `slot` the one it attached
    /// the sequence's rows to: the owner lends each of its tables the one space it attached it to.
    unsafe fn lend<'a>(&'a mut self, keys: &'a H, slot: crate::row_pool::PeerSlot)
        -> Self::Mut<'a>;

    /// The sequence lent `keys` for its slot `slot`, to read.
    ///
    /// # Safety
    /// As [`Self::lend`]'s.
    unsafe fn lend_ref<'a>(&'a self, keys: &'a H, slot: crate::row_pool::PeerSlot)
        -> Self::Ref<'a>;

    /// Give back the rows the sequence holds where they lie apart from it, through `keys`: what its
    /// owner does before it drops the sequence or changes its handle. Nothing for a sequence that keeps
    /// its own rows, which its own drop gives back.
    ///
    /// # Safety
    /// As [`Self::lend`]'s.
    unsafe fn release(&mut self, keys: &H, slot: crate::row_pool::PeerSlot) {
        let _ = (keys, slot);
    }
}

impl<T, const N: usize, P: Storage, H> PeerSeq<T, H> for BoundedVec<T, N, P> {
    type Mut<'a>
        = &'a mut Self
    where
        Self: 'a,
        H: 'a,
        T: 'a;
    type Ref<'a>
        = &'a Self
    where
        Self: 'a,
        H: 'a,
        T: 'a;

    unsafe fn lend<'a>(&'a mut self, _: &'a H, _: crate::row_pool::PeerSlot) -> &'a mut Self {
        self
    }

    unsafe fn lend_ref<'a>(&'a self, _: &'a H, _: crate::row_pool::PeerSlot) -> &'a Self {
        self
    }
}

impl<T, const N: usize> PeerSeq<T, crate::key_arena::LentKeys> for PooledRows<Seq<T>, N> {
    type Mut<'a>
        = LentRows<'a, Seq<T>, N>
    where
        Self: 'a,
        T: 'a;
    type Ref<'a>
        = LentRowsRef<'a, Seq<T>, N>
    where
        Self: 'a,
        T: 'a;

    unsafe fn lend<'a>(
        &'a mut self,
        keys: &'a crate::key_arena::LentKeys,
        slot: crate::row_pool::PeerSlot,
    ) -> LentRows<'a, Seq<T>, N> {
        let space = crate::row_pool::lent_space::<Seq<T>>(keys, slot);
        // SAFETY: the caller's contract: the space the owner's handle names for the slot is the one
        // this table was attached to.
        unsafe { PooledRows::lend(self, &space) }
    }

    unsafe fn lend_ref<'a>(
        &'a self,
        keys: &'a crate::key_arena::LentKeys,
        slot: crate::row_pool::PeerSlot,
    ) -> LentRowsRef<'a, Seq<T>, N> {
        let space = crate::row_pool::lent_space::<Seq<T>>(keys, slot);
        // SAFETY: as `lend`'s.
        unsafe { PooledRows::lend_ref(self, &space) }
    }

    unsafe fn release(
        &mut self,
        keys: &crate::key_arena::LentKeys,
        slot: crate::row_pool::PeerSlot,
    ) {
        let space = crate::row_pool::lent_space::<Seq<T>>(keys, slot);
        // SAFETY: as `lend`'s.
        unsafe { PooledRows::lend(self, &space) }.clear();
    }
}

impl<T, const N: usize> RowList<T> for LentRows<'_, Seq<T>, N> {
    fn len(&self) -> usize {
        LentRows::len(self)
    }

    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        LentRows::push(self, value)
    }

    fn iter<'b>(&'b self) -> impl Iterator<Item = &'b T>
    where
        T: 'b,
    {
        LentRows::iter(self)
    }

    fn iter_mut<'b>(&'b mut self) -> impl Iterator<Item = &'b mut T>
    where
        T: 'b,
    {
        LentRows::iter_mut(self)
    }

    fn retain<F: FnMut(&T) -> bool>(&mut self, keep: F) {
        LentRows::retain(self, keep);
    }

    fn remove_first<F: FnMut(&T) -> bool>(&mut self, which: F) -> Option<T> {
        LentRows::remove_first(self, which)
    }

    fn clear(&mut self) {
        LentRows::clear(self);
    }
}

/// The on-use sequence of a peer's rows (the `Pooled` of [`OnUse`](crate::bounded::OnUse)): at
/// most `N` values, in rows all taken from the allocator at its first value
/// ([`FirstUse`](crate::on_use::FirstUse)), so a face whose peer never writes the kind takes
/// nothing for it.
///
/// It answers [`RowList`] only lent its owner's handle ([`PeerSeq::lend`], [`CountedSeqMut`]):
/// a value then takes a row of its slot's kind from the session's
/// [`KeyBudget`](crate::on_use::KeyBudget) as well, so the peers of every face hold their rows of
/// each kind to the session's bound together, as a lent session's pool holds them; each value taken
/// out gives its row back. Its owner gives every row back through the handle before it drops the
/// sequence or changes the handle ([`PeerSeq::release`]), as a pooled sequence's owner does.
#[cfg(feature = "alloc")]
pub struct CountedSeq<T, const N: usize> {
    rows: crate::on_use::FirstUse<T, N>,
}

#[cfg(feature = "alloc")]
impl<T, const N: usize> CountedSeq<T, N> {
    /// An empty sequence of `N` rows that has taken no memory.
    pub const fn new() -> Self {
        Self {
            rows: crate::on_use::FirstUse::counted(N),
        }
    }

    /// Whether the sequence took its rows.
    pub fn holds_rows(&self) -> bool {
        self.rows.holds_rows()
    }
}

#[cfg(feature = "alloc")]
impl<T, const N: usize> Default for CountedSeq<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

/// A [`CountedSeq`] lent its owner's handle, to write: a value takes a row of the slot's kind
/// from the session's budget the handle names, and each value taken out gives one back. A handle
/// of no budget holds the sequence to its own count alone.
#[cfg(feature = "alloc")]
pub struct CountedSeqMut<'a, T, const N: usize> {
    seq: &'a mut CountedSeq<T, N>,
    budget: Option<&'a crate::on_use::KeyBudget>,
    slot: PeerSlot,
}

#[cfg(feature = "alloc")]
impl<T, const N: usize> CountedSeqMut<'_, T, N> {
    /// How many values the sequence holds.
    fn held(&self) -> usize {
        self.seq.rows.as_slice().len()
    }

    /// Give `count` rows of the slot's kind back to the session's budget.
    fn give_back(&self, count: usize) {
        if let Some(budget) = self.budget {
            budget.give_peer_rows(self.slot, count);
        }
    }
}

#[cfg(feature = "alloc")]
impl<T, const N: usize> RowList<T> for CountedSeqMut<'_, T, N> {
    fn len(&self) -> usize {
        self.held()
    }

    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        if self.seq.rows.free_slots() == 0 {
            return Err(CapacityFull(value));
        }
        if let Some(budget) = self.budget {
            if !budget.take_peer_row(self.slot) {
                return Err(CapacityFull(value));
            }
        }
        let kept = self.seq.rows.push(value);
        // The allocator has no room for the sequence's rows: the session's row goes back.
        if kept.is_err() {
            self.give_back(1);
        }
        kept
    }

    fn iter<'b>(&'b self) -> impl Iterator<Item = &'b T>
    where
        T: 'b,
    {
        self.seq.rows.as_slice().iter()
    }

    fn iter_mut<'b>(&'b mut self) -> impl Iterator<Item = &'b mut T>
    where
        T: 'b,
    {
        self.seq.rows.as_mut_slice().iter_mut()
    }

    fn retain<F: FnMut(&T) -> bool>(&mut self, keep: F) {
        let held = self.held();
        self.seq.rows.retain(keep);
        self.give_back(held.saturating_sub(self.held()));
    }

    fn remove_first<F: FnMut(&T) -> bool>(&mut self, which: F) -> Option<T> {
        let at = self.seq.rows.as_slice().iter().position(which)?;
        let value = self.seq.rows.remove(at);
        self.give_back(1);
        Some(value)
    }

    fn clear(&mut self) {
        let held = self.held();
        self.seq.rows.clear();
        self.give_back(held);
    }

    fn take_rows(&mut self) -> bool {
        self.seq.rows.holds_rows() || self.seq.rows.make_room()
    }
}

/// A [`CountedSeq`] lent its owner's handle, to read: a read takes nothing of the budget.
#[cfg(feature = "alloc")]
pub struct CountedSeqRef<'a, T, const N: usize>(&'a CountedSeq<T, N>);

#[cfg(feature = "alloc")]
impl<T, const N: usize> Clone for CountedSeqRef<'_, T, N> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(feature = "alloc")]
impl<T, const N: usize> Copy for CountedSeqRef<'_, T, N> {}

#[cfg(feature = "alloc")]
impl<'a, T: 'a, const N: usize> RowRead<'a, T> for CountedSeqRef<'a, T, N> {
    fn len(&self) -> usize {
        self.0.rows.as_slice().len()
    }

    fn into_rows(self) -> impl Iterator<Item = &'a T> + 'a {
        let seq = self.0;
        seq.rows.as_slice().iter()
    }
}

#[cfg(feature = "alloc")]
impl<T, const N: usize> PeerSeq<T, crate::on_use::BudgetKeys> for CountedSeq<T, N> {
    type Mut<'a>
        = CountedSeqMut<'a, T, N>
    where
        Self: 'a,
        T: 'a;
    type Ref<'a>
        = CountedSeqRef<'a, T, N>
    where
        Self: 'a,
        T: 'a;

    unsafe fn lend<'a>(
        &'a mut self,
        keys: &'a crate::on_use::BudgetKeys,
        slot: PeerSlot,
    ) -> CountedSeqMut<'a, T, N> {
        CountedSeqMut {
            seq: self,
            budget: keys.budget(),
            slot,
        }
    }

    unsafe fn lend_ref<'a>(
        &'a self,
        _: &'a crate::on_use::BudgetKeys,
        _: PeerSlot,
    ) -> CountedSeqRef<'a, T, N> {
        CountedSeqRef(self)
    }

    unsafe fn release(&mut self, keys: &crate::on_use::BudgetKeys, slot: PeerSlot) {
        // SAFETY: as `lend`'s: the owner's handle, for the slot the sequence's rows are counted in.
        unsafe { <Self as PeerSeq<T, crate::on_use::BudgetKeys>>::lend(self, keys, slot) }.clear();
    }
}

/// Which of a face's tables a peer writes a table is: what names the space its owner lends it for
/// each operation ([`crate::id_map::PeerIds::lend`], [`crate::row_pool::PeerSeq::lend`]). Each
/// owner passes the slot of each of its tables, the one it attached that table's rows to. It is the
/// row layer's vocabulary, so it lives here, compiled wherever a table can be lent a space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerSlot {
    /// The peer's keyexpr aliases.
    Aliases,
    /// The subscribers the peer declared.
    Subscribers,
    /// The queryables the peer declared.
    Queryables,
    /// The tokens the peer declared.
    Tokens,
    /// The repeats of the peer's subscribers.
    SubRepeats,
    /// The repeats of the peer's queryables.
    QueryableRepeats,
    /// The peer's subscriber interests.
    Interests,
}

/// The space the session's directory names for `slot`, as rows of `K`, reached through `keys`, the
/// handle of the table's owner: none where the owner was handed no key arena, the session lent no
/// rows of the peers, or the build keeps them inline.
pub(crate) fn lent_space<K: RowKind>(
    keys: &crate::key_arena::LentKeys,
    slot: PeerSlot,
) -> RowSpace<K> {
    #[cfg(feature = "peer-row-pools")]
    if let Some(space) = keys
        .space()
        .and_then(|keys| keys.peer_rows(|spaces| spaces.space::<K>(slot)))
    {
        return space;
    }
    let _ = (keys, slot);
    RowSpace::none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded::Static;
    use std::rc::Rc;
    use std::vec::Vec;

    /// One block of an arena's memory in a test, aligned as an arena's spans start.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block {
        _bytes: [u8; ARENA_ALIGN],
    }

    /// An arena over `bytes` bytes of memory the test process leaks, so it outlives every row.
    fn arena_of(bytes: usize) -> Arena {
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] =
            std::vec![Block { _bytes: [0; ARENA_ALIGN] }; blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every row.
        unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) }
    }

    /// A shared pool of `rows` rows, lent from an arena of exactly its span.
    fn pool_of<K: RowKind>(rows: usize) -> RowPool<K> {
        let span = RowSpace::<K>::pool_bytes(rows).expect("a test pool fits");
        let mut arena = arena_of(span);
        let pool = arena.lend_pool(rows).expect("the arena is the pool's span");
        assert_eq!(arena.high_water(), span, "the span is what the pool takes");
        pool
    }

    /// A span of one table's own of `rows` rows.
    fn own_of<K: RowKind>(rows: usize) -> RowSpace<K> {
        let bytes = Arena::span(RowSpace::<K>::own_bytes(rows).expect("fits")).expect("fits");
        arena_of(bytes)
            .lend_own(rows)
            .expect("the arena is the span")
    }

    /// `table` attached to `space` and lent it, to write: the one place these tests pair a table
    /// with its space.
    fn lent<'a, K: RowKind, const N: usize>(
        table: &'a mut PooledRows<K, N>,
        space: &RowSpace<K>,
    ) -> LentRows<'a, K, N> {
        table.attach(space);
        // SAFETY: the table was just attached to `space`, and each test lends every table the one
        // space it attached it to.
        unsafe { table.lend(space) }
    }

    /// `table` lent `space`, to read.
    fn read<'a, K: RowKind, const N: usize>(
        table: &'a PooledRows<K, N>,
        space: &RowSpace<K>,
    ) -> LentRowsRef<'a, K, N> {
        // SAFETY: as `lent`'s: every table of these tests is lent the space it was attached to.
        unsafe { table.lend_ref(space) }
    }

    fn values<const N: usize>(
        table: &PooledRows<Seq<u32>, N>,
        space: &RowSpace<Seq<u32>>,
    ) -> Vec<u32> {
        read(table, space).iter().copied().collect()
    }

    /// The `u32`s a raw table of `Seq<u32>` holds in `space`, in its order, read off the rows the
    /// core walks.
    fn raw_values(raw: &RawRows, space: RawSpace) -> Vec<u32> {
        let shape = <Seq<u32> as RowKind>::SHAPE;
        let mut out = Vec::new();
        let mut at = raw.start(space);
        while let Some((_, row)) = raw.step(space, shape, &mut at) {
            // SAFETY: a row of a walk is one the table holds, holding a `u32`.
            out.push(unsafe { row.cast::<u32>().read() });
        }
        out
    }

    /// Push `value` into a raw table of `Seq<u32>` in `space` under `bound`, as the typed table
    /// does.
    fn raw_push(raw: &mut RawRows, space: RawSpace, bound: usize, value: u32) -> bool {
        // SAFETY: the space is the table's, and the row is written at once.
        match unsafe { raw.reserve(space, <Seq<u32> as RowKind>::SHAPE, bound) } {
            Some(row) => {
                // SAFETY: a reserved row holds no item and has room for a `u32`.
                unsafe { row.cast::<u32>().as_ptr().write(value) };
                true
            }
            None => false,
        }
    }

    /// A table's head is its first row and its count, two `u16`s, and no pointer, on every target:
    /// its owner holds where the rows lie. A table that counts its refusals as its inline twin does
    /// holds the count beside the head (`crate::id_map::PooledIdMap`).
    #[test]
    fn a_head_is_two_counters_and_no_pointer() {
        assert_eq!(size_of::<RawRows>(), 4);
        assert_eq!(align_of::<RawRows>(), 2);
        assert_eq!(size_of::<PooledRows<Seq<(u64, u64)>, 64>>(), 4);
        assert_eq!(
            size_of::<PooledRows<Keyed<crate::key_arena::KeyRef>, 64>>(),
            4
        );
    }

    /// A table that takes rows of a shared pool and holds none is all zero bytes, once attached and
    /// again once its last row goes back: its head names its first row by the row's index plus
    /// one. A head of zero bytes is such a table: it takes rows of the pool it is lent as one
    /// attached to it does, and none of a span of one table's own it was not attached to. Turned
    /// red by a head that names an empty pooled table by another word, or its first row by the
    /// row's index (the pool's first row is row 0).
    #[test]
    fn an_empty_pooled_head_is_zero_bytes() {
        let shape = <Seq<u32> as RowKind>::SHAPE;
        let pool = pool_of::<Seq<u32>>(4);
        let space = pool.space().raw;
        let mut raw = RawRows::new();
        raw.attach(space);
        assert_eq!((raw.first, raw.len), (0, 0), "attached, it holds none");
        assert!(raw_push(&mut raw, space, 4, 7));
        assert!(raw_push(&mut raw, space, 4, 8));
        assert_eq!(
            (raw.first, raw.len),
            (1, 2),
            "its first row, row 0, named by one"
        );
        // SAFETY: the space is the one the table was attached to.
        unsafe { raw.clear(space, shape) };
        assert_eq!((raw.first, raw.len), (0, 0), "its last row given back");
        assert_eq!(pool.counts().used, 0);

        let mut zero = RawRows { first: 0, len: 0 };
        assert!(raw_push(&mut zero, space, 4, 9), "a zero head takes a row");
        assert!(raw_push(&mut zero, space, 4, 10));
        assert_eq!(raw_values(&zero, space), [9, 10]);
        assert_eq!(pool.counts().used, 2, "of the pool");
        // SAFETY: the zero head holds rows of `space` alone.
        unsafe { zero.clear(space, shape) };
        assert_eq!(pool.counts().used, 0);
        let own = own_of::<Seq<u32>>(2).raw;
        let mut zero = RawRows { first: 0, len: 0 };
        assert!(
            !raw_push(&mut zero, own, 4, 1),
            "and none of an own span it was not attached to"
        );
    }

    /// A kind reaches the core as values alone: its rows' bytes, their alignment, where a pool's row
    /// keeps its link, whether it is keyed and whether its item is dropped. A link is two `u16`s,
    /// and where the item's fields leave room a pool's row is no longer than a table's own row: an
    /// id and a value of four-byte alignment (a key's place on a 32-bit core) take the link into the
    /// padding the pair leaves. A pool's state is six `u16`s, one span of an arena.
    #[test]
    fn a_kind_reaches_the_core_as_its_shape_alone() {
        assert_eq!(size_of::<Link>(), 4);
        let seq = <Seq<u32> as RowKind>::SHAPE;
        assert_eq!(
            (seq.item_bytes, seq.item_align, seq.slot_bytes, seq.link_at),
            (4, 4, 8, 4),
            "a four-byte value, then its link"
        );
        assert!(!seq.keyed && seq.drop.is_none());
        assert!(
            <Seq<Rc<()>> as RowKind>::SHAPE.drop.is_some(),
            "an item that needs a drop"
        );
        let keyed = <Keyed<[u32; 3]> as RowKind>::SHAPE;
        assert_eq!(
            keyed.slot_bytes,
            (offset_of!(KeyedRow<[u32; 3]>, value) + size_of::<[u32; 3]>() + size_of::<Link>())
                .next_multiple_of(align_of::<KeyedRow<[u32; 3]>>()),
            "the link follows the value's last byte, in what the row's padding leaves"
        );
        assert_eq!(keyed.item_bytes, size_of::<(u64, [u32; 3])>());
        assert!(keyed.keyed && keyed.drop.is_none());
        assert!(
            <Keyed<crate::key_arena::KeyRef> as RowKind>::SHAPE.slot_bytes
                <= (size_of::<(u64, crate::key_arena::KeyRef)>() + size_of::<Link>())
                    .next_multiple_of(align_of::<(u64, crate::key_arena::KeyRef)>()),
            "a link costs a key's row at most one step of its alignment"
        );
        assert_eq!((size_of::<PoolState>(), STATE_BYTES), (12, ARENA_ALIGN));
        assert!(RowSpace::<Seq<u8>>::pool_bytes(MAX_POOL_ROWS).is_some());
        assert_eq!(RowSpace::<Seq<u8>>::pool_bytes(MAX_POOL_ROWS + 1), None);
        assert_eq!(RowSpace::<Seq<u8>>::own_bytes(MAX_POOL_ROWS + 1), None);
        assert!(usize::from(BARE) > MAX_POOL_ROWS && BARE & DENSE == 0);
    }

    /// The core's free list hands back the row given back last, its generation moved on each take
    /// and each return, odd while held; a row no table touched is taken only once the free list is
    /// empty, and the pool counts what it refused.
    #[test]
    fn the_core_reuses_the_last_row_given_back_and_moves_its_generation() {
        let shape = <Seq<u32> as RowKind>::SHAPE;
        let pool = pool_of::<Seq<u32>>(3).pool;
        assert_eq!(pool.take(shape, NIL), Some((0, 1)));
        assert_eq!(pool.take(shape, NIL), Some((1, 1)));
        // SAFETY: row 0 is held, holds no item (none was written), and no table links it.
        unsafe { pool.release(shape, 0) };
        assert_eq!(pool.counts().untouched, 1);
        assert_eq!(
            pool.take(shape, NIL),
            Some((0, 3)),
            "the row given back, again"
        );
        assert_eq!(
            pool.take(shape, NIL),
            Some((2, 1)),
            "then the untouched one"
        );
        assert_eq!(pool.take(shape, NIL), None);
        let counts = pool.counts();
        assert_eq!(
            (counts.used, counts.peak, counts.untouched, counts.refused),
            (3, 3, 0, 1)
        );
    }

    /// The core walks, takes out and compacts a table by the shape and the space it is passed alone,
    /// in either layout: a row taken out of the middle keeps the order of the rest, the bound and the
    /// span refuse past them, and in a pool the row taken out is the next one a push takes.
    #[test]
    fn the_core_keeps_a_raw_tables_order_through_a_detach_in_either_layout() {
        let shape = <Seq<u32> as RowKind>::SHAPE;
        let pool = pool_of::<Seq<u32>>(4);
        for space in [pool.space().raw, own_of::<Seq<u32>>(3).raw] {
            let mut raw = RawRows::new();
            raw.attach(space);
            for v in [1, 2, 3] {
                assert!(raw_push(&mut raw, space, 3, v));
            }
            assert!(!raw_push(&mut raw, space, 3, 4), "the bound");
            let mut at = raw.start(space);
            raw.step(space, shape, &mut at).expect("a first row");
            let (middle, _) = raw.step(space, shape, &mut at).expect("a second row");
            // SAFETY: the place is one of a walk; the `u32` needs no drop, so dropping is moving out.
            let next = unsafe { raw.detach(space, shape, middle, true) };
            let mut after = next;
            let (_, row) = raw.step(space, shape, &mut after).expect("a row after it");
            // SAFETY: a row of a walk holds a `u32`.
            assert_eq!(unsafe { row.cast::<u32>().read() }, 3);
            assert_eq!(raw_values(&raw, space), [1, 3]);
            assert!(raw_push(&mut raw, space, 3, 5));
            assert_eq!(raw_values(&raw, space), [1, 3, 5]);
            // SAFETY: the space is the one the table was attached to.
            unsafe { raw.clear(space, shape) };
            assert_eq!(raw.len(), 0);
        }
        assert_eq!(pool.counts().used, 0, "a clear gives every row back");
        let own = own_of::<Seq<u32>>(1).raw;
        let mut raw = RawRows::new();
        raw.attach(own);
        assert!(raw_push(&mut raw, own, 8, 1));
        assert!(
            !raw_push(&mut raw, own, 8, 2),
            "the span's rows, under the bound"
        );
    }

    /// A space of the other form is read as none: a table that takes rows of a pool holds nothing
    /// in a span of one table's own and refuses there, and the reverse; a table attached to no space
    /// refuses in either.
    #[test]
    fn a_space_of_the_other_form_is_read_as_none() {
        let shape = <Seq<u32> as RowKind>::SHAPE;
        let (pool, own) = (
            pool_of::<Seq<u32>>(2).space().raw,
            own_of::<Seq<u32>>(2).raw,
        );
        let mut pooled = RawRows::new();
        pooled.attach(pool);
        assert!(raw_push(&mut pooled, pool, 4, 1));
        assert_eq!(
            raw_values(&pooled, own),
            [] as [u32; 0],
            "a pooled head in an own span"
        );
        assert!(!raw_push(&mut pooled, own, 4, 2));
        let mut dense = RawRows::new();
        dense.attach(own);
        assert!(raw_push(&mut dense, own, 4, 7));
        assert_eq!(
            raw_values(&dense, pool),
            [] as [u32; 0],
            "a dense head in a pool"
        );
        assert!(!raw_push(&mut dense, pool, 4, 8));
        let mut bare = RawRows::new();
        assert!(!raw_push(&mut bare, pool, 4, 1) && !raw_push(&mut bare, own, 4, 1));
        assert_eq!(
            (raw_values(&pooled, pool), raw_values(&dense, own)),
            (std::vec![1], std::vec![7])
        );
        // SAFETY: each table is cleared in the space it was attached to.
        unsafe {
            pooled.clear(pool, shape);
            dense.clear(own, shape);
        }
    }

    /// A handle never reaches a row a table holds, even one at the generation the handle names: a
    /// row handed out by handle is marked so, and a table's row is not.
    #[test]
    fn a_stale_handle_never_reaches_a_row_a_table_holds() {
        let pool = pool_of::<Seq<u32>>(1);
        let space = pool.space();
        let handle = pool.take(7).expect("the row is free");
        assert_eq!(pool.give_back(handle), Some(7));
        let mut table = PooledRows::<Seq<u32>, 4>::new();
        lent(&mut table, &space)
            .push(9)
            .expect("the row given back");
        let forged = RowHandle {
            at: handle.at,
            generation: handle.generation + 2,
        };
        assert!(
            !pool.holds(forged),
            "the generation matches, the mark does not"
        );
        assert_eq!(pool.give_back(forged), None);
        assert_eq!(values(&table, &space), [9]);
    }

    /// Spans carved from one span lie where their plan says, each aligned for its rows; one past the
    /// span is refused, carving nothing, and the tables over the spans keep their rows apart.
    #[test]
    fn own_spans_lie_where_their_plan_lays_them() {
        let word = 3usize.next_multiple_of(align_of::<u64>());
        let bytes = OwnSpans::after::<Seq<u64>>(OwnSpans::after::<Seq<u8>>(Some(0), 3), 2);
        assert_eq!(
            bytes,
            Some(word + 2 * size_of::<u64>()),
            "three bytes, then two words from the next word"
        );
        let bytes = bytes.expect("fits");
        let mut span = OwnSpans::lent(&mut arena_of(Arena::span(bytes).expect("fits")), bytes)
            .expect("the arena is the span");
        let small = span.carve::<Seq<u8>>(3).expect("the first table's rows");
        let words = span.carve::<Seq<u64>>(2).expect("the second's");
        assert_eq!(
            words.raw.at.as_ptr() as usize - small.raw.at.as_ptr() as usize,
            word,
            "aligned for a word"
        );
        assert!(matches!(
            span.carve::<Seq<u8>>(1),
            Err(LendRefused::Exhausted {
                asked: Some(1),
                left: 0
            })
        ));
        let (mut a, mut b) = (
            PooledRows::<Seq<u8>, 3>::new(),
            PooledRows::<Seq<u64>, 2>::new(),
        );
        for v in [1, 2, 3] {
            lent(&mut a, &small).push(v).expect("room");
        }
        lent(&mut b, &words).push(u64::MAX).expect("room");
        assert_eq!(
            read(&a, &small).iter().copied().collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(
            read(&b, &words).iter().copied().collect::<Vec<_>>(),
            [u64::MAX]
        );
    }

    /// A source hands a pool to every table that asks and an own span to the first alone.
    #[test]
    fn a_source_hands_a_pool_to_every_table_and_an_own_span_once() {
        let mut shared = RowSource::pool(pool_of::<Seq<u32>>(2));
        assert!(shared.hand_out().is_some() && shared.hand_out().is_some());
        assert!(shared.is_shared());
        let mut own = RowSource::own(own_of::<Seq<u32>>(2));
        assert!(own.hand_out().is_some_and(|space| !space.is_shared()));
        assert!(own.hand_out().is_none(), "the span went to the first");
        assert_eq!((own.is_shared(), own.counts()), (false, None));
    }

    /// A lender of shared pools lends a pool of each kind it is asked for; one of own spans carves a
    /// group's kinds, in order, from one span its plan counts. Its first refusal is kept: every kind
    /// asked after it gets nothing, and `finish` hands it back.
    #[test]
    fn a_lender_lends_pools_or_carves_a_group_and_keeps_its_first_refusal() {
        let bytes = RowSpace::<Seq<u32>>::pool_bytes(2).expect("fits")
            + RowSpace::<Keyed<u64>>::pool_bytes(3).expect("fits");
        let mut arena = arena_of(bytes);
        let mut lend = RowLender::new(&mut arena, true);
        lend.group(None);
        let (mut a, b) = (lend.next::<Seq<u32>>(2), lend.next::<Keyed<u64>>(3));
        assert!(
            lend.finish().is_ok(),
            "a group means nothing to shared pools"
        );
        assert!(a.is_shared() && b.counts().map(|counts| counts.rows) == Some(3));
        assert!(a.hand_out().is_some() && a.hand_out().is_some());

        let plan = OwnSpans::after::<Keyed<u64>>(OwnSpans::after::<Seq<u32>>(Some(0), 2), 3)
            .expect("fits");
        let mut arena = arena_of(Arena::span(plan).expect("fits"));
        let mut lend = RowLender::new(&mut arena, false);
        lend.group(Some(plan));
        let (mut a, mut b) = (lend.next::<Seq<u32>>(2), lend.next::<Keyed<u64>>(3));
        let mut c = lend.next::<Seq<u32>>(1);
        assert!(
            matches!(lend.finish(), Err(LendRefused::Exhausted { .. })),
            "a third kind is past the group's span"
        );
        assert!(c.hand_out().is_none());
        let space = a.hand_out().expect("the first kind's span");
        assert_eq!((space.is_shared(), space.rows()), (false, 2));
        assert!(a.hand_out().is_none(), "an own span is handed out once");
        assert_eq!(b.hand_out().map(|space| space.rows()), Some(3));
    }

    /// A shared pool lends its rows by handle until every one is held, refuses the next and counts
    /// it, and a row given back is taken again. A handle names its row only until the row goes back.
    #[test]
    fn a_handle_names_its_row_until_the_row_goes_back() {
        let pool = pool_of::<Seq<u32>>(2);
        let first = pool.take(10).expect("a row is free");
        let second = pool.take(20).expect("the last row is free");
        assert_eq!(pool.take(30).err().map(|full| full.0), Some(30));
        let counts = pool.counts();
        assert_eq!((counts.used, counts.refused), (2, 1));
        assert_eq!(pool.give_back(first), Some(10));
        assert_eq!(
            pool.give_back(first),
            None,
            "a handle given back names nothing"
        );
        let again = pool.take(40).expect("the row given back is free");
        assert!(
            !pool.holds(first),
            "the old handle does not name the row's new holder"
        );
        assert!(pool.holds(again) && pool.holds(second));
        assert_eq!(pool.give_back(again), Some(40));
        assert_eq!(pool.counts().peak, 2);
    }

    /// Many tables, each bounded at sixteen rows, each holding three, fit a pool of the rows they
    /// hold together; the next push of any of them is refused and counted by the pool, and every
    /// table keeps what it held.
    #[test]
    fn many_tables_holding_a_few_rows_fit_a_pool_far_smaller_than_their_bounds() {
        const TABLES: usize = 8;
        let pool = pool_of::<Seq<u32>>(TABLES * 3);
        let space = pool.space();
        let mut tables: Vec<PooledRows<Seq<u32>, 16>> =
            (0..TABLES).map(|_| PooledRows::new()).collect();
        for (n, table) in tables.iter_mut().enumerate() {
            let mut table = lent(table, &space);
            for k in 0..3 {
                assert!(table.push((n * 10 + k) as u32).is_ok(), "table {n} row {k}");
            }
        }
        assert_eq!(pool.counts().used, TABLES * 3);
        assert_eq!(
            lent(&mut tables[5], &space)
                .push(99)
                .err()
                .map(|full| full.0),
            Some(99)
        );
        assert_eq!(
            (tables[5].len(), pool.counts().refused),
            (3, 1),
            "the refusal takes nothing and is counted by the pool"
        );
        for (n, table) in tables.iter().enumerate() {
            let n = n as u32;
            assert_eq!(values(table, &space), [n * 10, n * 10 + 1, n * 10 + 2]);
        }
    }

    /// Clearing a table gives back exactly its rows: the pool holds the other tables' rows still,
    /// their values intact, and the rows given back hold the next table's values.
    #[test]
    fn clearing_a_table_gives_back_exactly_its_rows() {
        let pool = pool_of::<Seq<u32>>(5);
        let space = pool.space();
        let (mut a, mut b) = (
            PooledRows::<Seq<u32>, 4>::new(),
            PooledRows::<Seq<u32>, 4>::new(),
        );
        for v in [1, 2, 3] {
            lent(&mut a, &space).push(v).expect("room");
        }
        for v in [7, 8] {
            lent(&mut b, &space).push(v).expect("room");
        }
        lent(&mut a, &space).clear();
        assert_eq!(pool.counts().used, 2, "a's three rows went back");
        assert_eq!(values(&b, &space), [7, 8], "b's rows are untouched");
        let mut c = PooledRows::<Seq<u32>, 4>::new();
        for v in [4, 5, 6] {
            lent(&mut c, &space).push(v).expect("the rows a gave back");
        }
        assert_eq!(pool.counts().untouched, 0);
        assert!(
            lent(&mut c, &space).push(9).is_err(),
            "the pool is full again"
        );
        assert_eq!(
            (values(&b, &space), values(&c, &space)),
            (std::vec![7, 8], std::vec![4, 5, 6])
        );
    }

    /// A table keeps the order of its pushes through removals in either layout: in a shared pool
    /// and in a span of its own, the head, the middle and the last row each removed, a push after
    /// them landing last.
    #[test]
    fn a_table_keeps_its_push_order_through_removals_in_either_layout() {
        for space in [pool_of::<Seq<u32>>(8).space(), own_of::<Seq<u32>>(8)] {
            let mut head = PooledRows::<Seq<u32>, 8>::new();
            let mut table = lent(&mut head, &space);
            for v in 1..=5 {
                table.push(v).expect("room");
            }
            assert_eq!(table.remove_first(|v| *v == 3), Some(3));
            table.retain(|v| *v != 2);
            assert_eq!(table.iter().copied().collect::<Vec<_>>(), [1, 4, 5]);
            assert_eq!(table.remove_first(|v| *v == 5), Some(5), "the last");
            table.push(6).expect("room");
            assert_eq!(table.iter().copied().collect::<Vec<_>>(), [1, 4, 6]);
            assert_eq!(table.remove_first(|v| *v == 1), Some(1), "the head");
            for v in table.iter_mut() {
                *v += 10;
            }
            assert_eq!(table.iter().copied().collect::<Vec<_>>(), [14, 16]);
            table.retain(|_| false);
            assert!(table.is_empty());
        }
    }

    /// A table of its own span holds as many rows as the span and no pool state: its rows lie from
    /// the span's start as an inline table's do, a push past them is refused, and a row taken out
    /// makes room.
    #[test]
    fn a_table_of_its_own_span_holds_its_rows_in_place_and_refuses_past_them() {
        let own = own_of::<Seq<u64>>(2);
        assert!(!own.is_shared());
        assert_eq!(own.rows(), 2);
        let start = own.raw.at;
        let mut head = PooledRows::<Seq<u64>, 4>::new();
        let mut table = lent(&mut head, &own);
        table.push(1).expect("room");
        table.push(2).expect("room");
        let first = table.iter().next().expect("a row") as *const u64;
        assert_eq!(
            first as usize,
            start.as_ptr() as usize,
            "the first row lies at the span's start"
        );
        assert_eq!(table.push(3).err().map(|full| full.0), Some(3));
        assert_eq!(table.remove_first(|v| *v == 1), Some(1));
        table.push(3).expect("the row taken out");
        assert_eq!(table.iter().copied().collect::<Vec<_>>(), [2, 3]);
    }

    /// A table refuses past its own bound though its space has rows left, as an inline table of
    /// that bound refuses, and the pool counts no refusal of its own for it.
    #[test]
    fn a_table_refuses_past_its_own_bound_with_rows_left_in_the_space() {
        let pool = pool_of::<Seq<u32>>(8);
        let mut head = PooledRows::<Seq<u32>, 2>::new();
        let mut table = lent(&mut head, &pool.space());
        table.push(1).expect("room");
        table.push(2).expect("room");
        assert_eq!(table.push(3).err().map(|full| full.0), Some(3));
        let counts = pool.counts();
        assert_eq!((counts.used, counts.refused), (2, 0));
    }

    /// A table attached to no space refuses every item, and so does one whose pool lends no row,
    /// which the pool counts.
    #[test]
    fn a_table_with_no_space_or_an_empty_one_refuses() {
        let empty = pool_of::<Seq<u32>>(0);
        let mut table = PooledRows::<Seq<u32>, 4>::default();
        // SAFETY: a table attached to no space holds no row in any; it is lent one to be refused.
        assert!(unsafe { table.lend(&empty.space()) }.push(1).is_err());
        assert_eq!(
            empty.counts().refused,
            0,
            "a bare table asks the pool for nothing"
        );
        assert!(lent(&mut table, &empty.space()).push(1).is_err());
        assert_eq!(empty.counts().refused, 1);
    }

    /// A table given back drops each item once and gives its rows back, in either layout; so does a
    /// retain, for each row it lets go. A head dropped holding rows reaches nothing: its rows stay
    /// held and their items are not dropped, as an index dropped leaves an arena's slot.
    #[test]
    fn a_table_given_back_drops_its_items_and_a_dropped_head_reaches_nothing() {
        let value = Rc::new(());
        for space in [pool_of::<Seq<Rc<()>>>(4).space(), own_of::<Seq<Rc<()>>>(4)] {
            let mut head = PooledRows::<Seq<Rc<()>>, 4>::new();
            let mut table = lent(&mut head, &space);
            for _ in 0..3 {
                table.push(Rc::clone(&value)).expect("room");
            }
            assert_eq!(Rc::strong_count(&value), 4);
            let mut kept = 0;
            table.retain(|_| {
                kept += 1;
                kept != 2
            });
            assert_eq!(Rc::strong_count(&value), 3, "the row let go dropped once");
            table.clear();
            assert_eq!(Rc::strong_count(&value), 1, "each item dropped once");
        }
        let pool = pool_of::<Seq<Rc<()>>>(4);
        {
            // A head reaches no rows, so going out of scope gives none back: the row stays held
            // until its owner releases it through the space.
            let mut head = PooledRows::<Seq<Rc<()>>, 4>::new();
            lent(&mut head, &pool.space())
                .push(Rc::clone(&value))
                .expect("room");
        }
        assert_eq!((pool.counts().used, Rc::strong_count(&value)), (1, 2));
    }

    /// A keyed table finds, rewrites and takes out a row by its id in either layout, the value of
    /// the rest untouched.
    #[test]
    fn a_keyed_table_finds_and_takes_out_a_row_by_its_id_in_either_layout() {
        for space in [pool_of::<Keyed<u32>>(4).space(), own_of::<Keyed<u32>>(4)] {
            let mut head = PooledRows::<Keyed<u32>, 4>::new();
            let mut table = lent(&mut head, &space);
            for id in 1..=3u64 {
                table.push((id, id as u32 * 10)).expect("room");
            }
            if let Some(value) = table.get_id_mut(2) {
                *value = 21;
            }
            assert_eq!((table.get_id(2), table.get_id(9)), (Some(&21), None));
            assert_eq!(table.remove_id(1), Some(10));
            assert_eq!(table.remove_id(1), None);
            assert_eq!(
                table.iter().map(|(id, v)| (id, *v)).collect::<Vec<_>>(),
                [(2, 21), (3, 30)]
            );
            assert_eq!(read(&head, &space).get_id(3), Some(&30));
        }
    }

    /// The lookup by id finds the row and the place the walk over the table finds, in either
    /// layout and for the first, a middle and the last row, so a row taken out by its id leaves
    /// the rest linked in their order; an id no row holds, and a table that holds none, find
    /// nothing. Turned red by a lookup that hands back the place without the row before it in a
    /// pool (the rows after the one taken out are lost to the walk).
    #[test]
    fn a_lookup_by_id_finds_the_place_the_walk_finds_in_either_layout() {
        let shape = <Keyed<u32> as RowKind>::SHAPE;
        for space in [pool_of::<Keyed<u32>>(5).space(), own_of::<Keyed<u32>>(5)] {
            let mut head = PooledRows::<Keyed<u32>, 5>::new();
            {
                let table = lent(&mut head, &space);
                // SAFETY: the shape is a keyed kind's.
                assert!(unsafe { table.raw.find_id(table.space, shape, 1) }.is_none());
            }
            let mut table = lent(&mut head, &space);
            for id in [7u64, 3, 9, 5] {
                table.push((id, id as u32 * 10)).expect("room");
            }
            let mut walked = Vec::new();
            let mut at = table.raw.start(table.space);
            while let Some((place, row)) = table.raw.step(table.space, shape, &mut at) {
                // SAFETY: a row of a walk holds an item, which starts with its id.
                walked.push((
                    unsafe { row.cast::<u64>().read() },
                    place.at,
                    place.prev,
                    row,
                ));
            }
            for (id, at, prev, row) in walked {
                // SAFETY: the shape is a keyed kind's.
                let (place, found) =
                    unsafe { table.raw.find_id(table.space, shape, id) }.expect("held");
                assert_eq!((place.at, place.prev, found), (at, prev, row), "id {id}");
            }
            // SAFETY: the shape is a keyed kind's.
            assert!(unsafe { table.raw.find_id(table.space, shape, 4) }.is_none());
            assert_eq!(table.remove_id(9), Some(90), "a middle row");
            assert_eq!(table.remove_id(5), Some(50), "the last row");
            assert_eq!(table.get_id(9), None);
            assert_eq!(
                table.iter().map(|(id, v)| (id, *v)).collect::<Vec<_>>(),
                [(7, 70), (3, 30)]
            );
            table.push((11, 110)).expect("room");
            assert_eq!((table.get_id(11), table.get_id(3)), (Some(&110), Some(&30)));
        }
    }

    /// A table split off a pooled one holds its rows where they lie, needing no space to be split;
    /// the one it came from holds none and takes rows of the same pool. One of a span of its own is
    /// not split.
    #[test]
    fn a_split_off_table_keeps_its_rows_where_they_lie() {
        let pool = pool_of::<Seq<u32>>(4);
        let space = pool.space();
        let mut head = PooledRows::<Seq<u32>, 4>::new();
        for v in [1, 2] {
            lent(&mut head, &space).push(v).expect("room");
        }
        let mut owed = head.split_off().expect("a pooled table is split");
        assert_eq!((values(&owed, &space), head.len()), (std::vec![1, 2], 0));
        lent(&mut head, &space).push(3).expect("the same pool");
        assert_eq!(pool.counts().used, 3);
        lent(&mut owed, &space).clear();
        lent(&mut head, &space).clear();
        assert_eq!(pool.counts().used, 0, "each gives back its own rows");
        let own = own_of::<Seq<u32>>(2);
        let mut dense = PooledRows::<Seq<u32>, 2>::new();
        lent(&mut dense, &own).push(1).expect("room");
        assert!(
            dense.split_off().is_none(),
            "a span of its own is not split"
        );
        assert_eq!(values(&dense, &own), [1]);
    }

    /// An arena one byte short of a pool's span refuses it, taking nothing.
    #[test]
    fn an_arena_refuses_a_pool_past_what_is_left() {
        let span = RowSpace::<Seq<u64>>::pool_bytes(4).expect("fits");
        let mut arena = arena_of(span - 1);
        assert!(matches!(
            arena.lend_pool::<Seq<u64>>(4),
            Err(LendRefused::Exhausted { .. })
        ));
        assert_eq!(arena.high_water(), 0);
    }

    /// The tables of every policy answer the same: an inline sequence is a `RowList` as a pooled one
    /// and one of its own span are, lent their space, in push order.
    #[test]
    fn an_inline_sequence_and_a_pooled_one_answer_alike() {
        fn exercise<L: RowList<u32>>(mut table: L) -> Vec<u32> {
            for v in 1..=4 {
                table.push(v).expect("room");
            }
            assert_eq!(table.remove_first(|v| *v == 2), Some(2));
            table.retain(|v| *v != 4);
            for v in table.iter_mut() {
                *v *= 10;
            }
            table.iter().copied().collect()
        }
        let mut inline = BoundedVec::<u32, 8, Static>::new_static();
        let (pool, own) = (pool_of::<Seq<u32>>(8).space(), own_of::<Seq<u32>>(8));
        let (mut pooled, mut owned) = (
            PooledRows::<Seq<u32>, 8>::new(),
            PooledRows::<Seq<u32>, 8>::new(),
        );
        let expected = exercise(&mut inline);
        assert_eq!(expected, [10, 30]);
        assert_eq!(exercise(lent(&mut pooled, &pool)), expected);
        assert_eq!(exercise(lent(&mut owned, &own)), expected);
        #[cfg(feature = "alloc")]
        {
            let none = crate::on_use::BudgetKeys::default();
            let mut counted = CountedSeq::<u32, 8>::new();
            // SAFETY: a handle of no budget names no space; the sequence is lent it alone.
            let on_use = unsafe {
                PeerSeq::<u32, crate::on_use::BudgetKeys>::lend(
                    &mut counted,
                    &none,
                    PeerSlot::Interests,
                )
            };
            assert_eq!(exercise(on_use), expected);
        }
    }

    /// The on-use sequence of a peer's rows takes its rows at its first value, and lent its
    /// owner's handle a value takes a row of the slot's kind from the session's budget: two faces'
    /// sequences hold the session's bound together, a refused value is handed back and takes
    /// nothing, and a value taken out (by `remove_first`, `retain` or a release) gives its row
    /// back. Turned red by a push that asks no row of the budget, by a removal, a retain or a
    /// release that gives none back, or by a sequence that takes its rows when made.
    #[cfg(feature = "alloc")]
    #[test]
    fn an_on_use_sequence_holds_its_faces_rows_to_the_sessions_bound_together() {
        use crate::limit_binding::{LimitSpec, Quota};
        use crate::limits::SessionLimits;
        use crate::on_use::{BudgetKeys, KeyBudget};

        let mut limits = SessionLimits::defaults();
        if limits
            .select_session_max_inbound_sub_interests(Quota::at_most(2))
            .is_err()
        {
            assert!(
                <crate::limits::SessionMaxInboundSubInterests as LimitSpec>::DOMAIN.is_singleton(),
                "only a domain of one value refuses a lower bound"
            );
            return;
        }
        let budget =
            KeyBudget::new(0, limits.max_keyexpr_bytes_held()).holding_peer_rows_to(&limits);
        // SAFETY: the budget outlives the handle and every sequence lent it, all of this test's.
        let keys = unsafe { budget.keys() };
        let slot = PeerSlot::Interests;
        let mut first = CountedSeq::<u32, 4>::new();
        let mut second = CountedSeq::<u32, 4>::new();
        assert!(
            !first.holds_rows(),
            "CONTROL: a sequence made takes nothing"
        );
        // SAFETY: each sequence is lent the one handle and slot it is counted in.
        unsafe {
            let mut lent = PeerSeq::<u32, BudgetKeys>::lend(&mut first, &keys, slot);
            assert!(lent.push(1).is_ok() && lent.push(2).is_ok());
        }
        assert!(first.holds_rows());
        assert_eq!(budget.peer_rows(slot), 2);
        // SAFETY: as above.
        unsafe {
            let mut lent = PeerSeq::<u32, BudgetKeys>::lend(&mut second, &keys, slot);
            assert_eq!(
                lent.push(7).err().map(|CapacityFull(value)| value),
                Some(7),
                "the second face's first value is past the session's two, and handed back"
            );
        }
        assert!(!second.holds_rows(), "the refusal took nothing");
        assert_eq!(budget.peer_rows(slot), 2, "nor counted a row");
        // SAFETY: as above.
        unsafe {
            let mut lent = PeerSeq::<u32, BudgetKeys>::lend(&mut first, &keys, slot);
            assert_eq!(lent.remove_first(|value| *value == 2), Some(2));
        }
        assert_eq!(
            budget.peer_rows(slot),
            1,
            "a value taken out gave its row back"
        );
        // SAFETY: as above.
        unsafe {
            let mut lent = PeerSeq::<u32, BudgetKeys>::lend(&mut second, &keys, slot);
            assert!(lent.push(7).is_ok());
            assert!(lent.push(8).is_err(), "the session's two are held again");
            lent.retain(|value| *value != 7);
        }
        assert_eq!(
            budget.peer_rows(slot),
            1,
            "a value the retain dropped gave its row back"
        );
        // SAFETY: as above.
        unsafe { PeerSeq::<u32, BudgetKeys>::release(&mut first, &keys, slot) };
        assert_eq!(
            budget.peer_rows(slot),
            0,
            "the released sequence gave its row back"
        );
        // SAFETY: as above.
        let read = unsafe { PeerSeq::<u32, BudgetKeys>::lend_ref(&first, &keys, slot) };
        assert!(read.is_empty());
    }

    /// The on-use sequence takes its rows when asked before its first value, and where the
    /// allocator refuses them it says so, takes nothing, and a value pushed then is handed back
    /// with the budget's row given back. Turned red by a `take_rows` that answers `true` with no
    /// rows taken (the inline answer), or by a push the allocator refused that keeps its row of the
    /// session's budget.
    #[cfg(feature = "alloc")]
    #[test]
    fn an_on_use_sequence_the_allocator_refuses_takes_nothing() {
        use crate::limits::SessionLimits;
        use crate::on_use::{BudgetKeys, KeyBudget};

        let limits = SessionLimits::defaults();
        let budget =
            KeyBudget::new(0, limits.max_keyexpr_bytes_held()).holding_peer_rows_to(&limits);
        // SAFETY: the budget outlives the handle and every sequence lent it, all of this test's.
        let keys = unsafe { budget.keys() };
        let slot = PeerSlot::SubRepeats;
        let mut seq = CountedSeq::<(u64, u64), 4>::new();
        // SAFETY: the sequence is lent the one handle and slot it is counted in.
        let (taken, pushed) = crate::test_heap::refused(|| unsafe {
            let mut lent = PeerSeq::<(u64, u64), BudgetKeys>::lend(&mut seq, &keys, slot);
            (lent.take_rows(), lent.push((1, 2)).is_ok())
        });
        assert!(!taken, "the allocator refused the rows");
        assert!(!pushed, "and the value");
        assert!(!seq.holds_rows());
        assert_eq!(budget.peer_rows(slot), 0, "the refused value holds no row");
        // SAFETY: as above.
        unsafe {
            let mut lent = PeerSeq::<(u64, u64), BudgetKeys>::lend(&mut seq, &keys, slot);
            assert!(lent.take_rows(), "CONTROL: the allocator gives them now");
            assert!(lent.push((1, 2)).is_ok());
        }
        assert!(seq.holds_rows());
        assert_eq!(budget.peer_rows(slot), 1);
        // SAFETY: as above.
        unsafe { PeerSeq::<(u64, u64), BudgetKeys>::release(&mut seq, &keys, slot) };
    }
}
