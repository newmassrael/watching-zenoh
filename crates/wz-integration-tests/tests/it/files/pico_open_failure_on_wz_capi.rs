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

use std::path::{Path, PathBuf};
use std::process::Command;

use wz_codegen_build::{enter_network, libtest_name, NetworkRun, BASE_NETWORK};
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_pico_source, zenoh_pico_include_dirs, zenoh_pico_library_dir, PicoHeaderArm,
    PicoLibraryForm,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

/// The probe: `mode`, then `listen`, `connect` or `scout` (the scouting locator an open looks
/// up its peers by) and the endpoints the key is given, each inserted in turn, or `listen+connect`,
/// the endpoint to listen on and those to connect to, or `listen-or-go-on`, a listen the open is told
/// to go on without, or `client-key+listen`, the file of a dialling side's private key and the
/// endpoint to listen on, then the code `z_open` returned; or `z_scout`, `locator` and the locator it
/// scouts on, then the code `z_scout` returned.
const PROBE: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

static uint8_t key_of(const char *key, int at) {
    if (strcmp(key, "client-key+listen") == 0) {
        return at == 0 ? Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY : Z_CONFIG_LISTEN_KEY;
    }
    if (strcmp(key, "listen") == 0 || strcmp(key, "listen-or-go-on") == 0 ||
        (at == 0 && strcmp(key, "listen+connect") == 0)) {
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
    for (int i = 3; i < argc; i++) {
        zp_config_insert(z_loan_mut(config), key_of(argv[2], i - 3), argv[i]);
    }
    if (strcmp(argv[2], "listen-or-go-on") == 0) {
        zp_config_insert(z_loan_mut(config), Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, "false");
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
    let out = Command::new(exe)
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
    if enter_network(
        BASE_NETWORK,
        &libtest_name!(a_failed_open_names_its_cause_as_the_real_library_does),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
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
        // A host that is neither an address nor a name is what the resolver's refusal comes to on
        // the link of the scheme, and a `udp/` one to listen on has no link but a group's.
        ("client", "connect", one("tcp/[::zz]:7447")),
        ("client", "connect", one("tcp/[::1:7447")),
        ("client", "connect", one("tcp/127.0.0.256:7447")),
        ("client", "connect", one("tcp/a/b:7447")),
        ("client", "connect", one("udp/[::zz]:7447")),
        ("peer", "listen", one("tcp/[::zz]:7447")),
        ("peer", "listen", one("udp/[::zz]:7447")),
        ("peer", "listen", one("udp/[::zz]:7447#iface=lo")),
        ("peer", "listen", one("udp/224.0.0.225:0#iface=lo")),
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

/// A peer told to listen and to connect to an endpoint no build opens, one of a scheme no link has
/// and one that is no endpoint at all: zenoh-pico opens on its listener and says nothing of the
/// other, wz refuses the open with the code each library answers for that endpoint alone, the cell
/// `z_open 0 scene-an-endpoint-that-is-no-address-among-others`. The host is a network of the
/// test's own, so the listener's port is free. Turned red by a wz that opens on the listener.
///
/// # Control
///
/// The listener alone opens on each library.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn an_endpoint_that_is_no_address_among_others_is_refused_by_wz_alone() {
    if enter_network(
        BASE_NETWORK,
        &libtest_name!(an_endpoint_that_is_no_address_among_others_is_refused_by_wz_alone),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());
    let listen = "tcp/127.0.0.1:7447";
    let listening = [listen.to_owned()];
    for exe in [&real, &wz] {
        let code = open_code(exe, "peer", "listen", &listening);
        assert_eq!(code, "rc=0", "{}", exe.display());
    }
    for endpoint in ["nope/127.0.0.1:7448", "nowhere"] {
        let alone = [endpoint.to_owned()];
        let refused = open_code(&real, "client", "connect", &alone);
        assert_ne!(refused, "rc=0", "CONTROL: {endpoint} alone");
        assert_eq!(open_code(&wz, "client", "connect", &alone), refused);
        let among = [listen.to_owned(), endpoint.to_owned()];
        let code = |exe| (endpoint, open_code(exe, "peer", "listen+connect", &among));
        each_its_own(
            &[JudgedCell::named(
                "z_open 0 scene-an-endpoint-that-is-no-address-among-others",
            )],
            Answer {
                said: code(&real),
                own: (endpoint, "rc=0".to_owned()),
            },
            Answer {
                said: code(&wz),
                own: (endpoint, refused),
            },
        );
    }
}

/// A host in brackets that holds a `:` and is no IPv6 address, to connect to beside a listener:
/// zenoh-pico looks the text up as a name and opens without a word of it, wz refuses the open, the
/// cell
/// `z_open 0 scene-a-host-in-brackets-that-is-no-ipv6-address`. The host is a network of the test's
/// own, so the ports are free. Turned red by a wz that opens on the listener.
///
/// # Control
///
/// The listener opens on each library, its IPv4 address written without brackets and in them.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn a_host_in_brackets_that_is_no_ipv6_address_is_refused_by_wz_alone() {
    if enter_network(
        BASE_NETWORK,
        &libtest_name!(a_host_in_brackets_that_is_no_ipv6_address_is_refused_by_wz_alone),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());
    let listen = "tcp/127.0.0.1:7447";
    for exe in [&real, &wz] {
        for taken in [listen, "tcp/[127.0.0.1]:7447"] {
            let code = open_code(exe, "peer", "listen", &[taken.to_owned()]);
            assert_eq!(code, "rc=0", "CONTROL: {taken} {}", exe.display());
        }
    }
    let endpoints = [listen.to_owned(), "tcp/[::zz]:7448".to_owned()];
    let code = |exe| open_code(exe, "peer", "listen+connect", &endpoints);
    // The code each library answers for the endpoint alone
    // (`a_failed_open_names_its_cause_as_the_real_library_does`),
    // `vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_GENERIC = -128`.
    each_its_own(
        &[JudgedCell::named(
            "z_open 0 scene-a-host-in-brackets-that-is-no-ipv6-address",
        )],
        Answer {
            said: code(&real),
            own: "rc=0".to_owned(),
        },
        Answer {
            said: code(&wz),
            own: "rc=-128".to_owned(),
        },
    );
}

/// A host that is neither an address nor a name, to connect to beside a listener, a bracket never
/// closed and a number of four parts past an octet: zenoh-pico looks each up as a name and opens
/// without a word of it, wz refuses the open, the cell
/// `z_open 0 scene-a-host-that-is-neither-address-nor-name`. The host is a network of the test's
/// own, so the ports are free. Turned red by a wz that opens on the listener.
///
/// # Control
///
/// The listener opens on each library, its address written in full and in two parts.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn a_host_that_is_neither_address_nor_name_is_refused_by_wz_alone() {
    if enter_network(
        BASE_NETWORK,
        &libtest_name!(a_host_that_is_neither_address_nor_name_is_refused_by_wz_alone),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());
    let listen = "tcp/127.0.0.1:7447";
    for exe in [&real, &wz] {
        for taken in [listen, "tcp/127.1:7447"] {
            let code = open_code(exe, "peer", "listen", &[taken.to_owned()]);
            assert_eq!(code, "rc=0", "CONTROL: {taken} {}", exe.display());
        }
    }
    for dial in ["tcp/[::1:7448", "tcp/127.0.0.256:7448"] {
        let endpoints = [listen.to_owned(), dial.to_owned()];
        let code = |exe| (dial, open_code(exe, "peer", "listen+connect", &endpoints));
        // `vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_GENERIC = -128`.
        each_its_own(
            &[JudgedCell::named(
                "z_open 0 scene-a-host-that-is-neither-address-nor-name",
            )],
            Answer {
                said: code(&real),
                own: (dial, "rc=0".to_owned()),
            },
            Answer {
                said: code(&wz),
                own: (dial, "rc=-128".to_owned()),
            },
        );
    }
}

/// A peer told to go on past a listener it cannot open, whose one listen is of a scheme no link has:
/// zenoh-pico passes the listener over and says that no transport opened, wz names the endpoint's own
/// cause, the cell `z_open 0 scene-an-endpoint-no-link-opens-told-to-go-on`. The host is a network of
/// the test's own. Turned red by a wz that passes the endpoint over.
///
/// # Control
///
/// Not told to go on, each library names that cause.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn an_endpoint_no_link_opens_is_named_by_wz_alone_to_an_open_told_to_go_on() {
    if enter_network(
        BASE_NETWORK,
        &libtest_name!(an_endpoint_no_link_opens_is_named_by_wz_alone_to_an_open_told_to_go_on),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());
    // `vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
    // `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN = -92,`, and
    // `vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
    // `_Z_ERR_TRANSPORT_OPEN_FAILED = -102,`.
    let endpoints = ["nope/127.0.0.1:7447".to_owned()];
    for exe in [&real, &wz] {
        let code = open_code(exe, "peer", "listen", &endpoints);
        assert_eq!(code, "rc=-92", "CONTROL: {}", exe.display());
    }
    let code = |exe| open_code(exe, "peer", "listen-or-go-on", &endpoints);
    each_its_own(
        &[JudgedCell::named(
            "z_open 0 scene-an-endpoint-no-link-opens-told-to-go-on",
        )],
        Answer {
            said: code(&real),
            own: "rc=-102".to_owned(),
        },
        Answer {
            said: code(&wz),
            own: "rc=-92".to_owned(),
        },
    );
}

/// A peer whose config states the file of a dialling side's private key and then its one endpoint to
/// listen on: zenoh-pico counts the file as a second endpoint and refuses the open,
/// `_Z_ERR_CONFIG_LOCATOR_INVALID`, and wz opens on the endpoint, the cell
/// `z_open 0 scene-a-key-of-the-listen-keys-bucket`. The host is a network of the test's own, so the
/// listener's port is free. Turned red by a wz that reads a key's bucket for the key's values.
///
/// # Control
///
/// The listener alone opens on each library.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn a_key_of_the_listen_keys_bucket_is_an_endpoint_to_zenoh_pico_alone() {
    if enter_network(
        BASE_NETWORK,
        &libtest_name!(a_key_of_the_listen_keys_bucket_is_an_endpoint_to_zenoh_pico_alone),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());
    let listen = "tcp/127.0.0.1:7447".to_owned();
    for exe in [&real, &wz] {
        let code = open_code(exe, "peer", "listen", std::slice::from_ref(&listen));
        assert_eq!(code, "rc=0", "CONTROL: {}", exe.display());
    }
    let stated = ["client-key.pem".to_owned(), listen];
    let code = |exe| open_code(exe, "peer", "client-key+listen", &stated);
    each_its_own(
        &[JudgedCell::named(
            "z_open 0 scene-a-key-of-the-listen-keys-bucket",
        )],
        Answer {
            said: code(&real),
            own: "rc=-91".to_owned(),
        },
        Answer {
            said: code(&wz),
            own: "rc=0".to_owned(),
        },
    );
}

/// `z_scout` on a locator no scout can ask on, one of a unicast scheme and one that does not read
/// as a locator, asks nobody: wz refuses it as an endpoint of that text,
/// `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` and `_Z_ERR_CONFIG_LOCATOR_INVALID`, and the real library
/// answers `Z_OK` whatever its scout did, the cell `z_scout 0 scene-locator-it-cannot-ask-on`.
/// Turned red by a wz that says such a scout was triggered.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn a_scout_on_a_locator_it_cannot_ask_on_is_refused_by_wz_alone() {
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());
    for (locator, refused) in [
        ("tcp/127.0.0.1:7447", "rc=-92"),
        ("not a locator", "rc=-91"),
    ] {
        let code = |exe| {
            let endpoints = [locator.to_owned()];
            (locator, open_code(exe, "z_scout", "locator", &endpoints))
        };
        each_its_own(
            &[JudgedCell::named(
                "z_scout 0 scene-locator-it-cannot-ask-on",
            )],
            Answer {
                said: code(&real),
                own: (locator, "rc=0".to_owned()),
            },
            Answer {
                said: code(&wz),
                own: (locator, refused.to_owned()),
            },
        );
    }
}

/// `z_scout` of every interface on a host that has none up asks nobody: wz answers
/// `_Z_ERR_TRANSPORT_OPEN_FAILED`, which zenoh-pico's own scout answers inside and its door drops,
/// so the real library answers `Z_OK`, the cell `z_scout 0 scene-no-interface-to-ask-by`. One whose
/// locator names an interface the host has not is refused by the same code, for the locator reads and
/// the interface may come: the cell `z_scout 0 scene-interface-the-host-has-not`. The host
/// is a network stack of the probe's own, made inside the test's, whose loopback is down. Turned
/// red by a wz that says such a scout was triggered.
// wz-proves: api-compat-pico pico->wz partial
#[test]
#[ignore = "cc-compiles a probe against both libraries; run by run-ci Layer M"]
fn a_scout_of_a_host_with_no_interface_is_refused_by_wz_alone() {
    if enter_network(
        BASE_NETWORK,
        &libtest_name!(a_scout_of_a_host_with_no_interface_is_refused_by_wz_alone),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the probe");
    let (real, wz) = probes(dir.path());
    let code = |exe: &Path, locator: &str| {
        let out = Command::new("unshare")
            .arg("--net")
            .arg(exe)
            .args(["z_scout", "locator", locator])
            .output_bounded()
            .unwrap_or_else(|e| panic!("cannot run {} in a stack: {e}", exe.display()));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    each_its_own(
        &[JudgedCell::named("z_scout 0 scene-no-interface-to-ask-by")],
        Answer {
            said: code(&real, "udp/224.0.0.224:7446"),
            own: "rc=0\n".to_owned(),
        },
        Answer {
            said: code(&wz, "udp/224.0.0.224:7446"),
            own: "rc=-102\n".to_owned(),
        },
    );
    each_its_own(
        &[JudgedCell::named(
            "z_scout 0 scene-interface-the-host-has-not",
        )],
        Answer {
            said: code(&real, "udp/224.0.0.224:7446#iface=wz-none"),
            own: "rc=0\n".to_owned(),
        },
        Answer {
            said: code(&wz, "udp/224.0.0.224:7446#iface=wz-none"),
            own: "rc=-102\n".to_owned(),
        },
    );
}
