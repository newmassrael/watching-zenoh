#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the verdict ledger: every unit, lane and leg the tree declares,
each with the last verdict a run completed on main, and every place a red can be switched off.

    verdict_ledger.py [--at REV] [--days N] [--max-runs N] [--repo OWNER/NAME] [--json FILE] [--no-dll]
                      [--moved]
    verdict_ledger.py --fresh [--at REV] [--days N] [--repo OWNER/NAME] [--apply] [--no-dll]
    verdict_ledger.py --switches [--at REV] [--json FILE] [--show N]
    verdict_ledger.py --check
    verdict_ledger.py --selftest

## Why

A red no run reports is seen by nobody. From 2026-12-07 to 2026-12-11 the shards of Layer C1bnl
gave no verdict (a table that did not validate, then every shard cancelled at its timeout), and
the legs that failed in them sat on main unseen: every reader of the runs passed over a run that
judged nothing, as if nothing were owed. No verdict is red (owner, 2026-12-12). This ledger is the
reading every gate of that rule starts from: what the tree declares, and what a run last judged of
each.

`--max-runs` bounds the runs read of each workflow (0 reads all); a row it leaves unread says so,
and only a row a unit of the bounded workflow runs. `--moved` gives each failed row whether the
digest of what it reads (`lane_digest.digest` of its lane, or of a leg's part) moved between its
verdict's commit and REV: an unmoved red fails there still, a moved one is no verdict of REV.

## What is declared (`declared`)

The rows, by family, all read from the tree at REV (default `origin/main`):

- `ci.yml`, `nightly.yml`, `mutation.yml`, `platform.yml` (`lane_verdicts.WORKFLOWS`): every unit
  of the workflow (`lane_verdicts.units`), a lane step of a job instance or a job that runs no lane
  step, `<workflow>:<unit id>`; each owed by the kinds of run whose context lets its job run
  (`commit_verdict.contexts_of`, `lane_verdicts.on_event`). A job whose matrix the plan writes is
  one row, `<workflow>:<job>/<lane>/*`, its instances in one run judged together.
- `workflows`: the units of every other workflow of `.github/workflows` that runs on main (a
  push to main, a schedule or another run's end starts it), owed by any run of it; a workflow only
  a tag starts is judged on its tag, not here, and the report names it.
- `lanes`: every lane of `scripts/lib/lanes.toml`, `lane:<id>`: what `scripts/run-ci.sh`
  dispatches, `bx --checks ci` and `scripts/verify-once.sh` run.
- `legs`: every leg of `scripts/lib/nondefault_test_legs.toml`, `leg:<name>` (Layer C1bnl).
- `dll`: each lane `dll_lanes.py` derives as the package DLL's at REV, `dll:<id>`, read as its
  lane's row.
- `records`: each layer of `scripts/run-ci.sh` that reaches a guarded leg (`gate_ledger.guarded_layers`),
  `record:<layer>`. Its verdict is the tree's at REV: a pass when its record or a pending file
  holds a row of every leg's label (`gate_ledger.unrecorded_at`), else no verdict, since the tests
  of a leg no row holds were never compared with anything; it has no window, as a record does not
  age.
- `reach`: each ignored test of a package of the workspace (`test_sets.reach_items`),
  `reach:<package>/<file>:<path>`. Its verdict is the tree's at REV too: a pass when a record or a
  pending file holds a run of it, or of the test that runs it as a child (`test_sets.reach`), else
  no verdict saying why, since an ignored test no leg runs is a test no run judges; no window.

## What a verdict is

An observation is one source's word on one row at one commit of main (a commit REV holds). It is
a verdict when it is `pass` or `fail`; a step or job that was cancelled, skipped, not run, still in
progress or replaced, one that ran out of time (what it did not reach has no word), and a receipt
bx did not measure judge nothing. The sources:

- The runs of main of the last `--days` days, newest first, each read as `commit_verdict.observe`
  reads it (its latest attempt's jobs and its kept plan; a step its plan reused is the pass it
  reused). One run's observations of one row fold as one: a fail when an instance failed, a pass
  when every instance it holds passed, else none (`run_verdict`). A lane step is also its lane's
  observation, so a lane run in twelve shards passes in a run only when the twelve pass there.
- The receipts of the clone's store (`gate_ledger.py`) at commits of main: a whole lane's receipt
  is its lane's; a receipt of a part of Layer C1bnl is its legs' (`row_table.legs_by_part`),
  where a failed one of several legs judges none of them, as it does not name which failed; and any part's is its lane's only when it failed.
- The logs of Layer C1bnl's jobs: a leg's pass line (`nondefault_legs.LEG_TIME`, which names its
  leg) is a pass of the leg, and a FAIL line a fail of the leg it names; a FAIL line that names a
  label alone (a log from before FAIL lines named their leg) is the leg's when one leg of the table
  has that label, and no verdict otherwise. A leg its shard planned (`nondefault_legs.PLANNED`)
  and that has neither line was never run there: no verdict, said with how its job ended. A
  reused shard's legs are read from the log of the run whose pass it reused.

A row's state is its newest verdict, `pass` or `fail`, with the commit, day and source; `unknown`
when it has none in the window. `after` counts the newer observations that judged nothing: a
pass with an `after` is stale, the last run of it gave no word.

## Freshness (`--fresh`)

Every row must hold a fresh verdict: its newest observation is a verdict, within the window of the
run that owes it (`WINDOW_H` by cadence: a unit by the kinds of run that owe it, a lane by its
`cadence` in lanes.toml, a leg by its lane's, a DLL lane by its lane's; a unit of another workflow
by `WORKFLOW_WINDOW_H`). A row is stale when it has no verdict, when a run after its verdict judged
nothing (a cancelled or timed-out shard names each leg it planned and never ran), or when its
verdict is older than its window; and a row that fails is listed, stale too when
`deploy/red-lanes.json` holds no row of its lane, since a red nobody holds is a hidden one. `--fresh`
exits 1 when a row is stale; with `--apply` it sets the status `STATUS` on REV, failure naming how
many. `.github/workflows/verdict-freshness.yml` runs it on main after each run of the hosted
workflows and on a schedule.

## The declaration (`--check`)

`--check` reads the checkout, not GitHub: every row it declares has a window (a workflow that runs
on main and `WORKFLOW_WINDOW_H` does not name is a finding, and so is a window naming a workflow
that does not run on main), and the lane of the legs is a lane of lanes.toml.

## Reading cost

GitHub is asked each run's list once, and each run read once for its jobs and its plan, the
answers of a completed run kept (`commit_verdict.KeptFetch`); a job's log is read once and its
lines of the legs kept (`LEG_LOGS_STORE`). A workflow's runs are read newest first, and a run is
not read when no row its kind owes still lacks a verdict; `--max-runs` bounds the runs read of
one workflow, and a row the bound left unread is said so.

## --switches

Every place of the tree at REV a red can be turned off or not run, by kind (`SWITCHES`): ignored
tests, steps and jobs that may fail, quarantined and soft units, rows of known reds, acks, skip
arguments, handed-off tests, lane declines, exits masked with `|| true`, skip switches of the
environment, and test runs judged by their exit alone (`test_sets.unjudged_runs`). It is an
inventory: it judges nothing and exits 0. The tree is read through two seams, a reader of a path's
text and a `git grep` (`tree_grep`), which a selftest gives a dict of fixtures.

## Exit codes

0 every row passes (`--fresh`: none is stale; `--check`: no finding); 1 a row fails or has no
verdict, or the DLL's lanes were not derived (`--fresh`: a row is stale; `--check`: a finding);
3 some runs could not be read (the ledger is partial, said on stderr); 4 the lists of runs could
not be read; 2 usage.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import re
import subprocess
import sys
import time
from pathlib import Path
from typing import Callable, Iterable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import commit_verdict  # noqa: E402
import lane_verdicts  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = "wz-verdict-ledger/1"
#: The days of runs read by default.
DAYS = 14
#: The most runs read of one workflow by default.
MAX_RUNS = 300
LANES_TOML = "scripts/lib/lanes.toml"
#: The dispatch script whose layers' legs the test records are of (`records`).
RUNCI = "scripts/run-ci.sh"
LEGS_TOML = "scripts/lib/nondefault_test_legs.toml"
#: The lane that runs the legs of LEGS_TOML.
LEG_LANE = "C1bnl"
#: Where the lines of a job's log that speak of legs are kept, by job id (a completed job's log
#: does not change) under the code that picks them (`reader_hash`).
LEG_LOGS_STORE = "verdict-ledger/leg-logs"

PASS, FAIL, UNKNOWN = "pass", "fail", "unknown"
#: The conclusions that are a pass, and a fail. A step that ran out of time is neither.
PASSED = ("success", commit_verdict.REUSED)
FAILED = ("failure",)

EXIT_PASS, EXIT_RED, EXIT_USAGE, EXIT_PARTIAL, EXIT_UNREAD = 0, 1, 2, 3, 4

#: How old a row's newest verdict may be, in hours, by the cadence of the runs that owe it
#: (lanes.toml `cadence`): a push run judges main at each landing, a change run each commit the
#: night dispatcher reaches, and a night once a day; each window is that period with the slack of
#: one late run, and no more, since a run that did not come is no verdict.
WINDOW_H = {"push": 24, "change": 36, "nightly": 36}
#: The window of the units of each workflow that runs on main outside `lane_verdicts.WORKFLOWS`,
#: in hours, from what starts it: another run's end (a day of runs), its schedule (twice its period
#: where that is a day or more, else six hours).
WORKFLOW_WINDOW_H = {
    "cache-prune.yml": 12,
    "fuzz.yml": 48,
    "jobs-judged.yml": 24,
    "lane-verdicts.yml": 24,
    "night-dispatch.yml": 6,
    "push-range-verdict.yml": 24,
    "stalled-run-watch.yml": 6,
    "upstream-watch.yml": 48,
    "verdict-freshness.yml": 6,
}
#: Where a reading of a completed run is kept (`run_key`); a hosted reader keeps the directory
#: above it between runs (verdict-freshness.yml), so a run is read from GitHub once.
RUNS_STORE = "verdict-ledger/runs"
#: The modules a reading of a run is a function of, beside the run (`read_run`).
READER_FILES = ("verdict_ledger.py", "commit_verdict.py", "lane_verdicts.py", "nondefault_legs.py", "row_table.py")
#: The status `--fresh --apply` sets on the commit it read.
STATUS = "verdicts fresh"
RED_LANES = "deploy/red-lanes.json"

HOSTED = tuple(lane_verdicts.WORKFLOWS)
FAMILIES = (*HOSTED, "workflows", "lanes", "legs", "dll", "records", "reach")
#: The families whose verdict is the tree's at REV, not a run's: none has a window.
TREE_FAMILIES = ("records", "reach")


class Row(NamedTuple):
    id: str
    family: str
    #: The kinds of run that owe the row (a unit of a hosted workflow); None: any run of its
    #: workflow, or none for a row of no workflow.
    kinds: tuple[str, ...] | None = None
    lane: str = ""
    workflow: str = ""
    #: the job id of a unit's row
    job: str = ""
    #: how old its newest verdict may be, in hours (`WINDOW_H`); None where none is declared
    window: int | None = None


class Obs(NamedTuple):
    #: when the source judged (a run's creation, a receipt's end), ISO 8601
    when: str
    commit: str
    #: PASS, FAIL or None (no verdict)
    verdict: str | None
    #: what the source said: a conclusion, an outcome, a receipt's verdict
    said: str
    source: str


class Index(NamedTuple):
    """Where a run's unit instance is a row: (workflow, job id, lane, job name) for an instance of a
    static matrix or a job with none, (workflow, job id, lane) for a templated job."""
    named: dict[tuple[str, str, str, str], str]
    templated: dict[tuple[str, str, str], str]
    #: (workflow, job id, lane) that names exactly one row
    alone: dict[tuple[str, str, str], str]

    def find(self, wf: str, job_id: str, lane: str, name: str) -> str | None:
        return (self.named.get((wf, job_id, lane, name))
                or self.named.get((wf, job_id, lane, lane_verdicts.recorded_name(name)))
                or self.templated.get((wf, job_id, lane))
                or self.alone.get((wf, job_id, lane)))


# -- what is declared ------------------------------------------------------------------------------


def _templated(job: dict, matrix: tuple) -> bool:
    return not matrix and "matrix" in (job.get("strategy") or {})


def runs_on_main(wf: str, doc: dict) -> bool:
    """Whether a run on main judges the workflow: a hosted one (its push run or a run of
    nights.json), or one a push to main, a schedule or another run's end starts."""
    if wf in HOSTED:
        return True
    triggers = lane_verdicts._triggers_of(doc)
    if "schedule" in triggers or "workflow_run" in triggers:
        return True
    push = triggers.get("push")
    if "push" not in triggers:
        return False
    if not isinstance(push, dict):
        return True
    branches = push.get("branches")
    return "main" in (branches or []) if branches is not None else not push.get("tags")


def window_of(kinds: tuple[str, ...] | None, change: set[str]) -> int | None:
    """The window of a unit of a hosted workflow by the kinds of run that owe it."""
    if not kinds:
        return None
    if commit_verdict.PUSH in kinds:
        return WINDOW_H["push"]
    return WINDOW_H["change"] if any(k in change for k in kinds) else WINDOW_H["nightly"]


def change_titles(nights: str | None) -> set[str]:
    """The titles of the change runs of nights.json."""
    try:
        doc = json.loads(nights) if nights else {}
    except ValueError:
        return set()
    return {str(e.get("title")) for e in (doc.get("change") or []) if isinstance(e, dict)}


def unit_rows(wf: str, doc: dict, dispatched: dict[str, list[tuple[str, dict]]], change: set[str] = frozenset()
              ) -> tuple[list[Row], dict, dict]:
    """The rows of a workflow's units, and their index entries (named, templated)."""
    jobs = {str(k): v or {} for k, v in (doc.get("jobs") or {}).items()}
    hosted = wf in HOSTED
    kinds = commit_verdict.contexts_of(wf, doc, dispatched) if hosted else None
    rows: list[Row] = []
    named: dict[tuple[str, str, str, str], str] = {}
    templated: dict[tuple[str, str, str], str] = {}
    seen: set[str] = set()
    for u in lane_verdicts.units(wf, doc):
        job = jobs.get(u.job) or {}
        if _templated(job, u.matrix):
            rid = f"{wf}:{u.job}/{u.lane}/*" if u.lane else f"{wf}:{u.job}/*"
            templated[(wf, u.job, u.lane)] = rid
        else:
            rid = f"{wf}:{u.id}"
            named[(wf, u.job, u.lane, u.job_name)] = rid
        if rid in seen:
            continue
        seen.add(rid)
        by = None if kinds is None else tuple(k for k, ctx in kinds if lane_verdicts.on_event(job, ctx))
        window = window_of(by, set(change)) if hosted else WORKFLOW_WINDOW_H.get(wf)
        rows.append(Row(rid, wf if hosted else "workflows", by, u.lane, wf, u.job, window))
    return rows, named, templated


def leg_label(package: str, tokens: Iterable[str], filt: str) -> str:
    """The label the legs gate names a leg by (`leg_label` in nondefault-tests-gate.sh): its
    `@env` words, its package, the count of its feature tokens and its filter."""
    tokens = tuple(tokens)
    env = [t[len("@env:"):] for t in tokens if t.startswith("@env:")]
    return f"{' '.join(env) + ' ' if env else ''}{package} --features <{len(tokens)}> {filt or '<whole crate>'}"


class Legs(NamedTuple):
    names: list[str]
    #: label -> the names of the legs that have it
    by_label: dict[str, list[str]]
    #: part of Layer C1bnl -> the names of its legs, those of one build (`row_table.legs_by_part`)
    by_part: dict[str, list[str]]


def legs_of(text: str | None) -> Legs:
    import row_table

    if not text:
        return Legs([], {}, {})
    listed = row_table.legs(row_table.parse(text))
    by_label: dict[str, list[str]] = {}
    for leg in listed:
        by_label.setdefault(leg_label(leg.package, leg.tokens, leg.filter), []).append(leg.name)
    return Legs([leg.name for leg in listed], by_label, {part: [leg.name for leg in legs] for part, legs in row_table.legs_by_part(listed).items()})


def lane_entries(text: str | None) -> dict[str, tuple[str, tuple[str, ...]]]:
    """Each lane of a declaration with its cadence and the packages it declares."""
    import lane_decl

    if not text:
        return {}
    entries, _ = lane_decl.parse(text)
    return {e.id: (e.cadence, tuple(e.packages)) for e in entries}


class Declared(NamedTuple):
    rows: list[Row]
    index: Index
    legs: Legs
    #: why the DLL's lanes are not rows, or ""
    dll_note: str
    #: the workflows no run of main judges (a tag starts them)
    off_main: tuple[str, ...] = ()
    #: the packages each lane declares (lanes.toml), for the owner a row is given
    packages: dict[str, tuple[str, ...]] = {}


def declared(show: Callable[[str, str], str | None], rev: str, workflows: list[str],
             dll: Callable[[], list[str]] | None, reached: dict[str, str | None] | None = None) -> Declared:
    """Every row the tree at `rev` declares (module docstring); `reached` is `test_sets.reach`
    of the tree, whose tests are the `reach` rows."""
    nights = show(rev, commit_verdict.NIGHTS)
    dispatched = commit_verdict.kinds_of(nights) if nights else {}
    change = change_titles(nights)
    rows: list[Row] = []
    named: dict = {}
    templated: dict = {}
    off_main: list[str] = []
    for wf in workflows:
        doc = commit_verdict.workflow_doc(show(rev, f"{commit_verdict.WORKFLOW_DIR}/{wf}"))
        if not runs_on_main(wf, doc):
            off_main.append(wf)
            continue
        got, n, t = unit_rows(wf, doc, dispatched, change)
        rows += got
        named.update(n)
        templated.update(t)
    by_place: dict[tuple[str, str, str], set[str]] = {}
    for (wf, job, lane, _name), rid in named.items():
        by_place.setdefault((wf, job, lane), set()).add(rid)
    alone = {k: next(iter(v)) for k, v in by_place.items() if len(v) == 1}
    entries = lane_entries(show(rev, LANES_TOML))
    windows = {lane: WINDOW_H.get(c) for lane, (c, _) in entries.items()}
    rows += [Row(f"lane:{lane}", "lanes", None, lane, window=windows[lane]) for lane in entries]
    legs = legs_of(show(rev, LEGS_TOML))
    rows += [Row(f"leg:{name}", "legs", None, LEG_LANE, window=windows.get(LEG_LANE)) for name in legs.names]
    note = ""
    if dll is None:
        note = "not asked (--no-dll)"
    else:
        try:
            rows += [Row(f"dll:{lane}", "dll", None, lane, window=windows.get(lane)) for lane in dll()]
        except Exception as err:  # noqa: BLE001 -- the derivation refuses in many ways; each is a reason said
            note = f"not derived: {err}"
    script = show(rev, RUNCI)
    if script:
        import gate_ledger  # noqa: PLC0415 -- the reader of a layer's legs

        rows += [Row(f"record:{layer}", "records", None, layer) for layer in sorted(gate_ledger.guarded_layers(script))]
    rows += [Row(f"reach:{test}", "reach") for test in sorted(reached or {})]
    packages = {lane: pkgs for lane, (_, pkgs) in entries.items()}
    return Declared(rows, Index(named, templated, alone), legs, note, tuple(off_main), packages)


# -- the observations ------------------------------------------------------------------------------


def run_verdict(outcomes: list[str]) -> tuple[str | None, str]:
    """One run's verdict of a row from what it says of each of the row's instances (module
    docstring): a fail when one failed, a pass when every one passed, else none and why."""
    if not outcomes:
        return None, "not run"
    failed = next((o for o in outcomes if o in FAILED), None)
    if failed is not None:
        return FAIL, failed
    if all(o in PASSED for o in outcomes):
        return PASS, outcomes[0]
    return None, next(o for o in outcomes if o not in PASSED)


#: The word a leg its shard planned and that has no verdict in the log is read as.
PLANNED_WORD = "planned"
#: A leg's FAIL line that names its leg (`nondefault_legs.judge`), and one of a log from before
#: FAIL lines named it, which names a label.
LEG_FAIL = re.compile(r"nondefault-tests: FAIL -- .*? \[(?P<leg>[^\]\s]+)\]")
LEG_FAIL_LABEL = re.compile(r"nondefault-tests: FAIL -- (?P<label>.+?)(?: \(exit -?\d+\))?\s*$")


def legs_said(log: str, legs: Legs) -> dict[str, str]:
    """What a Layer C1bnl job's log says of each leg: PASS, FAIL, or why its FAIL line names no one
    leg. A fail is never undone by a pass of the same log."""
    import nondefault_legs

    out: dict[str, str] = {}
    known = set(legs.names)
    for line in log.splitlines():
        m = nondefault_legs.PLANNED.search(line)
        if m:
            if m.group(2) in known:
                out.setdefault(m.group(2), PLANNED_WORD)
            continue
        m = nondefault_legs.LEG_TIME.search(line)
        if m:
            if m.group(2) in known and out.get(m.group(2)) != FAIL:
                out[m.group(2)] = PASS
            continue
        m = LEG_FAIL.search(line)
        if m and m.group("leg") in known:
            out[m.group("leg")] = FAIL
            continue
        m = LEG_FAIL_LABEL.search(line)
        if not m:
            continue
        names = legs.by_label.get(m.group("label").strip()) or []
        if len(names) == 1:
            out[names[0]] = FAIL
        else:
            for name in names:
                if out.get(name) not in (PASS, FAIL):
                    out[name] = f"a FAIL line names its label, which {len(names)} legs have"
    return out


class Source(NamedTuple):
    """What the ledger reads of GitHub and of the clone."""
    fetch: Callable[[str], bytes]
    repo: str
    show: Callable[[str, str], str | None]
    #: the lines of a job's log, by its id
    log: Callable[[int], str]
    #: a reading of a run kept by its key (`run_key`), or None; and the keeper of one
    kept_run: Callable[[str], "dict | None"] = lambda _key: None
    keep_run: Callable[[str, dict], None] = lambda _key, _record: None


class Reading(NamedTuple):
    obs: dict[str, list[Obs]]
    read: int
    listed: int
    unread: list[str]
    #: the workflows whose runs the bound stopped, with the first run not read
    capped: dict[str, str]


def list_runs(src: Source, wf: str, since: str) -> list[dict]:
    """The runs of a workflow on main created since the day, newest first."""
    out: list[dict] = []
    page = 1
    while True:
        got = json.loads(src.fetch(f"repos/{src.repo}/actions/workflows/{wf}/runs?branch=main"
                                   f"&created=%3E%3D{since}&per_page=100&page={page}"))
        runs = got.get("workflow_runs") or []
        out += runs
        if len(runs) < 100:
            break
        page += 1
    return sorted(out, key=lambda r: (str(r.get("created_at") or ""), int(r.get("id") or 0)), reverse=True)


def reader_hash() -> str:
    import hashlib

    whole = hashlib.sha256()
    here = Path(__file__).resolve().parent
    for name in READER_FILES:
        whole.update(name.encode() + b"\0" + (here / name).read_bytes())
    return whole.hexdigest()


def run_key(run: dict) -> str:
    """What a reading of a completed run is kept by: its id, its attempt and its last update (a
    re-run moves both), and the code that reads it (¦READER_FILES¦)."""
    return f"{int(run['id'])}-{run.get('run_attempt') or 1}-{run.get('updated_at') or ''}-{reader_hash()[:16]}"


def read_run(src: Source, run: dict, wf: str, kind: str, doc: dict, legs: Legs) -> dict:
    """What one completed run says, before it is put in rows: each unit instance's outcomes, and
    what the log behind each instance of Layer C1bnl says of the legs. A function of the run (its
    latest attempt), its workflow file at its head and the table of legs, so it is kept by
    ¦run_key¦."""
    run_id = int(run["id"])
    jobs = commit_verdict.read_jobs(src.fetch, src.repo, run_id)
    plan = (commit_verdict.read_plan(src.fetch, src.repo, run_id)
            if lane_verdicts.PLAN_JOB in (doc.get("jobs") or {}) else None)
    seen, ids = commit_verdict.observe(commit_verdict.RunRead(run, wf, kind, jobs, plan, doc))
    job_of = {str(j.get("name") or ""): j for j in jobs}
    units: list[dict] = []
    said: dict[str, dict[str, str]] = {}
    unread: list[str] = []
    for orow, got in seen.items():
        job_id, lane = ids[orow]
        units.append({"name": orow[1], "job": job_id, "lane": lane, "outcomes": [s.outcome for s in got]})
        if lane == LEG_LANE:
            for s in got:
                said.setdefault(orow[1], {}).update(
                    _legs_of_instance(src, legs, s, job_of.get(orow[1]), orow[1], unread))
    return {"units": units, "legs": said, "unread": unread}


def read_runs(src: Source, d: Declared, workflows: list[str], since: str, on_main: Callable[[str], bool],
              dispatched: dict[str, list[tuple[str, dict]]], max_runs: int, rev_docs: dict[str, dict]) -> Reading:
    """The observations of the runs of main since the day (module docstring)."""
    obs: dict[str, list[Obs]] = {}
    have: set[str] = set()
    unread: list[str] = []
    capped: dict[str, str] = {}
    leg_rows = [f"leg:{n}" for n in d.legs.names]
    by_wf: dict[str, list[Row]] = {}
    for r in d.rows:
        if r.workflow:
            by_wf.setdefault(r.workflow, []).append(r)
    total = listed = 0
    legs_at: dict[str, Legs] = {}

    def legs_then(sha: str) -> Legs:
        # A log's lines name the legs of the table its run checked out: a label is read by that
        # table, never by today's, which may give it to a leg added since.
        if sha not in legs_at:
            legs_at[sha] = legs_of(src.show(sha, LEGS_TOML)) if sha else d.legs
        return legs_at[sha]

    def legs_pending() -> bool:
        return any(r not in have for r in leg_rows)

    def wanted(r: Row) -> bool:
        return (r.id not in have or (bool(r.lane) and f"lane:{r.lane}" not in have)
                or (r.lane == LEG_LANE and legs_pending()))

    def add(rid: str, o: Obs) -> None:
        obs.setdefault(rid, []).append(o)
        if o.verdict:
            have.add(rid)

    for wf in workflows:
        rows = by_wf.get(wf) or []
        if not rows:
            continue
        try:
            runs = list_runs(src, wf, since)
        except (commit_verdict.Unreadable, ValueError, AttributeError) as err:
            raise commit_verdict.Unreadable(f"the runs of {wf}: {err}") from err
        listed += len(runs)
        path = f"{commit_verdict.WORKFLOW_DIR}/{wf}"
        read = 0
        for run in runs:
            if run.get("status") != "completed" or run.get("event") == "pull_request":
                continue
            commit = commit_verdict.judged_commit(run)
            if not on_main(commit):
                continue
            text = src.show(str(run.get("head_sha") or ""), path)
            doc = commit_verdict.workflow_doc(text) if text else rev_docs.get(wf) or {}
            kind = None
            if wf in HOSTED:
                kind = commit_verdict.kind_of_run(run, commit_verdict.contexts_of(wf, doc, dispatched))
                if kind is None:
                    continue
            if not any(wanted(r) and (r.kinds is None or kind in r.kinds) for r in rows):
                continue
            if max_runs and read >= max_runs:
                capped[wf] = str(run.get("created_at") or "")
                break
            read += 1
            run_id = int(run["id"])
            key = run_key(run)
            record = src.kept_run(key)
            if record is None:
                try:
                    record = read_run(src, run, wf, kind or "", doc, legs_then(str(run.get("head_sha") or "")))
                except commit_verdict.Unreadable as err:
                    unread.append(f"{wf} run {run_id}: {err}")
                    continue
                if record["unread"]:
                    unread += record["unread"]
                else:
                    src.keep_run(key, record)
            when = str(run.get("created_at") or "")
            source = f"{wf} run {run_id}"
            per_row: dict[str, list[str]] = {}
            for unit in record["units"]:
                rid = d.index.find(wf, unit["job"], unit["lane"], unit["name"])
                if rid:
                    per_row.setdefault(rid, []).extend(unit["outcomes"])
                if unit["lane"]:
                    per_row.setdefault(f"lane:{unit['lane']}", []).extend(unit["outcomes"])
            for name, said in record["legs"].items():
                for leg, word in said.items():
                    if f"leg:{leg}" in leg_rows:
                        add(f"leg:{leg}", Obs(when, commit, word if word in (PASS, FAIL) else None, word,
                                              f"{source} ({name})"))
            for rid, outcomes in per_row.items():
                verdict, said_ = run_verdict(outcomes)
                add(rid, Obs(when, commit, verdict, said_, source))
        total += read
    return Reading(obs, total, listed, unread, capped)


def _legs_of_instance(src: Source, legs: Legs, seen: "commit_verdict.Seen", job: dict | None, name: str,
                      unread: list[str]) -> dict[str, str]:
    """What the log behind one observation of a Layer C1bnl instance says of the legs: its own
    job's, or, for a pass its plan reused, the job of the run that passed it."""
    try:
        if seen.outcome == commit_verdict.REUSED:
            held = seen.inherited or {}
            if not held.get("run"):
                return {}
            jobs = commit_verdict.read_jobs(src.fetch, src.repo, int(held["run"]))
            job = next((j for j in jobs if str(j.get("name") or "") == str(held.get("job") or name)), None)
        if not job or job.get("status") != "completed" or job.get("conclusion") == "skipped":
            return {}
        said = legs_said(src.log(int(job["id"])), legs)
        ended = f"planned in {name}, not run: its job ended {job.get('conclusion') or 'with no conclusion'}"
        return {leg: ended if word == PLANNED_WORD else word for leg, word in said.items()}
    except (commit_verdict.Unreadable, ValueError, KeyError, TypeError) as err:
        unread.append(f"the legs of {name}: {err}")
        return {}


def read_receipts(records: Iterable[dict], on_main: Callable[[str], bool], since: str, legs: Legs
                  ) -> dict[str, list[Obs]]:
    """The observations of the clone's receipts (module docstring); `records` are sound receipts."""
    out: dict[str, list[Obs]] = {}
    for rec in records:
        commit = str(rec.get("commit") or "")
        when = str(rec.get("ended") or rec.get("started") or "")
        if not commit or when[:10] < since or not on_main(commit):
            continue
        said = str(rec.get("verdict") or "")
        verdict = said if said in (PASS, FAIL) else None
        lane_id = str(rec.get("lane_id") or rec.get("lane") or "")
        lane, _, part = lane_id.partition(":")
        o = Obs(when, commit, verdict, said or "no verdict",
                f"receipt {(rec.get('executor') or {}).get('clone') or '?'}")
        if not part:
            out.setdefault(f"lane:{lane}", []).append(o)
            continue
        names = legs.by_part.get(part, []) if lane == LEG_LANE else []
        # A receipt does not say which of several legs failed, so it is a verdict of none of them.
        of_leg = o._replace(verdict=None, said=f"a leg of part {part} failed") if verdict == FAIL and len(names) > 1 else o
        for name in names:
            out.setdefault(f"leg:{name}", []).append(of_leg)
        if verdict == FAIL:
            out.setdefault(f"lane:{lane}", []).append(o._replace(said=f"part {part} failed"))
    return out


def store_records(root: Path) -> list[dict]:
    """Every sound receipt of the clone's store (`gate_ledger.all_receipts`)."""
    import gate_ledger

    return gate_ledger.all_receipts(root)


# -- the ledger ------------------------------------------------------------------------------------


def record_obs(d: Declared, unrecorded: dict[str, list[str]], commit: str, when: str) -> dict[str, list[Obs]]:
    """The observation of each `records` row at `commit`: a pass when `unrecorded`
    (`gate_ledger.unrecorded_at`) names no leg of its layer, else no verdict naming the legs."""
    out: dict[str, list[Obs]] = {}
    for r in d.rows:
        if r.family != "records":
            continue
        missing = unrecorded.get(r.lane)
        said = (f"no row of leg(s) {', '.join(missing)} in deploy/test-sets/{r.lane}.txt or a pending file: "
                "the tests they run were never compared" if missing else f"deploy/test-sets/{r.lane}.txt holds every leg")
        out[r.id] = [Obs(when, commit, None if missing else PASS, said, "tree")]
    return out


def reach_obs(reached: dict[str, str | None], commit: str, when: str) -> dict[str, list[Obs]]:
    """The observation of each `reach` row at `commit`: a pass where `reached` (`test_sets.reach`)
    says nothing against it, else no verdict saying why."""
    return {f"reach:{test}": [Obs(when, commit, None if why else PASS, why or "a record holds a run of it", "tree")]
            for test, why in reached.items()}


def fold(obs: list[Obs]) -> dict:
    """A row's state from its observations (module docstring)."""
    ordered = sorted(obs, key=lambda o: o.when, reverse=True)
    last = next((o for o in ordered if o.verdict), None)
    after = [o for o in ordered if not o.verdict and (last is None or o.when > last.when)]
    out = {"state": last.verdict if last else UNKNOWN, "after": len(after),
           "newest_unjudged": f"{after[0].said} ({after[0].source})" if after else ""}
    if last:
        out.update({"sha": last.commit, "date": last.when[:10], "at": last.when, "said": last.said,
                    "source": last.source})
    return out


def owner_of(r: Row, d: Declared, owners: dict[str, str]) -> str:
    """Who a row that holds no fresh verdict goes to: the owner its unit's row of red-lanes.json
    names, else the lane and the crates it judges (a leg's crate is its package)."""
    unit = red_unit(r)
    if owners.get(unit):
        return owners[unit]
    if r.family == "legs":
        return f"crate {r.id[len('leg:'):].split(':')[0]}, lane {LEG_LANE}"
    if r.lane:
        pkgs = d.packages.get(r.lane) or ()
        return f"lane {r.lane}" + (f", crates {', '.join(p.split(':')[-1] for p in pkgs)}" if pkgs else "")
    return f"job {r.workflow}:{r.job}"


def red_owners(text: str | None) -> dict[str, str]:
    """The owner each row of red-lanes.json names, by its unit."""
    try:
        doc = json.loads(text) if text else {}
    except ValueError:
        return {}
    out: dict[str, str] = {}
    for row in doc.get("rows") or [] if isinstance(doc, dict) else []:
        if isinstance(row, dict) and row.get("owner"):
            out[str(row.get("lane") or "").split(" :: ")[0]] = str(row["owner"])
    return out


def ledger(d: Declared, observed: dict[str, list[Obs]], since: str, capped: dict[str, str],
           owners: dict[str, str] | None = None) -> list[dict]:
    """Each declared row with its state and the owner it goes to, and for a row with no verdict, why."""
    lanes = {r.lane for r in d.rows if r.family == "lanes"}
    # A lane, and a leg by its lane, is read from the workflows whose units run it, so only a cap on
    # one of those leaves it unread.
    lane_wfs: dict[str, set[str]] = {}
    for r in d.rows:
        if r.workflow and r.lane:
            lane_wfs.setdefault(r.lane, set()).add(r.workflow)
    out: list[dict] = []
    for r in d.rows:
        got = fold(observed.get(f"lane:{r.lane}" if r.family == "dll" else r.id) or [])
        row = {"id": r.id, "family": r.family, "window": r.window, "unit": red_unit(r),
               "owner": owner_of(r, d, owners or {}), **got}
        if got["state"] == UNKNOWN and r.family == "records":
            row["why"], row["cause"] = got["newest_unjudged"] or "no reading of its record", "unrecorded"
        elif got["state"] == UNKNOWN and r.family == "reach":
            row["why"], row["cause"] = got["newest_unjudged"] or "no reading of the records", "unreached"
        elif got["state"] == UNKNOWN:
            stopped = sorted(({r.workflow} if r.workflow else set())
                             | lane_wfs.get(LEG_LANE if r.family == "legs" else r.lane, set()) & set(capped))
            stopped = [w for w in stopped if w in capped]
            if r.kinds == ():
                cause, why = "owed-by-no-run", "owed by no run: no run of the push or of nights.json lets its job run"
            elif got["after"]:
                cause, why = "judged-nothing", f"no verdict since {since}; newest: {got['newest_unjudged']}"
            elif r.family == "dll" and r.lane not in lanes:
                cause, why = "no-lane", "no lane of lanes.toml has this id"
            elif stopped:
                cause, why = "capped", f"no verdict in the runs read (--max-runs stopped {', '.join(stopped)})"
            else:
                cause, why = "unobserved", f"no run or receipt of main since {since} observed it"
            row["why"], row["cause"] = why, cause
        out.append(row)
    return out


def digest_unit(r: Row, d: Declared) -> str | None:
    """The unit whose digest (`lane_digest.digest`) holds what a row reads: a leg's part of Layer
    C1bnl, a lane's id, and for a job that runs no lane step, the job itself
    (`lane_digest.job_unit`); None for a row of neither."""
    if r.family == "legs":
        name = r.id[len("leg:"):]
        part = next((p for p, names in d.legs.by_part.items() if name in names), None)
        return f"{LEG_LANE}:{part}" if part else None
    if r.lane:
        return r.lane
    if r.workflow and r.job:
        import lane_digest

        return lane_digest.job_unit(r.workflow, r.job)
    return None


def mark_moved(rows: list[dict], d: Declared, tip: str, digest_of: Callable[[str, str], str],
               reads_of: Callable[[str, str], "set[str] | None"] | None = None,
               changed: Callable[[str, str], set[str]] | None = None) -> None:
    """Gives each failed row `moved`: `unmoved` when what it reads is the same at its verdict's
    commit and at `tip` (it fails there still, as far as a verdict can say), `moved` when it differs
    (no verdict yet of what is there), or `cannot judge: <why>`, which is neither.

    What it reads is the digest of its unit (`digest_of`, the old commit's read with the tip's
    declaration). Where the old commit's tree cannot be read by today's reader, the paths the unit
    reads at the tip (`reads_of`, None for a unit that reads the whole tree) are held to the paths
    that changed between the two (`changed`): every path that decides what a unit reads (the
    dispatch script, the declaration, a manifest) is one of them, so a unit none of whose paths
    changed read the same there. A job that runs no lane step is read as its steps say
    (`lane_digest.job_unit`); a row of no unit is not judged."""
    by_id = {r.id: r for r in d.rows}
    memo: dict[tuple[str, str], str] = {}

    def of(rev: str, unit: str) -> str:
        if (rev, unit) not in memo:
            memo[rev, unit] = digest_of(rev, unit)
        return memo[rev, unit]

    def why(err: Exception) -> str:
        return f"{type(err).__name__}: {str(err)[:160]}"

    for row in rows:
        if row["state"] != FAIL:
            continue
        unit = digest_unit(by_id[row["id"]], d)
        if unit is None:
            row["moved"] = "cannot judge: it is the row of no lane and no job"
            continue
        try:
            now = of(tip, unit)
        except Exception as err:  # noqa: BLE001 -- the digest's reader names what it could not read
            row["moved"] = f"cannot judge: the tip's digest: {why(err)}"
            continue
        try:
            then = of(row["sha"], unit)
        except Exception as err:  # noqa: BLE001 -- the old tree's reading failed; the paths decide
            if reads_of is None or changed is None:
                row["moved"] = f"cannot judge: its commit's digest: {why(err)}"
                continue
            try:
                reads = reads_of(tip, unit)
                moved = changed(row["sha"], tip)
            except Exception as err2:  # noqa: BLE001
                row["moved"] = f"cannot judge: its commit's digest: {why(err)}; its paths: {why(err2)}"
                continue
            if reads is None:
                row["moved"] = f"cannot judge: it reads the whole tree, and its commit's digest: {why(err)}"
            elif reads & moved:
                row["moved"] = f"moved: {len(reads & moved)} path(s) it reads changed, e.g. {sorted(reads & moved)[0]}"
            else:
                row["moved"] = f"unmoved: none of the {len(reads)} path(s) it reads at the tip changed"
            continue
        row["moved"] = "unmoved" if then == now else "moved"


def unit_reads(root: Path, rev: str, unit: str) -> set[str] | None:
    """The paths a unit's record reads at `rev` (`lane_digest.record`), and those that decide its
    key beside them: the dispatch script and the declaration, whose definitions it holds (for a
    job, its workflow and the declaration of what jobs build), the toolchain pin, and every lock
    where it builds a locked package; None for an opaque record."""
    import lane_digest

    rec = lane_digest.record(root, rev, unit)
    if rec["opaque"]:
        return None
    inputs = rec["inputs"]
    out = {str(row[0]) for row in inputs["files"]} | {str(p) for p, _ in inputs["gitlinks"]}
    out |= {str(p) for p, _ in rec["spec"]["scripts"]}
    if unit.startswith(lane_digest.JOB_UNIT):
        out |= {f"{lane_digest.WORKFLOW_DIR}/{unit[len(lane_digest.JOB_UNIT):].split(':', 1)[0]}",
                lane_digest.JOB_DECL, "rust-toolchain.toml"}
    else:
        out |= {lane_digest.RUNCI, LANES_TOML, "rust-toolchain.toml"}
    if inputs["lock"]:
        out |= {p for p in lane_digest.context(root, rev).tree.paths() if p.endswith("Cargo.lock")}
    return out


def changed_paths(root: Path, a: str, b: str) -> set[str]:
    import subprocess

    done = subprocess.run(["git", "-C", str(root), "diff", "--no-renames", "--name-only", a, b],
                          capture_output=True, text=True, check=True)
    return set(done.stdout.split())


def red_unit(r: Row) -> str:
    """The unit a row of deploy/red-lanes.json would name for the row (`red_lanes.py`): its lane, or
    `job:<job id>` for a job that runs no lane step."""
    if r.lane:
        return r.lane
    return f"job:{r.job}" if r.job else ""


def held_reds(text: str | None) -> set[str]:
    """The units deploy/red-lanes.json holds red: a row's lane, a part's lane, a test case's unit."""
    try:
        doc = json.loads(text) if text else {}
    except ValueError:
        return set()
    out: set[str] = set()
    for row in doc.get("rows") or [] if isinstance(doc, dict) else []:
        unit = str((row or {}).get("lane") or "").split(" :: ")[0]
        out.add(unit)
        if not unit.startswith("job:"):
            out.add(unit.split(":")[0])
    return out


def _hours(at: str, now: dt.datetime) -> float:
    when = dt.datetime.fromisoformat(at.replace("Z", "+00:00"))
    if when.tzinfo is None:
        when = when.replace(tzinfo=dt.timezone.utc)
    return (now - when).total_seconds() / 3600


def stale(row: dict, now: dt.datetime, held: set[str]) -> str:
    """Why a row of the ledger holds no fresh verdict (module docstring, "Freshness"), or ""."""
    if row["family"] in TREE_FAMILIES:
        return row.get("why") or "no verdict" if row["state"] == UNKNOWN else ""
    if row["window"] is None:
        return "no window is declared for it"
    if row["state"] == UNKNOWN:
        return row.get("why") or "no verdict"
    if row["after"]:
        return f"the newest run after its {row['state']} on {row['date']} judged nothing: {row['newest_unjudged']}"
    age = _hours(row["at"], now)
    if age > row["window"]:
        return f"its newest verdict ({row['state']} on {row['date']}) is {age:.0f} h old, past its window of " \
               f"{row['window']} h"
    if row["state"] == FAIL and row["unit"] not in held:
        return f"failed on {row['date']} ({row['source']}), and {RED_LANES} holds no row of {row['unit'] or row['id']}"
    return ""


def counts(rows: list[dict]) -> dict[str, dict[str, int]]:
    """Per family: the rows of each state, those a later run judged nothing of (`stale`), the
    unknown rows by their cause (`unknown:<cause>`) and the failed rows by whether their inputs
    moved since (`fail:<moved>`, with `--moved`)."""
    out: dict[str, dict[str, int]] = {}
    for row in rows:
        c = out.setdefault(row["family"], {PASS: 0, FAIL: 0, UNKNOWN: 0, "stale": 0})
        c[row["state"]] += 1
        if row["state"] != UNKNOWN and row["after"]:
            c["stale"] += 1
        if row.get("cause"):
            c[f"unknown:{row['cause']}"] = c.get(f"unknown:{row['cause']}", 0) + 1
        if row.get("moved"):
            word = row["moved"].split(":")[0]
            c[f"fail:{word}"] = c.get(f"fail:{word}", 0) + 1
    return {f: out[f] for f in FAMILIES if f in out}


def report(rows: list[dict], reading: Reading, rev: str, since: str, note: str, off_main: Iterable[str] = ()
           ) -> list[str]:
    lines = [f"verdict-ledger: {rev[:12]}, main's runs since {since}: {reading.read} read of "
             f"{reading.listed} listed, {len(reading.unread)} unread"]
    for fam, c in counts(rows).items():
        extra = "".join(f", {k} {v}" for k, v in sorted(c.items()) if ":" in k)
        lines.append(f"  {fam}: {sum(c[k] for k in (PASS, FAIL, UNKNOWN))} row(s): {c[PASS]} pass, "
                     f"{c[FAIL]} fail, {c[UNKNOWN]} unknown; {c['stale']} stale{extra}")
    if note:
        lines.append(f"  dll: {note}")
    if off_main:
        lines.append(f"  not judged on main (a tag starts them): {', '.join(off_main)}")
    for wf, first in sorted(reading.capped.items()):
        lines.append(f"  {wf}: --max-runs stopped the reading before the run of {first}")
    for row in rows:
        if row["state"] == FAIL:
            lines.append(f"FAIL     {row['id']}  [{row['owner']}]  {row['sha'][:12]} {row['date']} {row['source']}")
    for row in rows:
        if row["state"] == UNKNOWN:
            lines.append(f"UNKNOWN  {row['id']}  [{row['owner']}]  {row['why']}")
    return lines


def fresh_report(rows: list[dict], now: dt.datetime, held: set[str]) -> tuple[list[str], int]:
    """The stale rows, one a line, and how many."""
    lines: list[str] = []
    for row in rows:
        why = stale(row, now, held)
        if why:
            lines.append(f"STALE    {row['id']}  [{row['owner']}]  {why}")
    for row in rows:
        if row["state"] == FAIL and row["unit"] in held and not stale(row, now, held):
            lines.append(f"HELD RED {row['id']}  {row['sha'][:12]} {row['date']} ({RED_LANES})")
    n = sum(line.startswith("STALE") for line in lines)
    return [f"verdict-ledger: {n} of {len(rows)} row(s) hold no fresh verdict", *lines], n


def set_status(repo: str, sha: str, stale_rows: int, total: int) -> None:
    state = "failure" if stale_rows else "success"
    said = (f"{stale_rows} of {total} rows hold no fresh verdict" if stale_rows
            else f"each of {total} rows holds a fresh verdict")
    done = subprocess.run(["gh", "api", "-X", "POST", f"repos/{repo}/statuses/{sha}", "-f", f"state={state}",
                           "-f", f"context={STATUS}", "-f", f"description={said}"], capture_output=True, text=True)
    if done.returncode != 0:
        raise commit_verdict.Unreadable(f"the status could not be set: {done.stderr.strip()}")


def check_declared(d: Declared, workflows: dict[str, dict]) -> list[str]:
    """What the declaration of rows and windows lacks (module docstring, "The declaration")."""
    found = [f"WINDOW {r.id}: no window is declared for it ({'owed by no run' if r.kinds == () else 'its cadence'})"
             for r in d.rows if r.window is None and r.family not in ("dll", *TREE_FAMILIES)]
    on_main = {wf for wf, doc in workflows.items() if runs_on_main(wf, doc) and wf not in HOSTED}
    found += [f"WINDOW {wf}: it runs on main and WORKFLOW_WINDOW_H names no window for it"
              for wf in sorted(on_main - set(WORKFLOW_WINDOW_H))]
    found += [f"WINDOW {wf}: WORKFLOW_WINDOW_H names it, and no run of main judges it"
              for wf in sorted(set(WORKFLOW_WINDOW_H) - on_main)]
    if not any(r.id == f"lane:{LEG_LANE}" for r in d.rows):
        found.append(f"LEGS {LEG_LANE}: the lane of {LEGS_TOML} is no lane of {LANES_TOML}")
    return list(dict.fromkeys(found))


# -- the switches ----------------------------------------------------------------------------------


class Switch(NamedTuple):
    kind: str
    about: str
    #: (pattern, pathspecs, case-insensitive) for a git grep, or None for a reader of its own
    grep: tuple[str, tuple[str, ...], bool] | None


SWITCHES = (
    Switch("ignored-test", "a test the default run does not run (#[ignore], cfg_attr(.., ignore))",
           (r"#\[ignore\b|cfg_attr\(.*\bignore\b", ("*.rs", ":(exclude)vendor/**"), False)),
    Switch("may-fail", "a step or job whose failure fails nothing (continue-on-error)",
           (r"continue-on-error", (".github",), False)),
    Switch("allow-fail", "a word that lets a command fail",
           (r"allow[-_]?fail", ("scripts", ".github", ".githooks", "deploy", "bx.toml"), True)),
    Switch("ack", "a read of WZ_ACK_RED, which waves a red through",
           (r"WZ_ACK_RED", ("scripts", ".github", ".githooks"), False)),
    Switch("ack-row", "a row of docs/hosted-red-acks.md", None),
    Switch("quarantine", "an entry of deploy/quarantine.json: its lane runs and blocks nothing", None),
    Switch("soft", "a soft site of deploy/soft_jobs.json", None),
    Switch("red-row", "a row of deploy/red-lanes.json: a known red, which holds the queue only to its tests", None),
    Switch("skip-arg", "a --skip given to a test harness",
           (r"--skip[ =]", ("scripts", ".github", ".githooks"), False)),
    Switch("handoff", "a test a leg of nondefault_test_legs.toml hands to another leg", None),
    Switch("decline", "a lane or leg that may decline and pass (_runci_skip)",
           (r"^[^#]*\b_runci_skip\b", ("scripts",), False)),
    Switch("masked-exit", "a test or lane command whose exit is masked with || true",
           (r"(cargo (test|nextest)|run-ci\.sh|ctest|pytest)[^#]*\|\|[[:space:]]*true",
            ("scripts", ".github", ".githooks"), False)),
    Switch("env-skip", "an environment switch that skips or allows",
           (r"\bWZ_[A-Z0-9_]*(SKIP|ALLOW|NO_VERIFY|IGNORE)[A-Z0-9_]*", ("scripts", ".github", ".githooks"), False)),
    Switch("uncounted-test", "a cargo test a script or a workflow runs whose exit is its verdict, not through "
           "_runci_guarded_test (no listing holds it to run what it selects; test_sets.unjudged_runs)", None),
)

#: The texts whose runs of `cargo test` the inventory reads, as `test_sets.py --check` reads them.
_TEST_RUN_DIRS = ("scripts", ".github", ".githooks")


def _grep(root: Path, rev: str, pattern: str, paths: tuple[str, ...], icase: bool) -> list[str]:
    argv = ["git", "-C", str(root), "grep", "-n", "-E", *(["-i"] if icase else []), "-e", pattern, rev, "--", *paths]
    done = subprocess.run(argv, capture_output=True, text=True)
    if done.returncode not in (0, 1):
        raise ValueError(f"git grep {pattern!r}: {done.stderr.strip()}")
    return [line[len(rev) + 1:] if line.startswith(rev + ":") else line for line in done.stdout.splitlines()]


def _json_list(text: str | None, key: str) -> list:
    try:
        got = json.loads(text) if text else {}
    except ValueError:
        return ["does not read as JSON"]
    return list(got.get(key) or []) if isinstance(got, dict) else []


#: `git grep -n -E` of the tree at the revision asked: (an extended regex, pathspecs, whether case is
#: ignored) -> `path:line:text` sites.
Grep = Callable[[str, tuple[str, ...], bool], list[str]]


def tree_grep(root: Path, rev: str) -> Grep:
    """`git grep` of `rev`'s tree in the clone at `root` (`_grep`)."""
    return lambda pattern, paths, icase: _grep(root, rev, pattern, paths, icase)


def texts_grep(texts: dict[str, str]) -> Grep:
    """`git grep -n -E` read over `texts` (path -> text) in place of a tree: a pathspec with a glob
    character matches as a glob whose `*` crosses `/`, as git's does by default, any other names
    the path or a directory above it, and `:(exclude)` takes what it matches out; `[[:space:]]` is
    the one POSIX class a pattern of SWITCHES spells."""
    import fnmatch

    def hit(path: str, spec: str) -> bool:
        if any(c in spec for c in "*?["):
            return fnmatch.fnmatchcase(path, spec)
        return path == spec or path.startswith(spec.rstrip("/") + "/")

    def grep(pattern: str, paths: tuple[str, ...], icase: bool) -> list[str]:
        rx = re.compile(pattern.replace("[[:space:]]", r"\s"), re.IGNORECASE if icase else 0)
        kept = [p for p in paths if not p.startswith(":(exclude)")]
        dropped = [p[len(":(exclude)"):] for p in paths if p.startswith(":(exclude)")]
        return [f"{path}:{n}:{line}" for path in sorted(texts)
                if any(hit(path, s) for s in kept) and not any(hit(path, s) for s in dropped)
                for n, line in enumerate(texts[path].splitlines(), 1) if rx.search(line)]

    return grep


def switches(rev: str, show: Callable[[str, str], str | None], grep: Grep) -> dict[str, list[str]]:
    """Each kind of SWITCHES with its sites (`path:line:text`, or an entry), the tree of `rev` read
    through `show` and searched through `grep`."""
    import test_sets

    out: dict[str, list[str]] = {}
    for s in SWITCHES:
        if s.grep is not None:
            pattern, paths, icase = s.grep
            sites = grep(pattern, paths, icase)
            if s.kind == "decline":
                sites = [x for x in sites if not re.search(r"_runci_skip\s*\(\)", x)]
            out[s.kind] = sites
        elif s.kind == "uncounted-test":
            shells = tuple(test_sets._glob(p) for p in test_sets.SHELL_FILES)
            texts = sorted({site.split(":", 1)[0] for site in grep(r"cargo", _TEST_RUN_DIRS, False)})
            out[s.kind] = [f"{path}:{n}:{command}" for path in texts if any(rx.match(path) for rx in shells)
                           for n, command in test_sets.unjudged_runs(show(rev, path) or "")]
        elif s.kind == "ack-row":
            text = show(rev, "docs/hosted-red-acks.md") or ""
            out[s.kind] = [line for line in text.splitlines()
                           if line.startswith("|") and not re.match(r"^\|[\s:|-]+\|?\s*$", line)][1:]
        elif s.kind == "quarantine":
            out[s.kind] = [json.dumps(e, sort_keys=True)
                           for e in _json_list(show(rev, "deploy/quarantine.json"), "entries")]
        elif s.kind == "soft":
            out[s.kind] = [f"{e.get('workflow')} [{e.get('job')}] {e.get('kind')}: {e.get('step') or ''}"
                           for e in _json_list(show(rev, "deploy/soft_jobs.json"), "sites") if isinstance(e, dict)]
        elif s.kind == "red-row":
            out[s.kind] = [f"{e.get('lane')} since {e.get('since')}"
                           for e in _json_list(show(rev, "deploy/red-lanes.json"), "rows") if isinstance(e, dict)]
        elif s.kind == "handoff":
            import row_table

            text = show(rev, LEGS_TOML)
            out[s.kind] = [f"{leg.name}: {leg.handoff}"
                           for leg in (row_table.legs(row_table.parse(text)) if text else []) if leg.handoff.strip()]
    return out


# -- reading the clone and GitHub -------------------------------------------------------------------


def git(root: Path, *args: str) -> str:
    done = subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True)
    if done.returncode != 0:
        raise commit_verdict.Refusal(f"git {' '.join(args)}: {done.stderr.strip()}")
    return done.stdout


def workflow_files(root: Path, rev: str) -> list[str]:
    """The workflows of `rev`, the hosted ones first."""
    names = sorted(p for p in git(root, "ls-tree", "--name-only", f"{rev}:{commit_verdict.WORKFLOW_DIR}").split()
                   if p.endswith((".yml", ".yaml")))
    return [w for w in HOSTED if w in names] + [w for w in names if w not in HOSTED]


def leg_log_reader(root: Path, fetch: Callable[[str], bytes], repo: str,
                   store: Path | None = None) -> Callable[[int], str]:
    """The lines of a job's log that speak of legs, read from GitHub once and kept in `store` (the
    clone's `LEG_LOGS_STORE` when None). A kept file is named by the job and the code that picks
    its lines, so a change of that code reads the log again and never writes other lines under a
    name another reading kept."""
    import plan_store

    store = plan_store.store(LEG_LOGS_STORE, checkout=root) if store is None else store
    reader = reader_hash()[:16]
    memo: dict[int, str] = {}

    def log(job_id: int) -> str:
        if job_id not in memo:
            kept = store / reader / f"{job_id}.txt"
            try:
                memo[job_id] = plan_store.read_text(kept)
            except OSError:
                text = commit_verdict.job_log(repo, job_id, fetch)
                if text is None:
                    raise commit_verdict.Unreadable(f"job {job_id}: GitHub keeps no log of it")
                memo[job_id] = "\n".join(line for line in text.splitlines() if "nondefault-tests:" in line)
                try:
                    plan_store.write_text(kept, memo[job_id])
                except OSError:
                    pass
        return memo[job_id]

    return log


def run_store(root: Path) -> tuple[Callable[[str], "dict | None"], Callable[[str, dict], None]]:
    """The reader and the keeper of the readings of runs (`RUNS_STORE`)."""
    import plan_store

    store = plan_store.store(RUNS_STORE, checkout=root)

    def kept(key: str) -> dict | None:
        try:
            got = json.loads(plan_store.read_text(store / f"{key}.json"))
        except (OSError, ValueError):
            return None
        return got if isinstance(got, dict) and {"units", "legs"} <= set(got) else None

    def keep(key: str, record: dict) -> None:
        try:
            plan_store.write_text(store / f"{key}.json", json.dumps(record, sort_keys=True))
        except OSError:
            pass

    return kept, keep


def dll_lanes_at(root: Path, commit: str) -> list[str]:
    import dll_lanes

    return list(dll_lanes.derivation(root, commit).get("lanes") or [])


def main_commits(root: Path, rev: str) -> Callable[[str], bool]:
    held = set(git(root, "rev-list", rev).split())
    return lambda sha: sha in held


def disk_show(root: Path) -> Callable[[str, str], str | None]:
    """A reader of the checkout's files, whatever commit is named: what a lane reads."""
    def show(_rev: str, path: str) -> str | None:
        target = root / path
        return target.read_text(encoding="utf-8") if target.is_file() else None
    return show


def check(root: Path) -> int:
    show = disk_show(root)
    names = sorted(p.name for p in (root / commit_verdict.WORKFLOW_DIR).glob("*.y*ml"))
    workflows = [w for w in HOSTED if w in names] + [w for w in names if w not in HOSTED]
    docs = {wf: commit_verdict.workflow_doc(show("", f"{commit_verdict.WORKFLOW_DIR}/{wf}")) for wf in workflows}
    d = declared(show, "", workflows, None)
    found = check_declared(d, docs)
    started = time.monotonic()
    found += job_reads(root, d)
    read_in = time.monotonic() - started
    for line in found:
        print(line)
    print(f"verdict-ledger: {len(d.rows)} row(s) of {len(workflows)} workflow(s), lanes.toml and the legs table; "
          f"the jobs read in {read_in:.0f} s; {len(found)} finding(s)")
    return EXIT_RED if found else EXIT_PASS


def job_reads(root: Path, d: Declared) -> list[str]:
    """What keeps a row's job from being judged by what it reads at HEAD (`lane_digest.job_findings`):
    a failed row of a job the reader cannot read whole is `cannot judge` at every commit, so its
    red would be one no change of the tree ever clears or moves."""
    import lane_digest

    units = sorted({u for r in d.rows if not r.lane and r.family != "legs"
                    for u in [digest_unit(r, d)] if u and u.startswith(lane_digest.JOB_UNIT)})
    try:
        return lane_digest.job_findings(root, "HEAD", units)
    except lane_digest.DigestError as err:
        return [f"JOBREADS: the jobs could not be read at HEAD: {err}"]


def run(root: Path, rev: str, days: int, max_runs: int, repo: str, want_dll: bool, today: dt.date
        ) -> tuple[list[dict], Reading, str, Declared]:
    import plan_store

    since = (today - dt.timedelta(days=days)).isoformat()
    show = commit_verdict.git_show(root)
    fetch = commit_verdict.KeptFetch(commit_verdict.gh_fetch, plan_store.store(commit_verdict.API_STORE, checkout=root))
    workflows = workflow_files(root, rev)
    import gate_ledger  # noqa: PLC0415
    import test_sets  # noqa: PLC0415 -- the reader of the ignored tests and the records' runs of them

    sha = git(root, "rev-parse", f"{rev}^{{commit}}").strip()
    when = git(root, "show", "-s", "--format=%cI", sha).strip()
    reached = test_sets.reach_at(root, sha)
    d = declared(show, rev, workflows, (lambda: dll_lanes_at(root, rev)) if want_dll else None, reached)
    nights = show(rev, commit_verdict.NIGHTS)
    dispatched = commit_verdict.kinds_of(nights) if nights else {}
    on_main = main_commits(root, rev)
    rev_docs = {wf: commit_verdict.workflow_doc(show(rev, f"{commit_verdict.WORKFLOW_DIR}/{wf}")) for wf in workflows}
    kept, keep = run_store(root)
    src = Source(fetch, repo, show, leg_log_reader(root, fetch, repo), kept, keep)
    reading = read_runs(src, d, workflows, since, on_main, dispatched, max_runs, rev_docs)
    observed = {k: list(v) for k, v in reading.obs.items()}
    for rid, got in read_receipts(store_records(root), on_main, since, d.legs).items():
        observed.setdefault(rid, []).extend(got)
    for rid, got in [*record_obs(d, gate_ledger.unrecorded_at(root, sha), sha, when).items(),
                     *reach_obs(reached, sha, when).items()]:
        observed.setdefault(rid, []).extend(got)
    return ledger(d, observed, since, reading.capped, red_owners(show(rev, RED_LANES))), reading, since, d


# -- selftest --------------------------------------------------------------------------------------


def selftest() -> int:

    import row_table

    failures: list[str] = []

    def check(name: str, ok: bool, got: object = None) -> None:
        if not ok:
            failures.append(f"{name}: {got!r}")

    # A run's verdict of a row: a fail wins, a pass needs every instance, anything else is none.
    check("one shard failed, one cancelled: fail", run_verdict(["failure", "cancelled"])[0] == FAIL)
    check("every shard passed or reused: pass", run_verdict(["success", "reused"])[0] == PASS)
    check("a pass beside a cancel: none", run_verdict(["success", "cancelled"]) == (None, "cancelled"))
    check("a timeout is no verdict", run_verdict(["timed_out"]) == (None, "timed_out"))
    check("nothing observed: none", run_verdict([]) == (None, "not run"))

    def o(when: str, v: str | None, said: str = "x") -> Obs:
        return Obs(when, "c" * 40, v, said, "s")

    got = fold([o("2026-12-06", PASS), o("2026-12-08", None, "cancelled"), o("2026-12-09", None, "timed_out")])
    check("a pass then two runs that judged nothing: pass, stale by two",
          got["state"] == PASS and got["after"] == 2 and got["newest_unjudged"] == "timed_out (s)", got)
    got = fold([o("2026-12-06", None, "cancelled")])
    check("only a cancel: unknown", got["state"] == UNKNOWN and got["after"] == 1, got)
    got = fold([o("2026-12-06", PASS), o("2026-12-07", FAIL)])
    check("the newest verdict wins", got["state"] == FAIL and got["date"] == "2026-12-07", got)
    check("no observation: unknown", fold([])["state"] == UNKNOWN)

    # The legs of a table and what a log says of them.
    table = "\n".join([
        "# legs", "",
        '"a:*:00000001" = "a|lane||"', '"a:*:00000001 f1" = ""',
        '"a:*:00000002" = "a|lane||"', '"a:*:00000002 f2" = ""',
        '"b:t:::00000003" = "b|hook|t::|x::y"', '"b:t:::00000003 @env:WZ_P=1" = ""', '"b:t:::00000003 g" = ""',
        ""])
    legs = legs_of(table)
    check("three legs", legs.names == ["a:*:00000001", "a:*:00000002", "b:t:::00000003"], legs.names)
    check("a label as the gate writes it", "WZ_P=1 b --features <2> t::" in legs.by_label, sorted(legs.by_label))
    check("two legs share a label",
          legs.by_label.get("a --features <1> <whole crate>") == ["a:*:00000001", "a:*:00000002"])
    log = "\n".join([
        "2026-12-08T01:00:00.0000000Z   nondefault-tests: a --features <1> <whole crate> -> 4 test(s) "
        "[a:*:00000001, 7s]",
        "2026-12-08T01:00:01.0000000Z nondefault-tests: FAIL -- WZ_P=1 b --features <2> t:: (exit 101)",
        "nondefault-tests: FAIL -- a --features <1> <whole crate>",
        "nondefault-tests: FAIL -- nondefault_legs.py could not plan legs shard 3",
    ])
    said = legs_said(log, legs)
    check("a pass line names its leg", said.get("a:*:00000001") == PASS, said)
    check("a FAIL line whose label one leg has", said.get("b:t:::00000003") == FAIL, said)
    check("a FAIL line of a shared label judges no one leg",
          said.get("a:*:00000002", "").startswith("a FAIL line"), said)
    said = legs_said("nondefault-tests: FAIL -- a --features <1> <whole crate> [a:*:00000002] (exit 1)", legs)
    check("a FAIL line that names its leg", said == {"a:*:00000002": FAIL}, said)
    said = legs_said("nondefault-tests: FAIL -- a --features <1> <whole crate> [a:*:00000001] was not run: the build "
                     "phase stopped before its key", legs)
    check("a FAIL line that names its leg before its reason", said == {"a:*:00000001": FAIL}, said)
    said = legs_said("\n".join([
        "  nondefault-tests: planned a --features <1> <whole crate> [a:*:00000001]",
        "  nondefault-tests: planned a --features <1> <whole crate> [a:*:00000002]",
        "  nondefault-tests: a --features <1> <whole crate> -> 2 test(s) [a:*:00000002, 4s]",
    ]), legs)
    check("a leg planned and never judged is said planned, one judged is its verdict",
          said == {"a:*:00000001": PLANNED_WORD, "a:*:00000002": PASS}, said)

    # Receipts: a whole lane's, a part's (its leg's; its lane's only when failed), off main, unmeasured.
    part = row_table.leg_part("b:t:::00000003")
    main = {"m" * 40}
    recs = [
        {"lane_id": "C1", "commit": "m" * 40, "ended": "2026-12-10T00:00:00Z", "verdict": "pass"},
        {"lane_id": "C2", "commit": "z" * 40, "ended": "2026-12-10T00:00:00Z", "verdict": "fail"},
        {"lane_id": "C3", "commit": "m" * 40, "ended": "2026-12-10T00:00:00Z", "verdict": "unmeasured"},
        {"lane_id": f"{LEG_LANE}:{part}", "commit": "m" * 40, "ended": "2026-12-10T00:00:00Z", "verdict": "pass"},
        {"lane_id": f"{LEG_LANE}:{part}", "commit": "m" * 40, "ended": "2026-12-11T00:00:00Z", "verdict": "fail"},
        {"lane_id": "C1", "commit": "m" * 40, "ended": "2026-11-01T00:00:00Z", "verdict": "fail"},
    ]
    got = read_receipts(recs, lambda c: c in main, "2026-12-01", legs)
    check("a whole lane's receipt in the window", [x.verdict for x in got.get("lane:C1", [])] == [PASS],
          got.get("lane:C1"))
    check("a receipt off main says nothing", "lane:C2" not in got, sorted(got))
    check("an unmeasured receipt is no verdict", [x.verdict for x in got.get("lane:C3", [])] == [None])
    check("a part's receipts are its leg's", [x.verdict for x in got.get("leg:b:t:::00000003", [])] == [PASS, FAIL])
    check("a part's fail is its lane's, its pass is not",
          [x.verdict for x in got.get(f"lane:{LEG_LANE}", [])] == [FAIL])

    # Red if a receipt of a build of several legs is the first one's alone, or its fail is said of each.
    beside = legs_of(table + "\n".join(['"b:u:::00000004" = "b|hook|u::|"', '"b:u:::00000004 @env:WZ_P=1" = ""', '"b:u:::00000004 g" = ""', ""]))
    both = read_receipts(recs, lambda c: c in main, "2026-12-01", beside)
    check("a receipt of a build is each of its legs', and its fail judges none of several",
          [[x.verdict for x in both.get(f"leg:{name}", [])] for name in ("b:t:::00000003", "b:u:::00000004")] == [[PASS, None]] * 2
          and [x.verdict for x in both.get(f"lane:{LEG_LANE}", [])] == [FAIL], both)

    # The rows a workflow declares, and the runs read for them.
    wf_text = "\n".join([
        "on: {push: {branches: [main]}}",
        "jobs:",
        "  plan: {runs-on: ubuntu-22.04, steps: [{run: echo}]}",
        "  ci:",
        "    name: ci",
        "    runs-on: ubuntu-22.04",
        "    steps:",
        "      - {name: Layer C1, run: bash scripts/run-ci.sh --layer C1}",
        "  legs:",
        "    name: legs (shard ${{ matrix.shard }}/2)",
        "    runs-on: ubuntu-22.04",
        "    strategy: {matrix: {shard: [0, 1]}}",
        "    steps:",
        f"      - {{name: Layer {LEG_LANE}, run: bash scripts/run-ci.sh --layer {LEG_LANE}}}",
        "  other: {name: other, runs-on: ubuntu-22.04, steps: [{run: echo}]}",
    ])
    files = {".github/workflows/ci.yml": wf_text, LEGS_TOML: table}

    #: the legs table each run's head checked out, where it is not today's
    tables_at: dict[str, str] = {}

    def show(rev: str, path: str) -> str | None:
        if path == LEGS_TOML and rev in tables_at:
            return tables_at[rev]
        return files.get(path)

    d = declared(show, "rev", ["ci.yml"], None)
    ids = [r.id for r in d.rows]
    check("each unit and each leg is a row",
          ids == ["ci.yml:ci/C1", f"ci.yml:legs/{LEG_LANE}/0", f"ci.yml:legs/{LEG_LANE}/1", "ci.yml:other",
                  "leg:a:*:00000001", "leg:a:*:00000002", "leg:b:t:::00000003"], ids)
    check("a push run owes the push units", all(r.kinds == ("push",) for r in d.rows if r.family == "ci.yml"),
          [r.kinds for r in d.rows])
    check("--no-dll is said", d.dll_note.startswith("not asked"), d.dll_note)

    def refuse() -> list[str]:
        raise ValueError("no tree")

    d2 = declared(show, "rev", ["ci.yml"], refuse)
    check("a derivation that fails is said, never an empty family", d2.dll_note == "not derived: no tree",
          d2.dll_note)

    # Red when a layer with a guarded leg is not a row, a layer with none is, a leg no record row
    # holds reads as a verdict or as fresh, or a record row is asked for a window.
    files_r = {**files, RUNCI: ("layer_b() {\n    _runci_guarded_test 'B one' cargo test -p x\n}\n"
                                "layer_c() {\n    echo c\n}\n"
                                "run_layer B layer_b || overall=1\nrun_layer C layer_c || overall=1\n")}
    dr = declared(lambda _rev, path: files_r.get(path), "rev", ["ci.yml"], None)
    check("a layer with a guarded leg is a record row, and only it",
          [r.id for r in dr.rows if r.family == "records"] == ["record:B"], [r.id for r in dr.rows])
    noon = dt.datetime(2026, 12, 11, 12, tzinfo=dt.timezone.utc)
    unrecorded = {r["id"]: r for r in ledger(dr, record_obs(dr, {"B": ["B one"]}, "m9", "2026-12-11T00:00:00Z"),
                                             "2026-12-01", {})}["record:B"]
    recorded = {r["id"]: r for r in ledger(dr, record_obs(dr, {}, "m9", "2026-12-11T00:00:00Z"),
                                           "2026-12-01", {})}["record:B"]
    check("a leg no record row holds is no verdict, and stale with its name",
          unrecorded["state"] == UNKNOWN and unrecorded["cause"] == "unrecorded"
          and "B one" in stale(unrecorded, noon, set()), unrecorded)
    check("a record that holds every leg is a pass, fresh at any age",
          recorded["state"] == PASS and stale(recorded, noon + dt.timedelta(days=30), set()) == "", recorded)
    check("a record row is asked for no window",
          not any(f.startswith("WINDOW record:") for f in check_declared(dr, {"ci.yml": {}})))

    # Red when an ignored test is not a row, one no record runs reads as a verdict or as fresh, or
    # a reach row is asked for a window.
    reached = {"p/crates/p/src/lib.rs:tests::run": None, "p/crates/p/src/lib.rs:tests::left": "no record holds it"}
    dg = declared(lambda _rev, path: files_r.get(path), "rev", ["ci.yml"], None, reached)
    check("each ignored test is a reach row",
          sorted(r.id for r in dg.rows if r.family == "reach")
          == ["reach:p/crates/p/src/lib.rs:tests::left", "reach:p/crates/p/src/lib.rs:tests::run"], dg.rows)
    by_id = {r["id"]: r for r in ledger(dg, reach_obs(reached, "m9", "2026-12-11T00:00:00Z"), "2026-12-01", {})}
    left, run_ = by_id["reach:p/crates/p/src/lib.rs:tests::left"], by_id["reach:p/crates/p/src/lib.rs:tests::run"]
    check("an ignored test no record runs is no verdict, and stale with why",
          left["state"] == UNKNOWN and left["cause"] == "unreached"
          and stale(left, noon, set()).startswith("no record holds it"), left)
    check("an ignored test a record runs is a pass, fresh at any age",
          run_["state"] == PASS and stale(run_, noon + dt.timedelta(days=30), set()) == "", run_)
    check("a reach row is asked for no window",
          not any(f.startswith("WINDOW reach:") for f in check_declared(dg, {"ci.yml": {}})))

    def job(jid: int, name: str, concl: str, steps: list[tuple[str, str]]) -> dict:
        return {"id": jid, "name": name, "status": "completed", "conclusion": concl,
                "completed_at": "2026-12-10T00:00:00Z",
                "steps": [{"name": n, "status": "completed", "conclusion": c} for n, c in steps]}

    runs = {
        # newest: the lane step failed, and both shards were cancelled, shard 0 after one leg passed
        301: ("2026-12-11T00:00:00Z", "m1", [
            job(1, "ci", "failure", [("Layer C1", "failure")]),
            job(2, "legs (shard 0/2)", "cancelled", [(f"Layer {LEG_LANE}", "cancelled")]),
            job(3, "legs (shard 1/2)", "cancelled", [(f"Layer {LEG_LANE}", "cancelled")]),
            job(4, "other", "success", [])]),
        # off main: never read
        302: ("2026-12-10T12:00:00Z", "off", [job(9, "ci", "success", [("Layer C1", "success")])]),
        # older: everything passed but one leg
        303: ("2026-12-10T00:00:00Z", "m2", [
            job(5, "ci", "success", [("Layer C1", "success")]),
            job(6, "legs (shard 0/2)", "success", [(f"Layer {LEG_LANE}", "success")]),
            job(7, "legs (shard 1/2)", "success", [(f"Layer {LEG_LANE}", "success")]),
            job(8, "other", "success", [])]),
        # oldest: no row still lacks a verdict by then, so it is not read
        304: ("2026-12-09T00:00:00Z", "m3", [job(10, "ci", "failure", [("Layer C1", "failure")])]),
    }
    logs = {2: "nondefault-tests: planned a --features <1> <whole crate> [a:*:00000001]\n"
               "nondefault-tests: planned WZ_P=1 b --features <2> t:: [b:t:::00000003]\n"
               "nondefault-tests: a --features <1> <whole crate> -> 1 test(s) [a:*:00000001, 3s]",
            6: "nondefault-tests: a --features <1> <whole crate> -> 1 test(s) [a:*:00000002, 3s]\n"
               "nondefault-tests: FAIL -- WZ_P=1 b --features <2> t::",
            7: ""}
    asked: list[str] = []

    def fetch(path: str) -> bytes:
        asked.append(path)
        if "/workflows/ci.yml/runs" in path:
            listed = [{"id": rid, "status": "completed", "event": "push", "head_sha": sha, "created_at": when,
                       "display_title": "x", "conclusion": "failure"}
                      for rid, (when, sha, _jobs) in runs.items()]
            listed.append({"id": 399, "status": "completed", "event": "pull_request", "head_sha": "m1",
                           "created_at": "2026-12-11T05:00:00Z", "display_title": "pr"})
            return json.dumps({"workflow_runs": listed}).encode()
        m = re.search(r"/runs/(\d+)/jobs", path)
        if m:
            got_jobs = runs[int(m.group(1))][2]
            return json.dumps({"total_count": len(got_jobs), "jobs": got_jobs}).encode()
        if "/artifacts" in path:
            return json.dumps({"artifacts": []}).encode()
        raise AssertionError(f"asked {path}")

    src = Source(fetch, "o/r", show, lambda jid: logs.get(jid, ""))

    def on_main(sha: str) -> bool:
        return sha in ("m1", "m2", "m3")

    docs = {"ci.yml": commit_verdict.workflow_doc(wf_text)}
    reading = read_runs(src, d, ["ci.yml"], "2026-12-01", on_main, {}, 50, docs)
    rows = {r["id"]: r for r in ledger(d, reading.obs, "2026-12-01", reading.capped)}
    check("the newest verdict of a lane step is its fail",
          rows["ci.yml:ci/C1"]["state"] == FAIL and rows["ci.yml:ci/C1"]["sha"] == "m1", rows["ci.yml:ci/C1"])
    check("a cancelled shard keeps its older pass, stale",
          rows[f"ci.yml:legs/{LEG_LANE}/0"]["state"] == PASS and rows[f"ci.yml:legs/{LEG_LANE}/0"]["after"] == 1,
          rows[f"ci.yml:legs/{LEG_LANE}/0"])
    check("a leg a cancelled shard ran is judged there", rows["leg:a:*:00000001"].get("sha") == "m1",
          rows["leg:a:*:00000001"])
    check("a leg a passing shard ran passes there",
          rows["leg:a:*:00000002"]["state"] == PASS and rows["leg:a:*:00000002"]["sha"] == "m2",
          rows["leg:a:*:00000002"])
    check("a leg failed by its label alone", rows["leg:b:t:::00000003"]["state"] == FAIL, rows["leg:b:t:::00000003"])
    # The run of m2 checked out a table where that label was another leg's, since taken out: its
    # FAIL line is that leg's, and today's leg of the label has no verdict of that run.
    tables_at["m2"] = table.replace('"b:t:::00000003 g" = ""', '"b:t:::00000003 h" = ""').replace(
        "b:t:::00000003", "b:t:::0000000f")
    asked_before = list(asked)
    then = {r["id"]: r for r in ledger(d, read_runs(src, d, ["ci.yml"], "2026-12-01", on_main, {}, 50, docs).obs,
                                       "2026-12-01", {})}
    del tables_at["m2"]
    asked[:] = asked_before
    check("a FAIL line's label is read by the table its run checked out, not today's",
          then["leg:b:t:::00000003"]["state"] != FAIL and then["leg:a:*:00000002"]["state"] == PASS,
          then["leg:b:t:::00000003"])
    check("a leg its cancelled shard planned and never ran is said so, after its last verdict",
          rows["leg:b:t:::00000003"]["after"] == 1 and rows["leg:b:t:::00000003"]["newest_unjudged"].startswith(
              "planned in legs (shard 0/2), not run: its job ended cancelled"), rows["leg:b:t:::00000003"])
    check("a run off main or of a pull request is not read",
          not any("/runs/302/" in p or "/runs/399/" in p for p in asked), asked)
    check("a run nothing still waits on is not read", not any("/runs/304/" in p for p in asked), asked)
    check("two runs read", reading.read == 2, reading.read)

    # Each owner is the crate or lane a row goes to; a red row's own owner comes first.
    check("a leg goes to its crate", rows["leg:b:t:::00000003"]["owner"] == f"crate b, lane {LEG_LANE}",
          rows["leg:b:t:::00000003"]["owner"])
    check("a unit goes to its lane, a job unit to its job",
          rows["ci.yml:ci/C1"]["owner"] == "lane C1" and rows["ci.yml:other"]["owner"] == "job ci.yml:other",
          (rows["ci.yml:ci/C1"]["owner"], rows["ci.yml:other"]["owner"]))
    owned = {r["id"]: r for r in ledger(d._replace(packages={"C1": ("crates:wz-a",)}), reading.obs, "2026-12-01",
                                        reading.capped, red_owners(json.dumps({"rows": [
                                            {"lane": f"{LEG_LANE} :: b|t|x", "owner": "session 9"}]})))}
    check("a lane names the crates it declares, a red row its owner",
          owned["ci.yml:ci/C1"]["owner"] == "lane C1, crates wz-a"
          and owned["leg:a:*:00000001"]["owner"] == "session 9", (owned["ci.yml:ci/C1"]["owner"],
                                                                 owned["leg:a:*:00000001"]["owner"]))

    # A run read once is kept by its key and not asked of GitHub again; a re-run is another key.
    kept: dict[str, dict] = {}
    keeping = src._replace(kept_run=kept.get, keep_run=kept.__setitem__)
    first = read_runs(keeping, d, ["ci.yml"], "2026-12-01", on_main, {}, 50, docs)
    asked.clear()
    again = read_runs(keeping, d, ["ci.yml"], "2026-12-01", on_main, {}, 50, docs)
    check("a kept run is read from its record alone", not any("/jobs" in p or "/artifacts" in p for p in asked)
          and len(kept) == 2, (asked, sorted(kept)))
    check("and reads as it did", ledger(d, again.obs, "2026-12-01", {}) == ledger(d, first.obs, "2026-12-01", {}))
    check("a re-run is another key", run_key({"id": 1, "run_attempt": 1, "updated_at": "a"})
          != run_key({"id": 1, "run_attempt": 2, "updated_at": "b"}))

    capped = read_runs(src, d, ["ci.yml"], "2026-12-01", on_main, {}, 1, docs)
    rows = {r["id"]: r for r in ledger(d, capped.obs, "2026-12-01", capped.capped)}
    check("--max-runs stops the reading and says so", "ci.yml" in capped.capped, capped.capped)
    check("a row the bound left without a verdict says why",
          rows["leg:a:*:00000002"]["state"] == UNKNOWN and "--max-runs" in rows["leg:a:*:00000002"]["why"],
          rows["leg:a:*:00000002"])
    c = counts(list(rows.values()))
    check("the counts by family, the unknown by cause", c.get("legs") == {PASS: 1, FAIL: 0, UNKNOWN: 2, "stale": 0,
                                                                          "unknown:capped": 1,
                                                                          "unknown:judged-nothing": 1}, c)
    elsewhere = {r["id"]: r for r in ledger(d, capped.obs, "2026-12-01", {"night-dispatch.yml": "2026-12-09"})}
    check("a cap on a workflow that runs no unit of a lane leaves its legs unobserved, not capped",
          elsewhere["leg:a:*:00000002"]["cause"] == "unobserved", elsewhere["leg:a:*:00000002"])
    check("--max-runs 0 reads every run", not read_runs(src, d, ["ci.yml"], "2026-12-01", on_main, {}, 0,
                                                        docs).capped)

    # A failed row is told whether what it reads moved since its verdict, by the digest of its unit.
    failed = [r for r in ledger(d, reading.obs, "2026-12-01", {}) if r["state"] == FAIL]
    seen_units: list[tuple[str, str]] = []

    def fake_digest(at: str, unit: str) -> str:
        seen_units.append((at, unit))
        if unit.endswith("broken"):
            raise ValueError("unreadable")
        return "same" if unit.startswith(LEG_LANE) else at

    mark_moved(failed, d, "t" * 40, fake_digest)
    by = {r["id"]: r.get("moved") for r in failed}
    check("a leg whose part's digest is the same is unmoved, a lane whose digest differs moved",
          by.get("leg:b:t:::00000003") == "unmoved" and by.get("ci.yml:ci/C1") == "moved", by)
    check("a leg's digest is its part's", (("t" * 40), f"{LEG_LANE}:{row_table.leg_part('b:t:::00000003')}")
          in seen_units, seen_units)
    job_row = [{"id": "ci.yml:other", "state": FAIL, "sha": "m1"}]
    mark_moved(job_row, d, "t" * 40, fake_digest)
    check("a job with no lane step is judged by the digest of its job",
          job_row[0].get("moved") == "moved" and ("t" * 40, "job:ci.yml:other") in seen_units, (job_row, seen_units))

    # An old commit today's reader cannot read is judged by the paths the unit reads at the tip.
    def old_unread(at: str, unit: str) -> str:
        if at != "t" * 40:
            raise KeyError("WZ_GONE_REQUIRE")
        return "d"

    for touched, want in ((set(), "unmoved"), ({"scripts/run-ci.sh"}, "moved")):
        again = [dict(r) for r in failed]
        mark_moved(again, d, "t" * 40, old_unread, lambda _at, _unit: {"scripts/run-ci.sh", "crates/a/src/lib.rs"},
                   lambda _a, _b, touched=touched: touched)
        check(f"an unreadable old tree is {want} by the paths its unit reads at the tip",
              {r["id"]: r["moved"].split(":")[0] for r in again}.get("ci.yml:ci/C1") == want, again)
    whole = [dict(r) for r in failed]
    mark_moved(whole, d, "t" * 40, old_unread, lambda _at, _unit: None, lambda _a, _b: set())
    check("a unit that reads the whole tree is not judged by paths",
          {r["id"]: r["moved"] for r in whole}["ci.yml:ci/C1"].startswith("cannot judge"), whole)
    bare = [dict(r) for r in failed]
    mark_moved(bare, d, "t" * 40, old_unread)
    check("nor is one with no reader of paths, and never unmoved",
          {r["id"]: r["moved"] for r in bare}["ci.yml:ci/C1"].startswith("cannot judge"), bare)
    check("the counts say which failed rows moved",
          counts(failed).get("legs", {}).get("fail:unmoved") == 1, counts(failed))

    # Freshness: a row with no window, no verdict, a newer run that judged nothing, an old verdict,
    # or a red no row of red-lanes.json holds, is stale; the rest is fresh.
    now = dt.datetime(2026, 12, 12, 12, tzinfo=dt.timezone.utc)

    def row(state: str, at: str = "2026-12-12T10:00:00Z", window: int | None = 24, after: int = 0,
            unit: str = "C1") -> dict:
        return {"id": "r", "family": "lanes", "window": window, "unit": unit, "state": state, "after": after,
                "newest_unjudged": "cancelled (x)" if after else "", "sha": "m" * 40, "date": at[:10], "at": at,
                "source": "s", "why": "no run", "owner": "lane C1"}

    check("a recent pass is fresh", stale(row(PASS), now, set()) == "")
    check("a pass with no window is stale", "no window" in stale(row(PASS, window=None), now, set()))
    check("no verdict is stale", stale(row(UNKNOWN), now, set()) == "no run")
    check("a pass a later run did not judge is stale", "judged nothing" in stale(row(PASS, after=1), now, set()))
    check("a pass past its window is stale", "past its window" in stale(row(PASS, at="2026-12-11T06:00:00Z"), now,
                                                                         set()))
    check("a red a row holds is no hidden red", stale(row(FAIL), now, {"C1"}) == "")
    check("a red no row holds is stale", "holds no row" in stale(row(FAIL), now, set()))
    check("the units red-lanes.json holds", held_reds(json.dumps({"rows": [
        {"lane": "C1cs:shard-0-of-2"}, {"lane": "C1bnl :: p|t|x"}, {"lane": "job:pico-dll"}]}))
        == {"C1cs:shard-0-of-2", "C1cs", "C1bnl", "job:pico-dll"})
    lines, n = fresh_report([{**row(PASS), "id": "a"}, {**row(UNKNOWN), "id": "b"}, {**row(FAIL), "id": "c"}],
                            now, {"C1"})
    check("the stale rows are counted, each with its owner, and a held red named",
          n == 1 and lines[1].startswith("STALE    b  [lane C1]")
          and lines[2].startswith("HELD RED c"), lines)

    # The declaration: where a workflow runs, and every row and workflow with a window.
    check("a workflow a tag starts is not judged on main",
          not runs_on_main("release.yml", {"on": {"push": {"tags": ["v*"]}, "workflow_dispatch": {}}}))
    check("a scheduled workflow is", runs_on_main("x.yml", {"on": {"schedule": [{"cron": "1 1 * * *"}]}}))
    check("a workflow another run's end starts is", runs_on_main("x.yml", {"on": {"workflow_run": {}}}))
    check("a push to main is", runs_on_main("x.yml", {"on": {"push": {"branches": ["main"]}}}))
    check("a workflow only a dispatch starts is not", not runs_on_main("x.yml", {"on": {"workflow_dispatch": {}}}))
    check("a hosted workflow is, by nights.json", runs_on_main("nightly.yml", {"on": {"workflow_dispatch": {}}}))
    found = check_declared(d, {"ci.yml": {}, "new.yml": {"on": {"schedule": [{"cron": "1 1 * * *"}]}}})
    check("a leg row with no window, a new workflow on main and every table entry of no workflow are found",
          any(f.startswith("WINDOW leg:a:*:00000001") for f in found)
          and "WINDOW new.yml: it runs on main and WORKFLOW_WINDOW_H names no window for it" in found
          and any(f.startswith("WINDOW fuzz.yml: WORKFLOW_WINDOW_H names it") for f in found)
          and any(f.startswith("LEGS ") for f in found), found)
    check("a unit owed by the push has the push window",
          all(r.window == WINDOW_H["push"] for r in d.rows if r.family == "ci.yml"), [r.window for r in d.rows])

    # The switches, read from a tree of fixtures through the seams a run reads the clone by.
    fixture = {
        "crates/a/src/lib.rs": "#[test]\n#[ignore]\nfn t() {}\n#[cfg_attr(miri, ignore)]\nfn u() {}\n",
        "vendor/x/lib.rs": "#[ignore]\n",
        ".github/workflows/ci.yml": "jobs:\n  a:\n    continue-on-error: true\n    steps:\n"
                                    "      - run: cargo test -p w\n",
        "scripts/run-ci.sh": "_runci_skip() { :; }\n_runci_skip legs x\ncargo test -p a || true\n"
                             "_runci_guarded_test l cargo test -p b\n# cargo test -p c\n"
                             "cargo test -p d -- --skip slow\n_runci_guarded_test m \\\n    cargo test -p e\n",
        "scripts/lib/x.py": "os.environ.get('WZ_ACK_RED')\nos.environ.get('WZ_SKIP_LINT')\n",
        "deploy/quarantine.json": json.dumps({"entries": [{"lane": "C9"}]}),
        "deploy/soft_jobs.json": json.dumps({"sites": [{"workflow": "w", "job": "j", "kind": "continue-on-error"}]}),
        "deploy/red-lanes.json": json.dumps({"rows": [{"lane": "C7", "since": "2026-12-01"}]}),
        "docs/hosted-red-acks.md": "| run | why |\n|---|---|\n| 1 | a |\n",
        LEGS_TOML: table,
    }
    found = switches("HEAD", lambda rev, path: fixture.get(path), texts_grep(fixture))
    n = {k: len(v) for k, v in found.items()}
    want = {"ignored-test": 2, "may-fail": 1, "allow-fail": 0, "ack": 1, "ack-row": 1, "quarantine": 1, "soft": 1,
            "red-row": 1, "skip-arg": 1, "handoff": 1, "decline": 1, "masked-exit": 1, "env-skip": 1,
            "uncounted-test": 3}
    check("each kind of switch is found where the fixture put it, and nowhere else", n == want, n)
    check("a run judged by its listing on the line before it is no uncounted test, one a workflow runs is",
          sorted(found["uncounted-test"]) == [".github/workflows/ci.yml:5:cargo test -p w",
                                              "scripts/run-ci.sh:3:cargo test -p a",
                                              "scripts/run-ci.sh:6:cargo test -p d -- --skip slow"],
          found["uncounted-test"])

    # Red if a job's kept lines are named by the job alone: a change of the code that picks them
    # would write other lines under a name an earlier reading kept.
    import tempfile

    with tempfile.TemporaryDirectory(prefix="wz-verdict-ledger-legs-") as kept_dir:
        asked: list[str] = []

        def logs(path: str) -> bytes:
            asked.append(path)
            return b"noise\nnondefault-tests: leg a pass\nmore noise\n"

        first = leg_log_reader(Path(kept_dir), logs, "o/r", Path(kept_dir))(7)
        again = leg_log_reader(Path(kept_dir), logs, "o/r", Path(kept_dir))(7)
        files = sorted(str(p.relative_to(kept_dir)) for p in Path(kept_dir).rglob("*") if p.is_file())
        check("a job's lines of the legs are read once and kept under the job and the code that picks them",
              first == again == "nondefault-tests: leg a pass" and asked == ["repos/o/r/actions/jobs/7/logs"]
              and files == [f"{reader_hash()[:16]}/7.txt"], (first, again, asked, files))

    for f in failures:
        print(f"verdict-ledger selftest FAIL: {f}", file=sys.stderr)
    if failures:
        return 1
    print("verdict-ledger selftest: OK")
    return 0


# -- the command -----------------------------------------------------------------------------------


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="verdict_ledger.py", description=__doc__.split("\n\n")[0])
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--switches", action="store_true")
    mode.add_argument("--fresh", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--at", metavar="REV", default="origin/main")
    ap.add_argument("--days", type=int, default=DAYS)
    ap.add_argument("--max-runs", type=int, default=MAX_RUNS, help="the runs read of each workflow; 0 reads all")
    ap.add_argument("--repo", metavar="OWNER/NAME")
    ap.add_argument("--json", metavar="FILE", type=Path)
    ap.add_argument("--no-dll", action="store_true")
    ap.add_argument("--moved", action="store_true",
                    help="give each failed row whether what it reads moved since its verdict (lane digests)")
    ap.add_argument("--apply", action="store_true", help="--fresh: set the status on the commit read")
    ap.add_argument("--show", type=int, default=20, help="--switches: the sites shown of each kind")
    ap.add_argument("--root", type=Path, default=ROOT)
    try:
        args = ap.parse_args(argv)
    except SystemExit as exit_:
        return EXIT_USAGE if exit_.code else EXIT_PASS
    if args.selftest:
        return selftest()
    root = args.root.resolve()
    if args.check:
        return check(root)
    try:
        rev = commit_verdict.commit_of(root, args.at)
        if args.switches:
            found = switches(rev, commit_verdict.git_show(root), tree_grep(root, rev))
            for s in SWITCHES:
                sites = found.get(s.kind) or []
                print(f"{s.kind}: {len(sites)} -- {s.about}")
                for site in sites[:args.show]:
                    print(f"    {site[:200]}")
                if len(sites) > args.show:
                    print(f"    ... {len(sites) - args.show} more")
            if args.json:
                args.json.write_text(json.dumps({"schema": SCHEMA, "at": rev, "switches": found}, indent=1,
                                                sort_keys=True))
            return EXIT_PASS
        repo = args.repo or commit_verdict.origin_repo(root)
        rows, reading, since, d = run(root, rev, args.days, args.max_runs, repo, not args.no_dll, dt.date.today())
    except commit_verdict.Refusal as err:
        print(f"verdict-ledger: {err}", file=sys.stderr)
        return EXIT_USAGE
    except (commit_verdict.Unreadable, ValueError) as err:
        print(f"verdict-ledger: the runs could not be read: {err}", file=sys.stderr)
        return EXIT_UNREAD
    for line in reading.unread:
        print(f"verdict-ledger: unread: {line}", file=sys.stderr)
    if args.moved:
        import lane_digest

        mark_moved(rows, d, rev, lambda at, unit: lane_digest.digest(root, at, unit,
                                                                     decls_from=None if at == rev else rev),
                   lambda at, unit: unit_reads(root, at, unit), lambda a, b: changed_paths(root, a, b))
        lane_digest.keep_stores()
    if args.fresh:
        lines, n = fresh_report(rows, dt.datetime.now(dt.timezone.utc),
                                held_reds(commit_verdict.git_show(root)(rev, RED_LANES)))
        for line in lines:
            print(line)
        if args.apply:
            try:
                set_status(repo, rev, n, len(rows))
            except commit_verdict.Unreadable as err:
                print(f"verdict-ledger: {err}", file=sys.stderr)
                return EXIT_UNREAD
        if reading.unread:
            return EXIT_PARTIAL
        return EXIT_RED if n else EXIT_PASS
    for line in report(rows, reading, rev, since, d.dll_note, d.off_main):
        print(line)
    if args.json:
        args.json.write_text(json.dumps({"schema": SCHEMA, "at": rev, "since": since, "counts": counts(rows),
                                         "read": reading.read, "listed": reading.listed, "unread": reading.unread,
                                         "capped": reading.capped, "dll": d.dll_note, "rows": rows},
                                        indent=1, sort_keys=True))
    if reading.unread:
        return EXIT_PARTIAL
    red = any(r["state"] != PASS for r in rows) or (not args.no_dll and bool(d.dll_note))
    return EXIT_RED if red else EXIT_PASS


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
