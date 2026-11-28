// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the links the engine opens on a host do with the buffers and the slots their session's
//! arena lends them: a datagram read where the arena holds the link's receive buffer, puts written
//! into the one transmit slot the arena lent the link, and a link dialled again over the buffers
//! the lost one held. The simulated world's links bring buffers of their own and take none the
//! arena lends (`tests::sim`), so over them these would hold nothing; they run over the host's
//! links until the world's sockets stand under the engine's own links
//! (`docs/deterministic-tests.md`, section 3, the stream seam).

use wz_capi_port::{SessionEngine, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::transport_tx::{BatchLendCounts, FrameLendCounts};

use super::{config, open, open_with, until, CatchAll, Command, Router};
use crate::CoopConfig;

/// A link over the buffers its session's arena lent reads a datagram where the arena holds its
/// receive buffer, and nowhere else.
#[cfg(not(wz_on_use))]
#[test]
#[cfg_attr(miri, ignore = "the interpreter has no host sockets")]
fn a_link_reads_into_the_buffer_its_sessions_arena_lent() {
    use std::net::UdpSocket;
    use std::time::{Duration, Instant};

    use wz_runtime_coop::session_drive::SessionDatagramLink;
    use wz_runtime_coop::udp_link::{DatagramSocket, UdpDriver};
    use wz_runtime_posix::net::PosixUdpSocket;
    use wz_session_core::limits::SessionLimits;

    use super::client_config;
    use crate::arena::{AllocatorMemory, ArenaPlan, SessionArena};

    let config = CoopConfig {
        max_faces: 0,
        ..client_config()
    };
    let plan = ArenaPlan::of(&config, &SessionLimits::defaults()).expect("lays an arena out");
    let mut session =
        SessionArena::reserve(&plan, &AllocatorMemory).expect("the host has the memory");
    let mut lend = session.lender();
    let tables = plan.transport().links_from(&mut lend);
    lend.finish().expect("the plan lays the links out");
    let (rx, tx) = tables.claim().expect("the link's buffers");
    let peer = UdpSocket::bind("127.0.0.1:0").expect("a free port");
    let socket = PosixUdpSocket::bind("127.0.0.1:0".parse().expect("an address"))
        .expect("a socket of the link");
    let at = socket.local();
    let link = UdpDriver::initiator_in(socket, peer.local_addr().expect("bound"), rx, tx);
    peer.send_to(b"a batch", at).expect("sent to the link");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut read = None;
    while read.is_none() {
        assert!(Instant::now() < deadline, "the datagram never arrived");
        link.service();
        link.recv_with(&mut |bytes| read = Some((bytes.as_ptr(), bytes.to_vec())));
    }
    let (held_at, bytes) = read.expect("read above");
    assert_eq!(bytes, b"a batch");
    assert!(
        session.holds(held_at),
        "the link read the datagram where the arena holds its buffer"
    );
    drop(link);
    assert_eq!(
        tables.in_use(),
        0,
        "the buffers are back once the link goes"
    );
}

/// A put leaves in a slot its link took from the session's arena: whether the session stages it
/// in a batch frame or sends it as a frame of its own, the frame is written into the slot and
/// none is built on the heap. The counts are read before and after the put, so the slot frame is
/// the put's.
#[test]
#[cfg_attr(miri, ignore = "the interpreter has no host sockets")]
fn a_put_is_encoded_into_a_slot_the_arena_lent() {
    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    until(&engine, "the link to be up", || engine.faces_up() == 1);
    let slots =
        |(batch, whole): (BatchLendCounts, FrameLendCounts)| batch.slot_frames + whole.slot_frames;
    let before = engine.lend_counts().expect("the link is up");
    engine
        .publish_on_wire_all(
            "demo/lent",
            &WireKey::literal(),
            b"v",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
    until(&engine, "the router to receive the put", || {
        router.seen(|s| s.samples.iter().any(|(k, _)| k == "demo/lent"))
    });
    let after = engine.lend_counts().expect("the link is up");
    assert!(slots(after) > slots(before), "{before:?} then {after:?}");
    let (batch, whole) = after;
    assert_eq!(
        (batch.heap_no_slot, batch.heap_short_slot, whole.heap_frames),
        (0, 0, 0),
        "no frame was built on the heap: {after:?}"
    );
}

/// A link is lent one transmit slot: a run of puts leaves frame after frame from it, each frame
/// sent before the next takes the slot, none built on the heap and none refused for want of a
/// slot, and every put reaches the router.
#[test]
#[cfg_attr(miri, ignore = "the interpreter has no host sockets")]
fn one_slot_a_link_carries_a_run_of_puts() {
    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    until(&engine, "the link to be up", || engine.faces_up() == 1);
    let before = engine.lend_counts().expect("the link is up");
    for n in 0..16u8 {
        engine
            .publish_on_wire_all(
                "demo/one-slot",
                &WireKey::literal(),
                &[n],
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
    }
    until(&engine, "the router to receive every put", || {
        router.seen(|s| {
            s.samples
                .iter()
                .filter(|(k, _)| k == "demo/one-slot")
                .count()
                == 16
        })
    });
    let (batch, whole) = engine.lend_counts().expect("the link is up");
    assert!(
        batch.slot_frames + whole.slot_frames > before.0.slot_frames + before.1.slot_frames,
        "the puts left from the slot: {batch:?} {whole:?}"
    );
    assert_eq!(
        (batch.heap_no_slot, batch.heap_short_slot, whole.heap_frames),
        (0, 0, 0),
        "no frame was built on the heap for want of a second slot: {batch:?} {whole:?}"
    );
}

/// A session whose arena holds one link dials again, after its link is lost, over the buffers the
/// lost link held: the lost link lets them go before the next is opened.
#[test]
#[cfg_attr(miri, ignore = "the interpreter has no host sockets")]
fn a_redial_takes_the_buffers_the_lost_link_held() {
    let router = Router::start(CatchAll::None);
    let port = router.port;
    let engine = open_with(CoopConfig {
        redial_ms: Some(50),
        open_timeout_ms: 300,
        max_faces: 0,
        ..config(&router)
    });
    until(&engine, "the first link", || engine.faces_up() == 1);
    router.send(Command::Close);
    drop(router);
    until(&engine, "the link to be lost", || engine.faces_up() == 0);
    let router = Router::start_on(port, CatchAll::None);
    until(&engine, "a link over the buffers the lost one held", || {
        engine.faces_up() == 1
    });
    drop(router);
}
