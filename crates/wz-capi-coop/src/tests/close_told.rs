// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether the peer of a session closed beside another call of it reads the session's Close, under
//! every schedule of the two threads (`wz_host_sync::model`).

#[cfg(all(
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
    feature = "time-base",
    debug_assertions
))]
use core::sync::atomic::{AtomicBool, Ordering};

use wz_capi_port::{SessionDrive, WireKey};
#[cfg(all(
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
use wz_host_sync::model::now_ns;
use wz_host_sync::{
    model::{clock_reads, scope},
    Parker,
};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
#[cfg(all(
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
use wz_session_core::session_init_params::WAIT_BEFORE_CLOSE_US;

use super::sim::{every_schedule, IpEngine, Sim, STAND_IN_AT};
use super::{CatchAll, ROUTER_ZID};
use crate::engine::EngineHold;

#[cfg(all(
    feature = "declare",
    feature = "interest-answer",
    feature = "liveliness",
    feature = "query",
    feature = "queryable"
))]
mod calls;

/// `beside` made on a thread of its own as the session closes, once it stands: its peer reads the
/// session's Close whichever comes first.
fn closed_beside(ready: fn(&Sim), beside: fn(&IpEngine)) {
    every_schedule(move |sim| {
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.rest(&engine);
        assert!(!router.read_a_close(), "CONTROL: no Close was read");
        ready(sim);
        scope(|threads| {
            let other = threads.spawn(|| beside(&engine));
            SessionDrive::close(&*engine);
            other.join();
        });
        sim.turns_to_rest();
        assert!(router.read_a_close(), "the peer read the session's Close");
    });
}

/// A session begun over a stream to a stand-in, stepped `steps` times, the world turned after each
/// as a step's wait would find it.
fn stepped(sim: &Sim, steps: usize) -> EngineHold<IpEngine> {
    let engine = sim.open_ip_begun(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
    for _ in 0..steps {
        SessionDrive::step_once(&*engine, 0).expect("the handshake is under way");
        sim.turn();
    }
    engine
}

/// A close made as the open is over, on a thread beside the one whose step brought the link up, with
/// the first put of a third under way: the peer that accepted the session reads its Close whichever
/// comes first.
#[test]
fn a_close_as_the_open_ends_is_told_to_the_peer() {
    const MOST: usize = 64;
    // The step that brings the link up, found in a world of the searched one's seed.
    let last = {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let _router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = stepped(&sim, 0);
        let last = (0..MOST).find(|_| {
            SessionDrive::step_once(&*engine, 0).expect("the handshake is under way");
            sim.turn();
            engine.opened_its_dial_role()
        });
        SessionDrive::close(&*engine);
        last.expect("the stand-in answers the handshake")
    };
    every_schedule(move |sim| {
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = stepped(sim, last);
        assert!(
            !engine.opened_its_dial_role(),
            "CONTROL: the open is over with the reader's step alone"
        );
        let open_over = Parker::new();
        scope(|threads| {
            let reader = threads.spawn(|| {
                let _ = SessionDrive::step_once(&*engine, 0);
            });
            let first = threads.spawn(|| {
                open_over.park();
                put(&engine);
            });
            // The one thread that spins, so the search has one schedule of each spin.
            while !engine.opened_its_dial_role() {
                wz_host_sync::spin_loop();
            }
            open_over.unpark();
            SessionDrive::close(&*engine);
            reader.join();
            first.join();
        });
        sim.turns_to_rest();
        assert!(router.read_a_close(), "the peer read the session's Close");
    });
}

/// A put to the peer.
fn put(engine: &IpEngine) {
    let _ = engine.publish_on_wire_all(
        "demo/close",
        &WireKey::literal(),
        b"beside",
        &PublishOptions::put().with_locality(Locality::Remote),
    );
}

/// Where a close of a session a test tells it to panic does.
#[derive(Clone, Copy, Debug)]
enum Falls {
    /// As it lets go of a get's callback, whose drop panics, before it released the session.
    #[cfg(feature = "query")]
    AtACallbacksDrop,
    /// Once it released the session.
    PastItsRelease,
}

impl Falls {
    /// Have the one close of `engine` that releases it panic here.
    fn arm(self, engine: &IpEngine) {
        match self {
            #[cfg(feature = "query")]
            Self::AtACallbacksDrop => {
                use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
                use wz_session_core::query_parts::QueryAsk;
                struct Panics;
                impl Drop for Panics {
                    fn drop(&mut self) {
                        panic!("the drop of a get's callback");
                    }
                }
                let kept = Panics;
                let wire = WireKey::literal();
                let order = GetOrder::plain("demo/close", &wire, GetOf::Query(QueryAsk::PLAIN));
                engine
                    .issue_get(
                        &order,
                        None,
                        ReplyCallback::shared(move |_| {
                            let _ = &kept;
                        }),
                    )
                    .expect("a get the link carries");
            }
            Self::PastItsRelease => {
                let falls = Box::new(|_: &dyn core::any::Any| panic!("past the release"));
                engine.takes.close_window.set(falls);
            }
        }
    }
}

/// Two closes of a session on two threads, the one that released it unwound by a panic of its
/// program's, end both, in every order of the two: the other finds the first ended, and lets go of
/// the link it left, or closes what one that fell before the release left whole. The panicked one is the CONTROL, one of the two in every run. Turned red by an
/// end of the first said on its last line alone (`EndsForTheOthers`), which the other waits for for
/// good.
#[test]
fn a_close_beside_one_that_panicked_ends() {
    let places = [
        #[cfg(feature = "query")]
        Falls::AtACallbacksDrop,
        Falls::PastItsRelease,
    ];
    for falls in places {
        every_schedule(move |sim| {
            let _router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
            sim.rest(&engine);
            falls.arm(&engine);
            let fell = || {
                let closes = std::panic::AssertUnwindSafe(|| SessionDrive::close(&*engine));
                let fell = std::panic::catch_unwind(closes).is_err();
                // One that fell before it released the session ended nothing: the other does.
                assert!(
                    engine.close_ended() || (fell && !matches!(falls, Falls::PastItsRelease)),
                    "{falls:?}: a close returned, unwound {fell}, that told no other of its end"
                );
                fell
            };
            let (one, other) = scope(|threads| {
                let other = threads.spawn(fell);
                (fell(), other.join())
            });
            assert!(one ^ other, "CONTROL: {falls:?}: {one}, {other}");
            assert!(engine.close_ended(), "{falls:?}: neither ended it");
            assert_eq!(engine.links_held(), 0, "{falls:?}: a link left");
        });
    }
}

/// The close of a session that asks a peer which dialled it what it read (`close-confirm`), beside
/// `beside` of another thread, ends at the answer, with its Close read. The peer keeps its socket past
/// its session, as zenoh-pico's does, so no end of its stream ends the close in the answer's place. With
/// `at_the_look`, `beside` was at its look at the stream before the close began, and reads on once the
/// peer answered.
#[cfg(all(feature = "close-tells-peers", feature = "query"))]
fn asked_beside(beside: fn(&IpEngine), at_the_look: bool) {
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::cell::Cell;
    use std::net::SocketAddr;
    use std::rc::Rc;
    use std::sync::Arc;
    use wz_host_sync::yield_now;
    use wz_session_core::WhatAmI;
    /// Far below the linger a close that hears no answer waits.
    const HEARD_WITHIN_MS: u64 = 100;
    let listens_at = SocketAddr::new(super::sim::SESSION_HOST, 7447);
    let peer_host = std::net::IpAddr::from([10, 0, 0, 3]);
    let asks = Arc::new(AtomicUsize::new(0));
    let asks_of_all = Arc::clone(&asks);
    every_schedule(move |sim| {
        sim.reset_takes_unread();
        let config = super::client_config()
            .with(|config| crate::CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: super::config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{listens_at}")]);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_close_confirm(wz_session_core::policy::CloseConfirm::Query)
            .expect("a host build allows every value");
        let engine = sim
            .open_ip_keyed(
                super::sim::SESSION_HOST,
                config,
                policy,
                crate::OpenKeyIds::none(),
            )
            .expect("the session opens");
        let peer = sim
            .dialler()
            .tcp(peer_host, listens_at, 0xc1, WhatAmI::Peer, CatchAll::None);
        sim.rest(&engine);
        assert_eq!(engine.faces_up(), 1, "CONTROL: the peer's link");
        assert!(!peer.read_a_close(), "CONTROL: no Close was read");
        // A peer sent nothing of the program's is asked nothing (`close-confirm`).
        put(&engine);
        sim.rest(&engine);
        let asked = peer.seen(|seen| seen.request_wire.len());
        let at = sim.dialled_from(peer_host, listens_at);
        sim.keeps_its_socket(at.expect("the peer's stream"));
        let (clock, waited_ms) = (sim.clock(), Rc::new(Cell::new(0)));
        let waited = Rc::clone(&waited_ms);
        sim.beside_stream_waits(move || {
            clock.advance_ms(1);
            waited.set(waited.get() + 1);
            super::sim::turn_beside();
        });
        let (reads, answered) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        // The answer may be there before the write of the question returns.
        let answers = Arc::clone(&answered);
        sim.beside_stream_writes(move || {
            super::sim::answer_inside_the_write();
            answers.store(true, Ordering::Relaxed);
        });
        if at_the_look {
            let (reads, answered) = (Arc::clone(&reads), Arc::clone(&answered));
            sim.beside_the_next_look(move || {
                reads.store(true, Ordering::Relaxed);
                while !answered.load(Ordering::Relaxed) {
                    yield_now();
                }
            });
        }
        scope(|threads| {
            let other = threads.spawn(|| beside(&engine));
            while at_the_look && !reads.load(Ordering::Relaxed) {
                yield_now();
            }
            SessionDrive::close(&*engine);
            other.join();
        });
        sim.turns_to_rest();
        assert!(peer.read_a_close(), "the peer read the session's Close");
        let waited_ms = waited_ms.get();
        assert!(waited_ms < HEARD_WITHIN_MS, "heard after {waited_ms} ms");
        let asked = peer.seen(|seen| seen.request_wire.len()) - asked;
        asks_of_all.fetch_add(asked, Ordering::Relaxed);
    });
    // Not in every schedule: whoever holds the place past the close's wait tells the end, and asks nothing.
    assert!(
        asks.load(Ordering::Relaxed) > 0,
        "CONTROL: a close asked its peer"
    );
}

/// Beside a put: the read that hears the answer reads nothing a send moves. Turned red, in a build that
/// checks what each value is taken under (`wz_runtime_coop::sync::OwnerHeld`), by a reader that makes
/// the question whole (`SessionLinkActions::end_question`), whose number is read of the send half with
/// no place held.
#[cfg(all(feature = "close-tells-peers", feature = "query"))]
#[test]
fn a_close_that_asks_its_peer_beside_a_put_is_told_to_it() {
    asked_beside(put, false);
}

/// Beside a step of the read: no turn of either thread passes over the answer. Turned red by a link
/// whose reader's turns are not told that its session asked (`StreamState::was_asked`).
#[cfg(all(feature = "close-tells-peers", feature = "query"))]
#[test]
fn a_close_that_asks_its_peer_beside_a_step_hears_the_answer() {
    asked_beside(
        |engine| {
            let _ = SessionDrive::step_once(engine, 0);
        },
        false,
    );
}

/// Beside a step that slept on the stream as the session closed, and reads the answer the close waits for:
/// it leaves it on the link, where the close's reader hears it. Turned red by a closed session that
/// takes the answer at the front of what it reads (`DirectSink::leaves_answer`): the close waits its
/// whole linger for one that does not come again.
#[cfg(all(feature = "close-tells-peers", feature = "query"))]
#[test]
fn a_read_the_close_came_beside_leaves_it_the_answer() {
    asked_beside(
        |engine| {
            let _ = SessionDrive::step_once(engine, 1_000);
        },
        true,
    );
}
/// A step of the read that sends the keep-alive its link is due.
#[test]
fn a_close_beside_a_step_is_told_to_the_peer() {
    closed_beside(
        |sim| sim.advance_ms(sim.config().lease_ms / 3),
        |engine| {
            let _ = SessionDrive::step_once(engine, 0);
        },
    );
}

/// A put.
#[test]
fn a_close_beside_a_put_is_told_to_the_peer() {
    closed_beside(|_| {}, put);
}

/// A hold of the send place that outlasts the close: the close returns within its wait with the
/// link standing and nothing written, and the holder writes the Close as it lets go.
#[cfg(all(
    wz_face_places,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
#[test]
fn a_close_whose_wait_a_hold_outlasts_is_told_to_the_peer_by_the_holder() {
    every_schedule(|sim| {
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.rest(&engine);
        #[cfg(wz_close_waits_place)]
        sim.no_wake_comes();
        let (held, closed) = (Parker::new(), Parker::new());
        scope(|threads| {
            let holder = threads.spawn(|| {
                let ran = engine.holding_the_send_place_of(0, || {
                    held.unpark();
                    closed.park();
                });
                assert!(ran.is_some(), "CONTROL: the row has a link to hold");
            });
            held.park();
            SessionDrive::close(&*engine);
            sim.turns_to_rest();
            assert!(
                !router.read_a_close(),
                "CONTROL: the holder has the place yet"
            );
            closed.unpark();
            holder.join();
        });
        sim.turns_to_rest();
        assert!(router.read_a_close(), "the peer read the session's Close");
    });
}

/// A session on a clock its program gives reads no other: from its open to the end of its close no
/// thread of it reads the host's, the close finding every send place free. Turned red by a close
/// that makes the due of its wait for the holders before it tried a place (`HoldersWait`).
#[test]
fn a_session_on_a_given_clock_opens_and_closes_with_no_read_of_the_hosts() {
    every_schedule(|sim| {
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let before = clock_reads();
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        assert_eq!(
            clock_reads(),
            before,
            "the open's reads of the host's clock"
        );
        SessionDrive::close(&*engine);
        assert_eq!(clock_reads(), before, "the close's");
        sim.turns_to_rest();
        assert!(router.read_a_close(), "CONTROL: the link was up");
    });
}

/// The time a close waited beside holds of the send places of the first `rows` faces, each of which
/// outlasts it, on a session that gives a close's holders `wait_us`. On one whose clock stands and that nothing wakes, it is the time its waits ran
/// out; over the program's time `moves`, which moves on by a quarter of the close's wait each
/// millisecond of the model's meanwhile, the program saying so, it is the model's. The host's clock
/// is read for none of it.
#[cfg(all(
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
fn closed_under_holds(
    sim: &Sim,
    rows: usize,
    wait_us: u64,
    moves: Option<crate::ClockMovesWord>,
) -> std::time::Duration {
    let stands = moves.is_none();
    let second_at = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    let _router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let _second = sim.tcp_stand_in(second_at, 0xd9, CatchAll::None);
    #[cfg(feature = "time-base")]
    let time = moves.clone();
    let config = sim
        .config()
        .with(|config| crate::CoopConfig {
            tx_queue: wz_session_core::session_init_params::TxQueueConf {
                wait_before_close_us: wait_us,
                ..config.tx_queue
            },
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            clock_moves: moves,
            ..asks
        })
        .dial(vec![format!("tcp/{STAND_IN_AT}")]);
    let engine = sim.open_ip(config);
    if rows > 1 {
        engine
            .attach_face(&format!("tcp/{second_at}"))
            .expect("a free face is dialled");
    }
    sim.rest(&engine);
    assert_eq!(engine.faces_up(), rows, "CONTROL: a link on each row");
    if stands {
        sim.no_wake_comes();
    }
    let parkers = [const { (Parker::new(), Parker::new()) }; 2];
    #[cfg(feature = "time-base")]
    let (clock, over) = (sim.clock(), AtomicBool::new(false));
    let mut took_ns = 0;
    scope(|threads| {
        let engine = &engine;
        let holders: Vec<_> = parkers[..rows]
            .iter()
            .enumerate()
            .map(|(row, (held, closed))| {
                let holder = threads.spawn(move || {
                    let ran = engine.holding_the_send_place_of(row, || {
                        held.unpark();
                        closed.park();
                    });
                    assert!(ran.is_some(), "CONTROL: the row has a link to hold");
                });
                held.park();
                holder
            })
            .collect();
        #[cfg(feature = "time-base")]
        let program = time.map(|time| {
            let (clock, over) = (&clock, &over);
            threads.spawn(move || {
                while !over.load(Ordering::SeqCst) {
                    clock.advance_ms(WAIT_BEFORE_CLOSE_US / 4_000);
                    time.advanced();
                    wz_host_sync::sleep_ms(1);
                }
            })
        });
        let (from_ns, reads) = (now_ns(), clock_reads());
        SessionDrive::close(&**engine);
        took_ns = now_ns() - from_ns;
        assert_eq!(
            clock_reads(),
            reads,
            "the close's reads of the host's clock"
        );
        #[cfg(feature = "time-base")]
        over.store(true, Ordering::SeqCst);
        for (_, closed) in &parkers {
            closed.unpark();
        }
        #[cfg(feature = "time-base")]
        if let Some(program) = program {
            program.join();
        }
        for holder in holders {
            holder.join();
        }
    });
    if stands {
        return sim.ran_out();
    }
    std::time::Duration::from_nanos(took_ns)
}

/// The wait of a close for the holder of a send place ends when the session's clock passed its
/// `wait_before_close`, however little of the host's time went by: the program's word that it moved
/// its clock ends the close's sleep, which reads it. Turned red by a due on the host's clock, or by
/// a sleep that word does not end.
#[cfg(all(
    feature = "time-base",
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
#[test]
fn a_close_waits_for_a_holder_by_the_sessions_clock_and_not_the_hosts() {
    let bound = std::time::Duration::from_micros(WAIT_BEFORE_CLOSE_US);
    every_schedule(move |sim| {
        let took = closed_under_holds(sim, 1, WAIT_BEFORE_CLOSE_US, Some(sim.program_time()));
        assert!(
            took < bound / 2,
            "the session's clock passed the bound, the host's {took:?}"
        );
    });
}

/// Where the program leaves its clock where it stands, a close gives the holder of a send place its
/// time once, by its own wait's length, so no close hangs on a clock that nothing moves. Turned red
/// by a due on the session's clock alone, which the close never comes to, and by a wait that ran out
/// counted at any other length.
#[cfg(all(
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
#[test]
fn a_close_waits_for_a_holder_by_its_own_waits_where_the_sessions_clock_stands() {
    let bound = std::time::Duration::from_micros(WAIT_BEFORE_CLOSE_US);
    every_schedule(move |sim| {
        let waited = closed_under_holds(sim, 1, WAIT_BEFORE_CLOSE_US, None);
        assert_eq!(waited, bound, "the holder was given its time by the waits");
    });
}

/// The let go of a send place ends the wait of the close for it: the close goes on as soon as the
/// holder went, its session's clock standing and the host's not read, with the Close written. The
/// holder sleeps while it holds, and the host's clock moves only as every thread sleeps, so the
/// close is asleep as the holder goes. Turned red by a holder that wakes no close
/// (`Session::wake_reader_of`), or a close that sleeps on a clock and not for the holder.
#[cfg(all(
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
#[test]
fn the_let_go_of_a_send_place_ends_the_wait_of_a_close_for_it() {
    // No whole count of a walk's looks (`READER_LOOK_US`), so a look alone finds the place later.
    const HELD_MS: u64 = 15;
    every_schedule(|sim| {
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.rest(&engine);
        let held = Parker::new();
        scope(|threads| {
            let holder = threads.spawn(|| {
                let ran = engine.holding_the_send_place_of(0, || {
                    held.unpark();
                    wz_host_sync::sleep_ms(HELD_MS);
                });
                assert!(ran.is_some(), "CONTROL: the row has a link to hold");
            });
            held.park();
            let (from_ns, reads) = (now_ns(), clock_reads());
            SessionDrive::close(&*engine);
            assert!(
                now_ns() - from_ns <= HELD_MS * 1_000_000,
                "the close went on as the holder let go"
            );
            assert_eq!(
                clock_reads(),
                reads,
                "the close's reads of the host's clock"
            );
            holder.join();
        });
        sim.turns_to_rest();
        assert!(router.read_a_close(), "the peer read the session's Close");
    });
}

/// The close's wait for the holders is one for every row: two places held past it hold the close no
/// longer than one. Turned red by a wait begun again at each row.
#[cfg(all(
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
#[test]
fn a_close_gives_the_holders_of_two_places_the_one_time() {
    let bound = std::time::Duration::from_micros(WAIT_BEFORE_CLOSE_US);
    every_schedule(move |sim| {
        let waited = closed_under_holds(sim, 2, WAIT_BEFORE_CLOSE_US, None);
        assert_eq!(waited, bound, "one time for both rows");
    });
}

/// The holder of a send place is given no more than what is left of the time the whole close may
/// take, however long the session lets a holder be waited for. Turned red by a walk that gives the
/// holders the session's `wait_before_close` anew, which holds the close three times as long.
#[cfg(all(
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
#[test]
fn a_close_gives_the_holder_of_a_place_no_more_than_its_own_time() {
    const CLOSE_US: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;
    every_schedule(|sim| {
        let waited = closed_under_holds(sim, 1, 3 * CLOSE_US, None);
        assert_eq!(waited, std::time::Duration::from_micros(CLOSE_US));
    });
}

/// A hold of the face's send place.
#[cfg(all(
    wz_face_places,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
#[test]
fn a_close_beside_a_hold_of_the_send_place_is_told_to_the_peer() {
    closed_beside(
        |_| {},
        |engine| {
            let _ = engine.holding_the_send_place_of(0, || ());
        },
    );
}

/// The walks that let the rows of a closed session go, more than one at once, each asleep for the
/// holder of a send place on the session's one wake.
#[cfg(all(
    wz_leaders,
    wz_face_places,
    wz_close_waits_place,
    feature = "connectivity",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
mod walks {
    use super::*;

    /// Two walks let the rows of a session of two links go beside a holder of each row's place,
    /// which has it for as many of `held_ms` as its row says, and `beside` runs beside them. One
    /// walk is the reader's a close left its rows to, as it stands up, the other an owner's or a
    /// second read's, which walks with the seat taken. The links are datagrams', whose peers no
    /// walk reads out for a time the holders would spend. How long they took, in microseconds.
    fn walked_by_two(sim: &Sim, held_ms: [u64; 2], beside: Option<fn(&IpEngine)>) -> u64 {
        let second_at = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
        let _router = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(second_at, 0xd9, CatchAll::None);
        let engine = sim.open_ip(sim.config());
        engine
            .attach_face(&format!("udp/{second_at}"))
            .expect("a free face is dialled");
        sim.rest(&engine);
        assert_eq!(engine.faces_up(), 2, "CONTROL: a link on each row");
        let held = [const { Parker::new() }; 2];
        let from_ns = now_ns();
        scope(|threads| {
            let engine = &engine;
            let holders: Vec<_> = held
                .iter()
                .zip(held_ms)
                .enumerate()
                .map(|(row, (held, held_ms))| {
                    let holder = threads.spawn(move || {
                        let ran = engine.holding_the_send_place_of(row, || {
                            held.unpark();
                            wz_host_sync::sleep_ms(held_ms);
                        });
                        assert!(ran.is_some(), "CONTROL: the row has a link to hold");
                    });
                    held.park();
                    holder
                })
                .collect();
            let beside = beside.map(|beside| threads.spawn(move || beside(engine)));
            let walk = engine.sit_as_reader(|| {
                SessionDrive::close(&**engine);
                assert_eq!(engine.links_held(), 2, "CONTROL: the close left its rows");
                threads.spawn(|| engine.let_go_links_released())
            });
            walk.join();
            if let Some(beside) = beside {
                beside.join();
            }
            for holder in holders {
                holder.join();
            }
        });
        assert_eq!(engine.links_held(), 0, "each row went with its link");
        (now_ns() - from_ns) / 1_000
    }

    /// Two walks that let the rows of a closed session go, each asleep for the holder of a place of
    /// its own row, both go on as the holders let go, though the session's wake ends the sleep of
    /// one. Turned red, a walk asleep for its whole `wait_before_close`, by the walk that slept on
    /// that wake telling the other nothing (`Session::wait_for_a_holder`).
    #[test]
    fn two_asleep_on_one_wake_both_go_on_as_their_holders_let_go() {
        every_schedule(|sim| {
            let took_us = walked_by_two(sim, [15, 15], None);
            assert!(
                took_us < WAIT_BEFORE_CLOSE_US / 10,
                "a walk slept past its holder: {took_us} us"
            );
        });
    }

    /// A walk goes on as its own holder lets go though another walk, woken by that holder's ring,
    /// still waits for a holder of its own: the row held for short is closed long before the
    /// other's holder lets go, whichever row that is. Turned red by a walk that goes back to sleep
    /// on the wake and tells no other (`Session::wait_for_a_holder`).
    #[test]
    fn one_whose_wake_another_took_goes_on_while_that_one_waits_still() {
        for held_ms in [[15, 1_000], [1_000, 15]] {
            every_schedule(move |sim| {
                walked_by_two(
                    sim,
                    held_ms,
                    Some(|engine| {
                        wz_host_sync::sleep_ms(500);
                        assert_eq!(engine.links_held(), 1, "the row let go of is closed");
                    }),
                );
            });
        }
    }

    /// A reader that stands up on a session that closed rings the wake it sat on again: what it
    /// took off it may have been a walk's, asleep for the holder of a place. The CONTROL is the
    /// reader still in the seat, the wake quiet. Turned red by a reader that keeps it
    /// (`Session::hand_over_close` without `Session::pass_wake_on`).
    #[test]
    fn a_reader_that_stands_up_passes_its_wake_on() {
        every_schedule(|sim| {
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            sim.rest(&engine);
            engine.sit_as_reader(|| {
                SessionDrive::close(&*engine);
                sim.quiet_wakes();
                assert_eq!(sim.woken_wakes(), 0, "CONTROL: nothing rings it yet");
            });
            assert_eq!(sim.woken_wakes(), 1, "the wake it sat on is rung again");
        });
    }
}
