// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `build-script-rerun-gate`: every way through a build script tells cargo what it reads.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! build_script_rerun_gate`. It has no script: it was written here.
//!
//! # Why
//!
//! A run of a build script that prints no `cargo:rerun-if-changed` and no
//! `cargo:rerun-if-env-changed` is taken by cargo to have read every file of its package: cargo
//! looks at each of them at every build and runs the script again for a change of any. A build
//! whose result is kept by the files it opened is then kept by the whole package, so an edit of a
//! test or of a note builds the crate, and all that depends on it, again.
//!
//! # The rule
//!
//! The build script of each package of the tree (the file its manifest's `build` names, or
//! `build.rs` beside the manifest) prints one of the two on every way through its `main`: in a
//! `print!` or a `println!` of its own, or in a function `main` calls that prints one on every way
//! through itself, of the script's own file or of a crate of the tree called by its path
//! (`wz_cdylib_build::emit_soname(..)`). A way on which only one arm of an `if` or a `match` prints is
//! a way that may print none; so is a loop, but one over a written list that is not empty, and a
//! closure. A way that ends in a panic is none: the build fails.
//!
//! A package under `third-party/` is not read: its script is its upstream's text.

use std::collections::{BTreeMap, BTreeSet};

use syn::visit::{self, Visit};
use wz_corpus::Corpus;

use crate::gate::{Context, Found, Gate, Moved, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5): any
/// manifest of the tree, and the crates the build scripts call.
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads: its fixtures are texts in memory.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// What each line of the gate starts with.
const NAME: &str = "build-script-rerun-gate";
/// Where the packages whose text is their upstream's are.
const VENDORED: &str = "third-party/";
/// The name of a package's manifest.
const MANIFEST: &str = "Cargo.toml";
/// What the lines that tell cargo what a script read start with.
const DIRECTIVES: [&str; 2] = ["cargo:rerun-if-", "cargo::rerun-if-"];

/// What is known where a piece of code ends, the worst last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Way {
    /// A directive was printed on every way here, or the build has failed.
    Told,
    /// The code goes on, and none is known to be printed.
    Open,
    /// A way leaves the loop the code is in with none printed.
    Skips,
    /// A way leaves the function with none printed.
    Leaves,
}

/// The first of the pieces run one after another that does not go on untold.
fn sequence(ways: impl IntoIterator<Item = Way>) -> Way {
    ways.into_iter()
        .find(|way| *way != Way::Open)
        .unwrap_or(Way::Open)
}

/// The functions of some sources by name: a name several hold stands for each of them.
#[derive(Default)]
struct Functions(BTreeMap<String, Vec<syn::Block>>);

impl Functions {
    fn read(&mut self, text: &str) -> Result<(), String> {
        let file = syn::parse_file(text)
            .map_err(|err| format!("line {}: {err}", err.span().start().line))?;
        self.visit_file(&file);
        Ok(())
    }
}

/// Whether an item is in a test build alone.
fn is_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<syn::Path>()
                .is_ok_and(|path| path.is_ident("test"))
    })
}

impl<'ast> Visit<'ast> for Functions {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if !is_test(&node.attrs) {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        if !is_test(&node.attrs) {
            let name = node.sig.ident.to_string();
            self.0.entry(name).or_default().push((*node.block).clone());
        }
    }

    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        let name = node.sig.ident.to_string();
        self.0.entry(name).or_default().push(node.block.clone());
    }
}

/// The crates of the tree the build scripts can call, each read at its first call.
struct Crates<'a> {
    corpus: &'a Corpus,
    /// The directory of each package by the name its library is called by.
    dirs: BTreeMap<String, String>,
    read: BTreeMap<String, Functions>,
    /// The sources that do not parse.
    unread: Vec<String>,
}

impl Crates<'_> {
    /// Reads the sources of the crate called `name`, and says whether the tree has one.
    fn open(&mut self, name: &str) -> bool {
        let Some(dir) = self.dirs.get(name) else {
            return false;
        };
        if self.read.contains_key(name) {
            return true;
        }
        let mut functions = Functions::default();
        let src = format!("{dir}/src/");
        for path in self.corpus.entries().keys() {
            if !(path.starts_with(&src) && path.ends_with(".rs")) {
                continue;
            }
            let read = match self.corpus.text(path) {
                Ok(Some(text)) => functions.read(text),
                Ok(None) => Ok(()),
                Err(err) => Err(err.to_string()),
            };
            if let Err(why) = read {
                self.unread.push(format!("{path}: {why}"));
            }
        }
        self.read.insert(name.to_string(), functions);
        true
    }
}

/// The reading of one build script: its own functions, and the crates it calls.
struct Reading<'a, 'c> {
    own: Functions,
    crates: &'a mut Crates<'c>,
    /// The functions being read, by the crate (none for the script) and the name, so that one that
    /// calls itself ends.
    within: Vec<(Option<String>, String)>,
}

impl Reading<'_, '_> {
    /// The way a call of `name` goes, a function of the crate `krate` or of the script.
    fn function(&mut self, krate: Option<&str>, name: &str) -> Way {
        let key = (krate.map(str::to_string), name.to_string());
        if self.within.contains(&key) {
            return Way::Open;
        }
        let functions = match krate {
            None => &self.own,
            Some(krate) => &self.crates.read[krate],
        };
        let Some(blocks) = functions.0.get(name).cloned() else {
            return Way::Open;
        };
        self.within.push(key);
        let worst = blocks.iter().map(|b| self.block(b, krate)).max();
        self.within.pop();
        // A function that returns untold gives its caller nothing, and its caller goes on.
        match worst {
            Some(Way::Told) => Way::Told,
            _ => Way::Open,
        }
    }

    fn block(&mut self, block: &syn::Block, krate: Option<&str>) -> Way {
        for stmt in &block.stmts {
            let way = match stmt {
                syn::Stmt::Local(local) => local.init.as_ref().map_or(Way::Open, |init| {
                    let first = self.expr(&init.expr, krate);
                    let otherwise = init.diverge.as_ref().map_or(Way::Open, |(_, other)| {
                        // The way on is the one where the pattern held.
                        self.expr(other, krate).max(Way::Open)
                    });
                    sequence([first, otherwise])
                }),
                syn::Stmt::Expr(expr, _) => self.expr(expr, krate),
                syn::Stmt::Macro(stmt) => macro_way(&stmt.mac),
                syn::Stmt::Item(_) => Way::Open,
            };
            if way != Way::Open {
                return way;
            }
        }
        Way::Open
    }

    /// The body of a loop, run at least once where `once`.
    fn looped(&mut self, body: &syn::Block, once: bool, krate: Option<&str>) -> Way {
        match self.block(body, krate) {
            Way::Leaves => Way::Leaves,
            Way::Told if once => Way::Told,
            _ => Way::Open,
        }
    }

    fn all<'e>(
        &mut self,
        exprs: impl IntoIterator<Item = &'e syn::Expr>,
        krate: Option<&str>,
    ) -> Way {
        for expr in exprs {
            let way = self.expr(expr, krate);
            if way != Way::Open {
                return way;
            }
        }
        Way::Open
    }

    fn expr(&mut self, expr: &syn::Expr, krate: Option<&str>) -> Way {
        use syn::Expr;
        match expr {
            Expr::Macro(node) => macro_way(&node.mac),
            Expr::Call(node) => {
                let args = self.all(&node.args, krate);
                let Expr::Path(callee) = &*node.func else {
                    return args;
                };
                sequence([args, self.call(&callee.path, krate)])
            }
            Expr::MethodCall(node) => {
                let receiver = self.expr(&node.receiver, krate);
                sequence([receiver, self.all(&node.args, krate)])
            }
            Expr::Return(node) => {
                let value = node.expr.iter().map(|value| &**value);
                sequence([self.all(value, krate), Way::Leaves])
            }
            Expr::Break(_) | Expr::Continue(_) => Way::Skips,
            Expr::If(node) => {
                let cond = self.expr(&node.cond, krate);
                let then = self.block(&node.then_branch, krate);
                let other = node
                    .else_branch
                    .as_ref()
                    .map_or(Way::Open, |(_, other)| self.expr(other, krate));
                sequence([cond, then.max(other)])
            }
            Expr::Match(node) => {
                let on = self.expr(&node.expr, krate);
                let arms = node
                    .arms
                    .iter()
                    .map(|arm| {
                        let guard = arm.guard.iter().map(|(_, guard)| &**guard);
                        sequence([self.all(guard, krate), self.expr(&arm.body, krate)])
                    })
                    .max()
                    .unwrap_or(Way::Open);
                sequence([on, arms])
            }
            Expr::Block(node) => self.block(&node.block, krate),
            Expr::Unsafe(node) => self.block(&node.block, krate),
            Expr::Loop(node) => self.looped(&node.body, true, krate),
            Expr::While(node) => {
                let cond = self.expr(&node.cond, krate);
                sequence([cond, self.looped(&node.body, false, krate)])
            }
            Expr::ForLoop(node) => {
                let over = self.expr(&node.expr, krate);
                let once = matches!(&*node.expr, Expr::Array(list) if !list.elems.is_empty());
                sequence([over, self.looped(&node.body, once, krate)])
            }
            Expr::Binary(node) => {
                let left = self.expr(&node.left, krate);
                let right = self.expr(&node.right, krate);
                match node.op {
                    // The right side is run on one way alone.
                    syn::BinOp::And(_) | syn::BinOp::Or(_) => {
                        sequence([left, right.max(Way::Open)])
                    }
                    _ => sequence([left, right]),
                }
            }
            Expr::Assign(node) => {
                let right = self.expr(&node.right, krate);
                sequence([right, self.expr(&node.left, krate)])
            }
            Expr::Let(node) => self.expr(&node.expr, krate),
            Expr::Unary(node) => self.expr(&node.expr, krate),
            Expr::Reference(node) => self.expr(&node.expr, krate),
            Expr::Paren(node) => self.expr(&node.expr, krate),
            Expr::Group(node) => self.expr(&node.expr, krate),
            Expr::Cast(node) => self.expr(&node.expr, krate),
            Expr::Field(node) => self.expr(&node.base, krate),
            Expr::Index(node) => {
                let base = self.expr(&node.expr, krate);
                sequence([base, self.expr(&node.index, krate)])
            }
            // An error `main` returns fails the build.
            Expr::Try(node) => self.expr(&node.expr, krate),
            Expr::Tuple(node) => self.all(&node.elems, krate),
            Expr::Array(node) => self.all(&node.elems, krate),
            Expr::Struct(node) => self.all(node.fields.iter().map(|field| &field.expr), krate),
            _ => Way::Open,
        }
    }

    /// The way a call of the function at `path` goes, written in the crate `krate` or in the script.
    fn call(&mut self, path: &syn::Path, krate: Option<&str>) -> Way {
        let names: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        let Some((name, before)) = names.split_last() else {
            return Way::Open;
        };
        match before.first() {
            Some(first) if self.crates.open(first) => self.function(Some(first), name),
            _ => self.function(krate, name),
        }
    }
}

/// The way a macro goes: one that prints a directive, one that ends the build, or neither.
fn macro_way(mac: &syn::Macro) -> Way {
    let name = mac.path.segments.last().map(|s| s.ident.to_string());
    match name.as_deref() {
        Some("println" | "print") => {
            let first = mac.tokens.clone().into_iter().next();
            let text = first.and_then(|token| syn::parse2::<syn::LitStr>(token.into()).ok());
            match text {
                Some(text) if DIRECTIVES.iter().any(|d| text.value().starts_with(d)) => Way::Told,
                _ => Way::Open,
            }
        }
        Some("panic" | "unreachable" | "todo" | "unimplemented") => Way::Told,
        _ => Way::Open,
    }
}

/// The packages of the tree: each one's directory, the name its library is called by, and its
/// build script where it has one. A manifest that does not parse is told in `unread`.
fn packages(corpus: &Corpus, unread: &mut Vec<String>) -> Vec<(String, String, Option<String>)> {
    let mut out = Vec::new();
    for path in corpus.entries().keys() {
        let Some(dir) = path
            .strip_suffix(MANIFEST)
            .filter(|dir| dir.is_empty() || dir.ends_with('/'))
        else {
            continue;
        };
        if path.starts_with(VENDORED) {
            continue;
        }
        let table = match corpus.text(path) {
            Ok(Some(text)) => text.parse::<toml::Table>().map_err(|err| err.to_string()),
            Ok(None) => continue,
            Err(err) => Err(err.to_string()),
        };
        let table = match table {
            Ok(table) => table,
            Err(why) => {
                unread.push(format!("{path}: {}", why.trim_end()));
                continue;
            }
        };
        let Some(package) = table.get("package").and_then(toml::Value::as_table) else {
            continue;
        };
        let named = |table: &toml::Table| {
            table
                .get("name")
                .and_then(toml::Value::as_str)
                .map(str::to_string)
        };
        let lib = table.get("lib").and_then(toml::Value::as_table);
        let Some(name) = lib.and_then(named).or_else(|| named(package)) else {
            continue;
        };
        let script = match package.get("build") {
            Some(toml::Value::String(file)) => Some(format!("{dir}{file}")),
            Some(toml::Value::Boolean(false)) => None,
            _ => Some(format!("{dir}build.rs")).filter(|file| corpus.entries().contains_key(file)),
        };
        let dir = dir.trim_end_matches('/').to_string();
        out.push((dir, name.replace('-', "_"), script));
    }
    out
}

/// What the build scripts of a tree say.
struct Judged {
    scripts: usize,
    /// The sources and manifests that cannot be read.
    unread: Vec<String>,
    findings: Vec<String>,
}

/// The build scripts of `corpus` that `asked` holds of, by the directory of their package, the
/// script's path and its text.
fn judged(corpus: &Corpus, asked: &dyn Fn(&Crates, &str, &str, &str) -> bool) -> Judged {
    let mut unread = Vec::new();
    let packages = packages(corpus, &mut unread);
    let mut crates = Crates {
        corpus,
        dirs: packages
            .iter()
            .map(|(dir, name, _)| (name.clone(), dir.clone()))
            .collect(),
        read: BTreeMap::new(),
        unread,
    };
    let mut findings = Vec::new();
    let mut scripts = 0;
    for (dir, script) in packages
        .iter()
        .filter_map(|(dir, _, script)| Some((dir, script.as_ref()?)))
    {
        let text = corpus.text(script);
        if !asked(
            &crates,
            dir,
            script,
            text.as_ref().map_or("", |t| t.unwrap_or("")),
        ) {
            continue;
        }
        scripts += 1;
        let mut own = Functions::default();
        let read = match text {
            Ok(Some(text)) => own.read(text),
            Ok(None) => Err("its manifest names it, and the tree does not hold it".to_string()),
            Err(err) => Err(err.to_string()),
        };
        if let Err(why) = read {
            crates.unread.push(format!("{script}: {why}"));
            continue;
        }
        let mut reading = Reading {
            own,
            crates: &mut crates,
            within: Vec::new(),
        };
        if reading.function(None, "main") != Way::Told {
            findings.push(format!(
                "{script}: a way through its `main` prints no `cargo:rerun-if-*`"
            ));
        }
    }
    Judged {
        scripts,
        unread: crates.unread,
        findings,
    }
}

/// Whether the reading of the script whose text is `text` can meet a moved path: one of a crate
/// it names, or of one a source of those names. A crate is one the text spells, called or not.
fn meets(crates: &Crates, text: &str, moved: &Moved) -> bool {
    let mut met: BTreeSet<&str> = BTreeSet::new();
    let mut texts = vec![text];
    while let Some(text) = texts.pop() {
        for (name, dir) in &crates.dirs {
            if !text.contains(&format!("{name}::")) || !met.insert(name) {
                continue;
            }
            let own = format!("{dir}/");
            if moved.paths.iter().any(|path| path.starts_with(&own)) {
                return true;
            }
            let src = format!("{dir}/src/");
            texts.extend(
                crates
                    .corpus
                    .under(&src)
                    .iter()
                    .filter(|path| path.ends_with(".rs"))
                    .filter_map(|path| crates.corpus.text(path).ok().flatten()),
            );
        }
    }
    false
}

/// What the build scripts a moved path can reach say: a script's own, its package's manifest and
/// the crates it calls.
fn changed(corpus: &Corpus, moved: &Moved) -> Vec<Found> {
    let judged = judged(corpus, &|crates, dir, script, text| {
        let manifest = if dir.is_empty() {
            MANIFEST.to_string()
        } else {
            format!("{dir}/{MANIFEST}")
        };
        moved.paths.contains(script)
            || moved.paths.contains(&manifest)
            || meets(crates, text, moved)
    });
    judged
        .unread
        .into_iter()
        .chain(judged.findings)
        .map(|text| Found {
            key: text.clone(),
            text,
        })
        .collect()
}

/// The gate over a tree.
fn judge(corpus: &Corpus) -> Report {
    let Judged {
        scripts,
        unread,
        findings,
    } = judged(corpus, &|_, _, _, _| true);
    if scripts == 0 {
        return Report::refused(format!(
            "{NAME}: FAIL — the tree holds no build script, so nothing was judged"
        ));
    }
    let mut report = Report::default();
    if !unread.is_empty() || !findings.is_empty() {
        report.err(format!("{NAME}: FAIL"));
        for line in unread.iter().chain(&findings) {
            report.err(format!("  {line}"));
        }
        if !findings.is_empty() {
            report.err(
                "  Cargo then looks at every file of the package and runs the script again for a change of any.\n  \
                 Print, before the first way out, `cargo:rerun-if-changed=<path>` for each file the script reads and\n  \
                 `cargo:rerun-if-env-changed=<name>` for each variable, or `cargo:rerun-if-changed=build.rs` where it reads none.",
            );
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "{NAME}: OK ({scripts} build script(s), each telling cargo what it reads on every way through)"
    ));
    report
}

/// A tree whose build scripts say in every form the rule reads that they tell, or do not.
const FIXTURE: [(&str, &str, &str); 14] = [
    (
        "tells",
        "",
        "fn main() { let a = 1; println!(\"cargo:rerun-if-changed=build.rs\"); }",
    ),
    (
        "calls",
        "",
        "fn main() { helper_build::emit(\"x\"); }",
    ),
    (
        "calls-its-own",
        "",
        "fn main() { let n = names(\"V\"); }\nfn names(v: &str) -> u8 { println!(\"cargo::rerun-if-env-changed={v}\"); 0 }",
    ),
    (
        "both-arms",
        "",
        "fn main() { if a() { println!(\"cargo:rerun-if-changed=a\"); return; }\n\
         match b() { 1 => println!(\"cargo:rerun-if-changed=b\"), _ => panic!(\"no\") } }",
    ),
    (
        "a-written-list",
        "",
        "fn main() { for p in [\"a\", \"b\"] { println!(\"cargo:rerun-if-changed={p}\"); } }",
    ),
    ("no-script", "build = false\n", "fn main() {}"),
    (
        "none",
        "",
        "fn main() { // println!(\"cargo:rerun-if-changed=build.rs\")\n println!(\"cargo:rustc-cfg=x\"); }",
    ),
    (
        "one-arm",
        "",
        "fn main() { if a() { println!(\"cargo:rerun-if-changed=a\"); } }",
    ),
    (
        "out-before",
        "",
        "fn main() { if a() { return; } println!(\"cargo:rerun-if-changed=a\"); }",
    ),
    (
        "out-of-a-let",
        "",
        "fn main() { let Some(x) = a() else { return }; println!(\"cargo:rerun-if-changed={x}\"); }",
    ),
    (
        "a-list-that-may-be-empty",
        "",
        "fn main() { for p in paths() { println!(\"cargo:rerun-if-changed={p}\"); } }",
    ),
    (
        "calls-one-that-may-not",
        "",
        "fn main() { helper_build::perhaps(true); wz_unknown::emit(); main(); }",
    ),
    (
        "a-turn-skipped",
        "",
        "fn main() { for p in [1, 2] { if p == 1 { continue; } println!(\"cargo:rerun-if-changed=a\"); } }",
    ),
    (
        "named",
        "build = \"make.rs\"\n",
        "fn main() { let f = || println!(\"cargo:rerun-if-changed=a\"); a() && tell(); }\n\
         fn tell() -> bool { println!(\"cargo:rerun-if-changed=a\"); true }",
    ),
];

/// The packages of [`FIXTURE`] that do not tell.
const UNTOLD: [&str; 8] = [
    "p/a-list-that-may-be-empty/build.rs",
    "p/a-turn-skipped/build.rs",
    "p/calls-one-that-may-not/build.rs",
    "p/named/make.rs",
    "p/none/build.rs",
    "p/one-arm/build.rs",
    "p/out-before/build.rs",
    "p/out-of-a-let/build.rs",
];

/// [`FIXTURE`] and the crate it calls, with a vendored package that tells nothing.
fn fixture() -> Vec<(String, String)> {
    let mut files = vec![
        ("Cargo.toml".to_string(), "[workspace]\n".to_string()),
        (
            "p/helper-build/Cargo.toml".to_string(),
            "[package]\nname = \"helper-build\"\n".to_string(),
        ),
        (
            "p/helper-build/src/lib.rs".to_string(),
            "mod inner;\npub use inner::emit;\npub fn perhaps(on: bool) { if on { emit(\"y\") } }\n"
                .to_string(),
        ),
        (
            "p/helper-build/src/inner.rs".to_string(),
            "pub fn emit(n: &str) { assert!(!n.is_empty()); println!(\"cargo:rerun-if-changed=build.rs\"); }\n\
             #[cfg(test)]\nmod tests { fn emit() {} }\n"
                .to_string(),
        ),
        (
            "third-party/up/Cargo.toml".to_string(),
            "[package]\nname = \"up\"\n".to_string(),
        ),
        (
            "third-party/up/build.rs".to_string(),
            "fn main() {}".to_string(),
        ),
    ];
    for (name, build, script) in FIXTURE {
        let file = if build.contains("make.rs") {
            "make.rs"
        } else {
            "build.rs"
        };
        files.push((
            format!("p/{name}/Cargo.toml"),
            format!("[package]\nname = \"{name}\"\n{build}"),
        ));
        files.push((format!("p/{name}/{file}"), script.to_string()));
    }
    files
}

/// The scripts a report names, in the order of their names.
fn named(report: &Report) -> Vec<String> {
    let mut out: Vec<String> = report
        .stderr
        .lines()
        .filter(|line| line.contains(" prints no "))
        .filter_map(|line| Some(line.trim_start().split_once(": ")?.0.to_string()))
        .collect();
    out.sort();
    out
}

fn selftest() -> Report {
    let got = named(&judge(&Corpus::in_memory(fixture())));
    if got != UNTOLD {
        return Report::refused(format!(
            "{NAME} selftest: FAIL — the fixture's findings are {got:?}, not {UNTOLD:?}"
        ));
    }
    let mut report = Report::default();
    report.out(format!("{NAME} selftest: ok"));
    report
}

fn check(cx: &Context) -> Report {
    match cx.corpus() {
        Ok(corpus) => judge(corpus),
        Err(err) => Report::refused(format!("{NAME}: FAIL — {err}")),
    }
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &BuildScriptRerunGate;

/// The gate.
pub struct BuildScriptRerunGate;

impl Gate for BuildScriptRerunGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify build_script_rerun_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn selftest_reads(&self) -> Option<Reads> {
        Some(SELFTEST_READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--selftest" => selftest(),
            [] => check(cx),
            _ => {
                let mut report = Report::default();
                report.err("usage: wz-verify build_script_rerun_gate [--selftest]");
                report.code = 2;
                report
            }
        }
    }

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let asked = moved.paths.iter().any(|path| {
            !path.starts_with(VENDORED) && (path.ends_with(".rs") || path.ends_with(MANIFEST))
        });
        asked.then(|| Ok(changed(tree, moved)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_script_rerun_gate_is_wired_under_its_own_name() {
        assert!(GATE.wired());
        assert_eq!(GATE.name(), "build_script_rerun_gate");
    }

    #[test]
    fn build_script_rerun_gate_selftest_passes() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
    }

    /// A tree of the fixture's packages of these names.
    fn tree(names: &[&str]) -> Report {
        let held = |path: &str| {
            let mut parts = path.split('/').skip(1);
            let name = parts.next().unwrap_or_default();
            name == "helper-build" || names.contains(&name)
        };
        judge(&Corpus::in_memory(
            fixture().into_iter().filter(|(path, _)| held(path)),
        ))
    }

    #[test]
    fn build_script_rerun_gate_passes_the_scripts_that_tell_on_every_way() {
        let report = tree(&[
            "tells",
            "calls",
            "calls-its-own",
            "both-arms",
            "a-written-list",
            "no-script",
        ]);
        // Red when a script is refused for a form that tells, or a package without one is counted.
        assert_eq!(report.stderr, "");
        assert_eq!(
            report.stdout,
            "build-script-rerun-gate: OK (5 build script(s), each telling cargo what it reads on every way through)\n"
        );
    }

    #[test]
    fn build_script_rerun_gate_refuses_a_way_that_tells_nothing_and_says_what_to_print() {
        let report = tree(&["tells", "out-before"]);
        assert_eq!(report.code, 1);
        assert_eq!(report.stdout, "");
        assert!(
            report.stderr.starts_with(
                "build-script-rerun-gate: FAIL\n  p/out-before/build.rs: a way through its `main` prints no `cargo:rerun-if-*`\n"
            ) && report.stderr.contains("cargo:rerun-if-changed=build.rs"),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn build_script_rerun_gate_refuses_what_it_cannot_read() {
        let of = |files: &[(&str, &str)]| judge(&Corpus::in_memory(files.iter().copied()));
        // Red when a tree the gate found nothing in passes.
        let empty = of(&[("Cargo.toml", "[workspace]\n")]);
        assert_eq!(empty.code, 1);
        assert!(empty.stderr.contains("no build script"));
        let manifest = "[package]\nname = \"a\"\nbuild = \"gone.rs\"\n";
        for (files, says) in [
            (
                vec![("a/Cargo.toml", manifest)],
                "a/gone.rs: its manifest names it",
            ),
            (
                vec![("a/Cargo.toml", manifest), ("a/gone.rs", "fn main( {")],
                "a/gone.rs: line 1: ",
            ),
            (
                vec![
                    ("a/Cargo.toml", manifest),
                    (
                        "a/gone.rs",
                        "fn main() { println!(\"cargo:rerun-if-changed=x\"); }",
                    ),
                    ("b/Cargo.toml", "[package\n"),
                ],
                "b/Cargo.toml: ",
            ),
        ] {
            let report = of(&files);
            assert_eq!(report.code, 1, "{says}");
            assert!(report.stderr.contains(says), "{}", report.stderr);
        }
    }

    #[test]
    fn build_script_rerun_gate_answers_a_change_for_the_scripts_it_reaches() {
        let quiet = "fn main() {}";
        let calls = "fn main() { helper::emit(); }";
        let package = |name: &str| format!("[package]\nname = \"{name}\"\n");
        let tree = Corpus::in_memory([
            ("a/Cargo.toml", package("a")),
            ("a/build.rs", quiet.to_string()),
            ("a/src/lib.rs", String::new()),
            ("b/Cargo.toml", package("b")),
            ("b/build.rs", calls.to_string()),
            ("helper/Cargo.toml", package("helper")),
            (
                "helper/src/lib.rs",
                "pub fn emit() { inner::told(); }".to_string(),
            ),
            ("inner/Cargo.toml", package("inner")),
            ("inner/src/lib.rs", "pub fn told() {}".to_string()),
        ]);
        let said = |path: &str| -> Vec<String> {
            GATE.change(&tree, &Moved::of(&[path]))
                .unwrap()
                .unwrap()
                .into_iter()
                .filter_map(|found| Some(found.text.split_once(": ")?.0.to_string()))
                .collect()
        };
        // Red if a script no moved path reaches is answered for, or one is left out that moved,
        // whose manifest did, or that calls, by another crate too, a crate that did.
        assert_eq!(said("a/build.rs"), ["a/build.rs"]);
        assert_eq!(said("a/Cargo.toml"), ["a/build.rs"]);
        assert_eq!(said("a/src/lib.rs"), [""; 0]);
        assert_eq!(said("helper/src/lib.rs"), ["b/build.rs"]);
        assert_eq!(said("inner/src/lib.rs"), ["b/build.rs"]);
        assert!(GATE.change(&tree, &Moved::of(&["docs/a.md"])).is_none());
    }
}
