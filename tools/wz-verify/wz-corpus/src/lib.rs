// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one reader of a watching-zenoh tree and of its Rust corpus.
//!
//! A gate asks a [`Corpus`] for the files of a tree (a work tree or a commit), and asks each
//! [`SourceFile`] for what it needs: its text, the text with comments (and, on request, literal
//! bodies) blanked, its syntax (items, structs, the spans that exist only in a test build, its
//! module declarations), its top-level tables and what reads them, the file read as TOML or as
//! JSON. The types of the crates and what each holds are read once over those ([`type_graph`]). Each is computed on first use and at most once per file per process, so gates that run
//! in one process over one corpus share one read, one lex and one parse of every file;
//! [`Corpus::cargo_metadata`] and [`Corpus::cargo_tree`] run one cargo per question the same
//! way, the second keeping what cargo printed where asked to ([`cargo_answers`]). A [`Tracer`] records what a run reads of the tree and beyond it ([`trace`]).
//!
//! Every offset this crate hands out is a byte offset into the file's own text. The blanked text
//! has the same length and the same line breaks as the text, so an offset found in one is the
//! same place in the other and in the syntax.
//!
//! The Python semantics a ported gate's output depends on live here too, once: `re` ([`pyre`]),
//! `str`, `os.path`, `json.dumps` and `textwrap.wrap` ([`py`]), `argparse` over a declared table
//! ([`argparse`]), a Python 3.12 parser ([`pytok`], [`pyparse`],
//! [`ast`]), PyYAML's `safe_load` ([`yaml`]), the shell reader of `lane_digest` ([`shell`]) and
//! `xml.etree.ElementTree` over expat ([`xml`]).

pub mod argparse;
pub mod ast;
pub mod cargo_answers;
mod cfg;
pub mod gate_report;
pub mod git;
pub mod hold;
pub mod item_tables;
pub mod jobs;
mod lines;
mod modules;
pub mod own_time;
pub mod parity;
pub mod py;
pub mod pyparse;
pub mod pyre;
pub mod pytok;
pub mod readings;
pub mod records;
pub mod scratch;
pub mod shapes;
pub mod shell;
mod strip;
mod syntax;
pub mod text;
pub mod trace;
mod tree;
pub mod type_graph;
pub mod xml;
pub mod yaml;

pub use gate_report::Report;
pub use item_tables::Tables;
pub use lines::LineIndex;
pub use shapes::Shapes;
pub use strip::{strip, Literals};
pub use syntax::{InlineMod, ItemSpan, ModDecl, StructDef, StructField, Syntax};
pub use trace::{Read, Tracer};
pub use tree::{
    glob_regex, CargoMetadata, CargoRun, Corpus, Entry, Error, ObjectId, Result, SourceFile,
};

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
