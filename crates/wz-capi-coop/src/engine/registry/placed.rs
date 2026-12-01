// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The application's half and the legs of the gets of a session whose shape the build fixes, laid
//! out as fields of the session's region (`crate::region::StateRegion`) instead of lent from an
//! arena: the two, the rows of the application's tables, of the faces' sets and of the legs of
//! the session's gets. The application's and the legs' tables are placed over their rows by the
//! region's walk at the open (`place_region`); a face's set is written and placed over its
//! place's rows as the face is made (`sets::SetSource::build`), the dial role's among them. A
//! build of this form takes no face beside its dial role's (`listen` and `group` lay their arena
//! out at the open), so the region holds one face's row.
//!
//! Each of the two lies in a `MaybeUninit` field: the region's drop does not drop it. Its handle
//! ([`RegionField`]) does, so the session state that holds the handles lets each go in the state's
//! order, before the round the session delivers to, as values it held by value would go.

use core::mem::{offset_of, size_of, MaybeUninit};
use core::ptr::{addr_of_mut, NonNull};

use wz_session_core::bounded::{RegionLines, ZeroEmpty};
use wz_session_core::limits::SessionLimits;
use wz_session_core::session_tables::{SessionRows, TableRows};
use wz_session_core::slot_observer::ObserverRegionRows;

#[cfg(not(wz_face_spans))]
use super::described::FaceRowRows;
#[cfg(feature = "query")]
use super::described::{legs_places, LegRows, LEG_LINES};
use super::described::{AppRowsAt, APP_LINES};
#[cfg(test)]
use super::FaceRow;
#[cfg(feature = "query")]
use super::Legs;
use super::{AppHold, CoopSinks, FacePlace, FaceTable, FACE_SETS};
use crate::engine::CoopRows;
use crate::region::RegionField;
#[cfg(not(wz_face_spans))]
use wz_session_core::key_arena::KeySpace;

// SAFETY: each field is rows of `MaybeUninit` (`ZeroEmpty`), holding no value until placed.
#[cfg(not(wz_face_spans))]
unsafe impl ZeroEmpty for FaceRowRows {}

/// The rows of the registry: the application's watchers' and tables', the places of the table of
/// faces, each holding the engine's record `Rec` of its face beside the face's row, the one set's
/// tables' rows, and the legs of the session's gets.
struct RegistryRows<Rec> {
    app: ObserverRegionRows<CoopSinks>,
    tables: SessionRows<CoopRows>,
    /// The places of the session's table of faces, each row's set columns written where it lies
    /// before the region is placed; the table writes the rest as a face takes the place
    /// (`Self::faces`).
    sets: [MaybeUninit<FacePlace<Rec>>; FACE_SETS],
    /// The rows of each place's set, where they lie in the region: a session of its dial role's
    /// face alone. Where faces come and go each set's rows are lent from a span of the arena after
    /// the head (`wz_face_spans`), and the head holds the places and the sets' headers alone.
    #[cfg(not(wz_face_spans))]
    set_rows: [FaceRowRows; FACE_SETS],
    #[cfg(feature = "query")]
    legs: LegRows,
}

// SAFETY: each field is rows of `MaybeUninit` or of `ZeroEmpty` rows, holding no value until placed.
unsafe impl<Rec> ZeroEmpty for RegistryRows<Rec> {}

/// The application's half and the legs of the session's gets of a session of the build's shape
/// and their rows, a field of the session's region. The legs are the state's gets'
/// part (`SessionParts::Gets`), which the state holds by its handle here.
pub(crate) struct RegistryRegion<Rec> {
    app: MaybeUninit<AppHold>,
    #[cfg(feature = "query")]
    gets: MaybeUninit<Legs>,
    rows: RegistryRows<Rec>,
}

// SAFETY: `MaybeUninit`s, valid as any bytes and dropped by nothing, and the rows (`ZeroEmpty`).
unsafe impl<Rec> ZeroEmpty for RegistryRegion<Rec> {}

/// The lines of the legs of the session's gets, none in a build that asks nothing.
#[cfg(feature = "query")]
const GETS_LINES: usize = LEG_LINES;
#[cfg(not(feature = "query"))]
const GETS_LINES: usize = 0;

/// The lines of a [`RegistryRegion`]'s description, at most: the application's half's and the
/// legs'. A set's are walked by its build, as its face is made.
pub(crate) const REGISTRY_REGION_LINES: usize = APP_LINES + GETS_LINES;

impl<Rec> RegistryRegion<Rec> {
    /// The description of a registry region at `at` in a region: the application's half's and the
    /// legs' descriptions over the rows laid out beside them, the lines that place each of their
    /// tables over its rows and hand each its handle to the region's key arena.
    pub(crate) const fn places(at: usize) -> RegionLines<REGISTRY_REGION_LINES> {
        let rows = at.wrapping_add(offset_of!(Self, rows));
        let lines = RegionLines::EMPTY.with(
            &AppHold::places(
                at.wrapping_add(offset_of!(Self, app)),
                AppRowsAt {
                    app: rows.wrapping_add(offset_of!(RegistryRows<Rec>, app)),
                    tables: rows.wrapping_add(offset_of!(RegistryRows<Rec>, tables)),
                },
            ),
            0,
        );
        #[cfg(feature = "query")]
        let lines = lines.with(
            &legs_places(
                at.wrapping_add(offset_of!(Self, gets)),
                rows.wrapping_add(offset_of!(RegistryRows<Rec>, legs)),
            ),
            0,
        );
        lines
    }

    /// Write, where they lie, the parts of the zeroed registry region at `at` whose empty value is
    /// not all zero bytes: the legs of the session's gets with the read of its own queryables'
    /// replies. Asked before the region is placed, which then hands them their rows and the key
    /// arena over what is written here. A face's set is written as the face is made, and a build
    /// that asks no get has no part to write.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` of all zero bytes, aligned, that nothing else reaches.
    #[cfg(feature = "query")]
    pub(crate) unsafe fn write_parts(at: NonNull<Self>) {
        // SAFETY: the caller's contract; the legs are written once, whole, before anything reads
        // them.
        unsafe {
            core::ptr::write(
                addr_of_mut!((*at.as_ptr()).gets).cast::<Legs>(),
                Legs::default(),
            )
        };
    }

    /// Make the placed registry region at `at` the session's application's half and hand back its
    /// handle: the application's tables are held to `tables` and every table to `limits`.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` the region's open placed (`StateRegion::place`), that
    /// nothing else reaches, and that neither moves nor is given back before the
    /// handle is dropped.
    pub(in crate::engine) unsafe fn bind(
        at: NonNull<Self>,
        limits: &SessionLimits,
        tables: &TableRows,
    ) -> RegionField<AppHold> {
        // SAFETY: the caller's contract. Every field of the half holds its value already: the
        // application's tables at zero bytes.
        unsafe {
            let app = addr_of_mut!((*at.as_ptr()).app).cast::<AppHold>();
            let mut app = RegionField::new(NonNull::new_unchecked(app));
            app.limit_to(limits);
            app.tables.limit_to(tables);
            app
        }
    }
}

impl<Rec: 'static> RegistryRegion<Rec> {
    /// The handle of the legs of the session's gets in the placed registry region at `at`, which
    /// the region's open wrote and placed (`StateRegion::place`): the state's gets' part.
    ///
    /// # Safety
    /// As [`Self::bind`]'s, and the handle is made once.
    #[cfg(feature = "query")]
    pub(in crate::engine) unsafe fn gets(at: NonNull<Self>) -> RegionField<Legs> {
        // SAFETY: the caller's contract; a field of a value at a pointer that is not null is not
        // null either.
        unsafe {
            RegionField::new(NonNull::new_unchecked(
                addr_of_mut!((*at.as_ptr()).gets).cast::<Legs>(),
            ))
        }
    }

    /// The session's table of its faces over the places of the placed registry region at `at`,
    /// none held, `sets` building each face's set as the face takes a place: the dial role's face
    /// takes the first as its record is made.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` the region's open placed (`StateRegion::place`), whose
    /// places are reached by nothing else and neither move nor are given back before the table is
    /// dropped.
    pub(in crate::engine) unsafe fn faces(at: NonNull<Self>, sets: super::Sets) -> FaceTable<Rec> {
        // SAFETY: the caller's contract; the places are an array of `FACE_SETS` places, each
        // aligned for one and a place's size apart, inside the region.
        unsafe {
            let places =
                NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).rows.sets)).cast::<u8>();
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

    /// What builds the set of the face at each place of the placed registry region at `at`, over
    /// the rows the region keeps for that place, its keys in `keys`, held to `limits`.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` the region's open placed (`StateRegion::place`), whose
    /// sets' rows nothing but the sets built reaches and which outlives them; `keys` is the
    /// region's key arena's space.
    #[cfg(not(wz_face_spans))]
    pub(in crate::engine) unsafe fn sets(
        at: NonNull<Self>,
        keys: KeySpace,
        limits: SessionLimits,
    ) -> super::Sets {
        // SAFETY: the caller's contract; a field of a value at a pointer that is not null is not
        // null either, and it is an array of `FACE_SETS` rows of sets, one for each place.
        unsafe {
            let rows = NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).rows.set_rows))
                .cast::<FaceRowRows>();
            super::Sets::of(super::sets::SetSource::region(rows, keys, limits))
        }
    }

    /// The row of the first place of the registry region at `at`: the dial role's face's.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` the region's open placed (`StateRegion::place`).
    #[cfg(all(test, not(wz_face_spans)))]
    pub(in crate::engine) unsafe fn dial_set(at: NonNull<Self>) -> NonNull<FaceRow> {
        // SAFETY: the caller's contract; a field of a value at a pointer that is not null is not
        // null either, and the row is a column of the first of the places.
        unsafe {
            let place = addr_of_mut!((*at.as_ptr()).rows.sets).cast::<FacePlace<Rec>>();
            NonNull::new_unchecked(addr_of_mut!((*place).row).cast::<FaceRow>())
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use crate::arena::{ArenaPlan, PlanShape};
    use crate::region::StateRegion;
    use core::ptr::addr_of;
    use wz_session_core::reply_stage::FinalStaging;

    /// A region whose engine keeps a record of some bytes beside each face's row, so the dial
    /// role's set lies past a record as an engine's does.
    type Region = StateRegion<[usize; 3]>;

    /// A zeroed `Region`, given back when dropped.
    struct Block(NonNull<Region>);

    impl Block {
        fn zeroed() -> Self {
            let layout = std::alloc::Layout::new::<Region>();
            // SAFETY: the layout is of a type of some bytes.
            let block = unsafe { std::alloc::alloc_zeroed(layout) };
            Self(NonNull::new(block.cast::<Region>()).expect("the test allocator answers"))
        }
    }

    impl Drop for Block {
        fn drop(&mut self) {
            // SAFETY: the region is dropped once, in place (its application's half and legs, never
            // bound, are `MaybeUninit`s the drop leaves alone and hold nothing to give back);
            // then the block
            // goes back with the layout it was given with.
            unsafe {
                core::ptr::drop_in_place(self.0.as_ptr());
                std::alloc::dealloc(
                    self.0.as_ptr().cast::<u8>(),
                    std::alloc::Layout::new::<Region>(),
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
            peer.subscribers.alias_quota().get(),
            Quota::at_most(2),
            "the peer's tables are held to the session's limits"
        );
        assert_eq!(peer.subscribers.alias_count(), 0);
        assert_eq!(peer.remote_subscribers.declared_count(), 0);
        assert_eq!(peer.finals.owed(), 0);
        let times = wz_session_core::link_life::LinkTimes {
            open_timeout_ms: 1_000,
            redial_ms: None,
            dial_look_ms: 10,
            accept_timeout_ms: 1_000,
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
        let block = Block::zeroed();
        // SAFETY: the block is a zeroed `Region` this test alone reaches, freed after.
        unsafe { Region::place(block.0, &SessionLimits::BUILD) };
        // SAFETY: the application's half's field of the region, read through its pointer alone.
        let app =
            unsafe { addr_of!((*Region::registry_at(block.0).as_ptr()).app).cast::<AppHold>() };
        // SAFETY: the application's half, a value at its placed state, referenced alone and not
        // written.
        let app = unsafe { &*app };
        let tables = &app.tables;
        assert_eq!(tables.keyexprs().capacity(), rows.keyexprs);
        // A region lays the one table of entities out at the build's bound of every kind the
        // session core's features lay out, each kind held to its own bound when the registry is
        // bound: a region is sized as the build compiles, not as one session's limits read.
        assert_eq!(
            tables.subscribers().capacity(),
            wz_session_core::session_tables::SUBSCRIBER_ROWS
        );
        assert!(tables.subscribers().is_empty());
    }

    /// The region's description names no line of a set: a set's tables are placed over its
    /// place's rows, or lent them from its place's span, as its face is made, so the open's walk
    /// reaches neither the places nor their rows. Where faces come and go the head keeps a place
    /// and a set's header for every face the build admits and no row of any. Turned red by a
    /// description that still walks the sets, or by rows of the sets laid out in the head.
    #[test]
    fn the_regions_description_names_no_set() {
        let block = Block::zeroed();
        // SAFETY: the block is a `Region`; its registry's place is read, not reached.
        let registry =
            unsafe { Region::registry_at(block.0) }.as_ptr() as usize - block.0.as_ptr() as usize;
        let rows = registry + core::mem::offset_of!(RegistryRegion<[usize; 3]>, rows);
        let sets = rows + core::mem::offset_of!(RegistryRows<[usize; 3]>, sets);
        let places = sets..sets + size_of::<[MaybeUninit<FacePlace<[usize; 3]>>; FACE_SETS]>();
        #[cfg(not(wz_face_spans))]
        let kept = {
            let set_rows = rows + core::mem::offset_of!(RegistryRows<[usize; 3]>, set_rows);
            set_rows..set_rows + size_of::<[FaceRowRows; FACE_SETS]>()
        };
        for line in Region::DESCRIPTION.seq_lines() {
            assert!(
                !places.contains(&(line.seq as usize)),
                "no set's table is walked"
            );
            #[cfg(not(wz_face_spans))]
            assert!(
                line.room == 0 || !kept.contains(&(line.rows as usize)),
                "no set's rows are walked"
            );
        }
        for key in Region::DESCRIPTION.key_lines() {
            assert!(!places.contains(key), "no set's table is handed the keys");
        }
        // Where faces come and go the registry's rows are the application's and the legs' and the
        // places' alone: a place is its record and its set's header.
        #[cfg(wz_face_spans)]
        assert_eq!(FACE_SETS, crate::arena::MAX_FACE_SETS);
    }

    #[cfg(not(wz_face_spans))]
    /// The region's placed registry with its application's half bound, the sets of its places
    /// and the key arena they keep their keys in: what a test makes a face's set from.
    struct Placed {
        app: RegionField<AppHold>,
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
            let block = Block::zeroed();
            // SAFETY: the block is a zeroed `Region` this test alone reaches; the half bound and
            // the sets made are dropped before it (`Placed`'s fields' order).
            unsafe {
                let keys = Region::place(block.0, &limits);
                let registry = Region::registry_at(block.0);
                Self {
                    app: RegistryRegion::bind(registry, &limits, &plan.tables()),
                    sets: RegistryRegion::sets(registry, keys, limits),
                    keys,
                    block,
                }
            }
        }

        /// The row of the dial role's place, its set made there by the region's source.
        fn make_dial_set(&mut self) -> *mut FaceRow {
            // SAFETY: the first place of the placed region, reached by this test alone; a
            // `RowHold` is its row.
            let row = unsafe { RegistryRegion::dial_set(Region::registry_at(self.block.0)) };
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
            let declare = build_declare_subscriber(sub, 0, Some(key)).expect("a declaration");
            self.app.remote_subscribers.dispatch_declare(
                &mut peer.remote_subscribers,
                &declare.body,
                peer.subscribers.mapping_spaces(),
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
            assert_eq!(peer.subscribers.alias_quota().get(), Quota::at_most(2));
        }
        let key = "demo/region/k";
        placed.declare(row, 1, key);
        // SAFETY: the row is whole, read alone.
        let peer = unsafe { FaceRow::peer_at(row) };
        assert!(
            peer.remote_subscribers.has_matching(key),
            "the peer's subscriber is held"
        );
        assert_eq!(peer.remote_subscribers.refusals(), 0);
        assert_eq!(peer.remote_subscribers.declared_count(), 1);
        assert_eq!(
            peer.finals.has_room(),
            cfg!(feature = "queryable"),
            "the Finals are laid out rows only where the build answers queries"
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
        assert_eq!(peer.remote_subscribers.declared_count(), 0);
        assert!(!peer.remote_subscribers.has_matching("demo/region/first"));
        placed.declare(row, 2, "demo/region/next");
        // SAFETY: as above.
        let peer = unsafe { FaceRow::peer_at(row) };
        assert!(
            peer.remote_subscribers.has_matching("demo/region/next"),
            "CONTROL: the set made again keeps its own"
        );
        // SAFETY: as above.
        unsafe { core::ptr::drop_in_place(row) };
    }
}
