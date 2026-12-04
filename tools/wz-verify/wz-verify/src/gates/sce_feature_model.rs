// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `sce-feature-model`: the feature model a crate's state machines are gated by is generated
//! from the crate's own cargo features, and the committed model is the one the manifest gives.
//!
//! The port of `scripts/lib/sce_feature_model.py`, whose docstring states what the model is and
//! what it leaves out (`default`, a name SCE cannot spell, an implication naming another crate).
//! `--check`, `--selftest`, `--write` and `--emit CRATE` (each the whole argv, as the script
//! compares it) print what the script prints, on the same streams, with the same exit codes;
//! anything else is the usage on stderr, exit 64. The features are what `cargo metadata --no-deps
//! --format-version 1 --offline` in `crates/` reports, asked through the corpus.
//!
//! Deliberate differences:
//!
//! 1. The committed models are read from the corpus, not the disk, and the selftest's "every
//!    model's crate is a crate of the workspace" arm asks the corpus for each `Cargo.toml`; a
//!    tree the corpus cannot read makes that arm fail, and the check refuses it as
//!    `  sce-feature-model FAIL: the tree cannot be read: <error>`, exit 1.
//! 2. An exception the script does not catch is printed as the last line of its traceback, on
//!    stderr, exit 1: a cargo that exits non-zero is the `CalledProcessError` line, a crate the
//!    workspace lacks the `KeyError` line, a cycle the `ValueError` line. A cargo that cannot be
//!    started, output that is not JSON, or JSON not shaped as cargo's is reported with the
//!    corpus's or the reader's own words, where Python names its exception class.
//! 3. The selftest's well-formedness arm reads the model with a reader of the XML a model can hold
//!    (the declaration, comments, processing instructions, elements, attributes, references,
//!    CDATA, bound namespace prefixes) where the script asks expat; a document type declaration
//!    is refused as not well-formed, and no model has one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Report};
use crate::text::{py_str, py_str_list};

/// The crates whose generated state machines are gated, and where each one's model lives.
const MODELS: [(&str, &str); 1] = [("wz-session-core", "sources/features/wz-session-core.scxml")];

/// The name SCE accepts for a feature.
static NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r"[a-z][a-z0-9]*(-[a-z0-9]+)*\Z", pyre::NONE));

const CARGO_ARGS: [&str; 4] = ["--no-deps", "--format-version", "1", "--offline"];

const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!--
  SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
  SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
-->
<!--
  GENERATED from crates/{crate}/Cargo.toml by scripts/lib/sce_feature_model.py in its write mode.
  Do not edit: the same script in its check mode fails when this file is stale. (No two
  hyphens in a row appear in this comment: an XML comment cannot hold them, and SCE parses it.)

  The features the state machines {crate} compiles may be gated on (SCE's ADR 0057,
  docs/upstream-parity.md decision D7): the crate's cargo features, each with the features of
  the same crate it implies. Left out: `default`{skipped}.
-->
"#;

const USAGE: &str = "
    sce_feature_model.py --emit CRATE    print the model of CRATE
    sce_feature_model.py --write         write every model in MODELS
    sce_feature_model.py --check         every model in MODELS is the one this generates
    sce_feature_model.py --selftest
";

/// A crate's `[features]`: each feature and what it implies, in the manifest's order.
type Features = BTreeMap<String, Vec<String>>;

/// Every workspace crate's features.
type Workspace = BTreeMap<String, Features>;

fn spellable(name: &str) -> bool {
    name != "default" && NAME.match_(name).is_some()
}

/// Every workspace crate's `[features]` as cargo reads them, or the report the script ends with.
fn workspace_features(corpus: &Corpus) -> Result<Workspace, Report> {
    let meta = corpus
        .cargo_metadata("crates", &CARGO_ARGS)
        .map_err(|e| Report::refused(format!("sce-feature-model: FAIL -- cargo metadata: {e}")))?;
    if meta.code != Some(0) {
        let mut argv = vec!["cargo", "metadata"];
        argv.extend(CARGO_ARGS);
        return Err(Report::refused(format!(
            "subprocess.CalledProcessError: Command '{}' returned non-zero exit status {}.",
            py_str_list(&argv),
            meta.code.unwrap_or(-1)
        )));
    }
    let json = meta
        .json()
        .map_err(|e| Report::refused(format!("json.decoder.JSONDecodeError: {e}")))?;
    let shape =
        || Report::refused("sce-feature-model: FAIL -- cargo metadata is not shaped as cargo's");
    let mut out = Workspace::new();
    for package in json
        .get("packages")
        .and_then(|p| p.as_array())
        .ok_or_else(shape)?
    {
        let name = package
            .get("name")
            .and_then(|n| n.as_str())
            .ok_or_else(shape)?;
        let mut features = Features::new();
        for (feature, implies) in package
            .get("features")
            .and_then(|f| f.as_object())
            .ok_or_else(shape)?
        {
            let implies = implies
                .as_array()
                .ok_or_else(shape)?
                .iter()
                .map(|i| i.as_str().map(str::to_string).ok_or_else(shape))
                .collect::<Result<Vec<String>, Report>>()?;
            features.insert(feature.clone(), implies);
        }
        out.insert(name.to_string(), features);
    }
    Ok(out)
}

/// The model document of `crate_name`, and the features it could not carry.
fn model(crate_name: &str, features: &Features) -> (String, Vec<String>) {
    let skipped: Vec<String> = features
        .keys()
        .filter(|f| *f != "default" && NAME.match_(f).is_none())
        .cloned()
        .collect();
    let carried: BTreeSet<&str> = features
        .keys()
        .map(String::as_str)
        .filter(|f| spellable(f))
        .collect();
    let lines: Vec<String> = carried
        .iter()
        .map(|name| {
            let requires: BTreeSet<&str> = features[*name]
                .iter()
                .map(String::as_str)
                .filter(|e| carried.contains(e))
                .collect();
            let attr = if requires.is_empty() {
                String::new()
            } else {
                format!(
                    " requires=\"{}\"",
                    requires.into_iter().collect::<Vec<_>>().join(" ")
                )
            };
            format!("  <sce:feature name=\"{name}\"{attr}/>")
        })
        .collect();
    let skipped_text: String = skipped
        .iter()
        .map(|s| format!(", `{s}` (a name SCE cannot spell)"))
        .collect();
    let doc = format!(
        "{}<scxml xmlns=\"http://www.w3.org/2005/07/scxml\" xmlns:sce=\"http://sce.dev/ext\"\n       \
         version=\"1.0\" sce:kind=\"feature-model\" name=\"{crate_name}\">\n{}\n</scxml>\n",
        HEADER
            .replace("{crate}", crate_name)
            .replace("{skipped}", &skipped_text),
        lines.join("\n")
    );
    (doc, skipped)
}

/// A cycle of implications among the carried features; none when there is none.
fn cycle(features: &Features) -> Option<Vec<String>> {
    let carried: BTreeSet<&str> = features
        .keys()
        .map(String::as_str)
        .filter(|f| spellable(f))
        .collect();
    let edges: BTreeMap<&str, Vec<&str>> = carried
        .iter()
        .map(|f| {
            let next = features[*f]
                .iter()
                .map(String::as_str)
                .filter(|e| carried.contains(e))
                .collect();
            (*f, next)
        })
        .collect();
    let mut state: BTreeMap<&str, u8> = BTreeMap::new();
    let mut path: Vec<&str> = Vec::new();

    fn visit<'f>(
        node: &'f str,
        edges: &BTreeMap<&'f str, Vec<&'f str>>,
        state: &mut BTreeMap<&'f str, u8>,
        path: &mut Vec<&'f str>,
    ) -> Option<Vec<String>> {
        state.insert(node, 1);
        path.push(node);
        for &next in &edges[node] {
            if state.get(next) == Some(&1) {
                let at = path.iter().position(|p| *p == next).unwrap_or(0);
                let mut found: Vec<String> = path[at..].iter().map(|p| p.to_string()).collect();
                found.push(next.to_string());
                return Some(found);
            }
            if !state.contains_key(next) {
                if let Some(found) = visit(next, edges, state, path) {
                    return Some(found);
                }
            }
        }
        path.pop();
        state.insert(node, 2);
        None
    }

    for &node in &carried {
        if !state.contains_key(node) {
            if let Some(found) = visit(node, &edges, &mut state, &mut path) {
                return Some(found);
            }
        }
    }
    None
}

/// The model of `crate_name` from the workspace's features, or the report the script ends with.
fn generated(crate_name: &str, workspace: &Workspace) -> Result<String, Report> {
    let Some(features) = workspace.get(crate_name) else {
        return Err(Report::refused(format!("KeyError: {}", py_str(crate_name))));
    };
    if let Some(found) = cycle(features) {
        return Err(Report::refused(format!(
            "ValueError: {crate_name}: the features imply one another in a cycle: {}",
            found.join(" -> ")
        )));
    }
    Ok(model(crate_name, features).0)
}

/// The check over the committed models.
fn check_models(corpus: &Corpus, workspace: &Workspace) -> Report {
    let mut report = Report::default();
    let mut fails = 0;
    for (crate_name, path) in MODELS {
        let want = match generated(crate_name, workspace) {
            Ok(want) => want,
            Err(raised) => {
                report.stderr.push_str(&raised.stderr);
                report.code = raised.code;
                return report;
            }
        };
        match corpus.file(path).map(|f| f.text()) {
            None => {
                report.out(format!(
                    "  sce-feature-model FAIL: {path} is missing: sce_feature_model.py --write"
                ));
                fails += 1;
            }
            Some(Err(e)) => {
                report.err(format!(
                    "  sce-feature-model FAIL: {path} cannot be read: {e}"
                ));
                report.code = 1;
                return report;
            }
            Some(Ok(text)) if py::universal_newlines(text) != want => {
                report.out(format!(
                    "  sce-feature-model FAIL: {path} is not the model crates/{crate_name}/Cargo.toml \
                     gives: sce_feature_model.py --write, and commit it with the manifest"
                ));
                fails += 1;
            }
            Some(Ok(_)) => report.out(format!(
                "  sce-feature-model: OK {path} is the model of crates/{crate_name}/Cargo.toml"
            )),
        }
    }
    report.code = u8::from(fails > 0);
    report
}

fn write_models(root: &Path, workspace: &Workspace) -> Report {
    let mut report = Report::default();
    for (crate_name, path) in MODELS {
        let doc = match generated(crate_name, workspace) {
            Ok(doc) => doc,
            Err(raised) => {
                report.stderr.push_str(&raised.stderr);
                report.code = raised.code;
                return report;
            }
        };
        let target = root.join(path);
        let written = target
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&target, doc));
        if let Err(e) = written {
            report.err(format!(
                "OSError: {e}: {}",
                py_str(&target.display().to_string())
            ));
            report.code = 1;
            return report;
        }
        report.out(format!("  sce-feature-model: wrote {path}"));
    }
    report
}

// ── the well-formedness of a model ──────────────────────────────────────────

/// A reader of the XML a model can hold, judging only whether it is well-formed with its
/// namespace prefixes bound.
struct Xml<'d> {
    doc: &'d str,
    at: usize,
    scopes: Vec<BTreeSet<String>>,
}

impl Xml<'_> {
    fn rest(&self) -> &str {
        &self.doc[self.at..]
    }

    fn eat(&mut self, s: &str) -> bool {
        if self.rest().starts_with(s) {
            self.at += s.len();
            true
        } else {
            false
        }
    }

    fn space(&mut self) -> bool {
        let n = self.rest().len()
            - self
                .rest()
                .trim_start_matches([' ', '\t', '\r', '\n'])
                .len();
        self.at += n;
        n > 0
    }

    fn name(&mut self) -> Option<String> {
        let start_ok = |c: char| c.is_alphabetic() || c == '_' || c == ':' || !c.is_ascii();
        let rest_ok = |c: char| start_ok(c) || c.is_alphanumeric() || c == '-' || c == '.';
        let mut chars = self.rest().char_indices();
        match chars.next() {
            Some((_, c)) if start_ok(c) => {}
            _ => return None,
        }
        let len = chars
            .find(|(_, c)| !rest_ok(*c))
            .map_or(self.rest().len(), |(i, _)| i);
        let name = self.rest()[..len].to_string();
        self.at += len;
        Some(name)
    }

    /// Text up to `end`, consumed with it.
    fn until(&mut self, end: &str) -> Option<&str> {
        let i = self.rest().find(end)?;
        let doc = self.doc;
        let text = &doc[self.at..self.at + i];
        self.at += i + end.len();
        Some(text)
    }

    fn references_ok(text: &str) -> bool {
        let mut rest = text;
        while let Some(i) = rest.find('&') {
            let Some(end) = rest[i..].find(';') else {
                return false;
            };
            let body = &rest[i + 1..i + end];
            let ok = match body {
                "lt" | "gt" | "amp" | "quot" | "apos" => true,
                _ => {
                    if let Some(hex) = body.strip_prefix("#x") {
                        !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit())
                    } else if let Some(dec) = body.strip_prefix('#') {
                        !dec.is_empty() && dec.chars().all(|c| c.is_ascii_digit())
                    } else {
                        false
                    }
                }
            };
            if !ok {
                return false;
            }
            rest = &rest[i + end + 1..];
        }
        true
    }

    fn bound(&self, prefix: &str) -> bool {
        prefix == "xml" || self.scopes.iter().any(|scope| scope.contains(prefix))
    }

    /// Whether a qualified name is well-formed and its prefix bound.
    fn qualified(&self, name: &str, attribute: bool) -> bool {
        match name.split_once(':') {
            None => true,
            Some((prefix, local)) => {
                !prefix.is_empty()
                    && !local.is_empty()
                    && !local.contains(':')
                    && (self.bound(prefix) || (attribute && prefix == "xmlns"))
            }
        }
    }

    fn comment(&mut self) -> bool {
        match self.until("-->") {
            Some(body) => !body.contains("--") && !body.ends_with('-'),
            None => false,
        }
    }

    fn pi(&mut self) -> bool {
        match self.name() {
            Some(target) if !target.eq_ignore_ascii_case("xml") => self.until("?>").is_some(),
            _ => false,
        }
    }

    /// Comments, processing instructions and white space between the parts of a document.
    fn misc(&mut self) -> bool {
        loop {
            self.space();
            if self.eat("<!--") {
                if !self.comment() {
                    return false;
                }
            } else if self.eat("<?") {
                if !self.pi() {
                    return false;
                }
            } else {
                return true;
            }
        }
    }

    /// One element, its `<` already eaten.
    fn element(&mut self) -> bool {
        let Some(name) = self.name() else {
            return false;
        };
        let mut attributes: Vec<(String, String)> = Vec::new();
        let empty = loop {
            let spaced = self.space();
            if self.eat("/>") {
                break true;
            }
            if self.eat(">") {
                break false;
            }
            let Some(attr) = (if spaced { self.name() } else { None }) else {
                return false;
            };
            self.space();
            if !self.eat("=") {
                return false;
            }
            self.space();
            let quote = if self.eat("\"") {
                "\""
            } else if self.eat("'") {
                "'"
            } else {
                return false;
            };
            let Some(value) = self.until(quote).map(str::to_string) else {
                return false;
            };
            if value.contains('<') || !Self::references_ok(&value) {
                return false;
            }
            if attributes.iter().any(|(a, _)| *a == attr) {
                return false;
            }
            attributes.push((attr, value));
        };
        let mut scope = BTreeSet::new();
        for (attr, value) in &attributes {
            if let Some(prefix) = attr.strip_prefix("xmlns:") {
                if value.is_empty() {
                    return false;
                }
                scope.insert(prefix.to_string());
            }
        }
        self.scopes.push(scope);
        let names_ok = self.qualified(&name, false)
            && attributes
                .iter()
                .all(|(attr, _)| self.qualified(attr, true));
        if !names_ok {
            return false;
        }
        if !empty && !self.content(&name) {
            return false;
        }
        self.scopes.pop();
        true
    }

    /// An element's content and its end tag.
    fn content(&mut self, name: &str) -> bool {
        loop {
            let text_len = self.rest().find('<').unwrap_or(self.rest().len());
            let text = &self.rest()[..text_len];
            if text.contains("]]>") || !Self::references_ok(text) {
                return false;
            }
            self.at += text_len;
            if self.rest().is_empty() {
                return false;
            }
            if self.eat("</") {
                let closed = self.name();
                self.space();
                return closed.as_deref() == Some(name) && self.eat(">");
            }
            let ok = if self.eat("<!--") {
                self.comment()
            } else if self.eat("<![CDATA[") {
                self.until("]]>").is_some()
            } else if self.eat("<?") {
                self.pi()
            } else {
                self.eat("<") && self.element()
            };
            if !ok {
                return false;
            }
        }
    }
}

/// Whether `doc` is a well-formed XML document.
fn well_formed(doc: &str) -> bool {
    let forbidden = |c: char| (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r');
    if doc.chars().any(forbidden) {
        return false;
    }
    let mut xml = Xml {
        doc,
        at: 0,
        scopes: Vec::new(),
    };
    if xml.eat("<?xml") && (!xml.space() || xml.until("?>").is_none()) {
        return false;
    }
    if !xml.misc() || !xml.eat("<") || !xml.element() {
        return false;
    }
    xml.misc() && xml.rest().is_empty()
}

// ── the selftest ────────────────────────────────────────────────────────────

fn demo_features() -> Features {
    let row = |name: &str, implies: &[&str]| {
        (
            name.to_string(),
            implies.iter().map(|i| i.to_string()).collect(),
        )
    };
    Features::from([
        row("default", &["alloc"]),
        row("alloc", &[]),
        row("no_std", &["dep:portable-atomic"]),
        row("session-unicast", &["alloc", "dep:sha2", "wz-codecs/alloc"]),
        row("session-unicast-accept", &["session-unicast", "other?/x"]),
    ])
}

/// Each arm of the selftest, with whether it holds; `corpus` answers the arm that reads the tree.
fn arms(corpus: Option<&Corpus>) -> Vec<(&'static str, bool)> {
    let features = demo_features();
    let (doc, skipped) = model("demo", &features);
    let looped = Features::from([
        ("a".to_string(), vec!["b".to_string()]),
        ("b".to_string(), vec!["c".to_string()]),
        ("c".to_string(), vec!["a".to_string()]),
    ]);
    vec![
        (
            "default is not a feature of the model",
            !doc.contains("name=\"default\""),
        ),
        (
            "a name SCE cannot spell is left out and named",
            skipped == ["no_std"] && doc.contains("`no_std` (a name SCE cannot spell)"),
        ),
        (
            "an implication within the crate is a requires edge",
            doc.contains(
                "<sce:feature name=\"session-unicast-accept\" requires=\"session-unicast\"/>",
            ),
        ),
        (
            "an edge to another crate or a dependency is not",
            doc.contains("<sce:feature name=\"session-unicast\" requires=\"alloc\"/>"),
        ),
        (
            "a feature that implies nothing has no requires",
            doc.contains("<sce:feature name=\"alloc\"/>"),
        ),
        (
            "the document is a feature model",
            doc.contains("sce:kind=\"feature-model\" name=\"demo\""),
        ),
        ("the document is well-formed XML", well_formed(&doc)),
        (
            "no cycle in an acyclic manifest",
            cycle(&features).is_none(),
        ),
        (
            "a cycle is found",
            cycle(&looped) == Some(vec!["a".into(), "b".into(), "c".into(), "a".into()]),
        ),
        (
            "every model's crate is a crate of the workspace",
            corpus.is_some_and(|corpus| {
                MODELS
                    .iter()
                    .all(|(c, _)| corpus.file(&format!("crates/{c}/Cargo.toml")).is_some())
            }),
        ),
    ]
}

fn selftest(corpus: Option<&Corpus>) -> Report {
    let mut report = Report::default();
    let mut fails = 0;
    for (name, held) in arms(corpus) {
        report.out(format!(
            "  sce-feature-model selftest: {} {name}",
            if held { "ok  " } else { "FAIL" }
        ));
        fails += usize::from(!held);
    }
    if fails == 0 {
        report.out("  sce-feature-model selftest: PASS");
    } else {
        report.out(format!("  sce-feature-model selftest: {fails} FAIL"));
        report.code = 1;
    }
    report
}

/// The gate.
pub struct SceFeatureModel;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SceFeatureModel;

fn unreadable(e: &wz_corpus::Error) -> Report {
    Report::refused(format!(
        "  sce-feature-model FAIL: the tree cannot be read: {e}"
    ))
}

impl Gate for SceFeatureModel {
    fn python(&self) -> &'static str {
        "scripts/lib/sce_feature_model.py"
    }

    fn check(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return unreadable(&e),
        };
        match workspace_features(corpus) {
            Ok(workspace) => check_models(corpus, &workspace),
            Err(report) => report,
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx.corpus().ok())
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        match argv.as_slice() {
            ["--selftest"] => self.selftest(cx),
            ["--check"] => self.check(cx),
            ["--write"] | ["--emit", _] => {
                let corpus = match cx.corpus() {
                    Ok(corpus) => corpus,
                    Err(e) => return unreadable(&e),
                };
                let workspace = match workspace_features(corpus) {
                    Ok(workspace) => workspace,
                    Err(report) => return report,
                };
                match argv.as_slice() {
                    ["--emit", crate_name] => match generated(crate_name, &workspace) {
                        Ok(doc) => Report {
                            stdout: doc,
                            ..Report::default()
                        },
                        Err(report) => report,
                    },
                    _ => write_models(cx.root(), &workspace),
                }
            }
            _ => {
                let mut report = Report {
                    code: 64,
                    ..Report::default()
                };
                report.err(USAGE);
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm(name: &str) {
        let corpus = Corpus::in_memory([("crates/wz-session-core/Cargo.toml", "")]);
        let all = arms(Some(&corpus));
        let (_, held) = all.iter().find(|(n, _)| *n == name).expect("an arm");
        assert!(held, "{name}");
    }

    #[test]
    fn default_is_not_a_feature_of_the_model() {
        arm("default is not a feature of the model");
    }

    #[test]
    fn a_name_sce_cannot_spell_is_left_out_and_named() {
        arm("a name SCE cannot spell is left out and named");
    }

    #[test]
    fn an_implication_within_the_crate_is_a_requires_edge() {
        arm("an implication within the crate is a requires edge");
    }

    #[test]
    fn an_edge_to_another_crate_or_a_dependency_is_not() {
        arm("an edge to another crate or a dependency is not");
    }

    #[test]
    fn a_feature_that_implies_nothing_has_no_requires() {
        arm("a feature that implies nothing has no requires");
    }

    #[test]
    fn the_document_is_a_feature_model() {
        arm("the document is a feature model");
    }

    #[test]
    fn the_document_is_well_formed_xml() {
        arm("the document is well-formed XML");
        assert!(!well_formed(
            "<?xml version=\"1.0\"?>\n<!-- a -- b -->\n<a/>\n"
        ));
        assert!(!well_formed("<a><b></a></b>"));
        assert!(!well_formed("<p:a/>"));
        assert!(!well_formed("<a x=\"1\" x=\"2\"/>"));
        assert!(!well_formed("<a/><b/>"));
        assert!(!well_formed("<a>&nbsp;</a>"));
        assert!(well_formed(
            "<?xml version=\"1.0\"?>\n<!-- c -->\n<a xmlns:p=\"u\" p:k='v'><p:b>&amp;&#x41;</p:b><![CDATA[<]]></a>\n"
        ));
    }

    #[test]
    fn no_cycle_in_an_acyclic_manifest() {
        arm("no cycle in an acyclic manifest");
    }

    #[test]
    fn a_cycle_is_found() {
        arm("a cycle is found");
    }

    #[test]
    fn every_models_crate_is_a_crate_of_the_workspace() {
        arm("every model's crate is a crate of the workspace");
        let without = Corpus::in_memory([("crates/other/Cargo.toml", "")]);
        let report = selftest(Some(&without));
        assert_eq!(report.code, 1);
        assert!(report.stdout.ends_with(
            "  sce-feature-model selftest: FAIL every model's crate is a crate of the \
             workspace\n  sce-feature-model selftest: 1 FAIL\n"
        ));
    }

    #[test]
    fn the_demo_model_is_the_document_sce_reads() {
        let (doc, _) = model("demo", &demo_features());
        assert!(doc.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!--\n"));
        assert!(doc.contains(
            "  GENERATED from crates/demo/Cargo.toml by scripts/lib/sce_feature_model.py in its \
             write mode.\n"
        ));
        assert!(doc.contains("Left out: `default`, `no_std` (a name SCE cannot spell).\n-->\n"));
        assert!(doc.ends_with(concat!(
            "<scxml xmlns=\"http://www.w3.org/2005/07/scxml\" xmlns:sce=\"http://sce.dev/ext\"\n",
            "       version=\"1.0\" sce:kind=\"feature-model\" name=\"demo\">\n",
            "  <sce:feature name=\"alloc\"/>\n",
            "  <sce:feature name=\"session-unicast\" requires=\"alloc\"/>\n",
            "  <sce:feature name=\"session-unicast-accept\" requires=\"session-unicast\"/>\n",
            "</scxml>\n",
        )));
        let report = selftest(Some(&Corpus::in_memory([(
            "crates/wz-session-core/Cargo.toml",
            "",
        )])));
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .starts_with("  sce-feature-model selftest: ok   default is not a feature"));
        assert!(report
            .stdout
            .ends_with("  sce-feature-model selftest: PASS\n"));
    }

    #[test]
    fn the_check_compares_each_committed_model() {
        let workspace = Workspace::from([("wz-session-core".to_string(), demo_features())]);
        let (path, want) = (
            MODELS[0].1,
            generated("wz-session-core", &workspace).expect("a model"),
        );
        let good = Corpus::in_memory([(path, want.as_str())]);
        let report = check_models(&good, &workspace);
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
        assert_eq!(
            report.stdout,
            "  sce-feature-model: OK sources/features/wz-session-core.scxml is the model of \
             crates/wz-session-core/Cargo.toml\n"
        );
        let stale = Corpus::in_memory([(path, "<scxml/>\n")]);
        let report = check_models(&stale, &workspace);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            "  sce-feature-model FAIL: sources/features/wz-session-core.scxml is not the model \
             crates/wz-session-core/Cargo.toml gives: sce_feature_model.py --write, and commit \
             it with the manifest\n"
        );
        let missing = check_models(&Corpus::in_memory(Vec::<(&str, &str)>::new()), &workspace);
        assert_eq!(
            missing.stdout,
            "  sce-feature-model FAIL: sources/features/wz-session-core.scxml is missing: \
             sce_feature_model.py --write\n"
        );
        let report = check_models(&good, &Workspace::new());
        assert_eq!(
            (report.code, report.stderr.as_str()),
            (1, "KeyError: 'wz-session-core'\n")
        );
        let looped = Workspace::from([(
            "wz-session-core".to_string(),
            Features::from([
                ("x".to_string(), vec!["y".to_string()]),
                ("y".to_string(), vec!["x".to_string()]),
            ]),
        )]);
        assert_eq!(
            check_models(&good, &looped).stderr,
            "ValueError: wz-session-core: the features imply one another in a cycle: x -> y -> \
             x\n"
        );
    }

    #[test]
    fn any_other_argv_is_the_usage() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        for argv in [vec![], vec!["--emit"], vec!["--check", "--selftest"]] {
            let argv: Vec<String> = argv.into_iter().map(str::to_string).collect();
            let report = SceFeatureModel.main(&cx, &argv);
            assert_eq!(report.code, 64);
            assert_eq!(
                report.stderr,
                "\n    sce_feature_model.py --emit CRATE    print the model of CRATE\n    \
                 sce_feature_model.py --write         write every model in MODELS\n    \
                 sce_feature_model.py --check         every model in MODELS is the one this \
                 generates\n    sce_feature_model.py --selftest\n\n"
            );
        }
        let check = SceFeatureModel.main(&cx, &["--check".to_string()]);
        assert_eq!(check.code, 1);
        assert!(check
            .stderr
            .starts_with("  sce-feature-model FAIL: the tree cannot be read: "));
        let selftest = SceFeatureModel.main(&cx, &["--selftest".to_string()]);
        assert_eq!(selftest.code, 1);
    }
}
