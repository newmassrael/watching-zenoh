// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The arena a session's open reserves: its size is its plan's, every row of the plan is lent from
//! it with nothing over, and an open whose arena cannot be reserved, or whose limits are over the
//! build's, dials nothing.
//!
//! Each test that opens a session runs in the simulated world (`tests::sim`) under each seed of
//! its list, and the plan an open is held to is the one an open over the world's links on the
//! world's clock lays out (`plan_over`): the plan is the engine's over any links and any clock,
//! so the rows it holds an open to are the same. What an open over the host's links on the host's
//! clock reserves is measured in `tests::arena_host`, and what the links the engine opens on a host
//! do with the buffers and slots the arena lends them is held in `tests::arena_links`: the world's
//! links bring buffers of their own.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};

// The arena's spans and the lent tables' sizes are read where an open reserves an arena.
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::{BoundedVec, Lent};
use wz_session_core::caps;
use wz_session_core::limit_binding::{LimitValue, Quota, UnlentRows};
use wz_session_core::limits::{SessionLimits, CAPACITY_LIMITS, SESSION_LIMITS};
use wz_session_core::policy::SessionPolicy;

use super::entity_tables::{lowered, open_under};
use super::sim::{each_seed, SetClock, Sim, SimEngine, SimLinks, STAND_IN_AT};
use super::{client_config, CatchAll, Command};
#[cfg(not(wz_on_use))]
use crate::arena::SessionArena;
use crate::arena::{AllocatorMemory, ArenaLimit, ArenaMemory, ArenaPlan, ArenaRefused};
#[cfg(wz_round)]
use crate::round::RoundRowCounts;
use crate::{ClockSource, CoopConfig, CoopEngine, CoopLinks, EngineHold, OpenError};

/// An address on the world's network nobody is bound at: an open that dialled it is told by the
/// datagrams the network counts sent to it.
const NOBODY_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), 7447);

/// A memory with none to give, whatever it is asked.
struct NoMemory;

impl ArenaMemory for NoMemory {
    fn reserve(&self, _layout: core::alloc::Layout) -> Option<core::ptr::NonNull<u8>> {
        None
    }

    unsafe fn release(&self, _base: core::ptr::NonNull<u8>, _layout: core::alloc::Layout) {
        unreachable!("a memory that gave nothing is given nothing back");
    }
}

/// Open a session of `sim` dialling its stand-in under `limits`, its arena reserved from
/// `memory`.
fn open_dialling(
    sim: &Sim,
    limits: SessionLimits,
    memory: &'static dyn ArenaMemory,
) -> Result<EngineHold<SimEngine>, OpenError> {
    let config = CoopConfig {
        limits,
        ..sim.config()
    };
    sim.try_open_made_in(
        sim.entropy(),
        move || config,
        SessionPolicy::defaults(),
        crate::arena::OpenStorage {
            memory,
            plan: crate::arena::PlanFrom::config(&crate::arena::HeldPlaces::NONE),
        },
    )
}

/// The count of a link row of a pool of `pool` for `links` links: the pool's, at most the links,
/// in a build that listens; one for each link in a build that only dials, whose links keep buffers
/// of their own. Read where the plan lays the links' rows out.
#[cfg(any(feature = "listen", not(wz_on_use)))]
fn pooled(pool: usize, links: usize) -> usize {
    if cfg!(feature = "listen") {
        pool.min(links)
    } else {
        links
    }
}

/// How many links `plan` holds: the count every form keeps (`ArenaPlan::links`), which in a form
/// that lays the links' tables out is also its row of places.
#[cfg(feature = "listen")]
fn link_places(plan: &ArenaPlan) -> usize {
    #[cfg(not(wz_on_use))]
    assert_eq!(
        laid_link_places(plan),
        plan.links(),
        "a place laid out for each link"
    );
    plan.links()
}

/// How many links `plan` holds in a build that only dials, which counts them by its rows alone.
#[cfg(all(not(feature = "listen"), not(wz_on_use)))]
fn link_places(plan: &ArenaPlan) -> usize {
    laid_link_places(plan)
}

/// The places laid out for `plan`'s links: its row of places in a build that listens, and its
/// transmit rows, one for each link, in a build that only dials.
#[cfg(not(wz_on_use))]
fn laid_link_places(plan: &ArenaPlan) -> usize {
    plan.rows()
        .find(|row| row.part() == "link places")
        .map_or_else(|| row(plan, "link transmit slots").count, |row| row.count)
}

/// How many receive buffers `plan`'s links hold at most: the row of the pool the arena lends, or,
/// where the tables take their memory on use and each link holds its own, one for each link.
#[cfg(feature = "listen")]
fn link_receive_buffers(plan: &ArenaPlan) -> usize {
    #[cfg(not(wz_on_use))]
    {
        row(plan, "link receive buffers").count
    }
    #[cfg(wz_on_use)]
    {
        plan.links()
    }
}

/// The row of `plan` named `part`: a plan whose tables take their memory on use lays out no row
/// a test reads.
#[cfg(not(wz_on_use))]
fn row(plan: &ArenaPlan, part: &str) -> crate::arena::ArenaRow {
    *plan
        .rows()
        .find(|row| row.part() == part)
        .expect("the plan has the row")
}

/// The arena is the sum of its rows' spans, and lending every row from it brings its high-water
/// mark to its size: the plan the open reserves by is exactly what the rows take. The client
/// dials an endpoint, whose text is a row as every other part is. A session whose tables take
/// their memory on use reserves no arena (`tests::on_use`).
#[cfg(not(wz_on_use))]
#[test]
fn the_reservation_is_the_plan_and_lending_every_row_fills_it() {
    let plan = ArenaPlan::of(
        &CoopConfig {
            endpoints: vec!["tcp/127.0.0.1:7447".to_owned()],
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("the build's limits lay an arena out");
    let reserved = plan.reserved_bytes().expect("within the address space");
    assert!(
        plan.rows().all(|row| row.bytes().is_some_and(|b| b > 0)),
        "every row holds something: {plan:?}"
    );
    let mut session =
        SessionArena::reserve(&plan, &AllocatorMemory).expect("the host has the memory");
    assert_eq!(session.bytes(), reserved);
    for row in plan.rows() {
        let bytes = row.bytes().expect("within the address space");
        let _span: BoundedVec<u8, { usize::MAX }, Lent> = session
            .arena_mut()
            .lend(bytes)
            .expect("the arena is laid out for every row");
    }
    assert_eq!(
        session.arena_mut().high_water(),
        reserved,
        "the rows take the whole arena and no more"
    );
}

/// An open reserves the arena its plan lays out for the config and the limits it was handed.
#[test]
fn an_open_reserves_the_arena_its_plan_lays_out() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let plan = sim_plan(&sim.config()).expect("the build's limits lay an arena out");
        assert_eq!(Some(engine.arena_bytes()), plan.reserved_bytes());
    });
}

/// An open asked to hold the ABI's handle reserves the plan the open lays out with the handle's
/// place, and one asked for none the plan without it: the places are laid out on the one plan the
/// open reserves by. Turned red by an open that reserves a plan other than the one it lends from,
/// or lays the places out apart from it. A session whose tables take their memory on use holds the
/// handle's place in an allocation of its own and reserves no arena
/// (`tests::an_open_asked_for_a_handle_lends_its_place_from_the_sessions_arena`).
#[cfg(not(wz_on_use))]
#[test]
fn an_open_holding_the_handle_reserves_the_plan_with_its_place() {
    use crate::arena::{HeldPlaces, OpenStorage, PlanFrom};

    let layout = core::alloc::Layout::from_size_align(40, 8).expect("a layout");
    let held = HeldPlaces::handle(layout);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let holding = sim
            .try_open_made_in(
                sim.entropy(),
                || sim.config(),
                SessionPolicy::defaults(),
                OpenStorage {
                    memory: &AllocatorMemory,
                    plan: PlanFrom::config(Box::leak(Box::new(held))),
                },
            )
            .expect("the session opens");
        let with_place = plan_over::<SimLinks, SetClock>(&sim.config(), &held)
            .expect("the handle fits the plan")
            .reserved_bytes()
            .expect("within the address space");
        let without = sim_plan(&sim.config())
            .expect("the build's limits lay an arena out")
            .reserved_bytes()
            .expect("within the address space");
        assert_eq!(holding.arena_bytes(), with_place);
        assert!(
            with_place > without,
            "the handle's place is a row of the plan"
        );
    });
}

/// The arena an open of `config` over links of `L` on the clock `C` reserves, as the engine
/// plans it (`CoopEngine::open_holds`): its links' cells and their gates', the rooms of `L`'s
/// waits, the runtime's span, the engine's place and its planes, and the ABI's places `held` after
/// every other row. The plan is the engine's over any links and any clock, so the world's links on
/// its clock (`sim_plan`) and the host's on the host's (`tests::arena_host`) are each this one
/// reckoning; the links' cells are read off their type, as a region laid out when the build is
/// compiled reads them.
pub(super) fn plan_over<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    config: &CoopConfig,
    held: &crate::arena::HeldPlaces,
) -> Result<ArenaPlan, ArenaRefused> {
    let mut plan = ArenaPlan::vacant();
    plan.count(config, &config.limits)?;
    #[cfg(all(wz_round, not(wz_on_use)))]
    let tables = crate::engine::RuntimeTables::of::<C>(config);
    #[cfg(all(not(wz_round), not(wz_on_use)))]
    let tables = crate::engine::RuntimeTables::of(config);
    #[cfg(not(wz_on_use))]
    let runtime = tables.placed_bytes::<C>().ok_or(ArenaRefused::TooLarge)?;
    crate::engine::lay_out_open(
        &mut plan,
        &crate::engine::OpenHolds {
            #[cfg(all(not(wz_on_use), wz_round))]
            cells: crate::engine::cells_of::<C, crate::engine::SinkOf<L>>(
                <L as wz_runtime_coop::session_drive::SessionLinks<crate::LinkCount>>::LINK_CELL_BYTES,
            ),
            #[cfg(all(not(wz_on_use), not(wz_round)))]
            cells: crate::engine::cells_of(
                <L as wz_runtime_coop::session_drive::SessionLinks<crate::LinkCount>>::LINK_CELL_BYTES,
            ),
            #[cfg(not(wz_on_use))]
            rooms: crate::engine::link_rooms_bytes::<L>(),
            held,
            #[cfg(not(wz_on_use))]
            runtime,
            engine: wz_runtime_coop::kept::Shared::<CoopEngine<L, C>>::layout().size(),
            planes: crate::engine::SessionPlanes::OF_BUILD,
            #[cfg(all(feature = "link-admission", not(wz_on_use)))]
            admission: core::mem::size_of::<crate::engine::Admission<C>>(),
            #[cfg(all(not(wz_round), not(wz_on_use)))]
            direct_face: CoopEngine::<L, C>::DIRECT_FACE_BYTES,
            #[cfg(all(feature = "group", not(wz_on_use)))]
            group_row: CoopEngine::<L, C>::GROUP_ROW_BYTES,
            #[cfg(all(feature = "group", not(wz_round), not(wz_on_use)))]
            group_reply: CoopEngine::<L, C>::GROUP_REPLY_BYTES,
            #[cfg(wz_lent)]
            face_row: CoopEngine::<L, C>::FACE_ROW_BYTES,
        },
    )?;
    Ok(plan)
}

/// The arena an open of `config` in the simulated world reserves, with no place of the ABI's.
fn sim_plan(config: &CoopConfig) -> Result<ArenaPlan, ArenaRefused> {
    plan_over::<SimLinks, SetClock>(config, &crate::arena::HeldPlaces::NONE)
}

/// An open whose memory has none to give is refused with the bytes it asked for, before anything
/// is dialled: its arena's (with its region's in the region's form), and on use its state's
/// block. The CONTROL is the same open with memory, which dials the stand-in, and the network
/// counts what it sent there.
#[test]
fn an_open_whose_arena_the_memory_refuses_dials_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let plan = sim_plan(&sim.config()).expect("the build's limits lay an arena out");
        let bytes = plan.reserved_bytes().expect("within the address space");
        // A session of the region's form asks for its region and its arena as one block, the arena
        // after the region on a span's alignment; one whose tables take their memory on use
        // reserves no arena, and the one block it asks the memory for is its state.
        #[cfg(wz_on_use)]
        let bytes = {
            assert_eq!(bytes, 0, "CONTROL: an on-use plan reserves no arena");
            SimEngine::STATE_BYTES
        };
        #[cfg(not(any(wz_lent, wz_on_use)))]
        let bytes = bytes
            + wz_session_core::bounded::Arena::span(SimEngine::STATE_BYTES)
                .expect("a region within the address space");
        let refused = open_dialling(&sim, SessionLimits::defaults(), &NoMemory).err();
        assert_eq!(
            refused,
            Some(OpenError::Arena(ArenaRefused::NoMemory { bytes }))
        );
        assert_eq!(sim.addressed_to(STAND_IN_AT), 0, "nothing was dialled");

        let _opened = open_dialling(&sim, SessionLimits::defaults(), &AllocatorMemory)
            .expect("CONTROL: the same open with memory opens");
        assert!(
            sim.addressed_to(STAND_IN_AT) > 0,
            "CONTROL: the network counts the dial"
        );
    });
}

/// A session limit the open is handed over the build's value refuses the open, naming the limit
/// and both values, before anything is dialled: a stage after the build only lowers it.
#[test]
fn an_open_whose_limit_is_over_the_builds_value_dials_nothing() {
    let over = caps::MAX_SUBSCRIPTIONS + 1;
    let mut limits = SessionLimits::defaults();
    if limits
        .select_max_subscriptions(Quota::at_most(over))
        .is_err()
    {
        // A build that sizes the table by the limit has no such value in its domain.
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let refused = open_dialling(&sim, limits, &AllocatorMemory).err();
        assert_eq!(
            refused,
            Some(OpenError::Arena(ArenaRefused::Limit {
                limit: ArenaLimit::MaxSubscriptions,
                why: UnlentRows::OverCeiling {
                    value: over,
                    ceiling: caps::MAX_SUBSCRIPTIONS,
                },
            }))
        );
        assert_eq!(sim.addressed_to(STAND_IN_AT), 0, "nothing was dialled");
    });
}

/// A value under the build's lowers the row of its table, and the build's value is the row of a
/// session that states none.
#[test]
fn a_limit_lowered_at_open_lowers_its_row() {
    let lowered = lowered(|l| l.select_max_subscriptions(Quota::at_most(2)));
    let at_two = ArenaPlan::of(&client_config(), &lowered).expect("lays an arena out");
    let built =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    assert_eq!(at_two.tables().subscribers, 2);
    assert_eq!(built.tables().subscribers, caps::MAX_SUBSCRIPTIONS);
    // A build of the region's form keeps the table's rows in its region at the build's bound, and
    // holds it to the limit by its count alone: its arena lends none of them.
    #[cfg(wz_lent)]
    assert!(at_two.reserved_bytes() < built.reserved_bytes());
}

/// The watchers' lists of the application's observer take the row the plan lays out for them: the
/// registry's lines of the lists, lent the session's `MAX_DECL_OBSERVERS` rows each, as the
/// registry's walk lends them under the same limits, so a lowered value lowers the row. Turned red
/// by a plan that leaves the lists out or counts them at another limit's rows. That the lines are
/// the engine's own observer's is the registry's test
/// (`the_plans_parts_of_the_registry_are_the_lines_of_their_counts`). A build of the region's form
/// lends no list from its arena (`crate::region::StateRegion`).
#[cfg(wz_lent)]
#[test]
fn the_plan_lays_out_the_watcher_lists_the_limits_state() {
    use wz_session_core::bounded::{RowCount, RowCounts};
    use wz_session_core::slot_observer::{HeapSinks, SlotObserverOf};
    type App = SlotObserverOf<HeapSinks, Lent>;
    let built =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    let watchers = row(&built, "declaration watchers");
    let rows = App::decl_watcher_rows(&SessionLimits::defaults()).expect("the build's value");
    assert_eq!(rows, caps::MAX_DECL_OBSERVERS);
    assert_eq!(watchers.count, 1, "one row of the lists' spans");
    let lists =
        |rows| crate::engine::registry_bytes(&RowCounts::NONE.with(RowCount::DeclWatchers, rows));
    assert_eq!(Some(watchers.entry_bytes), lists(rows));
    assert!(
        watchers.entry_bytes > 0,
        "a build that reads what a peer declares has watchers"
    );
    if caps::MAX_DECL_OBSERVERS > 1 {
        let one = lowered(|l| l.select_max_decl_observers(Quota::at_most(1)));
        let plan = ArenaPlan::of(&client_config(), &one).expect("lays an arena out");
        assert_eq!(
            Some(row(&plan, "declaration watchers").entry_bytes),
            lists(1)
        );
        assert!(plan.reserved_bytes() < built.reserved_bytes());
    }
}

/// The limits of the engine's record of its declarations are the snapshot's, under the build's
/// value: with nothing stated each table is lent the build's value, one stated lowers it, and one
/// over the build's refuses the plan naming the limit and both values.
#[test]
fn each_declaration_limit_is_the_snapshots_under_the_builds_value() {
    type Select = fn(
        &mut SessionLimits,
        Quota,
    ) -> Result<(), wz_session_core::limit_binding::OutsideLimitDomain>;
    type Count = fn(&ArenaPlan) -> usize;
    let cases: [(ArenaLimit, usize, Select, Count); 4] = [
        (
            ArenaLimit::MaxPublishers,
            caps::MAX_PUBLISHERS,
            SessionLimits::select_max_publishers,
            |plan| plan.entities().of_kind(crate::arena::EntityKind::Publisher),
        ),
        (
            ArenaLimit::MaxQueriers,
            caps::MAX_QUERIERS,
            SessionLimits::select_max_queriers,
            |plan| plan.entities().of_kind(crate::arena::EntityKind::Querier),
        ),
        (
            ArenaLimit::MaxMatchingListeners,
            caps::MAX_MATCHING_LISTENERS,
            SessionLimits::select_max_matching_listeners,
            |plan| {
                plan.entities()
                    .of_kind(crate::arena::EntityKind::MatchingListener)
            },
        ),
        (
            ArenaLimit::MaxDeclaredKeyexprs,
            caps::MAX_DECLARED_KEYEXPRS,
            SessionLimits::select_max_declared_keyexprs,
            |plan| plan.entities().keyexprs,
        ),
    ];
    let built =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    for (limit, build, select, count) in cases {
        let name = limit.name();
        assert_eq!(count(&built), build, "{name} with nothing stated");
        let mut one = SessionLimits::defaults();
        if build >= 1 && select(&mut one, Quota::at_most(1)).is_ok() {
            let plan = ArenaPlan::of(&client_config(), &one).expect("lays an arena out");
            assert_eq!(count(&plan), 1, "{name} stated as one");
        }
        let mut over = SessionLimits::defaults();
        // A build that sizes the table by the limit has no value over it in its domain.
        if select(&mut over, Quota::at_most(build + 1)).is_ok() {
            assert_eq!(
                ArenaPlan::of(&client_config(), &over),
                Err(ArenaRefused::Limit {
                    limit,
                    why: UnlentRows::OverCeiling {
                        value: build + 1,
                        ceiling: build,
                    },
                }),
                "{name} over the build's value"
            );
        }
    }
}

/// The links' buffers are the batch the config advertises, held to the batch the session's limits
/// state: a lowered batch the config fits sizes the buffers at the config's, laid out so where the
/// arena lends them, and a config batch over the stated one refuses the plan, naming the limit and
/// both values.
#[test]
fn the_links_batch_is_held_to_the_snapshots() {
    let lowered = lowered(|l| l.select_pico_unicast_batch_bytes(512));
    let fits = ArenaPlan::of(
        &CoopConfig {
            batch_size: 512,
            ..client_config()
        },
        &lowered,
    )
    .expect("a batch the snapshot holds lays an arena out");
    assert_eq!(fits.link_bytes(), 512);
    #[cfg(not(wz_on_use))]
    assert_eq!(row(&fits, "link receive buffers").entry_bytes, 512);
    assert_eq!(
        ArenaPlan::of(
            &CoopConfig {
                batch_size: 513,
                ..client_config()
            },
            &lowered,
        ),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::PicoUnicastBatchBytes,
            why: UnlentRows::OverCeiling {
                value: 513,
                ceiling: 512,
            },
        })
    );
}

/// A batch the session's limits state over the build's refuses the plan whatever the config
/// advertises: the build fixes the most a link's buffers take.
#[test]
fn a_snapshot_batch_over_the_builds_refuses_the_plan() {
    let over = caps::PICO_UNICAST_BATCH_BYTES + 1;
    let mut raised = SessionLimits::defaults();
    if raised.select_pico_unicast_batch_bytes(over).is_err() {
        // A build whose domain stops at its own batch has no value over it.
        return;
    }
    assert_eq!(
        ArenaPlan::of(&client_config(), &raised),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::PicoUnicastBatchBytes,
            why: UnlentRows::OverCeiling {
                value: over,
                ceiling: caps::PICO_UNICAST_BATCH_BYTES,
            },
        })
    );
}

/// The plan counts the faces a config can open with and no more, all within the sets the arena
/// lends (`MAX_FACE_SETS`): as many as the build admits besides the dial role's, and in a build
/// that joins groups one for each group it counts (`GROUP_FACES`), with no face beside a group
/// where the session's transport is one. A config told to join more groups than
/// that, whose open is refused at the join past them, still lays out, so it is refused there as it
/// was; a build without `group` counts no group, as it refuses any by name.
#[test]
fn the_faces_a_config_opens_with_fit_the_sets_the_arena_lends() {
    use crate::arena::{admitted_faces, MAX_FACE_SETS};
    use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};

    let join = GroupJoin {
        endpoint: "udp/239.7.7.7:7447#iface=lan7".to_owned(),
        profile: GroupProfile {
            lease_ms: 10_000,
            join_interval_ms: 2_500,
            max_sessions: None,
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            join_rule: wz_session_core::multicast_params::GroupJoinRule::Pico,
        },
        is_shm: false,
        declarations: GroupDeclarations::Entities,
    };
    let most = admitted_faces(&SessionLimits::defaults()).expect("the build's limits");
    let groups = crate::arena::GROUP_FACES;
    for asked in [groups, groups + 2] {
        // A session that dials as well as joining, so its dial role's face is counted whatever
        // the groups it joins.
        let plan = ArenaPlan::of(
            &CoopConfig {
                endpoints: vec!["tcp/127.0.0.1:7447".to_owned()],
                max_faces: most,
                groups: vec![join.clone(); asked],
                ..client_config()
            },
            &SessionLimits::defaults(),
        )
        .expect("lays an arena out");
        // A session whose transport is a group holds no face beside it, the dial role's aside,
        // which a config refused at its open still counts here.
        assert_eq!(
            plan.peers().tables,
            1 + crate::arena::faces_beside(most, asked) + groups,
            "{asked} groups asked"
        );
        assert!(plan.peers().tables <= MAX_FACE_SETS);
        // Each face's set is a column of its record in the face table: no row of sets is laid out
        // apart, whatever the form.
        assert!(plan.rows().all(|laid| laid.part() != "face tables"));
        #[cfg(wz_lent)]
        assert_eq!(row(&plan, "room places").count, plan.peers().sets());
        #[cfg(not(wz_lent))]
        assert!(plan.rows().all(|laid| laid.part() != "room places"));
        // Which face holds each place is the face table's own record of it: no row of marks is
        // laid out apart.
        assert!(plan.rows().all(|laid| laid.part() != "held faces"));
    }
}

/// A session that listens is lent the slots its udp ports share for their datagrams, each a
/// link's batch long, with the ports' rows; one that listens on nothing is lent none. Turned
/// red by slots of anything but the links' batch, or slots reserved for a session with no port.
#[cfg(all(feature = "udp-listen", not(wz_on_use)))]
#[test]
fn a_listening_session_is_lent_slots_for_its_ports_datagrams() {
    let listening = ArenaPlan::of(
        &CoopConfig {
            listen: vec!["udp/127.0.0.1:0".to_owned()],
            max_faces: 2,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    let batch = usize::from(client_config().batch_size);
    let slots = row(&listening, "link port datagram slots");
    assert_eq!(slots.count, caps::UDP_PORT_SLOTS);
    assert_eq!(slots.entry_bytes, batch, "a slot is a batch long");
    assert_eq!(
        row(&listening, "link port datagram flags").count,
        slots.count
    );
    let mut session =
        SessionArena::reserve(&listening, &AllocatorMemory).expect("the host has the memory");
    let mut lend = session.lender();
    let _links = listening.transport().links_from(&mut lend);
    let ports = listening.transport().ports_from(&mut lend);
    lend.finish().expect("the plan lays the links out");
    let table = ports.expect("a table for the ports").slots();
    assert_eq!(
        (table.capacity(), table.size()),
        (caps::UDP_PORT_SLOTS, batch)
    );
    // The ports' book: a peer row for each link the session may hold, and a queue row for each
    // slot a waiting datagram holds.
    let links = listening.links();
    assert_eq!(
        Some(row(&listening, "udp port peers").entry_bytes),
        wz_session_core::bounded::Arena::table_bytes::<wz_runtime_coop::udp_link::PortPeerRow>(
            links
        )
    );
    assert_eq!(
        Some(row(&listening, "udp port queue").entry_bytes),
        wz_session_core::bounded::Arena::table_bytes::<wz_runtime_coop::udp_link::QueuedDatagram>(
            caps::UDP_PORT_SLOTS
        )
    );

    let dialling = ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("a plan");
    assert!(
        dialling.rows().all(|row| !PORT_PARTS.contains(&row.part())),
        "a session that listens on nothing lays out no row of the ports: {dialling:?}"
    );
    let mut session =
        SessionArena::reserve(&dialling, &AllocatorMemory).expect("the host has the memory");
    let mut lend = session.lender();
    let _links = dialling.transport().links_from(&mut lend);
    let ports = dialling.transport().ports_from(&mut lend);
    lend.finish().expect("the plan lays the links out");
    assert!(
        ports.is_none(),
        "a session that listens on nothing is lent no table for ports"
    );
}

/// Where the tables take their memory on use, a session that listens on `udp/` lays out no row of
/// its ports and sizes the heap's memory for them to the counts the lent form lends: a peer's row
/// for each link it may hold, `UDP_PORT_SLOTS` datagrams, each port's read buffer a link's batch.
/// One that listens on nothing sizes none, so its links open no port. Turned red by a plan that
/// still lays the ports' rows out, or a source sized to other counts than the lent form's.
#[cfg(all(feature = "udp-listen", wz_on_use))]
#[test]
fn an_on_use_listening_session_sizes_its_ports_and_lays_out_none() {
    use wz_runtime_coop::udp_link::HeapPorts;

    let listening = ArenaPlan::of(
        &CoopConfig {
            listen: vec!["udp/127.0.0.1:0".to_owned()],
            max_faces: 2,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    assert!(
        listening
            .rows()
            .all(|row| !PORT_PARTS.contains(&row.part())),
        "an on-use plan lays out no row of the ports: {listening:?}"
    );
    let batch = usize::from(client_config().batch_size);
    assert_eq!(
        listening.transport().ports_sized(),
        HeapPorts::sized(listening.links(), caps::UDP_PORT_SLOTS, batch)
    );

    let dialling = ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("a plan");
    assert_eq!(
        dialling.transport().ports_sized(),
        HeapPorts::default(),
        "a session that listens on nothing sizes no port"
    );
}

/// A session that listens on `tcp/` alone binds no udp port, so its plan lays out none of the
/// ports' rows, as one that listens on nothing; a `udp/` endpoint beside it lends the slots. Each
/// row is printed, so a run with `--nocapture` shows the bytes the tcp listener does not reserve.
/// Turned red by port rows planned from the count of listeners rather than of the `udp/` ones,
/// or laid out empty for a session with no port.
#[cfg(all(feature = "udp-listen", not(wz_on_use)))]
#[test]
fn a_session_that_listens_on_tcp_alone_is_lent_no_port_slot() {
    let config = |listen: &[&str]| CoopConfig {
        listen: listen.iter().map(|text| (*text).to_owned()).collect(),
        max_faces: 2,
        ..client_config()
    };
    let tcp = ArenaPlan::of(&config(&["tcp/127.0.0.1:0"]), &SessionLimits::defaults())
        .expect("lays an arena out");
    let both = ArenaPlan::of(
        &config(&["tcp/127.0.0.1:0", "udp/127.0.0.1:0"]),
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    for part in [
        "link port datagram flags",
        "link port datagram slots",
        "udp port peers",
        "udp port queue",
    ] {
        std::println!("{part}: beside a udp port {:?} B", row(&both, part).bytes());
        assert!(
            tcp.rows().all(|laid| laid.part() != part),
            "a session with no udp port lays out no {part}"
        );
    }
    std::println!(
        "reserved: tcp alone {:?} B, beside a udp port {:?} B",
        tcp.reserved_bytes(),
        both.reserved_bytes()
    );
    assert_eq!(
        row(&both, "link port datagram slots").count,
        caps::UDP_PORT_SLOTS
    );
    let (Some(tcp_bytes), Some(both_bytes)) = (tcp.reserved_bytes(), both.reserved_bytes()) else {
        panic!("both plans have a size");
    };
    assert!(
        tcp_bytes < both_bytes,
        "{tcp_bytes} B is not under {both_bytes} B"
    );
}

/// A session that listens lays out the place of its link admission where the build has one
/// (`link-admission`), and none where it does not, as the zenoh-pico preset's peer, whose links
/// are each a face of their own and ask no admission. Where the tables take their memory on use
/// the plan lays no admission out either: the session holds it in an allocation of its own, which
/// `admission_heap` reads from the open session. Turned red by an admission laid out in a build
/// without the capability or in one whose tables take their memory on use (`lay_out_open`), or
/// one left out of a build that lays its tables out at the open and has the capability.
#[cfg(feature = "listen")]
#[test]
fn a_listening_session_lays_out_its_link_admission_only_where_the_build_has_one() {
    let listening = sim_plan(&CoopConfig {
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        max_faces: 2,
        ..client_config()
    })
    .expect("the build's limits lay an arena out");
    assert_eq!(
        listening.rows().any(|laid| laid.part() == "link admission"),
        cfg!(all(feature = "link-admission", not(wz_on_use))),
        "the admission's place is laid out exactly where the build has the admission and lays \
         its tables out at the open"
    );
}

/// The buffers of a session's links a report of its memory reads (`link_buffers`) are the plan's
/// rows, count and bytes, for a client and, in a build that listens, a listener: one reckoning
/// for both. In a build whose links share pools the receive buffers are the pool's, under
/// `RX_POOL_BUFFERS`; otherwise one for each link. Turned red by a plan that lays its link rows
/// out by another reckoning than the one a report reads, or a report that counts a buffer for
/// each link of a pooled build.
#[cfg(not(wz_on_use))]
#[test]
fn the_link_buffers_a_report_reads_are_the_plans_rows() {
    use crate::arena::{link_buffers, links_of, LINKS_SHARE_POOLS};

    let mut configs = vec![client_config()];
    if cfg!(feature = "listen") {
        configs.push(CoopConfig {
            listen: vec!["tcp/127.0.0.1:0".to_owned()],
            ..client_config()
        });
    }
    let limits = SessionLimits::defaults();
    for config in configs {
        let plan = ArenaPlan::of(&config, &limits).expect("lays an arena out");
        let links = links_of(&config).expect("within the address space");
        let buffers =
            link_buffers(links, config.batch_size, &limits).expect("the plan's batch and pools");
        let receive = row(&plan, "link receive buffers");
        let transmit = row(&plan, "link transmit slots");
        assert_eq!(
            (receive.count, receive.entry_bytes),
            (buffers.receive, buffers.bytes)
        );
        assert_eq!(
            (transmit.count, transmit.entry_bytes),
            (buffers.transmit, buffers.bytes)
        );
        assert_eq!(buffers.bytes, usize::from(config.batch_size));
        assert_eq!(plan.reassembly().1, buffers.chains);
        if LINKS_SHARE_POOLS {
            assert!(buffers.receive <= caps::RX_POOL_BUFFERS.min(links));
        } else {
            assert_eq!(buffers.receive, links);
        }
    }
}

/// A report's pool of chains is the session's `REASSEMBLY_CHAINS` however many links the session
/// holds: one link, a few, and a listener's at the build's `MAX_FACES`. Turned red by a report
/// that multiplies the pool by the links or the faces.
#[test]
fn a_reports_pool_of_chains_is_the_sessions_whatever_its_links() {
    let limits = SessionLimits::defaults();
    let batch = client_config().batch_size;
    let report = |links: usize| {
        crate::arena::link_buffers(links, batch, &limits).map(|buffers| buffers.chains)
    };
    for links in [1, 4, caps::MAX_FACES.saturating_add(1)] {
        assert_eq!(report(links), Ok(caps::REASSEMBLY_CHAINS), "{links} links");
    }
}

/// A list of endpoints counts its `udp/` ones, in the host's form and in a source's alike.
/// Turned red by a count that reads another scheme as udp, or a source's count that drops one.
#[test]
fn a_list_of_endpoints_counts_its_udp_ones() {
    use crate::open_source::{Counted, EndpointList};

    let texts = ["tcp/127.0.0.1:7447", "udp/127.0.0.1:7447", "udp/[::1]:7447"];
    let host = texts
        .iter()
        .map(|text| (*text).to_owned())
        .collect::<std::vec::Vec<_>>();
    assert_eq!((host.count(), host.udp()), (3, 2));
    let counted = Counted::of(texts);
    assert_eq!((counted.count(), counted.udp()), (3, 2));
    assert_eq!(Counted::of(None::<&str>), Counted::default());
}

/// The parts of an arena that only a session that listens lays out: the slots its udp ports read
/// their datagrams into, and the ports' books of their peers and of the datagrams waiting.
#[cfg(feature = "listen")]
const PORT_PARTS: [&str; 4] = [
    "link port datagram flags",
    "link port datagram slots",
    "udp port peers",
    "udp port queue",
];

/// A session that joins groups is lent a receive buffer for each group it may join, of the largest
/// batch a group it names sends, under the build's multicast batch, after the links' tables: the
/// stack claims one when a group is joined. Turned red by a buffer for each group asked past the
/// groups the plan counts (`GROUP_FACES`), or one shorter than the largest group's batch.
#[cfg(all(feature = "group", not(wz_on_use)))]
#[test]
fn a_session_that_joins_groups_is_lent_a_receive_buffer_for_each() {
    let groups = vec![group_join(1_024), group_join(2_048)];
    let asked = crate::arena::group_rows(groups.len());
    let plan = ArenaPlan::of(
        &CoopConfig {
            groups,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    let bytes = 2_048_usize.min(caps::PICO_MULTICAST_BATCH_BYTES);
    let buffers = row(&plan, "link group receive buffers");
    assert_eq!(buffers.count, asked);
    assert_eq!(buffers.entry_bytes, bytes, "the largest group's batch");
    assert_eq!(row(&plan, "link group receive flags").count, asked);
    let mut session =
        SessionArena::reserve(&plan, &AllocatorMemory).expect("the host has the memory");
    let mut lend = session.lender();
    let _links = plan.transport().links_from(&mut lend);
    let groups = plan.transport().group_rx_from(&mut lend);
    lend.finish().expect("the plan lays the links out");
    let table = groups.expect("a table for the groups");
    assert_eq!((table.capacity(), table.size()), (asked, bytes));

    let none = ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("a plan");
    assert!(
        none.rows()
            .all(|row| !row.part().starts_with("link group receive")),
        "a config that names no group plans no table of them: {none:?}"
    );
    let mut session =
        SessionArena::reserve(&none, &AllocatorMemory).expect("the host has the memory");
    let mut lend = session.lender();
    let _links = none.transport().links_from(&mut lend);
    let groups = none.transport().group_rx_from(&mut lend);
    lend.finish().expect("the plan lays the links out");
    assert!(groups.is_none(), "and lends none");
}

/// The rows of the groups a session joins lie in its arena, laid out with the open's holds after
/// the rows its limits size: a row of the engine's group row for each group its config states, up
/// to the groups the plan counts (`GROUP_FACES`), and none for a config that states none. Turned
/// red by a plan that lays no
/// table of groups out (`lay_out_open`), counts other than the config's groups
/// (`ArenaPlan::lay_group_rows`), or sizes a row other than the engine's.
#[cfg(all(feature = "group", not(wz_on_use)))]
#[test]
fn an_open_lays_out_a_row_for_each_group_its_config_joins() {
    let groups = vec![group_join(1_024), group_join(2_048)];
    let asked = crate::arena::group_rows(groups.len());
    let plan = sim_plan(&CoopConfig {
        groups,
        ..client_config()
    })
    .expect("lays an arena out");
    let rows = row(&plan, "group rows");
    assert_eq!(rows.count, asked);
    assert_eq!(
        rows.entry_bytes,
        CoopEngine::<SimLinks, SetClock>::GROUP_ROW_BYTES
    );
    let none = sim_plan(&client_config()).expect("a plan");
    assert!(
        none.rows().all(|row| row.part() != "group rows"),
        "a config that states no group lays none out: {none:?}"
    );
}

/// Where a session's transport is one group, as zenoh-pico's is, its plan lays out the group's one
/// row and receive buffer and no link: no face beside the group's, whatever `max_faces` the config
/// states, since the open refuses a link beside the group. Turned red by a plan that counts the
/// config's `max_faces` beside a group (`crate::arena::faces_beside`), lays a link's place, buffer
/// or slot out for one, or lays a row for each group the config names
/// (`crate::arena::group_rows`).
#[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
#[test]
fn a_group_session_lays_one_group_and_no_link_rows() {
    let alone = CoopConfig {
        groups: vec![group_join(1_024)],
        max_faces: 4,
        ..client_config()
    };
    let plan = ArenaPlan::of(&alone, &SessionLimits::defaults()).expect("lays an arena out");
    assert_eq!(plan.links(), 0, "no link beside the group");
    assert_eq!(crate::arena::links_of(&alone), Some(0));
    assert_eq!(plan.peers().tables, 1, "the group's face alone");
    // The group's row is laid out with the open's holds.
    #[cfg(not(wz_on_use))]
    {
        let opened = sim_plan(&alone).expect("lays an arena out");
        assert_eq!(row(&opened, "group rows").count, 1);
        assert_eq!(row(&opened, "link group receive buffers").count, 1);
    }
    const LINK_PARTS: [&str; 6] = [
        "link receive flags",
        "link receive buffers",
        "link receive heads",
        "link transmit flags",
        "link transmit slots",
        "link places",
    ];
    assert!(
        plan.rows()
            .filter(|laid| LINK_PARTS.contains(&laid.part()))
            .all(|laid| laid.count == 0),
        "no link's buffer, slot or place is laid out: {plan:?}"
    );
    // CONTROL: the same config with no group counts its faces.
    let linked = CoopConfig {
        groups: Vec::new(),
        max_faces: 4,
        ..client_config()
    };
    let plan = ArenaPlan::of(&linked, &SessionLimits::defaults()).expect("lays an arena out");
    assert!(plan.links() > 0, "a session with no group holds its links");
    // A config that names two groups counts the one the open makes a place for.
    let two = CoopConfig {
        groups: vec![group_join(1_024), group_join(2_048)],
        max_faces: 4,
        ..client_config()
    };
    let plan = ArenaPlan::of(&two, &SessionLimits::defaults()).expect("lays an arena out");
    assert_eq!(plan.peers().tables, 1);
    #[cfg(not(wz_on_use))]
    assert_eq!(
        row(&sim_plan(&two).expect("lays an arena out"), "group rows").count,
        1
    );
}

/// The rows of the face table's peers, the groups' members, are a row of the plan apart from the
/// table: one for each member (`MAX_GROUP_MEMBERS`) of each group the config joins, of the bytes of
/// the table's row, and none for a config that joins no group. Turned red by member rows the plan
/// does not lay out (the open that lends them is then refused), a count other than the groups'
/// members (`ArenaPlan::face_peer_rows`), or a row's bytes other than the table's.
#[cfg(all(feature = "group", wz_lent))]
#[test]
fn a_plan_lays_out_a_row_of_the_face_tables_peers_for_each_member_of_each_group() {
    let groups = vec![group_join(1_024), group_join(2_048)];
    let asked = crate::arena::group_rows(groups.len());
    let plan = ArenaPlan::of(
        &CoopConfig {
            groups,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    let members = asked * caps::MAX_GROUP_MEMBERS;
    assert_eq!(plan.face_peer_rows(), members);
    let peers = row(&plan, "face peers");
    assert_eq!(peers.count, members);
    assert_eq!(peers.entry_bytes, crate::engine::FACE_PEER_ROW_BYTES);
    let none = ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("a plan");
    assert_eq!(none.face_peer_rows(), 0);
    assert!(
        none.rows().all(|row| row.part() != "face peers"),
        "a config that joins no group lays out no row of members: {none:?}"
    );
}

/// A group the config names, `udp/239.7.7.7:7447` on `lan7`, sending batches of `batch_size`.
#[cfg(feature = "group")]
pub(super) fn group_join(batch_size: u16) -> wz_capi_port::group::GroupJoin {
    use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};

    GroupJoin {
        endpoint: "udp/239.7.7.7:7447#iface=lan7".to_owned(),
        profile: GroupProfile {
            lease_ms: 10_000,
            join_interval_ms: 2_500,
            max_sessions: None,
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 0x02,
            batch_size,
            is_qos: false,
            compression: false,
            join_rule: wz_session_core::multicast_params::GroupJoinRule::Pico,
        },
        is_shm: false,
        declarations: GroupDeclarations::Entities,
    }
}

/// Where the tables take their memory on use, a session that joins groups lays out no buffer for
/// them and sizes each group's own to the largest group's batch under the build's multicast batch,
/// the length the arena would lend; one that names no group sizes none. Turned red by a plan that
/// still lays the groups' buffers out on use, or a source sized to another length.
#[cfg(all(feature = "group", wz_on_use))]
#[test]
fn an_on_use_session_sizes_its_groups_buffers_and_lays_out_none() {
    use wz_runtime_coop::group_transport::HeapGroups;

    let plan = ArenaPlan::of(
        &CoopConfig {
            groups: vec![group_join(1_024), group_join(2_048)],
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    assert!(
        plan.rows()
            .all(|row| !row.part().starts_with("link group receive")),
        "an on-use plan lays out no buffer of a group: {plan:?}"
    );
    let bytes = 2_048_usize.min(caps::PICO_MULTICAST_BATCH_BYTES);
    assert_eq!(plan.transport().groups_sized(), HeapGroups::sized(bytes));

    let none = ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("a plan");
    assert_eq!(
        none.transport().groups_sized(),
        HeapGroups::default(),
        "a config that names no group sizes none"
    );
}

/// The tokens of faces that went before each was retracted are owed apart from the sets those
/// faces gave back, a table of them lent at the open with a row for each row of the session's token
/// pool: a face owes apart only while its tokens hold a row of the pool, so the faces owing at
/// once are never more. A session of one face, whose one face never goes, is lent none.
#[cfg(all(
    wz_lent,
    feature = "liveliness",
    any(feature = "listen", feature = "group")
))]
#[test]
fn the_tokens_owed_apart_are_bounded_by_the_sessions_token_pool() {
    let many = ArenaPlan::of(
        &CoopConfig {
            max_faces: 3,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    let pools = many.peers().pools;
    assert_eq!(many.peers().owed_tokens(), pools.remote_decls);
    assert_eq!(row(&many, "owed tokens").count, pools.remote_decls);
    let one = ArenaPlan::of(
        &CoopConfig {
            max_faces: 0,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    assert_eq!(one.peers().sets(), 1, "CONTROL: the dial role's face alone");
    assert_eq!(one.peers().owed_tokens(), 0);
    assert!(
        one.rows().all(|row| row.part() != "owed tokens"),
        "a session of one face is lent no table of tokens owed"
    );
}

/// The round's tables are as many rows as the session's `DELIVERY_LANE_EVENTS` and
/// `DELIVERY_LANE_CALLBACKS` state and its longest key, two of it for a round of threads and one for
/// a round of one thread, each lowered with its limit, and are laid out right after the lane's area,
/// the order the open lends them in. A round of one thread keeps its records in itself and is laid
/// out no row of them. Turned red by a round of one thread lent two keys, or a row of records laid
/// out where the arena lends none.
#[cfg(wz_round)]
#[test]
fn the_plan_lays_out_the_rounds_tables_the_limits_state() {
    let built =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    assert_eq!(
        built.round(),
        RoundRowCounts {
            records: caps::DELIVERY_LANE_EVENTS,
            callbacks: caps::DELIVERY_LANE_CALLBACKS,
            longest_key: caps::MAX_KEYEXPR_BYTES,
        }
    );
    let lowered = lowered(|l| {
        l.select_delivery_lane_events(Quota::at_most(4))?;
        l.select_max_keyexpr_bytes(Quota::at_most(32))
    });
    let plan = ArenaPlan::of(&client_config(), &lowered).expect("lays an arena out");
    assert_eq!(plan.round().records, 4);
    assert_eq!(plan.round().longest_key, 32);
    // A build of the region's form keeps the round's tables in its region over these counts
    // (`StatePlaces::round`): its arena lays out no row of them.
    #[cfg(not(wz_lent))]
    assert!(plan
        .rows()
        .chain(built.rows())
        .all(|laid| !laid.part().starts_with("delivery")));
    #[cfg(wz_lent)]
    {
        let records = |plan: &ArenaPlan| {
            plan.rows()
                .find(|row| row.part() == "delivery records")
                .map(|row| row.count)
        };
        let lent = |count: usize| (crate::round::RECORD_BYTES != 0).then_some(count);
        assert_eq!(records(&built), lent(caps::DELIVERY_LANE_EVENTS));
        assert_eq!(
            row(&built, "delivery callbacks").count,
            caps::DELIVERY_LANE_CALLBACKS
        );
        assert_eq!(records(&plan), lent(4));
        assert_eq!(row(&plan, "delivery keys").count, 1);
        let keys =
            if <crate::form::CoopForm as wz_session_core::row_callback::ThreadForm>::OTHER_THREADS {
                2
            } else {
                1
            };
        assert_eq!(row(&plan, "delivery keys").entry_bytes, 32 * keys);
        assert!(
            plan.reserved_bytes() < built.reserved_bytes(),
            "the lowered limits lower the arena"
        );
    }
}

/// The plan lays out no delivery area: every record is read where it lies, so the plan has no lane
/// and no flag of one, and the round's tables are laid out next to each other, the round itself
/// after them, one of it where the open places the round in the arena; none of them where the build
/// fixes the session's shape and the round and its tables lie in its region (`StatePlaces`).
/// Turned red by a plan that reserves the area again, that lays out no place for the round the open
/// places in the arena (`lend_session`), or a row of the round the region holds.
#[cfg(wz_round)]
#[test]
fn the_plan_lays_out_no_delivery_lane() {
    let built =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    let parts: Vec<&str> = built.rows().map(|row| row.part()).collect();
    assert!(!parts.contains(&"delivery lane"));
    assert!(!parts.contains(&"delivery lane flag"));
    // A round of one thread keeps its records in itself, and is laid out no row of them; a round
    // the region holds is laid out no place either.
    // A build of the region's form keeps the round and its tables in its region
    // (`StatePlaces::round`), and its arena lays out none of them.
    #[cfg(not(wz_lent))]
    assert!(parts.iter().all(|part| !part.starts_with("delivery")));
    #[cfg(wz_lent)]
    {
        let tables: Vec<&str> = [
            "delivery records",
            "delivery callbacks",
            "delivery keys",
            "delivery round",
        ]
        .into_iter()
        .filter(|part| crate::round::RECORD_BYTES != 0 || *part != "delivery records")
        .collect();
        let first = parts
            .iter()
            .position(|part| *part == tables[0])
            .expect("CONTROL: the round's tables are laid out");
        assert_eq!(parts[first..first + tables.len()], tables[..]);
        let round = row(&built, "delivery round");
        assert_eq!(
            (round.count, round.entry_bytes),
            (1, core::mem::size_of::<crate::round::Round>())
        );
    }
}

/// A build that puts nothing in the round (`wz_round`) lays out none of it: no records, no
/// callbacks, no keys and no round, however many the limits state. The CONTROL is the router's
/// lend, which every plan of a build that lays its session out at the open lays out; a build that
/// does not keeps what it has in its region, and its arena holds no part of a round to look for,
/// nor does one whose tables take their memory on use, whose places lie in its own state.
/// Turned red by a plan that still lays out a part of the round where the open places none.
#[cfg(all(not(wz_round), wz_lent))]
#[test]
fn a_build_that_puts_nothing_in_the_round_lays_out_none_of_it() {
    let built =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    let parts: Vec<&str> = built.rows().map(|row| row.part()).collect();
    assert!(
        parts.contains(&"router lend"),
        "CONTROL: the plan lays its parts out"
    );
    for part in [
        "delivery records",
        "delivery callbacks",
        "delivery keys",
        "delivery round",
    ] {
        assert!(!parts.contains(&part), "{part}");
    }
}

/// The plan lays out one place for each step lend the open places in the arena
/// (`crate::engine::StepPlaces`): the registry's and the reassembly Router's, a cell each, and no
/// registry's where the read steps its one link itself and dispatches under the session's lock;
/// none where the build fixes the session's shape and the places lie in its region
/// (`StatePlaces::steps`). Turned red by a plan that leaves a lend out, whose open would place it
/// past what the arena has, or that reserves one the open never places, which lending every row
/// would leave empty.
#[test]
fn the_plan_lays_out_the_places_the_session_lends_in_for_a_step() {
    let built =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    #[cfg(any(not(wz_lent), not(wz_round)))]
    assert!(
        built.rows().all(|row| row.part() != "registry lend"),
        "a read that steps its one link, or a region, lends no registry from the arena"
    );
    #[cfg(not(wz_lent))]
    assert!(
        built.rows().all(|row| row.part() != "router lend"),
        "the region holds the Router's place"
    );
    #[cfg(wz_lent)]
    let lends: &[(&str, usize)] = &[
        #[cfg(wz_round)]
        ("registry lend", crate::engine::REGISTRY_LEND_BYTES),
        ("router lend", crate::engine::ROUTER_LEND_BYTES),
    ];
    #[cfg(wz_lent)]
    for &(part, bytes) in lends {
        let laid = row(&built, part);
        assert_eq!((laid.count, laid.entry_bytes), (1, bytes), "{part}");
    }
}

/// The faces' rooms lie in the arena: their places, a place for each set of face tables, are rows
/// of the plan the limits lay out, and the rooms themselves, whose size is the stack's waits', a
/// row the open lays out over the links (`lay_out_open`). Turned red by a plan that leaves either
/// out, whose open would place it past what the arena has, or that lays the rooms out before the
/// open knows the stack. A session whose tables take their memory on use holds its rooms in an
/// allocation of their own, and its open lays out no row of them (`tests::on_use`).
#[test]
fn the_plan_lays_out_the_faces_rooms_and_their_places() {
    let config = CoopConfig {
        max_faces: BESIDE_DIAL,
        ..client_config()
    };
    let limits = ArenaPlan::of(&config, &SessionLimits::defaults()).expect("lays an arena out");
    // A build of the region's form keeps its one set's place in its region (`StatePlaces::rooms`).
    #[cfg(wz_lent)]
    {
        let places = row(&limits, "room places");
        assert_eq!(
            (places.count, places.entry_bytes),
            (limits.peers().sets(), crate::engine::ROOM_PLACE_BYTES)
        );
    }
    #[cfg(not(wz_lent))]
    assert!(limits.rows().all(|laid| laid.part() != "room places"));
    assert!(
        limits.rows().all(|laid| laid.part() != "link rooms"),
        "the limits alone do not know the rooms' size"
    );
    let open = sim_plan(&config).expect("the build's limits lay an arena out");
    #[cfg(not(wz_on_use))]
    {
        let rooms = row(&open, "link rooms");
        let bytes = crate::engine::link_rooms_bytes::<SimLinks>();
        assert!(bytes > 0, "CONTROL: the rooms take bytes");
        assert_eq!((rooms.count, rooms.entry_bytes), (1, bytes));
    }
    #[cfg(wz_on_use)]
    assert!(open.rows().all(|laid| laid.part() != "link rooms"));
}

/// The key arena is the `KEY_ARENA_BYTES` the session's limits state, one area with its state: a
/// lowered value lowers it, and one over the build's refuses the plan, naming the limit and both
/// values.
#[test]
fn the_plan_lays_out_the_key_arena_the_limits_state() {
    let built =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    assert_eq!(
        built.key_bytes(),
        SessionLimits::defaults().key_arena_bytes()
    );
    let lowered = lowered(|l| l.select_key_arena_bytes(512));
    let plan = ArenaPlan::of(&client_config(), &lowered).expect("lays an arena out");
    assert_eq!(plan.key_bytes(), 512);
    // The key arena of a build of the region's form lies in its region, held to the limit by the
    // bytes it is opened with (`StateRegion::place`): its arena lays out no row of it.
    #[cfg(wz_lent)]
    {
        use wz_session_core::key_arena::KeySpace;

        assert_eq!(row(&built, "key arena").count, 1);
        assert_eq!(
            Some(row(&built, "key arena").entry_bytes),
            KeySpace::span_bytes(built.key_bytes())
        );
        assert_eq!(
            Some(row(&plan, "key arena").entry_bytes),
            KeySpace::span_bytes(512)
        );
        assert!(plan.reserved_bytes() < built.reserved_bytes());
    }
    #[cfg(not(wz_lent))]
    assert!(built.rows().all(|laid| laid.part() != "key arena"));
    let over = caps::KEY_ARENA_BYTES + 1;
    let mut raised = SessionLimits::defaults();
    if raised.select_key_arena_bytes(over).is_ok() {
        assert_eq!(
            ArenaPlan::of(&client_config(), &raised),
            Err(ArenaRefused::Limit {
                limit: ArenaLimit::KeyArenaBytes,
                why: UnlentRows::OverCeiling {
                    value: over,
                    ceiling: caps::KEY_ARENA_BYTES,
                },
            })
        );
    }
}

/// The plan lends each keyed row of the session at the lent policy's size, which keeps the place
/// of its key and not its text: a subscription's row and a face's peer tables are shorter than the
/// static policy's, whose rows keep a key of `MAX_KEYEXPR_BYTES` inline, and the text of every key
/// lies in the plan's one key arena row. A build of the region's form lends none of those rows
/// from its arena (`crate::region::StateRegion`).
#[cfg(wz_lent)]
#[test]
fn the_plans_keyed_rows_keep_a_keys_place_and_not_its_text() {
    use wz_session_core::bounded::Static;
    use wz_session_core::id_map::{PeerAliases, PeerDeclarations};
    use wz_session_core::key_arena::KeyRef;
    use wz_session_core::pubsub::SubscriberTable;
    use wz_session_core::sink::BoxedSink;

    let plan =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    assert_eq!(
        row(&plan, "session tables").entry_bytes,
        crate::engine::CoopTables::arena_bytes(&plan.tables()).expect("within the address space"),
        "the subscribers are rows of the session's one table set"
    );
    assert_eq!(row(&plan, "key arena").count, 1, "one area for every key");
    // A key of the static policy is its text and its length; a place is a few words.
    if caps::MAX_KEYEXPR_BYTES >= 2 * core::mem::size_of::<KeyRef>()
        && caps::MAX_PEER_KEYEXPR_ALIASES > 0
        && caps::MAX_REMOTE_DECLS > 0
    {
        const {
            assert!(
                SubscriberTable::<BoxedSink, Lent>::ROW_BYTES
                    < SubscriberTable::<BoxedSink, Static>::ROW_BYTES
            );
        }
        assert!(
            core::mem::size_of::<PeerAliases<Lent>>() < core::mem::size_of::<PeerAliases<Static>>()
        );
        assert!(
            core::mem::size_of::<PeerDeclarations<Lent>>()
                < core::mem::size_of::<PeerDeclarations<Static>>()
        );
    }
}

/// A listener lays out the gets and the peer tables of a face for each face it admits, a handshake
/// among them, and for the dial role only when it dials; the buffers of a link for each of those
/// and for each handshake it may take off its port besides; and the application's tables once,
/// however many faces it holds.
#[cfg(feature = "listen")]
#[test]
fn a_listener_lays_out_the_gets_of_each_face_it_admits() {
    let dial = ArenaPlan::of(
        &CoopConfig {
            max_faces: 0,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    // Two handshakes at once where the build admits them: a build at a preset of one admits one.
    let handshakes = caps::MAX_ACCEPT_PENDING.min(2);
    let listening = ArenaPlan::of(
        &CoopConfig {
            listen: vec!["tcp/127.0.0.1:0".to_owned()],
            max_faces: 3,
            accept_pending: handshakes,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    // The gets pending on the session's own queryables are held apart from every face's, and what a
    // face's peer writes is held once for each face, never for the session's own gets: counted
    // in every form, and laid out as rows where the arena lends them (`wz_lent`).
    let own = usize::from(cfg!(feature = "local-queryable"));
    if cfg!(feature = "query") {
        assert_eq!(listening.gets().tables, 3 + own);
    }
    assert_eq!(listening.peers().tables, 3);
    assert!(dial.peers().dial && !listening.peers().dial);
    assert_eq!(link_places(&listening), 3 + handshakes);
    assert_eq!(link_receive_buffers(&dial), 1);
    assert_eq!(
        dial.gets().rows.queries,
        if cfg!(feature = "query") {
            caps::MAX_PENDING_QUERIES
        } else {
            0
        },
        "a build that asks no query lends its gets no row"
    );
    #[cfg(wz_lent)]
    {
        // A build that asks no query lays out no table of them.
        if cfg!(feature = "query") {
            assert_eq!(row(&dial, "pending gets").count, 1 + own);
            assert_eq!(row(&listening, "pending gets").count, 3 + own);
            assert_eq!(
                row(&listening, "pending gets").entry_bytes,
                row(&dial, "pending gets").entry_bytes,
                "every face's table is the same"
            );
        } else {
            assert!(
                dial.rows().all(|row| row.part() != "pending gets"),
                "a build that asks no query lays out no table of gets"
            );
        }
        assert_eq!(row(&dial, "peer tables").count, 1);
        assert_eq!(row(&listening, "peer tables").count, 3);
        assert_eq!(
            row(&listening, "peer tables").entry_bytes,
            row(&dial, "peer tables").entry_bytes,
            "every face's peer tables are the same"
        );
        assert_eq!(
            row(&listening, "link receive buffers").count,
            pooled(caps::RX_POOL_BUFFERS, 3 + handshakes),
            "the links share a pool of receive buffers"
        );
        assert_eq!(
            row(&listening, "session tables"),
            row(&dial, "session tables"),
            "the application's tables are held once"
        );
    }
}

/// The dial role's face is lent a link's buffers and a face's tables only when the session dials:
/// a listener that lists an endpoint lays out one link and one face more than the same listener
/// with none, and a session that lists neither an endpoint nor a port still lays the dial role's
/// out, as its open tries to dial (and fails for want of an endpoint, as before).
#[cfg(feature = "listen")]
#[test]
fn the_dial_roles_link_and_face_are_laid_out_only_for_a_session_that_dials() {
    // Two handshakes at once where the build admits them: a build at a preset of one admits one.
    let handshakes = caps::MAX_ACCEPT_PENDING.min(2);
    let listener = |endpoints: Vec<String>| CoopConfig {
        endpoints,
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        max_faces: 3,
        accept_pending: handshakes,
        ..client_config()
    };
    let plan = |config: &CoopConfig| {
        ArenaPlan::of(config, &SessionLimits::defaults()).expect("lays an arena out")
    };
    let only = listener(Vec::new());
    let dialling = listener(vec!["tcp/127.0.0.1:7447".to_owned()]);
    assert!(!crate::arena::dials(&only) && crate::arena::dials(&dialling));
    let (only, dialling) = (plan(&only), plan(&dialling));
    let own = usize::from(cfg!(feature = "local-queryable"));
    assert_eq!(link_places(&only), 3 + handshakes);
    assert_eq!(link_places(&dialling), 1 + 3 + handshakes);
    assert_eq!((only.peers().tables, only.gets().tables), (3, 3 + own));
    assert_eq!(
        (dialling.peers().tables, dialling.gets().tables),
        (1 + 3, 1 + 3 + own)
    );
    assert!(dialling.peers().dial && !only.peers().dial);
    // The bytes are the arena's, which lays a face's tables out only where it lends them.
    #[cfg(not(wz_on_use))]
    assert!(
        only.reserved_bytes() < dialling.reserved_bytes(),
        "the listener that dials nothing reserves less"
    );
    let nothing = CoopConfig {
        max_faces: 0,
        ..client_config()
    };
    assert!(
        crate::arena::dials(&nothing),
        "its open tries the dial role"
    );
    assert_eq!(link_receive_buffers(&plan(&nothing)), 1);
}

/// Each face's peer tables are lent the values of their limits the open resolved, the build's for a
/// session that states none, the `Final`s none in a build without `queryable`; a limit lowered at
/// the open lowers the row where the build stages what the limit sizes. The reply stage is lent no
/// row in any build: the engine's queryable answers into a stage of its own, and a reply limit over
/// the build's still refuses the open by its name.
#[test]
fn each_faces_peer_tables_take_the_values_the_open_resolved() {
    let built =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    let rows = built.peers().rows;
    assert_eq!(rows.pending_declares, caps::MAX_PENDING_DECLARES);
    let answers = cfg!(feature = "queryable");
    assert_eq!(
        (rows.replies, rows.reply_bytes, rows.finals),
        (0, 0, if answers { caps::MAX_PENDING_FINALS } else { 0 })
    );
    let mut over = SessionLimits::defaults();
    // A build that sizes the stage by the limit has no value over it in its domain.
    if answers
        && over
            .select_max_pending_replies(Quota::at_most(caps::MAX_PENDING_REPLIES + 1))
            .is_ok()
    {
        assert_eq!(
            ArenaPlan::of(&client_config(), &over),
            Err(ArenaRefused::Limit {
                limit: ArenaLimit::MaxPendingReplies,
                why: UnlentRows::OverCeiling {
                    value: caps::MAX_PENDING_REPLIES + 1,
                    ceiling: caps::MAX_PENDING_REPLIES,
                },
            }),
            "a reply limit over the build's refuses the open"
        );
    }
    let lowered = lowered(|l| l.select_max_pending_declares(Quota::at_most(1)));
    let at_one = ArenaPlan::of(&client_config(), &lowered).expect("lays an arena out");
    assert_eq!(at_one.peers().rows.pending_declares, 1);
    // A build of the region's form lends no peer tables from its arena: its one face's lie in the
    // region (`crate::region::StateRegion`), held to the limit by the tables themselves.
    #[cfg(wz_lent)]
    {
        use wz_session_core::peer_tables::PeerTables;

        let tables = |plan: &ArenaPlan| row(plan, "peer tables").entry_bytes;
        for plan in [&built, &at_one] {
            assert_eq!(
                Some(tables(plan)),
                PeerTables::<Lent>::arena_bytes(plan.peers().rows),
                "the row is what the tables of the rows the open resolved take"
            );
        }
        // `MAX_PENDING_DECLARES` sizes the answers staged for a peer's Interests
        // (`interest-answer`) and for its liveliness Interests (`liveliness`): a build of neither
        // stages none, and its row does not move with the limit.
        #[cfg(any(wz_interest_answer, feature = "liveliness"))]
        assert!(
            tables(&at_one) < tables(&built),
            "the staging lent fewer rows"
        );
    }
    #[cfg(not(wz_lent))]
    assert!(at_one.rows().all(|laid| laid.part() != "peer tables"));
}

/// A plan lays out the pool of its peers' interests only where the build keeps their rows
/// (`KEEPS_INTEREST_ROWS`): one area of what lending them takes in a build that keeps a peer's
/// Interest (`interest-future`), and no row in one that keeps none, as the zenoh-pico preset
/// builds a peer, whose pools lend the interests nothing. For a client's one face and for faces
/// that share the pools. Turned red by a row laid out for interests the pools do not keep (the
/// `KEEPS_INTEREST_ROWS` of `ArenaPlan::lay_out`), or by none laid out where they keep them.
#[cfg(wz_lent)]
#[test]
fn the_peers_interest_pool_is_laid_out_only_where_the_build_keeps_their_rows() {
    interest_pool_laid_as_kept(&client_config());
    #[cfg(any(feature = "listen", feature = "group"))]
    interest_pool_laid_as_kept(&CoopConfig {
        max_faces: 3,
        ..client_config()
    });
    #[cfg(wz_interest_future)]
    {
        let plan =
            ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
        assert!(
            row(&plan, "peer interest pool")
                .bytes()
                .is_some_and(|bytes| bytes > 0),
            "a build that keeps a peer's Interest keeps its rows"
        );
    }
}

/// The rows the plan of `config` lays out for its peers' interests: one area of the bytes lending
/// them takes where the build keeps them, and none, of a pool that lends nothing, where it does
/// not.
#[cfg(wz_lent)]
fn interest_pool_laid_as_kept(config: &CoopConfig) {
    use wz_session_core::peer_tables::KEEPS_INTEREST_ROWS;

    let plan = ArenaPlan::of(config, &SessionLimits::defaults()).expect("lays an arena out");
    let lent = plan
        .peers()
        .pools
        .interest_bytes()
        .expect("within the address space");
    let laid: Vec<(usize, usize)> = plan
        .rows()
        .filter(|row| row.part() == "peer interest pool")
        .map(|row| (row.count, row.entry_bytes))
        .collect();
    if KEEPS_INTEREST_ROWS {
        assert_eq!(
            laid,
            [(1, lent)],
            "one area of what lending the interests takes"
        );
    } else {
        assert_eq!(
            lent, 0,
            "a build that keeps no interest of a peer lends them nothing"
        );
        assert!(laid.is_empty(), "and lays out no row of them: {laid:?}");
    }
}

/// The pools of what the faces' peers write hold the fewer of the session's limit and what the
/// faces could hold together, each at the bound of one peer: a session of one face lends what that
/// face's tables held, a listener of four lends four faces' worth, and a session limit lowered at
/// the open lowers its pool and no other, the faces' own tables untouched. The arena lays the
/// lowered pool out in fewer bytes where it lends the pools; where the tables take their memory on
/// use the pools are counted and the plan lays out no row of them.
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn the_pools_hold_the_fewer_of_the_sessions_limit_and_what_its_faces_could() {
    let one = ArenaPlan::of(
        &CoopConfig {
            max_faces: 0,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    let four = ArenaPlan::of(
        &CoopConfig {
            max_faces: 3,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    let face = |each: usize, session: usize, sets: usize| (each * sets).min(session);
    for (plan, sets) in [(&one, 1), (&four, 4)] {
        let pools = plan.peers().pools;
        assert_eq!(
            (pools.remote_decls, pools.aliases, pools.interests),
            (
                face(caps::MAX_REMOTE_DECLS, caps::SESSION_MAX_REMOTE_DECLS, sets),
                face(
                    caps::MAX_PEER_KEYEXPR_ALIASES,
                    caps::SESSION_MAX_PEER_KEYEXPR_ALIASES,
                    sets
                ),
                face(
                    caps::MAX_INBOUND_SUB_INTERESTS,
                    caps::SESSION_MAX_INBOUND_SUB_INTERESTS,
                    sets
                ),
            ),
            "a session of {sets} faces"
        );
    }
    if caps::MAX_REMOTE_DECLS < 2 || caps::SESSION_MAX_REMOTE_DECLS < 2 {
        // A pool of one row cannot be lowered and still hold one.
        return;
    }
    let lowered = lowered(|l| l.select_session_max_remote_decls(Quota::at_most(1)));
    let at_one = ArenaPlan::of(
        &CoopConfig {
            max_faces: 3,
            ..client_config()
        },
        &lowered,
    )
    .expect("lays an arena out");
    assert_eq!(at_one.peers().pools.remote_decls, 1);
    assert_eq!(
        (at_one.peers().pools.aliases, at_one.peers().rows),
        (four.peers().pools.aliases, four.peers().rows),
        "the other pools and the faces' tables are untouched"
    );
    #[cfg(wz_lent)]
    assert!(
        row(&at_one, "peer declaration pools").entry_bytes
            < row(&four, "peer declaration pools").entry_bytes,
        "the declarations' pools lent fewer rows"
    );
    #[cfg(wz_on_use)]
    assert!(
        at_one
            .rows()
            .chain(four.rows())
            .all(|row| row.part() != "peer declaration pools"),
        "the pools are counted, not laid out"
    );
}

/// A pool names its rows by `u16`: a count past `MAX_POOL_ROWS` refuses the open by the limit
/// that set it, the session's for a pool of many faces and the face's for a pool of one, and a
/// count at it is lent.
#[test]
fn a_pool_past_what_a_u16_names_refuses_the_open_by_its_limit() {
    use crate::arena::kind_rows;
    use wz_session_core::row_pool::MAX_POOL_ROWS;
    let over = |limit| {
        Err(ArenaRefused::Limit {
            limit,
            why: UnlentRows::OverCeiling {
                value: MAX_POOL_ROWS + 1,
                ceiling: MAX_POOL_ROWS,
            },
        })
    };
    let (face, session) = (
        ArenaLimit::MaxRemoteDecls,
        ArenaLimit::SessionMaxRemoteDecls,
    );
    assert_eq!(
        kind_rows(2, (face, MAX_POOL_ROWS), (session, MAX_POOL_ROWS + 1)),
        over(session),
        "the session's limit sets a pool of two faces"
    );
    assert_eq!(
        kind_rows(1, (face, MAX_POOL_ROWS + 1), (session, usize::MAX)),
        over(face),
        "the face's bound sets a pool of one face"
    );
    assert_eq!(
        kind_rows(3, (face, 16), (session, MAX_POOL_ROWS)),
        Ok(48),
        "under both"
    );
    assert_eq!(
        kind_rows(3, (face, MAX_POOL_ROWS), (session, MAX_POOL_ROWS)),
        Ok(MAX_POOL_ROWS),
        "at the most a u16 names"
    );
}

/// A session that listens reserves the places of the droppable publishes it keeps for its other
/// faces: `HANDED_LEG_BYTES` cut into places of its links' batch, with their flags, under the
/// build's `held-faces` value of `held-publish-drop`, and none under `every-face`. Turned red
/// by places sized by anything but the links' batch, or reserved when the policy keeps none.
#[cfg(all(feature = "listen", wz_round, not(wz_on_use)))]
#[test]
fn a_listening_session_reserves_places_for_the_publishes_it_keeps() {
    use wz_session_core::policy::HeldPublishDrop;

    let config = CoopConfig {
        max_faces: 2,
        ..client_config()
    };
    let plan = ArenaPlan::of(&config, &SessionLimits::defaults()).expect("lays an arena out");
    let batch = row(&plan, "link receive buffers").entry_bytes;
    let places = row(&plan, "handed leg places");
    assert_eq!(places.entry_bytes, batch, "a place is a batch long");
    let expected = match SessionPolicy::defaults().held_publish_drop() {
        HeldPublishDrop::HeldFaces => caps::HANDED_LEG_BYTES / batch,
        HeldPublishDrop::EveryFace => 0,
    };
    assert_eq!(places.count, expected);
    assert_eq!(row(&plan, "handed leg flags").count, expected);
}

/// Where the tables take their memory on use, a listening session lays out no row of the publishes
/// it keeps, and its table keeps as many as the lent form reserves places for, each a links' batch
/// long, and none past them. Turned red by a plan that still lays the handed rows out on use, or a
/// table counted or sized to anything but the lent form's places.
#[cfg(all(feature = "listen", wz_round, wz_on_use))]
#[test]
fn an_on_use_session_counts_the_publishes_it_keeps_and_lays_out_none() {
    use crate::arena::DroppedOn;
    use wz_session_core::policy::HeldPublishDrop;
    use wz_session_core::publish_options::PublishOptions;

    let config = CoopConfig {
        max_faces: 2,
        ..client_config()
    };
    let plan = ArenaPlan::of(&config, &SessionLimits::defaults()).expect("lays an arena out");
    for part in ["handed leg places", "handed leg flags", "handed legs"] {
        assert!(
            plan.rows().all(|row| row.part() != part),
            "an on-use plan lays out no row of {part}"
        );
    }
    let batch = plan.link_bytes();
    let expected = match SessionPolicy::defaults().held_publish_drop() {
        HeldPublishDrop::HeldFaces => caps::HANDED_LEG_BYTES / batch,
        HeldPublishDrop::EveryFace => 0,
    };
    let mut handed = plan
        .transport()
        .counted()
        .expect("the allocator has the count")
        .handed;
    // A publish whose key and payload fill a batch fits a place; one a byte longer does not.
    let whole = vec![0u8; batch - 1];
    let longer = vec![0u8; batch];
    assert!(
        !handed.keep("k", &longer, &PublishOptions::put(), DroppedOn::none(0)),
        "a publish longer than a place is not kept"
    );
    for kept in 0..expected {
        assert!(
            handed.keep("k", &whole, &PublishOptions::put(), DroppedOn::none(0)),
            "publish {kept} of {expected} is kept"
        );
    }
    assert!(
        !handed.keep("k", b"x", &PublishOptions::put(), DroppedOn::none(0)),
        "none past the places the lent form reserves"
    );
}

/// A session that listens and sends each face its own leg (`direct`) reserves no place for a
/// handed publish, whatever `held-publish-drop` says: a leg dropped is dropped on its own face,
/// and no other face is owed it. The CONTROL is the links' receive buffers, which it reserves.
/// Turned red by the handed legs' rows laid out in a build that reads its faces where they lie.
#[cfg(all(feature = "listen", not(wz_round)))]
#[test]
fn a_session_that_sends_each_face_its_own_leg_reserves_no_handed_places() {
    let config = CoopConfig {
        max_faces: 2,
        ..client_config()
    };
    let plan = ArenaPlan::of(&config, &SessionLimits::defaults()).expect("lays an arena out");
    assert!(
        link_receive_buffers(&plan) > 0,
        "CONTROL: the links hold buffers"
    );
    for part in ["handed leg places", "handed leg flags", "handed legs"] {
        assert!(
            plan.rows().all(|row| row.part() != part),
            "no row of {part}"
        );
    }
}

/// The session is lent one pool of reassembly buffers its faces share, as many as its
/// `REASSEMBLY_CHAINS` however many links and faces the session may hold, each as long as the
/// session's `PICO_FRAG_MAX_BYTES`: the build's count and length for a session that states
/// neither, the count and the length a session lowers them to, no buffer for a session that states
/// none, and a value over the build's refuses the plan under its own name. A report reads the same
/// count (`link_buffers`). Turned red by a table laid out at the build's count whatever the
/// session states, or one that grows with the links or the faces. A session whose tables take
/// their memory on use is lent no table, each chain taking a buffer of its own (`tests::on_use`).
#[cfg(not(wz_on_use))]
#[test]
fn the_session_is_lent_one_table_of_reassembly_buffers_of_the_snapshots_count_and_length() {
    let config = CoopConfig {
        max_faces: BESIDE_DIAL,
        ..client_config()
    };
    let built = ArenaPlan::of(&config, &SessionLimits::defaults()).expect("lays an arena out");
    let chains = caps::REASSEMBLY_CHAINS;
    assert_eq!(row(&built, "reassembly buffers").count, chains);
    assert_eq!(
        row(&built, "reassembly buffers").entry_bytes,
        caps::PICO_FRAG_MAX_BYTES
    );
    assert_eq!(built.reassembly(), (caps::PICO_FRAG_MAX_BYTES, chains));
    let one_link = ArenaPlan::of(
        &CoopConfig {
            max_faces: 0,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    assert_eq!(
        one_link.reassembly(),
        built.reassembly(),
        "the pool is the same whatever the faces"
    );
    let lowered_bytes = lowered(|l| l.select_pico_frag_max_bytes(Quota::at_most(1024)));
    let plan = ArenaPlan::of(&config, &lowered_bytes).expect("lays an arena out");
    assert_eq!(row(&plan, "reassembly buffers").entry_bytes, 1024);
    let one = lowered(|l| l.select_reassembly_chains(Quota::at_most(1)));
    let plan = ArenaPlan::of(&config, &one).expect("lays an arena out");
    let stated = 1;
    assert_eq!(
        plan.reassembly(),
        (caps::PICO_FRAG_MAX_BYTES, stated),
        "the count the session states"
    );
    assert_eq!(row(&plan, "reassembly buffers").count, stated);
    assert_eq!(row(&plan, "reassembly flags").count, stated);
    assert_eq!(
        crate::arena::link_buffers(1, config.batch_size, &one).map(|buffers| buffers.chains),
        Ok(stated),
        "a report reads the plan's count"
    );
    let none = lowered(|l| l.select_reassembly_chains(Quota::at_most(0)));
    let plan = ArenaPlan::of(&config, &none).expect("lays an arena out");
    assert_eq!(
        plan.reassembly().1,
        0,
        "a session that states no chain is lent no buffer"
    );
    let over = caps::PICO_FRAG_MAX_BYTES + 1;
    let mut raised = SessionLimits::defaults();
    if raised
        .select_pico_frag_max_bytes(Quota::at_most(over))
        .is_ok()
    {
        assert_eq!(
            ArenaPlan::of(&config, &raised),
            Err(ArenaRefused::Limit {
                limit: ArenaLimit::PicoFragMaxBytes,
                why: UnlentRows::OverCeiling {
                    value: over,
                    ceiling: caps::PICO_FRAG_MAX_BYTES,
                },
            })
        );
    }
    let more = caps::REASSEMBLY_CHAINS + 1;
    let mut raised = SessionLimits::defaults();
    if raised
        .select_reassembly_chains(Quota::at_most(more))
        .is_ok()
    {
        let refused = ArenaRefused::Limit {
            limit: ArenaLimit::ReassemblyChains,
            why: UnlentRows::OverCeiling {
                value: more,
                ceiling: caps::REASSEMBLY_CHAINS,
            },
        };
        assert_eq!(ArenaPlan::of(&config, &raised), Err(refused));
        assert_eq!(
            crate::arena::link_buffers(1, config.batch_size, &raised).map(|buffers| buffers.chains),
            Err(refused),
            "a report is refused as the plan is"
        );
    }
}

/// The arena's reassembly buffers are the pool's count times a buffer's bytes, and the pool's rows
/// take the same span, for a session of no face beside its dial role's, of a few and of the
/// build's `MAX_FACES`. Turned red by a pool laid out for each face (`ArenaPlan::lay_out`).
#[cfg(not(wz_on_use))]
#[test]
fn the_arenas_reassembly_bytes_are_the_pool_times_a_buffer_whatever_the_faces() {
    let spans = |max_faces: usize| {
        let config = CoopConfig {
            max_faces,
            ..client_config()
        };
        let plan = ArenaPlan::of(&config, &SessionLimits::defaults()).expect("lays an arena out");
        let buffers = row(&plan, "reassembly buffers");
        assert_eq!(
            buffers.bytes(),
            caps::REASSEMBLY_CHAINS.checked_mul(caps::PICO_FRAG_MAX_BYTES),
            "{max_faces} faces"
        );
        (buffers.span(), row(&plan, "reassembly flags").span())
    };
    let alone = spans(0);
    let most = if crate::arena::TAKES_FACES {
        caps::MAX_FACES
    } else {
        0
    };
    for max_faces in [BESIDE_DIAL, most] {
        assert_eq!(spans(max_faces), alone, "{max_faces} faces");
    }
}

/// A session whose config states one reassembly buffer rejoins one chain at a time: a chain of
/// the other reliability that starts while the first is open is refused as pool exhaustion and
/// counted by the session's staging, and once the first has rejoined its message and given its
/// buffer back the next chain begins, uncounted. The CONTROL is a session at the build's count,
/// where the same second chain begins. Turned red by an open that lends the table at the build's
/// count whatever the config states, or a refusal the staging does not count.
#[test]
fn a_session_rejoins_as_many_chains_at_once_as_its_config_states() {
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::{Fragment, IngestOutcome, RefuseReason};

    /// One fragment of the chain of `reliable` at `sn`, the last of it where `more` is `0`,
    /// rejoined by the session's Router.
    fn ingest(engine: &SimEngine, reliable: bool, sn: u64, more: u8) -> IngestOutcome {
        engine.with_chain_router(|reassembly, now_ms| {
            reassembly.ingest(
                Fragment {
                    peer_key: &[0x5a; 16],
                    reliable,
                    sn,
                    more,
                    payload: b"part",
                    priority: Priority::DEFAULT,
                    markers: FragmentMarkers::NONE,
                },
                wz_session_core::sn::mask_from_res(0x02),
                now_ms,
                |_| {},
            )
        })
    }
    /// The chains the session's staging refused a buffer to.
    fn refused(engine: &SimEngine) -> u64 {
        engine.with_chain_router(|reassembly, _| reassembly.staging().refused())
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        // A router stand-in serves one session, so each session below dials one of its own.
        let router = sim.stand_in(CatchAll::None);
        let one = open_under(
            &sim,
            lowered(|l| l.select_reassembly_chains(Quota::at_most(1))),
        );
        assert_eq!(ingest(&one, true, 1, 1), IngestOutcome::Begun);
        assert_eq!(
            ingest(&one, false, 1, 1),
            IngestOutcome::Refused(RefuseReason::PoolExhausted),
            "the one buffer is the open chain's"
        );
        assert_eq!(refused(&one), 1, "the refused chain is counted");
        assert_eq!(ingest(&one, true, 2, 0), IngestOutcome::Reassembled);
        assert_eq!(
            ingest(&one, false, 2, 1),
            IngestOutcome::Begun,
            "the buffer given back serves the next chain"
        );
        assert_eq!(refused(&one), 1, "a chain served counts nothing");
        drop(one);
        drop(router);
        if caps::REASSEMBLY_CHAINS >= 2 {
            let _router = sim.stand_in(CatchAll::None);
            let built = sim.open(sim.config());
            assert_eq!(ingest(&built, true, 1, 1), IngestOutcome::Begun);
            assert_eq!(
                ingest(&built, false, 1, 1),
                IngestOutcome::Begun,
                "CONTROL: at the build's count the second chain has a buffer"
            );
            assert_eq!(refused(&built), 0);
        }
    });
}

/// Each get the session holds pending, a query's or a liveliness snapshot's, is a row of the
/// session's tables, and each reply a get holds back a row of the tables' held replies: the plan
/// lends the tables a row of each for every get and reply the limits admit at once, and lays out no
/// table of a get's own apart from them. Turned red by a plan that lends the tables no row of a
/// get (the snapshots' left out), or that lays out the ends of legs, their callbacks or the held
/// replies as parts of their own again.
#[cfg(feature = "query")]
#[test]
fn the_tables_hold_a_row_for_each_get_and_each_held_reply() {
    let plan = ArenaPlan::of(
        &CoopConfig {
            max_faces: BESIDE_DIAL,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("lays an arena out");
    let tables = plan.tables();
    let snapshots = if cfg!(feature = "liveliness-get") {
        caps::MAX_PENDING_LIVELINESS_GETS
    } else {
        0
    };
    assert_eq!(
        (tables.pending_queries, tables.pending_snapshots),
        (caps::MAX_PENDING_QUERIES, snapshots),
        "a row of the tables for each query and each snapshot pending at once, each kind its own"
    );
    assert_eq!(tables.held_replies, plan.session().held_replies());
    assert_eq!(tables.held_replies, caps::MAX_PENDING_REPLIES);
    for part in ["ended legs", "leg callbacks", "held replies", "get plane"] {
        assert!(
            plan.rows().all(|laid| laid.part() != part),
            "no part of its own holds the {part}"
        );
    }
}

/// The queries held for their callbacks are the value of `MAX_PENDING_FINALS` the open resolved,
/// the build's for a session that states none.
#[cfg(feature = "queryable")]
#[test]
fn the_plan_holds_the_queries_its_limit_resolves() {
    let built =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    assert_eq!(built.held_queries(), caps::MAX_PENDING_FINALS);
    let lowered = lowered(|l| l.select_max_pending_finals(Quota::at_most(1)));
    let at_one = ArenaPlan::of(&client_config(), &lowered).expect("lays an arena out");
    assert_eq!(at_one.held_queries(), 1);
}

/// The Finals held for those queries and the requests a dispatch refused lie in rows of the
/// arena, one of each for each query the session holds at once, as its limit resolves it, where
/// the arena lends them; a build of the region's form keeps them in its region
/// (`StatePlaces::tables`) and its arena lays out none. Turned red by rows sized by the build's
/// ceiling, by a plan that lends none, or by a region's plan that lends them again.
#[cfg(feature = "queryable")]
#[test]
fn the_plan_lends_a_row_of_held_and_refused_finals_for_each_query_held() {
    let lowered = lowered(|l| l.select_max_pending_finals(Quota::at_most(3)));
    let plan = ArenaPlan::of(&client_config(), &lowered).expect("lays an arena out");
    assert_eq!(plan.held_queries(), 3, "the limit is held either way");
    let finals: Vec<_> = plan
        .rows()
        .filter(|row| row.part().ends_with(" finals"))
        .map(|row| (row.part(), row.count, row.entry_bytes))
        .collect();
    #[cfg(not(wz_lent))]
    assert!(finals.is_empty(), "{finals:?}");
    #[cfg(wz_lent)]
    assert_eq!(
        finals,
        [
            (
                "held finals",
                3,
                core::mem::size_of::<crate::engine::FinalHold>()
            ),
            (
                "refused finals",
                3,
                core::mem::size_of::<crate::engine::RefusedFinal>()
            ),
        ]
    );
}

/// A build without queryables holds no query, so its plan lays out no row of Finals.
#[cfg(not(feature = "queryable"))]
#[test]
fn a_build_without_queryables_lays_out_no_row_of_finals() {
    let plan =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    assert!(plan.rows().all(|row| !row.part().ends_with(" finals")));
}

/// A config that states more faces than the session's `MAX_FACES`, or a listener more handshakes
/// than its `MAX_ACCEPT_PENDING`, is refused by the limit's name before any memory is asked, as is
/// one past the build's value; a session that only dials is not held to the handshakes' bound, as
/// it takes none. The CONTROL is the same config at the limit, which lays an arena out.
#[cfg(feature = "listen")]
#[test]
fn a_config_past_its_faces_or_handshakes_is_refused_by_name() {
    let listen = vec!["tcp/127.0.0.1:0".to_owned()];
    let two_faces = lowered(|l| l.select_max_faces(Quota::at_most(2)));
    assert_eq!(
        ArenaPlan::of(
            &CoopConfig {
                listen: listen.clone(),
                max_faces: 3,
                ..client_config()
            },
            &two_faces,
        ),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::MaxFaces,
            why: UnlentRows::OverCeiling {
                value: 3,
                ceiling: 2,
            },
        })
    );
    let at_two = ArenaPlan::of(
        &CoopConfig {
            listen: listen.clone(),
            max_faces: 2,
            ..client_config()
        },
        &two_faces,
    )
    .expect("CONTROL: the faces the session admits lay an arena out");
    assert_eq!(at_two.peers().tables, 2);

    let one_handshake = lowered(|l| l.select_max_accept_pending(Quota::at_most(1)));
    let listener = CoopConfig {
        listen,
        max_faces: 2,
        accept_pending: 2,
        ..client_config()
    };
    assert_eq!(
        ArenaPlan::of(&listener, &one_handshake),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::MaxAcceptPending,
            why: UnlentRows::OverCeiling {
                value: 2,
                ceiling: 1,
            },
        })
    );
    ArenaPlan::of(
        &CoopConfig {
            listen: Vec::new(),
            ..listener
        },
        &one_handshake,
    )
    .expect("a session that only dials takes no handshake");

    assert_eq!(
        ArenaPlan::of(
            &CoopConfig {
                max_faces: usize::MAX,
                ..client_config()
            },
            &SessionLimits::defaults(),
        ),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::MaxFaces,
            why: UnlentRows::OverCeiling {
                value: usize::MAX,
                ceiling: caps::MAX_FACES,
            },
        })
    );
}

/// The faces a test session takes beside its dial role's where the build takes any: none in a
/// build that holds its dial role's face alone, which refuses one more (`TAKES_FACES`).
const BESIDE_DIAL: usize = if crate::arena::TAKES_FACES { 2 } else { 0 };

/// A build without `listen` and `group` holds its dial role's face alone: its limits admit no
/// face beside it, whatever the session states, and a config that asks for one is refused by the
/// limit's name before any memory is asked. The CONTROL is the same config with none, which lays
/// out the dial role's one set of face tables.
///
/// Turned red by an `admitted_faces` that answers the session's `MAX_FACES` in such a build.
#[cfg(not(any(feature = "listen", feature = "group")))]
#[test]
fn a_session_that_only_dials_is_refused_a_face_beside_its_dial() {
    use crate::arena::admitted_faces;

    assert_eq!(admitted_faces(&SessionLimits::defaults()), Ok(0));
    assert_eq!(
        ArenaPlan::of(
            &CoopConfig {
                max_faces: 1,
                ..client_config()
            },
            &SessionLimits::defaults(),
        ),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::MaxFaces,
            why: UnlentRows::OverCeiling {
                value: 1,
                ceiling: 0,
            },
        })
    );
    let plan = ArenaPlan::of(
        &CoopConfig {
            max_faces: 0,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("CONTROL: the dial role's face alone lays an arena out");
    assert_eq!((plan.peers().tables, plan.peers().sets()), (1, 1));
    assert!(plan.peers().dial, "the one face is the dial role's");
}

/// The links' rows are what the open lends first: their tables take exactly the rows' spans, a
/// receive buffer of the batch and [`LINK_TX_SLOTS`] slots of it for each link the config admits,
/// and the rest of the plan fills the arena to its size, so the reservation is still the plan.
#[cfg(not(wz_on_use))]
#[test]
fn the_links_rows_are_lent_first_and_the_reservation_is_still_the_plan() {
    use crate::arena::LINK_TX_SLOTS;

    let config = CoopConfig {
        max_faces: BESIDE_DIAL,
        ..client_config()
    };
    let held = 1 + BESIDE_DIAL;
    let batch = usize::from(config.batch_size);
    let plan = ArenaPlan::of(&config, &SessionLimits::defaults()).expect("lays an arena out");
    assert_eq!(
        row(&plan, "link receive buffers").count,
        pooled(caps::RX_POOL_BUFFERS, held),
        "the links share a pool, of no more buffers than links"
    );
    assert_eq!(row(&plan, "link receive buffers").entry_bytes, batch);
    assert_eq!(link_places(&plan), held);
    assert_eq!(
        row(&plan, "link transmit slots").count,
        pooled(caps::TX_POOL_SLOTS, held),
        "the links share a pool of outbound slots, of no more than links"
    );
    assert_eq!(
        row(&plan, "link transmit slots").entry_bytes,
        LINK_TX_SLOTS * batch
    );
    let links: usize = plan
        .rows()
        .filter(|row| row.part().starts_with("link "))
        .map(|row| row.span().expect("within the address space"))
        .sum();
    let mut session =
        SessionArena::reserve(&plan, &AllocatorMemory).expect("the host has the memory");
    let mut lend = session.lender();
    let tables = plan.transport().links_from(&mut lend);
    lend.finish().expect("the plan lays the links out");
    assert_eq!(session.arena_mut().high_water(), links);
    for row in plan.rows().filter(|row| !row.part().starts_with("link ")) {
        let bytes = row.bytes().expect("within the address space");
        let _span: BoundedVec<u8, { usize::MAX }, Lent> = session
            .arena_mut()
            .lend(bytes)
            .expect("the arena is laid out for every row");
    }
    assert_eq!(
        Some(session.arena_mut().high_water()),
        plan.reserved_bytes(),
        "the links' rows and the others take the whole arena and no more"
    );
    let claimed: Vec<_> = (0..held)
        .map(|_| tables.claim().expect("a link's buffers"))
        .collect();
    assert!(
        tables.claim().is_none(),
        "a link past the config's has none"
    );
    drop(claimed);
    assert_eq!(tables.in_use(), 0);
}

/// A receive buffer lies behind the head that counts its holders, in one cell of the table the
/// open lends: the plan reads that cell as the buffer, the batch up to the next whole head, and
/// the head, a row each, so the buffers' row is the advertised batch wherever the batch is a whole
/// number of heads, and the links' rows' spans are what their lend takes for any batch. Turned red
/// by a buffers' row that counts the head into the batch, by no row of the heads, or by rows whose
/// spans leave out the bytes that align a head.
#[cfg(not(wz_on_use))]
#[test]
fn the_receive_rows_are_the_buffers_and_their_heads_and_take_what_the_cells_take() {
    use wz_session_core::byte_cells::CELL_HEAD;

    for batch in [1024_u16, 1000] {
        let config = CoopConfig {
            batch_size: batch,
            max_faces: BESIDE_DIAL,
            ..client_config()
        };
        let plan = ArenaPlan::of(&config, &SessionLimits::defaults()).expect("lays an arena out");
        let buffers = row(&plan, "link receive buffers");
        let heads = row(&plan, "link receive heads");
        assert_eq!(
            buffers.entry_bytes,
            usize::from(batch).next_multiple_of(CELL_HEAD),
            "a buffer of a batch of {batch}"
        );
        assert_eq!(
            (heads.count, heads.entry_bytes),
            (buffers.count, CELL_HEAD),
            "a head for each buffer"
        );
        let links: usize = plan
            .rows()
            .filter(|row| row.part().starts_with("link "))
            .map(|row| row.span().expect("within the address space"))
            .sum();
        let mut session =
            SessionArena::reserve(&plan, &AllocatorMemory).expect("the host has the memory");
        let mut lend = session.lender();
        let _tables = plan.transport().links_from(&mut lend);
        lend.finish().expect("the plan lays the links out");
        assert_eq!(
            session.arena_mut().high_water(),
            links,
            "the links' rows are what their lend takes, a batch of {batch}"
        );
    }
}

/// A link's actions and the two halves they hold (the link's own state and the session's kernel)
/// lie in the link's one cell of the session's table of actions: the dial role's link holds one,
/// and the link dialled again after the first is lost holds one, the lost link's given back first
/// with its halves, so a link made after the open takes no memory of the heap for them. The arena
/// holds one link, so a lost link whose cell is not given back leaves the next dial no cell.
/// Turned red by actions held on the heap, which take no cell of the table, or by a cell too small
/// for the halves beside the actions, which refuses the link.
/// A session whose tables take their memory on use lends its links no table (`tests::on_use`), and
/// one whose read steps each face's link itself holds the actions in the face's row (the test
/// below).
#[cfg(all(wz_round, not(wz_on_use)))]
#[test]
fn a_links_actions_and_halves_lie_in_its_cell_across_a_redial() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            redial_ms: Some(50),
            open_timeout_ms: 300,
            max_faces: 0,
            ..sim.config()
        });
        sim.reads_until(&engine, "the first link", || engine.faces_up() == 1);
        assert_eq!(
            engine.link_actions_in_use(),
            Some(1),
            "the dial role's link holds its actions and their halves in one cell"
        );
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || engine.faces_up() == 0);
        let _router = sim.stand_in(CatchAll::None);
        // The lost link's task may let go of its actions a step after the link dialled again is
        // up.
        sim.steps_with_time(
            &engine,
            10,
            "the lost link's cell to go back and the link dialled again to hold one",
            || engine.faces_up() == 1 && engine.link_actions_in_use() == Some(1),
        );
    });
}

/// Where the read steps each face's link itself, a link's actions and their two halves lie in the
/// face's row, written there at its placing and dropped with the parts that held its wire: the
/// plan lays out no table of actions, the dial role's link comes up holding none, and the link
/// dialled again after the first is lost comes up in the same row, the lost link's actions gone
/// first. Turned red by a placing that takes a cell of a table for the actions, or one that finds
/// the row's room still holding the lost link's (a debug build asserts it).
#[cfg(all(not(wz_round), not(wz_on_use)))]
#[test]
fn a_links_actions_lie_in_its_faces_row_across_a_redial() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            redial_ms: Some(50),
            open_timeout_ms: 300,
            max_faces: 0,
            ..sim.config()
        });
        sim.reads_until(&engine, "the first link", || engine.faces_up() == 1);
        assert_eq!(
            engine.link_actions_in_use(),
            None,
            "no table of actions is laid out: the row holds them"
        );
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || engine.faces_up() == 0);
        let _router = sim.stand_in(CatchAll::None);
        // The read that saw the loss dialled its first round with no stand-in to answer it, so the
        // link dialled again comes up only past a deadline of the clock (that round's end, then
        // the redial wait), which reads with the clock standing never reach.
        sim.steps_with_time(&engine, 10, "the link dialled again up", || {
            engine.faces_up() == 1
        });
        assert_eq!(engine.link_actions_in_use(), None);
    });
}

/// A link nothing holds back (a read that hands each record out as it is read, no `wz_round`) is
/// its own gate: every call on it goes through its driver's table, and it takes no cell of the
/// gates' table. Where the round holds its links back, the dial role's link holds its gates in one
/// cell of that table. Turned red by a direct read whose gate is placed in a cell
/// (`LinkMaking::gate` through `CellRc::in_cells_of`), which puts a second table in front of
/// every call on the link.
#[test]
fn a_link_nothing_holds_back_takes_no_cell_of_the_gates() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            max_faces: 0,
            ..sim.config()
        });
        sim.reads_until(&engine, "the dial role's link", || engine.faces_up() == 1);
        let gates = engine.link_gates_in_use();
        #[cfg(not(wz_round))]
        assert_eq!(gates.unwrap_or(0), 0, "the link is its own gate");
        #[cfg(wz_round)]
        assert!(
            matches!(gates, None | Some(1)),
            "the dial role's link holds its gates in one cell: {gates:?}"
        );
    });
}

/// A session whose config admits no face besides the dial role's attaches none, as its arena holds
/// the buffers of one link; the CONTROL is the plan of the same config.
#[cfg(feature = "listen")]
#[test]
fn a_face_past_max_faces_is_not_attached() {
    /// Where the second node accepts, beside the stand-in the session dials.
    const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, 0xc4, CatchAll::None);
        let one = CoopConfig {
            max_faces: 0,
            ..sim.config()
        };
        let plan = ArenaPlan::of(&one, &SessionLimits::defaults()).expect("lays an arena out");
        assert_eq!(link_receive_buffers(&plan), 1);
        let engine = sim.open(one);
        sim.reads_until(&engine, "the dial role's link", || engine.faces_up() == 1);
        assert!(matches!(
            engine.attach_face(&format!("udp/{SECOND_AT}")),
            Err(OpenError::Unreachable(_))
        ));
        assert_eq!(engine.faces_up(), 1);
    });
}

/// The pico preset, the bounds zenoh-pico itself has, as the generated Kconfig states it: each
/// limit's id and the default it takes under the switch zenoh-pico's defconfig turns on.
fn pico_preset() -> Vec<(&'static str, usize)> {
    const KCONFIG: &str = include_str!("../../../../deploy/Kconfig.limits");
    let mut presets = Vec::new();
    let mut limit = None;
    for line in KCONFIG.lines() {
        if let Some(id) = line.strip_prefix("config WZ_LIMIT_") {
            limit = Some(id);
        } else if let Some(value) = line
            .trim()
            .strip_prefix("default ")
            .and_then(|rest| rest.strip_suffix(" if WZ_LIMITS_ZENOH_PICO"))
        {
            let id = limit.expect("a default follows the limit it is of");
            presets.push((id, value.parse().expect("a preset is a number")));
        }
    }
    presets
}

/// The build's limits with the pico preset selected over them, through the lowering every build
/// these tests run in allows (`lowered`). A preset of a capacity the build fixes and no snapshot
/// holds (a config's table, a scouting window's) sizes storage outside a session and is the build's
/// to apply, so it is passed over here; any other preset names a limit of the session.
pub(super) fn pico_preset_limits() -> SessionLimits {
    lowered(|limits| {
        for (id, value) in pico_preset() {
            let Some(entry) = SESSION_LIMITS.iter().find(|entry| entry.id() == id) else {
                assert!(
                    CAPACITY_LIMITS.contains(&id),
                    "{id}: a preset names a limit of the session, or a capacity of the build"
                );
                continue;
            };
            entry
                .select(limits, LimitValue::Integer(value))
                .expect("the session reads the limit from its snapshot")?;
        }
        Ok(())
    })
}

/// What the pico interface opens for a session that listens on nothing: the dial role's face and
/// no other, as zenoh-pico's client holds its one transport.
fn one_face_client() -> CoopConfig {
    CoopConfig {
        max_faces: 0,
        ..client_config()
    }
}

/// The value the pico preset gives `id`, if it gives one.
fn preset_of(presets: &[(&str, usize)], id: &str) -> Option<usize> {
    presets
        .iter()
        .find(|(limit, _)| *limit == id)
        .map(|(_, value)| *value)
}

/// Limits of entity tables the pico preset states no value of, so a session of it holds the build's
/// default of each: zenoh-pico bounds its entities by no count.
const HELD_AT_THE_DEFAULT: [&str; 3] = ["MAX_SUBSCRIPTIONS", "MAX_QUERYABLES", "MAX_PUBLISHERS"];

/// The value a session of the pico preset holds of `id`, as the generated Kconfig states it: the
/// preset's where it states one, and the limit's default where it does not, as for every limit
/// zenoh-pico bounds by no count.
fn pico_value(id: &str) -> usize {
    const KCONFIG: &str = include_str!("../../../../deploy/Kconfig.limits");
    let mut within = false;
    let mut default = None;
    for line in KCONFIG.lines() {
        if let Some(limit) = line.strip_prefix("config WZ_LIMIT_") {
            if within {
                break;
            }
            within = limit == id;
        } else if within {
            if let Some(value) = line.trim().strip_prefix("default ") {
                match value.strip_suffix(" if WZ_LIMITS_ZENOH_PICO") {
                    Some(preset) => return preset.parse().expect("a preset is a number"),
                    None => default = default.or_else(|| value.parse().ok()),
                }
            }
        }
    }
    default.unwrap_or_else(|| panic!("the generated Kconfig states {id}"))
}

/// A session at the pico preset's limits lends each table the preset sizes as many rows as the
/// preset states, every other table as many as the build's default, the tables that share a
/// limit's rows as many as their limits add up to, and an arena that is the sum of its rows'
/// spans and no larger than the build's: smaller where the open lends the rows of the faces the
/// build takes beside its dial role's, which the preset's client does not. The preset states the
/// bounds zenoh-pico has of its faces and links and none of the entity tables, which zenoh-pico
/// bounds by no count. Turned red by a preset of an entity table, or by a table the open lends
/// past the value its limit holds.
#[test]
fn the_pico_presets_arena_lends_the_presets_rows() {
    let presets = pico_preset();
    for id in [
        "MAX_FACES",
        "MAX_ACCEPT_PENDING",
        "RX_POOL_BUFFERS",
        "TX_POOL_SLOTS",
    ] {
        assert!(
            preset_of(&presets, id).is_some(),
            "the generated Kconfig states the pico preset of {id}"
        );
    }
    for id in [
        "MAX_QUERIERS",
        "MAX_MATCHING_LISTENERS",
        "MAX_DECLARED_KEYEXPRS",
        "MAX_PENDING_QUERIES",
        "KEY_ARENA_BYTES",
    ] {
        assert!(
            preset_of(&presets, id).is_none(),
            "zenoh-pico bounds {id} by no count, so the pico preset states none"
        );
    }
    let limits = pico_preset_limits();
    let plan = ArenaPlan::of(&one_face_client(), &limits).expect("the preset is under the build");
    let built =
        ArenaPlan::of(&client_config(), &SessionLimits::defaults()).expect("lays an arena out");
    let preset = pico_value;
    let mut held = 0;
    for row in plan.rows() {
        // The key arena's row and the advanced cache's ring are one area of the limit's bytes, a
        // pool's one area of the rows its faces share, the watchers' one row of the spans of their
        // lists, and the session's table set one area of its tables, not a row of each. The udp ports' slots and their queue are a listening
        // session's, which the preset's client is not: it holds none whatever the limit.
        if row.basis() == "KEY_ARENA_BYTES"
            || row.basis() == "ADVANCED_CACHE_BYTES"
            || row.basis() == "UDP_PORT_SLOTS"
            || row.basis() == "MAX_DECL_OBSERVERS"
            || row.part() == "session tables"
            || POOL_PARTS.contains(&row.part())
        {
            continue;
        }
        // A table of a limit the preset leaves at its default, as many as zenoh-pico's own tests
        // hold, is as many rows as that default; any other limit is counted where it has a preset.
        let value = preset_of(&presets, row.basis()).or_else(|| {
            HELD_AT_THE_DEFAULT
                .contains(&row.basis())
                .then(|| pico_value(row.basis()))
        });
        if let Some(value) = value {
            // A pool the links share holds no more than the links: the client's one.
            let value = if row.basis() == "RX_POOL_BUFFERS" || row.basis() == "TX_POOL_SLOTS" {
                value.min(1)
            } else {
                value
            };
            assert_eq!(row.count, value, "{} at the pico preset", row.part());
            held += 1;
        }
    }
    // A matching listener declared on a key judges through a filter of its own in the one table,
    // in a build that keeps such listeners.
    let key_listeners = if cfg!(feature = "key-matching-listener") {
        preset("MAX_MATCHING_LISTENERS")
    } else {
        0
    };
    let filters = preset("MAX_PUBLISHERS") + preset("MAX_QUERIERS") + key_listeners;
    // The session's table set is one row of the arena; the rows of each of its tables are the
    // plan's own count of them, each table counted here as a row of its own limit was before the
    // set took it.
    let tables = plan.tables();
    for (rows, limit, what) in [
        (
            tables.keyexprs,
            preset("MAX_DECLARED_KEYEXPRS"),
            "keyexpr table",
        ),
        (tables.write_filters(), filters, "write filter table"),
        (
            tables.matching_listeners,
            preset("MAX_MATCHING_LISTENERS"),
            "matching listener table",
        ),
    ] {
        assert_eq!(rows, limit, "the session's {what} at the pico preset");
        held += 1;
    }
    assert!(held >= 3, "the preset sizes the plan's rows: {plan:?}");
    let entities = plan.entities();
    assert_eq!(entities.filters(), Some(filters));
    assert_eq!(
        plan.gets().rows.queries,
        if cfg!(feature = "query") {
            preset("MAX_PENDING_QUERIES")
        } else {
            0
        }
    );
    assert_eq!(
        plan.peers().rows.pending_declares,
        preset("MAX_PENDING_DECLARES")
    );
    assert_eq!(plan.key_bytes(), preset("KEY_ARENA_BYTES"));
    let reserved = plan.reserved_bytes().expect("within the address space");
    assert_eq!(
        Some(reserved),
        plan.rows()
            .try_fold(0usize, |sum, row| sum.checked_add(row.span()?)),
        "the arena is the sum of its rows' spans"
    );
    // The open lends the rows of the faces the build takes beside its dial role's, which the
    // preset's client takes none of, so its arena is under the build's there and no larger where
    // the build takes no such face. A build of the region's form holds its rows in its region at
    // the build's bound, which a session's preset does not lower: each row its arena still lends
    // is no larger than the build's, and so is the arena.
    #[cfg(wz_lent)]
    {
        if crate::arena::TAKES_FACES {
            assert!(
                Some(reserved) < built.reserved_bytes(),
                "the preset's arena is under the build's"
            );
        } else {
            assert!(
                Some(reserved) <= built.reserved_bytes(),
                "the preset's arena is not over the build's"
            );
        }
    }
    #[cfg(not(wz_lent))]
    {
        for laid in plan.rows() {
            let of_build = built.rows().find(|row| row.name == laid.name);
            assert!(
                of_build.is_some_and(|row| laid.span() <= row.span()),
                "the preset's {} is no larger than the build's",
                laid.part()
            );
        }
        assert!(
            Some(reserved) <= built.reserved_bytes(),
            "the preset's arena is not over the build's"
        );
    }
}

/// A pico preset holds the build's relations between its limits: the staging of a peer's interest
/// answers holds every subscriber and every local token the preset admits, and a final.
#[test]
fn the_pico_preset_stages_an_answer_to_every_entity_it_admits() {
    let declares = pico_value("MAX_PENDING_DECLARES");
    let subscribers = pico_value("MAX_SUBSCRIPTIONS");
    let tokens = pico_value("MAX_LOCAL_TOKENS");
    assert!(declares > subscribers && declares > tokens);
}

/// A session whose limits hold two liveliness subscribers admits the two zenoh-pico's own advanced
/// subscriber example holds on one session: the one its history detects late publishers with and
/// the one the program detects publishers with. Two are declared and asked for; the CONTROL is the
/// third, which the table refuses, so the lowered limit is the bound the session is held to. The
/// pico preset states no value of it (zenoh-pico bounds its liveliness subscribers by no count),
/// so the test lowers the build's own. Turned red by a table that admits past its limit or
/// refuses under it.
#[cfg(feature = "liveliness")]
#[test]
fn a_session_held_to_two_liveliness_subscribers_holds_an_advanced_subscribers_two() {
    use wz_capi_port::{LivelinessSink, SessionEngine, WireKey};
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    let presets = pico_preset();
    assert_eq!(
        preset_of(&presets, "MAX_LIVELINESS_SUBSCRIPTIONS"),
        None,
        "zenoh-pico bounds its liveliness subscribers by no count"
    );
    // z_advanced_sub holds two at once.
    let limits = lowered(|l| l.select_max_liveliness_subscriptions(Quota::at_most(2)));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let sink = || LivelinessSink::shared(|_sample: LivelinessSample<'_>| {});
        let declare = |key: &str| {
            engine.declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::LivelinessSubscriber {
                    history: false,
                    sink: sink(),
                },
            )
        };
        assert!(
            declare("demo/@adv/pub/**").is_ok(),
            "the history's late-publisher detection"
        );
        assert!(
            declare("demo/**/@adv/pub/**").is_ok(),
            "the program's own publisher detection"
        );
        sim.reads_until(&engine, "the router to see both Interests", || {
            router.seen(|s| s.interests) >= 2
        });
        assert_eq!(
            declare("demo/third"),
            Err(wz_capi_port::Refusal::TableFull),
            "CONTROL: the third is refused"
        );
    });
}

/// The parts of an arena held once for each face: the tables of what its peer writes and is owed,
/// its table of pending gets, and the ends of their legs and their callbacks.
#[cfg(feature = "listen")]
const FACE_PARTS: [&str; 4] = ["peer tables", "pending gets", "ended legs", "leg callbacks"];

/// The parts of an arena held once for the session whose size follows its faces: the pools of what
/// the faces' peers write, each one area.
const POOL_PARTS: [&str; 3] = [
    "peer alias pool",
    "peer declaration pools",
    "peer interest pool",
];

/// The part of an arena that names where the pools' rows lie, one span whatever the faces.
#[cfg(wz_lent)]
const DIRECTORY_PART: &str = "peer row directory";

/// The rows a plan lays out for what the faces' peers write are the bytes lending those pools
/// takes, the directory of where their rows lie among them, so an arena of exactly those rows lends
/// the pools with nothing over: for a client's one face and for a listener's faces, which take rows
/// of the same pools alike. Turned red by a plan that leaves out a span the lend
/// takes: the open's arena is then short by that span at the last place it lends, and the pico C
/// ABI answers the open with `_Z_ERR_SYSTEM_OUT_OF_MEMORY`.
#[cfg(wz_lent)]
#[test]
fn the_pool_rows_of_a_plan_are_what_lending_the_pools_takes() {
    let limits = pico_preset_limits();
    pools_lent_as_planned(&one_face_client(), &limits);
    #[cfg(feature = "listen")]
    {
        let faces = crate::arena::admitted_faces(&limits).expect("the preset is under the build");
        let handshakes =
            crate::arena::admitted_handshakes(&limits).expect("the preset is under the build");
        pools_lent_as_planned(
            &CoopConfig {
                listen: vec!["tcp/127.0.0.1:0".to_owned()],
                max_faces: faces,
                accept_pending: handshakes,
                ..client_config()
            },
            &limits,
        );
    }
}

/// Lend the pools the plan of `config` under `limits` counts from an arena of exactly the plan's
/// rows of them: those rows are what the pools take, the session's key arena names them where the
/// build keeps pools, and the lend fills the arena.
#[cfg(wz_lent)]
fn pools_lent_as_planned(config: &CoopConfig, limits: &SessionLimits) {
    use wz_session_core::peer_tables::{lend_peer_pools, peer_pool_counts, SHARES_ROWS};

    let plan = ArenaPlan::of(config, limits).expect("the preset is under the build");
    let pools = plan.peers().pools;
    assert_eq!(
        row(&plan, DIRECTORY_PART).count,
        1,
        "the directory is one span"
    );
    let planned: usize = plan
        .rows()
        .filter(|row| POOL_PARTS.contains(&row.part()) || row.part() == DIRECTORY_PART)
        .map(|row| row.span().expect("within the address space"))
        .sum();
    assert_eq!(
        Some(planned),
        pools.arena_bytes(),
        "the plan's rows of the pools are what lending them takes"
    );
    let mut keys_arena =
        SessionArena::of_bytes(1 << 16, &AllocatorMemory).expect("the host has the memory");
    let keys = keys_arena
        .arena_mut()
        .lend_keys(256, limits.max_keyexpr_bytes_held())
        .expect("the arena holds the key arena");
    let mut arena =
        SessionArena::of_bytes(planned, &AllocatorMemory).expect("the host has the memory");
    lend_peer_pools(arena.arena_mut(), keys, pools)
        .expect("an arena of the plan's rows lends the pools");
    assert_eq!(
        peer_pool_counts(keys).is_some(),
        SHARES_ROWS,
        "the key arena names the pools lent where the build keeps them"
    );
    assert_eq!(
        arena.arena_mut().high_water(),
        planned,
        "the pools take the plan's rows and no more"
    );
}

/// The parts of an arena held once for each link: its place among the session's links.
#[cfg(feature = "listen")]
const LINK_PARTS: [&str; 1] = ["link places"];

/// The parts of the pool of receive buffers the links share (`RX_POOL_BUFFERS`, at most one for
/// each link).
#[cfg(feature = "listen")]
const RX_PARTS: [&str; 3] = [
    "link receive flags",
    "link receive buffers",
    "link receive heads",
];

/// The parts of the pool of outbound slots the links share (`TX_POOL_SLOTS`, at most one for each
/// link).
#[cfg(feature = "listen")]
const TX_PARTS: [&str; 2] = ["link transmit flags", "link transmit slots"];

/// The pico preset holds a session's faces to zenoh-pico's own bounds: ten peers on a listener
/// (`Z_LISTEN_MAX_CONNECTION_NB`) and one handshake at a time, and a client its one transport. A
/// client's arena lends one set of a face's tables and the buffers of one link; a peer's lends the
/// same rows, with a set and a link for each of the ten faces it admits and a link for its one
/// handshake: every other row is the client's, item for item, which is the sum
/// `docs/c-abi-no-heap-pools.md` (section 9.6) states. Where the tables take their memory on use
/// the arena lays out neither the links' rows nor the faces', and the counts are the sum. The peer
/// listens, so a build without `listen` refuses its faces.
#[cfg(feature = "listen")]
#[test]
fn the_pico_presets_arena_for_a_client_and_a_peer_is_the_notes_sum() {
    use crate::arena::{admitted_faces, admitted_handshakes};

    let presets = pico_preset();
    let preset = |id: &str| {
        preset_of(&presets, id).unwrap_or_else(|| panic!("the generated Kconfig states {id}"))
    };
    assert_eq!(
        preset("MAX_FACES"),
        10,
        "zenoh-pico's Z_LISTEN_MAX_CONNECTION_NB"
    );
    assert_eq!(
        preset("MAX_ACCEPT_PENDING"),
        1,
        "zenoh-pico accepts one link at a time"
    );
    // What a peer writes keeps the build's bounds, a face's and the session's: the peer decides
    // how much it sends, and zenoh-pico takes each from its heap as it comes, bounded by no count.
    for id in [
        "MAX_REMOTE_DECLS",
        "MAX_PEER_KEYEXPR_ALIASES",
        "MAX_INBOUND_SUB_INTERESTS",
        "SESSION_MAX_REMOTE_DECLS",
        "SESSION_MAX_PEER_KEYEXPR_ALIASES",
        "SESSION_MAX_INBOUND_SUB_INTERESTS",
    ] {
        assert!(
            preset_of(&presets, id).is_none(),
            "the pico preset lowers no limit of what a peer writes, {id}"
        );
    }
    let limits = pico_preset_limits();
    let faces = admitted_faces(&limits).expect("the preset is under the build");
    let handshakes = admitted_handshakes(&limits).expect("the preset is under the build");
    assert_eq!((faces, handshakes), (10, 1));

    let client = ArenaPlan::of(
        &CoopConfig {
            accept_pending: handshakes,
            ..one_face_client()
        },
        &limits,
    )
    .expect("the preset is under the build");
    let peer = ArenaPlan::of(
        &CoopConfig {
            listen: vec!["tcp/127.0.0.1:0".to_owned()],
            max_faces: faces,
            accept_pending: handshakes,
            ..client_config()
        },
        &limits,
    )
    .expect("the preset is under the build");

    let own = usize::from(cfg!(feature = "local-queryable"));
    assert_eq!(client.peers().tables, 1);
    assert_eq!(client.gets().tables, 1 + own);
    assert_eq!(link_receive_buffers(&client), 1);
    assert_eq!(peer.peers().tables, faces);
    assert_eq!(peer.gets().tables, faces + own);
    assert_eq!(link_places(&peer), faces + handshakes);
    // The pools the links share are the arena's; where the tables take their memory on use each
    // link holds its own buffers, which no row counts.
    #[cfg(not(wz_on_use))]
    {
        assert_eq!(
            row(&peer, "link transmit slots").count,
            pooled(preset("TX_POOL_SLOTS"), faces + handshakes),
            "the peer's links share the preset's outbound pool"
        );
        assert_eq!(
            row(&peer, "link receive buffers").count,
            pooled(preset("RX_POOL_BUFFERS"), faces + handshakes),
            "the peer's links share the preset's pool"
        );
    }

    // The pools hold the fewer of the session's limit, the build's, and what the faces could hold,
    // each at a peer's own bound: a client's one face what its tables held, and the peer's ten
    // what ten such faces hold: it listens and dials nothing, so its dial role's face holds none.
    let shared = |each: usize, session: &str, sets: usize| (each * sets).min(pico_value(session));
    for (plan, sets) in [(&client, 1), (&peer, faces)] {
        let pools = plan.peers().pools;
        assert_eq!(
            (pools.remote_decls, pools.aliases, pools.interests),
            (
                shared(caps::MAX_REMOTE_DECLS, "SESSION_MAX_REMOTE_DECLS", sets),
                shared(
                    caps::MAX_PEER_KEYEXPR_ALIASES,
                    "SESSION_MAX_PEER_KEYEXPR_ALIASES",
                    sets
                ),
                shared(
                    caps::MAX_INBOUND_SUB_INTERESTS,
                    "SESSION_MAX_INBOUND_SUB_INTERESTS",
                    sets
                ),
            ),
            "the pools of a session of {sets} faces"
        );
    }

    // The tokens the faces that went owe apart are the peer's alone: a client's one face never
    // goes. A row for each row of the session's token pool.
    let owed: Vec<_> = peer
        .rows()
        .filter(|row| row.part() == "owed tokens")
        .collect();
    let owes = cfg!(all(
        wz_lent,
        feature = "liveliness",
        any(feature = "listen", feature = "group")
    ));
    assert_eq!(owed.len(), usize::from(owes), "{owed:?}");
    if let Some(row) = owed.first() {
        assert_eq!(row.count, peer.peers().pools.remote_decls);
    }
    // The peer listens on `tcp/` alone and binds no udp port, so neither lays out a port's row.
    assert!(
        peer.rows()
            .chain(client.rows())
            .all(|row| !PORT_PARTS.contains(&row.part())),
        "a session that binds no udp port lays out no row of one"
    );
    let rows: Vec<_> = peer
        .rows()
        .filter(|row| row.part() != "owed tokens")
        .collect();
    assert_eq!(rows.len(), client.rows().count());
    for (theirs, ours) in rows.into_iter().zip(client.rows()) {
        assert_eq!(
            (theirs.part(), theirs.basis()),
            (ours.part(), ours.basis()),
            "the same rows in the same order"
        );
        if POOL_PARTS.contains(&theirs.part()) {
            assert!(
                theirs.entry_bytes >= ours.entry_bytes,
                "{}: a pool of more faces is no smaller",
                theirs.part()
            );
            assert_eq!(theirs.count, 1, "{} is one area", theirs.part());
            continue;
        }
        // Each session's endpoint texts are its own config's, one area of them: the client here
        // names none, the peer the one endpoint it listens on.
        if theirs.part() == "endpoint texts" {
            assert_eq!((theirs.count, ours.count), (1, 1), "the texts are one area");
            assert!(
                theirs.entry_bytes > ours.entry_bytes,
                "the peer's endpoint takes a text's row and the client's none"
            );
            continue;
        }
        assert_eq!(
            theirs.entry_bytes, ours.entry_bytes,
            "a face's and a link's items are the same size on either"
        );
        // The peer listens and dials nothing: no link and no face of the dial role's. Its links
        // share the preset's pool of receive buffers, of which the client's one link takes one.
        let count = if RX_PARTS.contains(&theirs.part()) {
            pooled(preset("RX_POOL_BUFFERS"), faces + handshakes)
        } else if TX_PARTS.contains(&theirs.part()) {
            pooled(preset("TX_POOL_SLOTS"), faces + handshakes)
        } else if LINK_PARTS.contains(&theirs.part()) {
            ours.count * (faces + handshakes)
        } else if theirs.part() == "peer tables" {
            ours.count * faces
        } else if ["room places", "face rows"].contains(&theirs.part()) {
            // Its dial role's face holds a place all the same, first, beside the faces'.
            ours.count * (1 + faces)
        } else if FACE_PARTS.contains(&theirs.part()) {
            // The gets' tables, and the ends of their legs, hold the session's own once.
            ours.count / (1 + own) * (faces + own)
        } else {
            ours.count
        };
        assert_eq!(
            theirs.count,
            count,
            "{} of a peer at the pico preset",
            theirs.part()
        );
    }
    // The preset lowers what the arena reserves by the rows of the links and the faces it lends;
    // where the tables take their memory on use the arena holds none of them, and the preset's
    // counts above are what bounds the memory each takes.
    #[cfg(not(wz_on_use))]
    {
        let at_the_build = ArenaPlan::of(
            &CoopConfig {
                listen: vec!["tcp/127.0.0.1:0".to_owned()],
                ..client_config()
            },
            &SessionLimits::defaults(),
        )
        .expect("lays an arena out")
        .reserved_bytes();
        // A build that admits no more faces and handshakes than the preset, one made at it, lays
        // out the peer's links and faces at its defaults too, and so has nothing of them to lower.
        let build = SessionLimits::defaults();
        if admitted_faces(&build) == Ok(faces) && admitted_handshakes(&build) == Ok(handshakes) {
            assert!(
                peer.reserved_bytes() <= at_the_build,
                "a peer at the preset reserves no more than a listener at a build of the preset"
            );
        } else {
            assert!(
                peer.reserved_bytes() < at_the_build,
                "a peer at the preset reserves less than a listener at the build's defaults"
            );
        }
    }
}

/// The rows of the arena a session reserves at its open, item by item, for a client and a peer at
/// the build's limits and at the pico preset's: what each row holds, the limit that counts it, how
/// many items, the bytes of one and of the row, and the reservation. What the measurement of a
/// release library's memory against zenoh-pico's is read row by row from.
///
/// A MEASUREMENT: it asserts only that each plan lays out.
#[test]
#[ignore = "a measurement of a session's arena by row; run with --ignored --nocapture"]
fn the_arena_of_a_session_by_row_measured() {
    use crate::arena::{admitted_faces, admitted_handshakes};

    let print = |name: &str, plan: &ArenaPlan| {
        println!("arena-rows: {name}");
        for row in plan.rows() {
            println!(
                "arena-rows:   {:<36} {:<52} {:>6} x {:>7} = {:>9}",
                row.part(),
                row.basis(),
                row.count,
                row.entry_bytes,
                row.bytes().unwrap_or(usize::MAX),
            );
        }
        println!(
            "arena-rows:   reserved {}",
            plan.reserved_bytes().unwrap_or(usize::MAX)
        );
    };
    let defaults = SessionLimits::defaults();
    let preset = pico_preset_limits();
    for (name, limits) in [("build limits", defaults), ("pico preset", preset)] {
        let faces = admitted_faces(&limits).expect("the limits are under the build");
        let handshakes = admitted_handshakes(&limits).expect("the limits are under the build");
        let client = ArenaPlan::of(
            &CoopConfig {
                accept_pending: handshakes,
                ..one_face_client()
            },
            &limits,
        )
        .expect("a client's plan lays out");
        print(&format!("client at the {name}"), &client);
        let peer = ArenaPlan::of(
            &CoopConfig {
                listen: vec!["tcp/127.0.0.1:0".to_owned()],
                max_faces: faces,
                accept_pending: handshakes,
                ..client_config()
            },
            &limits,
        )
        .expect("a peer's plan lays out");
        print(&format!("peer of {faces} faces at the {name}"), &peer);
    }
}

/// The ABI's places of pending gets are as many as the rows of a table of pending gets, and those
/// of pending liveliness gets as many as its liveliness gets', each kind under its own limit; a
/// build that asks no get, or no liveliness get, lays none of the kind. Turned red by places
/// counted by another limit, or a kind laid out in a build that cannot ask for it.
// The places are laid out where the arena holds them; on use each is counted by
// `EntityPlaces::counted` (`arena::tests`).
#[cfg(not(wz_on_use))]
#[test]
fn the_places_of_pending_gets_are_the_rows_of_a_table_of_them() {
    use crate::arena::{EntityKind, HeldPlaces};
    let place = core::alloc::Layout::new::<u64>();
    let held = HeldPlaces::default()
        .with_entity(EntityKind::PendingGet, place)
        .with_entity(EntityKind::PendingLivelinessGet, place);
    let mut plan = ArenaPlan::of(&client_config(), &SessionLimits::defaults())
        .expect("the build's limits lay an arena out");
    plan.holding(&held)
        .expect("the build's limits lay the places out");
    let count = |part: &str| {
        plan.rows()
            .find(|row| row.part() == part)
            .map(|row| row.count)
    };
    assert_eq!(
        count("pending get places"),
        cfg!(feature = "query").then(|| plan.gets().rows.queries)
    );
    assert_eq!(
        count("pending liveliness get places"),
        cfg!(feature = "liveliness-get").then(|| plan.gets().rows.liveliness_gets)
    );
    assert_eq!(
        plan.entities().of_kind(EntityKind::PendingGet),
        plan.gets().rows.queries
    );
}

/// A matching listener keeps no place of the ABI's, its handle being its engine and its row,
/// which holds its callback: an ABI that names a place for the kind is laid out none, while the
/// engine's table of them keeps as many rows as `MAX_MATCHING_LISTENERS` admits. Turned red by
/// places laid out for the kind, or a table no longer counted by its limit.
#[cfg(not(wz_on_use))]
#[test]
fn a_matching_listener_keeps_no_place_beside_its_row() {
    use crate::arena::{EntityKind, HeldPlaces};
    let place = core::alloc::Layout::new::<u64>();
    let held = HeldPlaces::default().with_entity(EntityKind::MatchingListener, place);
    let mut plan = ArenaPlan::of(&client_config(), &SessionLimits::defaults())
        .expect("the build's limits lay an arena out");
    plan.holding(&held)
        .expect("the build's limits lay the places out");
    let rows = plan.entities().of_kind(EntityKind::MatchingListener);
    assert!(rows > 0, "the build's limits admit matching listeners");
    assert!(
        plan.rows()
            .all(|row| row.basis() != "MAX_MATCHING_LISTENERS" || !row.part().contains("place")),
        "no place is laid out for a matching listener"
    );
    assert_eq!(plan.tables().matching_listeners, rows);
}

/// The ABI's places of declaration watches are as many as `MAX_DECL_WATCHES` admits in a build
/// with the watch, and none without it. Turned red by places counted by another limit, or laid
/// out in a build that has no watch to hold.
// The places are laid out where the arena holds them; on use each is counted by
// `EntityPlaces::counted` (`arena::tests`).
#[cfg(not(wz_on_use))]
#[test]
fn the_places_of_declaration_watches_are_counted_by_their_limit() {
    use crate::arena::{EntityKind, HeldPlaces};
    let place = core::alloc::Layout::new::<u64>();
    let held = HeldPlaces::default().with_entity(EntityKind::DeclWatch, place);
    let mut plan = ArenaPlan::of(&client_config(), &SessionLimits::defaults())
        .expect("the build's limits lay an arena out");
    plan.holding(&held)
        .expect("the build's limits lay the places out");
    let rows = plan.entities().of_kind(EntityKind::DeclWatch);
    let laid = plan
        .rows()
        .find(|row| row.part() == "declaration watch places")
        .map(|row| (row.basis(), row.count));
    if cfg!(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )) {
        assert!(rows > 0, "the build's limits admit declaration watches");
        assert_eq!(laid, Some(("MAX_DECL_WATCHES", rows)));
    } else {
        assert_eq!(rows, 0, "a build without the watch holds none");
        assert_eq!(laid, None, "and lays no place out for one");
    }
}

/// The ABI's places of transport events listeners are as many as
/// `MAX_TRANSPORT_EVENTS_LISTENERS` admits in a build with `connectivity`, and none without it.
/// Turned red by places counted by another limit, or laid out in a build with no listener to hold.
// The places are laid out where the arena holds them; on use each is counted by
// `EntityPlaces::counted` (`arena::tests`).
#[cfg(not(wz_on_use))]
#[test]
fn the_places_of_transport_events_listeners_are_counted_by_their_limit() {
    use crate::arena::{EntityKind, HeldPlaces};
    let place = core::alloc::Layout::new::<u64>();
    let held = HeldPlaces::default().with_entity(EntityKind::TransportEventsListener, place);
    let mut plan = ArenaPlan::of(&client_config(), &SessionLimits::defaults())
        .expect("the build's limits lay an arena out");
    plan.holding(&held)
        .expect("the build's limits lay the places out");
    let rows = plan.entities().of_kind(EntityKind::TransportEventsListener);
    let laid = plan
        .rows()
        .find(|row| row.part() == "transport events listener places")
        .map(|row| (row.basis(), row.count));
    if cfg!(feature = "connectivity") {
        assert!(
            rows > 0,
            "the build's limits admit transport events listeners"
        );
        assert_eq!(laid, Some(("MAX_TRANSPORT_EVENTS_LISTENERS", rows)));
    } else {
        assert_eq!(rows, 0, "a build without connectivity holds none");
        assert_eq!(laid, None, "and lays no place out for one");
    }
}

/// The ABI's places of link events listeners are as many as `MAX_LINK_EVENTS_LISTENERS` admits in
/// a build with `connectivity`, and none without it, apart from the transport events listeners'.
/// Turned red by places counted by another limit, or laid out in a build with no listener to hold.
// The places are laid out where the arena holds them; on use each is counted by
// `EntityPlaces::counted` (`arena::tests`).
#[cfg(not(wz_on_use))]
#[test]
fn the_places_of_link_events_listeners_are_counted_by_their_limit() {
    use crate::arena::{EntityKind, HeldPlaces};
    let place = core::alloc::Layout::new::<u64>();
    let held = HeldPlaces::default().with_entity(EntityKind::LinkEventsListener, place);
    let mut plan = ArenaPlan::of(&client_config(), &SessionLimits::defaults())
        .expect("the build's limits lay an arena out");
    plan.holding(&held)
        .expect("the build's limits lay the places out");
    let rows = plan.entities().of_kind(EntityKind::LinkEventsListener);
    let laid = plan
        .rows()
        .find(|row| row.part() == "link events listener places")
        .map(|row| (row.basis(), row.count));
    if cfg!(feature = "connectivity") {
        assert!(rows > 0, "the build's limits admit link events listeners");
        assert_eq!(laid, Some(("MAX_LINK_EVENTS_LISTENERS", rows)));
    } else {
        assert_eq!(rows, 0, "a build without connectivity holds none");
        assert_eq!(laid, None, "and lays no place out for one");
    }
}

/// A plan with every row of the build, the links' cells, their gates', their actions', the faces'
/// rooms, the ABI's handle and its places for every kind of entity among them, holds exactly
/// `ARENA_ROWS` rows: the groups' counts are the rows the plan puts, in whichever build. A group
/// that puts a row it does not count, or counts one it does not put, turns this red. A build that
/// joins groups names one, since a config that names none plans no group receive table, and a build
/// that listens listens on a `udp/` endpoint, since a session with no port plans none of the
/// ports' rows. Each of
/// those rows names a part of its own, which a report finds it by: a part named as another, or a
/// table laid out under the part of its flags twice, turns this red too.
#[test]
fn a_plan_with_every_row_holds_exactly_arena_rows() {
    use crate::arena::{EntityKind, HeldPlaces};
    use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};

    let join = GroupJoin {
        endpoint: "udp/239.7.7.7:7447#iface=lan7".to_owned(),
        profile: GroupProfile {
            lease_ms: 10_000,
            join_interval_ms: 2_500,
            max_sessions: None,
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            join_rule: wz_session_core::multicast_params::GroupJoinRule::Pico,
        },
        is_shm: false,
        declarations: GroupDeclarations::Entities,
    };
    let groups = usize::from(cfg!(feature = "group"));
    let place = core::alloc::Layout::new::<u64>();
    let held = EntityKind::ALL
        .into_iter()
        .fold(HeldPlaces::handle(place), |held, kind| {
            held.with_entity(kind, place)
        })
        .with_abi_value(place);
    // Faces that share their pools where the build takes faces beside its dial role's, so the
    // table of tokens the faces that went owe is put too.
    let listen = if cfg!(feature = "listen") {
        vec!["udp/127.0.0.1:0".to_owned()]
    } else {
        Vec::new()
    };
    let mut plan = ArenaPlan::of(
        &CoopConfig {
            max_faces: BESIDE_DIAL,
            groups: vec![join; groups],
            listen,
            ..client_config()
        },
        &SessionLimits::defaults(),
    )
    .expect("the build's limits lay an arena out");
    plan.holding_cells(crate::arena::LinkCells {
        driver: 64,
        gate: 64,
        actions: 64,
    })
    .expect("the build's limits lay the cells out");
    plan.holding_rooms(64)
        .expect("the build's limits lay the rooms out");
    plan.holding(&held)
        .expect("the build's limits lay the places out");
    #[cfg(not(wz_on_use))]
    plan.holding_runtime(64)
        .expect("the build's limits lay the runtime's span out");
    plan.holding_engine(64)
        .expect("the build's limits lay the engine's place out");
    plan.lay_planes(crate::engine::SessionPlanes::OF_BUILD);
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    plan.lay_admission(64);
    #[cfg(all(not(wz_round), not(wz_on_use)))]
    plan.lay_direct_faces(64);
    #[cfg(all(feature = "group", not(wz_on_use)))]
    plan.lay_group_rows(64);
    #[cfg(all(feature = "group", not(wz_round), not(wz_on_use)))]
    plan.lay_group_replies(64);
    #[cfg(wz_lent)]
    plan.lay_face_rows(64);
    plan.settled()
        .expect("the build's limits lay the planes' and the admission's places out");
    assert_eq!(plan.rows().count(), crate::arena::ARENA_ROWS);
    let mut parts: Vec<&str> = plan.rows().map(|row| row.part()).collect();
    parts.sort_unstable();
    parts.dedup();
    assert_eq!(parts.len(), crate::arena::ARENA_ROWS, "a part named twice");
}

/// The replies each group's session queues while another holder has its row's send place are laid
/// out exactly as the plan counts them: for each of the config's groups the plan counts
/// (`crate::arena::group_rows`), as many heads and as many bodies of the groups' batch as the
/// session's `MAX_MULTICAST_REPLIES`. Turned red by a plan that lays them out for one group
/// whatever the groups it counts, sizes a body other than the groups'
/// batch, or counts other than the session's limit (`ArenaPlan::lay_group_replies`).
#[cfg(all(feature = "group", not(wz_round), not(wz_on_use)))]
#[test]
fn the_groups_reply_slots_are_laid_out_as_the_plan_counts_them() {
    use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};

    let join = |port: u16| GroupJoin {
        endpoint: format!("udp/239.7.7.7:{port}#iface=lan7"),
        profile: GroupProfile {
            lease_ms: 10_000,
            join_interval_ms: 2_500,
            max_sessions: None,
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            join_rule: wz_session_core::multicast_params::GroupJoinRule::Pico,
        },
        is_shm: false,
        declarations: GroupDeclarations::Entities,
    };
    let limits = SessionLimits::defaults();
    let mut plan = ArenaPlan::of(
        &CoopConfig {
            groups: vec![join(7447), join(7448)],
            ..client_config()
        },
        &limits,
    )
    .expect("the build's limits lay an arena out");
    plan.lay_group_replies(64);
    let (count, bytes) = plan.group_replies();
    assert!(count > 0, "the session queues some replies");
    assert_eq!(
        Some(count),
        limits.max_multicast_replies_held().get().most(),
        "each group queues as many replies as the session's limit"
    );
    let row = |part: &str| {
        plan.rows()
            .find(|row| row.part() == part)
            .and_then(|row| row.bytes())
    };
    // The groups the plan counts of the two named: one where the session's transport is one.
    let groups = crate::arena::group_rows(2);
    assert_eq!(row("group reply heads"), Some(groups * count * 64));
    assert_eq!(row("group reply bodies"), Some(groups * count * bytes));
}

/// The allocator, counting what it gives and what it is given back. Each value of it is reserved
/// from by one run of one test alone.
#[derive(Default)]
struct Recorded {
    reserves: AtomicUsize,
    reserved: AtomicUsize,
    releases: AtomicUsize,
    released: AtomicUsize,
}

impl Recorded {
    /// A memory of its own for one run of a test, which outlives the session it is lent to.
    fn leaked() -> &'static Self {
        Box::leak(Box::<Self>::default())
    }

    /// The memory reserved once and given back once, every byte of it.
    fn given_back_once(&self) {
        // A session of the region's form reserves its region and its arena as one block.
        assert_eq!(
            self.reserves.load(Ordering::SeqCst),
            1,
            "one block, its region's and its arena's"
        );
        assert_eq!(self.releases.load(Ordering::SeqCst), 1, "given back once");
        let reserved = self.reserved.load(Ordering::SeqCst);
        assert!(reserved > 0, "the arena was reserved before the refusal");
        assert_eq!(self.released.load(Ordering::SeqCst), reserved);
    }
}

impl ArenaMemory for Recorded {
    fn reserve(&self, layout: core::alloc::Layout) -> Option<core::ptr::NonNull<u8>> {
        let base = AllocatorMemory.reserve(layout)?;
        self.reserves.fetch_add(1, Ordering::SeqCst);
        self.reserved.fetch_add(layout.size(), Ordering::SeqCst);
        Some(base)
    }

    unsafe fn release(&self, base: core::ptr::NonNull<u8>, layout: core::alloc::Layout) {
        self.releases.fetch_add(1, Ordering::SeqCst);
        self.released.fetch_add(layout.size(), Ordering::SeqCst);
        // SAFETY: the caller's contract: the allocator gave `base` for `layout`, given back once.
        unsafe { AllocatorMemory.release(base, layout) }
    }
}

/// An open refused once its arena has lent every table (an endpoint's text longer than a row,
/// which the source writes after the lend) lets go of what it was lent whole: its tables, then
/// the arena, given back once and every byte of it. Turned red by a value of the lent tables that
/// keeps the arena past a refusal, or gives it back twice.
#[test]
fn an_open_refused_after_its_lend_gives_its_arena_back_once() {
    use crate::arena::{HeldPlaces, OpenStorage, PlanFrom};
    use crate::{EndpointAt, EndpointRefusal, Refusal};

    let long = format!("tcp/127.0.0.1:{}", "7".repeat(caps::MAX_LOCATOR_LEN));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let recorded = Recorded::leaked();
        let refused = sim
            .try_open_made_in(
                sim.entropy(),
                || CoopConfig {
                    endpoints: vec![long.clone()],
                    ..client_config()
                },
                SessionPolicy::defaults(),
                OpenStorage {
                    memory: recorded,
                    plan: PlanFrom::config(&HeldPlaces::NONE),
                },
            )
            .err();
        assert_eq!(
            refused,
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(0),
                Refusal::TextTooLong
            )))
        );
        recorded.given_back_once();
    });
}

/// An open refused at its drawn zid (a source that gives nothing, for a config that states no zid),
/// once its arena lent every table, its texts were written and its entropy's cell was taken, lets
/// go of what it was lent whole: the cell, the tables, then the arena, given back once and every
/// byte of it. Turned red by a refusal after the lend that keeps the arena past it, or gives it
/// back twice.
#[test]
fn an_open_refused_at_its_drawn_zid_gives_its_arena_back_once() {
    use crate::arena::{HeldPlaces, OpenStorage, PlanFrom};
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
    use wz_session_core::policy::ZidDerivation;

    struct Dry;
    impl EntropySource for Dry {
        fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            Err(EntropyUnavailable)
        }
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let recorded = Recorded::leaked();
        let mut policy = SessionPolicy::defaults();
        policy
            .select_zid_derivation(ZidDerivation::Random)
            .expect("a host build allows every value of the zid derivation");
        let refused = sim
            .try_open_made_in(
                Dry,
                || CoopConfig {
                    zid: None,
                    ..client_config()
                },
                policy,
                OpenStorage {
                    memory: recorded,
                    plan: PlanFrom::config(&HeldPlaces::NONE),
                },
            )
            .err();
        assert_eq!(refused, Some(OpenError::EntropyUnavailable));
        recorded.given_back_once();
    });
}

/// An open refused at its last refusal, the heap's book of its udp ports (links whose book the heap
/// refuses), once its runtime was made of the place it read out of its lend, its ports were handed
/// to its links and its rooms, faces and admission were made beside the lend, lets go of the lend
/// once, where it lies: what it made beside the lend, then the tables, then the arena, given back
/// once and every byte of it. Turned red by a refusal there that leaves the lend held (its arena
/// kept), lets go of it twice, or keeps the runtime that holds a count of the arena's memory.
#[cfg(feature = "udp-listen")]
#[test]
fn an_open_refused_at_its_ports_book_gives_its_arena_back_once() {
    use super::sim::SimLinks;
    use crate::arena::{HeldPlaces, OpenStorage, PlanFrom};
    use crate::engine::heap_refused;
    use crate::{LinkCount, OpenKeyIds};
    use wz_runtime_coop::link_cells::CountKind;
    use wz_runtime_coop::session_drive::{LinkOpenError, Locator, OpenedLink, SessionLinks};

    /// The bytes the heap refuses the ports' book.
    const BOOK_BYTES: usize = 64;

    /// The world's links, whose book of udp ports the heap refuses.
    struct BookRefused(SimLinks);

    impl SessionLinks<LinkCount> for BookRefused {
        type Pump = <SimLinks as SessionLinks<LinkCount>>::Pump;

        type Dial = <SimLinks as SessionLinks<LinkCount>>::Dial;

        type Group = <SimLinks as SessionLinks<LinkCount>>::Group;

        type Listener = <SimLinks as SessionLinks<LinkCount>>::Listener;

        wz_runtime_coop::with_heap_link_seams! {
            type Waits = <SimLinks as SessionLinks<LinkCount>>::Waits;

            fn waits(&self) -> Self::Waits {
                self.0.waits()
            }
        }

        fn open_acceptor(
            &self,
            port: u16,
        ) -> Result<OpenedLink<Self::Pump, LinkCount>, LinkOpenError> {
            self.0.open_acceptor(port)
        }

        fn open_initiator(
            &self,
            to: Locator,
        ) -> Result<OpenedLink<Self::Pump, LinkCount>, LinkOpenError> {
            self.0.open_initiator(to)
        }

        // The plan lays the links' cells out by the world's links, as an open over them does.
        const LINK_CELL_BYTES: usize = <SimLinks as SessionLinks<LinkCount>>::LINK_CELL_BYTES;

        fn link_cell_bytes(&self) -> usize {
            self.0.link_cell_bytes()
        }

        fn lend_ports(&mut self, _ports: <LinkCount as CountKind>::Ports) -> Result<(), usize> {
            Err(BOOK_BYTES)
        }
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let recorded = Recorded::leaked();
        let refused = CoopEngine::open_made_in(
            BookRefused(sim.links()),
            sim.clock(),
            sim.entropy(),
            client_config,
            SessionPolicy::defaults(),
            OpenKeyIds::none(),
            OpenStorage {
                memory: recorded,
                plan: PlanFrom::config(&HeldPlaces::NONE),
            },
        )
        .err();
        assert_eq!(refused, Some(OpenError::Arena(heap_refused(BOOK_BYTES))));
        recorded.given_back_once();
    });
}

/// A plan laid out when the build is compiled is the plan an open lays out at run time, row by
/// row: for a client of the build's limits, and for a client that dials as many endpoints as the
/// build admits and takes no face beside them, the shape a build of fixed limits lays its arena
/// out by. Turned red by a row the walk lays out at one time and not the other, or by a number of
/// the config the shape reads apart from the one the open reads.
#[test]
fn a_plan_laid_out_when_the_build_is_compiled_is_the_one_an_open_lays_out() {
    use crate::arena::PlanShape;
    // A build that takes no face beside its dial role's lays none out, whatever the limit.
    const CLIENT: PlanShape = PlanShape {
        max_faces: if crate::arena::TAKES_FACES {
            caps::MAX_FACES
        } else {
            0
        },
        accept_pending: caps::MAX_ACCEPT_PENDING,
        ..PlanShape::dial_only(0, 1024, &SessionPolicy::defaults())
    };
    const CLIENT_PLAN: Result<ArenaPlan, ArenaRefused> =
        ArenaPlan::planned(CLIENT, &SessionLimits::BUILD);
    assert_eq!(PlanShape::of(&client_config()), CLIENT);
    let at_open = ArenaPlan::of(&client_config(), &SessionLimits::defaults());
    assert!(
        at_open.is_ok(),
        "CONTROL: the build lays its own client out"
    );
    assert_eq!(CLIENT_PLAN, at_open);

    const DIALER: PlanShape =
        PlanShape::dial_only(caps::MAX_STATIC_CONNECT, 1024, &SessionPolicy::defaults());
    const DIALER_PLAN: Result<ArenaPlan, ArenaRefused> =
        ArenaPlan::planned(DIALER, &SessionLimits::BUILD);
    let dialer = CoopConfig {
        endpoints: vec![String::from("udp/127.0.0.1:7447"); caps::MAX_STATIC_CONNECT],
        max_faces: 0,
        accept_pending: 0,
        limits: SessionLimits::BUILD,
        ..client_config()
    };
    assert_eq!(PlanShape::of(&dialer), DIALER);
    let at_open = ArenaPlan::of(&dialer, &SessionLimits::BUILD);
    assert!(at_open.is_ok(), "CONTROL: the build lays the dialer out");
    let (Ok(at_build), Ok(at_open)) = (&DIALER_PLAN, &at_open) else {
        unreachable!("both laid out");
    };
    assert!(
        at_build.rows().eq(at_open.rows()),
        "row by row: {at_build:?} against {at_open:?}"
    );
    assert_eq!(at_build.reserved_bytes(), at_open.reserved_bytes());
    assert_eq!(DIALER_PLAN.as_ref(), Ok(at_open));
}

/// The rows of a client at the build's limits, the ones a session opens at, that dials as many
/// endpoints as the build admits and advertises a batch of 1024 bytes, as a build of fixed limits
/// lays them out when it is compiled.
const fn dialer_rows() -> crate::arena::ArenaRegion {
    match crate::arena::ArenaRegion::of(
        crate::arena::PlanShape::dial_only(
            caps::MAX_STATIC_CONNECT,
            1024,
            &SessionPolicy::defaults(),
        ),
        SessionLimits::BUILD,
    ) {
        Ok(region) => region,
        Err(_) => panic!("the build lays a client out"),
    }
}

/// [`dialer_rows`] as a build states its region.
static DIALER_REGION: crate::arena::ArenaRegion = dialer_rows();

/// A client of [`DIALER_REGION`]'s shape and limits that dials `dials` endpoints.
fn dialer_client(dials: usize) -> CoopConfig {
    CoopConfig {
        endpoints: vec![String::from("udp/127.0.0.1:7447"); dials],
        max_faces: 0,
        limits: SessionLimits::BUILD,
        ..client_config()
    }
}

/// The build's limits with one limit moved off its value: limits a region of the build's was not
/// laid out for.
fn other_than_build() -> SessionLimits {
    other_than(SessionLimits::BUILD)
}

/// `limits` with the subscribers' limit moved off its value and every other limit left as it was:
/// limits a region laid out under `limits` was not laid out for, which still admit the faces a
/// config of that region states.
fn other_than(limits: SessionLimits) -> SessionLimits {
    let moved = if limits.max_subscriptions() == Quota::at_most(2) {
        1
    } else {
        2
    };
    let mut other = limits;
    other
        .select_max_subscriptions(Quota::at_most(moved))
        .expect("the build admits a few subscribers");
    assert_ne!(
        other, limits,
        "CONTROL: the limits differ from the ones moved off"
    );
    other
}

/// `plan` as a region keeps it: where the open lays its plans out a region lists no row
/// (`arena::RegionPlan`), as the open's plan that takes it on lists none, so what a region lays out
/// is the plan's sums and its layers' rows, the number of its rows among them, and no list.
fn as_a_region_keeps(plan: ArenaPlan) -> ArenaPlan {
    #[cfg(feature = "runtime-plan")]
    {
        let mut open = crate::arena::OpenPlan::blank();
        open.take_on(&plan);
        let mut kept = ArenaPlan::vacant();
        kept.take_on(&open);
        kept
    }
    #[cfg(not(feature = "runtime-plan"))]
    {
        plan
    }
}

/// `plan` in the form a region keeps it and an open by the region reads it where it lies
/// (`arena::RegionPlan`): where the open lays its plans out, a plan that lists no row.
#[cfg(not(wz_on_use))]
fn as_an_open_reads(plan: ArenaPlan) -> crate::arena::RegionPlan {
    #[cfg(feature = "runtime-plan")]
    {
        let mut open = crate::arena::OpenPlan::blank();
        open.take_on(&plan);
        open
    }
    #[cfg(not(feature = "runtime-plan"))]
    {
        plan
    }
}

/// A region lays out, for an open of a config of its shape and limits, the rows an open of its own
/// shape lays out from the config, whether the config dials as many endpoints as the region holds
/// rows for or fewer, and admits handshakes it never takes, listening on nothing. A config that
/// dials more, listens, advertises another batch, admits another face or holds other limits is
/// refused under what differs, and is laid out no row. Turned red by a region that lays its rows
/// out for a config it was not laid out for, or refuses one it was.
#[test]
fn a_region_lays_out_its_rows_for_its_own_shape_and_limits_alone() {
    let lay_out = |config: &CoopConfig| {
        let mut plan = ArenaPlan::vacant();
        DIALER_REGION.lay_out_on(&mut plan, config).map(|()| plan)
    };
    let most = ArenaPlan::of(
        &dialer_client(caps::MAX_STATIC_CONNECT),
        &SessionLimits::BUILD,
    )
    .map(as_a_region_keeps);
    assert!(most.is_ok(), "CONTROL: the build lays a client out");
    assert_ne!(
        dialer_client(1).accept_pending,
        0,
        "CONTROL: the client admits handshakes it never takes"
    );
    assert_eq!(lay_out(&dialer_client(caps::MAX_STATIC_CONNECT)), most);
    assert_eq!(lay_out(&dialer_client(1)), most);
    assert_eq!(
        lay_out(&dialer_client(caps::MAX_STATIC_CONNECT + 1)),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::MaxStaticConnect,
            why: UnlentRows::OverCeiling {
                value: caps::MAX_STATIC_CONNECT + 1,
                ceiling: caps::MAX_STATIC_CONNECT,
            },
        })
    );
    let other_shape = Err(ArenaRefused::Limit {
        limit: ArenaLimit::ShapeDiffersFromBuild,
        why: UnlentRows::NoCeiling,
    });
    assert_eq!(
        lay_out(&CoopConfig {
            batch_size: 512,
            ..dialer_client(1)
        }),
        other_shape
    );
    assert_eq!(
        lay_out(&CoopConfig {
            max_faces: 1,
            ..dialer_client(1)
        }),
        other_shape
    );
    assert_eq!(
        lay_out(&CoopConfig {
            listen: vec![String::from("tcp/127.0.0.1:7447")],
            ..dialer_client(1)
        }),
        other_shape
    );
    assert_eq!(
        lay_out(&CoopConfig {
            limits: other_than_build(),
            ..dialer_client(1)
        }),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::LimitsDifferFromBuild,
            why: UnlentRows::NoCeiling,
        })
    );
}

/// A region laid out with the engine's places holds every row an open over a config of its shape
/// lays out at the open, the links' cells, the rooms, the ABI's places, the runtime's span and the
/// engine's place after the tables included, so an open by it takes the plan whole and lays out
/// no row. Turned red by a region that leaves a place out (`OpenRegion::laid` laying none) or
/// sizes one by anything but the engine's types and the ABI's constants. The forms that reserve
/// an arena alone: on use neither plan lays out a row or a byte
/// (`tests::on_use::an_on_use_plan_lays_out_no_place_for_the_engine_the_rooms_or_the_runtime`).
#[cfg(not(wz_on_use))]
#[test]
fn a_region_with_the_engines_places_holds_every_row_an_open_lays_out() {
    use crate::arena::HeldPlaces;

    let held = HeldPlaces::handle(core::alloc::Layout::from_size_align(40, 8).expect("a layout"));
    let config = dialer_client(caps::MAX_STATIC_CONNECT);
    let region = SimEngine::open_region(dialer_rows(), held).expect("the engine's places lay out");
    let at_open =
        plan_over::<SimLinks, SetClock>(&config, &held).expect("the build lays a client out");
    region.admit(&config).expect("the region admits its own");
    let tables = ArenaPlan::planned(
        crate::arena::PlanShape::dial_only(
            caps::MAX_STATIC_CONNECT,
            1024,
            &SessionPolicy::defaults(),
        ),
        &SessionLimits::BUILD,
    )
    .expect("the build lays a client out");
    assert!(
        region.reserved_bytes() > tables.reserved_bytes(),
        "CONTROL: the places take bytes past the tables"
    );
    assert_eq!(*region.region().plan(), as_an_open_reads(at_open.clone()));
    assert_eq!(region.reserved_bytes(), at_open.reserved_bytes());
}

/// A place of the ABI's that asks for more alignment than a span of the arena starts on refuses
/// the region when it is laid out, as it refuses an open over a config, and leaves no region to
/// open by. Turned red by a region laid out past the refusal of its places.
#[test]
fn a_region_whose_places_the_arena_cannot_hold_is_refused() {
    use crate::arena::HeldPlaces;
    use wz_session_core::bounded::ARENA_ALIGN;

    let over = core::alloc::Layout::from_size_align(8, ARENA_ALIGN * 2).expect("a layout");
    assert_eq!(
        SimEngine::open_region(dialer_rows(), HeldPlaces::handle(over)).err(),
        Some(ArenaRefused::TooLarge)
    );
    assert!(
        SimEngine::open_region(dialer_rows(), HeldPlaces::NONE).is_ok(),
        "CONTROL: the region of no place of the ABI's lays out"
    );
}

/// An open whose rows come from a region reserves the arena an open of the same config lays out
/// from the config, and an open of limits the region was not laid out for is refused before
/// anything is dialled. Turned red by an open that reads the region apart from the config, or
/// lends from a region it should refuse.
#[test]
fn an_open_by_a_region_reserves_the_plan_its_config_lays_out_and_no_other() {
    use crate::arena::{ArenaRegion, HeldPlaces, OpenRegion, OpenStorage, PlanFrom, PlanShape};

    let laid = |rows: ArenaRegion| -> &'static OpenRegion {
        Box::leak(Box::new(
            SimEngine::open_region(rows, HeldPlaces::NONE).expect("the engine's places lay out"),
        ))
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let open_by = |config: CoopConfig, region: &'static OpenRegion| {
            sim.try_open_made_in(
                sim.entropy(),
                move || config,
                SessionPolicy::defaults(),
                OpenStorage {
                    memory: &AllocatorMemory,
                    plan: PlanFrom::Regions(region),
                },
            )
        };
        let own = laid(
            ArenaRegion::of(PlanShape::of(&sim.config()), sim.config().limits)
                .expect("the build's limits lay an arena out"),
        );
        let engine = open_by(sim.config(), own).expect("the session opens");
        let plan = sim_plan(&sim.config()).expect("the build's limits lay an arena out");
        assert_eq!(Some(engine.arena_bytes()), plan.reserved_bytes());
        let refused = open_by(
            CoopConfig {
                endpoints: vec![format!("udp/{NOBODY_AT}")],
                open_timeout_ms: 300,
                limits: other_than_build(),
                ..dialer_client(0)
            },
            laid(dialer_rows()),
        )
        .err();
        assert_eq!(
            refused,
            Some(OpenError::Arena(ArenaRefused::Limit {
                limit: ArenaLimit::LimitsDifferFromBuild,
                why: UnlentRows::NoCeiling,
            }))
        );
        assert_eq!(
            sim.addressed_to(NOBODY_AT),
            0,
            "a refused open dials nothing"
        );
    });
}

/// A set of regions admits a config by the first region whose shape admits it, the config's limits
/// held to the set's once that region is found; a config no region admits is refused under what
/// the first region refused it for, the refusal a shape kept where the build could not lay it out
/// among them. Turned red by a set that takes a later region over the first that admits, that
/// skips a region's refusal for a later one's, or that admits a config of other limits.
#[test]
fn a_set_of_regions_admits_a_config_by_the_first_region_of_its_shape() {
    use crate::arena::{HeldPlaces, OpenRegions, PlanShape, RegionSet};

    let client = |batch| {
        Ok(PlanShape::dial_only(
            caps::MAX_STATIC_CONNECT,
            batch,
            &SessionPolicy::defaults(),
        ))
    };
    assert_eq!(
        dialer_client(1).batch_size,
        1024,
        "CONTROL: the dialer advertises the first region's batch"
    );
    let kept = SimEngine::open_regions(
        SessionLimits::BUILD,
        [Err(ArenaRefused::TooLarge), client(1024), client(512)],
        HeldPlaces::NONE,
    );
    assert_eq!(kept.refused(), Some(ArenaRefused::TooLarge));
    let kept: &OpenRegions = &kept;
    let batch_of =
        |set: &OpenRegions, config: &CoopConfig| set.admitted(config).map(|r| r.shape().batch);
    assert_eq!(batch_of(kept, &dialer_client(1)), Ok(1024));
    assert_eq!(
        batch_of(
            kept,
            &CoopConfig {
                batch_size: 512,
                ..dialer_client(caps::MAX_STATIC_CONNECT)
            }
        ),
        Ok(512)
    );
    assert_eq!(
        batch_of(
            kept,
            &CoopConfig {
                batch_size: 256,
                ..dialer_client(1)
            }
        ),
        Err(ArenaRefused::TooLarge),
        "refused under the first region's refusal"
    );
    assert_eq!(
        batch_of(
            kept,
            &CoopConfig {
                limits: other_than_build(),
                ..dialer_client(1)
            }
        ),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::LimitsDifferFromBuild,
            why: UnlentRows::NoCeiling,
        })
    );
    let laid = SimEngine::open_regions(
        SessionLimits::BUILD,
        [client(1024), client(512)],
        HeldPlaces::NONE,
    );
    assert_eq!(laid.refused(), None);
    let laid: &OpenRegions = &laid;
    assert_eq!(
        batch_of(
            laid,
            &CoopConfig {
                batch_size: 512,
                ..dialer_client(caps::MAX_STATIC_CONNECT + 1)
            }
        ),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::MaxStaticConnect,
            why: UnlentRows::OverCeiling {
                value: caps::MAX_STATIC_CONNECT + 1,
                ceiling: caps::MAX_STATIC_CONNECT,
            },
        }),
        "refused under the first region's refusal, not the second's"
    );
}

/// Each region of a set holds what the region of its shape alone holds: the same arena, so a set
/// lays out no row a region would not. Turned red by a set that lays a shape out under other
/// limits or without the engine's places.
#[test]
fn a_set_of_regions_holds_what_each_region_alone_holds() {
    use crate::arena::{HeldPlaces, OpenRegions, PlanShape};

    let shape = PlanShape::dial_only(caps::MAX_STATIC_CONNECT, 1024, &SessionPolicy::defaults());
    let alone = SimEngine::open_region(dialer_rows(), HeldPlaces::NONE)
        .expect("the engine's places lay out");
    let set: &OpenRegions =
        &SimEngine::open_regions(SessionLimits::BUILD, [Ok(shape)], HeldPlaces::NONE);
    assert_eq!(set.limits(), alone.limits());
    match set.regions() {
        [Ok(region)] => {
            assert_eq!(region, alone.region());
            assert_eq!(region.reserved_bytes(), alone.reserved_bytes());
        }
        other => panic!("one region laid out, not {other:?}"),
    }
}

/// A set of regions admits a session by the same region whether its type states their number (an
/// array, as a build's set is) or not (a slice), and a region alone admits as a set of its one
/// shape: the open is made for the type of the regions it is handed, and every form asks the
/// shape, then the limits. Turned red by a form that admits by another rule than the others.
#[test]
fn every_form_of_a_set_of_regions_admits_by_one_rule() {
    use crate::arena::{HeldPlaces, OpenRegions, PlanShape, RegionSet, ShapeRegion};

    let shape = PlanShape::dial_only(caps::MAX_STATIC_CONNECT, 1024, &SessionPolicy::defaults());
    let alone = SimEngine::open_region(dialer_rows(), HeldPlaces::NONE)
        .expect("the engine's places lay out");
    let sized = SimEngine::open_regions(SessionLimits::BUILD, [Ok(shape)], HeldPlaces::NONE);
    let unsized_set: &OpenRegions = &sized;
    let shape_of =
        |admitted: Result<&ShapeRegion, ArenaRefused>| admitted.map(|region| *region.shape());
    assert_eq!(
        shape_of(sized.admitted(&dialer_client(1))),
        Ok(shape),
        "CONTROL: the set admits a session of its own shape"
    );
    let sessions = [
        dialer_client(1),
        dialer_client(caps::MAX_STATIC_CONNECT),
        dialer_client(caps::MAX_STATIC_CONNECT + 1),
        CoopConfig {
            batch_size: 512,
            ..dialer_client(1)
        },
        CoopConfig {
            limits: other_than_build(),
            ..dialer_client(1)
        },
    ];
    for config in &sessions {
        let by_set = shape_of(sized.admitted(config));
        assert_eq!(shape_of(unsized_set.admitted(config)), by_set);
        assert_eq!(shape_of(alone.admitted(config)), by_set);
    }
}

/// An open handed a set of regions takes the region of its config's shape and reserves the plan
/// that config lays out, and refuses a config of other limits before it dials; with the config's
/// own rows beside the set (`runtime-plan`), that config opens by its rows. A stand-in serves one
/// session, so each open that dials has one of its own at the address. Turned red by an open by a
/// set that reserves another region's arena, opens a config of other limits by a region, or
/// refuses one the set does not admit where the walk is beside it.
#[test]
fn an_open_by_a_set_of_regions_takes_the_region_of_its_shape() {
    use crate::arena::{HeldPlaces, OpenRegions, OpenStorage, PlanFrom, PlanShape};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let other_batch = if sim.config().batch_size == 512 {
            1024
        } else {
            512
        };
        let own: &'static OpenRegions = Box::leak(Box::new(SimEngine::open_regions(
            sim.config().limits,
            [
                Ok(PlanShape::of(&CoopConfig {
                    batch_size: other_batch,
                    ..sim.config()
                })),
                Ok(PlanShape::of(&sim.config())),
            ],
            HeldPlaces::NONE,
        )));
        let open_by = |config: CoopConfig, plan: PlanFrom| {
            sim.try_open_made_in(
                sim.entropy(),
                move || config,
                SessionPolicy::defaults(),
                OpenStorage {
                    memory: &AllocatorMemory,
                    plan,
                },
            )
        };
        let router = sim.stand_in(CatchAll::None);
        let engine =
            open_by(sim.config(), PlanFrom::Regions(own)).expect("the session opens by its region");
        let own_plan = sim_plan(&sim.config()).expect("the build's limits lay an arena out");
        assert_eq!(Some(engine.arena_bytes()), own_plan.reserved_bytes());
        drop(engine);
        drop(router);
        // Moved off the set's own limits, so the config keeps the faces they admit.
        let other = || CoopConfig {
            limits: other_than(sim.config().limits),
            ..sim.config()
        };
        assert_eq!(
            open_by(other(), PlanFrom::Regions(own)).err(),
            Some(OpenError::Arena(ArenaRefused::Limit {
                limit: ArenaLimit::LimitsDifferFromBuild,
                why: UnlentRows::NoCeiling,
            }))
        );
        #[cfg(feature = "runtime-plan")]
        {
            let either = PlanFrom::RegionsElseConfig {
                regions: own,
                held: &HeldPlaces::NONE,
            };
            let router = sim.stand_in(CatchAll::None);
            let engine = open_by(sim.config(), either).expect("the session opens by its region");
            assert_eq!(Some(engine.arena_bytes()), own_plan.reserved_bytes());
            drop(engine);
            drop(router);
            let _router = sim.stand_in(CatchAll::None);
            let engine = open_by(other(), either).expect("the session opens by its config's rows");
            let plan = sim_plan(&other()).expect("the other limits lay an arena out");
            assert_eq!(Some(engine.arena_bytes()), plan.reserved_bytes());
        }
    });
}

/// A listener's shape is the shape of a config that listens on one stream endpoint with those
/// numbers, whether it dials or not, and an udp listener's that of one on `udp/`; the handshakes
/// are compared as the regions compare them, a session that listens holding its own. Turned red by
/// a constructor that leaves a number of the config out of the shape, which no config's region
/// would then admit.
#[test]
fn a_listeners_shape_is_the_shape_of_its_config() {
    use crate::arena::PlanShape;

    let listener = |dials: usize, listen: &str| CoopConfig {
        endpoints: vec![String::from("tcp/127.0.0.1:7448"); dials],
        listen: vec![String::from(listen)],
        max_faces: 3,
        accept_pending: 2,
        ..client_config()
    };
    for dials in [0, 1] {
        let config = listener(dials, "tcp/127.0.0.1:7447");
        assert_eq!(
            PlanShape::listening(dials, 3, 2, config.batch_size, &SessionPolicy::defaults()),
            PlanShape::of(&config),
            "{dials} dials"
        );
        #[cfg(feature = "udp-listen")]
        {
            let config = listener(dials, "udp/127.0.0.1:7447");
            assert_eq!(
                PlanShape::listening(dials, 3, 2, config.batch_size, &SessionPolicy::defaults())
                    .over_udp(),
                PlanShape::of(&config),
                "{dials} dials on udp"
            );
        }
    }
}

/// A group member's shape is the shape of a config that joins one group of that batch, its
/// handshakes left to the region as a session that listens on nothing leaves them. Turned red by a
/// constructor that leaves the group or its batch out of the shape.
#[cfg(feature = "group")]
#[test]
fn a_group_members_shape_is_the_shape_of_its_config() {
    use crate::arena::PlanShape;

    let config = CoopConfig {
        endpoints: Vec::new(),
        groups: vec![group_join(2_048)],
        max_faces: 0,
        ..client_config()
    };
    assert_eq!(
        PlanShape::joining(config.batch_size, 2_048, &SessionPolicy::defaults()),
        PlanShape {
            accept_pending: 0,
            ..PlanShape::of(&config)
        }
    );
}

/// A group whose members' keyexprs are each their own counts every member's aliases at its face's
/// place in the session's pool, and each other face one peer's.
#[cfg(feature = "multicast-declarations")]
#[test]
fn a_groups_face_counts_every_members_aliases_in_the_pool() {
    use crate::arena::{faces_aliases, GROUP_FACE_ALIASES};
    assert_eq!(faces_aliases(3, 0, 16), 48, "CONTROL: no group's face");
    assert_eq!(
        faces_aliases(3, 1, 16),
        2 * 16 + GROUP_FACE_ALIASES,
        "two faces of one peer and one group's"
    );
    assert_eq!(
        GROUP_FACE_ALIASES,
        caps::MAX_GROUP_MEMBERS * caps::MAX_MEMBER_KEYEXPRS
    );
}

/// The planes the session's state owns lie in the session's own memory, reached by its engine and
/// its tasks through handles that count nothing: each in the place its plan laid out for it in the
/// arena where the open lays the plan out, and in its field of the state (`StatePlaces`) where it
/// does not: the region, the head of the block the arena is the tail of, where the build fixes the
/// session's shape, or the session's own state where its tables take their memory on use. Turned
/// red by a plane made on the heap apart from that state, or by one placed anywhere but where its
/// build puts it.
#[test]
#[cfg(any(feature = "queryable", feature = "connectivity"))]
fn a_sessions_planes_lie_in_its_own_arena() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let places = engine.plane_places();
        assert!(!places.is_empty(), "the build has a plane");
        for at in places {
            #[cfg(wz_lent)]
            assert!(engine.arena_holds(at), "the plane lies in the arena");
            #[cfg(not(wz_lent))]
            assert!(engine.state_holds(at), "the plane lies in the state");
        }
    });
}

/// A session's engine lies in the session's own arena, and is reached through its row while the
/// session is open and by no handle once it is closed, though a holder still keeps it. Turned red
/// by an engine written anywhere but the place its plan laid out, or by a close that leaves its row
/// held. A session whose tables take their memory on use holds its engine apart from its arena
/// (`tests::on_use`), and is held here to its row alone.
#[test]
fn a_sessions_engine_lies_in_its_own_arena_and_is_reached_until_it_closes() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        #[cfg(not(wz_on_use))]
        assert!(engine.arena_holds(EngineHold::as_ptr(&engine).cast()));
        let handle = EngineHold::downgrade(&engine);
        assert!(handle
            .upgrade()
            .is_some_and(|reached| EngineHold::ptr_eq(&reached, &engine)));
        wz_capi_port::SessionDrive::close(&*engine);
        assert!(
            handle.upgrade().is_none(),
            "closed, it is reached by no handle"
        );
    });
}

/// A session its dial role's lost link ended, with no redial, reads closed through a handle by
/// the row's mark alone, as one its program closed does, though the handle still reaches the
/// engine, which the row holds; the program's close then lets the row go, so the next open takes
/// it, and a second close lets go of nothing twice. Turned red by a step's end of the session that
/// leaves the row's mark current (no `ReachEngine::end`), a handle that reads an open session
/// closed, or a close that lets go of nothing because a step said the session closed first.
#[test]
fn a_session_a_lost_link_ended_reads_closed_through_its_handle() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let handle = EngineHold::downgrade(&engine);
        assert!(handle.is_open(), "an open session's handle reads it open");
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the lost link to end the session", || {
            wz_capi_port::SessionDrive::is_closed(&*engine)
        });
        assert!(!handle.is_open(), "ended by its step, it reads closed");
        assert!(
            handle.upgrade().is_some(),
            "the row still holds the engine a step ended"
        );
        wz_capi_port::SessionDrive::close(&*engine);
        assert!(
            handle.upgrade().is_none(),
            "the close vacates the row of a session a step ended"
        );
        wz_capi_port::SessionDrive::close(&*engine);
        assert!(!handle.is_open(), "a second close changes nothing");
    });
}

/// Where each face is read where it lies (no `wz_round`), each face's Router stages its chains in
/// the session's one pool, which holds the session's `REASSEMBLY_CHAINS` however many faces are
/// read where they lie, and the faces are laid out a row each, of one face's read slot and send
/// place, the dial role's among them. The table of read slots is lent wherever the face table has
/// places past the dial role's (`TAKES_FACES`), a group's among them, whose row holds the group's
/// session; a build of the dial role's face alone keeps its one row inline in the engine's place.
/// Turned red by a pool that grows with the faces (`ArenaPlan::lay_out`), by a build with groups
/// and no `listen` that lends no table, or, where the table is lent, by a table without a row for
/// each place (`ArenaPlan::lay_direct_faces`). A session whose tables take their memory on use
/// lays out no such row, each face being made at its place's first face, and no pool: turned red
/// there by a row laid out for them (`DIRECT_FACE_ROWS`).
#[cfg(not(wz_round))]
#[test]
fn each_face_read_where_it_lies_claims_its_chains_from_the_sessions_one_pool() {
    let config = CoopConfig {
        max_faces: BESIDE_DIAL,
        ..client_config()
    };
    let plan = sim_plan(&config).expect("lays an arena out");
    let sets = plan.peers().sets();
    if crate::arena::TAKES_FACES {
        assert!(
            sets > 1,
            "CONTROL: the face table has places past the dial role's"
        );
    }
    assert_eq!(plan.reassembly().1, caps::REASSEMBLY_CHAINS);
    // On use each chain takes a buffer of its own, so no table of them is laid out.
    #[cfg(not(wz_on_use))]
    assert_eq!(
        row(&plan, "reassembly buffers").count,
        caps::REASSEMBLY_CHAINS
    );
    #[cfg(wz_on_use)]
    assert!(plan.rows().all(|laid| laid.part() != "reassembly buffers"));
    let direct = plan.rows().find(|row| row.part() == "direct faces");
    #[cfg(not(wz_on_use))]
    if crate::arena::TAKES_FACES {
        let direct = direct.expect("a row of the faces' table, the dial role's among them");
        assert_eq!(
            direct.count, sets,
            "a row for each place, a group's among them"
        );
        assert_eq!(direct.entry_bytes, SimEngine::DIRECT_FACE_BYTES);
        return;
    }
    // The table of one row lies in the engine's place, and on use each face is made at its
    // place's first face.
    assert!(
        direct.is_none(),
        "no row is laid out for a face's read slot"
    );
}

/// Where the arena lends the tables, the session's table of faces is lent a place for each place of
/// the table, the dial role's among them, each of the bytes of the engine's place: the face's row,
/// its told column and the engine's record of the face beside them. Where the links are tasks of
/// the session (`wz_round`) no table of read slots is laid out beside it. Turned red by a plan
/// that lays out no such row (`lay_out_open` without `ArenaPlan::lay_face_rows`), or one of
/// another count than the places or of other bytes than the engine's place.
#[cfg(wz_lent)]
#[test]
fn the_face_table_is_lent_the_engines_place_for_each_place() {
    let config = CoopConfig {
        max_faces: BESIDE_DIAL,
        ..client_config()
    };
    let plan = sim_plan(&config).expect("lays an arena out");
    let sets = plan.peers().sets();
    let places = row(&plan, "face rows");
    assert_eq!(places.count, sets, "a row for each place");
    let span = |bytes| wz_session_core::bounded::Arena::span(bytes).expect("within the space");
    assert_eq!(places.entry_bytes, span(SimEngine::FACE_ROW_BYTES));
    #[cfg(wz_round)]
    assert!(
        plan.rows().all(|laid| laid.part() != "direct faces"),
        "no table of read slots where the links are tasks"
    );
}

/// An open's plan lays out what a listed plan of the same session lays out, every sum and every
/// layer's rows, and lists no row, so the open's frame holds no table of them; a listed plan taken
/// on by an open's plan, as a region's is, is the same plan, in the lent form and on use. Turned
/// red by a walk whose sums depend on the list it keeps, or a `take_on` that leaves a sum or a
/// layer's rows behind.
#[cfg(feature = "runtime-plan")]
#[test]
fn an_open_s_plan_lays_out_a_listed_plan_s_sums_and_lists_no_row() {
    let config = client_config();
    let listed = ArenaPlan::of(&config, &config.limits).expect("lays an arena out");
    let mut open = crate::arena::OpenPlan::blank();
    open.count(&config, &config.limits)
        .expect("lays an arena out");
    assert!(
        listed.reassembly().1 > 0,
        "CONTROL: the listed plan counts the chains"
    );
    // On use no plan lists a row, each table taking its own memory, so the sums are all the two
    // plans have to share.
    #[cfg(not(wz_on_use))]
    assert!(
        listed.rows().count() > 0,
        "CONTROL: the listed plan lists its rows"
    );
    assert_eq!(open.rows().count(), 0);
    assert_eq!(open.reserved_bytes(), listed.reserved_bytes());
    assert_eq!(open.transport(), listed.transport());
    assert_eq!(open.session(), listed.session());
    assert_eq!(open.places(), listed.places());
    let mut taken = crate::arena::OpenPlan::blank();
    taken.take_on(&listed);
    assert_eq!(taken, open);
}

/// A plan that takes a laid plan on is that plan, whatever it held before: every sum, every layer's
/// rows and every listed row, so the plan an open made is replaced whole and keeps nothing of its
/// own. Turned red by a `take_on` that leaves a sum, a layer's rows or a listed row of the plan it
/// overwrote as it was.
#[cfg(feature = "runtime-plan")]
#[test]
fn a_plan_taken_on_is_the_laid_plan_whatever_it_held() {
    let laid = ArenaPlan::of(
        &dialer_client(caps::MAX_STATIC_CONNECT),
        &SessionLimits::BUILD,
    )
    .expect("the build lays a client out");
    let mut taken = ArenaPlan::of(&dialer_client(1), &other_than_build())
        .expect("the other limits lay a client out");
    assert_ne!(
        taken, laid,
        "CONTROL: the plan written over differs from the one taken on"
    );
    taken.take_on(&laid);
    assert_eq!(taken, laid);
}

/// A region lays its plan out over a plan that held another as over a vacant one, in a build that
/// lays its plans out at the open and in one that does not: the open lays the region's plan over
/// the plan it made, which keeps nothing of its own. Turned red by a `lay_out_on` that leaves a sum,
/// a layer's rows or a listed row of the plan it lays out over as it was.
#[test]
fn a_region_lays_its_plan_over_one_that_held_another() {
    let config = dialer_client(caps::MAX_STATIC_CONNECT);
    let mut vacant = ArenaPlan::vacant();
    DIALER_REGION
        .lay_out_on(&mut vacant, &config)
        .expect("the region admits a client of its own shape");
    let mut held = ArenaPlan::of(&dialer_client(1), &other_than_build())
        .expect("the other limits lay a client out");
    assert_ne!(
        held, vacant,
        "CONTROL: the plan laid over differs from the region's"
    );
    DIALER_REGION
        .lay_out_on(&mut held, &config)
        .expect("the region admits a client of its own shape");
    assert_eq!(held, vacant);
}
