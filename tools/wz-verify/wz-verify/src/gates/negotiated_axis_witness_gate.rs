// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `negotiated-axis`: every handshake-negotiated axis is asserted somewhere, as a number a
//! command produces rather than a sentence a reply makes.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! negotiated_axis_witness_gate`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every handshake-negotiated axis is asserted somewhere, as a number a command produces rather
//! than a sentence a reply makes. The axes are derived from the source, not listed here, and each
//! must be read inside an assertion through a result accessor in the tests; an axis no assertion
//! reads, or an accessor two axes share so that one assertion stands for both, is a finding.
//!
//! # Differences from the script
//!
//! 1. The sources an assertion is looked for in are the corpus's `.rs` files under `crates/`
//!    (tracked, and untracked but not ignored), less those under a `target` or `vendor`
//!    directory. The script walks the disk (`rglob`), so it also reads an ignored file that is
//!    under neither.
//! 2. `WZ_REPO_ROOT` is not read: the tree is the one the gate is handed (`--root`).
//! 3. A missing `session_actions.rs` or `peer_init_caps.rs` ends the script with a traceback;
//!    here it ends with `negotiated-axis: FAIL -- <path> is not a file of the tree`, exit 1. A
//!    file that is not UTF-8 is read with its invalid bytes replaced.
//! 4. The selftest's fixture tree is an in-memory corpus, not a temporary directory.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates"],
    env: &[],
    outside: &[],
};

pub const ACTIONS_REL: &str = "crates/wz-session-core/src/session_actions.rs";
pub const CAPS_REL: &str = "crates/wz-session-core/src/peer_init_caps.rs";

/// The struct whose fields are the negotiable body parameters, and the slot that holds a
/// peer's decoded advertisement of them.
const CAPS_STRUCT: &str = "PeerInitCaps";
const CAPS_SLOT: &str = "inbound_peer_init_caps";

static NEGOTIATE_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^    pub fn (negotiate_[a-z0-9_]+_against_peer)\b",
        pyre::NONE,
    )
});
/// `pub fn NAME` at an impl's indentation.
static PUB_FN_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^    pub (?:const )?fn ([a-z0-9_]+)\b", pyre::NONE));
const SLOT_ACCESS: &str = r"(?:R::with_mutex(?:_mut)?\(&self\.|\bself\.fact_)";
static SLOT_WRITE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!("{SLOT_ACCESS}([a-z0-9_]+)"), pyre::NONE));
/// A row of the fact-door table: `fact_is_qos => is_qos: bool`.
static FACT_DOOR_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*fact_([a-z0-9_]+)\s*=>\s*([a-z0-9_.]+)\s*:", pyre::M));
static SETTER_CALL_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bself\.(set_[a-z0-9_]+)\(", pyre::NONE));
static METHOD_CALL_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bself\.([a-z0-9_]+)\(", pyre::NONE));
static SLOT_ASSIGN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?:R::with_mutex_mut\(&self\.|\bself\.fact_)([a-z0-9_]+)(?:,\s*|\()\|[a-z_]+\|\s*\*[a-z_]+\s*=[^=]",
        pyre::NONE,
    )
});
/// Every impl-level `fn`, public or not.
static ANY_FN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^    (?:pub(?:\([a-z]+\))? )?(?:const )?fn ([a-z0-9_]+)\b",
        pyre::NONE,
    )
});
const ASSERT_MACROS: [&str; 6] = [
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
];
static ASSERT_OPEN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"\b({})!\s*[\(\[\{{]", ASSERT_MACROS.join("|")),
        pyre::NONE,
    )
});
/// `let NAME = ...`: the one binding hop.
static LET_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\blet\s+(?:mut\s+)?([a-z_][a-z0-9_]*)\s*(?::[^=;]+)?=",
        pyre::NONE,
    )
});
static FN_HEAD_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\s*(?:pub(?:\([a-z]+\))? )?(?:async )?fn [a-z0-9_]+",
        pyre::NONE,
    )
});
static CAPS_STRUCT_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"pub struct {CAPS_STRUCT}\s*\{{(.*?)\n\}}"),
        pyre::S,
    )
});
static CAPS_FIELD_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*pub ([a-z0-9_]+):", pyre::M));
static DOOR_FORM_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"R::with_mutex_mut\(&self\.([a-z0-9_]+),\s*", pyre::NONE));

/// A pattern that matches `name` as a whole word.
fn word(name: &str) -> Re {
    Re::new(&format!(r"\b{}\b", pyre::escape(name)), pyre::NONE)
}

/// The brace-matched block beginning at or after `lines[start]`.
fn block_from(lines: &[&str], start: usize) -> String {
    let mut depth = 0i64;
    let mut started = false;
    let mut body = Vec::new();
    for line in &lines[start..] {
        body.push(*line);
        for c in line.bytes() {
            if c == b'{' {
                depth += 1;
                started = true;
            } else if c == b'}' {
                depth -= 1;
            }
        }
        if started && depth <= 0 {
            break;
        }
    }
    body.join("\n")
}

/// Every impl-level function the pattern finds, mapped to its body (a later one of a name
/// replaces an earlier one, as a dict assignment does).
fn bodies_by(pattern: &Re, text: &str) -> BTreeMap<String, String> {
    let lines = py::splitlines(text);
    let mut out = BTreeMap::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some(m) = pattern.match_(line) {
            out.insert(m.g(1).to_string(), block_from(&lines, i));
        }
    }
    out
}

fn negotiation_methods(text: &str) -> Vec<String> {
    py::splitlines(text)
        .iter()
        .filter_map(|line| NEGOTIATE_RE.match_(line).map(|m| m.g(1).to_string()))
        .collect()
}

/// The slot a negotiation method writes, one hop deep.
fn written_slot(
    name: &str,
    bodies: &BTreeMap<String, String>,
    every_fn: &BTreeMap<String, String>,
) -> Option<String> {
    let body = bodies.get(name)?;
    if let Some(direct) = SLOT_WRITE_RE.search(body) {
        return Some(direct.g(1).to_string());
    }
    for setter in SETTER_CALL_RE.findall(body) {
        let Some(setter_body) = bodies.get(&setter) else {
            continue;
        };
        if let Some(hop) = SLOT_WRITE_RE.search(setter_body) {
            return Some(hop.g(1).to_string());
        }
    }
    for callee in METHOD_CALL_RE.findall(body) {
        let Some(callee_body) = every_fn.get(&callee) else {
            continue;
        };
        if let Some(hop) = SLOT_ASSIGN_RE.search(callee_body) {
            return Some(hop.g(1).to_string());
        }
    }
    None
}

fn reads_slot(slot: &str) -> Re {
    Re::new(
        &format!(r"(?:&self\.|\bself\.fact_){}\b", pyre::escape(slot)),
        pyre::NONE,
    )
}

fn is_mutator(name: &str) -> bool {
    name.starts_with("set_") || name.starts_with("negotiate_")
}

/// The `pub fn`s that read a slot: the result accessors for its axis.
fn accessors_reading(slot: &str, bodies: &BTreeMap<String, String>) -> Vec<String> {
    let needle = reads_slot(slot);
    bodies
        .iter()
        .filter(|(name, body)| !is_mutator(name) && needle.is_match(body))
        .map(|(name, _)| name.clone())
        .collect()
}

/// The `PeerInitCaps` fields: the body axis.
fn caps_fields(text: &str) -> Vec<String> {
    match CAPS_STRUCT_RE.search(text) {
        Some(m) => CAPS_FIELD_RE.findall(m.g(1)),
        None => Vec::new(),
    }
}

/// The `pub fn`s that read the peer-caps slot and name this field, each tagged shared when it
/// also names another body field.
fn body_accessors(
    field: &str,
    fields: &[String],
    bodies: &BTreeMap<String, String>,
) -> Vec<(String, bool)> {
    let slot = reads_slot(CAPS_SLOT);
    let named = word(field);
    let mut out = Vec::new();
    for (name, body) in bodies {
        if is_mutator(name) || !(slot.is_match(body) && named.is_match(body)) {
            continue;
        }
        let shared = fields
            .iter()
            .any(|other| other != field && word(other).is_match(body));
        out.push((name.clone(), shared));
    }
    out.sort();
    out
}

/// Every `assert!` family argument list, by bracket matching.
pub fn assert_arguments(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for m in ASSERT_OPEN_RE.finditer(text) {
        let open_at = m.end() - 1;
        let opener = bytes[open_at];
        let closer = match opener {
            b'(' => b')',
            b'[' => b']',
            _ => b'}',
        };
        let mut depth = 0i64;
        let mut in_str = false;
        let mut esc = false;
        for (k, &ch) in bytes.iter().enumerate().skip(open_at) {
            if esc {
                esc = false;
                continue;
            }
            if ch == b'\\' {
                esc = true;
                continue;
            }
            if ch == b'"' {
                in_str = !in_str;
                continue;
            }
            if in_str {
                continue;
            }
            if ch == opener {
                depth += 1;
            } else if ch == closer {
                depth -= 1;
                if depth == 0 {
                    out.push(&text[open_at + 1..k]);
                    break;
                }
            }
        }
    }
    out
}

/// Bodies of `fn`s at any indentation: the scope a binding hop lives in.
fn fn_blocks(text: &str) -> Vec<String> {
    let lines = py::splitlines(text);
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| FN_HEAD_RE.match_(line).is_some())
        .map(|(i, _)| block_from(&lines, i))
        .collect()
}

/// The text from `at` to the end of that statement.
fn statement_after(fn_text: &str, at: usize) -> &str {
    match fn_text[at..].find(';') {
        Some(end) => &fn_text[at..at + end + 1],
        None => &fn_text[at..],
    }
}

/// The files where an assertion reads this accessor, directly or one hop; `also` is a second
/// token the same assertion must carry.
pub fn witnesses(accessor: &str, sources: &[(String, &str)], also: Option<&str>) -> Vec<String> {
    let call = Re::new(
        &format!(r"\.\s*{}\s*\(", pyre::escape(accessor)),
        pyre::NONE,
    );
    let extra = also.map(word);
    let carries_extra = |arg: &str| extra.as_ref().is_none_or(|e| e.is_match(arg));
    let mut found = Vec::new();
    for (path, text) in sources {
        // The call names the accessor, so a text without its name holds no call.
        if !text.contains(accessor) || !call.is_match(text) {
            continue;
        }
        if assert_arguments(text)
            .iter()
            .any(|arg| call.is_match(arg) && carries_extra(arg))
        {
            found.push(path.clone());
            continue;
        }
        for block in fn_blocks(text) {
            let bound: BTreeSet<String> = LET_RE
                .finditer(&block)
                .iter()
                .filter(|m| call.is_match(statement_after(&block, m.end())))
                .map(|m| m.g(1).to_string())
                .collect();
            if bound.is_empty() {
                continue;
            }
            let bound: Vec<Re> = bound.iter().map(|b| word(b)).collect();
            let hit = assert_arguments(&block)
                .iter()
                .any(|arg| bound.iter().any(|b| b.is_match(arg)) && carries_extra(arg));
            if hit {
                found.push(path.clone());
                break;
            }
        }
    }
    found
}

/// The `.rs` files under `crates/`, by their path below it, less a `target` or `vendor`
/// tree's, in the script's order.
fn rust_sources(corpus: &Corpus) -> Result<Vec<(String, &str)>, String> {
    rust_sources_in(corpus, "crates")
}

/// `rust_sources(root / dir)`: the `.rs` files under `dir`, by their path below it, less a
/// `target` or `vendor` tree's, in the script's order.
pub fn rust_sources_in<'c>(
    corpus: &'c Corpus,
    dir: &str,
) -> Result<Vec<(String, &'c str)>, String> {
    let mut out = Vec::new();
    for file in corpus.rust_sources(dir) {
        let rel = &file.path()[dir.len() + 1..];
        let shown = format!("/{}", file.path());
        if shown.contains("/target/") || shown.contains("/vendor/") {
            continue;
        }
        out.push((rel.to_string(), file.text().map_err(|e| e.to_string())?));
    }
    // `sorted(rglob(..))` orders paths part by part, which is not the order of their strings.
    out.sort_by(|(a, _), (b, _)| a.split('/').cmp(b.split('/')));
    Ok(out)
}

/// An axis: its label, its slot, and its accessors, each with the token the same assertion
/// must also carry.
pub type Axis = (String, String, Vec<(String, Option<String>)>);

pub fn text_of<'c>(corpus: &'c Corpus, path: &str) -> Result<&'c str, String> {
    match corpus.text(path) {
        Ok(Some(text)) => Ok(text),
        Ok(None) => Err(format!("{path} is not a file of the tree")),
        Err(e) => Err(e.to_string()),
    }
}

/// The script's `run`: what it prints (all of it on stdout) and its exit code.
fn run(corpus: &Corpus) -> Report {
    match judge(corpus) {
        Ok(report) => report,
        Err(e) => Report::refused(format!("negotiated-axis: FAIL -- {e}")),
    }
}

/// The axes the two files derive (`base.run`'s first half, which `genuine_axis_witness_gate`
/// calls as `axes_of`), and the negotiation methods whose slot no rule resolves.
pub fn axes_of(actions: &str, caps: &str) -> (Vec<Axis>, Vec<String>) {
    let bodies = bodies_by(&PUB_FN_RE, actions);
    let every_fn = bodies_by(&ANY_FN_RE, actions);
    let mut axes: Vec<Axis> = Vec::new();
    let mut unresolved = Vec::new();
    for method in negotiation_methods(actions) {
        let Some(slot) = written_slot(&method, &bodies, &every_fn) else {
            unresolved.push(method);
            continue;
        };
        let accessors = accessors_reading(&slot, &bodies)
            .into_iter()
            .map(|a| (a, None))
            .collect();
        axes.push((format!("ext:{method}"), slot, accessors));
    }
    let fields = caps_fields(caps);
    for field in &fields {
        let accessors = body_accessors(field, &fields, &bodies)
            .into_iter()
            .map(|(name, shared)| (name, shared.then(|| field.clone())))
            .collect();
        axes.push((format!("body:{field}"), field.clone(), accessors));
    }
    (axes, unresolved)
}

fn judge(corpus: &Corpus) -> Result<Report, String> {
    let actions = text_of(corpus, ACTIONS_REL)?;
    let caps = text_of(corpus, CAPS_REL)?;
    let (mut axes, unresolved) = axes_of(actions, caps);
    let mut failures = Vec::new();
    for m in FACT_DOOR_RE.finditer(actions) {
        let (door, path) = (m.g(1), m.g(2));
        if door != path.rsplit('.').next().unwrap_or(path) {
            failures.push(format!(
                "negotiated-axis: the door `fact_{door}` reaches `{path}`, and this gate reads a \
                 door as `fact_` and its field; name the door after its field"
            ));
        }
    }
    if axes.is_empty() {
        failures.push(format!(
            "negotiated-axis: the axis population is EMPTY -- neither {CAPS_STRUCT} nor a \
             `negotiate_*_against_peer` method resolved, so this gate would report green over \
             nothing"
        ));
    }
    for method in &unresolved {
        failures.push(format!(
            "negotiated-axis: {method} writes a slot this gate cannot resolve -- UNCLASSIFIED is \
             red, not a pass"
        ));
    }
    let sources = rust_sources(corpus)?;
    let mut report = Report::default();
    let mut witnessed = 0;
    axes.sort();
    for (axis, slot, accessors) in &axes {
        if accessors.is_empty() {
            failures.push(format!(
                "negotiated-axis: {axis} (slot `{slot}`) has NO result accessor -- the axis is \
                 unmeasurable, so it cannot be measured"
            ));
            continue;
        }
        let hits: Vec<(&str, String)> = accessors
            .iter()
            .flat_map(|(a, also)| {
                witnesses(a, &sources, also.as_deref())
                    .into_iter()
                    .map(move |f| (a.as_str(), f))
            })
            .collect();
        if let Some((acc, path)) = hits.first() {
            witnessed += 1;
            let more = if hits.len() > 1 {
                format!(" (+{} more)", hits.len() - 1)
            } else {
                String::new()
            };
            report.out(format!(
                "  negotiated-axis: {axis} witnessed by {acc}() in {path}{more}"
            ));
        } else {
            let spelled: Vec<String> = accessors
                .iter()
                .map(|(a, also)| match also {
                    Some(also) => format!("{a} (SHARED, needs `{also}` in the same assertion)"),
                    None => a.clone(),
                })
                .collect();
            failures.push(format!(
                "negotiated-axis: {axis} (slot `{slot}`) is NEGOTIATED and never ASSERTED -- \
                 accessors [{}] appear in no assertion, so nothing measures that the negotiated \
                 value is the one applied",
                spelled.join(", ")
            ));
        }
    }
    report.out(format!(
        "  negotiated-axis: {witnessed} of {} axis(es) asserted",
        axes.len()
    ));
    for line in &failures {
        report.out(format!("  {line}"));
    }
    report.code = u8::from(!failures.is_empty());
    Ok(report)
}

const FIXTURE_ACTIONS: &str = r#"
impl<R> SessionLinkActions<R> {
    pub fn negotiate_alpha_against_peer(&self, peer_offered: bool) {
        R::with_mutex_mut(&self.is_alpha, |s| *s &= peer_offered);
    }

    pub fn is_alpha(&self) -> bool {
        R::with_mutex_mut(&self.is_alpha, |s| *s)
    }

    pub fn negotiate_beta_against_peer(&self, peer: u8) {
        self.set_beta(peer);
    }

    pub fn set_beta(&self, v: u8) {
        R::with_mutex_mut(&self.beta_slot, |s| *s = Some(v));
    }

    pub fn negotiated_beta(&self) -> u8 {
        R::with_mutex_mut(&self.beta_slot, |s| s.unwrap_or(0))
    }

    pub fn negotiated_gamma_mask(&self) -> u64 {
        let peer = R::with_mutex_mut(&self.inbound_peer_init_caps, |slot| *slot);
        match peer {
            Some(p) => self.params.gamma_res.min(p.gamma_res),
            None => self.params.gamma_res,
        }
    }

    pub fn merged_params(&self) -> SessionInitParams {
        let peer = R::with_mutex_mut(&self.inbound_peer_init_caps, |slot| *slot);
        let mut params = self.params.clone();
        if let Some(p) = peer {
            params.gamma_res = params.gamma_res.min(p.gamma_res);
            params.delta_size = params.delta_size.min(p.delta_size);
        }
        params
    }
}
"#;

const FIXTURE_CAPS: &str = r#"
pub struct PeerInitCaps {
    pub gamma_res: u8,
    pub delta_size: u16,
}
"#;

const FIXTURE_TEST: &str = r#"
#[test]
fn alpha_is_asserted() {
    assert_eq!(
        actions.is_alpha(),
        true,
        "the negotiated alpha is what the session adopted"
    );
}

#[test]
fn beta_is_asserted_through_a_binding() {
    let level = actions.negotiated_beta();
    assert_eq!(level, 3, "the admitted level is what the session negotiates");
}
"#;

const FIXTURE_GAMMA_WITNESS: &str = r#"
#[test]
fn gamma_is_asserted() {
    assert_eq!(
        actions.negotiated_gamma_mask(),
        0xFF,
        "the negotiated SN ring is the min of the two advertisements"
    );
}
"#;

const FIXTURE_SHARED_NEAR_MISS: &str = r#"
#[test]
fn the_merge_runs_but_reads_the_other_field() {
    let p = actions.merged_params();
    assert_eq!(p.gamma_res, 1, "gamma capped to peer");
}
"#;

const FIXTURE_SHARED_WITNESS: &str = r#"
#[test]
fn delta_is_asserted_through_the_shared_accessor() {
    let p = actions.merged_params();
    assert_eq!(p.delta_size, 512, "delta_size capped to peer");
}
"#;

const FIXTURE_UNRESOLVED: &str = r#"
impl<R> SessionLinkActions<R> {
    pub fn negotiate_delta_against_peer(&self, peer: u8) {
        let _ = peer;
    }
}
"#;

const FIXTURE_HELPER_HOP: &str = r#"
impl<R> SessionLinkActions<R> {
    pub fn negotiate_epsilon_against_peer(&self, peer: u8) {
        if !self.is_alpha() {
            self.settle_epsilon(0);
            return;
        }
        self.settle_epsilon(peer);
    }

    fn settle_epsilon(&self, v: u8) {
        R::with_mutex_mut(&self.epsilon_slot, |s| *s = v);
    }

    pub fn negotiated_epsilon(&self) -> u8 {
        R::with_mutex_mut(&self.epsilon_slot, |s| *s)
    }
}
"#;

const FIXTURE_HELPER_READS: &str = r#"
impl<R> SessionLinkActions<R> {
    pub fn negotiate_epsilon_against_peer(&self, peer: u8) {
        let _ = peer;
        self.peek_epsilon();
    }

    fn peek_epsilon(&self) -> u8 {
        R::with_mutex_mut(&self.epsilon_slot, |s| *s)
    }

    pub fn negotiated_epsilon(&self) -> u8 {
        R::with_mutex_mut(&self.epsilon_slot, |s| *s)
    }
}
"#;

const FIXTURE_EPSILON_WITNESS: &str = r#"
#[test]
fn epsilon_is_asserted() {
    assert_eq!(actions.negotiated_epsilon(), 2, "the negotiated epsilon");
}
"#;

/// A fixture as the tree writes it since the session's facts went behind doors.
fn door_form(src: &str) -> String {
    DOOR_FORM_RE.sub(src, |m| format!("self.fact_{}(", m.g(1)))
}

/// One arm of the selftest: its number, what it shows, the exit code it expects, and the
/// actions and probe texts it runs over.
struct Arm {
    n: u8,
    what: &'static str,
    expect: u8,
    actions: String,
    probe: String,
}

fn arms() -> Vec<Arm> {
    let base = format!("{FIXTURE_TEST}{FIXTURE_SHARED_WITNESS}");
    let green = format!("{base}{FIXTURE_GAMMA_WITNESS}");
    let arm = |n, what, expect, actions: String, probe: String| Arm {
        n,
        what,
        expect,
        actions,
        probe,
    };
    vec![
        arm(
            1,
            "an unasserted axis must be RED",
            1,
            FIXTURE_ACTIONS.to_string(),
            base.clone(),
        ),
        arm(
            2,
            "assert it, and the gate must go GREEN",
            0,
            FIXTURE_ACTIONS.to_string(),
            green.clone(),
        ),
        arm(
            3,
            "an UNRESOLVED negotiation method is RED",
            1,
            format!("{FIXTURE_ACTIONS}{FIXTURE_UNRESOLVED}"),
            green.clone(),
        ),
        arm(
            4,
            "a SHARED accessor asserted on ANOTHER field is NOT a witness",
            1,
            FIXTURE_ACTIONS.to_string(),
            format!("{FIXTURE_TEST}{FIXTURE_GAMMA_WITNESS}{FIXTURE_SHARED_NEAR_MISS}"),
        ),
        arm(
            5,
            "the SAME accessor asserted on THIS field IS a witness",
            0,
            FIXTURE_ACTIONS.to_string(),
            format!("{FIXTURE_TEST}{FIXTURE_GAMMA_WITNESS}{FIXTURE_SHARED_WITNESS}"),
        ),
        arm(
            6,
            "a write in a PRIVATE helper, unasserted, is RED",
            1,
            format!("{FIXTURE_ACTIONS}{FIXTURE_HELPER_HOP}"),
            green.clone(),
        ),
        arm(
            7,
            "the same helper write, asserted, is GREEN -- so it RESOLVED",
            0,
            format!("{FIXTURE_ACTIONS}{FIXTURE_HELPER_HOP}"),
            format!("{green}{FIXTURE_EPSILON_WITNESS}"),
        ),
        arm(
            8,
            "a helper that only READS resolves nothing and is RED",
            1,
            format!("{FIXTURE_ACTIONS}{FIXTURE_HELPER_READS}"),
            format!("{green}{FIXTURE_EPSILON_WITNESS}"),
        ),
        arm(
            9,
            "the shapes written through fact doors, asserted, are GREEN",
            0,
            door_form(&format!("{FIXTURE_ACTIONS}{FIXTURE_HELPER_HOP}")),
            format!("{green}{FIXTURE_EPSILON_WITNESS}"),
        ),
        arm(
            10,
            "a helper that only READS its door resolves nothing and is RED",
            1,
            door_form(&format!("{FIXTURE_ACTIONS}{FIXTURE_HELPER_READS}")),
            format!("{green}{FIXTURE_EPSILON_WITNESS}"),
        ),
    ]
}

/// The run of one arm over its fixture tree.
fn run_arm(arm: &Arm) -> Report {
    let corpus = Corpus::in_memory([
        (CAPS_REL.to_string(), FIXTURE_CAPS.to_string()),
        (ACTIONS_REL.to_string(), arm.actions.clone()),
        (
            "crates/wz-runtime-tokio/tests/probe.rs".to_string(),
            arm.probe.clone(),
        ),
    ]);
    run(&corpus)
}

fn selftest() -> Report {
    let mut report = Report::default();
    for arm in arms() {
        report.out(format!("  selftest arm {} -- {}:", arm.n, arm.what));
        let got = run_arm(&arm);
        report.stdout.push_str(&got.stdout);
        report.stderr.push_str(&got.stderr);
        if got.code != arm.expect {
            report.out(format!(
                "  selftest FAIL: arm {} returned {}, expected {}",
                arm.n, got.code, arm.expect
            ));
            report.code = 1;
        }
    }
    report
}

/// The gate.
pub struct NegotiatedAxisWitness;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &NegotiatedAxisWitness;

impl Gate for NegotiatedAxisWitness {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify negotiated_axis_witness_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus),
            Err(e) => Report::refused(format!("negotiated-axis: FAIL -- {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's own `main`: its first argument is the mode, `--check` when there is none,
    /// and any later argument is not read.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv.first().map(String::as_str).unwrap_or("--check") {
            "--selftest" => self.selftest(cx),
            "--check" => self.check(cx),
            mode => {
                let mut report = Report {
                    code: 2,
                    ..Report::default()
                };
                report.err(format!(
                    "negotiated_axis_witness_gate: unknown argument {} -- use --check or --selftest",
                    py_str(mode)
                ));
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "negotiated_axis_witness_gate");
    }

    fn holds(n: u8) {
        let arm = arms().into_iter().find(|a| a.n == n).unwrap();
        let got = run_arm(&arm);
        assert_eq!(
            got.code, arm.expect,
            "arm {n}: {}\n{}",
            arm.what, got.stdout
        );
    }

    #[test]
    fn negotiated_axis_arm_1_an_unasserted_axis_is_red() {
        holds(1);
    }

    #[test]
    fn negotiated_axis_arm_2_an_asserted_axis_is_green() {
        holds(2);
    }

    #[test]
    fn negotiated_axis_arm_3_an_unresolved_method_is_red() {
        holds(3);
    }

    #[test]
    fn negotiated_axis_arm_4_a_shared_accessor_on_another_field_is_no_witness() {
        holds(4);
    }

    #[test]
    fn negotiated_axis_arm_5_a_shared_accessor_on_this_field_is_a_witness() {
        holds(5);
    }

    #[test]
    fn negotiated_axis_arm_6_a_private_helper_write_unasserted_is_red() {
        holds(6);
    }

    #[test]
    fn negotiated_axis_arm_7_a_private_helper_write_asserted_is_green() {
        holds(7);
    }

    #[test]
    fn negotiated_axis_arm_8_a_reading_helper_resolves_nothing() {
        holds(8);
    }

    #[test]
    fn negotiated_axis_arm_9_fact_doors_asserted_are_green() {
        holds(9);
    }

    #[test]
    fn negotiated_axis_arm_10_a_reading_door_resolves_nothing() {
        holds(10);
    }

    #[test]
    fn negotiated_axis_prints_what_witnesses_each_axis() {
        let arm = arms().into_iter().find(|a| a.n == 2).unwrap();
        let got = run_arm(&arm);
        assert_eq!(
            got.stdout,
            "  negotiated-axis: body:delta_size witnessed by merged_params() in wz-runtime-tokio/tests/probe.rs\n\
             \x20 negotiated-axis: body:gamma_res witnessed by negotiated_gamma_mask() in wz-runtime-tokio/tests/probe.rs\n\
             \x20 negotiated-axis: ext:negotiate_alpha_against_peer witnessed by is_alpha() in wz-runtime-tokio/tests/probe.rs\n\
             \x20 negotiated-axis: ext:negotiate_beta_against_peer witnessed by negotiated_beta() in wz-runtime-tokio/tests/probe.rs\n\
             \x20 negotiated-axis: 4 of 4 axis(es) asserted\n"
        );
    }

    #[test]
    fn negotiated_axis_selftest_passes_and_mirrors_its_argv() {
        assert_eq!(selftest().code, 0);
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let bad = GATE.main(&cx, &["--list".to_string()]);
        assert_eq!(bad.code, 2);
        assert_eq!(
            bad.stderr,
            "negotiated_axis_witness_gate: unknown argument '--list' -- use --check or --selftest\n"
        );
    }
}
