// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `host-test-rule`: a test that runs on the host waits through one guard, and its verdict is no
//! time, no log line, no port another process can take and no order of the host's scheduler.
//!
//! `scripts/wz-verify.sh host_test_rule_gate`, beside the test layer gate, whose population and
//! table it reads. It has no script: the rule is this file's (`docs/design/flake-zero.md`, 5.4).
//!
//! # The rule
//!
//! The layer gate says which modules may reach the host, with a reason; this one says what they may
//! do there. A list of forbidden shapes of a deadline would be evaded by the next shape (a deadline
//! held in a variable, a wait made by a helper), so the rule is the other way round: one function,
//! [`GUARD`], is where test code reads the wall clock, sleeps or bounds a wait, and every other read,
//! sleep and bound is a site, whatever is done with its answer. The guard hands its caller no time and
//! no "it did not come": it returns what came, and has no bound of its own. A test that waits through it
//! alone cannot state a verdict that is a time.
//!
//! Each site has one of the rules of [`RULES`]. How many there may be is no table's: the count is
//! the code's, and a second record of it would be edited beside it. Named the commit it lands on
//! (`--base`), the gate counts two trees with one reader, this one and the one it stands on
//! ([`base_tree`]), and refuses a crate that has more sites of a rule here than there. So a crate's
//! sites only fall, a module that moves within its crate is no new site, and a crate made later
//! starts at none. A named base git does not have is a failure, said as one. In a crate's
//! `tests/system/`, the system layer's place (`docs/design/system-test-place.md`), there is no site
//! at all, whatever the tree before had, and that a lane says of its tree with no base.
//!
//! # What it does not read
//!
//! The grammar has no types and the reader follows no value out of its function: a clock handed in
//! as an argument, a method of a helper whose type a file does not name, and what a macro's
//! expansion makes are not seen. A helper's type is told from another of its name by the file that
//! defines it, which the `use`s of the test code lead to; where they lead to none, any type of that
//! name is taken for it. The guard has no bound, so it does not test that something comes at once:
//! a test that holds so reads the event that says so.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::LazyLock;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use serde::{Deserialize, Deserializer, Serialize};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::{Corpus, ObjectId};

use super::deterministic_test_layer_gate as layer;
use crate::base_tree;
use crate::counts::Parts;
use crate::gate::{prog, Context, Found, Gate, Moved, Origin, Reads, Report};
use crate::test_code::harness_of;
use crate::unmodeled_locks;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree", "the tree this one stands on"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`): its fixtures only.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// The file of the one function a test waits on the host through, and the name of that function.
pub const GUARD: (&str, &str) = ("crates/wz-host-test-support/src/stall.rs", "until");

/// The function of the same file that runs a wait whose length is the subject, once, and refuses one
/// that ended too soon: the one end of a wait's length a loaded host cannot move.
const LEAST: &str = "lasted_at_least";

/// The end of the name of a crate that holds test support alone, whose sources are test code.
const SUPPORT: &str = "-test-support";

const VERDICT: &str = "verdict";
const CLOCK: &str = "clock";
const SLEEP: &str = "sleep";
const WAIT: &str = "wait";
const HELPER: &str = "helper";
const LOG: &str = "log";
const PORT: &str = "port";
const FREE_PORT: &str = "free-port";
const ORDER: &str = "order";
const UNMODELED: &str = "unmodeled";

/// The rules a site breaks, each with what is owed.
pub const RULES: [(&str, &str); 10] = [
    (
        VERDICT,
        "a deadline is the verdict: an assertion or a branch on the wall clock, or the answer of a \
         bounded wait",
    ),
    (CLOCK, "the wall clock is read outside the guard"),
    (SLEEP, "a sleep stands for an event"),
    (WAIT, "a wait is bounded outside the guard"),
    (
        HELPER,
        "a helper that keeps a deadline of its own is called in place of the guard",
    ),
    (LOG, "a process is read as ready from its log or its output while it runs"),
    (
        PORT,
        "a port is written down outside a network of the test's own",
    ),
    (
        FREE_PORT,
        "a port is picked, let go and bound again, which another process can take between",
    ),
    (
        ORDER,
        "the order the host gave two threads is read as the answer",
    ),
    (
        UNMODELED,
        "a lock of `std::sync` is taken where the model checker searches and does not see it",
    ),
];

/// The methods that look for a string in another: an address looked for in what a program printed is
/// none the test opens or listens at.
const SEARCHES: [&str; 5] = ["contains", "ends_with", "find", "matches", "starts_with"];

/// The rules whose site makes the function that holds it a keeper of a deadline of its own.
const TIMED: [&str; 4] = [VERDICT, CLOCK, SLEEP, WAIT];

/// The least test modules a check of this tree reads, about nine tenths of what the layer gate
/// placed when this was written: under it the gate reads less than it was built to read.
const MIN_MODULES: usize = 2400;

/// An address with a port written in it: digits or a bracketed address, a colon and a port that is
/// not 0.
static ADDRESS: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"(?:\d{1,3}(?:\.\d{1,3}){3}|\[[0-9A-Fa-f:.%a-z]*\]|\blocalhost|^|/):([1-9]\d{0,4})(?:\D|$)",
    )
    .expect("a pattern of this file")
});

/// The name of a rule, one of [`RULES`]'.
type Rule = &'static str;

/// A rule read back by its name.
fn rule_told<'de, D: Deserializer<'de>>(from: D) -> Result<Rule, D::Error> {
    let name = String::deserialize(from)?;
    let rule = rule_of(&name).map(|(rule, _)| rule);
    rule.ok_or_else(|| serde::de::Error::custom(format!("{name}: no rule")))
}

/// One site: the rule it breaks and its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Site {
    #[serde(deserialize_with = "rule_told")]
    rule: Rule,
    line: usize,
}

/// A function of test code outside any test, and whether it keeps a deadline of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Function {
    name: String,
    /// The type of the `impl` that holds it.
    owner: Option<String>,
    timed: bool,
}

/// A call as it is written, for the pass that knows the crate's helpers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Call {
    path: Vec<String>,
    method: bool,
    line: usize,
}

/// What the reader finds in one test module.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Read {
    sites: Vec<Site>,
    functions: Vec<Function>,
    calls: Vec<Call>,
}

/// The path a `use` binds each name to, a file's scopes read as one.
pub(crate) type Aliases = HashMap<String, Vec<String>>;

pub(crate) fn aliases_of(tree: &syn::UseTree, prefix: &mut Vec<String>, out: &mut Aliases) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            aliases_of(&p.tree, prefix, out);
            prefix.pop();
        }
        syn::UseTree::Name(n) if n.ident == "self" => {
            if let Some(last) = prefix.last() {
                out.insert(last.clone(), prefix.clone());
            }
        }
        syn::UseTree::Name(n) => {
            let mut path = prefix.clone();
            path.push(n.ident.to_string());
            out.insert(n.ident.to_string(), path);
        }
        syn::UseTree::Rename(r) => {
            let mut path = prefix.clone();
            if r.ident != "self" {
                path.push(r.ident.to_string());
            }
            out.insert(r.rename.to_string(), path);
        }
        syn::UseTree::Glob(_) => {}
        syn::UseTree::Group(g) => {
            for tree in &g.items {
                aliases_of(tree, prefix, out);
            }
        }
    }
}

/// Every path a `use` takes all the names of.
pub(crate) fn globs_of(tree: &syn::UseTree, prefix: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            globs_of(&p.tree, prefix, out);
            prefix.pop();
        }
        syn::UseTree::Glob(_) => out.push(prefix.clone()),
        syn::UseTree::Group(g) => {
            for tree in &g.items {
                globs_of(tree, prefix, out);
            }
        }
        syn::UseTree::Name(_) | syn::UseTree::Rename(_) => {}
    }
}

/// Every name a syntax writes, those in a macro's tokens too, the types it defines, and the `use`s
/// of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Names {
    names: HashSet<String>,
    types: HashSet<String>,
    aliases: Aliases,
    globs: Vec<Vec<String>>,
}

impl Names {
    fn tokens(&mut self, tokens: TokenStream) {
        for token in tokens {
            match token {
                TokenTree::Ident(ident) => {
                    self.names.insert(ident.to_string());
                }
                TokenTree::Group(group) => self.tokens(group.stream()),
                _ => {}
            }
        }
    }
}

impl<'ast> Visit<'ast> for Names {
    fn visit_ident(&mut self, ident: &'ast proc_macro2::Ident) {
        self.names.insert(ident.to_string());
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        self.tokens(node.tokens.clone());
        visit::visit_macro(self, node);
    }

    fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
        aliases_of(&node.tree, &mut Vec::new(), &mut self.aliases);
        globs_of(&node.tree, &mut Vec::new(), &mut self.globs);
        visit::visit_item_use(self, node);
    }

    fn visit_item(&mut self, node: &'ast syn::Item) {
        let defined = match node {
            syn::Item::Struct(i) => Some(&i.ident),
            syn::Item::Enum(i) => Some(&i.ident),
            syn::Item::Union(i) => Some(&i.ident),
            syn::Item::Trait(i) => Some(&i.ident),
            syn::Item::Type(i) => Some(&i.ident),
            _ => None,
        };
        self.types.extend(defined.map(ToString::to_string));
        visit::visit_item(self, node);
    }
}

fn names_of(block: &syn::Block) -> HashSet<String> {
    let mut names = Names::default();
    names.visit_block(block);
    names.names
}

/// What a call does, by the path it names or the method it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Reads the wall clock.
    Clock,
    Sleep,
    /// Waits no longer than a bound and answers whether what it waits for came.
    Bounded,
    /// Sets the bound of a wait another call makes.
    Bound,
    /// Hands back the number of a port nothing holds.
    FreePort,
    /// Gives the processor away, or spins, for another thread to get on.
    Yield,
    Guard,
    /// Runs the wait that is the subject ([`LEAST`]).
    Lasts,
    /// Runs a scenario under the model's checker.
    Searched,
}

/// What a call of `path`, with its first name replaced by what a `use` binds it to, does.
fn act_of(path: &[String]) -> Option<Act> {
    let last = path.last()?.as_str();
    let holder = path.len().checked_sub(2).map(|at| path[at].as_str());
    match (holder, last) {
        (Some("Instant" | "SystemTime"), "now") => Some(Act::Clock),
        (Some("libc"), "clock_gettime") | (Some("wz_host_sync"), "monotonic_ns" | "wall_clock") => {
            Some(Act::Clock)
        }
        (Some("thread" | "time" | "wz_host_sync"), "sleep")
        | (Some("thread" | "wz_host_sync"), "sleep_ms" | "sleep_us")
        | (Some("time"), "sleep_until" | "interval" | "interval_at")
        | (Some("libc"), "usleep" | "nanosleep" | "sleep") => Some(Act::Sleep),
        // The pico API's sleeps, by name: each program of a test declares or imports them its way.
        (_, "z_sleep_s" | "z_sleep_ms" | "z_sleep_us") => Some(Act::Sleep),
        (Some("time"), "timeout" | "timeout_at") => Some(Act::Bounded),
        (Some("thread"), "park_timeout") | (Some("TcpStream"), "connect_timeout") => {
            Some(Act::Bound)
        }
        (_, "free_port" | "unbound_unautoselected") => Some(Act::FreePort),
        (Some("thread"), "yield_now") | (Some("hint"), "spin_loop") => Some(Act::Yield),
        (Some("stall"), name) if name == GUARD.1 => Some(Act::Guard),
        (Some("stall"), LEAST) => Some(Act::Lasts),
        (Some("model"), "check" | "check_with" | "simulate") => Some(Act::Searched),
        _ => None,
    }
}

/// The timed waits of `wz_host_sync`'s condition variables, by name and arguments: in a scenario
/// its checker runs they wait on the model's clock, which moves only as every thread of the run
/// sleeps, so no load of the host changes their answer.
const MODELLED: [(&str, usize); 3] = [
    ("wait_timeout_ms", 2),
    ("wait_for", 2),
    ("wait_timeout_while", 3),
];

/// What a method of this name with this many arguments does.
fn method_act(name: &str, args: usize) -> Option<Act> {
    match (name, args) {
        ("elapsed", 0) => Some(Act::Clock),
        ("recv_timeout" | "recv_deadline", 1)
        | ("wait_timeout" | "wait_timeout_ms" | "wait_for", 2)
        | ("wait_timeout_while", 3) => Some(Act::Bounded),
        ("set_read_timeout" | "set_write_timeout", 1) => Some(Act::Bound),
        _ => None,
    }
}

pub(crate) fn idents(path: &syn::Path) -> Vec<String> {
    path.segments.iter().map(|s| s.ident.to_string()).collect()
}

/// The macros that state a verdict, each with how many of its arguments are the condition.
fn asserted(name: &str) -> Option<usize> {
    match name.strip_prefix("debug_").unwrap_or(name) {
        "assert" | "prop_assert" => Some(1),
        "assert_eq" | "assert_ne" | "prop_assert_eq" | "prop_assert_ne" => Some(2),
        _ => None,
    }
}

/// The names a pattern binds.
#[derive(Default)]
struct Bound(Vec<String>);

impl<'ast> Visit<'ast> for Bound {
    fn visit_pat_ident(&mut self, node: &'ast syn::PatIdent) {
        self.0.push(node.ident.to_string());
        visit::visit_pat_ident(self, node);
    }
}

/// Whether a value is made of the wall clock: a read of it, a name bound to one, or what the two
/// are compared or added to give. What a block, a closure or another call makes is not followed.
struct Timely<'r> {
    reader: &'r Reader<'r>,
    found: bool,
}

impl<'ast> Visit<'ast> for Timely<'_> {
    fn visit_expr(&mut self, node: &'ast syn::Expr) {
        match node {
            syn::Expr::Block(_)
            | syn::Expr::Closure(_)
            | syn::Expr::Async(_)
            | syn::Expr::If(_)
            | syn::Expr::Match(_)
            | syn::Expr::Unsafe(_)
            | syn::Expr::Loop(_)
            | syn::Expr::Macro(_) => {}
            syn::Expr::Call(call) => {
                if self.reader.act(&call.func) == Some(Act::Clock) {
                    self.found = true;
                }
                // `Some(at)`, `Ok(at)`: a value that holds its argument.
                let holds = matches!(&*call.func, syn::Expr::Path(p)
                    if p.path.is_ident("Some") || p.path.is_ident("Ok"));
                if holds {
                    call.args.iter().for_each(|arg| self.visit_expr(arg));
                }
            }
            syn::Expr::MethodCall(call) => {
                let act = method_act(&call.method.to_string(), call.args.len());
                self.found |= act == Some(Act::Clock) && !self.reader.paused();
                self.visit_expr(&call.receiver);
                if matches!(
                    call.method.to_string().as_str(),
                    "duration_since" | "saturating_duration_since" | "checked_duration_since"
                ) {
                    call.args.iter().for_each(|arg| self.visit_expr(arg));
                }
            }
            syn::Expr::Path(path) => {
                if let Some(ident) = path.path.get_ident() {
                    self.found |= self.reader.is_timely(&ident.to_string());
                }
            }
            node => visit::visit_expr(self, node),
        }
    }
}

/// Whether a block ends the test, or its function, where it runs.
#[derive(Default)]
struct Answers(bool);

impl<'ast> Visit<'ast> for Answers {
    fn visit_expr_return(&mut self, _: &'ast syn::ExprReturn) {
        self.0 = true;
    }
    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        let name = node.path.segments.last().map(|s| s.ident.to_string());
        let name = name.unwrap_or_default();
        self.0 |=
            matches!(name.as_str(), "panic" | "unreachable" | "bail") || asserted(&name).is_some();
    }
    fn visit_expr_break(&mut self, _: &'ast syn::ExprBreak) {
        self.0 = true;
    }
    fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {}
    fn visit_item(&mut self, _: &'ast syn::Item) {}
}

/// The function a node lies in.
#[derive(Default)]
struct Frame {
    /// The runtime's clock is paused in it, so what it reads of that clock is virtual.
    paused: bool,
    /// It runs in a network of the test's own.
    networked: bool,
    /// The names bound to a value of the wall clock.
    timely: HashSet<String>,
    /// The names bound to a socket it bound.
    bound: HashSet<String>,
    /// Those whose address it read.
    addressed: HashSet<String>,
    /// The lines that read a whole file again in a loop.
    reread: Vec<usize>,
    /// Where its sites start in the reader's.
    first: usize,
}

/// The second reading of a module: its sites.
struct Reader<'r> {
    aliases: &'r Aliases,
    names: &'r HashSet<String>,
    /// The module starts threads of the host, or reaches one that does.
    threads: bool,
    /// The module reaches the host's sockets or a process, so a port in it is the host's.
    hosted: bool,
    /// Every test of the module runs in a network of its own.
    networked: bool,
    frames: Vec<Frame>,
    owners: Vec<Option<String>>,
    /// How many calls of the guard and loops hold the node.
    guarded: usize,
    loops: usize,
    /// How many calls of [`LEAST`] hold the node.
    lasting: usize,
    /// How many calls of the model's checker hold the node.
    searched: usize,
    /// Set in a condition whose verdict is one site already.
    absorbed: usize,
    /// The bounded waits whose answer is thrown away, by where each is written.
    dropped: HashSet<(usize, usize)>,
    sites: Vec<Site>,
    functions: Vec<Function>,
    calls: Vec<Call>,
}

fn at(node: &impl Spanned) -> (usize, usize) {
    let start = node.span().start();
    (start.line, start.column)
}

impl Reader<'_> {
    fn note(&mut self, rule: &'static str, line: usize) {
        self.sites.push(Site { rule, line });
    }

    fn is_timely(&self, name: &str) -> bool {
        self.frames.iter().any(|frame| frame.timely.contains(name))
    }

    /// A path with its first name replaced by what the file's `use`s bind it to.
    fn resolved(&self, path: &[String]) -> Vec<String> {
        match path.split_first() {
            Some((head, rest)) => match self.aliases.get(head) {
                Some(whole) => whole.iter().chain(rest).cloned().collect(),
                None => path.to_vec(),
            },
            None => Vec::new(),
        }
    }

    fn paused(&self) -> bool {
        self.frames.iter().any(|frame| frame.paused)
    }

    /// Whether the call of `path` reads a clock that is not the host's: a paused runtime's, or this
    /// workspace's own seam in a module run under its model.
    fn virtual_clock(&self, path: &[String]) -> bool {
        let head = path.first().map(String::as_str);
        (self.paused() && head == Some("tokio"))
            || (head == Some("wz_host_sync") && self.names.contains("model"))
    }

    fn act(&self, func: &syn::Expr) -> Option<Act> {
        let syn::Expr::Path(func) = func else {
            return None;
        };
        self.act_at(&idents(&func.path))
    }

    fn act_at(&self, path: &[String]) -> Option<Act> {
        let path = self.resolved(path);
        // This workspace's own sleep, held to its least length, is what the test is about.
        let subject = self.lasting > 0 && path.first().is_some_and(|head| head == "wz_host_sync");
        act_of(&path).filter(|act| {
            let read = matches!(act, Act::Clock | Act::Sleep | Act::Bounded);
            !(read && self.virtual_clock(&path) || *act == Act::Sleep && subject)
        })
    }

    /// What the method call `call` does. This workspace's own timed wait is no wait of the host's in
    /// a scenario of its model, and is the subject where it is held to its least length.
    fn method(&self, call: &syn::ExprMethodCall) -> Option<Act> {
        let (name, args) = (call.method.to_string(), call.args.len());
        let own = (self.searched > 0 || self.lasting > 0) && MODELLED.contains(&(&*name, args));
        method_act(&name, args).filter(|_| !own)
    }

    fn timely(&self, expr: &syn::Expr) -> bool {
        let mut timely = Timely {
            reader: self,
            found: false,
        };
        timely.visit_expr(expr);
        timely.found
    }

    /// The site of what a call does, where it is one.
    fn acted(&mut self, act: Act, place: (usize, usize)) {
        let line = place.0;
        match act {
            Act::Clock if self.absorbed == 0 => self.note(CLOCK, line),
            Act::Sleep => self.note(SLEEP, line),
            Act::Bounded if self.dropped.contains(&place) => self.note(WAIT, line),
            Act::Bounded if self.absorbed == 0 => self.note(VERDICT, line),
            Act::Bound => self.note(WAIT, line),
            Act::FreePort => self.note(FREE_PORT, line),
            Act::Yield if self.guarded == 0 => self.note(ORDER, line),
            _ => {}
        }
    }

    /// The site of a function of the clock named and not called, which what it is handed to calls:
    /// `at.get_or_insert_with(Instant::now)`.
    fn handed(&mut self, path: &[String], place: (usize, usize)) {
        if let Some(act @ (Act::Clock | Act::Sleep)) = self.act_at(path) {
            self.acted(act, place);
        }
    }

    /// A condition whose answer is a verdict: one site where the wall clock decides it.
    fn condition(&mut self, exprs: &[&syn::Expr], line: usize) {
        let decided = exprs
            .iter()
            .any(|expr| self.timely(expr) || holds_bounded(self, expr));
        if decided {
            self.note(VERDICT, line);
            self.absorbed += 1;
        }
        for expr in exprs {
            self.visit_expr(expr);
        }
        if decided {
            self.absorbed -= 1;
        }
    }

    /// The tokens of a macro the grammar does not read as expressions: the calls written in them.
    fn tokens(&mut self, tokens: TokenStream) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        let mut path: Vec<String> = Vec::new();
        let mut method = false;
        let mut joined = false;
        for (n, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Ident(ident) => {
                    if !joined {
                        path.clear();
                        method = n > 0
                            && matches!(&tokens[n - 1], TokenTree::Punct(p) if p.as_char() == '.');
                    }
                    path.push(ident.to_string());
                    joined = false;
                }
                TokenTree::Punct(p) if p.as_char() == ':' => joined = !path.is_empty(),
                TokenTree::Group(group) => {
                    if group.delimiter() == Delimiter::Parenthesis && !path.is_empty() {
                        let args = usize::from(!group.stream().is_empty());
                        let act = if method {
                            method_act(&path[0], args)
                        } else {
                            self.act_at(&path)
                        };
                        if let Some(act) = act {
                            let start = group.span_open().start();
                            self.acted(act, (start.line, start.column));
                        }
                    }
                    self.tokens(group.stream());
                    path.clear();
                    joined = false;
                }
                TokenTree::Literal(literal) => {
                    if let Ok(text) = syn::parse_str::<syn::LitStr>(&literal.to_string()) {
                        self.address(&text.value(), literal.span().start().line);
                    }
                    path.clear();
                    joined = false;
                }
                _ => {
                    path.clear();
                    joined = false;
                }
            }
        }
        // A path that ends its group is an argument, not a call.
        if let (Some(last), false) = (tokens.last(), method || joined || path.is_empty()) {
            let start = last.span().start();
            self.handed(&path, (start.line, start.column));
        }
    }

    /// A string that writes a port of the host down.
    fn address(&mut self, text: &str, line: usize) {
        if self.in_reach_of_a_port() && ADDRESS.is_match(text) {
            self.note(PORT, line);
        }
    }

    fn in_reach_of_a_port(&self) -> bool {
        let own = self.networked || self.frames.iter().any(|frame| frame.networked);
        self.hosted && !own
    }

    fn function(
        &mut self,
        attrs: &[syn::Attribute],
        sig: &syn::Signature,
        block: &syn::Block,
        visit: impl FnOnce(&mut Self),
    ) {
        let names = names_of(block);
        let mut harness = attrs.iter().map(|attr| harness_of(&attr.meta));
        let first = self.sites.len();
        self.frames.push(Frame {
            paused: harness.clone().any(|h| h.paused) || names.contains("pause"),
            networked: names.contains("enter_network"),
            first,
            ..Frame::default()
        });
        // What a function a loop or an assertion declares does, it does where it is called.
        let held = (self.guarded, self.loops, self.absorbed);
        let within = (self.lasting, self.searched);
        (self.guarded, self.loops, self.absorbed) = (0, 0, 0);
        (self.lasting, self.searched) = (0, 0);
        visit(self);
        self.gave_port_back(block);
        (self.guarded, self.loops, self.absorbed) = held;
        (self.lasting, self.searched) = within;
        let frame = self.frames.pop().expect("pushed above");
        let timed = |sites: &[Site]| sites.iter().any(|s| TIMED.contains(&s.rule));
        let own = timed(&self.sites[frame.first..]);
        if own {
            for line in frame.reread {
                self.note(LOG, line);
            }
        }
        if !harness.any(|h| h.test) {
            self.functions.push(Function {
                name: sig.ident.to_string(),
                owner: self.owners.last().cloned().flatten(),
                timed: own,
            });
        }
    }

    /// A block that answers the port of a socket it bound and lets go of with it.
    fn gave_port_back(&mut self, block: &syn::Block) {
        let Some(syn::Stmt::Expr(last, None)) = block.stmts.last() else {
            return;
        };
        let (mut expr, mut addressed) = (last, false);
        loop {
            match expr {
                syn::Expr::MethodCall(call) => {
                    addressed |= call.method == "local_addr";
                    expr = &call.receiver;
                }
                syn::Expr::Try(t) => expr = &t.expr,
                syn::Expr::Path(path) => {
                    let bound = path.path.get_ident().is_some_and(|ident| {
                        let name = ident.to_string();
                        self.frames.last().is_some_and(|f| f.bound.contains(&name))
                    });
                    if bound && addressed {
                        self.note(FREE_PORT, last.span().start().line);
                    }
                    return;
                }
                _ => return,
            }
        }
    }
}

/// Whether a bounded wait's answer is read in `expr`, outside any block or closure of it.
fn holds_bounded(reader: &Reader, expr: &syn::Expr) -> bool {
    let mut expr = expr;
    loop {
        match expr {
            syn::Expr::MethodCall(call) => {
                if reader.method(call) == Some(Act::Bounded) {
                    return true;
                }
                expr = &call.receiver;
            }
            syn::Expr::Call(call) => return reader.act(&call.func) == Some(Act::Bounded),
            syn::Expr::Await(e) => expr = &e.base,
            syn::Expr::Paren(e) => expr = &e.expr,
            syn::Expr::Try(e) => expr = &e.expr,
            syn::Expr::Reference(e) => expr = &e.expr,
            syn::Expr::Unary(e) => expr = &e.expr,
            syn::Expr::Binary(e) => {
                return holds_bounded(reader, &e.left) || holds_bounded(reader, &e.right)
            }
            _ => return false,
        }
    }
}

/// The call whose answer a statement throws away: `let _ = rx.recv_timeout(d);`, or the call alone.
fn thrown(mut expr: &syn::Expr) -> &syn::Expr {
    loop {
        expr = match expr {
            syn::Expr::Await(e) => &e.base,
            syn::Expr::Paren(e) => &e.expr,
            syn::Expr::MethodCall(call) if call.method == "ok" || call.method == "is_ok" => {
                &call.receiver
            }
            _ => return expr,
        }
    }
}

/// Where a method chain starts: the call or the name its first receiver is.
fn root(mut expr: &syn::Expr) -> &syn::Expr {
    loop {
        expr = match expr {
            syn::Expr::MethodCall(call) => &call.receiver,
            syn::Expr::Try(e) => &e.expr,
            syn::Expr::Await(e) => &e.base,
            syn::Expr::Paren(e) => &e.expr,
            syn::Expr::Reference(e) => &e.expr,
            _ => return expr,
        }
    }
}

/// Whether `expr` is what a socket's `bind` gives.
fn binds(expr: &syn::Expr) -> bool {
    match root(expr) {
        syn::Expr::Call(call) => matches!(&*call.func, syn::Expr::Path(p)
            if p.path.segments.len() > 1 && p.path.segments.last().is_some_and(|s| s.ident == "bind")),
        _ => false,
    }
}

fn is_wild(pat: &syn::Pat) -> bool {
    matches!(pat, syn::Pat::Wild(_))
}

/// Whether an argument is a string written there, borrowed or not.
fn text(arg: &syn::Expr) -> bool {
    match arg {
        syn::Expr::Reference(e) => text(&e.expr),
        syn::Expr::Lit(e) => matches!(e.lit, syn::Lit::Str(_)),
        _ => false,
    }
}

/// The port a number written as a literal is, where it is one a test wrote down.
fn written_port(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(n),
            ..
        }) => n.base10_parse::<u16>().is_ok_and(|port| port != 0),
        _ => false,
    }
}

impl<'ast> Visit<'ast> for Reader<'_> {
    // An attribute states no value of the test's.
    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {}
    fn visit_item_use(&mut self, _: &'ast syn::ItemUse) {}

    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        self.owners.push(None);
        self.function(&node.attrs, &node.sig, &node.block, |reader| {
            visit::visit_item_fn(reader, node);
        });
        self.owners.pop();
    }

    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        self.function(&node.attrs, &node.sig, &node.block, |reader| {
            visit::visit_impl_item_fn(reader, node);
        });
    }

    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        let owner = match &*node.self_ty {
            syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
            _ => None,
        };
        self.owners.push(owner);
        visit::visit_item_impl(self, node);
        self.owners.pop();
    }

    fn visit_local(&mut self, node: &'ast syn::Local) {
        if let Some(init) = &node.init {
            if is_wild(&node.pat) {
                self.throws(&init.expr);
            }
            let mut names = Bound::default();
            names.visit_pat(&node.pat);
            let timely = self.timely(&init.expr);
            let bound = binds(&init.expr) && !addresses(&init.expr);
            if let Some(frame) = self.frames.last_mut() {
                for name in names.0 {
                    if timely {
                        frame.timely.insert(name.clone());
                    }
                    if bound {
                        frame.bound.insert(name);
                    }
                }
            }
        }
        visit::visit_local(self, node);
    }

    fn visit_stmt(&mut self, node: &'ast syn::Stmt) {
        if let syn::Stmt::Expr(expr, Some(_)) = node {
            self.throws(expr);
        }
        visit::visit_stmt(self, node);
    }

    fn visit_expr_if(&mut self, node: &'ast syn::ExprIf) {
        let mut answers = Answers::default();
        answers.visit_block(&node.then_branch);
        if let Some((_, other)) = &node.else_branch {
            answers.visit_expr(other);
        }
        if answers.0 && !matches!(&*node.cond, syn::Expr::Let(_)) {
            self.condition(&[&node.cond], node.if_token.span.start().line);
        } else {
            self.visit_expr(&node.cond);
        }
        self.visit_block(&node.then_branch);
        if let Some((_, other)) = &node.else_branch {
            self.visit_expr(other);
        }
    }

    // A loop the clock ends: what is read after it is what had come by then.
    fn visit_expr_while(&mut self, node: &'ast syn::ExprWhile) {
        self.loops += 1;
        if matches!(&*node.cond, syn::Expr::Let(_)) {
            self.visit_expr(&node.cond);
        } else {
            self.condition(&[&node.cond], node.while_token.span.start().line);
        }
        self.visit_block(&node.body);
        self.loops -= 1;
    }

    fn visit_expr_for_loop(&mut self, node: &'ast syn::ExprForLoop) {
        self.visit_expr(&node.expr);
        self.loops += 1;
        self.visit_block(&node.body);
        self.loops -= 1;
    }

    fn visit_expr_loop(&mut self, node: &'ast syn::ExprLoop) {
        self.loops += 1;
        visit::visit_expr_loop(self, node);
        self.loops -= 1;
    }

    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        let place = at(node);
        let act = self.act(&node.func);
        if let Some(act) = act {
            self.acted(act, place);
        }
        if let syn::Expr::Path(func) = &*node.func {
            let written = idents(&func.path);
            let last = written.last().map(String::as_str).unwrap_or_default();
            if last == "drop" {
                if let Some(syn::Expr::Path(p)) = node.args.first() {
                    let name = p.path.get_ident().map(ToString::to_string);
                    let let_go = name.is_some_and(|name| {
                        let frame = self.frames.last();
                        frame.is_some_and(|f| f.addressed.contains(&name))
                    });
                    if let_go {
                        self.note(FREE_PORT, place.0);
                    }
                }
            }
            if self.loops > 0 && matches!(last, "read_to_string" | "read") && written.len() > 1 {
                self.reread(place.0);
            }
            let socket_address = written.len() > 1
                && written[written.len() - 2].starts_with("SocketAddr")
                && matches!(last, "new" | "from");
            if socket_address && self.in_reach_of_a_port() {
                let port = match node.args.last() {
                    Some(syn::Expr::Tuple(pair)) => pair.elems.last().is_some_and(written_port),
                    Some(arg) => written_port(arg),
                    None => false,
                };
                // An IPv6 address's last two arguments are its flow and its scope.
                let port = port || node.args.iter().nth(1).is_some_and(written_port);
                if port {
                    self.note(PORT, place.0);
                }
            }
            if act.is_none() {
                self.calls.push(Call {
                    path: self.resolved(&written),
                    method: false,
                    line: place.0,
                });
            }
        }
        let guard = act == Some(Act::Guard);
        let lasts = act == Some(Act::Lasts);
        let searched = act == Some(Act::Searched);
        self.guarded += usize::from(guard);
        self.lasting += usize::from(lasts);
        self.searched += usize::from(searched);
        // A path that is called is the call's, read above; one that is not is read as a value.
        if !matches!(&*node.func, syn::Expr::Path(_)) {
            self.visit_expr(&node.func);
        }
        for arg in &node.args {
            self.visit_expr(arg);
        }
        self.guarded -= usize::from(guard);
        self.lasting -= usize::from(lasts);
        self.searched -= usize::from(searched);
    }

    fn visit_expr_path(&mut self, node: &'ast syn::ExprPath) {
        self.handed(&idents(&node.path), at(node));
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        let name = node.method.to_string();
        let line = node.method.span().start().line;
        let unset =
            matches!(node.args.first(), Some(syn::Expr::Path(p)) if p.path.is_ident("None"));
        match self.method(node) {
            Some(Act::Bound) if unset => {}
            Some(Act::Clock) if self.paused() => {}
            Some(act) => {
                let place = at(node);
                if self.dropped.contains(&place) {
                    self.dropped.insert((line, place.1));
                }
                self.acted(act, (line, place.1));
            }
            None => self.calls.push(Call {
                path: vec![name.clone()],
                method: true,
                line,
            }),
        }
        let process = ["Child", "Command", "ChildStdout", "ChildStderr"]
            .iter()
            .any(|n| self.names.contains(*n));
        match name.as_str() {
            "read_line" | "read_until" if process => self.note(LOG, line),
            "lines" if process && buffered(&node.receiver) => self.note(LOG, line),
            "read_to_string" | "read_to_end" if self.loops > 0 => self.reread(line),
            // Whether another thread has ended, or sent, by the time this one looks.
            "is_finished" if self.threads && self.guarded == 0 => self.note(ORDER, line),
            "is_err" | "is_none" | "is_empty"
                if self.threads && self.guarded == 0 && tries(&node.receiver) =>
            {
                self.note(ORDER, line);
            }
            "local_addr" => {
                if binds(&node.receiver) {
                    self.note(FREE_PORT, line);
                } else if let syn::Expr::Path(p) = root(&node.receiver) {
                    if let (Some(ident), Some(frame)) = (p.path.get_ident(), self.frames.last_mut())
                    {
                        let name = ident.to_string();
                        if frame.bound.contains(&name) {
                            frame.addressed.insert(name);
                        }
                    }
                }
            }
            _ => {}
        }
        self.visit_expr(&node.receiver);
        let sought = SEARCHES.contains(&name.as_str());
        for arg in node.args.iter().filter(|arg| !(sought && text(arg))) {
            self.visit_expr(arg);
        }
    }

    fn visit_expr_tuple(&mut self, node: &'ast syn::ExprTuple) {
        if let (Some(syn::Expr::Lit(host)), Some(port), 2) =
            (node.elems.first(), node.elems.last(), node.elems.len())
        {
            if let syn::Lit::Str(host) = &host.lit {
                let address = host.value().parse::<std::net::IpAddr>().is_ok();
                if address && written_port(port) && self.in_reach_of_a_port() {
                    self.note(PORT, node.paren_token.span.open().start().line);
                }
            }
        }
        visit::visit_expr_tuple(self, node);
    }

    fn visit_lit_str(&mut self, node: &'ast syn::LitStr) {
        self.address(&node.value(), node.span().start().line);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        let name = node.path.segments.last().map(|s| s.ident.to_string());
        let conditions = asserted(&name.unwrap_or_default());
        let parsed =
            node.parse_body_with(Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated);
        if let Ok(args) = &parsed {
            let held = conditions.unwrap_or(0).min(args.len());
            if held > 0 {
                let line = node.path.span().start().line;
                self.condition(&args.iter().take(held).collect::<Vec<_>>(), line);
            }
            for arg in args.iter().skip(held) {
                self.visit_expr(arg);
            }
        } else if let Ok(stmts) = node.parse_body_with(syn::Block::parse_within) {
            for stmt in &stmts {
                self.visit_stmt(stmt);
            }
        } else {
            self.tokens(node.tokens.clone());
        }
    }
}

impl Reader<'_> {
    /// Keep that the answer of the bounded wait `expr` is goes nowhere.
    fn throws(&mut self, expr: &syn::Expr) {
        let expr = thrown(expr);
        let bounded = match expr {
            syn::Expr::MethodCall(call) => self.method(call) == Some(Act::Bounded),
            syn::Expr::Call(call) => self.act(&call.func) == Some(Act::Bounded),
            _ => false,
        };
        if bounded {
            self.dropped.insert(at(expr));
        }
    }

    fn reread(&mut self, line: usize) {
        if let Some(frame) = self.frames.last_mut() {
            frame.reread.push(line);
        }
    }
}

/// Whether a chain reads the address of what it starts from.
fn addresses(mut expr: &syn::Expr) -> bool {
    loop {
        expr = match expr {
            syn::Expr::MethodCall(call) if call.method == "local_addr" => return true,
            syn::Expr::MethodCall(call) => &call.receiver,
            syn::Expr::Try(e) => &e.expr,
            syn::Expr::Await(e) => &e.base,
            _ => return false,
        }
    }
}

/// Whether a chain starts from a reader made in it (`BufReader::new(child.stdout)`), whose `lines`
/// wait for what is written next, as a string's do not.
fn buffered(expr: &syn::Expr) -> bool {
    match root(expr) {
        syn::Expr::Call(call) => matches!(&*call.func, syn::Expr::Path(p)
            if p.path.segments.iter().any(|s| s.ident == "BufReader")),
        _ => false,
    }
}

/// Whether a chain asks a channel for what it holds now.
fn tries(expr: &syn::Expr) -> bool {
    matches!(expr, syn::Expr::MethodCall(call) if call.method == "try_recv")
}

/// Whether a `cfg` names `test`, and not as `not(test)`.
pub(crate) fn names_test(tokens: TokenStream, not: bool) -> bool {
    let mut negated = false;
    for token in tokens {
        match token {
            TokenTree::Ident(ident) if ident == "test" && !not => return true,
            TokenTree::Ident(ident) => negated = ident == "not",
            TokenTree::Group(group) => {
                if names_test(group.stream(), not || negated) {
                    return true;
                }
                negated = false;
            }
            _ => negated = false,
        }
    }
    false
}

/// Whether the `cfg`s of a module compile it into a test build alone, one a test binary holds: the
/// layer gate's reading of an inline test module.
fn test_mod(attrs: &[syn::Attribute]) -> bool {
    let interpreted = attrs.iter().any(|attr| match &attr.meta {
        syn::Meta::List(list) if list.path.is_ident("cfg") => {
            let words: String = list
                .tokens
                .to_string()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            words == "any(miri,clippy)"
        }
        _ => false,
    });
    !interpreted
        && attrs.iter().any(|attr| match &attr.meta {
            syn::Meta::List(list) if list.path.is_ident("cfg") => {
                names_test(list.tokens.clone(), false)
            }
            _ => false,
        })
}

/// Each outermost inline test module of a product file, by its chain of names, with its items.
fn test_mods(
    items: &[syn::Item],
    chain: &mut Vec<String>,
    out: &mut Vec<(String, Vec<syn::Item>)>,
) {
    for item in items {
        match item {
            syn::Item::Mod(module) => {
                let Some((_, inner)) = &module.content else {
                    continue;
                };
                chain.push(module.ident.to_string());
                if test_mod(&module.attrs) {
                    out.push((chain.join("::"), inner.clone()));
                } else {
                    test_mods(inner, chain, out);
                }
                chain.pop();
            }
            syn::Item::Macro(item) => macro_mods(item.mac.tokens.clone(), chain, out),
            _ => {}
        }
    }
}

/// The test modules among the items a macro is handed: its whole input, or the blocks in it.
fn macro_mods(
    tokens: TokenStream,
    chain: &mut Vec<String>,
    out: &mut Vec<(String, Vec<syn::Item>)>,
) {
    if let Ok(file) = syn::parse2::<syn::File>(tokens.clone()) {
        return test_mods(&file.items, chain, out);
    }
    for token in tokens {
        if let TokenTree::Group(group) = token {
            if group.delimiter() == Delimiter::Brace {
                macro_mods(group.stream(), chain, out);
            }
        }
    }
}

/// Whether every test of these items enters a network of its own.
fn all_networked(items: &[syn::Item]) -> bool {
    let mut tests = 0;
    for item in items {
        if let syn::Item::Fn(f) = item {
            if f.attrs.iter().any(|attr| harness_of(&attr.meta).test) {
                if !names_of(&f.block).contains("enter_network") {
                    return false;
                }
                tests += 1;
            }
        }
    }
    tests > 0
}

/// What a module may reach, as the layer gate reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
struct Reach {
    threads: bool,
    hosted: bool,
}

/// What a file is read by beside its path and its text: the reading takes nothing else, so one kept
/// by these is the one a run would make.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Asked {
    /// The whole of it is test code.
    whole: bool,
    /// The model checker can be built into its crate.
    modelled: bool,
    /// What its modules may reach, by their paths, where the layer gate places them.
    reach: BTreeMap<String, Reach>,
}

impl Asked {
    /// A module the layer gate does not place is of a support crate, the host's side of the tests
    /// that take from it.
    fn reach_of(&self, module: &str) -> Reach {
        self.reach.get(module).copied().unwrap_or(Reach {
            threads: true,
            hosted: true,
        })
    }
}

/// What a file gives, as it is kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Given {
    names: Names,
    /// Its test modules, each by its path as the layer gate names it: the file itself where the
    /// whole of it is test code, else its inline test modules.
    modules: Vec<(String, Read)>,
    /// The lines of its sites of [`UNMODELED`].
    locks: Vec<usize>,
}

fn read_file(path: &str, text: &str, asked: &Asked) -> Result<Given, String> {
    let file = syn::parse_file(text)
        .map_err(|e| format!("{path}: line {}: {e}", e.span().start().line))?;
    let mut names = Names::default();
    names.visit_file(&file);
    let mut found = Vec::new();
    let mut modules: Vec<(String, &[syn::Item])> = Vec::new();
    if asked.whole {
        modules.push((path.to_string(), &file.items));
    } else {
        test_mods(&file.items, &mut Vec::new(), &mut found);
        for (chain, items) in &found {
            modules.push((format!("{path}::{chain}"), items));
        }
    }
    let mut out: BTreeMap<String, Read> = BTreeMap::new();
    for (module, items) in modules {
        let reached = asked.reach_of(&module);
        let mut reader = Reader {
            aliases: &names.aliases,
            names: &names.names,
            threads: reached.threads,
            hosted: reached.hosted,
            networked: all_networked(items),
            frames: Vec::new(),
            owners: Vec::new(),
            guarded: 0,
            lasting: 0,
            searched: 0,
            loops: 0,
            absorbed: 0,
            dropped: HashSet::new(),
            sites: Vec::new(),
            functions: Vec::new(),
            calls: Vec::new(),
        };
        for item in items {
            reader.visit_item(item);
        }
        // Two modules of one name, each under a cfg of its own, are one row.
        let read = out.entry(module).or_default();
        read.sites.append(&mut reader.sites);
        read.functions.append(&mut reader.functions);
        read.calls.append(&mut reader.calls);
    }
    drop((file, found));
    proc_macro2::extra::invalidate_current_thread_spans();
    Ok(Given {
        names,
        modules: out.into_iter().collect(),
        locks: unmodeled_locks::sites(text, asked.whole, asked.modelled),
    })
}

/// The file of a module's path.
fn file_of(module: &str) -> &str {
    match module.find(".rs::") {
        Some(at) => &module[..at + ".rs".len()],
        None => module,
    }
}

/// The name a file's module has: its stem, or its directory's for a `mod.rs`.
fn stem(path: &str) -> &str {
    let bare = path.strip_suffix(".rs").unwrap_or(path);
    let bare = bare.strip_suffix("/mod").unwrap_or(bare);
    bare.rsplit('/').next().unwrap_or(bare)
}

/// The directory a file's module keeps the files of its own modules in.
fn inside(path: &str) -> &str {
    path.strip_suffix("/mod.rs")
        .or_else(|| path.strip_suffix("/main.rs"))
        .or_else(|| path.strip_suffix("/lib.rs"))
        .or_else(|| path.strip_suffix(".rs"))
        .unwrap_or(path)
}

/// The directory of the module a file's `super` is.
fn outside(path: &str) -> &str {
    let own = path.strip_suffix("/mod.rs").unwrap_or(path);
    own.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// Whether `inner`'s `super`s and globs can reach `outer`: the same file, or one whose module holds it.
fn holds(outer: &str, inner: &str) -> bool {
    let (outer, inner) = (file_of(outer), file_of(inner));
    outer == inner || inner.starts_with(&format!("{}/", inside(outer)))
}

/// The files of one crate's test code, by which a name one of them writes for a type is followed to
/// the file that defines it: two types of one name are two types.
#[derive(Default)]
struct Types<'r> {
    files: BTreeMap<&'r str, &'r Names>,
}

impl<'r> Types<'r> {
    /// The files that may define the type `file` calls by `path`, the last of whose names is the
    /// type's: those its definitions and `use`s lead to, and where they lead to none (a module of
    /// the product, one mounted from another place, a macro's), every file that defines the name.
    fn homes(&self, file: &str, path: &[String]) -> BTreeSet<&'r str> {
        let mut found = BTreeSet::new();
        let Some(name) = path.last() else {
            return found;
        };
        let mut seen = HashSet::new();
        if path.len() > 1 {
            self.step(file, path, &mut seen, &mut found);
        } else {
            self.follow(file, name, &mut seen, &mut found);
        }
        if found.is_empty() {
            let defines = self.files.iter().filter(|(_, n)| n.types.contains(name));
            found.extend(defines.map(|(file, _)| *file));
        }
        found
    }

    fn follow(
        &self,
        file: &str,
        name: &str,
        seen: &mut HashSet<(String, String)>,
        found: &mut BTreeSet<&'r str>,
    ) {
        let Some((file, names)) = self.files.get_key_value(file) else {
            return;
        };
        if !seen.insert((file.to_string(), name.to_string())) {
            return;
        }
        if names.types.contains(name) {
            found.insert(file);
            return;
        }
        // A type taken under another name is still the type a method's owner is called by.
        let taken: Vec<&Vec<String>> = match names.aliases.get(name) {
            Some(path) => vec![path],
            None => {
                let of_it = |path: &&Vec<String>| path.last().is_some_and(|last| last == name);
                names.aliases.values().filter(of_it).collect()
            }
        };
        if taken.is_empty() {
            for glob in &names.globs {
                let path: Vec<String> = glob.iter().cloned().chain([name.to_string()]).collect();
                self.step(file, &path, seen, found);
            }
        }
        for path in taken {
            self.step(file, path, seen, found);
        }
    }

    /// The last name of `path`, written in `file`, looked for in the module the name before it is.
    fn step(
        &self,
        file: &str,
        path: &[String],
        seen: &mut HashSet<(String, String)>,
        found: &mut BTreeSet<&'r str>,
    ) {
        let [.., module, name] = path else {
            return;
        };
        let is_module = |other: &str| match module.as_str() {
            "self" => other == file,
            "super" => other != file && inside(other) == outside(file),
            "crate" => {
                ["/lib.rs", "/main.rs"]
                    .iter()
                    .any(|root| other.ends_with(root))
                    && holds(other, file)
            }
            _ => stem(other) == module,
        };
        for other in self.files.keys().filter(|other| is_module(other)) {
            self.follow(other, name, seen, found);
        }
    }
}

/// The calls of helpers that keep a deadline of their own, each a site of [`HELPER`]. `files` is what
/// each file of the modules gives, by whose names a helper's type is known to it.
fn helper_sites(
    reads: &BTreeMap<String, Read>,
    files: &BTreeMap<String, Arc<Given>>,
    crates: &[String],
) -> Vec<(String, usize)> {
    let mut keepers: HashMap<(String, &str), Vec<(&str, &Function)>> = HashMap::new();
    let mut types: HashMap<String, Types> = HashMap::new();
    for (module, read) in reads {
        let krate = layer::owner(module, crates);
        let known = types.entry(krate.clone()).or_default();
        let file = file_of(module);
        known.files.insert(file, &files[file].names);
        for function in read.functions.iter().filter(|f| f.timed) {
            keepers
                .entry((krate.clone(), function.name.as_str()))
                .or_default()
                .push((module, function));
        }
    }
    let support: Vec<(String, String)> = crates
        .iter()
        .filter(|krate| krate.ends_with(SUPPORT))
        .map(|krate| {
            let name = krate.rsplit('/').next().unwrap_or(krate);
            (name.replace('-', "_"), krate.clone())
        })
        .collect();
    let mut out = Vec::new();
    for (module, read) in reads {
        let krate = layer::owner(module, crates);
        let names = &files[file_of(module)].names.names;
        for call in &read.calls {
            let Some(name) = call.path.last() else {
                continue;
            };
            let own = read
                .functions
                .iter()
                .filter(|f| &f.name == name && f.owner.is_some() == call.method)
                .collect::<Vec<_>>();
            let from = call.path.first().and_then(|head| {
                let found = support.iter().find(|(library, _)| library == head);
                found.map(|(_, krate)| krate.clone())
            });
            let candidates = {
                let within = from.clone().unwrap_or_else(|| krate.clone());
                keepers.get(&(within, name.as_str()))
            };
            // Whether `path`, as this module writes it, is the type the helper at `at` is a method of.
            let is_owner = |path: &[String], at: &str, owner: &String| {
                let Some(types) = types.get(&krate).filter(|_| from.is_none()) else {
                    return true;
                };
                let theirs = types.homes(file_of(at), std::slice::from_ref(owner));
                let ours = types.homes(file_of(module), path);
                theirs.is_empty() || ours.is_empty() || !theirs.is_disjoint(&ours)
            };
            let helper = match (call.path.len(), candidates) {
                (_, None) => false,
                // A name the module itself gives is its own.
                (1, Some(_)) if !own.is_empty() => own.iter().all(|f| f.timed),
                (1, Some(found)) => found.iter().any(|(at, f)| match &f.owner {
                    Some(owner) => {
                        call.method
                            && names.contains(owner)
                            && is_owner(std::slice::from_ref(owner), at, owner)
                    }
                    None => !call.method && holds(at, module),
                }),
                (n, Some(found)) => {
                    let holder = call.path[n - 2].as_str();
                    found.iter().any(|(at, f)| match &f.owner {
                        Some(owner) => owner == holder && is_owner(&call.path[..n - 1], at, owner),
                        None => {
                            from.is_some()
                                || stem(file_of(at)) == holder
                                || (matches!(holder, "super" | "crate" | "self")
                                    && holds(at, module))
                        }
                    })
                }
            };
            if helper {
                out.push((module.clone(), call.line));
            }
        }
    }
    out
}

/// The sites of each module, by rule, with the lines of each.
type Sites = BTreeMap<(String, Rule), Vec<usize>>;

/// What is known of the trees read: what two hold alike is read once.
#[derive(Default)]
struct Known<'t> {
    /// Each file parsed.
    parsed: Parsed,
    /// What the layer gate read of them.
    layer: layer::Held<'t>,
}

type Parsed = HashMap<String, Kept>;

/// The reading of a file, with what it was read from.
struct Kept {
    blob: ObjectId,
    asked: Asked,
    given: Arc<Given>,
}

/// What a reading of the tree gives.
#[derive(Default)]
struct Census {
    modules: BTreeSet<String>,
    sites: Sites,
    unread: Vec<String>,
}

/// What each file of `asked` gives, by its path: what `known` has of a file asked the same is told
/// from it, and it keeps the rest for the tree read after this one. The first tree of a run is told
/// by `parts`; the next is another's but for what a change moved, which is read. A file the grammar
/// refuses gives why.
fn given(
    parts: &Parts,
    corpus: &Corpus,
    asked: &[(String, Asked)],
    known: &mut Parsed,
) -> Vec<(String, Result<Arc<Given>, String>)> {
    let blob = |path: &str| corpus.file(path).and_then(|file| file.blob_id().ok());
    let held = |known: &Parsed, path: &str, asked: &Asked| {
        let kept = known.get(path)?;
        let same = Some(kept.blob) == blob(path) && kept.asked == *asked;
        same.then(|| Arc::clone(&kept.given))
    };
    let anew: Vec<(String, Asked)> = asked
        .iter()
        .filter(|(path, asked)| held(known, path, asked).is_none())
        .cloned()
        .collect();
    let none = Parts::none();
    let parts = if known.is_empty() { parts } else { &none };
    let made = parts.of_asked(corpus, &anew, |file, asked| {
        let path = file.path();
        let text = file.text().map_err(|e| format!("{path}: {e}"));
        Some(text.and_then(|text| read_file(path, text, asked)))
    });
    let mut refused: BTreeMap<String, String> = BTreeMap::new();
    let mut anew: BTreeMap<String, Asked> = anew.into_iter().collect();
    for (path, given) in made {
        match (given, blob(&path), anew.remove(&path)) {
            (Ok(given), Some(blob), Some(asked)) => {
                let given = Arc::new(given);
                known.insert(path, Kept { blob, asked, given });
            }
            (Err(why), ..) => {
                refused.insert(path, why);
            }
            _ => {}
        }
    }
    asked
        .iter()
        .map(|(path, asked)| {
            let given = held(known, path, asked).ok_or_else(|| {
                let why = refused.remove(path);
                why.unwrap_or_else(|| format!("{path}: not a file of the tree"))
            });
            (path.clone(), given)
        })
        .collect()
}

/// The sites of the files that gave `given`.
fn census(given: Vec<(String, Result<Arc<Given>, String>)>, crates: &[String]) -> Census {
    let mut out = Census::default();
    let mut reads: BTreeMap<String, Read> = BTreeMap::new();
    let mut files: BTreeMap<String, Arc<Given>> = BTreeMap::new();
    for (path, given) in given {
        let given = match given {
            Ok(given) => given,
            Err(why) => {
                out.unread.push(why);
                continue;
            }
        };
        reads.extend(given.modules.iter().cloned());
        if !given.locks.is_empty() {
            let key = (path.clone(), UNMODELED);
            out.sites.insert(key, given.locks.clone());
        }
        files.insert(path, given);
    }
    for read in reads
        .iter_mut()
        .filter(|(m, _)| layer::in_bench(m, crates))
        .map(|(_, read)| read)
    {
        read.sites.retain(|site| site.rule != CLOCK);
        read.calls.clear();
    }
    for (module, line) in helper_sites(&reads, &files, crates) {
        out.sites.entry((module, HELPER)).or_default().push(line);
    }
    out.modules = reads.keys().cloned().collect();
    for (module, read) in reads {
        for site in read.sites {
            let key = (module.clone(), site.rule);
            out.sites.entry(key).or_default().push(site.line);
        }
    }
    for lines in out.sites.values_mut() {
        lines.sort_unstable();
    }
    out
}

/// The test code of a tree: the layer gate's population and the sources of the support crates.
fn census_of<'t>(
    parts: &Parts,
    corpus: &'t Corpus,
    known: &mut Known<'t>,
) -> Result<(Census, Vec<String>), String> {
    let tracked = layer::tracked(corpus, "crates", &mut known.layer)?;
    let reached = layer::reach_of(
        &tracked.files,
        &tracked.tree,
        Some(&tracked.crates),
        &tracked.roots,
        &mut known.layer,
    )?;
    let mut paths: BTreeMap<String, bool> = BTreeMap::new();
    for module in tracked.files.keys() {
        let file = file_of(module);
        paths.insert(file.to_string(), file == module);
    }
    for krate in tracked.crates.iter().filter(|c| c.ends_with(SUPPORT)) {
        for path in corpus.under(&format!("{krate}/src")) {
            if path.ends_with(".rs") {
                paths.insert(path.to_string(), true);
            }
        }
    }
    let mut modelled = BTreeSet::new();
    for krate in &tracked.crates {
        let manifest = corpus
            .text(&format!("{krate}/Cargo.toml"))
            .map_err(|e| format!("{krate}: {e}"))?;
        if manifest.is_some_and(unmodeled_locks::builds_checker) {
            modelled.insert(krate.clone());
        }
    }
    // The hooks of a test in a product file, where a searched test runs through them.
    for krate in &modelled {
        for path in corpus.under(&format!("{krate}/src")) {
            if !path.ends_with(".rs") || paths.contains_key(&path) {
                continue;
            }
            let text = corpus.text(&path).map_err(|e| format!("{path}: {e}"))?;
            if text.is_some_and(|text| text.contains("sync::")) {
                paths.insert(path, false);
            }
        }
    }
    let mut reach: BTreeMap<&str, BTreeMap<String, Reach>> = BTreeMap::new();
    for (module, sources) in &reached {
        let of = Reach {
            threads: sources.contains(&"thread"),
            hosted: sources.contains(&"socket") || sources.contains(&"process"),
        };
        let file = reach.entry(file_of(module)).or_default();
        file.insert(module.clone(), of);
    }
    paths.remove(GUARD.0);
    let asked: Vec<(String, Asked)> = paths
        .into_iter()
        .map(|(path, whole)| {
            let asked = Asked {
                whole,
                modelled: modelled.contains(&layer::owner(&path, &tracked.crates)),
                reach: reach.remove(path.as_str()).unwrap_or_default(),
            };
            (path, asked)
        })
        .collect();
    let given = given(parts, corpus, &asked, &mut known.parsed);
    let mut found = census(given, &tracked.crates);
    // Every module of the layer gate is read here, or its sites would go unsaid.
    for module in tracked.files.keys() {
        // A support crate is read whole, its test modules in it.
        let support = layer::owner(module, &tracked.crates).ends_with(SUPPORT);
        if !support && !found.modules.contains(module) {
            found.unread.push(format!(
                "{module}: a test module of the layer gate this reader does not find"
            ));
        }
    }
    Ok((found, tracked.crates))
}

fn rule_of(name: &str) -> Option<(&'static str, &'static str)> {
    RULES.iter().copied().find(|(rule, _)| *rule == name)
}

fn listed(lines: &[usize]) -> String {
    let said: Vec<String> = lines.iter().take(12).map(ToString::to_string).collect();
    let more = lines.len().saturating_sub(said.len());
    match more {
        0 => said.join(", "),
        more => format!("{} and {more} more", said.join(", ")),
    }
}

/// The sites of a tree by crate and rule, each with its module.
fn by_crate<'s>(
    found: &'s Census,
    crates: &[String],
) -> BTreeMap<(String, &'static str), BTreeMap<&'s str, &'s [usize]>> {
    let mut out: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
    for ((module, rule), lines) in &found.sites {
        out.entry((layer::owner(module, crates), *rule))
            .or_default()
            .insert(module.as_str(), lines.as_slice());
    }
    out
}

/// Each crate and rule with more sites here than in the base, naming the modules that grew.
fn grown(here: (&Census, &[String]), base: (&Census, &[String])) -> Vec<String> {
    grown_rows(here, base)
        .into_iter()
        .map(|g| g.said.text)
        .collect()
}

/// A crate that has more sites of a rule than the tree before, and the modules that grew.
struct Grown {
    said: Found,
    modules: Vec<String>,
}

/// [`grown`], each keyed by its crate and rule, with the modules that grew.
fn grown_rows(here: (&Census, &[String]), base: (&Census, &[String])) -> Vec<Grown> {
    let had = by_crate(base.0, base.1);
    let none = BTreeMap::new();
    let mut out = Vec::new();
    for ((krate, rule), modules) in by_crate(here.0, here.1) {
        let before = had.get(&(krate.clone(), rule)).unwrap_or(&none);
        let sum = |of: &BTreeMap<&str, &[usize]>| of.values().map(|lines| lines.len()).sum();
        let (now, then): (usize, usize) = (sum(&modules), sum(before));
        if now <= then {
            continue;
        }
        let what = rule_of(rule).map_or("", |(_, what)| what);
        let (grew, places): (Vec<String>, Vec<String>) = modules
            .iter()
            .filter_map(|(module, lines)| {
                let had = before.get(module).map_or(0, |lines| lines.len());
                (lines.len() > had).then(|| {
                    let place = format!(
                        "`{module}` {} from {had}: line {}",
                        lines.len(),
                        listed(lines)
                    );
                    (module.to_string(), place)
                })
            })
            .unzip();
        out.push(Grown {
            said: Found {
                key: format!("{krate}:{rule}"),
                text: format!(
                    "{krate} has {now} site(s) of {rule}, {then} before: {what} ({})",
                    places.join("; ")
                ),
            },
            modules: grew,
        });
    }
    out
}

/// What `tree` has of the rule that `parent` did not: the growth of a crate's sites of a rule,
/// and a site of the system layer's place. A merge is charged only with the growth of a module it
/// combined: where both sides added sites, each of them is a growth over one parent that the other
/// has already.
fn between(
    tree: &Corpus,
    parent: &Corpus,
    moved: &Moved,
    merge: bool,
    parts: &Parts<'_>,
) -> Result<Vec<Found>, String> {
    let mut known = Known {
        layer: layer::Held::keeping(*parts),
        ..Known::default()
    };
    // The parent first: what it holds of a file is what most of this tree holds too.
    let (had, had_crates) =
        census_of(parts, parent, &mut known).map_err(|e| format!("a parent: {e}"))?;
    if !had.unread.is_empty() {
        return Err(format!(
            "a parent is not read whole: {}",
            had.unread.join("; ")
        ));
    }
    let (found, crates) = census_of(parts, tree, &mut known)?;
    if !found.unread.is_empty() {
        return Err(format!("not read whole: {}", found.unread.join("; ")));
    }
    let combined = |module: &String| moved.paths.contains(file_of(module));
    let mut out: Vec<Found> = grown_rows((&found, &crates), (&had, &had_crates))
        .into_iter()
        .filter(|g| !merge || g.modules.iter().any(combined))
        .map(|g| g.said)
        .collect();
    let stood: BTreeSet<String> = placed(&had, &had_crates).into_iter().collect();
    out.extend(
        placed(&found, &crates)
            .into_iter()
            .filter(|said| !stood.contains(said))
            .map(|text| Found {
                key: text.clone(),
                text,
            }),
    );
    Ok(out)
}

/// Each site of a module in a crate's place of the system layer (`layer::in_place`): there is none,
/// whatever the tree before had, so a file that moves there moves clean.
fn placed(found: &Census, crates: &[String]) -> Vec<String> {
    found
        .sites
        .iter()
        .filter(|((module, _), _)| layer::in_place(module, crates))
        .map(|((module, rule), lines)| {
            let what = rule_of(rule).map_or("", |(_, what)| what);
            format!(
                "`{module}` is of the system layer, which has no site, and has {} of {rule}: {what} \
                 (line {})",
                lines.len(),
                listed(lines)
            )
        })
        .collect()
}

fn failed(message: impl std::fmt::Display) -> Report {
    Report::refused(format!("host-test-rule: FAIL -- {message}"))
}

/// The reading of the tree, refused where it reads less than it was built to.
fn whole<'t>(
    parts: &Parts,
    corpus: &'t Corpus,
    known: &mut Known<'t>,
) -> Result<(Census, Vec<String>), Report> {
    let (found, crates) = census_of(parts, corpus, known).map_err(failed)?;
    if !found.unread.is_empty() {
        let mut report = failed(format!(
            "{} file(s) the grammar does not read, so no test of them is judged:",
            found.unread.len()
        ));
        for line in &found.unread {
            report.err(format!("  {line}"));
        }
        return Err(report);
    }
    if found.modules.len() < MIN_MODULES {
        return Err(failed(format!(
            "read {} test module(s), floor is {MIN_MODULES}: the gate lost its subject",
            found.modules.len()
        )));
    }
    Ok((found, crates))
}

/// The tree held to the place's rule, and counted against the tree it left `base` at where that is
/// named.
fn check(cx: &Context, base: Option<&str>) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return failed(e),
    };
    let before = match base.map(|named| base_tree::of(cx, named)).transpose() {
        Ok(before) => before,
        Err(e) => return failed(e),
    };
    let parts = cx.parts(GATE.name());
    let mut known = Known {
        layer: layer::Held::of(cx),
        ..Known::default()
    };
    let (found, crates) = match whole(&parts, corpus, &mut known) {
        Ok(found) => found,
        Err(report) => return report,
    };
    let total = |of: &Census| of.sites.values().map(Vec::len).sum::<usize>();
    let mut findings = placed(&found, &crates);
    let (more, counted) = match &before {
        None => (
            String::new(),
            "counted against no tree, which --base names".to_string(),
        ),
        Some((commit, tree)) => {
            let (had, had_crates) = match census_of(&parts, tree, &mut known) {
                Ok((had, _)) if !had.unread.is_empty() => {
                    return failed(format!(
                        "the base {commit} is not read whole: {}",
                        had.unread.join("; ")
                    ))
                }
                Ok(had) => had,
                Err(e) => return failed(format!("the base {commit}: {e}")),
            };
            findings.extend(grown((&found, &crates), (&had, &had_crates)));
            (
                format!(", or in more places than at {commit}"),
                format!("{} at {commit}; no crate has more of a rule", total(&had)),
            )
        }
    };
    let mut report = Report::default();
    if !findings.is_empty() {
        report.code = 1;
        report.err(format!(
            "host-test-rule: FAIL -- the tests wait on the host where the layer has no site{more}:"
        ));
        for finding in &findings {
            report.err(format!("  - {finding}"));
        }
        report.err(format!(
            "  A test waits on the host through `{}` of {} alone, for an event the code under test \
             says, and holds a wait that is its subject to its least length alone (`{LEAST}`); the \
             rule is docs/design/flake-zero.md section 5.4.",
            GUARD.1, GUARD.0
        ));
        return report;
    }
    report.out(format!(
        "host-test-rule: ok -- {} test module(s): {} site(s), {counted}",
        found.modules.len(),
        total(&found),
    ));
    report
}

/// The sites of each module and rule.
fn print_rows(parts: &Parts, corpus: &Corpus) -> Report {
    let (found, _) = match whole(parts, corpus, &mut Known::default()) {
        Ok(found) => found,
        Err(report) => return report,
    };
    let mut report = Report::default();
    report.out("path\trule\tsites");
    for ((path, rule), lines) in &found.sites {
        report.out(format!("{path}\t{rule}\t{}", lines.len()));
    }
    report
}

/// The test modules by crate and by what they are of the system layer, each with how many break no
/// rule and the sites of each rule in the rest: what is left to move, and where.
fn print_census(parts: &Parts, corpus: &Corpus) -> Report {
    let mut known = Known::default();
    let (found, crates) = match whole(parts, corpus, &mut known) {
        Ok(found) => found,
        Err(report) => return report,
    };
    let here = match layer::Reached::of(corpus, &mut known.layer) {
        Ok(here) => here,
        Err(e) => return failed(e),
    };
    let mut kinds: BTreeMap<&str, &str> = here.owed().map(|(path, _)| (path, "owed")).collect();
    kinds.extend(
        here.reach
            .keys()
            .filter(|path| layer::in_place(path, &crates))
            .map(|path| (path.as_str(), "placed")),
    );
    // Rows, rows with no site, and the sites of each rule.
    type Line = (usize, usize, [usize; RULES.len()]);
    let mut lines: BTreeMap<(String, &str), Line> = BTreeMap::new();
    let sites_of = |path: &str| {
        RULES.map(|(rule, _)| {
            let key = (path.to_string(), rule);
            found.sites.get(&key).map_or(0, Vec::len)
        })
    };
    let others: BTreeSet<&str> = found
        .sites
        .keys()
        .map(|(path, _)| path.as_str())
        .filter(|path| !kinds.contains_key(path))
        .collect();
    let modules = kinds
        .iter()
        .map(|(path, kind)| (*path, *kind))
        .chain(others.into_iter().map(|path| (path, "other")));
    for (path, kind) in modules {
        let counts = sites_of(path);
        let line = lines
            .entry((layer::owner(path, &crates), kind))
            .or_default();
        line.0 += 1;
        line.1 += usize::from(counts.iter().all(|n| *n == 0));
        for (sum, n) in line.2.iter_mut().zip(counts) {
            *sum += n;
        }
    }
    let mut report = Report::default();
    let rules: Vec<&str> = RULES.iter().map(|(rule, _)| *rule).collect();
    report.out(format!("crate\tkind\tmodules\tclean\t{}", rules.join("\t")));
    for ((krate, kind), (rows, clean, counts)) in &lines {
        let name = krate.strip_prefix("crates/").unwrap_or(krate);
        let counts: Vec<String> = counts.iter().map(ToString::to_string).collect();
        report.out(format!(
            "{name}\t{kind}\t{rows}\t{clean}\t{}",
            counts.join("\t")
        ));
    }
    report
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::flag(&["--selftest"], "selftest"),
    Arg::flag(&["--rows"], "rows").help("print the sites of each module and rule"),
    Arg::flag(&["--census"], "census").help(
        "print the modules owed a move and those placed, by crate, with the sites of each rule",
    ),
    base_tree::ARG,
])
.description(
    "a test on the host waits through one guard and judges no time, log line, port or order",
)
.groups(&[Group {
    dests: &["check", "selftest", "rows", "census"],
    required: true,
}]);

/// The gate.
pub struct HostTestRule;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &HostTestRule;

impl Gate for HostTestRule {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify host_test_rule_gate")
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

    /// What the push hook and the check before a submission ask, with the commit they name.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["--check", "--base", "HEAD"]]
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx, None)
    }

    fn change_from(
        &self,
        tree: &Corpus,
        parent: &Corpus,
        moved: &Moved,
        merge: bool,
        parts: &Parts<'_>,
    ) -> Option<Result<Vec<Found>, String>> {
        if !moved.paths.iter().any(|path| path.starts_with("crates/")) {
            return None;
        }
        Some(between(tree, parent, moved, merge, parts))
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = selftest_failures();
        let mut report = Report::default();
        for line in &failures {
            report.err(line);
        }
        let ok = failures.is_empty();
        report.out(format!(
            "host-test-rule selftest: {}",
            if ok { "OK" } else { "FAILED" }
        ));
        report.code = u8::from(!ok);
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let args = match CLI.parse(prog(self), argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        let read = if args.flag("rows") {
            print_rows
        } else if args.flag("census") {
            print_census
        } else {
            return check(cx, base_tree::named(&args));
        };
        match cx.corpus() {
            Ok(corpus) => read(&cx.parts(GATE.name()), corpus),
            Err(e) => failed(e),
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

/// The selftest's sources: what each line's sites are is in its comment, none where it has none.
const FIXTURE: [(&str, &str); 15] = [
    (
        "crates/a/tests/waits.rs",
        r#"use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command};
use std::sync::mpsc;
use std::thread::sleep as nap;
use std::time::{Duration, Instant as Clock, SystemTime};
use wz_host_test_support::stall::{lasted_at_least, until};

const D: Duration = Duration::from_secs(1);

#[test]
fn verdicts() {
    let by = Clock::now() + D; // clock
    let (tx, rx) = mpsc::channel::<u8>();
    assert!(Clock::now() < by, "late"); // verdict
    assert!(by.elapsed() < D && Clock::now() < by); // verdict
    let took = by.elapsed(); // clock
    assert!(took < D); // verdict
    assert_eq!(took.as_millis() < 5, true); // verdict
    assert!(tx.send(1).is_ok(), "{:?}", took);
    if Clock::now() > by { panic!("late") } // verdict
    if Clock::now() > by { nap(D) } // clock, sleep
    while rx.try_recv().is_err() && Clock::now() < by {} // verdict, order
    let got = rx.recv_timeout(D).is_ok(); // verdict
    assert!(rx.recv_timeout(D).is_err()); // verdict
    rx.recv_timeout(D).unwrap(); // verdict
    let _ = rx.recv_timeout(D); // wait
    rx.recv_timeout(D).ok(); // wait
    assert!(got);
}

#[test]
fn reads_and_sleeps() {
    let _ = SystemTime::now(); // clock
    std::thread::sleep(D); // sleep
    nap(D); // sleep
    println!("{:?}", Clock::now()); // clock
    odd!(a => std::thread::sleep(D)); // sleep
    odd!(a => rx.recv_timeout(D)); // verdict
    // std::thread::sleep(D)
    let _ = "std::thread::sleep(D)";
    let _ = |d: Duration| nap(d); // sleep
    let _ = std::cell::OnceCell::new().get_or_init(Clock::now); // clock
    let _: fn(Duration) = nap; // sleep
    odd!(a => at.get_or_init(Clock::now)); // clock
    odd!(a => at.get_or_init(clock));
}

#[test]
fn guarded() {
    let (tx, rx) = mpsc::channel::<u8>();
    let sender = std::thread::spawn(move || tx.send(1));
    until("the byte", || rx.try_recv().ok());
    until("the sender's end", || sender.is_finished());
    until("nothing", || rx.try_recv().is_err());
    until("a late look", || { nap(D); true }); // sleep
}

#[test]
fn lasted() {
    lasted_at_least("a sleep", D, || wz_host_sync::sleep_ms(1000));
    lasted_at_least("a park", D, || assert!(!parker.park_timeout_ns(1)));
    lasted_at_least("another's sleep", D, || std::thread::sleep(D)); // sleep
    lasted_at_least("a bounded wait", D, || assert!(rx.recv_timeout(D).is_err())); // verdict
    lasted_at_least("our timed wait", D, || while !changed.wait_for(&lock, 1) {});
    let ran_out = changed.wait_for(&lock, 1); // verdict
    while !changed.wait_for(&lock, 1) {} // verdict
    changed.wait_timeout_ms(held, 1); // wait
    lasted_at_least("an order", D, || std::thread::yield_now()); // order
    lasted_at_least("a clock", D, || { wz_host_sync::monotonic_ns(); }); // clock
    wz_host_sync::sleep_ms(1); // sleep
}

#[test]
fn order() {
    let sender = std::thread::spawn(|| ());
    assert!(!sender.is_finished()); // order
    std::thread::yield_now(); // order
    std::hint::spin_loop(); // order
}

#[tokio::test(start_paused = true)]
async fn paused() {
    let at = tokio::time::Instant::now();
    tokio::time::sleep(D).await;
    assert!(at.elapsed() >= D);
    std::thread::sleep(D); // sleep
}

#[tokio::test]
async fn unpaused() {
    tokio::time::sleep(D).await; // sleep
    tokio::time::timeout(D, async {}).await.unwrap(); // verdict
    let _ = tokio::time::timeout(D, async {}).await; // wait
}

fn log_of(mut child: Child) {
    for line in BufReader::new(child.stderr.take().unwrap()).lines() { // log
        drop(line);
    }
    let _ = "a\nb".lines().count();
}

fn logged(path: &str) -> String {
    loop {
        let text = std::fs::read_to_string(path).unwrap(); // log
        if text.contains("listening") {
            return text;
        }
        nap(D); // sleep
    }
}

fn whole(path: &str) -> String {
    for _ in 0..2 {
        let _ = std::fs::read_to_string(path);
    }
    let _ = Command::new("x").output();
    String::new()
}
"#,
    ),
    (
        "crates/a/tests/ports.rs",
        r#"use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener};
use wz_host_test_support::free_port;

fn picked() -> u16 {
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    held.local_addr().unwrap().port() // free-port
}

fn kept() -> (TcpListener, u16) {
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    (held, port)
}

fn dropped() -> u16 {
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    drop(held); // free-port
    port
}

#[test]
fn ports() {
    let _ = free_port(); // free-port
    let _ = TcpListener::bind("127.0.0.1:0").unwrap().local_addr(); // free-port
    let _ = TcpListener::bind("127.0.0.1:7447"); // port
    let _ = TcpListener::bind(("127.0.0.1", 7447)); // port
    let _ = TcpListener::bind(("127.0.0.1", 0));
    let _ = SocketAddr::from(([127, 0, 0, 1], 7447)); // port
    let _ = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 7447); // port
    let _ = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);
    let _ = "tcp/[::1]:7447"; // port
    let _ = format!("tcp/127.0.0.1:{}", 7447);
    let _ = "version 1.2.3.4, 7447";
    assert!(printed.contains("10.0.0.1:1111 -> 10.0.0.2:7447"));
    assert!(printed.contains(&dialled("127.0.0.1:7447"))); // port
}

#[test]
fn ports_of_its_own_network() {
    if wz_codegen_build::enter_network("multicast-loopback", &wz_codegen_build::libtest_name!(ports_of_its_own_network), &[]).ran_in_child() { return; }
    let _ = TcpListener::bind("127.0.0.1:7447");
}
"#,
    ),
    (
        "crates/a/src/lib.rs",
        r#"pub fn product() { std::thread::sleep(D) }
#[cfg(test)]
mod tests {
    use super::*;
    fn quiet() { product(); wait_a_while() } // helper
    fn wait_a_while() { std::thread::sleep(D) } // sleep
}
#[cfg(not(test))]
mod live {
    fn l() { std::thread::sleep(D) }
}
#[cfg(any(miri, clippy))]
mod interpreted {
    fn i() { std::thread::sleep(D) }
}
mod held {
    #[cfg(all(test, feature = "x"))]
    mod tests { fn t() { std::thread::sleep(D) } } // sleep
}
cfg_if! {
    if #[cfg(unix)] {
        #[cfg(test)]
        mod chosen { fn t() { std::thread::sleep(D) } } // sleep
    }
}
"#,
    ),
    (
        "crates/a/src/tests.rs",
        r#"mod child;
pub(crate) fn settle() -> bool { std::thread::sleep(D); true } // sleep
pub(crate) fn plain() -> bool { true }
pub(crate) struct Node;
impl Node {
    pub(crate) fn heard(&self) -> bool { self.at.elapsed() < D } // clock
    pub(crate) fn named(&self) -> bool { true }
}
"#,
    ),
    (
        "crates/a/src/tests/child.rs",
        r#"use super::{plain, settle, Node};
fn t(node: &Node, own: &Own) {
    assert!(settle()); // helper
    assert!(super::settle()); // helper
    assert!(plain());
    assert!(node.heard()); // helper
    assert!(node.named());
    assert!(own.settle());
    wz_shared_test_support::nap_for(1); // helper
}
"#,
    ),
    (
        "crates/a/tests/searched.rs",
        r#"use std::sync::{mpsc, Arc, Mutex as Held};
use wz_host_sync::model::check;
#[cfg(not(feature = "model"))]
mod host { use std::sync::RwLock; fn l() { let _ = RwLock::new(0); } }
mod inner { use super::Held; fn l() { let _ = Held::new(0); } } // unmodeled
mod own { use wz_host_sync::Mutex; fn l() { let _ = Mutex::new(0); } }
fn t() {
    check(|| ());
    check(|| {
        assert!(!changed.wait_for(&lock, 1));
        let _ = changed.wait_timeout_ms(held, 1);
        assert!(rx.recv_timeout(D).is_err()); // verdict
        fn own() { let _ = changed.wait_for(&lock, 1); } // wait
    });
    assert!(!changed.wait_for(&lock, 1)); // verdict
    let _ = Arc::new(Held::new(0)); // unmodeled
    let _ = mpsc::channel::<u8>(); // unmodeled
    { use std::sync::Barrier; let _ = Barrier::new(2); } // unmodeled
    let _ = Barrier::new(2);
}
"#,
    ),
    (
        "crates/m/src/engine.rs",
        r#"use std::sync::Mutex;
struct Session {
    #[cfg(test)]
    hook: Mutex<BTreeMap<u8, u8>>, // unmodeled
    other: Mutex<u8>,
}
#[cfg(test)]
type After = std::sync::Mutex<u8>; // unmodeled
#[cfg(all(test, not(feature = "model")))]
type Off = std::sync::Mutex<u8>;
#[cfg(test)]
mod tests { use super::*; fn t() { let _ = Mutex::new(0); } }
"#,
    ),
    // Two types of one name, one of which keeps a deadline of its own.
    (
        "crates/a/tests/it/bounded.rs",
        r#"pub struct Relay;
impl Relay {
    pub fn to(port: u16) -> Relay { std::thread::sleep(D); Relay } // sleep
    pub fn heard(&self) -> bool { self.at.elapsed() < D } // clock
}
fn t() { let _ = Relay::to(1); } // helper
"#,
    ),
    (
        "crates/a/tests/it/boundless.rs",
        r#"pub struct Relay;
impl Relay { pub fn to(port: u16) -> Relay { Relay } }
fn t() { assert!(Relay::to(1).heard()); }
"#,
    ),
    (
        "crates/a/tests/it/takes_bounded.rs",
        r#"use crate::bounded::Relay;
fn t() {
    let relay = Relay::to(1); // helper
    assert!(relay.heard()); // helper
}
"#,
    ),
    (
        "crates/a/tests/it/takes_boundless.rs",
        r#"use crate::boundless::Relay as Other;
use crate::boundless::Relay;
fn t() { assert!(Relay::to(1).heard() && Other::to(1).heard()); }
"#,
    ),
    (
        "crates/a/tests/it/takes_all.rs",
        r#"use super::boundless::*;
fn t() { let _ = Relay::to(1); }
fn u() { let _ = super::bounded::Relay::to(1); } // helper
"#,
    ),
    (
        "crates/a/tests/it/takes_from_nowhere.rs",
        r#"use crate::mounted::Relay;
fn t() { let _ = Relay::to(1); } // helper
"#,
    ),
    (
        "crates/wz-shared-test-support/src/lib.rs",
        "pub fn nap_for(ms: u64) { std::thread::sleep(D) } // sleep\n",
    ),
    (
        GUARD.0,
        "pub fn until() { while Instant::now() < by { std::thread::sleep(D) } }\n",
    ),
];

fn fixture_census(files: &[(&str, &str)]) -> Census {
    let crates = [
        "crates/a".to_string(),
        "crates/m".to_string(),
        "crates/wz-host-test-support".to_string(),
        "crates/wz-shared-test-support".to_string(),
    ];
    let (corpus, asked) = fixture_asked(files);
    let given = given(&Parts::none(), &corpus, &asked, &mut Parsed::new());
    census(given, &crates)
}

/// The fixture's files as a tree, and what is asked of each.
fn fixture_asked(files: &[(&str, &str)]) -> (Corpus, Vec<(String, Asked)>) {
    let asked = files.iter().filter(|(path, _)| *path != GUARD.0);
    let asked = asked.map(|(path, _)| {
        let product = ["crates/a/src/lib.rs", "crates/m/src/engine.rs"].contains(path);
        let asked = Asked {
            whole: !product,
            modelled: path.starts_with("crates/m/"),
            reach: BTreeMap::new(),
        };
        (path.to_string(), asked)
    });
    let asked = asked.collect();
    (Corpus::in_memory(files.iter().copied()), asked)
}

/// What the fixture's comments say its sites are: a file, a line and a rule, each as often as it is.
fn expected() -> Vec<(String, usize, &'static str)> {
    let mut want = Vec::new();
    for (path, text) in FIXTURE {
        for (n, line) in text.lines().enumerate() {
            let Some((_, said)) = line.rsplit_once(" // ") else {
                continue;
            };
            for rule in said.split(", ").filter_map(rule_of) {
                want.push((path.to_string(), n + 1, rule.0));
            }
        }
    }
    want.sort();
    want
}

fn found_in(census: &Census) -> Vec<(String, usize, &'static str)> {
    let mut got = Vec::new();
    for ((module, rule), lines) in &census.sites {
        got.extend(
            lines
                .iter()
                .map(|line| (file_of(module).to_string(), *line, *rule)),
        );
    }
    got.sort();
    got
}

/// The selftest's failure lines, in its order.
fn selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    let found = fixture_census(&FIXTURE);
    let (got, want) = (found_in(&found), expected());
    // Red when a site is missed, or one is found where the fixture says there is none.
    for missed in want.iter().filter(|site| !got.contains(site)) {
        failures.push(format!("selftest FAIL: not found: {missed:?}"));
    }
    for extra in got.iter().filter(|site| !want.contains(site)) {
        failures.push(format!("selftest FAIL: found where nothing is: {extra:?}"));
    }
    if got.len() != want.len() {
        failures.push(format!(
            "selftest FAIL: {} site(s) found, the fixture has {}",
            got.len(),
            want.len()
        ));
    }
    for (rule, _) in RULES {
        if !want.iter().any(|(_, _, held)| *held == rule) {
            failures.push(format!("selftest FAIL: the fixture has no site of {rule}"));
        }
    }
    if !found.unread.is_empty() {
        failures.push(format!("selftest FAIL: unread: {:?}", found.unread));
    }
    // Red when an address is a port of the host's in a module that reaches no host.
    let path = "crates/a/tests/parse.rs";
    let quiet = read_file(
        path,
        "fn t() { let _ = \"tcp/127.0.0.1:7447\"; t.is_finished(); }",
        &Asked {
            whole: true,
            modelled: false,
            reach: BTreeMap::from([(path.to_string(), Reach::default())]),
        },
    );
    if !matches!(&quiet, Ok(given) if given.modules.iter().all(|(_, r)| r.sites.is_empty())) {
        failures.push("selftest FAIL: a module that reaches no host has a site".to_string());
    }
    if fixture_census(&[("crates/a/tests/bad.rs", "fn (")])
        .unread
        .len()
        != 1
    {
        failures.push("selftest FAIL: a file the grammar refuses is not said unread".to_string());
    }
    failures.extend(grown_failures());
    failures.extend(placed_failures());
    failures
}

/// The place of the system layer has no site, and what lies beside it is no part of it.
fn placed_failures() -> Vec<String> {
    const CLEAN: &str = "fn t() { stall::until(\"the end\", || child.try_wait().unwrap()); }";
    const NAPS: &str = "fn t() { std::thread::sleep(D); }";
    let crates = ["crates/a".to_string()];
    let place = "crates/a/tests/system/files/a.rs";
    let mut failures = Vec::new();
    // Red when a clean module there, or a site outside it, is refused.
    for (path, text) in [
        (place, CLEAN),
        ("crates/a/tests/it/files/a.rs", NAPS),
        ("crates/a/tests/systems.rs", NAPS),
    ] {
        let found = placed(&fixture_census(&[(path, text)]), &crates);
        if !found.is_empty() {
            failures.push(format!("selftest FAIL: {path} is refused: {found:?}"));
        }
    }
    // Red when a site there passes because the tree before had it, in the crate or in the file.
    let found = placed(&fixture_census(&[(place, NAPS)]), &crates);
    let says = format!("`{place}` is of the system layer, which has no site, and has 1 of sleep");
    if !matches!(found.as_slice(), [one] if one.starts_with(&says)) {
        failures.push(format!(
            "selftest FAIL: a site in the place is not refused as {says:?} alone: {found:?}"
        ));
    }
    failures
}

/// The comparison of two trees: a crate's sites of a rule only fall.
fn grown_failures() -> Vec<String> {
    const ONE: &str = "fn t() { std::thread::sleep(D); }";
    const TWO: &str = "fn t() { std::thread::sleep(D); std::thread::sleep(D); }";
    const CLOCKED: &str = "fn t() { let _ = Instant::now(); }";
    let (a, b) = ("crates/a/tests/a.rs", "crates/a/tests/b.rs");
    let shared = "crates/wz-shared-test-support/src/a.rs";
    let crates = ["crates/a", "crates/wz-shared-test-support"].map(str::to_string);
    let of = |before: &[(&str, &str)], after: &[(&str, &str)]| {
        let (before, after) = (fixture_census(before), fixture_census(after));
        grown((&after, &crates), (&before, &crates))
    };
    let mut failures = Vec::new();
    // Red when a tree with no more sites of a rule in any crate is refused.
    for (what, before, after) in [
        ("the same tree", vec![(a, TWO)], vec![(a, TWO)]),
        ("a site taken out", vec![(a, TWO)], vec![(a, ONE)]),
        (
            "a module moved in its crate",
            vec![(a, ONE)],
            vec![(b, ONE)],
        ),
        ("a module split", vec![(a, TWO)], vec![(a, ONE), (b, ONE)]),
    ] {
        let found = of(&before, &after);
        if !found.is_empty() {
            failures.push(format!("selftest FAIL: {what} is refused: {found:?}"));
        }
    }
    // Red when one with more passes, or the module that grew is not named.
    for (what, before, after, says) in [
        (
            "a site added",
            vec![(a, ONE)],
            vec![(a, TWO)],
            "crates/a has 2 site(s) of sleep, 1 before",
        ),
        (
            "a new module",
            vec![(a, ONE)],
            vec![(a, ONE), (b, ONE)],
            "(`crates/a/tests/b.rs` 1 from 0: line 1)",
        ),
        (
            "another rule's site for one taken out",
            vec![(a, ONE)],
            vec![(a, CLOCKED)],
            "crates/a has 1 site(s) of clock, 0 before",
        ),
        (
            "a site moved to another crate",
            vec![(a, ONE)],
            vec![(shared, ONE)],
            "crates/wz-shared-test-support has 1 site(s) of sleep, 0 before",
        ),
    ] {
        let found = of(&before, &after);
        if !matches!(found.as_slice(), [one] if one.contains(says)) {
            failures.push(format!(
                "selftest FAIL: {what} is not refused as {says:?} alone: {found:?}"
            ));
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::counts::OfFiles;

    #[test]
    fn host_test_rule_finds_each_site_of_the_fixture_and_nothing_else() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
    }

    /// Red when a file is told, once kept, as other than a reading of it gives: each rule's sites,
    /// the helpers, the calls and the names.
    #[test]
    fn host_test_rule_tells_a_kept_file_as_it_reads_it() {
        let dir = wz_corpus::scratch::TempDir::new("wz-host-test-rule-").expect("a directory");
        let kept = OfFiles::at(dir.path.clone());
        let (corpus, asked) = fixture_asked(&FIXTURE);
        let read = |parts: &Parts| given(parts, &corpus, &asked, &mut Parsed::new());
        let fresh = read(&Parts::none());
        assert_eq!(fresh.len(), FIXTURE.len() - 1);
        for (path, given) in &fresh {
            let given: Result<&Given, &String> = given.as_ref().map(|given| &**given);
            let said = serde_json::to_string(&given).expect("a reading is written");
            let told: Result<Given, String> = serde_json::from_str(&said).expect("and read back");
            assert_eq!(told.as_ref(), given, "{path}");
        }
        assert_eq!(read(&kept.parts("g")), fresh);
        assert_eq!(read(&kept.parts("g")), fresh);
    }

    /// Red when what a file gave to one question is told of another: what its module may reach,
    /// whether all of it is test code, whether its crate can be built over the model checker; in the
    /// records and between two trees of one run.
    #[test]
    fn host_test_rule_reads_a_file_again_when_it_is_asked_another_thing() {
        let path = "crates/a/tests/parse.rs";
        let text = "fn t() { let _ = \"tcp/127.0.0.1:7447\"; }\n\
                    #[cfg(test)]\nstatic HOOK: std::sync::Mutex<u8> = std::sync::Mutex::new(0);\n";
        let corpus = Corpus::in_memory([(path, text)]);
        let dir = wz_corpus::scratch::TempDir::new("wz-host-test-rule-").expect("a directory");
        let kept = OfFiles::at(dir.path.clone());
        let of = |whole, modelled, reach: Option<Reach>| Asked {
            whole,
            modelled,
            reach: reach.map(|of| (path.to_string(), of)).into_iter().collect(),
        };
        let questions = [
            of(true, false, None),
            of(true, false, Some(Reach::default())),
            of(false, false, None),
            of(false, true, None),
        ];
        let fresh = questions
            .each_ref()
            .map(|asked| read_file(path, text, asked));
        for (n, one) in fresh.iter().enumerate() {
            assert!(one.is_ok(), "{one:?}");
            assert!(fresh[..n].iter().all(|other| other != one), "{one:?}");
        }
        let mut known = Parsed::new();
        // Two runs, told by the records, and one that reads four trees.
        for one_run in [false, false, true] {
            for (asked, fresh) in questions.iter().zip(&fresh) {
                let asked = [(path.to_string(), asked.clone())];
                let given = if one_run {
                    given(&Parts::none(), &corpus, &asked, &mut known)
                } else {
                    given(&kept.parts("g"), &corpus, &asked, &mut Parsed::new())
                };
                let [(_, Ok(given))] = &given[..] else {
                    panic!("{given:?}");
                };
                assert_eq!(Ok(&**given), fresh.as_ref());
            }
        }
    }

    #[test]
    fn host_test_rule_takes_one_form_at_a_time() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        assert_eq!(GATE.main(&cx, &[]).code, 2);
        let both = ["--check".to_string(), "--rows".to_string()];
        assert_eq!(GATE.main(&cx, &both).code, 2);
        assert_eq!(GATE.main(&cx, &["--selftest".to_string()]).code, 0);
        assert_eq!(GATE.name(), "host_test_rule_gate");
        assert!(GATE.wired());
    }
}
