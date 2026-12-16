// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.27 `api-compat-c` — every owned type through the move rule, on wz and on the real
//! library.
//!
//! The list of types is the header's: the probe is written from `zenoh.h` as the C preprocessor
//! reads it (`wz_integration_tests::owned_probe`), one walk for every `z_internal_*_null` of an
//! owned type it declares, so a type upstream adds is walked the first time the leg runs and a type
//! whose doors wz lacks fails the link of the wz arm. The walk is the move zenoh-c's header
//! writes (`z_*_take` copies the value and nulls the source, which its guide calls the
//! "gravestone" state, "like after a drop operation"): a null, what the check says of it, a move
//! of that gravestone over a junk target, what the check says of both sides, a drop of each
//! gravestone; a closure is made live too, moved, dropped twice and made with no call.
//!
//! No answer is written here. The real `libzenohc.so` runs the same program and its lines are the
//! expected ones, compared line by line; the reference arm must walk the controls and say a made
//! closure holds a value, or the comparison could pass while measuring nothing.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_zenoh_c_example, wz_capi_c_cdylib, zenoh_c_oracle, zenoh_c_shared_library,
};
use wz_integration_tests::owned_probe;

/// The probe of the header, compiled once and linked twice, both run: the two stdouts and the
/// types walked whole.
fn run_both_arms(include: &Path, libdir_ref: &Path) -> (String, String, Vec<String>) {
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let args = vec!["-std=c11".to_owned(), format!("-I{}", include.display())];
    let header = owned_probe::preprocessed(dir.path(), "zenoh.h", &args);
    let (probe, walked) = owned_probe::probe("zenoh.h", &owned_probe::declarations(&header));
    let src_dir = dir.path().join("src");
    std::fs::create_dir_all(&src_dir).expect("probe source dir");
    std::fs::write(src_dir.join("wz_owned_gravestone.c"), probe).expect("write the probe source");

    let lib = wz_capi_c_cdylib();
    let wz_libdir = lib.parent().expect("cdylib has a parent").to_path_buf();
    let on_wz = compile_zenoh_c_example(
        "wz_owned_gravestone",
        dir.path(),
        include,
        &src_dir,
        &wz_libdir,
        "wz_capi_c",
    )
    .unwrap_or_else(|diag| {
        panic!(
            "§5.27 api-compat-c: the owned-type probe does NOT link against wz's C-ABI cdylib: \
             an owned type the header declares has a door wz does not export.\n{diag}"
        )
    });
    let ref_dir = dir.path().join("reference");
    std::fs::create_dir_all(&ref_dir).expect("reference build dir");
    let on_ref = compile_zenoh_c_example(
        "wz_owned_gravestone",
        &ref_dir,
        include,
        &src_dir,
        libdir_ref,
        "zenohc",
    )
    .unwrap_or_else(|diag| {
        panic!("the owned-type probe does not link against the REAL libzenohc.so\n{diag}")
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
    let (ref_ok, ref_stdout) = run(&on_ref, libdir_ref);
    assert!(
        ref_ok,
        "the REFERENCE arm failed, so this machine's oracle cannot serve as one here.\n{ref_stdout}"
    );
    assert!(
        wz_ok,
        "the owned-type probe exited non-zero on wz's C ABI. Its stdout up to the failure:\n\
         {wz_stdout}"
    );
    (wz_stdout, ref_stdout, walked)
}

/// THE GATE: every owned type zenoh-c's header declares follows the move rule on wz's C ABI as
/// it does on the real library.
///
/// `partial`: the owned-type rule of the C ABI, not the rest of it.
// wz-proves: api-compat-c wz->zenoh-c partial
#[test]
#[ignore = "reads the installed zenoh-c oracle; run by run-ci Layer C1cc"]
fn every_owned_type_on_wz_capi_c_follows_the_move_rule_as_real_libzenohc() {
    let (include, _libdir, _) = zenoh_c_oracle();
    // The reference arm is reached through the REGISTERED resolver, not through a path join,
    // which is what lets Layer A4's classifier see this file links a foreign library.
    let reference = zenoh_c_shared_library();
    let libdir_ref = reference
        .parent()
        .expect("the reference library has a parent")
        .to_path_buf();
    let (wz_stdout, ref_stdout, walked) = run_both_arms(&include, &libdir_ref);

    // Asserted BEFORE the diff: two empty captures are equal, and a header read wrong walks
    // nothing on both arms.
    for control in [
        "z_owned_session_t",
        "z_owned_config_t",
        "z_owned_closure_sample_t",
    ] {
        assert!(
            walked.iter().any(|ty| ty == control),
            "the probe does not walk `{control}`, which zenoh-c's header declares: the header \
             was read wrong. It walked {} type(s): {walked:?}",
            walked.len()
        );
    }
    assert!(
        ref_stdout.lines().count() > walked.len() * 3,
        "the reference arm printed {} line(s) for {} type(s) — the probe did not run.\n\
         {ref_stdout}",
        ref_stdout.lines().count(),
        walked.len()
    );
    // The probe's positive control: a check that reads nothing would say 0 of every gravestone
    // on both arms. The reference says a made closure holds a value, so the check is read.
    assert_eq!(
        line_value(&ref_stdout, "z_owned_closure_sample_t: made check"),
        "1",
        "the reference does not say a made closure holds a value, so every 0 below would be \
         uninformative.\n{ref_stdout}"
    );

    let wz: Vec<&str> = wz_stdout.lines().collect();
    let reference: Vec<&str> = ref_stdout.lines().collect();
    let mut differing: Vec<String> = Vec::new();
    for (i, expected) in reference.iter().enumerate() {
        match wz.get(i) {
            Some(actual) if actual == expected => {}
            Some(actual) => differing.push(format!("  wz: {actual}\n  ref: {expected}")),
            None => differing.push(format!("  wz: <missing>\n  ref: {expected}")),
        }
    }
    for extra in wz.iter().skip(reference.len()) {
        differing.push(format!("  wz: {extra}\n  ref: <missing>"));
    }
    assert!(
        differing.is_empty(),
        "{} of {} probe line(s) differ between wz's C ABI and the real libzenohc, over {} owned \
         type(s):\n{}",
        differing.len(),
        reference.len(),
        walked.len(),
        differing.join("\n")
    );
}

/// The value after `=` on the line whose key is `key`, or a marker.
fn line_value(stdout: &str, key: &str) -> String {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .unwrap_or("<absent>")
        .to_owned()
}
