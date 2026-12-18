// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the gates of the single-source census share: the item a kind finds (one fact stated in
//! more than one place), the committed census `deploy/ssot_census.toml` they are held to, and the
//! four ways each is run.
//!
//! - `--check` prints every item of the kind, one line each with its places, the place the
//!   kind's rule names as the one source and the size-step register rows that name it, and exits
//!   1 while any item is left: an item is red until one place states its fact.
//! - `--no-new` holds the computed items to the kind's section of the census, both ways: an
//!   item the census does not list, a row no item matches, and an item stated in more places
//!   than its row counts each fail. An item stated in fewer places passes, so a step that removes
//!   one copy lands without touching the census; the step that removes the last copy removes the
//!   row with it. Lines, the named source and the register are for the reader and not held: an
//!   edit elsewhere in a file moves them.
//! - `--table` prints the kind's section of the census as the tree computes it, to replace the
//!   one committed.
//! - `--selftest` drives the kind's rule over fixtures in both directions.
//!
//! Every kind reads the crates of the workspace outside a test build (the module tree
//! [`wz_corpus::type_graph`] reads), so a fact a test restates, as an oracle must, is no item.

use std::collections::{BTreeMap, BTreeSet};

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::shapes::{Shape, Shapes};
use wz_corpus::type_graph::{Def, TypeGraph};
use wz_corpus::{Corpus, SourceFile};

use crate::gate::{prog, Context, Gate, Report};

/// The census every kind is held to, from the root.
pub const TABLE: &str = "deploy/ssot_census.toml";

/// The size-step register whose rows an item names.
pub const REGISTER: &str = "deploy/size-steps/register";

/// One place a fact is stated.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub path: String,
    pub line: usize,
    /// What the place names the fact by there (`Engine`, `Z_OK`, `MAX_KEYEXPR_BYTES`).
    pub name: String,
}

impl Place {
    pub fn at(&self) -> String {
        format!("{}:{}", self.path, self.line)
    }
}

/// One fact stated in more than one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// What names the item in its kind, stable while its places stay: no line number.
    pub key: String,
    /// Every place it is stated, in path order.
    pub places: Vec<Place>,
    /// The path of the place the kind's rule names as the one source, where it names one.
    pub source: Option<String>,
    /// The bytes of the copies past the source: what one source would take away.
    pub bytes: usize,
    /// What makes the places one fact, in a few words.
    pub why: String,
}

impl Item {
    /// The item over `places`, ordered.
    pub fn new(key: String, mut places: Vec<Place>, why: String) -> Item {
        places.sort();
        places.dedup();
        Item {
            key,
            places,
            source: None,
            bytes: 0,
            why,
        }
    }
}

/// A row of a kind's section of the census.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub count: usize,
}

/// One kind of the census.
pub trait Kind: Sync {
    /// The gate's report prefix (`ssot-type-twin`).
    fn label(&self) -> &'static str;
    /// The census section the kind's rows are kept under (`type_twin`).
    fn section(&self) -> &'static str;
    /// Every item of the kind in `corpus`, ordered by key.
    fn items(&self, corpus: &Corpus) -> Result<Vec<Item>, String>;
    /// What the selftest found wrong; empty when every fixture holds.
    fn selftest_failures(&self) -> Vec<String>;
    /// How many fixture cases the selftest drives.
    fn selftest_cases(&self) -> usize;
}

/// The command line every kind takes.
pub const CLI: Cli = Cli {
    description: None,
    args: &[
        Arg::flag(&["--check"], "check"),
        Arg::flag(&["--no-new"], "no_new"),
        Arg::flag(&["--table"], "table"),
        Arg::flag(&["--selftest"], "selftest"),
    ],
    groups: &[],
    epilog: None,
    add_help: true,
    raw_description: false,
};

/// The `main` of a kind's gate: `--selftest`, `--table`, `--no-new` or `--check`, the first
/// of them given, and the usage error when none is.
pub fn main<G: Gate + ?Sized>(gate: &G, kind: &dyn Kind, cx: &Context, argv: &[String]) -> Report {
    let prog = prog(gate);
    let args = match CLI.parse(prog, argv) {
        Ok(args) => args,
        Err(stop) => return stop.into(),
    };
    if args.flag("selftest") {
        return selftest(kind);
    }
    let mode = if args.flag("table") {
        Mode::Table
    } else if args.flag("no_new") {
        Mode::NoNew
    } else if args.flag("check") {
        Mode::Check
    } else {
        return CLI
            .error(prog, "state --check, --no-new, --table or --selftest")
            .into();
    };
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => {
            return Report::refused(format!(
                "{}: FAIL -- cannot read the tree: {e}",
                kind.label()
            ))
        }
    };
    let items = match kind.items(corpus) {
        Ok(items) => items,
        Err(e) => return Report::refused(format!("{}: FAIL -- cannot grade: {e}", kind.label())),
    };
    match mode {
        Mode::Check => check(kind.label(), &items, &register_rows(corpus)),
        Mode::NoNew => match rows(corpus, kind.section()) {
            Ok(rows) => no_new(kind.label(), &items, &rows),
            Err(e) => Report::refused(format!("{}: FAIL -- {e}", kind.label())),
        },
        Mode::Table => {
            let mut report = Report::default();
            report.stdout = table(kind.section(), &items, &register_rows(corpus));
            report
        }
    }
}

enum Mode {
    Check,
    NoNew,
    Table,
}

fn selftest(kind: &dyn Kind) -> Report {
    let mut failures = kind.selftest_failures();
    failures.extend(shared_selftest_failures());
    let mut report = Report::default();
    if !failures.is_empty() {
        for line in &failures {
            report.err(format!("{}: SELFTEST FAIL -- {line}", kind.label()));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "{}: selftest OK -- {} fixture cases, each in its direction",
        kind.label(),
        kind.selftest_cases() + SHARED_CASES
    ));
    report
}

/// Every item, one line each; exit 1 while any is left.
pub fn check(label: &str, items: &[Item], register: &BTreeMap<String, String>) -> Report {
    let mut report = Report::default();
    if items.is_empty() {
        report.out(format!(
            "{label}: OK -- no fact of this kind is stated in more than one place"
        ));
        return report;
    }
    report.code = 1;
    report.out(format!(
        "{label}: FAIL -- {} fact(s) stated in more than one place, {} byte(s) of copies",
        items.len(),
        items.iter().map(|item| item.bytes).sum::<usize>()
    ));
    for item in items {
        let places: Vec<String> = item.places.iter().map(Place::at).collect();
        let rows = named_rows(item, register);
        report.out(format!(
            "  RED {} ({} places, {} B): {} -- source: {}; register: {}; {}",
            item.key,
            item.places.len(),
            item.bytes,
            places.join(", "),
            item.source.as_deref().unwrap_or("undecided"),
            if rows.is_empty() {
                "none".to_string()
            } else {
                rows.join(", ")
            },
            item.why
        ));
    }
    report
}

/// The items held to the census rows, both ways; exit 1 on any difference.
pub fn no_new(label: &str, items: &[Item], rows: &BTreeMap<String, Row>) -> Report {
    let mut findings = Vec::new();
    let computed: BTreeMap<&str, &Item> =
        items.iter().map(|item| (item.key.as_str(), item)).collect();
    for (key, item) in &computed {
        match rows.get(*key) {
            None => {
                findings.push(format!(
                "{key}: stated in {} places ({}) and not in {TABLE}: a new copy, or a row to add",
                item.places.len(),
                item.places.iter().map(Place::at).collect::<Vec<_>>().join(", ")
            ))
            }
            Some(row) if item.places.len() > row.count => findings.push(format!(
                "{key}: stated in {} places, the census counts {}: a copy was added",
                item.places.len(),
                row.count
            )),
            Some(_) => {}
        }
    }
    for key in rows.keys() {
        if !computed.contains_key(key.as_str()) {
            findings.push(format!(
                "{key}: a row of {TABLE} no item of the tree matches: one place states it now, so \
                 the row goes"
            ));
        }
    }
    let mut report = Report::default();
    if findings.is_empty() {
        let fewer = items
            .iter()
            .filter(|item| {
                rows.get(&item.key)
                    .is_some_and(|row| item.places.len() < row.count)
            })
            .count();
        report.out(format!(
            "{label}: OK -- the {} item(s) of the tree are the rows of {TABLE}; {fewer} in fewer \
             places than counted",
            items.len()
        ));
        return report;
    }
    report.code = 1;
    report.out(format!("{label}: FAIL -- the tree and {TABLE} differ"));
    for line in findings {
        report.out(format!("  - {line}"));
    }
    report
}

/// The rows of `section` in the census.
pub fn rows(corpus: &Corpus, section: &str) -> Result<BTreeMap<String, Row>, String> {
    let table = corpus
        .toml(TABLE)
        .map_err(|e| format!("{TABLE}: {e}"))?
        .ok_or_else(|| format!("{TABLE} is missing"))?;
    rows_of(table, section)
}

/// The rows of `section` of a read census.
pub fn rows_of(table: &toml::Table, section: &str) -> Result<BTreeMap<String, Row>, String> {
    let Some(value) = table.get(section) else {
        return Ok(BTreeMap::new());
    };
    let rows = value
        .as_array()
        .ok_or_else(|| format!("{TABLE}: `{section}` is no array of tables"))?;
    let mut out = BTreeMap::new();
    for (index, row) in rows.iter().enumerate() {
        let key = row
            .get("key")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("{TABLE}: {section}[{index}] has no string `key`"))?;
        let count = row
            .get("count")
            .and_then(toml::Value::as_integer)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n >= 2)
            .ok_or_else(|| format!("{TABLE}: {section} `{key}` has no `count` of 2 or more"))?;
        let row = Row {
            key: key.to_string(),
            count,
        };
        if out.insert(key.to_string(), row).is_some() {
            return Err(format!("{TABLE}: {section} lists `{key}` twice"));
        }
    }
    Ok(out)
}

/// The kind's section of the census as the tree computes it.
pub fn table(section: &str, items: &[Item], register: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for item in items {
        out.push_str(&format!("\n[[{section}]]\n"));
        out.push_str(&format!("key = {}\n", quoted(&item.key)));
        out.push_str(&format!("count = {}\n", item.places.len()));
        out.push_str(&format!("bytes = {}\n", item.bytes));
        out.push_str("sites = [\n");
        for place in &item.places {
            out.push_str(&format!("  {},\n", quoted(&place.at())));
        }
        out.push_str("]\n");
        out.push_str(&format!(
            "source = {}\n",
            quoted(item.source.as_deref().unwrap_or(""))
        ));
        let rows = named_rows(item, register);
        out.push_str(&format!(
            "register = [{}]\n",
            rows.iter()
                .map(|r| quoted(r))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        out.push_str(&format!("why = {}\n", quoted(&item.why)));
    }
    out
}

/// `text` as a TOML basic string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The text of each row of the size-step register, by its id (the file stem).
pub fn register_rows(corpus: &Corpus) -> BTreeMap<String, String> {
    let prefix = format!("{REGISTER}/");
    corpus
        .under(REGISTER)
        .iter()
        .filter_map(|path| {
            let stem = path.strip_prefix(&prefix)?.strip_suffix(".toml")?;
            if stem.contains('/') {
                return None;
            }
            let text = corpus.text(path).ok().flatten()?;
            Some((stem.to_string(), text.to_string()))
        })
        .collect()
}

/// The register rows whose text names the item: one of the names its places give it, as a
/// whole word.
fn named_rows(item: &Item, register: &BTreeMap<String, String>) -> Vec<String> {
    let names: BTreeSet<&str> = item
        .places
        .iter()
        .map(|place| place.name.as_str())
        .filter(|name| name.len() >= 4)
        .collect();
    register
        .iter()
        .filter(|(_, text)| names.iter().any(|name| names_word(text, name)))
        .map(|(id, _)| id.clone())
        .collect()
}

/// Whether `text` holds `word` with no identifier character on either side.
pub fn names_word(text: &str, word: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(ident) && !after.is_some_and(ident)
    })
}

/// The words of a name: a CamelCase name split at each capital that follows a lowercase letter
/// or a digit, a snake_case or SCREAMING_CASE name at each underscore, every word in capitals.
pub fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in name.split('_').filter(|part| !part.is_empty()) {
        let mut word = String::new();
        let mut previous: Option<char> = None;
        for c in part.chars() {
            if c.is_uppercase() && previous.is_some_and(|p| p.is_lowercase() || p.is_ascii_digit())
            {
                out.push(std::mem::take(&mut word).to_uppercase());
            }
            word.push(c);
            previous = Some(c);
        }
        if !word.is_empty() {
            out.push(word.to_uppercase());
        }
    }
    out
}

/// The place of `places` in the lowest layer of `deploy/crate_layers.toml` (sys first), when
/// one place alone is there: what the others can depend on without a cycle. None when two places
/// share the lowest layer, or a place's crate is in no layer.
pub fn lowest_layer(corpus: &Corpus, places: &[Place]) -> Option<String> {
    let layers = crate_layers(corpus);
    let mut ranked: Vec<(usize, &Place)> = Vec::new();
    for place in places {
        let dir = place.path.strip_prefix("crates/")?.split('/').next()?;
        let rank = layers.get(dir)?;
        ranked.push((*rank, place));
    }
    let lowest = ranked.iter().map(|(rank, _)| *rank).min()?;
    let at: BTreeSet<&str> = ranked
        .iter()
        .filter(|(rank, _)| *rank == lowest)
        .map(|(_, place)| place.path.as_str())
        .collect();
    let mut only = at.into_iter();
    match (only.next(), only.next()) {
        (Some(path), None) => Some(path.to_string()),
        _ => None,
    }
}

/// The index of each crate's layer in `deploy/crate_layers.toml`, by the crate's directory
/// (its package name, which is its directory in this workspace).
fn crate_layers(corpus: &Corpus) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    let Ok(Some(table)) = corpus.toml("deploy/crate_layers.toml") else {
        return out;
    };
    let Some(layers) = table.get("layer").and_then(toml::Value::as_array) else {
        return out;
    };
    for (rank, layer) in layers.iter().enumerate() {
        for member in layer
            .get("members")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
        {
            out.insert(member.to_string(), rank);
        }
    }
    out
}

/// The crates of the workspace as every kind reads them: the type graph of all of them, and each
/// file their module trees reach outside a test build with what it holds.
pub struct Crates<'c> {
    pub graph: TypeGraph,
    pub files: Vec<FileRead<'c>>,
    /// The committed outputs of SCE's generator (`out/`) no module tree reaches: a crate
    /// `include!`s them. Each is generated; its crate is its directory under `out/` and its module
    /// none.
    pub outside: Vec<FileRead<'c>>,
    /// Where each path is in `files`.
    index: BTreeMap<String, usize>,
}

/// One file of a module tree.
pub struct FileRead<'c> {
    pub path: String,
    /// The crate, by its directory under `crates/`.
    pub krate: String,
    /// The module the file is, from the crate's root.
    pub module: Vec<String>,
    pub file: &'c SourceFile,
    pub shapes: &'c Shapes,
    /// Whether a generator wrote it ([`is_generated`]).
    pub generated: bool,
}

impl<'c> Crates<'c> {
    /// Every crate under `crates/` with a manifest, read.
    /// `outputs` reads the generator's outputs no module tree reaches too (`out/`).
    pub fn read(corpus: &'c Corpus, outputs: bool) -> Result<Crates<'c>, String> {
        let dirs: BTreeSet<String> = corpus
            .glob("crates/*/Cargo.toml")?
            .iter()
            .filter_map(|path| path.split('/').nth(1).map(str::to_string))
            .collect();
        let graph = TypeGraph::read(corpus, &dirs)?;
        let mut files = Vec::new();
        for (path, (krate, module)) in graph.files() {
            let Some(file) = corpus.file(path) else {
                continue;
            };
            let shapes = file.shapes().map_err(|e| e.to_string())?;
            let text = file.text().map_err(|e| e.to_string())?;
            files.push(FileRead {
                path: path.clone(),
                krate: krate.clone(),
                module: module.clone(),
                file,
                shapes,
                generated: is_generated(path, text),
            });
        }
        let reached: BTreeSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
        let mut outside = Vec::new();
        let out = if outputs {
            corpus.rust_sources("out")
        } else {
            Vec::new()
        };
        for file in out {
            if reached.contains(file.path()) {
                continue;
            }
            outside.push(FileRead {
                path: file.path().to_string(),
                krate: file.path().split('/').nth(1).unwrap_or("").to_string(),
                module: Vec::new(),
                file,
                shapes: file.shapes().map_err(|e| e.to_string())?,
                generated: true,
            });
        }
        let index = files
            .iter()
            .enumerate()
            .map(|(at, file)| (file.path.clone(), at))
            .collect();
        Ok(Crates {
            graph,
            files,
            outside,
            index,
        })
    }

    /// A type's size in the text, its attributes and doc comments included.
    pub fn bytes_of(&self, def: &Def) -> usize {
        let Some(file) = self.index.get(&def.file).map(|at| &self.files[*at]) else {
            return 0;
        };
        file.shapes
            .defs
            .iter()
            .find(|d| d.name == def.name && file.file.line_of(d.at).ok() == Some(def.line))
            .map_or(0, |d| d.end.saturating_sub(d.item_start))
    }

    /// Every file read: the module trees', then the generator's outputs outside them.
    pub fn every_file(&self) -> impl Iterator<Item = &FileRead<'c>> {
        self.files.iter().chain(self.outside.iter())
    }

    /// Whether the file at `path` is one a generator wrote.
    pub fn generated(&self, path: &str) -> bool {
        self.every_file()
            .find(|file| file.path == path)
            .is_some_and(|file| file.generated)
    }
}

/// Whether a generator wrote the file at `path` holding `text`: a file under `out/` (the
/// committed output of SCE's code generator), or one whose first eight lines say it is not to be
/// edited, the words every generator of this tree writes at the head of what it writes
/// (`GENERATED ... Do not edit`, `SCE-GENERATED -- DO NOT EDIT`).
pub fn is_generated(path: &str, text: &str) -> bool {
    path.starts_with("out/")
        || text
            .lines()
            .take(8)
            .any(|line| line.to_ascii_lowercase().contains("do not edit"))
}

/// A shape as the text would write it with each path cut to its last segment: what two crates
/// that name one type by different paths both write.
pub fn render(shape: &Shape) -> String {
    match shape {
        Shape::Path(segments) => match segments.last() {
            Some(last) if last.args.is_empty() => last.ident.clone(),
            Some(last) => format!(
                "{}<{}>",
                last.ident,
                last.args.iter().map(render).collect::<Vec<_>>().join(", ")
            ),
            None => String::new(),
        },
        Shape::Array(elem) => format!("[{}; _]", render(elem)),
        Shape::Slice(elem) => format!("[{}]", render(elem)),
        Shape::Ref { mutable, elem } => {
            format!("&{}{}", if *mutable { "mut " } else { "" }, render(elem))
        }
        Shape::Ptr(elem) => format!("*{}", render(elem)),
        Shape::Tuple(elems) => format!(
            "({})",
            elems.iter().map(render).collect::<Vec<_>>().join(", ")
        ),
        Shape::FnPtr => "fn".to_string(),
        Shape::Opaque => "_".to_string(),
    }
}

/// The census of `kind` over this repository, printed: its `--check` with the exit code, then
/// its section of the table. What an ignored test of each kind runs to write the census.
#[cfg(test)]
pub fn print_census<G: Gate + ?Sized>(gate: &G, kind: &dyn Kind) {
    let cx = Context::new(crate::gate::this_repository());
    let check = main(gate, kind, &cx, &["--check".to_string()]);
    println!("{}rc={}", check.stdout, check.code);
    eprint!("{}", check.stderr);
    let table = main(gate, kind, &cx, &["--table".to_string()]);
    println!("----- census section -----{}", table.stdout);
    let no_new = main(gate, kind, &cx, &["--no-new".to_string()]);
    println!(
        "----- --no-new -----\n{}{}rc={}",
        no_new.stdout, no_new.stderr, no_new.code
    );
}

const SHARED_CASES: usize = 5;

/// The shared machinery over fixtures: the census held both ways, a count that rises, a row
/// left over, and the words of a name.
fn shared_selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    let place = |path: &str| Place {
        path: path.to_string(),
        line: 1,
        name: "FaceUp".to_string(),
    };
    let item = Item::new(
        "FaceUp".to_string(),
        vec![place("crates/a/src/x.rs"), place("crates/b/src/y.rs")],
        "same name".to_string(),
    );
    let table: toml::Table = "[[k]]\nkey = \"FaceUp\"\ncount = 2\n"
        .parse()
        .expect("a TOML fixture");
    let rows = rows_of(&table, "k").unwrap_or_default();
    if no_new("t", std::slice::from_ref(&item), &rows).code != 0 {
        failures.push("an item its row counts fails --no-new".to_string());
    }
    let mut three = item.clone();
    three.places.push(place("crates/c/src/z.rs"));
    if no_new("t", &[three], &rows).code == 0 {
        failures.push("an item in more places than its row counts passes --no-new".to_string());
    }
    if no_new("t", &[], &rows).code == 0 {
        failures.push("a row no item matches passes --no-new".to_string());
    }
    if no_new("t", std::slice::from_ref(&item), &BTreeMap::new()).code == 0 {
        failures.push("an item the census does not list passes --no-new".to_string());
    }
    if check("t", std::slice::from_ref(&item), &BTreeMap::new()).code != 1
        || check("t", &[], &BTreeMap::new()).code != 0
    {
        failures.push("--check is not red exactly while an item is left".to_string());
    }
    for (name, want) in [
        ("FaceUp", vec!["FACE", "UP"]),
        ("MAX_KEYEXPR_BYTES", vec!["MAX", "KEYEXPR", "BYTES"]),
        ("z_owned_closure_t", vec!["Z", "OWNED", "CLOSURE", "T"]),
        ("HTTPServer2Go", vec!["HTTPSERVER2", "GO"]),
    ] {
        if words(name) != want {
            failures.push(format!("words({name}) is {:?}", words(name)));
        }
    }
    failures
}
