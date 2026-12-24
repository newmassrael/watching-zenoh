// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A `--sessions` document run with `--coop-engine`: its sessions open on the zenoh API over the
//! cooperative engine, the roles both engines play meet over a real link and print the lines the
//! tokio run prints, and what that engine does not carry is refused by key path before anything
//! opens.
//!
//! A build of `preset-ap-full` has none of them: that preset asks the zenoh crate for its tokio
//! engine too, which such a build runs, and the run refuses the flag there
//! (`coop_demo::tokio_engine_refusal`).

#![cfg(all(unix, feature = "engine-coop", not(feature = "preset-ap-full")))]

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
#[cfg(feature = "scouting-active")]
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

const DEADLINE: Duration = Duration::from_secs(20);

/// A running demo and the lines it writes to stderr.
struct Node {
    child: Child,
    lines: Receiver<String>,
    seen: Vec<String>,
}

impl Node {
    fn spawn(args: &[&str]) -> Node {
        let mut child = Command::new(env!("CARGO_BIN_EXE_wz-ap-demo"))
            .args(args)
            .env("RUST_LOG", "info")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the demo binary runs");
        let stderr = child.stderr.take().expect("stderr was piped");
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        Node {
            child,
            lines,
            seen: Vec::new(),
        }
    }

    /// The first line, already read or read now, that contains `needle`; or a panic with
    /// everything read so far.
    fn expect_line(&mut self, needle: &str) -> String {
        if let Some(line) = self.seen.iter().find(|l| l.contains(needle)) {
            return line.clone();
        }
        let until = Instant::now() + DEADLINE;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    self.seen.push(line.clone());
                    if line.contains(needle) {
                        return line;
                    }
                }
                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => panic!(
                    "never saw {needle:?}\n--- transcript ---\n{}",
                    self.seen.join("\n")
                ),
            }
        }
    }

    /// How many lines read so far contain `needle`.
    fn count(&self, needle: &str) -> usize {
        self.seen.iter().filter(|l| l.contains(needle)).count()
    }

    /// Every line written until the process exits, and its exit code.
    fn finish(&mut self) -> (Option<i32>, String) {
        let until = Instant::now() + DEADLINE;
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("wait") {
                break status;
            }
            assert!(
                Instant::now() < until,
                "the node did not exit\n--- transcript ---\n{}",
                self.seen.join("\n")
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        while let Ok(line) = self.lines.recv_timeout(Duration::from_millis(500)) {
            self.seen.push(line);
        }
        (status.code(), self.seen.join("\n"))
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A directory of this test's own, removed with it.
struct Dir(PathBuf);

impl Dir {
    fn new(case: &str) -> Dir {
        let path = std::env::temp_dir().join(format!(
            "wz-ap-demo-sessions-coop-{case}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("a directory of this test's own");
        Dir(path)
    }

    fn write(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, text).expect("the document is written");
        path.display().to_string()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The locator a listening session named in its READY line.
fn listening_on(ready: &str) -> String {
    ready
        .rsplit("listening on ")
        .next()
        .expect("a READY line names its locator")
        .to_owned()
}

/// A listening peer that holds a subscriber and a queryable and a dialling peer that publishes,
/// puts, deletes and asks, both on the cooperative engine: each role says what it did in the
/// tokio run's words, and what the listener received is what the dialler sent. The listener
/// leaves its port to the host and names the one it got on its READY line, which the dialler
/// dials.
#[test]
fn the_roles_of_two_cooperative_sessions_meet_over_a_real_link() {
    let dir = Dir::new("meet");
    let listener_doc = dir.write(
        "listener.json5",
        r#"{ sessions: [
            { name: "inbound", mode: "peer", transport: "unicast", zid: "dd41",
              listen: { endpoints: ["tcp/127.0.0.1:0"] },
              driver: [
                { role: "subscribe", key: "demo/in/**" },
                { role: "answer", key: "demo/q", reply: "pong" },
              ] } ] }"#,
    );
    let mut listener = Node::spawn(&["--sessions", &listener_doc, "--coop-engine"]);
    let endpoint = listening_on(
        &listener.expect_line("wz-ap-demo session inbound: READY peer unicast listening on "),
    );
    assert!(
        endpoint.starts_with("tcp/127.0.0.1:") && !endpoint.ends_with(":0"),
        "{endpoint}"
    );

    // As in the tokio run's test: each role is held until the peers have heard each other's
    // declarations, and the delete follows the put it deletes.
    let client_doc = dir.write(
        "client.json5",
        &format!(
            r#"{{ sessions: [
                {{ name: "out", mode: "peer", transport: "unicast", zid: "dd42",
                  connect: {{ endpoints: ["{endpoint}"] }},
                  driver: [
                    {{ role: "publish", key: "demo/in/tick", payload: "hi", period_ms: 20, count: 3, after_ms: 1000 }},
                    {{ role: "put", key: "demo/in/once", payload: "abc", after_ms: 1000 }},
                    {{ role: "delete", key: "demo/in/once", after_ms: 1300 }},
                    {{ role: "get", key: "demo/q", timeout_ms: 5000, after_ms: 1000 }},
                  ] }} ] }}"#
        ),
    );
    let mut client = Node::spawn(&["--coop-engine", "--sessions", &client_doc]);
    client.expect_line(&format!(
        "wz-ap-demo session out: READY peer unicast connected to {endpoint} peer dd41"
    ));
    listener.expect_line("wz-ap-demo session inbound: accepted dd42");

    client.expect_line("DRIVER publish done key=demo/in/tick count=3");
    assert_eq!(
        client.count("DRIVER publish sent key=demo/in/tick bytes=2"),
        3
    );
    client.expect_line("DRIVER put sent key=demo/in/once bytes=3");
    client.expect_line("DRIVER delete sent key=demo/in/once bytes=0");
    client.expect_line("DRIVER get reply key=demo/q kind=Put bytes=4");
    client.expect_line("DRIVER get final");

    listener.expect_line("DRIVER subscribe sample key=demo/in/once kind=Put bytes=3");
    listener.expect_line("DRIVER subscribe sample key=demo/in/once kind=Del bytes=0");
    listener.expect_line("DRIVER answer replied key=demo/q bytes=4");
    let ticks = {
        let mut n = 0;
        let until = Instant::now() + DEADLINE;
        while n < 3 && Instant::now() < until {
            listener.expect_line("DRIVER subscribe sample key=demo/in/tick kind=Put bytes=2");
            n = listener.count("DRIVER subscribe sample key=demo/in/tick kind=Put bytes=2");
            std::thread::sleep(Duration::from_millis(50));
            while let Ok(line) = listener.lines.try_recv() {
                listener.seen.push(line);
            }
        }
        n
    };
    assert_eq!(ticks, 3, "{}", listener.seen.join("\n"));
}

/// A listening peer that holds a liveliness token and a queryable and a dialling peer that
/// watches and asks for the tokens and asks through a querier, both on the cooperative engine:
/// each role says what it did in the tokio run's words. The token goes away with its session, and
/// the watcher says so.
#[test]
fn the_liveliness_and_querier_roles_of_two_cooperative_sessions_meet() {
    let dir = Dir::new("alive");
    let listener_doc = dir.write(
        "listener.json5",
        r#"{ sessions: [
            { name: "inbound", mode: "peer", transport: "unicast", zid: "dd51",
              listen: { endpoints: ["tcp/127.0.0.1:0"] },
              driver: [
                { role: "liveliness_token", key: "demo/alive/in" },
                { role: "answer", key: "demo/q", reply: "pong" },
              ] } ] }"#,
    );
    let mut listener = Node::spawn(&["--sessions", &listener_doc, "--coop-engine"]);
    let endpoint = listening_on(
        &listener.expect_line("wz-ap-demo session inbound: READY peer unicast listening on "),
    );
    let client_doc = dir.write(
        "client.json5",
        &format!(
            r#"{{ sessions: [
                {{ name: "out", mode: "peer", transport: "unicast", zid: "dd52",
                  connect: {{ endpoints: ["{endpoint}"] }},
                  driver: [
                    {{ role: "liveliness_subscribe", key: "demo/alive/**", history: true }},
                    {{ role: "liveliness_get", key: "demo/alive/**", timeout_ms: 5000, after_ms: 1000 }},
                    {{ role: "query", key: "demo/q", think_ms: 0, count: 2, timeout_ms: 5000, after_ms: 1000 }},
                  ] }} ] }}"#
        ),
    );
    let mut client = Node::spawn(&["--coop-engine", "--sessions", &client_doc]);
    client.expect_line("wz-ap-demo session out: READY peer unicast connected to");
    listener.expect_line("DRIVER liveliness_token declared key=demo/alive/in");
    client.expect_line("DRIVER liveliness_subscribe declared key=demo/alive/** history=true");
    client.expect_line("DRIVER liveliness_subscribe sample key=demo/alive/in kind=Put");
    client.expect_line("DRIVER liveliness_get reply key=demo/alive/in");
    client.expect_line("DRIVER liveliness_get final");
    client.expect_line("DRIVER query declared key=demo/q");
    client.expect_line("DRIVER query reply key=demo/q kind=Put bytes=4");
    client.expect_line("DRIVER query final n=2");
    client.expect_line("DRIVER query done key=demo/q count=2");
    listener.expect_line("DRIVER answer replied key=demo/q bytes=4");

    drop(listener);
    client.expect_line("DRIVER liveliness_subscribe sample key=demo/alive/in kind=Del");
}

/// `--check-sessions` with the engine word judges the document for the cooperative engine: a
/// link its host links do not carry is refused by key path, exit 2, while a pull and a listen
/// on port 0 are not, and the same document without the word is accepted. The zenoh crate of
/// this build carries no `udp` on the cooperative engine (`transport_udp` is off), and the
/// tokio engine's `transport-link-udp` is on.
#[test]
fn the_cooperative_judgement_refuses_by_key_path() {
    let dir = Dir::new("judge");
    let doc = dir.write(
        "doc.json5",
        r#"{ sessions: [
            { name: "inbound", mode: "peer", transport: "unicast",
              listen: { endpoints: ["tcp/127.0.0.1:0"] },
              driver: [ { role: "pull", key: "d/p", period_ms: 10 } ] },
            { name: "datagrams", mode: "peer", transport: "unicast",
              listen: { endpoints: ["udp/127.0.0.1:0"] } } ] }"#,
    );
    let mut coop = Node::spawn(&["--check-sessions", &doc, "--coop-engine"]);
    let (code, transcript) = coop.finish();
    assert_eq!(code, Some(2), "{transcript}");
    assert!(
        transcript
            .contains("sessions[1].listen.endpoints[0]: `udp` is not a link this build carries"),
        "{transcript}"
    );
    assert!(!transcript.contains("sessions[0]"), "{transcript}");
    let mut tokio = Node::spawn(&["--check-sessions", &doc]);
    let (code, transcript) = tokio.finish();
    assert_eq!(code, Some(0), "{transcript}");
}

/// A listening peer that pulls and a dialling peer that publishes, both on the cooperative
/// engine: the pull says each sample it drained in the tokio run's words, and every sample sent
/// is drained.
#[test]
fn a_pull_on_the_cooperative_engine_drains_what_was_published() {
    let dir = Dir::new("pull");
    let listener_doc = dir.write(
        "listener.json5",
        r#"{ sessions: [
            { name: "inbound", mode: "peer", transport: "unicast", zid: "dd61",
              listen: { endpoints: ["tcp/127.0.0.1:0"] },
              driver: [ { role: "pull", key: "demo/p/**", period_ms: 200, capacity: 4 } ] } ] }"#,
    );
    let mut listener = Node::spawn(&["--sessions", &listener_doc, "--coop-engine"]);
    let endpoint = listening_on(
        &listener.expect_line("wz-ap-demo session inbound: READY peer unicast listening on "),
    );
    let client_doc = dir.write(
        "client.json5",
        &format!(
            r#"{{ sessions: [
                {{ name: "out", mode: "peer", transport: "unicast", zid: "dd62",
                  connect: {{ endpoints: ["{endpoint}"] }},
                  driver: [
                    {{ role: "publish", key: "demo/p/a", payload: "hi", period_ms: 20, count: 3, after_ms: 1000 }},
                  ] }} ] }}"#
        ),
    );
    let mut client = Node::spawn(&["--coop-engine", "--sessions", &client_doc]);
    client.expect_line("DRIVER publish done key=demo/p/a count=3");
    listener.expect_line("DRIVER pull declared key=demo/p/** capacity=4");
    listener.expect_line("DRIVER pull pulled n=");
    let sample = "DRIVER pull sample key=demo/p/a kind=Put bytes=2";
    let until = Instant::now() + DEADLINE;
    while listener.count(sample) < 3 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
        while let Ok(line) = listener.lines.try_recv() {
            listener.seen.push(line);
        }
    }
    assert_eq!(listener.count(sample), 3, "{}", listener.seen.join("\n"));
}

/// The `scout` role of a session on the cooperative engine asks the group of a listening peer on
/// the same engine and prints it, as the tokio run prints a Hello: its zid, its role and the
/// locator its `READY` line names, then the count when the window closes. The group is this
/// test's own, on the loopback interface at both ends, in a network stack of the test's own, so
/// neither the host's routes nor another process on the group decide it.
#[cfg(feature = "scouting-active")]
#[test]
fn the_scout_role_of_a_cooperative_session_finds_a_cooperative_peer() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(the_scout_role_of_a_cooperative_session_finds_a_cooperative_peer),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    const GROUP: &str = "224.0.0.241:17484";
    let dir = Dir::new("scout");
    let listener_doc = dir.write(
        "listener.json5",
        &format!(
            r#"{{ sessions: [
                {{ name: "found", mode: "peer", transport: "unicast", zid: "7e21",
                  listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
                  scouting: {{ multicast: {{ listen: true, address: "{GROUP}",
                                           interface: "127.0.0.1" }} }} }} ] }}"#
        ),
    );
    let mut listener = Node::spawn(&["--sessions", &listener_doc, "--coop-engine"]);
    let ready = listener.expect_line("READY peer unicast listening on");
    let addr = listening_on(&ready);
    listener.expect_line("SCOUT RESPONDER answering as peer");

    let asker_doc = dir.write(
        "asker.json5",
        &format!(
            r#"{{ sessions: [
                {{ name: "asker", mode: "client", transport: "unicast", zid: "7e22",
                  connect: {{ endpoints: ["{addr}"] }},
                  driver: [ {{ role: "scout", address: "{GROUP}", interface: "127.0.0.1",
                              timeout_ms: 2000 }} ] }} ] }}"#
        ),
    );
    let mut asker = Node::spawn(&["--sessions", &asker_doc, "--coop-engine"]);
    asker.expect_line(&format!(
        "DRIVER scout started what=router,peer group={GROUP}"
    ));
    let done = asker.expect_line("DRIVER scout done hellos=");
    let Some(hello) = asker
        .seen
        .iter()
        .find(|line| line.contains("DRIVER scout hello zid=7e21 whatami=peer"))
        .cloned()
    else {
        let _ = listener.child.kill();
        let (_, answered) = listener.finish();
        panic!(
            "no Hello of the peer\n--- asker ---\n{}\n--- peer ---\n{answered}",
            asker.seen.join("\n")
        );
    };
    let locators = hello.rsplit("locators=").next().unwrap_or_default();
    assert!(
        locators.split(';').any(|locator| locator == addr),
        "the Hello names the locator the peer listens on, {addr}: {hello}"
    );
    let count: usize = done
        .rsplit("hellos=")
        .next()
        .and_then(|n| n.trim().parse().ok())
        .expect("done names a count");
    assert_eq!(
        count,
        asker.count("DRIVER scout hello "),
        "the count is the Hellos said: {done}"
    );
}
