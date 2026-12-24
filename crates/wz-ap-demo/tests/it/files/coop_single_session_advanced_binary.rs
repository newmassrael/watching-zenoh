// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The single-session run's advanced flags on the cooperative engine (`--coop-engine`): a
//! listener that publishes a burst into a cache once a node reaches it, and a client that joins
//! after the burst and is handed the cache's newest samples, each printing the lines the tokio
//! run prints.
//!
//! Every process is a `wz-ap-demo` over loopback unicast, the listener's port the one its host
//! chose, read off its `listening on` line. The samples the late client prints were put before
//! it opened, so only the cache can have delivered them.
//!
//! A build with `preset-ap-full` runs the zenoh crate's tokio engine and refuses the flag
//! (`coop_demo::tokio_engine_refusal`), so it has none of these.

#![cfg(all(
    unix,
    feature = "engine-coop",
    feature = "advanced",
    not(feature = "preset-ap-full")
))]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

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

    /// Read lines until `needle` has been seen `times` times in all, or panic with everything
    /// read so far.
    fn expect_lines(&mut self, needle: &str, times: usize) {
        let until = Instant::now() + DEADLINE;
        while self.count(needle) < times {
            let left = until.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => self.seen.push(line),
                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => panic!(
                    "saw {:?} {} time(s), wanted {times}\n--- transcript ---\n{}",
                    needle,
                    self.count(needle),
                    self.seen.join("\n")
                ),
            }
        }
    }

    /// The first line, already read or read now, that contains `needle`.
    fn expect_line(&mut self, needle: &str) -> String {
        self.expect_lines(needle, 1);
        self.seen
            .iter()
            .find(|l| l.contains(needle))
            .expect("counted above")
            .clone()
    }

    /// How many lines read so far contain `needle`.
    fn count(&self, needle: &str) -> usize {
        self.seen.iter().filter(|l| l.contains(needle)).count()
    }

    /// Read until the node has been quiet for a moment, so a count that must not grow is read
    /// after what would have grown it had time to arrive.
    fn settle(&mut self) {
        while let Ok(line) = self.lines.recv_timeout(Duration::from_millis(500)) {
            self.seen.push(line);
        }
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The endpoint a listener named on its `wz accept: listening on <address> (<transport>)` line.
fn endpoint_of(line: &str) -> String {
    let named = line
        .rsplit("listening on ")
        .next()
        .expect("the line names an address");
    let (address, transport) = named
        .split_once(" (")
        .expect("the line names its transport");
    format!("{}/{address}", transport.trim_end_matches(')'))
}

/// A listener puts five samples into a cache three deep once a plain client reaches it; a
/// second client opens after the burst, asks for three samples of history, and prints exactly
/// the three the cache kept, newest last.
#[test]
fn a_late_advanced_subscriber_of_the_cooperative_run_is_given_the_cached_history() {
    let mut listener = Node::spawn(&[
        "--coop-engine",
        "--listen",
        "127.0.0.1:0",
        "--advanced-publish",
        "demo/adv/one",
        "--value",
        "hi",
        "--cache-max",
        "3",
    ]);
    let endpoint = endpoint_of(&listener.expect_line("wz accept: listening on 127.0.0.1:"));

    // The burst waits for a node, and this one asks for nothing the cache answers.
    let _reacher = Node::spawn(&[
        "--coop-engine",
        "--connect",
        &endpoint,
        "--key",
        "demo/elsewhere",
    ]);
    listener.expect_line(
        "DECLARED ADVANCED PUBLISHER keyexpr='demo/adv/one' cache_max=Some(3) count=5 \
         heartbeat_ms=None",
    );
    listener.expect_lines("ADVANCED PUT keyexpr='demo/adv/one' payload='[", 5);
    listener.expect_line("ADVANCED BURST COMPLETE keyexpr='demo/adv/one' count=5");

    let mut late = Node::spawn(&[
        "--coop-engine",
        "--connect",
        &endpoint,
        "--advanced-subscribe",
        "demo/adv/one",
        "--history-max",
        "3",
    ]);
    late.expect_line(
        "DECLARED ADVANCED SUBSCRIBER keyexpr='demo/adv/one' history_max=Some(3) \
         history_max_age=None recovery=false recovery_heartbeat=false \
         recovery_periodic_ms=None heartbeat_channel_live=false",
    );
    let sample = "ADVANCED SAMPLE filter='demo/adv/one' keyexpr='demo/adv/one' payload='";
    late.expect_lines(sample, 3);
    late.settle();
    let payloads: Vec<&str> = late
        .seen
        .iter()
        .filter_map(|l| l.split(sample).nth(1))
        .collect();
    assert_eq!(
        payloads,
        ["[   2] hi'", "[   3] hi'", "[   4] hi'"],
        "the cache keeps the newest three of the five\n{}",
        late.seen.join("\n")
    );
}
