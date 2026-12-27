// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(feature = "live")]

//! R311y702 ([REDACTED-REQ]) — THE LIVE LEG: the binary dials a real peer and that
//! peer decodes the samples the capture held.
//!
//! # What this proves that every earlier replay test cannot
//!
//! R311y700's tests drive the engine with a sink that RECORDS, which proves the
//! schedule and the mutations and proves nothing about whether anything is ever
//! sent. R311y701 added a real capture behind the extraction, which proves a
//! plan has real content and still sends nothing. The requirement is about
//! re-injection, and until this test the tool opened no socket at all.
//!
//! # Why the peer is a real session and the witness is what its subscriber heard
//!
//! A recording proxy would prove bytes moved; it would not prove they are a
//! session a conforming peer accepts. So the peer here is a session of the
//! zenoh API on the cooperative engine, listening on a loopback port, and the
//! assertion is on what its subscriber was handed: each sample decoded by that
//! session's own transport, under the key and with the bytes it carried. It
//! reads them once the tool's transport has closed, which the session tells
//! after all it was sent on it: no test here waits on a clock.

use wz_test_panics as _;

use std::net::TcpListener;
use std::process::{Command, Output};
use std::sync::{Arc, Condvar, Mutex};

use wz_host_test_support::{free_port, refusing_port};
use zenoh::pubsub::Subscriber;
use zenoh::sample::SampleKind;
use zenoh::{Config, Session, Wait};

/// What the peer decoded: a keyexpr and the payload under it, per sample.
type Samples = Vec<(String, Vec<u8>)>;

/// What the peer was handed so far, and whether a transport of its closed.
#[derive(Default)]
struct Heard {
    samples: Samples,
    closed: bool,
}

/// A peer listening on `tcp/127.0.0.1:<port>`, its subscriber on every key
/// recording each put it is handed.
struct Peer {
    session: Session,
    _subscriber: Subscriber<()>,
    heard: Arc<(Mutex<Heard>, Condvar)>,
    port: u16,
}

impl Peer {
    fn listening() -> Self {
        let port = free_port();
        let mut config = Config::default();
        for (key, value) in [
            ("mode", String::from("\"peer\"")),
            ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
            ("scouting/multicast/enabled", String::from("false")),
        ] {
            config.insert_json5(key, &value).expect("a peer's key");
        }
        let session = zenoh::open(config).wait().expect("the peer opens");
        let heard = Arc::new((Mutex::new(Heard::default()), Condvar::new()));
        let recorder = heard.clone();
        let subscriber = session
            .declare_subscriber("**")
            .callback(move |sample| {
                if sample.kind() != SampleKind::Put {
                    return;
                }
                recorder.0.lock().expect("not poisoned").samples.push((
                    sample.key_expr().as_str().to_owned(),
                    sample.payload().to_bytes().into_owned(),
                ));
            })
            .wait()
            .expect("the peer's subscriber");
        let ends = heard.clone();
        session
            .info()
            .transport_events_listener()
            .callback(move |event| {
                if event.kind() == SampleKind::Delete {
                    ends.0.lock().expect("not poisoned").closed = true;
                    ends.1.notify_all();
                }
            })
            .background()
            .wait()
            .expect("the peer's transport events");
        Self {
            session,
            _subscriber: subscriber,
            heard,
            port,
        }
    }

    fn locator(&self) -> String {
        format!("tcp/127.0.0.1:{}", self.port)
    }

    /// Every sample the subscriber was handed over the tool's one transport, read
    /// once that transport has closed. Asked only once the tool reported that it
    /// reached this peer, since one that never dialled closes nothing.
    fn heard(&self) -> Samples {
        let (heard, ended) = &*self.heard;
        ended
            .wait_while(heard.lock().expect("not poisoned"), |heard| !heard.closed)
            .expect("not poisoned")
            .samples
            .clone()
    }

    fn close(self) {
        let _ = self.session.close().wait();
    }
}

/// Run the binary under test with `args` to its exit.
fn replay(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wz-replay"))
        .args(args)
        .output()
        .expect("the binary runs")
}

#[test]
fn the_binary_dials_a_peer_and_that_peer_decodes_the_captured_samples() {
    let scratch = std::env::temp_dir().join(format!("wz-replay-live-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("a scratch directory");
    let capture = scratch.join("two.pcapng");
    std::fs::write(&capture, fixture::two_sample_capture()).expect("a fixture");
    let peer = Peer::listening();

    // `--gap 0` because the schedule has its own tests and a live run that
    // waited its default 100 ms per sample would only make this test slower.
    let out = replay(&[
        capture.to_str().expect("a UTF-8 path"),
        "--connect",
        &peer.locator(),
        "--gap",
        "0",
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&scratch);

    assert!(
        out.status.success(),
        "the replay must exit clean: {stdout}\n{stderr}"
    );
    assert!(
        stdout.contains("2 of 2 emission(s) sent to"),
        "and SAY how many of the plan reached the wire: {stdout}"
    );
    let heard = peer.heard();
    peer.close();
    // THE CLAIM: the peer decoded the capture's own samples, by keyexpr and by
    // byte. A count alone would pass on a tool that published anything at all.
    assert_eq!(
        heard,
        vec![
            (String::from("demo/a"), b"first".to_vec()),
            (String::from("demo/b"), b"second".to_vec()),
        ],
        "the peer must receive exactly what the capture carried, in capture \
         order"
    );
}

/// R311y716 ([REDACTED-REQ]) — the ALERT reaches a real peer, and a clean capture
/// sends nothing to the same one.
///
/// The delivery half of the requirement, witnessed the only way that counts: a
/// process dials, a session opens, and a peer DECODES the notification. Both
/// arms run against the same acceptor in one test, because the two failures
/// they exclude are opposite and a suite that only proved the first would ship
/// a channel that cries wolf on every run.
#[test]
fn the_alert_reaches_a_peer_and_a_clean_capture_sends_it_nothing() {
    let scratch = std::env::temp_dir().join(format!("wz-replay-alert-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("a scratch directory");
    // A record under a keyexpr id this capture never saw declared: read,
    // attributed to nothing, and so a capture whose totals are a floor.
    let short = scratch.join("aliased.pcapng");
    std::fs::write(&short, fixture::aliased_capture(false)).expect("a fixture");
    // And a capture with nothing wrong with it. Deliberately NOT one of the
    // reply fixtures: a reply whose request this capture never held is an
    // ORPHAN, so every one of them is short for a reason that has nothing to do
    // with what this arm is about. `clean_capture` exists for exactly that.
    let clean = scratch.join("clean.pcapng");
    std::fs::write(&clean, fixture::clean_capture()).expect("a fixture");

    let peer = Peer::listening();
    let locator = peer.locator();
    let out = replay(&[
        short.to_str().expect("a UTF-8 path"),
        "--alert",
        "--alert-key",
        "site/health",
        "--connect",
        &locator,
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "the alert must exit clean: {stdout}\n{stderr}"
    );
    // R311y750 (carry N3) — the delivery page, not the replay sink's line. It
    // is asserted with the DESTINATION and the ATTEMPT COUNT in it: one attempt
    // is the claim that the first dial reached a peer that was already up, and
    // a page saying `after 2 attempt(s)` here would mean the retry loop had
    // covered for a real defect on the way in.
    assert!(
        stdout.contains("delivery: 1 of 1 destination(s)"),
        "and say that it went: {stdout}"
    );
    assert!(
        stdout.contains(&format!("{locator} -- 1 emission(s) after 1 attempt(s)")),
        "naming the destination and what it took: {stdout}"
    );
    let heard = peer.heard();
    peer.close();

    // THE CLAIM: the peer decoded the notification, under the operator's key,
    // and its body names the leg that was short. A count alone would pass on a
    // tool that published anything at all.
    assert_eq!(heard.len(), 1, "exactly one notification: {heard:?}");
    assert_eq!(
        heard[0].0, "site/health",
        "under the key the operator chose"
    );
    let body = String::from_utf8(heard[0].1.clone()).expect("utf-8");
    assert!(
        body.contains("\"complete\":false") && body.contains("unresolved_records"),
        "the peer must receive the REASON, not only that something is wrong: \
         {body}"
    );

    // THE OTHER HALF: a capture with nothing to report must publish nothing,
    // and must not even dial. A listener the tool is pointed at holds in its
    // backlog any connection the tool made, so asking it once the tool has
    // exited tells whether it dialled without waiting on a dial that never comes.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    listener
        .set_nonblocking(true)
        .expect("a listener asked without waiting");
    let out = replay(&[
        clean.to_str().expect("a UTF-8 path"),
        "--alert",
        "--connect",
        &format!("tcp/{addr}"),
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let dialled = listener.accept().is_ok();
    let _ = std::fs::remove_dir_all(&scratch);
    assert!(
        out.status.success(),
        "a clean capture is not a failure: {stdout}"
    );
    assert!(
        stdout.contains("alert: none") && stdout.contains("nothing sent to"),
        "and the tool must SAY it sent nothing, so silence and not-running \
         never look alike: {stdout}"
    );
    assert!(!dialled, "a complete capture must not even dial");
}

/// R311y750 (carry N3) — the alert FANS to every destination, retries the one
/// that will not answer, and reports the shortfall as a failure.
///
/// # Why this is a separate test and not another arm of the one above
///
/// That test proves an alert reaches a peer. This one proves what happens when
/// one of the peers is not there, which is the case carry N3 was actually about
/// ("one transport, one destination, no retry -- right for a capture-file tool,
/// wrong for a watchdog"). The node an alert is ABOUT is often the node that
/// cannot forward it, so a watchdog with one destination has its single point of
/// failure exactly where the fault is.
///
/// # The three properties, and what each rules out
///
/// * `1 of 2` — the dead destination did not take the live one down with it. A
///   loop that stops at the first failure would deliver nothing here, and would
///   have passed a suite that only ever named reachable peers.
/// * `after 2 attempt(s)` on the dead one, `after 1` on the live one — the
///   retry ran, and it ran only where it was needed. A policy applied
///   unconditionally would show two attempts on both.
/// * exit 2 — a named destination that was not reached is a fault. A watchdog
///   that exits 0 with half its fan-out unreachable has taught its reader to
///   ignore the signal it exists to give.
#[test]
fn an_alert_fans_to_every_destination_and_retries_the_one_that_is_down() {
    let scratch = std::env::temp_dir().join(format!("wz-replay-fan-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("a scratch directory");
    let short = scratch.join("aliased.pcapng");
    std::fs::write(&short, fixture::aliased_capture(false)).expect("a fixture");

    let peer = Peer::listening();
    let live = peer.locator();
    // A port nothing listens on, HELD so it refuses for the whole test.
    //
    // R2781 (open-debt item 810) — this used to bind a port to learn a free
    // number and then RELEASE it, and hosted run 35606210194 paid for that:
    // the kernel handed the released number to the quiet listener of
    // `the_alert_reaches_a_peer_and_a_clean_capture_sends_it_nothing`, running
    // beside this test in the same binary, and the retries aimed here were
    // accepted there. A held, never-listening socket gives the number to
    // nobody. `released_port_gate.py` now refuses the old shape tree-wide.
    let dead = refusing_port();
    let dead_locator = format!("tcp/{}", dead.addr());

    let out = replay(&[
        short.to_str().expect("a UTF-8 path"),
        "--alert",
        "--connect",
        &live,
        "--connect",
        &dead_locator,
        "--alert-retries",
        "2",
        // Short on purpose: this is the retry SCHEDULE's only appearance in
        // wall-clock, and its shape is measured in `delivery`'s unit tests.
        "--alert-backoff-ms",
        "10",
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&scratch);

    assert_eq!(
        out.status.code(),
        Some(2),
        "a destination that was named and not reached is a failure: \
         {stdout}\n{stderr}"
    );
    assert!(
        stdout.contains("delivery: 1 of 2 destination(s)"),
        "the live destination must still have been delivered to: {stdout}"
    );
    assert!(
        stdout.contains(&format!("{live} -- 1 emission(s) after 1 attempt(s)")),
        "the reachable one takes ONE attempt: {stdout}"
    );
    let heard = peer.heard();
    peer.close();
    assert!(
        stdout.contains(&format!("{dead_locator} -- FAILED after 2 attempt(s)")),
        "the unreachable one is retried to the policy's limit and then named: \
         {stdout}"
    );
    // AND THE PEER DECODED IT. Without this the assertions above could all hold
    // over a tool that printed a delivery page and sent nothing.
    assert_eq!(
        heard.len(),
        1,
        "the live peer must have decoded exactly one notification: {heard:?}"
    );
    assert_eq!(heard[0].0, "wz/alert", "under the default key");
}

/// R311y702 — a build without `live` REFUSES `--connect` instead of printing
/// the plan and exiting zero.
///
/// Not run here (this file is `live`-gated); the refusal is gated by run-ci's
/// C1by, which builds the binary with `--no-default-features` and drives it.
/// Recorded here so the two halves of the rule are readable in one place.
///
/// The rule: a lower layer that degrades silently when a feature is absent must
/// be turned into a refusal at the layer a person types into. An operator who
/// saw a plan and exit 0 would believe their replay went out.
#[test]
fn the_refusal_without_live_is_gated_by_the_lane_and_not_by_this_file() {}

// The same two-sample capture the plan tests use, so what goes on the wire is
// something an earlier test already said the extraction reads.
mod fixture;
