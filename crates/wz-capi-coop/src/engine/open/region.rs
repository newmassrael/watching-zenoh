// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open's lend where the build lays the session's block out (a region): the image taken with
//! the block's arena after it, and every table made in that arena at the offset the plan laid it
//! out at, then written where the engine keeps it once nothing of the open refuses.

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

/// The layout of the block an open under `limits` takes for its session's image whose plan sums to
/// `reserved` bytes, as [`lend_session`] takes it (`crate::image::take_with_arena`): one function
/// of the engine's types, the region's bytes and the keys' ([`past_arena`]), so a build that lays
/// its images out when it is compiled sizes each block by the very layout the open asks for.
pub(in crate::engine) const fn image_block_layout<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    reserved: usize,
    limits: &SessionLimits,
) -> Option<core::alloc::Layout> {
    let Some(past) = past_arena::<Abi>(limits) else {
        return None;
    };
    crate::image::block_layout::<StateLayout<FaceRec<C, L, Abi>, Abi>, Session<L, C, Abi>>(
        past, reserved,
    )
}

/// The bytes an open under `limits` takes past its arena: the application's rows and right past them
/// the blocks of the session's keys, which no plan counts. `None` past the address space.
pub(super) const fn past_arena<Abi: EngineCallbacks>(limits: &SessionLimits) -> Option<usize> {
    match wz_session_core::bounded::Arena::span(limits.key_arena_bytes()) {
        Some(keys) => AfterArena::<Abi>::BYTES.checked_add(keys),
        None => None,
    }
}

/// Whether an open under `limits` leaves rows of a table or far blocks of its keys to commit later:
/// one that leaves none takes its block whole.
#[cfg(wz_rows_late)]
pub(super) const fn rows_wait<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    limits: &SessionLimits,
) -> bool {
    let keys = limits.key_arena_bytes();
    RegistryRegion::<FaceRec<C, L, Abi>, Abi>::app_rows_wait(limits)
        || KeySpace::near_bytes(keys) < keys
}

/// Judge, before the open takes anything, that the span its plan laid out for the faces' table
/// holds a place of `place` bytes, this engine's, for each set the plan counts: a region laid out
/// for places of fewer bytes is refused as the arena that has not the run, as its lend refused it,
/// with nothing to give back. What lets the lend make the table over the span with no refusal
/// (`registry::Sets::laid`).
#[cfg(wz_face_spans)]
fn admit_face_rows(plan: &OpenRows, place: usize) -> Result<(), ArenaRefused> {
    let left = plan.session().face_rows_at().1;
    match wz_session_core::bounded::Arena::span(place)
        .and_then(|stride| stride.checked_mul(plan.face_sets()))
    {
        Some(asked) if asked <= left => Ok(()),
        asked => Err(ArenaRefused::Lend(
            wz_session_core::bounded::LendRefused::Exhausted { asked, left },
        )),
    }
}

/// What an open has taken for its session once nothing of it refuses any more
/// ([`reserve_session`]): the image and the counts of it, and what the session holds of the heap and
/// of the system beside it. Let go of in this order where the open goes no further: what the links
/// lent before the links, and the image after everything that lies in it.
pub(in crate::engine) struct OpenReserved<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    /// The session's wake as its ports hold it (`EngineHalf::port_wake`), let go of before the wake.
    #[cfg(all(
        feature = "threads",
        any(feature = "quic", all(feature = "listen", feature = "serial-host"))
    ))]
    port_wake: Option<PortWakeOwner>,
    /// The session's one wake (`EngineHalf::wake`), at its place in the engine's half, made of the waits
    /// its rooms hold.
    #[cfg(any(feature = "time-base", feature = "threads"))]
    wake: PartMade<Option<<L::Waits as LinkWaits>::Wake>>,
    /// The faces' rooms, written in their place with the session's waits ([`session_rooms`]).
    rooms: PlacedOf<LinkRooms<L::Waits>>,
    /// The chain buffers that grow, with the count the allocator gave them.
    #[cfg(feature = "grow-with-peers")]
    growing: super::super::ChainSource,
    /// The links, at their place in the engine's transport.
    links: PartMade<L>,
    /// The session's keys, over the blocks past the application's rows.
    keys: KeySpace,
    /// The ABI's places of the session's own.
    own: OwnPlaces<Abi>,
    arena: SessionArena,
    claim: SharedClaim<Session<L, C, Abi>>,
    state: StateHold<FaceRec<C, L, Abi>, Abi>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    OpenReserved<L, C, Abi>
{
    /// The place of the engine's state beside its lock, in the engine's place.
    #[inline(always)]
    fn core(claim: &SharedClaim<Session<L, C, Abi>>) -> *mut EngineState<L, C, Abi> {
        // SAFETY: the claim's place is valid for writes of an engine and aligned for it, so the
        // place of its lock lies inside it.
        unsafe { Session::state_place(claim.value()) }.as_ptr()
    }

    /// Keep everything taken where the session does, and with it all the open was lent that the
    /// session's tables are made of: the texts of the endpoints in the rows `plan` laid out for
    /// them, and the groups, each made where it lies with its own read into it, over the session's
    /// chain buffers. Nothing of what the open's caller lent is read by the build ([`lend_session`]).
    /// What the engine is reached by until it is whole is handed back: its claim, and the ABI's
    /// places. Nothing here refuses.
    #[inline(always)]
    #[allow(clippy::type_complexity)]
    pub(in crate::engine) fn keep(
        self,
        plan: &OpenRows,
        asks: KeepAsks<'_>,
    ) -> (SharedClaim<Session<L, C, Abi>>, OwnPlaces<Abi>) {
        let Self {
            #[cfg(all(
                feature = "threads",
                any(feature = "quic", all(feature = "listen", feature = "serial-host"))
            ))]
            port_wake,
            #[cfg(any(feature = "time-base", feature = "threads"))]
            wake,
            rooms,
            #[cfg(feature = "grow-with-peers")]
            growing,
            links,
            keys,
            own,
            arena,
            claim,
            state,
        } = self;
        let KeepAsks {
            texts,
            #[cfg(all(not(feature = "grow-with-peers"), feature = "reassembly-router"))]
            policy,
            #[cfg(feature = "group")]
            groups_drawn,
            #[cfg(all(feature = "group", feature = "link-settings"))]
            statements,
        } = asks;
        let core = Self::core(&claim);
        // SAFETY: the arena was reserved by `plan`, whose offsets each table here, in the reserve
        // and in the lend is made at, once, and nothing is lent of it but through these tables.
        let laid = unsafe { arena.laid(plan.head_bytes()) };
        // The engine holds the links and the wake from here.
        links.held();
        #[cfg(any(feature = "time-base", feature = "threads"))]
        wake.held();
        // SAFETY: `core` is the place of the engine's state beside its lock, inside the engine's
        // place, valid for writes of a state that stays there: each field below is written once,
        // from the local it was taken in or by its maker, and none is read before it is written.
        unsafe {
            #[cfg(all(
                feature = "threads",
                any(feature = "quic", all(feature = "listen", feature = "serial-host"))
            ))]
            addr_of_mut!((*core).engine.port_wake).write(port_wake);
            addr_of_mut!((*core).engine.rooms).write(rooms);
            // The faces' rows are lent their Routers, or their links their own buffers, over the
            // session's chain buffers, which the engine keeps apart from its state.
            #[cfg(not(feature = "grow-with-peers"))]
            addr_of_mut!((*core).engine.face_chains).write(plan.transport().chains_from(
                &laid,
                #[cfg(feature = "reassembly-router")]
                policy.reassembly_router(),
            ));
            #[cfg(feature = "grow-with-peers")]
            addr_of_mut!((*core).engine.face_chains).write(growing);
            // The texts of the endpoints, each read and written once into the row the plan laid out
            // for it: the session names an endpoint by its row from here. Admitted by the reserve,
            // so none is refused.
            let endpoints = addr_of_mut!((*core).engine.transport.endpoints);
            endpoints.write(plan.transport().endpoints_from(&laid));
            let Ok(()) = texts.write_into(&mut *endpoints);
            // The table of the session's groups over the rows the plan laid out, each made where it
            // lies with its group's endpoint read into it and what the open drew for them.
            #[cfg(feature = "group")]
            addr_of_mut!((*core).engine.groups).write(group::GroupRows::over(
                group::GroupRows::<SinkOf<L>, C, GroupOf<L>, Abi>::laid_rows(
                    &laid,
                    plan.transport().group_rows_at(),
                    plan.transport().group_rows(),
                ),
                group::JoinsToRead::of(
                    texts.groups,
                    #[cfg(feature = "link-settings")]
                    statements,
                ),
                &*addr_of_mut!((*core).engine.face_chains),
                groups_drawn,
            ));
            addr_of_mut!((*core).keys).write(keys);
            addr_of_mut!((*core).holds._state).write(state);
            addr_of_mut!((*core).holds.arena).write(arena);
        }
        (claim, own)
    }
}

/// By `plan`, the plan of the session opened with `config` (`Session::assemble_at`), reserve its
/// image in `memory` and take everything else the session's open may be refused for: every refusal of
/// the open past its config's is answered here, before a table of the session is made, and none
/// after ([`lend_session`]). The plan asked every limit, laid each table out apart from the others
/// and sized the arena to them, so what is judged here is what the plan does not count: the texts of
/// the endpoints, the room of the looks, the faces' places and the watches first, with nothing to
/// give back, then the image, the wake of the links, the buffers that grow, the rows' pages, the
/// session's waits and the ports' book.
///
/// The session's `links` are made at their place in the engine's transport and lent here what these
/// ask of them: they hold nothing of it before a link opens, so a refusal has nothing of theirs to
/// take back. The rows of a program's transport are in its table from here, so they are lent with a
/// count of the block, which the links keep until the rows are withdrawn
/// (`SessionArena::keeps_rows`). Inlined into the open's one body, as [`lend_session`] is.
#[inline(always)]
pub(in crate::engine) fn reserve_session<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
    M: LinksAt<L, C>,
>(
    links: M,
    plan: &OpenRows,
    memory: crate::arena::AnyMemory,
    asks: ReserveAsks<'_, C>,
) -> Result<OpenReserved<L, C, Abi>, OpenError> {
    let ReserveAsks {
        #[cfg(any(feature = "app-transport", feature = "lookup-walk"))]
        config,
        limits,
        #[cfg(wz_rows_late)]
        kinds,
        texts,
        judged,
        #[cfg(all(feature = "grow-with-peers", feature = "reassembly-router"))]
        policy,
        clock,
        #[cfg(all(feature = "time-base", not(feature = "threads")))]
        clock_told,
        handles,
        ahead,
    } = asks;
    // Where the memory gives each link over a program's transport past the first its queue as the
    // link takes its row, the arena holds none for it; asked once, so the arena and its lend agree.
    #[cfg(wz_queues_parted)]
    let apart = memory.link_queues();
    #[cfg(wz_queues_parted)]
    let reserved = plan.reserved_over(apart.is_some());
    #[cfg(not(wz_queues_parted))]
    let reserved = plan.reserved_bytes();
    let reserved = reserved.ok_or(ArenaRefused::TooLarge)?;
    let past = past_arena::<Abi>(limits).ok_or(ArenaRefused::TooLarge)?;
    // The texts of the endpoints, counted against the rows the plan counts for each role before the
    // open takes anything, and the first text the judgement before the open's frame refused, each
    // answered in the order the open writes them, with nothing to give back.
    texts.admit(plan.transport().endpoint_rows(), judged)?;
    // The room of the looks of a session that looks its node up, judged the same way.
    #[cfg(feature = "lookup-walk")]
    crate::look_up::admit(
        config.look_ask(),
        // Read as data: a build whose plan gives the looks a room every look fits would judge none.
        core::hint::black_box(plan.lookup_room_bytes()),
    )?;
    // The blocks of the faces' table, judged the same way: this engine's place and the face's read
    // slot for each set.
    #[cfg(wz_face_spans)]
    let face_place = Session::<L, C, Abi>::FACE_ROW_BYTES;
    #[cfg(wz_face_spans)]
    admit_face_rows(plan, face_place)?;
    // The watches the session's limits admit, judged the same way.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    super::watch_rows::<Abi>(limits)?;
    #[cfg(feature = "commit-rows")]
    let rows_kept = registry::placed::rows_kept(limits);
    #[cfg(wz_rows_late)]
    let waits = plan.waits(
        rows_wait::<L, C, Abi>(limits),
        crate::arena::PlacesWait::of(<Abi::Places as wz_capi_port::AbiPlaces>::ROWS, kinds),
    );
    // The session's image, the one block the open takes, zeroed: its state (the region the build
    // lays out, which holds the registry and the key space's state), the place its engine is written in,
    // the arena of what the open sizes at run time after it and last the rows its application's half's
    // description sizes and the keys' blocks, as the open writes none of them. The state's owner, the engine's
    // claim and the arena each hold a count of the block, so a refusal below gives it back once its
    // last holder of them lets go, whichever order they go in.
    let (
        Taken {
            state,
            engine: claim,
        },
        after_arena,
        tail,
    ) = crate::image::take_with_arena::<StateLayout<FaceRec<C, L, Abi>, Abi>, Session<L, C, Abi>>(
        past,
        reserved,
        #[cfg(wz_rows_late)]
        waits,
        ahead,
        memory,
    )?;
    let arena = SessionArena::over(tail);
    let core = OpenReserved::<L, C, Abi>::core(&claim);
    // The links, made where the engine keeps them and lent there, never a value of this frame;
    // let go of there on a refusal below, before the image they lie in goes back.
    // SAFETY: the place of the links lies in the engine's place, valid for writes of them, aligned
    // for them, reached by nothing else until the engine is handed out, and held by the claim
    // past the links' hold.
    let mut made = unsafe {
        links_made(
            links,
            clock,
            LinkSupervisor::links_at(addr_of_mut!((*core).engine.transport.links)),
        )
    };
    let links = &mut *made;
    // SAFETY: the arena was reserved by `plan` (`reserved`), whose offsets each table here and in
    // the lend is made at, once, and nothing is lent of it but through these tables.
    let laid = unsafe { arena.laid(plan.head_bytes()) };
    let own = <Abi::Places as wz_capi_port::AbiPlaces>::own(
        &laid,
        Session::<L, C, Abi>::ABI_PLACES_AT.cells,
    );
    // The links' one wake, in the place the plan laid out for it, lent before the session's waits
    // are taken: the waits, the session's wake made of them and every waiter on the links park on
    // it, and the image holds it. A plan laid out for links that make no wake lays no place, and
    // these, the same stack or the stack of these the config chose (`PlanFrom::Regions`), have none
    // to lend.
    #[cfg(feature = "app-transport")]
    if let Some(at) = plan.places().links_wake_from(&laid) {
        // SAFETY: the span is the wake's alone, of the layout of the links the plan was laid out
        // for, on an arena's alignment (`ArenaPlan::lay_links_wake`), in the block the place's
        // count is of.
        unsafe { lend_wake(links, arena.wake_place(at)) }?;
    }
    // The chains that grow take the allocator's count of them.
    #[cfg(feature = "grow-with-peers")]
    let growing = plan.transport().growing_chains(
        #[cfg(feature = "reassembly-router")]
        policy.reassembly_router(),
    )?;
    // The application's rows, and the keys' blocks from where they end.
    // SAFETY: the image was taken with the rows' bytes and the keys' after its arena, on a span's
    // alignment, so both lie in the block.
    let (app_rows, key_blocks) = unsafe {
        let rows = AfterArena::<Abi>::rows_in(after_arena);
        (rows, rows.add(app_row_bytes::<Abi>()))
    };
    // SAFETY: the block is a zeroed state (`StateLayout`) this open alone reaches; it neither moves
    // nor goes back before the registry and every key of it are let go of, being held after them
    // by what this hands back and then by the session's state; the application's half's rows are
    // the image's, after its arena, of the bytes its description lays out, which stand as long; the
    // keys' blocks are the bytes the limits count for them (`past_arena`), past the rows in the
    // same block.
    let keys = unsafe { StateLayout::place(state.as_ptr(), limits, app_rows, key_blocks) };
    // Where the memory commits its pages in parts, the rows are committed here, before any table
    // adds one, and what lies past them: every page before them was as the block was taken.
    #[cfg(wz_rows_late)]
    if let Some((block, account)) = state.late() {
        // SAFETY: the rows were lent above, in the block `account` is of, which the state's hold
        // and then the session's keep as long as the tables.
        let whole = unsafe {
            RegistryRegion::commit_rows(
                StateRegion::registry_at(state.as_ptr()),
                (block, account),
                (after_arena, state.block_bytes()),
                keys,
                #[cfg(feature = "commit-rows")]
                rows_kept,
            )
        };
        if !whole {
            return Err(OpenError::Arena(ArenaRefused::NoMemory {
                bytes: state.block_bytes(),
            }));
        }
    }
    // The places of the faces' rooms lie ahead of the faces' rows, where the plan laid one for each set.
    #[cfg(wz_face_spans)]
    let room_places = laid.table(plan.session().room_places_at(), plan.face_sets());
    // The one face's lies in the region, in a field of it the lend reaches no more.
    // SAFETY: the state was placed above, and nothing reaches the room's field but this open, which
    // writes it once; the table is held by the rooms, which the session's state drops before the
    // block.
    #[cfg(not(wz_face_spans))]
    let room_places =
        unsafe { StatePlaces::rooms(StateLayout::places_at(state.as_ptr()), plan.face_sets()) };
    // The program's transport, the one stack that keeps a table of rows, is lent them first, where
    // the plan laid them out, written by nothing until a link takes a row,
    // and then told the rows the session takes before its links are lent anything, so it takes
    // its room of the heap once, and none where its rows were lent.
    #[cfg(feature = "app-transport")]
    if let Some(queues) = plan.places().program_links().lent(
        &laid,
        #[cfg(wz_queues_parted)]
        apart,
    ) {
        // SAFETY: the rows' span is the arena's, laid out by its plan.
        links.lend_program_queues(unsafe { arena.keeps_rows(queues) });
    }
    // The waits are taken of the links once their rows and their wake are lent, so what they keep of
    // either is the session's. A refusal here lets go of the rooms and then of the links, whose lease
    // withdraws the rows.
    let rooms = session_rooms(
        links,
        laid.vacant::<LinkRooms<L::Waits>>(crate::arena::ROOMS_AT),
        room_places,
        handles,
    )?;
    // The session's one wake, the one its reader's seat waits on, taken wherever another thread can
    // cause the session work: a get asked from another thread wakes its wait through the ledger, and
    // a clock the program moves wakes it by its word.
    #[cfg(feature = "threads")]
    let clock_told = true;
    // SAFETY: the place of the wake lies in the engine's place, valid for writes of it, aligned for
    // it, reached by nothing else until the engine is handed out, and held by the claim past the
    // wake's hold.
    #[cfg(any(feature = "time-base", feature = "threads"))]
    let wake = unsafe { wake_made(rooms.waits(), clock_told, addr_of_mut!((*core).engine.wake)) }?;
    // The cell the ports wake it through, a count of the heap's.
    #[cfg(all(
        feature = "threads",
        any(feature = "quic", all(feature = "listen", feature = "serial-host"))
    ))]
    let port_wake = match wake.as_ref() {
        // SAFETY: the owner is declared after `wake` here and before it in all that holds the two
        // (`OpenReserved`, `EngineHalf::port_wake`), so it goes first.
        Some(wake) => Some(unsafe { PortWakeOwner::of(wake) }.ok_or(OpenError::HeapRefused)?),
        None => None,
    };
    #[cfg(feature = "app-transport")]
    links.count_rows(plan.links(), crate::arena::ports_of(config));
    // The ports go to the links last: their book is the heap's, the open's last refusal.
    #[cfg(feature = "udp-listen")]
    if let Some(ports) = plan.transport().ports_from(&laid) {
        links.lend_ports(ports).map_err(heap_refused)?;
    }
    Ok(OpenReserved {
        #[cfg(all(
            feature = "threads",
            any(feature = "quic", all(feature = "listen", feature = "serial-host"))
        ))]
        port_wake,
        #[cfg(any(feature = "time-base", feature = "threads"))]
        wake,
        rooms,
        #[cfg(feature = "grow-with-peers")]
        growing,
        links: made,
        keys,
        own,
        arena,
        claim,
        state,
    })
}

/// Make in the image of the session the open prepared (`Session::prepare_over`) every table of it at
/// the offset its plan laid it out at: the transport's links and cells, the state's gossip, and the
/// ABI's places, then the ports' rows, the places the build fills and the span the session's runtime
/// is made in over its clock ([`OpenPlaces`]). A table is its base and its offset, and what may refuse
/// was asked before ([`reserve_session`]), so **nothing here refuses and the answer has no refusal to
/// give**: a part that could refuse is taken there. All it reads lies where the engine keeps it, the
/// config among it. The region holds the state's own tables in fields of it (`StatePlaces`), and the
/// application's tables, which the prepare bound. Inlined into the build's one body
/// (`Session::build_over`), its one caller: a call between them packed what the build decided into
/// values and the lend unpacked them again. The plan is read where it lies, so the build's frame never
/// holds or moves it. What was lent is written where the engine keeps it, at the engine's place in the
/// session's image, field by field from the local each part was made in, and the table of faces, where
/// it is not made in this frame, by its maker there (`write_face_table`). The faces are made where
/// they lie after. What the engine does not keep as it was lent is handed back beside it ([`Lent`]).
///
/// # Safety
/// `claim` is of an engine the open prepared by the plan of `rows` and laid nothing out in since, and
/// nothing else reaches it.
#[inline(always)]
pub(in crate::engine) unsafe fn lend_session<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    claim: &SharedClaim<Session<L, C, Abi>>,
    own: OwnPlaces<Abi>,
    rows: LaidOpen<'_>,
    #[cfg(feature = "link-admission")] admit: impl FnOnce(LinkBookRows<AdmissionPolicy>) -> Admission<C>,
) -> Lent<L, C, Abi> {
    let LaidOpen {
        plan,
        handles: _,
        counts,
        #[cfg(wz_rows_held)]
            from: plan_again,
    } = rows;
    let engine_at = claim.value();
    // SAFETY: the claim's place is aligned for the engine whose state lies inside it.
    let core = unsafe { Session::state_place(engine_at) }.as_ptr();
    // SAFETY: the prepare wrote each of these fields whole at its place, which stands while the
    // engine is held, and nothing writes one of them again before the engine is whole.
    let (keys, arena) = unsafe { ((*core).keys, &*addr_of_mut!((*core).holds.arena)) };
    // SAFETY: as above.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event",
        feature = "connectivity"
    ))]
    let limits = unsafe { (*core).engine.limits };
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event",
        feature = "connectivity"
    ))]
    let limits: &SessionLimits = &limits;
    // SAFETY: as above.
    #[cfg(any(
        feature = "queryable",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event",
        feature = "connectivity"
    ))]
    let state = unsafe { (*core).holds._state.as_ptr() };
    // SAFETY: as above.
    #[cfg(feature = "reassembly-router")]
    let policy = unsafe { (*core).engine.policy };
    #[cfg(feature = "reassembly-router")]
    let policy: &SessionPolicy = &policy;
    // SAFETY: as above.
    #[cfg(any(feature = "lookup-walk", feature = "queryable"))]
    let config = unsafe { &*addr_of_mut!((*core).engine.config) };
    // This engine's place and the face's read slot for each set, as the reserve judged them.
    #[cfg(wz_face_spans)]
    let face_place = Session::<L, C, Abi>::FACE_ROW_BYTES;
    #[cfg(all(feature = "host-pages", wz_face_spans))]
    const {
        Session::<L, C, Abi>::OPEN_ROWS_HELD
    };
    // Each of the tables is made at the write that keeps it, below, and none stands in this frame
    // under what the build calls between.
    // SAFETY: the arena was reserved by `plan`, whose offsets each table here and in the prepare is
    // made at, once, and nothing is lent of it but through these tables.
    let laid = unsafe { arena.laid(plan.head_bytes()) };
    // The rows of the session's gossip, none for a session that does not gossip.
    #[cfg(wz_gossip_rows)]
    let gossip = plan.session().gossip().gossips().then(|| {
        gossip::held::GossipRows::laid(&laid, plan.gossip_at(), plan.session().gossip()).filled()
    });
    // SAFETY: the field lies in the engine's place, reached by this write alone until the engine is
    // handed out.
    unsafe {
        addr_of_mut!((*core).holds.places).write(<Abi::Places as wz_capi_port::AbiPlaces>::laid(
            own,
            &laid,
            wz_capi_port::PlacesAt {
                record: Session::<L, C, Abi>::ABI_PLACES_AT.record,
                kept: plan.places().kept_places_at(),
            },
            counts.kinds,
            #[cfg(wz_rows_late)]
            (*core).holds._state.places_late(),
            #[cfg(not(wz_rows_late))]
            wz_capi_port::PlacesLate::WHOLE,
        ));
    }
    // The span of the session's runtime, made in it with its tables, which the plan laid out of the
    // runtime's bytes (`RuntimeTables::placed_bytes`, refused where it is none when the plan is
    // laid out), so nothing is refused here.
    // SAFETY: the plan laid the span out for the runtime alone.
    let place = unsafe {
        arena.runtime_place(
            laid.span(
                Session::<L, C, Abi>::RUNTIME_AT,
                Session::<L, C, Abi>::RUNTIME_BYTES,
            ),
            Session::<L, C, Abi>::RUNTIME_BYTES,
        )
    };
    // SAFETY: the span is the one the plan laid out of the runtime's bytes, at an arena's
    // alignment.
    let (runtime, local) =
        unsafe { RuntimeTables.laid_runtime((*core).engine.clock.clone(), place) };
    // The link admission, written in its place over the rows laid out beside it
    // (`ArenaPlan::lay_admission`).
    let places = OpenPlaces {
        // SAFETY: the write leaves the whole admission in the place the plan laid out for it.
        #[cfg(feature = "link-admission")]
        admission: unsafe {
            laid.vacant::<Admission<C>>(plan.places().admission_at())
                .fill(|at| {
                    at.write(admit(LinkBookRows::laid(
                        &laid,
                        plan.places().admission_rows_at(),
                        plan.links(),
                    )))
                })
        },
        runtime,
        local,
    };
    // The room of the read's waits, the rows the plan laid out for them: the open takes nothing
    // of the heap for it, and it gives nothing back.
    let room = plan.places().wait_room_from(&laid);
    // The places of the faces' claims, which the plan laid out for its sets (`lay_claims`).
    // SAFETY: the plan laid the places out at that offset for the plan's sets, for the room alone,
    // in the arena the session's image holds past its engine.
    #[cfg(wz_leaders)]
    let claim_room = unsafe {
        direct::ClaimRoom::<L, C, Abi>::laid(&laid, plan.places().claims_at(), plan.face_sets())
    };
    // The rows of the engine's own tables, where the plan laid them out (`lay_engine_rows`), or in
    // each table where the image is not the system's pages.
    #[cfg(all(wz_rows_handed, wz_rows_apart))]
    let engine_rows = table_rows::EngineTableRows::laid(&laid, plan.places().engine_rows_at());
    #[cfg(all(wz_rows_handed, not(wz_rows_apart)))]
    let engine_rows = table_rows::EngineTableRows::inline();
    // The stores of what the links had no room for, one for each place of those the plan counts.
    #[cfg(wz_replies_by_link)]
    let reply_stores = owed::LinkStores::laid(
        &laid,
        plan.session().reply_stores_at(),
        plan.reply_stores(),
        // SAFETY: the state's hold was written by the prepare, and nothing else reaches it until the
        // engine is handed out.
        #[cfg(wz_rows_late)]
        unsafe {
            (*core).holds._state.replies_late()
        },
    );
    // The faces' plane, the queryables' plane, the declaration watches and the plain tables' rows
    // lie in the region, each in a field of it no other owner reaches.
    // SAFETY: the state was placed above, and nothing reaches its places' fields but this open,
    // which writes each once; the block is held after every owner written in it (`StateHolds`), and
    // neither moves nor goes back before them.
    #[cfg(any(
        feature = "queryable",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event",
        feature = "connectivity"
    ))]
    let region_places = unsafe { StateLayout::places_at(state) };
    // The rows of the queries held lie in the arena where those of the engine's own tables do, so a
    // limit a host states high costs no page before a query is kept.
    #[cfg(all(feature = "queryable", wz_rows_apart))]
    let tables = table_rows::EngineTableRows::held_finals(
        &laid,
        plan.places()
            .held_rows_at(table_rows::EngineTableRows::BYTES),
        counts.held_queries,
    );
    // SAFETY: as above, for the plain tables' fields: each table is held by the plane or the
    // state it is moved into, both dropped before the block.
    #[cfg(all(feature = "queryable", not(wz_rows_apart)))]
    let tables = unsafe { StatePlaces::tables(region_places, counts.held_queries) };
    // SAFETY: as above, for the queryables' and the watches' fields.
    let StateParts::<Abi> {
        #[cfg(feature = "queryable")]
        plane,
        delivery,
        decl_watches,
    } = unsafe {
        state_parts(
            #[cfg(feature = "queryable")]
            config,
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            limits,
            #[cfg(any(
                feature = "queryable",
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            region_places,
            #[cfg(feature = "queryable")]
            tables,
        )
    };
    // The pools of what the peers write, lent after the region's head, which each face's tables find
    // through the key arena's directory.
    #[cfg(wz_peer_pools)]
    {
        wz_session_core::peer_tables::lay_peer_pools(
            &laid,
            plan.session().directory_at(),
            plan.session().pools_at(),
            keys,
            plan.peers().pools,
            crate::arena::ROWS_BESIDE,
            plan.lone_peer(),
        );
        // SAFETY: the state's hold was written by the prepare, and the image was taken over this
        // plan, whose slots are those the pools were just laid in.
        #[cfg(wz_rows_late)]
        unsafe {
            if let Some((beside, apart)) = (*core).holds._state.pools_late() {
                wz_session_core::peer_tables::leave_peer_pools(keys, beside, apart);
            }
        }
    }
    // A region whose faces come and go lends the places of the face table as one run, a set holding
    // no row of its own beside its place; written by nothing until a face first takes the place.
    #[cfg(wz_face_spans)]
    let sets = registry::Sets::laid(
        &laid,
        plan.session().face_rows_at().0,
        keys,
        plan.face_sets(),
        face_place,
    );
    // The faces' read slots, one in each place's block, none made: made as the groups' rows are
    // (above); the first row is the dial role's in a session that dials.
    // SAFETY: the blocks are the places just lent, each of `face_place` bytes, zero until a face
    // takes the place; the arena outlives the table, and the place's part is the face table's.
    #[cfg(wz_face_spans)]
    let face_rows = unsafe { direct::placed_face_rows::<L, C, Abi>(sets.places_at()) };
    // A region of the dial role's face alone builds its one set in its row's place, which the
    // engine's place holds.
    #[cfg(not(wz_face_spans))]
    let sets = registry::Sets::region(keys);
    // SAFETY: the reserve made the links whole at their place in the engine's transport, which
    // nothing else reaches until the engine is handed out, and the borrow ends before the table of
    // the endpoints beside them is read.
    let links =
        unsafe { &mut *LinkSupervisor::links_at(addr_of_mut!((*core).engine.transport.links)) };
    let records = plan.transport().links_from(&laid);
    #[cfg(all(wz_rows_late, wz_links_lent))]
    let records = {
        let mut records = records;
        // SAFETY: the block's count was made for the cells of the plan's receive pool, which are the
        // tables', lent to no link yet, and lies in the block's head as long as they do.
        unsafe {
            if let Some(late) = (*core).holds._state.receive_late() {
                records.tables.leave_rx(late);
            }
        }
        records
    };
    // The links' receive cells, which the engine shares, and their transmit slots, read before the
    // links are lent the records.
    #[cfg(all(feature = "push", wz_links_lent))]
    let rx_shares = records.tables.rx();
    #[cfg(all(feature = "lookup-walk", wz_links_lent))]
    let slots = records.tables.tx();
    lend_links(links, records);
    #[cfg(feature = "group")]
    links.lend_groups(plan.transport().groups_from(&laid));
    // SAFETY: `engine_at` is the engine's place the claim holds, valid for writes of an engine that
    // stays there, and `core` the place of its state beside its lock, inside it: each
    // field below is written once, from the local it was made in or by the parts'
    // maker, and none is read before the open has written the engine whole.
    unsafe {
        #[cfg(all(feature = "push", wz_links_lent))]
        addr_of_mut!((*engine_at.as_ptr()).rx_shares).write(RxShares(rx_shares));
        // A lock that holds the table, made where it stays.
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        os::mutex_in(
            NonNull::new_unchecked(addr_of_mut!((*engine_at.as_ptr()).handed)),
            |table| table.write(plan.transport().handed_from(&laid)),
        );
        // The table is written where the session keeps it, never in this frame, over its faces'
        // rows: the engine's one row, or a row in each block the open lent.
        #[cfg(not(wz_face_spans))]
        let rows = direct::inline_face_places(engine_at.as_ptr());
        #[cfg(wz_face_spans)]
        let rows = sets.row_places();
        sets.write_face_table(NonNull::new_unchecked(addr_of_mut!((*core).faces)), rows);
        left_empty(addr_of_mut!((*core).departed));
        addr_of_mut!((*core).decl_watches).write(decl_watches);
        addr_of_mut!((*core).delivery).write(delivery);
        #[cfg(feature = "queryable")]
        addr_of_mut!((*core).plane).write(plane);
        #[cfg(feature = "lookup-walk")]
        addr_of_mut!((*core).engine.lookup).write({
            let room = plan.places().lookup_from(&laid);
            // Where the plan laid out no table of its own for the looks, each takes a transmit
            // slot.
            #[cfg(wz_links_lent)]
            let room = room.or(Some(slots));
            // Each look takes a cell of the table the plan has room for it in, admitted before the
            // take.
            admitted_lookup(config, room)
        });
        // The place of the records the reader keeps, none for a session of datagram links alone.
        #[cfg(wz_owes_answers)]
        parked::KeptRecords::init_at(
            NonNull::new_unchecked(addr_of_mut!((*engine_at.as_ptr()).records_kept)),
            crate::arena::HandlePlace::laid(
                &laid,
                plan.session().kept_at(),
                plan.session().kept_bytes(),
            ),
        );
        #[cfg(feature = "memory-rows")]
        addr_of_mut!((*engine_at.as_ptr()).plan_again).write(plan_again.kept());
    }
    // SAFETY: the chain buffers were written at the engine's place by the prepare, where they stay as long
    // as the faces made over them, which the session's state drops first.
    #[cfg(feature = "reassembly-router")]
    let chains = unsafe { &*addr_of_mut!((*core).engine.face_chains) };
    // The read slots and send places of the faces, the dial role's first in a session that dials,
    // each with a Router of its own over the session's chain buffers (`direct::with_dial_row`).
    #[cfg(wz_face_spans)]
    let faces = direct::with_dial_row::<L, C, Abi>(
        face_rows,
        plan.peers().dial,
        #[cfg(feature = "reassembly-router")]
        policy,
        #[cfg(feature = "reassembly-router")]
        chains,
    );
    // SAFETY: the state's places were placed above and its faces' field is reached by this write
    // alone; the block is held by the state's held parts after its other parts, which holds the
    // plane's owner, and neither moves nor goes back before it.
    #[cfg(feature = "connectivity")]
    let watchers = unsafe { StatePlaces::faces(region_places, limits, plan.face_seats(&laid)) };
    Lent {
        of: core::marker::PhantomData,
        places,
        #[cfg(any(feature = "listen", feature = "group"))]
        faces,
        #[cfg(feature = "listen")]
        port_rows: ListenRows::placed(
            &laid,
            plan.transport().port_rows_at(),
            plan.transport().port_rows(),
        ),
        #[cfg(wz_leaders)]
        claim_room,
        #[cfg(wz_rows_handed)]
        engine_rows,
        #[cfg(wz_replies_by_link)]
        reply_stores,
        room,
        #[cfg(feature = "connectivity")]
        watchers,
        beside: LentBeside {
            #[cfg(all(
                not(any(feature = "listen", feature = "group")),
                feature = "reassembly-router"
            ))]
            router: chain_router(policy, chains),
            #[cfg(wz_gossip_rows)]
            gossip,
        },
    }
}

#[cfg(all(test, wz_face_spans, not(feature = "runtime-plan")))]
mod tests {
    use super::*;
    use crate::arena::ArenaPlan;

    /// The faces' table is judged before the take against the span its plan laid out: a place of
    /// the plan's bytes for each set is admitted, and a place a byte longer, whose run is past the
    /// span, is refused as the arena that has not the run, naming what was asked and what is
    /// left. Turned red by a judgment that admits a run past the span, over which the lend would
    /// then make the table, or a refusal of another kind.
    #[test]
    fn a_faces_table_past_its_planned_span_is_refused_before_the_take() {
        let mut plan = ArenaPlan::vacant();
        let sets = plan.face_sets();
        plan.lay_face_rows(sets, 64);
        assert!(sets > 0, "CONTROL: the plan counts a set");
        assert_eq!(plan.session().face_rows_at().1, 64 * sets);
        assert_eq!(admit_face_rows(&plan, 64), Ok(()));
        assert_eq!(
            admit_face_rows(&plan, 65),
            Err(ArenaRefused::Lend(
                wz_session_core::bounded::LendRefused::Exhausted {
                    asked: Some(80 * sets),
                    left: 64 * sets,
                }
            ))
        );
    }
}
