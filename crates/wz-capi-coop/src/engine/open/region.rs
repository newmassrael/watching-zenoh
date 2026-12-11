// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open's lend where the build lays the session's block out (a region): the image taken with
//! the block's arena after it, and every table lent from that arena in the order the plan laid it
//! out, then written where the engine keeps it; what the open makes after the lend of the memory
//! the region holds, it takes of the same arena.

use super::*;

/// The place the lookup's sockets lie in: one the plan laid out in the region's arena.
#[cfg(feature = "lookup-walk")]
pub(super) type LookupPlace = Option<crate::arena::HandlePlace>;

/// What a region's lend hands back beside the engine that no other form lends: the cells of the
/// links' drivers and the span the session's runtime is placed in, each as the plan laid it out.
pub(in crate::engine) struct FormBeside {
    /// The cells of the links' drivers.
    cells: Option<wz_session_core::byte_cells::LentByteCells<crate::arena::LinkCellFlag>>,
    /// The span the session's runtime is placed in, and the count of the arena it is kept by;
    /// taken once, by the runtime made there (`OpenHold::runtime`).
    runtime: Option<RuntimePlace>,
}

impl FormBeside {
    /// The cells the links' parts are made in: every part of a link is made of a table the plan
    /// laid out and of nothing else, so a part of a kind the plan laid out no table for is refused,
    /// never made on the heap (`OnLent`'s cells).
    pub(in crate::engine) fn cells(
        self,
    ) -> <crate::LinkCount as wz_runtime_coop::link_cells::CountKind>::Cells {
        self.cells.into()
    }
}

/// The plain tables of a session's state, lent by an open's one lender
/// (`SessionRows::lent_from`): the Requests the reader keeps and the ring of the advanced
/// publishers' caches; the region holds the rest (`StatePlaces::tables`).
struct StateTables {
    /// The place of the Requests the reader keeps, none for a session of datagram links alone.
    #[cfg(feature = "queryable")]
    kept: Option<LentByteCells>,
    #[cfg(feature = "advanced-cache")]
    cache: Option<LentByteCells>,
    /// The rows of the session's gossip, none for a session that does not gossip.
    #[cfg(wz_gossip_rows)]
    gossip: Option<gossip::held::GossipRows>,
}

impl SessionRows {
    /// The session's plain tables, lent by `lend` in the order the plan laid them out, each key
    /// at most `longest` bytes. A count past the address space is a table the lender refuses.
    fn lent_from(&self, lend: &mut TableLender<'_>) -> StateTables {
        // A build that answers no query, caches no sample and holds no gossip in rows lends the
        // state no plain table: its lender is asked nothing.
        #[cfg(not(any(feature = "queryable", feature = "advanced-cache", wz_gossip_rows)))]
        let _ = lend;
        StateTables {
            #[cfg(feature = "queryable")]
            kept: (self.kept_bytes() != 0).then(|| lend.byte_cells(self.kept_bytes(), 1)),
            #[cfg(feature = "advanced-cache")]
            cache: (self.cache_bytes() != 0).then(|| lend.byte_cells(self.cache_bytes(), 1)),
            // After the ring, as the plan lays them out.
            #[cfg(wz_gossip_rows)]
            gossip: self
                .gossip()
                .gossips()
                .then(|| gossip::held::GossipRows::lent(lend, self.gossip())),
        }
    }
}

/// The layout of the block an open takes for its session's image with an arena of `reserved` bytes
/// after its rows, as [`lend_session`] takes it (`crate::image::take_with_arena`): one function of
/// the engine's types and the region's bytes, so a build that lays its images out when it is
/// compiled sizes each block by the very layout the open asks for.
pub(in crate::engine) const fn image_block_layout<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    reserved: usize,
) -> Option<core::alloc::Layout> {
    crate::image::block_layout::<StateLayout<FaceRec<C, L, Abi>, Abi>, Session<L, C, Abi>>(
        app_row_bytes::<Abi>(),
        reserved,
    )
}

/// Lay out the plan of the session opened with `config` from `from` (`OpenFrom::plan`), then
/// reserve its arena in `memory`, after the session's state and the place of its engine in the
/// session's image, and lend from it every table of the session. One lender lends each layer its
/// plain tables from the rows the plan counts for it: the transport's links, cells, reassembly and
/// endpoints, the state's ring and gossip, and the ABI's places; it gives the tables after a
/// refusal no rows and is asked once, after them all. The region holds the state's own tables in
/// fields of it (`StatePlaces`), and the application's tables, which their maker binds. What was
/// lent before a refusal goes back with the arena. Out of line, one body for every source the open
/// is made over. The plan is read where it lies, so the open's frame never holds or moves it. What
/// was lent is written where the engine keeps it, at the engine's place in the session's image,
/// field by field from the local each part was made in, and the table of faces, where it is not
/// made in this frame, by its maker there (`write_face_table`), after the lend's last refusal: a
/// refusal leaves nothing written there. What the engine does not keep as it was lent is handed
/// back beside it ([`LentBeside`]), in the hold of the whole ([`OpenHold`]).
#[inline(never)]
pub(in crate::engine) fn lend_session<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    #[cfg(feature = "udp-listen")] ports_at: &mut core::mem::MaybeUninit<PortsLent>,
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
    // The session's image, the one block the open takes, zeroed: its state (the region the build
    // lays out, which holds the registry and the key arena), the place its engine is written in,
    // the rows its application's half's description sizes after it and the arena of what the open
    // sizes at run time after them. The state's owner, the engine's claim and the arena each hold a
    // count of the block, so a refusal below gives it back once its last holder of them lets go,
    // whichever order they go in.
    let (
        Taken {
            state,
            engine: claim,
        },
        app_rows,
        tail,
    ) = crate::image::take_with_arena::<StateLayout<FaceRec<C, L, Abi>, Abi>, Session<L, C, Abi>>(
        app_row_bytes::<Abi>(),
        plan.reserved_bytes().ok_or(ArenaRefused::TooLarge)?,
        memory,
    )?;
    let mut arena = SessionArena::over(tail);
    let mut lend = arena.lender();
    // Held whole to the end, as the value handed back holds it; the state's tables, which the
    // open moves into what it makes one by one, are taken apart at once instead: a table held as
    // a field of a set partly moved out would need its own drop on each refusal below.
    #[cfg(not(feature = "grow-with-peers"))]
    let transport = plan.transport().lent_from(&mut lend);
    #[cfg(feature = "grow-with-peers")]
    let transport = plan
        .transport()
        .lent_from(&mut lend, plan.transport().growing_chains()?);
    // The ports' rows and slots, lent apart from the transport's tables: handed back beside the
    // lend (`PortsLent`).
    #[cfg(feature = "udp-listen")]
    let ports = plan.transport().ports_from(&mut lend);
    let StateTables {
        #[cfg(feature = "queryable")]
        kept,
        #[cfg(feature = "advanced-cache")]
        cache,
        #[cfg(wz_gossip_rows)]
        gossip,
    } = plan.session().lent_from(&mut lend);
    let abi_places = <Abi::Places as wz_capi_port::AbiPlaces>::lent_from(
        &mut lend,
        &plan.entities().kind_rows(),
    );
    #[cfg(feature = "lookup-walk")]
    let lookup = plan.places().lookup_from(&mut lend);
    lend.finish().map_err(ArenaRefused::Lend)?;
    // SAFETY: the block is a zeroed state (`StateLayout`) this open alone reaches; it neither moves
    // nor goes back before the registry and every key of it are let go of, being held after them
    // by what this hands back and then by the session's state; the application's half's rows are
    // the image's, after its head, of the bytes its description lays out, which stand as long.
    let keys = unsafe { StateLayout::place(state.as_ptr(), resolve_limits(config), app_rows) };
    // The faces' plane, the queryables' plane, the declaration watches and the plain tables' rows
    // lie in the region, each in a field of it no other owner reaches.
    // SAFETY: the state was placed above, and nothing reaches its places' fields but this open,
    // which writes each once; the block is held after every owner written in it (`StateHolds`), and
    // neither moves nor goes back before them.
    let region_places = unsafe { StateLayout::places_at(state.as_ptr()) };
    // SAFETY: as above, for the plain tables' fields: each table is held by the plane or the
    // state it is moved into, both dropped before the block.
    #[cfg(feature = "queryable")]
    let tables = unsafe { StatePlaces::tables(region_places, plan.session()) };
    // SAFETY: as above, for the rooms' places: the table is held by the rooms, which the session's
    // state drops before the block.
    let room_places = unsafe { StatePlaces::rooms(region_places, plan.peers().sets()) };
    #[cfg(feature = "lookup-walk")]
    let lookup = plan.claim_lookup(lookup)?;
    #[cfg(feature = "queryable")]
    let kept = crate::arena::claimed_place(kept, plan.session().kept_bytes())?;
    #[cfg(feature = "advanced-cache")]
    let cache = SessionCacheTable::claimed(
        cache
            .map(|cells| CacheChunkSpan::claimed(cells, plan.session().cache_bytes()))
            .transpose()?,
    );
    // The lookup's sockets lie in the place the plan laid out for them.
    #[cfg(feature = "lookup-walk")]
    let lookup = look_up(config, lookup)?;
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
            region_places,
            #[cfg(feature = "queryable")]
            tables,
        )
    }?;
    // The runtime's place, lent before the state's parts: from it on nothing of the lend refuses,
    // so the parts are written once, where the engine keeps them, and let go of there by the
    // open's hold alone (`OpenHold`). Every span an arena lends starts on one alignment, so the
    // order they are lent in moves none of the bytes the plan counts.
    let runtime = arena
        .runtime_place(from.runtime_bytes())
        .map_err(ArenaRefused::Lend)?;
    // A region whose faces come and go lends, after its head, the pools of what the peers write,
    // which each face's tables find through the key arena's directory, and a block for each place
    // of the face table, the place then the span its set is lent its rows from, so a face's bytes
    // lie in one run; written by nothing until a face first takes the place.
    #[cfg(wz_face_spans)]
    let sets = {
        wz_session_core::peer_tables::lend_peer_pools(arena.arena_mut(), keys, plan.peers().pools)
            .map_err(ArenaRefused::Lend)?;
        registry::Sets::reserved(
            arena.arena_mut(),
            keys,
            &plan.peers(),
            *resolve_limits(config),
            core::mem::size_of::<registry::FacePlace<FaceRec<C, L, Abi>>>(),
        )
        .map_err(ArenaRefused::Lend)?
    };
    // The rows of the groups' members, a span apart from the table of faces, which holds them by
    // its handle to it: written by nothing until a member takes a row.
    #[cfg(all(wz_face_spans, feature = "group"))]
    let members = {
        let mut lend = TableLender::new(arena.arena_mut());
        let members = FacePeerRows::lent(&mut lend, plan.face_peer_rows());
        lend.finish().map_err(ArenaRefused::Lend)?;
        members
    };
    // A region of the dial role's face alone builds its one set in the place the region keeps.
    #[cfg(not(wz_face_spans))]
    let sets = registry::Sets::region(keys, *resolve_limits(config));
    // SAFETY: the region was written and placed by `StateRegion::place` above, its places are
    // reached by the table alone, and the block is held after the table (`StateHolds`).
    #[cfg(not(wz_face_spans))]
    let faces = unsafe { RegistryRegion::faces(StateRegion::registry_at(state.as_ptr()), sets) };
    // The application's tables are the region's, placed above (`RegistryRegion`).
    // SAFETY: the region was written and placed by `StateRegion::place` above and nothing reaches
    // its application's half yet; the block is held after the handle (`StateHolds`).
    let app = unsafe {
        RegistryRegion::bind(
            StateRegion::registry_at(state.as_ptr()),
            resolve_limits(config),
            &plan.tables(),
        )
    };
    let engine_at = claim.value().as_ptr();
    // SAFETY: the claim's place is valid for writes of an engine and aligned for it, so the place
    // of its lock lies inside it and is not null.
    let core = unsafe { Session::state_place(NonNull::new_unchecked(engine_at)) }.as_ptr();
    let departed = registry::Departed::new();
    let TransportTables {
        links,
        #[cfg(feature = "group")]
        groups,
        cells,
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
        #[cfg(not(wz_face_spans))]
        addr_of_mut!((*core).faces).write(faces);
        // Where faces come and go, the table is written where the session keeps it, never in this
        // frame.
        #[cfg(wz_face_spans)]
        sets.write_face_table(
            NonNull::new_unchecked(addr_of_mut!((*core).faces)),
            #[cfg(feature = "group")]
            members,
        );
        addr_of_mut!((*core).app).write(app);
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
        // As the handed table's: a lock made where it stays around the ring.
        #[cfg(feature = "advanced-cache")]
        os::mutex_in(
            NonNull::new_unchecked(addr_of_mut!((*engine_at).cache)),
            |held| held.write(cache),
        );
        addr_of_mut!((*core).holds.places).write(abi_places);
        addr_of_mut!((*core).holds._state).write(state);
        addr_of_mut!((*core).holds.arena).write(arena);
    }
    #[cfg(feature = "udp-listen")]
    ports_at.write(ports);
    Ok(OpenHold {
        beside: core::mem::ManuallyDrop::new(LentBeside {
            links,
            #[cfg(feature = "group")]
            groups,
            form: FormBeside {
                cells,
                runtime: Some(runtime),
            },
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
    /// The session's arena, written where the state keeps it, to lend from.
    fn arena(&mut self) -> &mut SessionArena {
        // SAFETY: as `Self::endpoints`.
        unsafe { &mut (*self.state_at()).holds.arena }
    }

    /// The arena and the table of chain buffers the faces' Routers stage their chains in, to lend
    /// the faces' rows from and over.
    #[cfg(any(
        feature = "group",
        all(feature = "listen", feature = "reassembly-router")
    ))]
    fn arena_and_chains(&mut self) -> (&mut SessionArena, &ChainSource) {
        let core = self.state_at();
        // SAFETY: as `Self::endpoints`, for two fields apart.
        unsafe { (&mut (*core).holds.arena, &(*core).engine.face_chains) }
    }

    /// A place for one `T` the session keeps for its life, nothing written in it yet: lent by the
    /// session's arena, as the plan laid it out. Refused past what the arena has left.
    pub(in crate::engine) fn vacant<T>(
        &mut self,
    ) -> Result<wz_session_core::placed::Vacant<T>, ArenaRefused> {
        self.arena()
            .arena_mut()
            .vacant::<T>()
            .map_err(ArenaRefused::Lend)
    }

    /// `value`, written in a place of the session's arena it keeps for the session's life.
    /// Refused past what the arena has left.
    #[cfg(feature = "link-admission")]
    pub(in crate::engine) fn place<T>(&mut self, value: T) -> Result<Placed<T>, ArenaRefused> {
        self.arena()
            .arena_mut()
            .place(value)
            .map_err(ArenaRefused::Lend)
    }

    /// The read slots and send places of the faces, lent by the arena, the dial role's first,
    /// each with a Router of its own under `policy` where faces hold one, over the session's chain
    /// buffers (`direct::lend_face_rows`).
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(in crate::engine) fn face_slots(
        &mut self,
        #[cfg(feature = "reassembly-router")] policy: &SessionPolicy,
    ) -> Result<direct::FaceSlots<L, C, Abi>, ArenaRefused> {
        let face_rows = self.beside.face_rows;
        #[cfg(feature = "reassembly-router")]
        let (arena, chains) = self.arena_and_chains();
        #[cfg(not(feature = "reassembly-router"))]
        let arena = self.arena();
        direct::lend_face_rows::<L, C, Abi>(
            arena.arena_mut(),
            face_rows,
            #[cfg(feature = "reassembly-router")]
            policy,
            #[cfg(feature = "reassembly-router")]
            chains,
        )
        .map_err(ArenaRefused::Lend)
    }

    /// The table of `rows` groups' rows, lent by the arena, each made where it lies and kept there
    /// for the session's life.
    #[cfg(feature = "group")]
    pub(in crate::engine) fn group_table(
        &mut self,
        rows: usize,
    ) -> Result<group::GroupTable<SinkOf<L>, C, GroupOf<L>, Abi>, ArenaRefused> {
        let (arena, chains) = self.arena_and_chains();
        group::GroupTable::<SinkOf<L>, C, GroupOf<L>, Abi>::lent_in(arena.arena_mut(), rows, chains)
            .map_err(ArenaRefused::Lend)
    }

    /// The rows of the ports the config lists, one for each port, lent by the arena as the plan
    /// laid them out (`crate::arena::ArenaPlan::lay_port_rows`).
    #[cfg(feature = "listen")]
    pub(in crate::engine) fn listen_rows(
        &mut self,
    ) -> Result<ListenRows<ListenerOf<L>, crate::StatePolicy>, ArenaRefused> {
        let rows = self.endpoints().listens();
        ListenRows::lent(self.arena().arena_mut(), rows).map_err(ArenaRefused::Lend)
    }

    /// The session's runtime and its local set, made with `tables` over `clock` in the span the
    /// lend lent the runtime: nothing of them is of the heap. The span is taken by the first ask;
    /// a span short of the runtime, or one taken already, is what the arena had left.
    pub(in crate::engine) fn runtime(
        &mut self,
        tables: RuntimeTables,
        clock: C,
    ) -> Result<(CoopRuntime<C>, CoopLocalSet<C>), ArenaRefused> {
        self.beside
            .form
            .runtime
            .take()
            .and_then(|place| tables.runtime(clock, place))
            .ok_or_else(|| {
                tables
                    .placed_bytes::<C>()
                    .map_or(ArenaRefused::TooLarge, lend_exhausted)
            })
    }
}
