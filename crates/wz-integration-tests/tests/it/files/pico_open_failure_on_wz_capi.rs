// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Open-debt item 911 (found on the way) — what `z_open` returns when the session cannot be
//! opened, on wz's pico drop-in and on the real library, case by case.
//!
//! zenoh-pico names the cause: a listen or connect link that cannot be opened is
//! `_Z_ERR_TRANSPORT_OPEN_FAILED` (`vendor/zenoh-pico/src/link/link.c` @
//! `ret = _Z_ERR_TRANSPORT_OPEN_FAILED;`), an endpoint whose scheme no link of the build serves
//! is `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` (`ret = _Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;`). A
//! program that branches on the code, retrying a busy port and giving up on a config error,
//! needs the drop-in to name the same cause.
//!
//! One small C program opens a session with the endpoints a case names, or scouts on a locator,
//! and prints what `z_open` or `z_scout` returned; it is compiled once against each library, and
//! every case's code must be the real library's, but where a cell of the table of differences
//! (`deploy/capi-pico-differential/cells.toml`) judges otherwise.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use wz_integration_tests::bounded::{accept_before, BoundedOutput as _, CHILD_RUN_BOUND};
use wz_integration_tests::common::{
    compile_pico_source, zenoh_pico_include_dirs, zenoh_pico_library_dir, PicoHeaderArm,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_wire_fixtures::{
    craft_initack_wire_with_caps, craft_openack_wire, T_MID_KEEP_ALIVE,
};

/// The probe: `mode`, then `listen`, `connect` or `scout` (the scouting locator an open looks
/// up its peers by) and the endpoints the key is given, each inserted in turn, then the code
/// `z_open` returned, its connect timeout the one `PROBE_CONNECT_TIMEOUT_MS` states, where it is
/// set; or `z_scout`, `locator` and the locator it scouts on, then the code `z_scout` returned.
const PROBE: &str = r#"#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "zenoh-pico.h"

static uint8_t key_of(const char *key) {
    if (strcmp(key, "listen") == 0) {
        return Z_CONFIG_LISTEN_KEY;
    }
    if (strcmp(key, "scout") == 0) {
        return Z_CONFIG_MULTICAST_LOCATOR_KEY;
    }
    return Z_CONFIG_CONNECT_KEY;
}

static void no_hello(z_loaned_hello_t *hello, void *ctx) {
    (void)hello;
    (void)ctx;
}

int main(int argc, char **argv) {
    if (argc < 4) {
        return 2;
    }
    z_owned_config_t config;
    z_config_default(&config);
    if (strcmp(argv[1], "z_scout") == 0) {
        zp_config_insert(z_loan_mut(config), Z_CONFIG_MULTICAST_LOCATOR_KEY, argv[3]);
        z_owned_closure_hello_t callback;
        z_closure_hello(&callback, no_hello, NULL, NULL);
        /* Each field written here: the real library's header declares z_scout_options_default
           and no source of it defines one, so a program that calls it does not link. */
        z_scout_options_t options = {.timeout_ms = 100, .what = Z_WHAT_ROUTER_PEER};
        z_result_t rc = z_scout(z_move(config), z_move(callback), &options);
        printf("rc=%d\n", (int)rc);
        return 0;
    }
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, argv[1]);
    const char *timeout_ms = getenv("PROBE_CONNECT_TIMEOUT_MS");
    if (timeout_ms != NULL) {
        zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_TIMEOUT_KEY, timeout_ms);
    }
    for (int i = 3; i < argc; i++) {
        zp_config_insert(z_loan_mut(config), key_of(argv[2]), argv[i]);
    }
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), NULL);
    printf("rc=%d\n", (int)rc);
    if (rc == Z_OK) {
        z_drop(z_move(session));
    }
    return 0;
}
"#;

/// What the probe built at `exe` prints for one case: `key` given each of `endpoints`.
fn open_code(exe: &Path, mode: &str, key: &str, endpoints: &[String]) -> String {
    open_code_within(exe, None, mode, key, endpoints)
}

/// [`open_code`] of a config that states a connect timeout of `timeout_ms`, where one is given.
fn open_code_within(
    exe: &Path,
    timeout_ms: Option<u32>,
    mode: &str,
    key: &str,
    endpoints: &[String],
) -> String {
    let mut probe = Command::new(exe);
    probe.env_remove("PROBE_CONNECT_TIMEOUT_MS");
    if let Some(timeout_ms) = timeout_ms {
        probe.env("PROBE_CONNECT_TIMEOUT_MS", timeout_ms.to_string());
    }
    let out = probe
        .args([mode, key])
        .args(endpoints)
        .output_bounded()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", exe.display()));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find(|line| line.starts_with("rc="))
        .unwrap_or_else(|| {
            panic!(
                "{} printed no code for {mode} {key} {endpoints:?}\n{}",
                exe.display(),
                String::from_utf8_lossy(&out.stderr)
            )
        })
        .to_owned()
}

/// The probe built against the real library and against wz's drop-in, in `dir`.
fn probes(dir: &Path) -> (PathBuf, PathBuf) {
    let src = dir.join("pico_open_code.c");
    std::fs::write(&src, PROBE).expect("write the probe");
    let real = compile_pico_source(
        &src,
        dir,
        &zenoh_pico_include_dirs(),
        &zenoh_pico_library_dir(),
        "zenohpico",
    )
    .unwrap_or_else(|diag| panic!("the probe does not build against the real library\n{diag}"));
    let arm = PicoHeaderArm::MultiThreaded;
    let cdylib = arm.wz_cdylib();
    let wz = compile_pico_source(
        &src,
        dir,
        &arm.include_dirs(),
        cdylib.parent().expect("the cdylib has a directory"),
        "wz_capi_pico",
    )
    .unwrap_or_else(|diag| panic!("the probe does not build against wz's drop-in\n{diag}"));
    (real, wz)
}

/// Each failing open returns on wz the code it returns on the real library: one endpoint that
/// cannot be bound, reached or served; a client's connect list, where zenoh-pico tries every
/// endpoint and answers the code of one it could not use for a reason a retry does not change
/// (`vendor/zenoh-pico/src/net/session.c` @
/// `if (last_non_retryable_ret != _Z_RES_OK) {`); a client's connect to a scouting group,
/// whose multicast open zenoh-pico refuses a client
/// (`vendor/zenoh-pico/src/transport/multicast/transport.c` @
/// `z_result_t ret = _Z_ERR_CONFIG_UNSUPPORTED_CLIENT_MULTICAST;`); and a client that looks its router up
/// by a scouting locator its scout cannot open a link on.
///
/// # Control
///
/// Every case must fail on the real library; a case it opens is not a failure to compare.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn a_failed_open_names_its_cause_as_the_real_library_does() {
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());

    // A port this test holds, so a listen on it cannot bind, and two held and refusing, so a
    // connect to either fails while no other test can take the numbers.
    let held = std::net::TcpListener::bind("127.0.0.1:0").expect("hold a port");
    let busy = held.local_addr().expect("its address").port();
    let refusing = wz_host_test_support::refusing_port();
    let closed = format!("tcp/127.0.0.1:{}", refusing.addr().port());
    let refusing_too = wz_host_test_support::refusing_port();
    let closed_too = format!("tcp/127.0.0.1:{}", refusing_too.addr().port());
    let one = |endpoint: &str| vec![endpoint.to_owned()];
    let cases = [
        ("peer", "listen", one(&format!("tcp/127.0.0.1:{busy}"))),
        ("client", "connect", one(&closed)),
        ("peer", "listen", one("nope/127.0.0.1:7447")),
        ("peer", "listen", one("reth/02:00:00:00:00:01")),
        (
            "client",
            "connect",
            vec![closed.clone(), closed_too.clone()],
        ),
        (
            "client",
            "connect",
            vec!["nope/127.0.0.1:7447".to_owned(), closed.clone()],
        ),
        ("client", "connect", one("reth/02:00:00:00:00:01")),
        ("client", "connect", one("udp/224.0.0.225:7448#iface=lo")),
        ("client", "scout", one("tcp/127.0.0.1:7447")),
        // A port of 0 names no link for pico's listen and its open alike.
        ("peer", "listen", one("tcp/127.0.0.1:0")),
        ("client", "connect", one("tcp/127.0.0.1:0")),
        // A client walks every connect locator: one it refuses as it reads it, a scheme it has no
        // link for, is failed for good, and one whose dial is refused is kept to retry, so the
        // walk answers the code of the one it failed.
        (
            "client",
            "connect",
            vec![closed.clone(), "nope/127.0.0.1:7447".to_owned()],
        ),
    ];
    let mut differ = Vec::new();
    for (mode, key, endpoints) in &cases {
        let expected = open_code(&real, mode, key, endpoints);
        assert_ne!(
            expected, "rc=0",
            "the real library opened {mode} {key} {endpoints:?}: not a failure to compare"
        );
        let got = open_code(&wz, mode, key, endpoints);
        if got != expected {
            differ.push(format!(
                "{mode} {key} {endpoints:?}: real {expected}, wz {got}"
            ));
        }
    }
    drop(held);
    drop(refusing);
    drop(refusing_too);
    assert!(
        differ.is_empty(),
        "z_open names a failure otherwise on wz than on the real library:\n{}",
        differ.join("\n")
    );
}

/// An endpoint whose host no resolver knows, to dial and to listen on: zenoh-pico's link answers it
/// with the code its open tries nothing again for, wz with the code of a link that did not open,
/// which the open's timeout and a lost link's reopen go on from:
/// cell `z_open 0 scene-unresolved-host`. The host is of a name reserved to resolve nowhere
/// (RFC 6761, 6.4).
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn an_unresolved_host_is_a_failed_open_a_later_try_may_change() {
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());
    let endpoints = ["tcp/wz-no-host.invalid:7447".to_owned()];
    for (mode, key) in [("client", "connect"), ("peer", "listen")] {
        let code = |exe| (mode, key, open_code(exe, mode, key, &endpoints));
        // `vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_GENERIC = -128`, and
        // `vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
        // `_Z_ERR_TRANSPORT_OPEN_FAILED = -102,`.
        each_its_own(
            &[JudgedCell::named("z_open 0 scene-unresolved-host")],
            Answer {
                said: code(&real),
                own: (mode, key, "rc=-128".to_owned()),
            },
            Answer {
                said: code(&wz),
                own: (mode, key, "rc=-102".to_owned()),
            },
        );
    }
}

/// The code the probe at `exe` opens with as a client of a listener that answers its InitSyn with
/// `answer`, and what that listener read on the link after its answer, up to the link's end.
fn answered(exe: &Path, answer: &[u8]) -> (String, Vec<u8>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the answering listener");
    let endpoint = format!("tcp/{}", listener.local_addr().expect("its address"));
    let answer = answer.to_vec();
    let far = std::thread::spawn(move || {
        let deadline = Instant::now() + CHILD_RUN_BOUND;
        let mut link = accept_before(&listener, deadline).expect("the probe dials the listener");
        link.set_read_timeout(Some(CHILD_RUN_BOUND))
            .expect("bound the reads of the link");
        take_and_answer(&mut link, &answer).expect("answer the InitSyn");
        let mut after = Vec::new();
        link.read_to_end(&mut after).expect("read the link's end");
        after
    });
    let code = open_code(exe, "client", "connect", &[endpoint]);
    (code, far.join().expect("the listener's thread"))
}

/// A client whose InitSyn is answered with an InitAck of a wider resolution than it offered, or
/// with a message that is no InitAck, answers on wz the code it answers on the real library, whose
/// open tells the two apart
/// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `ret = _Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION;`). What the listener then reads is each library's
/// own: nothing from zenoh-pico, a Close that says INVALID from wz:
/// cell `z_open 0 scene-refused-answer`. Turned red by a refused answer read as any failed open, or
/// a session that ends its handshake with nothing told.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn a_refused_answer_names_its_cause_and_tells_the_peer() {
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());
    // Both libraries offer 2 for the sequence numbers (the low two bits) and for the request ids
    // (the two above).
    let init_ack = |resolution| craft_initack_wire_with_caps(&[0xC0, 0x01], resolution, 2048);
    for (case, answer, code) in [
        ("sequence numbers", init_ack(0x0b), "rc=-101"),
        ("request ids", init_ack(0x0e), "rc=-101"),
        ("a KeepAlive", vec![T_MID_KEEP_ALIVE], "rc=-117"),
    ] {
        let said = |exe| (case, answered(exe, &answer));
        let own = |after: &[u8]| (case, (code.to_owned(), after.to_vec()));
        each_its_own(
            &[JudgedCell::named("z_open 0 scene-refused-answer")],
            Answer {
                said: said(&real),
                own: own(&[]),
            },
            Answer {
                said: said(&wz),
                own: own(&[2, 0, 0x03, 0x02]),
            },
        );
    }
}

/// Read the message the dialler sent on `link`, and answer it with `answer`, each behind its
/// length.
fn take_and_answer(link: &mut std::net::TcpStream, answer: &[u8]) -> std::io::Result<()> {
    let mut len = [0u8; 2];
    link.read_exact(&mut len)?;
    let mut message = vec![0u8; usize::from(u16::from_le_bytes(len))];
    link.read_exact(&mut message)?;
    let mut told = u16::try_from(answer.len())
        .expect("one message")
        .to_le_bytes()
        .to_vec();
    told.extend_from_slice(answer);
    link.write_all(&told)
}

/// Whether the first dial of `listener` came to a session: it is answered as a peer answers a
/// handshake, and one that sends nothing came to none.
fn serve_a_handshake(listener: &TcpListener) -> bool {
    let deadline = Instant::now() + CHILD_RUN_BOUND;
    let mut link = accept_before(listener, deadline).expect("a dial, the test's own at the last");
    link.set_read_timeout(Some(CHILD_RUN_BOUND))
        .expect("bound the reads of the link");
    let init_ack = craft_initack_wire_with_caps(&[0xC0, 0x01], 0x0a, 2048);
    if take_and_answer(&mut link, &init_ack).is_err() {
        return false;
    }
    take_and_answer(&mut link, &craft_openack_wire(0)).expect("take the OpenSyn");
    let _ = link.read_to_end(&mut Vec::new());
    true
}

/// A client whose first connect locator is silent and whose second answers, its connect timeout
/// shorter than a handshake's own time: zenoh-pico waits the silent one's handshake out, past the
/// timeout, and opens over the second, and wz answers at the timeout, as zenoh does:
/// cell `z_open 0 scene-silent-endpoint-first`. The CONTROL is wz with no timeout stated, which
/// tries each locator once and opens over the second. Turned red by an open that goes on past its
/// timeout, or one that never leaves a silent endpoint.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn a_silent_endpoint_holds_an_open_to_its_timeout() {
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());
    let open = |exe, timeout_ms| {
        let silent = TcpListener::bind("127.0.0.1:0").expect("bind the silent listener");
        let answers = TcpListener::bind("127.0.0.1:0").expect("bind the answering listener");
        let at = answers.local_addr().expect("its address");
        // Both libraries walk the connect locators last inserted first.
        let endpoints =
            [&answers, &silent].map(|at| format!("tcp/{}", at.local_addr().expect("its address")));
        let far = std::thread::spawn(move || serve_a_handshake(&answers));
        let code = open_code_within(exe, timeout_ms, "client", "connect", &endpoints);
        // Ends the wait of a listener no probe dialled; refused by one that served its dial.
        drop(std::net::TcpStream::connect(at));
        (code, far.join().expect("the listener's thread"))
    };
    assert_eq!(open(&wz, None), ("rc=0".to_owned(), true), "CONTROL");
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-silent-endpoint-first")],
        Answer {
            said: open(&real, Some(1_000)),
            own: ("rc=0".to_owned(), true),
        },
        Answer {
            said: open(&wz, Some(1_000)),
            own: ("rc=-120".to_owned(), false),
        },
    );
}

/// `z_scout` on a locator its scout cannot open a link on answers on wz what it answers on the
/// real library, which returns `Z_OK` whatever its scout found
/// (`vendor/zenoh-pico/src/api/api.c` @
/// `_z_scout(what, zid, &mcast_locator, timeout, __z_hello_handler, wrapped_ctx, callback->_this._val.drop, ctx);`):
/// a locator of a unicast scheme, and one that does not read as a locator.
///
/// # Control
///
/// The real library answers each with `Z_OK`, so the comparison is with the code a caller
/// branches on and not with a refusal of the probe's.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn a_scout_on_a_locator_it_cannot_scout_on_answers_as_the_real_library_does() {
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());
    let mut differ = Vec::new();
    for locator in ["tcp/127.0.0.1:7447", "not a locator"] {
        let endpoints = [locator.to_owned()];
        let expected = open_code(&real, "z_scout", "locator", &endpoints);
        assert_eq!(
            expected, "rc=0",
            "CONTROL: the real library's z_scout answered {locator:?} with a code of its own"
        );
        let got = open_code(&wz, "z_scout", "locator", &endpoints);
        if got != expected {
            differ.push(format!("z_scout {locator:?}: real {expected}, wz {got}"));
        }
    }
    assert!(
        differ.is_empty(),
        "z_scout answers otherwise on wz than on the real library:\n{}",
        differ.join("\n")
    );
}
