// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the shared library exports: its own names, and none of the code built into it. A program
//! that links the device's library beside it would otherwise be handed this one's copy of a name.

#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::process::Command;

/// The shared library this test was built beside.
fn library() -> PathBuf {
    const NAME: &str = "libzext_tablegen.so";
    let test = std::env::current_exe().expect("the test's own path");
    // Where cargo puts it: beside the test in the profile's directory or its `deps`, above the test
    // where it is uplifted, or in the directory of the library's own unit beside the test's.
    let above = test
        .ancestors()
        .skip(1)
        .flat_map(|dir| [dir.to_path_buf(), dir.join("deps")]);
    let units = test
        .ancestors()
        .nth(3)
        .and_then(|units| std::fs::read_dir(units).ok());
    let beside = units
        .into_iter()
        .flatten()
        .filter_map(|unit| unit.ok())
        .map(|unit| unit.path().join("out"));
    above
        .chain(beside)
        .map(|dir| dir.join(NAME))
        .filter(|path| path.exists())
        .max_by_key(|path| path.metadata().and_then(|at| at.modified()).ok())
        .unwrap_or_else(|| panic!("cargo builds the cdylib for the test {}", test.display()))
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
        .filter(|name| !name.starts_with("zext_tablegen_"))
        .take(20)
        .collect();
    assert!(foreign.is_empty(), "{foreign:?} of {}", names.len());
    assert_eq!(
        names,
        [
            "zext_tablegen_abi_version",
            "zext_tablegen_from_document",
            "zext_tablegen_to_text",
        ]
    );
}
