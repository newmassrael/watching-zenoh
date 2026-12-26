// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the engine's own links do with the buffers and the slots their session's arena lends them:
//! a datagram read where the arena holds the link's receive buffer, puts written into the one
//! transmit slot the arena lent the link, and a link dialled again over the buffers the lost one
//! held. The links are the engine's own IP links over the world's sockets (`Sim::open_ip`), as a
//! host's are over the host's: the world's ends (`SimLinks`) bring buffers of their own and take
//! none the arena lends, so over them these tests would hold nothing. Each test runs in the
//! simulated world (`tests::sim`) under each seed of its list, the router the world's stand-in.

use wz_capi_port::WireKey;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
#[cfg(not(feature = "tx-lend-only"))]
use wz_session_core::transport_tx::{BatchLendCounts, FrameLendCounts};

use super::sim::{each_seed, Sim};
use super::{CatchAll, Command};
use crate::CoopConfig;

/// A link over the buffers its session's arena lent reads a datagram where the arena holds its
/// receive buffer, and nowhere else; once the link goes, the buffers are back. The link is the
/// engine's datagram link over a socket of the world, sent its datagram by another.
#[cfg(wz_links_lent)]
#[test]
fn a_link_reads_into_the_buffer_its_sessions_arena_lent() {
    use std::net::SocketAddr;

    use wz_runtime_coop::link_body::LinkBody;
    use wz_runtime_coop::session_drive::SessionDatagramLink;
    use wz_runtime_coop::stream_link::StreamFlow;
    use wz_runtime_coop::udp_link::DatagramSocket;
    use wz_session_core::limits::SessionLimits;

    use super::client_config;
    use super::sim::{SimUdpSocket, SESSION_HOST, STAND_IN_AT};
    use crate::arena::{AllocatorMemory, AnyMemory, SessionArena};

    let config = client_config().with(|config| CoopConfig {
        max_faces: 0,
        ..config
    });
    let plan = config
        .plan(&SessionLimits::defaults())
        .expect("lays an arena out");
    each_seed(|seed| {
        let _sim = Sim::new(seed);
        let session = SessionArena::reserve(&plan, AnyMemory::of(&AllocatorMemory))
            .expect("the host has the memory");
        // SAFETY: the arena was reserved by `plan`, whose links' tables are made of it once.
        let tables = plan
            .transport()
            .links_from(&unsafe { session.laid(plan.head_bytes()) })
            .tables;
        let (rx, tx) = tables.claim().expect("the link's buffers");
        let peer = SimUdpSocket::bind(STAND_IN_AT).expect("the peer's address is free");
        let socket =
            SimUdpSocket::bind(SocketAddr::new(SESSION_HOST, 0)).expect("a socket of the link");
        let at = socket.local();
        let link: LinkBody<wz_runtime_coop::erased_socket::OneDatagram<SimUdpSocket>, _> =
            StreamFlow::initiator_in(socket, peer.local(), rx, tx)
                .expect("the place holds the socket's type")
                .into();
        peer.send_to(at, b"a batch").expect("sent to the link");
        let mut read = None;
        assert!(
            link.recv_with(&mut |bytes| read = Some((bytes.as_ptr(), bytes.to_vec()))),
            "the datagram waits for the link"
        );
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
    });
}

/// A put leaves in a slot its link took from the session's arena: whether the session stages it
/// in a batch frame or sends it as a frame of its own, the frame is written into the slot and
/// none is built on the heap. The counts are read before and after the put, so the slot frame is
/// the put's. The lend-only form builds no frame on the heap and counts nothing.
#[cfg(not(feature = "tx-lend-only"))]
#[test]
fn a_put_is_encoded_into_a_slot_the_arena_lent() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());
        sim.reads_until(&engine, "the link to be up", || engine.faces_up() == 1);
        let slots = |(batch, whole): (BatchLendCounts, FrameLendCounts)| {
            batch.slot_frames + whole.slot_frames
        };
        let before = engine.lend_counts().expect("the link is up");
        engine
            .publish_on_wire_all(
                "demo/lent",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
        sim.reads_until(&engine, "the router to receive the put", || {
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
    });
}

/// A link is lent one transmit slot: a run of puts leaves frame after frame from it, each frame
/// sent before the next takes the slot, none built on the heap and none refused for want of a
/// slot, and every put reaches the router.
#[test]
fn one_slot_a_link_carries_a_run_of_puts() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());
        sim.reads_until(&engine, "the link to be up", || engine.faces_up() == 1);
        #[cfg(not(feature = "tx-lend-only"))]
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
        sim.reads_until(&engine, "the router to receive every put", || {
            router.seen(|s| {
                s.samples
                    .iter()
                    .filter(|(k, _)| k == "demo/one-slot")
                    .count()
                    == 16
            })
        });
        #[cfg(not(feature = "tx-lend-only"))]
        {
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
    });
}

/// A session whose arena holds one link dials again, after its link is lost, over the buffers the
/// lost link held: the lost link lets them go before the next is opened. The link is lost to the
/// stand-in's close, and dialled again to a stand-in made at its address, the dial stepped on the
/// session's clock past the redial wait.
#[test]
fn a_redial_takes_the_buffers_the_lost_link_held() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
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
        sim.steps_with_time(
            &engine,
            10,
            "a link over the buffers the lost one held",
            || engine.faces_up() == 1,
        );
    });
}
