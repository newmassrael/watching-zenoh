// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an endpoint's `tout` does to a session the program reads itself, on wz's pico ABI and on
//! the real `libzenohpico.so`: a number is how long an idle read waits on both; text that is no
//! number, and a wait of no end, are taken by zenoh-pico and refused by wz.

use std::path::{Path, PathBuf};
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_pico_program, zenoh_pico_library_dir, zenoh_pico_shared_library, PicoHeaderArm,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::one_dialled_peer::run_dialling;

/// Opens the endpoint the command line gives and does what its second word says: `read` twice from
/// the program's thread, `open` alone, or `threads`, an open whose threads the library starts. An
/// idle read says whether it waited past `LEAST_MS`, by a clock of the driver's own.
const DRIVER: &str = r#"
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <zenoh-pico.h>

#define LEAST_MS 300

#ifdef WZ_DRIVER_REFERENCE
static z_result_t drv_read(const z_loaned_session_t *s) { return _zp_read(_Z_RC_IN_VAL(s), false); }
#elif Z_FEATURE_MULTI_THREAD == 1
static z_result_t drv_read(const z_loaned_session_t *s) { (void)s; return -1; }
#else
static z_result_t drv_read(const z_loaned_session_t *s) { return zp_read(s, NULL); }
#endif

static long long now_ns(void) {
    struct timespec at;
    clock_gettime(CLOCK_MONOTONIC, &at);
    return (long long)at.tv_sec * 1000000000LL + at.tv_nsec;
}

int main(int argc, char **argv) {
    if (argc < 3) { fprintf(stderr, "usage: driver <endpoint> read|open|threads\n"); return 2; }
    setvbuf(stdout, NULL, _IONBF, 0);
    z_owned_config_t cfg;
    z_config_default(&cfg);
    if (zp_config_insert(z_loan_mut(cfg), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(cfg), Z_CONFIG_CONNECT_KEY, argv[1]) < 0) return 1;
    z_owned_session_t s;
#if Z_FEATURE_MULTI_THREAD == 1
    z_open_options_t o;
    z_open_options_default(&o);
    if (strcmp(argv[2], "threads") != 0) {
        o.auto_start_read_task = false;
        o.auto_start_lease_task = false;
    }
    z_result_t rc = z_open(&s, z_move(cfg), &o);
#else
    z_result_t rc = z_open(&s, z_move(cfg), NULL);
#endif
    printf("open=%d\n", (int)rc);
    if (rc == Z_OK && strcmp(argv[2], "read") == 0) {
        for (int i = 0; i < 2; i++) {
            long long from = now_ns();
            rc = drv_read(z_loan(s));
            long long ns = now_ns() - from;
            printf("read=%d waited=%d\n", (int)rc, ns >= LEAST_MS * 1000000LL);
            fprintf(stderr, "%s: an idle read of %lld ms\n", argv[1], ns / 1000000LL);
        }
    }
    /* No drop: the peer holds its end to this program's, and a close waits for that end. */
    _exit(0);
}
"#;

/// `driver` compiled against the library `link` of `libdir`, under the headers of `arm`, with
/// `WZ_DRIVER_REFERENCE` defined against zenoh-pico's.
pub fn compiled(
    dir: &Path,
    name: &str,
    driver: &str,
    arm: PicoHeaderArm,
    libdir: &Path,
    link: &str,
) -> PathBuf {
    let dir = dir.join(name);
    std::fs::create_dir_all(&dir).expect("the arm's build dir");
    let src = dir.join("wz_pico_driver.c");
    std::fs::write(&src, driver).expect("write the driver source");
    let defines: &[&str] = if link == "zenohpico" {
        &["WZ_DRIVER_REFERENCE"]
    } else {
        &[]
    };
    compile_pico_program(&src, &[], defines, &dir, &arm.include_dirs(), libdir, link)
        .unwrap_or_else(|diag| panic!("the driver does not build against {link}:\n{diag}"))
}

/// What `driver` says of a `tcp/` endpoint of this test's address and `#tout=<value>` as it does
/// `what`.
fn dialled(driver: &Path, value: &str, what: &str) -> String {
    let (status, stdout, _) = run_dialling(|address| {
        let mut command = Command::new(driver);
        command.args([&format!("tcp/{address}#tout={value}"), what]);
        command
    });
    assert!(status.success(), "{value:?} failed, and said:\n{stdout}");
    stdout
}

/// What `driver` says of an endpoint it refuses unopened: the address refuses a dial, which is
/// another answer than the endpoint's own.
fn undialled(driver: &Path, value: &str) -> String {
    let dead = wz_host_test_support::refusing_port();
    let run = Command::new(driver)
        .args([&format!("tcp/{}#tout={value}", dead.addr()), "open"])
        .output_bounded()
        .expect("the driver runs");
    assert!(run.status.success(), "{value:?}: {run:?}");
    String::from_utf8(run.stdout).expect("its output is text")
}

/// An idle read of a session the program reads itself waits as long as the endpoint's `tout` states
/// on both libraries. Text that is no number, and one past 32 bits, opens on zenoh-pico and is
/// refused on wz; so is a wait of no end, whose read never hands the program its thread back on
/// zenoh-pico. The CONTROL is that endpoint in a session the library's own threads read, which both
/// open. Turned red by a read that waits the build's own time, and by either library's answer to an
/// endpoint becoming the other's.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_link_timeout_is_kept_or_its_endpoint_refused() {
    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class off
    // the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled drivers");
    let of_wz = |name: &str, arm: PicoHeaderArm| {
        let cdylib = arm.wz_cdylib();
        let libdir = cdylib.parent().expect("the cdylib has a parent");
        compiled(dir.path(), name, DRIVER, arm, libdir, "wz_capi_pico")
    };
    let pico = compiled(
        dir.path(),
        "pico",
        DRIVER,
        PicoHeaderArm::MultiThreaded,
        &zenoh_pico_library_dir(),
        "zenohpico",
    );
    let wz = of_wz("wz", PicoHeaderArm::SingleThreaded);
    let wz_of_threads = of_wz("wz-threads", PicoHeaderArm::MultiThreaded);

    // The cell `z_open 0 scene-stated-link-timeout`.
    let kept = "open=0\nread=3 waited=1\nread=3 waited=1\n";
    assert_eq!(dialled(&pico, "400", "read"), kept, "zenoh-pico");
    assert_eq!(dialled(&wz, "400", "read"), kept, "wz");

    let opens = || "open=0\n".to_owned();
    let refuses = || "open=-75\n".to_owned();
    for value in ["250ms", "abc", "-1", "4294967296"] {
        each_its_own(
            &[JudgedCell::named("z_open 0 scene-unreadable-link-timeout")],
            Answer {
                said: dialled(&pico, value, "open"),
                own: opens(),
            },
            Answer {
                said: undialled(&wz, value),
                own: refuses(),
            },
        );
    }
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-endless-link-timeout")],
        Answer {
            said: dialled(&pico, "0", "open"),
            own: opens(),
        },
        Answer {
            said: undialled(&wz, "0"),
            own: refuses(),
        },
    );
    assert_eq!(dialled(&pico, "0", "threads"), opens(), "zenoh-pico");
    assert_eq!(dialled(&wz_of_threads, "0", "threads"), opens(), "wz");
}
