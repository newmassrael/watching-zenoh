// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.27 `api-compat-pico` — the codes zenoh-pico's doors answer where a session is closed, has
//! no link, or holds nothing to read: one C driver, compiled against upstream's headers, linked to
//! the real `libzenohpico.so` and to wz's build, and the two stdouts compared line for line.
//!
//! ## Why nothing here is written by hand
//!
//! Each code below was once a reading of upstream written into a comment and then into a test,
//! and the reading was wrong: a closed session's put was said to find the transport cleared, a
//! unicast `zp_send_join` to answer success, `zp_read` on a session with no peer to answer success.
//! The test held wz to the comment. Here the reference library answers, in the same state, and
//! wz is held to what it answered.
//!
//! ## The state a closed session is compared in
//!
//! zenoh-pico's `z_close` marks the session closed and keeps its transport
//! (`vendor/zenoh-pico/src/session/utils.c` @ `z_result_t _z_session_close(_z_session_t *zn) {`),
//! while wz's close lets go of its links. The state zenoh-pico reaches with no link is the one its
//! lease task leaves when a link is lost: the transport closed and cleared
//! (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);`).
//! The reference arm reaches that state after its close by the same two internal calls, which the
//! library exports, so both arms' program-driven reads are asked about a closed session without a
//! link. A closed session's own put and delete are not compared: zenoh-pico's take the link its
//! close left up and answer success for a write the closed session lost, which wz refuses.
//!
//! ## The two drivers
//!
//! The multi-threaded driver is a client of a listening `wz-ap-demo`: a put, a delete (with
//! congestion controls the enum does not name too) and a publisher before the close, the
//! declarations, the publisher's writes and the three liveliness calls after it, and a close and
//! the undeclaration of a plain key and of a declared one through a dropped session. The program-driven
//! reads (`zp_read`, `zp_send_keep_alive`, `zp_send_join`) are built only in zenoh-pico's single-threaded configuration, and the reference library is the multi-threaded
//! one: there the driver opens the session with no task and calls the library's own bodies of
//! those three (`vendor/zenoh-pico/src/net/session.c` @ `z_result_t _zp_read(_z_session_t *zn, bool single_read) {`),
//! which the public doors call and nothing else (`vendor/zenoh-pico/src/api/api.c` @
//! `return _zp_read(_Z_RC_IN_VAL(zs), opt.single_read);`), against wz's single-threaded build.
//!
//! The third driver scouts and opens a client that scouts, over a config whose scouting timeout or
//! `what` is a text: the ones zenoh-pico's `strtoul` reads whole, and the ones it stops inside or
//! wraps. Its scouting locator is one neither library scouts on, so no window opens and nothing is
//! sent or waited for, whatever budget a text is read as.
//!
//! The reference arm's content is asserted before the equality: two drivers that failed alike
//! print equal lines.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, compile_pico_program, graceful_terminate,
    spawn_on_ephemeral_port, wz_ap_demo_binary_with, zenoh_pico_library_dir, PicoHeaderArm,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

/// The multi-threaded driver. `argv[1]` is the demo's endpoint.
const MT_DRIVER_SRC: &str = r#"
#include <stdio.h>
#include <string.h>
#include <zenoh-pico.h>

static void row(const char *what, z_result_t rc) { printf("%s rc=%d\n", what, (int)rc); }

static z_result_t put_on(const z_loaned_session_t *s, const z_loaned_keyexpr_t *ke) {
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, "rc");
    return z_put(s, ke, z_move(payload), NULL);
}

/* A put and a delete that state `congestion`, whatever the enum names. */
static z_result_t put_stating(const z_loaned_session_t *s, const z_loaned_keyexpr_t *ke, int congestion) {
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, "rc");
    z_put_options_t options;
    z_put_options_default(&options);
    options.congestion_control = (z_congestion_control_t)congestion;
    return z_put(s, ke, z_move(payload), &options);
}

static z_result_t delete_stating(const z_loaned_session_t *s, const z_loaned_keyexpr_t *ke, int congestion) {
    z_delete_options_t options;
    z_delete_options_default(&options);
    options.congestion_control = (z_congestion_control_t)congestion;
    return z_delete(s, ke, &options);
}

static z_result_t publisher_put(const z_owned_publisher_t *p) {
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, "rc");
    return z_publisher_put(z_loan(*p), z_move(payload), NULL);
}

/* An advanced publisher that keeps `samples` where `cached`, and beats by `mode` otherwise. */
static void advanced_stating(const char *what, const z_loaned_session_t *s, const z_loaned_keyexpr_t *ke, bool cached,
                             size_t samples, int mode) {
    ze_advanced_publisher_options_t options;
    ze_advanced_publisher_options_default(&options);
    options.cache.is_enabled = cached;
    options.cache.max_samples = samples;
    options.sample_miss_detection.is_enabled = !cached;
    options.sample_miss_detection.heartbeat_mode = (ze_advanced_publisher_heartbeat_mode_t)mode;
    options.sample_miss_detection.heartbeat_period_ms = 60000;
    ze_owned_advanced_publisher_t publisher;
    z_result_t rc = ze_declare_advanced_publisher(s, &publisher, ke, &options);
    printf("%s rc=%d made=%d\n", what, (int)rc, (int)ze_internal_advanced_publisher_check(&publisher));
    ze_advanced_publisher_drop(ze_advanced_publisher_move(&publisher));
}

static void on_token(z_loaned_sample_t *sample, void *ctx) { (void)sample; (void)ctx; }
static void on_token_reply(z_loaned_reply_t *reply, void *ctx) { (void)reply; (void)ctx; }

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) {
        printf("driver: usage: driver <endpoint>\n");
        return 2;
    }
    z_owned_config_t cfg;
    z_config_default(&cfg);
    zp_config_insert(z_loan_mut(cfg), Z_CONFIG_MODE_KEY, "client");
    zp_config_insert(z_loan_mut(cfg), Z_CONFIG_CONNECT_KEY, argv[1]);
    z_owned_session_t s;
    z_result_t rc = z_open(&s, z_move(cfg), NULL);
    row("open", rc);
    if (rc != Z_OK) {
        return 1;
    }

    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, "demo/rc/put");
    z_owned_keyexpr_t declared;
    row("declare-keyexpr", z_declare_keyexpr(z_loan(s), &declared, z_loan(ke)));
    z_owned_keyexpr_t kept;
    row("declare-kept", z_declare_keyexpr(z_loan(s), &kept, z_loan(ke)));
    row("put-open", put_on(z_loan(s), z_loan(ke)));
    row("delete-open", z_delete(z_loan(s), z_loan(ke), NULL));
    const int unnamed[] = {2, 3, 7};
    for (size_t i = 0; i < sizeof(unnamed) / sizeof(unnamed[0]); i++) {
        row("put-unnamed-congestion", put_stating(z_loan(s), z_loan(ke), unnamed[i]));
        row("delete-unnamed-congestion", delete_stating(z_loan(s), z_loan(ke), unnamed[i]));
    }
    advanced_stating("advanced-cache-of-one", z_loan(s), z_loan(ke), true, 1, 0);
    advanced_stating("advanced-cache-of-no-samples", z_loan(s), z_loan(ke), true, 0, 0);
    advanced_stating("advanced-periodic-heartbeat", z_loan(s), z_loan(ke), false, 1,
                     ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC);
    advanced_stating("advanced-unnamed-heartbeat-mode", z_loan(s), z_loan(ke), false, 1, 3);
    z_owned_publisher_t publisher;
    row("publisher-open", z_declare_publisher(z_loan(s), &publisher, z_loan(ke), NULL));

    rc = z_close(z_loan_mut(s), NULL);
    printf("close rc=%d closed=%d\n", (int)rc, (int)z_session_is_closed(z_loan(s)));

    /* A view key declares its prefix first, a declared one only the publisher's filter. */
    z_owned_publisher_t on_view;
    row("publisher-closed-view", z_declare_publisher(z_loan(s), &on_view, z_loan(ke), NULL));
    z_owned_publisher_t on_declared;
    row("publisher-closed-declared",
        z_declare_publisher(z_loan(s), &on_declared, z_loan(declared), NULL));
    row("publisher-put-closed", publisher_put(&publisher));
    row("publisher-delete-closed", z_publisher_delete(z_loan(publisher), NULL));
    z_owned_liveliness_token_t token;
    row("liveliness-token-closed", z_liveliness_declare_token(z_loan(s), &token, z_loan(ke), NULL));
    z_owned_closure_sample_t on_sample;
    z_closure(&on_sample, on_token, NULL, NULL);
    z_owned_subscriber_t tokens;
    row("liveliness-subscriber-closed",
        z_liveliness_declare_subscriber(z_loan(s), &tokens, z_loan(ke), z_move(on_sample), NULL));
    z_owned_closure_reply_t on_reply;
    z_closure(&on_reply, on_token_reply, NULL, NULL);
    row("liveliness-get-closed",
        z_liveliness_get(z_loan(s), z_loan(ke), z_move(on_reply), NULL));

    z_drop(z_move(publisher));
    z_drop(z_move(declared));
    z_drop(z_move(s));

    /* Through the session the drop left: a loan of no session. */
    row("close-dropped", z_close(z_loan_mut(s), NULL));
    z_owned_keyexpr_t plain;
    z_keyexpr_from_str(&plain, "demo/rc/plain");
    row("undeclare-plain-on-dropped", z_undeclare_keyexpr(z_loan(s), z_move(plain)));
    row("undeclare-declared-on-dropped", z_undeclare_keyexpr(z_loan(s), z_move(kept)));
    printf("DONE\n");
    return 0;
}
"#;

/// The program-driven reads. `argv[1]` is an endpoint, `argv[2]` `listen` (the driver listens and
/// nobody dials it) or `dial` (the driver is a client of a listening demo).
///
/// A listener nobody dialled is not read: zenoh-pico's unicast read takes the first peer of an
/// empty list, whose value is not null but the list's null plus the node header
/// (`vendor/zenoh-pico/src/collections/list.c` @
/// `void *_z_slist_value(const _z_slist_t *node) { return _z_slist_node_value(node); }`), so its
/// guard against no peer never holds and the read goes through that address
/// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `if (_z_unicast_client_read(ztu, curr_peer, &to_read)) {`). Upstream defines no answer there;
/// the reference library dies of it.
const ST_DRIVER_SRC: &str = r#"
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include <zenoh-pico.h>
#ifdef WZ_DRIVER_REFERENCE
#include "zenoh-pico/protocol/definitions/transport.h"
#include "zenoh-pico/transport/transport.h"
#endif

#if Z_FEATURE_MULTI_THREAD == 1
/* The bodies the single-threaded doors call (the module doc). */
static z_result_t drv_read(const z_loaned_session_t *s, bool single) {
    return _zp_read(_Z_RC_IN_VAL(s), single);
}
static z_result_t drv_keep_alive(const z_loaned_session_t *s) {
    return _zp_send_keep_alive(_Z_RC_IN_VAL(s));
}
static z_result_t drv_join(const z_loaned_session_t *s) { return _zp_send_join(_Z_RC_IN_VAL(s)); }
#else
static z_result_t drv_read(const z_loaned_session_t *s, bool single) {
    zp_read_options_t options;
    zp_read_options_default(&options);
    options.single_read = single;
    return zp_read(s, &options);
}
static z_result_t drv_keep_alive(const z_loaned_session_t *s) { return zp_send_keep_alive(s, NULL); }
static z_result_t drv_join(const z_loaned_session_t *s) { return zp_send_join(s, NULL); }
#endif

static void release_link(z_owned_session_t *s) {
#ifdef WZ_DRIVER_REFERENCE
    _z_session_t *zn = _Z_RC_IN_VAL(z_loan(*s));
    (void)_z_transport_close(&zn->_tp, _Z_CLOSE_GENERIC);
    _z_transport_clear(&zn->_tp);
#else
    (void)s;
#endif
}

static void row(const char *what, z_result_t rc) { printf("%s rc=%d\n", what, (int)rc); }

/* The first answer of a run of reads that is not success: what a read answers once the link holds
   nothing more, whatever the far end sent first. */
static void first_not_ok(const char *what, const z_loaned_session_t *s, bool single) {
    z_result_t rc = Z_OK;
    for (int i = 0; i < 80 && rc == Z_OK; i++) {
        rc = drv_read(s, single);
    }
    row(what, rc);
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) {
        printf("driver: usage: driver <endpoint> <listen|dial>\n");
        return 2;
    }
    bool dial = strcmp(argv[2], "dial") == 0;
    z_owned_config_t cfg;
    z_config_default(&cfg);
    if (dial) {
        zp_config_insert(z_loan_mut(cfg), Z_CONFIG_MODE_KEY, "client");
        zp_config_insert(z_loan_mut(cfg), Z_CONFIG_CONNECT_KEY, argv[1]);
    } else {
        zp_config_insert(z_loan_mut(cfg), Z_CONFIG_MODE_KEY, "peer");
        zp_config_insert(z_loan_mut(cfg), Z_CONFIG_LISTEN_KEY, argv[1]);
    }
    z_owned_session_t s;
#if Z_FEATURE_MULTI_THREAD == 1
    z_open_options_t open_options;
    z_open_options_default(&open_options);
    open_options.auto_start_read_task = false;
    open_options.auto_start_lease_task = false;
    z_result_t rc = z_open(&s, z_move(cfg), &open_options);
#else
    z_result_t rc = z_open(&s, z_move(cfg), NULL);
#endif
    row("open", rc);
    if (rc != Z_OK) {
        return 1;
    }

    if (dial) {
        row("join", drv_join(z_loan(s)));
        row("keep-alive", drv_keep_alive(z_loan(s)));
        first_not_ok("read-drained", z_loan(s), false);
        first_not_ok("read-single-drained", z_loan(s), true);
    } else {
        row("join", drv_join(z_loan(s)));
        row("keep-alive-listener", drv_keep_alive(z_loan(s)));
    }

    rc = z_close(z_loan_mut(s), NULL);
    printf("close rc=%d closed=%d\n", (int)rc, (int)z_session_is_closed(z_loan(s)));
    release_link(&s);
    row("read-closed", drv_read(z_loan(s), false));
    row("read-single-closed", drv_read(z_loan(s), true));
    row("keep-alive-closed", drv_keep_alive(z_loan(s)));
    row("join-closed", drv_join(z_loan(s)));
    z_drop(z_move(s));
    printf("DONE\n");
    return 0;
}
"#;

/// The scouting texts. Each case is a `z_scout` with no options, a `z_open` of a client with
/// nowhere to dial, and a `z_scout` whose options state both numbers, over a config that holds the
/// text; the line of a text no whole number of its key opens with `unreadable`.
const SCOUT_DRIVER_SRC: &str = r#"
#include <stdio.h>
#include <zenoh-pico.h>

typedef struct { int hellos; int drops; } seen_t;

static void hear(z_loaned_hello_t *hello, void *context) { (void)hello; ((seen_t *)context)->hellos++; }
static void let_go(void *context) { ((seen_t *)context)->drops++; }

typedef struct {
    const char *what; /* the line's first word */
    const char *name;
    uint8_t key;
    const char *text;
} case_t;

#define TIMEOUT Z_CONFIG_SCOUTING_TIMEOUT_KEY
#define ROLES Z_CONFIG_SCOUTING_WHAT_KEY
static const case_t CASES[] = {
    {"readable", "timeout-digits", TIMEOUT, "250"},
    {"readable", "timeout-empty", TIMEOUT, ""},
    {"readable", "timeout-spaces", TIMEOUT, "  "},
    {"readable", "timeout-white-space-before", TIMEOUT, " \t\n\v\f\r250"},
    {"readable", "timeout-space-after", TIMEOUT, "250 "},
    {"readable", "timeout-plus", TIMEOUT, "+250"},
    {"readable", "timeout-zeros", TIMEOUT, "0250"},
    {"readable", "timeout-most", TIMEOUT, "4294967295"},
    {"readable", "what-each", ROLES, "7"},
    {"readable", "what-none", ROLES, "0"},
    {"readable", "what-empty", ROLES, ""},
    {"readable", "what-space-before", ROLES, " 3"},
    {"readable", "what-zeros", ROLES, "003"},
    {"unreadable", "timeout-unit", TIMEOUT, "250ms"},
    {"unreadable", "timeout-word", TIMEOUT, "ms"},
    {"unreadable", "timeout-two", TIMEOUT, "2 50"},
    {"unreadable", "timeout-hex", TIMEOUT, "0x10"},
    {"unreadable", "timeout-sign", TIMEOUT, "+"},
    {"unreadable", "timeout-negative", TIMEOUT, "-1"},
    {"unreadable", "timeout-past-32-bits", TIMEOUT, "4294967296"},
    {"unreadable", "timeout-past-64-bits", TIMEOUT, "18446744073709551616"},
    {"unreadable", "what-trailing", ROLES, "3x"},
    {"unreadable", "what-word", ROLES, "router"},
    {"unreadable", "what-negative", ROLES, "-1"},
    {"unreadable", "what-past-a-byte", ROLES, "256"},
};

static void stating(z_owned_config_t *cfg, const case_t *c) {
    z_config_default(cfg);
    /* No scout of either library runs on a tcp locator, whose port here is none, so no window
       opens. */
    zp_config_insert(z_loan_mut(*cfg), Z_CONFIG_MULTICAST_LOCATOR_KEY, "tcp/224.0.0.224:0");
    if (zp_config_insert(z_loan_mut(*cfg), c->key, c->text) != Z_OK) {
        printf("insert-refused %s\n", c->name);
    }
}

static void scout(const char *line, const case_t *c, const z_scout_options_t *options) {
    seen_t seen = {0, 0};
    z_owned_config_t cfg;
    stating(&cfg, c);
    z_owned_closure_hello_t closure;
    z_closure(&closure, hear, let_go, &seen);
    z_result_t rc = z_scout(z_move(cfg), z_move(closure), options);
    printf("%s %s rc=%d hellos=%d drops=%d\n", line, c->name, (int)rc, seen.hellos, seen.drops);
}

int main(void) {
    z_scout_options_t options = {0};
    options.timeout_ms = 1;
    options.what = Z_WHAT_ROUTER;
    for (size_t i = 0; i < sizeof(CASES) / sizeof(CASES[0]); i++) {
        const case_t *c = &CASES[i];
        char line[32];
        snprintf(line, sizeof(line), "%s-scout", c->what);
        scout(line, c, NULL);
        z_owned_config_t cfg;
        stating(&cfg, c);
        z_owned_session_t s;
        z_result_t rc = z_open(&s, z_move(cfg), NULL);
        printf("%s-open %s rc=%d live=%d\n", c->what, c->name, (int)rc, (int)z_internal_check(s));
        if (rc == Z_OK) {
            z_drop(z_move(s));
        }
        scout("options-scout", c, &options);
    }
    printf("DONE\n");
    return 0;
}
"#;

/// Compile `source` in `dir` against `includes`, linked to `link` in `libdir`; the reference arm is
/// compiled with `WZ_DRIVER_REFERENCE`, which reaches the library's internal transport calls.
fn compile_arm(
    dir: &Path,
    source: &str,
    includes: &[PathBuf],
    libdir: &Path,
    link: &str,
    reference: bool,
) -> PathBuf {
    std::fs::create_dir_all(dir).expect("the arm's build dir");
    let src = dir.join("wz_pico_return_codes.c");
    std::fs::write(&src, source).expect("write the driver source");
    let defines: &[&str] = if reference {
        &["WZ_DRIVER_REFERENCE"]
    } else {
        &[]
    };
    compile_pico_program(&src, &[], defines, dir, includes, libdir, link).unwrap_or_else(|diag| {
        panic!(
            "the return-code driver does not build against {link} in {}:\n{diag}",
            libdir.display()
        )
    })
}

/// A demo listening over the link `scheme` names, its endpoint, and its guard; `label` names it
/// in a failure.
fn listening_demo(
    label: &str,
    scheme: &str,
) -> (wz_integration_tests::common::ChildGuard, File, String) {
    let demo = wz_ap_demo_binary_with(&["engine-coop"]);
    assert_demo_binary_newer_than_sources(&demo);
    let stderr = tempfile::tempfile().expect("the demo's stderr");
    // A bare address is the demo's TCP listen, as every other leg of the demo states it.
    let listen = if scheme == "tcp" {
        "127.0.0.1:0".to_owned()
    } else {
        format!("{scheme}/127.0.0.1:0")
    };
    let (guard, log, port) = spawn_on_ephemeral_port(
        &demo,
        &["--listen", listen.as_str(), "--key", "demo/rc/**"],
        "listening on 127.0.0.1:",
        label,
        stderr,
    );
    (guard, log, format!("{scheme}/127.0.0.1:{port}"))
}

/// Run `driver` with `args` and return what it printed; `arm` names it in a failure.
fn run_driver(driver: &Path, args: &[&str], arm: &str) -> String {
    let out = Command::new(driver)
        .args(args)
        .output_bounded()
        .unwrap_or_else(|e| panic!("{arm}: run the driver: {e}"));
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{arm}: the driver exited {:?}\n--- stdout ---\n{stdout}\n--- stderr ---\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
}

/// The driver against a demo of its own listening over `scheme`, the demo stopped once the driver
/// returned.
fn run_against_demo(driver: &Path, mode: Option<&str>, scheme: &str, arm: &str) -> String {
    let (mut demo, _log, endpoint) = listening_demo(&format!("{arm} demo"), scheme);
    let mut args = vec![endpoint.as_str()];
    args.extend(mode);
    let stdout = run_driver(driver, &args, arm);
    graceful_terminate(demo.child_mut(), Duration::from_secs(5));
    stdout
}

/// Every line in `needles` is in the reference arm's output: the states the comparison is about
/// were reached there, so an equality is not one between two drivers that stopped early.
fn assert_reference_reached(reference: &str, needles: &[&str]) {
    for needle in needles {
        assert!(
            reference.lines().any(|l| l == *needle),
            "the REFERENCE arm has no `{needle}` line, so this leg would measure the harness \
             rather than wz:\n{reference}"
        );
    }
}

/// The lines of a driver's output that hold `named`, and the output without them.
fn apart(out: &str, named: &str) -> (Vec<String>, String) {
    let (apart, rest): (Vec<_>, Vec<_>) = out
        .lines()
        .map(str::to_owned)
        .partition(|line| line.contains(named));
    (apart, rest.join("\n"))
}

fn assert_arms_agree(wz: &str, reference: &str, what: &str) {
    assert_eq!(
        wz, reference,
        "wz answers {what} otherwise than the real zenoh-pico.\n--- wz ---\n{wz}\n--- reference ---\n{reference}"
    );
}

/// A put, a delete, a publisher's declaration and its writes, a liveliness token, subscriber and
/// get, a close and an undeclaration answer what zenoh-pico answers for an open session, a closed
/// one and a loan of no session. A put and a delete that state a congestion control its enum does
/// not name are the exception, held on each arm to that library's own code: zenoh-pico sends each
/// as DROP, and wz refuses it, `Z_EINVAL`, the cell `z_put 0 scene-unnamed-congestion` and the cell `z_delete 0 scene-unnamed-congestion`.
/// So are an advanced publisher of a cache of no samples, which both refuse, zenoh-pico with the
/// generic error once its publisher was declared and wz with `Z_EINVAL`, the cell
/// `ze_declare_advanced_publisher 0 scene-cache-of-no-samples`, and one of a heartbeat mode its enum
/// does not name, which zenoh-pico declares and beats nothing for, the cell
/// `ze_declare_advanced_publisher 0 scene-unnamed-heartbeat-mode`; one of one sample and one of a
/// mode it names are the CONTROL, alike on both.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "cc-compiles a driver against both libraries and runs each against a wz-ap-demo \
            listener; run by run-ci Layer E"]
fn a_closed_sessions_doors_answer_as_zenoh_pico_does() {
    let dir = tempfile::tempdir().expect("tempdir");
    let reference_lib = zenoh_pico_library_dir();
    let includes = PicoHeaderArm::MultiThreaded.include_dirs();
    let reference_driver = compile_arm(
        &dir.path().join("reference"),
        MT_DRIVER_SRC,
        &includes,
        &reference_lib,
        "zenohpico",
        true,
    );
    let cdylib = PicoHeaderArm::MultiThreaded.wz_cdylib();
    let wz_driver = compile_arm(
        &dir.path().join("wz"),
        MT_DRIVER_SRC,
        &includes,
        cdylib.parent().expect("the cdylib has a parent"),
        "wz_capi_pico",
        false,
    );
    let reference = run_against_demo(&reference_driver, None, "tcp", "reference");
    let wz = run_against_demo(&wz_driver, None, "tcp", "wz");

    assert_reference_reached(
        &reference,
        &[
            "open rc=0",
            "put-open rc=0",
            "advanced-cache-of-one rc=0 made=1",
            "advanced-periodic-heartbeat rc=0 made=1",
            "close rc=0 closed=1",
            "DONE",
        ],
    );
    let (reference_unnamed, reference) = apart(&reference, "-unnamed-congestion ");
    let (wz_unnamed, wz) = apart(&wz, "-unnamed-congestion ");
    let each = |code: &str| -> Vec<String> {
        (0..3)
            .flat_map(|_| ["put", "delete"])
            .map(|write| format!("{write}-unnamed-congestion rc={code}"))
            .collect()
    };
    each_its_own(
        &[
            JudgedCell::named("z_put 0 scene-unnamed-congestion"),
            JudgedCell::named("z_delete 0 scene-unnamed-congestion"),
        ],
        Answer {
            said: reference_unnamed,
            own: each("0"),
        },
        Answer {
            said: wz_unnamed,
            own: each("-75"),
        },
    );
    let (reference_of_none, reference) = apart(&reference, "-cache-of-no-samples ");
    let (wz_of_none, wz) = apart(&wz, "-cache-of-no-samples ");
    let of_none = |code: &str| vec![format!("advanced-cache-of-no-samples rc={code} made=0")];
    each_its_own(
        &[JudgedCell::named(
            "ze_declare_advanced_publisher 0 scene-cache-of-no-samples",
        )],
        Answer {
            said: reference_of_none,
            own: of_none("-128"),
        },
        Answer {
            said: wz_of_none,
            own: of_none("-75"),
        },
    );
    let (reference_mode, reference) = apart(&reference, "-unnamed-heartbeat-mode ");
    let (wz_mode, wz) = apart(&wz, "-unnamed-heartbeat-mode ");
    let of_mode = |answer: &str| vec![format!("advanced-unnamed-heartbeat-mode {answer}")];
    each_its_own(
        &[JudgedCell::named(
            "ze_declare_advanced_publisher 0 scene-unnamed-heartbeat-mode",
        )],
        Answer {
            said: reference_mode,
            own: of_mode("rc=0 made=1"),
        },
        Answer {
            said: wz_mode,
            own: of_mode("rc=-75 made=0"),
        },
    );
    assert_arms_agree(&wz, &reference, "a closed session's doors");
}

/// zenoh-pico's program-driven reads answer for a peer that nobody dialled (its join; not its
/// read, which upstream does not define: [`ST_DRIVER_SRC`]; and its KeepAlive, which zenoh-pico
/// writes on its listening socket and fails to, is each library's own, the cell
/// `z_open 0 scene-listener-keep-alive`), for a client whose link, a stream or one of datagrams,
/// holds nothing more, and for a closed session without its link, what zenoh-pico answers.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "cc-compiles a driver against both libraries (wz's single-threaded build) and runs \
            each as a listener and against a wz-ap-demo listener; run by run-ci Layer E"]
fn the_program_driven_reads_answer_as_zenoh_pico_does() {
    let dir = tempfile::tempdir().expect("tempdir");
    let reference_driver = compile_arm(
        &dir.path().join("reference"),
        ST_DRIVER_SRC,
        &PicoHeaderArm::MultiThreaded.include_dirs(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        true,
    );
    let cdylib = PicoHeaderArm::SingleThreaded.wz_cdylib();
    let wz_driver = compile_arm(
        &dir.path().join("wz"),
        ST_DRIVER_SRC,
        &PicoHeaderArm::SingleThreaded.include_dirs(),
        cdylib.parent().expect("the cdylib has a parent"),
        "wz_capi_pico",
        false,
    );

    // Nobody dials the listener: each arm on a port of its own.
    let listen = |driver: &Path, arm: &str| {
        let endpoint = format!("tcp/127.0.0.1:{}", wz_host_test_support::free_port());
        run_driver(driver, &[endpoint.as_str(), "listen"], arm)
    };
    let reference = listen(&reference_driver, "reference");
    let wz = listen(&wz_driver, "wz");
    assert_reference_reached(&reference, &["open rc=0", "close rc=0 closed=1", "DONE"]);
    let (reference_kept, reference) = apart(&reference, "keep-alive-listener ");
    let (wz_kept, wz) = apart(&wz, "keep-alive-listener ");
    let kept = |code: i32| vec![format!("keep-alive-listener rc={code}")];
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-listener-keep-alive")],
        Answer {
            said: reference_kept,
            own: kept(-100),
        },
        Answer {
            said: wz_kept,
            own: kept(0),
        },
    );
    assert_arms_agree(&wz, &reference, "a listener's program-driven reads");

    let reference = run_against_demo(&reference_driver, Some("dial"), "tcp", "reference");
    let wz = run_against_demo(&wz_driver, Some("dial"), "tcp", "wz");
    assert_reference_reached(&reference, &["open rc=0", "close rc=0 closed=1", "DONE"]);
    assert_arms_agree(&wz, &reference, "a client's program-driven reads");

    // A link of datagrams: a single read whose receive found none.
    let reference = run_against_demo(&reference_driver, Some("dial"), "udp", "reference");
    let wz = run_against_demo(&wz_driver, Some("dial"), "udp", "wz");
    assert_reference_reached(&reference, &["open rc=0", "close rc=0 closed=1", "DONE"]);
    assert_arms_agree(&wz, &reference, "a datagram client's program-driven reads");
}

/// What the lines of `out` that open with `line` answer, each without the name of its case.
fn answers_of(out: &str, line: &str) -> Vec<String> {
    out.lines()
        .filter_map(|said| said.strip_prefix(line)?.trim_start().split_once(' '))
        .map(|(_, answer)| answer.to_owned())
        .collect()
}

/// A scouting timeout or `what` that is text zenoh-pico's `strtoul` reads whole scouts and opens as
/// it does there, and one it stops inside or wraps is held on each arm to that library's own code:
/// zenoh-pico scouts for the number it made of the text, and wz refuses the text, `Z_EINVAL`, the
/// cell `z_scout 0 scene-unreadable-number` and the cell `z_open 0 scene-unreadable-number`. A
/// scout whose options state the two numbers reads neither text on either arm. No scout can ask on
/// the locator, so the driver waits for no window, and wz refuses each scout whose numbers it took
/// for that locator, the cell `z_scout 0 scene-locator-it-cannot-ask-on`: a code of its own, which
/// says that no number was refused.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "cc-compiles a driver against both libraries and runs each; run by run-ci Layer E"]
fn a_scouts_config_numbers_are_read_whole_or_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let includes = PicoHeaderArm::MultiThreaded.include_dirs();
    let reference_driver = compile_arm(
        &dir.path().join("reference"),
        SCOUT_DRIVER_SRC,
        &includes,
        &zenoh_pico_library_dir(),
        "zenohpico",
        true,
    );
    let cdylib = PicoHeaderArm::MultiThreaded.wz_cdylib();
    let wz_driver = compile_arm(
        &dir.path().join("wz"),
        SCOUT_DRIVER_SRC,
        &includes,
        cdylib.parent().expect("the cdylib has a parent"),
        "wz_capi_pico",
        false,
    );
    let reference = run_driver(&reference_driver, &[], "reference");
    let wz = run_driver(&wz_driver, &[], "wz");
    assert_reference_reached(
        &reference,
        &[
            "readable-scout timeout-digits rc=0 hellos=0 drops=1",
            "unreadable-scout timeout-unit rc=0 hellos=0 drops=1",
            "options-scout timeout-unit rc=0 hellos=0 drops=1",
            "DONE",
        ],
    );

    let unreadable = answers_of(&reference, "unreadable-scout").len();
    let each = |answer: &str| vec![answer.to_owned(); unreadable];
    // The window never opens, so zenoh-pico's scout answers success for the closure it let go of.
    each_its_own(
        &[JudgedCell::named("z_scout 0 scene-unreadable-number")],
        Answer {
            said: answers_of(&reference, "unreadable-scout"),
            own: each("rc=0 hellos=0 drops=1"),
        },
        Answer {
            said: answers_of(&wz, "unreadable-scout"),
            own: each("rc=-75 hellos=0 drops=1"),
        },
    );
    for line in ["readable-scout", "options-scout"] {
        let asked = answers_of(&reference, line).len();
        let each = |answer: &str| vec![answer.to_owned(); asked];
        each_its_own(
            &[JudgedCell::named(
                "z_scout 0 scene-locator-it-cannot-ask-on",
            )],
            Answer {
                said: answers_of(&reference, line),
                own: each("rc=0 hellos=0 drops=1"),
            },
            Answer {
                said: answers_of(&wz, line),
                own: each("rc=-91 hellos=0 drops=1"),
            },
        );
    }
    // zenoh-pico's open finds nobody, `_Z_ERR_SCOUT_NO_RESULTS`.
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-unreadable-number")],
        Answer {
            said: answers_of(&reference, "unreadable-open"),
            own: each("rc=-87 live=0"),
        },
        Answer {
            said: answers_of(&wz, "unreadable-open"),
            own: each("rc=-75 live=0"),
        },
    );
    // What is left is each open whose numbers are read whole: a look that finds nobody.
    let as_one = |out: &str| -> String {
        out.lines()
            .filter(|line| !line.starts_with("unreadable-") && !line.contains("-scout "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_arms_agree(
        &as_one(&wz),
        &as_one(&reference),
        "a scout's config numbers",
    );
}
