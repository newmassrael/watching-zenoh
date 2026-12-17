// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.27 `api-compat-c` — the VALUES every `*_options_default` writes, compiled once against the
//! real zenoh-c and once against wz, and compared byte for byte: the zenoh-c twin of
//! `pico_option_defaults_twice_and_diff`, whose module doc says why a layout gate and a symbol census
//! do not cover it.
//!
//! ## The population, and how a function is measured
//!
//! The population is every `*_options_default` the oracle LIBRARY exports that its header declares:
//! what a program can link under the oracle's feature set, not a list written here. The struct
//! each fills is the one its declaration names.
//!
//! Each function is called twice on a buffer of the struct's size, once filled with `0x00` and once
//! with `0xff`. A byte the two calls leave equal was WRITTEN, to that value; a byte that follows the
//! fill was left alone. A byte the reference writes that wz writes otherwise, or leaves alone, is a
//! difference; a byte the reference leaves alone is padding or a field the default leaves to the
//! caller, whatever wz writes there.
//!
//! The reference arm's content is asserted BEFORE the comparison: two renderings that wrote
//! nothing are equal and prove nothing.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    assert_zenoh_c_arm_pairing, compile_zenoh_c_example, wz_capi_c_cdylib, zenoh_c_oracle,
    zenoh_c_shared_library,
};

/// Every `(function, struct type)` a header in `include` declares as
/// `void <name>_options_default(struct <type> *this_);`, in name order. A declaration may be
/// wrapped over lines (its `ZENOHC_API` on a line of its own), so the scan reads the text with its
/// whitespace as one space; only a declaration counts, the token before the name `void`.
fn declared_defaults(include: &Path) -> Vec<(String, String)> {
    let mut found: BTreeSet<(String, String)> = BTreeSet::new();
    let mut headers: Vec<_> = std::fs::read_dir(include)
        .unwrap_or_else(|e| panic!("read {}: {e}", include.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "h"))
        .collect();
    headers.sort();
    for header in headers {
        let text = std::fs::read_to_string(&header).expect("read a header");
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut from = 0;
        while let Some(at) = flat[from..].find("_options_default(") {
            let end_of_name = from + at + "_options_default".len();
            from = end_of_name;
            let name_start = flat[..end_of_name]
                .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .map_or(0, |i| i + 1);
            let name = &flat[name_start..end_of_name];
            if !flat[..name_start].trim_end().ends_with("void") {
                continue;
            }
            let params = &flat[end_of_name + 1..];
            let Some(close) = params.find(')') else {
                continue;
            };
            let param = params[..close].trim();
            let param = param.strip_prefix("struct ").unwrap_or(param);
            let Some(star) = param.find('*') else {
                continue;
            };
            let ty = param[..star].trim();
            if ty.is_empty() || ty.contains(' ') {
                continue;
            }
            found.insert((name.to_owned(), format!("struct {ty}")));
        }
    }
    found.into_iter().collect()
}

/// Every `*_options_default` the library exports.
fn exported_defaults(lib: &Path) -> BTreeSet<String> {
    let out = Command::new("nm")
        .args(["-D", "--defined-only"])
        .arg(lib)
        .output_bounded()
        .expect("spawn nm");
    assert!(out.status.success(), "nm failed on {}", lib.display());
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_whitespace().last())
        .filter(|s| s.ends_with("_options_default"))
        .map(str::to_owned)
        .collect()
}

/// The C program: for each function, a call on a zero-filled and on a ones-filled buffer of its
/// struct's size, printed as `name size=N bytes=..`, each byte the two calls agree on as two hex
/// digits and each they do not as `??`.
fn probe_source(population: &[(String, String)]) -> String {
    let mut src = String::from(
        r#"#include <stdio.h>
#include <string.h>
#include "zenoh.h"

static void report(const char *name, const unsigned char *a, const unsigned char *b, size_t n) {
    printf("%s size=%zu bytes=", name, n);
    for (size_t i = 0; i < n; i++) {
        if (a[i] == b[i]) {
            printf("%02x", a[i]);
        } else {
            printf("??");
        }
    }
    printf("\n");
}

int main(void) {
"#,
    );
    for (name, ty) in population {
        src.push_str(&format!(
            "    {{\n        _Alignas(16) unsigned char a[sizeof({ty})];\n        \
             _Alignas(16) unsigned char b[sizeof({ty})];\n        \
             memset(a, 0x00, sizeof a);\n        memset(b, 0xff, sizeof b);\n        \
             {name}(({ty} *)a);\n        {name}(({ty} *)b);\n        \
             report(\"{name}\", a, b, sizeof a);\n    }}\n"
        ));
    }
    src.push_str("    return 0;\n}\n");
    src
}

/// One rendered line as `(name, size, bytes)`, the bytes split into their two-character tokens.
fn parse(line: &str) -> (String, usize, Vec<String>) {
    let mut parts = line.split(' ');
    let name = parts.next().expect("a name").to_owned();
    let size = parts
        .next()
        .and_then(|s| s.strip_prefix("size="))
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("no size in {line:?}"));
    let hex = parts
        .next()
        .and_then(|s| s.strip_prefix("bytes="))
        .unwrap_or_else(|| panic!("no bytes in {line:?}"));
    let tokens = hex
        .as_bytes()
        .chunks(2)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect();
    (name, size, tokens)
}

/// Every difference between the reference's rendering of one default and wz's, by the rule in
/// the module doc.
fn differences(
    reference: &(String, usize, Vec<String>),
    wz: &(String, usize, Vec<String>),
) -> Vec<String> {
    if reference.1 != wz.1 {
        return vec![format!(
            "{}: sizeof is {} on the reference and {} on wz",
            reference.0, reference.1, wz.1
        )];
    }
    let mut out = Vec::new();
    for (i, (r, w)) in reference.2.iter().zip(&wz.2).enumerate() {
        match (r.as_str(), w.as_str()) {
            ("??", _) => {}
            (written, "??") => out.push(format!(
                "{}: byte {i} is written {written} by zenoh-c and left alone by wz",
                reference.0
            )),
            (r, w) if r == w => {}
            (r, w) => out.push(format!(
                "{}: byte {i} is {r} on the reference and {w} on wz",
                reference.0
            )),
        }
    }
    out
}

/// Compile the probe against the oracle's header, linked to `link` in `libdir`, and run it.
fn run_arm(dir: &Path, include: &Path, libdir: &Path, link: &str, source: &str) -> Vec<String> {
    let src_dir = dir.join("src");
    std::fs::create_dir_all(&src_dir).expect("probe source dir");
    std::fs::write(src_dir.join("wz_option_defaults.c"), source).expect("write the probe");
    let exe = compile_zenoh_c_example("wz_option_defaults", dir, include, &src_dir, libdir, link)
        .unwrap_or_else(|diag| {
            panic!("the option-default probe does not link against {link}:\n{diag}")
        });
    let ran = Command::new(&exe)
        .env("LD_LIBRARY_PATH", libdir)
        .output_bounded()
        .unwrap_or_else(|e| panic!("{link}: run the probe: {e}"));
    assert!(
        ran.status.success(),
        "{link}: the probe exited {:?}\n{}",
        ran.status,
        String::from_utf8_lossy(&ran.stderr)
    );
    String::from_utf8_lossy(&ran.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

// wz-proves: api-compat-c wz->zenoh-c partial
#[test]
#[ignore = "reads the installed zenoh-c oracle; run by run-ci Layer C1cc \
            (which builds the matching ABI arm this needs)"]
fn every_options_default_writes_the_values_libzenohc_writes() {
    let (include, _, _) = zenoh_c_oracle();
    assert_zenoh_c_arm_pairing(&include);
    let reference_lib = zenoh_c_shared_library();
    let exported = exported_defaults(&reference_lib);
    let population: Vec<(String, String)> = declared_defaults(&include)
        .into_iter()
        .filter(|(name, _)| exported.contains(name))
        .collect();
    assert!(
        population.len() >= 20,
        "only {} defaults are both exported and declared ({} exported); the oracle is not the \
         real one",
        population.len(),
        exported.len()
    );

    let source = probe_source(&population);
    let dir = tempfile::tempdir().expect("tempdir");
    let reference_dir = dir.path().join("reference");
    let wz_dir = dir.path().join("wz");
    let reference = run_arm(
        &reference_dir,
        &include,
        reference_lib.parent().expect("libzenohc.so has a parent"),
        "zenohc",
        &source,
    );
    let wz_lib = wz_capi_c_cdylib();
    let wz = run_arm(
        &wz_dir,
        &include,
        wz_lib.parent().expect("the cdylib has a parent"),
        "wz_capi_c",
        &source,
    );

    assert_eq!(
        reference.len(),
        population.len(),
        "the reference probe printed {} lines for {} functions",
        reference.len(),
        population.len()
    );
    assert_eq!(wz.len(), population.len(), "the wz probe's line count");
    let reference: Vec<_> = reference.iter().map(|l| parse(l)).collect();
    let wz: Vec<_> = wz.iter().map(|l| parse(l)).collect();
    assert!(
        reference.iter().any(|r| r.2.iter().any(|t| t != "??")),
        "no reference default wrote a byte, so this leg measures nothing"
    );

    let mut found = Vec::new();
    for (r, w) in reference.iter().zip(&wz) {
        assert_eq!(r.0, w.0, "the two probes print in the same order");
        found.extend(differences(r, w));
    }
    assert!(
        found.is_empty(),
        "wz's option defaults differ from the real zenoh-c's ({} in all):\n{}",
        found.len(),
        found.join("\n")
    );
}
