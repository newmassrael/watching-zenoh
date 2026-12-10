#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4490 (no register item) -- whether a job of a hosted run STARTED, read from
the job rather than from its timestamps, and the conclusion words of a job.

The item this answers, open-debt item 944, lives in the agent-memory half of the
register, which has no store id for `gate_provenance_lint.py` to resolve; this
sentence and `no register item` in the citation are the honest pair.

## Why a job's start is read from its runner and steps

`ci.yml` groups runs by ref and never cancels one in flight, so a push that
lands while a run WAITS replaces the waiting one, and its jobs end `cancelled`
having run nothing. A job that STARTED and was then cancelled (run 42929004554,
attempt 1: the isolated-crate lanes ran into their 30-minute limit) ends in the
same word, and it is a red. What tells them apart is whether the job started:

  * a runner was assigned (`runner_name`), or
  * a step concluded with anything but `skipped`.

A queued job carries a `started_at` all the same (it is the queue time;
`hosted_pending_kind.py` measured that), so the timestamp is NOT the start
signal.

`soft_job_gate.py` reads a soft site's job with these: a job cancelled before it
started ran nothing, and the words below are the job conclusions it grades as a
pass and as a failure.

    hosted_cancelled_kind.py --selftest   the arms below, two of them jobs of a real run
"""

from __future__ import annotations

import sys

JOB_PASS = frozenset({"success", "skipped", "neutral"})
JOB_FAIL = frozenset({"failure", "timed_out", "startup_failure"})


def job_started(job: dict) -> bool:
    if str(job.get("runner_name") or "").strip():
        return True
    return any(
        isinstance(s, dict) and s.get("conclusion") not in (None, "skipped")
        for s in job.get("steps") or []
    )


# -- selftest -----------------------------------------------------------------


def _job(jid, conclusion, started, runner=True, steps=None):
    return {
        "id": jid,
        "status": "completed",
        "conclusion": conclusion,
        "started_at": started,
        "runner_name": f"GitHub Actions {jid % 100000}" if runner else None,
        "steps": steps if steps is not None else [],
    }


_RAN = [{"name": "Set up job", "status": "completed", "conclusion": "success"}]
_SKIPPED = [{"name": "Build", "status": "completed", "conclusion": "skipped"}]


def _arms() -> list[tuple[str, dict, bool]]:
    """(name, job, started). The first two are jobs of run 42929004554, attempt 1."""
    return [
        ("real: a passing job with its runner", _job(130222699651, "success",
                                                     "2026-11-11T00:19:51Z", steps=_RAN), True),
        ("real: a job cut at its limit is a started one",
         _job(130222700113, "cancelled", "2026-11-11T00:47:20Z", steps=_RAN), True),
        ("a queued job with a started_at and no runner is not a start",
         _job(1, "cancelled", "2026-11-14T00:00:00Z", runner=False), False),
        ("a step that ran is a start without a runner name",
         _job(2, "cancelled", "2026-11-14T00:00:00Z", runner=False, steps=_RAN), True),
        ("steps that were all skipped are not a start",
         _job(3, "cancelled", "2026-11-14T00:00:00Z", runner=False, steps=_SKIPPED), False),
        ("a blank runner name is not a runner",
         dict(_job(4, "cancelled", "2026-11-14T00:00:00Z", runner=False), runner_name="  "),
         False),
    ]


def selftest() -> int:
    bad = 0
    arms = _arms()
    for name, job, want in arms:
        got = job_started(job)
        ok = got == want
        print(f"  {'ok ' if ok else 'BAD'}  {name}: started={got}")
        bad += not ok
    words = [
        ("the pass and fail words are disjoint", not (JOB_PASS & JOB_FAIL)),
        ("`cancelled` is in neither: its start decides it",
         "cancelled" not in JOB_PASS | JOB_FAIL),
    ]
    for name, ok in words:
        print(f"  {'ok ' if ok else 'BAD'}  {name}")
        bad += not ok
    total = len(arms) + len(words)
    print(f"hosted-cancelled-kind selftest: {total - bad}/{total} arm(s) behaved as claimed")
    return 1 if bad else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    print("usage: hosted_cancelled_kind.py --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    import pathlib
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
