// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's stream link whose stream takes part of a frame and then nothing, as a host's send on a
//! non-blocking socket writes part of a batch and then answers `EAGAIN`
//! (`crates/wz-runtime-posix/src/sock_stream.rs`), finishes that frame before it writes another:
//! the peer reads every batch whole behind its own length, a chain of fragments rejoins, and both
//! ends keep the session. A blocking put that finds the link's room held by the rest waits for that
//! room; a droppable one is written whole behind the rest or dropped whole once its own wait is
//! spent, never cut.
//!
//! zenoh-pico's peer does otherwise, and wz does not follow it (`docs/upstream-parity.md` section
//! 7): its sockets to peers are non-blocking (`vendor/zenoh-pico/src/transport/manager.c`
//! @ `_z_socket_set_blocking(_z_link_get_socket(zl), false)`,
//! `vendor/zenoh-pico/src/transport/unicast/accept.c`
//! @ `if (_z_socket_set_blocking(&con_socket, false) != _Z_RES_OK) {`), its link write fails a
//! write the stream took in part or refused (`vendor/zenoh-pico/src/link/link.c`
//! @ `if (link_is_streamed && wb != n) {`), and its sends to the peers drop that failure, a batch
//! (`vendor/zenoh-pico/src/transport/common/tx.c`
//! @ `static z_result_t _z_transport_tx_flush_buffer(`) and a fragment
//! (`vendor/zenoh-pico/src/transport/common/tx.c`
//! @ `static z_result_t _z_transport_tx_send_fragment_inner(`) alike. The put is answered as sent,
//! a blocking one waits for nothing, and the next batch follows the torn one on the stream, so the
//! peer reads a length out of the middle of a batch and ends the session.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list, the session a
//! peer on pico's queue profile dialling a peer stand-in over TCP: the cut is a write to the
//! stand-in's address that takes a set number of the bytes it is offered, after which the streams
//! to that address take nothing until the test gives their room back (`Sim::cut_the_next_write`).

use std::net::SocketAddr;
#[cfg(feature = "listen")]
use std::net::{IpAddr, Ipv4Addr};
#[cfg(all(feature = "listen", feature = "connectivity"))]
use std::sync::{Arc, Mutex};

use wz_capi_port::{BatchStep, ListenerAsk, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::limits::SessionLimits;
#[cfg(all(feature = "listen", feature = "connectivity"))]
use wz_session_core::link::{LinkCause, LostCause, UnitPart};
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;
use wz_session_core::tx_deadline::PushDeadline;
use wz_session_core::tx_ring::RING_RECORDS;
use wz_session_core::WhatAmI;

#[cfg(all(feature = "listen", feature = "connectivity"))]
use super::sim::departure_causes;
use super::sim::{each_seed, room_again, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::{config_zid, CatchAll, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// The key every put of these tests is on.
const KEY: &str = "demo/short";
/// The bytes of a put's payload: a batch of the session's 1024 bytes holds one such put and no
/// more, so each put is a frame of its own.
const PAYLOAD: usize = 600;
/// Where a frame's write is cut: inside the batch's length, right behind it, partway into the
/// frame, and short of the frame's end.
const CUTS: [usize; 4] = [1, 2, 194, PAYLOAD];
/// The bytes of a put that leaves as a chain of fragments, several batches long.
const CHAIN: usize = 3_000;
/// The most droppable puts made into a cut stream before one finds no room: the ring takes the
/// first few behind the rest it owes, and a put after them asks for room it does not find.
const FILL_AT_MOST: u8 = 8 + RING_RECORDS as u8;
/// How long a droppable put waits for room before it is dropped, and a blocking one before it is
/// refused, in microseconds: short beside the lease, so the stand-in hears from the session within
/// it whatever the test spends.
const DROP_WAIT_US: u64 = 100_000;
const CLOSE_WAIT_US: u64 = 400_000;
/// How long after a blocking put begins the peer of a cut stream reads again, in microseconds:
/// within the put's bound.
const READS_AGAIN_US: u64 = CLOSE_WAIT_US / 4;

/// pico's queue profile, as the package library opens its sessions, with each message written as
/// it is sent and the two waits [`DROP_WAIT_US`] and [`CLOSE_WAIT_US`]. A lane holds one batch, as
/// a link of the arena does whatever its queue says, so the rest of a cut frame holds the room of
/// the next where a link has lanes of its own (`link-pipeline`) too.
fn queue() -> TxQueueConf {
    TxQueueConf {
        sizes: [1; wz_session_core::qos::Priority::NUM],
        wait_before_drop_us: DROP_WAIT_US,
        wait_before_close_us: CLOSE_WAIT_US,
        no_progress_us: None,
        batching: false,
        ..TxQueueConf::pico_of_snapshot(&SessionPolicy::defaults(), &SessionLimits::BUILD)
    }
}

/// Whether a link keeps what its stream did not take of a frame and writes it at a later step. Where
/// none does, the call that sends a frame waits for the room of all of it, as zenoh-pico's send
/// waits in its socket's write (`wz_runtime_coop`'s `keeps-rest`).
const KEEPS_REST: bool = cfg!(wz_runtime_link_owes);

/// A put that reaches the session's peers alone, under `congestion`.
fn put(congestion: CongestionControl) -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(congestion)
}

/// A payload of `len` bytes that names its put, `tag` and `n`, in its first two and differs
/// from every other put's throughout, so a batch read from a wrong length matches none.
fn payload(tag: u8, n: u8, len: usize) -> Vec<u8> {
    let seed = usize::from(tag) * 31 + usize::from(n) * 7;
    let mut bytes: Vec<u8> = (0..len)
        .map(|at| u8::try_from((at + seed) % 251).unwrap_or(0))
        .collect();
    bytes[0] = tag;
    bytes[1] = n;
    bytes
}

/// A peer on pico's queue profile dialling the peer stand-in at [`STAND_IN_AT`], told of each
/// droppable put its links had no room for (`peer-drop-told`), whatever the default answers.
fn publisher(sim: &Sim) -> EngineHold<IpEngine> {
    let config = publisher_config(sim);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_peer_drop_told(true.into())
        .expect("the test build's domain holds both values");
    sim.open_ip_under(config, policy)
}

/// [`publisher`] under `peer-drop-told = told`.
fn publisher_told(sim: &Sim, told: bool) -> EngineHold<IpEngine> {
    let config = publisher_config(sim);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_peer_drop_told(told.into())
        .expect("the test build's domain holds both values");
    sim.open_ip_under(config, policy)
}

/// [`publisher`] whose session's close is told where `tells`.
fn publisher_telling(sim: &Sim, tells: bool) -> EngineHold<IpEngine> {
    sim.open_ip(publisher_config(sim).telling(tells))
}

/// What [`publisher`] opens with.
fn publisher_config(sim: &Sim) -> crate::tests::Stated {
    let tx_queue = queue();
    tx_queue
        .validate()
        .expect("CONTROL: the queue the tests open with is one a session takes");
    sim.config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            tx_queue,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa5),
            ..asks
        })
        .dial(vec![format!("tcp/{STAND_IN_AT}")])
}

/// A peer stand-in listening on TCP at `at`, as the node `zid`, that records every sample.
fn stand_in(sim: &Sim, at: SocketAddr, zid: u8) -> StandIn {
    sim.tcp_stand_in_announcing(at, zid, WhatAmI::Peer, CatchAll::Held)
}

/// The payloads of [`KEY`] `peer` heard, in the order it heard them.
fn heard(peer: &StandIn) -> Vec<Vec<u8>> {
    peer.seen(|seen| {
        seen.samples
            .iter()
            .filter(|(key, _)| key == KEY)
            .map(|(_, payload)| payload.clone())
            .collect()
    })
}

/// Each payload as its put names it, `(tag, n, bytes)`: what a failed comparison shows.
fn named(payloads: &[Vec<u8>]) -> Vec<(u8, u8, usize)> {
    payloads
        .iter()
        .map(|payload| {
            let at = |byte: usize| payload.get(byte).copied().unwrap_or(0);
            (at(0), at(1), payload.len())
        })
        .collect()
}

/// That `heard` is `expected`, byte for byte and in order, `what` saying what is held.
#[track_caller]
fn assert_heard(heard: &[Vec<u8>], expected: &[Vec<u8>], what: &str) {
    assert!(
        heard == expected,
        "{what}: heard {:?}, put {:?} (tag, n, bytes)",
        named(heard),
        named(expected)
    );
}

/// That one write was cut at `cut` bytes, offered more than the stream took (CONTROL).
#[track_caller]
fn assert_one_write_cut(sim: &Sim, cut: usize) {
    let cuts = sim.cut_writes();
    assert!(
        cuts.len() == 1 && cuts[0].1 == cut && cuts[0].0 > cut,
        "CONTROL (cut {cut}): one write was cut, offered more than it took: {cuts:?}"
    );
}

/// That the link of `client`, which waited as long as a blocking put may for a stream that took a
/// frame in part and then nothing, stands while its peer reads nothing on, and writes the rest of
/// the frame on once the peer reads again: `router` hears `expected`, each whole, and keeps the
/// session.
fn assert_the_cut_frame_goes_on(
    sim: &Sim,
    client: &EngineHold<IpEngine>,
    router: &StandIn,
    expected: &[Vec<u8>],
) {
    const STEP_MS: u32 = 100;
    let stands_for = |span_ms: u64| {
        let until = sim.clock().now_us() + span_ms * 1_000;
        while sim.clock().now_us() < until {
            assert!(SessionDrive::step_once(&**client, STEP_MS).is_ok());
            sim.advance_ms(u64::from(STEP_MS));
        }
        assert_eq!(client.faces_up(), 1, "the link of the cut frame stands");
    };
    let lease_ms = super::client_config().lease_ms;
    stands_for(lease_ms / 3);
    room_again(STAND_IN_AT);
    stands_for(lease_ms / 2);
    sim.turns_to_rest();
    assert_heard(
        &heard(router),
        expected,
        "the router hears the cut frame whole, once it reads again",
    );
    assert!(!router.ended(), "the router's session ended");
}

/// A blocking put of `payload` on `publisher`'s link with room, rested until the peer heard it.
fn put_with_room(sim: &Sim, publisher: &EngineHold<IpEngine>, payload: &[u8]) {
    publisher
        .publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            payload,
            &put(CongestionControl::Block),
        )
        .expect("CONTROL: a blocking put on a link with room is sent");
    sim.rest(publisher);
}

/// What the puts made through a cut stream came to.
struct Cut {
    /// The blocking put whose frame the cut write took part of.
    first: Vec<u8>,
    /// The droppable puts made while the stream took nothing, each with the session's clock it
    /// took: the last found no room and waited, each before it found room at once.
    droppable: Vec<(Vec<u8>, u64)>,
    /// The blocking put made once a droppable one found no room, and the clock it took.
    last: Vec<u8>,
    last_took_us: u64,
    /// Whether the room was given back by the time that put returned.
    room_given: bool,
}

impl Cut {
    /// The droppable puts that found room at once: written behind the rest of the first.
    fn taken(&self) -> impl Iterator<Item = &Vec<u8>> {
        self.droppable
            .iter()
            .filter(|(_, took_us)| *took_us == 0)
            .map(|(payload, _)| payload)
    }

    /// What a peer whose stream was cut hears of these puts, in order: every put that found room
    /// or waited for it, each whole, and none dropped.
    fn heard_through_the_cut(&self) -> Vec<Vec<u8>> {
        let mut heard = vec![self.first.clone()];
        heard.extend(self.taken().cloned());
        heard.push(self.last.clone());
        heard
    }
}

/// Cut the next write of `publisher`'s stream to `at` at `cut` bytes and put through it: a
/// blocking put the cut write takes part of, droppable puts until one finds no room (at most
/// [`FILL_AT_MOST`]), and a blocking put inside whose wait the room to `at` is given back. The
/// session is rested after. Where the link keeps no rest the first put's own wait is given the room
/// for it, and the stream takes nothing again from there. `goes_on`: whether a droppable put the
/// link to `at` had no room for is answered as sent, as where another link takes it
/// (`SendWait::answer`).
fn put_through_a_cut(
    sim: &Sim,
    publisher: &EngineHold<IpEngine>,
    at: SocketAddr,
    cut: usize,
    goes_on: bool,
) -> Cut {
    let clock = sim.clock();
    sim.cut_the_next_write(at, cut);
    let started = clock.now_us();
    if !KEEPS_REST {
        sim.room_again_at(at, started + READS_AGAIN_US);
    }
    let first = payload(1, 0, PAYLOAD);
    publisher
        .publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            &first,
            &put(CongestionControl::Block),
        )
        .expect("a blocking put whose frame the stream took in part is sent");
    if !KEEPS_REST {
        assert_eq!(
            clock.now_us() - started,
            READS_AGAIN_US,
            "the put writes the rest of its frame in its own call"
        );
        sim.withhold_room(at);
    }
    let mut droppable = Vec::new();
    for n in 0..FILL_AT_MOST {
        let payload = payload(2, n, PAYLOAD);
        let started = clock.now_us();
        let answer = publisher.publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            &payload,
            &put(CongestionControl::Drop),
        );
        let took_us = clock.now_us() - started;
        assert_eq!(
            answer.is_ok(),
            took_us == 0 || goes_on,
            "a droppable put is answered as sent where its link took it, and once its wait is \
             spent as sent only where it goes on ({goes_on}): {answer:?} after {took_us} us"
        );
        droppable.push((payload, took_us));
        if took_us > 0 {
            break;
        }
    }
    let last = payload(3, 0, PAYLOAD);
    let started = clock.now_us();
    sim.room_again_at(at, started + READS_AGAIN_US);
    let answer = publisher.publish_on_wire_all(
        KEY,
        &WireKey::literal(),
        &last,
        &put(CongestionControl::Block),
    );
    let last_took_us = clock.now_us() - started;
    let room_given = sim.rooms_on_the_clock() == 0;
    answer.expect("a blocking put given room within its wait is sent");
    sim.rest(publisher);
    Cut {
        first,
        droppable,
        last,
        last_took_us,
        room_given,
    }
}

/// What every put through a cut holds, `cut` naming the case: the cut write took part of a frame
/// longer than it and the first droppable put found no room (CONTROLS); that put waited its own
/// bound for room and no longer than a blocking put's; and the blocking put after it waited, the
/// room given back inside its wait.
fn assert_the_waits(sim: &Sim, puts: &Cut, cut: usize) {
    assert_one_write_cut(sim, cut);
    let (_, waited_us) = puts
        .droppable
        .last()
        .expect("CONTROL: a droppable put was made");
    let floor = PushDeadline::drop_wait_us(&queue(), 1);
    assert!(
        *waited_us > 0,
        "CONTROL (cut {cut}): no droppable put of {FILL_AT_MOST} found the link full"
    );
    assert!(
        (floor..CLOSE_WAIT_US).contains(waited_us),
        "(cut {cut}) the droppable put that found no room was dropped after {waited_us} us, not \
         within its own wait of {floor} us"
    );
    assert!(
        puts.room_given,
        "(cut {cut}) the blocking put returned without waiting for the room the cut took"
    );
    assert!(
        (READS_AGAIN_US..CLOSE_WAIT_US).contains(&puts.last_took_us),
        "(cut {cut}) the blocking put took {} us of the clock, not what its peer took to read again",
        puts.last_took_us
    );
}

/// What a row of [`a_declaration_after_a_cut_put_frame_is_ok_at_once_and_follows_the_put`]
/// declares, or retracts, behind the cut put: each kind of entity the build declares to its peers.
#[derive(Clone, Copy, Debug)]
enum Told {
    Subscriber,
    #[cfg(feature = "queryable")]
    Queryable,
    #[cfg(feature = "liveliness")]
    Token,
}

impl Told {
    /// Every kind the build declares.
    const ALL: &'static [Self] = &[
        Self::Subscriber,
        #[cfg(feature = "queryable")]
        Self::Queryable,
        #[cfg(feature = "liveliness")]
        Self::Token,
    ];

    /// The order of an entity of this kind, its callback answering nothing.
    fn order(self) -> ListenerAsk<wz_capi_port::OrderCallback> {
        match self {
            Self::Subscriber => ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
            #[cfg(feature = "queryable")]
            Self::Queryable => ListenerAsk::queryable(
                Locality::Any,
                false,
                false,
                wz_capi_port::QueryableSink::shared(|_query, _row, _queryable| {}),
            ),
            #[cfg(feature = "liveliness")]
            Self::Token => ListenerAsk::token(()),
        }
    }

    /// The name the stand-in gives this kind's declaration, or its retraction where `retracted`
    /// (`tests::entity_change`).
    fn named(self, retracted: bool) -> &'static str {
        match (self, retracted) {
            (Self::Subscriber, false) => "subscriber",
            (Self::Subscriber, true) => "undeclare-subscriber",
            #[cfg(feature = "queryable")]
            (Self::Queryable, false) => "queryable",
            #[cfg(feature = "queryable")]
            (Self::Queryable, true) => "undeclare-queryable",
            #[cfg(feature = "liveliness")]
            (Self::Token, false) => "token",
            #[cfg(feature = "liveliness")]
            (Self::Token, true) => "undeclare-token",
        }
    }
}

/// How many samples `peer` had heard when each declaration or retraction named `named` reached
/// it, in the order they reached it.
fn told_behind(peer: &StandIn, named: &str) -> Vec<usize> {
    peer.seen(|seen| {
        seen.entity_changes
            .iter()
            .filter(|(kind, _)| *kind == named)
            .map(|(_, heard)| *heard)
            .collect()
    })
}

/// A declaration or a retraction of each kind of entity the build tells its peers (a subscriber, a
/// queryable, a token), made while the stream holds part of a put's frame, is answered at once and
/// waits for nothing, and its peer reads the put whole and then the declaration, once, when the
/// stream takes bytes again; both sessions stand. The call waits for the room where the session
/// keeps nothing of what its peers were told (`wz_told_at_once`), the link's ring having no place
/// for what it owes; where a link keeps no rest the put itself waited for that room, and the call
/// finds it. An Interest is not a row: its peer answers it, and it is not owed as these
/// are. CONTROLS: an entity retracted was told on a link with room; the cut took part of a frame
/// longer than it; and the peer of a call that did not wait had heard neither the put nor the
/// declaration before the room came back. Turned red by a declaration written into the rest of
/// the frame, read ahead of the put or lost for want of room (`Replays::tell_owed`,
/// `StreamFlow::tx_offer`), by a call that waits for room where its declaration can be owed, or
/// by one that ends the link it finds full.
#[test]
fn a_declaration_after_a_cut_put_frame_is_ok_at_once_and_follows_the_put() {
    each_seed(|seed| {
        for &kind in Told::ALL {
            for retracted in [false, true] {
                for cut in CUTS {
                    let row = format!("({kind:?}, retracted {retracted}, cut {cut})");
                    let sim = Sim::new(seed);
                    let peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
                    let publisher = publisher(&sim);
                    sim.rest(&publisher);
                    let declare = || {
                        publisher
                            .declare_entity_on_wire(KEY, WireKey::literal(), None, kind.order())
                            .expect("a session with ids left declares")
                            .id
                    };
                    let standing = retracted.then(|| {
                        let entity = declare();
                        sim.rest(&publisher);
                        assert_eq!(
                            told_behind(&peer, kind.named(false)).len(),
                            1,
                            "CONTROL {row}: the peer is told the entity on a link with room"
                        );
                        entity
                    });
                    sim.cut_the_next_write(STAND_IN_AT, cut);
                    let reads_again = sim.clock().now_us()
                        + if cfg!(wz_told_at_once) {
                            READS_AGAIN_US
                        } else {
                            0
                        };
                    if !KEEPS_REST {
                        sim.room_again_at(STAND_IN_AT, reads_again);
                    }
                    let torn = payload(4, 0, PAYLOAD);
                    publisher
                        .publish_on_wire_all(
                            KEY,
                            &WireKey::literal(),
                            &torn,
                            &put(CongestionControl::Block),
                        )
                        .expect("a blocking put whose frame the stream took in part is sent");
                    if KEEPS_REST && cfg!(wz_told_at_once) {
                        sim.room_again_at(STAND_IN_AT, reads_again);
                    }
                    match standing {
                        Some(entity) => assert!(
                            matches!(
                                publisher.undeclare_entity(entity),
                                wz_capi_port::Retraction::Retracted
                            ),
                            "{row} the retraction ends the entity"
                        ),
                        None => {
                            declare();
                        }
                    }
                    assert_eq!(
                        sim.clock().now_us(),
                        reads_again,
                        "{row} when the call returned"
                    );
                    assert_one_write_cut(&sim, cut);
                    let named = kind.named(retracted);
                    if !cfg!(wz_told_at_once) {
                        assert_heard(&heard(&peer), &[], "CONTROL: the stream holds the put");
                        assert!(
                            told_behind(&peer, named).is_empty(),
                            "CONTROL {row}: the stream holds the declaration"
                        );
                    }
                    sim.give_room(STAND_IN_AT);
                    sim.rest(&publisher);
                    assert_heard(
                        &heard(&peer),
                        std::slice::from_ref(&torn),
                        "the peer hears the put whole",
                    );
                    assert_eq!(
                        told_behind(&peer, named),
                        [1],
                        "{row} the peer is told it once, behind the put"
                    );
                    assert!(!peer.ended(), "{row} the peer's session ended");
                    assert!(
                        !SessionDrive::is_closed(&*publisher),
                        "{row} the publisher's session closed"
                    );
                    assert_eq!(publisher.faces_up(), 1, "{row} the link is down");
                }
            }
        }
    });
}

/// A peer's frame the stream takes in part, wherever the write is cut (inside the batch's length,
/// right behind it, partway, short of its end), is finished before any other frame is written:
/// the peer stand-in hears every put written, each whole and in the order put, its session not
/// ended, and the publisher's session stands with its face up. A droppable put that finds no room
/// behind the rest waits its own bound and is dropped whole, heard nowhere, its caller told so under
/// `peer-drop-told` and answered as sent without it, in a build whose peers' puts go on past their
/// links; a blocking put waits for the room the rest holds and is written once the peer reads again.
/// CONTROLS: a put on the link with room is heard; the cut took part of a frame longer than it; a
/// droppable put found the link full. Turned red by a write that counts what the stream took of a frame as the whole of it,
/// at the frame's first write (`StreamFlow::hand_over` in
/// `crates/wz-runtime-coop/src/stream_link.rs`) and at the write of what the link owes
/// (`StreamFlow::write_owed`), which puts the next frame behind a torn one as zenoh-pico's peer
/// flush does; or by a blocking put refused at its first want of room
/// (`Session::passes_until_room` in `crates/wz-capi-coop/src/engine/room_wait.rs`).
#[test]
fn a_frame_the_stream_takes_in_part_is_finished_before_the_next_and_heard_whole() {
    each_seed(|seed| {
        let runs = CUTS
            .into_iter()
            .flat_map(|cut| [false, true].map(|told| (cut, told)));
        for (cut, told) in runs {
            let sim = Sim::new(seed);
            let peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
            let publisher = publisher_told(&sim, told);
            sim.rest(&publisher);
            let warm = payload(0, 0, PAYLOAD);
            put_with_room(&sim, &publisher, &warm);
            assert_heard(
                &heard(&peer),
                std::slice::from_ref(&warm),
                &format!("CONTROL (cut {cut}): a peer's put on a link with room reaches the peer"),
            );
            let goes_on = cfg!(wz_peer_puts_go_on) && !told;
            let puts = put_through_a_cut(&sim, &publisher, STAND_IN_AT, cut, goes_on);
            assert_the_waits(&sim, &puts, cut);
            let mut expected = vec![warm];
            expected.extend(puts.heard_through_the_cut());
            assert_heard(
                &heard(&peer),
                &expected,
                &format!("(cut {cut}) the peer hears every put written, each whole, in order"),
            );
            assert!(!peer.ended(), "(cut {cut}) the peer's session ended");
            assert!(
                !SessionDrive::is_closed(&*publisher),
                "(cut {cut}) the publisher's session closed"
            );
            assert_eq!(publisher.faces_up(), 1, "(cut {cut}) the face is down");
        }
    });
}

/// A blocking put that leaves as a chain of fragments, whose first fragment's frame the stream
/// takes in part, waits for the room the rest of it holds and sends the chain on once the peer
/// reads again: the peer rejoins the chain whole, and a put after it is heard whole behind it.
/// CONTROL: the cut took part of a frame longer than it. Turned red by a fragment's frame counted
/// as written whole when the stream took part of it (`StreamFlow::hand_over`,
/// `StreamFlow::write_owed`), as zenoh-pico's peer drops the failure of a fragment's write, or by
/// a chain refused at its first want of room (`Session::passes_until_room`).
#[test]
fn a_chain_whose_fragment_the_stream_takes_in_part_is_rejoined_whole() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
        let publisher = publisher(&sim);
        sim.rest(&publisher);
        let warm = payload(0, 0, PAYLOAD);
        put_with_room(&sim, &publisher, &warm);
        let cut = 194;
        sim.cut_the_next_write(STAND_IN_AT, cut);
        let chain = payload(4, 0, CHAIN);
        let clock = sim.clock();
        let started = clock.now_us();
        sim.room_again_at(STAND_IN_AT, started + READS_AGAIN_US);
        let answer = publisher.publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            &chain,
            &put(CongestionControl::Block),
        );
        let took_us = clock.now_us() - started;
        let given = sim.rooms_on_the_clock() == 0;
        answer.expect("a blocking chain given room within its wait is sent");
        let after = payload(5, 0, PAYLOAD);
        put_with_room(&sim, &publisher, &after);
        assert_one_write_cut(&sim, cut);
        assert!(
            given && took_us >= READS_AGAIN_US,
            "the chain did not wait for the room its first fragment's rest held (took {took_us} \
             us)"
        );
        assert_heard(
            &heard(&peer),
            &[warm, chain, after],
            "the peer rejoins the chain whole and hears the put after it",
        );
        assert!(!peer.ended(), "the peer's session ended");
        assert!(
            !SessionDrive::is_closed(&*publisher),
            "the publisher's session closed"
        );
    });
}

/// A droppable put whose frame a full stream cuts returns within its own wait, and the rest of the
/// frame leaves as the peer reads again, written by the session's read with no KeepAlive due and no
/// send behind it: a put of one frame is heard whole, at the clock the room came at. A chain cut so
/// is refused once its one wait is spent and is never heard, and holds nothing back: a blocking put
/// made as the peer reads again finds room at once, and it and a chain behind it are heard whole.
/// CONTROLS: the cut took part of a frame longer than it, and the peer hears none of it before it
/// reads. Turned red by a droppable frame that waits in its write (`StreamFlow::write_frame`), or by a
/// read that leaves the rest to the link's next send (`Session::write_rest_on`).
#[cfg(not(wz_runtime_link_owes))]
#[test]
fn a_droppable_put_a_full_stream_cuts_returns_in_its_wait_and_its_rest_leaves_as_the_peer_reads() {
    each_seed(|seed| {
        let runs = CUTS
            .into_iter()
            .flat_map(|cut| [PAYLOAD, CHAIN].map(|len| (cut, len)));
        for (cut, len) in runs {
            let what = format!("(cut {cut}, {len} bytes)");
            let sim = Sim::new(seed);
            let peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
            let publisher = publisher(&sim);
            sim.rest(&publisher);
            let warm = payload(0, 0, PAYLOAD);
            put_with_room(&sim, &publisher, &warm);
            let clock = sim.clock();
            let timed_put = |payload: &[u8], congestion| {
                let started = clock.now_us();
                let options = put(congestion);
                let answer =
                    publisher.publish_on_wire_all(KEY, &WireKey::literal(), payload, &options);
                (answer.is_ok(), clock.now_us() - started)
            };
            sim.cut_the_next_write(STAND_IN_AT, cut);
            let short = payload(6, 0, len);
            let answer = timed_put(&short, CongestionControl::Drop);
            assert_one_write_cut(&sim, cut);
            let mut expected = vec![warm];
            if len == PAYLOAD {
                assert_eq!(answer, (true, 0), "{what} its frame was sent at once");
                expected.push(short);
            } else {
                let waits = PushDeadline::drop_wait_us(&queue(), 1);
                assert_eq!(answer, (false, waits), "{what} refused after its one wait");
            }
            for _ in 0..3 {
                assert!(SessionDrive::step_once(&*publisher, 0).is_ok());
            }
            assert_heard(&heard(&peer), &expected[..1], "CONTROL: none of it yet");
            let given_us = clock.now_us();
            room_again(STAND_IN_AT);
            sim.rest(&publisher);
            assert_eq!(clock.now_us(), given_us, "CONTROL: no time has passed");
            assert_heard(
                &heard(&peer),
                &expected,
                &format!("{what} the rest leaves as the peer reads"),
            );
            for (n, len) in [(1, PAYLOAD), (2, CHAIN)] {
                let behind = payload(6, n, len);
                let answer = timed_put(&behind, CongestionControl::Block);
                assert_eq!(answer, (true, 0), "{what} a put finds room");
                expected.push(behind);
            }
            sim.rest(&publisher);
            assert_heard(
                &heard(&peer),
                &expected,
                &format!("{what} what follows is heard whole"),
            );
            assert!(!peer.ended(), "{what} the peer's session ended");
            assert_eq!(publisher.faces_up(), 1, "{what} the link stands");
        }
    });
}

/// A droppable chain of fragments put into a stream that takes part of its first and then nothing:
/// the session, its peer, and what the cut write was offered and took.
#[cfg(not(wz_runtime_link_owes))]
fn cut_chain(sim: &Sim, cut: usize) -> (StandIn, EngineHold<IpEngine>, (usize, usize)) {
    let peer = stand_in(sim, STAND_IN_AT, ROUTER_ZID);
    let publisher = publisher(sim);
    sim.rest(&publisher);
    sim.cut_the_next_write(STAND_IN_AT, cut);
    let chain = payload(8, 0, CHAIN);
    let options = put(CongestionControl::Drop);
    let refused = publisher.publish_on_wire_all(KEY, &WireKey::literal(), &chain, &options);
    assert!(refused.is_err(), "CONTROL: the chain found no room");
    assert_one_write_cut(sim, cut);
    (peer, publisher, sim.cut_writes()[0])
}

/// The rest of a fragment a full stream cut, of a droppable chain no more of which is sent, leaves by
/// the session's next step once the peer reads again: no send is made and no KeepAlive is due, as the
/// clock stands still. What leaves is read off the next write of the stream, cut in its turn. CONTROL:
/// the chain is refused, one write of it cut. Turned red by a read that leaves the rest to the link's
/// next send or KeepAlive (`Session::write_rest_on`).
#[cfg(not(wz_runtime_link_owes))]
#[test]
fn the_rest_of_a_cut_chain_leaves_without_a_keep_alive_or_a_send() {
    each_seed(|seed| {
        for cut in CUTS {
            let sim = Sim::new(seed);
            let (_peer, publisher, (offered, took)) = cut_chain(&sim, cut);
            let read_again_us = sim.clock().now_us();
            room_again(STAND_IN_AT);
            sim.cut_the_next_write(STAND_IN_AT, 1);
            for _ in 0..3 {
                assert!(SessionDrive::step_once(&*publisher, 0).is_ok());
            }
            assert_eq!(sim.clock().now_us(), read_again_us, "CONTROL: no time");
            assert_eq!(
                sim.cut_writes()[1..],
                [(offered - took, 1)],
                "(cut {cut}) the session's step writes the rest of the fragment on"
            );
            // The session ends with room for its Close.
            room_again(STAND_IN_AT);
            sim.rest(&publisher);
        }
    });
}

/// The puts behind a droppable chain a full stream cut go out once the peer reads again: a blocking one
/// made before it reads waits for it, and a droppable one and a chain behind that find room, each heard
/// whole. CONTROL: the chain is refused, one write of it cut. Turned red by a cut frame whose write
/// spends the link's wait for every send behind it (`RoomFound::note_spent` in
/// `StreamFlow::write_waiting`).
#[cfg(not(wz_runtime_link_owes))]
#[test]
fn the_puts_behind_a_cut_chain_go_out_once_the_peer_reads_again() {
    each_seed(|seed| {
        for cut in CUTS {
            let sim = Sim::new(seed);
            let (peer, publisher, _) = cut_chain(&sim, cut);
            sim.room_again_at(STAND_IN_AT, sim.clock().now_us() + READS_AGAIN_US);
            let puts = [
                (payload(8, 1, PAYLOAD), CongestionControl::Block),
                (payload(8, 2, PAYLOAD), CongestionControl::Drop),
                (payload(8, 3, CHAIN), CongestionControl::Block),
            ];
            let sent = puts.each_ref().map(|(payload, congestion)| {
                let options = put(*congestion);
                publisher
                    .publish_on_wire_all(KEY, &WireKey::literal(), payload, &options)
                    .is_ok()
            });
            assert_eq!(sent, [true; 3], "(cut {cut}) every put behind is sent");
            sim.rest(&publisher);
            assert_heard(
                &heard(&peer),
                &puts.map(|(payload, _)| payload),
                &format!("(cut {cut}) the peer hears every put behind, whole"),
            );
            assert!(!peer.ended(), "(cut {cut}) the peer's session ended");
        }
    });
}

/// The bytes of a put made into a batch window: three of them are one batch, longer than every cut
/// of [`CUTS`].
const WINDOWED: usize = 250;

/// A window's batch, written by a flush and taken by the stream in part wherever it is cut, is
/// finished before the window's next batch, written by the stop that closes it: the peer hears
/// every put of both, each whole and in order, and its session stands. CONTROL: one write was cut,
/// longer than what the stream took. Turned red by a write of a batch counted whole when the
/// stream took part of it (`StreamFlow::hand_over`, `StreamFlow::write_owed`), which puts the
/// next batch behind a torn one.
#[test]
fn a_windows_batch_the_stream_takes_in_part_is_finished_before_the_next_batch() {
    each_seed(|seed| {
        for cut in CUTS {
            let sim = Sim::new(seed);
            let peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
            let publisher = publisher(&sim);
            sim.rest(&publisher);
            let windowed = |n: u8| {
                let payload = payload(6, n, WINDOWED);
                publisher
                    .publish_on_wire_all(
                        KEY,
                        &WireKey::literal(),
                        &payload,
                        &put(CongestionControl::Block),
                    )
                    .expect("a put into the window is taken");
                payload
            };
            assert_eq!(publisher.batch_all(BatchStep::Start), 1);
            let mut expected: Vec<_> = (0..3).map(windowed).collect();
            sim.cut_the_next_write(STAND_IN_AT, cut);
            if !KEEPS_REST {
                sim.beside_withheld_room(|| room_again(STAND_IN_AT));
            }
            publisher.batch_all(BatchStep::Flush);
            assert_one_write_cut(&sim, cut);
            sim.beside_withheld_room(|| room_again(STAND_IN_AT));
            expected.push(windowed(3));
            publisher.batch_all(BatchStep::Stop);
            // Given here where neither waited for the room the rest of the first batch holds.
            room_again(STAND_IN_AT);
            sim.rest(&publisher);
            assert_heard(
                &heard(&peer),
                &expected,
                &format!("(cut {cut}) the peer hears every put of the two batches, each whole"),
            );
            assert!(!peer.ended(), "(cut {cut}) the peer's session ended");
        }
    });
}

/// An express put made into a batch window leaves at once in the frame the window holds open, with
/// the puts before it, and the window stays open for the puts after it: the peer hears the three
/// before any flush, and the one after them only once the window stops. CONTROL: the two puts
/// before the express one were held. Turned red by a build of one conduit whose place keeps an
/// express message for a drain its sender does not make (`TxRoute::push`,
/// `SessionLinkActions::sent_ahead`).
#[test]
fn an_express_put_takes_its_windows_frame_with_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
        let publisher = publisher(&sim);
        sim.rest(&publisher);
        let windowed = |n: u8, express: bool| {
            let payload = payload(9, n, WINDOWED / 2);
            publisher
                .publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    &payload,
                    &put(CongestionControl::Block).with_express(express),
                )
                .expect("a put into the window is taken");
            payload
        };
        assert_eq!(publisher.batch_all(BatchStep::Start), 1);
        let mut expected = vec![windowed(0, false), windowed(1, false)];
        sim.rest(&publisher);
        assert_heard(&heard(&peer), &[], "CONTROL: the window holds its puts");
        expected.push(windowed(2, true));
        sim.rest(&publisher);
        assert_heard(
            &heard(&peer),
            &expected,
            "the express put took the window's frame with it",
        );
        let after = windowed(3, false);
        sim.rest(&publisher);
        assert_heard(&heard(&peer), &expected, "the window is still open");
        publisher.batch_all(BatchStep::Stop);
        sim.rest(&publisher);
        expected.push(after);
        assert_heard(
            &heard(&peer),
            &expected,
            "the stop let the window's rest go",
        );
    });
}

/// A client's flush of its batch window returns once its link wrote the batch whole, wherever the
/// stream cut the write, as zenoh-pico's client writes its batch to its blocking socket before the
/// flush returns (`vendor/zenoh-pico/src/transport/common/tx.c`
/// @ `ret = _z_transport_tx_flush_buffer(ztc, peers);`): the flush spends the session's clock
/// until the peer reads again, and the peer hears every put of the window whole. CONTROL: one
/// write was cut. Turned red by a flush that hands its batch to the link and returns with the
/// rest of it owed (`Session::batch_all`).
#[test]
fn a_clients_flush_returns_once_its_link_wrote_the_batch_whole() {
    each_seed(|seed| {
        for cut in CUTS {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let client = sim.open_ip(publisher_config(&sim).with(|config| CoopConfig {
                whatami: WhatAmI::Client,
                ..config
            }));
            sim.rest(&client);
            assert_eq!(client.batch_all(BatchStep::Start), 1);
            let expected: Vec<_> = (0..3)
                .map(|n| {
                    let payload = payload(8, n, PAYLOAD);
                    client
                        .publish_on_wire_all(
                            KEY,
                            &WireKey::literal(),
                            &payload,
                            &put(CongestionControl::Block),
                        )
                        .expect("a put into the window is taken");
                    payload
                })
                .collect();
            sim.cut_the_next_write(STAND_IN_AT, cut);
            let clock = sim.clock();
            let started = clock.now_us();
            sim.room_again_at(STAND_IN_AT, started + READS_AGAIN_US);
            client.batch_all(BatchStep::Flush);
            let took_us = clock.now_us() - started;
            assert_one_write_cut(&sim, cut);
            assert!(
                !client.owes_write() && sim.rooms_on_the_clock() == 0,
                "(cut {cut}) the flush returned after {took_us} us with the rest of its batch \
                 owed, before the peer read again"
            );
            sim.rest(&client);
            assert_heard(
                &heard(&router),
                &expected,
                &format!("(cut {cut}) the router hears every put of the window, each whole"),
            );
            assert!(!router.ended(), "(cut {cut}) the router's session ended");
        }
    });
}

/// A client's batch door takes nothing of the session's lock where its link writes all it is
/// handed: the start and the stop each step the link's window under a hold of the link's send
/// place alone, and the stop reads what the link owes its stack under that same hold
/// (`Session::step_face_windows`), as zenoh-pico's batch takes its transmit lock alone. CONTROL:
/// the stop answers the window written, and the router hears each of its puts. Turned red by a
/// door that asks the session for its transport ahead of the step (`Session::batch_door`), or a
/// stop that reads what its link owes under the session's lock (`Session::batch_written`). Run
/// under each seed of `SEEDS`.
#[cfg(any(wz_face_places, wz_send_lock))]
#[test]
fn a_clients_batch_door_takes_no_session_where_its_link_owes_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let client = sim.open_ip(publisher_config(&sim).with(|config| CoopConfig {
            whatami: WhatAmI::Client,
            ..config
        }));
        sim.rest(&client);
        let takes = || client.takes.core.load(std::sync::atomic::Ordering::SeqCst);
        let before = takes();
        assert_eq!(client.batch_door(BatchStep::Start), Ok(true));
        assert_eq!(takes() - before, 0, "the start took the session's lock");
        let expected: Vec<_> = (0..3)
            .map(|n| {
                let payload = payload(9, n, PAYLOAD);
                client
                    .publish_on_wire_all(
                        KEY,
                        &WireKey::literal(),
                        &payload,
                        &put(CongestionControl::Block),
                    )
                    .expect("a put into the window is taken");
                payload
            })
            .collect();
        let before = takes();
        assert_eq!(
            client.batch_door(BatchStep::Stop),
            Ok(true),
            "CONTROL: the stop wrote the window"
        );
        assert_eq!(takes() - before, 0, "the stop took the session's lock");
        sim.rest(&client);
        assert_heard(
            &heard(&router),
            &expected,
            "the router hears every put of the window, each whole",
        );
    });
}

/// A start whose window stands open is refused and leaves it as it stood, with the put it holds,
/// as zenoh-pico's is; a flush sends what the window holds and leaves it open, so a start behind
/// one is refused too, and a stop alone lets the next start open one. A flush and a stop of a
/// session whose window is closed are taken. Turned red by a door that answers the second start as
/// the first (`Session::word_window` by a store), by one that opens the window afresh there, and by
/// a flush that closes the word. Run under each seed of `SEEDS`.
#[test]
fn a_start_on_an_open_window_is_refused_and_leaves_what_it_holds() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let client = sim.open_ip(publisher_config(&sim).with(|config| CoopConfig {
            whatami: WhatAmI::Client,
            ..config
        }));
        sim.rest(&client);
        for step in [BatchStep::Flush, BatchStep::Stop] {
            assert_eq!(client.batch_door(step), Ok(true), "{step:?} of no window");
        }
        let again = Err(crate::BatchRefused::AlreadyOpen);
        let expected = [payload(9, 0, PAYLOAD)];
        assert_eq!(client.batch_door(BatchStep::Start), Ok(true));
        client
            .publish_on_wire_all(
                KEY,
                &WireKey::literal(),
                &expected[0],
                &put(CongestionControl::Block),
            )
            .expect("a put into the window is taken");
        assert_eq!(client.batch_door(BatchStep::Start), again);
        sim.rest(&client);
        assert_eq!(
            heard(&router),
            Vec::<Vec<u8>>::new(),
            "the refused start left the put in the window"
        );
        assert_eq!(client.batch_door(BatchStep::Flush), Ok(true));
        sim.rest(&client);
        assert_heard(&heard(&router), &expected, "the flush sends the put");
        assert_eq!(client.batch_door(BatchStep::Start), again, "behind a flush");
        assert_eq!(client.batch_door(BatchStep::Stop), Ok(true));
        assert_eq!(
            client.batch_door(BatchStep::Start),
            Ok(true),
            "behind a stop"
        );
        assert_eq!(client.batch_door(BatchStep::Stop), Ok(true));
    });
}

/// A client's flush that left its link owing the rest of a cut write waits for the link's room
/// and walks the faces again, whose hold of the face's place writes the rest
/// (`Session::written_or_wait`): the face's place is tried by the step and again by the walk
/// after the wait, and the router hears every put whole. CONTROL: one write was cut. Turned red
/// by a wait that writes the link's debt over the face table under the session's lock
/// (`LinkSupervisor::write_owed_now`), which tries the face's place no second time. Run under
/// each seed of `SEEDS`. A link that keeps no rest has none for a walk to write: its flush wrote it
/// in the step (`a_clients_flush_returns_once_its_link_wrote_the_batch_whole`).
#[cfg(all(
    wz_window_waits,
    any(wz_face_places, wz_send_lock),
    any(feature = "push", all(feature = "listen", wz_face_places))
))]
#[test]
fn a_clients_flush_left_owing_writes_the_rest_through_the_faces_place_again() {
    each_seed(|seed| {
        let cut = CUTS[0];
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let client = sim.open_ip(publisher_config(&sim).with(|config| CoopConfig {
            whatami: WhatAmI::Client,
            ..config
        }));
        sim.rest(&client);
        assert_eq!(client.batch_door(BatchStep::Start), Ok(true));
        let expected: Vec<_> = (0..3)
            .map(|n| {
                let payload = payload(10, n, PAYLOAD);
                client
                    .publish_on_wire_all(
                        KEY,
                        &WireKey::literal(),
                        &payload,
                        &put(CongestionControl::Block),
                    )
                    .expect("a put into the window is taken");
                payload
            })
            .collect();
        sim.cut_the_next_write(STAND_IN_AT, cut);
        let started = sim.clock().now_us();
        sim.room_again_at(STAND_IN_AT, started + READS_AGAIN_US);
        let tries = || {
            client
                .takes
                .place_tries
                .load(std::sync::atomic::Ordering::SeqCst)
        };
        let before = tries();
        assert_eq!(
            client.batch_door(BatchStep::Flush),
            Ok(true),
            "the flush answered its window unwritten though the peer read again"
        );
        let tried = tries() - before;
        assert_one_write_cut(&sim, cut);
        assert!(
            tried >= 2,
            "the flush tried the face's place {tried} time(s): no walk after the wait wrote the rest"
        );
        assert!(
            !client.owes_write(),
            "the flush returned with the rest owed"
        );
        sim.rest(&client);
        assert_heard(
            &heard(&router),
            &expected,
            "the router hears every put of the window, each whole",
        );
    });
}

/// A put made into the window while a client's flush waits for its link's room stays in the window:
/// the flush writes what its step handed the link and no more, and returns at its one wait, so a
/// program whose other threads go on writing into the window does not hold it. The router hears
/// the flushed puts after the flush, and the late one after the stop. CONTROL: one write was cut,
/// and the late put was made once, inside the wait. Turned red by a wait that flushes the window
/// again (`Session::step_written`), which hands the link the late put too. Run under each seed of
/// `SEEDS`. Where a link keeps no rest the flush waits in its write, under the transmit lock the
/// late put would take, as zenoh-pico's does, so no put comes between.
#[cfg(wz_runtime_link_owes)]
#[test]
fn a_clients_flush_left_owing_leaves_a_put_made_meanwhile_in_the_window() {
    each_seed(|seed| {
        let cut = CUTS[0];
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let client = sim.open_ip(publisher_config(&sim).with(|config| CoopConfig {
            whatami: WhatAmI::Client,
            ..config
        }));
        sim.rest(&client);
        assert_eq!(client.batch_door(BatchStep::Start), Ok(true));
        let mut expected: Vec<_> = (0..3).map(|n| payload(11, n, WINDOWED)).collect();
        for payload in &expected {
            client
                .publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    payload,
                    &put(CongestionControl::Block),
                )
                .expect("a put into the window is taken");
        }
        sim.cut_the_next_write(STAND_IN_AT, cut);
        let late = payload(11, 3, WINDOWED);
        let made = std::rc::Rc::new(std::cell::Cell::new(0));
        {
            let (client, late) = (client.clone(), late.clone());
            let made = std::rc::Rc::clone(&made);
            sim.beside_withheld_room(move || {
                room_again(STAND_IN_AT);
                client
                    .publish_on_wire_all(
                        KEY,
                        &WireKey::literal(),
                        &late,
                        &put(CongestionControl::Block),
                    )
                    .expect("a put into the window is taken while the flush waits");
                made.set(made.get() + 1);
            });
        }
        assert_eq!(
            client.batch_door(BatchStep::Flush),
            Ok(true),
            "the flush answered its puts unwritten though the peer read again"
        );
        assert_one_write_cut(&sim, cut);
        assert_eq!(made.get(), 1, "CONTROL: one put was made inside the wait");
        sim.rest(&client);
        assert_heard(
            &heard(&router),
            &expected,
            "the flush wrote its own puts and left the late one in the window",
        );
        assert_eq!(client.batch_door(BatchStep::Stop), Ok(true));
        sim.rest(&client);
        expected.push(late);
        assert_heard(
            &heard(&router),
            &expected,
            "the stop wrote the put made while the flush waited",
        );
    });
}

/// A client's window of three puts that `step` hands a link whose stream takes two bytes of it and
/// then nothing: the session, its router and the puts. The step returns once the wait of a message that
/// may not be dropped is spent, and answers sent what its link still holds. CONTROL: one write was cut.
fn a_late_window(sim: &Sim, step: BatchStep) -> (StandIn, EngineHold<IpEngine>, Vec<Vec<u8>>) {
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let client = sim.open_ip(publisher_config(sim).with(|config| CoopConfig {
        whatami: WhatAmI::Client,
        ..config
    }));
    sim.rest(&client);
    assert_eq!(client.batch_all(BatchStep::Start), 1);
    let puts: Vec<_> = (0..3)
        .map(|n| {
            let payload = payload(9, n, PAYLOAD);
            client
                .publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    &payload,
                    &put(CongestionControl::Block),
                )
                .expect("a put into the window is taken");
            payload
        })
        .collect();
    sim.cut_the_next_write(STAND_IN_AT, 2);
    let clock = sim.clock();
    let started = clock.now_us();
    let stepped = client.batch_step(step);
    let took_us = clock.now_us() - started;
    assert_one_write_cut(sim, 2);
    assert!(
        stepped.written && client.owes_write(),
        "{step:?} answered {stepped:?} with a rest of its batch left"
    );
    assert!(
        (CLOSE_WAIT_US..2 * CLOSE_WAIT_US).contains(&took_us),
        "{step:?} gave up after {took_us} us, not at the blocking wait of {CLOSE_WAIT_US} us"
    );
    (router, client, puts)
}

/// A client's flush or stop whose peer reads nothing within the wait of a message that may not be
/// dropped returns once that wait is spent, and answers the batch its link began sent, as a put it began
/// is: the rest is late and not lost, written whole once the peer reads again. The router hears every put
/// of the window, once, and keeps the session: a window answered as refused would be sent again by its
/// program, and what it held be heard twice. CONTROL: one write was cut.
/// Turned red by a flush that answers as refused what its link writes later
/// (`Session::written_or_wait`), or waits past the bound, or by a link that ends for a frame its peer
/// read in part.
#[test]
fn a_clients_flush_whose_peer_reads_nothing_answers_sent_what_leaves_later() {
    for step in [BatchStep::Flush, BatchStep::Stop] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (router, client, puts) = a_late_window(&sim, step);
            if !KEEPS_REST {
                assert_the_cut_frame_goes_on(&sim, &client, &router, &puts);
                return;
            }
            room_again(STAND_IN_AT);
            sim.rest(&client);
            assert_heard(
                &heard(&router),
                &puts,
                "the router hears every put of the window, each whole",
            );
            assert!(!router.ended(), "the router's session ended");
        });
    }
}

/// What a flush or a stop answered sent as late and its link then never writes is counted lost once:
/// where the peer leaves before it reads, and where the session closes and the close's own wait ends with
/// no room. The puts before it left in batches of their own, as the window filled, and are heard.
/// CONTROL: nothing is counted as the step answers.
#[cfg(all(feature = "listen", feature = "send-wait"))]
#[test]
fn a_late_window_that_never_leaves_is_counted_lost_once() {
    /// The steps a session has to find that its one link ended.
    const ENDS_WITHIN: usize = 64;
    for step in [BatchStep::Flush, BatchStep::Stop] {
        for peer_leaves in [true, false] {
            each_seed(|seed| {
                let case = format!("{step:?}, the peer leaves: {peer_leaves}");
                let sim = Sim::new(seed);
                let (router, client, puts) = a_late_window(&sim, step);
                assert_eq!(client.messages_lost(), Some(0), "CONTROL: {case}");
                if peer_leaves {
                    sim.end_stream_at(STAND_IN_AT);
                    let ended = (0..ENDS_WITHIN).any(|_| {
                        let stepped = SessionDrive::step_once(&*client, 0);
                        sim.turn();
                        stepped.is_err()
                    });
                    assert!(ended, "CONTROL: the session ends with its link, {case}");
                }
                SessionDrive::close(&*client);
                sim.turns_to_rest();
                assert_heard(&heard(&router), &puts[..2], &case);
                assert_eq!(client.messages_lost(), Some(1), "{case}");
            });
        }
    }
}

/// A client's flush on a stack whose wait for room ends at once, as one that makes no waits
/// (`NoWaits`), passes the time on the session's sleeps and asks that wait not once: it returns
/// once the peer reads again, written and with nothing owed, and the router hears every put of the
/// window whole. CONTROL: one write was cut. Turned red by a flush that asks such a stack's wait
/// for room (`Session::batch_written`), which spins with the clock standing.
#[test]
fn a_clients_flush_on_a_stack_that_makes_no_room_waits_sleeps_until_its_peer_reads() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let client = sim.open_ip(publisher_config(&sim).with(|config| CoopConfig {
            whatami: WhatAmI::Client,
            ..config
        }));
        sim.rest(&client);
        assert_eq!(client.batch_all(BatchStep::Start), 1);
        let expected: Vec<_> = (0..3)
            .map(|n| {
                let payload = payload(11, n, PAYLOAD);
                client
                    .publish_on_wire_all(
                        KEY,
                        &WireKey::literal(),
                        &payload,
                        &put(CongestionControl::Block),
                    )
                    .expect("a put into the window is taken");
                payload
            })
            .collect();
        sim.cut_the_next_write(STAND_IN_AT, 2);
        let clock = sim.clock();
        let started = clock.now_us();
        sim.room_again_at(STAND_IN_AT, started + READS_AGAIN_US);
        sim.end_room_waits_at_once(true);
        let stepped = client.batch_step(BatchStep::Flush);
        let asked = sim.room_asked_at_once();
        sim.end_room_waits_at_once(false);
        let took_us = clock.now_us() - started;
        assert_one_write_cut(&sim, 2);
        assert_eq!(
            asked, 0,
            "the flush asked a wait for room that ends at once"
        );
        assert!(
            stepped.written && !client.owes_write() && took_us >= READS_AGAIN_US,
            "the flush answered {stepped:?} after {took_us} us, the peer reading again at \
             {READS_AGAIN_US} us"
        );
        sim.rest(&client);
        assert_heard(
            &heard(&router),
            &expected,
            "the router hears every put of the window, each whole",
        );
        assert!(!router.ended(), "the router's session ended");
    });
}

/// A client's flush on a stack whose wait for room ends at once, whose peer reads nothing, gives
/// up at the wait of a message that may not be dropped, spent on the session's sleeps, and
/// answers sent the batch its link began, which the router hears once it reads again. CONTROL: one
/// write was cut. Turned red by a flush that asks
/// such a stack's wait for room (`Session::batch_written`), which never reaches
/// its bound.
#[test]
fn a_clients_flush_on_a_stack_that_makes_no_room_waits_gives_up_at_the_blocking_wait() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let client = sim.open_ip(publisher_config(&sim).with(|config| CoopConfig {
            whatami: WhatAmI::Client,
            ..config
        }));
        sim.rest(&client);
        assert_eq!(client.batch_all(BatchStep::Start), 1);
        let only = payload(12, 0, PAYLOAD);
        client
            .publish_on_wire_all(
                KEY,
                &WireKey::literal(),
                &only,
                &put(CongestionControl::Block),
            )
            .expect("a put into the window is taken");
        sim.cut_the_next_write(STAND_IN_AT, 2);
        let clock = sim.clock();
        let started = clock.now_us();
        sim.end_room_waits_at_once(true);
        let stepped = client.batch_step(BatchStep::Flush);
        let asked = sim.room_asked_at_once();
        sim.end_room_waits_at_once(false);
        let took_us = clock.now_us() - started;
        assert_one_write_cut(&sim, 2);
        assert_eq!(
            asked, 0,
            "the flush asked a wait for room that ends at once"
        );
        assert!(
            stepped.written && client.owes_write(),
            "the flush answered {stepped:?} with a rest of its batch left"
        );
        assert!(
            (CLOSE_WAIT_US..2 * CLOSE_WAIT_US).contains(&took_us),
            "the flush gave up after {took_us} us, not at the blocking wait of {CLOSE_WAIT_US} us"
        );
        if !KEEPS_REST {
            assert_the_cut_frame_goes_on(&sim, &client, &router, &[only]);
            return;
        }
        room_again(STAND_IN_AT);
        sim.rest(&client);
        assert_heard(&heard(&router), &[only], "the router hears the put, late");
        assert!(!router.ended(), "the router's session ended");
    });
}

/// A peer's flush is held by a cut batch no longer than its rest has no room, and answers written: a
/// link that keeps the rest owes it and the flush spends none of the session's clock, as
/// zenoh-pico's peer writes to sockets that do not block; one that keeps none writes it in the
/// flush, which returns as the peer reads again, and the peer hears the put. The rest kept is
/// written whole later (`a_windows_batch_the_stream_takes_in_part_is_finished_before_the_next_batch`).
/// CONTROL: one write was cut. Turned red by a flush that waits past the room, or by a place
/// that reads what its link owes off another link than the one its row holds (`RowLink::facts`).
#[test]
fn a_peers_flush_waits_for_a_cut_batchs_rest_only_where_its_link_keeps_none() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
        let publisher = publisher(&sim);
        sim.rest(&publisher);
        assert_eq!(publisher.batch_all(BatchStep::Start), 1);
        let only = payload(10, 0, PAYLOAD);
        publisher
            .publish_on_wire_all(
                KEY,
                &WireKey::literal(),
                &only,
                &put(CongestionControl::Block),
            )
            .expect("a put into the window is taken");
        sim.cut_the_next_write(STAND_IN_AT, 2);
        let clock = sim.clock();
        let started = clock.now_us();
        let held_us = if KEEPS_REST { 0 } else { READS_AGAIN_US };
        sim.room_again_at(STAND_IN_AT, started + READS_AGAIN_US);
        let stepped = publisher.batch_step(BatchStep::Flush);
        let took_us = clock.now_us() - started;
        assert_one_write_cut(&sim, 2);
        assert!(
            stepped.written && took_us == held_us && publisher.owes_write() == KEEPS_REST,
            "the peer's flush answered {stepped:?} after {took_us} us"
        );
        room_again(STAND_IN_AT);
        sim.rest(&publisher);
        assert_heard(&heard(&peer), &[only], "the peer hears the put whole");
    });
}

/// A KeepAlive the stream takes in part, inside its length or behind it, is finished before the
/// put behind it: the peer hears that put whole and its session stands. CONTROL: the write cut is
/// the KeepAlive's, a length of two bytes and the message's one. Turned red by a control write
/// counted whole when the stream took part of it (`StreamFlow::hand_over`).
#[test]
fn a_keep_alive_the_stream_takes_in_part_is_finished_before_the_put_behind_it() {
    each_seed(|seed| {
        for cut in [1, 2] {
            let sim = Sim::new(seed);
            let peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
            let publisher = publisher(&sim);
            sim.rest(&publisher);
            sim.cut_the_next_write(STAND_IN_AT, cut);
            if !KEEPS_REST {
                sim.beside_withheld_room(|| room_again(STAND_IN_AT));
            }
            assert_eq!(SessionDrive::send_keep_alive(&*publisher), Ok(()));
            assert_eq!(
                sim.cut_writes(),
                [(3, cut)],
                "CONTROL: the KeepAlive is cut"
            );
            let behind = payload(7, 0, PAYLOAD);
            sim.beside_withheld_room(|| room_again(STAND_IN_AT));
            publisher
                .publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    &behind,
                    &put(CongestionControl::Block),
                )
                .expect("the put behind the rest of the KeepAlive is sent");
            // Given here where the put waited for no room.
            room_again(STAND_IN_AT);
            sim.rest(&publisher);
            assert_heard(
                &heard(&peer),
                &[behind],
                &format!("(cut {cut}) the peer hears the put behind the KeepAlive, whole"),
            );
            assert!(!peer.ended(), "(cut {cut}) the peer's session ended");
        }
    });
}

/// A session that closes while the stream holds part of a put's frame writes the rest of it, then,
/// where its queue tells its end, its Close, once the peer reads again within the close's window:
/// the peer hears the put whole and is told the Close, and where the close writes none
/// hears the put whole and reads the stream's end. A link whose ring holds one record
/// (`RING_RECORDS`), the rest of the put's frame, writes its Close behind it in a build whose
/// sessions tell their end (`close-tells-peers`), and without the feature has no place for it. A
/// Close cut itself is finished likewise. CONTROL: one write was cut, longer than what the stream
/// took. Turned red by a close that writes its Close inside the rest of a frame, or lets the stream
/// go with part of a frame on it (`LinkSupervisor::end_faces`), or keeps no Close for that record
/// (`StreamFlow::write_kept_close`).
#[test]
fn a_close_finishes_the_frame_the_stream_took_in_part() {
    each_seed(|seed| {
        for tells in [true, false] {
            // Where the put's frame is cut, then where the Close's is: inside its length, right
            // behind it, and inside the message.
            let of_the_put = CUTS.map(|cut| (true, cut));
            let of_the_close = [1, 2, 3].map(|cut| (false, cut));
            for (cuts_put, cut) in of_the_put.into_iter().chain(of_the_close) {
                if !cuts_put && !tells {
                    continue;
                }
                let sim = Sim::new(seed);
                let peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
                let publisher = publisher_telling(&sim, tells);
                sim.rest(&publisher);
                if cuts_put {
                    sim.cut_the_next_write(STAND_IN_AT, cut);
                    if !KEEPS_REST {
                        sim.beside_withheld_room(|| room_again(STAND_IN_AT));
                    }
                }
                let last = payload(8, 0, PAYLOAD);
                publisher
                    .publish_on_wire_all(
                        KEY,
                        &WireKey::literal(),
                        &last,
                        &put(CongestionControl::Block),
                    )
                    .expect("the put before the close is sent");
                if !cuts_put {
                    sim.rest(&publisher);
                    sim.cut_the_next_write(STAND_IN_AT, cut);
                }
                sim.beside_withheld_room(|| room_again(STAND_IN_AT));
                SessionDrive::close(&*publisher);
                assert_one_write_cut(&sim, cut);
                sim.turns_to_rest();
                assert_heard(
                    &heard(&peer),
                    &[last],
                    &format!(
                        "(told {tells}, put {cuts_put}, cut {cut}) the peer hears the put whole"
                    ),
                );
                assert!(
                    peer.ended(),
                    "(told {tells}, cut {cut}) the peer's session goes on"
                );
                let has_place =
                    !KEEPS_REST || RING_RECORDS > 1 || cfg!(feature = "close-tells-peers");
                assert_eq!(
                    peer.read_a_close(),
                    tells && (has_place || !cuts_put),
                    "(told {tells}, put {cuts_put}, cut {cut}) whether the peer read a Close"
                );
            }
        }
    });
}

/// Where the second peer accepts, beside the first stand-in's address.
#[cfg(feature = "listen")]
const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);

/// A peer with two peer faces, the stream of one cut partway into a frame, keeps each face's
/// stream whole and apart: the cut face's peer hears every put written to it, each whole and in
/// order, once its stream takes bytes again, and the other face's peer hears every put, the
/// droppable one the cut face had no room for among them, as zenoh-pico's peer flush sends one
/// batch to each peer in turn and here judges each face's room on its own. CONTROLS: a put with
/// room reaches both peers; the cut took part of a frame longer than it; a droppable put found the
/// cut link full. Turned red by a write that counts what the stream took of a frame as the whole of
/// it (`StreamFlow::hand_over`, `StreamFlow::write_owed`), or by a blocking put refused at its
/// first want of the cut face's room (`Session::passes_until_room`).
#[cfg(feature = "listen")]
#[test]
fn a_cut_stream_to_one_peer_tears_no_frame_on_it_and_holds_no_put_from_the_other() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let cut_peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
        let free_peer = stand_in(&sim, SECOND_AT, 0xc8);
        let publisher = publisher(&sim);
        publisher
            .attach_face(&format!("tcp/{SECOND_AT}"))
            .expect("the second peer is dialled");
        sim.steps_until(&publisher, 0, "both faces to be up", || {
            publisher.faces_up() == 2
        });
        sim.rest(&publisher);
        let warm = payload(0, 0, PAYLOAD);
        put_with_room(&sim, &publisher, &warm);
        for peer in [&cut_peer, &free_peer] {
            assert_heard(
                &heard(peer),
                std::slice::from_ref(&warm),
                "CONTROL: a put with room reaches both peers",
            );
        }
        let cut = 194;
        let puts = put_through_a_cut(&sim, &publisher, STAND_IN_AT, cut, true);
        assert_the_waits(&sim, &puts, cut);
        let mut through_the_cut = vec![warm.clone()];
        through_the_cut.extend(puts.heard_through_the_cut());
        assert_heard(
            &heard(&cut_peer),
            &through_the_cut,
            "the cut face's peer hears every put written to it, each whole, in order",
        );
        let mut with_room = vec![warm, puts.first.clone()];
        with_room.extend(puts.droppable.iter().map(|(payload, _)| payload.clone()));
        with_room.push(puts.last.clone());
        assert_heard(
            &heard(&free_peer),
            &with_room,
            "the other face's peer hears every put, the one the cut face had no room for among them",
        );
        assert!(
            !cut_peer.ended() && !free_peer.ended(),
            "a peer's session ended"
        );
        assert_eq!(publisher.faces_up(), 2, "a face is down");
    });
}

/// A publisher with a face to each of two peers that read nothing from here on, both its links filled
/// by droppable puts.
#[cfg(feature = "listen")]
struct TwoFullLinks {
    peers: [StandIn; 2],
    publisher: EngineHold<IpEngine>,
    /// The puts its links took, each of which waited for nothing.
    taken: Vec<Vec<u8>>,
    /// Whether the first they had no room for was answered as sent, and how long it waited.
    refused: Option<(bool, u64)>,
}

#[cfg(feature = "listen")]
fn two_full_links(sim: &Sim) -> TwoFullLinks {
    let peers = [
        stand_in(sim, STAND_IN_AT, ROUTER_ZID),
        stand_in(sim, SECOND_AT, 0xc8),
    ];
    let publisher = publisher(sim);
    publisher
        .attach_face(&format!("tcp/{SECOND_AT}"))
        .expect("the second peer is dialled");
    sim.steps_until(&publisher, 0, "both faces to be up", || {
        publisher.faces_up() == 2
    });
    sim.rest(&publisher);
    sim.withhold_room(STAND_IN_AT);
    sim.withhold_room(SECOND_AT);
    let (taken, refused) = droppable_puts_until_one_waits(sim, &publisher);
    TwoFullLinks {
        peers,
        publisher,
        taken,
        refused,
    }
}

/// Put droppable messages into links that take nothing until one waits for room: those answered at
/// once, and what the one that waited was answered, if one was made to (at most [`FILL_AT_MOST`]).
#[cfg(feature = "listen")]
fn droppable_puts_until_one_waits(
    sim: &Sim,
    publisher: &EngineHold<IpEngine>,
) -> (Vec<Vec<u8>>, Option<(bool, u64)>) {
    let mut taken = Vec::new();
    let waited = (0..FILL_AT_MOST).find_map(|n| {
        let payload = payload(2, n, PAYLOAD);
        let answer = timed_put(sim, publisher, &payload, CongestionControl::Drop);
        if answer.1 > 0 {
            return Some(answer);
        }
        taken.push(payload);
        None
    });
    (taken, waited)
}

/// Whether a put of `payload` under `congestion` is answered as sent, and how long it took on the
/// session's clock.
#[cfg(feature = "listen")]
fn timed_put(
    sim: &Sim,
    publisher: &EngineHold<IpEngine>,
    payload: &[u8],
    congestion: CongestionControl,
) -> (bool, u64) {
    let started = sim.clock().now_us();
    let answer = publisher.publish_on_wire_all(KEY, &WireKey::literal(), payload, &put(congestion));
    (answer.is_ok(), sim.clock().now_us() - started)
}

/// A droppable put two peers have no room for waits `wait_before_drop` once over them both, whichever
/// way its sends wait, and is told. Turned red by a send that gives each link the put's whole wait
/// (`Session::write_lane`, `Session::send_on_links`).
#[cfg(feature = "listen")]
#[test]
fn a_droppable_put_to_two_full_links_waits_once_in_all() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let full = two_full_links(&sim);
        assert!(!full.taken.is_empty(), "the links take puts until full");
        assert_eq!(full.refused, Some((false, DROP_WAIT_US)), "one wait, told");
        assert!(
            !full.peers.iter().any(StandIn::ended),
            "a peer's session ended"
        );
        assert_eq!(full.publisher.faces_up(), 2, "a drop ends no link");
    });
}

/// A droppable put that sends a window's batch to a stream that takes nothing waits its own wait alone,
/// though the batch holds a put that may not be dropped: it is told it found no room, the batch stands
/// whole, and the peer hears that one, and what was put after it, once it reads again. Alike where a
/// droppable put joined the batch before. CONTROL: every put of the batch was answered at once. Turned
/// red by a batch written within the wait of the put that opened it, or by one given up with the
/// droppable put (`StreamFlow::let_wait`).
#[cfg(feature = "listen")]
#[test]
fn a_droppable_put_that_sends_a_blocking_puts_batch_waits_its_own_wait_alone() {
    each_seed(|seed| {
        for (len, joined) in [(PAYLOAD - 100, false), (PAYLOAD / 2 - 50, true)] {
            let sim = Sim::new(seed);
            let router = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
            let publisher = publisher(&sim);
            sim.rest(&publisher);
            assert_eq!(publisher.batch_all(BatchStep::Start), 1, "the window");
            sim.withhold_room(STAND_IN_AT);
            let mut batch = vec![payload(1, 0, len)];
            let mut puts = vec![CongestionControl::Block];
            if joined {
                batch.push(payload(1, 1, len));
                puts.push(CongestionControl::Drop);
            }
            for (payload, congestion) in batch.iter().zip(puts) {
                let answer = timed_put(&sim, &publisher, payload, congestion);
                assert_eq!(answer, (true, 0), "CONTROL: into the batch");
            }
            let (behind, refused) = droppable_puts_until_one_waits(&sim, &publisher);
            assert_eq!(
                refused,
                Some((false, DROP_WAIT_US)),
                "joined {joined}: its own wait, told"
            );
            batch.extend(behind);
            room_again(STAND_IN_AT);
            let after = payload(3, 0, PAYLOAD);
            let answer = timed_put(&sim, &publisher, &after, CongestionControl::Block);
            assert_eq!(answer, (true, 0), "joined {joined}: the next");
            assert_eq!(publisher.batch_all(BatchStep::Stop), 1);
            sim.rest(&publisher);
            batch.push(after);
            assert_heard(
                &heard(&router),
                &batch,
                "the peer hears the batch and what was put after it",
            );
            assert_eq!(publisher.faces_up(), 1, "a drop ends no link");
        }
    });
}

/// The window a refused droppable put met a full stream with stays the window it was: a client's flush
/// of it waits as the put in it that may not be dropped would. It comes back written once the peer
/// reads again, which hears that put, or, where the peer reads nothing for that whole wait, comes back
/// then, and not at once as a flush of an empty window does: answered sent where its link holds the
/// batch, which the peer then hears late, and as refused where it was given up, which no one hears and
/// is counted lost once. CONTROL: the droppable put was refused
/// once its own wait was spent. Turned red by a batch handed to a stream that takes none of it, as
/// answered sent there, for the put that may be dropped (`StreamFlow::takes_now`).
#[cfg(feature = "listen")]
#[test]
fn a_flush_after_a_refused_droppable_put_waits_as_the_window_it_left_would() {
    each_seed(|seed| {
        for reads_again in [true, false] {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let client = sim.open_ip(publisher_config(&sim).with(|config| CoopConfig {
                whatami: WhatAmI::Client,
                ..config
            }));
            sim.rest(&client);
            assert_eq!(client.batch_all(BatchStep::Start), 1);
            sim.withhold_room(STAND_IN_AT);
            let mut window = vec![payload(1, 0, PAYLOAD - 100)];
            let answer = timed_put(&sim, &client, &window[0], CongestionControl::Block);
            assert_eq!(answer, (true, 0), "CONTROL: into the batch");
            let (behind, refused) = droppable_puts_until_one_waits(&sim, &client);
            assert_eq!(refused, Some((false, DROP_WAIT_US)), "CONTROL: refused");
            window.extend(behind);
            let started = sim.clock().now_us();
            if reads_again {
                sim.room_again_at(STAND_IN_AT, started + READS_AGAIN_US);
            }
            #[cfg(feature = "send-wait")]
            let before = client.messages_lost();
            let stepped = client.batch_step(BatchStep::Flush);
            let took_us = sim.clock().now_us() - started;
            if reads_again {
                assert!(stepped.written && !client.owes_write(), "{stepped:?}");
                assert_eq!(took_us, READS_AGAIN_US, "as the peer read again");
                sim.rest(&client);
                assert_heard(&heard(&router), &window, "the puts in the window");
            } else {
                assert!(
                    (CLOSE_WAIT_US..2 * CLOSE_WAIT_US).contains(&took_us),
                    "the flush came back after {took_us} us"
                );
                room_again(STAND_IN_AT);
                sim.rest(&client);
                let hears = heard(&router);
                assert!(window.starts_with(&hears), "{stepped:?}: in their order");
                assert_eq!(
                    stepped.written,
                    hears.len() == window.len(),
                    "{stepped:?}: {} of {} are heard",
                    hears.len(),
                    window.len()
                );
                #[cfg(feature = "send-wait")]
                {
                    let gone = (window.len() - hears.len()) as u64;
                    let lost = before.map(|before| before + gone);
                    assert_eq!(client.messages_lost(), lost, "{stepped:?}: counted once");
                }
            }
        }
    });
}

/// Where each link's room is waited for in its own send, a droppable put whose first peer reads again
/// within the wait has for the second what the first left of it: the first hears the put, the second
/// where it reads again in time, and the put returns as it does or as its one wait ends. Turned red by
/// a second link asked for the whole wait, or for none of it once the first waited.
#[cfg(all(feature = "listen", wz_in_place))]
#[test]
fn a_droppable_put_has_for_its_next_link_what_the_one_before_left_of_its_wait() {
    const FIRST_US: u64 = DROP_WAIT_US / 4;
    each_seed(|seed| {
        for second_us in [Some(DROP_WAIT_US / 2), None] {
            let sim = Sim::new(seed);
            let TwoFullLinks {
                peers: [first, second],
                publisher,
                taken,
                ..
            } = two_full_links(&sim);
            let now_us = sim.clock().now_us();
            sim.room_again_at(STAND_IN_AT, now_us + FIRST_US);
            if let Some(second_us) = second_us {
                sim.room_again_at(SECOND_AT, now_us + second_us);
            }
            let short = payload(4, 0, PAYLOAD);
            assert_eq!(
                timed_put(&sim, &publisher, &short, CongestionControl::Drop),
                (true, second_us.unwrap_or(DROP_WAIT_US)),
                "the second peer reads again at {second_us:?}"
            );
            room_again(SECOND_AT);
            sim.rest(&publisher);
            let in_time = taken.len() + usize::from(second_us.is_some());
            let mut expected = taken;
            expected.push(short);
            assert_heard(&heard(&first), &expected, "the first peer hears the put");
            assert_heard(
                &heard(&second),
                &expected[..in_time],
                "the second peer hears it where it read again in time",
            );
        }
    });
}

/// What one droppable put left of its wait bounds no put after it: where each link's room is waited for
/// in its own send, a droppable put the second link alone has no room for waits its whole wait there,
/// and a blocking one, whose wait is each peer's, the whole of its own on the second however long it
/// waited on the first. CONTROL: a put before it waited on both links. Turned red by a bound the walk
/// of a put's links leaves on one (`SessionLinkActions::with_wait_left`), or by a blocking put
/// bounded as a droppable one is.
#[cfg(all(feature = "listen", wz_in_place))]
#[test]
fn what_a_droppable_put_left_of_its_wait_bounds_no_put_after_it() {
    each_seed(|seed| {
        for (congestion, first_us, took_us) in [
            (CongestionControl::Drop, None, DROP_WAIT_US),
            (
                CongestionControl::Block,
                Some(CLOSE_WAIT_US / 2),
                CLOSE_WAIT_US,
            ),
        ] {
            let sim = Sim::new(seed);
            let full = two_full_links(&sim);
            assert!(full.refused.is_some(), "CONTROL: a put waited on both");
            let now_us = sim.clock().now_us();
            match first_us {
                Some(first_us) => sim.room_again_at(STAND_IN_AT, now_us + first_us),
                None => room_again(STAND_IN_AT),
            }
            sim.room_again_at(SECOND_AT, now_us + CLOSE_WAIT_US);
            let behind = payload(4, 0, PAYLOAD);
            assert_eq!(
                timed_put(&sim, &full.publisher, &behind, congestion),
                (true, took_us),
                "{congestion:?}: the second link is waited for its whole wait"
            );
            assert_eq!(full.publisher.faces_up(), 2, "{congestion:?}: both stand");
        }
    });
}

/// A session with two peer faces that closes while the stream of one holds part of a put's frame
/// tells each peer its end: the cut face's peer hears the put whole and reads the Close behind it,
/// and the other face's peer hears the same, whichever lock a send to a face is made under. Where a
/// link keeps no rest the put wrote that frame whole, and the close finds nothing held. CONTROL:
/// one write was cut, longer than what the stream took. Turned red by a close of one face that
/// waits for another's, or by a link of one record (`RING_RECORDS`) that keeps no Close for it
/// (`StreamFlow::write_kept_close`).
#[cfg(all(feature = "listen", feature = "close-tells-peers"))]
#[test]
fn a_close_tells_both_peers_while_one_stream_holds_part_of_a_frame() {
    each_seed(|seed| {
        for cut in CUTS {
            let sim = Sim::new(seed);
            let cut_peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
            let free_peer = stand_in(&sim, SECOND_AT, 0xc8);
            let publisher = publisher_telling(&sim, true);
            publisher
                .attach_face(&format!("tcp/{SECOND_AT}"))
                .expect("the second peer is dialled");
            sim.steps_until(&publisher, 0, "both faces to be up", || {
                publisher.faces_up() == 2
            });
            sim.rest(&publisher);
            sim.cut_the_next_write(STAND_IN_AT, cut);
            let last = payload(9, 0, PAYLOAD);
            if !KEEPS_REST {
                sim.beside_withheld_room(|| room_again(STAND_IN_AT));
            }
            publisher
                .publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    &last,
                    &put(CongestionControl::Block),
                )
                .expect("the put before the close is sent");
            if KEEPS_REST {
                sim.beside_withheld_room(|| room_again(STAND_IN_AT));
            }
            SessionDrive::close(&*publisher);
            assert_one_write_cut(&sim, cut);
            sim.turns_to_rest();
            for (peer, which) in [(&cut_peer, "cut"), (&free_peer, "other")] {
                assert_heard(
                    &heard(peer),
                    std::slice::from_ref(&last),
                    &format!("(cut {cut}) the {which} face's peer hears the put whole"),
                );
                assert!(
                    peer.read_a_close(),
                    "(cut {cut}) the {which} face's peer read no Close"
                );
            }
        }
    });
}

/// The most pushes a torn stream's peer makes before the session's reader must have ended the
/// link: enough to fill the longest batch a length read out of place can name.
#[cfg(all(feature = "listen", feature = "connectivity"))]
const TORN_PUSHES: usize = 1 + 0xFFFF / PAYLOAD;

/// What [`KEY`]'s subscriber on the session under test heard.
#[cfg(all(feature = "listen", feature = "connectivity"))]
type Heard = Arc<Mutex<Vec<Vec<u8>>>>;

/// A session with a subscriber on [`KEY`] and two peer faces up, the stand-ins behind them, the
/// first at [`STAND_IN_AT`], what the subscriber hears, and why each face that goes did.
#[cfg(all(feature = "listen", feature = "connectivity"))]
struct Reading {
    sim: Sim,
    tearing: StandIn,
    whole: StandIn,
    session: EngineHold<IpEngine>,
    heard: Heard,
    departures: Arc<Mutex<Vec<LinkCause>>>,
}

#[cfg(all(feature = "listen", feature = "connectivity"))]
impl Reading {
    fn new(seed: u64) -> Self {
        let sim = Sim::new(seed);
        let tearing = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
        let whole = stand_in(&sim, SECOND_AT, 0xc8);
        let session = publisher(&sim);
        session
            .attach_face(&format!("tcp/{SECOND_AT}"))
            .expect("the second peer is dialled");
        sim.steps_until(&session, 0, "both faces to be up", || {
            session.faces_up() == 2
        });
        let heard = Heard::default();
        let into = Arc::clone(&heard);
        session
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.payload.to_vec());
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        let departures = departure_causes(&session);
        sim.rest(&session);
        Self {
            sim,
            tearing,
            whole,
            session,
            heard,
            departures,
        }
    }

    /// Have `peer` push [`PUSHED`], and rest the session: how many puts its subscriber has heard
    /// then.
    fn push_from(&self, peer: &StandIn) -> usize {
        peer.push(KEY, &PUSHED);
        self.sim.rest(&self.session);
        self.heard.lock().unwrap().len()
    }
}

/// What the peers of these tests push to the session under test, each push a batch of its own.
#[cfg(all(feature = "listen", feature = "connectivity"))]
static PUSHED: [u8; PAYLOAD] = [0xa5; PAYLOAD];

/// A session that reads a batch its peer wrote in part, as zenoh-pico's peer does where its stream
/// takes part of one and it goes on to the next, ends that peer's link and no other: nothing of
/// the link is heard past the batch the torn one's length takes in, which no reader can tell from
/// a whole one, the watcher of the faces is told the one departure with a cause, and the other
/// peer's puts go on being heard. CONTROLS: a push of each peer is heard before; one write was
/// torn. Turned red by a reader that goes on past a batch that does not decode, or by one that ends
/// the session for it.
#[cfg(all(feature = "listen", feature = "connectivity"))]
#[test]
fn a_batch_a_peer_wrote_in_part_ends_that_peers_link_alone() {
    each_seed(|seed| {
        for kept in CUTS {
            let reading = Reading::new(seed);
            reading.push_from(&reading.tearing);
            assert_eq!(
                reading.push_from(&reading.whole),
                2,
                "CONTROL: both peers' pushes are heard"
            );
            reading.sim.tear_the_next_write_of(STAND_IN_AT, kept);
            for _ in 0..TORN_PUSHES {
                reading.push_from(&reading.tearing);
                if reading.session.faces_up() == 1 {
                    break;
                }
            }
            let torn = reading.sim.torn_writes();
            assert!(
                torn.len() == 1 && torn[0].1 == kept && torn[0].0 > kept,
                "CONTROL (kept {kept}): one write was torn, offered more than went: {torn:?}"
            );
            assert_eq!(
                reading.session.faces_up(),
                1,
                "(kept {kept}) the torn link stands"
            );
            let told = reading.departures.lock().unwrap().clone();
            assert!(
                told.len() == 1 && told[0] != LinkCause::UNSTATED,
                "(kept {kept}) one departure is told, with a cause: {told:?}"
            );
            let heard = reading.heard.lock().unwrap().len();
            assert!(
                heard <= 3,
                "(kept {kept}) {heard} puts are heard, past the batch the torn length takes in"
            );
            assert_eq!(
                reading.push_from(&reading.whole),
                heard + 1,
                "(kept {kept}) the other peer's put is heard"
            );
            assert!(
                !SessionDrive::is_closed(&*reading.session) && !reading.whole.ended(),
                "(kept {kept}) the session or the other peer's ended"
            );
        }
    });
}

/// A stream that ends inside a batch hands none of it on: that link alone ends, told as ended inside
/// a frame, or as closed by its peer in a build that names no such end, and the other peer's puts go on being heard. CONTROLS: one write was torn, and the
/// part alone ends no link. Turned red by a reader that hands on the part it holds when the stream
/// ends, or by an end inside a frame told as one between two.
#[cfg(all(feature = "listen", feature = "connectivity"))]
#[test]
fn a_stream_that_ends_inside_a_batch_hands_none_of_it_on() {
    each_seed(|seed| {
        for kept in CUTS {
            let reading = Reading::new(seed);
            reading.sim.tear_the_next_write_of(STAND_IN_AT, kept);
            reading.push_from(&reading.tearing);
            assert_eq!(
                reading.sim.torn_writes().len(),
                1,
                "CONTROL: one torn write"
            );
            assert_eq!(
                reading.session.faces_up(),
                2,
                "CONTROL (kept {kept}): the part alone ends no link"
            );
            reading.sim.end_stream_at(STAND_IN_AT);
            reading.sim.rest(&reading.session);
            assert_eq!(
                reading.session.faces_up(),
                1,
                "(kept {kept}) the ended stream's link stands"
            );
            assert_eq!(
                *reading.departures.lock().unwrap(),
                [LostCause::PeerClosed
                    .inside(UnitPart::held(kept))
                    .link_cause()],
                "(kept {kept}) the departure's cause"
            );
            assert_eq!(
                reading.push_from(&reading.whole),
                1,
                "(kept {kept}) the other peer's put alone is heard"
            );
        }
    });
}

/// Blocking puts of chains of fragments made one after another into a stream that takes part of a
/// write and then nothing, on a session its program drives, each refused put made again once the
/// stream takes bytes again and the session is stepped, in the order they were first made: the
/// peer hears every put once, each whole and in order, and its session stands. A session its
/// program drives waits for no room, so a put is refused at the fragment its link has no room
/// for, and the same put made again goes on from there; a put made between the two that its link
/// has no room for either is refused and leaves that chain to go on. CONTROL: a put of the burst is
/// refused. Turned red by a put made again that goes on from another fragment than the one it was
/// refused at, which the peer joins to what it staged of the chain into a message past the put's
/// own length.
#[cfg(feature = "app-transport")]
#[test]
fn chains_refused_on_a_full_stream_are_heard_whole_once_put_again_after_steps() {
    const CHAINS: u8 = 6;
    const AGAIN_AT_MOST: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
        let publisher = sim.open_ip_begun(publisher_config(&sim));
        sim.steps_until(&publisher, 0, "the driven peer's link to come up", || {
            publisher.faces_up() == 1
        });
        sim.rest(&publisher);
        let warm = payload(0, 0, PAYLOAD);
        put_with_room(&sim, &publisher, &warm);
        let chains: Vec<Vec<u8>> = (0..CHAINS).map(|n| payload(7, n, CHAIN)).collect();
        let put_chain = |chain: &[u8]| {
            publisher
                .publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    chain,
                    &put(CongestionControl::Block),
                )
                .is_ok()
        };
        sim.cut_the_next_write(STAND_IN_AT, 194);
        let first: Vec<bool> = chains.iter().map(|chain| put_chain(chain)).collect();
        assert!(
            first.iter().any(|sent| !sent),
            "CONTROL: seed {seed:#x}: a put of the burst is refused: {first:?}"
        );
        room_again(STAND_IN_AT);
        let mut again = 0_usize;
        for (chain, sent) in chains.iter().zip(&first) {
            let mut sent = *sent;
            while !sent {
                sim.rest(&publisher);
                again += 1;
                assert!(
                    again < AGAIN_AT_MOST,
                    "seed {seed:#x}: {again} puts made again, first answered {first:?}"
                );
                sent = put_chain(chain);
            }
        }
        sim.rest(&publisher);
        let mut expected = vec![warm];
        expected.extend(chains);
        assert_heard(
            &heard(&peer),
            &expected,
            &format!("seed {seed:#x}: the peer hears each put once, whole and in order"),
        );
        assert!(!peer.ended(), "seed {seed:#x}: the peer's session ended");
        assert_eq!(publisher.faces_up(), 1, "seed {seed:#x}: the face is down");
    });
}
