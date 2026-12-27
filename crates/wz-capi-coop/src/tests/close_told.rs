// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether the peer of a session closed beside another call of it reads the session's Close, under
//! every schedule of the two threads (`wz_host_sync::model`).

use wz_capi_port::{SessionDrive, WireKey};
use wz_host_sync::{model::scope, Parker};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;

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
