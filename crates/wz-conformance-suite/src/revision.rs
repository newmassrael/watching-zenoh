// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which suite a verdict is of: one text for the content of every file that says what the test
//! cases are.
//!
//! The files are the ones the suite is written in: the requirements, the two proformas, the
//! structure, the protocols and the SCE documents. What is said of an implementation is no part of
//! the suite, so the answers, the upper testers' file, the verdicts expected and the records of runs
//! leave it as it is, and so does why no test case asks something.
//! Nor is the program that runs the suite, whose own build names it.

use crate::ac::AC;
use crate::answer::sha256;
use crate::ats::ATS;
use crate::documents::DOCUMENTS;
use crate::structure::{ASP, CONFIGURATIONS, PURPOSES, PURPOSE_FILES, TMP};
use crate::{PICS, PIXIT, REQUIREMENT_FILES};

/// The revision of the suite this crate carries: `sha256:` and the lowercase hex SHA-256 of its
/// files, each with its path under `conformance/suite/`.
///
/// Two builds that give the same one carry the same suite. One line changed in any of the files
/// gives another, also where no test case comes to do anything else by it. The line ends of the
/// checkout the crate was built from make no difference.
pub fn suite_revision() -> String {
    revision(&files())
}

/// Every file the suite is written in, by its path under `conformance/suite/`.
fn files() -> Vec<(&'static str, &'static str)> {
    let single = [
        ("ac.toml", AC),
        ("asp.toml", ASP),
        ("ats/ats.toml", ATS),
        ("configurations.toml", CONFIGURATIONS),
        ("pics.toml", PICS),
        ("pixit.toml", PIXIT),
        ("purposes.toml", PURPOSES),
        ("tmp.toml", TMP),
    ];
    let parts = [REQUIREMENT_FILES, PURPOSE_FILES, DOCUMENTS];
    single
        .into_iter()
        .chain(parts.into_iter().flatten().copied())
        .collect()
}

/// The digest of `files`, whatever their order: each as its path, the count of its octets and its
/// text, so that no text can stand for the end of one file and the start of the next.
fn revision(files: &[(&str, &str)]) -> String {
    let mut files = files.to_vec();
    files.sort_unstable();
    let mut whole = String::new();
    for (path, text) in files {
        let text = text.replace("\r\n", "\n");
        whole.push_str(&format!("{path}\n{}\n{text}\n", text.len()));
    }
    sha256(&whole)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::tests::committed;

    /// The files under `conformance/suite/` that say something of an implementation or of one run, or
    /// why no test case asks something.
    const NOT_OF_THE_SUITE: [&str; 6] = [
        "answers/",
        "ats/expected/",
        "ats/records/",
        "unasked.toml",
        "unasked/",
        "upper-testers.toml",
    ];

    #[test]
    fn the_revision_is_of_every_file_of_the_suite_and_of_no_other() {
        let mut held: Vec<&str> = files().into_iter().map(|(path, _)| path).collect();
        held.sort_unstable();
        let mut of_the_suite = committed();
        of_the_suite.retain(|path| !NOT_OF_THE_SUITE.iter().any(|not| path.starts_with(not)));
        assert_eq!(held, of_the_suite);
        for not in NOT_OF_THE_SUITE {
            let is_there = committed().iter().any(|path| path.starts_with(not));
            assert!(is_there, "{not} names a file");
        }
    }

    #[test]
    fn a_change_of_a_path_or_of_a_text_is_another_revision() {
        let suite = [("a", "one\ntwo\n"), ("b", "three\n")];
        let changed: [&[(&str, &str)]; 6] = [
            &[("a", "one\ntwo\n"), ("b", "four\n")],
            &[("a", "one\ntwo\n"), ("c", "three\n")],
            &[("a", "one\ntwo\n")],
            &[("a", "one\n"), ("b", "two\nthree\n")],
            &[("a", "three\n"), ("b", "one\ntwo\n")],
            &[("a", "one\ntwo\n\nb\n6\nthree\n")],
        ];
        for changed in changed {
            assert_ne!(revision(changed), revision(&suite), "{changed:?}");
        }
    }

    #[test]
    fn the_order_and_the_line_ends_of_the_files_are_no_part_of_the_revision() {
        let suite = [("a", "one\ntwo\n"), ("b", "three\n")];
        let on_windows = [("b", "three\r\n"), ("a", "one\r\ntwo\r\n")];
        assert_eq!(revision(&on_windows), revision(&suite));
    }

    #[test]
    fn the_revision_of_the_suite_is_a_named_digest() {
        let revision = suite_revision();
        let digits = revision.strip_prefix("sha256:").unwrap();
        assert_eq!(digits.len(), 64, "{revision}");
        assert_eq!(suite_revision(), revision);
    }
}
