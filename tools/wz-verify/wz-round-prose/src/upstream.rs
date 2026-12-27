// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The citations of the pinned upstream a text holds, and the pin they are resolved against: the
//! forms and what is made of each, the checkout and where it is looked for, and `--prose`, a
//! round's own prose graded before the ledger freezes it. The whole of the rule, and what it is
//! compared with in a tree, is said at the gate `upstream_citation_anchor_gate`, which reads the
//! tree by these.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use wz_corpus::pyre::{self, Re};
use wz_corpus::trace::{Outside, LOCATION};
use wz_corpus::{py, Corpus, Report, Tracer};

use crate::Of;

/// The pin's top-level directories this gate knows, declared and judged against the pin by
/// [`upstream_roots_missing`].
pub const UPSTREAM_ROOTS: [&str; 7] = [
    "io",
    "commons",
    "zenoh",
    "plugins",
    "zenoh-ext",
    "zenohd",
    "examples",
];

/// The first segments the root-less axis grades.
pub const ROOTLESS_SEGMENTS: [&str; 3] = ["hat", "api", "shm"];

/// The comment leader an anchor may cross on either side of its `@`.
pub const LEADER: &str = r"(?:\s*(?://[/!]?|#!?|\*)?\s*)";

/// The literal every zenoh-Rust form needs.
pub const RS: &[&str] = &[".rs"];

/// Whether a text holds a literal some form needs (see the module doc, point 1).
static RELEVANT: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
    regex::bytes::Regex::new(r"\.rs|vendor/zenoh-pico/|\.[ch]:|zenoh-c/").expect("a fixed pattern")
});

/// `_PATH`: an upstream zenoh source path, root-anchored.
pub fn path_pattern() -> String {
    format!(r"(?:{})/[\w/.-]+\.rs", UPSTREAM_ROOTS.join("|"))
}

/// `_ROOTLESS_PATH`.
fn rootless_pattern() -> String {
    format!(r"(?:{})/[\w/.-]+\.rs", ROOTLESS_SEGMENTS.join("|"))
}

/// One match: where it is in the text it was found in (bytes) and its groups.
#[derive(Clone, Debug)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    groups: Vec<String>,
}

impl Hit {
    /// `m.group(i)`.
    pub fn g(&self, i: usize) -> &str {
        self.groups.get(i).map_or("", String::as_str)
    }
}

/// An assertion checked after a match (see the module doc, point 3).
#[derive(Clone, Copy)]
enum After {
    None,
    /// `\b` after a word character: the next character is no word character.
    NotWord,
}

/// One of the script's compiled patterns, with how it is searched.
pub struct Form {
    /// The pattern alone, as Python would search the whole text by it.
    pub re: Re,
    groups: usize,
    /// Whether no match crosses whitespace, so the form is searched token by token.
    token: bool,
    /// Literals one of which every match holds.
    needs: &'static [&'static str],
    after: After,
}

impl Form {
    pub fn new(pattern: &str, groups: usize, token: bool, needs: &'static [&'static str]) -> Form {
        Form {
            re: Re::new(pattern, pyre::NONE),
            groups,
            token,
            needs,
            after: After::None,
        }
    }

    fn wanted(&self, text: &str) -> bool {
        self.needs.iter().any(|need| text.contains(need))
    }

    /// `finditer` over `text`.
    pub fn finditer(&self, text: &str) -> Vec<Hit> {
        if !self.wanted(text) {
            return Vec::new();
        }
        if !self.token {
            return self.search_all(text, 0);
        }
        tokens(text)
            .into_iter()
            .filter(|(_, token)| self.wanted(token))
            .flat_map(|(at, token)| self.search_all(token, at))
            .collect()
    }

    /// Whether `finditer` finds anything.
    pub fn search(&self, text: &str) -> bool {
        !self.finditer(text).is_empty()
    }

    fn search_all(&self, text: &str, at: usize) -> Vec<Hit> {
        let hit = |m: &pyre::Caps<'_>, base: usize| Hit {
            start: at + base + m.start(),
            end: at + base + m.end(),
            groups: (0..=self.groups).map(|i| m.g(i).to_string()).collect(),
        };
        match self.after {
            After::None => self.re.finditer(text).iter().map(|m| hit(m, 0)).collect(),
            After::NotWord => {
                let mut out = Vec::new();
                let mut pos = 0;
                while pos <= text.len() {
                    let Some(m) = self.re.search(&text[pos..]) else {
                        break;
                    };
                    let (start, end) = (pos + m.start(), pos + m.end());
                    if text[end..].chars().next().is_some_and(is_word) {
                        pos = start + text[start..].chars().next().map_or(1, char::len_utf8);
                        continue;
                    }
                    out.push(hit(&m, pos));
                    pos = if end > start {
                        end
                    } else {
                        end + text[end..].chars().next().map_or(1, char::len_utf8)
                    };
                }
                out
            }
        }
    }

    /// `sub(lambda m: " " * len(m.group(0)), text)`.
    pub fn blank(&self, text: &str) -> String {
        blank_spans(text, &self.finditer(text))
    }
}

/// Whether Python's `\w` matches `c`.
fn is_word(c: char) -> bool {
    static WORD: LazyLock<Re> = LazyLock::new(|| Re::new(r"\w", pyre::NONE));
    let mut buf = [0u8; 4];
    WORD.fullmatch(c.encode_utf8(&mut buf)).is_some()
}

/// The whitespace-delimited tokens of `text` (`str.isspace`), with their byte offsets.
fn tokens(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        if py::is_space(c) {
            if let Some(s) = start.take() {
                out.push((s, &text[s..i]));
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push((s, &text[s..]));
    }
    out
}

/// `text` with each span of `hits` replaced by as many spaces as it has characters.
pub fn blank_spans(text: &str, hits: &[Hit]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for hit in hits {
        out.push_str(&text[last..hit.start]);
        out.extend(std::iter::repeat_n(
            ' ',
            text[hit.start..hit.end].chars().count(),
        ));
        last = hit.end;
    }
    out.push_str(&text[last..]);
    out
}

/// `LINE_CITE`: `path:N`.
pub static LINE_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(r"(?<![\w/.-])({}):(\d+)", path_pattern()),
        2,
        true,
        RS,
    )
});

/// `ANCHOR_CITE`: `` `path` @ `needle` ``.
pub static ANCHOR_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(
            r"`({})`{LEADER}@{LEADER}`([^`\n]{{1,200}})`",
            path_pattern()
        ),
        2,
        false,
        RS,
    )
});

/// What may follow an anchor, once or more: `` THEN \`needle\` ``, which says that in the block the
/// anchor's needle opens, this one comes after the one before it.
static THEN: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(&format!(r"^{LEADER}THEN{LEADER}`([^`\n]{{1,200}})`"))
        .expect("a pattern of this file")
});

/// The needles the THENs at the head of `text` name, in order.
fn then_needles(mut text: &str) -> Vec<&str> {
    let mut needles = Vec::new();
    while let Some(found) = THEN.captures(text) {
        let (Some(whole), Some(needle)) = (found.get(0), found.get(1)) else {
            break;
        };
        needles.push(needle.as_str());
        text = &text[whole.end()..];
    }
    needles
}

/// The first of `needles` that is out of its order in the block `opener` opens in `source`: the
/// lines from the one that holds it to the brace that closes at that line's indentation. Each is
/// looked for where it first occurs in the block, so a second occurrence further down cannot stand
/// in for the order of the first.
pub fn out_of_order<'a>(source: &str, opener: &str, needles: &[&'a str]) -> Option<&'a str> {
    let first = *needles.first()?;
    let Some(at) = source.find(opener) else {
        return Some(first);
    };
    let line = source[..at].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = source[line..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let body = &source[at + opener.len()..];
    let block = body
        .find(&format!("\n{indent}}}"))
        .map_or(body, |end| &body[..end]);
    let mut last = None;
    for needle in needles {
        let found = block.find(needle);
        if found.is_none() || found <= last {
            return Some(needle);
        }
        last = found;
    }
    None
}

/// `BARE_CITE`: a path, neither anchored nor with a line.
pub static BARE_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(r"(?<![\w/.-])({})(?!:\d)", path_pattern()),
        1,
        true,
        RS,
    )
});

/// `GONE_CITE`: `` `path` @ REMOVED ``.
pub static GONE_CITE: LazyLock<Form> = LazyLock::new(|| {
    let mut form = Form::new(
        r"`((?:[\w.-]+/)+[\w.-]+\.rs)`(?:\s*(?://[/!]?|#!?|\*)?\s*)@\s*REMOVED",
        1,
        false,
        RS,
    );
    form.after = After::NotWord;
    form
});

/// `ABSENT_CITE`: `` `path` @ ABSENT `needle` ``.
pub static ABSENT_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(
            r"`({})`(?:\s*(?://[/!]?|#!?|\*)?\s*)@\s*ABSENT\s*`([^`\n]{{1,200}})`",
            path_pattern()
        ),
        2,
        false,
        RS,
    )
});

/// `ROOTLESS_LINE_CITE`.
pub static ROOTLESS_LINE_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(r"(?<![\w/.-])({}):(\d+)", rootless_pattern()),
        2,
        true,
        RS,
    )
});

/// `ROOTLESS_BARE_CITE`.
pub static ROOTLESS_BARE_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(r"(?<![\w/.-])({})(?!:\d)", rootless_pattern()),
        1,
        true,
        RS,
    )
});

/// `toml_decoded`: each TOML basic string's escapes replaced by the characters they stand for,
/// everything else (comments, literal strings, keys, the delimiters) as written.
pub fn toml_decoded(text: &str) -> String {
    let b = text.as_bytes();
    let n = b.len();
    let at = |i: usize, s: &str| b[i.min(n)..].starts_with(s.as_bytes());
    let find = |from: usize, s: &str| text[from.min(n)..].find(s).map(|i| i + from.min(n));
    let mut out = String::with_capacity(n);
    let mut i = 0;
    while i < n {
        match b[i] {
            b'#' => {
                let end = find(i, "\n").unwrap_or(n);
                out.push_str(&text[i..end]);
                i = end;
            }
            b'\'' => {
                let delim = if at(i, "'''") { "'''" } else { "'" };
                let end = find(i + delim.len(), delim).map_or(n, |e| e + delim.len());
                out.push_str(&text[i..end]);
                i = end;
            }
            b'"' => {
                let multi = at(i, "\"\"\"");
                let delim = if multi { "\"\"\"" } else { "\"" };
                out.push_str(delim);
                i += delim.len();
                while i < n && !at(i, delim) {
                    let ch = b[i];
                    if ch == b'\n' && !multi {
                        break;
                    }
                    if ch == b'\\' && i + 1 < n {
                        let esc = b[i + 1];
                        let simple = match esc {
                            b'b' => Some('\u{8}'),
                            b't' => Some('\t'),
                            b'n' => Some('\n'),
                            b'f' => Some('\u{c}'),
                            b'r' => Some('\r'),
                            b'"' => Some('"'),
                            b'\\' => Some('\\'),
                            _ => None,
                        };
                        if let Some(c) = simple {
                            out.push(c);
                            i += 2;
                            continue;
                        }
                        let width = match esc {
                            b'u' => 4,
                            b'U' => 8,
                            _ => 0,
                        };
                        let digits = &b[(i + 2).min(n)..(i + 2 + width).min(n)];
                        if width > 0
                            && digits.len() == width
                            && digits.iter().all(u8::is_ascii_hexdigit)
                        {
                            let hex = std::str::from_utf8(digits).expect("ASCII hex digits");
                            let code = u32::from_str_radix(hex, 16).expect("hex digits");
                            if code <= 0x10FFFF {
                                out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                                i += 2 + width;
                                continue;
                            }
                        }
                        if multi && b" \t\r\n".contains(&esc) {
                            i += 1;
                            while i < n && b" \t\r\n".contains(&b[i]) {
                                i += 1;
                            }
                            continue;
                        }
                    }
                    let len = text[i..].chars().next().map_or(1, char::len_utf8);
                    out.push_str(&text[i..i + len]);
                    i += len;
                }
                if multi {
                    while at(i, "\"\"\"\"") {
                        out.push('"');
                        i += 1;
                    }
                }
                if at(i, delim) {
                    out.push_str(delim);
                    i += delim.len();
                }
            }
            _ => {
                let len = text[i..].chars().next().map_or(1, char::len_utf8);
                out.push_str(&text[i..i + len]);
                i += len;
            }
        }
    }
    out
}

/// `PurePath(rel).suffix`.
pub fn suffix(rel: &str) -> &str {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => &name[i..],
        _ => "",
    }
}

/// `cited_text` of a file whose text `read_text` gives as `raw`: a TOML file's basic strings
/// decoded, every other file as written.
pub fn cited_text(rel: &str, raw: &str) -> String {
    let text = py::universal_newlines(raw);
    if suffix(rel) == ".toml" {
        toml_decoded(&text)
    } else {
        text
    }
}

/// A file as its citations are read: its path and its cited text.
#[derive(Clone, Debug)]
pub struct Cited {
    pub rel: String,
    pub text: String,
}

impl Cited {
    /// The file at `rel` whose `read_text` is `raw`.
    pub fn new(rel: &str, raw: &str) -> Cited {
        Cited {
            rel: rel.to_string(),
            text: cited_text(rel, raw),
        }
    }

    /// The file read from `bytes`, or none when its text holds no literal any form needs, which
    /// is a file every pass reads nothing from.
    pub fn of_bytes(rel: &str, bytes: &[u8]) -> Option<Cited> {
        let toml = suffix(rel) == ".toml";
        if !toml && !RELEVANT.is_match(bytes) {
            return None;
        }
        let cited = Cited::new(rel, &py::decode_replace(bytes));
        (!toml || RELEVANT.is_match(cited.text.as_bytes())).then_some(cited)
    }
}

/// The components of a path as `PurePosixPath` keeps them: no empty one, no `.`.
pub fn parts(path: &str) -> Vec<&str> {
    path.split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect()
}

/// `a / b` of two relative paths, as a relative path ("" for none).
fn rel_join(a: &str, b: &str) -> String {
    let mut all = parts(a);
    all.extend(parts(b));
    all.join("/")
}

/// `.as_posix()` of a relative path.
fn posix(rel: &str) -> String {
    if rel.is_empty() {
        ".".to_string()
    } else {
        rel.to_string()
    }
}

/// `str(PurePosixPath(path))`.
pub fn pathlib_str(path: &str) -> String {
    let lead = if path.starts_with("//") && !path.starts_with("///") {
        "//"
    } else if path.starts_with('/') {
        "/"
    } else {
        ""
    };
    let body = parts(path).join("/");
    if lead.is_empty() && body.is_empty() {
        ".".to_string()
    } else {
        format!("{lead}{body}")
    }
}

/// `str(PurePosixPath(path).parent)`.
pub fn pathlib_parent(path: &str) -> String {
    let path = pathlib_str(path);
    match path.rfind('/') {
        None => ".".to_string(),
        Some(i) if path[..i].chars().all(|c| c == '/') => path[..=i].to_string(),
        Some(i) => path[..i].to_string(),
    }
}

/// The pinned upstream checkout, and the places it is looked for: on the machine, in no tree.
pub const UPSTREAM: &str = "the pinned upstream checkout";

/// The prose files `--prose` names, read from the disk.
const PROSE: &str = "the prose files --prose names";

/// A text as `read_text(errors="replace")` gives it: lossy UTF-8, universal newlines.
pub fn read_text(up: Outside<'_>, path: &Path) -> Option<String> {
    up.read(path)
        .ok()
        .map(|bytes| py::universal_newlines(&py::decode_replace(&bytes)))
}

pub fn is_file(up: Outside<'_>, path: &Path) -> bool {
    up.metadata(path).is_ok_and(|m| m.is_file())
}

fn is_dir(up: Outside<'_>, path: &Path) -> bool {
    up.metadata(path).is_ok_and(|m| m.is_dir())
}

fn lexists(up: Outside<'_>, path: &Path) -> bool {
    up.symlink_metadata(path).is_ok()
}

/// A pinned upstream checkout: walked once for the directories `glob("**/...")` visits, each
/// file read at most once.
pub struct Pin {
    root: PathBuf,
    shown: String,
    dirs: OnceLock<Vec<String>>,
    texts: Mutex<HashMap<String, Arc<str>>>,
    /// What records each read of the checkout, an answer held from an earlier read included.
    tracer: Tracer,
    /// The name the reads are recorded under.
    what: &'static str,
}

impl Pin {
    /// The checkout at `path`, shown as `str(Path(path))`, its reads recorded by `tracer` as
    /// reads of `what`.
    pub fn at(path: &str, tracer: &Tracer, what: &'static str) -> Pin {
        let shown = pathlib_str(path);
        Pin {
            root: PathBuf::from(&shown),
            shown,
            dirs: OnceLock::new(),
            texts: Mutex::new(HashMap::new()),
            tracer: tracer.clone(),
            what,
        }
    }

    fn reader(&self) -> Outside<'_> {
        self.tracer.outside(self.what)
    }

    /// `str(ref)`.
    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// `ref / rel`.
    fn path(&self, rel: &str) -> PathBuf {
        let rel = parts(rel).join("/");
        if rel.is_empty() {
            self.root.clone()
        } else {
            self.root.join(rel)
        }
    }

    /// `(ref / rel).is_file()`.
    pub fn is_file(&self, rel: &str) -> bool {
        is_file(self.reader(), &self.path(rel))
    }

    /// `(ref / rel).is_dir()`.
    pub fn is_dir(&self, rel: &str) -> bool {
        is_dir(self.reader(), &self.path(rel))
    }

    /// The checkout's files, read once per process ([`wz_corpus::Corpus::external`]); each run
    /// that asks records the read.
    pub fn tree(&self) -> Result<Arc<wz_corpus::Corpus>, String> {
        self.reader().tree(&self.root).map_err(|e| e.to_string())
    }

    /// `(ref / rel).read_text(errors="replace")`.
    pub fn text(&self, rel: &str) -> Arc<str> {
        let key = parts(rel).join("/");
        let up = self.reader();
        let mut texts = self.texts.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(text) = texts.get(&key) {
            up.note();
            return Arc::clone(text);
        }
        let text: Arc<str> = read_text(up, &self.path(&key)).unwrap_or_default().into();
        texts.insert(key, Arc::clone(&text));
        text
    }

    /// The number of lines `str.splitlines` finds in the file.
    pub fn nlines(&self, rel: &str) -> usize {
        py::splitlines(&self.text(rel)).len()
    }

    /// The directories `glob("**/...")` starts from, relative ("" for the root), in its order.
    fn dirs(&self) -> &[String] {
        let up = self.reader();
        up.note();
        self.dirs.get_or_init(|| {
            let mut out = vec![String::new()];
            if is_dir(up, &self.root) {
                walk(up, &self.root, "", &mut out);
            }
            out
        })
    }

    /// `[p.relative_to(ref).as_posix() for p in ref.glob("**/" + path)]`, `path` a pattern of no
    /// wildcard.
    pub fn glob(&self, path: &str) -> Vec<String> {
        let comps = parts(path);
        let mut hits = Vec::new();
        if comps.is_empty() {
            return hits;
        }
        let up = self.reader();
        for dir in self.dirs() {
            let mut cur = dir.clone();
            let mut found = true;
            for (i, comp) in comps.iter().enumerate() {
                let next = if cur.is_empty() {
                    comp.to_string()
                } else {
                    format!("{cur}/{comp}")
                };
                if *comp != ".." {
                    let at = self.root.join(&next);
                    let last = i + 1 == comps.len();
                    if !lexists(up, &at) || (!last && !is_dir(up, &at)) {
                        found = false;
                        break;
                    }
                }
                cur = next;
            }
            if found {
                hits.push(cur);
            }
        }
        hits
    }

    /// The names of the root's directories that are not hidden.
    pub fn top_dirs(&self) -> BTreeSet<String> {
        let up = self.reader();
        let Ok(entries) = up.read_dir(&self.root) else {
            return BTreeSet::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| is_dir(up, &entry.path()))
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| !name.starts_with('.'))
            .collect()
    }
}

/// `Path.walk(follow_symlinks=False)` as `glob("**")` takes it: each directory's subdirectories,
/// in the order the directory lists them, when the walk reaches it, depth first.
fn walk(up: Outside<'_>, root: &Path, rel: &str, out: &mut Vec<String>) {
    let dir = if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let Ok(entries) = up.read_dir(dir) else {
        return;
    };
    let kids: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            }
        })
        .collect();
    out.extend(kids.iter().cloned());
    for kid in &kids {
        walk(up, root, kid, out);
    }
}

/// `int(digits)` of a `\d+` match, as the decimal Python prints it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PyInt(String);

impl PyInt {
    pub fn parse(digits: &str) -> PyInt {
        let value: String = digits
            .chars()
            .map(|c| char::from(b'0' + digit_value(c)))
            .collect();
        let value = value.trim_start_matches('0');
        PyInt(if value.is_empty() { "0" } else { value }.to_string())
    }

    /// Whether the number is greater than `n`.
    pub fn exceeds(&self, n: usize) -> bool {
        let n = n.to_string();
        self.0.len() > n.len() || (self.0.len() == n.len() && self.0 > n)
    }
}

impl std::fmt::Display for PyInt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The value of a decimal digit of any script: Unicode places each script's digits zero to nine
/// in a row, so it is the distance from the start of the run, modulo ten.
fn digit_value(c: char) -> u8 {
    static DECIMAL: LazyLock<Re> = LazyLock::new(|| Re::new(r"\d", pyre::NONE));
    if let Some(d) = c.to_digit(10) {
        return d as u8;
    }
    let decimal = |c: char| {
        let mut buf = [0u8; 4];
        DECIMAL.fullmatch(c.encode_utf8(&mut buf)).is_some()
    };
    let mut start = c as u32;
    while let Some(prev) = start.checked_sub(1).and_then(char::from_u32) {
        if !decimal(prev) {
            break;
        }
        start -= 1;
    }
    ((c as u32 - start) % 10) as u8
}

/// What `scan` counts, one bucket per field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub anchored: usize,
    pub line: usize,
    pub bare: usize,
    pub rootless_line: usize,
    pub rootless_bare: usize,
    pub rootless_stale_line: usize,
    pub gone: usize,
    pub absent: usize,
}

impl Counts {
    pub fn add(&mut self, other: &Counts) {
        self.anchored += other.anchored;
        self.line += other.line;
        self.bare += other.bare;
        self.rootless_line += other.rootless_line;
        self.rootless_bare += other.rootless_bare;
        self.rootless_stale_line += other.rootless_stale_line;
        self.gone += other.gone;
        self.absent += other.absent;
    }

    /// The dict's `repr`.
    pub fn repr(&self) -> String {
        format!(
            "{{'anchored': {}, 'line': {}, 'bare': {}, 'rootless_line': {}, 'rootless_bare': {}, \
             'rootless_stale_line': {}, 'gone': {}, 'absent': {}}}",
            self.anchored,
            self.line,
            self.bare,
            self.rootless_line,
            self.rootless_bare,
            self.rootless_stale_line,
            self.gone,
            self.absent
        )
    }
}

/// One citation that does not hold, in the file `where_`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub where_: String,
    pub detail: String,
    /// The line the citation begins on, where the scan that found it reads lines.
    pub line: Option<usize>,
}

impl Finding {
    pub fn new(where_: &str, detail: String) -> Finding {
        Finding {
            where_: where_.to_string(),
            detail,
            line: None,
        }
    }

    pub fn at(where_: &str, line: usize, detail: String) -> Finding {
        Finding {
            line: Some(line),
            ..Finding::new(where_, detail)
        }
    }

    /// The named tuple's `repr`.
    pub fn repr(&self) -> String {
        format!(
            "Finding(where={}, detail={})",
            py::py_repr_str(&self.where_),
            py::py_repr_str(&self.detail)
        )
    }
}

/// Each declared segment's directories at the pin, relative ("" for the root), sorted.
pub type RootlessLoc = BTreeMap<String, Vec<String>>;

/// What `scan_file` reads of one file.
pub struct Scanned {
    pub counts: Counts,
    pub findings: Vec<Finding>,
    /// Each citation with no anchor, as it is written, and the line it begins on.
    pub unanchored: Vec<(usize, String)>,
}

/// The line of `text` that the byte `at` of `blanked` is on: `blanked` is `text` with spans
/// blanked (`blank_spans`), which keeps the number of its characters and not of its bytes or lines.
fn line_at(text: &str, blanked: &str, at: usize) -> usize {
    let before = blanked[..at].chars().count();
    1 + text.chars().take(before).filter(|c| *c == '\n').count()
}

pub fn scan_file(
    rel: &str,
    text: &str,
    pin: Option<&Pin>,
    rootless_loc: Option<&RootlessLoc>,
) -> Scanned {
    let whole = text;
    let mut counts = Counts::default();
    let mut findings = Vec::new();
    let mut unanchored = Vec::new();
    let resolving = pin.zip(rootless_loc);

    let gone = GONE_CITE.finditer(text);
    for m in &gone {
        let line = || line_at(whole, text, m.start);
        counts.gone += 1;
        let path = m.g(1);
        let Some((pin, _)) = resolving else {
            continue;
        };
        if let Some(hit) = pin.glob(path).first() {
            findings.push(Finding::at(
                rel,
                line(),
                format!(
                    "`{path}` is marked @ REMOVED, but the pin HAS it at `{hit}`. The sentence \
                     asserts an absence that is no longer true -- upstream brought the path back, \
                     so re-read the claim (it is now an ordinary citation, or it is wrong)"
                ),
            ));
        }
    }
    let text = blank_spans(text, &gone);

    let absent = ABSENT_CITE.finditer(&text);
    for m in &absent {
        let line = || line_at(whole, &text, m.start);
        counts.absent += 1;
        let (path, needle) = (m.g(1), m.g(2));
        let Some((pin, _)) = resolving else {
            continue;
        };
        if !pin.is_file(path) {
            findings.push(Finding::at(
                rel,
                line(),
                format!(
                    "`{path}` is marked @ ABSENT, but the pin has no such file at all. That claim \
                     is about a path which is GONE, and the marker for it is @ REMOVED -- this one \
                     asserts that a file WHICH EXISTS no longer carries a needle"
                ),
            ));
        } else if pin.text(path).contains(needle) {
            findings.push(Finding::at(
                rel,
                line(),
                format!(
                    "`{needle}` is BACK in `{path}` at the pin, so the sentence asserting its \
                     absence has stopped being true. A residual withdrawn because upstream dropped \
                     this is live again -- re-read the claim, do not delete the marker"
                ),
            ));
        }
    }
    let text = blank_spans(&text, &absent);

    let anchored = ANCHOR_CITE.finditer(&text);
    for m in &anchored {
        let line = || line_at(whole, &text, m.start);
        counts.anchored += 1;
        let (path, needle) = (m.g(1), m.g(2));
        let Some(pin) = pin else {
            continue;
        };
        if !pin.is_file(path) {
            findings.push(Finding::at(
                rel,
                line(),
                format!("anchor cites `{path}`, which does not exist at the pin"),
            ));
        } else if !pin.text(path).contains(needle) {
            findings.push(Finding::at(
                rel,
                line(),
                format!("anchor `{needle}` does not occur in `{path}` at the pin"),
            ));
        } else if let Some(late) =
            out_of_order(&pin.text(path), needle, &then_needles(&text[m.end..]))
        {
            findings.push(Finding::new(
                rel,
                format!(
                    "`{late}` does not come in the order the sentence says in the block \
                     `{needle}` opens in `{path}` at the pin: upstream moved it, so what stands on \
                     the order is to be read again"
                ),
            ));
        }
    }
    let rest = blank_spans(&text, &anchored);

    for m in LINE_CITE.finditer(&rest) {
        let line = line_at(whole, &rest, m.start);
        counts.line += 1;
        let (path, n) = (m.g(1), PyInt::parse(m.g(2)));
        unanchored.push((line, format!("{path}:{n}")));
        let Some(pin) = pin else {
            continue;
        };
        if !pin.is_file(path) {
            findings.push(Finding::at(
                rel,
                line,
                format!("`{path}:{n}` names a file that is gone at the pin"),
            ));
        } else if n.exceeds(pin.nlines(path)) {
            findings.push(Finding::at(
                rel,
                line,
                format!(
                    "`{path}:{n}` is past the end of that file ({} lines) at the pin",
                    pin.nlines(path)
                ),
            ));
        }
    }
    for m in ROOTLESS_LINE_CITE.finditer(&rest) {
        let line = line_at(whole, &rest, m.start);
        counts.rootless_line += 1;
        let n = PyInt::parse(m.g(2));
        unanchored.push((line, format!("{}:{n}", m.g(1))));
        let (got, stale) = rootless_finding(rel, line, m.g(1), Some(&n), resolving);
        findings.extend(got);
        counts.rootless_stale_line += stale;
    }
    let without_lines = ROOTLESS_LINE_CITE.blank(&LINE_CITE.blank(&rest));
    for m in BARE_CITE.finditer(&without_lines) {
        let line = line_at(whole, &without_lines, m.start);
        counts.bare += 1;
        let path = m.g(1);
        unanchored.push((line, path.to_string()));
        if pin.is_some_and(|pin| !pin.is_file(path)) {
            findings.push(Finding::at(
                rel,
                line,
                format!("`{path}` names a file that is gone at the pin"),
            ));
        }
    }
    for m in ROOTLESS_BARE_CITE.finditer(&without_lines) {
        let line = line_at(whole, &without_lines, m.start);
        counts.rootless_bare += 1;
        unanchored.push((line, m.g(1).to_string()));
        let (got, _) = rootless_finding(rel, line, m.g(1), None, resolving);
        findings.extend(got);
    }
    Scanned {
        counts,
        findings,
        unanchored,
    }
}

/// `_rootless_finding`: resolve one root-less citation; its findings and whether its line is
/// stale (1) or not (0).
fn rootless_finding(
    rel: &str,
    line: usize,
    path: &str,
    n: Option<&PyInt>,
    resolving: Option<(&Pin, &RootlessLoc)>,
) -> (Vec<Finding>, usize) {
    let Some((pin, loc)) = resolving else {
        return (Vec::new(), 0);
    };
    let seg = path.split('/').next().unwrap_or(path);
    let bases: &[String] = loc.get(seg).map_or(&[][..], Vec::as_slice);
    let shown = match n {
        Some(n) => format!("`{path}`:{n}"),
        None => format!("`{path}`"),
    };
    let hits: Vec<&String> = bases
        .iter()
        .filter(|base| pin.is_file(&rel_join(base, path)))
        .collect();
    if hits.len() > 1 {
        let where_: Vec<String> = hits.iter().map(|h| format!("`{}`", posix(h))).collect();
        return (
            vec![Finding::at(
                rel,
                line,
                format!(
                    "{shown} is root-less and the pin carries that file under {} of `{seg}/`'s \
                     directories ({}), so this citation does not say which one it means. Write it \
                     with its root, in the `path` @ `needle` form",
                    hits.len(),
                    where_.join(", ")
                ),
            )],
            0,
        );
    }
    let Some(hit) = hits.first() else {
        if bases.is_empty() {
            return (
                vec![Finding::at(
                    rel,
                    line,
                    format!(
                        "{shown} is root-less under declared segment `{seg}/`, which is not a \
                         directory at the pin at all -- the declaration has no subject there and \
                         nothing can resolve under it"
                    ),
                )],
                0,
            );
        }
        let tried: Vec<String> = bases.iter().map(|b| format!("`{}`", posix(b))).collect();
        return (
            vec![Finding::at(
                rel,
                line,
                format!(
                    "{shown} is root-less and exists under none of `{seg}/`'s {} director{} at \
                     the pin ({})",
                    bases.len(),
                    if bases.len() == 1 { "y" } else { "ies" },
                    tried.join(", ")
                ),
            )],
            0,
        );
    };
    let full = rel_join(hit, path);
    match n {
        Some(n) if n.exceeds(pin.nlines(&full)) => (Vec::new(), 1),
        _ => (Vec::new(), 0),
    }
}

/// `rootless_locations`: every directory the pin gives each declared segment.
pub fn rootless_locations(pin: &Pin) -> RootlessLoc {
    let mut out = RootlessLoc::new();
    for seg in ROOTLESS_SEGMENTS {
        let mut bases: Vec<String> = pin
            .dirs()
            .iter()
            .filter(|dir| {
                let at = pin.root.join(rel_join(dir, seg));
                lexists(pin.reader(), &at) && is_dir(pin.reader(), &at)
            })
            .cloned()
            .collect();
        bases.sort_by(|a, b| a.split('/').cmp(b.split('/')));
        bases.dedup();
        out.insert(seg.to_string(), bases);
    }
    out
}

pub fn env(tracer: &Tracer, name: &str) -> Option<String> {
    tracer
        .var_os(name)
        .map(|v| v.to_string_lossy().into_owned())
}

/// `os.path.expanduser` of `~` and `~/...` from `HOME`.
pub fn expanduser(tracer: &Tracer, path: &str) -> String {
    let Some(rest) = path
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
    else {
        return path.to_string();
    };
    match env(tracer, "HOME") {
        Some(home) => {
            let joined = format!("{}{rest}", home.trim_end_matches('/'));
            if joined.is_empty() {
                "/".to_string()
            } else {
                joined
            }
        }
        None => path.to_string(),
    }
}

/// `a / b` of a path and a relative path, as pathlib writes it.
pub fn join_path(a: &str, b: &str) -> String {
    if a.ends_with('/') {
        pathlib_str(&format!("{a}{b}"))
    } else {
        pathlib_str(&format!("{a}/{b}"))
    }
}

/// `Path(os.environ.get("HOME", "~"))`, before `expanduser`.
fn home_raw(tracer: &Tracer) -> String {
    pathlib_str(&env(tracer, "HOME").unwrap_or_else(|| "~".to_string()))
}

/// The directories under `dir` that `glob` lists for a wildcard: not hidden, a directory
/// (following a link), named as `keep` accepts; in the directory's order.
fn glob_dirs(up: Outside<'_>, dir: &str, keep: impl Fn(&str) -> bool) -> Vec<String> {
    let Ok(entries) = up.read_dir(if dir.is_empty() { "." } else { dir }) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| is_dir(up, &entry.path()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.') && keep(name))
        .collect()
}

/// The places the pinned zenoh manifest is looked for (`upstream_feature_census.upstream_anchors`,
/// its manifests), in order; an error is the `ValueError` of a relative `WZ_ARTIFACT_ROOT`.
fn manifest_candidates(
    tracer: &Tracer,
    checkout: &Path,
    version: &str,
) -> Result<Vec<String>, String> {
    let up = tracer.outside(UPSTREAM);
    let env = |name: &str| env(tracer, name);
    let mut out = Vec::new();
    if let Some(explicit) = env("ZENOHD_SRC").filter(|v| !v.is_empty()) {
        out.push(join_path(&pathlib_str(&explicit), "zenoh/Cargo.toml"));
    }
    let artifact_root = match env("WZ_ARTIFACT_ROOT").filter(|v| !v.is_empty()) {
        None => checkout.to_string_lossy().into_owned(),
        Some(value) if value.starts_with('/') => py::normpath(&value),
        Some(value) => {
            return Err(format!(
                "ValueError: WZ_ARTIFACT_ROOT must be an absolute path, got {}",
                py::py_repr_str(&value)
            ))
        }
    };
    out.push(join_path(
        &artifact_root,
        "target/zenohd-build/zenoh-src/zenoh/Cargo.toml",
    ));
    let store = match env("WZ_ORACLE_STORE").filter(|v| !v.is_empty()) {
        Some(store) => pathlib_str(&store),
        None => {
            let cache = env("XDG_CACHE_HOME")
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| join_path(&home_raw(tracer), ".cache"));
            join_path(
                &pathlib_str(&expanduser(tracer, &pathlib_str(&cache))),
                "watching-zenoh/oracles",
            )
        }
    };
    out.push(join_path(
        &store,
        &format!("zenohd/{version}/src/zenoh/Cargo.toml"),
    ));
    let home = pathlib_str(&expanduser(tracer, &home_raw(tracer)));
    let checkouts = join_path(&home, ".cargo/git/checkouts");
    let mut found = Vec::new();
    for repo in glob_dirs(up, &checkouts, |name| name.starts_with("zenoh-")) {
        let repo = join_path(&checkouts, &repo);
        for rev in glob_dirs(up, &repo, |_| true) {
            let crate_dir = join_path(&repo, &format!("{rev}/zenoh"));
            if is_dir(up, Path::new(&crate_dir))
                && lexists(up, &Path::new(&crate_dir).join("Cargo.toml"))
            {
                found.push(format!("{crate_dir}/Cargo.toml"));
            }
        }
    }
    found.sort();
    out.extend(found);
    let cargo_home = match env("CARGO_HOME") {
        Some(cargo_home) => pathlib_str(&cargo_home),
        None => join_path(&home, ".cargo"),
    };
    let registry = join_path(&cargo_home, "registry/src");
    let mut found = Vec::new();
    for index in glob_dirs(up, &registry, |_| true) {
        let crate_dir = join_path(&registry, &format!("{index}/zenoh-{version}"));
        if is_dir(up, Path::new(&crate_dir))
            && lexists(up, &Path::new(&crate_dir).join("Cargo.toml"))
        {
            found.push(format!("{crate_dir}/Cargo.toml"));
        }
    }
    found.sort();
    out.extend(found);
    Ok(out)
}

/// `checkout_at_pin`: whether the checkout at `root` declares version `want` (the `zenoh`
/// crate's manifest, else the workspace's).
pub fn checkout_at_pin(up: Outside<'_>, root: &str, want: &str) -> bool {
    static VERSION: LazyLock<Re> =
        LazyLock::new(|| Re::new(r#"^version\s*=\s*"([^"]+)""#, pyre::M));
    let root = Path::new(root);
    for manifest in [
        root.join("zenoh").join("Cargo.toml"),
        root.join("Cargo.toml"),
    ] {
        if !is_file(up, &manifest) {
            continue;
        }
        let text = read_text(up, &manifest).unwrap_or_default();
        if VERSION.search(&text).is_some_and(|m| m.g(1) == want) {
            return true;
        }
    }
    false
}

/// `upstream_root`: the first candidate checkout that holds the protocol crate and declares the
/// pinned version; none when none does.
pub fn upstream_root(
    tracer: &Tracer,
    checkout: &Path,
    version: &str,
) -> Result<Option<Pin>, String> {
    let up = tracer.outside(UPSTREAM);
    for manifest in manifest_candidates(tracer, checkout, version)? {
        if !is_file(up, Path::new(&manifest)) {
            continue;
        }
        let root = pathlib_parent(&pathlib_parent(&manifest));
        let protocol = Path::new(&root)
            .join("commons")
            .join("zenoh-protocol")
            .join("src")
            .join("lib.rs");
        if !is_file(up, &protocol) {
            continue;
        }
        if checkout_at_pin(up, &root, version) {
            return Ok(Some(Pin::at(&root, tracer, UPSTREAM)));
        }
    }
    Ok(None)
}

/// `upstream_feature_census.UPSTREAM_VERSION`, read from the tree.
pub fn upstream_version(corpus: &Corpus) -> Option<String> {
    static LINE: LazyLock<Re> =
        LazyLock::new(|| Re::new(r#"^UPSTREAM_VERSION\s*=\s*"([^"]*)""#, pyre::M));
    let text = corpus
        .text("scripts/lib/upstream_feature_census.py")
        .ok()??;
    LINE.search(text).map(|m| m.g(1).to_string())
}

/// The pinned checkout of the tree `of` names, or none.
pub fn pinned(of: &Of) -> Result<Option<Pin>, String> {
    let checkout = of
        .tracer
        .outside(LOCATION)
        .canonicalize(of.root)
        .unwrap_or_else(|_| of.root.to_path_buf());
    let corpus = (of.corpus)().ok();
    match corpus.and_then(upstream_version) {
        Some(version) => upstream_root(of.tracer, &checkout, &version),
        None => Ok(None),
    }
}

/// `check_prose`: a round's own prose, graded before it is appended to the ledger.
pub fn check_prose(of: &Of, paths: &[String]) -> Report {
    let mut report = Report::default();
    if paths.is_empty() {
        report.err("ledger-citation: FAIL -- no prose file given");
        report.err("  A gate that scanned nothing must not report green.");
        report.code = 1;
        return report;
    }
    let mut files = Vec::new();
    let mut missing = Vec::new();
    let prose = of.tracer.outside(PROSE);
    for given in paths {
        match prose.canonicalize(given) {
            Ok(resolved) if prose.is_file(&resolved) => files.push((given, resolved)),
            _ => missing.push(given),
        }
    }
    if !missing.is_empty() {
        for name in missing {
            report.err(format!("ledger-citation: FAIL -- {name} is not readable"));
        }
        report.code = 1;
        return report;
    }
    let pin = match pinned(of) {
        Ok(Some(pin)) => pin,
        Ok(None) => {
            report.err(
                "ledger-citation: SKIP -- no pinned checkout on this machine, so the form arm \
                 alone would pass a citation naming nothing",
            );
            return report;
        }
        Err(message) => return Report::refused(message),
    };
    let cited: Vec<Cited> = files
        .iter()
        .filter_map(|(given, path)| Cited::of_bytes(given, &prose.read(path).ok()?))
        .collect();
    graded_prose(files.len(), &cited, &pin)
}

/// The report of the prose files `cited`, `named` of them given: each citation it refuses is one
/// line, `<file as it was given>:<line>: <why>`.
pub fn graded_prose(named: usize, cited: &[Cited], pin: &Pin) -> Report {
    let mut report = Report::default();
    let loc = rootless_locations(pin);
    let mut counts = Counts::default();
    let mut refused = Vec::new();
    for file in cited {
        let scanned = scan_file(&file.rel, &file.text, Some(pin), Some(&loc));
        counts.add(&scanned.counts);
        let unanchored = scanned
            .unanchored
            .into_iter()
            .map(|(line, cite)| (line, format!("`{cite}` is not anchored")));
        let resolved = scanned
            .findings
            .into_iter()
            .map(|f| (f.line.unwrap_or(1), f.detail));
        let mut of_file: Vec<(usize, String)> = unanchored.chain(resolved).collect();
        of_file.sort();
        refused.extend(
            of_file
                .into_iter()
                .map(|(line, why)| format!("{}:{line}: {why}", file.rel)),
        );
    }
    report.out(format!(
        "ledger-citation: {named} prose file(s), {} anchored, {} bare, {} line-form, {}/{} root-less \
         bare/line, {} @ REMOVED, {} @ ABSENT",
        counts.anchored,
        counts.bare,
        counts.line,
        counts.rootless_bare,
        counts.rootless_line,
        counts.gone,
        counts.absent
    ));
    if refused.is_empty() {
        return report;
    }
    report.err(
        "ledger-citation: FAIL -- upstream citation(s) of this prose do not hold, and a changelog \
         entry FREEZES on append:",
    );
    for line in &refused {
        report.err(format!("  - {line}"));
    }
    report.err(
        "  Write each as `path` @ `needle`, BOTH halves backticked and on ONE line. The \
         anchor's leader set is // /// //! # #! * and a markdown '- ' bullet is not in it, so \
         a citation wrapped across two bullets is silently demoted to bare.",
    );
    report.code = 1;
    report
}
