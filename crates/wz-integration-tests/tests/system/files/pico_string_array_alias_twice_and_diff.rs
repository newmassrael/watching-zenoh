// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.27 `api-compat-pico` — does `z_string_array_push_by_alias` ALIAS?
//!
//! ## The discriminator
//!
//! An alias and a copy are indistinguishable on every read path — `len`, `get`,
//! `is_empty` all answer identically. They differ on exactly one question: does
//! the entry DESCRIBE the caller's bytes? The probe asks it by pointer
//! identity, and corroborates with the consequence (mutate the source buffer
//! afterwards and see whether the array moves).
//!
//! It asks twice, once after the aliasing push alone and once after a push that
//! finds the array full, because the two libraries part between them:
//!
//! * the header says the string is pushed by alias, and on both libraries the
//!   first entry is the caller's bytes;
//! * zenoh-pico's array then moves its strings to a wider row, and its move of
//!   an aliased one copies the bytes (`vendor/zenoh-pico/src/collections/slice.c`
//!   @ `z_result_t _z_slice_move(_z_slice_t *dst, _z_slice_t *src) {`), so how
//!   many strings the program pushed decides whether it reads the program's
//!   bytes or a copy. That is a zenoh-pico defect (cell
//!   `z_string_array_push_by_alias 0 scene-grown`), not followed: wz's entry is
//!   an alias whatever is pushed after it.
//!
//! ## Why this cannot be a vacuous pass
//!
//! A probe blind to aliasing would answer 0 everywhere. So the probe first
//! proves it can SEE one: the `z_view_string_t` it hands to the push aliases
//! the caller's buffer, and the same pointer-identity comparison detects that
//! (`view.is_caller_buffer=1`, asserted on BOTH arms). The entry pushed by copy
//! is its other side: 0 on both.
//!
//! ## What this leg deliberately does NOT probe
//!
//! POINTER STABILITY across a growing push. wz keeps each entry in a block of
//! its own, so a pointer `z_string_array_get` handed out stays valid after a
//! reallocating push; upstream's `_z_string_svec_t` stores entries inline and
//! the same program reads freed memory there. That belongs in a wz-side test,
//! which `string_array.rs` has.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_pico_source, wz_capi_pico_cdylib, zenoh_pico_include_dirs, zenoh_pico_library_dir,
    zenoh_pico_shared_library,
};
use wz_integration_tests::two_libraries::{each_its_own, lines_agree, Answer, JudgedCell};

/// The probe.
///
/// Every constructor gets its own statement before the value is read. Folding a
/// constructor and an accessor into one `printf` leaves them unsequenced, and
/// R311y568 shipped exactly that on the sibling ABI: gcc evaluated the accessor
/// first and the leg compared two arms' stack junk for a round. Layer C0's
/// unsequenced-probe lint now rejects the shape, and this file is written the
/// way the lint requires.
const PROBE: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

/* Print one entry by index, or say it is absent. */
static void show(const char *label, const z_loaned_string_array_t *arr, size_t k) {
    const z_loaned_string_t *s = z_string_array_get(arr, k);
    if (s == NULL) {
        printf("%s=<null>\n", label);
        return;
    }
    printf("%s=%.*s\n", label, (int)z_string_len(s), z_string_data(s));
}

int main(void) {
    z_owned_string_array_t arr;
    z_string_array_new(&arr);
    printf("new.len=%zu\n", z_string_array_len(z_string_array_loan(&arr)));

    /* Buffers the PROGRAM owns, so the mutation below is the program's and not
       the library's. Both start with the SAME bytes: a difference after the
       mutation is then attributable to the push spelling and to nothing else. */
    char alias_buf[8];
    char copy_buf[8];
    memcpy(alias_buf, "SAME", 5);
    memcpy(copy_buf, "SAME", 5);

    z_view_string_t alias_view;
    z_view_string_t copy_view;
    z_result_t arc = z_view_string_from_str(&alias_view, alias_buf);
    z_result_t crc = z_view_string_from_str(&copy_view, copy_buf);
    printf("view.rc=%d/%d\n", (int)arc, (int)crc);
    /* Whether the VIEW itself aliases. If it does not, no push spelling can
       ever be observed to alias through this route and the distinction is
       unreachable from C -- which is a finding about the API, not about wz. */
    printf("view.is_caller_buffer=%d\n",
           (int)(z_string_data(z_view_string_loan(&alias_view)) == alias_buf));

    size_t n1 = z_string_array_push_by_alias(z_string_array_loan_mut(&arr),
                                             z_view_string_loan(&alias_view));
    printf("push_by_alias.len=%zu\n", n1);
    {
        const z_loaned_string_t *first = z_string_array_get(z_string_array_loan(&arr), 0);
        printf("alone.alias.is_caller_buffer=%d\n", (int)(z_string_data(first) == alias_buf));
    }
    /* The array holds one string and has room for one, so this push widens it. */
    size_t n2 = z_string_array_push_by_copy(z_string_array_loan_mut(&arr),
                                            z_view_string_loan(&copy_view));
    printf("push_by_copy.len=%zu\n", n2);

    /* BEFORE: both entries must read back as the bytes that were pushed. This
       is the leg's own precondition -- if the two already differ here, the
       mutation below proves nothing. */
    show("before.alias", z_string_array_loan(&arr), 0);
    show("before.copy", z_string_array_loan(&arr), 1);

    /* THE DIRECT QUESTION: does the entry describe the CALLER'S bytes? A
       pointer value cannot be diffed across arms, but its IDENTITY with a
       buffer this program owns can -- and that is precisely what "alias" means.
       It is stronger than the mutation below, which only observes a
       consequence. */
    {
        const z_loaned_string_t *a0 = z_string_array_get(z_string_array_loan(&arr), 0);
        const z_loaned_string_t *c0 = z_string_array_get(z_string_array_loan(&arr), 1);
        printf("grown.alias.is_caller_buffer=%d\n", (int)(z_string_data(a0) == alias_buf));
        printf("copy.is_caller_buffer=%d\n", (int)(z_string_data(c0) == copy_buf));
    }

    /* THE DISCRIMINATOR. */
    alias_buf[0] = 'X';
    copy_buf[0] = 'X';

    show("after.alias", z_string_array_loan(&arr), 0);
    show("after.copy", z_string_array_loan(&arr), 1);

    printf("final.len=%zu\n", z_string_array_len(z_string_array_loan(&arr)));
    z_string_array_drop(z_string_array_move(&arr));
    printf("done\n");
    return 0;
}
"#;

/// Compile once, link twice, run both, return the two stdouts.
fn run_both_arms() -> (String, String) {
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let src = dir.path().join("wz_pico_string_array_alias.c");
    std::fs::write(&src, PROBE).expect("write the probe source");
    let includes = zenoh_pico_include_dirs();

    let cdylib = wz_capi_pico_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent").to_path_buf();
    let on_wz = compile_pico_source(&src, dir.path(), &includes, &wz_libdir, "wz_capi_pico")
        .unwrap_or_else(|diag| {
            panic!(
                "§5.27 api-compat-pico: the string-array alias probe does NOT link \
                 against wz's pico cdylib.\n{diag}"
            )
        });

    // Through the REGISTERED resolver, not a path join — Layer A4 reads a file's
    // foreign class off the resolver functions it names.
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
                "the string-array alias probe does not link against the REAL \
                 libzenohpico.so\n{diag}"
            )
        });

    let run = |exe: &Path, libdir: &Path| -> (bool, String) {
        let out = Command::new(exe)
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
        "the REFERENCE arm failed, so this machine's oracle cannot serve as one \
         here.\n{ref_stdout}"
    );
    assert!(
        wz_ok,
        "the wz arm exited non-zero. Its stdout up to the failure:\n{wz_stdout}"
    );
    (wz_stdout, ref_stdout)
}

/// THE GATE: a string pushed by alias is the program's own on both libraries,
/// and stays it on wz where zenoh-pico's array copies it as it grows (cell
/// `z_string_array_push_by_alias 0 scene-grown`). Every other line of the probe
/// is the same on both.
///
/// Turned red by an aliasing push that copies on wz (`entry_of` keeping a copy
/// for `Kept::Alias`), and by a zenoh-pico whose array grows without copying,
/// which ends the difference.
///
/// `partial`: the string-array push pair, not the whole ABI.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "reads the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn a_string_pushed_by_alias_stays_the_programs_where_zenoh_pico_copies_it_to_grow() {
    zenoh_pico_shared_library();
    let (wz_stdout, ref_stdout) = run_both_arms();

    // Asserted BEFORE the diff: two empty captures are equal, and an equality
    // between them would report the strongest result this file can produce
    // while measuring nothing.
    assert!(
        ref_stdout.lines().count() >= 10,
        "the reference arm printed only {} line(s) — the probe did not run.\n{ref_stdout}",
        ref_stdout.lines().count()
    );

    // THE PROBE'S POSITIVE CONTROL: the `z_view_string_t` handed to the push is
    // itself an alias of the caller's buffer, and the pointer-identity
    // comparison the entries are judged by detects it.
    for (arm, stdout) in [("wz", &wz_stdout), ("reference", &ref_stdout)] {
        assert_eq!(
            line_value(stdout, "view.is_caller_buffer"),
            "1",
            "on the {arm} arm the `z_view_string_t` does not alias the caller's \
             buffer, so this probe cannot detect aliasing at all and every `0` \
             below would be uninformative.\n{stdout}"
        );
    }

    // The two lines the libraries part on, each with wz's answer and zenoh-pico's.
    let parted = [
        ("grown.alias.is_caller_buffer", "1", "0"),
        ("after.alias", "XAME", "SAME"),
    ];
    for (key, on_wz, on_reference) in parted {
        each_its_own(
            &[JudgedCell::named(
                "z_string_array_push_by_alias 0 scene-grown",
            )],
            Answer {
                said: line_value(&ref_stdout, key),
                own: on_reference.to_owned(),
            },
            Answer {
                said: line_value(&wz_stdout, key),
                own: on_wz.to_owned(),
            },
        );
    }
    for (key, value) in [
        ("alone.alias.is_caller_buffer", "1"),
        ("copy.is_caller_buffer", "0"),
        ("after.copy", "SAME"),
    ] {
        assert_eq!(line_value(&ref_stdout, key), value, "{key}\n{ref_stdout}");
    }

    let shared = |stdout: &str| -> Vec<String> {
        stdout
            .lines()
            .filter(|line| {
                !parted
                    .iter()
                    .any(|(key, ..)| line.starts_with(&format!("{key}=")))
            })
            .map(str::to_owned)
            .collect()
    };
    let (wz, reference) = (shared(&wz_stdout), shared(&ref_stdout));
    let wz: Vec<&str> = wz.iter().map(String::as_str).collect();
    let reference: Vec<&str> = reference.iter().map(String::as_str).collect();
    lines_agree(&wz, &reference);
}

/// The value after `=` on the line whose key is `key`, or a marker.
fn line_value(stdout: &str, key: &str) -> String {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .unwrap_or("<absent>")
        .to_owned()
}
