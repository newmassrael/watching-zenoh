// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `serde-format-surface`: the serialization format's type surface, derived from upstream's
//! codec and wz's by one parser and compared, five axes, an empty upstream population red.
//!
//! The gate Layers C0 and Z of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh serde_format_surface_gate`. It is the port of the script of the same name,
//! whose output it gave byte for byte; that script is deleted, and the rule is this file's. The
//! upstream file is read from the pinned checkout the anchor gate resolves ([`cite::pinned`]).
//!
//! # The rule
//!
//! The serialization format's type surface is derived from upstream's codec and wz's by one parser
//! and compared (`zenoh-ext/src/serialization.rs` @ `impl<T: Serialize> Serialize for Vec<T>` at
//! the pin, and `crates/wz-session-core/src/serde_codec.rs`). Five axes come out of the parse: the
//! impl targets, the numeric type list, the tuple arities, the two traits' method sets and the
//! serializer's public methods. A difference on any axis is a finding unless it is a declared
//! residual of the atom, and an empty upstream population fails.
//!
//! # Differences from the script
//!
//! 1. The pinned checkout is read as `Corpus::external` (its tracked files when it is a
//!    checkout's top level), where the script opens the path on disk: an untracked upstream file
//!    reads as missing.
//! 2. A file that is not UTF-8, the wz module missing under `--selftest`, or a checkout that
//!    cannot be listed end with one line on stderr, exit 1, where the script dies with a
//!    traceback (exit 1).
//! 3. The resolver's own failure is read as no checkout (exit 2), as the script's
//!    `except Exception` does.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Docstring, Gate, Origin, Reads, Report};
use crate::gates::upstream_citation_anchor_gate as cite;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-session-core/src/serde_codec.rs",
        "scripts/lib/upstream_feature_census.py",
    ],
    env: &[
        "CARGO_HOME",
        "HOME",
        "WZ_ARTIFACT_ROOT",
        "WZ_ORACLE_STORE",
        "XDG_CACHE_HOME",
        "ZENOHD_SRC",
    ],
    outside: &["the location of the tree", "the pinned upstream checkout"],
};

/// The wz side. One file: the codec is a single module by construction.
pub const WZ_REL: &str = "crates/wz-session-core/src/serde_codec.rs";

/// The upstream side, relative to the pinned checkout, in segments: a literal upstream path in a
/// tracked file is a citation, and a path a program opens cannot take the anchored form.
pub const UPSTREAM_PARTS: [&str; 3] = ["zenoh-ext", "src", "serialization.rs"];

fn upstream_rel() -> String {
    UPSTREAM_PARTS.join("/")
}

/// Upstream element -> the wz element that answers it. An alias is not a skip: the right-hand
/// side must be in wz's own derived set.
pub const TYPE_ALIASES: &[(&str, &str)] = &[("ZBytes", "Vec")];
pub const METHOD_ALIASES: &[(&str, &str)] = &[("deserialize_n_uninit", "deserialize_n")];

static IMPL_START: LazyLock<Re> = LazyLock::new(|| Re::new(r"^impl\b", pyre::M));
static FOR_SPLIT: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfor\b", pyre::NONE));
static WHERE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bwhere\b", pyre::NONE));
static HEAD: LazyLock<Re> = LazyLock::new(|| Re::new(r"[A-Za-z_][A-Za-z0-9_]*", pyre::NONE));
static IMPL_NUM: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^impl_num!\((?P<args>[^)]*)\)", pyre::M));
static IMPL_TUPLE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"impl_tuple!\((?P<args>.*?)\)", pyre::S));
static TUPLE_RECURSION: LazyLock<Re> = LazyLock::new(|| Re::new(r"impl_tuple!\(\s*@", pyre::S));
static UNIT_IMPL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^impl\s+Serialize\s+for\s+\(\)\s*\{", pyre::M));
static FN_NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+([a-z_][a-z0-9_]*)", pyre::NONE));
static PUB_FN_NAME: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bpub fn\s+([a-z_][a-z0-9_]*)", pyre::NONE));

/// `_strip_where`: an impl head without its trailing `where` clause.
fn strip_where(text: &str) -> &str {
    match WHERE.search(text) {
        Some(m) => &text[..m.start()],
        None => text,
    }
}

/// `_impl_heads`: each impl head, whitespace collapsed, brace excluded.
fn impl_heads(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for m in IMPL_START.finditer(src) {
        let Some(brace) = src[m.end()..].find('{') else {
            continue;
        };
        out.push(py::split_ws(&src[m.end()..m.end() + brace]).join(" "));
    }
    out
}

/// `canonical_type`: an impl target as a head token, one function for both trees; none for a
/// tuple (graded by arity) or a target that is no type.
pub fn canonical_type(raw: &str) -> Option<String> {
    let t = py::strip(py::strip(strip_where(raw)).trim_end_matches('{'));
    if t.is_empty() || t.starts_with('(') {
        return None;
    }
    if t.starts_with('&') {
        return Some("ref".to_string());
    }
    if t.starts_with('[') {
        return Some(if t.contains(';') { "array" } else { "slice" }.to_string());
    }
    let name = HEAD.match_(t)?.whole();
    let token = match name {
        "Cow" => {
            let inner = match t.find('<') {
                Some(at) => &t[at + 1..],
                None => t,
            };
            if inner.contains('[') {
                "cow_slice"
            } else {
                "cow_str"
            }
        }
        "Box" => {
            if t.contains('[') {
                "box_slice"
            } else {
                "box"
            }
        }
        other => other,
    };
    Some(token.to_string())
}

/// `parse_impls`: the `Serialize` and `Deserialize` targets, as canonical tokens.
pub fn parse_impls(src: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut ser = BTreeSet::new();
    let mut de = BTreeSet::new();
    for head in impl_heads(src) {
        let head = strip_where(&head);
        // A bound such as a higher-ranked `for<'a>` inside the generic list must not split.
        let mut rest = head;
        if rest.starts_with('<') {
            let mut depth = 0i64;
            for (i, ch) in rest.char_indices() {
                if ch == '<' {
                    depth += 1;
                } else if ch == '>' {
                    depth -= 1;
                    if depth == 0 {
                        rest = &rest[i + 1..];
                        break;
                    }
                }
            }
        }
        let Some(m) = FOR_SPLIT.search(rest) else {
            continue;
        };
        let (trait_, target) = (py::strip(&rest[..m.start()]), &rest[m.end()..]);
        let Some(token) = canonical_type(target) else {
            continue;
        };
        if trait_.starts_with("Serialize") {
            ser.insert(token);
        } else if trait_.starts_with("Deserialize") {
            de.insert(token);
        }
    }
    (ser, de)
}

/// `parse_impl_num`: the numeric types the `impl_num!` invocation covers.
pub fn parse_impl_num(src: &str) -> BTreeSet<String> {
    match IMPL_NUM.search(src) {
        Some(m) => m
            .g(1)
            .split(',')
            .map(py::strip)
            .filter(|a| !a.is_empty())
            .map(str::to_string)
            .collect(),
        None => BTreeSet::new(),
    }
}

/// `parse_tuple_arities`: the arities the `impl_tuple!` usage covers, in either dialect (one
/// recursive invocation, or one invocation per arity with the empty tuple a plain impl).
pub fn parse_tuple_arities(src: &str) -> BTreeSet<usize> {
    let mut arities = BTreeSet::new();
    let mut lengths = Vec::new();
    for m in IMPL_TUPLE.finditer(src) {
        let stripped = py::strip(m.g(1));
        // The macro's own recursion arms are not requests for an arity.
        if stripped.starts_with('@') {
            continue;
        }
        let n = stripped
            .split(',')
            .filter(|a| !py::strip(a).is_empty())
            .count();
        if n > 0 {
            lengths.push(n);
        }
    }
    let Some(&most) = lengths.iter().max() else {
        return arities;
    };
    if TUPLE_RECURSION.is_match(src) {
        arities.extend(0..=most);
    } else {
        arities.extend(lengths);
    }
    if UNIT_IMPL.is_match(src) {
        arities.insert(0);
    }
    arities
}

/// The brace-matched block whose `{` is the last byte of `m`'s match, and the names `names`
/// finds in it; empty when the block never closes.
fn names_in_block(src: &str, open_end: usize, names: &Re) -> BTreeSet<String> {
    let start = open_end - 1;
    let mut depth = 0i64;
    for (i, b) in src.bytes().enumerate().skip(start) {
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return names.findall(&src[start..=i]).into_iter().collect();
            }
        }
    }
    BTreeSet::new()
}

/// `parse_trait_methods`: the method names declared inside `pub trait <trait_>`.
pub fn parse_trait_methods(src: &str, trait_: &str) -> BTreeSet<String> {
    let head = Re::new(
        &format!(r"^pub trait {}[^\n{{]*\{{", pyre::escape(trait_)),
        pyre::M,
    );
    match head.search(src) {
        Some(m) => names_in_block(src, m.end(), &FN_NAME),
        None => BTreeSet::new(),
    }
}

/// `parse_inherent_methods`: the `pub fn` names on `impl [<generics>] <type_name>[<args>]`.
pub fn parse_inherent_methods(src: &str, type_name: &str) -> BTreeSet<String> {
    let head = Re::new(
        &format!(
            r"^impl(?:<[^\n]*?>)?\s+{}(?:<[^\n{{]*?>)?\s*\{{",
            pyre::escape(type_name)
        ),
        pyre::M,
    );
    match head.search(src) {
        Some(m) => names_in_block(src, m.end(), &PUB_FN_NAME),
        None => BTreeSet::new(),
    }
}

/// One derived population and its verdict.
struct Axis {
    name: &'static str,
    upstream: BTreeSet<String>,
    wz: BTreeSet<String>,
    aliases: &'static [(&'static str, &'static str)],
    /// The key the script sorts the upstream items by (`render`).
    render: fn(&str) -> String,
}

fn as_is(item: &str) -> String {
    item.to_string()
}

/// `f"{n:03d}"`.
fn three_digits(item: &str) -> String {
    format!("{item:0>3}")
}

fn numbers(set: BTreeSet<usize>) -> BTreeSet<String> {
    set.into_iter().map(|n| n.to_string()).collect()
}

impl Axis {
    fn new(name: &'static str, upstream: BTreeSet<String>, wz: BTreeSet<String>) -> Axis {
        Axis {
            name,
            upstream,
            wz,
            aliases: &[],
            render: as_is,
        }
    }

    fn aliased(mut self, aliases: &'static [(&'static str, &'static str)]) -> Axis {
        self.aliases = aliases;
        self
    }

    /// Each upstream item wz does not answer, with the wz item it was held to.
    fn missing(&self) -> Vec<(String, String)> {
        let mut items: Vec<&String> = self.upstream.iter().collect();
        items.sort_by_key(|item| (self.render)(item));
        let mut out = Vec::new();
        for item in items {
            let want = self
                .aliases
                .iter()
                .find(|(from, _)| from == item)
                .map_or(item.as_str(), |&(_, to)| to);
            if !self.wz.contains(want) {
                out.push((item.clone(), want.to_string()));
            }
        }
        out
    }
}

/// `grade`: the exit code and the report lines.
pub fn grade(upstream_src: &str, wz_src: &str) -> (u8, Vec<String>) {
    let (up_ser, up_de) = parse_impls(upstream_src);
    let (wz_ser, wz_de) = parse_impls(wz_src);
    let mut tuples = Axis::new(
        "tuple arities",
        numbers(parse_tuple_arities(upstream_src)),
        numbers(parse_tuple_arities(wz_src)),
    );
    tuples.render = three_digits;
    let axes = [
        Axis::new("Serialize impl targets", up_ser, wz_ser).aliased(TYPE_ALIASES),
        Axis::new("Deserialize impl targets", up_de, wz_de).aliased(TYPE_ALIASES),
        Axis::new(
            "impl_num! numeric types",
            parse_impl_num(upstream_src),
            parse_impl_num(wz_src),
        ),
        tuples,
        Axis::new(
            "Serialize trait methods",
            parse_trait_methods(upstream_src, "Serialize"),
            parse_trait_methods(wz_src, "Serialize"),
        )
        .aliased(METHOD_ALIASES),
        Axis::new(
            "Deserialize trait methods",
            parse_trait_methods(upstream_src, "Deserialize"),
            parse_trait_methods(wz_src, "Deserialize"),
        )
        .aliased(METHOD_ALIASES),
        Axis::new(
            "ZSerializer public methods",
            parse_inherent_methods(upstream_src, "ZSerializer"),
            parse_inherent_methods(wz_src, "ZSerializer"),
        ),
        Axis::new(
            "ZDeserializer public methods",
            parse_inherent_methods(upstream_src, "ZDeserializer"),
            parse_inherent_methods(wz_src, "ZDeserializer"),
        ),
    ];
    let mut lines = Vec::new();
    let mut failed = false;
    for axis in &axes {
        if axis.upstream.is_empty() {
            lines.push(format!(
                "  serde-format-surface: FAIL -- the upstream population for `{}` is EMPTY. The \
                 parser read nothing, so this is a claim about the READER, not about wz.",
                axis.name
            ));
            failed = true;
            continue;
        }
        let missing = axis.missing();
        if !missing.is_empty() {
            failed = true;
            for (item, want) in &missing {
                let via = if item == want {
                    String::new()
                } else {
                    format!(" (via alias -> `{want}`)")
                };
                lines.push(format!(
                    "  serde-format-surface: FAIL -- upstream carries `{item}` on axis `{}`{via} \
                     and wz does not.",
                    axis.name
                ));
            }
        }
        let verdict = if missing.is_empty() {
            "covered".to_string()
        } else {
            format!("MISSING {}", missing.len())
        };
        lines.push(format!(
            "  serde-format-surface: {}: {} upstream / {} wz -- {verdict}",
            axis.name,
            axis.upstream.len(),
            axis.wz.len()
        ));
    }
    (u8::from(failed), lines)
}

/// A synthetic upstream that exercises every axis, used only by `--selftest`.
pub const FIXTURE_UPSTREAM: &str = "
pub trait Serialize {
    fn serialize(&self, serializer: &mut ZSerializer);
    fn serialize_n(slice: &[Self], serializer: &mut ZSerializer) where Self: Sized {}
}
pub trait Deserialize: Sized {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, E>;
    fn deserialize_n(in_place: &mut [Self], d: &mut ZDeserializer) -> R {}
    fn deserialize_n_uninit<'a>(in_place: &'a mut [MaybeUninit<Self>]) -> R {}
}
impl ZSerializer {
    pub fn new() -> Self {}
    pub fn serialize<T: Serialize>(&mut self, t: T) {}
    pub fn serialize_iter<T: Serialize, I>(&mut self, iter: I) {}
    pub fn finish(self) -> ZBytes {}
}
impl<'a> ZDeserializer<'a> {
    pub fn new(zbytes: &'a ZBytes) -> Self {}
    pub fn done(&self) -> bool {}
    pub fn deserialize<T: Deserialize>(&mut self) -> R {}
    pub fn deserialize_iter<'b, T: Deserialize>(&'b mut self) -> R {}
}
impl Serialize for ZBytes {}
impl Serialize for bool {}
impl Deserialize for bool {}
impl<T: Serialize> Serialize for [T] {}
impl<T: Serialize, const N: usize> Serialize for [T; N] {}
impl<T: Deserialize, const N: usize> Deserialize for [T; N] {}
impl<'a, T: Serialize + 'a> Serialize for Cow<'a, [T]> where [T]: ToOwned {}
impl Serialize for Cow<'_, str> {}
impl<T: Serialize> Serialize for Box<[T]> {}
impl<T: Deserialize> Deserialize for Box<[T]> {}
impl<T: Serialize> Serialize for Vec<T> {}
impl<T: Deserialize> Deserialize for Vec<T> {}
impl<T: Serialize> Serialize for HashSet<T> {}
impl<T: Deserialize> Deserialize for HashSet<T> {}
impl<T: Serialize> Serialize for BTreeSet<T> {}
impl<T: Deserialize> Deserialize for BTreeSet<T> {}
impl<K, V> Serialize for HashMap<K, V> {}
impl<K, V> Deserialize for HashMap<K, V> {}
impl<K, V> Serialize for BTreeMap<K, V> {}
impl<K, V> Deserialize for BTreeMap<K, V> {}
impl Serialize for str {}
impl Serialize for String {}
impl Deserialize for String {}
impl Serialize for VarInt<usize> {}
impl Deserialize for VarInt<usize> {}
impl_num!(i8, u8, f32);
impl_tuple!(T0 / 0, T1 / 1, T2 / 2);
";

/// The selftest's rows over a wz module: each its name, the exit code it got and the one it
/// wants.
pub fn selftest_rows(wz_src: &str) -> Vec<(String, u8, u8)> {
    let mut rows = vec![(
        "full fixture vs the live wz module".to_string(),
        grade(FIXTURE_UPSTREAM, wz_src).0,
        0,
    )];
    let no_impls = Re::new(r"^impl .*$", pyre::M).sub_str(FIXTURE_UPSTREAM, "");
    let no_traits = Re::new(r"pub trait \w+[^{]*\{.*?\n\}", pyre::S).sub_str(FIXTURE_UPSTREAM, "");
    let floors = [
        ("no impls", no_impls),
        (
            "no impl_num!",
            FIXTURE_UPSTREAM.replace("impl_num!(i8, u8, f32);", ""),
        ),
        (
            "no impl_tuple!",
            FIXTURE_UPSTREAM.replace("impl_tuple!(T0 / 0, T1 / 1, T2 / 2);", ""),
        ),
        ("no traits", no_traits),
        ("empty upstream", String::new()),
    ];
    for (name, src) in &floors {
        rows.push((format!("floor `{name}` must FAIL"), grade(src, wz_src).0, 1));
    }
    let grown = format!("{FIXTURE_UPSTREAM}\nimpl Serialize for SomethingNew {{}}\n");
    rows.push((
        "an upstream addition must FAIL".to_string(),
        grade(&grown, wz_src).0,
        1,
    ));
    let wz_no_vec = wz_src.replace(
        "impl<T: Serialize> Serialize for Vec<T> {",
        "impl<T: Serialize> Serialize for Nothing<T> {",
    );
    rows.push((
        "an alias whose target is gone must FAIL".to_string(),
        grade(FIXTURE_UPSTREAM, &wz_no_vec).0,
        1,
    ));
    rows
}

fn selftest_over(wz_src: &str) -> Report {
    let mut report = Report::default();
    let rows = selftest_rows(wz_src);
    let mut bad = 0;
    for (name, got, want) in &rows {
        let ok = got == want;
        if !ok {
            bad += 1;
        }
        report.out(format!(
            "  serde-format-surface selftest: {} {name} (rc={got}, want {want})",
            if ok { "ok  " } else { "FAIL" }
        ));
    }
    if bad > 0 {
        report.out(format!(
            "  serde-format-surface: SELFTEST FAILED -- {bad} row(s)"
        ));
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  serde-format-surface: selftest ok -- {} row(s)",
        rows.len()
    ));
    report
}

/// The wz module, strictly decoded; none when the tree has no such file.
fn wz_source(corpus: &Corpus) -> Result<Option<&str>, String> {
    corpus.text(WZ_REL).map_err(|e| e.to_string())
}

fn selftest(cx: &Context) -> Report {
    let wz_src = match cx.corpus().map_err(|e| e.to_string()).and_then(wz_source) {
        Ok(Some(text)) => text,
        Ok(None) => return Report::refused(format!("{WZ_REL}: no such file in the tree")),
        Err(e) => return Report::refused(e),
    };
    selftest_over(wz_src)
}

/// The upstream checkout as the check reads it: where it is shown, and its files.
pub struct Upstream<'u> {
    pub root: String,
    pub corpus: &'u Corpus,
}

/// The script's check over a tree and the pinned checkout (none when none is reachable).
pub fn check_over(corpus: &Corpus, upstream: Option<Upstream>) -> Result<Report, String> {
    let mut report = Report::default();
    let Some(wz_src) = wz_source(corpus)? else {
        report.out(format!(
            "  serde-format-surface: FAIL -- wz source missing at {WZ_REL}"
        ));
        report.code = 2;
        return Ok(report);
    };
    let Some(upstream) = upstream else {
        report.out(
            "  serde-format-surface: FAIL -- no pinned zenoh checkout is reachable, so NOTHING \
             was graded. Provision one (build-zenohd.sh) or point ZENOHD_SRC at a checkout of \
             the pinned tag.",
        );
        report.code = 2;
        return Ok(report);
    };
    let rel = upstream_rel();
    let Some(up_src) = upstream.corpus.text(&rel).map_err(|e| e.to_string())? else {
        report.out(format!(
            "  serde-format-surface: FAIL -- the pinned checkout at {} has no {rel}, so the \
             upstream population could not be read.",
            upstream.root
        ));
        report.code = 2;
        return Ok(report);
    };
    let (code, lines) = grade(up_src, wz_src);
    for line in &lines {
        report.out(line);
    }
    report.out(format!(
        "  serde-format-surface: upstream = {}",
        Path::new(&upstream.root).join(&rel).display()
    ));
    report.code = code;
    Ok(report)
}

fn check(cx: &Context) -> Report {
    check_tree(cx).unwrap_or_else(Report::refused)
}

fn check_tree(cx: &Context) -> Result<Report, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    // The script reads any failure of the resolver as no checkout.
    let Some(pin) = cite::pinned(cx).ok().flatten() else {
        return check_over(corpus, None);
    };
    let up = pin.tree()?;
    let root = pin.shown().to_string();
    check_over(corpus, Some(Upstream { root, corpus: &up }))
}

/// The script's docstring, its argparse description.
const DESCRIPTION: Docstring = r#"R2362 (no register item) -- the Zenoh Serialization Format's TYPE SURFACE
must be derived from upstream, not listed by hand.

The citation is `no register item` in the sense `gate_provenance_lint.py` uses:
this gate closes the `ext-pubsub-serde-codec` atom, which lives in the store's
ATOM inventory rather than under a `debt-` id, so there is no carry number to
name. It is stated here rather than left to silence.

## Why a gate, and why this shape

`ext-pubsub-serde-codec` is a FORMAT re-implementation: wz's `serde_codec`
answers zenoh-ext's `serialization.rs` type for type. What a format codec owes
is therefore a POPULATION -- the set of types the format can carry -- and until
this gate the population lived in one place only: the atom's residual prose,
which named `[T; N]`, `Box<[T]>`, `Cow<[T]>`, `Cow<str>`, `ZBytes`,
`HashMap`/`HashSet`, the tuple arities and the bulk hooks. That list was
written by whoever last read the upstream file. It is a record of what someone
NOTICED, and `cargo test` cannot fail on a type that is simply absent -- an
unimplemented `Serialize` is a compile error only at a call site nobody wrote.

So the gate DERIVES both populations by parsing, with the SAME parser:

  * upstream: `zenoh-ext/src/serialization.rs`
              @ `impl<T: Serialize> Serialize for Vec<T>` in the pinned checkout,
  * wz:       `crates/wz-session-core/src/serde_codec.rs`,

and compares. Five axes come out of that parse, each one a thing the format
surface is actually made of:

  1. `Serialize` / `Deserialize` impl targets, canonicalised to a head token.
  2. The `impl_num!` numeric type list.
  3. The tuple ARITIES the `impl_tuple!` invocation covers.
  4. The two traits' own method sets (the bulk hooks live here).
  5. `ZSerializer` / `ZDeserializer` public method sets (the streaming half
     lives here).

The canonicaliser is not a hand-written population: it is one function applied
to BOTH files, so a type upstream adds shows up on the upstream side with no
edit here. The only hand-written thing is the ALIAS table, and an alias is not
a skip -- it names the wz counterpart and the gate then REQUIRES that
counterpart to be present. `ZBytes` aliases to `Vec`, because wz's payload
container is `Vec<u8>`; if wz ever loses `impl Serialize for Vec<T>` the alias
fails with it.

## Population zero is a FAIL

Every axis refuses an empty upstream set. A parser that silently matched
nothing would report green over a file it could not read, which is the failure
mode this tree has paid for repeatedly. `--selftest` drives each floor on its
own: an upstream fixture with each axis emptied in turn must FAIL, and the
full fixture must pass.

## Exit codes

  0  every upstream element is answered
  1  something upstream carries has no wz counterpart, or a floor is empty
  2  the inputs could not be READ (no pinned checkout, or a missing file) --
     distinguished from 1 because a gate that cannot read its input must not
     report a verdict about the tree.
"#;

const CLI: Cli = Cli::new(&[Arg::flag(&["--selftest"], "selftest")
    .help("drive the gate over a synthetic upstream, no checkout needed")])
.description(DESCRIPTION);

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SerdeFormatSurface;

/// The gate.
pub struct SerdeFormatSurface;

impl Gate for SerdeFormatSurface {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify serde_format_surface_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx)
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match CLI.parse(prog(self), argv) {
            Ok(args) if args.flag("selftest") => selftest(cx),
            Ok(_) => check(cx),
            Err(stop) => stop.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "serde_format_surface_gate");
    }

    /// A wz module that answers every axis of the fixture, in wz's per-arity dialect.
    const WZ_FIXTURE: &str = "
pub trait Serialize {
    fn serialize(&self, serializer: &mut ZSerializer);
    fn serialize_n(slice: &[Self], serializer: &mut ZSerializer) {}
}
pub trait Deserialize: Sized {
    fn deserialize(deserializer: &mut ZDeserializer) -> Result<Self, E>;
    fn deserialize_n(out: &mut Vec<Self>, n: usize, d: &mut ZDeserializer) -> R {}
}
impl ZSerializer {
    pub fn new() -> Self {}
    pub fn serialize<T: Serialize>(&mut self, t: T) {}
    pub fn serialize_iter<T: Serialize, I>(&mut self, iter: I) {}
    pub fn finish(self) -> Vec<u8> {}
}
impl<'a> ZDeserializer<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {}
    pub fn done(&self) -> bool {}
    pub fn deserialize<T: Deserialize>(&mut self) -> R {}
    pub fn deserialize_iter<'b, T: Deserialize>(&'b mut self) -> R {}
}
impl Serialize for bool {}
impl Deserialize for bool {}
impl<T: Serialize> Serialize for [T] {}
impl<T: Serialize, const N: usize> Serialize for [T; N] {}
impl<T: Deserialize, const N: usize> Deserialize for [T; N] {}
impl<'a, T: Serialize> Serialize for Cow<'a, [T]> {}
impl Serialize for Cow<'_, str> {}
impl<T: Serialize> Serialize for Box<[T]> {}
impl<T: Deserialize> Deserialize for Box<[T]> {}
impl<T: Serialize> Serialize for Vec<T> {
}
impl<T: Deserialize> Deserialize for Vec<T> {}
impl<T: Serialize> Serialize for HashSet<T> {}
impl<T: Deserialize> Deserialize for HashSet<T> {}
impl<T: Serialize> Serialize for BTreeSet<T> {}
impl<T: Deserialize> Deserialize for BTreeSet<T> {}
impl<K, V> Serialize
    for HashMap<K, V>
where
    K: Serialize,
{}
impl<K, V> Deserialize for HashMap<K, V> {}
impl<K, V> Serialize for BTreeMap<K, V> {}
impl<K, V> Deserialize for BTreeMap<K, V> {}
impl Serialize for str {}
impl Serialize for String {}
impl Deserialize for String {}
impl Serialize for VarInt<usize> {}
impl Deserialize for VarInt<usize> {}
impl Serialize for () {}
impl_num!(i8, u8, f32, f64);
impl_tuple!(T0 / 0);
impl_tuple!(T0 / 0, T1 / 1);
impl_tuple!(T0 / 0, T1 / 1, T2 / 2);
";

    #[test]
    fn serde_format_surface_selftest_rows_hold() {
        let rows = selftest_rows(WZ_FIXTURE);
        assert_eq!(rows.len(), 8);
        for (name, got, want) in &rows {
            assert_eq!(got, want, "{name}");
        }
        let report = selftest_over(WZ_FIXTURE);
        assert_eq!(report.code, 0);
        assert!(report
            .stdout
            .ends_with("  serde-format-surface: selftest ok -- 8 row(s)\n"));
        assert!(report.stdout.starts_with(
            "  serde-format-surface selftest: ok   full fixture vs the live wz module (rc=0, \
             want 0)\n"
        ));
    }

    #[test]
    fn serde_format_surface_a_failed_row_is_named() {
        let report = selftest_over("");
        assert_eq!(report.code, 1);
        assert!(report.stdout.contains(
            "  serde-format-surface selftest: FAIL full fixture vs the live wz module (rc=1, \
             want 0)\n"
        ));
        assert!(report
            .stdout
            .ends_with("  serde-format-surface: SELFTEST FAILED -- 1 row(s)\n"));
    }

    #[test]
    fn serde_format_surface_canonicalises_both_dialects() {
        let cases = [
            ("&'a T", Some("ref")),
            ("[T; N]", Some("array")),
            ("[T]", Some("slice")),
            ("Cow<'a, [T]> where [T]: ToOwned", Some("cow_slice")),
            ("Cow<'_, str>", Some("cow_str")),
            ("Box<[T]>", Some("box_slice")),
            ("Box<T>", Some("box")),
            ("VarInt<usize>", Some("VarInt")),
            ("($($ty,)*)", None),
            ("  {", None),
            ("HashMap<K, V>", Some("HashMap")),
        ];
        for (raw, want) in cases {
            assert_eq!(canonical_type(raw).as_deref(), want, "{raw}");
        }
    }

    #[test]
    fn serde_format_surface_reads_a_head_across_lines_and_a_bound_with_for() {
        let src = "impl<T: Iterator<Item = for<'a> fn(&'a u8)>> Serialize\n    for Wrapper<T>\nwhere\n    T: Clone,\n{}\n";
        let (ser, de) = parse_impls(src);
        assert_eq!(ser.into_iter().collect::<Vec<_>>(), ["Wrapper"]);
        assert!(de.is_empty());
    }

    #[test]
    fn serde_format_surface_reads_both_tuple_dialects() {
        let recursive =
            "macro_rules! impl_tuple { (@x) => { impl_tuple!(@ a, b) } }\nimpl_tuple!(A, B, C);";
        assert_eq!(
            parse_tuple_arities(recursive)
                .into_iter()
                .collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        let per_arity = "impl_tuple!(A);\nimpl_tuple!(A, B);\nimpl Serialize for () {\n}";
        assert_eq!(
            parse_tuple_arities(per_arity)
                .into_iter()
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert!(parse_tuple_arities("impl Serialize for () {}").is_empty());
    }

    #[test]
    fn serde_format_surface_names_what_wz_lacks_and_an_empty_axis() {
        let upstream = "pub trait Serialize {\n    fn serialize(&self);\n    fn extra(&self);\n}\nimpl Serialize for ZBytes {}\nimpl_tuple!(@ a);\nimpl_tuple!(A, B, C, D, E, F, G, H, I, J, K, L);\n";
        let wz = "pub trait Serialize {\n    fn serialize(&self);\n}\n";
        let (code, lines) = grade(upstream, wz);
        assert_eq!(code, 1);
        assert_eq!(
            lines[0],
            "  serde-format-surface: FAIL -- upstream carries `ZBytes` on axis `Serialize impl \
             targets` (via alias -> `Vec`) and wz does not."
        );
        assert_eq!(
            lines[1],
            "  serde-format-surface: Serialize impl targets: 1 upstream / 0 wz -- MISSING 1"
        );
        assert_eq!(
            lines[2],
            "  serde-format-surface: FAIL -- the upstream population for `Deserialize impl \
             targets` is EMPTY. The parser read nothing, so this is a claim about the READER, \
             not about wz."
        );
        // The arities sort as the script renders them: 10 after 9.
        let tuples: Vec<&String> = lines
            .iter()
            .filter(|l| l.contains("on axis `tuple arities`"))
            .collect();
        assert_eq!(tuples.len(), 13);
        assert!(tuples[9].contains("`9`") && tuples[10].contains("`10`"));
        assert!(lines.contains(
            &"  serde-format-surface: Serialize trait methods: 2 upstream / 1 wz -- MISSING 1"
                .to_string()
        ));
    }

    #[test]
    fn serde_format_surface_check_states_what_it_could_not_read() {
        let tree = Corpus::in_memory([(WZ_REL.to_string(), WZ_FIXTURE.to_string())]);
        let report = check_over(&tree, None).expect("reads");
        assert_eq!(report.code, 2);
        assert!(report
            .stdout
            .contains("no pinned zenoh checkout is reachable"));

        let empty = Corpus::in_memory(Vec::<(String, String)>::new());
        let report = check_over(&empty, None).expect("reads");
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stdout,
            concat!(
                "  serde-format-surface: FAIL -- wz source missing at crates/wz-session-core/src/serde_codec.",
                "rs\n"
            )
        );

        let report = check_over(
            &tree,
            Some(Upstream {
                root: "/up".to_string(),
                corpus: &empty,
            }),
        )
        .expect("reads");
        assert_eq!(report.code, 2);
        assert!(report.stdout.starts_with(
            "  serde-format-surface: FAIL -- the pinned checkout at /up has no zenoh-ext/"
        ));

        let up = Corpus::in_memory([(upstream_rel(), FIXTURE_UPSTREAM.to_string())]);
        let report = check_over(
            &tree,
            Some(Upstream {
                root: "/up".to_string(),
                corpus: &up,
            }),
        )
        .expect("reads");
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report.stdout.ends_with(&format!(
            "  serde-format-surface: upstream = /up/{}\n",
            upstream_rel()
        )));
    }

    #[test]
    fn serde_format_surface_refuses_an_unknown_argument() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--check".to_string()]);
        assert_eq!(report.code, 2);
        assert!(report.stderr.ends_with(
            "wz-verify serde_format_surface_gate: error: unrecognized arguments: --check\n"
        ));
    }
}
