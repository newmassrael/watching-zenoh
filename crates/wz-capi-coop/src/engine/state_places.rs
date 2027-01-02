// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The values a session whose shape the build fixes owns in its state and its tasks reach by
//! handles that count nothing, laid out as fields of the session's region
//! (`crate::region::StateRegion`) instead of placed in its arena: the planes of its queryables and
//! of its faces' watchers, the program's declaration watches, the place of its one face's waits for
//! room (those of faces that come and go are a row of the arena, `ArenaPlan::lay_face_rows`) and the
//! rows of its plain tables. Each
//! lies in a `MaybeUninit` field, which the region's drop does not drop: the
//! `Placed` owner written there does, wherever the session holds it, so each value is let go in
//! the order the session lets its owner go, as one the arena held was.

use core::marker::PhantomData;
#[cfg(any(
    not(wz_face_spans),
    feature = "queryable",
    feature = "connectivity",
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use core::mem::MaybeUninit;
#[cfg(any(
    not(wz_face_spans),
    feature = "queryable",
    feature = "connectivity",
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use core::ptr::{addr_of_mut, NonNull};
use wz_capi_port::EngineCallbacks;

#[cfg(not(wz_face_spans))]
use wz_session_core::bounded::BoundedVec;
use wz_session_core::bounded::ZeroEmpty;
#[cfg(wz_state_planes)]
use wz_session_core::placed::Placed;

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use super::decl_watch::DeclWatches;
#[cfg(feature = "queryable")]
use super::query;
#[cfg(not(wz_face_spans))]
use super::registry::FACE_SETS;
#[cfg(feature = "connectivity")]
use super::FacePlane;
#[cfg(feature = "queryable")]
use super::QueryPlane;
#[cfg(not(wz_face_spans))]
use super::{RoomPlace, RoomPlaces};
#[cfg(feature = "queryable")]
use crate::StatePolicy;
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use wz_session_core::limit_binding::Quota;
#[cfg(feature = "connectivity")]
use wz_session_core::{face_plane::SeatCells, limits::SessionLimits};

/// The plain tables of the session's state, what an arena lends a session whose shape the open
/// plans: over the rows of its region (`StatePlaces::tables`), or those the engine's own tables lie
/// among where they lie apart (`table_rows::EngineTableRows::held_finals`).
#[cfg(feature = "queryable")]
pub(super) struct PlacedTables {
    pub(super) held_finals: query::HeldFinals<StatePolicy>,
    /// The replies refused of those queries, as many rows.
    pub(super) refused_replies: query::RefusedRows<StatePolicy>,
}

/// The places of a session's region its state's own values are written in: see the module
/// documentation. `Rec` is the engine's record of each face. Laid out as declared (`repr(C)`), what
/// the open writes whole first, then what it leaves unwritten: the place of the face's room and the
/// plain tables' rows, which the build's limits size. A field the open writes after those would lie on a
/// page of its own.
#[repr(C)]
pub(crate) struct StatePlaces<Rec: wz_session_core::peer_row::PeerParts, Abi: EngineCallbacks> {
    /// A form that lends no link the registry keeps nothing of the record.
    record: PhantomData<fn() -> (Rec, Abi)>,
    #[cfg(feature = "queryable")]
    queries: MaybeUninit<QueryPlane<Abi>>,
    #[cfg(feature = "connectivity")]
    faces: MaybeUninit<FacePlane<Abi>>,
    /// The program's watches of what the peers declare: of the build's size, so a field here,
    /// which the open writes, and nothing taken of a heap.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    decl_watches: MaybeUninit<DeclWatches<Abi::DeclWatch>>,
    /// What the face holding each set names for a wait for its room, a place for each set the
    /// region holds (`crate::engine::RoomPlaces`), which the open leaves unwritten, so past every
    /// field it writes.
    #[cfg(not(wz_face_spans))]
    room_places: [MaybeUninit<Option<RoomPlace>>; FACE_SETS],
    /// The rows of the session's plain tables, each table's at the build's bound: the queries the
    /// queryables' plane answers and the replies refused of them. Where the engine's own tables' rows
    /// lie apart these lie with them (`table_rows::HELD_SPAN`), which the open leaves unwritten.
    #[cfg(all(feature = "queryable", not(wz_rows_apart)))]
    held_finals: query::FinalRoom,
}

// SAFETY: every field is a `MaybeUninit`, an array of them or a room made of them (`FinalRoom`),
// which holds no value at any bytes.
unsafe impl<Rec: wz_session_core::peer_row::PeerParts, Abi: EngineCallbacks> ZeroEmpty
    for StatePlaces<Rec, Abi>
{
}

/// Where the value of the field at `field` is to lie.
///
/// # Safety
/// `field` is projected from a pointer to a value that is not null.
#[cfg(all(
    wz_state_planes,
    any(
        feature = "queryable",
        feature = "connectivity",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )
))]
unsafe fn value_at<T>(field: *mut MaybeUninit<T>) -> NonNull<T> {
    // SAFETY: the caller's contract: a field of a value that lies at a pointer that is not null
    // is not null either.
    unsafe { NonNull::new_unchecked(field.cast::<T>()) }
}

impl<Rec: wz_session_core::peer_row::PeerParts, Abi: EngineCallbacks> StatePlaces<Rec, Abi> {
    /// The bytes of the places the open writes, ahead of those it leaves unwritten.
    #[cfg(all(test, feature = "std", wz_rows_apart))]
    pub(super) const WRITTEN: usize = {
        #[cfg(not(wz_face_spans))]
        let bytes = core::mem::offset_of!(Self, room_places);
        #[cfg(wz_face_spans)]
        let bytes = core::mem::size_of::<Self>();
        bytes
    };

    /// The session's plain tables over the rows of their fields of the places at `at`, the queries
    /// held of `held_queries` rows, at most the region's.
    ///
    /// # Safety
    /// `at` points at the places of a region that nothing else reaches the tables' fields of,
    /// called once for them; the region neither moves nor is given back while what is placed there
    /// lives: each field is reached by the one table placed over it here, which the session's
    /// planes and its state drop before the region goes.
    #[cfg(all(feature = "queryable", not(wz_rows_apart)))]
    pub(super) unsafe fn tables(at: NonNull<Self>, held_queries: usize) -> PlacedTables {
        // SAFETY: the caller's contract; the field holds no value, and a field of a value at a
        // pointer that is not null is not null either.
        let (held_finals, refused_replies) = unsafe {
            query::FinalRoom::tables(
                NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).held_finals)),
                held_queries,
            )
        };
        PlacedTables {
            held_finals,
            refused_replies,
        }
    }

    /// The table of the places of the faces' rooms over its field of the places at `at`, `sets`
    /// of them, at most the sets the region holds.
    ///
    /// # Safety
    /// `at` points at the places of a region that nothing else reaches the rooms' field of, called
    /// once for it; the region neither moves nor is given back while what is placed there lives:
    /// the field is reached by the one table placed over it here.
    #[cfg(not(wz_face_spans))]
    pub(super) unsafe fn rooms(at: NonNull<Self>, sets: usize) -> RoomPlaces {
        // SAFETY: the caller's contract; the field holds no value, and a field of a value at a
        // pointer that is not null is not null either.
        unsafe {
            BoundedVec::placed_over(
                NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).room_places)),
                sets,
            )
        }
    }

    /// The queryables' plane over `holds`, made in its field of the places at `at` with its
    /// locks.
    ///
    /// # Safety
    /// `at` points at the places of a region that nothing else reaches the queryables' field of,
    /// called once for it; the region neither moves nor is given back while the plane placed there
    /// lives.
    #[cfg(feature = "queryable")]
    pub(super) unsafe fn queries(
        at: NonNull<Self>,
        holds: query::PlaneHolds,
    ) -> Placed<QueryPlane<Abi>> {
        // SAFETY: the caller's contract; the field is aligned for the plane, the owner's alone,
        // and stays where it is.
        unsafe {
            Placed::written_at(value_at(addr_of_mut!((*at.as_ptr()).queries)), |place| {
                QueryPlane::init_at(NonNull::new_unchecked(place), holds)
            })
        }
    }

    /// The plane of the watchers of the faces, made in its field of the places at `at` with its
    /// locks, its program's listeners bounded as `limits` say, its queue of the changes held
    /// untold lent `seats`, the plan's (`LaidPlan::face_seats`).
    ///
    /// # Safety
    /// `at` points at the places of a region that nothing else reaches the faces' field of,
    /// called once for it; neither the region nor the seats move or are given back while the
    /// plane placed there lives.
    #[cfg(feature = "connectivity")]
    pub(super) unsafe fn faces(
        at: NonNull<Self>,
        limits: &SessionLimits,
        seats: SeatCells,
    ) -> Placed<FacePlane<Abi>> {
        // SAFETY: the caller's contract; the field is aligned for the plane, the owner's alone,
        // and stays where it is.
        unsafe {
            Placed::written_at(value_at(addr_of_mut!((*at.as_ptr()).faces)), |place| {
                FacePlane::<Abi>::init_at(NonNull::new_unchecked(place), limits, seats)
            })
        }
    }

    /// The program's watches of what the peers declare, made in their field of the places at
    /// `at` with their locks: room for `watches` of them, on keys of `longest_key` bytes at most.
    ///
    /// # Safety
    /// `at` points at the places of a region that nothing else reaches the watches' field of,
    /// zero in every byte as the image was taken, called once for it; the region neither moves nor
    /// is given back while the watches placed there live.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    pub(super) unsafe fn decl_watches(
        at: NonNull<Self>,
        watches: usize,
        longest_key: Quota,
    ) -> Placed<DeclWatches<Abi::DeclWatch>> {
        // SAFETY: the caller's contract; the field is aligned for the watches, the owner's alone,
        // and stays where it is.
        unsafe {
            Placed::written_at(
                value_at(addr_of_mut!((*at.as_ptr()).decl_watches)),
                |place| DeclWatches::init_at(NonNull::new_unchecked(place), watches, longest_key),
            )
        }
    }
}

#[cfg(all(
    test,
    feature = "std",
    any(not(wz_face_spans), all(feature = "queryable", not(wz_rows_apart)))
))]
mod tests {
    use super::*;
    #[cfg(not(wz_face_spans))]
    use crate::arena::{ArenaPlan, PlanShape};
    #[cfg(not(wz_face_spans))]
    use wz_session_core::limits::SessionLimits;

    /// The table of the rooms' places placed over a region's places takes the sets asked, at most
    /// the sets the region holds, and lies in the places. Turned red by a field of fewer places
    /// than the sets the build's plan counts, or by a table placed anywhere but the places.
    #[cfg(not(wz_face_spans))]
    #[test]
    fn the_rooms_places_take_the_regions_sets_at_most() {
        let plan = ArenaPlan::planned(
            PlanShape::dial_only(1, 1024, &wz_session_core::policy::SessionPolicy::defaults()),
            &SessionLimits::BUILD,
        )
        .expect("the build's client");
        let sets = plan.face_sets();
        assert!(
            sets <= FACE_SETS,
            "the region holds every set the plan counts"
        );
        let mut places = std::boxed::Box::new(MaybeUninit::<
            StatePlaces<crate::engine::LinklessParts, wz_capi_port::PortCallbacks>,
        >::uninit());
        let at = NonNull::from(&mut *places)
            .cast::<StatePlaces<crate::engine::LinklessParts, wz_capi_port::PortCallbacks>>();
        let start = at.as_ptr() as usize;
        // SAFETY: the places are this test's box, holding no value and reached by the table alone,
        // which is dropped before the next one is placed and before the box.
        let rooms = unsafe { StatePlaces::rooms(at, sets) };
        assert_eq!(rooms.free_slots(), sets);
        assert!((start
            ..=start
                + core::mem::size_of::<
                    StatePlaces<crate::engine::LinklessParts, wz_capi_port::PortCallbacks>,
                >())
            .contains(&(rooms.as_ptr() as usize)));
        drop(rooms);
        // SAFETY: as above; the table before is gone.
        let past = unsafe { StatePlaces::rooms(at, FACE_SETS + 1) };
        assert_eq!(past.free_slots(), FACE_SETS, "held to the region's sets");
    }

    /// The plain tables placed over a region's places take the rows the build's plan counts, which
    /// the region keeps every one of, and lie in the places. Turned red by a field of fewer rows
    /// than the plan counts, by a table held to other counts than the plan's, or by one placed
    /// anywhere but the places.
    #[cfg(all(feature = "queryable", not(wz_rows_apart)))]
    #[test]
    fn the_plain_tables_take_the_plans_rows_in_the_places() {
        let held = crate::arena::CountedRows::BUILD
            .expect("the build's own")
            .held_queries;
        let mut places = std::boxed::Box::new(MaybeUninit::<
            StatePlaces<crate::engine::LinklessParts, wz_capi_port::PortCallbacks>,
        >::uninit());
        let at = NonNull::from(&mut *places)
            .cast::<StatePlaces<crate::engine::LinklessParts, wz_capi_port::PortCallbacks>>();
        let start = at.as_ptr() as usize;
        let within = start
            ..=start
                + core::mem::size_of::<
                    StatePlaces<crate::engine::LinklessParts, wz_capi_port::PortCallbacks>,
                >();
        // SAFETY: the places are this test's box, holding no value and reached by the tables alone,
        // which are dropped before it.
        let tables = unsafe { StatePlaces::tables(at, held) };
        {
            assert!(held <= wz_session_core::caps::MAX_PENDING_FINALS);
            assert_eq!(tables.held_finals.free_slots(), held);
            assert!(within.contains(&(tables.held_finals.as_ptr() as usize)));
            assert_eq!(tables.refused_replies.free_slots(), held);
            assert!(within.contains(&(tables.refused_replies.as_ptr() as usize)));
        }
        drop(tables);
    }
}
