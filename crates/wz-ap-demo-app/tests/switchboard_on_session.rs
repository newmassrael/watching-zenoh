// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The application machine driven by a session's subscribers (`session::attach`), on sessions of
//! the cooperative engine: a put on a row's key drives it, whether the session's own or a peer's,
//! a key no row names does not, and an undeclared attach drives it no more.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_ap_demo_app::session::{attach, Attached};
use wz_ap_demo_app::temp_payload::TempPayload;
use wz_ap_demo_app::{new_engine, Engine, SensorMonitorPolicy, SensorMonitorState};
use zenoh::{Config, Session, Wait};

const TEMP: &str = "demo/sensor/temp";
const RESET: &str = "demo/sensor/reset";

/// A loopback port nothing holds, below every platform's ephemeral range, each handed out once.
fn free_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};

    static HANDED_OUT: AtomicU16 = AtomicU16::new(0);
    let start = 30_000 + (std::process::id() % 2_000) as u16;
    (0..2_000)
        .map(|_| start + HANDED_OUT.fetch_add(1, Ordering::Relaxed) % 2_000)
        .find(|port| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .expect("a free port below the ephemeral range")
}

/// A peer that looks for nobody, listening on `listen` and dialling `connect`.
fn peer(listen: &str, connect: &str) -> Session {
    let config = Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads");
    zenoh::open(config).wait().expect("the peer opens")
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

/// The rows `attached` fired, once they reach `count` or after five seconds.
fn fired_by_then(attached: &Attached, count: usize) -> usize {
    let deadline = Instant::now() + Duration::from_secs(5);
    while attached.fired() < count && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    attached.fired()
}

/// Each pattern of the sidecar gets one subscriber, and the session's own puts drive the machine
/// through them, in the order they were put: a hot value takes it to `Hot`, the reset signal back
/// to `Idle`, a cold value fires its row and moves nothing, and a key no row names fires none.
/// Turned red by a callback that does not dispatch, or does not step the machine after a row
/// fired, or by an attach that declares no subscriber for a row's pattern.
#[test]
fn the_sessions_own_puts_drive_the_machine_through_its_subscribers() {
    let session = peer(r#""tcp/127.0.0.1:0""#, "");
    let engine = Arc::new(Mutex::new(new_engine()));
    let attached = attach(&session, engine.clone()).expect("attaches");
    assert_eq!(attached.subscribed(), [TEMP, RESET]);

    session.put(TEMP, temp(3500)).wait().expect("puts");
    assert_eq!(fired_by_then(&attached, 1), 1);
    assert_eq!(state(&engine), SensorMonitorState::Hot);

    session.put(RESET, Vec::new()).wait().expect("puts");
    assert_eq!(fired_by_then(&attached, 2), 2);
    assert_eq!(state(&engine), SensorMonitorState::Idle);

    session.put(TEMP, temp(2000)).wait().expect("puts");
    assert_eq!(fired_by_then(&attached, 3), 3, "the value row fired");
    assert_eq!(state(&engine), SensorMonitorState::Idle);

    // The reset after it is delivered after it, so once it fired the other was offered.
    session
        .put("demo/sensor/humidity", temp(3500))
        .wait()
        .expect("puts");
    session.put(RESET, Vec::new()).wait().expect("puts");
    assert_eq!(fired_by_then(&attached, 4), 4);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(attached.fired(), 4, "a key no row names fired a row");

    attached.undeclare().expect("undeclares");
    session.close().wait().expect("closes");
}

/// A peer's put reaches the machine over the link, through the subscriber the attach declared to
/// it. Turned red by an attach whose subscribers the engine does not declare to its peer.
#[test]
fn a_peers_put_drives_the_machine_over_the_link() {
    let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let listener = peer(&endpoint, "");
    let dialler = peer("", &endpoint);
    let engine = Arc::new(Mutex::new(new_engine()));
    let attached = attach(&listener, engine.clone()).expect("attaches");
    // A subscription reaches the peer a little after it is declared; a put before then has
    // nobody to go to.
    let deadline = Instant::now() + Duration::from_secs(5);
    while attached.fired() == 0 && Instant::now() < deadline {
        dialler.put(TEMP, temp(3500)).wait().expect("puts");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(attached.fired() > 0, "the peer's put reached no row");
    assert_eq!(state(&engine), SensorMonitorState::Hot);
    attached.undeclare().expect("undeclares");
    dialler.close().wait().expect("closes");
    listener.close().wait().expect("closes");
}

/// Once the attach is undeclared a put on a row's key drives nothing, though the session still
/// delivers it. Turned red by an undeclaration that leaves a subscriber declared.
#[test]
fn an_undeclared_attach_drives_the_machine_no_more() {
    let session = peer(r#""tcp/127.0.0.1:0""#, "");
    let engine = Arc::new(Mutex::new(new_engine()));
    attach(&session, engine.clone())
        .expect("attaches")
        .undeclare()
        .expect("undeclares");
    let (delivered, heard) = std::sync::mpsc::channel();
    let delivered = Mutex::new(delivered);
    let _witness = session
        .declare_subscriber(TEMP)
        .callback(move |_| {
            let _ = delivered.lock().map(|sender| sender.send(()));
        })
        .wait()
        .expect("declares");
    session.put(TEMP, temp(3500)).wait().expect("puts");
    heard
        .recv_timeout(Duration::from_secs(5))
        .expect("the session delivered the put");
    assert_eq!(state(&engine), SensorMonitorState::Idle);
    session.close().wait().expect("closes");
}
