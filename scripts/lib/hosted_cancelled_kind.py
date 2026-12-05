#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4490 (no register item) -- what a hosted run that ended `cancelled` graded,
read from its JOBS rather than from the word.

The item this answers, open-debt item 944, lives in the agent-memory half of the
register, which has no store id for `gate_provenance_lint.py` to resolve; this
sentence and `no register item` in the citation are the honest pair.

## Why the run-level word is not enough

`ci.yml` groups runs by ref and never cancels one in flight, so a push that
lands while a run WAITS replaces the waiting one, and that run ends `cancelled`
having executed no job. The pre-push hook's previous-run gate and its reader of
the newest finished run (both deleted on 2026-12-05) were built on that one shape
and stepped over every `cancelled` run as "replaced". Two other shapes end in the same word:

  * a job that STARTED and ran into its `timeout-minutes` is cancelled by the
    runner, and the run ends `cancelled`. Run 42929004554 (attempt 1): the
    isolated-crate lanes started 00:47:20, ran to 01:17:48 and the runner wrote
    "The job has exceeded the maximum execution time of 30m0s". That is a red;
  * a run in which some jobs FAILED and others timed out also ends `cancelled`.
    Run 43058242762: two jobs `failure` and three jobs past their limits, and
    the gates stepped over it as a replacement.

## What decides, per job

  REPLACED     the job never started: no runner was assigned and no step ran.
               A queued job carries a `started_at` all the same (it is the
               queue time; `hosted_pending_kind.py` measured that), so the
               timestamp is NOT the start signal.
  TIMED_OUT    the job started, the runner states the limit it enforced
               ("exceeded the maximum execution time of <d>") and the job's own
               duration, `completed_at - started_at`, reached that limit. The
               limit is read from the runner's statement and not re-derived from
               the workflow: the runner states the value it enforced after
               expressions, matrix expansion and the 360-minute default, which a
               second reading of the YAML would have to reproduce.
  INCONSISTENT the runner states a limit but the duration falls short of it.
               Not a pass and not a clean timeout: a reader looks.
  INTERRUPTED  the job started and was cancelled with no limit stated: a person
               cancelled it, or a sibling's failure did.
  FAILED       the job ended `failure`, `timed_out` or `startup_failure`.
  PASSED       `success`, `skipped` or `neutral`.

A conclusion this file does not know is refused, never bucketed.

A run that ended `cancelled` with no job started was replaced while it waited;
every replaced run measured on 2026-11-14 materialised no job at all. The run
readers that resolved a whole run's word from these kinds went with the pre-push
hook's previous-run gate (owner decision 2026-12-05); `soft_job_gate.py` reads a
job's start and its pass and fail words from here.

    hosted_cancelled_kind.py --selftest   the job fixtures below, cut from two real runs
"""

from __future__ import annotations

import re
import sys
from datetime import datetime

PASSED = "PASSED"
FAILED = "FAILED"
REPLACED = "REPLACED"
TIMED_OUT = "TIMED_OUT"
INCONSISTENT = "INCONSISTENT"
INTERRUPTED = "INTERRUPTED"

JOB_PASS = frozenset({"success", "skipped", "neutral"})
JOB_FAIL = frozenset({"failure", "timed_out", "startup_failure"})

LIMIT = re.compile(
    r"exceeded the maximum execution time of\s+"
    r"(?:(?P<h>\d+)h)?(?:(?P<m>\d+)m)?(?:(?P<s>\d+(?:\.\d+)?)s)?"
)

# GitHub stamps jobs to the second, so a job cut at exactly its limit can read
# one second short of it.
RESOLUTION_S = 1.0


def _ts(value: object) -> datetime | None:
    if not isinstance(value, str) or not value:
        return None
    return datetime.fromisoformat(value.replace("Z", "+00:00"))


def stated_limit_s(annotations: list[dict]) -> float | None:
    """The limit the runner says it enforced, in seconds, or None."""
    for a in annotations or []:
        m = LIMIT.search(str(a.get("message") or ""))
        if not m or not any(m.group(k) for k in ("h", "m", "s")):
            continue
        return (
            int(m.group("h") or 0) * 3600
            + int(m.group("m") or 0) * 60
            + float(m.group("s") or 0)
        )
    return None


def job_started(job: dict) -> bool:
    if str(job.get("runner_name") or "").strip():
        return True
    return any(
        isinstance(s, dict) and s.get("conclusion") not in (None, "skipped")
        for s in job.get("steps") or []
    )


def classify_job(job: dict, annotations: list[dict]) -> tuple[str, str]:
    """`(kind, detail)` for one job of a finished run. Raises ValueError."""
    if not isinstance(job, dict):
        raise ValueError("a job entry is not an object")
    name = job.get("name") or "?"
    if job.get("status") != "completed":
        raise ValueError(
            f"job {name!r} is {job.get('status')!r}: only a finished run is classified"
        )
    c = job.get("conclusion")
    if c in JOB_PASS:
        return PASSED, f"{name}: {c}"
    if c in JOB_FAIL:
        return FAILED, f"{name}: {c}"
    if c != "cancelled":
        raise ValueError(
            f"job {name!r} concluded {c!r}, which this file does not know; "
            "unclassified is not a pass"
        )
    if not job_started(job):
        return REPLACED, f"{name}: cancelled before it started"
    start, end = _ts(job.get("started_at")), _ts(job.get("completed_at"))
    if start is None or end is None:
        raise ValueError(f"job {name!r} started but carries no start or end time")
    ran = (end - start).total_seconds()
    limit = stated_limit_s(annotations)
    if limit is None:
        return INTERRUPTED, f"{name}: cancelled after {ran:.0f}s with no time limit stated"
    if ran + RESOLUTION_S >= limit:
        return TIMED_OUT, f"{name}: ran {ran:.0f}s against its {limit:.0f}s limit"
    return (
        INCONSISTENT,
        f"{name}: the runner states a {limit:.0f}s limit but the job ran {ran:.0f}s",
    )


# -- selftest -----------------------------------------------------------------


def _job(jid, name, conclusion, started, completed, runner=True, steps=True):
    return {
        "id": jid,
        "name": name,
        "status": "completed",
        "conclusion": conclusion,
        "started_at": started,
        "completed_at": completed,
        "runner_name": f"GitHub Actions {jid % 100000}" if runner else None,
        "steps": (
            [{"name": "Set up job", "status": "completed", "conclusion": "success"}]
            if steps
            else []
        ),
    }


def _limit_note(minutes: int) -> list[dict]:
    return [
        {
            "annotation_level": "failure",
            "message": f"The job has exceeded the maximum execution time of {minutes}m0s",
        },
        {"annotation_level": "failure", "message": "The operation was canceled."},
    ]


def _fixtures() -> list[tuple[str, dict, list[dict], str]]:
    """(name, job, its annotations, kind).

    The first six are jobs of REAL runs read with `gh api` on 2026-11-14, a passing
    control among them; the rest are constructed.
    """
    return [
        # Run 42929004554, attempt 1 (c0455d6f22): the isolated-crate lanes ran into
        # their 30-minute limit; every other job of the 52 passed.
        ("real 42929004554: a passing control",
         _job(130222699651, "validate (Layers A + C0)", "success",
              "2026-11-11T00:19:51Z", "2026-11-11T00:39:26Z"), [], PASSED),
        ("real 42929004554: a job past its 30-minute limit",
         _job(130222700113,
              "isolated-crate lanes (what --workspace unification cannot express)",
              "cancelled", "2026-11-11T00:47:20Z", "2026-11-11T01:17:48Z"),
         _limit_note(30), TIMED_OUT),
        # Run 43058242762 (c2350691b4): two jobs failed and three ran into their
        # limits (30, 20 and 30 minutes); the run ended `cancelled`.
        ("real 43058242762: a failed job under a cancelled run",
         _job(130653395884, "gate provenance (Layer C0)", "failure",
              "2026-11-11T16:25:52Z", "2026-11-11T16:55:01Z"), [], FAILED),
        ("real 43058242762: a job past its 30-minute limit",
         _job(130653395627, "validate + verify + test", "cancelled",
              "2026-11-11T16:25:52Z", "2026-11-11T16:56:04Z"),
         _limit_note(30), TIMED_OUT),
        ("real 43058242762: a job past its 20-minute limit",
         _job(130653396071, "capability cost of the C ABI builds (Layer C1cs)",
              "cancelled", "2026-11-11T16:25:52Z", "2026-11-11T16:46:09Z"),
         _limit_note(20), TIMED_OUT),
        ("real 43058242762: a late job past its 30-minute limit",
         _job(130653396386, "analyzer-crate docs (Layer C1bz)", "cancelled",
              "2026-11-11T16:54:08Z", "2026-11-11T17:24:23Z"),
         _limit_note(30), TIMED_OUT),
        # A queued job cancelled before a runner took it. Its `started_at` is set
        # (the queue time), which is exactly the field that must not be read as a
        # start.
        ("a queued job with a started_at is not a start",
         _job(1, "queued then replaced", "cancelled",
              "2026-11-14T00:00:00Z", "2026-11-14T00:00:05Z", runner=False, steps=False),
         [], REPLACED),
        ("a started job cancelled with no limit stated",
         _job(2, "cancelled by hand", "cancelled",
              "2026-11-14T00:00:00Z", "2026-11-14T00:05:00Z"),
         [{"message": "The operation was canceled."}], INTERRUPTED),
        ("a limit stated but not reached",
         _job(3, "limit stated, duration short", "cancelled",
              "2026-11-14T00:00:00Z", "2026-11-14T00:10:00Z"),
         _limit_note(30), INCONSISTENT),
        ("a cut stamped one second short of the limit",
         _job(6, "cut at the limit, stamped a second early", "cancelled",
              "2026-11-14T00:00:01Z", "2026-11-14T00:30:00Z"),
         _limit_note(30), TIMED_OUT),
    ]


def _refused() -> dict[str, object]:
    return {
        "a job that is not an object": ["x"],
        "unknown job conclusion": _job(
            7, "x", "stale", "2026-11-14T00:00:00Z", "2026-11-14T00:01:00Z"
        ),
        "a job still running": dict(
            _job(8, "x", None, "2026-11-14T00:00:00Z", None), status="in_progress"
        ),
        "started with no end time": _job(9, "x", "cancelled", "2026-11-14T00:00:00Z", None),
    }


def selftest() -> int:
    bad = 0
    seen = set()
    for name, job, notes, kind in _fixtures():
        try:
            got, detail = classify_job(job, notes)
        except ValueError as exc:
            print(f"  BAD  {name}: refused ({exc})")
            bad += 1
            continue
        seen.add(got)
        ok = got == kind
        print(f"  {'ok ' if ok else 'BAD'}  {name}: {got}")
        if not ok:
            print(f"        want {kind}; detail: {detail}")
        bad += not ok
    for name, job in _refused().items():
        try:
            got, _ = classify_job(job, [])
        except ValueError:
            print(f"  ok   refused: {name}")
            continue
        print(f"  BAD  {name}: classified {got} instead of being refused")
        bad += 1
    kinds = {PASSED, FAILED, REPLACED, TIMED_OUT, INCONSISTENT, INTERRUPTED}
    if seen != kinds:
        print(f"  BAD  the fixtures reached only {sorted(seen)} of {sorted(kinds)}")
        bad += 1
    total = len(_fixtures()) + len(_refused()) + 1
    print(f"hosted-cancelled-kind selftest: {total - bad}/{total} arm(s) behaved as claimed")
    return 1 if bad else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    print("usage: hosted_cancelled_kind.py --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
