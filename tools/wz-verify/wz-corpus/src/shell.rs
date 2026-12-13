// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The shell reader of `lane_digest`: where each top-level function of a bash text starts and ends
//! (`parse_shell`), its executed lines (`executed`) and the functions a set of names reaches
//! (`function_closure`). Indices are byte offsets; every place the reader cuts is an ASCII
//! character or the end, so its pieces are the Python's. What a text defines and calls, wherever
//! a command can stand (`shell_calls`), is this reader's alone.

use crate::py;
use crate::pyre::{self, Re};
use indexmap::IndexMap;
use std::collections::BTreeSet;
use std::sync::OnceLock;

/// `ShellParseError`: a text the reader cannot split; the message says where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellParseError(pub String);

/// `ShellDefs`: each top-level function's text, and the code outside them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellDefs {
    pub funcs: IndexMap<String, String>,
    pub top: String,
}

/// A command of a shell text: where it starts, and its words as they are written, quotes and
/// expansions kept, without its assignments and redirections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellCall {
    pub at: usize,
    pub words: Vec<String>,
}

/// What a shell text defines and calls, at any depth: in a function's body, a compound command,
/// a `$( )` and a `<( )`. A heredoc's body, a backtick and a string another shell runs are not
/// read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellCalls {
    pub defines: BTreeSet<String>,
    /// In the order they start.
    pub calls: Vec<ShellCall>,
}

type R<T> = Result<T, ShellParseError>;

pub fn word_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| Re::new(r"[A-Za-z_][A-Za-z0-9_]*", pyre::NONE))
}

fn header_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(r"function[ \t]+([A-Za-z_][\w:.-]*)(?:[ \t]*\([ \t]*\))?|([A-Za-z_][\w:.-]*)[ \t]*\([ \t]*\)", pyre::NONE)
    })
}

fn assignment_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| Re::new(r"[A-Za-z_]\w*(?:\[[^\]]*\])?\+?=", pyre::NONE))
}

fn closes(word: &str) -> Option<&'static str> {
    match word {
        "fi" => Some("if"),
        "done" => Some("do"),
        "esac" => Some("case"),
        _ => None,
    }
}

const LEADS: [&str; 7] = ["then", "else", "elif", "while", "until", "!", "time"];

/// `text[a:b]` as Python slices it: clamped, empty when `a >= b`.
pub fn slice(text: &str, a: usize, b: usize) -> &str {
    let b = b.min(text.len());
    if a >= b {
        ""
    } else {
        &text[a..b]
    }
}

/// `bisect.bisect_left`, step for step, so a list out of order is searched as Python searches it.
fn bisect_left(items: &[usize], x: usize) -> usize {
    let (mut lo, mut hi) = (0, items.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if items[mid] < x {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

struct Frame {
    kind: &'static str,
    name: Option<String>,
    start: usize,
    /// of a `case`: what comes next is a pattern, whose words are no command's
    pattern: bool,
}

struct Reader<'a> {
    t: &'a str,
    b: &'a [u8],
    n: usize,
    comments: Vec<(usize, usize)>,
    defs: Vec<(String, usize, usize)>,
    /// the same of every function, one defined in another's body or in a compound command too
    inner: Vec<(String, usize, usize)>,
    /// the name of every function, one defined in a `$( )` too
    defines: BTreeSet<String>,
    /// the words of every command, as (start, end)
    calls: Vec<Vec<(usize, usize)>>,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Reader<'a> {
        Reader {
            t: text,
            b: text.as_bytes(),
            n: text.len(),
            comments: Vec::new(),
            defs: Vec::new(),
            inner: Vec::new(),
            defines: BTreeSet::new(),
            calls: Vec::new(),
        }
    }

    fn at(&self, i: usize, s: &str) -> bool {
        self.b.get(i..i + s.len()) == Some(s.as_bytes())
    }

    fn find(&self, c: u8, from: usize) -> Option<usize> {
        self.b
            .get(from..)?
            .iter()
            .position(|&x| x == c)
            .map(|k| k + from)
    }

    fn fail(&self, at: usize, what: &str) -> ShellParseError {
        let lines = self.b[..at.min(self.n)]
            .iter()
            .filter(|&&c| c == b'\n')
            .count();
        ShellParseError(format!("line {}: {what}", lines + 1))
    }

    fn comment(&mut self, i: usize) -> usize {
        let end = self.find(b'\n', i).unwrap_or(self.n);
        self.comments.push((i, end));
        end
    }

    fn squote(&self, i: usize) -> R<usize> {
        self.find(b'\'', i + 1)
            .map(|j| j + 1)
            .ok_or_else(|| self.fail(i, "a ' is not closed"))
    }

    fn escaped(&self, i: usize, close: u8, what: &str) -> R<usize> {
        let start = i;
        let mut i = i + 1;
        while i < self.n {
            let c = self.b[i];
            if c == b'\\' {
                i += 2;
            } else if c == close {
                return Ok(i + 1);
            } else {
                i += 1;
            }
        }
        Err(self.fail(start, &format!("{what} is not closed")))
    }

    fn dquote(&mut self, i: usize) -> R<usize> {
        let start = i;
        let mut i = i + 1;
        while i < self.n {
            match self.b[i] {
                b'\\' => i += 2,
                b'"' => return Ok(i + 1),
                b'$' => i = self.dollar(i)?,
                b'\x60' => i = self.escaped(i, b'\x60', "a backtick")?,
                _ => i += 1,
            }
        }
        Err(self.fail(start, "a \" is not closed"))
    }

    fn dollar(&mut self, i: usize) -> R<usize> {
        // The shell's process id, so a quote or a brace after it opens no expansion.
        if self.at(i, "$$") {
            return Ok(i + 2);
        }
        if self.at(i, "$((") {
            return self.matched(i + 3, 2, "a $((", b'(', b')', false);
        }
        if self.at(i, "$(") {
            return self.run(i + 2, true);
        }
        if self.at(i, "${") {
            return self.matched(i + 2, 1, "a ${", b'{', b'}', false);
        }
        if self.at(i, "$'") {
            return self.escaped(i + 1, b'\'', "a $' string");
        }
        if self.at(i, "$\"") {
            return self.dquote(i + 1);
        }
        Ok(i + 1)
    }

    #[allow(clippy::too_many_arguments)]
    fn matched(
        &mut self,
        i: usize,
        depth: usize,
        what: &str,
        opening: u8,
        closing: u8,
        comments: bool,
    ) -> R<usize> {
        let start = i;
        let (mut i, mut depth) = (i, depth);
        while i < self.n {
            let c = self.b[i];
            if c == b'\\' {
                i += 2;
            } else if c == b'\'' {
                i = self.squote(i)?;
            } else if c == b'"' {
                i = self.dquote(i)?;
            } else if c == b'\x60' {
                i = self.escaped(i, b'\x60', "a backtick")?;
            } else if c == b'$' {
                i = self.dollar(i)?;
            } else if comments
                && c == b'#'
                && b" \t\n(".contains(&self.b[if i == 0 { self.n - 1 } else { i - 1 }])
            {
                i = self.comment(i);
            } else if c == opening {
                depth += 1;
                i += 1;
            } else if c == closing {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return Ok(i);
                }
            } else {
                i += 1;
            }
        }
        Err(self.fail(start, &format!("{what} is not closed")))
    }

    fn word_end(&mut self, i: usize) -> R<usize> {
        let start = i;
        let mut i = i;
        while i < self.n {
            let c = self.b[i];
            if b" \t\r\n;&|<>)".contains(&c) {
                break;
            }
            if c == b'(' {
                if i > start && b"@!+*?".contains(&self.b[i - 1]) {
                    i = self.matched(i + 1, 1, "a pattern group", b'(', b')', false)?;
                    continue;
                }
                break;
            }
            match c {
                b'\\' => i += 2,
                b'\'' => i = self.squote(i)?,
                b'"' => i = self.dquote(i)?,
                b'\x60' => i = self.escaped(i, b'\x60', "a backtick")?,
                b'$' => i = self.dollar(i)?,
                _ => i += 1,
            }
        }
        Ok(i)
    }

    fn bodies(&self, i: usize, pending: &[(String, bool)]) -> R<usize> {
        let mut i = i;
        for (delim, strip) in pending {
            loop {
                if i >= self.n {
                    return Err(
                        self.fail(self.n, &format!("the heredoc ending in {delim} has no end"))
                    );
                }
                let j = self.find(b'\n', i);
                let line = slice(self.t, i, j.unwrap_or(self.n));
                i = j.map_or(self.n, |j| j + 1);
                let line = if *strip {
                    line.trim_start_matches('\t')
                } else {
                    line
                };
                if line == delim {
                    break;
                }
            }
        }
        Ok(i)
    }

    fn word(
        &mut self,
        i: usize,
        command: bool,
        stack: &mut Vec<Frame>,
        nested: bool,
    ) -> R<(usize, bool)> {
        let t = self.t;
        if command {
            if let Some(m) = t.get(i..).and_then(|rest| header_re().match_(rest)) {
                let name = m.get(1).or(m.get(2)).unwrap_or("").to_string();
                let mut j = i + m.end();
                while j < self.n && b" \t\r\n".contains(&self.b[j]) {
                    j += 1;
                }
                if self.at(j, "{") && (j + 1 >= self.n || b" \t\r\n".contains(&self.b[j + 1])) {
                    self.defines.insert(name.clone());
                    stack.push(Frame {
                        kind: "{",
                        name: Some(name),
                        start: i,
                        pattern: false,
                    });
                    return Ok((j + 1, true));
                }
                return Err(self.fail(
                    i,
                    &format!("the body of function {name} is not a {{ }} group"),
                ));
            }
        }
        let start = i;
        let mut i = self.word_end(i)?;
        if i == start {
            let ahead: String = t.get(i..).unwrap_or("").chars().take(10).collect();
            return Err(self.fail(i, &format!("no word at {}", py::py_repr_str(&ahead))));
        }
        let w = slice(t, start, i);
        if command {
            if w == "{" {
                stack.push(Frame {
                    kind: "{",
                    name: None,
                    start,
                    pattern: false,
                });
                return Ok((i, true));
            }
            if w == "}" {
                if stack.last().map(|f| f.kind) != Some("{") {
                    return Err(self.fail(start, "a } closes no {"));
                }
                if let Some(Frame {
                    name: Some(name),
                    start: first,
                    ..
                }) = stack.pop()
                {
                    if !nested {
                        self.inner.push((name.clone(), first, i));
                    }
                    if stack.is_empty() && !nested {
                        self.defs.push((name, first, i));
                    }
                }
                return Ok((i, false));
            }
            if let Some(kind) = ["if", "do", "case"].into_iter().find(|k| *k == w) {
                stack.push(Frame {
                    kind,
                    name: None,
                    start,
                    pattern: kind == "case",
                });
                return Ok((i, kind != "case"));
            }
            if let Some(open) = closes(w) {
                if stack.last().map(|f| f.kind) != Some(open) {
                    return Err(self.fail(start, &format!("{w} closes no {open}")));
                }
                stack.pop();
                return Ok((i, false));
            }
            if LEADS.contains(&w) {
                return Ok((i, true));
            }
            if assignment_re().match_(w).is_some() {
                if w.ends_with('=') && self.at(i, "(") {
                    i = self.matched(i + 1, 1, "an array", b'(', b')', true)?;
                }
                return Ok((i, true));
            }
        } else if assignment_re().fullmatch(w).is_some() && self.at(i, "(") {
            return Ok((self.matched(i + 1, 1, "an array", b'(', b')', true)?, false));
        }
        Ok((i, false))
    }

    /// The command whose words are in `call` ends here, where one was being read.
    fn ended(&mut self, call: &mut Vec<(usize, usize)>) {
        if !call.is_empty() {
            self.calls.push(std::mem::take(call));
        }
    }

    fn run(&mut self, i: usize, nested: bool) -> R<usize> {
        let n = self.n;
        let mut i = i;
        let mut stack: Vec<Frame> = Vec::new();
        let mut command = true;
        let mut pending: Vec<(String, bool)> = Vec::new();
        // The words of the command being read; whether a `[[` is open, whose words are no
        // command's; whether the next word is where a redirection goes.
        let mut call: Vec<(usize, usize)> = Vec::new();
        let (mut condition, mut target) = (false, false);
        while i < n {
            let c = self.b[i];
            if c == b'\n' {
                self.ended(&mut call);
                i += 1;
                if !pending.is_empty() {
                    i = self.bodies(i, &pending)?;
                    pending.clear();
                }
                command = true;
            } else if b" \t\r".contains(&c) {
                i += 1;
            } else if c == b'\\' && self.at(i + 1, "\n") {
                i += 2;
            } else if c == b'#' {
                i = self.comment(i);
            } else if c == b'&' && self.at(i + 1, ">") {
                i += 2;
                while i < n && self.b[i] == b'>' {
                    i += 1;
                }
                target = true;
            } else if b";&|".contains(&c) {
                self.ended(&mut call);
                if self.at(i, ";;") || self.at(i, ";&") {
                    if let Some(case) = stack.last_mut().filter(|f| f.kind == "case") {
                        case.pattern = true;
                    }
                }
                i += 1;
                command = true;
            } else if c == b'<' || c == b'>' {
                if self.at(i, "<<<") {
                    i += 3;
                    target = true;
                } else if self.at(i, "<<") {
                    i += 2;
                    let strip = self.at(i, "-");
                    if strip {
                        i += 1;
                    }
                    while i < n && b" \t".contains(&self.b[i]) {
                        i += 1;
                    }
                    let j = self.word_end(i)?;
                    if j == i {
                        return Err(self.fail(i, "a heredoc names no delimiter"));
                    }
                    let delim: String = slice(self.t, i, j)
                        .chars()
                        .filter(|c| !matches!(c, '"' | '\'' | '\\'))
                        .collect();
                    pending.push((delim, strip));
                    i = j;
                } else if self.at(i + 1, "(") {
                    i = self.run(i + 2, true)?;
                    command = false;
                    target = false;
                } else {
                    i += 1;
                    while i < n && b"<>&|-".contains(&self.b[i]) {
                        i += 1;
                    }
                    // `>&-` closes a descriptor and names nothing.
                    target = self.b[i - 1] != b'-';
                }
            } else if c == b'(' {
                let counted = matches!(call[..], [(a, b)] if slice(self.t, a, b) == "for");
                if (command || counted) && self.at(i + 1, "(") {
                    i = self.matched(i + 2, 2, "a ((", b'(', b')', false)?;
                    command = false;
                } else {
                    stack.push(Frame {
                        kind: "(",
                        name: None,
                        start: i,
                        pattern: stack.last().is_some_and(|f| f.pattern),
                    });
                    i += 1;
                    command = true;
                }
            } else if c == b')' {
                self.ended(&mut call);
                let top = stack.last().map(|f| f.kind);
                if top == Some("(") {
                    stack.pop();
                } else if top != Some("case") {
                    if nested && top.is_none() {
                        return Ok(i + 1);
                    }
                    return Err(self.fail(i, "a ) closes nothing"));
                }
                if let Some(case) = stack.last_mut().filter(|f| f.kind == "case") {
                    case.pattern = false;
                }
                i += 1;
                command = true;
            } else {
                let (start, first) = (i, command);
                let pattern = stack.last().is_some_and(|f| f.pattern);
                (i, command) = self.word(i, command, &mut stack, nested)?;
                let w = slice(self.t, start, i);
                if std::mem::take(&mut target) {
                    // Where a redirection before a command goes leaves the command to come.
                    command = first;
                } else if condition {
                    condition = w != "]]";
                } else if first && !command {
                    if c.is_ascii_digit()
                        && w.bytes().all(|b| b.is_ascii_digit())
                        && i < n
                        && b"<>".contains(&self.b[i])
                    {
                        command = true;
                    } else if !pattern && w != "}" && w != "case" && closes(w).is_none() {
                        condition = w == "[[";
                        call.push((start, i));
                    }
                } else if !first && !call.is_empty() {
                    call.push((start, i));
                }
            }
        }
        self.ended(&mut call);
        if nested {
            return Err(self.fail(n, "a $( or <( is not closed"));
        }
        if !pending.is_empty() {
            return Err(self.fail(n, "a heredoc at the end has no body"));
        }
        if let Some(top) = stack.last() {
            return Err(self.fail(top.start, &format!("a {} is not closed", top.kind)));
        }
        Ok(i)
    }
}

/// Split a shell text into its top-level functions and the code outside them, comments left out.
/// A redefinition keeps both texts under the name. What a caller leaves out of the code outside
/// them besides (`run-ci.sh`'s dispatch lines) is the caller's.
pub fn parse_shell(text: &str) -> R<ShellDefs> {
    let mut reader = Reader::new(text);
    reader.run(0, false)?;
    let bytes = text.as_bytes();
    let mut found = reader.comments.clone();
    found.sort();
    // A comment that is its whole line goes with its line; one after code, with the blanks before it.
    let mut comments: Vec<(usize, usize)> = Vec::new();
    for (a, b) in found {
        let line = text[..a].rfind('\n').map_or(0, |p| p + 1);
        if slice(text, line, a).trim_matches([' ', '\t']).is_empty() {
            comments.push((line, (b + 1).min(text.len())));
        } else {
            let mut a = a;
            while matches!(bytes[a - 1], b' ' | b'\t') {
                a -= 1;
            }
            comments.push((a, b));
        }
    }
    let starts: Vec<usize> = comments.iter().map(|c| c.0).collect();
    let code = |lo: usize, hi: usize| -> String {
        let mut out = String::new();
        let mut at = lo;
        let mut k = bisect_left(&starts, lo);
        while k < comments.len() && comments[k].0 < hi {
            let (a, b) = comments[k];
            out.push_str(slice(text, at, a));
            at = b.min(hi);
            k += 1;
        }
        out.push_str(slice(text, at, hi));
        out
    };
    let mut funcs: IndexMap<String, String> = IndexMap::new();
    let mut top = String::new();
    let mut at = 0;
    for (name, start, close) in &reader.defs {
        let nl = text
            .get(*close..)
            .and_then(|rest| rest.find('\n'))
            .map(|p| p + close);
        let eol = nl.unwrap_or(text.len());
        top.push_str(&code(at, *start));
        funcs
            .entry(name.clone())
            .or_default()
            .push_str(&code(*start, *close));
        // The rest of the closing line goes with the function when it holds nothing to run.
        at = if py::strip(&code(*close, eol)).is_empty() {
            nl.map_or(text.len(), |p| p + 1)
        } else {
            *close
        };
    }
    top.push_str(&code(at, text.len()));
    Ok(ShellDefs { funcs, top })
}

/// `inner_defs`: every function an executed shell text defines, at any depth (in another's body,
/// in an `if`), as (name, start, the index after its closing brace) in order of start; None for a
/// text the reader cannot split.
pub fn inner_defs(body: &str) -> Option<Vec<(String, usize, usize)>> {
    let mut reader = Reader::new(body);
    reader.run(0, false).ok()?;
    let mut defs = reader.inner;
    defs.sort_by_key(|d| (d.1, std::cmp::Reverse(d.2)));
    Some(defs)
}

/// Every function `text` defines and every command it runs, see [`ShellCalls`].
pub fn shell_calls(text: &str) -> R<ShellCalls> {
    let mut reader = Reader::new(text);
    reader.run(0, false)?;
    let mut calls: Vec<ShellCall> = reader
        .calls
        .iter()
        .map(|words| ShellCall {
            at: words[0].0,
            words: words
                .iter()
                .map(|&(a, b)| slice(text, a, b).to_string())
                .collect(),
        })
        .collect();
    calls.sort_by_key(|call| call.at);
    Ok(ShellCalls {
        defines: reader.defines,
        calls,
    })
}

/// `defined_name`: the function a text is the definition of, as [`parse_shell`] cuts one; None
/// for other code.
pub fn defined_name(text: &str) -> Option<String> {
    let m = header_re().match_(text)?;
    Some(m.get(1).or(m.get(2)).unwrap_or("").to_string())
}

/// The lines of a shell or python text that are not whole-line comments, a continuation joined
/// first as the shell joins it.
pub fn executed(text: &str) -> String {
    let joined = text.replace("\\\n", "  ");
    py::splitlines(&joined)
        .into_iter()
        .filter(|line| !py::lstrip(line).starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A whole word in the shape a function's name takes (`header_re`).
fn function_word_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| Re::new(r"(?<![\w:.-])[A-Za-z_][\w:.-]*", pyre::NONE))
}

/// What lists the functions or runs a computed command: `eval`, `compgen`, and `declare` or
/// `typeset` with `-f` or `-F` and no name after it.
fn computed_call_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            r"(?<![\w./-])(?:eval|compgen)(?![\w./-])|(?<![\w./-])(?:declare|typeset)[ \t]+-[A-Za-z]*[fF][A-Za-z]*(?=[ \t]*(?:$|[;&|)<>]))",
            pyre::M,
        )
    })
}

/// The name characters a word holds right before an expansion (a quote between them is no break).
fn glued_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            r#"(?<![\w:.-])([A-Za-z_][\w:.-]*)["']?(?=\$[{(A-Za-z_0-9@*#?!$-])"#,
            pyre::NONE,
        )
    })
}

/// `spelled`: the names a shell text spells: each identifier, and each word a function name may
/// be, so a call of `a-b` names `a-b` and not only `a`.
pub fn spelled(text: &str) -> BTreeSet<String> {
    let body = executed(text);
    word_re()
        .findall(&body)
        .into_iter()
        .chain(function_word_re().findall(&body))
        .collect()
}

/// `computed_calls`: the constructs of a shell text that can call a function by any name, each
/// as it is written (`eval`, `compgen`, a `declare -f`/`-F` with no name after it).
/// `function_closure` reads names, so a lane whose texts hold one is keyed by the whole script. A
/// word that glues an expansion onto the start of a name calls only a function that starts with it
/// ([`called`]), and is not this.
pub fn computed_calls(text: &str) -> Vec<String> {
    let body = executed(text);
    computed_call_re()
        .finditer(&body)
        .iter()
        .map(|m| py::split_ws(m.whole()).join(" "))
        .collect()
}

/// `glued_prefixes`: the name text each word of a shell text glues an expansion onto
/// (`"netns_net_${n}"` gives `netns_net_`): the word, run as a command, calls a function whose
/// name starts with it.
pub fn glued_prefixes(text: &str) -> BTreeSet<String> {
    glued_re()
        .finditer(&executed(text))
        .iter()
        .map(|m| m.g(1).to_string())
        .collect()
}

/// `called`: the names of `names` a shell text may call: each it spells ([`spelled`]), and each
/// that starts with a text a word of it glues an expansion onto ([`glued_prefixes`]).
pub fn called<'n>(text: &str, names: impl IntoIterator<Item = &'n String>) -> BTreeSet<String> {
    let words = spelled(text);
    let prefixes = glued_prefixes(text);
    names
        .into_iter()
        .filter(|n| words.contains(*n) || prefixes.iter().any(|p| n.starts_with(p.as_str())))
        .cloned()
        .collect()
}

/// Every function the seeds name, and every function those may call ([`called`]), transitively;
/// sorted.
pub fn function_closure<'s>(
    funcs: &IndexMap<String, String>,
    seeds: impl IntoIterator<Item = &'s str>,
) -> Vec<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = seeds
        .into_iter()
        .filter(|s| funcs.contains_key(*s))
        .map(String::from)
        .collect();
    while let Some(name) = stack.pop() {
        if out.contains(&name) {
            continue;
        }
        let words = called(&funcs[&name], funcs.keys());
        out.insert(name);
        stack.extend(words.into_iter().filter(|w| !out.contains(w)));
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_reader_splits_functions_and_top() {
        let text = "#!/bin/bash\n# lead\nA=1 # set\nf() {\n  echo \"}\" '{' $(g) # c\n  if x; then y; fi\n}\nfunction g {\n  cat <<EOF\n}\nEOF\n}\nrun_layer F layer_f || overall=1\necho done\n";
        let defs = parse_shell(text).unwrap();
        assert_eq!(defs.funcs.keys().collect::<Vec<_>>(), ["f", "g"]);
        assert_eq!(
            defs.funcs["f"],
            "f() {\n  echo \"}\" '{' $(g)\n  if x; then y; fi\n}"
        );
        assert_eq!(defs.funcs["g"], "function g {\n  cat <<EOF\n}\nEOF\n}");
        assert_eq!(
            defs.top,
            "A=1\nrun_layer F layer_f || overall=1\necho done\n"
        );
    }

    #[test]
    fn shell_reader_refuses_what_it_cannot_place() {
        assert_eq!(
            parse_shell("f() {\n echo 'x\n}\n"),
            Err(ShellParseError("line 2: a ' is not closed".into()))
        );
        assert_eq!(
            parse_shell("f() (\n x\n)\n"),
            Err(ShellParseError(
                "line 1: the body of function f is not a { } group".into()
            ))
        );
        assert_eq!(
            parse_shell("if x; then\n y\n"),
            Err(ShellParseError("line 1: a if is not closed".into()))
        );
        assert_eq!(
            parse_shell("echo )\n"),
            Err(ShellParseError("line 1: a ) closes nothing".into()))
        );
        assert_eq!(
            parse_shell("cat <<E\nx\n"),
            Err(ShellParseError(
                "line 3: the heredoc ending in E has no end".into()
            ))
        );
    }

    /// The words of each command of `text`, joined.
    fn commands(text: &str) -> Vec<String> {
        shell_calls(text)
            .unwrap()
            .calls
            .iter()
            .map(|call| call.words.join(" "))
            .collect()
    }

    #[test]
    fn shell_reader_reads_the_process_id_as_no_expansion() {
        // Red when the quote after `$$` opens a `$"` string: the text splits nowhere after it.
        let defs =
            parse_shell("f() {\n  part=\"$d/.part.$$\"\n}\ng() {\n  echo $$'x'\n}\n").unwrap();
        assert_eq!(defs.funcs.keys().collect::<Vec<_>>(), ["f", "g"]);
    }

    #[test]
    fn shell_calls_are_the_words_where_a_command_stands() {
        assert_eq!(
            commands(
                "a_b one \"two $(c_d three)\" # e_f\nif ! g_h; then X=1 i_j || k_l; fi\n\
                 f() {\n  m_n <(o_p) >q_r\n}\nx=\"${y:-$(s_t)}\"\n"
            ),
            [
                "a_b one \"two $(c_d three)\"",
                "c_d three",
                "g_h",
                "i_j",
                "k_l",
                "m_n",
                "o_p",
                "s_t"
            ]
        );
        // Red when a place that runs nothing is read as a command: a case's pattern, a condition,
        // an arithmetic for, a list, an array, a heredoc's body, where a redirection goes.
        assert_eq!(
            commands(
                "case $x in\na_b | c_d) e_f ;;\n(g_h) i_j ;;\n*) : ;;\nesac\n\
                 [[ $x =~ ^(k_l|m_n)$ && o_p == q_r ]] && s_t\n\
                 for ((u_v = 0; u_v < 3; u_v++)); do w_x; done\n\
                 for y in a_c b_d; do :; done\nz=(c_e\n d_f)\ncat <<EOF\ne_g\nEOF\n"
            ),
            [
                "e_f",
                "i_j",
                ":",
                "[[",
                "s_t",
                "for",
                "w_x",
                "for y in a_c b_d",
                ":",
                "cat"
            ]
        );
        // Red when a redirection before a command is read as the command, or takes one after it.
        assert_eq!(
            commands(
                "2>/dev/null a_b c\n>out d_e 9>&- f\n<<<\"$x\" g_h\nwhile read -r l; do i_j; done \
                 < <(k_l) | m_n\n"
            ),
            ["a_b c", "d_e 9 f", "g_h", "read -r l", "i_j", "k_l", "m_n"]
        );
    }

    #[test]
    fn shell_calls_name_every_function_a_text_defines() {
        let got = shell_calls(
            "f() {\n  g() { :; }\n}\nif x; then\n  function h {\n    :\n  }\nfi\ny=\"$(i() { :; }; i)\"\n",
        )
        .unwrap();
        assert_eq!(got.defines, ["f", "g", "h", "i"].map(String::from).into());
        assert!(shell_calls("f() {\n").is_err());
    }

    #[test]
    fn shell_closure_follows_named_functions() {
        let defs =
            parse_shell("a() {\n  b\n}\nb() {\n  # c\n  d\n}\nc() {\n  :\n}\nd() {\n  :\n}\n")
                .unwrap();
        assert_eq!(function_closure(&defs.funcs, ["a"]), ["a", "b", "d"]);
        assert_eq!(function_closure(&defs.funcs, ["zz"]), Vec::<String>::new());
        assert_eq!(executed("a \\\nb\n  # c\nd"), "a   b\nd");
    }

    #[test]
    fn shell_spelled_names_and_computed_calls() {
        // Red if spelled reads only identifiers: a call of a function whose name holds a - would
        // leave the closure.
        let funcs: IndexMap<String, String> = [("a", "a() { a-b x; }"), ("a-b", "a-b() { :; }")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        assert!(
            function_closure(&funcs, ["a"]).contains(&"a-b".to_string()),
            "a function whose name holds a - is followed"
        );
        // Red if a word glued onto the start of function names counts as a call by any name, or
        // reaches none of the functions it starts.
        assert_eq!(
            computed_calls("eval \"$c\"\ndeclare  -F\ndeclare -f name\ncompgen -A function\n\"layer_${k}\"\necho \"log_${n}s\"\n# eval x\n"),
            ["eval", "declare -F", "compgen"]
        );
        let glued: IndexMap<String, String> = [
            ("a", "a() { \"b_t${kind}\"; }"),
            ("b_tool", "b_tool() { c; }"),
            ("b_core", "b_core() { :; }"),
            ("c", "c() { :; }"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        assert_eq!(
            function_closure(&glued, ["a"]),
            ["a", "b_tool", "c"],
            "a glued name reaches each function it starts, and only those"
        );
    }
}
