// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `atomic_ledger`: the atomic store's ledger as one mapping, the main file and the sealed segments
//! it lists, read and refused as mnemosyne's `AtomicStore::load` reads and refuses it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh atomic_ledger --check`,
//! and the library the ports that read a ledger entry import ([`changelog_entries`]). It is the
//! port of the script of the same name, whose output it gave byte for byte; the script now keeps
//! only `store_files` and `changelog_entries`, the reader of the ledger the modules that import it
//! share, and the rule is this file's.
//!
//! # The rule
//!
//! The ledger is the main file's unsealed entries and every segment it lists under `ledger_layout`,
//! read as `AtomicStore::load` reads them: a segment that is missing, whose bytes are not the ones
//! the main file pins, written at another schema, or holding an entry the main file or an earlier
//! segment holds is refused. From schema 49 an absent publishable field is filled from its audit
//! twin. `--check` prints the ledger's size.
//!
//! # Differences from the script
//!
//! 1. A main file or a segment that is not JSON is refused with one line naming it, where the
//!    script raises `JSONDecodeError` out of `changelog_entries`; `--check` then prints it as a
//!    refusal, exit 1, where the script prints a traceback, exit 1.
//! 2. A tree with no main file has no ledger here too, and `--check` refuses it with one line;
//!    the script's `store_files` raises `FileNotFoundError` after the empty ledger was read.
//! 3. A segment the tree does not hold is named by its path under the root the gate was given;
//!    the script prints the `OSError` of the resolved path.
//! 4. A number in an entry that is no 64-bit integer is held as the text the document writes it
//!    in (`J` has no float), so a reader that writes an entry back writes it as a string.

use std::collections::HashSet;
use std::path::Path;

use wz_corpus::py::{dumps, json_loads, normpath, py_str, sha256_hex, Dump, J};
use wz_corpus::Corpus;

use crate::gate::{Context, Docstring, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["docs/.atomic"],
    env: &[],
    outside: &["the location of the tree"],
};

/// The store's main file.
pub const STORE: &str = "docs/.atomic/workspace.atomic.json";

/// The directory the main file is in, from which a segment's `file` is read.
const STORE_DIR: &str = "docs/.atomic";

/// The audit field each publishable field mirrors, and what an absent audit field is (none:
/// `None`, else an empty list).
const TWINS: [(&str, &str, bool); 5] = [
    ("publishable_decision_summary", "decision_summary", false),
    ("publishable_changes_bullets", "changes_bullets", true),
    (
        "publishable_verification_bullets",
        "verification_bullets",
        true,
    ),
    ("publishable_impact_refs", "impact_refs", true),
    (
        "publishable_carry_forward_bullets",
        "carry_forward_bullets",
        true,
    ),
];

const DOC: Docstring = r#"The atomic store's ledger as one mapping, read without `mnemosyne-cli`.

R4403 (no register item) -- the store's ledger is sealed into segment files
(mnemosyne Round 1344, schema v49): the main file `docs/.atomic/workspace.atomic.json`
keeps the unsealed entries and lists each segment under `ledger_layout` with the sha256
of its bytes; the segments are `docs/.atomic/ledger/segment-NNNN.json`. A publishable
field is written only where it differs from its audit twin. A script that read
`changelog_entries` out of the main file alone would now see a few hundred entries of
four thousand and take that for the ledger, so every script reads it here.

This reads the ledger the way mnemosyne's `AtomicStore::load` does, and refuses what it
refuses: a segment that is missing, whose bytes are not the ones the main file pins,
written at another generation, or holding an entry the main file or an earlier segment
holds. An absent publishable field is filled from its audit twin, so an entry here is
the entry mnemosyne holds in memory.

    atomic_ledger.py --check      read the ledger of this tree; print its size, exit 0
    atomic_ledger.py --selftest   every refusal and the happy path on a store made here
"#;

/// Every changelog entry, by id, in the order the main file and then each segment state them.
pub type Entries = Vec<(String, J)>;

/// A JSON document of the tree, as `json.loads` reads its bytes.
fn load(corpus: &Corpus, path: &str) -> Result<Option<J>, String> {
    let Some(file) = corpus.file(path) else {
        return Ok(None);
    };
    let bytes = file
        .bytes()
        .map_err(|e| format!("`{path}`: it cannot be read: {e}"))?;
    let value = json_loads(bytes).map_err(|e| format!("`{path}`: it is not JSON: {e}"))?;
    Ok(Some(J::from_serde(&value)))
}

/// `(data.get("ledger_layout") or {}).get("segments") or []`.
fn segments(data: &J) -> &[J] {
    match data
        .get("ledger_layout")
        .and_then(|layout| layout.get("segments"))
    {
        Some(J::List(rows)) => rows,
        _ => &[],
    }
}

/// The path in the tree of a segment the main file lists.
fn segment_path(name: &str) -> String {
    normpath(&format!("{STORE_DIR}/{name}"))
}

/// The main file and every segment it lists, in the order `load` reads them; Err when the tree
/// holds no main file or it is not JSON.
pub fn store_files(corpus: &Corpus) -> Result<Vec<String>, String> {
    let data = load(corpus, STORE)?.ok_or_else(|| {
        format!("the store's main file `{STORE}` is not in the tree, so it has no ledger files")
    })?;
    let mut files = vec![STORE.to_string()];
    for row in segments(&data) {
        let name = row.get("file").and_then(J::as_str).unwrap_or("?");
        files.push(segment_path(name));
    }
    Ok(files)
}

/// Every changelog entry of the store, by id, publishable fields filled from their audit twins;
/// empty when the tree has no main file, Err (the script's `LedgerRefused`) when the ledger
/// cannot be read as one. `root` is where the tree is, which a refusal names.
pub fn changelog_entries(corpus: &Corpus, root: &Path) -> Result<Entries, String> {
    let Some(data) = load(corpus, STORE)? else {
        return Ok(Entries::new());
    };
    let version = data.get("schema_version");
    let mut entries: Entries = match data.get("changelog_entries") {
        Some(J::Dict(items)) => items.clone(),
        _ => Entries::new(),
    };
    let mut held: HashSet<String> = entries.iter().map(|(id, _)| id.clone()).collect();
    for segment in segments(&data) {
        let name = segment.get("file").and_then(J::as_str).unwrap_or("?");
        let path = segment_path(name);
        let raw = corpus
            .file(&path)
            .and_then(|f| f.bytes().ok())
            .ok_or_else(|| {
                format!(
                    "ledger segment `{name}`: it cannot be read: [Errno 2] No such file or \
                     directory: '{}'",
                    root.join(STORE_DIR).join(name).display()
                )
            })?;
        let got = sha256_hex(raw);
        let pinned = segment.get("sha256");
        if pinned.and_then(J::as_str) != Some(got.as_str()) {
            return Err(format!(
                "ledger segment `{name}`: its sha256 is {got}, the main file records {}",
                py_str(pinned)
            ));
        }
        let body = J::from_serde(
            &json_loads(raw)
                .map_err(|e| format!("ledger segment `{name}`: it is not JSON: {e}"))?,
        );
        let at = body.get("schema_version");
        if at != version {
            return Err(format!(
                "ledger segment `{name}`: written at schema {}, the main file at {}",
                py_str(at),
                py_str(version)
            ));
        }
        if let Some(J::Dict(items)) = body.get("changelog_entries") {
            for (id, entry) in items {
                if !held.insert(id.clone()) {
                    return Err(format!(
                        "ledger segment `{name}`: entry `{id}` is also in the main file or an \
                         earlier segment"
                    ));
                }
                entries.push((id.clone(), entry.clone()));
            }
        }
    }
    if matches!(version, Some(J::Int(v)) if *v >= 49) {
        for (_, entry) in entries.iter_mut() {
            fill_twins(entry);
        }
    }
    Ok(entries)
}

/// An absent publishable field, read as its audit twin.
fn fill_twins(entry: &mut J) {
    for (publishable, audit, list) in TWINS {
        if !matches!(entry, J::Dict(_)) || entry.get(publishable).is_some() {
            continue;
        }
        let empty = if list { J::List(Vec::new()) } else { J::Null };
        let value = entry.get(audit).cloned().unwrap_or(empty);
        entry.set(publishable, value);
    }
}

/// The entry of id `id`.
pub fn entry<'e>(entries: &'e Entries, id: &str) -> Option<&'e J> {
    entries.iter().find(|(key, _)| key == id).map(|(_, e)| e)
}

/// The ledger's size: its entries and the files that hold them.
fn size(corpus: &Corpus, root: &Path) -> Result<(usize, usize), String> {
    let entries = changelog_entries(corpus, root)?;
    Ok((entries.len(), store_files(corpus)?.len()))
}

fn check(corpus: &Corpus, root: &Path) -> Report {
    match size(corpus, root) {
        Ok((entries, files)) => {
            let mut report = Report::default();
            report.out(format!(
                "atomic_ledger: {entries} entries in {files} file(s)"
            ));
            report
        }
        Err(e) => Report::refused(format!("atomic_ledger: REFUSED {e}")),
    }
}

// ---- The selftest ------------------------------------------------------------------------------

/// A store as the script's selftest writes one: the main file's entries and each segment's,
/// every document as `json.dumps` writes it.
fn store(main_entries: J, segments: &[(&str, J)]) -> Vec<(String, String)> {
    let mut files = Vec::new();
    let mut rows = Vec::new();
    for (name, seg_entries) in segments {
        let count = match seg_entries {
            J::Dict(items) => items.len() as i64,
            _ => 0,
        };
        let raw = dumps(
            &J::Dict(vec![
                ("schema_version".to_string(), J::Int(49)),
                ("changelog_entries".to_string(), seg_entries.clone()),
            ]),
            Dump::DEFAULT,
        );
        rows.push(J::Dict(vec![
            ("file".to_string(), J::s(*name)),
            ("entries".to_string(), J::Int(count)),
            ("sha256".to_string(), J::s(sha256_hex(raw.as_bytes()))),
        ]));
        files.push((segment_path(name), raw));
    }
    let mut doc = J::Dict(vec![
        ("changelog_entries".to_string(), main_entries),
        ("schema_version".to_string(), J::Int(49)),
    ]);
    if !rows.is_empty() {
        doc.set(
            "ledger_layout",
            J::Dict(vec![
                ("segment_entries".to_string(), J::Int(1)),
                ("segments".to_string(), J::List(rows)),
            ]),
        );
    }
    files.push((STORE.to_string(), dumps(&doc, Dump::DEFAULT)));
    files
}

fn dict(items: Vec<(&str, J)>) -> J {
    J::Dict(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

const SEGMENT: &str = "ledger/segment-0001.json";

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failed = 0;
    let mut expect = |report: &mut Report, name: &str, ok: bool| {
        report.out(format!("  {} {name}", if ok { "ok  " } else { "FAIL" }));
        if !ok {
            failed += 1;
        }
    };
    let root = Path::new("/fixture-root");
    let good = store(
        dict(vec![(
            "Round 2",
            dict(vec![("decision_summary", J::s("two"))]),
        )]),
        &[(
            SEGMENT,
            dict(vec![(
                "Round 1",
                dict(vec![
                    ("decision_summary", J::s("one")),
                    ("changes_bullets", J::strs(["c"])),
                    ("publishable_changes_bullets", J::List(Vec::new())),
                ]),
            )]),
        )],
    );
    let corpus = Corpus::in_memory(good.clone());
    let got = changelog_entries(&corpus, root).unwrap_or_default();
    let mut ids: Vec<&str> = got.iter().map(|(id, _)| id.as_str()).collect();
    ids.sort();
    expect(
        &mut report,
        "the main file and its segment read as one ledger",
        ids == ["Round 1", "Round 2"],
    );
    expect(
        &mut report,
        "an absent publishable field reads as its audit twin",
        entry(&got, "Round 2").and_then(|e| e.get("publishable_decision_summary"))
            == Some(&J::s("two")),
    );
    expect(
        &mut report,
        "a publishable field redacted to nothing stays redacted",
        entry(&got, "Round 1").and_then(|e| e.get("publishable_changes_bullets"))
            == Some(&J::List(Vec::new())),
    );
    let names: Vec<String> = store_files(&corpus)
        .unwrap_or_default()
        .iter()
        .map(|p| wz_corpus::py::basename(p).to_string())
        .collect();
    expect(
        &mut report,
        "the store files are the main file and its segment",
        names == ["workspace.atomic.json", "segment-0001.json"],
    );

    let changed: Vec<(String, String)> = good
        .iter()
        .map(|(path, text)| {
            let text = if path.ends_with(SEGMENT) {
                format!("{text} ")
            } else {
                text.clone()
            };
            (path.clone(), text)
        })
        .collect();
    let refused = changelog_entries(&Corpus::in_memory(changed), root);
    expect(
        &mut report,
        "a changed segment is refused",
        refused.is_err_and(|e| e.contains("sha256")),
    );
    let missing: Vec<(String, String)> = good
        .iter()
        .filter(|(path, _)| !path.ends_with(SEGMENT))
        .cloned()
        .collect();
    let refused = changelog_entries(&Corpus::in_memory(missing), root);
    expect(
        &mut report,
        "a missing segment is refused",
        refused.is_err_and(|e| e.contains("cannot be read")),
    );

    let twice = store(
        dict(vec![("Round 1", dict(vec![]))]),
        &[(SEGMENT, dict(vec![("Round 1", dict(vec![]))]))],
    );
    let refused = changelog_entries(&Corpus::in_memory(twice), root);
    expect(
        &mut report,
        "an entry held twice is refused",
        refused.is_err_and(|e| e.contains("also in")),
    );
    report.out(format!(
        "atomic_ledger selftest: {}",
        if failed > 0 { "FAILED" } else { "ok" }
    ));
    report.code = u8::from(failed > 0);
    report
}

/// The gate.
pub struct AtomicLedger;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &AtomicLedger;

impl Gate for AtomicLedger {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/atomic_ledger.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus, cx.root()),
            Err(e) => Report::refused(format!("atomic_ledger: REFUSED {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script reads its argv by hand: exactly `--selftest` or `--check`, else its docstring
    /// on stderr and exit 2.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--selftest" => self.selftest(cx),
            [one] if one == "--check" => self.check(cx),
            _ => {
                let mut report = Report {
                    code: 2,
                    ..Report::default()
                };
                report.err(DOC);
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "atomic_ledger");
    }

    #[test]
    fn atomic_ledger_selftest_holds_every_case() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(report.stdout.lines().count(), 8);
        assert!(report.stdout.ends_with("atomic_ledger selftest: ok\n"));
        assert!(report
            .stdout
            .starts_with("  ok   the main file and its segment read as one ledger\n"));
    }

    #[test]
    fn atomic_ledger_check_counts_the_entries_and_the_files() {
        let files = store(
            dict(vec![("Round 2", dict(vec![]))]),
            &[(SEGMENT, dict(vec![("Round 1", dict(vec![]))]))],
        );
        let report = check(&Corpus::in_memory(files), Path::new("/r"));
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(report.stdout, "atomic_ledger: 2 entries in 2 file(s)\n");
    }

    #[test]
    fn atomic_ledger_fills_a_twin_after_the_fields_the_entry_has() {
        let files = store(
            dict(vec![(
                "Round 1",
                dict(vec![
                    ("decision_summary", J::s("d")),
                    ("publishable_impact_refs", J::strs(["x"])),
                ]),
            )]),
            &[],
        );
        let got = changelog_entries(&Corpus::in_memory(files), Path::new("/r")).unwrap();
        let J::Dict(fields) = &got[0].1 else {
            panic!("an entry is a dict");
        };
        let keys: Vec<&str> = fields.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "decision_summary",
                "publishable_impact_refs",
                "publishable_decision_summary",
                "publishable_changes_bullets",
                "publishable_verification_bullets",
                "publishable_carry_forward_bullets",
            ]
        );
        assert_eq!(fields[1].1, J::strs(["x"]));
        assert_eq!(fields[3].1, J::List(Vec::new()));
    }

    #[test]
    fn atomic_ledger_refuses_a_segment_of_another_schema_and_names_the_path_it_lacks() {
        let mut files = store(
            dict(vec![]),
            &[(SEGMENT, dict(vec![("Round 1", dict(vec![]))]))],
        );
        let segment = r#"{"schema_version": 48, "changelog_entries": {}}"#;
        let sha = sha256_hex(segment.as_bytes());
        files.retain(|(p, _)| p == STORE);
        files[0].1 = format!(
            "{{\"changelog_entries\": {{}}, \"schema_version\": 49, \"ledger_layout\": \
             {{\"segments\": [{{\"file\": \"{SEGMENT}\", \"sha256\": \"{sha}\"}}]}}}}"
        );
        let without = changelog_entries(&Corpus::in_memory(files.clone()), Path::new("/r"));
        assert_eq!(
            without.expect_err("a missing segment"),
            concat!(
                "ledger segment `ledger/segment-0001.json`: it cannot be read: [Errno 2] No ",
                "such file or directory: '/r/docs/.atomic/ledger/segment-0001.json'",
            )
        );
        files.push((segment_path(SEGMENT), segment.to_string()));
        let other = changelog_entries(&Corpus::in_memory(files), Path::new("/r"));
        assert_eq!(
            other.expect_err("another schema"),
            "ledger segment `ledger/segment-0001.json`: written at schema 48, the main file at 49"
        );
    }

    #[test]
    fn atomic_ledger_reads_no_ledger_where_the_tree_has_no_store() {
        let corpus = Corpus::in_memory([("README.md", "x\n")]);
        assert!(changelog_entries(&corpus, Path::new("/r"))
            .unwrap()
            .is_empty());
        let report = check(&corpus, Path::new("/r"));
        assert_eq!(report.code, 1);
        assert!(report
            .stderr
            .starts_with("atomic_ledger: REFUSED the store's main file"));
    }

    #[test]
    fn atomic_ledger_takes_exactly_one_mode_and_else_prints_its_doc() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--check".to_string(), "--selftest".to_string()]);
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .starts_with("The atomic store's ledger as one mapping"));
        assert!(report.stderr.ends_with("a store made here\n\n"));
        assert_eq!(GATE.main(&cx, &["--selftest".to_string()]).code, 0);
    }
}
