#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the interpreter's units, as `scripts/verify-miri.sh` reads them.

  python3 scripts/lib/miri_units.py --units miri                    one line a unit (`verify_plan.unit_line`)
  python3 scripts/lib/miri_units.py --parts miri [--shard K/N [--seconds FILE]]
                                                                    the parts the lane is judged in
  python3 scripts/lib/miri_units.py --held LOG TARGET...            each target passed a test in the run
  python3 scripts/lib/miri_units.py --filtered LOG FILTER...        each filter ran a test that passed
  python3 scripts/lib/miri_units.py --selftest

The units and every rule are `verify_plan.py`'s. A unit of this lane names its cargo arguments, so none
is resolved from the C library's profile or a kit image, which that program does for the other lanes:
each unit is keyed by all its program names, and that resolution names most of the tree.

Shard K of N, one of the hosted jobs the lane is split over, holds the parts `census_shard_plan.plan` deals it
by the seconds of FILE (`test_sets.py --timed Vmiri`), heaviest first.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import census_shard_plan  # noqa: E402
import tool_memory  # noqa: E402
import verify_plan  # noqa: E402

LANE = "miri"


def line_of(unit: verify_plan.Unit) -> str:
    """The unit's line; Refused for one whose arguments are resolved, which this program does not do."""
    if unit.source != "args":
        raise verify_plan.Refused(f"unit {unit.unit} of {unit.crate} is resolved from {unit.source}, "
                                  "and a unit of the interpreter's lane names its cargo arguments")
    return verify_plan.unit_line(unit, unit.args)


def shard_of(parts: list[str], shard: str, seconds: dict[str, int]) -> list[str]:
    """The parts shard `K/N` runs, by the `seconds` of each. Refused for a shard that is not K of N, and for
    one that holds no part."""
    m = re.fullmatch(r"(0|[1-9][0-9]*)/([1-9][0-9]*)", shard)
    if m is None or int(m.group(1)) >= int(m.group(2)):
        raise verify_plan.Refused(f"shard {shard!r} is not K/N with K below N")
    held = census_shard_plan.plan([(part, "") for part in parts], seconds, int(m.group(2)), [])[int(m.group(1))]
    if not held:
        raise verify_plan.Refused(f"shard {shard} of {len(parts)} part(s) holds none")
    return held


def selftest() -> int:
    unit = verify_plan.Unit("u", "c", "args", ("--features", "x"), lanes=verify_plan.MIRI, filters=("m::",), env=("A=1",))
    assert line_of(unit) == "u|c|--features x --lib|m::|A=1||1", line_of(unit)
    # Red if a unit of this lane whose arguments are resolved is given a line without them.
    try:
        raise AssertionError(line_of(verify_plan.Unit("v", "c", "library", lanes=verify_plan.MIRI)))
    except verify_plan.Refused as error:
        assert "names its cargo arguments" in str(error), str(error)
    # Red if the shards of one count do not hold every part once, whatever the times know, or if two parts that take
    # most of the lane are dealt to one shard.
    five = ["a.c", "b.c", "c.c", "d.c", "e.c"]
    times = {"a.c": 900, "c.c": 1000, "b.c": 5, "gone.c": 9999}
    for seconds in ({}, times):
        for count in (1, 2, 3):
            assert sorted(p for k in range(count) for p in shard_of(five, f"{k}/{count}", seconds)) == five, (count, seconds)
    assert [next(k for k in (0, 1) if part in shard_of(five, f"{k}/2", times)) for part in ("a.c", "c.c")] == [1, 0]
    # Red if a shard that is not one of its count, or holds nothing, runs as none.
    for bad, why in (("2/2", "is not K/N"), ("1", "is not K/N"), ("a/2", "is not K/N"), ("01/2", "is not K/N"),
                     ("-1/2", "is not K/N"), ("1/0", "is not K/N"), ("5/6", "holds none")):
        try:
            raise AssertionError((bad, shard_of(five, bad, {})))
        except verify_plan.Refused as error:
            assert why in str(error), str(error)
    print("miri_units selftest: OK")
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="the units of the interpreter's lane")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--units", choices=[LANE])
    mode.add_argument("--parts", choices=[LANE])
    mode.add_argument("--held", nargs="+", metavar="LOG_THEN_TARGET")
    mode.add_argument("--filtered", nargs="+", metavar="LOG_THEN_FILTER")
    ap.add_argument("--shard", metavar="K/N")
    ap.add_argument("--seconds", type=Path, metavar="FILE")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.shard is not None and args.parts is None:
        ap.error("--shard takes --parts")
    if args.seconds is not None and args.shard is None:
        ap.error("--seconds takes --shard")
    try:
        if args.units is not None:
            print("\n".join(line_of(unit) for unit in verify_plan.units_of(LANE)))
        elif args.parts is not None:
            parts = verify_plan.parts_of(LANE)
            if args.shard is not None:
                seconds = {} if args.seconds is None else census_shard_plan.read_weights(
                    args.seconds.read_text(encoding="utf-8"))
                parts = shard_of(parts, args.shard, seconds)
            print("\n".join(parts))
        elif args.held is not None:
            verify_plan.judge_run(args.held, verify_plan.held_findings, "--held", "test target")
        else:
            verify_plan.judge_run(args.filtered, verify_plan.filtered_findings, "--filtered", "filter")
    except (verify_plan.Refused, OSError, ValueError) as error:
        print(f"  miri-units FAIL: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
