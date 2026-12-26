// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.27 `api-compat-c` — the codes zenoh-c's doors answer for a key that holds no declaration, a
//! reply outside its query's key, and a write, an undeclaration or a liveliness get on a closed
//! session: one C program, compiled once, linked against wz's cdylib and against the real
//! `libzenohc.so`, the two stdouts compared.
//!
//! ## Why nothing here is written by hand
//!
//! Each of these codes was read off upstream into a comment and into a test, and the reading was
//! wrong: an undeclaration of a key no session declared answered success, a reply outside the
//! query's key the invalid-argument code, a liveliness get on a closed session the closed-session
//! code its sibling `z_get` answers. zenoh-c maps each of them from one `Err` of zenoh's
//! (`zenoh-c/src/keyexpr.rs` @ `match session.undeclare(kexpr).wait() {`, `zenoh-c/src/liveliness.rs` @
//! `crate::report_error!("Failed to subscribe to liveliness: {e}");`), and the reference library is
//! what answers here.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    assert_zenoh_c_arm_pairing, compile_zenoh_c_example, wz_capi_c_cdylib, zenoh_c_oracle,
    zenoh_c_shared_library, PortReservation,
};

const PROBE: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh.h"

static const char *KE = "wzrc/query/thing";

static void row(const char *what, z_result_t rc) { printf("%s.rc=%d\n", what, (int)rc); }

/* The queryable answers once inside its callback, inside and outside the query's key. */
static volatile int answered = 0;
static z_result_t reply_inside = 99;
static z_result_t reply_outside = 99;
static z_result_t reply_del_outside = 99;

static void on_query(z_loaned_query_t *query, void *ctx) {
    (void)ctx;
    if (answered) {
        return;
    }
    z_view_keyexpr_t outside;
    z_view_keyexpr_from_str(&outside, "wzrc/elsewhere/thing");
    z_owned_bytes_t body;
    z_bytes_copy_from_str(&body, "outside");
    reply_outside = z_query_reply(query, z_loan(outside), z_move(body), NULL);
    reply_del_outside = z_query_reply_del(query, z_loan(outside), NULL);
    z_owned_bytes_t inside;
    z_bytes_copy_from_str(&inside, "inside");
    reply_inside = z_query_reply(query, z_query_keyexpr(query), z_move(inside), NULL);
    answered = 1;
}

static volatile int replies = 0;
static volatile int get_dropped = 0;
static void on_reply(z_loaned_reply_t *reply, void *ctx) {
    (void)ctx;
    if (z_reply_is_ok(reply)) { replies++; }
}
static void on_get_drop(void *ctx) { (void)ctx; get_dropped++; }
static void on_token_reply(z_loaned_reply_t *reply, void *ctx) { (void)reply; (void)ctx; }
static void on_token_sample(z_loaned_sample_t *sample, void *ctx) { (void)sample; (void)ctx; }

/* A liveliness token and a liveliness subscriber on `ke`, each let go of again. */
static void declare_live(const z_loaned_session_t *s, const z_loaned_keyexpr_t *ke,
                         z_result_t *token_rc, z_result_t *subscriber_rc) {
    z_owned_liveliness_token_t token;
    *token_rc = z_liveliness_declare_token(s, &token, ke, NULL);
    z_owned_closure_sample_t closure;
    z_closure(&closure, on_token_sample, NULL, NULL);
    z_owned_subscriber_t subscriber;
    *subscriber_rc = z_liveliness_declare_subscriber(s, &subscriber, ke, z_move(closure), NULL);
    z_drop(z_move(subscriber));
    z_drop(z_move(token));
}

static z_result_t put_on(const z_loaned_session_t *s, const z_loaned_keyexpr_t *ke) {
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, "rc");
    return z_put(s, ke, z_move(payload), NULL);
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) { fprintf(stderr, "usage: probe <listen-endpoint>\n"); return 2; }
    z_owned_config_t config;
    if (z_config_default(&config) != Z_OK) { printf("config=FAILED\n"); return 1; }
    if (zc_config_insert_json5(z_config_loan_mut(&config),
                               "scouting/multicast/enabled", "false") != Z_OK) {
        printf("config.scouting=FAILED\n"); return 1;
    }
    char listen[256];
    snprintf(listen, sizeof listen, "[\"%s\"]", argv[1]);
    if (zc_config_insert_json5(z_config_loan_mut(&config), "listen/endpoints", listen) != Z_OK) {
        printf("config.listen=FAILED\n"); return 1;
    }
    z_owned_session_t session;
    row("open", z_open(&session, z_move(config), NULL));

    /* Undeclarations: a key no session declared, a gravestone, and the session's own. */
    z_owned_keyexpr_t plain;
    z_keyexpr_from_str(&plain, "wzrc/plain");
    row("undeclare.plain", z_undeclare_keyexpr(z_loan(session), z_move(plain)));
    z_owned_keyexpr_t grave;
    z_internal_keyexpr_null(&grave);
    row("undeclare.gravestone", z_undeclare_keyexpr(z_loan(session), z_move(grave)));
    z_view_keyexpr_t view;
    z_view_keyexpr_from_str(&view, "wzrc/declared");
    z_owned_keyexpr_t declared;
    row("declare", z_declare_keyexpr(z_loan(session), &declared, z_loan(view)));
    row("undeclare.own", z_undeclare_keyexpr(z_loan(session), z_move(declared)));

    /* Replies inside and outside the key of a query the session asks itself. */
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, KE);
    z_owned_closure_query_t on_query_closure;
    z_closure(&on_query_closure, on_query, NULL, NULL);
    z_owned_queryable_t queryable;
    row("queryable", z_declare_queryable(z_loan(session), &queryable, z_loan(ke),
                                         z_move(on_query_closure), NULL));
    z_owned_closure_reply_t reply_closure;
    z_closure(&reply_closure, on_reply, on_get_drop, NULL);
    z_get_options_t get_options;
    z_get_options_default(&get_options);
    get_options.timeout_ms = 5000;
    row("get", z_get(z_loan(session), z_loan(ke), "", z_move(reply_closure), &get_options));
    for (int i = 0; i < 500 && !get_dropped; i++) { z_sleep_ms(10); }
    printf("answered=%d\n", answered);
    row("reply.outside", reply_outside);
    row("reply_del.outside", reply_del_outside);
    row("reply.inside", reply_inside);
    printf("replies=%d get_dropped=%d\n", replies, get_dropped);
    z_drop(z_move(queryable));

    /* Writes, an undeclaration and the three liveliness calls on the closed session. */
    z_view_keyexpr_t pub_ke;
    z_view_keyexpr_from_str(&pub_ke, "wzrc/pub");
    z_owned_publisher_t publisher;
    row("publisher", z_declare_publisher(z_loan(session), &publisher, z_loan(pub_ke), NULL));
    z_view_keyexpr_t kept_view;
    z_view_keyexpr_from_str(&kept_view, "wzrc/kept");
    z_owned_keyexpr_t kept;
    row("declare.kept", z_declare_keyexpr(z_loan(session), &kept, z_loan(kept_view)));
    z_view_keyexpr_t live_ke;
    z_view_keyexpr_from_str(&live_ke, "wzrc/live");
    z_result_t token_rc = 99, subscriber_rc = 99;
    declare_live(z_loan(session), z_loan(live_ke), &token_rc, &subscriber_rc);
    row("liveliness_token.open", token_rc);
    row("liveliness_subscriber.open", subscriber_rc);
    row("close", z_close(z_loan_mut(session), NULL));
    row("undeclare.closed", z_undeclare_keyexpr(z_loan(session), z_move(kept)));
    row("put.closed", put_on(z_loan(session), z_loan(pub_ke)));
    row("delete.closed", z_delete(z_loan(session), z_loan(pub_ke), NULL));
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, "rc");
    row("publisher_put.closed", z_publisher_put(z_loan(publisher), z_move(payload), NULL));
    row("publisher_delete.closed", z_publisher_delete(z_loan(publisher), NULL));
    z_owned_closure_reply_t token_closure;
    z_closure(&token_closure, on_token_reply, NULL, NULL);
    row("liveliness_get.closed",
        z_liveliness_get(z_loan(session), z_loan(pub_ke), z_move(token_closure), NULL));
    declare_live(z_loan(session), z_loan(live_ke), &token_rc, &subscriber_rc);
    row("liveliness_token.closed", token_rc);
    row("liveliness_subscriber.closed", subscriber_rc);

    z_drop(z_move(publisher));
    z_drop(z_move(session));
    printf("done\n");
    return 0;
}
"#;

/// Compile the probe once, run it against each library on a port of its own, and return both
/// stdouts.
fn run_both_arms(include: &Path) -> (String, String) {
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let src_dir = dir.path().join("src");
    std::fs::create_dir_all(&src_dir).expect("probe source dir");
    std::fs::write(src_dir.join("wz_return_codes.c"), PROBE).expect("write the probe source");

    let lib = wz_capi_c_cdylib();
    let wz_libdir = lib.parent().expect("cdylib has a parent").to_path_buf();
    let on_wz = compile_zenoh_c_example(
        "wz_return_codes",
        dir.path(),
        include,
        &src_dir,
        &wz_libdir,
        "wz_capi_c",
    )
    .unwrap_or_else(|diag| {
        panic!(
            "§5.27 api-compat-c: the return-code probe does NOT link against wz's cdylib.\n{diag}"
        )
    });
    let reference = zenoh_c_shared_library();
    let libdir_ref = reference
        .parent()
        .expect("libzenohc.so has a parent")
        .to_path_buf();
    let ref_dir = dir.path().join("reference");
    std::fs::create_dir_all(&ref_dir).expect("reference build dir");
    let on_ref = compile_zenoh_c_example(
        "wz_return_codes",
        &ref_dir,
        include,
        &src_dir,
        &libdir_ref,
        "zenohc",
    )
    .unwrap_or_else(|diag| {
        panic!("the return-code probe does not link against the REAL libzenohc.so\n{diag}")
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
    let (ref_ok, ref_stdout) = run(&on_ref, &libdir_ref);
    let (wz_ok, wz_stdout) = run(&on_wz, &wz_libdir);
    assert!(
        ref_ok,
        "the REFERENCE arm failed, so this machine's oracle cannot serve as one here.\n{ref_stdout}"
    );
    assert!(
        wz_ok,
        "the return-code probe exited non-zero on wz's C ABI.\n\
         --- stdout on wz ---\n{wz_stdout}\n--- reference printed ---\n{ref_stdout}"
    );
    (wz_stdout, ref_stdout)
}

/// An undeclaration, a reply outside its query's key, and the writes, liveliness get, token and
/// liveliness subscriber of a closed session answer the codes the real zenoh-c answers. zenoh-c
/// names the closed session to a put and a query; a delete and the liveliness calls are told a
/// general failure.
// wz-proves: api-compat-c wz->zenoh-c partial
#[test]
#[ignore = "opens a session and reads a zenoh-c oracle; run by run-ci Layer C1cc \
            (which builds the matching ABI arm this needs)"]
fn refusals_answer_the_codes_libzenohc_answers() {
    let (include, _, _) = zenoh_c_oracle();
    assert_zenoh_c_arm_pairing(&include);
    let (wz_stdout, ref_stdout) = run_both_arms(&include);

    // The states the rows are about were reached on the reference: the session opened, the
    // queryable answered the get, and the close came before the closed rows.
    for needle in [
        "open.rc=0",
        "answered=1",
        "reply.inside.rc=0",
        "declare.kept.rc=0",
        "liveliness_token.open.rc=0",
        "liveliness_subscriber.open.rc=0",
        "close.rc=0",
        "done",
    ] {
        assert!(
            ref_stdout.lines().any(|l| l == needle),
            "the reference arm has no `{needle}` line, so this leg would measure the harness:\n\
             {ref_stdout}"
        );
    }
    assert_eq!(
        wz_stdout, ref_stdout,
        "§5.27 api-compat-c: wz's C ABI and libzenohc answer different codes.\n\
         --- wz ---\n{wz_stdout}--- libzenohc ---\n{ref_stdout}"
    );
}
