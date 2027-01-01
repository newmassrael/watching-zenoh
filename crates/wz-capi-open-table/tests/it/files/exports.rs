// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the shared library exports: its own names, and none of the code built into it. A program
//! that links the device's library beside it would otherwise be handed this one's copy of a name.

#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::process::Command;

/// The shared library this test was built beside.
fn library() -> PathBuf {
    let test = std::env::current_exe().expect("the test's own path");
    let deps = test.parent().expect("a directory");
    [Some(deps), deps.parent()]
        .into_iter()
        .flatten()
        .map(|dir| dir.join("libwz_open_table.so"))
        .find(|path| path.exists())
        .expect("cargo builds the cdylib beside the test")
}

/// Turned red by a link that exports the names of the static code the library is built over.
#[test]
fn the_library_exports_its_own_names_alone() {
    let nm = Command::new("nm")
        .args(["-D", "--defined-only", "--format=posix"])
        .arg(library())
        .output()
        .expect("nm runs");
    assert!(
        nm.status.success(),
        "{}",
        String::from_utf8_lossy(&nm.stderr)
    );
    let told = String::from_utf8_lossy(&nm.stdout);
    let mut names: Vec<&str> = told
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    names.sort_unstable();
    let foreign: Vec<&&str> = names
        .iter()
        .filter(|name| !name.starts_with("wz_open_table_"))
        .take(20)
        .collect();
    assert!(foreign.is_empty(), "{foreign:?} of {}", names.len());
    assert_eq!(
        names,
        [
            "wz_open_table_abi_version",
            "wz_open_table_from_document",
            "wz_open_table_to_text",
        ]
    );
}
