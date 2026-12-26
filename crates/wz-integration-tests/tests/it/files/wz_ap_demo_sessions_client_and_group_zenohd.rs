// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Open-debt item 900 — ONE `wz-ap-demo` process started from a `--sessions`
//! document holding a client session to a stock zenohd and a peer session in a
//! UDP multicast group.
//!
//! `wz_client_and_multicast_peer_sessions_in_one_process_zenohd` showed the
//! library can hold the two side by side. This is the INPUT a lab authors: the
//! same two sessions from a file, in the demo binary, each observable on its
//! own stderr lines.
//!
//! ## What it asserts
//!
//! 1. Both sessions print READY: the client once Established against zenohd,
//!    the group session once joined; and a group member that beacons is seen
//!    by the group session (`peer arrived`).
//! 2. NOTHING CROSSES BETWEEN THEM. A Put a group member sends never reaches a
//!    subscriber on zenohd's side, while the same subscriber does receive a Put
//!    published to zenohd, and another member of the group does receive the
//!    group's Put (the two controls, so the zero is a measurement). The
//!    two are separate sessions, as two upstream sessions in one program are;
//!    no bridge between them is claimed or built.
//! 3. A FAULT IN ONE DOES NOT STALL THE OTHER. zenohd is killed: the client
//!    session ends, and the group session then still admits a member that
//!    arrives after.
//! 4. A per-session close on SIGTERM: the group session closes, the ended
//!    client does not close a second time, and the process exits 0.
//!
//! It stands twice: on the demo's tokio run and on its run over the cooperative engine
//! (`..._on_the_coop_engine`), whose lines are the same.
//!
//! Opt-in (`#[ignore]`, run-ci Layer M): it needs zenohd, a host that delivers
//! multicast on loopback, and the demo built with `transport-multicast` (Layer
//! M's `router-multicast-faces` build pulls it). The test NAME carries
//! `zenohd` because Layer E's skip filter is a name substring.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

use wz_integration_tests::bounded::BoundedStatus as _;
use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, spawn_zenohd_on_ephemeral_tcp, wz_ap_demo_binary_with,
    DemoRun, COOP_RUN, TOKIO_RUN,
};
use zenoh::{Config, Session, Wait};

/// The `wz-ap-demo` features this file's node needs, the form of its test fixture it asks for.
const DEMO_FEATURES: &[&str] = &["router-multicast-faces", "locator-iface", "engine-coop"];

/// The group, on the port no other multicast leg in this tree binds.
const GROUP: &str = "udp/224.0.0.224:7468";
const GROUP_KEY: &str = "demo/sessions/group";
const CONTROL_KEY: &str = "demo/sessions/control";
const SUBSCRIBED: &str = "demo/sessions/**";
const DEADLINE: Duration = Duration::from_secs(20);

/// The demo's stderr, read on a thread and polled while the in-process sessions run.
struct DemoLines {
    rx: Receiver<String>,
    seen: Vec<String>,
}

impl DemoLines {
    fn expect(&mut self, needle: &str) -> String {
        if let Some(line) = self.seen.iter().find(|l| l.contains(needle)) {
            return line.clone();
        }
        let until = Instant::now() + DEADLINE;
        loop {
            match self.rx.try_recv() {
                Ok(line) => {
                    self.seen.push(line.clone());
                    if line.contains(needle) {
                        return line;
                    }
                }
                Err(TryRecvError::Empty) => {
                    assert!(
                        Instant::now() < until,
                        "the demo never printed {needle:?}\n--- demo stderr ---\n{}",
                        self.seen.join("\n")
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(TryRecvError::Disconnected) => panic!(
                    "the demo exited before {needle:?}\n--- demo stderr ---\n{}",
                    self.seen.join("\n")
                ),
            }
        }
    }

    fn drain(&mut self) -> String {
        while let Ok(line) = self.rx.recv_timeout(Duration::from_millis(500)) {
            self.seen.push(line);
        }
        self.seen.join("\n")
    }
}

/// A member of the group named by `zid_byte` repeated, which beacons JOINs (so the demo's group
/// session admits it). Its batch is the size the demo's group states, so the JOIN is one the group
/// reads whatever rule it holds a member's batch to.
fn group_member(zid_byte: u8) -> Session {
    let id = format!("{zid_byte:02x}").repeat(4);
    let config = format!(
        r#"{{ id: "{id}", mode: "peer",
              listen: {{ endpoints: [{GROUP:?}] }},
              scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }},
              transport: {{ multicast: {{ join_interval: 50 }},
                            link: {{ tx: {{ batch_size: 2048 }} }} }} }}"#
    );
    zenoh::open(Config::from_json5(&config).expect("a configuration zenoh reads"))
        .wait()
        .unwrap_or_else(|e| panic!("the member {id} does not join the group: {e:?}"))
}

/// A client session of the test's own to zenohd.
fn client_to(port: u16) -> Session {
    let config = format!(
        r#"{{ mode: "client",
              connect: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    );
    zenoh::open(Config::from_json5(&config).expect("a configuration zenoh reads"))
        .wait()
        .expect("a test client opens against zenohd")
}

// The subject is the demo's own input and its two sessions, not a behaviour
// graded against zenohd: zenohd is the client session's counterparty.
// wz-proves: none -- one demo process from a sessions file; zenohd only answers its client session
#[test]
#[ignore = "binary-dep e2e (zenohd + wz-ap-demo with transport-multicast) + multicast on loopback; set WZ_ZENOHD_BIN, run via Layer M / --ignored"]
fn a_sessions_file_runs_a_zenohd_client_and_a_group_peer_in_one_demo() {
    a_client_and_a_group_peer_run(
        &TOKIO_RUN,
        &libtest_name!(a_sessions_file_runs_a_zenohd_client_and_a_group_peer_in_one_demo),
    );
}

// As above, on the cooperative engine.
// wz-proves: none -- one demo process from a sessions file; zenohd only answers its client session
#[test]
#[ignore = "binary-dep e2e (zenohd + wz-ap-demo with transport-multicast + engine-coop) + multicast on loopback; set WZ_ZENOHD_BIN, run via Layer M / --ignored"]
fn a_sessions_file_runs_a_zenohd_client_and_a_group_peer_on_the_coop_engine() {
    a_client_and_a_group_peer_run(
        &COOP_RUN,
        &libtest_name!(a_sessions_file_runs_a_zenohd_client_and_a_group_peer_on_the_coop_engine),
    );
}

/// The two sessions of one demo on the engine of `run`, for the test named `test`.
fn a_client_and_a_group_peer_run(run: &DemoRun, test: &str) {
    if enter_network(
        "multicast-loopback",
        test,
        &[wz_codegen_build::ZENOHD_FIXTURE],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (mut zenohd, zenohd_port) = spawn_zenohd_on_ephemeral_tcp(|| {
        tempfile::tempfile().expect("tempfile for readiness probe stderr")
    });
    let demo = wz_ap_demo_binary_with(DEMO_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);

    let dir = tempfile::tempdir().expect("a directory for the document");
    let doc = dir.path().join("two.json5");
    std::fs::write(
        &doc,
        format!(
            r#"{{
                sessions: [
                    {{ name: "to_router", mode: "client", transport: "unicast", zid: "a1a1",
                       connect: {{ endpoints: ["tcp/127.0.0.1:{zenohd_port}"] }} }},
                    {{ name: "group", mode: "peer", transport: "multicast", zid: "b2b2",
                       group: {{ endpoint: "{GROUP}", join_interval_ms: 100,
                                 lease_ms: 2000 }} }},
                ],
            }}"#
        ),
    )
    .expect("the document is written");

    let mut child = run
        .command(&demo)
        .arg("--sessions")
        .arg(&doc)
        .env("RUST_LOG", "info")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the demo runs");
    let stderr = child.stderr.take().expect("stderr was piped");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    let mut lines = DemoLines {
        rx,
        seen: Vec::new(),
    };

    // (1) Each session READY on its own line.
    lines.expect("wz-ap-demo session to_router: READY client unicast connected to");
    lines.expect("wz-ap-demo session group: READY peer multicast joined");

    // The test's own subscriber (X) and publisher (Y) on zenohd's side.
    let x = client_to(zenohd_port);
    let y = client_to(zenohd_port);
    let control_seen = Arc::new(AtomicUsize::new(0));
    let group_seen = Arc::new(AtomicUsize::new(0));
    let _subscriber = {
        let control_seen = control_seen.clone();
        let group_seen = group_seen.clone();
        x.declare_subscriber(SUBSCRIBED)
            .callback(move |sample| {
                match sample.key_expr().as_str() {
                    CONTROL_KEY => control_seen.fetch_add(1, Ordering::SeqCst),
                    GROUP_KEY => group_seen.fetch_add(1, Ordering::SeqCst),
                    other => panic!("an unexpected key on zenohd's side: {other}"),
                };
            })
            .wait()
            .expect("X subscribes")
    };
    // The second control: a member of the group that subscribes to the group's key, which shows
    // the group's Put was sent at all.
    let member_e = group_member(0xee);
    let in_the_group = Arc::new(AtomicUsize::new(0));
    let _group_subscriber = {
        let in_the_group = in_the_group.clone();
        member_e
            .declare_subscriber(GROUP_KEY)
            .callback(move |_| {
                in_the_group.fetch_add(1, Ordering::SeqCst);
            })
            .wait()
            .expect("member E subscribes")
    };
    let member_c = group_member(0xcc);

    lines.expect("wz-ap-demo session group: peer arrived cccccccc");
    // (2) The control: a Put published to zenohd reaches X, so X's
    // subscription is routed (republished until the route installs).
    let until = Instant::now() + DEADLINE;
    while control_seen.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < until, "the control Put never reached X");
        y.put(CONTROL_KEY, "control").wait().expect("Y publishes");
        std::thread::sleep(Duration::from_millis(100));
    }
    // The subject: a group member's Puts, on a key X subscribes to.
    for _ in 0..10 {
        member_c
            .put(GROUP_KEY, "in-the-group")
            .wait()
            .expect("member C puts in the group");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(1));
    assert!(control_seen.load(Ordering::SeqCst) >= 1);
    assert!(
        in_the_group.load(Ordering::SeqCst) >= 1,
        "no Put member C sent reached member E in the group, so the zero below is not a \
         measurement"
    );
    assert_eq!(
        group_seen.load(Ordering::SeqCst),
        0,
        "a Put sent in the group reached a subscriber on zenohd's side: the two \
         sessions were bridged"
    );

    // (3) The fault is the client session's alone.
    let _ = zenohd.child_mut().kill();
    let _ = zenohd.child_mut().wait();
    lines.expect("wz-ap-demo session to_router: ended");
    // Member D joins only now, so its admission is work the group session did after its
    // sibling ended.
    let member_d = group_member(0xdd);
    lines.expect("wz-ap-demo session group: peer arrived dddddddd");
    for session in [member_d, member_c, member_e, x, y] {
        let _ = session.close().wait();
    }

    // (4) A per-session close.
    let status = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status_bounded()
        .expect("kill runs");
    assert!(status.success());
    let until = Instant::now() + DEADLINE;
    let exit = loop {
        if let Some(exit) = child.try_wait().expect("wait") {
            break exit;
        }
        assert!(Instant::now() < until, "the demo did not exit on SIGTERM");
        std::thread::sleep(Duration::from_millis(20));
    };
    let transcript = lines.drain();
    assert!(exit.success(), "exit {exit:?}\n{transcript}");
    assert!(
        transcript.contains("wz-ap-demo session group: closed"),
        "{transcript}"
    );
    assert!(
        !transcript.contains("wz-ap-demo session to_router: closed"),
        "{transcript}"
    );
    assert!(
        transcript.contains("wz-ap-demo sessions: all 2 session(s) ended"),
        "{transcript}"
    );
}
