// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a session holds the endpoints it dials (`OpenAsks::dial_set`): as alternatives, the
//! first that answers its dial role's link, or each as a peer of its own, the others dialled once
//! as faces beside the dial role's once its link is up (`DialSet::Every`).
//!
//! The tests of two answering nodes run in the simulated world (`tests::sim`) under each seed of
//! its list, its two nodes the world's stand-ins; the tests of an endpoint that refuses its dial,
//! of the open's persistence past one (`CoopConfig::persistence`) and of a port held elsewhere
//! run over the host's loopback, whose refused connect and held port are the host's own.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};

use super::sim::{each_seed, DialPlan, Dials, Sim, STAND_IN_AT};
use super::{config, open_with, open_with_result, CatchAll, Command, Router, Stages, LOOPBACK};
use crate::{
    CoopConfig, DialSet, EndpointAt, EndpointRefusal, OpenError, OpenPersistence, OpenRetry,
    Refusal,
};
#[cfg(all(feature = "link-times", feature = "listen", feature = "push"))]
use wz_capi_port::SessionDrive;
use wz_runtime_coop::session_drive::Locator;
use wz_runtime_coop::ClockSource;
use wz_session_core::WhatAmI;

/// The second node is another node: a session holds one face for each zid.
const SECOND_ZID: u8 = 0xc5;

/// Where the world's second stand-in accepts, beside the first's address.
const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);

/// A peer's config in the world that dials both stand-ins, the first first, held as `dial_set`.
fn both(sim: &Sim, dial_set: DialSet) -> crate::tests::Stated {
    sim.config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks { dial_set, ..asks })
        .dial(vec![
            format!("udp/{STAND_IN_AT}"),
            format!("udp/{SECOND_AT}"),
        ])
}

/// A peer that holds each endpoint as a peer of its own opens with a face up to each: the open
/// returns once the face dialled beside the dial role's answered, as zenoh-pico's peer open adds
/// each peer before it returns. Turned red by an open that dials the first endpoint alone, or one
/// that returns before the endpoint dialled beside it answered.
#[test]
fn a_peer_opens_with_a_face_up_to_each_endpoint_it_dials() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open(both(&sim, DialSet::Every));
        assert_eq!(engine.faces_up(), 2, "seed {seed:#x}");
    });
}

/// The first call a program makes once its open returned reaches every peer the open dialled: a
/// get asked with nothing stepped between is asked of both, as one asked of a session whose faces
/// come up after its open returns would complete with no query sent. Turned red by an open that
/// returns before a peer it dialled has its face.
#[cfg(feature = "query")]
#[test]
fn a_get_asked_as_the_open_returns_reaches_each_peer_it_dialled() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open(both(&sim, DialSet::Every));
        let (issued, _leg) =
            super::get::ask(&engine, "demo/first/call", &super::get::remote_get(), None);
        assert_eq!(issued, Ok(2), "seed {seed:#x}: asked of both");
        sim.reads_until(&engine, "each peer to be asked", || {
            first.seen(|s| s.queries) == 1 && second.seen(|s| s.queries) == 1
        });
    });
}

/// Alternatives open to the first that answers and dial no other, whatever the session steps
/// after: the CONTROL of the test above, and a client's endpoints. Turned red by alternatives
/// dialled as peers of their own.
#[test]
fn alternatives_open_to_the_first_that_answers_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open(both(&sim, DialSet::FirstAnswering));
        assert_eq!(engine.faces_up(), 1, "seed {seed:#x}");
        sim.rest(&engine);
        assert_eq!(
            engine.faces_up(),
            1,
            "seed {seed:#x}: no endpoint is dialled after"
        );
    });
}

/// A session whose open only begins its dial (`OpenUntil::DialBegun`) dials the endpoints beside
/// the dial role's from the step whose look brought that link up: no face is up at the open, and
/// the steps bring one up to each. Turned red by a read that leaves the endpoints besides it owed.
#[test]
fn a_session_stepped_from_its_first_dial_adds_the_others_once_its_link_is_up() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open_begun(both(&sim, DialSet::Every));
        assert_eq!(engine.faces_up(), 0, "CONTROL: the open waited for no link");
        sim.steps_until(&engine, 0, "a face up to each endpoint", || {
            engine.faces_up() == 2
        });
    });
}

/// The read whose look brings the dial role's link up dials the endpoints beside it in that same
/// read, under the look's hold: the step that first finds a face up finds the others dialled, with
/// no read after it owed for them. Turned red by a look that leaves them to a later read (the dial
/// at the dial role's edge in `Session::look`).
#[test]
fn the_read_that_brings_the_dial_role_up_dials_the_endpoints_beside_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open_begun(both(&sim, DialSet::Every));
        assert!(
            !engine.besides_were_dialled(),
            "CONTROL: seed {seed:#x}: nothing is dialled besides before a face is up"
        );
        sim.steps_until(&engine, 0, "the dial role's face up", || {
            engine.faces_up() >= 1
        });
        assert!(engine.besides_were_dialled(), "seed {seed:#x}");
    });
}

/// A session that admits no face beside its dial role's opens to the first endpoint that answers
/// and passes the others over: the face each would take is refused as one past `max_faces`, and
/// the open goes on. Turned red by an open that fails on a face it could not add.
#[test]
fn a_peer_with_no_face_to_spare_opens_on_its_dial_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open(both(&sim, DialSet::Every).with(|config| CoopConfig {
            max_faces: 0,
            ..config
        }));
        assert_eq!(engine.faces_up(), 1, "seed {seed:#x}");
    });
}

/// The endpoint beside the dial role's is dialled before a read that waits: the step after the one
/// that brought the dial role's link up asks its wait to bound nothing and dials, whatever bound
/// the program gave it, as nothing but that dial brings the next event. CONTROL: the endpoint was
/// not dialled before that step. Turned red by a face given to an endpoint with no time of its own
/// to be looked at (`Session::hold_dialled` arming no entry of its life).
#[test]
fn an_endpoint_beside_the_dial_role_is_dialled_before_a_read_waits() {
    /// A bound no step of this test is to wait out.
    const LONG_MS: u32 = 10_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open_begun(both(&sim, DialSet::Every));
        sim.steps_until(&engine, 0, "the dial role's face up", || {
            engine.besides_were_dialled()
        });
        assert_eq!(
            sim.addressed_to(SECOND_AT),
            0,
            "CONTROL: seed {seed:#x}: the endpoint is not dialled yet"
        );
        #[cfg(any(feature = "threads", feature = "push", feature = "query"))]
        sim.take_waits();
        wz_capi_port::SessionDrive::step_once(&*engine, LONG_MS)
            .expect("a session without its read task steps");
        assert!(
            sim.addressed_to(SECOND_AT) > 0,
            "seed {seed:#x}: the step dials the endpoint"
        );
        #[cfg(any(feature = "threads", feature = "push", feature = "query"))]
        assert!(
            sim.take_waits()
                .first()
                .is_none_or(|bound_us| *bound_us == 0),
            "seed {seed:#x}: no wait before the dial"
        );
    });
}

/// An endpoint whose dial is refused at once holds no other back: with room for one face beside
/// the dial role's, the place the refused endpoint's face leaves is given to the next endpoint,
/// which comes up. CONTROL: the refused endpoint was dialled. Turned red by endpoints given their
/// places once, each one past the room never dialled.
#[test]
fn an_endpoint_refused_at_once_leaves_its_place_to_the_next() {
    /// Where nothing listens, whose dial the network refuses as it begins.
    const NOBODY_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), 7447);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _third = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let config = sim
            .config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                max_faces: 1,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: DialSet::Every,
                ..asks
            })
            .dial(vec![
                format!("udp/{STAND_IN_AT}"),
                format!("tcp/{NOBODY_AT}"),
                format!("udp/{SECOND_AT}"),
            ]);
        let engine = sim.open_ip(config);
        assert!(
            sim.addressed_to(NOBODY_AT) > 0,
            "CONTROL: seed {seed:#x}: the second endpoint was dialled"
        );
        assert_eq!(engine.faces_up(), 2, "seed {seed:#x}");
    });
}

/// An endpoint given its place once is not given one again: with no retry, the endpoint that
/// refused its dial and the one whose node closed its link are dialled no more while the session
/// steps on with a place free, so the places endpoints take of those a link taken off a port may
/// have are no more than the endpoints. CONTROL: both were dialled. Turned red by a walk that
/// begins again once it gave each endpoint a place (`Besides::seated`).
#[test]
fn an_endpoint_given_its_place_once_is_not_dialled_again_when_a_place_comes_free() {
    /// Where nothing listens, whose dial the network refuses as it begins.
    const NOBODY_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), 7447);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let third = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let config = sim
            .config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                max_faces: 1,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: DialSet::Every,
                ..asks
            })
            .dial(vec![
                format!("udp/{STAND_IN_AT}"),
                format!("tcp/{NOBODY_AT}"),
                format!("udp/{SECOND_AT}"),
            ]);
        let engine = sim.open_ip(config);
        assert_eq!(
            engine.faces_up(),
            2,
            "CONTROL: seed {seed:#x}: the place went on to the third endpoint"
        );
        third.send(Command::Close);
        sim.steps_until(&engine, 0, "the third endpoint's face to go", || {
            engine.faces_up() == 1
        });
        let dialled = [NOBODY_AT, SECOND_AT].map(|at| sim.addressed_to(at));
        assert!(
            dialled.iter().all(|sent| *sent > 0),
            "CONTROL: seed {seed:#x}: both were dialled"
        );
        let mut steps = 0;
        sim.steps_with_time(&engine, 10, "the session to step on", || {
            steps += 1;
            steps > 50
        });
        assert_eq!(
            [NOBODY_AT, SECOND_AT].map(|at| sim.addressed_to(at)),
            dialled,
            "seed {seed:#x}: an endpoint was dialled again"
        );
        assert_eq!(engine.faces_up(), 1, "seed {seed:#x}");
    });
}

/// An endpoint that refuses its dial is passed over twice: the dial role's link goes on to the
/// next endpoint, and the refused one, dialled again beside it once that link is up, as
/// zenoh-pico's peer adds every connect locator still pending, takes its face with its refusal
/// and the open returns on the one face up. Turned red by an open that fails, or waits on, an
/// endpoint dialled beside the dial role's that does not answer.
#[test]
fn an_endpoint_that_refuses_its_dial_is_passed_over_and_the_open_goes_on() {
    let refused = refused_port();
    let router = Router::start(CatchAll::None);
    let engine = open_with(
        config(&router)
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: DialSet::Every,
                ..asks
            })
            .dial(vec![
                format!("tcp/127.0.0.1:{}", refused.port),
                router.endpoint(),
            ]),
    );
    assert_eq!(engine.faces_up(), 1);
}

/// How long a host that tries a refused connect again takes to answer it, in the test below: two
/// of them within [`LATE_RETRY_MS`].
const REFUSAL_MS: u64 = 100;

/// The open's retry in the test below.
const LATE_RETRY_MS: u64 = 250;

/// An endpoint whose host answers its refusal late is dialled twice by the open and each dial is
/// waited for to its answer, while the open's time lasts: zenoh-pico's peer connects each pending
/// locator in turn, and tries every locator left over once more before its open returns
/// (`vendor/zenoh-pico/src/net/session.c` @ `_z_open_connect_locator(`,
/// `vendor/zenoh-pico/src/transport/manager.c` @ `_z_add_peers_impl(`). So the open takes the two
/// refusals' time and returns on the face that answered. Refusals that outlast the open's time end
/// it (`a_stated_connect_timeout_is_where_the_whole_open_ends`).
#[test]
fn an_endpoint_refused_late_holds_the_open_for_two_refusals() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _answers = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        dials.plan_to(Locator::udp(SECOND_AT), DialPlan::RefusedAfter(REFUSAL_MS));
        sim.spend_idle_waits();
        let start = sim.clock().now_us();
        let engine = sim.open_dialling(
            sim.config()
                .with(|config| CoopConfig {
                    persistence: OpenPersistence {
                        connect: OpenRetry::For { ms: LATE_RETRY_MS },
                        ..OpenPersistence::default()
                    },
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    dial_set: DialSet::Every,
                    ..asks
                })
                .dial(vec![
                    format!("udp/{SECOND_AT}"),
                    format!("udp/{STAND_IN_AT}"),
                ]),
            &dials,
        );
        let took_us = sim.clock().now_us() - start;
        assert_eq!(engine.faces_up(), 1, "seed {seed:#x}");
        assert_eq!(dials.count(), 2, "seed {seed:#x}");
        assert_eq!(took_us, 2 * REFUSAL_MS * 1_000, "seed {seed:#x}");
    });
}

/// The dial role's link of alternatives whose first refuses its dial is to the endpoint that
/// answered, and that is the text the session lends as its dialled endpoint: what its admin space
/// reports as its transport's link, as zenoh-pico's reports the connect locator its transport
/// opened on. Turned red by the dialled text read from the first endpoint stated.
#[test]
fn the_dialled_endpoint_is_the_one_that_answered() {
    let refused = refused_port();
    let router = Router::start(CatchAll::None);
    let engine = open_with(config(&router).dial(vec![
        format!("tcp/127.0.0.1:{}", refused.port),
        router.endpoint(),
    ]));
    assert_eq!(engine.faces_up(), 1);
    assert_eq!(engine.read_dialled(str::to_owned), Some(router.endpoint()));
}

/// A loopback port nothing listens on while it is held: a TCP dial to it is refused by the host at
/// once. The number is the near end of a connection the guard holds open, the listener it was made
/// to let go, so the host answers a dial of it with a reset and hands it to no `bind(:0)`. A number
/// bound and let go would be the next `bind(:0)`'s, the engine's own listener among them, and the
/// dial meant to be refused would be answered.
struct RefusedPort {
    /// The near end, whose number is the port.
    _near: TcpStream,
    /// The far end, held so the connection stays open.
    _far: TcpStream,
    port: u16,
}

/// A port that refuses a dial for as long as the guard is held ([`RefusedPort`]).
fn refused_port() -> RefusedPort {
    let listener = TcpListener::bind(SocketAddr::from((LOOPBACK, 0))).expect("a loopback listener");
    let near = TcpStream::connect(listener.local_addr().expect("the listener's address"))
        .expect("a connection to hold");
    let (far, _) = listener
        .accept()
        .expect("the far end of the held connection");
    let port = near.local_addr().expect("the held end's address").port();
    RefusedPort {
        _near: near,
        _far: far,
        port,
    }
}

/// A TCP listener on a port below the ports the host gives a bind of port 0, and its number, handed
/// once in the process as a router stand-in's is: a test that lets it go for a session to listen on
/// has no socket another test binds on port 0 given the number in between.
fn held_below_ephemeral() -> (TcpListener, u16) {
    loop {
        let port = super::router_port();
        if let Ok(held) = TcpListener::bind(SocketAddr::from((LOOPBACK, port))) {
            return (held, port);
        }
    }
}

/// A peer that listens and dials `endpoint`, under `persistence`.
fn listening_peer(
    router: &Router,
    endpoint: String,
    persistence: OpenPersistence,
) -> crate::tests::Stated {
    config(router)
        .with(|config| CoopConfig {
            persistence,
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            dial_set: DialSet::Every,
            ..asks
        })
        .dial(vec![endpoint])
        .listen(vec!["tcp/127.0.0.1:0".to_owned()])
}

/// A peer that listens and whose endpoints to dial all refuse opens on its port, as zenoh-pico's
/// peer whose listener opened leaves its connect locators to its background task; told to fail
/// on them, it fails with partial connectivity, as pico's does. The CONTROL is the same peer that
/// does not listen, whose open fails as unreachable whatever it is told. Turned red by a dial
/// role that ends the session of a listening peer (`LinkPlan::rest_or_require`), by an open that
/// waits on a resting face (`UnicastLink::open_settled`), or by the refusal not mapped
/// (`dial_refusal`).
#[test]
fn a_listening_peer_whose_endpoints_all_refuse_opens_unless_told_to_fail() {
    let stages = Stages::begin(
        "a_listening_peer_whose_endpoints_all_refuse_opens_unless_told_to_fail",
        "the router and the refusing port",
    );
    let router = Router::start(CatchAll::None);
    let held = refused_port();
    let refused = format!("tcp/127.0.0.1:{}", held.port);
    stages.enter("the listening peer's open");
    let engine = open_with(listening_peer(
        &router,
        refused.clone(),
        OpenPersistence::default(),
    ));
    assert_eq!(engine.faces_up(), 0);
    assert_eq!(crate::tests::listened(&engine).len(), 1, "the peer listens");
    stages.enter("the listening peer's close");
    drop(engine);
    stages.enter("the open of the listening peer told to fail");
    let required = OpenPersistence {
        connect_required: true,
        ..OpenPersistence::default()
    };
    assert!(matches!(
        open_with_result(listening_peer(&router, refused.clone(), required)),
        Some(OpenError::PartialConnectivity(_))
    ));
    let dialling_only = |persistence| {
        listening_peer(&router, refused.clone(), persistence).listen(Vec::<String>::new())
    };
    for (persistence, stage) in [
        (
            OpenPersistence::default(),
            "the open of the peer that only dials",
        ),
        (
            required,
            "the open of the peer that only dials, told to fail",
        ),
    ] {
        stages.enter(stage);
        assert!(
            matches!(
                open_with_result(dialling_only(persistence)),
                Some(OpenError::Unreachable(_))
            ),
            "CONTROL: {persistence:?}"
        );
    }
}

/// An open told to fail on an endpoint it does not reach fails with partial connectivity when one
/// dialled besides the dial role's refuses, where the open not told so goes on (the test above
/// it). Turned red by an open that does not count the faces dialled besides that came up
/// (`AddedFaces::besides_short`).
#[test]
fn a_required_endpoint_dialled_beside_the_dial_role_that_refuses_fails_the_open() {
    let router = Router::start(CatchAll::None);
    let refused = refused_port();
    assert!(matches!(
        open_with_result(
            config(&router)
                .with(|config| CoopConfig {
                    persistence: OpenPersistence {
                        connect_required: true,
                        ..OpenPersistence::default()
                    },
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    dial_set: DialSet::Every,
                    ..asks
                })
                .dial(vec![
                    format!("tcp/127.0.0.1:{}", refused.port),
                    router.endpoint()
                ])
        ),
        Some(OpenError::PartialConnectivity(_))
    ));
}

/// An endpoint dialled besides the dial role's that does not answer yet is dialled again at the
/// retry's pace while what is left of the open's retry lasts: told to fail on it, the open waits
/// and returns with a face up to each once its node answers; with no retry it fails. Turned red
/// by a face dialled besides that goes at its first refusal (`LinkRole::Added`), by a retry not
/// handed down from the dial role (`UnicastLink::open_within`), or by an open that does not wait
/// for a face waiting to dial again (`AddedFaces::besides_pending`). Each open dials a router of its
/// own: a stand-in answers one session.
#[test]
fn an_endpoint_dialled_beside_is_dialled_again_while_the_retry_lasts() {
    let late = super::router_port();
    let config = |router: &Router, connect| {
        super::config(router)
            .with(|config| CoopConfig {
                persistence: OpenPersistence {
                    connect,
                    connect_required: true,
                    ..OpenPersistence::default()
                },
                whatami: WhatAmI::Peer,
                open_timeout_ms: 300,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: DialSet::Every,
                ..asks
            })
            .dial(vec![router.endpoint(), format!("udp/127.0.0.1:{late}")])
    };
    let router = Router::start(CatchAll::None);
    assert!(
        matches!(
            open_with_result(config(&router, OpenRetry::Once)),
            Some(OpenError::PartialConnectivity(_))
        ),
        "CONTROL: no node answers the second endpoint and it is dialled once"
    );
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let second = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        let _second = Router::start_on_as(late, SECOND_ZID, CatchAll::None);
        let _ = stopped.recv();
    });
    let router = Router::start(CatchAll::None);
    let engine = open_with(config(&router, OpenRetry::For { ms: 5_000 }));
    assert_eq!(engine.faces_up(), 2);
    drop(engine);
    drop(stop);
    second.join().expect("the second router ran");
}

/// A port another socket holds is listened on again while the listen's retry lasts, and the open
/// goes on once it is let go of; with no retry the open fails on it where the port is required,
/// and goes on without it where it is not, dialling as a peer that does not listen. Turned red by
/// a listen tried once whatever its retry (`LinkPlan::listen_retrying`), or a port not required that
/// fails the open (`LinkPlan::open_ports`). Each open that dials dials a router of its own: a
/// stand-in answers one session.
#[test]
fn a_port_held_elsewhere_is_listened_on_again_while_the_retry_lasts() {
    let (held, port) = held_below_ephemeral();
    let config = |router: &Router, listen, listen_required| {
        super::config(router)
            .with(|config| CoopConfig {
                persistence: OpenPersistence {
                    listen,
                    listen_required,
                    ..OpenPersistence::default()
                },
                whatami: WhatAmI::Peer,
                ..config
            })
            .listen(vec![format!("tcp/127.0.0.1:{port}")])
    };
    let router = Router::start(CatchAll::None);
    assert!(
        matches!(
            open_with_result(config(&router, OpenRetry::Once, true)),
            Some(OpenError::Listen(EndpointRefusal {
                endpoint: EndpointAt::Listen(0),
                why: Refusal::Link(_),
                ..
            }))
        ),
        "CONTROL: the port is held"
    );
    let engine = open_with(config(&router, OpenRetry::Once, false));
    assert!(
        crate::tests::listened(&engine).is_empty(),
        "the port is passed over"
    );
    assert_eq!(engine.faces_up(), 1, "the peer opens on its dial");
    drop(engine);
    let freed = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        drop(held);
    });
    let router = Router::start(CatchAll::None);
    let engine = open_with(config(&router, OpenRetry::For { ms: 5_000 }, true));
    assert_eq!(crate::tests::listened(&engine).len(), 1);
    assert_eq!(engine.faces_up(), 1);
    freed.join().expect("the port was let go of");
}

/// The key an endpoint states a first wait of none between its tries by.
#[cfg(feature = "link-times")]
const NO_WAIT: &str = "#retry_period_init_ms=0";

/// How a session of a mixed list holds its endpoints: a peer each as a peer of its own, a client as
/// alternatives, and one that holds the endpoint it retries.
#[cfg(feature = "link-times")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lists {
    Peer,
    Client,
    #[cfg(feature = "connect-holds-endpoint")]
    HoldingClient,
}

#[cfg(feature = "link-times")]
impl Lists {
    const EACH: &'static [Self] = &[
        Self::Peer,
        Self::Client,
        #[cfg(feature = "connect-holds-endpoint")]
        Self::HoldingClient,
    ];

    /// The session that dials `to` behind its open on `dials`.
    fn open(
        self,
        sim: &Sim,
        to: Vec<String>,
        dials: &Dials,
    ) -> Result<crate::EngineHold<super::sim::DialEngine>, OpenError> {
        self.open_as(sim, to, dials, |config| config)
    }

    /// [`Self::open`] by the session `stated` makes of its config.
    fn open_as(
        self,
        sim: &Sim,
        to: Vec<String>,
        dials: &Dials,
        stated: impl FnOnce(CoopConfig) -> CoopConfig,
    ) -> Result<crate::EngineHold<super::sim::DialEngine>, OpenError> {
        let (dial_set, whatami) = match self {
            Self::Peer => (DialSet::Every, WhatAmI::Peer),
            _ => (DialSet::FirstAnswering, WhatAmI::Client),
        };
        let config = sim
            .config()
            .with(|config| CoopConfig {
                whatami,
                open_timeout_ms: 50,
                persistence: OpenPersistence {
                    connect: OpenRetry::Behind,
                    ..config.persistence
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks { dial_set, ..asks })
            .with(stated)
            .dial(to);
        #[cfg_attr(not(feature = "connect-holds-endpoint"), allow(unused_mut))]
        let mut policy = crate::engine::resolve_policy(&config);
        #[cfg(feature = "connect-holds-endpoint")]
        policy
            .select_client_connect_holds_endpoint(if self == Self::HoldingClient {
                wz_session_core::policy::ClientConnectHoldsEndpoint::On
            } else {
                wz_session_core::policy::ClientConnectHoldsEndpoint::Off
            })
            .expect("a value of the policy");
        sim.spend_idle_waits();
        sim.open_dialling_under(
            config,
            wz_session_core::link_settings::LinkStatements::new(),
            policy,
            dials,
        )
    }
}

/// The instants, in milliseconds from the first, at which `dials` counted a dial while the session
/// ran for a second of its clock, or until it ended.
#[cfg(feature = "link-times")]
fn dialled_in_a_second(
    sim: &Sim,
    engine: &crate::Session<super::sim::DialLinks, super::sim::SetClock>,
    dials: &Dials,
) -> Vec<u64> {
    let began = sim.clock().now_us();
    let mut at = Vec::new();
    for _ in 0..200 {
        while at.len() < dials.count() {
            at.push((sim.clock().now_us() - began) / 1_000);
        }
        sim.advance_ms(5);
        if wz_capi_port::SessionDrive::step_once(engine, 0).is_err() {
            break;
        }
    }
    at
}

/// An endpoint that states no first wait is dialled once until a link is up, wherever it stands in
/// the list and whatever the endpoint beside it waits, as zenoh's connect dials it, whether that one
/// answers or not. A client that settled on, or holds, the endpoint before it never comes to it.
/// The CONTROLs are the same lists of two endpoints that both wait, dialled again at their pace.
/// Turned red by a retry the endpoints of a list share (`LinkData::tries_row_once`), by a round
/// that dials it again (`UnicastLink::bound_dial`'s answer unread), or by a face given it beside
/// the dial role that had dialled it (`Besides::had_its_dial`).
#[cfg(feature = "link-times")]
#[test]
fn an_endpoint_that_states_no_first_wait_is_dialled_once_beside_one_that_waits() {
    let count = |lists: Lists, stated: &str, stated_first: bool, answers: bool| {
        let sim = Sim::new(0x5eed_d1a8);
        let _answering = answers.then(|| sim.stand_in(CatchAll::None));
        let dials = Dials::new();
        dials.plan_to(Locator::udp(SECOND_AT), DialPlan::HeldThenRefused(0));
        let mut to = vec![
            format!("udp/{SECOND_AT}{stated}"),
            format!("udp/{STAND_IN_AT}"),
        ];
        if !stated_first {
            to.reverse();
        }
        let engine = lists
            .open(&sim, to, &dials)
            .expect("an open that waits for no link");
        let dialled = dialled_in_a_second(&sim, &engine, &dials).len();
        assert_eq!(engine.faces_up(), usize::from(answers), "{lists:?}");
        dialled
    };
    for lists in Lists::EACH.iter().copied() {
        for stated_first in [true, false] {
            for answers in [true, false] {
                let case = format!("{lists:?}, first {stated_first}, answered {answers}");
                #[cfg(feature = "connect-holds-endpoint")]
                let held = lists == Lists::HoldingClient;
                #[cfg(not(feature = "connect-holds-endpoint"))]
                let held = false;
                let passed = !stated_first && (held || (answers && lists != Lists::Peer));
                assert_eq!(
                    count(lists, NO_WAIT, stated_first, answers),
                    usize::from(!passed),
                    "{case}"
                );
                if held {
                    continue;
                }
                let control = match (lists, stated_first, answers) {
                    (Lists::Peer, true, true) => 5,
                    (_, true, true) => 1,
                    (Lists::Client, false, true) => 0,
                    _ => 4,
                };
                assert_eq!(
                    count(lists, "", stated_first, answers),
                    control,
                    "CONTROL: {case}"
                );
            }
        }
    }
}

/// An endpoint that waits is dialled again at its own waits, and no sooner for one beside it that
/// states none: with every dial refused at once, the list's dials are the first of each endpoint
/// and then the waiting one's alone, 100, 300 and 700 ms on. The CONTROL is a list that both wait,
/// whose rounds dial both at those instants. Turned red by a round that comes again at the wait of
/// an endpoint dialled no more (`LinkData::leave_row`).
#[cfg(feature = "link-times")]
#[test]
fn an_endpoint_that_waits_keeps_its_waits_beside_one_that_states_none() {
    for lists in Lists::EACH.iter().copied() {
        for (first, second, at) in [
            (NO_WAIT, "", vec![0, 0, 100, 300, 700]),
            ("", NO_WAIT, vec![0, 0, 100, 300, 700]),
            ("", "", vec![0, 0, 100, 100, 300, 300, 700, 700]),
        ] {
            #[cfg(feature = "connect-holds-endpoint")]
            if lists == Lists::HoldingClient && first.is_empty() {
                // Its first endpoint is the one it holds: it comes to no other.
                continue;
            }
            let sim = Sim::new(0x5eed_d1a9);
            let dials = Dials::new();
            dials.plan(DialPlan::HeldThenRefused(0));
            let to = vec![
                format!("udp/{SECOND_AT}{first}"),
                format!("udp/{STAND_IN_AT}{second}"),
            ];
            let engine = lists
                .open(&sim, to, &dials)
                .expect("an open that waits for no link");
            assert_eq!(
                dialled_in_a_second(&sim, &engine, &dials),
                at,
                "{lists:?}: {first:?} beside {second:?}"
            );
        }
    }
}

/// A list none of whose endpoints waits is dialled once each, and the open whose every dial was
/// refused fails there under a retry without end, as zenoh's does. Turned red by a round that comes
/// again for endpoints dialled no more (`RoundWait::none_waits` unread by the walk).
#[cfg(feature = "link-times")]
#[test]
fn a_list_of_endpoints_that_state_no_first_wait_is_dialled_once_and_its_open_fails() {
    for lists in Lists::EACH.iter().copied() {
        let sim = Sim::new(0x5eed_d1aa);
        let dials = Dials::new();
        dials.plan(DialPlan::HeldThenRefused(0));
        let to = [SECOND_AT, STAND_IN_AT].map(|at| format!("udp/{at}{NO_WAIT}"));
        let opened = lists.open(&sim, to.into(), &dials);
        assert!(opened.is_err(), "{lists:?}");
        assert_eq!(dials.count(), 2, "{lists:?}");
    }
}

/// An open of an endpoint whose connection comes late and whose peer never answers the handshake
/// is given up at the open's one timeout from the dial, as zenoh's is, by a peer and by a client.
/// The CONTROLs are an endpoint that never connects, given up then too, and a session of
/// zenoh-pico's, whose handshake has the whole timeout from the link. Turned red by a session of
/// zenoh's dialect whose handshake is timed from the link, or by one of zenoh-pico's whose is not
/// (`link_times`).
#[cfg(feature = "link-times")]
#[test]
fn an_open_whose_link_comes_late_is_given_up_at_its_one_timeout() {
    use wz_session_core::wire_dialect::WireDialect;

    for lists in Lists::EACH.iter().copied() {
        for (wire_dialect, met, over_ms) in [
            (WireDialect::Zenoh, DialPlan::MadeAfter(30), 50),
            (WireDialect::Zenoh, DialPlan::Unanswered, 50),
            (WireDialect::Pico, DialPlan::MadeAfter(30), 80),
        ] {
            let sim = Sim::new(0x5eed_d1ae);
            let dials = Dials::new();
            dials.plan(met);
            let began = sim.clock().now_us();
            let to = vec![format!("udp/{SECOND_AT}{NO_WAIT}")];
            let opened = lists.open_as(&sim, to, &dials, |config| CoopConfig {
                wire_dialect,
                persistence: OpenPersistence {
                    connect: OpenRetry::Endless,
                    ..config.persistence
                },
                ..config
            });
            assert!(opened.is_err(), "{lists:?}, {wire_dialect:?}, {met:?}");
            let ms = (sim.clock().now_us() - began) / 1_000;
            assert_eq!(ms, over_ms, "{lists:?}, {wire_dialect:?}, {met:?}");
            assert_eq!(dials.count(), 1, "{lists:?}, {met:?}");
        }
    }
}

/// An open of a name of two addresses is given up at the open's one timeout in zenoh's dialect,
/// each address having its share of it: with the first silent the second is reached at half of
/// it, and with both silent the open ends at the whole. The CONTROL is a session of zenoh-pico's,
/// which gives each address the whole. Turned red by an address given the whole time in zenoh's
/// dialect, which either keeps the open from the second or takes twice its time
/// (`LinkSupervisor::step_dial` not telling the life its addresses).
#[cfg(all(feature = "link-times", feature = "listen"))]
#[test]
fn an_open_of_a_name_shares_its_one_timeout_among_the_addresses() {
    use wz_session_core::wire_dialect::WireDialect;

    const NAME: &str = "router.example";
    let silent = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), SECOND_AT.port());
    let open = |sim: &Sim, dials: &Dials, wire_dialect| {
        sim.name_host(NAME, &[silent.ip(), SECOND_AT.ip()]);
        let to = vec![format!("udp/{NAME}:{}{NO_WAIT}", SECOND_AT.port())];
        let began = sim.clock().now_us();
        let opened = Lists::Client.open_as(sim, to, dials, |config| CoopConfig {
            wire_dialect,
            persistence: OpenPersistence {
                connect: OpenRetry::Endless,
                ..config.persistence
            },
            ..config
        });
        (opened, (sim.clock().now_us() - began) / 1_000)
    };
    for (wire_dialect, second_ms, over_ms) in
        [(WireDialect::Zenoh, 25, 50), (WireDialect::Pico, 50, 100)]
    {
        let sim = Sim::new(0x5eed_d1af);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let dials = Dials::new();
        dials.plan_to(Locator::udp(silent), DialPlan::Unanswered);
        let (opened, ms) = open(&sim, &dials, wire_dialect);
        assert!(opened.is_ok(), "{wire_dialect:?}: the second is reached");
        assert_eq!(ms, second_ms, "{wire_dialect:?}: as the first is passed");
        assert_eq!(dials.count(), 1, "{wire_dialect:?}: the first tried once");

        let sim = Sim::new(0x5eed_d1b0);
        let dials = Dials::new();
        dials.plan(DialPlan::Unanswered);
        let (opened, ms) = open(&sim, &dials, wire_dialect);
        assert!(opened.is_err(), "{wire_dialect:?}: neither answers");
        assert_eq!(ms, over_ms, "{wire_dialect:?}: the whole open");
        assert_eq!(dials.count(), 2, "{wire_dialect:?}: each tried once");
    }
}

/// A third node's address, where no stand-in answers but one a test puts there.
#[cfg(all(feature = "link-times", feature = "listen"))]
const THIRD_AT: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)), SECOND_AT.port());

/// A stated connect timeout is where the whole open ends in zenoh's dialect, whether one endpoint is
/// silent or each of two is, and where the open's own timeout would let the second be reached after
/// it: the dial under way is given up there. In zenoh-pico's it is the longest one silent endpoint
/// holds the open, its dial unanswered or its handshake: an open of one ends at it, and of several
/// the one after each silent one is dialled then, so the open is over within as many times it as
/// there are endpoints, and no round begins past it. The CONTROLs are the open that tries each
/// endpoint once, which has the open's timeout for each, and the one without end, which reaches the
/// second after that. Turned red by either dialect's open bounded as the other's
/// (`LinkData::dial_end`, `UnicastLink::walk`).
#[cfg(all(feature = "link-times", feature = "listen"))]
#[test]
fn a_stated_connect_timeout_is_where_the_whole_open_ends() {
    use wz_session_core::wire_dialect::WireDialect;

    // The timeout, the endpoints dialled and whether the last answers, and when the open is over and
    // whether with a link: in zenoh's dialect, and in zenoh-pico's.
    let bounded = |ms| OpenRetry::For { ms };
    let cases = [
        (bounded(30), 1, false, [(30, false), (30, false)]),
        (bounded(30), 2, false, [(30, false), (60, false)]),
        (bounded(30), 3, false, [(30, false), (90, false)]),
        (bounded(30), 2, true, [(30, false), (30, true)]),
        (bounded(30), 3, true, [(30, false), (60, true)]),
        (bounded(70), 1, false, [(70, false), (70, false)]),
        (bounded(70), 2, false, [(70, false), (100, false)]),
        (bounded(70), 2, true, [(50, true), (50, true)]),
        (OpenRetry::Once, 1, false, [(50, false), (50, false)]),
        (OpenRetry::Once, 2, false, [(100, false), (100, false)]),
        (OpenRetry::Endless, 2, true, [(50, true), (50, true)]),
    ];
    for (at, wire_dialect) in [WireDialect::Zenoh, WireDialect::Pico]
        .into_iter()
        .enumerate()
    {
        for (connect, ends, answers, over) in cases {
            let sim = Sim::new(0x5eed_d1b2);
            let to: Vec<SocketAddr> = [STAND_IN_AT, SECOND_AT, THIRD_AT]
                .into_iter()
                .take(ends)
                .collect();
            let _last = answers.then(|| sim.stand_in_as(to[ends - 1], SECOND_ZID, CatchAll::None));
            // The first is silent from its dial on, and any after it from its handshake on.
            let dials = Dials::new();
            dials.plan_to(Locator::udp(STAND_IN_AT), DialPlan::Unanswered);
            let to = to.iter().map(|at| format!("udp/{at}")).collect();
            let began = sim.clock().now_us();
            let opened = Lists::Client.open_as(&sim, to, &dials, |config| CoopConfig {
                wire_dialect,
                persistence: OpenPersistence {
                    connect,
                    ..config.persistence
                },
                ..config
            });
            let ms = (sim.clock().now_us() - began) / 1_000;
            let case = format!("{wire_dialect:?}, {connect:?}, {ends} endpoints");
            assert_eq!((ms, opened.is_ok()), over[at], "{case}");
        }
    }
}

/// The endpoints an open dials beside the first, one whose link is silent and one whose dial is, end
/// with the open's connect timeout where the first left them any of it. In zenoh-pico's dialect
/// each has it whole from its own dial, so where the first endpoint was silent all of it the open
/// is over at twice it. The CONTROL tries each once, both at one time for the open's timeout. Turned
/// red by a face beside given what the first left alone (`UnicastLink::open_within`).
#[cfg(all(feature = "link-times", feature = "listen"))]
#[test]
fn the_faces_beside_an_opens_first_end_with_its_connect_timeout() {
    use wz_session_core::wire_dialect::WireDialect::{Pico, Zenoh};
    let first = [STAND_IN_AT, SECOND_AT, THIRD_AT];
    let second = [THIRD_AT, STAND_IN_AT, SECOND_AT];
    for (wire_dialect, to, connect, over_ms) in [
        (Zenoh, first, OpenRetry::For { ms: 30 }, 30),
        (Zenoh, first, OpenRetry::For { ms: 70 }, 70),
        (Zenoh, first, OpenRetry::Once, 50),
        (Pico, first, OpenRetry::For { ms: 30 }, 30),
        (Pico, first, OpenRetry::For { ms: 70 }, 70),
        (Pico, first, OpenRetry::Once, 50),
        (Pico, second, OpenRetry::For { ms: 30 }, 60),
    ] {
        let sim = Sim::new(0x5eed_d1b3);
        let _answers = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        dials.plan_to(Locator::udp(THIRD_AT), DialPlan::Unanswered);
        let case = format!("{wire_dialect:?}, {to:?}, {connect:?}");
        let to = to.iter().map(|at| format!("udp/{at}")).collect();
        let began = sim.clock().now_us();
        let opened = Lists::Peer.open_as(&sim, to, &dials, |config| CoopConfig {
            wire_dialect,
            persistence: OpenPersistence {
                connect,
                connect_required: true,
                ..config.persistence
            },
            ..config
        });
        assert!(
            matches!(opened.err(), Some(OpenError::PartialConnectivity(_))),
            "{case}"
        );
        let ms = (sim.clock().now_us() - began) / 1_000;
        assert_eq!(ms, over_ms, "{case}");
    }
}

/// The session `config` opens on links that dial TCP, what the open answered, and after how many
/// milliseconds of its clock.
#[cfg(all(feature = "link-times", feature = "listen"))]
fn opened_over_tcp(
    sim: &Sim,
    config: crate::tests::Stated,
) -> (
    Result<crate::EngineHold<super::sim::IpEngine>, OpenError>,
    u64,
) {
    use super::sim::SESSION_HOST;
    let policy = crate::engine::resolve_policy(&config);
    let began = sim.clock().now_us();
    let opened = sim.open_over(
        sim.ip_links(SESSION_HOST),
        SESSION_HOST,
        config,
        policy,
        crate::OpenKeyIds::none(),
    );
    (opened, (sim.clock().now_us() - began) / 1_000)
}

/// An open that fails beside a link that came up tells that link's node its Close and returns at the
/// open's own end: it waits for no end of a node that hangs and keeps its stream, as it left it
/// nothing to read but that. The CONTROL is the close of a session that opened, which gives the node
/// time. Turned red by a refused open whose close waits as a session's does
/// (`Session::open_refused`).
#[cfg(all(feature = "link-times", feature = "listen", feature = "push"))]
#[test]
fn an_open_that_fails_beside_a_link_waits_for_no_end_of_its_node() {
    use std::{cell::Cell, rc::Rc};
    const OPEN_MS: u64 = 300;
    for fails in [true, false] {
        let sim = Sim::new(0x5eed_d1b6);
        sim.spend_idle_waits();
        // A shutdown ends what its own end sends alone, as a host's does.
        sim.reset_takes_unread();
        let node = Rc::new(sim.tcp_stand_in(STAND_IN_AT, SECOND_ZID, CatchAll::None));
        // What a wait for the node's stream takes once the node hangs.
        let (hangs, clock) = (Rc::new(Cell::new(false)), sim.clock());
        let (hung, beside) = (hangs.clone(), clock.clone());
        sim.beside_stream_waits(move || {
            if hung.get() {
                beside.advance_us(10_000);
            }
        });
        let mut to = vec![format!("tcp/{STAND_IN_AT}")];
        if fails {
            // No node answers there, so the open waits at rest once the first link is up.
            to.push(format!("udp/{THIRD_AT}"));
            let (up, freezes, hung) = (node.clone(), node.clone(), hangs.clone());
            sim.beside_idle_wait(
                move || up.established(),
                move || {
                    freezes.freeze();
                    hung.set(true);
                },
            );
        }
        let config = sim
            .config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                open_timeout_ms: OPEN_MS,
                persistence: OpenPersistence {
                    connect: OpenRetry::Once,
                    connect_required: true,
                    ..config.persistence
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: DialSet::Every,
                ..asks
            })
            .dial(to);
        let (opened, ms) = opened_over_tcp(&sim, config);
        if fails {
            assert!(matches!(
                opened.err(),
                Some(OpenError::PartialConnectivity(_))
            ));
            assert!(hangs.get(), "the node hung before the open failed");
            assert_eq!(ms, OPEN_MS, "how long the open that failed took");
        } else {
            node.freeze();
            hangs.set(true);
            let opened = opened.expect("CONTROL: the node answers");
            // A node sent nothing of the program's is not waited for.
            opened
                .publish_on_wire_all(
                    "demo/dial/set",
                    &wz_capi_port::WireKey::literal(),
                    &[0],
                    &wz_session_core::publish_options::PublishOptions::put()
                        .with_locality(wz_session_core::locality::Locality::Remote),
                )
                .expect("the session sends the put");
            let from_us = clock.now_us();
            SessionDrive::close(&*opened);
            assert!(clock.now_us() > from_us, "CONTROL: a close waits");
        }
        assert!(!node.read_a_close(), "the node hangs");
        node.thaw();
        sim.turns_to_rest();
        assert!(
            node.read_a_close(),
            "told the Close, of a failed open: {fails}"
        );
    }
}

/// An endpoint that takes the link and says nothing over it holds an open for the connect timeout
/// alone, though the handshake's own time is ten times it: behind one of those, or two, a node that
/// answers is linked once each had its timeout, and an open that dials no other fails then. Turned
/// red by an open that ends at its timeout with an endpoint undialled, or by a handshake it does
/// not bound (`LinkData::dial_end`).
#[cfg(all(feature = "link-times", feature = "listen"))]
#[test]
fn a_node_behind_endpoints_that_say_nothing_is_linked_within_their_timeouts() {
    const T_MS: u64 = 1_000;
    for (silent, answers) in [(1, false), (2, false), (0, true), (1, true), (2, true)] {
        let sim = Sim::new(0x5eed_d1b5);
        sim.spend_idle_waits();
        let at = [SECOND_AT, THIRD_AT, STAND_IN_AT];
        let _silent: Vec<_> = at[..silent]
            .iter()
            .map(|at| sim.tcp_silent_node(*at))
            .collect();
        let _answers = answers.then(|| sim.tcp_stand_in(STAND_IN_AT, SECOND_ZID, CatchAll::None));
        let to: Vec<_> = at[..silent]
            .iter()
            .chain(answers.then_some(&STAND_IN_AT))
            .map(|at| format!("tcp/{at}"))
            .collect();
        let config = sim
            .config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Client,
                wire_dialect: wz_session_core::wire_dialect::WireDialect::Pico,
                open_timeout_ms: 10_000,
                persistence: OpenPersistence {
                    connect: OpenRetry::For { ms: T_MS },
                    ..config.persistence
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: DialSet::FirstAnswering,
                ..asks
            })
            .dial(to);
        let (opened, ms) = opened_over_tcp(&sim, config);
        let case = format!("{silent} silent, answered: {answers}");
        assert_eq!(opened.is_ok(), answers, "{case}: {:?}", opened.err());
        assert_eq!(ms, silent as u64 * T_MS, "{case}");
    }
}

/// A peer whose open answered goes on dialling the endpoints it did not reach past the connect
/// timeout it stated, each of whose dials is refused: a node that listens three seconds on is
/// linked, where that is one second. A peer that listens, whose open waits for no node, one that
/// also dials a node that answers, and one that returned with its dials begun. The CONTROLs fail at
/// the timeout: the peer that has nothing but its dials to wait for, and the one told to fail on
/// them. Turned red by a retry that keeps its time once the open answered
/// (`LinkData::outlasts_open`), of the dial role's face or of one beside it
/// (`UnicastLink::open_within`).
#[cfg(all(feature = "link-times", feature = "listen"))]
#[test]
fn a_node_that_listens_after_the_connect_timeout_is_linked_by_a_peer_that_opened() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Peer {
        Listens,
        Reached,
        Returned,
        OnlyDials,
        Requires,
    }
    for peer in [
        Peer::Listens,
        Peer::Reached,
        Peer::Returned,
        Peer::OnlyDials,
        Peer::Requires,
    ] {
        let sim = Sim::new(0x5eed_d1b4);
        sim.spend_idle_waits();
        let reached = (peer == Peer::Reached)
            .then(|| sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None));
        let to: Vec<_> = reached
            .iter()
            .map(|_| format!("tcp/{STAND_IN_AT}"))
            .chain([format!("tcp/{SECOND_AT}")])
            .collect();
        let config = sim
            .config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                wire_dialect: wz_session_core::wire_dialect::WireDialect::Pico,
                open_timeout_ms: 10_000,
                persistence: OpenPersistence {
                    connect: OpenRetry::For { ms: 1_000 },
                    connect_required: peer == Peer::Requires,
                    ..config.persistence
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: DialSet::Every,
                ..asks
            })
            .dial(to);
        let config = if matches!(peer, Peer::Listens | Peer::Requires) {
            config.listen(vec![format!("tcp/{}:0", super::sim::SESSION_HOST)])
        } else {
            config
        };
        let began = sim.clock().now_us();
        let (opened, ms) = if peer == Peer::Returned {
            (Ok(sim.open_ip_begun(config)), 0)
        } else {
            opened_over_tcp(&sim, config)
        };
        if matches!(peer, Peer::OnlyDials | Peer::Requires) {
            assert!(opened.is_err(), "CONTROL: {peer:?}");
            assert_eq!(ms, 1_000, "CONTROL: {peer:?}");
            continue;
        }
        let engine = opened.expect("an open no endpoint fails");
        assert_eq!(ms, 0, "{peer:?}: it waits for no retry");
        while sim.clock().now_us() - began < 3_000_000 {
            wz_capi_port::SessionDrive::step_once(&*engine, 0).expect("the session is open");
            sim.turn();
            sim.advance_ms(10);
        }
        let up = usize::from(peer == Peer::Reached);
        assert_eq!(engine.faces_up(), up, "{peer:?}: nobody listens");
        let _late = sim.tcp_stand_in(SECOND_AT, SECOND_ZID, CatchAll::None);
        sim.steps_with_time(&engine, 10, "the late node's link", || {
            engine.faces_up() == up + 1
        });
        let linked_ms = (sim.clock().now_us() - began) / 1_000;
        assert!(linked_ms <= 5_000, "{peer:?}: after {linked_ms} ms");
    }
}

/// A face dialled beside the session's own shares its time among the addresses of its host as the
/// open's dial does, though its dial is begun before it is placed: with the first silent the second
/// is reached at half the open timeout. The CONTROL is a name whose first address answers. Turned
/// red by a dial placed with its addresses untold (`LinkSupervisor::put_dial`).
#[cfg(all(feature = "link-times", feature = "listen"))]
#[test]
fn a_face_dialled_beside_shares_its_time_among_the_addresses() {
    let silent = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), SECOND_AT.port());
    for (first, up_ms) in [(silent, 25..30), (SECOND_AT, 0..5)] {
        let sim = Sim::new(0x5eed_d1b1);
        let _own = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        sim.name_host("router.example", &[first.ip(), SECOND_AT.ip()]);
        let dials = Dials::new();
        let engine = Lists::Client
            .open(&sim, vec![format!("udp/{STAND_IN_AT}")], &dials)
            .expect("the session's own stand-in answers");
        dials.plan_to(Locator::udp(silent), DialPlan::Unanswered);
        let began = sim.clock().now_us();
        engine
            .attach_face(&format!("udp/router.example:{}", SECOND_AT.port()))
            .expect("the face is dialled");
        sim.steps_with_time(&engine, 1, "the face beside to be up", || {
            engine.faces_up() == 2
        });
        let ms = (sim.clock().now_us() - began) / 1_000;
        assert!(up_ms.contains(&ms), "{first}: up after {ms} ms");
    }
}

/// A port that states no first wait is listened on once whatever the ports beside it wait, as
/// zenoh binds it: refused, it has no next try under a retry without end. The CONTROL waits. Turned
/// red by a retry the ports of a list share (`OpenPersistence::listen_next`).
#[cfg(feature = "link-times")]
#[test]
fn a_port_that_states_no_first_wait_is_listened_on_once() {
    use wz_session_core::link_life::PaceRule;
    use wz_session_core::link_settings::LinkSettings;

    let persistence = OpenPersistence {
        listen: OpenRetry::Endless,
        ..OpenPersistence::default()
    };
    let next = |endpoint: &str| {
        let mut stated = LinkSettings::default();
        stated.read_endpoint_config(endpoint);
        persistence.listen_next(PaceRule::PICO.of_endpoint(&stated), &mut None, 0)
    };
    let port = format!("udp/{STAND_IN_AT}");
    assert_eq!(next(&format!("{port}{NO_WAIT}")), None);
    assert_eq!(next(&port), Some(100_000), "CONTROL");
}

/// The open of a peer that tries an endpoint once and connects another behind it is held until that
/// try is over, and no longer for the other, which nobody answers: with the endpoint up once its
/// dial made the link, with none once it was refused, and at the dial's bound where nobody answers
/// it either. The CONTROL is a hold that waits for no try. Turned red by a hold that waits for no
/// row (`StartWindow::hold`), or by a try told over before its dial was answered, or never
/// (`AddedFaces::tried`).
#[cfg(feature = "open-plan")]
#[test]
fn an_open_is_held_until_the_endpoint_it_tries_once_was_tried() {
    use crate::start_window::StartWindow;
    use std::time::Duration;

    let held_ms = |met: DialPlan, once: Vec<usize>| {
        let sim = Sim::new(0x5eed_d1ab);
        let _once = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let dials = Dials::new();
        dials.plan_to(Locator::udp(SECOND_AT), met);
        let to = vec![
            format!("udp/{SECOND_AT}{NO_WAIT}"),
            format!("udp/{STAND_IN_AT}"),
        ];
        let engine = Lists::Peer
            .open(&sim, to, &dials)
            .expect("an open that waits for no link");
        let began = sim.clock().now_us();
        StartWindow::tried_once(once, Duration::from_secs(1))
            .hold(&engine)
            .expect("no bound of its phase");
        let held = (sim.clock().now_us() - began) / 1_000;
        (held, engine.endpoint_up(0))
    };
    assert_eq!(held_ms(DialPlan::MadeAfter(20), vec![0]), (20, true));
    assert_eq!(held_ms(DialPlan::RefusedAfter(20), vec![0]), (20, false));
    assert_eq!(held_ms(DialPlan::Unanswered, vec![0]), (50, false));
    assert_eq!(
        held_ms(DialPlan::Unanswered, Vec::new()),
        (0, false),
        "CONTROL"
    );
}

/// The open of a peer that tries an endpoint once fails once its connect phase is out of time with
/// that try under way, whether it connects another behind it or tries each once, and though it may
/// open with none of them. The CONTROLs open: the one whose endpoint was refused or reached before
/// that, one whose phase is longer than the try, and one whose phase has no bound. Turned red by a
/// hold that reads no bound of the phase, or that takes a try given up in time for one it cut off
/// (`StartWindow::hold`).
#[cfg(feature = "open-plan")]
#[test]
fn an_open_whose_connect_phase_is_out_of_time_with_a_try_under_way_fails() {
    use crate::open_plan::{dials_behind, tried_once_first, CoopBuild};
    use crate::start_window::{ConnectTimedOut, StartWindow};
    use wz_open_plan::open_plan::{dial_role, OpenPlan, StatedEndpoints};
    use wz_session_core::policy::Original;

    let mixed = [format!("{SECOND_AT}{NO_WAIT}"), STAND_IN_AT.to_string()];
    let once = [
        format!("{SECOND_AT}{NO_WAIT}"),
        format!("{STAND_IN_AT}{NO_WAIT}"),
    ];
    let held = |ends: &[String], timeout_ms: i64, met: DialPlan| {
        let to: Vec<String> = ends.iter().map(|at| format!("udp/{at}")).collect();
        let document = format!(
            r#"{{ mode: "peer", connect: {{ timeout_ms: {timeout_ms} }},
                  open: {{ return_conditions: {{ connect_scouted: false }} }},
                  scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }},
                  transport: {{ unicast: {{ open_timeout: 50 }} }} }}"#
        );
        let plan = OpenPlan::resolve::<CoopBuild>(
            dial_role::<CoopBuild>(Some("peer")),
            StatedEndpoints {
                connect: to.clone().into(),
                listen: Default::default(),
            },
            Some(&document),
            Original::ZenohC,
        )
        .expect("a document this engine reads");
        let plan = tried_once_first(plan);
        assert_eq!(plan.connect[..], to[..], "the one tried once is the first");
        assert!(dials_behind(&plan), "{document}: the open is the hold's");
        let sim = Sim::new(0x5eed_d1ae);
        let _first = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let _second = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        dials.plan_to(Locator::udp(SECOND_AT), met);
        let engine = Lists::Peer
            .open(&sim, to, &dials)
            .expect("an open that waits for no link");
        let began = sim.clock().now_us();
        let held = StartWindow::of(&plan).hold(&engine);
        ((sim.clock().now_us() - began) / 1_000, held)
    };
    for ends in [&mixed, &once] {
        let out_of_time = Err(ConnectTimedOut);
        assert_eq!(
            held(ends, 30, DialPlan::Unanswered),
            (30, out_of_time),
            "{ends:?}"
        );
        for (timeout_ms, met, over_ms) in [
            (30, DialPlan::RefusedAfter(20), 20),
            (30, DialPlan::MadeAfter(20), 20),
            (70, DialPlan::Unanswered, 50),
        ] {
            assert_eq!(
                held(ends, timeout_ms, met),
                (over_ms, Ok(())),
                "CONTROL: {timeout_ms} ms, {met:?}, {ends:?}"
            );
        }
    }
    // A list tried once under no bound is the engine's open to wait for.
    assert_eq!(held(&mixed, -1, DialPlan::Unanswered), (50, Ok(())));
}

/// An endpoint dialled beside the dial role's is tried once its face came up or went, and not while
/// it dials: the open that tries it is held until then. One the session has no place for holds no
/// open. Turned red by a face under way told as tried, or by an endpoint without a face told as not
/// tried (`AddedFaces::tried`).
#[cfg(feature = "open-plan")]
#[test]
fn an_endpoint_beside_the_dial_role_is_tried_once_its_face_is_settled() {
    for (met, up) in [
        (DialPlan::MadeAfter(20), true),
        (DialPlan::RefusedAfter(20), false),
    ] {
        let sim = Sim::new(0x5eed_d1ac);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let dials = Dials::new();
        dials.plan_to(Locator::udp(SECOND_AT), met);
        let to = vec![
            format!("udp/{STAND_IN_AT}"),
            format!("udp/{SECOND_AT}{NO_WAIT}"),
        ];
        let engine = Lists::Peer
            .open(&sim, to, &dials)
            .expect("an open that waits for no link");
        assert!(!engine.endpoint_tried(1), "{met:?}: no dial of it yet");
        sim.steps_with_time(&engine, 1, "the endpoint to be dialled", || {
            dials.count() == 1
        });
        assert!(engine.endpoint_tried(0), "{met:?}: the dial role's is up");
        assert!(!engine.endpoint_tried(1), "{met:?}: under way");
        let began = sim.clock().now_us();
        sim.steps_with_time(&engine, 1, "the endpoint to be tried", || {
            engine.endpoint_tried(1)
        });
        assert!(sim.clock().now_us() - began >= 15_000, "{met:?}: too soon");
        assert_eq!(engine.endpoint_up(1), up, "{met:?}");
        assert_eq!(dials.count(), 1, "{met:?}");
    }

    let sim = Sim::new(0x5eed_d1ad);
    let _first = sim.stand_in(CatchAll::None);
    let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
    let dials = Dials::new();
    let to = vec![
        format!("udp/{STAND_IN_AT}"),
        format!("udp/{SECOND_AT}{NO_WAIT}"),
    ];
    let engine = Lists::Peer
        .open_as(&sim, to, &dials, |config| CoopConfig {
            max_faces: 0,
            ..config
        })
        .expect("an open that waits for no link");
    sim.steps_with_time(&engine, 1, "the first link to be up", || {
        engine.endpoint_up(0)
    });
    assert!(engine.endpoint_tried(1), "no place for it");
    assert_eq!(engine.faces_up(), 1);
}
