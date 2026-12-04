// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one reader of the Rust corpus of a watching-zenoh tree.
//!
//! A gate asks a [`Corpus`] for the files of a tree, and asks each [`SourceFile`] for what it
//! needs: its text, the text with comments (and, on request, literal bodies) blanked, and its
//! syntax (items, structs, the spans that exist only in a test build, its module declarations).
//! Each is computed on first use and at most once per file per process, so gates that run in one
//! process over one corpus share one lex and one parse of every file.
//!
//! Every offset this crate hands out is a byte offset into the file's own text. The blanked text
//! has the same length and the same line breaks as the text, so an offset found in one is the
//! same place in the other and in the syntax.

mod cfg;
mod lines;
mod modules;
mod strip;
mod syntax;
mod tree;

pub use lines::LineIndex;
pub use strip::{strip, Literals};
pub use syntax::{ItemSpan, ModDecl, StructDef, StructField, Syntax};
pub use tree::{Corpus, Error, ObjectId, Result, SourceFile};

/// Whether `path` (relative to the root, `/`-separated) is under a crate's `tests/`, the
/// integration tests cargo builds as crates of their own.
pub fn is_integration_test(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    parts.len() > 3 && parts[0] == "crates" && parts[2] == "tests"
}

#[cfg(test)]
mod tests {
    use super::is_integration_test;

    #[test]
    fn integration_tests_are_a_crates_tests_directory() {
        assert!(is_integration_test("crates/a/tests/it.rs"));
        assert!(is_integration_test("crates/a/tests/common/mod.rs"));
        assert!(!is_integration_test("crates/a/src/tests.rs"));
        assert!(!is_integration_test("crates/tests/it.rs"));
        assert!(!is_integration_test("tools/a/tests/it.rs"));
    }
}
