// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program states that zenoh-pico takes and tells nobody, or not every one its header names, on
//! wz's pico ABI and on the real `libzenohpico.so`: the cell `z_query_reply_del 0 scene-attachment`,
//! the cell `ze_advanced_publisher_put 0 scene-timestamp`, the cell
//! `ze_advanced_publisher_delete 0 scene-timestamp`, and a session's own liveliness tokens, the cell
//! `z_liveliness_declare_subscriber 0 scene-own-token`, the cell
//! `z_liveliness_get 0 scene-own-token` and the cell
//! `ze_advanced_subscriber_detect_publishers 0 scene-own-publisher`; and the data of a publisher
//! that started again, the cell `ze_declare_advanced_subscriber 0 scene-publisher-restarted`. Each
//! program states the same fact where zenoh-pico does tell it too, so a line that differs is that
//! fact dropped and not a session that heard nothing.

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
"#;

/// One get answered by a put and by a delete, an attachment beside each.
const REPLY_DEL: &str = r#"
static void say_attachment(const char *of, const z_loaned_sample_t *sample) {
    const z_loaned_bytes_t *attachment = z_sample_attachment(sample);
    if (attachment == NULL || z_bytes_is_empty(attachment)) { printf("%s.attachment=none\n", of); return; }
    z_owned_string_t text;
    z_bytes_to_string(attachment, &text);
    printf("%s.attachment=%.*s\n", of, (int)z_string_len(z_loan(text)), z_string_data(z_loan(text)));
    z_drop(z_move(text));
}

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

/// A put and a delete of a publisher and of an advanced one, a timestamp of the program's beside
/// each. The publishers listen and the subscriber dials them: zenoh-pico's publisher that dials
/// never comes to match the subscriber of the session it dialled.
const ADVANCED_TIMESTAMP: &str = r#"
static z_timestamp_t STATED;

static bool matches(z_result_t (*ask)(const void *, z_matching_status_t *), const void *publisher) {
    z_matching_status_t status = {false};
    for (int waited = 0; waited < 5000 && !status.matching; waited++) {
        if (ask(publisher, &status) < 0) return false;
        if (!status.matching) z_sleep_ms(1);
    }
    return status.matching;
}
static z_result_t ask_plain(const void *publisher, z_matching_status_t *status) {
    return z_publisher_get_matching_status((const z_loaned_publisher_t *)publisher, status);
}
static z_result_t ask_advanced(const void *publisher, z_matching_status_t *status) {
    return ze_advanced_publisher_get_matching_status((const ze_loaned_advanced_publisher_t *)publisher, status);
}

static int hear(const char *of, const z_loaned_fifo_handler_sample_t *samples) {
    z_owned_sample_t sample;
    TRY(z_recv(samples, &sample));
    const z_timestamp_t *stamp = z_sample_timestamp(z_loan(sample));
    bool stated = stamp != NULL && stamp->time == STATED.time && memcmp(&stamp->id, &STATED.id, sizeof stamp->id) == 0;
    printf("%s.timestamp=%s\n", of, stamp == NULL ? "none" : stated ? "stated" : "own");
    z_drop(z_move(sample));
    return 0;
}

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    z_owned_session_t srv, cli;
    TRY(open_session(&srv, Z_CONFIG_LISTEN_KEY, argv[1]));
    TRY(open_session(&cli, Z_CONFIG_CONNECT_KEY, argv[1]));
    TRY(z_timestamp_new(&STATED, z_loan(cli)));
    z_view_keyexpr_t key;
    TRY(z_view_keyexpr_from_str(&key, "wz/pico/dropped/timestamp"));
    z_owned_closure_sample_t heard;
    z_owned_fifo_handler_sample_t samples;
    TRY(z_fifo_channel_sample_new(&heard, &samples, 4));
    z_owned_subscriber_t subscriber;
    TRY(z_declare_subscriber(z_loan(cli), &subscriber, z_loan(key), z_move(heard), NULL));

    z_owned_publisher_t plain;
    TRY(z_declare_publisher(z_loan(srv), &plain, z_loan(key), NULL));
    printf("plain.matches=%d\n", matches(ask_plain, z_loan(plain)));
    z_owned_bytes_t body;
    z_bytes_copy_from_str(&body, "v");
    z_publisher_put_options_t put;
    z_publisher_put_options_default(&put);
    put.timestamp = &STATED;
    TRY(z_publisher_put(z_loan(plain), z_move(body), &put));
    if (hear("plain.put", z_loan(samples))) return 1;
    z_publisher_delete_options_t del;
    z_publisher_delete_options_default(&del);
    del.timestamp = &STATED;
    TRY(z_publisher_delete(z_loan(plain), &del));
    if (hear("plain.delete", z_loan(samples))) return 1;

    ze_owned_advanced_publisher_t advanced;
    TRY(ze_declare_advanced_publisher(z_loan(srv), &advanced, z_loan(key), NULL));
    printf("advanced.matches=%d\n", matches(ask_advanced, z_loan(advanced)));
    z_bytes_copy_from_str(&body, "v");
    ze_advanced_publisher_put_options_t advanced_put;
    ze_advanced_publisher_put_options_default(&advanced_put);
    advanced_put.put_options.timestamp = &STATED;
    TRY(ze_advanced_publisher_put(z_loan(advanced), z_move(body), &advanced_put));
    if (hear("advanced.put", z_loan(samples))) return 1;
    ze_advanced_publisher_delete_options_t advanced_del;
    ze_advanced_publisher_delete_options_default(&advanced_del);
    advanced_del.delete_options.timestamp = &STATED;
    TRY(ze_advanced_publisher_delete(z_loan(advanced), &advanced_del));
    if (hear("advanced.delete", z_loan(samples))) return 1;

    z_drop(z_move(advanced));
    z_drop(z_move(plain));
    z_drop(z_move(subscriber));
    z_drop(z_move(samples));
    z_drop(z_move(cli));
    z_drop(z_move(srv));
    printf("done\n");
    return 0;
}
"#;

/// A liveliness token of each session, and an advanced publisher of each, read by the session that
/// listens: by its subscriber, its get and its advanced subscriber. The other session's subscriber
/// hears the listening one's token first, so that token was told on the wire before it is looked for.
const OWN_TOKENS: &str = r#"
/* Whose the next liveliness sample is: "own" where its key holds `mark`, "peer" where it does not. */
static int whose(const char *of, const z_loaned_fifo_handler_sample_t *samples, const char *mark) {
    z_owned_sample_t sample;
    TRY(z_recv(samples, &sample));
    z_view_string_t text;
    TRY(z_keyexpr_as_view_string(z_sample_keyexpr(z_loan(sample)), &text));
    char key[256];
    snprintf(key, sizeof key, "%.*s", (int)z_string_len(z_loan(text)), z_string_data(z_loan(text)));
    printf("%s=%s\n", of, strstr(key, mark) != NULL ? "own" : "peer");
    z_drop(z_move(sample));
    return 0;
}

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    z_owned_session_t srv, cli;
    TRY(open_session(&srv, Z_CONFIG_LISTEN_KEY, argv[1]));
    TRY(open_session(&cli, Z_CONFIG_CONNECT_KEY, argv[1]));

    z_view_keyexpr_t every, own, peer;
    TRY(z_view_keyexpr_from_str(&every, "wz/pico/token/*"));
    TRY(z_view_keyexpr_from_str(&own, "wz/pico/token/own"));
    TRY(z_view_keyexpr_from_str(&peer, "wz/pico/token/peer"));
    z_owned_closure_sample_t told;
    z_owned_fifo_handler_sample_t own_told, peer_told;
    z_owned_subscriber_t own_subscriber, peer_subscriber;
    z_liveliness_subscriber_options_t history;
    z_liveliness_subscriber_options_default(&history);
    history.history = true;
    TRY(z_fifo_channel_sample_new(&told, &own_told, 8));
    TRY(z_liveliness_declare_subscriber(z_loan(srv), &own_subscriber, z_loan(every), z_move(told), &history));
    TRY(z_fifo_channel_sample_new(&told, &peer_told, 8));
    TRY(z_liveliness_declare_subscriber(z_loan(cli), &peer_subscriber, z_loan(every), z_move(told), &history));
    z_owned_liveliness_token_t own_token, peer_token;
    TRY(z_liveliness_declare_token(z_loan(srv), &own_token, z_loan(own), NULL));
    if (whose("peer.subscriber", z_loan(peer_told), "/own")) return 1;
    TRY(z_liveliness_declare_token(z_loan(cli), &peer_token, z_loan(peer), NULL));
    if (whose("own.subscriber", z_loan(own_told), "/own")) return 1;

    z_view_keyexpr_t key;
    TRY(z_view_keyexpr_from_str(&key, "wz/pico/detected"));
    z_owned_closure_sample_t heard;
    z_owned_fifo_handler_sample_t samples, detected;
    TRY(z_fifo_channel_sample_new(&heard, &samples, 8));
    ze_owned_advanced_subscriber_t subscriber;
    TRY(ze_declare_advanced_subscriber(z_loan(srv), &subscriber, z_loan(key), z_move(heard), NULL));
    TRY(z_fifo_channel_sample_new(&told, &detected, 8));
    z_owned_subscriber_t detector;
    TRY(ze_advanced_subscriber_detect_publishers(z_loan(subscriber), &detector, z_move(told), &history));
    ze_advanced_publisher_options_t options;
    ze_advanced_publisher_options_default(&options);
    options.publisher_detection = true;
    ze_owned_advanced_publisher_t own_publisher, peer_publisher;
    TRY(ze_declare_advanced_publisher(z_loan(srv), &own_publisher, z_loan(key), &options));
    TRY(ze_declare_advanced_publisher(z_loan(cli), &peer_publisher, z_loan(key), &options));
    z_id_t id = z_info_zid(z_loan(srv));
    z_owned_string_t named;
    TRY(z_id_to_string(&id, &named));
    char mark[64];
    snprintf(mark, sizeof mark, "%.*s", (int)z_string_len(z_loan(named)), z_string_data(z_loan(named)));
    z_drop(z_move(named));
    if (whose("own.detected", z_loan(detected), mark)) return 1;

    z_owned_closure_reply_t answered;
    z_owned_fifo_handler_reply_t replies;
    TRY(z_fifo_channel_reply_new(&answered, &replies, 8));
    TRY(z_liveliness_get(z_loan(srv), z_loan(own), z_move(answered), NULL));

    z_drop(z_move(peer_publisher));
    z_drop(z_move(own_publisher));
    z_drop(z_move(detector));
    z_drop(z_move(subscriber));
    z_drop(z_move(detected));
    z_drop(z_move(samples));
    z_drop(z_move(peer_token));
    z_drop(z_move(own_token));
    z_drop(z_move(peer_subscriber));
    z_drop(z_move(own_subscriber));
    z_drop(z_move(peer_told));
    z_drop(z_move(own_told));
    z_drop(z_move(cli));
    z_drop(z_move(srv));
    /* Read once the session has closed, which ends the get: a peer on a link answers none of
       zenoh-pico's, and its deadline ends none. */
    int found = 0;
    z_owned_reply_t reply;
    while (z_recv(z_loan(replies), &reply) == Z_OK) {
        found += z_reply_is_ok(z_loan(reply));
        z_drop(z_move(reply));
    }
    printf("own.get=%d\n", found);
    z_drop(z_move(replies));
    printf("done\n");
    return 0;
}
"#;

/// The puts of a publisher that started again under its session's id, three of its first life and
/// four of its next, stated by the program as a peer's: each by the one source, its count from zero
/// and its time, the second life a minute after the first. A plain subscriber and an advanced one of
/// one session hear them, each up to the last, whose number passes those of the first life.
const RESTARTED_PUBLISHER: &str = r#"
static int hear(const char *of, const z_loaned_fifo_handler_sample_t *samples) {
    printf("%s=", of);
    bool last = false;
    while (!last) {
        z_owned_sample_t sample;
        if (z_recv(samples, &sample) != Z_OK) { printf(" ended\n"); return 1; }
        z_owned_string_t text;
        z_bytes_to_string(z_sample_payload(z_loan(sample)), &text);
        printf(" %.*s", (int)z_string_len(z_loan(text)), z_string_data(z_loan(text)));
        last = z_string_len(z_loan(text)) == 5 && memcmp(z_string_data(z_loan(text)), "new-3", 5) == 0;
        z_drop(z_move(text));
        z_drop(z_move(sample));
    }
    printf("\n");
    return 0;
}

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    z_owned_session_t srv, cli;
    TRY(open_session(&srv, Z_CONFIG_LISTEN_KEY, argv[1]));
    z_view_keyexpr_t key;
    TRY(z_view_keyexpr_from_str(&key, "wz/pico/restarted"));
    z_owned_closure_sample_t heard;
    z_owned_fifo_handler_sample_t plain_heard, advanced_heard;
    z_owned_subscriber_t plain;
    TRY(z_fifo_channel_sample_new(&heard, &plain_heard, 16));
    TRY(z_declare_subscriber(z_loan(srv), &plain, z_loan(key), z_move(heard), NULL));
    ze_owned_advanced_subscriber_t advanced;
    TRY(z_fifo_channel_sample_new(&heard, &advanced_heard, 16));
    TRY(ze_declare_advanced_subscriber(z_loan(srv), &advanced, z_loan(key), z_move(heard), NULL));

    TRY(open_session(&cli, Z_CONFIG_CONNECT_KEY, argv[1]));
    z_entity_global_id_t source;
    memset(&source, 0, sizeof source);
    source.zid = z_info_zid(z_loan(cli));
    source.eid = 7;
    z_timestamp_t first;
    TRY(z_timestamp_new(&first, z_loan(cli)));
    const char *const sent[] = {"old-0", "old-1", "old-2", "new-0", "new-1", "new-2", "new-3"};
    for (uint32_t at = 0; at < 7; at++) {
        bool again = at >= 3;
        z_source_info_t info = z_source_info_new(&source, again ? at - 3 : at);
        z_timestamp_t stamp = first;
        stamp.time += ((uint64_t)(at + (again ? 60 : 0))) << 32;
        z_put_options_t with;
        z_put_options_default(&with);
        with.source_info = &info;
        with.timestamp = &stamp;
        with.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
        z_owned_bytes_t body;
        z_bytes_copy_from_str(&body, sent[at]);
        TRY(z_put(z_loan(cli), z_loan(key), z_move(body), &with));
    }
    if (hear("plain", z_loan(plain_heard)) || hear("advanced", z_loan(advanced_heard))) return 1;
    z_drop(z_move(advanced));
    z_drop(z_move(plain));
    z_drop(z_move(advanced_heard));
    z_drop(z_move(plain_heard));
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

/// A line the two libraries print apart: its cell, what it opens with, and the rest of it on each.
struct Apart {
    cell: JudgedCell,
    judged: &'static str,
    on_pico: &'static str,
    on_wz: &'static str,
}

/// The two libraries answered each line of `apart` as its cell says, and every other line alike.
#[track_caller]
fn hold(said: &Said, apart: &[Apart]) {
    for of in apart {
        each_its_own(
            &[of.cell],
            Answer {
                said: line(&said.pico, of.judged),
                own: of.on_pico,
            },
            Answer {
                said: line(&said.wz, of.judged),
                own: of.on_wz,
            },
        );
    }
    let alike = |line: &&str| !apart.iter().any(|of| line.starts_with(of.judged));
    let wz: Vec<&str> = said.wz.lines().filter(alike).collect();
    let pico: Vec<&str> = said.pico.lines().filter(alike).collect();
    lines_agree(&wz, &pico);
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
        &[Apart {
            cell: JudgedCell::named("z_query_reply_del 0 scene-attachment"),
            judged: "heard.del.attachment=",
            on_pico: "none",
            on_wz: "beside-del",
        }],
    );
}

/// An advanced publisher's put and delete carry the timestamp they were given on wz; zenoh-pico
/// writes its own over it (the cell `ze_advanced_publisher_put 0 scene-timestamp` and the cell
/// `ze_advanced_publisher_delete 0 scene-timestamp`). A plain publisher's arrives from both.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_timestamp_stated_on_an_advanced_publishers_write_arrives_from_wz_alone() {
    zenoh_pico_shared_library();
    let said = said_by_each(ADVANCED_TIMESTAMP);
    for plain in ["plain.put.timestamp=", "plain.delete.timestamp="] {
        assert_eq!(line(&said.pico, plain), "stated");
    }
    hold(
        &said,
        &[
            Apart {
                cell: JudgedCell::named("ze_advanced_publisher_put 0 scene-timestamp"),
                judged: "advanced.put.timestamp=",
                on_pico: "own",
                on_wz: "stated",
            },
            Apart {
                cell: JudgedCell::named("ze_advanced_publisher_delete 0 scene-timestamp"),
                judged: "advanced.delete.timestamp=",
                on_pico: "own",
                on_wz: "stated",
            },
        ],
    );
}

/// A session's own liveliness token is told to its own subscriber and found by its own get, and its
/// own advanced publisher by its own advanced subscriber, on wz; zenoh-pico tells and asks its peers
/// alone (the cell `z_liveliness_declare_subscriber 0 scene-own-token`, the cell
/// `z_liveliness_get 0 scene-own-token` and the cell
/// `ze_advanced_subscriber_detect_publishers 0 scene-own-publisher`). The peer hears the same token
/// from both.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_sessions_own_liveliness_tokens_are_told_to_it_by_wz_alone() {
    zenoh_pico_shared_library();
    let said = said_by_each(OWN_TOKENS);
    assert_eq!(line(&said.pico, "peer.subscriber="), "own");
    hold(
        &said,
        &[
            Apart {
                cell: JudgedCell::named("z_liveliness_declare_subscriber 0 scene-own-token"),
                judged: "own.subscriber=",
                on_pico: "peer",
                on_wz: "own",
            },
            Apart {
                cell: JudgedCell::named("z_liveliness_get 0 scene-own-token"),
                judged: "own.get=",
                on_pico: "0",
                on_wz: "1",
            },
            Apart {
                cell: JudgedCell::named(
                    "ze_advanced_subscriber_detect_publishers 0 scene-own-publisher",
                ),
                judged: "own.detected=",
                on_pico: "peer",
                on_wz: "own",
            },
        ],
    );
}

/// An advanced subscriber hears a publisher that started again under its session's id from its
/// first sample on wz; zenoh-pico's hears none of the new life until its count passes the old one's
/// (the cell `ze_declare_advanced_subscriber 0 scene-publisher-restarted`). The plain subscriber
/// beside it hears every put on both.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_publisher_that_started_again_is_heard_from_its_first_sample_by_wz_alone() {
    zenoh_pico_shared_library();
    let said = said_by_each(RESTARTED_PUBLISHER);
    let every = " old-0 old-1 old-2 new-0 new-1 new-2 new-3";
    assert_eq!(line(&said.pico, "plain="), every);
    hold(
        &said,
        &[Apart {
            cell: JudgedCell::named("ze_declare_advanced_subscriber 0 scene-publisher-restarted"),
            judged: "advanced=",
            on_pico: " old-0 old-1 old-2 new-3",
            on_wz: every,
        }],
    );
}
