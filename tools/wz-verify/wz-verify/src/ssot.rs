// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the gates of the single-source census share: the item a kind finds (one fact stated in
//! more than one place), the committed census `deploy/ssot_census.toml` they are held to, and the
//! five ways each is run.
//!
//! - `--check` prints every item of the kind, one line each with its places, the place the
//!   kind's rule names as the one source and the size-step register rows that name it, and exits
//!   1 while any item no row allows is left: an item is red until one place states its fact.
//! - `--no-new` holds the computed items to the kind's section of the census: an item the census
//!   does not list and one stated in more places than its row counts each fail. An item stated in
//!   fewer places passes, and a row no item matches is named and fails nothing, so a step that
//!   removes a copy, or the last one, lands without touching the file; the next change of the
//!   file takes the row out. Lines, the named source and the register are for the reader and not
//!   held: an edit elsewhere in a file moves them.
//! - `--fold <entity>` exits 1 while an item a row names as removed by that entity's fold is
//!   left: the fold is done when none is.
//! - `--table` prints the kind's section of the census as the tree computes it, to replace the
//!   one committed.
//! - `--selftest` drives the kind's rule over fixtures in both directions.
//!
//! The places of the red items and of the allowed ones, the bytes of the red copies and what
//! `--no-new` refuses are counts ([`counts`]). A landing is held to what main's tree states and not
//! to main's rows: it brings no place main does not have, though it takes another away and though a
//! row main left behind names the item, but for an item whose `allow` it writes; and it raises the
//! bytes past main's sum by none. The census states no number of them.
//!
//! Every kind reads the crates of the workspace outside a test build (the module tree
//! [`wz_corpus::type_graph`] reads) and outside the test layer of `deploy/crate_layers.toml`, so a
//! fact a test or a test's support restates, as an oracle must, is no item.
//!
//! A row of the census may carry `allow`, why its places are two facts and not one copy, read
//! from them: the item is no longer red and is not counted; an `allow` with no reason is
//! refused. `linked`, `images` and `folds` are readings carried by key from the committed row:
//! the function bytes of the places in each shipped image, the images that link a file of them,
//! and the entities whose fold removes the item (`--fold <entity>` is red while one is left).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::shapes::{Shape, Shapes};
use wz_corpus::type_graph::{Def, TypeGraph};
use wz_corpus::{Corpus, SourceFile};

use crate::gate::{prog, Context, Gate, Reads, Report, Tallies, Tally, NO_BASE};

/// The census every kind is held to, from the root.
pub const TABLE: &str = "deploy/ssot_census.toml";

/// The size-step register whose rows an item names.
pub const REGISTER: &str = "deploy/size-steps/register";

/// What the counts of a kind that reads the crates alone read: no register, whose rows a count
/// does not name.
pub const COUNT_READS: Reads = Reads {
    graph: false,
    paths: &["crates", "deploy/crate_layers.toml", TABLE],
    env: &[],
    outside: &[],
};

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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub count: usize,
    /// Why the places are two facts and not one copy, read from them: the item is not red.
    pub allow: Option<String>,
    /// The function bytes the item's places hold in each measured image the census header
    /// names, as a reading carried from the committed row.
    pub linked: Vec<(String, i64)>,
    /// The measured images whose sources include a file of the item's places.
    pub images: Vec<String>,
    /// The entities whose fold removes the item: `--fold <entity>` is red while it remains.
    pub folds: Vec<String>,
}

/// A kind's section of the census.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Census {
    pub rows: BTreeMap<String, Row>,
    /// The file states a number of the red items, which two landings meet in. A run finds it and a
    /// count does not: main's tip is counted as it stands.
    totals: bool,
}

impl Census {
    fn allowed(&self, key: &str) -> bool {
        self.rows.get(key).is_some_and(|row| row.allow.is_some())
    }

    /// The red items of `items`: those no row allows.
    fn red<'i>(&self, items: &'i [Item]) -> Vec<&'i Item> {
        let red = items.iter().filter(|item| !self.allowed(&item.key));
        red.collect()
    }

    /// How many items are red, and the bytes of their copies.
    fn red_totals(&self, items: &[Item]) -> (usize, usize) {
        let red = self.red(items);
        (red.len(), red.iter().map(|item| item.bytes).sum())
    }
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
        Arg::value(&["--fold"], "fold").metavar("ENTITY"),
        Arg::flag(&["--selftest"], "selftest"),
    ],
    groups: &[],
    epilog: None,
    add_help: true,
    raw_description: false,
};

/// The items of `kind` in `corpus`, each of its own key.
fn items_of(kind: &dyn Kind, corpus: &Corpus) -> Result<Vec<Item>, String> {
    let items = kind
        .items(corpus)
        .map_err(|e| format!("cannot grade: {e}"))?;
    let mut keys = BTreeSet::new();
    match items.iter().find(|item| !keys.insert(item.key.as_str())) {
        Some(twice) => Err(format!(
            "the reader gave two items the key `{}`: one fact is one item",
            twice.key
        )),
        None => Ok(items),
    }
}

/// The items stated in more places than their rows count, each with how many and with its row, which
/// an item the census does not list has not.
fn past_rows<'i>(items: &'i [Item], census: &'i Census) -> Vec<(&'i Item, Option<&'i Row>, usize)> {
    let of = items.iter().filter_map(|item| {
        let row = census.rows.get(&item.key);
        let more = item
            .places
            .len()
            .saturating_sub(row.map_or(0, |row| row.count));
        (more > 0).then_some((item, row, more))
    });
    of.collect()
}

/// The keys of the rows no item matches, which are read by nobody: they fail no check, and
/// [`counts`] lets no item in by one.
fn rows_of_none<'c>(items: &[Item], census: &'c Census) -> Vec<&'c str> {
    let computed: BTreeSet<&str> = items.iter().map(|item| item.key.as_str()).collect();
    let keys = census.rows.keys().map(String::as_str);
    keys.filter(|key| !computed.contains(key)).collect()
}

/// What a landing does not raise of `kind`: the places of its items, the bytes of the red copies,
/// and what `--no-new` refuses, so a landing that would turn it red is told before it lands.
pub fn counts(kind: &dyn Kind, tree: &Corpus) -> Result<Tallies, String> {
    let items = items_of(kind, tree)?;
    Ok(tallies(&items, &census(tree, kind.section())?))
}

fn tallies(items: &[Item], census: &Census) -> Tallies {
    let red = census.red(items);
    let once = format!(
        "state the fact in one place and read it from there; where its places are two facts, \
         the item's row in {TABLE} says why as its `allow`"
    );
    let of_red = |count: fn(&Item) -> usize, summed: bool| Tally {
        held: red
            .iter()
            .map(|item| (item.key.clone(), count(item)))
            .filter(|(_, n)| *n > 0)
            .collect(),
        repair: once.clone(),
        summed,
        ..Tally::default()
    };
    let allows = items.iter().filter_map(|item| {
        let why = census.rows.get(&item.key)?.allow.as_ref()?;
        Some((item, why))
    });
    let allowed = Tally {
        held: allows
            .clone()
            .map(|(item, _)| (item.key.clone(), item.places.len()))
            .collect(),
        repair: format!(
            "state the fact in one place and read it from there; where these places are two facts, \
             write why in the `allow` of the item's row in {TABLE}: what it says already was \
             written of the places main has, or had"
        ),
        answers: allows
            .map(|(item, why)| (item.key.clone(), why.clone()))
            .collect(),
        ..Tally::default()
    };
    let past = Tally {
        held: past_rows(items, census)
            .into_iter()
            .map(|(item, _, more)| (item.key.clone(), more))
            .collect(),
        repair: once.clone(),
        ..Tally::default()
    };
    Tallies::from([
        (
            "places of red items".to_string(),
            of_red(|item| item.places.len(), false),
        ),
        ("places of allowed items".to_string(), allowed),
        (
            "bytes of copies".to_string(),
            of_red(|item| item.bytes, true),
        ),
        ("places past the rows".to_string(), past),
    ])
}

/// The `main` of a kind's gate: `--selftest`, `--table`, `--no-new`, `--fold` or `--check`,
/// the first of them given, and the usage error when none is.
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
    } else if let Some(entity) = args.value("fold") {
        Mode::Fold(entity.to_string())
    } else if args.flag("check") {
        Mode::Check
    } else {
        return CLI
            .error(
                prog,
                "state --check, --no-new, --fold, --table or --selftest",
            )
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
    let items = match items_of(kind, corpus) {
        Ok(items) => items,
        Err(e) => return Report::refused(format!("{}: FAIL -- {e}", kind.label())),
    };
    let census = census(corpus, kind.section());
    match (mode, census) {
        (Mode::Table, census) => Report {
            stdout: table(
                kind.section(),
                &items,
                &register_rows(corpus),
                &census.unwrap_or_default(),
            ),
            ..Report::default()
        },
        (_, Err(e)) => Report::refused(format!("{}: FAIL -- {e}", kind.label())),
        (Mode::Check, Ok(census)) => check(kind.label(), &items, &register_rows(corpus), &census),
        (Mode::NoNew, Ok(census)) => no_new(kind.label(), &items, &census),
        (Mode::Fold(entity), Ok(census)) => fold(kind.label(), &entity, &items, &census),
    }
}

enum Mode {
    Check,
    NoNew,
    Table,
    Fold(String),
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

/// Every item, one line each; exit 1 while any no row allows is left.
pub fn check(
    label: &str,
    items: &[Item],
    register: &BTreeMap<String, String>,
    census: &Census,
) -> Report {
    let mut report = Report::default();
    let (red, bytes) = census.red_totals(items);
    if red == 0 {
        report.out(format!(
            "{label}: OK -- no fact of this kind is stated in more than one place but the {} the \
             census allows",
            items.len()
        ));
    } else {
        report.code = 1;
        report.out(format!(
            "{label}: FAIL -- {red} fact(s) stated in more than one place, {bytes} byte(s) of copies"
        ));
    }
    for item in items {
        if let Some(why) = census
            .rows
            .get(&item.key)
            .and_then(|row| row.allow.as_deref())
        {
            report.out(format!("  ALLOW {}: {why}", item.key));
            continue;
        }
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

/// The items held to the census rows: exit 1 on one the rows do not count. A row no item matches is
/// named, whatever the verdict.
pub fn no_new(label: &str, items: &[Item], census: &Census) -> Report {
    let rows = &census.rows;
    let mut findings = Vec::new();
    for (item, row, _) in past_rows(items, census) {
        let (key, places) = (&item.key, item.places.len());
        findings.push(match row {
            None => format!(
                "{key}: stated in {places} places ({}) and not in {TABLE}: a new copy, or a row \
                 to add",
                item.places
                    .iter()
                    .map(Place::at)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Some(row) => format!(
                "{key}: stated in {places} places, the census counts {}: a copy was added",
                row.count
            ),
        });
    }
    let left = rows_of_none(items, census).into_iter().map(|key| {
        format!(
            "  row left behind: {key}: one place states it now; the next change of {TABLE} takes \
             the row out"
        )
    });
    if census.totals {
        findings.push(format!(
            "[totals] of {TABLE} states a number two landings meet in: a landing is held to main's \
             (scripts/lib/held_counts.py), so the table goes"
        ));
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
        let (red, bytes) = census.red_totals(items);
        report.out(format!(
            "{label}: OK -- the {} item(s) of the tree have rows in {TABLE}, {red} red with \
             {bytes} byte(s) of copies ({NO_BASE}); {fewer} in fewer places than counted",
            items.len()
        ));
    } else {
        report.code = 1;
        report.out(format!(
            "{label}: FAIL -- the tree states what {TABLE} does not"
        ));
        for line in findings {
            report.out(format!("  - {line}"));
        }
    }
    for line in left {
        report.out(line);
    }
    report
}

/// The items the fold of `entity` removes that the tree still states: exit 1 while any is.
pub fn fold(label: &str, entity: &str, items: &[Item], census: &Census) -> Report {
    let named: BTreeSet<&str> = census
        .rows
        .values()
        .filter(|row| row.folds.iter().any(|f| f == entity))
        .map(|row| row.key.as_str())
        .collect();
    let left: Vec<&Item> = items
        .iter()
        .filter(|item| named.contains(item.key.as_str()))
        .collect();
    let mut report = Report::default();
    if left.is_empty() {
        report.out(format!(
            "{label}: OK -- no item the fold of {entity} removes is left ({} row(s) name it)",
            named.len()
        ));
        return report;
    }
    report.code = 1;
    report.out(format!(
        "{label}: FAIL -- {} item(s) the fold of {entity} removes are left",
        left.len()
    ));
    for item in left {
        let places: Vec<String> = item.places.iter().map(Place::at).collect();
        report.out(format!("  LEFT {}: {}", item.key, places.join(", ")));
    }
    report
}

/// The kind's section of the census.
pub fn census(corpus: &Corpus, section: &str) -> Result<Census, String> {
    let table = corpus
        .toml(TABLE)
        .map_err(|e| format!("{TABLE}: {e}"))?
        .ok_or_else(|| format!("{TABLE} is missing"))?;
    census_of(table, section)
}

fn strings(row: &toml::Value, field: &str, at: &str) -> Result<Vec<String>, String> {
    match row.get(field) {
        None => Ok(Vec::new()),
        Some(value) => value
            .as_array()
            .and_then(|list| {
                list.iter()
                    .map(|v| v.as_str().map(str::to_string))
                    .collect::<Option<Vec<_>>>()
            })
            .ok_or_else(|| format!("{TABLE}: {at}: `{field}` is no list of strings")),
    }
}

/// The section `section` of a read census.
pub fn census_of(table: &toml::Table, section: &str) -> Result<Census, String> {
    let mut census = Census {
        totals: table.contains_key("totals"),
        ..Census::default()
    };
    let Some(value) = table.get(section) else {
        return Ok(census);
    };
    let rows = value
        .as_array()
        .ok_or_else(|| format!("{TABLE}: `{section}` is no array of tables"))?;
    for (index, row) in rows.iter().enumerate() {
        let key = row
            .get("key")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("{TABLE}: {section}[{index}] has no string `key`"))?;
        let at = format!("{section} `{key}`");
        let count = row
            .get("count")
            .and_then(toml::Value::as_integer)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n >= 2)
            .ok_or_else(|| format!("{TABLE}: {at} has no `count` of 2 or more"))?;
        let allow = match row.get("allow") {
            None => None,
            Some(value) => Some(
                value
                    .as_str()
                    .map(str::trim)
                    .filter(|why| !why.is_empty())
                    .ok_or_else(|| {
                        format!("{TABLE}: {at}: an `allow` states why, in words, or is absent")
                    })?
                    .to_string(),
            ),
        };
        let linked = match row.get("linked") {
            None => Vec::new(),
            Some(value) => value
                .as_table()
                .and_then(|cells| {
                    cells
                        .iter()
                        .map(|(image, n)| n.as_integer().map(|n| (image.clone(), n)))
                        .collect::<Option<Vec<_>>>()
                })
                .ok_or_else(|| format!("{TABLE}: {at}: `linked` is no table of byte counts"))?,
        };
        let row = Row {
            key: key.to_string(),
            count,
            allow,
            linked,
            images: strings(row, "images", &at)?,
            folds: strings(row, "folds", &at)?,
        };
        if census.rows.insert(key.to_string(), row).is_some() {
            return Err(format!("{TABLE}: {section} lists `{key}` twice"));
        }
    }
    Ok(census)
}

fn quoted_list(list: &[String]) -> String {
    list.iter()
        .map(|s| quoted(s))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The kind's section of the census as the tree computes it: its rows, the most linked
/// bytes first, each carrying from its committed row what that read of the shipped
/// images, the folds that remove it and its `allow`.
pub fn table(
    section: &str,
    items: &[Item],
    register: &BTreeMap<String, String>,
    census: &Census,
) -> String {
    let mut out = String::new();
    let linked = |item: &Item| -> i64 {
        census
            .rows
            .get(&item.key)
            .map_or(0, |row| row.linked.iter().map(|(_, n)| *n).sum())
    };
    let mut ordered: Vec<&Item> = items.iter().collect();
    ordered.sort_by(|a, b| linked(b).cmp(&linked(a)).then_with(|| a.key.cmp(&b.key)));
    for item in ordered {
        let row = census.rows.get(&item.key).cloned().unwrap_or_default();
        out.push_str(&format!("\n[[{section}]]\n"));
        out.push_str(&format!("key = {}\n", quoted(&item.key)));
        out.push_str(&format!("count = {}\n", item.places.len()));
        out.push_str(&format!("bytes = {}\n", item.bytes));
        if !row.linked.is_empty() {
            let cells: Vec<String> = row
                .linked
                .iter()
                .map(|(image, n)| format!("{image} = {n}"))
                .collect();
            out.push_str(&format!("linked = {{ {} }}\n", cells.join(", ")));
            out.push_str(&format!("images = [{}]\n", quoted_list(&row.images)));
        }
        if !row.folds.is_empty() {
            out.push_str(&format!("folds = [{}]\n", quoted_list(&row.folds)));
        }
        if let Some(why) = &row.allow {
            out.push_str(&format!("allow = {}\n", quoted(why)));
        }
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
        out.push_str(&format!("register = [{}]\n", quoted_list(&rows)));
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

/// The layer of `deploy/crate_layers.toml` whose crates are tests and their support: what they
/// state again is an oracle's restatement, as a test's is, and no item.
const TEST_LAYER: &str = "test";

/// The members of the layer `name` of `deploy/crate_layers.toml`.
fn layer_members(corpus: &Corpus, name: &str) -> BTreeSet<String> {
    let Ok(Some(table)) = corpus.toml("deploy/crate_layers.toml") else {
        return BTreeSet::new();
    };
    table
        .get("layer")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|layer| layer.get("name").and_then(toml::Value::as_str) == Some(name))
        .flat_map(|layer| {
            layer
                .get("members")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
                .map(str::to_string)
        })
        .collect()
}

/// The crates of the workspace as every kind reads them, but those of the test layer: the type
/// graph of all of them, and each file their module trees reach outside a test build with what
/// it holds.
pub struct Crates<'c> {
    pub graph: Arc<TypeGraph>,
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
        let tests = layer_members(corpus, TEST_LAYER);
        let dirs: BTreeSet<String> = corpus
            .glob("crates/*/Cargo.toml")?
            .iter()
            .filter_map(|path| path.split('/').nth(1).map(str::to_string))
            .filter(|dir| !tests.contains(dir))
            .collect();
        let graph = corpus.type_graph(&dirs)?;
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

/// The census a table of `item` carrying `census`'s row reads back as.
fn table_text_census(item: &Item, census: &Census) -> Census {
    let text = table("k", std::slice::from_ref(item), &BTreeMap::new(), census);
    match text.parse::<toml::Table>() {
        Ok(table) => census_of(&table, "k").unwrap_or_default(),
        Err(_) => Census::default(),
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

const SHARED_CASES: usize = 15;

/// The shared machinery over fixtures: the items held to the rows, a count that rises, a row
/// left behind, what is counted, an allow, a fold, a table read back, and the words of a name.
fn shared_selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    let place = |path: &str| Place {
        path: path.to_string(),
        line: 1,
        name: "FaceUp".to_string(),
    };
    let mut item = Item::new(
        "FaceUp".to_string(),
        vec![place("crates/a/src/x.rs"), place("crates/b/src/y.rs")],
        "same name".to_string(),
    );
    item.bytes = 7;
    let read = |text: &str| -> Census {
        let table: toml::Table = text.parse().expect("a TOML fixture");
        census_of(&table, "k").unwrap_or_default()
    };
    let held = read("[[k]]\nkey = \"FaceUp\"\ncount = 2\n");
    if no_new("t", std::slice::from_ref(&item), &held).code != 0 {
        failures.push("an item its row counts fails --no-new".to_string());
    }
    let mut three = item.clone();
    three.places.push(place("crates/c/src/z.rs"));
    if no_new("t", std::slice::from_ref(&three), &held).code == 0 {
        failures.push("an item in more places than its row counts passes --no-new".to_string());
    }
    let left = no_new("t", &[], &held);
    if left.code != 0 || !left.stdout.contains("row left behind: FaceUp") {
        failures.push("a row no item matches fails --no-new, or is not named".to_string());
    }
    if no_new("t", std::slice::from_ref(&item), &Census::default()).code == 0 {
        failures.push("an item the census does not list passes --no-new".to_string());
    }
    let counted = |census: &Census| -> Vec<(String, usize)> {
        let of = tallies(std::slice::from_ref(&item), census).into_iter();
        of.map(|(name, tally)| (name, tally.held.values().sum()))
            .collect()
    };
    let is = |bytes: usize, red: usize, allowed: usize| {
        vec![
            ("bytes of copies".to_string(), bytes),
            ("places of allowed items".to_string(), allowed),
            ("places of red items".to_string(), red),
            ("places past the rows".to_string(), 0),
        ]
    };
    if counted(&held) != is(7, 2, 0) {
        failures.push(format!("a red item is counted as {:?}", counted(&held)));
    }
    // What --no-new refuses and what is counted are one list, so a landing is told what would fail.
    let unlisted = tallies(&[three.clone()], &Census::default());
    let grown = tallies(&[three], &held);
    let of = |of: &Tallies, count: &str| of[count].held.get("FaceUp").copied();
    if of(&unlisted, "places past the rows") != Some(3)
        || of(&grown, "places past the rows") != Some(1)
    {
        failures.push("a difference --no-new refuses is not counted".to_string());
    }
    if unlisted["places of red items"].summed || !unlisted["bytes of copies"].summed {
        failures.push("a red item may take the place of another".to_string());
    }
    let stated = read("[totals.k]\nitems = 1\n[[k]]\nkey = \"FaceUp\"\ncount = 2\n");
    if no_new("t", std::slice::from_ref(&item), &stated).code == 0 {
        failures
            .push("a census that states the number of its red items passes --no-new".to_string());
    }
    if counted(&stated) != is(7, 2, 0) {
        failures.push("a tree whose census states a number is not counted".to_string());
    }
    if check("t", std::slice::from_ref(&item), &BTreeMap::new(), &held).code != 1
        || check("t", &[], &BTreeMap::new(), &held).code != 0
    {
        failures.push("--check is not red exactly while an item is left".to_string());
    }
    let allowed = read(
        "[[k]]\nkey = \"FaceUp\"\ncount = 2\n\
         allow = \"two concepts\"\nfolds = [\"decl\"]\nlinked = { api = 3, client = 0 }\n\
         images = [\"api\"]\n",
    );
    if check("t", std::slice::from_ref(&item), &BTreeMap::new(), &allowed).code != 0
        || no_new("t", std::slice::from_ref(&item), &allowed).code != 0
        || counted(&allowed) != is(0, 0, 2)
    {
        failures.push("an allowed item is still red, or its places are not counted".to_string());
    }
    // Where main left the row of an item that went, one that comes back is told from it by this.
    let answers = |items: &[Item], census: &Census| {
        let tally = tallies(items, census).remove("places of allowed items");
        tally.map(|tally| (tally.held.len(), tally.answers))
    };
    let why = BTreeMap::from([("FaceUp".to_string(), "two concepts".to_string())]);
    if answers(std::slice::from_ref(&item), &allowed) != Some((1, why))
        || answers(&[], &allowed) != Some((0, BTreeMap::new()))
    {
        failures.push("an allow answers for no item, or for one that went".to_string());
    }
    let table: toml::Table = "[[k]]\nkey = \"FaceUp\"\ncount = 2\nallow = \" \"\n"
        .parse()
        .expect("a TOML fixture");
    if census_of(&table, "k").is_ok() {
        failures.push("an allow that states no reason is read".to_string());
    }
    if fold("t", "decl", std::slice::from_ref(&item), &allowed).code != 1
        || fold("t", "decl", &[], &allowed).code != 0
        || fold("t", "query", std::slice::from_ref(&item), &allowed).code != 0
    {
        failures
            .push("--fold is not red exactly while an item its fold removes is left".to_string());
    }
    let written = table_text_census(&item, &allowed);
    if written != allowed {
        failures.push(format!(
            "a table read back is not the census it came from: {written:?}"
        ));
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
