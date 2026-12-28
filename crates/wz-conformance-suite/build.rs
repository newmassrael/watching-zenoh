// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Lists the files of the suite this crate carries, by their paths below `conformance/suite/` and in
//! the order of the paths. The directories are the lists: a file added to one is carried, and no
//! two changes that each add a file meet in a third.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const SUITE: &str = "../../conformance/suite";

/// The files of one list.
type Holds = fn(&str) -> bool;

const LISTS: [(&str, Holds); 3] = [
    ("documents.rs", |path| path.ends_with(".scxml")),
    ("purposes.rs", |path| toml_below("purposes/", path)),
    ("unasked.rs", |path| toml_below("unasked/", path)),
];

fn toml_below(dir: &str, path: &str) -> bool {
    path.starts_with(dir) && path.ends_with(".toml")
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={SUITE}");
    let mut files = Vec::new();
    below(Path::new(SUITE), "", &mut files);
    files.sort_unstable();
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo names OUT_DIR"));
    for (name, holds) in LISTS {
        let mut list = String::from("&[\n");
        for path in files.iter().filter(|path| holds(path)) {
            let _ = writeln!(
                list,
                "    ({path:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{SUITE}/\", {path:?}))),"
            );
        }
        list.push_str("]\n");
        let to = out.join(name);
        std::fs::write(&to, list).unwrap_or_else(|why| panic!("write {}: {why}", to.display()));
    }
}

fn unread(dir: &Path, why: &std::io::Error) -> ! {
    panic!("read {}: {why}", dir.display())
}

/// Every file at or below `dir`, whose path below the suite is `at`, into `found`.
fn below(dir: &Path, at: &str, found: &mut Vec<String>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|why| unread(dir, &why));
    for entry in entries {
        let entry = entry.unwrap_or_else(|why| unread(dir, &why));
        let name = entry.file_name();
        let name = name
            .to_str()
            .expect("a file of the suite has a name in UTF-8");
        let path = format!("{at}{name}");
        if entry.path().is_dir() {
            below(&entry.path(), &format!("{path}/"), found);
        } else {
            found.push(path);
        }
    }
}
