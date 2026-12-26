// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// `queries_default_timeout` read from a `--config` FILE: the topology of
// `wz_ap_demo_query_timeout.rs`, with the query's deadline stated in a stock
// zenoh document instead of `--query-timeout-ms`.
//
// What this adds over the flag-level fixture. The flag fixture proves the
// register-deadline -> sweep -> final chain from a typed `--query-timeout-ms
// 500`. The step from `queries_default_timeout` to that flag is covered only by
// argv unit tests. Here the initiator is given `--connect <addr> --query <key>
// --on-query-final-log --config <file>` and NO timeout flag, so the FINAL line
// can appear inside the same 400 ms .. 2000 ms window only if the file's value
// reached the register call. `--query` stays on the command line because the
// expansion withholds the flag from a run that has no query to bind it to.
//
// The control. The same topology and the same silent peer with a file that does
// not name the key: the initiator reaches the peer, and the flags it says the file
// stood for carry no query timeout. The deadline the positive leg sees is the
// flag's, which the flag-level fixture holds, so a run without the flag has none of
// the file's.
//
// The silent peer is the flag-level fixture's: its silence lives in code it
// owns, so nothing in the build graph can talk it into answering.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, emitted_query_rid, read_captured, wait_for_substring,
    wz_ap_demo_binary, wz_e2e_silent_peer_binary, PortReservation,
};

/// The document: a 500 ms default query timeout.
const DOC_QUERY_TIMEOUT: &str = "{ queries_default_timeout: 500 }";
/// The document: names another key and leaves the query timeout unnamed.
const DOC_WITHOUT_THE_KEY: &str = "{ timestamping: { enabled: false } }";

/// What one run observed.
struct Observed {
    /// Whether the initiator printed the line asked for.
    said: bool,
    /// Wall time from spawning the initiator to the verdict above.
    elapsed: Duration,
    /// The initiator's stderr at the moment of the verdict.
    initiator_stderr: String,
}

/// Spawn the silent peer and an initiator given `--config <file>` carrying
/// `document`, and report whether it printed `line` in `within`.
fn query_a_silent_peer_given(document: &str, line: &str, within: Duration) -> Observed {
    let demo = wz_ap_demo_binary();
    assert_demo_binary_newer_than_sources(&demo);
    let silent_peer = wz_e2e_silent_peer_binary();
    let port_res = PortReservation::pick();
    let addr = format!("127.0.0.1:{}", port_res.port());

    let mut config = tempfile::Builder::new()
        .suffix(".json5")
        .tempfile()
        .expect("config tempfile");
    config.write_all(document.as_bytes()).expect("write config");
    config.flush().expect("flush config");

    let acceptor_stderr_capture = tempfile::tempfile().expect("tempfile for acceptor stderr");
    let acceptor_stderr_writer = acceptor_stderr_capture
        .try_clone()
        .expect("dup acceptor stderr handle");
    let mut acceptor_stderr_reader = acceptor_stderr_capture;

    let mut acceptor = Command::new(&silent_peer)
        .arg("--listen")
        .arg(&addr)
        .env("RUST_LOG", "info")
        .stdout(Stdio::null())
        .stderr(Stdio::from(acceptor_stderr_writer))
        .spawn()
        .expect("spawn wz-e2e-silent-peer");

    if let Err(captured) = wait_for_substring(
        &mut acceptor_stderr_reader,
        "listening on",
        Duration::from_secs(5),
    ) {
        let _ = acceptor.kill();
        let _ = acceptor.wait();
        panic!(
            "wz-e2e-silent-peer did not log 'listening on' within 5s\n\
             --- wz-e2e-silent-peer stderr ---\n{captured}"
        );
    }
    drop(port_res);

    let initiator_stderr_capture = tempfile::tempfile().expect("tempfile for initiator stderr");
    let initiator_stderr_writer = initiator_stderr_capture
        .try_clone()
        .expect("dup initiator stderr handle");
    let mut initiator_stderr_reader = initiator_stderr_capture;

    let initiator_start = Instant::now();
    let mut initiator = Command::new(&demo)
        .arg("--connect")
        .arg(&addr)
        .arg("--query")
        .arg("demo/timeout")
        .arg("--on-query-final-log")
        .arg("--config")
        .arg(config.path())
        .env("RUST_LOG", "info")
        .stdout(Stdio::null())
        .stderr(Stdio::from(initiator_stderr_writer))
        .spawn()
        .expect("spawn initiator wz-ap-demo");

    let said = wait_for_substring(&mut initiator_stderr_reader, line, within).is_ok();
    let elapsed = initiator_start.elapsed();

    let _ = initiator.kill();
    let _ = initiator.wait();
    let _ = acceptor.kill();
    let _ = acceptor.wait();

    let initiator_captured = read_captured(&mut initiator_stderr_reader);
    let acceptor_captured = read_captured(&mut acceptor_stderr_reader);
    eprintln!("--- captured initiator wz-ap-demo stderr ---\n{initiator_captured}");
    eprintln!("--- captured wz-e2e-silent-peer stderr ---\n{acceptor_captured}");

    Observed {
        said,
        elapsed,
        initiator_stderr: initiator_captured,
    }
}

#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features zenoh-config + wz-e2e-silent-peer); Layer Z runs via --ignored"]
fn wz_ap_demo_query_timeout_from_a_config_file_fires_final_callback() {
    let seen = query_a_silent_peer_given(
        DOC_QUERY_TIMEOUT,
        "FINAL RECEIVED rid=",
        Duration::from_secs(2),
    );

    assert!(
        seen.initiator_stderr
            .contains("\"--query-timeout-ms\", \"500\""),
        "the initiator's report of the expansion does not carry `--query-timeout-ms 500`, \
         so the file's `queries_default_timeout` never became the flag\n\
         --- initiator stderr ---\n{}",
        seen.initiator_stderr
    );
    assert!(
        seen.said,
        "initiator wz-ap-demo did not log 'FINAL RECEIVED' within 2s; the file's \
         `queries_default_timeout: 500` should have fired the ReplyRegistry on_final \
         callback via the sweep task\n--- initiator stderr ---\n{}",
        seen.initiator_stderr
    );
    // The final is the emitted Query's: its id is the one the `QUERY EMITTED`
    // line names, which the session's request counter chose.
    let rid = emitted_query_rid(&seen.initiator_stderr).unwrap_or_else(|| {
        panic!(
            "the initiator logged no whole 'QUERY EMITTED … rid=<n>' line\n\
             --- initiator stderr ---\n{}",
            seen.initiator_stderr
        )
    });
    assert!(
        seen.initiator_stderr
            .contains(&format!("FINAL RECEIVED rid={rid}\n")),
        "the FINAL line is not the emitted Query's rid={rid}\n--- initiator stderr ---\n{}",
        seen.initiator_stderr
    );
    assert!(
        seen.elapsed >= Duration::from_millis(400),
        "FINAL fired too early ({:?}); the deadline was misset to 0 or the sweep raced \
         the register",
        seen.elapsed
    );
    assert!(
        seen.elapsed <= Duration::from_millis(2_000),
        "FINAL fired too late ({:?}); sweep cadence regression or driver-loop-tick stall",
        seen.elapsed
    );
}

/// CONTROL, key absent: the initiator reached the peer, and its report of the
/// expansion asks for no timeout.
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features zenoh-config + wz-e2e-silent-peer); Layer Z runs via --ignored"]
fn wz_ap_demo_query_without_the_timeout_key_from_a_config_file_asks_for_none() {
    let seen = query_a_silent_peer_given(
        DOC_WITHOUT_THE_KEY,
        "session Established",
        Duration::from_secs(60),
    );

    assert!(
        seen.said,
        "the initiator never reached Established\n--- initiator stderr ---\n{}",
        seen.initiator_stderr
    );
    assert!(
        !seen.initiator_stderr.contains("\"--query-timeout-ms\""),
        "a file that does not name `queries_default_timeout` expanded to \
         `--query-timeout-ms`\n--- initiator stderr ---\n{}",
        seen.initiator_stderr
    );
}
