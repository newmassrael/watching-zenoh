// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y355 — `session-reconnect`, witnessed against a FOREIGN router that was
//! restarted underneath a live wz session.
//!
//! ## The atom, and the observable that is only ever its own
//!
//! `session-reconnect` is the long-lived supervisor
//! (`open_session_with_reconnect`) that, on link loss, re-dials and REPLAYS the
//! declaration cache (`replay_declarations`) so the surviving session resumes
//! against the new link. The existing wz-only e2e (`session_reconnect_e2e.rs`)
//! proves the replay against a wz acceptor; this one proves it against a real
//! zenohd, which is the cross-impl half no wz<->wz test can reach.
//!
//! The observable is engineered so that ONLY a reconnect-plus-replay can produce
//! it: two DIFFERENT keyexprs, `demo/pre` before the sever and `demo/post` after,
//! both under the subscriber's `demo/**` filter. `demo/post` is published to a
//! FRESH zenohd process (a same-port respawn of the one that was killed), which
//! has no memory of wz's subscription. For wz to receive `demo/post` at all, its
//! `demo/**` subscription must have been REPLAYED to that fresh router after the
//! supervisor re-dialled it. So a `SUBSCRIBER FIRED ... keyexpr='demo/post'` line
//! is the replay, foreign-observed.
//!
//! ## Why the twin is not optional here
//!
//! The trap this round nearly shipped: with `--reconnect` REMOVED, a naive read
//! says wz dies on link loss and `demo/post` never arrives — so a positive-only
//! test looks sufficient. It is not obviously so, and "structurally cannot" is a
//! claim. The twin runs the identical fixture without `--reconnect` up to the sever
//! and holds that its wz ENDS with the link, so no router started afterwards can
//! reach it. Only the pair says the resumption is caused by the supervisor and not
//! by some incidental survival of the link.
//!
//! (A methodology note that belongs in the file it bit: the hand-verification of
//! this pair was first run by killing a shell subprocess wrapping zenohd rather
//! than zenohd itself. zenohd stayed alive, the "fresh" respawn never bound, and
//! BOTH arms received `demo/post` — which read exactly like a vacuous twin and
//! would have condemned a correct design. Killing the real PID and confirming the
//! death is why the pair discriminates. The Rust fixture below spawns zenohd as a
//! direct `Command` child, so `ChildGuard`'s kill targets the process itself.)

use std::fs::File;
use std::process::{Command, Stdio};
use std::time::Duration;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    graceful_terminate, read_captured, spawn_zenohd, wz_ap_demo_binary, zenoh_pico_cli_binary,
    ChildGuard, PortReservation,
};

use super::router_events::{until_ended, until_said, until_subscribed};

const SUB_FILTER: &str = "demo/**";
const PRE_KEY: &str = "demo/pre";
const POST_KEY: &str = "demo/post";

/// One `z_put` from a pico client against the router on `port`.
fn pico_put(port: u16, key: &str, value: &str) {
    let z_put = zenoh_pico_cli_binary("z_put");
    let put = Command::new(&z_put)
        .args([
            "-k",
            key,
            "-v",
            value,
            "-e",
            &format!("tcp/127.0.0.1:{port}"),
            "-m",
            "client",
        ])
        .output_bounded()
        .expect("run z_put");
    assert!(
        put.status.success(),
        "z_put on {key} failed: {}\n--- stdout ---\n{}\n--- stderr ---\n{}",
        put.status,
        String::from_utf8_lossy(&put.stdout),
        String::from_utf8_lossy(&put.stderr)
    );
}

/// The router wz first attached to, wz after it heard the put on [`PRE_KEY`], and the port both
/// stand on.
struct BeforeTheSever {
    port: PortReservation,
    zenohd: ChildGuard,
    wz: ChildGuard,
    wz_stderr: File,
}

/// Bring one arm to the sever. `reconnect` toggles the single flag under test; the fixture is
/// otherwise identical, which is what makes the two arms a controlled comparison.
fn before_the_sever(reconnect: bool) -> BeforeTheSever {
    let demo = wz_ap_demo_binary();
    let port_res = PortReservation::pick();
    let port = port_res.port();

    // ── zenohd #1: the foreign router wz first attaches to.
    let mut zenohd = spawn_zenohd(port, || {
        tempfile::tempfile().expect("tempfile for zenohd#1 probe stderr")
    });

    // ── wz-ap-demo: a subscriber on demo/**, optionally reconnect-supervised.
    let mut wz_stderr = tempfile::tempfile().expect("tempfile for wz stderr");
    let wz_writer = wz_stderr.try_clone().expect("dup wz stderr handle");
    let mut cmd = Command::new(&demo);
    cmd.arg("--connect")
        .arg(format!("127.0.0.1:{port}"))
        .arg("--key")
        .arg(SUB_FILTER);
    if reconnect {
        cmd.arg("--reconnect");
    }
    let mut wz = ChildGuard::wrap(
        "wz-ap-demo subscriber (--connect zenohd --key demo/**)",
        cmd.env("RUST_LOG", "info")
            .stdout(Stdio::null())
            .stderr(Stdio::from(wz_writer))
            .spawn()
            .expect("spawn wz-ap-demo --key"),
    );

    // Gate on the lifecycle actually chosen: the reconnect arm logs the
    // supervised-open line, the twin logs the one-shot steady-state line. Waiting
    // on the right one proves the arm took the path it claims.
    let established_marker = if reconnect {
        "reconnect-supervised session Established"
    } else {
        "session Established; entering steady state"
    };
    until_said(&wz, &mut wz_stderr, established_marker);

    // ── baseline: a pre-sever put must reach wz, proving the subscription routes
    //    at all before anything is disturbed.
    until_subscribed(
        &format!("tcp/127.0.0.1:{port}"),
        PRE_KEY,
        &mut [&mut zenohd, &mut wz],
    );
    pico_put(port, PRE_KEY, "x");
    until_said(&wz, &mut wz_stderr, &format!("keyexpr='{PRE_KEY}'"));
    BeforeTheSever {
        port: port_res,
        zenohd,
        wz,
        wz_stderr,
    }
}

// wz-proves: session-reconnect wz->zenohd
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo + zenohd restart + zenoh-pico z_put CLI); Layer Z runs via --ignored"]
fn wz_reconnect_resumes_subscription_against_a_respawned_zenohd() {
    let BeforeTheSever {
        port: port_res,
        mut zenohd,
        mut wz,
        mut wz_stderr,
    } = before_the_sever(true);
    let port = port_res.port();

    // ── SEVER: kill zenohd#1 and reap it. wz's link drops. port_res is STILL
    //    held so no other in-process test can grab the freed port in the gap.
    let _ = zenohd.child_mut().kill();
    let _ = zenohd.child_mut().wait();

    // ── RESPAWN zenohd#2 on the SAME port: a fresh process with no knowledge of
    //    wz's subscription. Anything it routes to wz was re-declared to it, so its
    //    knowing a subscriber to POST_KEY at all is the replay.
    let mut zenohd2 = spawn_zenohd(port, || {
        tempfile::tempfile().expect("tempfile for zenohd#2 probe stderr")
    });
    drop(port_res);
    until_subscribed(
        &format!("tcp/127.0.0.1:{port}"),
        POST_KEY,
        &mut [&mut zenohd2, &mut wz],
    );
    pico_put(port, POST_KEY, "y");
    until_said(&wz, &mut wz_stderr, &format!("keyexpr='{POST_KEY}'"));

    // ── SIGTERM, so the supervisor drains and logs its reconnect count.
    graceful_terminate(wz.child_mut(), Duration::from_secs(5));
    let captured = read_captured(&mut wz_stderr);
    assert!(
        captured.contains("reconnects=1"),
        "wz received the replayed data but its supervisor did not report reconnects=1 at \
         teardown -- the resumption did not go through exactly one reconnect.\n\
         --- captured wz stderr ---\n{captured}"
    );
}

/// The twin, and the arm that makes the claim above the ATOM's rather than the
/// subscriber's. Identical fixture, `--reconnect` removed.
///
/// The `none` declaration below is honest, not an omission: this arm witnesses no
/// atom on its own — it witnesses that the sibling's `demo/post` receipt is caused
/// by the reconnect supervisor. A4-4 rejects a silent corpus test.
///
/// (Spelled only in the `//` line, never here: A4 parses the marker token wherever
/// it appears. R311y352 and R311y354 both hit this in prose; noted so R311y355 is
/// the round that stops.)
// The `zenohd` substring in this fn name is load-bearing (R311y356 hotfix): Layer E's
// catch-all filters `#[ignore]` tests by FUNCTION NAME via `--skip zenohd`, and the
// `ci` job's Layer E has no zenohd, so a zenohd-dependent test whose fn name lacks
// `zenohd` is swept in and panics at `zenohd_binary()`. The POSITIVE arm above already
// carries `zenohd`; this twin did not until y356. Keep it.
// wz-proves: none -- anti-vacuity twin: without --reconnect the same fixture never
// delivers demo/post, so the sibling's receipt is the reconnect, not survival.
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo + zenohd restart + zenoh-pico z_put CLI); Layer Z runs via --ignored"]
fn wz_without_reconnect_does_not_resume_after_the_zenohd_respawns() {
    let BeforeTheSever {
        port: _port_res,
        mut zenohd,
        mut wz,
        mut wz_stderr,
    } = before_the_sever(false);

    // ── SEVER, as in the arm above. Without the supervisor the process ends with its link, and
    //    one that has ended hears nothing of any router started after it: its end is what says
    //    that the put on POST_KEY cannot reach it. A demo that outlived its link would be waited
    //    for here for good, and the wait says so.
    let _ = zenohd.child_mut().kill();
    let _ = zenohd.child_mut().wait();
    until_ended(&mut wz);
    let captured = read_captured(&mut wz_stderr);
    assert!(
        !captured.contains("reconnects="),
        "a wz started without --reconnect ran the reconnect supervisor, so the two arms do not \
         differ in it.\n--- captured wz stderr ---\n{captured}"
    );
}
