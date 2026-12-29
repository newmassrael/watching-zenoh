// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session tells of an endpoint it holds no link to (`SessionApi::endpoint_facts`): why the
//! last try came to none, with the stack's number where it gave one, how often it was tried, and
//! each endpoint for itself. The nodes are the simulated world's; the test of the kernel's own
//! number dials and listens on the host's loopback.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{EndpointFacts, SessionApi, SessionDrive};
use wz_session_core::link::{LinkCause, LinkCauseKind};
use wz_session_core::link_restriction::LinkSlot;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, SetClock, Sim, SimNamedLinks, SESSION_HOST, STAND_IN_AT};
use super::{client_config, config_zid, CatchAll};
use crate::{CoopConfig, EngineHold, OpenError, OpenPersistence, OpenRetry, Session};

/// A host of the world no node is on.
const NOBODY: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 99)), 7447);

/// The endpoint the config dials in `row`.
fn dialled(row: usize) -> LinkSlot {
    LinkSlot::dial(row).expect("a slot of the build's")
}

/// The endpoint the config listens on in `row`.
fn listened(row: usize) -> LinkSlot {
    LinkSlot::listener(row).expect("a slot of the build's")
}

/// What `engine` tells of the endpoint at `slot`, one of its own.
fn told(engine: &impl SessionApi, slot: LinkSlot) -> EndpointFacts {
    engine
        .endpoint_facts(slot)
        .expect("the session is open")
        .expect("an endpoint of the session's")
}

/// A peer's config that listens on `listen` and dials `dial`, trying each endpoint once unless
/// `connect` says otherwise, and that goes on without one it cannot open.
fn peer(listen: &[&str], dial: &[&str], connect: OpenRetry) -> crate::tests::Stated {
    let texts = |rows: &[&str]| rows.iter().map(|row| (*row).to_owned()).collect::<Vec<_>>();
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0x6d),
            persistence: OpenPersistence {
                connect,
                listen: OpenRetry::Once,
                listen_required: false,
                ..OpenPersistence::default()
            },
            ..config
        })
        .dial(texts(dial))
        .listen(texts(listen))
}

/// The open of `config` over links whose platform answers host names.
fn opened(
    sim: &Sim,
    config: crate::tests::Stated,
) -> Result<EngineHold<Session<SimNamedLinks, SetClock>>, OpenError> {
    let policy = crate::engine::resolve_policy(&config);
    sim.open_over(
        sim.named_links(SESSION_HOST),
        SESSION_HOST,
        config,
        policy,
        crate::OpenKeyIds::none(),
    )
}

/// An endpoint no node listens at is told as refused, tried once and with no link up, beside the
/// port of the same session, which stands: each answers for itself. A slot no endpoint of the
/// session's is numbered by tells nothing, and a closed session refuses the reading. Turned red by a
/// failure noted at another endpoint's row (`FaceLives::note_try`), a port told as down while it
/// listens (`EngineHalf::endpoint_facts`), or a dial counted twice.
#[test]
fn each_endpoint_tells_what_its_own_tries_came_to() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = opened(
            &sim,
            peer(
                &["tcp/10.0.0.2:7447"],
                &[&format!("tcp/{NOBODY}")],
                OpenRetry::Once,
            ),
        )
        .expect("a peer whose port listens opens past an endpoint that refuses");
        assert_eq!(
            told(&*engine, dialled(0)),
            EndpointFacts {
                tries: 1,
                failed: 1,
                cause: LinkCause::new(LinkCauseKind::Refused, 0),
                up: false,
            },
            "seed {seed:#x}"
        );
        assert_eq!(
            told(&*engine, listened(0)),
            EndpointFacts {
                tries: 1,
                failed: 0,
                cause: LinkCause::UNSTATED,
                up: true,
            },
            "seed {seed:#x}"
        );
        let past = LinkSlot::listener(1).expect("a slot of the build's");
        assert_eq!(SessionApi::endpoint_facts(&*engine, past), Ok(None));
        SessionDrive::close(&*engine);
        assert_eq!(
            SessionApi::endpoint_facts(&*engine, dialled(0)),
            Err(wz_capi_port::Refusal::Closed)
        );
    });
}

/// An endpoint whose name the resolver answers with no address is told as a name not found, and
/// once the retry's next asking brings its address and the node there answers, as up: no try failed
/// since, both tries counted, and why the first failed still told. Turned red by a name with no
/// address told as refused (`dial::walk_addresses`), or by a link up that keeps its count.
#[test]
fn a_name_with_no_address_is_told_so_until_its_link_is_up() {
    let sim = Sim::new(1);
    // The wait between two tries is an idle wait of the world, which moves its clock.
    sim.spend_idle_waits();
    let _router = sim.tcp_stand_in(STAND_IN_AT, 0x21, CatchAll::None);
    let named = |connect| peer(&["tcp/10.0.0.2:7447"], &["tcp/router.lab:7447"], connect);
    let not_found = LinkCause::new(LinkCauseKind::NameNotFound, 0);
    sim.name_host_after(1, "router.lab", &[STAND_IN_AT.ip()]);
    let engine = opened(&sim, named(OpenRetry::Once)).expect("the port listens");
    assert_eq!(
        told(&*engine, dialled(0)),
        EndpointFacts {
            tries: 1,
            failed: 1,
            cause: not_found,
            up: false,
        }
    );
    SessionDrive::close(&*engine);
    sim.name_host_after(1, "router.lab", &[STAND_IN_AT.ip()]);
    let engine = opened(&sim, named(OpenRetry::For { ms: 5_000 })).expect("the port listens");
    sim.steps_until(&engine, 1, "the second try's link up", || {
        engine.faces_up() == 1
    });
    assert_eq!(
        told(&*engine, dialled(0)),
        EndpointFacts {
            tries: 2,
            failed: 0,
            cause: not_found,
            up: true,
        }
    );
    SessionDrive::close(&*engine);
}

/// An endpoint whose datagrams nothing answers is told as out of time: what a node that is not
/// there, and one that takes no word of a peer with another key, come to alike. Turned red by a
/// handshake given up that is told by no kind (`Refusal::link_cause`).
#[test]
fn an_endpoint_nothing_answers_is_told_as_out_of_time() {
    let sim = Sim::new(1);
    sim.spend_idle_waits();
    let engine = sim.open_ip(peer(
        &["tcp/10.0.0.2:7447"],
        &[&format!("udp/{NOBODY}")],
        OpenRetry::Once,
    ));
    sim.steps_with_time(&engine, 100, "the handshake given up", || {
        told(&*engine, dialled(0)).failed > 0
    });
    assert_eq!(
        told(&*engine, dialled(0)).cause,
        LinkCause::new(LinkCauseKind::Timeout, 0)
    );
    SessionDrive::close(&*engine);
}

/// A port another socket holds is told as no socket had, with the number the host gives one, and the
/// session goes on over the port that was free. Turned red by a port's refusal noted nowhere
/// (`EngineHalf::listen_row`).
#[test]
fn a_port_held_elsewhere_is_told_beside_the_one_that_listens() {
    let sim = Sim::new(1);
    let holder = sim.open_ip(peer(&["tcp/10.0.0.2:7447"], &[], OpenRetry::Once));
    let engine = sim.open_ip(peer(
        &["tcp/10.0.0.2:7447", "tcp/10.0.0.2:7448"],
        &[],
        OpenRetry::Once,
    ));
    assert_eq!(
        told(&*engine, listened(0)),
        EndpointFacts {
            tries: 1,
            failed: 1,
            cause: LinkCause::new(LinkCauseKind::NoSocket, LinkCause::ADDRESS_IN_USE),
            up: false,
        }
    );
    assert!(told(&*engine, listened(1)).up, "CONTROL: the free port");
    SessionDrive::close(&*engine);
    SessionDrive::close(&*holder);
}

/// A node that closes the handshake for want of a face is told as full, with the reason its Close
/// named. Turned red by a Close whose reason is let go of as the machine is told of it
/// (`SessionLinkActions::note_peer_close`), or read after the link went.
#[cfg(feature = "threads")]
#[test]
fn a_node_with_no_face_left_is_told_as_full() {
    use wz_session_core::close_reason::CloseReason;
    use wz_session_core::policy::LinkRefusal;
    let sim = Sim::new(1);
    let (full, endpoint) = super::listen::world_listener_under(
        &sim,
        SESSION_HOST,
        |config| config.max_faces = 1,
        |config| super::listen::refusing(config, LinkRefusal::CloseWithReason),
    );
    let full = sim.hand(full);
    let _held = super::listen::world_client(&sim, &endpoint, 3, 0xc1);
    sim.turns_until("the one face to be up", || full.faces_up() == 1);
    let refused = sim.open_handed(
        super::listen::host(4),
        peer(&["tcp/10.0.0.4:7447"], &[&endpoint], OpenRetry::Once),
    );
    sim.turns_until("the full node's answer", || {
        told(&*refused, dialled(0)).failed > 0
    });
    let cause = told(&*refused, dialled(0)).cause;
    assert_eq!(cause.kind, LinkCauseKind::PeerFull);
    assert!(
        [CloseReason::MaxSessions, CloseReason::MaxLinks]
            .map(|reason| reason as i32)
            .contains(&cause.native),
        "{cause:?}"
    );
}

/// The kernel's own number comes with the kind: a connect no socket listens for, on the loopback.
/// Turned red by a dial whose error number is let go of where the stack reads it
/// (`StreamSocket::open_refused` of the host's stream).
#[cfg(unix)]
#[test]
fn a_refused_connect_is_told_with_the_kernels_number() {
    let router = super::Router::start(CatchAll::None);
    let held = super::dial_set::refused_port();
    let engine = super::open_with(
        super::config(&router)
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .dial(vec![format!("tcp/127.0.0.1:{}", held.port())])
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
    );
    let facts = told(&*engine, dialled(0));
    assert_eq!(
        facts.cause,
        LinkCause::new(LinkCauseKind::Refused, libc::ECONNREFUSED)
    );
    assert!(!facts.up && facts.failed > 0, "{facts:?}");
}
