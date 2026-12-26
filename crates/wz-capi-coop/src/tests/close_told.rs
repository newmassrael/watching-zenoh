// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether the peer of a session closed beside another call of it reads the session's Close, under
//! every schedule of the two threads (`wz_host_sync::model`).

use wz_capi_port::{SessionDrive, WireKey};
use wz_host_sync::model::scope;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;

use super::sim::{every_schedule, IpEngine, Sim, STAND_IN_AT};
use super::{CatchAll, ROUTER_ZID};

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
    closed_beside(
        |_| {},
        |engine| {
            let _ = engine.publish_on_wire_all(
                "demo/close",
                &WireKey::literal(),
                b"beside",
                &PublishOptions::put().with_locality(Locality::Remote),
            );
        },
    );
}

/// A hold of the face's send place.
#[cfg(all(feature = "query", feature = "queryable", debug_assertions))]
#[test]
fn a_close_beside_a_hold_of_the_send_place_is_told_to_the_peer() {
    closed_beside(
        |_| {},
        |engine| {
            let _ = engine.holding_the_send_place_of(0, || ());
        },
    );
}
