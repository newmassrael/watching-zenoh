#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the records `nondefault-tests-gate.sh` hands the planner of its legs,
held to the table the legs are written in.

    nondefault_records.py --check       the script's records of the whole table (`--records`), one a leg,
                                        in the table's order, asking cargo for what its rows say; a row
                                        the script refuses is found by the commit that adds it
    nondefault_records.py --selftest    the judgement, over records and a script of its own

It is no mode of `nondefault_legs.py`, the module that reads those records: a plan lists the parts of
Layer C1bnl with that module, so what it can run is read for every lane whose programs make a plan, and
the script's cargo calls take their words from an array, which no reader of a lane can name
(`lane_digest.py`, "Opaque lanes").
"""

from __future__ import annotations

import argparse
import subprocess
import sys
from collections.abc import Callable
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(Path(__file__).resolve().parent))
import row_table  # noqa: E402  (a sibling: the table of legs)
from nondefault_legs import FIELDS, US, parse_records, requested  # noqa: E402

TABLE = "nondefault_test_legs.toml"
SCRIPT = "nondefault-tests-gate.sh"


def check_records(legs_text: str, records: str) -> list[str]:
    """The findings of `records` against the table `legs_text`."""
    table = row_table.legs(row_table.parse(legs_text))
    legs = parse_records(records)
    if [leg.key for leg in legs] != [leg.name for leg in table]:
        missing = sorted({leg.name for leg in table} - {leg.key for leg in legs})
        return [f"{SCRIPT} --records is not the table's legs in its order: {len(legs)} "
                f"records for {len(table)} legs, none for {', '.join(missing[:5]) or 'no leg'}"]
    findings = []
    for leg, row in zip(legs, table):
        asked = ("-default" in row.tokens,
                 tuple(sorted(t for t in row.tokens if t != "-default" and not t.startswith("@env:"))))
        if requested(leg) != asked:
            findings.append(f"the record of {leg.key} asks cargo for {requested(leg)}, its rows for {asked}")
    return findings


def run_script() -> tuple[int, str, str]:
    """The exit code, the output and the errors of `nondefault-tests-gate.sh --records`."""
    ran = subprocess.run(["bash", str(HERE / SCRIPT), "--records"], text=True, capture_output=True, check=False)
    return ran.returncode, ran.stdout, ran.stderr


def check(legs_text: str, run: Callable[[], tuple[int, str, str]]) -> list[str]:
    """What is wrong with the records `run` prints for the table `legs_text`; a script that refuses a
    row is a finding in its own words."""
    code, records, said = run()
    if code:
        return [f"{SCRIPT} --records exited {code}: {said.strip() or 'it said nothing'}"]
    try:
        return check_records(legs_text, records)
    except (ValueError, row_table.Malformed) as err:
        return [str(err)]


def selftest() -> int:
    def rec(idx: int, key: str, *features: str) -> str:
        fields = dict.fromkeys(FIELDS, "") | {"idx": str(idx), "key": key, "scope": "hook",
                                              "pkg": key.split(":")[0], "features": US.join(features)}
        return "\t".join(fields[name] for name in FIELDS)

    table = row_table.legs_text(["a|hook|x|m::|", "b|lane|-default,z||", "c|lane|||"])
    emitted = [rec(0, "a:m:::0", "--features", "x"), rec(1, "b:*:1", "--no-default-features", "--features", "z"),
               rec(2, "c:*:2")]

    def found(lines: list[str], code: int = 0, said: str = "") -> list[str]:
        return check(table, lambda: (code, "\n".join(lines), said))

    # Red if a package in its own default form, which asks cargo for no feature, is refused.
    assert found(emitted) == [], found(emitted)
    # Red if a leg with no record (a row the script dropped) or a record out of the table's order passes.
    assert "none for c:*:2" in found(emitted[:2])[0], found(emitted[:2])
    assert "in its order" in found(emitted[::-1])[0], found(emitted[::-1])
    # Red if a record that asks cargo for other features than its rows passes.
    wrong = found([*emitted[:2], rec(2, "c:*:2", "--features", "y")])
    assert len(wrong) == 1 and "the record of c:*:2 asks" in wrong[0], wrong
    # Red if a refusal of the script, or a line of another shape, is read as records.
    assert found(emitted, 1, " row 3 names no package\n") == [f"{SCRIPT} --records exited 1: row 3 names no package"]
    assert found([], 2) == [f"{SCRIPT} --records exited 2: it said nothing"], found([], 2)
    assert "has 1 fields" in found(["a"])[0], found(["a"])
    print("nondefault-records selftest: OK")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    if parser.parse_args(argv).selftest:
        return selftest()
    findings = check((HERE / TABLE).read_text(encoding="utf-8"), run_script)
    for finding in findings:
        print(f"nondefault-records: FAIL -- {finding}", file=sys.stderr)
    if not findings:
        print("nondefault-records: OK -- the script's record of every leg asks what the leg's rows say")
    return 1 if findings else 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
