#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4767 (no register item) -- a hosted run that will never start is cancelled, so it stops
holding its concurrency group.

## The defect

`ci.yml` runs one CI run per ref at a time (`concurrency`, `cancel-in-progress: false`), so a
run waits in its group until the run ahead of it ends. On 2026-11-29 a CI run of `main` stood
`queued` from 05:11Z with no job ever created, and every CI run pushed after it waited behind
it, `pending`, for more than six hours: four landings went ungraded, their reds surfaced
together in one later run, and each had to be attributed back through the history. The owner
cancelled it by hand; nothing in the repository would have.

## The rule

A run of a watched workflow that is `queued` and has materialised NO job
(`hosted_pending_kind.classify` answers `NOJOBS`, read from its jobs and not from the word)
for longer than the patience below is cancelled. Nothing else is touched: a run whose jobs
exist and wait for a runner is a queue, not a stall (`UNSTARTED`), a run with a job finished
or running is moving (`MOVING`), and a `pending` run is one waiting in its group for the run
ahead of it, which is the group working. A run whose jobs cannot be read is reported and left.

Cancelling loses that run's verdict and nothing else: it never started, so it graded nothing,
and the next run of the group grades a tree that holds its commit.

## A run the cancel does not take

On 2026-12-08 the cancel of run 47900405510, queued with no job since 2026-12-07 19:24Z, exited 1,
and the watch raised there: no later run was looked at, and the run failed on every schedule after.
A run in a state the ordinary cancel refuses is what GitHub's `force-cancel` is for, so the watch
asks for it next (`cancel_run`); a run neither takes is named and left, the watch goes on to the
next run, and it exits 1 naming each one.

    stalled_run_watch.py --repo <owner/name> [--patience-min N] [--apply]
        lists what it would cancel; cancels it with --apply; exit 0, or 1 when a run
        could not be read or could not be cancelled
    stalled_run_watch.py --selftest
"""

from __future__ import annotations

import datetime as dt
import json
import subprocess
import sys
from pathlib import Path
from typing import Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))
from hosted_pending_kind import NOJOBS, classify  # noqa: E402

#: The workflows whose runs hold a concurrency group a stalled run blocks.
WATCHED = ("CI", "Nightly", "Platform")
#: How long a run may stand queued with no job before it is a stall. A run's jobs are
#: materialised within seconds of its creation when runners are free and within minutes when
#: they are not; a run that has none after this long will not get them.
PATIENCE_MIN = 45


def stalled(run: dict, jobs_payload: dict, now: dt.datetime, patience_min: int) -> bool:
    """Whether `run` (a REST run object) with `jobs_payload` (`{"jobs": [...]}`) is a stall."""
    if run.get("name") not in WATCHED or run.get("status") != "queued":
        return False
    created = dt.datetime.fromisoformat(run["created_at"].replace("Z", "+00:00"))
    if now - created < dt.timedelta(minutes=patience_min):
        return False
    kind, _ = classify(jobs_payload)
    return kind == NOJOBS


def gh(*args: str) -> str:
    return subprocess.run(["gh", *args], capture_output=True, text=True, check=True).stdout


#: The two ways to end a run, in the order they are asked: the ordinary cancel, then the one
#: GitHub gives for a run in a state the ordinary cancel refuses.
CANCELS = ("cancel", "force-cancel")


def cancel_run(post: Callable[[str], tuple[bool, str]]) -> tuple[str | None, list[str]]:
    """Ends a run through `post(endpoint)`, which asks for one of `CANCELS` and answers whether
    GitHub took it and what it said. Returns the endpoint that took it, or None, and what each
    refusal said."""
    refused = []
    for endpoint in CANCELS:
        ok, said = post(endpoint)
        if ok:
            return endpoint, refused
        refused.append(f"{endpoint}: {said.strip() or 'no message'}")
    return None, refused


def post_run(repo: str, run_id: int) -> Callable[[str], tuple[bool, str]]:
    def post(endpoint: str) -> tuple[bool, str]:
        done = subprocess.run(["gh", "api", "-X", "POST", f"repos/{repo}/actions/runs/{run_id}/{endpoint}"],
                              capture_output=True, text=True)
        return done.returncode == 0, done.stderr or done.stdout
    return post


def watch(repo: str, patience_min: int, apply: bool) -> int:
    runs = json.loads(gh("api", f"repos/{repo}/actions/runs?status=queued&per_page=100"))["workflow_runs"]
    now = dt.datetime.now(dt.timezone.utc)
    unread = 0
    uncancelled = []
    for run in runs:
        if run.get("name") not in WATCHED:
            continue
        try:
            jobs = json.loads(gh("api", f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=100"))
            # The REST list names its jobs' state `status`, as `gh run view --json jobs` does.
            payload = {"jobs": [{"status": j["status"], "conclusion": j.get("conclusion")} for j in jobs["jobs"]]}
        except (subprocess.CalledProcessError, KeyError, ValueError) as err:
            print(f"stalled-run-watch: run {run['id']}: its jobs could not be read ({err}); left as it is")
            unread += 1
            continue
        if not stalled(run, payload, now, patience_min):
            continue
        age = now - dt.datetime.fromisoformat(run["created_at"].replace("Z", "+00:00"))
        what = f"run {run['id']} ({run['name']}, {run['head_sha'][:12]}) queued {int(age.total_seconds() // 60)} min with no job"
        if not apply:
            print(f"stalled-run-watch: would cancel {what} (dry run)")
            continue
        took, refused = cancel_run(post_run(repo, run["id"]))
        if took is None:
            print(f"stalled-run-watch: NOT CANCELLED {what}: {'; '.join(refused)}")
            uncancelled.append(str(run["id"]))
        else:
            print(f"stalled-run-watch: CANCELLED ({took}) {what}")
    if uncancelled:
        print(f"stalled-run-watch: {len(uncancelled)} stalled run(s) could not be cancelled: {', '.join(uncancelled)}")
    return 1 if unread or uncancelled else 0


def selftest() -> int:
    now = dt.datetime(2026, 11, 29, 12, 0, tzinfo=dt.timezone.utc)
    old, young = "2026-11-29T05:11:00Z", "2026-11-29T11:50:00Z"
    none_ = {"jobs": []}
    waiting = {"jobs": [{"status": "queued", "conclusion": None}]}
    moving = {"jobs": [{"status": "completed", "conclusion": "success"}, {"status": "queued", "conclusion": None}]}
    arms = [
        ("a CI run queued for hours with no job is a stall", {"name": "CI", "status": "queued", "created_at": old}, none_, True),
        ("a Platform run likewise", {"name": "Platform", "status": "queued", "created_at": old}, none_, True),
        ("a run younger than the patience is not yet one", {"name": "CI", "status": "queued", "created_at": young}, none_, False),
        ("a run whose jobs wait for a runner is a queue", {"name": "CI", "status": "queued", "created_at": old}, waiting, False),
        ("a run with a job finished is moving", {"name": "CI", "status": "queued", "created_at": old}, moving, False),
        ("a pending run waits in its group, and is left", {"name": "CI", "status": "pending", "created_at": old}, none_, False),
        ("a workflow not watched is left", {"name": "Cache prune", "status": "queued", "created_at": old}, none_, False),
    ]
    failed = 0
    for name, run, jobs, want in arms:
        got = stalled(run, jobs, now, PATIENCE_MIN)
        ok = got == want
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")
    try:
        stalled({"name": "CI", "status": "queued", "created_at": old}, {}, now, PATIENCE_MIN)
        print("  FAIL a payload with no job list is refused, not read as no job")
        failed += 1
    except Exception:  # noqa: BLE001 -- the classifier's refusal, whatever its type
        print("  ok   a payload with no job list is refused, not read as no job")
    def answering(*answers: bool) -> tuple[Callable[[str], tuple[bool, str]], list[str]]:
        asked: list[str] = []

        def post(endpoint: str) -> tuple[bool, str]:
            asked.append(endpoint)
            return answers[len(asked) - 1], "" if answers[len(asked) - 1] else "HTTP 409"
        return post, asked

    cancel_arms = [
        ("a run the ordinary cancel takes is not force-cancelled", (True,), "cancel", ["cancel"]),
        ("a run the ordinary cancel refuses is force-cancelled", (False, True), "force-cancel",
         ["cancel", "force-cancel"]),
        ("a run neither takes is named, not raised", (False, False), None, ["cancel", "force-cancel"]),
    ]
    for name, answers, want, want_asked in cancel_arms:
        post, asked = answering(*answers)
        took, refused = cancel_run(post)
        ok = took == want and asked == want_asked and len(refused) == len(want_asked) - (want is not None)
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")
    total = len(arms) + 1 + len(cancel_arms)
    print(f"stalled-run-watch selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    repo, patience, apply = None, PATIENCE_MIN, False
    it = iter(argv)
    for key in it:
        if key == "--repo":
            repo = next(it, None)
        elif key == "--patience-min":
            patience = int(next(it, "0"))
        elif key == "--apply":
            apply = True
        else:
            print(__doc__, file=sys.stderr)
            return 2
    if not repo or patience <= 0:
        print(__doc__, file=sys.stderr)
        return 2
    return watch(repo, patience, apply)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
