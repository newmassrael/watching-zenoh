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
A run in a state the ordinary cancel refuses is what GitHub's `force-cancel` is for. Ending a run
that way is the owner's call, not yet given (2026-12-08), so the watch does not ask for it by
itself: it prints a line that PROPOSES the force-cancel of the run, and asks for it only with
`--force-cancel` (`cancel_run`). A run the cancels it may ask do not take is named and left, the
watch goes on to the next run, and it exits 1 naming each one.

## A run neither cancel takes, judged by the group it would hold

From 2026-12-08 08:25Z both endpoints answered run 47900405510 with HTTP 409, "Cannot cancel a
workflow run that has not been queued yet", on every run of the watch, so the watch was red on each
schedule for a run nothing can end. GitHub's REST reference gives 409 for both endpoints and says no
more; its delete endpoint says nothing of a run that has not ended, so the watch deletes nothing.
The watch exists to free a concurrency group, so a run both refuse is judged by that and not by the
refusal's words: when a later run of its group (same workflow, branch and event) has a job, the
group took that run past it, the stalled one holds nothing, and it is named and passed
(`passed_by`). When none has, it may hold the group and the watch exits 1 naming it. A scheduled
run is never passed this way: the REST run names no cron, and a workflow's crons are groups of
their own (`ci.yml`'s group holds `github.event.schedule`).

## A push job no runner takes

A push run of CI judges every landing since the run before it, and that bound holds only while the
push tier gets runners as soon as its jobs are ready (docs/design/hosted-verdict-flow.md, 4). A job
of a push run that has been ready (its `created_at`: GitHub creates a job when its `needs` are
met) for longer than `STARVED_MIN` with no runner is a capacity red: the watch names it and exits 1,
cancels nothing and asks nothing of it. It is the pool's defect, not the job's; the watch says it so
that a starved verdict is read as a red and not as a slow run.

    stalled_run_watch.py --repo <owner/name> [--patience-min N] [--starved-min N] [--apply]
                         [--force-cancel]
        lists what it would cancel; cancels it with --apply, force-cancelling only with
        --force-cancel; names the push jobs ready past --starved-min with no runner; exit 0, or 1
        when a run could not be read, could not be cancelled and may hold its group, or a push job
        is starved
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
#: How long a run may stand queued with no job before it is a stall, counted from its `updated_at`
#: (the run's last change of state: a run that waited `pending` in its group and left it is not aged
#: by that wait; 47900405510 was never changed, its `updated_at` is its `created_at`). Measured
#: 2026-12-07 12:00Z to 2026-12-08 16:07Z: each of the 17 dispatched and scheduled runs, every one
#: alone in its group, had its first job within the minute it was created (0.0 min at most), with the
#: account's pool full from 09:45Z on, so a job is created whether or not a runner is free. 15 is
#: one period of the watch's schedule: a stall is named on the second look at the latest, and a run
#: between two states is not.
PATIENCE_MIN = 15
#: How long a job of a push run may be ready with no runner before the pool is a red. Measured over
#: the same window, of the 175 push jobs that ran: 74 got a runner within a minute of being ready and
#: 4 more within three, which is GitHub's assignment when a runner is free; the other 97 waited 3 to
#: 148 minutes (median of all 175: 5.1, 75th percentile 33.1), which is waiting for a runner the
#: account's other jobs held. 15 is five times the longest assignment with a runner free, so no
#: assignment reads as a red, and a quarter of the 49 minutes of the longest push job measured
#: (the bound of docs/design/hosted-verdict-flow.md, 4, is two such runs).
STARVED_MIN = 15
#: The runs whose jobs the starvation check reads: the push tier of CI.
PUSH = ("CI", "push")


def when(stamp: str) -> dt.datetime:
    return dt.datetime.fromisoformat(stamp.replace("Z", "+00:00"))


def since_change(run: dict) -> str:
    """When `run` last changed state: its `updated_at`, else its `created_at`."""
    return run.get("updated_at") or run["created_at"]


def stalled(run: dict, jobs_payload: dict, now: dt.datetime, patience_min: int) -> bool:
    """Whether `run` (a REST run object) with `jobs_payload` (`{"jobs": [...]}`) is a stall."""
    if run.get("name") not in WATCHED or run.get("status") != "queued":
        return False
    if now - when(since_change(run)) < dt.timedelta(minutes=patience_min):
        return False
    kind, _ = classify(jobs_payload)
    return kind == NOJOBS


def starved(run: dict, jobs: list[dict], now: dt.datetime, starved_min: int) -> list[tuple[str, int]]:
    """The jobs of `run` (REST run and job objects) that are a push run's, `queued` with no runner,
    and ready for `starved_min` minutes or more, as (name, minutes ready)."""
    if (run.get("name"), run.get("event")) != PUSH or run.get("status") not in ("queued", "in_progress"):
        return []
    out = []
    for job in jobs:
        if job.get("status") != "queued" or job.get("runner_name"):
            continue
        ready = int((now - when(job["created_at"])).total_seconds() // 60)
        if ready >= starved_min:
            out.append((job.get("name", "?"), ready))
    return out


def gh(*args: str) -> str:
    return subprocess.run(["gh", *args], capture_output=True, text=True, check=True).stdout


#: The two ways to end a run, in the order they are asked: the ordinary cancel, then the one
#: GitHub gives for a run in a state the ordinary cancel refuses (asked only with `--force-cancel`).
CANCELS = ("cancel", "force-cancel")


def cancel_run(post: Callable[[str], tuple[bool, str]], force: bool = False) -> tuple[str | None, list[str]]:
    """Ends a run through `post(endpoint)`, which asks for one of `CANCELS` and answers whether
    GitHub took it and what it said; the force-cancel only when `force`. Returns the endpoint that
    took it, or None, and what each refusal said."""
    refused = []
    for endpoint in CANCELS if force else CANCELS[:1]:
        ok, said = post(endpoint)
        if ok:
            return endpoint, refused
        refused.append(f"{endpoint}: {said.strip() or 'no message'}")
    return None, refused


def passed_by(run: dict, later: list[tuple[dict, int]]) -> int | None:
    """The id of a run of `run`'s group created after it that has a job, from `later` (REST run
    objects, each with its job count), or None. Such a run shows the group went on past `run`."""
    if run.get("event") == "schedule":
        return None
    key = (run.get("name"), run.get("head_branch"), run.get("event"))
    for other, jobs in later:
        if ((other.get("name"), other.get("head_branch"), other.get("event")) == key
                and other.get("id") != run.get("id") and other["created_at"] > run["created_at"] and jobs > 0):
            return other["id"]
    return None


def later_runs(repo: str, run: dict) -> list[tuple[dict, int]]:
    """Runs of `run`'s workflow, branch and event created after it, each with its job count, read
    until one has a job. A group whose landings outrun its runs replaces most pending runs, which
    end cancelled with no job, so the runs that ran or are running are read first."""
    query = (f"repos/{repo}/actions/workflows/{run['workflow_id']}/runs?branch={run['head_branch']}"
             f"&event={run['event']}&created=>{run['created_at']}&per_page=100")
    found = json.loads(gh("api", query))["workflow_runs"]
    found.sort(key=lambda r: r.get("status") != "in_progress" and r.get("conclusion") in (None, "cancelled"))
    out = []
    for other in found:
        jobs = json.loads(gh("api", f"repos/{repo}/actions/runs/{other['id']}/jobs?per_page=1"))
        out.append((other, int(jobs["total_count"])))
        if out[-1][1] > 0:
            break
    return out


def post_run(repo: str, run_id: int) -> Callable[[str], tuple[bool, str]]:
    def post(endpoint: str) -> tuple[bool, str]:
        done = subprocess.run(["gh", "api", "-X", "POST", f"repos/{repo}/actions/runs/{run_id}/{endpoint}"],
                              capture_output=True, text=True)
        return done.returncode == 0, done.stderr or done.stdout
    return post


def watch(repo: str, patience_min: int, apply: bool, starved_min: int = STARVED_MIN, force: bool = False) -> int:
    runs = [run for status in ("queued", "in_progress")
            for run in json.loads(gh("api", f"repos/{repo}/actions/runs?status={status}&per_page=100"))["workflow_runs"]]
    now = dt.datetime.now(dt.timezone.utc)
    unread = 0
    uncancelled = []
    hungry = 0
    for run in runs:
        if run.get("name") not in WATCHED:
            continue
        try:
            jobs = json.loads(gh("api", f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=100"))["jobs"]
            # The REST list names its jobs' state `status`, as `gh run view --json jobs` does.
            payload = {"jobs": [{"status": j["status"], "conclusion": j.get("conclusion")} for j in jobs]}
        except (subprocess.CalledProcessError, KeyError, ValueError) as err:
            print(f"stalled-run-watch: run {run['id']}: its jobs could not be read ({err}); left as it is")
            unread += 1
            continue
        for name, ready in starved(run, jobs, now, starved_min):
            print(f"stalled-run-watch: STARVED push run {run['id']} ({run['head_sha'][:12]}): job '{name}' ready "
                  f"{ready} min with no runner (bound {starved_min} min): the pool, not the job")
            hungry += 1
        if not stalled(run, payload, now, patience_min):
            continue
        age = now - when(since_change(run))
        what = f"run {run['id']} ({run['name']}, {run['head_sha'][:12]}) queued {int(age.total_seconds() // 60)} min with no job"
        if not apply:
            print(f"stalled-run-watch: would cancel {what} (dry run)")
            continue
        took, refused = cancel_run(post_run(repo, run["id"]), force)
        if took is None and not force:
            print(f"stalled-run-watch: PROPOSED force-cancel of {what}: {'; '.join(refused)}; the owner's "
                  "decision (--force-cancel asks for it)")
        if took is None:
            try:
                past = passed_by(run, later_runs(repo, run))
            except (subprocess.CalledProcessError, KeyError, ValueError) as err:
                print(f"stalled-run-watch: run {run['id']}: its group's later runs could not be read ({err})")
                past = None
            if past is not None:
                print(f"stalled-run-watch: LEFT {what}: {'; '.join(refused)}; it holds no group: "
                      f"run {past} of its group has a job")
            else:
                print(f"stalled-run-watch: NOT CANCELLED {what}: {'; '.join(refused)}")
                uncancelled.append(str(run["id"]))
        else:
            print(f"stalled-run-watch: CANCELLED ({took}) {what}")
    if uncancelled:
        print(f"stalled-run-watch: {len(uncancelled)} stalled run(s) could not be cancelled and may hold their "
              f"group: {', '.join(uncancelled)}")
    if hungry:
        print(f"stalled-run-watch: {hungry} push job(s) ready past {starved_min} min with no runner")
    return 1 if unread or uncancelled or hungry else 0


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
        # Red if a run is aged by the wait in its group rather than from its last change of state.
        ("a run that left its group just now is not yet one, however old",
         {"name": "CI", "status": "queued", "created_at": old, "updated_at": young}, none_, False),
        ("a run never changed since it was created is aged from then",
         {"name": "CI", "status": "queued", "created_at": old, "updated_at": old}, none_, True),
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
        took, refused = cancel_run(post, force=True)
        ok = took == want and asked == want_asked and len(refused) == len(want_asked) - (want is not None)
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")
    # Red if the watch force-cancels a run without being asked to.
    post, asked = answering(False, True)
    took, refused = cancel_run(post)
    ok = took is None and asked == ["cancel"] and len(refused) == 1
    failed += 0 if ok else 1
    print(f"  {'ok  ' if ok else 'FAIL'} without --force-cancel a refused cancel asks for no force-cancel")
    # Red if a push job waiting for a runner past the bound is not named, or anything else is.
    push = {"name": "CI", "event": "push", "status": "queued"}

    def job(name: str, ready: str, status: str = "queued", runner: str | None = None) -> dict:
        return {"name": name, "created_at": ready, "status": status, "runner_name": runner}

    starve_arms = [
        ("a push job ready past the bound with no runner is starved", push,
         [job("validate", "2026-11-29T11:40:00Z")], [("validate", 20)]),
        ("one ready for less than the bound is not", push, [job("validate", "2026-11-29T11:50:00Z")], []),
        ("one that has a runner, or ran, is not", push,
         [job("a", old, "in_progress", "GitHub Actions 1"), job("b", old, "completed", "GitHub Actions 2")], []),
        ("a running push run's waiting job is", {**push, "status": "in_progress"}, [job("c", old)], [("c", 409)]),
        ("a night's or a dispatch's job is not the push tier's", {**push, "event": "workflow_dispatch"},
         [job("d", old)], []),
        ("another workflow's is not", {**push, "name": "Platform"}, [job("e", old)], []),
    ]
    for name, run, jobs, want in starve_arms:
        got = starved(run, jobs, now, STARVED_MIN)
        ok = got == want
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}{'' if ok else f' {got}'}")
    ghost = {"id": 1, "name": "CI", "head_branch": "main", "event": "push", "created_at": "2026-12-07T19:24:35Z"}

    def after(run_id: int, jobs: int, **over: str) -> tuple[dict, int]:
        return {**ghost, "id": run_id, "created_at": "2026-12-08T04:55:10Z", **over}, jobs

    group_arms = [
        ("a later run of its group with a job passes it", ghost, [after(2, 0), after(3, 36)], 3),
        ("a later run of its group with no job does not", ghost, [after(2, 0)], None),
        ("an earlier run of its group with a job does not", ghost,
         [after(2, 36, created_at="2026-12-07T19:00:00Z")], None),
        ("a run of another branch does not", ghost, [after(2, 36, head_branch="dev")], None),
        ("a run of another event does not", ghost, [after(2, 36, event="workflow_dispatch")], None),
        ("a run of another workflow does not", ghost, [after(2, 36, name="Platform")], None),
        ("a scheduled run is never passed: its cron is not read", {**ghost, "event": "schedule"},
         [after(2, 36, event="schedule")], None),
        ("no later run leaves it holding", ghost, [], None),
    ]
    for name, run, later, want in group_arms:
        ok = passed_by(run, later) == want
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")
    total = len(arms) + 1 + len(cancel_arms) + 1 + len(starve_arms) + len(group_arms)
    print(f"stalled-run-watch selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    repo, patience, starved_min, apply, force = None, PATIENCE_MIN, STARVED_MIN, False, False
    it = iter(argv)
    for key in it:
        if key == "--repo":
            repo = next(it, None)
        elif key == "--patience-min":
            patience = int(next(it, "0"))
        elif key == "--starved-min":
            starved_min = int(next(it, "0"))
        elif key == "--apply":
            apply = True
        elif key == "--force-cancel":
            force = True
        else:
            print(__doc__, file=sys.stderr)
            return 2
    if not repo or patience <= 0 or starved_min <= 0:
        print(__doc__, file=sys.stderr)
        return 2
    return watch(repo, patience, apply, starved_min, force)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
