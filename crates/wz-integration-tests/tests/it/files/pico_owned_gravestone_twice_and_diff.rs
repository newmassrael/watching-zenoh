// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.27 `api-compat-pico` — every owned type through the move rule, on wz and on the real
//! library.
//!
//! The list of types is the header's: the probe is written from `zenoh-pico.h` as the C
//! preprocessor reads it for the reference build (`wz_integration_tests::owned_probe`), one walk
//! for every `z_internal_*_null` of an owned type it declares, so a type upstream adds is walked
//! the first time the leg runs and a type whose doors wz lacks fails the link of the wz arm. The
//! walk is the rule `_Z_OWNED_FUNCTIONS_*` states: a null, what the check says of it, a move of
//! that gravestone over a junk target, what the check says of both sides, a drop of each
//! gravestone; a closure is made live too, moved, dropped twice and made with no call.
//!
//! No answer is written here. The real `libzenohpico.so` runs the same program and its lines are
//! the expected ones, compared line by line; the reference arm must walk the controls and say a
//! made closure holds a value, or the comparison could pass while measuring nothing. A type the
//! header declares no check of (zenoh-pico's system types, whose null is no write) is named and
//! not walked, alike on both arms.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_pico_source, wz_capi_pico_cdylib, zenoh_pico_include_dirs, zenoh_pico_library_dir,
    zenoh_pico_shared_library,
};
use wz_integration_tests::owned_probe;

/// The probe of the header, compiled once and linked twice, both run: the two stdouts and the
/// types walked whole.
fn run_both_arms() -> (String, String, Vec<String>) {
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let includes = zenoh_pico_include_dirs();
    let mut args = vec!["-DZENOH_LINUX".to_owned()];
    args.extend(includes.iter().map(|inc| format!("-I{}", inc.display())));
    let header = owned_probe::preprocessed(dir.path(), "zenoh-pico.h", &args);
    let (probe, walked) = owned_probe::probe("zenoh-pico.h", &owned_probe::declarations(&header));
    let src = dir.path().join("wz_pico_owned_gravestone.c");
    std::fs::write(&src, probe).expect("write the probe source");

    let cdylib = wz_capi_pico_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent").to_path_buf();
    let on_wz = compile_pico_source(&src, dir.path(), &includes, &wz_libdir, "wz_capi_pico")
        .unwrap_or_else(|diag| {
            panic!(
                "§5.27 api-compat-pico: the owned-type probe does NOT link against wz's pico \
                 cdylib: an owned type the header declares has a door wz does not export.\n{diag}"
            )
        });
    // Through the REGISTERED resolver, not a path join — Layer A4 reads a file's foreign class
    // off the resolver functions it names.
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
            panic!("the owned-type probe does not link against the REAL libzenohpico.so\n{diag}")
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
        "the REFERENCE arm failed, so this machine's oracle cannot serve as one here.\n{ref_stdout}"
    );
    assert!(
        wz_ok,
        "the wz arm exited non-zero. Its stdout up to the failure:\n{wz_stdout}"
    );
    (wz_stdout, ref_stdout, walked)
}

/// THE GATE: every owned type zenoh-pico's header declares follows the move rule on wz's pico
/// ABI as it does on the real library.
///
/// `partial`: the owned-type rule of the pico ABI, not the rest of it.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "reads the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn every_owned_type_on_wz_capi_pico_follows_the_move_rule_as_real_libzenohpico() {
    zenoh_pico_shared_library();
    let (wz_stdout, ref_stdout, walked) = run_both_arms();

    // Asserted BEFORE the diff: two empty captures are equal, and a header read wrong walks
    // nothing on both arms.
    for control in [
        "z_owned_session_t",
        "z_owned_config_t",
        "z_owned_closure_sample_t",
    ] {
        assert!(
            walked.iter().any(|ty| ty == control),
            "the probe does not walk `{control}`, which zenoh-pico's header declares: the \
             header was read wrong. It walked {} type(s): {walked:?}",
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
        "{} of {} probe line(s) differ between wz's pico ABI and the real libzenohpico, over {} \
         owned type(s):\n{}",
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
