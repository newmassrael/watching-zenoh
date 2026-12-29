// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The values a session whose shape the build fixes owns in its state and its tasks reach by
//! handles that count nothing, laid out as fields of the session's region
//! (`crate::region::StateRegion`) instead of placed in its arena: the planes of its queryables and
//! of its faces' watchers, the program's declaration watches, the places of its faces' waits for
//! room and the rows of its plain tables. Each
//! lies in a `MaybeUninit` field, which the region's drop does not drop: the
//! `Placed` owner written there does, wherever the session holds it, so each value is let go in
//! the order the session lets its owner go, as one the arena held was.

use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};
use wz_capi_port::EngineCallbacks;

use wz_session_core::bounded::BoundedVec;
use wz_session_core::bounded::ZeroEmpty;
#[cfg(all(feature = "queryable", not(wz_rows_apart)))]
use wz_session_core::caps;
#[cfg(wz_state_planes)]
use wz_session_core::placed::Placed;

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use super::decl_watch::DeclWatches;
#[cfg(feature = "queryable")]
use super::query;
use super::registry::FACE_SETS;
#[cfg(feature = "queryable")]
use super::QueryPlane;
#[cfg(feature = "connectivity")]
use super::{told::FACE_SEATS, FacePlane};
#[cfg(all(feature = "queryable", not(wz_rows_apart)))]
use super::{FinalHold, RefusedReplies};
use super::{RoomPlace, RoomPlaces};
#[cfg(feature = "queryable")]
use crate::StatePolicy;
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use wz_session_core::limit_binding::Quota;
#[cfg(feature = "connectivity")]
use wz_session_core::{face_plane::SeatRoom, limits::SessionLimits};

/// The plain tables of the session's state, what an arena lends a session whose shape the open
/// plans: over the rows of its region (`StatePlaces::tables`), or those the engine's own tables lie
/// among where they lie apart (`table_rows::EngineTableRows::held_finals`).
#[cfg(feature = "queryable")]
pub(super) struct PlacedTables {
    #[cfg(feature = "queryable")]
    pub(super) held_finals: query::HeldFinals<StatePolicy>,
    /// The replies refused of those queries, as many rows.
    #[cfg(feature = "queryable")]
    pub(super) refused_replies: query::RefusedRows<StatePolicy>,
}

/// The places of a session's region its state's own values are written in: see the module
/// documentation. `Rec` is the engine's record of each face. Laid out as declared (`repr(C)`), what
/// the open writes whole first and the seats of the faces' changes last: they are as many as the
/// build's limits make them and the open leaves them unwritten, so a field after them would lie on a
/// page of its own.
#[repr(C)]
pub(crate) struct StatePlaces<Rec: wz_session_core::peer_row::PeerParts, Abi: EngineCallbacks> {
    /// A form that lends no link the registry keeps nothing of the record.
    record: PhantomData<fn() -> (Rec, Abi)>,
    #[cfg(feature = "queryable")]
    queries: MaybeUninit<QueryPlane<Abi>>,
    /// What the face holding each set names for a wait for its room, a place for each set the
    /// region holds (`crate::engine::RoomPlaces`).
    room_places: [MaybeUninit<Option<RoomPlace>>; FACE_SETS],
    #[cfg(feature = "connectivity")]
    faces: MaybeUninit<FacePlane<Abi>>,
    /// The program's watches of what the peers declare: of the build's size, so a field here,
    /// which the open writes, and nothing taken of a heap.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    decl_watches: MaybeUninit<DeclWatches<Abi::DeclWatch>>,
    /// The rows of the session's plain tables, each table's at the build's bound: the queries the
    /// queryables' plane answers. Where the engine's own tables' rows lie apart these lie with them
    /// (`table_rows::HELD_SPAN`), which the open leaves unwritten.
    #[cfg(all(feature = "queryable", not(wz_rows_apart)))]
    held_finals: [MaybeUninit<FinalHold>; caps::MAX_PENDING_FINALS],
    /// The replies refused of those queries, written once one is.
    #[cfg(all(feature = "queryable", not(wz_rows_apart)))]
    refused_replies: [MaybeUninit<RefusedReplies>; caps::MAX_PENDING_FINALS],
    /// The seats of the queue of the faces' changes held untold, two for each cell of the faces the
    /// build fixes, lent to the plane as it is made.
    #[cfg(feature = "connectivity")]
    face_seats: SeatRoom<FACE_SEATS>,
}

// SAFETY: every field is a `MaybeUninit`, an array of them or a room made of them (`SeatRoom`),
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
    /// How far into the places the faces' plane ends, and where their seats start.
    #[cfg(all(test, feature = "std", wz_rows_apart, feature = "connectivity"))]
    pub(super) const FACES_AND_SEATS: (usize, usize) = (
        core::mem::offset_of!(Self, faces) + core::mem::size_of::<FacePlane<Abi>>(),
        core::mem::offset_of!(Self, face_seats),
    );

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
        let at = at.as_ptr();
        // SAFETY: the caller's contract; each field holds no value, and a field of a value at a
        // pointer that is not null is not null either.
        unsafe {
            PlacedTables {
                #[cfg(feature = "queryable")]
                held_finals: BoundedVec::placed_over(
                    NonNull::new_unchecked(addr_of_mut!((*at).held_finals)),
                    held_queries,
                ),
                #[cfg(feature = "queryable")]
                refused_replies: BoundedVec::placed_over(
                    NonNull::new_unchecked(addr_of_mut!((*at).refused_replies)),
                    held_queries,
                ),
            }
        }
    }

    /// The table of the places of the faces' rooms over its field of the places at `at`, `sets`
    /// of them, at most the sets the region holds.
    ///
    /// # Safety
    /// `at` points at the places of a region that nothing else reaches the rooms' field of, called
    /// once for it; the region neither moves nor is given back while what is placed there lives:
    /// the field is reached by the one table placed over it here.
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
    /// untold lent its field of the same places.
    ///
    /// # Safety
    /// `at` points at the places of a region that nothing else reaches the faces' two fields of,
    /// called once for them; the region neither moves nor is given back while the plane placed there
    /// lives.
    #[cfg(feature = "connectivity")]
    pub(super) unsafe fn faces(
        at: NonNull<Self>,
        limits: &SessionLimits,
    ) -> Placed<FacePlane<Abi>> {
        // SAFETY: the caller's contract; the fields are aligned for the plane and the seats, the
        // owner's alone, and stay where they are, and the plane `init_at` wrote whole there, which
        // alone reaches the seats, is dropped by its owner.
        unsafe {
            let seats = SeatRoom::cells(NonNull::new_unchecked(addr_of_mut!(
                (*at.as_ptr()).face_seats
            )));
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

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use crate::arena::{ArenaPlan, PlanShape};
    use wz_session_core::limits::SessionLimits;

    /// The table of the rooms' places placed over a region's places takes the sets asked, at most
    /// the sets the region holds, and lies in the places. Turned red by a field of fewer places
    /// than the sets the build's plan counts, or by a table placed anywhere but the places.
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
            assert!(held <= caps::MAX_PENDING_FINALS);
            assert_eq!(tables.held_finals.free_slots(), held);
            assert!(within.contains(&(tables.held_finals.as_ptr() as usize)));
            assert_eq!(tables.refused_replies.free_slots(), held);
            assert!(within.contains(&(tables.refused_replies.as_ptr() as usize)));
        }
        drop(tables);
    }
}
