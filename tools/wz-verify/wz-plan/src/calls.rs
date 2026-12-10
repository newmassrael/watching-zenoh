// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The cargo calls of an executed shell text (`lane_digest`'s `cargo_calls`, with the variable
//! reading it rests on: `_constant_words` and `_expand`).

use crate::lane_graph::Ask;
use crate::outside::{outside_names, outside_word};
use indexmap::IndexMap;
use std::collections::BTreeSet;
use std::sync::OnceLock;
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::shell::{defined_name, executed, inner_defs};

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
    /// whether it builds in a place outside the repository (`outside_names`): its manifest is
    /// under a declared name, or its directory is and no manifest takes it elsewhere
    pub outside: bool,
}

impl Call {
    /// What the call asks of each package it names.
    pub fn ask(&self) -> Ask {
        Ask {
            features: self.features.as_ref().map(|f| f.iter().cloned().collect()),
            default: self.default,
        }
    }
}

fn re(cell: &'static OnceLock<Re>, pattern: &str) -> &'static Re {
    cell.get_or_init(|| Re::new(pattern, pyre::NONE))
}

/// `_CARGO`: a cargo call: a toolchain word (`+stable`, or one a word computes) skipped, then its
/// subcommand, a name or a word an expansion computes (read as unresolved, never as no call).
fn cargo_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r#"(?<![\w/.-])cargo(?:\s+["']?\+[^\s;&|)]*)?\s+([A-Za-z][\w-]*|["']?\$[^\s;&|)]*)([^\n;&|)]*)"#,
    )
}

/// `FORWARDS_WHY`: why a cargo call whose words are all its function's parameters is not read
/// where it stands.
pub const FORWARDS_WHY: &str = "cargo runs the words its caller gives";

/// `_FORWARDED`: the words a function forwards to the command it runs: all its parameters.
pub fn forwarded_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"["']?\$(?:@|\*|\{[@*]\})["']?"#)
}

/// `_PARAMETERS`: whether a text reads a function's parameters: `$1`, `${1}`, `$@`, `$*`.
pub fn parameters_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"\$(?:[1-9@*]|\{[1-9@*]\})")
}

pub fn spawns_cargo_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"["']cargo["']\s*,"#)
}

fn cd_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"\bcd\s+["']?([^\s"';&|)]+)"#)
}

pub fn assign_re() -> &'static Re {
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

/// `_ARRAY_OPEN`: an array bound to a list (`local subsets=(`), its elements on the line or on
/// those that follow.
fn array_open_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"^\s*(?:local\s+|declare\s+-a\s+|readonly\s+)?([A-Za-z_]\w*)=\(",
    )
}

/// `_FOR_ARRAY`: a `for` over every element of an array, each one word.
fn for_array_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r#"^\s*for\s+([A-Za-z_]\w*)\s+in\s+"\$\{([A-Za-z_]\w*)\[@\]\}"\s*;\s*do\s*$"#,
    )
}

fn do_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"(?:^|[;\s])do(?=\s|$)")
}

fn done_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"(?:^|[;\s])done(?=[\s;)|&]|$)")
}

/// `_literal_arrays`: each array an executed shell text binds once, to a list of literal
/// elements: its elements. One the text binds or changes any other way, or whose list holds an
/// expansion or a pattern, is none.
fn literal_arrays(lines: &[&str]) -> IndexMap<String, Vec<String>> {
    let mut found: IndexMap<String, Option<Vec<String>>> = IndexMap::new();
    let mut i = 0;
    while i < lines.len() {
        let Some(m) = array_open_re().match_(lines[i]) else {
            i += 1;
            continue;
        };
        let name = m.g(1).to_string();
        let mut text = lines[i][m.end()..].to_string();
        let mut j = i;
        while !text.replace("\\)", "").contains(')') && j + 1 < lines.len() {
            j += 1;
            text.push('\n');
            text.push_str(lines[j]);
        }
        let (inner, rest) = match text.rfind(')') {
            Some(k) => (&text[..k], &text[k + 1..]),
            None => ("", text.as_str()),
        };
        let words = shell_words(inner);
        let literal = words.is_some()
            && rest.trim().is_empty()
            && !inner.contains(['$', '\x60', '*', '?', '[', '('])
            && !found.contains_key(&name);
        found.insert(name, if literal { words } else { None });
        i = j + 1;
    }
    let body = lines.join("\n");
    let mut out = IndexMap::new();
    for (name, words) in found {
        let Some(words) = words else { continue };
        let escaped = pyre::escape(&name);
        let binds = Re::new(
            &format!(r"(?<![\w$]){escaped}(?:\[[^\]]*\])?\+?="),
            pyre::NONE,
        )
        .finditer(&body)
        .len();
        let changes = Re::new(
            &format!(
                r"\b(?:read|mapfile|readarray|unset|declare|typeset)\b[^\n]*(?<![\w$]){escaped}\b"
            ),
            pyre::NONE,
        )
        .search(&body)
        .is_some();
        if binds == 1 && !changes {
            out.insert(name, words);
        }
    }
    out
}

/// `_array_loops`: an executed shell text with each `for` over a literal array unrolled where its
/// variable spells a command: a line of its body that names the variable unquoted (`cargo $s`)
/// is that line once for each element, the element's words in its place. A loop whose variable
/// its body binds again is left as it is.
fn array_loops(body: &str) -> String {
    let lines = py::splitlines(body);
    let arrays = literal_arrays(&lines);
    if arrays.is_empty() {
        return body.to_string();
    }
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        out.push(line.to_string());
        i += 1;
        let Some(lp) = for_array_re().match_(line) else {
            continue;
        };
        let Some(elements) = arrays.get(lp.g(2)) else {
            continue;
        };
        let var = lp.g(1);
        let (mut depth, start) = (1isize, i);
        while i < lines.len() && depth != 0 {
            depth += do_re().finditer(lines[i]).len() as isize;
            depth -= done_re().finditer(lines[i]).len() as isize;
            i += 1;
        }
        let inside = if depth == 0 {
            &lines[start..i - 1]
        } else {
            &lines[start..i]
        };
        let use_ = Re::new(&format!(r"\$(?:{var}\b|\{{{var}\}})"), pyre::NONE);
        let assigns = Re::new(
            &format!(r"^\s*(?:local\s+|export\s+|readonly\s+)?{var}="),
            pyre::NONE,
        );
        let mention = Re::new(&format!(r"(?<![\w$]){var}\b"), pyre::NONE);
        let rebound = inside.iter().any(|l| {
            assigns.match_(l).is_some()
                || (rebinds_re().search(l).is_some() && mention.search(l).is_some())
        });
        if rebound {
            out.extend(lines[start..i].iter().map(|l| l.to_string()));
            continue;
        }
        for l in inside {
            let unquoted: Vec<(usize, usize)> = use_
                .finditer(l)
                .iter()
                .filter(|m| l[..m.start()].matches('"').count() % 2 == 0)
                .map(|m| (m.start(), m.end()))
                .collect();
            if unquoted.is_empty() {
                out.push(l.to_string());
                continue;
            }
            for element in elements {
                let mut spelled = String::new();
                let mut last = 0;
                for &(a, b) in &unquoted {
                    spelled.push_str(&l[last..a]);
                    spelled.push_str(element);
                    last = b;
                }
                spelled.push_str(&l[last..]);
                out.push(spelled);
            }
        }
        if depth == 0 {
            out.push(lines[i - 1].to_string());
        }
    }
    out.join("\n")
}

/// `cargo_calls`: every cargo call of an executed shell text; a `for` over an array the text
/// binds once to literal elements is read as one call for each element ([`array_loops`]).
pub fn cargo_calls(text: &str) -> Vec<Call> {
    let mut out = Vec::new();
    let mut assigned: IndexMap<String, String> = IndexMap::new();
    let mut looped: IndexMap<String, Vec<String>> = IndexMap::new();
    let mut last_cd: Option<String> = None;
    let mut last_cd_raw: Option<String> = None;
    let body = array_loops(&executed(text));
    let constant = constant_words(&body);
    let declared = outside_names(text).0;
    let is_declared = |name: &str| declared.contains(name);
    for line in py::splitlines(&body) {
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
            last_cd_raw = Some(bare.g(1).to_string());
        }
        // `for tool in git cargo rustfmt` lists words; a `cargo` among them runs nothing.
        let listed = for_re().match_(line).and_then(|lp| lp.span(2));
        for m in cargo_re().finditer(line) {
            if listed.is_some_and(|(a, b)| a <= m.start() && m.start() < b) {
                continue;
            }
            let quoted = line[..m.start()].matches('"').count() % 2 == 1;
            if !m.g(1).starts_with(|c: char| c.is_ascii_alphabetic()) {
                // A subcommand a word computes: what it builds or reads is not on the line.
                if !quoted {
                    let word = m.g(1);
                    let why = if forwarded_re().fullmatch(word).is_some() {
                        format!("{FORWARDS_WHY} ({word})")
                    } else {
                        format!("cargo runs a subcommand a word computes ({word})")
                    };
                    let cds = cd_re().findall(&line[..m.start()]);
                    let cwd = match cds.last() {
                        Some(cd) => Some(expand(cd, &assigned)),
                        None => last_cd.clone(),
                    };
                    out.push(Call {
                        sub: "?".into(),
                        packages: vec![],
                        manifest: None,
                        whole: false,
                        cwd,
                        unresolved: why,
                        features: None,
                        default: true,
                        outside: false,
                    });
                }
                continue;
            }
            let toks: Vec<&str> = py::split_ws(m.g(2))
                .into_iter()
                .map(|t| py::strip_chars(t, "\"'"))
                .collect();
            let mut packages: Vec<String> = Vec::new();
            let mut manifest_raw: Option<String> = None;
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
                    manifest_raw = Some(toks[i + 1].to_string());
                    i += 1;
                } else if let Some(v) = tok.strip_prefix("--manifest-path=") {
                    manifest_raw = Some(v.to_string());
                } else if tok == "--workspace" || tok == "--all" {
                    whole = true;
                } else if m.g(1) == "install" && tok == "--path" && i + 1 < toks.len() {
                    // `cargo install --path DIR` builds the package whose manifest is in DIR.
                    manifest_raw = Some(py::join(toks[i + 1], "Cargo.toml"));
                    i += 1;
                } else if let Some(v) = tok.strip_prefix("--path=").filter(|_| m.g(1) == "install")
                {
                    manifest_raw = Some(py::join(v, "Cargo.toml"));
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
            if quoted && packages.is_empty() && manifest_raw.is_none() {
                continue;
            }
            let manifests: Vec<Option<String>> = match &manifest_raw {
                None => vec![None],
                Some(raw) => word_values(raw, &assigned, &looped, &constant)
                    .into_iter()
                    .map(Some)
                    .collect(),
            };
            let (features, default) = features_of(m.g(2), &assigned);
            let cwd_raw = cds.last().cloned().or_else(|| last_cd_raw.clone());
            let outside = !declared.is_empty()
                && (manifest_raw
                    .as_deref()
                    .is_some_and(|raw| outside_word(raw, &is_declared, false))
                    || (cwd_raw
                        .as_deref()
                        .is_some_and(|raw| outside_word(raw, &is_declared, false))
                        && manifest_raw
                            .as_deref()
                            .is_none_or(|raw| !raw.starts_with('/') && !raw.starts_with('$'))));
            for manifest in manifests {
                out.push(Call {
                    sub: m.g(1).to_string(),
                    packages: packages.clone(),
                    manifest,
                    whole,
                    cwd: cwd.clone(),
                    unresolved: bad.clone(),
                    features: features.clone(),
                    default,
                    outside,
                });
            }
        }
    }
    out
}

/// `_word_values`: the values a word of a cargo call can hold, sorted: each variable a `for` over
/// literal words binds (`looped`) or the text binds only to literal words ([`constant_words`])
/// put in at each of its words, as a selector's are, then the text's plain assignments
/// ([`expand`]). A variable bound any other way, or expanded with an operator (`${x:-d}`), stays
/// in the word.
fn word_values(
    raw: &str,
    assigned: &IndexMap<String, String>,
    looped: &IndexMap<String, Vec<String>>,
    constant: &IndexMap<String, Vec<String>>,
) -> Vec<String> {
    let mut values = vec![raw.to_string()];
    let names: BTreeSet<String> = var_re()
        .finditer(raw)
        .iter()
        .map(|v| v.g(1).to_string())
        .collect();
    for name in names {
        let words = looped
            .get(&name)
            .filter(|w| !w.is_empty())
            .or_else(|| constant.get(&name).filter(|w| !w.is_empty()));
        let Some(words) = words else {
            continue;
        };
        let used = Re::new(&format!(r"\$(?:{name}(?!\w)|\{{{name}\}})"), pyre::NONE);
        values = values
            .iter()
            .flat_map(|v| words.iter().map(|w| used.sub(v, |_| w.clone())))
            .collect();
    }
    values
        .iter()
        .map(|v| expand(v, assigned))
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect()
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

fn forwards_any_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"\$\{?[@*]")
}

/// `units`: a shell text's executed code cut into the code of each function it defines, a
/// function defined in its body left to that one, and the code outside them (name None); one unit
/// of the function it defines, or None, for a text the reader cannot split.
pub fn units(text: &str) -> Vec<(Option<String>, String)> {
    let body = executed(text);
    let Some(defs) = inner_defs(&body) else {
        return vec![(defined_name(text), body)];
    };
    let own = |lo: usize, hi: usize, of: Option<usize>| -> String {
        let mut out = String::new();
        let mut at = lo;
        for (k, (_, a, b)) in defs.iter().enumerate() {
            if Some(k) != of && lo <= *a && *b <= hi && *a >= at {
                out.push_str(&body[at..*a]);
                at = *b;
            }
        }
        out.push_str(&body[at..hi]);
        out
    };
    let mut out: Vec<(Option<String>, String)> = defs
        .iter()
        .enumerate()
        .map(|(k, (name, a, b))| (Some(name.clone()), own(*a, *b, Some(k))))
        .collect();
    out.push((None, own(0, body.len(), None)));
    out
}

/// One call of a function: the function whose code holds it (None outside any) and its words.
type Site = (Option<String>, Vec<String>);

/// `call_sites`: each call of function `name` in `texts`: the function whose code holds it and
/// the words after the name to the end of its command, quotes taken off. Every mention outside a
/// string is read as a call, a name handed to a command that runs it too; its own definition is
/// none. None where the words of one do not split.
pub fn call_sites(texts: &[&str], name: &str) -> Option<Vec<Site>> {
    let pattern = Re::new(
        &format!(r"(?<![\w:.-]){}(?![\w:.-])", pyre::escape(name)),
        pyre::NONE,
    );
    let mut sites = vec![];
    for text in texts {
        let body = executed(text);
        if pattern.search(&body).is_none() {
            continue;
        }
        let defs = inner_defs(&body);
        let mut at = 0;
        for line in body.split('\n') {
            for m in pattern.finditer(line) {
                let before = &line[..m.start()];
                let after = &line[m.end()..];
                if empty_parens_re().match_(after).is_some()
                    || function_word_before_re().search(before).is_some()
                    || before.matches('"').count() % 2 == 1
                {
                    continue;
                }
                let rest = call_rest_re().match_(after).map_or("", |c| c.whole());
                let words = shell_words(rest)?;
                let place = at + m.start();
                let holder = match &defs {
                    None => defined_name(text),
                    Some(defs) => defs
                        .iter()
                        .filter(|d| d.1 <= place && place < d.2)
                        .max_by_key(|d| d.1)
                        .map(|d| d.0.clone()),
                };
                sites.push((holder, words));
            }
            at += line.len() + 1;
        }
    }
    Some(sites)
}

/// `given_sites`: the words each call of function `name` gives it ([`call_sites`]), a call that
/// forwards the words of the function that holds it (`f "$@"`) read as each call of that
/// function; and whether a forward reaches a wrapper of cargo itself, whose calls are read where
/// they stand. None where a call's words are not read.
pub fn given_sites(
    texts: &[&str],
    name: &str,
    seen: &BTreeSet<String>,
) -> (Option<Vec<Vec<String>>>, bool) {
    let Some(sites) = call_sites(texts, name) else {
        return (None, false);
    };
    let mut out = vec![];
    let mut covered = false;
    for (holder, words) in sites {
        if !words.iter().any(|w| forwards_any_re().search(w).is_some()) {
            out.push(words);
            continue;
        }
        let forwards = words.len() == 1 && forwarded_re().fullmatch(&words[0]).is_some();
        let Some(holder) = holder.filter(|_| forwards) else {
            return (None, false);
        };
        if holder == "cargo" {
            covered = true;
            continue;
        }
        if holder == name || seen.contains(&holder) {
            continue;
        }
        let mut deeper = seen.clone();
        deeper.insert(name.to_string());
        let (more, also) = given_sites(texts, &holder, &deeper);
        let Some(more) = more else {
            return (None, false);
        };
        out.extend(more);
        covered = covered || also;
    }
    (Some(out), covered)
}

/// `given_texts`: a function's code as each call in `sites` runs it: each positional parameter a
/// call gives a literal word replaced by that word, and its forwarded words by the call's words.
/// The code as written where no call is known, or where it moves its parameters.
pub fn given_texts(text: &str, sites: &[Vec<String>]) -> Vec<String> {
    if sites.is_empty() || repositions_re().search(text).is_some() {
        return vec![text.to_string()];
    }
    let given: BTreeSet<String> = sites
        .iter()
        .map(|words| {
            let spelled_words = words
                .iter()
                .map(|w| {
                    if literal_re().fullmatch(w).is_some() {
                        w.clone()
                    } else {
                        format!("\"{}\"", w.replace('"', "\\\""))
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            let positional = positional_re().sub(text, |m| {
                let k: usize = m.get(1).or(m.get(2)).unwrap_or("0").parse().unwrap_or(0);
                match words.get(k.wrapping_sub(1)) {
                    Some(w) if literal_re().fullmatch(w).is_some() => w.clone(),
                    _ => m.whole().to_string(),
                }
            });
            forwarded_re().sub(&positional, |_| spelled_words.clone())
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
                default: false
            }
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
        let none = BTreeSet::new();
        let (sites, covered) = given_sites(
            &["b leaf \"$dir\" || return 1\nif ! b core; then x; fi", def],
            "b",
            &none,
        );
        // Red if a call's words are not read, or the definition's own header is read as a call.
        assert_eq!(sites, Some(vec![strs(&["leaf", "$dir"]), strs(&["core"])]));
        assert!(!covered);
        // Red if a literal word is not put in place of its parameter, or a computed one is.
        assert_eq!(
            given_texts(def, sites.as_deref().unwrap_or_default()),
            vec![
                "b() {\n    cargo build -p \"core\" --target-dir \"${2}\"\n}".to_string(),
                "b() {\n    cargo build -p \"leaf\" --target-dir \"${2}\"\n}".to_string(),
            ]
        );
        // Red if a name handed to a command that runs it is not read as a call.
        assert_eq!(
            given_sites(&["retry b leaf"], "b", &none),
            (Some(vec![strs(&["leaf"])]), false)
        );
        // Red if words that do not split are read.
        assert_eq!(given_sites(&["b \"leaf"], "b", &none), (None, false));
        // Red if a forward is not read as each call of the function that holds it.
        assert_eq!(
            given_sites(&["g() {\n    b \"$@\"\n}\ng core"], "b", &none),
            (Some(vec![strs(&["core"])]), false)
        );
        // Red if a forward into cargo's own wrapper is read as words no call gives.
        assert_eq!(
            given_sites(
                &["cargo() {\n    command cargo \"$@\"\n    b \"$@\"\n}"],
                "b",
                &none
            ),
            (Some(vec![]), true)
        );
        // Red if forwarded words are not put in place of the call's words.
        assert_eq!(
            given_texts(
                "w() {\n    (cd crates && cargo \"$@\")\n}",
                &[strs(&["test", "-p", "leaf"])]
            ),
            vec!["w() {\n    (cd crates && cargo test -p leaf)\n}".to_string()]
        );
        // Red if a definition that moves its parameters is read with its calls' words.
        let shifted = "b() {\n    shift\n    cargo build -p \"$1\"\n}";
        assert_eq!(
            given_texts(shifted, &[strs(&["leaf", "core"])]),
            vec![shifted.to_string()]
        );
    }

    #[test]
    fn calls_a_call_under_a_declared_outside_name_builds_outside_the_repository() {
        let text = format!(
            "{}cargo build --manifest-path \"$OTHER/Cargo.toml\"\n",
            crate::outside::tests::ORACLE
        );
        // Red if a call under a declared outside name is not read as building outside the
        // repository, or one under a name nobody declared is.
        let outside: Vec<bool> = cargo_calls(&text).iter().map(|c| c.outside).collect();
        assert_eq!(outside, vec![true, true, false]);
    }

    #[test]
    fn calls_a_for_over_a_literal_array_reads_each_elements_call() {
        let arrayed = cargo_calls(concat!(
            "run() {\n    local subsets=(\n        \"build -p a --features x,y\"\n",
            "        'clippy -p b --all-targets'\n    )\n",
            "    local s\n    for s in \"${subsets[@]}\"; do\n",
            "        if [[ \"$s\" == clippy* ]]; then\n",
            "            (cd crates && cargo $s --quiet -- -D warnings)\n        fi\n",
            "        echo \"cargo $s\"\n    done\n    cargo $s\n}\n",
        ));
        // Red if a for over an array the text binds once to literal elements does not read the
        // call its variable spells with each element, or reads one outside the loop or inside a
        // quoted string.
        // (subcommand, packages, directory, unresolved, features)
        type Seen = (
            String,
            Vec<String>,
            Option<String>,
            bool,
            Option<Vec<String>>,
        );
        let got: Vec<Seen> = arrayed
            .iter()
            .map(|c| {
                (
                    c.sub.clone(),
                    c.packages.clone(),
                    c.cwd.clone(),
                    !c.unresolved.is_empty(),
                    c.features.clone(),
                )
            })
            .collect();
        let s = |v: &[&str]| v.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert_eq!(
            got,
            vec![
                (
                    "build".to_string(),
                    s(&["a"]),
                    Some("crates".to_string()),
                    false,
                    Some(s(&["x", "y"]))
                ),
                (
                    "clippy".to_string(),
                    s(&["b"]),
                    Some("crates".to_string()),
                    false,
                    Some(vec![])
                ),
                ("?".to_string(), vec![], None, true, None),
            ]
        );
        // Red if an array bound again, or bound to a computed element, is read as its literal
        // elements.
        let rebound = cargo_calls(concat!(
            "local subsets=(\"build -p a\")\nsubsets+=(\"build -p $x\")\n",
            "for s in \"${subsets[@]}\"; do\n    cargo $s\ndone\n",
            "local held=(\"build -p a $more\")\nfor h in \"${held[@]}\"; do\n    cargo $h\ndone\n",
        ));
        assert!(
            rebound.len() == 2 && rebound.iter().all(|c| !c.unresolved.is_empty()),
            "{rebound:?}"
        );
    }

    #[test]
    fn a_computed_cargo_word_is_read_not_left_out() {
        // Red if a computed toolchain word hides the call it precedes.
        let fmt = cargo_calls("(cd \"$d\" && cargo \"+${chan}\" fmt -- --check)\n");
        assert_eq!(
            fmt.iter().map(|c| c.sub.as_str()).collect::<Vec<_>>(),
            ["fmt"]
        );
        // Red if a computed subcommand is left out instead of read as unresolved.
        let computed = cargo_calls("(cd crates && cargo \"$sub\" -p core)\n");
        assert_eq!(computed.len(), 1);
        assert_eq!(computed[0].sub, "?");
        assert!(computed[0]
            .unresolved
            .contains("subcommand a word computes"));
        // Red if a forward of a function's words is not told apart from another computed word.
        let forward = cargo_calls("    command cargo \"$@\"\n");
        assert!(forward[0].unresolved.starts_with(FORWARDS_WHY));
        // Red if a computed subcommand inside a string is read as a call.
        assert!(cargo_calls("echo \"cargo $sub\"\n").is_empty());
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

    /// Turned red by a reader that leaves a manifest path a `for` over literal words or a
    /// constant decides computed, or reads one any other variable decides as a path.
    #[test]
    fn calls_read_a_manifest_path_a_loop_decides_once_for_each_word() {
        let calls = cargo_calls(concat!(
            "for image in app admin; do\n    env \"${vals[@]}\" car",
            "go clippy --quiet \\\n        --manifest-path \"deploy/$image/rust/Cargo.toml\" -- -D warnings\ndone\n",
            "K=tool\ncar",
            "go build --manifest-path \"${K}/Cargo.toml\"\n",
            "for m in $list; do car",
            "go build --manifest-path \"deploy/$m/Cargo.toml\"; done\ncar",
            "go build --manifest-path \"deploy/${image:-x}/Cargo.toml\"\n",
        ));
        let got: Vec<(&str, Option<&str>, bool)> = calls
            .iter()
            .map(|c| {
                (
                    c.sub.as_str(),
                    c.manifest.as_deref(),
                    !c.unresolved.is_empty(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ("clippy", Some("deploy/admin/rust/Cargo.toml"), false),
                ("clippy", Some("deploy/app/rust/Cargo.toml"), false),
                ("build", Some("tool/Cargo.toml"), false),
                ("build", Some("deploy/$m/Cargo.toml"), false),
                ("build", Some("deploy/${image:-x}/Cargo.toml"), false),
            ]
        );
    }
}
