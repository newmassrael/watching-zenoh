#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4982 (no register item) -- the nights of `main` are started when `main` has moved, not
when a schedule fires.

## The defect

`nightly.yml` ran on a schedule (`13 0 * * *`), and `ci.yml`'s night on another (`13 12 * * *`).
GitHub delays scheduled events under load and drops some (docs.github.com, "Events that trigger
workflows", `schedule`): from 2026-12-04 to 2026-12-08 09:00Z the first was given once of five
asked, the second once of four, so every nightly lane's red went unjudged for days and nothing
said so (docs/design/hosted-verdict-flow.md, 2.4).

## The rule

`.github/workflows/night-dispatch.yml` runs this when a run of `ci.yml` on `main` ends, an
event GitHub does not drop, and every hour as the net. A night is a run on `main` of a workflow
`nights.json` names, beside this file, by the name it carries: a run of `nightly.yml` named
"Nightly"; a run of `ci.yml` dispatched
with `night` (named "CI night"); a run of `platform.yml` over both hosts and every target of
their legs (named "Platform night"; a dispatch narrowed by `host` or `only` is not one); a run
of `mutation.yml` named "Mutation" (Layer Cmut, every scope of its table). The
table is data so that the gates that need a workflow to be a night read the same one:
`platform_trigger_paths_gate` holds `platform.yml` to a whole night there. One is due (`due`) when no night of it is in flight, the newest night that
ran (a run with a job: a pending run replaced by a newer one ran nothing) did not judge the commit
`main` is at now, and that night was created at least `PERIOD_H` hours ago. The runs are read,
not the event that made them: a manual dispatch of a night is a night as a scheduled one was.

One night runs at a time (`choose`): while a night of any workflow is in flight none is
dispatched, and of the nights due the one whose newest night is oldest goes first. The account's
runners are shared, and two nights at once only queue against each other; the schedules spread
them twelve hours apart for the same reason. A dispatch is confirmed by the run it made appearing
(`seen`), so the next dispatcher reads it as in flight and asks for no second.

## A candidate

A release is judged on one commit, with no ref of its own: a package pins the commit, and every
hosted run a release owes runs on it. Those runs are the candidate's (`CANDIDATE`): each night of
the table and each entry of its `candidate` list (`ci.yml`'s push run), dispatched on `BRANCH`
with `sha` set to the commit. Each workflow checks that commit out in every job and names the run
`<title> @ <sha>` (`candidate_title`); that name is the only thing that ties a run to the commit,
since a dispatched run's `head_sha` is the branch's head. `--sha` dispatches them all at once and
prints their ids; `--verdict` reads, for each, the newest run of that name and folds them into one
verdict (`fold`): red when any run ended other than in success, naming its jobs; otherwise not
yet while one is missing or in flight; otherwise green. The branch's nights are named without a
commit, so no reader of them takes a candidate's run for one, and the dispatcher's rule above
never sees one.

    night_dispatch.py --repo <owner/name> [--apply]
        says which night is due and why; dispatches it with --apply; exit 0, or 1 when the runs
        could not be read or a dispatch made no run
    night_dispatch.py --sha <commit> --repo <owner/name> [--apply]
        dispatches every run of a candidate on the commit (a dry run without --apply) and prints
        each run's id, then the same as one JSON line; exit 0, or 1 when a dispatch was refused
        or made no run
    night_dispatch.py --verdict <commit> --repo <owner/name>
        one JSON line: the candidate's verdict and each run's; exit 0 green, 1 red, 3 not yet
        (a run missing or in flight), 4 when the runs could not be read
    night_dispatch.py --check
        each workflow of a candidate takes the dispatch the table makes, names its night and a
        candidate's run as they are read, checks the candidate's commit out in every job, and
        starts on no schedule; exit 0, or 1 naming what does not
    night_dispatch.py --selftest
"""

from __future__ import annotations

import datetime as dt
import json
import re
import subprocess
import sys
import time
from pathlib import Path
from typing import NamedTuple


class Night(NamedTuple):
    #: The workflow file.
    workflow: str
    #: The inputs its dispatch takes to run the night, as (name, value).
    inputs: tuple[tuple[str, str], ...]
    #: The name (`run-name`) its nights carry; a candidate's run carries it with ` @ <sha>` after.
    title: str
    #: The event its nights are made by, which the API filters on; None for every event.
    event: str | None


#: The table of nights, beside this file (the dispatcher's checkout carries it too).
TABLE = Path(__file__).with_name("nights.json")
#: Where the workflows are, from the root of the tree.
WORKFLOWS = ".github/workflows"


def _entries(doc: dict, key: str) -> tuple[Night, ...]:
    out = []
    for entry in doc.get(key, []):
        try:
            inputs = tuple((str(k), str(v)) for k, v in entry["inputs"].items())
            title = entry["title"]
            if not isinstance(title, str) or not title:
                raise TypeError("no title, so a candidate's run of it could not be named")
            out.append(Night(str(entry["workflow"]), inputs, title, entry["event"]))
        except (KeyError, AttributeError, TypeError) as err:
            raise ValueError(f"{TABLE.name}: an entry without its fields ({err}): {entry!r}") from err
    return tuple(out)


def load(text: str) -> tuple[tuple[Night, ...], tuple[Night, ...]]:
    """The nights of the table's text and the runs a candidate owes besides them; ValueError
    when an entry lacks a field, a workflow has two nights, or two runs share a name."""
    doc = json.loads(text)
    nights, others = _entries(doc, "nights"), _entries(doc, "candidate")
    names = [night.workflow for night in nights]
    if len(set(names)) != len(names):
        raise ValueError(f"{TABLE.name}: a workflow is named twice: {names}")
    titles = [(run.workflow, run.title) for run in nights + others]
    if len(set(titles)) != len(titles):
        raise ValueError(f"{TABLE.name}: two runs of a workflow share a name: {titles}")
    return nights, others


NIGHTS, OTHERS = load(TABLE.read_text(encoding="utf-8"))
#: Every run a candidate owes.
CANDIDATE = NIGHTS + OTHERS
#: A candidate is a whole commit id: a dispatch checks it out as given, and a run is found by it.
SHA = re.compile(r"^[0-9a-f]{40}$")
#: The branch the nights judge.
BRANCH = "main"
#: How long after a night the next one is due: the period the schedules asked for.
PERIOD_H = 24
#: A run in one of these states has not ended: a dispatch now would queue a second night.
IN_FLIGHT = ("queued", "in_progress", "requested", "waiting", "pending")
#: How long a dispatch waits for the run it made to appear, and how often it looks.
SEEN_WITHIN_S = 90
SEEN_EVERY_S = 10

Runs = list[tuple[dict, "int | None"]]


def _when(stamp: str) -> dt.datetime:
    return dt.datetime.fromisoformat(stamp.replace("Z", "+00:00"))


def is_night(run: dict, night: Night) -> bool:
    """Whether a run of the night's workflow is one of the branch's nights."""
    return run.get("display_title") == night.title


def candidate_title(night: Night, sha: str) -> str:
    """The name a run owed to the candidate `sha` carries."""
    return f"{night.title} @ {sha}"


def in_flight(runs: Runs) -> dict | None:
    """The first run that has not ended, or None."""
    for run, _ in runs:
        if run.get("status") in IN_FLIGHT:
            return run
    return None


def newest_ran(runs: Runs) -> dict | None:
    """The newest run that ran a job: a run that ended cancelled with none was replaced pending."""
    for run, jobs in runs:
        if run.get("status") in IN_FLIGHT or (run.get("conclusion") == "cancelled" and not jobs):
            continue
        return run
    return None


def due(runs: Runs, head: str, now: dt.datetime, period_h: int = PERIOD_H) -> tuple[bool, str]:
    """Whether a night is due, and why. `runs` are its nights on the branch, newest first, each
    with its job count, or None where it was not read (a run that did not end cancelled needs
    none: it ran). `head` is the commit the branch is at."""
    flying = in_flight(runs)
    if flying is not None:
        return False, f"run {flying['id']} is {flying['status']}"
    run = newest_ran(runs)
    if run is None:
        return True, f"no night of {BRANCH} has run"
    if run.get("head_sha") == head:
        return False, f"the newest night, run {run['id']}, judged {head[:12]}, the commit {BRANCH} is at"
    hours = (now - _when(run["created_at"])).total_seconds() / 3600
    if hours < period_h:
        return False, f"the newest night, run {run['id']}, is {hours:.1f} h old, under {period_h} h"
    return True, f"the newest night, run {run['id']}, is {hours:.1f} h old and judged {run['head_sha'][:12]}"


def choose(states: list[tuple[Night, Runs]], head: str, now: dt.datetime) -> tuple[Night | None, list[str]]:
    """The night to dispatch now, or None, and a line for each night saying why."""
    lines: list[str] = []
    for night, runs in states:
        flying = in_flight(runs)
        if flying is not None:
            lines.append(f"{night.workflow}: run {flying['id']} is {flying['status']}")
            return None, lines + ["one night runs at a time: nothing is dispatched while one is in flight"]
    ready: list[tuple[str, Night]] = []
    for night, runs in states:
        is_due, why = due(runs, head, now)
        lines.append(f"{night.workflow}: {'due' if is_due else 'not due'}: {why}")
        if is_due:
            last = newest_ran(runs)
            ready.append((last["created_at"] if last else "", night))
    if not ready:
        return None, lines
    return min(ready, key=lambda pair: pair[0])[1], lines


def seen(runs: list[dict], since: dt.datetime, title: str) -> int | None:
    """The id of a run named `title` dispatched at or after `since`, or None."""
    for run in runs:
        if (run.get("event") == "workflow_dispatch" and run.get("display_title") == title
                and _when(run["created_at"]) >= since):
            return run["id"]
    return None


#: A job that ended so did not pass.
RED_JOB = ("failure", "timed_out", "cancelled", "startup_failure", "action_required")


def run_verdict(run: dict | None, jobs: list[dict]) -> tuple[str, list[str]]:
    """One run's verdict, "green", "red", "pending" or "missing", and its red jobs."""
    if run is None:
        return "missing", []
    if run.get("status") in IN_FLIGHT:
        return "pending", []
    if run.get("conclusion") == "success":
        return "green", []
    red = sorted(str(job.get("name")) for job in jobs if job.get("conclusion") in RED_JOB)
    return "red", red or [f"the run ended {run.get('conclusion')} with no job that failed"]


def fold(verdicts: list[str]) -> str:
    """The candidate's verdict from its runs': red wins, then a run not judged yet."""
    for word in ("red", "missing", "pending"):
        if word in verdicts:
            return word
    return "green"


#: A checkout of this repository in a workflow of a candidate: the commit the dispatch names.
CHECKOUT_REF = "${{ inputs.sha }}"


def unpinned_checkouts(doc: dict) -> list[str]:
    """The jobs of a workflow with a checkout of this repository that does not check out the
    candidate's commit."""
    out = []
    for name, job in (doc.get("jobs") or {}).items():
        for step in (job or {}).get("steps") or []:
            uses = str((step or {}).get("uses", ""))
            given = (step or {}).get("with") or {}
            if uses.startswith("actions/checkout@") and "repository" not in given \
                    and given.get("ref") != CHECKOUT_REF:
                out.append(str(name))
    return out


def unguarded_saves(doc: dict) -> list[str]:
    """The jobs of a workflow with a cache save that a candidate's run would make too: a run of
    another commit dispatched on main, whose entries main's own runs would then restore."""
    out = []
    for name, job in (doc.get("jobs") or {}).items():
        for step in (job or {}).get("steps") or []:
            step = step or {}
            uses = str(step.get("uses", ""))
            if uses.startswith("actions/cache/save@"):
                cond = str(step.get("if", ""))
            elif uses.startswith("Swatinem/rust-cache@"):
                cond = str((step.get("with") or {}).get("save-if", ""))
                if cond.strip().lower() == "false":
                    continue
            else:
                continue
            if "!inputs.sha" not in cond:
                out.append(str(name))
    return sorted(set(out))


def findings(nights: tuple[Night, ...], docs: dict[str, dict | None]) -> list[str]:
    """What keeps a run of a candidate, or a night, from being dispatched and read as the table
    says. `docs` are the workflows by file name, parsed, None for one that is missing."""
    out: list[str] = []
    done: set[str] = set()
    for night in nights:
        doc = docs.get(night.workflow)
        if doc is None:
            out.append(f"{night.workflow}: no such workflow, so its night is never dispatched")
            continue
        on = doc.get("on", doc.get(True)) or {}
        on = {on: None} if isinstance(on, str) else on if isinstance(on, dict) else {k: None for k in on}
        if "workflow_dispatch" not in on:
            out.append(f"{night.workflow}: takes no workflow_dispatch, so the dispatch of its night is refused")
            continue
        declared = ((on.get("workflow_dispatch") or {}).get("inputs") or {})
        for name, _ in night.inputs:
            if name not in declared:
                out.append(f"{night.workflow}: its dispatch declares no input `{name}`, which the night is dispatched with")
        run_name = str(doc.get("run-name", ""))
        if f"'{night.title}'" not in run_name:
            out.append(f"{night.workflow}: its run-name does not name its run '{night.title}', "
                       "so the dispatcher would not see the run it made")
        if night.workflow in done:
            continue
        done.add(night.workflow)
        if "sha" not in declared:
            out.append(f"{night.workflow}: its dispatch declares no input `sha`, so a candidate's commit "
                       "cannot be run")
        if "inputs.sha" not in run_name or " @ {" not in run_name:
            out.append(f"{night.workflow}: its run-name does not name a candidate's run '<title> @ <sha>', "
                       "so --verdict would not find it")
        unpinned = unpinned_checkouts(doc)
        if unpinned:
            out.append(f"{night.workflow}: job(s) {', '.join(unpinned)} check out this repository without "
                       f"`ref: {CHECKOUT_REF}`, so a candidate's run would judge the branch's head")
        unguarded = unguarded_saves(doc)
        if unguarded:
            out.append(f"{night.workflow}: job(s) {', '.join(unguarded)} save a cache with no `!inputs.sha` in "
                       "the condition, so a candidate's run would write entries main's runs restore")
        if "schedule" in on:
            out.append(f"{night.workflow}: a schedule starts it too; its night is the dispatcher's, and "
                       "a scheduled run is either a second night no rule asked for or a run no reader names")
    return out


def check(root: Path) -> int:
    import yaml  # PyYAML, as lanes_gate.py reads the workflows; the dispatcher does not need it

    docs: dict[str, dict | None] = {}
    for night in CANDIDATE:
        path = root / WORKFLOWS / night.workflow
        docs[night.workflow] = (yaml.safe_load(path.read_text(encoding="utf-8")) or {}) if path.is_file() else None
    found = findings(CANDIDATE, docs)
    for line in found:
        print(f"night-dispatch: FAIL -- {line}")
    if found:
        return 1
    print(f"night-dispatch: ok -- {len(NIGHTS)} night(s) and {len(CANDIDATE)} run(s) of a candidate, each "
          "dispatched as its workflow takes it, named as it is read, checking the candidate out and "
          "saving no cache from it")
    return 0


def gh(*args: str) -> str:
    return subprocess.run(["gh", *args], capture_output=True, text=True, check=True).stdout


def read_runs(repo: str, night: Night, title: str | None = None) -> list[dict]:
    """The runs on the branch named `title`, the night's own name by default, newest first."""
    title = night.title if title is None else title
    query = f"repos/{repo}/actions/workflows/{night.workflow}/runs?branch={BRANCH}&per_page=30"
    if night.event:
        query += f"&event={night.event}"
    return [r for r in json.loads(gh("api", query))["workflow_runs"] if r.get("display_title") == title]


def _dispatch(repo: str, night: Night, sha: str = "") -> None:
    fields = ["-f", f"ref={BRANCH}"]
    for name, value in night.inputs + ((("sha", sha),) if sha else ()):
        fields += ["-f", f"inputs[{name}]={value}"]
    gh("api", "-X", "POST", f"repos/{repo}/actions/workflows/{night.workflow}/dispatches", *fields)


def _await_run(repo: str, night: Night, title: str, asked: dt.datetime) -> int | None:
    deadline = time.monotonic() + SEEN_WITHIN_S
    while time.monotonic() < deadline:
        time.sleep(SEEN_EVERY_S)
        try:
            made = seen(read_runs(repo, night, title), asked, title)
        except (subprocess.CalledProcessError, KeyError, ValueError):
            made = None
        if made is not None:
            return made
    return None


def with_jobs(repo: str, runs: list[dict]) -> Runs:
    """Each run with its job count, read only for a run that ended cancelled, up to the first
    night that ran: what `due` reads past it does not change its answer."""
    out: Runs = []
    for run in runs:
        jobs = None
        if run.get("conclusion") == "cancelled":
            jobs = int(json.loads(gh("api", f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=1"))["total_count"])
        out.append((run, jobs))
        if run.get("status") not in IN_FLIGHT and (run.get("conclusion") != "cancelled" or jobs):
            break
    return out


def dispatch(repo: str, apply: bool) -> int:
    try:
        head = json.loads(gh("api", f"repos/{repo}/commits/{BRANCH}"))["sha"]
        states = [(night, with_jobs(repo, read_runs(repo, night))) for night in NIGHTS]
    except (subprocess.CalledProcessError, KeyError, ValueError) as err:
        print(f"night-dispatch: the nights could not be read ({err}); nothing dispatched")
        return 1
    now = dt.datetime.now(dt.timezone.utc)
    night, lines = choose(states, head, now)
    for line in lines:
        print(f"night-dispatch: {line}")
    if night is None:
        return 0
    if not apply:
        print(f"night-dispatch: would dispatch {night.workflow} on {BRANCH} (dry run)")
        return 0
    asked = now.replace(microsecond=0)
    try:
        _dispatch(repo, night)
    except subprocess.CalledProcessError as err:
        print(f"night-dispatch: the dispatch of {night.workflow} was refused: {(err.stderr or '').strip() or err}")
        return 1
    made = _await_run(repo, night, night.title, asked)
    if made is not None:
        print(f"night-dispatch: DISPATCHED {night.workflow} on {BRANCH} at {head[:12]}, run {made}")
        return 0
    print(f"night-dispatch: dispatched {night.workflow}, and no night of it appeared within {SEEN_WITHIN_S} s")
    return 1


def dispatch_candidate(repo: str, sha: str, apply: bool) -> int:
    """Dispatch every run the candidate `sha` owes, all at once, and name each run made."""
    if not apply:
        for night in CANDIDATE:
            print(f"night-dispatch: would dispatch {night.workflow} on {BRANCH} as '{candidate_title(night, sha)}' "
                  "(dry run)")
        return 0
    asked = dt.datetime.now(dt.timezone.utc).replace(microsecond=0)
    rc, made = 0, []
    for night in CANDIDATE:
        try:
            _dispatch(repo, night, sha)
        except subprocess.CalledProcessError as err:
            print(f"night-dispatch: the dispatch of {night.workflow} was refused: {(err.stderr or '').strip() or err}")
            rc = 1
    for night in CANDIDATE:
        title = candidate_title(night, sha)
        run_id = _await_run(repo, night, title, asked)
        if run_id is None:
            print(f"night-dispatch: no run '{title}' of {night.workflow} appeared within {SEEN_WITHIN_S} s")
            rc = 1
        else:
            print(f"night-dispatch: DISPATCHED {night.workflow} '{title}', run {run_id}")
        made.append({"workflow": night.workflow, "title": title, "id": run_id})
    print(json.dumps({"sha": sha, "runs": made}, sort_keys=True))
    return rc


def read_jobs(repo: str, run_id: int) -> list[dict]:
    """Every job of a run, page by page; ValueError when the pages hold fewer than they count."""
    out: list[dict] = []
    page = 1
    while True:
        doc = json.loads(gh("api", f"repos/{repo}/actions/runs/{run_id}/jobs?per_page=100&page={page}"))
        out.extend(doc["jobs"])
        if len(out) >= int(doc["total_count"]) or not doc["jobs"]:
            break
        page += 1
    if len(out) < int(doc["total_count"]):
        raise ValueError(f"run {run_id}: read {len(out)} of {doc['total_count']} job(s)")
    return out


def verdict_of(repo: str, sha: str) -> tuple[str, list[dict]]:
    """The candidate's verdict and each run's, read from the API."""
    runs = []
    for night in CANDIDATE:
        title = candidate_title(night, sha)
        found = read_runs(repo, night, title)
        run = found[0] if found else None
        jobs: list[dict] = []
        if run is not None and run.get("status") not in IN_FLIGHT and run.get("conclusion") != "success":
            jobs = read_jobs(repo, run["id"])
        word, red = run_verdict(run, jobs)
        entry = {"workflow": night.workflow, "title": title, "verdict": word}
        if run is not None:
            entry.update(id=run["id"], url=run.get("html_url"), status=run.get("status"),
                         conclusion=run.get("conclusion"))
        if red:
            entry["red_jobs"] = red
        runs.append(entry)
    return fold([entry["verdict"] for entry in runs]), runs


#: --verdict's exit codes by the candidate's verdict.
VERDICT_EXIT = {"green": 0, "red": 1, "pending": 3, "missing": 3}


def verdict(repo: str, sha: str) -> int:
    try:
        word, runs = verdict_of(repo, sha)
    except (subprocess.CalledProcessError, KeyError, ValueError, TypeError) as err:
        print(json.dumps({"sha": sha, "verdict": "unreadable", "error": str(err)}, sort_keys=True))
        return 4
    print(json.dumps({"sha": sha, "verdict": word, "runs": runs}, sort_keys=True))
    return VERDICT_EXIT[word]


def selftest() -> int:
    now = dt.datetime(2026, 12, 8, 9, 0, tzinfo=dt.timezone.utc)
    head, old = "a" * 40, "b" * 40

    def run(run_id: int, created: str, sha: str = old, status: str = "completed",
            conclusion: str | None = "failure", event: str = "schedule", title: str = "Nightly") -> dict:
        return {"id": run_id, "created_at": created, "head_sha": sha, "status": status,
                "conclusion": conclusion, "event": event, "display_title": title}

    day_old, hours_old = "2026-12-07T07:54:22Z", "2026-12-08T02:00:00Z"
    failed = total = 0

    def check(name: str, ok: bool, detail: object = "") -> None:
        nonlocal failed, total
        total += 1
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}{f' ({detail})' if detail else ''}")

    arms = [
        ("no night has run: due", [], True),
        ("a night a day old on another commit: due", [(run(1, day_old), None)], True),
        ("a night under a day old: not due", [(run(1, hours_old), None)], False),
        ("a night of the commit main is at: not due, however old", [(run(1, day_old, sha=head), None)], False),
        ("a night queued: not due", [(run(2, hours_old, status="queued", conclusion=None), None),
                                     (run(1, day_old), None)], False),
        ("a night in progress: not due", [(run(2, hours_old, status="in_progress", conclusion=None), None)], False),
        ("a pending run replaced with no job is not a night", [(run(2, hours_old, conclusion="cancelled"), 0),
                                                               (run(1, day_old), None)], True),
        ("a night cancelled after it ran is a night", [(run(2, hours_old, conclusion="cancelled"), 12),
                                                       (run(1, day_old), None)], False),
        ("a manual dispatch is a night as a scheduled one is",
         [(run(1, hours_old, event="workflow_dispatch"), None)], False),
        ("a green night counts as a red one does", [(run(1, hours_old, conclusion="success"), None)], False),
    ]
    for name, runs, want in arms:
        got, why = due(runs, head, now)
        check(name, got == want, why)
    by_name = {night.workflow: night for night in NIGHTS}
    nightly, ci = by_name["nightly.yml"], by_name["ci.yml"]
    # Red if a run that is not the branch's night (a push run, a dispatch of the push run's jobs,
    # a candidate's run) is read as one, or a night is not.
    check("a run named as the night is ci.yml's night", is_night(run(1, day_old, title="CI night"), ci))
    check("a run of ci.yml named otherwise is not its night", not is_night(run(1, day_old, title="CI"), ci))
    check("a run of nightly.yml named Nightly is its night", is_night(run(1, day_old), nightly))
    check("a candidate's run is not the branch's night",
          not is_night(run(1, day_old, title=candidate_title(nightly, head)), nightly))
    # Red if two nights are dispatched together, or the older one does not go first.
    old_night, new_night = [(run(1, day_old), None)], [(run(2, "2026-12-07T09:00:00Z", title="CI night"), None)]
    flying = [(run(3, hours_old, status="in_progress", conclusion=None, title="CI night"), None)]
    got, _ = choose([(nightly, old_night), (ci, new_night)], head, now)
    check("of two nights due, the one whose last night is older goes first", got is nightly, got)
    got, _ = choose([(nightly, new_night), (ci, old_night)], head, now)
    check("the order of NIGHTS does not decide it", got is ci, got)
    got, _ = choose([(nightly, []), (ci, old_night)], head, now)
    check("a night that never ran goes before one that did", got is nightly, got)
    got, lines = choose([(nightly, old_night), (ci, flying)], head, now)
    check("no night is dispatched while another is in flight", got is None, lines[-1])
    got, _ = choose([(nightly, [(run(1, hours_old), None)]), (ci, [(run(2, hours_old), None)])], head, now)
    check("nothing is dispatched when no night is due", got is None, got)
    asked = dt.datetime(2026, 12, 8, 9, 0, tzinfo=dt.timezone.utc)
    check("the dispatched night appears",
          seen([run(5, "2026-12-08T09:00:04Z", event="workflow_dispatch")], asked, nightly.title) == 5)
    check("a dispatch from before the ask is not this one",
          seen([run(5, "2026-12-08T08:59:00Z", event="workflow_dispatch")], asked, nightly.title) is None)
    check("a scheduled run is not the dispatch",
          seen([run(5, "2026-12-08T09:00:04Z")], asked, nightly.title) is None)
    check("a dispatch of ci.yml that is not its night is not the one asked for",
          seen([run(5, "2026-12-08T09:00:04Z", event="workflow_dispatch", title="CI")], asked, ci.title) is None)
    rc_title = candidate_title(ci, head)
    check("a candidate's run is named by its commit after the night's name", rc_title == f"CI night @ {head}")
    check("the candidate's dispatched run appears by that name",
          seen([run(6, "2026-12-08T09:00:04Z", event="workflow_dispatch", title=rc_title)], asked, rc_title) == 6)
    check("a run of another candidate is not this one's",
          seen([run(6, "2026-12-08T09:00:04Z", event="workflow_dispatch",
                    title=candidate_title(ci, old))], asked, rc_title) is None)
    check("a candidate is a whole commit id", bool(SHA.match(head)) and not SHA.match(head[:12])
          and not SHA.match(head.upper()))
    # Red if a candidate is called green with a run red, missing or running, or a red run's jobs
    # are not named.
    green = run(7, day_old, conclusion="success")
    check("a run that succeeded is green", run_verdict(green, []) == ("green", []))
    check("a run not made yet is missing", run_verdict(None, []) == ("missing", []))
    check("a run in flight is pending",
          run_verdict(run(7, day_old, status="in_progress", conclusion=None), []) == ("pending", []))
    jobs = [{"name": "b", "conclusion": "failure"}, {"name": "a", "conclusion": "timed_out"},
            {"name": "c", "conclusion": "success"}, {"name": "d", "conclusion": "skipped"}]
    check("a red run names its red jobs, and no other", run_verdict(run(7, day_old), jobs) == ("red", ["a", "b"]))
    word, red = run_verdict(run(7, day_old, conclusion="cancelled"), [])
    check("a run that ended other than in success with no red job is red still", word == "red" and red, red)
    check("one red run makes the candidate red", fold(["green", "pending", "red", "missing"]) == "red")
    check("a missing run keeps it from green", fold(["green", "missing", "pending"]) == "missing")
    check("a running run keeps it from green", fold(["green", "pending"]) == "pending")
    check("every run green is green", fold(["green", "green"]) == "green")
    # Red if the table and a workflow drift apart unnoticed, or a workflow that agrees is refused.
    pinned = {"steps": [{"uses": "actions/checkout@v4", "with": {"ref": CHECKOUT_REF, "submodules": True}},
                        {"uses": "actions/checkout@v4", "with": {"repository": "other/repo"}},
                        {"uses": "Swatinem/rust-cache@v2", "with": {"save-if": "false"}},
                        {"uses": "Swatinem/rust-cache@v2",
                         "with": {"save-if": "${{ github.ref == 'refs/heads/main' && !inputs.sha }}"}},
                        {"uses": "actions/cache/save@v4", "if": "github.ref == 'refs/heads/main' && !inputs.sha"}]}
    sha_in = {"sha": {"type": "string"}}
    agreeing = {"nightly.yml": {True: {"workflow_dispatch": {"inputs": dict(sha_in)}},
                                "run-name": "${{ inputs.sha && format('Nightly @ {0}', inputs.sha) || 'Nightly' }}",
                                "jobs": {"j": pinned}},
                "ci.yml": {True: {"push": None, "workflow_dispatch": {"inputs": {"night": {"type": "boolean"},
                                                                                 **sha_in}}},
                           "run-name": "${{ inputs.sha && format('{0} @ {1}', inputs.night && 'CI night' || 'CI', "
                                       "inputs.sha) || (inputs.night && 'CI night' || ' ') }}",
                           "jobs": {"j": pinned}}}
    pair = (nightly, ci)
    check("workflows that take their runs as the table says pass", findings(pair, agreeing) == [],
          findings(pair, agreeing))

    def with_ci(change: dict) -> dict:
        return {**agreeing, "ci.yml": {**agreeing["ci.yml"], **change}}

    drifted = [
        ("a night's workflow that is missing", {"ci.yml": agreeing["ci.yml"]}, "no such workflow"),
        ("a workflow with no dispatch", {**agreeing, "nightly.yml": {**agreeing["nightly.yml"], True: {"push": None}}},
         "takes no workflow_dispatch"),
        ("a dispatch input the workflow does not declare",
         with_ci({True: {"workflow_dispatch": {"inputs": dict(sha_in)}}}), "no input `night`"),
        ("a dispatch with no `sha`",
         with_ci({True: {"workflow_dispatch": {"inputs": {"night": {}}}}}), "no input `sha`"),
        ("a schedule beside the dispatcher",
         {**agreeing, "nightly.yml": {**agreeing["nightly.yml"],
                                      True: {"workflow_dispatch": {"inputs": dict(sha_in)},
                                             "schedule": [{"cron": "1 1 * * *"}]}}},
         "a schedule starts it too"),
        ("a run-name that does not name the night", with_ci({"run-name": "${{ inputs.sha && format('X @ {0}', "
                                                                           "inputs.sha) || 'X' }}"}),
         "does not name its run"),
        ("a run-name that does not name a candidate's run", with_ci({"run-name": "${{ inputs.night && 'CI night' "
                                                                                  "|| ' ' }}"}),
         "does not name a candidate's run"),
        ("a checkout of the branch's head", with_ci({"jobs": {"k": {"steps": [{"uses": "actions/checkout@v4"}]}}}),
         "job(s) k check out"),
        ("a rust-cache a candidate's run would save",
         with_ci({"jobs": {"k": {"steps": [{"uses": "Swatinem/rust-cache@v2",
                                            "with": {"save-if": "${{ github.ref == 'refs/heads/main' }}"}}]}}}),
         "job(s) k save a cache"),
        ("a cache save a candidate's run would make",
         with_ci({"jobs": {"k": {"steps": [{"uses": "actions/cache/save@v4",
                                            "if": "github.ref == 'refs/heads/main'"}]}}}),
         "job(s) k save a cache"),
    ]
    for name, docs, want in drifted:
        got = findings(pair, docs)
        check(f"refused: {name}", len(got) == 1 and want in got[0], got)
    for name, text, want in [
        ("a table naming a workflow's night twice",
         '{"nights": [{"workflow": "a.yml", "inputs": {}, "title": "A", "event": null},'
         ' {"workflow": "a.yml", "inputs": {}, "title": "B", "event": null}]}', "twice"),
        ("two runs of a workflow with one name",
         '{"nights": [{"workflow": "a.yml", "inputs": {}, "title": "A", "event": null}],'
         ' "candidate": [{"workflow": "a.yml", "inputs": {}, "title": "A", "event": null}]}', "share a name"),
        ("a table entry without its fields", '{"nights": [{"workflow": "a.yml"}]}', "without its fields"),
        ("a table entry with no title",
         '{"nights": [{"workflow": "a.yml", "inputs": {}, "title": null, "event": null}]}', "no title"),
    ]:
        try:
            load(text)
            check(f"refused: {name}", False)
        except ValueError as err:
            check(f"refused: {name}", want in str(err), err)
    nights, others = load('{"nights": [{"workflow": "a.yml", "inputs": {}, "title": "A", "event": null}],'
                          ' "candidate": [{"workflow": "a.yml", "inputs": {"x": "1"}, "title": "A2", "event": null}]}')
    check("a candidate owes the nights and the table's other runs", len(nights) == 1 and len(others) == 1
          and others[0].inputs == (("x", "1"),))
    print(f"night-dispatch selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check(Path(__file__).resolve().parents[2])
    repo, apply, sha, judge = None, False, None, None
    it = iter(argv)
    for key in it:
        if key == "--repo":
            repo = next(it, None)
        elif key == "--apply":
            apply = True
        elif key == "--sha":
            sha = next(it, None)
        elif key == "--verdict":
            judge = next(it, None)
        else:
            print(__doc__, file=sys.stderr)
            return 2
    commit = sha if sha is not None else judge
    if not repo or (sha is not None and judge is not None) or (judge is not None and apply):
        print(__doc__, file=sys.stderr)
        return 2
    if commit is not None and not SHA.match(commit):
        print(f"night-dispatch: {commit!r} is not a whole commit id (40 lowercase hex digits)", file=sys.stderr)
        return 2
    if sha is not None:
        return dispatch_candidate(repo, sha, apply)
    if judge is not None:
        return verdict(repo, judge)
    return dispatch(repo, apply)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
