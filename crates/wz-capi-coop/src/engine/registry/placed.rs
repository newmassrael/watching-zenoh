// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The application's half of a session whose shape the build fixes, laid out as a field of the
//! session's region (`crate::region::StateRegion`) instead of lent from an arena: the half and the
//! rows of the faces' sets. The application's half is lent its rows, the bytes the session's
//! image lays out after its arena from the half's own description ([`app_row_bytes`]), by the
//! writes that description folds to, and handed the region's key arena at the open
//! (`RegistryRegion::open`), and held to the session's limits as it is bound
//! (`RegistryRegion::bind`); a face's set is written over its place and handed the
//! region's key arena as the face is made (`sets::SetSource::build`), the dial role's among them. A
//! face's place lies in its row, which the engine holds (`direct::FaceSlots`), so the region holds
//! none.
//!
//! The half lies in a `MaybeUninit` field: the region's drop does not drop it. Its handle
//! ([`RegionField`]) does, so the session state that holds the handles lets each go in the state's
//! order, as values it held by value would go.

use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};
use wz_capi_port::EngineCallbacks;

#[cfg(wz_rows_late)]
use wz_heap::late_commit::{LateRef, OpenCommit};
#[cfg(feature = "commit-rows")]
use wz_session_core::bounded::{commit_laid_out, late_room};
use wz_session_core::bounded::{
    first_rows_meet, laid_out_bytes, write_laid_out, FirstRowsMeet, LaidLine, LaidLines,
    LayoutRefused, RegionLines, ZeroEmpty, ARENA_ALIGN,
};
use wz_session_core::key_arena::{KeySpace, LentKeys};
use wz_session_core::limits::SessionLimits;
use wz_session_core::session_tables::{TableRows, SESSION_TABLE_LINES};
use wz_session_core::slot_observer::SLOT_OBSERVER_LINES;

use super::{App, AppHold};
use crate::arena::TABLES_BESIDE;
use crate::engine::CoopTables;
use crate::region::RegionField;

/// The description of the application's half of callback set `Abi` from its start: its watchers'
/// lines and its tables', each set's handle among them. What the open's writes are folded from
/// ([`RegistryRegion::APP_LAID`]), each column lent the rows of the build's bound of it.
const fn app_lines<Abi: EngineCallbacks>() -> RegionLines<APP_LINE_ROOM> {
    let app = core::mem::offset_of!(AppHold<Abi>, app);
    RegionLines::EMPTY.with(&App::<Abi>::places(app), 0).with(
        &CoopTables::<Abi>::places(app.wrapping_add(core::mem::offset_of!(App<Abi>, tables))),
        0,
    )
}

/// The room the application's half's description has for its lines ([`app_lines`]).
const APP_LINE_ROOM: usize = SLOT_OBSERVER_LINES + SESSION_TABLE_LINES;

/// The rows of each of the application's tables an open under `limits` commits, a guarantee of every
/// row being all of them.
#[cfg(feature = "commit-rows")]
pub(in crate::engine) const fn rows_kept(limits: &SessionLimits) -> usize {
    match limits.open_committed_rows().most() {
        Some(kept) => kept,
        None => usize::MAX,
    }
}

/// The bytes of the rows the application's half of callback set `Abi` lays out, from its own
/// description ([`app_lines`]): what the session's image lays out for them after its arena
/// (`crate::image::take_with_arena`), so each set's rows are its own size. A constant of the set's
/// types, folded by the build, so it is the image's static layout and not a row of the arena's
/// plan, which holds only what the open's config sizes: a call at run time would build and walk
/// the whole description at every open, and a row of the plan a lend at every open.
#[inline(always)]
pub(crate) const fn app_row_bytes<Abi: EngineCallbacks>() -> usize {
    const {
        let folded = laid_out_bytes(app_lines::<Abi>().seq_lines(), TABLES_BESIDE);
        assert!(folded.is_ok(), "{}", LayoutRefused::of(&folded));
        match folded {
            Ok(bytes) => bytes,
            Err(_) => 0,
        }
    }
}

/// What a session's image lays past its arena (`crate::image::take_with_arena`): the rows of the
/// application's half of callback set `Abi` ([`app_row_bytes`]), and right past them the blocks of
/// the session's keys. The slots its declarations take lie down from the rows' end where the tables
/// lie beside one another ([`TABLES_BESIDE`]) and the keys' texts up from it, so the two meet in one
/// page, and the open leaves up to a page before the rows to say where in it.
pub(crate) struct AfterArena<Abi>(core::marker::PhantomData<Abi>);

impl<Abi: EngineCallbacks> AfterArena<Abi> {
    /// The bytes the place the two meet at is chosen in: the host's page, or a span where the tables
    /// lie apart, which is no choice.
    const PAGE: usize = {
        #[cfg(feature = "host-pages")]
        let page = wz_host_sync::pages::ALIGN;
        #[cfg(not(feature = "host-pages"))]
        let page = ARENA_ALIGN;
        if TABLES_BESIDE {
            page
        } else {
            ARENA_ALIGN
        }
    };

    /// The bytes of their page the keys keep whatever the rows outweigh them by: the block of one key
    /// of the build's longest, so a session's first key takes no page past the one its row lies in.
    /// Half the page where such a block is longer.
    const FIRST_KEY: usize = {
        let half = Self::PAGE >> 1;
        match wz_session_core::key_arena::block_bytes(wz_session_core::caps::MAX_KEYEXPR_BYTES) {
            Some(block) if block < half => block,
            _ => half,
        }
    };

    /// How far into its page the rows end and the keys start: the page parted as the rows and the
    /// build's near keys part their bytes, so the declarations that fill the one fill the other, and the
    /// keys left [`Self::FIRST_KEY`] of it at least; less of it for the rows where a get's first row
    /// and the first of the replies held for it would not lie in one page otherwise
    /// ([`first_rows_meet`]), as a session's first get writes both.
    const MEET: usize = {
        let rows = app_row_bytes::<Abi>() as u64;
        let keys = KeySpace::near_bytes(SessionLimits::BUILD.key_arena_bytes()) as u64;
        let at = match (Self::PAGE as u64)
            .saturating_mul(rows)
            .checked_div(rows.saturating_add(keys))
        {
            Some(at) => at as usize,
            None => 0,
        };
        let most = Self::PAGE.saturating_sub(Self::FIRST_KEY);
        let at = if at < most { at } else { most };
        let at = at & !(ARENA_ALIGN.wrapping_sub(1));
        match first_rows_meet(app_lines::<Abi>().seq_lines()) {
            Some(first) if TABLES_BESIDE => Self::in_one_page(at, first),
            _ => at,
        }
    };

    /// The most bytes of a page the rows may have, `at` at most, for `first`'s two rows to lie in one
    /// page: `at` itself where none leaves the first slots of the tables beside one another in theirs.
    const fn in_one_page(at: usize, first: FirstRowsMeet) -> usize {
        let mut meet = at;
        while meet >= first.beside && meet >= ARENA_ALIGN {
            let into = meet.wrapping_sub(first.past) & Self::PAGE.wrapping_sub(1);
            if into >= first.under && into.saturating_add(first.over) <= Self::PAGE {
                return meet;
            }
            meet = meet.saturating_sub(ARENA_ALIGN);
        }
        at
    }

    /// The bytes past the arena but the keys': the rows, and what the open may leave before them.
    pub(crate) const BYTES: usize = app_row_bytes::<Abi>()
        .saturating_add(Self::PAGE)
        .saturating_sub(ARENA_ALIGN);

    /// The bytes of [`Self::BYTES`] no row of a table takes: what is left before the rows, and past
    /// its own bound beside each table shorter than the longest ([`TABLES_BESIDE`]). No open and no
    /// table writes one of them.
    #[cfg(feature = "memory-rows")]
    pub(crate) const UNUSED: usize = {
        let described = app_lines::<Abi>();
        let mut lines = described.seq_lines();
        let mut left = Self::BYTES;
        while let [line, rest @ ..] = lines {
            left = left.saturating_sub((line.room as usize).saturating_mul(line.stride as usize));
            lines = rest;
        }
        left
    };

    /// Where the rows start in the bytes past the arena, `span`, so that they end [`Self::MEET`]
    /// bytes into a page: at the span itself where the tables lie apart.
    ///
    /// # Safety
    /// [`Self::BYTES`] bytes lie at `span`, on an arena's alignment, in one block.
    pub(in crate::engine) unsafe fn rows_in(span: NonNull<u8>) -> NonNull<u8> {
        if !TABLES_BESIDE {
            return span;
        }
        let end = (span.as_ptr() as usize).wrapping_add(app_row_bytes::<Abi>());
        let left = Self::MEET.wrapping_sub(end) & Self::PAGE.wrapping_sub(1);
        // SAFETY: the caller's contract: less than a page, on a span's alignment as both ends are, so
        // the rows end inside the bytes that count a page less a span before them.
        unsafe { span.add(left) }
    }
}

/// The rows the application's half of callback set `Abi` lays out for the table `count` counts, and
/// the bytes of one over the table's columns, read off the description [`app_row_bytes`] sums
/// ([`app_lines`]): what a report of the session's memory states of them. Watchers of every list
/// are the rows of one table here, as one limit counts each list's.
#[cfg(feature = "memory-rows")]
pub(crate) const fn app_table<Abi: EngineCallbacks>(
    count: wz_session_core::bounded::RowCount,
) -> (usize, usize) {
    let described = app_lines::<Abi>();
    let mut lines = described.seq_lines();
    let (mut rows, mut bytes) = (0, 0_usize);
    while let [line, rest @ ..] = lines {
        if line.count as u8 == count as u8 {
            rows = line.room as usize;
            bytes = bytes.saturating_add(line.stride as usize);
        }
        lines = rest;
    }
    (rows, bytes)
}

/// The application's half of a session of the build's shape, a field of the session's region. The
/// half's rows lie in the session's image, after its arena (`RegistryRegion::open`); a face's place
/// lies in its face's row (`super::FacePlaceStore`), so the region keeps none.
pub(crate) struct RegistryRegion<Rec: wz_session_core::peer_row::PeerParts, Abi: EngineCallbacks> {
    app: MaybeUninit<AppHold<Abi>>,
    _records: core::marker::PhantomData<fn() -> Rec>,
}

// SAFETY: a `MaybeUninit`, valid as any bytes and dropped by nothing, and a marker of no bytes.
unsafe impl<Rec: wz_session_core::peer_row::PeerParts, Abi: EngineCallbacks> ZeroEmpty
    for RegistryRegion<Rec, Abi>
{
}

impl<Rec: wz_session_core::peer_row::PeerParts, Abi: EngineCallbacks> RegistryRegion<Rec, Abi> {
    /// The writes of the open over the application's half: its description folded by the build,
    /// each column's span a constant, in the room its lines have.
    pub(in crate::engine) const APP_LAID_ROOM: &'static LaidLines<APP_LINE_ROOM> = &{
        let folded = LaidLines::of(app_lines::<Abi>().seq_lines(), TABLES_BESIDE);
        assert!(folded.is_ok(), "{}", LayoutRefused::of(&folded));
        match folded {
            Ok(laid) => laid,
            Err(_) => LaidLines::EMPTY,
        }
    };

    /// The writes of the open over the application's half, one for each line of its description
    /// ([`Self::open`]): a `'static` slice of the build's, so the open copies no room of them.
    const APP_LAID: &'static [LaidLine] = Self::APP_LAID_ROOM.as_slice();

    /// Lend the application's half of the zeroed registry region at `at` its rows, `rows`, by the
    /// writes its description folds to ([`Self::APP_LAID`]), and hand its tables the region's key
    /// arena `keys`, to keep the keys of their rows in: what the region's open does before the
    /// half is bound.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` of all zero bytes, which nothing else reaches and which
    /// neither moves nor is given back while the half stands; `keys` is the region's key arena's
    /// space, which outlives the half. `rows` are [`app_row_bytes`] bytes on
    /// [`ARENA_ALIGN`](wz_session_core::bounded::ARENA_ALIGN), zero or not (a column writes each
    /// row before it reads it), of the provenance of the memory they lie in, reached by nothing but
    /// the half and neither moved nor given back while it stands. `sets` are of all zero bytes,
    /// reached by nothing but the half and neither moved nor given back while it stands.
    pub(crate) unsafe fn open(
        at: NonNull<Self>,
        keys: KeySpace,
        #[cfg(all(wz_rows_apart, not(wz_told_at_once)))] sets: NonNull<
            wz_session_core::session_tables::told::RowSets,
        >,
        rows: NonNull<u8>,
    ) {
        // SAFETY: the caller's contract: a field of a region at a pointer that is not null.
        let half = unsafe { addr_of_mut!((*at.as_ptr()).app).cast::<u8>() };
        // SAFETY: the caller's contract: the half is empty at its zero bytes, each write is folded
        // from its description, a column's span or a set's handle of it, and the rows are the
        // bytes the fold takes, aligned, apart from the half and reached by nothing but its
        // sets, the half's place made of the region's pointer and of no reference.
        unsafe {
            write_laid_out(NonNull::new_unchecked(half), Self::APP_LAID, rows);
        }
        // SAFETY: the caller's contract: the half's tables are empty, lent their rows, and are
        // referenced alone, their rows and the sets of them lying apart from them.
        unsafe {
            let app = &mut *half.cast::<AppHold<Abi>>();
            app.tables.keep_keys_in(LentKeys::from(keys));
            #[cfg(all(wz_rows_apart, not(wz_told_at_once)))]
            app.tables.keep_row_sets_at(sets);
        }
    }

    /// The most rows of a table of the half that waits for its pages (`commit-rows`): an open that
    /// guarantees so many leaves none of them waiting.
    #[cfg(feature = "commit-rows")]
    const LATE_ROOM: usize = late_room(Self::APP_LAID);

    /// Whether an open under `limits` leaves rows of a table of the half to commit later: none
    /// without `commit-rows`, whose guarantee alone leaves one.
    #[cfg(feature = "commit-rows")]
    pub(in crate::engine) const fn app_rows_wait(limits: &SessionLimits) -> bool {
        rows_kept(limits) < Self::LATE_ROOM
    }

    /// See the form of a build with `commit-rows`.
    #[cfg(all(wz_rows_late, not(feature = "commit-rows")))]
    pub(in crate::engine) const fn app_rows_wait(_: &SessionLimits) -> bool {
        false
    }

    /// Commit the rows the open lent the half of the placed registry region at `at`
    /// ([`Self::open`]): of each table every row, or with `commit-rows` its first `kept`, and what
    /// lies beside the tables' rows and past them in the block's `bytes`, the rest of each a chunk at
    /// a time as the table first adds a row there, and the far blocks of `keys` as a key first lies
    /// there. `false` when the memory has no page to give, and then the open is refused.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` [`Self::open`] lent the rows [`AfterArena::rows_in`] finds
    /// in `span`, the bytes past the arena in the block at `block`, of `bytes`, whose pages
    /// `account` commits and which is committed up to `span`, before any table adds a row; `keys` are
    /// the region's, whose blocks lie right past the rows; the block and its account stand while the
    /// half does.
    #[cfg(wz_rows_late)]
    pub(in crate::engine) unsafe fn commit_rows(
        at: NonNull<Self>,
        (block, account): (NonNull<u8>, LateRef),
        (span, bytes): (NonNull<u8>, usize),
        keys: KeySpace,
        #[cfg(feature = "commit-rows")] kept: usize,
    ) -> bool {
        let into = |at: NonNull<u8>| (at.as_ptr() as usize).wrapping_sub(block.as_ptr() as usize);
        // SAFETY: the caller's contract: a field of a region at a pointer that is not null, lent
        // its rows by these very writes, and the block is the account's. The walk starts where the
        // block is committed to, so the bytes left before the rows are committed too.
        unsafe {
            let mut walk = OpenCommit::new(block, into(span), account);
            let rows = into(AfterArena::<Abi>::rows_in(span));
            #[cfg(feature = "commit-rows")]
            if !commit_laid_out(
                NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).app).cast::<u8>()),
                Self::APP_LAID,
                rows,
                kept,
                &mut walk,
            ) {
                return false;
            }
            #[cfg(not(feature = "commit-rows"))]
            let _ = at;
            keys.leave_far(&mut walk, rows.wrapping_add(app_row_bytes::<Abi>()))
                && walk.finish(bytes)
        }
    }

    /// Make the placed registry region at `at` the session's application's half and hand back its
    /// handle: its watchers and its tables lent their rows at the open ([`Self::open`]), the
    /// tables held to `tables` and every table to `limits`. Where a session opens under the build's
    /// limits alone, the tables' zero bytes hold them to those and nothing is written.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` the region's open made (`StateRegion::place`), that
    /// nothing else reaches, and that neither moves nor is given back before the
    /// handle is dropped.
    pub(in crate::engine) unsafe fn bind(
        at: NonNull<Self>,
        limits: &SessionLimits,
        tables: &TableRows,
    ) -> RegionField<AppHold<Abi>> {
        // SAFETY: the caller's contract. Every field of the half holds its value already: the
        // application's tables at zero bytes, lent their rows at the open. Their rows are the
        // region's, apart from the half, reached through its sets' handles and by nothing but the
        // tables, and stay where they are while the handle stands.
        unsafe {
            let app = addr_of_mut!((*at.as_ptr()).app).cast::<AppHold<Abi>>();
            let mut app = RegionField::new(NonNull::new_unchecked(app));
            app.limit_to(limits);
            if !SessionLimits::OF_BUILD {
                app.tables.limit_to(tables);
            }
            app
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::super::FaceRow;
    use super::*;
    use crate::arena::{table_rows, AllocatorMemory, AnyMemory, SessionArena};
    use crate::region::StateRegion;
    use core::mem::size_of;
    use core::ptr::addr_of;

    /// A region whose faces' rows keep no link, the dial role's set lying in its peer's row as
    /// an engine's does.
    type Region = StateRegion<super::super::LinklessParts, wz_capi_port::PortCallbacks>;

    /// A zeroed region of callback set `Abi`, its engine's record of a face as `Region`'s, and an
    /// arena of the bytes its application's half's rows and its keys' blocks take alone; given back
    /// when dropped.
    struct RegionOf<Abi: EngineCallbacks> {
        region: NonNull<StateRegion<super::super::LinklessParts, Abi>>,
        rows: SessionArena,
    }

    /// A zeroed `Region` and the arena of its half's rows.
    type Block = RegionOf<wz_capi_port::PortCallbacks>;

    impl<Abi: EngineCallbacks> RegionOf<Abi> {
        fn zeroed() -> Self {
            let layout = std::alloc::Layout::new::<StateRegion<super::super::LinklessParts, Abi>>();
            // SAFETY: the layout is of a type of some bytes.
            let block = unsafe { std::alloc::alloc_zeroed(layout) };
            Self {
                region: NonNull::new(block.cast()).expect("the test allocator answers"),
                rows: SessionArena::of_bytes(
                    app_row_bytes::<Abi>()
                        + wz_session_core::bounded::Arena::span(
                            SessionLimits::BUILD.key_arena_bytes(),
                        )
                        .expect("the build's keys in the address space"),
                    AnyMemory::of(&AllocatorMemory),
                )
                .expect("the host has the memory"),
            }
        }

        /// Place the region, its application's half lent its rows and its keys their blocks from
        /// the arena.
        ///
        /// # Safety
        /// Called once, before anything reaches the region; a half bound over it is dropped
        /// before the region.
        unsafe fn place(&mut self, limits: &SessionLimits) -> KeySpace {
            let rows = self
                .rows
                .arena_mut()
                .lend_span(Some(app_row_bytes::<Abi>()))
                .expect("the arena holds the half's rows");
            let blocks = self
                .rows
                .arena_mut()
                .lend_span(Some(limits.key_arena_bytes()))
                .expect("the arena holds the keys' blocks");
            // SAFETY: the caller's contract; the region is zeroed and this test's alone, and it
            // and the arena's spans stand until the region is dropped.
            unsafe { StateRegion::place(self.region, limits, rows, blocks) }
        }
    }

    impl<Abi: EngineCallbacks> Drop for RegionOf<Abi> {
        fn drop(&mut self) {
            // SAFETY: the region is dropped once, in place (its application's half, never bound,
            // is `MaybeUninit`s the drop leaves alone and hold nothing to give back); then the
            // block goes back with the layout it was given with, and the arena after it.
            unsafe {
                core::ptr::drop_in_place(self.region.as_ptr());
                std::alloc::dealloc(
                    self.region.as_ptr().cast::<u8>(),
                    std::alloc::Layout::new::<StateRegion<super::super::LinklessParts, Abi>>(),
                );
            }
        }
    }

    /// A set written over zero bytes leaves its peer's tables as those bytes, empty, and holds them
    /// to the session's limits, before the region's walk hands them their rows. Turned red by a
    /// set whose peer is not held to `limits` (a quota left at zero bytes admits nothing), or by
    /// peer tables that are not empty at zero bytes.
    #[test]
    fn a_set_over_zero_bytes_holds_its_empty_peer_to_the_sessions_limits() {
        use wz_session_core::limit_binding::Quota;
        let mut limits = SessionLimits::BUILD;
        if limits
            .select_max_peer_keyexpr_aliases(Quota::at_most(2))
            .is_err()
        {
            // A build whose limits keep the build's value alone states no other quota.
            return;
        }
        let layout = std::alloc::Layout::new::<FaceRow>();
        // SAFETY: the layout is of a type of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) };
        let row = NonNull::new(block.cast::<FaceRow>())
            .expect("the test allocator answers")
            .as_ptr();
        // SAFETY: the block holds all zero bytes, aligned for a row, and is reached by this test
        // alone until it is given back; only the peer's tables are referenced before the face is
        // written, as the region's row is until its record is made.
        let peer = unsafe {
            FaceRow::write_set_over_zero(row, &limits);
            FaceRow::peer_at(row)
        };
        assert_eq!(
            peer.subscribers().alias_quota().get(),
            Quota::at_most(2),
            "the peer's tables are held to the session's limits"
        );
        assert_eq!(peer.subscribers().alias_count(), 0);
        assert_eq!(peer.remote_subscribers().declared_count(), 0);
        // SAFETY: the row's set columns are written, which makes it whole; it is dropped once, in
        // place, and the block goes back with the layout it was given with.
        unsafe {
            core::ptr::drop_in_place(row);
            std::alloc::dealloc(block, layout);
        }
    }

    /// The application's rows end where in a page the keys are to start wherever the bytes past the
    /// arena lie, inside those bytes, the page parted so that both have a part of it; where the tables
    /// lie apart they start at the first of those bytes and none is left. Turned red by an end off its
    /// place, by rows that start past the bytes left for them, or by a page given to one side whole.
    #[test]
    fn the_rows_end_where_in_a_page_the_keys_start() {
        type After = AfterArena<wz_capi_port::PortCallbacks>;
        let rows = app_row_bytes::<wz_capi_port::PortCallbacks>();
        const PAGE: usize = 4096;
        let mut memory = std::vec![0_u128; (After::BYTES + PAGE) / ARENA_ALIGN];
        let base = NonNull::from(&mut *memory).cast::<u8>();
        for off in [0, ARENA_ALIGN, PAGE - ARENA_ALIGN] {
            // SAFETY: the bytes past the arena lie in the memory, which no table takes of.
            let (span, at) = unsafe {
                let span = base.add(off);
                (span, After::rows_in(span))
            };
            let left = at.as_ptr() as usize - span.as_ptr() as usize;
            assert!(left + rows <= After::BYTES, "off {off}: {left} bytes left");
            let end = at.as_ptr() as usize + rows;
            if TABLES_BESIDE {
                assert_eq!(end % After::PAGE, After::MEET, "off {off}");
            } else {
                assert_eq!((left, rows), (0, After::BYTES), "off {off}");
            }
        }
        assert_eq!(After::MEET != 0, TABLES_BESIDE, "the tables have a part");
        const { assert!(After::MEET < After::PAGE, "and the keys have the rest") };
    }

    /// Tables that lie apart take the bytes of their own rows and no more than their alignment
    /// between them, and a host that charges for a page as it is committed lays them so, with no page
    /// before them to part. Turned red there by tables laid beside one another, whose shorter ones
    /// leave the places past their bounds to be committed and written by nothing.
    #[test]
    fn a_host_charged_for_each_page_lays_no_place_unused() {
        type Abi = wz_capi_port::PortCallbacks;
        type After = AfterArena<Abi>;
        let lines = app_lines::<Abi>();
        let apart = laid_out_bytes(lines.seq_lines(), false).expect("a region's description");
        let rows: usize = lines
            .seq_lines()
            .iter()
            .map(|line| line.room as usize * line.stride as usize)
            .sum();
        assert!(
            (rows..rows + lines.seq_lines().len() * ARENA_ALIGN).contains(&apart),
            "{rows} bytes of rows in {apart}"
        );
        if cfg!(windows) || !TABLES_BESIDE {
            assert_eq!((app_row_bytes::<Abi>(), After::BYTES), (apart, apart));
        }
    }

    /// The first rows a session's gets take, a pending query's and a held reply's, lie in one page
    /// whatever the tables' limits leave of theirs, and the first slots of the tables beside one
    /// another in the page the keys start in. Turned red by a table of the application's half laid
    /// between the two, by a pending query's table that lies up from its run's start, or by a place
    /// the keys start at chosen without them.
    #[test]
    fn a_gets_first_rows_lie_in_one_page() {
        use wz_session_core::bounded::RowCount;
        type Abi = wz_capi_port::PortCallbacks;
        type After = AfterArena<Abi>;
        let lines = app_lines::<Abi>();
        if !TABLES_BESIDE {
            return;
        }
        let first = first_rows_meet(lines.seq_lines());
        assert!(
            first.is_some() || cfg!(not(feature = "query")),
            "a build that gets has the two"
        );
        let Some(first) = first else {
            return;
        };
        let row = |count: RowCount| {
            let of = lines.seq_lines().iter();
            of.filter(|line| line.count as u8 == count as u8)
                .map(|line| line.stride as usize)
                .sum::<usize>()
        };
        assert_eq!(first.under, row(RowCount::PendingGets));
        assert_eq!(first.over, row(RowCount::HeldReplies));
        let into = After::MEET.wrapping_sub(first.past) % After::PAGE;
        assert!(into >= first.under, "the query's row starts a page before");
        assert!(
            into + first.over <= After::PAGE,
            "the reply's row ends past it"
        );
        // A difference: in a build whose tables lie apart the place is 0, which every length is at
        // or past.
        let left = After::MEET.checked_sub(first.beside);
        assert!(left.is_some(), "and the first declaration's");
    }

    /// The open's walk commits or leaves waiting every byte the reserve did not commit, wherever in a
    /// page the arena ends: with the rows right past it, and with the most a page leaves before them.
    /// Turned red by a walk that starts at the rows, whose sums miss the bytes before them, or by
    /// one that commits the keys' far blocks.
    #[cfg(wz_rows_late)]
    #[test]
    fn the_walk_counts_the_bytes_left_before_the_rows() {
        use core::cell::Cell;
        use wz_heap::late_commit::{LateBlock, PAGE};
        type Abi = wz_capi_port::PortCallbacks;
        type After = AfterArena<Abi>;
        std::thread_local! {
            static COMMITTED: Cell<usize> = const { Cell::new(0) };
        }
        unsafe fn door(_: NonNull<u8>, bytes: usize) -> bool {
            COMMITTED.with(|sum| sum.set(sum.get() + bytes));
            true
        }

        let limits = SessionLimits::BUILD;
        let past = After::BYTES + limits.key_arena_bytes();
        let layout = std::alloc::Layout::from_size_align(PAGE + past, PAGE).expect("a layout");
        let mut most_left = 0;
        for off in (0..PAGE).step_by(ARENA_ALIGN) {
            // SAFETY: a layout of some bytes.
            let base = NonNull::new(unsafe { std::alloc::alloc_zeroed(layout) })
                .expect("the test allocator answers");
            let account = LateBlock::new(door);
            COMMITTED.set(0);
            let region = Block::zeroed();
            // SAFETY: the region and the block are zeroed and this test's alone; the bytes past the
            // arena lie in the block from `off`, the keys' past the rows'; the region goes before
            // the block and its account, no table having added a row.
            let (left, whole) = unsafe {
                let span = base.add(off);
                let rows = After::rows_in(span);
                let blocks = rows.add(app_row_bytes::<Abi>());
                let keys = StateRegion::place(region.region, &limits, rows, blocks);
                let whole = RegistryRegion::commit_rows(
                    Region::registry_at(region.region),
                    (base, LateRef::new(NonNull::from(&account))),
                    (span, off + past),
                    keys,
                    #[cfg(feature = "commit-rows")]
                    1,
                );
                (rows.as_ptr() as usize - span.as_ptr() as usize, whole)
            };
            assert!(whole, "off {off}: the door answers every commit");
            most_left = most_left.max(left);
            let (committed, waiting) = (off + COMMITTED.get(), account.waiting());
            assert!(
                waiting > 0,
                "CONTROL: off {off}: a table has rows past its first page"
            );
            // The far keys wait but for the pages they share with what lies beside them.
            let bytes = limits.key_arena_bytes();
            let far = bytes - KeySpace::near_bytes(bytes);
            assert!(
                waiting + 2 * PAGE > far,
                "off {off}: {waiting} waiting of {far} bytes of far keys"
            );
            assert!(
                committed + waiting >= off + past,
                "off {off}, {left} bytes before the rows: {committed} committed and {waiting} \
                 waiting of {}",
                off + past
            );
            drop(region);
            // SAFETY: given with this layout, back once, the region that names it gone.
            unsafe { std::alloc::dealloc(base.as_ptr(), layout) };
        }
        let most = if TABLES_BESIDE {
            After::PAGE - ARENA_ALIGN
        } else {
            0
        };
        assert_eq!(
            most_left, most,
            "CONTROL: the most the open leaves is walked"
        );
    }

    /// The first key of a session, as long as the build's longest or as half a page holds, lies whole
    /// in the page its rows end in, however far the rows outweigh the keys. Turned red by a page parted
    /// by the two's bytes alone, in a build whose tables take most of them.
    #[test]
    fn a_sessions_first_key_lies_in_the_page_its_rows_end_in() {
        type After = AfterArena<wz_capi_port::PortCallbacks>;
        if !TABLES_BESIDE {
            return;
        }
        let longest = wz_session_core::caps::MAX_KEYEXPR_BYTES.min(After::PAGE / 4);
        let block = wz_session_core::key_arena::block_bytes(longest).expect("a key's block");
        assert!(
            After::MEET + block <= After::PAGE,
            "{} bytes of the page are left of the {block} the key takes",
            After::PAGE - After::MEET
        );
    }

    /// The tables' rows and the session's keys, one against the other in the block, are filled to
    /// their ends, every declaration the build's tables hold and then the key arena to its last block,
    /// and each keeps what it was given. Turned red by a table whose rows reach the keys' first block,
    /// or by tables beside one another that share a slot's bytes.
    #[test]
    fn tables_and_keys_filled_to_their_ends_keep_what_they_were_given() {
        use wz_session_core::locality::Locality;
        use wz_session_core::session_tables::KeyForm;

        let limits = SessionLimits::BUILD;
        let mut block = Block::zeroed();
        // SAFETY: the block is a zeroed `Region` this test alone reaches; the half bound and the
        // keys below are dropped before it (declared after it).
        let (keys, mut app) = unsafe {
            let keys = block.place(&limits);
            let app = RegistryRegion::bind(
                Region::registry_at(block.region),
                &limits,
                &table_rows(&limits).expect("under the build's"),
            );
            (keys, app)
        };
        let mut declared = std::vec![];
        while let Ok(row) = app
            .tables
            .declare_keyexpr(&std::format!("k/{}", declared.len()))
        {
            declared.push(row);
        }
        assert!(declared.len() > 1, "CONTROL: a few keys are declared");
        let mut subscribers = 0;
        loop {
            // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
            let sink = unsafe {
                wz_capi_port::SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None)
            };
            let row = crate::engine::SubscriberRow::<wz_capi_port::PortCallbacks>::new(sink, false);
            let key = std::format!("k/{}", subscribers % declared.len());
            let form = KeyForm::default();
            let made = app
                .tables
                .declare_subscriber(&key, Locality::Any, form, row);
            if made.is_err() {
                break;
            }
            subscribers += 1;
        }
        assert!(subscribers > 1, "CONTROL: a few subscribers are declared");
        let mut held = std::vec![];
        for bytes in [[0xff_u8; 32].as_slice(), &[0xff; 1]] {
            while let Ok(block) = keys.bytes(bytes) {
                held.push(block);
            }
        }
        assert!(!held.is_empty(), "CONTROL: the key arena had room left");
        for (at, row) in declared.iter().enumerate() {
            let kept = app.tables.keyexpr(row.handle).expect("the row stands");
            assert_eq!(kept.key(), std::format!("k/{at}"));
        }
        assert_eq!(app.tables.subscribers().len(), subscribers);
        drop(held);
        drop(app);
        assert_eq!(keys.counts().used, 0, "every key is given back once");
    }

    /// Placed, the region's registry holds the application's tables at the rows the plan of the
    /// build's client counts. Turned red by a line of the registry's description at the wrong
    /// offset, or by rows of a count the plan does not lend.
    #[test]
    fn a_placed_registry_holds_the_rows_the_builds_plan_counts() {
        let rows = table_rows(&SessionLimits::BUILD).expect("the build's own");
        let mut block = Block::zeroed();
        // SAFETY: the block is a zeroed `Region` this test alone reaches, freed after.
        unsafe { block.place(&SessionLimits::BUILD) };
        // SAFETY: the application's half's field of the region, read through its pointer alone.
        let app = unsafe {
            addr_of!((*Region::registry_at(block.region).as_ptr()).app)
                .cast::<AppHold<wz_capi_port::PortCallbacks>>()
        };
        // SAFETY: the application's half, a value at its placed state, referenced alone and not
        // written.
        let app = unsafe { &*app };
        let tables = &app.tables;
        assert_eq!(tables.keyexprs_table().capacity(), rows.keyexprs);
        // A region lays the one table of entities out at the build's bound of every kind the
        // session core's features lay out, each kind held to its own bound when the registry is
        // bound: a region is sized as the build compiles, not as one session's limits read.
        assert_eq!(
            tables.subscribers_table().capacity(),
            wz_session_core::session_tables::SUBSCRIBER_ROWS
        );
        assert!(tables.subscribers().is_empty());
    }

    /// The plan of a session under the build's limits counts each table the rows its zero bytes
    /// hold it to, or none of a kind the build keeps no row of, so an open under those limits
    /// alone has no count to write (`RegistryRegion::bind`). Turned red by a count of the plan
    /// that is not its kind's bound.
    #[test]
    fn the_builds_plan_counts_each_table_the_rows_its_zero_bytes_hold_it_to() {
        let counted = table_rows(&SessionLimits::BUILD).expect("the build's own");
        let (rows, zero) = (counted, TableRows::BUILD);
        assert_eq!(rows.keyexprs, zero.keyexprs);
        assert_eq!(rows.subscribers, zero.subscribers);
        for (kind, counted, held) in [
            ("queryables", rows.queryables, zero.queryables),
            ("history", rows.history_queryables, zero.history_queryables),
            ("tokens", rows.tokens, zero.tokens),
            (
                "liveliness subscribers",
                rows.liveliness_subscribers,
                zero.liveliness_subscribers,
            ),
            ("publishers", rows.publishers, zero.publishers),
            ("queriers", rows.queriers, zero.queriers),
            ("matching", rows.matching_listeners, zero.matching_listeners),
            ("key listeners", rows.key_listeners, zero.key_listeners),
            ("gets", rows.pending_gets, zero.pending_gets),
        ] {
            assert!(
                counted == held || counted == 0,
                "{kind}: the plan counts {counted}, the zero holds {held}"
            );
        }
    }

    /// The application's tables of a region bound after its open keep their keys in the region's
    /// key arena, which the open handed them, and their rows where the region keeps them. Turned
    /// red by an open that hands the tables no key arena (the declaration is refused for room).
    #[test]
    fn a_bound_halfs_tables_keep_their_keys_in_the_regions_key_arena() {
        let limits = SessionLimits::BUILD;
        let mut block = Block::zeroed();
        // SAFETY: the block is a zeroed `Region` this test alone reaches; the half bound is
        // dropped before it (declared after it).
        let (keys, mut app) = unsafe {
            let keys = block.place(&limits);
            let app = RegistryRegion::bind(
                Region::registry_at(block.region),
                &limits,
                &table_rows(&limits).expect("under the build's"),
            );
            (keys, app)
        };
        let before = keys.counts().used;
        assert!(
            app.tables.declare_keyexpr("demo/region/app").is_ok(),
            "the tables keep a key"
        );
        assert!(
            keys.counts().used > before,
            "its key lies in the region's key arena"
        );
        drop(app);
    }

    /// A subscriber's callback of more bytes than the port's sink: what a callback set of an ABI
    /// whose subscribers' rows are larger than the port's holds.
    struct BigSample {
        sink: wz_capi_port::SubscriberSink,
        _wide: [u64; 8],
    }

    impl wz_session_core::callbacks::SampleCallback for BigSample {
        fn hand(&self, sample: &wz_session_core::sink::SampleRef<'_>, shows_timestamp: bool) {
            self.sink.hand(sample, shows_timestamp);
        }
    }

    // The tests' build turns the port's side subscriptions on (`wz-ext-pubsub`'s `engine-host`).
    impl wz_capi_port::PortSample for BigSample {
        fn column_route(&self) -> Option<wz_capi_port::ColumnRoute> {
            None
        }
    }

    /// A callback set whose subscribers' rows are larger than the port's.
    enum BigCallbacks {}

    /// Every other callback is the port's.
    type PortSet = wz_capi_port::PortCallbacks;

    impl wz_session_core::callbacks::AbiCallbacks for BigCallbacks {
        type Sample = BigSample;
        type Liveliness = <PortSet as wz_session_core::callbacks::AbiCallbacks>::Liveliness;
        type Matching = <PortSet as wz_session_core::callbacks::AbiCallbacks>::Matching;
        type Queryable = <PortSet as wz_session_core::callbacks::AbiCallbacks>::Queryable;
        type Reply = <PortSet as wz_session_core::callbacks::AbiCallbacks>::Reply;
        type DeclWatch = <PortSet as wz_session_core::callbacks::AbiCallbacks>::DeclWatch;
    }

    impl wz_capi_port::EngineCallbacks for BigCallbacks {
        type Places = ();
        type FaceListeners = ();
    }

    /// Does nothing with what it is handed: the callback of a row this test never calls.
    unsafe fn hears_nothing(
        _context: *mut core::ffi::c_void,
        _sample: &wz_session_core::sink::SampleRef<'_>,
    ) {
    }

    /// A callback set whose subscribers' rows are larger than the port's lays its application
    /// half's rows out from its own description: they take more bytes than the port's set's, the
    /// half takes every byte of them and no more as it is placed, and it keeps a subscriber in
    /// them. The CONTROL is the port's set, whose half takes its own bytes the same way. Turned red
    /// by rows of one set's size held for every set, or a place that lends a half other bytes than
    /// its own description lays out.
    #[test]
    fn a_larger_callback_set_is_laid_its_own_rows() {
        use wz_capi_port::SubscriberSink;
        use wz_session_core::locality::Locality;
        use wz_session_core::session_tables::KeyForm;

        let port = app_row_bytes::<wz_capi_port::PortCallbacks>();
        let big = app_row_bytes::<BigCallbacks>();
        assert!(big > port, "a larger subscriber's row takes more bytes");
        let limits = SessionLimits::BUILD;
        let mut control = Block::zeroed();
        // SAFETY: the block is a zeroed region this test alone reaches, never bound.
        unsafe { control.place(&limits) };
        assert!(
            control.rows.arena_mut().lend_span(Some(1)).is_err(),
            "CONTROL: the port's half takes its own rows whole"
        );
        let mut block = RegionOf::<BigCallbacks>::zeroed();
        // SAFETY: the block is a zeroed region this test alone reaches; the half bound is dropped
        // before it (declared after it).
        let mut app = unsafe {
            block.place(&limits);
            RegistryRegion::bind(
                StateRegion::registry_at(block.region),
                &limits,
                &table_rows(&limits).expect("under the build's"),
            )
        };
        // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
        let sink = unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
        let declared = app.tables.declare_subscriber(
            "demo/region/big",
            Locality::Any,
            KeyForm::default(),
            crate::engine::SubscriberRow::<BigCallbacks>::new(
                BigSample {
                    sink,
                    _wide: [0; 8],
                },
                false,
            ),
        );
        assert!(declared.is_ok(), "the larger set's half keeps a subscriber");
        drop(app);
        assert!(
            block.rows.arena_mut().lend_span(Some(1)).is_err(),
            "the larger set's half took its own rows whole"
        );
    }

    /// An engine whose row of a face keeps some kilobytes of its link.
    struct WideLink;

    impl wz_session_core::peer_row::PeerParts for WideLink {
        type Row = super::super::RowHold;
        type Told = super::super::Told;
        type Placed = ();
        type Made = core::convert::Infallible;
        type Dial = ();
        type Replay = ();
        type Facts = ();
        type Ingress = [u8; 4096];
        type Lost = ();
        type Slot = ();
        type Words = ();
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = ();
        type Common = ();
        type Life = wz_session_core::link_life::FaceLife;
        type Up = wz_session_core::face_table::FaceUp;
    }

    /// The head keeps no place of a face: its registry is the same bytes whatever the engine's
    /// record of a face is, a face's place lying in its row. Turned red by a head that lays the
    /// places of the table of faces out again.
    #[test]
    fn a_head_keeps_no_place_of_a_face() {
        assert_eq!(
            size_of::<RegistryRegion<super::super::LinklessParts, wz_capi_port::PortCallbacks>>(),
            size_of::<RegistryRegion<WideLink, wz_capi_port::PortCallbacks>>(),
            "no record of a face lies in the head"
        );
    }

    #[cfg(all(not(wz_face_spans), feature = "declare"))]
    /// The region's placed registry with its application's half bound, the sets of its places,
    /// the key arena they keep their keys in and the dial role's row, which an engine keeps beside
    /// the region: what a test makes a face's set from.
    struct Placed {
        app: RegionField<AppHold<wz_capi_port::PortCallbacks>>,
        sets: super::super::Sets,
        keys: KeySpace,
        dial: std::boxed::Box<MaybeUninit<super::super::RowHold>>,
        /// What the sets' tables are held to.
        limits: SessionLimits,
        /// The region the half lies in, given back after it.
        _block: Block,
    }

    #[cfg(all(not(wz_face_spans), feature = "declare"))]
    impl Placed {
        fn new(limits: SessionLimits) -> Self {
            let mut block = Block::zeroed();
            // SAFETY: the block is a zeroed `Region` this test alone reaches; the half bound and
            // the sets made are dropped before it (`Placed`'s fields' order).
            unsafe {
                let keys = block.place(&limits);
                let registry = Region::registry_at(block.region);
                Self {
                    app: RegistryRegion::bind(
                        registry,
                        &limits,
                        &table_rows(&limits).expect("under the build's"),
                    ),
                    sets: super::super::Sets::region(keys),
                    keys,
                    dial: std::boxed::Box::new_uninit(),
                    limits,
                    _block: block,
                }
            }
        }

        /// The row of the dial role's place, its set made there by the region's source.
        fn make_dial_set(&mut self) -> *mut FaceRow {
            self.sets.make_set(&mut self.dial, &self.limits);
            // A `RowHold` is its row.
            self.dial.as_mut_ptr().cast::<FaceRow>()
        }

        /// Declare to the face at `row` its peer's subscriber `sub` of `key`.
        fn declare(&mut self, row: *mut FaceRow, sub: u64, key: &str) {
            use wz_session_core_test_support as fx;
            // SAFETY: the row's peer's tables are whole, reached by this call alone.
            let peer = unsafe { FaceRow::peer_at(row) };
            let declare = fx::stamped(fx::declare(fx::decl_subscriber(sub, 0, Some(key))));
            let views = peer.views_mut();
            self.app.remote_subscribers.dispatch_declare(
                views.remote.into_subscribers(),
                &declare.body,
                views.subscribers.shared().mapping_spaces(),
            );
        }
    }

    #[cfg(all(not(wz_face_spans), feature = "declare"))]
    /// The dial role's set, made by the region's source as its face is, holds its peer's tables to
    /// the session's limits and keeps what its peer declares in the rows the region keeps for the
    /// place, its key in the region's key arena. Turned red by a set whose tables are not placed
    /// over the place's rows (the declaration is refused for room), by tables not joined to the
    /// key arena (no key is kept), or by a peer not held to the limits.
    #[test]
    fn a_set_made_at_its_place_keeps_its_peers_declarations_in_the_regions_rows() {
        use wz_session_core::limit_binding::Quota;
        let mut limits = SessionLimits::BUILD;
        let quota = limits
            .select_max_peer_keyexpr_aliases(Quota::at_most(2))
            .is_ok();
        let mut placed = Placed::new(limits);
        let row = placed.make_dial_set();
        if quota {
            // SAFETY: the row is whole, read alone.
            let peer = unsafe { FaceRow::peer_at(row) };
            assert_eq!(peer.subscribers().alias_quota().get(), Quota::at_most(2));
        }
        let key = "demo/region/k";
        placed.declare(row, 1, key);
        // SAFETY: the row is whole, read alone.
        let peer = unsafe { FaceRow::peer_at(row) };
        assert!(
            peer.remote_subscribers().has_matching(key),
            "the peer's subscriber is held"
        );
        assert_eq!(peer.remote_subscribers().refusals(), 0);
        assert_eq!(peer.remote_subscribers().declared_count(), 1);
        assert_eq!(
            core::mem::size_of_val(&peer.finals),
            0,
            "a face's tables keep no stage of Finals: the plane's rows hold them"
        );
        assert!(
            placed.keys.counts().used > 0,
            "its key is kept in the region's key arena"
        );
        // SAFETY: the row is whole and dropped once, in place.
        unsafe { core::ptr::drop_in_place(row) };
    }

    #[cfg(all(not(wz_face_spans), feature = "declare"))]
    /// A face that goes leaves its place's set to the next face's: the set made again at the place
    /// holds nothing the face before declared, and keeps a declaration of its own. Turned red by a
    /// build that writes the set over what the last face left (its subscriber is still held).
    #[test]
    fn the_next_face_at_a_place_finds_its_set_empty() {
        let mut placed = Placed::new(SessionLimits::BUILD);
        let row = placed.make_dial_set();
        placed.declare(row, 1, "demo/region/first");
        // SAFETY: the row is whole and dropped once, in place, as its face goes.
        unsafe { core::ptr::drop_in_place(row) };
        let row = placed.make_dial_set();
        // SAFETY: the row is whole, read alone.
        let peer = unsafe { FaceRow::peer_at(row) };
        assert_eq!(peer.remote_subscribers().declared_count(), 0);
        assert!(!peer.remote_subscribers().has_matching("demo/region/first"));
        placed.declare(row, 2, "demo/region/next");
        // SAFETY: as above.
        let peer = unsafe { FaceRow::peer_at(row) };
        assert!(
            peer.remote_subscribers().has_matching("demo/region/next"),
            "CONTROL: the set made again keeps its own"
        );
        // SAFETY: as above.
        unsafe { core::ptr::drop_in_place(row) };
    }

    #[cfg(all(not(wz_face_spans), feature = "declare"))]
    /// A face's tables keep every key through their set's one handle and give each back through it
    /// as the face goes: the region's key arena holds no key of the face after. Turned red by a
    /// table that keeps a key past its set (a block stays used).
    #[test]
    fn a_face_that_goes_gives_its_keys_back_through_its_sets_handle() {
        let mut placed = Placed::new(SessionLimits::BUILD);
        let before = placed.keys.counts().used;
        let row = placed.make_dial_set();
        placed.declare(row, 1, "demo/region/kept");
        assert!(
            placed.keys.counts().used > before,
            "CONTROL: the face's subscriber keeps its key"
        );
        // SAFETY: the row is whole and dropped once, in place, as its face goes.
        unsafe { core::ptr::drop_in_place(row) };
        assert_eq!(
            placed.keys.counts().used,
            before,
            "the face gave its key back through its set's handle"
        );
    }

    /// The columns of the application's rows of callback set `PortCallbacks`, each by the count
    /// that sizes it, its room and its row's bytes, where it starts in the block of a
    /// session of an arena of no bytes and the pages it spans, each table as if apart: what names the pages a process
    /// wrote of those rows (`docs/size/steps/listener-face-at-open.md`, section 8). Read with
    /// `--ignored --nocapture` under the features and the limits of the build to read; it asserts
    /// only that the columns sum to the rows' bytes.
    #[test]
    #[ignore = "a measurement: prints where each column of the application's rows lies, by page"]
    fn print_where_each_column_of_the_application_rows_lies() {
        use wz_session_core::bounded::{Arena, Shape};

        const PAGE: usize = 4096;
        let [_, _, rows_at, ..] = crate::engine::image_layout::block_parts(0);
        let mut at = 0_usize;
        for (index, line) in app_lines::<wz_capi_port::PortCallbacks>()
            .seq_lines()
            .iter()
            .enumerate()
        {
            let bytes = match line.shape {
                Shape::Column => Arena::stride_bytes(line.room as usize, line.stride as usize)
                    .expect("within the address space"),
                Shape::Handle | Shape::Seq => 0,
            };
            let from = rows_at + at;
            std::println!(
                "app-row: {index} {:?} {:?} at {from} bytes {bytes} room {} stride {} pages {}-{} \
                 (field at {})",
                line.count,
                line.shape,
                line.room,
                line.stride,
                from / PAGE,
                (from + bytes.max(1) - 1) / PAGE,
                line.seq,
            );
            at += bytes;
        }
        // Tables beside one another take as many slots of each as the longest has.
        let rows = app_row_bytes::<wz_capi_port::PortCallbacks>();
        assert!(
            if TABLES_BESIDE {
                at <= rows
            } else {
                at == rows
            },
            "the columns' {at} bytes are the rows' {rows}"
        );
    }
}
