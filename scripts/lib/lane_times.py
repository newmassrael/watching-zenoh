#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a sharded lane says of its time, and the count of jobs that gives.

## What a lane says

A lane says one line a piece that finished, `test-sets timed: <lane> <tier> <key> <stamp> <seconds>`
(`line`), and each shard of it, before it runs any, how many jobs the whole deal takes (`plan_lines`). Every
shard deals the whole lane, so each can say it, and a shard cut off at its job's limit has said it. The runs'
logs are read whatever their verdict and file the lines into the lane's record of times (`test_sets.py`,
"Timings"), from which the landing queue writes the count the next run has (`test_sets.py`, "The jobs of a
sharded lane").

A piece no run has timed weighs the median of those timed, as `census_shard_plan.plan` deals it. The first
runs of a lane so guess, and each names more of its pieces: a guess decides how many jobs share the pieces,
never which pieces run. A lane none of whose pieces has a time says no count, for its weights are then no
seconds.

## How many jobs

The least count none of whose jobs, dealt as the shards deal, carries more than a job holds (`jobs`,
`Budget.holds`). The deal itself is asked and not a bound over it: the bound of any deal to the least loaded
job, the mean and one largest piece (Graham, "Bounds on Multiprocessing Timing Anomalies", 1969), asks for
twice the jobs where one piece fills half of one. Where the largest piece alone is more than a job holds there is
no count: more jobs cannot shorten a piece, which has to be cut.

A count in force is kept while it is no less than that and no more than the least for `SHRINK` of what a job
holds (`kept`), so a reading's jitter moves nothing.

Usage:
    lane_times.py --plan LANE --tier TIER --seconds FILE < KEYS
        what a shard of LANE says of the whole deal of KEYS, one a line, heaviest first by the times FILE holds
        (`<key> <seconds>` a line, `test_sets.py --timed`)
    lane_times.py --selftest
"""

from __future__ import annotations

import argparse
import math
import sys
import time
from collections.abc import Callable, Iterable, Mapping
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import census_shard_plan  # noqa: E402  (the deal of a lane's pieces to its shards)
import tool_memory  # noqa: E402

TIMED = "test-sets timed"
#: What the keys of a lane's whole deal begin with, which no piece's does.
PLAN = "plan/"
#: The least count of jobs whose heaviest fits what a job holds, and the least that fits `SHRINK` of it; 0 where a
#: piece alone does not.
JOBS = PLAN + "jobs"
ROOMY = PLAN + "jobs-roomy"
SHRINK = 0.85


class Budget(NamedTuple):
    """The seconds a lane's hosted job may take (its `timeout-minutes`), and those the slowest run of it took before
    the lane ran a piece."""
    limit: int
    setup: int

    @property
    def holds(self) -> float:
        """The seconds of pieces one job is given: what its setup leaves, on a runner a third slower than the one the
        times were read on."""
        return (self.limit - self.setup) * 3 / 4


#: The lanes whose jobs are counted. The setup is the longest of the runs of 2026-12-30, and C1cn's of run 48848967821.
BUDGETS = {
    "C1bf": Budget(960, 350),
    "C1bnl": Budget(3600, 705),
    "C1bzr": Budget(1800, 250),
    "C1cn": Budget(1800, 400),
    "Vmiri": Budget(5400, 110),
}


def line(lane: str, tier: str, key: str, seconds: float, at: float) -> str:
    """The time of the piece `key`, which ended at the clock's `at`, as `test_sets.times_from_log` reads it."""
    spent = f"{seconds:.1f}".removesuffix(".0")
    return f"{TIMED}: {lane} {tier} {key} {time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime(at))} {spent}\n"


#: The seconds of the heaviest of a count of jobs, as a lane deals its pieces to them.
Heaviest = Callable[[int], float]


def heaviest_first(keys: Iterable[str], seconds: dict[str, int]) -> tuple[list[float], Heaviest]:
    """The weight of each of `keys`, and the heaviest job of the deal `census_shard_plan.plan` makes of them."""
    cost = census_shard_plan.costs([(key, "") for key in keys], seconds, [])
    return list(cost.values()), lambda count: census_shard_plan.heaviest(cost, count)


def jobs(weights: list[float], heaviest: Heaviest, holds: float) -> int | None:
    """The least count of jobs none of which carries more than `holds` seconds of the pieces of `weights`, of which
    `heaviest` says what the heaviest carries; None where no count of them does."""
    if max(weights, default=0) > holds:
        return None
    least = max(1, math.ceil(sum(weights) / holds))
    return next((count for count in range(least, max(least, len(weights)) + 1) if heaviest(count) <= holds), None)


def plan_lines(lane: str, tier: str, weights: list[float], heaviest: Heaviest, seconds: Mapping[str, float],
               at: float) -> str:
    """How many jobs the whole deal of `weights`, made by the times `seconds`, takes; nothing where it has no piece's
    time."""
    if all(key.startswith(PLAN) for key in seconds):
        return ""
    holds = BUDGETS[lane].holds
    return "".join(line(lane, tier, key, jobs(weights, heaviest, held) or 0, at)
                   for key, held in ((JOBS, holds), (ROOMY, holds * SHRINK)))


def kept(fits: int, roomy: int, held: int | None) -> int:
    """The count of jobs of a lane whose deal needs `fits`, and `roomy` of a tighter job (0 for none): `held`, the
    count in force, where it lies between the two."""
    return held if held is not None and held >= fits and (held <= roomy or not roomy) else fits


def selftest() -> int:
    said = line("L", "t", "a/b", 7.0, 0.0)
    assert said == "test-sets timed: L t a/b 1970-01-01T00:00:00Z 7\n", said
    assert line("L", "t", "a", 7.26, 0.0).endswith(" 7.3\n")
    # Red if a piece with no time weighs other than the median, or a time of no piece weighs in.
    weights, heaviest = heaviest_first(["a", "b", "c"], {"a": 10, "c": 30, "gone": 900})
    assert sorted(weights) == [10, 20, 30] and [heaviest(n) for n in (1, 2, 3)] == [60, 30, 30], weights
    # Red if a count leaves a job past what it holds, or if one less would not have.
    pieces = {f"p{n}": 1 + (n * n) % 37 for n in range(200)}
    weights, heaviest = heaviest_first(pieces, pieces)
    for holds in (40, 150, 333, 4000):
        count = jobs(weights, heaviest, holds)
        assert count is not None and heaviest(count) <= holds and (count == 1 or heaviest(count - 1) > holds), (holds, count)
    # Red if one piece of half a job's time asks for more jobs than hold the rest beside it.
    weights, heaviest = heaviest_first([f"p{n}" for n in range(41)], {"p0": 50, **{f"p{n}": 5 for n in range(1, 41)}})
    assert jobs(weights, heaviest, 100) == 3, jobs(weights, heaviest, 100)
    # Red if a piece that no job holds is given some count of them, or a deal of no piece none.
    assert jobs([500.0, 1.0], lambda _count: 500.0, 100) is None and jobs([], lambda _count: 0.0, 100) == 1
    # Red if a deal that never fits, though each of its pieces does, is asked for ever.
    assert jobs([60.0, 60.0], lambda _count: 120.0, 100) is None
    said = plan_lines("C1cn", "t", [1000.0, 1000.0], lambda count: 2000 / count, {"a": 1}, 0.0)
    assert said == ("test-sets timed: C1cn t plan/jobs 1970-01-01T00:00:00Z 2\n"
                    "test-sets timed: C1cn t plan/jobs-roomy 1970-01-01T00:00:00Z 0\n"), said
    # Red if a deal whose pieces weigh one each, none having a time, says a count.
    assert plan_lines("C1cn", "t", [1.0], lambda _count: 1.0, {}, 0.0) == ""
    assert plan_lines("C1cn", "t", [1.0], lambda _count: 1.0, {JOBS: 9}, 0.0) == ""
    got = [kept(12, 15, held) for held in (None, 11, 12, 15, 16)] + [kept(12, 0, 40)]
    assert got == [12, 12, 12, 15, 12, 40], got
    print("lane_times selftest: OK")
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="what a sharded lane says of its time")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--plan", metavar="LANE", choices=sorted(BUDGETS))
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--tier")
    ap.add_argument("--seconds", type=Path, metavar="FILE")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.tier is None or args.seconds is None:
        ap.error("--plan takes --tier and --seconds")
    try:
        seconds = census_shard_plan.read_weights(args.seconds.read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        print(f"lane-times: {args.seconds}: {err}", file=sys.stderr)
        return 1
    weights, heaviest = heaviest_first(sys.stdin.read().split(), seconds)
    print(plan_lines(args.plan, args.tier, weights, heaviest, seconds, time.time()), end="")
    return 0


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
