// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// R264 — wz-ap-demo --query-timeout-ms end-to-end verification.
//
// Closes the verification debt from R263. R263 wired the
// --query-timeout-ms CLI flag through ReplyConsumerSpec to the
// outbound Query's pending-entry deadline (since `--query` asks through
// `Session::query`, its `QueryOptions` timeout) and made the wz-ap-demo
// sweep_task load-bearing for it (a peer that never replies should
// surface `FINAL RECEIVED rid=<the emitted rid>` within (timeout_ms +
// sweep-tick) of the Query's send). R263 verification was in-process at
// the unit level only; this round adds the cross-process integration
// fixture so the full register-deadline -> sweep_task -> on_final
// fire chain is exercised at the actual process boundary.
//
// Peer pattern — REBUILT at R311y338, and the reason is the point.
//
//   The R264 fixture used `wz-ap-demo --listen <port> --key demo/timeout`
//   (subscriber, no queryable) and justified it like this: "Inbound
//   Request(Query) has no matching responder, so no Response/ResponseFinal
//   goes back on the wire ... The Query effectively sinks at the peer."
//
//   That was never a property of the acceptor's configuration. It was
//   R311y337's DEFECT: wz's wire leg keyed its ResponseFinal on the MATCH
//   COUNT, so a resolvable query that matched nobody got no terminator and
//   starved its requester until timeout. Both upstreams terminate that query
//   (zenoh's unconditionally-built QueryInner and its Drop, session.rs:2440-2450
//   + queryable.rs:75-83; pico's `if (qle_nb == 0) { ...; _z_session_send_reply
//   _final(...); }`, queryable.c:246-252). When y337 fixed it, this fixture
//   inverted: FINAL arrived in ~50 ms instead of at the 500 ms deadline, and
//   the lower-bound assert failed.
//
//   THE LESSON, which is why this file now reads as it does: A FIXTURE'S
//   PRECONDITION MUST BE OWNED BY THE FIXTURE. R264's precondition ("no reply
//   ever arrives") was an emergent property of the code under test, so the day
//   that code was correctly fixed, this test started lying. Any replacement
//   that borrows its silence from someone else's behaviour — an OS signal's
//   timing, the resolve path's current handling of an unknown mapping id, a
//   feature combination — rots the same way.
//
//   So the peer is now `wz-e2e-silent-peer --listen <port>`: a test double
//   whose ONLY job is to never answer. Its silence lives in code IT owns — the
//   harness's `run_silent_acceptor_e2e` drive loop hands inbound events to
//   nobody — so nothing in the build graph can talk it into answering. (Its
//   manifest also omits the whole response plane, but that is defence in depth,
//   NOT the guarantee: cargo unifies features across packages built in one
//   invocation, so a combined `cargo build -p wz-ap-demo -p wz-e2e-silent-peer`
//   hands the double a response plane. Measured — it is how this re-fixture
//   first failed, in the same 50 ms shape as the defect it replaced.) The peer
//   stays transport-alive (the FSM is driven, so keepalive and lease behave as a
//   live peer's), which is exactly the shape a query timeout defends against: a
//   peer that is UP and never answers.
//
//   (The Q_B / Q_E value-ext codec slot landed R311y248 via
//   RequestQueryBuilder::query_value — unrelated to any of this.)
//
// The initiator is unchanged from R264 — it is the side under test:
//   - Initiator `wz-ap-demo --connect <port> --query demo/timeout
//     --query-timeout-ms 500 --on-query-final-log` sends one
//     outbound Query once the session reaches Established. The
//     query computes deadline_ms = session_clock.now + 500.
//     The wz-ap-demo sweep_task fires every 100 ms; the first sweep
//     after clock.now > deadline_ms invokes the on_final callback
//     which logs `FINAL RECEIVED rid=<n>` to stderr, <n> being the
//     id its `QUERY EMITTED` line names.
//
// Wall-time bounds (chosen R264 kickoff):
//   - Lower 400 ms — catches a regression where `deadline_ms` is
//     mis-registered as 0 (would fire on the first sweep tick after
//     register, ~100 ms after handshake). 400 ms is conservative
//     below the configured 500 ms timeout to absorb file-poll
//     quantisation (50 ms) and the unavoidable post-spawn /
//     pre-register window.
//   - Upper 2000 ms — catches a regression where the sweep cadence
//     stalls (e.g. the sweep_task panicking, or the 100 ms cadence
//     drifting). Expected steady-state on a quiet loopback: spawn
//     ~50 ms + handshake ~100 ms + 500 ms timeout + sweep-tick
//     ~50-100 ms = ~700-850 ms. 2000 ms absorbs CI-runner jitter
//     without masking real regressions.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, emitted_query_rid, read_captured, wait_for_substring,
    wz_e2e_silent_peer_binary, DemoRun, PortReservation, COOP_RUN, TOKIO_RUN,
};

/// The engine the initiator stands on, and how its line of a get's end names the get.
struct Engine {
    /// The initiator's engine.
    run: DemoRun,
    /// Whether the lines carry the id the query went under: the tokio session numbers its
    /// queries, and the zenoh API gives a get no id, so its lines state the get by its key.
    query_id: bool,
}

const TOKIO: Engine = Engine {
    run: TOKIO_RUN,
    query_id: true,
};

const COOP: Engine = Engine {
    run: COOP_RUN,
    query_id: false,
};

#[test]
#[ignore = "binary-dep e2e (wz-ap-demo + wz-e2e-silent-peer); Layer E runs via --ignored"]
fn wz_ap_demo_query_timeout_fires_final_callback() {
    times_out(&TOKIO);
}

/// The same get on the cooperative engine: a peer that never answers ends it at its timeout,
/// within the same bounds.
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo built with engine-coop + wz-e2e-silent-peer); Layer E runs via --ignored"]
fn wz_ap_demo_query_timeout_fires_final_callback_on_the_coop_engine() {
    times_out(&COOP);
}

fn times_out(engine: &Engine) {
    let demo = (engine.run.demo)();
    assert_demo_binary_newer_than_sources(&demo);
    let silent_peer = wz_e2e_silent_peer_binary();
    let port_res = PortReservation::pick();
    let port = port_res.port();
    let listen_addr = format!("127.0.0.1:{port}");
    let connect_addr = format!("127.0.0.1:{port}");
    let key = "demo/timeout";

    // Step 1: spawn the silent peer. It accepts the initiator's TCP,
    // completes the session handshake, stays transport-alive, and never
    // answers the inbound Query — because it has no response plane to
    // answer WITH (see its Cargo.toml; the header explains why that
    // distinction is load-bearing). It takes no --key: it answers nothing,
    // so it needs to be told nothing.
    let acceptor_stderr_capture = tempfile::tempfile().expect("tempfile for acceptor stderr");
    let acceptor_stderr_writer = acceptor_stderr_capture
        .try_clone()
        .expect("dup acceptor stderr handle");
    let mut acceptor_stderr_reader = acceptor_stderr_capture;

    let mut acceptor = Command::new(&silent_peer)
        .arg("--listen")
        .arg(&listen_addr)
        .env("RUST_LOG", "info")
        .stdout(Stdio::null())
        .stderr(Stdio::from(acceptor_stderr_writer))
        .spawn()
        .expect("spawn wz-e2e-silent-peer");

    let acceptor_bound = wait_for_substring(
        &mut acceptor_stderr_reader,
        "listening on",
        Duration::from_secs(5),
    );
    if let Err(captured) = &acceptor_bound {
        let _ = acceptor.kill();
        let _ = acceptor.wait();
        panic!(
            "wz-e2e-silent-peer did not log 'listening on' within 5s\n\
             --- wz-e2e-silent-peer stderr ---\n{captured}"
        );
    }
    // R216 — release the port-alloc mutex now that the acceptor's
    // bind succeeded; holding it through the handshake phase would
    // sequentialise Layer E lanes.
    drop(port_res);

    // Step 2: spawn the initiator with the timeout-bearing Query.
    // `initiator_start` is the wall-clock baseline against which the
    // FINAL RECEIVED arrival is bounded.
    let initiator_stderr_capture = tempfile::tempfile().expect("tempfile for initiator stderr");
    let initiator_stderr_writer = initiator_stderr_capture
        .try_clone()
        .expect("dup initiator stderr handle");
    let mut initiator_stderr_reader = initiator_stderr_capture;

    let initiator_start = Instant::now();
    let mut initiator = engine
        .run
        .command(&demo)
        .arg("--connect")
        .arg(&connect_addr)
        .arg("--query")
        .arg(key)
        .arg("--query-timeout-ms")
        .arg("500")
        .arg("--on-query-final-log")
        .env("RUST_LOG", "info")
        .stdout(Stdio::null())
        .stderr(Stdio::from(initiator_stderr_writer))
        .spawn()
        .expect("spawn initiator wz-ap-demo");

    // Wait up to 2 s for the FINAL line. Budget breakdown:
    // spawn ~50 ms + TCP+handshake ~100 ms + 500 ms timeout +
    // driver-loop-tick ~50-200 ms + 50 ms poll quantisation.
    let final_marker = if engine.query_id {
        "FINAL RECEIVED rid=".to_owned()
    } else {
        format!("FINAL RECEIVED keyexpr='{key}'")
    };
    let final_result = wait_for_substring(
        &mut initiator_stderr_reader,
        &final_marker,
        Duration::from_secs(2),
    );
    let final_elapsed = initiator_start.elapsed();

    // Tear down both demos. SIGKILL through std::process::Child is
    // sufficient for test cleanup; lease will not fire on either
    // side before we reach this point.
    let _ = initiator.kill();
    let _ = initiator.wait();
    let _ = acceptor.kill();
    let _ = acceptor.wait();

    let initiator_captured = read_captured(&mut initiator_stderr_reader);
    let acceptor_captured = read_captured(&mut acceptor_stderr_reader);
    eprintln!("--- captured initiator wz-ap-demo stderr ---\n{initiator_captured}");
    eprintln!("--- captured wz-e2e-silent-peer stderr ---\n{acceptor_captured}");

    if let Err(c) = final_result {
        panic!(
            "initiator wz-ap-demo did not log 'FINAL RECEIVED' within 2s; \
             --query-timeout-ms=500 should have fired the ReplyRegistry on_final \
             callback via the R264 sweep_task.\n\
             --- captured initiator stderr at deadline ---\n{c}"
        );
    }
    // The final is the emitted Query's, not some other id's.
    if engine.query_id {
        let rid = emitted_query_rid(&initiator_captured).unwrap_or_else(|| {
            panic!(
                "the initiator logged no whole 'QUERY EMITTED … rid=<n>' line\n\
                 --- initiator stderr ---\n{initiator_captured}"
            )
        });
        assert!(
            initiator_captured.contains(&format!("FINAL RECEIVED rid={rid}\n")),
            "the FINAL line is not the emitted Query's rid={rid}\n\
             --- initiator stderr ---\n{initiator_captured}"
        );
    }

    // Wall-time bounds — see file header for the rationale behind
    // the 400 ms / 2000 ms boundaries.
    assert!(
        final_elapsed >= Duration::from_millis(400),
        "FINAL fired too early ({final_elapsed:?}); deadline_ms likely misset to 0 \
         or sweep races register before clock.now >= deadline_ms"
    );
    assert!(
        final_elapsed <= Duration::from_millis(2_000),
        "FINAL fired too late ({final_elapsed:?}); sweep cadence regression \
         or driver-loop-tick stall"
    );
}
