// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's close does with what it accepted and its link's full stream has not taken: the
//! peer that stopped reading for less than the lease it said, and longer than the link's keep-alive
//! interval, reads all of it once it reads again, whichever holder it waited in, and a peer that
//! never does holds the close for its linger, once however many links the session has. Over the
//! simulated world, whose stream ends hold a bounded number of bytes unread (`Sim::bound_streams`).

use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::{
    GetOf, GetOrder, ListenerAsk, ReplyCallback, SessionDrive, SubscriberSink, WireKey,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{
    beside_the_next_withheld_room, is_turning, speak_beside, turn_beside, write_beside, Beside,
    IpEngine, SetClock, Sim, StandIn, SESSION_HOST, SPOKEN_KEEP_ALIVE, STAND_IN_AT,
};
#[cfg(feature = "link-facts")]
use super::sim::{leave_stream_beside, Leaves};
use super::{client_config, config_zid, warnings, CatchAll, ROUTER_ZID};
#[cfg(feature = "link-facts")]
use crate::CloseReport;
use crate::{CoopConfig, EngineHold};

const KEY: &str = "demo/close/rest";

/// The bytes a stream end holds unread: about two batches of the session's links.
const WINDOW: usize = 2_000;

/// The most puts a link takes before its stream is full.
const MOST: usize = 4_096;

/// How long a put waits for its link's room, so that the one that finds none ends soon. Its peer
/// was silent for as long as a close made after it begins.
const PUT_WAIT_US: u64 = 50_000;
const PUT_WAIT_MS: u64 = PUT_WAIT_US / 1_000;

const LINGER_MS: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64 / 1_000;

/// Where a session that listens does, and the hosts its peers dial from.
const LISTENS_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);
const PEER_HOSTS: [IpAddr; 3] = [
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)),
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)),
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
];

/// The config `config` whose puts wait [`PUT_WAIT_US`], a put given up on leaving its link up.
fn queued(config: CoopConfig) -> CoopConfig {
    CoopConfig {
        tx_queue: TxQueueConf {
            wait_before_close_us: PUT_WAIT_US,
            expiry_keeps_session: true,
            ..config.tx_queue
        },
        ..config
    }
}

/// [`queued`], and the session's peers let it go only after a minute with no whole batch of it read,
/// so one that reads a batch in small parts reads it to its end.
fn queued_for_slow_peers(config: CoopConfig) -> CoopConfig {
    CoopConfig {
        lease_ms: 60_000,
        ..queued(config)
    }
}

/// A session at rest over TCP with a router of `lease_ms`, a stand-in of the world.
fn dialled(sim: &Sim, lease_ms: u64) -> (Rc<StandIn>, EngineHold<IpEngine>) {
    dialled_with(sim, lease_ms, queued)
}

/// [`dialled`], the session of the config `with` makes.
fn dialled_with(
    sim: &Sim,
    lease_ms: u64,
    with: impl FnOnce(CoopConfig) -> CoopConfig,
) -> (Rc<StandIn>, EngineHold<IpEngine>) {
    let router = sim.tcp_stand_in_leasing(STAND_IN_AT, ROUTER_ZID, lease_ms, CatchAll::Held);
    let engine = sim.open_ip(
        sim.config()
            .with(with)
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
    sim.rest(&engine);
    (Rc::new(router), engine)
}

/// A session that listens over TCP at [`LISTENS_AT`], of the config `with` makes.
fn listener(sim: &Sim, with: fn(CoopConfig) -> CoopConfig) -> EngineHold<IpEngine> {
    sim.open_ip(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..with(config)
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{LISTENS_AT}")]),
    )
}

/// [`listener`] at rest with the peers of [`PEER_HOSTS`] that dialled it, stand-ins of the world.
fn listening(
    sim: &Sim,
    with: fn(CoopConfig) -> CoopConfig,
) -> ([Rc<StandIn>; 3], EngineHold<IpEngine>) {
    let engine = listener(sim, with);
    let dialler = sim.dialler();
    let mut zid = 0xc0;
    let peers = PEER_HOSTS.map(|host| {
        zid += 1;
        Rc::new(dialler.tcp(host, LISTENS_AT, zid, WhatAmI::Peer, CatchAll::Held))
    });
    sim.rest(&engine);
    (peers, engine)
}

/// The `n`th put of `bytes` bytes with `opts`: whether the session took it.
fn put(engine: &IpEngine, n: usize, bytes: usize, opts: &PublishOptions<'_>) -> bool {
    let mut value = vec![0x5a; bytes.max(4)];
    value[..4].copy_from_slice(&u32::try_from(n).expect("a few puts").to_le_bytes());
    engine
        .publish_on_wire_all(KEY, &WireKey::literal(), &value, opts)
        .is_ok()
}

fn blocking() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block)
}

/// The numbers of the puts of [`KEY`] the stand-in read.
fn heard(peer: &StandIn) -> Vec<u32> {
    peer.seen(|seen| {
        seen.samples
            .iter()
            .filter(|(key, _)| key == KEY)
            .map(|(_, value)| u32::from_le_bytes(value[..4].try_into().expect("four bytes")))
            .collect()
    })
}

/// Have `peers` read again once the world's clock is `after_ms` past now, in whatever wait of the
/// session's close that falls: a wait for room moves the clock itself, and one for input a
/// millisecond.
fn read_again(sim: &Sim, peers: Vec<Rc<StandIn>>, after_ms: u64) -> Beside {
    sim.turns_beside_waits();
    let clock = sim.clock();
    let at_us = clock.now_us() + after_ms * 1_000;
    let turned = clock.clone();
    sim.beside_stream_waits(move || {
        if !is_turning() {
            turned.advance_ms(1);
            turn_beside();
        }
    });
    sim.beside_each_turn(move || {
        if clock.now_us() >= at_us {
            for peer in &peers {
                peer.thaw();
            }
        }
    })
}

/// Have `peer`, which stopped, read what its stack holds each `every_ms` of the world's clock from now
/// on, until `until_ms`, and stop again: `read_again` first, whose waits run the clock.
fn read_slowly(sim: &Sim, peer: Rc<StandIn>, every_ms: u64, until_ms: u64) -> Beside {
    let clock = sim.clock();
    let from_us = clock.now_us();
    let next_ms = std::cell::Cell::new(every_ms);
    let reads = std::cell::Cell::new(0u8);
    sim.beside_each_turn(move || {
        let now_ms = (clock.now_us() - from_us) / 1_000;
        // The world's schedule turns the peer before this or after, so it reads in two turns.
        match reads.get() {
            0 if now_ms >= next_ms.get() && next_ms.get() <= until_ms => {
                next_ms.set(next_ms.get() + every_ms);
                reads.set(2);
                peer.thaw();
            }
            0 => peer.freeze(),
            left => reads.set(left - 1),
        }
    })
}

/// Have the peer whose stream ends at `at` say each `every_ms` of the world's clock from now on that
/// it lives, whether or not it reads: a node whose program holds the thread that reads while another
/// thread sends its KeepAlives.
fn speaks_on(sim: &Sim, at: SocketAddr, every_ms: u64) -> Beside {
    let clock = sim.clock();
    let next_us = Cell::new(clock.now_us());
    sim.beside_each_turn(move || {
        let now_us = clock.now_us();
        if now_us >= next_us.get() {
            next_us.set(now_us + every_ms * 1_000);
            speak_beside(at);
        }
    })
}

/// What the line of a close says, of a peer it stopped waiting for that lived, where nothing tells what
/// that peer's host has.
#[cfg(all(feature = "link-facts", wz_peer_progress))]
fn untold_line() -> String {
    "nothing tells what the peer's host had acknowledged before the link closed; \
     what it did acknowledge, its program may not have read"
        .to_owned()
}

/// The bytes the one line of `told`, which says nothing else, says the peer's host had not
/// acknowledged.
#[cfg(feature = "link-facts")]
fn said_unacknowledged(told: &[String]) -> u32 {
    let [told] = told else {
        panic!("one line: {told:?}");
    };
    let rest = " bytes the stream took were not acknowledged by the peer's host before the link \
                closed: whether they reach it is not known; \
                what it did acknowledge, its program may not have read";
    let bytes = told.strip_suffix(rest).unwrap_or_else(|| panic!("{told}"));
    bytes.parse().unwrap_or_else(|_| panic!("{told}"))
}

/// The messages and the bytes the one line of `told` says never left.
fn said_left(told: &[String]) -> (u64, u64) {
    let [told] = told else {
        panic!("one line: {told:?}");
    };
    let (told, _) = told.split_once(" never left").expect("what never left");
    let mut numbers = told.split(' ').filter_map(|word| word.parse().ok());
    let (Some(messages), Some(bytes), None) = (numbers.next(), numbers.next(), numbers.next())
    else {
        panic!("the messages and their bytes: {told}");
    };
    (messages, bytes)
}

/// How long the close of `engine` took by the world's clock, in milliseconds.
fn closed_in_ms(clock: &SetClock, engine: &IpEngine) -> u64 {
    let from = clock.now_us();
    SessionDrive::close(engine);
    (clock.now_us() - from) / 1_000
}

/// A peer that stops reading for less than its lease and reads again hears every put the session
/// took, in order, whichever holder the last of them waited in as the session closed: whole frames
/// of the link's ring, many messages of one batch, or the fragments of a put longer than a batch.
/// So where the stop outlasts the link's keep-alive interval, of a lease of a second and of the
/// default one. The CONTROLs are the put its link had no room for, and the peer that read less than
/// all before the close.
/// Turned red by a close that gives up on a stream that takes nothing before its linger
/// (`StreamFlow::close_turn_by` in `wz-runtime-coop`).
#[test]
fn a_peer_that_stops_for_less_than_its_lease_hears_every_put_a_full_link_took() {
    for (lease_ms, stops_ms) in [(1_000, 750), (10_000, 7_000)] {
        for bytes in [700, 4, 3_000] {
            let case = format!("lease {lease_ms}, puts of {bytes}");
            let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
            let (router, engine) = dialled(&sim, lease_ms);
            sim.reset_takes_unread();
            // A put in fragments is taken once its last one is, so the window holds a few of them.
            sim.bound_streams(WINDOW.max(3 * bytes));
            router.freeze();
            let took = (0..MOST)
                .take_while(|&n| put(&engine, n, bytes, &blocking()))
                .count();
            assert!((1..MOST).contains(&took), "CONTROL {case}: {took} taken");
            assert_eq!(engine.faces_up(), 1, "CONTROL {case}: the link stands");
            assert!(heard(&router).is_empty(), "CONTROL {case}");
            let _beside = read_again(&sim, vec![Rc::clone(&router)], stops_ms);
            let took_ms = closed_in_ms(&sim.clock(), &engine);
            router.thaw();
            sim.turns_to_rest();
            let sent: Vec<u32> = (0..).take(took).collect();
            assert_eq!(heard(&router), sent, "{case}, closed in {took_ms} ms");
            assert!(
                (stops_ms..LINGER_MS).contains(&took_ms),
                "CONTROL {case}: closed in {took_ms} ms"
            );
        }
    }
}

/// As above for puts of every priority, which each wait in a lane of their own where the build has
/// them: each priority's puts are heard in order, and none is lost.
/// Turned red as the one above.
#[test]
fn a_full_links_puts_of_every_priority_are_heard() {
    const BANDS: [Priority; 3] = [Priority::RealTime, Priority::Data, Priority::Background];
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (router, engine) = dialled(&sim, 10_000);
    sim.reset_takes_unread();
    sim.bound_streams(WINDOW);
    router.freeze();
    let mut took: Vec<u32> = Vec::new();
    for n in 0..MOST {
        let opts = blocking().with_priority(BANDS[n % BANDS.len()]);
        if !put(&engine, n, 700, &opts) {
            break;
        }
        took.push(u32::try_from(n).expect("a few puts"));
    }
    assert!((1..MOST).contains(&took.len()), "CONTROL: {}", took.len());
    let _beside = read_again(&sim, vec![Rc::clone(&router)], 7_000);
    let took_ms = closed_in_ms(&sim.clock(), &engine);
    router.thaw();
    sim.turns_to_rest();
    let mut all = heard(&router);
    all.sort_unstable();
    assert_eq!(all, took, "closed in {took_ms} ms");
}

/// A peer that stopped before its session closed is let go of a lease after it stopped, which the
/// close waits the rest of: a put that waited for it for most of the lease leaves the close little,
/// and one of which the lease is over leaves it nothing. The CONTROL is the peer that read again
/// after the put gave up, which has the whole lease from the close on.
/// Turned red by a close that counts its peers' silence from its first turn
/// (`Session::tell_silences`), or by one that takes the rest of a peer that read since for its silence
/// (`PeerProgress::rests_for_us`).
#[cfg(all(wz_peer_progress, wz_runtime_link_owes))]
#[test]
fn a_peer_that_stopped_before_the_close_is_waited_for_from_there() {
    // The lease, how long the put waited, how long the program did nothing after, whether the peer
    // read meanwhile, and how long the close is to take.
    for (lease_ms, put_ms, idle_ms, reads, holds_ms) in [
        (10_000, 5_000, 0, false, 5_000),
        (1_000, 500, 0, false, 500),
        (1_000, 50, 0, false, 950),
        (10_000, 50, 4_000, false, 5_950),
        (1_000, 50, 2_000, false, 0),
        (1_000, 500, 0, true, 1_000),
    ] {
        let case = format!("lease {lease_ms}, a put of {put_ms}, {idle_ms} after, reads {reads}");
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, engine) = dialled_with(&sim, lease_ms, |config| {
            let mut config = queued(config);
            config.tx_queue.wait_before_close_us = put_ms * 1_000;
            config
        });
        sim.reset_takes_unread();
        sim.bound_streams(WINDOW);
        router.freeze();
        let clock = sim.clock();
        let from_us = clock.now_us();
        let took = (0..MOST)
            .take_while(|&n| put(&engine, n, 700, &blocking()))
            .count();
        assert!((1..MOST).contains(&took), "CONTROL {case}: {took} taken");
        let waited_ms = (clock.now_us() - from_us) / 1_000;
        assert_eq!(waited_ms, put_ms, "CONTROL {case}: the last put waited");
        clock.advance_ms(idle_ms);
        if reads {
            router.thaw();
            sim.turns_to_rest();
            router.freeze();
        }
        assert_eq!(engine.faces_up(), 1, "CONTROL {case}: the link stands");
        let _beside = read_again(&sim, vec![], 0);
        let took_ms = closed_in_ms(&clock, &engine);
        assert!(
            (holds_ms..holds_ms + 10).contains(&took_ms),
            "{case}: closed in {took_ms} ms"
        );
    }
}

/// Scene A of a close behind a full link: a put that may not be dropped waited in vain for a peer that
/// takes nothing and says all the while that it lives, for longer than the lease the peer said and for
/// less, and the close behind it waits for the peer all the same: every put the session took reaches
/// it, and the Close behind them, or the end of the stream alone in a build whose links keep no Close
/// for a ring that is full (`close-tells-peers`). The CONTROLs are that wait and the link, which stands after it.
/// The session opened long after its clock began to count, as on a host.
/// Turned red by a close that reads when its peer last spoke on its clock's own epoch and not on its
/// session's (`Session::tell_silences`), which counts the peer's silence from the last byte it took, or
/// by one that takes a peer for silent whose words the put's wait read ahead and no step read since.
#[test]
fn scene_a_a_close_behind_a_refused_put_waits_for_a_peer_that_speaks() {
    const HOST_UP_MS: u64 = 1_000_000;
    const PUT_MS: u64 = 5_000;
    const STOPS_MS: u64 = 2_000;
    const SPEAKS_EACH_MS: u64 = 200;
    let leases = [1_000, 4_000, 10_000];
    for (lease_ms, steps) in leases
        .iter()
        .flat_map(|&lease| [(lease, true), (lease, false)])
    {
        let case = format!("lease {lease_ms}, steps {steps}");
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        sim.clock().advance_ms(HOST_UP_MS);
        let (router, engine) = dialled_with(&sim, lease_ms, |config| {
            let mut config = queued_for_slow_peers(config);
            config.tx_queue.wait_before_close_us = PUT_MS * 1_000;
            config
        });
        sim.reset_takes_unread();
        sim.bound_streams(WINDOW);
        router.freeze();
        if !steps {
            // Inside the wait of the put that is refused: shortly before its end where that is the
            // put's whole wait. A send that waits in its call has its lease's share of it alone,
            // which this world spends whole behind what runs beside it, so no time passes there.
            let passes_ms = if cfg!(wz_in_place) {
                0
            } else {
                PUT_MS - SPEAKS_EACH_MS
            };
            let within = sim.clock();
            sim.beside_withheld_room(move || {
                within.advance_ms(passes_ms);
                speak_beside(STAND_IN_AT);
            });
        }
        let clock = sim.clock();
        let from_us = clock.now_us();
        let took = (0..MOST)
            .take_while(|&n| put(&engine, n, 700, &blocking()))
            .count();
        assert!((1..MOST).contains(&took), "CONTROL {case}: {took} taken");
        let waited_ms = (clock.now_us() - from_us) / 1_000;
        // A send that waits in its call waits no longer than its session's lease leaves it.
        let whole = if cfg!(wz_in_place) { 1 } else { PUT_MS };
        assert!(
            (whole..=PUT_MS).contains(&waited_ms),
            "CONTROL {case}: the last put waited {waited_ms} ms"
        );
        // The session's reader hears the peer as the put gives up, or nothing reads before the close
        // what the peer said in the put's wait but the wait itself.
        let _speaks = speaks_on(&sim, STAND_IN_AT, SPEAKS_EACH_MS);
        if steps {
            turn_beside();
            SessionDrive::step_once(&*engine, 0).expect("the session steps");
        }
        assert_eq!(engine.faces_up(), 1, "CONTROL {case}: the link stands");
        let _reads = read_again(&sim, vec![Rc::clone(&router)], STOPS_MS);
        let took_ms = closed_in_ms(&clock, &engine);
        router.thaw();
        sim.turns_to_rest();
        let sent: Vec<u32> = (0..).take(took).collect();
        assert_eq!(heard(&router), sent, "{case}, closed in {took_ms} ms");
        if cfg!(feature = "close-tells-peers") {
            assert!(
                router.seen(|seen| seen.read_a_close),
                "{case}, closed in {took_ms} ms"
            );
        } else {
            assert!(router.ended(), "{case}, closed in {took_ms} ms");
        }
        assert!(
            (STOPS_MS..LINGER_MS).contains(&took_ms),
            "{case}: closed in {took_ms} ms"
        );
    }
}

/// The tokens of scene B: more than a link's batches hold. A build that sends each declaration as it is
/// made (`wz_told_at_once`) refuses one its link has no room for, and holds none.
#[cfg(all(feature = "liveliness", not(wz_told_at_once)))]
const TOKENS: usize = 60;

/// The tokens the stand-in was told.
#[cfg(all(
    feature = "liveliness",
    any(feature = "link-facts", not(wz_told_at_once))
))]
fn tokens_told(peer: &StandIn) -> usize {
    peer.seen(|seen| {
        let changes = seen.entity_changes.iter();
        changes.filter(|(change, _)| *change == "token").count()
    })
}

/// Scene B: the session's link, whose peer said the lease `lease_ms`, takes no more, and [`TOKENS`]
/// tokens declared behind it wait in the session, which its program's steps drive where `driven`. A
/// send waits `wait_ms` for room, short beside every wait of the close. The peer, the session, and the puts the
/// link took.
#[cfg(all(feature = "liveliness", not(wz_told_at_once)))]
fn tokens_behind_a_full_link(
    sim: &Sim,
    lease_ms: u64,
    wait_ms: u64,
    driven: bool,
) -> (Rc<StandIn>, EngineHold<IpEngine>, Vec<u32>) {
    let (router, engine) = dialled_with(sim, lease_ms, |config| {
        let mut config = queued_for_slow_peers(config);
        config.tx_queue.wait_before_close_us = wait_ms * 1_000;
        config
    });
    if driven {
        engine.driven_by_program();
    }
    sim.reset_takes_unread();
    sim.bound_streams(WINDOW);
    // The rests of the close between two looks at the link pass the time.
    sim.spend_idle_waits();
    router.freeze();
    let took = (0..MOST)
        .take_while(|&n| put(&engine, n, 700, &blocking()))
        .count();
    assert!((1..MOST).contains(&took), "CONTROL: {took} taken");
    for nth in 0..TOKENS {
        let key = format!("demo/close/token/{nth}");
        engine
            .declare_entity_on_wire(&key, WireKey::literal(), None, ListenerAsk::token(()))
            .expect("a session refuses no token");
    }
    assert_eq!(engine.faces_up(), 1, "CONTROL: the link stands");
    (router, engine, (0..).take(took).collect())
}

/// Scene B of a close behind a full link: the tokens declared behind it reach the peer once it reads
/// again, and the Close behind them, though that is long past the wait of a send for room and, of a peer
/// that says that it lives, past the lease it said: whoever drives the session, and with nothing said in
/// the log, since nothing was lost.
/// Turned red by a close that waits for what the session holds as long as a send does
/// (`Session::close_wait_us`), by one that ends a link the last writes waited for
/// (`Session::drain_links`), or by one that says it lost what it did not (`Session::leave_unwritten`).
#[cfg(all(feature = "liveliness", not(wz_told_at_once)))]
#[test]
fn scene_b_a_close_tells_every_token_behind_a_full_link() {
    // The lease the peer said, the wait of a send, when the peer reads again, and whether it says
    // meanwhile that it lives.
    let peers = [
        (4_000, PUT_WAIT_MS, 2_000, false),
        (1_000, 500, 3_000, true),
    ];
    for (peer, driven) in peers.iter().flat_map(|peer| [(peer, false), (peer, true)]) {
        let &(lease_ms, wait_ms, stops_ms, speaks) = peer;
        let case = format!("driven {driven}, lease {lease_ms}");
        warnings::keep();
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, engine, puts) = tokens_behind_a_full_link(&sim, lease_ms, wait_ms, driven);
        let _speaks = speaks.then(|| speaks_on(&sim, STAND_IN_AT, 200));
        let _reads = read_again(&sim, vec![Rc::clone(&router)], stops_ms);
        let _ = warnings::take_of_links();
        let took_ms = closed_in_ms(&sim.clock(), &engine);
        let told = warnings::take_of_links();
        sim.turns_to_rest();
        let of = format!("{case}, closed in {took_ms} ms");
        assert_eq!(heard(&router), puts, "{of}");
        assert_eq!(tokens_told(&router), TOKENS, "{of}");
        // A link of one record that a frame holds keeps no Close behind it in a build without
        // `close-tells-peers`, whose peer reads the stream's end.
        if cfg!(any(
            feature = "close-tells-peers",
            not(feature = "tx-lend-only")
        )) {
            assert!(router.seen(|seen| seen.read_a_close), "{of}");
        } else {
            assert!(router.ended(), "{of}");
        }
        assert!((stops_ms..LINGER_MS).contains(&took_ms), "{of}");
        assert_eq!(told, Vec::<String>::new(), "{of}");
    }
}

/// A close behind a full link that is owed tokens sleeps until the link's stack takes bytes, and looks
/// at it between to hear whether its peer lives alone, a fixed number of times in the lease that peer
/// said: no more often for a peer that reads again after six times as long. The CONTROLs are the tokens,
/// told once it reads, and that the close waited for that. The session's waits are told that it closes
/// ahead of the first of its own, as the program's clock may stand until it returns. Turned red by a rest
/// that ends at a look where the link's room is named (`Session::rest_for_room`), by one that names none,
/// or by a close that tells its waits nothing (`LinkWaits::close_began`).
#[cfg(all(feature = "liveliness", wz_window_waits, not(wz_told_at_once)))]
#[test]
fn a_close_sleeps_for_its_full_links_room_and_does_not_look_for_it() {
    const LEASE_MS: u64 = 4_000;
    /// The looks the silence of a peer is heard by in its lease, and the few at the room that came.
    const MOST_LOOKS: usize = 64 + 8;
    for driven in [false, true] {
        for stops_ms in [500, 3_000] {
            let case = format!("driven {driven}, read again after {stops_ms} ms");
            let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
            let (router, engine, _) =
                tokens_behind_a_full_link(&sim, LEASE_MS, PUT_WAIT_MS, driven);
            let _reads = read_again(&sim, vec![Rc::clone(&router)], stops_ms);
            let _ = sim.take_waits();
            let took_ms = closed_in_ms(&sim.clock(), &engine);
            assert_eq!(sim.close_told_after(), Some(0), "{case}");
            let waits = sim.take_waits();
            sim.turns_to_rest();
            assert_eq!(tokens_told(&router), TOKENS, "CONTROL: {case}");
            assert!(
                took_ms >= stops_ms,
                "CONTROL: {case}, closed in {took_ms} ms"
            );
            let looks = engine.takes.last_looks.load(Ordering::Relaxed);
            assert!(looks <= MOST_LOOKS, "{case}: {looks} looks");
            let asked = waits.len();
            assert!(asked <= MOST_LOOKS, "{case}: {asked} waits asked");
        }
    }
}

/// A close whose links hold what they took and are owed nothing past it sleeps in the drain until a
/// link's stack takes bytes, and looks at the links between to hear of their peers alone, a fixed number
/// of times in the lease: no more often for a peer that reads again after six times as long. The CONTROLs
/// are the drain, which waited, the close, which waited for the peer, and the puts, all heard.
/// Turned red by a drain that looks at its links each millisecond
/// (`wz_runtime_coop::faces::drain_closes`).
#[test]
fn a_drain_sleeps_for_its_full_links_room_and_does_not_look_for_it() {
    const LEASE_MS: u64 = 4_000;
    const MOST_LOOKS: usize = 64 + 8;
    for stops_ms in [500, 3_000] {
        let case = format!("read again after {stops_ms} ms");
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, engine) = dialled(&sim, LEASE_MS);
        sim.reset_takes_unread();
        sim.bound_streams(SIP);
        router.freeze();
        assert!(put(&engine, 0, LONG, &blocking()), "CONTROL {case}");
        let _reads = read_again(&sim, vec![Rc::clone(&router)], stops_ms);
        let _ = sim.take_waits();
        let took_ms = closed_in_ms(&sim.clock(), &engine);
        let asked = sim.take_waits().len();
        sim.turns_to_rest();
        assert_eq!(heard(&router), [0], "CONTROL {case}");
        assert!(
            (stops_ms..LINGER_MS).contains(&took_ms),
            "CONTROL {case}: closed in {took_ms} ms"
        );
        let waits = engine.takes.drain_waits.load(Ordering::Relaxed);
        assert!(waits > 0, "CONTROL {case}: nothing drained");
        // The put reaches the peer in as many reads as its window fits in it.
        let most = MOST_LOOKS + LONG / SIP;
        assert!(waits <= most, "{case}: {waits} waits of the drain");
        assert!(asked <= 2 * most, "{case}: {asked} waits asked");
    }
}

/// A peer that has more to send than its stream end holds before it reads on is read as its bytes come
/// while the session's close waits for that link's room: it sends them all at once, and not a part each
/// time the close looks at the links. The CONTROL is the put it reads once it sent them.
/// Turned red by a drain that waits for its links' room alone where its own thread reads the peers
/// (`DrainRest::of`).
#[test]
fn a_drain_reads_a_peer_that_sends_before_it_reads_on() {
    const LEASE_MS: u64 = 16_000;
    const SENDS: usize = 8 * SIP;
    /// Half the time between two looks at a peer of that lease.
    const WITHIN_MS: u64 = LEASE_MS / 64 / 2;
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (router, engine) = dialled(&sim, LEASE_MS);
    sim.reset_takes_unread();
    sim.bound_streams(SIP);
    router.freeze();
    assert!(put(&engine, 0, LONG, &blocking()), "CONTROL");
    let _runs = read_again(&sim, vec![], 0);
    let (reads_on, sent) = (Rc::clone(&router), Cell::new(0));
    let _sends = sim.beside_each_turn(move || {
        while sent.get() < SENDS
            && write_beside(
                STAND_IN_AT,
                &[SPOKEN_KEEP_ALIVE[sent.get() % SPOKEN_KEEP_ALIVE.len()]],
            ) == 1
        {
            sent.set(sent.get() + 1);
        }
        if sent.get() == SENDS {
            reads_on.thaw();
        }
    });
    let took_ms = closed_in_ms(&sim.clock(), &engine);
    sim.turns_to_rest();
    assert_eq!(heard(&router), [0], "CONTROL: closed in {took_ms} ms");
    assert!(took_ms < WITHIN_MS, "closed in {took_ms} ms");
}

/// Run `beside` inside each wait for room from here on that finds none, before it spends its bound.
fn each_wait_for_room(beside: Rc<dyn Fn()>) {
    beside_the_next_withheld_room(move || {
        beside();
        each_wait_for_room(beside);
    });
}

/// A peer that speaks without pause behind a full link, and reads on only three seconds into the close,
/// reads every byte though the session's clock stands still, as a program's does that waits in its
/// close: what it says ends each wait early, and the close counts what the wait took. The CONTROLs are
/// that clock, which stood, and the time the host told, which is the peer's own.
/// Turned red by a close that counts a wait something ended as a look
/// (`wz_runtime_coop::session_drive::RestClock`): it gives up on the peer after one second.
#[test]
fn a_drain_over_a_standing_clock_gives_up_on_no_peer_that_speaks_on() {
    const READS_AT_US: u64 = 3_000_000;
    const SPOKEN_US: u64 = 100;
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (router, engine) = dialled(&sim, 30_000);
    sim.reset_takes_unread();
    sim.bound_streams(SIP);
    router.freeze();
    assert!(put(&engine, 0, LONG, &blocking()), "CONTROL");
    let clock = sim.clock();
    let from_us = clock.now_us();
    let _ = Sim::host_tells(0);
    let (reads_on, now_us) = (Rc::clone(&router), Rc::new(Cell::new(0)));
    let told_us = Rc::clone(&now_us);
    each_wait_for_room(Rc::new(move || {
        told_us.set(Sim::host_tells(SPOKEN_US));
        speak_beside(STAND_IN_AT);
        if told_us.get() >= READS_AT_US {
            reads_on.thaw();
            turn_beside();
        }
    }));
    SessionDrive::close(&*engine);
    let took_us = now_us.get();
    assert_eq!(
        clock.now_us(),
        from_us,
        "CONTROL: the session's clock stood"
    );
    router.thaw();
    sim.turns_to_rest();
    assert_eq!(heard(&router), [0], "the host told {took_us} us");
    assert!(
        (READS_AT_US..LINGER_MS * 1_000).contains(&took_us),
        "CONTROL: the close took {took_us} us"
    );
}

/// A peer that says once while the close sleeps that it lives, and then falls silent, is waited for the
/// lease it said from there, and not from the look that heard of it: past the lease by the part of it between two
/// such looks at most. The CONTROL is that what it said moved the close's end. Turned red by a rest for
/// room bounded at the end of the lease alone (`Session::look_at_owed`).
#[cfg(all(
    feature = "liveliness",
    wz_window_waits,
    wz_peer_progress,
    not(wz_told_at_once)
))]
#[test]
fn a_peer_that_falls_silent_while_the_close_sleeps_is_waited_for_its_lease_from_there() {
    const LEASE_MS: u64 = 4_000;
    const SPEAKS_AT_MS: u64 = 1_000;
    /// The looks the close ends in, past the part of the lease between two at the peer.
    const LOOKS_MS: u64 = 30;
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (_router, engine, _) = tokens_behind_a_full_link(&sim, LEASE_MS, PUT_WAIT_MS, false);
    let _runs = read_again(&sim, vec![], 0);
    let clock = sim.clock();
    let speaks_us = clock.now_us() + SPEAKS_AT_MS * 1_000;
    let spoke = Cell::new(false);
    let _speaks = sim.beside_each_turn(move || {
        if clock.now_us() >= speaks_us && !spoke.replace(true) {
            speak_beside(STAND_IN_AT);
        }
    });
    let took_ms = closed_in_ms(&sim.clock(), &engine);
    assert!(took_ms > LEASE_MS + LEASE_MS / 8, "CONTROL: {took_ms} ms");
    let most_ms = SPEAKS_AT_MS + LEASE_MS + LEASE_MS / 64 * 2 + LOOKS_MS;
    assert!(took_ms <= most_ms, "closed in {took_ms} ms, past {most_ms}");
}

/// The tokens a link was not told are counted as the close lets go of the session's rows whether the link's
/// send place is free then or another holds it, as the send a close is made below does, and once: a count
/// after it finds none. The CONTROL is the free place. Turned red by a count that passes a held link over
/// (`Session::count_untold_links`), or that a close finished later makes again
/// (`EngineHalf::untold_counted`).
#[cfg(all(
    feature = "link-facts",
    feature = "listen",
    feature = "liveliness",
    feature = "query",
    feature = "queryable",
    feature = "std",
    feature = "threads",
    debug_assertions,
    wz_face_places,
    not(wz_told_at_once)
))]
#[test]
fn what_a_held_link_was_not_told_is_counted_as_a_free_ones_is() {
    let counted = |held: bool| {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (_router, engine, _) = tokens_behind_a_full_link(&sim, 4_000, PUT_WAIT_MS, false);
        let before = engine.messages_lost_on_the_books();
        let count = || engine.count_untold_links(&mut crate::engine::HoldersWait::new());
        if held {
            (engine.holding_the_send_place_of(0, count)).expect("the place holds the link");
        } else {
            count();
        }
        let once = engine.messages_lost_on_the_books() - before;
        count();
        (once, engine.messages_lost_on_the_books() - before)
    };
    let free = counted(false);
    assert_ne!(free.0, 0, "CONTROL: some were not told");
    assert_eq!(free.0, free.1, "CONTROL: once");
    assert_eq!(counted(true), free);
}

/// The whole close waits for its peer once, for the linger of a link's close, whatever the session holds
/// for it past the link: a peer that says all the while that it lives and reads nothing is let go of
/// then, and one that says nothing once the lease it said is over, sooner. Each time the log says what was
/// left. Turned red by a drain that waits its linger past the last writes (`Session::drain_links`),
/// by last writes that wait on for a silent peer (`Session::look_at_owed`), or by a drain that counts
/// that silence anew (`Session::tell_owed_silent`).
#[cfg(all(feature = "liveliness", not(wz_told_at_once)))]
#[test]
fn a_close_waits_once_for_what_the_session_and_its_link_hold() {
    const LEASE_MS: u64 = 4_000;
    /// The looks either wait ends in.
    const LOOKS_MS: u64 = 20;
    for (driven, speaks) in [(false, true), (true, true), (false, false), (true, false)] {
        let case = format!("driven {driven}, speaks {speaks}");
        warnings::keep();
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, engine, took) = tokens_behind_a_full_link(&sim, LEASE_MS, PUT_WAIT_MS, driven);
        #[cfg(not(feature = "link-facts"))]
        let _ = took;
        let _speaks = speaks.then(|| speaks_on(&sim, STAND_IN_AT, 200));
        let _runs = read_again(&sim, vec![], 0);
        let _ = warnings::take_of_links();
        let took_ms = closed_in_ms(&sim.clock(), &engine);
        let told = warnings::take_of_links();
        let of = format!("{case}, closed in {took_ms} ms, told {told:?}");
        assert_eq!(tokens_told(&router), 0, "CONTROL: {of}");
        let holds_ms = if speaks { LINGER_MS } else { LEASE_MS };
        let waited = holds_ms - PUT_WAIT_MS..holds_ms + LOOKS_MS;
        assert!(waited.contains(&took_ms), "{of}");
        // A build whose links count nothing says apart what the session held and what the link did.
        #[cfg(not(feature = "link-facts"))]
        {
            let left = told
                .iter()
                .filter(|line| line.contains("the close left 1 links"));
            assert_eq!(left.count(), 1, "{of}");
        }
        #[cfg(feature = "link-facts")]
        {
            let (took, tokens) = (took.len() as u64, TOKENS as u64);
            let reached = WINDOW as u64 / 700 + 1;
            let (left, _) = said_left(&told);
            assert!(
                (tokens + took - reached..=tokens + took).contains(&left),
                "{took} puts taken: {of}"
            );
        }
    }
}

/// A peer that never reads again holds the close of a link that owes it puts for the lease it said,
/// and for the linger where that is the shorter, as one does that has every byte.
/// Turned red by a close that waits its linger for a rest whatever the peer's lease says, or by one
/// that gives up on a rest sooner (`StreamFlow::done_by_us` in `wz-runtime-coop`).
#[test]
fn a_peer_that_reads_no_more_holds_a_full_links_close_for_its_lease() {
    for (lease_ms, holds_ms) in [(1_000, 1_000), (30_000, LINGER_MS)] {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, engine) = dialled(&sim, lease_ms);
        sim.reset_takes_unread();
        sim.bound_streams(WINDOW);
        router.freeze();
        let took = (0..MOST)
            .take_while(|&n| put(&engine, n, 700, &blocking()))
            .count();
        assert!((1..MOST).contains(&took), "CONTROL: {took} taken");
        let _beside = read_again(&sim, vec![], 0);
        let took_ms = closed_in_ms(&sim.clock(), &engine);
        assert!(
            (holds_ms - PUT_WAIT_MS..holds_ms + 10).contains(&took_ms),
            "lease {lease_ms}: closed in {took_ms} ms"
        );
    }
}

/// A close that gives up on its peer says in the library's log how much never left: every byte of the
/// puts its link took past what the peer's stack holds. One whose peer reads to its end says nothing.
/// The CONTROL is the count of the puts, more than the peer's stack holds.
/// Turned red by a warning that says no number, or by a close that says what its ring held after it
/// let go of it (`StreamFlow::close_turn_by` in `wz-runtime-coop`).
#[test]
fn a_close_that_gives_up_says_how_much_never_left() {
    const PUT: usize = 700;
    for reads_again in [false, true] {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        warnings::keep();
        let (router, engine) = dialled(&sim, 1_000);
        sim.reset_takes_unread();
        sim.bound_streams(WINDOW);
        router.freeze();
        let took = (0..MOST)
            .take_while(|&n| put(&engine, n, PUT, &blocking()))
            .count();
        assert!(took * PUT > WINDOW, "CONTROL: {took} taken");
        let reads = if reads_again {
            vec![Rc::clone(&router)]
        } else {
            vec![]
        };
        let _beside = read_again(&sim, reads, 100);
        let _ = warnings::take_of_links();
        let took_ms = closed_in_ms(&sim.clock(), &engine);
        let told = warnings::take_of_links();
        if reads_again {
            assert_eq!(told, Vec::<String>::new(), "a peer that read all");
            continue;
        }
        let (messages, bytes) = said_left(&told);
        assert!(messages > 0, "closed in {took_ms} ms: {told:?}");
        assert!(
            bytes as usize + WINDOW >= took * PUT,
            "{took} puts taken: {told:?}"
        );
    }
}

/// A close that gives up on a peer that reads nothing says in its one line every message its session
/// counts lost, a droppable put kept for the next to take the link's place among them, which a full link
/// then had no room for: its caller was told that it was sent, and the session's counts are read no more
/// once it is closed. CONTROL: the same close with no such put says one fewer.
/// Turned red by a put kept so that the close lets go of uncounted, or counts and leaves out of its line
/// (`Session::count_what_stays`, `EngineState::say_never_left`).
#[cfg(all(feature = "link-facts", wz_lays_puts))]
#[test]
fn a_close_that_gives_up_says_a_put_kept_for_the_links_place_with_the_rest() {
    let said = [false, true].map(|keeps| {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        warnings::keep();
        let (router, engine) = dialled_with(&sim, 1_000, |config| {
            let mut config = queued(config);
            config.tx_queue.wait_before_drop_us = 0;
            config
        });
        sim.reset_takes_unread();
        sim.bound_streams(WINDOW);
        router.freeze();
        let took = (0..MOST)
            .take_while(|&n| put(&engine, n, 700, &blocking()))
            .count();
        assert!((1..MOST).contains(&took), "CONTROL: {took} taken");
        if keeps {
            let droppable = blocking().with_congestion_control(CongestionControl::Drop);
            let kept = engine.holding_the_send_place_of(0, || put(&engine, took, 700, &droppable));
            assert_eq!(kept, Some(true), "answered as sent with the place held");
        }
        let (told, counted) = closed_and_told(&sim, &engine);
        let (messages, _) = said_left(&told);
        assert_eq!(messages, counted, "kept {keeps}: {told:?}");
        messages
    });
    assert_eq!(
        said[1],
        said[0] + 1,
        "the kept put is one of them: {said:?}"
    );
}

/// A droppable put longer than a batch that its link had no room to take whole is its sender's drop, and
/// counted lost as it was cut: what its link took of it and never wrote is then no message's that never
/// left, so the close that lets go of it says no line, and its report tells no byte. The CONTROLs are the
/// one message the cut counts, none the close adds, and that the close let go of a part of it unwritten.
/// Turned red by a report that tells the bytes of a part whose message no one told it of
/// (`LostFrames::add` in `wz-session-core`).
#[cfg(all(
    feature = "link-facts",
    feature = "session-counts",
    feature = "std",
    wz_runtime_link_owes
))]
#[test]
fn a_close_says_nothing_of_the_rest_of_a_put_cut_for_room() {
    for driven in [false, true] {
        warnings::keep();
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, engine) = dialled_with(&sim, 1_000, |config| {
            let mut config = queued(config);
            config.tx_queue.wait_before_drop_us = 0;
            config
        });
        if driven {
            engine.driven_by_program();
        }
        sim.reset_takes_unread();
        sim.bound_streams(WINDOW);
        router.freeze();
        let droppable = blocking().with_congestion_control(CongestionControl::Drop);
        let _ = put(&engine, 0, 4 * WINDOW, &droppable);
        assert_eq!(engine.messages_lost_on_the_books(), 1, "CONTROL: it is cut");
        let frames = engine.frames_lost_on_the_books();
        let (told, counted) = closed_and_told(&sim, &engine);
        assert_eq!(counted, 0, "CONTROL: {told:?}");
        assert_ne!(
            engine.frames_lost_on_the_books(),
            frames,
            "CONTROL: a part of it was let go of"
        );
        assert_eq!(told, Vec::<String>::new(), "driven {driven}");
        assert_eq!(
            engine.close_report(),
            CloseReport::Over(Default::default()),
            "driven {driven}"
        );
    }
}

/// The lines of a close beside those of its links, and the messages the session's books count lost: once
/// its close is over.
#[cfg(feature = "link-facts")]
fn closed_and_told(sim: &Sim, engine: &IpEngine) -> (Vec<String>, u64) {
    let _ = warnings::take_of_links();
    let before = engine.messages_lost_on_the_books();
    assert_eq!(engine.close_report(), CloseReport::Stands, "CONTROL: open");
    SessionDrive::close(engine);
    sim.turns_to_rest();
    let told = warnings::take_of_links();
    reports_as_told(engine, &told);
    (told, engine.messages_lost_on_the_books() - before)
}

/// The report of the close of `engine` holds the numbers of the line `told` of it, and none where no line
/// was said; a second close tells them again, and says no second line.
/// Turned red by a record the log's line takes with it (`EngineState::left_by_the_close`).
#[cfg(feature = "link-facts")]
fn reports_as_told(engine: &IpEngine, told: &[String]) {
    let report = engine.close_report();
    let CloseReport::Over(left) = report else {
        panic!("{report:?} once the close is over: {told:?}");
    };
    let line = wz_session_core::link::CloseLeft {
        never_left: left.messages.into(),
        of: "messages",
        bytes: left.bytes,
        unacknowledged: left.unacknowledged,
        session_closed: true,
    };
    let lines = Vec::from_iter((!line.is_none()).then(|| line.to_string()));
    assert_eq!(told, lines, "{left:?}");
    SessionDrive::close(engine);
    assert_eq!(engine.close_report(), report, "told again");
    assert_eq!(warnings::take_of_links(), Vec::<String>::new());
}

/// The counts of a session keep what the peer's host of each link that went did not acknowledge of what
/// the link's stream took, however the link ended while the session stood: by its peer's silence past the
/// lease, by the peer's Close, by the end of the peer's stream and by its reset. None of it is a message
/// lost, as nothing tells whether those bytes reached the peer, and a link over a stack that counts none
/// has the count read as unread from then on. The CONTROLs are that the puts were taken, and a peer whose
/// host acknowledged each byte, which counts none. Turned red by a count not kept as the link is let go of
/// (`LinkSupervisor::retire_ended` in `wz-runtime-coop`), or by one that leaves out a stack that counts
/// none because its peer left first (`StreamFlow::unacknowledged` there).
#[cfg(feature = "session-counts")]
#[test]
fn the_counts_keep_what_no_peers_host_acknowledged_of_the_links_that_went() {
    const LEASE_MS: u64 = 4_000;
    const PUTS: usize = 8;
    const UNREAD: u64 = wz_capi_port::SessionCounts::UNREAD;
    let ways = [
        None,
        Some(Leaves::CloseThenEnd),
        Some(Leaves::End),
        Some(Leaves::Reset),
    ];
    let hears = [
        Acknowledged::All,
        Acknowledged::Nothing,
        #[cfg(wz_peer_progress)]
        Acknowledged::Untold,
    ];
    let mut wrong = Vec::new();
    for (leaves, hears) in ways
        .into_iter()
        .flat_map(|leaves| hears.map(|hears| (leaves, hears)))
    {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        sim.reset_takes_unread();
        let engine = listener(&sim, queued);
        if hears != Acknowledged::All {
            sim.lose_acknowledgements();
        }
        #[cfg(wz_peer_progress)]
        if hears == Acknowledged::Untold {
            sim.count_nothing_of_peers();
        }
        let counted = || {
            let counts = wz_capi_port::SessionApi::session_counts(&*engine);
            counts.expect("an open session").bytes_unacknowledged
        };
        assert_eq!(counted(), 0, "CONTROL: no link went");
        let dialler = sim.dialler().leasing(LEASE_MS);
        let mut before = 0;
        // One link behind the other, so that the count of the second goes on from the first's.
        for (host, zid) in [(PEER_HOSTS[0], 0xc1), (PEER_HOSTS[1], 0xc2)] {
            let peer = dialler.tcp(host, LISTENS_AT, zid, WhatAmI::Peer, CatchAll::Held);
            sim.rest(&engine);
            assert_eq!(engine.faces_up(), 1, "CONTROL: {host} is linked");
            let at = sim.dialled_from(host, LISTENS_AT).expect("it dialled");
            peer.freeze();
            for n in 0..PUTS {
                assert!(put(&engine, n, 700, &blocking()), "CONTROL: put {n}");
            }
            let lost = engine.messages_lost_on_the_books();
            match leaves {
                None => sim.advance_ms(LEASE_MS + 1),
                Some(leaves) => leave_stream_beside(at, leaves),
            }
            sim.reads_until(&engine, "the link's end", || engine.faces_up() == 0);
            let now = counted();
            let kept = match hears {
                Acknowledged::All => now == 0,
                // The puts in their frames, and what the session says of itself beside them.
                Acknowledged::Nothing => {
                    let more = now.wrapping_sub(before);
                    (PUTS as u64 * 700..PUTS as u64 * 800).contains(&more)
                }
                #[cfg(wz_peer_progress)]
                Acknowledged::Untold => now == UNREAD,
            };
            let lost = engine.messages_lost_on_the_books() - lost;
            if !kept || lost != 0 {
                wrong.push(format!(
                    "{host}, {leaves:?}, acknowledged {hears:?}: {before} then {now}, lost {lost}"
                ));
            }
            before = now;
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// How a close's wait for a peer that reads nothing comes to an end.
#[cfg(feature = "link-facts")]
#[derive(Clone, Copy, Debug)]
enum WaitEnds {
    /// The peer says nothing for the lease it said.
    Lease,
    /// The peer's stream ends in the close's first second.
    Stream,
    /// The peer says that it lives, for the whole of the linger.
    Linger,
}

/// Have the wait of a close for the peer at `STAND_IN_AT` end as `ends` says, a stream's end half a
/// second from now.
#[cfg(feature = "link-facts")]
fn ends_so(sim: &Sim, ends: WaitEnds) -> Option<Beside> {
    let clock = sim.clock();
    let ends_us = clock.now_us() + 500_000;
    let left = Cell::new(false);
    match ends {
        WaitEnds::Lease => None,
        WaitEnds::Linger => Some(speaks_on(sim, STAND_IN_AT, 200)),
        WaitEnds::Stream => Some(sim.beside_each_turn(move || {
            if clock.now_us() >= ends_us && !left.replace(true) {
                leave_stream_beside(STAND_IN_AT, Leaves::Reset);
            }
        })),
    }
}

/// What this end's stack hears of the bytes the peer's took.
#[cfg(feature = "link-facts")]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Acknowledged {
    /// Each is acknowledged as it comes.
    All,
    /// None is.
    Nothing,
    /// The stack counts none of it.
    #[cfg(wz_peer_progress)]
    Untold,
}

/// A close whose link's stack took every put, its peer reading nothing, says what this end can tell and
/// calls nothing lost, whether its linger ended, the peer fell silent for its lease or ended the stream
/// first: nothing where the peer's host acknowledged every byte, though its program read none; how many
/// bytes it did not acknowledge, where it did not (`zext/session.h`, "were not acknowledged: the bytes the
/// link's stream took and the peer's host had not acknowledged before the link closed, at that limit or
/// where the peer ended the link or fell silent first"); and that nothing tells, where the stack of a
/// living peer's link counts none. No message is counted as never left. The CONTROL is
/// that the peer reads each put, where it reads. Turned red by a close that takes a peer that did not
/// end its stream for one that lost something (`StreamFlow::unacknowledged` in `wz-runtime-coop`), by a
/// line said for a count of messages alone (`EngineState::say_never_left`), or by a last turn that
/// cannot tell a limit from a wait of nothing (`CLOSE_OVER_US` in `wz-runtime-coop`).
#[cfg(feature = "link-facts")]
#[test]
fn a_close_says_of_a_living_peer_what_its_host_did_not_acknowledge() {
    const LEASE_MS: u64 = 4_000;
    const PUTS: usize = 8;
    let ways = [
        (Some(WaitEnds::Linger), Acknowledged::All),
        (Some(WaitEnds::Linger), Acknowledged::Nothing),
        #[cfg(wz_peer_progress)]
        (Some(WaitEnds::Linger), Acknowledged::Untold),
        (Some(WaitEnds::Lease), Acknowledged::All),
        (Some(WaitEnds::Lease), Acknowledged::Nothing),
        (Some(WaitEnds::Stream), Acknowledged::All),
        (Some(WaitEnds::Stream), Acknowledged::Nothing),
        (None, Acknowledged::All),
    ];
    for (driven, (ends, hears)) in [false, true]
        .into_iter()
        .flat_map(|driven| ways.map(|way| (driven, way)))
    {
        warnings::keep();
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        sim.reset_takes_unread();
        let (router, engine) = dialled(&sim, LEASE_MS);
        if driven {
            engine.driven_by_program();
        }
        router.freeze();
        if hears != Acknowledged::All {
            sim.lose_acknowledgements();
        }
        #[cfg(wz_peer_progress)]
        if hears == Acknowledged::Untold {
            sim.count_nothing_of_peers();
        }
        for n in 0..PUTS {
            assert!(put(&engine, n, 700, &blocking()), "CONTROL: put {n}");
        }
        let reads = Vec::from_iter(ends.is_none().then(|| Rc::clone(&router)));
        let _runs = read_again(&sim, reads, 1_000);
        let _beside = ends.and_then(|ends| ends_so(&sim, ends));
        let from = sim.clock().now_us();
        let (told, counted) = closed_and_told(&sim, &engine);
        let took_ms = (sim.clock().now_us() - from) / 1_000;
        let of = format!(
            "driven {driven}, {ends:?}, acknowledged {hears:?}: closed in {took_ms} ms, told {told:?}"
        );
        assert_eq!(counted, 0, "{of}");
        let ends_ms = match ends {
            Some(WaitEnds::Linger) => LINGER_MS,
            Some(WaitEnds::Lease) => LEASE_MS,
            Some(WaitEnds::Stream) => 500,
            None => 1_000,
        };
        match hears {
            Acknowledged::All => assert_eq!(told, Vec::<String>::new(), "{of}"),
            // The puts in their frames, and the Close behind them.
            Acknowledged::Nothing => assert!(
                (PUTS as u32 * 700..PUTS as u32 * 800).contains(&said_unacknowledged(&told)),
                "{of}"
            ),
            #[cfg(wz_peer_progress)]
            Acknowledged::Untold => assert_eq!(told, vec![untold_line()], "{of}"),
        }
        assert!(
            (ends_ms - SPARE_MS..ends_ms + SPARE_MS).contains(&took_ms),
            "{of}"
        );
        let hears = if ends.is_none() { PUTS } else { 0 };
        assert_eq!(heard(&router).len(), hears, "CONTROL: {of}");
    }
}

/// A close says in one line what never left, the puts its link took and the tokens the session held
/// alike, each one message, as many as its books count lost with it, whatever ended its wait, and in the
/// same line, apart from it, what the peer's host did not acknowledge of what did leave, whichever of the
/// limit, the lease and the peer's end closed the link (`zext/session.h`, "were not acknowledged").
/// Turned red by a link that ends within a close and says so apart (`Ending::end`), by a declaration
/// owed that is counted nowhere (`Session::count_what_stays`) or twice, as a stream that ended refused
/// it as well (`Reach::send`), or by the line said before the last link went.
#[cfg(all(feature = "link-facts", feature = "liveliness", not(wz_told_at_once)))]
#[test]
fn a_close_says_once_what_never_left_however_its_wait_ends() {
    const LEASE_MS: u64 = 4_000;
    for driven in [false, true] {
        for ends in [WaitEnds::Lease, WaitEnds::Stream, WaitEnds::Linger] {
            warnings::keep();
            let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
            sim.lose_acknowledgements();
            let (router, engine, took) =
                tokens_behind_a_full_link(&sim, LEASE_MS, PUT_WAIT_MS, driven);
            let _runs = read_again(&sim, vec![], 0);
            let _beside = ends_so(&sim, ends);
            let from_us = sim.clock().now_us();
            let (told, counted) = closed_and_told(&sim, &engine);
            let took_ms = (sim.clock().now_us() - from_us) / 1_000;
            let of = format!(
                "driven {driven}, {ends:?}: in {took_ms} ms counted {counted}, told {told:?}"
            );
            assert_eq!(tokens_told(&router), 0, "CONTROL: {of}");
            let (messages, bytes) = said_left(&told);
            let (_, unacknowledged) = told[0]
                .split_once("the close of their session ended first; ")
                .unwrap_or_else(|| panic!("what its host did not acknowledge: {of}"));
            let left = u64::from(said_unacknowledged(&[unacknowledged.to_owned()]));
            assert!((1..took.len() as u64 * 800).contains(&left), "{of}");
            assert_eq!(counted, messages, "{of}");
            let (took, tokens) = (took.len() as u64, TOKENS as u64);
            let reached = WINDOW as u64 / 700 + 1;
            assert!(
                (tokens + took - reached..=tokens + took).contains(&messages),
                "{took} puts taken: {of}"
            );
            assert!(bytes > (took - reached) * 700, "{took} puts taken: {of}");
        }
    }
}

/// A session is closed by its program, by the drop of its handle and by the engine's last holder: only
/// the first does anything, one that owes its links nothing looks at them no further, and what
/// stays of a link is counted once. The CONTROL is the put and the Close the peer reads.
/// Turned red by a close that does not return at its door from a session that is over
/// (`Standing::OVER`), by one that looks at links owed nothing (`Session::write_rows_left`), or by a
/// row's close that counts beside the loss it makes (`Session::close_row`).
#[cfg(feature = "link-facts")]
#[test]
fn a_session_closed_three_times_pays_for_its_links_once() {
    for driven in [false, true] {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, engine) = dialled(&sim, 4_000);
        if driven {
            engine.driven_by_program();
        }
        assert!(put(&engine, 0, 700, &blocking()), "CONTROL: the put");
        for _ in 0..3 {
            SessionDrive::close(&*engine);
            sim.turns_to_rest();
        }
        assert_eq!(heard(&router), [0], "CONTROL: driven {driven}");
        assert!(router.read_a_close(), "CONTROL: driven {driven}");
        let takes = &engine.takes;
        let paid = [
            &takes.closes_run,
            &takes.last_offers,
            &takes.last_looks,
            &takes.stays_counted,
        ]
        .map(|count| count.load(Ordering::Relaxed));
        // Over the host's links a program's drive changes nothing of a close (`program_drives`).
        let offers = usize::from(driven && cfg!(feature = "app-transport"));
        assert_eq!(paid, [1, offers, 0, 1], "driven {driven}");
    }
}

/// A token the ended stream refused its program is the program's again: it is counted lost once, as it
/// is refused, and the close that holds nothing of it says nothing. The CONTROL is the refusal.
/// Turned red by a refused declaration left uncounted for a session that owes it no longer
/// (`Offer::owed` in `replay`).
#[cfg(all(feature = "link-facts", feature = "liveliness"))]
#[test]
fn a_token_an_ended_stream_refused_its_program_is_counted_lost_once() {
    for driven in [false, true] {
        warnings::keep();
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, engine) = dialled(&sim, 4_000);
        if driven {
            engine.driven_by_program();
        }
        let before = engine.messages_lost_on_the_books();
        leave_stream_beside(STAND_IN_AT, Leaves::Reset);
        let declared = engine.declare_entity_on_wire(
            "demo/close/token",
            WireKey::literal(),
            None,
            ListenerAsk::token(()),
        );
        let (told, _) = closed_and_told(&sim, &engine);
        let counted = engine.messages_lost_on_the_books() - before;
        let of = format!("driven {driven}: counted {counted}, told {told:?}");
        assert!(declared.is_err(), "CONTROL: {of}");
        assert_eq!(tokens_told(&router), 0, "CONTROL: {of}");
        assert_eq!(counted, 1, "{of}");
        assert_eq!(told, Vec::<String>::new(), "{of}");
    }
}

/// A close that leaves its peer to the reads of another session of its thread says the same once those
/// gave up on that peer, and nothing before. The CONTROL is the close that waits for no peer.
/// Turned red by a line that the close alone says (`Session::read_out`).
#[cfg(all(feature = "link-facts", wz_reads_out_beside))]
#[test]
fn a_close_read_out_by_another_session_says_what_its_peers_host_did_not_acknowledge() {
    const LOOK_MS: u64 = 100;
    warnings::keep();
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    sim.reset_takes_unread();
    let (_peers, other) = listening(&sim, queued);
    let (router, engine) = dialled(&sim, 4_000);
    router.freeze();
    sim.lose_acknowledgements();
    assert!(put(&engine, 0, 700, &blocking()), "CONTROL: the put");
    let _ = warnings::take_of_links();
    let took_ms = closed_in_ms(&sim.clock(), &engine);
    drop(engine);
    assert!(took_ms < LOOK_MS, "CONTROL: closed in {took_ms} ms");
    let (mut told, mut at_ms) = (Vec::new(), Vec::new());
    for look in 0..2 * LINGER_MS / LOOK_MS {
        speak_beside(STAND_IN_AT);
        let _ = SessionDrive::step_once(&*other, 0);
        for line in warnings::take_of_links() {
            told.push(line);
            at_ms.push(look * LOOK_MS);
        }
        sim.clock().advance_ms(LOOK_MS);
    }
    let left = said_unacknowledged(&told);
    assert!((700..800).contains(&left), "{told:?}");
    assert_eq!(at_ms, [LINGER_MS]);
}

/// Two peers that read nothing, beside one that reads: the close says what neither was sent in one
/// line, their messages together, and links that end one by one under a session that stands say it a
/// line each, the close after them nothing. Turned red by a line of each link's own
/// (`tell_peer_unread` in `wz-runtime-coop`), or by one that waits for the close (`Ending::end`).
#[cfg(feature = "link-facts")]
#[test]
fn the_links_of_a_close_say_once_together_what_never_left() {
    for closes in [true, false] {
        warnings::keep();
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (peers, engine) = listening(&sim, queued);
        sim.bound_streams(WINDOW);
        sim.spend_idle_waits();
        peers[0].freeze();
        peers[1].freeze();
        let clock = sim.clock();
        let (from, mut took) = (clock.now_us(), 0_u64);
        while clock.now_us() == from && put(&engine, took as usize, 700, &blocking()) {
            took += 1;
            sim.turns_to_rest();
        }
        assert!(took > 1, "CONTROL: {took} taken");
        let mut said = Vec::new();
        if !closes {
            let before = engine.messages_lost_on_the_books();
            let _ = warnings::take_of_links();
            for host in [0, 1] {
                let at = sim.dialled_from(PEER_HOSTS[host], LISTENS_AT);
                leave_stream_beside(at.expect("the peer dialled"), Leaves::Reset);
                sim.reads_until(&engine, "the stream's end", || {
                    engine.faces_up() == 2 - host
                });
            }
            said = warnings::take_of_links();
            said.retain(|line| line.contains("never left"));
            assert_eq!(said.len(), 2, "one for each link: {said:?}");
            let left: Vec<u64> = (said.iter())
                .map(|line| said_left(std::slice::from_ref(line)).0)
                .collect();
            assert!(left.iter().all(|left| *left <= took), "{took}: {said:?}");
            let counted = engine.messages_lost_on_the_books() - before;
            assert_eq!(left.iter().sum::<u64>(), counted, "{said:?}");
        }
        let _beside = read_again(&sim, vec![], 0);
        let (told, counted) = closed_and_told(&sim, &engine);
        if closes {
            let (messages, _) = said_left(&told);
            assert_eq!(messages, counted, "{told:?}");
            // What their stacks took before is read still, and nothing else reaches them.
            peers[0].thaw();
            peers[1].thaw();
            sim.turns_to_rest();
            let came = heard(&peers[0]).len() + heard(&peers[1]).len();
            assert_ne!(came, 0, "CONTROL: what the stacks took");
            assert_eq!(messages, 2 * took - came as u64, "{took} taken: {told:?}");
        } else {
            assert_eq!((told, counted), (Vec::new(), 0), "after {said:?}");
        }
    }
}

/// A peer that never reads again holds the close for the linger, and one more that hangs with every
/// byte in its stack holds it no longer: the close of a session is bounded once, whatever its links
/// owe and however many hang. The peer that reads hears all it was sent. The CONTROL is the first
/// peer's link, which had no room left.
/// Turned red by a read-out that begins each link's time anew once the last of them has written
/// (`Session::let_go_links`), or by a close whose own turn after the drain's does
/// (`LinkSupervisor::finish_end` in `wz-runtime-coop`).
#[test]
fn a_close_waits_its_linger_once_however_many_of_its_peers_hang() {
    for second_hangs in [false, true] {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (peers, engine) = listening(&sim, queued);
        assert_eq!(engine.faces_up(), 3, "CONTROL");
        sim.reset_takes_unread();
        sim.bound_streams(WINDOW);
        peers[0].freeze();
        // A put one link has no room for spends its wait there, and is taken by the other.
        sim.spend_idle_waits();
        let (clock, mut took) = (sim.clock(), 0);
        let from = clock.now_us();
        while took < MOST && put(&engine, took, 700, &blocking()) && clock.now_us() == from {
            took += 1;
            sim.turns_to_rest();
            // The last put leaves the second peer's stack holding what it has not read.
            if second_hangs && took == 1 {
                peers[1].freeze();
            }
        }
        assert!((1..MOST).contains(&took), "CONTROL: {took} taken");
        let _beside = read_again(&sim, vec![], 0);
        let took_ms = closed_in_ms(&sim.clock(), &engine);
        assert!(
            (LINGER_MS - PUT_WAIT_MS..LINGER_MS + 10).contains(&took_ms),
            "the second hangs {second_hangs}: closed in {took_ms} ms"
        );
        sim.turns_to_rest();
        if !second_hangs {
            assert!(heard(&peers[1]).len() >= took);
        }
    }
}

/// A close made inside a callback of a read reads what the session's other peers send while one hangs
/// with its link full, as a close made outside does: a peer that has more to send than a stream end
/// holds before it reads again sends it all at once, and not once the hung peer is given up on, by
/// when its own send may have given up on the session, and it reads every put. The CONTROLs are the
/// close made outside, and that peer, which had not read the last put before either close.
/// Turned red by a drain of the links that reads no peer where its own thread is the session's reader
/// (`Session::read_out_beside_the_drain`): the peer is still sending as the drain ends.
#[test]
fn a_close_inside_a_callback_reads_the_peers_beside_a_full_link() {
    const GO: &str = "demo/close/go";
    /// What the second peer sends before it reads: three times what a stream end holds.
    const SENDS: usize = 3 * WINDOW;
    /// How long that may take, in microseconds: a few turns of the close, whose wait for the hung
    /// peer is many times as long.
    const SENT_WITHIN_US: u64 = 500_000;
    for inside in [false, true] {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (peers, engine) = listening(&sim, queued);
        let began = Arc::new(AtomicBool::new(false));
        let (begins, session) = (Arc::clone(&began), EngineHold::downgrade(&engine));
        engine
            .declare_entity_on_wire(
                GO,
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        begins.store(true, Ordering::SeqCst);
                        if let Some(engine) = session.upgrade() {
                            SessionDrive::close(&*engine);
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.turns_to_rest();
        sim.reset_takes_unread();
        sim.bound_streams(WINDOW);
        peers[0].freeze();
        // A put the first link has no room for spends its wait there, and is taken by the others.
        sim.spend_idle_waits();
        let (clock, mut took) = (sim.clock(), 0);
        let from = clock.now_us();
        while took < MOST && put(&engine, took, 700, &blocking()) && clock.now_us() == from {
            took += 1;
            sim.turns_to_rest();
        }
        assert!((1..MOST).contains(&took), "CONTROL: {took} taken");
        sim.turns_to_rest();
        peers[1].freeze();
        let last = took + 1;
        let _ = put(&engine, last, 700, &blocking());
        let last = u32::try_from(last).expect("a few puts");
        assert!(
            !heard(&peers[1]).contains(&last),
            "CONTROL: the last put is not read"
        );

        let at = sim
            .dialled_from(PEER_HOSTS[1], LISTENS_AT)
            .expect("the second peer's stream");
        let _waits = read_again(&sim, vec![], 0);
        let (second, sent, begun) = (Rc::clone(&peers[1]), Cell::new(0), Arc::clone(&began));
        let sent_at = Rc::new(Cell::new(None::<u64>));
        let (notes, reads) = (Rc::clone(&sent_at), clock.clone());
        let from = clock.now_us();
        let _sends = sim.beside_each_turn(move || {
            if !begun.load(Ordering::SeqCst) {
                return;
            }
            while sent.get() < SENDS
                && write_beside(
                    at,
                    &[SPOKEN_KEEP_ALIVE[sent.get() % SPOKEN_KEEP_ALIVE.len()]],
                ) == 1
            {
                sent.set(sent.get() + 1);
            }
            if sent.get() == SENDS && notes.get().is_none() {
                notes.set(Some(reads.now_us() - from));
                second.thaw();
            }
        });
        if inside {
            peers[2].push(GO, b"go");
            sim.reads_until(&engine, "the callback", || began.load(Ordering::SeqCst));
        } else {
            began.store(true, Ordering::SeqCst);
            SessionDrive::close(&*engine);
        }
        let held_us = clock.now_us() - from;
        assert!(
            held_us > 2 * SENT_WITHIN_US,
            "CONTROL, inside {inside}: the hung peer held the close for {held_us} us"
        );
        let sent_us = sent_at.get();
        assert!(
            sent_us.is_some_and(|us| us < SENT_WITHIN_US),
            "closed inside a callback: {inside}: the second peer sent it all after {sent_us:?} us"
        );
        sim.turns_to_rest();
        assert!(
            heard(&peers[1]).contains(&last),
            "closed inside a callback: {inside}: the second peer read the last put"
        );
    }
}

/// A get that stands as its session closes ends with the close and not with the close's wait for a
/// peer that never reads again: within the time it was asked with, whichever wait that is, the one for
/// room of a link that owes its peer puts, or the one for the end of a peer that has every byte in its
/// stack. The CONTROLs are the get, which stands as the close begins, and the close, which waits past
/// the get's time.
/// Turned red by a close that ends its gets after either wait (`Session::close`).
#[test]
fn a_get_ends_as_its_session_closes_whatever_the_close_waits_for() {
    const TIMEOUT_MS: u32 = 3_000;

    /// Notes the world's clock as the get's callback is let go of.
    struct LetGo(SetClock, Arc<Mutex<Option<u64>>>);
    impl Drop for LetGo {
        fn drop(&mut self) {
            *self.1.lock().unwrap() = Some(self.0.now_us());
        }
    }

    for owes in [true, false] {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, engine) = dialled(&sim, 30_000);
        router.send(super::Command::Silence);
        sim.rest(&engine);
        sim.reset_takes_unread();
        sim.bound_streams(WINDOW);
        router.freeze();
        let asked = sim.clock().now_us();
        let ended = Arc::<Mutex<Option<u64>>>::default();
        let held = LetGo(sim.clock(), Arc::clone(&ended));
        let mut opts = super::get::remote_get();
        opts.timeout_ms = TIMEOUT_MS;
        let issued = engine.issue_get(
            &GetOrder::plain(
                "demo/close/ask",
                &WireKey::literal(),
                GetOf::Query(opts.ask()),
            ),
            None,
            ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                let _ = &held;
            }),
        );
        assert_eq!(issued, Ok(1));
        if owes {
            let took = (0..MOST)
                .take_while(|&n| put(&engine, n, 700, &blocking()))
                .count();
            assert!((1..MOST).contains(&took), "CONTROL: {took} taken");
        }
        assert_eq!(*ended.lock().unwrap(), None, "CONTROL: owes {owes}");
        let _beside = read_again(&sim, vec![], 0);
        let took_ms = closed_in_ms(&sim.clock(), &engine);
        assert!(took_ms >= LINGER_MS, "CONTROL: closed in {took_ms} ms");
        let ended = ended.lock().unwrap().expect("the close ended the get");
        let lasted_ms = (ended - asked) / 1_000;
        assert!(
            lasted_ms <= u64::from(TIMEOUT_MS),
            "owes {owes}: the get ended after {lasted_ms} ms"
        );
    }
}

/// The bytes of a put a peer that reads [`SIP`] at a time takes in many reads, and what it holds
/// unread.
const LONG: usize = 700;
const SIP: usize = 50;

/// How far from its bound a close beside a peer that reads may end: it counts a wait the peer ended
/// early whole.
const SPARE_MS: u64 = 20;

/// A close is over when the linger is, counted from its start, though its peer reads on slowly and is
/// not through: what the peer takes breaks its silence alone. One that reads for a while and stops is
/// let go of after the lease it said from there, where that is sooner.
/// The CONTROL is the peer that reads on: more than its lease after the close began it was not through.
/// Turned red by a close that counts its linger from the last byte its peer took, or its peer's
/// silence from the close's start (`StreamFlow::close_turn_by` in `wz-runtime-coop`).
#[test]
fn a_peer_that_reads_on_slowly_holds_the_close_for_its_linger_in_all() {
    const EVERY_MS: u64 = 2_500;
    for (lease_ms, until_ms, ends_ms) in [
        (4_000, u64::MAX, LINGER_MS),
        (4_000, 5_000, 9_000),
        (30_000, 5_000, LINGER_MS),
    ] {
        let case = format!("lease {lease_ms}, reads until {until_ms}");
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, engine) = dialled_with(&sim, lease_ms, queued_for_slow_peers);
        sim.reset_takes_unread();
        sim.bound_streams(SIP);
        router.freeze();
        assert!(put(&engine, 0, LONG, &blocking()), "CONTROL {case}");
        let _waits = read_again(&sim, vec![], 0);
        let _reads = read_slowly(&sim, Rc::clone(&router), EVERY_MS, until_ms);
        let took_ms = closed_in_ms(&sim.clock(), &engine);
        assert!(
            (ends_ms - SPARE_MS..ends_ms + SPARE_MS).contains(&took_ms),
            "{case}: closed in {took_ms} ms"
        );
    }
}

/// Two peers that hang beside one that reads on slowly hold the close for one linger, not one each:
/// the links are let go of side by side.
/// Turned red by a drain that gives its links their time one after the other
/// (`LinkSupervisor::close_turn` in `wz-runtime-coop`).
#[test]
fn peers_that_hang_beside_a_slow_one_add_nothing_to_the_close() {
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (peers, engine) = listening(&sim, queued_for_slow_peers);
    assert_eq!(engine.faces_up(), 3, "CONTROL");
    sim.reset_takes_unread();
    sim.bound_streams(SIP);
    for peer in &peers {
        peer.freeze();
    }
    assert!(put(&engine, 0, LONG, &blocking()), "CONTROL");
    let _waits = read_again(&sim, vec![], 0);
    let _reads = read_slowly(&sim, Rc::clone(&peers[1]), 2_500, u64::MAX);
    let took_ms = closed_in_ms(&sim.clock(), &engine);
    assert!(
        (LINGER_MS - SPARE_MS..LINGER_MS + SPARE_MS).contains(&took_ms),
        "closed in {took_ms} ms"
    );
}
