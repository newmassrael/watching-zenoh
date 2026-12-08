// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `transport-stats-surface`: the `transport-stats` counter surface is upstream's, read from
//! upstream's own `stats_default!` declarations at the pin and from wz's `DirectionReport`.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! transport_stats_surface_gate`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's. The pinned checkout is
//! the one [`upstream_citation_anchor_gate`] resolves, and the pin is the tree's
//! `UPSTREAM_VERSION`.
//!
//! # The rule
//!
//! The `transport-stats` counter surface is upstream's, and stays so after upstream moves. Both
//! sides are derived: upstream's from its own `stats_default!` declarations inside `init_stats` at
//! the pin, wz's from its `DirectionReport`. A counter or a label split on one side and not the
//! other is a finding, and an empty population on either side fails.
//!
//! # Differences from the script
//!
//! 1. The selftest's two checkout arms hand the fixture root to the resolver as an argument; the
//!    script sets `WZ_ZENOH_SRC` around the call and restores it.
//! 2. Upstream's file is read with undecodable bytes replaced (the anchor gate's reading of a
//!    pinned file); the script reads it strictly and stops with a traceback.
//! 3. wz's `stats.rs` is read from the corpus; a tree without it is refused with exit 1 where the
//!    script stops with a traceback, and so is a tree whose `upstream_feature_census.py` declares
//!    no `UPSTREAM_VERSION`, which the script cannot import.
//! 4. `~` in the hand-kept checkout's path comes from `HOME` only; the script asks the password
//!    database when `HOME` is unset.
//! 5. A scratch directory the selftest cannot make fails its arm; the script stops.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Tracer;

use crate::gate::{prog, Context, Docstring, Gate, Origin, Reads, Report};
use crate::gates::upstream_citation_anchor_gate::{
    checkout_at_pin, env, expanduser, pathlib_str, pinned, upstream_version, Pin, UPSTREAM,
};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-session-core/src/stats.rs",
        "scripts/lib/upstream_feature_census.py",
    ],
    env: &[
        "CARGO_HOME",
        "HOME",
        "WZ_ARTIFACT_ROOT",
        "WZ_ORACLE_STORE",
        "WZ_ZENOH_SRC",
        "XDG_CACHE_HOME",
        "ZENOHD_SRC",
    ],
    outside: &["the location of the tree", "the pinned upstream checkout"],
};

/// The script's docstring, its `argparse` description.
const DOC: Docstring = r#"R2371 (no register item) -- the `transport-stats` COUNTER SURFACE must be
upstream's, and it must stay upstream's after upstream moves.

The citation is `no register item` in the sense `oracle_pin_gate.py` uses: this
answers the `transport-stats` atom's residual directly rather than a numbered
open-debt row, so there is no store `debt-` id for `gate_provenance_lint.py` to
resolve. It is named in prose here instead.

## The class this exists for, and why a test could not hold it

R2332 measured this workspace's stats surface against the pin and found four
flat counters where upstream had rebuilt the whole thing as a label-indexed
registry: a MEDIUM split on the network-message counter, a SPACE split on four
payload kinds, and three interceptor-drop counters. None of that was visible
from inside the tree -- every wz test passed, because every wz test was written
against the four counters wz had.

That is the shape a unit test structurally cannot catch: the tree agreeing with
itself. The population has to come from UPSTREAM, and it has to be DERIVED from
upstream's own declaration rather than transcribed into a list here -- a list
here would be a second copy of upstream's surface, going stale exactly the way
the four counters did.

## Both sides are derived, and that is the point

  UPSTREAM  the `stats_default!` invocations inside upstream's `init_stats`
            declare every counter and its axis. Parsed from the pinned
            checkout; the local bindings the macro splices (`..payload_stats`,
            `..link_stats`) are resolved, so the set is the FLATTENED one the
            JSON actually carries.

  WZ        `DirectionReport`'s FIELDS plus the axis enums' `label()` arms.
            An array-typed field IS an axis (`[usize; StatMedium::COUNT]` is
            the medium split), and the payload field's two-dimensional type is
            what expands to the per-kind, per-space family.

Neither side is a hand-written list of counter names, so a gate that passes
means the two DERIVATIONS agree -- not that someone wrote the same names twice.

## Zero population is a FAILURE, not a pass

Both parses must yield counters. A gate whose population is empty reports green
for every possible tree, which is the trap this workspace has walked into often
enough to name it: a check that reads nothing is indistinguishable from a check
that found nothing wrong. An upstream restructure that this parser no longer
understands therefore REDS rather than silently passing.

## SKIP vs FAIL when the checkout is absent

The upstream half needs a real checkout, which is machine-local state (the
project guide's External references rule: never inherit "absent" from a note,
establish it). Absent, this SKIPs -- the arming flag `--require` is what a
hosted lane sets to turn that into a hard failure, the same split
`wz-verify sn_resolution_words` uses for the same reason.
"#;

/// Upstream's stats module, in segments: a path written whole here would enter the anchor gate's
/// bare population as a citation.
const UPSTREAM_REL: [&str; 4] = ["commons", "zenoh-stats", "src", "stats.rs"];

/// The wz side, in the tree.
const WZ_STATS_REL: &str = "crates/wz-session-core/src/stats.rs";

fn upstream_rel() -> String {
    UPSTREAM_REL.join("/")
}

/// One `stats_default!(...)` invocation and the local name it is bound to.
static DEFAULT_BIND: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"let\s+(?P<bind>\w+)\s*=\s*stats_default!\s*\((?P<args>.*?)\)\s*;",
        pyre::S,
    )
});
/// One entry of it: `name`, `name axis` or a `..other` splice.
static ENTRY: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:\.\.(?P<splice>\w+)|(?P<name>\w+)(?:\s+(?P<axis>\w+))?)\s*$",
        pyre::NONE,
    )
});
/// `DirectionReport`'s body.
static WZ_STRUCT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"pub struct DirectionReport\s*\{(?P<body>.*?)\n\}", pyre::S));
/// One field of it.
static WZ_FIELD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s{4}pub (?P<name>\w+):\s*(?P<ty>[^,]+),\s*$", pyre::M));
/// `StatMessage`'s label arms.
static WZ_LABEL_ARMS: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"impl StatMessage \{.*?pub const fn label\(self\) -> &'static str \{",
            r"(?P<arms>.*?)\n        \}"
        ),
        pyre::S,
    )
});
static WZ_ARM: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"StatMessage::\w+\s*=>\s*"(?P<label>\w+)""#, pyre::NONE));

/// A surface: counter name to its axis (`""` for a plain counter).
type Surface = BTreeMap<String, String>;
/// A side's counters: `(name, axis)` for both directions.
type Counters = BTreeSet<(String, String)>;

/// The hand-kept checkouts first, each taken only at `pin`, then the one `resolve` gives.
fn upstream_source(
    tracer: &Tracer,
    pin: &str,
    zenoh_src: Option<&str>,
    resolve: impl FnOnce() -> Result<Option<Pin>, String>,
) -> Result<Option<Pin>, String> {
    let up = tracer.outside(UPSTREAM);
    let mut roots = Vec::new();
    if let Some(root) = zenoh_src.filter(|r| !r.is_empty()) {
        roots.push(pathlib_str(root));
    }
    roots.push(pathlib_str(&format!(
        "{}/zenoh-ref",
        expanduser(tracer, "~")
    )));
    for root in roots {
        let cand = Path::new(&root).join(upstream_rel());
        if up.is_file(&cand) && checkout_at_pin(up, &root, pin) {
            return Ok(Some(Pin::at(&root, tracer, UPSTREAM)));
        }
    }
    Ok(resolve()?.filter(|pinned| pinned.is_file(&upstream_rel())))
}

/// `{counter: axis}` as upstream declares it, splices resolved; the last binding is the
/// flattened one the per-transport JSON carries.
fn upstream_surface(text: &str) -> Result<Surface, String> {
    let mut binds: Vec<(String, Surface)> = Vec::new();
    for m in DEFAULT_BIND.finditer(text) {
        let mut entries = Surface::new();
        for raw in m.g(2).split(',') {
            if py::strip(raw).is_empty() {
                continue;
            }
            let Some(em) = ENTRY.match_(raw) else {
                return Err(format!(
                    "unparsed stats_default! entry: {}",
                    py::py_repr_str(py::strip(raw))
                ));
            };
            if let Some(splice) = em.get(1) {
                let Some((_, spliced)) = binds.iter().find(|(name, _)| name == splice) else {
                    return Err(format!(
                        "splice of an unbound name: {}",
                        py::py_repr_str(splice)
                    ));
                };
                entries.extend(spliced.clone());
                continue;
            }
            entries.insert(em.g(2).to_string(), em.get(3).unwrap_or("").to_string());
        }
        let bind = m.g(1).to_string();
        match binds.iter_mut().find(|(name, _)| *name == bind) {
            Some(slot) => slot.1 = entries,
            None => binds.push((bind, entries)),
        }
    }
    Ok(binds.pop().map(|(_, entries)| entries).unwrap_or_default())
}

/// `{counter: axis}` as wz declares it, derived from the types.
fn wz_surface(text: &str) -> Result<Surface, String> {
    let Some(sm) = WZ_STRUCT.search(text) else {
        return Err("DirectionReport not found -- wz restructured its report type".to_string());
    };
    let Some(lm) = WZ_LABEL_ARMS.search(text) else {
        return Err("StatMessage::label not found -- wz restructured its axes".to_string());
    };
    let kinds: Vec<&str> = WZ_ARM.finditer(lm.g(1)).iter().map(|a| a.g(1)).collect();
    if kinds.is_empty() {
        return Err("StatMessage declares no payload kind".to_string());
    }
    let mut out = Surface::new();
    for f in WZ_FIELD.finditer(sm.g(1)) {
        let (name, ty) = (f.g(1), py::strip(f.g(2)));
        if ty.contains("PayloadCounters") {
            for kind in &kinds {
                out.insert(format!("z_{kind}_msgs"), "space".to_string());
                out.insert(format!("z_{kind}_pl_bytes"), "space".to_string());
            }
        } else if ty.starts_with('[') && ty.contains("StatMedium::COUNT") {
            out.insert(name.to_string(), "medium".to_string());
        } else if ty.starts_with('[') {
            return Err(format!(
                "{name}: an array field on an axis this gate cannot name ({ty})"
            ));
        } else {
            out.insert(name.to_string(), String::new());
        }
    }
    Ok(out)
}

/// `(name, axis)` for both directions, the comparable form.
fn counter_names(surface: &Surface) -> Counters {
    surface
        .iter()
        .flat_map(|(name, axis)| ["tx", "rx"].map(|d| (format!("{d}_{name}"), axis.clone())))
        .collect()
}

fn counter_line(name: &str, axis: &str) -> String {
    if axis.is_empty() {
        format!("    {name}")
    } else {
        format!("    {name} {{{axis}}}")
    }
}

/// Both sides' counters, or why one side cannot be read.
fn surfaces(upstream_text: &str, wz_text: &str) -> Result<(Counters, Counters), String> {
    let theirs = counter_names(&upstream_surface(upstream_text)?);
    Ok((theirs, counter_names(&wz_surface(wz_text)?)))
}

/// The whole verdict over the two texts: the exit code and the lines.
fn grade(upstream_text: &str, wz_text: &str) -> (u8, Vec<String>) {
    let (theirs, ours) = match surfaces(upstream_text, wz_text) {
        Ok(both) => both,
        Err(e) => return (1, vec![format!("  transport-stats-surface FAIL -- {e}")]),
    };
    if theirs.is_empty() {
        return (
            1,
            vec![concat!(
                "  transport-stats-surface FAIL -- upstream parsed to NO counter. Its",
                " stats module may have been restructured; read it before changing",
                " anything here. A population of zero would otherwise report green."
            )
            .to_string()],
        );
    }
    if ours.is_empty() {
        return (
            1,
            vec![concat!(
                "  transport-stats-surface FAIL -- wz parsed to NO counter, so this",
                " run compared nothing."
            )
            .to_string()],
        );
    }
    let missing: Vec<_> = theirs.difference(&ours).collect();
    let extra: Vec<_> = ours.difference(&theirs).collect();
    let mut rc = 0;
    let mut report = Vec::new();
    if !missing.is_empty() {
        rc = 1;
        report.push(format!(
            "  transport-stats-surface FAIL -- {} counter(s) upstream declares and wz does not \
             carry:",
            missing.len()
        ));
        report.extend(missing.iter().map(|(name, axis)| counter_line(name, axis)));
    }
    if !extra.is_empty() {
        rc = 1;
        report.push(format!(
            "  transport-stats-surface FAIL -- {} counter(s) wz carries and upstream does not \
             declare. A wz-local counter must not sit in this surface under an upstream-shaped \
             name:",
            extra.len()
        ));
        report.extend(extra.iter().map(|(name, axis)| counter_line(name, axis)));
    }
    report.push(format!(
        "  transport-stats-surface: {} counter(s) declared upstream, {} carried by wz, {} agreeing",
        theirs.len(),
        ours.len(),
        theirs.intersection(&ours).count()
    ));
    (rc, report)
}

/// The pin, or the refusal of a tree that declares none.
fn pin_of(cx: &Context) -> Result<String, Report> {
    upstream_version(cx).ok_or_else(|| {
        Report::refused(
            "  transport-stats-surface FAIL -- scripts/lib/upstream_feature_census.py declares no \
             UPSTREAM_VERSION",
        )
    })
}

fn cmd_check(cx: &Context, require: bool) -> Report {
    let pin = match pin_of(cx) {
        Ok(pin) => pin,
        Err(refused) => return refused,
    };
    let zenoh_src = env(cx.tracer(), "WZ_ZENOH_SRC");
    let src = match upstream_source(cx.tracer(), &pin, zenoh_src.as_deref(), || pinned(cx)) {
        Ok(src) => src,
        Err(e) => return Report::refused(format!("  transport-stats-surface FAIL -- {e}")),
    };
    let mut report = Report::default();
    let Some(src) = src else {
        if require {
            return Report::refused(format!(
                "  transport-stats-surface FAIL -- required, and no zenoh-stats source at {pin} \
                 was found (set WZ_ZENOH_SRC to a checkout of {pin}; a checkout of another \
                 release is passed over)."
            ));
        }
        report.out(
            "  transport-stats-surface SKIP -- no zenoh-stats source on this machine. The \
             in-tree derivation still holds the render together; what is unchecked here is \
             whether it is still UPSTREAM's set.",
        );
        return report;
    };
    let wz = match cx.corpus().map(|corpus| corpus.text(WZ_STATS_REL)) {
        Ok(Ok(Some(text))) => text,
        _ => {
            return Report::refused(format!(
                "  transport-stats-surface FAIL -- cannot read {WZ_STATS_REL}"
            ))
        }
    };
    let (rc, mut lines) = grade(&src.text(&upstream_rel()), wz);
    lines.push(format!("  transport-stats-surface: upstream read at {pin}"));
    for line in lines {
        if rc == 0 {
            report.out(line);
        } else {
            report.err(line);
        }
    }
    report.code = rc;
    report
}

const GOOD_UP: &str = concat!(
    "pub(crate) fn init_stats(json: &mut serde_json::Value, keys: &[String]) {\n",
    "    let link_stats = stats_default!(bytes, t_msgs, n_msgs medium, n_dropped);\n",
    "    let payload_stats = stats_default!(\n",
    "        z_put_msgs space,\n",
    "        z_put_pl_bytes space,\n",
    "    );\n",
    "    let transport_stats = stats_default!(\n",
    "        low_pass_dropped_msgs,\n",
    "        ..payload_stats,\n",
    "        ..link_stats,\n",
    "    );\n",
    "}\n"
);
const GOOD_WZ: &str = concat!(
    "pub struct DirectionReport {\n",
    "    pub bytes: usize,\n",
    "    pub t_msgs: usize,\n",
    "    pub n_msgs: [usize; StatMedium::COUNT],\n",
    "    pub n_dropped: usize,\n",
    "    pub payload: [[PayloadCounters; StatSpace::COUNT]; StatMessage::COUNT],\n",
    "    pub low_pass_dropped_msgs: usize,\n",
    "}\n",
    "impl StatMessage {\n",
    "    pub const fn label(self) -> &'static str {\n",
    "        match self {\n",
    "            StatMessage::Put => \"put\",\n",
    "        }\n",
    "    }\n",
    "}\n"
);

/// A case: what it breaks, the upstream text, the wz text and the exit code it must give.
type Case = (&'static str, String, String, u8);

fn cases() -> Vec<Case> {
    let up = GOOD_UP.to_string();
    let wz = GOOD_WZ.to_string();
    let dropped = "        low_pass_dropped_msgs,\n";
    let n_dropped = "    pub n_dropped: usize,\n";
    vec![
        ("the unmutated pair agrees", up.clone(), wz.clone(), 0),
        (
            "upstream adds a counter wz does not carry",
            up.replace(
                dropped,
                "        low_pass_dropped_msgs,\n        n_brand_new,\n",
            ),
            wz.clone(),
            1,
        ),
        (
            "wz drops a counter upstream declares",
            up.clone(),
            wz.replace(n_dropped, ""),
            1,
        ),
        (
            "wz invents a counter upstream does not declare",
            up.clone(),
            wz.replace(
                n_dropped,
                "    pub n_dropped: usize,\n    pub wz_invented: usize,\n",
            ),
            1,
        ),
        (
            "an AXIS is dropped on the wz side (the split silently flattens)",
            up.clone(),
            wz.replace(
                "    pub n_msgs: [usize; StatMedium::COUNT],\n",
                "    pub n_msgs: usize,\n",
            ),
            1,
        ),
        (
            "a payload KIND disappears from the wz axis enum",
            up.clone(),
            wz.replace("            StatMessage::Put => \"put\",\n", ""),
            1,
        ),
        ("upstream parses to nothing", String::new(), wz.clone(), 1),
        ("wz parses to nothing", up.clone(), String::new(), 1),
        (
            "an upstream entry this parser cannot read is a RESTRUCTURE, not a skip",
            up.replace(dropped, "        weird = 3 + 4,\n"),
            wz,
            1,
        ),
    ]
}

/// One checkout arm: whether a hand-kept checkout declaring `version` is taken (`Ok(true)`
/// when it is).
fn checkout_arm(
    tracer: &Tracer,
    pin: &str,
    version: &str,
    resolve: impl FnOnce() -> Result<Option<Pin>, String>,
) -> Result<bool, String> {
    let scratch = wz_corpus::scratch::TempDir::new("wz-transport-stats-surface-")
        .map_err(|e| e.to_string())?;
    let root = scratch.path.join(format!("zenoh-checkout-{version}"));
    let file = root.join(upstream_rel());
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&file, "// fixture\n").map_err(|e| e.to_string())?;
    std::fs::write(
        root.join("Cargo.toml"),
        format!("[workspace.package]\nversion = \"{version}\"\n"),
    )
    .map_err(|e| e.to_string())?;
    let root = root.to_string_lossy().into_owned();
    let got = upstream_source(tracer, pin, Some(&root), resolve)?;
    Ok(got.is_some_and(|got| got.shown() == pathlib_str(&root)))
}

/// The selftest over a pin and the resolver of the pinned checkout.
fn selftest_with(
    tracer: &Tracer,
    pin: &str,
    resolve: impl Fn() -> Result<Option<Pin>, String>,
) -> Report {
    let mut report = Report::default();
    let mut failures = 0;
    let cases = cases();
    for (label, up, wz, want) in &cases {
        let (rc, _) = grade(up, wz);
        let ok = rc == *want;
        if !ok {
            failures += 1;
        }
        let mark = if ok { "ok" } else { "FAIL" };
        report.out(format!("  [{mark}] rc={rc} want={want}  {label}"));
    }
    let arms = [(pin, true), ("9.9.8", false)];
    for (version, taken) in arms {
        let ok = checkout_arm(tracer, pin, version, &resolve).is_ok_and(|got| got == taken);
        if !ok {
            failures += 1;
        }
        let mark = if ok { "ok" } else { "FAIL" };
        let which = if taken { "PIN" } else { "another release" };
        let verdict = if taken { "taken" } else { "passed over" };
        report.out(format!(
            "  [{mark}] a hand-kept checkout at {which} is {verdict}"
        ));
    }
    if failures > 0 {
        report.err(format!(
            "  transport-stats-surface selftest FAIL -- {failures} case(s)"
        ));
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  transport-stats-surface selftest: {} case(s) all as expected",
        cases.len() + arms.len()
    ));
    report
}

fn cmd_selftest(cx: &Context) -> Report {
    match pin_of(cx) {
        Ok(pin) => selftest_with(cx.tracer(), &pin, || pinned(cx)),
        Err(refused) => refused,
    }
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("compare the pinned upstream surface against wz's"),
    Arg::flag(&["--selftest"], "selftest").help("drive the grader with mutated inputs"),
    Arg::flag(&["--require"], "require").help(
        "with --check: an absent upstream checkout FAILS instead of skipping (the hosted arming \
         flag)",
    ),
])
.description(DOC)
.groups(&[Group {
    dests: &["check", "selftest"],
    required: true,
}]);

struct TransportStatsSurface;

pub const GATE: &dyn Gate = &TransportStatsSurface;

impl Gate for TransportStatsSurface {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify transport_stats_surface_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        cmd_check(cx, false)
    }

    fn selftest(&self, cx: &Context) -> Report {
        cmd_selftest(cx)
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let args = match CLI.parse(prog(self), argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return cmd_selftest(cx);
        }
        cmd_check(cx, args.flag("require"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "transport_stats_surface_gate");
    }

    #[test]
    fn transport_stats_surface_gate_cases_hold() {
        for (label, up, wz, want) in cases() {
            assert_eq!(grade(&up, &wz).0, want, "{label}");
        }
    }

    #[test]
    fn transport_stats_surface_gate_names_what_differs() {
        let up = GOOD_UP.replace(
            "        low_pass_dropped_msgs,\n",
            "        low_pass_dropped_msgs,\n        n_brand_new,\n",
        );
        let wz = GOOD_WZ.replace(
            "    pub n_msgs: [usize; StatMedium::COUNT],\n",
            "    pub n_msgs: usize,\n",
        );
        let (rc, lines) = grade(&up, &wz);
        assert_eq!(rc, 1);
        assert_eq!(
            lines,
            [
                "  transport-stats-surface FAIL -- 4 counter(s) upstream declares and wz does \
                 not carry:",
                "    rx_n_brand_new",
                "    rx_n_msgs {medium}",
                "    tx_n_brand_new",
                "    tx_n_msgs {medium}",
                "  transport-stats-surface FAIL -- 2 counter(s) wz carries and upstream does not \
                 declare. A wz-local counter must not sit in this surface under an \
                 upstream-shaped name:",
                "    rx_n_msgs",
                "    tx_n_msgs",
                "  transport-stats-surface: 16 counter(s) declared upstream, 14 carried by wz, 12 \
                 agreeing",
            ]
        );
        let (rc, lines) = grade(GOOD_UP, GOOD_WZ);
        assert_eq!(rc, 0);
        assert_eq!(
            lines,
            [
                "  transport-stats-surface: 14 counter(s) declared upstream, 14 carried by wz, 14 \
              agreeing"
            ]
        );
    }

    #[test]
    fn transport_stats_surface_gate_refuses_what_it_cannot_parse() {
        let up = GOOD_UP.replace(
            "        low_pass_dropped_msgs,\n",
            "        weird = 3 + 4,\n",
        );
        assert_eq!(
            grade(&up, GOOD_WZ).1,
            ["  transport-stats-surface FAIL -- unparsed stats_default! entry: 'weird = 3 + 4'"]
        );
        let up = GOOD_UP.replace("..link_stats", "..gone_stats");
        assert_eq!(
            grade(&up, GOOD_WZ).1,
            ["  transport-stats-surface FAIL -- splice of an unbound name: 'gone_stats'"]
        );
    }

    #[test]
    fn transport_stats_surface_gate_takes_a_hand_kept_checkout_only_at_the_pin() {
        let tracer = Tracer::default();
        assert_eq!(
            checkout_arm(&tracer, "1.10.2", "1.10.2", || Ok(None)),
            Ok(true)
        );
        assert_eq!(
            checkout_arm(&tracer, "1.10.2", "9.9.8", || Ok(None)),
            Ok(false)
        );
        let report = selftest_with(&tracer, "1.10.2", || Ok(None));
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(report
            .stdout
            .ends_with("  transport-stats-surface selftest: 11 case(s) all as expected\n"));
        assert_eq!(report.stdout.lines().count(), 12);
    }

    #[test]
    fn transport_stats_surface_gate_requires_a_mode() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .ends_with("error: one of the arguments --check --selftest is required\n"));
    }
}
