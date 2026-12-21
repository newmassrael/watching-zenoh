// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open's lend: the session's image taken, its tables made and written where the engine keeps
//! them ([`lend_session`]), and what it hands back until the open gives it up (`let_go`): where
//! the session's block holds its tables nothing refuses after the lend, and where they take their
//! memory on use the hand back is a hold that lets go of the parts on a refusal. The lend has one body for each form of the session's tables, each in a module
//! of its own: where the build lays the session's block out (`region`), every table is lent from
//! the block's arena as the plan laid it out; where the tables take their memory on use
//! (`on_use`), each is counted and takes its rows at its first row. What both make the same way
//! is made here, and what the open asks of the hold in either form is asked by one name.

use super::*;
use crate::arena::RegionPlan;

#[cfg(not(wz_on_use))]
mod region;
#[cfg(not(wz_on_use))]
pub(in crate::engine) use region::image_block_layout;
#[cfg(not(wz_on_use))]
pub(in crate::engine) use region::lend_session;

#[cfg(wz_on_use)]
mod on_use;
#[cfg(wz_on_use)]
pub(in crate::engine) use on_use::image_block_layout;
#[cfg(wz_on_use)]
pub(in crate::engine) use on_use::lend_session;

/// What the open lent that the engine's place does not keep as it was lent ([`lend_session`]): the
/// places of the faces' rooms, and the Router of the dial role's link where its row lies inline in the engine's place.
/// Everything else the lend made is written where the engine keeps it, or lent the session's links
/// there.
pub(in crate::engine) struct LentBeside {
    /// Where the receive buffers of the groups the session may join come from
    /// (`SessionLinks::lend_groups`).
    #[cfg(feature = "group")]
    pub(in crate::engine) groups:
        <crate::LinkCount as wz_runtime_coop::link_cells::CountKind>::Groups,
    /// The Router of the dial role's link, which the read steps itself (`direct`), where its row
    /// lies inline in the engine's place and the session's policy rejoins in Routers.
    #[cfg(all(
        not(any(feature = "listen", feature = "group")),
        feature = "reassembly-router"
    ))]
    pub(in crate::engine) router: Option<SessionReassembly>,
    /// The places of the faces' rooms, a row for each set of face tables (`LinkRooms::init_at`).
    pub(in crate::engine) room_places: RoomPlaces,
    /// The rows of the session's gossip, every row filled, taken by the open as it makes the
    /// gossip; none for a session that does not gossip.
    #[cfg(wz_gossip_rows)]
    pub(in crate::engine) gossip: Option<gossip::held::GossipRows>,
}

/// A place the open reserves for one value and fills once nothing after it refuses: a span of the
/// session's arena where it holds the tables, an allocation of its own where they take their
/// memory on use.
#[cfg(not(wz_on_use))]
pub(in crate::engine) type VacantOf<T> = wz_session_core::placed::Vacant<T>;
/// See the form of a build that lays the session's block out.
#[cfg(wz_on_use)]
pub(in crate::engine) type VacantOf<T> = crate::engine::state_places::OwnVacant<T>;

/// What the open fills or keeps once nothing after it refuses, made by the lend before any part is
/// written where the engine keeps it ([`lend_session`]): where the session's block holds its tables,
/// placed in the lend's one pass of the arena and refused with it; where the tables take their
/// memory on use, taken of the allocator before the first part is written. So nothing the open
/// makes of the memory refuses after the lend.
pub(in crate::engine) struct OpenPlaces<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
    /// The place of the faces' rooms (`LinkRooms::init_at`).
    pub(in crate::engine) rooms_at: VacantOf<LinkRooms<L::Waits>>,
    /// The place of the session's link admission.
    #[cfg(feature = "link-admission")]
    pub(in crate::engine) admission_at: VacantOf<Admission<C>>,
    /// The session's link admission, over its rows of the arena where it holds the tables and of
    /// the heap where they take their memory on use, written in its place once nothing after it
    /// refuses.
    #[cfg(feature = "link-admission")]
    pub(in crate::engine) admission: Admission<C>,
    /// The place of the cell of the session's entropy source (`ArenaPlan::lay_entropy`), of the
    /// bytes `entropy_cell_bytes` gives for the source of the links.
    #[cfg(not(wz_on_use))]
    pub(in crate::engine) entropy_at: core::ptr::NonNull<u8>,
    /// The rows of the ports the config lists, one for each port.
    #[cfg(feature = "listen")]
    pub(in crate::engine) port_rows: ListenRows<ListenerOf<L>, crate::StatePolicy>,
    /// The session's runtime, its task and timer tables made once for the session's life: in the
    /// arena's span where the arena holds it, of the allocator where the tables take their memory
    /// on use.
    pub(in crate::engine) runtime: CoopRuntime<C>,
    /// The runtime's local set.
    pub(in crate::engine) local: CoopLocalSet<C>,
}

/// What the open asks of its lend beside where it lends from ([`lend_session`]): the config, the
/// texts of its endpoints, the session's policy where the lend reads it, what the groups' rows are
/// made of beside their endpoints, and the runtime's tables over the session's clock.
pub(in crate::engine) struct LendAsks<'a, C> {
    /// The config the session opens with, read where the build carries what reads it.
    #[cfg(any(
        feature = "app-transport",
        feature = "link-settings",
        feature = "lookup-walk",
        feature = "queryable"
    ))]
    pub(in crate::engine) config: &'a CoopConfig,
    /// The session limits the tables are held to.
    pub(in crate::engine) limits: &'a SessionLimits,
    /// The texts of the endpoints, written into the rows the plan laid out for them, and the groups
    /// the session joins, each read into its row.
    pub(in crate::engine) texts: &'a OpenEndpoints<'a>,
    /// The policy the faces' and the dial role's Routers are made under.
    #[cfg(feature = "reassembly-router")]
    pub(in crate::engine) policy: &'a SessionPolicy,
    /// The keys the groups' members hash under.
    #[cfg(feature = "group")]
    pub(in crate::engine) member_keys: group::MemberKeys,
    /// The statements of the links, each group's read beside its endpoint.
    #[cfg(all(feature = "group", feature = "link-settings"))]
    pub(in crate::engine) statements: &'a wz_session_core::link_settings::LinkStatements,
    /// The task and timer tables the session's runtime is made with.
    pub(in crate::engine) tables: RuntimeTables,
    /// The clock the runtime runs over.
    pub(in crate::engine) clock: &'a C,
    /// The handles the session's links may hold at once, which the stack's waits keep for.
    pub(in crate::engine) handles: usize,
}

/// What the open's lend hands back ([`lend_session`]), the open's last refusal behind it: the
/// engine's place, its parts the lend wrote there now the open's to finish, what was lent beside
/// it, what the open fills or keeps, and the parts made in place once the parts they are made over
/// were written.
pub(in crate::engine) struct Lent<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    /// The engine's place: written in part, the open writes the rest around the parts in place.
    pub(in crate::engine) claim: SharedClaim<Session<L, C, Abi>>,
    /// What was lent beside the engine's place.
    pub(in crate::engine) beside: LentBeside,
    /// What the open fills or keeps.
    pub(in crate::engine) places: OpenPlaces<L, C>,
    /// The read slots and send places of the faces, the dial role's first, each with a Router of
    /// its own over the session's chain buffers.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(in crate::engine) faces: direct::FaceSlots<L, C, Abi>,
    /// The rows of the groups the config states, each made where it lies: their one owner.
    #[cfg(feature = "group")]
    pub(in crate::engine) groups: group::GroupRows<SinkOf<L>, C, GroupOf<L>, Abi>,
    /// The place of each face's claim: a read that leads a pass holds what it claims there.
    #[cfg(wz_leaders)]
    pub(in crate::engine) claim_room: direct::ClaimRoom<L, C, Abi>,
    /// The room of the waits the session's read makes at once, which its reader holds for the
    /// session's life (`direct::ReaderOwn`): over rows of the arena where it holds the tables,
    /// which the image gives back with them, and over `wait_rows` where they take their memory on
    /// use.
    pub(in crate::engine) room: WaitRows,
    /// The block of the heap the room's rows lie in, taken before the image where the tables take
    /// their memory on use, held by the reader beside the room and given back when it goes.
    #[cfg(wz_on_use)]
    pub(in crate::engine) wait_rows: wz_heap::Block<[wz_runtime_coop::session_drive::LinkWait]>,
    /// The faces' plane, no watcher yet: the plane holds its watchers itself and each face's place
    /// its changes, so a program that watches after the open is told its faces with nothing
    /// allocated.
    #[cfg(feature = "connectivity")]
    pub(in crate::engine) watchers: Placed<FacePlane<Abi>>,
    /// The session's waits, taken once for its life of the links made at their place, once they
    /// were lent their wake ([`session_waits`]).
    pub(in crate::engine) waits: L::Waits,
}

/// Lend `links` the one wake their waits park on, at `place` (`SessionLinks::lend_wake`): before
/// the session's waits are taken, so the waits, the session's wake made of them and every waiter
/// on the links park on it.
///
/// # Safety
/// As `SessionLinks::lend_wake`'s, for `place`.
#[cfg(all(feature = "app-transport", not(wz_on_use)))]
#[inline(always)]
pub(in crate::engine) unsafe fn lend_wake<L: CoopLinks>(
    links: &mut L,
    place: wz_runtime_coop::session_drive::WakePlace,
) -> Result<(), OpenError> {
    // SAFETY: the caller's.
    unsafe { links.lend_wake(place) }.map_err(|bytes| OpenError::from(heap_refused(bytes)))
}

/// The session's waits, taken once for its life (`SessionLinks::waits`), after any wake its links
/// are lent (`SessionLinks::lend_wake`): its wake is made of them, and its rooms wait with them, so a stack whose waits
/// are made anew at each ask (a port of the session's own) wakes the waits the reader waits on.
/// What the stack's waits keep for each of the `handles` the session's links may hold at once is
/// kept now: a link placed, accepted or dialled after the open takes nothing of the heap for its
/// wait.
#[inline(always)]
pub(in crate::engine) fn session_waits<L: CoopLinks>(
    links: &L,
    handles: usize,
) -> Result<L::Waits, OpenError> {
    let waits = links.waits();
    waits.hold_links(handles).map_err(|refused| match refused {
        wz_runtime_coop::session_drive::LinksRefused::NoMemory { bytes } => {
            OpenError::from(ArenaRefused::NoMemory { bytes })
        }
        #[cfg(windows)]
        wz_runtime_coop::session_drive::LinksRefused::NoWait { code } => OpenError::NoWait { code },
    })?;
    Ok(waits)
}

/// The rows of the session's link admission where the tables take their memory on use, a row of
/// the heap for each link the plan holds buffers for, `links`: a link the session takes after its
/// open is admitted in place. Reserved before the image is taken, as they read nothing of it: a
/// heap that refuses the rows refuses the open there.
#[cfg(all(feature = "link-admission", wz_on_use))]
fn admission_rows(links: usize) -> Result<LinkBookRows<AdmissionPolicy>, ArenaRefused> {
    LinkBookRows::try_reserved(wz_session_core::limit_binding::Quota::at_most(links)).ok_or_else(
        || {
            heap_refused(
                links.saturating_mul(wz_session_core::link_admission::LinkBook::row_bytes()),
            )
        },
    )
}

/// The place of each face's claim for `face_sets` sets, the plan's, of the heap before the image
/// is taken, where the tables take their memory on use.
#[cfg(all(wz_leaders, wz_on_use))]
fn claim_room<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    face_sets: usize,
) -> Result<direct::ClaimRoom<L, C, Abi>, ArenaRefused> {
    direct::ClaimRoom::<L, C, Abi>::reserved(face_sets)
        .ok_or_else(|| lend_exhausted(direct::ClaimRoom::<L, C, Abi>::bytes(face_sets)))
}

/// How much of the session's state is written at the engine's place: the parts the open's lend
/// wrote, an open refused after the lend and before its engine was finished, or the whole state.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::engine) enum Written {
    /// The parts `lend_session` writes, where the tables take their memory on use: the one form
    /// that takes memory after it has written them.
    #[cfg(wz_on_use)]
    Lent,
    /// Every part: the state of a session the open finished.
    Whole,
}

/// Let go of the session's state at `core`, each part once and where it lies, in the order the
/// state declares its parts: the engine's half, the faces, the application's tables and what the
/// faces that went owe, the watches and the delivery, the keys after every table that keeps one
/// there, the planes, and the held parts last, the arena last of them. One body for the session's
/// drop (`Written::Whole`) and, where the tables take their memory on use, for an open refused
/// after its lend (`Written::Lent`), which lets go
/// of the parts the lend wrote in that same order and passes over the rest, which it never wrote:
/// the state's cell drops none of it. The session's hold of its time base goes after every part
/// but the arena.
///
/// # Safety
/// `core` is the place of the session's state, the parts `written` names whole there and dropped
/// by nothing else, and nothing reads the state after.
#[inline(never)]
pub(in crate::engine) unsafe fn let_go_state<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: *mut EngineState<L, C, Abi>,
    written: Written,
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
            key_ids: _,
            local_requests: _,
            matching: _,
            replay_pacing: _,
            plane: _,
            gets: _,
            holds:
                StateHolds {
                    places: _,
                    #[cfg(feature = "link-admission")]
                        _admission: _,
                    _state: _,
                    #[cfg(feature = "time-base")]
                        time: _,
                    #[cfg(not(wz_on_use))]
                        arena: _,
                },
        } = state;
    };
    let whole = written == Written::Whole;
    // The session's hold of its time base, the watch of the word that its clock moved on, is let
    // go of where it lies after every other part but the arena, each of which may hold a copy of
    // the clock (`TimeBaseClock::of`). Its watch of the session's wake goes first: a later watch
    // takes the place of the open's, whose drop returns once the time base holds no clone of that
    // waker, so the wake, a field of the engine's half, closes its handles with no word of the
    // program's left to wake them. The lend writes no watch: an open refused after its lend lets
    // go of the parts it wrote while the opener holds the config's hold.
    #[cfg(feature = "time-base")]
    if whole {
        // SAFETY: the caller's, for the held parts, which `Written::Whole` names whole.
        let moves = unsafe { (*core).holds.time.as_ref() };
        if let Some(moves) = moves {
            // SAFETY: the watch stays where it lies until its drop below.
            unsafe { core::pin::Pin::new_unchecked(moves) }
                .watch(core::task::Waker::noop().clone());
        }
    }
    // SAFETY: the caller's, for each part `written` names; a part it does not is passed over.
    unsafe {
        if whole {
            drop_part(addr_of_mut!((*core).engine));
        } else {
            // The links the lend made at their place first, as the engine's drop lets them go
            // before the parts beside them.
            drop_part(LinkSupervisor::links_at(addr_of_mut!(
                (*core).engine.transport.links
            )));
            drop_part(addr_of_mut!((*core).engine.face_chains));
            drop_part(addr_of_mut!((*core).engine.transport.endpoints));
            #[cfg(feature = "lookup-walk")]
            drop_part(addr_of_mut!((*core).engine.lookup));
        }
        drop_part(addr_of_mut!((*core).faces));
        drop_part(addr_of_mut!((*core).app));
        drop_part(addr_of_mut!((*core).departed));
        if whole {
            drop_part(addr_of_mut!((*core).watchers));
        }
        drop_part(addr_of_mut!((*core).decl_watches));
        drop_part(addr_of_mut!((*core).delivery));
        if whole {
            drop_part(addr_of_mut!((*core).entities));
        }
        drop_part(addr_of_mut!((*core).keys));
        if whole {
            drop_part(addr_of_mut!((*core).key_ids));
            drop_part(addr_of_mut!((*core).local_requests));
            drop_part(addr_of_mut!((*core).matching));
            drop_part(addr_of_mut!((*core).replay_pacing));
        }
        // The lend writes the queryables' plane where the build holds one.
        #[cfg(feature = "queryable")]
        drop_part(addr_of_mut!((*core).plane));
        #[cfg(not(feature = "queryable"))]
        if whole {
            drop_part(addr_of_mut!((*core).plane));
        }
        drop_part(addr_of_mut!((*core).gets));
        drop_part(addr_of_mut!((*core).holds.places));
        #[cfg(feature = "link-admission")]
        if whole {
            drop_part(addr_of_mut!((*core).holds._admission));
        }
        drop_part(addr_of_mut!((*core).holds._state));
        #[cfg(feature = "time-base")]
        if whole {
            drop_part(addr_of_mut!((*core).holds.time));
        }
        #[cfg(not(wz_on_use))]
        drop_part(addr_of_mut!((*core).holds.arena));
    }
}

/// The links an open made at their place in the engine's transport ([`LinksAt`]), where the
/// session's tables are the arena's: let go of where they lie if the lend is refused after it made
/// them, as nothing else holds them until the engine is written whole, and handed to the engine
/// once nothing refuses ([`Self::held`]).
#[cfg(not(wz_on_use))]
pub(in crate::engine) struct LinksMade<L> {
    at: NonNull<L>,
}

#[cfg(not(wz_on_use))]
impl<L> LinksMade<L> {
    /// Make the links of `links` at `at`, over `clock`.
    ///
    /// # Safety
    /// `at` is aligned and valid for writes of `L`, reached by nothing else until the links are
    /// handed on ([`Self::held`]), and outlives this value.
    #[inline(always)]
    pub(in crate::engine) unsafe fn make<C>(
        links: impl LinksAt<L, C>,
        clock: &C,
        at: *mut L,
    ) -> Self {
        // SAFETY: the caller's: the place is valid, and so not null.
        let at = unsafe { NonNull::new_unchecked(at) };
        // SAFETY: the caller's; a `MaybeUninit` is laid out as the value it holds.
        links.make_at(clock, unsafe { &mut *at.as_ptr().cast() });
        Self { at }
    }

    /// The links, written whole at their place by `LinksAt::make_at`'s contract.
    #[inline(always)]
    pub(in crate::engine) fn links(&mut self) -> &mut L {
        // SAFETY: written whole by `make`, and reached through this value alone.
        unsafe { self.at.as_mut() }
    }

    /// The links handed to the engine, which holds them from here: nothing of the lend lets them go.
    #[inline(always)]
    pub(in crate::engine) fn held(self) {
        core::mem::forget(self);
    }
}

#[cfg(not(wz_on_use))]
impl<L> Drop for LinksMade<L> {
    #[inline(always)]
    fn drop(&mut self) {
        // SAFETY: the links are whole at their place, and dropped by nothing else.
        unsafe { let_go_links(self.at.as_ptr()) }
    }
}

/// Let go of the links a refused lend made at `at`: the one body each refusal after the links
/// were made reaches, cold and apart from the open's.
///
/// # Safety
/// `at` holds whole links, dropped by nothing else, and read by nothing after.
#[cfg(not(wz_on_use))]
#[cold]
#[inline(never)]
unsafe fn let_go_links<L>(at: *mut L) {
    // SAFETY: the caller's.
    unsafe { drop_part(at) }
}

/// Drop the part of the engine's place at `part`, whatever form the build gave it. The parts' types
/// are chosen by the build (a table lent from the arena is a handle that is `Copy`, the same table
/// taken of the allocator owns what it holds), so the hold's drop names each part once, in its
/// order, and each part's own type decides whether dropping it gives anything back.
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

impl<'h> OpenFrom<'h> {
    /// The plan the open reserves and lends by: a region's, read where the region keeps it, or
    /// (`runtime-plan`) the rows of the config's shape over the session's links
    /// ([`OpenFrom::Config`]), under the config's limits, among those its holds name
    /// (`lay_out_open`), laid out in `laid_out`, which the open's frame holds: the plan is read
    /// where it lies and never handed back by value.
    fn plan<'p>(
        &self,
        #[cfg(any(feature = "runtime-plan", test))] limits: &SessionLimits,
        #[cfg(any(feature = "runtime-plan", test))] laid_out: &'p mut core::mem::MaybeUninit<
            RegionPlan,
        >,
    ) -> Result<&'p RegionPlan, ArenaRefused>
    where
        'h: 'p,
    {
        match *self {
            Self::Region(region) => Ok(region.plan()),
            #[cfg(any(feature = "runtime-plan", test))]
            Self::Config(ref holds, shape) => {
                #[cfg(feature = "runtime-plan")]
                let mut open = OpenPlan::blank();
                #[cfg(not(feature = "runtime-plan"))]
                let mut open = ArenaPlan::vacant();
                lay_out_open(&mut open, holds, shape, limits)?;
                Ok(&*laid_out.write(open))
            }
        }
    }
}

/// The lookup of a session that looks its node up over `room`, the room the open admitted
/// (`crate::look_up::admit`); none for a session that does not.
#[cfg(all(feature = "lookup-walk", not(wz_on_use)))]
fn admitted_lookup(
    config: &CoopConfig,
    room: Option<crate::look_up::LookupRoom>,
) -> Option<crate::look_up::Lookup> {
    let ask = config.look_ask()?;
    let made = room.and_then(|room| crate::look_up::Lookup::new(ask.port, room));
    debug_assert!(made.is_some(), "an admitted lookup has its room");
    made
}

/// The lookup of a session that looks its node up (`CoopConfig::look_ask`), each look's place
/// taken of `room`, the allocator's; none for a session that does not. No room, or too short a
/// one, is no memory for a look, and the open is refused before anything is written.
#[cfg(all(feature = "lookup-walk", wz_on_use))]
fn look_up(
    config: &CoopConfig,
    room: Option<crate::look_up::LookupRoom>,
) -> Result<Option<crate::look_up::Lookup>, ArenaRefused> {
    match config.look_ask() {
        Some(ask) => room
            .and_then(|room| crate::look_up::Lookup::new(ask.port, room))
            .map(Some)
            .ok_or(ArenaRefused::NoMemory {
                bytes: crate::look_up::lookup_place(ask.port).size(),
            }),
        None => Ok(None),
    }
}

/// The parts of the session's state the open makes the same way in either form, each over the
/// places of the state (`StatePlaces`): the queryables' plane, the delivery a
/// dispatch names and the program's declaration watches.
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
/// dialect, and the watches with the rows `config`'s limits count. Refused, having written
/// nothing that outlives the refusal, when the watches' rows are past the address space.
///
/// # Safety
/// `places` are the places of the session's state, placed by the open, whose fields of the plane
/// and the watches nothing else reaches: each is written once, here; the state neither moves nor
/// goes back before the owners made here, which the session's state holds and drops before it.
// Inlined into the lend, its one caller in either form, so the open is one body.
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
) -> Result<StateParts<Abi>, ArenaRefused> {
    // The queries the session's queryables are asked wait for their callbacks here, and the
    // Finals of them are held here, in rows the plan counts.
    #[cfg(feature = "queryable")]
    let PlacedTables { held_finals } = tables;
    #[cfg(feature = "queryable")]
    let mut final_holds = query::FinalHolds::over(held_finals);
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
    let decl_watches = {
        let rows = DeclWatches::<Abi::DeclWatch>::rows(limits).map_err(ArenaRefused::Lend)?;
        // SAFETY: the caller's contract, for the watches' field: the watches are held by their
        // owner in the session's state, and reached by the engine and the observers by handles
        // they read only while that state stands (`DeclWatches`).
        unsafe { StatePlaces::decl_watches(places, rows, limits.max_keyexpr_bytes()) }
    };
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    let decl_watches = NoDeclWatches;
    Ok(StateParts {
        #[cfg(feature = "queryable")]
        plane,
        delivery,
        decl_watches,
    })
}

#[cfg(all(test, feature = "link-admission", wz_on_use))]
mod tests {
    use super::*;
    use wz_session_core::link_admission::LinkBook;

    /// Where the tables take their memory on use, the link admission's rows are the heap's, one
    /// for each of the plan's links, and a heap that refuses them refuses the open as memory, by
    /// the bytes of the rows. Turned red by rows of another count, or a refusal of other bytes or
    /// of another kind.
    #[test]
    fn the_admissions_rows_are_the_plans_links_and_their_refusal_is_memory() {
        let order = wz_session_core::policy::SessionPolicy::defaults().link_tie_order();
        let book = LinkBook::over(&[0x01], order, admission_rows(4).expect("four rows"));
        assert_eq!(
            book.rows(),
            wz_session_core::limit_binding::Quota::at_most(4)
        );
        let past = usize::MAX / LinkBook::row_bytes();
        assert_eq!(
            admission_rows(past).err(),
            Some(ArenaRefused::NoMemory {
                bytes: past * LinkBook::row_bytes()
            })
        );
    }
}
