// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session that keeps nothing of what its peers were told tells them of its declarations as
//! it makes them (`wz_told_at_once`), over a link that has no room: the change waits where it is
//! made, and one its link makes no room for within the wait is not sent on it while the link
//! stands, so nothing is kept to be told later.

use std::cell::Cell;
use std::rc::Rc;

use wz_capi_port::{
    EntityRow, FanoutError, PeerLists, Refusal, Retraction, SubscriberSink, WireKey,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::KeepAlivePace;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::replay_pacing::ReplayPacing;
use wz_session_core::session_init_params::{KeepAliveConf, TxQueueConf};
use wz_session_core::sink::SampleRef;
use wz_session_core::wire_id::ExprId;

use super::sim::{each_seed, room_again, room_for_one_write, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::{config_zid, CatchAll, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// How long a message that may not be dropped waits for room, in microseconds.
const WAIT_US: u64 = 2_000_000;
/// The most blocking publishes made before one waits for room: the stream takes the first's frame
/// or owes it, and the one after it asks for room.
const FILL_AT_MOST: usize = 4;

/// A client that sends each message as it is made, rested on its link to a stand-in, which has
/// room still, its session kept through an expiry.
fn opened(sim: &Sim) -> (StandIn, EngineHold<IpEngine>) {
    opened_keeping(sim, true)
}

/// [`opened`], its session kept through an expiry where `keeps`, closed by one otherwise. A lane
/// of its link holds one batch, as a link of the arena does whatever its queue says, so the fills
/// find no room where a link has lanes of its own (`link-pipeline`) too.
fn opened_keeping(sim: &Sim, keeps: bool) -> (StandIn, EngineHold<IpEngine>) {
    let (peer, config) = dialling(sim, keeps);
    let client = sim.open_ip(config);
    sim.rest(&client);
    (peer, client)
}

/// The stand-in of [`opened_keeping`] and the configuration of its client.
fn dialling(sim: &Sim, keeps: bool) -> (StandIn, super::Stated) {
    let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let config = sim.config();
    let config = config
        .with(|base| CoopConfig {
            tx_queue: TxQueueConf {
                wait_before_close_us: WAIT_US,
                no_progress_us: None,
                expiry_keeps_session: keeps,
                batching: false,
                sizes: [1; wz_session_core::qos::Priority::NUM],
                ..base.tx_queue
            },
            ..base
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xbe),
            ..asks
        })
        .dial(vec![format!("tcp/{STAND_IN_AT}")]);
    (peer, config)
}

/// Have the link of `client` take nothing more, and fill it with blocking publishes until one
/// waits for room, which the link gives it for that one write. CONTROL: one waited.
fn fill(sim: &Sim, client: &EngineHold<IpEngine>) {
    sim.withhold_room(STAND_IN_AT);
    let filled = waits(sim);
    for _ in 0..FILL_AT_MOST {
        let _ = put(client);
        if filled.get() {
            return;
        }
    }
    panic!("CONTROL: a blocking publish waited for room within {FILL_AT_MOST}");
}

/// A put that may not be dropped, to the link's peer.
fn put(client: &IpEngine) -> Result<usize, FanoutError> {
    client.publish_on_wire_all(
        "demo/stall",
        &WireKey::literal(),
        b"blocking",
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Block),
    )
}

/// The next wait for room is given it for one write: set once that wait ran.
fn waits(sim: &Sim) -> Rc<Cell<bool>> {
    let waited = Rc::new(Cell::new(false));
    let set = Rc::clone(&waited);
    sim.beside_withheld_room(move || {
        set.set(true);
        room_for_one_write(STAND_IN_AT);
    });
    waited
}

/// A subscriber on `keyexpr` that hears nothing the test reads.
fn subscribe(client: &IpEngine, keyexpr: &str) -> Result<EntityRow, Refusal> {
    subscribe_to(client, keyexpr, Locality::Any)
}

/// [`subscribe`], to the traffic `origin` admits.
fn subscribe_to(client: &IpEngine, keyexpr: &str, origin: Locality) -> Result<EntityRow, Refusal> {
    client
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                origin,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .map(|declared| declared.id)
}

/// How many declarations and retractions `peer` was told.
fn told(peer: &StandIn) -> usize {
    peer.seen(|seen| seen.declares)
}

/// A declaration and a retraction whose link has no room for them wait for it where they are made,
/// and the peer is told each once. CONTROL: each waited. Turned red by a change dropped for want of
/// room (`at_once::send`), or by one told before its link's room was asked.
#[test]
fn a_change_with_no_room_waits_for_it_and_is_told_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, client) = opened(&sim);
        let mut row = None;
        for retracts in [false, true] {
            sim.give_room(STAND_IN_AT);
            sim.rest(&client);
            let before = told(&peer);
            fill(&sim, &client);
            let waited = waits(&sim);
            if let Some(row) = row.take().filter(|_| retracts) {
                client.undeclare_entity(row);
            } else {
                row = Some(subscribe(&client, "demo/stall/s").expect("a declaration"));
            }
            assert!(waited.get(), "CONTROL: the change waited (seed {seed:#x})");
            sim.give_room(STAND_IN_AT);
            sim.rest(&client);
            assert_eq!(
                told(&peer) - before,
                1,
                "the peer is told the change once, a retraction {retracts} (seed {seed:#x})"
            );
        }
    });
}

/// A subscriber of the session's own traffic is told to the peer neither as it is declared nor as
/// it goes, and one that takes the peer's is told both. The CONTROL is the second. Turned red by a
/// retraction of a row the peer was not told (`remove_row`).
#[test]
fn a_subscriber_of_the_sessions_own_traffic_is_told_to_no_peer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, client) = opened(&sim);
        for (origin, changes) in [(Locality::SessionLocal, 0), (Locality::Any, 2)] {
            let before = told(&peer);
            let row = subscribe_to(&client, "demo/own", origin).expect("a declaration");
            client.undeclare_entity(row);
            sim.rest(&client);
            assert_eq!(
                told(&peer) - before,
                changes,
                "a subscriber of {origin:?} (seed {seed:#x})"
            );
        }
    });
}

/// A declaration whose link makes no room within the wait is refused, a client's whole, and taken
/// back, and its link stands and carries what is made once it has room, as zenoh-pico's declaration
/// whose send fails leaves its link (`vendor/zenoh-pico/src/net/primitives.c` @
/// `z_result_t _z_send_declare(`). CONTROL: the declaration took its whole wait. Turned red by a
/// link ended for the change (`at_once::send`), which ends every other send on it, or by one
/// waited for again where the wait made before the operation's take was spent on it
/// (`Legs::after_waits`).
#[test]
fn a_declaration_whose_link_makes_no_room_is_refused_and_its_link_stands() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, client) = opened(&sim);
        fill(&sim, &client);
        let since = sim.clock().now_us();
        let declared = subscribe(&client, "demo/stall/s");
        let waited_us = sim.clock().now_us() - since;
        assert!(
            waited_us >= WAIT_US,
            "CONTROL: the declaration waited (seed {seed:#x})"
        );
        assert!(
            waited_us < 2 * WAIT_US,
            "the wait is made once, for {waited_us} us (seed {seed:#x})"
        );
        assert_eq!(
            declared,
            Err(Refusal::ExceedsCapacity),
            "the client's one link refused it (seed {seed:#x})"
        );
        sim.give_room(STAND_IN_AT);
        sim.rest(&client);
        assert!(
            !client.peer_identities().is_empty(),
            "the link stands (seed {seed:#x})"
        );
        let before = told(&peer);
        subscribe(&client, "demo/after/s").expect("a declaration made once the link has room");
        sim.rest(&client);
        assert_eq!(
            told(&peer) - before,
            1,
            "the link carries the next declaration (seed {seed:#x})"
        );
    });
}

/// What a session holds its links by, and how long its messages wait for room then.
struct Held {
    lease_ms: u64,
    /// The keep-alives in one lease.
    per_lease: u32,
    pace: KeepAlivePace,
    /// The session's `wait_before_close`, in microseconds.
    wait_before_close_us: u64,
    /// How long a message that may not be dropped waits for a link that makes no room.
    waits_us: u64,
}

/// One send that may not be dropped, on a link that is full.
#[derive(Clone, Copy, Debug)]
enum Blocking {
    Put,
    Declaration,
    #[cfg(feature = "query")]
    Query,
    /// The reply its queryable makes in the read that hands it the query.
    #[cfg(all(feature = "queryable", wz_in_place))]
    Reply,
}

const BLOCKING: &[Blocking] = &[
    Blocking::Put,
    Blocking::Declaration,
    #[cfg(feature = "query")]
    Blocking::Query,
    #[cfg(all(feature = "queryable", wz_in_place))]
    Blocking::Reply,
];

/// How long `send` held its caller, in microseconds.
fn held_for(
    sim: &Sim,
    peer: &StandIn,
    client: &EngineHold<IpEngine>,
    send: Blocking,
    waited: &std::sync::Arc<std::sync::Mutex<Option<u64>>>,
) -> u64 {
    let since = sim.clock().now_us();
    match send {
        Blocking::Put => {
            let _ = put(client);
        }
        Blocking::Declaration => {
            let _ = subscribe(client, "demo/stall/s");
        }
        #[cfg(feature = "query")]
        Blocking::Query => {
            let opts = super::get::remote_get().with_congestion_control(CongestionControl::Block);
            let _ = super::get::ask(client, "demo/stall/q", &opts, None);
        }
        #[cfg(all(feature = "queryable", wz_in_place))]
        Blocking::Reply => {
            let blocking = wz_session_core::sample::QosLevel::from_parts(
                wz_session_core::qos::Priority::Data,
                CongestionControl::Block,
                false,
            );
            peer.send(super::Command::QueryOf(41, "demo/full/a", blocking));
            sim.steps_until(client, 0, "the query to be answered", || {
                waited.lock().unwrap().is_some()
            });
            return waited.lock().unwrap().expect("the answered query's wait");
        }
    }
    let _ = (peer, waited);
    sim.clock().now_us() - since
}

/// A put, a declaration, a get and a reply that may not be dropped each wait for a full link's room
/// as long as the lease leaves past the longest the link's keep-alive pace may leave it silent: two
/// intervals under `tick`, one under `after-last-send`. Where the pace alone uses the lease up, a
/// wait of nothing keeps no lease, and the message waits one interval, never nothing: one
/// KeepAlive in a lease under `after-last-send`, as an open refuses a `tick` that does
/// (`admit_keep_alives`). A shorter `wait_before_close` is the end of each. Turned red by a wait that reads the interval and not
/// the pace, or one of nothing where the intervals fill the lease (`lease::lease_left_us`).
#[test]
fn a_full_link_is_waited_for_as_long_as_its_keep_alive_pace_leaves_of_the_lease() {
    use std::sync::{Arc, Mutex};
    use KeepAlivePace::{AfterLastSend, Tick};
    /// Past every lease below, so what the lease leaves is what ends the wait.
    const PAST_EVERY_LEASE_US: u64 = 60_000_000;
    /// The most the clock's looks beside the wait add to it, in microseconds.
    const LOOKS_US: u64 = 10_000;
    let held = |lease_ms, per_lease, pace, wait_before_close_us, waits_us| Held {
        lease_ms,
        per_lease,
        pace,
        wait_before_close_us,
        waits_us,
    };
    for held in [
        held(10_000, 3, Tick, PAST_EVERY_LEASE_US, 3_334_000),
        held(10_000, 3, AfterLastSend, PAST_EVERY_LEASE_US, 6_667_000),
        held(1_000, 2, AfterLastSend, PAST_EVERY_LEASE_US, 500_000),
        held(1_000, 1, AfterLastSend, PAST_EVERY_LEASE_US, 1_000_000),
        held(1_000, 3, Tick, 100_000, 100_000),
        held(1_000, 2, AfterLastSend, 100_000, 100_000),
    ] {
        if held.pace == AfterLastSend && !cfg!(feature = "keep-alive-after-send") {
            continue;
        }
        for &send in BLOCKING {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let (peer, config) = dialling(&sim, true);
                let config = config.with(|base| CoopConfig {
                    lease_ms: held.lease_ms,
                    keep_alive: KeepAliveConf::new(held.per_lease),
                    tx_queue: TxQueueConf {
                        wait_before_close_us: held.wait_before_close_us,
                        ..base.tx_queue
                    },
                    ..base
                });
                let mut policy = crate::engine::resolve_policy(&config);
                policy
                    .select_keep_alive_pace(held.pace)
                    .expect("a pace this build holds");
                let client = sim.open_ip_under(config, policy);
                let waited = Arc::new(Mutex::new(None));
                #[cfg(all(feature = "queryable", wz_in_place))]
                {
                    let (waited, clock) = (waited.clone(), sim.clock());
                    super::queryable::declare(
                        &client,
                        "demo/full/**",
                        move |engine, query, row| {
                            let since = clock.now_us();
                            let _ = super::queryable::reply_own(engine, query, row, b"one");
                            *waited.lock().unwrap() = Some(clock.now_us() - since);
                        },
                    );
                }
                sim.rest(&client);
                fill(&sim, &client);
                let waited_us = held_for(&sim, &peer, &client, send, &waited);
                assert!(
                    (held.waits_us..=held.waits_us + LOOKS_US).contains(&waited_us),
                    "{send:?} under {:?}, {} to a lease of {} ms, a wait of {} us at most: waited \
                     {waited_us} us and not {} (seed {seed:#x})",
                    held.pace,
                    held.per_lease,
                    held.lease_ms,
                    held.wait_before_close_us,
                    held.waits_us
                );
            });
        }
    }
}

/// A blocking put its link's stream took in part waits no longer than what the lease leaves the
/// link's KeepAlive under its pace, or than the session's `wait_before_close` where that is shorter,
/// and is answered sent: a peer that reads again after that wait has the put whole on the link it
/// had, the rest written by a KeepAlive, which is owed from the end of the tick the put waited in and
/// tried at each turn. Turned red by a wait that keeps the lock the session's KeepAlives are sent
/// under past the lease's share (`TxPipeline::write_wait_us`), or by a frame begun given up on with
/// it spent.
#[cfg(all(wz_in_place, feature = "listen", feature = "push"))]
#[test]
fn a_put_its_peer_reads_the_rest_of_after_the_lease_left_no_wait_is_whole_and_its_link_stands() {
    use wz_session_core::session_init_params::WAIT_BEFORE_CLOSE_US;
    for pace in [KeepAlivePace::Tick, KeepAlivePace::AfterLastSend] {
        if pace == KeepAlivePace::AfterLastSend && !cfg!(feature = "keep-alive-after-send") {
            continue;
        }
        a_put_waits_the_leases_share_and_its_link_stands(
            pace,
            KeepAliveConf::new(3)
                .lease_left_us(10_000, pace)
                .min(WAIT_BEFORE_CLOSE_US),
        );
    }
}

/// The scene of the test above for a link whose KeepAlives are paced by `pace`, the put waiting
/// `left_us`.
#[cfg(all(wz_in_place, feature = "listen", feature = "push"))]
fn a_put_waits_the_leases_share_and_its_link_stands(pace: KeepAlivePace, left_us: u64) {
    /// How long past the put's wait the peer reads nothing.
    const READS_AFTER_US: u64 = 700_000;
    let reads_again_us = left_us + READS_AFTER_US;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, config) = dialling(&sim, true);
        let config = config.with(|base| CoopConfig {
            lease_ms: 10_000,
            keep_alive: KeepAliveConf::new(3),
            tx_queue: TxQueueConf {
                wait_before_close_us: wz_session_core::session_init_params::WAIT_BEFORE_CLOSE_US,
                ..base.tx_queue
            },
            ..base
        });
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_keep_alive_pace(pace)
            .expect("a pace this build holds");
        let client = sim.open_ip_under(config, policy);
        sim.rest(&client);
        sim.cut_the_next_write(STAND_IN_AT, 5);
        let since = sim.clock().now_us();
        assert_eq!(
            put(&client),
            Ok(0),
            "the put did not fail, none of the session's own hearing it (seed {seed:#x})"
        );
        assert_eq!(
            sim.clock().now_us() - since,
            left_us,
            "the put waited what the lease leaves under {pace:?} (seed {seed:#x})"
        );
        assert_eq!(sim.cut_writes().len(), 1, "CONTROL: a part went first");
        while sim.clock().now_us() - since < reads_again_us + 4_000_000 {
            if sim.clock().now_us() - since >= reads_again_us {
                sim.give_room(STAND_IN_AT);
            }
            super::sim::speak_beside(STAND_IN_AT);
            let stepped = wz_capi_port::SessionDrive::step_once(&*client, 100);
            let at_us = sim.clock().now_us() - since;
            assert!(
                stepped.is_ok(),
                "{stepped:?} {at_us} us after the put began, {} faces (seed {seed:#x})",
                client.faces_up()
            );
            sim.advance_ms(100);
        }
        sim.rest(&client);
        assert_eq!(client.faces_up(), 1, "the link stands (seed {seed:#x})");
        assert!(
            peer.seen(|seen| seen.samples.iter().any(|(_, value)| value == b"blocking")),
            "the peer has the put (seed {seed:#x})"
        );
    });
}

/// A client of `config` that tells its peer a key it declares at the first declaration of the
/// peer's that matches it (`declared-key-announce` `at-first-match`), at rest.
fn telling_at_first_match(sim: &Sim, config: super::Stated) -> EngineHold<IpEngine> {
    use wz_session_core::policy::{DeclaredKeyAnnounce, SessionPolicy};
    let mut policy = SessionPolicy::defaults();
    policy
        .select_declared_key_announce(DeclaredKeyAnnounce::AtFirstMatch)
        .expect("a host build allows every value of the policy");
    let client = sim.open_ip_under(config, policy);
    sim.rest(&client);
    client
}

/// Put on `demo/k`, which `hold` names, and rest: the keys `peer` was told, and the key it reads
/// the put by, its id and its text. No put names an id it was not told.
fn put_by(
    sim: &Sim,
    client: &IpEngine,
    hold: &wz_capi_port::KeyHold,
    peer: &StandIn,
) -> (Vec<u64>, Option<(ExprId, Option<String>)>) {
    client
        .publish_on_wire_all(
            "demo/k",
            &WireKey::aliased(super::held_mapping(hold), None).at_row(hold.row()),
            b"v",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
    sim.rest(client);
    peer.seen(|seen| {
        assert_eq!(seen.undeclared_pushes, [] as [ExprId; 0]);
        (seen.keyexprs.clone(), seen.push_keys.last().cloned())
    })
}

/// A key held back for a peer's match whose link makes no room for its telling is held back again
/// and its link stands, where the reader that tells it waits for room: a put names it whole, and
/// the peer's next declaration that reaches it has it told, once. CONTROL: the telling took its
/// whole wait. Turned red by a refused key left told, whose puts name an id the peer was never told
/// (`Declarations::tell_matched_keys`).
#[cfg(wz_in_place)]
#[test]
fn a_matched_key_whose_link_makes_no_room_is_told_for_the_next_match() {
    use super::Command;
    use wz_capi_port::SessionApi as _;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, config) = dialling(&sim, true);
        let client = telling_at_first_match(&sim, config);
        let hold = client.acquire_keyexpr("demo/k").expect("room for a key");
        let id = super::held_mapping(&hold);
        fill(&sim, &client);
        let since = sim.clock().now_us();
        peer.send(Command::DeclareSubscriber(1, "demo/k"));
        sim.reads_until(&client, "the telling to spend its wait", || {
            sim.clock().now_us() - since >= WAIT_US
        });
        sim.give_room(STAND_IN_AT);
        sim.rest(&client);
        assert_eq!(
            put_by(&sim, &client, &hold, &peer),
            (vec![], Some((0, Some("demo/k".to_owned())))),
            "held back again (seed {seed:#x})"
        );
        peer.send(Command::DeclareSubscriber(2, "demo/**"));
        sim.rest(&client);
        assert_eq!(
            put_by(&sim, &client, &hold, &peer),
            (vec![u64::from(id)], Some((id, None))),
            "told for the next match (seed {seed:#x})"
        );
    });
}

/// The same where the reader waits for no room (`reader-never-waits`): the link is ended for the
/// key at once, and the one dialled next is told it with what stands, so a put on it names the key
/// by its id. CONTROL: the peer that made no room was told no key. Turned red by a telling that
/// waits on the reader, which spends the clock, by one refused with its link kept
/// (`at_once::resynced` not made), or by a key held back again, whose put names it whole.
#[cfg(not(wz_in_place))]
#[test]
fn a_matched_key_whose_link_makes_no_room_is_told_over_the_next_link() {
    use super::Command;
    use wz_capi_port::SessionApi as _;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, config) = dialling(&sim, true);
        let client = telling_at_first_match(
            &sim,
            config.with(|base| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(50),
                open_timeout_ms: 300,
                ..base
            }),
        );
        let hold = client.acquire_keyexpr("demo/k").expect("room for a key");
        let id = super::held_mapping(&hold);
        fill(&sim, &client);
        let since = sim.clock().now_us();
        peer.send(Command::DeclareSubscriber(1, "demo/k"));
        sim.reads_until(&client, "the link to be ended for the key", || {
            client.faces_up() == 0
        });
        assert!(
            sim.clock().now_us() - since < WAIT_US,
            "the reader waited for no room (seed {seed:#x})"
        );
        assert_eq!(
            peer.seen(|seen| seen.keyexprs.clone()),
            [] as [u64; 0],
            "CONTROL: told no key (seed {seed:#x})"
        );
        drop(peer);
        sim.give_room(STAND_IN_AT);
        let next = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        sim.steps_with_time(&client, 10, "the link to be dialled again", || {
            client.faces_up() == 1
        });
        sim.rest(&client);
        assert_eq!(
            put_by(&sim, &client, &hold, &next),
            (vec![u64::from(id)], Some((id, None))),
            "the next link is told the key (seed {seed:#x})"
        );
    });
}

/// A retraction whose link makes no room within the wait takes its row out and is answered as
/// unsent, and its link stands and carries what is made once it has room, as zenoh-pico's
/// undeclaration whose send fails takes the entity out, answers the failure and leaves its link
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`). CONTROL: the
/// retraction took its whole wait. Turned red by a retraction answered as sent (`Replays::retract`),
/// by its row kept, or by a link ended for it (`at_once::send`), which ends every other send on it.
#[test]
fn a_retraction_whose_link_makes_no_room_is_answered_unsent_and_its_link_stands() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, client) = opened(&sim);
        let row = subscribe(&client, "demo/stall/s").expect("a declaration with room");
        sim.rest(&client);
        fill(&sim, &client);
        let since = sim.clock().now_us();
        let retracted = client.undeclare_entity(row);
        let waited_us = sim.clock().now_us() - since;
        assert!(
            waited_us >= WAIT_US,
            "CONTROL: the retraction waited (seed {seed:#x})"
        );
        assert_eq!(
            retracted,
            Retraction::Unsent,
            "the client's one link took no retraction (seed {seed:#x})"
        );
        assert_eq!(
            client.undeclare_entity(row),
            Retraction::Unknown,
            "the row is out (seed {seed:#x})"
        );
        // A link whose refusal excludes it ends, its peer told what stands over the next.
        #[cfg(not(feature = "declaration-refusal-excludes"))]
        {
            sim.give_room(STAND_IN_AT);
            sim.rest(&client);
            assert!(
                !client.peer_identities().is_empty(),
                "the link stands (seed {seed:#x})"
            );
            let before = told(&peer);
            subscribe(&client, "demo/after/s").expect("a declaration made once the link has room");
            sim.rest(&client);
            assert_eq!(
                told(&peer) - before,
                1,
                "the link carries the next declaration (seed {seed:#x})"
            );
        }
        #[cfg(feature = "declaration-refusal-excludes")]
        let _ = peer;
    });
}

/// The same on a session its expiry closes: the declaration is refused, the wait made once, and its
/// expiry settled by the session's close, which a send made after it finds ordered and is refused
/// at once, as upstream's transport marks its pipelines disabled as it decides to close
/// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `tl.pipeline.mark_disabled();`).
/// CONTROL: the declaration took its whole wait. Turned red by a wait spent that is waited for
/// again in the send, or by an expiry settled as kept or not settled at all
/// (`Session::wait_links_room`, `at_once::send`).
#[test]
fn a_declaration_whose_link_makes_no_room_on_a_session_its_expiry_closes_is_refused() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_peer, client) = opened_keeping(&sim, false);
        fill(&sim, &client);
        let since = sim.clock().now_us();
        let declared = subscribe(&client, "demo/stall/s");
        let waited_us = sim.clock().now_us() - since;
        assert!(
            waited_us >= WAIT_US,
            "CONTROL: the declaration waited (seed {seed:#x})"
        );
        assert!(
            waited_us < 2 * WAIT_US,
            "the wait is made once, for {waited_us} us (seed {seed:#x})"
        );
        assert_eq!(
            declared,
            Err(Refusal::ExceedsCapacity),
            "the client's one link refused it (seed {seed:#x})"
        );
        let since = sim.clock().now_us();
        let after = client.publish_on_wire_all(
            "demo/stall",
            &WireKey::literal(),
            b"after",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        assert_eq!(
            (after, sim.clock().now_us() - since),
            (Err(FanoutError::LinkLost), 0),
            "a send after the expiry is refused at once (seed {seed:#x})"
        );
    });
}

/// A turn of a paced replay that its link has no room for waits for it on the reader, the link
/// kept, and the peer is told every row once. CONTROL: a send waited, and the build reaches a
/// pace. Turned red by a turn that ends its link as a change made on the reader does
/// (`at_once::resynced` reading no replay under way), which would end each next link too.
#[test]
fn a_replays_turn_with_no_room_waits_for_it_and_keeps_the_link() {
    const ROWS: [&str; 3] = ["demo/r/1", "demo/r/2", "demo/r/3"];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let config = sim.config();
        let client = sim.open_ip(
            config
                .with(|base| CoopConfig {
                    tx_queue: TxQueueConf {
                        wait_before_close_us: WAIT_US,
                        no_progress_us: None,
                        expiry_keeps_session: true,
                        batching: false,
                        sizes: [1; wz_session_core::qos::Priority::NUM],
                        ..base.tx_queue
                    },
                    redial_ms: core::num::NonZeroU64::new(50),
                    open_timeout_ms: 300,
                    ..base
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xbf),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        sim.rest(&client);
        for key in ROWS {
            subscribe(&client, key).expect("a declaration");
        }
        sim.rest(&client);
        drop(peer);
        sim.reads_until(&client, "the link to be lost", || client.faces_up() == 0);
        client
            .set_replay_pacing(ReplayPacing::new(1, 200))
            .expect("CONTROL: the build reaches a pace");
        let next = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        sim.steps_with_time(&client, 10, "the link to be dialled again", || {
            client.faces_up() == 1
        });
        sim.withhold_room(STAND_IN_AT);
        let waited = Rc::new(Cell::new(false));
        let set = Rc::clone(&waited);
        sim.beside_withheld_room(move || {
            set.set(true);
            room_again(STAND_IN_AT);
        });
        sim.steps_with_time(&client, 10, "the replay to tell every row", || {
            next.seen(|seen| seen.subscribers.len()) == ROWS.len()
        });
        assert!(
            waited.get(),
            "CONTROL: a send waited for room (seed {seed:#x})"
        );
        assert_eq!(client.faces_up(), 1, "the link is kept (seed {seed:#x})");
        sim.give_room(STAND_IN_AT);
        sim.rest(&client);
        assert_eq!(
            next.seen(|seen| seen.subscribers.len()),
            ROWS.len(),
            "the peer is told each row once (seed {seed:#x})"
        );
        assert_eq!(client.faces_up(), 1, "the link stands (seed {seed:#x})");
    });
}

/// The second stand-in's address, beside `STAND_IN_AT`.
#[cfg(all(wz_in_place, feature = "listen"))]
const SECOND_AT: std::net::SocketAddr = std::net::SocketAddr::V4(std::net::SocketAddrV4::new(
    std::net::Ipv4Addr::new(10, 0, 0, 4),
    7447,
));

/// A peer session rested on a face to each of two stand-ins, the first at `STAND_IN_AT`.
#[cfg(all(wz_in_place, feature = "listen"))]
fn opened_twice(sim: &Sim) -> ([StandIn; 2], EngineHold<IpEngine>) {
    let first = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let second = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
    let config = sim.config();
    let session = sim.open_ip(
        config
            .with(|base| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                tx_queue: TxQueueConf {
                    wait_before_close_us: WAIT_US,
                    no_progress_us: None,
                    expiry_keeps_session: true,
                    batching: false,
                    sizes: [1; wz_session_core::qos::Priority::NUM],
                    ..base.tx_queue
                },
                ..base
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xbe),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
    session
        .attach_face(&format!("tcp/{SECOND_AT}"))
        .expect("the second stand-in is dialled");
    sim.steps_until(&session, 0, "both faces to be up", || {
        session.faces_up() == 2
    });
    sim.rest(&session);
    ([first, second], session)
}

/// A declaration and its retraction each reach every face's peer once, though the first's link has
/// no room as each is made and is waited for; and the wait holds no reader from the session, where
/// another thread can read it. CONTROL: each change waited. Turned red by a change told to the
/// first face alone (`at_once::tell`), or by one that waits with the
/// session's lock held.
#[cfg(all(wz_in_place, feature = "listen"))]
#[test]
fn a_change_is_told_to_every_face_though_one_waits_for_room() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peers, session) = opened_twice(&sim);
        let mut row = None;
        for retracts in [false, true] {
            sim.give_room(STAND_IN_AT);
            sim.rest(&session);
            let before = peers.each_ref().map(told);
            fill(&sim, &session);
            let waited = Rc::new(Cell::new(None));
            let set = Rc::clone(&waited);
            #[cfg(wz_send_lock)]
            let beside = EngineHold::clone(&session);
            sim.beside_withheld_room(move || {
                #[cfg(wz_send_lock)]
                set.set(Some(beside.lock_is_free()));
                #[cfg(not(wz_send_lock))]
                set.set(Some(true));
                room_for_one_write(STAND_IN_AT);
            });
            if let Some(row) = row.take().filter(|_| retracts) {
                session.undeclare_entity(row);
            } else {
                row = Some(subscribe(&session, "demo/stall/s").expect("a declaration"));
            }
            assert_eq!(
                waited.get(),
                Some(true),
                "CONTROL: the change waited, the session's lock free where a thread may ask for \
                 it (seed {seed:#x})"
            );
            sim.give_room(STAND_IN_AT);
            sim.rest(&session);
            let after = peers.each_ref().map(told);
            assert_eq!(
                [after[0] - before[0], after[1] - before[1]],
                [1, 1],
                "each peer is told the change once, a retraction {retracts} (seed {seed:#x})"
            );
        }
    });
}

/// A peer's declaration one face's link makes no room for within the wait stands, the other face's
/// peer is told it, and the full face's link stands, as zenoh-pico's send to its peers answers no
/// peer's failure and ends no link (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`); so does the retraction of
/// one declared while it had room, answered as made. Where a refusal excludes, the full face's link
/// ends instead. CONTROL: the wait
/// was spent. Turned red by a declaration taken back for one peer's refusal, by a retraction
/// answered as unsent for it (`Replays::retract`), or by a link ended for the change
/// (`at_once::send`), which ends every other send on it.
#[cfg(all(wz_in_place, feature = "listen"))]
#[test]
fn a_face_that_makes_no_room_stands_and_the_others_are_told() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peers, session) = opened_twice(&sim);
        let kept = subscribe(&session, "demo/kept/s").expect("a declaration with room");
        sim.rest(&session);
        fill(&sim, &session);
        let before = told(&peers[1]);
        let since = sim.clock().now_us();
        subscribe(&session, "demo/stall/s").expect("a peer's declaration stands");
        let waited_us = sim.clock().now_us() - since;
        assert!(
            (WAIT_US..2 * WAIT_US).contains(&waited_us),
            "CONTROL: the wait is made once, for {waited_us} us (seed {seed:#x})"
        );
        sim.rest(&session);
        assert_eq!(
            told(&peers[1]) - before,
            1,
            "the other peer is told it once (seed {seed:#x})"
        );
        #[cfg(feature = "declaration-refusal-excludes")]
        {
            let _ = kept;
            sim.reads_until(&session, "the refusing face's link to end", || {
                session.faces_up() == 1
            });
        }
        #[cfg(not(feature = "declaration-refusal-excludes"))]
        {
            let before = told(&peers[1]);
            assert_eq!(
                session.undeclare_entity(kept),
                Retraction::Retracted,
                "a peer's retraction one face refused is answered as made (seed {seed:#x})"
            );
            sim.rest(&session);
            assert_eq!(
                told(&peers[1]) - before,
                1,
                "the other peer is told the retraction once (seed {seed:#x})"
            );
            sim.give_room(STAND_IN_AT);
            sim.rest(&session);
            assert_eq!(
                session.faces_up(),
                2,
                "the full face's link stands (seed {seed:#x})"
            );
        }
    });
}
