// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session allocates when it listens on a `udp/` port again after its open: nothing. The
//! port the open could not bind is tried again behind it, at the pace of its persistence, and the
//! port then made lies in the memory the open reserved, as every part of a session made after the
//! open does. The allocations counted are the calling thread's, the thread a cooperative session's
//! steps run on; the world's work (`tests::sim`) is left out of the count.

use std::net::SocketAddr;

use wz_capi_port::SessionDrive;
use wz_session_core::link_life::OpenRetry;
use wz_session_core::policy::ListenInBackground;
use wz_session_core::WhatAmI;

use super::redial_heap::{counted, uncounted};
use super::sim::{each_seed, Sim, SimUdpSocket, SESSION_HOST};
use super::{client_config, config_zid};
use crate::{CoopConfig, OpenPersistence};

/// The port the session listens on, which the test holds through the open.
const PORT: u16 = 7447;

/// A peer told to listen on a `udp/` port another socket holds, under the
/// `listen-in-background` policy and a retry of a second, opens without it and listens on it
/// again behind the open once the port is free and the first wait is over: that step takes
/// nothing of the heap. CONTROL: the open did not bind the port, a step before the wait is over
/// allocates nothing and listens on nothing, and the step after it listens on the port. Turned red
/// by a port whose cell is a block of the heap (`ip_stack`'s `open_listener_for` making the
/// `udp/` port with `CellRc::try_on_heap`).
#[test]
fn a_udp_port_listened_on_again_after_the_open_takes_nothing_of_the_heap() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let at = SocketAddr::new(SESSION_HOST, PORT);
        let holder = uncounted(|| SimUdpSocket::bind(at)).expect("the port is free");
        let config = CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa3),
            listen: vec![format!("udp/{at}")],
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
        let engine = sim
            .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .unwrap_or_else(|refused| panic!("the open goes on without the port: {refused:?}"));
        assert!(
            engine.listening().is_empty(),
            "CONTROL: the open did not bind the port another socket holds"
        );
        uncounted(|| drop(holder));
        let before = counted(|| {
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        });
        assert_eq!(
            before, 0,
            "CONTROL: a step with nothing due allocates nothing"
        );
        assert!(
            engine.listening().is_empty(),
            "CONTROL: not listened on again before the first wait"
        );
        sim.advance_ms(100);
        let again = counted(|| {
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        });
        assert_eq!(
            engine.listening().len(),
            1,
            "CONTROL: listened on again after the first wait"
        );
        assert_eq!(
            again, 0,
            "a port listened on again after the open allocated {again} block(s) of the heap"
        );
        uncounted(|| drop(engine));
    });
}
