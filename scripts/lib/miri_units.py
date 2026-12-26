#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the interpreter's units, as `scripts/verify-miri.sh` reads them.

  python3 scripts/lib/miri_units.py --units miri                    one line a unit (`verify_plan.unit_line`)
  python3 scripts/lib/miri_units.py --parts miri [--shard K/N]      the parts the lane is judged in
  python3 scripts/lib/miri_units.py --held LOG TARGET...            each target passed a test in the run
  python3 scripts/lib/miri_units.py --filtered LOG FILTER...        each filter ran a test that passed
  python3 scripts/lib/miri_units.py --selftest

The units and every rule are `verify_plan.py`'s. A unit of this lane names its cargo arguments, so none
is resolved from the C library's profile or a kit image, which that program does for the other lanes:
each unit is keyed by all its program names, and that resolution names most of the tree.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import tool_memory  # noqa: E402
import verify_plan  # noqa: E402

LANE = "miri"


def line_of(unit: verify_plan.Unit) -> str:
    """The unit's line; Refused for one whose arguments are resolved, which this program does not do."""
    if unit.source != "args":
        raise verify_plan.Refused(f"unit {unit.unit} of {unit.crate} is resolved from {unit.source}, "
                                  "and a unit of the interpreter's lane names its cargo arguments")
    return verify_plan.unit_line(unit, unit.args)


def selftest() -> int:
    unit = verify_plan.Unit("u", "c", "args", ("--features", "x"), lanes=verify_plan.MIRI, filters=("m::",), env=("A=1",))
    assert line_of(unit) == "u|c|--features x --lib|m::|A=1||1", line_of(unit)
    # Red if a unit of this lane whose arguments are resolved is given a line without them.
    try:
        raise AssertionError(line_of(verify_plan.Unit("v", "c", "library", lanes=verify_plan.MIRI)))
    except verify_plan.Refused as error:
        assert "names its cargo arguments" in str(error), str(error)
    print("miri_units selftest: 2 cases pass")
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
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.shard is not None and args.parts is None:
        ap.error("--shard takes --parts")
    try:
        if args.units is not None:
            print("\n".join(line_of(unit) for unit in verify_plan.units_of(LANE)))
        elif args.parts is not None:
            parts = verify_plan.parts_of(LANE)
            print("\n".join(parts if args.shard is None else verify_plan.shard_of(parts, args.shard)))
        elif args.held is not None:
            verify_plan.judge_run(args.held, verify_plan.held_findings, "--held", "test target")
        else:
            verify_plan.judge_run(args.filtered, verify_plan.filtered_findings, "--filtered", "filter")
    except (verify_plan.Refused, OSError) as error:
        print(f"  miri-units FAIL: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
