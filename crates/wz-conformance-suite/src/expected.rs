// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The verdict each implementation is expected to have of each test case.
//!
//! `ats/expected/<purpose id>.toml` says it of one test case: the verdict of each library
//! (`[libraries]`, by its upper tester), why a library does otherwise than the purpose says
//! (`[[why]]`, with the sources that show it), and the verdict of each fault of the made
//! implementation the executor's own tests run the case over (`[faults]`, by the fault's name
//! there). The tests that run the cases read all of them ([`read`]) and name no test case
//! themselves, so a test case comes with a file of its own and changes none that another brings.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Deserialize;

use crate::ats::AtsFile;
use crate::check::resolvable_cite;
use crate::structure::Structure;

/// The format name and the one version of the files of `ats/expected/`.
pub const EXPECTED_FORMAT: &str = "wz-conformance-expected";
pub const EXPECTED_FORMAT_VERSION: u32 = 1;

/// The upper testers above the libraries of zenoh-pico's API, upstream's and wz's.
pub const OF_PICO: [&str; 2] = ["zenoh-pico", "wz-pico"];

/// The upper testers above the libraries of the Rust API and of zenoh-c's, upstream's and wz's of
/// each.
pub const OF_ZENOH: [&str; 4] = ["zenoh", "wz-zenoh", "zenoh-c", "wz-zenoh-c"];

/// What a library is said to do where its answers to the PICS do not select the test case.
pub const EXCLUDED: &str = "excluded";

/// What a run on a library ends with where octets it sent are no message its codec reads. The test
/// runtime sets it, so no branch of the test case judges them.
pub const UNREAD: &str = "error";

/// The verdicts a run is expected to end with, as the executor names them.
const VERDICTS: [&str; 3] = ["pass", "fail", "inconc"];

/// What is expected of each implementation in one test case.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    pub format: String,
    pub format_version: u32,
    /// The verdict on each library, by the id of its upper tester; [`EXCLUDED`] where its answers
    /// do not select the case, and [`UNREAD`] where it sends what no codec reads.
    pub libraries: BTreeMap<String, String>,
    /// Why the libraries that do not pass do not.
    #[serde(default)]
    pub why: Vec<Why>,
    /// The verdict on the made implementation with each of these faults. It passes without one.
    pub faults: BTreeMap<String, String>,
}

/// Why libraries do otherwise than a purpose says.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Why {
    pub libraries: Vec<String>,
    pub text: String,
    /// Where it is seen, each an anchor the upstream citation gate resolves.
    pub sources: Vec<String>,
}

impl Expected {
    /// Every violation of what the file says, by itself.
    fn check(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.format != EXPECTED_FORMAT || self.format_version != EXPECTED_FORMAT_VERSION {
            out.push(format!(
                "format {} version {}, not {EXPECTED_FORMAT} version {EXPECTED_FORMAT_VERSION}",
                self.format, self.format_version
            ));
        }
        let judged: BTreeSet<&str> = OF_PICO.into_iter().chain(OF_ZENOH).collect();
        let said: BTreeSet<&str> = self.libraries.keys().map(String::as_str).collect();
        for id in judged.difference(&said) {
            out.push(format!("says nothing of {id}"));
        }
        for id in said.difference(&judged) {
            out.push(format!("{id} is no library the cases are run on"));
        }
        for (id, verdict) in &self.libraries {
            let of_library = [EXCLUDED, UNREAD].contains(&verdict.as_str());
            if !of_library && !VERDICTS.contains(&verdict.as_str()) {
                out.push(format!("{id}: {verdict} is no verdict"));
            }
        }
        for (fault, verdict) in &self.faults {
            if !VERDICTS.contains(&verdict.as_str()) {
                out.push(format!("{fault}: {verdict} is no verdict"));
            }
        }
        if !self.faults.values().any(|verdict| verdict == "fail") {
            out.push("no fault fails it".to_owned());
        }
        self.check_why(&mut out);
        out
    }

    /// Each library that does not pass is explained once, and no other is.
    fn check_why(&self, out: &mut Vec<String>) {
        let explained: Vec<&String> = self.why.iter().flat_map(|why| &why.libraries).collect();
        for (id, verdict) in &self.libraries {
            let times = explained.iter().filter(|of| **of == id).count();
            let owed = usize::from(verdict != "pass" && verdict != EXCLUDED);
            if times != owed {
                out.push(format!(
                    "{id} is {verdict}, and explained {times} times, not {owed}"
                ));
            }
        }
        for why in &self.why {
            let of = why.libraries.join(", ");
            if why.libraries.is_empty() || why.text.trim().is_empty() || why.sources.is_empty() {
                out.push(format!(
                    "the why of {of:?} lacks a library, a text or a source"
                ));
            }
            for source in why.sources.iter().filter(|cite| !resolvable_cite(cite)) {
                out.push(format!(
                    "the why of {of}: {source} is no anchor of a source"
                ));
            }
        }
    }
}

/// What is expected in each test case the suite realises, after the case's id and in the suite's
/// order, from the directory `dir` of the files.
///
/// Refused, with every violation: a test case with no file, a file of no test case, and a file that
/// does not hold to the format.
pub fn read(dir: &Path) -> Result<Vec<(String, Expected)>, Vec<String>> {
    let one = |why: String| vec![why];
    let structure = Structure::committed().map_err(one)?;
    let ats = AtsFile::committed().map_err(one)?;
    let purposes = structure.purposes.iter().flat_map(|(_, file)| {
        let realised = |id: &&str| ats.realises(&file.part, id);
        let ids = file.purposes.iter().map(|purpose| purpose.id.as_str());
        ids.filter(realised).collect::<Vec<_>>()
    });
    read_of(dir, &purposes.collect::<Vec<_>>())
}

/// [`read`], of the test cases `ids`.
fn read_of(dir: &Path, ids: &[&str]) -> Result<Vec<(String, Expected)>, Vec<String>> {
    let mut out = Vec::new();
    let mut violations = Vec::new();
    for id in ids {
        let read = std::fs::read_to_string(dir.join(format!("{id}.toml")))
            .map_err(|why| why.to_string())
            .and_then(|text| toml::from_str::<Expected>(&text).map_err(|why| why.to_string()));
        match read {
            Ok(expected) => {
                let of_file = expected
                    .check()
                    .into_iter()
                    .map(|why| format!("{id}: {why}"));
                violations.extend(of_file);
                out.push(((*id).to_owned(), expected));
            }
            Err(why) => violations.push(format!("{id}: {why}")),
        }
    }
    let named: BTreeSet<String> = ids.iter().map(|id| format!("{id}.toml")).collect();
    let entries =
        std::fs::read_dir(dir).map_err(|why| vec![format!("{}: {why}", dir.display())])?;
    for entry in entries {
        let name = entry.map_err(|why| vec![why.to_string()])?.file_name();
        let name = name.to_string_lossy();
        if !named.contains(name.as_ref()) {
            violations.push(format!("{name}: is of no test case"));
        }
    }
    if violations.is_empty() {
        Ok(out)
    } else {
        Err(violations)
    }
}

#[cfg(test)]
mod tests {
    use wz_codegen_build::{data_dir, ScratchDir};

    use super::*;

    const HELD: &str = r#"
format = "wz-conformance-expected"
format_version = 1

[libraries]
zenoh-pico = "fail"
wz-pico = "pass"
zenoh = "pass"
wz-zenoh = "pass"
zenoh-c = "excluded"
wz-zenoh-c = "inconc"

[[why]]
libraries = ["zenoh-pico", "wz-zenoh-c"]
text = "They do otherwise."
sources = ['`vendor/zenoh-pico/src/session/interest.c` @ `// Nothing to do on unicast`']

[faults]
Silent = "inconc"
DialsAsPeer = "fail"
"#;

    /// What is refused of a directory that holds `files` for the one case TP-A-1.
    fn refused(files: &[(&str, &str)]) -> Vec<String> {
        let dir = ScratchDir::new("wz-conformance-expected");
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        read_of(dir.path(), &["TP-A-1"]).err().unwrap_or_default()
    }

    #[test]
    fn the_committed_files_say_what_is_expected_in_every_case() {
        let read = read(&data_dir("conformance/suite/ats/expected")).unwrap();
        let ats = AtsFile::committed().unwrap();
        let ids: BTreeSet<&str> = read.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ats.purposes.iter().map(String::as_str).collect());
        assert_eq!(ids.len(), read.len());
    }

    #[test]
    fn a_file_that_holds_is_read_and_a_missing_or_a_strange_one_is_refused() {
        assert_eq!(refused(&[("TP-A-1.toml", HELD)]), [""; 0]);
        let unread = HELD.replace("wz-zenoh-c = \"inconc\"", "wz-zenoh-c = \"error\"");
        assert_ne!(unread, HELD);
        assert_eq!(refused(&[("TP-A-1.toml", &unread)]), [""; 0]);
        let missing = refused(&[]);
        assert!(missing[0].starts_with("TP-A-1: "), "{missing:?}");
        let strange = refused(&[("TP-A-1.toml", HELD), ("TP-A-2.toml", HELD)]);
        assert_eq!(strange, ["TP-A-2.toml: is of no test case"]);
    }

    #[test]
    fn a_file_that_does_not_hold_is_refused_for_what_it_says() {
        for (from, to, why) in [
            ("version = 1", "version = 2", "not wz-conformance-expected"),
            ("zenoh = \"pass\"\n", "", "says nothing of zenoh"),
            ("zenoh-c = ", "zenoh-d = ", "zenoh-d is no library"),
            (
                "wz-pico = \"pass\"",
                "wz-pico = \"passes\"",
                "passes is no verdict",
            ),
            (
                "Silent = \"inconc\"",
                "Silent = \"excluded\"",
                "excluded is no verdict",
            ),
            (
                "Silent = \"inconc\"",
                "Silent = \"error\"",
                "error is no verdict",
            ),
            ("DialsAsPeer = \"fail\"", "", "no fault fails it"),
            (", \"wz-zenoh-c\"]", "]", "explained 0 times, not 1"),
            (
                "\"wz-zenoh-c\"]",
                "\"wz-pico\"]",
                "explained 1 times, not 0",
            ),
            (
                "They do otherwise.",
                " ",
                "lacks a library, a text or a source",
            ),
            (
                "vendor/zenoh-pico/",
                "vendor/other/",
                "is no anchor of a source",
            ),
        ] {
            assert!(HELD.contains(from), "{from}");
            let found = refused(&[("TP-A-1.toml", &HELD.replacen(from, to, 1))]);
            assert!(found.iter().any(|of| of.contains(why)), "{why}: {found:?}");
        }
    }
}
