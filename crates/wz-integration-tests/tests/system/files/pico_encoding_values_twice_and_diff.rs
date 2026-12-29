// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `api-compat-pico` - the well-known encodings zenoh-pico's header declares as data
//! (`ZP_ENCODING_TEXT_PLAIN` and the others), and the empty id its inlined `_z_id_check` reads, named by
//! one C program that is linked with wz's library and with the real one, and what it reads of each on
//! both.
//!
//! The names are read from the header the program includes, so one it gains is asked of both
//! libraries, and one wz's library does not export stops the program at its link.
//!
//! And what an encoding that holds nothing sends when a call of a publisher or a querier declared with
//! an encoding is handed one: the cell `z_publisher_put 0 scene-null-encoding`, the cell
//! `ze_advanced_publisher_put 0 scene-null-encoding` and the cell `z_querier_get 0 scene-null-encoding`.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_include_dirs, zenoh_pico_library_dir, PortReservation,
    RUST_STATICLIB_SYSTEM_LIBS,
};
use wz_integration_tests::two_libraries::lines_agree;

use super::pico_node_lists_twice_and_diff::compiled;

/// What the program says of one encoding: its text, whether the check reads it as set, and whether
/// the accessor of its name lends it; then the text and the check once a drop was handed it.
const PROLOGUE: &str = r#"
#include <stdio.h>
#include <zenoh-pico.h>

static void say(const char *when, const char *name, const z_owned_encoding_t *encoding,
                const z_loaned_encoding_t *lent) {
    z_owned_string_t text;
    z_encoding_to_string(z_encoding_loan(encoding), &text);
    printf("%s %s: %.*s, set %d, the accessor's %d\n", when, name, (int)z_string_len(z_loan(text)),
           z_string_data(z_loan(text)), z_internal_encoding_check(encoding),
           z_encoding_equals(z_encoding_loan(encoding), lent));
    z_drop(z_move(text));
}

#define WALK(name, accessor)                                      \
    say("held", #name, &name, accessor());                        \
    z_encoding_drop(z_encoding_move((z_owned_encoding_t *)&name)); \
    say("dropped", #name, &name, accessor());

int main(void) {
    z_id_t id = {{0}};
    printf("an id of zeros is one: %d\n", _z_id_check(id));
    id.id[15] = 1;
    printf("an id of one bit is one: %d\n", _z_id_check(id));
"#;

/// A publisher, an advanced one and a querier, each declared with `text/plain`, and one write of each a
/// way an encoding can be stated: no pointer, one never set, one dropped, and one an earlier write took.
/// Each line names the encoding its receiver read. The session that writes listens, as in
/// `pico_dropped_facts_twice_and_diff`.
const HOLDING_NOTHING: &str = r#"
#include <stdio.h>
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

static void say_encoding(const char *of, const char *way, const z_loaned_encoding_t *encoding) {
    z_owned_string_t text;
    z_encoding_to_string(encoding, &text);
    printf("%s.%s=%.*s\n", of, way, (int)z_string_len(z_loan(text)), z_string_data(z_loan(text)));
    z_drop(z_move(text));
}

/* The ways, and the encoding each states in `held`: what a call is handed, NULL for the first. */
static const char *const WAYS[] = {"unstated", "never-set", "dropped", "schema", "spent"};
#define WAY_COUNT 5
static z_owned_encoding_t held;
static z_moved_encoding_t *stated(int way) {
    switch (way) {
        case 0: return NULL;
        case 1: z_internal_encoding_null(&held); break;
        case 2:
            z_encoding_from_str(&held, "zenoh/bytes;s");
            z_drop(z_move(held));
            break;
        case 3: z_encoding_from_str(&held, "zenoh/bytes;s"); break;
        default: break; /* what the write before took */
    }
    return z_move(held);
}

static int hear(const char *of, int way, const z_loaned_fifo_handler_sample_t *samples) {
    z_owned_sample_t sample;
    TRY(z_recv(samples, &sample));
    say_encoding(of, WAYS[way], z_sample_encoding(z_loan(sample)));
    z_drop(z_move(sample));
    return 0;
}

#define MATCHED(ask, of)                                                     \
    do {                                                                     \
        z_matching_status_t status = {false};                                \
        for (int waited = 0; waited < 5000 && !status.matching; waited++) {  \
            TRY(ask(of, &status));                                           \
            if (!status.matching) z_sleep_ms(1);                             \
        }                                                                    \
        printf("matches=%d\n", status.matching);                             \
    } while (0)

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    z_owned_session_t srv, cli;
    TRY(open_session(&srv, Z_CONFIG_LISTEN_KEY, argv[1]));
    TRY(open_session(&cli, Z_CONFIG_CONNECT_KEY, argv[1]));
    z_view_keyexpr_t key, asked_key;
    TRY(z_view_keyexpr_from_str(&key, "wz/pico/encoding/put"));
    TRY(z_view_keyexpr_from_str(&asked_key, "wz/pico/encoding/ask"));

    z_owned_closure_sample_t heard;
    z_owned_fifo_handler_sample_t samples;
    TRY(z_fifo_channel_sample_new(&heard, &samples, 4));
    z_owned_subscriber_t subscriber;
    TRY(z_declare_subscriber(z_loan(cli), &subscriber, z_loan(key), z_move(heard), NULL));
    z_owned_closure_query_t asked;
    z_owned_fifo_handler_query_t queries;
    TRY(z_fifo_channel_query_new(&asked, &queries, 4));
    z_owned_queryable_t queryable;
    TRY(z_declare_queryable(z_loan(cli), &queryable, z_loan(asked_key), z_move(asked), NULL));

    z_owned_encoding_t own;
    z_owned_bytes_t body;
    z_publisher_options_t plain_with;
    z_publisher_options_default(&plain_with);
    z_encoding_from_str(&own, "text/plain");
    plain_with.encoding = z_move(own);
    z_owned_publisher_t plain;
    TRY(z_declare_publisher(z_loan(srv), &plain, z_loan(key), &plain_with));
    MATCHED(z_publisher_get_matching_status, z_loan(plain));
    for (int way = 0; way < WAY_COUNT; way++) {
        z_publisher_put_options_t with;
        z_publisher_put_options_default(&with);
        with.encoding = stated(way);
        z_bytes_copy_from_str(&body, "v");
        TRY(z_publisher_put(z_loan(plain), z_move(body), &with));
        if (hear("plain", way, z_loan(samples))) return 1;
    }

    ze_advanced_publisher_options_t advanced_with;
    ze_advanced_publisher_options_default(&advanced_with);
    z_encoding_from_str(&own, "text/plain");
    advanced_with.publisher_options.encoding = z_move(own);
    ze_owned_advanced_publisher_t advanced;
    TRY(ze_declare_advanced_publisher(z_loan(srv), &advanced, z_loan(key), &advanced_with));
    MATCHED(ze_advanced_publisher_get_matching_status, z_loan(advanced));
    for (int way = 0; way < WAY_COUNT; way++) {
        ze_advanced_publisher_put_options_t with;
        ze_advanced_publisher_put_options_default(&with);
        with.put_options.encoding = stated(way);
        z_bytes_copy_from_str(&body, "v");
        TRY(ze_advanced_publisher_put(z_loan(advanced), z_move(body), &with));
        if (hear("advanced", way, z_loan(samples))) return 1;
    }

    z_querier_options_t querier_with;
    z_querier_options_default(&querier_with);
    z_encoding_from_str(&own, "text/plain");
    querier_with.encoding = z_move(own);
    z_owned_querier_t querier;
    TRY(z_declare_querier(z_loan(srv), &querier, z_loan(asked_key), &querier_with));
    MATCHED(z_querier_get_matching_status, z_loan(querier));
    for (int way = 0; way < WAY_COUNT; way++) {
        z_owned_closure_reply_t answered;
        z_owned_fifo_handler_reply_t replies;
        TRY(z_fifo_channel_reply_new(&answered, &replies, 4));
        z_querier_get_options_t with;
        z_querier_get_options_default(&with);
        with.encoding = stated(way);
        z_bytes_copy_from_str(&body, "v");
        with.payload = z_move(body);
        TRY(z_querier_get(z_loan(querier), "", z_move(answered), &with));
        z_owned_query_t query;
        TRY(z_recv(z_loan(queries), &query));
        say_encoding("querier", WAYS[way], z_query_encoding(z_loan(query)));
        z_drop(z_move(query));
        z_owned_reply_t reply;
        while (z_recv(z_loan(replies), &reply) == Z_OK) z_drop(z_move(reply));
        z_drop(z_move(replies));
    }

    z_drop(z_move(querier));
    z_drop(z_move(advanced));
    z_drop(z_move(plain));
    z_drop(z_move(queryable));
    z_drop(z_move(queries));
    z_drop(z_move(subscriber));
    z_drop(z_move(samples));
    z_drop(z_move(cli));
    z_drop(z_move(srv));
    printf("done\n");
    return 0;
}
"#;

/// The names of the constants upstream's header declares, in its order.
fn declared() -> Vec<String> {
    let header = zenoh_pico_include_dirs()
        .into_iter()
        .map(|dir| dir.join("zenoh-pico/api/encoding.h"))
        .find(|path| path.is_file())
        .expect("zenoh-pico's encoding header");
    let text = std::fs::read_to_string(&header).expect("read the header");
    text.lines()
        .filter_map(|line| line.strip_prefix("extern const z_owned_encoding_t "))
        .map(|name| name.trim_end_matches(';').to_owned())
        .collect()
}

/// The program that walks `names`.
fn source(names: &[String]) -> String {
    let mut text = PROLOGUE.to_owned();
    for name in names {
        let accessor = name
            .strip_prefix("ZP_ENCODING_")
            .expect("a constant of the family")
            .to_lowercase();
        text.push_str(&format!("    WALK({name}, z_encoding_{accessor})\n"));
    }
    text.push_str("    return 0;\n}\n");
    text
}

/// What the program `text` prints when it is run with `args`, linked with the library `name` of
/// `libdir`.
fn said_with(dir: &Path, libdir: &Path, name: &str, text: &str, args: &[String]) -> String {
    let ran = Command::new(compiled(dir, libdir, name, text))
        .args(args)
        .env("LD_LIBRARY_PATH", libdir)
        .output_bounded()
        .expect("run the program");
    let said = String::from_utf8(ran.stdout).expect("the program prints text");
    assert!(
        ran.status.success(),
        "with {name}: {:?}\n{said}",
        ran.status
    );
    said
}

/// Every well-known encoding zenoh-pico's header declares links from wz's library, reads as it does on
/// the real one and is the one its accessor lends, and a drop handed it leaves it so. Turned red by a
/// name the library does not export, one paired with another id, the default id read as set, a drop
/// that writes a constant, or an empty id that is not all zeros.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "cc-compiles a program against both libraries, the real libzenohpico.so among them; run by \
            run-ci Layer E"]
fn every_encoding_the_header_declares_links_and_reads_as_on_the_real_pico() {
    let names = declared();
    assert!(
        names.iter().any(|name| name == "ZP_ENCODING_TEXT_PLAIN"),
        "the header's declarations were not read: {names:?}"
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let text = source(&names);
    let pico = said_with(
        dir.path(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        &text,
        &[],
    );
    let cdylib = wz_capi_pico_cdylib();
    let wz = said_with(
        dir.path(),
        cdylib.parent().expect("the library's directory"),
        "wz_capi_pico",
        &text,
        &[],
    );
    let pico: Vec<&str> = pico.lines().collect();
    assert_eq!(pico.len(), 2 + 2 * names.len(), "two lines a constant");
    lines_agree(&wz.lines().collect::<Vec<_>>(), &pico);
}

/// An encoding that holds nothing, handed to a write of a publisher, an advanced publisher or a
/// querier, is the default one and not the one the entity was declared with, which a write that states
/// no pointer goes with, on both libraries: the cell `z_publisher_put 0 scene-null-encoding`, the cell
/// `ze_advanced_publisher_put 0 scene-null-encoding` and the cell `z_querier_get 0 scene-null-encoding`.
/// Turned red by a null encoding read as none stated, or one a write took that keeps its schema.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "cc-compiles a program against both libraries, the real libzenohpico.so among them; run by \
            run-ci Layer E"]
fn an_encoding_that_holds_nothing_is_the_default_one_on_both_libraries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let said = |libdir: &Path, name: &str| {
        let port = PortReservation::pick();
        let endpoint = format!("tcp/127.0.0.1:{}", port.port());
        said_with(dir.path(), libdir, name, HOLDING_NOTHING, &[endpoint])
    };
    let pico = said(&zenoh_pico_library_dir(), "zenohpico");
    let mut want = Vec::new();
    for of in ["plain", "advanced", "querier"] {
        want.push("matches=1".to_owned());
        for (way, sent) in [
            ("unstated", "text/plain"),
            ("never-set", "zenoh/bytes"),
            ("dropped", "zenoh/bytes"),
            ("schema", "zenoh/bytes;s"),
            ("spent", "zenoh/bytes"),
        ] {
            want.push(format!("{of}.{way}={sent}"));
        }
    }
    want.push("done".to_owned());
    let pico: Vec<&str> = pico.lines().collect();
    assert_eq!(pico, want, "CONTROL: what zenoh-pico sends");
    let cdylib = wz_capi_pico_cdylib();
    let wz = said(
        cdylib.parent().expect("the library's directory"),
        "wz_capi_pico",
    );
    lines_agree(&wz.lines().collect::<Vec<_>>(), &pico);
}

/// A program linked with wz's static library, its unreached sections dropped, keeps the constant it
/// names and no other. Turned red by the constants laid in one section, or one that is a root of the
/// link (`#[used]`, a table of all of them).
// wz-proves: none -- what the linker keeps of wz's own library; no zenoh-pico program takes part
#[test]
#[ignore = "cc-links a program with the static library; run by run-ci Layer E"]
fn a_static_program_keeps_the_constants_it_names() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("one.c");
    std::fs::write(
        &source,
        "#include <zenoh-pico.h>\n\
         int main(void) { return !z_internal_encoding_check(&ZP_ENCODING_TEXT_PLAIN); }\n",
    )
    .expect("write the program");
    let exe = dir.path().join("one");
    let built = Command::new(std::env::var("CC").unwrap_or_else(|_| "cc".to_owned()))
        .arg(&source)
        .arg("-DZENOH_LINUX")
        .args(
            zenoh_pico_include_dirs()
                .iter()
                .map(|dir| format!("-I{}", dir.display())),
        )
        .arg("-o")
        .arg(&exe)
        .arg(wz_capi_pico_cdylib().with_extension("a"))
        .args(RUST_STATICLIB_SYSTEM_LIBS)
        .arg("-Wl,--gc-sections")
        .output_bounded()
        .expect("spawn the C compiler");
    assert!(
        built.status.success(),
        "the program does not link:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = Command::new(&exe)
        .output_bounded()
        .expect("run the program");
    assert!(ran.status.success(), "the constant reads as set");
    let listed = Command::new("nm")
        .arg("--defined-only")
        .arg(&exe)
        .output_bounded()
        .expect("spawn nm");
    assert!(listed.status.success(), "nm failed on {}", exe.display());
    let kept: Vec<String> = String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().last())
        .filter(|name| name.starts_with("ZP_ENCODING_"))
        .map(str::to_owned)
        .collect();
    assert_eq!(kept, ["ZP_ENCODING_TEXT_PLAIN"]);
}
