// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session tells of an endpoint it holds no link to (`SessionApi::endpoint_facts`): why the
//! last try came to none, with the stack's number where it gave one, how often it was tried, and
//! each endpoint for itself. The nodes are the simulated world's, which gives no number of its own;
//! the kernel's is read by the pico ABI's system test (`files::endpoint_door`).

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
            persistence: OpenPersistence {
                connect,
                listen: OpenRetry::Once,
                listen_required: false,
                ..OpenPersistence::default()
            },
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0x6d),
            ..asks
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

/// An open refused for its one endpoint tells why with the refusal: a name with no address, and a node
/// that listens nowhere. Turned red by a refusal that keeps no cause (`EndpointRefusal::cause`).
#[test]
fn a_refused_open_tells_why_its_endpoint_came_to_no_link() {
    let sim = Sim::new(1);
    for (dial, kind) in [
        (
            "tcp/router.lab:7447".to_owned(),
            LinkCauseKind::NameNotFound,
        ),
        (format!("tcp/{NOBODY}"), LinkCauseKind::Refused),
    ] {
        let config = client_config().dial(vec![dial.clone()]);
        let Err(OpenError::Unreachable(refused)) = opened(&sim, config) else {
            panic!("{dial} is reached, or refused as no endpoint of the config");
        };
        assert_eq!(refused.endpoint.slot(), LinkSlot::dial(0), "{dial}");
        assert_eq!(refused.cause, LinkCause::new(kind, 0), "{dial}");
    }
}

/// An open whose endpoints all came to no link tells what the last of them that answered said, by that
/// endpoint's slot, and is told as out of time only where none answered. What the open refuses for stays
/// the last endpoint's. Turned red by an endpoint left unanswered whose timeout is told over the
/// answer of the one before it (`EndpointRefusal::or_answered`).
#[test]
fn an_open_tells_the_last_answer_over_an_endpoint_that_gave_none() {
    let refuses = format!("tcp/{NOBODY}");
    let silent = format!("udp/{NOBODY}");
    for (dial, last, kind, of) in [
        (vec![&silent], 0, LinkCauseKind::Timeout, 0),
        (vec![&refuses, &silent], 1, LinkCauseKind::Refused, 0),
        (vec![&silent, &refuses], 1, LinkCauseKind::Refused, 1),
    ] {
        let sim = Sim::new(1);
        sim.spend_idle_waits();
        let texts = dial.iter().map(|&text| text.clone());
        let config = client_config().dial(texts.collect::<Vec<_>>());
        let Err(OpenError::Unreachable(refused)) = opened(&sim, config) else {
            panic!("{dial:?} is reached, or refused as no endpoint of the config");
        };
        assert_eq!(refused.endpoint.slot(), LinkSlot::dial(last), "{dial:?}");
        assert_eq!(
            (refused.cause.kind, refused.slot),
            (kind, LinkSlot::dial(of)),
            "{dial:?}"
        );
    }
}

/// An open of a peer that listens and is told to fail on its endpoints answers partial connectivity
/// and tells the endpoint it did not reach that answered last, as out of time where none of those
/// did: of a walk none of whose endpoints came up, of one passed before the endpoint that did, of
/// those dialled besides it, and of none that came up at a later dial. The CONTROL reaches both and
/// opens. Turned red by a refusal dropped with its face (`AddedFaces::keep_unreached`), or by one
/// told of an endpoint reached since (`Besides::unreached`).
#[test]
fn an_open_partly_connected_tells_an_endpoint_it_did_not_reach() {
    let refuses = format!("tcp/{NOBODY}");
    let silent = format!("udp/{NOBODY}");
    let up = format!("tcp/{STAND_IN_AT}");
    let late = "tcp/late.lab:7447".to_owned();
    let retried = OpenRetry::For { ms: 5_000 };
    for (dial, connect, told) in [
        (
            vec![&refuses, &silent],
            OpenRetry::Once,
            Some((LinkCauseKind::Refused, 0)),
        ),
        (
            vec![&refuses, &silent, &up],
            OpenRetry::Once,
            Some((LinkCauseKind::Refused, 0)),
        ),
        (
            vec![&silent, &up],
            OpenRetry::Once,
            Some((LinkCauseKind::Timeout, 0)),
        ),
        (
            vec![&up, &refuses, &silent],
            OpenRetry::Once,
            Some((LinkCauseKind::Refused, 1)),
        ),
        (
            vec![&up, &silent, &refuses],
            OpenRetry::Once,
            Some((LinkCauseKind::Refused, 2)),
        ),
        (
            vec![&up, &silent],
            OpenRetry::Once,
            Some((LinkCauseKind::Timeout, 1)),
        ),
        (
            vec![&late, &silent, &up],
            retried,
            Some((LinkCauseKind::Timeout, 1)),
        ),
        (vec![&late, &up], retried, None),
    ] {
        let sim = Sim::new(1);
        sim.spend_idle_waits();
        let _up = sim.tcp_stand_in(STAND_IN_AT, 0x21, CatchAll::None);
        let late_at = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 98)), 7447);
        let _late = sim.tcp_stand_in(late_at, 0x22, CatchAll::None);
        sim.name_host_after(1, "late.lab", &[late_at.ip()]);
        let texts: Vec<_> = dial.iter().map(|text| text.as_str()).collect();
        let config = peer(&["tcp/10.0.0.2:7447"], &texts, connect)
            .with(|config| CoopConfig {
                // A silent endpoint leaves the ones after it most of the time to dial again.
                open_timeout_ms: 300,
                persistence: OpenPersistence {
                    connect_required: true,
                    ..config.persistence
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: crate::DialSet::Every,
                ..asks
            });
        let case = format!("{dial:?}, {connect:?}");
        let last = match (opened(&sim, config), told) {
            (Err(OpenError::PartialConnectivity(at)), Some(_)) => at.last,
            (Ok(engine), None) => {
                SessionDrive::close(&*engine);
                None
            }
            (Err(why), _) => panic!("{case}: {why:?}"),
            (Ok(_), Some(_)) => panic!("{case}: opens"),
        };
        assert_eq!(
            last.map(|at| (at.cause.kind, at.slot)),
            told.map(|(kind, row)| (kind, LinkSlot::dial(row))),
            "{case}"
        );
    }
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
#[cfg(all(feature = "threads", feature = "query", feature = "queryable"))]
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
