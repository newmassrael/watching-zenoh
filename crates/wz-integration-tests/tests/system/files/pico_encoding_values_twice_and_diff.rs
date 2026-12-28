// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `api-compat-pico` - the well-known encodings zenoh-pico's header declares as data
//! (`ZP_ENCODING_TEXT_PLAIN` and the others), and the empty id its inlined `_z_id_check` reads, named by
//! one C program that is linked with wz's library and with the real one, and what it reads of each on
//! both.
//!
//! The names are read from the header the program includes, so one it gains is asked of both
//! libraries, and one wz's library does not export stops the program at its link.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_include_dirs, zenoh_pico_library_dir,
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

/// What the program `text` prints, linked with the library `name` of `libdir`.
fn said_with(dir: &Path, libdir: &Path, name: &str, text: &str) -> String {
    let ran = Command::new(compiled(dir, libdir, name, text))
        .env("LD_LIBRARY_PATH", libdir)
        .output_bounded()
        .expect("run the program");
    assert!(ran.status.success(), "with {name}: {:?}", ran.status);
    String::from_utf8(ran.stdout).expect("the program prints text")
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
    let pico = said_with(dir.path(), &zenoh_pico_library_dir(), "zenohpico", &text);
    let cdylib = wz_capi_pico_cdylib();
    let wz = said_with(
        dir.path(),
        cdylib.parent().expect("the library's directory"),
        "wz_capi_pico",
        &text,
    );
    let pico: Vec<&str> = pico.lines().collect();
    assert_eq!(pico.len(), 2 + 2 * names.len(), "two lines a constant");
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
