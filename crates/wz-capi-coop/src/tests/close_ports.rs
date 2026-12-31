// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's ports end at its close, whatever still holds its engine: zenoh's close deletes each
//! listener before it closes its transports (`io/zenoh-transport/src/unicast/manager.rs` @
//! `let _ = pl.del_listener(ep).await;`), so the address is free for the next bind at once.
//!
//! The ports are the world's (`tests::sim`): a bind of the session's host's stack is refused
//! while one of its ports listens there, as a host's is.

use std::net::SocketAddr;

use wz_capi_port::SessionDrive;
use wz_runtime_coop::stream_link::StreamDial;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Sim, SimTcpDial, SESSION_HOST};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// A listening session's port is bound again right after the session closes, while a hold of its
/// engine, as an entity the program keeps past the close has, still stands. The CONTROL is the
/// same bind refused while the session listens. Turned red by a port let go only with the engine.
#[test]
fn a_closed_sessions_port_is_bound_again_while_its_engine_is_held() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = sim.open_ip(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0x5c),
                    ..asks
                })
                .listen(vec![format!("tcp/{SESSION_HOST}:0")]),
        );
        let bound = crate::tests::listened(&engine)
            .pop()
            .expect("one port is bound");
        let at: SocketAddr = bound
            .strip_prefix("tcp/")
            .and_then(|address| address.parse().ok())
            .expect("a socket address");
        let stack = SimTcpDial::on(SESSION_HOST);
        assert!(
            stack.listen(at).is_err(),
            "CONTROL: the port was free while the session listened on it"
        );
        let held = engine.clone();
        SessionDrive::close(&*engine);
        let rebound = stack.listen(at).map(drop);
        drop(held);
        assert!(
            rebound.is_ok(),
            "the closed session still holds its port: {:?}",
            rebound.err()
        );
    });
}
