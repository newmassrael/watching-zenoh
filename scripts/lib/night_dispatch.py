#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the night of `main` is started when `main` has moved, not
when a schedule fires.

## The defect

`nightly.yml` ran on a schedule (`13 0 * * *`). GitHub delays scheduled events under load and
drops some (docs.github.com, "Events that trigger workflows", `schedule`): from 2026-12-04 to
2026-12-08 09:00Z the night was asked for five times and given once, 7 h 41 min late, so every
nightly lane's red went unjudged for days and nothing said so
(docs/design/hosted-verdict-flow.md, 2.4).

## The rule

`.github/workflows/night-dispatch.yml` runs this when a run of `ci.yml` on `main` ends, an
event GitHub does not drop, and it dispatches `nightly.yml` on `main` when the night is due
(`due`): no run of it on `main` is in flight; the newest night that ran (a run with a job: a
pending run replaced by a newer one ran nothing) did not judge the commit `main` is at now; and
that night was created at least `PERIOD_H` hours ago. The runs are read, not the event that made
them: a manual dispatch is a night as a scheduled one was. A dispatch is confirmed by the run it
made appearing (`seen`), so the next dispatcher reads it as in flight and asks for no second.

    night_dispatch.py --repo <owner/name> [--apply]
        says whether the night is due and why; dispatches it with --apply; exit 0, or 1 when the
        runs could not be read or a dispatch made no run
    night_dispatch.py --selftest
"""

from __future__ import annotations

import datetime as dt
import json
import subprocess
import sys
import time

#: The workflow the night is, and the branch it judges.
WORKFLOW = "nightly.yml"
BRANCH = "main"
#: How long after a night the next one is due: the period the schedule asked for.
PERIOD_H = 24
#: A run in one of these states has not ended: a dispatch now would queue a second night.
IN_FLIGHT = ("queued", "in_progress", "requested", "waiting", "pending")
#: How long a dispatch waits for the run it made to appear, and how often it looks.
SEEN_WITHIN_S = 90
SEEN_EVERY_S = 10


def _when(stamp: str) -> dt.datetime:
    return dt.datetime.fromisoformat(stamp.replace("Z", "+00:00"))


def due(runs: list[tuple[dict, int | None]], head: str, now: dt.datetime,
        period_h: int = PERIOD_H) -> tuple[bool, str]:
    """Whether the night is due, and why. `runs` are the workflow's runs on the branch, newest
    first, each with its job count, or None where it was not read (a run that did not end
    cancelled needs none: it ran). `head` is the commit the branch is at."""
    for run, _ in runs:
        if run.get("status") in IN_FLIGHT:
            return False, f"run {run['id']} is {run['status']}"
    for run, jobs in runs:
        if run.get("conclusion") == "cancelled" and not jobs:
            continue
        if run.get("head_sha") == head:
            return False, f"the newest night, run {run['id']}, judged {head[:12]}, the commit {BRANCH} is at"
        age = now - _when(run["created_at"])
        hours = age.total_seconds() / 3600
        if age < dt.timedelta(hours=period_h):
            return False, f"the newest night, run {run['id']}, is {hours:.1f} h old, under {period_h} h"
        return True, f"the newest night, run {run['id']}, is {hours:.1f} h old and judged {run['head_sha'][:12]}"
    return True, f"no night of {BRANCH} has run"


def seen(runs: list[dict], since: dt.datetime) -> int | None:
    """The id of a dispatched run created at or after `since`, or None."""
    for run in runs:
        if run.get("event") == "workflow_dispatch" and _when(run["created_at"]) >= since:
            return run["id"]
    return None


def gh(*args: str) -> str:
    return subprocess.run(["gh", *args], capture_output=True, text=True, check=True).stdout


def read_runs(repo: str) -> list[dict]:
    return json.loads(gh("api", f"repos/{repo}/actions/workflows/{WORKFLOW}/runs?branch={BRANCH}&per_page=30"))[
        "workflow_runs"]


def with_jobs(repo: str, runs: list[dict]) -> list[tuple[dict, int | None]]:
    """Each run with its job count, read only for a run that ended cancelled, up to the first
    night that ran: what `due` reads past it does not change its answer."""
    out: list[tuple[dict, int | None]] = []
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
        runs = read_runs(repo)
        head = json.loads(gh("api", f"repos/{repo}/commits/{BRANCH}"))["sha"]
        listed = with_jobs(repo, runs)
    except (subprocess.CalledProcessError, KeyError, ValueError) as err:
        print(f"night-dispatch: the runs of {WORKFLOW} could not be read ({err}); nothing dispatched")
        return 1
    now = dt.datetime.now(dt.timezone.utc)
    is_due, why = due(listed, head, now)
    if not is_due:
        print(f"night-dispatch: not due: {why}")
        return 0
    if not apply:
        print(f"night-dispatch: due, would dispatch {WORKFLOW} on {BRANCH} (dry run): {why}")
        return 0
    asked = now.replace(microsecond=0)
    try:
        gh("api", "-X", "POST", f"repos/{repo}/actions/workflows/{WORKFLOW}/dispatches", "-f", f"ref={BRANCH}")
    except subprocess.CalledProcessError as err:
        print(f"night-dispatch: the dispatch was refused: {(err.stderr or '').strip() or err}")
        return 1
    deadline = time.monotonic() + SEEN_WITHIN_S
    while time.monotonic() < deadline:
        time.sleep(SEEN_EVERY_S)
        try:
            made = seen(read_runs(repo), asked)
        except (subprocess.CalledProcessError, KeyError, ValueError):
            made = None
        if made is not None:
            print(f"night-dispatch: DISPATCHED {WORKFLOW} on {BRANCH} at {head[:12]}, run {made}: {why}")
            return 0
    print(f"night-dispatch: dispatched {WORKFLOW}, and no run of it appeared within {SEEN_WITHIN_S} s")
    return 1


def selftest() -> int:
    now = dt.datetime(2026, 12, 8, 9, 0, tzinfo=dt.timezone.utc)
    head, old = "a" * 40, "b" * 40

    def run(run_id: int, created: str, sha: str = old, status: str = "completed",
            conclusion: str | None = "failure", event: str = "schedule") -> dict:
        return {"id": run_id, "created_at": created, "head_sha": sha, "status": status,
                "conclusion": conclusion, "event": event}

    day_old, hours_old = "2026-12-07T07:54:22Z", "2026-12-08T02:00:00Z"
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
    failed = 0
    for name, runs, want in arms:
        got, why = due(runs, head, now)
        ok = got == want
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name} ({why})")
    asked = dt.datetime(2026, 12, 8, 9, 0, tzinfo=dt.timezone.utc)
    seen_arms = [
        ("the dispatched run appears", [run(5, "2026-12-08T09:00:04Z", event="workflow_dispatch")], 5),
        ("a dispatch from before the ask is not this one", [run(5, "2026-12-08T08:59:00Z", event="workflow_dispatch")],
         None),
        ("a scheduled run is not the dispatch", [run(5, "2026-12-08T09:00:04Z")], None),
    ]
    for name, runs, want in seen_arms:
        ok = seen(runs, asked) == want
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")
    total = len(arms) + len(seen_arms)
    print(f"night-dispatch selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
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
