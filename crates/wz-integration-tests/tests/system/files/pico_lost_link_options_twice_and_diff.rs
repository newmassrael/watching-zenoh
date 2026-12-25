// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a declaration that states an option no value names answers in a session whose link is lost,
//! on wz's pico ABI and on the real `libzenohpico.so`.
//!
//! One C program per library opens a client to this test, which holds the link until the program
//! says it is open and then lets go of the link and of its listener. The program declares until a
//! declaration that states nothing is refused, which is the lost link's own answer, and then states
//! a congestion control the enum does not name.

use std::io::{BufRead as _, BufReader, Read as _};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};

use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::one_dialled_peer::session_of;
use super::pico_node_lists_twice_and_diff::compiled;

const PROGRAM: &str = r#"
#include <stdio.h>
#include <unistd.h>
#include "zenoh-pico.h"

/* A congestion control the enum does not name. */
#define UNNAMED ((z_congestion_control_t)7)

static z_result_t publisher(const z_loaned_session_t *s, const z_loaned_keyexpr_t *ke, bool wrong) {
    z_publisher_options_t options;
    z_publisher_options_default(&options);
    if (wrong) options.congestion_control = UNNAMED;
    z_owned_publisher_t declared;
    z_result_t rc = z_declare_publisher(s, &declared, ke, &options);
    if (rc == Z_OK) z_undeclare_publisher(z_publisher_move(&declared));
    return rc;
}

static z_result_t querier(const z_loaned_session_t *s, const z_loaned_keyexpr_t *ke, bool wrong) {
    z_querier_options_t options;
    z_querier_options_default(&options);
    if (wrong) options.congestion_control = UNNAMED;
    z_owned_querier_t declared;
    z_result_t rc = z_declare_querier(s, &declared, ke, &options);
    if (rc == Z_OK) z_undeclare_querier(z_querier_move(&declared));
    return rc;
}

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    setvbuf(stdout, NULL, _IONBF, 0);
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_MODE_KEY, "client");
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, argv[1]);
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_config_move(&config), NULL);
    printf("open=%d\n", (int)rc);
    if (rc != Z_OK) return 1;
    const z_loaned_session_t *s = z_session_loan(&session);
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "demo/lost");
    const z_loaned_keyexpr_t *ke = z_view_keyexpr_loan(&key);
    for (int i = 0; i < 200 && (rc = publisher(s, ke, false)) == Z_OK; i++) z_sleep_ms(50);
    printf("lost=%d\n", (int)(rc != Z_OK));
    printf("publisher.wrong=%d\n", (int)publisher(s, ke, true));
    printf("publisher.plain=%d\n", (int)publisher(s, ke, false));
    printf("querier.wrong=%d\n", (int)querier(s, ke, true));
    printf("querier.plain=%d\n", (int)querier(s, ke, false));
    /* No drop: a close would seek the peer that left. */
    _exit(0);
}
"#;

/// What the program compiled against `library` of `libdir` prints once its link is lost.
fn said(dir: &Path, libdir: &Path, library: &str) -> String {
    let exe = compiled(dir, libdir, library, PROGRAM);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let mut program = Command::new(&exe)
        .arg(format!("tcp/{address}"))
        .env("LD_LIBRARY_PATH", libdir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|why| panic!("spawn {}: {why}", exe.display()));
    let link = session_of(&mut program, &listener)
        .unwrap_or_else(|status| panic!("the program on {library} never dialled ({status})"));
    let mut stdout = BufReader::new(program.stdout.take().expect("its output is piped"));
    let mut text = String::new();
    stdout.read_line(&mut text).expect("its output is text");
    // The listener first: a client that dials again finds nobody.
    drop(listener);
    drop(link);
    stdout
        .read_to_string(&mut text)
        .expect("its output is text");
    let status = program.wait().expect("the program is this test's child");
    assert!(
        status.success(),
        "the program on {library} failed ({status}):\n{text}"
    );
    text
}

/// The answer on the line of `text` that opens with `of`.
fn answer(text: &str, of: &str) -> i32 {
    text.lines()
        .find_map(|line| line.strip_prefix(of))
        .unwrap_or_else(|| panic!("no line opens with {of}:\n{text}"))
        .parse()
        .unwrap_or_else(|why| panic!("{of} answers no number ({why}):\n{text}"))
}

/// A publisher and a querier that state a congestion control the enum does not name are told of
/// it on wz whether the link is up or not, and are told of the lost link on zenoh-pico. The CONTROL
/// is the same declaration with its options as they are, which both libraries refuse alike. Turned
/// red by a door of wz that asks its link before its options, and by a zenoh-pico that reads them.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn an_unnamed_option_on_a_lost_link_is_the_options_refusal_on_wz_alone() {
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled programs");
    let cdylib = wz_capi_pico_cdylib();
    let wz = said(
        dir.path(),
        cdylib.parent().expect("cdylib has a parent"),
        "wz_capi_pico",
    );
    let pico = said(dir.path(), &zenoh_pico_library_dir(), "zenohpico");
    eprintln!("--- zenoh-pico ---\n{pico}--- wz ---\n{wz}");
    for text in [&pico, &wz] {
        assert_eq!(answer(text, "open="), 0, "{text}");
        assert_eq!(answer(text, "lost="), 1, "the link was not lost:\n{text}");
    }
    for (kind, cell) in [
        (
            "publisher",
            JudgedCell::named("z_declare_publisher 0 scene-unnamed-congestion-on-lost-link"),
        ),
        (
            "querier",
            JudgedCell::named("z_declare_querier 0 scene-unnamed-congestion-on-lost-link"),
        ),
    ] {
        let (wrong, plain) = (format!("{kind}.wrong="), format!("{kind}.plain="));
        assert_eq!(
            answer(&wz, &plain),
            answer(&pico, &plain),
            "a {kind} on a lost link"
        );
        each_its_own(
            &[cell],
            Answer {
                said: answer(&pico, &wrong),
                own: answer(&pico, &plain),
            },
            Answer {
                said: answer(&wz, &wrong),
                own: -75,
            },
        );
    }
}
