// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The cargo calls of an executed shell text (`lane_digest`'s `cargo_calls`, with the variable
//! reading it rests on: `_constant_words` and `_expand`).

use crate::lane_graph::Ask;
use indexmap::IndexMap;
use std::collections::BTreeSet;
use std::sync::OnceLock;
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::shell::executed;

/// `Call`: one cargo call as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub sub: String,
    pub packages: Vec<String>,
    pub manifest: Option<String>,
    pub whole: bool,
    pub cwd: Option<String>,
    /// why it cannot be read ("" when it can)
    pub unresolved: String,
    /// the features it asks (`--features`, `-F`), None for every one (`--all-features`, or a
    /// value this reader cannot read), and whether the default set too
    pub features: Option<Vec<String>>,
    pub default: bool,
    /// the targets it compiles of the packages it names ([`Ask::targets`]), none for every one:
    /// those its words name, else its subcommand's own set ([`targets_of`])
    pub targets: Option<BTreeSet<String>>,
}

impl Call {
    /// What the call asks of each package it names.
    pub fn ask(&self) -> Ask {
        Ask {
            features: self.features.as_ref().map(|f| f.iter().cloned().collect()),
            default: self.default,
            targets: self.targets.clone(),
        }
    }
}

fn re(cell: &'static OnceLock<Re>, pattern: &str) -> &'static Re {
    cell.get_or_init(|| Re::new(pattern, pyre::NONE))
}

fn cargo_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"(?<![\w/.-])cargo(?:\s+\+[\w.-]+)?\s+([A-Za-z][\w-]*)([^\n;&|)]*)",
    )
}

pub fn spawns_cargo_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"["']cargo["']\s*,"#)
}

fn cd_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"\bcd\s+["']?([^\s"';&|)]+)"#)
}

fn assign_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r#"^\s*(?:local\s+|export\s+|readonly\s+)?([A-Za-z_]\w*)=(["']?)([^"'\s;()\x60]*)\2\s*$"#,
    )
}

fn var_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"\$\{?([A-Za-z_]\w*)\}?")
}

/// A word of a python argv list that reads as one shell word.
pub fn plain_word_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"[^\s"'\x60$;&|()<>\\]+"#)
}

fn for_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"^\s*for\s+([A-Za-z_]\w*)\s+in\s+(.*?)\s*(?:;\s*do\b.*)?$",
    )
}

fn literal_word_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"(["']?)([A-Za-z0-9_.+-]+)\1"#)
}

/// `_TEST_ARGS_CALL`: a `wz_test_args <crate> <file> [test]` command, the crate and the file in
/// its first two words.
fn test_args_call_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            &format!(r"{COMMAND_LEAD}wz_test_args[ \t]+([^\s;&|)]+)[ \t]+([^\s;&|)]+)"),
            pyre::NONE,
        )
    })
}

/// `_BLOCK_OPEN`: a word that opens a compound command.
fn block_open_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            &format!(r"{COMMAND_LEAD}(?:if|case|for|while|until|select)(?![\w-])"),
            pyre::NONE,
        )
    })
}

/// `_BLOCK_CLOSE`: a word that closes a compound command.
fn block_close_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            &format!(r"{COMMAND_LEAD}(?:fi|esac|done)(?![\w-])"),
            pyre::NONE,
        )
    })
}

/// `_TEST_ARRAYS`: the words that expand the arrays `wz_test_args` (scripts/lib/test_target.sh)
/// sets: each names the test target that holds the file the last `wz_test_args` named.
const TEST_ARRAYS: [&str; 2] = ["${WZ_TEST_ARGS[@]}", "${WZ_TEST_TARGET[@]}"];

fn rebinds_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"\b(?:read|local|declare|typeset|mapfile|readarray)\b")
}

fn literal_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"[A-Za-z0-9_.+-]+")
}

fn bare_cd_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"^\s*cd\s+["']?([^\s"';&|)]+)["']?\s*$"#)
}

/// `_expand`: `value` with the text's own plain assignments substituted, three rounds.
pub fn expand(value: &str, assigned: &IndexMap<String, String>) -> String {
    let mut value = value.to_string();
    for _ in 0..3 {
        value = var_re().sub(&value, |m| {
            assigned
                .get(m.g(1))
                .cloned()
                .unwrap_or_else(|| m.whole().to_string())
        });
    }
    value
}

/// `_constant_words`: each variable an executed shell text binds only by whole-line assignments
/// of one literal word, with every word it is given there.
pub fn constant_words(body: &str) -> IndexMap<String, Vec<String>> {
    let lines = py::splitlines(body);
    let mut words: IndexMap<String, BTreeSet<String>> = IndexMap::new();
    let mut computed: BTreeSet<String> = BTreeSet::new();
    for line in &lines {
        if let Some(a) = assign_re().match_(line) {
            if literal_re().fullmatch(a.g(3)).is_some() {
                words
                    .entry(a.g(1).to_string())
                    .or_default()
                    .insert(a.g(3).to_string());
            } else {
                computed.insert(a.g(1).to_string());
            }
        }
    }
    let mut names: Vec<&String> = words.keys().filter(|n| !computed.contains(*n)).collect();
    names.sort();
    let mut out = IndexMap::new();
    for name in names {
        let mention = Re::new(&format!(r"(?<!\w){}(?!\w)", pyre::escape(name)), pyre::NONE);
        let mut clean = true;
        for line in &lines {
            if assign_re().match_(line).is_some_and(|a| a.g(1) == name) {
                continue;
            }
            let stray = mention.finditer(line).iter().any(|m| {
                let before = &line[..m.start()];
                let after = &line[m.end()..];
                !(before.ends_with('$')
                    || (before.ends_with("${")
                        && !(after.starts_with('=') || after.starts_with(":="))))
            });
            if stray {
                clean = false;
                break;
            }
        }
        if clean {
            out.insert(name.clone(), words[name].iter().cloned().collect());
        }
    }
    out
}

/// `_shell_words`: the words of a shell text as the shell splits them, quotes taken off; None for
/// a quote left open (a value that runs past what the call's pattern holds).
fn shell_words(text: &str) -> Option<Vec<String>> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut words = vec![];
    let mut cur = String::new();
    let mut started = false;
    let mut i = 0;
    while i < n {
        let c = chars[i];
        if c == ' ' || c == '\t' || c == '\n' {
            if started {
                words.push(std::mem::take(&mut cur));
                started = false;
            }
            i += 1;
            continue;
        }
        started = true;
        if c == '\'' {
            let end = (i + 1..n).find(|&j| chars[j] == '\'')?;
            cur.extend(&chars[i + 1..end]);
            i = end + 1;
        } else if c == '"' {
            i += 1;
            loop {
                if i >= n {
                    return None;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                if chars[i] == '\\' && i + 1 < n && "\"\\$\x60".contains(chars[i + 1]) {
                    cur.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                cur.push(chars[i]);
                i += 1;
            }
        } else if c == '\\' && i + 1 < n {
            cur.push(chars[i + 1]);
            i += 2;
        } else {
            cur.push(c);
            i += 1;
        }
    }
    if started {
        words.push(cur);
    }
    Some(words)
}

/// `_features_of`: (the features a cargo call's words ask, None for every one or for a value this
/// reader cannot read; whether with the default set). Words after `--` are the program's.
fn features_of(args: &str, assigned: &IndexMap<String, String>) -> (Option<Vec<String>>, bool) {
    let Some(words) = shell_words(args) else {
        return (None, true);
    };
    let mut values: Vec<String> = vec![];
    let mut every = false;
    let mut default = true;
    let mut i = 0;
    while i < words.len() {
        let w = words[i].as_str();
        if w == "--" {
            break;
        }
        if w == "--all-features" {
            every = true;
        } else if w == "--no-default-features" {
            default = false;
        } else if w == "--features" || w == "-F" {
            if i + 1 >= words.len() {
                every = true;
            } else {
                values.push(words[i + 1].clone());
                i += 1;
            }
        } else if let Some(v) = w.strip_prefix("--features=") {
            values.push(v.to_string());
        } else if let Some(v) = w.strip_prefix("-F").filter(|v| !v.is_empty()) {
            values.push(v.to_string());
        }
        i += 1;
    }
    let mut out = vec![];
    for v in values {
        let v = expand(&v, assigned);
        if v.contains('$') || v.contains('\x60') {
            return (None, default);
        }
        out.extend(
            v.split(|c: char| c.is_whitespace() || c == ',')
                .filter(|x| !x.is_empty())
                .map(str::to_string),
        );
    }
    ((!every).then_some(out), default)
}

/// `_DEFAULT_TARGETS`: the targets a subcommand compiles of a package when its call names none
/// (`cargo test` checks its examples build); none for a subcommand that compiles, or reads, every
/// target.
fn default_targets(sub: &str) -> Option<BTreeSet<String>> {
    let kinds: &[&str] = match sub {
        "test" => &["lib", "bins", "tests", "examples"],
        "bench" => &["lib", "bins", "benches"],
        "build" | "check" | "clippy" | "doc" | "run" => &["lib", "bins"],
        _ => return None,
    };
    Some(kinds.iter().map(|k| k.to_string()).collect())
}

/// `_KIND_FLAGS`: a word that names a kind of target, and the kind.
const KIND_FLAGS: [(&str, &str); 6] = [
    ("--lib", "lib"),
    ("--bins", "bins"),
    ("--tests", "tests"),
    ("--examples", "examples"),
    ("--benches", "benches"),
    ("--doc", "lib"),
];

/// `_ONE_FLAGS`: a word that names one target, and the table it is a target of.
const ONE_FLAGS: [(&str, &str); 4] = [
    ("--bin", "bin"),
    ("--test", "test"),
    ("--example", "example"),
    ("--bench", "bench"),
];

/// `_VALUE_FLAGS`: the words whose value names no target.
const VALUE_FLAGS: [&str; 15] = [
    "-p",
    "--package",
    "--features",
    "-F",
    "--manifest-path",
    "--target",
    "--target-dir",
    "--profile",
    "--message-format",
    "-j",
    "--jobs",
    "--config",
    "--color",
    "-Z",
    "--exclude",
];

/// `_targets_of`: the targets a cargo call compiles of the packages it names: those its words
/// name, else its subcommand's own set; none for every one (`--all-targets`, a subcommand
/// [`default_targets`] does not know, a name given as a pattern, or a word this reader cannot
/// read). A word of [`TEST_ARRAYS`] names the test target of each file of `held`
/// (`testfile:<file>`, [`crate::lane_graph::untargeted`]), the files the arrays may hold for the
/// call's package; none when `held` is none. Words after `--` are the program's.
pub fn targets_of(sub: &str, args: &str, held: Option<&[String]>) -> Option<BTreeSet<String>> {
    let words = shell_words(args)?;
    let mut named = BTreeSet::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i].as_str();
        if w == "--" {
            break;
        }
        let (flag, value) = match w.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_string())),
            None => (w, None),
        };
        if VALUE_FLAGS.contains(&flag) {
            i += if value.is_some() { 1 } else { 2 };
            continue;
        }
        if let Some(held) = held.filter(|h| !h.is_empty() && TEST_ARRAYS.contains(&w)) {
            named.extend(held.iter().map(|name| format!("testfile:{name}")));
            i += 1;
            continue;
        }
        if w.contains(['$', '\x60']) || w == "--all-targets" {
            return None;
        }
        if let Some((_, kind)) = KIND_FLAGS.iter().find(|(f, _)| *f == w) {
            named.insert(kind.to_string());
        } else if let Some((_, table)) = ONE_FLAGS.iter().find(|(f, _)| *f == flag) {
            let value = match value {
                Some(value) => value,
                None => {
                    i += 1;
                    words.get(i)?.clone()
                }
            };
            if value.is_empty()
                || value.starts_with('-')
                || value.contains(['$', '\x60', '*', '?', '['])
            {
                return None;
            }
            named.insert(format!("{table}:{value}"));
        }
        i += 1;
    }
    if named.is_empty() {
        default_targets(sub)
    } else {
        Some(named)
    }
}

/// `cargo_calls`: every cargo call of an executed shell text.
pub fn cargo_calls(text: &str) -> Vec<Call> {
    let mut out = Vec::new();
    let mut assigned: IndexMap<String, String> = IndexMap::new();
    let mut looped: IndexMap<String, Vec<String>> = IndexMap::new();
    let mut last_cd: Option<String> = None;
    // What the arrays of `wz_test_args` may hold: (crate, file) of each statement that may have
    // set them last, none for one whose words this reader cannot read or before any. A statement
    // the text runs whatever happens (the first word of a line outside every compound command,
    // after a line that does not end in an operator) replaces what they held; any other adds to
    // it.
    let mut holds: Vec<Option<(String, String)>> = vec![None];
    let mut depth: usize = 0;
    let mut before = String::new();
    let body = executed(text);
    let constant = constant_words(&body);
    for line in py::splitlines(&body) {
        let mut said = false;
        for given in test_args_call_re().finditer(line) {
            said = true;
            let crate_word = literal_word_re()
                .fullmatch(given.g(1))
                .map(|m| m.g(2).to_string());
            let file_word = literal_word_re()
                .fullmatch(given.g(2))
                .map(|m| m.g(2).to_string());
            let got = crate_word.zip(file_word);
            let first = py::lstrip(line)
                .strip_prefix("wz_test_args")
                .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'));
            let after = before.trim_end();
            let sure = depth == 0
                && given.start() == 0
                && first
                && !(after.ends_with("&&") || after.ends_with('|'));
            if sure {
                holds = vec![got];
            } else {
                holds.push(got);
            }
        }
        // A mention this reader does not read as a command (in a string, with no file) may set
        // them.
        if line.contains("wz_test_args") && !said {
            holds.push(None);
        }
        let opens = block_open_re().finditer(line).len();
        let closes = block_close_re().finditer(line).len();
        depth = (depth + opens).saturating_sub(closes);
        if !py::strip(line).is_empty() {
            before = line.to_string();
        }
        if let Some(a) = assign_re().match_(line) {
            let v = expand(a.g(3), &assigned);
            assigned.insert(a.g(1).to_string(), v);
        }
        if let Some(lp) = for_re().match_(line) {
            let words: Vec<Option<String>> = py::split_ws(lp.g(2))
                .into_iter()
                .map(|w| literal_word_re().fullmatch(w).map(|m| m.g(2).to_string()))
                .collect();
            if !words.is_empty() && words.iter().all(Option::is_some) {
                looped
                    .entry(lp.g(1).to_string())
                    .or_default()
                    .extend(words.into_iter().flatten());
            } else {
                looped.shift_remove(lp.g(1));
            }
        } else {
            let names: Vec<String> = looped.keys().cloned().collect();
            for name in names {
                let assigns = Re::new(
                    &format!(r"^\s*(?:local\s+|export\s+|readonly\s+)?{name}="),
                    pyre::NONE,
                )
                .match_(line)
                .is_some();
                let rebinds = rebinds_re().search(line).is_some()
                    && Re::new(&format!(r"(?<![\w${{]){name}(?![\w}}])"), pyre::NONE)
                        .search(line)
                        .is_some();
                if assigns || rebinds {
                    looped.shift_remove(&name);
                }
            }
        }
        if let Some(bare) = bare_cd_re().match_(line) {
            last_cd = Some(expand(bare.g(1), &assigned));
        }
        // `for tool in git cargo rustfmt` lists words; a `cargo` among them runs nothing.
        let listed = for_re().match_(line).and_then(|lp| lp.span(2));
        for m in cargo_re().finditer(line) {
            if listed.is_some_and(|(a, b)| a <= m.start() && m.start() < b) {
                continue;
            }
            let quoted = line[..m.start()].matches('"').count() % 2 == 1;
            let toks: Vec<&str> = py::split_ws(m.g(2))
                .into_iter()
                .map(|t| py::strip_chars(t, "\"'"))
                .collect();
            let mut packages: Vec<String> = Vec::new();
            let mut manifest: Option<String> = None;
            let mut whole = false;
            let mut bad = String::new();
            let mut i = 0;
            while i < toks.len() {
                let tok = toks[i];
                let mut value: Option<String> = None;
                if (tok == "-p" || tok == "--package") && i + 1 < toks.len() {
                    value = Some(toks[i + 1].to_string());
                    i += 1;
                } else if let Some(v) = tok.strip_prefix("--package=") {
                    value = Some(v.to_string());
                } else if tok.starts_with("-p") && tok.chars().count() > 2 && !tok.starts_with("--")
                {
                    value = Some(tok[2..].to_string());
                } else if tok == "--manifest-path" && i + 1 < toks.len() {
                    manifest = Some(expand(toks[i + 1], &assigned));
                    i += 1;
                } else if let Some(v) = tok.strip_prefix("--manifest-path=") {
                    manifest = Some(expand(v, &assigned));
                } else if tok == "--workspace" || tok == "--all" {
                    whole = true;
                }
                if let Some(value) = value {
                    let var = var_re().fullmatch(&value).map(|v| v.g(1).to_string());
                    if let Some(words) = var.as_ref().and_then(|v| looped.get(v)) {
                        packages.extend(words.iter().cloned());
                    } else if let Some(words) = var.as_ref().and_then(|v| constant.get(v)) {
                        packages.extend(words.iter().cloned());
                    } else {
                        if value.contains('$') || value.contains('\x60') || value.is_empty() {
                            let shown = if value.is_empty() {
                                "nothing"
                            } else {
                                value.as_str()
                            };
                            bad = format!(
                                "cargo {} names its packages through a variable ({shown})",
                                m.g(1)
                            );
                        }
                        packages.push(value);
                    }
                }
                i += 1;
            }
            let cds = cd_re().findall(&line[..m.start()]);
            let cwd = match cds.last() {
                Some(cd) => Some(expand(cd, &assigned)),
                None => last_cd.clone(),
            };
            if quoted && packages.is_empty() && manifest.is_none() {
                continue;
            }
            let (features, default) = features_of(m.g(2), &assigned);
            let held: Option<Vec<String>> = holds
                .iter()
                .all(|h| {
                    h.as_ref()
                        .is_some_and(|(c, _)| packages.len() == 1 && packages[0] == *c)
                })
                .then(|| {
                    holds
                        .iter()
                        .flatten()
                        .map(|(_, f)| f.clone())
                        .collect::<BTreeSet<String>>()
                        .into_iter()
                        .collect()
                });
            out.push(Call {
                sub: m.g(1).to_string(),
                packages,
                manifest,
                whole,
                cwd,
                unresolved: bad,
                features,
                default,
                targets: targets_of(m.g(1), m.g(2), held.as_deref()),
            });
        }
    }
    out
}

/// `_COMMAND_LEAD`: where a command starts on a line: its start, an operator or a reserved word
/// that leads one.
pub const COMMAND_LEAD: &str = r"(?:^|[;&|({!]|\b(?:then|do|else|elif|if|while|until)\b)[ \t]*";

/// `_POSITIONAL`: a positional parameter a function is given, `$1` or `${1}`.
pub fn positional_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"\$(?:([1-9])|\{([1-9])\})")
}

/// `_REPOSITIONS`: what gives a function's positional parameters other values than its call's
/// words.
fn repositions_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"(?<![\w-])(?:shift|getopts)(?![\w-])|(?<![\w-])set[ \t]+--",
    )
}

fn command_ends_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, &format!("{COMMAND_LEAD}$"))
}

fn empty_parens_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"[ \t]*\([ \t]*\)")
}

fn function_word_before_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"(?:^|[ \t])function[ \t]+$")
}

fn call_rest_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"[^;&|)<>]*")
}

/// `call_words`: the words each call of function `name` in `texts` gives it, quotes taken off;
/// None where a text names it other than as the first word of a command whose words this reader
/// splits (a name handed to another command, which may call it with any words). Its own definition
/// is no call.
pub fn call_words<'t>(
    texts: impl IntoIterator<Item = &'t str>,
    name: &str,
) -> Option<Vec<Vec<String>>> {
    let pattern = Re::new(
        &format!(r"(?<![\w:.-]){}(?![\w:.-])", pyre::escape(name)),
        pyre::NONE,
    );
    let mut sites = vec![];
    for text in texts {
        let body = executed(text);
        for line in py::splitlines(&body) {
            for m in pattern.finditer(line) {
                let after = &line[m.end()..];
                let before = &line[..m.start()];
                if empty_parens_re().match_(after).is_some()
                    || function_word_before_re().search(before).is_some()
                {
                    continue;
                }
                command_ends_re().search(before)?;
                let rest = call_rest_re().match_(after).map_or("", |c| c.whole());
                sites.push(shell_words(rest)?);
            }
        }
    }
    Some(sites)
}

/// `given_texts`: a function's definition as each call in `sites` runs it: each positional
/// parameter the call gives a literal word replaced by that word ([`call_words`]). The definition
/// as written where no call is known, or where it moves its parameters (`shift`, `set --`,
/// `getopts`).
pub fn given_texts(text: &str, sites: Option<&[Vec<String>]>) -> Vec<String> {
    let sites = match sites {
        Some(sites) if !sites.is_empty() && repositions_re().search(&executed(text)).is_none() => {
            sites
        }
        _ => return vec![text.to_string()],
    };
    let given: BTreeSet<String> = sites
        .iter()
        .map(|words| {
            positional_re().sub(text, |m| {
                let k: usize = m.get(1).or(m.get(2)).unwrap_or("0").parse().unwrap_or(0);
                match words.get(k.wrapping_sub(1)) {
                    Some(w) if literal_re().fullmatch(w).is_some() => w.clone(),
                    _ => m.whole().to_string(),
                }
            })
        })
        .collect();
    given.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(calls: &[Call]) -> Vec<(Vec<String>, bool)> {
        calls
            .iter()
            .map(|c| (c.packages.clone(), !c.unresolved.is_empty()))
            .collect()
    }

    fn strs(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn calls_read_their_features() {
        let calls = cargo_calls(concat!(
            "car",
            "go test -p a --features \"x y\" -F z,w --no-default-features -- --features q\ncar",
            "go build -p b --all-features\ncar",
            "go build -p c --features \"$F\"\ncar",
            "go build -p d\nF2=m\ncar",
            "go test -p e --features=$F2\n"
        ));
        let got: Vec<(Option<Vec<String>>, bool)> = calls
            .iter()
            .map(|c| (c.features.clone(), c.default))
            .collect();
        // Red if a computed or an all-features value narrows a build, or words after `--` are read.
        assert_eq!(
            got,
            vec![
                (Some(strs(&["x", "y", "z", "w"])), false),
                (None, true),
                (None, true),
                (Some(vec![]), true),
                (Some(strs(&["m"])), true)
            ]
        );
        assert_eq!(
            calls[0].ask(),
            Ask {
                features: Some(["w", "x", "y", "z"].iter().map(|s| s.to_string()).collect()),
                default: false,
                targets: Some(
                    ["bins", "examples", "lib", "tests"]
                        .iter()
                        .map(|s| s.to_string())
                        .collect()
                ),
            }
        );
    }

    /// Red if a call's targets are read as fewer than it compiles: a word that may expand to any
    /// (`--all-targets`) must leave them unread, a value of a flag that names none must not.
    #[test]
    fn calls_read_their_targets() {
        let cases: [(&str, &str, Option<&[&str]>); 11] = [
            ("test", "-p x --lib --quiet", Some(&["lib"])),
            (
                "test",
                "-p x --test it name -- --exact --lib",
                Some(&["test:it"]),
            ),
            (
                "test",
                "-p x --features \"$F\" --manifest-path=$M --lib",
                Some(&["lib"]),
            ),
            ("test", "-p x \"${ARGS[@]}\"", None),
            ("test", "-p x --test 'a*'", None),
            (
                "test",
                "--test=it --example ex",
                Some(&["example:ex", "test:it"]),
            ),
            (
                "test",
                "-p x name",
                Some(&["bins", "examples", "lib", "tests"]),
            ),
            ("clippy", "-p x --all-targets -- -D warnings", None),
            ("clippy", "-p x -- -D warnings", Some(&["bins", "lib"])),
            ("clippy", "-p x --tests", Some(&["tests"])),
            ("fmt", "--all", None),
        ];
        for (sub, words, want) in cases {
            let want: Option<BTreeSet<String>> =
                want.map(|w| w.iter().map(|s| s.to_string()).collect());
            assert_eq!(targets_of(sub, words, None), want, "cargo {sub} {words}");
        }
        let held = ["t".to_string(), "u".to_string()];
        assert_eq!(
            targets_of("test", "-p x \"${WZ_TEST_ARGS[@]}\"", Some(&held[..1])),
            Some(BTreeSet::from(["testfile:t".to_string()]))
        );
        assert_eq!(
            targets_of("test", "-p x \"${WZ_TEST_ARGS[@]}\"", Some(&held)),
            Some(BTreeSet::from([
                "testfile:t".to_string(),
                "testfile:u".to_string()
            ]))
        );
        assert_eq!(
            targets_of("test", "-p x \"${WZ_TEST_ARGS[@]}\"", None),
            None
        );
    }

    /// `cargo_calls` reads the arrays `wz_test_args` sets as the file the statements before the
    /// call may have set: the last one the text runs whatever happens, with each conditional one
    /// after it; none for one of another crate or one whose words are not literal.
    #[test]
    fn calls_read_the_arrays_wz_test_args_sets() {
        let calls = cargo_calls(concat!(
            "wz_test_args leaf t\n",
            "_runci_leg a -- cargo test -p leaf \"${WZ_TEST_ARGS[@]}\" --quiet\n",
            "_runci_leg b -- cargo clippy -p leaf \"${WZ_TEST_TARGET[@]}\" -- -D warnings\n",
            "wz_test_args leaf u\n",
            "cargo test -p leaf \"${WZ_TEST_ARGS[@]}\"\n",
            "if [[ -n \"$x\" ]]; then\n    wz_test_args leaf v\nfi\n",
            "cargo test -p leaf \"${WZ_TEST_ARGS[@]}\"\n",
            "wz_test_args leaf w\ncargo test -p other \"${WZ_TEST_ARGS[@]}\"\n",
            "wz_test_args leaf \"$s\"\ncargo test -p leaf \"${WZ_TEST_ARGS[@]}\"\n",
            "wz_test_args leaf y\ncargo test -p leaf --lib\n",
        ));
        let set = |names: &[&str]| -> Option<BTreeSet<String>> {
            Some(names.iter().map(|n| n.to_string()).collect())
        };
        let got: Vec<Option<BTreeSet<String>>> = calls.into_iter().map(|c| c.targets).collect();
        assert_eq!(
            got,
            [
                set(&["testfile:t"]),
                set(&["testfile:t"]),
                set(&["testfile:u"]),
                set(&["testfile:u", "testfile:v"]),
                None,
                None,
                set(&["lib"]),
            ]
        );
    }

    /// A call as a test shows it: its subcommand, packages, manifest and directory.
    type Shown<'a> = (&'a str, Vec<String>, Option<&'a str>, Option<&'a str>);

    #[test]
    fn calls_are_read_from_executed_lines() {
        let calls = cargo_calls(concat!(
            "cd crates && car",
            "go test -p a --features x\necho \"car",
            "go test failed\"\ncar",
            "go build --manifest-path \"$ROOT/deploy/x/Cargo.toml\"\n# car",
            "go test -p commented\n"
        ));
        let got: Vec<Shown<'_>> = calls
            .iter()
            .map(|c| {
                (
                    c.sub.as_str(),
                    c.packages.clone(),
                    c.manifest.as_deref(),
                    c.cwd.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ("test", strs(&["a"]), None, Some("crates")),
                ("build", vec![], Some("$ROOT/deploy/x/Cargo.toml"), None)
            ]
        );
    }

    #[test]
    fn a_call_gives_its_words_to_the_positional_parameters() {
        let def = "b() {\n    cargo build -p \"$1\" --target-dir \"${2}\"\n}";
        let sites = call_words(
            ["b leaf \"$dir\" || return 1\nif ! b core; then x; fi", def],
            "b",
        );
        // Red if a call's words are not read, or the definition's own header is read as a call.
        assert_eq!(sites, Some(vec![strs(&["leaf", "$dir"]), strs(&["core"])]));
        // Red if a literal word is not put in place of its parameter, or a computed one is.
        assert_eq!(
            given_texts(def, sites.as_deref()),
            vec![
                "b() {\n    cargo build -p \"core\" --target-dir \"${2}\"\n}".to_string(),
                "b() {\n    cargo build -p \"leaf\" --target-dir \"${2}\"\n}".to_string(),
            ]
        );
        // Red if a name handed to another command is read as a call with known words.
        assert_eq!(call_words(["retry b leaf"], "b"), None);
        // Red if a definition that moves its parameters is read with its calls' words.
        let shifted = "b() {\n    shift\n    cargo build -p \"$1\"\n}";
        assert_eq!(
            given_texts(shifted, Some(&[strs(&["leaf", "core"])])),
            vec![shifted.to_string()]
        );
    }

    #[test]
    fn a_cargo_a_for_lists_is_no_call() {
        // Red if the word list of a `for` is read as a command: `cargo rustfmt` would be a call.
        assert!(
            cargo_calls("for tool in git cargo rustfmt; do\n    command -v \"$tool\"\ndone\n")
                .is_empty()
        );
        // Red if the body after `; do` on the same line is left out with the list.
        assert_eq!(
            cargo_calls("for m in a; do cargo test -p \"$m\"; done\n").len(),
            1
        );
    }

    #[test]
    fn calls_read_loop_and_constant_variables() {
        let looped = cargo_calls("for crate in a \"b\"; do\n    (cd crates && cargo build -p \"$crate\")\ndone\nread -r crate\ncargo build -p \"${crate}\"\n");
        assert_eq!(
            shape(&looped),
            vec![(strs(&["a", "b"]), false), (strs(&["${crate}"]), true)]
        );
        let over = cargo_calls("for m in $list; do cargo test -p \"$m\"; done\n");
        assert_eq!(shape(&over), vec![(strs(&["$m"]), true)]);
        let plain = cargo_calls(
            "BIN=wz-a\nbuild() {\n    cargo build -p \"$BIN\"\n}\nR=a\nR=\"b\"\ncargo test -p \"${R}\"\nP=a\nread -r P\ncargo build -p \"$P\"\nQ=a\nQ=\"$1\"\ncargo build -p \"$Q\"\nS=a\necho \"${S:=b}\"\ncargo build -p \"$S\"\n",
        );
        assert_eq!(
            shape(&plain),
            vec![
                (strs(&["wz-a"]), false),
                (strs(&["a", "b"]), false),
                (strs(&["$P"]), true),
                (strs(&["$Q"]), true),
                (strs(&["$S"]), true)
            ]
        );
    }
}
