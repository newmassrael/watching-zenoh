// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows the faces of a session keep what their peers write in: one pool of each kind of row
//! that every face of the session shares, a session of one face among them
//! (`docs/c-abi-no-heap-pools.md`, section 4.5; `docs/c-abi-migration/session-row-store.md`, RS2).
//!
//! # Why
//!
//! A table a peer writes is bounded for each peer (`MAX_REMOTE_DECLS` and its kin), and a session
//! that holds many peers reserving that bound for each of them reserves its faces times the worst
//! one. zenoh-pico takes each such row from its heap as it comes, with no bound. A pool sized by
//! what the whole session may hold keeps the bound of each peer, reserves the session's sum once,
//! and a peer that declares little leaves its share to the others. A session of one face is the same
//! pool with one face's tables in it: there is one form of the relation, whatever the faces.
//!
//! # One untyped core, thin typed wrappers
//!
//! Everything a pool and a table do to their rows (taking a row off the free list, linking it into
//! a table, walking, unlinking, giving rows back, counting) is done once, by an untyped core that
//! knows a kind of row only as values: the bytes of a row, whether it starts with
//! its id ([`RowShape`]), and how its item is dropped ([`RowKind::DROP`]). The core is compiled once for every kind of row and every bound, and
//! its entry points are kept out of line so an optimizer does not copy them back into each caller.
//! A table's bound `N` reaches it as a value.
//!
//! What is typed is thin: a kind ([`Seq`], [`Keyed`]) writes its item into a row, reads it out
//! and lends it, and the wrappers ([`RowPool`], [`RowSpace`], [`PooledRows`]) hand the core its
//! shape and the kind its rows. Every `unsafe` is in this module, each with the invariant it rests on.
//!
//! # A row
//!
//! A pool is a slot table of the one slot core every table of the session is
//! ([`crate::slot_map::ChainSlots`]): its free list and its bound are that core's,
//! and a row is a slot's row, the item's fields alone. A live slot's link, which a free slot spends
//! on the free list, names the next row of the table that holds it. A row is taken from the free
//! list, or else from the slots no table has touched yet, and given back to the free list. A pool
//! names its rows by `u16`, so it holds at most [`MAX_POOL_ROWS`], which a session's open holds its
//! limits to.
//!
//! # A table
//!
//! A [`PooledRows`] is one table: the rows it holds in a pool, in the order they were pushed,
//! linked through their slots. It is a head of two `u16`s, its first row and its count,
//! and no pointer: it names its rows by index in a pool its owner reaches once and lends it for each
//! operation ([`PooledRows::lend`]), the arena and index of a textbook arena. A head of all zero
//! bytes is a table of no rows, which takes rows of whatever pool it is lent: no table is attached
//! to its pool, and its owner lends it the session's (`lent_space`, through the session's key
//! arena). A pool hands its slots out in order, from the first again once it holds no row, and a peer
//! counts its ids up, so a table's rows are runs whose slots, and whose ids where they are keyed,
//! both count up by one: a row of a run is found by counting from the run's first, which notes how
//! many follow it. A table is one run until a row leaves it or comes out of its order, and a lookup
//! takes one step for each run, however many rows it has: a peer that keeps one declaration and makes
//! and ends others leaves the rows it keeps and one run of the others.
//! Clearing the table gives back exactly its rows.
//!
//! # A table of many rows
//!
//! A build that lets a peer hold more rows than a walk is cheap over (`INDEXES`) hangs a keyed
//! table's rows in a tree once more than that many lie past the run, and leaves them so until one row
//! is left. The tree is Morrison's PATRICIA (Knuth, volume 3, section 6.3, algorithm P): each row but
//! the first is also the place where the ids under it part by one bit, the highest they differ in, so
//! an id is found, added and let go of in as many steps as an id has bits at most, whatever ids a peer
//! chose, and in the logarithm of the rows where the ids count up. The two ways of such a place lie in
//! the word of a slot's metadata a run is noted in, two rows named by `u16`, and the bit in the one
//! byte the slot leaves, so a row takes the bytes any other build's does. A way that leads up, to a row
//! whose bit is no lower than the one it leaves, ends at that row: the one id left to compare. The first
//! row parts nothing and has the whole tree on one side, its other side none: a run of no row, so the
//! count finds it as it finds any table's first.
//!
//! The ids stand in the tree in their order, and the rows are linked in it, the greatest to the least:
//! a walk of the table takes them by their links as it takes any table's, and the row of the least id
//! from a given one on is found in a way down and its next in one step (`RawRows::least_row`). What
//! one sender among many declared is one stretch of that order, its ids having its tag in their high
//! half (`crate::wire_id::sender_entity_id`), so letting go of it all takes what it declared and not
//! what the others did, nor the square of either.
//!
//! No row is moved: one let go of leaves its place in the tree to the row that ended its own way.
//!
//! How many rows a member of a group holds in such a table is kept in the two of its least ids, a
//! byte in each, where the slot of a row no chain holds says whether it is taken: no other row of the
//! table is read for it (`RawRows::held_of`).
//!
//! # Rows kept and rows shared
//!
//! A pool keeps [`OWN_ROWS`] rows for each table its owner counts, and a table takes any past
//! them of the rows all the tables share, while it holds fewer than eight times what is left of
//! those ([`ChainSlots::take`](crate::slot_map::ChainSlots)): what one peer declares past its own
//! takes nothing another peer was kept, and leaves some of the shared rows whatever it declares. In
//! the one table of a group each member is a peer of its own by that rule, so what one declares
//! leaves some to the others, and one alone in the group to those that join later. A pool of a session
//! of one link, whose peer no other comes beside, holds none back, and a build whose pools have one
//! table each has no such count. Tables of several kinds whose rows
//! are laid out alike lie in one pool, whose rows none of them then holds back from the others.
//!
//! # Refusal
//!
//! A push past the table's own bound `N`, or that its pool has no row for, or of a table lent no
//! pool, is refused as a full inline table refuses it, the value handed back. A table counts what
//! it refused exactly as its inline twin does: a keyed table as [`crate::id_map::FixedIdMap`] does
//! ([`crate::id_map::PooledIdMap`]), a sequence not at all, as a [`BoundedVec`] counts nothing. A
//! pool counts what it refused ([`ChainCounts::refused`]).
//!
//! # Memory, one thread, and the lifetime
//!
//! Every row lies in memory an [`Arena`] lent at a session's open; nothing is allocated after it. As
//! the key arena's ([`crate::key_arena`]): a pool is reached through a pointer by one thread at a
//! time, so a [`RowPool`] and every table that holds rows of one are neither `Send` nor `Sync`, and every pool a table is lent lives
//! until the memory the arena was made over is given back ([`Arena::over`]'s contract, which every
//! pointer here rests on).
//!
//! [`RowShape`]: crate::row_pool::RowShape
//! [`Seq`]: crate::row_pool::Seq
//! [`Keyed`]: crate::row_pool::Keyed
//! [`RowPool`]: crate::row_pool::RowPool
//! [`RowSpace`]: crate::row_pool::RowSpace
//! [`PooledRows`]: crate::row_pool::PooledRows
//! [`MAX_POOL_ROWS`]: crate::row_pool::MAX_POOL_ROWS
//! [`PooledRows::lend`]: crate::row_pool::PooledRows::lend
//! [`BoundedVec`]: crate::bounded::BoundedVec
//! [`ChainCounts::refused`]: crate::slot_map::ChainCounts::refused
//! [`Arena`]: crate::bounded::Arena
//! [`Arena::over`]: crate::bounded::Arena::over

use core::fmt;
use core::marker::PhantomData;
use core::mem::{align_of, needs_drop, size_of};
use core::ops::RangeInclusive;
use core::ptr::{self, addr_of, addr_of_mut, NonNull};

use crate::bounded::{Arena, BoundedVec, CapacityFull, LendRefused, SeqsGrow};
use crate::slot_map::{ChainCounts, ChainLinks, ChainSlots, Side};
use crate::thin_call::Accept;
use crate::wire_id::{entity_member, entity_sender, member_ids, MEMBER_SHIFT};

/// The most rows past its run a keyed table walks, in a build that hangs the rows of a larger one in a
/// tree: a walk of this many costs what hanging a row does.
const WALKED_ROWS: u16 = 16;

/// The rows a pool keeps for each table: one past them comes of the rows the tables share
/// ([`ChainSlots::take`]), so no peer that declares much takes what another was kept.
pub const OWN_ROWS: usize = WALKED_ROWS as usize;

/// How many times what is left of the rows a pool's tables share one peer may hold of them in a
/// table: of a pool of one peer asking, eight ninths.
#[cfg(feature = "peer-row-pools")]
const SHARED_WEIGHT: u16 = 8;

/// Whether a peer may hold more rows in one table of this build than a walk is cheap over.
/// The tests hang rows in every build.
const INDEXES: bool = cfg!(test)
    || crate::caps::MAX_REMOTE_DECLS > WALKED_ROWS as usize
    || crate::caps::MAX_PEER_KEYEXPR_ALIASES > WALKED_ROWS as usize;

/// Whether a pool of this build lends its rows to more than one table, of another peer or of another
/// kind of declaration: the one table of a pool has every row of it.
const TABLES_BESIDE: bool = cfg!(any(
    test,
    wz_many_faces,
    feature = "declare-queryable",
    feature = "liveliness-token"
));

/// Whether a peer may hold more rows in one table of this build, keyed or a sequence, than the pool
/// keeps for it, beside another table that is kept its own.
const SHARES: bool =
    TABLES_BESIDE && (INDEXES || crate::caps::MAX_INBOUND_SUB_INTERESTS > OWN_ROWS);

/// The `first` of a table that holds no row. A head names its first row by the row's index plus
/// one, so a table of no rows is all zero bytes.
const NO_ROW: u16 = 0;

/// The most rows a pool holds: a pool is a slot table, whose rows are named by a `u16`, a table's
/// first by its index plus one ([`crate::slot_map::MAX_CHAIN_SLOTS`]).
pub const MAX_POOL_ROWS: usize = crate::slot_map::MAX_CHAIN_SLOTS;

/// How a kind of row is laid out, as values: all the core knows of a kind ([`RowKind::SHAPE`]).
///
/// Made by this module's kinds alone, as a constant of each, whose fields are checked when it is
/// made: a row asks for no more alignment than the metadata before it ends on.
#[derive(Clone, Copy)]
pub struct RowShape {
    /// The bytes of a row: the item's fields, a multiple of the row's alignment. A row's link lies in its slot's metadata, not in the row.
    slot_bytes: usize,
    /// The whole layout in one word (`Self::layout_of`): what a space read as another kind's must
    /// share (`SlotSpace::read`), so a read compares one word.
    #[cfg(feature = "peer-row-pools")]
    layout: usize,
    /// Whether a row starts with its id, a `u64` ([`Keyed`]).
    keyed: bool,
}

/// Drops the item at a row in place ([`RowKind::DROP`]).
///
/// Handed to what drops rows beside their shape and not held in it: a shape that held an address
/// would be written by the loader in a shared library.
type DropRow = unsafe fn(NonNull<u8>);

impl RowShape {
    /// The shape of rows that are a `Row`, whose item needs a drop where `dropped`.
    const fn of<Row>(keyed: bool, #[cfg(feature = "peer-row-pools")] dropped: bool) -> Self {
        assert!(
            align_of::<Row>() <= crate::slot_map::MARK_BYTES,
            "a row asks for more alignment than its slot's metadata ends on"
        );
        Self {
            slot_bytes: size_of::<Row>(),
            #[cfg(feature = "peer-row-pools")]
            layout: Self::layout_of::<Row>(keyed, dropped),
            keyed,
        }
    }

    /// A `Row`'s bytes, its alignment, whether it starts with its id and whether its item is
    /// dropped, each in bits of its own.
    #[cfg(feature = "peer-row-pools")]
    const fn layout_of<Row>(keyed: bool, dropped: bool) -> usize {
        // The alignment, at most an arena's, lies in the bits below the bytes and above the two.
        const ALIGN_SHIFT: u32 = 2;
        const BYTES_SHIFT: u32 = ALIGN_SHIFT + crate::bounded::ARENA_ALIGN.ilog2() + 1;
        assert!(
            size_of::<Row>() <= usize::MAX >> BYTES_SHIFT,
            "a row longer than its layout's word names"
        );
        (size_of::<Row>() << BYTES_SHIFT)
            | (align_of::<Row>() << ALIGN_SHIFT)
            | ((keyed as usize) << 1)
            | (dropped as usize)
    }

    /// The bytes a pool of `rows` rows takes in an arena: its slot table's head and its slots, each
    /// its metadata and its row. `None` past [`MAX_POOL_ROWS`] or the address space.
    const fn pool_bytes(&self, rows: usize) -> Option<usize> {
        if rows > MAX_POOL_ROWS {
            return None;
        }
        ChainSlots::bytes(rows, self.slot_bytes)
    }

    /// The bytes of one row and its metadata: how far apart the rows of a pool of its own lie.
    #[cfg(feature = "peer-row-pools")]
    pub(crate) const fn slot(&self) -> usize {
        crate::slot_map::slot_stride(self.slot_bytes)
    }

    /// The bytes of [`Self::pool_bytes`] past the head: the rows and their metadata, which a pool
    /// whose head its owner lends takes of its arena ([`ChainSlots::lent_at`]).
    #[cfg(feature = "peer-row-pools")]
    pub(crate) const fn row_bytes(&self, rows: usize) -> Option<usize> {
        if rows > MAX_POOL_ROWS {
            return None;
        }
        ChainSlots::column_bytes(rows, self.slot_bytes)
    }
}

/// A pool, as the core reaches it: a slot table of the session's whose rows many tables hold in
/// chains ([`ChainSlots`]), laid out for one shape, the one every caller of a pool passes.
type Pool = ChainSlots;

/// The id the row at `at` starts with.
///
/// # Safety
/// The row at `at` holds an item of a keyed kind, every row of which starts with its id, a `u64`.
#[inline(always)]
unsafe fn id_of(links: ChainLinks, at: u16) -> u64 {
    // SAFETY: the caller's contract; a row starts on its alignment, at least its id's.
    unsafe { links.row(at).cast::<u64>().read() }
}

/// Where the tables of one kind keep their rows, untyped: a pool, or none.
#[derive(Clone, Copy, PartialEq, Eq)]
struct RawSpace(Option<Pool>);

impl RawSpace {
    /// No pool: every table reads it as none, holding nothing in it and refusing.
    const NONE: Self = Self(None);

    /// How many rows there are.
    fn rows(&self) -> usize {
        self.0.map_or(0, Pool::rows)
    }
}

/// Where a row lies in its table's order: its place, and that of the row before it, its own for the
/// first and in a table whose rows hang in a tree, whose links are not read by it.
#[derive(Clone, Copy)]
struct Place {
    at: u16,
    prev: u16,
}

/// The mark ([`ChainLinks::mark`]) of the first row of a table whose rows hang in a tree: no bit parts
/// its ways, of which it has one, and every other mark is past it. A row that hangs in none is marked
/// zero.
const TOP: u8 = 1;

/// The mark of a row whose ways part by the highest bit of an id; one more for each bit after it.
const HIGHEST_BIT: u8 = 2;

/// The mark of a row whose ways part by the highest bit of an id under its sender's tag
/// ([`sender_entity_id`]): a way that no row before it stops leads to one sender's rows alone, where
/// the tag has any.
const FIRST_BIT_OF_ONE_SENDER: u8 = HIGHEST_BIT + (u64::BITS - MEMBER_SHIFT) as u8;

/// Past the mark of every row: a way down that no row stops.
const EVERY_BIT: u8 = u8::MAX;

/// Where a row of an id a tree holds none of hangs in it.
struct Gap {
    /// The id.
    id: u64,
    /// The row it hangs under, and the side.
    under: u16,
    side: Side,
    /// What that side led to, which the row leads to from then on.
    at: u16,
    /// The row's mark: of the highest bit its id and those of the rows that side led to differ in.
    mark: u8,
    /// The side of the row its own id is on, by that bit.
    own: Side,
    /// The row of the next lower id, or of the greatest where none is lower: the one it is linked
    /// after.
    after: u16,
}

/// A way down a tree by the bits of an id ([`RawRows::way`]).
struct Way {
    /// The last row the way passed, and the side it left it by.
    under: u16,
    side: Side,
    /// The row that side leads to, which the way does not pass.
    at: u16,
    /// The row before the last one passed, and the side it was left by: the first row twice where the
    /// way passed no other.
    above: (u16, Side),
    /// The last row the way left by its high side: every id its low side leads to is lower than that of
    /// the way.
    high: Option<u16>,
}

/// One table's rows, untyped: the head every [`PooledRows`] is, two counters and no pointer. The
/// head names its rows by index in a pool its owner reaches once and passes to every operation
/// (`space` below): a table cannot reach its rows without it, and two tables of one owner never
/// carry a copy of where the owner's rows lie.
///
/// Invariant: `first` is the index plus one of the first of the rows the table holds, linked in push
/// order, or [`NO_ROW`] while it holds none; `len` is how many they are; every row the table holds
/// holds an item of the kind of the shape every caller passes it, in the pool every caller passes
/// it: its owner's, the one it took its rows of. A head of all zero bytes is a table of no rows.
///
/// The rows are runs one after another, in their order: the slot of the first row of each notes the
/// run ([`ChainLinks::run`]), how many rows after it each lie one slot past the row before and, in a
/// keyed table, count one id past it. The slot of any other row notes none, but in a table whose rows
/// hang in a tree (the module's "A table of many rows"), where each row's notes the two its ways lead
/// to and is marked, and the rows are linked round in the order of their ids.
struct RawRows {
    /// The first row's index plus one, or [`NO_ROW`].
    first: u16,
    /// How many rows the table holds.
    len: u16,
}

impl RawRows {
    /// A table of no rows.
    const fn new() -> Self {
        Self {
            first: NO_ROW,
            len: 0,
        }
    }

    fn len(&self) -> usize {
        usize::from(self.len)
    }

    fn is_empty(&self) -> bool {
        self.first == NO_ROW
    }

    /// Whether the table, of `bound` rows at most, finds a row of `space` for one more item.
    fn has_room(&self, space: RawSpace, bound: usize) -> bool {
        self.len() < bound
            && space.0.is_some_and(|pool| {
                // SAFETY: the table's owner's pool, and no id is read for one more item of none.
                pool.has_room(unsafe { self.past_kept(pool, None) })
            })
    }

    /// The first row, `None` while the table holds none.
    fn first_row(&self) -> Option<u16> {
        self.first.checked_sub(1)
    }

    /// Make `first` the first row.
    fn set_first_row(&mut self, first: Option<u16>) {
        // Below `MAX_CHAIN_SLOTS`.
        self.first = first.map_or(NO_ROW, |first| first.wrapping_add(1));
    }

    /// A row for one more item in `space`, held by the table from now on, or `None` when the
    /// table holds `bound`, it is lent no pool, or its pool has no row, which the pool counts. A
    /// table that counts what it refused ([`crate::id_map::PooledIdMap`]) counts the `None` itself.
    ///
    /// # Safety
    /// `space` is the table's owner's, and the caller writes an item of the kind `shape`
    /// describes into the row before anything else reaches the table.
    #[inline(never)]
    unsafe fn reserve(
        &mut self,
        space: RawSpace,
        shape: &RowShape,
        bound: usize,
    ) -> Option<NonNull<u8>> {
        let pool = space.0?;
        let (links, first) = (pool.links(), self.first_row());
        // A table whose rows hang in a tree takes one by its id alone (`Self::bind_place`).
        if INDEXES && first.is_some_and(|first| Self::hung(links, first)) {
            return None;
        }
        let end = first.map(|mut head| loop {
            let last = head.wrapping_add(links.run(head));
            match links.next(last) {
                Some(next) => head = next,
                None => break (last, head),
            }
        });
        // SAFETY: the caller's; no id is given.
        let at = unsafe { self.one_more(pool, bound, None) }?;
        Some(self.link_last(pool, end, at, !shape.keyed))
    }

    /// A row taken from `pool` and counted as the table's, linked to none yet, or `None` as
    /// [`Self::reserve`] answers it. `id`: what the row will start with, where the caller knows it.
    ///
    /// # Safety
    /// `pool` is the table's owner's, and an `id` is given of a keyed kind's table alone.
    // Out of line: each way a row is linked takes one by this body.
    #[inline(never)]
    unsafe fn one_more(&mut self, pool: Pool, bound: usize, id: Option<u64>) -> Option<u16> {
        if self.len() >= bound {
            return None;
        }
        // SAFETY: the caller's.
        let at = pool.take(unsafe { self.past_kept(pool, id) })?;
        // The rows held are no more than a pool's, at most `MAX_POOL_ROWS`.
        self.len = self.len.saturating_add(1);
        Some(at)
    }

    /// Link the row at `at`, just taken, after the table's last, `end` that row and the first of its
    /// run, or as the table's first where it holds none: where the row's item lies. `follows`: whether
    /// the row counts on from that run, where its slot does.
    fn link_last(
        &mut self,
        pool: Pool,
        end: Option<(u16, u16)>,
        at: u16,
        follows: bool,
    ) -> NonNull<u8> {
        let links = pool.links();
        match end {
            None => self.set_first_row(Some(at)),
            Some((last, head)) => {
                links.set_next(last, Some(at));
                if follows && at == last.wrapping_add(1) {
                    links.set_run(head, at.wrapping_sub(head));
                }
            }
        }
        links.row(at)
    }

    /// Hang the row at `at` in `gap`, the place of its id in the tree of a table's rows, whose first is
    /// `first`, and count it with those of the member that declared it. The row starts with its id from
    /// then on.
    ///
    /// # Safety
    /// `first` is the first row of a table of a keyed kind whose rows hang in a tree, and `at` one the
    /// table took, which hangs in none and holds the item of the gap's id or none.
    #[cold]
    #[inline(never)]
    unsafe fn hang(links: ChainLinks, first: u16, at: u16, gap: &Gap) {
        // SAFETY: the caller's; a keyed row starts with its id, a `u64`, on its alignment.
        unsafe {
            links.row(at).cast::<u64>().write(gap.id);
            Self::recount(links, first, gap.id, |held| {
                links.set_mark(at, gap.mark);
                links.set_kids(at, gap.own, at, gap.at);
                links.set_kid(gap.under, gap.side, at);
                links.set_next(at, links.next(gap.after));
                links.set_next(gap.after, Some(at));
                (first, held.saturating_add(1))
            });
        }
    }

    /// Have `change` hang a row of `id` in the tree under `first` or take one out of it, and note how
    /// many the member that declared it holds from then on: `change` is handed how many it held, and
    /// answers the tree's first row and the count since. Its answer's first row. Of an id no member of
    /// a group declared nothing is counted, as every row of its table is one peer's.
    ///
    /// # Safety
    /// `first` is the first row of a table of a keyed kind whose rows hang in a tree, as `change` leaves
    /// them, each starting with its id.
    #[inline(always)]
    unsafe fn recount(
        links: ChainLinks,
        first: u16,
        id: u64,
        change: impl FnOnce(u16) -> (u16, u16),
    ) -> u16 {
        let member = entity_member(id);
        // SAFETY: the caller's.
        let held = member.map_or(0, |member| unsafe { Self::hung_of(links, first, member) });
        // Called in one place, so its body is written where it is called.
        let (first, held) = change(held);
        let Some(member) = member else {
            return first;
        };
        // SAFETY: the caller's.
        if let [Some(least), Some(next)] = unsafe { Self::two_least(links, first, member) } {
            let [low, high] = held.to_le_bytes();
            links.set_note(least, low);
            links.set_note(next, high);
        }
        first
    }

    /// The rows of the two least ids of `member` in the tree under `first`, in one way down: fewer where
    /// it holds fewer.
    ///
    /// # Safety
    /// As [`Self::recount`]'s.
    #[inline(never)]
    unsafe fn two_least(links: ChainLinks, first: u16, member: u64) -> [Option<u16>; 2] {
        let from = *member_ids(member).start();
        let way = Self::way(links, first, from, FIRST_BIT_OF_ONE_SENDER);
        let least = Self::outermost(links, way.under, way.at, Side::Low);
        // SAFETY: the caller's; a row of the tree is the table's.
        let holds = |at: &u16| entity_sender(unsafe { id_of(links, *at) }) == member;
        if !holds(&least) {
            return [None, None];
        }
        // The greatest row leads to the least, which is this one where the tree has no other.
        let next = links.next(least).filter(|next| *next != least);
        [Some(least), next.filter(holds)]
    }

    /// How many rows of `member` hang in the tree under `first`, as noted at the two of its least ids.
    ///
    /// # Safety
    /// As [`Self::recount`]'s.
    unsafe fn hung_of(links: ChainLinks, first: u16, member: u64) -> u16 {
        // SAFETY: the caller's.
        match unsafe { Self::two_least(links, first, member) } {
            [Some(least), Some(next)] => u16::from_le_bytes([links.note(least), links.note(next)]),
            [least, _] => u16::from(least.is_some()),
        }
    }

    /// How many of the table's rows `member` of the group the table is of declared: as noted where
    /// they hang in a tree, and a step for each run where they are in none.
    ///
    /// # Safety
    /// The links are those of the table's owner's pool, and the table a keyed kind's.
    unsafe fn held_of(&self, links: ChainLinks, member: u64) -> u16 {
        let Some(mut head) = self.first_row() else {
            return 0;
        };
        if INDEXES && Self::hung(links, head) {
            // SAFETY: the caller's.
            return unsafe { Self::hung_of(links, head, member) };
        }
        let ids = member_ids(member);
        let (from, end) = (*ids.start(), *ids.end());
        let mut held = 0u16;
        loop {
            // SAFETY: the caller's; a row linked after a run's last starts the next.
            let (id, run) = (unsafe { id_of(links, head) }, links.run(head));
            let last = id.saturating_add(u64::from(run)).min(end);
            if let Some(more) = last.checked_sub(id.max(from)) {
                // At most the run, a `u16`.
                held = held.saturating_add((more as u16).saturating_add(1));
            }
            match links.next(head.wrapping_add(run)) {
                Some(next) => head = next,
                None => return held,
            }
        }
    }

    /// The row of `id` to rebind, `true` beside it; or else a row for one more item, `false`
    /// beside it, held by the table from now on and linked after its last; or `None` when `id` is
    /// not held and the table holds `bound`, it is lent no pool, or its pool has no row, which the
    /// pool counts. The runs are walked once for both, a step for each.
    ///
    /// # Safety
    /// `space` is the table's owner's, `shape` a keyed kind's (every row starts with its id, a
    /// `u64`), and the caller writes an item of the kind into a row handed back `false` before
    /// anything else reaches the table.
    // Written into its callers: a session's build binds in the lent space alone, whose entry
    // ([`Self::bind_lent_place`]) is the one call a bind takes.
    #[inline(always)]
    unsafe fn bind_place(
        &mut self,
        space: RawSpace,
        shape: &RowShape,
        bound: usize,
        id: u64,
    ) -> Option<(NonNull<u8>, bool)> {
        debug_assert!(shape.keyed, "an id is read off a keyed row alone");
        let pool = space.0?;
        let links = pool.links();
        let end = match self.first_row() {
            None => None,
            Some(first) if self.in_tree(links, first) => {
                // SAFETY: the caller's; the table's first row, whose rows hang.
                return unsafe { self.bind_hung(pool, first, bound, id) };
            }
            // SAFETY: the caller's; the table's first row, whose rows hang in no tree.
            Some(first) => match unsafe { Self::locate(links, first, id) } {
                Ok((place, _)) => return Some((links.row(place.at), true)),
                Err(end) => Some(end),
            },
        };
        // Whether the id is the next of the last run's, told beside what the walk read of it.
        let follows = end.is_some_and(|(last, head)| {
            let past = u64::from(last.wrapping_sub(head)).wrapping_add(1);
            // SAFETY: the caller's; a row of the table, which starts with its id.
            id == unsafe { id_of(links, head) }.wrapping_add(past)
        });
        // SAFETY: the caller's; the shape is a keyed kind's.
        let at = unsafe { self.one_more(pool, bound, Some(id)) }?;
        Some((self.link_last(pool, end, at, follows), false))
    }

    /// [`Self::bind_place`] in a table whose rows hang in a tree, `first` its first.
    ///
    /// # Safety
    /// As [`Self::bind_place`]'s.
    #[cold]
    #[inline(never)]
    unsafe fn bind_hung(
        &mut self,
        pool: Pool,
        first: u16,
        bound: usize,
        id: u64,
    ) -> Option<(NonNull<u8>, bool)> {
        // SAFETY: the caller's; a row taken hangs in no tree and holds no item.
        unsafe {
            let (at, held) = match Self::gap(pool.links(), first, id) {
                Ok(at) => (at, true),
                Err(gap) => {
                    let at = self.one_more(pool, bound, Some(id))?;
                    Self::hang(pool.links(), first, at, &gap);
                    (at, false)
                }
            };
            Some((pool.links().row(at), held))
        }
    }

    /// The place of `id` in the run that starts with the row at `first`; the run's last row where
    /// `id` is outside it. One row is read: that of `id` is as many slots past the first as
    /// its id is past that row's.
    ///
    /// # Safety
    /// `first` is the first row of a run of a keyed kind's table.
    #[inline(always)]
    unsafe fn in_run(links: ChainLinks, first: u16, id: u64) -> Result<u16, u16> {
        // SAFETY: the caller's contract.
        let (held, run) = (unsafe { id_of(links, first) }, links.run(first));
        let past = id.wrapping_sub(held);
        if past > u64::from(run) {
            return Err(first.wrapping_add(run));
        }
        // At most the run, a `u16`.
        Ok(first.wrapping_add(past as u16))
    }

    /// The first row `which` accepts and where it lies, each row handed to it once, holding its
    /// item.
    #[inline(never)]
    fn find(
        &self,
        space: RawSpace,
        mut which: Accept<'_, NonNull<u8>>,
    ) -> Option<(Place, NonNull<u8>)> {
        let mut walk = RawWalk::over(self, space);
        while let Some((place, row)) = walk.step() {
            if which.call(&row) {
                return Some((place, row));
            }
        }
        None
    }

    /// The place of `id` in the table whose first row is `first`, and the first row of its run beside
    /// it, or else the table's last row and the first of its run, after which a row of it is linked. One
    /// loop of [`Self::in_run`], a step for each run: the first run is not read by a body of its own.
    ///
    /// # Safety
    /// `first` is the first row of a keyed kind's table whose rows hang in no tree, or that of any of its
    /// runs for a find in the runs from there on.
    #[inline(always)]
    unsafe fn locate(links: ChainLinks, first: u16, id: u64) -> Result<(Place, u16), (u16, u16)> {
        // The row before the run's first: itself for the table's first.
        let (mut head, mut before) = (first, first);
        loop {
            // SAFETY: the caller's; a row linked after a run's last starts the next.
            let last = match unsafe { Self::in_run(links, head, id) } {
                Ok(at) => {
                    // In a run the rows' slots follow one another.
                    let prev = if at == head {
                        before
                    } else {
                        at.wrapping_sub(1)
                    };
                    return Ok((Place { at, prev }, head));
                }
                Err(last) => last,
            };
            let Some(next) = links.next(last) else {
                return Err((last, head));
            };
            (before, head) = (last, next);
        }
    }

    /// The row of `id` in the tree under the table's first row.
    ///
    /// # Safety
    /// `first` is the first row of a keyed kind's table whose rows hang in a tree.
    unsafe fn hung_at(links: ChainLinks, first: u16, id: u64) -> Option<u16> {
        let at = Self::way(links, first, id, EVERY_BIT).at;
        // SAFETY: the caller's; a row of the tree is the table's.
        (unsafe { id_of(links, at) } == id).then_some(at)
    }

    /// Where a way down the tree under the table's first row leads by the bits of `id`: to the first row
    /// it is led up to, whose id is the one it may be, or before the first whose mark is no less than
    /// `stop`. No id is read.
    #[inline(never)]
    fn way(links: ChainLinks, first: u16, id: u64, stop: u8) -> Way {
        // The whole tree hangs on the side of the first row that notes no run.
        let top = (first, Side::High);
        let mut way = Way {
            under: first,
            side: Side::High,
            at: Self::led(links, first, Side::High),
            above: top,
            high: None,
        };
        let mut passed = links.mark(first);
        loop {
            #[cfg(test)]
            crate::slot_map::finds::one();
            let mark = links.mark(way.at);
            if mark <= passed || mark >= stop {
                return way;
            }
            passed = mark;
            way.above = (way.under, way.side);
            way.under = way.at;
            way.side = Self::side_of(id, mark);
            if way.side == Side::High {
                way.high = Some(way.under);
            }
            way.at = Self::led(links, way.under, way.side);
        }
    }

    /// The row the one at `at` leads to on `side`: itself where it notes none, which ends a way.
    #[inline(always)]
    fn led(links: ChainLinks, at: u16, side: Side) -> u16 {
        links.kid(at, side).unwrap_or(at)
    }

    /// The side `id` is on of a row marked `mark`, one a bit parts.
    #[inline(always)]
    fn side_of(id: u64, mark: u8) -> Side {
        let lower = u32::from(mark.wrapping_sub(HIGHEST_BIT));
        if (id.wrapping_shl(lower) as i64) < 0 {
            Side::High
        } else {
            Side::Low
        }
    }

    /// The row of the least id the way from the row at `under` to the one at `at` leads to, or of the
    /// greatest, as `side` says.
    fn outermost(links: ChainLinks, mut under: u16, mut at: u16, side: Side) -> u16 {
        while links.mark(at) > links.mark(under) {
            #[cfg(test)]
            crate::slot_map::finds::one();
            (under, at) = (at, Self::led(links, at, side));
        }
        at
    }

    /// The row linked before that of the id `way` was made by: of the next lower id, or of the greatest
    /// where none is lower. `past`: whether that id is past every one `way` leads to, none of which it is
    /// past otherwise.
    // Out of line: a row hung and one let go of are each linked by it.
    #[cold]
    #[inline(never)]
    fn before(links: ChainLinks, first: u16, way: &Way, past: bool) -> u16 {
        let (under, at) = if past {
            (way.under, way.at)
        } else {
            let (under, side) = match way.high {
                Some(high) => (high, Side::Low),
                None => (first, Side::High),
            };
            (under, Self::led(links, under, side))
        };
        Self::outermost(links, under, at, Side::High)
    }

    /// The row of `id` in the tree under the table's first row, or else where one hangs.
    ///
    /// # Safety
    /// As [`Self::hung_at`]'s.
    #[cold]
    #[inline(never)]
    unsafe fn gap(links: ChainLinks, first: u16, id: u64) -> Result<u16, Gap> {
        let at = Self::way(links, first, id, EVERY_BIT).at;
        // SAFETY: the caller's; a row of the tree is the table's.
        let differs = unsafe { id_of(links, at) } ^ id;
        if differs == 0 {
            return Ok(at);
        }
        // Below 64, a `u8`.
        let mark = HIGHEST_BIT.wrapping_add(differs.leading_zeros() as u8);
        // The ids that share with `id` every bit above the one it parts from them by.
        let way = Self::way(links, first, id, mark);
        let own = Self::side_of(id, mark);
        Err(Gap {
            id,
            under: way.under,
            side: way.side,
            at: way.at,
            mark,
            own,
            after: Self::before(links, first, &way, own == Side::High),
        })
    }

    /// The row of `id`: what a received sample whose key a peer named by an id, and every reader of
    /// a peer's table, looks up. An id of the first run is found by counting ([`Self::in_run`]), any
    /// other by a step for each run past it.
    ///
    /// # Safety
    /// `shape` is a keyed kind's: every row starts with its id, a `u64`.
    #[inline(never)]
    unsafe fn row_of_id(&self, space: RawSpace, shape: &RowShape, id: u64) -> Option<NonNull<u8>> {
        debug_assert!(shape.keyed, "an id is read off a keyed row alone");
        let links = space.0?.links();
        let first = self.first_row()?;
        // SAFETY: the caller's; the run's last row is the table's.
        unsafe {
            match Self::in_run(links, first, id) {
                Ok(at) => Some(links.row(at)),
                Err(end) => Self::row_past(links, (first, end), id),
            }
        }
    }

    /// The row of `id` past the table's first run, from its first row to its last.
    ///
    /// # Safety
    /// `run` is the ends of the first run of a keyed kind's table.
    // Out of line, so the lookup of an id of the first run keeps no frame for the walk.
    #[cold]
    #[inline(never)]
    unsafe fn row_past(links: ChainLinks, run: (u16, u16), id: u64) -> Option<NonNull<u8>> {
        let (first, end) = run;
        let at = if INDEXES && Self::hung(links, first) {
            // SAFETY: the caller's.
            unsafe { Self::hung_at(links, first, id) }?
        } else {
            // SAFETY: the caller's; the row linked after a run's last starts the next.
            let (place, _) = unsafe { Self::locate(links, links.next(end)?, id) }.ok()?;
            place.at
        };
        Some(links.row(at))
    }

    /// The row of the least id from `from` to `end` that `which` accepts, each row of such an id handed
    /// to it in their order until one is. A row is found by the way to the first of them, or a step for
    /// each run, and each after it in a tree by its link.
    ///
    /// # Safety
    /// `space` is the table's owner's, and `shape` a keyed kind's.
    #[inline(never)]
    unsafe fn least_row(
        &self,
        space: RawSpace,
        shape: &RowShape,
        (mut from, end): (u64, u64),
        mut which: Accept<'_, NonNull<u8>>,
    ) -> Option<NonNull<u8>> {
        debug_assert!(shape.keyed, "an id is read off a keyed row alone");
        let (links, first) = (space.0?.links(), self.first_row()?);
        let mut hung = if INDEXES && Self::hung(links, first) {
            // SAFETY: the caller's; the table's first row.
            // Looked for by the id before it: a walk asks past the last row it was answered, which its one
            // way finds, and which leads to the next.
            let before = from.checked_sub(1);
            let sought = unsafe { Self::gap(links, first, before.unwrap_or(from)) };
            Some(match (sought, before) {
                (Ok(at), None) => at,
                (Ok(at), Some(_)) => links.next(at)?,
                (Err(gap), _) => links.next(gap.after)?,
            })
        } else {
            None
        };
        loop {
            #[cfg(test)]
            crate::slot_map::finds::one();
            // SAFETY: the caller's; the table's first row, or a row its links lead to.
            let (at, id) = unsafe {
                match hung {
                    Some(at) => (at, id_of(links, at)),
                    None => Self::least_in_runs(links, first, from)?,
                }
            };
            // The least follows the greatest.
            if id < from || id > end {
                return None;
            }
            let row = links.row(at);
            if which.call(&row) {
                return Some(row);
            }
            from = id.checked_add(1)?;
            hung = hung.and_then(|at| links.next(at));
        }
    }

    /// The row of the least id not below `from` and that id, in a table whose rows are runs: a step for
    /// each.
    ///
    /// # Safety
    /// `head` is the first row of a keyed kind's table.
    unsafe fn least_in_runs(links: ChainLinks, mut head: u16, from: u64) -> Option<(u16, u64)> {
        let mut least: Option<(u16, u64)> = None;
        loop {
            // SAFETY: the caller's; a row linked after a run's last starts the next.
            let (held, run) = (unsafe { id_of(links, head) }, links.run(head));
            let id = held.max(from);
            let past = id.wrapping_sub(held);
            if past <= u64::from(run) && least.is_none_or(|(_, least)| id < least) {
                // At most the run, a `u16`.
                least = Some((head.wrapping_add(past as u16), id));
            }
            match links.next(head.wrapping_add(run)) {
                Some(next) => head = next,
                None => return least,
            }
        }
    }

    /// [`Self::least_row`] in the space the session's directory names for `slot` through `keys`, as
    /// [`Self::find_lent_id`] reads it. A table holding no row reads no directory.
    ///
    /// # Safety
    /// As [`Self::least_row`]'s, and `keys` and `slot` name the space this table's rows lie in.
    #[inline(never)]
    unsafe fn least_lent_row(
        &self,
        keys: &crate::key_arena::LentKeys,
        slot: PeerSlot,
        shape: &RowShape,
        ids: (u64, u64),
        which: Accept<'_, NonNull<u8>>,
    ) -> Option<NonNull<u8>> {
        if self.is_empty() {
            return None;
        }
        let space = lent_raw_space(keys, slot, shape);
        // SAFETY: the caller's.
        unsafe { self.least_row(space, shape, ids, which) }
    }

    /// The row of `id` in the space the session's directory names for `slot` through `keys`, its
    /// owner's handle: the read of the space (`lent_raw_space`) and [`Self::row_of_id`] in one
    /// body, so a read of one id through a peer's table is one call where it is made, not the two
    /// and the lent table's fields between them. A table holding no row reads no directory.
    ///
    /// # Safety
    /// As [`Self::row_of_id`]'s, and `keys` and `slot` name the space this table's rows lie in.
    #[inline(never)]
    unsafe fn find_lent_id(
        &self,
        keys: &crate::key_arena::LentKeys,
        slot: PeerSlot,
        shape: &RowShape,
        id: u64,
    ) -> Option<NonNull<u8>> {
        if self.is_empty() {
            return None;
        }
        let space = lent_raw_space(keys, slot, shape);
        // SAFETY: the caller's.
        unsafe { self.row_of_id(space, shape, id) }
    }

    /// [`Self::bind_place`] in the space the session's directory names for `slot` through `keys`:
    /// the read of the space and the bind's walk in one body, so a bind through a peer's table is
    /// one call where it is made, with no space handed back to it between two.
    ///
    /// # Safety
    /// As [`Self::bind_place`]'s, and `keys` and `slot` name the space this table's rows lie in.
    #[inline(never)]
    unsafe fn bind_lent_place(
        &mut self,
        keys: &crate::key_arena::LentKeys,
        slot: PeerSlot,
        shape: &RowShape,
        bound: usize,
        id: u64,
    ) -> Option<(NonNull<u8>, bool)> {
        let space = lent_raw_space(keys, slot, shape);
        // SAFETY: the caller's.
        unsafe { self.bind_place(space, shape, bound, id) }
    }

    /// [`Self::take_id`] in the space the session's directory names for `slot` through `keys`: the
    /// read of the space, the find and the unlink in one body, so an unbind through a peer's table is
    /// one call where it is made. A table holding no row reads no directory.
    ///
    /// # Safety
    /// As [`Self::take_id`]'s, and `keys` and `slot` name the space this table's rows lie in.
    #[inline(never)]
    unsafe fn take_lent_id(
        &mut self,
        keys: &crate::key_arena::LentKeys,
        slot: PeerSlot,
        shape: &RowShape,
        id: u64,
    ) -> Option<NonNull<u8>> {
        if self.is_empty() {
            return None;
        }
        let space = lent_raw_space(keys, slot, shape);
        // SAFETY: the caller's.
        unsafe { self.take_id_in(space, shape, id) }
    }

    /// [`Self::take_id`] in a space its caller reached.
    ///
    /// # Safety
    /// As [`Self::take_id`]'s.
    unsafe fn take_id_in(
        &mut self,
        space: RawSpace,
        shape: &RowShape,
        id: u64,
    ) -> Option<NonNull<u8>> {
        // SAFETY: the caller's.
        unsafe { self.take_id(space, shape, id) }
    }

    /// Take the row of `id` out of the table and give it back to its pool: where its item lies, which
    /// is the caller's from then on, or `None` where the table holds no `id`. The find and the unlink
    /// read the table's first row once for both.
    ///
    /// # Safety
    /// `space` is the table's owner's and `shape` a keyed kind's. The caller reads the item out,
    /// once, before a row is taken of the pool again: a row given back is not written until then.
    #[inline(always)]
    unsafe fn take_id(
        &mut self,
        space: RawSpace,
        shape: &RowShape,
        id: u64,
    ) -> Option<NonNull<u8>> {
        debug_assert!(shape.keyed, "an id is read off a keyed row alone");
        let (links, first) = (space.0?.links(), self.first_row()?);
        let (place, head) = if INDEXES && Self::hung(links, first) {
            // SAFETY: the caller's; the table's first row, whose rows hang.
            let at = unsafe { Self::hung_at(links, first, id) }?;
            (Place { at, prev: at }, at)
        } else {
            // SAFETY: the caller's; the table's first row, whose rows hang in no tree.
            unsafe { Self::locate(links, first, id) }.ok()?
        };
        // SAFETY: the caller's: the place is one of this table's, and its item is the caller's, read
        // before the slot is taken again.
        unsafe {
            self.detach(space, place, Some(head), None);
            self.hang_where_many(space, shape);
        }
        Some(links.row(place.at))
    }

    /// Give back the row at `place`, whose item was moved out, the rest hung where many are left
    /// ([`Self::hang_where_many`]).
    ///
    /// # Safety
    /// As [`Self::detach`]'s.
    #[inline(always)]
    unsafe fn let_go(&mut self, space: RawSpace, shape: &RowShape, place: Place) {
        // SAFETY: the caller's.
        unsafe {
            self.detach(space, place, None, None);
            self.hang_where_many(space, shape);
        }
    }

    /// Hang the rows past the run in a tree where more of them are left there than a walk is cheap
    /// over ([`Self::hang_past_run`]).
    ///
    /// # Safety
    /// `space` is the table's owner's.
    #[inline(always)]
    unsafe fn hang_where_many(&mut self, space: RawSpace, shape: &RowShape) {
        if INDEXES && self.len > WALKED_ROWS && shape.keyed {
            if let (Some(pool), Some(first)) = (space.0, self.first_row()) {
                self.in_tree(pool.links(), first);
            }
        }
    }

    /// How many the peer that declares the next row holds of the rows its pool's tables share, where
    /// that row is one of them: `None` while the table holds fewer than the pool keeps for it. `next`:
    /// the row's id, where the table's rows are keyed. Every row of the table is one peer's but where a
    /// member of a group declares the next.
    ///
    /// # Safety
    /// `pool` is the table's owner's, and an id is given of a keyed kind's table alone.
    #[inline(always)]
    unsafe fn past_kept(&self, pool: Pool, next: Option<u64>) -> Option<u16> {
        if !SHARES {
            return None;
        }
        let past = self.len.checked_sub(WALKED_ROWS)?;
        // A member holds no more than its table: one is lent what its table is.
        if pool.has_room(Some(past)) {
            return Some(past);
        }
        // SAFETY: the caller's.
        Some(unsafe { self.past_of_one(pool, next) })
    }

    /// What [`Self::past_kept`] answers of a table refused one more for all it holds.
    ///
    /// # Safety
    /// As [`Self::past_kept`]'s.
    #[cold]
    #[inline(never)]
    unsafe fn past_of_one(&self, pool: Pool, next: Option<u64>) -> u16 {
        let held = match next.and_then(entity_member) {
            // SAFETY: the caller's.
            Some(member) => unsafe { self.held_of(pool.links(), member) },
            None => self.len,
        };
        held.saturating_sub(WALKED_ROWS)
    }

    /// Whether a row the table gives back is one of those its pool's tables share: it holds more
    /// than the pool keeps for it.
    #[inline(always)]
    fn takes_shared(&self) -> bool {
        SHARES && self.len() > OWN_ROWS
    }

    /// Take the item at `place` out of the table and give its row back, the rest where they lie and
    /// their order kept. With `drop`, the kind's, the item taken out is dropped here; a drop that panics
    /// leaks the row rather than dropping it twice. The one body a row leaves a table by, whether its id
    /// or a walk found it.
    ///
    /// # Safety
    /// `place` is a place of a walk over this table in `space`, `head` the first row of the run it lies
    /// in, where the caller knows it, and `drop` the kind's ([`RowKind::DROP`]). Without `drop` its
    /// item needs none, was moved out, or is read out before the pool's next take: the row starts with
    /// its id still where the kind is keyed.
    #[inline(never)]
    unsafe fn detach(
        &mut self,
        space: RawSpace,
        place: Place,
        head: Option<u16>,
        drop: Option<DropRow>,
    ) {
        // The place is one of this table's, which holds a row then.
        let (Some(pool), Some(first)) = (space.0, self.first_row()) else {
            return;
        };
        let shared = self.takes_shared();
        // SAFETY: the caller's; `first` is the table's first row.
        unsafe { self.unlink(pool.links(), first, place, head) };
        if let Some(drop) = drop {
            // SAFETY: the row holds an item of the kind `drop` was made for, dropped once; no
            // table links to it any more, and it goes back after, so a drop that panics leaks the
            // row.
            unsafe { drop(pool.links().row(place.at)) };
        }
        // SAFETY: the row is held, holds no item now, and no table links to it.
        unsafe { pool.release(place.at, shared) };
    }

    /// Unlink the row at `place` from the table, held still: no row links to it from then on, and none
    /// is moved.
    ///
    /// # Safety
    /// As [`Self::detach`]'s, `first` the table's first row.
    #[inline(always)]
    unsafe fn unlink(&mut self, links: ChainLinks, first: u16, place: Place, head: Option<u16>) {
        let at = place.at;
        if self.len <= 1 {
            // The row alone, as a peer's one declaration is: neither what follows it nor its run is
            // read.
            *self = Self::new();
            return;
        }
        self.len = self.len.wrapping_sub(1);
        if INDEXES && Self::hung(links, first) {
            // SAFETY: the caller's; a table whose rows hang is of a keyed kind.
            let first = unsafe { Self::unhang(links, first, at) };
            self.set_first_row(Some(first));
            if self.len == 1 {
                // A row alone hangs in no tree.
                links.set_mark(first, 0);
                links.set_run(first, 0);
                links.set_next(first, None);
            }
            return;
        }
        let head = head.unwrap_or_else(|| Self::head_of(links, first, at));
        let run = links.run(head);
        let next = links.next(at);
        if at == first {
            self.set_first_row(next);
        } else {
            links.set_next(place.prev, next);
        }
        // The run ends before the row, and those of it after the row are a run of their own.
        let past = at.wrapping_sub(head);
        if past != 0 {
            links.set_run(head, past.wrapping_sub(1));
        }
        if past < run {
            links.set_run(at.wrapping_add(1), run.wrapping_sub(past).wrapping_sub(1));
        }
    }

    /// The first row of the run the row at `at` lies in, for a row a walk found: a step for each run
    /// before it. `first` is the first row of a table whose rows hang in no tree, and `at` one of them.
    fn head_of(links: ChainLinks, first: u16, at: u16) -> u16 {
        let mut head = first;
        loop {
            let run = links.run(head);
            if at.wrapping_sub(head) <= run {
                return head;
            }
            match links.next(head.wrapping_add(run)) {
                Some(next) => head = next,
                // The row is one of the table's, so a run before this one held it.
                None => return at,
            }
        }
    }

    /// [`Self::unlink`] of the row at `at` in a table of more than one whose rows hang in a tree, and the
    /// table's first row from then on. The row that led the way back up to it parts no ids any more, the
    /// one it told apart from the others being gone, so what its other side led to hangs where it did
    /// and it stands where the one that goes did, noting what that one noted.
    ///
    /// # Safety
    /// `first` and `at` are rows of one table of a keyed kind, `first` its first and `at` starting with its
    /// id still.
    #[cold]
    #[inline(never)]
    unsafe fn unhang(links: ChainLinks, first: u16, at: u16) -> u16 {
        // SAFETY: the caller's.
        let id = unsafe { id_of(links, at) };
        let unlinked = |held: u16| {
            let held = held.saturating_sub(1);
            let way = Self::way(links, first, id, EVERY_BIT);
            debug_assert!(way.at == at, "an id's way ends at its row");
            links.set_next(Self::before(links, first, &way, false), links.next(at));
            let stands = way.under;
            let (above, side) = way.above;
            links.set_kid(above, side, Self::led(links, stands, way.side.other()));
            if stands == at {
                return (first, held);
            }
            if at != first {
                let to = Self::way(links, first, id, links.mark(at));
                links.set_kid(to.under, to.side, stands);
            }
            links.note_as(stands, at);
            (if at == first { stands } else { first }, held)
        };
        // SAFETY: the caller's; more than one row hangs there, so one is left.
        unsafe { Self::recount(links, first, id, unlinked) }
    }

    /// Whether the row at `at`, one of a table, hangs in a tree, as every row of its table does then.
    fn hung(links: ChainLinks, at: u16) -> bool {
        links.mark(at) != 0
    }

    /// Whether the rows of a keyed kind's table, `first` its first, hang in a tree: from now on where
    /// more of them lie past its run than a walk is cheap over ([`Self::hang_past_run`]).
    #[inline(always)]
    fn in_tree(&self, links: ChainLinks, first: u16) -> bool {
        INDEXES
            && (Self::hung(links, first)
                || (self.len > WALKED_ROWS && self.hang_past_run(links, first)))
    }

    /// Hang the rows of a keyed kind's table, `first` its first and hung in no tree, in one where more
    /// than [`WALKED_ROWS`] lie past its run: whether they hang from now on.
    #[cold]
    #[inline(never)]
    fn hang_past_run(&self, links: ChainLinks, first: u16) -> bool {
        // Those of the run, and the first row.
        let counted = links.run(first).wrapping_add(1);
        if self.len.saturating_sub(counted) <= WALKED_ROWS {
            return false;
        }
        let mut rest = links.next(first);
        // The first row alone: its way leads to it, and it follows itself.
        links.set_run(first, 0);
        links.set_kid(first, Side::High, first);
        links.set_mark(first, TOP);
        links.set_next(first, Some(first));
        while let Some(at) = rest {
            rest = links.next(at);
            // SAFETY: the row is one of a keyed kind's table, whose ids are each held once, so none
            // of those hung by now is found.
            unsafe {
                if let Err(gap) = Self::gap(links, first, id_of(links, at)) {
                    Self::hang(links, first, at, &gap);
                }
            }
        }
        true
    }

    /// Keep only the rows `keep` accepts, in order, each row handed to it once holding its item;
    /// each other row's item is dropped and the row given back.
    ///
    /// # Safety
    /// `space` is the table's owner's, and `drop` the kind's ([`RowKind::DROP`]).
    #[inline(never)]
    unsafe fn retain(
        &mut self,
        space: RawSpace,
        shape: &RowShape,
        drop: Option<DropRow>,
        mut keep: Accept<'_, NonNull<u8>>,
    ) {
        let mut walk = RawWalk::over(self, space);
        while let Some((place, row)) = walk.step() {
            if !keep.call(&row) {
                // SAFETY: the place is one of this walk, its row holding an item.
                unsafe { self.detach(space, place, None, drop) };
                // The row after it follows the one before it now, or is the first.
                walk.prev = if place.prev == place.at {
                    walk.next.wrapping_sub(1)
                } else {
                    place.prev
                };
            }
        }
        // SAFETY: the caller's.
        unsafe { self.hang_where_many(space, shape) };
    }

    /// Give every row back, each item dropped: the table is of no row from the start, so no row is
    /// unlinked from those after it, and each is given back once the next is known. A drop that panics
    /// leaks the rows after it rather than dropping one twice. A table lent no space keeps its rows.
    ///
    /// # Safety
    /// `space` is the table's owner's, and `drop` the kind's ([`RowKind::DROP`]).
    #[inline(never)]
    unsafe fn clear(&mut self, space: RawSpace, drop: Option<DropRow>) {
        let (Some(pool), Some(mut at)) = (space.0, self.first_row()) else {
            return;
        };
        let links = pool.links();
        // The rows left to give back: the table names none of them while a drop runs.
        let mut left = core::mem::replace(self, Self::new());
        loop {
            // Nothing is read past the last row, whose link may name one of another table.
            let next = if left.len > 1 { links.next(at) } else { None };
            let shared = left.takes_shared();
            if let Some(drop) = drop {
                // SAFETY: the row holds an item of the kind `drop` was made for, dropped once: the
                // table names no row while it runs.
                unsafe { drop(links.row(at)) };
            }
            // SAFETY: the row is held, holds no item now, and no row of a table links to it.
            unsafe { pool.release(at, shared) };
            let Some(next) = next else {
                return;
            };
            left.len = left.len.wrapping_sub(1);
            at = next;
        }
    }
}

/// A kind of row: the layout of its rows, which the core reaches as values ([`Self::SHAPE`]), and
/// how an item is written into a row, read out of it and lent from it, which the typed tables
/// reach through it.
///
/// # Safety
///
/// [`Self::SHAPE`] states the kind's rows as they are: a row is `slot_bytes` long; a keyed kind's
/// rows start with their id, a `u64`. [`Self::DROP`] drops an item where it lies, and is `None` only
/// where an item needs no drop. A row's link lies in
/// its slot's metadata, apart from the row. A kind is made by this module alone: [`RowShape`] has no
/// constructor outside it.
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

    /// Drops the item at a row of the kind in place; `None` when the item needs no drop.
    const DROP: Option<unsafe fn(NonNull<u8>)>;

    /// Write `item` into the row at `row`.
    ///
    /// # Safety
    /// `row` is a row of the kind that holds no item.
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

// SAFETY: a row is the value; the methods reach the value alone.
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

    const SHAPE: &'static RowShape = &RowShape::of::<T>(
        false,
        #[cfg(feature = "peer-row-pools")]
        needs_drop::<T>(),
    );

    const DROP: Option<DropRow> = if needs_drop::<T>() {
        Some(drop_as::<T>)
    } else {
        None
    };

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

/// A row of [`Keyed`]: the id, then the value.
#[repr(C)]
struct KeyedSlot<V> {
    id: u64,
    value: V,
}

/// Drop the value of the keyed row at `row` in place.
///
/// # Safety
/// `row` is a keyed row that holds an item, whose value nothing reaches after.
unsafe fn drop_value<V>(row: NonNull<u8>) {
    // SAFETY: the caller's contract; the value lies where `KeyedSlot` puts it.
    unsafe { ptr::drop_in_place(addr_of_mut!((*row.cast::<KeyedSlot<V>>().as_ptr()).value)) }
}

impl<V> Keyed<V> {
    /// Where the value lies in a row.
    #[cfg(wz_token_lists)]
    pub(crate) const VALUE_AT: usize = core::mem::offset_of!(KeyedSlot<V>, value);
}

// SAFETY: a row is `repr(C)`, the id first and the value after it; the methods reach the two
// fields alone.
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

    const SHAPE: &'static RowShape = &RowShape::of::<KeyedSlot<V>>(
        true,
        #[cfg(feature = "peer-row-pools")]
        needs_drop::<V>(),
    );

    const DROP: Option<DropRow> = if needs_drop::<V>() {
        Some(drop_value::<V>)
    } else {
        None
    };

    #[inline]
    unsafe fn put(row: NonNull<u8>, (id, value): (u64, V)) {
        let row = row.cast::<KeyedSlot<V>>().as_ptr();
        // SAFETY: the caller's contract: the row holds no item; each field is written once.
        unsafe {
            addr_of_mut!((*row).id).write(id);
            addr_of_mut!((*row).value).write(value);
        }
    }

    #[inline]
    unsafe fn take(row: NonNull<u8>) -> (u64, V) {
        let row = row.cast::<KeyedSlot<V>>().as_ptr();
        // SAFETY: the caller's contract: the row holds an item, read out once.
        unsafe { (addr_of!((*row).id).read(), addr_of!((*row).value).read()) }
    }

    #[inline]
    unsafe fn get<'a>(row: NonNull<u8>) -> (u64, &'a V)
    where
        Self: 'a,
    {
        let row = row.cast::<KeyedSlot<V>>().as_ptr();
        // SAFETY: the caller's contract: the item is there and not written for `'a`.
        unsafe { (addr_of!((*row).id).read(), &*addr_of!((*row).value)) }
    }

    #[inline]
    unsafe fn get_mut<'a>(row: NonNull<u8>) -> (u64, &'a mut V)
    where
        Self: 'a,
    {
        let row = row.cast::<KeyedSlot<V>>().as_ptr();
        // SAFETY: the caller's contract: the item is there and reached by nothing else.
        unsafe { (addr_of!((*row).id).read(), &mut *addr_of_mut!((*row).value)) }
    }
}

/// A pool of rows of one kind the tables of a session's faces share, lent from its arena
/// ([`Arena::lend_pool`]). A handle: copies name the same rows, and every table takes rows of it
/// through its space ([`Self::space`]).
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
    /// A pool of `rows` rows, its head written at `head` and its rows lent from `arena`. Refused
    /// past what `arena` has left or past [`MAX_POOL_ROWS`].
    ///
    /// # Safety
    ///
    /// As [`ChainSlots::lent_at`]'s: `head` is a chain table's head's bytes, aligned to
    /// [`ARENA_ALIGN`], lent to nothing else and alive as long as `arena`'s memory.
    #[inline]
    pub(crate) unsafe fn lent_at(
        head: NonNull<u8>,
        arena: &mut Arena,
        rows: usize,
    ) -> Result<Self, LendRefused> {
        Ok(Self {
            // SAFETY: the caller's.
            pool: unsafe { Pool::lent_at(head, arena, rows, K::SHAPE.slot_bytes) }?,
            _kind: PhantomData,
        })
    }

    /// Where the tables take rows of this pool: any number of tables may.
    #[inline]
    pub fn space(&self) -> RowSpace<K> {
        RowSpace::of(RawSpace(Some(self.pool)))
    }

    /// How many rows there are.
    pub fn rows(&self) -> usize {
        self.pool.rows()
    }

    /// What the pool holds now.
    pub fn counts(&self) -> ChainCounts {
        self.pool.counts()
    }
}

impl<K: RowKind> fmt::Debug for RowPool<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RowPool")
            .field("counts", &self.counts())
            .finish()
    }
}

/// Where tables keep their rows, as their owner reaches it and lends it to each operation on them
/// ([`PooledRows::lend`]): a pool the tables of every face share, or none.
pub struct RowSpace<K: RowKind> {
    raw: RawSpace,
    _kind: PhantomData<*const K>,
}

impl<K: RowKind> RowSpace<K> {
    /// No space: a table lent it holds nothing and refuses every item. What an owner that was lent
    /// no rows of a kind lends its tables of that kind.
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

    /// The bytes one row takes: its item's fields and its link.
    pub const fn slot_bytes() -> usize {
        K::SHAPE.slot_bytes
    }

    /// The bytes a pool of `rows` rows takes in an [`Arena`]: its state and its rows. `None` past
    /// [`MAX_POOL_ROWS`] or the address space.
    pub const fn pool_bytes(rows: usize) -> Option<usize> {
        K::SHAPE.pool_bytes(rows)
    }

    /// The bytes of [`Self::pool_bytes`] past the pool's head. `None` as there.
    #[cfg(feature = "peer-row-pools")]
    pub(crate) const fn row_bytes(rows: usize) -> Option<usize> {
        K::SHAPE.row_bytes(rows)
    }

    /// The item of the row at the place `at`, whichever table holds it; none without a pool.
    ///
    /// # Safety
    /// The row at `at` holds an item, which nothing writes or takes out for `'a`.
    #[cfg(wz_token_lists)]
    pub(crate) unsafe fn at<'a>(&self, at: u16) -> Option<K::Ref<'a>>
    where
        K: 'a,
    {
        let row = self.raw.0?.links().row(at);
        // SAFETY: the caller's; the space was made for the kind's shape.
        Some(unsafe { K::get(row) })
    }

    /// How many rows there are: the pool's, or none.
    pub fn rows(&self) -> usize {
        self.raw.rows()
    }

    /// What the pool holds now; nothing for no space.
    pub fn counts(&self) -> ChainCounts {
        self.raw.0.map(|pool| pool.counts()).unwrap_or_default()
    }
}

impl<K: RowKind> fmt::Debug for RowSpace<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RowSpace")
            .field("rows", &self.rows())
            .finish()
    }
}

/// One table of a kind of row: at most `N` rows, in the order they were pushed, in a pool the
/// session's faces share. The table is a head, two counters and no pointer: its owner reaches the
/// pool its rows lie in ([`RowSpace`]) and lends the table that space for each operation
/// ([`Self::lend`]), so the table cannot reach its rows without it. Made by [`Self::new`] or
/// `Default`, or of all zero bytes, it holds no row and takes rows of the pool it is lent.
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
    /// A table of no rows. `const`, as an inline table's constructor is.
    pub const fn new() -> Self {
        Self {
            raw: RawRows::new(),
            _items: PhantomData,
        }
    }

    /// The most rows the table holds: the bound of one table, whatever its pool has left.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// How many rows the table holds.
    pub fn len(&self) -> usize {
        self.raw.len()
    }

    /// Whether the table holds no row.
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    /// The rows, in the order they were pushed, the table lent the space `keys` names for `slot`
    /// for this walk alone: what [`LentRowsRef::iter`] of the table lent that space hands out, its
    /// start one call.
    ///
    /// # Safety
    /// `keys` is the handle of the owner that holds this table, and `slot` the one its rows lie
    /// in, as [`Self::lend`]'s space is.
    #[inline]
    pub(crate) unsafe fn iter_lent<'a>(
        &'a self,
        keys: &crate::key_arena::LentKeys,
        slot: PeerSlot,
    ) -> Rows<'a, K> {
        Rows {
            walk: RawWalk::over_lent(&self.raw, keys, slot, K::SHAPE),
            _kind: PhantomData,
        }
    }

    /// The table with its rows, to write: `space` lent to it for as long as the borrow.
    ///
    /// # Safety
    /// `space` is the pool this table's rows lie in, its owner's, or no space while it holds none:
    /// the owner lends each of its tables the one pool of its kind.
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

impl<V, const N: usize> PooledRows<Keyed<V>, N> {
    /// The value of `id`, the table lent the space `keys` names for `slot` for this read alone:
    /// what [`LentRowsRef::get_id`] of the table lent that space answers, in one call.
    ///
    /// # Safety
    /// `keys` is the handle of the owner that holds this table, and `slot` the one its rows lie
    /// in, as [`Self::lend`]'s space is.
    #[inline]
    pub(crate) unsafe fn get_lent_id<'a>(
        &'a self,
        keys: &crate::key_arena::LentKeys,
        slot: PeerSlot,
        id: u64,
    ) -> Option<&'a V> {
        // SAFETY: the caller's contract; the shape is a keyed kind's.
        let row = unsafe {
            self.raw
                .find_lent_id(keys, slot, <Keyed<V> as RowKind>::SHAPE, id)
        }?;
        // SAFETY: the row is one the table holds, holding an item, and the table is borrowed for
        // `'a`, so the row is not written or given back meanwhile.
        Some(unsafe { <Keyed<V> as RowKind>::get(row) }.1)
    }

    /// The value of the least id of `ids` whose value `which` accepts, beside it, as
    /// [`LentRows::least_id`] of the table lent the space `keys` names for `slot` answers, in one
    /// call.
    ///
    /// # Safety
    /// As [`Self::get_lent_id`]'s.
    #[inline]
    pub(crate) unsafe fn least_lent_id<'a>(
        &'a self,
        keys: &crate::key_arena::LentKeys,
        slot: PeerSlot,
        ids: RangeInclusive<u64>,
        mut which: impl FnMut(&V) -> bool,
    ) -> Option<(u64, &'a V)> {
        // SAFETY: the caller's contract; the shape is a keyed kind's.
        let row = unsafe {
            self.raw.least_lent_row(
                keys,
                slot,
                <Keyed<V> as RowKind>::SHAPE,
                ids.into_inner(),
                Accept::new(&mut |row: &NonNull<u8>| which(<Keyed<V> as RowKind>::get(*row).1)),
            )
        }?;
        // SAFETY: as `get_lent_id`'s.
        Some(unsafe { <Keyed<V> as RowKind>::get(row) })
    }

    /// Bind `id` to `value` as [`LentRows::bind_within`] of the table lent the space `keys`
    /// names for `slot` binds it, in one call, or, where `keep` asks and `id` is held, keep
    /// what it holds. Answers what the bind left over, the value `id` held or `value` kept out,
    /// beside the row `id` is then bound to, which the walk reached.
    ///
    /// # Safety
    /// As [`Self::get_lent_id`]'s.
    #[inline]
    pub(crate) unsafe fn bind_lent_id<'a>(
        &'a mut self,
        keys: &crate::key_arena::LentKeys,
        slot: PeerSlot,
        id: u64,
        value: V,
        bound: usize,
        keep: bool,
    ) -> Result<(Option<V>, &'a V), CapacityFull<V>> {
        // SAFETY: the caller's contract; the shape is a keyed kind's.
        let found = unsafe {
            self.raw
                .bind_lent_place(keys, slot, <Keyed<V> as RowKind>::SHAPE, bound.min(N), id)
        };
        let (left, row) = match found {
            Some((row, true)) if keep => (Some(value), row),
            // SAFETY: what the bind's walk handed back over this table, borrowed mutably.
            found => unsafe { bound_in(found, id, value) }?,
        };
        // SAFETY: a row the table holds, holding an item, borrowed with the table for `'a`, so it
        // is not written or given back meanwhile.
        Ok((left, unsafe { <Keyed<V> as RowKind>::get(row) }.1))
    }

    /// Take the row of `id` out of the table lent the space `keys` names for `slot` and hand
    /// back its value, as [`LentRows::remove_id`] of that table does, in one call.
    ///
    /// # Safety
    /// As [`Self::get_lent_id`]'s.
    #[inline]
    pub(crate) unsafe fn remove_lent_id(
        &mut self,
        keys: &crate::key_arena::LentKeys,
        slot: PeerSlot,
        id: u64,
    ) -> Option<V> {
        // SAFETY: the caller's contract; the shape is a keyed kind's.
        let row = unsafe {
            self.raw
                .take_lent_id(keys, slot, <Keyed<V> as RowKind>::SHAPE, id)
        }?;
        // SAFETY: the item of a row taken out, read once and before any row is taken again.
        Some(unsafe { <Keyed<V> as RowKind>::take(row) }.1)
    }
}

/// What a keyed bind's walk handed back, made the bind's answer: the value `id` held, replaced by
/// `value` in its row; `value` written into a row just taken; or `value` back. Beside the first
/// two, the row `id` is now bound in.
///
/// # Safety
/// `found` is what [`RawRows::bind_place`] of a table of `Keyed<V>` rows handed back, the
/// table borrowed mutably meanwhile.
#[inline]
unsafe fn bound_in<V>(
    found: Option<(NonNull<u8>, bool)>,
    id: u64,
    value: V,
) -> Result<(Option<V>, NonNull<u8>), CapacityFull<V>> {
    match found {
        // SAFETY: a row the table holds, holding an item, borrowed mutably with the table.
        Some((row, true)) => Ok((
            Some(core::mem::replace(
                unsafe { <Keyed<V> as RowKind>::get_mut(row) }.1,
                value,
            )),
            row,
        )),
        Some((row, false)) => {
            // SAFETY: a row just taken holds no item; it is written once.
            unsafe { <Keyed<V> as RowKind>::put(row, (id, value)) };
            Ok((None, row))
        }
        None => Err(CapacityFull(value)),
    }
}

impl<K: RowKind, const N: usize> Default for PooledRows<K, N> {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: two `u16`s and a marker: at all zero bytes the head is `NO_ROW` and a count of none, a
// table holding no row. It holds nothing to drop.
unsafe impl<K: RowKind, const N: usize> crate::bounded::ZeroEmpty for PooledRows<K, N> {}

impl<K: RowKind, const N: usize> fmt::Debug for PooledRows<K, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PooledRows")
            .field("len", &self.raw.len())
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
        self.raw.is_empty()
    }

    /// Append `item`, or hand it back: the table holds `N` rows, it was lent no pool,
    /// or its pool has no row left, which the pool counts.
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
            walk: RawWalk::over(self.raw, self.space),
            _kind: PhantomData,
        }
    }

    /// The rows, to write, in the order they were pushed.
    #[inline]
    pub fn iter_mut(&mut self) -> RowsMut<'_, K> {
        RowsMut {
            walk: RawWalk::over(self.raw, self.space),
            _kind: PhantomData,
        }
    }

    /// Give every row back, each item dropped: one step for each row the table holds.
    #[inline]
    pub fn clear(&mut self) {
        // SAFETY: the space is the table's (`PooledRows::lend`'s contract).
        unsafe { self.raw.clear(self.space, K::DROP) };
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
            self.raw.let_go(self.space, K::SHAPE, place);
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
        let mut keep_row = |row: &NonNull<u8>| {
            // SAFETY: the core hands each row the table holds once, holding its value, which
            // nothing else reaches during the call.
            keep(unsafe { <Seq<T> as RowKind>::get(*row) })
        };
        // SAFETY: the space is the table's (`PooledRows::lend`'s contract).
        unsafe {
            self.raw.retain(
                self.space,
                <Seq<T> as RowKind>::SHAPE,
                <Seq<T> as RowKind>::DROP,
                Accept::new(&mut keep_row),
            );
        }
    }

    /// Take the first value `which` accepts out of the table, its row given back.
    #[inline]
    pub fn remove_first<F: FnMut(&T) -> bool>(&mut self, mut which: F) -> Option<T> {
        let mut takes = |row: &NonNull<u8>| {
            // SAFETY: as `retain`'s.
            which(unsafe { <Seq<T> as RowKind>::get(*row) })
        };
        let (place, row) = self.raw.find(self.space, Accept::new(&mut takes))?;
        // SAFETY: the place and its row were found by a walk over this table.
        Some(unsafe { self.take_at(place, row) })
    }
}

impl<V, const N: usize> LentRows<'_, Keyed<V>, N> {
    /// The value of `id`.
    #[inline]
    pub fn get_id(&self, id: u64) -> Option<&V> {
        // SAFETY: the shape is a keyed kind's.
        let row = unsafe {
            self.raw
                .row_of_id(self.space, <Keyed<V> as RowKind>::SHAPE, id)
        }?;
        // SAFETY: the row is one the table holds, holding an item, and the table is borrowed for as
        // long as the reference lives.
        Some(unsafe { <Keyed<V> as RowKind>::get(row) }.1)
    }

    /// The value of the least id of `ids` whose value `which` accepts, beside it: as
    /// [`LentRowsRef::least_id`] of the table.
    #[inline]
    pub fn least_id(
        &self,
        ids: RangeInclusive<u64>,
        which: impl FnMut(&V) -> bool,
    ) -> Option<(u64, &V)> {
        let read = LentRowsRef::<'_, Keyed<V>, N> {
            raw: self.raw,
            space: self.space,
            _kind: PhantomData,
        };
        read.least_id(ids, which)
    }

    /// The value of `id`, to write.
    #[inline]
    pub fn get_id_mut(&mut self, id: u64) -> Option<&mut V> {
        // SAFETY: the shape is a keyed kind's.
        let row = unsafe {
            self.raw
                .row_of_id(self.space, <Keyed<V> as RowKind>::SHAPE, id)
        }?;
        // SAFETY: as `get_id`'s, the table borrowed mutably for as long.
        Some(unsafe { <Keyed<V> as RowKind>::get_mut(row) }.1)
    }

    /// Bind `id` to `value`: the value it held handed back, replaced in its row, or a row taken for
    /// it when the table holds fewer than `bound` and its pool has one, or `value` back. One walk
    /// of the table's rows (`RawRows::bind_place`).
    #[inline]
    pub fn bind_within(
        &mut self,
        id: u64,
        value: V,
        bound: usize,
    ) -> Result<Option<V>, CapacityFull<V>> {
        self.bind_up_to(id, value, bound.min(N))
    }

    /// [`Self::bind_within`] with `bound` in place of the table's own `N`, which sizes no row of
    /// it: a table the pool reserved more rows for than `N` takes them.
    #[inline]
    pub fn bind_up_to(
        &mut self,
        id: u64,
        value: V,
        bound: usize,
    ) -> Result<Option<V>, CapacityFull<V>> {
        // SAFETY: the space is the table's (`PooledRows::lend`'s contract), the shape a keyed
        // kind's, and a new row is written at once, before anything else reaches the table.
        let found = unsafe {
            self.raw
                .bind_place(self.space, <Keyed<V> as RowKind>::SHAPE, bound, id)
        };
        // SAFETY: what the bind's walk handed back over this table, borrowed mutably.
        unsafe { bound_in(found, id, value) }.map(|(held, _)| held)
    }

    /// Take the row of `id` out of the table, its row given back, and hand back its value.
    #[inline]
    pub fn remove_id(&mut self, id: u64) -> Option<V> {
        // SAFETY: the space is the table's (`PooledRows::lend`'s contract), the shape a keyed kind's.
        let row = unsafe {
            self.raw
                .take_id_in(self.space, <Keyed<V> as RowKind>::SHAPE, id)
        }?;
        // SAFETY: the item of a row taken out, read once and before any row is taken again.
        Some(unsafe { <Keyed<V> as RowKind>::take(row) }.1)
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
        self.raw.is_empty()
    }

    /// The rows, in the order they were pushed, for as long as the table is lent.
    #[inline]
    pub fn iter(&self) -> Rows<'a, K> {
        Rows {
            walk: RawWalk::over(self.raw, self.space),
            _kind: PhantomData,
        }
    }
}

impl<'a, V, const N: usize> LentRowsRef<'a, Keyed<V>, N> {
    /// The value of `id`, for as long as the table is lent.
    #[inline]
    pub fn get_id(&self, id: u64) -> Option<&'a V> {
        // SAFETY: the shape is a keyed kind's.
        let row = unsafe {
            self.raw
                .row_of_id(self.space, <Keyed<V> as RowKind>::SHAPE, id)
        }?;
        // SAFETY: the row is one the table holds, holding an item, and the table is borrowed for
        // `'a`, so the row is not written or given back meanwhile.
        Some(unsafe { <Keyed<V> as RowKind>::get(row) }.1)
    }

    /// The value of the least id of `ids` whose value `which` accepts, beside it, for as long as the
    /// table is lent: each value of an id of `ids` below it is read once, and no other row past those a
    /// lookup reads.
    #[inline]
    pub fn least_id(
        &self,
        ids: RangeInclusive<u64>,
        mut which: impl FnMut(&V) -> bool,
    ) -> Option<(u64, &'a V)> {
        // SAFETY: the space is the table's (`PooledRows::lend_ref`'s contract), the shape a keyed
        // kind's, and each row handed is one the table holds, holding an item.
        let row = unsafe {
            self.raw.least_row(
                self.space,
                <Keyed<V> as RowKind>::SHAPE,
                ids.into_inner(),
                Accept::new(&mut |row: &NonNull<u8>| which(<Keyed<V> as RowKind>::get(*row).1)),
            )
        }?;
        // SAFETY: as `get_id`'s.
        Some(unsafe { <Keyed<V> as RowKind>::get(row) })
    }
}

/// A walk over one table's rows, untyped: the space they lie in, the next row by its index plus one,
/// the row before it, itself for the first, how many rows are left, and how many of those the walk
/// finds by counting. What every typed walk
/// ([`Rows`], [`RowsMut`]) is, around the read of a row as its kind.
#[derive(Clone, Copy)]
struct RawWalk {
    space: RawSpace,
    next: u16,
    prev: u16,
    left: u16,
    /// The rows of the table's run past the next one, read at the first row where one follows it: each
    /// lies in the slot after the one before, whatever rows the walk's owner let go of behind it.
    run: u16,
}

impl RawWalk {
    /// The walk over the rows `raw` holds in `space`, from its first. No row is read before the
    /// first step.
    fn over(raw: &RawRows, space: RawSpace) -> Self {
        Self {
            space,
            next: raw.first,
            // Of a table that holds no row it is read by no step.
            prev: raw.first.wrapping_sub(1),
            left: raw.len,
            run: 0,
        }
    }

    /// [`Self::over`] in the space the session's directory names for `slot` through `keys`, rows of
    /// `shape`'s layout: the read of the space and the walk's start in one body, so a walk through
    /// a peer's table is one call where it is started. A table holding no row reads no directory.
    #[inline(never)]
    fn over_lent(
        raw: &RawRows,
        keys: &crate::key_arena::LentKeys,
        slot: PeerSlot,
        shape: &RowShape,
    ) -> Self {
        let space = if raw.is_empty() {
            RawSpace::NONE
        } else {
            lent_raw_space(keys, slot, shape)
        };
        Self::over(raw, space)
    }

    /// The next row and its place, the walk moved past it: the one step of every walk over a table,
    /// kept out of line so a walk costs each of its callers a call. Nothing of the rows' kind
    /// is asked, so each typed walk's step is this call and the read of the row. Nothing of the pool is
    /// read past the last row, nor between two rows of the run.
    #[inline(never)]
    fn step(&mut self) -> Option<(Place, NonNull<u8>)> {
        let at = self.next.checked_sub(1)?;
        let links = self.space.0?.links();
        let prev = core::mem::replace(&mut self.prev, at);
        // The rows after the first are as many as the count says.
        self.left = self.left.saturating_sub(1);
        self.next = if self.left == 0 {
            NO_ROW
        } else if self.run == 0 {
            // The first row alone has none before it.
            self.past_run(links, at, prev == at)
        } else {
            self.run = self.run.wrapping_sub(1);
            // The slot after this one, by its index plus one: below `MAX_CHAIN_SLOTS`.
            at.wrapping_add(2)
        };
        Some((Place { at, prev }, links.row(at)))
    }

    /// The row after the one at `at` by its index plus one, where the walk knows of no run it lies
    /// in: that of the run the table's first row notes, and else the row linked after it.
    #[inline(never)]
    fn past_run(&mut self, links: ChainLinks, at: u16, first: bool) -> u16 {
        // In a tree a row notes the two its ways lead to where a first row notes its run.
        if first && !(INDEXES && RawRows::hung(links, at)) {
            if let Some(run) = links.run(at).checked_sub(1) {
                self.run = run;
                return at.wrapping_add(2);
            }
        }
        // Below `MAX_CHAIN_SLOTS`.
        links.next(at).map_or(NO_ROW, |next| next.wrapping_add(1))
    }

    /// How many rows the walk has left, as its iterator's exact length.
    fn hint(&self) -> (usize, Option<usize>) {
        (usize::from(self.left), Some(usize::from(self.left)))
    }
}

/// The rows of a lent table, in the order they were pushed.
pub struct Rows<'a, K: RowKind> {
    walk: RawWalk,
    _kind: PhantomData<&'a K>,
}

impl<'a, K: RowKind> Iterator for Rows<'a, K> {
    type Item = K::Ref<'a>;

    #[inline]
    fn next(&mut self) -> Option<K::Ref<'a>> {
        let (_, row) = self.walk.step()?;
        // SAFETY: the row is one the table holds, holding an item, and the table is borrowed for
        // `'a`, so the row is not written or given back meanwhile.
        Some(unsafe { K::get(row) })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.walk.hint()
    }
}

impl<K: RowKind> ExactSizeIterator for Rows<'_, K> {}

/// The rows of a lent table, to write, in the order they were pushed: the table is borrowed mutably
/// for `'a`.
pub struct RowsMut<'a, K: RowKind> {
    walk: RawWalk,
    _kind: PhantomData<&'a mut K>,
}

impl<'a, K: RowKind> Iterator for RowsMut<'a, K> {
    type Item = K::Mut<'a>;

    #[inline]
    fn next(&mut self) -> Option<K::Mut<'a>> {
        let (_, row) = self.walk.step()?;
        // SAFETY: the table is borrowed mutably for `'a` by this walk alone, which visits each row
        // once, so no other reference to the row is handed out meanwhile.
        Some(unsafe { K::get_mut(row) })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.walk.hint()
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

    /// Whether the table has a place for one more value now.
    fn has_room(&self) -> bool;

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

impl<T, const N: usize, P: SeqsGrow> RowList<T> for BoundedVec<T, N, P> {
    fn len(&self) -> usize {
        <[T]>::len(self)
    }

    fn has_room(&self) -> bool {
        <[T]>::len(self) < N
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

    fn has_room(&self) -> bool {
        L::has_room(self)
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

    /// Whether the table has a place for one more value now ([`RowList::has_room`]).
    fn has_room(&self) -> bool;

    /// The values, in order, for as long as `'a`.
    fn into_rows(self) -> impl Iterator<Item = &'a T> + 'a;
}

impl<'a, T: 'a, L: RowList<T> + ?Sized> RowRead<'a, T> for &'a L {
    fn len(&self) -> usize {
        L::len(*self)
    }

    fn has_room(&self) -> bool {
        L::has_room(*self)
    }

    fn into_rows(self) -> impl Iterator<Item = &'a T> + 'a {
        L::iter(self)
    }
}

impl<'a, T: 'a, const N: usize> RowRead<'a, T> for LentRowsRef<'a, Seq<T>, N> {
    fn len(&self) -> usize {
        LentRowsRef::len(self)
    }

    fn has_room(&self) -> bool {
        self.raw.has_room(self.space, N)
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
    /// `keys` is the handle of the owner that holds this sequence, and `slot` the one its rows
    /// lie in: the owner lends each of its tables the one space of its kind.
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

impl<T, const N: usize, P: SeqsGrow, H> PeerSeq<T, H> for BoundedVec<T, N, P> {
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
        // this table's rows lie in.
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

    // One body for each value type, out of line: every owner of a sequence releases it as it
    // forgets its peer, and each would otherwise hold the lend and the clear of its own.
    #[inline(never)]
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

    fn has_room(&self) -> bool {
        self.raw.has_room(self.space, N)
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

/// Which rows a table of a face that a peer writes takes: what names the space its owner lends it for
/// each operation ([`crate::id_map::PeerIds::lend`], [`crate::row_pool::PeerSeq::lend`]). Each
/// owner passes the slot of each of its tables, the one that table's rows lie in: tables whose rows
/// are laid out alike name one, and take rows of one pool. It is the
/// row layer's vocabulary, so it lives here, compiled wherever a table can be lent a space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerSlot {
    /// The peer's keyexpr aliases.
    Aliases,
    /// The subscribers, the queryables and the tokens the peer declared.
    Declarations,
    /// The repeats of the peer's subscribers and of its queryables.
    Repeats,
    /// The peer's subscriber interests.
    Interests,
}

#[cfg(feature = "peer-row-pools")]
impl PeerSlot {
    /// How many slots there are: the length of a session's directory of its peers' rows.
    pub(crate) const COUNT: usize = 4;

    /// The slot's place in a session's directory.
    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

/// The space the session's directory names for `slot`, as rows of `K`, reached through `keys`, the
/// handle of the table's owner: none where the owner was handed no key arena, the session lent no
/// rows of the peers, the build keeps them inline, or the slot's rows are not of `K`'s layout. The
/// read is one body for every kind (`lent_raw_space`), handed the kind's shape as a value.
#[inline]
pub(crate) fn lent_space<K: RowKind>(
    keys: &crate::key_arena::LentKeys,
    slot: PeerSlot,
) -> RowSpace<K> {
    RowSpace::of(lent_raw_space(keys, slot, K::SHAPE))
}

/// [`lent_space`] apart from the kind: the directory's space of `slot` where it was laid out for
/// rows of `shape`'s layout, none otherwise.
#[inline(never)]
fn lent_raw_space(keys: &crate::key_arena::LentKeys, slot: PeerSlot, shape: &RowShape) -> RawSpace {
    #[cfg(feature = "peer-row-pools")]
    if let Some(space) = keys.space().and_then(|keys| {
        keys.peer_rows(|spaces| {
            spaces
                .slot(slot)
                .map_or(RawSpace::NONE, |at| at.read(shape))
        })
    }) {
        return space;
    }
    let _ = (keys, slot, shape);
    RawSpace::NONE
}

/// Where the rows of one slot of a session's directory lie, with the layout they were laid out in:
/// what the directory keeps for each slot, as data, so one body reads every slot for every kind
/// (`lent_raw_space`) and a space is never read as rows of a kind it was not lent for.
#[cfg(feature = "peer-row-pools")]
#[derive(Clone, Copy)]
pub(crate) struct SlotSpace {
    raw: RawSpace,
    /// The word of the rows' shape (`RowShape::layout_of`).
    layout: usize,
}

#[cfg(feature = "peer-row-pools")]
impl SlotSpace {
    /// No rows: the slot of a kind the build keeps none of (the repeats without `alloc`, the
    /// interests without `interest-future`).
    pub(crate) const NONE: Self = Self {
        raw: RawSpace::NONE,
        layout: 0,
    };

    /// Where the rows lie ([`ChainSlots::rows_at`]), if there are any.
    #[cfg(wz_token_lists)]
    pub(crate) fn rows_at(&self) -> Option<(NonNull<u8>, i32, u16)> {
        self.raw.0.map(ChainSlots::rows_at)
    }

    /// The rows of `pool`, laid out for `K`.
    #[cfg(test)]
    pub(crate) fn of<K: RowKind>(pool: RowPool<K>) -> Self {
        Self {
            raw: RawSpace(Some(pool.pool)),
            layout: K::SHAPE.layout,
        }
    }

    /// The rows of a pool of `rows` rows laid out for `shape`, its head written at `head` and its
    /// rows lent from `arena`: one body for the pool of every slot, whatever its kind. Refused past
    /// what `arena` has left or past [`MAX_POOL_ROWS`].
    ///
    /// # Safety
    ///
    /// As [`ChainSlots::lent_at`]'s, the rows those `shape` lays out.
    pub(crate) unsafe fn lent_at(
        head: NonNull<u8>,
        arena: &mut Arena,
        shape: &RowShape,
        rows: usize,
    ) -> Result<Self, LendRefused> {
        // SAFETY: the caller's.
        let pool = unsafe { Pool::lent_at(head, arena, rows, shape.slot_bytes) }?;
        Ok(Self {
            raw: RawSpace(Some(pool)),
            layout: shape.layout,
        })
    }

    /// [`Self::lent_at`] with the rows' slots where the caller laid them: the first at `first` and
    /// each next one `step` bytes on.
    ///
    /// # Safety
    ///
    /// As [`ChainSlots::over`]'s, the slots those of the rows `shape` lays out.
    pub(crate) unsafe fn over(
        head: NonNull<u8>,
        first: NonNull<u8>,
        step: i32,
        shape: &RowShape,
        rows: usize,
    ) -> Self {
        // SAFETY: the caller's.
        let pool = unsafe { Pool::over(head, first, step, rows) };
        Self {
            raw: RawSpace(Some(pool)),
            layout: shape.layout,
        }
    }

    /// The rows, read as rows of `shape`'s layout: none where it is not the one they were laid
    /// out for.
    fn read(&self, shape: &RowShape) -> RawSpace {
        if self.layout == shape.layout {
            self.raw
        } else {
            RawSpace::NONE
        }
    }

    /// Let the tables take at most `shared` rows past those the pool keeps for each
    /// ([`OWN_ROWS`]): one peer fewer than [`SHARED_WEIGHT`] times what is left of them, or every one
    /// where `lone` says that no other peer comes beside the one of the pool's one table of a kind.
    pub(crate) fn share(&self, shared: usize, lone: bool) {
        // A build whose tables hold no more than their own rows takes none of the shared.
        if let Some(pool) = self.raw.0.filter(|_| SHARES) {
            pool.share(shared, if lone { u16::MAX } else { SHARED_WEIGHT });
        }
    }

    /// Leave the rows to be committed as a table first takes them, as `late` says.
    ///
    /// # Safety
    ///
    /// As [`ChainSlots::leave`]'s.
    #[cfg(wz_rows_late)]
    pub(crate) unsafe fn leave(&self, late: wz_heap::late_commit::LateRows) {
        if let Some(pool) = self.raw.0 {
            // SAFETY: the caller's.
            unsafe { pool.leave(late) };
        }
    }

    /// What the pool holds now; nothing for no rows.
    pub(crate) fn counts(&self) -> ChainCounts {
        self.raw.0.map(Pool::counts).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded::{Static, ARENA_ALIGN};
    #[cfg(feature = "session-multicast")]
    use crate::wire_id::sender_entity_id;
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

    /// A pool of `rows` rows, lent from an arena of exactly its span.
    fn pool_of<K: RowKind>(rows: usize) -> RowPool<K> {
        let span = RowSpace::<K>::pool_bytes(rows).expect("a test pool fits");
        let mut arena = arena_of(span);
        let pool = arena.lend_pool(rows).expect("the arena is the pool's span");
        assert_eq!(arena.high_water(), span, "the span is what the pool takes");
        pool
    }

    /// `table` lent `space`, to write: the one place these tests pair a table with its space.
    fn lent<'a, K: RowKind, const N: usize>(
        table: &'a mut PooledRows<K, N>,
        space: &RowSpace<K>,
    ) -> LentRows<'a, K, N> {
        // SAFETY: each test lends every table the one pool its rows lie in.
        unsafe { table.lend(space) }
    }

    /// `table` lent `space`, to read.
    fn read<'a, K: RowKind, const N: usize>(
        table: &'a PooledRows<K, N>,
        space: &RowSpace<K>,
    ) -> LentRowsRef<'a, K, N> {
        // SAFETY: as `lent`'s.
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
        let mut out = Vec::new();
        let mut walk = RawWalk::over(raw, space);
        while let Some((_, row)) = walk.step() {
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

    /// A head of all zero bytes is a table of no rows that takes rows of the pool it is lent, with
    /// nothing done to it first: one form of table, whatever its owner's faces. It names its first
    /// row by the row's index plus one, and is zero bytes again once it holds no row. Turned
    /// red by a head that refuses until it is attached, or that names its first row by the row's
    /// index (the pool's first row is row 0).
    #[test]
    fn a_head_of_zero_bytes_takes_rows_of_the_pool_it_is_lent() {
        let pool = pool_of::<Seq<u32>>(4);
        let space = pool.space().raw;
        let mut raw = RawRows { first: 0, len: 0 };
        assert!(raw_push(&mut raw, space, 4, 7), "a zero head takes a row");
        assert_eq!(
            (raw.first, raw.len),
            (1, 1),
            "its first row, row 0, named by one"
        );
        assert!(raw_push(&mut raw, space, 4, 8));
        assert_eq!(
            (raw.first, raw.len),
            (1, 2),
            "its first row still, and two of them"
        );
        assert_eq!(raw_values(&raw, space), [7, 8]);
        assert_eq!(pool.counts().used, 2, "of the pool");
        // SAFETY: the head holds rows of `space` alone.
        unsafe { raw.clear(space, None) };
        assert_eq!((raw.first, raw.len), (0, 0), "its last row given back");
        assert_eq!(pool.counts().used, 0);
        let mut made = RawRows::new();
        assert_eq!(
            (made.first, made.len),
            (0, 0),
            "a made head is the zero head"
        );
        assert!(raw_push(&mut made, space, 4, 9));
        // SAFETY: as above.
        unsafe { made.clear(space, None) };
    }

    /// A kind reaches the core as values alone: its rows' bytes, whether it is keyed and whether its
    /// item is dropped. A row is its item's fields alone: its link lies in its slot's metadata, so a
    /// pool's row is no longer than an inline table's.
    #[test]
    fn a_kind_reaches_the_core_as_its_shape_alone() {
        let seq = <Seq<u32> as RowKind>::SHAPE;
        assert_eq!(seq.slot_bytes, 4, "a four-byte value and nothing more");
        assert!(!seq.keyed && <Seq<u32> as RowKind>::DROP.is_none());
        assert!(
            <Seq<Rc<()>> as RowKind>::DROP.is_some() && <Keyed<Rc<()>> as RowKind>::DROP.is_some(),
            "an item that needs a drop"
        );
        assert!(
            size_of::<RowShape>() <= 3 * size_of::<usize>(),
            "a shape is its bytes, its layout and whether it is keyed, and no address"
        );
        let keyed = <Keyed<[u32; 3]> as RowKind>::SHAPE;
        assert_eq!(keyed.slot_bytes, size_of::<KeyedSlot<[u32; 3]>>());
        assert!(keyed.keyed && <Keyed<[u32; 3]> as RowKind>::DROP.is_none());
        assert_eq!(
            <Keyed<crate::key_arena::KeyRef> as RowKind>::SHAPE.slot_bytes,
            size_of::<(u64, crate::key_arena::KeyRef)>(),
            "a key's row is the inline table's"
        );
        assert!(RowSpace::<Seq<u8>>::pool_bytes(MAX_POOL_ROWS).is_some());
        assert_eq!(RowSpace::<Seq<u8>>::pool_bytes(MAX_POOL_ROWS + 1), None);
    }

    /// A pool is a slot table: its free list hands back the slot given back last, a slot no table
    /// touched is taken only once the free list is empty, and the pool counts what it refused. Turned
    /// red by a take that writes a slot past the ones it needs (\`untouched\`), or a release that
    /// leaves its slot off the free list.
    #[test]
    fn a_pool_reuses_the_last_slot_given_back_before_an_untouched_one() {
        let pool = pool_of::<Seq<u32>>(3).pool;
        // A row of `Seq<u32>` is four bytes.
        assert_eq!(pool.take(None), Some(0));
        assert_eq!(pool.take(None), Some(1));
        // SAFETY: slot 0 is held, its row holds no item (none was written), and no chain links it.
        unsafe { pool.release(0, false) };
        assert_eq!(pool.counts().untouched, 1);
        assert_eq!(pool.take(None), Some(0), "the slot given back, again");
        assert_eq!(pool.take(None), Some(2), "then the untouched one");
        assert_eq!(pool.take(None), None);
        let counts = pool.counts();
        assert_eq!(
            (counts.used, counts.peak, counts.untouched, counts.refused),
            (3, 3, 0, 1)
        );
    }

    /// The core walks and takes out of a table by the shape and the space it is passed alone: a row
    /// taken out of the middle keeps the order of the rest, the bound refuses past it, and the row
    /// taken out is the next one a push takes.
    #[test]
    fn the_core_keeps_a_raw_tables_order_through_a_detach() {
        let pool = pool_of::<Seq<u32>>(4);
        let space = pool.space().raw;
        let mut raw = RawRows::new();
        for v in [1, 2, 3] {
            assert!(raw_push(&mut raw, space, 3, v));
        }
        assert!(!raw_push(&mut raw, space, 3, 4), "the bound");
        let mut walk = RawWalk::over(&raw, space);
        walk.step().expect("a first row");
        let (middle, _) = walk.step().expect("a second row");
        // SAFETY: the place is one of a walk; the `u32` needs no drop, so dropping is moving out.
        unsafe { raw.detach(space, middle, None, <Seq<u32> as RowKind>::DROP) };
        assert_eq!(raw_values(&raw, space), [1, 3]);
        assert!(raw_push(&mut raw, space, 3, 5));
        assert_eq!(raw_values(&raw, space), [1, 3, 5]);
        assert_eq!(
            pool.counts().untouched,
            1,
            "the row taken out was taken again"
        );
        // SAFETY: the space is the table's.
        unsafe { raw.clear(space, None) };
        assert_eq!(
            (raw.len(), pool.counts().used),
            (0, 0),
            "a clear gives every row back"
        );
    }

    /// A typed walk is the untyped walk and the read of each row: the walk hands each row the table
    /// holds once, in push order, counting down what it has left, and none past the last; the
    /// typed walks over the same rows hand the same values, of the length they say. Turned red by a
    /// typed walk that steps the table itself again, or a walk that does not count a row it hands.
    #[test]
    fn a_raw_walk_hands_each_row_once_counting_down_what_is_left() {
        let pool = pool_of::<Seq<u32>>(4);
        let space = pool.space().raw;
        let mut raw = RawRows::new();
        for v in [4, 5, 6] {
            assert!(raw_push(&mut raw, space, 4, v));
        }
        let mut walk = RawWalk::over(&raw, space);
        assert_eq!(walk.hint(), (3, Some(3)));
        let mut seen = Vec::new();
        for left in [2, 1, 0] {
            let (_, row) = walk.step().expect("a row the table holds");
            // SAFETY: a row of a walk is one the table holds, holding a `u32`.
            seen.push(unsafe { row.cast::<u32>().read() });
            assert_eq!(walk.hint(), (left, Some(left)));
        }
        assert_eq!(seen, [4, 5, 6]);
        assert!(walk.step().is_none(), "none past the last");
        assert_eq!(walk.hint(), (0, Some(0)));
        // SAFETY: the space is the table's.
        unsafe { raw.clear(space, None) };

        let space = pool.space();
        let mut table = PooledRows::<Seq<u32>, 4>::new();
        for v in [4, 5, 6] {
            assert!(lent(&mut table, &space).push(v).is_ok());
        }
        assert_eq!(read(&table, &space).iter().len(), 3);
        for value in lent(&mut table, &space).iter_mut() {
            *value += 1;
        }
        assert_eq!(values(&table, &space), [5, 6, 7]);
        lent(&mut table, &space).clear();
        assert_eq!(pool.counts().used, 0);
    }

    /// No space is read as none: a table lent it holds nothing there and refuses, and the rows it
    /// holds in its pool stay where they lie.
    #[test]
    fn a_table_lent_no_space_holds_nothing_and_refuses() {
        let pool = pool_of::<Seq<u32>>(2).space().raw;
        let mut raw = RawRows::new();
        assert!(raw_push(&mut raw, pool, 4, 1));
        assert_eq!(raw_values(&raw, RawSpace::NONE), [] as [u32; 0]);
        assert!(!raw_push(&mut raw, RawSpace::NONE, 4, 2));
        assert_eq!(raw_values(&raw, pool), [1]);
        // SAFETY: the table is cleared in its pool.
        unsafe { raw.clear(pool, None) };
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

    /// A table keeps the order of its pushes through removals: the head, the middle and the last
    /// row each removed, a push after them landing last.
    #[test]
    fn a_table_keeps_its_push_order_through_removals() {
        let space = pool_of::<Seq<u32>>(8).space();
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

    /// A slot of a session's directory is read as rows of a kind only where the kind's layout is the
    /// one its rows were laid out for: the read of every slot for every kind is one body, handed
    /// the kind's shape as a value. Turned red by a read that hands out a slot's rows to a kind of
    /// another layout.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn a_slots_rows_are_read_only_as_the_layout_they_were_laid_out_for() {
        // One layout differs from another by the row's bytes, its alignment, its id and its drop,
        // each alone.
        let bytes = RowShape::layout_of::<[u32; 2]>(false, false);
        assert_eq!(bytes, RowShape::layout_of::<[u32; 2]>(false, false));
        for other in [
            RowShape::layout_of::<[u32; 3]>(false, false),
            RowShape::layout_of::<u64>(false, false),
            RowShape::layout_of::<[u32; 2]>(true, false),
            RowShape::layout_of::<[u32; 2]>(false, true),
        ] {
            assert_ne!(bytes, other);
        }
        let slot = SlotSpace::of(pool_of::<Keyed<u32>>(2));
        assert!(slot.read(<Keyed<u32> as RowKind>::SHAPE).0.is_some());
        assert!(
            slot.read(<Seq<u64> as RowKind>::SHAPE).0.is_none(),
            "another layout reads none"
        );
        let no_rows = SlotSpace {
            raw: RawSpace::NONE,
            layout: <Seq<u8> as RowKind>::SHAPE.layout,
        };
        assert!(
            no_rows.read(<Seq<u8> as RowKind>::SHAPE).0.is_none(),
            "a slot of no rows reads none for its own layout too"
        );
    }

    /// A table lent no space refuses every item, asking no pool; one lent a pool with no row left
    /// refuses too, which the pool counts.
    #[test]
    fn a_table_lent_no_space_or_an_empty_pool_refuses() {
        let empty = pool_of::<Seq<u32>>(0);
        let mut table = PooledRows::<Seq<u32>, 4>::default();
        assert!(lent(&mut table, &RowSpace::none()).push(1).is_err());
        assert_eq!(empty.counts().refused, 0, "no pool was asked");
        assert!(lent(&mut table, &empty.space()).push(1).is_err());
        assert_eq!(empty.counts().refused, 1);
    }

    /// A table given back drops each item once and gives its rows back; so does a retain, for each
    /// row it lets go. A head dropped holding rows reaches nothing: its rows stay held and their
    /// items are not dropped, as an index dropped leaves an arena's slot.
    #[test]
    fn a_table_given_back_drops_its_items_and_a_dropped_head_reaches_nothing() {
        let value = Rc::new(());
        let space = pool_of::<Seq<Rc<()>>>(4).space();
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

    /// A keyed table finds, rewrites and takes out a row by its id, the value of the rest
    /// untouched.
    #[test]
    fn a_keyed_table_finds_and_takes_out_a_row_by_its_id() {
        let space = pool_of::<Keyed<u32>>(4).space();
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

    /// A keyed table binds an id in one walk: a held id is rebound in its row, its value handed
    /// back, whatever the bound; a new one takes a row after the last while the table holds fewer
    /// than the bound and the pool has one, and is handed back otherwise. Turned red by a bind that
    /// takes a second row for a held id, or links a new row anywhere but last.
    #[test]
    fn a_keyed_table_binds_a_held_id_in_place_and_a_new_one_last() {
        let pool = pool_of::<Keyed<u32>>(3);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, 4>::new();
        let mut table = lent(&mut head, &space);
        assert_eq!(table.bind_within(7, 70, 4).ok(), Some(None));
        assert_eq!(table.bind_within(3, 30, 4).ok(), Some(None));
        assert_eq!(
            table.bind_within(7, 71, 0).ok(),
            Some(Some(70)),
            "a held id needs no room"
        );
        assert_eq!(
            table.bind_within(9, 90, 2).err().map(|full| full.0),
            Some(90),
            "past the bound"
        );
        assert_eq!(table.bind_within(9, 90, 4).ok(), Some(None));
        assert_eq!(
            table.bind_within(5, 50, 4).err().map(|full| full.0),
            Some(50),
            "past the pool"
        );
        assert_eq!(
            table
                .iter()
                .map(|(id, value)| (id, *value))
                .collect::<Vec<_>>(),
            [(7, 71), (3, 30), (9, 90)]
        );
        assert_eq!((pool.counts().used, pool.counts().refused), (3, 1));
    }

    /// A row given back is lent again however often it went round: a pool is the peers' to fill and
    /// empty for as long as the session stands. Turned red by a slot that serves a count of rows and
    /// is then lost, as one whose rows are named by handles is.
    #[test]
    fn a_row_goes_round_without_end() {
        let pool = pool_of::<Keyed<u32>>(1);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, 1>::new();
        let mut table = lent(&mut head, &space);
        for id in 0..=u64::from(u16::MAX) + 1 {
            assert_eq!(table.bind_within(id, 7, 1).ok(), Some(None), "round {id}");
            assert_eq!(table.remove_id(id), Some(7), "round {id}");
        }
        assert_eq!((pool.counts().used, pool.counts().refused), (0, 0));
    }

    /// Past a table whose rows are one run, an id is found nowhere, and a row bound under one is
    /// linked after the last, from where a lookup past the run and the next bind reach it. Turned
    /// red by a bind that takes the run's first row for its last, or by a table of one run that
    /// answers an id past it as held (`RawRows::locate`).
    #[test]
    fn an_id_past_a_table_of_one_run_is_linked_after_its_last_row() {
        let space = pool_of::<Keyed<u32>>(4).space();
        let mut head = PooledRows::<Keyed<u32>, 4>::new();
        let mut table = lent(&mut head, &space);
        for id in [1u64, 2] {
            assert_eq!(table.bind_within(id, id as u32, 4).ok(), Some(None));
        }
        assert!(place_of(&table, 9).is_none());
        assert_eq!(table.get_id(9), None);
        assert_eq!(table.bind_within(9, 90, 4).ok(), Some(None));
        assert_eq!(table.bind_within(30, 30, 4).ok(), Some(None));
        assert_eq!(table.bind_within(9, 91, 4).ok(), Some(Some(90)), "held");
        assert_eq!(
            table.iter().map(|(id, v)| (id, *v)).collect::<Vec<_>>(),
            [(1, 1), (2, 2), (9, 91), (30, 30)]
        );
    }

    /// The lookup by id finds the row and the place the walk over the table finds, for the first, a
    /// middle and the last row, so a row taken out by its id leaves the rest linked in their order;
    /// an id no row holds, and a table that holds none, find nothing. Turned red by a lookup that
    /// hands back the place without the row before it (the rows after the one taken out are lost to
    /// the walk).
    #[test]
    fn a_lookup_by_id_finds_the_place_the_walk_finds() {
        let shape = <Keyed<u32> as RowKind>::SHAPE;
        let space = pool_of::<Keyed<u32>>(5).space();
        let mut head = PooledRows::<Keyed<u32>, 5>::new();
        {
            let table = lent(&mut head, &space);
            assert!(place_of(&table, 1).is_none());
        }
        let mut table = lent(&mut head, &space);
        for id in [7u64, 3, 9, 5] {
            table.push((id, id as u32 * 10)).expect("room");
        }
        let mut walked = Vec::new();
        let mut walk = RawWalk::over(table.raw, table.space);
        while let Some((place, row)) = walk.step() {
            // SAFETY: a row of a walk holds an item, which starts with its id.
            walked.push((
                unsafe { row.cast::<u64>().read() },
                place.at,
                place.prev,
                row,
            ));
        }
        for (id, at, prev, row) in walked {
            let place = place_of(&table, id).expect("held");
            // SAFETY: the shape is a keyed kind's.
            let found = unsafe { table.raw.row_of_id(table.space, shape, id) };
            assert_eq!((place.at, place.prev), (at, prev), "id {id}");
            assert_eq!(found, Some(row), "id {id}");
        }
        assert!(place_of(&table, 4).is_none());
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

    /// A row taken out by its id hands back the item it held, every word of it, where it was found by
    /// counting, by the walk and in a tree, whose own row stays for the item of another, and where it
    /// was the last its pool held. Turned red by a take that answers the row at the place it found (a
    /// tree's then holds another id's item), or by a row written as it is given back.
    #[test]
    fn a_row_taken_out_by_its_id_hands_back_the_item_it_held() {
        let of = |id: u64| [id, !id, id << 32, 7];
        let pool = pool_of::<Keyed<[u64; 4]>>(40);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<[u64; 4]>, 40>::new();
        let mut table = lent(&mut head, &space);
        // The first three ids are a run, the next two lie past it.
        for id in [1u64, 2, 3, 10, 20] {
            assert_eq!(table.bind_within(id, of(id), 40).ok(), Some(None));
        }
        for id in [2u64, 20, 1, 10, 3] {
            assert_eq!(table.remove_id(id), Some(of(id)), "id {id}");
            assert_eq!(table.remove_id(id), None, "taken once: {id}");
        }
        assert_eq!(pool.counts().used, 0);
        // Ids two apart are no run, and more than a walk is cheap over.
        for id in (0..80u64).step_by(2) {
            assert_eq!(table.bind_within(id, of(id), 40).ok(), Some(None));
        }
        let (Some(rows), Some(first)) = (table.space.0, table.raw.first_row()) else {
            panic!("the table holds rows of its pool");
        };
        assert!(
            RawRows::hung(rows.links(), first),
            "CONTROL: the rows are a tree"
        );
        for id in (0..40u64).rev().map(|half| 2 * half) {
            assert_eq!(table.remove_id(id), Some(of(id)), "id {id} of a tree");
        }
        assert_eq!((table.len(), pool.counts().used), (0, 0));
    }

    /// An id past the newest is not held where the ids count up, which reads no row past the first,
    /// and is looked for among every row past the run where they do not: an id a table holds before
    /// a smaller one is found, and bound again in the row it has. A table that let its last row go
    /// counts anew. Turned red by a lookup that takes the last row's id for the greatest (7 is then
    /// bound twice), or a head that keeps the run of rows it holds no more.
    #[test]
    fn an_id_past_the_newest_is_unheld_only_where_the_ids_ascend() {
        let pool = pool_of::<Keyed<u32>>(5);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, 5>::new();
        let mut table = lent(&mut head, &space);
        assert_eq!(table.get_id(1), None, "no row is held");
        for id in [2u64, 7] {
            assert_eq!(table.bind_within(id, 10 * id as u32, 5).unwrap(), None);
        }
        assert_eq!((table.get_id(8), table.get_id(7)), (None, Some(&70)));
        assert_eq!(table.bind_within(3, 30, 5).unwrap(), None);
        assert_eq!(run_of(&table), 0, "3 follows 7");
        assert_eq!((table.get_id(8), table.get_id(7)), (None, Some(&70)));
        assert_eq!(
            table.bind_within(7, 71, 5).unwrap(),
            Some(70),
            "held: rebound"
        );
        assert_eq!(table.len(), 3);
        for id in [3u64, 7, 2] {
            assert!(table.remove_id(id).is_some());
        }
        assert_eq!((table.len(), pool.counts().used), (0, 0));
        for id in [4u64, 5] {
            assert_eq!(table.bind_within(id, 10 * id as u32, 5).unwrap(), None);
        }
        assert_eq!((run_of(&table), table.get_id(6)), (1, None), "counted anew");
        table.push((6, 60)).expect("room");
        assert_eq!(run_of(&table), 1, "a push reads no id");
        assert_eq!(table.get_id(6), Some(&60));
    }

    /// Where the row of `id` lies in `table`, as a take of it finds it.
    fn place_of<const N: usize>(table: &LentRows<'_, Keyed<u32>, N>, id: u64) -> Option<Place> {
        let (links, first) = (table.space.0?.links(), table.raw.first_row()?);
        if RawRows::hung(links, first) {
            // SAFETY: the table's first row, whose rows hang.
            let at = unsafe { RawRows::hung_at(links, first, id) }?;
            return Some(Place { at, prev: at });
        }
        // SAFETY: the row is the first of a table of a keyed kind whose rows hang in no tree.
        unsafe { RawRows::locate(links, first, id) }
            .ok()
            .map(|(place, _)| place)
    }

    /// The runs of a table whose rows hang in no tree, in order: how many rows follow the first of
    /// each. Each row a run counts lies one slot and one id past the row before it and notes no run
    /// of its own.
    fn runs_of<const N: usize>(table: &LentRows<'_, Keyed<u32>, N>) -> Vec<u16> {
        let links = table.space.0.expect("lent a pool").links();
        let mut walk = RawWalk::over(table.raw, table.space);
        let mut runs = Vec::new();
        while let Some((head, _)) = walk.step() {
            // SAFETY: the table's rows are held, each starting with its id.
            let (run, first) = (links.run(head.at), unsafe { id_of(links, head.at) });
            for past in 1..=run {
                let (place, _) = walk.step().expect("a row the run counts");
                assert_eq!(place.at, head.at + past);
                // SAFETY: as the run's first row's.
                let (inner, id) = (links.run(place.at), unsafe { id_of(links, place.at) });
                assert_eq!((inner, id), (0, first + u64::from(past)));
            }
            runs.push(run);
        }
        runs
    }

    /// How many rows after its first a table's first run counts.
    fn run_of<const N: usize>(table: &LentRows<'_, Keyed<u32>, N>) -> u16 {
        runs_of(table).first().copied().unwrap_or_default()
    }

    /// A table that keeps a row while a peer makes and ends declarations under ids that count on is
    /// the row's run and one of the others, however often they come and go, so the row past the last
    /// is linked in as many steps as there are runs; a row taken out of the middle of any run leaves
    /// two, whether its id or a walk found it. Every id is found and every other is not. Turned red by a run noted for the table's first row alone,
    /// or by a take that leaves the run it cut whole (the id taken out is then found again).
    #[test]
    fn the_rows_past_a_row_that_stays_are_one_run() {
        let pool = pool_of::<Keyed<u32>>(8);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, 8>::new();
        let mut table = lent(&mut head, &space);
        table.bind_within(1, 1, 8).unwrap();
        for first in [2u64, 5] {
            for id in first..first + 3 {
                table.bind_within(id, id as u32, 8).unwrap();
            }
            let expected: &[u16] = if first == 2 { &[3] } else { &[0, 2] };
            assert_eq!(runs_of(&table), expected);
            for id in first..first + 3 {
                assert_eq!(table.remove_id(id), Some(id as u32));
            }
            assert_eq!(runs_of(&table), [0]);
        }
        table.clear();
        for by_id in [true, false] {
            for id in [1u64, 10, 11, 12, 13, 14] {
                table.bind_within(id, id as u32, 8).unwrap();
            }
            assert_eq!(runs_of(&table), [0, 4], "CONTROL: a row and a run past it");
            if by_id {
                assert_eq!(table.remove_id(12), Some(12));
            } else {
                let shape = <Keyed<u32> as RowKind>::SHAPE;
                // SAFETY: the space is the table's, whose rows start with their id and need no drop.
                unsafe {
                    let mut keep = |row: &NonNull<u8>| row.cast::<u64>().read() != 12;
                    (table.raw).retain(table.space, shape, None, Accept::new(&mut keep));
                }
            }
            assert_eq!(runs_of(&table), [0, 1, 1]);
            for id in 0..=16u64 {
                let held = [1, 10, 11, 13, 14].contains(&id).then_some(id as u32);
                assert_eq!(table.get_id(id).copied(), held, "id {id}");
            }
            assert_eq!(table.bind_within(13, 130, 8).unwrap(), Some(13), "held");
            table.bind_within(15, 15, 8).unwrap();
            assert_eq!(runs_of(&table), [0, 1, 1, 0], "in the slot 12 lay in");
            assert_eq!(table.remove_id(10), Some(10));
            assert_eq!(runs_of(&table), [0, 0, 1, 0]);
            assert_eq!(table.remove_id(11), Some(11));
            assert_eq!(table.remove_id(15), Some(15));
            assert_eq!(runs_of(&table), [0, 1]);
            table.clear();
            assert_eq!(pool.counts().used, 0);
        }
    }

    /// A walk finds the rows of a run by counting and reads no row's link past the last: with every
    /// link of the run cut, and the last row's leading back to the first, it hands out each row once.
    /// Turned red by a step that reads a link inside the run, or one past the table's last row.
    #[test]
    fn a_walk_counts_the_rows_of_a_run() {
        let space = pool_of::<Keyed<u32>>(8).space();
        let mut head = PooledRows::<Keyed<u32>, 8>::new();
        let mut table = lent(&mut head, &space);
        let pool = table.space.0.expect("lent a pool");
        let ids = |table: &LentRows<'_, Keyed<u32>, 8>| -> Vec<u64> {
            table.iter().map(|(id, _)| id).collect()
        };
        table.bind_within(1, 1, 8).unwrap();
        let first = table.raw.first_row().expect("a row");
        pool.links().set_next(first, Some(first));
        assert_eq!(ids(&table), [1], "the row alone");
        pool.links().set_next(first, None);
        for id in [2, 3, 4, 9, 7] {
            table.bind_within(id, id as u32, 8).unwrap();
        }
        assert_eq!(run_of(&table), 3);
        let last = first + 5;
        for at in first..first + 3 {
            pool.links().set_next(at, None);
        }
        pool.links().set_next(last, Some(first));
        assert_eq!(ids(&table), [1, 2, 3, 4, 9, 7]);
        for at in first..first + 3 {
            pool.links().set_next(at, Some(at + 1));
        }
        pool.links().set_next(last, None);
        table.clear();
    }

    /// Whichever rows a retain lets go of, of a run and of the rows past it, it is handed each row
    /// once and the rest are held in their order, found by their ids and walked again. Turned red by a
    /// walk whose count of the run is lost with a row let go of behind it, or that goes back to one.
    #[test]
    fn a_retain_lets_go_of_any_rows_of_a_run_and_past_it() {
        const IDS: [u64; 6] = [1, 2, 3, 4, 9, 7];
        let pool = pool_of::<Keyed<u32>>(8);
        let space = pool.space();
        for kept in 0..1_u32 << IDS.len() {
            let mut head = PooledRows::<Keyed<u32>, 8>::new();
            let mut table = lent(&mut head, &space);
            for id in IDS {
                table.bind_within(id, id as u32, 8).unwrap();
            }
            assert_eq!(run_of(&table), 3, "CONTROL: a run and two rows past it");
            let mut handed = Vec::new();
            let mut keep = |row: &NonNull<u8>| {
                // SAFETY: a row handed to a retain holds an item, which starts with its id.
                handed.push(unsafe { row.cast::<u64>().read() });
                (kept >> (handed.len() - 1)) & 1 != 0
            };
            let shape = <Keyed<u32> as RowKind>::SHAPE;
            // SAFETY: the space is the table's, whose items need no drop.
            unsafe {
                table
                    .raw
                    .retain(table.space, shape, None, Accept::new(&mut keep))
            };
            assert_eq!(handed, IDS, "{kept:#b}");
            let model: Vec<u64> = (0..IDS.len())
                .filter(|at| (kept >> at) & 1 != 0)
                .map(|at| IDS[at])
                .collect();
            let held: Vec<u64> = table.iter().map(|(id, _)| id).collect();
            assert_eq!(held, model, "{kept:#b}");
            for id in IDS {
                assert_eq!(table.get_id(id).is_some(), model.contains(&id), "{kept:#b}");
            }
            table.clear();
            assert_eq!(pool.counts().used, 0);
        }
    }

    /// The ids a peer counts up are found by counting, all of them, and a row taken out ends the
    /// run before it or starts it one row later, the rows past it still found; an id behind a gap
    /// joins no run, and a table emptied and filled again counts anew. Turned red by a run a bind does
    /// not lengthen, or one a row taken out does not end (id 5 is then looked for where 4 lay).
    #[test]
    fn a_peers_ids_in_order_are_found_by_counting() {
        let pool = pool_of::<Keyed<u32>>(8);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, 8>::new();
        let mut table = lent(&mut head, &space);
        let value = |id: u64| id as u32 * 10;
        for round in 0..3u64 {
            let first = round * 100 + 1;
            for past in 0..8 {
                table.bind_within(first + past, value(past), 8).unwrap();
                assert_eq!(u64::from(run_of(&table)), past, "round {round}");
            }
            let holds = |table: &LentRows<'_, Keyed<u32>, 8>, held: &[u64]| {
                for past in 0..9 {
                    let found = table.get_id(first + past).copied();
                    let expected = held.contains(&past).then(|| value(past));
                    assert_eq!(found, expected, "round {round}, {past} of {held:?}");
                }
                assert_eq!(table.get_id(first - 1), None);
            };
            holds(&table, &[0, 1, 2, 3, 4, 5, 6, 7]);
            assert_eq!(table.remove_id(first + 3), Some(30));
            assert_eq!(runs_of(&table), [2, 3], "one ends before the row taken out");
            holds(&table, &[0, 1, 2, 4, 5, 6, 7]);
            assert_eq!(table.remove_id(first), Some(0));
            assert_eq!(run_of(&table), 1, "it starts with the next row");
            holds(&table, &[1, 2, 4, 5, 6, 7]);
            assert_eq!(table.remove_id(first + 7), Some(70));
            assert_eq!(run_of(&table), 1, "a row past it was not of it");
            table.bind_within(first + 8, 80, 8).unwrap();
            assert_eq!(run_of(&table), 1, "a row past others joins none");
            assert_eq!(table.get_id(first + 8), Some(&80));
            table.clear();
            assert_eq!((table.len(), pool.counts().used), (0, 0));
        }
        table.bind_within(7, 70, 8).unwrap();
        table.bind_within(9, 90, 8).unwrap();
        assert_eq!(run_of(&table), 0, "8 was skipped");
        assert_eq!((table.get_id(8), table.get_id(9)), (None, Some(&90)));
    }

    /// Two tables of one pool that bind the same ids turn about each find their own rows: the slots
    /// of a table's rows then do not count up with their ids. So does one whose rows follow another
    /// table's, and one that takes the slots a table let go. Turned red by a run that asks the ids
    /// alone.
    #[test]
    fn two_tables_of_one_pool_find_their_own_rows() {
        let space = pool_of::<Keyed<u32>>(12).space();
        let mut heads = [
            PooledRows::<Keyed<u32>, 12>::new(),
            PooledRows::<Keyed<u32>, 12>::new(),
        ];
        let [first, second] = &mut heads;
        let (mut first, mut second) = (lent(first, &space), lent(second, &space));
        for id in 1..=3u64 {
            first.bind_within(id, id as u32, 12).unwrap();
            second.bind_within(id, 100 + id as u32, 12).unwrap();
        }
        assert_eq!((run_of(&first), run_of(&second)), (0, 0), "turn about");
        for id in 4..=6u64 {
            second.bind_within(id, 100 + id as u32, 12).unwrap();
        }
        for id in 1..=7u64 {
            let own = |last: u64, base: u32| (id <= last).then(|| base + id as u32);
            assert_eq!(first.get_id(id).copied(), own(3, 0), "id {id}");
            assert_eq!(second.get_id(id).copied(), own(6, 100), "id {id}");
        }
        first.clear();
        for id in 1..=6u64 {
            first.bind_within(id, 200 + id as u32, 12).unwrap();
        }
        for id in 1..=6u64 {
            assert_eq!(first.get_id(id).copied(), Some(200 + id as u32));
            assert_eq!(second.remove_id(id), Some(100 + id as u32));
            assert_eq!(first.get_id(id).copied(), Some(200 + id as u32));
        }
        assert!(second.is_empty());
    }

    /// Whatever ids are bound, looked up and let go of in whatever order, a table holds what a list
    /// of pairs does, in the order they came: over ids that ascend, that repeat and that do not
    /// ascend, by rows taken out first, last and between, and by a retain that lets go of some.
    /// Turned red by a row taken out that leaves the last row named, or the first linked, wrong.
    #[test]
    fn a_table_holds_what_a_list_of_pairs_holds() {
        const ROWS: usize = 6;
        let pool = pool_of::<Keyed<u32>>(ROWS);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, ROWS>::new();
        let mut table = lent(&mut head, &space);
        let mut model: Vec<(u64, u32)> = Vec::new();
        // A linear congruential step: the same choices on every run.
        let mut state = 7u32;
        let mut draw = |below: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) % below
        };
        let mut newest = 0u64;
        let (mut unordered, mut longest) = (0u32, 0u16);
        for step in 0..4_000u32 {
            let ascending = draw(4) != 0;
            let id = if ascending {
                newest + 1
            } else {
                u64::from(draw(newest as u32 + 2))
            };
            if draw(5) < 3 {
                let held = model.iter().position(|(at, _)| *at == id);
                let bound = table.bind_within(id, step, ROWS);
                match held {
                    Some(at) => {
                        assert_eq!(bound.unwrap(), Some(model[at].1), "step {step}");
                        model[at].1 = step;
                    }
                    None if model.len() < ROWS => {
                        assert_eq!(bound.unwrap(), None, "step {step}");
                        model.push((id, step));
                        newest = newest.max(id);
                    }
                    None => assert!(bound.is_err(), "step {step}: full"),
                }
            } else {
                let id = match model.len() {
                    0 => id,
                    held => model[draw(held as u32) as usize].0,
                };
                let at = model.iter().position(|(at, _)| *at == id);
                assert_eq!(
                    table.remove_id(id),
                    at.map(|at| model.remove(at).1),
                    "step {step}"
                );
            }
            assert_eq!(
                table.iter().map(|(id, v)| (id, *v)).collect::<Vec<_>>(),
                model,
                "step {step}"
            );
            for id in 0..=newest + 1 {
                let held = model.iter().find(|(at, _)| *at == id).map(|(_, v)| v);
                assert_eq!(table.get_id(id), held, "step {step}, id {id}");
            }
            longest = longest.max(run_of(&table));
            unordered += u32::from(!model.is_sorted_by_key(|(id, _)| *id));
            if model.is_empty() {
                newest = 0;
            }
        }
        assert!(
            unordered > 100,
            "the steps reach tables out of order: {unordered}"
        );
        assert!(longest > 1, "the steps reach tables of a run: {longest}");
    }

    /// The most rows a lookup of an id `table` holds passes: the depth of its tree. Every row of the
    /// table is reached by its own id, and is linked after that of the next lower one. None of a table
    /// whose rows hang in no tree.
    fn deepest<const N: usize>(table: &LentRows<'_, Keyed<u32>, N>) -> Option<usize> {
        let (links, first) = (table.space.0?.links(), table.raw.first_row()?);
        if !RawRows::hung(links, first) {
            return None;
        }
        let mut walk = RawWalk::over(table.raw, table.space);
        let mut deepest = 1;
        let mut ids = Vec::new();
        while let Some((place, _)) = walk.step() {
            // SAFETY: a row of the table, which starts with its id.
            let id = unsafe { id_of(links, place.at) };
            let (passed, way) =
                crate::slot_map::finds::of(|| RawRows::way(links, first, id, EVERY_BIT));
            assert_eq!(way.at, place.at, "id {id}");
            deepest = deepest.max(passed);
            ids.push(id);
        }
        let least = (0..ids.len()).min_by_key(|at| ids[*at]).expect("a row");
        ids.rotate_left(least);
        assert!(ids.is_sorted(), "linked round in their order: {ids:?}");
        Some(deepest)
    }

    /// Whatever ids two tables of one pool bind, look up and let go of in whatever order,
    /// each holds what a map of its own does and hands out each of its rows once, over ids both hold,
    /// by a retain that lets go of some, and by a table given back whole; a full pool refuses a new
    /// id and rebinds a held one. The steps meet tables of many rows hung and tables of few not, and
    /// a table hung whose rows became few, and the least id of any range that a value's own word takes is
    /// that of the map. Turned red by a row whose ways, bit or link the one that stands for it does not
    /// take (`RawRows::unhang`), by one hung in another place than its id's (`RawRows::gap`), or that a
    /// retain passes by.
    #[test]
    fn tables_of_many_rows_hold_what_maps_hold() {
        use std::collections::BTreeMap;
        const ROWS: usize = 48;
        let pool = pool_of::<Keyed<u32>>(ROWS);
        let space = pool.space();
        let mut heads = [
            PooledRows::<Keyed<u32>, ROWS>::new(),
            PooledRows::<Keyed<u32>, ROWS>::new(),
        ];
        let mut models = [BTreeMap::<u64, u32>::new(), BTreeMap::new()];
        // A linear congruential step: the same choices on every run.
        let mut state = 11u32;
        let mut draw = |below: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) % below
        };
        let (mut full, mut kept_some) = (0u32, 0u32);
        let (mut hung_many, mut hung_few, mut walked) = (0u32, 0u32, 0u32);
        for step in 0..20_000u32 {
            let which = draw(2) as usize;
            let held = models[0].len() + models[1].len();
            let (head, model) = (&mut heads[which], &mut models[which]);
            let mut table = lent(head, &space);
            // Ids apart by a power of two leave bits no two part by, so the tree passes some over.
            let id = u64::from(draw(40)) << (4 * draw(3));
            match draw(200) {
                0 => {
                    table.clear();
                    model.clear();
                }
                1..=4 => {
                    let by = 2 + draw(3);
                    let mut seen = Vec::new();
                    // SAFETY: the space is the table's, and its kind's items need no drop.
                    unsafe {
                        table.raw.retain(
                            table.space,
                            <Keyed<u32> as RowKind>::SHAPE,
                            <Keyed<u32> as RowKind>::DROP,
                            Accept::new(&mut |row: &NonNull<u8>| {
                                let id = row.cast::<u64>().read();
                                seen.push(id);
                                !id.is_multiple_of(u64::from(by))
                            }),
                        );
                    }
                    seen.sort_unstable();
                    assert_eq!(seen, model.keys().copied().collect::<Vec<_>>());
                    model.retain(|id, _| *id % u64::from(by) != 0);
                    kept_some += u32::from(!model.is_empty() && model.len() < seen.len());
                }
                5..=109 => {
                    let bound = table.bind_within(id, step, ROWS);
                    if model.contains_key(&id) || held < ROWS {
                        assert_eq!(bound.unwrap(), model.insert(id, step), "step {step}");
                    } else {
                        assert!(bound.is_err(), "step {step}: full");
                        full += 1;
                    }
                }
                _ => assert_eq!(table.remove_id(id), model.remove(&id), "step {step}"),
            }
            for (head, model) in heads.iter_mut().zip(&models) {
                let table = lent(head, &space);
                let mut rows: Vec<_> = table.iter().map(|(id, value)| (id, *value)).collect();
                rows.sort_unstable();
                assert_eq!(
                    rows,
                    model.iter().map(|(id, v)| (*id, *v)).collect::<Vec<_>>(),
                    "step {step}"
                );
                for id in (0..40).flat_map(|id| [id, id << 4, id << 8]) {
                    assert_eq!(table.get_id(id), model.get(&id), "step {step}, id {id}");
                }
                let from = u64::from(draw(40)) << (4 * draw(3));
                let end = from.saturating_add(u64::from(draw(600)));
                for takes in [1, 3] {
                    assert_eq!(
                        table.least_id(from..=end, |value| value.is_multiple_of(takes)),
                        model
                            .range(from..=end)
                            .find(|(_, value)| value.is_multiple_of(takes))
                            .map(|(id, value)| (*id, value)),
                        "step {step}, {from} to {end}"
                    );
                }
                match deepest(&table) {
                    Some(_) if table.len() > usize::from(WALKED_ROWS) => hung_many += 1,
                    Some(_) => hung_few += 1,
                    None => walked += 1,
                }
            }
            assert_eq!(pool.counts().used, models[0].len() + models[1].len());
        }
        assert!(full > 100, "the steps fill the pool: {full}");
        assert!(kept_some > 50, "the steps retain some: {kept_some}");
        assert!(
            hung_many > 100 && hung_few > 100 && walked > 100,
            "the steps meet each table: {hung_many}, {hung_few}, {walked}"
        );
    }

    /// A table given back returns every row it held, those its pool's tables share among them, whether
    /// its rows were a run, lay past one or hung in a tree: a table takes as many again. Turned red by
    /// a clear that counts a shared row as one of the table's own (`RawRows::clear`), or that follows the
    /// links of a tree past its last row.
    #[test]
    fn a_table_given_back_returns_the_shared_rows_it_took() {
        // The table takes the whole pool, near half of it rows the pool's tables share, so what one
        // shape does not give back leaves too few for the third.
        const ROWS: usize = OWN_ROWS + 14;
        let pool = pool_of::<Keyed<u32>>(ROWS);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, ROWS>::new();
        let mut table = lent(&mut head, &space);
        type Ids = fn(u64) -> u64;
        let shapes: [(&str, Ids); 3] = [
            ("a run", |at| at),
            ("two runs", |at| at + 100 * (at / 20)),
            ("a tree", |at| 3 * at),
        ];
        for (shape, id) in shapes {
            for at in 0..ROWS as u64 {
                assert!(table.bind_within(id(at), 0, ROWS).is_ok(), "{shape}: {at}");
            }
            let first = table.raw.first_row().expect("a row");
            assert_eq!(
                RawRows::hung(pool.pool.links(), first),
                shape == "a tree",
                "CONTROL: {shape}"
            );
            assert_eq!(pool.counts().used, ROWS, "CONTROL: {shape}");
            table.clear();
            assert_eq!((table.len(), pool.counts().used), (0, 0), "{shape}");
        }
    }

    /// A drop that panics as its table is given back leaves the table of no row and drops no item a
    /// second time: the rows after it are held by no table. Turned red by a clear that names a row while
    /// its item is dropped (`RawRows::clear`).
    #[test]
    fn a_drop_that_panics_leaves_the_table_it_was_given_back_from_empty() {
        struct Item(Rc<core::cell::Cell<u32>>);
        impl Drop for Item {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
                assert!(self.0.get() != 2, "the second item's drop panics");
            }
        }
        let drops = Rc::new(core::cell::Cell::new(0));
        let space = pool_of::<Seq<Item>>(4).space();
        let mut head = PooledRows::<Seq<Item>, 4>::new();
        let mut table = lent(&mut head, &space);
        for _ in 0..3 {
            assert!(table.push(Item(Rc::clone(&drops))).is_ok());
        }
        let cleared = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| table.clear()));
        assert!(cleared.is_err(), "CONTROL: a drop panicked");
        assert_eq!((table.len(), drops.get()), (0, 2));
        table.clear();
        assert_eq!(drops.get(), 2, "none is dropped again");
    }

    /// The items of a table whose rows hang in a tree are each dropped once, whether a retain, a
    /// removal of any of them or the table given back whole lets go of them, though a row stands in
    /// another's place meanwhile. Turned red by a retain that passes by the row that stands in the
    /// place of one it let go of, or that goes on from the one let go of (`RawRows::detach`).
    #[test]
    fn the_items_of_a_hung_table_are_dropped_once() {
        const ROWS: usize = 40;
        for keep in 0..8u64 {
            let pool = pool_of::<Keyed<(u64, Rc<()>)>>(ROWS);
            let space = pool.space();
            let mut head = PooledRows::<Keyed<(u64, Rc<()>)>, ROWS>::new();
            let mut table = lent(&mut head, &space);
            let item = Rc::new(());
            // Ids that count down are no run.
            for id in (1..=ROWS as u64).rev() {
                table
                    .bind_within(id, (id, Rc::clone(&item)), ROWS)
                    .expect("room");
            }
            assert!(
                RawRows::hung(pool.pool.links(), table.raw.first_row().unwrap()),
                "CONTROL: hung"
            );
            // SAFETY: the space is the table's, and the drop its kind's.
            unsafe {
                table.raw.retain(
                    table.space,
                    <Keyed<(u64, Rc<()>)> as RowKind>::SHAPE,
                    <Keyed<(u64, Rc<()>)> as RowKind>::DROP,
                    Accept::new(&mut |row: &NonNull<u8>| row.cast::<u64>().read() % 8 != keep),
                );
            }
            assert_eq!(Rc::strong_count(&item), 1 + table.len());
            for id in (1..=ROWS as u64).step_by(3) {
                let held = table.remove_id(id).map(|value| value.0);
                assert_eq!(held, (id % 8 != keep).then_some(id));
            }
            assert_eq!(Rc::strong_count(&item), 1 + table.len());
            for (id, value) in table.iter() {
                assert_eq!(id, value.0, "each under its own id");
            }
            table.clear();
            assert_eq!(Rc::strong_count(&item), 1);
            assert_eq!(pool.counts().used, 0);
        }
    }

    /// Each value of a table whose rows hang in a tree stays where it lies as the others go, the first
    /// row and those that others hang under among them, and is found by its id. Turned red by a removal
    /// that moves an item into the place of the one taken out, or by a row whose ways or whose place
    /// under another the one that stands for it does not take (`RawRows::unhang`).
    #[test]
    fn a_value_stays_where_it_lies_as_other_rows_leave_the_tree() {
        const ROWS: u64 = 40;
        for start in 0..ROWS {
            let pool = pool_of::<Keyed<u64>>(ROWS as usize);
            let space = pool.space();
            let mut head = PooledRows::<Keyed<u64>, { ROWS as usize }>::new();
            let mut table = lent(&mut head, &space);
            // Ids that count down are no run.
            for id in (1..=ROWS).rev() {
                table.bind_within(id, id, ROWS as usize).expect("room");
            }
            assert!(
                RawRows::hung(pool.pool.links(), table.raw.first_row().unwrap()),
                "CONTROL: hung"
            );
            let lies: Vec<_> = (1..=ROWS)
                .map(|id| core::ptr::from_ref(table.get_id(id).expect("bound")))
                .collect();
            // Every seventh, round and round: 7 and 40 share no factor.
            let order = (0..ROWS).map(|step| (start + step * 7) % ROWS + 1);
            let mut held: Vec<u64> = (1..=ROWS).collect();
            for gone in order {
                assert_eq!(table.remove_id(gone), Some(gone));
                held.retain(|id| *id != gone);
                assert_eq!(table.iter().count(), held.len());
                for id in &held {
                    let value = table.get_id(*id).expect("still bound");
                    assert_eq!(*value, *id);
                    assert_eq!(core::ptr::from_ref(value), lies[*id as usize - 1], "{id}");
                }
            }
            assert_eq!((table.len(), pool.counts().used), (0, 0));
        }
    }

    /// Rows hang in a tree once more of them than a walk is cheap over lie past the run, whether they
    /// were bound there or a row let go of cut the run before them; a run of any length stays one.
    /// Turned red by a table that hangs by its count alone, or that asks at a bind alone.
    #[test]
    fn a_table_hangs_its_rows_once_many_lie_past_its_run() {
        const ROWS: usize = 64;
        let many = u64::from(WALKED_ROWS);
        let pool = pool_of::<Keyed<u32>>(ROWS);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, ROWS>::new();
        let mut table = lent(&mut head, &space);
        for id in 1..=ROWS as u64 {
            table.bind_within(id, id as u32, ROWS).unwrap();
        }
        assert_eq!((run_of(&table), deepest(&table)), (63, None), "one run");
        // As many rows lie past the 47 before it as a walk is cheap over.
        assert_eq!(table.remove_id(48), Some(48));
        assert_eq!((run_of(&table), deepest(&table)), (46, None));
        assert_eq!(table.remove_id(47), Some(47));
        assert_eq!((run_of(&table), deepest(&table)), (45, None));
        assert_eq!(table.remove_id(40), Some(40));
        assert!(deepest(&table).is_some(), "22 rows lie past the run");
        table.clear();
        // Ids that count up by two are no run past the first.
        for id in 0..=many {
            table.bind_within(2 * id, id as u32, ROWS).unwrap();
        }
        assert_eq!(deepest(&table), None, "{many} rows lie past the first");
        table.bind_within(100, 100, ROWS).unwrap();
        assert_eq!(deepest(&table), None, "a bind asks before it adds");
        table.bind_within(102, 102, ROWS).unwrap();
        assert!(deepest(&table).is_some());
        for id in 0..=many {
            assert_eq!(table.get_id(2 * id), Some(&(id as u32)));
        }
        assert_eq!(
            (table.get_id(100), table.get_id(102)),
            (Some(&100), Some(&102))
        );
        assert_eq!(table.get_id(1), None);
    }

    /// A table of 1,024 ids that count up is found in by the logarithm of its rows once every other
    /// one is let go of, and one of ids alike in all but their high bits by no more rows than an id
    /// has bits and the first. The CONTROL is that every id is found. Turned red by a way that passes a
    /// row for each bit the ids share, or by a row let go of that leaves a line behind.
    #[test]
    fn an_id_among_many_rows_is_found_in_few_steps() {
        const ROWS: usize = 1_024;
        let pool = pool_of::<Keyed<u32>>(ROWS);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, ROWS>::new();
        let mut table = lent(&mut head, &space);
        for id in 1..=ROWS as u64 {
            table.bind_within(id, id as u32, ROWS).unwrap();
        }
        assert!(table.bind_within(5_000, 0, ROWS).is_err(), "full");
        for id in (1..=ROWS as u64).step_by(2) {
            assert_eq!(table.remove_id(id), Some(id as u32));
        }
        let steps = deepest(&table).expect("hung");
        assert!(steps <= 12, "{steps}");
        for id in 1..=ROWS as u64 {
            let held = (id % 2 == 0).then_some(id as u32);
            assert_eq!(table.get_id(id).copied(), held, "CONTROL");
        }
        table.clear();
        assert_eq!(pool.counts().used, 0);
        for bit in 0..64u32 {
            table.bind_within(1u64 << bit, bit, ROWS).unwrap();
        }
        let steps = deepest(&table).expect("hung");
        assert!(steps <= 65, "{steps}");
        for bit in 0..64u32 {
            assert_eq!(table.get_id(1u64 << bit), Some(&bit), "CONTROL");
        }
    }

    /// What one of many senders declared under ids far apart is taken out in their order for a few
    /// lookups each, whatever the others hold in the same table, whose rows stay. A build that reads the
    /// table for each row takes the product of the two: 300 times 1,200 here. Turned red by a walk that
    /// reads a row of another sender's, or one it took no row from (`RawRows::least_row`).
    #[test]
    fn one_senders_rows_are_taken_out_for_a_lookup_each() {
        const EACH: u64 = 300;
        const ROWS: usize = 4 * EACH as usize;
        let id = |sender: u64, nth: u64| (sender << 32) | (nth * 1_000_003);
        let pool = pool_of::<Keyed<u32>>(ROWS);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, ROWS>::new();
        let mut table = lent(&mut head, &space);
        for nth in (0..EACH).rev() {
            for sender in 1..=4 {
                table.bind_within(id(sender, nth), 0, ROWS).expect("room");
            }
        }
        let (steps, taken) = crate::slot_map::finds::of(|| {
            let mut taken = Vec::new();
            let mut from = id(2, 0);
            while let Some((at, _)) = table.least_id(from..=id(3, 0) - 1, |_| true) {
                taken.push(at);
                assert!(table.remove_id(at).is_some());
                from = at + 1;
            }
            taken
        });
        assert!(taken.iter().copied().eq((0..EACH).map(|nth| id(2, nth))));
        assert!(steps < 128 * EACH as usize, "{steps}");
        let left =
            [1, 3, 4].map(|sender| (0..EACH).all(|nth| table.get_id(id(sender, nth)).is_some()));
        assert_eq!((left, table.len()), ([true; 3], ROWS - EACH as usize));
    }

    /// A walk that asks for each row past the last it was answered finds it by the one way to that
    /// last, whatever ids the rows hang by. Turned red by a walk that looks for the id after the last,
    /// which no row holds, by a way to where it would lie and one to the row before it
    /// (`RawRows::least_row`).
    #[test]
    fn a_walk_finds_the_row_after_the_last_by_one_way() {
        const ROWS: usize = 256;
        let pool = pool_of::<Keyed<u32>>(ROWS);
        let space = pool.space();
        for apart in [1, 7, 1 << 32] {
            let mut head = PooledRows::<Keyed<u32>, ROWS>::new();
            let mut table = lent(&mut head, &space);
            // Bound out of the order they are read in, so they are no run.
            for nth in (1..=ROWS as u64).rev() {
                table.bind_within(nth * apart, 0, ROWS).expect("room");
            }
            let (links, first) = (pool.pool.links(), table.raw.first_row().expect("a row"));
            assert!(RawRows::hung(links, first), "CONTROL");
            let mut last = apart;
            for nth in 2..=ROWS as u64 {
                let (way, _) =
                    crate::slot_map::finds::of(|| RawRows::way(links, first, last, EVERY_BIT));
                let (reads, found) = crate::slot_map::finds::of(|| {
                    let found = table.least_id(last + 1..=u64::MAX, |_| true);
                    found.map(|(id, _)| id)
                });
                assert_eq!(found, Some(nth * apart));
                assert_eq!(reads, way + 1, "the row {nth}, {apart} apart");
                last = nth * apart;
            }
            assert_eq!(table.least_id(last + 1..=u64::MAX, |_| true), None);
            table.clear();
        }
    }

    /// The values a table is asked of are those of the range from its least id on, each once, until one
    /// is taken, whether its rows are runs or hang in a tree, and a range past the greatest has none.
    /// Turned red by a walk that goes round past the greatest id or hands a value again
    /// (`RawRows::least_row`).
    #[test]
    fn a_least_id_is_asked_of_the_values_in_their_order() {
        const ROWS: usize = 40;
        let pool = pool_of::<Keyed<u64>>(ROWS);
        let space = pool.space();
        for (many, hung) in [(8, false), (ROWS as u64, true)] {
            let mut head = PooledRows::<Keyed<u64>, ROWS>::new();
            let mut table = lent(&mut head, &space);
            for id in (1..=many).rev() {
                table.bind_within(10 * id, 10 * id, ROWS).expect("room");
            }
            let first = table.raw.first_row().expect("a row");
            assert_eq!(RawRows::hung(pool.pool.links(), first), hung, "CONTROL");
            let asked = |from: u64, end: u64, takes: u64| {
                let mut asked = Vec::new();
                let found = table.least_id(from..=end, |value| {
                    asked.push(*value);
                    *value == takes
                });
                (found.map(|(id, _)| id), asked)
            };
            assert_eq!(asked(15, 55, 40), (Some(40), std::vec![20, 30, 40]));
            assert_eq!(asked(15, 40, 0), (None, std::vec![20, 30, 40]));
            let last = 10 * many;
            assert_eq!(asked(last, u64::MAX, 0), (None, std::vec![last]));
            assert_eq!(asked(last + 1, u64::MAX, 0), (None, Vec::new()));
            assert_eq!(asked(0, 9, 0), (None, Vec::new()));
            table.clear();
        }
    }

    /// How many rows each member of a group holds in a table is what a list of them counts, whatever is
    /// bound, let go of or passed by a retain, in tables whose rows are runs, hang in a tree or go from
    /// one to the other, beside rows of ids a table numbers itself, and at whichever address the member said
    /// it. Turned red by a row hung or taken
    /// out uncounted (`RawRows::recount`), by a count left with a row that is none of the two least, or
    /// by a run read past another member's first id (`RawRows::held_of`).
    #[cfg(feature = "session-multicast")]
    #[test]
    fn a_members_rows_are_counted_whatever_comes_and_goes() {
        use std::collections::BTreeSet;
        const ROWS: usize = 96;
        const MANY: u64 = 600;
        const BOUND: usize = MANY as usize + 1;
        let shape = <Keyed<u32> as RowKind>::SHAPE;
        // A linear congruential step: the same choices on every run.
        let mut state = 5u32;
        let mut draw = |below: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) % below
        };
        let pool = pool_of::<Keyed<u32>>(ROWS);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, ROWS>::new();
        let mut model = BTreeSet::<u64>::new();
        let (mut hung, mut walked) = (0u32, 0u32);
        for step in 0..20_000u32 {
            let mut table = lent(&mut head, &space);
            let low = u64::from(draw(30)) << (8 * draw(3));
            let id = match draw(4) {
                0 => crate::wire_id::MEMBER_IDS_END + low,
                // At one of two addresses of the member.
                member => {
                    let address = u64::from(draw(2)) << crate::wire_id::ADDRESS_SHIFT;
                    sender_entity_id(u64::from(member), low) | address
                }
            };
            match draw(400) {
                0 => {
                    table.clear();
                    model.clear();
                }
                1..=4 => {
                    let by = u64::from(2 + draw(3));
                    // SAFETY: the space is the table's, and its kind's items need no drop.
                    unsafe {
                        let mut keep =
                            |row: &NonNull<u8>| !row.cast::<u64>().read().is_multiple_of(by);
                        (table.raw).retain(table.space, shape, None, Accept::new(&mut keep));
                    }
                    model.retain(|id| id % by != 0);
                }
                5..=219 => {
                    let bound = table.bind_within(id, step, ROWS);
                    if model.len() < ROWS || model.contains(&id) {
                        assert!(bound.is_ok(), "step {step}");
                        model.insert(id);
                    }
                }
                _ => assert_eq!(table.remove_id(id).is_some(), model.remove(&id)),
            }
            for member in 1..=4 {
                let held = (model.iter())
                    .filter(|id| entity_member(**id) == Some(member))
                    .count();
                // SAFETY: the pool is the table's, of the keyed kind.
                let counted = unsafe { table.raw.held_of(pool.pool.links(), member) };
                assert_eq!(usize::from(counted), held, "step {step}, member {member}");
            }
            match table.raw.first_row() {
                Some(first) if RawRows::hung(pool.pool.links(), first) => hung += 1,
                _ => walked += 1,
            }
        }
        assert!(hung > 1_000 && walked > 1_000, "{hung}, {walked}");

        // More than one byte counts, and back.
        let pool = pool_of::<Keyed<u32>>(BOUND);
        let space = pool.space();
        let mut head = PooledRows::<Keyed<u32>, BOUND>::new();
        let mut table = lent(&mut head, &space);
        table
            .bind_within(sender_entity_id(1, 9), 0, BOUND)
            .expect("room");
        let id = |nth: u64| sender_entity_id(2, 7 * nth);
        // SAFETY: as above.
        let counted = |table: &LentRows<'_, Keyed<u32>, BOUND>| unsafe {
            [1, 2].map(|member| table.raw.held_of(pool.pool.links(), member))
        };
        for nth in (1..=MANY).rev() {
            table.bind_within(id(nth), 0, BOUND).expect("room");
            assert_eq!(counted(&table), [1, (MANY - nth) as u16 + 1]);
        }
        for nth in 1..=MANY {
            assert!(table.remove_id(id(nth)).is_some());
            assert_eq!(counted(&table), [1, (MANY - nth) as u16]);
        }
    }

    /// What each of the peers of one table takes of the rows its pool shares, one asking after the
    /// other until it is refused: a member of a group fewer than eight times what is left, whether it is
    /// alone there or not, so that the next finds some; and a link's peer the same by whichever ids its
    /// table holds what it declares, or every row where no other comes beside it. Turned red by a table
    /// whose members are counted as one (`RawRows::past_of_one`), or by a lone peer held back.
    #[cfg(all(feature = "peer-row-pools", feature = "session-multicast"))]
    #[test]
    fn each_member_of_a_group_is_a_peer_by_the_rule_of_the_shared_rows() {
        const SHARED: usize = 90;
        const ROWS: usize = OWN_ROWS + SHARED;
        // The ids count up, in runs, or lie apart, in a tree.
        for apart in [1, 1_000_003] {
            let holds = |lone: bool, asks: &[(&dyn Fn(u64) -> u64, u64)]| -> Vec<u64> {
                let pool = pool_of::<Keyed<u32>>(ROWS);
                pool.pool
                    .share(SHARED, if lone { u16::MAX } else { SHARED_WEIGHT });
                let space = pool.space();
                let mut head = PooledRows::<Keyed<u32>, ROWS>::new();
                let mut table = lent(&mut head, &space);
                (asks.iter())
                    .map(|(id, most)| {
                        (1..=*most)
                            .take_while(|nth| table.bind_within(id(*nth), 0, ROWS).is_ok())
                            .count() as u64
                    })
                    .collect()
            };
            let of = |member: u64| move |nth: u64| sender_entity_id(member, nth * apart);
            let (one, two) = (of(1), of(2));
            // Eight ninths of the shared rows, and the rows kept for the table.
            assert_eq!(holds(false, &[(&one, 200), (&two, 200)]), [96, 10]);
            let again = |nth: u64| two(nth + 1);
            assert_eq!(
                holds(false, &[(&two, 1), (&one, 200), (&again, 200)]),
                [1, 96, 9],
                "each by what it holds itself"
            );
            let link = |nth: u64| nth * apart;
            let unnumbered = |nth: u64| crate::wire_id::MEMBER_IDS_END + nth;
            for (lone, most) in [(false, 96), (true, 106)] {
                let held = holds(lone, &[(&unnumbered, 20), (&link, 200)]);
                assert_eq!(held, [20, most - 20], "a link's peer, lone: {lone}");
            }
        }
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

    /// The tables of every policy answer the same: an inline sequence is a `RowList` as a pooled
    /// one is, lent its space, in push order.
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
        let pool = pool_of::<Seq<u32>>(8).space();
        let mut pooled = PooledRows::<Seq<u32>, 8>::new();
        let expected = exercise(&mut inline);
        assert_eq!(expected, [10, 30]);
        assert_eq!(exercise(lent(&mut pooled, &pool)), expected);
    }
}
