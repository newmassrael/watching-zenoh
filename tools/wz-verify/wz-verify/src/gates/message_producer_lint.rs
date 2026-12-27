// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `message-producer lint`: every list of decoded messages a struct holds is reached by the
//! enumeration the census planes walk (`message_lists_with_origin`), so a new owner of a
//! `MessageList` cannot be censused by nothing.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! message_producer_lint`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. `--selftest` alone runs the
//! owner/borrower cases; any other argv is the check. Everything it prints goes to stdout.
//!
//! # The rule
//!
//! Every list of decoded messages a struct holds is reached by the enumeration the census planes
//! walk (`message_lists_with_origin`), so a new owner of a `MessageList` cannot be censused by
//! nothing. An owner is a field that holds a `MessageList` in any container, through a type alias
//! or a trait object, computed to a fixpoint over the workspace; a borrow is a view, not an owner.
//! An owner the enumeration does not reach is a finding.
//!
//! # Differences from the script
//!
//! 1. The sources are the corpus's `crates/**.rs` (outside any `target/`), not a walk of the
//!    disk: a file git ignores is not read, and a tree the corpus cannot read is reported as
//!    `message-producer lint: FAIL cannot read the tree: <error>`, exit 1.
//! 2. A source that is not UTF-8 is read with replacement characters, where the script dies on
//!    its `UnicodeDecodeError`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

/// The enumeration every plane walks, through `message_lists`, which projects this one.
const ENUMERATION: &str = "message_lists_with_origin";

/// A field whose declaration mentions the type, in any container; `=` is the one character
/// excluded, since a struct declaration has none and `[MessageList; 2]` needs the `;`.
const PRODUCER_TYPE_TEMPLATE: &str =
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?(\w+)\s*:\s*([^=]*\b(?:%s)\b[^=]*),\s*$";

static TYPE_ALIAS: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?type\s+(\w+)\s*(?:<[^>]*>)?\s*=\s*([^;]*);",
        pyre::M,
    )
});
static TRAIT_OPEN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?trait\s+(\w+)",
        pyre::NONE,
    )
});
static STRUCT_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(?:pub(?:\([^)]*\))?\s+)?struct\s+\w+", pyre::NONE));
static FN_OPEN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?fn\s+(\w+)\s*(?:<[^>]*>)?\s*\(",
        pyre::NONE,
    )
});
static DEFINITION: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?struct\s+MessageList\b",
        pyre::NONE,
    )
});

/// Producers deliberately not in the enumeration, each with the reason. Empty: the entry for a
/// future move of a list out of the dissection is a decision, not a silence.
const EXEMPT: &[(&str, &str)] = &[];

/// Below this the scan resolved the wrong root or read the wrong crate.
const MIN_PRODUCERS: usize = 3;

/// The words of `text`: its maximal runs of Python's `\w`. A name that is itself one word
/// matches `\b<name>\b` in a text exactly when it is one of them, so each name is a set lookup
/// rather than a pattern compiled for it; the tree holds tens of thousands of method names.
fn words(text: &str) -> HashSet<&str> {
    text.split(|c: char| !(py::is_alnum(c) || c == '_'))
        .filter(|w| !w.is_empty())
        .collect()
}

/// Every block an `opener` line opens, brace-counted line by line, keyed by the name it captures;
/// the first of a name kept. A method body is kept even when no brace opened it (a signature),
/// a trait body only when one did.
fn blocks(text: &str, opener: &Re, needs_brace: bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let lines = py::splitlines(text);
    let mut at = 0;
    while at < lines.len() {
        let Some(found) = opener.match_(lines[at]) else {
            at += 1;
            continue;
        };
        let name = found.g(1).to_string();
        let mut depth: i64 = 0;
        let mut started = false;
        let mut body: Vec<&str> = Vec::new();
        while at < lines.len() {
            let line = lines[at];
            depth += braces(line);
            if line.contains('{') {
                started = true;
            }
            body.push(line);
            at += 1;
            if started && depth <= 0 {
                break;
            }
        }
        if (started || !needs_brace) && !out.iter().any(|(n, _)| *n == name) {
            out.push((name, body.join("\n")));
        }
    }
    out
}

/// `line.count("{") - line.count("}")`.
fn braces(line: &str) -> i64 {
    let count = |c: char| line.matches(c).count() as i64;
    count('{') - count('}')
}

/// Every spelling a field can use to hold decoded messages: `(patterns, aliases, dyn_traits)`.
fn widen_population(texts: &[&str]) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut known: BTreeSet<String> = BTreeSet::from(["MessageList".to_string()]);
    let mut aliases: BTreeSet<String> = BTreeSet::new();
    // A fixpoint in practice; bounded so a cycle cannot hang.
    for _ in 0..8 {
        let mut grew = false;
        for text in texts {
            for found in TYPE_ALIAS.finditer(text) {
                let (name, rhs) = (found.g(1), found.g(2));
                if known.contains(name) {
                    continue;
                }
                let rhs = words(rhs);
                if known.iter().any(|k| rhs.contains(k.as_str())) {
                    known.insert(name.to_string());
                    aliases.insert(name.to_string());
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    let mut dyn_traits: BTreeSet<String> = BTreeSet::new();
    for text in texts {
        for (name, body) in blocks(text, &TRAIT_OPEN, true) {
            if known.contains(&name) {
                continue;
            }
            let body = words(&body);
            if known.iter().any(|k| body.contains(k.as_str())) {
                dyn_traits.insert(name);
            }
        }
    }
    let mut patterns: Vec<String> = known.into_iter().collect();
    patterns.extend(
        dyn_traits
            .iter()
            .map(|t| format!(r"dyn\s+{}", pyre::escape(t))),
    );
    (
        patterns,
        aliases.into_iter().collect(),
        dyn_traits.into_iter().collect(),
    )
}

/// Whether a field's type holds a list of decoded messages, for one population's spellings.
struct Holds {
    borrowed: Re,
    named: Re,
}

impl Holds {
    /// The two patterns of the population `patterns`, compiled once for every field.
    fn new(patterns: &[String]) -> Holds {
        let names = patterns.join("|");
        Holds {
            borrowed: Re::new(
                &format!(r"&\s*(?:'\w+\s+)?(?:mut\s+)?(?:\w+::)*(?:{names})\b"),
                pyre::NONE,
            ),
            named: Re::new(&format!(r"\b(?:{names})\b"), pyre::NONE),
        }
    }

    /// Every mention behind a reference is a view onto a list some owner holds, so it is taken
    /// out first.
    fn holds(&self, field_type: &str) -> bool {
        self.named.is_match(&self.borrowed.sub_str(field_type, ""))
    }
}

/// The lint over `(path, text)` pairs in path order; `crates` is the directory it names when
/// there are none.
fn evaluate(files: &[(&str, String)], crates: &Path) -> Report {
    let mut report = Report::default();
    if files.is_empty() {
        report.out(format!(
            "message-producer lint: FAIL no sources under {}",
            crates.display()
        ));
        report.code = 1;
        return report;
    }
    let texts: Vec<&str> = files.iter().map(|(_, text)| text.as_str()).collect();
    let (patterns, aliases, dyn_traits) = widen_population(&texts);
    let producer_type = Re::new(
        &PRODUCER_TYPE_TEMPLATE.replace("%s", &patterns.join("|")),
        pyre::NONE,
    );
    let holds = Holds::new(&patterns);

    // The type's own definition is not a field of it; found from the tree rather than by a
    // file name, comment lines excluded because prose names the struct all over the workspace.
    let definition: BTreeSet<&str> = files
        .iter()
        .filter(|(_, text)| {
            py::splitlines(text)
                .into_iter()
                .filter(|line| !py::strip(line).starts_with("//"))
                .any(|line| DEFINITION.match_(line).is_some())
        })
        .map(|(path, _)| *path)
        .collect();
    if definition.len() != 1 {
        report.out(format!(
            "message-producer lint: FAIL expected exactly one file defining `struct MessageList`, \
             found {}. The population's anchor is ambiguous and this gate cannot speak for it.",
            definition.len()
        ));
        report.code = 1;
        return report;
    }

    let mut producers: Vec<(&str, String)> = Vec::new();
    let mut bodies: HashMap<String, String> = HashMap::new();
    for (path, text) in files {
        bodies.extend(blocks(text, &FN_OPEN, false));
        if definition.contains(path) {
            continue;
        }
        let mut depth: i64 = 0;
        let mut in_struct = false;
        for line in py::splitlines(text) {
            // Comments carry the type in prose; only a real field declaration counts.
            if py::strip(line).starts_with("//") {
                continue;
            }
            if !in_struct && STRUCT_OPEN.match_(line).is_some() && line.contains('{') {
                in_struct = true;
                depth = 0;
            }
            if in_struct {
                if let Some(found) = producer_type.match_(line) {
                    if holds.holds(found.g(2)) {
                        producers.push((*path, found.g(1).to_string()));
                    }
                }
                depth += braces(line);
                if depth <= 0 && line.contains('}') {
                    in_struct = false;
                }
            }
        }
    }

    if producers.len() < MIN_PRODUCERS {
        report.out(format!(
            "message-producer lint: FAIL only {} producer(s) found; the scan is reading the wrong \
             tree (expected at least {MIN_PRODUCERS})",
            producers.len()
        ));
        report.code = 1;
        return report;
    }

    let Some(enumeration) = bodies.get(ENUMERATION) else {
        report.out(format!(
            "message-producer lint: FAIL `{ENUMERATION}` not found -- the enumeration the planes \
             walk is gone or renamed, and this gate cannot speak for a door that does not exist"
        ));
        report.code = 1;
        return report;
    };

    // One hop: the enumeration's own text, plus the body of every method it names.
    let named = words(enumeration);
    let mut reach = named.clone();
    for (name, body) in &bodies {
        if name != ENUMERATION && named.contains(name.as_str()) {
            reach.extend(words(body));
        }
    }

    let findings: Vec<&(&str, String)> = producers
        .iter()
        .filter(|(_, field)| !EXEMPT.iter().any(|(exempt, _)| exempt == field))
        .filter(|(_, field)| !reach.contains(field.as_str()))
        .collect();
    if !findings.is_empty() {
        for (rel, field) in findings {
            report.out(format!(
                "message-producer lint: FAIL {rel}: the field `{field}` holds a `MessageList` and \
                 `{ENUMERATION}` does not reach it"
            ));
        }
        report.out(concat!(
            "    Every list of decoded messages must be in the enumeration the\n",
            "    four census planes walk, or registered in EXEMPT with the\n",
            "    reason. A producer outside it is censused by nothing, and the\n",
            "    planes report the traffic as absent rather than as unread --\n",
            "    which has shipped five times (R311y668, y678, y699, y700, y720)."
        ));
        report.code = 1;
        return report;
    }

    report.out(format!(
        "message-producer lint: OK ({} list(s) of decoded messages, all reached by \
         `{ENUMERATION}`; {} exempt; {} alias(es) and {} trait object(s) in the population)",
        producers.len(),
        EXEMPT.len(),
        aliases.len(),
        dyn_traits.len()
    ));
    report
}

/// A tree the corpus cannot read.
fn unreadable(e: &wz_corpus::Error) -> Report {
    Report {
        stdout: format!("message-producer lint: FAIL cannot read the tree: {e}\n"),
        code: 1,
        ..Report::default()
    }
}

/// The lint over a tree's corpus.
fn lint(corpus: &Corpus, root: &Path) -> Report {
    let mut files: Vec<(&str, String)> = Vec::new();
    for file in corpus.files_in(&["crates/**/*.rs"]) {
        let path = file.path();
        // Vendored trees are somebody else's code and carry no planes of ours.
        if !path.starts_with("crates/") || !path.ends_with(".rs") || path.contains("/target/") {
            continue;
        }
        match file.text() {
            Ok(text) => files.push((path, py::universal_newlines(text))),
            Err(e) => return unreadable(&e),
        }
    }
    evaluate(&files, &root.join("crates"))
}

/// The owner/borrower line, in both directions.
const CASES: [(&str, bool); 12] = [
    ("MessageList", true),
    ("messages::MessageList", true),
    ("[MessageList; 2]", true),
    ("Vec<(FlowKey, MessageList)>", true),
    ("Box<MessageList>", true),
    ("Frames", true),
    ("&'a MessageList", false),
    ("&MessageList", false),
    ("Vec<(FlowKey, &'a messages::MessageList)>", false),
    ("&'a mut wz_capture::messages::MessageList", false),
    ("(&'a MessageList, MessageList)", true),
    ("&'a [MessageList]", true),
];

fn py_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

fn selftest() -> Report {
    let holds = Holds::new(&["MessageList".to_string(), "Frames".to_string()]);
    let mut report = Report::default();
    let mut failed = 0;
    for (field_type, want) in CASES {
        let got = holds.holds(field_type);
        if got != want {
            failed += 1;
            report.out(format!(
                "message-producer selftest: FAIL {}: holds={}, want {}",
                py_str(field_type),
                py_bool(got),
                py_bool(want)
            ));
        }
    }
    if failed > 0 {
        report.code = 1;
        return report;
    }
    report.out(format!(
        "message-producer selftest: OK ({} case(s))",
        CASES.len()
    ));
    report
}

/// The gate.
pub struct MessageProducerLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &MessageProducerLint;

impl Gate for MessageProducerLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify message_producer_lint")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => lint(corpus, cx.root()),
            Err(e) => unreadable(&e),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            return selftest();
        }
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "message_producer_lint");
    }

    #[test]
    fn a_name_is_a_word_of_a_text_where_python_word_bounds_it() {
        let found: BTreeSet<&str> = words("self.frames_kept(&x.kept);\nlet été = r#raw+1x;")
            .into_iter()
            .collect();
        let want: BTreeSet<&str> = [
            "self",
            "frames_kept",
            "x",
            "kept",
            "let",
            "été",
            "r",
            "raw",
            "1x",
        ]
        .into_iter()
        .collect();
        assert_eq!(found, want);
        // The name inside a longer word is not that word, as `\bframes\b` does not match it.
        assert!(!words("self.frames_kept").contains("frames"));
        assert!(words("").is_empty());
    }

    const DEFINES: &str = "/// A list of decoded messages; `struct MessageList` in prose.\n\
        // pub struct MessageList {\n\
        pub struct MessageList {\n    frames: Vec<u8>,\n}\n";

    const DISSECTION: &str = "pub struct Dissection<'a> {\n\
        \x20   pub frames: MessageList,\n\
        \x20   kept: [MessageList; 2],\n\
        \x20   rows: Vec<(u8, MessageList)>,\n\
        \x20   view: &'a MessageList,\n\
        \x20   count: usize,\n\
        }\n\
        \n\
        impl Dissection<'_> {\n\
        \x20   pub fn message_lists_with_origin(&self) -> Vec<u8> {\n\
        \x20       let _ = &self.frames;\n\
        \x20       self.helper()\n\
        \x20   }\n\
        \n\
        \x20   fn helper(&self) -> Vec<u8> {\n\
        \x20       let _ = (&self.kept, &self.rows);\n\
        \x20       Vec::new()\n\
        \x20   }\n\
        }\n\
        \n\
        fn build() -> Dissection<'static> {\n\
        \x20   Dissection { frames: MessageList::new(), kept: todo!(), rows: Vec::new(), count: 0 }\n\
        }\n";

    fn run(files: &[(&str, &str)]) -> Report {
        let corpus = Corpus::in_memory(files.iter().copied());
        lint(&corpus, Path::new("/nonexistent"))
    }

    #[test]
    fn the_owner_borrower_cases_hold() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report.stdout,
            "message-producer selftest: OK (12 case(s))\n"
        );
        let with_trait = ["MessageList".to_string(), r"dyn\s+Source".to_string()];
        let holds = Holds::new(&with_trait);
        assert!(holds.holds("Box<dyn Source>"));
        assert!(!holds.holds("&'a [u8]"));
    }

    #[test]
    fn a_tree_whose_lists_are_all_reached_passes() {
        let report = run(&[
            ("crates/a/src/passive_messages.rs", DEFINES),
            ("crates/a/src/dissect.rs", DISSECTION),
            (
                "crates/a/target/gen.rs",
                "struct Lost {\n    lost: MessageList,\n}\n",
            ),
            (
                "tools/b/src/lib.rs",
                "struct Lost {\n    lost: MessageList,\n}\n",
            ),
        ]);
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report.stdout,
            "message-producer lint: OK (3 list(s) of decoded messages, all reached by \
             `message_lists_with_origin`; 0 exempt; 0 alias(es) and 0 trait object(s) in the \
             population)\n"
        );
    }

    #[test]
    fn a_field_the_enumeration_does_not_reach_fails_by_name() {
        let source = "pub type Frames = MessageList;\n\
            type Again = Frames;\n\
            pub trait Source {\n    fn frames(&self) -> &MessageList;\n}\n\
            pub struct Elsewhere {\n    lost: MessageList,\n    aliased: Again,\n    \
            hidden: Box<dyn Source>,\n    // ghost: MessageList,\n}\n";
        let report = run(&[
            ("crates/a/src/passive_messages.rs", DEFINES),
            ("crates/a/src/dissect.rs", DISSECTION),
            ("crates/b/src/source.rs", source),
        ]);
        assert_eq!(report.code, 1);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(
            &lines[..3],
            [
                "message-producer lint: FAIL crates/b/src/source.rs: the field `lost` holds a \
                 `MessageList` and `message_lists_with_origin` does not reach it",
                "message-producer lint: FAIL crates/b/src/source.rs: the field `aliased` holds a \
                 `MessageList` and `message_lists_with_origin` does not reach it",
                "message-producer lint: FAIL crates/b/src/source.rs: the field `hidden` holds a \
                 `MessageList` and `message_lists_with_origin` does not reach it",
            ]
        );
        assert_eq!(
            lines[3],
            "    Every list of decoded messages must be in the enumeration the"
        );
        assert_eq!(lines.len(), 8);
        let texts = [source];
        let (patterns, aliases, dyn_traits) = widen_population(&texts);
        assert_eq!(aliases, ["Again", "Frames"]);
        assert_eq!(dyn_traits, ["Source"]);
        assert_eq!(
            patterns,
            ["Again", "Frames", "MessageList", r"dyn\s+Source"]
        );
    }

    #[test]
    fn a_tree_it_cannot_speak_for_is_refused() {
        let empty = run(&[("tools/b/src/lib.rs", DEFINES)]);
        assert_eq!(empty.code, 1);
        assert_eq!(
            empty.stdout,
            "message-producer lint: FAIL no sources under /nonexistent/crates\n"
        );
        let twice = run(&[
            ("crates/a/src/one.rs", DEFINES),
            ("crates/a/src/two.rs", DEFINES),
            ("crates/a/src/dissect.rs", DISSECTION),
        ]);
        assert_eq!(twice.code, 1);
        assert!(twice.stdout.starts_with(
            "message-producer lint: FAIL expected exactly one file defining `struct \
             MessageList`, found 2."
        ));
        let few = run(&[
            ("crates/a/src/passive_messages.rs", DEFINES),
            (
                "crates/a/src/x.rs",
                "struct X {\n    a: MessageList,\n    b: &'a MessageList,\n}\n",
            ),
        ]);
        assert_eq!(
            few.stdout,
            "message-producer lint: FAIL only 1 producer(s) found; the scan is reading the wrong \
             tree (expected at least 3)\n"
        );
        let renamed = DISSECTION.replace("message_lists_with_origin", "message_lists");
        let gone = run(&[
            ("crates/a/src/passive_messages.rs", DEFINES),
            ("crates/a/src/dissect.rs", renamed.as_str()),
        ]);
        assert_eq!(gone.code, 1);
        assert!(gone
            .stdout
            .starts_with("message-producer lint: FAIL `message_lists_with_origin` not found -- "));
    }

    #[test]
    fn only_a_lone_selftest_is_the_selftest() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let selftest = MessageProducerLint.main(&cx, &["--selftest".to_string()]);
        assert_eq!(selftest.code, 0);
        let other = MessageProducerLint.main(&cx, &["--selftest".to_string(), "x".to_string()]);
        assert_eq!(other.code, 1);
        assert!(other
            .stdout
            .starts_with("message-producer lint: FAIL cannot read the tree: "));
    }
}
