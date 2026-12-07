// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session allocates when it listens on a port again after its open: nothing. The port the
//! open could not bind is tried again behind it, at the pace of its persistence, and the port then
//! made lies in the memory the open reserved, as every part of a session made after the open does.
//! The allocations counted are the calling thread's, the thread a cooperative session's steps run
//! on; the world's work (`tests::sim`) is left out of the count.

use std::net::SocketAddr;

use wz_capi_port::SessionDrive;
use wz_runtime_coop::stream_link::StreamDial;
use wz_session_core::link_life::OpenRetry;
use wz_session_core::policy::{ListenInBackground, SessionPolicy};
use wz_session_core::WhatAmI;

use super::redial_heap::{counted, uncounted};
#[cfg(feature = "udp-listen")]
use super::sim::SimUdpSocket;
use super::sim::{each_seed, Sim, SimTcpDial, SESSION_HOST};
use super::{client_config, config_zid};
use crate::{CoopConfig, OpenPersistence};

/// The port the session listens on, which the test holds through the open.
const PORT: u16 = 7447;

/// A peer told to listen on `{scheme}/{at}` under the `listen-in-background` policy, with a
/// retry of a second and an open that does not require the port.
fn listening_again_config(scheme: &str, at: SocketAddr) -> (CoopConfig, SessionPolicy) {
    let config = CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa3),
        listen: vec![format!("{scheme}/{at}")],
        persistence: OpenPersistence {
            listen: OpenRetry::For { ms: 1_000 },
            listen_required: false,
            ..OpenPersistence::default()
        },
        ..client_config()
    };
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_listen_in_background(ListenInBackground::On)
        .expect("a build carrying listen-in-background admits it");
    (config, policy)
}

/// What the step that listens on the `{scheme}/` port again allocates, for a session `step`s and
/// `listening` reads, once `release` let go of the port the open could not take, in a world of
/// `sim`. CONTROL: the open did not take the port, a step before the first wait is over allocates
/// nothing and listens on nothing, and the step after it listens on the port.
fn counted_relisten(
    sim: &Sim,
    scheme: &str,
    release: impl FnOnce(),
    step: impl Fn(),
    listening: impl Fn() -> usize,
) -> u64 {
    assert_eq!(
        listening(),
        0,
        "CONTROL: the open did not take the {scheme}/ port another holds"
    );
    uncounted(release);
    let before = counted(&step);
    assert_eq!(
        before, 0,
        "CONTROL: a step with nothing due allocates nothing"
    );
    assert_eq!(
        listening(),
        0,
        "CONTROL: not listened on again before the first wait"
    );
    sim.advance_ms(100);
    let again = counted(&step);
    assert_eq!(
        listening(),
        1,
        "CONTROL: the {scheme}/ port is listened on again after the first wait"
    );
    again
}

/// What the step that listens on `{scheme}/` at [`PORT`] again allocates, for a peer of the
/// engine's own IP links told to listen there while `hold` keeps the port, in a world of `seed`
/// ([`counted_relisten`]).
fn listened_on_again<H>(seed: u64, scheme: &str, hold: impl FnOnce(SocketAddr) -> H) -> u64 {
    let sim = Sim::new(seed);
    let at = SocketAddr::new(SESSION_HOST, PORT);
    let holder = uncounted(|| hold(at));
    let (config, policy) = listening_again_config(scheme, at);
    let engine = sim
        .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
        .unwrap_or_else(|refused| panic!("the open goes on without the port: {refused:?}"));
    let again = counted_relisten(
        &sim,
        scheme,
        || drop(holder),
        || assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(())),
        || engine.listening().len(),
    );
    uncounted(|| drop(engine));
    again
}

/// A `udp/` port listened on again after the open takes nothing of the heap
/// ([`listened_on_again`]). Turned red by a port whose cell is a block of the heap
/// (`ip_stack`'s `open_listener_for` making the `udp/` port with `CellRc::try_on_heap`).
#[cfg(feature = "udp-listen")]
#[test]
fn a_udp_port_listened_on_again_after_the_open_takes_nothing_of_the_heap() {
    each_seed(|seed| {
        let again = listened_on_again(seed, "udp", |at| {
            SimUdpSocket::bind(at).expect("the port is free")
        });
        assert_eq!(
            again, 0,
            "a udp/ port listened on again after the open allocated {again} block(s) of the heap"
        );
    });
}

/// A `tcp/` port listened on again after the open takes nothing of the heap
/// ([`listened_on_again`]): the stack's listener lies in the memory the open reserved. Turned red
/// by a listener the stack's dial hands back as a block of the heap (`StreamDial::listen`).
#[test]
fn a_tcp_port_listened_on_again_after_the_open_takes_nothing_of_the_heap() {
    each_seed(|seed| {
        let again = listened_on_again(seed, "tcp", |at| {
            SimTcpDial::on(SESSION_HOST)
                .listen(at)
                .unwrap_or_else(|_| panic!("the port is free"))
        });
        assert_eq!(
            again, 0,
            "a tcp/ port listened on again after the open allocated {again} block(s) of the heap"
        );
    });
}
