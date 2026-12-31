// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session that answers Scouts, found by the engine's own scout: a peer that listens on loopback
//! answers its scouting group, heard on the loopback interface, and a survey asked by that
//! interface hears its Hello. Each session is stepped by its read task, as an ABI's session is.
//!
//! The system layer (`docs/deterministic-tests.md` section 4): the host's multicast on its
//! loopback interface is the subject, as the group tests that join on `127.0.0.1` have it. What
//! the session answered is read from what it counted; a deadline only names a stall ([`STALL`]).

use std::net::{IpAddr, UdpSocket};
use std::time::{Duration, Instant};

use wz_capi_port::{ScoutAsk, SessionDrive};
#[cfg(target_os = "linux")]
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
use wz_runtime_posix::host;
use wz_session_core::ext_admit::ScoutingExtRule;
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::scouting_host::SCOUT_INITIAL_PERIOD_MS;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, host_links, Engine, LOOPBACK};
use crate::scout::{survey, AskSockets, OfLocator};
use crate::scout_answer::ScoutAnswerCounts;
use crate::{CoopConfig, EngineHold, OpenError, ScoutAnswerAsk};

/// How long a wait for the session's answering may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The role bits of a Scout that asks for a peer, and one that asks for a router alone.
const ASKS_PEER: u8 = 0x02;
const ASKS_ROUTER: u8 = 0x01;

/// The zid the answering session is opened with, and the one the scout names.
const ANSWERING: u8 = 0xa7;
const SCOUTING: u8 = 0x5c;

/// A scouting group of its own for each test, on a port no other socket of the host holds now.
fn group() -> (IpAddr, u16) {
    let port = UdpSocket::bind("127.0.0.1:0")
        .and_then(|socket| socket.local_addr())
        .expect("the host lends a port")
        .port();
    (IpAddr::from([239, 255, 77, 30]), port)
}

/// The open of a peer that listens on loopback and answers the Scouts of `group` heard on
/// `interface`.
fn open_answering(group: (IpAddr, u16), interface: &str) -> Result<EngineHold<Engine>, OpenError> {
    open_answering_on(group, Some(interface))
}

/// [`open_answering`] on the interfaces the host's list gives where `interface` names none.
fn open_answering_on(
    (group, port): (IpAddr, u16),
    interface: Option<&str>,
) -> Result<EngineHold<Engine>, OpenError> {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(ANSWERING),
            scout_answer: Some(ScoutAnswerAsk {
                group,
                port,
                interface: interface.map(String::from),
                ttl: None,
            }),
            ..asks
        })
        .listen(vec![String::from("tcp/127.0.0.1:0")]);
    let policy = crate::engine::resolve_policy(&config);
    Engine::open_stated_under(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config,
        policy,
    )
}

/// A session whose read task is running, closed when it is let go of.
struct Stepped(EngineHold<Engine>);

impl Stepped {
    fn new(engine: EngineHold<Engine>) -> Self {
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        Self(engine)
    }

    fn counts(&self) -> ScoutAnswerCounts {
        self.0
            .scout_answers()
            .expect("a session asked to answer holds its answering")
    }
}

impl Drop for Stepped {
    fn drop(&mut self) {
        SessionDrive::close(&*self.0);
    }
}

/// What a survey of `group` asking for `what` by the loopback interface heard from the
/// answering session for `budget_ms`: its role and its locators, `None` when it heard nothing of
/// it. The survey ends at the first Hello of it.
fn heard(group: (IpAddr, u16), what: u8, budget_ms: u64) -> Option<(WhatAmI, Vec<String>)> {
    heard_on("127.0.0.1", group, what, budget_ms)
}

/// [`heard`], asked by `interface`.
fn heard_on(
    interface: &str,
    (group, port): (IpAddr, u16),
    what: u8,
    budget_ms: u64,
) -> Option<(WhatAmI, Vec<String>)> {
    let answering = config_zid(ANSWERING).expect("a zid");
    let ask = ScoutAsk {
        group,
        port,
        what,
        zid: Some(SessionZid::from([SCOUTING; 4])),
        budget_ms,
        on_group: false,
        rx_verdicts: false,
        chains: ScoutingExtRule::Refuse,
        wildcard: false,
        multicast_interfaces: false,
    };
    let sockets = AskSockets {
        interface: Some(interface),
        of_locator: OfLocator::NO,
        ttl: None,
        loopback: MulticastLoopback::On,
    };
    let mut buffer = vec![0u8; 65_507];
    let mut found = None;
    survey::<host::UdpSocket, _>(&host::Clock, ask, sockets, &mut buffer, |hello| {
        if hello.zid != answering {
            return true;
        }
        found = Some((hello.whatami, hello.locators.clone()));
        false
    });
    found
}

/// Wait until `done` holds of what the session counted.
fn until_counted(session: &Stepped, what: &str, done: impl Fn(ScoutAnswerCounts) -> bool) {
    let stalled = Instant::now() + STALL;
    while !done(session.counts()) {
        assert!(
            Instant::now() < stalled,
            "STALL: {what}: {:?}",
            session.counts()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A peer that answers is found by a scout that asks for a peer, which hears its role and the
/// port it listens on, and the session counts the Scout it answered. Turned red by a read that
/// waits on its links alone (`idle_wait_after` without the group) or a Hello that names the port
/// as it was asked for, `:0`.
#[test]
fn a_peer_that_answers_is_found_with_the_port_it_listens_on() {
    let group = group();
    let session = Stepped::new(open_answering(group, "127.0.0.1").expect("the peer opens"));
    let listening = crate::tests::listened(&session.0);
    assert_eq!(listening.len(), 1, "{listening:?}");
    assert!(!listening[0].ends_with(":0"), "{listening:?}");

    let (whatami, locators) = heard(group, ASKS_PEER, 5_000).expect("the scout hears the peer");
    assert_eq!(whatami, WhatAmI::Peer);
    assert_eq!(locators, listening);
    until_counted(&session, "the Scout counted as answered", |counts| {
        counts.answered >= 1
    });
    assert_eq!(session.counts().unsent, 0);
}

/// A survey that asks once: its budget ends within the first period, so its window sends one
/// Scout and reads for the rest of it.
const ASKS_ONCE_MS: u64 = SCOUT_INITIAL_PERIOD_MS;

/// The rounds of a Scout asked once that each must hear the peer.
const ROUNDS: usize = 5;

/// A client on the host's loopback that dials `endpoint`.
#[cfg(feature = "listen")]
fn open_dialling(endpoint: &str) -> EngineHold<Engine> {
    let config = client_config().dial(vec![String::from(endpoint)]);
    let policy = crate::engine::resolve_policy(&config);
    Engine::open_stated_under(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config,
        policy,
    )
    .expect("the client opens on the peer")
}

/// Each round of `ROUNDS` asks `group` once and must hear the peer `session` answers as, its
/// counts read into the message of a round that heard nothing: `what` names the rounds.
fn each_once_heard(session: &Stepped, group: (IpAddr, u16), what: &str) {
    for round in 0..ROUNDS {
        let before = session.counts();
        let heard = heard(group, ASKS_PEER, ASKS_ONCE_MS);
        assert!(
            heard.is_some(),
            "{what}, round {round}: a Scout asked once went unanswered: counts before {before:?}, \
             after {:?}",
            session.counts()
        );
    }
}

/// A Scout the session hears once is answered: a survey whose window sends one Scout hears the
/// peer, round after round, as a zenoh-pico scout that asks once finds it. The CONTROL is the
/// survey that asks again, which hears the peer whatever became of its first Scout. Turned red by an answering that reads
/// the group only where a wait it did not make found it ready, so a Scout queued meanwhile waits
/// for the next one to be read.
#[test]
fn a_scout_asked_once_is_answered_every_time() {
    let group = group();
    let session = Stepped::new(open_answering(group, "127.0.0.1").expect("the peer opens"));
    assert!(
        heard(group, ASKS_PEER, 5_000).is_some(),
        "CONTROL: a survey that asks again hears the peer: {:?}",
        session.counts()
    );
    each_once_heard(&session, group, "alone");
}

/// A Scout the session hears once is answered while a client's face is up on it, its link
/// stepped quiet by the read beside the group: the shape of a node a client both dialled and
/// scouts for. The CONTROL is the same peer before the client dials it. Turned red by a read
/// that serves the group only on a wait gathered anew, which a steady face's passes do not make.
#[cfg(feature = "listen")]
#[test]
fn a_scout_asked_once_is_answered_with_a_clients_face_up() {
    let group = group();
    let session = Stepped::new(open_answering(group, "127.0.0.1").expect("the peer opens"));
    each_once_heard(&session, group, "CONTROL: alone");
    let listening = crate::tests::listened(&session.0);
    let client = Stepped::new(open_dialling(&listening[0]));
    each_once_heard(&session, group, "with a client's face");
    drop(client);
}

/// The answering that begins owes the session's turn, so a reader that waited before it names the
/// group at its next wait and not the entries it kept (`SessionWaits::KEPT`): the open's own reads
/// run before the answering begins, and a read may wait as it does. The begin is made again once
/// the session is quiet, as no read is made between the open's and its own. CONTROL: a read of the
/// quiet session makes no turn. Turned red by a begin that only wakes the reader
/// (`Session::begin_answering` owing nothing of the ledger), whose kept entries leave the group
/// out for as long as nothing else moves.
#[cfg(all(feature = "threads", feature = "listen"))]
#[test]
fn a_begun_answering_owes_the_turn_that_puts_the_group_among_the_waits() {
    use std::sync::atomic::Ordering;

    let session = open_answering(group(), "127.0.0.1").expect("the peer opens");
    let turns = || session.takes.session_turns.load(Ordering::SeqCst);
    let stalled = Instant::now() + STALL;
    loop {
        let before = turns();
        SessionDrive::step_once(&*session, 10).expect("the session is open");
        if turns() == before {
            break;
        }
        assert!(Instant::now() < stalled, "CONTROL: a read makes no turn");
    }
    let before = turns();
    session.begin_answering();
    SessionDrive::step_once(&*session, 10).expect("the session is open");
    assert_eq!(turns(), before + 1, "the begun answering owes one turn");
    SessionDrive::close(&*session);
}

/// A Scout that asks for a router alone is not answered by a peer: it is read and counted as
/// ignored, and the scout hears nothing of the peer. Turned red by a responder that answers every
/// Scout whatever role it asks for.
#[test]
fn a_scout_for_another_role_is_read_and_not_answered() {
    let group = group();
    let session = Stepped::new(open_answering(group, "127.0.0.1").expect("the peer opens"));

    assert_eq!(heard(group, ASKS_ROUTER, 400), None);
    until_counted(&session, "the Scout counted as ignored", |counts| {
        counts.ignored >= 1
    });
    assert_eq!(session.counts().answered, 0);
}

/// A Scout sent to an address of the host on the group's port, and not to the group, is not the
/// group's and goes unanswered, as a socket bound to the group is never handed it; the session's
/// socket on Windows is bound to the wildcard and is handed it, and reads it past. The CONTROL is
/// the same survey asked of the group, which hears the peer. Turned red by an answering that reads
/// a socket bound to the wildcard without each datagram's destination.
#[test]
fn a_scout_sent_to_the_hosts_address_and_not_the_group_is_not_answered() {
    let group = group();
    let session = Stepped::new(open_answering(group, "127.0.0.1").expect("the peer opens"));
    let to_host = (IpAddr::from([127, 0, 0, 1]), group.1);
    assert_eq!(
        heard(to_host, ASKS_PEER, 400),
        None,
        "a Scout to the host's address was answered: {:?}",
        session.counts()
    );
    assert_eq!(session.counts().answered, 0, "{:?}", session.counts());
    assert!(
        heard(group, ASKS_PEER, 5_000).is_some(),
        "CONTROL: a survey of the group hears the peer: {:?}",
        session.counts()
    );
}

/// A peer is found on an IPv6 group of a link's own scope, on the interface its config names and,
/// where it names none, on the host's first; `wzbare0` holds an address of that scope alone. The
/// CONTROL is a group of a wider scope. Turned red by a group's socket bound without the zone of an
/// interface, whose open the host refuses, and by one given the zone of another than the named.
#[cfg(target_os = "linux")]
#[test]
fn a_peer_is_found_on_a_group_of_a_links_own_scope() {
    if enter_network(
        "scouting-interfaces",
        &libtest_name!(a_peer_is_found_on_a_group_of_a_links_own_scope),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (_, port) = group();
    for (scope, named, asked) in [
        (0xff05, Some("wzhost0"), "wzhost0"),
        (0xff02, Some("wzhost0"), "wzhost0"),
        (0xff02, Some("wzbare0"), "wzbare0"),
        (0xff02, None, "wzhost0"),
    ] {
        let group = (IpAddr::from([scope, 0, 0, 0, 0, 0, 0x77, 0x30]), port);
        let case = format!("{group:?} named {named:?}");
        let opened = open_answering_on(group, named);
        let session = Stepped::new(opened.unwrap_or_else(|e| panic!("{case}: {e:?}")));
        assert!(
            heard_on(asked, group, ASKS_PEER, 5_000).is_some(),
            "{case}: asked by {asked}: {:?}",
            session.counts()
        );
    }
}

/// A session asked to answer on an interface this host does not hold opens nothing: the group's
/// socket cannot leave by it. Turned red by an open that drops the refusal and opens a peer no
/// scout finds.
#[test]
fn a_group_the_host_cannot_answer_on_refuses_the_open() {
    // TEST-NET-1 (RFC 5737), held by no host.
    assert_eq!(
        open_answering(group(), "192.0.2.1").err(),
        Some(OpenError::ScoutAnswer)
    );
}

/// A session that was not asked to answer holds no answering. Turned red by an open that binds
/// the group whatever the config says.
#[test]
fn a_session_not_asked_to_answer_holds_no_answering() {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(ANSWERING),
            ..asks
        })
        .listen(vec![String::from("tcp/127.0.0.1:0")]);
    let policy = crate::engine::resolve_policy(&config);
    let engine = Engine::open_stated_under(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config,
        policy,
    )
    .expect("the peer opens");
    assert_eq!(engine.scout_answers(), None);
    SessionDrive::close(&*engine);
}
