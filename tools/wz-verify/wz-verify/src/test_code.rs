// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What test code takes of the host, read by the grammar (`syn`): the paths each function of a module
//! names, what the `use`s of the modules make of them, and what reaches a test through the functions it
//! calls.
//!
//! A source is an effect of the function that names it, and an effect reaches a caller as it does in
//! a type-and-effect system (Lucassen and Gifford, "Polymorphic effect systems", POPL 1988): what a
//! function reaches is what it names and what those it names reach, the least fixpoint over the
//! functions of a target (Kildall, "A unified approach to global program optimization", POPL 1973).
//! Two effects have a handler. The clock of the async runtime is the host's unless the function that
//! runs on it pauses it, and a thread started through a door of this workspace (`wz_host_sync`,
//! `wz_platform::os`) is scheduled by the host unless the model checker runs the scenario that starts
//! it. What is handed to a handler has the effect taken from it, and a function that hands its own
//! argument on to one is one. So those two are a test's, and no module's that only writes a helper
//! down; the others are a module's as soon as it names them.
//!
//! What it does not see: the type of a value, so a method is read by its name alone and a type
//! brings all its methods; what a macro's expansion makes, where its input is read as the
//! expressions, statements or items it is written as, and else by its tokens.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::str::FromStr;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};

use crate::gates::host_test_rule_gate::{aliases_of, globs_of, idents, Aliases};

/// A set of effects, one bit each: the sources in the order of [`NAMES`], then those below.
pub(crate) type Sources = u16;

/// A module's path from its target's root: `("crate", ..)`.
pub(crate) type ModPath = Vec<String>;

/// The sources a unit test module may not reach, by the bit of each.
pub(crate) const NAMES: [&str; 6] = ["clock", "socket", "thread", "random", "process", "global"];

pub(crate) const CLOCK: Sources = 1;
const SOCKET: Sources = 1 << 1;
pub(crate) const THREAD: Sources = 1 << 2;
const RANDOM: Sources = 1 << 3;
const PROCESS: Sources = 1 << 4;
const GLOBAL: Sources = 1 << 5;
const HOST: Sources = (1 << NAMES.len()) - 1;
/// The async runtime's clock: the host's where nothing pauses it.
const PACED: Sources = 1 << 6;
/// A thread of a door of this workspace: the host's where the model checker does not run it.
const SCHEDULED: Sources = 1 << 7;
/// It ends a test as failed by a word of its own. Of the module that writes it, and of none that
/// calls that one.
pub(crate) const VERDICT: Sources = 1 << 8;

/// What reaches a source, by the names that stand side by side in a path.
const PATHS: &[(Sources, &[&str])] = &[
    (CLOCK, &["Instant", "now"]),
    (CLOCK, &["SystemTime", "now"]),
    (CLOCK, &["thread", "sleep"]),
    (CLOCK, &["PosixClock"]),
    // The guard of the host's tests waits on the wall clock for the module that takes it.
    (CLOCK, &["wz_host_test_support", "stall"]),
    (SOCKET, &["PosixLinks"]),
    (SOCKET, &["host_links"]),
    (SOCKET, &["PosixTcpDial"]),
    // The shared test support's port pickers and binders: each binds a host socket to find or hold
    // a port, and a port it hands back is free only until another process takes it.
    (SOCKET, &["free_port"]),
    (SOCKET, &["refusing_port"]),
    (SOCKET, &["bind_unautoselected"]),
    (THREAD, &["thread", "spawn"]),
    (THREAD, &["thread", "Builder"]),
    (THREAD, &["thread", "scope"]),
    (THREAD, &["spawn_blocking"]),
    (THREAD, &["new_multi_thread"]),
    (SCHEDULED, &["spawn_fn"]),
    (SCHEDULED, &["spawn_on"]),
    (SCHEDULED, &["spawn_as"]),
    (SCHEDULED, &["spawn_sized_as"]),
    (SCHEDULED, &["spawn_attributed"]),
    (SCHEDULED, &["spawn_attributed_by"]),
    (SCHEDULED, &["std_thread", "spawn"]),
    (SCHEDULED, &["os", "spawn"]),
    (RANDOM, &["PosixEntropy"]),
    // What draws from the host, not the crate: a generator made from a seed the test names
    // (`StdRng::seed_from_u64`) draws the same in every run.
    (RANDOM, &["thread_rng"]),
    (RANDOM, &["rand", "random"]),
    (RANDOM, &["StdRng", "from_entropy"]),
    (RANDOM, &["OsRng"]),
    (RANDOM, &["getrandom"]),
    (PROCESS, &["Command", "new"]),
    // State every test of one process shares: libtest runs a binary's tests on threads of that
    // process, so a write here is read by whichever test the schedule puts after it.
    (GLOBAL, &["env", "set_var"]),
    (GLOBAL, &["env", "remove_var"]),
    (GLOBAL, &["set_current_dir"]),
    (VERDICT, &["process", "exit"]),
];

/// The host's socket types.
const SOCKETS: [&str; 6] = [
    "UdpSocket",
    "TcpListener",
    "TcpStream",
    "UnixStream",
    "UnixListener",
    "UnixDatagram",
];

/// The functions of the runtime's clock, by their names in `tokio::time`.
const RUNTIME_WAITS: [&str; 6] = [
    "sleep",
    "sleep_until",
    "timeout",
    "timeout_at",
    "interval",
    "interval_at",
];

/// Where the model checker is handed a scenario, in `wz_host_sync::model`.
const SEARCHES: [&str; 3] = ["check", "check_with", "simulate"];

/// What a path reaches by the names in it.
fn sources_of(path: &[String]) -> Sources {
    let has = |names: &[&str]| {
        path.windows(names.len())
            .any(|at| at.iter().zip(names).all(|(a, b)| a == b))
    };
    if let [first, second, third, ..] = path {
        if first == "tokio" && second == "time" {
            let waits = has(&["Instant", "now"]) || RUNTIME_WAITS.contains(&third.as_str());
            return if waits { PACED } else { 0 };
        }
    }
    let mut set = PATHS
        .iter()
        .filter(|(_, names)| has(names))
        .fold(0, |set: Sources, (source, _)| set | source);
    // A path through a type ends in its variant (`Framing::TcpStream`), and one through a module in
    // the host's type (`net::TcpStream`).
    let socket = path.iter().enumerate().any(|(at, name)| {
        let variant = at + 1 == path.len()
            && at > 0
            && path[at - 1].starts_with(|c: char| c.is_ascii_uppercase());
        SOCKETS.contains(&name.as_str()) && !variant
    });
    let router = path
        .windows(2)
        .any(|at| at[0] == "Router" && at[1].starts_with("start"));
    let raw = path.len() > 1 && path[0] == "socket2";
    if socket || router || raw {
        set |= SOCKET;
    }
    set
}

/// What an attribute says of the test it makes of its function.
#[derive(Clone, Copy, Default)]
pub(crate) struct Harness {
    /// It makes one: `#[test]`, or an attribute of that name (`#[tokio::test(..)]`).
    pub(crate) test: bool,
    /// The clock of its runtime starts paused.
    pub(crate) paused: bool,
    /// Its runtime has workers beside the test's own thread.
    workers: bool,
}

pub(crate) fn harness_of(meta: &syn::Meta) -> Harness {
    let mut harness = Harness {
        test: meta
            .path()
            .segments
            .last()
            .is_some_and(|last| last.ident == "test"),
        ..Harness::default()
    };
    let syn::Meta::List(list) = meta else {
        return harness;
    };
    let args = list.parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated);
    let (true, Ok(args)) = (harness.test, args) else {
        return harness;
    };
    for arg in &args {
        let syn::Meta::NameValue(said) = arg else {
            continue;
        };
        let syn::Expr::Lit(value) = &said.value else {
            continue;
        };
        match &value.lit {
            syn::Lit::Bool(on) if said.path.is_ident("start_paused") => harness.paused = on.value,
            syn::Lit::Str(name) if said.path.is_ident("flavor") => {
                harness.workers |= name.value() == "multi_thread";
            }
            _ => harness.workers |= said.path.is_ident("worker_threads"),
        }
    }
    harness
}

/// What the `use`s of a module, or of a function's body, bind.
#[derive(Default)]
struct Uses {
    /// The paths a name stands for: two where each is under a `cfg` of its own.
    names: HashMap<String, Vec<Vec<String>>>,
    globs: Vec<Vec<String>>,
}

/// A function, a type with the parts written in it, any other item, or a closure a `let` names.
/// Every index is one of its [`Scope`]'s nodes.
#[derive(Default)]
struct Node {
    /// The node it is written in: a function's or a closure's own is what it is called from.
    outer: Option<usize>,
    /// The name of a method.
    method: Option<String>,
    /// The type an `impl` block is of, as the block writes it.
    of: Option<Vec<String>>,
    /// The harness runs it.
    test: bool,
    /// It pauses the runtime's clock.
    paused: bool,
    /// The names of its arguments.
    params: HashSet<String>,
    uses: Uses,
    /// The nodes written in it that its text calls by a name.
    locals: HashMap<String, Vec<usize>>,
    /// Those that are a part of it whoever calls them: the methods of a type.
    parts: Vec<usize>,
    /// What it reaches by a word that is no path.
    said: Sources,
    paths: Vec<Named>,
    calls: Vec<Named>,
}

/// A path as it is written, and the call it is an argument of, by its place in the node's calls.
struct Named {
    path: Vec<String>,
    within: Option<usize>,
}

/// One module of a file: its first node is the module, whose locals are its items.
struct Scope {
    nodes: Vec<Node>,
}

/// What the grammar reads of a file or of an inline module of it: the modules in it, each by the
/// names of the inline modules that hold it and its own.
pub(crate) struct Code {
    scopes: BTreeMap<Vec<String>, Scope>,
}

impl Code {
    /// `text` as a file of items, or else as the statements a file another `include!`s holds; an error
    /// names the line the grammar stopped at.
    pub(crate) fn read(text: &str) -> Result<Self, String> {
        let mut code = Code {
            scopes: BTreeMap::new(),
        };
        let read = code.fill(text);
        proc_macro2::extra::invalidate_current_thread_spans();
        read.map(|()| code)
    }

    fn fill(&mut self, text: &str) -> Result<(), String> {
        let stopped = match syn::parse_file(text) {
            Ok(file) => {
                self.module(&file.items, &[]);
                return Ok(());
            }
            Err(e) => format!("line {}: {e}", e.span().start().line),
        };
        let tokens = TokenStream::from_str(text).map_err(|_| stopped.clone())?;
        let body = syn::Block::parse_within
            .parse2(tokens)
            .map_err(|_| stopped)?;
        self.loose(&[], |own| body.iter().for_each(|stmt| own.visit_stmt(stmt)));
        Ok(())
    }

    /// Code of no function's in the module `at`, which a test may be made of.
    fn loose(&mut self, at: &[String], read: impl FnOnce(&mut Reader)) {
        let node = Node {
            test: true,
            ..Node::default()
        };
        self.scope(at).reader().enter(node, read);
    }

    fn module(&mut self, items: &[syn::Item], at: &[String]) {
        self.scope(at);
        for item in items {
            match item {
                syn::Item::Mod(module) => {
                    if let Some((_, inner)) = &module.content {
                        let mut below = at.to_vec();
                        below.push(module.ident.to_string());
                        self.module(inner, &below);
                    }
                }
                syn::Item::Macro(call) if call.ident.is_none() => {
                    match syn::parse2::<syn::File>(call.mac.tokens.clone()) {
                        Ok(made) if !made.items.is_empty() => {
                            self.scope(at).reader().bang(&call.mac.path);
                            self.module(&made.items, at);
                        }
                        // What the macro makes of its input is not seen, and may be a test.
                        _ => self.loose(at, |own| own.visit_macro(&call.mac)),
                    }
                }
                item => self.scope(at).reader().visit_item(item),
            }
        }
    }

    fn scope(&mut self, at: &[String]) -> &mut Scope {
        self.scopes.entry(at.to_vec()).or_insert_with(|| Scope {
            nodes: vec![Node::default()],
        })
    }
}

impl Scope {
    fn reader(&mut self) -> Reader<'_> {
        Reader {
            scope: self,
            node: 0,
            within: None,
        }
    }
}

/// Reads the nodes of one module.
struct Reader<'s> {
    scope: &'s mut Scope,
    /// The node the visit is in.
    node: usize,
    /// The call of it the visit is in the arguments of.
    within: Option<usize>,
}

impl Reader<'_> {
    fn here(&mut self) -> &mut Node {
        &mut self.scope.nodes[self.node]
    }

    /// A node written in this one, with what `read` visits in it.
    fn enter(&mut self, node: Node, read: impl FnOnce(&mut Self)) -> usize {
        let at = self.scope.nodes.len();
        self.scope.nodes.push(Node {
            outer: Some(self.node),
            ..node
        });
        let held = (self.node, self.within.take());
        self.node = at;
        read(self);
        (self.node, self.within) = held;
        at
    }

    /// The node `at` by the name this one's text calls it by.
    fn named(&mut self, name: String, at: usize) {
        self.here().locals.entry(name).or_default().push(at);
    }

    fn function(
        &mut self,
        attrs: &[syn::Attribute],
        sig: &syn::Signature,
        block: &syn::Block,
        method: Option<String>,
    ) -> usize {
        let mut node = Node {
            // The program of a target with no harness is what its run runs.
            test: method.is_none() && sig.ident == "main",
            method,
            ..Node::default()
        };
        for harness in attrs.iter().map(|attr| harness_of(&attr.meta)) {
            node.test |= harness.test;
            node.paused |= harness.paused;
            if harness.workers {
                node.said |= THREAD;
            }
        }
        for input in &sig.inputs {
            if let syn::FnArg::Typed(input) = input {
                node.params.extend(bound(&input.pat));
            }
        }
        self.enter(node, |own| {
            own.visit_signature(sig);
            own.visit_block(block);
        })
    }

    fn path(&mut self, path: Vec<String>) {
        let within = self.within;
        self.here().paths.push(Named { path, within });
    }

    /// What `read` visits in the arguments of a call of `path`.
    fn call(&mut self, path: Vec<String>, read: impl FnOnce(&mut Self)) {
        let within = self.within;
        let calls = &mut self.here().calls;
        calls.push(Named { path, within });
        self.within = Some(calls.len() - 1);
        read(self);
        self.within = within;
    }

    /// A method, which only its name tells: of none that has a handler.
    fn method(&mut self, name: &str) {
        self.here().said |= sources_of(&[name.to_string()]) & HOST;
    }

    /// A macro's name, which is of no function's names. What it is is an item of the module's.
    fn bang(&mut self, path: &syn::Path) {
        self.macro_named(idents(path));
    }

    fn macro_named(&mut self, mut path: Vec<String>) {
        let Some(name) = path.last_mut() else {
            return;
        };
        let bare = name.strip_prefix("debug_").unwrap_or(name);
        let bare = bare.strip_prefix("prop_").unwrap_or(bare);
        if matches!(
            bare,
            "assert"
                | "assert_eq"
                | "assert_ne"
                | "assert_matches"
                | "panic"
                | "unreachable"
                | "todo"
                | "unimplemented"
        ) {
            self.here().said |= VERDICT;
            return;
        }
        name.push('!');
        self.path(path);
    }

    /// The input of a macro, as what it is written as.
    fn input(&mut self, tokens: TokenStream) {
        let args = Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
        if let Ok(file) = syn::parse2::<syn::File>(tokens.clone()) {
            file.items.iter().for_each(|item| self.visit_item(item));
        } else if let Ok(args) = args.parse2(tokens.clone()) {
            args.iter().for_each(|arg| self.visit_expr(arg));
        } else if let Ok(body) = syn::Block::parse_within.parse2(tokens.clone()) {
            body.iter().for_each(|stmt| self.visit_stmt(stmt));
        } else {
            self.tokens(tokens);
        }
    }

    /// Tokens no grammar of this reader's reads: the paths and the calls written in them.
    fn tokens(&mut self, tokens: TokenStream) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        let is = |at: usize, c: char| matches!(tokens.get(at), Some(TokenTree::Punct(p)) if p.as_char() == c);
        let group = |at: usize| match tokens.get(at) {
            Some(TokenTree::Group(group)) => Some(group),
            _ => None,
        };
        let mut at = 0;
        while let Some(token) = tokens.get(at) {
            let after = |c: char| at > 0 && is(at - 1, c);
            let (attribute, lifetime) = (after('#'), after('\''));
            let member = after('.') && !(at > 1 && is(at - 2, '.'));
            at += 1;
            let ident = match token {
                TokenTree::Ident(ident) if !lifetime => ident,
                TokenTree::Group(group) if attribute => {
                    if let Ok(meta) = syn::parse2::<syn::Meta>(group.stream()) {
                        let harness = harness_of(&meta);
                        self.here().test |= harness.test;
                        if harness.workers {
                            self.here().said |= THREAD;
                        }
                    }
                    continue;
                }
                TokenTree::Group(group) => {
                    self.tokens(group.stream());
                    continue;
                }
                _ => continue,
            };
            let mut path = vec![ident.to_string()];
            while is(at, ':') && is(at + 1, ':') {
                let Some(TokenTree::Ident(next)) = tokens.get(at + 2) else {
                    break;
                };
                path.push(next.to_string());
                at += 3;
            }
            let args = group(at).filter(|g| g.delimiter() == Delimiter::Parenthesis);
            if let Some(input) = group(at + 1).filter(|_| is(at, '!')) {
                at += 2;
                self.macro_named(path);
                self.input(input.stream());
            } else if member {
                if args.is_some() {
                    self.method(&path[0]);
                }
            } else if let Some(args) = args {
                at += 1;
                self.path(path.clone());
                self.call(path, |own| own.tokens(args.stream()));
            } else {
                let mutable =
                    matches!(tokens.get(at), Some(TokenTree::Ident(next)) if next == "mut");
                if path[0] == "static" && mutable {
                    self.here().said |= GLOBAL;
                }
                self.path(path);
            }
        }
    }
}

/// The name a pattern binds, where it is one name.
fn bound(pat: &syn::Pat) -> Option<String> {
    match pat {
        syn::Pat::Ident(name) => Some(name.ident.to_string()),
        syn::Pat::Type(typed) => bound(&typed.pat),
        _ => None,
    }
}

/// Whether an argument is the word `true`.
fn is_true(expr: &syn::Expr) -> bool {
    matches!(expr, syn::Expr::Lit(lit) if matches!(&lit.lit, syn::Lit::Bool(on) if on.value))
}

impl<'ast> Visit<'ast> for Reader<'_> {
    // An attribute is of the item's node ([`harness_of`]), and a visibility names no item.
    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {}
    fn visit_visibility(&mut self, _: &'ast syn::Visibility) {}

    fn visit_item(&mut self, item: &'ast syn::Item) {
        let name = match item {
            syn::Item::Fn(f) => {
                let at = self.function(&f.attrs, &f.sig, &f.block, None);
                return self.named(f.sig.ident.to_string(), at);
            }
            syn::Item::Use(u) => {
                let mut bound = Aliases::new();
                aliases_of(&u.tree, &mut Vec::new(), &mut bound);
                let uses = &mut self.here().uses;
                globs_of(&u.tree, &mut Vec::new(), &mut uses.globs);
                for (name, path) in &bound {
                    let named = uses.names.entry(name.clone()).or_default();
                    named.push(path.clone());
                }
                return bound.into_values().for_each(|path| self.path(path));
            }
            syn::Item::ExternCrate(krate) => {
                let named = krate.rename.as_ref().map_or(&krate.ident, |(_, name)| name);
                let named = named.to_string();
                let names = &mut self.here().uses.names;
                let paths = names.entry(named).or_default();
                return paths.push(vec![krate.ident.to_string()]);
            }
            syn::Item::Impl(block) => {
                let of = match &*block.self_ty {
                    syn::Type::Path(of) => Some(idents(&of.path)),
                    syn::Type::Reference(of) => match &*of.elem {
                        syn::Type::Path(of) => Some(idents(&of.path)),
                        _ => None,
                    },
                    _ => None,
                };
                let node = Node {
                    of,
                    ..Node::default()
                };
                self.enter(node, |own| visit::visit_item_impl(own, block));
                return;
            }
            syn::Item::Macro(rules) => match &rules.ident {
                Some(name) => {
                    let tokens = rules.mac.tokens.clone();
                    let at = self.enter(Node::default(), |own| own.tokens(tokens));
                    return self.named(format!("{name}!"), at);
                }
                None => return self.visit_macro(&rules.mac),
            },
            syn::Item::Const(i) => &i.ident,
            syn::Item::Enum(i) => &i.ident,
            syn::Item::Static(i) => &i.ident,
            syn::Item::Struct(i) => &i.ident,
            syn::Item::Trait(i) => &i.ident,
            syn::Item::Type(i) => &i.ident,
            syn::Item::Union(i) => &i.ident,
            item => return visit::visit_item(self, item),
        };
        let at = self.enter(Node::default(), |own| visit::visit_item(own, item));
        self.named(name.to_string(), at);
    }

    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        let name = Some(f.sig.ident.to_string());
        let at = self.function(&f.attrs, &f.sig, &f.block, name);
        self.here().parts.push(at);
    }

    fn visit_trait_item_fn(&mut self, f: &'ast syn::TraitItemFn) {
        let Some(block) = &f.default else {
            return self.visit_signature(&f.sig);
        };
        let name = Some(f.sig.ident.to_string());
        let at = self.function(&f.attrs, &f.sig, block, name);
        self.here().parts.push(at);
    }

    fn visit_static_mutability(&mut self, mutability: &'ast syn::StaticMutability) {
        if matches!(mutability, syn::StaticMutability::Mut(_)) {
            self.here().said |= GLOBAL;
        }
    }

    /// A closure a `let` names is a function of the body's, called where it is named.
    fn visit_local(&mut self, local: &'ast syn::Local) {
        let made = local.init.as_ref().map(|init| &*init.expr);
        match (bound(&local.pat), made) {
            (Some(name), Some(syn::Expr::Closure(closure))) => {
                let node = Node::default();
                let at = self.enter(node, |own| visit::visit_expr_closure(own, closure));
                self.named(name, at);
            }
            _ => visit::visit_local(self, local),
        }
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        self.visit_expr(&call.func);
        match &*call.func {
            syn::Expr::Path(func) => self.call(idents(&func.path), |own| {
                call.args.iter().for_each(|arg| own.visit_expr(arg));
            }),
            _ => call.args.iter().for_each(|arg| self.visit_expr(arg)),
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let name = call.method.to_string();
        self.method(&name);
        match (name.as_str(), &*call.receiver) {
            ("start_paused", _) if call.args.iter().any(is_true) => self.here().paused = true,
            ("elapsed", syn::Expr::Path(of)) => {
                let since = of.path.segments.last();
                if since.is_some_and(|last| last.ident == "UNIX_EPOCH") {
                    self.here().said |= CLOCK;
                }
            }
            _ => {}
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.path(idents(path));
        visit::visit_path(self, path);
    }

    fn visit_macro(&mut self, call: &'ast syn::Macro) {
        self.bang(&call.path);
        self.input(call.tokens.clone());
    }
}

/// Marks beside the sources a path out of the modules read has: it pauses the runtime's clock, lets
/// it go again, or hands its call's arguments to the model checker.
const PAUSES: Sources = 1 << 9;
const RESUMES: Sources = 1 << 10;
const SEARCHED: Sources = 1 << 11;
const MARKS: Sources = PAUSES | RESUMES | SEARCHED;

/// What a path out of the modules read says of itself.
fn told(path: &[String]) -> Sources {
    let clock = |last: &str| matches!(path, [tokio, time, name] if tokio == "tokio" && time == "time" && name == last);
    let mut set = sources_of(path);
    if clock("pause") {
        set |= PAUSES;
    }
    if clock("resume") {
        set |= RESUMES;
    }
    if searches(path) {
        set |= SEARCHED;
    }
    set
}

/// What a path means where it is written: what it reaches out of the modules read, and what of them
/// it may be.
#[derive(Clone, Default)]
struct Meaning {
    outside: Sources,
    /// Each an item of a module read, or a part of a body, with what the path goes on to name of it.
    nodes: Vec<(usize, Option<String>)>,
}

/// Where a path leads, a name at a time.
#[derive(Clone, PartialEq)]
enum Place {
    /// A module of the target.
    Room(usize),
    /// An item, and the first name past it.
    Node(usize, Option<String>),
    /// Out of the modules read, by this path.
    Outside(Vec<String>),
}

/// A module of a target: one read, or one that only holds such.
#[derive(Default)]
struct Room {
    path: ModPath,
    outer: Option<usize>,
    below: HashMap<String, usize>,
    /// The first node of each scope that is this module.
    roots: Vec<usize>,
    /// The modules whose names it takes whole.
    taken: Vec<usize>,
    /// What else it takes the names of whole, itself or through a module of `taken`: what is there is
    /// not read, so a name nothing answers may be of any.
    unread: Vec<Place>,
}

/// A node of a target, where it is.
struct Spot<'c> {
    node: &'c Node,
    /// The module of the caller's it is written in.
    module: usize,
    room: usize,
    /// Where the nodes of its scope start.
    base: usize,
}

/// What each name asked of a room on the way to one path is there. A name asked again before it is
/// answered, by a `use` that leads back to itself, is nothing yet.
type Asked = HashMap<(usize, String), Vec<Place>>;

fn add<T: PartialEq>(to: &mut Vec<T>, more: impl IntoIterator<Item = T>) {
    for one in more {
        if !to.contains(&one) {
            to.push(one);
        }
    }
}

/// The modules read together, by the names they have for each other.
///
/// A name is looked up as the language does it: an item of the module, then what a `use` binds, then
/// what the modules have of it whose names a `use` takes whole. Which modules those are is the least
/// fixpoint over the target, found once before any path is read, so no path is ever led through the
/// path of a `use` that takes names whole.
struct Graph<'c> {
    spots: Vec<Spot<'c>>,
    /// The root of the target is the first.
    rooms: Vec<Room>,
    meant: RefCell<HashMap<(usize, &'c [String]), Meaning>>,
}

impl<'c> Graph<'c> {
    fn of(modules: &[(&ModPath, &'c Code)]) -> Self {
        let mut graph = Graph {
            spots: Vec::new(),
            rooms: vec![Room {
                path: vec!["crate".to_string()],
                ..Room::default()
            }],
            meant: RefCell::default(),
        };
        for (module, (place, code)) in modules.iter().enumerate() {
            for (chain, scope) in &code.scopes {
                let room = graph.room(place[1..].iter().chain(chain));
                let base = graph.spots.len();
                graph.rooms[room].roots.push(base);
                graph.spots.extend(scope.nodes.iter().map(|node| Spot {
                    node,
                    module,
                    room,
                    base,
                }));
            }
        }
        graph.settle();
        graph
    }

    /// The module `names` lead to from the target's root.
    fn room<'n>(&mut self, names: impl Iterator<Item = &'n String>) -> usize {
        let mut at = 0;
        for name in names {
            at = match self.rooms[at].below.get(name) {
                Some(below) => *below,
                None => {
                    let below = self.rooms.len();
                    let mut path = self.rooms[at].path.clone();
                    path.push(name.clone());
                    self.rooms.push(Room {
                        path,
                        outer: Some(at),
                        ..Room::default()
                    });
                    self.rooms[at].below.insert(name.clone(), below);
                    below
                }
            };
        }
        at
    }

    /// Finds what each module takes the names of whole. A module found may answer the path of
    /// another `use`, which only adds to what that one finds. What is not read is taken from the last
    /// round alone, since an earlier one may not have had the module that is.
    fn settle(&mut self) {
        let mut unread: Vec<Vec<Place>> = Vec::new();
        let mut changed = true;
        while changed {
            changed = false;
            unread.clear();
            for room in 0..self.rooms.len() {
                let mut whole = (Vec::new(), Vec::new());
                for root in &self.rooms[room].roots {
                    self.whole(room, &self.spots[*root].node.uses, &mut whole);
                }
                let had = self.rooms[room].taken.len();
                add(&mut self.rooms[room].taken, whole.0);
                changed |= self.rooms[room].taken.len() > had;
                unread.push(whole.1);
            }
        }
        for room in 0..self.rooms.len() {
            let mut through = vec![room];
            let mut at = 0;
            while let Some(one) = through.get(at) {
                let taken = &self.rooms[*one].taken;
                at += 1;
                add(&mut through, taken.iter().copied());
            }
            let mut all = Vec::new();
            for one in through {
                add(&mut all, unread[one].iter().cloned());
            }
            self.rooms[room].unread = all;
        }
    }

    /// The modules whose names `uses`, written in `room`, take whole, and what else they do.
    fn whole(&self, room: usize, uses: &Uses, (rooms, unread): &mut (Vec<usize>, Vec<Place>)) {
        for path in &uses.globs {
            for place in self.lead(room, path, &mut Asked::new()) {
                match place {
                    Place::Room(taken) => add(rooms, [taken]),
                    place => add(unread, [place]),
                }
            }
        }
    }

    /// The nodes `n` is written in, itself first and its module's last.
    fn around(&self, n: usize) -> impl Iterator<Item = usize> + use<'_, 'c> {
        let base = self.spots[n].base;
        std::iter::successors(Some(n), move |at| {
            self.spots[*at].node.outer.map(|outer| base + outer)
        })
    }

    /// The function of `n`'s or around it that takes `path` as an argument by that name.
    fn takes(&self, n: usize, path: &[String]) -> Option<usize> {
        let [name] = path else {
            return None;
        };
        for at in self.around(n) {
            let node = self.spots[at].node;
            if node.params.contains(name) {
                return Some(at);
            }
            if node.locals.contains_key(name) {
                return None;
            }
        }
        None
    }

    /// What `path` means in the node `n`.
    fn meaning(&self, n: usize, path: &'c [String]) -> Meaning {
        let Some((head, rest)) = path.split_first() else {
            return Meaning::default();
        };
        let Spot { room, base, .. } = self.spots[n];
        let mut places = Vec::new();
        for around in self.around(n).take_while(|around| *around != base) {
            let node = self.spots[around].node;
            if let Some(locals) = node.locals.get(head) {
                let own = locals.iter().map(|local| Place::Node(base + local, None));
                return self.meaning_of(own.collect(), rest);
            }
            // An argument is a value: a path that goes on past the name is of a module or a type.
            if rest.is_empty() && node.params.contains(head) {
                return Meaning::default();
            }
            let mut whole = (Vec::new(), Vec::new());
            self.whole(room, &node.uses, &mut whole);
            let (rooms, unread) = whole;
            let found = self.used(room, &node.uses, &rooms, head, &mut Asked::new());
            if !found.is_empty() {
                add(&mut places, found);
                return self.meaning_of(places, rest);
            }
            let through = rooms.iter().flat_map(|room| &self.rooms[*room].unread);
            let unread = unread.iter().chain(through);
            add(&mut places, unread.map(|of| past(of.clone(), head)));
        }
        let mut meaning = self.meaning_of(places, rest);
        let key = (room, path);
        let known = self.meant.borrow().get(&key).cloned();
        let of_room = known.unwrap_or_else(|| {
            let mut places = self.lead(room, path, &mut Asked::new());
            // A macro is named by the modules below the one that writes it down.
            let mut outer = self.rooms[room].outer.filter(|_| head.ends_with('!'));
            while let Some(at) = outer {
                if places.iter().any(|place| matches!(place, Place::Node(..))) {
                    break;
                }
                add(&mut places, self.named(at, head, &mut Asked::new()));
                outer = self.rooms[at].outer;
            }
            let meant = self.meaning_of(places, &[]);
            self.meant.borrow_mut().insert(key, meant.clone());
            meant
        });
        meaning.outside |= of_room.outside;
        add(&mut meaning.nodes, of_room.nodes);
        meaning
    }

    /// What `places` are, each with the names `rest` past it.
    fn meaning_of(&self, mut places: Vec<Place>, rest: &[String]) -> Meaning {
        let mut asked = Asked::new();
        for name in rest {
            places = self.step(places, name, &mut asked);
        }
        let mut meaning = Meaning::default();
        for place in places {
            match place {
                Place::Room(_) => {}
                Place::Node(node, named) => meaning.nodes.push((node, named)),
                Place::Outside(path) => meaning.outside |= told(&path),
            }
        }
        meaning
    }

    /// Where `path`, written in the module `room`, leads.
    fn lead(&self, room: usize, path: &[String], asked: &mut Asked) -> Vec<Place> {
        let mut base = None;
        let mut rest = path;
        while let Some((head, after)) = rest.split_first() {
            let from = base.unwrap_or(room);
            base = Some(match head.as_str() {
                "crate" => 0,
                "self" => from,
                "super" => self.rooms[from].outer.unwrap_or(0),
                _ => break,
            });
            rest = after;
        }
        let mut places = match (base, rest.split_first()) {
            (Some(base), _) => vec![Place::Room(base)],
            (None, Some((head, after))) => {
                rest = after;
                self.ask(room, &[], head, asked)
            }
            (None, None) => Vec::new(),
        };
        for name in rest {
            places = self.step(places, name, asked);
        }
        places
    }

    /// Where `name` leads from each of `places`.
    fn step(&self, places: Vec<Place>, name: &str, asked: &mut Asked) -> Vec<Place> {
        let mut out = Vec::new();
        for place in places {
            match place {
                Place::Room(room) => {
                    let found = self.ask(room, &self.rooms[room].path, name, asked);
                    add(&mut out, found);
                }
                place => add(&mut out, [past(place, name)]),
            }
        }
        out
    }

    /// What `name` is in `room`, or, where nothing answers it, all it may be: `said` with it, by
    /// which the path came here, and what each crate has of it whose names the module takes whole.
    fn ask(&self, room: usize, said: &[String], name: &str, asked: &mut Asked) -> Vec<Place> {
        let found = self.named(room, name, asked);
        if !found.is_empty() {
            return found;
        }
        let mut out = vec![past(Place::Outside(said.to_vec()), name)];
        let unread = self.rooms[room].unread.iter();
        add(&mut out, unread.map(|of| past(of.clone(), name)));
        out
    }

    /// What answers `name` in `room`; nothing where nothing read does.
    fn named(&self, room: usize, name: &str, asked: &mut Asked) -> Vec<Place> {
        let Room {
            below,
            roots,
            taken,
            ..
        } = &self.rooms[room];
        let mut out = Vec::new();
        for base in roots {
            let locals = self.spots[*base].node.locals.get(name);
            let nodes = locals.into_iter().flatten();
            out.extend(nodes.map(|local| Place::Node(base + local, None)));
        }
        if !out.is_empty() {
            return out;
        }
        if let Some(below) = below.get(name) {
            return vec![Place::Room(*below)];
        }
        let key = (room, name.to_string());
        if let Some(answered) = asked.get(&key) {
            return answered.clone();
        }
        asked.insert(key.clone(), Vec::new());
        for base in roots {
            let uses = &self.spots[*base].node.uses;
            add(&mut out, self.used(room, uses, taken, name, asked));
        }
        asked.insert(key, out.clone());
        out
    }

    /// What `uses`, written in the module `room`, have of `name`: what one binds it to, or what the
    /// modules `taken` have, whose names they take whole.
    fn used(
        &self,
        room: usize,
        uses: &Uses,
        taken: &[usize],
        name: &str,
        asked: &mut Asked,
    ) -> Vec<Place> {
        let mut out = Vec::new();
        match uses.names.get(name) {
            Some(bound) => {
                for path in bound {
                    // `extern crate std`, `use tokio`: the name of the crate itself.
                    if path.len() == 1 && path[0] == *name {
                        add(&mut out, [Place::Outside(path.clone())]);
                    } else {
                        add(&mut out, self.lead(room, path, asked));
                    }
                }
            }
            None => {
                for taken in taken {
                    add(&mut out, self.named(*taken, name, asked));
                }
            }
        }
        out
    }
}

/// `name` past a place that is no module read. An item is named with the first name past it alone.
fn past(place: Place, name: &str) -> Place {
    match place {
        Place::Outside(mut path) => {
            path.push(name.to_string());
            Place::Outside(path)
        }
        Place::Node(node, None) => Place::Node(node, Some(name.to_string())),
        place => place,
    }
}

/// A node that names another, in the arguments of the call `within`.
#[derive(PartialEq)]
struct Edge {
    from: usize,
    to: usize,
    within: Option<usize>,
}

/// Whether a path hands its call's arguments to the model checker.
fn searches(path: &[String]) -> bool {
    path.windows(2)
        .any(|at| at[0] == "model" && SEARCHES.contains(&at[1].as_str()))
}

/// What each of `modules`, read together and each at its path, reaches of [`NAMES`], in their
/// order, with [`VERDICT`] where it writes one.
pub(crate) fn reached(modules: &[(&ModPath, &Code)]) -> Vec<Sources> {
    let graph = Graph::of(modules);
    let count = graph.spots.len();
    let mut edges: Vec<Edge> = Vec::new();
    // The nodes that are a part of each: a type's impl blocks, and the methods of both.
    let mut parts: Vec<Vec<usize>> = Vec::with_capacity(count);
    for spot in &graph.spots {
        parts.push(
            spot.node
                .parts
                .iter()
                .map(|part| spot.base + part)
                .collect(),
        );
    }
    for (n, spot) in graph.spots.iter().enumerate() {
        let Some(of) = &spot.node.of else {
            continue;
        };
        for (of, _) in graph.meaning(n, of).nodes {
            parts[of].push(n);
        }
    }
    let whole = |from: usize, to: &usize| Edge {
        from,
        to: *to,
        within: None,
    };
    for (n, of) in parts.iter().enumerate() {
        edges.extend(of.iter().map(|part| whole(n, part)));
    }

    // What each node names out of the modules read, whether it pauses the runtime's clock, and the
    // arguments of a function a call takes.
    let mut named: Vec<Vec<(Sources, Option<usize>)>> = Vec::with_capacity(count);
    let mut paused: Vec<bool> = Vec::with_capacity(count);
    let mut handed: Vec<Edge> = Vec::new();
    for (n, spot) in graph.spots.iter().enumerate() {
        let mut reaches = Vec::new();
        let mut near: Vec<Edge> = Vec::new();
        let (mut stops, mut resumes) = (spot.node.paused, false);
        for Named { path, within } in &spot.node.paths {
            if let Some(owner) = graph.takes(n, path) {
                handed.push(Edge {
                    from: n,
                    to: owner,
                    within: *within,
                });
                continue;
            }
            let within = *within;
            let Meaning { outside, nodes } = graph.meaning(n, path);
            stops |= outside & PAUSES != 0;
            resumes |= outside & RESUMES != 0;
            if outside & !MARKS != 0 {
                add(&mut reaches, [(outside & !MARKS, within)]);
            }
            let to = nodes.into_iter().map(|(to, _)| Edge {
                from: n,
                to,
                within,
            });
            add(&mut near, to);
        }
        edges.extend(near);
        named.push(reaches);
        paused.push(stops && !resumes);
    }

    // The functions each call may be of. A path that goes on past a type is of its method.
    let mut called: Vec<Vec<(Sources, Vec<usize>)>> = Vec::with_capacity(count);
    // The calls a function makes of its own argument: by the node it is the argument of.
    let mut runs: Vec<Edge> = Vec::new();
    for (n, spot) in graph.spots.iter().enumerate() {
        for Named { path, within } in &spot.node.calls {
            if let Some(owner) = graph.takes(n, path) {
                runs.push(Edge {
                    from: n,
                    to: owner,
                    within: *within,
                });
            }
        }
        let of = spot.node.calls.iter().map(|call| {
            let Meaning { outside, nodes } = graph.meaning(n, &call.path);
            let own = match outside & SEARCHED {
                0 => 0,
                _ => SCHEDULED,
            };
            let mut to = Vec::new();
            for (node, method) in nodes {
                let Some(method) = method else {
                    to.push(node);
                    continue;
                };
                let blocks = parts[node].iter().flat_map(|part| &parts[*part]);
                let methods = parts[node].iter().chain(blocks);
                let is = |m: &&usize| graph.spots[**m].node.method.as_ref() == Some(&method);
                to.extend(methods.filter(is));
            }
            (own, to)
        });
        called.push(of.collect());
    }
    let taken = |n: usize, within: Option<usize>, handles: &[Sources]| -> Sources {
        let calls = &graph.spots[n].node.calls;
        let around = std::iter::successors(within, |call| calls[*call].within);
        around.fold(if paused[n] { PACED } else { 0 }, |set, call| {
            let (own, to) = &called[n][call];
            to.iter().fold(set | own, |set, to| set | handles[*to])
        })
    };
    // What each function takes from its arguments: what a handler they are handed to does, or its own
    // paused clock, and nothing of an argument it also runs outside of one.
    let mut open: Vec<Sources> = vec![0; count];
    let handles = loop {
        let mut handles: Vec<Sources> = vec![0; count];
        let mut changed = true;
        while changed {
            changed = false;
            for Edge { from, to, within } in &handed {
                let more = taken(*from, *within, &handles) & !handles[*to] & !open[*to];
                changed |= more != 0;
                handles[*to] |= more;
            }
        }
        let mut settled = true;
        for Edge { from, to, within } in &runs {
            let more = handles[*to] & !taken(*from, *within, &handles);
            settled &= more == 0;
            open[*to] |= more;
        }
        if settled {
            break handles;
        }
    };

    let mut reach: Vec<Sources> = Vec::with_capacity(count);
    for (n, spot) in graph.spots.iter().enumerate() {
        reach.push(named[n].iter().fold(spot.node.said, |set, (of, within)| {
            set | (of & !taken(n, *within, &handles))
        }));
    }
    let edges: Vec<(usize, usize, Sources)> = edges
        .iter()
        .map(|edge| {
            let kept = !(taken(edge.from, edge.within, &handles) | VERDICT);
            (edge.from, edge.to, kept)
        })
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for (from, to, kept) in &edges {
            let more = reach[*to] & kept & !reach[*from];
            changed |= more != 0;
            reach[*from] |= more;
        }
    }

    let mut out: Vec<Sources> = vec![0; modules.len()];
    for (n, spot) in graph.spots.iter().enumerate() {
        let mut own = reach[n] & (HOST | VERDICT);
        if spot.node.test && reach[n] & PACED != 0 {
            own |= CLOCK;
        }
        if spot.node.test && reach[n] & SCHEDULED != 0 {
            own |= THREAD;
        }
        out[spot.module] |= own;
    }
    out
}
