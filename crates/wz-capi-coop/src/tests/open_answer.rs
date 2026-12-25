// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When the answers an open waits for come: the connection's, before the dial returns or after, and
//! the peer's to each message of the handshake, inside the write that sent it or after. An open is
//! made whichever way they come, with none of its time spent.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_runtime_coop::ClockSource;

use super::sim::{answer_inside_the_write, each_seed, Sim};
use super::{client_config, CatchAll};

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
