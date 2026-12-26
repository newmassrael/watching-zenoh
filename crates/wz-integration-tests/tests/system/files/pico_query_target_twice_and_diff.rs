// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the Request of a get tells the peer of the target and of the consolidation the program asked
//! for, on wz's pico ABI and on the real `libzenohpico.so`.
//!
//! One program opens a client session to a peer and asks one get at the target or at the
//! consolidation it is given. The peer is this test, which reads the Request off the link. A get that
//! states no other target than the default says none on both libraries. The other two are the cell
//! `Z_QUERY_TARGET_ALL 0 scene` and the cell `Z_QUERY_TARGET_ALL_COMPLETE 0 scene`, each library held
//! to its own: the nodes that route and answer the get read its target nowhere else. The byte of the
//! consolidation is the cell `z_get 0 scene-consolidation-byte`.

use std::path::PathBuf;

use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::pico_node_lists_twice_and_diff::{compiled, run};

/// The key of the get, which its Request writes out whole.
const KEY: &str = "wz/pico/query/target";

/// One get on [`KEY`] at the target or the consolidation the command line names, of a client of the
/// endpoint it gives.
const PROBE: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

static void ignore(z_loaned_reply_t *reply, void *context) {
    (void)reply;
    (void)context;
}

int main(int argc, char **argv) {
    if (argc < 3) { fprintf(stderr, "usage: probe <target or consolidation> <endpoint>\n"); return 2; }

    z_get_options_t options;
    z_get_options_default(&options);
    if (strcmp(argv[1], "best-matching") == 0) { options.target = Z_QUERY_TARGET_BEST_MATCHING; }
    else if (strcmp(argv[1], "all") == 0) { options.target = Z_QUERY_TARGET_ALL; }
    else if (strcmp(argv[1], "all-complete") == 0) { options.target = Z_QUERY_TARGET_ALL_COMPLETE; }
    else if (strcmp(argv[1], "none") == 0) { options.consolidation.mode = Z_CONSOLIDATION_MODE_NONE; }
    else if (strcmp(argv[1], "monotonic") == 0) { options.consolidation.mode = Z_CONSOLIDATION_MODE_MONOTONIC; }
    else if (strcmp(argv[1], "latest") == 0) { options.consolidation.mode = Z_CONSOLIDATION_MODE_LATEST; }
    else if (strcmp(argv[1], "auto") == 0) { options.consolidation.mode = Z_CONSOLIDATION_MODE_AUTO; }
    else { return 2; }

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[2]) < 0) return 1;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), NULL);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }

    z_view_keyexpr_t key;
    if (z_view_keyexpr_from_str(&key, "wz/pico/query/target") < 0) return 1;
    z_owned_closure_reply_t closure;
    z_closure_reply(&closure, ignore, NULL, NULL);
    rc = z_get(z_loan(session), z_loan(key), "", z_move(closure), &options);
    printf("get=%d\n", (int)rc);
    z_drop(z_move(session));
    return rc < 0;
}
"#;

/// The ids of a Request's extensions of the target and of the timeout, the target's marked as one
/// a peer may not skip.
const TARGET: u8 = 0x14;
const TIMEOUT: u8 = 0x06;

/// The header of a Query body, and the flag that a consolidation follows it.
const QUERY: u8 = 0x03;
const CONSOLIDATED: u8 = 0x20;

/// What a Request tells of its get, each `None` where it states nothing of it.
struct Told {
    target: Option<u64>,
    consolidation: Option<u8>,
}

/// What the Request of the get on [`KEY`] states in `said`. The Request's extensions lie behind its
/// key, each a header and an integer; both libraries state the get's timeout, so there is always
/// one. The Query body lies behind them, and its consolidation behind its header.
fn told(said: &[u8]) -> Told {
    let at = said
        .windows(KEY.len())
        .position(|bytes| bytes == KEY.as_bytes())
        .expect("the Request of the get reached the peer");
    let mut rest = said[at + KEY.len()..].iter().copied();
    let (mut target, mut timed) = (None, false);
    loop {
        let header = rest.next().expect("a header of an extension");
        assert_eq!(header & 0x60, 0x20, "an extension of one integer");
        let mut value = 0;
        for shift in (0..).step_by(7) {
            let byte = rest.next().expect("a byte of the integer");
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                break;
            }
        }
        match header & 0x1f {
            TARGET => target = Some(value),
            TIMEOUT => timed = true,
            _ => {}
        }
        if header & 0x80 == 0 {
            break;
        }
    }
    assert!(timed, "the extensions read are the Request's");
    let query = rest.next().expect("the header of the Query body");
    assert_eq!(query & 0x1f, QUERY, "the body of a get is a Query");
    let consolidation =
        (query & CONSOLIDATED != 0).then(|| rest.next().expect("a byte of the consolidation"));
    Told {
        target,
        consolidation,
    }
}

/// The program built on each library, and what the Request of its get tells.
struct Probes {
    _dir: tempfile::TempDir,
    on_wz: (PathBuf, PathBuf),
    on_pico: (PathBuf, PathBuf),
}

impl Probes {
    fn build() -> Self {
        // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class
        // off the resolver functions its call graph names.
        let reference = zenoh_pico_shared_library();
        assert!(
            reference.is_file(),
            "the reference libzenohpico.so vanished between resolution and use"
        );
        let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
        let cdylib = wz_capi_pico_cdylib();
        let wz_libdir = cdylib.parent().expect("cdylib has a parent").to_path_buf();
        let pico_libdir = zenoh_pico_library_dir();
        Self {
            on_wz: (
                compiled(dir.path(), &wz_libdir, "wz_capi_pico", PROBE),
                wz_libdir,
            ),
            on_pico: (
                compiled(dir.path(), &pico_libdir, "zenohpico", PROBE),
                pico_libdir,
            ),
            _dir: dir,
        }
    }

    fn wz_told(&self, asked: &str) -> Told {
        told(&run(&self.on_wz.0, &self.on_wz.1, asked).1)
    }

    fn pico_told(&self, asked: &str) -> Told {
        told(&run(&self.on_pico.0, &self.on_pico.1, asked).1)
    }
}

/// A get of all, or of the complete ones, tells the peer so on wz, whose peers and routers then
/// answer it as zenoh-pico's header promises, and tells it nothing on zenoh-pico, whose body writes
/// the default target into every Request. A get of the default says nothing on both. Turned red by
/// either library writing another target.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_gets_target_reaches_the_peer_as_each_library_writes_it() {
    let probes = Probes::build();
    let pico_told = |target| probes.pico_told(target).target;
    let wz_told = |target| probes.wz_told(target).target;

    assert_eq!(pico_told("best-matching"), None);
    assert_eq!(wz_told("best-matching"), None);
    for (cell, target, told_on_wz) in [
        (
            JudgedCell::named("Z_QUERY_TARGET_ALL 0 scene"),
            "all",
            Some(1),
        ),
        (
            JudgedCell::named("Z_QUERY_TARGET_ALL_COMPLETE 0 scene"),
            "all-complete",
            Some(2),
        ),
    ] {
        each_its_own(
            &[cell],
            Answer {
                said: pico_told(target),
                own: None,
            },
            Answer {
                said: wz_told(target),
                own: told_on_wz,
            },
        );
    }
}

/// A get's consolidation goes out on wz as the protocol numbers it, which is how a zenoh node reads
/// it, and on zenoh-pico as the number of its API's enum, one lower. Both name `LATEST` for a get
/// that leaves the mode to the library. Turned red by either library writing another number.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_gets_consolidation_reaches_the_peer_as_each_library_numbers_it() {
    let probes = Probes::build();
    let modes = ["none", "monotonic", "latest", "auto"];
    each_its_own(
        &[JudgedCell::named("z_get 0 scene-consolidation-byte")],
        Answer {
            said: modes.map(|mode| probes.pico_told(mode).consolidation),
            own: [0, 1, 2, 2].map(Some),
        },
        Answer {
            said: modes.map(|mode| probes.wz_told(mode).consolidation),
            own: [1, 2, 3, 3].map(Some),
        },
    );
}
