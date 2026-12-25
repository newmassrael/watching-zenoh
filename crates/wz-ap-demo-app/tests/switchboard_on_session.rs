// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The application machine driven by a session's subscribers (`session::attach`), on sessions of
//! the cooperative engine in a simulated world: a put on a row's key drives it, whether the
//! session's own or a peer's, a key no row names does not, and an undeclared attach drives it no
//! more.

use wz_test_panics as _;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_ap_demo_app::session::attach;
use wz_ap_demo_app::temp_payload::TempPayload;
use wz_ap_demo_app::{new_engine, Engine, SensorMonitorPolicy, SensorMonitorState};
use wz_host_test_support::seeds::each_seed;
use zenoh::test_support::{Node, World};
use zenoh::Wait;

const TEMP: &str = "demo/sensor/temp";
const RESET: &str = "demo/sensor/reset";

/// A peer alone in `world`.
fn alone(world: &Arc<World>) -> Node {
    world.opened(r#"{ mode: "peer" }"#, "the peer opens")
}

/// The temperature payload of `centi` hundredths of a degree, as the row's codec writes it.
fn temp(centi: u16) -> Vec<u8> {
    TempPayload {
        celsius_centi: centi,
    }
    .encode_to_vec()
}

fn state(engine: &Mutex<Engine<SensorMonitorPolicy>>) -> SensorMonitorState {
    engine
        .lock()
        .expect("no callback panicked")
        .get_current_state()
}

/// Each pattern of the sidecar gets one subscriber, and the session's own puts drive the machine
/// through them: a hot value takes it to `Hot`, the reset signal back to `Idle`, a cold value
/// fires its row and moves nothing, and a key no row names fires none. Turned red by a callback
/// that does not dispatch, or does not step the machine after a row fired, or by an attach that
/// declares no subscriber for a row's pattern.
#[test]
fn the_sessions_own_puts_drive_the_machine_through_its_subscribers() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let session = alone(&world);
        let engine = Arc::new(Mutex::new(new_engine()));
        let attached = attach(&session, engine.clone()).expect("attaches");
        assert_eq!(attached.subscribed(), [TEMP, RESET]);
        assert_eq!(state(&engine), SensorMonitorState::Idle);

        for (key, payload, fired, then) in [
            (TEMP, temp(3500), 1, SensorMonitorState::Hot),
            (RESET, Vec::new(), 2, SensorMonitorState::Idle),
            (TEMP, temp(2000), 3, SensorMonitorState::Idle),
            (
                "demo/sensor/humidity",
                temp(3500),
                3,
                SensorMonitorState::Idle,
            ),
        ] {
            session.put(key, payload).wait().expect("puts");
            world.turns_to_rest();
            assert_eq!(attached.fired(), fired, "the rows fired after {key}");
            assert_eq!(state(&engine), then, "the machine after {key}");
        }
        attached.undeclare().expect("undeclares");
    });
}

/// A peer's put reaches the machine over the link, once, through the subscriber the attach
/// declared to it. Turned red by an attach whose subscribers the engine does not declare to its
/// peer.
#[test]
fn a_peers_put_drives_the_machine_over_the_link() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let engine = Arc::new(Mutex::new(new_engine()));
        let attached = attach(&listener, engine.clone()).expect("attaches");
        world.turns_to_rest();
        dialler.put(TEMP, temp(3500)).wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(attached.fired(), 1);
        assert_eq!(state(&engine), SensorMonitorState::Hot);
        attached.undeclare().expect("undeclares");
    });
}

/// Once the attach is undeclared a put on a row's key drives nothing, though the session still
/// delivers it. Turned red by an undeclaration that leaves a subscriber declared.
#[test]
fn an_undeclared_attach_drives_the_machine_no_more() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let session = alone(&world);
        let engine = Arc::new(Mutex::new(new_engine()));
        attach(&session, engine.clone())
            .expect("attaches")
            .undeclare()
            .expect("undeclares");
        let delivered = Arc::new(AtomicUsize::new(0));
        let _witness = session
            .declare_subscriber(TEMP)
            .callback({
                let delivered = delivered.clone();
                move |_| {
                    delivered.fetch_add(1, Ordering::Relaxed);
                }
            })
            .wait()
            .expect("declares");
        session.put(TEMP, temp(3500)).wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(delivered.load(Ordering::Relaxed), 1);
        assert_eq!(state(&engine), SensorMonitorState::Idle);
    });
}
