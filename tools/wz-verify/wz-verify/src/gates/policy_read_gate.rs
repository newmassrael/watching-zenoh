// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `policy-read`: a machine reads a policy from the snapshot it is handed, never from the build.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh policy_read_gate`. It is
//! the port of the script of the same name, whose output it gave byte for byte; that script is
//! deleted, and the rule is this file's. `tools/wz-verify/README.md` lists where the script's
//! reader of the tree and this one disagree.
//!
//! # The rule
//!
//! A machine reads a policy from the snapshot it is handed (`SessionPolicy`), never from the build.
//! A creator resolves the snapshot of its scope once, from the build defaults, and hands it to the
//! machines it creates, so a read of the build is a claim to be a creator: every such read in the
//! crates' production code is at a site `ALLOWED` lists with its reason, or it is a finding, and a
//! listed site that no longer reads the build is a finding too. A read of the build is
//! `SessionPolicy::from_build()`, `defaults()` or `default()`, a value type's `default()` or
//! `stated()`, `SessionPolicy::of_original(..)` and a value type's `of_original(..)` (the snapshot
//! or value an ABI that stands in for an original opens at: the build's where the build states it,
//! the build default for every policy that original has no value of), and the `Default` of a struct
//! that holds one, placed where the compiler takes the build's value; the value types are read from
//! the generated module. The population is every `.rs` file under `crates/` but the generated
//! module, the integration tests and the test-only code.

use std::collections::{BTreeSet, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use wz_corpus::{is_integration_test, Corpus, Literals, SourceFile};

use crate::gate::{
    list_findings, list_holds, Arg, Cli, Context, Gate, Origin, Reads, Report, Site,
};
use crate::text::{captures_not_after, is_word, py_list, py_str_list, py_tuple};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates"],
    env: &[],
    outside: &[],
};

/// The generated module, relative to the root: it defines the build defaults.
pub const GENERATED: &str = "crates/wz-session-core/src/policy_generated.rs";

/// One line per allowed site.
pub const ALLOWED: &[Site] = &[
    // The policy plane itself.
    Site::new(
        "crates/wz-session-core/src/policy*.rs",
        "*",
        "the policy plane, which defines the build defaults",
    ),
    // Session-core: the key gate's reads of the build.
    Site::new(
        "crates/wz-session-core/src/key_gate.rs",
        "of_build",
        "the gate a registry starts from; the session hands its own in step 3b",
    ),
    Site::new(
        "crates/wz-session-core/src/key_gate_open.rs",
        "of_build",
        "the build-time refusal of a closed default without the feature",
    ),
    // Outside session-core: every site that still reads the build.
    Site::new(
        "crates/wz-ap-demo/src/args.rs",
        "resolve_policy",
        "creator: the snapshot of a node no --config file describes and of a sessions document; main hands a file's snapshot down",
    ),
    Site::new(
        "crates/wz-capi-coop/src/engine.rs",
        "resolve_policy",
        "creator: resolves the snapshot (build defaults until a run-time document is read)",
    ),
    Site::new(
        "crates/wz-capi-coop/src/engine.rs",
        "OPEN_ROWS_HELD",
        "a build-time check of the rows an open writes ahead of its face's row, on the layout of the build's own policy; it runs as the engine is compiled, before any session hands a snapshot",
    ),
    Site::new(
        "crates/wz-capi-coop/src/engine.rs",
        "OPEN_PAGES",
        "a build-time count of the pages an open writes, on the layout of the build's own policy; it is worked out as the engine is compiled, before any session hands a snapshot",
    ),
    Site::new(
        "crates/wz-open-plan/src/open_plan.rs",
        "resolve_snapshot",
        "creator: the snapshots the document's zext member resolved, else the build defaults",
    ),
    Site::new(
        "crates/wz-capi-pico/src/config_policy.rs",
        "resolve",
        "creator: the process runtime's limits the runtime document's rows state, resolved over the build defaults before any session exists; the document may state no policy",
    ),
    Site::new(
        "crates/wz-capi-pico/src/session.rs",
        "opening_policy",
        "creator: the policies a session opens under before its config states any, read once for the base a config's doors compose over and the regions the build lays out when it is compiled; no document reaches a build, so they are the build's",
    ),
    Site::new(
        "crates/wz-capi-pico/src/stream_supervision.rs",
        "resolve_policy",
        "creator: a reception supervisor the program makes with no session resolves its snapshot (build defaults until a run-time document is read)",
    ),
    Site::new(
        "crates/wz-node-time/src/observation/supervision.rs",
        "resolve_policy",
        "creator: resolves the snapshot (build defaults until a run-time document is read)",
    ),
    Site::new(
        "crates/wz-mcu-multicast-e2e/src/lib.rs",
        "resolve_policy",
        "creator: resolves the snapshot (build defaults until a run-time document is read)",
    ),
    Site::new(
        "crates/wz-mcu-session-acceptor/src/lib.rs",
        "resolve_policy",
        "creator: resolves the snapshot (build defaults until a run-time document is read)",
    ),
    Site::new(
        "crates/wz-node-time/src/instruments.rs",
        "open",
        "creator: the process's event log is laid when its instruments open, before any run-time document is read, so it resolves the build defaults",
    ),
    Site::new(
        "crates/wz-runtime-tokio-test-support/src/sessions.rs",
        "fixture_policy",
        "creator: resolves the snapshot (build defaults until a run-time document is read); a test fixture",
    ),
    Site::new(
        "crates/wz-router-core/src/router_forward.rs",
        "resolve_policy",
        "creator: resolves the snapshot (build defaults until a run-time document is read)",
    ),
    Site::new(
        crate::pylib::config_reader_source::ZENOH_CONFIG_RS,
        "build_policies",
        "the base a zenoh document's zext member is resolved over, and a document without one",
    ),
    Site::new(
        "crates/wz-zenoh/src/api/config.rs",
        "judge_alone",
        "creator: a Rust API open's door statement, judged over the build defaults it is resolved over",
    ),
    Site::new(
        "crates/wz-zenoh/src/api/config.rs",
        "resolve",
        "creator: the snapshot a Rust API open resolves from its Config's zext member and doors",
    ),
    // The fuzz harnesses of the network ingress: each makes the session it feeds, with nothing above
    // it to hand a snapshot down, so it is the creator, as an integration test is.
    Site::new(
        "crates/wz-fuzz/session-heap/fuzz_targets/session_unicast.rs",
        "params",
        "creator: the harness makes the session it feeds over the build defaults, a fuzz target of the build",
    ),
    Site::new(
        "crates/wz-fuzz/session-slot/fuzz_targets/slot_session.rs",
        "params",
        "creator: the harness makes the session it feeds over the build defaults, a fuzz target of the build",
    ),
    Site::new(
        "crates/wz-footprint-probe/src/main.rs",
        "run",
        "creator: the probe opens the one session it is measured by over the build defaults, a program of the build that reads no document",
    ),
];

/// Each policy's value type, as the generated module declares it.
static POLICY_TYPE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^pub enum ([A-Z][A-Za-z0-9]*) \{").expect("a valid pattern"));

/// A field set from the `Default` of a type the compiler infers: `name: Default::default()`.
static INFERRED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?P<field>[a-z_]\w*)\s*:\s*(?:core::default::|std::default::)?Default\s*::\s*default\s*\(\s*\)",
    )
    .expect("a valid pattern")
});

/// The gate.
pub struct PolicyRead;

/// A read of the build defaults in production code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Read {
    pub path: String,
    pub line: usize,
    pub item: String,
    pub text: String,
}

fn fail(error: wz_corpus::Error) -> String {
    format!("policy-read FAIL: {error}")
}

/// Every policy's value type, as the generated module declares it.
fn policy_types(corpus: &Corpus) -> Result<Vec<String>, String> {
    let Some(file) = corpus.file(GENERATED) else {
        return Err(format!(
            "policy-read FAIL: {GENERATED} is not there; the gate has no policy to read"
        ));
    };
    let types: BTreeSet<String> = POLICY_TYPE_RE
        .captures_iter(file.text().map_err(fail)?)
        .map(|caps| caps[1].to_string())
        .collect();
    if types.is_empty() {
        return Err(format!(
            "policy-read FAIL: {GENERATED} declares no policy value type"
        ));
    }
    Ok(types.into_iter().collect())
}

/// A read of the build defaults, of `SessionPolicy` or of one of `types`. Every alternative but
/// the `<.. as Default>` one is refused after a word character ([`captures_not_after`]).
fn read_re(types: &[String]) -> Regex {
    let alt = types
        .iter()
        .map(|t| regex::escape(t))
        .collect::<Vec<_>>()
        .join("|");
    let default_of = format!(
        r"<\s*(?:[\w:]*::)?(?:SessionPolicy|{alt})\s+as\s+(?:[\w:]*::)?Default\s*>\s*::\s*default"
    );
    Regex::new(&format!(
        r"SessionPolicy\s*::\s*(?:(?:from_build|defaults|default)\s*\(\s*\)|of_original\s*\()|(?:{alt})\s*::\s*(?:(?:default|stated)\s*\(\s*\)|of_original\s*\()|{default_of}\s*\(\s*\)"
    ))
    .expect("a valid pattern")
}

/// What one production file holds: the reads its derived `Default`s make, the fields it gives
/// a policy's type, and the candidate reads its text spells.
struct Scan {
    derived: Vec<Read>,
    fields: Vec<String>,
    direct: Vec<(usize, String)>,
    inferred: Vec<(usize, String, String)>,
}

fn scan(
    file: &SourceFile,
    pattern: &Regex,
    held: &BTreeSet<String>,
) -> Result<Scan, wz_corpus::Error> {
    let stripped = file.stripped(Literals::Blank)?;
    let syntax = file.syntax()?;
    let mut derived = Vec::new();
    let mut fields = Vec::new();
    for def in syntax.structs() {
        if syntax.in_test(def.name_at) {
            continue;
        }
        let typed: Vec<(&str, &str)> = def
            .fields
            .iter()
            .filter(|f| !f.test_only)
            .filter_map(|f| {
                let ty = f.type_name.as_deref()?;
                held.contains(ty).then_some((f.name.as_str(), ty))
            })
            .collect();
        fields.extend(
            typed
                .iter()
                .filter(|(name, _)| !name.chars().all(|c| c.is_ascii_digit()))
                .map(|(name, _)| name.to_string()),
        );
        if def.derives_default && !typed.is_empty() {
            let said: Vec<String> = typed.iter().map(|(f, t)| format!("{f}: {t}")).collect();
            derived.push(Read {
                path: file.path().to_string(),
                line: file.line_of(def.name_at)?,
                item: def.name.clone(),
                text: format!("derive(Default) of {}", said.join(", ")),
            });
        }
    }
    let direct = captures_not_after(pattern, stripped, |m| !m.starts_with('<'), is_word)
        .iter()
        .map(|caps| {
            let m = caps.get(0).expect("group 0");
            (m.start(), words(m.as_str()))
        })
        .collect();
    let inferred = captures_not_after(&INFERRED_RE, stripped, |_| true, |c| is_word(c) || c == '.')
        .iter()
        .map(|caps| {
            let m = caps.get(0).expect("group 0");
            (m.start(), caps["field"].to_string(), words(m.as_str()))
        })
        .collect();
    Ok(Scan {
        derived,
        fields,
        direct,
        inferred,
    })
}

/// `text` with every run of whitespace one space.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every read of the build defaults in production code, sorted.
///
/// Besides a call that reads the build, two shapes read it without naming it: a struct with a
/// field of a policy's type (or a `SessionPolicy`) that derives `Default`, read at the struct;
/// and `<field>: Default::default()` where `<field>` is a field some struct gives a policy's
/// type, read where it is written.
pub fn reads(corpus: &Corpus) -> Result<Vec<Read>, String> {
    let types = policy_types(corpus)?;
    let pattern = read_re(&types);
    let mut held: BTreeSet<String> = types.into_iter().collect();
    held.insert("SessionPolicy".to_string());
    let test_only = corpus.test_only_files("crates").map_err(fail)?;
    let production: Vec<&SourceFile> = corpus
        .rust_sources("crates")
        .into_iter()
        .filter(|f| {
            f.path() != GENERATED && !is_integration_test(f.path()) && !test_only.contains(f.path())
        })
        .collect();
    let scans = corpus
        .par_map(&production, |file| scan(file, &pattern, &held))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)?;
    let policy_fields: HashSet<&str> = scans
        .iter()
        .flat_map(|s| s.fields.iter().map(String::as_str))
        .collect();
    let mut found = Vec::new();
    for (file, scan) in production.iter().zip(&scans) {
        found.extend(scan.derived.iter().cloned());
        let syntax = file.syntax().map_err(fail)?;
        let inferred = scan
            .inferred
            .iter()
            .filter(|(_, field, _)| policy_fields.contains(field.as_str()))
            .map(|(at, _, text)| (*at, text));
        let hits = scan
            .direct
            .iter()
            .map(|(at, text)| (*at, text))
            .chain(inferred);
        for (at, text) in hits {
            if syntax.in_test(at) {
                continue;
            }
            found.push(Read {
                path: file.path().to_string(),
                line: file.line_of(at).map_err(fail)?,
                item: syntax
                    .enclosing_item(at)
                    .map_or_else(|| "<module>".to_string(), |item| item.name.clone()),
                text: text.clone(),
            });
        }
    }
    found.sort();
    Ok(found)
}

/// The findings over `corpus` against `allowed`, and how many reads were found.
pub fn check(corpus: &Corpus, allowed: &[Site]) -> Result<(Vec<String>, usize), String> {
    let mut findings = list_findings("allowed", allowed);
    let found = reads(corpus)?;
    let mut used = HashSet::new();
    for read in &found {
        match allowed
            .iter()
            .find(|site| site.allows(&read.path, &read.item))
        {
            None => findings.push(format!(
                "{}:{} reads the build in `{}` ({}); a machine reads the snapshot it is handed. \
                 Take a `SessionPolicy` from the creator, or list the site in ALLOWED with the \
                 reason it is a creator",
                read.path, read.line, read.item, read.text
            )),
            Some(site) => {
                used.insert(site.key());
            }
        }
    }
    for site in allowed {
        if site.is_exact() && !used.contains(&site.key()) {
            findings.push(format!(
                "the allowed site {} :: {} reads the build no longer; take it off ALLOWED",
                site.pattern, site.item
            ));
        }
    }
    Ok((findings, found.len()))
}

/// The script's argparse, its strings as `main` gives them.
const CLI: Cli = Cli {
    description: Some(
        "R4517 (no register item) -- a machine reads a policy from the snapshot it is \
         handed, never",
    ),
    args: &[
        Arg::flag(&["--check"], "check").help("hold the crates to ALLOWED"),
        Arg::flag(&["--selftest"], "selftest").help("drive every rule over a fixture tree"),
    ],
    groups: &[],
    epilog: None,
    add_help: true,
    raw_description: false,
};

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &PolicyRead;

impl Gate for PolicyRead {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify policy_read_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(fail(e)),
        };
        let (findings, count) = match check(corpus, ALLOWED) {
            Ok(result) => result,
            Err(message) => return Report::refused(message),
        };
        let mut report = Report::default();
        if findings.is_empty() {
            report.out(format!(
                "  policy-read: {count} read(s) of the build defaults, each at one of {} allowed site(s)",
                ALLOWED.len()
            ));
        } else {
            report.code = 1;
            report.err("policy-read FAIL:");
            for line in findings {
                report.err(format!("  - {line}"));
            }
        }
        report
    }

    fn selftest(&self, cx: &Context) -> Report {
        let fixture = fixture();
        let mut failures: Vec<String> = CASES.iter().flat_map(|(_, case)| case(&fixture)).collect();
        // The real list: each entry that names one file names a file that is there.
        match cx.corpus() {
            Ok(corpus) => {
                let exact: Vec<Site> = ALLOWED
                    .iter()
                    .filter(|site| !site.pattern.contains('*'))
                    .copied()
                    .collect();
                failures.extend(list_holds(corpus, "ALLOWED", &exact));
            }
            Err(e) => failures.push(format!("the tree cannot be read: {e}")),
        }
        let mut report = Report::default();
        if failures.is_empty() {
            report.out("  policy-read: selftest OK");
        } else {
            report.code = 1;
            for line in failures {
                report.err(format!("  policy-read SELFTEST FAIL: {line}"));
            }
        }
        report
    }
}

/// The fixture tree every rule is driven over.
fn fixture() -> Corpus {
    Corpus::in_memory([
        (
            GENERATED,
            concat!(
                "pub enum KeySet {\n    Open,\n}\n",
                "pub struct SessionPolicy {}\n",
                "impl SessionPolicy {\n    pub const fn defaults() -> Self { Self::from_build() }\n}\n",
                "fn f() { let _ = SessionPolicy::from_build(); KeySet::stated(); }\n",
            ),
        ),
        (
            "crates/a/src/lib.rs",
            concat!(
                "pub fn creator() -> SessionPolicy {\n    SessionPolicy::defaults()\n}\n",
                "pub fn machine() -> KeySet {\n    SessionPolicy::from_build().key_set()\n}\n",
                "pub fn by_type() -> KeySet {\n    KeySet::default()\n}\n",
                "pub fn by_trait() -> SessionPolicy {\n    <SessionPolicy as Default>::default()\n}\n",
                "pub fn outer() {\n    static CELL: u8 = 0;\n    let _ = SessionPolicy::default();\n}\n",
                "const FOLD: bool = {\n    let p = SessionPolicy::from_build();\n    true\n};\n",
                "pub fn arrayed() -> [u8; 2] {\n    let _ = SessionPolicy::defaults();\n    [0; 2]\n}\n",
                "pub fn generic<const N: usize>(s: &'static str) -> usize {\n",
                "    let _ = SessionPolicy::defaults();\n    N\n}\n",
                "pub fn of_original() -> SessionPolicy {\n    SessionPolicy::of_original(\n",
                "        Original::Zenoh,\n    )\n}\n",
                "pub fn value_of_original() -> KeySet {\n    KeySet::of_original(Original::ZenohPico)\n}\n",
                "// SessionPolicy::from_build() in a comment is prose.\n",
                "pub fn quoted() -> &'static str {\n    \"SessionPolicy::from_build()\"\n}\n",
                "pub fn snapshot(p: &SessionPolicy) -> KeySet {\n    p.key_set()\n}\n",
                "#[cfg(test)]\nmod tests {\n    fn t() { let _ = SessionPolicy::from_build(); }\n}\n",
                "#[cfg(all(\n    test,\n    feature = \"x\"\n))]\nmod more;\n",
                "#[derive(Debug, Default)]\npub struct Derived {\n    #[cfg(feature = \"x\")]\n",
                "    pub keys: crate::policy::KeySet,\n    pub hook: Box<dyn Fn(u8) -> u8>,\n}\n",
                "#[derive(Default)]\npub struct Wrapped(pub KeySet);\n",
                "#[derive(Default)]\npub struct Unrelated {\n    pub n: u8,\n    pub keys_seen: u32,\n}\n",
                "pub struct Plain {\n    pub keys: KeySet,\n}\n",
                "pub fn fill() -> Plain {\n    Plain { keys: Default::default() }\n}\n",
                "pub fn other() -> Unrelated {\n    Unrelated { n: Default::default(), keys_seen: 0 }\n}\n",
            ),
        ),
        (
            "crates/a/src/more.rs",
            concat!(
                "fn t() { let _ = SessionPolicy::default(); }\n",
                "#[derive(Default)]\nstruct InTest {\n    keys: KeySet,\n}\n",
            ),
        ),
        (
            "crates/a/tests/it.rs",
            "fn t() { let _ = SessionPolicy::from_build(); }\n",
        ),
    ])
}

type Case = fn(&Corpus) -> Vec<String>;

/// The selftest's cases, in its order; each is a test of its own too.
const CASES: &[(&str, Case)] = &[
    ("reads", case_reads),
    ("unlisted", case_unlisted),
    ("stale", case_stale),
    ("family", case_family),
    ("incomplete", case_incomplete),
];

/// The sites the fixture's every read but `machine` is listed at.
const FIXTURE_ALLOWED: &[Site] = &[
    Site::new("crates/a/src/lib.rs", "creator", "a creator"),
    Site::new("crates/a/src/lib.rs", "outer", "a creator"),
    Site::new("crates/a/src/lib.rs", "FOLD", "a fold"),
    Site::new("crates/a/src/lib.rs", "arrayed", "a creator"),
    Site::new("crates/a/src/lib.rs", "by_trait", "a creator"),
    Site::new("crates/a/src/lib.rs", "by_type", "a creator"),
    Site::new("crates/a/src/lib.rs", "generic", "a creator"),
    Site::new("crates/a/src/lib.rs", "of_original", "a creator"),
    Site::new("crates/a/src/lib.rs", "value_of_original", "a creator"),
    Site::new("crates/a/src/lib.rs", "Derived", "a creator"),
    Site::new("crates/a/src/lib.rs", "Wrapped", "a creator"),
    Site::new("crates/a/src/lib.rs", "fill", "a creator"),
];

fn findings_of(corpus: &Corpus, allowed: &[Site]) -> Result<Vec<String>, String> {
    check(corpus, allowed).map(|(findings, _)| findings)
}

/// Every read is found once, at its item: the derived `Default` at its struct, a tuple field
/// included, the inferred one where it is written; a comment, a literal, a test and the
/// generated module read nothing.
fn case_reads(corpus: &Corpus) -> Vec<String> {
    let found = match reads(corpus) {
        Ok(found) => found,
        Err(message) => return vec![message],
    };
    let got: BTreeSet<(String, String)> = found
        .iter()
        .map(|r| (r.path.clone(), r.item.clone()))
        .collect();
    // The snapshot or value of an original is the build's where the original has none.
    let want: BTreeSet<(String, String)> = [
        "creator",
        "machine",
        "by_type",
        "by_trait",
        "outer",
        "FOLD",
        "arrayed",
        "generic",
        "of_original",
        "value_of_original",
        "Derived",
        "Wrapped",
        "fill",
    ]
    .iter()
    .map(|item| ("crates/a/src/lib.rs".to_string(), item.to_string()))
    .collect();
    let mut failures = Vec::new();
    if got != want {
        let repr = |set: &BTreeSet<(String, String)>| {
            py_list(set.iter().map(|(p, i)| py_tuple(&[p.as_str(), i.as_str()])))
        };
        failures.push(format!("reads found {}, want {}", repr(&got), repr(&want)));
    }
    if found.len() != want.len() {
        failures.push(format!(
            "{} reads found, want {}: one each",
            found.len(),
            want.len()
        ));
    }
    failures
}

/// The one unlisted machine is refused.
fn case_unlisted(corpus: &Corpus) -> Vec<String> {
    let findings = match findings_of(corpus, FIXTURE_ALLOWED) {
        Ok(findings) => findings,
        Err(message) => return vec![message],
    };
    let refused: Vec<&String> = findings
        .iter()
        .filter(|f| f.contains("reads the build in"))
        .collect();
    if refused.len() != 1 || !refused[0].contains("`machine`") {
        return vec![format!(
            "the one unlisted machine is refused, got {}",
            py_str_list(&refused)
        )];
    }
    Vec::new()
}

/// A listed site with no read is stale.
fn case_stale(corpus: &Corpus) -> Vec<String> {
    let mut stale = FIXTURE_ALLOWED.to_vec();
    stale.push(Site::new(
        "crates/a/src/lib.rs",
        "gone",
        "a creator that left",
    ));
    let findings = match findings_of(corpus, &stale) {
        Ok(findings) => findings,
        Err(message) => return vec![message],
    };
    if !findings
        .iter()
        .any(|f| f.contains("gone reads the build no longer"))
    {
        return vec![format!(
            "a listed site with no read is stale, got {}",
            py_str_list(&findings)
        )];
    }
    Vec::new()
}

/// A pattern allows its family and is never stale.
fn case_family(corpus: &Corpus) -> Vec<String> {
    let family = [
        Site::new("crates/a/src/*.rs", "*", "a family"),
        Site::new("crates/b/src/*.rs", "*", "no file"),
    ];
    match findings_of(corpus, &family) {
        Ok(findings) if findings.is_empty() => Vec::new(),
        Ok(findings) => vec![format!(
            "a pattern allows its family and is never stale, got {}",
            py_str_list(&findings)
        )],
        Err(message) => vec![message],
    }
}

/// An entry with no reason and a duplicate are refused.
fn case_incomplete(corpus: &Corpus) -> Vec<String> {
    let mut bad = vec![
        Site::new("crates/a/src/lib.rs", "creator", " "),
        Site::new("crates/a/src/lib.rs", "creator", "twice"),
    ];
    bad.extend_from_slice(&FIXTURE_ALLOWED[1..]);
    let findings = match findings_of(corpus, &bad) {
        Ok(findings) => findings,
        Err(message) => return vec![message],
    };
    if !findings.iter().any(|f| f.contains("states no reason"))
        || !findings.iter().any(|f| f.contains("listed twice"))
    {
        return vec![format!(
            "an entry with no reason and a duplicate are refused, got {}",
            py_str_list(&findings)
        )];
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::{
        case_family, case_incomplete, case_reads, case_stale, case_unlisted, check, fixture, reads,
        Read, Site, ALLOWED, CASES,
    };
    use std::collections::HashSet;
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "policy_read_gate");
    }

    fn holds(case: fn(&Corpus) -> Vec<String>) {
        assert_eq!(case(&fixture()), Vec::<String>::new());
    }

    #[test]
    fn policy_read_finds_every_read_once_at_its_item() {
        holds(case_reads);
    }

    #[test]
    fn policy_read_refuses_the_one_unlisted_machine() {
        holds(case_unlisted);
    }

    #[test]
    fn policy_read_refuses_a_listed_site_with_no_read() {
        holds(case_stale);
    }

    #[test]
    fn policy_read_lets_a_pattern_allow_its_family() {
        holds(case_family);
    }

    #[test]
    fn policy_read_refuses_an_entry_with_no_reason_or_listed_twice() {
        holds(case_incomplete);
    }

    #[test]
    fn policy_read_selftest_runs_every_case() {
        assert_eq!(CASES.len(), 5);
    }

    #[test]
    fn policy_read_reports_a_read_with_its_line_and_spelling() {
        let found = reads(&fixture()).unwrap();
        let machine: Vec<&Read> = found.iter().filter(|r| r.item == "machine").collect();
        assert_eq!(machine.len(), 1);
        assert_eq!(machine[0].line, 5);
        assert_eq!(machine[0].text, "SessionPolicy::from_build()");
        let derived = found.iter().find(|r| r.item == "Derived").unwrap();
        assert_eq!(derived.text, "derive(Default) of keys: KeySet");
        let wrapped = found.iter().find(|r| r.item == "Wrapped").unwrap();
        assert_eq!(wrapped.text, "derive(Default) of 0: KeySet");
        let fill = found.iter().find(|r| r.item == "fill").unwrap();
        assert_eq!(fill.text, "keys: Default::default()");
        let original = found.iter().find(|r| r.item == "of_original").unwrap();
        assert_eq!(original.line, 30);
        assert_eq!(original.text, "SessionPolicy::of_original(");
        let value = found
            .iter()
            .find(|r| r.item == "value_of_original")
            .unwrap();
        assert_eq!(value.text, "KeySet::of_original(");
    }

    #[test]
    fn policy_read_counts_every_read_and_stays_quiet_when_all_are_listed() {
        let allowed = [Site::new("crates/a/src/lib.rs", "*", "every one")];
        let (findings, count) = check(&fixture(), &allowed).unwrap();
        assert!(findings.is_empty(), "{findings:?}");
        assert_eq!(count, 13);
    }

    #[test]
    fn policy_read_refuses_a_tree_without_its_generated_module() {
        let corpus = Corpus::in_memory([("crates/a/src/lib.rs", "fn f() {}\n")]);
        let error = reads(&corpus).unwrap_err();
        assert_eq!(
            error,
            "policy-read FAIL: crates/wz-session-core/src/policy_generated.rs is not there; the gate has no policy to read"
        );
    }

    #[test]
    fn policy_read_reads_a_test_only_field_and_a_derive_under_cfg_attr_as_production_sees_them() {
        let corpus = Corpus::in_memory([
            (super::GENERATED, "pub enum KeySet {\n    Open,\n}\n"),
            (
                "crates/a/src/lib.rs",
                "#[derive(Default)]\npub struct OnlyTest {\n    #[cfg(test)]\n    keys: KeySet,\n}\n\
                 #[cfg_attr(not(feature = \"x\"), derive(Default))]\npub struct Conditional {\n    keys: KeySet,\n}\n",
            ),
        ]);
        let items: HashSet<String> = reads(&corpus)
            .unwrap()
            .into_iter()
            .map(|r| r.item)
            .collect();
        assert_eq!(items, HashSet::from(["Conditional".to_string()]));
    }

    #[test]
    fn policy_read_allowed_list_is_well_formed() {
        assert_eq!(
            super::list_findings("allowed", ALLOWED),
            Vec::<String>::new()
        );
    }

    #[test]
    fn policy_read_cli_prints_the_scripts_help() {
        use crate::gate::prog;
        let help = super::GATE.cli().help_at(prog(super::GATE), 78);
        assert_eq!(
            help,
            "usage: wz-verify policy_read_gate [-h] [--check] [--selftest]\n\nR4517 (no register item) -- a machine reads a policy from the snapshot it is\nhanded, never\n\noptions:\n  -h, --help  show this help message and exit\n  --check     hold the crates to ALLOWED\n  --selftest  drive every rule over a fixture tree\n"
        );
    }
}
