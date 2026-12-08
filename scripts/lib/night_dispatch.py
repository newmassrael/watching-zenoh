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
`nights.json` names, beside this file: every run of `nightly.yml`; a run of `ci.yml` dispatched
with `night` (named "CI night"); a run of `platform.yml` over both hosts and every target of
their legs (named "Platform night"; a dispatch narrowed by `host` or `only` is not one). The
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

    night_dispatch.py --repo <owner/name> [--apply]
        says which night is due and why; dispatches it with --apply; exit 0, or 1 when the runs
        could not be read or a dispatch made no run
    night_dispatch.py --check
        each night's workflow takes the dispatch the table makes and names its night as the
        table reads it, and starts on no schedule; exit 0, or 1 naming what does not
    night_dispatch.py --selftest
"""

from __future__ import annotations

import datetime as dt
import json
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
    #: The name (`run-name`) its nights carry; None when every run of the workflow is one.
    title: str | None
    #: The event its nights are made by, which the API filters on; None for every event.
    event: str | None


#: The table of nights, beside this file (the dispatcher's checkout carries it too).
TABLE = Path(__file__).with_name("nights.json")
#: Where the workflows are, from the root of the tree.
WORKFLOWS = ".github/workflows"


def load(text: str) -> tuple[Night, ...]:
    """The nights of the table's text; ValueError when an entry lacks a field or repeats a
    workflow."""
    nights = []
    for entry in json.loads(text)["nights"]:
        try:
            inputs = tuple((str(k), str(v)) for k, v in entry["inputs"].items())
            nights.append(Night(str(entry["workflow"]), inputs, entry["title"], entry["event"]))
        except (KeyError, AttributeError, TypeError) as err:
            raise ValueError(f"{TABLE.name}: an entry without its fields ({err}): {entry!r}") from err
    names = [night.workflow for night in nights]
    if len(set(names)) != len(names):
        raise ValueError(f"{TABLE.name}: a workflow is named twice: {names}")
    return tuple(nights)


NIGHTS = load(TABLE.read_text(encoding="utf-8"))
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
    """Whether a run of the night's workflow is one of its nights."""
    return night.title is None or run.get("display_title") == night.title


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


def seen(runs: list[dict], since: dt.datetime, night: Night) -> int | None:
    """The id of a night dispatched at or after `since`, or None."""
    for run in runs:
        if run.get("event") == "workflow_dispatch" and is_night(run, night) and _when(run["created_at"]) >= since:
            return run["id"]
    return None


def findings(nights: tuple[Night, ...], docs: dict[str, dict | None]) -> list[str]:
    """What keeps a night from being dispatched and read as the table says. `docs` are the
    workflows by file name, parsed, None for one that is missing."""
    out: list[str] = []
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
        if "schedule" in on:
            out.append(f"{night.workflow}: a schedule starts it too; its night is the dispatcher's, and "
                       "a scheduled run is either a second night no rule asked for or a run no reader names")
        if night.title is not None and f"'{night.title}'" not in str(doc.get("run-name", "")):
            out.append(f"{night.workflow}: its run-name does not name its night '{night.title}', "
                       "so the dispatcher would not see the night it made")
        if night.title is None and "run-name" in doc:
            out.append(f"{night.workflow}: it names its runs, and the table reads every run of it as a night; "
                       "give the night its title in the table")
    return out


def check(root: Path) -> int:
    import yaml  # PyYAML, as lanes_gate.py reads the workflows; the dispatcher does not need it

    docs: dict[str, dict | None] = {}
    for night in NIGHTS:
        path = root / WORKFLOWS / night.workflow
        docs[night.workflow] = (yaml.safe_load(path.read_text(encoding="utf-8")) or {}) if path.is_file() else None
    found = findings(NIGHTS, docs)
    for line in found:
        print(f"night-dispatch: FAIL -- {line}")
    if found:
        return 1
    print(f"night-dispatch: ok -- {len(NIGHTS)} night(s), each dispatched as its workflow takes it "
          "and named as the dispatcher reads it")
    return 0


def gh(*args: str) -> str:
    return subprocess.run(["gh", *args], capture_output=True, text=True, check=True).stdout


def read_runs(repo: str, night: Night) -> list[dict]:
    query = f"repos/{repo}/actions/workflows/{night.workflow}/runs?branch={BRANCH}&per_page=30"
    if night.event:
        query += f"&event={night.event}"
    return [r for r in json.loads(gh("api", query))["workflow_runs"] if is_night(r, night)]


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
    fields = ["-f", f"ref={BRANCH}"]
    for name, value in night.inputs:
        fields += ["-f", f"inputs[{name}]={value}"]
    try:
        gh("api", "-X", "POST", f"repos/{repo}/actions/workflows/{night.workflow}/dispatches", *fields)
    except subprocess.CalledProcessError as err:
        print(f"night-dispatch: the dispatch of {night.workflow} was refused: {(err.stderr or '').strip() or err}")
        return 1
    deadline = time.monotonic() + SEEN_WITHIN_S
    while time.monotonic() < deadline:
        time.sleep(SEEN_EVERY_S)
        try:
            made = seen(read_runs(repo, night), asked, night)
        except (subprocess.CalledProcessError, KeyError, ValueError):
            made = None
        if made is not None:
            print(f"night-dispatch: DISPATCHED {night.workflow} on {BRANCH} at {head[:12]}, run {made}")
            return 0
    print(f"night-dispatch: dispatched {night.workflow}, and no night of it appeared within {SEEN_WITHIN_S} s")
    return 1


def selftest() -> int:
    now = dt.datetime(2026, 12, 8, 9, 0, tzinfo=dt.timezone.utc)
    head, old = "a" * 40, "b" * 40

    def run(run_id: int, created: str, sha: str = old, status: str = "completed",
            conclusion: str | None = "failure", event: str = "schedule", title: str = "Nightly") -> dict:
        return {"id": run_id, "created_at": created, "head_sha": sha, "status": status,
                "conclusion": conclusion, "event": event, "display_title": title}

    day_old, hours_old = "2026-12-07T07:54:22Z", "2026-12-08T02:00:00Z"
    failed = 0

    def check(name: str, ok: bool, detail: object = "") -> None:
        nonlocal failed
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
    # Red if a run of ci.yml that is not its night (a push run, a dispatch of the push run's jobs)
    # is read as one, or a night is not.
    check("a run named as the night is ci.yml's night", is_night(run(1, day_old, title="CI night"), ci))
    check("a run of ci.yml named otherwise is not its night", not is_night(run(1, day_old, title="CI"), ci))
    check("every run of nightly.yml is a night", is_night(run(1, day_old, title="anything"), nightly))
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
          seen([run(5, "2026-12-08T09:00:04Z", event="workflow_dispatch")], asked, nightly) == 5)
    check("a dispatch from before the ask is not this one",
          seen([run(5, "2026-12-08T08:59:00Z", event="workflow_dispatch")], asked, nightly) is None)
    check("a scheduled run is not the dispatch", seen([run(5, "2026-12-08T09:00:04Z")], asked, nightly) is None)
    check("a dispatch of ci.yml that is not its night is not the one asked for",
          seen([run(5, "2026-12-08T09:00:04Z", event="workflow_dispatch", title="CI")], asked, ci) is None)
    # Red if the table and a workflow drift apart unnoticed, or a workflow that agrees is refused.
    agreeing = {"nightly.yml": {True: {"workflow_dispatch": None}},
                "ci.yml": {True: {"push": None, "workflow_dispatch": {"inputs": {"night": {"type": "boolean"}}}},
                           "run-name": "${{ inputs.night && 'CI night' || ' ' }}"}}
    pair = (nightly, ci)
    check("workflows that take their nights as the table says pass", findings(pair, agreeing) == [],
          findings(pair, agreeing))
    drifted = [
        ("a night's workflow that is missing", {"ci.yml": agreeing["ci.yml"]}, "no such workflow"),
        ("a workflow with no dispatch", {**agreeing, "nightly.yml": {True: {"schedule": [{"cron": "1 1 * * *"}]}}},
         "takes no workflow_dispatch"),
        ("a dispatch input the workflow does not declare",
         {**agreeing, "ci.yml": {**agreeing["ci.yml"], True: {"workflow_dispatch": None}}}, "no input `night`"),
        ("a schedule beside the dispatcher",
         {**agreeing, "nightly.yml": {True: {"workflow_dispatch": None, "schedule": [{"cron": "1 1 * * *"}]}}},
         "a schedule starts it too"),
        ("a run-name that does not name the night",
         {**agreeing, "ci.yml": {**agreeing["ci.yml"], "run-name": "CI"}}, "does not name its night"),
        ("a workflow read whole that names its runs",
         {**agreeing, "nightly.yml": {True: {"workflow_dispatch": None}, "run-name": "x"}}, "give the night its title"),
    ]
    for name, docs, want in drifted:
        got = findings(pair, docs)
        check(f"refused: {name}", len(got) == 1 and want in got[0], got)
    try:
        load('{"nights": [{"workflow": "a.yml", "inputs": {}, "title": null, "event": null},'
             ' {"workflow": "a.yml", "inputs": {}, "title": null, "event": null}]}')
        check("a table naming a workflow twice is refused", False)
    except ValueError as err:
        check("a table naming a workflow twice is refused", "twice" in str(err))
    try:
        load('{"nights": [{"workflow": "a.yml"}]}')
        check("a table entry without its fields is refused", False)
    except ValueError as err:
        check("a table entry without its fields is refused", "without its fields" in str(err))
    total = len(arms) + 13 + 1 + len(drifted) + 2
    print(f"night-dispatch selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check(Path(__file__).resolve().parents[2])
    repo, apply = None, False
    it = iter(argv)
    for key in it:
        if key == "--repo":
            repo = next(it, None)
        elif key == "--apply":
            apply = True
        else:
            print(__doc__, file=sys.stderr)
            return 2
    if not repo:
        print(__doc__, file=sys.stderr)
        return 2
    return dispatch(repo, apply)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
