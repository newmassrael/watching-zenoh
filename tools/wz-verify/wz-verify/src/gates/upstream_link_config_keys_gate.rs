// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `upstream-link-config-keys`: every locator config key an upstream link crate declares or
//! consumes is read by wz or named in its atom's reason, and every socket wz makes reaches the
//! options seam.
//!
//! The gate Layers C0 and Z of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh upstream_link_config_keys_gate`. It is the port of the script of the same
//! name, whose output it gave byte for byte; that script is deleted, and the rule is this file's.
//! The key half reads the pinned upstream checkout ([`cite::pinned`], the anchor gate's resolver)
//! as `Corpus::external`; the path half reads wz's own sources.
//!
//! # The rule
//!
//! Every locator config key an upstream link crate declares or consumes is read by wz or named in
//! its atom's reason, and every socket wz makes reaches the options seam. The key half reads the
//! `pub mod config` blocks and the consumers of the zenoh link crates at the pin, and with
//! `--require` an absent pin fails; the path half reads wz's own sources for sockets made past the
//! seam.
//!
//! # Differences from the script
//!
//! 1. The wz files are the tracked `crates/**/*.rs` (README, case 12); Python walks the disk.
//! 2. The upstream checkout is its tracked files when it is a checkout's top level
//!    (`Corpus::external`); Python walks the disk, so an untracked `.rs` file there is read by
//!    Python only.
//! 3. The path half reads each file with comments and literal bodies blanked in place by the
//!    language's lexer (`SourceFile::stripped`); Python's `strip_comments` removes a comment's
//!    text and keeps its line breaks. Lines agree, and no value the gate prints is a column.
//! 4. `Commons.consts` is filled in path order; Python fills it in the order the disk lists the
//!    files, so a constant declared under one name in two commons files keeps the value of
//!    whichever file Python reads last.
//! 5. A commons module file the import graph names that is not there reads as empty; Python dies
//!    on it.
//! 6. A store entry whose reason is not a string reads as an empty reason; Python dies on it (a
//!    store that is not there or holds no `inventory_entries` mapping fails both, exit 1).
//! 7. zenoh-pico's config header is read from the submodule's own HEAD (`Corpus::submodule`);
//!    Python reads the file of the work tree.
//! 8. A selftest failure prints Rust's rendering of the values it compared; the verdicts and the
//!    line a passing selftest prints are the script's.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Caps, Re};
use wz_corpus::{py, Corpus, Literals, SourceFile};

use crate::gate::{prog, Context, Docstring, Gate, Origin, Reads, Report};
use crate::gates::upstream_citation_anchor_gate as cite;
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[
        "CARGO_HOME",
        "HOME",
        "WZ_ARTIFACT_ROOT",
        "WZ_ORACLE_STORE",
        "XDG_CACHE_HOME",
        "ZENOHD_SRC",
    ],
    outside: &[
        "the checkout of vendor/zenoh-pico",
        "the location of the tree",
        "the pinned upstream checkout",
    ],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// The atomic store, read (never written) for the inventory reasons.
const STORE: &str = "docs/.atomic/workspace.atomic.json";

/// An upstream link-crate directory suffix and the wz atom that owns the scheme.
const ATOM_FOR_SCHEME: [(&str, &str); 10] = [
    ("quic", "transport-link-quic"),
    ("quic-datagram", "transport-link-quic-datagram"),
    ("serial", "transport-link-serial"),
    ("tcp", "transport-link-tcp"),
    ("tls", "transport-link-tls"),
    ("udp", "transport-link-udp"),
    ("unixpipe", "transport-link-unixpipe"),
    ("unixsock-stream", "transport-link-unixsock"),
    ("vsock", "transport-link-vsock"),
    ("ws", "transport-link-ws"),
];

/// The upstream directory of the link crates.
const LINKS: &str = "io/zenoh-links";
/// The upstream source directory of `zenoh-link-commons`.
const COMMONS_SRC: &str = "io/zenoh-link-commons/src";

/// zenoh-pico's config option macros are in the vendored header this tree builds: the submodule
/// it is in, and the header below it. The script's `PICO_CONFIG_HEADER` is the two joined.
const PICO_SUBMODULE: &str = "vendor/zenoh-pico";
const PICO_HEADER_IN_SUBMODULE: &str = "include/zenoh-pico/config.h.in";

/// wz's zenoh-config reader, whose `HONOURED_CONFIG_KEYS` is the SSOT that reader tests.
const ZENOH_CONFIG_RS: &str = crate::pylib::config_reader_source::ZENOH_CONFIG_RS;

const SEAM_TRAIT: &str = "SocketOptionTarget";
/// Constructors of sockets the seam cannot configure, or cannot configure before they bind.
const WRAPPER_TYPES: [&str; 3] = ["TcpStream", "TcpListener", "Socket"];
const SEAM_EXEMPT: &str = "LINK-SOCKET-SEAM-NOT-APPLICABLE";
/// Below this the reader stopped matching the tree.
const MIN_SEAM_PATHS: usize = 4;

fn re(pattern: &str) -> Re {
    Re::new(pattern, pyre::NONE)
}

static CONFIG_MOD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^pub mod config \{\n(.*?)^\}", pyre::MS));
static CONFIG_KEY: LazyLock<Re> =
    LazyLock::new(|| re(r#"pub const [A-Z0-9_]+: &str = "([^"]+)"\s*;"#));
static WZ_KEY_DECL: LazyLock<Re> =
    LazyLock::new(|| re(r#"const ([A-Z0-9_]+): &str = "([^"]+)"\s*;"#));
static IMPL_TAG: LazyLock<Re> = LazyLock::new(|| re(r"^\s*([A-Z-]+)"));
static COMMONS_CONST: LazyLock<Re> =
    LazyLock::new(|| re(r#"pub const ([A-Z0-9_]+): &str = "([^"]+)"\s*;"#));
static USE_STMT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\buse\s+(zenoh_link_commons|crate|super)::(.*?);", pyre::S));
static INSPECT_SECTION: LazyLock<Re> =
    LazyLock::new(|| re(r"config\s*\.\s*transport\(\)\s*\.\s*link\(\)\s*\.\s*([a-z_]+)\(\)"));
static GETTER: LazyLock<Re> = LazyLock::new(|| re(r"\bc\s*\.\s*([a-z0-9_]+)\(\)"));
static LINE_COMMENT: LazyLock<Re> = LazyLock::new(|| re(r"//[^\n]*"));
static PUB_USE_GLOB: LazyLock<Re> = LazyLock::new(|| re(r"pub use\s+([a-z_]+)::\*"));
static INSPECT_FN: LazyLock<Re> = LazyLock::new(|| re(r"fn inspect_config\b"));
static QUIC_BUILDER_CHAIN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"Quic(?:Client|Server)Builder::new\((.*?)\.await", pyre::S));
static PICO_MACRO: LazyLock<Re> = LazyLock::new(|| re(r"#define\s+(Z_CONFIG_[A-Z0-9_]+_KEY)\b"));
static PICO_NAMED: LazyLock<Re> = LazyLock::new(|| re(r"\b(Z_CONFIG_[A-Z0-9_]+_KEY)\b"));
static CONST_DECL_SITE: LazyLock<Re> = LazyLock::new(|| re(r"\bconst\s+([A-Z][A-Z0-9_]*)\s*:"));
static UPPER_IDENT: LazyLock<Re> = LazyLock::new(|| re(r"\b[A-Z][A-Z0-9_]*\b"));
static HONOURED: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"pub const HONOURED_CONFIG_KEYS: &\[&str\] = &\[(.*?)\];",
        pyre::S,
    )
});
static QUOTED: LazyLock<Re> = LazyLock::new(|| re(r#""([^"]+)""#));

static SEAM_EXEMPT_CLAIM: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &(r"^\s*(?://[/!]?|\*)\s*".to_string() + &pyre::escape(SEAM_EXEMPT) + r"\b"),
        pyre::M,
    )
});
static SEAM_FN: LazyLock<Re> = LazyLock::new(|| re(r"\bfn\s+(?P<name>\w+)\s*(?:<[^{;]*?>)?\s*\("));
static SEAM_CALL: LazyLock<Re> = LazyLock::new(|| re(r"\b(\w+)\s*\("));
static ATTR_OPEN: LazyLock<Re> =
    LazyLock::new(|| re(r"#\[\s*(?:cfg\s*\(|test\s*\]|tokio::test\b)"));
static ATTR_MORE: LazyLock<Re> = LazyLock::new(|| re(r"\s*#\[[^\]]*\]"));
static USE_ITEM: LazyLock<Re> = LazyLock::new(|| re(r"\s*(?:pub(?:\([^)]*\))?\s+)?use\b"));
static CFG_CALL: LazyLock<Re> = LazyLock::new(|| Re::new(r"(all|any|not)\s*\((.*)\)", pyre::S));
static TRAIT_DECL: LazyLock<Re> = LazyLock::new(|| re(&format!(r"\btrait\s+{SEAM_TRAIT}\b")));
static TRAIT_OPEN: LazyLock<Re> =
    LazyLock::new(|| re(&format!(r"\btrait\s+{SEAM_TRAIT}\b[^{{]*\{{")));
static IMPL_FOR: LazyLock<Re> =
    LazyLock::new(|| re(&format!(r"\bimpl\s+{SEAM_TRAIT}\s+for\s+([\w:]+)[^{{]*\{{")));

/// The wz atom of an upstream scheme.
fn atom_for(scheme: &str) -> Option<&'static str> {
    ATOM_FOR_SCHEME
        .iter()
        .find(|(s, _)| *s == scheme)
        .map(|(_, atom)| *atom)
}

/// `re.match(text, pos)`: a match that starts at `pos`, which a search from `pos` finds first when
/// there is one.
fn match_at<'t>(pattern: &Re, text: &'t str, pos: usize) -> Option<Caps<'t>> {
    pattern
        .search_in(text, pos, text.len())
        .filter(|m| m.start() == pos)
}

/// `pattern.finditer(text, pos, endpos)` of a pattern that never matches empty.
fn finditer_in<'t>(pattern: &Re, text: &'t str, pos: usize, endpos: usize) -> Vec<Caps<'t>> {
    let mut out = Vec::new();
    let mut at = pos;
    while at <= endpos {
        let Some(m) = pattern.search_in(text, at, endpos) else {
            break;
        };
        at = if m.end() > m.start() {
            m.end()
        } else {
            m.end() + text[m.end()..].chars().next().map_or(1, char::len_utf8)
        };
        out.push(m);
    }
    out
}

/// `_code`: the text, its line ends as `read_text` gives them, with every `//` to the end of its
/// line removed, so a key named in prose is no read.
fn code(text: &str) -> String {
    LINE_COMMENT.sub_str(&py::universal_newlines(text), "")
}

/// `Path.parent` of a relative path ("." above its first component).
fn parent(path: &str) -> &str {
    match path.rfind('/') {
        Some(cut) => &path[..cut],
        None => ".",
    }
}

/// `Path.name`.
fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `a / b` of two relative paths, an empty `b` adding nothing.
fn pjoin(a: &str, b: &str) -> String {
    if b.is_empty() {
        a.to_string()
    } else if a.is_empty() || a == "." {
        b.to_string()
    } else {
        format!("{a}/{b}")
    }
}

/// The files under `dir` that `rglob("*.rs")` finds, in `sorted`'s path order.
fn rs_under<'c>(corpus: &'c Corpus, dir: &str) -> Vec<&'c SourceFile> {
    let prefix = format!("{dir}/");
    corpus
        .files_in(&[format!("{prefix}**/*.rs")])
        .filter(|f| f.path().starts_with(&prefix) && f.path().ends_with(".rs"))
        .collect()
}

/// Whether `dir` is a directory of the corpus: some file is below it.
fn is_dir(corpus: &Corpus, dir: &str) -> bool {
    let prefix = format!("{dir}/");
    corpus.holds_under(dir)
}

/// `path.exists()` in the corpus.
fn exists(corpus: &Corpus, path: &str) -> bool {
    corpus.file(path).is_some() || is_dir(corpus, path)
}

/// The names of the directories directly below `dir`, sorted.
fn child_dirs(corpus: &Corpus, dir: &str) -> BTreeSet<String> {
    let prefix = format!("{dir}/");
    corpus
        .files_in(&[format!("{prefix}**")])
        .filter_map(|f| f.path().strip_prefix(&prefix))
        .filter_map(|rest| rest.split_once('/').map(|(head, _)| head.to_string()))
        .collect()
}

/// A file's text as `read_text(errors="replace")` gives it; none for a file that is not there.
fn read_text(corpus: &Corpus, path: &str) -> Result<Option<String>, String> {
    match corpus.text(path) {
        Ok(text) => Ok(text.map(py::universal_newlines)),
        Err(e) => Err(e.to_string()),
    }
}

/// The scheme an upstream link crate's directory names.
fn scheme_of(dir: &str) -> Option<String> {
    dir.strip_prefix("zenoh-link-").map(|s| s.replace('_', "-"))
}

/// The link crates' directories, sorted, and their schemes.
fn link_crates(up: &Corpus) -> Vec<(String, String)> {
    child_dirs(up, LINKS)
        .into_iter()
        .filter_map(|d| scheme_of(&d).map(|scheme| (d, scheme)))
        .collect()
}

/// The upstream key population a scheme declares, sorted.
pub type Keys = BTreeMap<String, Vec<String>>;
/// `{scheme: {locator key: {zenoh-config path}}}`.
pub type Spellings = BTreeMap<String, BTreeMap<String, BTreeSet<String>>>;
/// `{scheme: ({commons key}, {commons files the crate reaches})}`.
pub type Consumed = BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>;

/// `upstream_keys`: `{scheme: [key, ...]}` from upstream's own `pub mod config` blocks.
pub fn upstream_keys(up: &Corpus) -> Result<(Keys, Vec<String>), String> {
    let mut findings = Vec::new();
    let mut out = Keys::new();
    for (dir, scheme) in link_crates(up) {
        let mut keys: Vec<String> = Vec::new();
        for file in rs_under(up, &format!("{LINKS}/{dir}")) {
            let body = read_text(up, file.path())?.unwrap_or_default();
            for block in CONFIG_MOD.finditer(&body) {
                keys.extend(CONFIG_KEY.findall(block.g(1)));
            }
        }
        if keys.is_empty() {
            continue;
        }
        let sorted: Vec<String> = keys
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if atom_for(&scheme).is_none() {
            findings.push(format!(
                "upstream link crate `{dir}` declares config key(s) {} and this gate knows no wz \
                 atom for the `{scheme}` scheme -- add it to `ATOM_FOR_SCHEME` or the key is graded \
                 by nobody",
                py_str_list(&sorted)
            ));
            continue;
        }
        out.insert(scheme, sorted);
    }
    Ok((out, findings))
}

/// `_use_leaves`: `a::{b, c::{d as e}}` is `[["a","b"], ["a","c","d"]]`.
fn use_leaves(tree: &str) -> Vec<Vec<String>> {
    let tree = py::strip(tree);
    if !tree.contains('{') {
        return vec![tree
            .split("::")
            .filter(|seg| !py::strip(seg).is_empty())
            .map(|seg| py::strip(seg.split(" as ").next().unwrap_or(seg)).to_string())
            .collect()];
    }
    let (head, rest) = tree.split_once('{').unwrap_or((tree, ""));
    let head = py::strip(head).trim_end_matches(':');
    let prefix: Vec<String> = head
        .split("::")
        .filter(|seg| !seg.is_empty())
        .map(str::to_string)
        .collect();
    let inner: &str = match rest.rfind('}') {
        Some(cut) => &rest[..cut],
        None => {
            let last = rest.chars().last().map_or(0, char::len_utf8);
            &rest[..rest.len() - last]
        }
    };
    let mut parts = Vec::new();
    let mut depth = 0i64;
    let mut cur = String::new();
    for ch in inner.chars() {
        depth += i64::from(ch == '{');
        depth -= i64::from(ch == '}');
        if ch == ',' && depth == 0 {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    parts.push(cur);
    let mut out = Vec::new();
    for part in parts {
        if py::strip(&part).is_empty() {
            continue;
        }
        for leaf in use_leaves(&part) {
            let mut whole = prefix.clone();
            whole.extend(leaf);
            out.push(whole);
        }
    }
    out
}

/// `_block`: the text from the `{` at `open_at` to its match, or to the end.
fn block(src: &str, open_at: usize) -> &str {
    let mut depth = 0i64;
    for (i, b) in src.bytes().enumerate().skip(open_at) {
        depth += i64::from(b == b'{');
        depth -= i64::from(b == b'}');
        if depth == 0 {
            return &src[open_at..=i];
        }
    }
    &src[open_at..]
}

/// `zenoh-link-commons`, read as a graph of files.
pub struct Commons<'c> {
    up: &'c Corpus,
    /// `{constant name: key}` of every commons `pub const`.
    pub consts: BTreeMap<String, String>,
    /// `\bNAME\b` of each constant.
    words: Vec<(String, Re)>,
    codes: RefCell<HashMap<String, Rc<str>>>,
    definitions: RefCell<HashMap<String, Rc<Re>>>,
    keys: RefCell<Option<HashMap<String, BTreeSet<String>>>>,
}

impl<'c> Commons<'c> {
    pub fn new(up: &'c Corpus) -> Result<Commons<'c>, String> {
        let mut consts = BTreeMap::new();
        for file in rs_under(up, COMMONS_SRC) {
            let text = code(&read_text(up, file.path())?.unwrap_or_default());
            for m in COMMONS_CONST.finditer(&text) {
                consts.insert(m.g(1).to_string(), m.g(2).to_string());
            }
        }
        let words = consts
            .keys()
            .map(|c| (c.clone(), re(&format!(r"\b{c}\b"))))
            .collect();
        Ok(Commons {
            up,
            consts,
            words,
            codes: RefCell::new(HashMap::new()),
            definitions: RefCell::new(HashMap::new()),
            keys: RefCell::new(None),
        })
    }

    fn lib(&self) -> String {
        format!("{COMMONS_SRC}/lib.rs")
    }

    /// `_code` of a file, once.
    fn code_of(&self, path: &str) -> Result<Rc<str>, String> {
        if let Some(text) = self.codes.borrow().get(path) {
            return Ok(Rc::clone(text));
        }
        let text: Rc<str> = code(&read_text(self.up, path)?.unwrap_or_default()).into();
        self.codes
            .borrow_mut()
            .insert(path.to_string(), Rc::clone(&text));
        Ok(text)
    }

    /// `module_file`: the file a module path resolves to; an inline module stays in its parent.
    fn module_file(&self, segments: &[String], start: Option<&str>) -> String {
        let mut path = start.map_or_else(|| self.lib(), str::to_string);
        for seg in segments {
            if seg == "crate" || seg == "self" {
                if seg == "crate" {
                    path = self.lib();
                }
                continue;
            }
            if seg == "super" {
                path = if name(&path) != "mod.rs" {
                    pjoin(parent(&path), "mod.rs")
                } else {
                    pjoin(parent(parent(&path)), "mod.rs")
                };
                if !exists(self.up, &path) {
                    path = self.lib();
                }
                continue;
            }
            let base = parent(&path).to_string();
            for cand in [
                pjoin(&base, &format!("{seg}.rs")),
                pjoin(&pjoin(&base, seg), "mod.rs"),
            ] {
                if (name(&path) == "lib.rs" || name(&path) == "mod.rs") && exists(self.up, &cand) {
                    path = cand;
                    break;
                }
            }
        }
        path
    }

    /// `defining_files`: where `name`, imported from `module`, is defined.
    fn defining_files(&self, module: &str, item: &str) -> Result<Vec<String>, String> {
        if item == "*" || item == "self" {
            return Ok(vec![module.to_string()]);
        }
        let mut cands = vec![module.to_string()];
        let module_code = self.code_of(module)?;
        for sub in PUB_USE_GLOB.findall(&module_code) {
            let base = parent(module);
            for cand in [
                pjoin(base, &format!("{sub}.rs")),
                pjoin(&pjoin(base, &sub), "mod.rs"),
            ] {
                if exists(self.up, &cand) {
                    cands.push(cand);
                }
            }
        }
        let defn = {
            let cached = self.definitions.borrow().get(item).cloned();
            match cached {
                Some(defn) => defn,
                None => {
                    let defn = Rc::new(re(&format!(
                        r"pub\s+(?:async\s+)?(?:fn|struct|enum|trait|const|type|mod)\s+{}\b",
                        pyre::escape(item)
                    )));
                    self.definitions
                        .borrow_mut()
                        .insert(item.to_string(), Rc::clone(&defn));
                    defn
                }
            }
        };
        let mut defining = Vec::new();
        for cand in cands {
            if defn.is_match(&self.code_of(&cand)?) {
                defining.push(cand);
            }
        }
        if defining.is_empty() {
            defining.push(module.to_string());
        }
        Ok(defining)
    }

    /// `consts_in`: the constants `code` names outside their own definitions.
    pub fn consts_in(&self, code: &str) -> BTreeSet<String> {
        let body = COMMONS_CONST.sub_str(code, "");
        self.words
            .iter()
            .filter(|(c, word)| body.contains(c.as_str()) && word.is_match(&body))
            .map(|(c, _)| c.clone())
            .collect()
    }

    /// `imported_files`: the files that define what `code` imports from `roots`.
    fn imported_files(
        &self,
        code: &str,
        roots: &[&str],
        here: Option<&str>,
    ) -> Result<BTreeSet<String>, String> {
        let mut out = BTreeSet::new();
        for m in USE_STMT.finditer(code) {
            let root_name = m.g(1);
            if !roots.contains(&root_name) {
                continue;
            }
            for leaf in use_leaves(m.g(2)) {
                let Some((last, init)) = leaf.split_last() else {
                    continue;
                };
                let mut module_path = Vec::new();
                if root_name != "zenoh_link_commons" {
                    module_path.push(root_name.to_string());
                }
                module_path.extend(init.iter().cloned());
                let start = if root_name == "super" { here } else { None };
                let module = self.module_file(&module_path, start);
                out.extend(self.defining_files(&module, last)?);
            }
        }
        Ok(out)
    }

    /// `file_keys`: the constants `path` reads, directly or through the commons files it imports;
    /// a fixpoint over the whole commons import graph, computed once.
    fn file_keys(&self, path: &str) -> Result<BTreeSet<String>, String> {
        let empty = self.keys.borrow().as_ref().is_none_or(HashMap::is_empty);
        if empty && is_dir(self.up, COMMONS_SRC) {
            let files: Vec<String> = rs_under(self.up, COMMONS_SRC)
                .iter()
                .map(|f| f.path().to_string())
                .collect();
            let mut keys: HashMap<String, BTreeSet<String>> = HashMap::new();
            let mut edges: HashMap<String, BTreeSet<String>> = HashMap::new();
            for f in &files {
                let text = self.code_of(f)?;
                keys.insert(f.clone(), self.consts_in(&text));
                let mut deps = self.imported_files(&text, &["crate", "super"], Some(f))?;
                deps.remove(f);
                edges.insert(f.clone(), deps);
            }
            let mut changed = true;
            while changed {
                changed = false;
                for f in &files {
                    let mut add = BTreeSet::new();
                    for dep in &edges[f] {
                        if let Some(theirs) = keys.get(dep) {
                            add.extend(theirs.iter().cloned());
                        }
                    }
                    let mine = keys.get_mut(f).expect("every file has its keys");
                    let before = mine.len();
                    mine.extend(add);
                    changed |= mine.len() != before;
                }
            }
            *self.keys.borrow_mut() = Some(keys);
        }
        Ok(self
            .keys
            .borrow()
            .as_ref()
            .and_then(|keys| keys.get(path).cloned())
            .unwrap_or_default())
    }
}

/// `consumed_keys`: per scheme, the commons keys its crate reads and the commons files it reaches.
pub fn consumed_keys(up: &Corpus, commons: &Commons) -> Result<Consumed, String> {
    let mut out = Consumed::new();
    if !is_dir(up, LINKS) {
        return Ok(out);
    }
    for (dir, scheme) in link_crates(up) {
        let mut codes = Vec::new();
        for file in rs_under(up, &format!("{LINKS}/{dir}")) {
            codes.push(code(&read_text(up, file.path())?.unwrap_or_default()));
        }
        let text = codes.join("\n");
        let direct = commons.consts_in(&text);
        let mut consts = direct.clone();
        let files = commons.imported_files(&text, &["zenoh_link_commons"], None)?;
        for f in &files {
            consts.extend(commons.file_keys(f)?);
        }
        if unsecure_quic_only(&text) {
            consts.retain(|c| !c.starts_with("TLS_") || direct.contains(c));
        }
        let keys = consts
            .iter()
            .filter_map(|c| commons.consts.get(c).cloned())
            .collect();
        out.insert(scheme, (keys, files));
    }
    Ok(out)
}

/// `unsecure_quic_only`: every commons QUIC builder the crate runs is `.security(false)`, and
/// there is one.
pub fn unsecure_quic_only(code: &str) -> bool {
    let chains = QUIC_BUILDER_CHAIN.findall(code);
    !chains.is_empty()
        && chains
            .iter()
            .all(|c| c.replace([' ', '\n'], "").contains(".security(false)"))
}

/// `config_spellings`: `{locator key: {zenoh-config path}}` from upstream's `inspect_config`,
/// over the texts of the sources.
pub fn config_spellings(sources: &[String]) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for source in sources {
        let text = code(source);
        for m in INSPECT_FN.finditer(&text) {
            let Some(brace) = text[m.end()..].find('{').map(|i| i + m.end()) else {
                continue;
            };
            let body = block(&text, brace);
            let Some(section) = INSPECT_SECTION.search(body) else {
                continue;
            };
            let getters: BTreeSet<String> = GETTER.findall(body).into_iter().collect();
            for field in getters {
                for key in [field.clone(), format!("{field}_file")] {
                    out.entry(key)
                        .or_default()
                        .insert(format!("transport/link/{}/{field}", section.g(1)));
                }
            }
        }
    }
    out
}

/// `pico_spellings`: `{locator key: {zenoh-pico config macro}}`, each macro one the header
/// (none when it is not there) defines.
pub fn pico_spellings(
    commons_consts: &BTreeMap<String, String>,
    header: Option<&str>,
) -> BTreeMap<String, BTreeSet<String>> {
    let Some(header) = header else {
        return BTreeMap::new();
    };
    let macros: BTreeSet<String> = PICO_MACRO.findall(header).into_iter().collect();
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (name, key) in commons_consts {
        let stem = name.strip_suffix("_FILE").unwrap_or(name);
        let mac = format!("Z_CONFIG_{stem}_KEY");
        if macros.contains(&mac) {
            out.entry(key.clone()).or_default().insert(mac);
        }
    }
    out
}

/// `referenced_beyond_declaration`: the names that occur in `code` more often than they are
/// declared there.
pub fn referenced_beyond_declaration(code: &str, names: &BTreeSet<String>) -> BTreeSet<String> {
    if names.is_empty() {
        return BTreeSet::new();
    }
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for m in UPPER_IDENT.finditer(code) {
        if names.contains(m.whole()) {
            *uses.entry(m.whole()).or_default() += 1;
        }
    }
    let mut decls: HashMap<&str, usize> = HashMap::new();
    for m in CONST_DECL_SITE.finditer(code) {
        if names.contains(m.g(1)) {
            *decls.entry(m.g(1)).or_default() += 1;
        }
    }
    names
        .iter()
        .filter(|n| {
            uses.get(n.as_str()).copied().unwrap_or(0) > decls.get(n.as_str()).copied().unwrap_or(0)
        })
        .cloned()
        .collect()
}

/// Whether a path of the tree is below a directory named `target`.
fn under_target(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    parts[..parts.len().saturating_sub(1)].contains(&"target")
}

/// The `.rs` files of `crates/` the script reads, in path order.
fn crate_files(corpus: &Corpus) -> Vec<&SourceFile> {
    rs_under(corpus, "crates")
        .into_iter()
        .filter(|f| !under_target(f.path()))
        .collect()
}

/// `_crate_code`: every crate file's `_code`, as one text.
pub fn crate_code(corpus: &Corpus) -> Result<String, String> {
    let mut parts = Vec::new();
    for file in crate_files(corpus) {
        parts.push(code(file.text().map_err(|e| e.to_string())?));
    }
    Ok(parts.join("\n"))
}

/// `wz_pico_macro_reads`: every pico config macro some crate's code uses beyond declaring it.
pub fn wz_pico_macro_reads(crate_code: &str) -> BTreeSet<String> {
    let named: BTreeSet<String> = PICO_NAMED.findall(crate_code).into_iter().collect();
    referenced_beyond_declaration(crate_code, &named)
}

/// `wz_honoured_config_keys`: `HONOURED_CONFIG_KEYS` of wz's zenoh-config reader.
pub fn wz_honoured_config_keys(corpus: &Corpus) -> Result<BTreeSet<String>, String> {
    let Some(text) = read_text(corpus, ZENOH_CONFIG_RS)? else {
        return Ok(BTreeSet::new());
    };
    let text = code(&text);
    Ok(match HONOURED.search(&text) {
        Some(m) => QUOTED.findall(m.g(1)).into_iter().collect(),
        None => BTreeSet::new(),
    })
}

/// `wz_declared_keys`: every locator config key wz binds to a name that some code then uses.
pub fn wz_declared_keys(corpus: &Corpus, crate_code: &str) -> Result<BTreeSet<String>, String> {
    let mut by_name: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for file in crate_files(corpus) {
        let body = py::universal_newlines(file.text().map_err(|e| e.to_string())?);
        for m in WZ_KEY_DECL.finditer(&body) {
            by_name
                .entry(m.g(1).to_string())
                .or_default()
                .insert(m.g(2).to_string());
        }
    }
    let names: BTreeSet<String> = by_name.keys().cloned().collect();
    let used = referenced_beyond_declaration(crate_code, &names);
    Ok(used
        .iter()
        .flat_map(|name| by_name[name].iter().cloned())
        .collect())
}

/// `store_reasons`: `{atom id: live reason}` from the atomic store.
pub fn store_reasons(corpus: &Corpus) -> Result<BTreeMap<String, String>, String> {
    let data = match corpus.json(STORE) {
        Ok(Some(data)) => data,
        Ok(None) => {
            return Err(format!(
                "FileNotFoundError: [Errno 2] No such file or directory: {STORE}"
            ))
        }
        Err(e) => return Err(e.to_string()),
    };
    let Some(entries) = data
        .get("inventory_entries")
        .and_then(serde_json::Value::as_object)
    else {
        return Err(format!("{STORE} holds no `inventory_entries` mapping."));
    };
    Ok(entries
        .iter()
        .map(|(id, entry)| {
            let reason = entry
                .get("reason")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            (id.clone(), reason.to_string())
        })
        .collect())
}

/// What `findings_for` is handed beyond the population and the reasons.
#[derive(Default)]
pub struct ReadBy<'a> {
    pub spellings: Option<&'a Spellings>,
    pub honoured: Option<&'a BTreeSet<String>>,
    pub pico: Option<&'a BTreeMap<String, BTreeSet<String>>>,
    pub pico_read: Option<&'a BTreeSet<String>>,
}

/// `findings_for`: `(findings, read, named)` over the derived population.
pub fn findings_for(
    keys: &Keys,
    declared: &BTreeSet<String>,
    reasons: &BTreeMap<String, String>,
    by: &ReadBy,
) -> (Vec<String>, usize, usize) {
    let empty_set = BTreeSet::new();
    let mut findings = Vec::new();
    let (mut read, mut named) = (0, 0);
    for (scheme, scheme_keys) in keys {
        let atom = atom_for(scheme).expect("a scheme of the population has an atom");
        let Some(reason) = reasons.get(atom) else {
            findings.push(format!(
                "`{scheme}`: the store carries no atom `{atom}`, so this scheme's keys can be \
                 named by nobody"
            ));
            continue;
        };
        let complete = IMPL_TAG
            .match_(reason)
            .is_some_and(|m| m.g(1) == "COMPLETE");
        let mut unread: Vec<&str> = Vec::new();
        for key in scheme_keys {
            let configs = by
                .spellings
                .and_then(|s| s.get(scheme))
                .and_then(|s| s.get(key))
                .unwrap_or(&empty_set);
            let via_config = configs
                .iter()
                .any(|c| by.honoured.is_some_and(|h| h.contains(c)));
            let macros = by.pico.and_then(|p| p.get(key)).unwrap_or(&empty_set);
            let via_pico = macros
                .iter()
                .any(|m| by.pico_read.is_some_and(|r| r.contains(m)));
            if declared.contains(key) || via_config || via_pico {
                read += 1;
                continue;
            }
            unread.push(key);
            if reason.contains(&format!("`{key}`")) {
                named += 1;
                continue;
            }
            findings.push(format!(
                "`{scheme}`: upstream's link reads the locator config key `{key}`, wz binds it to \
                 no `const`, honours no zenoh-config path upstream copies into it, reads no \
                 zenoh-pico macro for it, and `{atom}`'s reason never names it in backticks -- an \
                 ungraded gap"
            ));
        }
        if complete && !unread.is_empty() {
            findings.push(format!(
                "`{atom}` is tagged COMPLETE while {} of its own upstream config vocabulary is \
                 unread. A scheme is not finished while its keys are not built",
                py_str_list(&unread)
            ));
        }
    }
    (findings, read, named)
}

/// `shared_declaration_credits`: `(keys, credits)` of READ that rest on a declaration more than
/// one scheme is credited with.
pub fn shared_declaration_credits(keys: &Keys, declared: &BTreeSet<String>) -> (usize, usize) {
    let mut per_key: HashMap<&str, usize> = HashMap::new();
    for scheme_keys in keys.values() {
        for key in scheme_keys {
            if declared.contains(key) {
                *per_key.entry(key).or_default() += 1;
            }
        }
    }
    let shared: Vec<usize> = per_key.values().copied().filter(|n| *n > 1).collect();
    (shared.len(), shared.iter().sum())
}

/// `merged_population`: declared plus consumed keys per scheme, and each scheme's spellings.
pub fn merged_population(
    up: &Corpus,
    commons: &Commons,
    declared_by_link: &Keys,
) -> Result<(Keys, Spellings), String> {
    let mut keys: BTreeMap<String, BTreeSet<String>> = declared_by_link
        .iter()
        .map(|(s, v)| (s.clone(), v.iter().cloned().collect()))
        .collect();
    let mut spellings = Spellings::new();
    for (scheme, (consumed, reached)) in consumed_keys(up, commons)? {
        if consumed.is_empty() && !keys.contains_key(&scheme) {
            continue;
        }
        if atom_for(&scheme).is_none() {
            continue;
        }
        keys.entry(scheme.clone()).or_default().extend(consumed);
        let mut krate = format!("{LINKS}/zenoh-link-{}", scheme.replace('-', "_"));
        if !is_dir(up, &krate) {
            krate = format!("{LINKS}/zenoh-link-{scheme}");
        }
        let mut sources = Vec::new();
        for file in rs_under(up, &krate) {
            sources.push(file.path().to_string());
        }
        let mut reached: Vec<String> = reached.into_iter().collect();
        reached.sort_by(|a, b| a.split('/').cmp(b.split('/')));
        sources.extend(reached);
        let mut texts = Vec::new();
        for path in &sources {
            texts.push(read_text(up, path)?.unwrap_or_default());
        }
        spellings.insert(scheme, config_spellings(&texts));
    }
    Ok((
        keys.into_iter()
            .map(|(s, v)| (s, v.into_iter().collect()))
            .collect(),
        spellings,
    ))
}

// ---------------------------------------------------------------------------------------------
// The path half: every socket wz creates reaches the options seam.

/// `_brace_end` and `_paren_end`: the offset just past the closer that matches the opener at
/// `open`, or none.
fn close_of(text: &str, open: usize, opener: u8, closer: u8) -> Option<usize> {
    let mut depth = 0i64;
    for (i, b) in text.bytes().enumerate().skip(open) {
        if b == opener {
            depth += 1;
        } else if b == closer {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

fn brace_end(text: &str, open: usize) -> Option<usize> {
    close_of(text, open, b'{', b'}')
}

fn paren_end(text: &str, open: usize) -> Option<usize> {
    close_of(text, open, b'(', b')')
}

/// `text.find(needle, from)`.
fn find_from(text: &str, needle: char, from: usize) -> Option<usize> {
    text.get(from..)?.find(needle).map(|i| i + from)
}

/// `_split_args`: the top-level comma split of a cfg predicate's arguments.
fn split_args(inner: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i64;
    let mut cur = String::new();
    for ch in inner.chars() {
        depth += i64::from(ch == '(');
        depth -= i64::from(ch == ')');
        if ch == ',' && depth == 0 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    out.push(cur);
    out.iter()
        .map(|a| py::strip(a).to_string())
        .filter(|a| !a.is_empty())
        .collect()
}

/// `_requires_test`: whether `expr` is true only when compiling for test.
fn requires_test(expr: &str) -> bool {
    let expr = py::strip(expr);
    if expr == "test" {
        return true;
    }
    let Some(m) = CFG_CALL.fullmatch(expr) else {
        return false;
    };
    let members = split_args(m.g(2));
    match m.g(1) {
        "all" => members.iter().any(|a| requires_test(a)),
        "any" => !members.is_empty() && members.iter().all(|a| requires_test(a)),
        _ => false,
    }
}

/// `_test_item_spans`: the spans of every item a test-only attribute is on.
fn test_item_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for m in ATTR_OPEN.finditer(text) {
        let is_cfg = m
            .whole()
            .trim_start_matches(['#', '[', ' ', '\t'])
            .starts_with("cfg");
        let from = if is_cfg {
            let Some(close) = paren_end(text, m.end() - 1) else {
                continue;
            };
            if !requires_test(&text[m.end()..close - 1]) {
                continue;
            }
            close
        } else {
            m.start()
        };
        let Some(end_attr) = find_from(text, ']', from) else {
            continue;
        };
        let mut i = end_attr + 1;
        while let Some(next) = match_at(&ATTR_MORE, text, i) {
            i = next.end();
        }
        if match_at(&USE_ITEM, text, i).is_some() {
            let end = find_from(text, ';', i).map_or(text.len(), |e| e + 1);
            spans.push((m.start(), end));
            continue;
        }
        let brace = find_from(text, '{', i);
        let semi = find_from(text, ';', i);
        match (brace, semi) {
            (Some(brace), semi) if semi.is_none_or(|semi| brace < semi) => {
                let end = brace_end(text, brace).unwrap_or(text.len());
                spans.push((m.start(), end));
            }
            (_, Some(semi)) => spans.push((m.start(), semi + 1)),
            _ => {}
        }
    }
    spans
}

/// One production function of the seam's crate.
#[derive(Clone, Debug)]
struct Func<'c> {
    file: &'c str,
    name: &'c str,
    line: usize,
    start: usize,
    end: usize,
    args: &'c str,
    body: &'c str,
    text: &'c str,
    scope: String,
}

/// `_functions_of`: every production function of one crate, with the comment block above it.
fn functions_of<'c>(corpus: &'c Corpus, crate_src: &str) -> Result<Vec<Func<'c>>, String> {
    let mut fns = Vec::new();
    for file in rs_under(corpus, crate_src) {
        if file.path().split('/').any(|part| part == "target") {
            continue;
        }
        let raw = file.text().map_err(|e| e.to_string())?;
        let text = file.stripped(Literals::Blank).map_err(|e| e.to_string())?;
        let rawlines = py::splitlines(raw);
        let skip = test_item_spans(text);
        for m in SEAM_FN.finditer(text) {
            if skip
                .iter()
                .any(|(lo, hi)| *lo <= m.start() && m.start() < *hi)
            {
                continue;
            }
            let Some(args_end) = paren_end(text, m.end() - 1) else {
                continue;
            };
            let Some(brace) = find_from(text, '{', args_end) else {
                continue;
            };
            if find_from(text, ';', args_end).is_some_and(|semi| semi < brace) {
                continue;
            }
            let Some(end) = brace_end(text, brace) else {
                continue;
            };
            let first = text[..m.start()].matches('\n').count();
            let last = text[..end].matches('\n').count();
            let mut top = first;
            while top > 0 {
                let above = rawlines.get(top - 1).map_or("", |l| py::strip(l));
                if above.starts_with("//") || above.starts_with("#[") {
                    top -= 1;
                    continue;
                }
                break;
            }
            let scope =
                rawlines[top.min(rawlines.len())..(last + 1).min(rawlines.len())].join("\n");
            fns.push(Func {
                file: file.path(),
                name: m.g(1),
                line: first + 1,
                start: m.start(),
                end,
                args: &text[m.end() - 1..args_end],
                body: &text[brace..end],
                text,
                scope,
            });
        }
    }
    Ok(fns)
}

/// One socket-creating function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeamPath {
    pub file: String,
    pub func: String,
    pub line: usize,
    pub ctors: Vec<String>,
    pub covered: bool,
    pub exempt: bool,
}

/// `seam_population`: the seam, its targets and the paths that must reach it.
#[derive(Debug, Default)]
pub struct Population {
    pub crate_src: Option<String>,
    pub seam_fns: BTreeSet<String>,
    pub targets: BTreeSet<String>,
    pub paths: Vec<SeamPath>,
}

/// `\bNAME\s*\(`, a call of `name`.
fn call_of(name: &str) -> Re {
    re(&format!(r"\b{}\s*\(", pyre::escape(name)))
}

/// Whether `lo <= at < hi` for a span whose end may be Python's `-1` (none).
fn in_span(at: usize, (lo, hi): (usize, Option<usize>)) -> bool {
    lo <= at && hi.is_some_and(|hi| at < hi)
}

pub fn seam_population(corpus: &Corpus) -> Result<Population, String> {
    let mut seam_file = None;
    for file in corpus.files_in(&["crates/*/src/**/*.rs"]) {
        let parts: Vec<&str> = file.path().split('/').collect();
        if parts.len() < 4
            || parts[0] != "crates"
            || parts[2] != "src"
            || !file.path().ends_with(".rs")
        {
            continue;
        }
        if parts.contains(&"target") {
            continue;
        }
        let code = file.stripped(Literals::Blank).map_err(|e| e.to_string())?;
        if TRAIT_DECL.is_match(code) {
            seam_file = Some(file);
            break;
        }
    }
    let mut out = Population::default();
    let Some(seam_file) = seam_file else {
        return Ok(out);
    };
    let seam_rel = seam_file.path();
    let mut crate_src = parent(seam_rel);
    while name(crate_src) != "src" {
        crate_src = parent(crate_src);
    }
    out.crate_src = Some(crate_src.to_string());

    let seam_code = seam_file
        .stripped(Literals::Blank)
        .map_err(|e| e.to_string())?;
    let Some(decl) = TRAIT_OPEN.search(seam_code) else {
        return Err(format!(
            "AttributeError: the trait {SEAM_TRAIT} of {seam_rel} opens no body"
        ));
    };
    let trait_end = brace_end(seam_code, decl.end() - 1);
    let methods_end = trait_end
        .unwrap_or_else(|| seam_code.len() - seam_code.chars().last().map_or(0, char::len_utf8));
    let trait_methods: BTreeSet<String> = SEAM_FN
        .finditer(&seam_code[decl.end()..methods_end.max(decl.end())])
        .iter()
        .map(|m| m.g(1).to_string())
        .collect();
    let mut impl_spans = vec![(decl.start(), trait_end)];
    for m in IMPL_FOR.finditer(seam_code) {
        let target = m.g(1).rsplit("::").next().unwrap_or("").to_string();
        out.targets.insert(target);
        impl_spans.push((m.start(), brace_end(seam_code, m.end() - 1)));
    }

    let fns = functions_of(corpus, crate_src)?;
    let seam_fns: Vec<&Func> = fns
        .iter()
        .filter(|f| f.file == seam_rel && !impl_spans.iter().any(|span| in_span(f.start, *span)))
        .collect();
    let mut calls: HashMap<String, Re> = HashMap::new();
    for name in trait_methods
        .iter()
        .cloned()
        .chain(seam_fns.iter().map(|f| f.name.to_string()))
    {
        calls.entry(name.clone()).or_insert_with(|| call_of(&name));
    }
    let mut names: BTreeSet<String> = seam_fns
        .iter()
        .filter(|f| trait_methods.iter().any(|t| calls[t].is_match(f.body)))
        .map(|f| f.name.to_string())
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for f in &seam_fns {
            if !names.contains(f.name) && names.iter().any(|n| calls[n].is_match(f.body)) {
                names.insert(f.name.to_string());
                changed = true;
            }
        }
    }
    out.seam_fns = names.clone();

    let mut defs: HashMap<&str, usize> = HashMap::new();
    for f in &fns {
        *defs.entry(f.name).or_default() += 1;
    }
    let unambiguous: BTreeSet<&str> = defs
        .iter()
        .filter(|(_, c)| **c == 1)
        .map(|(n, _)| *n)
        .collect();
    let direct = |f: &Func| -> bool {
        names.iter().any(|n| {
            calls[n].is_match(f.body)
                && (unambiguous.contains(n.as_str())
                    || format!("{}{}", f.args, f.body).contains("LinkSocket"))
        })
    };
    let mut covering: BTreeSet<&str> = fns.iter().filter(|f| direct(f)).map(|f| f.name).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for f in &fns {
            if covering.contains(f.name) || !unambiguous.contains(f.name) {
                continue;
            }
            let reaches = SEAM_CALL.finditer(f.body).iter().any(|m| {
                let called = m.g(1);
                unambiguous.contains(called)
                    && (covering.contains(called) || names.contains(called))
            });
            if reaches {
                covering.insert(f.name);
                changed = true;
            }
        }
    }

    let mut kinds: BTreeSet<String> = out.targets.clone();
    kinds.extend(WRAPPER_TYPES.iter().map(|t| t.to_string()));
    let kinds: Vec<String> = kinds.into_iter().collect();
    let ctor = re(&format!(
        r"\b({})\s*::\s*(\w+)\s*(?:::\s*<[^>]*>)?\s*\(",
        kinds.join("|")
    ));
    let mut seen: BTreeMap<(String, usize), SeamPath> = BTreeMap::new();
    for f in &fns {
        if f.file == seam_rel {
            continue;
        }
        let hits: Vec<Caps> = finditer_in(&ctor, f.text, f.start, f.end)
            .into_iter()
            .filter(|m| {
                !fns.iter().any(|g| {
                    g.file == f.file
                        && f.start < g.start
                        && g.start < m.start()
                        && m.start() < g.end
                        && !(g.start == f.start && g.end == f.end)
                })
            })
            .collect();
        if hits.is_empty() {
            continue;
        }
        let ctors: BTreeSet<String> = hits
            .iter()
            .map(|m| format!("{}::{}", m.g(1), m.g(2)))
            .collect();
        seen.insert(
            (f.file.to_string(), f.line),
            SeamPath {
                file: f.file.to_string(),
                func: f.name.to_string(),
                line: f.line,
                ctors: ctors.into_iter().collect(),
                covered: covering.contains(f.name) || direct(f),
                exempt: SEAM_EXEMPT_CLAIM.is_match(&f.scope),
            },
        );
    }
    out.paths = seen.into_values().collect();
    Ok(out)
}

/// `seam_path_findings`: the findings of the path half and its population.
pub fn seam_path_findings(corpus: &Corpus) -> Result<(Vec<String>, Population), String> {
    let pop = seam_population(corpus)?;
    let mut findings = Vec::new();
    if pop.crate_src.is_none() {
        findings.push(format!(
            "no file under crates declares `trait {SEAM_TRAIT}`, so the seam the locator options \
             go through could not be derived and no socket path was graded"
        ));
        return Ok((findings, pop));
    }
    if pop.seam_fns.is_empty() {
        findings.push(format!(
            "`trait {SEAM_TRAIT}` has no function that calls one of its methods -- the seam is \
             empty, so every path would read as bypassing it"
        ));
    }
    if pop.targets.is_empty() {
        findings.push(format!("nothing `impl {SEAM_TRAIT} for` a socket type"));
    }
    if pop.paths.len() < MIN_SEAM_PATHS {
        findings.push(format!(
            "only {} socket-creating function(s) found, expected at least {MIN_SEAM_PATHS}: a \
             population that collapsed means the reader stopped matching the tree, not that the \
             tree stopped making sockets",
            pop.paths.len()
        ));
    }
    let seam_names: Vec<&str> = pop.seam_fns.iter().map(String::as_str).collect();
    for p in &pop.paths {
        if !p.covered && !p.exempt {
            findings.push(format!(
                "`{}` ({}:{}) creates {} and reaches no function of the options seam ({}), so no \
                 locator option (`iface`, `bind`, `dscp`, the buffers) is applied on that path. A \
                 key bound anywhere in the tree credits the whole scheme READ, which is why this \
                 has to be asked per path. Route the socket through the seam, or claim \
                 `{SEAM_EXEMPT}: <why>` in a comment above the function if it carries no locator \
                 option",
                p.func,
                p.file,
                p.line,
                p.ctors.join(", "),
                seam_names.join(", ")
            ));
        }
    }
    Ok((findings, pop))
}

// ---------------------------------------------------------------------------------------------
// The gate.

/// The pinned checkout, when it has the link crates: `upstream_root()`.
fn upstream_root(cx: &Context) -> Result<Option<cite::Pin>, String> {
    Ok(cite::pinned(cx)?.filter(|pin| pin.is_dir("io/zenoh-links")))
}

/// The pico config header, from the submodule; none when it is not checked out or has none.
fn pico_header(corpus: &Corpus) -> Result<Option<String>, String> {
    let Some(pico) = corpus
        .submodule(PICO_SUBMODULE)
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    read_text(&pico, PICO_HEADER_IN_SUBMODULE)
}

fn check(cx: &Context, require: bool) -> Report {
    let mut report = Report::default();
    match check_into(cx, require, &mut report) {
        Ok(code) => report.code = code,
        Err(message) => {
            report.err(message);
            report.code = 1;
        }
    }
    report
}

fn check_into(cx: &Context, require: bool, report: &mut Report) -> Result<u8, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let root = upstream_root(cx)?;
    let (path_findings, pop) = seam_path_findings(corpus)?;
    if !path_findings.is_empty() {
        report.out(format!(
            "upstream-link-config-keys: FAIL -- {} socket-path finding(s)",
            path_findings.len()
        ));
        for f in &path_findings {
            report.out(format!("  {f}"));
        }
        return Ok(1);
    }
    let covered = pop.paths.iter().filter(|p| p.covered).count();
    let exempt = pop.paths.iter().filter(|p| !p.covered && p.exempt).count();
    let crate_src = pop.crate_src.as_deref().unwrap_or("");
    let seam_names: Vec<&str> = pop.seam_fns.iter().map(String::as_str).collect();
    report.out(format!(
        "  upstream-link-config-keys: {} socket-creating function(s) in {} -- {covered} reach the \
         options seam ({}), {exempt} claim `{SEAM_EXEMPT}`, 0 bypass it",
        pop.paths.len(),
        name(parent(crate_src)),
        seam_names.join(", ")
    ));
    let Some(pin) = root else {
        if require {
            report.out(
                "upstream-link-config-keys: FAIL -- the population is upstream's and there is no \
                 checkout of the pinned zenoh on this machine, and `--require` was given. A skip \
                 must not report green. Point ZENOHD_SRC at one.",
            );
            return Ok(1);
        }
        report.out(
            "  upstream-link-config-keys: SKIPPED -- the key population is derived from a \
             checkout of the pinned zenoh and there is none on this machine. No KEY was graded; \
             do not read this as agreement. (The socket-path line above was graded: it needs no \
             checkout.)",
        );
        return Ok(0);
    };
    let up = pin.tree()?;
    let root = pin.shown();
    let (declared_by_link, mut findings) = upstream_keys(&up)?;
    let commons = Commons::new(&up)?;
    let (keys, spellings) = merged_population(&up, &commons, &declared_by_link)?;
    let consumed_total: usize = keys
        .iter()
        .map(|(s, v)| {
            let own = declared_by_link.get(s);
            v.iter()
                .filter(|k| !own.is_some_and(|own| own.contains(k)))
                .count()
        })
        .sum();
    let total: usize = keys.values().map(Vec::len).sum();
    if total == 0 {
        report.out(format!(
            "upstream-link-config-keys: FAIL -- the derived population is EMPTY at {root}. \
             Upstream declares its locator config vocabulary in `pub mod config` blocks; finding \
             none means this reader stopped matching upstream, not that upstream stopped having \
             keys."
        ));
        return Ok(1);
    }
    let honoured = wz_honoured_config_keys(corpus)?;
    if honoured.is_empty() {
        report.out(
            "upstream-link-config-keys: FAIL -- read no `HONOURED_CONFIG_KEYS` from wz's \
             zenoh-config reader, so the config spelling of READ graded nothing",
        );
        return Ok(1);
    }
    let pico = pico_spellings(&commons.consts, pico_header(corpus)?.as_deref());
    if pico.is_empty() {
        report.out(format!(
            "upstream-link-config-keys: FAIL -- paired no upstream key with a zenoh-pico macro \
             from {PICO_SUBMODULE}/{PICO_HEADER_IN_SUBMODULE}, so the pico spelling of READ graded \
             nothing (is the submodule initialised?)"
        ));
        return Ok(1);
    }
    let code = crate_code(corpus)?;
    let declared = wz_declared_keys(corpus, &code)?;
    let (shared_keys, shared_credits) = shared_declaration_credits(&keys, &declared);
    let reasons = store_reasons(corpus)?;
    let pico_read = wz_pico_macro_reads(&code);
    let (more, read, named) = findings_for(
        &keys,
        &declared,
        &reasons,
        &ReadBy {
            spellings: Some(&spellings),
            honoured: Some(&honoured),
            pico: Some(&pico),
            pico_read: Some(&pico_read),
        },
    );
    findings.extend(more);
    if !findings.is_empty() {
        report.out(format!(
            "upstream-link-config-keys: FAIL -- {} finding(s)",
            findings.len()
        ));
        for f in &findings {
            report.out(format!("  {f}"));
        }
        return Ok(1);
    }
    report.out(format!(
        "  upstream-link-config-keys: {total} locator config key(s) across {} upstream link \
         crate(s) at {root} ({} declared by the link, {consumed_total} consumed from \
         zenoh-link-commons) -- {read} read by wz, {named} named as their atom's residual",
        keys.len(),
        total - consumed_total
    ));
    report.out(format!(
        "  upstream-link-config-keys: of that READ, {shared_credits} credit(s) over {shared_keys} \
         key(s) rest on a `const` no scheme owns (open-debt 726); this gate cannot yet tell a \
         scheme that reads the value from one that only shares its declaration"
    ));
    Ok(0)
}

// ---------------------------------------------------------------------------------------------
// The selftest.

/// `_SEAM_FILE`.
const SEAM_FILE: &str = "\
use std::io;
use std::net::SocketAddr;
pub(crate) trait SocketOptionTarget {
    fn bind_device(&self, iface: &str) -> io::Result<()>;
    fn set_dscp_v4(&self, dscp: u32) -> io::Result<()>;
}
impl SocketOptionTarget for tokio::net::UdpSocket {
    fn bind_device(&self, iface: &str) -> io::Result<()> { self.bind_device(Some(iface.as_bytes())) }
    fn set_dscp_v4(&self, dscp: u32) -> io::Result<()> { self.set_tos_v4(dscp) }
}
impl SocketOptionTarget for tokio::net::TcpSocket {
    fn bind_device(&self, iface: &str) -> io::Result<()> { self.bind_device(Some(iface.as_bytes())) }
    fn set_dscp_v4(&self, dscp: u32) -> io::Result<()> { self.set_tos_v4(dscp) }
}
pub struct LinkSocket;
impl LinkSocket {
    pub(crate) fn configure<S: SocketOptionTarget>(&self, s: &S, f: SocketAddr) -> io::Result<()> {
        s.bind_device(\"eth0\")?;
        apply_dscp(s, f, 1)
    }
    pub(crate) fn configure_stream(&self, s: &TcpSocket, f: SocketAddr) -> io::Result<()> {
        self.configure(s, f)
    }
}
pub(crate) fn apply_dscp<S: SocketOptionTarget>(s: &S, f: SocketAddr, d: u32) -> io::Result<()> {
    s.set_dscp_v4(d)
}
";

/// `_SEAM_PIPE`: each function is one row of the selftest.
const SEAM_PIPE: &str = "\
use crate::link_socket::LinkSocket;
pub async fn dial_ok(link_socket: &LinkSocket) -> io::Result<UdpSocket> {
    let s = UdpSocket::bind(a).await?;
    link_socket.configure(&s, a)?;
    Ok(s)
}
pub async fn dial_delegates(link_socket: &LinkSocket) -> io::Result<UdpSocket> {
    dial_ok(link_socket).await
}
pub async fn bypass_udp() -> io::Result<UdpSocket> {
    UdpSocket::bind(a).await
}
pub async fn bypass_stream() -> io::Result<TcpStream> {
    TcpStream::connect(a).await
}
pub fn multicast_ok(a: SocketAddr) -> io::Result<UdpSocket> {
    let raw = socket2::Socket::new(d, t, p)?;
    let s = UdpSocket::from_std(raw.into())?;
    crate::link_socket::apply_dscp(&s, a, 1)?;
    Ok(s)
}
fn tune_helper(link_socket: &LinkSocket, s: &UdpSocket) -> io::Result<()> {
    link_socket.configure(s, a)
}
pub async fn via_helper(link_socket: &LinkSocket) -> io::Result<UdpSocket> {
    let s = UdpSocket::bind(a).await?;
    tune_helper(link_socket, &s)?;
    Ok(s)
}
pub async fn collides_with_a_volume(vol: &Volume) -> io::Result<UdpSocket> {
    let s = UdpSocket::bind(a).await?;
    vol.configure(Some(\"refuse\"))?;
    Ok(s)
}
// LINK-SOCKET-SEAM-NOT-APPLICABLE: a scouting socket, not a link.
pub async fn claimed_exempt() -> io::Result<UdpSocket> {
    UdpSocket::bind(a).await
}
/// The marker LINK-SOCKET-SEAM-NOT-APPLICABLE is named here, not claimed.
pub async fn names_the_marker_only() -> io::Result<UdpSocket> {
    UdpSocket::bind(a).await
}
pub async fn closure_belongs_to_its_fn(link_socket: &LinkSocket) -> io::Result<()> {
    let make = || async { UdpSocket::bind(a).await };
    let s = make().await?;
    link_socket.configure(&s, a)
}
pub fn only_text() {
    let _ = \"UdpSocket::bind(a)\";
    // TcpStream::connect(a)
}
#[cfg(not(test))]
pub async fn production_arm_of_not_test() -> io::Result<UdpSocket> {
    UdpSocket::bind(a).await
}
#[cfg(test)]
fn test_only_fn() { let _ = UdpSocket::bind(a); }
#[cfg(all(test, feature = \"x\"))]
mod tests {
    fn inside_a_gated_test_module() { let _ = TcpStream::connect(a); }
}
#[tokio::test]
async fn a_test_fn() { let _ = UdpSocket::bind(a).await; }
";

/// `_SEAM_VOLUME`.
const SEAM_VOLUME: &str = "\
pub struct Volume;
impl Volume {
    pub fn configure(&self, c: Option<&str>) -> Result<(), ()> { Ok(()) }
}
";

/// The directory the seam fixtures are written in.
const SEAM_SRC: &str = "crates/c/src";

fn corpus_of(files: &[(String, &str)]) -> Corpus {
    Corpus::in_memory(files.iter().map(|(p, t)| (p.clone(), t.to_string())))
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn keys_of(items: &[(&str, &[&str])]) -> Keys {
    items
        .iter()
        .map(|(s, v)| (s.to_string(), v.iter().map(|k| k.to_string()).collect()))
        .collect()
}

fn reasons_of(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items
        .iter()
        .map(|(a, r)| (a.to_string(), r.to_string()))
        .collect()
}

const CLEAN_REASONS: [(&str, &str); 2] = [
    ("transport-link-udp", "PARTIAL: ..."),
    ("transport-link-unixpipe", "COMPLETE: ..."),
];

/// `_selftest_seam_paths`: the path half, driven from a fixture crate.
fn selftest_seam_paths() -> Result<(), String> {
    let other = concat!("crates/other/src/x", ".rs");
    let files = [
        (format!("{SEAM_SRC}/link_socket.rs"), SEAM_FILE),
        (format!("{SEAM_SRC}/pipe.rs"), SEAM_PIPE),
        (format!("{SEAM_SRC}/volume.rs"), SEAM_VOLUME),
        (
            other.to_string(),
            "pub async fn elsewhere() { let _ = UdpSocket::bind(a).await; }\n",
        ),
    ];
    let (findings, pop) = seam_path_findings(&corpus_of(&files))?;
    static FLAGGED: LazyLock<Re> = LazyLock::new(|| re(r"`(\w+)`"));
    let flagged: BTreeSet<String> = findings
        .iter()
        .filter_map(|f| FLAGGED.match_(f).map(|m| m.g(1).to_string()))
        .collect();
    let paths: BTreeMap<&str, &SeamPath> = pop.paths.iter().map(|p| (p.func.as_str(), p)).collect();
    if pop.seam_fns != set(&["configure", "configure_stream", "apply_dscp"]) {
        return Err(format!(
            "the seam must be derived as the functions that reach a method of the trait, and not \
             the trait's own impl methods; got {:?}",
            pop.seam_fns
        ));
    }
    if pop.targets != set(&["UdpSocket", "TcpSocket"]) {
        return Err(format!(
            "the targets are the types that impl the trait; got {:?}",
            pop.targets
        ));
    }
    let want = set(&[
        "bypass_udp",
        "bypass_stream",
        "collides_with_a_volume",
        "names_the_marker_only",
        "production_arm_of_not_test",
    ]);
    if flagged != want {
        return Err(format!("flagged {flagged:?}, want {want:?}"));
    }
    for name in [
        "dial_ok",
        "multicast_ok",
        "via_helper",
        "closure_belongs_to_its_fn",
    ] {
        if !paths.get(name).is_some_and(|p| p.covered) {
            return Err(format!(
                "`{name}` reaches the seam and must be covered; got {:?}",
                paths.get(name)
            ));
        }
    }
    let claimed = paths.get("claimed_exempt");
    if !claimed.is_some_and(|p| p.exempt && !p.covered) {
        return Err(
            "a claimed marker exempts one function and does not make it covered".to_string(),
        );
    }
    for name in [
        "only_text",
        "dial_delegates",
        "test_only_fn",
        "inside_a_gated_test_module",
        "a_test_fn",
        "elsewhere",
        "tune_helper",
    ] {
        if let Some(p) = paths.get(name) {
            return Err(format!(
                "`{name}` is not a production socket-creating function: {p:?}"
            ));
        }
    }
    let head = SEAM_PIPE
        .split("pub async fn dial_delegates")
        .next()
        .unwrap_or("");
    let short_trait = "pub trait SocketOptionTarget { fn a(&self); }\n\
                       impl SocketOptionTarget for UdpSocket { fn a(&self) {} }\n";
    let guards: [(&str, Vec<(String, &str)>); 3] = [
        (
            "a seam with fewer than the minimum of paths",
            vec![
                (format!("{SEAM_SRC}/link_socket.rs"), SEAM_FILE),
                (format!("{SEAM_SRC}/p.rs"), head),
            ],
        ),
        (
            "no file declaring the seam trait",
            vec![(format!("{SEAM_SRC}/p.rs"), SEAM_PIPE)],
        ),
        (
            "a trait nothing calls",
            vec![
                (format!("{SEAM_SRC}/link_socket.rs"), short_trait),
                (format!("{SEAM_SRC}/p.rs"), SEAM_PIPE),
            ],
        ),
    ];
    for (label, files) in &guards {
        let (got, _) = seam_path_findings(&corpus_of(files))?;
        if got.is_empty() {
            return Err(format!("{label} must be a finding, not a pass"));
        }
    }
    Ok(())
}

/// `_upstream_tree`: a minimal upstream fixture, two link crates and three keys.
fn upstream_tree() -> Vec<(String, &'static str)> {
    vec![
        (
            format!("{LINKS}/zenoh-link-udp/src/lib.rs"),
            "pub const UDP_LOCATOR_PREFIX: &str = \"udp\";\n\
             pub mod config {\n    \
             pub const UDP_MULTICAST_IFACE: &str = \"iface\";\n    \
             pub const UDP_MULTICAST_TTL: &str = \"ttl\";\n\
             }\n",
        ),
        (
            format!("{LINKS}/zenoh-link-unixpipe/src/unix/mod.rs"),
            "pub mod config {\n    pub const FILE_ACCESS_MASK: &str = \"file_mask\";\n}\n",
        ),
    ]
}

/// The derivation, the verdicts and the rogue crate, over `_upstream_tree`.
fn selftest_upstream() -> Result<(), String> {
    let mut tree = upstream_tree();
    let (keys, findings) = upstream_keys(&corpus_of(&tree))?;
    if !findings.is_empty() {
        return Err(format!("{findings:?}"));
    }
    if keys != keys_of(&[("udp", &["iface", "ttl"]), ("unixpipe", &["file_mask"])]) {
        return Err(format!(
            "the derivation must read upstream's own `pub mod config` blocks; got {keys:?}"
        ));
    }
    let clean = reasons_of(&CLEAN_REASONS);
    let none = ReadBy::default();
    let (got, read, named) =
        findings_for(&keys, &set(&["iface", "ttl", "file_mask"]), &clean, &none);
    if !got.is_empty() || (read, named) != (3, 0) {
        return Err(format!(
            "the clean control must pass with 3 read; got {got:?} / {read} / {named}"
        ));
    }
    let (got, _, _) = findings_for(&keys, &set(&["iface", "ttl"]), &clean, &none);
    if !got
        .iter()
        .any(|f| f.contains("`file_mask`") && f.contains("ungraded gap"))
    {
        return Err(format!(
            "an unread, unnamed key must be refused; got {got:?}"
        ));
    }
    let named_reasons = reasons_of(&[
        CLEAN_REASONS[0],
        (
            "transport-link-unixpipe",
            "PARTIAL: ... `file_mask` is not modelled",
        ),
    ]);
    let (got, _, named) = findings_for(&keys, &set(&["iface", "ttl"]), &named_reasons, &none);
    if !got.is_empty() || named != 1 {
        return Err(format!(
            "a key named in the atom's reason must be accepted; got {got:?} / {named}"
        ));
    }
    let complete = reasons_of(&[
        CLEAN_REASONS[0],
        (
            "transport-link-unixpipe",
            "COMPLETE: ... `file_mask` is not modelled",
        ),
    ]);
    let (got, _, _) = findings_for(&keys, &set(&["iface", "ttl"]), &complete, &none);
    if !got.iter().any(|f| f.contains("tagged COMPLETE while")) {
        return Err(format!(
            "an atom may not be COMPLETE while one of its own keys is unread; got {got:?}"
        ));
    }
    tree.push((
        format!("{LINKS}/zenoh-link-carrier/src/lib.rs"),
        "pub mod config {\n    pub const K: &str = \"k\";\n}\n",
    ));
    let (_, got) = upstream_keys(&corpus_of(&tree))?;
    if !got.iter().any(|f| f.contains("knows no wz atom")) {
        return Err(format!(
            "an upstream link crate with no wz owner must be refused; got {got:?}"
        ));
    }
    Ok(())
}

/// A key named only in a doc comment, or a constant only declared, is no reader.
fn selftest_declared() -> Result<(), String> {
    let l_rs = format!("{SEAM_SRC}/l.rs");
    let doc_only = corpus_of(&[(
        l_rs.clone(),
        "/// wz does NOT model zenoh's `file_mask` locator parameter.\n\
         const LOCATOR_IFACE_KEY: &str = \"iface\";\n\
         fn iface(p: &Params) -> Option<&str> { p.get(LOCATOR_IFACE_KEY) }\n",
    )]);
    if wz_declared_keys(&doc_only, &crate_code(&doc_only)?)? != set(&["iface"]) {
        return Err("a key mentioned only in a doc comment must NOT count as read".to_string());
    }
    let declared_only = "pub const LOCATOR_IFACE_KEY: &str = \"iface\";\n\
                         const LOCATOR_DSCP_KEY: &str = \"dscp\";\n\
                         // p.get(LOCATOR_DSCP_KEY) is what a reader would write\n";
    let one = corpus_of(&[(l_rs.clone(), declared_only)]);
    if !wz_declared_keys(&one, &crate_code(&one)?)?.is_empty() {
        return Err(
            "a key whose constant is declared and never used must NOT count as read".to_string(),
        );
    }
    let two = corpus_of(&[
        (l_rs, declared_only),
        (
            format!("{SEAM_SRC}/m.rs"),
            "pub const Z_CONFIG_SCOUTING_TIMEOUT_KEY: u8 = 0x05;\n\
             pub const Z_CONFIG_SESSION_ZID_KEY: u8 = 0x06;\n\
             fn t(c: &Config) { c.get(Z_CONFIG_SESSION_ZID_KEY); }\n",
        ),
    ]);
    if wz_pico_macro_reads(&crate_code(&two)?) != set(&["Z_CONFIG_SESSION_ZID_KEY"]) {
        return Err("a pico macro that is only declared must NOT count as read".to_string());
    }
    Ok(())
}

/// The commons files of the consumed-population fixture.
fn commons_fixture() -> Vec<(String, &'static str)> {
    let c = COMMONS_SRC;
    vec![
        (
            format!("{c}/lib.rs"),
            "pub const BIND_SOCKET: &str = \"bind\";\n\
             pub const DSCP: &str = \"dscp\";\n\
             pub const TLS_ROOT_CA_CERTIFICATE_FILE: &str = \"root_ca_certificate_file\";\n\
             pub const TLS_ENABLE_MTLS: &str = \"enable_mtls\";\n\
             mod dscp;\nmod unicast;\npub mod quic;\n\
             pub use dscp::*;\npub use unicast::*;\n",
        ),
        (
            format!("{c}/dscp.rs"),
            "pub fn parse_dscp(config: &Config) { config.get(crate::DSCP); }\n",
        ),
        (
            format!("{c}/unicast.rs"),
            "pub struct LinkUnicast;\n\
             impl LinkUnicast { pub fn new(c: &Config) { c.get(crate::BIND_SOCKET); } }\n",
        ),
        (
            format!("{c}/quic/mod.rs"),
            "mod socket;\npub use socket::*;\n",
        ),
        (
            format!("{c}/quic/socket.rs"),
            "use crate::parse_dscp;\npub struct QuicSocketConfig;\n",
        ),
        (
            format!("{LINKS}/zenoh-link-udp/src/lib.rs"),
            "use zenoh_link_commons::{parse_dscp, BIND_SOCKET};\n",
        ),
        (
            format!("{LINKS}/zenoh-link-ws/src/lib.rs"),
            "// uses parse_dscp in prose only\nfn f() { Foo::new(); }\n",
        ),
        (
            format!("{LINKS}/zenoh-link-quic/src/lib.rs"),
            "use zenoh_link_commons::quic::QuicSocketConfig;\n\
             fn inspect_config(&self, config: &ZenohConfig) {\n    \
             let c = config.transport().link().tls();\n    \
             if let Some(x) = c.root_ca_certificate() { }\n\
             }\n",
        ),
    ]
}

/// `_selftest_consumed`: the consumed population and the two further spellings of READ.
fn selftest_consumed() -> Result<(), String> {
    let up = corpus_of(&commons_fixture());
    let commons = Commons::new(&up)?;
    let consumed: BTreeMap<String, BTreeSet<String>> = consumed_keys(&up, &commons)?
        .into_iter()
        .map(|(s, (keys, _))| (s, keys))
        .collect();
    if consumed.get("udp") != Some(&set(&["bind", "dscp"])) {
        return Err(format!(
            "a crate importing `parse_dscp` and `BIND_SOCKET` must consume `dscp` and `bind`; got \
             {:?}",
            consumed.get("udp")
        ));
    }
    if consumed.get("ws").is_some_and(|k| !k.is_empty()) {
        return Err(format!(
            "a crate that names a helper only in a COMMENT, or calls some generic `new`, must \
             consume nothing; got {:?}",
            consumed.get("ws")
        ));
    }
    if consumed.get("quic") != Some(&set(&["dscp"])) {
        return Err(format!(
            "an import of an item defined in a commons file that itself imports `parse_dscp` \
             must reach `dscp` through that file; got {:?}",
            consumed.get("quic")
        ));
    }
    let secure = "let x = QuicClientBuilder::new(&e).await?;";
    let plain = "let x = QuicClientBuilder::new(&e)\n    .security(false)\n    .await?;";
    if unsecure_quic_only(secure)
        || !unsecure_quic_only(plain)
        || unsecure_quic_only(&format!("{plain}{secure}"))
        || unsecure_quic_only("no builder here")
    {
        return Err(
            "only a crate whose EVERY QUIC builder is `.security(false)` is \
                    plaintext-only, and a crate with no builder is not"
                .to_string(),
        );
    }
    let quic = up
        .text(&format!("{LINKS}/zenoh-link-quic/src/lib.rs"))
        .map_err(|e| e.to_string())?
        .unwrap_or_default()
        .to_string();
    let spell = config_spellings(&[quic]);
    if !spell
        .get("root_ca_certificate_file")
        .is_some_and(|s| s.contains("transport/link/tls/root_ca_certificate"))
    {
        return Err(format!(
            "`inspect_config` reading `c.root_ca_certificate()` from the tls section must spell \
             `root_ca_certificate_file`; got {spell:?}"
        ));
    }
    let header = "#define Z_CONFIG_TLS_ENABLE_MTLS_KEY 0x51\n\
                  #define Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY 0x4B\n";
    let pico = pico_spellings(&commons.consts, Some(header));
    if pico.get("enable_mtls") != Some(&set(&["Z_CONFIG_TLS_ENABLE_MTLS_KEY"]))
        || pico.get("root_ca_certificate_file")
            != Some(&set(&["Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY"]))
    {
        return Err(format!(
            "pico macros must pair by constant name, FILE unsuffixed; got {pico:?}"
        ));
    }
    if pico.contains_key("bind") {
        return Err("a key with no pico macro in the header must not be paired".to_string());
    }
    let wz = corpus_of(&[(
        concat!("crates/w/src/a", ".rs").to_string(),
        "// Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY named in a comment\n\
         fn f() { cfg.get(Z_CONFIG_TLS_ENABLE_MTLS_KEY); }\n",
    )]);
    if wz_pico_macro_reads(&crate_code(&wz)?) != set(&["Z_CONFIG_TLS_ENABLE_MTLS_KEY"]) {
        return Err("a pico macro only in a comment must not count as read".to_string());
    }
    let keys = keys_of(&[("tls", &["bind", "enable_mtls", "root_ca_certificate_file"])]);
    let mut tls_spell = Spellings::new();
    tls_spell.entry("tls".to_string()).or_default().insert(
        "root_ca_certificate_file".to_string(),
        set(&["transport/link/tls/root_ca_certificate"]),
    );
    let honoured = set(&["transport/link/tls/root_ca_certificate"]);
    let reasons = reasons_of(&[("transport-link-tls", "PARTIAL: `bind` is unread")]);
    let mtls = set(&["Z_CONFIG_TLS_ENABLE_MTLS_KEY"]);
    let (got, read, named) = findings_for(
        &keys,
        &BTreeSet::new(),
        &reasons,
        &ReadBy {
            spellings: Some(&tls_spell),
            honoured: Some(&honoured),
            pico: Some(&pico),
            pico_read: Some(&mtls),
        },
    );
    if !got.is_empty() || (read, named) != (2, 1) {
        return Err(format!(
            "config and pico spellings must each count as READ and a backticked name must pay for \
             the rest; got {got:?} / {read} / {named}"
        ));
    }
    let nothing = BTreeSet::new();
    let (got, _, _) = findings_for(
        &keys,
        &BTreeSet::new(),
        &reasons,
        &ReadBy {
            spellings: Some(&tls_spell),
            honoured: Some(&nothing),
            pico: Some(&pico),
            pico_read: Some(&nothing),
        },
    );
    if !got.iter().any(|f| f.contains("`enable_mtls`"))
        || !got.iter().any(|f| f.contains("`root_ca_certificate_file`"))
    {
        return Err(format!(
            "with neither spelling read, both keys must be findings; got {got:?}"
        ));
    }
    let (got, _, _) = findings_for(
        &keys_of(&[("udp", &["bind"])]),
        &BTreeSet::new(),
        &reasons_of(&[("transport-link-udp", "PARTIAL: see bind_multicast")]),
        &ReadBy::default(),
    );
    if !got.iter().any(|f| f.contains("`bind`")) {
        return Err(format!(
            "`bind` inside `bind_multicast` must NOT name the key; only the backticked key does; \
             got {got:?}"
        ));
    }
    Ok(())
}

/// An upstream tree with no config block grades nothing.
fn selftest_empty() -> Result<(), String> {
    let (keys, _) = upstream_keys(&corpus_of(&[]))?;
    if keys.values().map(Vec::len).sum::<usize>() != 0 {
        return Err("an empty tree is not empty".to_string());
    }
    Ok(())
}

/// The shared-declaration counter, both ways.
fn selftest_shared() -> Result<(), String> {
    let got = shared_declaration_credits(
        &keys_of(&[
            ("tls", &["bind", "solo"]),
            ("quic", &["bind"]),
            ("udp", &["bind"]),
        ]),
        &set(&["bind", "solo"]),
    );
    if got != (1, 3) {
        return Err(format!(
            "the shared-declaration counter must read (1 key, 3 credits) there; got {got:?}"
        ));
    }
    if shared_declaration_credits(&keys_of(&[("tls", &["solo"])]), &set(&["solo"])) != (0, 0) {
        return Err(
            "a key credited to ONE scheme rests on no shared declaration and must not \
                    be counted"
                .to_string(),
        );
    }
    if shared_declaration_credits(
        &keys_of(&[("tls", &["bind"]), ("quic", &["bind"])]),
        &set(&[]),
    ) != (0, 0)
    {
        return Err("an UNDECLARED key is not a credit at all, shared or otherwise".to_string());
    }
    Ok(())
}

fn selftest() -> Report {
    let mut report = Report::default();
    let steps: [fn() -> Result<(), String>; 6] = [
        selftest_seam_paths,
        selftest_upstream,
        selftest_declared,
        selftest_consumed,
        selftest_empty,
        selftest_shared,
    ];
    for step in steps {
        if let Err(message) = step() {
            report.out(format!(
                "upstream-link-config-keys: SELFTEST FAIL -- {message}"
            ));
            report.code = 1;
            return report;
        }
    }
    report.out(
        "upstream-link-config-keys: selftest OK -- the derivation reads upstream's own `pub mod \
         config` blocks; an unread AND unnamed key is refused (R2363's own defect); a named one is \
         accepted; a COMPLETE atom with an unread key is refused; a doc-comment mention is not a \
         reader; an upstream link crate with no wz owner is refused; an empty population is \
         empty; the shared-declaration counter counts credits not keys, ignores a solo credit and \
         ignores an undeclared key -- past one clean control",
    );
    report
}

// ---------------------------------------------------------------------------------------------
// The command line.

/// The script's docstring, its argparse description.
const DESCRIPTION: Docstring = r#"R2363 (no register item) — EVERY LOCATOR CONFIG KEY AN UPSTREAM LINK CRATE
DECLARES IS EITHER READ BY WZ OR NAMED AS THAT ATOM'S RESIDUAL.

## Why the citation says no item while the file answers for one

The debt this answers is open-debt item 15, the PARTIAL-atom track, and item 15
lives in the half of the register that is not the store, so there is no `debt-`
id to cite — the same standing `upstream_link_axis_gate.py` is in for item 593's
residue. The item is named in full here, which is what a reader grepping for it
will find.

## The class this exists for

`transport-link-unixpipe` carried the residual "does not model zenoh's
configurable `file_mask` locator parameter" for as long as it did because
NOTHING derived the population it belongs to. The key is one `pub const` in one
upstream link crate; whether wz reads it is one grep; and neither was ever run
together with the other. R2363 closed that key, and this is what stops the class
from coming back on the next link.

The population is upstream's, and it is small and exact: a zenoh link crate
declares its locator config vocabulary in a `pub mod config` block, and there
are exactly three such blocks at the pin — udp (`iface`, `join`, `ttl`), serial
(`baudrate`, `exclusive`, `tout`, `release_on_close`) and unixpipe
(`file_mask`). Nothing else in this tree derives that set.

## Two arms, one of which needs a checkout

  * The ORACLE arm reads the pinned upstream's `io/zenoh-links/**` and derives
    the (scheme, key) population. It needs a checkout, which is machine-local,
    so it SKIPS without one — and because a skip must not report green,
    `--require` turns that skip into a FAIL and the lane that HAS a checkout
    passes it. An empty population is a FAIL in both modes: a check whose
    subject vanished must not read as agreement.
  * For each key, the verdict is one of two, and the second is judged by a
    DIFFERENT artifact than the first:
      READ    — wz declares it as a locator config key, i.e. some
                `crates/**/src/**.rs` carries `const <NAME>: &str = "<key>";`.
                That is wz's own spelling for "this key has a reader":
                `TTL_KEY`, which the group locator parser (`parse_group_locator`)
                reads off a group endpoint, `SERIAL_BAUDRATE_KEY`, and
                `UNIXPIPE_FILE_MASK_KEY`, which the locator grammar reads for the
                unixpipe link. It is a declaration rather than a mention, so a key
                named only in a doc comment does not count.
      NAMED   — the atom `transport-link-<scheme>` NAMES the key in its live
                reason in the atomic store. That is the register admitting the
                gap, which is the honest state for a key wz has not built.
    A key that is neither is the finding: an ungraded gap, the debt-47 shape.

## Why the exemption cannot be an escape hatch

There is no table in this file to add a row to. "Not read" is paid for in the
STORE — a different artifact, mutated through a different primitive, and already
graded by `store_reason_citation_gate.py` and the depth-axis census. And the
second rule closes the loop the other way: an atom whose impl axis is COMPLETE
may have NO unread key, so a scheme cannot be declared finished while its own
vocabulary is unbuilt. Naming a key as a residual therefore costs the atom its
COMPLETE tag, which is exactly the price that makes the admission honest.

MEASURED at R2363, against the 1.10.0 pin: population 8. READ 5 (`iface`,
`join`, `ttl`, `baudrate`, and `file_mask` as of this round); NAMED 3 (serial's
`exclusive`, `tout`, `release_on_close`, which this round had to ADD to that
atom's reason — they were unread AND unnamed, and no instrument had ever looked).

## R2589 — the population was the wrong CLASS

"The keys a link DECLARES" is not "the keys a link READS". Every link crate also
reads keys declared in `zenoh-link-commons` (`bind`, `iface`, `dscp`, the TCP
buffers, the TLS and QUIC material), and `transport-link-udp` was reported clean
while wz read neither `bind` nor `dscp`. The population now follows each crate's
`use zenoh_link_commons::...` imports to the commons files that define what it
imports, and each commons file's own imports in turn. It does not match names: a
first attempt did, and generic method names connected every crate to every key.

READ gained two spellings, because wz reads some of this vocabulary under
other names. One is a zenoh-config path that upstream's `inspect_config` copies
into the key, which wz's `HONOURED_CONFIG_KEYS` carries. The other is a zenoh-pico
config macro a wz crate reads; that is how the C APIs' mTLS options arrive, and
without it the gate called mTLS unread in a tree that builds it. NAMED became the key in
backticks, because a consumed key like `bind` is a substring of prose that never
admits the gap.

MEASURED at R2589, identically under three hash seeds: population 87 (8 declared, 79
consumed), 45 read, 42 named. Four atoms tagged COMPLETE read keys wz reads under
no spelling, and were re-graded PARTIAL in the same push: `transport-link-tcp`
(4), `-tls` (11), `-quic` (10) and `-quic-datagram` (10). REMAINING WORK went from
46 to 50. `transport-link-udp` was found reaching commons QUIC for its RELIABLE
variant (`rel=1`, plaintext QUIC), which wz does not implement. Its reason names
the variant and that path's two MTU keys; the TLS keys are excluded by
`unsecure_quic_only`.

A first cut of this arm memoised a partial key set when it cut an import
cycle, and the same tree graded rc=1, 0, 1 on consecutive runs because set order
is randomised per process. `Commons.file_keys` is now a fixpoint over the whole
graph, and every measurement above was taken under explicit
`PYTHONHASHSEED` values.

## Open debt 813 -- the wz side was answered per SCHEME, and a scheme has paths

READ is a global `const` grep, so a key bound once anywhere credits every scheme
that consumes it, and a second path of the same scheme that applies the key
nowhere stays green. UDP multicast was exactly that: the unicast path's single
binding kept the scheme "reading" `bind` and `dscp` while the multicast
constructors applied neither, and the gate said nothing then or after the
product was repaired.

The PATH half asks the question per socket-creating function instead, and
derives everything it asks about from the code. The seam is the module that
declares `trait SocketOptionTarget` and the closure of functions that reach one
of its methods; the targets are the types that `impl` it; a path is a production
function that constructs one of them (or a stream wrapper or raw `Socket`, which
the seam cannot configure before they bind); and a path passes when it reaches
the seam, directly or through an unambiguously named helper. It needs no
upstream checkout, so it runs on every machine, and a path that carries no
locator option claims `LINK-SOCKET-SEAM-NOT-APPLICABLE` in a comment above the
function. MEASURED against the commit before UDP multicast honoured `bind` and
`dscp`, it names both multicast constructors; against this tree it names none.

It is a NECESSARY condition on a key being applied -- a path can reach the seam
and ignore `bind` -- and not a statement that the VALUE reaches its consumer,
which is open debt 726 and still open.
"#;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("read the real tree"),
    Arg::flag(&["--require"], "require")
        .help("the oracle arm must run; a missing checkout FAILs instead of skipping"),
    Arg::flag(&["--selftest"], "selftest").help("drive the verdicts"),
])
.description(DESCRIPTION);

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &UpstreamLinkConfigKeysGate;

/// The gate.
pub struct UpstreamLinkConfigKeysGate;

impl Gate for UpstreamLinkConfigKeysGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify upstream_link_config_keys_gate")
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

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx, false)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return selftest();
        }
        if args.flag("check") {
            return check(cx, args.flag("require"));
        }
        let mut report = Report::default();
        report.out(CLI.usage(prog));
        report.code = 2;
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "upstream_link_config_keys_gate");
    }

    #[test]
    fn upstream_link_config_keys_gate_grades_the_seam_paths_of_the_fixture_crate() {
        assert_eq!(selftest_seam_paths(), Ok(()));
    }

    #[test]
    fn upstream_link_config_keys_gate_derives_and_judges_the_declared_keys() {
        assert_eq!(selftest_upstream(), Ok(()));
    }

    #[test]
    fn upstream_link_config_keys_gate_credits_a_used_declaration_only() {
        assert_eq!(selftest_declared(), Ok(()));
    }

    #[test]
    fn upstream_link_config_keys_gate_follows_the_commons_imports() {
        assert_eq!(selftest_consumed(), Ok(()));
    }

    #[test]
    fn upstream_link_config_keys_gate_reads_an_empty_tree_as_empty() {
        assert_eq!(selftest_empty(), Ok(()));
    }

    #[test]
    fn upstream_link_config_keys_gate_counts_shared_credits() {
        assert_eq!(selftest_shared(), Ok(()));
    }

    #[test]
    fn upstream_link_config_keys_gate_selftest_prints_the_scripts_line() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .starts_with("upstream-link-config-keys: selftest OK -- "));
    }

    #[test]
    fn upstream_link_config_keys_gate_reads_use_trees_and_cfg_predicates() {
        assert_eq!(
            use_leaves("a::{b, c::{d as e}}"),
            vec![vec!["a", "b"], vec!["a", "c", "d"]]
        );
        assert_eq!(use_leaves("x::y as z"), vec![vec!["x", "y"]]);
        assert!(requires_test("all(test, feature = \"x\")"));
        assert!(!requires_test("not(test)"));
        assert!(!requires_test("any(test, unix)"));
        assert!(requires_test("any(test, all(test, x))"));
    }

    #[test]
    fn upstream_link_config_keys_gate_states_usage_when_no_mode_is_given() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert!(report
            .stdout
            .starts_with("usage: wz-verify upstream_link_config_keys_gate"));
        assert!(report.stderr.is_empty());
    }
}
