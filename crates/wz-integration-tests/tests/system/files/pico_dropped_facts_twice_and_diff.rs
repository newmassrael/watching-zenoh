// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program states beside a message that zenoh-pico takes and does not send, on wz's pico ABI
//! and on the real `libzenohpico.so`: the cell `z_query_reply_del 0 scene-attachment`. Each program
//! sends the same fact where zenoh-pico does carry it too, so a line that differs is that fact
//! dropped and not a session that heard nothing.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library, PortReservation,
};
use wz_integration_tests::two_libraries::{each_its_own, lines_agree, Answer, JudgedCell};

use super::pico_node_lists_twice_and_diff::compiled;

/// What every program here opens its two sessions with, one that listens and one that dials it.
const PRELUDE: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

#define TRY(call) do { z_result_t rc_ = (call); if (rc_ < 0) { printf("%s=%d\n", #call, (int)rc_); return 1; } } while (0)

static z_result_t open_session(z_owned_session_t *out, uint8_t key, const char *endpoint) {
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer") < 0) return -1;
    if (zp_config_insert(z_loan_mut(config), key, endpoint) < 0) return -1;
    if (z_open(out, z_move(config), NULL) < 0) return -1;
    if (zp_start_read_task(z_loan_mut(*out), NULL) < 0) return -1;
    return zp_start_lease_task(z_loan_mut(*out), NULL);
}

static void say_attachment(const char *of, const z_loaned_sample_t *sample) {
    const z_loaned_bytes_t *attachment = z_sample_attachment(sample);
    if (attachment == NULL || z_bytes_is_empty(attachment)) { printf("%s.attachment=none\n", of); return; }
    z_owned_string_t text;
    z_bytes_to_string(attachment, &text);
    printf("%s.attachment=%.*s\n", of, (int)z_string_len(z_loan(text)), z_string_data(z_loan(text)));
    z_drop(z_move(text));
}
"#;

/// One get answered by a put and by a delete, an attachment beside each.
const REPLY_DEL: &str = r#"
int main(int argc, char **argv) {
    if (argc < 2) return 2;
    z_owned_session_t srv, cli;
    TRY(open_session(&srv, Z_CONFIG_LISTEN_KEY, argv[1]));
    z_view_keyexpr_t key, deleted;
    TRY(z_view_keyexpr_from_str(&key, "wz/pico/dropped/**"));
    TRY(z_view_keyexpr_from_str(&deleted, "wz/pico/dropped/deleted"));
    z_view_keyexpr_t put;
    TRY(z_view_keyexpr_from_str(&put, "wz/pico/dropped/put"));

    z_owned_closure_query_t asked;
    z_owned_fifo_handler_query_t queries;
    TRY(z_fifo_channel_query_new(&asked, &queries, 1));
    z_owned_queryable_t queryable;
    TRY(z_declare_queryable(z_loan(srv), &queryable, z_loan(key), z_move(asked), NULL));

    TRY(open_session(&cli, Z_CONFIG_CONNECT_KEY, argv[1]));
    z_owned_closure_reply_t answered;
    z_owned_fifo_handler_reply_t replies;
    TRY(z_fifo_channel_reply_new(&answered, &replies, 4));
    TRY(z_get(z_loan(cli), z_loan(key), "", z_move(answered), NULL));

    z_owned_query_t query;
    TRY(z_recv(z_loan(queries), &query));
    z_owned_bytes_t body, beside;
    z_bytes_copy_from_str(&body, "v");
    z_bytes_copy_from_str(&beside, "beside-put");
    z_query_reply_options_t with;
    z_query_reply_options_default(&with);
    with.attachment = z_move(beside);
    printf("put.rc=%d\n", (int)z_query_reply(z_loan(query), z_loan(put), z_move(body), &with));
    z_bytes_copy_from_str(&beside, "beside-del");
    z_query_reply_del_options_t del;
    z_query_reply_del_options_default(&del);
    del.attachment = z_move(beside);
    printf("del.rc=%d\n", (int)z_query_reply_del(z_loan(query), z_loan(deleted), &del));
    printf("del.attachment.spent=%d\n", !z_internal_check(beside));
    /* Letting go of the query ends the get, and so closes the channel read below. */
    z_drop(z_move(query));

    z_owned_reply_t reply;
    while (z_recv(z_loan(replies), &reply) == Z_OK) {
        if (z_reply_is_ok(z_loan(reply))) {
            const z_loaned_sample_t *sample = z_reply_ok(z_loan(reply));
            say_attachment(z_sample_kind(sample) == Z_SAMPLE_KIND_PUT ? "heard.put" : "heard.del", sample);
        }
        z_drop(z_move(reply));
    }
    z_drop(z_move(replies));
    z_drop(z_move(queryable));
    z_drop(z_move(queries));
    z_drop(z_move(cli));
    z_drop(z_move(srv));
    printf("done\n");
    return 0;
}
"#;

/// What `program` prints on each of the two libraries.
struct Said {
    wz: String,
    pico: String,
}

/// Runs `program`, behind [`PRELUDE`], on each library.
fn said_by_each(program: &str) -> Said {
    let dir = tempfile::tempdir().expect("tempdir for the compiled programs");
    let source = [PRELUDE, program].concat();
    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class off
    // the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let said = |libdir: &Path, library: &str| -> String {
        let exe = compiled(dir.path(), libdir, library, &source);
        let port = PortReservation::pick();
        let out = Command::new(&exe)
            .arg(format!("tcp/127.0.0.1:{}", port.port()))
            .env("LD_LIBRARY_PATH", libdir)
            .output_bounded()
            .unwrap_or_else(|why| panic!("spawn {}: {why}", exe.display()));
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success() && text.lines().any(|line| line == "done"),
            "the program on {library} did not reach its end ({}):\n{text}",
            out.status
        );
        text
    };
    let cdylib = wz_capi_pico_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent");
    Said {
        wz: said(wz_libdir, "wz_capi_pico"),
        pico: said(&zenoh_pico_library_dir(), "zenohpico"),
    }
}

/// The line of `stdout` that opens with `of`, without it.
fn line<'o>(stdout: &'o str, of: &str) -> &'o str {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix(of))
        .unwrap_or_else(|| panic!("no line opens with {of}:\n{stdout}"))
}

/// The two libraries answered `judged` apart as the cell `cell` says, and every other line alike.
#[track_caller]
fn hold(said: &Said, cell: JudgedCell, judged: &str, on_pico: &str, on_wz: &str) {
    each_its_own(
        &[cell],
        Answer {
            said: line(&said.pico, judged),
            own: on_pico,
        },
        Answer {
            said: line(&said.wz, judged),
            own: on_wz,
        },
    );
    fn beside<'o>(stdout: &'o str, judged: &str) -> Vec<&'o str> {
        stdout
            .lines()
            .filter(|line| !line.starts_with(judged))
            .collect()
    }
    lines_agree(&beside(&said.wz, judged), &beside(&said.pico, judged));
}

/// A reply that deletes carries the attachment it was given on wz; zenoh-pico takes the attachment
/// and sends the delete without it (the cell `z_query_reply_del 0 scene-attachment`). The put
/// reply's attachment arrives from both.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn an_attachment_of_z_query_reply_del_arrives_from_wz_alone() {
    zenoh_pico_shared_library();
    let said = said_by_each(REPLY_DEL);
    assert_eq!(line(&said.pico, "heard.put.attachment="), "beside-put");
    hold(
        &said,
        JudgedCell::named("z_query_reply_del 0 scene-attachment"),
        "heard.del.attachment=",
        "none",
        "beside-del",
    );
}
