// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A port to listen on whose endpoint names its host: the open binds it on the first of the
//! addresses the network's resolver answers that takes it, as zenoh-pico's listener walks what
//! `getaddrinfo` answered (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
//! `for (struct addrinfo *it = endpoint._iptcp; it != NULL; it = it->ai_next) {`), and refuses it
//! where none does. The resolver is the simulated world's (`Sim::name_host`).

use std::net::{IpAddr, Ipv4Addr};

use wz_capi_port::SessionDrive;
use wz_session_core::transport_refusal::{DialRefused, LinkOpenError};
use wz_session_core::WhatAmI;

use super::sim::{each_seed, SetClock, Sim, SimNamedLinks, SESSION_HOST};
use super::{client_config, config_zid};
use crate::{CoopConfig, EndpointAt, EndpointRefusal, EngineHold, OpenError, Refusal, Session};

const NAMED: &str = "tcp/node.lab:7447";

/// Another address of the host, which the resolver answers after [`SESSION_HOST`].
const BESIDE: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9));

/// A peer of the world's that listens on `endpoint` and dials nothing, over links whose platform
/// answers host names.
fn listening_on(
    sim: &Sim,
    endpoint: &str,
) -> Result<EngineHold<Session<SimNamedLinks, SetClock>>, OpenError> {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0x6d),
            ..config
        })
        .listen(vec![endpoint.to_owned()]);
    let policy = crate::engine::resolve_policy(&config);
    sim.open_over(
        sim.named_links(SESSION_HOST),
        SESSION_HOST,
        config,
        policy,
        crate::OpenKeyIds::none(),
    )
}

/// The refusal of the open's one port to listen on, by `why`.
fn refused(why: Refusal) -> Option<OpenError> {
    Some(OpenError::Listen(EndpointRefusal::new(
        EndpointAt::Listen(0),
        why,
    )))
}

/// The port is bound on the first address the resolver answers, and on the next where the first
/// is held; with both held the open is refused as the last was. Turned red by a listener that
/// tries the first address alone, or one that reads an address alone (`TransportState::listen_row`).
#[test]
fn a_port_is_bound_on_the_first_address_of_its_host_that_takes_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.name_host("node.lab", &[SESSION_HOST, BESIDE]);
        let first = listening_on(&sim, NAMED).expect("the first address is free");
        assert_eq!(
            crate::tests::listened(&first),
            [format!("tcp/{SESSION_HOST}:7447")]
        );
        let second = listening_on(&sim, NAMED).expect("the second address is free");
        assert_eq!(
            crate::tests::listened(&second),
            [format!("tcp/{BESIDE}:7447")]
        );
        assert_eq!(
            listening_on(&sim, NAMED).err(),
            refused(Refusal::Link(LinkOpenError::AddressInUse))
        );
        SessionDrive::close(&*first);
        SessionDrive::close(&*second);
    });
}

/// A host the resolver answers no address of refuses the open as an endpoint that names none, and
/// so does one asked of a platform without a resolver, though the world knows the host. Turned
/// red by an endpoint passed over, which leaves a peer that listens nowhere, or by a resolver
/// asked where the platform says it has none.
#[test]
fn a_host_nothing_answers_refuses_the_open() {
    let sim = Sim::new(1);
    let no_address = || refused(Refusal::Locator(DialRefused::BadAddress));
    assert_eq!(listening_on(&sim, NAMED).err(), no_address());
    sim.name_host("node.lab", &[SESSION_HOST]);
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .listen(vec![NAMED.to_owned()]);
    let policy = crate::engine::resolve_policy(&config);
    assert_eq!(
        sim.open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .err(),
        no_address()
    );
}
