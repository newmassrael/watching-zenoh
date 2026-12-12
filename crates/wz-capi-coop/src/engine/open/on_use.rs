// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open's lend where the session's tables take their memory on use: the image taken with the
//! session's own state and no arena, each table counted from the rows the plan counts for it and
//! taking them at its first row, each place the ABI asks for an allocation of its own; then
//! written where the engine keeps it. What the open makes after the lend it takes of the
//! allocator, each part in an allocation of its own.

use super::*;
use crate::engine::state_places::OwnVacant;
use wz_session_core::face_table::MadePlace;

/// The dial role's place of the session's face table, made by the open before anything is written.
type DialPlace<C, L, Abi> = MadePlace<registry::FacePlace<FaceRec<C, L, Abi>>>;

/// Lend `links` the sizes their buffers are made in (`source`): every part of a link is made on
/// the heap as the link opens, the plan having laid out no table, and the links' kind names none.
fn lend_links(links: &mut impl CoopLinks, source: crate::arena::LinkSource) {
    links.lend_buffers(source);
    links.lend_cells(wz_runtime_coop::link_cells::HeapCells);
}

/// The layout of the block an open takes for its session's image, its head alone: the tables
/// take their memory at their first row, so the region's arena (`_reserved`) is no part of it, as
/// [`lend_session`] takes it (`crate::image::take`).
pub(in crate::engine) const fn image_block_layout<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    _reserved: usize,
) -> Option<core::alloc::Layout> {
    Some(core::alloc::Layout::new::<
        crate::image::ImageHead<StateLayout<FaceRec<C, L, Abi>, Abi>, Session<L, C, Abi>>,
    >())
}

/// Count the session opened with `config` from `from` by its plan (`OpenFrom::plan`), then take
/// its image of `memory`: the session's own state, which holds the places of its values and the
/// budget its keys are counted against, and the place of its engine. Each table of the session is
/// counted as the plan counts its rows and takes them at its first row; the ABI's places, the
/// looks' place and the queryables' tables take allocations of their own. Out of line, one body
/// for every source the open is made over. What was made is written where the engine keeps it, at
/// the engine's place in the session's image, field by field from the local each part was made in,
/// and the tables of faces and of the application's half, by their makers there, after the open's
/// last refusal of the lend: a refusal leaves nothing written there. What the engine does not keep
/// as it was made is handed back beside it ([`LentBeside`]), in the hold of the whole
/// ([`OpenHold`]). The session's `links` are told here how their parts are made ([`lend_links`]).
#[inline(never)]
pub(in crate::engine) fn lend_session<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    #[cfg(feature = "udp-listen")] ports_at: &mut core::mem::MaybeUninit<PortsLent>,
    links: &mut L,
    from: &OpenFrom<'_>,
    memory: &'static dyn ArenaMemory,
    config: &CoopConfig<Counted>,
    #[cfg(all(
        not(any(feature = "listen", feature = "group")),
        feature = "reassembly-router"
    ))]
    policy: &SessionPolicy,
) -> Result<OpenHold<L, C, Abi>, ArenaRefused> {
    #[cfg(any(feature = "runtime-plan", test))]
    let mut laid_out = core::mem::MaybeUninit::uninit();
    let plan = from.plan(
        #[cfg(any(feature = "runtime-plan", test))]
        crate::arena::PlanShape::of(config).over::<L>(),
        #[cfg(any(feature = "runtime-plan", test))]
        config,
        #[cfg(any(feature = "runtime-plan", test))]
        &mut laid_out,
    )?;
    // The session's image, the one block the open takes, zeroed: the state of the session's own
    // values and its key budget, and the place its engine is written in. The state's owner and the
    // engine's claim each hold a count of the block, so a refusal below gives it back once its
    // last holder of them lets go, whichever order they go in.
    let Taken {
        state,
        engine: claim,
    } = crate::image::take::<StateLayout<FaceRec<C, L, Abi>, Abi>, Session<L, C, Abi>>(memory)?;
    let transport = plan.transport().counted()?;
    #[cfg(feature = "udp-listen")]
    let ports = plan.transport().ports_sized();
    // The gossip's rows are counted here and take their memory as the open fills them.
    #[cfg(wz_gossip_rows)]
    let gossip = {
        let rows = plan.session().gossip();
        rows.gossips()
            .then(|| gossip::held::GossipRows::counted(rows))
    };
    // SAFETY: the block is a zeroed state (`StateLayout`) this open alone reaches; it neither moves
    // nor goes back before every key of it is let go of, being held after them by what this hands
    // back and then by the session's state.
    let keys = unsafe { StateLayout::place(state.as_ptr(), resolve_limits(config)) };
    // The queryables' plane and the declaration watches lie in the session's own state, each in a
    // field of it no other owner reaches; the plain tables take their rows at their first row.
    // SAFETY: the state was placed above, and nothing reaches its places' fields but this open,
    // which writes each once; the block is held after every owner written in it (`StateHolds`), and
    // neither moves nor goes back before them.
    #[cfg(any(
        feature = "queryable",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    let state_places = unsafe { StateLayout::places_at(state.as_ptr()) };
    // Each plain table is counted as the plan counts its rows and takes them at its first row,
    // none of them in the state.
    #[cfg(feature = "queryable")]
    let tables = PlacedTables::counted(plan.session());
    // A row for each set the plan counts, each face's place made as its first link that names a
    // wait is placed (`LinkRooms::make`).
    let room_places = RoomPlaces::counted(plan.peers().sets())?;
    // The Requests the reader keeps take a place of their own too, held by their store.
    #[cfg(feature = "queryable")]
    let kept = crate::arena::OwnHandle::taken(plan.session().kept_bytes())?;
    // The looks' place is the lookup's own, taken here.
    #[cfg(feature = "lookup-walk")]
    let lookup = look_up(config, crate::arena::OwnHandle::taken(plan.lookup_bytes())?)?;
    #[cfg(all(
        not(any(feature = "listen", feature = "group")),
        feature = "reassembly-router"
    ))]
    let router = chain_router(policy, &transport.reassembly);
    // SAFETY: as above, for the queryables' and the watches' fields.
    let StateParts::<Abi> {
        #[cfg(feature = "queryable")]
        plane,
        delivery,
        decl_watches,
    } = unsafe {
        state_parts(
            #[cfg(any(
                feature = "queryable",
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            config,
            #[cfg(any(
                feature = "queryable",
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            state_places,
            #[cfg(feature = "queryable")]
            tables,
        )
    }?;
    // What makes each face's row: the table of faces is written where the session keeps it below,
    // each of its places an allocation of its own made at its first face, the groups' members'
    // rows taken at the first member.
    let sets = registry::Sets::counted(keys, &plan.peers(), resolve_limits(config));
    let engine_at = claim.value().as_ptr();
    // SAFETY: the claim's place is valid for writes of an engine and aligned for it, so the place
    // of its lock lies inside it and is not null.
    let core = unsafe { Session::state_place(NonNull::new_unchecked(engine_at)) }.as_ptr();
    // The application's tables, counted where the session keeps them, from the rows the plan counts
    // for them, none taking a row before its first, their keys counted against the state's budget;
    // the session's one table set holds its tokens as rows, as above. Refused before anything is
    // written there, and nothing refuses after it.
    // SAFETY: the engine's place lies in the image `image::take` handed zero, this open's alone, so
    // the place of the session's application half inside it is valid for writes of one, aligned
    // for it, of all zero bytes, and reached by nothing else.
    unsafe {
        AppHold::count_at(
            NonNull::new_unchecked(addr_of_mut!((*core).app)),
            keys,
            plan.tables(),
            resolve_limits(config),
        )?;
    }
    let departed = registry::Departed::new();
    // The ABI's tables are counted and take each place of their own as the ABI fills them.
    let abi_places = <Abi::Places as wz_capi_port::AbiPlaces>::counted(&plan.session().kind_rows());
    let TransportTables {
        links: source,
        #[cfg(feature = "group")]
        groups,
        // The faces' rows are lent their Routers, or their links their own buffers, over the
        // session's chain buffers, which the engine keeps apart from its state (`face_chains`).
        reassembly,
        endpoints,
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        handed,
    } = transport;
    // SAFETY: `engine_at` is the engine's place the claim holds, valid for writes of an engine that
    // stays there, and `core` the place of its state beside its lock, inside it: nothing refuses
    // from here, each field below is written once, from the local it was made in or by the parts'
    // maker, and none is read before the open has written the engine whole. The hold handed back
    // lets go of each where it lies on a refusal of the open after this (`OpenHold`).
    unsafe {
        let transport = addr_of_mut!((*core).engine.transport);
        addr_of_mut!((*core).engine.face_chains).write(reassembly);
        addr_of_mut!((*transport).endpoints).write(endpoints);
        // A lock that holds the table, made where it stays; dropped whole, with the table, by a
        // refusal.
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        os::mutex_in(
            NonNull::new_unchecked(addr_of_mut!((*engine_at).handed)),
            |table| table.write(handed),
        );
        addr_of_mut!((*core).keys).write(keys);
        // The table is written where the session keeps it, never in this frame.
        sets.write_face_table(
            NonNull::new_unchecked(addr_of_mut!((*core).faces)),
            plan.peers().sets(),
            #[cfg(feature = "group")]
            plan.face_peer_rows(),
        );
        addr_of_mut!((*core).departed).write(departed);
        addr_of_mut!((*core).decl_watches).write(decl_watches);
        addr_of_mut!((*core).delivery).write(delivery);
        addr_of_mut!((*core).gets).write(GetsStore::default());
        #[cfg(feature = "queryable")]
        addr_of_mut!((*core).plane).write(plane);
        #[cfg(feature = "lookup-walk")]
        addr_of_mut!((*core).engine.lookup).write(lookup);
        #[cfg(feature = "queryable")]
        parked::KeptRequests::init_at(
            NonNull::new_unchecked(addr_of_mut!((*engine_at).requests_kept)),
            kept,
        );
        addr_of_mut!((*core).holds.places).write(abi_places);
        addr_of_mut!((*core).holds._state).write(state);
    }
    // The links are told the rows the session takes before they are lent anything, so the
    // program's transport, the one stack that keeps a table of them, takes its room once.
    #[cfg(feature = "app-transport")]
    links.count_rows(plan.links(), crate::arena::ports_of(config));
    lend_links(links, source);
    #[cfg(feature = "udp-listen")]
    ports_at.write(ports);
    Ok(OpenHold {
        beside: core::mem::ManuallyDrop::new(LentBeside {
            #[cfg(feature = "group")]
            groups,
            #[cfg(all(
                not(any(feature = "listen", feature = "group")),
                feature = "reassembly-router"
            ))]
            router,
            #[cfg(any(feature = "listen", feature = "group"))]
            face_rows: plan.peers().sets(),
            #[cfg(feature = "link-admission")]
            link_rows: plan.links(),
            room_places,
            #[cfg(wz_gossip_rows)]
            gossip,
        }),
        claim,
    })
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    OpenHold<L, C, Abi>
{
    /// The table of chain buffers the faces' Routers stage their chains in.
    #[cfg(any(
        feature = "group",
        all(feature = "listen", feature = "reassembly-router")
    ))]
    fn chains(&self) -> &ChainSource {
        // SAFETY: as `Self::endpoints`.
        unsafe { &(*self.state_at()).engine.face_chains }
    }

    /// A place for one `T` the session keeps for its life, nothing written in it yet: an
    /// allocation of its own, reserved while what the open would write the value from is still
    /// whole and filled once nothing after it refuses; given back unwritten by a refusal before the
    /// fill. Refused, having taken nothing, when the allocator has no room for it.
    pub(in crate::engine) fn vacant<T>(&mut self) -> Result<OwnVacant<T>, ArenaRefused> {
        OwnPlaced::<T>::vacant()
    }

    /// `value`, written in an allocation of its own, owned where the arena's place would be.
    /// Refused when the allocator has no room for it.
    #[cfg(feature = "link-admission")]
    pub(in crate::engine) fn place<T>(&mut self, value: T) -> Result<OwnPlaced<T>, ArenaRefused> {
        let vacant = self.vacant::<T>()?;
        // SAFETY: the write leaves the whole value in the allocation reserved for it.
        Ok(unsafe { vacant.fill(|at| at.write(value)) })
    }

    /// The dial role's place of the session's face table, made now: the table makes each place at
    /// its first face, and the open writes the dial role's there once nothing after it may refuse
    /// (`Session::assemble`). Refused when the allocator has no room for it; what it made is the
    /// table's, given back with it.
    pub(in crate::engine) fn dial_place(&mut self) -> Result<DialPlace<C, L, Abi>, ArenaRefused> {
        // SAFETY: as `Self::endpoints`.
        let faces = unsafe { &mut (*self.state_at()).faces };
        faces.make_place(0).ok_or_else(|| {
            heap_refused(core::mem::size_of::<registry::FacePlace<FaceRec<C, L, Abi>>>())
        })
    }

    /// A row for each of the faces and the dial role's alone made, with a Router of its own under
    /// `policy` where faces hold one: each other face is made at its place's first face or its
    /// group's join, its Router over the same chain buffers (`direct::count_face_rows`).
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(in crate::engine) fn face_slots(
        &mut self,
        #[cfg(feature = "reassembly-router")] policy: &SessionPolicy,
    ) -> Result<direct::FaceSlots<L, C, Abi>, ArenaRefused> {
        direct::count_face_rows::<L, C, Abi>(
            self.beside.face_rows,
            #[cfg(feature = "reassembly-router")]
            policy,
            #[cfg(feature = "reassembly-router")]
            self.chains(),
        )
    }

    /// The table of `rows` groups' rows, taken of the allocator now, each made where it lies and
    /// kept there for the session's life, their member tables hashing under `member_keys`.
    #[cfg(feature = "group")]
    pub(in crate::engine) fn group_table(
        &mut self,
        rows: usize,
        member_keys: group::MemberKeys,
    ) -> Result<group::GroupTable<SinkOf<L>, C, GroupOf<L>, Abi>, ArenaRefused> {
        group::GroupTable::<SinkOf<L>, C, GroupOf<L>, Abi>::counted(
            rows,
            self.chains(),
            member_keys,
        )
    }

    /// The rows of the ports the config lists, one for each port, taken of the allocator at the
    /// first port kept.
    #[cfg(feature = "listen")]
    pub(in crate::engine) fn listen_rows(
        &mut self,
    ) -> Result<ListenRows<ListenerOf<L>, crate::StatePolicy>, ArenaRefused> {
        Ok(ListenRows::counted(self.endpoints().listens()))
    }

    /// The session's runtime and its local set, made with `tables` over `clock` of the
    /// allocator. Refused when the allocator has no room for them.
    pub(in crate::engine) fn runtime(
        &mut self,
        tables: RuntimeTables,
        clock: C,
    ) -> Result<(CoopRuntime<C>, CoopLocalSet<C>), ArenaRefused> {
        tables
            .made(clock)
            .ok_or_else(|| heap_refused(RuntimeTables::ROWS.reserved_bytes()))
    }
}
