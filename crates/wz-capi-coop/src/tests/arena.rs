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
use wz_session_core::bounded::{BoundedVec, Lent};
use wz_session_core::caps;
use wz_session_core::limit_binding::{LimitValue, Quota, UnlentRows};
use wz_session_core::limits::{SessionLimits, CAPACITY_LIMITS, SESSION_LIMITS};
use wz_session_core::policy::SessionPolicy;
use wz_session_core::row_pool::{MAX_POOL_ROWS, OWN_ROWS};

use super::entity_tables::lowered;
#[cfg(feature = "liveliness")]
use super::entity_tables::open_under;
use super::sim::{each_seed, SetClock, Sim, SimEngine, SimLinks, STAND_IN_AT};
use super::{client_config, CatchAll, Command};
use crate::arena::SessionArena;
use crate::arena::{entity_rows, key_bytes, table_rows, EntityRows};
use crate::arena::{AllocatorMemory, AnyMemory, ArenaLimit, ArenaMemory, ArenaPlan, ArenaRefused};
use crate::{ClockSource, CoopConfig, CoopLinks, EngineHold, OpenError};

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
    memory: AnyMemory,
) -> Result<EngineHold<SimEngine>, OpenError> {
    let config = sim.config().under(limits);
    sim.try_open_made_in(
        sim.entropy(),
        config,
        SessionPolicy::defaults(),
        crate::arena::OpenStorage {
            memory,
            plan: crate::arena::PlanFrom::config(),
        },
    )
}

/// The count of a link row of a pool of `pool` for `links` links: the pool's, at most the links,
/// in a build that listens; one for each link in a build that only dials, whose links keep buffers
/// of their own. Read where the plan lays the links' rows out.
#[cfg(not(wz_link_pipeline))]
fn pooled(pool: usize, links: usize) -> usize {
    if cfg!(feature = "listen") {
        pool.min(links)
    } else {
        links
    }
}

/// How many links `plan` holds: the count every form keeps (`ArenaPlan::links`), which in a form
/// that lays the links' tables out is also its row of transmit rings.
#[cfg(feature = "listen")]
fn link_places(plan: &ArenaPlan) -> usize {
    #[cfg(wz_links_lent)]
    assert_eq!(
        laid_link_places(plan),
        plan.links(),
        "a ring laid out for each link"
    );
    plan.links()
}

/// How many links `plan` holds in a build that only dials, which counts them by its rows alone.
#[cfg(all(not(feature = "listen"), wz_links_lent))]
fn link_places(plan: &ArenaPlan) -> usize {
    laid_link_places(plan)
}

/// The places laid out for `plan`'s links: its transmit rows, a ring for each link.
#[cfg(wz_links_lent)]
fn laid_link_places(plan: &ArenaPlan) -> usize {
    row(plan, "link transmit slots").count
}

/// How many receive buffers `plan`'s links hold at most: the row of the pool the arena lends.
#[cfg(any(feature = "listen", all(feature = "host-pages", wz_face_spans)))]
fn link_receive_buffers(plan: &ArenaPlan) -> usize {
    #[cfg(wz_links_lent)]
    {
        row(plan, "link receive buffers").count
    }
    #[cfg(not(wz_links_lent))]
    {
        plan.links()
    }
}

/// The row of `plan` named `part`.
fn row(plan: &ArenaPlan, part: &str) -> crate::arena::ArenaRow {
    plan.rows()
        .find(|row| row.part() == part)
        .expect("the plan has the row")
}

/// The arena is the sum of its rows' spans, and lending every row from it brings its high-water
/// mark to its size: the plan the open reserves by is exactly what the rows take. The client
/// dials an endpoint, whose text is a row as every other part is. Every row holds something, but
/// the rows of the publishes the one-lock form keeps for its other faces on a session that keeps
/// none (`held-publish-drop = every-face`).
#[test]
fn the_reservation_is_the_plan_and_lending_every_row_fills_it() {
    let config = client_config().dial(vec!["tcp/127.0.0.1:7447".to_owned()]);
    let keeps_none = cfg!(all(wz_one_lock, any(feature = "listen", feature = "group")))
        && crate::engine::resolve_policy(&config).held_publish_drop()
            == wz_session_core::policy::HeldPublishDrop::EveryFace;
    let plan = config
        .plan(&SessionLimits::defaults())
        .expect("the build's limits lay an arena out");
    let reserved = plan.reserved_bytes().expect("within the address space");
    let empty: Vec<&str> = plan
        .rows()
        .filter(|row| row.bytes().is_none_or(|bytes| bytes == 0))
        .map(|row| row.part())
        .collect();
    let kept_by_none: &[&str] = if keeps_none {
        &["handed leg places", "handed legs"]
    } else {
        &[]
    };
    assert_eq!(
        empty, kept_by_none,
        "every other row holds something: {plan:?}"
    );
    let mut session = SessionArena::reserve(&plan, AnyMemory::of(&AllocatorMemory))
        .expect("the host has the memory");
    assert_eq!(session.bytes(), reserved);
    for row in plan.rows() {
        let bytes = row.span().expect("within the address space");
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

/// The arena an open of `config` over links of `L` on the clock `C` reserves, as the engine
/// plans it (`Session::open_holds`): its links' cells and their gates', the rooms of `L`'s
/// waits, the ABI's places, the place of the sockets of a config that looks its node up, and the
/// runtime's span and its planes. The plan is the engine's over any links and any clock, so the world's links on
/// its clock (`sim_plan`) and the host's on the host's (`tests::arena_host`) are each this one
/// reckoning; the links' cells are read off their type, as a region laid out when the build is
/// compiled reads them.
pub(super) fn plan_over<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    config: &super::Stated,
) -> Result<ArenaPlan, ArenaRefused> {
    let mut plan = ArenaPlan::vacant();
    plan_into::<L, C, { crate::arena::ARENA_ROWS }>(&mut plan, config)?;
    Ok(plan)
}

/// [`plan_over`] laid out on `plan`, a plan of any form as made: the one an open whose build
/// lays its plans out at the open makes (`arena::OpenPlan`) among them.
pub(super) fn plan_into<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    const ROWS: usize,
>(
    plan: &mut ArenaPlan<ROWS>,
    config: &super::Stated,
) -> Result<(), ArenaRefused> {
    let tables = crate::engine::RuntimeTables;
    let runtime = tables.placed_bytes::<C>().ok_or(ArenaRefused::TooLarge)?;
    let holds = crate::Session::<L, C>::open_holds(
        crate::LinksShape::of_type::<L, crate::LinkCount>(),
        runtime,
    );
    #[cfg(feature = "lookup-walk")]
    let holds = crate::engine::OpenHolds {
        lookup: config
            .look_ask()
            .map(|ask| crate::look_up::lookup_place(ask.port)),
        ..holds
    };
    let limits = crate::arena::LaidLimits::of(&config.limits);
    let counts = crate::arena::CountedRows::of(limits);
    crate::engine::lay_out_open(plan, &holds, config.shape(), limits, &counts)
}

/// The open lays the queues of the program's links past the first out as its last row: a memory that
/// gives each of them its own takes the arena's end off (`ArenaPlan::reserved_over`), and the first
/// link's queue and the wake stand inside what the open reserves. Turned red by a row laid out after
/// those queues.
#[cfg(wz_queues_parted)]
#[test]
fn the_queues_of_the_further_links_stay_the_last_row() {
    let runtime = crate::engine::RuntimeTables
        .placed_bytes::<SetClock>()
        .expect("the build's runtime");
    let holds = crate::Session::<SimLinks, SetClock>::open_holds(
        crate::LinksShape {
            program_queues: true,
            wake_bytes: 64,
            ..crate::LinksShape::of_type::<SimLinks, crate::LinkCount>()
        },
        runtime,
    );
    let config = client_config().with(|config| CoopConfig {
        max_faces: BESIDE_DIAL,
        ..config
    });
    let limits = crate::arena::LaidLimits::of(&config.limits);
    let counts = crate::arena::CountedRows::of(limits);
    let mut plan = ArenaPlan::vacant();
    crate::engine::lay_out_open(&mut plan, &holds, config.shape(), limits, &counts)
        .expect("the holds lay out");
    assert!(
        plan.rows()
            .any(|row| row.name == crate::arena::ArenaPart::LinksWake),
        "the wake is a row"
    );
    let last: Vec<_> = plan.rows().map(|row| row.name).collect();
    let mut queues = vec![crate::arena::ArenaPart::FirstLinkQueue];
    #[cfg(all(feature = "queryable", wz_rows_apart))]
    queues.push(crate::arena::ArenaPart::HeldQueries);
    // A build whose session takes no link beside the one it dials has no further link.
    if BESIDE_DIAL != 0 {
        queues.push(crate::arena::ArenaPart::FurtherLinkQueues);
    }
    assert!(last.ends_with(&queues), "{last:?}");
}

/// An open lays out what the stack its config chose asks, by that stack's shape alone: the wake's
/// place where that stack makes one, of its bytes, and no row for it where it makes none, whatever
/// the engine's own type of links does. Turned red by a hold read of the engine's type of links
/// where the shape answers, which leaves a region and the walk of one config a row apart.
#[cfg(feature = "app-transport")]
#[test]
fn a_session_lays_the_wake_of_the_stack_its_config_chose() {
    let runtime = crate::engine::RuntimeTables
        .placed_bytes::<SetClock>()
        .expect("the build's runtime");
    let of_type = crate::LinksShape::of_type::<SimLinks, crate::LinkCount>();
    let shape = crate::arena::PlanShape::dial_only(1, 2048, &SessionPolicy::defaults());
    let limits = SessionLimits::defaults();
    let limits = crate::arena::LaidLimits::of(&limits);
    let counts = crate::arena::CountedRows::of(limits);
    let laid = |wake_bytes: usize| {
        let holds = crate::Session::<SimLinks, SetClock>::open_holds(
            crate::LinksShape {
                wake_bytes,
                ..of_type
            },
            runtime,
        );
        let mut plan = ArenaPlan::vacant();
        crate::engine::lay_out_open(&mut plan, &holds, shape, limits, &counts)
            .expect("the holds lay out");
        plan
    };
    let wake = |plan: &ArenaPlan| {
        plan.rows()
            .find(|row| row.name == crate::arena::ArenaPart::LinksWake)
            .and_then(|row| row.bytes())
    };
    let (none, one) = (laid(0), laid(72));
    assert_eq!((wake(&none), wake(&one)), (None, Some(72)));
    assert_eq!(
        one.reserved_bytes(),
        none.reserved_bytes().map(|bytes| bytes + 80),
        "the wake's place alone, on the arena's alignment"
    );
}

/// The arena an open of `config` in the simulated world reserves, with no place of the ABI's.
fn sim_plan(config: &super::Stated) -> Result<ArenaPlan, ArenaRefused> {
    plan_over::<SimLinks, SetClock>(config)
}

/// An open whose memory has none to give is refused with the bytes it asked for, before anything
/// is dialled: the session's image's, with its arena after it in the region's form. The CONTROL is the same open with memory, which dials the stand-in, and the network
/// counts what it sent there.
#[test]
fn an_open_whose_arena_the_memory_refuses_dials_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let plan = sim_plan(&sim.config()).expect("the build's limits lay an arena out");
        let bytes = plan.reserved_bytes().expect("within the address space");
        let bytes = bytes
            + wz_session_core::bounded::Arena::span(SimEngine::IMAGE_BYTES)
                .expect("an image within the address space")
            + crate::engine::AfterArena::<wz_capi_port::PortCallbacks>::BYTES
            + wz_session_core::bounded::Arena::span(SessionLimits::defaults().key_arena_bytes())
                .expect("the keys within the address space");
        let refused =
            open_dialling(&sim, SessionLimits::defaults(), AnyMemory::of(&NoMemory)).err();
        assert_eq!(
            refused,
            Some(OpenError::Arena(ArenaRefused::NoMemory { bytes }))
        );
        assert_eq!(sim.addressed_to(STAND_IN_AT), 0, "nothing was dialled");

        let _opened = open_dialling(
            &sim,
            SessionLimits::defaults(),
            AnyMemory::of(&AllocatorMemory),
        )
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
        let refused = open_dialling(&sim, limits, AnyMemory::of(&AllocatorMemory)).err();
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
    let rows = |limits: &SessionLimits| {
        client_config().plan(limits).expect("lays an arena out");
        table_rows(limits).expect("under the build's").subscribers
    };
    assert_eq!(rows(&lowered), 2);
    assert_eq!(rows(&SessionLimits::defaults()), caps::MAX_SUBSCRIPTIONS);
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
    type Count = fn(&EntityRows) -> usize;
    let cases: [(ArenaLimit, usize, Select, Count); 4] = [
        (
            ArenaLimit::MaxPublishers,
            caps::MAX_PUBLISHERS,
            SessionLimits::select_max_publishers,
            |rows| rows.of_kind(wz_session_core::session_tables::EntityKind::Publisher),
        ),
        (
            ArenaLimit::MaxQueriers,
            caps::MAX_QUERIERS,
            SessionLimits::select_max_queriers,
            |rows| rows.of_kind(wz_session_core::session_tables::EntityKind::Querier),
        ),
        (
            ArenaLimit::MaxMatchingListeners,
            caps::MAX_MATCHING_LISTENERS,
            SessionLimits::select_max_matching_listeners,
            |rows| rows.of_kind(wz_session_core::session_tables::EntityKind::MatchingListener),
        ),
        (
            ArenaLimit::MaxDeclaredKeyexprs,
            caps::MAX_DECLARED_KEYEXPRS,
            SessionLimits::select_max_declared_keyexprs,
            |rows| rows.keyexprs,
        ),
    ];
    let rows = |limits: &SessionLimits| {
        client_config().plan(limits).expect("lays an arena out");
        entity_rows(limits).expect("under the build's")
    };
    let built = SessionLimits::defaults();
    for (limit, build, select, count) in cases {
        let name = limit.name();
        assert_eq!(count(&rows(&built)), build, "{name} with nothing stated");
        let mut one = SessionLimits::defaults();
        if build >= 1 && select(&mut one, Quota::at_most(1)).is_ok() {
            assert_eq!(count(&rows(&one)), 1, "{name} stated as one");
        }
        let mut over = SessionLimits::defaults();
        // A build that sizes the table by the limit has no value over it in its domain.
        if select(&mut over, Quota::at_most(build + 1)).is_ok() {
            assert_eq!(
                client_config().plan(&over),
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
    let fits = client_config()
        .with(|config| CoopConfig {
            batch_size: 512,
            ..config
        })
        .plan(&lowered)
        .expect("a batch the snapshot holds lays an arena out");
    assert_eq!(fits.link_bytes(), 512);
    #[cfg(wz_links_lent)]
    assert_eq!(
        row(&fits, "link receive buffers").entry_bytes,
        512 * crate::arena::LINK_RX_BATCHES
    );
    assert_eq!(
        client_config()
            .with(|config| CoopConfig {
                batch_size: 513,
                ..config
            })
            .plan(&lowered),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::PicoUnicastBatchBytes,
            why: UnlentRows::OverCeiling {
                value: 513,
                ceiling: 512,
            },
        })
    );
}

/// A batch under the handshake's room lays the links' buffers and slots out at the room, so the
/// widest InitAck and its cookie are sent and read whole before any batch is negotiated; a batch
/// past the room keeps buffers of its own length, the CONTROL. Turned red by buffers sized at the
/// advertised batch alone (`arena::link_capacity`), or a room short of the widest handshake
/// message with a stream's length in front of it.
#[test]
fn a_batch_under_the_handshakes_room_holds_its_buffers_at_the_room() {
    use crate::arena::{link_buffers, LINK_HANDSHAKE_BYTES};
    use wz_session_core::handshake_bound::HANDSHAKE_MESSAGE_MAX_BYTES;
    use wz_session_core::link::STREAM_BATCH_LENGTH_BYTES;

    const { assert!(LINK_HANDSHAKE_BYTES >= HANDSHAKE_MESSAGE_MAX_BYTES + STREAM_BATCH_LENGTH_BYTES) };
    let limits = SessionLimits::defaults();
    let small = client_config()
        .with(|config| CoopConfig {
            batch_size: 64,
            ..config
        })
        .plan(&limits)
        .expect("a batch under the room lays an arena out");
    assert_eq!(small.link_bytes(), LINK_HANDSHAKE_BYTES);
    #[cfg(wz_links_lent)]
    assert!(row(&small, "link receive buffers").entry_bytes >= LINK_HANDSHAKE_BYTES);
    assert_eq!(
        link_buffers(1, 64, true, &limits).map(|buffers| buffers.bytes),
        Ok(LINK_HANDSHAKE_BYTES),
        "the session's memory report reads the room"
    );
    let wide = u16::try_from(LINK_HANDSHAKE_BYTES + 1).expect("the room is under a u16 batch");
    assert_eq!(
        link_buffers(1, wide, true, &limits).map(|buffers| buffers.bytes),
        Ok(usize::from(wide)),
        "CONTROL: a batch past the room keeps its own"
    );
}

/// A session whose links are datagrams alone lays each link's transmit slot out at UDP's link MTU
/// where its batch is longer, as a datagram link frames no batch past it, while each receive
/// buffer holds the whole batch a peer may send; a session that dials a stream keeps slots of the
/// whole batch, the CONTROL. Turned red by slots laid out at the receive buffers' length whatever
/// the links (`arena::slot_capacity`), by a stream's slot cut to a datagram's, or by a session
/// read as datagrams alone while it names a `tcp/` endpoint (`arena::PlanShape::opening`).
#[cfg(wz_links_lent)]
#[test]
fn a_session_of_datagrams_alone_holds_its_slots_at_the_datagram_mtu() {
    use crate::arena::{LINK_HANDSHAKE_BYTES, LINK_TX_SLOTS};
    use wz_session_core::link::UDP_LINK_MTU;

    const BATCH: u16 = 2_048;
    const { assert!(LINK_HANDSHAKE_BYTES < UDP_LINK_MTU && UDP_LINK_MTU < BATCH as usize) };
    let limits = SessionLimits::defaults();
    let dialling = |endpoint: &str| {
        client_config()
            .with(|config| CoopConfig {
                batch_size: BATCH,
                max_faces: 0,
                ..config
            })
            .dial(vec![endpoint.to_owned()])
    };
    let datagrams = dialling("udp/127.0.0.1:7447")
        .plan(&limits)
        .expect("the batch lays an arena out");
    assert_eq!(datagrams.slot_bytes(), UDP_LINK_MTU);
    assert_eq!(
        row(&datagrams, "link transmit slots").entry_bytes,
        LINK_TX_SLOTS * UDP_LINK_MTU,
        "a datagram frames no batch past UDP's link MTU"
    );
    assert_eq!(
        row(&datagrams, "link receive buffers").entry_bytes,
        usize::from(BATCH) * crate::arena::LINK_RX_BATCHES,
        "a peer's whole batch is read"
    );
    let streams = dialling("tcp/127.0.0.1:7447")
        .plan(&limits)
        .expect("the batch lays an arena out");
    assert_eq!(
        (
            streams.slot_bytes(),
            row(&streams, "link transmit slots").entry_bytes
        ),
        (usize::from(BATCH), LINK_TX_SLOTS * usize::from(BATCH)),
        "CONTROL: a stream frames the whole batch"
    );
    let reserved = |plan: &ArenaPlan| plan.reserved_bytes().expect("within the address space");
    assert!(
        reserved(&datagrams) < reserved(&streams),
        "the shorter slot is the arena's"
    );
}

/// A session whose links present a user holds its links' buffers at the room of its widest
/// handshake message with the user's extension, counted at the open from the user's length; a
/// region laid out for a session that authenticates nothing admits it while the region's slots
/// hold that room and refuses it once they do not. Turned red by buffers sized at the build's
/// handshake alone, whose OpenSyn with a long user overruns them, or by a region that admits a
/// session whose handshake its slots do not hold (`ShapeRegion::admit_credentials`).
#[cfg(feature = "auth-usrpwd")]
#[test]
fn a_users_extension_widens_the_buffers_of_a_session_that_presents_it() {
    use crate::arena::LINK_HANDSHAKE_BYTES;
    use crate::SessionUsrPwd;
    use wz_runtime_coop::link_storage::room_for_message;
    use wz_session_core::handshake_bound::HANDSHAKE_MESSAGE_MAX_BYTES;

    let presenting = |user: usize, config: crate::tests::Stated| {
        config.asking(|asks| crate::OpenAsks {
            usrpwd: Some(SessionUsrPwd::default().presenting(vec![b'u'; user], b"secret".to_vec())),
            ..asks
        })
    };
    let widest = |user: usize| {
        SessionUsrPwd::default()
            .presenting(vec![b'u'; user], b"secret".to_vec())
            .handshake_chains()
            .widest_message()
    };
    assert!(
        widest(300) > HANDSHAKE_MESSAGE_MAX_BYTES,
        "CONTROL: the user widens the OpenSyn"
    );
    let small = || {
        client_config().with(|config| CoopConfig {
            batch_size: 64,
            ..config
        })
    };
    assert_eq!(
        presenting(300, client_config()).shape().handshake,
        widest(300)
    );
    assert_eq!(
        presenting(300, small())
            .plan(&SessionLimits::defaults())
            .map(|plan| plan.link_bytes()),
        Ok(room_for_message(widest(300)))
    );
    assert_eq!(
        small()
            .plan(&SessionLimits::defaults())
            .map(|plan| plan.link_bytes()),
        Ok(LINK_HANDSHAKE_BYTES),
        "CONTROL: no user"
    );

    let region = dialer_region(crate::arena::HeldPlaces::NONE);
    assert_eq!(
        region.admit_credentials(&dialer_client(1).asks),
        Ok(()),
        "CONTROL: no user"
    );
    assert!(room_for_message(widest(300)) <= usize::from(dialer_client(1).batch_size));
    assert_eq!(
        region.admit_credentials(&presenting(300, dialer_client(1)).asks),
        Ok(())
    );
    assert!(room_for_message(widest(900)) > usize::from(dialer_client(1).batch_size));
    assert_eq!(
        region.admit_credentials(&presenting(900, dialer_client(1)).asks),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::ShapeDiffersFromBuild,
            why: UnlentRows::NoCeiling,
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
        client_config().plan(&raised),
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
        },
        is_shm: false,
        declarations: GroupDeclarations::Entities,
        slot: wz_session_core::link_restriction::LinkSlot::group(0),
        loopback: None,
    };
    let most = admitted_faces(&SessionLimits::defaults()).expect("the build's limits");
    let groups = crate::arena::GROUP_FACES;
    for asked in [groups, groups + 2] {
        // A session that dials as well as joining, so its dial role's face is counted whatever
        // the groups it joins.
        let plan = client_config()
            .with(|config| CoopConfig {
                max_faces: most,
                ..config
            })
            .joining(vec![join.clone(); asked])
            .dial(vec!["tcp/127.0.0.1:7447".to_owned()])
            .plan(&SessionLimits::defaults())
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
        assert!(plan.rows().all(|laid| laid.part() != "room places"));
        // Which face holds each place is the face table's own record of it: no row of marks is
        // laid out apart.
        assert!(plan.rows().all(|laid| laid.part() != "held faces"));
    }
}

/// A build that takes no face beside its dial role's counts that face alone: every set of the
/// faces it keeps, a row's told set among them, is one word whatever the build's `MAX_FACES`.
/// CONTROL: a build that takes faces counts each its default limits admit. Turned red by a bound
/// counted from `MAX_FACES` in every form.
#[test]
fn a_build_that_takes_no_face_counts_its_dial_face_alone() {
    use crate::arena::{admitted_faces, FACE_SLOT_WORDS, GROUP_FACES, MAX_FACE_SETS, TAKES_FACES};
    let beside = admitted_faces(&SessionLimits::defaults()).expect("the build's limits");
    assert!(
        MAX_FACE_SETS >= 1 + beside + GROUP_FACES,
        "CONTROL: every face the default limits admit is counted"
    );
    if TAKES_FACES {
        return;
    }
    assert_eq!(MAX_FACE_SETS, 1, "the dial role's face alone");
    assert_eq!(FACE_SLOT_WORDS, 1);
    assert_eq!(
        core::mem::size_of::<wz_session_core::session_tables::told::FaceBits<FACE_SLOT_WORDS>>(),
        8,
        "a row's told set is one word"
    );
}

/// A session that listens is lent the slots its udp ports share for their datagrams, each a
/// link's batch long, with the ports' rows; one that listens on nothing is lent none. Turned
/// red by slots of anything but the links' batch, or slots reserved for a session with no port.
#[cfg(feature = "udp-listen")]
#[test]
fn a_listening_session_is_lent_slots_for_its_ports_datagrams() {
    let listening = client_config()
        .with(|config| CoopConfig {
            max_faces: 2,
            ..config
        })
        .listen(vec!["udp/127.0.0.1:0".to_owned()])
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let batch = usize::from(client_config().batch_size);
    let slots = row(&listening, "link port datagram slots");
    assert_eq!(slots.count, caps::UDP_PORT_SLOTS);
    assert_eq!(slots.entry_bytes, batch, "a slot is a batch long");
    assert_eq!(
        slots.span(),
        wz_session_core::bounded::Arena::cells_body_bytes(batch, caps::UDP_PORT_SLOTS)
            .and_then(wz_session_core::bounded::Arena::span),
        "the slots' row holds their links ahead of them"
    );
    let session = SessionArena::reserve(&listening, AnyMemory::of(&AllocatorMemory))
        .expect("the host has the memory");
    // SAFETY: the arena was reserved by `listening`, whose tables are made of it once.
    let laid = unsafe { session.laid(listening.head_bytes()) };
    let ports = listening.transport().ports_from(&laid);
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

    let dialling = client_config()
        .plan(&SessionLimits::defaults())
        .expect("a plan");
    assert!(
        dialling.rows().all(|row| !PORT_PARTS.contains(&row.part())),
        "a session that listens on nothing lays out no row of the ports: {dialling:?}"
    );
    let session = SessionArena::reserve(&dialling, AnyMemory::of(&AllocatorMemory))
        .expect("the host has the memory");
    // SAFETY: the arena was reserved by `dialling`, whose tables are made of it once.
    let laid = unsafe { session.laid(dialling.head_bytes()) };
    let ports = dialling.transport().ports_from(&laid);
    assert!(
        ports.is_none(),
        "a session that listens on nothing is lent no table for ports"
    );
}

/// A session that listens on `tcp/` alone binds no udp port, so its plan lays out none of the
/// ports' rows, as one that listens on nothing; a `udp/` endpoint beside it lends the slots. Each
/// row is printed, so a run with `--nocapture` shows the bytes the tcp listener does not reserve.
/// Turned red by port rows planned from the count of listeners rather than of the `udp/` ones,
/// or laid out empty for a session with no port.
#[cfg(feature = "udp-listen")]
#[test]
fn a_session_that_listens_on_tcp_alone_is_lent_no_port_slot() {
    let config = |listen: &[&str]| {
        client_config()
            .with(|config| CoopConfig {
                max_faces: 2,
                ..config
            })
            .listen(listen.iter().map(|text| (*text).to_owned()))
    };
    let tcp = config(&["tcp/127.0.0.1:0"])
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let both = config(&["tcp/127.0.0.1:0", "udp/127.0.0.1:0"])
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    for part in [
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
/// are each a face of their own and ask no admission. Turned red by an admission laid out in a
/// build without the capability (`lay_out_open`), or one left out of a build that has it.
#[cfg(feature = "listen")]
#[test]
fn a_listening_session_lays_out_its_link_admission_only_where_the_build_has_one() {
    let listening = sim_plan(
        &client_config()
            .with(|config| CoopConfig {
                max_faces: 2,
                ..config
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
    )
    .expect("the build's limits lay an arena out");
    assert_eq!(
        listening.rows().any(|laid| laid.part() == "link admission"),
        cfg!(feature = "link-admission"),
        "the admission's place is laid out exactly where the build has the admission and lays \
         its tables out at the open"
    );
}

/// An open lays out the cell its entropy source lies in, of the bytes that cell of its links'
/// source takes (`engine::entropy_cell_bytes`), so the open asks the heap nothing for it. Turned
/// red by a plan that leaves the cell out (`lay_out_open`), lays it out twice, or of other bytes
/// than the source's cell.
#[test]
fn an_open_lays_out_the_cell_of_its_entropy_source() {
    let plan = sim_plan(&client_config()).expect("the build's limits lay an arena out");
    let cells: Vec<Option<usize>> = plan
        .rows()
        .filter(|row| row.part() == "entropy cell")
        .map(|row| row.bytes())
        .collect();
    assert_eq!(
        cells,
        [Some(crate::engine::entropy_cell_bytes::<SimLinks>())],
        "one cell, of the source's bytes"
    );
}

/// A session over the host's links, whose source has no bytes, drops nothing and draws through a
/// shared reference (`EntropyHolding::SHARED`), as zenoh-pico's kernel generator: in every form
/// its source lies in no cell and the open lays out no row for it, where reads lead and follow
/// each other too, since a source that keeps no state of the caller's takes no lock. Turned red
/// by a cell laid out for it (`SessionEntropy::cell_bytes_by`,
/// `SessionEntropy::drawn_beside_cell_bytes`, `ArenaPlan::lay_entropy`), or by the host's
/// source stating no shared draw.
#[test]
fn a_source_drawn_through_a_shared_reference_lies_in_no_cell() {
    use wz_session_core::entropy::EntropyHolding;

    type Links = crate::tests::HostLinks;
    type Source = <Links as crate::LinksEntropy>::Source;
    assert!(
        core::mem::size_of::<Source>() == 0 && Source::SHARED.is_some(),
        "CONTROL: the host's source has no bytes and draws through a shared reference"
    );
    let plan = plan_over::<Links, wz_runtime_posix::host::Clock>(&client_config())
        .expect("the build's limits lay an arena out");
    let cells: Vec<Option<usize>> = plan
        .rows()
        .filter(|row| row.part() == "entropy cell")
        .map(|row| row.bytes())
        .collect();
    assert_eq!(
        (crate::engine::entropy_cell_bytes::<Links>(), cells),
        (0, Vec::new()),
        "no cell, no row"
    );
}

/// A build whose links take their buffers of their pipeline lays out no row of the links'
/// buffers: each link takes its own of the heap as it opens, shaped as its session's config states
/// once the session is established, and the plan still sizes them by the batch. Turned red by a
/// plan that lays the links' rows out whatever their supply (`ArenaPlan::lay_out`).
#[cfg(wz_link_pipeline)]
#[test]
fn a_pipelined_build_lays_out_no_row_of_its_links_buffers() {
    let config = client_config();
    let plan = config
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let buffers: Vec<_> = plan
        .rows()
        .filter(|row| {
            row.part().starts_with("link receive") || row.part().starts_with("link transmit")
        })
        .collect();
    assert!(
        buffers.is_empty(),
        "no row of the links' buffers: {buffers:?}"
    );
    assert!(
        plan.link_bytes() >= usize::from(config.batch_size),
        "a link's buffers still hold the session's batch"
    );
}

/// The buffers of a session's links a reader with no plan reads (`link_buffers`) are the plan's
/// rows, count and bytes, for a client and, in a build that listens, a listener: one reckoning
/// for both. In a build whose links share pools the receive buffers are the pool's, under
/// `RX_POOL_BUFFERS`; otherwise one for each link. Turned red by a plan that lays its link rows
/// out by another reckoning than theirs, or by a buffer counted for each link of a pooled build.
#[cfg(wz_links_lent)]
#[test]
fn the_link_buffers_read_without_a_plan_are_the_plans_rows() {
    use crate::arena::{link_buffers, LINKS_SHARE_POOLS};

    let mut configs = vec![client_config()];
    if cfg!(feature = "listen") {
        configs.push(client_config().listen(vec!["tcp/127.0.0.1:0".to_owned()]));
    }
    let limits = SessionLimits::defaults();
    for config in configs {
        let plan = config.plan(&limits).expect("lays an arena out");
        let links = config.shape().links().expect("within the address space");
        let streams = config.shape().streams;
        let buffers = link_buffers(links, config.batch_size, streams, &limits)
            .expect("the plan's batch and pools");
        let receive = row(&plan, "link receive buffers");
        let transmit = row(&plan, "link transmit slots");
        assert_eq!(
            (receive.count, receive.entry_bytes),
            (buffers.receive, buffers.bytes)
        );
        assert_eq!(
            (transmit.count, transmit.entry_bytes),
            (buffers.transmit, buffers.ring)
        );
        assert_eq!(
            buffers.bytes,
            usize::from(config.batch_size) * crate::arena::LINK_RX_BATCHES
        );
        assert_eq!(buffers.ring, buffers.slot * crate::arena::LINK_TX_SLOTS);
        assert_eq!(plan.reassembly().1, buffers.chains);
        if LINKS_SHARE_POOLS {
            assert!(buffers.receive <= caps::RX_POOL_BUFFERS.min(links));
        } else {
            assert_eq!(buffers.receive, links);
        }
    }
}

/// The chain buffers the table of a session of `links` links and no group holds: every one each
/// link's stage claims at once (`engine::LINK_CHAINS`), whatever the session's
/// `REASSEMBLY_CHAINS`. Where chains grow no table is laid out, and the count is the session's
/// count up to the claims.
fn chains_of(links: usize) -> usize {
    let claimed = crate::engine::LINK_CHAINS
        .and_then(|each| links.checked_mul(each))
        .expect("the claims are counted");
    if cfg!(feature = "grow-with-peers") {
        claimed.min(caps::REASSEMBLY_CHAINS)
    } else {
        claimed
    }
}

/// A report's table of chains is what the session's links claim at once: one link, a few, and a
/// listener's at the build's `MAX_FACES`. Turned red by a report of fewer buffers than its links
/// claim, which closes a session whose faces outnumber them at a first fragment.
#[test]
fn a_reports_pool_of_chains_is_what_its_links_claim() {
    let limits = SessionLimits::defaults();
    let batch = client_config().batch_size;
    let report = |links: usize| {
        crate::arena::link_buffers(links, batch, true, &limits).map(|buffers| buffers.chains)
    };
    for links in [1, 4, caps::MAX_FACES.saturating_add(1)] {
        assert_eq!(report(links), Ok(chains_of(links)), "{links} links");
    }
}

/// A list of endpoints counts its `udp/` ones. Turned red by a count that reads another scheme
/// as udp, or one that drops one.
#[test]
fn a_list_of_endpoints_counts_its_udp_ones() {
    use crate::open_source::Counted;

    let counted = Counted::of(["tcp/127.0.0.1:7447", "udp/127.0.0.1:7447", "udp/[::1]:7447"]);
    assert_eq!((counted.count, counted.udp), (3, 2));
    assert_eq!(Counted::of(None::<&str>), Counted::default());
}

/// The parts of an arena that only a session that listens lays out: the slots its udp ports read
/// their datagrams into, and the ports' books of their peers and of the datagrams waiting.
#[cfg(any(feature = "udp-listen", all(feature = "listen", not(wz_link_pipeline))))]
const PORT_PARTS: [&str; 3] = [
    "link port datagram slots",
    "udp port peers",
    "udp port queue",
];

/// A session that joins groups is lent a receive buffer for each group it may join, of a burst
/// (`GROUP_RX_SLOTS`) of the largest batch a group it names sends, and a ring for its link of as
/// much of that batch as one datagram holds, after the links' tables: the
/// stack claims one of each when a group is joined. Turned red by a buffer for each group asked past
/// the groups the plan counts (`GROUP_FACES`), one shorter than a burst of the largest group's
/// batch, a ring of another length (`arena::group_slot`), or, where the rings are the links'
/// pipelines', frames whose length is read off the table of rings such a plan lays none of.
#[cfg(feature = "group")]
#[test]
fn a_session_that_joins_groups_is_lent_a_receive_buffer_for_each() {
    let groups = vec![group_join(1_024), group_join(2_048)];
    let asked = crate::arena::group_rows(groups.len());
    let plan = client_config()
        .joining(groups)
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let bytes = 2_048 * crate::arena::GROUP_RX_SLOTS;
    let buffers = row(&plan, "link group receive buffers");
    assert_eq!(buffers.count, asked);
    assert_eq!(
        buffers.entry_bytes, bytes,
        "a burst of the largest group's batch"
    );
    assert_eq!(
        buffers.span(),
        wz_session_core::bounded::Arena::cells_body_bytes(bytes, asked)
            .and_then(wz_session_core::bounded::Arena::span),
        "the buffers' row holds their links ahead of them"
    );
    let ring = crate::arena::LINK_TX_SLOTS * crate::arena::GROUP_DATAGRAM;
    // A link whose records are its pipeline's takes them of the heap.
    let rings = if cfg!(wz_link_pipeline) { 0 } else { asked };
    let laid_rings = plan
        .rows()
        .find(|row| row.part() == "link group transmit slots")
        .map(|row| (row.count, row.entry_bytes));
    assert_eq!(laid_rings.map_or(0, |(count, _)| count), rings);
    assert!(laid_rings.is_none_or(|(_, bytes)| bytes == ring));
    let session = SessionArena::reserve(&plan, AnyMemory::of(&AllocatorMemory))
        .expect("the host has the memory");
    // SAFETY: the arena was reserved by `plan`, whose tables are made of it once.
    let laid = unsafe { session.laid(plan.head_bytes()) };
    let groups = plan.transport().groups_from(&laid);
    let (read, sent) = groups.expect("the tables of the groups");
    assert_eq!((read.capacity(), read.size()), (asked, bytes));
    #[cfg(not(wz_link_pipeline))]
    assert_eq!((sent.capacity(), sent.size()), (rings, ring));
    // With no table of rings the length of their frames is stated beside the buffers.
    #[cfg(wz_link_pipeline)]
    assert_eq!(sent, crate::arena::GROUP_DATAGRAM);

    let none = client_config()
        .plan(&SessionLimits::defaults())
        .expect("a plan");
    assert!(
        none.rows()
            .all(|row| !row.part().starts_with("link group ")),
        "a config that names no group plans no table of them: {none:?}"
    );
    let session = SessionArena::reserve(&none, AnyMemory::of(&AllocatorMemory))
        .expect("the host has the memory");
    // SAFETY: the arena was reserved by `none`, whose tables are made of it once.
    let laid = unsafe { session.laid(none.head_bytes()) };
    let groups = none.transport().groups_from(&laid);
    assert!(groups.is_none(), "and lends none");
}

/// The rows of the groups a session joins lie in its arena, laid out with the open's holds after
/// the rows its limits size: a row of the engine's group row for each group its config states, up
/// to the groups the plan counts (`GROUP_FACES`), and none for a config that states none. Turned
/// red by a plan that lays no
/// table of groups out (`lay_out_open`), counts other than the config's groups
/// (`ArenaPlan::lay_group_rows`), or sizes a row other than the engine's.
#[cfg(feature = "group")]
#[test]
fn an_open_lays_out_a_row_for_each_group_its_config_joins() {
    let groups = vec![group_join(1_024), group_join(2_048)];
    let asked = crate::arena::group_rows(groups.len());
    let plan = sim_plan(&client_config().joining(groups)).expect("lays an arena out");
    let rows = row(&plan, "group rows");
    assert_eq!(rows.count, asked);
    assert_eq!(
        rows.entry_bytes,
        crate::Session::<SimLinks, SetClock>::GROUP_ROW_BYTES
    );
    let none = sim_plan(&client_config()).expect("a plan");
    assert!(
        none.rows().all(|row| row.part() != "group rows"),
        "a config that states no group lays none out: {none:?}"
    );
}

/// The bytes a join's parameters take in this build: their own, and a byte for each policy whose
/// domain holds more than one value. A program of this form widens no domain, and holds the
/// policies in no byte; the features this crate's own tests bring widen them, so a policy that is
/// added is no byte of the group's row and is read here, in no line below.
#[cfg(all(wz_group_bytes, target_os = "linux", target_pointer_width = "64"))]
const JOIN_PARAMETERS: usize =
    (507 + size_of::<wz_session_core::policy::SessionPolicy>()).next_multiple_of(8);

/// The rows of a session's arena that hold its group, and their bytes, in the one form
/// `--no-default-features --features std,group-host,connectivity` (`wz_group_bytes`): one thread
/// that reads its faces' changes, with no `group-join-retry`, where each change of the declarations is told at once: the line the group's rows, held in one row,
/// are held to. Turned red by a row of the group that grows or
/// shrinks, which moves this line with the commit that moves it.
#[cfg(all(wz_group_bytes, target_os = "linux", target_pointer_width = "64"))]
#[test]
fn the_rows_of_a_sessions_group_take_these_bytes() {
    let plan =
        sim_plan(&client_config().joining(vec![group_join(2_048)])).expect("lays an arena out");
    let rows: Vec<(&str, usize, usize)> = plan
        .rows()
        .filter(|row| row.part().contains("group"))
        .map(|row| (row.part(), row.count, row.entry_bytes))
        .collect();
    assert_eq!(
        rows,
        [
            ("group rows", 1, 10_408 + JOIN_PARAMETERS),
            ("link group receive buffers", 1, 2_048),
            ("link group transmit slots", 1, 1_450),
        ],
        "the rows that hold the group"
    );
    let bytes: usize = rows.iter().map(|(_, count, entry)| count * entry).sum();
    assert_eq!(
        bytes,
        13_906 + JOIN_PARAMETERS,
        "the bytes of the group's rows"
    );
}

/// The bytes each holder of a group's state takes over the simulated world's links, in the form of
/// `the_rows_of_a_sessions_group_take_these_bytes`, the three held apart first, and their sum:
/// the line the holders, folded into one row, are held to. Turned red by a holder that grows or
/// shrinks, which moves this line with the commit that moves it.
///
/// What each takes beside its first needs: a join's facts, 32 for the address the group is sent to
/// from, which a link laid again on another device changes under the session's lock alone; the
/// session's place, 8 for when the JOIN owed to the members met leaves, which the step's due is made
/// of with no look at the table; the member table, 8 a row for what a member's node declared and is
/// to say again after a loss, and 40 beside them for when the group is asked and answered.
#[cfg(all(wz_group_bytes, target_os = "linux", target_pointer_width = "64"))]
#[test]
fn the_holders_of_a_sessions_group_take_these_bytes() {
    let held = crate::Session::<SimLinks, SetClock>::GROUP_HELD_BYTES;
    assert_eq!(
        held,
        [
            ("group row", 10_408 + JOIN_PARAMETERS),
            ("read slot", 88),
            ("send part", 64),
            ("join", 8),
            ("session place", 144),
            ("join row", 152 + JOIN_PARAMETERS),
            ("join parameters", JOIN_PARAMETERS),
            ("join facts", 80),
            ("row cells", 72),
            ("member table", 9_640),
            ("member buffers", 48),
            ("plan", 352),
        ]
    );
    let apart: usize = held[..3].iter().map(|(_, bytes)| bytes).sum();
    assert_eq!(apart, 10_560 + JOIN_PARAMETERS, "the three held apart");
}

/// The rows of the ports a session listens on lie in its arena, laid out with the open's holds
/// after the rows its limits size: a row of the stack's port for each port its config lists, of
/// the bytes the open's lend takes (`ListenRows::lent_bytes`), and none for a config
/// that lists no port. Turned red by a plan that lays no table of ports out (`lay_out_open`),
/// counts other than the config's ports (`ArenaPlan::lay_port_rows`), or sizes a row other than
/// the stack's.
#[cfg(feature = "listen")]
#[test]
fn an_open_lays_out_the_rows_of_each_port_its_config_lists() {
    use wz_runtime_coop::faces::ListenRows;
    use wz_runtime_coop::session_drive::SessionLinks;
    type Listener = <SimLinks as SessionLinks<crate::LinkCount>>::Listener;
    let plan = sim_plan(&client_config().listen(vec![
        "tcp/127.0.0.1:0".to_owned(),
        "tcp/127.0.0.1:1".to_owned(),
    ]))
    .expect("lays an arena out");
    let rows = row(&plan, "port rows");
    assert_eq!(rows.count, 1, "one span of the ports' rows");
    assert_eq!(
        Some(rows.entry_bytes),
        ListenRows::<Listener, Lent>::lent_bytes(2),
        "the bytes the lend of the two ports' rows takes"
    );
    let none = sim_plan(&client_config()).expect("a plan");
    assert!(
        none.rows().all(|row| row.part() != "port rows"),
        "a config that lists no port lays none out: {none:?}"
    );
}

/// Where a session's transport is one group, as zenoh-pico's is, its plan lays out the group's one
/// row, its receive buffer and the transmit ring its datagrams are written in, and nothing of a
/// link beside it: no face beside the group's, whatever `max_faces` the config states, since the
/// open refuses a link beside the group. Its places are the group's and the first, which the groups
/// lie past (`crate::arena::places_of`). Turned red by a plan that counts the config's `max_faces`
/// beside a group (`crate::arena::faces_beside`), lays a link's place or receive buffer out for
/// one, lays no ring for the group's link (`TransportRows::groups_from`), whose join would find
/// none, or lays a row for each group the config names (`crate::arena::group_rows`).
#[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
#[test]
fn a_group_session_lays_one_group_and_the_ring_it_sends_through() {
    let alone = client_config()
        .with(|config| CoopConfig {
            max_faces: 4,
            ..config
        })
        .joining(vec![group_join(1_024)]);
    let plan = alone
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    assert_eq!(plan.links(), 0, "no link beside the group");
    assert_eq!(alone.shape().links(), Some(0));
    assert_eq!(
        plan.peers().tables,
        2,
        "the group's face past the first place, which no face takes"
    );
    // The group's row is laid out with the open's holds.
    let opened = sim_plan(&alone).expect("lays an arena out");
    assert_eq!(row(&opened, "group rows").count, 1);
    assert_eq!(row(&opened, "link group receive buffers").count, 1);
    #[cfg(not(wz_link_pipeline))]
    assert_eq!(row(&opened, "link group transmit slots").count, 1);
    const LINK_PARTS: [&str; 3] = [
        "link receive buffers",
        "link receive heads",
        "link transmit slots",
    ];
    assert!(
        plan.rows()
            .filter(|laid| LINK_PARTS.contains(&laid.part()))
            .all(|laid| laid.count == 0),
        "no link's buffer, slot or place is laid out: {plan:?}"
    );
    // CONTROL: the same config with no group counts its faces.
    let linked = client_config().with(|config| CoopConfig {
        max_faces: 4,
        ..config
    });
    let plan = linked
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    assert!(plan.links() > 0, "a session with no group holds its links");
    // A config that names two groups counts the one the open makes a place for.
    let two = client_config()
        .with(|config| CoopConfig {
            max_faces: 4,
            ..config
        })
        .joining(vec![group_join(1_024), group_join(2_048)]);
    let plan = two
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    assert_eq!(plan.peers().tables, 2);
    assert_eq!(
        row(&sim_plan(&two).expect("lays an arena out"), "group rows").count,
        1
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
        },
        is_shm: false,
        declarations: GroupDeclarations::Entities,
        slot: wz_session_core::link_restriction::LinkSlot::group(0),
        loopback: None,
    }
}

/// A group whose Join states a batch past the zenoh-pico interface's bound
/// (`PICO_MULTICAST_BATCH_BYTES`), as zenoh's 8192 is past its default, has receive slots of
/// that batch: each member of the group may send that much. Turned red by a buffer held to the
/// bound, which drops every datagram between the two.
#[cfg(feature = "group")]
#[test]
fn a_groups_buffer_holds_the_batch_its_join_states_past_the_pico_interfaces_bound() {
    let stated = caps::PICO_MULTICAST_BATCH_BYTES + 1;
    let batch = u16::try_from(stated).expect("the bound is under a Join's widest batch");
    let plan = client_config()
        .joining(vec![group_join(batch)])
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let bytes = stated * crate::arena::GROUP_RX_SLOTS;
    assert_eq!(row(&plan, "link group receive buffers").entry_bytes, bytes);
}

/// The ring of a group's link holds a datagram of the batch the group states, though the session
/// advertises its links' peers a smaller one; a batch past a datagram is held to one. The slots of
/// the session's links stay the session's batch whatever its groups send, as zenoh-pico keeps a
/// write buffer for each transport. Turned red by a group's ring sized by the session's batch,
/// through which a group's message of its own batch leaves in fragments, or by links' slots widened
/// to the group's (`slot_capacity`), which each link a session holds would pay.
#[cfg(feature = "group")]
#[test]
fn a_groups_batch_sizes_its_own_links_ring_alone() {
    let slots = |groups: Vec<wz_capi_port::group::GroupJoin>| {
        let plan = client_config()
            .with(|config| CoopConfig {
                batch_size: 1_024,
                ..config
            })
            .joining(groups)
            .plan(&SessionLimits::defaults())
            .expect("lays an arena out");
        (plan.slot_bytes(), plan.group_slot_bytes())
    };
    let (alone, none) = slots(Vec::new());
    assert!(alone < 1_300, "CONTROL: {alone}");
    assert_eq!(none, 0, "a session that joins no group frames for none");
    assert_eq!(slots(vec![group_join(1_300)]), (alone, 1_300));
    assert_eq!(
        slots(vec![group_join(8_192)]),
        (alone, crate::arena::GROUP_DATAGRAM),
        "a batch past one datagram"
    );
}

/// The faces' rooms lie in the arena: their places, a place for each set of face tables, are rows
/// of the plan the limits lay out, and the rooms themselves, whose size is the stack's waits', a
/// row the open lays out over the links (`lay_out_open`). Turned red by a plan that leaves either
/// out, whose open would place it past what the arena has, or that lays the rooms out before the
/// open knows the stack.
#[test]
fn the_plan_lays_out_the_faces_rooms_and_their_places() {
    let config = client_config().with(|config| CoopConfig {
        max_faces: BESIDE_DIAL,
        ..config
    });
    let limits = config
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    assert!(limits.rows().all(|laid| laid.part() != "room places"));
    assert!(
        limits.rows().all(|laid| laid.part() != "link rooms"),
        "the limits alone do not know the rooms' size"
    );
    let open = sim_plan(&config).expect("the build's limits lay an arena out");
    let rooms = row(&open, "link rooms");
    let bytes = crate::engine::link_rooms_bytes::<SimLinks>();
    assert!(bytes > 0, "CONTROL: the rooms take bytes");
    assert_eq!((rooms.count, rooms.entry_bytes), (1, bytes));
}

/// What a session's limits count of its declarations is counted once, for the plan that lays the
/// ABI's places out and for the tables' lend, and is the limits' own: the build's rows, a constant,
/// are those of the build's limits, and a lowered limit lowers its rows. The rows the walk refuses
/// at their own place, under a limit no entity's, count none here. Turned red by a count of the
/// build's rows whatever limits it is handed, or by one that refuses the open ahead of the walk.
#[test]
fn a_count_of_the_limits_rows_is_theirs_and_not_the_builds() {
    use crate::arena::{CountedRows, LaidLimits};

    let of = |limits: &SessionLimits| CountedRows::of(LaidLimits::of(limits));
    assert_eq!(of(&SessionLimits::BUILD), CountedRows::BUILD);
    let built = CountedRows::BUILD.expect("the build's own");
    let two = lowered(|l| l.select_max_subscriptions(Quota::at_most(2)));
    let rows = of(&two).expect("under the build's");
    assert_eq!(rows.tables.subscribers, 2);
    assert_ne!(rows, built, "CONTROL: another count than the build's");
    #[cfg(feature = "queryable")]
    {
        let mut over = SessionLimits::defaults();
        if over
            .select_max_pending_finals(Quota::at_most(caps::MAX_PENDING_FINALS + 1))
            .is_ok()
        {
            assert_eq!(of(&over).map(|rows| rows.held_queries), Ok(0));
        }
    }
}

/// Each limit of a session moved off the build's value by itself: where the plan of a session of
/// any of these shapes, or a row its limits count, is another for it, the limits are told from the
/// build's, so no open under them takes a region laid out under the build's; the limits no plan
/// reads leave them the build's. Turned red by a limit a count reads past the list the counts read
/// their limits by (`LaidLimits`), or by a comparison that leaves one of the list out.
#[test]
fn limits_that_lay_another_plan_out_are_told_from_the_builds() {
    use crate::arena::{CountedRows, LaidLimits};

    let shapes = [
        client_config().shape(),
        dialer_client(1).shape(),
        #[cfg(feature = "listen")]
        client_config()
            .listen(vec![String::from("tcp/127.0.0.1:7447")])
            .shape(),
        #[cfg(feature = "group")]
        client_config().joining(vec![group_join(2_048)]).shape(),
    ];
    let laid = |limits: &SessionLimits| {
        let plans: Vec<_> = shapes
            .iter()
            .map(|shape| ArenaPlan::planned(*shape, limits))
            .collect();
        (
            plans,
            CountedRows::of(LaidLimits::of(limits)),
            limits.key_arena_bytes(),
        )
    };
    assert!(LaidLimits::of(&SessionLimits::BUILD).are_the_builds());
    let built = laid(&SessionLimits::BUILD);
    let (mut told, mut same) = (Vec::new(), Vec::new());
    for entry in SESSION_LIMITS
        .iter()
        .filter(|entry| entry.read_from_snapshot())
    {
        let before = entry.value_in(&SessionLimits::BUILD);
        let ends = entry
            .domain()
            .integers()
            .map_or([None, None], |(least, most)| [Some(least), Some(most)]);
        for value in ends.into_iter().flatten().map(LimitValue::Integer) {
            if value == before {
                continue;
            }
            let mut moved = SessionLimits::BUILD;
            entry
                .select(&mut moved, value)
                .expect("the session reads the limit from its snapshot")
                .expect("inside the domain");
            if LaidLimits::of(&moved).are_the_builds() {
                assert!(
                    laid(&moved) == built,
                    "{}: {value} lays another plan out and is not told",
                    entry.id()
                );
                same.push(entry.id());
            } else {
                told.push(entry.id());
            }
        }
    }
    assert!(told.contains(&"MAX_SUBSCRIPTIONS"), "CONTROL: {told:?}");
    assert!(
        same.contains(&"PICO_SOCKET_TIMEOUT_MS"),
        "CONTROL: {same:?}"
    );
}

/// A region laid out under the build's limits is a session's where the session is laid out from all
/// it was: a config of its shape, over links that ask the same of it, under limits whose listed
/// values are the build's; a session of another shape, of a link that takes no cell where the
/// region's do, or under a lowered limit is laid out apart from it. Turned red by a comparison that
/// leaves one of them out (`LaidFrom::is`).
#[test]
fn a_region_is_a_sessions_only_where_both_are_laid_out_from_the_same() {
    use crate::arena::{HeldPlaces, LaidFrom, LaidOver, RegionSet};

    let from = |config: &crate::tests::Stated| LaidFrom {
        shape: config.shape(),
        over: LaidOver::of(
            wz_runtime_coop::session_drive::LinksShape::of_type::<SimLinks, crate::LinkCount>(),
            #[cfg(feature = "lookup-walk")]
            None,
            &config.limits,
        ),
    };
    let own = dialer_client(1);
    let set = SimEngine::open_regions(own.limits, [Ok(own.shape())], HeldPlaces::NONE);
    let taken = |asked: &LaidFrom| {
        asked.takes(
            set.region_at(0).expect("the build lays a client out"),
            set.laid_over(),
        )
    };
    assert!(taken(&from(&own)));
    let unread = lowered(|l| l.select_pico_socket_timeout_ms(1));
    assert_ne!(unread, SessionLimits::BUILD, "CONTROL: a limit is stated");
    assert!(taken(&from(&dialer_client(1).under(unread))));
    let two = lowered(|l| l.select_max_subscriptions(Quota::at_most(2)));
    let lowered = from(&dialer_client(1).under(two));
    assert!(!taken(&lowered));
    let own_limits = SimEngine::open_regions(two, [Ok(own.shape())], HeldPlaces::NONE);
    assert!(
        !lowered.takes(
            own_limits.region_at(0).expect("two subscribers lay out"),
            own_limits.laid_over()
        ),
        "no region is of limits of its own"
    );
    assert!(!taken(&from(&dialer_client(2))));
    let mut other = from(&own);
    other.over.links.take_cells = !other.over.links.take_cells;
    assert!(!taken(&other));
}

/// A region of a set costs an image no more than its offsets, its counts and its shape in 32 bits
/// each: a build carries one for each shape of session over each stack it opens. Turned red by a
/// region that keeps a wider word, a refusal it never has, what its set holds once, a constant of the
/// engine's or of the ABI's rows, or where a row lies that the row before it says.
#[cfg(all(
    feature = "runtime-plan",
    not(wz_rows_held),
    target_pointer_width = "64"
))]
#[test]
fn a_region_keeps_its_numbers_in_the_width_of_an_offset() {
    assert!(
        core::mem::size_of::<crate::arena::ShapeRegion>() <= 288,
        "{} bytes",
        core::mem::size_of::<crate::arena::ShapeRegion>()
    );
}

/// The key arena is the `KEY_ARENA_BYTES` the session's limits state, one area with its state: a
/// lowered value lowers it, and one over the build's refuses the plan, naming the limit and both
/// values.
#[test]
fn the_plan_lays_out_the_key_arena_the_limits_state() {
    let built = client_config()
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    assert_eq!(
        key_bytes(&SessionLimits::defaults()),
        Ok(SessionLimits::defaults().key_arena_bytes())
    );
    let lowered = lowered(|l| l.select_key_arena_bytes(512));
    client_config().plan(&lowered).expect("lays an arena out");
    assert_eq!(key_bytes(&lowered), Ok(512));
    assert!(built.rows().all(|laid| laid.part() != "key arena"));
    let over = caps::KEY_ARENA_BYTES + 1;
    let mut raised = SessionLimits::defaults();
    if raised.select_key_arena_bytes(over).is_ok() {
        assert_eq!(
            client_config().plan(&raised),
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

/// A refusal of the session's entity rows, judged before the walk, is kept where the walk kept
/// it: after a refusal of the key arena met before it, and before one of the held queries met after
/// it; and a walk handed the rows as judged lays the plan the walk that judges them lays. Turned
/// red by a refusal of the entity rows kept ahead of the key arena's or behind the held queries',
/// or by a walk that lays another plan once it is handed the judgement.
#[test]
fn the_entity_rows_judged_before_the_walk_keep_their_refusal_s_place() {
    use crate::arena::PlanShape;
    let shape = PlanShape::dial_only(1, 2048, &SessionPolicy::defaults());
    let laid = |limits: &SessionLimits| ArenaPlan::planned(shape, limits);
    let defaults = SessionLimits::defaults();
    let of_defaults = crate::arena::LaidLimits::of(&defaults);
    let mut judged = ArenaPlan::vacant();
    // The records of the transport's tables lie first, as `planned` and an open lay them.
    judged.lay_table_records();
    assert_eq!(judged.lay_out_judged(shape, of_defaults, None), Ok(()));
    assert_eq!(Ok(judged), laid(&defaults));

    let subscriptions = caps::MAX_SUBSCRIPTIONS + 1;
    let mut over = SessionLimits::defaults();
    if over
        .select_max_subscriptions(Quota::at_most(subscriptions))
        .is_err()
    {
        // A build that sizes the table by the limit has no such value in its domain.
        return;
    }
    let entities = Err(ArenaRefused::Limit {
        limit: ArenaLimit::MaxSubscriptions,
        why: UnlentRows::OverCeiling {
            value: subscriptions,
            ceiling: caps::MAX_SUBSCRIPTIONS,
        },
    });
    assert_eq!(laid(&over).err(), entities.err());
    let mut handed = ArenaPlan::vacant();
    assert_eq!(
        handed.lay_out_judged(shape, of_defaults, entities.err()),
        entities
    );
    let key = caps::KEY_ARENA_BYTES + 1;
    let mut both = over;
    if both.select_key_arena_bytes(key).is_ok() {
        assert_eq!(
            laid(&both).err(),
            Some(ArenaRefused::Limit {
                limit: ArenaLimit::KeyArenaBytes,
                why: UnlentRows::OverCeiling {
                    value: key,
                    ceiling: caps::KEY_ARENA_BYTES,
                },
            })
        );
    }
    #[cfg(feature = "queryable")]
    {
        let finals = caps::MAX_PENDING_FINALS + 1;
        let mut after = over;
        if after
            .select_max_pending_finals(Quota::at_most(finals))
            .is_ok()
        {
            assert_eq!(laid(&after).err(), entities.err());
        }
    }
}

/// Each limit the plan's walk lends rows by and judges in a body of its own (`ArenaPlan::lent`),
/// raised one past the build's value alone, refuses the plan under its own name and both values;
/// the build's limits lay the plan out. Turned red by a limit the walk no longer judges, or one
/// judged under another's name.
#[test]
fn a_limit_the_walk_lends_by_refuses_the_plan_by_its_name() {
    let refused_by =
        |limit: ArenaLimit, ceiling: usize, select: &dyn Fn(&mut SessionLimits, usize) -> bool| {
            let value = ceiling + 1;
            let mut over = SessionLimits::defaults();
            if !select(&mut over, value) {
                // A build that sizes the table by the limit has no such value in its domain.
                return;
            }
            assert_eq!(
                client_config().plan(&over).err(),
                Some(ArenaRefused::Limit {
                    limit,
                    why: UnlentRows::OverCeiling { value, ceiling },
                }),
                "{limit:?}"
            );
        };
    client_config()
        .plan(&SessionLimits::defaults())
        .expect("the build's limits lay the plan out");
    refused_by(
        ArenaLimit::ReassemblyChains,
        caps::REASSEMBLY_CHAINS,
        &|l, v| l.select_reassembly_chains(Quota::at_most(v)).is_ok(),
    );
    refused_by(ArenaLimit::KeyArenaBytes, caps::KEY_ARENA_BYTES, &|l, v| {
        l.select_key_arena_bytes(v).is_ok()
    });
    if crate::arena::LINKS_SHARE_POOLS {
        refused_by(ArenaLimit::RxPoolBuffers, caps::RX_POOL_BUFFERS, &|l, v| {
            l.select_rx_pool_buffers(v).is_ok()
        });
    }
    #[cfg(feature = "query")]
    refused_by(
        ArenaLimit::MaxPendingReplies,
        caps::MAX_PENDING_REPLIES,
        &|l, v| l.select_max_pending_replies(Quota::at_most(v)).is_ok(),
    );
    #[cfg(feature = "queryable")]
    {
        refused_by(
            ArenaLimit::MaxPendingFinals,
            caps::MAX_PENDING_FINALS,
            &|l, v| l.select_max_pending_finals(Quota::at_most(v)).is_ok(),
        );
        refused_by(
            ArenaLimit::MaxReplyPayloadBytes,
            caps::MAX_REPLY_PAYLOAD_BYTES,
            &|l, v| l.select_max_reply_payload_bytes(Quota::at_most(v)).is_ok(),
        );
    }
}

/// A listener lays out the peer tables of a face for each face it admits, a handshake
/// among them, and for the dial role only when it dials; the buffers of a link for each of those
/// and for each handshake it may take off its port besides; and the application's tables once,
/// however many faces it holds.
#[cfg(feature = "listen")]
#[test]
fn a_listener_lays_out_the_tables_of_each_face_it_admits() {
    let dial = client_config()
        .with(|config| CoopConfig {
            max_faces: 0,
            ..config
        })
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    // Two handshakes at once where the build admits them: a build at a preset of one admits one.
    let handshakes = caps::MAX_ACCEPT_PENDING.min(2);
    let listening = client_config()
        .with(|config| CoopConfig {
            max_faces: 3,
            accept_pending: handshakes,
            ..config
        })
        .listen(vec!["tcp/127.0.0.1:0".to_owned()])
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    // What a face's peer writes is held once for each face, never for the session's own gets:
    // counted in every form.
    assert_eq!(listening.peers().tables, 3);
    assert!(dial.peers().dial && !listening.peers().dial);
    assert_eq!(link_places(&listening), 3 + handshakes);
    assert_eq!(link_receive_buffers(&dial), 1);
    assert_eq!(
        table_rows(&SessionLimits::defaults())
            .expect("the build's own")
            .pending_gets,
        if cfg!(feature = "query") {
            caps::MAX_PENDING_QUERIES
        } else {
            0
        },
        "a build that asks no query lends its gets no row"
    );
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
    let listener = |endpoints: Vec<String>| {
        client_config()
            .with(|config| CoopConfig {
                max_faces: 3,
                accept_pending: handshakes,
                ..config
            })
            .dial(endpoints)
            .listen(vec!["tcp/127.0.0.1:0".to_owned()])
    };
    let plan = |config: &super::Stated| {
        config
            .plan(&SessionLimits::defaults())
            .expect("lays an arena out")
    };
    let only = listener(Vec::new());
    let dialling = listener(vec!["tcp/127.0.0.1:7447".to_owned()]);
    assert!(!only.shape().dial_role() && dialling.shape().dial_role());
    let (only, dialling) = (plan(&only), plan(&dialling));
    assert_eq!(link_places(&only), 3 + handshakes);
    assert_eq!(link_places(&dialling), 1 + 3 + handshakes);
    assert_eq!((only.peers().tables, dialling.peers().tables), (3, 1 + 3));
    assert!(dialling.peers().dial && !only.peers().dial);
    // The bytes are the arena's, which lays a face's tables out only where it lends them. The
    // peers' pools are counted by their rows: those of few enough rows may lie with their slots
    // beside one another (`ROWS_BESIDE`), whose places past the shorter pool's rows are reserved
    // and never written, so a session of fewer faces may span more there.
    let of_rows = |plan: &crate::arena::ArenaPlan| {
        let pools = plan.peers().pools;
        let laid = pools.laid_bytes(crate::arena::ROWS_BESIDE)?;
        plan.reserved_bytes()?
            .checked_sub(laid)?
            .checked_add(pools.laid_bytes(false)?)
    };
    let (only_bytes, dialling_bytes) = (of_rows(&only), of_rows(&dialling));
    assert!(
        only_bytes.is_some() && only_bytes < dialling_bytes,
        "the listener that dials nothing holds fewer: {only_bytes:?}, not {dialling_bytes:?}"
    );
    let nothing = client_config().with(|config| CoopConfig {
        max_faces: 0,
        ..config
    });
    assert!(nothing.shape().dial_role(), "its open tries the dial role");
    assert_eq!(link_receive_buffers(&plan(&nothing)), 1);
}

/// The plan lays out a place for each face the session admits, the dial role's among them only
/// where it dials: a listener that dials nothing admits its clients from the first place on, and
/// lays out none beside theirs. CONTROL: the same listener with an endpoint to dial lays out one
/// more. Turned red by a place laid out for a dial role that dials nothing (`arena::places_of` read
/// of anything but the faces and the groups).
#[cfg(feature = "listen")]
#[test]
fn a_plan_lays_out_a_place_for_the_dial_role_only_where_it_dials() {
    let handshakes = caps::MAX_ACCEPT_PENDING.min(2);
    let places = |endpoints: Vec<String>| {
        client_config()
            .with(|config| CoopConfig {
                max_faces: 3,
                accept_pending: handshakes,
                ..config
            })
            .dial(endpoints)
            .listen(vec!["tcp/127.0.0.1:0".to_owned()])
            .plan(&SessionLimits::defaults())
            .expect("lays an arena out")
            .face_sets()
    };
    assert_eq!(places(Vec::new()), 3, "a place for each client");
    assert_eq!(
        places(vec!["tcp/127.0.0.1:7447".to_owned()]),
        1 + 3,
        "CONTROL: and the dial role's of a session that dials"
    );
}

/// A session's groups lie past the first place whatever else it holds, so a session of groups alone
/// lays out one place more than its groups, which no face takes; one that admits more faces than
/// its groups lays out a place for each face and no more. The groups are those the build counts
/// (`arena::group_rows`): one, the session's transport, without `multicast-beside-unicast`. Turned
/// red by a count that leaves a group no place (`arena::places_of` answering the faces alone), or by
/// one that lays a place for a group the plan does not count.
#[cfg(feature = "group")]
#[test]
fn a_session_of_groups_alone_lays_out_the_first_place_beside_them() {
    use crate::arena::{group_rows, places_of};
    assert_eq!(places_of(1, 0), 1, "CONTROL: a session of one face");
    assert_eq!(places_of(1, 1), 2, "one group alone");
    let two = group_rows(2);
    assert_eq!(
        places_of(two, 2),
        two + 1,
        "a config of two groups alone: those the build counts"
    );
    assert_eq!(places_of(3, 1), 3, "a group among three faces");
}

/// A session of one link lends its peer every row the pools have past those kept, as no other peer
/// comes beside it, and one of a group alone holds some back, as a member may join it later. Turned
/// red by a group's face counted as the session's one face (`ArenaPlan::lone_peer`).
#[cfg(all(feature = "group", wz_face_spans))]
#[test]
fn a_group_alone_is_no_session_of_one_peer() {
    let lone = |groups| {
        client_config()
            .with(|config| CoopConfig {
                max_faces: 0,
                ..config
            })
            .joining(groups)
            .plan(&SessionLimits::defaults())
            .expect("lays an arena out")
            .lone_peer()
    };
    assert_eq!((lone(vec![]), lone(vec![group_join(1_024)])), (true, false));
}

/// Each face's peer tables are lent no stage: the answers to its peer's Interests and the
/// engine's queryable's replies are written where they are made. Nor is the `Final`s' stage lent
/// a row: a peer's queries owe theirs in the rows of the queryables' plane. `MAX_PENDING_REPLIES`
/// bounds the replies the consolidating gets hold, so a value over the build's refuses the open
/// by its name where the build makes gets, and is no bound of a face's tables.
#[test]
fn each_faces_peer_tables_are_lent_no_stage() {
    let built = client_config()
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let rows = built.peers().rows;
    let holds = cfg!(feature = "query");
    assert_eq!(rows.finals, 0);
    let mut over = SessionLimits::defaults();
    // A build that sizes the hold by the limit has no value over it in its domain.
    if holds
        && over
            .select_max_pending_replies(Quota::at_most(caps::MAX_PENDING_REPLIES + 1))
            .is_ok()
    {
        assert_eq!(
            client_config().plan(&over),
            Err(ArenaRefused::Limit {
                limit: ArenaLimit::MaxPendingReplies,
                why: UnlentRows::OverCeiling {
                    value: caps::MAX_PENDING_REPLIES + 1,
                    ceiling: caps::MAX_PENDING_REPLIES,
                },
            }),
            "a limit of the held replies over the build's refuses the open"
        );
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
    let one = client_config()
        .with(|config| CoopConfig {
            max_faces: 0,
            ..config
        })
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let four = client_config()
        .with(|config| CoopConfig {
            max_faces: 3,
            ..config
        })
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let face = |each: usize, session: usize, sets: usize| (each * sets).min(session);
    let own = caps::MAX_REMOTE_DECLS.min(OWN_ROWS);
    for (plan, sets) in [(&one, 1), (&four, 4)] {
        let pools = plan.peers().pools;
        assert_eq!(
            (pools.remote_decls, pools.aliases, pools.interests),
            (
                face(own, caps::SESSION_MAX_REMOTE_DECLS, sets),
                face(
                    caps::MAX_PEER_KEYEXPR_ALIASES.min(OWN_ROWS),
                    caps::SESSION_MAX_PEER_KEYEXPR_ALIASES,
                    sets
                ),
                face(
                    caps::MAX_INBOUND_SUB_INTERESTS.min(OWN_ROWS),
                    caps::SESSION_MAX_INBOUND_SUB_INTERESTS,
                    sets
                ),
            ),
            "a session of {sets} faces"
        );
        assert_eq!(
            pools.aliases + pools.shared_aliases,
            face(
                caps::MAX_PEER_KEYEXPR_ALIASES,
                caps::SESSION_MAX_PEER_KEYEXPR_ALIASES.min(MAX_POOL_ROWS),
                sets
            ),
            "the aliases kept and shared of a session of {sets} faces"
        );
    }
    if caps::MAX_REMOTE_DECLS < 2 || caps::SESSION_MAX_REMOTE_DECLS < 2 {
        // A pool of one row cannot be lowered and still hold one.
        return;
    }
    let lowered = lowered(|l| l.select_session_max_remote_decls(Quota::at_most(1)));
    let at_one = client_config()
        .with(|config| CoopConfig {
            max_faces: 3,
            ..config
        })
        .plan(&lowered)
        .expect("lays an arena out");
    assert_eq!(at_one.peers().pools.remote_decls, 1);
    assert_eq!(
        (at_one.peers().pools.aliases, at_one.peers().rows),
        (four.peers().pools.aliases, four.peers().rows),
        "the other pools and the faces' tables are untouched"
    );
}

/// A session whose config states nothing lays rows out for every declaration one peer may hold where
/// its block is the host's pages, and for 256 of a kind, as it is kept in a table of its own, where
/// the block is memory from the open on. Turned red by a static or a heap's block sized by the bound
/// of a host's pages, or by a host's session that shares fewer than the pool has.
#[test]
fn a_block_that_is_memory_lays_out_no_row_of_the_hosts_bound() {
    if !wz_session_core::peer_tables::SHARES_ROWS || caps::MAX_REMOTE_DECLS <= 1_024 {
        // The faces keep the rows, or the build states a bound both hold.
        return;
    }
    let one = client_config()
        .with(|config| CoopConfig {
            max_faces: 0,
            ..config
        })
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let pools = one.peers().pools;
    let shared = if cfg!(feature = "host-pages") {
        (caps::MAX_REMOTE_DECLS - OWN_ROWS).min(MAX_POOL_ROWS - 3 * OWN_ROWS)
    } else {
        256 - OWN_ROWS
    };
    assert_eq!((pools.remote_decls, pools.shared_decls), (OWN_ROWS, shared));
}

/// A session whose config states nothing lays rows out for every Interest one peer may have it
/// remember where its block is the host's pages, four such peers' at most past the sixteen kept for
/// each face, and for sixteen a face alone where the block is memory from the open on. Turned red
/// by a static or a heap's block sized by the bound of a host's pages, by a face alone that reaches
/// less than its bound, or by a pool grown with every face.
#[test]
fn the_interests_pool_keeps_sixteen_a_face_and_shares_the_hosts_bound() {
    use crate::arena::kept_and_shared;
    if !wz_session_core::peer_tables::SHARES_ROWS || caps::MAX_INBOUND_SUB_INTERESTS <= 1_024 {
        // The faces keep the rows, or the build states a bound both hold.
        return;
    }
    let one = client_config()
        .with(|config| CoopConfig {
            max_faces: 0,
            ..config
        })
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let pools = one.peers().pools;
    let shared = if cfg!(feature = "host-pages") {
        caps::MAX_INBOUND_SUB_INTERESTS - OWN_ROWS
    } else {
        0
    };
    assert_eq!(
        (pools.interests, pools.shared_interests),
        (OWN_ROWS, shared)
    );
    let rows = |faces, bound, session| {
        kept_and_shared(
            1,
            faces,
            (ArenaLimit::MaxInboundSubInterests, bound),
            (ArenaLimit::SessionMaxInboundSubInterests, session),
        )
    };
    assert_eq!(rows(1, 4_096, 65_535), Ok((16, 4_080)), "its bound");
    assert_eq!(rows(4, 4_096, 65_535), Ok((64, 16_320)), "each its bound");
    assert_eq!(rows(22, 4_096, 65_535), Ok((352, 16_384)), "four bounds");
    assert_eq!(rows(1_001, 16, 16_016), Ok((16_016, 0)), "none but kept");
    assert_eq!(rows(4, 4_096, 100), Ok((64, 36)), "a hundred stated");
    assert_eq!(rows(4, 4_096, 1), Ok((1, 0)), "a session held to one");
}

/// The pools a declaration takes a row of lie with their slots beside one another in a session of up
/// to twenty faces at the default bounds, so what a peer declares first is written on the page its
/// link's buffers start on. Turned red by a count of the declarations' rows that outgrows what the
/// pools lie beside one another over (`BESIDE_ROWS`), which parts them.
#[cfg(all(
    feature = "host-pages",
    wz_links_lent,
    wz_face_spans,
    any(feature = "listen", feature = "group")
))]
#[test]
fn a_session_of_a_few_faces_lays_its_pools_slots_together() {
    if !crate::arena::POOLS_MEET_LINKS
        || caps::MAX_REMOTE_DECLS > 256
        || caps::MAX_PEER_KEYEXPR_ALIASES > 16
    {
        // Bounds of another build's, whose pools may be past what lies together.
        return;
    }
    for max_faces in [0, 1, 4, 10, 19] {
        let plan = client_config()
            .with(|config| CoopConfig {
                max_faces,
                ..config
            })
            .plan(&SessionLimits::defaults())
            .expect("lays an arena out");
        let pools = plan.peers().pools;
        assert!(
            pools.laid_bytes(true) > pools.laid_bytes(false),
            "{max_faces} faces besides the dial's: {} aliases, {} declarations",
            pools.aliases,
            pools.decl_rows()
        );
    }
}
/// The declarations' pool keeps sixteen rows of each kind for a face and shares others past them: a
/// session of one face lends that face its bound of one kind, one of any number of faces up to four
/// such bounds, one that raises the face's bound more, and one of a lower limit of its own no more of
/// a kind than that. Turned red by the kept rows taken out of the shared ones, by a face alone that
/// reaches less than its bound, or by a session's limit not read.
#[test]
fn the_declarations_pool_shares_what_no_face_was_kept() {
    use crate::arena::decl_rows;
    let rows = |faces, bound, session| {
        decl_rows(
            faces,
            (ArenaLimit::MaxRemoteDecls, bound),
            (ArenaLimit::SessionMaxRemoteDecls, session),
        )
    };
    let unstated = 1_001 * OWN_ROWS + 4 * 256;
    assert_eq!(rows(1, 256, unstated), Ok((16, 240)), "its bound of a kind");
    assert_eq!(rows(4, 256, unstated), Ok((64, 960)), "each its bound");
    assert_eq!(rows(5, 256, unstated), Ok((80, 1_024)), "four bounds");
    assert_eq!(rows(22, 256, unstated), Ok((352, 1_024)), "as many");
    assert_eq!(rows(1_001, 256, unstated), Ok((16_016, 1_024)), "as many");
    assert_eq!(
        rows(4, 16, unstated),
        Ok((64, 0)),
        "a bound no more than kept"
    );
    assert_eq!(
        rows(2, 5, unstated),
        Ok((10, 0)),
        "a bound below the kept rows"
    );
    assert_eq!(
        rows(4, 1_000, unstated),
        Ok((64, 3_936)),
        "each its raised bound"
    );
    assert_eq!(
        rows(1, MAX_POOL_ROWS, MAX_POOL_ROWS),
        Ok((16, MAX_POOL_ROWS - 3 * OWN_ROWS)),
        "no more than a pool names"
    );
    assert_eq!(
        rows(1_001, MAX_POOL_ROWS, MAX_POOL_ROWS),
        Ok((16_016, MAX_POOL_ROWS - 3 * 16_016)),
        "a thousand faces share what the kept rows leave of the pool"
    );
    assert_eq!(rows(4, 256, 500), Ok((64, 436)), "500 of a kind stated");
    assert_eq!(rows(4, 256, 1), Ok((1, 0)), "a session held to one");
    assert_eq!(
        rows(2_000, 16, MAX_POOL_ROWS),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::SessionMaxRemoteDecls,
            why: UnlentRows::OverCeiling {
                value: 3 * 2_000 * OWN_ROWS,
                ceiling: MAX_POOL_ROWS,
            },
        }),
        "the three kinds lie in one pool"
    );
}

/// The aliases' pool keeps sixteen rows for a face and shares the rest: a face alone reaches every id
/// the wire names, several share what is left of the most rows a pool names, and a bound no more than
/// kept shares none, as a microcontroller's session's. A group's face that keeps its members'
/// keyexprs adds theirs, or a peer's bound where that is more. Turned red by a face alone that reaches
/// less than its bound, a pool of more rows than a `u16` names, or a row shared where none is asked.
#[test]
fn the_aliases_pool_shares_what_no_face_was_kept() {
    use crate::arena::alias_rows;
    let rows = |faces, groups, bound, session| {
        alias_rows(
            faces,
            groups,
            (ArenaLimit::MaxPeerKeyexprAliases, bound),
            (ArenaLimit::SessionMaxPeerKeyexprAliases, session),
        )
    };
    let most = MAX_POOL_ROWS;
    assert_eq!(most, usize::from(u16::MAX), "every id but zero");
    assert_eq!(rows(1, 0, most, most), Ok((16, most - 16)), "a face alone");
    assert_eq!(rows(4, 0, most, most), Ok((64, most - 64)), "four share");
    assert_eq!(rows(4, 0, 16, 16_016), Ok((64, 0)), "no more than kept");
    assert_eq!(rows(2, 0, 5, most), Ok((10, 0)), "below the kept rows");
    assert_eq!(rows(4, 0, 100, 200), Ok((64, 136)), "200 stated in all");
    assert_eq!(rows(4, 0, 100, 1), Ok((1, 0)), "a session held to one");
    assert_eq!(rows(0, 0, most, most), Ok((0, 0)), "no face");
    #[cfg(feature = "multicast-declarations")]
    {
        use crate::arena::GROUP_FACE_ALIASES;
        assert_eq!(
            rows(2, 1, 16, most),
            Ok((32, GROUP_FACE_ALIASES.max(16) - 16)),
            "one peer's and every member's"
        );
        assert_eq!(rows(2, 1, most, most), Ok((32, most - 32)));
    }
}

/// Whatever faces a session may take besides the dial's, its peer declares more liveliness tokens
/// than were kept for a face, up to a peer's bound, and a liveliness subscriber hears each: a
/// session of twenty-two faces, or the build's own count where that is less, and one of the
/// build's own count. The CONTROL is that no
/// declaration was refused. Turned red by the rows kept for each face taken out of those the faces
/// share, which leaves a session of many faces none.
#[cfg(all(feature = "liveliness", feature = "query"))]
#[test]
fn a_peer_declares_past_its_kept_rows_in_a_session_of_many_faces() {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{LivelinessSink, WireKey};
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    const TOKENS: usize = OWN_ROWS + 1;
    if caps::MAX_REMOTE_DECLS < TOKENS {
        // A peer's own bound refuses the token past the kept rows.
        return;
    }
    let keys: Vec<&'static str> = (0..TOKENS)
        .map(|at| &*Box::leak(format!("demo/t/{at:02}").into_boxed_str()))
        .collect();
    // A build of fewer faces, or of none besides the dial's, is asked for those it admits.
    let admitted =
        crate::arena::admitted_faces(&wz_session_core::limits::SessionLimits::defaults())
            .expect("the build admits its own faces");
    for max_faces in [admitted.min(21), admitted] {
        super::warnings::keep();
        let sim = Sim::new(0x5eed_dec1);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            max_faces,
            ..config
        }));
        let told = Arc::new(Mutex::new(Vec::new()));
        let heard = told.clone();
        engine
            .declare_entity_on_wire(
                "demo/t/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    false,
                    LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        heard.lock().unwrap().push(sample.keyexpr.to_owned());
                    }),
                ),
            )
            .expect("the engine has liveliness in this build");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) >= 1
        });
        for (id, key) in (1..).zip(&keys) {
            router.send(Command::DeclareToken(id, key));
        }
        sim.reads_until(&engine, "every token to be told", || {
            told.lock().unwrap().len() >= TOKENS
        });
        assert_eq!(*told.lock().unwrap(), keys, "{max_faces} faces");
        assert_eq!(
            super::warnings::take(),
            [""; 0],
            "CONTROL: none was refused"
        );
    }
}

/// A pool names its rows by `u16`: a count past `MAX_POOL_ROWS` refuses the open by the limit
/// that set it, the session's for a pool of many faces and the face's for a pool of one, and a
/// count at it is lent.
#[test]
fn a_pool_past_what_a_u16_names_refuses_the_open_by_its_limit() {
    use crate::arena::kind_rows;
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
#[cfg(all(feature = "listen", wz_one_lock, wz_links_lent))]
#[test]
fn a_listening_session_reserves_places_for_the_publishes_it_keeps() {
    use wz_session_core::policy::HeldPublishDrop;

    let config = client_config().with(|config| CoopConfig {
        max_faces: 2,
        ..config
    });
    let plan = config
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let batch = plan.link_bytes();
    let places = row(&plan, "handed leg places");
    assert_eq!(places.entry_bytes, batch, "a place is a batch long");
    let expected = match SessionPolicy::defaults().held_publish_drop() {
        HeldPublishDrop::HeldFaces => caps::HANDED_LEG_BYTES / batch,
        HeldPublishDrop::EveryFace => 0,
    };
    assert_eq!(places.count, expected);
    assert_eq!(
        places.span(),
        wz_session_core::bounded::Arena::cells_body_bytes(batch, expected)
            .and_then(wz_session_core::bounded::Arena::span),
        "the places' row holds their links ahead of them"
    );
}

/// A session that listens and sends each face its own leg (`direct`) reserves no place for a
/// handed publish, whatever `held-publish-drop` says: a leg dropped is dropped on its own face,
/// and no other face is owed it. The CONTROL is the links' receive buffers, which it reserves.
/// Turned red by the handed legs' rows laid out in a build that reads its faces where they lie.
/// The one-lock form (`wz_one_lock`) sends every face under the session's lock and keeps them.
#[cfg(all(feature = "listen", not(wz_one_lock)))]
#[test]
fn a_session_that_sends_each_face_its_own_leg_reserves_no_handed_places() {
    let config = client_config().with(|config| CoopConfig {
        max_faces: 2,
        ..config
    });
    let plan = config
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    assert!(
        link_receive_buffers(&plan) > 0,
        "CONTROL: the links hold buffers"
    );
    for part in ["handed leg places", "handed legs"] {
        assert!(
            plan.rows().all(|row| row.part() != part),
            "no row of {part}"
        );
    }
}

/// The session is lent one table of reassembly buffers, as many as its links claim at once, each
/// as long as the session's `PICO_FRAG_MAX_BYTES`: a session that lowers its `REASSEMBLY_CHAINS`
/// to one, or to none, is lent the same count, since a link that rejoins in its own buffers takes
/// one for each reliability whatever the count states, and the count is the part a session whose
/// faces rejoin in Routers is lent of it; the length a session lowers is its buffers', and a value
/// of either over the build's refuses the plan under its own name. A report reads the same count
/// (`link_buffers`). Turned red by a table laid out at the stated count (`chain_table`), which
/// closes a session whose faces outnumber it at a first fragment. A session whose chains grow is
/// lent no table (`an_arena_of_growing_chains_lays_out_no_reassembly_buffer`).
#[cfg(not(feature = "grow-with-peers"))]
#[test]
fn the_session_is_lent_one_table_of_reassembly_buffers_of_its_claims_and_the_snapshots_length() {
    let config = client_config().with(|config| CoopConfig {
        max_faces: BESIDE_DIAL,
        ..config
    });
    let built = config
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let links = config.shape().links().expect("the links are counted");
    let chains = chains_of(links);
    assert_eq!(row(&built, "reassembly buffers").count, chains);
    assert_eq!(
        row(&built, "reassembly buffers").entry_bytes,
        caps::PICO_FRAG_MAX_BYTES
    );
    assert_eq!(built.reassembly(), (caps::PICO_FRAG_MAX_BYTES, chains));
    let one_link = client_config()
        .with(|config| CoopConfig {
            max_faces: 0,
            ..config
        })
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    assert_eq!(
        one_link.reassembly(),
        (caps::PICO_FRAG_MAX_BYTES, chains_of(1)),
        "the table of a session of one link"
    );
    let lowered_bytes = lowered(|l| l.select_pico_frag_max_bytes(Quota::at_most(1024)));
    let plan = config.plan(&lowered_bytes).expect("lays an arena out");
    assert_eq!(row(&plan, "reassembly buffers").entry_bytes, 1024);
    for stated in [0, 1] {
        let lowered_count = lowered(|l| l.select_reassembly_chains(Quota::at_most(stated)));
        let plan = config.plan(&lowered_count).expect("lays an arena out");
        assert!(
            stated < chains,
            "CONTROL: the session states fewer than its links claim"
        );
        assert_eq!(
            plan.reassembly(),
            (caps::PICO_FRAG_MAX_BYTES, chains),
            "a session that states {stated} is lent every claim"
        );
        assert_eq!(row(&plan, "reassembly buffers").count, chains);
        assert_eq!(
            crate::arena::link_buffers(1, config.batch_size, true, &lowered_count)
                .map(|buffers| buffers.chains),
            Ok(chains_of(1)),
            "a report reads the plan's count"
        );
    }
    let over = caps::PICO_FRAG_MAX_BYTES + 1;
    let mut raised = SessionLimits::defaults();
    if raised
        .select_pico_frag_max_bytes(Quota::at_most(over))
        .is_ok()
    {
        assert_eq!(
            config.plan(&raised),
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
        assert_eq!(config.plan(&raised), Err(refused));
        assert_eq!(
            crate::arena::link_buffers(1, config.batch_size, true, &raised)
                .map(|buffers| buffers.chains),
            Err(refused),
            "a report is refused as the plan is"
        );
    }
}

/// A group's member rows declare the chain buffers they claim at once, one for each channel of each
/// member row (`arena::GROUP_MEMBERS`), or of the 32 first that rejoin where the rows are more, or the
/// larger of that and a Router's where the session may hold one,
/// and a session claims them for the groups its plan makes a place for (`arena::group_rows`), not
/// for each group its config names. Turned red by a declaration other than what the rows hold, or
/// by claims counted for a group past `GROUP_FACES`, which the open refuses.
#[cfg(all(feature = "group", not(feature = "grow-with-peers")))]
#[test]
fn a_sessions_chain_claims_count_the_groups_its_plan_makes_rows_for() {
    let rejoining = if cfg!(feature = "host-pages") {
        crate::arena::GROUP_MEMBERS.min(32)
    } else {
        crate::arena::GROUP_MEMBERS
    };
    let rows = rejoining * wz_session_core::sn::PEER_CHANNELS;
    let each = if cfg!(feature = "reassembly-router") {
        rows.max(wz_runtime_coop::reassembly_rx::SESSION_CHAIN_BUFFERS)
    } else {
        rows
    };
    assert_eq!(crate::engine::GROUP_CHAINS, Some(each));
    assert_eq!(crate::arena::chains_claimed(0, 0), Some(0));
    for groups in [1, 2, crate::arena::GROUP_FACES + 1] {
        assert_eq!(
            crate::arena::chains_claimed(0, groups),
            Some(crate::arena::group_rows(groups) * each),
            "{groups} groups named"
        );
    }
}

/// A session whose transport is a group holds its table of chains for the group's member rows,
/// which hold one for each channel of each member, as zenoh-pico's member entries hold a buffer for
/// each reliability: the table is every chain its links and its group claim, and never empty where a
/// member may fragment. Turned red by a table that counts the links' claims alone, which lays none
/// out for a session of no link beside its group, or one held to the stated `REASSEMBLY_CHAINS`.
#[cfg(all(feature = "group", not(feature = "grow-with-peers")))]
#[test]
fn a_group_sessions_pool_holds_what_its_member_rows_claim() {
    let config = client_config().joining(vec![group_join(1_024)]);
    let links = config.shape().links().expect("the links are counted");
    let claimed = crate::engine::LINK_CHAINS
        .and_then(|each| links.checked_mul(each))
        .zip(crate::engine::GROUP_CHAINS)
        .and_then(|(by_links, each)| by_links.checked_add(each))
        .expect("the claims are counted");
    let plan = config
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let buffers = row(&plan, "reassembly buffers");
    assert_eq!(buffers.count, claimed);
    assert!(
        buffers.count >= 2,
        "a member's pair of chains finds its buffers: {plan:?}"
    );
}

/// Where what the peers add grows (`grow-with-peers`) a group's member rows claim as many pairs as
/// the group admits members, which no build constant bounds: the session's pool is the one it
/// states. Turned red by a growing table that declares a bound.
#[cfg(all(feature = "group", feature = "grow-with-peers"))]
#[test]
fn a_growing_member_table_claims_no_bound_of_the_pool() {
    assert_eq!(crate::engine::GROUP_CHAINS, None);
    assert_eq!(crate::arena::chains_claimed(0, 1), None);
}

/// A build without groups counts no claim for the groups a config names, which its open refuses by
/// name: the plan still lays out, its table the links' claims alone. Turned red by a claim that
/// refuses the plan for a group the build cannot join.
#[cfg(not(feature = "group"))]
#[test]
fn a_build_without_groups_counts_no_claim_for_a_group_it_refuses() {
    assert_eq!(crate::arena::chains_claimed(0, 2), Some(0));
    assert_eq!(
        crate::arena::chains_claimed(3, 2),
        crate::arena::chains_claimed(3, 0)
    );
}

/// A link's stage declares the chain buffers it claims at once: one for each channel its peer
/// numbers its fragments on where the link rejoins in its own buffers, and the larger of those and a
/// Router's slots with the message it keeps where the session may hold a Router. Turned red by a declaration other than what the stage holds.
#[test]
fn a_links_stage_claims_a_buffer_a_reliability_or_a_routers_slots_and_its_kept_message() {
    use wz_session_core::sn::PEER_CHANNELS;
    let expected = if cfg!(feature = "reassembly-router") {
        PEER_CHANNELS.max(wz_runtime_coop::reassembly_rx::SESSION_CHAIN_BUFFERS)
    } else {
        PEER_CHANNELS
    };
    assert_eq!(crate::engine::LINK_CHAINS, Some(expected));
}

/// The arena's reassembly buffers are the table's count times a buffer's bytes, the count what the
/// session's links claim at once (`engine::LINK_CHAINS` each), for a session of no face beside its
/// dial role's, of a few and of the build's `MAX_FACES`; two sessions whose tables hold as many lay
/// out the same span, and a session of more links never holds fewer. Turned red by a table laid
/// out at another count than the links claim (`ArenaPlan::lay_out`).
#[cfg(not(feature = "grow-with-peers"))]
#[test]
fn the_arenas_reassembly_bytes_are_the_pool_its_links_claim_times_a_buffer() {
    let spans = |max_faces: usize| {
        let config = client_config().with(|config| CoopConfig {
            max_faces,
            ..config
        });
        let links = config.shape().links().expect("the links are counted");
        let claimed = chains_of(links);
        let plan = config
            .plan(&SessionLimits::defaults())
            .expect("lays an arena out");
        let buffers = row(&plan, "reassembly buffers");
        assert_eq!(buffers.count, claimed, "{max_faces} faces");
        assert_eq!(
            buffers.bytes(),
            claimed.checked_mul(caps::PICO_FRAG_MAX_BYTES),
            "{max_faces} faces"
        );
        (claimed, buffers.span())
    };
    let alone = spans(0);
    let most = if crate::arena::TAKES_FACES {
        caps::MAX_FACES
    } else {
        0
    };
    for max_faces in [BESIDE_DIAL, most] {
        let laid = spans(max_faces);
        assert!(laid.0 >= alone.0, "{max_faces} faces hold fewer");
        if laid.0 == alone.0 {
            assert_eq!(laid, alone, "{max_faces} faces");
        }
    }
}

/// Where chains grow (`grow-with-peers`) the arena lays out no reassembly buffer and no flag of
/// one: each chain takes its buffer of the allocator as it starts. Turned red by a plan that lays
/// the build's buffers out beside the growing chains (`ArenaPlan::lay_out`'s reassembly table).
#[cfg(feature = "grow-with-peers")]
#[test]
fn an_arena_of_growing_chains_lays_out_no_reassembly_buffer() {
    let plan = client_config()
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    assert!(
        plan.rows().all(|row| row.part() != "reassembly buffers"),
        "no reassembly table in the arena"
    );
    assert_eq!(
        plan.reassembly().1,
        caps::REASSEMBLY_CHAINS,
        "the count still bounds the chains"
    );
}

/// A session whose config states one reassembly buffer rejoins one chain at a time: a chain of
/// the other reliability that starts while the first is open is refused as pool exhaustion and
/// counted by the session's staging, and once the first has rejoined its message and given its
/// buffer back the next chain begins, uncounted. The CONTROL is a session at the build's count,
/// where the same second chain begins. Turned red by an open that lends the table at the build's
/// count whatever the config states, or a refusal the staging does not count.
#[cfg(feature = "reassembly-router")]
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
    /// The session `config` opens on `sim`, rejoining in its faces' Routers.
    fn routed(sim: &Sim, config: crate::tests::Stated) -> EngineHold<SimEngine> {
        let policy = super::in_routers(crate::engine::resolve_policy(&config));
        sim.open_under(config, policy)
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        // A router stand-in serves one session, so each session below dials one of its own.
        let router = sim.stand_in(CatchAll::None);
        let one = routed(
            &sim,
            sim.config()
                .under(lowered(|l| l.select_reassembly_chains(Quota::at_most(1)))),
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
            let built = routed(&sim, sim.config());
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

/// The session's lock hands its state whole from one thread's hold to the next: while one thread
/// holds it no other reaches the state, so what a hold reads at its start it reads again at its
/// end, and no hold's write is lost. Each hold yields while it is kept, so the other thread's take
/// waits on it and the hand-off from a hold let go of to a take that waited is made many times; the
/// interpreter's run of the arena's tests reads each access to the state against the lock's
/// ordering. The CONTROL is the count read before the threads, which the holds move by at least
/// their number. Turned red by a guard that reaches the state with no hold of the lock beside it.
// Two threads on one session at once, which a build of one thread does not have.
#[cfg(feature = "threads")]
#[test]
fn the_session_lock_hands_its_state_whole_from_one_thread_to_the_next() {
    const HOLDS: usize = 8;
    let sim = Sim::new(1);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let start = engine.services();
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                for _ in 0..HOLDS {
                    let (before, after) = engine.count_a_hold(|| {
                        for _ in 0..4 {
                            std::thread::yield_now();
                        }
                    });
                    assert_eq!(
                        before, after,
                        "no other hold reached the state during this one"
                    );
                }
            });
        }
    });
    assert!(
        engine.services() >= start + 2 * HOLDS,
        "every hold's write is kept: {} from {start}",
        engine.services()
    );
}

/// Each get the session holds pending, a query's or a liveliness snapshot's, is a row of the
/// session's tables, and each reply a get holds back a row of the tables' held replies: the plan
/// lends the tables a row of each for every get and reply the limits admit at once, and lays out no
/// table of a get's own apart from them. Turned red by a plan that lends the tables no row of a
/// get, or that lays out the ends of legs, their callbacks or the held
/// replies as parts of their own again.
#[cfg(feature = "query")]
#[test]
fn the_tables_hold_a_row_for_each_get_and_each_held_reply() {
    let plan = client_config()
        .with(|config| CoopConfig {
            max_faces: BESIDE_DIAL,
            ..config
        })
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let tables = table_rows(&SessionLimits::defaults()).expect("the build's own");
    assert_eq!(
        tables.pending_gets,
        caps::MAX_PENDING_QUERIES,
        "a row of the tables for each get pending at once, a query or a snapshot"
    );
    assert_eq!(tables.held_replies, caps::MAX_PENDING_REPLIES);
    for part in ["ended legs", "leg callbacks", "held replies", "get plane"] {
        assert!(
            plan.rows().all(|laid| laid.part() != part),
            "no part of its own holds the {part}"
        );
    }
}

/// How many queries a session of `limits` holds for its callbacks at once.
#[cfg(feature = "queryable")]
fn held_queries(limits: &SessionLimits) -> Result<usize, ArenaRefused> {
    crate::arena::CountedRows::of(crate::arena::LaidLimits::of(limits))
        .map(|rows| rows.held_queries)
}

/// The queries held for their callbacks are the value of `MAX_PENDING_FINALS` the open resolved,
/// the build's for a session that states none.
#[cfg(feature = "queryable")]
#[test]
fn the_plan_holds_the_queries_its_limit_resolves() {
    let built = SessionLimits::defaults();
    client_config().plan(&built).expect("lays an arena out");
    assert_eq!(held_queries(&built), Ok(caps::MAX_PENDING_FINALS));
    let lowered = lowered(|l| l.select_max_pending_finals(Quota::at_most(1)));
    client_config().plan(&lowered).expect("lays an arena out");
    assert_eq!(held_queries(&lowered), Ok(1));
}

/// The rows of the queries a session answers lie in rows of the arena, one for each query the
/// session holds at once, as its limit resolves it, where the arena lends them; a build of the
/// region's form keeps them in its region (`StatePlaces::tables`) and its arena lays out none.
/// What a reply to each query a program keeps is built from lies in a table of its own beside
/// them, as many rows, and not in the rows of the queries. Turned red by rows sized by the build's
/// ceiling, by a plan that lends none, by a region's plan that lends them again, by a second
/// table of rows for the same queries, or by kept answers counted apart from the queries held.
#[cfg(feature = "queryable")]
#[test]
fn the_plan_lends_a_row_of_held_finals_for_each_query_held() {
    let lowered = lowered(|l| l.select_max_pending_finals(Quota::at_most(3)));
    let plan = client_config().plan(&lowered).expect("lays an arena out");
    assert_eq!(held_queries(&lowered), Ok(3));
    let finals: Vec<_> = plan
        .rows()
        .filter(|row| row.part().ends_with(" finals") || row.part() == "kept answers")
        .map(|row| (row.part(), row.count, row.entry_bytes))
        .collect();
    assert!(finals.is_empty(), "{finals:?}");
}

/// A build without queryables holds no query, so its plan lays out no row of Finals.
#[cfg(not(feature = "queryable"))]
#[test]
fn a_build_without_queryables_lays_out_no_row_of_finals() {
    let plan = client_config()
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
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
        client_config()
            .with(|config| CoopConfig {
                max_faces: 3,
                ..config
            })
            .listen(listen.clone())
            .plan(&two_faces),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::MaxFaces,
            why: UnlentRows::OverCeiling {
                value: 3,
                ceiling: 2,
            },
        })
    );
    let at_two = client_config()
        .with(|config| CoopConfig {
            max_faces: 2,
            ..config
        })
        .listen(listen.clone())
        .plan(&two_faces)
        .expect("CONTROL: the faces the session admits lay an arena out");
    assert_eq!(at_two.peers().tables, 2);

    let one_handshake = lowered(|l| l.select_max_accept_pending(Quota::at_most(1)));
    let listener = client_config()
        .with(|config| CoopConfig {
            max_faces: 2,
            accept_pending: 2,
            ..config
        })
        .listen(listen);
    assert_eq!(
        listener.plan(&one_handshake),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::MaxAcceptPending,
            why: UnlentRows::OverCeiling {
                value: 2,
                ceiling: 1,
            },
        })
    );
    listener
        .listen(Vec::<String>::new())
        .plan(&one_handshake)
        .expect("a session that only dials takes no handshake");

    assert_eq!(
        client_config()
            .with(|config| CoopConfig {
                max_faces: usize::MAX,
                ..config
            })
            .plan(&SessionLimits::defaults()),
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
        client_config()
            .with(|config| CoopConfig {
                max_faces: 1,
                ..config
            })
            .plan(&SessionLimits::defaults()),
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::MaxFaces,
            why: UnlentRows::OverCeiling {
                value: 1,
                ceiling: 0,
            },
        })
    );
    let plan = client_config()
        .with(|config| CoopConfig {
            max_faces: 0,
            ..config
        })
        .plan(&SessionLimits::defaults())
        .expect("CONTROL: the dial role's face alone lays an arena out");
    assert_eq!(plan.face_sets(), 1);
    assert!(plan.peers().dial, "the one face is the dial role's");
}

/// The links' rows are what the open lends first: their tables take exactly the rows' spans, a
/// receive buffer of the batch and a ring of [`LINK_TX_SLOTS`] buffers of it for each link the config admits,
/// and the rest of the plan fills the arena to its size, so the reservation is still the plan.
#[cfg(wz_links_lent)]
#[test]
fn the_links_rows_are_lent_first_and_the_reservation_is_still_the_plan() {
    use crate::arena::LINK_TX_SLOTS;

    let config = client_config().with(|config| CoopConfig {
        max_faces: BESIDE_DIAL,
        ..config
    });
    let held = 1 + BESIDE_DIAL;
    let batch = usize::from(config.batch_size);
    let plan = config
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    assert_eq!(
        row(&plan, "link receive buffers").count,
        pooled(caps::RX_POOL_BUFFERS, held),
        "the links share a pool, of no more buffers than links"
    );
    assert_eq!(
        row(&plan, "link receive buffers").entry_bytes,
        crate::arena::LINK_RX_BATCHES * batch
    );
    assert_eq!(link_places(&plan), held);
    assert_eq!(
        row(&plan, "link transmit slots").count,
        held,
        "a transmit ring for each link, which no other link shares"
    );
    assert_eq!(
        row(&plan, "link transmit slots").entry_bytes,
        LINK_TX_SLOTS * batch
    );
    let session = SessionArena::reserve(&plan, AnyMemory::of(&AllocatorMemory))
        .expect("the host has the memory");
    // SAFETY: the arena was reserved by `plan`, whose links' tables are made of it once.
    let tables = plan
        .transport()
        .links_from(&unsafe { session.laid(plan.head_bytes()) })
        .tables;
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
#[cfg(wz_links_lent)]
#[test]
fn the_receive_rows_are_the_buffers_and_their_heads_and_take_what_the_cells_take() {
    use wz_session_core::byte_cells::CELL_HEAD;

    for batch in [1024_u16, 1000] {
        let config = client_config().with(|config| CoopConfig {
            batch_size: batch,
            max_faces: BESIDE_DIAL,
            ..config
        });
        let plan = config
            .plan(&SessionLimits::defaults())
            .expect("lays an arena out");
        let buffers = row(&plan, "link receive buffers");
        let heads = row(&plan, "link receive heads");
        assert_eq!(
            buffers.entry_bytes,
            (usize::from(batch) * crate::arena::LINK_RX_BATCHES).next_multiple_of(CELL_HEAD),
            "a buffer of the batches of {batch}"
        );
        assert_eq!(
            (heads.count, heads.entry_bytes),
            (buffers.count, CELL_HEAD),
            "a head for each buffer"
        );
        let rows = plan.transport().link_rows();
        let cells = buffers.span().zip(heads.span()).map(|(b, h)| b + h);
        assert_eq!(
            wz_session_core::bounded::Arena::counted_cells_bytes(rows.rx_len, rows.rx_buffers)
                .and_then(wz_session_core::bounded::Arena::span),
            cells,
            "the receive cells take the buffers' and the heads' rows, a batch of {batch}"
        );
        // Where the plan places the buffers in a page, the cells past the first lie past the rings.
        let ahead = if crate::arena::ROWS_BESIDE {
            cells.and_then(|cells| cells.checked_div(buffers.count))
        } else {
            cells
        };
        assert_eq!(
            ahead.map(|cells| rows.rx_at.past(cells)),
            Some(rows.tx_at.cells),
            "the transmit rings lie past the receive cells in the body, a batch of {batch}"
        );
        let session = SessionArena::reserve(&plan, AnyMemory::of(&AllocatorMemory))
            .expect("the host has the memory");
        // SAFETY: the arena was reserved by `plan`, whose links' tables are made of it once.
        let _tables = plan
            .transport()
            .links_from(&unsafe { session.laid(plan.head_bytes()) });
    }
}

/// Where the read steps each face's link itself, a link's actions and their two halves lie in the
/// face's row, written there at its placing and dropped with the parts that held its wire: the
/// link dialled again after the first is lost comes up in the same row, the lost link's actions
/// gone first. Turned red by a placing that finds the row's room still holding the lost link's (a
/// debug build asserts it), or a redial that never comes up.
#[test]
fn a_links_actions_lie_in_its_faces_row_across_a_redial() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            max_faces: 0,
            ..config
        }));
        sim.reads_until(&engine, "the first link", || engine.faces_up() == 1);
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
        let one = sim.config().with(|config| CoopConfig {
            max_faces: 0,
            ..config
        });
        let plan = one
            .plan(&SessionLimits::defaults())
            .expect("lays an arena out");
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
/// to apply, so it is passed over here; any other preset names a limit of the session. A limit
/// derived from others (a link's queue, from the batches) holds at least what the build's own
/// values of those give, so a session of the preset holds that least where the build states them
/// wider than the preset does, as the resolver derives the same limit for such a build.
pub(super) fn pico_preset_limits() -> SessionLimits {
    lowered(|limits| {
        for (id, value) in pico_preset() {
            let Some(entry) = SESSION_LIMITS.iter().find(|entry| entry.id() == id) else {
                assert!(
                    CAPACITY_LIMITS.contains(id),
                    "{id}: a preset names a limit of the session, or a capacity of the build"
                );
                continue;
            };
            let held = entry
                .domain()
                .integers()
                .map_or(value, |(least, _)| value.max(least));
            entry
                .select(limits, LimitValue::Integer(held))
                .expect("the session reads the limit from its snapshot")?;
        }
        Ok(())
    })
}

/// What the pico interface opens for a session that listens on nothing: the dial role's face and
/// no other, as zenoh-pico's client holds its one transport.
fn one_face_client() -> crate::tests::Stated {
    client_config().with(|config| CoopConfig {
        max_faces: 0,
        ..config
    })
}

/// The value the pico preset gives `id`, if it gives one.
fn preset_of(presets: &[(&str, usize)], id: &str) -> Option<usize> {
    presets
        .iter()
        .find(|(limit, _)| *limit == id)
        .map(|(_, value)| *value)
}

/// Limits of entity tables the pico preset states no value of, so a session of it holds the build's
/// value of each: zenoh-pico bounds its entities by no count.
const HELD_AT_THE_BUILDS: [&str; 3] = ["MAX_SUBSCRIPTIONS", "MAX_QUERYABLES", "MAX_PUBLISHERS"];

/// The value a session of the pico preset holds of `id`: the preset's where the generated Kconfig
/// states one, and the build's where it does not, as for every limit zenoh-pico bounds by no count.
/// The build's is its default or what the build was told, as a profile states its own.
fn pico_value(id: &str) -> usize {
    preset_of(&pico_preset(), id).unwrap_or_else(|| match id {
        "MAX_SUBSCRIPTIONS" => caps::MAX_SUBSCRIPTIONS,
        "MAX_QUERYABLES" => caps::MAX_QUERYABLES,
        "MAX_PUBLISHERS" => caps::MAX_PUBLISHERS,
        "MAX_QUERIERS" => caps::MAX_QUERIERS,
        "MAX_MATCHING_LISTENERS" => caps::MAX_MATCHING_LISTENERS,
        "MAX_DECLARED_KEYEXPRS" => caps::MAX_DECLARED_KEYEXPRS,
        "MAX_PENDING_QUERIES" => caps::MAX_PENDING_QUERIES,
        "KEY_ARENA_BYTES" => caps::KEY_ARENA_BYTES,
        "SESSION_MAX_REMOTE_DECLS" => caps::SESSION_MAX_REMOTE_DECLS,
        "SESSION_MAX_PEER_KEYEXPR_ALIASES" => caps::SESSION_MAX_PEER_KEYEXPR_ALIASES,
        "SESSION_MAX_INBOUND_SUB_INTERESTS" => caps::SESSION_MAX_INBOUND_SUB_INTERESTS,
        _ => panic!("{id}: name the build's value of it here"),
    })
}

/// A session at the pico preset's limits lends each table the preset sizes as many rows as the
/// preset states, every other table as many as the build's value, the tables that share a
/// limit's rows as many as their limits add up to, and an arena that is the sum of its rows'
/// spans and no larger than the build's: smaller where the open lends the rows of the faces the
/// build takes beside its dial role's, which the preset's client does not. The preset states the
/// bounds zenoh-pico has of its faces and links and none of the entity tables, which zenoh-pico
/// bounds by no count. Turned red by a preset of an entity table, or by a table the open lends
/// past the value its limit holds.
#[test]
fn the_pico_presets_arena_lends_the_presets_rows() {
    let presets = pico_preset();
    for id in ["MAX_FACES", "MAX_ACCEPT_PENDING"] {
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
    let plan = one_face_client()
        .plan(&limits)
        .expect("the preset is under the build");
    let built = client_config()
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    let preset = pico_value;
    let mut held = 0;
    for row in plan.rows() {
        // The key arena's row is one area of the limit's bytes, a pool's one area of the rows its
        // faces share, the watchers' one row of the spans of their
        // lists, and the session's table set one area of its tables, not a row of each. The udp ports' slots and their queue are a listening
        // session's, which the preset's client is not: it holds none whatever the limit.
        if row.basis() == "KEY_ARENA_BYTES"
            || row.basis() == "UDP_PORT_SLOTS"
            || row.basis() == "MAX_DECL_OBSERVERS"
            || row.part() == "session tables"
            || POOL_PARTS.contains(&row.part())
        {
            continue;
        }
        // A table of a limit the preset leaves at the build's value is as many rows as that value;
        // any other limit is counted where it has a preset.
        let value = preset_of(&presets, row.basis()).or_else(|| {
            HELD_AT_THE_BUILDS
                .contains(&row.basis())
                .then(|| pico_value(row.basis()))
        });
        if let Some(value) = value {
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
    let limits = SessionLimits::defaults();
    let tables = table_rows(&limits).expect("the build's own");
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
    let entities = entity_rows(&limits).expect("the build's own");
    assert_eq!(entities.filters(), Some(filters));
    assert_eq!(
        tables.pending_gets,
        if cfg!(feature = "query") {
            preset("MAX_PENDING_QUERIES")
        } else {
            0
        }
    );
    assert_eq!(key_bytes(&limits), Ok(preset("KEY_ARENA_BYTES")));
    let reserved = plan.reserved_bytes().expect("within the address space");
    assert_eq!(
        Some(reserved),
        plan.rows()
            .try_fold(0usize, |sum, row| sum.checked_add(row.span()?)),
        "the arena is the sum of its rows' spans"
    );
    // The region holds the rows the preset lowers at the build's bound, which a session's preset
    // does not lower: each row the arena still lends is no larger than the build's, and so is
    // the arena.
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
    use wz_capi_port::{LivelinessSink, WireKey};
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
                wz_capi_port::ListenerAsk::liveliness_subscriber(false, sink()),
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

/// The parts of an arena held once for each face: its table of pending gets, and the ends of their
/// legs and their callbacks.
#[cfg(all(feature = "listen", not(wz_link_pipeline)))]
const FACE_PARTS: [&str; 3] = ["pending gets", "ended legs", "leg callbacks"];

/// The parts of an arena held once for the session whose size follows its faces: the pools of what
/// the faces' peers write, each one area.
const POOL_PARTS: [&str; 3] = [
    "peer alias pool",
    "peer declaration pools",
    "peer interest pool",
];

/// The parts of an arena only a session that may open a stream lays out: the lines of the
/// links that owe answers.
#[cfg(all(feature = "listen", not(wz_link_pipeline)))]
const KEPT_PARTS: [&str; 1] = ["kept records"];

/// The parts of an arena held once for each link: its transmit ring.
#[cfg(all(feature = "listen", not(wz_link_pipeline)))]
const LINK_PARTS: [&str; 1] = ["link transmit slots"];

/// The parts of the pool of receive buffers the links share (`RX_POOL_BUFFERS`, at most one for
/// each link).
#[cfg(all(feature = "listen", not(wz_link_pipeline)))]
const RX_PARTS: [&str; 2] = ["link receive buffers", "link receive heads"];

/// The pico preset holds a session's faces to zenoh-pico's own bounds: ten peers on a listener
/// (`Z_LISTEN_MAX_CONNECTION_NB`) and one handshake at a time, and a client its one transport. A
/// client's arena lends one set of a face's tables and the buffers of one link; a peer's lends the
/// same rows, with a set and a link for each of the ten faces it admits and a link for its one
/// handshake, and its read a wait for each of those faces and for its port: every other row is the
/// client's, item for item, which is the sum
/// `docs/c-abi-no-heap-pools.md` (section 9.6) states. The links' buffers lie past the peer's pools and
/// beside the client's one face's row (`LaidPlan::pools_meet_links`), and are read apart from the
/// others. The peer listens, so a build without
/// `listen` refuses its faces.
#[cfg(all(feature = "listen", not(wz_link_pipeline)))]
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

    let client = one_face_client()
        .with(|config| CoopConfig {
            accept_pending: handshakes,
            ..config
        })
        .plan(&limits)
        .expect("the preset is under the build");
    let peer = client_config()
        .with(|config| CoopConfig {
            max_faces: faces,
            accept_pending: handshakes,
            ..config
        })
        .listen(vec!["tcp/127.0.0.1:0".to_owned()])
        .plan(&limits)
        .expect("the preset is under the build");

    // The gets pending on the session itself are held apart from every face's.
    let own = usize::from(cfg!(any(feature = "local-queryable", wz_own_snapshot)));
    assert_eq!(client.peers().tables, 1);
    assert_eq!(link_receive_buffers(&client), 1);
    assert_eq!(peer.peers().tables, faces);
    assert_eq!(link_places(&peer), faces + handshakes);
    // The pools the links share are the arena's.
    assert_eq!(
        row(&peer, "link transmit slots").count,
        faces + handshakes,
        "a transmit ring for each of the peer's links"
    );
    assert_eq!(
        row(&peer, "link receive buffers").count,
        pooled(caps::RX_POOL_BUFFERS, faces + handshakes),
        "a receive buffer for each of the peer's links"
    );

    // The pools hold the fewer of the session's limit, the build's, and what the faces could hold,
    // each at a peer's own bound: a client's one face what its tables held, and the peer's ten
    // what ten such faces hold: it listens and dials nothing, so its dial role's face holds none.
    let shared = |each: usize, session: &str, sets: usize| (each * sets).min(pico_value(session));
    for (plan, sets) in [(&client, 1), (&peer, faces)] {
        let pools = plan.peers().pools;
        assert_eq!(
            (pools.remote_decls, pools.aliases, pools.interests),
            (
                shared(
                    caps::MAX_REMOTE_DECLS.min(OWN_ROWS),
                    "SESSION_MAX_REMOTE_DECLS",
                    sets
                ),
                shared(
                    caps::MAX_PEER_KEYEXPR_ALIASES.min(OWN_ROWS),
                    "SESSION_MAX_PEER_KEYEXPR_ALIASES",
                    sets
                ),
                shared(
                    caps::MAX_INBOUND_SUB_INTERESTS.min(OWN_ROWS),
                    "SESSION_MAX_INBOUND_SUB_INTERESTS",
                    sets
                ),
            ),
            "the pools of a session of {sets} faces"
        );
    }

    // The peer listens on `tcp/` alone and binds no udp port, so neither lays out a port's row.
    assert!(
        peer.rows()
            .chain(client.rows())
            .all(|row| !PORT_PARTS.contains(&row.part())),
        "a session that binds no udp port lays out no row of one"
    );
    // The peer listens for streams, whose reader keeps Requests beside the links; the client's
    // links are datagrams alone.
    let kept = |row: &crate::arena::ArenaRow| KEPT_PARTS.contains(&row.part());
    assert_eq!(client.rows().filter(kept).count(), 0);
    let keeps = cfg!(wz_owes_answers);
    assert_eq!(
        peer.rows().filter(kept).count(),
        KEPT_PARTS.len() * usize::from(keeps)
    );
    let of_peer = || peer.rows().filter(|row| !kept(row));
    // Each lays a room beside its links' buffers where they are placed in a page.
    let beside = |row: &crate::arena::ArenaRow| row.part() == "places beside link buffers";
    let rooms = usize::from(crate::arena::ROWS_BESIDE && cfg!(wz_links_lent));
    assert_eq!(peer.rows().filter(beside).count(), rooms);
    assert_eq!(client.rows().filter(beside).count(), rooms);
    let buffers_last = |rows: Vec<crate::arena::ArenaRow>| {
        let (buffers, mut others): (Vec<_>, Vec<_>) = rows.into_iter().partition(|row| {
            beside(row) || RX_PARTS.contains(&row.part()) || LINK_PARTS.contains(&row.part())
        });
        others.extend(buffers);
        others
    };
    let (of_peer, of_client) = (
        buffers_last(of_peer().collect()),
        buffers_last(client.rows().collect()),
    );
    assert_eq!(of_peer.len(), of_client.len());
    for (theirs, ours) in of_peer.into_iter().zip(of_client) {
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
            theirs.entry_bytes,
            ours.entry_bytes,
            "{}: a face's and a link's items are the same size on either",
            theirs.part()
        );
        // The peer listens and dials nothing: no link and no face of the dial role's. Its links
        // have a receive buffer each of the pool they share, of which the client's one link takes one.
        let count = if RX_PARTS.contains(&theirs.part()) {
            pooled(caps::RX_POOL_BUFFERS, faces + handshakes)
        } else if LINK_PARTS.contains(&theirs.part()) {
            ours.count * (faces + handshakes)
        } else if theirs.part() == "reassembly buffers" {
            // The table holds what the links claim at once.
            assert_eq!(ours.count, chains_of(1));
            chains_of(faces + handshakes)
        } else if ["room places", "link rows"].contains(&theirs.part()) {
            // Its dial role's face holds a place all the same, first, beside the faces'.
            ours.count * (1 + faces)
        } else if theirs.part() == "read waits" {
            // The read waits on the link of each face the peer admits and on the one port it
            // listens on, beside the dial role's link and the session's wake the client's read
            // waits on too (`PlanShape::read_waits`).
            ours.count + faces + 1
        } else if theirs.part() == "unsent replies" {
            // A store for each set of face tables, none of them a group's.
            faces
        } else if theirs.part() == "link change seats" {
            // As many for each face as the client's one takes, neither joining a group.
            ours.count * faces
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
    // The preset lowers what the arena reserves by the rows of the links and the faces it lends.
    let at_the_build = client_config()
        .listen(vec!["tcp/127.0.0.1:0".to_owned()])
        .plan(&SessionLimits::defaults())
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

/// The rows of the arena a session reserves at its open, item by item, for a client and a peer at
/// the build's limits and at the pico preset's: what each row holds, the limit that counts it, how
/// many items, the bytes of one and of the row, and the reservation. What the measurement of a
/// package library's memory against zenoh-pico's is read row by row from.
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
        let client = one_face_client()
            .with(|config| CoopConfig {
                accept_pending: handshakes,
                ..config
            })
            .plan(&limits)
            .expect("a client's plan lays out");
        print(&format!("client at the {name}"), &client);
        let peer = client_config()
            .with(|config| CoopConfig {
                max_faces: faces,
                accept_pending: handshakes,
                ..config
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()])
            .plan(&limits)
            .expect("a peer's plan lays out");
        print(&format!("peer of {faces} faces at the {name}"), &peer);
    }
}

/// A plan with every row of the build, the links' cells, their gates', their actions', the faces'
/// rooms, the lookup's sockets where the build looks its node up and as many places of the ABI's
/// own as an ABI states at most among them, holds exactly
/// `ARENA_ROWS` rows, the records of the tables two: the groups' counts are the rows the
/// plan puts, in whichever build. A group
/// that puts a row it does not count, or counts one it does not put, turns this red. A build that
/// joins groups names one, since a config that names none plans no group receive table, and a build
/// that listens listens on a `udp/` endpoint, since a session with no port plans none of the
/// ports' rows, and a build that gossips opens a peer that does, since a client lays out none of
/// the gossip's rows. Each of
/// those rows but the ABI's own tables' names a part of its own, which a report finds it by: a part
/// named as another, or a table laid out under the part of its flags twice, turns this red too.
#[test]
fn a_plan_with_every_row_holds_exactly_arena_rows() {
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
        },
        is_shm: false,
        declarations: GroupDeclarations::Entities,
        slot: wz_session_core::link_restriction::LinkSlot::group(0),
        loopback: None,
    };
    let groups = usize::from(cfg!(feature = "group"));
    let place = core::alloc::Layout::new::<u64>();
    // Faces that share their pools where the build takes faces beside its dial role's.
    let listen = if cfg!(feature = "listen") {
        vec!["udp/127.0.0.1:0".to_owned()]
    } else {
        Vec::new()
    };
    let mut plan = client_config()
        .with(|config| CoopConfig {
            max_faces: BESIDE_DIAL,
            // A session that gossips, whose gossip takes rows of the arena where it is held in
            // rows (`wz_gossip_rows`).
            #[cfg(feature = "gossip")]
            whatami: wz_session_core::WhatAmI::Peer,
            #[cfg(feature = "gossip")]
            gossip: Some(crate::GossipAsk::of(
                wz_router_core::gossip::GossipPolicy::shipped(wz_session_core::WhatAmI::Peer),
            )),
            ..config
        })
        .joining(vec![join; groups])
        // A stream among its links, whose reader keeps Requests in a place of the arena.
        .dial(vec!["tcp/127.0.0.1:7447".to_owned()])
        .listen(listen)
        .plan(&SessionLimits::defaults())
        .expect("the build's limits lay an arena out");
    plan.holding_cells(64)
        .expect("the build's limits lay the cells out");
    plan.holding_rooms(64)
        .expect("the build's limits lay the rooms out");
    // A place past the links' transmit slots, which a look would take one of otherwise.
    #[cfg(feature = "lookup-walk")]
    plan.lay_lookup(
        core::alloc::Layout::from_size_align(plan.slot_bytes() + 1, 8).expect("a layout"),
    )
    .expect("the build's limits lay the lookup's sockets out");
    // One of them a table an entity's kind counts, whose record is a row of its own.
    let publishers = wz_session_core::session_tables::EntityKind::Publisher;
    let mut places = [wz_capi_port::PlaceRow::session(place); wz_capi_port::MOST_PLACE_ROWS];
    places[0] = wz_capi_port::PlaceRow::row_of(publishers, place);
    let kinds = wz_capi_port::KindRows::NONE.with(publishers, 1);
    // Another meets the caches' memory, whose room is a row too.
    #[cfg(feature = "advanced")]
    let kinds = {
        let kept = wz_session_core::session_tables::EntityKind::AdvancedPublisher;
        places[1] = wz_capi_port::PlaceRow::row_of(kept, place);
        places[2] = wz_capi_port::PlaceRow::session_cache(place);
        kinds.with(kept, 1).holding_cache(64)
    };
    plan.holding_places(&places, &kinds)
        .expect("the build's limits lay the ABI's tables out");
    plan.holding_runtime(64)
        .expect("the build's limits lay the runtime's span out");
    #[cfg(feature = "link-admission")]
    {
        plan.lay_admission(64);
        plan.lay_admission_rows(plan.links());
    }
    plan.lay_entropy(64);
    #[cfg(wz_leaders)]
    plan.lay_claims(plan.face_sets(), 64);
    #[cfg(feature = "group")]
    plan.lay_group_rows(64);
    #[cfg(feature = "listen")]
    plan.lay_port_rows(64);
    #[cfg(wz_face_spans)]
    plan.lay_face_rows(plan.face_sets(), 64);
    #[cfg(wz_rows_apart)]
    plan.lay_engine_rows(64);
    // Links over a program's transport, which keep their queues in a table of the arena.
    // Their one wake, a place of the arena too.
    #[cfg(feature = "app-transport")]
    plan.lay_links_wake(64);
    #[cfg(feature = "app-transport")]
    {
        let queue = wz_session_core::limit_binding::Quota::at_most(64);
        plan.lay_program_rows(wz_session_core::app_link_table::QueueRows::of(2, 1, queue));
    }
    #[cfg(wz_queues_parted)]
    plan.lay_first_queue();
    #[cfg(all(feature = "queryable", wz_rows_apart))]
    plan.lay_held_rows(64);
    #[cfg(wz_queues_parted)]
    plan.lay_further_queues();
    plan.settled()
        .expect("the build's limits lay the admission's and the faces' places out");
    let laid = plan.rows().count();
    assert_eq!(
        laid,
        crate::arena::ARENA_ROWS,
        "the rows laid out: {:?}",
        plan.rows().map(|row| row.part()).collect::<Vec<_>>()
    );
    // The ABI's tables are named by what counts them, which its rows may share.
    let own =
        |row: &crate::arena::ArenaRow| !matches!(row.name, crate::arena::ArenaPart::AbiPlaces(_));
    let abi_rows = wz_capi_port::MOST_PLACE_ROWS;
    assert_eq!(plan.rows().filter(|row| !own(row)).count(), abi_rows);
    let mut parts: Vec<&str> = plan
        .rows()
        .filter(|row| own(row))
        .map(|row| row.part())
        .collect();
    parts.sort_unstable();
    parts.dedup();
    assert_eq!(parts.len(), laid - abi_rows, "a part named twice");
}

/// A group's session queues no reply while another holder has its row's send place: a reply the
/// socket refuses is answered again by the walk that comes after (an Interest's answer owed in the
/// row's cells, a Final in its query's row), so the arena lays out the rows of the groups and no
/// span of replies beside them, however many groups the config names. What is laid for a group whose
/// place is held lies in a store of its place as a link's does. The CONTROL is the rows of
/// the groups, laid out for the groups the plan counts. Turned red by a plan that lays a span of
/// queued replies for the groups again, or no store for a group's place (`LaidPlan::reply_stores`).
#[cfg(feature = "group")]
#[test]
fn the_arena_lays_no_span_of_queued_replies_for_the_groups() {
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
        },
        is_shm: false,
        declarations: GroupDeclarations::Entities,
        slot: wz_session_core::link_restriction::LinkSlot::group(0),
        loopback: None,
    };
    // A session that takes its dialled link and no other, whatever groups it joins.
    let mut plan = dialer_client(1)
        .joining(vec![join(7447), join(7448)])
        .plan(&SessionLimits::defaults())
        .expect("the build's limits lay an arena out");
    plan.lay_group_rows(64);
    let alone = dialer_client(1)
        .plan(&SessionLimits::defaults())
        .expect("the build's limits lay an arena out");
    // The groups the plan counts of the two named: one where the session's transport is one.
    let groups = crate::arena::group_rows(2);
    assert_eq!(
        plan.rows()
            .find(|row| row.part() == "group rows")
            .and_then(|row| row.bytes()),
        Some(groups * 64),
        "CONTROL: the groups' rows are laid out"
    );
    // What the groups add is their rows, their buffers and their slots, and no part beside them.
    let own = [
        "group rows",
        "link group receive buffers",
        "link group transmit slots",
    ];
    for row in plan.rows() {
        assert!(
            own.contains(&row.part()) || alone.rows().any(|other| other.name == row.name),
            "{} is laid out for the groups",
            row.part()
        );
    }
    // A store for each group's place beside those of the links'.
    let stores = |plan: &crate::arena::ArenaPlan, beside: usize| {
        let rows = plan.rows().filter(|row| row.part() == "unsent replies");
        rows.map(|row| row.count + beside).collect::<Vec<_>>()
    };
    assert_eq!(stores(&plan, 0), stores(&alone, groups), "one a group");
}

/// A session's plan lends the queue of its faces' changes the seats its own faces and groups may
/// fill, two for each cell: a session that joins no group none for a group's members, whatever the
/// build admits. The CONTROL is a session that joins one, whose members' cells are counted. Turned
/// red by seats counted of the build's bounds, or by a group's members left out of them.
#[cfg(feature = "connectivity")]
#[test]
fn a_session_is_lent_seats_for_its_own_faces_and_groups() {
    use crate::engine::told::face_seats;
    let seats = |plan: &ArenaPlan| {
        plan.rows()
            .find(|row| row.part() == "link change seats")
            .map(|row| row.count)
    };
    let alone = dialer_client(1)
        .plan(&SessionLimits::BUILD)
        .expect("the build's limits lay an arena out");
    assert_eq!(seats(&alone), Some(face_seats(alone.face_sets(), 0)));
    #[cfg(feature = "group")]
    {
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
            },
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: wz_session_core::link_restriction::LinkSlot::group(0),
            loopback: None,
        };
        let joined = dialer_client(1)
            .joining(vec![join])
            .plan(&SessionLimits::BUILD)
            .expect("the build's limits lay an arena out");
        // The rows the build fixes: a table that grows rows past them asks room for each itself.
        let members = 2 * crate::arena::GROUP_MEMBERS;
        assert_eq!(
            seats(&joined),
            Some(face_seats(joined.face_sets(), 0) + members),
            "CONTROL: each member's row holds an arrival and a departure"
        );
    }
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

    /// Nothing reserved, so nothing to give back.
    fn never_taken(&self) {
        assert_eq!(self.reserves.load(Ordering::SeqCst), 0, "no block reserved");
        assert_eq!(
            self.releases.load(Ordering::SeqCst),
            0,
            "nothing given back"
        );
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

/// An open whose endpoint's text is longer than a row is refused before it takes anything: the
/// texts are judged before the open's frame and counted against their rows before the image is
/// taken (`OpenEndpoints::judge`, `OpenEndpoints::admit`), so
/// the refusal has nothing to give back. A refusal after the lend letting go of what it was lent
/// once is the udp ports' book's (`an_open_refused_at_its_ports_book_gives_its_arena_back_once`).
/// Turned red by the texts judged after the take, whose refusal then reserves a block.
#[test]
fn an_open_refused_for_a_texts_row_takes_nothing() {
    use crate::arena::{OpenStorage, PlanFrom};
    use crate::{EndpointAt, EndpointRefusal, Refusal};

    let long = format!("tcp/127.0.0.1:{}", "7".repeat(caps::MAX_LOCATOR_LEN));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let recorded = Recorded::leaked();
        let refused = sim
            .try_open_made_in(
                sim.entropy(),
                client_config().dial(vec![long.clone()]),
                SessionPolicy::defaults(),
                OpenStorage {
                    memory: AnyMemory::of(recorded),
                    plan: PlanFrom::config(),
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
        recorded.never_taken();
    });
}

/// A session opened whole and let go of lets go of its state by the one body a refused open lets
/// go of its lend by (`open::let_go_state`): its tables, then the arena, given back once and every
/// byte of it, and nothing before the session is let go of. Turned red by a session's drop that
/// passes over its state (its cell drops none of it), keeps the arena past it, or gives it back
/// twice.
#[test]
fn a_session_let_go_of_whole_gives_its_arena_back_once() {
    use crate::arena::{OpenStorage, PlanFrom};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let recorded = Recorded::leaked();
        let engine = sim
            .try_open_made_in(
                sim.entropy(),
                sim.config(),
                SessionPolicy::defaults(),
                OpenStorage {
                    memory: AnyMemory::of(recorded),
                    plan: PlanFrom::config(),
                },
            )
            .expect("the session opens");
        assert_eq!(
            recorded.releases.load(Ordering::SeqCst),
            0,
            "CONTROL: an open session holds its block"
        );
        drop(engine);
        recorded.given_back_once();
    });
}

/// An open refused at its drawn zid (a source that gives nothing, for a config that states no zid)
/// is refused before its image is taken: the zid reads nothing of the image, so no block is
/// reserved and none given back. Turned red by a zid drawn after the image is taken.
#[test]
fn an_open_refused_at_its_drawn_zid_takes_no_memory() {
    use crate::arena::{OpenStorage, PlanFrom};
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
    use wz_session_core::policy::ZidDerivation;

    struct Dry;
    impl EntropySource for Dry {
        fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            Err(EntropyUnavailable)
        }
    }

    impl wz_session_core::entropy::EntropyHolding for Dry {}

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
                client_config().asking(|asks| crate::OpenAsks { zid: None, ..asks }),
                policy,
                OpenStorage {
                    memory: AnyMemory::of(recorded),
                    plan: PlanFrom::config(),
                },
            )
            .err();
        assert_eq!(refused, Some(OpenError::EntropyUnavailable));
        recorded.never_taken();
    });
}

/// The zid is the first of the open's refusals of what it is handed, as zenoh-pico's `z_open`
/// checks its zid before it allocates its session or reads a locator
/// (`vendor/zenoh-pico/src/api/api.c` @ `_z_id_t zid = _z_session_get_zid(cfg);`): a source that
/// gives nothing, for a config that states no zid, is refused as such over a memory that holds
/// nothing and a text longer than a row. Turned red by the zid drawn after the image is taken or
/// after the texts are written.
#[test]
fn an_open_refuses_its_zid_before_its_memory_and_its_texts() {
    use crate::arena::{OpenStorage, PlanFrom};
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
    use wz_session_core::policy::ZidDerivation;

    struct Dry;
    impl EntropySource for Dry {
        fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            Err(EntropyUnavailable)
        }
    }

    impl wz_session_core::entropy::EntropyHolding for Dry {}

    /// A memory that holds nothing: every reserve refused.
    struct NoRoom;
    impl ArenaMemory for NoRoom {
        fn reserve(&self, _layout: core::alloc::Layout) -> Option<core::ptr::NonNull<u8>> {
            None
        }

        unsafe fn release(&self, _base: core::ptr::NonNull<u8>, _layout: core::alloc::Layout) {
            unreachable!("a memory that reserves nothing is given nothing back")
        }
    }
    static NO_ROOM: NoRoom = NoRoom;

    let long = format!("tcp/127.0.0.1:{}", "7".repeat(caps::MAX_LOCATOR_LEN));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut policy = SessionPolicy::defaults();
        policy
            .select_zid_derivation(ZidDerivation::Random)
            .expect("a host build allows every value of the zid derivation");
        let open = |memory: AnyMemory| {
            sim.try_open_made_in(
                Dry,
                client_config()
                    .asking(|asks| crate::OpenAsks { zid: None, ..asks })
                    .dial(vec![long.clone()]),
                policy,
                OpenStorage {
                    memory,
                    plan: PlanFrom::config(),
                },
            )
            .err()
        };
        assert_eq!(
            open(AnyMemory::of(&NO_ROOM)),
            Some(OpenError::EntropyUnavailable)
        );
        let recorded = Recorded::leaked();
        assert_eq!(
            open(AnyMemory::of(recorded)),
            Some(OpenError::EntropyUnavailable)
        );
        recorded.never_taken();
    });
}

/// An open refused at its last refusal, the heap's book of its udp ports (links whose book the heap
/// refuses), once its lend made its runtime, reserved its places and lent its links their records,
/// lets go of what it was lent once: the runtime and the places, then the tables, then the arena,
/// given back once and every byte of it. The book is made before any part is written where the
/// engine is kept. Turned red by a refusal there that leaves the lend held (its arena kept), lets
/// go of it twice, or keeps the runtime that holds a count of the arena's memory.
#[cfg(feature = "udp-listen")]
#[test]
fn an_open_refused_at_its_ports_book_gives_its_arena_back_once() {
    use super::sim::SimLinks;
    use crate::arena::{OpenStorage, PlanFrom};
    use crate::engine::heap_refused;
    use crate::{LinkCount, OpenKeyIds};
    use wz_runtime_coop::link_cells::CountKind;
    use wz_runtime_coop::session_drive::{BodyPlace, Locator, SessionLinks};
    use wz_session_core::transport_refusal::LinkOpenError;

    /// The bytes the heap refuses the ports' book.
    const BOOK_BYTES: usize = 64;

    /// The world's links, whose book of udp ports the heap refuses.
    struct BookRefused(SimLinks);

    impl crate::LinksEntropy for BookRefused {
        type Source = <SimLinks as crate::LinksEntropy>::Source;
    }

    impl SessionLinks<LinkCount> for BookRefused {
        type Body = <SimLinks as SessionLinks<LinkCount>>::Body;

        type Pump = <SimLinks as SessionLinks<LinkCount>>::Pump;

        type Dial = <SimLinks as SessionLinks<LinkCount>>::Dial;

        type Group = <SimLinks as SessionLinks<LinkCount>>::Group;

        type Listener = <SimLinks as SessionLinks<LinkCount>>::Listener;

        wz_runtime_coop::with_heap_link_seams! {
            type Waits = <SimLinks as SessionLinks<LinkCount>>::Waits;

        fn groups_apart(&self) -> wz_runtime_coop::group_transport::GroupsApart {
            self.0.groups_apart()
        }

            fn waits(&self) -> Self::Waits {
                self.0.waits()
            }
        }

        fn open_acceptor_in(
            &self,
            port: u16,
            place: &mut dyn BodyPlace<Self::Body>,
        ) -> Result<(), LinkOpenError> {
            self.0.open_acceptor_in(port, place)
        }

        fn open_initiator_in(
            &self,
            to: Locator,
            place: &mut dyn BodyPlace<Self::Body>,
        ) -> Result<(), LinkOpenError> {
            self.0.open_initiator_in(to, place)
        }

        // The plan lays the links' cells out by the world's links, as an open over them does.
        const LINK_CELL_BYTES: usize = <SimLinks as SessionLinks<LinkCount>>::LINK_CELL_BYTES;

        const LINKS_TAKE_CELLS: bool = <SimLinks as SessionLinks<LinkCount>>::LINKS_TAKE_CELLS;

        fn link_cell_bytes(&self) -> usize {
            self.0.link_cell_bytes()
        }

        fn lend_ports(
            &mut self,
            _ports: wz_runtime_coop::udp_link::LentPorts<<LinkCount as CountKind>::Flag>,
        ) -> Result<(), usize> {
            Err(BOOK_BYTES)
        }
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let recorded = Recorded::leaked();
        let refused = crate::Session::<_, _>::open_made_in(
            BookRefused(sim.links()),
            sim.clock(),
            sim.entropy(),
            client_config()
                .with(|config| CoopConfig {
                    max_faces: 2,
                    ..config
                })
                .listen(vec!["udp/127.0.0.1:0".to_owned()]),
            SessionPolicy::defaults(),
            OpenKeyIds::none(),
            OpenStorage {
                memory: AnyMemory::of(recorded),
                plan: PlanFrom::config(),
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
        ..PlanShape::dial_only(0, 1024, &SessionPolicy::defaults())
    };
    const CLIENT_PLAN: Result<ArenaPlan, ArenaRefused> =
        ArenaPlan::planned(CLIENT.datagrams_only(), &SessionLimits::BUILD);
    // The client names no endpoint of a stream, so its shape is of datagrams alone.
    assert_eq!(client_config().shape(), CLIENT.datagrams_only());
    let at_open = client_config().plan(&SessionLimits::defaults());
    assert!(
        at_open.is_ok(),
        "CONTROL: the build lays its own client out"
    );
    assert_eq!(CLIENT_PLAN, at_open);

    const DIALER: PlanShape =
        PlanShape::dial_only(caps::MAX_STATIC_CONNECT, 1024, &SessionPolicy::defaults());
    const DIALER_PLAN: Result<ArenaPlan, ArenaRefused> =
        ArenaPlan::planned(DIALER.datagrams_only(), &SessionLimits::BUILD);
    let dialer = client_config()
        .with(|config| CoopConfig {
            max_faces: 0,
            accept_pending: 0,
            ..config
        })
        .under(SessionLimits::BUILD)
        .dial(vec![
            String::from("udp/127.0.0.1:7447");
            caps::MAX_STATIC_CONNECT
        ]);
    assert_eq!(dialer.shape(), DIALER.datagrams_only());
    let at_open = dialer.plan(&SessionLimits::BUILD);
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
/// endpoints as the build admits, each a datagram link's, and advertises a batch of 1024 bytes, as
/// a build of fixed limits lays them out when it is compiled.
const fn dialer_shape() -> crate::arena::PlanShape {
    crate::arena::PlanShape::dial_only(caps::MAX_STATIC_CONNECT, 1024, &SessionPolicy::defaults())
        .datagrams_only()
}

/// The region of [`dialer_shape`] under the build's limits with the places `held`.
fn dialer_region(held: crate::arena::HeldPlaces) -> crate::arena::ShapeRegion {
    SimEngine::open_region_over::<SimLinks>(dialer_shape(), &SessionLimits::BUILD, held)
        .expect("the engine's places lay out")
}

/// A set of the one region of `shape` under `limits`, kept for as long as an open may read it.
fn region_alone(
    shape: crate::arena::PlanShape,
    limits: SessionLimits,
) -> &'static crate::arena::OpenRegions {
    let set = SimEngine::open_regions(limits, [Ok(shape)], crate::arena::HeldPlaces::NONE);
    assert_eq!(set.refused(), None, "the engine's places lay out");
    Box::leak(Box::new(set))
}

/// A client of [`dialer_shape`]' shape and limits that dials `dials` endpoints.
pub(super) fn dialer_client(dials: usize) -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            max_faces: 0,
            ..config
        })
        .under(SessionLimits::BUILD)
        .dial(vec![String::from("udp/127.0.0.1:7447"); dials])
}

/// The build's limits with one limit moved off its value: limits another plan is laid out for.
#[cfg(feature = "runtime-plan")]
fn other_than_build() -> SessionLimits {
    other_than(SessionLimits::BUILD)
}

/// `limits` with the subscribers' limit moved off its value and every other limit left as it was:
/// limits an open by the rows lays another plan out for, which still admit the faces a config under
/// `limits` states.
#[cfg(feature = "runtime-plan")]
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

/// `plan` in the form a region keeps it and an open by the region reads it where it lies
/// (`arena::OpenRows`): where the open lays its plans out, one that lists no row.
fn as_an_open_reads(plan: ArenaPlan) -> crate::arena::OpenPlan {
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

/// A region states the handles a session of its shape holds at once, as the open by its config's rows
/// counts them, whether the config dials as many endpoints as the region holds rows for or fewer: a
/// dial role holds one link. Turned red by a region that keeps another count than its shape's
/// (`PlanShape::handles`), by which an open's waits would keep too few.
#[test]
fn a_region_states_the_handles_of_its_shape() {
    use crate::arena::HeldPlaces;

    let region_of = |config: &super::Stated| {
        SimEngine::open_region_over::<SimLinks>(config.shape(), &config.limits, HeldPlaces::NONE)
            .expect("the config lays a region out")
            .handles()
    };
    let most = dialer_client(caps::MAX_STATIC_CONNECT);
    assert_eq!(region_of(&dialer_client(1)), 1, "the dial role's one link");
    assert_eq!(region_of(&most), 1);
    #[cfg(feature = "listen")]
    {
        let listener = dialer_client(1)
            .with(|config| CoopConfig {
                max_faces: 1,
                accept_pending: 1,
                ..config
            })
            .listen(vec![String::from("tcp/127.0.0.1:7447")]);
        assert_eq!(
            region_of(&listener),
            4,
            "the dialled link, the face beside it, a handshake and the port"
        );
    }
}

/// The places the engine lays out beside the session's tables in these tests: the lookup's sockets
/// where the build looks its node up, and none otherwise.
fn engine_places() -> crate::arena::HeldPlaces {
    #[cfg(feature = "lookup-walk")]
    let held = crate::arena::HeldPlaces::NONE
        .with_lookup(core::alloc::Layout::from_size_align(40, 8).expect("a layout"));
    #[cfg(not(feature = "lookup-walk"))]
    let held = crate::arena::HeldPlaces::NONE;
    held
}

/// A region laid out with the engine's places holds every row an open over a config of its shape
/// lays out at the open, the links' cells, the rooms, the ABI's places, the runtime's span and the
/// engine's place after the tables included, so an open by it takes the plan whole and lays out
/// no row. Turned red by a region that leaves a place out (`ShapeRegion::laid` laying none) or
/// sizes one by anything but the engine's types and the ABI's constants.
#[test]
fn a_region_with_the_engines_places_holds_every_row_an_open_lays_out() {
    let held = engine_places();
    let config = dialer_client(caps::MAX_STATIC_CONNECT);
    let region = dialer_region(held);
    let at_open = plan_over::<SimLinks, SetClock>(&config).expect("the build lays a client out");
    // The tables of the region's own shape, a client of datagrams alone: a shape that may open a
    // stream lays out the Requests its reader keeps too, which the region holds none of.
    let tables = ArenaPlan::planned(
        crate::arena::PlanShape::dial_only(
            caps::MAX_STATIC_CONNECT,
            1024,
            &SessionPolicy::defaults(),
        )
        .datagrams_only(),
        &SessionLimits::BUILD,
    )
    .expect("the build lays a client out");
    assert!(
        region.reserved_bytes() > tables.reserved_bytes(),
        "CONTROL: the engine's places take bytes past the tables"
    );
    assert_eq!(region.plan(), &*as_an_open_reads(at_open.clone()));
    assert_eq!(region.reserved_bytes(), at_open.reserved_bytes());
}

/// The span an open makes its runtime in untested (`RuntimeTables::laid_runtime`) is laid out by
/// its plan, one row of the bytes the runtime of the session's tables is placed in, whether the
/// open takes a region laid out when the build was compiled or walks its config: the plan is the
/// one proof the span holds the runtime; the region lays it where the walk does
/// (`a_region_with_the_engines_places_holds_every_row_an_open_lays_out`). Turned red by a plan that lays no span for the runtime
/// (`lay_out_open` not laying `holds.runtime`), or one of other bytes than its layout's.
#[test]
fn an_open_plan_lays_out_the_runtimes_span_of_its_layouts_bytes() {
    use crate::arena::ArenaPart;
    let bytes = crate::engine::RuntimeTables
        .placed_bytes::<SetClock>()
        .expect("the runtime of the session's tables has a layout");
    let runtime_rows = |plan: &ArenaPlan| {
        plan.rows()
            .filter(|row| row.name == ArenaPart::RuntimeState)
            .map(|row| (row.count, row.entry_bytes))
            .collect::<Vec<_>>()
    };
    let config = dialer_client(caps::MAX_STATIC_CONNECT);
    let walked = plan_over::<SimLinks, SetClock>(&config).expect("the build lays a client out");
    assert_eq!(runtime_rows(&walked), [(1, bytes)], "the walk's span, once");
    assert_eq!(SimEngine::RUNTIME_BYTES, bytes, "what the open reads");
}

/// The tables the engine's types alone size lie first in the arena of every session, after the
/// records of the transport's tables: the faces' rooms, then the runtime's span, then the ABI's
/// places, each where the engine's constants say,
/// whatever the config dials or the limits are: the open makes each at its constant and reads no
/// offset of the plan. Turned red by a row laid out before or between them (`lay_out_open`), or by
/// a constant of another size than its row's.
#[test]
fn the_tables_the_engines_types_size_lie_first_where_its_constants_say() {
    use crate::arena::ArenaPart;
    use wz_session_core::bounded::At;
    let lowered = lowered(|l| l.select_max_subscriptions(Quota::at_most(2)));
    for (dials, limits) in [(1, SessionLimits::defaults()), (2, lowered)] {
        let config = dialer_client(dials).under(limits);
        let plan = plan_over::<SimLinks, SetClock>(&config).expect("the build lays a client out");
        let mut at = At::START;
        let laid: Vec<_> = plan
            .rows()
            .map(|row| {
                let here = at;
                at = at.past(row.count * row.entry_bytes);
                (row.name, here)
            })
            .collect();
        assert_eq!(laid[0], (ArenaPart::TableRecords, At::START));
        assert_eq!(laid[1], (ArenaPart::LinkRooms, crate::arena::ROOMS_AT));
        assert_eq!(laid[2], (ArenaPart::RuntimeState, SimEngine::RUNTIME_AT));
        // This ABI keeps no place, so the rows its places' records would lie before start where
        // they would, and its places would be the body's first.
        assert_eq!(laid[3].1, SimEngine::ABI_PLACES_AT.record);
        assert_eq!(SimEngine::ABI_PLACES_AT.cells, At::BODY);
    }
}

/// For a config of each shape a region is laid out for, under the region's limits, the walk an
/// open by the config runs (`PlanFrom::Config`) lays out the region's plan, its sums, its layers'
/// rows and its places, byte for byte, and refuses a config the region's making refuses under the
/// same refusal: a build that reads limits opens every session by the walk (`NoRegions`), one
/// that reads none by its regions, and one config is one arena either way. Turned red by a region
/// or a walk that lays a row, a cell or a place the other does not, or reads a number of the
/// config the other reads apart.
#[test]
fn the_walk_of_a_config_lays_out_the_region_of_its_shape() {
    use crate::arena::{admitted_faces, admitted_handshakes};

    let held = engine_places();
    let listener = |dials: usize, listen: &str| {
        client_config()
            .with(|config| CoopConfig {
                max_faces: admitted_faces(&SessionLimits::BUILD).expect("the build admits faces"),
                accept_pending: admitted_handshakes(&SessionLimits::BUILD)
                    .expect("the build admits handshakes"),
                ..config
            })
            .under(SessionLimits::BUILD)
            .dial(vec![String::from("tcp/127.0.0.1:7448"); dials])
            .listen(vec![String::from(listen)])
    };
    let mut configs = vec![
        dialer_client(1),
        dialer_client(caps::MAX_STATIC_CONNECT),
        listener(0, "tcp/127.0.0.1:7447"),
        listener(1, "tcp/127.0.0.1:7447"),
    ];
    #[cfg(feature = "udp-listen")]
    configs.extend([
        listener(0, "udp/127.0.0.1:7447"),
        listener(1, "udp/127.0.0.1:7447"),
    ]);
    let over = listener(0, "tcp/127.0.0.1:7447").with(|config| CoopConfig {
        max_faces: usize::MAX,
        ..config
    });
    assert!(
        plan_over::<SimLinks, SetClock>(&over).is_err(),
        "CONTROL: the walk refuses a config past the build's faces"
    );
    configs.push(over);
    for config in &configs {
        let region = SimEngine::open_region_over::<SimLinks>(config.shape(), &config.limits, held);
        let walked = plan_over::<SimLinks, SetClock>(config);
        match (region, walked) {
            (Ok(region), Ok(walked)) => {
                assert_eq!(region.reserved_bytes(), walked.reserved_bytes());
                assert_eq!(region.plan(), &*as_an_open_reads(walked));
            }
            (Err(by_region), Err(by_walk)) => assert_eq!(by_region, by_walk),
            (region, walked) => panic!(
                "the region {:?} and the walk {:?} answer apart",
                region.map(|region| region.reserved_bytes()),
                walked.map(|walked| walked.reserved_bytes())
            ),
        }
    }
}

/// A place of the lookup's sockets that asks for more alignment than a span of the arena starts on
/// refuses the region when it is laid out, as it refuses an open over a config, and leaves no
/// region to open by. Turned red by a region laid out past the refusal of its places.
#[cfg(feature = "lookup-walk")]
#[test]
fn a_region_whose_places_the_arena_cannot_hold_is_refused() {
    use crate::arena::HeldPlaces;
    use wz_session_core::bounded::ARENA_ALIGN;

    let over = core::alloc::Layout::from_size_align(8, ARENA_ALIGN * 2).expect("a layout");
    let looking = |held| {
        SimEngine::open_region_over::<SimLinks>(
            dialer_shape().looking_up(),
            &SessionLimits::BUILD,
            held,
        )
    };
    assert_eq!(
        looking(HeldPlaces::NONE.with_lookup(over)).err(),
        Some(ArenaRefused::TooLarge)
    );
    assert!(
        looking(HeldPlaces::NONE).is_ok(),
        "CONTROL: the region of no place of the lookup's lays out"
    );
}

/// An open whose rows come from a region reserves the arena an open of the same config lays out
/// from the config, and a config that lists more endpoints than the region holds rows for is
/// refused by the two numbers before anything is dialled. Turned red by an open that reads the
/// region apart from the config, or that dials an endpoint it has no row for.
#[test]
fn an_open_by_a_region_reserves_the_plan_its_config_lays_out_and_no_other() {
    use crate::arena::{OpenRegions, OpenStorage, PlanFrom};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let open_by = |config: crate::tests::Stated, regions: &'static OpenRegions| {
            sim.try_open_made_in(
                sim.entropy(),
                config,
                SessionPolicy::defaults(),
                OpenStorage {
                    memory: AnyMemory::of(&AllocatorMemory),
                    plan: PlanFrom::Regions { regions, at: 0 },
                },
            )
        };
        let own = region_alone(sim.config().shape(), sim.config().limits);
        let engine = open_by(sim.config(), own).expect("the session opens");
        let plan = sim_plan(&sim.config()).expect("the build's limits lay an arena out");
        assert_eq!(Some(engine.arena_bytes()), plan.reserved_bytes());
        let asked = caps::MAX_STATIC_CONNECT + 1;
        let refused = open_by(
            dialer_client(0)
                .with(|config| CoopConfig {
                    open_timeout_ms: 300,
                    ..config
                })
                .dial(vec![format!("udp/{NOBODY_AT}"); asked]),
            region_alone(dialer_shape(), SessionLimits::BUILD),
        )
        .err();
        assert_eq!(
            refused,
            Some(OpenError::Arena(ArenaRefused::Limit {
                limit: ArenaLimit::MaxStaticConnect,
                why: UnlentRows::OverCeiling {
                    value: asked,
                    ceiling: caps::MAX_STATIC_CONNECT,
                },
            }))
        );
        assert_eq!(
            sim.addressed_to(NOBODY_AT),
            0,
            "a refused open dials nothing"
        );
    });
}

/// The memory a test's opens reserve from, recording the size of the last block asked for and how
/// many are held.
#[derive(Default)]
struct LastBlock {
    size: std::sync::atomic::AtomicUsize,
    held: std::sync::atomic::AtomicUsize,
}

impl ArenaMemory for LastBlock {
    fn reserve(&self, layout: core::alloc::Layout) -> Option<core::ptr::NonNull<u8>> {
        let base = AllocatorMemory.reserve(layout)?;
        self.size.store(layout.size(), Ordering::SeqCst);
        self.held.fetch_add(1, Ordering::SeqCst);
        Some(base)
    }

    unsafe fn release(&self, base: core::ptr::NonNull<u8>, layout: core::alloc::Layout) {
        self.held.fetch_sub(1, Ordering::SeqCst);
        // SAFETY: the caller's contract: the allocator gave `base` for `layout`, given back once.
        unsafe { AllocatorMemory.release(base, layout) }
    }
}

/// The block an open by a region asks its memory for is the one the engine says it takes for that
/// region (`Session::image_block_layout`), which a build that lays its images out in its static
/// storage sizes each block by, and it follows the keys' limit, which no plan counts. Turned red by a
/// layout that leaves out the image's head, the rows beside its state, the region's arena or the
/// keys' blocks, or pads them otherwise than the take does.
#[test]
fn an_open_by_a_region_asks_the_block_the_engine_sizes_for_it() {
    use crate::arena::{HeldPlaces, OpenRegions, OpenStorage, PlanFrom};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let own: &'static OpenRegions = Box::leak(Box::new(SimEngine::open_regions(
            sim.config().limits,
            [Ok(sim.config().shape())],
            HeldPlaces::NONE,
        )));
        let region = own.regions()[0]
            .as_ref()
            .expect("the build's limits lay a region out");
        let memory: &'static LastBlock = Box::leak(Box::default());
        let engine = sim
            .try_open_made_in(
                sim.entropy(),
                sim.config(),
                SessionPolicy::defaults(),
                OpenStorage {
                    memory: AnyMemory::of(memory),
                    plan: PlanFrom::Regions {
                        regions: own,
                        at: 0,
                    },
                },
            )
            .expect("the session opens by its region");
        assert_eq!(memory.held.load(Ordering::SeqCst), 1, "one block");
        let limits = sim.config().limits;
        let sized = |limits: &SessionLimits| {
            SimEngine::image_block_layout(region, limits)
                .expect("the block lies in memory")
                .size()
        };
        assert_eq!(sized(&limits), memory.size.load(Ordering::SeqCst));
        let fewer = super::entity_tables::lowered(|l| l.select_key_arena_bytes(512));
        let keys = limits.key_arena_bytes().next_multiple_of(16) - 512;
        assert!(keys > 0, "CONTROL: the limit is lower");
        assert_eq!(sized(&limits) - sized(&fewer), keys);
        drop(engine);
    });
}

/// A session opens over blocks of static storage (`StaticBlocks`), which give their blocks zero,
/// and its close gives its block back zero, so the next open takes the same block and opens as the
/// first did; with its one block held, another open is refused for want of memory. Turned red by
/// a release that leaves the block held or written, so the second open is refused or lends a table
/// over a used block, or by a block given to two sessions.
#[test]
fn a_session_opens_again_over_the_static_block_its_close_gave_back() {
    use crate::arena::{HeldPlaces, OpenRegions, OpenStorage, PlanFrom, StaticBlocks};

    // Where the application's rows lie beside one another over the system's pages, a block holds the
    // places of the build's bounds, the keys' the most of them, whatever the session states.
    static BLOCKS: StaticBlocks<1, { 1 << 23 }> = StaticBlocks::new();
    // The dial role's one face, an image's room for keys and for those its peer names by id, and the
    // declarations of a peer a build of such blocks lays rows out for: a block an image holds is
    // sized by the sessions it opens, and what a host reserves in addresses is no session's here.
    let limits = super::entity_tables::lowered(|l| {
        l.select_max_peer_keyexpr_aliases(Quota::at_most(16))?;
        l.select_max_remote_decls(Quota::at_most(caps::INLINE_REMOTE_DECLS))?;
        l.select_max_inbound_sub_interests(Quota::at_most(caps::INLINE_SUB_INTERESTS))?;
        l.select_key_arena_bytes(wz_session_core::key_arena::KeySpace::near_bytes(
            caps::KEY_ARENA_BYTES,
        ))
    });
    let one_face = |sim: &Sim| {
        sim.config().under(limits).with(|config| CoopConfig {
            max_faces: 0,
            accept_pending: 0,
            ..config
        })
    };
    // A world of its own for each open, so the second session meets a stand-in that never knew
    // the first; the block is the one thing the two share.
    for seed in [1, 2] {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let own: &'static OpenRegions = Box::leak(Box::new(SimEngine::open_regions(
            limits,
            [Ok(one_face(&sim).shape())],
            HeldPlaces::NONE,
        )));
        let open = || {
            sim.try_open_made_in(
                sim.entropy(),
                one_face(&sim),
                SessionPolicy::defaults(),
                OpenStorage {
                    memory: AnyMemory::of(&BLOCKS),
                    plan: PlanFrom::Regions {
                        regions: own,
                        at: 0,
                    },
                },
            )
        };
        let session = open().expect("the session opens over the static block");
        assert!(
            matches!(
                open().err(),
                Some(OpenError::Arena(ArenaRefused::NoMemory { .. }))
            ),
            "the one block is held"
        );
        drop(session);
    }
}

/// A set of regions answers the region at the place asked, whether its type states their number (an
/// array, as a build's set is) or not (a slice): a place whose shape the build could not lay out
/// refuses under that refusal, and a place past the set as of a shape the build holds none of.
/// Turned red by a set that answers another place's region or refusal, or by a form that answers by
/// another rule than the other.
#[test]
fn a_set_of_regions_answers_the_region_at_the_place_asked() {
    use crate::arena::{HeldPlaces, OpenRegions, PlanShape, RegionSet};

    let client =
        |batch| PlanShape::dial_only(caps::MAX_STATIC_CONNECT, batch, &SessionPolicy::defaults());
    let alone = |batch| {
        SimEngine::open_region_over::<SimLinks>(
            client(batch),
            &SessionLimits::BUILD,
            HeldPlaces::NONE,
        )
        .expect("the build lays a client out")
    };
    let sized = SimEngine::open_regions(
        SessionLimits::BUILD,
        [
            Err(ArenaRefused::TooLarge),
            Ok(client(1024)),
            Ok(client(512)),
        ],
        HeldPlaces::NONE,
    );
    assert_eq!(sized.refused(), Some(ArenaRefused::TooLarge));
    let unsized_set: &OpenRegions = &sized;
    let (wide, narrow) = (alone(1024), alone(512));
    let none_there = ArenaRefused::Limit {
        limit: ArenaLimit::ShapeDiffersFromBuild,
        why: UnlentRows::NoCeiling,
    };
    for (at, expected) in [
        (0, Err(ArenaRefused::TooLarge)),
        (1, Ok(&wide)),
        (2, Ok(&narrow)),
        (3, Err(none_there)),
    ] {
        assert_eq!(sized.region_at(at), expected, "{at}");
        assert_eq!(unsized_set.region_at(at), expected, "{at} of a slice");
    }
}

/// Each region of a set holds what the region of its shape alone holds: the same arena, so a set
/// lays out no row a region would not. Turned red by a set that lays a shape out under other
/// limits or without the engine's places.
#[test]
fn a_set_of_regions_holds_what_each_region_alone_holds() {
    use crate::arena::{HeldPlaces, OpenRegions, PlanShape};

    let shape = PlanShape::dial_only(caps::MAX_STATIC_CONNECT, 1024, &SessionPolicy::defaults())
        .datagrams_only();
    let alone = dialer_region(HeldPlaces::NONE);
    let set: &OpenRegions =
        &SimEngine::open_regions(SessionLimits::BUILD, [Ok(shape)], HeldPlaces::NONE);
    match set.regions() {
        [Ok(region)] => {
            assert_eq!(region, &alone);
            assert_eq!(region.reserved_bytes(), alone.reserved_bytes());
        }
        other => panic!("one region laid out, not {other:?}"),
    }
}

/// An open handed a set of regions takes the region at the place it is handed and reserves the plan
/// its config lays out; an open by the config's rows alone (`runtime-plan`) reserves the region's
/// plan for the set's own config and opens one of other limits by its rows. A stand-in serves one
/// session, so each open that dials has one of its own at the address. Turned red by an open by a
/// set that reserves another region's arena, or an open by the rows that reserves other than the
/// region's for the region's own config.
#[test]
fn an_open_by_a_set_of_regions_takes_the_region_of_its_shape() {
    use crate::arena::{HeldPlaces, OpenRegions, OpenStorage, PlanFrom};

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
                Ok(sim
                    .config()
                    .with(|config| CoopConfig {
                        batch_size: other_batch,
                        ..config
                    })
                    .shape()),
                Ok(sim.config().shape()),
            ],
            HeldPlaces::NONE,
        )));
        let open_by = |config: crate::tests::Stated, plan: PlanFrom| {
            sim.try_open_made_in(
                sim.entropy(),
                config,
                SessionPolicy::defaults(),
                OpenStorage {
                    memory: AnyMemory::of(&AllocatorMemory),
                    plan,
                },
            )
        };
        let router = sim.stand_in(CatchAll::None);
        let engine = open_by(
            sim.config(),
            PlanFrom::Regions {
                regions: own,
                at: 1,
            },
        )
        .expect("the session opens by its region");
        let own_plan = sim_plan(&sim.config()).expect("the build's limits lay an arena out");
        assert_eq!(Some(engine.arena_bytes()), own_plan.reserved_bytes());
        drop(engine);
        drop(router);
        #[cfg(feature = "runtime-plan")]
        {
            // Moved off the set's own limits, so the config keeps the faces they admit.
            let other = || sim.config().under(other_than(sim.config().limits));
            let by_rows = |config: crate::tests::Stated| {
                sim.try_open_made_in(
                    sim.entropy(),
                    config,
                    SessionPolicy::defaults(),
                    OpenStorage {
                        memory: AnyMemory::of(&AllocatorMemory),
                        plan: PlanFrom::config(),
                    },
                )
            };
            let router = sim.stand_in(CatchAll::None);
            let engine = by_rows(sim.config()).expect("the session opens by its config's rows");
            assert_eq!(Some(engine.arena_bytes()), own_plan.reserved_bytes());
            drop(engine);
            drop(router);
            let _router = sim.stand_in(CatchAll::None);
            let engine = by_rows(other()).expect("the session opens by its config's rows");
            let plan = sim_plan(&other()).expect("the other limits lay an arena out");
            assert_eq!(Some(engine.arena_bytes()), plan.reserved_bytes());
        }
    });
}

/// An open whose config may state what a region is laid out by takes the region it is handed where
/// the session is laid out from what the region was, reserving the region's own plan and laying out
/// none, and walks its config where it is not, for a limit or another number of endpoints, whose
/// plan it then reserves. The region taken is told from the walk by its bytes: it is one of more
/// endpoints than the config dials, told to be laid out from the config. Turned red by an open that
/// walks its config whatever region it is handed, or that takes a region of another session.
#[cfg(feature = "runtime-plan")]
#[test]
fn an_open_takes_the_region_laid_out_from_its_config_and_walks_any_other() {
    use crate::arena::{HeldPlaces, OpenRegions, OpenStorage, PlanFrom, RegionSet};

    let of = |config: &crate::tests::Stated| {
        SimEngine::open_region_over::<SimLinks>(config.shape(), &config.limits, HeldPlaces::NONE)
            .expect("the build lays a client out")
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let config = || sim.config().under(SessionLimits::BUILD);
        let own = of(&config());
        let mut wider = of(&config().dial(vec![format!("udp/{STAND_IN_AT}"); 2]));
        wider.shape = own.shape;
        assert_ne!(
            wider.reserved_bytes(),
            own.reserved_bytes(),
            "CONTROL: the two regions are told by their bytes"
        );
        let over = *region_alone(config().shape(), SessionLimits::BUILD).laid_over();
        let set: &'static OpenRegions = Box::leak(Box::new(OpenRegions::laid(over, [Ok(wider)])));
        let wider = set.region_at(0).expect("laid out above");
        let opened = |config: crate::tests::Stated| {
            let _router = sim.stand_in(CatchAll::None);
            sim.try_open_made_in(
                sim.entropy(),
                config,
                SessionPolicy::defaults(),
                OpenStorage {
                    memory: AnyMemory::of(&AllocatorMemory),
                    plan: PlanFrom::Regions {
                        regions: set,
                        at: 0,
                    },
                },
            )
            .map(|engine| engine.arena_bytes())
            .expect("the session opens")
        };
        assert_eq!(Some(opened(config())), wider.reserved_bytes());
        let other = || config().under(other_than_build());
        let walked = sim_plan(&other()).expect("the other limits lay an arena out");
        assert_ne!(walked.reserved_bytes(), wider.reserved_bytes(), "CONTROL");
        assert_eq!(Some(opened(other())), walked.reserved_bytes());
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

    let listener = |dials: usize, listen: &str| {
        client_config()
            .with(|config| CoopConfig {
                max_faces: 3,
                accept_pending: 2,
                ..config
            })
            .dial(vec![String::from("tcp/127.0.0.1:7448"); dials])
            .listen(vec![String::from(listen)])
    };
    for dials in [0, 1] {
        let config = listener(dials, "tcp/127.0.0.1:7447");
        assert_eq!(
            PlanShape::listening(dials, 3, 2, config.batch_size, &SessionPolicy::defaults()),
            config.shape(),
            "{dials} dials"
        );
        #[cfg(feature = "udp-listen")]
        {
            let config = listener(dials, "udp/127.0.0.1:7447");
            let over_udp =
                PlanShape::listening(dials, 3, 2, config.batch_size, &SessionPolicy::defaults())
                    .over_udp();
            // With no `tcp/` endpoint to dial, every link it holds is a datagram.
            let over_udp = if dials == 0 {
                over_udp.datagrams_only()
            } else {
                over_udp
            };
            assert_eq!(over_udp, config.shape(), "{dials} dials on udp");
        }
    }
}

/// A group member's shape is the shape of a config that joins one group of that batch, of no
/// handshake whatever the config states, as it listens on nothing. Turned red by a constructor that
/// leaves the group or its batch out of the shape, or by a shape that keeps the handshakes of a
/// config that listens on nothing.
#[cfg(feature = "group")]
#[test]
fn a_group_members_shape_is_the_shape_of_its_config() {
    use crate::arena::PlanShape;
    use wz_capi_port::group::GroupDeclarations;

    for told in [GroupDeclarations::Entities, GroupDeclarations::Mapped] {
        let config = client_config()
            .with(|config| CoopConfig {
                max_faces: 0,
                ..config
            })
            .joining(vec![wz_capi_port::group::GroupJoin {
                declarations: told,
                ..group_join(2_048)
            }]);
        // The member dials and listens on nothing, so its links are datagrams alone.
        assert_eq!(
            PlanShape::joining(config.batch_size, 2_048, told, &SessionPolicy::defaults())
                .datagrams_only(),
            config.shape(),
            "{told:?}"
        );
    }
}

/// A session reserves rows for the keyexprs of a group's members only where it keeps them: two
/// groups told its entities alone, zenoh-pico's default, take one peer's aliases each, and each
/// told its keyexprs, or told as zenoh tells one, takes every member's. Turned red by a pool laid
/// out by the build's capability whatever the session tells its groups.
#[cfg(feature = "multicast-declarations")]
#[test]
fn a_session_reserves_its_groups_members_aliases_only_where_it_keeps_them() {
    use wz_capi_port::group::{GroupDeclarations, GroupJoin};

    let keeping = |told: &[GroupDeclarations]| {
        client_config()
            // No face beside the groups', whose aliases would fill the pool to the session's bound.
            .with(|config| CoopConfig {
                max_faces: 0,
                ..config
            })
            .joining(told.iter().map(|declarations| GroupJoin {
                declarations: *declarations,
                ..group_join(2_048)
            }))
            .shape()
    };
    let off = keeping(&[GroupDeclarations::Entities]);
    assert_eq!((off.groups, off.member_keyexprs), (1, 0));
    for told in [
        GroupDeclarations::Mapped,
        GroupDeclarations::Subscribers,
        GroupDeclarations::None,
    ] {
        assert_eq!(keeping(&[told]).member_keyexprs, 1, "{told:?}");
        assert_eq!(
            keeping(&[GroupDeclarations::Entities, told]).member_keyexprs,
            1,
            "{told:?} beside one told the entities alone"
        );
    }

    // Where the pool is laid out at the open, its bytes are the difference.
    #[cfg(wz_face_spans)]
    {
        // Held to the members' own bound: one peer's bound alone fills the pool otherwise.
        let limits = lowered(|limits| {
            limits.select_max_peer_keyexpr_aliases(Quota::at_most(
                caps::KEPT_MEMBER_KEYEXPRS.min(caps::MAX_PEER_KEYEXPR_ALIASES),
            ))
        });
        let pool = |shape: crate::arena::PlanShape| {
            let plan =
                ArenaPlan::planned(shape, &limits).expect("the build lays its group's member out");
            let pool = plan.rows().find(|row| row.part() == "peer alias pool");
            pool.map(|row| row.entry_bytes)
        };
        let (held, kept) = (pool(off), pool(keeping(&[GroupDeclarations::Mapped])));
        assert!(
            held < kept,
            "one peer's aliases take {held:?} bytes and every member's {kept:?}"
        );
    }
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
        faces_aliases(3, 1, GROUP_FACE_ALIASES + 1),
        3 * (GROUP_FACE_ALIASES + 1),
        "a group's face holds no fewer than one peer's"
    );
    assert_eq!(
        GROUP_FACE_ALIASES,
        crate::arena::GROUP_MEMBERS * caps::KEPT_MEMBER_KEYEXPRS
    );
}

/// The planes the session's state owns (the queryables', the faces' watchers' and the declaration
/// watches) lie in the session's own memory, reached by its engine and its tasks through handles
/// that count nothing: each in the place its plan laid out for it in the
/// arena where the open lays the plan out, and in its field of the state (`StatePlaces`) where it
/// does not: the region, the head of the block the arena is the tail of, where the build fixes the
/// session's shape. Turned red by a plane made on the heap apart from that state, or by one placed
/// anywhere but where its build puts it.
#[test]
#[cfg(wz_state_planes)]
fn a_sessions_planes_lie_in_its_own_arena() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let places = engine.plane_places();
        assert!(!places.is_empty(), "the build has a plane");
        for at in places {
            assert!(engine.state_holds(at), "the plane lies in the state");
        }
    });
}

/// A session's engine lies in the session's image, in both forms, and not in its arena, and is
/// reached through its row while the session is open and by no handle once it is closed, though a
/// holder still keeps it. Turned red by an engine written anywhere but its place in the image (an
/// allocation of its own, or a place of the arena), or by a close that leaves its row held.
#[test]
fn a_sessions_engine_lies_in_its_image_and_is_reached_until_it_closes() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let at = EngineHold::as_ptr(&engine).cast::<u8>();
        assert!(engine.image_holds(at), "the engine lies in the image");
        assert!(!engine.arena_holds(at), "and not in the arena");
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

/// Each face is read where it lies, and each face's stage claims its chains of the session's one
/// table, which holds what its links claim at once. Turned red by a table of another count
/// (`ArenaPlan::lay_out`). A session whose chains grow lays out no table.
#[test]
fn each_face_read_where_it_lies_claims_its_chains_from_the_sessions_one_pool() {
    let config = client_config().with(|config| CoopConfig {
        max_faces: BESIDE_DIAL,
        ..config
    });
    let plan = sim_plan(&config).expect("lays an arena out");
    if crate::arena::TAKES_FACES {
        assert!(
            plan.face_sets() > 1,
            "CONTROL: the face table has places past the dial role's"
        );
    }
    let links = config.shape().links().expect("the links are counted");
    assert_eq!(plan.reassembly().1, chains_of(links));
    // Where chains grow, each chain takes a buffer of its own, so no table of them is laid out.
    #[cfg(not(feature = "grow-with-peers"))]
    assert_eq!(row(&plan, "reassembly buffers").count, chains_of(links));
    #[cfg(feature = "grow-with-peers")]
    assert!(plan.rows().all(|laid| laid.part() != "reassembly buffers"));
}

/// Where the arena lends the tables, the session's table of faces is lent a block for each place of
/// the table, the dial role's among them, each of the bytes of the engine's block: the face's row,
/// whose locked part is the face's place (`direct::FaceSlots`), a group's among them. Turned red by
/// a plan that lays out no such row (`lay_out_open` without `ArenaPlan::lay_face_rows`), or one of
/// another count than the places or of other bytes than the engine's block.
#[cfg(wz_face_spans)]
#[test]
fn the_face_table_is_lent_the_engines_place_for_each_place() {
    let config = client_config().with(|config| CoopConfig {
        max_faces: BESIDE_DIAL,
        ..config
    });
    let plan = sim_plan(&config).expect("lays an arena out");
    let sets = plan.face_sets();
    let places = row(&plan, "link rows");
    assert_eq!(places.count, sets, "a row for each place");
    let span = |bytes| wz_session_core::bounded::Arena::span(bytes).expect("within the space");
    assert_eq!(places.entry_bytes, span(SimEngine::FACE_ROW_BYTES));
}

/// What a face names for a wait for its room lies right ahead of the faces' rows, among what the open
/// writes, a place for each face the session may hold and none for one only the build admits: a
/// session of one face has one place there, however many faces the build's limits name. Turned red by
/// a row of the build's count, or by one laid anywhere but where the open makes the table over it.
#[cfg(wz_face_spans)]
#[test]
fn the_places_of_the_rooms_are_as_many_as_the_sessions_faces() {
    use crate::arena::ArenaPart;
    let bytes = |sets| {
        wz_session_core::bounded::Arena::table_bytes::<Option<crate::engine::RoomPlace>>(sets)
            .expect("within the space")
    };
    let most = crate::arena::admitted_faces(&SessionLimits::defaults()).expect("the build's");
    let mut counted = Vec::new();
    for max_faces in [0, most] {
        let config = client_config().with(|config| CoopConfig {
            max_faces,
            ..config
        });
        let plan = sim_plan(&config).expect("lays an arena out");
        assert_eq!(
            row(&plan, "link room places").bytes(),
            Some(bytes(plan.face_sets()))
        );
        let ahead: usize = plan
            .rows()
            .filter(|row| row.name.in_body())
            .take_while(|row| row.name != ArenaPart::RoomPlaces)
            .map(|row| row.span().expect("within the space"))
            .sum();
        assert_eq!(plan.session().room_places_at().offset(), ahead);
        counted.push(plan.face_sets());
    }
    assert_eq!(counted[0], 1, "CONTROL: a session of one face");
    assert!(counted[1] > 1, "CONTROL: a session of more");
}

/// What an open writes of the session's rows lies apart from what it does not: the directory of the
/// peers' pools and their heads in the arena's head, and in the body the ABI's places of the session's
/// own, the faces' claims and the links' admission rows, then the faces' rows, ahead of the pools' rows. A session
/// of many faces whose pools lie beside one another lays its links' receive buffers right past them, and
/// any other right past its faces' rows, the room it moves them within aside. Turned red by a
/// plan that lays the pools' rows out in the head, the first face's row past rows the limits size, or a buffer the pools' first slots do not meet.
#[cfg(wz_face_spans)]
#[test]
fn the_rows_an_open_writes_lie_ahead_of_those_it_does_not() {
    use crate::arena::{ArenaPart, ArenaRun};
    #[cfg(wz_links_lent)]
    let of_room = |name: &ArenaPart| matches!(name, ArenaPart::LinkBufferRoom);
    #[cfg(not(wz_links_lent))]
    let of_room = |_: &ArenaPart| false;
    let faces = crate::arena::admitted_faces(&SessionLimits::defaults()).expect("the build's");
    for max_faces in [0, faces] {
        let config = client_config().with(|config| CoopConfig {
            max_faces,
            ..config
        });
        let plan = sim_plan(&config).expect("lays an arena out");
        let body: Vec<ArenaPart> = plan
            .rows()
            .map(|row| row.name)
            .filter(|name| name.in_body() && !of_room(name))
            .collect();
        let faces = body
            .iter()
            .position(|name| matches!(name, ArenaPart::FaceRows))
            .expect("CONTROL: the plan lays the faces' rows out");
        let opened = |name: &ArenaPart| name.run() == ArenaRun::Opened;
        assert!(
            body[..faces].iter().all(opened) && !body[faces..].iter().any(opened),
            "what the open writes whole lies ahead of the faces' rows, and nothing else: {body:?}"
        );
        assert_eq!(ArenaPart::FaceRows.run(), ArenaRun::Front);
        let session = plan.session();
        let (rows, _) = session.face_rows_at();
        assert!(rows.is_body());
        if wz_session_core::peer_tables::SHARES_ROWS {
            let (pools, bytes) = session.pools_at();
            assert!(bytes > 0, "CONTROL: the plan lays the pools' rows out");
            assert!(
                !session.directory_at().is_body(),
                "the directory is written"
            );
            assert!(pools.is_body() && rows.offset() < pools.offset());
            let past = |last: fn(&ArenaPart) -> bool| {
                let at = body.iter().rposition(last).expect("the plan lays it out");
                body.get(at + 1).copied()
            };
            let of_pools = |name: &ArenaPart| {
                matches!(
                    name,
                    ArenaPart::PeerAliasPool
                        | ArenaPart::PeerDeclarationPools
                        | ArenaPart::PeerInterestPool
                )
            };
            let of_faces = |name: &ArenaPart| matches!(name, ArenaPart::FaceRows);
            #[cfg(wz_links_lent)]
            assert_eq!(
                [past(of_pools), past(of_faces)]
                    .map(|next| next == Some(ArenaPart::LinkReceiveBuffers)),
                if plan.pools_meet_links() {
                    [true, false]
                } else {
                    [false, true]
                }
            );
            #[cfg(not(wz_links_lent))]
            let _ = (past, of_pools, of_faces);
        }
    }
}

/// The open of a session places the rows its first link and its first declarations write by how
/// far into its block its arena starts, so the runs of them lie on as few pages of the block as they
/// can: the same places past any other start of the arena lie on no fewer. Turned red by an open that
/// places none, or that places them by another start than its arena's.
#[cfg(all(feature = "host-pages", wz_face_spans))]
#[test]
fn a_sessions_first_link_writes_one_page_for_each_run_of_its_rows() {
    let one_face = client_config().with(|config| CoopConfig {
        max_faces: BESIDE_DIAL.min(1),
        ..config
    });
    for config in [dialer_client(1), dialer_client(2), one_face] {
        let plan = sim_plan(&config).expect("lays an arena out");
        // The pages of the runs past the rows ahead of the faces' first.
        let runs = |arena_at: usize| {
            let ahead = arena_at + plan.bytes_before_faces() + 1;
            plan.opened_pages(arena_at, 1) - ahead.div_ceil(crate::arena::BLOCK_PAGE)
        };
        let fewest = (0..crate::arena::BLOCK_PAGE)
            .step_by(wz_session_core::bounded::ARENA_ALIGN)
            .map(runs)
            .min();
        assert_eq!(
            Some(runs(SimEngine::arena_at())),
            fewest,
            "{} receive buffers",
            link_receive_buffers(&plan)
        );
    }
}

/// An open's plan lays out what a listed plan of the same session lays out, every sum and every
/// layer's rows, and lists no row where no session reports its memory, so the open's frame holds no
/// table of them; a listed plan taken on by an open's plan, as a region's is, is the same plan.
/// Turned red by a walk whose sums depend on the list it keeps, a `take_on` that leaves a sum or a
/// layer's rows behind, or an open's plan that lists rows for no report.
#[cfg(feature = "runtime-plan")]
#[test]
fn an_open_s_plan_lays_out_a_listed_plan_s_sums() {
    let config = client_config();
    let listed = config.plan(&config.limits).expect("lays an arena out");
    let mut open = crate::arena::OpenPlan::blank();
    // Every plan an open lends tables by lays the table records first, a listed one among them.
    open.lay_table_records();
    open.lay_out(config.shape(), &config.limits)
        .expect("lays an arena out");
    assert!(
        listed.reassembly().1 > 0,
        "CONTROL: the listed plan counts the chains"
    );
    assert!(
        listed.rows().count() > 0,
        "CONTROL: the listed plan lists its rows"
    );
    #[cfg(not(wz_rows_held))]
    assert_eq!(open.rows().count(), 0);
    assert_eq!(open.reserved_bytes(), listed.reserved_bytes());
    assert_eq!(open.transport(), listed.transport());
    assert_eq!(open.session(), listed.session());
    assert_eq!(open.places(), listed.places());
    let mut taken = crate::arena::OpenPlan::blank();
    taken.take_on(&listed);
    assert_eq!(taken, open);
}

/// An open's blank plan made in the place the open keeps it is the blank plan, and the plan handed
/// back is the one in that place, so the open lays its rows out there. Turned red by a
/// `blank_in` that writes another plan, or hands back a plan other than the one it wrote.
#[cfg(feature = "runtime-plan")]
#[test]
fn an_open_s_blank_plan_made_in_place_is_the_blank_plan() {
    let mut place = core::mem::MaybeUninit::uninit();
    let made: *const crate::arena::OpenPlan = crate::arena::OpenPlan::blank_in(&mut place);
    assert_eq!(
        made,
        place.as_ptr(),
        "the plan handed back is the one in the place"
    );
    // SAFETY: `blank_in` wrote the whole plan into `place`.
    let made = unsafe { place.assume_init() };
    assert_eq!(made, crate::arena::OpenPlan::blank());
}

/// Where sessions report their memory, an open's plan keeps every row it lays out, and the rows it
/// keeps are the bytes it reserves by: what the report reads adds up to what the open took. Turned
/// red by an open's plan that keeps no row or fewer than it laid out (`OpenPlan` of fewer than
/// `ARENA_ROWS`), or by a row listed of other bytes than its span adds to the sum.
#[cfg(all(feature = "runtime-plan", wz_rows_held))]
#[test]
fn a_reporting_open_s_plan_keeps_the_rows_its_bytes_are_the_sum_of() {
    let config = client_config();
    let mut open = crate::arena::OpenPlan::blank();
    open.lay_table_records();
    open.lay_out(config.shape(), &config.limits)
        .expect("lays an arena out");
    assert!(open.rows().count() > 0, "the open's plan keeps its rows");
    let kept = open
        .rows()
        .try_fold(0usize, |sum, row| sum.checked_add(row.span()?));
    assert_eq!(kept, open.reserved_bytes());
    let listed = config.plan(&config.limits).expect("lays an arena out");
    assert!(
        open.rows().eq(listed.rows()),
        "each row as a listed plan lays it"
    );
}

/// A plan that takes a laid plan on is that plan, whatever it held before: every sum, every layer's
/// rows and every listed row, so the plan an open made is replaced whole and keeps nothing of its
/// own. Turned red by a `take_on` that leaves a sum, a layer's rows or a listed row of the plan it
/// overwrote as it was.
#[cfg(feature = "runtime-plan")]
#[test]
fn a_plan_taken_on_is_the_laid_plan_whatever_it_held() {
    let laid = dialer_client(caps::MAX_STATIC_CONNECT)
        .plan(&SessionLimits::BUILD)
        .expect("the build lays a client out");
    let mut taken = dialer_client(1)
        .plan(&other_than_build())
        .expect("the other limits lay a client out");
    assert_ne!(
        taken, laid,
        "CONTROL: the plan written over differs from the one taken on"
    );
    taken.take_on(&laid);
    assert_eq!(taken, laid);
}

/// The bytes a session's plan gives its advanced caches are `ADVANCED_CACHE_BYTES` in whole
/// granules, as an ABI's place for them is counted, and the plan itself lays no row out for them.
/// Turned red by a count that adds what a subscriber holds back, or a row of the engine's own for
/// the caches.
#[cfg(feature = "advanced")]
#[test]
fn a_plan_counts_the_bytes_of_the_sessions_advanced_caches_and_lays_none_out() {
    use wz_session_core::cache_arena::table_bytes;
    let limits = SessionLimits::defaults();
    let plan = client_config().plan(&limits).expect("a plan");
    let bytes = table_bytes(caps::ADVANCED_CACHE_BYTES);
    assert!(bytes != 0, "the build's default holds a sample");
    let counted = crate::arena::CountedRows::of(crate::arena::LaidLimits::of(&limits))
        .expect("the build's own");
    assert_eq!(counted.kinds.cache_bytes(), bytes);
    assert!(plan
        .rows()
        .all(|row| !row.basis().contains("ADVANCED_CACHE_BYTES")));
}

/// A plan whose caches' memory is longer than the pages their first writes leaves the rest of it
/// waiting, named by where the place lies in the arena, and one whose whole memory those pages hold
/// leaves nothing. Turned red by a cache's memory committed whole at the open, or by one said to lie
/// elsewhere than its place.
#[cfg(all(feature = "advanced", wz_rows_late))]
#[test]
fn a_plan_leaves_the_caches_memory_past_its_first_pages_waiting() {
    use wz_capi_port::{KindRows, PlaceRow};
    use wz_heap::late_commit::PAGE;
    use wz_session_core::cache_arena::first_bytes_borrowing;
    let rows = [PlaceRow::session_cache(
        core::alloc::Layout::new::<[u64; 3]>(),
    )];
    let limits = SessionLimits::defaults();
    let waits = |bytes: usize| {
        let mut plan = client_config().plan(&limits).expect("a plan");
        let kinds = KindRows::NONE.holding_cache(bytes);
        plan.holding_places(&rows, &kinds).expect("the place fits");
        let at = plan.head_bytes() + plan.places().kept_places_at().offset();
        let waits = plan.waits(false, crate::arena::PlacesWait::of(&rows, &kinds));
        (at, waits.and_then(|waits| waits.places.cache))
    };
    let (at, cache) = waits(64 * PAGE);
    let bytes = 24 + 64 * PAGE;
    let kept = 24 + first_bytes_borrowing();
    assert_eq!(cache, Some(crate::image::CacheSpan { at, bytes, kept }));
    assert_eq!(waits(1632).1, None);
}

/// A plan leaves every place of each of the ABI's tables waiting, named by where the table's lowest
/// place lies, past its links or before them where the places are lent from the last down, and of the
/// bytes the ABI's row says, and none of a table of no place. Turned red by a table committed whole
/// at the open, by one said to start on its links or to end past them, or by the bytes of a place read
/// of another row.
#[cfg(all(feature = "advanced", wz_rows_late))]
#[test]
fn a_plan_leaves_the_places_of_the_abis_tables_waiting() {
    use crate::image::WaitingSlots;
    use wz_capi_port::{KindRows, PlaceRow};
    use wz_session_core::byte_cells::LentByteCells;
    use wz_session_core::session_tables::EntityKind;
    let layout = |bytes| core::alloc::Layout::from_size_align(bytes, 8).expect("a layout");
    let rows = [
        PlaceRow::row_of(EntityKind::AdvancedSubscriber, layout(9_000)),
        PlaceRow::row_of(EntityKind::AdvancedPublisher, layout(280)),
    ];
    let limits = SessionLimits::defaults();
    let waits = |publishers: usize, subscribers: usize| {
        let mut plan = client_config().plan(&limits).expect("a plan");
        let kinds = KindRows::NONE
            .with(EntityKind::AdvancedPublisher, publishers)
            .with(EntityKind::AdvancedSubscriber, subscribers);
        plan.holding_places(&rows, &kinds).expect("the places fit");
        let at = plan.head_bytes() + plan.places().kept_places_at().offset();
        let places = crate::arena::PlacesWait::of(&rows, &kinds);
        let waits = plan.waits(false, places).expect("places wait");
        (at, [waits.places.subscribers, waits.places.publishers])
    };
    let slots = |at: usize, stride: usize, room: usize| {
        Some(WaitingSlots {
            at,
            stride,
            room,
            kept: 0,
        })
    };
    let first = |at: usize| slots(at + LentByteCells::links_bytes(3), 9_000, 3);
    let (at, tables) = waits(20, 3);
    let second = (at + LentByteCells::links_bytes(3) + 3 * 9_000).next_multiple_of(16);
    assert_eq!(tables, [first(at), slots(second, 280, 20)]);
    let (at, tables) = waits(0, 3);
    assert_eq!(tables, [first(at), None]);
}

/// An open laid out from its config refuses one whose links' handles are past the address space,
/// before anything is taken of its memory or bound. Turned red by an open that counts such a
/// config's handles as none, or that takes its block before it counts them.
#[cfg(feature = "listen")]
#[test]
fn an_open_of_more_handles_than_the_address_space_holds_is_refused() {
    use crate::arena::{OpenStorage, PlanFrom};

    let sim = Sim::new(1);
    let config = || {
        sim.config()
            .with(|config| CoopConfig {
                max_faces: usize::MAX,
                ..config
            })
            .listen(vec![String::from("tcp/127.0.0.1:7447")])
    };
    assert_eq!(config().shape().handles(), None, "CONTROL");
    let refused = sim
        .try_open_made_in(
            sim.entropy(),
            config(),
            SessionPolicy::defaults(),
            OpenStorage {
                memory: AnyMemory::of(&NoMemory),
                plan: PlanFrom::config(),
            },
        )
        .err();
    assert_eq!(refused, Some(OpenError::Arena(ArenaRefused::TooLarge)));
}
