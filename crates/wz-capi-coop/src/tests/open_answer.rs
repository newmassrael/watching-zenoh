// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When the answers an open waits for come: the connection's, before the dial returns or after, and
//! the peer's to each message of the handshake, inside the write that sent it or after. An open is
//! made whichever way they come, with none of its time spent. What the peer writes right behind its
//! last answer is left to the reads after the open, which hand out all of it.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use wz_capi_port::{
    FilterPlane, FilteredPut, FilteredWrite, ListenerAsk, SessionDrive, SubscriberSink, WireKey,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

#[cfg(feature = "udp-listen")]
use super::config_zid;
#[cfg(feature = "udp-listen")]
use super::sim::SESSION_HOST;
use super::sim::{answer_inside_the_write, each_seed, IpEngine, SetClock, Sim, StandIn};
use super::{client_config, CatchAll, Command, Stated};
#[cfg(feature = "udp-listen")]
use crate::CoopConfig;
use crate::{CoopLinks, EngineHold, OpenError, OpenUntil, Session};
#[cfg(feature = "udp-listen")]
use wz_session_core::WhatAmI;

/// Where the peer the session dials listens.
const PEER_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);

/// The node the peer is.
const PEER: u8 = 0xc5;

/// The seeds of the search over the moments at which a thread loses its processor.
const SEARCHED: u64 = 512;

/// How the answers of an open come.
#[derive(Clone, Copy, Debug)]
struct Answers {
    /// The connection is made after its dial returned.
    late: bool,
    /// The peer's answer to a write lies at the session's end as the write returns.
    inside: bool,
    /// The clock moves as the session reads it, and the rest of the world with it.
    moving: bool,
}

/// Open a session in the world of `seed` whose answers come as `answers` says: its link comes up
/// with none of the clock spent by a wait.
fn open_with(seed: u64, answers: Answers) {
    let sim = Sim::new(seed);
    let _peer = sim.tcp_stand_in(PEER_AT, PEER, CatchAll::None);
    sim.spend_idle_waits();
    sim.waits_block();
    if answers.late {
        sim.answer_dials_late();
    }
    if answers.inside {
        sim.beside_stream_writes(answer_inside_the_write);
    }
    let from_us = sim.clock().now_us();
    if answers.moving {
        sim.move_clock_as_read();
    }
    let engine = sim.open_ip(client_config().dial(vec![format!("tcp/{PEER_AT}")]));
    sim.stop_beside_stream_writes();
    let moved_us = sim.clock_moved_us();
    assert_eq!(engine.faces_up(), 1, "seed {seed:#x}, {answers:?}");
    assert_eq!(
        sim.clock().now_us() - from_us,
        moved_us,
        "seed {seed:#x}, {answers:?}: the open waited for its time"
    );
}

/// An open comes to its link in no time of the clock's whether its connection is made as the dial
/// returns or later, and whether each answer of the peer's comes after the write it answers or
/// inside it. Turned red by an answer that is left unread until a time of the session's comes.
#[test]
fn an_open_reads_each_answer_whenever_it_comes() {
    for late in [false, true] {
        for inside in [false, true] {
            each_seed(|seed| {
                open_with(
                    seed,
                    Answers {
                        late,
                        inside,
                        moving: false,
                    },
                );
            });
        }
    }
}

/// An open that waits over datagrams, one of whose handshake's four messages is lost, dials its peer
/// again a second after it over a link of its own, and is made: whichever of the four was lost, and
/// with no more than its one link up at the peer. A peer that runs one handshake of a taken link at a
/// time holds the second dial on its port until the first handshake's second is over, and takes it
/// in the step that ends that handshake. One that arrives twice is taken once: the open spends none
/// of its time, as with none lost, and dials once. CONTROL: with none lost the open spends none of
/// its time. Turned red by an open that waits for one answer all of its time (`UnicastLink::ask_in_turns`),
/// which ends unanswered, and by ports let go only as the next wait is made
/// (`Session::session_turn`), whose step answers that nothing is due with the peer in their book, and
/// by an end that refuses the Init it answered already (`drive::step_verdict`).
#[cfg(feature = "udp-listen")]
#[test]
fn an_open_over_datagrams_is_made_where_a_message_of_its_handshake_is_lost_or_comes_twice() {
    const HANDSHAKE: [&str; 4] = ["InitSyn", "InitAck", "OpenSyn", "OpenAck"];
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let dialler = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
    let stated = client_config();
    let (admitted, wait_ms) = (stated.accept_pending, u64::from(stated.idle_wait_ms));
    let one_of = || [Some(0), Some(1), Some(2), Some(3)].into_iter();
    let cells = [1, admitted].into_iter().flat_map(|pending| {
        let lost = one_of().map(move |at| (pending, at, None));
        let twice = one_of().map(move |at| (pending, None, at));
        [(pending, None, None)].into_iter().chain(lost).chain(twice)
    });
    for (pending, lost, twice) in cells {
        let named = |at: Option<usize>| at.map(|at| HANDSHAKE[at]);
        let (named, again) = (named(lost), named(twice));
        each_seed(|seed| {
            let cell =
                format!("seed {seed:#x}, {pending} at once, lost {named:?}, twice {again:?}");
            let sim = Sim::new(seed);
            let peer = sim.open_ip(
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        accept_pending: pending,
                        ..config
                    })
                    .listen(vec![format!("udp/{listener}")]),
            );
            // As its read task steps it: again at once while its step leaves it due now, which a
            // step that took a new link does, before the world is read for a rest.
            let read = peer.clone();
            let turned = sim.beside_stepping(
                &peer,
                Rc::new(move || {
                    for _ in 0..8 {
                        match read.step_reported(0) {
                            Ok(report) if report.next_due_ms == 0 => {}
                            _ => return,
                        }
                    }
                }),
            );
            sim.spend_idle_waits();
            sim.waits_block();
            if let Some(before) = lost {
                sim.lose_datagram(before);
            }
            if let Some(before) = twice {
                sim.double_datagram(before);
            }
            let from_us = sim.clock().now_us();
            let engine = sim.open_ip_on(
                dialler,
                client_config()
                    .with(|config| CoopConfig {
                        zid: config_zid(PEER),
                        ..config
                    })
                    .dial(vec![format!("udp/{listener}")]),
            );
            assert_eq!(engine.faces_up(), 1, "{cell}");
            let spent_ms = (sim.clock().now_us() - from_us) / 1_000;
            if lost.is_none() {
                assert_eq!(spent_ms, 0, "CONTROL: {cell}");
            }
            // The first handshake is under way at the peer where it answered the InitSyn, or could
            // have: it ends at the peer's first step past its second, one wait after it.
            let waits_ms = if pending == 1 && matches!(lost, Some(1 | 2)) {
                wait_ms
            } else {
                0
            };
            assert!(spent_ms <= 1_010 + waits_ms, "{cell}: {spent_ms} ms");
            drop(turned);
            sim.turns_to_rest();
            sim.reads_until(&peer, &cell, || peer.faces_up() == 1);
            SessionDrive::close(&*engine);
            SessionDrive::close(&*peer);
        });
    }
}

/// The same where the opening thread loses its processor at any read of the clock, the peer and the
/// network going on meanwhile. Turned red by a wait set up from what the thread read before an
/// answer came that does not ask for that answer again.
#[test]
fn an_open_reads_each_answer_wherever_its_thread_is_held_up() {
    for seed in 0..SEARCHED {
        for late in [false, true] {
            for inside in [false, true] {
                open_with(
                    seed,
                    Answers {
                        late,
                        inside,
                        moving: true,
                    },
                );
            }
        }
    }
}

/// The key of what the peer puts behind its last answer.
const TOLD: &str = "demo/open/told";

/// The payloads the peer puts, each its place in the order they are sent.
static PLACES: [u8; 40] = {
    let mut places = [0; 40];
    let mut at = 0;
    while at < places.len() {
        places[at] = at as u8;
        at += 1;
    }
    places
};

/// A session opened to a peer that, inside the write of the last message of the handshake, writes its
/// answer and then `said`, each command a batch of its own: they lie at the session's end together.
/// What the open came to is answered with it. `before` is run on the session before its links are
/// opened.
fn open_told(
    sim: &Sim,
    config: Stated,
    said: Vec<Command>,
    before: impl FnOnce(&IpEngine),
) -> (EngineHold<IpEngine>, Result<(), OpenError>) {
    open_told_over(sim, said, before, || {
        sim.assembled_ip(config.dial(vec![format!("tcp/{PEER_AT}")]))
    })
}

/// [`open_told`] of the session `assembled` makes, which dials the peer.
fn open_told_over<L: CoopLinks + 'static>(
    sim: &Sim,
    said: Vec<Command>,
    before: impl FnOnce(&Session<L, SetClock>),
    assembled: impl FnOnce() -> EngineHold<Session<L, SetClock>>,
) -> (EngineHold<Session<L, SetClock>>, Result<(), OpenError>) {
    tells_behind_its_answer(sim, said);
    let engine = assembled();
    before(&engine);
    let came = engine.open_links_until(OpenUntil::LinkUp);
    (engine, came)
}

/// The peer that says `said` behind its last answer ([`open_told`]), and answers every write of the
/// session's inside it from then on.
fn tells_behind_its_answer(sim: &Sim, said: Vec<Command>) -> Rc<StandIn> {
    let peer = Rc::new(sim.tcp_stand_in(PEER_AT, PEER, CatchAll::None));
    let told = peer.clone();
    sim.waits_block();
    let mut said = Some(said);
    sim.beside_stream_writes(move || {
        answer_inside_the_write();
        if peer.established() {
            for command in said.take().into_iter().flatten() {
                peer.send(command);
            }
            answer_inside_the_write();
        }
    });
    told
}

/// What a peer says that puts the first `puts` of [`PLACES`] on [`TOLD`].
fn putting(puts: usize) -> Vec<Command> {
    PLACES[..puts]
        .chunks(1)
        .map(|place| Command::Push(TOLD, place))
        .collect()
}

/// What a subscriber of `engine`'s on [`TOLD`] hears from now on, in the order it is handed.
fn heard_by<L: CoopLinks + 'static>(engine: &Session<L, SetClock>) -> Arc<Mutex<Vec<u8>>> {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            TOLD,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().extend(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// Assert that the first `puts` of [`PLACES`] lie unread in `engine` as its open returned, and that
/// its steps hand a subscriber all of them, in their order, whether it stood before the open
/// (`stood`) or stands since. How many steps that took.
fn steps_to_hear<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    stood: Option<Arc<Mutex<Vec<u8>>>>,
    puts: usize,
    case: &str,
) -> usize {
    assert!(engine.holds_input(), "{case}: held behind the answer");
    let heard = stood.unwrap_or_else(|| heard_by(engine));
    assert!(
        heard.lock().unwrap().is_empty(),
        "{case}: handed out by the open"
    );
    let mut steps = 0;
    while heard.lock().unwrap().len() < puts {
        steps += 1;
        assert!(steps <= 1_000, "{case}: not all of it came");
        assert_eq!(SessionDrive::step_once(engine, 0), Ok(()), "{case}");
    }
    assert_eq!(*heard.lock().unwrap(), PLACES[..puts], "{case}");
    steps
}

/// What a peer puts right behind its answer, taken off the stack with it, waits in the link for the
/// reads after the open, as zenoh-pico's session keeps it until its read task runs, and those hand out
/// all of it: to a subscriber declared since the open returned, and to one that stood before the
/// links were opened. The puts are one, a few, and more than a walk of the link takes, which take more
/// than one step (the CONTROL). Turned red by an open that reads on behind the answer it waited for
/// (`Session::read_until_open`), which hands them to a session nobody could subscribe on yet.
#[test]
fn an_open_leaves_what_its_peer_sent_behind_its_answer_to_the_reads_after_it() {
    for puts in [1, 2, 40] {
        for stands in [false, true] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let mut stood = None;
                let (engine, came) = open_told(&sim, client_config(), putting(puts), |engine| {
                    stood = stands.then(|| heard_by(engine));
                });
                let case = format!("seed {seed:#x}, {puts} puts, a subscriber stood {stands}");
                assert!(came.is_ok(), "{case}: {came:?}");
                let steps = steps_to_hear(&engine, stood, puts, &case);
                assert!(puts < 40 || steps > 1, "CONTROL: {case}: {steps} steps");
                SessionDrive::close(&*engine);
            });
        }
    }
}

/// The same over a sealed link whose stream took the peer's last answer and all it put behind it off
/// the connection in one read and gives them a record at a time, whatever the record holds of a
/// batch: no wait on the connection finds what is left, and the open spends no time on it. Turned red
/// by an open that reads on what such a stream holds (`Session::read_until_open`), and by a step that
/// looks for it on the connection alone (`StreamFlow::stream_holds_unread`).
#[cfg(any(
    feature = "app-transport",
    feature = "tls-mbedtls",
    feature = "tls-rustls"
))]
#[test]
fn an_open_leaves_what_its_sealed_stream_took_with_the_answer_to_the_reads_after_it() {
    for record in [7, 64, 2_048] {
        for puts in [2, 40] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                sim.spend_idle_waits();
                let from_us = sim.clock().now_us();
                let (engine, came) = open_told_over(
                    &sim,
                    putting(puts),
                    |_| {},
                    || {
                        let dials = client_config().dial(vec![format!("tcp/{PEER_AT}")]);
                        sim.assembled_sealed(dials, record)
                    },
                );
                let case = format!("seed {seed:#x}, record {record}, {puts} puts");
                assert!(came.is_ok(), "{case}: {came:?}");
                assert_eq!(sim.clock().now_us(), from_us, "{case}: the open waited");
                steps_to_hear(&engine, None, puts, &case);
                SessionDrive::close(&*engine);
            });
        }
    }
}

/// A peer that closes the link right behind its answer opened a session all the same, as
/// zenoh-pico's open returns with that answer: its Close is met by the first step after the open,
/// which ends a session that dials no lost link again and leaves one that does open with its link
/// lost. CONTROL: the Close lay in the link as the open returned. Turned red by an open that reads on
/// behind the answer it waited for (`Session::read_until_open`), and by a step that takes the loss of
/// a link dialled again for the session's end.
#[test]
fn an_open_leaves_a_close_behind_the_answer_to_the_first_step_after_it() {
    each_seed(|seed| {
        for redial_ms in [None, NonZeroU64::new(50)] {
            let case = format!("seed {seed:#x}, {redial_ms:?}");
            let sim = Sim::new(seed);
            let mut config = client_config();
            config.redial_ms = redial_ms;
            let (engine, came) = open_told(&sim, config, vec![Command::Close], |_| {});
            assert!(came.is_ok(), "{case}: {came:?}");
            assert_eq!(engine.faces_up(), 1, "{case}: the link stands");
            assert!(engine.holds_input(), "CONTROL: {case}");
            let _ = SessionDrive::step_once(&*engine, 0);
            assert_eq!(engine.faces_up(), 0, "{case}: the step met the Close");
            assert_eq!(
                SessionDrive::is_closed(&*engine),
                redial_ms.is_none(),
                "{case}"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// What a program puts right after its open on a key its peer subscribed to behind the answer, no
/// read having told the session of it yet: a put of no declared entity asks no filter and is sent, and
/// so is a publisher's, whose peer has not told all it holds, where zenoh-pico's is held back (the
/// cell `z_publisher_put 0 scene-untold-peer`). The filter matches once a read told of the subscriber and
/// not before. CONTROL: the subscriber lay in the link as the open
/// returned. Turned red by a put that waits for what its peers declared
/// (`Session::put_on_links`, `SessionTables::write_filter_row_answer`), and by a subscriber behind
/// the answer that the first step passes over.
#[test]
fn a_put_right_after_the_open_goes_and_so_does_a_publishers() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = tells_behind_its_answer(&sim, vec![Command::DeclareSubscriber(1, TOLD)]);
        let engine = sim.assembled_ip(client_config().dial(vec![format!("tcp/{PEER_AT}")]));
        engine
            .open_links_until(OpenUntil::LinkUp)
            .expect("the peer answers");
        assert!(engine.holds_input(), "CONTROL: seed {seed:#x}");
        let options = PublishOptions::put().with_locality(Locality::Remote);
        let pushes = || peer.seen(|seen| seen.pushes);

        let sent = engine.publish_on_wire_all(TOLD, &WireKey::literal(), b"x", &options);
        assert!(sent.is_ok(), "seed {seed:#x}: {sent:?}");
        assert_eq!(pushes(), 1, "seed {seed:#x}: a put asks no filter");

        let filter = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                TOLD,
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some(TOLD),
                    aggregate: false,
                }),
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        let sent = |what: &str| {
            let put = engine.publish_filtered(filter, b"x", FilteredWrite::Options(&options));
            assert!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                "seed {seed:#x}: {what}: {put:?}"
            );
        };
        assert!(engine.write_filter_active(filter), "seed {seed:#x}: untold");
        sent("the peer has not told all it holds");
        assert_eq!(pushes(), 2, "seed {seed:#x}");
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(!engine.write_filter_active(filter), "seed {seed:#x}: told");
        sent("the first step told of the subscriber");
        assert_eq!(pushes(), 3, "seed {seed:#x}");
        SessionDrive::close(&*engine);
    });
}
