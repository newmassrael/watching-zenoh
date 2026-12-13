// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! What a python text names, read by its syntax (`lane_digest`'s `python_refs`, `py_options`,
//! `call_modes` and the reachability they narrow to). Every walk is the tree's `ast.walk` order or
//! the explicit stack order of the Python, so lists come out in the same order.

use indexmap::IndexMap;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;
use wz_corpus::ast::{BinOpKind, CmpOp, Ctx, Id, Tree, C, K};
use wz_corpus::py;
use wz_corpus::pyparse;
use wz_corpus::pyre::{self, Re};
use wz_corpus::pytok::{self, Tok};
use wz_corpus::shell::executed;

/// A set of names, or None for "every one" / "cannot be read".
pub type Names = Option<BTreeSet<String>>;

fn re(cell: &'static OnceLock<Re>, pattern: &str) -> &'static Re {
    cell.get_or_init(|| Re::new(pattern, pyre::NONE))
}

/// `_PATH`: a path of two or more names; not the directory a wildcard follows, which is a glob
/// ([`glob_word_re`]).
pub fn path_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_.-]+)+(?![A-Za-z0-9_.-]|/[*?])",
    )
}

/// `_DIR_WORD`: a directory written as one name and a slash (`out/`): a path [`path_re`] does
/// not read, no name or wildcard following its slash; not the tail of a longer path, nor of a
/// variable.
pub fn dir_word_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"(?<![A-Za-z0-9_./${}-])([A-Za-z0-9_.-]+)/(?![A-Za-z0-9_.*?-])",
    )
}

/// `_GLOB_WORD`: a path with a wildcard, under a root variable or not (`deploy/*.json`): read as
/// the files it matches, never as the directory before its wildcard.
pub fn glob_word_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"(?<![A-Za-z0-9_./*?${}-])((?:\$\{?[A-Za-z_]\w*\}?/)?[A-Za-z0-9_.*?-]*(?:/[A-Za-z0-9_.*?-]*)+)",
    )
}

/// `_globs`: the paths of `text` with a wildcard ([`glob_word_re`]). One of wildcards alone names
/// nothing: it is a regex's, a comment's bounds or a shell's `${path##*/}`, and as a glob it would
/// be every file of the tree.
pub fn globs(text: &str) -> Vec<pyre::Caps<'_>> {
    glob_word_re()
        .finditer(text)
        .into_iter()
        .filter(|m| m.g(1).contains(['*', '?']) && m.g(1).chars().any(py::is_alnum))
        .collect()
}

pub fn sibling_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"(?<![A-Za-z0-9_.-])([A-Za-z0-9_.-]+\.(?:sh|bash|py|tcl|json|toml|tsv|txt|yaml|yml|cfg|conf|pin))\b",
    )
}

pub fn root_vars_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"^(?:\$\{?(?:ROOT|REPO|repo|root|PWD|REPO_ROOT|repo_root)\}?/|\./)+",
    )
}

/// `_quoted`: one flag for each byte of a shell text, set where bash reads it inside quotes
/// ('...', "...", $'...'). A comment that starts a word ends at its line; a heredoc body is read
/// as code, which keeps every name in it a name.
pub fn quoted(body: &str) -> Vec<bool> {
    let bytes = body.as_bytes();
    let n = bytes.len();
    let mut mask = vec![false; n];
    let mut quote: u8 = 0;
    let mut i = 0;
    while i < n {
        let c = bytes[i];
        if quote != 0 {
            mask[i] = true;
            if c == b'\\' && quote != b'\'' && i + 1 < n {
                mask[i + 1] = true;
                i += 2;
                continue;
            }
            let close = if quote == b'$' { b'\'' } else { quote };
            if c == close {
                quote = 0;
            }
        } else if c == b'\\' {
            i += 2;
            continue;
        } else if c == b'\'' {
            quote = if i > 0 && bytes[i - 1] == b'$' {
                b'$'
            } else {
                b'\''
            };
        } else if c == b'"' {
            quote = b'"';
        } else if c == b'#' && (i == 0 || b" \t\n;|&(".contains(&bytes[i - 1])) {
            i = body[i..].find('\n').map_or(n, |nl| i + nl);
            continue;
        }
        i += 1;
    }
    mask
}

/// `_escaped`: whether the name found at byte `at` follows a backslash that is part of the
/// string, as a pattern's does. In a python string's value the backslash is always there; in a
/// shell text only inside quotes, since an unquoted backslash is removed.
pub fn escaped(text: &str, at: usize, shell: bool) -> bool {
    if at == 0 || text.as_bytes()[at - 1] != b'\\' {
        return false;
    }
    !shell || quoted(text)[at]
}

fn spawn_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r#"subprocess|sys\.executable|os\.exec|["'](?:bash|sh|python3?)["']"#,
    )
}

fn interpreter_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"(?:.*/)?python(?:3(?:\.\d+)?)?")
}

fn command_start_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"(?:^|[;&|(]|\bexec|\bthen|\bdo|\belse)\s*$")
}

/// `PyRefs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PyRefs {
    /// the top-level modules it imports
    pub imports: Vec<String>,
    /// (a path-like string of its code, whether the line it is on starts a program)
    pub found: Vec<(String, bool)>,
    /// each argv list that starts with "cargo": its subcommand ("?" when computed), and the words
    /// after "cargo" that say what it builds, or None when a computed word may say it
    /// ([`cargo_argv`])
    pub cargo: Vec<(String, Option<Vec<String>>)>,
    /// an argv list naming run-ci.sh and --layer
    pub runs_lane: bool,
    /// for each module imported, the top-level names of it the code uses (None: unreadable)
    pub uses: IndexMap<String, Names>,
    /// each read of the environment a program's key does not hold ([`environ_reads`])
    pub environ: Vec<String>,
    /// each item of `found` whose value no reached code of this text reads ([`Reads`]): it,
    /// and the conditions under which another text reads it (none: nothing reads it). `found`
    /// is what the code reached spells, read or not.
    pub unread: Vec<(String, bool, Conds)>,
    /// of each module this text imports and each name of it the code uses, whether the value
    /// the name holds, or the function returns, is read here, and if not, under what
    pub imports_read: Vec<(String, String, bool, Conds)>,
    /// of each top-level function the code reaches, each named parameter: (its function, its
    /// position or None, its name, whether a value given to it is read, and if not, under what)
    pub params: Vec<(String, Option<usize>, String, bool, Conds)>,
}

/// `PyOptions`: what of a script's command line its call sites decide, as they spell it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PyOptions {
    /// each option string of a `store_true` option of argparse -> its dest
    pub flags: IndexMap<String, String>,
    /// the option strings that take exactly one value
    pub valued: BTreeSet<String>,
    /// the words the script tests its command line for ([`CommandLine`]): a run is given
    /// [`WORD_DEST`] and the word where its command line holds the word itself
    pub words: BTreeSet<String>,
    /// the argparse dests only a word of the command line sets, whose tests a run decides
    pub word_dests: BTreeSet<String>,
}

/// `_WORD_DEST`: the prefix of the dest a word of the command line gives a run ([`call_modes`],
/// [`CommandLine`]): a name no `store_true` dest can be.
pub const WORD_DEST: &str = "word:";

/// Cargo subcommands that read the package graph and build nothing.
pub const CARGO_READS: [&str; 7] = [
    "metadata",
    "tree",
    "locate-project",
    "pkgid",
    "verify-project",
    "read-manifest",
    "vendor",
];
/// Cargo words that ask cargo about itself.
pub const CARGO_ASKS: [&str; 5] = ["-V", "--version", "version", "-vV", "--list"];
const DYNAMIC_CALLS: [&str; 5] = ["globals", "vars", "eval", "exec", "__import__"];
const NO_VALUE: [&str; 7] = [
    "store_true",
    "store_false",
    "store_const",
    "append_const",
    "count",
    "help",
    "version",
];
/// The argparse calls that parse a command line: given no list, the script's own.
const PARSES: [&str; 4] = [
    "parse_args",
    "parse_known_args",
    "parse_intermixed_args",
    "parse_known_intermixed_args",
];
/// What calls a function, or reads or sets a name, by a name no code spells: a script whose code
/// holds one ([`code_of`]) is read whole.
const UNREAD_MODES: [&str; 6] = [
    "__dict__",
    "vars(",
    "globals()",
    "sys.modules",
    "eval(",
    "exec(",
];
/// What sets an option of argparse by a way no call site shows: a script whose code holds one has
/// no argparse option a call site decides.
const UNREAD_OPTIONS: [&str; 4] = [
    "set_defaults",
    "fromfile_prefix_chars",
    "Namespace(",
    "setattr(",
];
/// `_spelled_re`: a word of `words` as a name of its own, not the end of a longer one
/// (`warn_reexec(`).
fn spelled_re(words: &[&str]) -> Re {
    let alternatives: Vec<String> = words
        .iter()
        .map(|w| format!(r"(?<!\w){}", pyre::escape(w)))
        .collect();
    Re::new(&alternatives.join("|"), pyre::NONE)
}
/// `_UNREAD_MODE`.
fn unread_mode_re() -> &'static Re {
    static CELL: OnceLock<Re> = OnceLock::new();
    CELL.get_or_init(|| spelled_re(&UNREAD_MODES))
}
/// `_UNREAD_OPTION`.
fn unread_option_re() -> &'static Re {
    static CELL: OnceLock<Re> = OnceLock::new();
    CELL.get_or_init(|| spelled_re(&UNREAD_OPTIONS))
}
/// `_code_of`: `text` with each comment and each string but an f-string blanked, line ends as LF:
/// what a search for a word its code spells reads. A string the code hands on (to `python -c`, a
/// message) and a comment call nothing, and a call that runs a string's text in this process is
/// itself a word the search finds (`eval(`, `exec(`). An f-string is kept whole, strings and
/// comments in its fields too, since those fields are code. The text itself when the tokenizer
/// refuses it.
fn code_of(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let (Ok(tokens), Ok(comments)) = (pytok::tokenize(&text), pytok::comments(&text)) else {
        return text;
    };
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    // A token's column counts UTF-8 bytes, a comment's characters.
    let byte = |line: u32, col: u32| starts[line as usize - 1] + col as usize;
    let char_byte = |line: u32, col: u32| {
        let start = starts[line as usize - 1];
        text[start..]
            .char_indices()
            .nth(col as usize)
            .map_or(text.len(), |(at, _)| start + at)
    };
    let fstrings: Vec<(usize, usize)> = tokens
        .iter()
        .filter(|t| matches!(t.tok, Tok::FStr(_)))
        .map(|t| {
            (
                byte(t.span.line, t.span.col),
                byte(t.span.end_line, t.span.end_col),
            )
        })
        .collect();
    let mut blanked: Vec<(usize, usize)> = tokens
        .iter()
        .filter(|t| matches!(t.tok, Tok::Str { .. }))
        .map(|t| {
            (
                byte(t.span.line, t.span.col),
                byte(t.span.end_line, t.span.end_col),
            )
        })
        .collect();
    blanked.extend(
        comments
            .iter()
            .map(|c| (char_byte(c.start.0, c.start.1), char_byte(c.end.0, c.end.1)))
            .filter(|&(from, _)| !fstrings.iter().any(|&(s, e)| s <= from && from < e)),
    );
    let mut out = text.into_bytes();
    for (from, to) in blanked {
        out[from..to].fill(b' ');
    }
    String::from_utf8(out).expect("blanking whole literals and comments keeps the text UTF-8")
}

/// Builtins that read a list they are handed and keep no hold of it.
const LIST_READERS: [&str; 11] = [
    "len",
    "list",
    "tuple",
    "set",
    "frozenset",
    "sorted",
    "reversed",
    "enumerate",
    "iter",
    "any",
    "all",
];
/// Methods of a list that read it and change nothing.
const LIST_READ_METHODS: [&str; 3] = ["index", "count", "copy"];
/// What may stand in the word a script's name ends, backed over to find the word's start.
const WORD_TAIL: &str = "_./${}-\"'";

fn is_def(t: &Tree, id: Id) -> bool {
    matches!(t.kind(id), K::FunctionDef { .. })
}

fn def_name(t: &Tree, id: Id) -> Option<&str> {
    match t.kind(id) {
        K::FunctionDef { name, .. } | K::ClassDef { name, .. } => Some(name),
        _ => None,
    }
}

/// Whether the node's line (1-based) is a line of `lines` that starts a program.
fn line_runs(t: &Tree, id: Id, lines: &[&str]) -> bool {
    let n = t.line(id) as usize;
    0 < n && n <= lines.len() && spawn_re().search(lines[n - 1]).is_some()
}

fn div_segments(t: &Tree, node: Id, consumed: &mut HashSet<Id>) -> Vec<String> {
    let mut segs: Vec<String> = Vec::new();
    let mut node = node;
    while let K::BinOp {
        left,
        op: wz_corpus::ast::BinOpKind::Div,
        right,
    } = t.kind(node)
    {
        let Some(s) = t.const_str(*right) else { break };
        consumed.insert(node);
        segs.insert(0, s.to_string());
        node = *left;
    }
    if let Some(s) = t.const_str(node) {
        segs.insert(0, s.to_string());
    }
    segs
}

fn word(t: &Tree, e: Id, consts: &IndexMap<String, String>) -> Option<String> {
    if let Some(s) = t.const_str(e) {
        return Some(s.to_string());
    }
    t.name_id(e).and_then(|n| consts.get(n)).cloned()
}

/// `_CARGO_HOW`: options of a cargo call whose value says how the call builds and not what: a
/// computed value of one leaves the packages the call's other words name.
pub const CARGO_HOW: &[&str] = &[
    "--features",
    "-F",
    "--target",
    "--target-dir",
    "--profile",
    "--message-format",
    "--color",
    "-j",
    "--jobs",
    "--bin",
    "--example",
    "--test",
    "--bench",
];

/// `_leading`: the literal text an f-string starts with, or None for anything else.
fn leading(t: &Tree, e: Id) -> Option<&str> {
    match t.kind(e) {
        K::JoinedStr(values) => values.first().and_then(|&v| t.const_str(v)),
        _ => None,
    }
}

/// `_cargo_argv`: (the subcommand, the words after "cargo" that say what the call builds, or
/// None when a computed word may say it) of a list whose first string literal is "cargo"; the
/// list is an argv only where its value can reach a call (`Flow`). A computed word is left out
/// where what cargo builds does not depend on it: a toolchain before the subcommand, the value of
/// an option of [`CARGO_HOW`] (left out with its option), such an option and its value in one
/// word, or a word after `--`, which the program built is given. Anywhere else it may be any
/// option, a package or a manifest among them, and so may anything before "cargo".
pub fn cargo_argv(
    t: &Tree,
    elts: &[Id],
    consts: &IndexMap<String, String>,
) -> Option<(String, Option<Vec<String>>)> {
    let first = elts.iter().position(|&e| t.const_str(e).is_some())?;
    if t.const_str(elts[first]) != Some("cargo") {
        return None;
    }
    let tail = &elts[first + 1..];
    let rest: Vec<Option<String>> = tail.iter().map(|&e| word(t, e, consts)).collect();
    let mut sub = "?".to_string();
    for (&e, w) in tail.iter().zip(&rest) {
        if let Some(w) = w {
            if w.starts_with('+') {
                continue;
            }
            sub = w.clone();
        } else if leading(t, e).is_some_and(|s| s.starts_with('+')) {
            continue;
        }
        break;
    }
    let mut words: Vec<String> = Vec::new();
    let mut told = first == 0;
    for (i, (&e, w)) in tail.iter().zip(&rest).enumerate() {
        let lead = leading(t, e).unwrap_or("");
        let joined_how = lead
            .split_once('=')
            .is_some_and(|(opt, _)| CARGO_HOW.contains(&opt));
        let toolchain = lead.starts_with('+') && words.iter().all(|w| w.starts_with('+'));
        if let Some(w) = w {
            words.push(w.clone());
        } else if words.iter().any(|w| w == "--") || joined_how || toolchain {
            continue;
        } else if !matches!(t.kind(e), K::Starred { .. })
            && i > 0
            && rest[i - 1].as_deref().is_some_and(|opt| {
                CARGO_HOW.contains(&opt) && words.last().map(String::as_str) == Some(opt)
            })
        {
            words.pop();
        } else {
            told = false;
            break;
        }
    }
    Some((sub, told.then_some(words)))
}

/// `_FLOW_DEPTH`: how many containers deep `Flow` follows a value before it takes it to reach
/// a call.
const FLOW_DEPTH: usize = 8;

/// `_SCOPES`: the nodes that open a scope of names.
fn opens_scope(t: &Tree, id: Id) -> bool {
    matches!(
        t.kind(id),
        K::Module { .. } | K::FunctionDef { .. } | K::Lambda { .. } | K::ClassDef { .. }
    )
}

/// One step of a value's flow: the nodes it goes on to, each with its depth; None when it can
/// reach a call there.
type Steps = Option<Vec<(Id, usize)>>;

/// `_Flow`: where the value of an expression of a module can go, read by its syntax and the
/// scopes of its names. A value reaches a call when it can become an argument of one, or when it
/// is returned, yielded, kept in an attribute or an item, or passed by a way not followed here.
struct Flow<'a> {
    t: &'a Tree,
    parents: HashMap<Id, Id>,
    /// the scope around each node but the module
    scope: HashMap<Id, Id>,
    local: HashMap<Id, HashSet<String>>,
    globals: HashMap<Id, HashSet<String>>,
    /// the loads of each name, by the scope whose binding they read
    loads: HashMap<(Id, String), Vec<Id>>,
}

impl<'a> Flow<'a> {
    fn new(t: &'a Tree) -> Self {
        let walked = t.walk(t.root);
        let mut parents: HashMap<Id, Id> = HashMap::new();
        let mut scope: HashMap<Id, Id> = HashMap::new();
        for &node in &walked {
            let around = if opens_scope(t, node) {
                node
            } else {
                scope.get(&node).copied().unwrap_or(t.root)
            };
            for child in t.children(node) {
                parents.insert(child, node);
                scope.insert(child, around);
            }
        }
        let mut local: HashMap<Id, HashSet<String>> = HashMap::new();
        let mut declared: HashMap<Id, HashSet<String>> = HashMap::new();
        let mut globals: HashMap<Id, HashSet<String>> = HashMap::new();
        for &node in &walked {
            let Some(&around) = scope.get(&node) else {
                continue;
            };
            match t.kind(node) {
                K::Global(names) => {
                    declared
                        .entry(around)
                        .or_default()
                        .extend(names.iter().cloned());
                    globals
                        .entry(around)
                        .or_default()
                        .extend(names.iter().cloned());
                }
                K::Nonlocal(names) => {
                    declared
                        .entry(around)
                        .or_default()
                        .extend(names.iter().cloned());
                }
                _ => local
                    .entry(around)
                    .or_default()
                    .extend(bound_names(t, node)),
            }
        }
        for (around, names) in local.iter_mut() {
            if let Some(gone) = declared.get(around) {
                names.retain(|n| !gone.contains(n));
            }
        }
        let mut flow = Flow {
            t,
            parents,
            scope,
            local,
            globals,
            loads: HashMap::new(),
        };
        let mut loads: HashMap<(Id, String), Vec<Id>> = HashMap::new();
        for &node in &walked {
            if let K::Name { id, ctx } = t.kind(node) {
                if *ctx == Ctx::Load {
                    loads
                        .entry((flow.resolve(node, id), id.clone()))
                        .or_default()
                        .push(node);
                }
            }
        }
        flow.loads = loads;
        flow
    }

    /// `_Flow.resolve`: the scope whose binding of `name` the name at `node` is.
    fn resolve(&self, node: Id, name: &str) -> Id {
        let root = self.t.root;
        let mut here = self.scope.get(&node).copied().unwrap_or(root);
        let mut inner = true;
        while here != root {
            if self.globals.get(&here).is_some_and(|g| g.contains(name)) {
                return root;
            }
            if (inner || !matches!(self.t.kind(here), K::ClassDef { .. }))
                && self.local.get(&here).is_some_and(|l| l.contains(name))
            {
                return here;
            }
            here = self.scope.get(&here).copied().unwrap_or(root);
            inner = false;
        }
        here
    }

    /// `_Flow.reaches_call`: whether the value of `start` can reach a call.
    fn reaches_call(&self, start: Id) -> bool {
        let mut todo: Vec<(Id, usize)> = vec![(start, 0)];
        let mut seen: HashSet<(Id, usize)> = HashSet::new();
        while let Some((node, depth)) = todo.pop() {
            if !seen.insert((node, depth)) {
                continue;
            }
            if depth > FLOW_DEPTH {
                return true;
            }
            match self.step(node, self.parents.get(&node).copied(), depth) {
                Some(next) => todo.extend(next),
                None => return true,
            }
        }
        false
    }

    /// `_Flow._step`: where the value of `x`, held `depth` containers deep, goes in its parent.
    fn step(&self, x: Id, p: Option<Id>, depth: usize) -> Steps {
        let t = self.t;
        let p = p?;
        match t.kind(p) {
            K::Call { func, .. } => (*func == x).then(Vec::new),
            K::Starred { .. } | K::BoolOp { .. } => Some(vec![(p, depth)]),
            K::IfExp { test, .. } => Some(if *test == x { vec![] } else { vec![(p, depth)] }),
            K::BinOp { op, .. } => {
                matches!(op, BinOpKind::Add | BinOpKind::Mult).then(|| vec![(p, depth)])
            }
            K::List { .. } | K::Tuple { .. } | K::Set(_) => {
                let spread = matches!(t.kind(x), K::Starred { .. });
                Some(vec![(p, if spread { depth } else { depth + 1 })])
            }
            K::Dict { keys, values } => {
                let spread = keys.iter().zip(values).any(|(k, &v)| k.is_none() && v == x);
                Some(vec![(p, if spread { depth } else { depth + 1 })])
            }
            K::ListComp { .. }
            | K::SetComp { .. }
            | K::GeneratorExp { .. }
            | K::DictComp { .. } => Some(vec![(p, depth + 1)]),
            K::Comprehension { target, iter, .. } => {
                if *iter == x {
                    self.iterated(*target, depth)
                } else {
                    Some(vec![])
                }
            }
            K::For { target, iter, .. } => {
                if *iter == x {
                    self.iterated(*target, depth)
                } else {
                    None
                }
            }
            K::Subscript { value, slice, .. } => {
                if *value != x {
                    Some(vec![])
                } else if matches!(t.kind(*slice), K::Slice { .. }) {
                    Some(vec![(p, depth)])
                } else if depth > 0 {
                    Some(vec![(p, depth - 1)])
                } else {
                    Some(vec![])
                }
            }
            K::Compare { .. }
            | K::UnaryOp { .. }
            | K::FormattedValue { .. }
            | K::Expr(_)
            | K::If { .. }
            | K::While { .. }
            | K::Assert { .. } => Some(vec![]),
            K::NamedExpr { target, .. } => {
                let mut out = vec![(p, depth)];
                out.extend(self.stored(*target, depth)?);
                Some(out)
            }
            K::Assign { targets, value } => {
                if *value != x {
                    return Some(vec![]);
                }
                let mut out = Vec::new();
                for &target in targets {
                    out.extend(self.stored(target, depth)?);
                }
                Some(out)
            }
            K::AnnAssign { target, value, .. } => {
                if *value != Some(x) {
                    Some(vec![])
                } else {
                    self.stored(*target, depth)
                }
            }
            K::AugAssign { target, value, .. } => {
                if *value != x {
                    Some(vec![])
                } else {
                    self.stored(*target, depth)
                }
            }
            _ => None,
        }
    }

    /// `_Flow._iterated`: a loop over a value `depth` deep binds `target` to each item; the
    /// items of an argv are its words.
    fn iterated(&self, target: Id, depth: usize) -> Steps {
        if depth == 0 {
            Some(vec![])
        } else {
            self.stored(target, depth - 1)
        }
    }

    /// `_Flow._stored`: the loads of what `target` binds to a value `depth` deep; None when it
    /// keeps the value in an attribute or an item.
    fn stored(&self, target: Id, depth: usize) -> Steps {
        match self.t.kind(target) {
            K::Name { id, .. } => Some(
                self.loads
                    .get(&(self.resolve(target, id), id.clone()))
                    .map(|found| found.iter().map(|&n| (n, depth)).collect())
                    .unwrap_or_default(),
            ),
            K::Tuple { elts, .. } | K::List { elts, .. } => {
                let mut out = Vec::new();
                for &e in elts {
                    if let K::Starred { value, .. } = self.t.kind(e) {
                        out.extend(self.stored(*value, depth)?);
                    } else if depth > 0 {
                        out.extend(self.stored(e, depth - 1)?);
                    }
                }
                Some(out)
            }
            _ => None,
        }
    }
}

/// A parameter a value is given at: its position, or the name of a keyword.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    Pos(usize),
    Name(String),
}

/// `Cond`: a condition under which a value a module holds is read from the tree, decided by
/// other texts ([`Reads`]): `Export(name)`, the module's importers read what its top-level
/// `name` holds or returns; `Call(module, function, slot)`, `function` of the imported `module`
/// reads what its parameter at `slot` is given.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cond {
    Export(String),
    Call(String, String, Slot),
}

/// The conditions under which a value is read, any one of which reads it.
pub type Conds = BTreeSet<Cond>;

/// `_PURE_BUILTINS`: builtins that read nothing and give a value that may hold what they are given.
const PURE_BUILTINS: [&str; 48] = [
    "len",
    "sorted",
    "set",
    "frozenset",
    "list",
    "tuple",
    "dict",
    "str",
    "repr",
    "print",
    "any",
    "all",
    "isinstance",
    "issubclass",
    "min",
    "max",
    "sum",
    "enumerate",
    "zip",
    "reversed",
    "bool",
    "int",
    "float",
    "hash",
    "id",
    "type",
    "range",
    "abs",
    "round",
    "format",
    "iter",
    "next",
    "ord",
    "chr",
    "ascii",
    "divmod",
    "bytes",
    "bytearray",
    "slice",
    "object",
    "super",
    "callable",
    "hex",
    "oct",
    "bin",
    "pow",
    "complex",
    "memoryview",
];
const PATH_PURE: [&str; 11] = [
    "join",
    "normpath",
    "basename",
    "dirname",
    "splitext",
    "split",
    "relpath",
    "commonpath",
    "commonprefix",
    "isabs",
    "normcase",
];

/// `_PURE_MODULES`: the standard modules whose functions read no file: what they give may hold
/// what they are given. None for a module not named; Some(None) where every attribute is so;
/// Some(Some(names)) where those are.
fn pure_module(module: &str) -> Option<Option<&'static [&'static str]>> {
    const EVERY: [&str; 32] = [
        "re",
        "json",
        "tomllib",
        "fnmatch",
        "shlex",
        "textwrap",
        "hashlib",
        "difflib",
        "string",
        "itertools",
        "collections",
        "dataclasses",
        "typing",
        "math",
        "operator",
        "base64",
        "binascii",
        "struct",
        "ast",
        "enum",
        "copy",
        "html",
        "unicodedata",
        "decimal",
        "fractions",
        "statistics",
        "bisect",
        "heapq",
        "types",
        "warnings",
        "argparse",
        "datetime",
    ];
    const PATHLIB: [&str; 5] = [
        "Path",
        "PurePath",
        "PurePosixPath",
        "PosixPath",
        "PureWindowsPath",
    ];
    const FUNCTOOLS: [&str; 6] = [
        "reduce",
        "cmp_to_key",
        "total_ordering",
        "lru_cache",
        "cache",
        "wraps",
    ];
    const SYS: [&str; 3] = ["exit", "intern", "getsizeof"];
    match module {
        "posixpath" | "os.path" => Some(Some(&PATH_PURE)),
        "pathlib" => Some(Some(&PATHLIB)),
        "functools" => Some(Some(&FUNCTOOLS)),
        "sys" => Some(Some(&SYS)),
        m if EVERY.contains(&m) => Some(None),
        _ => None,
    }
}

/// `_PURE_METHODS`: methods that read nothing of a file, called on a value or given one.
const PURE_METHODS: [&str; 72] = [
    "as_posix",
    "relative_to",
    "with_suffix",
    "with_name",
    "with_stem",
    "joinpath",
    "is_absolute",
    "is_relative_to",
    "match",
    "format",
    "format_map",
    "replace",
    "strip",
    "lstrip",
    "rstrip",
    "split",
    "rsplit",
    "splitlines",
    "startswith",
    "endswith",
    "lower",
    "upper",
    "casefold",
    "title",
    "capitalize",
    "join",
    "encode",
    "decode",
    "partition",
    "rpartition",
    "count",
    "find",
    "rfind",
    "index",
    "rindex",
    "removeprefix",
    "removesuffix",
    "zfill",
    "ljust",
    "rjust",
    "center",
    "expandtabs",
    "isdigit",
    "isalpha",
    "isalnum",
    "isspace",
    "isidentifier",
    "islower",
    "isupper",
    "translate",
    "swapcase",
    "group",
    "groups",
    "groupdict",
    "start",
    "end",
    "span",
    "fullmatch",
    "search",
    "findall",
    "finditer",
    "sub",
    "subn",
    "copy",
    "keys",
    "values",
    "items",
    "get",
    "pop",
    "__str__",
    "__fspath__",
    "__repr__",
];
/// `_EXCEPTION_ENDINGS`: the endings of the names of the builtin exceptions, which keep what they
/// are given as their arguments: an exception is raised and said, its arguments read by nothing.
const EXCEPTION_ENDINGS: [&str; 4] = ["Error", "Exception", "Exit", "Warning"];
/// `_KEEPS`: methods that keep what they are given in the container they are called on.
const KEEPS: [&str; 8] = [
    "append",
    "add",
    "extend",
    "insert",
    "update",
    "appendleft",
    "setdefault",
    "extendleft",
];
/// `_KEEPING_DECORATORS`: decorators that hand what the function they decorate returns to its
/// callers alone.
const KEEPING_DECORATORS: [&str; 4] = ["lru_cache", "cache", "staticmethod", "wraps"];
/// `_READS_STEPS`: how many nodes one value is followed through before it is taken to be read.
const READS_STEPS: usize = 4000;

/// `_dotted`: a name or a chain of attributes as it is spelled; "" for anything else.
fn dotted(t: &Tree, node: Id) -> String {
    match t.kind(node) {
        K::Name { id, .. } => id.clone(),
        K::Attribute { value, attr, .. } => {
            let head = dotted(t, *value);
            if head.is_empty() {
                head
            } else {
                format!("{head}.{attr}")
            }
        }
        _ => String::new(),
    }
}

/// One way a value goes on: read, read under a condition, or on to a node.
enum Next {
    Read,
    Cond(Cond),
    Node(Id),
}

/// `_Reads`: whether a value a text holds (a path it spells) is read from the tree: whether it
/// can reach a call that may open, list, stat, run or keep it, read by its syntax and the scopes
/// of its names ([`Flow`]). It ends, read by nothing, in a comparison, a test, a print, a raise,
/// or a pure builtin, standard function or method whose value ends so. What a module's importers
/// or another module's function do with it is theirs ([`Cond`]), decided once every text is read.
struct Reads<'a> {
    t: &'a Tree,
    flow: Flow<'a>,
    reached: Option<HashSet<Id>>,
    outside: Option<BTreeSet<String>>,
    defs: HashMap<(Id, String), Vec<Id>>,
    modules: HashMap<(Id, String), String>,
    imported: HashMap<(Id, String), (String, String)>,
    regexes: HashSet<(Id, String)>,
    bound: HashSet<(Id, String)>,
    memo: std::cell::RefCell<HashMap<Id, (bool, Conds)>>,
}

impl<'a> Reads<'a> {
    fn new(t: &'a Tree, reached: Option<HashSet<Id>>, outside: Option<BTreeSet<String>>) -> Self {
        let flow = Flow::new(t);
        let mut defs: HashMap<(Id, String), Vec<Id>> = HashMap::new();
        let mut modules: HashMap<(Id, String), String> = HashMap::new();
        let mut imported: HashMap<(Id, String), (String, String)> = HashMap::new();
        let mut regexes: HashSet<(Id, String)> = HashSet::new();
        let mut bindings: HashMap<(Id, String), usize> = HashMap::new();
        for node in t.walk(t.root) {
            if node == t.root {
                continue;
            }
            let here = flow.scope.get(&node).copied().unwrap_or(t.root);
            match t.kind(node) {
                K::FunctionDef { name, .. } | K::ClassDef { name, .. } => {
                    defs.entry((here, name.clone())).or_default().push(node);
                }
                K::Import(names) => {
                    for &alias in names {
                        if let K::Alias { name, asname } = t.kind(alias) {
                            let first = name.split('.').next().unwrap_or("").to_string();
                            let key = asname.clone().unwrap_or_else(|| first.clone());
                            let value = if asname.is_some() {
                                name.clone()
                            } else {
                                first
                            };
                            modules.insert((here, key), value);
                        }
                    }
                }
                K::ImportFrom {
                    module: Some(module),
                    names,
                    level: 0,
                } if !module.is_empty() => {
                    for &alias in names {
                        if let K::Alias { name, asname } = t.kind(alias) {
                            imported.insert(
                                (here, asname.clone().unwrap_or_else(|| name.clone())),
                                (module.clone(), name.clone()),
                            );
                        }
                    }
                }
                _ => {}
            }
            for name in bound_names(t, node) {
                *bindings.entry((here, name)).or_default() += 1;
            }
            if let K::Assign { targets, value } = t.kind(node) {
                if let ([target], K::Call { func, .. }) = (targets.as_slice(), t.kind(*value)) {
                    if let K::Name { id, .. } = t.kind(*target) {
                        if dotted(t, *func) == "re.compile" {
                            regexes.insert((here, id.clone()));
                        }
                    }
                }
            }
        }
        regexes.retain(|key| bindings.get(key) == Some(&1));
        Reads {
            t,
            flow,
            reached,
            outside,
            defs,
            modules,
            imported,
            regexes,
            bound: bindings.into_keys().collect(),
            memo: std::cell::RefCell::new(HashMap::new()),
        }
    }

    fn within(&self, node: Id) -> bool {
        self.reached.as_ref().is_none_or(|r| r.contains(&node))
    }

    fn parent(&self, node: Id) -> Option<Id> {
        self.flow.parents.get(&node).copied()
    }

    fn scope_of(&self, node: Id) -> Id {
        self.flow.scope.get(&node).copied().unwrap_or(self.t.root)
    }

    /// The reached loads of what a scope binds to `name`.
    fn loads_in(&self, scope: Id, name: &str) -> Vec<Next> {
        self.flow
            .loads
            .get(&(scope, name.to_string()))
            .map(|found| {
                found
                    .iter()
                    .filter(|&&n| self.within(n))
                    .map(|&n| Next::Node(n))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn loads(&self, at: Id, name: &str) -> Vec<Next> {
        self.loads_in(self.flow.resolve(at, name), name)
    }

    /// `_Reads.ends`: whether the value of `start` is read, and if not, the conditions under
    /// which it is.
    fn ends(&self, start: Id) -> (bool, Conds) {
        if let Some(got) = self.memo.borrow().get(&start) {
            return got.clone();
        }
        let mut todo = vec![start];
        let mut seen: HashSet<Id> = HashSet::new();
        let mut conds = Conds::new();
        let mut read = false;
        'walk: while let Some(x) = todo.pop() {
            if !seen.insert(x) {
                continue;
            }
            if seen.len() > READS_STEPS {
                read = true;
                break;
            }
            for next in self.next(x, self.parent(x)) {
                match next {
                    Next::Read => {
                        read = true;
                        break 'walk;
                    }
                    Next::Cond(c) => {
                        conds.insert(c);
                    }
                    Next::Node(n) => todo.push(n),
                }
            }
        }
        let got = (read, if read { Conds::new() } else { conds });
        self.memo.borrow_mut().insert(start, got.clone());
        got
    }

    fn next(&self, x: Id, p: Option<Id>) -> Vec<Next> {
        let t = self.t;
        let Some(p) = p else {
            return vec![Next::Read];
        };
        match t.kind(p) {
            K::Keyword { arg, .. } => match (self.parent(p), arg) {
                (Some(call), Some(arg)) if matches!(t.kind(call), K::Call { .. }) => {
                    self.argument(call, Some(Slot::Name(arg.clone())))
                }
                _ => vec![Next::Read],
            },
            K::Call { func, args, .. } => {
                if *func == x {
                    vec![]
                } else if matches!(t.kind(x), K::Starred { .. }) {
                    self.argument(p, None)
                } else {
                    self.argument(p, args.iter().position(|&a| a == x).map(Slot::Pos))
                }
            }
            K::Starred { .. } => vec![Next::Node(p)],
            K::Attribute { attr, .. } => match self.parent(p) {
                Some(call) if matches!(t.kind(call), K::Call { func, .. } if *func == p) => {
                    if PURE_METHODS.contains(&attr.as_str()) {
                        vec![Next::Node(call)]
                    } else {
                        vec![Next::Read]
                    }
                }
                _ => vec![Next::Node(p)],
            },
            K::BinOp { .. }
            | K::BoolOp { .. }
            | K::JoinedStr(_)
            | K::FormattedValue { .. }
            | K::List { .. }
            | K::Tuple { .. }
            | K::Set(_)
            | K::Dict { .. }
            | K::ListComp { .. }
            | K::SetComp { .. }
            | K::GeneratorExp { .. }
            | K::DictComp { .. } => vec![Next::Node(p)],
            K::IfExp { test, .. } => {
                if *test == x {
                    vec![]
                } else {
                    vec![Next::Node(p)]
                }
            }
            K::Subscript { value, .. } => {
                if *value == x {
                    vec![Next::Node(p)]
                } else {
                    vec![]
                }
            }
            K::Compare { .. }
            | K::UnaryOp { .. }
            | K::Expr(_)
            | K::If { .. }
            | K::While { .. }
            | K::Assert { .. }
            | K::Raise { .. }
            | K::Slice { .. } => vec![],
            K::Comprehension { target, iter, .. } | K::For { target, iter, .. } => {
                if *iter == x {
                    self.stored(*target)
                } else {
                    vec![]
                }
            }
            K::NamedExpr { target, .. } => {
                let mut out = vec![Next::Node(p)];
                out.extend(self.stored(*target));
                out
            }
            K::Assign { targets, value } => {
                if *value != x {
                    return vec![];
                }
                targets.iter().flat_map(|&tg| self.stored(tg)).collect()
            }
            K::AnnAssign { target, value, .. } => {
                if *value != Some(x) {
                    vec![]
                } else {
                    self.stored(*target)
                }
            }
            K::AugAssign { target, value, .. } => {
                if *value != x {
                    vec![]
                } else {
                    self.stored(*target)
                }
            }
            K::Return(_) => self.returned(p),
            K::Arguments { .. } => self.default(x, p),
            _ => vec![Next::Read],
        }
    }

    /// `_Reads._default`: the loads of the parameter whose default `x` is.
    fn default(&self, x: Id, args: Id) -> Vec<Next> {
        let K::Arguments {
            posonly,
            args: plain,
            kwonly,
            kw_defaults,
            defaults,
            ..
        } = self.t.kind(args)
        else {
            return vec![Next::Read];
        };
        let positional: Vec<Id> = posonly.iter().chain(plain).copied().collect();
        let skip = positional.len().saturating_sub(defaults.len());
        let arg = positional[skip..]
            .iter()
            .zip(defaults)
            .find(|(_, &d)| d == x)
            .map(|(&a, _)| a)
            .or_else(|| {
                kwonly
                    .iter()
                    .zip(kw_defaults)
                    .find(|(_, d)| **d == Some(x))
                    .map(|(&a, _)| a)
            });
        match (arg.map(|a| self.t.kind(a)), self.parent(args)) {
            (Some(K::Arg { name, .. }), Some(func)) => self.loads_in(func, name),
            _ => vec![Next::Read],
        }
    }

    /// `_Reads._stored`: where a value bound to `target` goes: the loads of a name, and an
    /// export where it is a module's top-level name its importers use; a read where it is kept in
    /// an attribute.
    fn stored(&self, target: Id) -> Vec<Next> {
        let t = self.t;
        match t.kind(target) {
            K::Tuple { elts, .. } | K::List { elts, .. } => elts
                .iter()
                .flat_map(|&e| match t.kind(e) {
                    K::Starred { value, .. } => self.stored(*value),
                    _ => self.stored(e),
                })
                .collect(),
            K::Subscript { value, .. } => match t.kind(*value) {
                K::Name { id, .. } => self.loads(target, id),
                _ => vec![Next::Read],
            },
            K::Name { id, .. } => {
                let mut out = self.loads(target, id);
                if self.flow.resolve(target, id) == t.root {
                    match &self.outside {
                        None => out.push(Next::Read),
                        Some(outside) if outside.contains(id) => {
                            out.push(Next::Cond(Cond::Export(id.clone())))
                        }
                        Some(_) => {}
                    }
                }
                out
            }
            _ => vec![Next::Read],
        }
    }

    /// `_Reads._returned`: where what a function returns goes: each reached call of it; a read
    /// where it is a method, a lambda, decorated, or named other than by a call; an export where
    /// it is a top-level function its importers use.
    fn returned(&self, ret: Id) -> Vec<Next> {
        let t = self.t;
        let func = self.scope_of(ret);
        let K::FunctionDef {
            name, decorators, ..
        } = t.kind(func)
        else {
            return vec![Next::Read];
        };
        let home = self.scope_of(func);
        if matches!(t.kind(home), K::ClassDef { .. }) {
            return vec![Next::Read];
        }
        let kept = |d: Id| {
            let f = match t.kind(d) {
                K::Call { func, .. } => *func,
                _ => d,
            };
            let spelled = dotted(t, f);
            KEEPING_DECORATORS.contains(&spelled.rsplit('.').next().unwrap_or(""))
        };
        if !decorators.iter().all(|&d| kept(d)) {
            return vec![Next::Read];
        }
        let mut out = Vec::new();
        for &load in self
            .flow
            .loads
            .get(&(home, name.clone()))
            .into_iter()
            .flatten()
        {
            if !self.within(load) {
                continue;
            }
            match self.parent(load) {
                Some(call) if matches!(t.kind(call), K::Call { func, .. } if *func == load) => {
                    out.push(Next::Node(call))
                }
                _ => return vec![Next::Read],
            }
        }
        if home == t.root {
            match &self.outside {
                None => out.push(Next::Read),
                Some(outside) if outside.contains(name) => {
                    out.push(Next::Cond(Cond::Export(name.clone())))
                }
                Some(_) => {}
            }
        }
        out
    }

    /// `_Reads._argument`: where a value given to `call` at `slot` (None: spread among its
    /// arguments) goes.
    fn argument(&self, call: Id, slot: Option<Slot>) -> Vec<Next> {
        let t = self.t;
        let K::Call { func, .. } = t.kind(call) else {
            return vec![Next::Read];
        };
        match t.kind(*func) {
            K::Name { id, .. } => {
                let key = (self.flow.resolve(*func, id), id.clone());
                if let Some(defs) = self.defs.get(&key) {
                    let mut out = vec![Next::Node(call)];
                    for &d in defs {
                        out.extend(self.parameter(d, slot.clone()));
                    }
                    return out;
                }
                if let Some((module, name)) = self.imported.get(&key) {
                    return self.module_call(module, name, slot, call);
                }
                if !self.bound.contains(&key)
                    && (PURE_BUILTINS.contains(&id.as_str())
                        || EXCEPTION_ENDINGS.iter().any(|s| id.ends_with(s)))
                {
                    return vec![Next::Node(call)];
                }
                vec![Next::Read]
            }
            K::Attribute { value, attr, .. } => {
                if let K::Name { id, .. } = t.kind(*value) {
                    let key = (self.flow.resolve(*value, id), id.clone());
                    if let Some(module) = self.modules.get(&key) {
                        return self.module_call(module, attr, slot, call);
                    }
                    if self.regexes.contains(&key) {
                        return vec![Next::Node(call)];
                    }
                    if KEEPS.contains(&attr.as_str()) {
                        return self.loads(*value, id);
                    }
                }
                let spelled = dotted(t, *value);
                if spelled == "os.path"
                    && self
                        .modules
                        .contains_key(&(self.flow.resolve(*value, "os"), "os".to_string()))
                {
                    return self.module_call("os.path", attr, slot, call);
                }
                if spelled == "sys.stdout" || spelled == "sys.stderr" {
                    return vec![if attr == "write" {
                        Next::Node(call)
                    } else {
                        Next::Read
                    }];
                }
                if PURE_METHODS.contains(&attr.as_str()) {
                    return vec![Next::Node(call)];
                }
                vec![Next::Read]
            }
            _ => vec![Next::Read],
        }
    }

    /// `_Reads._module_call`: a call of `name` of module `module`: what a standard pure one
    /// gives holds the value; one of another module reads it where that function reads its
    /// parameter at `slot`.
    fn module_call(&self, module: &str, name: &str, slot: Option<Slot>, call: Id) -> Vec<Next> {
        match pure_module(module) {
            Some(None) => vec![Next::Node(call)],
            Some(Some(names)) if names.contains(&name) => vec![Next::Node(call)],
            Some(Some(_)) => vec![Next::Read],
            None => match slot {
                None => vec![Next::Read],
                Some(slot) => vec![
                    Next::Node(call),
                    Next::Cond(Cond::Call(
                        module.split('.').next().unwrap_or("").to_string(),
                        name.to_string(),
                        slot,
                    )),
                ],
            },
        }
    }

    /// `_Reads._exception`: whether class `d` keeps what it is given only as an exception's
    /// arguments: it defines no `__init__`, and each base is a builtin exception (a name the text
    /// does not bind, [`EXCEPTION_ENDINGS`]) or a class of the text that is so.
    fn exception(&self, d: Id, seen: &mut HashSet<Id>) -> bool {
        let t = self.t;
        let K::ClassDef {
            bases,
            keywords,
            body,
            ..
        } = t.kind(d)
        else {
            return false;
        };
        let own_init = body
            .iter()
            .any(|&s| matches!(t.kind(s), K::FunctionDef { name, .. } if name == "__init__"));
        if seen.contains(&d) || bases.is_empty() || !keywords.is_empty() || own_init {
            return false;
        }
        seen.insert(d);
        let ok = bases.iter().all(|&base| {
            let K::Name { id, .. } = t.kind(base) else {
                return false;
            };
            let key = (self.flow.resolve(base, id), id.clone());
            match self.defs.get(&key) {
                Some(defs) => defs.iter().all(|&c| {
                    matches!(t.kind(c), K::ClassDef { .. }) && self.exception(c, &mut seen.clone())
                }),
                None => {
                    !self.bound.contains(&key) && EXCEPTION_ENDINGS.iter().any(|s| id.ends_with(s))
                }
            }
        });
        seen.remove(&d);
        ok
    }

    /// `_Reads._parameter`: the loads of the parameter of definition `d` a value given at
    /// `slot` binds; a read where no parameter is that slot's or the value is spread.
    fn parameter(&self, d: Id, slot: Option<Slot>) -> Vec<Next> {
        let t = self.t;
        if let K::ClassDef { body, .. } = t.kind(d) {
            let init = body
                .iter()
                .copied()
                .find(|&s| matches!(t.kind(s), K::FunctionDef { name, .. } if name == "__init__"));
            // A class without its own __init__ keeps what it is given (a dataclass, a tuple),
            // but an exception of the text's own keeps it only as its arguments.
            let Some(init) = init else {
                return if self.exception(d, &mut HashSet::new()) {
                    vec![]
                } else {
                    vec![Next::Read]
                };
            };
            let slot = slot.map(|s| match s {
                Slot::Pos(i) => Slot::Pos(i + 1),
                named => named,
            });
            return self.parameter(init, slot);
        }
        let (Some(slot), K::FunctionDef { args, .. }) = (slot, t.kind(d)) else {
            return vec![Next::Read];
        };
        let K::Arguments {
            posonly,
            args: plain,
            vararg,
            kwonly,
            kwarg,
            ..
        } = t.kind(*args)
        else {
            return vec![Next::Read];
        };
        let arg_name = |a: Id| match t.kind(a) {
            K::Arg { name, .. } => Some(name.clone()),
            _ => None,
        };
        let arg = match slot {
            Slot::Pos(i) => posonly.iter().chain(plain).nth(i).copied().or(*vararg),
            Slot::Name(n) => plain
                .iter()
                .chain(kwonly)
                .copied()
                .find(|&a| arg_name(a).as_deref() == Some(n.as_str()))
                .or(*kwarg),
        };
        match arg.and_then(arg_name) {
            Some(name) => self.loads_in(d, &name),
            None => vec![Next::Read],
        }
    }

    /// `_Reads.params`: for each named parameter of a top-level function: its position (None
    /// for a keyword-only one), its name, whether a value given to it is read, and if not, under
    /// what.
    fn params(&self, func: Id) -> Vec<(Option<usize>, String, bool, Conds)> {
        let t = self.t;
        let K::FunctionDef { args, .. } = t.kind(func) else {
            return vec![];
        };
        let K::Arguments {
            posonly,
            args: plain,
            kwonly,
            ..
        } = t.kind(*args)
        else {
            return vec![];
        };
        let positional = posonly.len() + plain.len();
        let mut out = Vec::new();
        for (i, &a) in posonly.iter().chain(plain).chain(kwonly).enumerate() {
            let K::Arg { name, .. } = t.kind(a) else {
                continue;
            };
            let (mut read, mut conds) = (false, Conds::new());
            for &load in self
                .flow
                .loads
                .get(&(func, name.clone()))
                .into_iter()
                .flatten()
            {
                if self.within(load) {
                    let (r, c) = self.ends(load);
                    read = read || r;
                    conds.extend(c);
                }
            }
            if read {
                conds.clear();
            }
            out.push(((i < positional).then_some(i), name.clone(), read, conds));
        }
        out
    }

    /// `_Reads.imports_read`: for each (module, name) of a module of the tree the text uses,
    /// whether the value it holds or its function returns is read here, and if not, under what.
    /// A name of a standard module that reads nothing is not one of them.
    fn imports_read(&self, nodes: &[Id]) -> BTreeMap<(String, String), (bool, Conds)> {
        let t = self.t;
        let mut out: BTreeMap<(String, String), (bool, Conds)> = BTreeMap::new();
        let mut note = |module: &str, name: &str, use_: Id| {
            let start = match self.parent(use_) {
                Some(call) if matches!(t.kind(call), K::Call { func, .. } if *func == use_) => call,
                _ => use_,
            };
            let (read, conds) = self.ends(start);
            let top = module.split('.').next().unwrap_or("").to_string();
            let held = out.entry((top, name.to_string())).or_default();
            held.0 = held.0 || read;
            if held.0 {
                held.1.clear();
            } else {
                held.1.extend(conds);
            }
        };
        for &node in nodes {
            if let K::Attribute {
                value,
                attr,
                ctx: Ctx::Load,
            } = t.kind(node)
            {
                if let K::Name { id, .. } = t.kind(*value) {
                    let key = (self.flow.resolve(node, id), id.clone());
                    if let Some(module) = self.modules.get(&key) {
                        if pure_module(module).is_none() {
                            note(module, attr, node);
                        }
                    }
                }
            }
        }
        for ((scope, alias), (module, name)) in &self.imported {
            if pure_module(module).is_some() {
                continue;
            }
            for &load in self
                .flow
                .loads
                .get(&(*scope, alias.clone()))
                .into_iter()
                .flatten()
            {
                if self.within(load) {
                    note(module, name, load);
                }
            }
        }
        out
    }
}

fn dynamic(t: &Tree, id: Id) -> bool {
    match t.kind(id) {
        K::Call { func, .. } => t.name_id(*func).is_some_and(|n| DYNAMIC_CALLS.contains(&n)),
        K::Attribute { value, attr, .. } => {
            attr == "__dict__" || (attr == "modules" && t.name_id(*value) == Some("sys"))
        }
        _ => false,
    }
}

fn bound_names(t: &Tree, id: Id) -> Vec<String> {
    match t.kind(id) {
        K::Name { id, ctx } => {
            if *ctx == Ctx::Load {
                vec![]
            } else {
                vec![id.clone()]
            }
        }
        K::Arg { name, .. } => vec![name.clone()],
        K::Alias { name, asname } => vec![asname
            .as_ref()
            .unwrap_or(name)
            .split('.')
            .next()
            .unwrap_or("")
            .to_string()],
        K::Global(names) | K::Nonlocal(names) => names.clone(),
        K::FunctionDef { name, .. } | K::ClassDef { name, .. } => vec![name.clone()],
        K::ExceptHandler { name, .. } => name.iter().filter(|n| !n.is_empty()).cloned().collect(),
        K::MatchAs { name, .. } | K::MatchStar(name) => name.iter().cloned().collect(),
        K::MatchMapping { rest, .. } => rest.iter().cloned().collect(),
        _ => vec![],
    }
}

/// `_module_constants`: the names a module binds exactly once, by a top-level assignment of a
/// string literal; none when a definition can be reached by a computed name.
pub fn module_constants(t: &Tree) -> IndexMap<String, String> {
    let mut once: IndexMap<String, String> = IndexMap::new();
    for &stmt in t.body() {
        let (target, value) = match t.kind(stmt) {
            K::Assign { targets, value } if targets.len() == 1 => (Some(targets[0]), Some(*value)),
            K::Assign { value, .. } => (None, Some(*value)),
            K::AnnAssign { target, value, .. } => (Some(*target), *value),
            _ => (None, None),
        };
        if let (Some(target), Some(value)) = (target, value) {
            if let (Some(name), Some(s)) = (t.name_id(target), t.const_str(value)) {
                once.insert(name.to_string(), s.to_string());
            }
        }
    }
    let mut bindings: BTreeMap<String, usize> = BTreeMap::new();
    for node in t.walk(t.root) {
        if dynamic(t, node) {
            return IndexMap::new();
        }
        for name in bound_names(t, node) {
            *bindings.entry(name).or_default() += 1;
        }
    }
    once.into_iter()
        .filter(|(name, _)| bindings.get(name) == Some(&1))
        .collect()
}

/// `_WRAPPERS`: decorators of the standard library that wrap a function and keep it nowhere but
/// under its own name, so its body runs only where code names it, by module and name.
const WRAPPERS: [(&str, &[&str]); 2] = [
    ("functools", &["cache", "lru_cache"]),
    ("contextlib", &["contextmanager"]),
];

fn wrapped_by(module: &str) -> Option<&'static [&'static str]> {
    WRAPPERS
        .iter()
        .find(|(m, _)| *m == module)
        .map(|(_, names)| *names)
}

/// How many times each name is bound anywhere in the module.
fn binding_counts(t: &Tree) -> HashMap<String, usize> {
    let mut bindings: HashMap<String, usize> = HashMap::new();
    for node in t.walk(t.root) {
        for name in bound_names(t, node) {
            *bindings.entry(name).or_default() += 1;
        }
    }
    bindings
}

/// The aliases of the module's top-level imports: (the name each binds, the name it imports)
/// of `import`, and of `from <module> import` with no level, for `from`.
fn top_aliases<'t>(t: &'t Tree, from: Option<&str>) -> Vec<(&'t str, &'t str)> {
    let mut out = Vec::new();
    for &stmt in t.body() {
        let names = match (t.kind(stmt), from) {
            (K::Import(names), None) => names,
            (
                K::ImportFrom {
                    module: Some(m),
                    names,
                    level: 0,
                },
                Some(want),
            ) if m == want => names,
            _ => continue,
        };
        for &alias in names {
            if let K::Alias { name, asname } = t.kind(alias) {
                out.push((asname.as_deref().unwrap_or(name.as_str()), name.as_str()));
            }
        }
    }
    out
}

/// `_wrapper_test`: whether a decorator of the module is one of [`WRAPPERS`] (called or not),
/// read through an `import` of its module or a `from` import of it, each bound nowhere else in
/// the module.
fn wrapper_test(t: &Tree) -> impl Fn(Id) -> bool + '_ {
    let bindings = binding_counts(t);
    let once = |name: &str| bindings.get(name) == Some(&1);
    let mods: HashMap<String, &'static [&'static str]> = top_aliases(t, None)
        .into_iter()
        .filter_map(|(bound, name)| Some((bound.to_string(), wrapped_by(name)?)))
        .filter(|(bound, _)| once(bound))
        .collect();
    let funcs: HashSet<String> = WRAPPERS
        .iter()
        .flat_map(|(module, names)| {
            top_aliases(t, Some(module))
                .into_iter()
                .filter(|(_, name)| names.contains(name))
                .map(|(bound, _)| bound.to_string())
        })
        .filter(|bound| once(bound))
        .collect();
    move |d: Id| {
        let e = match t.kind(d) {
            K::Call { func, .. } => *func,
            _ => d,
        };
        match t.kind(e) {
            K::Attribute { value, attr, .. } => match t.name_id(*value).and_then(|m| mods.get(m)) {
                Some(names) => names.contains(&attr.as_str()),
                None => false,
            },
            K::Name { id, .. } => funcs.contains(id),
            _ => false,
        }
    }
}

/// `_PATH_CLASSES`: the classes of `pathlib` whose `/` joins a string and reads nothing.
const PATH_CLASSES: [&str; 6] = [
    "Path",
    "PurePath",
    "PosixPath",
    "PurePosixPath",
    "WindowsPath",
    "PureWindowsPath",
];
/// `_PATH_METHODS`: what a path of `pathlib` returns another path for: methods, and the
/// attribute `parent` (`parents` is read through a subscript).
const PATH_METHODS: [&str; 8] = [
    "resolve",
    "absolute",
    "expanduser",
    "with_name",
    "with_suffix",
    "with_stem",
    "joinpath",
    "relative_to",
];

/// `_path_names`: the names the module binds once, at its top level, to a path of `pathlib`: a
/// class of [`PATH_CLASSES`] it imports from `pathlib` (or one read off `import pathlib`)
/// called, a method of [`PATH_METHODS`] of a path, its `parent`, an item of its `parents`, a
/// path `/` a string, or another such name bound before it. Each name, and each import it is read
/// through, is bound nowhere else in the module, so the value is that path wherever the name is
/// read.
fn path_names(t: &Tree, bindings: &HashMap<String, usize>) -> HashSet<String> {
    let once = |name: &str| bindings.get(name) == Some(&1);
    let classes: HashSet<&str> = top_aliases(t, Some("pathlib"))
        .into_iter()
        .filter(|(bound, name)| PATH_CLASSES.contains(name) && once(bound))
        .map(|(bound, _)| bound)
        .collect();
    let mods: HashSet<&str> = top_aliases(t, None)
        .into_iter()
        .filter(|(bound, name)| *name == "pathlib" && once(bound))
        .map(|(bound, _)| bound)
        .collect();
    let mut names: HashSet<String> = HashSet::new();
    fn path(
        t: &Tree,
        e: Id,
        classes: &HashSet<&str>,
        mods: &HashSet<&str>,
        names: &HashSet<String>,
    ) -> bool {
        let is_path = |x: Id| path(t, x, classes, mods, names);
        match t.kind(e) {
            K::Name { id, .. } => names.contains(id),
            K::Call { func, .. } => match t.kind(*func) {
                K::Name { id, .. } => classes.contains(id.as_str()),
                K::Attribute { value, attr, .. } => {
                    (t.name_id(*value).is_some_and(|m| mods.contains(m))
                        && PATH_CLASSES.contains(&attr.as_str()))
                        || (PATH_METHODS.contains(&attr.as_str()) && is_path(*value))
                }
                _ => false,
            },
            K::Attribute { value, attr, .. } => attr == "parent" && is_path(*value),
            K::Subscript { value, .. } => match t.kind(*value) {
                K::Attribute { value, attr, .. } => attr == "parents" && is_path(*value),
                _ => false,
            },
            // A string on the right: anything else may be an object whose own `__rtruediv__` runs.
            K::BinOp {
                left,
                op: BinOpKind::Div,
                right,
            } => t.const_str(*right).is_some() && is_path(*left),
            _ => false,
        }
    }
    for &stmt in t.body() {
        let (targets, value): (&[Id], Id) = match t.kind(stmt) {
            K::Assign { targets, value } => (targets, *value),
            K::AnnAssign {
                target,
                value: Some(value),
                simple: true,
                ..
            } => (std::slice::from_ref(target), *value),
            _ => continue,
        };
        if let [target] = targets {
            if let Some(name) = t.name_id(*target).filter(|n| once(n)) {
                if path(t, value, &classes, &mods, &names) {
                    names.insert(name.to_string());
                }
            }
        }
    }
    names
}

fn is_main_guard(t: &Tree, stmt: Id) -> bool {
    let K::If { test, .. } = t.kind(stmt) else {
        return false;
    };
    let K::Compare {
        left,
        ops,
        comparators,
    } = t.kind(*test)
    else {
        return false;
    };
    t.name_id(*left) == Some("__name__")
        && ops.len() == 1
        && ops[0] == CmpOp::Eq
        && comparators.len() == 1
        && matches!(t.kind(comparators[0]), K::Constant(C::Str(s)) if s == "__main__")
}

/// The roots loading a module evaluates of a top-level definition: decorators and defaults of a
/// function, decorators, bases and keyword values of a class.
fn definition_roots(t: &Tree, stmt: Id, roots: &mut Vec<Id>) {
    match t.kind(stmt) {
        K::ClassDef {
            bases,
            keywords,
            decorators,
            ..
        } => {
            roots.extend(decorators);
            roots.extend(bases);
            roots.extend(keywords.iter().filter_map(|&k| match t.kind(k) {
                K::Keyword { value, .. } => Some(*value),
                _ => None,
            }));
        }
        K::FunctionDef {
            args, decorators, ..
        } => {
            roots.extend(decorators);
            if let K::Arguments {
                defaults,
                kw_defaults,
                ..
            } = t.kind(*args)
            {
                roots.extend(defaults);
                roots.extend(kw_defaults.iter().flatten());
            }
        }
        _ => {}
    }
}

/// Builtins whose call on inert arguments builds a container and runs no code of the tree.
const INERT_BUILDERS: [&str; 5] = ["dict", "frozenset", "list", "set", "tuple"];

/// `_inert_bindings`: the module's top-level assignments of an inert value to plain names, by the
/// names they bind. A value is inert when evaluating it runs no code of the tree and opens nothing;
/// what its strings name is read only by code that names what it binds (`lib_reached`).
fn inert_bindings(t: &Tree) -> IndexMap<String, Vec<Id>> {
    let bindings = binding_counts(t);
    let typed = bindings.get("NamedTuple") == Some(&1)
        && t.body().iter().any(|&s| match t.kind(s) {
            K::ImportFrom { module: Some(m), names, level: 0 } => {
                m == "typing"
                    && names.iter().any(|&a| matches!(t.kind(a), K::Alias { name, asname: None } if name == "NamedTuple"))
            }
            _ => false,
        });
    let records: HashSet<String> = t
        .body()
        .iter()
        .filter_map(|&s| match t.kind(s) {
            K::ClassDef {
                name,
                bases,
                keywords,
                decorators,
                ..
            } if typed
                && decorators.is_empty()
                && keywords.is_empty()
                && bases.len() == 1
                && t.name_id(bases[0]) == Some("NamedTuple")
                && bindings.get(name) == Some(&1) =>
            {
                Some(name.clone())
            }
            _ => None,
        })
        .collect();
    let builders: HashSet<&str> = INERT_BUILDERS
        .iter()
        .copied()
        .filter(|b| !bindings.contains_key(*b))
        .collect();
    let paths = path_names(t, &bindings);
    let mut out: IndexMap<String, Vec<Id>> = IndexMap::new();
    for &stmt in t.body() {
        let (targets, value): (Vec<Id>, Id) = match t.kind(stmt) {
            K::Assign { targets, value } => (targets.clone(), *value),
            K::AnnAssign {
                target,
                value: Some(value),
                simple: true,
                ..
            } => (vec![*target], *value),
            _ => continue,
        };
        let names: Option<Vec<&str>> = targets
            .iter()
            .map(|&x| match t.kind(x) {
                K::Name { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        let Some(names) = names else { continue };
        if inert(t, &records, &builders, &paths, value, true) {
            for name in names {
                out.entry(name.to_string()).or_default().push(stmt);
            }
        }
    }
    out
}

/// A path of `pathlib` from a name of `paths` ([`path_names`]) by `/` a string, `.parent` and
/// `.parents[n]`: pathlib's own code, which opens nothing.
fn joined(t: &Tree, paths: &HashSet<String>, e: Id) -> bool {
    match t.kind(e) {
        K::Name { id, ctx } => *ctx == Ctx::Load && paths.contains(id),
        K::Attribute { value, attr, .. } => attr == "parent" && joined(t, paths, *value),
        // Python's `bool` is an `int`: `parents[True]` is an item too.
        K::Subscript { value, slice, .. } => {
            matches!(t.kind(*slice), K::Constant(C::Int(_) | C::True | C::False))
                && matches!(t.kind(*value), K::Attribute { value, attr, .. }
                    if attr == "parents" && joined(t, paths, *value))
        }
        K::BinOp {
            left,
            op: BinOpKind::Div,
            right,
        } => t.const_str(*right).is_some() && joined(t, paths, *left),
        _ => false,
    }
}

/// Whether evaluating `e` runs no code of the tree. Where a value is hashed or iterated (`stored`
/// false: a set's member, a dict's key, a builtin's argument) a name is not inert: its object's
/// own methods would run. A path of `paths` joined is inert ([`joined`]).
fn inert(
    t: &Tree,
    records: &HashSet<String>,
    builders: &HashSet<&str>,
    paths: &HashSet<String>,
    e: Id,
    stored: bool,
) -> bool {
    let not_starred = |x: &Id| !matches!(t.kind(*x), K::Starred { .. });
    match t.kind(e) {
        K::Constant(_) => true,
        K::BinOp { .. } | K::Attribute { .. } | K::Subscript { .. } => joined(t, paths, e),
        K::Name { ctx, .. } => stored && *ctx == Ctx::Load,
        K::Tuple { elts, .. } | K::List { elts, .. } => elts
            .iter()
            .all(|x| not_starred(x) && inert(t, records, builders, paths, *x, stored)),
        K::Set(elts) => elts
            .iter()
            .all(|x| not_starred(x) && inert(t, records, builders, paths, *x, false)),
        K::Dict { keys, values } => {
            keys.iter()
                .all(|k| k.is_some_and(|k| inert(t, records, builders, paths, k, false)))
                && values
                    .iter()
                    .all(|v| inert(t, records, builders, paths, *v, stored))
        }
        K::Call {
            func,
            args,
            keywords,
        } => {
            let inner = match t.kind(*func) {
                K::Name { id, .. } if records.contains(id) => stored,
                K::Name { id, .. } if builders.contains(id.as_str()) => false,
                _ => return false,
            };
            args.iter()
                .all(|a| not_starred(a) && inert(t, records, builders, paths, *a, inner))
                && keywords.iter().all(|&k| match t.kind(k) {
                    K::Keyword {
                        arg: Some(_),
                        value,
                    } => inert(t, records, builders, paths, *value, inner),
                    _ => false,
                })
        }
        _ => false,
    }
}

/// `_lib_reached`: the nodes importing the module runs when its importers use `used`: its
/// top-level statements but its `__main__` guard's body and the inert values no reached node
/// names, and the definitions and values `used` or a reached node names, transitively.
/// `_postpones_annotations`: whether the module imports `annotations` from `__future__`, so
/// loading it evaluates no annotation.
fn postpones_annotations(t: &Tree) -> bool {
    t.body().iter().any(|&s| {
        matches!(t.kind(s), K::ImportFrom { module: Some(m), names, .. }
            if m == "__future__"
                && names.iter().any(|&a| matches!(t.kind(a), K::Alias { name, .. } if name == "annotations")))
    })
}

fn lib_reached(t: &Tree, used: &BTreeSet<String>, lines: &[&str]) -> Option<Vec<Id>> {
    let mut defs: IndexMap<String, Vec<Id>> = IndexMap::new();
    for &stmt in t.body() {
        if let Some(name) = def_name(t, stmt) {
            defs.entry(name.to_string()).or_default().push(stmt);
        }
    }
    if defs.contains_key("__getattr__") {
        return None;
    }
    let wrapper = wrapper_test(t);
    let values = inert_bindings(t);
    let deferred: HashSet<Id> = values.values().flatten().copied().collect();
    let postponed = postpones_annotations(t);
    let mut roots: Vec<Id> = Vec::new();
    let mut named: HashSet<String> = HashSet::new();
    let enter = |name: &str, roots: &mut Vec<Id>, named: &mut HashSet<String>| {
        if named.contains(name) || (!defs.contains_key(name) && !values.contains_key(name)) {
            return;
        }
        named.insert(name.to_string());
        for &d in defs.get(name).into_iter().flatten() {
            match t.kind(d) {
                K::ClassDef { body, .. } => roots.extend(body.iter().filter(|&&s| is_def(t, s))),
                K::FunctionDef { body, .. } => roots.extend(body),
                _ => {}
            }
        }
        for &s in values.get(name).into_iter().flatten() {
            match t.kind(s) {
                K::Assign { value, .. }
                | K::AnnAssign {
                    value: Some(value), ..
                } => roots.push(*value),
                _ => {}
            }
        }
    };
    for &stmt in t.body() {
        match t.kind(stmt) {
            K::ClassDef { body, .. } => {
                definition_roots(t, stmt, &mut roots);
                roots.extend(body.iter().filter(|&&s| !is_def(t, s)));
            }
            K::FunctionDef {
                name, decorators, ..
            } => {
                definition_roots(t, stmt, &mut roots);
                // A decorator other than a standard wrapper may keep the function.
                if !decorators.iter().all(|&d| wrapper(d)) {
                    enter(name, &mut roots, &mut named);
                }
            }
            K::If { test, orelse, .. } if is_main_guard(t, stmt) => {
                roots.push(*test);
                roots.extend(orelse);
            }
            // Loading the module evaluates an annotation (unless it postpones them) and the inert
            // value, which reads nothing; the value's strings wait for a reader.
            K::AnnAssign { annotation, .. } if deferred.contains(&stmt) => {
                if !postponed {
                    roots.push(*annotation);
                }
            }
            _ if deferred.contains(&stmt) => {}
            K::AnnAssign { target, value, .. } if postponed => {
                roots.push(*target);
                roots.extend(value.iter().copied());
            }
            _ => roots.push(stmt),
        }
    }
    for name in used {
        enter(name, &mut roots, &mut named);
    }
    let mut out = Vec::new();
    while let Some(node) = roots.pop() {
        out.push(node);
        if dynamic(t, node) {
            return None;
        }
        if let Some(id) = t.name_id(node) {
            if id == "__file__" && line_runs(t, node, lines) {
                return None;
            }
            enter(id, &mut roots, &mut named);
        }
        roots.extend(t.children(node));
    }
    Some(out)
}

fn dest(names: &[String], kw: &IndexMap<String, Id>, t: &Tree) -> String {
    if let Some(s) = kw.get("dest").and_then(|&d| t.const_str(d)) {
        return s.to_string();
    }
    let first = names
        .iter()
        .find(|n| n.starts_with("--"))
        .unwrap_or(&names[0]);
    first.trim_start_matches('-').replace('-', "_")
}

fn is_none(t: &Tree, id: Id) -> bool {
    matches!(t.kind(id), K::Constant(C::None))
}

/// `_own_nodes`: the nodes of a function's body that run in its own frame; a nested def, class or
/// lambda is a node of it and its insides are not.
fn own_nodes(t: &Tree, body: &[Id]) -> Vec<Id> {
    let mut out = Vec::new();
    let mut todo: Vec<Id> = body.to_vec();
    while let Some(node) = todo.pop() {
        out.push(node);
        if !matches!(
            t.kind(node),
            K::FunctionDef { .. } | K::ClassDef { .. } | K::Lambda { .. }
        ) {
            todo.extend(t.children(node));
        }
    }
    out
}

/// `_seam_parameter`: whether `name` is a parameter of `function` that defaults to None and that
/// the function never binds, so that a call which does not pass it hands the script's own
/// command line on.
fn seam_parameter(t: &Tree, function: Id, name: &str) -> bool {
    let K::FunctionDef { args, .. } = t.kind(function) else {
        return false;
    };
    let K::Arguments {
        posonly,
        args: plain,
        kwonly,
        kw_defaults,
        defaults,
        ..
    } = t.kind(*args)
    else {
        return false;
    };
    let positional: Vec<Id> = posonly.iter().chain(plain).copied().collect();
    let first_default = positional.len().saturating_sub(defaults.len());
    let mut default_of: HashMap<Id, Id> = positional[first_default..]
        .iter()
        .copied()
        .zip(defaults.iter().copied())
        .collect();
    default_of.extend(
        kwonly
            .iter()
            .zip(kw_defaults)
            .filter_map(|(&p, &d)| d.map(|d| (p, d))),
    );
    let param = positional
        .iter()
        .chain(kwonly)
        .copied()
        .find(|&p| matches!(t.kind(p), K::Arg { name: n, .. } if n == name));
    let Some(param) = param else {
        return false;
    };
    if !default_of.get(&param).is_some_and(|&d| is_none(t, d)) {
        return false;
    }
    !t.walk(function).into_iter().any(|n| match t.kind(n) {
        K::Name { id, ctx } => id == name && *ctx != Ctx::Load,
        K::Global(names) | K::Nonlocal(names) => names.iter().any(|g| g == name),
        _ => false,
    })
}

/// `_argv_seams`: the calls that hand a parse of the command line a list made elsewhere. A parse
/// may be given the words of the command line after the script's name (a list `line` reads from
/// index 1), or a list only as `parse_args(<p>)` in a top-level function, `p` a
/// [`seam_parameter`]; a call of that function that leaves `p` out, passes None, passes those
/// words or passes its own such parameter on (the function then a seam in turn) hands on the
/// script's command line, any other call hands a list. None when a parse is given anything else,
/// or a seam function is named other than as the function of a call.
fn argv_seams(t: &Tree, line: &CommandLine) -> Option<HashSet<Id>> {
    let mut defs: IndexMap<String, Vec<Id>> = IndexMap::new();
    for &s in t.body() {
        if let Some(name) = def_name(t, s) {
            defs.entry(name.to_string()).or_default().push(s);
        }
    }
    let mut owner: HashMap<Id, Id> = HashMap::new();
    for fns in defs.values() {
        for &f in fns {
            if let K::FunctionDef { body, .. } = t.kind(f) {
                owner.extend(own_nodes(t, body).into_iter().map(|n| (n, f)));
            }
        }
    }
    let fn_name = |f: Id| def_name(t, f).unwrap_or_default();
    let walked = t.walk(t.root);
    let mut todo: Vec<(String, String)> = Vec::new();
    for &node in &walked {
        let K::Call {
            func,
            args,
            keywords,
        } = t.kind(node)
        else {
            continue;
        };
        let parses =
            matches!(t.kind(*func), K::Attribute { attr, .. } if PARSES.contains(&attr.as_str()));
        if !parses || (args.is_empty() && keywords.is_empty()) {
            continue;
        }
        if args.len() == 1 && keywords.is_empty() && line.level(t, args[0]) == Some(1) {
            continue;
        }
        let function = owner.get(&node).copied()?;
        let given = if args.len() == 1 && keywords.is_empty() {
            t.name_id(args[0])
        } else {
            None
        }?;
        let name = fn_name(function);
        if defs[name].len() != 1 || !seam_parameter(t, function, given) {
            return None;
        }
        todo.push((name.to_string(), given.to_string()));
    }
    let mut handed: HashSet<Id> = HashSet::new();
    if todo.is_empty() {
        return Some(handed);
    }
    let calls: Vec<(Id, Id, &str)> = walked
        .iter()
        .filter_map(|&n| match t.kind(n) {
            K::Call { func, .. } => t.name_id(*func).map(|callee| (n, *func, callee)),
            _ => None,
        })
        .collect();
    let called: HashSet<Id> = calls.iter().map(|&(_, func, _)| func).collect();
    let mut done: HashSet<(String, String)> = HashSet::new();
    while let Some(seam) = todo.pop() {
        if !done.insert(seam.clone()) {
            continue;
        }
        let (name, param) = seam;
        let named_otherwise = walked.iter().any(|&n| match t.kind(n) {
            K::Name { id, .. } => *id == name && !called.contains(&n),
            K::Alias {
                name: bound,
                asname,
            } => asname.as_deref().unwrap_or(bound.as_str()) == name,
            _ => false,
        });
        if defs[&name].len() != 1 || named_otherwise {
            return None;
        }
        let K::FunctionDef {
            args: arguments, ..
        } = t.kind(defs[&name][0])
        else {
            return None;
        };
        let K::Arguments {
            posonly,
            args: plain,
            ..
        } = t.kind(*arguments)
        else {
            return None;
        };
        let at = posonly
            .iter()
            .chain(plain)
            .position(|&p| matches!(t.kind(p), K::Arg { name: n, .. } if *n == param));
        for &(call, _, callee) in &calls {
            if callee != name {
                continue;
            }
            let K::Call { args, keywords, .. } = t.kind(call) else {
                continue;
            };
            let words: Vec<(Option<&str>, Id)> = keywords
                .iter()
                .filter_map(|&k| match t.kind(k) {
                    K::Keyword { arg, value } => {
                        Some((arg.as_deref().filter(|a| !a.is_empty()), *value))
                    }
                    _ => None,
                })
                .collect();
            if args.iter().any(|&a| matches!(t.kind(a), K::Starred { .. }))
                || words.iter().any(|(word, _)| word.is_none())
            {
                handed.insert(call);
                continue;
            }
            let value = match at {
                Some(i) if i < args.len() => Some(args[i]),
                _ => words
                    .iter()
                    .find(|(word, _)| *word == Some(param.as_str()))
                    .map(|&(_, v)| v),
            };
            let Some(value) = value.filter(|&v| !is_none(t, v) && line.level(t, v) != Some(1))
            else {
                continue;
            };
            if let (Some(passed), Some(caller)) = (t.name_id(value), owner.get(&call).copied()) {
                let caller_name = fn_name(caller);
                if defs[caller_name].len() == 1 && seam_parameter(t, caller, passed) {
                    todo.push((caller_name.to_string(), passed.to_string()));
                    continue;
                }
            }
            handed.insert(call);
        }
    }
    Some(handed)
}

/// `py_options`: what of a script's command line its call sites decide: its `store_true` options of
/// argparse when it parses its own command line once and nothing else can set one
/// ([`UNREAD_OPTIONS`], a list given to a parse other than its command line or a seam's,
/// [`argv_seams`]; an action of its own), and the words its tests of the command line hold
/// ([`CommandLine`]). Options with nothing to decide when it has neither. None, no run of it read
/// apart, when code may call a function by a name no code spells ([`UNREAD_MODES`]) or change its
/// command line, or the text does not parse.
pub fn py_options(text: &str) -> Option<PyOptions> {
    if unread_mode_re().search(text).is_some() && unread_mode_re().search(&code_of(text)).is_some()
    {
        return None;
    }
    let t = pyparse::parse(text).ok()?;
    let consts = module_constants(&t);
    let parses = parse_targets(&t);
    let mut line = CommandLine::new(&t, &parses, &BTreeSet::new());
    if !line.readable {
        return None;
    }
    let mut flags: IndexMap<String, String> = IndexMap::new();
    let mut valued: BTreeSet<String> = BTreeSet::new();
    let mut others: BTreeSet<String> = BTreeSet::new();
    let mut decided = (unread_option_re().search(text).is_none()
        || unread_option_re().search(&code_of(text)).is_none())
        && argv_seams(&t, &line).is_some();
    let tuples = string_tuples(&t);
    let loops = loop_strings(&t, &tuples);
    let walked = if decided { t.walk(t.root) } else { vec![] };
    for node in walked {
        let K::Call {
            func,
            args,
            keywords,
        } = t.kind(node)
        else {
            continue;
        };
        let K::Attribute { attr, .. } = t.kind(*func) else {
            continue;
        };
        if attr == "add_parser"
            && (keywords
                .iter()
                .any(|&k| matches!(keyword_arg(&t, k), None | Some("aliases")))
                || args.iter().any(|&a| matches!(t.kind(a), K::Starred { .. })))
        {
            // Another word may name the same parser: a test of the parser's name does not say
            // which word the command line holds.
            decided = false;
            break;
        }
        if attr != "add_argument" {
            continue;
        }
        let variants = argument_names(&t, node, &consts, &tuples, &loops);
        if variants.is_empty() {
            continue;
        }
        let kw = keywords_of(&t, keywords);
        let action = kw.get("action").copied();
        if action.is_some_and(|a| t.const_str(a).is_none()) {
            decided = false;
            break;
        }
        let word = action
            .and_then(|a| t.const_str(a))
            .unwrap_or("store")
            .to_string();
        let default = kw.get("default").copied();
        let default_false = default.is_none_or(|d| matches!(t.kind(d), K::Constant(C::False)));
        let nargs = kw.get("nargs").copied();
        let one = nargs.is_none_or(|n| matches!(t.kind(n), K::Constant(c) if c.equals_one()));
        for names in variants {
            if word == "store_true" && names.iter().all(|n| n.starts_with('-')) && default_false {
                let d = dest(&names, &kw, &t);
                for n in &names {
                    flags.insert(n.clone(), d.clone());
                }
                continue;
            }
            // Any other option sharing a dest with a flag can set it without the flag.
            others.insert(dest(&names, &kw, &t));
            if !NO_VALUE.contains(&word.as_str()) && one {
                valued.extend(names.iter().filter(|n| n.starts_with('-')).cloned());
            }
        }
    }
    let mut word_dests: BTreeSet<String> = BTreeSet::new();
    if decided {
        flags.retain(|_, d| !others.contains(d));
        word_dests = argparse_word_dests(&t, &consts, &tuples, &loops);
        line = CommandLine::new(&t, &parses, &word_dests);
    } else {
        flags.clear();
        valued.clear();
    }
    Some(PyOptions {
        flags,
        valued,
        words: line.words(),
        word_dests,
    })
}

/// A keyword argument's name; None for `**`.
fn keyword_arg(t: &Tree, k: Id) -> Option<&str> {
    match t.kind(k) {
        K::Keyword { arg, .. } => arg.as_deref().filter(|a| !a.is_empty()),
        _ => None,
    }
}

/// The named keyword arguments of a call, by their names.
fn keywords_of(t: &Tree, keywords: &[Id]) -> IndexMap<String, Id> {
    let mut kw: IndexMap<String, Id> = IndexMap::new();
    for &k in keywords {
        if let (Some(arg), K::Keyword { value, .. }) = (keyword_arg(t, k), t.kind(k)) {
            kw.insert(arg.to_string(), *value);
        }
    }
    kw
}

/// `_parse_targets`: the names an argparse parse of a command line binds its result to.
fn parse_targets(t: &Tree) -> BTreeSet<String> {
    let mut parsed: BTreeSet<String> = BTreeSet::new();
    for node in t.walk(t.root) {
        let K::Assign { targets, value } = t.kind(node) else {
            continue;
        };
        let parses = matches!(t.kind(*value), K::Call { func, .. }
            if matches!(t.kind(*func), K::Attribute { attr, .. } if PARSES.contains(&attr.as_str())));
        if !parses {
            continue;
        }
        for &target in targets {
            let first = match t.kind(target) {
                K::Tuple { elts, .. } if !elts.is_empty() => elts[0],
                _ => target,
            };
            if let Some(n) = t.name_id(first) {
                parsed.insert(n.to_string());
            }
        }
    }
    parsed
}

/// `_string_tuples`: the names a top-level assignment binds to a tuple of string literals and
/// nothing binds again, with their tuples' elements.
fn string_tuples(t: &Tree) -> HashMap<String, Vec<Id>> {
    let counts = binding_counts(t);
    let mut tuples: HashMap<String, Vec<Id>> = HashMap::new();
    for &stmt in t.body() {
        let (target, value) = match t.kind(stmt) {
            K::Assign { targets, value } if targets.len() == 1 => (targets[0], Some(*value)),
            K::AnnAssign { target, value, .. } => (*target, *value),
            _ => continue,
        };
        let Some(name) = t.name_id(target) else {
            continue;
        };
        if counts.get(name) != Some(&1) {
            continue;
        }
        if let Some(K::Tuple { elts, .. }) = value.map(|v| t.kind(v)) {
            if elts.iter().all(|&e| t.const_str(e).is_some()) {
                tuples.insert(name.to_string(), elts.clone());
            }
        }
    }
    tuples
}

/// `_loop_strings`: each name read in the body of a `for` over a tuple of `tuples` that the loop
/// binds and its body does not, with the tuple's name: `add_argument(flag)` in a loop over
/// `MODE_FLAGS` declares an option of each of its strings.
fn loop_strings(t: &Tree, tuples: &HashMap<String, Vec<Id>>) -> HashMap<Id, String> {
    let mut out: HashMap<Id, String> = HashMap::new();
    for node in t.walk(t.root) {
        let K::For {
            target, iter, body, ..
        } = t.kind(node)
        else {
            continue;
        };
        let (Some(name), Some(over)) = (t.name_id(*target), t.name_id(*iter)) else {
            continue;
        };
        if !tuples.contains_key(over) {
            continue;
        }
        let inside: Vec<Id> = body.iter().flat_map(|&s| t.walk(s)).collect();
        if inside
            .iter()
            .any(|&n| bound_names(t, n).iter().any(|b| b == name))
        {
            continue;
        }
        for n in inside {
            if matches!(t.kind(n), K::Name { id, ctx: Ctx::Load } if id == name) {
                out.insert(n, over.to_string());
            }
        }
    }
    out
}

/// `_argument_names`: the option strings of each argument an `add_argument` call declares: one of
/// each string of the tuple a loop's name takes ([`loop_strings`]), or the strings it spells as
/// themselves or by a module constant's name; none when it spells none.
fn argument_names(
    t: &Tree,
    call: Id,
    consts: &IndexMap<String, String>,
    tuples: &HashMap<String, Vec<Id>>,
    loops: &HashMap<Id, String>,
) -> Vec<Vec<String>> {
    let K::Call { args, .. } = t.kind(call) else {
        return vec![];
    };
    if let [only] = args.as_slice() {
        if let Some(over) = loops.get(only) {
            return tuples[over]
                .iter()
                .filter_map(|&e| t.const_str(e).map(|s| vec![s.to_string()]))
                .collect();
        }
    }
    // An option string is spelled as itself or by a module constant's name.
    let names: Vec<String> = args
        .iter()
        .filter_map(|&a| match t.const_str(a) {
            Some(s) => Some(s.to_string()),
            None => t.name_id(a).and_then(|n| consts.get(n).cloned()),
        })
        .collect();
    if names.is_empty() {
        vec![]
    } else {
        vec![names]
    }
}

/// `_word_dests`: the argparse dests only a word of the command line sets, as it is: a
/// positional that takes one word, which no other argument shares, and the dest of
/// `add_subparsers`, which no argument shares; none that code assigns. None at all when an
/// argument's dest cannot be read.
fn argparse_word_dests(
    t: &Tree,
    consts: &IndexMap<String, String>,
    tuples: &HashMap<String, Vec<Id>>,
    loops: &HashMap<Id, String>,
) -> BTreeSet<String> {
    let mut set_by: HashMap<String, usize> = HashMap::new();
    let mut single: BTreeSet<String> = BTreeSet::new();
    let mut subs: BTreeSet<String> = BTreeSet::new();
    let mut assigned: HashSet<String> = HashSet::new();
    for node in t.walk(t.root) {
        if let K::Attribute { attr, ctx, .. } = t.kind(node) {
            if *ctx != Ctx::Load {
                assigned.insert(attr.clone());
            }
        }
        let K::Call {
            func,
            args,
            keywords,
        } = t.kind(node)
        else {
            continue;
        };
        let K::Attribute { attr, .. } = t.kind(*func) else {
            continue;
        };
        let kw = keywords_of(t, keywords);
        let named = kw.get("dest").copied();
        if named.is_some_and(|d| t.const_str(d).is_none()) {
            return BTreeSet::new();
        }
        if attr == "add_subparsers" {
            if let Some(d) = named.and_then(|d| t.const_str(d)) {
                subs.insert(d.to_string());
            }
            continue;
        }
        if attr != "add_argument" {
            continue;
        }
        let variants = argument_names(t, node, consts, tuples, loops);
        if variants.is_empty()
            || keywords.iter().any(|&k| keyword_arg(t, k).is_none())
            || (variants.len() == 1 && variants[0].len() != args.len())
        {
            return BTreeSet::new();
        }
        for names in variants {
            let name = dest(&names, &kw, t);
            *set_by.entry(name.clone()).or_default() += 1;
            if names.len() == 1
                && !names[0].starts_with('-')
                && kw
                    .keys()
                    .all(|k| ["help", "metavar", "choices"].contains(&k.as_str()))
            {
                single.insert(name);
            }
        }
    }
    single
        .into_iter()
        .filter(|d| set_by.get(d) == Some(&1))
        .chain(subs.into_iter().filter(|d| !set_by.contains_key(d)))
        .filter(|d| !assigned.contains(d))
        .collect()
}

/// `_plain_sys`: whether the name `sys` is the module `sys` wherever it is read: every binding of it
/// is an `import sys`, and nothing is imported of `sys` or as another name (`from sys import
/// argv`, `import sys as s` read the command line by another name).
fn plain_sys(t: &Tree) -> bool {
    let mut plain = 0usize;
    for n in t.walk(t.root) {
        match t.kind(n) {
            K::ImportFrom {
                module: Some(m),
                level: 0,
                ..
            } if m == "sys" => return false,
            K::Import(names) => {
                for &a in names {
                    if let K::Alias { name, asname } = t.kind(a) {
                        if name == "sys" {
                            if asname.is_some() {
                                return false;
                            }
                            plain += 1;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    plain > 0 && binding_counts(t).get("sys") == Some(&plain)
}

/// `_ends_test`: whether a statement surely ends the block it is in: a `return`, a `raise`, a
/// `continue`, a `break`, or a call of `exit` of the module `sys` ([`plain_sys`]) as a statement.
fn ends_test(t: &Tree) -> impl Fn(Id) -> bool + '_ {
    let sys_bound = plain_sys(t);
    move |stmt: Id| match t.kind(stmt) {
        K::Return(_) | K::Raise { .. } | K::Continue | K::Break => true,
        K::Expr(call) => {
            sys_bound
                && matches!(t.kind(*call), K::Call { func, .. } if matches!(
                    t.kind(*func),
                    K::Attribute { value, attr, .. } if attr == "exit" && t.name_id(*value) == Some("sys")
                ))
        }
        _ => false,
    }
}

/// `_WordTest`: a test of the words of a run's command line ([`CommandLine`]).
#[derive(Clone, Debug)]
struct WordTest {
    /// the test holds only if the run's words hold every word of one of these
    alts: Vec<BTreeSet<String>>,
    /// the test is `!=` or `not in`: it fails only if they do
    negated: bool,
    /// the test holds exactly when they do (`w in argv` of a list from index 0 or 1)
    sure: bool,
}

/// `_CommandLine`: how a script reads its own command line, by its syntax. A list of its words is
/// `sys.argv` ([`plain_sys`]), a slice of one from a constant, or a parameter of a top-level
/// function that every call of it passes such a list for, of the same start, and that it never
/// binds; the level of each is the index of `sys.argv` it starts at ([`CommandLine::level`]). The
/// command line can be read when no code may change it: `sys.argv` is not bound, and none of these
/// lists but a slice (a copy) is handed anywhere but to an index, a test, a truth test, a read-only
/// method, a loop, a builtin that reads it, a parse of argparse or such a parameter. Its tests are
/// `w in argv`, `argv[i] == w`, `argv[i] in (w, ...)`, `argv[k:] == [w, ...]` and their negations, and the
/// same of a dest of argparse that only a word of the command line sets (`word_dests`, of a
/// parse's result, `parses`).
struct CommandLine {
    readable: bool,
    plain: bool,
    /// each name read that is such a list, and its level
    loads: HashMap<Id, i128>,
    /// each test of the words, by the comparison
    tests: HashMap<Id, WordTest>,
    /// the strings the tests spell
    spelled: HashSet<Id>,
}

impl CommandLine {
    fn new(t: &Tree, parses: &BTreeSet<String>, word_dests: &BTreeSet<String>) -> CommandLine {
        let walked = t.walk(t.root);
        let named_sys = walked.iter().any(|&n| t.name_id(n) == Some("sys"));
        let plain = plain_sys(t);
        let mut line = CommandLine {
            readable: plain || !named_sys,
            plain,
            loads: HashMap::new(),
            tests: HashMap::new(),
            spelled: HashSet::new(),
        };
        if !line.readable {
            return line;
        }
        let mut parents: HashMap<Id, Id> = HashMap::new();
        for &p in &walked {
            for c in t.children(p) {
                parents.insert(c, p);
            }
        }
        let bindings = binding_counts(t);
        let mut defs: IndexMap<String, Id> = IndexMap::new();
        for &s in t.body() {
            if let K::FunctionDef { name, .. } = t.kind(s) {
                if bindings.get(name) == Some(&1) {
                    defs.insert(name.clone(), s);
                }
            }
        }
        // A function named other than as the function of a call is called by no site read here.
        let mut calls: HashMap<String, Vec<Id>> = HashMap::new();
        for &node in &walked {
            let K::Name { id, ctx: Ctx::Load } = t.kind(node) else {
                continue;
            };
            if !defs.contains_key(id) {
                continue;
            }
            match parents.get(&node).map(|&c| (c, t.kind(c))) {
                Some((call, K::Call { func, .. })) if *func == node => {
                    calls.entry(id.clone()).or_default().push(call);
                }
                _ => {
                    defs.shift_remove(id);
                }
            }
        }
        let positional = |function: Id| -> Vec<String> {
            let K::FunctionDef { args, .. } = t.kind(function) else {
                return vec![];
            };
            let K::Arguments {
                posonly,
                args: plain,
                ..
            } = t.kind(*args)
            else {
                return vec![];
            };
            posonly
                .iter()
                .chain(plain)
                .filter_map(|&p| match t.kind(p) {
                    K::Arg { name, .. } => Some(name.clone()),
                    _ => None,
                })
                .collect()
        };
        let passed = |call: Id, function: Id, param: &str| -> Option<Id> {
            let K::Call { args, keywords, .. } = t.kind(call) else {
                return None;
            };
            if args.iter().any(|&a| matches!(t.kind(a), K::Starred { .. }))
                || keywords.iter().any(|&k| keyword_arg(t, k).is_none())
            {
                return None;
            }
            match positional(function).iter().position(|p| p == param) {
                Some(i) if i < args.len() => Some(args[i]),
                _ => keywords.iter().find_map(|&k| match t.kind(k) {
                    K::Keyword { value, .. } if keyword_arg(t, k) == Some(param) => Some(*value),
                    _ => None,
                }),
            }
        };
        // Each parameter (function, name) that is such a list, by its level.
        let mut params: HashMap<(String, String), i128> = HashMap::new();
        let mut changed = true;
        while changed {
            changed = false;
            for (name, &function) in &defs {
                let K::FunctionDef { args, .. } = t.kind(function) else {
                    continue;
                };
                let K::Arguments {
                    posonly,
                    args: plain,
                    kwonly,
                    ..
                } = t.kind(*args)
                else {
                    continue;
                };
                let inside = t.walk(function);
                for &p in posonly.iter().chain(plain).chain(kwonly) {
                    let K::Arg { name: param, .. } = t.kind(p) else {
                        continue;
                    };
                    let key = (name.clone(), param.clone());
                    if params.contains_key(&key) || !calls.contains_key(name) {
                        continue;
                    }
                    let bound: usize = inside
                        .iter()
                        .map(|&n| bound_names(t, n).iter().filter(|b| *b == param).count())
                        .sum();
                    if bound != 1 {
                        continue;
                    }
                    let levels: BTreeSet<Option<i128>> = calls[name]
                        .iter()
                        .map(|&c| passed(c, function, param).and_then(|v| line.level(t, v)))
                        .collect();
                    if let [Some(level)] = levels.into_iter().collect::<Vec<_>>().as_slice() {
                        params.insert(key, *level);
                        for &n in &inside {
                            if matches!(t.kind(n), K::Name { id, ctx: Ctx::Load } if id == param) {
                                line.loads.insert(n, *level);
                            }
                        }
                        changed = true;
                    }
                }
            }
        }
        let held = |e: Id| -> bool {
            // Whether a list of the words that is no copy goes only where nothing changes it.
            let Some(&p) = parents.get(&e) else {
                return false;
            };
            match t.kind(p) {
                K::Subscript { value, ctx, .. } => return *value == e && *ctx == Ctx::Load,
                K::Compare { .. } | K::FormattedValue { .. } => return true,
                // `not` is the one that takes a list; any other raises.
                K::UnaryOp { .. } => return true,
                K::If { test, .. } | K::While { test, .. } | K::IfExp { test, .. } => {
                    return *test == e
                }
                K::Attribute { attr, .. } => {
                    return LIST_READ_METHODS.contains(&attr.as_str())
                        && parents.get(&p).is_some_and(
                            |&c| matches!(t.kind(c), K::Call { func, .. } if *func == p),
                        );
                }
                K::For { iter, .. } | K::Comprehension { iter, .. } => return *iter == e,
                _ => {}
            }
            let (call, key) = match t.kind(p) {
                K::Keyword { .. } => (parents.get(&p).copied(), keyword_arg(t, p)),
                _ => (Some(p), None),
            };
            let Some(K::Call { func, args, .. }) = call.map(|c| t.kind(c)) else {
                return false;
            };
            if key.is_none() && !args.contains(&e) {
                return false;
            }
            match t.kind(*func) {
                K::Attribute { attr, .. } => {
                    PARSES.contains(&attr.as_str()) && key.is_none() && args.as_slice() == [e]
                }
                K::Name { id: f, .. } => {
                    if LIST_READERS.contains(&f.as_str())
                        && !bindings.contains_key(f)
                        && key.is_none()
                    {
                        return true;
                    }
                    let Some(&function) = defs.get(f) else {
                        return false;
                    };
                    let key = match key {
                        Some(k) => Some(k.to_string()),
                        None => {
                            let at = args.iter().position(|&a| a == e).unwrap_or(usize::MAX);
                            positional(function).get(at).cloned()
                        }
                    };
                    key.is_some_and(|k| params.contains_key(&(f.clone(), k)))
                }
                _ => false,
            }
        };
        for &node in &walked {
            let bare = matches!(t.kind(node), K::Attribute { value, attr, .. }
                if attr == "argv" && t.name_id(*value) == Some("sys"))
                || line.loads.contains_key(&node);
            if bare && !held(node) {
                line.readable = false;
                line.loads.clear();
                return line;
            }
        }
        // One word of the run's command line, or a dest only such a word sets.
        let subject = |line: &CommandLine, e: Id| -> bool {
            match t.kind(e) {
                K::Subscript { value, slice, .. } => match t.kind(*slice) {
                    K::Constant(C::Int(Some(i))) => line
                        .level(t, *value)
                        .is_some_and(|inner| *i >= 0 && inner + *i >= 1),
                    _ => false,
                },
                K::Attribute { value, attr, .. } => {
                    t.name_id(*value).is_some_and(|v| parses.contains(v))
                        && word_dests.contains(attr)
                }
                _ => false,
            }
        };
        let strings = |e: Id, lists_only: bool| -> Option<Vec<Id>> {
            let elts = match t.kind(e) {
                K::List { elts, .. } => elts,
                K::Tuple { elts, .. } | K::Set(elts) if !lists_only => elts,
                _ => return None,
            };
            elts.iter()
                .all(|&x| t.const_str(x).is_some())
                .then(|| elts.clone())
        };
        let text = |e: Id| t.const_str(e).unwrap_or_default().to_string();
        for &node in &walked {
            let K::Compare {
                left,
                ops,
                comparators,
            } = t.kind(node)
            else {
                continue;
            };
            if ops.len() != 1 {
                continue;
            }
            let (op, left, right) = (ops[0], *left, comparators[0]);
            let mut found: Option<(Vec<Id>, Vec<BTreeSet<String>>, bool)> = None;
            match op {
                CmpOp::In | CmpOp::NotIn => {
                    let inner = line.level(t, right);
                    let word = t.const_str(left);
                    if let (Some(w), Some(inner)) = (word, inner) {
                        if inner >= 1 || w.starts_with('-') {
                            found = Some((
                                vec![left],
                                vec![BTreeSet::from([w.to_string()])],
                                inner <= 1,
                            ));
                        }
                    } else if subject(&line, left) {
                        if let Some(words) = strings(right, false).filter(|w| !w.is_empty()) {
                            let alts = words.iter().map(|&w| BTreeSet::from([text(w)])).collect();
                            found = Some((words, alts, false));
                        }
                    }
                }
                CmpOp::Eq | CmpOp::NotEq => {
                    for (a, b) in [(left, right), (right, left)] {
                        if subject(&line, a) && t.const_str(b).is_some() {
                            found = Some((vec![b], vec![BTreeSet::from([text(b)])], false));
                            break;
                        }
                        let inner = line.level(t, a);
                        if let (Some(inner), Some(words)) = (inner, strings(b, true)) {
                            if inner >= 1 && !words.is_empty() {
                                let alt = words.iter().map(|&w| text(w)).collect();
                                found = Some((words, vec![alt], false));
                                break;
                            }
                        }
                    }
                }
                _ => {}
            }
            if let Some((spelled, alts, sure)) = found {
                let negated = matches!(op, CmpOp::NotEq | CmpOp::NotIn);
                line.tests.insert(
                    node,
                    WordTest {
                        alts,
                        negated,
                        sure,
                    },
                );
                line.spelled.extend(spelled);
            }
        }
        line
    }

    /// The index of `sys.argv` the list `e` starts at, if it is a list of the command line's
    /// words this reader follows; None otherwise.
    fn level(&self, t: &Tree, e: Id) -> Option<i128> {
        if !self.readable {
            return None;
        }
        match t.kind(e) {
            K::Attribute { value, attr, .. }
                if attr == "argv" && t.name_id(*value) == Some("sys") && self.plain =>
            {
                Some(0)
            }
            K::Subscript { value, slice, .. } => {
                let K::Slice {
                    lower,
                    upper: None,
                    step: None,
                } = t.kind(*slice)
                else {
                    return None;
                };
                let start = match lower {
                    None => 0,
                    Some(low) => match t.kind(*low) {
                        K::Constant(C::Int(Some(v))) if *v >= 0 => *v,
                        _ => return None,
                    },
                };
                Some(self.level(t, *value)? + start)
            }
            K::Name { ctx: Ctx::Load, .. } => self.loads.get(&e).copied(),
            _ => None,
        }
    }

    /// Every word a test reads.
    fn words(&self) -> BTreeSet<String> {
        self.tests
            .values()
            .flat_map(|test| test.alts.iter().flatten().cloned())
            .collect()
    }
}

/// The lists of statements a node holds (the fields of `ast` whose items are statements).
fn stmt_lists(t: &Tree, node: Id) -> Vec<&[Id]> {
    match t.kind(node) {
        K::Module { body }
        | K::FunctionDef { body, .. }
        | K::ClassDef { body, .. }
        | K::With { body, .. }
        | K::ExceptHandler { body, .. }
        | K::MatchCase { body, .. } => vec![body.as_slice()],
        K::For { body, orelse, .. }
        | K::While { body, orelse, .. }
        | K::If { body, orelse, .. } => {
            vec![body.as_slice(), orelse.as_slice()]
        }
        K::Try {
            body,
            orelse,
            finalbody,
            ..
        } => vec![body.as_slice(), orelse.as_slice(), finalbody.as_slice()],
        _ => vec![],
    }
}

/// A block as far as a run goes in it: up to and with the first statement `cuts` says ends it.
fn block<'s>(stmts: &'s [Id], cuts: &dyn Fn(Id) -> bool) -> &'s [Id] {
    match stmts.iter().position(|&s| cuts(s)) {
        Some(i) => &stmts[..=i],
        None => stmts,
    }
}

/// `ast.iter_child_nodes`, each list of statements cut by [`block`].
fn run_children(t: &Tree, node: Id, cuts: &dyn Fn(Id) -> bool) -> Vec<Id> {
    let mut dropped: HashSet<Id> = HashSet::new();
    for list in stmt_lists(t, node) {
        dropped.extend(&list[block(list, cuts).len()..]);
    }
    let mut children = t.children(node);
    children.retain(|c| !dropped.contains(c));
    children
}

/// `_TEMP_WITH`, `_TEMP_CALL`: the functions of `tempfile` that make a directory for the code and
/// give its path: the value a `with` binds of the first, and what the second returns. The third
/// positional argument of each, or a `dir` keyword, places the directory, perhaps in the tree.
const TEMP_WITH: &str = "TemporaryDirectory";
const TEMP_CALL: &str = "mkdtemp";

/// `_TempPaths`: which expressions of a module are paths under a directory the code makes for
/// itself with `tempfile` ([`TEMP_WITH`], [`TEMP_CALL`], given no place for it): what a `with` of
/// the first binds, what the second returns, a name every binding of which in its scope
/// ([`Flow::resolve`]) is one of these, a class of `pathlib` or `str` called on one alone, and one
/// `/` a string that does not leave it (no leading "/", no ".." segment). A string joined onto
/// such a path names a file of that directory and nothing of the tree. A module that can bind a
/// name by a computed name has none, and so has one that binds `tempfile`, `pathlib`, a name it
/// imports of them or `str` again. A parameter is one where every call of its function passes it
/// one ([`TempPaths::passed`]).
struct TempPaths<'a> {
    t: &'a Tree,
    /// the top-level functions code outside the module may call; None for every one
    outside: Option<BTreeSet<String>>,
    flow: Flow<'a>,
    dynamic: bool,
    /// each name an import binds once to one of the two modules, or to a name of one
    modules: HashMap<String, String>,
    imported: HashMap<String, (String, String)>,
    str_free: bool,
    /// every binding of each name, by the scope that holds it
    binds: HashMap<(Id, String), Vec<Id>>,
    names: HashMap<(Id, String), bool>,
}

impl<'a> TempPaths<'a> {
    fn new(t: &'a Tree, outside: Option<BTreeSet<String>>) -> Self {
        let walked = t.walk(t.root);
        let bindings = binding_counts(t);
        let once = |name: &str| bindings.get(name) == Some(&1);
        let dynamic = walked.iter().any(|&n| dynamic(t, n));
        let mut modules: HashMap<String, String> = HashMap::new();
        let mut imported: HashMap<String, (String, String)> = HashMap::new();
        for &node in &walked {
            match t.kind(node) {
                K::Import(names) => {
                    for &a in names {
                        if let K::Alias { name, asname } = t.kind(a) {
                            let bound = asname.as_deref().unwrap_or(name);
                            if (name == "tempfile" || name == "pathlib") && once(bound) {
                                modules.insert(bound.to_string(), name.clone());
                            }
                        }
                    }
                }
                K::ImportFrom {
                    module: Some(m),
                    names,
                    level: 0,
                } if m == "tempfile" || m == "pathlib" => {
                    for &a in names {
                        if let K::Alias { name, asname } = t.kind(a) {
                            let bound = asname.as_deref().unwrap_or(name);
                            if once(bound) {
                                imported.insert(bound.to_string(), (m.clone(), name.clone()));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let flow = Flow::new(t);
        let mut binds: HashMap<(Id, String), Vec<Id>> = HashMap::new();
        for &node in &walked {
            if node == t.root {
                continue;
            }
            for name in bound_names(t, node) {
                let scope = flow.resolve(node, &name);
                binds.entry((scope, name)).or_default().push(node);
            }
        }
        TempPaths {
            t,
            outside,
            flow,
            dynamic,
            modules,
            imported,
            str_free: !bindings.contains_key("str"),
            binds,
            names: HashMap::new(),
        }
    }

    /// Whether `f` is a function of `names` of `module`, read off it or imported from it.
    fn of(&self, f: Id, module: &str, names: &[&str]) -> bool {
        match self.t.kind(f) {
            K::Attribute { value, attr, .. } => match self.t.name_id(*value) {
                Some(v) => {
                    self.modules.get(v).is_some_and(|m| m == module)
                        && names.contains(&attr.as_str())
                }
                None => false,
            },
            K::Name { id, .. } => self
                .imported
                .get(id)
                .is_some_and(|(m, n)| m == module && names.contains(&n.as_str())),
            _ => false,
        }
    }

    /// Whether `e` calls `function` of `tempfile` with no place for the directory.
    fn made(&self, e: Id, function: &str) -> bool {
        let t = self.t;
        let K::Call {
            func,
            args,
            keywords,
        } = t.kind(e)
        else {
            return false;
        };
        self.of(*func, "tempfile", &[function])
            && args.len() < 3
            && !args.iter().any(|&a| matches!(t.kind(a), K::Starred { .. }))
            && keywords.iter().all(|&k| {
                matches!(t.kind(k), K::Keyword { arg: Some(a), .. } if !a.is_empty() && a != "dir")
            })
    }

    /// Whether `e` is a path under a directory the code made (the type's rule).
    fn path(&mut self, e: Id) -> bool {
        if self.dynamic {
            return false;
        }
        let t = self.t;
        match t.kind(e) {
            K::Name { id, ctx } => *ctx == Ctx::Load && self.name(e, id),
            K::Call {
                func,
                args,
                keywords,
            } => {
                if self.made(e, TEMP_CALL) {
                    return true;
                }
                let wraps = self.of(*func, "pathlib", &PATH_CLASSES)
                    || (t.name_id(*func) == Some("str") && self.str_free);
                wraps
                    && args.len() == 1
                    && keywords.is_empty()
                    && !matches!(t.kind(args[0]), K::Starred { .. })
                    && self.path(args[0])
            }
            K::BinOp {
                left,
                op: BinOpKind::Div,
                right,
            } => match t.const_str(*right) {
                Some(r) => {
                    !r.starts_with('/') && !r.split('/').any(|s| s == "..") && self.path(*left)
                }
                None => false,
            },
            _ => false,
        }
    }

    fn name(&mut self, e: Id, id: &str) -> bool {
        let key = (self.flow.resolve(e, id), id.to_string());
        if let Some(&known) = self.names.get(&key) {
            return known;
        }
        // A name bound through itself is none while it is read: the answer can only narrow.
        self.names.insert(key.clone(), false);
        let binds = self.binds.get(&key).cloned().unwrap_or_default();
        let got = !binds.is_empty() && binds.iter().all(|&b| self.binds_path(b));
        self.names.insert(key, got);
        got
    }

    /// Whether a binding of a name binds it to such a path: a `with`'s target, or the one target
    /// of an assignment of one.
    fn binds_path(&mut self, node: Id) -> bool {
        let t = self.t;
        if matches!(t.kind(node), K::Arg { .. }) {
            return self.passed(node);
        }
        if !matches!(t.kind(node), K::Name { .. }) {
            return false;
        }
        let Some(&p) = self.flow.parents.get(&node) else {
            return false;
        };
        match t.kind(p) {
            K::WithItem { context, vars } => *vars == Some(node) && self.made(*context, TEMP_WITH),
            K::Assign { targets, value } => {
                targets.len() == 1 && targets[0] == node && self.path(*value)
            }
            K::AnnAssign {
                target,
                value: Some(value),
                simple: true,
                ..
            } => *target == node && self.path(*value),
            _ => false,
        }
    }

    /// `_TempPaths._passed`: whether every call of the function `param` is a parameter of passes
    /// it such a path, by its place or its name. Every call is read only of an undecorated
    /// function its definition alone binds, in a function's scope, or in the module's where no
    /// code outside the module may call it (`outside`), and that every name of which calls; any
    /// other takes what a caller this reader does not see gives it (the tree's root).
    fn passed(&mut self, param: Id) -> bool {
        let t = self.t;
        let K::Arg { name: wanted, .. } = t.kind(param) else {
            return false;
        };
        let Some(&arguments) = self.flow.parents.get(&param) else {
            return false;
        };
        let Some(&function) = self.flow.parents.get(&arguments) else {
            return false;
        };
        let (
            K::Arguments {
                posonly,
                args,
                kwonly,
                ..
            },
            K::FunctionDef {
                name, decorators, ..
            },
        ) = (t.kind(arguments), t.kind(function))
        else {
            return false;
        };
        if !decorators.is_empty() {
            return false;
        }
        let at = posonly.iter().chain(args).position(|&p| p == param);
        if at.is_none() && !kwonly.contains(&param) {
            return false;
        }
        let scope = self.flow.resolve(function, name);
        if matches!(t.kind(scope), K::ClassDef { .. }) {
            return false;
        }
        if scope == t.root && self.outside.as_ref().is_none_or(|o| o.contains(name)) {
            return false;
        }
        let key = (scope, name.clone());
        let calls = self.flow.loads.get(&key).cloned().unwrap_or_default();
        if self.binds.get(&key).map(Vec::as_slice) != Some(&[function][..]) || calls.is_empty() {
            return false;
        }
        for r in calls {
            let Some(K::Call {
                func,
                args: given,
                keywords,
            }) = self.flow.parents.get(&r).map(|&c| t.kind(c))
            else {
                return false;
            };
            if *func != r
                || given
                    .iter()
                    .any(|&a| matches!(t.kind(a), K::Starred { .. }))
                || keywords.iter().any(
                    |&k| !matches!(t.kind(k), K::Keyword { arg: Some(a), .. } if !a.is_empty()),
                )
            {
                return false;
            }
            let value = match at {
                Some(i) if i < given.len() => Some(given[i]),
                _ => keywords.iter().find_map(|&k| match t.kind(k) {
                    K::Keyword {
                        arg: Some(a),
                        value,
                    } if a == wanted => Some(*value),
                    _ => None,
                }),
            };
            if !value.is_some_and(|v| self.path(v)) {
                return false;
            }
        }
        true
    }
}

/// `_py_reached`: the nodes a run reaches when its command line holds the `store_true` options
/// whose dests are `given`: never the body of a test of an option not given, nor of a test of the
/// command line's words ([`CommandLine`]) that holds none of its alternatives (a run given
/// [`WORD_DEST`] and a word for each word it holds), nor the `else` of one that surely holds; nor a
/// statement of a block after one that surely ends it ([`ends_test`]) or after a test of an
/// option given, in a run alone, or of the words that surely holds, whose body surely ends it; a
/// function only where a reached node names it or a decorator other than a standard wrapper may
/// keep it; a call that hands a parse a list made elsewhere ([`argv_seams`]) gives every dest
/// where it is reached. None, the whole text, when a reached node can reach a definition by a
/// computed name.
fn py_reached(t: &Tree, opts: &PyOptions, given: &BTreeSet<String>) -> Option<Vec<Id>> {
    let mut dests: BTreeSet<String> = opts.flags.values().cloned().collect();
    let parsed = parse_targets(t);
    let tuples = string_tuples(t);
    let loops = loop_strings(t, &tuples);
    let line = CommandLine::new(t, &parsed, &opts.word_dests);
    let mut declared: HashSet<Id> = line.spelled.clone();
    let handed = argv_seams(t, &line).unwrap_or_default();
    let every: BTreeSet<String> = opts
        .flags
        .values()
        .cloned()
        .chain(opts.words.iter().map(|w| format!("{WORD_DEST}{w}")))
        .collect();
    for node in t.walk(t.root) {
        match t.kind(node) {
            K::Attribute { attr, ctx, .. } if *ctx != Ctx::Load => {
                dests.remove(attr);
            }
            K::Call { func, args, .. } => {
                let K::Attribute { attr, .. } = t.kind(*func) else {
                    continue;
                };
                if !["add_argument", "add_parser", "add_subparsers"].contains(&attr.as_str()) {
                    continue;
                }
                declared.extend(t.walk(node));
                if let [only] = args.as_slice() {
                    if let Some(over) = loops.get(only).filter(|_| attr == "add_argument") {
                        // The strings of a tuple a loop declares an option of each of declare them.
                        declared.extend(tuples[over].iter().copied());
                    }
                }
            }
            _ => {}
        }
    }
    let mut defs: IndexMap<String, Id> = IndexMap::new();
    for &s in t.body() {
        if let Some(name) = def_name(t, s) {
            defs.insert(name.to_string(), s);
        }
    }
    let ends = ends_test(t);
    let wrapper = wrapper_test(t);
    let consts = module_constants(t);
    // A constant's string is bound once at the top and spelled where its name is read: in
    // `add_argument` it declares an option, anywhere else it may run the script with it.
    let bound: HashSet<Id> = t
        .body()
        .iter()
        .filter_map(|&s| match t.kind(s) {
            K::Assign { targets, value } if !targets.is_empty() => Some((targets[0], *value)),
            K::AnnAssign {
                target,
                value: Some(value),
                ..
            } => Some((*target, *value)),
            _ => None,
        })
        .filter(|(target, _)| t.name_id(*target).is_some_and(|n| consts.contains_key(n)))
        .map(|(_, value)| value)
        .collect();
    let mut on: BTreeSet<String> = given.clone();
    // An inert value's strings are read where its name is ([`inert_bindings`]), as an
    // importer's are.
    let values = inert_bindings(t);
    let deferred: HashSet<Id> = values.values().flatten().copied().collect();
    // A test of an option of the run's (`if args.x:`): the option.
    let option_test = |test: Id| -> Option<&String> {
        match t.kind(test) {
            K::Attribute { value, attr, .. }
                if t.name_id(*value).is_some_and(|v| parsed.contains(v))
                    && dests.contains(attr) =>
            {
                Some(attr)
            }
            _ => None,
        }
    };
    // While no reached code runs the script again with other options, the run is this one
    // alone: an option it is given holds, so the `else` of a test of it is not reached.
    let mut alone = true;
    let word = |w: &String| format!("{WORD_DEST}{w}");
    loop {
        // Whether a test of the words surely holds (true) or surely fails (false) in this run.
        let decided = |test: Id| -> Option<bool> {
            let w = line.tests.get(&test)?;
            if !w
                .alts
                .iter()
                .any(|alt| alt.iter().all(|x| on.contains(&word(x))))
            {
                return Some(w.negated);
            }
            if alone
                && w.sure
                && w.alts.len() == 1
                && w.alts[0].iter().all(|x| given.contains(&word(x)))
            {
                return Some(!w.negated);
            }
            None
        };
        // A run goes no further in a block than a statement that surely ends it, or an `if` of
        // an option it is given, alone, or of a test of the words that surely holds, whose body
        // surely ends it (`if args.selftest: return`).
        let cuts = |s: Id| -> bool {
            if ends(s) {
                return true;
            }
            match t.kind(s) {
                K::If { test, body, .. } => {
                    (alone && option_test(*test).is_some_and(|o| given.contains(o))
                        || decided(*test) == Some(true))
                        && body.last().is_some_and(|&b| ends(b))
                }
                _ => false,
            }
        };
        let mut roots: Vec<Id> = Vec::new();
        let mut named: HashSet<String> = HashSet::new();
        let enter = |d: Id, roots: &mut Vec<Id>, named: &mut HashSet<String>| {
            if let Some(name) = def_name(t, d) {
                named.insert(name.to_string());
            }
            match t.kind(d) {
                K::ClassDef { body, .. } => roots.extend(body.iter().filter(|&&s| is_def(t, s))),
                K::FunctionDef { body, .. } => roots.extend(block(body, &cuts)),
                _ => {}
            }
        };
        for &stmt in block(t.body(), &cuts) {
            match t.kind(stmt) {
                K::ClassDef { body, .. } => {
                    definition_roots(t, stmt, &mut roots);
                    let own: Vec<Id> = body.iter().copied().filter(|&s| !is_def(t, s)).collect();
                    roots.extend(block(&own, &cuts));
                }
                K::FunctionDef {
                    name, decorators, ..
                } => {
                    definition_roots(t, stmt, &mut roots);
                    // A decorator other than a standard wrapper may keep the function.
                    if !decorators.iter().all(|&d| wrapper(d)) && !named.contains(name) {
                        enter(stmt, &mut roots, &mut named);
                    }
                }
                K::AnnAssign { annotation, .. } if deferred.contains(&stmt) => {
                    roots.push(*annotation)
                }
                _ if deferred.contains(&stmt) => {}
                _ => roots.push(stmt),
            }
        }
        let mut out = Vec::new();
        let mut valued: HashSet<String> = HashSet::new();
        let mut computed = false;
        let mut more: BTreeSet<String> = BTreeSet::new();
        while let Some(node) = roots.pop() {
            out.push(node);
            computed = computed || dynamic(t, node);
            if let K::Name { id, ctx: Ctx::Load } = t.kind(node) {
                if values.contains_key(id) && valued.insert(id.clone()) {
                    for &s in &values[id] {
                        if let K::Assign { value, .. }
                        | K::AnnAssign {
                            value: Some(value), ..
                        } = t.kind(s)
                        {
                            roots.push(*value);
                        }
                    }
                }
            }
            if let K::If { test, body, orelse } = t.kind(node) {
                if option_test(*test).is_some_and(|o| !on.contains(o)) {
                    roots.push(*test);
                    roots.extend(block(orelse, &cuts));
                    continue;
                }
                if let Some(holds) = decided(*test) {
                    // A test of the words that surely holds or fails reaches only the branch it
                    // takes.
                    roots.push(*test);
                    roots.extend(block(if holds { body } else { orelse }, &cuts));
                    continue;
                }
            }
            if handed.contains(&node) {
                // The run parses a list made elsewhere: any option may hold from here on.
                more.extend(every.iter().cloned());
            }
            if let K::If { test, body, .. } = t.kind(node) {
                if alone && option_test(*test).is_some_and(|o| given.contains(o)) {
                    roots.push(*test);
                    roots.extend(block(body, &cuts));
                    continue;
                }
            }
            if let Some(n) = t
                .name_id(node)
                .filter(|n| defs.contains_key(*n) && !named.contains(*n))
            {
                enter(defs[n], &mut roots, &mut named);
            } else if let Some(s) = match t.kind(node) {
                K::Name { id, ctx: Ctx::Load } if !declared.contains(&node) => {
                    consts.get(id).map(String::as_str)
                }
                _ => t
                    .const_str(node)
                    .filter(|_| !declared.contains(&node) && !bound.contains(&node)),
            } {
                more.extend(dests_of(opts, s));
            }
            roots.extend(run_children(t, node, &cuts));
        }
        if computed {
            return None;
        }
        if alone && !more.is_empty() {
            alone = false;
            on.extend(more);
            continue;
        }
        if more.is_subset(&on) {
            return Some(out);
        }
        on.extend(more);
    }
}

/// `_dests_of`: the dests a run is given where its command line holds `word`: the flag it
/// spells, and the word itself where a test reads it.
fn dests_of(opts: &PyOptions, word: &str) -> BTreeSet<String> {
    let mut got: BTreeSet<String> = opts
        .flags
        .iter()
        .filter(|(o, _)| *o == word)
        .map(|(_, d)| d.clone())
        .collect();
    if opts.words.contains(word) {
        got.insert(format!("{WORD_DEST}{word}"));
    }
    got
}

fn use_names(uses: &mut IndexMap<String, Names>, module: &str, names: Names) {
    let before = uses
        .entry(module.to_string())
        .or_insert_with(|| Some(BTreeSet::new()));
    match (names, before.as_mut()) {
        (Some(names), Some(set)) => set.extend(names),
        _ => *before = None,
    }
}

/// `python_refs`: what a python text names; None when it does not parse. With `given`, only the
/// code a run with those options reaches; with `used`, the code importing it reaches.
pub fn python_refs(
    text: &str,
    given: Option<&BTreeSet<String>>,
    used: Option<&BTreeSet<String>>,
) -> Option<PyRefs> {
    let t = pyparse::parse(text).ok()?;
    let lines = py::splitlines(text);
    let reached = match (used, given) {
        (Some(used), _) => lib_reached(&t, used, &lines),
        (None, Some(given)) => py_options(text).and_then(|opts| py_reached(&t, &opts, given)),
        (None, None) => None,
    };
    let consts = module_constants(&t);
    let walked = t.walk(t.root);
    let bare: HashSet<Id> = walked
        .iter()
        .filter_map(|&n| match t.kind(n) {
            K::Expr(v) if t.const_str(*v).is_some() => Some(*v),
            _ => None,
        })
        .collect();
    // The `/` whose right operand each string is, for [`TempPaths`].
    let joined: HashMap<Id, Id> = walked
        .iter()
        .filter_map(|&n| match t.kind(n) {
            K::BinOp {
                op: BinOpKind::Div,
                right,
                ..
            } => Some((*right, n)),
            _ => None,
        })
        .collect();
    let reached_ids: Option<HashSet<Id>> = reached.as_ref().map(|r| r.iter().copied().collect());
    let nodes = reached.unwrap_or(walked);
    // Who may call a top-level function but the module's own code: nobody in a run, its
    // importers' names in a module imported, anybody in the whole text.
    let outside: Option<BTreeSet<String>> = match (used, given) {
        (Some(used), _) => Some(used.clone()),
        (None, Some(_)) => Some(BTreeSet::new()),
        (None, None) => None,
    };
    let mut temps: Option<TempPaths> = None;
    let mut consumed: HashSet<Id> = HashSet::new();
    let mut imports: Vec<String> = Vec::new();
    let mut found: Vec<(String, bool)> = Vec::new();
    let mut cargo = Vec::new();
    let mut runs_lane = false;
    let mut flow: Option<Flow> = None;
    let mut bound: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut uses: IndexMap<String, Names> = IndexMap::new();
    let mut reads: Option<Reads> = None;
    let mut verdicts: IndexMap<(String, bool), (bool, Conds)> = IndexMap::new();
    // Whether the value of a path is read ([`Reads`]): one only compared, matched, printed or
    // kept as data names nothing; one handed to another text waits for its verdict.
    let mut take = |node: Id, candidate: String, runs: bool| {
        let reads =
            reads.get_or_insert_with(|| Reads::new(&t, reached_ids.clone(), outside.clone()));
        let (read, conds) = reads.ends(node);
        found.push((candidate.clone(), runs));
        let held = verdicts.entry((candidate, runs)).or_default();
        held.0 = held.0 || read;
        if held.0 {
            held.1.clear();
        } else {
            held.1.extend(conds);
        }
    };
    for &node in &nodes {
        if let K::List { elts, .. } | K::Tuple { elts, .. } = t.kind(node) {
            let words: Vec<&str> = elts.iter().filter_map(|&e| t.const_str(e)).collect();
            if let Some(argv) = cargo_argv(&t, elts, &consts) {
                // A list is an argv only where it can reach a call: a row of data that holds
                // the word is not one.
                if flow.get_or_insert_with(|| Flow::new(&t)).reaches_call(node) {
                    cargo.push(argv);
                }
            }
            runs_lane = runs_lane
                || (words.iter().any(|w| w.ends_with("run-ci.sh")) && words.contains(&"--layer"));
        }
        match t.kind(node) {
            K::Import(names) => {
                for &alias in names {
                    let K::Alias { name, asname } = t.kind(alias) else {
                        continue;
                    };
                    let module = name.split('.').next().unwrap_or("").to_string();
                    imports.push(module.clone());
                    if name.contains('.') {
                        use_names(&mut uses, &module, None);
                    } else {
                        bound
                            .entry(asname.clone().unwrap_or_else(|| module.clone()))
                            .or_default()
                            .insert(module.clone());
                        use_names(&mut uses, &module, Some(BTreeSet::new()));
                    }
                }
            }
            K::ImportFrom {
                module: Some(module),
                names,
                level: 0,
            } if !module.is_empty() => {
                let top = module.split('.').next().unwrap_or("").to_string();
                imports.push(top.clone());
                let aliases: Vec<&str> = names
                    .iter()
                    .filter_map(|&a| match t.kind(a) {
                        K::Alias { name, .. } => Some(name.as_str()),
                        _ => None,
                    })
                    .collect();
                let star = module.contains('.') || aliases.contains(&"*");
                use_names(
                    &mut uses,
                    &top,
                    if star {
                        None
                    } else {
                        Some(aliases.iter().map(|s| s.to_string()).collect())
                    },
                );
            }
            K::Call { func, args, .. } => {
                let name = match t.kind(*func) {
                    K::Attribute { attr, .. } => Some(attr.as_str()),
                    K::Name { id, .. } => Some(id.as_str()),
                    _ => None,
                };
                if name == Some("import_module") {
                    if let Some(first) = args.first().and_then(|&a| t.const_str(a)) {
                        let top = first.split('.').next().unwrap_or("").to_string();
                        imports.push(top.clone());
                        use_names(&mut uses, &top, None);
                    }
                }
            }
            K::BinOp {
                op: wz_corpus::ast::BinOpKind::Div,
                ..
            } if !consumed.contains(&node) => {
                let segs = div_segments(&t, node, &mut consumed);
                // A path joined onto a directory the code made for itself names nothing of the tree.
                if !segs.is_empty()
                    && !temps
                        .get_or_insert_with(|| TempPaths::new(&t, outside.clone()))
                        .path(node)
                {
                    take(node, segs.join("/"), line_runs(&t, node, &lines));
                }
            }
            K::Constant(C::Str(value)) if !bare.contains(&node) => {
                if let Some(&j) = joined.get(&node) {
                    if temps
                        .get_or_insert_with(|| TempPaths::new(&t, outside.clone()))
                        .path(j)
                    {
                        continue;
                    }
                }
                let runs = line_runs(&t, node, &lines);
                for m in path_re().finditer(value) {
                    if !escaped(value, m.start(), false) {
                        take(node, m.whole().to_string(), runs);
                    }
                }
                for m in sibling_re().finditer(value) {
                    if !escaped(value, m.start(), false) {
                        take(node, m.g(1).to_string(), runs);
                    }
                }
                for m in dir_word_re()
                    .finditer(value)
                    .into_iter()
                    .chain(globs(value))
                {
                    if !escaped(value, m.start(), false) {
                        take(node, m.g(1).to_string(), runs);
                    }
                }
            }
            _ => {}
        }
    }
    // A module's name read as `mod.name` uses that name; read any other way it is a value whose
    // use is not read.
    let attr_bases: HashSet<Id> = nodes
        .iter()
        .filter_map(|&n| match t.kind(n) {
            K::Attribute { value, .. } if t.name_id(*value).is_some() => Some(*value),
            _ => None,
        })
        .collect();
    for &node in &nodes {
        match t.kind(node) {
            K::Attribute { value, attr, .. } => {
                if let Some(modules) = t.name_id(*value).and_then(|v| bound.get(v)) {
                    for module in modules {
                        use_names(&mut uses, module, Some(BTreeSet::from([attr.clone()])));
                    }
                }
            }
            K::Name { id, .. } if !attr_bases.contains(&node) => {
                if let Some(modules) = bound.get(id) {
                    for module in modules {
                        use_names(&mut uses, module, None);
                    }
                }
            }
            _ => {}
        }
    }
    let environ = environ_reads(&t, &nodes, &consts);
    let reads = reads.unwrap_or_else(|| Reads::new(&t, reached_ids, outside));
    let imports_read = reads
        .imports_read(&nodes)
        .into_iter()
        .map(|((module, name), (read, conds))| (module, name, read, conds))
        .collect();
    let mut params = Vec::new();
    for &func in t.body() {
        if let K::FunctionDef { name, body, .. } = t.kind(func) {
            if body.first().is_some_and(|&first| reads.within(first)) {
                for (pos, arg, read, conds) in reads.params(func) {
                    params.push((name.clone(), pos, arg, read, conds));
                }
            }
        }
    }
    let unread = verdicts
        .into_iter()
        .filter(|(_, (read, _))| !read)
        .map(|((path, runs), (_, conds))| (path, runs, conds))
        .collect();
    Some(PyRefs {
        imports,
        found,
        cargo,
        runs_lane,
        uses,
        environ,
        unread,
        imports_read,
        params,
    })
}

/// `python_runs_refs`: what the runs `runs` of a python text name together ([`call_modes`]), each
/// read alone by `read` (one run's options): the whole text when `runs` is None or none, and the
/// module imported when `used` is given. Lists keep each item once, in the order the runs, sorted,
/// give them first.
pub fn python_runs_refs<F>(runs: &Runs, used: &Names, mut read: F) -> Option<PyRefs>
where
    F: FnMut(&Names, &Names) -> Option<PyRefs>,
{
    let runs = match runs {
        Some(runs) if used.is_none() && !runs.is_empty() => runs,
        _ => return read(&None, used),
    };
    let mut got: Vec<PyRefs> = Vec::new();
    for run in runs {
        got.push(read(&Some(run.clone()), &None)?);
    }
    if got.len() == 1 {
        return got.pop();
    }
    fn once<T: Clone + PartialEq>(lists: impl Iterator<Item = T>) -> Vec<T> {
        let mut out: Vec<T> = Vec::new();
        for item in lists {
            if !out.contains(&item) {
                out.push(item);
            }
        }
        out
    }
    let mut uses: IndexMap<String, Names> = IndexMap::new();
    for refs in &got {
        for (module, names) in &refs.uses {
            let before = uses
                .entry(module.clone())
                .or_insert_with(|| Some(BTreeSet::new()));
            match (names, before.as_mut()) {
                (Some(names), Some(set)) => set.extend(names.iter().cloned()),
                _ => *before = None,
            }
        }
    }
    Some(PyRefs {
        imports: once(got.iter().flat_map(|r| r.imports.iter().cloned())),
        found: once(got.iter().flat_map(|r| r.found.iter().cloned())),
        cargo: once(got.iter().flat_map(|r| r.cargo.iter().cloned())),
        runs_lane: got.iter().any(|r| r.runs_lane),
        uses,
        environ: once(got.iter().flat_map(|r| r.environ.iter().cloned())),
        unread: merged_unread(&got),
        imports_read: once(got.iter().flat_map(|r| r.imports_read.iter().cloned())),
        params: once(got.iter().flat_map(|r| r.params.iter().cloned())),
    })
}

/// `_merged_unread`: what no run of `got` reads: an item one run reads is read.
fn merged_unread(got: &[PyRefs]) -> Vec<(String, bool, Conds)> {
    let mut read: HashSet<(String, bool)> = HashSet::new();
    for refs in got {
        let unread: HashSet<(&str, bool)> = refs
            .unread
            .iter()
            .map(|(p, r, _)| (p.as_str(), *r))
            .collect();
        read.extend(
            refs.found
                .iter()
                .filter(|(p, r)| !unread.contains(&(p.as_str(), *r)))
                .cloned(),
        );
    }
    let mut conds: IndexMap<(String, bool), Conds> = IndexMap::new();
    for refs in got {
        for (p, r, c) in &refs.unread {
            if !read.contains(&(p.clone(), *r)) {
                conds
                    .entry((p.clone(), *r))
                    .or_default()
                    .extend(c.iter().cloned());
            }
        }
    }
    conds.into_iter().map(|((p, r), c)| (p, r, c)).collect()
}

/// `_PROGRAM_ENVIRON`: whether a program's run is keyed by a variable of this process's
/// environment: the tree's own and the toolchain's. A run gets the whole environment; any other
/// variable it reads is not keyed.
pub fn keyed_variable(name: &str) -> bool {
    (name.starts_with("WZ_") && !bound_variable(name))
        || name.starts_with("CARGO")
        || name.starts_with("RUST")
}

/// `_BOUND_ENVIRON`: whether a variable says what of its machine a run may take, what bx granted
/// it or what holds it to its memory. It bounds how a program runs and not what it prints, so it
/// is in no key and a read of it costs none.
fn bound_variable(name: &str) -> bool {
    name.starts_with("BX_GRANT_") || name.starts_with("WZ_TOOL_MEMORY_")
}

/// `_unkeyed_variable`: whether what a program prints may follow the variable `name`, which its
/// key does not hold.
pub fn unkeyed_variable(name: &str) -> bool {
    !keyed_variable(name) && !bound_variable(name)
}

/// What a value of the environment is read by: a method of `os.environ` given its name.
const ENVIRON_GETS: [&str; 3] = ["get", "pop", "setdefault"];
/// What writes the environment and reads none of it.
const ENVIRON_WRITES: [&str; 4] = ["update", "clear", "__setitem__", "__delitem__"];

/// `_environ_reads`: each read of this process's environment in `nodes` that a program's key
/// does not hold ([`unkeyed_variable`]): a variable named by a constant of another name, one named
/// by no constant, or the whole environment (`dict(os.environ)`, `os.environ` passed or
/// iterated). What the code does with a value it is handed is not read, so a whole environment
/// handed on is a read of all of it.
fn environ_reads(t: &Tree, nodes: &[Id], consts: &IndexMap<String, String>) -> Vec<String> {
    let mut parents: HashMap<Id, Id> = HashMap::new();
    for node in t.walk(t.root) {
        for child in t.children(node) {
            parents.insert(child, node);
        }
    }
    let name_of = |node: Option<Id>| -> Option<String> {
        let node = node?;
        match t.const_str(node) {
            Some(s) => Some(s.to_string()),
            None => t.name_id(node).and_then(|n| consts.get(n).cloned()),
        }
    };
    let said = |name: Option<String>, node: Id| -> Option<String> {
        match name {
            Some(n) if !unkeyed_variable(&n) => None,
            n => Some(format!(
                "reads {} of the environment (line {})",
                n.as_deref().unwrap_or("a variable no constant names"),
                t.line(node)
            )),
        }
    };
    let is_os = |id: Id| t.name_id(id) == Some("os");
    let mut out = Vec::new();
    for &node in nodes {
        let got = match t.kind(node) {
            K::Call { func, args, .. } if matches!(t.kind(*func), K::Attribute { value, attr, .. } if attr == "getenv" && is_os(*value)) => {
                said(name_of(args.first().copied()), node)
            }
            K::Attribute { value, attr, ctx }
                if attr == "environ" && *ctx == Ctx::Load && is_os(*value) =>
            {
                // `(os.environ if env is None else env).get(NAME)` reads NAME of the environment.
                let mut here = node;
                let mut parent = parents.get(&here).copied();
                while let Some(p) = parent {
                    let climbs = match t.kind(p) {
                        K::IfExp { test, .. } => *test != here,
                        K::BoolOp { .. } => true,
                        _ => false,
                    };
                    if !climbs {
                        break;
                    }
                    here = p;
                    parent = parents.get(&p).copied();
                }
                match parent.map(|p| (p, t.kind(p))) {
                    Some((_, K::Attribute { value, attr, .. }))
                        if *value == here && ENVIRON_WRITES.contains(&attr.as_str()) =>
                    {
                        None
                    }
                    Some((p, K::Attribute { value, attr, .. }))
                        if *value == here && ENVIRON_GETS.contains(&attr.as_str()) =>
                    {
                        let first = parents.get(&p).and_then(|&call| match t.kind(call) {
                            K::Call { func, args, .. } if *func == p => args.first().copied(),
                            _ => None,
                        });
                        said(name_of(first), node)
                    }
                    Some((_, K::Subscript { value, slice, ctx })) if *value == here => {
                        if *ctx == Ctx::Load {
                            said(name_of(Some(*slice)), node)
                        } else {
                            None
                        }
                    }
                    Some((
                        _,
                        K::Compare {
                            left,
                            ops,
                            comparators,
                        },
                    )) if ops.len() == 1
                        && matches!(ops[0], CmpOp::In | CmpOp::NotIn)
                        && comparators.first() == Some(&here) =>
                    {
                        said(name_of(Some(*left)), node)
                    }
                    _ => Some(format!(
                        "reads the whole environment (line {})",
                        t.line(node)
                    )),
                }
            }
            _ => continue,
        };
        out.extend(got);
    }
    out
}

/// `_site_words`: the words of a command line after a script's name, up to the first operator
/// outside quotes.
fn site_words(rest: &str) -> Vec<String> {
    let chars: Vec<char> = rest.chars().collect();
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            word.push(c);
            if c == q {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
            word.push(c);
        } else if c == ' ' || c == '\t' {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        } else if ";|&)<>\x60".contains(c) {
            break;
        } else if c == '\\' {
            word.extend(chars[i..(i + 2).min(chars.len())].iter());
            i += 1;
        } else {
            word.push(c);
        }
        i += 1;
    }
    if !word.is_empty() && quote.is_none() {
        words.push(word);
    }
    words
}

/// The runs of a python script its call sites make: for each, the dests of the `store_true`
/// options it is given ([`call_modes`]); None for every mode.
pub type Runs = Option<BTreeSet<BTreeSet<String>>>;

/// `call_modes`: the runs of the python script `path` that the lines of a shell text make: for each
/// place a line runs it, the dests of the `store_true` options it passes there, and [`WORD_DEST`]
/// and the word for each word of `opts.words` its command line holds. Each run is read alone
/// ([`python_runs_refs`]): one run's options do not hold in another's. None, every mode, when
/// that cannot be read, or a word the shell computes may stand where an option could, or anywhere
/// when the script tests its words.
pub fn call_modes(text: &str, path: &str, opts: Option<&PyOptions>) -> Runs {
    call_modes_in(text, path, opts, text)
}

/// `_FOUND_PROGRAM`: a value a shell variable is given that names a program found on the PATH.
fn found_program_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"\$\((?:command[ \t]+-v|which)[ \t]+([\w./+-]+)[ \t]*\)",
    )
}

/// `_VAR_WORD`: an interpreter word that is one variable's expansion, its quotes split off.
fn var_word_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"\$(?:([A-Za-z_]\w*)|\{([A-Za-z_]\w*)\})")
}

/// `program_values`: the programs a variable of a shell text names where it is run as a
/// command's first word: the literal word of each of its bindings, or `W` of `$(command -v W)`;
/// an empty value runs nothing. None when the text binds it nowhere (the environment or an `eval`
/// gives it), to input, or to any other value.
pub fn program_values(shell: &str, name: &str) -> Option<BTreeSet<String>> {
    let bindings = crate::outside::bindings(&executed(shell), name);
    if bindings.is_empty() {
        return None;
    }
    let mut values = BTreeSet::new();
    for words in bindings {
        for raw in words? {
            let mut word = raw.as_str();
            let ends = word.as_bytes();
            if ends.len() >= 2
                && ends[0] == ends[ends.len() - 1]
                && (ends[0] == b'"' || ends[0] == b'\'')
            {
                word = &word[1..word.len() - 1];
            }
            if let Some(found) = found_program_re().fullmatch(word) {
                word = found.g(1);
            }
            if word.contains(['$', '\x60', '"', '\'']) {
                return None;
            }
            if !word.is_empty() {
                values.insert(word.to_string());
            }
        }
    }
    Some(values)
}

/// `_interpreter`: whether a command's first word runs a python interpreter: the interpreter's
/// name or path, or a variable every value of which in the shell text is one ([`program_values`]).
fn interpreter_word(word: &str, shell: &str) -> bool {
    if interpreter_re().fullmatch(word).is_some() {
        return true;
    }
    let Some(var) = var_word_re().fullmatch(word) else {
        return false;
    };
    let name = var.get(1).or_else(|| var.get(2)).unwrap_or_default();
    program_values(shell, name).is_some_and(|values| {
        !values.is_empty()
            && values
                .iter()
                .all(|v| interpreter_re().fullmatch(v).is_some())
    })
}

/// [`call_modes`] of a line in a function of a file whose whole text is `shell`: an interpreter a
/// variable holds is read off its bindings there.
pub fn call_modes_in(text: &str, path: &str, opts: Option<&PyOptions>, shell: &str) -> Runs {
    let opts = opts?;
    let site = Re::new(
        &format!(r"(?<![\w.-]){}(?![\w.-])", pyre::escape(py::basename(path))),
        pyre::NONE,
    );
    let mut runs: BTreeSet<BTreeSet<String>> = BTreeSet::new();
    let body = executed(text);
    for line in py::splitlines(&body) {
        for m in site.finditer(line) {
            let mut k = m.start();
            while let Some(c) = line[..k].chars().next_back() {
                if !(py::is_alnum(c) || WORD_TAIL.contains(c)) {
                    break;
                }
                k -= c.len_utf8();
            }
            let head = &line[..k];
            let mut before: Vec<&str> = head
                .split(|c: char| py::is_space(c) || "\"'=(\x60".contains(c))
                .filter(|w| !w.is_empty())
                .collect();
            while before.last().is_some_and(|w| w.starts_with('-')) {
                before.pop();
            }
            let interpreter = before.last().is_some_and(|w| interpreter_word(w, shell));
            if !interpreter && command_start_re().search(head).is_none() {
                return None;
            }
            let mut given: BTreeSet<String> = BTreeSet::new();
            // The words after the one the name ends (its closing quote, if any, is part of it).
            let after = &line[m.end()..];
            let skip = after
                .char_indices()
                .find(|&(_, c)| py::is_space(c) || ";|&)<>".contains(c))
                .map_or(after.len(), |(i, _)| i);
            let words = site_words(&after[skip..]);
            let mut ended = false;
            let mut i = 0;
            while i < words.len() {
                let raw = &words[i];
                i += 1;
                if raw.contains('$') || raw.contains('\x60') {
                    if !opts.words.is_empty() || !ended {
                        return None;
                    }
                    continue;
                }
                let w = raw.replace(['"', '\''], "");
                // A test of the words reads each word, an option's value and a word after `--` too.
                if opts.words.contains(&w) {
                    given.insert(format!("{WORD_DEST}{w}"));
                }
                if ended {
                    continue;
                }
                if w == "--" {
                    ended = true;
                    continue;
                }
                if !w.starts_with('-') || w == "-" {
                    continue;
                }
                let (opt, eq) = match w.split_once('=') {
                    Some((o, _)) => (o.to_string(), true),
                    None => (w.clone(), false),
                };
                let (hit, takes): (BTreeSet<String>, bool) = if opt.starts_with("--") {
                    (
                        opts.flags
                            .iter()
                            .filter(|(o, _)| o.starts_with(&opt))
                            .map(|(_, d)| d.clone())
                            .collect(),
                        opts.valued.iter().any(|v| v.starts_with(&opt)),
                    )
                } else {
                    let hit: BTreeSet<String> = opts
                        .flags
                        .iter()
                        .filter(|(o, _)| **o == opt)
                        .map(|(_, d)| d.clone())
                        .collect();
                    let takes = opts.valued.contains(&opt);
                    if hit.is_empty() && !takes && opt.chars().count() > 2 {
                        return None;
                    }
                    (hit, takes)
                };
                let missed = hit.is_empty();
                given.extend(hit);
                if takes && missed && !eq && i < words.len() {
                    let value = &words[i];
                    i += 1;
                    if value.contains('$') || value.contains('\x60') {
                        if !opts.words.is_empty() {
                            return None;
                        }
                        continue;
                    }
                    let value = value.replace(['"', '\''], "");
                    if opts.words.contains(&value) {
                        given.insert(format!("{WORD_DEST}{value}"));
                    }
                }
            }
            runs.insert(given);
        }
    }
    (!runs.is_empty()).then_some(runs)
}

/// `_SAYS`: an `echo` or a `printf`, the builtins that only print their words.
fn says_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"(?<![\w./$-])(?:echo|printf)(?![\w./-])")
}

/// `_SAYS_AT`: what a line holds before a word that starts a command.
fn says_at_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"(?:^|[;&|{]|(?<!\$)\(|\b(?:then|do|else))\s*$")
}

fn sets_variable_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"\s+-v")
}

/// `_substituted`: one flag for each byte of a shell text, set inside a command substitution
/// (`$(...)`, a backquoted one), whose output the text may run. Each substitution and subshell
/// quotes anew; a parenthesis that opens neither closes nothing it did not open.
pub fn substituted(body: &str) -> Vec<bool> {
    let bytes = body.as_bytes();
    let n = bytes.len();
    let mut mask = vec![false; n];
    // Each open level: its kind (0 the text, b'S' a substitution, b'P' a subshell or a group,
    // b'T' a backquoted substitution) and the quote open in it.
    let mut kinds: Vec<u8> = vec![0];
    let mut quotes: Vec<u8> = vec![0];
    let mut inside = 0usize;
    let mut i = 0;
    while i < n {
        let c = bytes[i];
        mask[i] = inside > 0;
        let quote = *quotes.last().expect("the text's level");
        if quote == b'\'' {
            if c == b'\'' {
                *quotes.last_mut().expect("the text's level") = 0;
            }
            i += 1;
            continue;
        }
        if c == b'\\' {
            if i + 1 < n {
                mask[i + 1] = mask[i];
            }
            i += 2;
            continue;
        }
        if c == b'`' && kinds.last() == Some(&b'T') {
            kinds.pop();
            quotes.pop();
            inside -= 1;
        } else if c == b'$' && bytes.get(i + 1) == Some(&b'(') {
            kinds.push(b'S');
            quotes.push(0);
            inside += 1;
            mask[i] = true;
            mask[i + 1] = true;
            i += 2;
            continue;
        } else if c == b'`' {
            kinds.push(b'T');
            quotes.push(0);
            inside += 1;
            mask[i] = true;
        } else if quote == b'"' {
            if c == b'"' {
                *quotes.last_mut().expect("the text's level") = 0;
            }
        } else if c == b'\'' || c == b'"' {
            *quotes.last_mut().expect("the text's level") = c;
        } else if c == b'#' && (i == 0 || b" \t\n;|&(".contains(&bytes[i - 1])) {
            i = body[i..].find('\n').map_or(n, |nl| i + nl);
            continue;
        } else if c == b'(' {
            kinds.push(b'P');
            quotes.push(0);
        } else if c == b')' && kinds.len() > 1 && matches!(kinds.last(), Some(b'S' | b'P')) {
            if kinds.pop() == Some(b'S') {
                inside -= 1;
            }
            quotes.pop();
        }
        i += 1;
    }
    mask
}

/// `_said`: one flag for each byte of a shell text, set on the words of an `echo` or a `printf`
/// that only prints them. A builtin whose output a pipe takes, one inside a command substitution
/// and `printf -v` print to something that may run what they print: their words stay names. Nor is
/// a redirection's target, or a substitution among the words, which runs.
pub fn said(body: &str) -> Vec<bool> {
    let bytes = body.as_bytes();
    let n = bytes.len();
    let mut mask = vec![false; n];
    let quoted = quoted(body);
    let inside = substituted(body);
    for m in says_re().finditer(body) {
        let at = m.start();
        if quoted[at] || inside[at] {
            continue;
        }
        let line_start = body[..at].rfind('\n').map_or(0, |k| k + 1);
        if says_at_re().search(&body[line_start..at]).is_none() {
            continue;
        }
        if m.whole() == "printf" && sets_variable_re().match_(&body[m.end()..]).is_some() {
            continue;
        }
        let mut i = m.end();
        let mut piped = false;
        while i < n {
            let c = bytes[i];
            if !quoted[i] && !inside[i] {
                if b";&\n)<>".contains(&c) {
                    break;
                }
                if c == b'|' {
                    piped = bytes.get(i + 1) != Some(&b'|');
                    break;
                }
            }
            i += 1;
        }
        if piped {
            continue;
        }
        for k in m.end()..i {
            if !inside[k] {
                mask[k] = true;
            }
        }
    }
    mask
}

/// `_EXPANSION_OP`: what follows a parameter expansion's `${`: its name, and an operator whose
/// operand the shell matches against the value or puts in its place, never a word it expands to
/// paths.
fn expansion_op_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"[!#]?(?:[A-Za-z_]\w*|[0-9]+|[@*#?$!-])(?:\[[^\]]*\])?(?:##?|%%?|/[#%]|//?|\^\^?|,,?|@)",
    )
}

/// `_TEST_MATCH`: a binary operator of a `[[ ]]` test whose right side is a pattern or a string.
fn test_match_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"(?<=[ \t])(?:==|!=|=~|=|<|>)(?=[ \t])")
}

/// `_CASE_WORD`: a word of a shell text that opens or closes a `case` command.
fn case_word_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"(?<![\w./$-])(case|esac)(?![\w./-])")
}

fn case_in_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"[ \t]+in(?![\w./-])")
}

/// A match of `pattern` that starts at `pos` of `text` and ends by `end` (`pattern.match(text,
/// pos, end)`); none at a byte that starts no character.
fn match_at<'t>(pattern: &Re, text: &'t str, pos: usize, end: usize) -> Option<pyre::Caps<'t>> {
    if !text.is_char_boundary(pos) || !text.is_char_boundary(end) {
        return None;
    }
    pattern
        .search_in(text, pos, end)
        .filter(|m| m.start() == pos)
}

/// `_matched`: one flag for each byte of a shell text, set on what the shell matches against a
/// string or puts in one, and never expands to the paths of the tree: the operand of a parameter
/// expansion's pattern or case operator (`${entry##*/}`), the right side of a `[[ ]]` comparison
/// and the patterns of a `case` clause. A command substitution inside one still runs, and keeps
/// its names.
pub fn matched(body: &str) -> Vec<bool> {
    let bytes = body.as_bytes();
    let n = bytes.len();
    let mut mask = vec![false; n];
    let inside = substituted(body);
    let quoted = quoted(body);
    let cover = |mask: &mut Vec<bool>, start: usize, end: usize| {
        for k in start..end {
            if !inside[k] || inside[start] {
                mask[k] = true;
            }
        }
    };
    let mut i = 0;
    while i + 1 < n {
        if bytes[i] == b'$' && bytes[i + 1] == b'{' {
            if let Some(end) = crate::outside::group_end(bytes, i + 1) {
                if let Some(op) = match_at(expansion_op_re(), body, i + 2, end) {
                    cover(&mut mask, op.end(), end);
                }
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    let mut i = 0;
    while i + 1 < n {
        if !(bytes[i] == b'[' && bytes[i + 1] == b'[') {
            i += 1;
            continue;
        }
        let open = i + 2;
        i = open;
        if quoted[open - 2] {
            continue;
        }
        let mut close = open;
        while close < n && !(bytes[close..].starts_with(b"]]") && !quoted[close]) {
            close += 1;
        }
        let mut pos = open;
        while let Some(op) = test_match_re().search_in(body, pos, close) {
            pos = op.end();
            if quoted[op.start()] {
                continue;
            }
            let mut stop = op.end();
            while stop < close
                && (quoted[stop]
                    || inside[stop]
                    || !(bytes[stop..].starts_with(b"&&") || bytes[stop..].starts_with(b"||")))
            {
                stop += 1;
            }
            cover(&mut mask, op.end(), stop);
        }
    }
    let is_case_at = |at: usize| -> Option<(bool, usize)> {
        if !matches!(bytes.get(at), Some(b'c' | b'e')) {
            return None;
        }
        match_at(case_word_re(), body, at, n).map(|w| (w.g(1) == "case", w.end()))
    };
    let words: Vec<(bool, usize)> = case_word_re()
        .finditer(body)
        .iter()
        .filter(|w| !quoted[w.start()])
        .map(|w| (w.g(1) == "case", w.end()))
        .collect();
    for (opens, after) in words {
        if !opens {
            continue;
        }
        let Some(head) = case_in_re().search_in(body, after, n) else {
            continue;
        };
        let mut i = head.end();
        while i < n {
            while i < n && b" \t\n;".contains(&bytes[i]) {
                i += 1;
            }
            if is_case_at(i).is_some() && bytes[i..].starts_with(b"esac") {
                break;
            }
            let start = i;
            while i < n && !(bytes[i] == b')' && !quoted[i] && !inside[i]) {
                if bytes[i..].starts_with(b"$(") && !quoted[i] {
                    i = crate::outside::group_end(bytes, i + 1).map_or(n, |end| end + 1);
                    continue;
                }
                i += 1;
            }
            cover(&mut mask, start, i);
            let mut depth: i64 = 0;
            let mut ended = false;
            while i < n {
                if !quoted[i] && !inside[i] {
                    let before = i.checked_sub(1).map(|k| bytes[k]);
                    let bounded = before
                        .is_none_or(|c| !(c.is_ascii_alphanumeric() || b"_./$-".contains(&c)));
                    if let Some((nested_opens, nested_end)) = is_case_at(i).filter(|_| bounded) {
                        depth += if nested_opens { 1 } else { -1 };
                        if depth < 0 {
                            ended = true;
                            break;
                        }
                        i = nested_end;
                        continue;
                    }
                    if depth == 0
                        && (bytes[i..].starts_with(b";;") || bytes[i..].starts_with(b";&"))
                    {
                        i += if bytes[i..].starts_with(b";;&") { 3 } else { 2 };
                        ended = true;
                        break;
                    }
                }
                i += 1;
            }
            if !ended || depth < 0 {
                break;
            }
        }
    }
    mask
}

/// `_lines_of`: the first and last line a node spans; a `case` of a `match` from its pattern to
/// its body's end.
fn lines_of(t: &Tree, n: Id) -> Option<(u32, u32)> {
    if let K::MatchCase { pattern, body, .. } = t.kind(n) {
        let last = *body.last()?;
        return Some((t.line(*pattern), t.nodes[last].span.end_line));
    }
    t.span(n).map(|s| (s.line, s.end_line))
}

/// `_BLOCKS`: the statements (or handlers, or cases) a node holds as blocks.
fn blocks(t: &Tree, n: Id) -> Vec<Id> {
    match t.kind(n) {
        K::FunctionDef { body, .. }
        | K::ClassDef { body, .. }
        | K::With { body, .. }
        | K::ExceptHandler { body, .. }
        | K::MatchCase { body, .. } => body.clone(),
        K::For { body, orelse, .. }
        | K::While { body, orelse, .. }
        | K::If { body, orelse, .. } => body.iter().chain(orelse).copied().collect(),
        K::Try {
            body,
            handlers,
            orelse,
            finalbody,
            ..
        } => body
            .iter()
            .chain(orelse)
            .chain(finalbody)
            .chain(handlers)
            .copied()
            .collect(),
        K::Match { cases, .. } => cases.clone(),
        _ => Vec::new(),
    }
}

/// The reached text of `_reached_code`, before its hash: what of a python text the runs `runs`
/// and the importers' names `names` reach, line by line in order, each import as the names a
/// reached node reads of it. None, the whole text, as there.
pub fn reached_lines(
    text: &str,
    runs: &[BTreeSet<String>],
    names: &[BTreeSet<String>],
) -> Option<String> {
    if runs.is_empty() && names.is_empty() {
        return None;
    }
    let t = pyparse::parse(text).ok()?;
    let lines = py::splitlines(text);
    let mut nodes: Vec<Id> = Vec::new();
    if !runs.is_empty() {
        let opts = py_options(text)?;
        for given in runs {
            nodes.extend(py_reached(&t, &opts, given)?);
        }
    }
    for used in names {
        nodes.extend(lib_reached(&t, used, &lines)?);
    }
    // Only nodes with a place, as the python reads them.
    let seen: HashSet<Id> = nodes
        .iter()
        .copied()
        .filter(|&n| t.span(n).is_some())
        .collect();
    let reaches = |body: &[Id]| {
        body.iter()
            .any(|&b| t.walk(b).iter().any(|n| seen.contains(n)))
    };
    let wrapper = wrapper_test(&t);
    let mut inert: HashSet<Id> = HashSet::new();
    for &stmt in t.body() {
        if let K::FunctionDef {
            body, decorators, ..
        } = t.kind(stmt)
        {
            if !reaches(body) {
                for &d in decorators {
                    if wrapper(d) {
                        inert.extend(t.walk(d));
                    }
                }
            }
        }
    }
    let read: HashSet<&str> = nodes
        .iter()
        .filter(|n| !inert.contains(n))
        .filter_map(|&n| t.name_id(n))
        .collect();
    let mut imports: BTreeMap<u32, String> = BTreeMap::new();
    for &stmt in t.body() {
        let (aliases, from) = match t.kind(stmt) {
            K::Import(aliases) => (aliases, None),
            K::ImportFrom {
                module,
                names,
                level,
            } => {
                if module.as_deref() == Some("__future__") {
                    continue;
                }
                (names, Some((module, *level)))
            }
            _ => continue,
        };
        inert.extend(t.walk(stmt));
        let mut kept: Vec<String> = aliases
            .iter()
            .filter_map(|&a| match t.kind(a) {
                K::Alias { name, asname } => {
                    let bound = asname
                        .as_deref()
                        .unwrap_or_else(|| name.split('.').next().unwrap_or(name));
                    (name == "*" || read.contains(bound)).then(|| match asname {
                        Some(asname) => format!("{name} as {asname}"),
                        None => name.clone(),
                    })
                }
                _ => None,
            })
            .collect();
        kept.sort();
        if !kept.is_empty() {
            let line = match from {
                Some((module, level)) => format!(
                    "from {}{} import {}",
                    ".".repeat(level as usize),
                    module.as_deref().unwrap_or(""),
                    kept.join(", ")
                ),
                None => format!("import {}", kept.join(", ")),
            };
            imports.insert(t.line(stmt), line);
        }
    }
    if !read.contains("__doc__") {
        for &n in &nodes {
            if let K::Expr(value) = t.kind(n) {
                if t.const_str(*value).is_some() {
                    inert.extend(t.walk(n));
                }
            }
        }
    }
    let mut held: BTreeSet<u32> = BTreeSet::new();
    for &n in &nodes {
        if inert.contains(&n) {
            continue;
        }
        let Some((first, last)) = lines_of(&t, n) else {
            continue;
        };
        let mut own: BTreeSet<u32> = (first..=last).collect();
        for child in blocks(&t, n) {
            if let Some((a, b)) = lines_of(&t, child) {
                for k in a..=b {
                    own.remove(&k);
                }
            }
        }
        held.extend(own);
    }
    for &stmt in t.body() {
        let (body, decorators) = match t.kind(stmt) {
            K::FunctionDef {
                body, decorators, ..
            }
            | K::ClassDef {
                body, decorators, ..
            } => (body, decorators),
            _ => continue,
        };
        if !body.is_empty() && reaches(body) {
            let top = decorators
                .iter()
                .map(|&d| t.line(d))
                .chain([t.line(stmt)])
                .min()
                .unwrap_or_else(|| t.line(stmt));
            held.extend(top..t.line(body[0]));
        }
    }
    for k in imports.keys() {
        held.remove(k);
    }
    held.extend(imports.keys().copied());
    Some(
        held.iter()
            .filter(|&&k| k > 0 && (k as usize) <= lines.len())
            .map(|k| {
                imports
                    .get(k)
                    .cloned()
                    .unwrap_or_else(|| lines[*k as usize - 1].to_string())
            })
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const READER: &str = "import argparse\nfrom pathlib import Path\n\nROOT = Path(__file__).resolve().parents[2]\n\n\ndef audit() -> int:\n    return len((ROOT / \"scripts\" / \"run-ci.sh\").read_text().splitlines())\n\n\ndef main() -> int:\n    ap = argparse.ArgumentParser()\n    ap.add_argument(\"--read\", action=\"store_true\")\n    ap.add_argument(\"--audit\", action=\"store_true\")\n    ap.add_argument(\"--lane\")\n    args = ap.parse_args()\n    if args.audit:\n        return audit()\n    return 0\n\n\nif __name__ == \"__main__\":\n    raise SystemExit(main())\n";
    const HELPER: &str = "import subprocess\nimport sys\n\nX = 1\n\n\ndef build() -> None:\n    subprocess.run([\"cargo\", \"build\", \"-p\", sys.argv[1]], check=True)\n";
    const RUNCI: &str = "scripts/run-ci.sh";

    fn set(words: &[&str]) -> BTreeSet<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    fn reads_runci(refs: &PyRefs) -> bool {
        refs.found.iter().any(|(f, _)| f == RUNCI)
    }

    fn strs(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn pyrefs_argv_lists_and_constants() {
        let refs = python_refs(
            "import subprocess\nsubprocess.run([\"cargo\", \"metadata\", \"--no-deps\"])\nsubprocess.run([\"cargo\", f\"+{tc}\", \"rustdoc\", \"-p\", name])\nsubprocess.run([\"cargo\"] + rest)\n",
            None,
            None,
        )
        .unwrap();
        let got: BTreeSet<(String, Option<Vec<String>>)> = refs.cargo.into_iter().collect();
        let want: BTreeSet<(String, Option<Vec<String>>)> = [
            (
                "metadata".to_string(),
                Some(strs(&["metadata", "--no-deps"])),
            ),
            ("rustdoc".to_string(), None),
            ("?".to_string(), Some(vec![])),
        ]
        .into_iter()
        .collect();
        assert_eq!(got, want);
        let how = python_refs(
            "import subprocess\nsubprocess.run([\"cargo\", \"build\", \"-p\", \"core\", \"--features\", feats])\nsubprocess.run([\"cargo\", \"test\", \"-p\", \"app\", f\"--target={t}\", \"--\", *rest])\nsubprocess.run([\"cargo\", \"build\", *selection, \"--features\", feats])\n",
            None,
            None,
        )
        .unwrap();
        // Red if a computed word that says only how a call builds (an option's value, a word
        // after `--`) hides the package its constants name, or one that may be any option does not.
        assert_eq!(
            how.cargo,
            vec![
                ("build".to_string(), Some(strs(&["build", "-p", "core"]))),
                ("test".to_string(), Some(strs(&["test", "-p", "app", "--"]))),
                ("build".to_string(), None),
            ]
        );
        let named = python_refs("import subprocess\nPKG = \"core\"\nsubprocess.run([\"cargo\", \"build\", \"-p\", PKG])\n", None, None).unwrap();
        assert_eq!(
            named.cargo,
            vec![("build".to_string(), Some(strs(&["build", "-p", "core"])))]
        );
        for rebound in [
            "def f(PKG):\n    subprocess.run([\"cargo\", \"build\", \"-p\", PKG])\n",
            "for PKG in names:\n    subprocess.run([\"cargo\", \"build\", \"-p\", PKG])\n",
            "subprocess.run([\"cargo\", \"build\", \"-p\", PKG])\nglobals()[\"PKG\"] = other\n",
        ] {
            let got = python_refs(
                &format!("import subprocess\nPKG = \"core\"\n{rebound}"),
                None,
                None,
            )
            .unwrap();
            assert_eq!(got.cargo, vec![("build".to_string(), None)], "{rebound}");
        }
        assert!(python_refs("def f(:\n", None, None).is_none());
    }

    #[test]
    fn pyrefs_argv_only_where_it_reaches_a_call() {
        let words = |text: &str| -> Vec<(String, Option<Vec<String>>)> {
            let mut got = python_refs(text, None, None).unwrap().cargo;
            got.sort();
            got
        };
        let rows = "import subprocess\n\n\ndef roles(home):\n    found = ((\"checkout\", \"/c\"), (\"cargo\", home))\n    for role, path in found:\n        print(role, path)\n    return [r for r, _ in found]\n\n\nif [\"cargo\", \"build\"] == argv():\n    pass\n";
        assert!(words(rows).is_empty(), "{:?}", words(rows));
        let spawned = "import subprocess\n\n\ndef go():\n    cmd = [\"cargo\", \"tree\"]\n    subprocess.run(cmd)\n\n\nfor one in ([\"cargo\", \"doc\"],):\n    subprocess.run(one)\nbase, cwd = [\"cargo\", \"test\"], \".\"\nsubprocess.run([*base, \"--no-run\"], cwd=cwd)\n\n\ndef make():\n    return [\"cargo\", \"vendor\"]\n\n\nTABLE = {\"x\": [\"cargo\", \"build\"]}\nTABLE[\"x\"].append(\"-q\")\nsubprocess.run([\"cargo\", \"fetch\"])\n";
        let want: Vec<(String, Option<Vec<String>>)> =
            ["build", "doc", "fetch", "test", "tree", "vendor"]
                .iter()
                .map(|&s| (s.to_string(), Some(strs(&[s]))))
                .collect();
        assert_eq!(words(spawned), want);
        let scoped = "import subprocess\n\n\ndef a(home):\n    found = ((\"cargo\", home),)\n    for role, path in found:\n        print(role, path)\n\n\ndef b(found):\n    subprocess.run(found)\n\n\ndef c():\n    global KEPT\n    KEPT = [\"cargo\", \"fetch\"]\n\n\ndef d():\n    subprocess.run(KEPT)\n";
        assert_eq!(
            words(scoped),
            vec![("fetch".to_string(), Some(strs(&["fetch"])))]
        );
    }

    #[test]
    fn pyrefs_inert_tables_wait_for_their_readers() {
        let tabled = "from typing import NamedTuple\n\n\nclass Row(NamedTuple):\n    path: str\n\n\nROWS = {(\"a\", \"b\"): Row(\"scripts/run-ci.sh\"), \"c\": (Row(path=\"deploy/table.json\"), KIND)}\nNAMES: frozenset[str] = frozenset({\"docs/other.md\"})\nKIND = \"k\"\n\n\ndef parse(text):\n    return text.split()\n\n\ndef check():\n    return [r for r in ROWS.values()] + list(NAMES)\n";
        let read_by = |text: &str, used: &[&str]| -> Option<BTreeSet<String>> {
            python_refs(text, None, Some(&set(used))).map(|r| {
                r.found
                    .iter()
                    .filter(|(f, _)| f.contains('/'))
                    .map(|(f, _)| f.clone())
                    .collect()
            })
        };
        // Red if inert_bindings stops leaving a table of literals for its readers, or leaves out
        // one a used definition or an importer reads.
        assert_eq!(
            read_by(tabled, &["parse"]),
            Some(BTreeSet::new()),
            "an import that uses no reader of an inert table reads none of what it names"
        );
        assert_eq!(
            read_by(tabled, &["check"]),
            Some(set(&[
                "scripts/run-ci.sh",
                "deploy/table.json",
                "docs/other.md"
            ])),
            "a definition that reads an inert table reaches what it names"
        );
        assert_eq!(
            read_by(tabled, &["ROWS"]),
            Some(set(&["scripts/run-ci.sh", "deploy/table.json"])),
            "an importer that reads the table itself reaches what it names"
        );
        for shape in [
            "ROWS = load(\"scripts/run-ci.sh\")\n",
            "class Other(tuple):\n    pass\n\n\nROWS = Other([\"scripts/run-ci.sh\"])\n",
            "frozenset = list\nROWS = frozenset({\"scripts/run-ci.sh\"})\n",
            "ROWS = {KEY: \"scripts/run-ci.sh\"}\n",
            "ROWS = {**BASE, \"k\": \"scripts/run-ci.sh\"}\n",
            "ROWS = (\"scripts/run-ci.sh\", OTHER.attr)\n",
        ] {
            let text = format!("import os\n\n{shape}\n\ndef parse(text):\n    return text\n");
            // Red if a value whose evaluation may run code of the tree waits for a reader.
            assert!(
                read_by(&text, &["parse"])
                    .unwrap_or_default()
                    .contains("scripts/run-ci.sh"),
                "a top-level value that may run code is read by every import ({shape:?})"
            );
        }
    }

    #[test]
    fn pyrefs_imports_read_only_what_importers_reach() {
        let lib = python_refs(HELPER, None, Some(&BTreeSet::new())).unwrap();
        let full = python_refs(HELPER, None, None).unwrap();
        assert!(lib.cargo.is_empty());
        assert_eq!(full.cargo, vec![("build".to_string(), None)]);
        assert_eq!(
            python_refs(HELPER, None, Some(&set(&["build"])))
                .unwrap()
                .cargo,
            vec![("build".to_string(), None)]
        );
        let gated = "import os\n\nX = 1\n\n\ndef selftest():\n    import costly\n    return costly.CASES\n\n\ndef main():\n    return selftest()\n\n\nif __name__ == \"__main__\":\n    main()\n";
        assert_eq!(
            python_refs(gated, None, Some(&BTreeSet::new()))
                .unwrap()
                .imports,
            ["os"]
        );
        assert_eq!(
            python_refs(gated, None, Some(&set(&["main"])))
                .unwrap()
                .uses
                .get("costly"),
            Some(&Some(set(&["CASES"])))
        );
        for shape in [
            "\n@register\ndef hidden():\n    return build()\n",
            "\ndef table():\n    return globals()[\"build\"]()\n",
            "\ndef table():\n    subprocess.run([sys.executable, __file__, \"--x\"])\n",
            "\ndef __getattr__(name):\n    return build\n",
        ] {
            let reach =
                python_refs(&format!("{HELPER}{shape}"), None, Some(&set(&["table"]))).unwrap();
            assert!(
                reach.cargo.contains(&("build".to_string(), None)),
                "{shape}"
            );
        }
        let importer = python_refs(
            "import helper\nimport other as o\nimport pkg.sub\nfrom gate import a, b\nfrom star import *\nhelper.X\nhelper.build()\nkeep(o)\n",
            None,
            None,
        )
        .unwrap();
        let want: IndexMap<String, Names> = [
            ("helper", Some(set(&["X", "build"]))),
            ("other", None),
            ("pkg", None),
            ("gate", Some(set(&["a", "b"]))),
            ("star", None),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        assert_eq!(importer.uses, want);
    }

    #[test]
    fn pyrefs_modes_narrow_a_script() {
        let opts = py_options(READER).unwrap();
        let flags: Vec<(&str, &str)> = opts
            .flags
            .iter()
            .map(|(o, d)| (o.as_str(), d.as_str()))
            .collect();
        assert_eq!(flags, [("--read", "read"), ("--audit", "audit")]);
        assert_eq!(opts.valued, set(&["--lane"]));
        let path = "scripts/lib/reader.py";
        let runs = |sets: &[&[&str]]| -> Runs { Some(sets.iter().map(|s| set(s)).collect()) };
        // Red if two call sites' options are read as one run's: each site is a run of its own.
        let cases: [(&str, Runs); 13] = [
            (
                "python3 scripts/lib/reader.py --read --lane \"$1\"\n",
                runs(&[&["read"]]),
            ),
            (
                "out=\"$(python3 -I \"$ROOT/scripts/lib/reader.py\" --aud 2>&1)\"\n",
                runs(&[&["audit"]]),
            ),
            ("scripts/lib/reader.py --lane x\n", runs(&[&[]])),
            (
                "python3 scripts/lib/reader.py\npython3 scripts/lib/reader.py --read --audit\n",
                runs(&[&[], &["read", "audit"]]),
            ),
            ("python3 scripts/lib/reader.py \"$@\"\n", None),
            ("s=scripts/lib/reader.py\npython3 \"$s\" --audit\n", None),
            ("python3 scripts/lib/reader.py -ra\n", None),
            ("echo nothing runs it\n", None),
            (
                "py=\"\"\npick() {\n    py=python3\n    [[ -x /x ]] || py=python\n}\n\"$py\" -I scripts/lib/reader.py --read\n",
                runs(&[&["read"]]),
            ),
            (
                "py=\"$(command -v python3)\"\n\"${py}\" scripts/lib/reader.py --audit\n",
                runs(&[&["audit"]]),
            ),
            ("\"$PY\" scripts/lib/reader.py --read\n", None),
            (
                "py=python3\nread -r py\n\"$py\" scripts/lib/reader.py --read\n",
                None,
            ),
            (
                "py=python3\n[[ -x /x ]] || py=bash\n\"$py\" scripts/lib/reader.py --read\n",
                None,
            ),
        ];
        for (site, want) in cases {
            assert_eq!(call_modes(site, path, Some(&opts)), want, "{site}");
        }
        assert_eq!(call_modes("python3 x.py --audit\n", "x.py", None), None);
        // Red if an interpreter a variable holds is not read off its bindings in the whole file:
        // a function of a library that runs a script through it would read every mode.
        let in_function = "    \"$py\" -I scripts/lib/reader.py --read\n";
        assert_eq!(
            call_modes_in(
                in_function,
                path,
                Some(&opts),
                "py=python3\nf() {\n    \"$py\" -I scripts/lib/reader.py --read\n}\n"
            ),
            runs(&[&["read"]])
        );
        assert_eq!(call_modes(in_function, path, Some(&opts)), None);
        let whole = python_refs(READER, None, None).unwrap();
        assert_eq!(whole.found.iter().filter(|(f, _)| f == RUNCI).count(), 1);
        assert!(!reads_runci(
            &python_refs(READER, Some(&set(&["read"])), None).unwrap()
        ));
        assert!(reads_runci(
            &python_refs(READER, Some(&set(&["read", "audit"])), None).unwrap()
        ));
        let respawn = READER.replace(
            "    return 0\n",
            "    subprocess.run([sys.executable, __file__, \"--audit\"])\n    return 0\n",
        );
        assert!(reads_runci(
            &python_refs(&respawn, Some(&set(&["read"])), None).unwrap()
        ));
        let own_list = READER
            .replace("import argparse\n", "import argparse\nimport sys\n")
            .replace(
                "args = ap.parse_args()",
                "args = ap.parse_args(sys.argv[1:])",
            );
        // Red if a parse handed the words after the script's name is not read as its own
        // command line.
        assert_eq!(own_list.matches("sys").count(), 2);
        assert_eq!(py_options(&own_list), py_options(READER));
        assert!(!reads_runci(
            &python_refs(&own_list, Some(&set(&["read"])), None).unwrap()
        ));
    }

    /// The table `lane_digest.py`'s selftest reads too, so the two readers give one answer.
    const ARGV_SEAMS: &str = include_str!("../../../../scripts/lib/lane_digest_argv_seams.json");

    #[test]
    fn pyrefs_argv_seams_read_as_the_python_reader_does() {
        let doc: serde_json::Value = serde_json::from_str(ARGV_SEAMS).unwrap();
        let base = doc["base"].as_str().unwrap();
        let cases = doc["cases"].as_array().unwrap();
        let words = |v: &serde_json::Value| -> BTreeSet<String> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|w| w.as_str().unwrap().to_string())
                .collect()
        };
        // Red if a parse handed its list by a parameter is read where a caller can hand it one
        // made elsewhere, or a mode no such caller is reached in is not read alone.
        assert!(cases.len() >= 10, "the table lost its cases");
        for case in cases {
            let name = case["case"].as_str().unwrap();
            let mut text = base.to_string();
            for edit in case["edit"].as_array().unwrap() {
                let (old, new) = (edit[0].as_str().unwrap(), edit[1].as_str().unwrap());
                assert_eq!(text.matches(old).count(), 1, "{name}: {old:?}");
                text = text.replace(old, new);
            }
            let reads: BTreeSet<String> = python_refs(&text, Some(&words(&case["given"])), None)
                .unwrap()
                .found
                .into_iter()
                .map(|(p, _)| p)
                .collect();
            assert_eq!(
                (py_options(&text).is_some(), reads),
                (case["options"].as_bool().unwrap(), words(&case["reads"])),
                "{name}"
            );
        }
    }

    #[test]
    fn pyrefs_code_of_blanks_comments_and_plain_strings() {
        let sample = "a = \"\u{fc}\"  # vars(x)\r\nb = f\"{eval('y')}\"\nc = rb\"globals()\" \"sys.modules\"\nexec(z)\n";
        let code = code_of(sample);
        // Red if a plain string or a comment keeps a word of `UNREAD_MODES`, if an f-string's
        // field or the code itself loses one, or if a text the tokenizer refuses is not searched
        // as written.
        let found: Vec<&str> = UNREAD_MODES
            .iter()
            .copied()
            .filter(|w| code.contains(w))
            .collect();
        assert_eq!(found, ["eval(", "exec("], "{code:?}");
        assert!(!code.contains('\r'), "{code:?}");
        assert_eq!(
            code.len(),
            sample.len() - 1,
            "a literal is blanked byte by byte"
        );
        assert_eq!(code_of("x = '\neval(y)\n"), "x = '\neval(y)\n");
    }

    /// The table `lane_digest.py`'s selftest reads too, so the two readers give one answer.
    const RUN_REACH: &str = include_str!("../../../../scripts/lib/lane_digest_run_reach.json");

    #[test]
    fn pyrefs_run_reach_reads_as_the_python_reader_does() {
        let doc: serde_json::Value = serde_json::from_str(RUN_REACH).unwrap();
        let cases = doc["cases"].as_array().unwrap();
        let words = |v: &serde_json::Value| -> BTreeSet<String> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|w| w.as_str().unwrap().to_string())
                .collect()
        };
        // Red if two call sites' runs are read as one run, if a run reaches the code after a
        // statement that surely ends its block, a branch of
        // a test of the whole command line whose words it is not given, or a function it never
        // names; if a path joined onto a directory the code made with tempfile names a path of
        // the tree, or a parameter an importer or a caller with the tree may pass is read as one;
        // or if a case that may run anything is narrowed.
        assert!(cases.len() >= 10, "the table lost its cases");
        let answers: BTreeSet<bool> = cases
            .iter()
            .map(|c| c["options"].as_bool().unwrap())
            .collect();
        assert_eq!(
            answers,
            BTreeSet::from([false, true]),
            "the table lost a kind of answer"
        );
        for case in cases {
            let name = case["case"].as_str().unwrap();
            let text = case["text"].as_str().unwrap();
            let refs = match case.get("sites").and_then(|s| s.as_str()) {
                Some(sites) => {
                    let runs = call_modes(sites, "scripts/lib/x.py", py_options(text).as_ref());
                    python_runs_refs(&runs, &None, |given, used| {
                        python_refs(text, given.as_ref(), used.as_ref())
                    })
                }
                None => match case.get("used").filter(|u| !u.is_null()) {
                    Some(used) => python_refs(text, None, Some(&words(used))),
                    None => {
                        let given = (!case["given"].is_null()).then(|| words(&case["given"]));
                        python_refs(text, given.as_ref(), None)
                    }
                },
            };
            let reads: BTreeSet<String> = refs.unwrap().found.into_iter().map(|(p, _)| p).collect();
            assert_eq!(
                (py_options(text).is_some(), reads),
                (case["options"].as_bool().unwrap(), words(&case["reads"])),
                "{name}"
            );
        }
    }

    #[test]
    fn pyrefs_a_run_given_an_option_reaches_its_branch_alone() {
        let moded = "import argparse\n\nparser = argparse.ArgumentParser()\nparser.add_argument(\"--a\", action=\"store_true\")\nparser.add_argument(\"--b\", action=\"store_true\")\nargs, rest = parser.parse_known_args()\nif args.a:\n    print(\"docs/x.md\")\nelif args.b:\n    print(\"docs/y.md\")\nelse:\n    print(\"docs/z.md\")\n";
        let spawning = moded.replace(
            "print(\"docs/x.md\")",
            "subprocess.run([\"python3\", \"m.py\", \"--b\"])",
        );
        let reads = |text: &str, given: &[&str]| -> Vec<String> {
            let mut found: Vec<String> = python_refs(text, Some(&set(given)), None)
                .map(|refs| refs.found.into_iter().map(|(p, _)| p).collect())
                .unwrap_or_default();
            found.sort();
            found
        };
        // Red if a run given an option reaches the `else` of its test, or one given none reaches
        // less than every branch it can take, or a run that starts itself with another option is
        // read as this run alone.
        assert_eq!(reads(moded, &["a"]), strs(&["docs/x.md"]));
        assert_eq!(reads(moded, &["b"]), strs(&["docs/y.md"]));
        // Red if a command line parsed with its options and words intermixed is not read as one,
        // or a list the script builds and parses itself is read as its command line.
        let intermixed = moded.replace(
            "args, rest = parser.parse_known_args()",
            "args = parser.parse_intermixed_args()",
        );
        assert_eq!(reads(&intermixed, &["b"]), strs(&["docs/y.md"]));
        let listed = intermixed.replace("parse_intermixed_args()", "parse_intermixed_args(words)");
        assert_eq!(
            reads(&listed, &["b"]),
            strs(&["docs/x.md", "docs/y.md", "docs/z.md"])
        );
        assert_eq!(reads(moded, &[]), strs(&["docs/z.md"]));
        assert_eq!(
            reads(&spawning, &["a"]),
            strs(&["docs/y.md", "docs/z.md", "m.py"])
        );
        let const_moded = "import argparse\nimport subprocess\nimport sys\n\nOPT = \"--p\"\n\nparser = argparse.ArgumentParser()\nparser.add_argument(OPT, action=\"store_true\")\nparser.add_argument(\"--q\", action=\"store_true\")\nargs = parser.parse_args()\nif args.p:\n    print(\"docs/p.md\")\nelif args.q:\n    print(\"docs/q.md\")\n";
        let respawned = format!("{const_moded}subprocess.run([sys.executable, __file__, OPT])\n");
        // Red if an option a constant spells is not read as one, the constant's binding is read as
        // a run of the script with it, or a read of its name that runs the script is not.
        assert_eq!(reads(const_moded, &["q"]), strs(&["docs/q.md"]));
        assert_eq!(reads(&respawned, &["q"]), strs(&["docs/p.md", "docs/q.md"]));
    }

    #[test]
    fn pyrefs_reads_of_the_environment_the_key_does_not_hold_are_said() {
        let text = "import os\n\nNAME = \"CC\"\nOWN = \"WZ_ROOT\"\n\na = os.environ.get(NAME)\nb = os.environ.get(OWN, \"\")\nc = (os.environ if a else {}).get(\"RUSTFLAGS\")\nd = dict(os.environ)\ne = os.environ[\"HOME\"]\nos.environ[\"WZ_SET\"] = \"1\"\nos.environ.update(d)\nf = \"QNX_TARGET\" in os.environ\ng = os.getenv(\"CARGO_HOME\")\nh = os.environ.get(\"BX_GRANT_MEM_MB\")\ni = os.environ.get(\"WZ_TOOL_MEMORY_HELD\")\n";
        let mut got: Vec<String> = python_refs(text, None, None)
            .unwrap()
            .environ
            .iter()
            .map(|read| {
                read.rsplit_once(" (")
                    .map_or(read.as_str(), |(head, _)| head)
                    .to_string()
            })
            .collect();
        got.sort();
        // Red if a variable the key does not hold, or the whole environment, is read and not
        // said, or a variable the key holds, one that bounds the run or a write of the environment
        // is said.
        assert_eq!(
            got,
            strs(&[
                "reads CC of the environment",
                "reads HOME of the environment",
                "reads QNX_TARGET of the environment",
                "reads the whole environment",
            ])
        );
        // Red if a key holds what bounds the run, the id of the process that asks among it.
        assert!(!keyed_variable("WZ_TOOL_MEMORY_HELD"));
        assert!(keyed_variable("WZ_ROOT"));
        assert!(!unkeyed_variable("BX_GRANT_CORES"));
        assert!(unkeyed_variable("BX_POOL"));
    }

    #[test]
    fn pyrefs_a_top_level_path_and_a_wrapped_function_wait_for_their_readers() {
        let found_by = |text: &str,
                        used: Option<&[&str]>,
                        given: Option<&[&str]>|
         -> Option<BTreeSet<String>> {
            let used = used.map(set);
            let given = given.map(set);
            python_refs(text, given.as_ref(), used.as_ref())
                .map(|r| r.found.iter().map(|(f, _)| f.clone()).collect())
        };
        let has = |got: &Option<BTreeSet<String>>, path: &str| {
            got.as_ref().is_some_and(|g| g.contains(path))
        };
        let pathed = "from pathlib import Path\n\nROOT = Path(__file__).resolve().parents[2]\nCRATES = ROOT / \"crates\"\nLOCK: Path = ROOT / \"crates\" / \"Cargo.lock\"\nKEPT = CRATES.parents[0].parent / \"kept.toml\"\n\n\ndef parse(text):\n    return text.split()\n\n\ndef check():\n    return sorted(CRATES.iterdir())\n";
        let parse = found_by(pathed, Some(&["parse"]), None);
        // Red if `path_names` or the `/` arm of `inert_bindings` stop leaving a top-level path
        // for its readers: every importer of a config reader would read the whole of crates/.
        assert!(
            parse
                .as_ref()
                .is_some_and(|g| ["crates", "crates/Cargo.lock", "kept.toml"]
                    .iter()
                    .all(|p| !g.contains(*p))),
            "{parse:?}"
        );
        assert!(has(&found_by(pathed, Some(&["KEPT"]), None), "kept.toml"));
        assert!(has(&found_by(pathed, Some(&["check"]), None), "crates"));
        assert!(has(
            &found_by(pathed, Some(&["LOCK"]), None),
            "crates/Cargo.lock"
        ));
        let wrapped = "import contextlib\nimport functools\nfrom functools import lru_cache as cached\n\n\n@functools.lru_cache(maxsize=None)\ndef a():\n    return \"docs/a.md\"\n\n\n@cached\ndef b():\n    return \"docs/b.md\"\n\n\n@contextlib.contextmanager\ndef c():\n    yield \"docs/c.md\"\n\n\n@register\ndef d():\n    return \"docs/d.md\"\n\n\ndef parse(text):\n    return text\n";
        // Red if a function a wrapper of the standard library decorates is read by every import,
        // or one another decorator may keep is not.
        assert_eq!(
            found_by(wrapped, Some(&["parse"]), None),
            Some(set(&["docs/d.md"]))
        );
        assert!(has(&found_by(wrapped, Some(&["a"]), None), "docs/a.md"));
        let rebound =
            format!("{wrapped}\n\ndef e():\n    functools = None\n    return functools\n");
        // Red if a wrapper read through a name bound twice is trusted.
        assert!(has(
            &found_by(&rebound, Some(&["parse"]), None),
            "docs/a.md"
        ));
        for shape in [
            "ROOT = find_root()\n",
            "ROOT = Path(\".\")\nROOT = Path(\"..\")\n",
            "ROOT = Path(\".\")\nPath = str\n",
            "from paths import Path as P\nROOT = P(\".\")\n",
            "ROOT = Path(\".\") / NAME\n",
        ] {
            let joined = format!("from pathlib import Path\n\n{shape}CRATES = ROOT / \"crates\"\n\n\ndef parse(text):\n    return text\n");
            // Red if a name that may hold another object than a path of pathlib (an unknown call,
            // a name bound twice, a class not pathlib's, a `/` of a name) has its join wait for a
            // reader.
            assert!(
                has(&found_by(&joined, Some(&["parse"]), None), "crates"),
                "{shape}"
            );
        }
        let program = "import argparse\nfrom pathlib import Path\n\nROOT = Path(__file__).resolve().parents[2]\nCRATES = ROOT / \"crates\"\n\n\ndef selftest():\n    return 0\n\n\ndef check():\n    return sorted(CRATES.iterdir())\n\n\ndef main():\n    ap = argparse.ArgumentParser()\n    ap.add_argument(\"--check\", action=\"store_true\")\n    ap.add_argument(\"--selftest\", action=\"store_true\")\n    args = ap.parse_args()\n    if args.check:\n        return check()\n    return selftest()\n\n\nif __name__ == \"__main__\":\n    raise SystemExit(main())\n";
        let selftest = found_by(program, None, Some(&["selftest"]));
        // Red if `py_reached` reads a run's top-level path where it is bound, not where it is
        // read: a selftest that joins the root with crates/ and never reads the join would read
        // every crate.
        assert!(
            selftest.as_ref().is_some_and(|g| !g.contains("crates")),
            "{selftest:?}"
        );
        assert!(has(&found_by(program, None, Some(&["check"])), "crates"));
        let computed = program.replace(
            "def selftest():\n    return 0\n",
            "def selftest():\n    return __import__(NAME)\n",
        );
        // Red if a run that may name a value by a computed name has the value wait for a reader.
        assert!(has(
            &found_by(&computed, None, Some(&["selftest"])),
            "crates"
        ));
    }

    #[test]
    fn pyrefs_a_word_of_wildcards_alone_is_no_glob() {
        let text = "${f##*/} .*/ **/ */** /* deploy/*.json $ROOT/*/x docs/**/x";
        let words: Vec<&str> = globs(text).iter().map(|m| m.g(1)).collect();
        // Red if a word that names nothing is read as a glob, which every file of a tree would
        // match, or one that names a part of a path, or a variable that may, is not.
        assert_eq!(words, vec!["deploy/*.json", "$ROOT/*/x", "docs/**/x"]);
    }

    #[test]
    fn pyrefs_a_path_one_run_reads_is_read_one_no_run_reads_waits() {
        let read_once = PyRefs {
            imports: vec![],
            found: vec![("deploy/x".to_string(), false)],
            cargo: vec![],
            runs_lane: false,
            uses: IndexMap::new(),
            environ: vec![],
            unread: vec![],
            imports_read: vec![],
            params: vec![],
        };
        let unread_once = PyRefs {
            unread: vec![(
                "deploy/x".to_string(),
                false,
                Conds::from([Cond::Export("X".to_string())]),
            )],
            ..read_once.clone()
        };
        // Red if a path one run reads and another does not is taken as read by neither.
        assert!(merged_unread(&[read_once, unread_once.clone()]).is_empty());
        assert_eq!(
            merged_unread(&[unread_once.clone(), unread_once.clone()]),
            unread_once.unread
        );
    }
}
