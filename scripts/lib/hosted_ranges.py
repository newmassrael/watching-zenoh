#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4982 (no register item) -- a push run of `ci.yml` on `main` judges a range of commits, and a
red one is searched for the landing that made it red.

## The range (docs/design/hosted-verdict-flow.md, 2.6)

`ci.yml`'s push runs on `main` share one concurrency group that never cancels a run in flight:
one run runs, one waits, and a push replaces the waiting one, which ends `cancelled` with no job.
That is greedy batching one deep, and each run that ran judged every commit since the push run
before it that ran: `(H', H]` (`ranges`). The range is derived from the run list and the
first-parent history, never recorded, so it cannot disagree with either.

## What a run says of each lane

A lane is a step of a job that runs `bash scripts/run-ci.sh --layer <lane>` (`step_lanes`,
read from the workflow at the run's head); a job with no such step is one unit of its own,
`job:<name>`. A step that succeeded is a pass and one that failed a fail; a step skipped is no
verdict (`masked`), and is said so, never read as either, unless the run's plan reused a pass for
it (its `lane-plan` artifact, `scripts/lib/lane_verdicts.py`): a step or a job the plan skipped
because a hosted run passed it at the same key is that pass, named with the run it is from
(`reuse_of`, `Observation.reused`). A lane step runs whatever an earlier lane
of its job found and is skipped only when a prerequisite of its job failed (the job's `ready` step,
`lanes_gate.py` MASK); in a run of a tree before that rule, an earlier lane's red skipped it too.
Shards of a lane across jobs fold into one verdict (`fold`). Each attempt of a run is an
observation of its own at the run's commit.

## The verdict on each commit

A replaced run ends `cancelled`, and its commit would read as having no verdict. When a push run
that ran ends, `push-range-verdict.yml` sets its verdict on every commit of its range
(`--publish-pending`: every ended run not yet published, since a publishing that waited in its
workflow's group is replaced by the next) as a commit status of one context (`STATUS_CONTEXT`,
`publish_statuses`): the head's says the run is its own, every other commit's names the run and the
head that judged it in its place, and how many commits that run judged. The status is written from the derivation above at the moment the run ends, so a
reader of one commit (`gh api repos/<repo>/commits/<sha>/status`) is told by which run, and whether
inherited, without reading the run list. A run cancelled after it ran gives `error`: it judged
nothing to its end. The statuses are the derivation published, not a second source: a reader that
doubts one reads the ranges again.

## Finding the culprit (TAP's culprit finding)

For a unit red in the newest run that judged it, the search reads the push runs back to the
newest one that passed it, `G`, and the oldest red one after it, `F` (`red_span`): the culprit is
one of the first-parent commits of `(G, F]`. Only a commit that moves the unit's digest
(`lane_digest.py`, read with `F`'s declaration as the fleet's culprit search reads it) can have
made it red (`moved`); a `job:` unit has no digest, so every commit is a candidate. One candidate
is the culprit, named with nothing run. Several are bisected by running: the next commit to judge
(`postsubmit.bisect_step`) is asked of the night dispatcher as a run of the push jobs at that
commit ("CI", `night_dispatch.py --sha <c> --runs CI`), which it serves before the nights; each
step of the search is a later call of this, reading the verdicts the runs at each candidate left
(a push run whose head it is, or an asked "CI @ <c>"). The search is a function of the runs.

A named culprit becomes its repay: the round's files under `postsubmit/repay/<unit>/<F>/` of the
receipt store (`postsubmit.keep_repay`, the shape the fleet's search writes), with the Change-Id
of the item that landed it (`postsubmit.first_red`) and the `scripts/land.sh` line that files
them beside the fix.

## The change runs (docs/design/commit-verdicts.md)

A change run (`night_dispatch.CHANGES`, named `<title> @ <c>`) judges one commit of the branch, the
newest when it was asked, so landings that come faster than the runs leave commits between two
change runs that no run judged. `--culprits --change <title>` is the same search over the change
runs of one workflow: their observations ordered by the first-parent history (`by_history`), the
span between the newest commit that passed the unit and the oldest red one after it, the commits
that moved its digest, and the next one to judge asked of the dispatcher as a change run there
(`night_dispatch.py --sha <c> --runs "<title>"`). Each run of the search narrows the span itself,
since the answer at the asked commit is one more observation. A named culprit is set on its commit
as a commit status (`culprit_status`, context `CULPRIT_CONTEXT`), which `commit_verdict.py` reads
as the commit's `culprit_of`. night-dispatch.yml runs it when a change run ends red.

## Flakes and quarantine

Two observations of a unit at one commit that disagree (two attempts of a run, or a push run and an
asked run of its head) make the unit flaky there (`flaky`). A flaky observation is never read as a
pass or a fail by the search, which stops and names it. A unit `deploy/quarantine.json` holds at
the run's head (`quarantine_gate.active`) is left out of the red ones and printed with its entry,
whose `debt` is its repay item; the search does not run for it.

    hosted_ranges.py --repo <owner/name> [--since YYYY-MM-DD] [--json]
        one line per push run of main that ran since the day (default: the last 2 days): its
        range, its conclusion and its red units; JSON lines with --json
    hosted_ranges.py --repo <owner/name> --range <run id>
        the range of one run, one line (`ci.yml`'s nightly-verdict job prints its own)
    hosted_ranges.py --repo <owner/name> --publish <run id> [--apply]
        the verdict of an ended run set on each commit of its range as a commit status
        (`STATUS_CONTEXT`); without --apply it prints the statuses it would set
    hosted_ranges.py --repo <owner/name> --publish-pending <file> [--apply]
        the same of every push run that ended in the last 2 days and is not in the file, which
        those published, and those that ran no job, are then written to
    hosted_ranges.py --repo <owner/name> --culprits [--change <title>] [--unit <id>] [--since YYYY-MM-DD] [--apply]
        for each unit red in the newest run (or the one named): its span, the candidates by
        digest, and the culprit or the next commit to judge, one JSON line each; with --apply the
        next commit is asked of the dispatcher, and a named culprit's repay files are written; with
        --change, over the change runs of that title, and a named culprit is set as a commit status
    hosted_ranges.py --selftest

## A read that fails

The API answers a call now and then with a server error or a rate limit (`gh: Server Error (HTTP
502)`), which the next ask passes. Each `gh` call that fails so (`TRANSIENT`) is asked again after
a wait that doubles, five asks in all (`gh_call`); any other failure is final at once. A paged list
(the runs of a day, a run's jobs) that fails so at 100 a page is read again at 50, then at 25
(`read_pages`): a run with many jobs can outlast the API's own time at a large page on every ask,
and only the last size failing leaves it unread. A call that
still fails leaves out only what it reads, said as a line `unread` (a JSON line with `--json` and
`--culprits`): the runs of a day, whether a cancelled run ran, or one run's jobs. The rest is
judged. A run left out only widens a span, so a culprit named is still in it; but with `--apply`
nothing is asked or filed from such a reading (`applied: false`), since a run not read may judge
the commit the search would ask for, or show a flake. `--range` reads one range and has no rest:
a read that still fails ends it with 1.

Exit codes: 0 done (a red found is data, not a failure of this); 3 done, with some reads unread
(`PARTIAL`); 1 the runs or the history could not be read; 2 usage.
"""

from __future__ import annotations

import contextlib
import datetime as dt
import io
import json
import re
import subprocess
import sys
import time
from collections.abc import Callable
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = "ci.yml"
WORKFLOW_PATH = ".github/workflows/ci.yml"
BRANCH = "main"
#: The run of the push jobs at a commit the dispatcher is asked for (scripts/lib/nights.json).
ASKED = "CI"
#: A lane's step: the line `ci.yml` writes for one (runci_plan.LANE).
LANE = re.compile(r"^bash scripts/run-ci\.sh --layer ([A-Za-z0-9]+)$")
IN_FLIGHT = ("queued", "in_progress", "requested", "waiting", "pending")
STEP_VERDICT = {"success": "pass", "failure": "fail"}
JOB_VERDICT = {"success": "pass", "failure": "fail", "timed_out": "fail"}
#: How many days back the runs are read by default.
DAYS = 2
#: The name an asked run of the push jobs carries: `CI @ <sha>`.
ASKED_RUN = re.compile(r"^" + re.escape(ASKED) + r" @ ([0-9a-f]{40})$")
#: A failed `gh` call worth asking again, by the status gh prints (`gh: Server Error (HTTP 502)`):
#: a server error or a rate limit, which a later ask can pass. Any other failure is the answer.
TRANSIENT = re.compile(r"\bHTTP (5[0-9][0-9]|429)\b")
#: How many times one call is asked at most, and the first wait between two asks, doubled after
#: each and held at the last: 2, 4, 8 and 16 s, so a call gives up after about 30 s of waiting.
GH_ATTEMPTS = 5
GH_FIRST_WAIT = 2.0
GH_LAST_WAIT = 16.0
# The page sizes a paged list is read at, in turn: a list with many items (a run's jobs with their
# steps) can outlast the API's own time at a large page and be answered 502 at every ask, and the
# same list read at a smaller page passes. A size before the last is asked `WIDER_PAGE_ATTEMPTS`
# times, since its failure is the page's more often than the moment's; the last gets `GH_ATTEMPTS`.
PAGE_SIZES = (100, 50, 25)
WIDER_PAGE_ATTEMPTS = 2
#: The exit status of a reading some of whose reads still failed after the retries.
PARTIAL = 3
#: The context of the commit status that names a commit the first red of a unit, as the change
#: runs' bisection found it: `first red: <unit> (<change run title>)` (`culprit_status`).
CULPRIT_CONTEXT = "first red: {unit} ({title})"
#: The context of the commit status a push run's verdict is set on each commit of its range with.
STATUS_CONTEXT = "ci.yml push range"
#: A run's conclusion, as the state of the statuses of its range; a conclusion not here sets none.
STATUS_STATE = {"success": "success", "failure": "failure", "timed_out": "failure",
                "startup_failure": "failure", "cancelled": "error"}
#: The longest description a commit status takes (docs.github.com, "Create a commit status").
STATUS_DESCRIPTION_MAX = 140


class Range(NamedTuple):
    run: dict
    base: dict | None
    #: What lies between the run and its base that could not be read (`ranges`): a run there may
    #: have run, so the range may start later than its base's head.
    unread: tuple[str, ...] = ()


class Unread(Exception):
    """A read of the API that still failed after `GH_ATTEMPTS` asks."""

    def __init__(self, what: str, why: str) -> None:
        super().__init__(f"{what}: {why}")
        self.what = what
        self.why = why


class Observation(NamedTuple):
    """What one attempt of one run said of each unit at one commit."""
    run_id: int
    attempt: int
    commit: str
    units: dict[str, str | None]
    #: the units whose pass is one the run's plan reused, to the run and commit it is from
    reused: dict[str, str] = {}


class Reuse(NamedTuple):
    """What a run's plan reused: lane steps by (job name, step name), job units by job name, each
    to the run and commit whose pass it is."""
    steps: dict[tuple[str, str], str]
    jobs: dict[str, str]


NO_REUSE = Reuse({}, {})


# ---------------------------------------------------------------------------
# pure: ranges, verdicts, spans
# ---------------------------------------------------------------------------


def ran(run: dict, jobs: int | None) -> bool:
    """Whether a run judges a range: every run but one that ended cancelled with no job (replaced
    while it waited). A run still in flight will run, or be replaced and say so when it ends."""
    return not (run.get("status") not in IN_FLIGHT and run.get("conclusion") == "cancelled" and not jobs)


def ranges(runs: list[tuple[dict, int | None]]) -> list[Range]:
    """Each run that ran, newest first, with the run before it that ran (None for the oldest read):
    the run judges the commits after its base's head up to its own. An entry with `unread` (the
    runs of a day, or whether a cancelled run ran, that could not be read) is no run; it is named
    in the `unread` of the range it lies in."""
    kept: list[dict] = []
    gaps: list[tuple[str, ...]] = []
    pending: list[str] = []
    for run, jobs in runs:
        if run.get("unread"):
            pending.append(str(run["unread"]))
        elif ran(run, jobs):
            if kept:
                gaps[-1] = tuple(pending)
            kept.append(run)
            gaps.append(())
            pending = []
    if kept:
        gaps[-1] = tuple(pending)
    return [Range(run, kept[i + 1] if i + 1 < len(kept) else None, gaps[i]) for i, run in enumerate(kept)]


def step_lanes(doc: dict) -> dict[str, str]:
    """Each step name of the workflow that runs exactly one lane, to that lane; a name two steps of
    different lanes carry is left out, as a verdict by that name could be either's."""
    found: dict[str, set[str]] = {}
    for job in (doc.get("jobs") or {}).values():
        for step in (job or {}).get("steps") or []:
            lanes = [m.group(1) for m in (LANE.match(line.strip())
                                         for line in str((step or {}).get("run") or "").splitlines()) if m]
            name = (step or {}).get("name")
            if len(lanes) == 1 and isinstance(name, str):
                found.setdefault(name, set()).add(lanes[0])
    return {name: next(iter(lanes)) for name, lanes in found.items() if len(lanes) == 1}


def fold(verdicts: list[str | None]) -> str | None:
    """A unit's verdict from its shards' in one attempt: a fail if any failed, a pass if each one
    judged passed, None if none judged."""
    judged = [v for v in verdicts if v is not None]
    if "fail" in judged:
        return "fail"
    return "pass" if judged else None


def reuse_of(plan: dict | None) -> Reuse:
    """What the plan of a run (its `lane-plan.json`) reused; nothing for a run with no plan."""
    steps: dict[tuple[str, str], str] = {}
    held: dict[str, str] = {}
    for u in (plan or {}).get("units") or []:
        source = u.get("reused")
        if not source:
            continue
        said = f"run {source.get('run')} at {str(source.get('commit') or '')[:12]}"
        if u.get("lane"):
            steps[(str(u.get("job_name")), str(u.get("name")))] = said
        else:
            held[str(u.get("job_name"))] = said
    return Reuse(steps, held)


def unit_verdicts(jobs: list[dict], lanes: dict[str, str], reuse: Reuse = NO_REUSE
                  ) -> dict[int, dict[str, str | None]]:
    """Per attempt, each unit's verdict: a lane's from its steps, a job with no lane step as
    `job:<name>`. A step skipped or cancelled is None: it was not judged; one the run's plan
    skipped for a reused pass (`reuse`) is that pass, and so is each lane step of a job the plan
    skipped whole, which the run lists with no steps."""
    seen: dict[int, dict[str, list[str | None]]] = {}
    for job in jobs:
        attempt = int(job.get("run_attempt") or 1)
        units = seen.setdefault(attempt, {})
        name = str(job.get("name"))
        any_lane = False
        steps = job.get("steps") or [{"name": step, "conclusion": "skipped"}
                                     for (held_job, step) in reuse.steps if held_job == name]
        for step in steps:
            lane = lanes.get(str(step.get("name")))
            if lane is None:
                continue
            any_lane = True
            verdict = STEP_VERDICT.get(str(step.get("conclusion")))
            if verdict is None and str(step.get("conclusion")) == "skipped" and (name, str(step.get("name"))) in reuse.steps:
                verdict = "pass"
            units.setdefault(lane, []).append(verdict)
        if not any_lane:
            verdict = JOB_VERDICT.get(str(job.get("conclusion")))
            if verdict is None and str(job.get("conclusion")) == "skipped" and name in reuse.jobs:
                verdict = "pass"
            units.setdefault(f"job:{name}", []).append(verdict)
    return {attempt: {unit: fold(vs) for unit, vs in units.items()} for attempt, units in seen.items()}


def reused_sources(jobs: list[dict], lanes: dict[str, str], reuse: Reuse) -> dict[str, str]:
    """Each unit a reused pass stands for, to the run and commit it is from."""
    out = {f"job:{job}": said for job, said in reuse.jobs.items()}
    for (_, step), said in reuse.steps.items():
        lane = lanes.get(step)
        if lane is not None:
            out.setdefault(lane, said)
    return out


def flaky(observations: list[Observation]) -> dict[str, set[str]]:
    """Each unit with the commits where two observations of it disagree."""
    at: dict[tuple[str, str], set[str]] = {}
    for obs in observations:
        for unit, verdict in obs.units.items():
            if verdict is not None:
                at.setdefault((unit, obs.commit), set()).add(verdict)
    out: dict[str, set[str]] = {}
    for (unit, commit), verdicts in at.items():
        if len(verdicts) > 1:
            out.setdefault(unit, set()).add(commit)
    return out


def verdict_at(observations: list[Observation], unit: str, commit: str) -> str | None:
    """What the observations at a commit say of a unit: pass, fail, flaky (both) or None."""
    said = {obs.units.get(unit) for obs in observations if obs.commit == commit} - {None}
    if len(said) > 1:
        return "flaky"
    return next(iter(said), None)


class Span(NamedTuple):
    unit: str
    #: The newest commit a push run passed the unit at, before the red; None when no run read did.
    good: str | None
    #: The oldest commit after `good` a push run failed it at.
    first_red: str
    #: The newest commit a push run judged it at, red.
    newest: str


def red_span(unit: str, history: list[Observation], flakes: set[str]) -> Span | None:
    """`history` is the push runs' observations, oldest first. None when the newest judgement of the
    unit is not a fail. A pass at a flaky commit does not bound the span."""
    judged = [(obs.commit, obs.units.get(unit)) for obs in history if obs.units.get(unit) is not None]
    if not judged or judged[-1][1] != "fail":
        return None
    good, first = None, judged[-1][0]
    for commit, verdict in reversed(judged):
        if verdict == "pass" and commit not in flakes:
            good = commit
            break
        if verdict == "fail":
            first = commit
    return Span(unit, good, first, judged[-1][0])


def moved(span: list[str], good: str, digest_of: Callable[[str], str | None]) -> list[str]:
    """The commits of `span` (oldest first, after `good`) whose digest differs from the commit
    before them; one whose digest cannot be read is a candidate, as nothing says it did not move."""
    out: list[str] = []
    previous = digest_of(good)
    for commit in span:
        digest = digest_of(commit)
        if digest is None or previous is None or digest != previous:
            out.append(commit)
        previous = digest
    return out


class Step(NamedTuple):
    #: "named", "judge", "flaky", "masked", "unbounded" or "unmoved".
    word: str
    commit: str | None
    why: str


def search(span: Span, candidates: list[str], verdicts: dict[str, str | None],
           masked: set[str]) -> Step:
    """The culprit search's next step from what the runs say at each candidate. `masked` are the
    candidates a run reached but judged nothing of the unit at (its job stopped earlier)."""
    import postsubmit  # noqa: PLC0415 (the one bisection, the fleet's)

    if span.good is None:
        return Step("unbounded", None, f"no push run read passed {span.unit}; read further back (--since)")
    if not candidates:
        return Step("unmoved", None, f"no commit between {span.good[:12]} and {span.first_red[:12]} moved the "
                                     f"inputs of {span.unit}: a flake, the runner, or an input its key does not hold")
    if len(candidates) == 1:
        return Step("named", candidates[0], "named by its digest alone: no other commit between the two moved "
                                            "its inputs")
    for commit in candidates:
        if verdicts.get(commit) == "flaky":
            return Step("flaky", commit, f"{span.unit} passed and failed at {commit[:12]}; quarantine it before "
                                         "the search goes on")
    known = {c: (verdicts.get(c) if verdicts.get(c) in ("pass", "fail") else None) for c in candidates}
    word, commit = postsubmit.bisect_step(candidates, known)
    if word == "judge" and commit in masked:
        return Step("masked", commit, f"a run reached {commit[:12]} and judged nothing of {span.unit}: a "
                                      "prerequisite of its job failed, or, before lanes ran apart, an earlier "
                                      "lane")
    if word == "judge":
        return Step("judge", commit, f"{len(candidates)} commits moved its inputs; the push jobs run at "
                                     f"{commit[:12]} next")
    return Step("named", commit, f"found by bisecting the {len(candidates)} commits that moved its inputs")


def range_line(rng: Range, commits: list[str]) -> str:
    run = rng.run
    if rng.base is None:
        return f"run {run['id']} judges {run['head_sha'][:12]} and the commits before it no run read"
    if not commits:
        return f"run {run['id']} judges {run['head_sha'][:12]} alone (its base, run {rng.base['id']}, is the same commit)"
    line = (f"run {run['id']} judges {len(commits)} commit(s), {commits[-1][:12]}..{commits[0][:12]}, "
            f"after run {rng.base['id']} at {rng.base['head_sha'][:12]}")
    if rng.unread:
        line += f" (unless one of these that could not be read ran: {'; '.join(rng.unread)})"
    return line


class Status(NamedTuple):
    """A commit status to set: on `commit`, `state` with `description`."""
    commit: str
    state: str
    description: str


def publish_statuses(rng: Range, commits: list[str]) -> list[Status]:
    """The commit statuses that set an ended run's verdict on each commit of its range (`commits`,
    newest first; its head alone when it has no base). None while the run is in flight, and none
    for a conclusion `STATUS_STATE` does not map: the run has no verdict to set."""
    run = rng.run
    state = STATUS_STATE.get(str(run.get("conclusion")))
    if run.get("status") in IN_FLIGHT or state is None:
        return []
    head = run["head_sha"]
    judged = commits or [head]
    out = []
    for commit in judged:
        if commit == head:
            text = f"run {run['id']}, its own push run: {run['conclusion']}"
        else:
            text = (f"run {run['id']} at {head[:12]} judged it with {len(judged) - 1} other(s), its own "
                    f"replaced: {run['conclusion']}")
        out.append(Status(commit, state, text[:STATUS_DESCRIPTION_MAX]))
    return out


# ---------------------------------------------------------------------------
# reading: the API and the history
# ---------------------------------------------------------------------------


def gh_call(args: list[str], run: Callable[..., subprocess.CompletedProcess],
            sleep: Callable[[float], None], attempts: int = GH_ATTEMPTS) -> str:
    """`gh <args>`'s output. A failure `TRANSIENT` reads as passing is asked again after a wait
    that doubles (`GH_FIRST_WAIT` up to `GH_LAST_WAIT`), `attempts` asks in all, then raised
    as `Unread`; any other failure is raised at once, as `CalledProcessError`."""
    wait = GH_FIRST_WAIT
    what = "gh " + " ".join(args[:1] + [a for a in args[1:] if not a.startswith("-")][:1])
    for attempt in range(1, attempts + 1):
        done = run(["gh", *args], capture_output=True, text=True, check=False)
        if done.returncode == 0:
            return done.stdout
        said = (done.stderr or "").strip().splitlines()
        last = said[-1] if said else f"exit {done.returncode}"
        if not TRANSIENT.search(done.stderr or ""):
            raise subprocess.CalledProcessError(done.returncode, done.args, done.stdout, done.stderr)
        if attempt == attempts:
            raise Unread(what, f"{last}, {attempts} time{'s' if attempts > 1 else ''}")
        print(f"hosted-ranges: {what}: {last}; asked again in {wait:.0f} s ({attempt} of {attempts})",
              file=sys.stderr)
        sleep(wait)
        wait = min(wait * 2, GH_LAST_WAIT)
    raise AssertionError("unreachable: the last ask returns or raises")


def gh(*args: str) -> str:
    return gh_call(list(args), subprocess.run, time.sleep)


def read_pages(query: str, jq: str, run: Callable[..., subprocess.CompletedProcess] = subprocess.run,
               sleep: Callable[[float], None] = time.sleep) -> list[dict]:
    """Every item `jq` takes from each page of the list `query` (a path with its query string, no
    `per_page`), read at each of `PAGE_SIZES` in turn until one is read whole; unread
    (`Unread`, naming every size's failure) only when the last size is."""
    failed: list[str] = []
    for size in PAGE_SIZES:
        last = size == PAGE_SIZES[-1]
        try:
            return _lines(gh_call(["api", "--paginate", f"{query}&per_page={size}", "--jq", jq], run, sleep,
                                  GH_ATTEMPTS if last else WIDER_PAGE_ATTEMPTS))
        except Unread as err:
            failed.append(f"{size} a page: {err.why}")
            if last:
                raise Unread(err.what, "; ".join(failed)) from None
            print(f"hosted-ranges: {err.what}: {err.why} at {size} a page; read again at a smaller page",
                  file=sys.stderr)
    raise AssertionError("unreachable: the last size returns or raises")


def git(*args: str) -> str:
    return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True, check=True).stdout


def _lines(text: str) -> list[dict]:
    return [json.loads(line) for line in text.splitlines() if line.strip()]


def read_day(repo: str, day: dt.date) -> list[dict]:
    """The push runs of the workflow on the branch created on one day. A day at a time, as the API
    lists at most 1,000 runs of one filtered query."""
    query = (f"repos/{repo}/actions/workflows/{WORKFLOW}/runs?branch={BRANCH}&event=push"
             f"&created={day.isoformat()}")
    return read_pages(query, ".workflow_runs[]")


def newest_first(runs: list[dict]) -> list[dict]:
    return sorted(runs, key=lambda run: (run["created_at"], run["id"]), reverse=True)


def unread_entry(what: str, why: str, created_at: str) -> dict:
    """An entry of the run list for what could not be read, placed by `created_at` (`ranges`)."""
    return {"id": 0, "unread": what, "why": why, "created_at": created_at}


def read_push_runs(repo: str, since: dt.date) -> list[dict]:
    """The push runs of the workflow on the branch created on or after `since`, newest first. A day
    whose runs could not be read is an `unread_entry` at the day's end."""
    out: list[dict] = []
    day = dt.datetime.now(dt.timezone.utc).date()
    while day >= since:
        try:
            out += read_day(repo, day)
        except Unread as err:
            out.append(unread_entry(f"the push runs created on {day.isoformat()}", err.why,
                                    f"{day.isoformat()}T23:59:59Z"))
        day -= dt.timedelta(days=1)
    return newest_first(out)


def job_count(repo: str, run: dict) -> int | None:
    """How many jobs a run that ended cancelled has, the one fact `ran` needs; None for another run."""
    if run.get("conclusion") != "cancelled":
        return None
    return int(json.loads(gh("api", f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=1&filter=all"))["total_count"])


def counted(repo: str, run: dict) -> tuple[dict, int | None]:
    """A run with its `job_count`; a run whose count could not be read becomes an `unread_entry`,
    since whether it ran is not known."""
    if run.get("unread"):
        return run, None
    try:
        return run, job_count(repo, run)
    except Unread as err:
        return unread_entry(f"whether run {run['id']} ran (its jobs)", err.why, run["created_at"]), None


def read_jobs(repo: str, run_id: int) -> list[dict]:
    """Every job of every attempt of a run, with its steps."""
    return read_pages(f"repos/{repo}/actions/runs/{run_id}/jobs?filter=all", ".jobs[]")


def first_parents(base: str, head: str) -> list[str]:
    """The first-parent commits after `base` up to `head`, newest first."""
    return git("rev-list", "--first-parent", f"{base}..{head}").split()


_LANES: dict[str, dict[str, str]] = {}


def lanes_at(commit: str, path: str = WORKFLOW_PATH) -> dict[str, str]:
    """`step_lanes` of the workflow at `path` at a commit, read once per blob."""
    import yaml  # PyYAML, as night_dispatch.py --check reads the workflows

    blob = git("rev-parse", f"{commit}:{path}").strip()
    if blob not in _LANES:
        _LANES[blob] = step_lanes(yaml.safe_load(git("cat-file", "blob", blob)) or {})
    return _LANES[blob]


def read_plan(repo: str, run_id: int) -> dict | None:
    """The plan a run kept (its `lane-plan` artifact), or None for a run that kept none."""
    import tempfile

    with tempfile.TemporaryDirectory(prefix="hosted-ranges-plan-") as tmp:
        try:
            gh("run", "download", str(run_id), "--repo", repo, "--name", "lane-plan", "--dir", tmp)
        except subprocess.CalledProcessError:
            return None
        path = Path(tmp) / "lane-plan.json"
        return json.loads(path.read_text(encoding="utf-8")) if path.exists() else None


def observe(repo: str, run: dict, commit: str, path: str = WORKFLOW_PATH) -> list[Observation]:
    lanes = lanes_at(commit, path)
    jobs = read_jobs(repo, int(run["id"]))
    reuse = reuse_of(read_plan(repo, int(run["id"])))
    sources = reused_sources(jobs, lanes, reuse)
    return [Observation(int(run["id"]), attempt, commit, units,
                        {u: s for u, s in sources.items() if units.get(u) == "pass"})
            for attempt, units in sorted(unit_verdicts(jobs, lanes, reuse).items())]


def asked_runs(repo: str) -> list[tuple[dict, str]]:
    """The finished runs of the push jobs asked for at a commit (`CI @ <sha>`), with the commit."""
    query = f"repos/{repo}/actions/workflows/{WORKFLOW}/runs?branch={BRANCH}&event=workflow_dispatch&per_page=100"
    out = []
    for run in json.loads(gh("api", query))["workflow_runs"]:
        m = ASKED_RUN.match(str(run.get("display_title", "")))
        if m and run.get("status") == "completed":
            out.append((run, m.group(1)))
    return out


def change_runs(repo: str, workflow: str, title: str, since: dt.date) -> list[tuple[dict, str]]:
    """The finished change runs named `<title> @ <c>` of `workflow` on the branch created on or after
    `since`, each with its commit `c`."""
    named = re.compile("^" + re.escape(title) + r" @ ([0-9a-f]{40})$")
    query = (f"repos/{repo}/actions/workflows/{workflow}/runs?branch={BRANCH}&event=workflow_dispatch"
             f"&created=%3E%3D{since.isoformat()}")
    out = []
    for run in read_pages(query, ".workflow_runs[]"):
        m = named.match(str(run.get("display_title", "")))
        if m and run.get("status") == "completed":
            out.append((run, m.group(1)))
    return out


def by_history(observations: list[Observation], order: list[str]) -> list[Observation]:
    """The observations in the order of their commits in `order` (first-parent commits, newest
    first), oldest first, and of one commit by run and attempt; one of a commit `order` does not
    hold (not on the branch's first-parent line) is left out, as no span can be read across it."""
    at = {commit: i for i, commit in enumerate(order)}
    kept = [o for o in observations if o.commit in at]
    return sorted(kept, key=lambda o: (-at[o.commit], o.run_id, o.attempt))


def culprit_status(unit: str, title: str, span: Span, culprit: str, candidates: int) -> tuple[str, Status]:
    """The context and the commit status that name `culprit` the first red of `unit`."""
    text = (f"the first red of {unit}: bisected by {title} runs over {candidates} commit(s) that moved it "
            f"after {span.good[:12] if span.good else 'none'}, red at {span.first_red[:12]}")
    return CULPRIT_CONTEXT.format(unit=unit, title=title), Status(culprit, "failure", text[:STATUS_DESCRIPTION_MAX])


def read_ranges(repo: str, since: dt.date) -> tuple[list[Range], list[dict]]:
    """The ranges, and each `unread_entry` of the run list in the order read."""
    entries = [counted(repo, run) for run in read_push_runs(repo, since)]
    return ranges(entries), [run for run, _ in entries if run.get("unread")]


def gather(found: list[Range], asked: list[tuple[dict, str]],
           look: Callable[[dict, str], list[Observation]]) -> tuple[list[Observation], list[Observation], list[dict]]:
    """The observations of the ranges' runs, oldest first, and of the asked runs, with an
    `unread_entry` for each run whose jobs could not be read. A run left out only widens a span
    (`red_span` bounds it by the runs read), so the rest is still judged."""
    unread: list[dict] = []

    def read(run: dict, commit: str) -> list[Observation]:
        try:
            return look(run, commit)
        except Unread as err:
            unread.append(unread_entry(f"the jobs of run {run['id']} at {commit[:12]}", err.why,
                                       str(run.get("created_at", ""))))
            return []
    history = [o for rng in reversed(found) for o in read(rng.run, rng.run["head_sha"])]
    asked_seen = [o for run, commit in asked for o in read(run, commit)]
    return history, asked_seen, unread


def unread_doc(entry: dict) -> dict:
    return {"step": "unread", "what": entry["unread"], "why": entry["why"]}


def range_doc(rng: Range, commits: list[str], units: dict[str, str | None] | None,
              reused: dict[str, str] | None = None) -> dict:
    doc = {"run": rng.run["id"], "head": rng.run["head_sha"], "status": rng.run.get("status"),
           "conclusion": rng.run.get("conclusion"), "created_at": rng.run.get("created_at"),
           "base": rng.base["id"] if rng.base else None,
           "base_head": rng.base["head_sha"] if rng.base else None,
           "commits": len(commits), "first": commits[-1] if commits else None,
           "last": commits[0] if commits else None}
    if rng.unread:
        doc["unread_between"] = list(rng.unread)
    if units is not None:
        doc["red"] = sorted(unit for unit, verdict in units.items() if verdict == "fail")
    if reused:
        doc["reused"] = dict(sorted(reused.items()))
    return doc


def say_unread(entry: dict, as_json: bool) -> None:
    doc = unread_doc(entry)
    print(json.dumps(doc, sort_keys=True) if as_json else f"unread: {doc['what']} ({doc['why']})")


def cmd_list(repo: str, since: dt.date, as_json: bool) -> int:
    found, unread = read_ranges(repo, since)
    for entry in unread:
        say_unread(entry, as_json)
    for rng in found:
        commits = first_parents(rng.base["head_sha"], rng.run["head_sha"]) if rng.base else []
        units = None
        if rng.run.get("status") not in IN_FLIGHT:
            seen, _, missed = gather([rng], [], lambda run, commit: observe(repo, run, commit))
            for entry in missed:
                say_unread(entry, as_json)
            unread += missed
            units = seen[-1].units if seen else ({} if not missed else None)
        doc = range_doc(rng, commits, units, seen[-1].reused if seen else None)
        if as_json:
            print(json.dumps(doc, sort_keys=True))
        else:
            red = f"; red: {', '.join(doc['red'])}" if doc.get("red") else ""
            print(f"{range_line(rng, commits)}; {doc['conclusion'] or doc['status']}{red}")
    return PARTIAL if unread else 0


def find_range(repo: str, run_id: int) -> tuple[Range, list[str]] | None:
    """The range of one run and its commits: the push runs are read a day at a time back from today
    until the run and the run that ran before it are both found; None when they are not in 14 days,
    or when the run did not run (it was replaced)."""
    day = dt.datetime.now(dt.timezone.utc).date()
    counted: dict[int, tuple[dict, int | None]] = {}
    for _ in range(14):
        for run in read_day(repo, day):
            counted[int(run["id"])] = (run, job_count(repo, run))
        for rng in ranges([counted[int(run["id"])] for run in newest_first([r for r, _ in counted.values()])]):
            if int(rng.run["id"]) == run_id and rng.base is not None:
                return rng, first_parents(rng.base["head_sha"], rng.run["head_sha"])
        day -= dt.timedelta(days=1)
    return None


def cmd_range(repo: str, run_id: int) -> int:
    """The range of one run, one line."""
    found = find_range(repo, run_id)
    if found is None:
        print(f"hosted-ranges: run {run_id} and the run before it that ran were not found in 14 days of push runs")
        return 1
    print(range_line(*found))
    return 0


def cmd_publish(repo: str, run_id: int, apply: bool) -> int:
    """Set an ended run's verdict on each commit of its range (`publish_statuses`); a dry run
    prints the statuses. Exit 0, or 1 when the range was not found or a status was refused."""
    run = json.loads(gh("api", f"repos/{repo}/actions/runs/{run_id}"))
    if not ran(run, job_count(repo, run)):
        print(f"hosted-ranges: run {run_id} was replaced while it waited and ran no job: it judged nothing, and "
              "the run that ran after it sets the verdict of its commits")
        return 0
    found = find_range(repo, run_id)
    if found is None:
        print(f"hosted-ranges: run {run_id} and the run before it that ran were not found in 14 days of push "
              "runs: no status set")
        return 1
    rng, commits = found
    print(range_line(rng, commits))
    statuses = publish_statuses(rng, commits)
    if not statuses:
        print(f"hosted-ranges: run {run_id} has no verdict to set ({rng.run.get('status')}, "
              f"{rng.run.get('conclusion')})")
        return 0
    return 1 if set_statuses(repo, rng, statuses, apply) else 0


def set_statuses(repo: str, rng: Range, statuses: list[Status], apply: bool) -> int:
    """Sets the statuses of a run's range, or prints them in a dry run: how many were refused."""
    target = str(rng.run.get("html_url", ""))
    refused = 0
    for status in statuses:
        if not apply:
            print(f"would set {status.state} on {status.commit[:12]}: {status.description}")
            continue
        try:
            gh("api", "-X", "POST", f"repos/{repo}/statuses/{status.commit}", "-f", f"state={status.state}",
               "-f", f"context={STATUS_CONTEXT}", "-f", f"description={status.description}",
               "-f", f"target_url={target}")
            print(f"set {status.state} on {status.commit[:12]}: {status.description}")
        except (subprocess.CalledProcessError, Unread) as err:
            refused += 1
            print(f"hosted-ranges: the status of {status.commit[:12]} was not set: {err}")
    return refused


def known_count(run: dict, held: dict[str, dict]) -> tuple[bool, int | None]:
    """Whether a run's `job_count` is known without asking, and the count: a run that did not end
    cancelled needs none, and a run read before says whether it ran."""
    if run.get("unread") or run.get("conclusion") != "cancelled":
        return True, None
    got = held.get(str(run["id"]))
    if got is None or int(got.get("attempt") or 0) < int(run.get("run_attempt") or 1):
        return False, None
    return True, 1 if got.get("ran") else 0


def publishable(counts: list[tuple[dict, int | None]], todo: list[dict]) -> tuple[list[dict], list[Range], list[dict]]:
    """The runs of `todo` that ran no job, the ranges of those that ran, and the runs whose range
    `counts` does not hold whole: the run before it that ran is older, or a run between them, or the
    run's own count, could not be read."""
    count_of = {int(run["id"]): n for run, n in counts if not run.get("unread")}
    range_of = {int(rng.run["id"]): rng for rng in ranges(counts)}
    replaced, whole, short = [], [], []
    for run in todo:
        run_id = int(run["id"])
        rng = range_of.get(run_id)
        if run_id in count_of and not ran(run, count_of[run_id]):
            replaced.append(run)
        elif rng is None or rng.base is None or rng.unread:
            short.append(run)
        else:
            whole.append(rng)
    return replaced, whole, short


def cmd_publish_pending(repo: str, record_file: Path, apply: bool) -> int:
    """`cmd_publish` of every push run that ended in the last `DAYS` and that `record_file` does not
    hold at its attempt, oldest first. One whose range cannot be read, or whose status was refused,
    stays out of the file and is asked again by the next call; the exit is then 1."""
    import lane_verdicts  # noqa: PLC0415 (the runs a listener has read, one reader for all)

    record = lane_verdicts.ReadRuns.load(record_file)
    since = dt.datetime.now(dt.timezone.utc).date() - dt.timedelta(days=DAYS)
    runs = read_push_runs(repo, since)
    counts = []
    for run in runs:
        known, n = known_count(run, record.runs)
        counts.append((run, n) if known else counted(repo, run))
    todo = lane_verdicts.pending_runs(runs, record.runs, repo, len(runs))
    replaced, found, short = publishable(counts, todo)
    for run in replaced:
        record = record.plus(run, False)
    whole = [(rng, None) for rng in found]
    rc = 0
    for run in short:
        try:
            got = find_range(repo, int(run["id"]))
        except Unread as err:
            got, why = None, str(err)
        else:
            why = "the run before it that ran was not found in 14 days of push runs"
        if got is None:
            print(f"hosted-ranges: the range of run {run['id']} is not known ({why}): no status set")
            rc = 1
        else:
            whole.append(got)
    for rng, commits in sorted(whole, key=lambda pair: (pair[0].run["created_at"], int(pair[0].run["id"]))):
        commits = first_parents(rng.base["head_sha"], rng.run["head_sha"]) if commits is None else commits
        print(range_line(rng, commits))
        if set_statuses(repo, rng, publish_statuses(rng, commits), apply):
            rc = 1
        elif apply:
            record = record.plus(rng.run, True)
    record.save(record_file)
    print(f"hosted-ranges: {len(whole)} run(s) published, {len(replaced)} that ran no job")
    return rc


def quarantined(unit: str, head: str, digest_of: Callable[[str], str | None]) -> dict | None:
    """The entry of the quarantine list at `head` that holds the unit there, if any."""
    import quarantine_gate  # noqa: PLC0415

    try:
        text = git("show", f"{head}:{quarantine_gate.QUARANTINE}")
    except subprocess.CalledProcessError:
        return None
    entries, _ = quarantine_gate.load(text)
    if not any(e.get("lane") in (unit, unit.split(":", 1)[0]) for e in entries):
        return None
    return quarantine_gate.active(entries, unit, digest_of(head) or "", dt.datetime.now(dt.timezone.utc).date())


def digests_for(unit: str, tip: str) -> Callable[[str], str | None]:
    """D(unit, c) read with `tip`'s declaration, as the fleet's culprit search reads it and kept
    where it keeps them (`postsubmit.Digests`); None for a `job:` unit or a lane the tree does not
    declare."""
    if unit.startswith("job:"):
        return lambda commit: None
    import gate_ledger as ledger  # noqa: PLC0415
    import postsubmit  # noqa: PLC0415

    try:
        reader = postsubmit.Digests(ROOT, postsubmit.LaneReader(ROOT), unit, tip)
    except (ledger.LedgerError, subprocess.CalledProcessError) as err:
        print(f"hosted-ranges: no digest of {unit} at {tip[:12]} ({err}); every commit is a candidate",
              file=sys.stderr)
        return lambda commit: None

    def read(commit: str) -> str | None:
        try:
            return reader(commit)
        except (ledger.LedgerError, subprocess.CalledProcessError):
            return None
    return read


def cmd_culprits(repo: str, since: dt.date, only: str | None, apply: bool, change: str | None = None) -> int:
    import night_dispatch  # noqa: PLC0415
    import postsubmit  # noqa: PLC0415

    asked_title = ASKED
    if change is None:
        read, unread = read_ranges(repo, since)
        found = [rng for rng in read if rng.run.get("status") not in IN_FLIGHT]
        try:
            asked_list = asked_runs(repo)
        except Unread as err:
            asked_list = []
            unread.append(unread_entry("the asked runs of the push jobs", err.why, ""))
        history, asked, missed = gather(found, asked_list, lambda run, commit: observe(repo, run, commit))
    else:
        series = next((c for c in night_dispatch.CHANGES if c.title == change), None)
        if series is None:
            print(f"hosted-ranges: no change run is named {change!r}: {[c.title for c in night_dispatch.CHANGES]}",
                  file=sys.stderr)
            return 2
        asked_title, path, unread = series.title, f".github/workflows/{series.workflow}", []
        try:
            runs = change_runs(repo, series.workflow, series.title, since)
        except Unread as err:
            runs = []
            unread.append(unread_entry(f"the {series.title} runs", err.why, ""))
        _, seen, missed = gather([], runs, lambda run, commit: observe(repo, run, commit, path))
        history, asked = by_history(seen, git("rev-list", "--first-parent", "HEAD").split()), []
    unread += missed
    for entry in unread:
        print(json.dumps(unread_doc(entry), sort_keys=True))
    # A reading with a hole is still judged: a run left out only widens a span. Acting on it is
    # not: a run that was not read may already judge the commit the search would ask for, or show
    # a flake that would stop it, so --apply asks and files nothing until every read is whole.
    acting = apply and not unread
    every = history + asked
    flakes = flaky(every)
    newest = history[-1].units if history else {}
    units = [only] if only else sorted(u for u, v in newest.items() if v == "fail")
    for unit in units:
        span = red_span(unit, history, flakes.get(unit, set()))
        if span is None:
            print(json.dumps({"unit": unit, "step": "not red", "why": "the newest run that judged it did not fail it"}))
            continue
        digest_of = digests_for(unit, span.first_red)
        held = quarantined(unit, span.newest, digest_of)
        if held is not None:
            print(json.dumps({"unit": unit, "step": "quarantined", "debt": held.get("debt"),
                              "expires": held.get("expires")}, sort_keys=True))
            continue
        commits = list(reversed(first_parents(span.good, span.first_red))) if span.good else []
        candidates = moved(commits, span.good, digest_of) if span.good else []
        verdicts = {c: verdict_at(every, unit, c) for c in candidates}
        masked = {c for c in candidates if verdicts[c] is None and any(o.commit == c for o in every)}
        step = search(span, candidates, verdicts, masked)
        doc = {"unit": unit, "good": span.good, "first_red": span.first_red, "newest": span.newest,
               "span": len(commits), "candidates": candidates, "step": step.word, "commit": step.commit,
               "why": step.why, "flaky_at": sorted(flakes.get(unit, set()))}
        if apply and not acting and step.word in ("named", "judge"):
            doc["applied"] = False
            doc["why_not_applied"] = f"{len(unread)} read(s) could not be read; --apply acts on a whole reading"
        if step.word == "named" and acting and change is not None:
            context, status = culprit_status(unit, asked_title, span, str(step.commit), len(candidates))
            gh("api", "-X", "POST", f"repos/{repo}/statuses/{status.commit}", "-f", f"state={status.state}",
               "-f", f"context={context}", "-f", f"description={status.description}")
            doc["status"] = context
        elif step.word == "named" and acting:
            rows = [(span.good, digest_of(span.good) or "", "pass")]
            rows += [(c, digest_of(c) or "", str(verdicts[c])) for c in candidates if verdicts.get(c)]
            if rows[-1][0] != span.first_red:
                rows.append((span.first_red, digest_of(span.first_red) or "", "fail"))
            here, _ = postsubmit.keep_repay(ROOT, unit, span.first_red, span.good, step.commit, candidates,
                                            verdicts, rows, len(commits))
            doc["landing"], doc["change_id"] = postsubmit.first_red(ROOT, unit, span.first_red)
            doc["repay"] = str(here)
            print(postsubmit.repay_line(here), file=sys.stderr)
        if step.word == "judge" and acting:
            doc["ask"] = night_dispatch.ask(repo, step.commit, [asked_title], True)
        print(json.dumps(doc, sort_keys=True))
    return PARTIAL if unread else 0


# ---------------------------------------------------------------------------
# the selftest and the command line
# ---------------------------------------------------------------------------


def selftest() -> int:
    failed = total = 0

    def check(name: str, ok: bool, detail: object = "") -> None:
        nonlocal failed, total
        total += 1
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}{f' ({detail})' if detail and not ok else ''}")

    def run(run_id: int, sha: str, conclusion: str | None = "failure", status: str = "completed") -> dict:
        return {"id": run_id, "head_sha": sha, "status": status, "conclusion": conclusion,
                "created_at": f"2026-12-08T{run_id:02d}:00:00Z"}

    # Red if a replaced run is read as a verdict, a run that ran is lost, or a range starts at the
    # wrong run.
    runs = [(run(9, "i", status="in_progress", conclusion=None), None), (run(8, "h", "cancelled"), 0),
            (run(7, "g"), None), (run(6, "f", "cancelled"), 0), (run(5, "e", "cancelled"), 12),
            (run(4, "d", "success"), None)]
    got = [(r.run["id"], r.base["id"] if r.base else None) for r in ranges(runs)]
    check("each run that ran judges from the run before it that ran; a replaced run is none",
          got == [(9, 7), (7, 5), (5, 4), (4, None)], got)
    check("a run cancelled after it ran a job is a run that ran", ran(run(5, "e", "cancelled"), 12))
    check("a run cancelled with no job was replaced", not ran(run(6, "f", "cancelled"), 0))
    # Red if a lane is read from a step that runs two lanes, or a name two lanes share.
    doc = {"jobs": {"a": {"steps": [{"name": "Layer C1", "run": "bash scripts/run-ci.sh --layer C1"},
                                    {"name": "Two", "run": "bash scripts/run-ci.sh --layer A\n"
                                                           "bash scripts/run-ci.sh --layer B"},
                                    {"name": "Setup", "run": "apt-get install x"},
                                    {"name": "Same", "run": "bash scripts/run-ci.sh --layer X"}]},
                    "b": {"steps": [{"name": "Same", "run": "bash scripts/run-ci.sh --layer Y"},
                                    {"name": "Layer C1", "run": "bash scripts/run-ci.sh --layer C1"}]}}}
    check("a step of one lane is that lane; two lanes, no lane, or a shared name is none",
          step_lanes(doc) == {"Layer C1": "C1"}, step_lanes(doc))
    lanes = {"Layer C1": "C1", "Layer C2": "C2"}
    jobs = [{"name": "j", "run_attempt": 1, "conclusion": "failure",
             "steps": [{"name": "Setup", "conclusion": "success"}, {"name": "Layer C1", "conclusion": "failure"},
                       {"name": "Layer C2", "conclusion": "skipped"}]},
            {"name": "win", "run_attempt": 1, "conclusion": "failure", "steps": [{"name": "build", "conclusion": "failure"}]},
            {"name": "k", "run_attempt": 2, "conclusion": "success",
             "steps": [{"name": "Layer C1", "conclusion": "success"}]}]
    got = unit_verdicts(jobs, lanes)
    check("a failed lane step is a fail, a skipped one no verdict, a job of no lane its own unit",
          got.get(1) == {"C1": "fail", "C2": None, "job:win": "fail"}, got)
    check("each attempt is its own observation", got.get(2) == {"C1": "pass"}, got)
    plan = {"units": [{"lane": "C2", "job_name": "j", "name": "Layer C2", "reused": {"run": 5, "commit": "c" * 40}},
                      {"lane": "C1", "job_name": "whole", "name": "Layer C1", "reused": {"run": 6, "commit": "d" * 40}},
                      {"lane": "", "job_name": "mac", "name": "", "reused": {"run": 7, "commit": "e" * 40}},
                      {"lane": "C1", "job_name": "j", "name": "Layer C1", "reused": None}]}
    reuse = reuse_of(plan)
    skipped = jobs[:1] + [{"name": "whole", "run_attempt": 1, "conclusion": "skipped", "steps": []},
                          {"name": "mac", "run_attempt": 1, "conclusion": "skipped", "steps": []},
                          {"name": "linux", "run_attempt": 1, "conclusion": "skipped", "steps": []}]
    got = unit_verdicts(skipped, lanes, reuse)
    # Red if a pass the plan reused reads as no verdict, or a step skipped for another reason as a pass.
    check("a step or a job the plan skipped for a reused pass is that pass; a run's own red still counts",
          got.get(1) == {"C1": "fail", "C2": "pass", "job:mac": "pass", "job:linux": None}, got)
    check("a reused pass names the run and the commit it is from",
          reused_sources(skipped, lanes, reuse) == {"C2": "run 5 at cccccccccccc", "C1": "run 6 at dddddddddddd",
                                                    "job:mac": "run 7 at eeeeeeeeeeee"})
    check("a run with no plan reused nothing", reuse_of(None) == NO_REUSE and unit_verdicts(jobs, lanes, reuse_of(None))
          == unit_verdicts(jobs, lanes))
    check("a lane's shards fold: one fail is a fail", fold(["pass", "fail", None]) == "fail")
    check("every judged shard passed is a pass", fold(["pass", None]) == "pass")
    check("no shard judged is no verdict", fold([None, None]) is None)
    # Red if a flake is missed or two commits' verdicts are taken for one commit's.
    obs = [Observation(1, 1, "a", {"C1": "pass"}), Observation(2, 1, "b", {"C1": "fail", "C2": "fail"}),
           Observation(2, 2, "b", {"C1": "pass", "C2": "fail"}), Observation(3, 1, "c", {"C1": "fail"})]
    check("a pass and a fail at one commit are a flake there, and only there", flaky(obs) == {"C1": {"b"}}, flaky(obs))
    check("a flaky commit reads as flaky", verdict_at(obs, "C1", "b") == "flaky")
    check("a commit no run judged reads as none", verdict_at(obs, "C1", "z") is None)
    # Red if the span is bounded by a flaky pass or misses the first red run.
    history = [Observation(1, 1, "a", {"L": "pass"}), Observation(2, 1, "b", {"L": "fail"}),
               Observation(3, 1, "c", {"L": None}), Observation(4, 1, "d", {"L": "fail"})]
    check("the span runs from the newest pass to the oldest red after it",
          red_span("L", history, set()) == Span("L", "a", "b", "d"), red_span("L", history, set()))
    check("a pass at a flaky commit does not bound it",
          red_span("L", history, {"a"}) == Span("L", None, "b", "d"))
    check("a unit whose newest verdict is a pass is not red",
          red_span("L", history + [Observation(5, 1, "e", {"L": "pass"})], set()) is None)
    check("a unit never judged is not red", red_span("M", history, set()) is None)
    # Red if the change runs' observations are not put in the order of the first-parent history (a
    # bisection's answer at an older commit is made after the head's run), or a commit off it is kept.
    order = ["d", "c", "b", "a"]
    later = [Observation(4, 1, "d", {"L": "fail"}), Observation(1, 1, "a", {"L": "pass"}),
             Observation(9, 1, "b", {"L": "fail"}), Observation(7, 1, "x", {"L": "pass"}),
             Observation(8, 1, "c", {"L": None})]
    ordered = by_history(later, order)
    check("change runs are read in the order of the history, a commit off it left out",
          [o.commit for o in ordered] == ["a", "b", "c", "d"], [o.commit for o in ordered])
    check("an asked change run narrows the span to the commit it judged",
          red_span("L", by_history(later[:2], order), set()) == Span("L", "a", "d", "d")
          and red_span("L", ordered, set()) == Span("L", "a", "b", "d"))
    context, status = culprit_status("L", "CI change", Span("L", "a" * 40, "b" * 40, "d" * 40), "b" * 40, 2)
    # Red if the culprit's status is not keyed by its unit and run, or is not a failure on the culprit.
    check("a culprit is set on its commit as a failure of a context naming the unit and the change run",
          context == "first red: L (CI change)" and status.commit == "b" * 40 and status.state == "failure"
          and len(status.description) <= STATUS_DESCRIPTION_MAX, (context, status))
    # Red if a commit that did not move the digest is a candidate, or one that cannot be read is not.
    digests = {"g": "1", "c1": "1", "c2": "2", "c3": "2", "c4": None, "c5": "3"}
    got = moved(["c1", "c2", "c3", "c4", "c5"], "g", digests.get)
    check("only the commits that move the digest, and one whose digest cannot be read, are candidates",
          got == ["c2", "c4", "c5"], got)
    check("a unit with no digest makes every commit a candidate",
          moved(["c1", "c2"], "g", lambda c: None) == ["c1", "c2"])
    # Red if the search names a culprit it has not proven, runs where the digest already names one,
    # or goes on past a flake.
    span = Span("L", "g", "c5", "c5")
    check("one candidate is the culprit, with nothing run", search(span, ["c5"], {}, set()).word == "named")
    got = search(span, ["c2", "c4", "c5"], {}, set())
    check("several are bisected: the middle one is judged next", (got.word, got.commit) == ("judge", "c2"), got)
    got = search(span, ["c2", "c4", "c5"], {"c2": "pass"}, set())
    check("a pass moves the search past it", (got.word, got.commit) == ("judge", "c4"), got)
    got = search(span, ["c2", "c4", "c5"], {"c2": "pass", "c4": "pass"}, set())
    check("the red candidate after the last pass is the culprit", (got.word, got.commit) == ("named", "c5"), got)
    got = search(span, ["c2", "c4", "c5"], {"c4": "fail", "c2": "fail"}, set())
    check("the oldest red candidate is the culprit", (got.word, got.commit) == ("named", "c2"), got)
    got = search(span, ["c2", "c4", "c5"], {"c4": "flaky"}, set())
    check("a flaky candidate stops the search", (got.word, got.commit) == ("flaky", "c4"), got)
    got = search(span, ["c2", "c4", "c5"], {}, {"c2"})
    check("a candidate a run reached but did not judge is said, not asked for again",
          (got.word, got.commit) == ("masked", "c2"), got)
    check("no pass read: the search cannot be bounded",
          search(Span("L", None, "c5", "c5"), [], {}, set()).word == "unbounded")
    check("no commit moved the inputs: no culprit", search(span, [], {}, set()).word == "unmoved")
    check("a range names its count and its ends",
          range_line(Range(run(7, "g"), run(5, "e")), ["g", "f"]).startswith("run 7 judges 2 commit(s), f..g"))

    # A gh that answers with the given (status, stderr) in turn, and the waits between asks.
    def answering(answers: list[tuple[int, str]]) -> tuple[Callable[..., subprocess.CompletedProcess], list]:
        calls: list[list[str]] = []

        def answer(argv: list[str], **_: object) -> subprocess.CompletedProcess:
            status, said = answers[min(len(calls), len(answers) - 1)]
            calls.append(argv)
            return subprocess.CompletedProcess(argv, status, "out" if status == 0 else "", said)
        return answer, calls

    # Red if a server error or a rate limit ends the reading at once, or the waits do not double.
    waits: list[float] = []
    answer, calls = answering([(1, "gh: Server Error (HTTP 502)"), (1, "gh: HTTP 429: rate limited"), (0, "")])
    got = gh_call(["api", "x"], answer, waits.append)
    check("a 502 and a 429 are asked again, and the ask that passes is the answer",
          (got, len(calls), waits) == ("out", 3, [2.0, 4.0]), (got, calls, waits))
    # Red if the asks are not bounded, or one that never passes is not said as unread.
    waits = []
    answer, calls = answering([(1, "gh: Server Error (HTTP 503)")])
    try:
        gh_call(["api", "repos/o/r/actions/runs/7/jobs"], answer, waits.append)
        got = None
    except Unread as err:
        got = err
    check("a 5xx on every ask is unread after the last ask, the waits doubling and held",
          got is not None and len(calls) == GH_ATTEMPTS and waits == [2.0, 4.0, 8.0, 16.0]
          and "HTTP 503" in got.why and "runs/7/jobs" in got.what, (got, len(calls), waits))
    # Red if a failure no later ask can pass (a missing run, a refused token) is asked again.
    waits = []
    answer, calls = answering([(1, "gh: Not Found (HTTP 404)")])
    try:
        gh_call(["api", "x"], answer, waits.append)
        got = None
    except subprocess.CalledProcessError as err:
        got = err
    check("a 404 is final at the first ask", got is not None and len(calls) == 1 and waits == [],
          (got, calls, waits))

    # A gh whose list answers 502 at every page size above `passes` and lists two items at the rest.
    def paged(passes: int) -> tuple[Callable[..., subprocess.CompletedProcess], list[str]]:
        asked: list[str] = []

        def answer(argv: list[str], **_: object) -> subprocess.CompletedProcess:
            size = int(re.search(r"per_page=(\d+)", argv[3]).group(1))
            asked.append(f"{size}")
            if size > passes:
                return subprocess.CompletedProcess(argv, 1, "", "gh: Server Error (HTTP 502)")
            return subprocess.CompletedProcess(argv, 0, '{"id": 1}\n{"id": 2}\n', "")
        return answer, asked

    # Red if a list that fails only at a large page is left unread, or is not read at a smaller one.
    answer, asked = paged(50)
    waits = []
    with contextlib.redirect_stderr(io.StringIO()):
        got = read_pages("repos/o/r/actions/runs/7/jobs?filter=all", ".jobs[]", answer, waits.append)
    check("a list answered 502 only at the large page is read whole at a smaller one",
          got == [{"id": 1}, {"id": 2}] and asked == ["100"] * WIDER_PAGE_ATTEMPTS + ["50"], (got, asked))
    # Red if a list is unread before its last size failed, or its reason drops a size's failure.
    answer, asked = paged(0)
    waits = []
    try:
        with contextlib.redirect_stderr(io.StringIO()):
            read_pages("repos/o/r/actions/runs/7/jobs?filter=all", ".jobs[]", answer, waits.append)
        got = None
    except Unread as err:
        got = err
    check("a list unread at every page size is unread, after the last size's every ask, naming each size",
          got is not None and asked == ["100"] * WIDER_PAGE_ATTEMPTS + ["50"] * WIDER_PAGE_ATTEMPTS
          + ["25"] * GH_ATTEMPTS and all(f"{s} a page" in got.why for s in PAGE_SIZES)
          and "runs/7/jobs" in got.what, (got, asked))
    # Red if a run whose count could not be read is read as one that ran or was replaced without a
    # word, or the range it lies in does not say so.
    gap = unread_entry("whether run 8 ran (its jobs)", "HTTP 502, 5 times", "2026-12-08T08:00:00Z")
    got = ranges([(run(9, "i"), None), (gap, None), (run(7, "g"), None), (run(5, "e", "cancelled"), 0),
                  (run(4, "d", "success"), None)])
    check("an unread entry is no run, and is named by the range it lies in",
          [(r.run["id"], r.base["id"] if r.base else None, r.unread) for r in got]
          == [(9, 7, ("whether run 8 ran (its jobs)",)), (7, 4, ()), (4, None, ())], got)
    check("a range with an unread entry says its start may be later",
          "could not be read ran: whether run 8 ran" in range_line(got[0], ["i", "h"]), range_line(got[0], ["i", "h"]))
    # Red if one run's jobs that stay unread end the whole reading, or the rest is not judged.
    seen = {9: {"L": "fail"}, 4: {"L": "pass"}}

    def look(r: dict, commit: str) -> list[Observation]:
        if int(r["id"]) not in seen:
            raise Unread(f"gh api repos/o/r/actions/runs/{r['id']}/jobs", "gh: Server Error (HTTP 502), 5 times")
        return [Observation(int(r["id"]), 1, commit, seen[int(r["id"])])]
    history, asked_seen, missed = gather(got, [(run(11, "d"), "d")], look)
    check("a run whose jobs stay unread is said, and the others are observed",
          [o.run_id for o in history] == [4, 9] and asked_seen == []
          and [m["unread"] for m in missed] == ["the jobs of run 7 at g", "the jobs of run 11 at d"], (history, missed))
    check("the runs read still bound the span", red_span("L", history, set()) == Span("L", "d", "i", "i"),
          red_span("L", history, set()))
    # Red if a replaced commit is left with no status, the head is told it was replaced, a run in
    # flight or with no verdict sets one, or a cancelled run that ran is read as a pass.
    ended = Range(run(9, "c", "failure"), run(7, "a"))
    sets = publish_statuses(ended, ["c", "b"])
    check("an ended run sets its verdict on each commit of its range, the replaced named so",
          [(s.commit, s.state) for s in sets] == [("c", "failure"), ("b", "failure")]
          and "its own push run" in sets[0].description and "replaced" in sets[1].description
          and "run 9 at c" in sets[1].description and "1 other(s)" in sets[1].description, sets)
    check("a run with no base sets its head alone",
          [s.commit for s in publish_statuses(Range(run(4, "d", "success"), None), [])] == ["d"])
    check("a run in flight sets nothing",
          publish_statuses(Range(run(9, "c", None, "in_progress"), run(7, "a")), ["c"]) == [])
    check("a run cancelled after it ran sets error, never a pass",
          {s.state for s in publish_statuses(Range(run(5, "e", "cancelled"), run(4, "d")), ["e"])} == {"error"})
    check("a conclusion with no verdict sets nothing",
          publish_statuses(Range(run(5, "e", "neutral"), run(4, "d")), ["e"]) == [])
    cut = run(8, "h", "cancelled")
    # Red if a run read before is asked its jobs again, or one read at an older attempt is not.
    check("a cancelled run's job count is asked once at each attempt",
          [known_count(cut, held) for held in ({}, {"8": {"attempt": 1, "ran": False}}, {"8": {"attempt": 1, "ran": True}})]
          == [(False, None), (True, 0), (True, 1)]
          and known_count({**cut, "run_attempt": 2}, {"8": {"attempt": 1, "ran": False}}) == (False, None)
          and known_count(run(7, "g"), {}) == (True, None))
    counts = [(run(9, "i"), None), (cut, 0), (gap, None), (run(7, "g"), None), (run(5, "e", "cancelled"), 12),
              (run(4, "d", "success"), None)]
    got = publishable(counts, [run(4, "d", "success"), run(5, "e", "cancelled"), cut, run(9, "i")])
    # Red if a replaced run is published, or a range with no start read, or with a run in it that
    # could not be, sets its verdict on commits it may not have judged.
    check("a run publishes a range read whole; a replaced one none, and the rest are looked for",
          ([r["id"] for r in got[0]], [(r.run["id"], r.base["id"]) for r in got[1]], [r["id"] for r in got[2]])
          == ([8], [(5, 4)], [4, 9]), got)
    check("a run whose own jobs could not be counted is looked for, not published",
          [len(part) for part in publishable([(gap, None), (run(7, "g"), None)], [cut])] == [0, 0, 1])
    long = publish_statuses(Range(run(10**12, "f" * 40, "success"), run(1, "a")), ["e" * 40])
    check("a description fits a commit status",
          all(len(s.description) <= STATUS_DESCRIPTION_MAX for s in long), long)
    print(f"hosted-ranges selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    repo, since, as_json, run_id, culprits, only, apply = None, None, False, None, False, None, False
    publish, change, pending = None, None, None
    it = iter(argv)
    try:
        for key in it:
            if key == "--repo":
                repo = next(it)
            elif key == "--since":
                since = dt.date.fromisoformat(next(it))
            elif key == "--json":
                as_json = True
            elif key == "--range":
                run_id = int(next(it))
            elif key == "--culprits":
                culprits = True
            elif key == "--publish":
                publish = int(next(it))
            elif key == "--publish-pending":
                pending = Path(next(it))
            elif key == "--unit":
                only = next(it)
            elif key == "--change":
                change = next(it)
            elif key == "--apply":
                apply = True
            else:
                raise ValueError(key)
    except (StopIteration, ValueError):
        print(__doc__, file=sys.stderr)
        return 2
    modes = sum((run_id is not None, culprits, publish is not None, pending is not None))
    if not repo or modes > 1 or ((only or change) and not culprits) \
            or (apply and not (culprits or publish is not None or pending is not None)):
        print(__doc__, file=sys.stderr)
        return 2
    since = since or dt.datetime.now(dt.timezone.utc).date() - dt.timedelta(days=DAYS)
    try:
        if run_id is not None:
            return cmd_range(repo, run_id)
        if publish is not None:
            return cmd_publish(repo, publish, apply)
        if pending is not None:
            return cmd_publish_pending(repo, pending, apply)
        if culprits:
            return cmd_culprits(repo, since, only, apply, change)
        return cmd_list(repo, since, as_json)
    except (subprocess.CalledProcessError, KeyError, ValueError, Unread) as err:
        detail = getattr(err, "stderr", "") or err
        print(f"hosted-ranges: the runs or the history could not be read: {detail}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
