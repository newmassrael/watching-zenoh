// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The application's half of a session whose shape the build fixes, laid out as a field of the
//! session's region (`crate::region::StateRegion`) instead of lent from an arena: the half and the
//! rows of the faces' sets. The application's half is lent its rows, the bytes the session's
//! image lays out after its head from the half's own description ([`app_row_bytes`]), by the
//! writes that description folds to, and handed the region's key arena at the open
//! (`RegistryRegion::open`), and held to the session's limits as it is bound
//! (`RegistryRegion::bind`); a face's set is written over its place and handed the
//! region's key arena as the face is made (`sets::SetSource::build`), the dial role's among them. A
//! build of this form takes no face beside its dial role's (`listen` and `group` lay their arena
//! out at the open), so the region holds one face's row.
//!
//! The half lies in a `MaybeUninit` field: the region's drop does not drop it. Its handle
//! ([`RegionField`]) does, so the session state that holds the handles lets each go in the state's
//! order, as values it held by value would go.

#[cfg(not(wz_face_spans))]
use core::mem::size_of;
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};
use wz_capi_port::EngineCallbacks;

#[cfg(wz_rows_late)]
use wz_session_core::bounded::{commit_laid_out, late_room};
use wz_session_core::bounded::{
    laid_out_bytes, write_laid_out, LaidLine, LaidLines, LayoutRefused, RegionLines, ZeroEmpty,
};
use wz_session_core::key_arena::{KeySpace, LentKeys};
#[cfg(wz_rows_late)]
use wz_session_core::late_commit::{LateRef, OpenCommit};
use wz_session_core::limits::SessionLimits;
use wz_session_core::session_tables::{TableRows, SESSION_TABLE_LINES};
use wz_session_core::slot_observer::SLOT_OBSERVER_LINES;

#[cfg(all(test, feature = "std", not(wz_face_spans)))]
use super::FaceRow;
use super::{App, AppHold};
#[cfg(not(wz_face_spans))]
use super::{FacePlace, FaceTable, FACE_SETS};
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

/// The bytes of the rows the application's half of callback set `Abi` lays out, from its own
/// description ([`app_lines`]): what the session's image lays out for them after its head
/// (`crate::image::take_with_arena`), so each set's rows are its own size. A constant of the set's
/// types, folded by the build, so it is the image's static layout and not a row of the arena's
/// plan, which holds only what the open's config sizes: a call at run time would build and walk
/// the whole description at every open, and a row of the plan a lend at every open.
#[inline(always)]
pub(crate) const fn app_row_bytes<Abi: EngineCallbacks>() -> usize {
    const {
        let folded = laid_out_bytes(app_lines::<Abi>().seq_lines());
        assert!(folded.is_ok(), "{}", LayoutRefused::of(&folded));
        match folded {
            Ok(bytes) => bytes,
            Err(_) => 0,
        }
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

/// The application's half of a session of the build's shape, a field of the session's region, and,
/// for a session of its dial role's face alone, the places of its table of faces. The half's rows
/// lie in the session's image after its head (`RegistryRegion::open`); where faces come and go a
/// face's place and its set's rows lie together in a block of the arena after the head
/// (`wz_face_spans`, `super::Sets::face_table`), so the region keeps none of either.
pub(crate) struct RegistryRegion<Rec, Abi: EngineCallbacks> {
    app: MaybeUninit<AppHold<Abi>>,
    /// The places of the session's table of faces, each holding the engine's record `Rec` of its
    /// face beside the face's row, its set columns written where it lies before the region is
    /// placed; the table writes the rest as a face takes the place (`Self::faces`).
    #[cfg(not(wz_face_spans))]
    sets: [MaybeUninit<FacePlace<Rec>>; FACE_SETS],
    #[cfg(wz_face_spans)]
    _records: core::marker::PhantomData<fn() -> Rec>,
}

// SAFETY: `MaybeUninit`s, valid as any bytes and dropped by nothing, and a marker of no bytes.
unsafe impl<Rec, Abi: EngineCallbacks> ZeroEmpty for RegistryRegion<Rec, Abi> {}

impl<Rec, Abi: EngineCallbacks> RegistryRegion<Rec, Abi> {
    /// The writes of the open over the application's half: its description folded by the build,
    /// each column's span a constant, in the room its lines have.
    const APP_LAID_ROOM: &'static LaidLines<APP_LINE_ROOM> = &{
        let folded = LaidLines::of(app_lines::<Abi>().seq_lines());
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
    /// the half and neither moved nor given back while it stands.
    pub(crate) unsafe fn open(at: NonNull<Self>, keys: KeySpace, rows: NonNull<u8>) {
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
        // referenced alone, their rows lying apart from them.
        unsafe {
            let app = &mut *half.cast::<AppHold<Abi>>();
            app.tables.keep_keys_in(LentKeys::from(keys));
        }
    }

    /// The most rows of a table of the half that waits for its pages (`commit-rows`): an open that
    /// guarantees so many leaves none of them waiting.
    #[cfg(wz_rows_late)]
    pub(in crate::engine) const LATE_ROOM: usize = late_room(Self::APP_LAID);

    /// Commit the rows the open lent the half of the placed registry region at `at`
    /// ([`Self::open`]): of each table its first `kept`, and what lies beside the tables' rows,
    /// the rest of each a chunk at a time as the table first adds a row there. `false` when the
    /// memory has no page to give, and then the open is refused.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` [`Self::open`] lent the rows `rows_at` bytes into the
    /// block at `block`, whose pages `account` commits, before any table adds a row; the block and
    /// its account stand while the half does.
    #[cfg(wz_rows_late)]
    pub(in crate::engine) unsafe fn commit_rows(
        at: NonNull<Self>,
        (block, account): (NonNull<u8>, LateRef),
        rows_at: usize,
        kept: usize,
    ) -> bool {
        // SAFETY: the caller's contract: a field of a region at a pointer that is not null, lent
        // its rows by these very writes, and the block is the account's.
        unsafe {
            let half = addr_of_mut!((*at.as_ptr()).app).cast::<u8>();
            let mut walk = OpenCommit::new(block, rows_at, account);
            commit_laid_out(
                NonNull::new_unchecked(half),
                Self::APP_LAID,
                rows_at,
                kept,
                &mut walk,
            ) && walk.finish(rows_at.saturating_add(app_row_bytes::<Abi>()))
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

impl<Rec: 'static, Abi: EngineCallbacks> RegistryRegion<Rec, Abi> {
    /// The session's table of its faces over the places of the placed registry region at `at`,
    /// none held, `sets` building each face's set as the face takes a place: the dial role's face
    /// takes the first as its record is made.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` the region's open made (`StateRegion::place`), whose
    /// places are reached by nothing else and neither move nor are given back before the table is
    /// dropped.
    #[cfg(not(wz_face_spans))]
    pub(in crate::engine) unsafe fn faces(at: NonNull<Self>, sets: super::Sets) -> FaceTable<Rec> {
        // SAFETY: the caller's contract; the places are an array of `FACE_SETS` places, each
        // aligned for one and a place's size apart, inside the region.
        unsafe {
            let places = NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).sets)).cast::<u8>();
            FaceTable::made_by(
                wz_session_core::face_table::Strided::over(
                    places,
                    size_of::<FacePlace<Rec>>(),
                    FACE_SETS,
                ),
                sets,
            )
        }
    }

    /// The row of the first place of the registry region at `at`: the dial role's face's.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` the region's open made (`StateRegion::place`).
    #[cfg(all(test, feature = "std", not(wz_face_spans)))]
    pub(in crate::engine) unsafe fn dial_set(at: NonNull<Self>) -> NonNull<FaceRow> {
        // SAFETY: the caller's contract; a field of a value at a pointer that is not null is not
        // null either, and the row is a column of the first of the places.
        unsafe {
            let place = addr_of_mut!((*at.as_ptr()).sets).cast::<FacePlace<Rec>>();
            NonNull::new_unchecked(addr_of_mut!((*place).row).cast::<FaceRow>())
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::super::FaceRow;
    use super::*;
    use crate::arena::{AllocatorMemory, ArenaPlan, PlanShape, SessionArena};
    use crate::region::StateRegion;
    #[cfg(wz_face_spans)]
    use core::mem::size_of;
    use core::ptr::addr_of;

    /// A region whose engine keeps a record of some bytes beside each face's row, so the dial
    /// role's set lies past a record as an engine's does.
    type Region = StateRegion<[usize; 3], wz_capi_port::PortCallbacks>;

    /// A zeroed region of callback set `Abi`, its engine's record of a face as `Region`'s, and an
    /// arena of the bytes its application's half's rows take alone; given back when dropped.
    struct RegionOf<Abi: EngineCallbacks> {
        region: NonNull<StateRegion<[usize; 3], Abi>>,
        rows: SessionArena,
    }

    /// A zeroed `Region` and the arena of its half's rows.
    type Block = RegionOf<wz_capi_port::PortCallbacks>;

    impl<Abi: EngineCallbacks> RegionOf<Abi> {
        fn zeroed() -> Self {
            let layout = std::alloc::Layout::new::<StateRegion<[usize; 3], Abi>>();
            // SAFETY: the layout is of a type of some bytes.
            let block = unsafe { std::alloc::alloc_zeroed(layout) };
            Self {
                region: NonNull::new(block.cast()).expect("the test allocator answers"),
                rows: SessionArena::of_bytes(app_row_bytes::<Abi>(), &AllocatorMemory)
                    .expect("the host has the memory"),
            }
        }

        /// Place the region, its application's half lent its rows from the arena.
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
            // SAFETY: the caller's contract; the region is zeroed and this test's alone, and it
            // and the arena's span stand until the region is dropped.
            unsafe { StateRegion::place(self.region, limits, rows) }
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
                    std::alloc::Layout::new::<StateRegion<[usize; 3], Abi>>(),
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
        let times = wz_session_core::link_life::LinkTimes {
            open_timeout_ms: 1_000,
            redial_ms: None,
            dial_look_ms: 10,
            accept_timeout_ms: 1_000,
            open_retry: wz_session_core::link_life::OpenRetry::Once,
            pace: wz_session_core::link_life::PaceRule::PICO,
            reconnect: wz_session_core::link_life::Reconnect::AT_ONCE,
            holds_retried_endpoint: false,
        };
        // SAFETY: the row's face is written once, which makes it whole; it is dropped once, in
        // place, and the block goes back with the layout it was given with.
        unsafe {
            FaceRow::write_face(
                row,
                super::super::DIAL_FACE,
                times,
                wz_session_core::link_life::LinkRole::Dial,
                1,
            );
            core::ptr::drop_in_place(row);
            std::alloc::dealloc(block, layout);
        }
    }

    /// Placed, the region's registry holds the application's tables at the rows the plan of the
    /// build's client counts. Turned red by a line of the registry's description at the wrong
    /// offset, or by rows of a count the plan does not lend.
    #[test]
    fn a_placed_registry_holds_the_rows_the_builds_plan_counts() {
        let shape =
            PlanShape::dial_only(0, 1024, &wz_session_core::policy::SessionPolicy::defaults());
        let plan = ArenaPlan::planned(shape, &SessionLimits::BUILD).expect("the build's client");
        let rows = plan.tables();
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
        let shape =
            PlanShape::dial_only(0, 1024, &wz_session_core::policy::SessionPolicy::defaults());
        let plan = ArenaPlan::planned(shape, &SessionLimits::BUILD).expect("the build's client");
        let (rows, zero) = (plan.tables(), TableRows::BUILD);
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
            ("queries", rows.pending_queries, zero.pending_queries),
            ("snapshots", rows.pending_snapshots, zero.pending_snapshots),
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
        let shape =
            PlanShape::dial_only(0, 1024, &wz_session_core::policy::SessionPolicy::defaults());
        let plan = ArenaPlan::planned(shape, &limits).expect("the build's client");
        let mut block = Block::zeroed();
        // SAFETY: the block is a zeroed `Region` this test alone reaches; the half bound is
        // dropped before it (declared after it).
        let (keys, mut app) = unsafe {
            let keys = block.place(&limits);
            let app =
                RegistryRegion::bind(Region::registry_at(block.region), &limits, &plan.tables());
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
        type Places = wz_capi_port::NoPlaces;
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
        use wz_capi_port::{SubscriberSink, WireKey};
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
        let shape =
            PlanShape::dial_only(0, 1024, &wz_session_core::policy::SessionPolicy::defaults());
        let plan = ArenaPlan::planned(shape, &limits).expect("the build's client");
        let mut block = RegionOf::<BigCallbacks>::zeroed();
        // SAFETY: the block is a zeroed region this test alone reaches; the half bound is dropped
        // before it (declared after it).
        let mut app = unsafe {
            block.place(&limits);
            RegistryRegion::bind(
                StateRegion::registry_at(block.region),
                &limits,
                &plan.tables(),
            )
        };
        // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
        let sink = unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
        let declared = app.tables.declare_subscriber(
            "demo/region/big",
            Locality::Any,
            KeyForm::default(),
            crate::engine::SubscriberRow::<BigCallbacks>::new(
                WireKey::literal().into_anchor(),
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

    /// Where faces come and go the head keeps no place of a face: its registry is the same bytes
    /// whatever the engine's record of a face is, a face's place lying with its set's rows in the
    /// arena. Turned red by a head that lays the places of the table of faces out again.
    #[cfg(wz_face_spans)]
    #[test]
    fn a_head_whose_faces_come_and_go_keeps_no_place_of_a_face() {
        assert_eq!(
            size_of::<RegistryRegion<[usize; 3], wz_capi_port::PortCallbacks>>(),
            size_of::<RegistryRegion<[u8; 4096], wz_capi_port::PortCallbacks>>(),
            "no record of a face lies in the head"
        );
    }

    #[cfg(not(wz_face_spans))]
    /// The region's placed registry with its application's half bound, the sets of its places
    /// and the key arena they keep their keys in: what a test makes a face's set from.
    struct Placed {
        app: RegionField<AppHold<wz_capi_port::PortCallbacks>>,
        sets: super::super::Sets,
        keys: KeySpace,
        block: Block,
    }

    #[cfg(not(wz_face_spans))]
    impl Placed {
        fn new(limits: SessionLimits) -> Self {
            let shape =
                PlanShape::dial_only(0, 1024, &wz_session_core::policy::SessionPolicy::defaults());
            let plan = ArenaPlan::planned(shape, &limits).expect("the build's client");
            let mut block = Block::zeroed();
            // SAFETY: the block is a zeroed `Region` this test alone reaches; the half bound and
            // the sets made are dropped before it (`Placed`'s fields' order).
            unsafe {
                let keys = block.place(&limits);
                let registry = Region::registry_at(block.region);
                Self {
                    app: RegistryRegion::bind(registry, &limits, &plan.tables()),
                    sets: super::super::Sets::region(keys, limits),
                    keys,
                    block,
                }
            }
        }

        /// The row of the dial role's place, its set made there by the region's source.
        fn make_dial_set(&mut self) -> *mut FaceRow {
            // SAFETY: the first place of the placed region, reached by this test alone; a
            // `RowHold` is its row.
            let row = unsafe { RegistryRegion::dial_set(Region::registry_at(self.block.region)) };
            // SAFETY: as above: the row's place is a `RowHold`'s, whose set is made over it.
            self.sets.make_set(0, unsafe {
                &mut *row.as_ptr().cast::<MaybeUninit<super::super::RowHold>>()
            });
            row.as_ptr()
        }

        /// Write the face at `row` whole: its number and a life.
        fn write_face(row: *mut FaceRow) {
            let times = wz_session_core::link_life::LinkTimes {
                open_timeout_ms: 1_000,
                redial_ms: None,
                dial_look_ms: 10,
                accept_timeout_ms: 1_000,
                open_retry: wz_session_core::link_life::OpenRetry::Once,
                pace: wz_session_core::link_life::PaceRule::PICO,
                reconnect: wz_session_core::link_life::Reconnect::AT_ONCE,
                holds_retried_endpoint: false,
            };
            // SAFETY: the row's set columns were made; its number and life are written once.
            unsafe {
                FaceRow::write_face(
                    row,
                    super::super::DIAL_FACE,
                    times,
                    wz_session_core::link_life::LinkRole::Dial,
                    1,
                );
            }
        }

        /// Declare to the face at `row` its peer's subscriber `sub` of `key`.
        fn declare(&mut self, row: *mut FaceRow, sub: u64, key: &str) {
            use wz_session_core::declare_build::build_declare_subscriber;
            // SAFETY: the row's peer's tables are whole, reached by this call alone.
            let peer = unsafe { FaceRow::peer_at(row) };
            let declare = build_declare_subscriber(
                wz_session_core::policy::DeclareQosExt::Stamped,
                sub,
                0,
                Some(key),
            )
            .expect("a declaration");
            let views = peer.views_mut();
            self.app.remote_subscribers.dispatch_declare(
                views.remote.into_subscribers(),
                &declare.body,
                views.subscribers.shared().mapping_spaces(),
            );
        }
    }

    #[cfg(not(wz_face_spans))]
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
        Placed::write_face(row);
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

    #[cfg(not(wz_face_spans))]
    /// A face that goes leaves its place's set to the next face's: the set made again at the place
    /// holds nothing the face before declared, and keeps a declaration of its own. Turned red by a
    /// build that writes the set over what the last face left (its subscriber is still held).
    #[test]
    fn the_next_face_at_a_place_finds_its_set_empty() {
        let mut placed = Placed::new(SessionLimits::BUILD);
        let row = placed.make_dial_set();
        Placed::write_face(row);
        placed.declare(row, 1, "demo/region/first");
        // SAFETY: the row is whole and dropped once, in place, as its face goes.
        unsafe { core::ptr::drop_in_place(row) };
        let row = placed.make_dial_set();
        Placed::write_face(row);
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

    #[cfg(not(wz_face_spans))]
    /// A face's tables keep every key through their set's one handle and give each back through it
    /// as the face goes: the region's key arena holds no key of the face after. Turned red by a
    /// table that keeps a key past its set (a block stays used).
    #[test]
    fn a_face_that_goes_gives_its_keys_back_through_its_sets_handle() {
        let mut placed = Placed::new(SessionLimits::BUILD);
        let before = placed.keys.counts().used;
        let row = placed.make_dial_set();
        Placed::write_face(row);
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
}
