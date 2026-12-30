// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a get's replies of one key are consolidated, on wz's pico ABI and on the real
//! `libzenohpico.so`.
//!
//! zenoh-pico keeps one reply per key and drops a later one whose timestamp is not newer, by
//! the time alone (`vendor/zenoh-pico/src/session/query.c` @ `if (msg->_commons._timestamp.time <= pen_rep->_tstamp.time) {`).
//! wz's core keeps the first of a tie by the time alone as the `consolidation-tie` policy's
//! `first`, its default, so a NONE and a LATEST get on wz's pico ABI are answered as on
//! zenoh-pico. What each library hands a MONOTONIC get is stated of each: the cell
//! `Z_CONSOLIDATION_MODE_MONOTONIC 0 scene`.
//!
//! The probe makes that observable by replying to one get several times on ONE key with
//! timestamps it chooses (older, then equal, then newer), under each consolidation mode, and
//! prints what the get delivers in the order it arrives. Two more scenes run under MONOTONIC and
//! LATEST: two replies with no timestamp, which neither is later than the other, and stamped
//! replies with unstamped ones between them. The same probe is linked against both libraries, and
//! the two stdouts are held equal line by line but for the MONOTONIC deliveries of a scene that
//! has a stale reply.
//!
//! Two gets are ended by their deadline while their query is kept, so no Final ends them: a NONE get
//! is handed its reply as it comes on both libraries, which says the reply came before the deadline,
//! and a LATEST get, which holds its reply, ends with no call on zenoh-pico and is handed what it held
//! first on wz: the cell `z_get 0 scene-deadline-holding-a-reply`. Each then ends on zenoh-pico with
//! the drop of its closure alone, which a get answered whole ends with too, and on wz after one error
//! reply: the cell `z_get 0 scene-ended-before-every-final`. The last scene ends a get the same way by
//! its peer's leaving, the session it asked of dropped with the query kept.
//!
//! One more get is answered once more, by a reply stamped with an id of no set byte, which names no
//! clock: zenoh-pico cannot write such a timestamp
//! (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `_Z_DEBUG("Attempted to encode invalid ID 0");`),
//! so the reply call answers a failed send on both libraries, and the program that answers hears it.
//! The one that asks hears its get end as one answered whole on zenoh-pico, and on wz after one error
//! reply that says the answer was cut short: the cell `z_query_reply 0 scene-answer-short-of-a-reply`.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_pico_source, wz_capi_pico_cdylib, zenoh_pico_include_dirs, zenoh_pico_library_dir,
    zenoh_pico_shared_library, PortReservation,
};
use wz_integration_tests::two_libraries::{each_its_own, lines_agree, Answer, JudgedCell};

/// One get per consolidation mode, each answered by the same timestamped replies on one key.
const PROBE: &str = r#"#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "zenoh-pico.h"

static int open_session(z_owned_session_t *out, uint8_t key, const char *endpoint) {
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer") < 0) return -1;
    if (zp_config_insert(z_loan_mut(config), key, endpoint) < 0) return -1;
    if (z_open(out, z_move(config), NULL) < 0) return -1;
    if (zp_start_read_task(z_loan_mut(*out), NULL) < 0) return -1;
    if (zp_start_lease_task(z_loan_mut(*out), NULL) < 0) return -1;
    return 0;
}

/* A reply the queryable sends: its time, 0 for a reply with no timestamp, and its payload. */
typedef struct { uint64_t time; const char *body; } answer_t;
#define ANSWERS(rows) (rows), sizeof (rows) / sizeof (rows)[0]

/* The replies, in the order the queryable sends them: a first one, an older one, one at the
   same time as the first, and a newer one. */
static const answer_t STAMPED[] = {
    {200, "first"},
    {100, "older"},
    {200, "same-time"},
    {300, "newer"},
};
static const answer_t UNSTAMPED[] = {{0, "one"}, {0, "two"}};
static const answer_t MIXED[] = {
    {0, "none-1"},
    {200, "at-200"},
    {0, "none-2"},
    {100, "at-100"},
    {0, "none-3"},
    {300, "at-300"},
};

static void one_leg(const char *tag,
                    const z_loaned_session_t *cli,
                    const z_loaned_fifo_handler_query_t *qhandler,
                    const z_loaned_keyexpr_t *ke,
                    z_query_consolidation_t consolidation,
                    const answer_t *answers,
                    size_t count) {
    z_owned_closure_reply_t rclosure;
    z_owned_fifo_handler_reply_t rhandler;
    if (z_fifo_channel_reply_new(&rclosure, &rhandler, 16) < 0) {
        printf("%s.reply_channel=FAILED\n", tag);
        return;
    }
    z_get_options_t gopts;
    z_get_options_default(&gopts);
    gopts.consolidation = consolidation;
    z_result_t get_rc = z_get(cli, ke, "", z_move(rclosure), &gopts);
    printf("%s.get.rc=%d\n", tag, (int)get_rc);
    if (get_rc < 0) { return; }

    z_owned_query_t q;
    z_result_t q_rc = z_recv(qhandler, &q);
    printf("%s.query.recv.rc=%d\n", tag, (int)q_rc);
    if (q_rc != Z_OK) { return; }
    for (size_t i = 0; i < count; i++) {
        z_timestamp_t ts;
        memset(&ts, 0, sizeof ts);
        ts.valid = true;
        /* A source of its own: zenoh-pico cannot encode a timestamp whose id is zero and fails
           the reply that carries one. */
        ts.id.id[0] = 1;
        ts.time = answers[i].time;
        z_owned_bytes_t body;
        z_bytes_copy_from_str(&body, answers[i].body);
        z_query_reply_options_t ropts;
        z_query_reply_options_default(&ropts);
        ropts.timestamp = answers[i].time == 0 ? NULL : &ts;
        printf("%s.reply[%s].rc=%d\n", tag, answers[i].body,
               (int)z_query_reply(z_loan(q), ke, z_move(body), &ropts));
    }
    /* Dropping the query sends its final, which ends the get and closes the channel. */
    z_drop(z_move(q));

    int delivered = 0, unstamped = 0;
    z_owned_reply_t reply;
    while (z_recv(z_loan(rhandler), &reply) == Z_OK) {
        const z_loaned_reply_t *lr = z_loan(reply);
        if (z_reply_is_ok(lr)) {
            if (z_sample_timestamp(z_reply_ok(lr)) == NULL) { unstamped++; }
            z_owned_string_t s;
            z_bytes_to_string(z_sample_payload(z_reply_ok(lr)), &s);
            printf("%s.delivered[%d]=%.*s\n", tag, delivered,
                   (int)z_string_len(z_loan(s)), z_string_data(z_loan(s)));
            z_drop(z_move(s));
        } else {
            printf("%s.delivered[%d]=<error reply>\n", tag, delivered);
        }
        delivered++;
        z_drop(z_move(reply));
    }
    printf("%s.delivered=%d\n", tag, delivered);
    printf("%s.unstamped=%d\n", tag, unstamped);
    z_drop(z_move(rhandler));
}

/* What a get's closure was called with, in order, written by the library's thread. */
typedef struct { z_owned_mutex_t lock; char said[64]; } heard_t;

static void heard_adds(heard_t *heard, const char *word, size_t len) {
    z_mutex_lock(z_loan_mut(heard->lock));
    size_t at = strlen(heard->said);
    if (at + len + 2 <= sizeof heard->said) {
        heard->said[at] = ' ';
        memcpy(heard->said + at + 1, word, len);
        heard->said[at + 1 + len] = 0;
    }
    z_mutex_unlock(z_loan_mut(heard->lock));
}

static void heard_reply(z_loaned_reply_t *reply, void *arg) {
    if (!z_reply_is_ok(reply)) { heard_adds((heard_t *)arg, "error", 5); return; }
    z_owned_string_t s;
    z_bytes_to_string(z_sample_payload(z_reply_ok(reply)), &s);
    heard_adds((heard_t *)arg, z_string_data(z_loan(s)), z_string_len(z_loan(s)));
    z_drop(z_move(s));
}

static void heard_end(void *arg) { heard_adds((heard_t *)arg, "end", 3); }

static heard_t kept_legs[3];

/* Whether the closure of `heard` was called with `word` within `turns` looks. */
static bool heard_within(heard_t *heard, const char *word, int turns) {
    bool came = false;
    for (int turn = 0; turn < turns && !came; turn++) {
        z_sleep_ms(50);
        z_mutex_lock(z_loan_mut(heard->lock));
        came = strstr(heard->said, word) != NULL;
        z_mutex_unlock(z_loan_mut(heard->lock));
    }
    return came;
}

static void print_heard(const char *tag, heard_t *heard) {
    z_mutex_lock(z_loan_mut(heard->lock));
    printf("%s.heard=%s\n", tag, heard->said);
    z_mutex_unlock(z_loan_mut(heard->lock));
}

/* A get whose query, taken into `q`, is answered once and kept: whether it stands so. */
static bool kept_get(const char *tag,
                     const z_loaned_session_t *cli,
                     const z_loaned_fifo_handler_query_t *qhandler,
                     const z_loaned_keyexpr_t *ke,
                     z_query_consolidation_t consolidation,
                     heard_t *heard,
                     z_owned_query_t *q) {
    z_mutex_init(&heard->lock);
    z_owned_closure_reply_t rclosure;
    z_closure(&rclosure, heard_reply, heard_end, heard);
    z_get_options_t gopts;
    z_get_options_default(&gopts);
    gopts.consolidation = consolidation;
    gopts.timeout_ms = 3000;
    z_result_t get_rc = z_get(cli, ke, "", z_move(rclosure), &gopts);
    printf("%s.get.rc=%d\n", tag, (int)get_rc);
    if (get_rc < 0) { return false; }
    z_result_t q_rc = z_recv(qhandler, q);
    printf("%s.query.recv.rc=%d\n", tag, (int)q_rc);
    if (q_rc != Z_OK) { return false; }
    z_owned_bytes_t body;
    z_bytes_copy_from_str(&body, "held");
    printf("%s.reply.rc=%d\n", tag, (int)z_query_reply(z_loan(*q), ke, z_move(body), NULL));
    return true;
}

/* A get whose query is answered once and kept past the get's deadline, so no Final ends it: the
   calls of its closure, in order. The query is let go of after the end, and its Final adds none. */
static void deadline_leg(const char *tag,
                         const z_loaned_session_t *cli,
                         const z_loaned_fifo_handler_query_t *qhandler,
                         const z_loaned_keyexpr_t *ke,
                         z_query_consolidation_t consolidation) {
    static int used = 0;
    heard_t *heard = &kept_legs[used++];
    z_owned_query_t q;
    if (!kept_get(tag, cli, qhandler, ke, consolidation, heard, &q)) { return; }
    heard_within(heard, " end", 600);
    z_drop(z_move(q));
    z_sleep_ms(200);
    print_heard(tag, heard);
}

/* A reply stamped by an id of no set byte, which names no clock: what the reply call answers, and
   what the get hears. */
static void unnamed_clock_leg(const z_loaned_session_t *cli,
                              const z_loaned_fifo_handler_query_t *qhandler,
                              const z_loaned_keyexpr_t *ke) {
    z_owned_closure_reply_t rclosure;
    z_owned_fifo_handler_reply_t rhandler;
    if (z_fifo_channel_reply_new(&rclosure, &rhandler, 4) < 0) {
        printf("unnamed.reply_channel=FAILED\n");
        return;
    }
    z_get_options_t gopts;
    z_get_options_default(&gopts);
    gopts.consolidation = z_query_consolidation_none();
    z_result_t get_rc = z_get(cli, ke, "", z_move(rclosure), &gopts);
    printf("unnamed.get.rc=%d\n", (int)get_rc);
    if (get_rc < 0) { return; }

    z_owned_query_t q;
    z_result_t q_rc = z_recv(qhandler, &q);
    printf("unnamed.query.recv.rc=%d\n", (int)q_rc);
    if (q_rc != Z_OK) { return; }
    z_timestamp_t ts;
    memset(&ts, 0, sizeof ts);
    ts.valid = true;
    ts.time = 100;
    z_owned_bytes_t body;
    z_bytes_copy_from_str(&body, "unnamed");
    z_query_reply_options_t ropts;
    z_query_reply_options_default(&ropts);
    ropts.timestamp = &ts;
    printf("unnamed.reply.rc=%d\n", (int)z_query_reply(z_loan(q), ke, z_move(body), &ropts));
    z_drop(z_move(q));

    int delivered = 0;
    z_owned_reply_t reply;
    while (z_recv(z_loan(rhandler), &reply) == Z_OK) {
        const z_loaned_reply_t *lr = z_loan(reply);
        if (z_reply_is_ok(lr)) {
            printf("unnamed.delivered[%d]=<reply>\n", delivered);
        } else {
            z_owned_string_t s;
            z_bytes_to_string(z_reply_err_payload(z_reply_err(lr)), &s);
            printf("unnamed.delivered[%d]=error: %.*s\n", delivered,
                   (int)z_string_len(z_loan(s)), z_string_data(z_loan(s)));
            z_drop(z_move(s));
        }
        delivered++;
        z_drop(z_move(reply));
    }
    printf("unnamed.delivered=%d\n", delivered);
    z_drop(z_move(rhandler));
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: probe <endpoint>\n"); return 2; }

    z_owned_session_t srv;
    if (open_session(&srv, Z_CONFIG_LISTEN_KEY, argv[1]) < 0) { printf("open.srv=FAILED\n"); return 1; }
    z_view_keyexpr_t ke;
    if (z_view_keyexpr_from_str(&ke, "wz/pico/consolidate/one") < 0) { printf("keyexpr=FAILED\n"); return 1; }

    z_owned_closure_query_t qclosure;
    z_owned_fifo_handler_query_t qhandler;
    if (z_fifo_channel_query_new(&qclosure, &qhandler, 4) < 0) { printf("query_channel=FAILED\n"); return 1; }
    z_owned_queryable_t qable;
    if (z_declare_queryable(z_loan(srv), &qable, z_loan(ke), z_move(qclosure), NULL) < 0) {
        printf("declare_queryable=FAILED\n"); return 1;
    }

    z_owned_session_t cli;
    if (open_session(&cli, Z_CONFIG_CONNECT_KEY, argv[1]) < 0) { printf("open.cli=FAILED\n"); return 1; }

    /* Each constructor states the mode its leg is told by. */
    printf("modes=%d%d%d%d\n", z_query_consolidation_none().mode == Z_CONSOLIDATION_MODE_NONE,
           z_query_consolidation_monotonic().mode == Z_CONSOLIDATION_MODE_MONOTONIC,
           z_query_consolidation_latest().mode == Z_CONSOLIDATION_MODE_LATEST,
           z_query_consolidation_auto().mode == Z_CONSOLIDATION_MODE_AUTO);

    const z_loaned_session_t *c = z_loan(cli);
    const z_loaned_fifo_handler_query_t *h = z_loan(qhandler);
    const z_loaned_keyexpr_t *k = z_loan(ke);
    one_leg("none", c, h, k, z_query_consolidation_none(), ANSWERS(STAMPED));
    one_leg("monotonic", c, h, k, z_query_consolidation_monotonic(), ANSWERS(STAMPED));
    one_leg("latest", c, h, k, z_query_consolidation_latest(), ANSWERS(STAMPED));
    one_leg("auto", c, h, k, z_query_consolidation_auto(), ANSWERS(STAMPED));
    one_leg("monotonic-unstamped", c, h, k, z_query_consolidation_monotonic(), ANSWERS(UNSTAMPED));
    one_leg("latest-unstamped", c, h, k, z_query_consolidation_latest(), ANSWERS(UNSTAMPED));
    one_leg("monotonic-mixed", c, h, k, z_query_consolidation_monotonic(), ANSWERS(MIXED));
    one_leg("latest-mixed", c, h, k, z_query_consolidation_latest(), ANSWERS(MIXED));
    deadline_leg("none-at-deadline", c, h, k, z_query_consolidation_none());
    deadline_leg("latest-at-deadline", c, h, k, z_query_consolidation_latest());
    unnamed_clock_leg(z_loan(cli), z_loan(qhandler), z_loan(ke));

    /* A get answered once whose peer then leaves: its session is dropped with the query kept, once
       the get's closure had the reply. */
    heard_t *left = &kept_legs[2];
    z_owned_query_t q;
    bool kept = kept_get("none-at-links-end", c, h, k, z_query_consolidation_none(), left, &q)
                && heard_within(left, "held", 40);
    printf("none-at-links-end.kept=%d\n", kept);
    z_drop(z_move(qable));
    z_drop(z_move(srv));
    if (kept) {
        heard_within(left, " end", 600);
        z_drop(z_move(q));
        print_heard("none-at-links-end", left);
    }
    z_drop(z_move(qhandler));
    z_drop(z_move(cli));
    printf("done\n");
    return 0;
}
"#;

/// Compile once, link twice, run both, return the two stdouts.
fn run_both_arms() -> (String, String) {
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let src = dir.path().join("wz_pico_reply_consolidation.c");
    std::fs::write(&src, PROBE).expect("write the probe source");
    let includes = zenoh_pico_include_dirs();

    let cdylib = wz_capi_pico_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent").to_path_buf();
    let on_wz = compile_pico_source(&src, dir.path(), &includes, &wz_libdir, "wz_capi_pico")
        .unwrap_or_else(|diag| {
            panic!("the reply consolidation probe does not link against wz's pico cdylib\n{diag}")
        });

    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class
    // off the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let ref_libdir = zenoh_pico_library_dir();
    let ref_dir = dir.path().join("reference");
    std::fs::create_dir_all(&ref_dir).expect("reference build dir");
    let on_ref = compile_pico_source(&src, &ref_dir, &includes, &ref_libdir, "zenohpico")
        .unwrap_or_else(|diag| {
            panic!(
                "the reply consolidation probe does not link against the REAL \
                 libzenohpico.so\n{diag}"
            )
        });

    let run = |exe: &Path, libdir: &Path| -> (bool, String) {
        let port = PortReservation::pick();
        let out = Command::new(exe)
            .arg(format!("tcp/127.0.0.1:{}", port.port()))
            .env("LD_LIBRARY_PATH", libdir)
            .output_bounded()
            .unwrap_or_else(|why| panic!("spawn {}: {why}", exe.display()));
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let (wz_ok, wz_stdout) = run(&on_wz, &wz_libdir);
    let (ref_ok, ref_stdout) = run(&on_ref, &ref_libdir);
    assert!(
        ref_ok,
        "the REFERENCE arm failed, so this machine's oracle cannot serve as one here.\n{ref_stdout}"
    );
    assert!(
        wz_ok,
        "the wz arm exited non-zero. Its stdout up to the failure:\n{wz_stdout}"
    );
    (wz_stdout, ref_stdout)
}

/// The lines either arm prints when it reached the consolidation at all. Two arms that both
/// failed before the first get would otherwise diff clean. What each leg delivers is not
/// anchored: that is what the diff measures.
fn anchors() -> Vec<&'static str> {
    vec![
        "modes=1111",
        "none.get.rc=0",
        "none.query.recv.rc=0",
        "monotonic.get.rc=0",
        "monotonic.query.recv.rc=0",
        "latest.get.rc=0",
        "latest.query.recv.rc=0",
        "auto.get.rc=0",
        "auto.query.recv.rc=0",
        "monotonic-unstamped.query.recv.rc=0",
        "latest-unstamped.query.recv.rc=0",
        "monotonic-mixed.query.recv.rc=0",
        "latest-mixed.query.recv.rc=0",
        "none-at-deadline.reply.rc=0",
        "latest-at-deadline.reply.rc=0",
        "none-at-links-end.kept=1",
        "unnamed.get.rc=0",
        "unnamed.query.recv.rc=0",
        "unnamed.reply.rc=-100",
        "done",
    ]
}

fn assert_anchored(arm: &str, stdout: &str) {
    let lines: Vec<&str> = stdout.lines().collect();
    let missing: Vec<&str> = anchors()
        .into_iter()
        .filter(|want| !lines.contains(want))
        .collect();
    assert!(
        missing.is_empty(),
        "the {arm} arm is missing {} anchored line(s), so it never reached the state this \
         probe measures.\nmissing: {missing:?}\n--- stdout ---\n{stdout}",
        missing.len(),
    );
}

/// What the get of the leg `tag` delivers, in the order it arrives, as `stdout` prints it.
fn deliveries<'o>(stdout: &'o str, tag: &str) -> Vec<&'o str> {
    stdout
        .lines()
        .filter_map(|line| line.strip_prefix(tag)?.strip_prefix(".delivered["))
        .filter_map(|line| line.split_once('=').map(|(_, body)| body))
        .collect()
}

/// THE ADJUDICATOR: the replies a NONE and a LATEST get deliver, given an older, an equal and a
/// newer timestamp on one key, those of two unstamped replies in every mode, and what the call that
/// makes a reply stamped by no clock answers, are the same on wz's pico ABI and on the real
/// `libzenohpico.so`. Of stamped replies zenoh-pico hands a MONOTONIC get every one and wz those
/// later than the one before; an unstamped one is stale to neither, and leaves wz the time it had.
/// A LATEST get its deadline ends is handed the reply it held first on wz, and never on zenoh-pico. A
/// get that ends before its query's Final, by its deadline or by its peer's leaving, is told so by one
/// error reply on wz and by nothing on zenoh-pico; a get whose answer lacks a reply that could not be
/// written is told so the same way.
/// Each is stated here as it is: turned red by either library handing another set, or by any other
/// line that differs.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn reply_consolidation_delivers_identically_on_wz_and_libzenohpico() {
    zenoh_pico_shared_library();
    let (wz_stdout, ref_stdout) = run_both_arms();

    assert_anchored("REFERENCE", &ref_stdout);
    assert_anchored("wz", &wz_stdout);

    for (tag, on_pico, on_wz) in [
        (
            "monotonic",
            &["first", "older", "same-time", "newer"][..],
            &["first", "newer"][..],
        ),
        (
            "monotonic-mixed",
            &["none-1", "at-200", "none-2", "at-100", "none-3", "at-300"],
            &["none-1", "at-200", "none-2", "none-3", "at-300"],
        ),
    ] {
        each_its_own(
            &[JudgedCell::named("Z_CONSOLIDATION_MODE_MONOTONIC 0 scene")],
            Answer {
                said: deliveries(&ref_stdout, tag).as_slice(),
                own: on_pico,
            },
            Answer {
                said: deliveries(&wz_stdout, tag).as_slice(),
                own: on_wz,
            },
        );
    }
    each_its_own(
        &[JudgedCell::named(
            "z_query_reply 0 scene-answer-short-of-a-reply",
        )],
        Answer {
            said: deliveries(&ref_stdout, "unnamed"),
            own: vec![],
        },
        Answer {
            said: deliveries(&wz_stdout, "unnamed"),
            own: vec!["error: the answer was cut short"],
        },
    );
    assert_eq!(
        deliveries(&ref_stdout, "monotonic-unstamped"),
        ["one", "two"],
        "CONTROL: two replies of no time are both handed on, which the lines below hold wz to"
    );

    let heard = |stdout: &'_ str, tag: &str| -> Vec<String> {
        let said = stdout
            .lines()
            .find_map(|line| line.strip_prefix(tag)?.strip_prefix(".heard="));
        let calls = said.unwrap_or("nothing printed").split_whitespace();
        calls.map(String::from).collect()
    };
    let untold = JudgedCell::named("z_get 0 scene-ended-before-every-final");
    let held = JudgedCell::named("z_get 0 scene-deadline-holding-a-reply");
    for (tag, cells, on_pico, on_wz) in [
        (
            "none-at-deadline",
            &[untold][..],
            &["held", "end"][..],
            &["held", "error", "end"],
        ),
        (
            "latest-at-deadline",
            &[held, untold],
            &["end"],
            &["held", "error", "end"],
        ),
        (
            "none-at-links-end",
            &[untold],
            &["held", "end"],
            &["held", "error", "end"],
        ),
    ] {
        each_its_own(
            cells,
            Answer {
                said: heard(&ref_stdout, tag),
                own: on_pico.iter().map(|call| call.to_string()).collect(),
            },
            Answer {
                said: heard(&wz_stdout, tag),
                own: on_wz.iter().map(|call| call.to_string()).collect(),
            },
        );
    }

    let judged = [
        "monotonic.delivered",
        "monotonic-mixed.delivered",
        "unnamed.delivered",
        "none-at-deadline.heard",
        "latest-at-deadline.heard",
        "none-at-links-end.heard",
    ];
    let compared = |line: &&str| !judged.iter().any(|start| line.starts_with(start));
    let wz: Vec<&str> = wz_stdout.lines().filter(compared).collect();
    let reference: Vec<&str> = ref_stdout.lines().filter(compared).collect();
    lines_agree(&wz, &reference);
}
