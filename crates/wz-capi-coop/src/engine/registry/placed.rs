// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The application's half and the registry of a session whose shape the build fixes, laid out as
//! fields of the session's region (`crate::region::StateRegion`) instead of lent from an arena:
//! the two, the rows of the application's tables, of the one face's set and of the legs of the
//! session's gets, each table placed over its rows by the region's one walk (`place_region`). A
//! build of this form takes no face beside its dial role's (`listen` and `group` lay their arena
//! out at the open), so the region holds one set, which the dial role's face's record holds from the open on (`FaceSet::placed`).
//!
//! Each of the two lies in a `MaybeUninit` field: the region's drop does not drop it. Its handle
//! ([`RegionField`]) does, so the session state that holds the handles lets each go in the state's
//! order, before the round the registry delivers to, as values it held by value would go.

use core::mem::{offset_of, size_of, MaybeUninit};
use core::ptr::{self, addr_of_mut, NonNull};

use wz_session_core::bounded::{LendRefused, RegionLines, ZeroEmpty};
use wz_session_core::limits::SessionLimits;
use wz_session_core::session_tables::{SessionRows, TableRows};
use wz_session_core::slot_observer::ObserverRegionRows;

#[cfg(feature = "query")]
use super::described::LegRows;
use super::described::{
    AppRowsAt, FaceTableRows, RegistryRowsAt, APP_LINES, FACE_TABLE_LINES, REGISTRY_LINES,
};
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use super::DeclWatches;
#[cfg(feature = "query")]
use super::Legs;
use super::{AppHold, CoopSinks, FaceTables, Registry, FACE_SETS};
use crate::engine::{CoopRows, RoundDelivery};
use crate::region::RegionField;

// SAFETY: each field is rows of `MaybeUninit` (`ZeroEmpty`), holding no value until placed.
unsafe impl ZeroEmpty for FaceTableRows {}

/// The rows of the registry: the application's watchers' and tables', the one set's and its
/// tables', and the legs of the session's gets.
struct RegistryRows {
    app: ObserverRegionRows<CoopSinks>,
    tables: SessionRows<CoopRows>,
    /// The sets, written field by field where they lie before the region is placed, then held by
    /// their faces' records (`Self::dial_set`).
    sets: [MaybeUninit<FaceTables>; FACE_SETS],
    set_rows: [FaceTableRows; FACE_SETS],
    #[cfg(feature = "query")]
    legs: LegRows,
}

// SAFETY: each field is rows of `MaybeUninit` or of `ZeroEmpty` rows, holding no value until placed.
unsafe impl ZeroEmpty for RegistryRows {}

/// The application's half and the registry of a session of the build's shape and their rows, a
/// field of the session's region.
pub(crate) struct RegistryRegion {
    app: MaybeUninit<AppHold>,
    registry: MaybeUninit<Registry>,
    rows: RegistryRows,
}

// SAFETY: two `MaybeUninit`s, valid as any bytes and dropped by nothing, and the rows
// (`ZeroEmpty`).
unsafe impl ZeroEmpty for RegistryRegion {}

/// The lines of a [`RegistryRegion`]'s description, at most: the application's half's, the
/// registry's own, and each set's.
pub(crate) const REGISTRY_REGION_LINES: usize =
    APP_LINES + REGISTRY_LINES + FACE_SETS * FACE_TABLE_LINES;

impl RegistryRegion {
    /// The description of a registry region at `at` in a region: the application's half's and the
    /// registry's own descriptions over the rows laid out beside them, and each set's over its
    /// rows, the lines that place each of their tables over its rows and hand each its handle to
    /// the region's key arena.
    pub(crate) const fn places(at: usize) -> RegionLines<REGISTRY_REGION_LINES> {
        let rows = at.wrapping_add(offset_of!(Self, rows));
        let sets = rows.wrapping_add(offset_of!(RegistryRows, sets));
        let set_rows = rows.wrapping_add(offset_of!(RegistryRows, set_rows));
        let mut lines = RegionLines::EMPTY
            .with(
                &AppHold::places(
                    at.wrapping_add(offset_of!(Self, app)),
                    AppRowsAt {
                        app: rows.wrapping_add(offset_of!(RegistryRows, app)),
                        tables: rows.wrapping_add(offset_of!(RegistryRows, tables)),
                    },
                ),
                0,
            )
            .with(
                &Registry::places(
                    at.wrapping_add(offset_of!(Self, registry)),
                    RegistryRowsAt {
                        #[cfg(feature = "query")]
                        legs: rows.wrapping_add(offset_of!(RegistryRows, legs)),
                    },
                ),
                0,
            );
        let mut set = 0;
        while set < FACE_SETS {
            lines = lines.with(
                &FaceTables::places(
                    sets.wrapping_add(set.wrapping_mul(size_of::<FaceTables>())),
                    set_rows.wrapping_add(set.wrapping_mul(size_of::<FaceTableRows>())),
                ),
                0,
            );
            set = set.wrapping_add(1);
        }
        lines
    }

    /// Write, where they lie, the parts of the zeroed registry region at `at` whose empty value is
    /// not all zero bytes: each set (its peer's tables held to `limits`, the read of its peer's
    /// Responses), the legs of the session's gets and the read of its own queryables' replies.
    /// Asked before the region is placed, which then hands each of them its rows and its key arena
    /// over what is written here.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` of all zero bytes, aligned, that nothing else reaches.
    pub(crate) unsafe fn write_parts(at: NonNull<Self>, limits: &SessionLimits) {
        let at = at.as_ptr();
        let mut set = 0;
        while set < FACE_SETS {
            // SAFETY: the caller's contract; the row is one of the sets' rows in the region, a
            // `MaybeUninit` of all zero bytes reached by this one reference alone, which
            // `rowless_over_zero` makes a whole set, its peer's tables left as those bytes.
            unsafe {
                let place = &mut *addr_of_mut!((*at).rows.sets)
                    .cast::<MaybeUninit<FaceTables>>()
                    .add(set);
                FaceTables::rowless_over_zero(place, limits);
            }
            set = set.wrapping_add(1);
        }
        #[cfg(feature = "query")]
        // SAFETY: the caller's contract; each field is written once, whole, before anything reads
        // it.
        unsafe {
            let registry = addr_of_mut!((*at).registry).cast::<Registry>();
            ptr::write(addr_of_mut!((*registry).legs), Legs::default());
            #[cfg(feature = "local-queryable")]
            ptr::write(
                addr_of_mut!((*registry).local_replies),
                wz_session_core::reply::ReplyReceive::default(),
            );
        }
    }

    /// Make the placed registry region at `at` the session's application's half and registry and
    /// hand back their handles, in that order: what the application's subscribers match goes to
    /// `delivery`, the application's tables are held to `tables` and every table to `limits`. The
    /// set written by [`Self::write_parts`] is the dial role's face's (`Self::dial_set`). Refused,
    /// both left unmade and `delivery` dropped, when `limits` admit more declaration watches than
    /// the build.
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion` that [`Self::write_parts`] wrote and the region's walk
    /// then placed, that nothing else reaches, and that neither moves nor is given back before the
    /// handle is dropped.
    pub(in crate::engine) unsafe fn bind(
        at: NonNull<Self>,
        limits: &SessionLimits,
        tables: &TableRows,
        delivery: RoundDelivery,
    ) -> Result<(RegionField<AppHold>, RegionField<Registry>), LendRefused> {
        // The watches' events wait in the session's round where the build keeps one; a read that
        // hands each record out as it reads it hands them out itself.
        #[cfg(all(
            any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ),
            wz_round
        ))]
        let decl_watches = DeclWatches::under(limits, &delivery.round)?;
        #[cfg(all(
            any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ),
            not(wz_round)
        ))]
        let decl_watches = DeclWatches::under(limits)?;
        // SAFETY: the caller's contract. Every field of the two is written here or holds its empty
        // value already: the application's tables and the count of the faces' writes at zero
        // bytes, the legs of the session's gets by `write_parts`, and the delivery and the watches
        // here, each once, whole, before either is read.
        unsafe {
            let registry = addr_of_mut!((*at.as_ptr()).registry).cast::<Registry>();
            ptr::write(addr_of_mut!((*registry).delivery), delivery);
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            ptr::write(addr_of_mut!((*registry).decl_watches), decl_watches);
            let app = addr_of_mut!((*at.as_ptr()).app).cast::<AppHold>();
            let mut app = RegionField::new(NonNull::new_unchecked(app));
            app.limit_to(limits);
            app.tables.limit_to(tables);
            Ok((app, RegionField::new(NonNull::new_unchecked(registry))))
        }
    }
}

impl RegistryRegion {
    /// The one face's set of the registry region at `at`: the dial role's face's, which its record
    /// holds from the open on (`FaceSet::placed`).
    ///
    /// # Safety
    /// `at` points at a `RegistryRegion`, which [`Self::write_parts`] wrote and the region's walk
    /// then placed.
    pub(in crate::engine) unsafe fn dial_set(at: NonNull<Self>) -> NonNull<FaceTables> {
        // SAFETY: the caller's contract; a field of a value at a pointer that is not null is not
        // null either, and the set is the first of the sets' rows.
        unsafe {
            NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).rows.sets).cast::<FaceTables>())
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

    /// A zeroed `StateRegion`, given back when dropped.
    struct Block(NonNull<StateRegion>);

    impl Block {
        fn zeroed() -> Self {
            let layout = std::alloc::Layout::new::<StateRegion>();
            // SAFETY: the layout is of a type of some bytes.
            let block = unsafe { std::alloc::alloc_zeroed(layout) };
            Self(NonNull::new(block.cast::<StateRegion>()).expect("the test allocator answers"))
        }
    }

    impl Drop for Block {
        fn drop(&mut self) {
            // SAFETY: the region is dropped once, in place (its application's half and registry,
            // never bound, are `MaybeUninit`s the drop leaves alone and hold nothing to give back);
            // then the block
            // goes back with the layout it was given with.
            unsafe {
                core::ptr::drop_in_place(self.0.as_ptr());
                std::alloc::dealloc(
                    self.0.as_ptr().cast::<u8>(),
                    std::alloc::Layout::new::<StateRegion>(),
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
        let layout = std::alloc::Layout::new::<FaceTables>();
        // SAFETY: the layout is of a type of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) };
        let place = NonNull::new(block.cast::<MaybeUninit<FaceTables>>())
            .expect("the test allocator answers");
        // SAFETY: the block holds all zero bytes, aligned for a set, and is reached by this one
        // reference alone until it is given back.
        let set = unsafe { FaceTables::rowless_over_zero(&mut *place.as_ptr(), &limits) };
        assert_eq!(
            set.peer.subscribers.alias_quota().get(),
            Quota::at_most(2),
            "the peer's tables are held to the session's limits"
        );
        assert_eq!(set.peer.subscribers.alias_count(), 0);
        assert_eq!(set.peer.remote_subscribers.declared_count(), 0);
        assert_eq!(set.peer.finals.owed(), 0);
        // SAFETY: the set was made whole and is dropped once, in place; then the block goes back
        // with the layout it was given with.
        unsafe {
            core::ptr::drop_in_place(place.as_ptr().cast::<FaceTables>());
            std::alloc::dealloc(block, layout);
        }
    }

    /// Placed, the region's registry holds the application's tables at the rows the plan of the
    /// build's client counts, and its one set lies placed where the dial role's face's record finds
    /// it (`dial_set`), its tables held to the build's limits. Turned red by a line of the
    /// registry's description at the wrong offset, by rows of a count the plan does not lend, or by
    /// a `dial_set` that names another place than the set's.
    #[test]
    fn a_placed_registry_holds_the_rows_the_builds_plan_counts() {
        let shape =
            PlanShape::dial_only(0, 1024, &wz_session_core::policy::SessionPolicy::defaults());
        let plan = ArenaPlan::planned(shape, &SessionLimits::BUILD).expect("the build's client");
        let rows = plan.tables();
        let block = Block::zeroed();
        // SAFETY: the block is a zeroed `StateRegion` this test alone reaches, freed after.
        unsafe { StateRegion::place(block.0, &SessionLimits::BUILD) };
        // SAFETY: the application's half's field of the region, read through its pointer alone.
        let app = unsafe {
            addr_of!((*StateRegion::registry_at(block.0).as_ptr()).app).cast::<AppHold>()
        };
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
        // SAFETY: the set's row, written by `write_parts` and placed, read and not written.
        let set = unsafe { RegistryRegion::dial_set(StateRegion::registry_at(block.0)).as_ref() };
        assert_eq!(set.peer.finals.owed(), 0);
        assert_eq!(
            set.peer.finals.has_room(),
            cfg!(feature = "queryable"),
            "the Finals are laid out rows only where the build answers queries"
        );
    }
}
