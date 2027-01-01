// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A program written before a door's answer changed does not compile against these headers. The
//! five doors below answered `true` for yes and now answer a code, `Z_OK` for yes, with the same
//! arguments, so a program built unchanged would read every answer backwards: each has a new name.
//! `zext_replay_subscriber_new` took no storage, so its programs lost their door with it, and
//! the lifetime of the storage a subscriber now lies in is stated at the door that takes it.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// A call of `door` as a program writes it, in a function of its own.
fn program(door: &str, params: &str, args: &str) -> String {
    format!(
        "#include <zenoh-pico.h>\n#include <zext.h>\n\
         void calls({params}) {{ (void){door}({args}); }}\n"
    )
}

/// zenoh-pico's headers with a `config.h` of every feature on, written under `include`: what the
/// package writes for its own build, as far as a header's declarations read it.
fn pico_headers(include: &Path) {
    let tree = wz_codegen_build::data_dir("vendor/zenoh-pico/include");
    copy(&tree, include);
    let template = std::fs::read_to_string(tree.join("zenoh-pico/config.h.in"))
        .expect("the zenoh-pico submodule is checked out");
    let config: String = template
        .lines()
        // A switch with no value is on; the one with a value names a platform header, which the
        // compiler's own switch picks.
        .filter(|line| !(line.starts_with("#cmakedefine") && line.contains('@')))
        .map(|line| line.replacen("#cmakedefine", "#define", 1))
        .filter(|line| !line.starts_with("//"))
        .map(|line| {
            let mut out = String::new();
            let mut rest = line.as_str();
            while let Some((before, tail)) = rest.split_once('@') {
                let (name, after) = tail.split_once('@').expect("a name ends with its sign");
                out.push_str(before);
                // A link's headers reach for its platform's libraries, which a door's
                // declaration needs none of.
                out.push(if name.starts_with("Z_FEATURE_LINK_") {
                    '0'
                } else {
                    '1'
                });
                rest = after;
            }
            out + rest + "\n"
        })
        .collect();
    std::fs::write(include.join("zenoh-pico/config.h"), config).expect("a writable directory");
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a writable directory");
    for entry in std::fs::read_dir(from).expect("a readable directory") {
        let entry = entry.expect("a readable entry");
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if from.is_dir() {
            copy(&from, &to);
        } else {
            std::fs::copy(&from, &to).expect("a header is copied");
        }
    }
}

/// What the C compiler says of `source`, or `None` where it reads it.
fn refused(dir: &Path, source: &str) -> Option<String> {
    const FEATURES: [&str; 10] = [
        "E2E_RECEIVER",
        "E2E_SENDER",
        "E2E_SENDER_DEMUX",
        "INSTANCE_KEY",
        "OPEN_DECLARED",
        "OPEN_TABLE",
        "OPEN_TABLE_TOOL",
        "REPLAY_CACHE",
        "SEGMENT_SENDER",
        "TRANSFER_SENDER",
    ];
    let file = dir.join("program.c");
    std::fs::write(&file, source).expect("a writable directory");
    let compiler = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
    let port = wz_codegen_build::data_dir("crates/wz-capi-port/include");
    let done = Command::new(compiler)
        .args([
            "-std=gnu11",
            "-D_GNU_SOURCE",
            "-DZENOH_LINUX",
            "-fsyntax-only",
        ])
        .arg("-Werror=implicit-function-declaration")
        .args(FEATURES.map(|feature| format!("-DZEXT_FEATURE_{feature}=1")))
        .arg("-I")
        .arg(dir.join("include"))
        .arg("-I")
        .arg(port)
        .arg(&file)
        .output()
        .expect("a C compiler runs");
    (!done.status.success()).then(|| String::from_utf8_lossy(&done.stderr).into_owned())
}

#[test]
fn a_program_written_for_a_door_that_answered_a_bool_does_not_compile() {
    let dir = Directory::new("renamed-doors");
    pico_headers(&dir.0.join("include"));
    // Each door: its old name, its new one, and the arguments both take.
    let doors = [
        (
            "zext_e2e_sender_get_next",
            "zext_e2e_sender_get_next_counter",
            "const zext_loaned_e2e_sender_t *a, uint64_t *out",
            "a, 0, out",
        ),
        (
            "zext_transfer_sender_get_next",
            "zext_transfer_sender_get_next_number",
            "const zext_loaned_transfer_sender_t *a, uint64_t *out",
            "a, out",
        ),
        (
            "zext_segment_sender_get_next",
            "zext_segment_sender_get_next_number",
            "const zext_loaned_segment_sender_t *a, uint64_t *out",
            "a, out",
        ),
        (
            "zext_e2e_receiver_get_slot_sender",
            "zext_e2e_receiver_get_slot_sender_id",
            "const zext_loaned_e2e_receiver_t *a, uint64_t *out",
            "a, 0, out",
        ),
        (
            "zext_instance_keyer_flush",
            "zext_instance_keyer_flush_report",
            "const zext_loaned_instance_keyer_t *a, zext_instance_key_t *out",
            "a, 0, out",
        ),
    ];
    for (old, new, params, args) in doors {
        let said = refused(&dir.0, &program(old, params, args))
            .unwrap_or_else(|| panic!("a program of {old} still compiles"));
        assert!(said.contains(old), "{said}");
        // CONTROL: the headers are read, and the door stands under its new name.
        assert_eq!(refused(&dir.0, &program(new, params, args)), None, "{new}");
    }
    let old = "zext_replay_subscriber_new";
    let said = refused(&dir.0, &program(old, "void", "0, 0, 0, 0, 0, 0, 0"))
        .unwrap_or_else(|| panic!("a program of {old} still compiles"));
    assert!(said.contains(old), "{said}");
}

/// The functions that make a table and tell one are a host's library's (`wz_open_table.h`), so the
/// headers of the library a device runs declare neither, whatever a program switches on.
#[test]
fn the_headers_of_the_device_s_library_declare_no_function_that_makes_a_table() {
    let dir = Directory::new("tool-doors");
    pico_headers(&dir.0.join("include"));
    let doors = [
        (
            "zext_open_table_from_config",
            "z_owned_slice_t *t, const z_loaned_config_t *c",
            "t, c, 0",
        ),
        (
            "zext_open_table_to_text",
            "z_owned_string_t *t, const void *b",
            "t, b, 0",
        ),
    ];
    for (old, params, args) in doors {
        let said = refused(&dir.0, &program(old, params, args))
            .unwrap_or_else(|| panic!("a program of {old} still compiles"));
        assert!(said.contains(old), "{said}");
    }
    // CONTROL: the function a device opens from a table by stands.
    let opens = program(
        "zext_open_from",
        "z_owned_session_t *s, const zext_open_table_t *t",
        "s, t, 0, 0, 0, 0",
    );
    assert_eq!(refused(&dir.0, &opens), None);
}

/// A directory of this test, removed as the test ends however it ends.
struct Directory(PathBuf);

impl Directory {
    fn new(of: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("wz-{of}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a writable temporary directory");
        Self(dir)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
