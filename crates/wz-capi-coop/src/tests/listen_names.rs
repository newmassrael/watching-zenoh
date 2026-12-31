// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A port to listen on whose endpoint names its host: the open binds it on the first of the
//! addresses the network's resolver answers that takes it, as zenoh-pico's listener walks what
//! `getaddrinfo` answered (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
//! `for (struct addrinfo *it = endpoint._iptcp; it != NULL; it = it->ai_next) {`), and refuses it
//! where none does. A host the resolver does not answer yet is asked for again while the open's
//! retry lasts, a port's and a dial's alike. The resolver is the simulated world's
//! (`Sim::name_host`).

use std::net::{IpAddr, Ipv4Addr};

use wz_capi_port::SessionDrive;
use wz_session_core::link::{LinkCause, LinkCauseKind};
use wz_session_core::transport_refusal::{DialRefused, LinkOpenError};
use wz_session_core::WhatAmI;

use super::sim::{each_seed, SetClock, Sim, SimNamedLinks, SESSION_HOST, STAND_IN_AT};
use super::{client_config, config_zid, CatchAll};
use crate::{
    CoopConfig, EndpointAt, EndpointRefusal, EngineHold, OpenError, OpenPersistence, OpenRetry,
    Refusal, Session,
};

const NAMED: &str = "tcp/node.lab:7447";

/// Another address of the host, which the resolver answers after [`SESSION_HOST`].
const BESIDE: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9));

/// A session over links whose platform answers host names.
type NamedEngine = EngineHold<Session<SimNamedLinks, SetClock>>;

/// A peer of the world's that listens on `endpoint` and dials nothing, tried once.
fn listening_on(sim: &Sim, endpoint: &str) -> Result<NamedEngine, OpenError> {
    listening_under(sim, endpoint, OpenRetry::Once)
}

/// [`listening_on`] an endpoint the open tries again under `retry`.
fn listening_under(sim: &Sim, endpoint: &str, retry: OpenRetry) -> Result<NamedEngine, OpenError> {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            persistence: OpenPersistence {
                listen: retry,
                ..OpenPersistence::default()
            },
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0x6d),
            ..asks
        })
        .listen(vec![endpoint.to_owned()]);
    opened(sim, config)
}

/// The open of `config` over links whose platform answers host names.
fn opened(sim: &Sim, config: super::Stated) -> Result<NamedEngine, OpenError> {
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

/// The refusal of a host the resolver answers no address of.
fn nowhere() -> Refusal {
    Refusal::Link(LinkOpenError::Refused.told_by(|| LinkCause::new(LinkCauseKind::NameNotFound, 0)))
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

/// How long the opens that listen below go on trying: shorter than the first wait between two
/// tries, so that one wait of it and one more try are all a retry makes.
const RETRY: OpenRetry = OpenRetry::For { ms: 1 };

/// A port whose host the resolver does not answer at first is listened on again under the open's
/// retry and bound once it does, as zenoh listens on any endpoint again that it could not open
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `if self.add_listener(listener.clone()).await.is_ok() {`).
/// The CONTROL is an open that tries once. Turned red by a host of no address refused as a text
/// that names none, which no retry follows (`TransportState::listen_row`).
#[test]
fn a_port_whose_host_resolves_later_is_bound_by_the_opens_retry() {
    let sim = Sim::new(1);
    sim.name_host_after(1, "node.lab", &[SESSION_HOST]);
    assert_eq!(
        listening_on(&sim, NAMED).err(),
        refused(nowhere()),
        "CONTROL: tried once"
    );
    sim.name_host_after(1, "node.lab", &[SESSION_HOST]);
    let engine = listening_under(&sim, NAMED, RETRY).expect("the second asking is answered");
    assert_eq!(
        crate::tests::listened(&engine),
        [format!("tcp/{SESSION_HOST}:7447")]
    );
    SessionDrive::close(&*engine);
}

/// Under the session's `listen-in-background` policy the open does not wait for a port whose host
/// the resolver does not answer: it goes on with nothing listening, and the session listens on the
/// port behind it once the first wait of its retry is over and the host is answered. The CONTROL
/// is the step a millisecond before. Turned red by a host of no address refused as a text that
/// names none, whose port is let go of (`LinkPlan::port_refused`).
#[cfg(feature = "listen-in-background")]
#[test]
fn a_port_whose_host_resolves_later_is_bound_behind_the_open() {
    use wz_session_core::policy::ListenInBackground;
    let sim = Sim::new(1);
    sim.name_host_after(1, "node.lab", &[SESSION_HOST]);
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            persistence: OpenPersistence {
                listen: OpenRetry::For { ms: 1_000 },
                listen_required: false,
                ..OpenPersistence::default()
            },
            ..config
        })
        .listen(vec![NAMED.to_owned()]);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_listen_in_background(ListenInBackground::On)
        .expect("a build carrying listen-in-background admits both values");
    let engine = sim
        .open_over(
            sim.named_links(SESSION_HOST),
            SESSION_HOST,
            config,
            policy,
            crate::OpenKeyIds::none(),
        )
        .expect("the open does not wait for the port");
    assert!(crate::tests::listened(&engine).is_empty());
    sim.advance_ms(99);
    assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
    assert!(
        crate::tests::listened(&engine).is_empty(),
        "CONTROL: not before the first wait is over"
    );
    sim.advance_ms(1);
    assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
    assert_eq!(
        crate::tests::listened(&engine),
        [format!("tcp/{SESSION_HOST}:7447")]
    );
    SessionDrive::close(&*engine);
}

/// An endpoint to dial whose host the resolver does not answer at first is dialled again under the
/// open's retry, and the session opens on it once it does. The retry has time left past its first
/// wait, which the dial and its handshake are made in. The CONTROL is an open that tries once.
/// Turned red by a refused dial that ends the open's retry (`UnicastLink::end_retry`).
#[test]
fn a_host_resolved_later_is_dialled_by_the_opens_retry() {
    let sim = Sim::new(1);
    // The wait between two tries is an idle wait of the world, which moves its clock.
    sim.spend_idle_waits();
    let _router = sim.tcp_stand_in(STAND_IN_AT, 0x21, CatchAll::None);
    let dialling = |retry| {
        client_config()
            .with(|config| CoopConfig {
                persistence: OpenPersistence {
                    connect: retry,
                    ..OpenPersistence::default()
                },
                ..config
            })
            .dial(vec!["tcp/router.lab:7447".to_owned()])
    };
    let hosts = [STAND_IN_AT.ip()];
    sim.name_host_after(1, "router.lab", &hosts);
    assert!(
        opened(&sim, dialling(OpenRetry::Once)).is_err(),
        "CONTROL: tried once"
    );
    sim.name_host_after(1, "router.lab", &hosts);
    let engine = opened(&sim, dialling(OpenRetry::For { ms: 5_000 }))
        .expect("the second asking is answered");
    assert_eq!(engine.faces_up(), 1);
    SessionDrive::close(&*engine);
}

/// A host the resolver answers no address of refuses the open as a port the network did not give,
/// and one asked of a platform without a resolver as an endpoint that names no address, though the
/// world knows the host. Turned red by an endpoint passed over, which leaves a peer that listens
/// nowhere, or by a resolver asked where the platform says it has none.
#[test]
fn a_host_nothing_answers_refuses_the_open() {
    let sim = Sim::new(1);
    assert_eq!(listening_on(&sim, NAMED).err(), refused(nowhere()));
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
        refused(Refusal::Locator(DialRefused::BadAddress))
    );
}
