// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open's lend: the session's image taken, its tables made and written where the engine keeps
//! them ([`lend_session`]), and the open's hold of them until nothing after it refuses
//! ([`OpenHold`]). The lend has one body for each form of the session's tables, each in a module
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
/// counts the faces' and the groups' rows and the link admission are made by, the places of the
/// faces' rooms, the span of the session's runtime where the arena holds it, and the Router of the
/// dial role's link where its row lies inline in the engine's place. Everything else the lend made
/// is written where the engine keeps it ([`OpenHold`]), or lent the session's links there.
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
    /// The rows of the faces' read slots and send places the plan laid out, the dial role's
    /// first (`ArenaPlan::lay_direct_faces`): what the open counts them by where the tables take
    /// their memory on use, and the claims of the faces' leaders by.
    #[cfg(all(any(feature = "listen", feature = "group"), any(wz_on_use, wz_leaders)))]
    pub(in crate::engine) face_rows: usize,
    /// The links the plan holds buffers for: the rows of the session's link admission, and the gates
    /// of its gate table where the tables take their memory on use.
    #[cfg(feature = "link-admission")]
    pub(in crate::engine) link_rows: usize,
    /// The places of the faces' rooms, a row for each set of face tables (`LinkRooms::init_at`).
    pub(in crate::engine) room_places: RoomPlaces,
    /// The rows of the session's gossip, taken by the open as it makes the gossip; none for a
    /// session that does not gossip.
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
    /// The place of the session's link admission, whose rows are the heap's.
    #[cfg(feature = "link-admission")]
    pub(in crate::engine) admission_at: VacantOf<Admission<C>>,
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

/// What the open's hold hands back as it is given up (`OpenHold::let_go`): the engine's place, what
/// was lent beside it, and what the open fills or keeps.
pub(in crate::engine) type GivenUp<L, C, Abi> = (
    SharedClaim<Session<L, C, Abi>>,
    LentBeside,
    OpenPlaces<L, C>,
);

/// The rows and slots of the session's udp ports, which the lend hands back apart from the lend the
/// open holds where it lies ([`lend_session`]): the links take them before the open's last refusal,
/// the heap's book of them, so the lend a refusal lets go of holds none.
#[cfg(feature = "udp-listen")]
pub(in crate::engine) type PortsLent =
    <crate::LinkCount as wz_runtime_coop::link_cells::CountKind>::Ports;

/// The open's hold of what [`lend_session`] wrote where the engine is kept, and of what it lent
/// beside it ([`LentBeside`]): the open's frame holds no table of the session, and each part is
/// written once, where it stays. A refusal of the open after the lend lets go of each part the lend
/// wrote, where it lies, and gives the engine's place back unwritten (`Drop`); once nothing of the
/// open refuses, the hold is given up ([`Self::let_go`]) and the open writes the rest of the
/// engine around the parts in place. What the open fills of the memory the form of the session's
/// tables holds (the places, the ports' rows, the runtime) the lend made with the parts, and the
/// hold hands it back as it is given up ([`OpenPlaces`]); the faces' and the groups' rows the open
/// asks of the hold, which answers by the form's module.
pub(in crate::engine) struct OpenHold<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    /// Let go of first on a refusal, as what the open makes after the lend was: the runtime holds
    /// a count of the block it lies in.
    places: core::mem::ManuallyDrop<OpenPlaces<L, C>>,
    /// Let go of next on a refusal, before the parts written in place: each is lent from the
    /// arena the place holds last.
    beside: core::mem::ManuallyDrop<LentBeside>,
    /// The rows of the faces and the groups the lend lent from the arena, no table made over them
    /// until the open makes it (`Self::face_slots`, `Self::group_table`): they hold no value, so
    /// neither a refusal nor the hold given up drops anything of them.
    #[cfg(all(not(wz_on_use), any(feature = "listen", feature = "group")))]
    rows: region::LentRows<L, C, Abi>,
    /// The engine's place: written in part, so let go of as a claim, which drops nothing of it.
    claim: SharedClaim<Session<L, C, Abi>>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    OpenHold<L, C, Abi>
{
    /// The engine's place, which the claim holds.
    fn engine_at(&self) -> *mut Session<L, C, Abi> {
        self.claim.value().as_ptr()
    }

    /// The place of the engine's state, beside its lock, which is not made yet.
    fn state_at(&self) -> *mut EngineState<L, C, Abi> {
        // SAFETY: the claim's place is valid for writes of an engine, aligned for it, so the place
        // of its lock lies inside it and is not null.
        unsafe { Session::state_place(NonNull::new_unchecked(self.engine_at())) }.as_ptr()
    }

    /// The table of chain buffers the faces' Routers stage their chains in.
    #[cfg(any(
        feature = "group",
        all(feature = "listen", feature = "reassembly-router")
    ))]
    fn chains(&self) -> &ChainSource {
        // SAFETY: as `Self::endpoints`.
        unsafe { &(*self.state_at()).engine.face_chains }
    }

    /// The lookup of the dial walk, where the session looks its node up.
    #[cfg(feature = "lookup-walk")]
    pub(in crate::engine) fn lookup(&mut self) -> Option<&mut crate::look_up::Lookup> {
        // SAFETY: as `Self::endpoints`.
        unsafe { (*self.state_at()).engine.lookup.as_mut() }
    }

    /// The rows of the endpoints' texts, written where the transport keeps them.
    pub(in crate::engine) fn endpoints(&mut self) -> &mut EndpointTexts<crate::StatePolicy> {
        // SAFETY: the lend wrote the field whole (`lend_session`), and the hold, borrowed mutably,
        // is the one way to it.
        unsafe { &mut (*self.state_at()).engine.transport.endpoints }
    }

    /// The state the places of the session's own values lie in.
    #[cfg(feature = "connectivity")]
    pub(in crate::engine) fn state(&self) -> &StateHold<FaceRec<C, L, Abi>, Abi> {
        // SAFETY: as `Self::endpoints`.
        unsafe { &(*self.state_at()).holds._state }
    }

    /// What the lend lent beside the engine's place, read before the hold is given up where the
    /// open makes a part of the engine of a count the lend handed back.
    #[cfg(any(
        feature = "link-admission",
        wz_gossip_rows,
        all(wz_leaders, any(feature = "listen", feature = "group"))
    ))]
    pub(in crate::engine) fn beside(&mut self) -> &mut LentBeside {
        &mut self.beside
    }

    /// The hold given up, nothing of the open refusing from here: the engine's place, its parts the
    /// lend wrote there now the open's to finish, what was lent beside it, and what the open fills
    /// or keeps.
    pub(in crate::engine) fn let_go(self) -> GivenUp<L, C, Abi> {
        let this = core::mem::ManuallyDrop::new(self);
        // SAFETY: `this` is never dropped, so each field is read out of it once, here.
        unsafe {
            (
                core::ptr::read(&this.claim),
                core::mem::ManuallyDrop::into_inner(core::ptr::read(&this.beside)),
                core::mem::ManuallyDrop::into_inner(core::ptr::read(&this.places)),
            )
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Drop
    for OpenHold<L, C, Abi>
{
    fn drop(&mut self) {
        #[cfg(any(
            all(wz_one_lock, any(feature = "listen", feature = "group")),
            wz_owes_answers
        ))]
        let engine = self.engine_at();
        // SAFETY: the hold holds what the lend lent beside the place and each part it wrote at the
        // place (`lend_session`), each whole and dropped by nothing else; each is let go of once,
        // in the order the session's own drop lets go of them: what the open would fill or keep
        // first, then what was lent beside the place, the kept publishes' table before the state, as the session's drop empties it,
        // the state's parts the lend wrote (`let_go_state`), and the kept requests after the
        // state, as the session's fields after its state. The claim, a field dropped after this
        // body, gives the place back and drops nothing of it.
        unsafe {
            core::mem::ManuallyDrop::drop(&mut self.places);
            core::mem::ManuallyDrop::drop(&mut self.beside);
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            drop_part(addr_of_mut!((*engine).handed));
            let_go_state(self.state_at(), Written::Lent);
            #[cfg(wz_owes_answers)]
            drop_part(addr_of_mut!((*engine).requests_kept));
        }
    }
}

/// How much of the session's state is written at the engine's place: the parts the open's lend
/// wrote, an open refused after the lend and before its engine was finished, or the whole state.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::engine) enum Written {
    /// The parts `lend_session` writes.
    Lent,
    /// Every part: the state of a session the open finished.
    Whole,
}

/// Let go of the session's state at `core`, each part once and where it lies, in the order the
/// state declares its parts: the engine's half, the faces, the application's tables and what the
/// faces that went owe, the watches and the delivery, the keys after every table that keeps one
/// there, the planes, and the held parts last, the arena last of them. One body for the session's
/// drop (`Written::Whole`) and for an open refused after its lend (`Written::Lent`), which lets go
/// of the parts the lend wrote in that same order and passes over the rest, which it never wrote:
/// the state's cell drops none of it.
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
                    #[cfg(not(wz_on_use))]
                        arena: _,
                },
        } = state;
    };
    let whole = written == Written::Whole;
    // SAFETY: the caller's, for each part `written` names; a part it does not is passed over.
    unsafe {
        if whole {
            drop_part(addr_of_mut!((*core).engine));
        } else {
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
        #[cfg(not(wz_on_use))]
        drop_part(addr_of_mut!((*core).holds.arena));
    }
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
    /// (`SessionPlan::shape`), under the config's limits, and after them those its holds name
    /// (`lay_out_open`), laid out in `laid_out`, which the open's frame holds: the plan is read
    /// where it lies and never handed back by value.
    fn plan<'p>(
        &self,
        #[cfg(any(feature = "runtime-plan", test))] config: &CoopConfig<Counted>,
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
                open.lay_out(shape, resolve_limits(config))?;
                lay_out_open(&mut open, holds)?;
                Ok(&*laid_out.write(open))
            }
        }
    }
}

/// The lookup of a session that looks its node up (`CoopConfig::look_ask`), each look's place
/// taken of `room`, as the form of the session's tables gives it; none for a session that does
/// not. No room, or too short a one, is no memory for a look, and the open is refused before
/// anything is written.
#[cfg(feature = "lookup-walk")]
fn look_up(
    config: &CoopConfig<Counted>,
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
/// places of the state (`StatePlaces`): the queryables' plane, the delivery of the plane's
/// queries and the program's declaration watches.
struct StateParts<Abi: EngineCallbacks> {
    #[cfg(feature = "queryable")]
    plane: Placed<QueryPlane<Abi>>,
    delivery: OwnGetDelivery<Abi>,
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
    ))] Rec: 'static,
    Abi: EngineCallbacks,
>(
    #[cfg(any(
        feature = "queryable",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    config: &CoopConfig<Counted>,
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
    let PlacedTables {
        held_finals,
        kept_answers,
    } = tables;
    #[cfg(feature = "queryable")]
    let mut final_holds = query::FinalHolds::keeping(held_finals, query::Kept::over(kept_answers));
    // Each Final is owed in the ABI's dialect: zenoh-pico's carries no QoS of its query's.
    #[cfg(feature = "queryable")]
    final_holds.write_finals_in(config.wire_dialect);
    // SAFETY: the caller's contract, for the queryables' field.
    #[cfg(feature = "queryable")]
    let plane = unsafe { StatePlaces::queries(places, final_holds) };
    let delivery = OwnGetDelivery {
        abi: core::marker::PhantomData,
        // SAFETY: the delivery is dropped before the plane wherever both are held: in
        // the session's state, which holds the plane in a field after it.
        #[cfg(feature = "local-queryable")]
        plane: unsafe { plane.share() },
        #[cfg(test)]
        counts: registry::DispatchCounts::default(),
    };
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    let decl_watches = {
        let limits = resolve_limits(config);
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
