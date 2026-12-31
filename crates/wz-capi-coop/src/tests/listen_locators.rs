// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The locators a listening session's ports are reached at (`SessionApi::listen_locators`), which
//! the zenoh crate's `info().locators()` reads: each port as bound, a port the config named as 0
//! being the one the host chose, as upstream's runtime lists its listeners' locators
//! (`zenoh/src/net/runtime/mod.rs` @ `fn get_locators_noloopback(&self) -> Vec<Locator> {`).
//!
//! A port bound on one address is the world's (`tests::sim`); a port bound to the unspecified
//! address stands for the host's interface addresses, which only the host has.

use std::net::SocketAddr;

use wz_capi_port::{SessionApi, SessionDrive};
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Sim, SESSION_HOST};
use super::{client_config, config_zid, open_with};
use crate::CoopConfig;

/// A peer's config that listens on `endpoint` and dials nothing.
fn listening_on(endpoint: String) -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0x6c),
            ..asks
        })
        .listen(vec![endpoint])
}

/// The socket address a `tcp/` locator names.
fn at(locator: &str) -> SocketAddr {
    locator
        .strip_prefix("tcp/")
        .and_then(|address| address.parse().ok())
        .unwrap_or_else(|| panic!("a tcp/ locator of a socket address: {locator:?}"))
}

/// A port the config named as 0 on one address is listed as the port the stack chose, the one
/// the session listens on. Turned red by the port's empty default answered in this build, or a
/// locator read off the config rather than off the bound port (`:0`).
#[test]
fn a_port_named_as_zero_is_listed_as_the_one_the_host_chose() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = sim.open_ip(listening_on(format!("tcp/{SESSION_HOST}:0")));
        let listed = SessionApi::listen_locators(&*engine);
        assert_eq!(listed, crate::tests::listened(&engine));
        assert_eq!(listed.len(), 1, "{listed:?}");
        let bound = at(&listed[0]);
        assert_eq!(bound.ip(), SESSION_HOST, "{listed:?}");
        assert_ne!(bound.port(), 0, "{listed:?}");
        SessionDrive::close(&*engine);
    });
}

/// A port bound to the unspecified address is listed at the host's addresses but its loopback
/// ones, each with the port the host chose, and never as the unspecified address it was bound to.
/// Turned red by the bound locator listed as it is (`0.0.0.0`), a loopback address listed, or an
/// address listed with the port the config named.
#[test]
fn a_port_bound_to_every_address_is_listed_at_the_hosts_addresses_but_loopback() {
    let engine = open_with(listening_on("tcp/0.0.0.0:0".to_owned()));
    let bound = crate::tests::listened(&engine);
    assert_eq!(bound.len(), 1, "{bound:?}");
    let port = at(&bound[0]).port();
    assert_ne!(port, 0, "{bound:?}");
    for locator in SessionApi::listen_locators(&*engine) {
        let reached = at(&locator);
        assert_eq!(reached.port(), port, "{locator}");
        assert!(
            !reached.ip().is_loopback() && !reached.ip().is_unspecified(),
            "{locator}"
        );
    }
    SessionDrive::close(&*engine);
}

/// A closed session lists no locator: its ports ended with it. The CONTROL is the same session
/// listing its port while open. Turned red by a list read off the config or kept past the close.
#[test]
fn a_closed_session_lists_none() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = sim.open_ip(listening_on(format!("tcp/{SESSION_HOST}:0")));
        assert_eq!(
            SessionApi::listen_locators(&*engine).len(),
            1,
            "CONTROL: the open session lists its port"
        );
        SessionDrive::close(&*engine);
        assert_eq!(SessionApi::listen_locators(&*engine), Vec::<String>::new());
    });
}
