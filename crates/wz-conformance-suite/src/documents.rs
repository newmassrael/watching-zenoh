// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The SCE documents of the abstract test suite as this crate carries them, so that what runs the
//! suite reads no file.

/// Every SCE document under `conformance/suite/`, by its path there, in the order of the paths. The
/// document of the test suite is none of them: [`crate::ats::committed_suite_document`] writes it.
pub const DOCUMENTS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/documents.rs"));

/// The document at `path`, below `conformance/suite/`.
pub fn document(path: &str) -> Option<&'static str> {
    DOCUMENTS
        .binary_search_by(|(held, _)| (*held).cmp(path))
        .ok()
        .map(|at| DOCUMENTS[at].1)
}

/// The path the import `src` of the document at `from` names: `src` is read from the directory of
/// the document. None when it leaves the suite.
pub fn imported(from: &str, src: &str) -> Option<String> {
    let mut path: Vec<&str> = from.split('/').collect();
    path.pop();
    for part in src.split('/') {
        match part {
            "." => {}
            ".." => {
                path.pop()?;
            }
            part => path.push(part),
        }
    }
    Some(path.join("/"))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use super::*;

    fn below(dir: &Path, at: &str, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = format!("{at}{}", entry.file_name().to_str().unwrap());
            if entry.file_type().unwrap().is_dir() {
                below(&entry.path(), &format!("{path}/"), found);
            } else {
                found.push(path);
            }
        }
    }

    /// Every file committed under `conformance/suite/`, by its path there, in their order.
    pub(crate) fn committed() -> Vec<String> {
        let mut found = Vec::new();
        let dir = wz_codegen_build::data_dir("conformance/suite");
        below(&dir, "", &mut found);
        found.sort_unstable();
        found
    }

    #[test]
    fn every_document_of_the_suite_is_carried_in_the_order_of_the_paths() {
        let mut committed = committed();
        committed.retain(|path| path.ends_with(".scxml"));
        let carried: Vec<&str> = DOCUMENTS.iter().map(|(path, _)| *path).collect();
        assert_eq!(carried, committed);
        for (path, text) in DOCUMENTS {
            assert_eq!(document(path), Some(*text), "{path}");
        }
        assert_eq!(document("ats/cases/none.scxml"), None);
    }

    const XINCLUDE: &str = "http://www.w3.org/2001/XInclude";

    /// The text of every component, by its path, and of the same after SCE's own expansion.
    fn components() -> impl Iterator<Item = (&'static str, &'static str, String)> {
        let of = DOCUMENTS
            .iter()
            .filter(|(path, _)| path.starts_with("ats/components/"));
        of.map(|(path, text)| {
            let file = wz_codegen_build::data_dir("conformance/suite").join(path);
            let expanded =
                sce_build::xinclude::expand(text, file.to_str().unwrap(), file.parent(), &[]);
            let (expanded, _, _) = expanded.unwrap_or_else(|(e, _)| panic!("{path}: {e}"));
            (*path, *text, expanded)
        })
    }

    #[test]
    fn sce_includes_each_shared_state_and_no_component_holds_one_state_twice() {
        let mut named = std::collections::BTreeSet::new();
        for (path, text, expanded) in components() {
            let written = roxmltree::Document::parse(text).unwrap();
            let includes = written.descendants();
            for node in includes.filter(|node| node.has_tag_name((XINCLUDE, "include"))) {
                named.insert(imported(path, node.attribute("href").unwrap()).unwrap());
            }
            let whole = roxmltree::Document::parse(&expanded).unwrap();
            let mut ids = std::collections::BTreeSet::new();
            for state in whole.root_element().children() {
                assert!(!state.has_tag_name((XINCLUDE, "include")), "{path}");
                if ["state", "final"].contains(&state.tag_name().name()) {
                    let id = state.attribute("id").unwrap();
                    assert!(ids.insert(id), "{path}: holds {id} twice");
                }
            }
        }
        let shared = DOCUMENTS.iter().map(|(path, _)| *path);
        let shared: Vec<_> = shared
            .filter(|path| path.starts_with("ats/states/"))
            .collect();
        assert!(named.iter().eq(shared), "{named:?}");
    }

    /// How many components may each write one state out alike, before it is written once below
    /// `ats/states/`.
    const MOST_WRITTEN_OUT: usize = 7;

    #[test]
    fn a_state_that_many_components_hold_alike_is_written_once() {
        let mut written = std::collections::BTreeMap::<String, Vec<&str>>::new();
        for (path, text) in DOCUMENTS {
            if !path.starts_with("ats/components/") && !path.starts_with("ats/states/") {
                continue;
            }
            let document = roxmltree::Document::parse(text).unwrap();
            for node in document.root_element().children() {
                if node.tag_name().name() == "state" {
                    let state = text[node.range()].split_whitespace().collect();
                    written.entry(state).or_default().push(path);
                }
            }
        }
        for paths in written.values() {
            let shared = paths.iter().find(|path| path.starts_with("ats/states/"));
            if let Some(shared) = shared {
                assert_eq!(paths.len(), 1, "include {shared} in each of {paths:?}");
            }
            assert!(
                paths.len() <= MOST_WRITTEN_OUT,
                "write the state once below ats/states/, for {paths:?}"
            );
        }
    }

    #[test]
    fn an_import_is_read_from_the_directory_of_its_document() {
        let from = "ats/ports/wire_port.scxml";
        let path = imported(from, "../../codecs/wire/stream_batch.scxml");
        assert_eq!(path.as_deref(), Some("codecs/wire/stream_batch.scxml"));
        assert_eq!(
            imported(from, "./tmp_port.scxml").as_deref(),
            Some("ats/ports/tmp_port.scxml")
        );
        assert_eq!(imported(from, "../../../Cargo.toml"), None);
    }
}
