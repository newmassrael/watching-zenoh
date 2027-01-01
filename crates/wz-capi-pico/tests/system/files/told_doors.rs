// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! That no function of the library answers a code past the thread's record of its last call that
//! failed (`call-cause`), read off the crate's own sources: one that did would leave the failure
//! before it to be read as its own, which no test of the functions a test calls can find.
//!
//! A code is TOLD where it is the answer of `guarded`, the boundary that writes the record, or of
//! another function whose every answer is told. Two rules hold every function that is not a
//! test's:
//!
//! * an exported function (`#[no_mangle]`) that answers a code answers only told ones and `Z_OK`,
//!   but for [`UNTOLD`] and [`PASSED_ON`];
//! * a function that tells is called as the whole answer of its caller, or inside
//!   `crate::ffi::step` or `crate::ffi::aside`, which take its failure off the record: any other
//!   call of it counts a failure its caller does not answer, or one failure twice.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::Path;

/// The one exported function whose refusal is not written: it reads the record.
const UNTOLD: &str = "zext_call_get_cause";

/// The exported functions that are the boundary of doors built apart from this library: what one
/// answers outside `guarded` is a failure its caller tells, or takes off the record.
const PASSED_ON: [&str; 2] = ["zext_interface_call", "zext_interface_short_storage"];

/// The boundary that writes the record.
const TELLS: [&str; 2] = ["guarded", "answered"];

/// The boundaries a told call is made inside for another call.
const WITHIN: [&str; 2] = ["step", "aside"];

/// A word or a mark of the source, with the line it is on.
#[derive(Clone, Debug)]
struct Token {
    text: String,
    line: usize,
}

/// What an attribute the readings need is kept as in place of its own tokens.
const EXPORTED: &str = "#export";
const BY_BUILD: &str = "#cfg";
const OF_TESTS: &str = "#test";

/// Whether `c` is part of a word, a macro's `$name` one word with its mark.
fn in_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The tokens of `source`, comments let go of, each literal one mark, and each attribute the
/// readings do not need let go of.
fn tokens(source: &str) -> Vec<Token> {
    let text: Vec<char> = source.chars().collect();
    let at = |i: usize| text.get(i).copied().unwrap_or('\0');
    let mut out: Vec<Token> = Vec::new();
    let (mut i, mut line) = (0, 1);
    while i < text.len() {
        let (from, on) = (i, line);
        let c = at(i);
        let mut word = None;
        if c.is_whitespace() {
            i += 1;
        } else if c == '/' && at(i + 1) == '/' {
            while i < text.len() && at(i) != '\n' {
                i += 1;
            }
        } else if c == '/' && at(i + 1) == '*' {
            i += 2;
            while i < text.len() && !(at(i) == '*' && at(i + 1) == '/') {
                i += 1;
            }
            i += 2;
        } else if let Some(hashes) = raw_literal(&text, i) {
            i += 2 + hashes;
            while i < text.len() && !(at(i) == '"' && (1..=hashes).all(|more| at(i + more) == '#'))
            {
                i += 1;
            }
            i += 1 + hashes;
            word = Some("\"\"".to_owned());
        } else if in_word(c) {
            while in_word(at(i)) {
                i += 1;
            }
            word = Some(text[from..i].iter().collect());
        } else if c == '"' {
            i += 1;
            while i < text.len() && at(i) != '"' {
                i += if at(i) == '\\' { 2 } else { 1 };
            }
            i += 1;
            word = Some("\"\"".to_owned());
        } else if c == '\'' && (at(i + 1) == '\\' || at(i + 2) == '\'') {
            i += if at(i + 1) == '\\' { 3 } else { 2 };
            while i < text.len() && at(i) != '\'' {
                i += 1;
            }
            i += 1;
            word = Some("''".to_owned());
        } else {
            let two: String = [c, at(i + 1)].iter().collect();
            let mark = if ["::", "->", "=>", "&&", "||", "=="].contains(&two.as_str()) {
                two
            } else {
                c.to_string()
            };
            i += mark.chars().count();
            word = Some(mark);
        }
        line += text[from..i.min(text.len())]
            .iter()
            .filter(|&&c| c == '\n')
            .count();
        out.extend(word.map(|text| Token { text, line: on }));
    }
    read_attributes(&out)
}

/// The hashes of the raw string that begins at `i`, if one does.
fn raw_literal(text: &[char], i: usize) -> Option<usize> {
    if text.get(i) != Some(&'r') || (i > 0 && text.get(i - 1).is_some_and(|c| in_word(*c))) {
        return None;
    }
    let hashes = text[i + 1..].iter().take_while(|c| **c == '#').count();
    (text.get(i + 1 + hashes) == Some(&'"')).then_some(hashes)
}

/// The end of the group that opens at `open`: the mark that closes it.
fn closing(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match token.text.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

fn is(tokens: &[Token], at: usize, text: &str) -> bool {
    tokens.get(at).is_some_and(|token| token.text == text)
}

/// `tokens` with each attribute read: the export of a function, a condition of the build, one that
/// holds in the tests' build alone, and none for any other.
fn read_attributes(tokens: &[Token]) -> Vec<Token> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        let open = if token.text != "#" {
            None
        } else if is(tokens, at + 1, "[") {
            Some(at + 1)
        } else if is(tokens, at + 1, "!") && is(tokens, at + 2, "[") {
            Some(at + 2)
        } else {
            None
        };
        let Some(open) = open else {
            out.push(token.clone());
            at += 1;
            continue;
        };
        let end = closing(tokens, open);
        let inside = &tokens[open + 1..end.min(tokens.len())];
        let kept = if is(inside, 0, "no_mangle") {
            Some(EXPORTED)
        } else if is(inside, 0, "test") || (is(inside, 0, "cfg") && of_tests(inside)) {
            Some(OF_TESTS)
        } else if is(inside, 0, "cfg") {
            Some(BY_BUILD)
        } else {
            None
        };
        out.extend(kept.map(|kept| Token {
            text: kept.to_owned(),
            line: token.line,
        }));
        at = end + 1;
    }
    out
}

/// Whether `cfg`, the tokens of a condition, holds in the tests' build alone: `test` itself, or a
/// term of its `all`.
fn of_tests(cfg: &[Token]) -> bool {
    if is(cfg, 2, "test") {
        return true;
    }
    if !is(cfg, 2, "all") {
        return false;
    }
    let mut depth = 0usize;
    for token in &cfg[4..] {
        match token.text.as_str() {
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            "test" if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// Where the item that begins at `from` ends: its `;`, or the `}` of its body.
fn item_end(tokens: &[Token], from: usize) -> usize {
    let mut at = from;
    while let Some(token) = tokens.get(at) {
        match token.text.as_str() {
            ";" => return at,
            "{" => return closing(tokens, at),
            "(" | "[" => at = closing(tokens, at) + 1,
            _ => at += 1,
        }
    }
    tokens.len()
}

/// Where what the tests' attribute at `at` holds ends, and whether its last token is part of it: an
/// item's end, or for a field, a variant, a match's arm or a statement its `,` or `;`, a block's
/// `}`, or the mark that closes what it lies in, which is not its own.
fn tested_end(tokens: &[Token], at: usize) -> (usize, bool) {
    const ITEMS: [&str; 13] = [
        "fn",
        "mod",
        "use",
        "impl",
        "unsafe",
        "const",
        "static",
        "struct",
        "enum",
        "trait",
        "type",
        "extern",
        "macro_rules",
    ];
    let mut from = at + 1;
    while let Some(token) = tokens.get(from) {
        match token.text.as_str() {
            "pub" | BY_BUILD | OF_TESTS => from += 1,
            "(" if is(tokens, from - 1, "pub") => from = closing(tokens, from) + 1,
            _ => break,
        }
    }
    if tokens
        .get(from)
        .is_some_and(|token| ITEMS.contains(&token.text.as_str()))
    {
        return (item_end(tokens, from), true);
    }
    while let Some(token) = tokens.get(from) {
        match token.text.as_str() {
            ";" | "," => return (from, true),
            ")" | "]" | "}" => return (from, false),
            open @ ("(" | "[" | "{") => {
                from = closing(tokens, from);
                let goes_on = tokens.get(from + 1).is_some_and(|next| {
                    ["else", ".", "?", ";", ",", "as"].contains(&next.text.as_str())
                });
                if open == "{" && !goes_on {
                    return (from, true);
                }
                from += 1;
            }
            _ => from += 1,
        }
    }
    (tokens.len(), false)
}

/// `tokens` without the items of the tests' build, and the modules among them that lie in files of
/// their own.
fn without_tests(tokens: &[Token]) -> (Vec<Token>, BTreeSet<String>) {
    let (mut out, mut modules) = (Vec::new(), BTreeSet::new());
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        if token.text != OF_TESTS {
            out.push(token.clone());
            at += 1;
            continue;
        }
        let (end, own) = tested_end(tokens, at);
        let item = &tokens[at..end.min(tokens.len())];
        if let [.., word, name] = item {
            if word.text == "mod" && is(tokens, end, ";") {
                modules.insert(name.text.clone());
            }
        }
        at = end + usize::from(own);
    }
    (out, modules)
}

/// A function of a file.
struct Function {
    name: String,
    line: usize,
    exported: bool,
    answers_code: bool,
    /// The modules of the file it lies in, and [`METHOD`] where a block of a type's holds it.
    lies: Vec<String>,
    /// The tokens of its body.
    body: Range<usize>,
}

/// What a function of an `impl` or a trait lies in.
const METHOD: &str = "impl";

/// The blocks of modules and of types' functions in `tokens`, each by what a function in it lies in.
fn blocks(tokens: &[Token]) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let name = match token.text.as_str() {
            "mod" => match tokens.get(at + 1) {
                Some(name) if is(tokens, at + 2, "{") => name.text.clone(),
                _ => continue,
            },
            // One in a signature opens no block of its own.
            "impl" | "trait"
                if at == 0
                    || ["}", ";", "{", "unsafe", "pub", ")", BY_BUILD]
                        .contains(&tokens[at - 1].text.as_str()) =>
            {
                METHOD.to_owned()
            }
            _ => continue,
        };
        let end = item_end(tokens, at);
        if let Some(open) = (at..end).find(|open| is(tokens, *open, "{")) {
            out.push((name, open..end));
        }
    }
    out
}

/// The functions of a file, those of its macros among them.
fn functions(tokens: &[Token]) -> Vec<Function> {
    let blocks = blocks(tokens);
    let mut out = Vec::new();
    for at in 0..tokens.len() {
        let Some(name) = tokens.get(at + 1).filter(|_| is(tokens, at, "fn")) else {
            continue;
        };
        if !name.text.starts_with(in_word) {
            continue;
        }
        let mut open = at + 2;
        if is(tokens, open, "<") {
            let mut depth = 0usize;
            while let Some(token) = tokens.get(open) {
                match token.text.as_str() {
                    "<" => depth += 1,
                    ">" => depth = depth.saturating_sub(1),
                    _ => {}
                }
                open += 1;
                if depth == 0 {
                    break;
                }
            }
        }
        if !is(tokens, open, "(") {
            continue;
        }
        let answer = closing(tokens, open) + 1;
        let mut body = answer;
        while tokens
            .get(body)
            .is_some_and(|token| token.text != "{" && token.text != ";")
        {
            body += 1;
        }
        if !is(tokens, body, "{") {
            continue;
        }
        let answered: Vec<&str> = tokens[answer..body]
            .iter()
            .map(|token| token.text.as_str())
            .take_while(|text| *text != "where")
            .collect();
        // A path to the code's type, and nothing around it.
        let answers_code = matches!(answered.first(), Some(&"->"))
            && matches!(answered.last(), Some(&("ZResult" | "$ret" | "i8")))
            && answered
                .iter()
                .skip(1)
                .step_by(2)
                .all(|text| text.starts_with(in_word))
            && answered.iter().skip(2).step_by(2).all(|text| *text == "::");
        let exported = tokens[..at]
            .iter()
            .rev()
            .take_while(|token| !["{", "}", ";"].contains(&token.text.as_str()))
            .any(|token| token.text == EXPORTED);
        out.push(Function {
            name: name.text.clone(),
            line: name.line,
            exported,
            answers_code,
            lies: blocks
                .iter()
                .filter(|(_, block)| block.contains(&at))
                .map(|(name, _)| name.clone())
                .collect(),
            body: body + 1..closing(tokens, body),
        });
    }
    out
}

/// What a function answers at one of its ends.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Exit {
    /// The answer of a function it calls, named at this token.
    Call(usize, String),
    /// A value.
    Value(String),
}

/// The statements of a block, the last its value.
fn statements(tokens: &[Token], block: Range<usize>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let (mut from, mut at) = (block.start, block.start);
    while at < block.end {
        let mut ends = is(tokens, at, ";");
        if ["(", "[", "{"].contains(&tokens[at].text.as_str()) {
            let brace = is(tokens, at, "{");
            at = closing(tokens, at);
            let goes_on = tokens.get(at + 1).is_some_and(|next| {
                ["else", ".", "?", ";", "as", ",", "&&", "||", "=="].contains(&next.text.as_str())
            });
            ends = brace && !(goes_on && at + 1 < block.end);
        }
        at += 1;
        if ends {
            out.push(from..at);
            from = at;
        }
    }
    if from < block.end {
        out.push(from..block.end);
    }
    out
}

/// What the statement or the value `part` answers.
fn exits_of(tokens: &[Token], part: Range<usize>) -> Vec<Exit> {
    let Range { mut start, mut end } = part;
    while start < end && (is(tokens, start, BY_BUILD) || is(tokens, start, "return")) {
        start += 1;
    }
    while start < end && is(tokens, end - 1, ";") {
        end -= 1;
    }
    let block = start + usize::from(is(tokens, start, "unsafe"));
    if block < end && is(tokens, block, "{") && closing(tokens, block) == end - 1 {
        return exits(tokens, block + 1..end - 1);
    }
    if let Some(arms) = arms_of(tokens, start..end) {
        return arms
            .into_iter()
            .flat_map(|arm| exits_of(tokens, arm))
            .collect();
    }
    // A path, and its call where the call is all there is.
    let mut name = start;
    while name + 2 < end && is(tokens, name + 1, "::") && !is(tokens, name + 2, "<") {
        name += 2;
    }
    let mut open = name + 1;
    if is(tokens, open, "::") {
        while open < end && !is(tokens, open, "(") {
            open += 1;
        }
    }
    if open < end && is(tokens, open, "(") && closing(tokens, open) == end - 1 {
        return vec![Exit::Call(name, tokens[name].text.clone())];
    }
    if name + 1 == end {
        return vec![Exit::Value(tokens[name].text.clone())];
    }
    let text: Vec<&str> = tokens[start..end]
        .iter()
        .take(12)
        .map(|token| token.text.as_str())
        .collect();
    vec![Exit::Value(text.join(" "))]
}

/// The value of each arm of the `match` that is all of `part`, `None` where it is no `match`.
fn arms_of(tokens: &[Token], part: Range<usize>) -> Option<Vec<Range<usize>>> {
    if !is(tokens, part.start, "match") {
        return None;
    }
    // The first of `marks` from `at` on that lies in no group, or `end`.
    let find = |mut at: usize, end: usize, marks: &[&str]| {
        while at < end && !marks.contains(&tokens[at].text.as_str()) {
            at = if ["(", "[", "{"].contains(&tokens[at].text.as_str()) {
                closing(tokens, at) + 1
            } else {
                at + 1
            };
        }
        at.min(end)
    };
    let open = find(part.start + 1, part.end, &["{"]);
    let close = closing(tokens, open);
    if close + 1 != part.end {
        return None;
    }
    let mut arms = Vec::new();
    let mut at = find(open + 1, close, &["=>"]);
    while at < close {
        let from = at + 1;
        let to = if is(tokens, from, "{") {
            closing(tokens, from) + 1
        } else {
            find(from, close, &[","])
        };
        arms.push(from..to);
        at = find(to, close, &["=>"]);
    }
    Some(arms)
}

/// What the block `body` answers: its value, one for each build it is written for, and each answer
/// before it.
fn exits(tokens: &[Token], body: Range<usize>) -> Vec<Exit> {
    let parts = statements(tokens, body.clone());
    let Some(mut value) = parts.len().checked_sub(1) else {
        return vec![Exit::Value("nothing".to_owned())];
    };
    let of_a_build = |part: &Range<usize>| {
        is(tokens, part.start, BY_BUILD)
            && (is(tokens, part.start + 1, "{")
                || is(tokens, part.start + 1, "return")
                || (is(tokens, part.start + 1, "unsafe") && is(tokens, part.start + 2, "{")))
    };
    let mut out = exits_of(tokens, parts[value].clone());
    if is(tokens, parts[value].start, BY_BUILD) {
        while value > 0 && of_a_build(&parts[value - 1]) {
            value -= 1;
            out.extend(exits_of(tokens, parts[value].clone()));
        }
    }
    let mut at = body.start;
    let before = parts[value].start;
    while at < before {
        if let Some(after) = past_a_closure(tokens, at) {
            at = after;
            continue;
        }
        if is(tokens, at, "return") {
            let mut end = at + 1;
            while end < before && ![";", ",", "}"].contains(&tokens[end].text.as_str()) {
                end = if ["(", "[", "{"].contains(&tokens[end].text.as_str()) {
                    closing(tokens, end) + 1
                } else {
                    end + 1
                };
            }
            out.extend(exits_of(tokens, at..end));
            at = end;
            continue;
        }
        if is(tokens, at, "?") {
            out.push(Exit::Value("?".to_owned()));
        }
        at += 1;
    }
    out
}

/// Past the closure with a block of its own that begins at `at`, whose answers are not the
/// function's.
fn past_a_closure(tokens: &[Token], at: usize) -> Option<usize> {
    let begins = at.checked_sub(1).is_some_and(|before| {
        ["=", "(", ",", "move", "{", ";"].contains(&tokens[before].text.as_str())
    });
    let mut end = if begins && is(tokens, at, "||") {
        at + 1
    } else if begins && is(tokens, at, "|") {
        let mut end = at + 1;
        while end < tokens.len() && !is(tokens, end, "|") {
            end += 1;
        }
        end + 1
    } else {
        return None;
    };
    if is(tokens, end, "->") {
        while end < tokens.len() && !is(tokens, end, "{") {
            end += 1;
        }
    }
    is(tokens, end, "{").then(|| closing(tokens, end) + 1)
}

/// A file of the crate, its tests let go of.
struct Source {
    /// Its path under `src`, with `/` between its parts and no `.rs`.
    path: String,
    tokens: Vec<Token>,
    functions: Vec<Function>,
}

impl Source {
    /// Whether `name` is one of the modules the file is, or lies in.
    fn lies_in(&self, name: &str) -> bool {
        self.path.split('/').any(|part| part == name)
    }

    /// The words of each `use` of the file that names `name`.
    fn used_with(&self, name: &str) -> BTreeSet<&str> {
        let mut out = BTreeSet::new();
        for at in 0..self.tokens.len() {
            if is(&self.tokens, at, "use") {
                let used = &self.tokens[at..item_past_use(&self.tokens, at)];
                if used.iter().any(|token| token.text == name) {
                    out.extend(used.iter().map(|token| token.text.as_str()));
                }
            }
        }
        out
    }
}

/// The `;` of the `use` at `at`.
fn item_past_use(tokens: &[Token], at: usize) -> usize {
    (at..tokens.len())
        .find(|end| is(tokens, *end, ";"))
        .unwrap_or(tokens.len())
}

/// The files of `sources`, each a path under `src` and its text, that are not the tests'.
fn read(sources: &[(String, String)]) -> Vec<Source> {
    let mut tests = BTreeSet::from(["tests".to_owned()]);
    let mut files = Vec::new();
    for (path, text) in sources {
        let (tokens, modules) = without_tests(&tokens(text));
        tests.extend(modules);
        let functions = functions(&tokens);
        files.push(Source {
            path: path.trim_end_matches(".rs").to_owned(),
            tokens,
            functions,
        });
    }
    files.retain(|file| !tests.iter().any(|test| file.lies_in(test)));
    files
}

/// A function by its file and its place there.
type Place = (usize, usize);

/// The functions of `files` the call of the name at `at` in file `of` may be of: those of the
/// module its path names; else the file's own; else those of the files its `use` names; else the
/// exported ones. A function each build has its own body of is there once for each.
fn called(files: &[Source], of: usize, at: usize) -> Vec<Place> {
    let file = &files[of];
    let name = file.tokens[at].text.as_str();
    let path = at
        .checked_sub(2)
        .filter(|_| is(&file.tokens, at - 1, "::"))
        .map_or("", |at| file.tokens[at].text.as_str());
    let named = |lies: &dyn Fn(usize, &Source, &Function) -> bool| -> Vec<Place> {
        files
            .iter()
            .enumerate()
            .flat_map(|(at, file)| {
                let of_file = file.functions.iter().enumerate();
                of_file
                    .filter(move |(_, function)| function.name == name && lies(at, file, function))
                    .map(move |(function, _)| (at, function))
            })
            .collect()
    };
    if !["", "crate", "super", "self", "$crate"].contains(&path)
        && !path.starts_with(char::is_uppercase)
        && path != "Self"
    {
        return named(&|_, lies, function| {
            lies.lies_in(path) || function.lies.iter().any(|module| module == path)
        });
    }
    // A path to a type names one of its functions, and any other call none.
    let of_a_type = path.starts_with(char::is_uppercase);
    let own = named(&|at, _, function| {
        at == of && function.lies.iter().any(|block| block == METHOD) == of_a_type
    });
    if !own.is_empty() || of_a_type {
        return own;
    }
    let used = file.used_with(name);
    let used = named(&|_, lies, function| {
        // The innermost module it lies in is the one a `use` names it by.
        let module = function.lies.last().map(String::as_str);
        let module = module.or_else(|| lies.path.rsplit('/').next());
        module.is_some_and(|module| used.contains(module))
    });
    if !used.is_empty() {
        return used;
    }
    named(&|_, _, function| function.exported)
}

/// Whether the call at `at` is one of the boundary's own (`TELLS`).
fn is_boundary(tokens: &[Token], at: usize) -> bool {
    TELLS.contains(&tokens[at].text.as_str())
}

/// Each breach of the two rules in `files`, and how many exported functions answer a code.
fn breaches(files: &[Source]) -> (Vec<String>, usize) {
    let mut codes: BTreeMap<Place, Vec<Exit>> = BTreeMap::new();
    for (of, file) in files.iter().enumerate() {
        for (at, function) in file.functions.iter().enumerate() {
            if function.answers_code {
                codes.insert((of, at), exits(&file.tokens, function.body.clone()));
            }
        }
    }
    // The functions that answer a code and answer told ones alone, to a fixed point.
    let mut told: BTreeSet<Place> = BTreeSet::new();
    let is_told = |told: &BTreeSet<Place>, of: usize, exit: &Exit| match exit {
        Exit::Call(at, _) => {
            is_boundary(&files[of].tokens, *at) || {
                let may_be = called(files, of, *at);
                !may_be.is_empty() && may_be.iter().all(|place| told.contains(place))
            }
        }
        Exit::Value(value) => value == "Z_OK",
    };
    loop {
        let more: Vec<Place> = codes
            .iter()
            .filter(|(place, exits)| {
                !told.contains(*place)
                    && exits.iter().all(|exit| is_told(&told, place.0, exit))
                    && exits.iter().any(|exit| matches!(exit, Exit::Call(..)))
            })
            .map(|(place, _)| *place)
            .collect();
        if more.is_empty() {
            break;
        }
        told.extend(more);
    }
    let (mut out, mut exported) = (Vec::new(), 0);
    for (of, file) in files.iter().enumerate() {
        for (at, function) in file.functions.iter().enumerate() {
            let own = (of, at);
            let whole = codes.get(&own).map_or(&[][..], Vec::as_slice);
            let place = |line| format!("{}.rs:{line} {}", file.path, function.name);
            if function.exported && function.answers_code {
                exported += 1;
                if function.name != UNTOLD && !PASSED_ON.contains(&function.name.as_str()) {
                    out.extend(
                        whole
                            .iter()
                            .filter(|exit| !is_told(&told, of, exit))
                            .map(|exit| format!("{} answers {exit:?}", place(function.line))),
                    );
                }
            }
            // What the boundary is made of is no call of it.
            if TELLS.contains(&function.name.as_str()) {
                continue;
            }
            for at in function.body.clone() {
                let before = at.checked_sub(1).map_or("", |at| &file.tokens[at].text);
                if !is(&file.tokens, at + 1, "(") || ["fn", "."].contains(&before) {
                    continue;
                }
                if !is_boundary(&file.tokens, at)
                    && !called(files, of, at)
                        .iter()
                        .any(|place| told.contains(place))
                {
                    continue;
                }
                let nested = file.functions.iter().any(|inner| {
                    inner.body.start > function.body.start
                        && inner.body.end < function.body.end
                        && inner.body.contains(&at)
                });
                // A told answer is no more than the function's own where the function is told, or
                // where what it answers besides is its caller's to tell.
                let whole = (told.contains(&own) || PASSED_ON.contains(&function.name.as_str()))
                    && whole
                        .iter()
                        .any(|exit| matches!(exit, Exit::Call(called, _) if *called == at));
                if !nested && !whole && !within(&file.tokens, &function.body, at) {
                    let token = &file.tokens[at];
                    out.push(format!(
                        "{} calls {} for no answer of its own",
                        place(token.line),
                        token.text
                    ));
                }
            }
        }
    }
    (out, exported)
}

/// Whether the call at `at` is made inside `step(..)` or `aside(..)` in `body`.
fn within(tokens: &[Token], body: &Range<usize>, at: usize) -> bool {
    (body.start..at).any(|open| {
        WITHIN.contains(&tokens[open].text.as_str())
            && is(tokens, open + 1, "(")
            && closing(tokens, open + 1) > at
    })
}

/// The files under `dir`, by their path under `src`.
fn collect(dir: &Path, under: &str, out: &mut Vec<(String, String)>) {
    let entries = std::fs::read_dir(dir).expect("the crate's sources");
    for entry in entries {
        let entry = entry.expect("an entry of the crate's sources");
        let name = entry.file_name().into_string().expect("a UTF-8 name");
        let path = format!("{under}{name}");
        if entry.path().is_dir() {
            collect(&entry.path(), &format!("{path}/"), out);
        } else if name.ends_with(".rs") {
            let text = std::fs::read_to_string(entry.path()).expect("a source of the crate");
            out.push((path, text));
        }
    }
}

/// The breaches in one file of this text, as `door.rs`.
fn breaches_in(text: &str) -> Vec<String> {
    breaches(&read(&[("door.rs".to_owned(), text.to_owned())])).0
}

/// Every function the library exports that answers a code tells the thread's record of its
/// failure, once. Turned red by an exported function whose body answers a refusal outside
/// `guarded`, or by one that calls another exported function outside `step` and `aside`.
#[test]
fn every_exported_function_tells_its_failure_once() {
    let _program = crate::programs::admit();
    let mut sources = Vec::new();
    let src = wz_codegen_build::data_dir("crates/wz-capi-pico/src");
    collect(&src, "", &mut sources);
    let files = read(&sources);
    for name in PASSED_ON.iter().chain([&UNTOLD]) {
        let mut functions = files.iter().flat_map(|file| &file.functions);
        assert!(
            functions.any(|function| function.exported && function.name == *name),
            "CONTROL: the library exports no {name}"
        );
    }
    let (found, exported) = breaches(&files);
    assert!(
        exported > 300,
        "CONTROL: the library exports hundreds of functions that answer a code, not {exported}"
    );
    assert!(
        found.is_empty(),
        "{} breaches:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// The reading finds each breach it is for, and none in the shapes the rules admit. Turned red by a
/// reading that takes an early answer, a value past a cast, a call for another, or a function that
/// answers nothing for one that keeps the rules.
#[test]
fn the_reading_finds_each_way_a_failure_is_not_told() {
    let _program = crate::programs::admit();
    let told = "fn own(z: u8) -> ZResult { guarded(|| Z_EINVAL) }";
    for kept in [
        "#[no_mangle] pub unsafe extern \"C\" fn a() -> ZResult { own(1) }",
        "#[no_mangle] pub extern \"C\" fn a() -> crate::result::ZResult { guarded(|| { if x { return 3; } 4 }) }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { if x { return Z_OK; } unsafe { own(1) } }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { guarded(|| { let c = step(|| own(1)); c }) }",
        "#[no_mangle] pub extern \"C\" fn a() { let _ = crate::ffi::aside(|| own(1)); }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { #[cfg(feature = \"x\")] { own(1) } #[cfg(not(feature = \"x\"))] { own(2) } }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { let f = |x| { return x; }; own(f(1)) }",
        "#[cfg(test)] mod tests { fn b() { own(1); } }",
        "impl T { fn b() { S { x, #[cfg(test)] y: 1 } } } #[no_mangle] pub extern \"C\" fn a() -> ZResult { own(1) }",
        "#[no_mangle] pub extern \"C\" fn a() -> bool { false }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { match x { 1 => return own(1), _ => {} } own(2) }",
        "impl T { fn own() {} } #[no_mangle] pub extern \"C\" fn a() -> ZResult { guarded(|| { T::own(); 2 }) }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { match x { 1 => own(1), 2 | 3 => { own(2) } _ => guarded(|| Z_EINVAL), } }",
        "#[no_mangle] pub extern \"C\" fn zext_interface_call() -> ZResult { match x { 1 => guarded(run), 2 => step(run), _ => guarded(|| Z_EINVAL), } }",
        "#[no_mangle] pub extern \"C\" fn zext_interface_short_storage() -> ZResult { crate::ffi::short_storage(1, 2) }",
        "fn judge(x: u8) -> bool { x == 1 } #[no_mangle] pub extern \"C\" fn a() -> ZResult { guarded(|| { judge(1); 2 }) }",
    ] {
        assert_eq!(breaches_in(&format!("{told} {kept}")), [""; 0], "{kept}");
    }
    for broken in [
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { Z_EINVAL }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { if x { return Z_EINVAL; } own(1) }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { let y = b()?; own(y) }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { match x { 1 => own(1), _ => Z_EINVAL } }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { match x { 1 => own(1), _ => { Z_EINVAL } } }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { match x { 1 => own(1), _ => step(|| own(2)) } }",
        "#[no_mangle] pub extern \"C\" fn zext_interface_call() -> ZResult { guarded(run); step(run) }",
        "#[no_mangle] pub extern \"C\" fn a() -> ZResult { guarded(|| own(1)) }",
        "#[no_mangle] pub extern \"C\" fn a() { own(1); }",
        "#[no_mangle] pub extern \"C\" fn a() { guarded(|| Z_OK); }",
        "macro_rules! m { ($name:ident) => { #[no_mangle] pub extern \"C\" fn $name() -> $crate::result::ZResult { Z_EINVAL } } }",
    ] {
        assert_ne!(breaches_in(&format!("{told} {broken}")), [""; 0], "{broken}");
    }
}
