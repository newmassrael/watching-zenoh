// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open's lend where the session's tables take their memory on use: the image taken with the
//! session's own state and no arena, each table counted from the rows the plan counts for it and
//! taking them at its first row, each place the ABI asks for an allocation of its own; then
//! written where the engine keeps it. What the open makes after the lend it takes of the
//! allocator, each part in an allocation of its own.

use super::*;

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
/// looks' place and the queryables' tables take allocations of their own. Inlined into the open's
/// one body (`Session::assemble`), its one caller, as the region's lend is. What was made is
/// written where the engine keeps it, at
/// the engine's place in the session's image, field by field from the local each part was made in,
/// and the tables of faces and of the application's half, by their makers there, after the open's
/// last refusal of the lend that reads nothing of what is written there. What is made over the
/// written parts the allocator may refuse (the dial role's place, the faces' and the groups' rows),
/// as it may the endpoints' texts' rows and the gossip's, the last of them the ports' book: each
/// is made in the lend's hold of the written parts ([`OpenHold`]), which lets go of them on a
/// refusal. What the engine does not keep as it was made is handed back beside it
/// ([`LentBeside`]). The session's `links` are told here how their parts are made
/// ([`lend_links`]).
#[inline(always)]
pub(in crate::engine) fn lend_session<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
    M: LinksAt<L, C>,
>(
    links: M,
    from: &OpenFrom<'_>,
    memory: &'static dyn ArenaMemory,
    asks: LendAsks<'_, C>,
    #[cfg(feature = "link-admission")] admit: impl FnOnce(LinkBookRows<AdmissionPolicy>) -> Admission<C>,
) -> Result<Lent<L, C, Abi>, OpenError> {
    let LendAsks {
        #[cfg(any(
            feature = "app-transport",
            feature = "link-settings",
            feature = "lookup-walk",
            feature = "queryable"
        ))]
        config,
        limits,
        texts,
        #[cfg(feature = "reassembly-router")]
        policy,
        #[cfg(feature = "group")]
        member_keys,
        #[cfg(all(feature = "group", feature = "link-settings"))]
        statements,
        tables,
        clock,
        handles,
    } = asks;
    #[cfg(any(feature = "runtime-plan", test))]
    let mut laid_out = core::mem::MaybeUninit::uninit();
    let plan = from.plan(
        #[cfg(any(feature = "runtime-plan", test))]
        limits,
        #[cfg(any(feature = "runtime-plan", test))]
        &mut laid_out,
    )?;
    // The texts of the endpoints, each judged against the rows the plan counts for its role before
    // the open takes anything: a text that has no row, or states what its reader refuses, is
    // refused here with nothing to give back.
    texts.admit(
        plan.transport().endpoint_rows(),
        #[cfg(feature = "link-settings")]
        config.batch_size,
    )?;
    // What the open takes of the heap by the plan's counts alone, before its image: they read
    // nothing of it.
    #[cfg(feature = "link-admission")]
    let admission = admit(admission_rows(plan.links())?);
    #[cfg(wz_leaders)]
    let claim_room = claim_room::<L, C, Abi>(plan.face_sets())?;
    // The room of the waits the read makes at once, the plan's count of them, as the claims' room
    // is: none grows after the open.
    let waits = plan.places().waits();
    let mut wait_rows = wz_heap::Block::try_from_fn(waits, |_| {
        wz_runtime_coop::session_drive::LinkWait::input(
            wz_runtime_coop::session_drive::WaitOn::Socket(0),
        )
    })
    .ok_or_else(|| {
        lend_exhausted(
            waits.saturating_mul(core::mem::size_of::<wz_runtime_coop::session_drive::LinkWait>()),
        )
    })?;
    // SAFETY: the rows are the block's, `waits` of them, which moves none of them as it moves and
    // is held beside the room by the reader for as long as the room (`Lent::wait_rows`).
    let room = unsafe { WaitRows::over(NonNull::from(&mut *wait_rows).cast(), waits) };
    // The session's image, the one block the open takes, zeroed: the state of the session's own
    // values and its key budget, and the place its engine is written in. The state's owner and the
    // engine's claim each hold a count of the block, so a refusal below gives it back once its
    // last holder of them lets go, whichever order they go in.
    let Taken {
        state,
        engine: claim,
    } = crate::image::take::<StateLayout<FaceRec<C, L, Abi>, Abi>, Session<L, C, Abi>>(memory)?;
    let transport = plan.transport().counted()?;
    // What the open fills or keeps once nothing after it refuses, each taken of the allocator
    // before any part is written where the engine keeps it, so nothing the open makes of the
    // memory refuses after the lend.
    let (runtime, local) = tables
        .made(clock.clone())
        .ok_or_else(|| heap_refused(RuntimeTables::ROWS.reserved_bytes()))?;
    let places = OpenPlaces {
        rooms_at: OwnPlaced::<LinkRooms<L::Waits>>::vacant()?,
        #[cfg(feature = "link-admission")]
        admission_at: OwnPlaced::<Admission<C>>::vacant()?,
        #[cfg(feature = "link-admission")]
        admission,
        #[cfg(feature = "listen")]
        port_rows: ListenRows::counted(plan.transport().port_rows()),
        runtime,
        local,
    };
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
    let keys = unsafe { StateLayout::place(state.as_ptr(), limits) };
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
    let tables = PlacedTables::counted(crate::arena::of_limits!(
        crate::arena::held_queries,
        limits
    )?);
    // A row for each set the plan counts, each face's place made as its first link that names a
    // wait is placed (`LinkRooms::make`).
    let room_places = RoomPlaces::counted(plan.face_sets()).map_err(ArenaRefused::from)?;
    // The Requests the reader keeps take a place of their own too, held by their store.
    #[cfg(wz_owes_answers)]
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
            state_places,
            #[cfg(feature = "queryable")]
            tables,
        )
    }?;
    let kinds = crate::arena::of_limits!(crate::arena::abi_rows, limits)?;
    // What makes each face's row: the table of faces is written where the session keeps it below,
    // each of its places the locked part of its face's row, made at its place's first face, the
    // groups' members' rows taken at the first member.
    let sets = registry::Sets::counted(keys, plan.peers());
    #[cfg(feature = "memory-rows")]
    let held = crate::held_memory::HeldMemory::of::<Abi>(
        state.block_bytes(),
        plan,
        kinds,
        limits,
        registry::App::<Abi>::decl_watcher_rows(limits).map_err(ArenaRefused::Lend)?,
        core::mem::size_of::<direct::DirectFace<L, C, Abi>>(),
    )?;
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
            crate::arena::of_limits!(crate::arena::table_rows, limits)?,
            limits,
        )?;
    }
    // The ABI's tables are counted and take each place of their own as the ABI fills them.
    let abi_places = <Abi::Places as wz_capi_port::AbiPlaces>::counted(&kinds);
    let TransportTables {
        links: source,
        #[cfg(feature = "group")]
            groups: group_buffers,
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
        // The table is written where the session keeps it, never in this frame, over its faces'
        // rows: the engine's one row, or the rows counted below (`OpenHold::lay_places_over`).
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let rows = direct::inline_face_places(engine_at);
        #[cfg(any(feature = "listen", feature = "group"))]
        let rows = registry::OnUsePlaces::none();
        sets.write_face_table(NonNull::new_unchecked(addr_of_mut!((*core).faces)), rows);
        left_empty(addr_of_mut!((*core).departed));
        addr_of_mut!((*core).decl_watches).write(decl_watches);
        addr_of_mut!((*core).delivery).write(delivery);
        addr_of_mut!((*core).gets).write(GetsStore::default());
        #[cfg(feature = "queryable")]
        addr_of_mut!((*core).plane).write(plane);
        #[cfg(feature = "lookup-walk")]
        addr_of_mut!((*core).engine.lookup).write(lookup);
        #[cfg(wz_owes_answers)]
        parked::KeptRequests::init_at(
            NonNull::new_unchecked(addr_of_mut!((*engine_at).requests_kept)),
            kept,
        );
        #[cfg(feature = "memory-rows")]
        addr_of_mut!((*engine_at).memory).write(held);
        addr_of_mut!((*core).holds.places).write(abi_places);
        addr_of_mut!((*core).holds._state).write(state);
    }
    // The links, made where the engine keeps them and lent there, never a value of this frame.
    // SAFETY: `core` is the place of the engine's state, valid for it; no reference is made.
    let links_at =
        unsafe { LinkSupervisor::links_at(addr_of_mut!((*core).engine.transport.links)) };
    // SAFETY: the place of the links lies in the engine's place, valid for writes of them, aligned
    // for them and reached by nothing else; a `MaybeUninit` is laid out as the value it holds.
    links.make_at(clock, unsafe { &mut *links_at.cast() });
    // From here each refusal lets go of the parts written above where they lie, the links among
    // them, by the hold.
    let mut held = OpenHold {
        places: core::mem::ManuallyDrop::new(places),
        beside: core::mem::ManuallyDrop::new(LentBeside {
            #[cfg(feature = "group")]
            groups: group_buffers,
            #[cfg(all(
                not(any(feature = "listen", feature = "group")),
                feature = "reassembly-router"
            ))]
            router,
            room_places,
            #[cfg(wz_gossip_rows)]
            gossip: None,
        }),
        claim,
    };
    // SAFETY: made whole above, at a place the hold lets go of on a refusal and nothing else
    // reaches until the engine is handed out.
    let links = unsafe { &mut *links_at };
    // Links over a program's transport are lent their wake of the heap before the session's waits
    // are taken of them.
    #[cfg(feature = "app-transport")]
    links
        .lend_heap_wake()
        .map_err(|bytes| OpenError::from(heap_refused(bytes)))?;
    let waits = session_waits(links, handles)?;
    // The links are told the rows the session takes before they are lent anything, so the
    // program's transport, the one stack that keeps a table of them, takes its room once.
    #[cfg(feature = "app-transport")]
    links.count_rows(plan.links(), crate::arena::ports_of(config));
    lend_links(links, source);
    // The texts of the endpoints, each read and written once into the row the plan counted for
    // it, before anything is bound or dialled. Admitted at the start, so only the memory the rows
    // are taken of at a role's first text can refuse them.
    texts.write_into(held.endpoints())?;
    // The gossip's rows, each filled before the table is made over them: a fill the allocator
    // refuses is memory the open could not be given.
    #[cfg(wz_gossip_rows)]
    {
        held.beside.gossip = gossip.map(gossip::held::GossipRows::filled).transpose()?;
    }
    #[cfg(any(feature = "listen", feature = "group"))]
    let faces = held.face_slots(
        plan.face_sets(),
        #[cfg(feature = "reassembly-router")]
        policy,
    )?;
    #[cfg(any(feature = "listen", feature = "group"))]
    held.lay_places_over(&faces);
    #[cfg(feature = "group")]
    let group_table = held.group_table(
        crate::arena::group_rows(texts.groups.len()),
        group::read_joins(
            texts.groups,
            #[cfg(feature = "link-settings")]
            statements,
        ),
        member_keys,
    )?;
    // SAFETY: the hold holds the state the lend wrote whole, its places' field among it, reached
    // by this write alone; the block is held by the state's held parts after its other parts,
    // which holds the plane's owner, and neither moves nor goes back before it.
    #[cfg(feature = "connectivity")]
    let watchers = unsafe {
        StatePlaces::faces(
            StateLayout::places_at((*held.state_at()).holds._state.as_ptr()),
            limits,
        )
    };
    // The ports go to the links last: their book is the heap's, the open's last refusal.
    #[cfg(feature = "udp-listen")]
    links.lend_ports(ports).map_err(heap_refused)?;
    let (claim, beside, places) = held.let_go();
    Ok(Lent {
        claim,
        beside,
        places,
        #[cfg(any(feature = "listen", feature = "group"))]
        faces,
        #[cfg(feature = "group")]
        groups: group_table,
        #[cfg(wz_leaders)]
        claim_room,
        room,
        wait_rows,
        #[cfg(feature = "connectivity")]
        watchers,
        waits,
    })
}

/// What the lend's hold hands back as it is given up ([`OpenHold::let_go`]).
type HeldParts<L, C, Abi> = (
    SharedClaim<Session<L, C, Abi>>,
    LentBeside,
    OpenPlaces<L, C>,
);

/// The lend's hold, where the tables take their memory on use, of the parts [`lend_session`]
/// wrote where the engine is kept and of what it made beside them: the parts made over the written
/// ones may each be refused by the allocator. A refusal lets go of each part the
/// lend wrote, where it lies, and gives the engine's place back unwritten (`Drop`); once nothing
/// refuses, the hold is given up ([`Self::let_go`]).
struct OpenHold<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> {
    /// Let go of first on a refusal, as what the open makes after the lend was: the runtime holds
    /// a count of the block it lies in.
    places: core::mem::ManuallyDrop<OpenPlaces<L, C>>,
    /// Let go of next on a refusal, before the parts written in place.
    beside: core::mem::ManuallyDrop<LentBeside>,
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

    /// The rows of the endpoints' texts, written where the transport keeps them.
    fn endpoints(&mut self) -> &mut wz_runtime_coop::faces::EndpointTexts<crate::StatePolicy> {
        // SAFETY: the lend wrote the field whole, and the hold, borrowed mutably, is the one way
        // to it.
        unsafe { &mut (*self.state_at()).engine.transport.endpoints }
    }

    /// A row for each of the `rows` faces, the plan's sets, and the dial role's alone made, with a
    /// Router of its own under `policy` where faces hold one: each other face is made at its
    /// place's first face or its group's join, its Router over the same chain buffers
    /// (`direct::count_face_rows`).
    #[cfg(any(feature = "listen", feature = "group"))]
    fn face_slots(
        &mut self,
        rows: usize,
        #[cfg(feature = "reassembly-router")] policy: &SessionPolicy,
    ) -> Result<direct::FaceSlots<L, C, Abi>, ArenaRefused> {
        direct::count_face_rows::<L, C, Abi>(
            rows,
            #[cfg(feature = "reassembly-router")]
            policy,
            #[cfg(feature = "reassembly-router")]
            self.chains(),
        )
    }

    /// Lay the session's table of faces over the rows `rows` counted: each place the locked part of
    /// its row, there once the row is made, the dial role's made with them.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn lay_places_over(&mut self, rows: &direct::FaceSlots<L, C, Abi>) {
        // SAFETY: as `Self::endpoints`.
        let faces = unsafe { &mut (*self.state_at()).faces };
        // SAFETY: the rows lie in a column the table took whole, which stays where it is as the
        // table moves into the engine (`direct::init_face_rows`) and for the session's life; only
        // the table of faces reaches a row's locked part.
        let laid = faces.replace_store(unsafe { registry::OnUsePlaces::over(rows) });
        debug_assert!(laid.is_ok(), "no place is held at the open");
    }

    /// The table of `rows` groups' rows, taken of the allocator now, one made where it lies for each
    /// of `joins` and kept there for the session's life, their member tables hashing under
    /// `member_keys`.
    #[cfg(feature = "group")]
    fn group_table(
        &mut self,
        rows: usize,
        joins: impl Iterator<Item = group::ReadJoin>,
        member_keys: group::MemberKeys,
    ) -> Result<group::GroupRows<SinkOf<L>, C, GroupOf<L>, Abi>, ArenaRefused> {
        group::GroupRows::<SinkOf<L>, C, GroupOf<L>, Abi>::counted(
            rows,
            joins,
            self.chains(),
            member_keys,
        )
    }

    /// The hold given up, nothing of the open refusing from here: the engine's place, what was
    /// lent beside it, and what the open fills or keeps.
    fn let_go(self) -> HeldParts<L, C, Abi> {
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
