// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When the answers an open waits for come: the connection's, before the dial returns or after, and
//! the peer's to each message of the handshake, inside the write that sent it or after. An open is
//! made whichever way they come, with none of its time spent. What the peer writes right behind its
//! last answer is the session's once the open returned.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::num::NonZeroU64;
use std::sync::atomic::Ordering;

use wz_capi_port::{FilterPlane, SessionDrive, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::face_read::WALKS_OF_A_BUFFER;
use wz_session_core::locality::Locality;

use super::sim::{answer_inside_the_write, each_seed, IpEngine, SetClock, Sim};
use super::{client_config, CatchAll, Command, Stated};
use crate::{CoopLinks, EngineHold, OpenError, OpenUntil, Session};

/// Where the peer the session dials listens.
const PEER_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);

/// The node the peer is.
const PEER: u8 = 0xc5;

/// The seeds of the search over the moments at which a thread loses its processor.
const SEARCHED: u64 = 512;

/// The seed of a world whose schedule moves nothing a test reads.
const SEEDED: u64 = 0x5eed_0be1;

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

/// The key of the last subscriber the peer declares.
const DECLARED: &str = "demo/open/last";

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
    let peer = sim.tcp_stand_in(PEER_AT, PEER, CatchAll::None);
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
    let engine = assembled();
    before(&engine);
    let came = engine.open_links_until(OpenUntil::LinkUp);
    (engine, came)
}

/// [`open_told`] of a peer that declares `subscribers` subscribers, the last on [`DECLARED`], which
/// the session holds as the open returned: a program's first call, made before any read of the
/// session's, finds it.
fn open_told_subscribers(
    sim: &Sim,
    subscribers: u32,
    before: impl FnOnce(&IpEngine),
) -> EngineHold<IpEngine> {
    let (engine, came) = open_told(sim, client_config(), declaring(subscribers), before);
    came.expect("the session opens");
    holds_the_declared(&engine);
    engine
}

/// What a peer says that declares `subscribers` subscribers, the last on [`DECLARED`].
fn declaring(subscribers: u32) -> Vec<Command> {
    (1..=subscribers)
        .map(|id| {
            let last = id == subscribers;
            Command::DeclareSubscriber(id, if last { DECLARED } else { "demo/open/one" })
        })
        .collect()
}

/// Assert that `engine` holds the peer's subscriber on [`DECLARED`] now, before any read of its own.
fn holds_the_declared<L: CoopLinks + 'static>(engine: &Session<L, SetClock>) {
    let filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            DECLARED,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(DECLARED),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    assert!(
        !engine.write_filter_active(filter),
        "the peer's subscriber is told as the open returned"
    );
}

/// How many reads of `engine` found input its link held, and so waited for none.
fn held_reads(engine: &IpEngine) -> usize {
    engine.takes.held_input_reads.load(Ordering::SeqCst)
}

/// What a peer declares right behind its answer, taken off the stack with it, is the session's once
/// the open returned, with no read of the session's after: a write filter declared then finds it. A
/// session whose reader is a thread the open starts would find it only once that thread ran. Turned
/// red by an open that returns with the link up and its input held (`Session::read_until_open`).
#[test]
fn an_open_reads_what_its_peer_declared_behind_its_answer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = open_told_subscribers(&sim, 1, |_| {});
        assert!(held_reads(&engine) >= 1, "CONTROL: it came with the answer");
        SessionDrive::close(&*engine);
    });
}

/// The same where the peer declared more than one walk of its link takes. Turned red by an open that
/// reads on once and no more.
#[test]
fn an_open_reads_all_its_peer_declared_behind_its_answer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = open_told_subscribers(&sim, 40, |_| {});
        assert!(held_reads(&engine) >= 2, "CONTROL: more than a walk takes");
        SessionDrive::close(&*engine);
    });
}

/// The same over a sealed link whose stream took the peer's last answer and all it declared off the
/// connection in one read and gives them a record at a time: no wait on the connection finds what
/// is left, and the open neither returns before it is read nor waits beside it, whatever the record
/// holds of a batch. CONTROL: a read found such input. Turned red by an open that reads on only what
/// the link's own buffer holds (`StreamFlow::stream_holds_unread`), that returns with it unread
/// (`Session::read_until_open`), or that waits the bound its read is given
/// (`Session::look_rows`), which spends the clock.
#[cfg(any(
    feature = "app-transport",
    feature = "tls-mbedtls",
    feature = "tls-rustls"
))]
#[test]
fn an_open_reads_what_its_sealed_stream_took_with_the_peers_answer() {
    for record in [7, 64, 2_048] {
        for subscribers in [1, 40] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                sim.spend_idle_waits();
                let from_us = sim.clock().now_us();
                let (engine, came) = open_told_over(
                    &sim,
                    declaring(subscribers),
                    |_| {},
                    || {
                        let dials = client_config().dial(vec![format!("tcp/{PEER_AT}")]);
                        sim.assembled_sealed(dials, record)
                    },
                );
                let case = format!("seed {seed:#x}, record {record}, {subscribers} declared");
                assert!(came.is_ok(), "{case}: {came:?}");
                assert_eq!(sim.clock().now_us(), from_us, "{case}: the open waited");
                assert!(
                    engine.takes.held_input_reads.load(Ordering::SeqCst) >= 1,
                    "CONTROL: {case}"
                );
                holds_the_declared(&engine);
                SessionDrive::close(&*engine);
            });
        }
    }
}

/// An open whose link holds input however much it read of it returns all the same, after the walks a
/// whole buffer takes. Turned red, as an open that never returns, by a read of the held input with no
/// bound (`walks` in `Session::read_until_open`).
#[test]
fn an_open_returns_from_a_peer_that_keeps_sending() {
    let sim = Sim::new(SEEDED);
    let engine = open_told_subscribers(&sim, 1, |engine| {
        engine.takes.input_held.store(true, Ordering::SeqCst);
    });
    assert!(
        held_reads(&engine) >= WALKS_OF_A_BUFFER,
        "CONTROL: each found input held"
    );
    engine.takes.input_held.store(false, Ordering::SeqCst);
    SessionDrive::close(&*engine);
}

/// A session that dials no lost link again and whose peer closed it right behind its answer is none
/// to open. One that dials again is open, its link lost as at any later moment. CONTROL: the open of
/// a peer that says nothing more comes to its session. Turned red by an open that returns with the
/// Close held unread (`Session::read_until_open`), that passes over the end a read of held input came
/// to, or that takes the loss of a link dialled again for the session's end.
#[test]
fn an_open_whose_peer_closes_behind_its_answer_fails_where_none_dials_again() {
    each_seed(|seed| {
        for (said, redial_ms, opens) in [
            (vec![Command::Close], None, false),
            (vec![Command::Close], NonZeroU64::new(50), true),
            (Vec::new(), None, true),
        ] {
            let sim = Sim::new(seed);
            let closes = !said.is_empty();
            let mut config = client_config();
            config.redial_ms = redial_ms;
            let (engine, came) = open_told(&sim, config, said, |_| {});
            assert_eq!(
                came.is_ok(),
                opens,
                "seed {seed:#x}, {redial_ms:?}: {came:?}"
            );
            assert!(
                !closes || held_reads(&engine) >= 1,
                "CONTROL: the Close came with the answer"
            );
            SessionDrive::close(&*engine);
        }
    });
}
