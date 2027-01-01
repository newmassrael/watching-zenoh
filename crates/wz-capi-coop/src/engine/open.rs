// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open's reserve and its lend: the session's image taken with everything else the open may be
//! refused for ([`reserve_session`]), then its tables made and written where the engine keeps them
//! ([`lend_session`]), of which nothing refuses, and what it hands back until the open gives it up
//! (`let_go`). Every table is lent from the block's arena as the plan laid it out
//! (`region`).

use super::*;
use crate::arena::OpenRows;

mod region;
pub(in crate::engine) use region::image_block_layout;
pub(in crate::engine) use region::{lend_session, reserve_session};

mod ahead;

/// What the open lent that the engine's place does not keep as it was lent ([`lend_session`]): the
/// Router of the dial role's link where its row lies inline in the engine's place, and the rows of the
/// session's gossip. Everything else the lend made is written where the engine keeps it, or lent the
/// session's links there.
pub(in crate::engine) struct LentBeside {
    /// The Router of the dial role's link, which the read steps itself (`direct`), where its row
    /// lies inline in the engine's place and the session's policy rejoins in Routers.
    #[cfg(all(
        not(any(feature = "listen", feature = "group")),
        feature = "reassembly-router"
    ))]
    pub(in crate::engine) router: Option<SessionReassembly>,
    /// The rows of the session's gossip, every row filled, taken by the open as it makes the
    /// gossip; none for a session that does not gossip.
    #[cfg(wz_gossip_rows)]
    pub(in crate::engine) gossip: Option<gossip::held::GossipRows>,
}

/// A place the open reserves for one value and fills once nothing after it refuses: a span of the
/// session's arena.
pub(in crate::engine) type VacantOf<T> = wz_session_core::placed::Vacant<T>;

/// The owner of a value written in its place ([`VacantOf`]).
pub(in crate::engine) type PlacedOf<T> = wz_session_core::placed::Placed<T>;

/// What the open fills or keeps, made by the lend before any part is written where the engine keeps
/// it ([`lend_session`]), in the arena the reserve took.
pub(in crate::engine) struct OpenPlaces<C: ClockSource + Clone + 'static> {
    /// The session's link admission, written in its place over its rows, both of the arena.
    #[cfg(feature = "link-admission")]
    pub(in crate::engine) admission: PlacedOf<Admission<C>>,
    /// The session's runtime, its task and timer tables made once for the session's life in the
    /// arena's span.
    pub(in crate::engine) runtime: CoopRuntime<C>,
    /// The runtime's local set.
    pub(in crate::engine) local: CoopLocalSet<C>,
}

/// What the open asks of its reserve beside where it reserves ([`reserve_session`]): what the
/// refusals past the config's are judged by, and what the session's waits are taken for.
pub(in crate::engine) struct ReserveAsks<'a, C> {
    /// The config the session opens with, read where the build carries what reads it.
    #[cfg(any(feature = "app-transport", feature = "lookup-walk"))]
    pub(in crate::engine) config: &'a CoopConfig,
    /// The session limits the tables are held to.
    pub(in crate::engine) limits: &'a SessionLimits,
    /// What counts the ABI's places, which the memory may commit as they are first used.
    #[cfg(wz_rows_late)]
    pub(in crate::engine) kinds: &'a wz_capi_port::KindRows,
    /// The texts of the endpoints, counted against the rows the plan laid out for them.
    pub(in crate::engine) texts: &'a OpenEndpoints<'a>,
    /// What judging the texts found before the open's frame was entered, answered where the rows
    /// are counted.
    pub(in crate::engine) judged: crate::open_source::JudgedTexts,
    /// The policy that says whether the buffers that grow are Routers'.
    #[cfg(all(feature = "grow-with-peers", feature = "reassembly-router"))]
    pub(in crate::engine) policy: &'a SessionPolicy,
    /// The clock the links are made over.
    pub(in crate::engine) clock: &'a C,
    /// Whether a word outside the session tells its clock moved on, which wakes its reads: the one
    /// thing that does in a build with no threads.
    #[cfg(all(feature = "time-base", not(feature = "threads")))]
    pub(in crate::engine) clock_told: bool,
    /// The handles the session's links may hold at once, which the stack's waits keep for.
    pub(in crate::engine) handles: usize,
    /// The block the config was read into, which the session lies in where it is the one the
    /// reserve asks.
    pub(in crate::engine) ahead: Option<crate::open_ahead::AheadRef<'a>>,
}

/// What the open was lent that the session's tables are made of, kept with what was reserved
/// ([`region::OpenReserved::keep`]): the texts of its endpoints, the session's policy where the chain
/// buffers read it, and what the groups' rows are made of beside their endpoints.
pub(in crate::engine) struct KeepAsks<'a> {
    /// The texts of the endpoints, written into the rows the plan laid out for them, and the groups
    /// the session joins, each read into its row.
    pub(in crate::engine) texts: &'a OpenEndpoints<'a>,
    /// The policy the faces' and the dial role's Routers are made under.
    #[cfg(all(not(feature = "grow-with-peers"), feature = "reassembly-router"))]
    pub(in crate::engine) policy: &'a SessionPolicy,
    /// The keys the groups' members hash under.
    #[cfg(feature = "group")]
    pub(in crate::engine) member_keys: group::MemberKeys,
    /// The statements of the links, each group's read beside its endpoint.
    #[cfg(all(feature = "group", feature = "link-settings"))]
    pub(in crate::engine) statements: &'a wz_session_core::link_settings::RowStatements,
}

/// What the lend hands back to the build ([`lend_session`]), every refusal of the open behind it:
/// what was lent beside the engine's place, what the build fills or keeps, and the parts made in
/// place once the parts they are made over were written.
pub(in crate::engine) struct Lent<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    /// The engine it was lent for: a build of one face and none of the tables below names it in no
    /// other field.
    pub(in crate::engine) of: core::marker::PhantomData<fn() -> (L, Abi)>,
    /// What was lent beside the engine's place.
    pub(in crate::engine) beside: LentBeside,
    /// What the open fills or keeps.
    pub(in crate::engine) places: OpenPlaces<C>,
    /// The read slots and send places of the faces, the dial role's first, each with a Router of
    /// its own over the session's chain buffers.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(in crate::engine) faces: direct::FaceSlots<L, C, Abi>,
    /// The rows of the ports the config lists, one for each port, none made.
    #[cfg(feature = "listen")]
    pub(in crate::engine) port_rows: ListenRows<ListenerOf<L>, crate::StatePolicy>,
    /// The place of each face's claim: a read that leads a pass holds what it claims there.
    #[cfg(wz_leaders)]
    pub(in crate::engine) claim_room: direct::ClaimRoom<L, C, Abi>,
    /// The rows of the engine's own tables, written by nothing yet: each table's maker takes its
    /// own.
    #[cfg(wz_rows_handed)]
    pub(in crate::engine) engine_rows: table_rows::EngineTableRows,
    /// The stores of what the links have no room for, one for each place of the faces, written by nothing
    /// yet.
    #[cfg(wz_replies_by_link)]
    pub(in crate::engine) reply_stores: owed::LinkStores,
    /// The room of the waits the session's read makes at once, which its reader holds for the
    /// session's life (`direct::ReaderOwn`): over rows of the arena, which the image gives back
    /// with it.
    pub(in crate::engine) room: WaitRows,
    /// The faces' plane, no watcher yet: the plane holds its watchers itself and each face's place
    /// its changes, so a program that watches after the open is told its faces with nothing
    /// allocated.
    #[cfg(feature = "connectivity")]
    pub(in crate::engine) watchers: Placed<FacePlane<Abi>>,
}

/// Lend `links` the one wake their waits park on, at `place` (`SessionLinks::lend_wake`): before
/// the session's waits are taken, so the waits, the session's wake made of them and every waiter
/// on the links park on it.
///
/// # Safety
/// As `SessionLinks::lend_wake`'s, for `place`.
#[cfg(feature = "app-transport")]
#[inline(always)]
pub(in crate::engine) unsafe fn lend_wake<L: CoopLinks>(
    links: &mut L,
    place: wz_runtime_coop::session_drive::WakePlace,
) -> Result<(), OpenError> {
    // SAFETY: the caller's.
    unsafe { links.lend_wake(place) }.map_err(|bytes| OpenError::from(heap_refused(bytes)))
}

/// The faces' rooms written in `rooms_at` over `places`, with the session's waits, which are taken
/// there, once for its life (`SessionLinks::waits`), after any wake its links
/// are lent (`SessionLinks::lend_wake`): its wake is made of them, and its rooms wait with them, so a stack whose waits
/// are made anew at each ask (a port of the session's own) wakes the waits the reader waits on.
/// What the stack's waits keep for each of the `handles` the session's links may hold at once is
/// kept now: a link placed, accepted or dialled after the open takes nothing of the heap for its
/// wait.
#[inline(always)]
pub(in crate::engine) fn session_rooms<L: CoopLinks>(
    links: &L,
    rooms_at: VacantOf<LinkRooms<L::Waits>>,
    places: RoomPlaces,
    handles: usize,
) -> Result<PlacedOf<LinkRooms<L::Waits>>, OpenError> {
    // SAFETY: the place was lent for the rooms alone, aligned for them and valid for writes of
    // them, where they stay until their owner drops them.
    #[cfg_attr(
        not(wz_behind_waiters),
        expect(unused_mut, reason = "the rooms of such a build hang no bell")
    )]
    let mut rooms = unsafe {
        rooms_at.fill(|at| LinkRooms::init_at(NonNull::new_unchecked(at), || links.waits(), places))
    };
    rooms
        .waits()
        .hold_links(handles)
        .map_err(|refused| match refused {
            wz_runtime_coop::session_drive::LinksRefused::NoMemory { bytes } => {
                OpenError::from(ArenaRefused::NoMemory { bytes })
            }
            #[cfg(windows)]
            wz_runtime_coop::session_drive::LinksRefused::NoWait { code } => {
                OpenError::NoWait { code }
            }
        })?;
    #[cfg(wz_behind_waiters)]
    rooms.get_mut().hang_bell()?;
    Ok(rooms)
}

/// Let go of the session's state at `core`, each part once and where it lies, in an order of its
/// own, not the one the state lays its parts in: the engine's half, the faces, the application's tables and what the
/// faces that went owe, the watches and the delivery, the keys after every table that keeps one
/// there, the planes, and the held parts last, the arena last of them: the state's cell drops none
/// of it. The session's hold of its time base goes after every part but the arena.
///
/// # Safety
/// `core` is the place of the session's state, every part of it whole there and dropped by nothing
/// else, and nothing reads the state after.
#[inline(never)]
pub(in crate::engine) unsafe fn let_go_state<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: *mut EngineState<L, C, Abi>,
) {
    // Every part of the state named, no rest: a part the state gains fails the build here until
    // this body lets it go.
    let _ = |state: &EngineState<L, C, Abi>| {
        let wz_session_core::session_state::SessionState {
            engine: _,
            faces: _,
            app: _,
            departed: _,
            watchers: _,
            decl_watches: _,
            delivery: _,
            entities: _,
            keys: _,
            local_requests: _,
            matching: _,
            replay_pacing: _,
            plane: _,
            holds:
                StateHolds {
                    places: _,
                    #[cfg(feature = "link-admission")]
                        _admission: _,
                    _state: _,
                    #[cfg(feature = "time-base")]
                        time: _,
                    arena: _,
                },
        } = state;
    };
    // The session's hold of its time base, the watch of the word that its clock moved on, is let
    // go of where it lies after every other part but the arena, each of which may hold a copy of
    // the clock (`TimeBaseClock::of`). Its watch of the session's wake stops first:
    // the stop returns once the time base holds no clone of that waker, so the wake, a field of
    // the engine's half, closes its handles with no word of the program's left to wake them.
    #[cfg(feature = "time-base")]
    {
        // SAFETY: the caller's.
        let moves = unsafe { (*core).holds.time.as_ref() };
        if let Some(moves) = moves {
            moves.stop();
        }
    }
    // SAFETY: the caller's.
    unsafe {
        drop_part(addr_of_mut!((*core).engine));
        drop_part(addr_of_mut!((*core).faces));
        drop_part(addr_of_mut!((*core).app));
        drop_part(addr_of_mut!((*core).departed));
        drop_part(addr_of_mut!((*core).watchers));
        drop_part(addr_of_mut!((*core).decl_watches));
        drop_part(addr_of_mut!((*core).delivery));
        drop_part(addr_of_mut!((*core).entities));
        drop_part(addr_of_mut!((*core).keys));
        drop_part(addr_of_mut!((*core).local_requests));
        drop_part(addr_of_mut!((*core).matching));
        drop_part(addr_of_mut!((*core).replay_pacing));
        drop_part(addr_of_mut!((*core).plane));
        drop_part(addr_of_mut!((*core).holds.places));
        #[cfg(feature = "link-admission")]
        drop_part(addr_of_mut!((*core).holds._admission));
        drop_part(addr_of_mut!((*core).holds._state));
        #[cfg(feature = "time-base")]
        drop_part(addr_of_mut!((*core).holds.time));
        drop_part(addr_of_mut!((*core).holds.arena));
    }
}

/// A part of the engine an open made at its place there, so it lies in no frame of the open: the links
/// ([`links_made`]) and the session's wake ([`wake_made`]). Let go of where it lies if the reserve is
/// refused after it was made, as nothing else holds it until then, and handed to the engine once
/// nothing refuses ([`Self::held`]).
pub(in crate::engine) struct PartMade<T> {
    at: NonNull<T>,
}

impl<T> PartMade<T> {
    /// The part at `at`.
    ///
    /// # Safety
    /// `at` holds a whole `T`, reached by nothing else until it is handed on ([`Self::held`]), and
    /// outlives this value.
    #[inline(always)]
    unsafe fn at(at: *mut T) -> Self {
        Self {
            // SAFETY: the caller's: the place holds a value, and so is not null.
            at: unsafe { NonNull::new_unchecked(at) },
        }
    }

    /// The part handed to the engine, which holds it from here: nothing of the open lets it go.
    #[inline(always)]
    pub(in crate::engine) fn held(self) {
        core::mem::forget(self);
    }
}

impl<T> core::ops::Deref for PartMade<T> {
    type Target = T;

    #[inline(always)]
    fn deref(&self) -> &T {
        // SAFETY: whole by `at`'s contract, and reached through this value alone.
        unsafe { self.at.as_ref() }
    }
}

impl<T> core::ops::DerefMut for PartMade<T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as `deref`.
        unsafe { self.at.as_mut() }
    }
}

impl<T> Drop for PartMade<T> {
    #[inline(always)]
    fn drop(&mut self) {
        // SAFETY: the part is whole at its place, and dropped by nothing else.
        unsafe { let_go_made(self.at.as_ptr()) }
    }
}

/// Make the links of `links` at `at`, over `clock`.
///
/// # Safety
/// `at` is aligned and valid for writes of `L`, reached by nothing else until the links are handed on
/// ([`PartMade::held`]), and outlives the answer.
#[inline(always)]
pub(in crate::engine) unsafe fn links_made<L, C>(
    links: impl LinksAt<L, C>,
    clock: &C,
    at: *mut L,
) -> PartMade<L> {
    // SAFETY: the caller's; a `MaybeUninit` is laid out as the value it holds.
    links.make_at(clock, unsafe { &mut *at.cast() });
    // SAFETY: the caller's, and the links are whole there by `LinksAt::make_at`'s contract.
    unsafe { PartMade::at(at) }
}

/// Make the session's wake of `waits` at `at`, or none there where the session `asks` for none, or
/// answer why the stack makes none. Out of line: the stack answers it by value, which would lie in
/// the open's own frame, the one its deepest ways stand on.
///
/// # Safety
/// As [`links_made`].
#[cfg(any(feature = "time-base", feature = "threads"))]
#[inline(never)]
pub(in crate::engine) unsafe fn wake_made<W: LinkWaits>(
    waits: &W,
    asks: bool,
    at: *mut Option<W::Wake>,
) -> Result<PartMade<Option<W::Wake>>, wz_runtime_coop::session_drive::WakeRefused> {
    let wake = match asks {
        true => waits.wake()?,
        false => None,
    };
    // SAFETY: the caller's.
    Ok(unsafe {
        at.write(wake);
        PartMade::at(at)
    })
}

/// Let go of the part a refused reserve made at `at`: the one body each refusal after the part was
/// made reaches, cold and apart from the open's.
///
/// # Safety
/// `at` holds a whole part, dropped by nothing else, and read by nothing after.
#[cold]
#[inline(never)]
unsafe fn let_go_made<T>(at: *mut T) {
    // SAFETY: the caller's.
    unsafe { drop_part(at) }
}

/// Drop the part of the engine's place at `part`, whatever form the build gave it. The parts' types
/// are chosen by the build (a table lent from the arena is a handle that is `Copy`), so the state's
/// drop names each part once, in its order, and each part's own type decides whether dropping it
/// gives anything back.
///
/// # Safety
///
/// As [`core::ptr::drop_in_place`]: `part` is valid, aligned, holds a value whole, and is dropped
/// by nothing else.
#[inline(always)]
unsafe fn drop_part<T: ?Sized>(part: *mut T) {
    // SAFETY: the caller's.
    unsafe { core::ptr::drop_in_place(part) }
}

/// The lookup of a session that looks its node up over `room`, the room the open admitted
/// (`crate::look_up::admit`); none for a session that does not.
#[cfg(feature = "lookup-walk")]
fn admitted_lookup(
    config: &CoopConfig,
    room: Option<crate::look_up::LookupRoom>,
) -> Option<crate::look_up::Lookup> {
    let ask = config.look_ask()?;
    let made = room.and_then(|room| crate::look_up::Lookup::new(ask.port, room));
    debug_assert!(made.is_some(), "an admitted lookup has its room");
    made
}

/// The parts of the session's state the open makes over the places of the state (`StatePlaces`):
/// the queryables' plane, the delivery a dispatch names and the program's declaration watches.
struct StateParts<Abi: EngineCallbacks> {
    #[cfg(feature = "queryable")]
    plane: Placed<QueryPlane<Abi>>,
    delivery: DispatchDelivery<Abi>,
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    decl_watches: Placed<DeclWatches<Abi::DeclWatch>>,
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    decl_watches: NoDeclWatches,
}

/// The state's parts of [`StateParts`], made in their fields of the places at `places`: the
/// queryables' plane over the Finals and the answers `tables` holds, each Final owed in the ABI's
/// dialect, and the watches with the rows `limits` count, as the reserve judged them ([`watch_rows`]).
///
/// # Safety
/// `places` are the places of the session's state, placed by the open, whose fields of the plane
/// and the watches nothing else reaches: each is written once, here; the state neither moves nor
/// goes back before the owners made here, which the session's state holds and drops before it.
// Inlined into the lend, its one caller, so the open is one body.
#[inline(always)]
unsafe fn state_parts<
    #[cfg(any(
        feature = "queryable",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))] Rec: registry::RowParts,
    Abi: EngineCallbacks,
>(
    #[cfg(feature = "queryable")] config: &CoopConfig,
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    limits: &SessionLimits,
    #[cfg(any(
        feature = "queryable",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    places: NonNull<StatePlaces<Rec, Abi>>,
    #[cfg(feature = "queryable")] tables: PlacedTables,
) -> StateParts<Abi> {
    // The queries the session's queryables are asked wait for their callbacks here, and the
    // Finals of them are held here, in rows the plan counts.
    #[cfg(feature = "queryable")]
    let PlacedTables {
        held_finals,
        refused_replies,
    } = tables;
    #[cfg(feature = "queryable")]
    let mut final_holds = query::FinalHolds::over(held_finals, refused_replies);
    // Each Final is owed in the ABI's dialect: zenoh-pico's carries no QoS of its query's.
    #[cfg(feature = "queryable")]
    final_holds.write_finals_in(config.wire_dialect);
    // SAFETY: the caller's contract, for the queryables' field.
    #[cfg(feature = "queryable")]
    let plane = unsafe { StatePlaces::queries(places, final_holds) };
    let delivery = DispatchDelivery {
        abi: core::marker::PhantomData,
        #[cfg(test)]
        counts: registry::DispatchCounts::default(),
    };
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    let watches = watch_rows::<Abi>(limits);
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    debug_assert!(watches.is_ok(), "the reserve judged the watches");
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    let decl_watches =
        // SAFETY: the caller's contract, for the watches' field: the watches are held by their
        // owner in the session's state, and reached by the engine and the observers by handles
        // they read only while that state stands (`DeclWatches`).
        unsafe {
            StatePlaces::decl_watches(
                places,
                watches.unwrap_or_default(),
                limits.max_keyexpr_bytes(),
            )
        };
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    let decl_watches = NoDeclWatches;
    StateParts {
        #[cfg(feature = "queryable")]
        plane,
        delivery,
        decl_watches,
    }
}

/// The watches of the peers' declarations `limits` admits, at most the build's: refused where they
/// are past it, before the open takes anything.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
fn watch_rows<Abi: EngineCallbacks>(limits: &SessionLimits) -> Result<usize, ArenaRefused> {
    DeclWatches::<Abi::DeclWatch>::rows(limits).map_err(ArenaRefused::Lend)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use core::mem::MaybeUninit;

    /// A part that counts its drops.
    struct Counted<'a>(&'a Cell<u32>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// A part made at its place in the engine is let go of there, once, where the open is refused
    /// after it, and stays whole there once the engine holds it. Turned red by a guard that leaves a
    /// refused open's part, whose handles of the system stay open then, or by one that lets go of a
    /// part the engine holds (`PartMade::held`).
    #[test]
    fn a_part_made_in_place_goes_with_a_refused_open_and_stays_once_held() {
        for held in [false, true] {
            let drops = Cell::new(0);
            let mut place = MaybeUninit::uninit();
            place.write(Counted(&drops));
            // SAFETY: the place holds the value, and is reached through the guard alone while it
            // stands.
            let made = unsafe { PartMade::at(place.as_mut_ptr()) };
            assert_eq!(made.0.get(), 0, "CONTROL: whole at its place");
            match held {
                true => made.held(),
                false => drop(made),
            }
            assert_eq!(drops.get(), u32::from(!held), "held: {held}");
            if held {
                // SAFETY: the guard left the value whole, and nothing else holds it.
                unsafe { place.assume_init_drop() };
            }
        }
    }
}
