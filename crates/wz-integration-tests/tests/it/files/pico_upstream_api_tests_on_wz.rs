// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The rest of zenoh-pico's OWN public-API tests, built against the INTEGRATION header arm
//! (the configuration upstream's integration workflow builds them under: both session-local
//! switches and the admin space on), linked to wz's build of it, and run the way upstream's
//! CMake runs them.
//!
//! `pico_local_delivery_upstream_tests_on_wz` already holds two of the eighteen
//! `tests/z_api_*_test.c`; this file holds the other sixteen. Each program is upstream's text and
//! its own `assert`s are the oracle. What is reproduced from upstream's `CMakeLists.txt` and
//! `tests/api.sh` is the build and the run, not the verdict:
//!
//! * the programs that need no network (`null_drop`, `double_drop`, `bytes`, `encoding`) run
//!   alone, as upstream's `add_test` runs them;
//! * the ones under `BUILD_INTEGRATION` run beside a zenohd and are handed its locator as
//!   `argv[1]`, which is what `api.sh` does;
//! * `advanced_pubsub` and `callback_drop_on_undeclare` are linked with `tests/utils/tcp_proxy.c`
//!   and built with `Z_ADVANCED_PUBSUB_TEST_USE_TCP_PROXY`, as the CMake `if(UNIX)` arm does; the
//!   proxy is compiled through `proxy_peer_gone.c`, whose thread outlives a session that closed.
//!
//! Three programs are not run against wz, and each is held by a test of its own that says why.
//! They reach into zenoh-pico's PRIVATE layer: `_z_*` functions the library happens to export,
//! and the fields of its structs (`sample->payload`, a `_z_session_t` built by hand), which a
//! drop-in whose handles are opaque does not have. `*_reaches_pico_internals_wz_does_not_export`
//! pins the exact set of symbols each one cannot link without, so the day wz exports one the test
//! reds and the program moves to the run list.
//!
//! Under the control (`WZ_PICO_API_ORACLE=1`, which links the real library) the same three tests
//! hold what the real library does with the program, so the verdict that the reach is private
//! and not a defect of the program is a run and not a remembered measurement. `source_info` and
//! `admin_space` are `BUILD_INTEGRATION` targets and run beside a zenohd as `api.sh` runs them.
//! `timestamp` is not: upstream's `CMakeLists.txt` builds it under `BUILD_TESTING`, the arm that
//! also compiles the library itself with `Z_TEST_HOOKS=1`, and calls
//! `_z_timestamp_set_time_since_epoch_override`, which exists only in such a library. The
//! integration-arm library is configured from `examples/` with pico as a subproject, where that
//! block of pico's `CMakeLists.txt` does not run, so it lacks exactly that symbol and the control
//! pins it.
//!
//! `z_client_test`, upstream's client test (`routed.sh z_client_test` in its `CMakeLists.txt`),
//! runs here too: a hundred keys, subscribers, queryables and publishers on two sessions and ten
//! thousand gets issued without waiting, the most any of zenoh-pico's own tests holds at once,
//! which is what the session limits of this ABI are held to. It reads zenoh-pico's private layer
//! only for what it prints and for the lists it keeps its entities in, so those reads are replaced
//! by the public calls that mean the same, each one listed where they are stated
//! (`CLIENT_TEST_PUBLIC_API`), and the rest of its text is upstream's.
//!
//! `z_open_test`, upstream's test of its own open (an `add_test` of its `CMakeLists.txt`), runs
//! alone the same way: the connect timeouts, `exit_on_failure` both ways, a connect list that
//! falls through to the endpoint that answers, partial connectivity and a listener that comes up
//! late. It counts a session's peers off its private transport and states two listen locators
//! by a private call; the count is replaced by the public one, and the case no public call can
//! state is left out (`OPEN_TEST_PUBLIC_API`).
//!
//! `encoding` runs as upstream wrote it. Its `test_encoding_with_id` checks `e2` after it
//! dropped it, and the check holds because a dropped encoding keeps its id and lets go of its
//! schema, on wz as on zenoh-pico (`_z_encoding_clear`), and `e2`'s id is `zenoh/string`'s.
//!
//! A program built against a header arm that lacks its feature compiles to a stub `main` that
//! exits 0. That is a pass nothing ran, so it is refused here, two ways. Three stubs print
//! `Missing config token to build this test`, and the leg reds and names the token. Five routed
//! ones (`liveliness`, `matching`, `connectivity`, `queryable`, `source_info`) print nothing, so
//! a routed program is also required to call `z_open`, read off the executable with `nm`: every
//! routed body opens a session and no stub does.
//!
//! Every ignored name carries `zenohd` so Layer E's `--skip zenohd` sweep leaves the file to
//! Layer Z, which provisions the router, including the programs that need none: the file is one
//! lane.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_pico_program, spawn_zenohd_multicast_scouting_on_any_interface,
    zenoh_pico_integration_library_dir, PicoHeaderArm,
};

/// How long one upstream program gets. Several walk a matrix with a sleep per cell.
const RUN_BOUND: Duration = Duration::from_secs(400);

/// What upstream's CMake does differently for one target, and the one line of its text a leg
/// replaces.
#[derive(Default)]
struct Build {
    /// Whether upstream's TCP proxy is compiled in beside the test.
    tcp_proxy: bool,
    /// `-D` words upstream gives the target.
    defines: &'static [&'static str],
    /// `(found, replacement)` pairs, applied in order: each `found` must occur exactly once in
    /// the program as the pairs before it left it.
    corrections: &'static [(&'static str, &'static str)],
}

/// The `tests/utils/tcp_proxy.c` arm of upstream's `if(UNIX)`.
const WITH_TCP_PROXY: Build = Build {
    tcp_proxy: true,
    defines: &["Z_ADVANCED_PUBSUB_TEST_USE_TCP_PROXY"],
    corrections: &[],
};

/// `z_api_advanced_pubsub_test`, built as [`WITH_TCP_PROXY`] is, with every wait of the five cases whose
/// proxy drops the link's bytes a second long where upstream's is four; every other wait, every case
/// and every assert is upstream's.
///
/// Each of those cases puts a sample, waits, drops the link's bytes for two waits, with puts between
/// them, and expects the two peers to go on over the same link. With upstream's waits the last byte the
/// subscriber heard is four seconds older than the drop, which lasts eight, and the KeepAlives after it
/// skip each period another message was sent in, so the subscriber hears nothing for up to 12.7 s
/// (measured) of the 10 s lease its peer said. wz ends a link at the lease; zenoh-pico looks once a
/// lease and holds a silent peer for up to two (the cell `z_open 0 scene-dead-peer`), which is all
/// that keeps the link up there. Neither library's peer dials a link it lost again (the cell
/// `z_open 0 scene-lost-link-of-a-peer`), so past the lease the missed samples come from neither. With
/// waits of a second the silence is at most the two seconds to the puts amid the drop and the two
/// KeepAlive periods after them, 8.7 s.
const ADVANCED_PUBSUB_WITHIN_THE_LEASE: Build = Build {
    tcp_proxy: WITH_TCP_PROXY.tcp_proxy,
    defines: WITH_TCP_PROXY.defines,
    corrections: &[
        (
            r#"static void test_advanced_retransmission(void) {"#,
            r#"#undef TEST_SLEEP_MS
#define TEST_SLEEP_MS 1000
static void test_advanced_retransmission(void) {"#,
        ),
        (
            r#"static void test_advanced_local_pubsub(void) {"#,
            r#"#undef TEST_SLEEP_MS
#define TEST_SLEEP_MS 4000
static void test_advanced_local_pubsub(void) {"#,
        ),
    ],
};

/// `z_api_timestamp_test` is the one target upstream builds with its test hooks on.
const WITH_TEST_HOOKS: Build = Build {
    tcp_proxy: false,
    defines: &["Z_TEST_HOOKS=1"],
    corrections: &[],
};

/// `z_client_test` reads zenoh-pico's private layer for what it prints and for the lists it keeps
/// its entities in; each such read is replaced, one exact text at a time, by the public call that
/// means the same, and nothing else is touched: a hundred keys, subscribers, queryables and
/// publishers, every put and fragmented put, and the ten thousand gets run as upstream wrote them.
/// What is replaced, in upstream's order (lines of the pinned `tests/z_client_test.c`):
///
/// * the includes gain `<string.h>`, for the comparison below;
/// * the lists `pubs1`, `subs2`, `qles2` (`_z_list_t`, lines 42, 45-46, and their pushes and pops
///   at 197, 211, 222, 348-353, 358-363, 367-372) become arrays of `SET` with a length, popped
///   last first as the list was;
/// * `_z_string_equals` of two loaned strings (60, 90, 113) becomes `strings_equal`, the lengths
///   and the bytes compared, and the alias of 106 a `z_view_string_t`;
/// * a session's id printed through `_Z_RC_IN_VAL(..)->_local_zid` and `_z_id_to_string` (141-143,
///   153-155) becomes `z_info_zid` and `z_id_to_string`;
/// * a key printed through `z_loan(..)->_inner._keyexpr` (167-168, 180-181, 194-196, 244-246,
///   285-287, 378-379, 386-387) becomes `z_keyexpr_as_view_string`;
/// * an entity's id read off its private struct (`_entity_id`, `_id`; 194, 210, 220, 350, 360,
///   369) is dropped from the line that prints it: no public call of the integration arm names it,
///   and nothing reads it back.
///
/// `scripts/lib/pico_upstream_programs.py` reads this list from this file for its run of the same
/// program on the all-doors library, so each pair stays two raw strings (`lane_corrections` there
/// refuses any other form).
const CLIENT_TEST_PUBLIC_API: Build = Build {
    tcp_proxy: false,
    defines: &[],
    corrections: &[
        (
            r#"#include <stdlib.h>"#,
            r#"#include <stdlib.h>
#include <string.h>"#,
        ),
        (
            r#"_z_list_t *pubs1 = NULL;"#,
            r#"z_owned_publisher_t *pubs1[SET];
size_t pubs1_len = 0;

// wz: a key's text, a session's id and two strings compared through the public API, where upstream
// reads zenoh-pico's private strings and structs.
static int ke_len(const z_loaned_keyexpr_t *ke) {
    z_view_string_t s;
    z_keyexpr_as_view_string(ke, &s);
    return (int)z_string_len(z_loan(s));
}
static const char *ke_data(const z_loaned_keyexpr_t *ke) {
    z_view_string_t s;
    z_keyexpr_as_view_string(ke, &s);
    return z_string_data(z_loan(s));
}
static bool strings_equal(const z_loaned_string_t *a, const z_loaned_string_t *b) {
    return z_string_len(a) == z_string_len(b) && memcmp(z_string_data(a), z_string_data(b), z_string_len(a)) == 0;
}
static void print_zid(const char *what, const z_loaned_session_t *s) {
    z_id_t id = z_info_zid(s);
    z_owned_string_t text;
    z_id_to_string(&id, &text);
    printf("%s with PID: %.*s\n", what, (int)z_string_len(z_loan(text)), z_string_data(z_loan(text)));
    z_drop(z_move(text));
}"#,
        ),
        (
            r#"_z_list_t *subs2 = NULL;
_z_list_t *qles2 = NULL;"#,
            r#"z_owned_subscriber_t *subs2[SET];
size_t subs2_len = 0;
z_owned_queryable_t *qles2[SET];
size_t qles2_len = 0;"#,
        ),
        (
            r#"
    assert(_z_string_equals(z_loan(k_str), z_loan(res_str)));"#,
            r#"
    assert(strings_equal(z_loan(k_str), z_loan(res_str)));"#,
        ),
        (
            r#"        assert(_z_string_equals(z_loan(k_str), z_loan(res_str)));"#,
            r#"        assert(strings_equal(z_loan(k_str), z_loan(res_str)));"#,
        ),
        (
            r#"    _z_string_t res_str = _z_string_alias_str(res);"#,
            r#"    z_view_string_t res_str;
    z_view_string_from_str(&res_str, res);"#,
        ),
        (
            r#"    assert(_z_string_equals(z_loan(k_str), &res_str));"#,
            r#"    assert(strings_equal(z_loan(k_str), z_loan(res_str)));"#,
        ),
        (
            r#"    _z_string_t zid1 = _z_id_to_string(&(_Z_RC_IN_VAL(z_loan(s1))->_local_zid));
    printf("Session 1 with PID: %.*s\n", (int)_z_string_len(&zid1), _z_string_data(&zid1));
    _z_string_clear(&zid1);"#,
            r#"    print_zid("Session 1", z_loan(s1));"#,
        ),
        (
            r#"    _z_string_t zid2 = _z_id_to_string(&(_Z_RC_IN_VAL(z_loan(s2))->_local_zid));
    printf("Session 2 with PID: %.*s\n", (int)_z_string_len(&zid2), _z_string_data(&zid2));
    _z_string_clear(&zid2);"#,
            r#"    print_zid("Session 2", z_loan(s2));"#,
        ),
        (
            r#"        printf("Declared resource on session 1: %.*s\n", (int)z_string_len(&z_loan(expr)->_inner._keyexpr),
               z_string_data(&z_loan(expr)->_inner._keyexpr));"#,
            r#"        printf("Declared resource on session 1: %.*s\n", ke_len(z_loan(expr)), ke_data(z_loan(expr)));"#,
        ),
        (
            r#"        printf("Declared resource on session 2: %.*s\n", (int)z_string_len(&z_loan(expr)->_inner._keyexpr),
               z_string_data(&z_loan(expr)->_inner._keyexpr));"#,
            r#"        printf("Declared resource on session 2: %.*s\n", ke_len(z_loan(expr)), ke_data(z_loan(expr)));"#,
        ),
        (
            r#"        printf("Declared subscription on session 2: %ju %.*s\n", (uintmax_t)z_subscriber_loan(sub)->_entity_id,
               (int)z_string_len(&z_loan(rids2[i])->_inner._keyexpr),
               z_string_data(&z_loan(rids2[i])->_inner._keyexpr));
        subs2 = _z_list_push(subs2, sub);"#,
            r#"        printf("Declared subscription on session 2: %.*s\n", ke_len(z_loan(rids2[i])), ke_data(z_loan(rids2[i])));
        subs2[subs2_len++] = sub;"#,
        ),
        (
            r#"        printf("Declared queryable on session 2: %ju %i %s\n", (uintmax_t)qle->_val._entity_id, 0, s1_res);
        qles2 = _z_list_push(qles2, qle);"#,
            r#"        printf("Declared queryable on session 2: %i %s\n", 0, s1_res);
        qles2[qles2_len++] = qle;"#,
        ),
        (
            r#"            printf("Declared publisher on session 1: %zu\n", z_loan(*pub)->_id);"#,
            r#"            printf("Declared publisher on session 1\n");"#,
        ),
        (
            r#"        pubs1 = _z_list_push(pubs1, pub);"#,
            r#"        pubs1[pubs1_len++] = pub;"#,
        ),
        (
            r#"            printf("Wrote data from session 1: %.*s %zu b\t(%u/%u)\n",
                   (int)z_string_len(&z_loan(rids1[i])->_inner._keyexpr),
                   z_string_data(&z_loan(rids1[i])->_inner._keyexpr), len, n * SET + (i + 1), total);"#,
            r#"            printf("Wrote data from session 1: %.*s %zu b\t(%u/%u)\n",
                   ke_len(z_loan(rids1[i])), ke_data(z_loan(rids1[i])), len, n * SET + (i + 1), total);"#,
        ),
        (
            r#"                printf("Wrote fragment data from session 1: %.*s %zu b\t(%u/%u)\n",
                       (int)z_string_len(&z_loan(rids1[i])->_inner._keyexpr),
                       z_string_data(&z_loan(rids1[i])->_inner._keyexpr), len, n * SET + (i + 1), total);"#,
            r#"                printf("Wrote fragment data from session 1: %.*s %zu b\t(%u/%u)\n",
                       ke_len(z_loan(rids1[i])), ke_data(z_loan(rids1[i])), len, n * SET + (i + 1), total);"#,
        ),
        (
            r#"    while (pubs1) {
        z_owned_publisher_t *pub = _z_list_value(pubs1);
        printf("Undeclared publisher on session 2: %zu\n", z_loan(*pub)->_id);
        z_drop(z_move(*pub));
        pubs1 = _z_list_pop(pubs1, _z_noop_elem_free, NULL);
    }"#,
            r#"    while (pubs1_len > 0) {
        z_owned_publisher_t *pub = pubs1[--pubs1_len];
        printf("Undeclared publisher on session 2\n");
        z_drop(z_move(*pub));
    }"#,
        ),
        (
            r#"    while (subs2) {
        z_owned_subscriber_t *sub = _z_list_value(subs2);
        printf("Undeclared subscriber on session 2: %ju\n", (uintmax_t)sub->_val._entity_id);
        z_drop(z_move(*sub));
        subs2 = _z_list_pop(subs2, _z_noop_elem_free, NULL);
    }"#,
            r#"    while (subs2_len > 0) {
        z_owned_subscriber_t *sub = subs2[--subs2_len];
        printf("Undeclared subscriber on session 2\n");
        z_drop(z_move(*sub));
    }"#,
        ),
        (
            r#"    while (qles2) {
        z_owned_queryable_t *qle = _z_list_value(qles2);
        printf("Undeclared queryable on session 2: %ju\n", (uintmax_t)qle->_val._entity_id);
        z_drop(z_move(*qle));
        qles2 = _z_list_pop(qles2, _z_noop_elem_free, NULL);
    }"#,
            r#"    while (qles2_len > 0) {
        z_owned_queryable_t *qle = qles2[--qles2_len];
        printf("Undeclared queryable on session 2\n");
        z_drop(z_move(*qle));
    }"#,
        ),
        (
            r#"        printf("Undeclared resource on session 1: %.*s\n", (int)z_string_len(&z_loan(rids1[i])->_inner._keyexpr),
               z_string_data(&z_loan(rids1[i])->_inner._keyexpr));"#,
            r#"        printf("Undeclared resource on session 1: %.*s\n", ke_len(z_loan(rids1[i])), ke_data(z_loan(rids1[i])));"#,
        ),
        (
            r#"        printf("Undeclared resource on session 2: %.*s\n", (int)z_string_len(&z_loan(rids2[i])->_inner._keyexpr),
               z_string_data(&z_loan(rids2[i])->_inner._keyexpr));"#,
            r#"        printf("Undeclared resource on session 2: %.*s\n", ke_len(z_loan(rids2[i])), ke_data(z_loan(rids2[i])));"#,
        ),
    ],
};

/// `z_open_test` reads zenoh-pico's private layer in two places, each replaced, one exact text at a
/// time, and nothing else is touched: every open, timeout, `exit_on_failure`, partial
/// connectivity and late listener case runs as upstream wrote it. What is replaced (lines of the
/// pinned `tests/z_open_test.c`):
///
/// * `open_test_peer_count` (155-166) reads the session's unicast transport and the length of its
///   peer list under the transport's lock; it becomes a count of the ids `z_info_peers_zid` hands
///   back, which names the same peers for the peer sessions the program counts on;
/// * `test_open_multiple_listen_locators_are_rejected` (320-332) and its call in `main` (634) are
///   dropped: it states two listen locators by `_z_str_intmap_insert_push`, which no public call
///   can (`zp_config_insert` replaces a listen locator, `vendor/zenoh-pico/src/protocol/config.c` @
///   `if (key == Z_CONFIG_CONNECT_KEY) {`), so a program of the public API never opens such a
///   config.
///
/// `scripts/lib/pico_upstream_programs.py` reads this list from this file for its run of the same
/// program on the all-doors library, so each pair stays two raw strings.
const OPEN_TEST_PUBLIC_API: Build = Build {
    tcp_proxy: false,
    defines: &[],
    corrections: &[
        (
            r#"static size_t open_test_peer_count(z_owned_session_t *session) {
    _z_session_t *zs = _Z_RC_IN_VAL(&session->_rc);
    if (zs->_tp._type != _Z_TRANSPORT_UNICAST_TYPE) {
        return 0;
    }

    _z_transport_unicast_t *ztu = &zs->_tp._transport._unicast;
    _z_transport_peer_mutex_lock(&ztu->_common);
    size_t len = _z_transport_peer_unicast_slist_len(ztu->_peers);
    _z_transport_peer_mutex_unlock(&ztu->_common);
    return len;
}"#,
            r#"// wz: the session's peers counted through the public API, where upstream reads its transport.
static void open_test_count_peer(const z_id_t *id, void *arg) {
    (void)id;
    (*(size_t *)arg)++;
}

static size_t open_test_peer_count(z_owned_session_t *session) {
    size_t len = 0;
    z_owned_closure_zid_t counter;
    z_closure_zid(&counter, open_test_count_peer, NULL, &len);
    z_info_peers_zid(z_session_loan(session), z_move(counter));
    return len;
}"#,
        ),
        (
            r#"static void test_open_multiple_listen_locators_are_rejected(void) {
    printf("Running test_open_multiple_listen_locators_are_rejected() ...\n");

    z_owned_config_t c;
    z_config_default(&c);

    zp_config_insert(z_loan_mut(c), Z_CONFIG_MODE_KEY, "peer");
    _z_str_intmap_insert_push(z_loan_mut(c), Z_CONFIG_LISTEN_KEY, _z_str_clone(OPEN_TEST_UNUSED_LOCATOR_1));
    _z_str_intmap_insert_push(z_loan_mut(c), Z_CONFIG_LISTEN_KEY, _z_str_clone(OPEN_TEST_UNUSED_LOCATOR_2));

    z_owned_session_t s;
    ASSERT_ERR(z_open(&s, z_move(c), NULL), _Z_ERR_CONFIG_LOCATOR_INVALID);
}"#,
            r#""#,
        ),
        (
            r#"    test_open_multiple_listen_locators_are_rejected();
"#,
            r#""#,
        ),
    ],
};

/// A program compiled for the integration arm, and the directory that holds it.
struct Compiled {
    exe: PathBuf,
    _dir: tempfile::TempDir,
}

/// Compile upstream's `tests/<name>.c` against the integration arm and link it to wz's build of
/// it, or to the real library when `WZ_PICO_API_ORACLE` is set: the control that says whether a
/// red is wz's or the program's. `Err` carries the compiler's diagnostics.
fn compile_upstream_test(name: &str, build: &Build, against_wz: bool) -> Result<Compiled, String> {
    let tests_dir = wz_codegen_build::data_dir("vendor/zenoh-pico/tests");
    let upstream = tests_dir.join(format!("{name}.c"));
    assert!(
        upstream.is_file(),
        "upstream {} missing; run `git submodule update --init vendor/zenoh-pico`",
        upstream.display()
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled test");
    let src = if build.corrections.is_empty() {
        upstream
    } else {
        let mut text = std::fs::read_to_string(&upstream).expect("read the upstream program");
        for (found, replacement) in build.corrections {
            assert_eq!(
                text.matches(found).count(),
                1,
                "upstream {name}.c no longer has the text this leg corrects exactly once; the \
                 correction is stale:\n{found}"
            );
            text = text.replacen(found, replacement, 1);
        }
        let corrected = dir.path().join(format!("{name}.c"));
        std::fs::write(&corrected, text).expect("write the corrected program");
        corrected
    };
    let extra: Vec<PathBuf> = build
        .tcp_proxy
        .then(|| wz_codegen_build::data("crates/wz-capi-pico/tests/c/upstream/proxy_peer_gone.c"))
        .into_iter()
        .collect();
    let arm = PicoHeaderArm::Integration;
    let (libdir, link) = if against_wz {
        let cdylib = arm.wz_cdylib();
        (
            cdylib.parent().expect("cdylib has a parent").to_path_buf(),
            "wz_capi_pico",
        )
    } else {
        (zenoh_pico_integration_library_dir(), "zenohpico")
    };
    // `utils/assert_helpers.h` and `utils/tcp_proxy.h` are included relative to `tests/`.
    let mut includes: Vec<PathBuf> = arm.include_dirs().to_vec();
    includes.push(tests_dir);
    let exe = compile_pico_program(
        &src,
        &extra,
        build.defines,
        dir.path(),
        &includes,
        &libdir,
        link,
    )?;
    Ok(Compiled { exe, _dir: dir })
}

/// Whether this run links the real library (the control) rather than wz's build.
fn against_wz() -> bool {
    std::env::var_os("WZ_PICO_API_ORACLE").is_none()
}

/// Compile upstream's `tests/<name>.c`, run it (beside a zenohd when `routed`) and require a
/// clean exit that ran a case.
fn run_upstream_test(name: &str, build: &Build, routed: bool) {
    let compiled = compile_upstream_test(name, build, against_wz())
        .unwrap_or_else(|diag| panic!("upstream {name}.c does not link (integration arm)\n{diag}"));
    let out = if routed {
        assert!(
            opens_a_session(&compiled.exe),
            "upstream {name}.c compiled to a `main` that never calls `z_open`: the integration \
             arm lacks a switch its body is gated on, so nothing would run beside the router"
        );
        let (_router, port) = spawn_zenohd_multicast_scouting_on_any_interface(
            "zenohd for an upstream pico API test",
        );
        // `api.sh` runs `"$TESTBIN" "$LOCATOR"`; the programs that read it take `argv[1]`.
        run(&compiled.exe, Some(&format!("tcp/127.0.0.1:{port}")))
    } else {
        run(&compiled.exe, None)
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !text.contains("Missing config token to build this test"),
        "upstream {name}.c compiled to its stub `main`: the integration arm lacks a token it \
         needs, so nothing ran\n{text}"
    );
    assert!(
        out.status.success(),
        "upstream {name}.c failed ({}):\n{text}",
        out.status
    );
}

fn run(exe: &Path, locator: Option<&str>) -> std::process::Output {
    let mut cmd = Command::new(exe);
    if let Some(locator) = locator {
        cmd.arg(locator);
    }
    cmd.output_within(RUN_BOUND)
        .unwrap_or_else(|e| panic!("spawn {}: {e}", exe.display()))
}

/// Whether the program as compiled calls `z_open`. The silent stubs leave neither output nor
/// status to tell them from a body that ran; the executable's undefined symbols do.
fn opens_a_session(exe: &Path) -> bool {
    let out = Command::new("nm")
        .arg("--undefined-only")
        .arg(exe)
        .output_bounded()
        .unwrap_or_else(|e| panic!("spawn nm on {}: {e}", exe.display()));
    assert!(
        out.status.success(),
        "nm failed on {}:\n{}",
        exe.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    references_symbol(&String::from_utf8_lossy(&out.stdout), "z_open")
}

/// Whether `nm --undefined-only` output names `symbol`, by its exact name: `z_open_options_default`
/// is not `z_open`, and a versioned reference reads `NAME@VERSION`.
fn references_symbol(listing: &str, symbol: &str) -> bool {
    listing
        .lines()
        .filter_map(|line| line.split_whitespace().last())
        .any(|name| name.split('@').next() == Some(symbol))
}

/// The names a linker reports as `undefined reference to `NAME'`.
fn undefined_symbols(diag: &str) -> BTreeSet<String> {
    diag.lines()
        .filter_map(|line| {
            let rest = line.split("undefined reference to `").nth(1)?;
            Some(rest.trim_end_matches('\'').to_owned())
        })
        .collect()
}

/// Require that `name` cannot link for exactly the symbols `expected` names: against wz's build
/// when `against_wz`, against the real library of the integration arm otherwise.
fn assert_cannot_link(name: &str, build: &Build, against_wz: bool, expected: &[&str]) {
    let expected: BTreeSet<String> = expected.iter().map(|s| (*s).to_owned()).collect();
    match compile_upstream_test(name, build, against_wz) {
        Ok(_) if against_wz => panic!(
            "upstream {name}.c now links against wz: move it to the run list \
             (a routed test of its own) and delete its pin"
        ),
        Ok(_) => panic!(
            "upstream {name}.c now links against the real integration-arm library, so that \
             library carries what the pin says it lacks: run the program as this test's control \
             (`Control::RunsBesideAZenohd`) and delete the control's pin"
        ),
        Err(diag) => {
            let got = undefined_symbols(&diag);
            assert_eq!(
                got,
                expected,
                "upstream {name}.c cannot link against {} for a different set of symbols than \
                 the one pinned; a symbol now exported belongs off the list, a new one needs a \
                 reading\n{diag}",
                if against_wz { "wz" } else { "the real library" }
            );
        }
    }
}

/// What the control does with a program wz cannot link.
enum Control {
    /// The real library links it, and it runs beside a zenohd as `api.sh` runs it.
    RunsBesideAZenohd,
    /// The real library of the integration arm cannot link it either, for exactly these symbols.
    CannotLink(&'static [&'static str]),
}

/// A program wz cannot link: against wz, the pin of the private symbols `wz_lacks` names; under
/// the control, what `control` says the real library does with it.
fn pinned(name: &str, build: &Build, wz_lacks: &[&str], control: Control) {
    if against_wz() {
        assert_cannot_link(name, build, true, wz_lacks);
        return;
    }
    match control {
        Control::RunsBesideAZenohd => run_upstream_test(name, build, true),
        Control::CannotLink(lacks) => assert_cannot_link(name, build, false, lacks),
    }
}

/// One `#[test]` per upstream program that needs no router.
macro_rules! alone_upstream_tests {
    ($( $fn_name:ident => $prog:literal ; )+) => {$(
        // wz-proves: none -- upstream's own self-asserting test against wz; the router is the only foreign party
        #[test]
        #[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
        fn $fn_name() {
            run_upstream_test($prog, &Build::default(), false);
        }
    )+};
}

alone_upstream_tests! {
    upstreams_null_drop_test_passes_on_wz_in_the_zenohd_lane => "z_api_null_drop_test";
    upstreams_double_drop_test_passes_on_wz_in_the_zenohd_lane => "z_api_double_drop_test";
    upstreams_bytes_test_passes_on_wz_in_the_zenohd_lane => "z_api_bytes_test";
    upstreams_encoding_test_passes_on_wz_in_the_zenohd_lane => "z_api_encoding_test";
}

// The routed programs run beside a zenohd, and each one that scouts runs in a stack of the
// `multicast-loopback` network (`wz_codegen_build::enter_network`), which the test names itself so
// the lane that runs it is given one: such a program opens its sessions with a default config,
// which finds the router by scouting its multicast group, and the router answers with the
// locators of its non-loopback interfaces. The lane's own stack has `lo` alone.

/// The store fixtures a routed run reads, made before its stack is.
const ROUTED_FIXTURES: &[&str] = &[
    wz_codegen_build::ZENOHD_FIXTURE,
    wz_codegen_build::ZENOH_PICO_FIXTURE,
];

// wz-proves: none -- upstream's own self-asserting test against wz; the router is the only foreign party
#[test]
#[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
fn upstreams_alignment_test_passes_on_wz_beside_a_zenohd() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(upstreams_alignment_test_passes_on_wz_beside_a_zenohd),
        ROUTED_FIXTURES,
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    run_upstream_test("z_api_alignment_test", &Build::default(), true);
}

// wz-proves: none -- upstream's own self-asserting test against wz; the router is the only foreign party
#[test]
#[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
fn upstreams_liveliness_test_passes_on_wz_beside_a_zenohd() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(upstreams_liveliness_test_passes_on_wz_beside_a_zenohd),
        ROUTED_FIXTURES,
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    run_upstream_test("z_api_liveliness_test", &Build::default(), true);
}

// wz-proves: none -- upstream's own self-asserting test against wz; the router is the only foreign party
#[test]
#[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
fn upstreams_cancellation_test_passes_on_wz_beside_a_zenohd() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(upstreams_cancellation_test_passes_on_wz_beside_a_zenohd),
        ROUTED_FIXTURES,
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    run_upstream_test("z_api_cancellation_test", &Build::default(), true);
}

// wz-proves: none -- upstream's own self-asserting test against wz; the router is the only foreign party
#[test]
#[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
fn upstreams_matching_test_passes_on_wz_beside_a_zenohd() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(upstreams_matching_test_passes_on_wz_beside_a_zenohd),
        ROUTED_FIXTURES,
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    run_upstream_test("z_api_matching_test", &Build::default(), true);
}

// wz-proves: none -- upstream's own self-asserting test against wz; the router is the only foreign party
#[test]
#[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
fn upstreams_connectivity_test_passes_on_wz_beside_a_zenohd() {
    // It dials the locator it is handed and scouts for nothing, so the lane's stack serves it.
    run_upstream_test("z_api_connectivity_test", &Build::default(), true);
}

// wz-proves: none -- upstream's own self-asserting test against wz; the router is the only foreign party
#[test]
#[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
fn upstreams_queryable_test_passes_on_wz_beside_a_zenohd() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(upstreams_queryable_test_passes_on_wz_beside_a_zenohd),
        ROUTED_FIXTURES,
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    run_upstream_test("z_api_queryable_test", &Build::default(), true);
}

// wz-proves: none -- upstream's own self-asserting test against wz; the router is the only foreign party
#[test]
#[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
fn upstreams_advanced_pubsub_test_passes_on_wz_beside_a_zenohd() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            upstreams_advanced_pubsub_test_passes_on_wz_beside_a_zenohd
        ),
        ROUTED_FIXTURES,
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    run_upstream_test(
        "z_api_advanced_pubsub_test",
        &ADVANCED_PUBSUB_WITHIN_THE_LEASE,
        true,
    );
}

// wz-proves: none -- upstream's own self-asserting test against wz; the router is the only foreign party
#[test]
#[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
fn upstreams_callback_drop_on_undeclare_test_passes_on_wz_beside_a_zenohd() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            upstreams_callback_drop_on_undeclare_test_passes_on_wz_beside_a_zenohd
        ),
        ROUTED_FIXTURES,
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    run_upstream_test(
        "z_api_callback_drop_on_undeclare_test",
        &WITH_TCP_PROXY,
        true,
    );
}

// wz-proves: none -- upstream's own self-asserting test against wz; the router is the only foreign party
#[test]
#[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
fn upstreams_batching_test_passes_on_wz_beside_a_zenohd() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(upstreams_batching_test_passes_on_wz_beside_a_zenohd),
        ROUTED_FIXTURES,
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    run_upstream_test("z_api_batching_test", &Build::default(), true);
}

// wz-proves: none -- upstream's own self-asserting test against wz; the router is the only foreign party
#[test]
#[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
fn upstreams_client_test_passes_on_wz_beside_a_zenohd() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(upstreams_client_test_passes_on_wz_beside_a_zenohd),
        ROUTED_FIXTURES,
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    run_upstream_test("z_client_test", &CLIENT_TEST_PUBLIC_API, true);
}

// wz-proves: none -- upstream's own self-asserting test against wz, which needs no router
#[test]
#[ignore = "builds one of upstream's zenoh-pico API tests and runs it against wz; run by run-ci Layer Z"]
fn upstreams_open_test_passes_on_wz_in_the_zenohd_lane() {
    // Its sessions listen on and dial the loopback ports its text fixes, and none needs a router,
    // as upstream's `add_test` runs it.
    run_upstream_test("z_open_test", &OPEN_TEST_PUBLIC_API, false);
}

// wz-proves: none -- pins the set of pico-private symbols a program needs that wz does not export
#[test]
#[ignore = "compiles one of upstream's zenoh-pico API tests against wz; run by run-ci Layer Z"]
fn upstreams_source_info_test_reaches_pico_internals_wz_does_not_export_zenohd_lane() {
    // Under the control the real library's program runs beside a zenohd and scouts for it, as the
    // routed programs above do.
    if !against_wz()
        && wz_codegen_build::enter_network(
            "multicast-loopback",
            &wz_codegen_build::libtest_name!(
                upstreams_source_info_test_reaches_pico_internals_wz_does_not_export_zenohd_lane
            ),
            ROUTED_FIXTURES,
        ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    // It reads the payload by the private `_z_bytes_*` accessors, off the `_z_sample_t` it is
    // handed as a struct.
    pinned(
        "z_api_source_info_test",
        &Build::default(),
        &["_z_bytes_len", "_z_bytes_to_buf"],
        Control::RunsBesideAZenohd,
    );
}

// wz-proves: none -- pins the set of pico-private symbols a program needs that wz does not export
#[test]
#[ignore = "compiles one of upstream's zenoh-pico API tests against wz; run by run-ci Layer Z"]
fn upstreams_admin_space_test_reaches_pico_internals_wz_does_not_export_zenohd_lane() {
    // Under the control the real library's program runs beside a zenohd and scouts for it, as the
    // routed programs above do.
    if !against_wz()
        && wz_codegen_build::enter_network(
            "multicast-loopback",
            &wz_codegen_build::libtest_name!(
                upstreams_admin_space_test_reaches_pico_internals_wz_does_not_export_zenohd_lane
            ),
            ROUTED_FIXTURES,
        ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    // It builds its keyexprs and collects the replies with pico's private list, slist, string
    // and keyexpr helpers.
    pinned(
        "z_api_admin_space_test",
        &Build::default(),
        &[
            "_z_keyexpr_append_substr",
            "_z_list_find",
            "_z_list_free",
            "_z_list_len",
            "_z_list_push",
            "_z_slist_len",
            "_z_slist_next",
            "_z_slist_value",
            "_z_strstr",
        ],
        Control::RunsBesideAZenohd,
    );
}

// wz-proves: none -- pins the set of pico-private symbols a program needs that wz does not export
#[test]
#[ignore = "compiles one of upstream's zenoh-pico API tests against wz; run by run-ci Layer Z"]
fn upstreams_timestamp_test_reaches_pico_internals_wz_does_not_export_zenohd_lane() {
    // It builds a pico session struct itself and overrides pico's clock through a hook that
    // exists only in a library compiled with `Z_TEST_HOOKS`, which the integration-arm library
    // is not (see the module doc): the control lacks the hook and nothing else.
    pinned(
        "z_api_timestamp_test",
        &WITH_TEST_HOOKS,
        &[
            "_z_session_clear",
            "_z_session_generate_zid",
            "_z_session_init",
            "_z_timestamp_cmp",
            "_z_timestamp_ntp64_from_time",
            "_z_timestamp_set_time_since_epoch_override",
        ],
        Control::CannotLink(&["_z_timestamp_set_time_since_epoch_override"]),
    );
}

// wz-proves: none -- reads a fixed nm listing; nothing foreign is run
#[test]
fn the_session_check_reads_z_open_by_its_exact_name() {
    // A routed body as nm lists it, a versioned libc reference beside the library's.
    let body = "    U __libc_start_main@GLIBC_2.34\n    U z_open\n    U z_session_drop\n";
    assert!(references_symbol(body, "z_open"));
    // A versioned reference to the same name is the same symbol.
    assert!(references_symbol("    U z_open@WZ_1\n", "z_open"));
    // A silent stub: `main` takes its arguments and returns, so only libc is undefined.
    let stub = "    U __libc_start_main@GLIBC_2.34\n";
    assert!(!references_symbol(stub, "z_open"));
    // A longer name that starts with it is another symbol.
    assert!(!references_symbol(
        "    U z_open_options_default\n",
        "z_open"
    ));
    assert!(!references_symbol("", "z_open"));
}
