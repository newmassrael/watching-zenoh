// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether the peer of a session closed beside another call of it reads the session's Close, under
//! every schedule of the two threads (`wz_host_sync::model`).

#[cfg(all(
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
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

/// The host's time a close took beside holds of the send places of the first `rows` faces, each of
/// which outlasts it, the session's clock moved on by `step_ms` each millisecond of the host's
/// meanwhile.
#[cfg(all(
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
fn closed_under_holds(sim: &Sim, rows: usize, step_ms: u64) -> std::time::Duration {
    let second_at = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    let _router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let _second = sim.tcp_stand_in(second_at, 0xd9, CatchAll::None);
    let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
    if rows > 1 {
        engine
            .attach_face(&format!("tcp/{second_at}"))
            .expect("a free face is dialled");
    }
    sim.rest(&engine);
    assert_eq!(engine.faces_up(), rows, "CONTROL: a link on each row");
    let clock = sim.clock();
    let parkers = [const { (Parker::new(), Parker::new()) }; 2];
    let over = AtomicBool::new(false);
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
        let program = threads.spawn(|| {
            while step_ms > 0 && !over.load(Ordering::SeqCst) {
                clock.advance_ms(step_ms);
                wz_host_sync::sleep_ms(1);
            }
        });
        let from_ns = now_ns();
        SessionDrive::close(&**engine);
        took_ns = now_ns() - from_ns;
        over.store(true, Ordering::SeqCst);
        for (_, closed) in &parkers {
            closed.unpark();
        }
        program.join();
        for holder in holders {
            holder.join();
        }
    });
    std::time::Duration::from_nanos(took_ns)
}

/// The wait of a close for the holder of a send place ends when the session's clock passed its
/// `wait_before_close`, however little of the host's time went by; and, where the program leaves
/// that clock where it stands, when its own waits came to that long, so no close hangs on a clock
/// that nothing moves. Turned red by a due on the host's clock, or by one on the session's alone,
/// which the second close never comes to.
#[cfg(all(
    wz_face_places,
    wz_close_waits_place,
    feature = "query",
    feature = "queryable",
    debug_assertions
))]
#[test]
fn a_close_waits_for_a_holder_by_the_sessions_clock_and_by_its_waits_where_that_stands() {
    let bound = std::time::Duration::from_micros(WAIT_BEFORE_CLOSE_US);
    every_schedule(move |sim| {
        let step_ms = u64::try_from(bound.as_millis()).expect("a bound of seconds") / 4;
        let took = closed_under_holds(sim, 1, step_ms);
        assert!(
            took < bound / 2,
            "the session's clock passed the bound, the host's {took:?}"
        );
    });
    every_schedule(move |sim| {
        let took = closed_under_holds(sim, 1, 0);
        assert!(
            took >= bound,
            "the holder was given its time by the close's waits, {took:?}"
        );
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
        let took = closed_under_holds(sim, 2, 0);
        assert!(
            (bound..bound * 3 / 2).contains(&took),
            "one time for both rows, {took:?}"
        );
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
