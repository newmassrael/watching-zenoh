// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What each value of a zenoh-pico option does, on wz's pico ABI and on the real `libzenohpico.so`:
//! one program states the value, and what is held equal is what its session put on the wire, or what
//! its own callbacks were told. Each value named here has the one cell `<value> 0 scene`.
//!
//! The two libraries saying one thing is not the whole of it: two that both dropped an option would
//! say one thing too. So the values of one option are also held to say as many things as they are, or
//! to do what they name.

use std::collections::BTreeSet;
use std::fmt::Debug;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::process::Command;

use wz_codegen_build::{enter_network, libtest_name, NetworkRun, BASE_NETWORK};
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_pico_source, wz_capi_pico_cdylib, zenoh_pico_include_dirs,
    zenoh_pico_integration_library_dir, zenoh_pico_library_dir, zenoh_pico_shared_library,
    PicoHeaderArm, PicoLibraryForm,
};
use wz_integration_tests::two_libraries::lines_agree;

use super::one_dialled_peer::run_dialling;

/// The key every program here publishes on, which a Push of its writes out whole.
const KEY: &str = "wz/pico/option/value";

/// One put on [`KEY`] with the option the command line names stated, of a client of the endpoint it
/// gives. The session runs no task of its own: a put that may be dropped is dropped where another
/// thread of the program holds the link, so there is none.
const PUT: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

#if !defined(Z_FEATURE_UNSTABLE_API)
#error "a put's reliability is stated under Z_FEATURE_UNSTABLE_API"
#endif

enum member { PRIORITY, CONGESTION, RELIABILITY };
static const struct { const char *name; enum member of; int value; } VALUES[] = {
    {"Z_PRIORITY_REAL_TIME", PRIORITY, Z_PRIORITY_REAL_TIME},
    {"Z_PRIORITY_INTERACTIVE_HIGH", PRIORITY, Z_PRIORITY_INTERACTIVE_HIGH},
    {"Z_PRIORITY_INTERACTIVE_LOW", PRIORITY, Z_PRIORITY_INTERACTIVE_LOW},
    {"Z_PRIORITY_DATA_HIGH", PRIORITY, Z_PRIORITY_DATA_HIGH},
    {"Z_PRIORITY_DATA", PRIORITY, Z_PRIORITY_DATA},
    {"Z_PRIORITY_DATA_LOW", PRIORITY, Z_PRIORITY_DATA_LOW},
    {"Z_PRIORITY_BACKGROUND", PRIORITY, Z_PRIORITY_BACKGROUND},
    {"Z_CONGESTION_CONTROL_BLOCK", CONGESTION, Z_CONGESTION_CONTROL_BLOCK},
    {"Z_CONGESTION_CONTROL_DROP", CONGESTION, Z_CONGESTION_CONTROL_DROP},
    {"Z_RELIABILITY_BEST_EFFORT", RELIABILITY, Z_RELIABILITY_BEST_EFFORT},
    {"Z_RELIABILITY_RELIABLE", RELIABILITY, Z_RELIABILITY_RELIABLE},
};

int main(int argc, char **argv) {
    if (argc < 3) { fprintf(stderr, "usage: probe <value> <endpoint>\n"); return 2; }
    size_t at = 0;
    while (at < sizeof VALUES / sizeof *VALUES && strcmp(VALUES[at].name, argv[1]) != 0) at++;
    if (at == sizeof VALUES / sizeof *VALUES) return 2;

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[2]) < 0) return 1;
    z_open_options_t alone;
    z_open_options_default(&alone);
    alone.auto_start_read_task = false;
    alone.auto_start_lease_task = false;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), &alone);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }

    z_put_options_t options;
    z_put_options_default(&options);
    switch (VALUES[at].of) {
        case PRIORITY: options.priority = (z_priority_t)VALUES[at].value; break;
        case CONGESTION: options.congestion_control = (z_congestion_control_t)VALUES[at].value; break;
        case RELIABILITY: options.reliability = (z_reliability_t)VALUES[at].value; break;
    }
    z_view_keyexpr_t key;
    if (z_view_keyexpr_from_str(&key, "wz/pico/option/value") < 0) return 1;
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, "asked");
    rc = z_put(z_loan(session), z_loan(key), z_move(payload), &options);
    printf("put=%d\n", (int)rc);
    z_drop(z_move(session));
    return rc < 0;
}
"#;

/// Three puts on [`KEY`] of one session that also subscribes to it, one of each locality, the one no
/// subscriber of the session is to hear first; then what the subscriber heard, in order. Built of the
/// arm whose sessions deliver to themselves, the one that has the option.
const LOCALITY: &str = r#"#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

static char said[4][32];
static atomic_int heard;

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)context;
    int at = atomic_load(&heard);
    if (at == 4) return;
    z_owned_string_t text;
    z_bytes_to_string(z_sample_payload(sample), &text);
    snprintf(said[at], sizeof said[at], "%.*s", (int)z_string_len(z_loan(text)), z_string_data(z_loan(text)));
    z_drop(z_move(text));
    atomic_store(&heard, at + 1);
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: probe <endpoint>\n"); return 2; }
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[1]) < 0) return 1;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), NULL);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }
    z_view_keyexpr_t key;
    if (z_view_keyexpr_from_str(&key, "wz/pico/option/value") < 0) return 1;
    z_owned_closure_sample_t callback;
    z_closure_sample(&callback, on_sample, NULL, NULL);
    z_owned_subscriber_t subscriber;
    rc = z_declare_subscriber(z_loan(session), &subscriber, z_loan(key), z_move(callback), NULL);
    if (rc < 0) { printf("subscribe=%d\n", (int)rc); return 1; }

    const struct { z_locality_t to; const char *payload; } PUTS[] = {
        {Z_LOCALITY_REMOTE, "to-the-remote"},
        {Z_LOCALITY_ANY, "to-any"},
        {Z_LOCALITY_SESSION_LOCAL, "to-this-session"},
    };
    for (size_t at = 0; at < 3; at++) {
        z_put_options_t options;
        z_put_options_default(&options);
        options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
        options.allowed_destination = PUTS[at].to;
        z_owned_bytes_t payload;
        z_bytes_copy_from_str(&payload, PUTS[at].payload);
        printf("put=%d\n", (int)z_put(z_loan(session), z_loan(key), z_move(payload), &options));
    }
    for (int turns = 0; atomic_load(&heard) < 2 && turns < 1000; turns++) z_sleep_ms(10);
    for (int at = 0; at < atomic_load(&heard); at++) printf("heard=%s\n", said[at]);
    z_drop(z_move(subscriber));
    z_drop(z_move(session));
    return 0;
}
"#;

/// One scout of the nodes the command line names, asked at the locator it gives.
const SCOUT: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

static const struct { const char *name; z_what_t what; } VALUES[] = {
    {"Z_WHAT_ROUTER", Z_WHAT_ROUTER},
    {"Z_WHAT_PEER", Z_WHAT_PEER},
    {"Z_WHAT_CLIENT", Z_WHAT_CLIENT},
    {"Z_WHAT_ROUTER_PEER", Z_WHAT_ROUTER_PEER},
    {"Z_WHAT_ROUTER_CLIENT", Z_WHAT_ROUTER_CLIENT},
    {"Z_WHAT_PEER_CLIENT", Z_WHAT_PEER_CLIENT},
    {"Z_WHAT_ROUTER_PEER_CLIENT", Z_WHAT_ROUTER_PEER_CLIENT},
};

static void on_hello(z_loaned_hello_t *hello, void *context) {
    (void)hello;
    (void)context;
}

int main(int argc, char **argv) {
    if (argc < 3) { fprintf(stderr, "usage: probe <value> <locator>\n"); return 2; }
    size_t at = 0;
    while (at < sizeof VALUES / sizeof *VALUES && strcmp(VALUES[at].name, argv[1]) != 0) at++;
    if (at == sizeof VALUES / sizeof *VALUES) return 2;

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MULTICAST_LOCATOR_KEY, argv[2]) < 0) return 1;
    z_scout_options_t options;
    memset(&options, 0, sizeof options);
    options.what = VALUES[at].what;
    options.timeout_ms = 50;
    z_owned_closure_hello_t closure;
    z_closure_hello(&closure, on_hello, NULL, NULL);
    z_result_t rc = z_scout(z_move(config), z_move(closure), &options);
    printf("scout=%d\n", (int)rc);
    return rc < 0;
}
"#;

/// An advanced publisher of the heartbeat mode the command line names and, in another session of the
/// same program, a subscriber to the publisher's key and one to its heartbeats. It publishes till one
/// of its puts is told of, by a heartbeat in the modes that have one, and then no more: a heartbeat
/// that states the number of the one before it is one no put asked for. Both sessions are peers: a
/// client of zenoh-pico's sends no publication till its peer declares the very key, which the
/// heartbeats' subscriber cannot, as the key holds the publisher's id.
const HEARTBEAT: &str = r#"#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

#define PERIOD_MS 20

static atomic_int samples, beats, again;

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    atomic_fetch_add(&samples, 1);
}

static void on_beat(z_loaned_sample_t *sample, void *context) {
    (void)context;
    static uint32_t last;
    uint32_t number;
    ze_deserializer_t reader = ze_deserializer_from_bytes(z_sample_payload(sample));
    if (ze_deserializer_deserialize_uint32(&reader, &number) < 0) return;
    if (atomic_load(&beats) > 0 && number == last) atomic_fetch_add(&again, 1);
    last = number;
    atomic_fetch_add(&beats, 1);
}

static z_result_t opened(z_owned_session_t *session, const char *mode, uint8_t key, const char *endpoint) {
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, mode) < 0) return -1;
    if (zp_config_insert(z_loan_mut(config), key, endpoint) < 0) return -1;
    return z_open(session, z_move(config), NULL);
}

static z_result_t heard_by(const z_loaned_session_t *session, z_owned_subscriber_t *subscriber, const char *on,
                           z_closure_sample_callback_t callback) {
    z_view_keyexpr_t key;
    z_result_t rc = z_view_keyexpr_from_str(&key, on);
    if (rc < 0) return rc;
    z_owned_closure_sample_t closure;
    z_closure_sample(&closure, callback, NULL, NULL);
    return z_declare_subscriber(session, subscriber, z_loan(key), z_move(closure), NULL);
}

int main(int argc, char **argv) {
    if (argc < 3) { fprintf(stderr, "usage: probe <value> <endpoint>\n"); return 2; }
    ze_advanced_publisher_heartbeat_mode_t mode;
    atomic_int *told = &beats;
    if (strcmp(argv[1], "ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE") == 0) {
        mode = ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE;
        told = &samples;
    } else if (strcmp(argv[1], "ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC") == 0) {
        mode = ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC;
    } else if (strcmp(argv[1], "ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC") == 0) {
        mode = ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC;
    } else {
        return 2;
    }

    z_owned_session_t peer, dialling;
    z_owned_subscriber_t of_samples, of_beats;
    z_result_t rc = opened(&peer, "peer", Z_CONFIG_LISTEN_KEY, argv[2]);
    if (rc == 0) rc = heard_by(z_loan(peer), &of_samples, "wz/pico/option/value", on_sample);
    if (rc == 0) rc = heard_by(z_loan(peer), &of_beats, "wz/pico/option/value/@adv/**", on_beat);
    if (rc == 0) rc = opened(&dialling, "peer", Z_CONFIG_CONNECT_KEY, argv[2]);
    if (rc < 0) { printf("world=%d\n", (int)rc); return 1; }

    ze_advanced_publisher_options_t options;
    ze_advanced_publisher_options_default(&options);
    options.sample_miss_detection.is_enabled = true;
    options.sample_miss_detection.heartbeat_mode = mode;
    options.sample_miss_detection.heartbeat_period_ms = PERIOD_MS;
    z_view_keyexpr_t key;
    if (z_view_keyexpr_from_str(&key, "wz/pico/option/value") < 0) return 1;
    ze_owned_advanced_publisher_t publisher;
    rc = ze_declare_advanced_publisher(z_loan(dialling), &publisher, z_loan(key), &options);
    printf("declare=%d\n", (int)rc);
    if (rc < 0) return 1;

    for (int puts = 0; atomic_load(told) == 0 && puts < 1000; puts++) {
        z_owned_bytes_t payload;
        z_bytes_copy_from_str(&payload, "sample");
        ze_advanced_publisher_put(ze_advanced_publisher_loan(&publisher), z_move(payload), NULL);
        z_sleep_ms(10);
    }
    if (mode == ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC) {
        for (int turns = 0; atomic_load(&again) == 0 && turns < 1000; turns++) z_sleep_ms(10);
    } else {
        z_sleep_ms(10 * PERIOD_MS);
    }
    printf("sampled=%d\nbeat=%d\nagain=%d\n", atomic_load(&samples) > 0, atomic_load(&beats) > 0,
           atomic_load(&again) > 0);
    ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&publisher));
    z_drop(z_move(dialling));
    z_drop(z_move(of_beats));
    z_drop(z_move(of_samples));
    z_drop(z_move(peer));
    return 0;
}
"#;

/// One program built on each library: the executable and the directory of the library it runs on.
struct Probes {
    _dir: tempfile::TempDir,
    on_wz: (PathBuf, PathBuf),
    on_pico: (PathBuf, PathBuf),
}

impl Probes {
    /// `source` compiled against the headers of `arm` and linked to wz's library of that arm and to
    /// zenoh-pico's.
    fn build(source: &str, arm: PicoHeaderArm) -> Self {
        // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class
        // off the resolver functions its call graph names.
        let reference = zenoh_pico_shared_library();
        assert!(
            reference.is_file(),
            "the reference libzenohpico.so vanished between resolution and use"
        );
        let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
        let (wz, pico_libdir, includes) = if arm == PicoHeaderArm::MultiThreaded {
            (
                wz_capi_pico_cdylib(),
                zenoh_pico_library_dir(),
                zenoh_pico_include_dirs(),
            )
        } else {
            assert_eq!(
                arm,
                PicoHeaderArm::Integration,
                "the one other arm with a library"
            );
            (
                arm.wz_cdylib(),
                zenoh_pico_integration_library_dir(),
                arm.include_dirs(),
            )
        };
        let built = |libdir: &Path, name: &str| {
            let out = dir.path().join(name);
            std::fs::create_dir_all(&out).expect("the build directory of one library");
            let src = out.join("probe.c");
            std::fs::write(&src, source).expect("write the probe source");
            compile_pico_source(&src, &out, &includes, libdir, name)
                .unwrap_or_else(|diag| panic!("the probe does not link against {name}\n{diag}"))
        };
        let wz_libdir = wz.parent().expect("cdylib has a parent").to_path_buf();
        Self {
            on_wz: (built(&wz_libdir, "wz_capi_pico"), wz_libdir),
            on_pico: (built(&pico_libdir, "zenohpico"), pico_libdir),
            _dir: dir,
        }
    }
}

/// The command of the program `on` one library with `args`.
fn command(on: &(PathBuf, PathBuf), args: &[&str]) -> Command {
    let mut command = Command::new(&on.0);
    command.args(args).env("LD_LIBRARY_PATH", &on.1);
    command
}

/// What the program `on` one library prints of `args`, run to its end.
fn printed(on: &(PathBuf, PathBuf), args: &[&str]) -> String {
    let run = command(on, args)
        .output_bounded()
        .unwrap_or_else(|why| panic!("cannot run {}: {why}", on.0.display()));
    let said = String::from_utf8_lossy(&run.stdout).into_owned();
    assert!(
        run.status.success(),
        "{} failed for {args:?}, and said:\n{said}",
        on.0.display()
    );
    said
}

/// What `told` reads of each of `values` on both libraries is one thing, and the values of the option
/// are as many things on zenoh-pico as they are.
fn each_value_is_told_alike<T: Debug>(
    probes: &Probes,
    values: &[&str],
    told: impl Fn(&(PathBuf, PathBuf), &str) -> T,
) {
    let mut on_pico = BTreeSet::new();
    for value in values {
        let said = |on| format!("{:02x?}", told(on, value));
        let (wz, pico) = (said(&probes.on_wz), said(&probes.on_pico));
        lines_agree(&[value, &wz], &[value, &pico]);
        on_pico.insert(pico);
    }
    assert_eq!(
        on_pico.len(),
        values.len(),
        "CONTROL: zenoh-pico tells the values of {values:?} apart: {on_pico:?}"
    );
}

/// wz printed what zenoh-pico did, `own`, which is what the option is for.
fn both_print(own: &str, wz: &str, pico: &str) {
    assert_eq!(pico, own, "CONTROL: zenoh-pico does what the option is for");
    lines_agree(
        &wz.lines().collect::<Vec<_>>(),
        &pico.lines().collect::<Vec<_>>(),
    );
}

/// The header of a transport Frame and its flag that the frame is sent reliably; the header of a Push.
const FRAME: u8 = 0x05;
const RELIABLE: u8 = 0x20;
const PUSH: u8 = 0x1d;
/// The bits of a header that name its message.
const ID: u8 = 0x1f;

/// Whether the Frame of the put on [`KEY`] in `said` is a reliable one, and the bytes of its Push,
/// which are the last of their batch.
fn push(said: &[u8]) -> (bool, Vec<u8>) {
    let mut rest = said;
    while let [low, high, behind @ ..] = rest {
        let (batch, after) = behind.split_at(usize::from(u16::from_le_bytes([*low, *high])));
        rest = after;
        let named = batch
            .windows(KEY.len())
            .position(|bytes| bytes == KEY.as_bytes());
        if let Some(at) = named {
            // Before the key stand the Push's header, the id 0 of a key written whole and its length.
            let start = at.checked_sub(3).expect("a Push's header before its key");
            assert_eq!(batch[0] & ID, FRAME, "a Push goes in a Frame");
            assert_eq!(batch[start] & ID, PUSH, "the put is a Push");
            return (batch[0] & RELIABLE != 0, batch[start..].to_vec());
        }
    }
    panic!("no batch names {KEY}: {said:02x?}");
}

/// A put of each priority, of each congestion control and of each reliability is the same Push in the
/// same kind of Frame on both libraries, and no two values of one option are the same. Turned red by
/// an option either library leaves out of the wire or writes as another value.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_puts_priority_congestion_control_and_reliability_are_one_on_the_wire() {
    let probes = Probes::build(PUT, PicoHeaderArm::MultiThreaded);
    let told = |on: &(PathBuf, PathBuf), value: &str| {
        let (status, printed, said) =
            run_dialling(|address| command(on, &[value, &format!("tcp/{address}")]));
        assert!(status.success(), "{value} failed, and said:\n{printed}");
        push(&said)
    };
    for values in [
        &[
            "Z_PRIORITY_REAL_TIME",
            "Z_PRIORITY_INTERACTIVE_HIGH",
            "Z_PRIORITY_INTERACTIVE_LOW",
            "Z_PRIORITY_DATA_HIGH",
            "Z_PRIORITY_DATA",
            "Z_PRIORITY_DATA_LOW",
            "Z_PRIORITY_BACKGROUND",
        ][..],
        &["Z_CONGESTION_CONTROL_BLOCK", "Z_CONGESTION_CONTROL_DROP"],
        &["Z_RELIABILITY_BEST_EFFORT", "Z_RELIABILITY_RELIABLE"],
    ] {
        each_value_is_told_alike(&probes, values, told);
    }
}

/// A put for the session's own subscribers reaches them and not the peer, one for the remote ones the
/// peer and not them, and one for any both, on both libraries. Turned red by either library sending a
/// put to a place its locality leaves out.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_puts_locality_says_whom_it_reaches_on_both_libraries() {
    let probes = Probes::build(LOCALITY, PicoHeaderArm::Integration);
    let told = |on: &(PathBuf, PathBuf)| {
        let (status, printed, said) =
            run_dialling(|address| command(on, &[&format!("tcp/{address}")]));
        assert!(status.success(), "the probe failed, and said:\n{printed}");
        let reached = ["to-the-remote", "to-any", "to-this-session"].map(|payload| {
            let sent = said
                .windows(payload.len())
                .any(|bytes| bytes == payload.as_bytes());
            format!("sent {payload}={sent}\n")
        });
        printed + &reached.concat()
    };
    both_print(
        "put=0\nput=0\nput=0\nheard=to-any\nheard=to-this-session\n\
         sent to-the-remote=true\nsent to-any=true\nsent to-this-session=false\n",
        &told(&probes.on_wz),
        &told(&probes.on_pico),
    );
}

/// A scout asks for the kinds of node the program named, in the same bytes on both libraries and in
/// others for each kind. Turned red by either library asking for another kind.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_scout_asks_for_the_kinds_the_program_named_on_both_libraries() {
    let probes = Probes::build(SCOUT, PicoHeaderArm::MultiThreaded);
    let told = |on: &(PathBuf, PathBuf), value: &str| {
        let asked = UdpSocket::bind("127.0.0.1:0").expect("a socket of the kernel's port");
        let port = asked
            .local_addr()
            .expect("the port the kernel chose")
            .port();
        let ended = printed(on, &[value, &format!("udp/127.0.0.1:{port}#iface=lo")]);
        // The program has ended, so what it asked is with the socket or was never sent.
        asked.set_nonblocking(true).expect("a socket that is asked");
        let mut scout = vec![0; 2048];
        let len = asked
            .recv(&mut scout)
            .unwrap_or_else(|why| panic!("{value} asked nothing ({why}), and said:\n{ended}"));
        scout.truncate(len);
        scout
    };
    each_value_is_told_alike(
        &probes,
        &[
            "Z_WHAT_ROUTER",
            "Z_WHAT_PEER",
            "Z_WHAT_CLIENT",
            "Z_WHAT_ROUTER_PEER",
            "Z_WHAT_ROUTER_CLIENT",
            "Z_WHAT_PEER_CLIENT",
            "Z_WHAT_ROUTER_PEER_CLIENT",
        ],
        told,
    );
}

/// An advanced publisher that has published tells its last number again and again, once, or never, as
/// its heartbeat mode says, on both libraries. Turned red by either library reading a mode as another.
/// The two sessions of the program meet in a network of the test's own.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn an_advanced_publishers_heartbeats_go_by_their_mode_on_both_libraries() {
    if enter_network(
        BASE_NETWORK,
        &libtest_name!(an_advanced_publishers_heartbeats_go_by_their_mode_on_both_libraries),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let probes = Probes::build(HEARTBEAT, PicoHeaderArm::MultiThreaded);
    for (mode, beat, again) in [
        ("ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_NONE", 0, 0),
        ("ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC", 1, 0),
        ("ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC", 1, 1),
    ] {
        let own = format!("declare=0\nsampled=1\nbeat={beat}\nagain={again}\n");
        let told = |on| printed(on, &[mode, "tcp/127.0.0.1:7447"]);
        both_print(&own, &told(&probes.on_wz), &told(&probes.on_pico));
    }
}
