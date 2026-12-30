#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a hosted run runs only what moved since a hosted run passed
it; the rest reuses that pass and says whose it is (docs/design/hosted-verdict-flow.md, 2.7).

## Units

A unit is what one verdict is kept for. A LANE STEP is a step of a job whose run holds exactly one
line `bash scripts/run-ci.sh --layer <lane>` (other lines prepare it); it is one unit per value of
its job's matrix. A JOB UNIT is a job that runs no lane step and is no bookkeeping job
(`BOOKKEEPING`): Platform's jobs, and the hosted-only jobs of ci.yml; it is one unit per value of its
job's matrix, and its verdict is its job's conclusion. A unit has no key, and always runs, when its
lane is opaque or of class S, its matrix or runner cannot be read, or the image of its runner is not
known (`Unit.unkeyed` says which).

## The key

K (`hosted_key`) is SHA-256 over: the unit's digest (a lane step: `lane_digest.digest` of the unit,
or of every part of a lane a job shards by a key of its own; a job unit: every tracked path and
gitlink of the tree but the ledger, `LEDGER`); the job's whole definition with the matrix value put
in, the workflow's env and defaults; each action the job uses, resolved to the commit its ref names
(a local action to the tree of its directory, and the actions it uses in turn); and the runner image:
its label, its series and version (the `Image` group at the top of a job's log); and the run's event and
inputs but the commit it names (`run_context`). The record keys a pass by the image its own job's log
names, and keeps the image each label's jobs last ran on; the plan keys a unit of its own runner's
label by its own image and one of another label by that kept image (`plan_images`). A label no run
has named yet is not keyed.

## The plan

`--plan --workflow <file>` runs as the first job of a run. A unit whose K the manifest holds as a pass
(and does not distrust) is reused, unless drawn for the audit (`audited`, the nights only) or
repeated: a night runs every unit with a red on record again at its held key (`suspects`). A job
runs when a unit of it is not reused; a job another job needs, or one with a static matrix, then runs
whole (its outputs and its instances are one); a job that runs makes every job it needs run; a job
with no unit (bookkeeping) runs when it needs nothing or a job it needs runs. A dynamic matrix (one
the plan writes, `matrices`) runs only its instances that are not reused. A counted matrix (one a
step of the plan job writes before the planner from the commit it judges, `check_counted`) runs
whole as a static one, and its count of instances is in each instance's key. Outputs: `jobs`,
`reuse` (the lane steps reused), `matrices`, `traced`. Any failure of the plan's code is a plan that runs every job,
and a red of the plan job: its last step (`--made`) fails when the plan it kept was not made, so a
run that reused nothing for want of a plan says so, where a slower run alone would not. The planner
reads the commit's workspaces with cargo, which loads a path dependency inside a submodule, so the
plan job checks its submodules out (`gitlinks.py`). The planner is the running workflow's own revision, and the commit it plans is `--rev` (a
dispatch's `sha`): a run judging an older commit never runs that commit's planner, which need not
know the workflow's call to it (`check_plan_job`).

## The lanes a night traces

A night's plan names, of the lane steps it runs anyway, those that run under a tracer
(`traced`), whose every read is then held to the unit's key (`traced_lane.py`). It adds no run of a
lane: at most `AUDIT_SHARE` of the steps that run, those whose key moved before those the audit drew,
because a declaration that moved is the one no night has held to a run. A unit with a red on record is
not traced: a lane that fails under the tracer runs again without one, which would pass a flake off as the
tracer's. Nor is one whose job has no room (`traced`): a run cut at the job's limit judges nothing.

## The jobs a run did not judge

The plan holds every job to its guard (`JOBS_GUARD`): a job the plan names runs, and every job
runs when the plan job did not pass. Its `!cancelled()` is a status function, so neither the plan
job's red nor that of a job whose artifacts the job reads skips it as GitHub's implicit
`success()` would; a lane step's guard (`STEP_GUARD`) reuses nothing then either. A planner that
did not plan has its outputs emptied by the plan step, so each guard runs its job and each dynamic
matrix falls back to every row, and keeps a plan of `UNMADE_SCHEMA` with the run's context. `--check`
evaluates each job's `if` as GitHub does on every run the workflow's triggers can start
(`check_runs`) and names a job whose running hangs on another job's outcome. `--unjudged` reads a
finished run for what still judged nothing: a job its plan meant to run that was skipped or is not
listed, and one red after a job whose artifacts it reads did not pass (`unjudged`). A job a job
needs only to run after it, on the runner it leaves (`AFTER_ONLY`), is no job whose artifacts it
reads: `check_guards` holds each such wait to a job that makes nothing (`BOOKKEEPING`).

## The plan held to its own rule (`--sound`, docs/design/red-lifecycle.md 7)

A plan skips a unit whose key holds a pass; `--sound` reads a finished run and checks that from
outside the plan (`soundness`). P1: the plan was made (an unmade plan reused nothing, which is sound
and costly, and said). P2: each reused unit's source run planned it under the same key and passed
it, followed through the runs that reused it in turn up to `SOUND_HOPS`; a source that failed it,
skipped it, keyed it otherwise or cannot be read is unsound. P3: the unit's fingerprint at the
run's commit is its fingerprint at the commit its source judged (`commit_verdict.LocalPrints`, both
trees read afresh, not by the plan's key path); one not read is said, not judged. P4: a unit the plan
did not reuse whose job ran has a step verdict, or a step before it in its job failed and masked it.
With `--apply` it sets the status `plan sound (<workflow>)` on the commit the run judged, naming the
run; `commit_verdict.py` reads a run whose plan is not sound as one whose plan was not made, and
inherits no pass it reused.

## The record

`--record` reads a run's plan (its `lane-plan` artifact) and its jobs. A unit that ran and judged
enters the manifest under its K, keyed by the image its job ran on, with its verdict: a pass, which a
plan reuses, or a red (failed, timed out), which no plan reuses and which says what the key was
judged; a unit of a job that ran which judged nothing (cancelled, skipped) loses a pass held at its
K and keeps a red; a pass at a K that holds a red does not replace it but marks it `flaky`, which no
plan reuses: a pass after a red at the same inputs is a flake, never a pass (`enter_verdict`,
docs/design/red-lifecycle.md 8); a unit drawn for the audit that failed under a K held as a pass is an audit red: the K is distrusted
for good and the record exits 1 naming the unit and both runs. Each entry names the job instance, the
run and commit that judged it, and the seconds the step and its job took; `scripts/lib/commit_verdict.py` reads a commit's verdicts from
its runs. `--record --pending` records every finished run of the last `RECORD_DAYS` the manifest has
not recorded at its attempt (`pending_runs`), so a record that waited and was replaced loses no run.

## The listeners read every run

`--unjudged --pending` and `--sound --pending` are what a workflow listening for a run's end calls:
its concurrency group keeps one listener running and replaces a waiting one, so a listener reads
every finished run it has not read and not only the one whose end started it. Each keeps the runs
it read, at their attempt, in a file of its own (`ReadRuns`); a run it could not read, or whose
status was not set, stays unread. `--sound` takes its runs from the file `--unjudged` kept, which
says which of them ran a job: one replaced while it waited has no plan to hold. Holding one fetches
the commits its plan's passes are from, which a checkout one commit deep lacks, so `--owed` says
first, from the two files alone, how many there are.

    lane_verdicts.py --plan --workflow <file> --out <dir> [--manifest <file>] [--audit] [--rev <rev>]
                     [--run <id>] [--repo <o/r>] [--apply] [--profile]
                     (--profile: the 40 costliest calls after the plan's seconds by phase)
    lane_verdicts.py --record --run <id> --attempt <n> --plan-file <file> --repo <o/r>
                     [--manifest <file>] --out <file>
    lane_verdicts.py --record --pending --repo <o/r> [--manifest <file>] --out <file>
    lane_verdicts.py --made --plan-file <file>   exit 1, with an error, when the kept plan was not made
    lane_verdicts.py --unjudged --run <id> --repo <o/r> [--attempt <n>] [--plan-file <file>] [--apply]
                     the jobs of a run its plan meant to run that judged nothing (exit 1 when any);
                     --apply sets the status `jobs judged (<workflow>)` on the commit it judged
    lane_verdicts.py --unjudged --pending --repo <o/r> --judged-record <file> [--apply]
                     the same of every finished run not in the file, which it is then written to
    lane_verdicts.py --sound --run <id> --repo <o/r> [--attempt <n>] [--apply]
                     whether the run's plan reused only passes at unmoved inputs and ran the rest
                     (exit 1 when not); --apply sets the status `plan sound (<workflow>)`
    lane_verdicts.py --sound --pending --repo <o/r> --judged-record <file> --sound-record <file> [--apply]
                     the same of every run the first file says ran a job and the second does not hold
    lane_verdicts.py --sound --owed --judged-record <file> --sound-record <file>
                     how many runs that is, with nothing read but the files
    lane_verdicts.py --simulate <base>   what a night of each workflow at HEAD would run had every unit
                                         passed at <base>, the image and the actions held
    lane_verdicts.py --check      the workflows carry the plan's guards, and why each unit with no
                                  key has none
    lane_verdicts.py --selftest
"""

from __future__ import annotations

import contextlib
import datetime as dt
import hashlib
import itertools
import json
import math
import os
import re
import subprocess
import sys
import time
from pathlib import Path
from typing import Callable, Iterator, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = "wz-hosted-lane-verdict/2"
WORKFLOW_DIR = ".github/workflows"
#: The workflows a plan runs in, and whose runs the record reads.
WORKFLOWS = ("ci.yml", "nightly.yml", "mutation.yml", "platform.yml")
LANE = re.compile(r"^bash scripts/run-ci\.sh --layer ([A-Za-z0-9]+)\s*$", re.M)
MATRIX_REF = re.compile(r"\$\{\{\s*matrix\.([A-Za-z0-9_-]+)\s*\}\}")
#: A matrix the plan job COUNTS from the commit it judges: one key whose value is the plan job's
#: output of that name (`counted_outputs`). Unlike a dynamic matrix (`matrices`) it runs whole, as
#: a static one does; its rows are read from the commit as the plan job's step reads them.
COUNTED_MATRIX = re.compile(r"\$\{\{\s*fromJSON\(\s*needs\.plan\.outputs\.(\w+)\s*\)\s*\}\}")
#: How many instances the job's matrix has, as GitHub puts it in (`strategy.job-total`).
JOB_TOTAL = re.compile(r"\$\{\{\s*strategy\.job-total\s*\}\}")
#: The job every other job of a planned workflow needs, and the name its outputs are read under.
PLAN_JOB = "plan"
#: A job's guard: it runs when the plan names it, when no plan was written (a plan that names no job
#: writes `[]`), and whenever the plan job did not pass. Its
#: `!cancelled()` is a status function, so a red of a job it needs (the plan, or a job whose
#: artifacts it reads) does not skip it as GitHub's implicit `success()` would (`check_runs`).
JOBS_GUARD = ("!cancelled() && (needs.plan.result != 'success' "
              "|| needs.plan.outputs.jobs == '' || contains(fromJSON(needs.plan.outputs.jobs), '{job}'))")
#: The plan job's shape (`check_plan_job`). It checks out the planner at the running workflow's
#: own revision and plans the commit the run judges by `--rev`, fetched by a step before the
#: planner: a planner taken from the judged commit may be older than the workflow's call to it,
#: refuse that call, and leave every job of the run to the fallback.
PLANNER_REF = "${{ github.workflow_sha }}"
JUDGED_ENV = "WZ_JUDGED_SHA"
JUDGED_REV = "${{ inputs.sha || github.sha }}"
JUDGED_FETCH = 'git fetch --refmap= --no-tags --depth=1 origin "$WZ_JUDGED_SHA"'
#: A lane step's guard: skipped when the plan reuses its pass, never when the plan job did not pass.
STEP_GUARD = "!contains(fromJSON(needs.plan.result == 'success' && needs.plan.outputs.reuse || '[]'), {id})"
#: The paths a job unit does not read: the ledger, which no build or test reads.
LEDGER = ("docs/.atomic/", "docs/rounds/")
#: The jobs that check nothing and so are no unit, with what they do.
BOOKKEEPING = {
    "ci.yml:nightly-verdict": "reads the API for the newest night's verdict and the run's range",
    "nightly.yml:reduced-docs-settle": "settles the shards of reduced-docs, which ran or were reused whole",
}
#: The jobs that do not wait for the plan, with why; one that checks something always runs.
UNPLANNED = {
    "ci.yml:nightly-verdict": "a push's bookkeeping, which reads the API and no tree",
}
#: The jobs a job needs only to run after, on the runner they leave, never to read what they make,
#: with why: a red or a skip of one is no reason the waiting job judged nothing (`unjudged`), and its
#: `if` still runs it whatever their outcome (`check_runs`).
AFTER_ONLY = {
    "ci.yml:feature-gates-peel-4": {
        "nightly-verdict": "the sixth of a push's six runners, which nightly-verdict holds for the "
                           "minute it reads the API (ci.yml, PUSH TIER; soft_job_gate.py, PUSH_JOBS)",
    },
}
#: The cache key prefix of the manifest; each record saves `<prefix><run>-<attempt>`.
MANIFEST_PREFIX = "lane-verdicts-"
#: How long an entry no run has reused stays in the manifest.
KEEP_DAYS = 30
#: The two verdicts an entry of the manifest holds (`Manifest`).
PASS, FAIL = "pass", "fail"
#: The days of finished runs a record reads for the ones not yet recorded (`pending_runs`), and the
#: most it records in one go; the rest are read by the next record.
RECORD_DAYS = 3
RECORD_MAX = 40
#: The most runs one reading of unjudged jobs (`cmd_unjudged_pending`) and of plans
#: (`cmd_sound_pending`) takes: a run replaced while it waited costs the first one call, and a
#: plan held to its rule may cost the second the lanes of two commits.
UNJUDGED_MAX = 100
SOUND_MAX = 6
#: The format of the runs a listener has read (`ReadRuns`), and the days it keeps one: past the
#: days a listing reaches back.
READ_SCHEMA = "wz-read-runs/1"
READ_DAYS = RECORD_DAYS + 2
#: The share of the units a night would reuse that it runs anyway, to find a declaration that
#: leaves out an input (2.7, "The audit"): first a quarter, raised when an audit red appears.
AUDIT_SHARE = 0.25
#: The program that judges a trace, named to the jobs by the plan alone (`traced_lane.py`, its docstring),
#: and the env a job hands the plan's draw and its matrix value on in.
TRACE_JUDGE = "scripts/lib/lane_input_closure.py"
TRACED_ENV, TRACED_ROW = "WZ_TRACED_UNITS", "WZ_TRACED_ROW"
TRACED_OUTPUT = "${{ needs.plan.outputs.traced }}"
#: The minutes a job may take that states none, as GitHub sets them.
JOB_MINUTES = 360
#: The context of the commit status a run that reused something sets on its head.
STATUS_CONTEXT = "lane reuse"
STATUS_DESCRIPTION_MAX = 140
#: The most characters of a job's name a run records: GitHub's jobs API gives a longer one cut to
#: its first `JOB_NAME_MAX - 3` and `...`, which no job's name takes, so a run of it reads as none.
JOB_NAME_MAX = 100
#: The runner the plan runs on, whose image it reads from its own environment.
PLAN_RUNNER = "ubuntu-22.04"


class Unit(NamedTuple):
    """One unit (see the module docstring): a lane step (`lane` set) or a job unit."""
    workflow: str
    job: str
    job_name: str
    #: the lane step's name, "" for a job unit
    name: str
    lane: str
    #: the matrix value, as (key, value) pairs in the matrix's order; () for a job with none
    matrix: tuple[tuple[str, str], ...]
    #: the job's definition with the matrix value put in, canonical
    job_def: str
    runs_on: str
    uses: tuple[str, ...]
    #: the step's env over the job's and the workflow's (a lane step), else the job's
    env: dict
    #: the matrix is the plan's (`matrices`), and the unit one instance of it
    dynamic: bool = False
    #: why the unit has no key, or ""
    unkeyed: str = ""

    @property
    def id(self) -> str:
        base = f"{self.job}/{self.lane}" if self.lane else self.job
        return base + "".join(f"/{v}" for _, v in self.matrix)


def _canon(value: object) -> bytes:
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()


def _sub(value: object, matrix: dict[str, str], total: int | None = None) -> object:
    """`value` with every `${{ matrix.<key> }}` of `matrix` put in, through lists and maps, and,
    given `total`, every `${{ strategy.job-total }}` as that count of instances."""
    if isinstance(value, str):
        value = MATRIX_REF.sub(lambda m: matrix.get(m.group(1), m.group(0)), value)
        return JOB_TOTAL.sub(str(total), value) if total is not None else value
    if isinstance(value, list):
        return [_sub(v, matrix, total) for v in value]
    if isinstance(value, dict):
        return {k: _sub(v, matrix, total) for k, v in value.items()}
    return value


class Counted(NamedTuple):
    """A matrix the plan job counts (`COUNTED_MATRIX`): the call of the plan job's step that writes
    its output, the file of the commit that step reads, and its rows from that file's text (None
    when the text is not in its form)."""
    call: str
    path: str
    rows: Callable[[str], list[int] | None]


def counted_outputs() -> dict[str, Counted]:
    """The plan job's outputs a matrix may be counted by, each with how it is counted."""
    import test_sets

    return {test_sets.CENSUS_OUTPUT: Counted(test_sets.CENSUS_LIST_CALL, test_sets.SHARDS_FILE,
                                             test_sets.census_rows)}


def counted_output(job: dict) -> str | None:
    """The plan job's output the job's matrix is counted by, or None."""
    matrix = (job.get("strategy") or {}).get("matrix")
    if not isinstance(matrix, dict) or len(matrix) != 1:
        return None
    (_, value), = matrix.items()
    m = COUNTED_MATRIX.fullmatch(str(value).strip()) if isinstance(value, str) else None
    return m.group(1) if m else None


def instances(job: dict, parts: Callable[[dict, str], list[str] | None] | None = None
              ) -> tuple[list[tuple[tuple[str, str], ...]], bool, str]:
    """The job's matrix instances, whether the plan writes the matrix, and why it cannot be read
    (or ""). A static matrix of lists is their product in its order; one of `include` alone is its
    rows; one the plan job counts (`COUNTED_MATRIX`) is the rows `parts` reads of the commit, and
    runs whole as a static one; one key whose value is any other expression is the plan's, its
    values the parts `parts` gives for (the job's lane, the key)."""
    strategy = job.get("strategy") or {}
    if "matrix" not in strategy:
        return [()], False, ""
    matrix = strategy["matrix"]
    if not isinstance(matrix, dict) or not matrix:
        return [], False, "its job's matrix is not a map"
    if set(matrix) == {"include"}:
        rows = matrix["include"]
        if not isinstance(rows, list) or not all(isinstance(r, dict) and r for r in rows):
            return [], False, "its job's matrix include is not a list of rows"
        return [tuple((str(k), str(v)) for k, v in r.items()) for r in rows], False, ""
    if len(matrix) == 1:
        (key, values), = matrix.items()
        if isinstance(values, str) and counted_output(job) is not None:
            got = parts(job, str(key)) if parts else None
            if got is None:
                return [], False, "its job's matrix is a count the commit does not give"
            return [((str(key), v),) for v in got], False, ""
        if isinstance(values, str):
            got = parts(job, str(key)) if parts else None
            if got is None:
                return [], True, "its job's matrix is an expression the plan does not write"
            return [((str(key), v),) for v in got], True, ""
    if "include" in matrix or "exclude" in matrix:
        return [], False, "its job's matrix mixes lists with include or exclude"
    if not all(isinstance(v, list) and v and all(isinstance(x, (str, int, float)) for x in v) for v in matrix.values()):
        return [], False, "its job's matrix is not lists of values"
    keys = [str(k) for k in matrix]
    return [tuple(zip(keys, (str(x) for x in combo))) for combo in itertools.product(*matrix.values())], False, ""


def job_name(job: dict, job_id: str, matrix: tuple[tuple[str, str], ...]) -> str:
    """The name a run gives the job's instance: its name with the matrix value put in, or, when
    the name does not use it, GitHub's `<name> (<value>, ...)`."""
    name = str(job.get("name") or job_id)
    if not matrix:
        return name
    named = str(_sub(name, dict(matrix)))
    return named if named != name else f"{name} ({', '.join(v for _, v in matrix)})"


def lane_of(run: object) -> str | None:
    """The lane a step runs: exactly one line of its run is the lane command."""
    found = LANE.findall(str(run or ""))
    return found[0] if len(found) == 1 else None


def units(workflow: str, doc: dict, parts: Callable[[dict, str], list[str] | None] | None = None) -> list[Unit]:
    """Every unit of a workflow, in its order (see the module docstring)."""
    out: list[Unit] = []
    top = {"env": doc.get("env") or {}, "defaults": doc.get("defaults") or {}}
    for job_id, job in (doc.get("jobs") or {}).items():
        job_id = str(job_id)
        if job_id == PLAN_JOB or f"{workflow}:{job_id}" in BOOKKEEPING:
            continue
        rows, dynamic, why = instances(job, parts)
        why = why or UNPLANNED.get(f"{workflow}:{job_id}", "")
        steps = job.get("steps") or []
        uses = tuple(sorted({str(s["uses"]) for s in steps if s.get("uses")}))
        lanes = [s for s in steps if lane_of(s.get("run"))]
        # The count of instances is in each one's definition and env, so the unit of a shard of N
        # is another than the same shard of N + 1, and a pass of the one is never the other's.
        total = len(rows) if rows else None
        for row in rows or [()]:
            m = dict(row)
            jd = _sub(job, m, total)
            runs_on = jd.get("runs-on")
            unkeyed = why or ("" if isinstance(runs_on, str) and "${{" not in runs_on
                              else f"its runner {runs_on!r} is no one label")
            job_def = _canon({"job": jd, **top}).decode()
            name = job_name(_sub(job, {}, total), job_id, row)
            env = {str(k): str(v) for k, v in {**top["env"], **(jd.get("env") or {})}.items()}
            if not lanes:
                out.append(Unit(workflow, job_id, name, "", "", row, job_def, str(runs_on), uses, env, dynamic,
                                unkeyed))
                continue
            for step in lanes:
                sd = _sub(step, m)
                step_env = {**env, **{str(k): str(v) for k, v in (sd.get("env") or {}).items()}}
                out.append(Unit(workflow, job_id, name, str(sd.get("name") or ""), str(lane_of(sd.get("run"))), row,
                                job_def, str(runs_on), uses, step_env, dynamic, unkeyed))
    return out


def units_of(unit: Unit, lanes: dict[str, dict], parted: dict[str, tuple[str, list[str]]]) -> list[str]:
    """The units of `lane_digest.lanes` a lane step runs: its lane's part when its env names one,
    else the whole lane, else every part of a parted lane (a job that shards a lane by a key of its
    own runs some of its parts); none for a lane the declaration does not hold."""
    if unit.lane in parted:
        part = unit.env.get(parted[unit.lane][0])
        if part and f"{unit.lane}:{part}" in lanes:
            return [f"{unit.lane}:{part}"]
    if unit.lane in lanes:
        return [unit.lane]
    return sorted(u for u in lanes if u.startswith(unit.lane + ":"))


def joint_digest(digests: list[tuple[str, str]]) -> str:
    """One digest for a step that runs several units: one unit's own, else the sum of every one."""
    if len(digests) == 1:
        return digests[0][1]
    return hashlib.sha256(_canon(sorted(digests))).hexdigest()


def tree_digest(listing: str) -> str:
    """A job unit's digest: every line of `git ls-tree -r <rev>` but the ledger's."""
    kept = [line for line in listing.splitlines()
            if line and not line.split("\t", 1)[-1].startswith(LEDGER)]
    return hashlib.sha256("\n".join(sorted(kept)).encode()).hexdigest()


def run_context(event: str, inputs: dict) -> dict:
    """What of a run's trigger its jobs read beyond the commit: the event and the inputs it was
    dispatched with, but the commit it names (`sha`), which the digest stands for."""
    return {"event": event, "inputs": {str(k): str(v) for k, v in sorted(inputs.items()) if k != "sha"}}


#: The inputs that choose which jobs a run starts and nothing a started job does: a change run
#: (scripts/lib/nights.json, `change`) is its night less the jobs whose `if` holds `CHANGE_OFF`.
#: `check_selecting` holds every other reading of them out of the jobs, so a unit's verdict on a
#: change run is its verdict on the night, and one key holds both.
SELECTING = ("change",)
CHANGE_OFF = "!inputs.change"


def key_context(context: dict) -> dict:
    """The context as a unit's key holds it: `run_context` less the `SELECTING` inputs."""
    return {**context, "inputs": {k: v for k, v in (context.get("inputs") or {}).items() if k not in SELECTING}}


def hosted_key(digest: str, unit: Unit, image: dict, uses: dict[str, str], context: dict) -> str:
    """K: the unit's digest and what a hosted verdict depends on beyond it."""
    doc = {"schema": SCHEMA, "digest": digest, "context": key_context(context), "workflow": unit.workflow, "job": unit.job,
           "name": unit.name,
           "lane": unit.lane, "matrix": [list(p) for p in unit.matrix], "env": unit.env, "job_def": unit.job_def,
           "runs_on": unit.runs_on, "image": {k: image.get(k) for k in ("label", "series", "version")},
           "uses": [[u, uses.get(u)] for u in unit.uses]}
    return hashlib.sha256(_canon(doc)).hexdigest()


def guard_of(unit: Unit) -> str:
    """The expression a lane step's `if` carries, naming its id as the plan writes it."""
    base = f"{unit.job}/{unit.lane}"
    if not unit.matrix:
        return STEP_GUARD.format(id=f"'{base}'")
    holes = "".join(f"/{{{i}}}" for i in range(len(unit.matrix)))
    args = ", ".join(f"matrix.{k}" for k, _ in unit.matrix)
    return STEP_GUARD.format(id=f"format('{base}{holes}', {args})")


def audited(key: str, day: str, share: float = AUDIT_SHARE) -> bool:
    """Whether a night of `day` runs the unit of `key` anyway: a draw by the key and the day, so each
    key is drawn within a few nights and anyone reads the draw back the same."""
    return int(hashlib.sha256(f"{key}/{day}".encode()).hexdigest()[:8], 16) < share * 0x100000000


class Manifest(NamedTuple):
    #: K -> the verdict a run gave the unit at K: {unit, lane, job, verdict, run, attempt, commit, at,
    #: used, digest, image}; `verdict` is PASS or FAIL (an entry written before it is a pass)
    entries: dict[str, dict]
    distrusted: frozenset[str]
    #: the image a job of each runner label last ran on: {label: {series, version, at}}
    images: dict[str, dict] = {}
    #: the runs recorded: {run id: {attempt, at}}, so that a record reads each finished run once
    recorded: dict[str, dict] = {}

    @staticmethod
    def read(text: str | None) -> "Manifest":
        if not text:
            return Manifest({}, frozenset(), {}, {})
        doc = json.loads(text)
        if doc.get("schema") != SCHEMA:
            return Manifest({}, frozenset(), {}, {})
        return Manifest(dict(doc.get("entries") or {}), frozenset(doc.get("distrusted") or ()),
                        dict(doc.get("images") or {}), dict(doc.get("recorded") or {}))

    def text(self) -> str:
        return json.dumps({"schema": SCHEMA, "entries": self.entries, "distrusted": sorted(self.distrusted),
                           "images": self.images, "recorded": self.recorded}, sort_keys=True, indent=1) + "\n"

    def pass_of(self, key: str) -> dict | None:
        """The pass held at `key`, which a plan may reuse: never a red, nor a distrusted key's."""
        held = None if key in self.distrusted else self.entries.get(key)
        return held if held is not None and held.get("verdict", PASS) == PASS else None


def plan_images(manifest: Manifest, own: dict | None) -> dict[str, dict]:
    """The image the plan keys each runner label by: the plan's own runner's for its own label (the
    plan runs on that label), else the one a job of the label last ran on."""
    out = {label: {"label": label, "series": i.get("series"), "version": i.get("version")}
           for label, i in manifest.images.items() if i.get("series") and i.get("version")}
    if own and own.get("series") and own.get("version"):
        out[PLAN_RUNNER] = {"label": PLAN_RUNNER, "series": own["series"], "version": own["version"]}
    return out


class Planned(NamedTuple):
    unit: Unit
    digest: str | None
    key: str | None
    reused: dict | None
    audit: bool
    why: str


KeyOf = Callable[[Unit], "tuple[str | None, str | None, str]"]


def suspects(manifest: Manifest) -> frozenset[str]:
    """The units with a red at any key the manifest keeps. One that passes at its key now either was
    repaired or fails now and then, and no reading of the record tells which: only more runs at one
    key do (docs/design/flake-zero.md 5.3). Its red leaves by `KEEP_DAYS`, and it with it."""
    return frozenset(str(e["unit"]) for e in manifest.entries.values()
                     if e.get("verdict", PASS) == FAIL and e.get("unit"))


def runs_at(entry: dict | None) -> dict[str, int]:
    """How many runs passed and failed at an entry's key; one written before they were counted
    is the one run it names."""
    if entry is None:
        return {PASS: 0, FAIL: 0}
    kept = entry.get("runs")
    if kept is None:
        return {PASS: 0, FAIL: 0, entry.get("verdict", PASS): 1}
    return {word: int(kept.get(word, 0)) for word in (PASS, FAIL)}


def decide(found: list[Unit], key_of: KeyOf, manifest: Manifest, audit_day: str | None,
           observe: bool = False) -> list[Planned]:
    """Each unit's plan: `key_of` gives (digest, key, why it has no key)."""
    out = []
    again = suspects(manifest) if audit_day is not None else frozenset()
    for unit in found:
        digest, key, why = key_of(unit)
        if key is None:
            out.append(Planned(unit, digest, None, None, False, why or "no key"))
            continue
        held = manifest.pass_of(key)
        red = manifest.entries.get(key) if held is None else None
        if held is None:
            out.append(Planned(unit, digest, key, None, False,
                               "distrusted by an audit" if key in manifest.distrusted
                               else f"flaky at this key: run {red.get('run')} failed and run "
                                    f"{red['flaky'].get('run')} passed ({runs_at(red)[FAIL]} of "
                                    f"{sum(runs_at(red).values())} runs failed), and neither hides the other"
                               if red and red.get("flaky")
                               else f"red at this key in run {red.get('run')}, and a red is judged again" if red
                               else "no pass at this key"))
        elif audit_day is not None and audited(key, audit_day):
            out.append(Planned(unit, digest, key, None, True, f"drawn for the audit: it runs again beside the pass of "
                               f"run {held.get('run')} at {str(held.get('commit', ''))[:12]}"))
        elif unit.id in again:
            out.append(Planned(unit, digest, key, None, True,
                               f"repeated: a red of it is on record, and {runs_at(held)[PASS]} run(s) passed at this key"))
        elif observe:
            out.append(Planned(unit, digest, key, None, False, f"observed: a pass of run {held.get('run')} at this key"))
        else:
            out.append(Planned(unit, digest, key, held, False, "a pass at this key"))
    return out


def _needs(job: dict) -> list[str]:
    n = job.get("needs") or []
    return [str(x) for x in ([n] if isinstance(n, str) else n)]


def settle(planned: list[Planned], doc: dict, idle: frozenset[str] = frozenset()
           ) -> tuple[list[Planned], list[str], dict[str, list[dict]]]:
    """The plan of one workflow made whole: (each unit's plan, the jobs that run, the instances of
    each dynamic matrix that run). A job of `idle` (one this run's event does not run) never runs.
    See the module docstring for the rules."""
    jobs = {str(k): v for k, v in (doc.get("jobs") or {}).items()}
    needs = {k: _needs(v) for k, v in jobs.items()}
    needed = {n for k in jobs for n in needs[k]}
    by_job: dict[str, list[int]] = {}
    for i, p in enumerate(planned):
        by_job.setdefault(p.unit.job, []).append(i)
    plan = list(planned)

    def whole(job: str) -> bool:
        rows = [plan[i] for i in by_job.get(job, [])]
        static_matrix = bool(rows) and bool(rows[0].unit.matrix) and not rows[0].unit.dynamic
        return job in needed or static_matrix

    run: set[str] = set()
    changed = True
    while changed:
        changed = False
        for job in jobs:
            if job in run or job == PLAN_JOB or job in idle:
                continue
            rows = by_job.get(job)
            if rows is None:
                go = not needs[job] or any(n in run for n in needs[job] if n != PLAN_JOB) \
                    or all(n == PLAN_JOB for n in needs[job])
            else:
                go = any(plan[i].reused is None for i in rows)
            if go:
                run.add(job)
                changed = True
        for job in list(run):
            for n in needs[job]:
                if n != PLAN_JOB and n not in run and n not in idle:
                    run.add(n)
                    changed = True
    for job in run:
        if whole(job):
            for i in by_job.get(job, []):
                if plan[i].reused is not None:
                    plan[i] = plan[i]._replace(reused=None, why="its job runs whole (a matrix, or another job reads it)")
    matrices: dict[str, list[dict]] = {}
    for job, rows in by_job.items():
        if plan[rows[0]].unit.dynamic:
            seen: list[dict] = []
            for i in rows:
                if plan[i].reused is None and dict(plan[i].unit.matrix) not in seen:
                    seen.append(dict(plan[i].unit.matrix))
            matrices[job] = [next(iter(r.values())) for r in seen]
            if not seen:
                run.discard(job)
    return plan, sorted(run), matrices


def last_seconds(entries: dict[str, dict]) -> dict[str, tuple[int, int]]:
    """How long each unit's last recorded run took: (the step, its whole job), by unit id."""
    out: dict[str, tuple[int, int]] = {}
    for e in sorted(entries.values(), key=lambda e: str(e.get("at") or "")):
        if e.get("unit") and e.get("seconds") is not None and e.get("job_seconds") is not None:
            out[str(e["unit"])] = (int(e["seconds"]), int(e["job_seconds"]))
    return out


def traced(planned: list[Planned], manifest: Manifest, doc: dict, day: str | None) -> list[str]:
    """The lane steps a night of `day` traces (the module docstring, "The lanes a night traces"), none on
    another run. Each may run three times as long as its last run did, once under the tracer at twice its
    time and once again without one, so a job takes one only where its last time and that fit its limit; a
    unit whose times no record holds is not traced."""
    if day is None:
        return []
    again, last = suspects(manifest), last_seconds(manifest.entries)
    ran = [p for p in planned if p.unit.lane and p.key and p.reused is None]
    fit = [p for p in ran if p.unit.id not in again and p.unit.id in last]
    fit.sort(key=lambda p: (p.key in manifest.entries, hashlib.sha256(f"{p.key}/{day}".encode()).hexdigest()))
    spent: dict[str, int] = {}
    out: list[str] = []
    for p in fit:
        step, whole = last[p.unit.id]
        minutes = ((doc.get("jobs") or {}).get(p.unit.job) or {}).get("timeout-minutes", JOB_MINUTES)
        want = spent.get(p.unit.job_name, whole) + 2 * step
        if len(out) < math.ceil(AUDIT_SHARE * len(ran)) and isinstance(minutes, int) and want <= minutes * 60:
            spent[p.unit.job_name] = want
            out.append(p.unit.id)
    return sorted(out)


def status_text(planned: list[Planned]) -> str:
    """The description of the commit status a run that reused something sets on its head."""
    reused = [p for p in planned if p.reused]
    runs = sorted({str(p.reused.get("run")) for p in reused if p.reused})
    text = f"{len(reused)} of {len(planned)} unit(s) reused, from run(s) {', '.join(runs)}"
    return text if len(text) <= STATUS_DESCRIPTION_MAX else text[:STATUS_DESCRIPTION_MAX - 3] + "..."


def plan_doc(planned: list[Planned], workflow: str, run: str, commit: str, images: dict, uses: dict,
             context: dict, jobs: list[str], matrices: dict, failed: str = "") -> dict:
    return {"schema": SCHEMA, "workflow": workflow, "run": run, "commit": commit, "images": images, "uses": uses,
            "context": context, "jobs": jobs, "matrices": matrices, "failed": failed,
            "units": [{"id": p.unit.id, "job": p.unit.job, "job_name": p.unit.job_name, "name": p.unit.name,
                       "lane": p.unit.lane, "matrix": [list(x) for x in p.unit.matrix], "digest": p.digest,
                       "key": p.key, "reused": p.reused, "audit": p.audit, "why": p.why,
                       "unit": p.unit._asdict()} for p in planned]}


def _stamp_time(text: object) -> dt.datetime:
    return dt.datetime.fromisoformat(str(text).replace("Z", "+00:00"))


def enter_verdict(entries: dict[str, dict], key: str, fresh: dict | None) -> dict | None:
    """Writes one unit's verdict at `key` into `entries` and returns the entry it held before.
    `fresh` is the new entry ({verdict, run, attempt, commit, at, used, ...}), or None when the
    unit judged nothing or its pass cannot be kept (its image unread). A red is the one verdict that
    must be seen to go (docs/design/red-lifecycle.md 8):

    - nothing judged drops a pass held at the key (it was not seen again) and keeps a red;
    - a pass at a key that holds a red does not replace it: the red stays, marked `flaky` with the
      run, attempt and commit that passed, and no plan reuses it;
    - a red replaces what the key held, and a key that held a pass is `flaky` with that pass's run:
      the same inputs were judged both ways, whichever came last;
    - each verdict is counted in `runs` (`runs_at`)."""
    held = entries.get(key)
    red = held is not None and held.get("verdict", PASS) == FAIL
    if fresh is None:
        if not red:
            entries.pop(key, None)
        return held
    runs = runs_at(held)
    runs[str(fresh["verdict"])] += 1
    passed = {k: (fresh if red else held or {}).get(k) for k in ("run", "attempt", "commit", "at")}
    if red and fresh["verdict"] == PASS:
        entries[key] = {**held, "flaky": held.get("flaky") or passed, "runs": runs,
                        "used": fresh.get("used") or held.get("used")}
        return held
    if held is not None and fresh["verdict"] == FAIL:
        flaky = held.get("flaky") if red else passed
        if flaky:
            fresh = {**fresh, "flaky": flaky}
    entries[key] = {**fresh, "runs": runs}
    return held


def record(manifest: Manifest, plan: dict, steps: dict[tuple[str, str], str | None], jobs: dict[str, str | None],
           run: str, attempt: int, now: dt.datetime, rekey: Callable[[dict], tuple[str, dict] | None],
           seen: dict[str, tuple[str, str]] | None = None,
           took: dict[tuple[str, str], int] | None = None) -> tuple[Manifest, list[str]]:
    """The manifest after a run of `plan`: `steps` maps (job name, step name) to a step's
    conclusion, `jobs` a job name to its conclusion; `rekey` gives a unit's key and image under the
    image its job ran on, None when that cannot be read (no pass is kept then); `seen` the image
    (series, version) each runner label of the run ran on; `took` the seconds of each step and, under
    the step name "", of each job (`run_seconds`). Returns the new manifest and a line for each audit
    red."""
    entries = dict(manifest.entries)
    distrusted = set(manifest.distrusted)
    reds: list[str] = []
    stamp = now.strftime("%Y-%m-%dT%H:%M:%SZ")
    images = dict(manifest.images)
    for label, (series, version) in (seen or {}).items():
        images[label] = {"series": series, "version": version, "at": stamp}
    commit = str(plan.get("commit") or "")
    recorded = dict(manifest.recorded)
    recorded[str(run)] = {"attempt": attempt, "at": stamp}
    for u in plan.get("units") or []:
        if u.get("key") is None:
            continue
        if u.get("reused"):
            if u["key"] in entries:
                entries[u["key"]] = {**entries[u["key"]], "used": stamp}
            continue
        job = jobs.get(u["job_name"])
        if job is None or job == "skipped":
            continue
        got = steps.get((u["job_name"], u["name"])) if u.get("lane") else job
        keyed = rekey(u)
        key = keyed[0] if keyed else u["key"]
        verdict = PASS if got == "success" else FAIL if got in ("failure", "timed_out") else None
        if verdict == PASS and not keyed:
            continue
        fresh = None
        if verdict is not None and keyed:
            fresh = {"unit": u["id"], "lane": u.get("lane"), "job": u.get("job_name"), "verdict": verdict,
                     "run": run, "attempt": attempt, "commit": commit, "at": stamp, "used": stamp,
                     "digest": u["digest"], "image": keyed[1],
                     **{word: took[at] for word, at in (("seconds", (u["job_name"], u["name"] if u.get("lane") else "")),
                                                        ("job_seconds", (u["job_name"], ""))) if at in (took or {})}}
        held = enter_verdict(entries, key, fresh)
        if verdict == PASS:
            continue
        held = held if held is not None and held.get("verdict", PASS) == PASS else None
        if u.get("audit") and held is not None and verdict == FAIL:
            distrusted.add(key)
            reds.append(f"audit red: {u['id']} failed in run {run} at {commit[:12]} under the key {key[:12]} that "
                        f"run {held.get('run')} at {str(held.get('commit', ''))[:12]} passed: its declaration leaves "
                        "out something it reads, or it is flaky")
    horizon = now - dt.timedelta(days=KEEP_DAYS)
    entries = {k: v for k, v in entries.items() if _stamp_time(v.get("used") or v.get("at")) >= horizon}
    since = now - dt.timedelta(days=RECORD_DAYS + 1)
    recorded = {k: v for k, v in recorded.items() if _stamp_time(v.get("at")) >= since}
    return Manifest(entries, frozenset(distrusted), images, recorded), reds


#: The runner's group naming the image, at the top of a job's log: its name, its version, and the
#: release it is (whose tag starts with the series, `ImageOS` on the runner).
IMAGE_GROUP = re.compile(r"^\S*\s*Image:\s*\S+\s*\n\S*\s*Version:\s*(\S+)\s*\n(?:.*\n)*?"
                         r"\S*\s*Image Release:\s*\S*/releases/tag/([^%\s/]+)%2F\S+\s*$", re.M)


def job_image(log_head: str) -> tuple[str, str] | None:
    """(the series, the version) of the image a job ran on, from the runner's lines at the top of
    its log; not the agent's `Version:` above them."""
    m = IMAGE_GROUP.search(log_head.replace("\r\n", "\n"))
    return (m.group(2), m.group(1)) if m else None


# -- reading: the tree, the API --------------------------------------------------------------------


def load_docs(root: Path) -> dict[str, dict]:
    import yaml

    return {wf: yaml.safe_load((root / WORKFLOW_DIR / wf).read_text())
            for wf in WORKFLOWS if (root / WORKFLOW_DIR / wf).exists()}


def gh(*args: str) -> str:
    return subprocess.run(["gh", *args], capture_output=True, text=True, check=True).stdout


def git(root: Path, *args: str) -> str:
    return subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True, check=True).stdout


def resolve_uses(found: list[Unit], root: Path, rev: str) -> dict[str, str]:
    """Each `uses:` the units' jobs name, to the commit its ref names; a local action to the tree of
    its directory with every action it uses in turn. One that cannot be resolved maps to nothing,
    and its units have no key."""
    import yaml

    out: dict[str, str] = {}
    todo = sorted({u for unit in found for u in unit.uses})
    seen: set[str] = set()
    inner: dict[str, list[str]] = {}
    while todo:
        u = todo.pop()
        if u in seen:
            continue
        seen.add(u)
        try:
            if u.startswith("./"):
                path = u[2:].rstrip("/")
                tree = git(root, "rev-parse", f"{rev}:{path}").strip()
                text = ""
                for name in ("action.yml", "action.yaml"):
                    try:
                        text = git(root, "show", f"{rev}:{path}/{name}")
                        break
                    except subprocess.CalledProcessError:
                        continue
                doc = yaml.safe_load(text) or {}
                nested = [str(s["uses"]) for s in ((doc.get("runs") or {}).get("steps") or []) if s.get("uses")]
                inner[u] = nested
                todo.extend(nested)
                out[u] = tree
            elif "@" in u and not u.startswith("docker://"):
                name, ref = u.rsplit("@", 1)
                repo = "/".join(name.split("/")[:2])
                out[u] = json.loads(gh("api", f"repos/{repo}/commits/{ref}"))["sha"]
        except (subprocess.CalledProcessError, KeyError, ValueError, OSError):
            continue
    # A local action's resolution holds the resolutions of the actions it uses.
    for u, nested in inner.items():
        if u in out:
            if all(n in out for n in nested):
                out[u] = hashlib.sha256(_canon([out[u], [[n, out[n]] for n in sorted(nested)]])).hexdigest()
            else:
                del out[u]
    return out


def own_image() -> dict | None:
    """The image the plan runs on, as its runner's environment names it."""
    series, version = os.environ.get("ImageOS"), os.environ.get("ImageVersion")
    return {"series": series, "version": version} if series and version else None


#: Where a plan's seconds went, by phase (`cmd_plan` prints it).
SPENT: dict[str, float] = {}


@contextlib.contextmanager
def _phase(name: str, clock: Callable[[], float]) -> Iterator[None]:
    started = clock()
    try:
        yield
    finally:
        SPENT[name] = SPENT.get(name, 0.0) + clock() - started


class Checkout(NamedTuple):
    """What a plan reads of the repository at one commit, apart from the judgement that keys its
    units: the tree, the lanes and their digests, the version of the code that reads them, cargo,
    and the clock its phases are timed on. `checkout_at` reads them from a repository; a selftest
    gives its own, so the judgement it holds asks no git, runs no lane planner and reads no time."""
    root: Path
    rev: str
    #: `git ls-tree -r` of the commit.
    listing: Callable[[], str]
    #: The paths of the commit's files (the blobs of its tree).
    files: Callable[[], list[str]]
    #: A directory holding the commit's files, for cargo to read, with each submodule at the commit's
    #: gitlink as far as cargo reads it: the checkout itself when it is the commit, nothing tracked is
    #: modified and every submodule is checked out at its gitlink, else the commit's tree unpacked
    #: with its submodules placed (`gitlinks.cargo_tree`).
    unpacked: Callable[[], contextlib.AbstractContextManager[Path]]
    #: The units of `lane_digest.lanes` at the commit, of the lanes named, or of every lane for None.
    lanes: Callable[[set[str] | None], list[dict]]
    #: `lane_digest.digest` of a unit at the commit, read with the hosted reader.
    digest: Callable[[str], str]
    #: Whether a lane, read as one run of all its parts, reads what no analysis can say.
    opaque: Callable[[str], bool]
    #: How cargo is run, called as `subprocess.run` is.
    cargo: Callable[..., subprocess.CompletedProcess]
    #: Seconds on a clock that only goes forward.
    clock: Callable[[], float]
    #: The text of a file of the commit, None when it has none there.
    show: Callable[[str], str | None]


def checkout_at(root: Path, rev: str) -> Checkout:
    """The facts of the repository at `root` at `rev`, read from it when asked."""
    import functools

    import git_tree
    import gitlinks
    import lane_digest

    commit = functools.lru_cache(maxsize=1)(lambda: git_tree.GitTree(root, rev))
    return Checkout(
        root, rev,
        listing=lambda: git(root, "ls-tree", "-r", rev),
        files=lambda: [p for p, e in commit().entries.items() if e.kind == "blob"],
        unpacked=lambda: gitlinks.cargo_tree(root, commit()),
        lanes=lambda only: lane_digest.lanes(root, rev, only=only),
        digest=lambda unit_id: lane_digest.digest(root, rev, unit_id, env_reader=hosted_reader),
        opaque=lambda lane: bool(lane_digest.analyse(lane_digest.context(root, rev), lane).opaque),
        cargo=subprocess.run,
        clock=time.monotonic,
        show=lambda path: _shown(root, rev, path))


def _shown(root: Path, rev: str, path: str) -> str | None:
    """The text of `path` at `rev`, None when the commit has no such file."""
    try:
        return git(root, "show", f"{rev}:{path}")
    except subprocess.CalledProcessError:
        return None


def hosted_reader(channel: str | None) -> dict:
    """A hosted runner's machine is its image, which K holds; a probe of the planning one is not it."""
    return {"channel": str(channel)}


def run_whole(found: list[Unit]) -> set[str]:
    """The lanes parted by their legs that every unit of `found` runs whole, naming no part."""
    import runci_plan

    named = {u.lane for u in found if u.lane in runci_plan.LEG_PARTED
             and u.env.get(runci_plan.PARTED_LANES[u.lane][0])}
    return {u.lane for u in found if u.lane in runci_plan.LEG_PARTED} - named


def keyer(co: Checkout, images: dict[str, dict], uses: dict[str, str], context: dict,
          wanted: set[str], whole: set[str] = frozenset()) -> KeyOf:
    """`KeyOf` at the checkout's commit: `wanted` names the lanes whose steps it keys, the only
    ones analysed. One of `whole` (`run_whole`) is asked first as one run of all its parts: each
    leg of it is an analysis of its own, and a lane that is opaque has no key whatever its legs read."""
    import runci_plan

    with _phase("lanes", co.clock):
        opaque = {lane for lane in sorted(wanted & whole) if co.opaque(lane)}
        lanes = {u["id"]: u for u in co.lanes(wanted - opaque)} if wanted - opaque else {}
    with _phase("tree", co.clock):
        tree = tree_digest(co.listing())

    def key_of(unit: Unit) -> tuple[str | None, str | None, str]:
        if unit.unkeyed:
            return None, None, unit.unkeyed
        image = images.get(unit.runs_on)
        if image is None:
            return None, None, f"no run has named the image of {unit.runs_on} yet"
        if any(x not in uses for x in unit.uses):
            return None, None, "an action of its job could not be resolved"
        if not unit.lane:
            return tree, hosted_key(tree, unit, image, uses, context), ""
        ran = units_of(unit, lanes, runci_plan.PARTED_LANES)
        if unit.lane in opaque:
            return None, None, "its lane is opaque (its record reads the whole tree)"
        if not ran:
            return None, None, "its lane is not a unit of the declaration"
        if any(lanes[u].get("opaque") for u in ran):
            return None, None, "its lane is opaque (its record reads the whole tree)"
        if any(lanes[u].get("class") == "S" for u in ran):
            return None, None, "its lane is of class S"
        with _phase("digests", co.clock):
            d = joint_digest([(u, co.digest(u)) for u in ran])
        return d, hosted_key(d, unit, image, uses, context), ""
    return key_of


def parts_reader(co: Checkout) -> Callable[[dict, str], list[str] | None]:
    """The parts of the lane a dynamic matrix job runs, when its env sets the lane's part key from
    the matrix key."""
    import runci_plan

    cache: dict[str, list[str]] = {}

    def parts(job: dict, key: str) -> list[str] | None:
        counted = counted_output(job)
        if counted is not None:
            how = counted_outputs().get(counted)
            text = co.show(how.path) if how is not None else None
            rows = how.rows(text) if how is not None and text is not None else None
            return None if rows is None else [str(r) for r in rows]
        env = job.get("env") or {}
        for lane, (part_key, _) in runci_plan.PARTED_LANES.items():
            m = MATRIX_REF.fullmatch(str(env.get(part_key, "")).strip())
            if m and m.group(1) == key:
                # Only the judge a product is made with lists such a lane, and no reader of a
                # checkout builds it (`product_lane_findings`).
                if lane in runci_plan.PRODUCT_PARTED:
                    return None
                if lane not in cache:
                    with _phase("parts", co.clock):
                        cache[lane] = [u["id"] for u in co.lanes({lane})]
                return [u.split(":", 1)[1] for u in cache[lane] if u.startswith(lane + ":")]
        return None
    return parts


# -- commands --------------------------------------------------------------------------------------


def _outputs(path: str | None, values: dict[str, str]) -> None:
    if path:
        with open(path, "a", encoding="utf-8") as fh:
            fh.writelines(f"{k}={v}\n" for k, v in values.items())


def _summary(lines: list[str]) -> None:
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if path:
        with open(path, "a", encoding="utf-8") as fh:
            fh.write("\n".join(lines) + "\n")


def on_event(job: dict, context: dict) -> bool:
    """Whether a job's `if` lets it run on a run of `context`, as far as its cadence says: a job
    of the night (`NIGHT_RUN`) runs only on a dispatched night, one of the push (`PUSH_RUN`) on
    every other run, and one kept to the night (`CHANGE_OFF`) on no change run; any other job is
    left to its `if`."""
    cond = str(job.get("if") or "")
    given = context.get("inputs") or {}
    night = (context.get("event") == "workflow_dispatch"
             and str(given.get("night", "")).lower() == "true")
    if CHANGE_OFF in cond and context.get("event") == "workflow_dispatch" \
            and str(given.get("change", "")).lower() == "true":
        return False
    if NIGHT_RUN in cond:
        return night
    if PUSH_RUN in cond:
        return not night
    return True


class PlanError(Exception):
    """A plan that cannot be made: the run runs every job, and says why (`cmd_plan`)."""


def cargo_loads(co: Checkout) -> str:
    """Why cargo cannot load a workspace of the commit, or "". A lane's key holds the manifests of
    its closure and not every member's (`lane_graph.workspace_files`); a member's manifest that does
    not parse fails every call of its workspace, which this asks once of each workspace of the
    commit's tree (`cargo metadata --no-deps`, which reads the members and resolves nothing). The
    commit need not be the checkout, which holds the planner of the workflow's revision: cargo
    reads the commit's own files where `Checkout.unpacked` puts them."""
    files = set(co.files())
    locks = sorted(p for p in files if p.rsplit("/", 1)[-1] == "Cargo.lock")
    with co.unpacked() as where:
        for lock in locks:
            manifest = lock.rsplit("/", 1)[0] + "/Cargo.toml" if "/" in lock else "Cargo.toml"
            if manifest not in files:
                continue
            proc = co.cargo(["cargo", "metadata", "--no-deps", "--offline", "--format-version", "1", "--manifest-path",
                             str(where / manifest)], cwd=where, capture_output=True, text=True, check=False)
            if proc.returncode != 0:
                said = [line for line in (proc.stderr or "").splitlines() if line.strip()]
                return f"cargo cannot load {manifest}: {said[0] if said else f'exit {proc.returncode}'}"
    return ""


def make_plan(workflow: str, doc: dict, manifest: Manifest, audit_day: str | None, rev: str,
              images: dict[str, dict], context: dict, uses: dict[str, str] | None = None
              ) -> tuple[list[Planned], list[str], dict, dict]:
    """The plan of one run: only the units of the jobs its event runs are keyed, and only their
    lanes analysed."""
    idle = frozenset(str(j) for j, v in (doc.get("jobs") or {}).items()
                     if str(j) != PLAN_JOB and not on_event(v or {}, context))
    co = checkout_at(ROOT, rev)
    with _phase("cargo", co.clock):
        cannot = cargo_loads(co)
    if cannot:
        raise PlanError(cannot)
    with _phase("units", co.clock):
        found = [u for u in units(workflow, doc, parts_reader(co)) if u.job not in idle]
    with _phase("uses", co.clock):
        uses = resolve_uses(found, ROOT, rev) if uses is None else uses
    wanted = {u.lane for u in found if u.lane and not u.unkeyed}
    planned = decide(found, keyer(co, images, uses, context, wanted, run_whole(found)), manifest, audit_day)
    planned, jobs, matrices = settle(planned, doc, idle)
    return planned, jobs, matrices, uses


def cmd_plan(workflow: str, out: Path, manifest_path: str | None, audit: bool, rev: str, run: str,
             repo: str | None, apply: bool) -> int:
    started = time.monotonic()
    commit = git(ROOT, "rev-parse", rev).strip()
    docs = load_docs(ROOT)
    doc = docs.get(workflow) or {}
    every = sorted(str(j) for j in (doc.get("jobs") or {}) if str(j) != PLAN_JOB)
    planned: list[Planned] = []
    images: dict[str, dict] = {}
    uses: dict[str, str] = {}
    jobs, matrices, failed = every, {}, ""
    trace: list[str] = []
    context = run_context(os.environ.get("GITHUB_EVENT_NAME", ""), json.loads(os.environ.get("WZ_RUN_INPUTS") or "{}") or {})
    try:
        text = Path(manifest_path).read_text() if manifest_path and Path(manifest_path).exists() else None
        manifest = Manifest.read(text)
        images = plan_images(manifest, own_image())
        day = dt.datetime.now(dt.timezone.utc).date().isoformat() if audit else None
        planned, jobs, matrices, uses = make_plan(workflow, doc, manifest, day, rev, images, context)
        trace = traced(planned, manifest, doc, day)
    except Exception as err:  # noqa: BLE001 -- a plan that fails runs everything, and says why
        failed = f"{type(err).__name__}: {err}"
        planned, jobs, trace = [], every, []
        try:
            for u in units(workflow, doc, parts_reader(checkout_at(ROOT, rev))):
                if u.dynamic:
                    matrices.setdefault(u.job, []).append(u.matrix[0][1])
        except Exception:  # noqa: BLE001 -- then a dynamic matrix has no row, and its job fails
            pass
    spent = time.monotonic() - started
    phases = ", ".join(f"{k} {v:.1f}" for k, v in SPENT.items())
    import_report = sys.modules.get("lane_digest")
    doc_out = plan_doc(planned, workflow, run, commit, images, uses, context, jobs, matrices, failed)
    doc_out["seconds"] = round(spent, 1)
    out.mkdir(parents=True, exist_ok=True)
    (out / "lane-plan.json").write_text(json.dumps(doc_out, indent=1, sort_keys=True) + "\n")
    reuse = sorted(p.unit.id for p in planned if p.reused and p.unit.lane)
    _outputs(os.environ.get("GITHUB_OUTPUT"), {"jobs": json.dumps(jobs), "reuse": json.dumps(reuse),
                                               "matrices": json.dumps(matrices),
                                               "traced": json.dumps({"judge": TRACE_JUDGE, "units": trace})})
    reused = [p for p in planned if p.reused]
    head = (f"lane-verdicts: {workflow} at {commit[:12]}: {len(planned)} unit(s), {sum(1 for p in planned if p.key)} "
            f"keyed, {len(reused)} reused, {sum(1 for p in planned if p.audit)} run again at a held key; "
            f"{len(jobs)} of {len(every)} job(s) run; the plan took {spent:.1f} s")
    lines = [head] if not failed else [f"lane-verdicts: the plan failed ({failed}): every job runs", head]
    lines.append(f"lane-verdicts: seconds by phase: {phases or 'none'}")
    if import_report is not None:
        lines.append(import_report.report())
    print("\n".join(lines))
    why: dict[str, int] = {}
    for p in planned:
        if not p.key:
            why[p.why] = why.get(p.why, 0) + 1
    table = ["", "| unit | reused from run | at commit |", "|---|---|---|"]
    table += [f"| {p.unit.id} | {p.reused.get('run')} | {str(p.reused.get('commit', ''))[:12]} |"
              for p in reused if p.reused] or ["| none | | |"]
    table += ["", "Units a pass is held for that run again, drawn for the audit or repeated:"] + \
        ([f"- {p.unit.id}: {p.why}" for p in planned if p.audit] or ["- none"])
    table += ["", "Units whose run is traced, their reads held to their key:"] + [f"- {i}" for i in trace or ["none"]]
    table += ["", f"Jobs that do not run: {', '.join(j for j in every if j not in jobs) or 'none'}"]
    table += ["", "Units with no key, which always run:"] + [f"- {n} x {w}" for w, n in sorted(why.items())]
    table += ["", "Jobs that check nothing and run when what they read runs:"] + \
        [f"- {k}: {v}" for k, v in BOOKKEEPING.items() if k.startswith(workflow + ":")]
    _summary(lines + table)
    for p in planned:
        if p.audit:
            print(f"  audited {p.unit.id}: {p.why}")
    for i in trace:
        print(f"  traced {i}")
    for p in reused:
        print(f"  reused {p.unit.id}: run {p.reused.get('run')} at {str(p.reused.get('commit', ''))[:12]}")
    if apply and repo and reused and not failed:
        try:
            gh("api", "-X", "POST", f"repos/{repo}/statuses/{commit}", "-f", "state=success",
               "-f", f"context={STATUS_CONTEXT} ({workflow})", "-f", f"description={status_text(planned)}",
               "-f", f"target_url=https://github.com/{repo}/actions/runs/{run}")
        except subprocess.CalledProcessError as err:
            print(f"lane-verdicts: the status was not set ({err.stderr.strip()}); lane-plan.json records the reuse")
    return 0


def run_seconds(jobs: list[dict]) -> dict[tuple[str, str], int]:
    """How long each step and, under the step name "", each job of a run took, of those GitHub gives
    both ends of."""
    out = {}
    for j in jobs:
        for name, x in [("", j), *((str(s["name"]), s) for s in j.get("steps") or [])]:
            if x.get("started_at") and x.get("completed_at"):
                took = _stamp_time(x["completed_at"]) - _stamp_time(x["started_at"])
                out[(j["name"], name)] = max(0, int(took.total_seconds()))
    return out


def _run_outcomes(jobs: list[dict], log_of: Callable[[int], str | None]
                  ) -> tuple[dict, dict, dict[str, tuple[str, str] | None], dict[str, tuple[str, str]], list[str]]:
    """(each step's conclusion by (job name, step name), each job's by name, the image each job ran
    on, the image each runner label of the run last ran on, and why the image of each other job
    whose log GitHub keeps was not read). `log_of` is a job's log, None where none is kept."""
    import commit_verdict

    steps = {(j["name"], s["name"]): s.get("conclusion") for j in jobs for s in j.get("steps") or []}
    concl = {j["name"]: j.get("conclusion") for j in jobs}
    images: dict[str, tuple[str, str] | None] = {}
    seen: dict[str, tuple[str, str]] = {}
    unread: list[str] = []
    for j in sorted(jobs, key=lambda j: str(j.get("started_at") or "")):
        if j.get("conclusion") in (None, "skipped") or not j.get("steps"):
            continue
        images[j["name"]] = None
        try:
            log = log_of(j["id"])
        except commit_verdict.Unreadable as why:
            unread.append(f"{j['name']}: {why}")
            continue
        if log is None:
            continue
        images[j["name"]] = job_image(log[:20000])
        if images[j["name"]] is None:
            unread.append(f"{j['name']}: its log names no image")
        labels = j.get("labels") or []
        if images[j["name"]] and len(labels) == 1:
            seen[str(labels[0])] = images[j["name"]]
    return steps, concl, images, seen, unread


def _unit_from(d: dict) -> Unit:
    return Unit(**{**d, "matrix": tuple(tuple(p) for p in d.get("matrix") or ()), "uses": tuple(d.get("uses") or ())})


def pending_runs(runs: list[dict], recorded: dict[str, dict], repo: str, limit: int = RECORD_MAX) -> list[dict]:
    """The finished runs a record has yet to read, oldest finished first, at most `limit`: a run of
    this repository on `main` by a push, the schedule or a dispatch, not recorded at its attempt.
    The record workflow's group keeps one record running and replaces a waiting one, so a record
    reads every run not yet read and not only the one whose end started it."""
    out = []
    for run in runs:
        if run.get("status") != "completed" or run.get("head_branch") != "main" \
                or run.get("event") not in ("push", "schedule", "workflow_dispatch") \
                or str((run.get("head_repository") or {}).get("full_name") or repo) != repo:
            continue
        held = recorded.get(str(run.get("id")))
        if held is not None and int(held.get("attempt") or 0) >= int(run.get("run_attempt") or 1):
            continue
        out.append(run)
    out.sort(key=lambda r: (str(r.get("updated_at") or ""), int(r.get("id") or 0)))
    return out[:limit]


class ReadRuns(NamedTuple):
    """The runs a listener has read: {run id: {attempt, at, ran}}, `at` when the run last moved and
    `ran` whether it ran a job."""
    runs: dict[str, dict]

    @staticmethod
    def load(path: Path) -> "ReadRuns":
        """The file's runs; none for a file that is absent or of another format, whose runs are
        then read again."""
        try:
            doc = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return ReadRuns({})
        if not isinstance(doc, dict) or doc.get("schema") != READ_SCHEMA:
            return ReadRuns({})
        return ReadRuns(dict(doc.get("runs") or {}))

    def plus(self, run: dict, ran: bool) -> "ReadRuns":
        return ReadRuns({**self.runs, str(run["id"]): {"attempt": int(run.get("run_attempt") or 1),
                                                       "at": str(run.get("updated_at") or ""), "ran": ran}})

    def since(self, oldest: str) -> "ReadRuns":
        """The runs that last moved at or after `oldest`, a time as GitHub writes one."""
        return ReadRuns({k: v for k, v in self.runs.items() if str(v.get("at") or "") >= oldest})

    def save(self, path: Path) -> None:
        now = dt.datetime.now(dt.timezone.utc)
        kept = self.since((now - dt.timedelta(days=READ_DAYS)).strftime("%Y-%m-%dT%H:%M:%SZ"))
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps({"schema": READ_SCHEMA, "runs": kept.runs}, sort_keys=True) + "\n",
                        encoding="utf-8")


def sound_owed(judged: ReadRuns, held: ReadRuns) -> list[str]:
    """The runs whose plan is still to be held to its rule, the one that moved longest ago first:
    each that ran a job, as read for its unjudged jobs, and not held at that attempt."""
    owed = [(str(got.get("at") or ""), int(run)) for run, got in judged.runs.items()
            if got.get("ran") and int((held.runs.get(run) or {}).get("attempt") or 0) < int(got.get("attempt") or 1)]
    return [str(run) for _, run in sorted(owed)]


def cmd_record(repo: str, run: str, attempt: int, plan_file: Path, manifest_in: str | None, out: Path) -> int:
    plan = json.loads(plan_file.read_text())
    text = Path(manifest_in).read_text() if manifest_in and Path(manifest_in).exists() else None
    new, rc = record_run(Manifest.read(text), repo, run, attempt, plan)
    out.write_text(new.text())
    return rc


def finished_runs(repo: str) -> list[dict]:
    """The finished runs of `WORKFLOWS` on main created in the last `RECORD_DAYS`."""
    since = (dt.datetime.now(dt.timezone.utc) - dt.timedelta(days=RECORD_DAYS)).date().isoformat()
    runs: list[dict] = []
    for wf in WORKFLOWS:
        got = gh("api", "--paginate", f"repos/{repo}/actions/workflows/{wf}/runs?branch=main&status=completed"
                 f"&created=%3E%3D{since}&per_page=100", "--jq", ".workflow_runs[]")
        runs += [json.loads(line) for line in got.splitlines() if line.strip()]
    return runs


def cmd_record_pending(repo: str, manifest_in: str | None, out: Path) -> int:
    """Records every finished run of `WORKFLOWS` on main of the last `RECORD_DAYS` that the
    manifest has not recorded (`pending_runs`), oldest first, each as `--record` records one; a run
    that kept no plan is recorded as read, with nothing in it."""
    text = Path(manifest_in).read_text() if manifest_in and Path(manifest_in).exists() else None
    manifest = Manifest.read(text)
    todo = pending_runs(finished_runs(repo), manifest.recorded, repo)
    rc = 0
    for run in todo:
        run_id, attempt = str(run["id"]), int(run.get("run_attempt") or 1)
        plan = _run_plan(repo, run_id)
        if plan is None:
            stamp = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
            manifest = manifest._replace(recorded={**manifest.recorded, run_id: {"attempt": attempt, "at": stamp}})
            print(f"lane-verdicts: run {run_id} kept no lane-plan artifact (it ran no job, predates the plan, or "
                  "its plan job did not run): nothing recorded")
            continue
        manifest, one = record_run(manifest, repo, run_id, attempt, plan)
        rc = rc or one
    out.write_text(manifest.text())
    print(f"lane-verdicts: {len(todo)} run(s) recorded of the last {RECORD_DAYS} day(s)"
          + (f", at most {RECORD_MAX} at a time: the next record reads the rest" if len(todo) == RECORD_MAX else ""))
    return rc


def record_run(manifest: Manifest, repo: str, run: str, attempt: int, plan: dict, ran: list[dict] | None = None,
               log_of: Callable[[int], str | None] | None = None) -> tuple[Manifest, int]:
    """The manifest after one run (`record`), with a line saying what it changed; 1 for an audit red,
    and for a job whose image was not read, since no verdict of it can be kept. `ran` and `log_of` are
    the run's jobs and their logs, asked of GitHub when not given."""
    import commit_verdict

    if plan.get("schema") != SCHEMA:
        print(f"lane-verdicts: the plan of run {run} is of schema {plan.get('schema')!r}, not {SCHEMA}: nothing recorded")
        stamp = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        return manifest._replace(recorded={**manifest.recorded, str(run): {"attempt": attempt, "at": stamp}}), 0
    listed = _run_jobs(repo, run, attempt) if ran is None else ran
    steps, jobs, images, seen, unread = _run_outcomes(
        listed,
        log_of or (lambda job: commit_verdict.job_log(repo, job)))
    uses = plan.get("uses") or {}
    context = plan.get("context") or {}

    def rekey(u: dict) -> tuple[str, dict] | None:
        ran = images.get(u["job_name"])
        if not ran or not u.get("digest"):
            return None
        unit = _unit_from(u["unit"])
        image = {"label": unit.runs_on, "series": ran[0], "version": ran[1]}
        return hosted_key(u["digest"], unit, image, uses, context), image

    new, reds = record(manifest, plan, steps, jobs, run, attempt, dt.datetime.now(dt.timezone.utc), rekey, seen,
                       run_seconds(listed))
    added = [k for k in new.entries if new.entries[k] != manifest.entries.get(k) and new.entries[k].get("run") == run]
    passes = sum(1 for k in added if new.entries[k].get("verdict") == PASS)
    print(f"lane-verdicts: run {run} attempt {attempt} ({plan.get('workflow')}): {passes} pass(es) and "
          f"{len(added) - passes} red(s) recorded, "
          f"{len(manifest.entries) - len(set(manifest.entries) & set(new.entries))} dropped, {len(new.entries)} held, "
          f"{len(new.distrusted)} key(s) distrusted; the image of {sum(1 for i in images.values() if i)} of "
          f"{len(images)} job(s) that ran was read, {len(unread)} not")
    for line in reds:
        print(f"::error::{line}")
    for line in unread:
        print(f"::error::run {run}: no verdict is kept of the job {line}")
    return new, 1 if reds or unread else 0


def product_lane_findings(docs: dict[str, dict], product_lanes: dict[str, str]) -> tuple[list[str], list[str]]:
    """(findings, notes) of each lane parted by a product (`product_lanes`, the lane to its part key):
    only the judge its product is made with lists its units, which neither a plan nor this check
    builds, so the jobs that build that judge and run the lane list and judge them, each a static
    shard of them. A job whose dynamic matrix takes such a lane's part key is a finding (its rows
    could be written only by making the product), and so is such a lane no job runs (its units
    would be judged by none); the notes name the jobs that judge each."""
    bad: list[str] = []
    notes: list[str] = []
    for lane, part_key in sorted(product_lanes.items()):
        judges: list[str] = []
        for wf, doc in sorted(docs.items()):
            for job_id, job in ((str(k), v or {}) for k, v in (doc.get("jobs") or {}).items()):
                if MATRIX_REF.fullmatch(str((job.get("env") or {}).get(part_key, "")).strip()):
                    bad.append(f"{wf} [{job_id}]: its matrix takes the parts of lane {lane} ({part_key}), which only "
                               "the judge its product is made with lists: shard the lane by a static matrix in "
                               "the jobs that build that judge")
                if any(lane in LANE.findall(str(step.get("run") or "")) for step in job.get("steps") or []
                       if isinstance(step, dict)):
                    judges.append(f"{wf} [{job_id}]")
        if judges:
            notes.append(f"lane {lane}: its units are listed by the judge its product is made with, which this "
                         f"check does not build; its rows are judged by {', '.join(judges)}")
        else:
            bad.append(f"lane {lane} is parted by a product and no job of {WORKFLOW_DIR} runs it, so its units "
                       "are judged by none")
    return bad, notes


def check_guards(docs: dict[str, dict], after: dict[str, dict[str, str]] | None = None
                 ) -> tuple[list[str], list[str]]:
    """(findings, notes): every job of a planned workflow carries the plan's job guard and needs the
    plan, no lane step may fail unseen (`continue-on-error`, whose failure the jobs API lists as a
    success, so a plan would reuse a red as a pass and a night would name none), every lane step of a
    static job carries its own step guard, every job of a lane step hands the
    plan's draw of what is traced and its matrix value on (`traced_env`), no two units share an id, and
    each wait of `after` (`AFTER_ONLY`) is on a job the waiting one needs that makes nothing
    (`BOOKKEEPING`); the notes say why each unit that cannot have a key has none."""
    after = AFTER_ONLY if after is None else after
    bad: list[str] = []
    notes: list[str] = []
    for key, waits in after.items():
        wf, _, job_id = key.partition(":")
        if wf not in docs:
            continue
        jobs = {str(k): v for k, v in (docs[wf].get("jobs") or {}).items()}
        if job_id not in jobs:
            bad.append(f"{wf} [{job_id}]: AFTER_ONLY names it, and the workflow has no such job")
            continue
        for n in waits:
            if n not in _needs(jobs[job_id]):
                bad.append(f"{wf} [{job_id}]: AFTER_ONLY says it waits for {n}, which it does not need")
            if f"{wf}:{n}" not in BOOKKEEPING:
                bad.append(f"{wf} [{job_id}]: AFTER_ONLY says it waits for {n} for a runner alone, and "
                           f"{n} is no bookkeeping job, so what it makes may be read")
    for wf, doc in docs.items():
        found = units(wf, doc, lambda job, key: ["*"])
        jobs = {str(k): v for k, v in (doc.get("jobs") or {}).items()}
        if found and PLAN_JOB not in jobs:
            bad.append(f"{wf}: it has units and no {PLAN_JOB} job")
        ids = [u.id for u in found]
        bad += [f"{wf}: two units are {i}" for i in sorted({i for i in ids if ids.count(i) > 1})]
        for job_id, job in jobs.items():
            bad += [f"{wf} [{job_id}] {s.get('name')!r}: it has continue-on-error, so a red of lane "
                    f"{lane_of(s.get('run'))} is listed and kept as a pass"
                    for s in job.get("steps") or [] if s.get("continue-on-error") and lane_of(s.get("run"))]
            if job_id == PLAN_JOB or f"{wf}:{job_id}" in UNPLANNED:
                continue
            if PLAN_JOB not in _needs(job):
                bad.append(f"{wf} [{job_id}]: it does not need the {PLAN_JOB} job")
            if JOBS_GUARD.format(job=job_id) not in str(job.get("if") or ""):
                bad.append(f"{wf} [{job_id}]: its if does not hold {JOBS_GUARD.format(job=job_id)}")
        for u in found:
            if u.unkeyed:
                notes.append(f"{wf} {u.id}: always runs: {u.unkeyed}")
            if not u.lane or u.dynamic or f"{wf}:{u.job}" in UNPLANNED:
                continue
            step = next((s for s in jobs[u.job].get("steps") or []
                         if str(s.get("name") or "") == u.name and lane_of(s.get("run")) == u.lane), None)
            if step is None or guard_of(u) not in str(step.get("if") or ""):
                bad.append(f"{wf} [{u.job}] {u.name!r}: its if does not hold {guard_of(u)}")
        for job_id in sorted({u.job for u in found if u.lane and f"{wf}:{u.job}" not in UNPLANNED}):
            env = {str(k): str(v) for k, v in (jobs[job_id].get("env") or {}).items()}
            want = traced_env(next(u for u in found if u.job == job_id))
            if {k: v for k, v in env.items() if k in (TRACED_ENV, TRACED_ROW)} != want:
                bad.append(f"{wf} [{job_id}]: its env does not hold "
                           f"{', '.join(f'{k}: {v}' for k, v in want.items())}, by which a night's traced lane is known")
        notes += [f"{k}: no unit: {v}" for k, v in BOOKKEEPING.items() if k.startswith(wf + ":")]
    return bad, notes


def traced_env(unit: Unit) -> dict[str, str]:
    """The env a unit's job hands `traced_lane.py` the plan's draw in, and its matrix value where it has one."""
    row = "/".join(f"${{{{ matrix.{k} }}}}" for k, _ in unit.matrix)
    return {TRACED_ENV: TRACED_OUTPUT, **({TRACED_ROW: row} if row else {})}


#: How a workflow calls this script, and a `${{ }}` expression that picks one of two words.
CALL = "scripts/lib/lane_verdicts.py"
EXPR = re.compile(r"\$\{\{(.*?)\}\}", re.S)
CHOICE = re.compile(r".*&&\s*'([^']*)'\s*\|\|\s*'([^']*)'\s*", re.S)
SHELL_OPS = frozenset({"||", "&&", ";", "|", "&", ">", ">>", "<", "(", ")"})
#: The plan job's outputs when its plan step wrote none: `jobs` is empty, which each job's guard reads
#: as every job (`JOBS_GUARD`), so no workflow lists its jobs twice; no lane step is reused or traced, and
#: a dynamic matrix has every row the tree gives it (`parts_reader`), as a plan reusing nothing would.
OUTPUT_DEFAULT = re.compile(r"^\$\{\{\s*steps\.plan\.outputs\.(\w+)\s*\|\|\s*'(.*)'\s*\}\}$", re.S)
#: A plan job's output that is one step's output and no fallback.
STEP_OUTPUT = re.compile(r"^\$\{\{\s*steps\.([\w-]+)\.outputs\.(\w+)\s*\}\}$")


def call_argvs(run: str) -> list[list[str]]:
    """Every argument list a step's shell text can call this script with: the words after its
    path up to the end of the command, one list per choice of each `${{ c && 'a' || 'b' }}`; any
    other expression is one word of its own."""
    import shlex

    at = run.find(CALL)
    if at < 0:
        return []
    text = run[at + len(CALL):].replace("\\\n", " ").split("\n", 1)[0]
    parts: list[list[str]] = []
    last = 0
    for m in EXPR.finditer(text):
        parts.append([text[last:m.start()]])
        choice = CHOICE.fullmatch(m.group(1))
        parts.append([choice.group(1), choice.group(2)] if choice else ["X"])
        last = m.end()
    parts.append([text[last:]])
    out = []
    for pieces in itertools.product(*parts):
        lexer = shlex.shlex("".join(pieces), posix=True, punctuation_chars=True)
        lexer.whitespace_split = True
        words = []
        for word in lexer:
            if word in SHELL_OPS:
                break
            words.append(word)
        out.append(words)
    return out


def check_calls(docs: dict[str, dict], parts: Callable[[dict, str], list[str] | None] | None = None) -> list[str]:
    """Findings: a step of any workflow whose call to this script it would refuse; a planned
    workflow whose plan job does not plan that workflow in its `plan` step, whose output `jobs` is
    not that step's alone, or whose other outputs do not fall back to no reuse, to no trace and to every
    row of each dynamic matrix (`parts`) when that step wrote none."""
    bad: list[str] = []
    for wf, doc in docs.items():
        jobs = {str(k): v for k, v in ((doc or {}).get("jobs") or {}).items()}
        for job_id, job in jobs.items():
            for step in job.get("steps") or []:
                for argv in call_argvs(str(step.get("run") or "")):
                    call = parse_call(argv)
                    if call is None:
                        bad.append(f"{wf} [{job_id}]: it calls {CALL} with {' '.join(argv)!r}, which it refuses")
        if wf not in WORKFLOWS or PLAN_JOB not in jobs:
            continue
        plan = jobs[PLAN_JOB]
        step = next((s for s in plan.get("steps") or [] if s.get("id") == "plan"), None)
        argvs = call_argvs(str((step or {}).get("run") or ""))
        if not argvs or any((parse_call(a) or ("", {}))[0] != "plan"
                            or (parse_call(a) or ("", {}))[1].get("--workflow") != wf for a in argvs):
            bad.append(f"{wf} [{PLAN_JOB}]: its step 'plan' does not plan {wf} with {CALL}")
        every = sorted(j for j in jobs if j != PLAN_JOB)
        rows = {j: instances(jobs[j] or {}, parts)[:2] for j in every}
        matrices = {j: [v for (_, v), in got] for j, (got, dynamic) in rows.items() if dynamic}
        outputs = plan.get("outputs") or {}
        own = STEP_OUTPUT.fullmatch(str(outputs.get("jobs") or "").strip())
        if own is None or own.groups() != ("plan", "jobs"):
            bad.append(f"{wf} [{PLAN_JOB}]: its output jobs is not ${{{{ steps.plan.outputs.jobs }}}}: each job's "
                       "guard reads it empty as every job")
        for name, want in (("reuse", []), ("matrices", matrices), ("traced", {})):
            m = OUTPUT_DEFAULT.fullmatch(str(outputs.get(name) or "").strip())
            try:
                got = json.loads(m.group(2)) if m and m.group(1) == name else None
            except ValueError:
                got = None
            if got != want:
                bad.append(f"{wf} [{PLAN_JOB}]: its output {name} is not ${{{{ steps.plan.outputs.{name} || "
                           f"'{json.dumps(want, separators=(',', ':'))}' }}}}")
        bad += check_plan_job(wf, plan)
        bad += check_counted(wf, jobs)
    return bad


def check_counted(wf: str, jobs: dict[str, dict]) -> list[str]:
    """Findings of a matrix the plan job counts (`COUNTED_MATRIX`): the output it reads is one of
    `counted_outputs`, and the plan job writes it from a step of its own (`${{ steps.<id>.outputs.<key> }}`)
    that runs the output's call on the commit the run judges (`--rev "$WZ_JUDGED_SHA"`), writes that
    key, and comes before the plan step: a planner that did not plan then still leaves the rows, and
    they are the rows of the commit the units are keyed at."""
    bad: list[str] = []
    plan = jobs.get(PLAN_JOB) or {}
    outputs = plan.get("outputs") or {}
    steps = [s for s in plan.get("steps") or [] if isinstance(s, dict)]
    ids = [str(s.get("id") or "") for s in steps]
    known = counted_outputs()
    for job_id, job in sorted(jobs.items()):
        name = counted_output(job or {})
        if name is None or job_id == PLAN_JOB:
            continue
        how = known.get(name)
        if how is None:
            bad.append(f"{wf} [{job_id}]: its matrix reads the plan's output {name}, which no count of "
                       f"this script's names ({', '.join(sorted(known))})")
            continue
        m = STEP_OUTPUT.fullmatch(str(outputs.get(name) or "").strip())
        if m is None:
            bad.append(f"{wf} [{PLAN_JOB}]: its output {name}, which {job_id}'s matrix reads, is not a "
                       f"step's output (${{{{ steps.<id>.outputs.<key> }}}})")
            continue
        step_id, key = m.group(1), m.group(2)
        if step_id not in ids or step_id == "plan":
            bad.append(f"{wf} [{PLAN_JOB}]: its output {name} is of step {step_id!r}, which is not a step "
                       "of its own but the planner's")
            continue
        run = str(steps[ids.index(step_id)].get("run") or "")
        if how.call not in run or f'--rev "${JUDGED_ENV}"' not in run or f"echo \"{key}=" not in run:
            bad.append(f"{wf} [{PLAN_JOB}]: its step {step_id!r} does not write {key} with "
                       f'{how.call} --rev "${JUDGED_ENV}", the rows {job_id} runs')
        if "plan" in ids and ids.index(step_id) > ids.index("plan"):
            bad.append(f"{wf} [{PLAN_JOB}]: its step {step_id!r} comes after the plan step, so a planner "
                       f"that did not plan leaves {job_id} no rows")
    return bad


def check_plan_job(wf: str, plan: dict) -> list[str]:
    """Findings of a plan job that would run a planner other than its workflow's own: each
    checkout of this repository is not at `PLANNER_REF`, or does not check its submodules out
    (cargo loads a path dependency in one: `gitlinks.py`), its env does not name the judged commit
    (`JUDGED_ENV`), no step fetches that commit before the planner runs, a call that plans
    does not name that commit by `--rev`, or no step after the plan's fails the job
    when the plan was not made (`--made`, under `!cancelled()`)."""
    bad: list[str] = []
    if str((plan.get("env") or {}).get(JUDGED_ENV, "")).strip() != JUDGED_REV:
        bad.append(f"{wf} [{PLAN_JOB}]: its env does not set {JUDGED_ENV}: {JUDGED_REV}, the commit it judges")
    steps = plan.get("steps") or []
    for step in steps:
        given = step.get("with") or {}
        if str(step.get("uses") or "").startswith("actions/checkout@") and "repository" not in given \
                and given.get("ref") != PLANNER_REF:
            bad.append(f"{wf} [{PLAN_JOB}]: it checks out {given.get('ref') or 'the ref of the run'}, not its "
                       f"planner at {PLANNER_REF}")
        if str(step.get("uses") or "").startswith("actions/checkout@") and "repository" not in given \
                and given.get("submodules") not in (True, "true", "recursive"):
            bad.append(f"{wf} [{PLAN_JOB}]: its checkout takes no submodule, and cargo cannot load a workspace "
                       "whose path dependency lies in one (gitlinks.py)")
    fetch = next((i for i, s in enumerate(steps) if JUDGED_FETCH in str(s.get("run") or "")), None)
    for i, step in enumerate(steps):
        calls = [c for c in map(parse_call, call_argvs(str(step.get("run") or "")))
                 if c is not None and c[0] == "plan"]
        if not calls:
            continue
        name = step.get("name") or step.get("id")
        if any(opts.get("--rev") != "$" + JUDGED_ENV for _, opts in calls):
            bad.append(f"{wf} [{PLAN_JOB}] {name!r}: its call of the planner does not name the judged commit "
                       f'by --rev "${JUDGED_ENV}"')
        if fetch is None or fetch > i:
            bad.append(f"{wf} [{PLAN_JOB}]: no step before {name!r} fetches the judged commit ({JUDGED_FETCH})")
    run = str(next((s.get("run") for s in steps if s.get("id") == "plan"), "") or "")
    if PLAN_RESET not in run or UNMADE_SCHEMA not in run:
        bad.append(f"{wf} [{PLAN_JOB}]: its step 'plan' does not, when the planner exits non-zero, empty the "
                   f"outputs ({PLAN_RESET}) and keep a plan of schema {UNMADE_SCHEMA}")
    keep = next((s for s in steps if str(s.get("uses") or "").startswith("actions/upload-artifact@")
                 and (s.get("with") or {}).get("name") == "lane-plan"), None)
    if keep is None or "!cancelled()" not in str(keep.get("if") or ""):
        bad.append(f"{wf} [{PLAN_JOB}]: it does not keep its lane-plan artifact whenever the run goes on "
                   "(an upload step whose if holds !cancelled())")
    planning = next((i for i, s in enumerate(steps) if s.get("id") == "plan"), len(steps))
    made = [i for i, s in enumerate(steps) if i > planning and "!cancelled()" in str(s.get("if") or "")
            and any(c is not None and c[0] == "made"
                    for c in map(parse_call, call_argvs(str(s.get("run") or ""))))]
    if not made:
        bad.append(f"{wf} [{PLAN_JOB}]: no step after its step 'plan' fails the job when the plan was not made "
                   "(lane_verdicts.py --made --plan-file, whose if holds !cancelled())")
    return bad


# -- the expressions a job's `if` and its matrix are written in ----------------------------------


class ExprError(ValueError):
    """An expression this reader cannot read, or one GitHub fails on (`fromJSON` of text that is
    no JSON): a job whose `if` fails so fails, and the check names it."""


_EXPR_TOKEN = re.compile(r"\s*(?:(?P<num>0x[0-9A-Fa-f]+|\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)|(?P<str>'(?:[^']|'')*')"
                         r"|(?P<op>&&|\|\||==|!=|<=|>=|[<>!()\[\].,*])|(?P<name>[A-Za-z_][A-Za-z0-9_-]*))")
_EXPR_WHOLE = re.compile(r"^\s*\$\{\{(.*)\}\}\s*$", re.S)
_EXPR_IN = re.compile(r"\$\{\{(.*?)\}\}", re.S)
#: The functions that read the outcome of the jobs a job needs. An `if` that calls none is read as
#: `success() && (...)`, so a red of any job it needs skips the job, and its verdict is lost.
STATUS_FUNCTIONS = ("success", "failure", "cancelled", "always")


class _Filtered(list):
    """The values an object filter (`needs.*`) gives; a property of it is that of each."""


class Scope(NamedTuple):
    """What an expression of a job reads: its contexts (`github`, `inputs`, `needs`, ...), the
    results of the jobs it needs (its status functions read them), and whether the run was cancelled."""
    contexts: dict
    results: tuple[str, ...] = ()
    cancelled: bool = False


class _Parser:
    """GitHub's expression grammar: `||` below `&&` below equality below order below `!`, then
    property, index and call; a tree of tuples `evaluate` reads lazily, as GitHub does."""

    def __init__(self, text: str) -> None:
        self.text = text
        self.toks: list[tuple[str, str]] = []
        at, end = 0, len(text.rstrip())
        while at < end:
            m = _EXPR_TOKEN.match(text, at)
            if not m or m.end() == at:
                raise ExprError(f"cannot read {text[at:at + 20]!r} of {text!r}")
            self.toks.append((str(m.lastgroup), m.group(str(m.lastgroup))))
            at = m.end()
        self.at = 0

    def peek(self) -> tuple[str, str]:
        return self.toks[self.at] if self.at < len(self.toks) else ("end", "")

    def take(self, value: str | None = None) -> tuple[str, str]:
        tok = self.peek()
        if tok[0] == "end" or (value is not None and tok[1] != value):
            raise ExprError(f"{value or 'a value'} expected at {tok[1] or 'the end'!r} of {self.text!r}")
        self.at += 1
        return tok

    def parse(self) -> tuple:
        node = self.either()
        if self.peek()[0] != "end":
            raise ExprError(f"{self.peek()[1]!r} left over in {self.text!r}")
        return node

    def _binary(self, ops: tuple[str, ...], lower: Callable[[], tuple], kind: str) -> tuple:
        node = lower()
        while self.peek()[0] == "op" and self.peek()[1] in ops:
            node = (kind, self.take()[1], node, lower())
        return node

    def either(self) -> tuple:
        return self._binary(("||",), self.both, "logic")

    def both(self) -> tuple:
        return self._binary(("&&",), self.equal, "logic")

    def equal(self) -> tuple:
        return self._binary(("==", "!="), self.order, "cmp")

    def order(self) -> tuple:
        return self._binary(("<", "<=", ">", ">="), self.unary, "cmp")

    def unary(self) -> tuple:
        if self.peek() == ("op", "!"):
            self.take()
            return ("not", self.unary())
        node = self.primary()
        while self.peek() in (("op", "."), ("op", "[")):
            if self.take()[1] == ".":
                kind, value = self.take()
                if kind == "name":
                    node = ("get", node, ("lit", value))
                elif (kind, value) == ("op", "*"):
                    node = ("star", node)
                else:
                    raise ExprError(f"a property expected after '.' in {self.text!r}")
            else:
                node = ("get", node, self.either())
                self.take("]")
        return node

    def primary(self) -> tuple:
        kind, value = self.take()
        if kind == "num":
            return ("lit", float(int(value, 16)) if value.lower().startswith("0x") else float(value))
        if kind == "str":
            return ("lit", value[1:-1].replace("''", "'"))
        if (kind, value) == ("op", "("):
            node = self.either()
            self.take(")")
            return node
        if kind == "name":
            if value in ("true", "false", "null"):
                return ("lit", {"true": True, "false": False, "null": None}[value])
            if self.peek() != ("op", "("):
                return ("ctx", value)
            self.take()
            args = []
            if self.peek() != ("op", ")"):
                args.append(self.either())
                while self.peek() == ("op", ","):
                    self.take()
                    args.append(self.either())
            self.take(")")
            return ("call", value.lower(), args)
        raise ExprError(f"{value!r} where a value was expected in {self.text!r}")


_PARSED: dict[str, tuple] = {}


def parse_expr(text: str) -> tuple:
    if text not in _PARSED:
        _PARSED[text] = _Parser(text).parse()
    return _PARSED[text]


def _kind(v: object) -> str:
    if v is None:
        return "null"
    if isinstance(v, bool):
        return "bool"
    if isinstance(v, (int, float)):
        return "num"
    return "str" if isinstance(v, str) else "obj"


def _num(v: object) -> float:
    """A value as GitHub coerces it to a number: null 0, a boolean 1 or 0, a string its number
    ('' is 0), anything else NaN."""
    kind = _kind(v)
    if kind in ("null", "bool", "num"):
        return float(v or 0)  # type: ignore[arg-type]
    if kind == "str":
        text = str(v).strip()
        try:
            return float(int(text, 16)) if text.lower().startswith("0x") else float(text or 0)
        except ValueError:
            return float("nan")
    return float("nan")


def _text(v: object) -> str:
    kind = _kind(v)
    if kind == "null":
        return ""
    if kind == "bool":
        return "true" if v else "false"
    if kind == "num":
        return str(int(v)) if float(v).is_integer() else repr(float(v))  # type: ignore[arg-type]
    if kind == "str":
        return str(v)
    return "Array" if isinstance(v, list) else "Object"


def truthy(v: object) -> bool:
    kind = _kind(v)
    if kind == "num":
        return v == v and v != 0
    if kind == "str":
        return v != ""
    return bool(v) if kind in ("null", "bool") else True


def _equal(a: object, b: object) -> bool:
    """GitHub's loose equality: strings ignore case, values of two kinds compare as numbers, an
    array or an object equals only itself."""
    ka, kb = _kind(a), _kind(b)
    if ka == kb:
        if ka == "str":
            return str(a).casefold() == str(b).casefold()
        return a is b if ka == "obj" else a == b
    if "obj" in (ka, kb):
        return False
    return _num(a) == _num(b)


def _order(op: str, a: object, b: object) -> bool:
    if _kind(a) == _kind(b) == "str":
        x: object = str(a).casefold()
        y: object = str(b).casefold()
    else:
        x, y = _num(a), _num(b)
        if x != x or y != y:
            return False
    return {"<": x < y, "<=": x <= y, ">": x > y, ">=": x >= y}[op]  # type: ignore[operator]


def _call(name: str, args: list, scope: Scope) -> object:
    arity = {"success": 0, "failure": 0, "cancelled": 0, "always": 0, "contains": 2, "startswith": 2,
             "endswith": 2, "tojson": 1, "fromjson": 1}
    if name in arity and len(args) != arity[name]:
        raise ExprError(f"{name}() takes {arity[name]} argument(s), not {len(args)}")
    if name == "success":
        return not scope.cancelled and all(r == "success" for r in scope.results)
    if name == "failure":
        return any(r == "failure" for r in scope.results)
    if name == "cancelled":
        return scope.cancelled
    if name == "always":
        return True
    if name == "contains":
        if isinstance(args[0], list):
            return any(_equal(x, args[1]) for x in args[0])
        return _text(args[1]).casefold() in _text(args[0]).casefold()
    if name == "startswith":
        return _text(args[0]).casefold().startswith(_text(args[1]).casefold())
    if name == "endswith":
        return _text(args[0]).casefold().endswith(_text(args[1]).casefold())
    if name == "format" and args:
        values = [_text(a) for a in args[1:]]

        def put(m: re.Match) -> str:
            if m.group(0) in ("{{", "}}"):
                return m.group(0)[0]
            i = int(m.group(1))
            if i >= len(values):
                raise ExprError(f"format() has no argument {i}")
            return values[i]
        return re.sub(r"\{\{|\}\}|\{(\d+)\}", put, _text(args[0]))
    if name == "join" and len(args) in (1, 2):
        sep = _text(args[1]) if len(args) == 2 else ","
        return sep.join(_text(x) for x in args[0]) if isinstance(args[0], list) else _text(args[0])
    if name == "tojson":
        return json.dumps(args[0], indent=2)
    if name == "fromjson":
        try:
            return json.loads(_text(args[0]))
        except ValueError:
            raise ExprError(f"fromJSON of {_text(args[0])!r}, which is no JSON") from None
    raise ExprError(f"the function {name}() is not read here")


def evaluate(node: tuple, scope: Scope) -> object:
    kind = node[0]
    if kind == "lit":
        return node[1]
    if kind == "ctx":
        if node[1] not in scope.contexts:
            raise ExprError(f"the context {node[1]!r} is not read here")
        return scope.contexts[node[1]]
    if kind == "get":
        base, key = evaluate(node[1], scope), evaluate(node[2], scope)
        if isinstance(base, _Filtered):
            return _Filtered(evaluate(("get", ("lit", b), ("lit", key)), scope) for b in base)
        if isinstance(base, dict):
            return next((v for k, v in base.items() if str(k).casefold() == _text(key).casefold()), None)
        if isinstance(base, list) and _kind(key) == "num":
            i = _num(key)
            return base[int(i)] if i.is_integer() and 0 <= i < len(base) else None
        return None
    if kind == "star":
        base = evaluate(node[1], scope)
        return _Filtered(base.values() if isinstance(base, dict) else base if isinstance(base, list) else [])
    if kind == "not":
        return not truthy(evaluate(node[1], scope))
    if kind == "logic":
        left = evaluate(node[2], scope)
        if node[1] == "&&":
            return evaluate(node[3], scope) if truthy(left) else left
        return left if truthy(left) else evaluate(node[3], scope)
    if kind == "cmp":
        a, b = evaluate(node[2], scope), evaluate(node[3], scope)
        if node[1] in ("==", "!="):
            return _equal(a, b) == (node[1] == "==")
        return _order(node[1], a, b)
    if kind == "call":
        return _call(node[1], [evaluate(a, scope) for a in node[2]], scope)
    raise ExprError(f"no node {kind}")


def template(value: object, scope: Scope) -> object:
    """A workflow value as GitHub fills it in: one whole `${{ }}` is its expression's value, text
    with some in it is that text with each put in."""
    if not isinstance(value, str):
        return value
    whole = _EXPR_WHOLE.match(value)
    if whole and "${{" not in whole.group(1):
        return evaluate(parse_expr(whole.group(1)), scope)
    return _EXPR_IN.sub(lambda m: _text(evaluate(parse_expr(m.group(1)), scope)), value)


def _calls_status(node: object) -> bool:
    if isinstance(node, list):
        return any(_calls_status(n) for n in node)
    if not isinstance(node, tuple):
        return False
    if node[0] == "call" and node[1] in STATUS_FUNCTIONS:
        return True
    return any(_calls_status(n) for n in node[1:])


def condition(cond: object) -> tuple:
    """A job's `if`, read as GitHub reads it: none is `success()`, and one that calls no status
    function is `success() && (...)`."""
    success = ("call", "success", [])
    if cond is None:
        return success
    if isinstance(cond, bool):
        return ("logic", "&&", success, ("lit", cond))
    text = str(cond)
    whole = _EXPR_WHOLE.match(text)
    node = parse_expr(whole.group(1) if whole else text)
    return node if _calls_status(node) else ("logic", "&&", success, node)


# -- which jobs a run runs, and which it meant to run and did not judge -----------------------------

#: The schema of the plan a plan step keeps when its planner did not plan (its fallback, which
#: `check_plan_job` holds): the run's context and why, with no unit, and every job.
UNMADE_SCHEMA = "wz-hosted-lane-plan-unmade/1"
#: The plan step's fallback when the planner exits non-zero: the outputs it may have written are
#: emptied, so every job runs by its guard and each matrix falls back to every row.
PLAN_RESET = "printf 'jobs=\\nreuse=\\nmatrices=\\ntraced=\\n' >> \"$GITHUB_OUTPUT\""
#: The context of the commit status the reading of a run's unjudged jobs sets (`cmd_unjudged`).
JUDGED_CONTEXT = "jobs judged"
#: The status `--sound` sets on the commit a run judged: `plan sound (<workflow>)`, its target the run.
SOUND_CONTEXT = "plan sound"
#: How many runs `--sound` follows from a reused unit to the run that judged it.
SOUND_HOPS = 8
#: A step's conclusions that judged the unit, and those that mask the steps after them.
STEP_JUDGED = ("success", "failure", "timed_out")
STEP_MASKS = ("failure", "timed_out", "cancelled")


def _triggers_of(doc: dict) -> dict:
    on = doc.get("on", doc.get(True))
    if isinstance(on, str):
        return {on: {}}
    if isinstance(on, list):
        return {str(e): {} for e in on}
    return {str(k): v or {} for k, v in on.items()} if isinstance(on, dict) else {}


def typed_inputs(doc: dict, given: dict | None) -> dict:
    """The `inputs` a dispatch of the workflow sees: each declared input, given or else its default,
    a boolean one as a boolean (a plan keeps them as text, `run_context`)."""
    declared = (_triggers_of(doc).get("workflow_dispatch") or {}).get("inputs") or {}
    out: dict = {}
    for name, spec in declared.items():
        spec = spec or {}
        raw = (given or {}).get(name, spec.get("default"))
        kind = spec.get("type")
        if kind == "boolean":
            out[str(name)] = raw if isinstance(raw, bool) else str(raw).strip().lower() == "true"
        elif kind == "number":
            out[str(name)] = _num(raw)
        else:
            out[str(name)] = "" if raw is None else str(raw)
    return out


def run_contexts(doc: dict, event: str | None = None) -> list[tuple[str, dict]]:
    """Each run the workflow's triggers can start (of `event` alone when given), as (a label, the
    contexts its jobs' expressions read): a dispatch once per value of each boolean and choice input."""
    out: list[tuple[str, dict]] = []
    for trigger, spec in _triggers_of(doc).items():
        if event is not None and trigger != event:
            continue
        github = {"event_name": trigger, "ref": "refs/heads/main"}
        if trigger != "workflow_dispatch":
            out.append((trigger, {"github": github, "inputs": {}, "vars": {}}))
            continue
        axes = []
        for name, ispec in ((spec or {}).get("inputs") or {}).items():
            ispec = ispec or {}
            if ispec.get("type") == "boolean":
                axes.append([(str(name), False), (str(name), True)])
            elif ispec.get("type") == "choice":
                axes.append([(str(name), o) for o in ispec.get("options") or []])
        for combo in itertools.product(*axes):
            given = dict(combo)
            label = "workflow_dispatch" + "".join(f" {k}={_text(v)}" for k, v in given.items())
            out.append((label, {"github": github, "inputs": typed_inputs(doc, given), "vars": {}}))
    return out


def job_runs(doc: dict, job_id: str, contexts: dict, plan: dict, failed: str | None = None) -> bool:
    """Whether a run of `contexts` starts the job, its plan job having ended as `plan` says
    ({result, outputs}) and every other job it needs passed, or `failed` failed. ExprError when
    its `if` cannot be read or GitHub fails it."""
    jobs = {str(k): v or {} for k, v in (doc.get("jobs") or {}).items()}
    needs = {n: plan if n == PLAN_JOB else {"result": "failure" if n == failed else "success", "outputs": {}}
             for n in _needs(jobs[job_id])}
    scope = Scope({**contexts, "needs": needs}, tuple(str(v["result"]) for v in needs.values()))
    return truthy(evaluate(condition(jobs[job_id].get("if")), scope))


def unmade_outputs(doc: dict, contexts: dict) -> dict:
    """The plan job's outputs when its plan step wrote none: each output's fallback."""
    plan = (doc.get("jobs") or {}).get(PLAN_JOB) or {}
    scope = Scope({**contexts, "steps": {"plan": {"outputs": {}}}, "needs": {}})
    return {str(k): template(v, scope) for k, v in (plan.get("outputs") or {}).items()}


def name_pattern(name: str) -> re.Pattern:
    """The names a run gives a job named `name`: each expression in it put in (GitHub leaves them
    as written in a job it skipped whole), and GitHub's `(<value>, ...)` after a matrix job's name."""
    body = ".*?".join(re.escape(p) for p in _EXPR_IN.split(name)[::2])
    return re.compile(body + r"(?: \(.*\))?", re.S)


def name_reader(doc: dict) -> Callable[[str], str | None]:
    """The job a name in a run is of: the job named so as written, else the one whose name takes it
    with the most text of its own (the most particular), else None."""
    names = [(str(k), str((v or {}).get("name") or k)) for k, v in (doc.get("jobs") or {}).items()]
    patterns = [(len(_EXPR_IN.sub("", n)), j, name_pattern(n)) for j, n in names]

    def read(name: str) -> str | None:
        exact = [j for j, n in names if n == name]
        if exact:
            return exact[0]
        hits = sorted(((size, j) for size, j, p in patterns if p.fullmatch(name)), key=lambda h: -h[0])
        return hits[0][1] if hits else None
    return read


def recorded_name(name: str) -> str:
    """The name a run records for a job instance named `name` (`JOB_NAME_MAX`)."""
    return name if len(name) <= JOB_NAME_MAX else name[:JOB_NAME_MAX - 3] + "..."


def instance_names(doc: dict, job_id: str, parts: Callable[[dict, str], list[str] | None] | None) -> list[str]:
    """The names a run gives the job: as written (a job skipped whole), and each instance's."""
    job = (doc.get("jobs") or {}).get(job_id) or {}
    rows, _, _ = instances(job, parts)
    total = len(rows) if rows else None
    return sorted({str(job.get("name") or job_id), *(job_name(_sub(job, {}, total), job_id, r) for r in rows if r)})


def check_runs(docs: dict[str, dict], parts: Callable[[dict, str], list[str] | None] | None) -> list[str]:
    """Findings of a planned workflow in which one job's outcome can leave another unrun, read by
    evaluating each job's `if` as GitHub does on each run its triggers can start. Against what the
    job's own condition says with the plan naming it, a job must run alike when the plan step
    wrote nothing, when the plan job did not pass, and when a job whose artifacts it reads failed;
    with no plan written a dynamic matrix has every row `parts` gives; and each name a run gives a
    job reads back as that job's (`name_reader`)."""
    bad: list[str] = []
    for wf, doc in docs.items():
        jobs = {str(k): v or {} for k, v in (doc.get("jobs") or {}).items()}
        if wf not in WORKFLOWS or PLAN_JOB not in jobs:
            continue
        every = sorted(j for j in jobs if j != PLAN_JOB)
        listed = {"result": "success", "outputs": {"jobs": json.dumps(every), "reuse": "[]"}}
        for label, contexts in run_contexts(doc):
            try:
                unmade = unmade_outputs(doc, contexts)
            except ExprError as err:
                bad.append(f"{wf} [{PLAN_JOB}] ({label}): its outputs cannot be read: {err}")
                continue
            for j in every:
                if f"{wf}:{j}" in UNPLANNED:
                    continue
                try:
                    meant = job_runs(doc, j, contexts, listed)
                except ExprError as err:
                    bad.append(f"{wf} [{j}] ({label}): its if cannot be read: {err}")
                    continue
                cases = [("a plan step that wrote nothing", {"result": "success", "outputs": unmade}, None),
                         ("a plan job that did not pass", {"result": "failure", "outputs": {}}, None)]
                cases += [(f"a red of {n}, whose artifacts it reads,", listed, n)
                          for n in _needs(jobs[j]) if n != PLAN_JOB]
                for why, plan, failed in cases:
                    try:
                        ran = job_runs(doc, j, contexts, plan, failed)
                    except ExprError as err:
                        bad.append(f"{wf} [{j}] ({label}): after {why} its if fails: {err}")
                        continue
                    if ran != meant:
                        bad.append(f"{wf} [{j}] ({label}): {why} {'skips' if meant else 'runs'} it, which its "
                                   f"own condition {'runs' if meant else 'skips'}: its verdict is lost")
            for j in every:
                matrix = (jobs[j].get("strategy") or {}).get("matrix")
                rows, dynamic, _ = instances(jobs[j], parts)
                if not dynamic or not isinstance(matrix, dict):
                    continue
                (key, value), = matrix.items()
                plan_need = {PLAN_JOB: {"result": "success", "outputs": unmade}}
                try:
                    got = template(value, Scope({**contexts, "needs": plan_need}))
                except ExprError as err:
                    got = f"no row ({err})"
                want = [v for (_, v), in rows]
                if not isinstance(got, list) or [_text(g) for g in got] != want:
                    bad.append(f"{wf} [{j}] ({label}): a plan that cannot be made gives its matrix {key} "
                               f"{got!r}, not every row {want}")
        read = name_reader(doc)
        for j in every:
            for name in instance_names(doc, j, parts):
                kept = recorded_name(name)
                if kept != name:
                    bad.append(f"{wf} [{j}]: a run records the job named {name!r} cut to {JOB_NAME_MAX} "
                               f"characters, as {kept!r}, which reads as {read(kept)!r}: name it in at "
                               f"most {JOB_NAME_MAX}")
                elif read(name) != j:
                    bad.append(f"{wf} [{j}]: a run's job named {name!r} reads as {read(name)!r}, not as {j}")
    return list(dict.fromkeys(bad))


#: The contexts a step's `if` reads that no reading of its workflow gives a value: the runner's, an instance's.
_OF_THE_INSTANCE = re.compile(r"\b(?:env|matrix|runner)\.")


def check_makers(docs: dict[str, dict]) -> list[str]:
    """Findings of a planned workflow whose job takes an artifact no job of the same run is sure to have made: a
    step of `actions/download-artifact` names an artifact (of its own run) that a job it needs uploads, and on
    each run the workflow's triggers can start the maker's own condition runs it where the taker's runs the taker
    (`run_contexts`; the plan runs what a running job needs, unless the event leaves that out). A step whose `if`
    turns on the runner or the instance says itself when it takes one, and is not held."""
    bad: list[str] = []
    for wf, doc in docs.items():
        jobs = {str(k): v or {} for k, v in (doc.get("jobs") or {}).items()}
        if wf not in WORKFLOWS or PLAN_JOB not in jobs:
            continue
        listed = {"result": "success", "outputs": {"jobs": json.dumps(sorted(set(jobs) - {PLAN_JOB})), "reuse": "[]"}}

        def named(job: dict, action: str) -> list[tuple[str, dict]]:
            return [(str((s.get("with") or {}).get("name") or ""), s) for s in job.get("steps") or []
                    if str(s.get("uses") or "").startswith(f"actions/{action}-artifact@")]

        makers: dict[str, list[str]] = {}
        for j, job in jobs.items():
            for name, _ in named(job, "upload"):
                makers.setdefault(name, []).append(j)
        for j, job in jobs.items():
            for name, step in named(job, "download"):
                if (step.get("with") or {}).get("run-id") or name not in makers or j in makers[name]:
                    continue
                made = [m for m in makers[name] if m in _needs(job)]
                if not made:
                    bad.append(f"{wf} [{j}]: it takes the artifact {name}, and needs no job that makes it "
                               f"({', '.join(makers[name])})")
                    continue
                if _OF_THE_INSTANCE.search(str(step.get("if") or "")):
                    continue
                for label, contexts in run_contexts(doc):
                    try:
                        lost = job_runs(doc, j, contexts, listed) and not any(
                            m == PLAN_JOB or job_runs(doc, m, contexts, listed) for m in made)
                    except ExprError:
                        continue  # `check_runs` names an `if` that cannot be read
                    if lost:
                        bad.append(f"{wf} [{j}] ({label}): it takes the artifact {name} of {', '.join(made)}, which "
                                   "that run leaves out, so it can judge nothing there")
                        break
    return bad


def unjudged(doc: dict, plan: dict | None, event: str, jobs: list[dict], workflow: str = "",
             after: dict[str, dict[str, str]] | None = None) -> list[str]:
    """The jobs of a run its plan meant to run that judged nothing: each skipped or missing from
    the run, and each red after a job whose artifacts it reads did not pass. `plan` is the run's
    `lane-plan.json`; with none kept, a job meant to run on only some of the runs `event` can start
    is named too, since which of them this was is not known. `jobs` are the run's jobs as the API
    lists them (`name`, `conclusion`). A job the workflow's file name `workflow` and `after`
    (`AFTER_ONLY`) say a job waits for only to run after it is none whose artifacts it reads."""
    after = AFTER_ONLY if after is None else after
    ids = {str(k): v or {} for k, v in (doc.get("jobs") or {}).items()}
    every = sorted(j for j in ids if j != PLAN_JOB)
    context = (plan or {}).get("context") or {}
    named = (plan or {}).get("jobs")
    listed = {"result": "success", "outputs": {"jobs": json.dumps(named if isinstance(named, list) else every),
                                               "reuse": "[]"}}
    if plan is not None:
        ran = str(context.get("event") or event)
        inputs = typed_inputs(doc, context.get("inputs") or {}) if ran == "workflow_dispatch" else {}
        runs = [{"github": {"event_name": ran, "ref": "refs/heads/main"}, "inputs": inputs, "vars": {}}]
    else:
        runs = [c for _, c in run_contexts(doc, event)] or [{"github": {"event_name": event}, "inputs": {}, "vars": {}}]
    read = name_reader(doc)
    seen: dict[str, list[tuple[str, str]]] = {}
    for job in jobs:
        j = read(str(job.get("name")))
        if j is not None:
            seen.setdefault(j, []).append((str(job.get("name")), str(job.get("conclusion"))))
    out: list[str] = []
    for j in every:
        meant = []
        for contexts in runs:
            try:
                meant.append(job_runs(doc, j, contexts, listed))
            except ExprError:
                meant.append(True)
        if not any(meant):
            continue
        if plan is None:
            why = ("the run kept no plan, and its workflow runs it on every run of its event" if all(meant)
                   else "the run kept no plan to say whether it was to run")
        else:
            why = "its plan meant it to run"
        if not seen.get(j):
            out.append(f"unjudged: {j}: the run has no job of it, and {why}")
        for name, concl in seen.get(j, []):
            if concl == "skipped":
                out.append(f"unjudged: {j} ({name}): skipped, and {why}")
                continue
            if concl not in ("failure", "cancelled", "timed_out"):
                continue
            waits = after.get(f"{workflow}:{j}", {})
            lost = [f"{n} {'/'.join(sorted({c for _, c in seen[n]})) if seen.get(n) else 'not in the run'}"
                    for n in _needs(ids[j])
                    if n != PLAN_JOB and n not in waits
                    and (not seen.get(n) or any(c != "success" for _, c in seen[n]))]
            if lost:
                out.append(f"no verdict: {j} ({name}): {concl} after a job whose artifacts it reads did not pass "
                           f"({', '.join(lost)})")
    return out


def _run_jobs(repo: str, run: str, attempt: int) -> list[dict]:
    jobs: list[dict] = []
    page = 1
    while True:
        got = json.loads(gh("api", f"repos/{repo}/actions/runs/{run}/attempts/{attempt}/jobs?per_page=100&page={page}"))
        jobs.extend(got.get("jobs") or [])
        if len(got.get("jobs") or []) < 100:
            break
        page += 1
    return jobs


def _run_plan(repo: str, run: str) -> dict | None:
    """The plan a run kept (its `lane-plan` artifact), or None."""
    import tempfile

    with tempfile.TemporaryDirectory(prefix="lane-verdicts-plan-") as tmp:
        try:
            gh("run", "download", run, "--repo", repo, "--name", "lane-plan", "--dir", tmp)
            return json.loads((Path(tmp) / "lane-plan.json").read_text())
        except (subprocess.CalledProcessError, OSError, ValueError):
            return None


def plan_unmade(plan: dict | None) -> str:
    """Why a kept plan was not made (its `failed`, or a plan of `UNMADE_SCHEMA`), or "" for one made."""
    if not isinstance(plan, dict):
        return "no plan was kept"
    if plan.get("failed"):
        return str(plan["failed"])
    return "the planner did not plan" if plan.get("schema") == UNMADE_SCHEMA else ""


def cmd_made(plan_file: Path) -> int:
    """`--made`: 1, with an error a run shows, when the plan the plan job kept was not made: the run
    then ran every job and reused nothing, which no other red says."""
    try:
        plan = json.loads(plan_file.read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        plan, why = None, f"the plan cannot be read: {err}"
    else:
        why = plan_unmade(plan)
    if why:
        print(f"::error title=lane reuse plan::the run was not planned ({why}): every job runs and nothing is reused")
        return 1
    units = plan.get("units") or []
    print(f"lane-verdicts: the run was planned: {len(units)} unit(s), {sum(1 for u in units if u.get('reused'))} reused")
    return 0


def cmd_unjudged(repo: str, run: str, attempt: int | None, plan_file: Path | None, apply: bool) -> int:
    """Names each job of a run its plan meant to run that judged nothing (`unjudged`), reading the
    run's own workflow file, plan and jobs; with `apply`, sets the status `JUDGED_CONTEXT` on the
    commit the run judged. Exit 1 when it names one."""
    info = json.loads(gh("api", f"repos/{repo}/actions/runs/{run}"))
    return 1 if read_unjudged(repo, info, attempt, plan_file, apply).found else 0


class Reading(NamedTuple):
    """What reading one finished run came to."""
    ran: bool
    #: How many findings it has.
    found: int
    #: Whether nothing is left to do of it: its status was set, or none was to be.
    settled: bool


def _set_status(repo: str, commit: str, context: str, found: int, said: str, run: str) -> bool:
    """Sets the status of a run's reading on the commit it judged; False, said, when refused."""
    try:
        gh("api", "-X", "POST", f"repos/{repo}/statuses/{commit}", "-f", f"state={'failure' if found else 'success'}",
           "-f", f"context={context}", "-f", f"description={said[:STATUS_DESCRIPTION_MAX]}",
           "-f", f"target_url=https://github.com/{repo}/actions/runs/{run}")
    except subprocess.CalledProcessError as err:
        print(f"lane-verdicts: the status was not set ({str(err.stderr or '').strip()})")
        return False
    return True


def read_unjudged(repo: str, info: dict, attempt: int | None, plan_file: Path | None, apply: bool) -> Reading:
    """`cmd_unjudged` of the run `info`, as the API gives a run."""
    import base64

    import yaml

    run = str(info["id"])
    path = str(info.get("path") or "").split("@", 1)[0]
    workflow = Path(path).name
    jobs = _run_jobs(repo, run, attempt or int(info.get("run_attempt") or 1))
    if replaced(info, jobs):
        print(f"lane-verdicts: run {run} ({workflow}) was replaced while it waited and ran no job: it meant "
              "to judge nothing, and its commits are judged by the run that ran after it")
        return Reading(False, 0, True)
    got = json.loads(gh("api", f"repos/{repo}/contents/{path}?ref={info['head_sha']}"))
    doc = yaml.safe_load(base64.b64decode(got["content"])) or {}
    plan = json.loads(plan_file.read_text()) if plan_file else _run_plan(repo, run)
    lines = unjudged(doc, plan, str(info.get("event") or ""), jobs, workflow)
    commit = str((plan or {}).get("commit") or info["head_sha"])
    kept = "no plan" if plan is None else ("a plan its planner did not make" if plan.get("failed") else "its plan")
    for line in lines:
        print(line)
    print(f"lane-verdicts: run {run} ({workflow}) at {commit[:12]}, read with {kept}: {len(lines)} job(s) "
          "it meant to run judged nothing")
    said = (f"{len(lines)} job(s) meant to run judged nothing" if lines
            else "every job its plan meant to run gave a verdict")
    settled = not apply or _set_status(repo, commit, f"{JUDGED_CONTEXT} ({workflow})", len(lines), said, run)
    return Reading(True, len(lines), settled)


def read_each(runs: list[dict], record: ReadRuns, read: Callable[[dict], Reading]) -> tuple[ReadRuns, int]:
    """`read` of each run, and the record with those it settled; 1 when a run has a finding, was
    not read or was not settled. One run's failure leaves it unread and the rest are read."""
    rc = 0
    for run in runs:
        try:
            got = read(run)
        except (subprocess.CalledProcessError, KeyError, ValueError) as err:
            print(f"lane-verdicts: run {run.get('id')} could not be read, and the next reading asks it again: "
                  f"{str(getattr(err, 'stderr', '') or err).strip()}")
            rc = 1
            continue
        if got.found or not got.settled:
            rc = 1
        if got.settled:
            record = record.plus(run, got.ran)
    return record, rc


def cmd_unjudged_pending(repo: str, record_file: Path, apply: bool) -> int:
    """`read_unjudged` of every finished run `record_file` does not hold, oldest first, which is
    then written to it."""
    import yaml

    def read(run: dict) -> Reading:
        try:
            return read_unjudged(repo, run, None, None, apply)
        except yaml.YAMLError as err:
            raise ValueError(f"its workflow file: {err}") from err

    record = ReadRuns.load(record_file)
    todo = pending_runs(finished_runs(repo), record.runs, repo, UNJUDGED_MAX)
    record, rc = read_each(todo, record, read)
    record.save(record_file)
    print(f"lane-verdicts: {len(todo)} run(s) read for what they judged nothing of"
          + (f", at most {UNJUDGED_MAX} at a time: the next reading takes the rest" if len(todo) == UNJUDGED_MAX
             else ""))
    return rc


def _outcome(jobs: list[dict], unit: dict) -> str:
    """A unit's conclusion in a run's jobs: its lane step's, or its job's for a job unit; "not run"
    when the run has no such job or step."""
    job = next((j for j in jobs if str(j.get("name")) == str(unit.get("job_name"))), None)
    if job is None:
        return "not run"
    if not unit.get("lane"):
        return str(job.get("conclusion") or "not run")
    step = next((s for s in job.get("steps") or [] if str(s.get("name")) == str(unit.get("name"))), None)
    return str(step.get("conclusion") or "not run") if step else "not run"


Source = Callable[[str], "tuple[dict, list[dict]] | None"]
Prints = Callable[[str, str, str], "str | None"]


def soundness(plan: dict | None, jobs: list[dict], source: Source, prints: Prints | None = None,
              hops: int = SOUND_HOPS) -> tuple[list[str], list[str]]:
    """(the violations, the notes) of a finished run's plan against its rule (module docstring,
    "--sound"): `jobs` the run's jobs with their steps, `source(run)` another run's (plan, jobs) or
    None when it cannot be read, `prints(commit, workflow, unit id)` a unit's fingerprint at a commit
    (None: not read; raising: not read, said)."""
    why = plan_unmade(plan)
    if why:
        return [], [f"P1: the plan was not made ({why}): every job ran and nothing was reused"]
    assert plan is not None
    workflow, commit = str(plan.get("workflow") or ""), str(plan.get("commit") or "")
    bad: list[str] = []
    notes: list[str] = []
    for u in plan.get("units") or []:
        uid = str(u.get("id"))
        held = u.get("reused")
        if not held:
            job = next((j for j in jobs if str(j.get("name")) == str(u.get("job_name"))), None)
            if job is None or job.get("conclusion") in (None, "skipped", "cancelled") or not u.get("lane"):
                continue
            steps = list(job.get("steps") or [])
            at = next((i for i, s in enumerate(steps) if str(s.get("name")) == str(u.get("name"))), None)
            got = str(steps[at].get("conclusion")) if at is not None else "not run"
            if got in STEP_JUDGED:
                continue
            masked = [str(s.get("name")) for s in steps[:at if at is not None else len(steps)]
                      if s.get("conclusion") in STEP_MASKS]
            if masked:
                notes.append(f"P4: {uid}: {got}, masked by the step {masked[0]!r} before it")
            else:
                bad.append(f"P4: {uid}: its job ran and its step gave no verdict ({got}), and the plan did not "
                           "reuse it")
            continue
        run, key, final = str(held.get("run")), u.get("key"), None
        for _ in range(hops):
            got_run = source(run)
            if got_run is None:
                bad.append(f"P2: {uid}: its source run {run} cannot be read, so no pass of it is shown")
                break
            splan, sjobs = got_run
            su = next((x for x in (splan or {}).get("units") or [] if str(x.get("id")) == uid), None)
            if su is None:
                bad.append(f"P2: {uid}: run {run}, whose pass it reused, planned no such unit")
                break
            if su.get("key") != key:
                bad.append(f"P2: {uid}: run {run} planned it under another key ({str(su.get('key'))[:12]}, not "
                           f"{str(key)[:12]})")
                break
            if su.get("reused"):
                run = str(su["reused"].get("run"))
                continue
            outcome = _outcome(sjobs, su)
            if outcome != "success":
                bad.append(f"P2: {uid}: run {run}, whose pass it reused, judged it {outcome}")
            else:
                final = (run, str(splan.get("commit") or ""))
            break
        else:
            bad.append(f"P2: {uid}: no run within {hops} reuses of it judged it")
        if final is None or prints is None:
            continue
        try:
            here, there = prints(commit, workflow, uid), prints(final[1], workflow, uid)
        except Exception as err:  # noqa: BLE001 -- a fingerprint not read is said, not judged
            notes.append(f"P3: {uid}: its fingerprint was not read: {type(err).__name__}: {err}")
            continue
        if here is None or there is None:
            notes.append(f"P3: {uid}: it has no fingerprint at {commit[:12] if here is None else final[1][:12]}")
        elif here != there:
            bad.append(f"P3: {uid}: its inputs at {commit[:12]} are not those run {final[0]} passed at "
                       f"{final[1][:12]}, and the plan reused that pass")
    return bad, notes


def cmd_sound(repo: str, run: str, attempt: int | None, apply: bool) -> int:
    """`--sound`: `soundness` of a finished run, read through the API; with `apply`, the status
    `SOUND_CONTEXT` on the commit it judged. Exit 1 when it finds a violation."""
    fetch = _kept_fetch()
    return 1 if read_sound(repo, _run_info(fetch, repo, run), attempt, apply, fetch).found else 0


def _kept_fetch() -> Callable[[str], bytes]:
    import commit_verdict
    import plan_store

    return commit_verdict.KeptFetch(commit_verdict.gh_fetch,
                                    plan_store.store(commit_verdict.API_STORE, checkout=ROOT))


def _run_info(fetch: Callable[[str], bytes], repo: str, run: str) -> dict:
    return json.loads(fetch(f"repos/{repo}/actions/runs/{run}"))


def with_commits(prints: Prints, held: Callable[[str], bool], fetch: Callable[[str], None]) -> Prints:
    """`prints`, each commit it reads fetched first when the clone does not hold it."""
    import functools

    @functools.lru_cache(maxsize=None)
    def have(commit: str) -> None:
        if not held(commit):
            fetch(commit)

    def read(commit: str, workflow: str, uid: str) -> str | None:
        have(commit)
        return prints(commit, workflow, uid)
    return read


def _holds(commit: str) -> bool:
    return subprocess.run(["git", "-C", str(ROOT), "cat-file", "-e", f"{commit}^{{commit}}"],
                          capture_output=True, check=False).returncode == 0


def _fetch_commit(commit: str) -> None:
    """Fetches one commit's tree into the clone: one commit deep in a shallow clone, and with its
    history in a whole one, which a depth would cut short."""
    shallow = git(ROOT, "rev-parse", "--is-shallow-repository").strip() == "true"
    git(ROOT, "fetch", "--quiet", "--refmap=", "--no-tags", "--no-write-fetch-head",
        *(["--depth=1"] if shallow else []), "origin", commit)


def read_sound(repo: str, info: dict, attempt: int | None, apply: bool, fetch: Callable[[str], bytes]) -> Reading:
    """`cmd_sound` of the run `info`, as the API gives a run."""
    import commit_verdict

    run = str(info["id"])
    workflow = Path(str(info.get("path") or "").split("@", 1)[0]).name
    jobs = _run_jobs(repo, run, attempt or int(info.get("run_attempt") or 1))
    if replaced(info, jobs):
        print(f"lane-verdicts: run {run} ({workflow}) was replaced while it waited and ran no job: no plan to hold")
        return Reading(False, 0, True)
    plan = commit_verdict.read_plan(fetch, repo, int(run))

    def source(other: str) -> tuple[dict, list[dict]] | None:
        try:
            return (commit_verdict.read_plan(fetch, repo, int(other)) or {},
                    commit_verdict.read_jobs(fetch, repo, int(other)))
        except (commit_verdict.Unreadable, ValueError):
            return None

    prints = commit_verdict.local_prints(ROOT, commit_verdict.git_show(ROOT))
    try:
        bad, notes = soundness(plan, jobs, source, with_commits(prints, _holds, _fetch_commit))
    finally:
        prints.keep()
    commit = str((plan or {}).get("commit") or info["head_sha"])
    for line in bad + notes:
        print(line)
    reused = sum(1 for u in (plan or {}).get("units") or [] if u.get("reused"))
    said = (f"{len(bad)} unit(s) against the plan's rule" if bad
            else f"{reused} reused unit(s) held passes at unmoved inputs; the rest ran")
    print(f"lane-verdicts: run {run} ({workflow}) at {commit[:12]}: {said}")
    settled = not apply or _set_status(repo, commit, f"{SOUND_CONTEXT} ({workflow})", len(bad), said, run)
    return Reading(True, len(bad), settled)


def cmd_sound_pending(repo: str, judged_file: Path, held_file: Path, apply: bool) -> int:
    """`read_sound` of each run `sound_owed` names, which is then written to `held_file`."""
    import commit_verdict

    held = ReadRuns.load(held_file)
    owed = sound_owed(ReadRuns.load(judged_file), held)
    fetch = _kept_fetch()

    def read(run: dict) -> Reading:
        try:
            return read_sound(repo, run, None, apply, fetch)
        except commit_verdict.Unreadable as err:
            raise ValueError(str(err)) from err

    infos: list[dict] = []
    rc = 0
    for run in owed[:SOUND_MAX]:
        try:
            infos.append(_run_info(fetch, repo, run))
        except (commit_verdict.Unreadable, ValueError) as err:
            print(f"lane-verdicts: run {run} could not be read, and the next reading asks it again: {err}")
            rc = 1
    held, found = read_each(infos, held, read)
    held.save(held_file)
    print(f"lane-verdicts: {len(infos)} run(s) held to their plan's rule, {max(len(owed) - SOUND_MAX, 0)} left")
    return rc or found


def replaced(info: dict, jobs: list[dict]) -> bool:
    """Whether a run ended cancelled with no job: a pending run a newer one replaced in its
    concurrency group, which meant to run nothing. A run cancelled after a job started (a job's
    timeout, a manual cancel) ran, and its jobs are read as any run's."""
    return info.get("conclusion") == "cancelled" and not jobs


def listed_here(only: set[str]) -> list[dict]:
    """The units of the parted lanes `only` names, listed from this checkout as the planner lists them
    and none analysed: a check of the workflows asks which parts there are, not what each reads."""
    import runci_plan

    return [{"id": f"{lane}:{part}"} for lane in sorted(only)
            for part in runci_plan.read_parts(lane, runci_plan.PARTED_LANES[lane][1])]


def cmd_check() -> int:
    import yaml

    os.chdir(ROOT)  # where a lister is run

    docs = load_docs(ROOT)
    bad, notes = check_guards(docs)
    callers = dict(docs)
    for path in sorted((ROOT / WORKFLOW_DIR).glob("*.yml")):
        if path.name not in callers:
            callers[path.name] = yaml.safe_load(path.read_text())
    import runci_plan

    judged, judged_by = product_lane_findings(
        callers, {lane: runci_plan.PARTED_LANES[lane][0] for lane in runci_plan.PRODUCT_PARTED})
    bad += judged
    notes += judged_by
    parts = parts_reader(checkout_at(ROOT, "HEAD")._replace(lanes=listed_here))
    try:
        bad += check_calls(callers, parts)
        bad += check_runs(docs, parts)
        bad += check_makers(docs)
    except ValueError as err:
        bad.append(f"the parts of a dynamic matrix cannot be listed: {err}")
    bad += check_selecting(docs)
    for line in notes:
        print(f"  {line}")
    for line in bad:
        print(f"lane-verdicts: FAIL -- {line}")
    print(f"lane-verdicts: {len(bad)} finding(s)")
    return 1 if bad else 0


def check_selecting(docs: dict[str, dict]) -> list[str]:
    """Findings of a `SELECTING` input read anywhere but where it chooses jobs: a job's `if`, the
    plan job (which chooses the units), and the run's name and concurrency group. A job that read
    one in a step, its env, its matrix or its name could do on a change run what it does not on the
    night, and `key_context` would hand the one's pass to the other."""
    bad: list[str] = []
    for wf, doc in sorted(docs.items()):
        for name, job in (doc.get("jobs") or {}).items():
            if str(name) == PLAN_JOB:
                continue
            rest = {k: v for k, v in (job or {}).items() if k != "if"}
            text = json.dumps(rest, sort_keys=True, default=str)
            for word in SELECTING:
                if re.search(rf"\binputs\.{word}\b|inputs\[['\"]{word}['\"]\]", text):
                    bad.append(f"{wf} [{name}]: it reads `inputs.{word}` outside its `if`, so a change run's "
                               "verdict of it is not the night's, which one key holds")
    return bad


#: Which jobs of a workflow a night runs: ci.yml's are those whose if names the night or no event.
NIGHT_RUN = "(github.event_name == 'workflow_dispatch' && inputs.night)"
PUSH_RUN = "(github.event_name != 'workflow_dispatch' || !inputs.night)"


def night_jobs(workflow: str, doc: dict) -> list[str]:
    out = []
    for k, v in (doc.get("jobs") or {}).items():
        cond = str(v.get("if") or "")
        if workflow == "ci.yml" and (PUSH_RUN in cond or "github.event_name == 'push'" in cond) and NIGHT_RUN not in cond:
            continue
        if str(k) != PLAN_JOB:
            out.append(str(k))
    return out


def cmd_simulate(bases: str, head: str) -> int:
    """What the next night of each workflow runs at `head` had every unit passed at its base, with
    the image and the actions held: (jobs that run, the night's jobs) and (runners, the night's
    runners). `bases` is one commit for every workflow or `<workflow>=<commit>,...`.

    No tree but `head` is planned: a base's own plan was its run's, made by its own planner, and a
    planner of another tree may refuse it. A lane step passed at its base when each unit of
    `head`'s that it runs has the same digest there, read as the landing queue compares two trees
    (`lane_digest.digest` of the base with `head`'s declaration); a unit the base cannot be read
    for moved. A job unit passed when the tree but the ledger is the same."""
    import lane_digest
    import runci_plan

    docs = load_docs(ROOT)
    pairs = dict(p.split("=", 1) for p in bases.split(",")) if "=" in bases else dict.fromkeys(WORKFLOWS, bases)
    head = git(ROOT, "rev-parse", head).strip()
    head_tree = tree_digest(git(ROOT, "ls-tree", "-r", head))
    total = [0, 0, 0, 0]

    def reader(channel: str | None) -> dict:
        return {"channel": str(channel)}

    def moved(base: str, unit: str) -> bool:
        try:
            before = lane_digest.digest(ROOT, base, unit, env_reader=reader, decls_from=head)
        except lane_digest.DigestError:
            return True
        return before != lane_digest.digest(ROOT, head, unit, env_reader=reader)

    for wf in WORKFLOWS:
        doc = docs.get(wf)
        base = pairs.get(wf)
        if not doc or not base:
            continue
        base = git(ROOT, "rev-parse", base).strip()
        night = night_jobs(wf, doc)
        parts = parts_reader(checkout_at(ROOT, head))
        found = units(wf, doc, parts)
        images = {u.runs_on: {"label": u.runs_on, "series": "held", "version": "held"} for u in found}
        held_uses = {u: u for unit in found for u in unit.uses}
        context = run_context("workflow_dispatch", {"night": "True"} if wf == "ci.yml" else {})
        started = time.monotonic()
        before, _, _, _ = make_plan(wf, doc, Manifest({}, frozenset()), None, head, images, context, held_uses)
        wanted = {p.unit.lane for p in before if p.key and p.unit.lane}
        lanes = {u["id"]: u for u in lane_digest.lanes(ROOT, head, only=wanted)} if wanted else {}
        same_tree = tree_digest(git(ROOT, "ls-tree", "-r", base)) == head_tree
        held: dict[str, dict] = {}
        for p in before:
            if not p.key:
                continue
            ran = units_of(p.unit, lanes, runci_plan.PARTED_LANES) if p.unit.lane else []
            if (not any(moved(base, u) for u in ran)) if p.unit.lane else same_tree:
                held[p.key] = {"run": "base", "commit": base}
        planned, jobs, matrices, _ = make_plan(wf, doc, Manifest(held, frozenset()), None, head, images, context,
                                               held_uses)
        spent = time.monotonic() - started
        ran_jobs = [j for j in jobs if j in night]
        runners_all = sum(len(instances(doc["jobs"][j], parts)[0]) or 1 for j in night)
        runners = 0
        for j in ran_jobs:
            rows = instances(doc["jobs"][j], parts)[0]
            runners += len(matrices[j]) if j in matrices else (len(rows) or 1)
        keyed = sum(1 for p in planned if p.key)
        reused = sum(1 for p in planned if p.reused)
        print(f"{wf}: {len(ran_jobs)} of {len(night)} job(s), {runners} of {runners_all} runner(s); units "
              f"{reused} reused of {keyed} keyed of {len(planned)}; {spent:.0f} s")
        for j in ran_jobs:
            why = sorted({p.why for p in planned if p.unit.job == j and not p.reused})
            print(f"    runs {j}: {'; '.join(why)}")
        total = [total[0] + len(ran_jobs), total[1] + len(night), total[2] + runners, total[3] + runners_all]
    print(f"all four: {total[0]} of {total[1]} job(s), {total[2]} of {total[3]} runner(s)")
    return 0


# -- selftest --------------------------------------------------------------------------------------


def selftest() -> int:
    import io
    import tempfile
    from unittest import mock

    import runci_plan

    failed = total = 0

    def check(name: str, ok: bool, detail: object = "") -> None:
        nonlocal failed, total
        total += 1
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}{f' ({detail})' if detail and not ok else ''}")

    doc = {"env": {"TOP": "1"}, "jobs": {
        "plan": {"runs-on": PLAN_RUNNER, "steps": [{"run": "true"}]},
        "a": {"name": "Job A", "runs-on": PLAN_RUNNER, "needs": "plan", "steps": [
            {"uses": "actions/checkout@v4"},
            {"name": "Layer X", "run": "bash scripts/run-ci.sh --layer X"},
            {"name": "Layer Y", "env": {"WZ_Y_PART": "p1"}, "run": "set -e\nbash scripts/run-ci.sh --layer Y\n"},
            {"name": "Two", "run": "bash scripts/run-ci.sh --layer X\nbash scripts/run-ci.sh --layer Y"}]},
        "b": {"name": "Job B (shard ${{ matrix.shard }}/2)", "runs-on": PLAN_RUNNER, "needs": ["plan", "c"],
              "strategy": {"matrix": {"shard": [0, 1]}},
              "steps": [{"name": "Layer Z", "env": {"WZ_Z_SHARD": "${{ matrix.shard }}"},
                         "run": "bash scripts/run-ci.sh --layer Z"}]},
        "c": {"runs-on": PLAN_RUNNER, "needs": "plan", "steps": [{"name": "Layer C", "run": "bash scripts/run-ci.sh --layer C"}]},
        "w": {"runs-on": "${{ matrix.os }}", "needs": "plan", "strategy": {"matrix": {"include": [
            {"os": "windows-latest", "host": "windows"}, {"os": "macos-latest", "host": "macos"}]}},
              "steps": [{"name": "Build", "run": "cargo test"}]},
        "d": {"runs-on": PLAN_RUNNER, "needs": "plan", "strategy": {"matrix": {"part": "${{ fromJSON(needs.plan.outputs.matrices).d }}"}},
              "env": {"WZ_D_PART": "${{ matrix.part }}"}, "steps": [{"name": "Layer D", "run": "bash scripts/run-ci.sh --layer D"}]},
        "s": {"runs-on": PLAN_RUNNER, "needs": ["plan", "c"], "if": "always()", "steps": [{"run": "settle"}]}}}
    parts = lambda job, key: ["p", "q"] if key == "part" else None  # noqa: E731
    found = units("x.yml", doc, parts)
    ids = [u.id for u in found]
    # Red if a step that runs two lanes is read as one, a matrix is not expanded, or a job with no
    # lane step is not a unit.
    check("each lane step and each job of no lane step is a unit, once per matrix value",
          ids == ["a/X", "a/Y", "b/Z/0", "b/Z/1", "c/C", "w/windows-latest/windows", "w/macos-latest/macos",
                  "d/D/p", "d/D/q", "s"], ids)
    by = {u.id: u for u in found}
    z1 = by["b/Z/1"]
    check("a matrix value reaches the step's env, its job's name and its runner",
          z1.env.get("WZ_Z_SHARD") == "1" and z1.job_name == "Job B (shard 1/2)" and z1.env.get("TOP") == "1"
          and by["w/macos-latest/macos"].runs_on == "macos-latest" and not by["w/macos-latest/macos"].unkeyed, z1)
    check("a job whose name does not use its matrix is named as GitHub names it",
          by["w/windows-latest/windows"].job_name == "w (windows-latest, windows)")
    check("a dynamic matrix takes the plan's parts and is one unit per part",
          by["d/D/q"].dynamic and by["d/D/q"].env.get("WZ_D_PART") == "q" and not by["d/D/q"].unkeyed)
    unread = units("x.yml", {"jobs": {"e": {"runs-on": PLAN_RUNNER, "strategy": {"matrix": {"k": "${{ fromJSON(x) }}"}},
                                            "steps": [{"name": "E", "run": "bash scripts/run-ci.sh --layer E"}]},
                                      "f": {"runs-on": "${{ inputs.os }}", "steps": [{"run": "make"}]},
                                      "g": {"runs-on": PLAN_RUNNER, "strategy": {"matrix": {"a": [1], "include": [{"a": 2}]}},
                                            "steps": [{"run": "make"}]}}}, parts)
    # Red if a matrix the plan cannot expand, or a runner that is no one label, gets a key.
    check("a matrix it cannot read and a runner that is no one label leave the unit with no key",
          [bool(u.unkeyed) for u in unread] == [True, True, True], [u.unkeyed for u in unread])
    # A matrix the plan job counts. Red if its rows are read as a dynamic matrix (run in part, or
    # written into `matrices`), if the count is not in each instance's definition and env (a pass of
    # shard 0 of 3 would then be reused as shard 0 of 4), or if a count the commit does not give
    # leaves the unit a key.
    import test_sets

    counted_job = {"runs-on": PLAN_RUNNER, "needs": "plan",
                   "strategy": {"matrix": {"shard": test_sets.CENSUS_MATRIX}},
                   "env": {"WZ_N_SHARDS": test_sets.CENSUS_COUNT, "WZ_N_SHARD": "${{ matrix.shard }}"},
                   "steps": [{"name": "Layer N", "run": "bash scripts/run-ci.sh --layer N"}]}

    def counted_rows(n: int) -> Callable[[dict, str], list[str] | None]:
        return lambda job, key: [str(i) for i in range(n)]
    three = units("x.yml", {"jobs": {"n": counted_job}}, counted_rows(3))
    four = units("x.yml", {"jobs": {"n": counted_job}}, counted_rows(4))
    check("a counted matrix runs whole, one keyed unit a row, its count in each row's env and definition",
          [u.id for u in three] == ["n/N/0", "n/N/1", "n/N/2"] and not any(u.dynamic or u.unkeyed for u in three)
          and three[0].env.get("WZ_N_SHARDS") == "3" and four[0].env.get("WZ_N_SHARDS") == "4"
          and three[0].job_def != four[0].job_def, [(u.id, u.env, u.unkeyed) for u in three])
    named = {**counted_job, "name": "N (shard ${{ matrix.shard }}/${{ strategy.job-total }})"}
    # Red if a run's name of an instance keeps the count unread, which no run records.
    check("a counted matrix's instance names carry its count, as a run names them",
          "N (shard 2/3)" in instance_names({"jobs": {"n": named}}, "n", counted_rows(3)),
          instance_names({"jobs": {"n": named}}, "n", counted_rows(3)))
    check("a counted matrix whose count the commit does not give leaves its unit no key",
          [bool(u.unkeyed) for u in units("x.yml", {"jobs": {"n": counted_job}}, lambda job, key: None)] == [True])
    counter = ('shards="$(python3 -I ' + test_sets.CENSUS_LIST_CALL + ' --rev "$WZ_JUDGED_SHA")"\n'
               'echo "shards=$shards" >> "$GITHUB_OUTPUT"\n')
    planner = {"id": "plan", "run": "python3 scripts/lib/lane_verdicts.py --plan --workflow x.yml"}

    def counted_plan(steps: list[dict], output: str = "${{ steps.census.outputs.shards }}") -> dict[str, dict]:
        return {"plan": {"outputs": {test_sets.CENSUS_OUTPUT: output}, "steps": steps}, "n": counted_job}
    good = check_counted("x.yml", counted_plan([{"id": "census", "run": counter}, planner]))
    bad_counts = [check_counted("x.yml", jobs) for jobs in (
        counted_plan([{"id": "census", "run": counter}, planner], "${{ steps.plan.outputs.census_shards }}"),
        counted_plan([planner, {"id": "census", "run": counter}]),
        counted_plan([{"id": "census", "run": counter.replace(' --rev "$WZ_JUDGED_SHA"', "")}, planner]),
        {"plan": {"outputs": {}, "steps": [planner]},
         "n": {**counted_job, "strategy": {"matrix": {"shard": "${{ fromJSON(needs.plan.outputs.other) }}"}}}})]
    # Red if the planner's own output, a count read after the planner or of the checkout rather
    # than the judged commit, or an output no counter names passes.
    check("a counted matrix is read from a step of the plan job's own, before the planner, on the judged "
          "commit, of an output a counter names",
          good == [] and [len(b) for b in bad_counts] == [1, 1, 1, 1]
          and "the planner's" in bad_counts[0][0] and "after the plan step" in bad_counts[1][0]
          and "--rev" in bad_counts[2][0] and "no count" in bad_counts[3][0], (good, bad_counts))
    lanes_d: dict[str, dict] = {"X": {}, "Y": {}, "Y:p1": {}, "Z:a": {}, "Z:b": {}}
    parted = {"Y": ("WZ_Y_PART", []), "Z": ("WZ_Z_PART", [])}
    # Red if a step names a part it does not run, or a shard of a parted lane is keyed by less
    # than every part.
    check("a step's unit is its lane's part when its env names one, else its lane, else every part",
          units_of(by["a/Y"], lanes_d, parted) == ["Y:p1"] and units_of(by["a/X"], lanes_d, parted) == ["X"]
          and units_of(by["b/Z/0"], lanes_d, parted) == ["Z:a", "Z:b"] and units_of(by["c/C"], lanes_d, parted) == [])
    check("a step of several units is keyed by every one's digest",
          joint_digest([("Z:a", "1"), ("Z:b", "2")]) != joint_digest([("Z:a", "1"), ("Z:b", "3")])
          and joint_digest([("X", "1")]) == "1")
    listing = "100644 blob aa\tcrates/a.rs\n100644 blob bb\tdocs/.atomic/x.json\n100644 blob cc\tdocs/rounds/r.md\n"
    # Red if a job unit's digest misses a file of the tree, or moves with the ledger alone.
    check("a job unit's digest moves with any file but the ledger's",
          tree_digest(listing) != tree_digest(listing.replace("aa", "ab"))
          and tree_digest(listing) == tree_digest(listing.replace("bb", "bc").replace("cc", "cd")))
    image = {"label": PLAN_RUNNER, "series": "ubuntu22", "version": "20261201.1.1"}
    uses = {"actions/checkout@v4": "c0ffee"}
    night = run_context("workflow_dispatch", {"night": True, "sha": "abc"})
    x = by["a/X"]
    base = hosted_key("d" * 64, x, image, uses, night)
    moved = [hosted_key("e" * 64, x, image, uses, night),
             hosted_key("d" * 64, x, {**image, "version": "20261208.2.1"}, uses, night),
             hosted_key("d" * 64, x, {**image, "series": "ubuntu24"}, uses, night),
             hosted_key("d" * 64, x, image, {"actions/checkout@v4": "beef"}, night),
             hosted_key("d" * 64, x._replace(env={"TOP": "2"}), image, uses, night),
             hosted_key("d" * 64, x._replace(job_def=x.job_def.replace("Layer Y", "Layer W")), image, uses, night),
             hosted_key("d" * 64, x, image, uses, run_context("workflow_dispatch", {"night": False})),
             hosted_key("d" * 64, x, image, uses, run_context("push", {}))]
    # Red if any part of the hosted key is left out of it.
    check("the key moves with the digest, the image, an action's commit, the env, the job's definition, "
          "the event and the inputs", base not in moved and len(set(moved)) == len(moved), moved)
    check("the commit a dispatch names is not in the key",
          base == hosted_key("d" * 64, x, image, uses, run_context("workflow_dispatch", {"night": True, "sha": "def"})))
    # Red if `key_context` keeps the change input: a change run's pass would not serve the night.
    check("a change run and the night share the key",
          base == hosted_key("d" * 64, x, image, uses, run_context("workflow_dispatch", {"night": True, "change": True})))
    reads = {"ci.yml": {"jobs": {"plan": {"steps": [{"run": "echo ${{ inputs.change }}"}]},
                                 "j": {"if": f"${{{{ {NIGHT_RUN} && {CHANGE_OFF} }}}}", "steps": [{"run": "true"}]},
                                 "k": {"steps": [{"run": "x ${{ inputs.change && 'a' || 'b' }}"}]},
                                 "m": {"env": {"C": "${{ inputs['change'] }}"}}}}}
    # Red if a job that reads the change input in a step or its env passes, or one that reads it in
    # its `if` or the plan's is refused.
    check("the change input is read only where it chooses jobs",
          [f.split(" ")[1] for f in check_selecting(reads)] == ["[k]:", "[m]:"], check_selecting(reads))
    check("each shard of a matrix job has its own key",
          hosted_key("d" * 64, by["b/Z/0"], image, uses, night) != hosted_key("d" * 64, z1, image, uses, night))
    keys = {u.id: hosted_key("d" * 64, u, image, uses, night) for u in found}

    def key_of(u: Unit) -> tuple[str | None, str | None, str]:
        if u.unkeyed:
            return None, None, u.unkeyed
        return "d" * 64, keys[u.id], ""

    held = {"run": "7", "commit": "a" * 40, "at": "2026-12-08T00:00:00Z", "used": "2026-12-08T00:00:00Z"}
    everything = Manifest({k: held for i, k in keys.items() if i not in ("a/Y",)}, frozenset({keys["a/Y"]}))
    planned = decide(found, key_of, everything, None)
    reused = [p.unit.id for p in planned if p.reused]
    # Red if a key the manifest does not hold, one it distrusts, or a unit with no key is reused.
    check("a unit whose key holds a pass is reused, and no other",
          reused == ["a/X", "b/Z/0", "b/Z/1", "c/C", "w/windows-latest/windows", "w/macos-latest/macos", "d/D/p", "d/D/q", "s"],
          reused)
    check("a distrusted key is not reused", next(p for p in planned if p.unit.id == "a/Y").why == "distrusted by an audit")
    settled, jobs, matrices = settle(planned, doc)
    # Red if a job whose units are all reused runs, or a job a running job needs does not.
    check("a job runs when a unit of it is not reused, and so does every job it needs",
          jobs == ["a"], jobs)
    check("a dynamic matrix whose parts are all reused runs no instance, and its job does not run",
          matrices == {"d": []} and "d" not in jobs and "s" not in jobs, (matrices, jobs))
    some = Manifest({k: held for i, k in keys.items() if i not in ("b/Z/0", "d/D/q")}, frozenset())
    settled, jobs, matrices = settle(decide(found, key_of, some, None), doc)
    sp = {p.unit.id: p for p in settled}
    # Red if a static matrix runs some of its instances, or a dynamic one runs a reused part.
    check("a static matrix runs whole; a dynamic one runs only the parts not reused",
          not sp["b/Z/1"].reused and matrices == {"d": ["q"]} and sp["d/D/p"].reused is not None, matrices)
    check("a job a running job needs runs, and runs whole", jobs == ["b", "c", "d"] and sp["c/C"].reused is None, jobs)
    night_job, push_job = {"if": NIGHT_RUN}, {"if": f"${{{{ !cancelled() && {PUSH_RUN} }}}}"}
    push, dispatched = run_context("push", {}), run_context("workflow_dispatch", {"night": True})
    # Red if a run keys the units of jobs its event skips, or skips those it runs.
    check("a night job runs on a dispatched night alone, a push job on every other run, any other on both",
          [on_event(j, c) for c in (push, dispatched) for j in (night_job, push_job, {})]
          == [False, True, True, True, False, True])
    kept = {"if": f"${{{{ {NIGHT_RUN} && {CHANGE_OFF} }}}}"}
    change = run_context("workflow_dispatch", {"night": True, "change": True})
    # Red if a change run starts a job kept to the night, or the night skips one.
    # Red if a run cancelled after its jobs ran is passed over as replaced, or a replaced one is read.
    check("a cancelled run with no job was replaced; one with a job ran",
          replaced({"conclusion": "cancelled"}, []) and not replaced({"conclusion": "cancelled"}, [{"id": 1}])
          and not replaced({"conclusion": "failure"}, []))
    check("a job kept to the night runs on the night and on no change run, a night job on both",
          [on_event(j, c) for c in (dispatched, change) for j in (kept, night_job)] == [True, True, False, True])
    _, idle_jobs, _ = settle(decide(found, key_of, Manifest({}, frozenset()), None), doc, frozenset({"b", "c"}))
    check("a job the run's event skips never runs, nor is pulled in by a job that needs it",
          "b" not in idle_jobs and "c" not in idle_jobs and "a" in idle_jobs, idle_jobs)
    drawn = [d for d in (f"2026-12-{n:02d}" for n in range(1, 29)) if audited(keys["a/X"], d)]
    check("the audit draws a key on some nights and not on all", 0 < len(drawn) < 28, drawn)
    audit_plan = decide(found, key_of, everything, drawn[0] if drawn else "none")
    ax = next(p for p in audit_plan if p.unit.id == "a/X")
    check("a unit drawn for the audit runs", ax.audit and not ax.reused, ax)
    share = sum(audited(f"{n:064x}", "2026-12-09") for n in range(4000)) / 4000
    check("the audit draws about AUDIT_SHARE of the keys", abs(share - AUDIT_SHARE) < 0.03, share)
    text = status_text(planned)
    check("the status names how many units were reused and from which run",
          text.startswith("9 of 10 unit(s) reused, from run(s) 7") and len(text) <= STATUS_DESCRIPTION_MAX, text)
    now = dt.datetime(2026, 12, 9, 12, tzinfo=dt.timezone.utc)
    first = Manifest({keys["b/Z/0"]: held, keys["w/macos-latest/macos"]: held, keys["a/Y"]: held}, frozenset())
    # a/Y's pass is held and its job ran whole, so it ran.
    pd = plan_doc([p._replace(reused=None) if p.unit.id == "a/Y" else p for p in decide(found, key_of, first, None)],
                  "x.yml", "9", "c" * 40, {}, uses, night, [], {})
    steps_c: dict[tuple[str, str], str | None] = {("Job A", "Layer X"): "success", ("Job A", "Layer Y"): "cancelled",
                                                  ("Job B (shard 1/2)", "Layer Z"): "success"}
    jobs_c: dict[str, str | None] = {"Job A": "cancelled", "Job B (shard 1/2)": "success",
                                     "w (windows-latest, windows)": "failure", "w (macos-latest, macos)": "success"}
    same = lambda u: (u["key"], image)  # noqa: E731
    new, reds = record(first, pd, steps_c, jobs_c, "9", 1, now, same, {"windows-latest": ("win25", "20261129.326.1")})
    # Red if a red, a cancelled or skipped unit, or a reused one enters as a pass, or a pass that
    # did not pass this time survives.
    check("a unit that ran and passed enters, with the run and commit that passed it",
          keys["a/X"] in new.entries and new.entries[keys["a/X"]]["run"] == "9"
          and new.entries[keys["a/X"]]["commit"] == "c" * 40 and keys["b/Z/1"] in new.entries, new.entries)
    check("a cancelled lane step loses the pass its key held", keys["a/Y"] not in new.entries)
    # Red if a red is not kept as the verdict at its key, or a plan could reuse it.
    check("a job unit that failed enters as a red no plan reuses; one reused is kept and marked used",
          new.entries.get(keys["w/windows-latest/windows"], {}).get("verdict") == FAIL
          and new.pass_of(keys["w/windows-latest/windows"]) is None
          and new.entries[keys["w/macos-latest/macos"]]["used"] == "2026-12-09T12:00:00Z" and not reds)
    check("each entry names the job instance and the verdict, and the run is recorded as read",
          new.entries[keys["a/X"]].get("job") == "Job A" and new.entries[keys["a/X"]].get("verdict") == PASS
          and new.recorded.get("9", {}).get("attempt") == 1, (new.entries[keys["a/X"]], new.recorded))
    red_plan = decide(found, key_of, new, None)
    check("a plan runs a unit red at its key again, and says whose red it is",
          next(p for p in red_plan if p.unit.id == "w/windows-latest/windows").reused is None
          and "red at this key in run 9" in next(p for p in red_plan if p.unit.id == "w/windows-latest/windows").why)
    check("an entry written before the verdict was kept is a pass",
          Manifest({"k": {"run": "1"}}, frozenset()).pass_of("k") == {"run": "1"})
    check("the record keeps the image each label last ran on",
          new.images.get("windows-latest", {}).get("version") == "20261129.326.1")
    check("the plan keys its own label by its own image, another by the one last seen",
          plan_images(new, {"series": "ubuntu22", "version": "v2"}) ==
          {"windows-latest": {"label": "windows-latest", "series": "win25", "version": "20261129.326.1"},
           PLAN_RUNNER: {"label": PLAN_RUNNER, "series": "ubuntu22", "version": "v2"}})
    blind, _ = record(Manifest({}, frozenset()), pd, steps_c, jobs_c, "9", 1, now, lambda u: None)
    # Red if a pass whose image cannot be read is kept.
    check("a pass whose job's image cannot be read is not kept", not blind.entries, blind.entries)
    old = {**held, "used": "2026-10-01T00:00:00Z"}
    pruned, _ = record(Manifest({"old": old}, frozenset()), {"units": []}, {}, {}, "9", 1, now, same)
    check("an entry unused for KEEP_DAYS leaves", "old" not in pruned.entries)
    apd = plan_doc(audit_plan, "x.yml", "10", "c" * 40, {}, uses, night, [], {})
    after, reds = record(everything, apd, {("Job A", "Layer X"): "failure"}, {"Job A": "failure"}, "10", 1, now, same)
    # Red if an audit red is not said, or its key stays reusable.
    check("an audited unit that fails under a held key is an audit red, and the key is distrusted",
          len(reds) == 1 and "a/X" in reds[0] and "run 7" in reds[0] and keys["a/X"] in after.distrusted
          and after.pass_of(keys["a/X"]) is None and after.entries[keys["a/X"]]["verdict"] == FAIL, reds)
    again, reds2 = record(after, apd, {("Job A", "Layer X"): "failure"}, {"Job A": "failure"}, "11", 1, now, same)
    check("a red after a red is no audit red: only a pass held at the key is contradicted", not reds2, reds2)
    # Red if a red over a pass forgets the pass, so a key judged both ways reads as a plain red.
    check("a red at a key that held a pass is flaky, with the pass's run, and both runs are counted",
          after.entries[keys["a/X"]].get("flaky", {}).get("run") == "7"
          and runs_at(after.entries[keys["a/X"]]) == {PASS: 1, FAIL: 1}
          and again.entries[keys["a/X"]].get("flaky", {}).get("run") == "7"
          and runs_at(again.entries[keys["a/X"]]) == {PASS: 1, FAIL: 2}, again.entries[keys["a/X"]])
    first_red, _ = record(Manifest({}, frozenset()), apd, {("Job A", "Layer X"): "failure"}, {"Job A": "failure"},
                          "10", 1, now, same)
    check("a red at a key that held nothing is a red and no flake",
          "flaky" not in first_red.entries[keys["a/X"]]
          and runs_at(first_red.entries[keys["a/X"]]) == {PASS: 0, FAIL: 1}, first_red.entries)
    twice, _ = record(everything, apd, {("Job A", "Layer X"): "success"}, {"Job A": "success"}, "10", 1, now, same)
    check("a pass at a key that held one adds to its count, one written uncounted being one run",
          runs_at(twice.entries[keys["a/X"]]) == {PASS: 2, FAIL: 0} and "flaky" not in twice.entries[keys["a/X"]],
          twice.entries[keys["a/X"]])
    # What a night traces. Each lane step has run before, for 60 s in a job of 120 s.
    lane_ids = [u.id for u in found if u.lane]
    past = {f"old-{i}": {**held, "unit": i, "seconds": 60, "job_seconds": 120} for i in lane_ids}
    all_moved = decide(found, key_of, Manifest(past, frozenset()), "2026-12-09")

    def within(minutes: object, jobs: str = "abcd") -> dict:
        return {"jobs": {j: {"timeout-minutes": minutes} for j in jobs}}
    drew = traced(all_moved, Manifest(past, frozenset()), doc, "2026-12-09")
    # Red if a push traces, if a job with no lane is drawn, or if a night traces more than the audit's share.
    check("a night traces the audit's share of the lane steps it runs, and no other run traces one",
          len(drew) == 2 and set(drew) <= set(lane_ids) and traced(all_moved, Manifest(past, frozenset()), doc, None) == [], drew)
    but_c = {**{k: v for k, v in everything.entries.items() if k != keys["c/C"]}, **past}
    beside = [p._replace(reused=None, audit=True) if p.reused else p
              for p in decide(found, key_of, Manifest(but_c, frozenset()), None)]
    nights = [f"2026-12-{n:02d}" for n in range(1, 29)]
    # Red if the draw takes a unit the audit repeats before the one whose declaration moved.
    check("a unit whose key moved is traced before those the audit drew",
          all("c/C" in traced(beside, Manifest(but_c, frozenset()), doc, d) for d in nights))
    flaky_c = Manifest({**but_c, "red": {**held, "unit": "c/C", "verdict": FAIL}}, frozenset())
    # Red if a flake is traced: the run after one that failed under the tracer would pass it.
    check("a unit with a red on record is not traced",
          not any("c/C" in traced(beside, flaky_c, doc, d) for d in nights))
    two = Manifest({k: v for k, v in past.items() if v["unit"] in ("a/X", "a/Y")}, frozenset())
    rooms = [traced(all_moved, two, within(m), "2026-12-09") for m in (7, 5, 3, "${{ inputs.m }}")]
    # Red if a job cut at its limit by what is traced in it is given a trace, or if a unit no record times is.
    check("a job is given no more traced lanes than its limit has room for, nor one whose times are not known",
          [len(r) for r in rooms] == [2, 1, 0, 0] and rooms[0] == ["a/X", "a/Y"], rooms)
    ends = {"started_at": "2026-12-09T03:00:00Z", "completed_at": "2026-12-09T03:02:05Z"}
    took = run_seconds([{"name": "Job A", **ends, "steps": [{"name": "Layer X", **ends, "completed_at": "2026-12-09T03:01:00Z"},
                                                            {"name": "Layer Y", "started_at": None, "completed_at": None}]}])
    timed, _ = record(Manifest({}, frozenset()), apd, {("Job A", "Layer X"): "success"}, {"Job A": "success"}, "10", 1, now,
                      same, took=took)
    # Red if a pass is kept without the times the next night's room is read from.
    check("a verdict is kept with the seconds its step and its job took, and a step with no end has none",
          took == {("Job A", ""): 125, ("Job A", "Layer X"): 60} and last_seconds(timed.entries).get("a/X") == (60, 125),
          (took, timed.entries))
    # A unit red at another key and passing at this one: repaired, or failing now and then.
    calm = next(f"2026-{m:02d}-{d:02d}" for m in range(1, 13) for d in range(1, 29)
                if not any(audited(k, f"2026-{m:02d}-{d:02d}") for k in (keys["a/X"], keys["c/C"])))
    moved = Manifest({**everything.entries, "f" * 64: {**held, "unit": "a/X", "verdict": FAIL}}, frozenset())

    def planned_on(manifest: Manifest, day: str | None, unit_id: str) -> Planned:
        return next(p for p in decide(found, key_of, manifest, day) if p.unit.id == unit_id)

    # Red if a suspect waits for the draw, if a push repeats it, or if a night repeats every unit.
    check("a night the draw passes over runs a unit with a red on record again, and says its count",
          planned_on(moved, calm, "a/X").audit and planned_on(moved, calm, "a/X").reused is None
          and "1 run(s) passed at this key" in planned_on(moved, calm, "a/X").why, planned_on(moved, calm, "a/X"))
    check("no push repeats it, and no night repeats a unit with no red on record",
          planned_on(moved, None, "a/X").reused is not None and planned_on(moved, calm, "c/C").reused is not None
          and planned_on(everything, calm, "a/X").reused is not None)
    # A pass after a red at one key is a flake, never a pass a plan reuses (red-lifecycle.md 8).
    win = keys["w/windows-latest/windows"]
    rpd = plan_doc(red_plan, "x.yml", "12", "d" * 40, {}, uses, night, [], {})
    win_job = {"w (windows-latest, windows)": "success"}
    retried, _ = record(new, rpd, {}, win_job, "12", 1, now, same)
    # Red if the pass replaces the red, so the next plan reuses it.
    check("a pass at a key that held a red keeps the red, marks it flaky, and no plan reuses it",
          retried.pass_of(win) is None and retried.entries[win]["verdict"] == FAIL
          and retried.entries[win]["run"] == "9"
          and retried.entries[win].get("flaky", {}).get("run") == "12"
          and "flaky at this key" in next(p for p in decide(found, key_of, retried, None)
                                          if p.unit.id == "w/windows-latest/windows").why, retried.entries.get(win))
    attempt2, _ = record(new, plan_doc(red_plan, "x.yml", "9", "c" * 40, {}, uses, night, [], {}), {}, win_job,
                         "9", 2, now, same)
    check("a second attempt of the run that failed, passing, is a flake too",
          attempt2.pass_of(win) is None and attempt2.entries[win].get("flaky", {}).get("attempt") == 2,
          attempt2.entries.get(win))
    refailed, _ = record(retried, rpd, {}, {"w (windows-latest, windows)": "failure"}, "13", 1, now, same)
    check("a red after a flake keeps the key flaky",
          refailed.entries[win]["verdict"] == FAIL and refailed.entries[win]["run"] == "13"
          and refailed.entries[win].get("flaky", {}).get("run") == "12", refailed.entries.get(win))
    cut, _ = record(new, rpd, {}, {"w (windows-latest, windows)": "cancelled"}, "14", 1, now, same)
    # Red if a cancelled run forgets the red, so the pass after it reads as a first pass.
    check("a unit cancelled at a key that held a red keeps the red",
          cut.entries.get(win, {}).get("verdict") == FAIL and cut.entries[win]["run"] == "9", cut.entries.get(win))
    check("a flaky key's plan says how many of its runs failed",
          "1 of 2 runs failed" in planned_on(retried, None, "w/windows-latest/windows").why
          and "2 of 3 runs failed" in planned_on(refailed, None, "w/windows-latest/windows").why,
          planned_on(refailed, None, "w/windows-latest/windows").why)
    check("the manifest reads back a flaky entry", Manifest.read(retried.text()) == retried)
    finished = [{"id": 5, "status": "completed", "head_branch": "main", "event": "push", "run_attempt": 1,
                 "updated_at": "2026-12-09T03:00:00Z", "head_repository": {"full_name": "o/r"}},
                {"id": 4, "status": "completed", "head_branch": "main", "event": "workflow_dispatch",
                 "run_attempt": 2, "updated_at": "2026-12-09T02:00:00Z", "head_repository": {"full_name": "o/r"}},
                {"id": 3, "status": "in_progress", "head_branch": "main", "event": "push", "run_attempt": 1},
                {"id": 2, "status": "completed", "head_branch": "main", "event": "pull_request", "run_attempt": 1},
                {"id": 1, "status": "completed", "head_branch": "main", "event": "push", "run_attempt": 1,
                 "updated_at": "2026-12-09T01:00:00Z", "head_repository": {"full_name": "fork/r"}},
                {"id": 6, "status": "completed", "head_branch": "main", "event": "push", "run_attempt": 1,
                 "updated_at": "2026-12-09T00:00:00Z", "head_repository": {"full_name": "o/r"}}]
    # Red if a waiting record replaced by the next one loses a run, or one is read twice.
    check("a record reads every finished run of main not yet recorded at its attempt, oldest first",
          [r["id"] for r in pending_runs(finished, {"6": {"attempt": 1}, "4": {"attempt": 1}}, "o/r")] == [4, 5]
          and [r["id"] for r in pending_runs(finished, {}, "o/r", limit=1)] == [6],
          [r["id"] for r in pending_runs(finished, {"6": {"attempt": 1}, "4": {"attempt": 1}}, "o/r")])
    heard = ReadRuns({}).plus(finished[0], True).plus(finished[1], False)
    # Red if a listener reads a run twice, or reads no re-run of one it read.
    check("a listener reads each finished run it has not read at its attempt",
          [r["id"] for r in pending_runs(finished, heard.runs, "o/r")] == [6]
          and [r["id"] for r in pending_runs([{**finished[0], "run_attempt": 2}], heard.runs, "o/r")] == [5],
          heard)
    # Red if a run replaced while it waited is held to a plan, or a held one is held again.
    check("the plans owed a holding are those of the runs that ran a job and are not held, oldest first",
          sound_owed(heard, ReadRuns({})) == ["5"] and sound_owed(heard, heard) == []
          and sound_owed(heard.plus(finished[5], True), ReadRuns({})) == ["6", "5"]
          and sound_owed(ReadRuns({}).plus({**finished[0], "run_attempt": 2}, True), heard) == ["5"])
    outcomes: dict[int, Reading | Exception] = {
        4: Reading(True, 2, True), 5: KeyError("jobs"), 6: Reading(True, 0, False)}

    def told(run: dict) -> Reading:
        outcome = outcomes.get(run["id"], Reading(False, 0, True))
        if isinstance(outcome, Exception):
            raise outcome
        return outcome

    with contextlib.redirect_stdout(io.StringIO()):
        heard_of, rc = read_each([{"id": n, "updated_at": "t"} for n in (4, 5, 6, 7)], ReadRuns({}), told)
        calm = read_each([{"id": 7, "updated_at": "t"}], ReadRuns({}), told)[1]
    # Red if one run that cannot be read ends the reading, or it or one whose status was refused is
    # taken as read, or either passes unsaid.
    check("a run not read or not settled stays unread, the rest are read, and the reading fails",
          sorted(heard_of.runs) == ["4", "7"] and rc == 1 and calm == 0
          and heard_of.runs["4"]["ran"] and not heard_of.runs["7"]["ran"], (heard_of, rc, calm))
    with tempfile.TemporaryDirectory() as tmp:
        kept_at = Path(tmp) / "d" / "read.json"
        absent = ReadRuns.load(kept_at)
        fresh = ReadRuns({}).plus({"id": 1, "updated_at": "9999-01-01T00:00:00Z"}, True)
        fresh.plus({"id": 2, "updated_at": "2000-01-01T00:00:00Z"}, True).save(kept_at)
        back = ReadRuns.load(kept_at)
        kept_at.write_text('{"schema": "other", "runs": {"1": {}}}')
        other = ReadRuns.load(kept_at)
    check("the runs read are kept past the days a listing reaches, and none is read of another format",
          absent == ReadRuns({}) and back == fresh and other == ReadRuns({}), (absent, back, other))
    got_commits: list[str] = []
    printed = with_commits(lambda c, _w, u: f"{c}/{u}", lambda c: c == "held", got_commits.append)
    # Red if a commit the clone holds is fetched, or one it lacks is fetched more than once.
    check("a commit the clone lacks is fetched once before its fingerprints are read",
          [printed(c, "w", u) for c in ("held", "far") for u in "ab"] == ["held/a", "held/b", "far/a", "far/b"]
          and got_commits == ["far"], got_commits)
    rekeyed, _ = record(Manifest({}, frozenset()), pd, steps_c, jobs_c, "9", 1, now,
                        lambda u: ("k-other", image) if u["id"] == "a/X" else None)
    check("a pass is kept under the key of the image its job ran on",
          "k-other" in rekeyed.entries and keys["a/X"] not in rekeyed.entries)
    check("a manifest of another schema is read as empty",
          Manifest.read('{"schema": "x", "entries": {"k": {}}}').entries == {})
    check("the manifest reads back what it wrote", Manifest.read(after.text()) == after)
    # The head of hosted jobs' logs as they read on 2026-12-09.
    linux = ("2026-12-09T02:55:11.4400856Z ##[group]Runner Image Provisioner\n"
             "2026-12-09T02:55:11.4402038Z Hosted Compute Agent\n"
             "2026-12-09T02:55:11.4402846Z Version: 20261111.635\n"
             "2026-12-09T02:55:11.4415180Z ##[group]Runner Image\n"
             "2026-12-09T02:55:11.4415981Z Image: ubuntu-22.04\n"
             "2026-12-09T02:55:11.4416864Z Version: 20261129.378.1\n"
             "2026-12-09T02:55:11.4418567Z Included Software: https://github.com/actions/runner-images/blob/"
             "ubuntu22/20261129.378/images/ubuntu/Ubuntu2204-Readme.md\n"
             "2026-12-09T02:55:11.4420787Z Image Release: https://github.com/actions/runner-images/releases/tag/"
             "ubuntu22%2F20261129.378\n")
    windows = ("2026-12-09T01:09:43.4860867Z Version: 20261111.635\r\n"
               "2026-12-09T01:09:43.4871452Z Image: windows-2025-vs2026\r\n"
               "2026-12-09T01:09:43.4871933Z Version: 20261129.326.1\r\n"
               "2026-12-09T01:09:43.4874493Z Image Release: https://github.com/actions/runner-images/releases/tag/"
               "win25-vs2026%2F20261129.326\r\n")
    # Red if the agent's version above the image's is read, or a Windows log is not read.
    check("a job's image is read from its log, not the agent's version, on Linux and on Windows",
          job_image(linux) == ("ubuntu22", "20261129.378.1") and job_image(windows) == ("win25-vs2026", "20261129.326.1"),
          (job_image(linux), job_image(windows)))
    # Red if a log that could not be read is taken for a job that has none: every verdict of the run
    # is then dropped, no plan reuses a pass, and nothing says so.
    import commit_verdict

    def log_of(job: int) -> str | None:
        if job == 2:
            raise commit_verdict.Unreadable("gh api x: refused")
        return {1: linux, 4: "no image here"}.get(job)

    ran_jobs = [{"id": n, "name": f"J{n}", "conclusion": "success", "labels": ["ubuntu-22.04"], "steps": [{"name": "s"}]}
                for n in (1, 2, 3, 4)]
    _, _, of_job, of_label, unread = _run_outcomes(ran_jobs, log_of)
    check("a job whose log was refused or names no image is said, and one that keeps no log is not",
          of_job == {"J1": ("ubuntu22", "20261129.378.1"), "J2": None, "J3": None, "J4": None}
          and of_label == {"ubuntu-22.04": ("ubuntu22", "20261129.378.1")}
          and [u.split(":")[0] for u in unread] == ["J2", "J4"], (of_job, of_label, unread))

    def holds_back(argv, capture_output=True):
        return subprocess.CompletedProcess(argv, 1, b"", b"gh: the response contains terminal escape sequences")

    said_of = io.StringIO()
    with contextlib.redirect_stdout(said_of):
        _, record_rc = record_run(Manifest.read(None), "o/r", "9", 1, {"schema": SCHEMA, "units": []}, ran_jobs,
                                  lambda job: commit_verdict.job_log("o/r", job, lambda path: commit_verdict.gh_fetch(
                                      path, holds_back, lambda _s: None, tuple)))
    check("a record whose gh holds every log back counts them and is red",
          record_rc == 1 and "the image of 0 of 4 job(s) that ran was read, 4 not" in said_of.getvalue()
          and said_of.getvalue().count("::error::") == 4, said_of.getvalue())
    check("a log with no image group names no image", job_image(linux.split("##[group]Runner Image\n")[0]) is None)
    gdoc = {"jobs": {"plan": {"runs-on": PLAN_RUNNER},
                     "a": {"needs": ["plan"], "if": JOBS_GUARD.format(job="a") + " && x",
                           "runs-on": PLAN_RUNNER, "env": {TRACED_ENV: TRACED_OUTPUT},
                           "steps": [{"name": "L", "run": "bash scripts/run-ci.sh --layer L",
                                      "if": STEP_GUARD.format(id="'a/L'")}]},
                     "b": {"needs": "plan", "runs-on": PLAN_RUNNER, "strategy": {"matrix": {"shard": [0, 1]}},
                           "if": JOBS_GUARD.format(job="b"),
                           "env": {TRACED_ENV: TRACED_OUTPUT, TRACED_ROW: "${{ matrix.shard }}"},
                           "steps": [{"name": "M", "run": "bash scripts/run-ci.sh --layer M",
                                      "if": STEP_GUARD.format(id="format('b/M/{0}', matrix.shard)")}]}}}
    bad, _ = check_guards({"x.yml": gdoc})
    check("a workflow whose jobs and lane steps carry the plan's guards passes the check", bad == [], bad)
    # Red if a job whose shards do not say which one runs, or one that hands no draw on, passes: a night
    # would trace every shard of a draw, or none, and say neither.
    untold = json.loads(json.dumps(gdoc))
    untold["jobs"]["a"].pop("env")
    untold["jobs"]["b"]["env"].pop(TRACED_ROW)
    bad, _ = check_guards({"x.yml": untold})
    check("a job of a lane that does not hand the night's draw on, or its shard, is named",
          len(bad) == 2 and "[a]" in bad[0] and "[b]" in bad[1] and TRACED_ROW in bad[1], bad)
    broken = json.loads(json.dumps(gdoc))
    broken["jobs"]["a"]["steps"][0]["if"] = "x"
    broken["jobs"]["b"]["needs"] = []
    broken["jobs"]["c"] = {"runs-on": PLAN_RUNNER, "needs": "plan", "steps": [{"run": "make"}]}
    bad, _ = check_guards({"x.yml": broken})
    # Red if a lane step or job that would run whatever the plan says passes the check.
    check("a lane step without its guard, a job not needing the plan and one without its guard are named",
          len(bad) == 3 and any("'L'" in b for b in bad) and any("[b]" in b and "need" in b for b in bad)
          and any("[c]" in b for b in bad), bad)
    may_fail = json.loads(json.dumps(gdoc))
    may_fail["jobs"]["b"]["steps"][0]["continue-on-error"] = True
    bad, _ = check_guards({"x.yml": may_fail})
    # Red if a lane step whose failure the jobs API lists as a success passes the check: `record` below
    # keeps what that list says, and the plan of the next night reuses it.
    check("a lane step that may fail unseen is named", len(bad) == 1 and "[b]" in bad[0] and "lane M" in bad[0], bad)
    bad, _ = check_guards({"x.yml": gdoc}, {"x.yml:a": {"b": "why"}, "x.yml:z": {"a": "why"},
                                            "y.yml:a": {"b": "why"}})
    # Red if a wait for a runner alone may name a job it does not need, a job that makes something,
    # or a job the workflow does not have, or if one of a workflow not read is held.
    check("a wait for a runner alone on a job not needed, one not bookkeeping and one of no job are named",
          len(bad) == 3 and any("[a]" in b and "does not need" in b for b in bad)
          and any("[a]" in b and "no bookkeeping job" in b for b in bad)
          and any("[z]" in b and "no such job" in b for b in bad), bad)
    # A lane parted by a product. Red if a dynamic matrix of it passes, a lane no job runs passes,
    # or the jobs that run it are not named as its judges.
    fm_job = {"strategy": {"matrix": {"shard": [0, 1]}}, "env": {"WZ_F_SHARD": "${{ matrix.shard }}"},
              "steps": [{"run": "bash scripts/run-ci.sh --layer F"}]}
    bad, said = product_lane_findings({"n.yml": {"jobs": {"f": fm_job, "g": {"steps": [{"run": "make"}]}}}},
                                      {"F": "WZ_F_PART"})
    check("a lane parted by a product that a static shard runs is judged there, and the note says where",
          bad == [] and said == ["lane F: its units are listed by the judge its product is made with, which this "
                                 "check does not build; its rows are judged by n.yml [f]"], (bad, said))
    dynamic = {**fm_job, "strategy": {"matrix": {"part": "${{ fromJSON(needs.plan.outputs.matrices).f }}"}},
               "env": {"WZ_F_PART": "${{ matrix.part }}"}}
    bad, _ = product_lane_findings({"n.yml": {"jobs": {"f": dynamic}}}, {"F": "WZ_F_PART"})
    check("a dynamic matrix of a lane parted by a product is a finding",
          len(bad) == 1 and "n.yml [f]: its matrix takes the parts of lane F" in bad[0], bad)
    bad, said = product_lane_findings({"n.yml": {"jobs": {"g": {"steps": [{"run": "make"}]}}}}, {"F": "WZ_F_PART"})
    check("a lane parted by a product that no job runs is judged by none", said == [] and len(bad) == 1
          and "lane F is parted by a product and no job" in bad[0], bad)
    call = ("python3 scripts/lib/lane_verdicts.py --plan --workflow ci.yml --out p --manifest m.json "
            "--run \"$GITHUB_RUN_ID\" --rev \"$WZ_JUDGED_SHA\" --apply ${{ inputs.night && '--audit' || '' }}")
    check("a choice of two words is two calls, each read up to the command's end",
          call_argvs(call + " || rc=$?") == [
              ["--plan", "--workflow", "ci.yml", "--out", "p", "--manifest", "m.json", "--run", "$GITHUB_RUN_ID",
               "--rev", "$WZ_JUDGED_SHA", "--apply", "--audit"],
              ["--plan", "--workflow", "ci.yml", "--out", "p", "--manifest", "m.json", "--run", "$GITHUB_RUN_ID",
               "--rev", "$WZ_JUDGED_SHA", "--apply"]], call_argvs(call + " || rc=$?"))
    check("a continued line is one call and a redirection ends it",
          call_argvs("python3 scripts/lib/lane_verdicts.py --record --run 1 \\\n  --attempt 2 > out.txt\necho")
          == [["--record", "--run", "1", "--attempt", "2"]])
    planned_out = {"jobs": "${{ steps.plan.outputs.jobs }}",
                   "reuse": "${{ steps.plan.outputs.reuse || '[]' }}",
                   "matrices": "${{ steps.plan.outputs.matrices || '{}' }}",
                   "traced": "${{ steps.plan.outputs.traced || '{}' }}"}
    planner_steps = [{"name": "Checkout", "uses": "actions/checkout@v4", "with": {"ref": PLANNER_REF, "submodules": True}},
                     {"name": "Fetch", "run": f'git cat-file -e "$WZ_JUDGED_SHA^{{commit}}" || {JUDGED_FETCH}'}]
    # The plan step's fallback, which empties the outputs and keeps an unmade plan.
    unmade_tail = (f' || rc=$?\nif [ "$rc" != 0 ]; then\n  {PLAN_RESET}\n'
                   f"  jq -n '{{schema: \"{UNMADE_SCHEMA}\"}}' > lane-verdicts-plan/lane-plan.json\nfi\n")
    keep_plan = {"name": "Keep the plan", "if": "${{ !cancelled() }}", "uses": "actions/upload-artifact@v4",
                 "with": {"name": "lane-plan", "path": "lane-verdicts-plan/lane-plan.json"}}
    made_step = {"name": "Fail when not planned", "if": "${{ !cancelled() }}",
                 "run": "python3 scripts/lib/lane_verdicts.py --made --plan-file lane-verdicts-plan/lane-plan.json"}
    cdoc = {"jobs": {"plan": {"env": {JUDGED_ENV: JUDGED_REV}, "outputs": planned_out,
                              "steps": [*planner_steps, keep_plan, {"id": "plan", "run": call + unmade_tail}, made_step]},
                     "a": {}, "b": {}}}
    rec = {"jobs": {"record": {"steps": [{"run": "python3 scripts/lib/lane_verdicts.py --record --run 1 "
                                                 "--attempt 1 --plan-file f --repo r --out o"}]}}}
    check("a plan job that plans its workflow and passes its step's jobs on passes, as does a record",
          check_calls({"ci.yml": cdoc, "lane-verdicts.yml": rec}) == [],
          check_calls({"ci.yml": cdoc, "lane-verdicts.yml": rec}))
    # Red if the argument the planner of 2026-12-09 refused, at one branch of an expression, passes.
    unknown = json.loads(json.dumps(cdoc))
    unknown["jobs"]["plan"]["steps"][-2]["run"] = call.replace("'--audit'", "'--nope'") + unmade_tail
    bad = check_calls({"ci.yml": unknown})
    check("a call the script would refuse is named, and so is the plan step it leaves",
          len(bad) == 2 and "--nope" in bad[0] and "does not plan" in bad[1], bad)
    other = json.loads(json.dumps(cdoc))
    other["jobs"]["plan"]["steps"][-2]["run"] = call.replace("ci.yml", "nightly.yml") + unmade_tail
    bad = check_calls({"ci.yml": other})
    check("a plan step that plans another workflow is named", len(bad) == 1 and "does not plan ci.yml" in bad[0], bad)
    bare = json.loads(json.dumps(cdoc))
    bare["jobs"]["plan"]["outputs"]["jobs"] = "${{ steps.plan.outputs.jobs || '[\"a\",\"b\"]' }}"
    bare["jobs"]["plan"]["outputs"]["matrices"] = "${{ steps.plan.outputs.matrices || '[]' }}"
    bare["jobs"]["c"] = {}
    bad = check_calls({"ci.yml": bare})
    # Red if a list of the jobs written beside the jobs passes: a job added to the workflow and not to
    # it, as c is here, is skipped alone, with nothing said, where no plan was made.
    check("a list of the jobs beside the plan step's own, and a fallback of the wrong shape, are named",
          len(bad) == 2 and "output jobs" in bad[0] and "output matrices" in bad[1], bad)
    # Red if a plan job that takes its planner from the commit it judges passes: a dispatch of a
    # commit older than the workflow ran that commit's planner, which refused the workflow's call.
    judged = json.loads(json.dumps(cdoc))
    judged["jobs"]["plan"].pop("env")
    judged["jobs"]["plan"]["steps"] = [{"name": "Checkout", "uses": "actions/checkout@v4",
                                        "with": {"ref": "${{ inputs.sha }}", "submodules": True}},
                                       keep_plan,
                                       {"id": "plan", "run": call.replace(' --rev "$WZ_JUDGED_SHA"', "") + unmade_tail},
                                       made_step]
    bad = check_calls({"ci.yml": judged})
    check("a plan job that checks out the judged commit and plans its own checkout is named, each way",
          len(bad) == 4 and "does not set WZ_JUDGED_SHA" in bad[0] and "checks out ${{ inputs.sha }}" in bad[1]
          and sum("does not name the judged commit" in b for b in bad) == 1
          and sum("fetches the judged commit" in b for b in bad) == 1, bad)
    late = json.loads(json.dumps(cdoc))
    steps = late["jobs"]["plan"]["steps"]
    steps.append(steps.pop(1))
    bad = check_calls({"ci.yml": late})
    check("a fetch after the planner's call is named",
          len(bad) == 1 and all("no step before" in b for b in bad), bad)
    unread = {"jobs": {"x": {"steps": [{"run": "python3 scripts/lib/lane_verdicts.py --record --run 1"}]}}}
    check("a record call short of its options is named",
          len(check_calls({"lane-verdicts.yml": unread})) == 1)
    def refused(*_a, **_k):
        raise AssertionError("the plan read a fact the case does not give")

    def checkout(**facts) -> Checkout:
        """A checkout of the facts a case gives; reading any other fails the case. Its clock
        ticks one second at each read."""
        ticks = itertools.count()
        given = {"clock": lambda: float(next(ticks)), **facts}
        return Checkout(Path("/checkout"), "HEAD",
                        **{name: given.get(name, refused) for name in Checkout._fields[2:]})

    step = Unit("ci.yml", "a", "A", "L", "L", (), "{}", PLAN_RUNNER, (), {})
    images = {PLAN_RUNNER: {"label": PLAN_RUNNER, "series": "s", "version": "v"}}
    row = {"id": "L", "lane": "L", "part": None, "class": "D", "opaque": False}
    kept = keyer(checkout(listing=lambda: listing, lanes=lambda only: [row], digest=lambda unit: f"d{unit}"),
                 images, {}, {}, {"L"})(step)
    joint = joint_digest([("L", "dL")])
    check("a lane step is keyed by its lane's digest",
          kept == (joint, hosted_key(joint, step, images[PLAN_RUNNER], {}, {}), ""), kept)
    asked_lanes: list[set[str] | None] = []
    absent = keyer(checkout(listing=lambda: listing, lanes=lambda only: asked_lanes.append(only) or []),
                   images, {}, {}, {"N"})(step._replace(lane="N"))
    check("the lanes asked, and no other, are read from the tree",
          absent[2] == "its lane is not a unit of the declaration" and asked_lanes == [{"N"}], (absent, asked_lanes))
    # Red if a plan analyses the legs of a lane that has no key whatever they read: C0's were most of
    # what a push's plan waited for.
    leg = runci_plan.LEG_PARTED[0]
    leg_step = step._replace(lane=leg)
    of_part = leg_step._replace(env={runci_plan.PARTED_LANES[leg][0]: "a"})
    asked_lanes.clear()
    unread_leg = keyer(checkout(listing=lambda: listing, lanes=lambda only: asked_lanes.append(only) or [row],
                                digest=lambda unit: f"d{unit}", opaque=lambda lane: lane == leg),
                       images, {}, {}, {"L", leg}, run_whole([step, leg_step]))
    check("an opaque lane run whole is asked once and its legs are not, and a lane some unit runs a part of is "
          "not one run whole",
          unread_leg(leg_step)[2].startswith("its lane is opaque") and unread_leg(step)[0] == joint
          and asked_lanes == [{"L"}] and run_whole([leg_step, of_part]) == set() == run_whole([step]),
          (asked_lanes, unread_leg(leg_step)))
    product_asked: list[object] = []
    reader = parts_reader(checkout(lanes=lambda only: product_asked.append(only) or []))
    check("the parts of a lane parted by a product are not read from a checkout, which would make the product",
          reader({"env": {runci_plan.PARTED_LANES["FM"][0]: "${{ matrix.part }}"}}, "part") is None and product_asked == [],
          product_asked)
    # Red if a check of the workflows analysed the lanes whose parts it only names, or named others than the planner.
    with mock.patch.object(runci_plan, "read_parts", lambda lane, argv: [f"{lane}-{argv[-1]}", "z"]):
        named_here = parts_reader(checkout(lanes=listed_here))(
            {"env": {runci_plan.PARTED_LANES["E19"][0]: "${{ matrix.part }}"}}, "part")
    check("the parts of a lane are listed from the checkout by its lister", named_here == ["E19-E19", "z"], named_here)
    shards_text = test_sets.render_shards(2)
    shown = parts_reader(checkout(show=lambda path: shards_text if path == test_sets.SHARDS_FILE else None))
    absent_shards = parts_reader(checkout(show=lambda path: None))
    # Red if the rows are not the commit's file's, or a commit with no file reads as some count.
    check("a counted matrix's rows are read from the commit's file, and none when it has none",
          shown(counted_job, "shard") == ["0", "1"] and absent_shards(counted_job, "shard") is None,
          shown(counted_job, "shard"))
    asked: list[list[str]] = []

    cwds: list[Path] = []

    def fake(code: int):
        def run(argv, **kw):
            asked.append(argv)
            cwds.append(kw.get("cwd"))
            return subprocess.CompletedProcess(argv, code, "", "error: failed to parse manifest at x\n")
        return run

    def files() -> list[str]:
        return ["crates/Cargo.lock", "loose/Cargo.lock", "crates/Cargo.toml", "crates/a/Cargo.toml"]

    def here() -> contextlib.AbstractContextManager[Path]:
        return contextlib.nullcontext(Path("/checkout"))
    clean = cargo_loads(checkout(files=files, unpacked=here, cargo=fake(0)))
    # Red if a lock with no manifest beside it is asked, or a workspace is asked with more than
    # `cargo metadata --no-deps`.
    check("cargo loads every workspace of a checkout that parses, each asked once",
          clean == "" and [a[:3] + a[-1:] for a in asked] == [["cargo", "metadata", "--no-deps",
                                                               "/checkout/crates/Cargo.toml"]], asked)
    # Red if a manifest cargo cannot load lets the plan reuse: every build of its workspace fails.
    said = cargo_loads(checkout(files=files, unpacked=here, cargo=fake(101)))
    check("a workspace cargo cannot load is named, which runs every job",
          said.startswith("cargo cannot load crates/Cargo.toml") and "failed to parse manifest" in said, said)
    asked.clear()
    cwds.clear()
    entered: list[Path] = []

    @contextlib.contextmanager
    def unpacked_at(where: Path) -> Iterator[Path]:
        entered.append(where)
        yield where
    # Red if a commit that is not the checkout is refused (the plan of a dispatch at an older
    # commit then runs every job) or asked from another directory than its own files'.
    elsewhere = cargo_loads(checkout(files=files, unpacked=lambda: unpacked_at(Path("/unpacked")), cargo=fake(0)))
    check("a commit's workspaces are asked where its own files are",
          elsewhere == "" and entered == [Path("/unpacked")]
          and [a[-1] for a in asked] == ["/unpacked/crates/Cargo.toml"] and cwds == [Path("/unpacked")],
          (elsewhere, entered, asked, cwds))
    # A commit whose workspace member has a path dependency inside a submodule, read from a clone
    # at that commit made without submodules (a hosted plan job's checkout). Red if cargo is asked
    # where the submodule's manifest is not, as every plan from 2026-12-09 was: cargo then cannot
    # load the workspace, and the plan reuses nothing.
    with tempfile.TemporaryDirectory(prefix="wz-lane-verdicts-selftest-") as tmp:
        def committed(repo: Path, message: str) -> str:
            git(repo, "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", "-c", "user.name=s",
                "-c", "user.email=s@s", "commit", "-q", "-m", message)
            return git(repo, "rev-parse", "HEAD").strip()
        sub, sup = Path(tmp) / "sub", Path(tmp) / "sup"
        for repo in (sub, sup):
            repo.mkdir()
            git(repo, "init", "-q")
        (sub / "rt").mkdir()
        (sub / "rt" / "Cargo.toml").write_text('[package]\nname = "rt"\nversion = "0.1.0"\n', encoding="utf-8")
        git(sub, "add", "-A")
        pinned = committed(sub, "rt")
        (sup / "crates" / "a").mkdir(parents=True)
        (sup / "crates" / "Cargo.toml").write_text('[workspace]\nmembers = ["a"]\n', encoding="utf-8")
        (sup / "crates" / "Cargo.lock").write_text("version = 3\n", encoding="utf-8")
        (sup / "crates" / "a" / "Cargo.toml").write_text(
            '[package]\nname = "a"\nversion = "0.1.0"\n\n[dependencies]\nrt = { path = "../../vendor/sub/rt" }\n',
            encoding="utf-8")
        git(sup, "add", "-A")
        git(sup, "update-index", "--add", "--cacheinfo", f"160000,{pinned},vendor/sub")
        committed(sup, "pin")
        git(Path(tmp), "clone", "-q", "--bare", str(sub), str(sup / ".git" / "modules" / "vendor" / "sub"))

        def cargo(argv, **kw):
            held = (Path(kw["cwd"]) / "vendor" / "sub" / "rt" / "Cargo.toml").is_file()
            return subprocess.CompletedProcess(argv, 0 if held else 101, "", "" if held else
                                               "error: failed to load manifest for workspace member a\n")
        loads = cargo_loads(checkout_at(sup, "HEAD")._replace(cargo=cargo))
        check("a workspace whose path dependency is in a submodule loads from a clone made without it", loads == "",
              loads)
    check("a plan's call is the planner's own, and one with an option it has no more is refused",
          parse_call(["--plan", "--workflow", "ci.yml", "--out", "p"]) is not None
          and parse_call(["--plan", "--workflow", "ci.yml", "--out", "p", "--table", "t.json"]) is None)
    # The expressions of a job's `if`, read as GitHub reads them.
    def ev(text: str, contexts: dict, results: tuple[str, ...] = ()) -> object:
        return evaluate(parse_expr(text), Scope(contexts, results))
    check("a choice of two values, loose equality and case read as GitHub reads them",
          ev("inputs.night && 'a' || 'b'", {"inputs": {"night": False}}) == "b"
          and ev("inputs.host == ''", {"inputs": {}}) is True and ev("'ABC' == 'abc' && '1' == 1", {}) is True
          and ev("format('{0}/{1}', 'x', 2)", {}) == "x/2" and ev("!contains(fromJSON('[\"a\"]'), 'A')", {}) is False)
    failed_plan = {"needs": {"plan": {"result": "failure", "outputs": {}}}}
    guard = JOBS_GUARD.format(job="x")
    # Red if a guard reads the plan's outputs when the plan job did not pass, which GitHub fails on.
    check("the job guard does not read the plan's outputs once the plan job did not pass",
          ev(guard, failed_plan) is True)
    # Red if a run with no plan written skips a job, or one whose plan reused every unit runs one.
    def written(jobs: str) -> dict:
        return {"needs": {"plan": {"result": "success", "outputs": {"jobs": jobs}}}}
    check("the job guard runs its job where no plan was written, and not where a plan names no job or another",
          [ev(guard, written(j)) for j in ("", "[]", '["y"]', '["x"]')] == [True, False, False, True])
    try:
        ev("contains(fromJSON(needs.plan.outputs.jobs), 'x')", failed_plan)
        raised = False
    except ExprError:
        raised = True
    check("fromJSON of an output the plan job never wrote fails, as on GitHub", raised)
    # Red if an `if` with no status function is read without GitHub's implicit success().
    check("an if with no status function is skipped by a red need, one with !cancelled() is not",
          truthy(evaluate(condition("true"), Scope({}, ("failure",)))) is False
          and truthy(evaluate(condition("!cancelled() && true"), Scope({}, ("failure",)))) is True
          and truthy(evaluate(condition(None), Scope({}, ("success",)))) is True)

    def guarded(job: str, cadence: str) -> str:
        return "${{ " + JOBS_GUARD.format(job=job) + " && " + cadence + " }}"
    rdoc = {"on": {"push": {"branches": ["main"]},
                   "workflow_dispatch": {"inputs": {"night": {"type": "boolean", "default": False}}}},
            "jobs": {"plan": {"outputs": {
                "jobs": "${{ steps.plan.outputs.jobs }}",
                "reuse": "${{ steps.plan.outputs.reuse || '[]' }}",
                "matrices": "${{ steps.plan.outputs.matrices || '{\"d\":[\"p\",\"q\"]}' }}"}},
                "a": {"name": "Job A", "needs": "plan", "if": guarded("a", PUSH_RUN)},
                "b": {"name": "Job B", "needs": ["plan", "a"], "if": guarded("b", PUSH_RUN)},
                "n": {"name": "Night N (shard ${{ matrix.s }})", "needs": "plan", "if": guarded("n", NIGHT_RUN),
                      "strategy": {"matrix": {"s": [0, 1]}}},
                "d": {"name": "D ${{ matrix.part }}", "needs": "plan", "if": guarded("d", NIGHT_RUN),
                      "env": {"WZ_D_PART": "${{ matrix.part }}"},
                      "strategy": {"matrix": {"part": "${{ fromJSON(needs.plan.outputs.matrices).d }}"}}}}}
    dparts = lambda job, key: ["p", "q"] if key == "part" else None  # noqa: E731
    check("a workflow whose jobs run whatever another job's outcome passes the run check",
          check_runs({"ci.yml": rdoc}, dparts) == [], check_runs({"ci.yml": rdoc}, dparts))
    # The shape of 2026-12-10: a job named past JOB_NAME_MAX ran on every push and each run of it
    # read as no job, so every run named it unjudged. Red if the check keeps the name.
    longer = json.loads(json.dumps(rdoc))
    longer["jobs"]["a"]["name"] = "a" * (JOB_NAME_MAX - 10) + " (windows-latest)"
    got = check_runs({"ci.yml": longer}, dparts)
    check("a job named past JOB_NAME_MAX is named by the run check",
          len(got) == 1 and got[0].startswith("ci.yml [a]: a run records the job named") and "reads as None" in got[0],
          got)
    # The shape of 2026-12-09: a plan job that failed skipped every job (Nightly), a red producer
    # skipped its consumer, and a plan that could not be made gave a dynamic matrix no row
    # (Mutation): each is named.
    old = json.loads(json.dumps(rdoc))
    for j in ("a", "b", "n", "d"):
        old["jobs"][j]["if"] = old["jobs"][j]["if"].replace(JOBS_GUARD.format(job=j),
                                                          f"contains(fromJSON(needs.plan.outputs.jobs), '{j}')")
    old["jobs"]["plan"]["outputs"]["matrices"] = "${{ steps.plan.outputs.matrices || '{}' }}"
    bad = check_runs({"ci.yml": old}, dparts)
    check("a plan job's red that skips every job, a producer's red that skips its consumer and a "
          "matrix left with no row are named",
          all(any(f"[{j}]" in b and "a plan job that did not pass skips it" in b for b in bad) for j in "abnd")
          and any("[b]" in b and "a red of a" in b for b in bad)
          and any("[d]" in b and "not every row ['p', 'q']" in b for b in bad), bad)
    # An artifact and its maker: a taker of the night alone and a maker the night leaves out on a change.
    makes, takes = ({"steps": [{"uses": f"actions/{act}-artifact@v4", "with": {"name": "tool"}}]} for act in ("upload", "download"))
    handed = json.loads(json.dumps(rdoc))
    handed["on"]["workflow_dispatch"]["inputs"]["change"] = {"type": "boolean", "default": False}
    handed["jobs"]["a"] = {"name": "Maker", "needs": "plan", "if": guarded("a", NIGHT_RUN), **makes}
    handed["jobs"]["b"] = {"name": "Taker", "needs": ["plan", "a"], "if": guarded("b", NIGHT_RUN), **takes}

    def with_jobs(**moved: dict) -> dict:
        out = json.loads(json.dumps(handed))
        for j, keys in moved.items():
            out["jobs"][j].update(keys)
        return {"ci.yml": out}

    # Red if a job is let take what the run it is in leaves out, as a change run left out the job that made a router
    # for two others, or what a job it does not wait for makes; or if a step that chooses for its own runner is held.
    gone = check_makers(with_jobs(a={"if": guarded("a", f"{NIGHT_RUN} && {CHANGE_OFF}")}))
    loose = check_makers(with_jobs(b={"needs": "plan"}))
    chosen = {"steps": [{**takes["steps"][0], "if": "runner.os == 'Windows'"}]}
    check("a job that takes an artifact on a run that leaves its maker out, and one that waits for no maker, are named",
          check_makers(with_jobs()) == [] and len(gone) == 1 and "[b]" in gone[0] and "change=true" in gone[0]
          and "of a, which that run leaves out" in gone[0] and len(loose) == 1 and "needs no job that makes it (a)" in loose[0]
          and check_makers(with_jobs(a={"if": guarded("a", f"{NIGHT_RUN} && {CHANGE_OFF}")}, b=chosen)) == [], (gone, loose))
    read = name_reader({"jobs": {"p": {"name": "pkg ${{ matrix.arch }} ${{ matrix.form }} (win)"},
                                 "s": {"name": "pkg ${{ matrix.arch }} single single-thread (win)"}}})
    check("a run's job name reads as the job whose name takes it most particularly",
          read("pkg x64 single single-thread (win)") == "s" and read("pkg x86 split (win)") == "p"
          and read("pkg ${{ matrix.arch }} ${{ matrix.form }} (win)") == "p" and read("other") is None)
    # Red if a name past the bound is kept whole (a run of it would read as no job), or one at the
    # bound is cut.
    at, past = "j" * JOB_NAME_MAX, "j" * (JOB_NAME_MAX + 1)
    check("a run records a job's name past JOB_NAME_MAX cut, and that name reads as no job",
          recorded_name(at) == at and recorded_name(past) == "j" * (JOB_NAME_MAX - 3) + "..."
          and len(recorded_name(past)) == JOB_NAME_MAX
          and name_reader({"jobs": {"w": {"name": past}}})(recorded_name(past)) is None)

    def api(*rows: tuple[str, str]) -> list[dict]:
        return [{"name": n, "conclusion": c} for n, c in rows]
    push_plan = {"context": {"event": "push", "inputs": {}}, "jobs": ["a", "b"]}
    night_skipped = ("Night N (shard ${{ matrix.s }})", "skipped"), ("D ${{ matrix.part }}", "skipped")
    # Red if a job its plan meant to run reads as judged when it was skipped, or one the plan
    # reused or the run's event does not run reads as unjudged.
    check("a planned job skipped is unjudged; a reused one and one of the other run are not",
          unjudged(rdoc, push_plan, "push", api(("Job A", "success"), ("Job B", "skipped"), *night_skipped))
          == ["unjudged: b (Job B): skipped, and its plan meant it to run"]
          and unjudged(rdoc, {**push_plan, "jobs": ["a"]}, "push",
                       api(("Job A", "success"), ("Job B", "skipped"), *night_skipped)) == [])
    unmade = {"schema": UNMADE_SCHEMA, "context": {"event": "workflow_dispatch", "inputs": {"night": "True"}},
              "jobs": None, "failed": "the planner exited 2"}
    got = unjudged(rdoc, unmade, "workflow_dispatch",
                   api(("Job A", "skipped"), ("Job B", "skipped"), ("Night N (shard 0)", "success"),
                       ("Night N (shard 1)", "skipped"), ("D p", "success")))
    check("with a plan its planner did not make, every job of the run's night is meant, no push job",
          got == ["unjudged: n (Night N (shard 1)): skipped, and its plan meant it to run"], got)
    got = unjudged(rdoc, None, "workflow_dispatch",
                   api(("Job A", "success"), ("Job B", "success"), *night_skipped))
    check("with no plan kept, a job of only some of the event's runs is named as not known",
          len(got) == 2 and all("kept no plan" in g for g in got), got)
    got = unjudged(rdoc, push_plan, "push", api(("Job A", "failure"), ("Job B", "failure")))
    check("a red after a job whose artifacts it reads did not pass has no verdict, and is named",
          got == ["no verdict: b (Job B): failure after a job whose artifacts it reads did not pass (a failure)"], got)
    waits = {"x.yml:b": {"a": "its runner"}}
    reds = api(("Job A", "failure"), ("Job B", "failure"))
    # Red if a wait for a runner alone reads as reading the artifacts of the job waited for, or a
    # wait of another workflow's job of that name is taken for this one's.
    check("a red after a job waited for only for its runner is a verdict; one of another workflow is not",
          unjudged(rdoc, push_plan, "push", reds, "x.yml", waits) == []
          and unjudged(rdoc, push_plan, "push", reds, "y.yml", waits) == got)
    check("a red after a job waited for only for its runner, and not in the run, is a verdict",
          unjudged(rdoc, push_plan, "push", api(("Job B", "failure")), "x.yml", waits)
          == ["unjudged: a: the run has no job of it, and its plan meant it to run"])
    check("a planned job the run does not list is unjudged",
          unjudged(rdoc, push_plan, "push", api(("Job A", "success")))
          == ["unjudged: b: the run has no job of it, and its plan meant it to run"])
    check("the reading of a run's unjudged jobs is a call of its own",
          parse_call(["--unjudged", "--run", "1", "--repo", "o/r", "--apply"])
          == ("unjudged", {"--unjudged": "", "--run": "1", "--repo": "o/r", "--apply": ""})
          and parse_call(["--unjudged", "--run", "1"]) is None
          and parse_call(["--unjudged", "--run", "1", "--repo", "o/r", "--out", "x"]) is None)
    bare_step = json.loads(json.dumps(cdoc))
    bare_step["jobs"]["plan"]["steps"][-2]["run"] = call + " || rc=$?"
    bare_step["jobs"]["plan"]["steps"][-3].pop("if")
    bad = check_calls({"ci.yml": bare_step})
    # Red if a plan step that leaves a planner's partial outputs, or keeps no plan when it failed, passes.
    check("a plan step with no fallback of its own and a plan kept only on success are named",
          len(bad) == 2 and "empty the outputs" in bad[0] and "keep its lane-plan" in bad[1], bad)
    # Red if a plan job whose checkout leaves the submodules out passes (cargo then cannot load the
    # workspace, and no run reuses), or one whose plan failed ends green, as each did from
    # 2026-12-09 to 2026-12-10 with no red to say so.
    loose = json.loads(json.dumps(cdoc))
    loose["jobs"]["plan"]["steps"][0]["with"].pop("submodules")
    silent = json.loads(json.dumps(cdoc))
    silent["jobs"]["plan"]["steps"].pop()
    early = json.loads(json.dumps(cdoc))
    steps_e = early["jobs"]["plan"]["steps"]
    steps_e.insert(0, steps_e.pop())
    unguarded = json.loads(json.dumps(cdoc))
    unguarded["jobs"]["plan"]["steps"][-1].pop("if")
    found = [check_calls({"ci.yml": d}) for d in (loose, silent, early, unguarded)]
    check("a plan job without submodules, or without a step after its plan that fails it unplanned, is named",
          [len(f) for f in found] == [1, 1, 1, 1] and "takes no submodule" in found[0][0]
          and all("fails the job when the plan was not made" in f[0] for f in found[1:]), found)
    check("the check of a kept plan is a call of its own",
          parse_call(["--made", "--plan-file", "p.json"]) == ("made", {"--made": "", "--plan-file": "p.json"})
          and parse_call(["--made"]) is None and parse_call(["--made", "--plan-file", "p", "--rev", "x"]) is None)
    check("a plan made says nothing; one failed, one the planner did not make or none kept say why",
          [plan_unmade({"schema": SCHEMA, "failed": "", "units": []}), plan_unmade({"schema": SCHEMA, "failed": "PlanError: x"}),
           plan_unmade({"schema": UNMADE_SCHEMA, "failed": ""}), plan_unmade(None)]
          == ["", "PlanError: x", "the planner did not plan", "no plan was kept"])
    with tempfile.TemporaryDirectory(prefix="wz-lane-verdicts-selftest-") as tmp:
        kept = Path(tmp) / "lane-plan.json"
        rcs = []
        for text in (json.dumps({"schema": SCHEMA, "failed": "", "units": [{"reused": {"run": 1}}, {}]}),
                     json.dumps({"schema": SCHEMA, "failed": "PlanError: cargo cannot load crates/Cargo.toml"}),
                     "{"):
            kept.write_text(text, encoding="utf-8")
            said = io.StringIO()
            with contextlib.redirect_stdout(said):
                rcs.append((cmd_made(kept), said.getvalue().strip()))
    check("the plan job fails, with an error, when its plan was not made or cannot be read",
          [rc for rc, _ in rcs] == [0, 1, 1] and rcs[0][1] == "lane-verdicts: the run was planned: 2 unit(s), 1 reused"
          and rcs[1][1].startswith("::error title=lane reuse plan::the run was not planned (PlanError: cargo")
          and "the plan cannot be read" in rcs[2][1], rcs)
    # Red when a plan's reuse of a pass it cannot show, or at moved inputs, or a step its plan did
    # not reuse that gave no verdict, is let through (docs/design/red-lifecycle.md 7).
    def sunit(uid: str, key: str, reused: dict | None = None, lane: str = "L", name: str = "Layer L") -> dict:
        return {"id": uid, "job_name": "test", "name": name, "lane": lane, "key": key, "reused": reused}

    def sjob(*steps: tuple[str, str], concl: str = "success") -> list[dict]:
        return [{"name": "test", "conclusion": concl, "steps": [{"name": n, "conclusion": c} for n, c in steps]}]

    sruns = {"10": ({"commit": "c10", "units": [sunit("u", "k")]}, sjob(("Layer L", "success"))),
             "11": ({"commit": "c11", "units": [sunit("u", "k")]}, sjob(("Layer L", "failure"))),
             "12": ({"commit": "c12", "units": [sunit("u", "k", {"run": 10})]}, sjob(("Layer L", "skipped"))),
             "13": ({"commit": "c13", "units": [sunit("u", "other")]}, sjob(("Layer L", "success"))),
             "14": ({"commit": "c14", "units": [sunit("u", "k", {"run": 14})]}, sjob()),
             "15": ({"commit": "c15", "units": [sunit("u", "k", {"run": 11})]}, sjob())}

    def sound_of(units: list[dict], jobs: list[dict] | None = None, prints: Prints | None = None) -> tuple:
        return soundness({"schema": SCHEMA, "failed": "", "workflow": "ci.yml", "commit": "c20", "units": units},
                         sjob(("Layer L", "skipped")) if jobs is None else jobs, sruns.get, prints)

    def kinds(units: list[dict], **kw) -> list[str]:
        return [line.split(":", 1)[0] for line in sound_of(units, **kw)[0]]

    check("a reused pass its source run passed at the same key is sound, and one followed through a run "
          "that reused it in turn too", kinds([sunit("u", "k", {"run": 10})]) == []
          and kinds([sunit("u", "k", {"run": 12})]) == [])
    check("a reused pass whose source failed it, or reused a red, keyed it otherwise, cannot be read or "
          "never reaches a run that judged it, is unsound",
          kinds([sunit("u", "k", {"run": 11})]) == ["P2"] and kinds([sunit("u", "k", {"run": 15})]) == ["P2"]
          and kinds([sunit("u", "k", {"run": 13})]) == ["P2"] and kinds([sunit("u", "k", {"run": 99})]) == ["P2"]
          and kinds([sunit("u", "k", {"run": 14})]) == ["P2"], [sound_of([sunit("u", "k", {"run": r})])[0]
                                                               for r in (11, 15, 13, 99, 14)])
    moved = {("c20", "u"): "a", ("c10", "u"): "b"}
    same = {("c20", "u"): "a", ("c10", "u"): "a"}
    check("a reused pass at inputs that moved since its source is unsound; at the same inputs it is "
          "sound; a fingerprint not read is said and not judged",
          kinds([sunit("u", "k", {"run": 10})], prints=lambda c, _w, i: moved[(c, i)]) == ["P3"]
          and kinds([sunit("u", "k", {"run": 12})], prints=lambda c, _w, i: same[(c, i)]) == []
          and sound_of([sunit("u", "k", {"run": 10})], prints=lambda *_: None)[1][0].startswith("P3"))
    check("a step the plan did not reuse that ran gives a verdict; one skipped with nothing failed before "
          "it is unsound, one masked by a failed step is said",
          kinds([sunit("u", None)], jobs=sjob(("Layer L", "failure"))) == []
          and kinds([sunit("u", None)], jobs=sjob(("Layer L", "skipped"))) == ["P4"]
          and kinds([sunit("u", None)], jobs=sjob(("build", "failure"), ("Layer L", "skipped"))) == []
          and sound_of([sunit("u", None)], jobs=sjob(("build", "failure"), ("Layer L", "skipped")))[1][0]
          .startswith("P4: u: skipped, masked by the step 'build'")
          and kinds([sunit("u", None)], jobs=sjob(concl="skipped")) == [])
    check("an unmade plan is sound and says so",
          soundness({"schema": UNMADE_SCHEMA, "failed": ""}, [], sruns.get) == (
              [], ["P1: the plan was not made (the planner did not plan): every job ran and nothing was reused"]))
    check("a --sound call is one this script takes, and one with another option is not",
          parse_call(["--sound", "--run", "1", "--repo", "o/r", "--apply"])
          == ("sound", {"--sound": "", "--run": "1", "--repo": "o/r", "--apply": ""})
          and parse_call(["--sound", "--run", "1", "--repo", "o/r", "--out", "x"]) is None)
    files = ["--judged-record", "a", "--sound-record", "b"]
    check("each listener's call names the files of the runs it read, and one that does not is refused",
          [(parse_call(c) or ("",))[0] for c in (
              ["--unjudged", "--pending", "--repo", "o/r", *files[:2], "--apply"],
              ["--sound", "--pending", "--repo", "o/r", *files], ["--sound", "--owed", *files],
              ["--unjudged", "--pending", "--repo", "o/r"], ["--unjudged", "--pending", "--repo", "o/r", *files],
              ["--sound", "--pending", "--repo", "o/r", *files[:2]], ["--sound", "--owed", "--apply", *files])]
          == ["unjudged-pending", "sound-pending", "sound-owed", "", "", "", ""])
    mdoc = json.loads(json.dumps(cdoc))
    mdoc["jobs"]["d"] = rdoc["jobs"]["d"]
    bad = check_calls({"ci.yml": mdoc}, dparts)
    check("a matrices fallback short of a dynamic matrix's rows is named",
          len(bad) == 1 and "output matrices" in bad[0] and '"d":["p","q"]' in bad[0], bad)
    print(f"lane-verdicts selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


#: The words of a call: flags, and options that take the next word as their value.
FLAGS = ("--plan", "--record", "--pending", "--audit", "--apply", "--profile", "--unjudged",
         "--made", "--sound", "--owed")
VALUED = ("--workflow", "--out", "--manifest", "--run", "--repo", "--attempt", "--plan-file", "--rev",
          "--simulate", "--judged-record", "--sound-record")


def parse_call(argv: list[str]) -> tuple[str, dict[str, str]] | None:
    """The command a call names and its options, or None for a call this script refuses (it
    prints its docstring and exits 2). `check_calls` holds each workflow's call to it."""
    if argv == ["--selftest"]:
        return "selftest", {}
    if argv == ["--check"]:
        return "check", {}
    opts: dict[str, str] = {}
    it = iter(argv)
    for word in it:
        if word in FLAGS:
            opts[word] = ""
        elif word in VALUED:
            value = next(it, None)
            if value is None:
                return None
            opts[word] = value
        else:
            return None
    if "--simulate" in opts and set(opts) <= {"--simulate", "--rev"}:
        return "simulate", opts
    if "--plan" in opts and "--out" in opts and opts.get("--workflow") in WORKFLOWS:
        return "plan", opts
    if set(opts) == {"--made", "--plan-file"}:
        return "made", opts
    pending = {"--record", "--pending", "--repo", "--manifest", "--out"}
    if "--pending" in opts and set(opts) <= pending and {"--record", "--repo", "--out"} <= set(opts):
        return "record-pending", opts
    if "--record" in opts and "--pending" not in opts \
            and all(k in opts for k in ("--run", "--attempt", "--plan-file", "--repo", "--out")):
        return "record", opts
    if "--unjudged" in opts and "--run" in opts and "--repo" in opts \
            and set(opts) <= {"--unjudged", "--run", "--attempt", "--repo", "--plan-file", "--apply"}:
        return "unjudged", opts
    if "--sound" in opts and "--run" in opts and "--repo" in opts \
            and set(opts) <= {"--sound", "--run", "--attempt", "--repo", "--apply"}:
        return "sound", opts
    judged, sound = "--judged-record", "--sound-record"
    if set(opts) - {"--apply"} == {"--unjudged", "--pending", "--repo", judged}:
        return "unjudged-pending", opts
    if set(opts) - {"--apply"} == {"--sound", "--pending", "--repo", judged, sound}:
        return "sound-pending", opts
    if set(opts) == {"--sound", "--owed", judged, sound}:
        return "sound-owed", opts
    return None


def main(argv: list[str]) -> int:
    call = parse_call(argv)
    if call is None:
        print(__doc__, file=sys.stderr)
        return 2
    cmd, opts = call
    if cmd == "selftest":
        return selftest()
    if cmd == "check":
        return cmd_check()
    if cmd == "simulate":
        return cmd_simulate(opts["--simulate"], opts.get("--rev", "HEAD"))
    if cmd == "table-key":
        print(table_key(ROOT, opts.get("--rev", "HEAD")))
        return 0
    if cmd == "made":
        return cmd_made(Path(opts["--plan-file"]))
    if cmd == "unjudged":
        return cmd_unjudged(opts["--repo"], opts["--run"], int(opts["--attempt"]) if opts.get("--attempt") else None,
                            Path(opts["--plan-file"]) if opts.get("--plan-file") else None, "--apply" in opts)
    if cmd == "sound":
        return cmd_sound(opts["--repo"], opts["--run"], int(opts["--attempt"]) if opts.get("--attempt") else None,
                         "--apply" in opts)
    if cmd == "unjudged-pending":
        return cmd_unjudged_pending(opts["--repo"], Path(opts["--judged-record"]), "--apply" in opts)
    if cmd == "sound-pending":
        return cmd_sound_pending(opts["--repo"], Path(opts["--judged-record"]), Path(opts["--sound-record"]),
                                 "--apply" in opts)
    if cmd == "sound-owed":
        print(len(sound_owed(ReadRuns.load(Path(opts["--judged-record"])),
                             ReadRuns.load(Path(opts["--sound-record"])))))
        return 0
    if cmd == "record-pending":
        return cmd_record_pending(opts["--repo"], opts.get("--manifest"), Path(opts["--out"]))
    if cmd == "record":
        return cmd_record(opts["--repo"], opts["--run"], int(opts["--attempt"]), Path(opts["--plan-file"]),
                          opts.get("--manifest"), Path(opts["--out"]))

    def plan() -> int:
        return cmd_plan(opts["--workflow"], Path(opts["--out"]), opts.get("--manifest"), "--audit" in opts,
                        opts.get("--rev", "HEAD"), opts.get("--run", ""), opts.get("--repo"),
                        "--apply" in opts)
    if "--profile" not in opts:
        return plan()
    import cProfile
    import pstats

    profile = cProfile.Profile()
    rc = profile.runcall(plan)
    pstats.Stats(profile, stream=sys.stdout).sort_stats("cumulative").print_stats(40)
    return rc

if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
