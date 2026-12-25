// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `multicast-stop-wiring`: a shipped multicast drive loop that runs for the node's life is one
//! its host can stop, and one that runs again after a lost group.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! multicast_stop_wiring_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. It has no selftest, as the
//! script had none; the tests here drive each finding over built trees.
//!
//! # The rule
//!
//! A shipped multicast drive loop that runs for the node's life is one a host can ask to stop. The
//! entry points are every `pub [async] fn` named `drive_multicast_session*` or
//! `run_multicast_session`, and whether one can be stopped is read from its signature (a
//! `watch::Receiver<bool>`). The call sites are every call in shipped source (tracked `*.rs`
//! outside `tests/`, `benches/`, `examples/`, `vendor/` and `out/`, each file's `#[cfg(test)] mod
//! tests` cut out), and those passing `max_iters: None` must call a stoppable entry point and,
//! where it takes the signal as an `Option`, pass something other than `None`. A bounded call ends
//! on its own and is out of scope. An empty population is a failure.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's `.rs` files (tracked, and untracked ones git does not
//!    ignore), where the script lists `git ls-files '*.rs'`.
//! 2. A shipped file that is not UTF-8, or a `--repo` git cannot list, is refused with one
//!    line on stderr (exit 1), where the script dies with a traceback.
//! 3. A relative `--repo` is read from the tree's root, where the script reads it from its
//!    working directory (`run-ci.sh` and the hook run it from the root).

use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree", "the tree --repo names"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// A drive-loop entry point declaration, by prefix, so a new one is in the population as soon
/// as it is written.
static ENTRY_DECL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*pub\s+(?:async\s+)?fn\s+(drive_multicast_session\w*|run_multicast_session)\b",
        pyre::M,
    )
});

/// The shutdown parameter, recognised by its type wherever it is spelled.
static SHUTDOWN_PARAM: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"watch::Receiver\s*<\s*bool\s*>", pyre::NONE));

static UNBOUNDED: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bmax_iters\s*:\s*None\b", pyre::NONE));

static TEST_MODULE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"#\[cfg\(test\)\]\s*(?:pub\s+)?mod\s+\w+\s*\{", pyre::NONE));

static DECLARED: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+$", pyre::NONE));

static LINE_COMMENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"//[^\n]*", pyre::NONE));

/// The block openers that repeat.
static REPEATING_BLOCK: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b(loop|while|for)\s*$", pyre::NONE));

const SKIP_DIR_PARTS: [&str; 5] = ["tests", "benches", "examples", "vendor", "out"];

/// The gate.
pub struct MulticastStopWiring;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &MulticastStopWiring;

/// Tracked Rust that a deploy ships, with its text, in the order the script sorts paths (by
/// their parts).
fn shipped(corpus: &Corpus) -> Result<Vec<(String, String)>, String> {
    let mut keep = Vec::new();
    for (path, entry) in corpus.entries_in(&["**/*.rs"]) {
        if !entry.is_blob() || !path.ends_with(".rs") {
            continue;
        }
        if path.split('/').any(|part| SKIP_DIR_PARTS.contains(&part)) {
            continue;
        }
        let text = corpus
            .text(path)
            .map_err(|e| format!("multicast-stop-wiring: {path}: {e}"))?
            .unwrap_or_default();
        keep.push((path.clone(), py::universal_newlines(text)));
    }
    Ok(keep)
}

/// Blank out every `#[cfg(test)] mod .. { .. }` block, keeping line numbers.
fn strip_test_module(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = bytes.to_vec();
    for m in TEST_MODULE.finditer(src) {
        let mut depth = 0i64;
        let mut i = m.end() - 1;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        for byte in &mut out[m.start()..(i + 1).min(bytes.len())] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }
    // Every byte replaced was part of a whole character the block covered, so the text stays
    // UTF-8.
    String::from_utf8(out).unwrap_or_default()
}

/// The text between a call's parentheses, by balanced scan.
fn call_args(src: &str, open_paren: usize) -> Option<&str> {
    let bytes = src.as_bytes();
    let mut depth = 0i64;
    for (i, &byte) in bytes.iter().enumerate().skip(open_paren) {
        if byte == b'(' {
            depth += 1;
        } else if byte == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(&src[open_paren + 1..i]);
            }
        }
    }
    None
}

/// The final top-level argument of a call's argument text.
fn last_argument(args: &str) -> String {
    let mut depth = 0i64;
    let mut start = 0;
    let mut pieces = Vec::new();
    for (i, byte) in args.bytes().enumerate() {
        match byte {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b')' | b']' | b'}' | b'>' => depth -= 1,
            b',' if depth == 0 => {
                pieces.push(&args[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    pieces.push(&args[start..]);
    for piece in pieces.iter().rev() {
        let stripped = LINE_COMMENT.sub_str(piece, "");
        let stripped = py::strip(&stripped);
        if !stripped.is_empty() {
            return stripped.to_string();
        }
    }
    String::new()
}

fn line_of(src: &str, offset: usize) -> usize {
    src.as_bytes()[..offset]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

/// Whether `offset` is lexically inside a `loop` / `while` / `for` body: walking outward, every
/// `}` passed is a block that closed before it, every `{` reached at depth zero encloses it.
fn inside_repeating_block(src: &str, offset: usize) -> bool {
    let bytes = src.as_bytes();
    let mut depth = 0i64;
    for i in (0..offset).rev() {
        match bytes[i] {
            b'}' => depth += 1,
            b'{' => {
                if depth == 0 {
                    if REPEATING_BLOCK.is_match(py::rstrip(&src[..i])) {
                        return true;
                    }
                } else {
                    depth -= 1;
                }
            }
            _ => {}
        }
    }
    false
}

/// Each entry point's name and whether it is shutdown-capable, read from its own signature, in
/// the order of first declaration (a later declaration's answer wins).
fn entry_points(files: &[(String, String)]) -> Vec<(String, bool)> {
    let mut found: Vec<(String, bool)> = Vec::new();
    for (_, src) in files {
        for m in ENTRY_DECL.finditer(src) {
            let name = m.g(1).to_string();
            let body = src[m.end()..]
                .find('{')
                .map_or(src.len(), |at| m.end() + at);
            let capable = SHUTDOWN_PARAM.is_match(&src[m.start()..body]);
            match found.iter_mut().find(|(n, _)| *n == name) {
                Some(slot) => slot.1 = capable,
                None => found.push((name, capable)),
            }
        }
    }
    found
}

type Audit = (Vec<String>, Vec<String>, Vec<(String, bool)>);

fn audit(mut files: Vec<(String, String)>) -> Audit {
    let points = entry_points(&files);
    if points.is_empty() {
        return (
            Vec::new(),
            vec![
                "no multicast drive entry point found at all -- the gate's subject moved"
                    .to_string(),
            ],
            points,
        );
    }
    let mut names: Vec<&str> = points.iter().map(|(n, _)| n.as_str()).collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
    let call = Re::new(&format!(r"\b({})\s*\(", names.join("|")), pyre::NONE);
    files.sort_by(|a, b| a.0.split('/').cmp(b.0.split('/')));
    let mut population = Vec::new();
    let mut violations = Vec::new();
    for (rel, raw) in &files {
        if !points.iter().any(|(name, _)| raw.contains(name.as_str())) {
            continue;
        }
        let src = strip_test_module(raw);
        for m in call.finditer(&src) {
            let name = m.g(1);
            if DECLARED.is_match(&src[..m.start()]) {
                continue;
            }
            let Some(args) = call_args(&src, m.end() - 1) else {
                continue;
            };
            if !UNBOUNDED.is_match(args) {
                continue;
            }
            let place = format!("{rel}:{} ({name})", line_of(&src, m.start()));
            population.push(place.clone());
            let capable = points.iter().any(|(n, c)| n == name && *c);
            if !capable {
                violations.push(format!(
                    "{place} drives an UNBOUNDED loop through an entry point that takes no \
                     shutdown signal -- the host cannot stop this face"
                ));
                continue;
            }
            if last_argument(args) == "None" {
                violations.push(format!(
                    "{place} is shutdown-CAPABLE but passes `None` -- capability is not \
                     wiring; hand it a signal"
                ));
                continue;
            }
            if !inside_repeating_block(&src, m.start()) {
                violations.push(format!(
                    "{place} runs its unbounded drive ONCE -- the call is not inside a loop, \
                     so a `LinkLost` ends this face permanently and nothing re-joins the group \
                     (pico re-arms the same reopen task from multicast lease failure)"
                ));
            }
        }
    }
    (population, violations, points)
}

fn report(files: Vec<(String, String)>, list: bool) -> Report {
    let (population, violations, mut points) = audit(files);
    let mut report = Report::default();
    if list {
        points.sort();
        for (name, capable) in &points {
            let capable = if *capable { "True" } else { "False" };
            report.out(format!("  entry point {name}: shutdown-capable={capable}"));
        }
        for row in &population {
            report.out(format!("  unbounded shipped drive: {row}"));
        }
    }
    if population.is_empty() {
        report.err(
            "multicast-stop-wiring: FAIL -- the derived population is EMPTY. No shipped source \
             drives a multicast loop with `max_iters: None`, so this gate is measuring nothing. \
             Either the hosts moved (re-aim the derivation) or they are gone (retire the gate); \
             a population of zero must never read as a pass.",
        );
        report.code = 1;
        return report;
    }
    if !violations.is_empty() {
        for v in &violations {
            report.err(format!("multicast-stop-wiring: {v}"));
        }
        report.err(format!(
            "multicast-stop-wiring: FAIL -- {} of {} unbounded shipped multicast drive loop(s) \
             are not correctly wired to their host's lifecycle.",
            violations.len(),
            population.len()
        ));
        report.code = 1;
        return report;
    }
    report.out(format!(
        "multicast-stop-wiring: OK -- {} unbounded shipped multicast drive loop(s), all \
         stoppable by their host and all able to re-join a lost group ({} entry point(s) read).",
        population.len(),
        points.len()
    ));
    report
}

/// A tree `--repo` names other than the context's, read whole outside it.
const OTHER_TREE: &str = "the tree --repo names";

fn run(cx: &Context, repo: &Path, list: bool) -> Report {
    let files = if repo == cx.root() {
        cx.corpus().map_err(|e| e.to_string()).and_then(shipped)
    } else {
        cx.tracer()
            .outside(OTHER_TREE)
            .work_tree(repo)
            .map_err(|e| e.to_string())
            .and_then(|corpus| shipped(&corpus))
    };
    match files {
        Ok(files) => report(files, list),
        Err(e) => Report::refused(e),
    }
}

const CLI: Cli = Cli::new(&[
    Arg::value(&["--repo"], "repo").default(".").help("repository root"),
    Arg::flag(&["--list"], "list").help("print the derived population and each entry point's capability"),
])
.description("R2333 (no register item) — a SHIPPED multicast drive loop that runs for the\nnode's life must be one a host can ask to stop.\n\nThe citation is `no register item` in the sense `debt_plane_census.py` uses: the\nitem this answers for -- unregistered open-debt item 15, the PARTIAL atom track,\nand inside it the `transport-multicast` atom's residual -- lives in an\nagent-memory register outside this repository, which has no store id for\n`gate_provenance_lint.py` to resolve. The item is named in prose here.\n\n## The defect this closes\n\n`transport-multicast`'s recorded residual read, verbatim: \"NO PRODUCTION CALLER\nDRIVES IT. `spawn_router_mcast_egress` still runs the no-signal entry point with\n`max_iters: None`\". The library had grown the graceful stop at R311y772 and its\nWIRE half -- the departing `Close` multicast to the group -- at R311y782, and\nboth were tested. What no test could see is that nothing shipped ever asked. A\nwz router therefore left its group SILENTLY, and every member held a stale peer\nentry for it until the lease expired.\n\nR2333 wired both router group faces to a stop handle. This gate is the part that\nkeeps them wired, and it exists because the defect is INVISIBLE to the test\nsuite by construction: a drive loop with no stop is not a failing test, it is a\nmissing caller, and `cargo test` cannot fail on an absence.\n\n## The population is DERIVED, and the derivation is the point\n\nThe residual named ONE function. That is who noticed, not the population.\n\n* The ENTRY POINTS are read out of the tree: every `pub [async] fn` whose name\n  starts `drive_multicast_session` or is `run_multicast_session`. Adding a\n  fourth entry point does not need this file edited.\n* Whether an entry point can be stopped is read from its OWN SIGNATURE -- does\n  it take a `watch::Receiver<bool>` -- not from a list of names here.\n* The CALL SITES are every call of one of those in SHIPPED source: tracked\n  `*.rs` outside `tests/`, `benches/`, `examples/`, `vendor/` and `out/`, with\n  each file's `#[cfg(test)] mod tests` block cut out first. A test may drive an\n  unbounded loop and drop it; a shipped host cannot.\n* The SUBSET that must be stoppable is derived from the call's own argument\n  text: `max_iters: None` means \"the loop runs for the node's life\", which is\n  the property that makes an un-stoppable loop a defect. A bounded call\n  (`max_iters: Some(..)`) ends on its own and is not in scope -- that is why\n  the MCU e2e host, which is bounded, is not reported here and why its loop's\n  missing stop signal stays the separately-recorded open half.\n\nAn EMPTY population FAILS. A gate whose subject has silently moved would\notherwise report green forever, which is the failure mode this tree has paid\nfor repeatedly.\n\n## What is checked\n\nFor every unbounded shipped call:\n\n1. the entry point it calls must be shutdown-capable by its own signature; and\n2. when that entry point takes the signal as an `Option`, the call must pass\n   something other than `None` -- capability is not wiring, and\n   `drive_multicast_session_with_membership(.., None)` is exactly the shape the\n   router ingress face had.\n");

impl Gate for MulticastStopWiring {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify multicast_stop_wiring_gate")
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

    /// Its command line takes no `--selftest`, as its script's did not, and no lane runs one.
    #[cfg(test)]
    fn takes_selftest(&self) -> bool {
        false
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        run(cx, cx.root(), false)
    }

    /// The script has no selftest; its gate run is what a selftest would be.
    fn selftest(&self, cx: &Context) -> Report {
        run(cx, cx.root(), false)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        let repo = cx.root().join(args.value("repo").unwrap_or("."));
        let repo = if repo == cx.root().join(".") {
            cx.root().to_path_buf()
        } else {
            repo
        };
        run(cx, &repo, args.flag("list"))
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::{audit, last_argument, report, shipped, strip_test_module, MulticastStopWiring};
    use crate::gate::{Context, Gate};
    use std::path::PathBuf;
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "multicast_stop_wiring_gate");
    }

    const ENTRY: &str =
        "pub async fn drive_multicast_session(cfg: Cfg, stop: Option<watch::Receiver<bool>>) {}\n\
                         pub fn run_multicast_session(cfg: Cfg) {}\n";

    fn files(host: &str) -> Vec<(String, String)> {
        vec![
            ("crates/a/src/drive.rs".to_string(), ENTRY.to_string()),
            ("crates/b/src/host.rs".to_string(), host.to_string()),
        ]
    }

    #[test]
    fn multicast_stop_wiring_gate_passes_a_stopped_loop_that_rejoins() {
        let host = "fn f() {\n    loop {\n        drive_multicast_session(Cfg { max_iters: None }, Some(rx));\n    }\n}\n";
        let r = report(files(host), true);
        assert_eq!(r.code, 0, "{}", r.stderr);
        assert_eq!(
            r.stdout,
            "  entry point drive_multicast_session: shutdown-capable=True\n  entry point \
             run_multicast_session: shutdown-capable=False\n  unbounded shipped drive: \
             crates/b/src/host.rs:3 (drive_multicast_session)\nmulticast-stop-wiring: OK -- 1 \
             unbounded shipped multicast drive loop(s), all stoppable by their host and all able \
             to re-join a lost group (2 entry point(s) read).\n"
        );
    }

    #[test]
    fn multicast_stop_wiring_gate_refuses_each_unwired_shape() {
        let host = "fn f() {\n    run_multicast_session(Cfg { max_iters: None });\n    \
                    drive_multicast_session(Cfg { max_iters: None }, None,);\n    \
                    drive_multicast_session(Cfg { max_iters: None }, Some(rx));\n    \
                    drive_multicast_session(Cfg { max_iters: Some(3) }, None);\n}\n";
        let (population, violations, _) = audit(files(host));
        assert_eq!(population.len(), 3);
        assert!(violations[0].starts_with(
            "crates/b/src/host.rs:2 (run_multicast_session) drives an UNBOUNDED loop"
        ));
        assert!(violations[1].contains(":3 (drive_multicast_session) is shutdown-CAPABLE"));
        assert!(
            violations[2].contains(":4 (drive_multicast_session) runs its unbounded drive ONCE")
        );
        let r = report(files(host), false);
        assert_eq!(r.code, 1);
        assert!(r.stderr.ends_with(
            "multicast-stop-wiring: FAIL -- 3 of 3 unbounded shipped multicast drive loop(s) \
             are not correctly wired to their host's lifecycle.\n"
        ));
    }

    #[test]
    fn multicast_stop_wiring_gate_skips_tests_and_bounded_calls() {
        let host = "fn f() {}\n#[cfg(test)]\nmod tests {\n    fn t() { run_multicast_session(Cfg { max_iters: None }); }\n}\n";
        let r = report(files(host), false);
        assert_eq!(r.code, 1);
        assert!(r.stderr.contains("the derived population is EMPTY"));
        assert_eq!(
            strip_test_module(host).lines().count(),
            host.lines().count()
        );
        let corpus = Corpus::in_memory([
            ("crates/a/src/drive.rs", ENTRY),
            (
                "crates/b/tests/t.rs",
                "loop { run_multicast_session(Cfg { max_iters: None }); }",
            ),
            ("vendor/x/src/lib.rs", "fn x() {}"),
            ("crates/a/src/notes.md", "x"),
        ]);
        let shipped = shipped(&corpus).unwrap();
        assert_eq!(shipped.len(), 1);
        assert!(audit(shipped).0.is_empty());
    }

    #[test]
    fn multicast_stop_wiring_gate_reads_the_last_argument() {
        assert_eq!(last_argument("a, b::<X, Y>(c), None,\n // tail\n"), "None");
        assert_eq!(last_argument("a, Some(rx)"), "Some(rx)");
        let (_, violations, points) = audit(vec![("x.rs".to_string(), "fn x() {}".to_string())]);
        assert!(points.is_empty());
        assert_eq!(
            violations,
            ["no multicast drive entry point found at all -- the gate's subject moved"]
        );
    }

    #[test]
    fn multicast_stop_wiring_gate_mirrors_its_argparse() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let r = MulticastStopWiring.main(&cx, &argv(&["--bogus"]));
        assert_eq!(r.code, 2);
        assert_eq!(
            r.stderr,
            "usage: wz-verify multicast_stop_wiring_gate [-h] [--repo REPO] [--list]\n\
             wz-verify multicast_stop_wiring_gate: error: unrecognized arguments: --bogus\n"
        );
        let r = MulticastStopWiring.main(&cx, &argv(&["--repo"]));
        assert!(r
            .stderr
            .ends_with("error: argument --repo: expected one argument\n"));
        assert_eq!(MulticastStopWiring.main(&cx, &argv(&["-h"])).code, 0);
    }
}
