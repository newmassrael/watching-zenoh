// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open's lend where the build lays the session's block out (a region): the image taken with
//! the block's arena after it, and every table lent from that arena in the order the plan laid it
//! out, then written where the engine keeps it; what the open makes after the lend of the memory
//! the region holds, it takes of the same arena.

use super::*;

/// Lend `links` the records their parts are made of: every part of a link is made of a table the
/// plan laid out and of nothing else, so a part of a kind the plan laid out no table for is
/// refused, never made on the heap (`OnLent`'s cells).
fn lend_links(links: &mut impl CoopLinks, records: crate::arena::LinkSource) {
    #[cfg(wz_links_lent)]
    let buffers = wz_runtime_coop::link_storage::LentBuffers::lent(records.tables);
    #[cfg(wz_link_pipeline)]
    let buffers = records.buffers;
    links.lend_buffers(buffers);
    #[cfg(wz_links_lent)]
    let cells = records.cells.into();
    #[cfg(wz_link_pipeline)]
    let cells = records.cells;
    links.lend_cells(cells);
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
/// session's image, and place in it every table of the session. One placer places each layer's
/// plain tables from the rows the plan counts for it: the transport's links, cells, reassembly and
/// endpoints, the state's gossip, and the ABI's places. The plan asked every limit and sized the
/// arena to the tables before it was taken, so the placer tests each span against what is left
/// alone; it gives the tables after one short of it no rows and is asked once, after them all, a
/// plan that counted less than its tables take refusing the open rather than writing past the
/// arena. The region holds the state's own tables in
/// fields of it (`StatePlaces`), and the application's tables, which their maker binds. What was
/// lent before a refusal goes back with the arena. Out of line, one body for every source the open
/// is made over. The plan is read where it lies, so the open's frame never holds or moves it. What
/// was lent is written where the engine keeps it, at the engine's place in the session's image,
/// field by field from the local each part was made in, and the table of faces, where it is not
/// made in this frame, by its maker there (`write_face_table`), after the lend's last refusal: a
/// refusal leaves nothing written there. What the engine does not keep as it was lent is handed
/// back beside it ([`LentBeside`]), in the hold of the whole ([`OpenHold`]). The session's `links`
/// are lent their records here too, as the arena lends them: they hold nothing of one before a link
/// opens, so a refusal of the open after this has nothing of theirs to take back. The rows of a
/// program's transport are in its table from here, so they are lent with a count of the block,
/// which the links keep until the rows are withdrawn (`SessionArena::keeps_rows`).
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
        config,
        #[cfg(any(feature = "runtime-plan", test))]
        &mut laid_out,
    )?;
    // Where the memory gives each link over a program's transport its queues as the link takes its
    // row, the arena holds the rows of their table and no queue; asked once, so the arena and its
    // lend agree.
    #[cfg(feature = "app-transport")]
    let per_link = memory.link_queues();
    #[cfg(feature = "app-transport")]
    let reserved = plan.reserved_over(per_link.is_some());
    #[cfg(not(feature = "app-transport"))]
    let reserved = plan.reserved_bytes();
    // The rows of each of the application's tables the open commits, and whether that leaves any of
    // them to commit later: a guarantee of every row is a block taken whole, as without it.
    #[cfg(wz_rows_late)]
    let rows_kept = resolve_limits(config)
        .open_committed_rows()
        .most()
        .unwrap_or(usize::MAX);
    #[cfg(wz_rows_late)]
    let late = rows_kept < RegistryRegion::<FaceRec<C, L, Abi>, Abi>::LATE_ROOM;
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
        reserved.ok_or(ArenaRefused::TooLarge)?,
        #[cfg(wz_rows_late)]
        late,
        memory,
    )?;
    let mut arena = SessionArena::over(tail);
    let mut lend = arena.placer();
    // Held whole to the end, as the value handed back holds it.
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
    // The place of the Requests the reader keeps, none for a session of datagram links alone.
    #[cfg(feature = "queryable")]
    let kept = crate::arena::HandlePlace::lent_from(&mut lend, plan.session().kept_bytes());
    // The rows of the session's gossip, none for a session that does not gossip.
    #[cfg(wz_gossip_rows)]
    let gossip = plan
        .session()
        .gossip()
        .gossips()
        .then(|| gossip::held::GossipRows::lent(&mut lend, plan.session().gossip()));
    let abi_places =
        <Abi::Places as wz_capi_port::AbiPlaces>::lent_from(&mut lend, &plan.session().kind_rows());
    #[cfg(feature = "lookup-walk")]
    let lookup = plan.places().lookup_from(&mut lend);
    // Where the plan laid out no table of its own for the looks, each takes a transmit slot.
    #[cfg(all(feature = "lookup-walk", wz_links_lent))]
    let lookup = lookup.or(Some(transport.links.tables.tx()));
    // The rows of the faces and of the groups, the plan's count of each, none made: the open makes
    // each where it lies once the keys and the Routers it is made with are drawn (`LentRows`).
    #[cfg(any(feature = "listen", feature = "group"))]
    let rows = LentRows {
        // The first row is the dial role's, which every table holds (`PumpRows::dial`).
        faces: direct::FaceSlots::<L, C, Abi>::placed(&mut lend, plan.peers().sets().max(1)),
        #[cfg(feature = "group")]
        groups: group::GroupTable::<SinkOf<L>, C, GroupOf<L>, Abi>::lent_rows(
            &mut lend,
            plan.transport().group_rows(),
        ),
    };
    // The span of the session's runtime, the last of the arena's tables: none once a table was
    // short, which the placer answers below.
    let runtime = lend.span(from.runtime_bytes());
    lend.whole().map_err(ArenaRefused::Lend)?;
    // SAFETY: the span is the one lent above, to the runtime alone.
    let runtime = runtime.map(|at| unsafe { arena.runtime_place(at, from.runtime_bytes()) });
    // SAFETY: the block is a zeroed state (`StateLayout`) this open alone reaches; it neither moves
    // nor goes back before the registry and every key of it are let go of, being held after them
    // by what this hands back and then by the session's state; the application's half's rows are
    // the image's, after its head, of the bytes its description lays out, which stand as long.
    let keys = unsafe { StateLayout::place(state.as_ptr(), resolve_limits(config), app_rows) };
    // Where the memory commits its pages in parts, the rows are committed here, before any table
    // adds one: every page before and after them was as the block was taken.
    #[cfg(wz_rows_late)]
    if let Some((block, account)) = state.late() {
        let rows_at = (app_rows.as_ptr() as usize).wrapping_sub(block.as_ptr() as usize);
        // SAFETY: the rows were lent above, in the block `account` is of, which the state's hold
        // and then the session's keep as long as the tables.
        let whole = unsafe {
            RegistryRegion::commit_rows(
                StateRegion::registry_at(state.as_ptr()),
                (block, account),
                rows_at,
                rows_kept,
            )
        };
        if !whole {
            return Err(ArenaRefused::NoMemory {
                bytes: state.block_bytes(),
            });
        }
    }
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
    // Each look takes a cell of the table the plan has room for it in.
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
        let mut lend = wz_session_core::bounded::TableLender::new(arena.arena_mut());
        let members = FacePeerRows::lent(&mut lend, plan.face_peer_rows());
        lend.finish().map_err(ArenaRefused::Lend)?;
        members
    };
    // The rows of the queues of the links over a program's transport, where the plan laid them
    // out: written by nothing until a link takes a row.
    #[cfg(feature = "app-transport")]
    let program_queues = plan
        .transport()
        .program_queues_from(arena.arena_mut(), per_link)
        .map_err(ArenaRefused::Lend)?
        // SAFETY: the arena lent the rows' span just now.
        .map(|queues| unsafe { arena.keeps_rows(queues) });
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
        links: records,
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
        #[cfg(wz_links_lent)]
        addr_of_mut!((*core).engine.rx_shares).write(records.tables.rx());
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
        #[cfg(feature = "memory-rows")]
        crate::held_memory::HeldMemory::write_at(
            addr_of_mut!((*engine_at).memory),
            state.block_bytes(),
            plan,
            #[cfg(feature = "app-transport")]
            per_link.is_some(),
            #[cfg(wz_rows_late)]
            state.late().map(|(_, account)| account),
        );
        addr_of_mut!((*core).holds.places).write(abi_places);
        addr_of_mut!((*core).holds._state).write(state);
        addr_of_mut!((*core).holds.arena).write(arena);
    }
    // The program's transport, the one stack that keeps a table of rows, is lent them first,
    // and then told the rows the session takes before its links are lent anything, so it takes
    // its room of the heap once, and none where its rows were lent.
    #[cfg(feature = "app-transport")]
    if let Some(queues) = program_queues {
        links.lend_program_queues(queues);
    }
    #[cfg(feature = "app-transport")]
    links.count_rows(plan.links(), crate::arena::ports_of(config));
    lend_links(links, records);
    #[cfg(feature = "udp-listen")]
    ports_at.write(ports);
    Ok(OpenHold {
        beside: core::mem::ManuallyDrop::new(LentBeside {
            #[cfg(feature = "group")]
            groups,
            runtime,
            #[cfg(all(
                not(any(feature = "listen", feature = "group")),
                feature = "reassembly-router"
            ))]
            router,
            #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
            face_rows: plan.peers().sets(),
            #[cfg(feature = "link-admission")]
            link_rows: plan.links(),
            room_places,
            #[cfg(wz_gossip_rows)]
            gossip,
        }),
        #[cfg(any(feature = "listen", feature = "group"))]
        rows,
        claim,
    })
}

/// The rows of the session's faces and groups the lend lent in its one pass, no table made over
/// them, held by the open until it makes the tables where they lie (`OpenHold::face_slots`,
/// `OpenHold::group_table`). They hold no value and drop none, so a refusal of the open before
/// then owes nothing for them: the arena they lie in goes back whole.
#[cfg(any(feature = "listen", feature = "group"))]
pub(in crate::engine) struct LentRows<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    /// The read slots and send places of the faces, the dial role's first.
    faces: direct::UnmadeFaceSlots<L, C, Abi>,
    /// The rows of the groups the plan counts.
    #[cfg(feature = "group")]
    groups: group::LentGroupRows<SinkOf<L>, C, GroupOf<L>, Abi>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    OpenHold<L, C, Abi>
{
    /// The session's arena, written where the state keeps it, to lend from.
    fn arena(&mut self) -> &mut SessionArena {
        // SAFETY: as `Self::endpoints`.
        unsafe { &mut (*self.state_at()).holds.arena }
    }

    /// A place for one `T` the session keeps for its life, nothing written in it yet: placed in
    /// the session's arena, as the plan laid it out. Refused past what the arena has left, a plan
    /// that counted less than the session takes.
    pub(in crate::engine) fn vacant<T>(
        &mut self,
    ) -> Result<wz_session_core::placed::Vacant<T>, ArenaRefused> {
        self.arena()
            .placer()
            .vacant::<T>()
            .map_err(ArenaRefused::Lend)
    }

    /// `value`, written in a place of the session's arena it keeps for the session's life.
    /// Refused past what the arena has left.
    #[cfg(feature = "link-admission")]
    pub(in crate::engine) fn place<T>(&mut self, value: T) -> Result<Placed<T>, ArenaRefused> {
        let vacant = self.vacant::<T>()?;
        // SAFETY: the closure writes a whole `T` where the place lies.
        Ok(unsafe { vacant.fill(|at: *mut T| at.write(value)) })
    }

    /// The read slots and send places of the faces, the rows the lend lent, the dial role's first,
    /// made there with a Router of its own under `policy` where faces hold one, over the session's
    /// chain buffers (`direct::with_dial_row`). Never refused: the lend answered for the rows.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(in crate::engine) fn face_slots(
        &mut self,
        #[cfg(feature = "reassembly-router")] policy: &SessionPolicy,
    ) -> direct::FaceSlots<L, C, Abi> {
        let rows = core::mem::take(&mut self.rows.faces);
        direct::with_dial_row::<L, C, Abi>(
            rows,
            #[cfg(feature = "reassembly-router")]
            policy,
            #[cfg(feature = "reassembly-router")]
            self.chains(),
        )
    }

    /// The table of the config's `rows` groups over the rows the lend lent, each made where it
    /// lies and kept there for the session's life, their member tables hashing under
    /// `member_keys`. Never refused: the lend answered for the rows.
    #[cfg(feature = "group")]
    pub(in crate::engine) fn group_table(
        &mut self,
        rows: usize,
        member_keys: group::MemberKeys,
    ) -> group::GroupTable<SinkOf<L>, C, GroupOf<L>, Abi> {
        let lent = core::mem::take(&mut self.rows.groups);
        group::GroupTable::<SinkOf<L>, C, GroupOf<L>, Abi>::over(
            lent,
            rows,
            self.chains(),
            member_keys,
        )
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
