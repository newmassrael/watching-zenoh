#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3150 (no register item) -- WHAT AN ORDINARY PUSH RUNS, AS A LIST THAT CAN FAIL.

The citation is `no register item`: open-debt item 897 lives in the operator's
agent-memory register, which has no store `debt-` id for `gate_provenance_lint`
to resolve; the honest pair is this sentence and `no register item` above.

## The defect

`.githooks/pre-push` had two regions. Everything up to the policy boundary
(`if [[ "${WZ_PREPUSH_EXTENDED:-0}" != "1" ]]; then ... exit 0`) ran on EVERY
push; everything after it ran only when a person set `WZ_PREPUSH_EXTENDED=1`.
The owner's 2026-09-23 instruction put the boundary directly after gate 2c, so
the ~90 gates the hook was known for -- the 87-entry round-fed array, the
upstream-citation gate, the changed-crate tests -- were all BELOW it.

Nothing said so in a form that could fail. `round_fed_gate_reach.py` grades
which gates the hook NAMES, and its own text records that it checks reach "in
that EXTENDED sweep, not execution on an ordinary push". So a gate could be
"run by the hook" in every sense any checker used and run on no push at all,
and on 2026-10-09 three of them were: one push raised the root-less citation
ratchet of the upstream citation anchor gate (the hook names it, below the
boundary), one made a doc-link blind-spot check red (hosted Layer C0d, which
the hook never named), and several moved a test set without moving a count
guard. Seven hosted runs went red for cheap, deterministic, tree-only checks
that a local run takes seconds to answer.

## What this holds

A short table of the checks that MUST run on every push, each with the seconds
it was measured at and the incident that put it there; and a short table of
checks that deliberately stay hosted, each with the reason, so that a deferral
is a written decision rather than a silence. Both tables are printed on every
run. The check is textual on purpose, over the hook's own code lines (a comment
does not run), with a backslash-continued command read as one line:

  * a REQUIRED check absent from the hook is a finding;
  * a switch of a local sweep (`WZ_PREPUSH_...`) on a code line is a finding:
    it is the shape this gate was written against, a check the hook names and
    no ordinary push runs;
  * a run of a DEFERRED check is a finding too -- a deferral the hook has
    quietly stopped honouring is a stale claim about cost;
  * a run of `guarded_count_gate.py` without `--count-only` or
    `--cached-only` is a finding: its full run builds one cargo target per guard
    it reaches, and a single cold guard measured 473s. The ordinary push runs it
    with `--cached-only` (item 898), and that row must keep its exit status: a
    line ending `|| true` is a report, not a check, and is a finding too;
  * an `echo`/`printf` line that merely NAMES a command does not run it (it
    neither satisfies a required row nor trips a forbidden one), the same way a
    comment does not; one that chains another command is read as code.

## 2026-10-27: only the checks that refuse often

The owner's 2026-10-27 decision narrowed the ordinary push to the checks that
refuse often, judged by how often the acknowledgements of red hosted runs named
them: the upstream citation form, the doc-link lane C0d, the cached count guards and the
home-path range stay; the store-reason and prose-feature siblings, the C0e and
C0f lanes, the two run-ci lints and this gate itself moved to DEFERRED, where
the rule above (a default-region run of a deferred check is a finding) holds
the move. The same decision added the row that serialises pushes to main: today
main has one writer, the landing queue's integrator, whose clone is marked
`wz.land-integrator`, and `scripts/land.sh` submits to that queue.

## 2026-12-05: only the publication, pin and SSOT gates

The owner's 2026-12-05 decision bounds local verification and a landing to five
minutes each and gives every other check to hosted CI, run on each push to main,
a red there paid as a round of its own. The citation form, the doc-link lane C0d,
the cached count guards, the claim-scoped cross-impl audit and the previous run's
verdict left the ordinary push and are DEFERRED rows; the required rows left are
the home-path range of the pushed commits and main's one writer. The opt-in sweep
that ran below the policy boundary went with them, as a second copy of hosted CI,
so the whole hook is what a push runs and a switch that brings a sweep back is
red. The count gate's
build-free modes stay held (`FORBIDDEN_UNLESS`) for the day a row brings it back.
A third required row came the same day: gate 0m, which refuses a pushed merge that
differs from git's re-merge of its parents outside the conflict regions
(`merge_keeps_parents_gate.py`). A fourth followed: gate 0t, which refuses a
landing to main that moves a unit red on main without a commit that repays it, or
that claims a repay of a unit that is not red (`red_lanes.py --judge`).

## 2026-12-07: the size ledger's ratchet

Gate 0s refuses a landing to main that raises a job ceiling of `deploy/size_ledger.json` beyond
what its commits' size trailers account for (`size_ledger_gate.py --ceilings`,
docs/design/twin-reading-per-landing.md): the ceilings follow the API twin's readings down, and a
raise no reading judged would open room every later landing could spend.

## 2026-12-07: the landing's Rust sources

Hosted CI's whole-tree rustfmt check (Layer 0) moved to the nightly run, so that a push fits in
six of the account's concurrent jobs (docs/verdicts-in-the-fleet.md, "One push in six slots").
What no commit hook formats is the merge a landing's integrator makes, and gate 1c reads it:
each `.rs` the landing adds or changes, from the commit for main (`wz_fmt_landed`,
scripts/lib/rust-fmt-scope.sh).

## 2026-12-07: the round a new gate cites

A gate written before its landing cites `R<landing> (<item>)`, and the landing's `file-round`
action writes the number of the round it files in that place (`gate_provenance_lint.py`, its last
section). Gate 1d holds the commit for main to having none left (`--landed`), which is the one
push that can tell a branch from main.

Each deferred row, and each check the pre-commit hook gave up on that date,
names the `run-ci.sh` lane hosted CI runs it in and a token of the check: the
lane must be registered, run by a hosted workflow (`runci_plan.HOSTED_WORKFLOWS`),
and reach code that carries the token (`lane_digest.function_closure`), and a
check moved off the pre-commit hook must be gone from it. So no check that left
the local hooks is left unrun.

## 2026-12-08: a removed module's callers

Gate 1e refuses a push whose tip still calls a python module the push removes
(`removed_module_callers_gate.py --range`). pre-commit Check 9 judges each commit made, and a
landing's merge, where a module one branch removed meets a caller another branch added, runs no
commit hook.

## 2026-12-08: the plan a landing carries

Gate 1f refuses a push whose tip carries a plan the fleet's planner refuses
(`runci_plan.py --check --tree`), when the push moves one of the plan's inputs. pre-commit Check 11
judges each commit that stages one, and a landing's merge runs no commit hook.

## What this does NOT claim

That the listed checks are sufficient. They are the ones with a measured cost
under a minute whose absence cost a hosted run. A check that is not listed is
not thereby deferred; it is simply unlisted, and hosted CI runs it
(`round_fed_gate_reach.py`, `script_exercise_census.py`).

Usage:
    python3 scripts/lib/hook_default_region_gate.py            # grade the real hook
    python3 scripts/lib/hook_default_region_gate.py --selftest
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lane_digest  # noqa: E402
from runci_plan import HOSTED_WORKFLOWS  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]
HOOK_REL = ".githooks/pre-push"

#: A switch of a local sweep, read on a code line: the policy boundary the hook had
#: until 2026-12-05 was `if [[ "${WZ_PREPUSH_EXTENDED:-0}" != "1" ]]; then ... exit 0`.
OPT_IN = re.compile(r"\bWZ_PREPUSH_[A-Z_]+\b")

#: A command whose exit status is thrown away.
DISCARDS_RC = re.compile(r"\|\|\s*(true|:)(\s|;|$)")


class Required(NamedTuple):
    """A check an ordinary push must run."""

    needles: tuple[str, ...]  # all on ONE logical line of the default region
    seconds: str  # measured wall clock, quoted as the measurement was taken
    why: str
    #: True when the row's exit status is a verdict the hook must act on, so the
    #: line must not end `|| true`.
    judges: bool = False


class Deferred(NamedTuple):
    """A check that stays hosted, the written reason, and where hosted CI runs it."""

    needle: str
    why: str
    #: The `run-ci.sh` lane hosted CI runs this check in, or None for a check no lane
    #: runs (`why` says why that is no gap).
    lane: str | None = None
    #: A token the code that lane reaches carries, which names this check.
    runs: str = ""


#: Seconds are one clean-tree run on the development machine at the time of
#: writing (load average 4), quoted to the precision the measurement had. They
#: are a record of why each sits here, not a budget this gate enforces.
REQUIRED: tuple[Required, ...] = (
    Required(
        ("wz_home_path_range",),
        "0.8 (a 3-commit range over the 46 MB ledger; each blob version read once)",
        "item 791: gate 0b reads the checkout, so a commit that added a "
        "home-path line and a later one that removed it left the tip clean and "
        "the gate green while the blob was published; this reads each pushed "
        "commit's own blobs against its parents'",
        judges=True,
    ),
    Required(
        ("merge_keeps_parents_gate.py",),
        "0.0 to 0.3 a clean merge (the last 20 of main), 1 to 7 one it refuses",
        "a merge of main into an integration branch took the branch's side of regions "
        "git had merged, and five landed commits of run-ci.sh and part of about "
        "twenty-five crate commits left the next landing's tree through every gate; "
        "this refuses a pushed merge that differs from git's re-merge of its parents "
        "outside the conflict regions",
        judges=True,
    ),
    Required(
        ("scripts/lib/red_lanes.py --judge",),
        "0.39 (origin/main~5..origin/main, no row on main; a row adds lane_digest's "
        "digest of that unit at both ends)",
        "a unit red on main is a row of deploy/red-lanes.json, and a landing that moves it "
        "would land on a red no run has judged since; this refuses a landing to main that "
        "moves a red unit with no commit saying `Repays: <unit>`, or that claims a repay "
        "of a unit that is not red",
        judges=True,
    ),
    Required(
        ("scripts/lib/size_ledger_gate.py --ceilings",),
        "not timed; two git shows of the ledger and one git log and diff of the range, no build",
        "the job ceilings of deploy/size_ledger.json are a ratchet the postsubmit sheriff "
        "lowers to each reading of the API twin, and a landing that raised one would open room no "
        "reading judged; this refuses a landing to main that raises a ceiling no `Size-Move`, "
        "`Size-Profile` or `Size-Rebase` trailer of its commits accounts for",
        judges=True,
    ),
    Required(
        ("wz_fmt_landed",),
        "0.39 (a landing of 8 commits and 2 .rs files, 2026-12-07; each blob read once)",
        "pre-commit formats what each commit carries, and the merge a landing's integrator "
        "makes is a tree no commit hook saw, while the whole-tree check (Layer 0) runs once "
        "a night; this refuses a landing to main that carries an unformatted .rs it adds or "
        "changes",
        judges=True,
    ),
    Required(
        ("scripts/lib/gate_provenance_lint.py --landed",),
        "0.13 for git's reads of the 330 gates of main (ls-tree and one cat-file --batch, "
        "2026-12-07); the header reads after them were not timed",
        "a gate written before its landing cites R<landing>, since the round's number is the "
        "store's on the candidate, and the landing's filing writes the number there; this "
        "refuses a commit for main that still holds one, a gate whose landing filed no round",
        judges=True,
    ),
    Required(
        ("scripts/lib/removed_module_callers_gate.py --range",),
        "not timed; one diff and one log of the range and one ls-tree of the tip, and a git "
        "grep and its files' reads only when the range removes a module",
        "a branch removed two gates while three others still imported them, and each lane that "
        "loaded one died on its import; pre-commit refuses such a commit, and a landing's merge, "
        "where a removal meets a caller another branch added, runs no commit hook; this refuses "
        "a push whose tip calls a python module the push removes",
        judges=True,
    ),
    Required(
        ("scripts/lib/runci_plan.py --check --tree",),
        "not timed; six texts read from git and three workflows parsed, and no part lister runs",
        "a lane declared in lanes.toml and dispatched with no workflow step to run it made the "
        "fleet's planner refuse every tree after it, and runci_plan.py --check, which names such a "
        "lane, ran only on hosted CI after the landing; pre-commit judges a commit that stages the "
        "plan's inputs, and a landing's merge runs no commit hook; this refuses a push whose tip "
        "carries a plan the planner refuses",
        judges=True,
    ),
    Required(
        ("wz.land-integrator",),
        "0.0 (one git config read)",
        "owner decision 2026-10-27: a push to main raced another session's "
        "ledger round through this hook's minute, and origin refused it after "
        "the hook passed; one batch went round six times. Main has one writer, "
        "the landing queue's integrator (bx RFC 0024), whose clone carries the "
        "marker; `scripts/land.sh` submits to it",
    ),
)

#: The reason shared by the rows the owner's 2026-10-27 decision moved off the
#: ordinary push: they seldom refuse, and hosted CI runs every one of them.
_SELDOM = (
    "owner decision 2026-10-27: the push hook keeps only the checks that refuse "
    "often, and this one was named by at most five acknowledgements of a red "
    "hosted run; hosted CI runs it"
)

#: The reason shared by the rows the owner's 2026-12-05 decision moved off the
#: ordinary push, which had stayed on it because they refused often.
_HOSTED = (
    "owner decision 2026-12-05: local verification and a landing each finish "
    "within five minutes, and every check but the publication, pin and SSOT "
    "gates is judged by hosted CI on each push to main, a red there paid as a "
    "round of its own"
)

DEFERRED: tuple[Deferred, ...] = (
    Deferred(
        "scripts/wz-verify.sh upstream_citation_anchor_gate",
        _HOSTED,
        "Z",
        "upstream_citation_anchor_gate",
    ),
    Deferred("scripts/run-ci.sh --layer C0d", _HOSTED, "C0d", "doclink_dependents"),
    Deferred(
        "scripts/lib/guarded_count_gate.py",
        "it predicts, from a per-clone cache, the verdicts of count guards that are lines "
        "of the lanes owning them, and every lane runs on hosted CI "
        "(`unwired_lane_lint.py`), so no lane of its own is owed (owner decision "
        "2026-12-05: local verification within minutes)",
    ),
    Deferred("scripts/audit-crossimpl-proof.sh", _HOSTED, "A4", "audit-crossimpl-proof.sh"),
    Deferred(
        "scripts/wz-verify.sh store_reason_citation_gate",
        _SELDOM,
        "Z",
        "store_reason_citation_gate",
    ),
    Deferred("scripts/wz-verify.sh prose_feature_gate", _SELDOM, "C0", "prose_feature_gate"),
    Deferred("scripts/run-ci.sh --layer C0e", _SELDOM, "C0e", "layer_c0e_inventory_tag_reader"),
    Deferred(
        "scripts/run-ci.sh --layer C0f", _SELDOM, "C0f", "layer_c0f_lane_demo_feature_restore"
    ),
    Deferred("scripts/lib/count_guard_lint.py", _SELDOM, "C0", "count_guard_lint.py"),
    Deferred("scripts/wz-verify.sh build_evidence_lint", _SELDOM, "C0", "build_evidence_lint"),
    Deferred(
        "scripts/lib/hook_default_region_gate.py",
        "this gate grades the hook's TEXT, so only a change to the hook can move "
        "its verdict; hosted Layer C0 runs it on every push (owner decision "
        "2026-10-27)",
        "C0",
        "hook_default_region_gate.py",
    ),
    Deferred(
        "scripts/run-ci.sh --layer U",
        "reads the releases snapshot the tree carries, not the network (1.7s, "
        "2026-11-07), and refuses only a pin moved without refreshing that "
        "snapshot, which seldom happens; hosted CI runs it on every push. "
        "Whether upstream has published since is a fact about the world, "
        "judged on a schedule (`.github/workflows/upstream-watch.yml` @ "
        "`upstream_release_distance.py --watch`) and by no push",
        "U",
        "layer_u_upstream_release_distance",
    ),
)

#: The Rust port of this gate (`scripts/wz-verify.sh hook_default_region_gate`), whose tables the
#: selftest holds to these: a row in one and not the other is a push the two would grade apart.
PORT_REL = "tools/wz-verify/wz-verify/src/gates/hook_default_region_gate.rs"

_RS_STR = r'"((?:[^"\\]|\\.)*)"'


def _rs_block(text: str, name: str, kind: str) -> list[str]:
    """The `<kind> { ... }` entries of the port's `const <name>: &[<kind>] = &[ ... ];`."""
    m = re.search(rf"const {name}: &\[{kind}\] = &\[(.*?)\n\];", text, re.S)
    if not m:
        return []
    return [e for e in re.split(rf"\b{kind}\s*\{{", m.group(1))[1:]]


def port_tables(text: str) -> tuple[list, list]:
    """The port's REQUIRED rows as (needles, judges) and its DEFERRED and COMMIT_MOVED rows as
    (needle, lane, runs), read from its source; an entry that does not read is (None, ...)."""
    required = []
    for entry in _rs_block(text, "REQUIRED", "Required"):
        needles = re.search(r"needles:\s*&\[([^\]]*)\]", entry)
        judges = re.search(r"judges:\s*(true|false)", entry)
        required.append((tuple(re.findall(_RS_STR, needles.group(1))) if needles else None,
                         judges.group(1) == "true" if judges else None))
    deferred = []
    for name in ("DEFERRED", "COMMIT_MOVED"):
        for entry in _rs_block(text, name, "Deferred"):
            needle = re.search(r"needle:\s*" + _RS_STR, entry)
            lane = re.search(r'lane:\s*(?:None|Some\("([^"]*)"\))', entry)
            runs = re.search(r"runs:\s*" + _RS_STR, entry)
            deferred.append((needle.group(1) if needle else None,
                             lane.group(1) if lane else None,
                             runs.group(1) if runs else None))
    return required, deferred


def port_findings(text: str) -> list[str]:
    """Where the port's tables differ from this gate's; empty means they hold the same rows."""
    required, deferred = port_tables(text)
    findings = []
    ours = [(r.needles, r.judges) for r in REQUIRED]
    if required != ours:
        findings.append(f"{PORT_REL}: REQUIRED is {required}, this gate's is {ours}")
    ours_d = [(d.needle, d.lane, d.runs) for d in DEFERRED + COMMIT_MOVED]
    if deferred != ours_d:
        findings.append(f"{PORT_REL}: DEFERRED and COMMIT_MOVED are {deferred}, this gate's are {ours_d}")
    return findings


#: The checks the pre-commit hook ran until the owner decision of 2026-12-05, held the
#: same way: no longer run by that hook, and run by a hosted lane.
COMMIT_HOOK_REL = ".githooks/pre-commit"
COMMIT_MOVED: tuple[Deferred, ...] = (
    Deferred("scripts/run-ci.sh --layer L", _HOSTED, "L", "layer_l_lockfile_freshness"),
    Deferred(
        "scripts/lib/abi_register.py --check", _HOSTED, "C0", "abi_register.py --check"
    ),
)

#: A lane the dispatch script registers, and its function.
RUN_LAYER = re.compile(r"(?m)^run_layer ([A-Za-z0-9]+) ([A-Za-z_][\w:.-]*)")
#: A lane a hosted workflow runs (`unwired_lane_lint.py` reads the same spelling).
WIRED = re.compile(r"--layer ([A-Za-z0-9]+)")

#: A default-region use of this module is allowed ONLY with one of its
#: companions (the two modes that never build).
FORBIDDEN_UNLESS: tuple[tuple[str, tuple[str, ...], str], ...] = (
    (
        "scripts/lib/guarded_count_gate.py",
        ("--count-only", "--cached-only"),
        "the full run builds one cargo target per count guard the push reaches; "
        "one cold guard (wz-runtime-zephyr, 1 of 435) measured 473s through the "
        "build machine, against the hook's whole ordinary cost of about two "
        "minutes",
    ),
)


def code_lines(src: str) -> list[tuple[int, str]]:
    """The hook's code, one entry per LOGICAL line.

    A whole-line comment is dropped (a comment does not run), and a line ending
    in a backslash is joined to the next, so a command wrapped for width reads
    as the one command it is. The number is the physical line the logical one
    starts on.
    """
    out: list[tuple[int, str]] = []
    pending: list[str] = []
    start = 0
    for no, raw in enumerate(src.split("\n"), 1):
        stripped = raw.strip()
        if not pending and stripped.startswith("#"):
            continue
        if not pending:
            start = no
        if raw.rstrip().endswith("\\"):
            pending.append(raw.rstrip()[:-1])
            continue
        pending.append(raw)
        out.append((start, " ".join(p.strip() for p in pending)))
        pending = []
    if pending:
        out.append((start, " ".join(p.strip() for p in pending)))
    return [(no, text) for no, text in out if not _is_inert_message(text)]


#: A message line: `echo`/`printf` and nothing that chains another command.
_MESSAGE = re.compile(r"^(echo|printf)\s")
_CHAINS = re.compile(r"\||&&|;|\$\(|`")


def _is_inert_message(text: str) -> bool:
    """True for an `echo`/`printf` line that cannot run anything else.

    A hint that NAMES a command ("measure now: python3 .../gate.py --range x")
    does not run it, exactly as a comment does not, and must neither satisfy a
    REQUIRED row nor trip a FORBIDDEN one. A line that chains a command after
    the message (a pipe, `;`, `&&`, a substitution, a backtick) is not inert and
    is read as code, which is the conservative direction.
    """
    return bool(_MESSAGE.match(text.strip())) and not _CHAINS.search(text)


def grade(src: str) -> list[str]:
    """Every finding for a hook's text; empty means it holds."""
    lines = code_lines(src)
    if not lines:
        return ["the hook has no code: nothing runs on a push"]
    findings: list[str] = []
    for no, text in lines:
        switch = OPT_IN.search(text)
        if switch:
            findings.append(
                f"line {no}: `{switch.group(0)}` switches on a local sweep, the region "
                "the owner decision of 2026-12-05 deleted: a check that is not a row "
                "here runs on hosted CI, and a copy of it behind a switch is one no "
                "ordinary push runs"
            )

    def on_one_line(needles: tuple[str, ...]) -> bool:
        return any(all(n in text for n in needles) for _, text in lines)

    for req in REQUIRED:
        if not on_one_line(req.needles):
            what = " ".join(req.needles)
            findings.append(f"`{what}` is not in the hook at all. ({req.why})")

    for d in DEFERRED:
        if on_one_line((d.needle,)):
            findings.append(
                f"`{d.needle}` runs on an ordinary push, but this gate records "
                f"it as deferred: {d.why}. Either the deferral is stale or the "
                "call does not belong here."
            )

    for needle, companions, why in FORBIDDEN_UNLESS:
        for no, text in lines:
            if needle in text and not any(c in text for c in companions):
                findings.append(
                    f"line {no}: `{needle}` runs on an ordinary push without "
                    f"{' or '.join(f'`{c}`' for c in companions)}: {why}"
                )
    # A verdict-bearing row whose exit code is thrown away is a report, not a
    # check: the pre-item-898 spelling of the count-guard row ended `|| true`.
    for req in REQUIRED:
        if not req.judges:
            continue
        for no, text in lines:
            if all(n in text for n in req.needles) and DISCARDS_RC.search(text):
                findings.append(
                    f"line {no}: `{' '.join(req.needles)}` has its exit status "
                    "discarded (`|| true`): the row exists to refuse a push on a "
                    "known wrong number, and a discarded status is a report"
                )
    return findings


def hosted_findings(
    runci: str, workflows: list[str], commit_hook: str
) -> list[str]:
    """Every deferred or moved check that hosted CI does not run; empty means each does.

    A check left the local hooks on the promise that a hosted lane runs it, so the
    promise is held: its lane is registered in `run-ci.sh`, a hosted workflow runs that
    lane, and the code the lane reaches (its function and every function that names,
    `lane_digest.function_closure`) carries the row's token. A check moved off the
    pre-commit hook must also be gone from that hook's code.
    """
    try:
        funcs = lane_digest.parse_shell(runci).funcs
    except lane_digest.ShellParseError as exc:
        return [f"scripts/run-ci.sh cannot be read as shell: {exc}"]
    lanes: dict[str, list[str]] = {}
    for lane, fn in RUN_LAYER.findall(runci):
        lanes.setdefault(lane, []).append(fn)
    wired = {lane for text in workflows for lane in WIRED.findall(text)}
    commit_code = [text for _, text in code_lines(commit_hook)]
    findings: list[str] = []
    for d in DEFERRED + COMMIT_MOVED:
        if d.lane is None:
            continue
        if d.lane not in lanes:
            findings.append(
                f"`{d.needle}` is left to lane {d.lane}, which scripts/run-ci.sh does not "
                "register"
            )
            continue
        if d.lane not in wired:
            findings.append(
                f"`{d.needle}` is left to lane {d.lane}, which no hosted workflow runs"
            )
            continue
        reached = lane_digest.function_closure(funcs, set(lanes[d.lane]))
        code = "\n".join(lane_digest.executed(funcs[name]) for name in reached)
        if d.runs not in code:
            findings.append(
                f"`{d.needle}` is left to lane {d.lane}, whose code does not run "
                f"`{d.runs}`"
            )
    for d in COMMIT_MOVED:
        if any(d.needle in text for text in commit_code):
            findings.append(
                f"`{d.needle}` still runs in {COMMIT_HOOK_REL}, which it left: {d.why}"
            )
    return findings


def hosted_count() -> int:
    """How many deferred or moved checks name the hosted lane that runs them."""
    return sum(1 for d in DEFERRED + COMMIT_MOVED if d.lane is not None)


def report() -> None:
    print("hook-default-region: checks every push must run")
    for r in REQUIRED:
        print(f"  RUNS      {' '.join(r.needles):<62} {r.seconds}s")
    for d in DEFERRED:
        print(f"  DEFERRED  {d.needle:<62} stays on hosted CI")


def check(root: Path) -> int:
    hook = root / HOOK_REL
    try:
        src = hook.read_text()
    except OSError as exc:
        print(f"hook-default-region: FAIL -- cannot read {HOOK_REL}: {exc}", file=sys.stderr)
        return 1
    report()
    findings = grade(src)
    try:
        runci = (root / "scripts/run-ci.sh").read_text()
        workflows = [(root / p).read_text() for p in HOSTED_WORKFLOWS]
        commit_hook = (root / COMMIT_HOOK_REL).read_text()
    except OSError as exc:
        findings.append(f"cannot read what hosted CI runs: {exc}")
    else:
        findings += hosted_findings(runci, workflows, commit_hook)
    for f in findings:
        print(f"hook-default-region: FAIL -- {f}", file=sys.stderr)
    if findings:
        return 1
    print(
        f"hook-default-region: OK -- {len(REQUIRED)} check(s) run on every push "
        f"through {HOOK_REL}, {len(DEFERRED)} deferral(s) are still deferred, "
        f"{hosted_count()} check(s) left to hosted lanes run there"
    )
    return 0


def _fixture_hook(cmds: list[str], swept: list[str] | None = None) -> str:
    """A hook-shaped text: `cmds`, then `swept` behind the old switch of a local sweep."""
    parts = ["#!/usr/bin/env bash", "set -euo pipefail", *cmds]
    if swept is not None:
        parts += [
            'if [[ "${WZ_PREPUSH_EXTENDED:-0}" != "1" ]]; then',
            "    exit 0",
            "fi",
            *swept,
        ]
    return "\n".join(parts) + "\n"


def _every_required() -> list[str]:
    """One command line per REQUIRED row, spelled the way the hook spells it."""
    cmds = []
    for r in REQUIRED:
        if r.needles[0] == "scripts/run-ci.sh":
            cmds.append(f"bash scripts/run-ci.sh {r.needles[1]}")
        elif r.needles[0] == "scripts/wz-verify.sh":
            # a ported gate, named by its module, through the one entry point
            cmds.append(f"bash scripts/wz-verify.sh {r.needles[1]} --resolve-if-pinned")
        elif r.needles[0].endswith(".py") and len(r.needles) == 2:
            cmds.append(f"python3 {r.needles[0]} --range x {r.needles[1]}")
        elif "/" not in r.needles[0]:
            # a sourced shell function, called with the hook's arguments; no `; then`,
            # so the echo row's message holding it chains nothing
            cmds.append(f"{r.needles[0]} 'pre-push' \"$range\"")
        else:
            cmds.append(f"python3 {r.needles[0]}")
    return cmds


def _hosted_fixture(
    skip_register: str = "", skip_wired: str = "", skip_token: str = "", via_helper: bool = False
) -> tuple[str, list[str]]:
    """A dispatch script and a workflow that hold every lane-bearing row, less what is skipped."""
    by_lane: dict[str, list[str]] = {}
    for d in DEFERRED + COMMIT_MOVED:
        if d.lane is not None:
            by_lane.setdefault(d.lane, []).append(d.runs)
    funcs: list[str] = []
    dispatch: list[str] = []
    wired: list[str] = []
    for lane, tokens in sorted(by_lane.items()):
        body = "echo " + " ".join(t for t in tokens if t != skip_token)
        if via_helper:
            funcs.append(f"fx_{lane}() {{\n    fx_{lane}_helper\n}}")
            funcs.append(f"fx_{lane}_helper() {{\n    {body}\n}}")
        else:
            funcs.append(f"fx_{lane}() {{\n    {body}\n}}")
        if lane != skip_register:
            dispatch.append(f"run_layer {lane} fx_{lane} || overall=1")
        if lane != skip_wired:
            wired.append(f"      - run: bash scripts/run-ci.sh --layer {lane}")
    return "\n".join(funcs + dispatch) + "\n", ["\n".join(wired) + "\n"]


def _hosted_rows() -> list[tuple[str, tuple[str, list[str]], str, int, str]]:
    """The hosted arm's selftest rows: label, fixture, pre-commit text, rc, a finding's words."""
    return [
        (
            "every deferred or moved check on a registered, wired lane that runs it",
            _hosted_fixture(),
            "",
            0,
            "",
        ),
        (
            "a lane that reaches the check through a function it calls",
            _hosted_fixture(via_helper=True),
            "",
            0,
            "",
        ),
        (
            "a lane run-ci.sh does not register",
            _hosted_fixture(skip_register="U"),
            "",
            1,
            "does not register",
        ),
        (
            "a lane no hosted workflow runs",
            _hosted_fixture(skip_wired="A4"),
            "",
            1,
            "no hosted workflow runs",
        ),
        (
            "a lane whose code does not run the check",
            _hosted_fixture(skip_token="doclink_dependents"),
            "",
            1,
            "does not run `doclink_dependents`",
        ),
        (
            "a check moved off pre-commit that still runs there",
            _hosted_fixture(),
            "bash scripts/run-ci.sh --layer L\n",
            1,
            "still runs in",
        ),
    ]


def selftest() -> int:
    failures: list[str] = []
    every = _every_required()
    moved = 1  # index of a row to take out of the hook; any row will do
    rows: list[tuple[str, str, int, str]] = [
        ("every required check in the hook", _fixture_hook(every), 0, ""),
        (
            "the same checks, one command wrapped across lines by a backslash",
            _fixture_hook([every[0], every[1] + " \\", "    --extra-flag", *every[2:]]),
            0,
            "",
        ),
        (
            "a check named only behind the switch of a local sweep: the 2026-10-09 shape",
            _fixture_hook(every[:moved] + every[moved + 1 :], [every[moved]]),
            1,
            "switches on a local sweep",
        ),
        (
            "a local sweep switched on after every required check",
            _fixture_hook(every, ["bash scripts/run-ci.sh --layer C0"]),
            1,
            "`WZ_PREPUSH_EXTENDED` switches on a local sweep",
        ),
        (
            "a check absent from the hook altogether",
            _fixture_hook(every[:moved] + every[moved + 1 :]),
            1,
            "not in the hook at all",
        ),
        (
            "a check present only as a comment",
            _fixture_hook(["# " + every[moved], *every[:moved], *every[moved + 1 :]]),
            1,
            "not in the hook at all",
        ),
        (
            "a switch of a local sweep named only in a message is not one",
            _fixture_hook([*every, 'echo "the sweep was WZ_PREPUSH_EXTENDED=1"']),
            0,
            "",
        ),
        (
            "the count gate run in full on an ordinary push",
            _fixture_hook([*every, "python3 scripts/lib/guarded_count_gate.py --range a..b"]),
            1,
            "without `--count-only`",
        ),
        (
            "the count gate in its build-free spelling is deferred all the same",
            _fixture_hook(
                [
                    *every,
                    "python3 scripts/lib/guarded_count_gate.py --range a..b --cached-only",
                ],
            ),
            1,
            "records it as deferred",
        ),
        (
            "the count gate spelled without a build-free flag but with --range only",
            _fixture_hook([*every, "python3 scripts/lib/guarded_count_gate.py --range a..b"]),
            1,
            "without `--count-only` or `--cached-only`",
        ),
        (
            "a hint that only NAMES the count gate without a flag is not a run of it",
            _fixture_hook(
                [
                    *every,
                    'echo "measure now: python3 scripts/lib/guarded_count_gate.py '
                    '--range a..b"',
                ],
            ),
            0,
            "",
        ),
        (
            "an echo naming a required check does not stand in for running it",
            _fixture_hook(
                [
                    *every[:moved],
                    f'echo "run {every[moved]} some time"',
                    *every[moved + 1 :],
                ],
            ),
            1,
            "not in the hook at all",
        ),
        (
            "an echo piped into the count gate is code, and is read as code",
            _fixture_hook(
                [*every, "echo x | python3 scripts/lib/guarded_count_gate.py --range a..b"]
            ),
            1,
            "without `--count-only` or `--cached-only`",
        ),
        (
            "a judging row with its exit status discarded, the old report shape",
            _fixture_hook(
                [
                    *[c for c in every if "wz_home_path_range" not in c],
                    "if ! wz_home_path_range 'pre-push' \"$range\" || true; then",
                ],
            ),
            1,
            "exit status discarded",
        ),
        (
            "a deferred check that has crept into the ordinary push",
            _fixture_hook([*every, "bash scripts/run-ci.sh --layer U"]),
            1,
            "records it as deferred",
        ),
    ]
    for label, text, want_rc, want_msg in rows:
        got = grade(text)
        rc = 1 if got else 0
        if rc != want_rc:
            failures.append(f"{label}: expected rc={want_rc}, got {rc}: {got}")
        elif want_msg and not any(want_msg in g for g in got):
            failures.append(f"{label}: no finding says {want_msg!r}: {got}")

    for label, (runci, workflows), commit_hook, want_rc, want_msg in _hosted_rows():
        got = hosted_findings(runci, workflows, commit_hook)
        rc = 1 if got else 0
        if rc != want_rc:
            failures.append(f"{label}: expected rc={want_rc}, got {rc}: {got}")
        elif want_msg and not any(want_msg in g for g in got):
            failures.append(f"{label}: no finding says {want_msg!r}: {got}")

    # The rows above would all pass against a grader that checked nothing if
    # the real hook were not also held to the same table, so the selftest ends
    # on the population: every REQUIRED row must be spelled by SOMETHING the
    # fixture builder can produce, i.e. the table and `_every_required` agree.
    if len(every) != len(REQUIRED):
        failures.append("the fixture builder does not cover every REQUIRED row")

    # The port grades the same hook with its own copy of the tables, so the two are held
    # to one row set; and the reading is shown to tell a missing row from none.
    port_text = (REPO_ROOT / PORT_REL).read_text(encoding="utf-8")
    failures.extend(port_findings(port_text))
    short = re.sub(r'Required \{\s*needles: &\["wz_fmt_landed"\].*?\},\n', "", port_text,
                   count=1, flags=re.S)
    if short == port_text or not port_findings(short):
        failures.append("a port missing a REQUIRED row was not read as differing")
    if not port_tables(port_text)[0]:
        failures.append(f"{PORT_REL}: no REQUIRED row was read")

    for f in failures:
        print(f"hook-default-region: SELFTEST FAIL -- {f}", file=sys.stderr)
    if failures:
        return 1
    print(
        "hook-default-region: selftest passed -- a hook holding every row is green "
        "(also with a command wrapped by a backslash); a row only behind the "
        "switch of a local sweep, absent, or only in a comment is red, and so is "
        "a switch of a local sweep on any code line; "
        "the count gate without --count-only/--cached-only, a judging row with "
        "its exit status discarded, and a deferred check in the hook, "
        "the count gate's build-free spelling among them, are red; "
        "an echo naming a command neither satisfies nor trips a row; a check "
        "left to a hosted lane that is unregistered, unwired or does not run it, "
        "or still run by the pre-commit hook it left, is red"
    )
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    ap.add_argument("--selftest", action="store_true")
    args = ap.parse_args()
    if args.selftest:
        return selftest()
    return check(REPO_ROOT)


if __name__ == "__main__":
    sys.exit(main())
