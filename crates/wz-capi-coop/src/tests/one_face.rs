// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session holds one face for each remote zid. A peer that listens and dials is told of the
//! same node by two links, whichever of them it dialled or took off its port, and the session
//! keeps one: the first up when both links went the same way, and when they went opposite ways
//! (two nodes that dialled each other at once) the one the node with the lower zid dialled, which
//! both ends read the same, so neither closes the link the other kept. The sessions are the engine
//! against itself in the simulated world (`tests::sim`), each handed to the world and stepped by
//! its turns, under each seed of its list: the seed draws the order the turns step the sessions
//! in. Each session runs under its `link-admission` policy on, which upstream leaves off; a build
//! whose domain holds no such value runs none of them.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

#[cfg(all(wz_leaders, feature = "model"))]
use wz_capi_port::SessionDrive;
use wz_capi_port::{Refusal, SubscriberSink, WireKey};
use wz_host_sync::Mutex;
use wz_runtime_coop::ClockSource;
use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
use wz_session_core::locality::Locality;
use wz_session_core::policy::{LinkRefusal, SessionPolicy};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::listen::{host, world_listener_under};
use super::sim::{each_seed, HandedSession, IpEngine, Sim, StandIn, SESSION_HOST};
use super::{admitting, client_config, config_zid, CatchAll};

/// How long both sessions are watched to keep their one face, on the session's clock.
const KEPT_US: u64 = 300_000;

/// A session of the world listening on the host `at` under `policy`, tuned by `tune`, handed to
/// the world, and the endpoint it is bound to.
fn listening_on(
    sim: &Sim,
    at: IpAddr,
    policy: SessionPolicy,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> (HandedSession, String) {
    let (engine, endpoint) = world_listener_under(sim, at, tune, |_| policy);
    (sim.hand(engine), endpoint)
}

/// A client of the world on the host `10.0.0.{last}`, the node `id`, that dials `endpoint`
/// under `policy`.
fn client(sim: &Sim, endpoint: &str, last: u8, id: u8, policy: SessionPolicy) -> HandedSession {
    sim.open_handed_under(
        host(last),
        client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(id),
                ..asks
            })
            .dial(vec![endpoint.to_owned()]),
        policy,
    )
}

/// A subscriber on `demo/one/**` of `session`, and what it has heard.
fn hearing(session: &IpEngine) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = heard.clone();
    session
        .declare_entity_on_wire(
            "demo/one/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// `from` puts `text` on `demo/one/x`, and the world is turned until `into` hears it.
fn puts_and_is_heard(
    sim: &Sim,
    from: &IpEngine,
    into: &Arc<Mutex<Vec<Vec<u8>>>>,
    text: &'static [u8],
    what: &str,
) {
    from.publish_on_wire_all(
        "demo/one/x",
        &WireKey::literal(),
        text,
        &PublishOptions::put().with_locality(Locality::Remote),
    )
    .expect("a put the link carries");
    sim.turns_until(what, || into.lock().iter().any(|got| got == text));
}

/// How many faces `session` has been told came up and went down since this call. A build without
/// the connectivity plane tells no face: it refuses the watch by that cause, and `None` is
/// answered.
fn counting_faces(session: &IpEngine) -> Option<Arc<Mutex<(usize, usize)>>> {
    let counts = Arc::new(Mutex::new((0usize, 0usize)));
    let into = counts.clone();
    let watched = wz_capi_port::SessionApi::watch_faces(
        session,
        FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
            let mut counts = into.lock();
            // A link that joined a face, or left it, is no face that came or went.
            if kind.of_face() {
                if kind.is_arrival() {
                    counts.0 += 1;
                } else {
                    counts.1 += 1;
                }
            }
        })),
    );
    if cfg!(feature = "connectivity") {
        watched.expect("an open session watches its faces");
        Some(counts)
    } else {
        assert_eq!(
            watched,
            Err(Refusal::NotBuilt),
            "a build without the connectivity plane refuses the watch"
        );
        None
    }
}

/// Both sessions hold exactly one face, and go on holding it while the world rests and the clock
/// moves [`KEPT_US`]: a pair that closed both links reads zero, and one that closed them late
/// reads one first and zero after.
fn settle_on_one_face(sim: &Sim, a: &IpEngine, b: &IpEngine) {
    sim.turns_until("each session to hold a face", || {
        a.faces_up() == 1 && b.faces_up() == 1
    });
    sim.turns_to_rest();
    let since = sim.clock().now_us();
    sim.turns_with_time(10, "the clock to move on", || {
        sim.clock().now_us() - since >= KEPT_US
    });
    assert_eq!(
        a.faces_up(),
        1,
        "the first session holds one face and keeps it"
    );
    assert_eq!(
        b.faces_up(),
        1,
        "the second session holds one face and keeps it"
    );
}

/// The two ends of the link the session on `host` dialled to `endpoint` last: the end it dialled,
/// and the end the node there takes off its port.
fn ends_of_the_dial(sim: &Sim, host: IpAddr, endpoint: &str) -> (SocketAddr, SocketAddr) {
    let port = port_of(endpoint);
    let dialled = sim
        .dialled_from(host, port)
        .expect("the node dialled the port");
    (dialled, port)
}

/// Carry the handshakes of two links, dialled at once by two nodes to each other, so that at each
/// node the link it took off its port completes before the link it dialled. `links` are the two
/// ends of each link (`ends_of_the_dial`), neither node stepped since its dial. One message of
/// each handshake is in flight at a time and the world rests between them, so both nodes answer
/// the OpenSyn of the link they took before either reads the OpenAck of the link it dialled,
/// whichever node the turns step first.
fn complete_the_taken_links_first(sim: &Sim, links: [(SocketAddr, SocketAddr); 2]) {
    let [(first_dialled, second_took), (second_dialled, first_took)] = links;
    let (dialled, taken) = ([first_dialled, second_dialled], [first_took, second_took]);
    let only_carry_to = |reading: [SocketAddr; 2], waiting: [SocketAddr; 2]| {
        waiting.iter().for_each(|&end| sim.hold_input_at(end));
        reading.iter().for_each(|&end| sim.carry_input_at(end));
        sim.turns_to_rest();
    };
    // The InitSyns, then the InitAcks, then the OpenSyns; the OpenAcks once both ends carry.
    only_carry_to(taken, dialled);
    only_carry_to(dialled, taken);
    only_carry_to(taken, dialled);
    dialled.iter().for_each(|&end| sim.carry_input_at(end));
}

/// Two nodes that dial each other at the same moment keep one link between them, whichever of the
/// two has the lower zid, and the link carries what each puts. Both dials are begun before either
/// node is stepped again. The links complete as the turns the seed draws step the two nodes, and
/// then in the order in which the two nodes see different links first
/// (`complete_the_taken_links_first`); the lower zid is the first node's and then the second's.
/// Turned red by an admission that refuses no second link in its handshake: in the second order
/// each node holds the link it took and ends the one it dialled, which leaves the pair none. In
/// the first order the turns bring the same link up first at both nodes, and each node's rule for
/// two links that are up then keeps one, whatever the admission answered.
#[test]
fn two_nodes_that_dial_each_other_at_once_keep_one_link() {
    let policy = admitting();
    each_seed(|seed| {
        for (first_low, taken_first) in [(true, false), (false, false), (true, true), (false, true)]
        {
            let (low, high) = (0x10, 0xa0);
            let (first_id, second_id) = if first_low { (low, high) } else { (high, low) };
            let sim = Sim::new(seed);
            let (first, first_at) = listening_on(&sim, host(3), policy, |config| {
                config.asks.zid = config_zid(first_id)
            });
            let (second, second_at) = listening_on(&sim, host(4), policy, |config| {
                config.asks.zid = config_zid(second_id)
            });
            let first_heard = hearing(&first);
            let second_heard = hearing(&second);
            let first_faces = counting_faces(&first);
            let second_faces = counting_faces(&second);

            first.attach_face(&second_at).expect("the first node dials");
            second
                .attach_face(&first_at)
                .expect("the second node dials");
            if taken_first {
                complete_the_taken_links_first(
                    &sim,
                    [
                        ends_of_the_dial(&sim, host(3), &second_at),
                        ends_of_the_dial(&sim, host(4), &first_at),
                    ],
                );
            }

            settle_on_one_face(&sim, &first, &second);
            // The loser was refused in its handshake, so neither node saw a face come up and go
            // down: a link that is decided after it is up reads (1, 1) at the end that admitted it
            // first. Told only by a build with the connectivity plane.
            if let (Some(first_faces), Some(second_faces)) = (&first_faces, &second_faces) {
                assert_eq!(
                    *first_faces.lock(),
                    (1, 0),
                    "first low {first_low}, taken first {taken_first}: the first node's faces (up, down)"
                );
                assert_eq!(
                    *second_faces.lock(),
                    (1, 0),
                    "first low {first_low}, taken first {taken_first}: the second node's faces (up, down)"
                );
            }
            puts_and_is_heard(
                &sim,
                &first,
                &second_heard,
                b"to-second",
                "the second node to hear the first",
            );
            puts_and_is_heard(
                &sim,
                &second,
                &first_heard,
                b"to-first",
                "the first node to hear the second",
            );
        }
    });
}

/// How long the session gives the link it dialled, in the tests of a crossing with a peer that
/// does not know the rule.
const OWN_DIAL_MS: u64 = 500;

/// How long it gives a link it took off its port, in the same tests but the one whose peer is let
/// wait for longer.
const TAKEN_MS: u64 = 5_000;

/// A session and a peer that dial each other at once, the peer keeping each link as upstream's node
/// does: it answers the session's OpenSyn though it dialled the session itself. The session has the
/// higher zid, so the rule keeps the peer's dial. Both handshakes stand past their OpenSyn.
struct Crossed {
    session: HandedSession,
    faces: Option<Arc<Mutex<(usize, usize)>>>,
    /// The peer at the end of the link the session dialled, which has not read the session's
    /// OpenSyn yet, and that link's end at the session, whose input is held.
    accepting: StandIn,
    dialled_at: SocketAddr,
    /// The peer at the end of the link it dialled itself, whose OpenSyn the session has read, and
    /// that link's end at the peer.
    dialling: StandIn,
    peer_dialled_at: SocketAddr,
}

/// [`Crossed`], the session under `policy` giving a link it takes off its port `taken_ms`, and
/// answering the peer's OpenSyn with nothing: the world rests with neither end of either link up.
fn crossed_with_a_peer_that_keeps_both(sim: &Sim, policy: SessionPolicy, taken_ms: u64) -> Crossed {
    const PEER: u8 = 0x10;
    let (session, endpoint) = listening_on(sim, host(3), policy, |config| {
        config.asks.zid = config_zid(0xa0);
        config.open_timeout_ms = OWN_DIAL_MS;
        config.timeouts.accepting_inactivity_ms = taken_ms;
    });
    let faces = counting_faces(&session);
    let port = SocketAddr::new(host(4), 7447);
    let accepting = sim.tcp_stand_in_announcing(port, PEER, WhatAmI::Peer, CatchAll::None);
    session
        .attach_face(&format!("tcp/{port}"))
        .expect("the session dials the peer");
    let dialled_at = sim
        .dialled_from(host(3), port)
        .expect("the session dialled the port");
    // The session's OpenSyn leaves and the peer has not read it.
    sim.hold_input_at(dialled_at);
    sim.turns_to_rest();
    accepting.freeze();
    sim.carry_input_at(dialled_at);
    sim.turns_to_rest();
    sim.hold_input_at(dialled_at);

    let listening = port_of(&endpoint);
    let dialling = sim.tcp_stand_in_dialling(host(4), listening, PEER, WhatAmI::Peer);
    let peer_dialled_at = sim
        .dialled_from(host(4), listening)
        .expect("the peer dialled the session");
    sim.turns_to_rest();
    assert!(
        !dialling.established() && !dialling.ended(),
        "the peer's link is neither let in nor refused while the session's own dial is open"
    );
    assert_eq!(session.faces_up(), 0, "neither link is up");
    Crossed {
        session,
        faces,
        accepting,
        dialled_at,
        dialling,
        peer_dialled_at,
    }
}

impl Crossed {
    /// The peer reads the session's OpenSyn and answers it, and the session reads the answer.
    fn the_peer_takes_the_sessions_dial(&self, sim: &Sim) {
        self.accepting.thaw();
        sim.carry_input_at(self.dialled_at);
        sim.turns_until("the peer to take the session's dial", || {
            self.accepting.established()
        });
        sim.turns_to_rest();
    }

    /// The session holds one face, over `kept`, and the peer had no other link up: it goes on so
    /// for [`KEPT_US`].
    fn keeps_one_face(&self, sim: &Sim, kept: &StandIn, let_go: &StandIn, what: &str) {
        let since = sim.clock().now_us();
        sim.turns_with_time(10, "the clock to move on", || {
            sim.clock().now_us() - since >= KEPT_US
        });
        assert_eq!(self.session.faces_up(), 1, "{what}: one face");
        assert!(kept.established() && !kept.ended(), "{what}: the link kept");
        assert!(!let_go.established(), "{what}: the link let go of");
        if let Some(faces) = &self.faces {
            assert_eq!(
                *faces.lock(),
                (1, 0),
                "{what}: the faces that came up and went down"
            );
        }
    }
}

/// The port the stream endpoint `endpoint` names.
fn port_of(endpoint: &str) -> SocketAddr {
    endpoint
        .strip_prefix("tcp/")
        .expect("a stream endpoint")
        .parse()
        .expect("a bound address")
}

/// A peer that keeps each link takes the session's dial while the session holds the peer's own
/// back: the session keeps the link the peer has up, and refuses the other before any OpenAck, as
/// its `link-refusal` says, with a Close or the stream's end alone. Turned red by an admission that lets the peer's link in and closes its own dial at the
/// OpenAck: the peer reads a Close on a link it had up, which upstream's node ends the session
/// with.
#[test]
fn a_dial_the_peer_took_is_kept_and_the_peers_own_link_refused() {
    each_seed(|seed| {
        for (refusal, closes) in [
            (LinkRefusal::CloseWithReason, true),
            (LinkRefusal::Fin, false),
        ] {
            let sim = Sim::new(seed);
            let mut policy = admitting();
            policy
                .select_link_refusal(refusal)
                .expect("a build that selects policies holds every value of link-refusal");
            let crossed = crossed_with_a_peer_that_keeps_both(&sim, policy, TAKEN_MS);
            crossed.the_peer_takes_the_sessions_dial(&sim);
            assert_eq!(
                (crossed.dialling.ended(), crossed.dialling.read_a_close()),
                (true, closes),
                "seed {seed:#x}, {refusal:?}: the peer's link ended, and whether by a Close"
            );
            crossed.keeps_one_face(&sim, &crossed.accepting, &crossed.dialling, "taken");
        }
    });
}

/// The session's dial ends with no answer to its OpenSyn, its stream closed by the peer or its time
/// run out: the peer's link is let in then, and not before. Turned red by a wait that one of the
/// two ends does not answer.
#[test]
fn a_dial_that_ends_unanswered_lets_the_peers_link_in() {
    each_seed(|seed| {
        for closed in [true, false] {
            let sim = Sim::new(seed);
            let crossed = crossed_with_a_peer_that_keeps_both(&sim, admitting(), TAKEN_MS);
            let since = sim.clock().now_us();
            if closed {
                sim.end_stream_at(crossed.dialled_at);
                sim.carry_input_at(crossed.dialled_at);
                sim.turns_until("the peer's link let in", || crossed.dialling.established());
            } else {
                sim.turns_with_time(10, "the peer's link let in", || {
                    crossed.dialling.established()
                });
                let waited_us = sim.clock().now_us() - since;
                assert!(
                    waited_us + 20_000 >= OWN_DIAL_MS * 1_000 && waited_us < TAKEN_MS * 1_000,
                    "seed {seed:#x}: let in at the dial's own deadline, not {waited_us} us"
                );
            }
            sim.turns_until("the face up", || crossed.session.faces_up() == 1);
            crossed.keeps_one_face(
                &sim,
                &crossed.dialling,
                &crossed.accepting,
                if closed { "closed" } else { "out of time" },
            );
        }
    });
}

/// The dial's end is read by one thread of the program's beside a step of another, which may be
/// turning the link that waits for it: the peer's link is let in whichever thread meets which. Its
/// place in the admission is the thread's that turns its face, so the one that read the dial's end
/// asks nothing of it. Turned red by an end that reads the waiting link's lease itself
/// (`SessionLinkActions::ask_admission_again`), which the lockset check of a debug build fails, or
/// by an ask a step in flight loses.
#[cfg(all(wz_leaders, feature = "model"))]
#[test]
fn a_dials_end_read_on_one_thread_lets_in_the_link_another_turns() {
    use wz_session_core::policy::ConcurrentReads;

    super::sim::every_schedule(|sim| {
        let mut policy = admitting();
        policy
            .select_concurrent_reads(ConcurrentReads::On)
            .expect("a build that reads from several threads admits it on");
        let crossed = crossed_with_a_peer_that_keeps_both(sim, policy, TAKEN_MS);
        sim.end_stream_at(crossed.dialled_at);
        sim.carry_input_at(crossed.dialled_at);
        let engine: &IpEngine = &crossed.session;
        wz_host_sync::model::scope(|threads| {
            for _ in 0..2 {
                threads.spawn(|| {
                    let _ = SessionDrive::step_once(engine, 0);
                });
            }
        });
        sim.turns_until("the peer's link let in", || crossed.dialling.established());
    });
}

/// The link that waits ends first, given up by the peer or by the session's time for a link it took
/// off its port, which runs while it waits: it is let in nowhere, and the session's own dial goes on
/// to its end alone. Turned red by a wait that holds the time of the link that waits, or by an
/// answer that reaches a link that ended.
#[test]
fn a_link_that_ends_while_it_waits_leaves_the_sessions_dial_alone() {
    /// Under the time of the session's own dial.
    const SHORT_MS: u64 = 200;
    each_seed(|seed| {
        for given_up in [true, false] {
            let sim = Sim::new(seed);
            let taken_ms = if given_up { TAKEN_MS } else { SHORT_MS };
            let crossed = crossed_with_a_peer_that_keeps_both(&sim, admitting(), taken_ms);
            let since = sim.clock().now_us();
            if given_up {
                sim.end_stream_at(crossed.peer_dialled_at);
                sim.turns_until("the peer's link ended", || crossed.dialling.ended());
            } else {
                sim.turns_with_time(10, "the peer's link ended", || crossed.dialling.ended());
                let waited_us = sim.clock().now_us() - since;
                assert!(
                    waited_us < OWN_DIAL_MS * 1_000,
                    "seed {seed:#x}: ended at its own deadline, not {waited_us} us"
                );
            }
            sim.turns_to_rest();
            assert_eq!(crossed.session.faces_up(), 0);
            crossed.the_peer_takes_the_sessions_dial(&sim);
            crossed.keeps_one_face(
                &sim,
                &crossed.accepting,
                &crossed.dialling,
                if given_up { "given up" } else { "out of time" },
            );
        }
    });
}

/// How long a node gives a link it dials to complete its handshake, in the test below.
const DIAL_DEADLINE_MS: u64 = 5_000;

/// Two nodes that each take one handshake off their ports at a time (`accept_pending` 1) and dial
/// each other at once come up long before the dials' deadline: a node's own dial in its handshake
/// holds no port, so each takes the other's link and answers its InitSyn, as zenoh-pico's accept
/// task stops only for the link it took. Both dials are begun before either node is stepped, and
/// the seed draws the order the turns step them in, so under some seeds each node's dial is in its
/// handshake before it looks at its port. Turned red by a census that counts a dialled handshake
/// (`UnicastLink::counts_as_handshake`): each node holds its port for its own dial, neither
/// InitSyn is read, and both links end at the deadline with no face up.
#[test]
fn two_nodes_of_one_handshake_each_that_dial_each_other_come_up_before_the_dials_deadline() {
    let policy = admitting();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let one_handshake = |id| {
            move |config: &mut crate::tests::Stated| {
                config.asks.zid = config_zid(id);
                config.accept_pending = 1;
                config.open_timeout_ms = DIAL_DEADLINE_MS;
            }
        };
        let (first, first_at) = listening_on(&sim, host(3), policy, one_handshake(0x10));
        let (second, second_at) = listening_on(&sim, host(4), policy, one_handshake(0xa0));

        first.attach_face(&second_at).expect("the first node dials");
        second
            .attach_face(&first_at)
            .expect("the second node dials");

        let since = sim.clock().now_us();
        let deadline_us = DIAL_DEADLINE_MS * 1_000;
        let both_up = || first.faces_up() == 1 && second.faces_up() == 1;
        sim.turns_with_time(10, "a face up at each node, or the dials' deadline", || {
            both_up() || sim.clock().now_us() - since >= deadline_us
        });
        let waited_us = sim.clock().now_us() - since;
        assert!(
            both_up(),
            "seed {seed:#x}: faces up (first, second) = ({}, {}) after {waited_us} us",
            first.faces_up(),
            second.faces_up()
        );
        assert!(
            waited_us < deadline_us,
            "seed {seed:#x}: the pair came up at the dials' deadline ({waited_us} us)"
        );
    });
}

/// A node dialled twice by one peer, and holds the first: the second link goes (it is the same
/// node), so each end holds one face. The control is the session before the second dial, which is
/// already the one face each.
#[test]
fn a_second_dial_to_a_node_the_session_holds_is_refused() {
    let policy = admitting();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listening_on(&sim, SESSION_HOST, policy, |_| {});
        let dialler = client(&sim, &endpoint, 3, 0xc1, policy);
        sim.turns_until("the first link", || {
            listener.faces_up() == 1 && dialler.faces_up() == 1
        });

        dialler
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        settle_on_one_face(&sim, &listener, &dialler);

        let heard = hearing(&listener);
        puts_and_is_heard(
            &sim,
            &dialler,
            &heard,
            b"over-the-one",
            "the listener to hear the dialler",
        );
    });
}

/// A node that listens and dials the node that has dialled it already stands by (its dial role's
/// face is held, not dialled again at every redial) and reaches the node again when the face that
/// held it is lost. The lower zid is the other node's, so the link the other dialled is the one
/// kept at both ends: this node's dial role loses to a link that arrived first. The redial waits
/// on the session's clock, moved 10 ms a turn.
#[test]
fn the_dial_role_stands_by_for_a_held_node_and_dials_again_when_it_is_lost() {
    let policy = admitting();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // The port the lower node listens on is fixed so that a node can come back to it.
        let low_at = format!("tcp/{}", SocketAddr::new(host(3), 7447));
        let (low, _) = listening_on(&sim, host(3), policy, |config| {
            config.asks.zid = config_zid(0x11);
            config.set_listen(vec![low_at.clone()]);
        });
        let (high, high_at) = listening_on(&sim, host(4), policy, |config| {
            config.asks.zid = config_zid(0x99);
            config.set_dial(vec![low_at.clone()]);
            config.redial_ms = core::num::NonZeroU64::new(50);
        });
        // The low node dials the high one as well: the two dials cross, and the one the low node
        // made is kept at both ends.
        low.attach_face(&high_at).expect("the low node dials");
        settle_on_one_face(&sim, &low, &high);

        // The low node goes, and with it the face that held it: the high node's dial role is
        // dialled again, and finds the node when it is back.
        drop(low);
        sim.turns_until("the high node to lose its face", || high.faces_up() == 0);
        let (back, _) = listening_on(&sim, host(3), policy, |config| {
            config.asks.zid = config_zid(0x11);
            config.set_listen(vec![low_at.clone()]);
        });
        sim.turns_with_time(10, "the high node to dial the node that came back", || {
            high.faces_up() == 1 && back.faces_up() == 1
        });
        let heard = hearing(&back);
        puts_and_is_heard(
            &sim,
            &high,
            &heard,
            b"after-the-return",
            "the returned node to hear it",
        );
    });
}

/// A node that comes back listening and dialling the node whose dial role redials it opens,
/// though that redial lands on its port during its open and the link it made is the one kept:
/// the zid of the node that comes back is the higher, so the link the other node dialled is kept
/// at both ends, and the returning node's own dial role stands by for a node another face holds.
/// Its open returns at that, as at a link up. The redial is due as the open begins, so the world's
/// turns within the open make it. Turned red by an open that reads its dial role standing by as no
/// reason to return (`LinkPhase::Held` left out of `Session::look`'s `settled`): the open reads
/// on, and the world it waits on never moves.
#[test]
fn a_node_that_comes_back_opens_while_the_node_it_dials_redials_it() {
    let policy = admitting();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // The port the returning node listens on is fixed, so the other node's redial reaches it.
        let back_at = format!("tcp/{}", SocketAddr::new(host(3), 7447));
        let (gone, _) = listening_on(&sim, host(3), policy, |config| {
            config.asks.zid = config_zid(0x55);
            config.set_listen(vec![back_at.clone()]);
        });
        let (stays, stays_at) = listening_on(&sim, host(4), policy, |config| {
            config.asks.zid = config_zid(0x99);
            config.set_dial(vec![back_at.clone()]);
            config.redial_ms = core::num::NonZeroU64::new(50);
        });
        sim.turns_until("the first link", || {
            gone.faces_up() == 1 && stays.faces_up() == 1
        });

        drop(gone);
        sim.turns_until("the staying node to lose its face", || {
            stays.faces_up() == 0
        });
        sim.advance_ms(100);
        let (back, _) = listening_on(&sim, host(3), policy, |config| {
            config.asks.zid = config_zid(0xc1);
            config.set_listen(vec![back_at.clone()]);
            config.set_dial(vec![stays_at.clone()]);
        });
        settle_on_one_face(&sim, &stays, &back);
        let heard = hearing(&stays);
        puts_and_is_heard(
            &sim,
            &back,
            &heard,
            b"from-the-return",
            "the staying node to hear the returned one",
        );
    });
}
