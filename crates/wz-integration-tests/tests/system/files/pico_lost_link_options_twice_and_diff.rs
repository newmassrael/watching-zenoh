// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a declaration that states an option no value names answers in a session whose link is lost,
//! on wz's pico ABI and on the real `libzenohpico.so`.
//!
//! One C program per library opens a client to this test, which holds the link until the program
//! says it is open and then lets go of the link and of its listener. Each library refuses a
//! declaration on a lost link with one code and then with another. Until the session has seen the
//! loss, its write is what fails, `_Z_ERR_TRANSPORT_TX_FAILED`
//! (`vendor/zenoh-pico/src/link/link.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`): zenoh-pico sees it in
//! its lease or keep-alive task, wz when its write or its read fails. Where the key's write passed
//! and the one behind it, the filter's interest, did not, zenoh-pico answers `_Z_ERR_GENERIC`
//! (`vendor/zenoh-pico/src/net/filtering.c` @ `if (filter->_interest_id == 0) {`). From then on
//! there is no transport to write to, `_Z_ERR_TRANSPORT_NOT_AVAILABLE`
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _Z_ERR_TRANSPORT_NOT_AVAILABLE;`). The
//! program declares until that last code comes, which stands until a dial succeeds and none does,
//! and only then states a congestion control the enum does not name.

use std::net::TcpListener;
use std::os::fd::AsRawFd as _;
use std::path::Path;
use std::process::{Command, Stdio};

use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    read_captured, wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
    ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::one_dialled_peer::session_of;
use super::pico_close_unread_twice_and_diff::says;
use super::pico_node_lists_twice_and_diff::compiled;

const PROGRAM: &str = r#"
#include <stdio.h>
#include <unistd.h>
#include "zenoh-pico.h"

/* A congestion control the enum does not name. */
#define UNNAMED ((z_congestion_control_t)7)
/* _Z_ERR_TRANSPORT_NOT_AVAILABLE. */
#define GONE (-103)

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
    /* zenoh-pico's tasks look at the link within its lease of ten seconds. */
    for (int i = 0; i < 600 && rc != GONE; i++) {
        z_result_t now = publisher(s, ke, false);
        if (i == 0 || now != rc) printf("came=%d\n", (int)now);
        rc = now;
        z_sleep_ms(50);
    }
    printf("publisher.wrong=%d\n", (int)publisher(s, ke, true));
    printf("publisher.plain=%d\n", (int)publisher(s, ke, false));
    printf("querier.wrong=%d\n", (int)querier(s, ke, true));
    printf("querier.plain=%d\n", (int)querier(s, ke, false));
    /* No drop: a close would seek the peer that left. */
    _exit(0);
}
"#;

/// Refuse every dial to `listener` from now on, its port still held: one let go is another
/// process's to take, which would answer the program.
fn refuse_dials(listener: &TcpListener) {
    // SAFETY: the descriptor is the listener's, open while the listener is borrowed.
    let rc = unsafe { libc::shutdown(listener.as_raw_fd(), libc::SHUT_RDWR) };
    assert_eq!(rc, 0, "shutdown: {}", std::io::Error::last_os_error());
}

/// What the program compiled against `library` of `libdir` prints once its link is lost.
fn said(dir: &Path, libdir: &Path, library: &str) -> String {
    let exe = compiled(dir, libdir, library, PROGRAM);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let mut capture = tempfile::tempfile().expect("the program's capture");
    let child = Command::new(&exe)
        .arg(format!("tcp/{address}"))
        .env("LD_LIBRARY_PATH", libdir)
        .stdin(Stdio::null())
        .stdout(capture.try_clone().expect("a second handle of the capture"))
        .spawn()
        .unwrap_or_else(|why| panic!("spawn {}: {why}", exe.display()));
    let mut program = ChildGuard::wrap("the program that declares", child);
    let link = session_of(program.child_mut(), &listener)
        .unwrap_or_else(|status| panic!("the program on {library} never dialled ({status})"));
    says(&mut program, &mut capture, "open=");
    // The listener first: a client that dials again finds nobody.
    refuse_dials(&listener);
    drop(link);
    let status = until("the program's end", || {
        program
            .child_mut()
            .try_wait()
            .expect("the program is this test's child")
    });
    let text = read_captured(&mut capture);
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

/// The code of a declaration whose write failed, before the session has seen its link go.
const UNSENT: i32 = -100;
/// zenoh-pico's code where the key's write passed and its filter's interest was the one that failed.
const UNASKED: i32 = -128;
/// The code of a declaration on a session that has seen its link go.
const GONE: i32 = -103;
/// The code of an option's value no member of its enum names.
const UNNAMED: i32 = -75;

/// A publisher and a querier that state a congestion control the enum does not name are told of
/// it on wz whether the link is up or not, and are told of the lost link on zenoh-pico. The CONTROL
/// is the same declaration with its options as they are, which both libraries refuse with one code
/// once the session has seen its link go, and before it with a failed write's or not at all.
/// Turned red by a door of wz that asks its link before its options, by one whose lost link answers
/// another code than zenoh-pico's, and by a zenoh-pico that reads its options.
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
    for (text, unsent) in [(&pico, &[UNSENT, UNASKED][..]), (&wz, &[UNSENT][..])] {
        assert_eq!(answer(text, "open="), 0, "{text}");
        let came: Vec<i32> = text
            .lines()
            .filter_map(|line| line.strip_prefix("came="))
            .map(|code| code.parse().expect("a code"))
            .collect();
        let (last, before) = came.split_last().expect("the program declared");
        assert_eq!(*last, GONE, "the session never saw its link go:\n{text}");
        assert!(
            before
                .iter()
                .all(|code| *code == 0 || unsent.contains(code))
                && before.is_sorted_by_key(|code| *code != 0),
            "a declaration is sent, then fails to be, then has no link:\n{text}"
        );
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
        for text in [&pico, &wz] {
            assert_eq!(
                answer(text, &plain),
                GONE,
                "a {kind} on a lost link:\n{text}"
            );
        }
        each_its_own(
            &[cell],
            Answer {
                said: answer(&pico, &wrong),
                own: GONE,
            },
            Answer {
                said: answer(&wz, &wrong),
                own: UNNAMED,
            },
        );
    }
}
