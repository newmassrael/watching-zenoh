// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A shell text's declaration that variables of it name places outside the repository
//! (`lane_digest`'s `outside_names`), and the reading of a word that holds one of them.

use crate::pyrefs::quoted;
use std::collections::BTreeSet;
use std::sync::OnceLock;
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::shell::executed;

fn re(cell: &'static OnceLock<Re>, pattern: &str, flags: pyre::Flags) -> &'static Re {
    cell.get_or_init(|| Re::new(pattern, flags))
}

/// `_BIND_AT`: where a shell word that binds a variable starts.
const BIND_AT: &str =
    r"(?:^|(?<=[\s;&|(!]))(?:(?:local|export|readonly|declare|typeset)(?:[ \t]+-\w+)*[ \t]+)?";

fn outside_decl_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"^[ \t]*#[ \t]*lane-digest:[ \t]*outside\b(.*)$",
        pyre::M,
    )
}

fn outside_form_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"[ \t]+((?:[A-Za-z_]\w*[ \t]+)*[A-Za-z_]\w*)[ \t]+--[ \t]+(\S.*)",
        pyre::NONE,
    )
}

fn binds_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    static PATTERN: OnceLock<String> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| format!(r"{BIND_AT}([A-Za-z_]\w*)(?:\[[^\]\n]*\])?\+?="));
    re(&RE, pattern, pyre::M)
}

fn for_binds_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"\bfor[ \t]+([A-Za-z_]\w*)[ \t]+in\b", pyre::NONE)
}

fn declares_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"\b(?:read|mapfile|readarray|local|declare|typeset|export|readonly|unset)\b([^\n;|&]*)",
        pyre::NONE,
    )
}

fn printf_v_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"\bprintf[ \t]+-v[ \t]+([A-Za-z_]\w*)", pyre::NONE)
}

fn name_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"[A-Za-z_]\w*", pyre::NONE)
}

fn declared_word_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"([A-Za-z_]\w*)(?:\[[^\]]*\])?(?:\+?=|$)", pyre::NONE)
}

fn all_of_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"^\[[@*]\]", pyre::NONE)
}

fn operator_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r":?[-+=]", pyre::NONE)
}

fn cd_pwd_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"\s*cd[ \t]+(.+?)[ \t]*(?:&&|;)[ \t]*pwd(?:[ \t]+-[PL])?\s*",
        pyre::NONE,
    )
}

fn dirname_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"\s*dirname[ \t]+(.+?)\s*", pyre::NONE)
}

fn for_stop_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r";|\bdo\b|\n", pyre::NONE)
}

/// `_group_end`: the index of the parenthesis or brace that closes the one at `s[i]`.
pub(crate) fn group_end(s: &[u8], mut i: usize) -> Option<usize> {
    let opening = s[i];
    let closing = if opening == b'(' { b')' } else { b'}' };
    let mut depth = 0usize;
    while i < s.len() {
        let c = s[i];
        if c == b'\\' {
            i += 2;
            continue;
        }
        if c == b'\'' && opening == b'(' {
            i = find(s, b'\'', i + 1)? + 1;
            continue;
        }
        if c == b'"' {
            i = quote_end(s, i + 1)? + 1;
            continue;
        }
        if c == b'$' && i + 1 < s.len() && (s[i + 1] == b'(' || s[i + 1] == b'{') {
            i = group_end(s, i + 1)? + 1;
            continue;
        }
        if c == opening {
            depth += 1;
        } else if c == closing {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn find(s: &[u8], byte: u8, from: usize) -> Option<usize> {
    s.get(from..)?
        .iter()
        .position(|&c| c == byte)
        .map(|k| from + k)
}

/// `_quote_end`: the index of the double quote that closes a string whose text starts at `s[i]`.
fn quote_end(s: &[u8], mut i: usize) -> Option<usize> {
    while i < s.len() {
        let c = s[i];
        if c == b'\\' {
            i += 2;
            continue;
        }
        if c == b'"' {
            return Some(i);
        }
        if c == b'$' && i + 1 < s.len() && (s[i + 1] == b'(' || s[i + 1] == b'{') {
            i = group_end(s, i + 1)? + 1;
            continue;
        }
        i += 1;
    }
    None
}

/// `_word_end`: where the shell word that starts at `s[i]` ends.
fn word_end(s: &[u8], mut i: usize, stops: &[u8]) -> Option<usize> {
    while i < s.len() {
        let c = s[i];
        if stops.contains(&c) {
            return Some(i);
        }
        let end = match c {
            b'\\' => {
                i += 2;
                continue;
            }
            b'\'' => find(s, b'\'', i + 1),
            b'"' => quote_end(s, i + 1),
            b'$' if i + 1 < s.len() && (s[i + 1] == b'(' || s[i + 1] == b'{') => {
                group_end(s, i + 1)
            }
            b'\x60' => find(s, b'\x60', i + 1),
            _ => {
                i += 1;
                continue;
            }
        };
        i = end? + 1;
    }
    Some(s.len())
}

/// `_raw_words`: the words of a shell text with their quotes and expansions as written.
fn raw_words(text: &str) -> Option<Vec<String>> {
    let s = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if matches!(s[i], b' ' | b'\t' | b'\n') {
            i += 1;
            continue;
        }
        let end = word_end(s, i, b" \t\n")?.min(s.len());
        out.push(text[i..end].to_string());
        i = end;
    }
    Some(out)
}

/// `_word_items`: what a shell word joins.
#[derive(Debug, PartialEq)]
enum Item {
    Lit(String),
    Var(String, String),
    Cmd(String),
    Bad,
}

fn word_items(word: &str) -> Vec<Item> {
    let s = word.as_bytes();
    let mut items = Vec::new();
    let mut in_quotes = false;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == b'"' {
            in_quotes = !in_quotes;
            i += 1;
        } else if c == b'\'' && !in_quotes {
            let end = find(s, b'\'', i + 1).unwrap_or(s.len());
            items.push(Item::Lit(word[i + 1..end].to_string()));
            i = end + 1;
        } else if c == b'\\' {
            let next = word[i + 1..].chars().next();
            items.push(Item::Lit(next.map(String::from).unwrap_or_default()));
            i += 1 + next.map_or(1, char::len_utf8);
        } else if c == b'$' && word[i..].starts_with("$(") {
            let Some(end) = group_end(s, i + 1) else {
                items.push(Item::Bad);
                return items;
            };
            items.push(Item::Cmd(word[i + 2..end].to_string()));
            i = end + 1;
        } else if c == b'$' && word[i..].starts_with("${") {
            let end = group_end(s, i + 1);
            let name = end.and_then(|end| name_re().match_(&word[i + 2..end]).map(|m| m.end()));
            let (Some(end), Some(len)) = (end, name) else {
                items.push(Item::Bad);
                return items;
            };
            items.push(Item::Var(
                word[i + 2..i + 2 + len].to_string(),
                word[i + 2 + len..end].to_string(),
            ));
            i = end + 1;
        } else if c == b'$' {
            match name_re().match_(&word[i + 1..]) {
                Some(m) => {
                    items.push(Item::Var(m.whole().to_string(), String::new()));
                    i += 1 + m.end();
                }
                None => {
                    items.push(Item::Bad);
                    i += 2;
                }
            }
        } else if c == b'\x60' {
            items.push(Item::Bad);
            return items;
        } else {
            let ch = word[i..].chars().next().unwrap_or_default();
            items.push(Item::Lit(ch.to_string()));
            i += ch.len_utf8();
        }
    }
    items
}

/// `_outside_item`: whether an expansion of a word names a place outside the repository.
fn outside_item(item: &Item, outside: &dyn Fn(&str) -> bool) -> bool {
    match item {
        Item::Var(name, rest) => {
            let rest = all_of_re().sub_str(rest, "");
            if !outside(name) {
                return false;
            }
            rest.is_empty()
                || operator_re()
                    .match_(&rest)
                    .is_some_and(|op| outside_word(&rest[op.end()..], outside, true))
        }
        Item::Cmd(command) => cd_pwd_re()
            .fullmatch(command)
            .or_else(|| dirname_re().fullmatch(command))
            .is_some_and(|m| outside_word(m.g(1), outside, false)),
        _ => false,
    }
}

/// `_outside_word`: whether a shell word names a place outside the repository: it starts with an
/// expansion that does, and joins only text and such expansions to it.
pub fn outside_word(word: &str, outside: &dyn Fn(&str) -> bool, empty: bool) -> bool {
    let items: Vec<Item> = word_items(word)
        .into_iter()
        .filter(|it| *it != Item::Lit(String::new()))
        .collect();
    let Some(first) = items.first() else {
        return empty;
    };
    !matches!(first, Item::Lit(_))
        && items
            .iter()
            .all(|it| matches!(it, Item::Lit(_)) || outside_item(it, outside))
}

/// `_bindings`: the words each binding of `name` in an executed shell text gives it; None for one
/// whose value is input or left open.
pub(crate) fn bindings(body: &str, name: &str) -> Vec<Option<Vec<String>>> {
    let mut out = Vec::new();
    let escaped = pyre::escape(name);
    let mask = quoted(body);
    let s = body.as_bytes();
    let assigns = Re::new(
        &format!(r"{BIND_AT}{escaped}(?:\[[^\]\n]*\])?\+?="),
        pyre::M,
    );
    for m in assigns.finditer(body) {
        if mask[m.start()] {
            continue;
        }
        let i = m.end();
        if body[i..].starts_with('(') {
            out.push(group_end(s, i).and_then(|end| raw_words(&body[i + 1..end])));
        } else {
            out.push(word_end(s, i, b" \t\n;&|)").map(|end| vec![body[i..end].to_string()]));
        }
    }
    let loops = Re::new(&format!(r"\bfor[ \t]+{escaped}[ \t]+in\b"), pyre::NONE);
    for m in loops.finditer(body) {
        if mask[m.start()] {
            continue;
        }
        let stop = for_stop_re()
            .search_in(body, m.end(), body.len())
            .map_or(body.len(), |s| s.start());
        out.push(raw_words(&body[m.end()..stop]));
    }
    let input = Re::new(
        &format!(
            r"\b(?:read|mapfile|readarray)\b[^\n;|&]*(?<![\w$]){escaped}\b|\bprintf[ \t]+-v[ \t]+{escaped}\b"
        ),
        pyre::NONE,
    );
    if input.search(body).is_some() {
        out.push(None);
    }
    out
}

/// `_bound`: every variable an executed shell text binds where the reader sees it, a superset.
fn bound(body: &str) -> BTreeSet<String> {
    let mask = quoted(body);
    let mut names = BTreeSet::new();
    for pattern in [binds_re(), for_binds_re(), printf_v_re()] {
        for m in pattern.finditer(body) {
            if let Some((start, _)) = m.span(1) {
                if !mask[start] {
                    names.insert(m.g(1).to_string());
                }
            }
        }
    }
    for m in declares_re().finditer(body) {
        if mask[m.start()] {
            continue;
        }
        for word in raw_words(m.g(1)).unwrap_or_default() {
            if let Some(b) = declared_word_re().match_(&word) {
                names.insert(b.g(1).to_string());
            }
        }
    }
    names
}

/// `outside_names`: (the variables a shell text declares to name places outside the repository,
/// what of its declarations does not hold).
pub fn outside_names(text: &str) -> (BTreeSet<String>, Vec<String>) {
    let mut declared: BTreeSet<String> = BTreeSet::new();
    let mut bad: Vec<String> = Vec::new();
    for m in outside_decl_re().finditer(text) {
        match outside_form_re().fullmatch(m.g(1)) {
            None => bad.push(format!(
                "{} is not \x60# lane-digest: outside NAME... -- why\x60",
                py::py_repr_str(m.whole().trim())
            )),
            Some(form) => declared.extend(py::split_ws(form.g(1)).into_iter().map(String::from)),
        }
    }
    if declared.is_empty() {
        return (declared, bad);
    }
    let body = executed(text);
    let seen = bound(&body);
    let outside = |name: &str| declared.contains(name) || !seen.contains(name);
    for name in &declared {
        for words in bindings(&body, name) {
            let Some(words) = words else {
                bad.push(format!("{name} is bound to input or to a value left open"));
                continue;
            };
            bad.extend(
                words
                    .iter()
                    .filter(|word| !outside_word(word, &outside, true))
                    .map(|word| {
                        format!(
                            "{name} is bound to {word}, which is no expansion of the environment or of a declared name"
                        )
                    }),
            );
        }
    }
    (declared, bad)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A script that builds an upstream checkout it declares outside the repository, in the forms
    /// an oracle's build script binds its directory.
    pub const ORACLE: &str = concat!(
        "#!/usr/bin/env bash\n",
        "# lane-digest: outside ZH tree candidates c -- the oracle is a checkout of the upstream tag\n",
        "ROOT=\"$(cd \"$(dirname \"$0\")/..\" && pwd)\"\n",
        "eval \"$(python3 \"$ROOT/scripts/lib/store.py\" paths)\"\n",
        "ZH=\"\"\n",
        "if [[ -n \"${ZENOHD_SRC:-}\" ]]; then\n    ZH=\"$(cd \"$ZENOHD_SRC\" && pwd)\"\nelse\n",
        "    candidates=()\n    [[ -f \"$STORE_SRC/.key\" ]] && candidates+=(\"$STORE_SRC\")\n",
        "    for c in \"$HOME\"/.cargo/git/checkouts/zenoh-*/*/zenohd/Cargo.toml; do\n",
        "        [[ -f \"$c\" ]] && candidates+=(\"$(cd \"$(dirname \"$c\")/..\" && pwd)\")\n    done\n",
        "    for tree in ${candidates[@]+\"${candidates[@]}\"}; do\n        ZH=\"$tree\"\n    done\n",
        "    [[ -n \"$ZH\" ]] || ZH=\"$STORE_SRC\"\nfi\n",
        "cargo build -p zenohd --release --manifest-path \"$ZH/Cargo.toml\"\n",
        "(cd \"$ZH\" && cargo build -p zenoh-plugin-rest)\n",
    );

    #[test]
    fn outside_a_declaration_holds_only_where_no_value_of_the_tree_reaches_its_names() {
        let names = |v: &[&str]| {
            v.iter()
                .map(|s| s.to_string())
                .collect::<BTreeSet<String>>()
        };
        // Red if a declaration that holds is read as violated.
        assert_eq!(
            outside_names(ORACLE),
            (names(&["ZH", "tree", "candidates", "c"]), vec![])
        );
        // Red if a binding of a declared name to the tree's own value (a variable the text binds
        // to the root, a path, input, a default, another command's output) or a declaration
        // without its why holds.
        for (how, line) in [
            ("tree", "ZH=\"$ROOT/vendor/zenoh\"\n"),
            ("literal", "ZH=crates/zenoh\n"),
            ("input", "read -r ZH\n"),
            ("default", "ZH=\"${ZENOHD_SRC:-crates}\"\n"),
            ("command", "ZH=\"$(git rev-parse --show-toplevel)\"\n"),
            ("form", "# lane-digest: outside ZH\n"),
        ] {
            let text = ORACLE.replace(
                "cargo build -p zenohd",
                &format!("{line}cargo build -p zenohd"),
            );
            let (_, bad) = outside_names(&text);
            assert_eq!(bad.len(), 1, "{how}: {bad:?}");
            if how == "tree" {
                assert!(bad[0].starts_with("ZH is bound to"), "{bad:?}");
            }
        }
        // Red if a binding spelled inside a quoted string (a message that says one) is read as
        // one.
        let said = ORACLE.replace(
            "cargo build -p zenohd",
            "echo \"said: ZENOHD_SRC=$ZH ZH=crates\"\ncargo build -p zenohd",
        );
        assert_eq!(outside_names(&said).1, Vec::<String>::new());
    }
}
