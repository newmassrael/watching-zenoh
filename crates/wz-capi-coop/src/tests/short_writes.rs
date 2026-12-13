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

use std::cell::Cell;
use std::net::SocketAddr;
#[cfg(feature = "listen")]
use std::net::{IpAddr, Ipv4Addr};
use std::rc::Rc;

use wz_capi_port::{SessionDrive, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::tx_deadline::PushDeadline;
use wz_session_core::WhatAmI;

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
const FILL_AT_MOST: u8 = 8;
/// How long a droppable put waits for room before it is dropped, and a blocking one before it is
/// refused, in microseconds: short beside the lease, so the stand-in hears from the session within
/// it whatever the test spends.
const DROP_WAIT_US: u64 = 100_000;
const CLOSE_WAIT_US: u64 = 400_000;

/// pico's queue profile, as the release library opens its sessions, with each message written as
/// it is sent and the two waits [`DROP_WAIT_US`] and [`CLOSE_WAIT_US`].
fn queue() -> TxQueueConf {
    TxQueueConf {
        wait_before_drop_us: DROP_WAIT_US,
        wait_before_close_us: CLOSE_WAIT_US,
        no_progress_us: None,
        batching: false,
        ..TxQueueConf::pico_of_snapshot(&SessionPolicy::defaults(), &SessionLimits::BUILD)
    }
}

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

/// A peer on pico's queue profile dialling the peer stand-in at [`STAND_IN_AT`].
fn publisher(sim: &Sim) -> EngineHold<IpEngine> {
    let tx_queue = queue();
    tx_queue
        .validate()
        .expect("CONTROL: the queue the tests open with is one a session takes");
    sim.open_ip(CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa5),
        tx_queue,
        endpoints: vec![format!("tcp/{STAND_IN_AT}")],
        ..sim.config()
    })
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
    /// Whether the room was given back inside that put's wait.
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
/// session is rested after.
fn put_through_a_cut(
    sim: &Sim,
    publisher: &EngineHold<IpEngine>,
    at: SocketAddr,
    cut: usize,
) -> Cut {
    let clock = sim.clock();
    sim.cut_the_next_write(at, cut);
    let first = payload(1, 0, PAYLOAD);
    publisher
        .publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            &first,
            &put(CongestionControl::Block),
        )
        .expect("a blocking put whose frame the stream took in part is sent");
    let mut droppable = Vec::new();
    for n in 0..FILL_AT_MOST {
        let payload = payload(2, n, PAYLOAD);
        let started = clock.now_us();
        publisher
            .publish_on_wire_all(
                KEY,
                &WireKey::literal(),
                &payload,
                &put(CongestionControl::Drop),
            )
            .expect("a droppable put succeeds whether it is written or dropped");
        let took_us = clock.now_us() - started;
        droppable.push((payload, took_us));
        if took_us > 0 {
            break;
        }
    }
    let given = Rc::new(Cell::new(false));
    let giving = Rc::clone(&given);
    sim.beside_withheld_room(move || {
        giving.set(true);
        room_again(at);
    });
    let last = payload(3, 0, PAYLOAD);
    let started = clock.now_us();
    let answer = publisher.publish_on_wire_all(
        KEY,
        &WireKey::literal(),
        &last,
        &put(CongestionControl::Block),
    );
    let last_took_us = clock.now_us() - started;
    answer.expect("a blocking put given room within its wait is sent");
    sim.rest(publisher);
    Cut {
        first,
        droppable,
        last,
        last_took_us,
        room_given: given.get(),
    }
}

/// What every put through a cut holds, `cut` naming the case: the cut write took part of a frame
/// longer than it and the first droppable put found no room (CONTROLS); that put waited its own
/// bound for room and no longer than a blocking put's; and the blocking put after it waited, the
/// room given back inside its wait.
fn assert_the_waits(sim: &Sim, puts: &Cut, cut: usize) {
    let cuts = sim.cut_writes();
    assert!(
        cuts.len() == 1 && cuts[0].1 == cut && cuts[0].0 > cut,
        "CONTROL (cut {cut}): one write was cut, offered more than it took: {cuts:?}"
    );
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
        puts.last_took_us > 0,
        "(cut {cut}) the blocking put took none of the clock waiting for room"
    );
}

/// A peer's frame the stream takes in part, wherever the write is cut (inside the batch's length,
/// right behind it, partway, short of its end), is finished before any other frame is written:
/// the peer stand-in hears every put written, each whole and in the order put, its session not
/// ended, and the publisher's session stands with its face up. A droppable put that finds no room
/// behind the rest waits its own bound and is dropped whole, heard nowhere; a blocking put waits
/// for the room the rest holds and is written once the peer reads again. CONTROLS: a put on the
/// link with room is heard; the cut took part of a frame longer than it; a droppable put found the
/// link full. Turned red by a write that counts what the stream took of a frame as the whole of it,
/// at the frame's first write (`StreamFlow::hand_over` in
/// `crates/wz-runtime-coop/src/stream_link.rs`) and at the write of what the link owes
/// (`StreamFlow::write_owed`), which puts the next frame behind a torn one as zenoh-pico's peer
/// flush does; or by a blocking put refused at its first want of room
/// (`Session::passes_until_room` in `crates/wz-capi-coop/src/engine/room_wait.rs`).
#[test]
fn a_frame_the_stream_takes_in_part_is_finished_before_the_next_and_heard_whole() {
    each_seed(|seed| {
        for cut in CUTS {
            let sim = Sim::new(seed);
            let peer = stand_in(&sim, STAND_IN_AT, ROUTER_ZID);
            let publisher = publisher(&sim);
            sim.rest(&publisher);
            let warm = payload(0, 0, PAYLOAD);
            put_with_room(&sim, &publisher, &warm);
            assert_heard(
                &heard(&peer),
                std::slice::from_ref(&warm),
                &format!("CONTROL (cut {cut}): a peer's put on a link with room reaches the peer"),
            );
            let puts = put_through_a_cut(&sim, &publisher, STAND_IN_AT, cut);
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
        let given = Rc::new(Cell::new(false));
        let giving = Rc::clone(&given);
        sim.beside_withheld_room(move || {
            giving.set(true);
            room_again(STAND_IN_AT);
        });
        let chain = payload(4, 0, CHAIN);
        let clock = sim.clock();
        let started = clock.now_us();
        let answer = publisher.publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            &chain,
            &put(CongestionControl::Block),
        );
        let took_us = clock.now_us() - started;
        answer.expect("a blocking chain given room within its wait is sent");
        let after = payload(5, 0, PAYLOAD);
        put_with_room(&sim, &publisher, &after);
        let cuts = sim.cut_writes();
        assert!(
            cuts.len() == 1 && cuts[0].1 == cut && cuts[0].0 > cut,
            "CONTROL: one write was cut, offered more than it took: {cuts:?}"
        );
        assert!(
            given.get() && took_us > 0,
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
        let puts = put_through_a_cut(&sim, &publisher, STAND_IN_AT, cut);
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
