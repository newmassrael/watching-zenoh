#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the zenoh-c ABI's symbols on the two engines: for each
cooperative library that stands beside a tokio one, the names the tokio library exports and the
cooperative one does not, held so that they only fall, until the doors that differ are exported on
both engines and the delta is empty.

## Why

docs/design/t6-capic-on-coop.md, section 3: every exported function of `wz-capi-c` is one
definition, so a symbol's signature is the same on either engine, and the two libraries differ only
in which symbols they export. That is a reading of the source. What a C program linked against the
tokio library needs is a reading of the artifacts: every name it may call is defined by the
cooperative library too. This gate reads the libraries and holds the names that are not.

## The pairs

The builds marked `beside` in `deploy/engine_swap_perf.json` (`engine_swap_perf_gate.py`): each a
cooperative size case standing beside a tokio size case of its swap, with the same capabilities on
`os-host`. Both are size cases (`capability_cost_gate.CASES`), whose libraries the size gate leaves
(`capability_cost_gate.case_lib`, built by its `--measure`).

## The reading

Each library's defined dynamic symbols, `nm -D --defined-only`, their version suffix left off
and the absolute (version definition) entries skipped. The delta of a pair is the names the tokio
library defines and the cooperative one does not. Names only the cooperative library defines are
counted and reported, not judged: a program linked against the tokio library does not call them.

## The table

`deploy/capi_c_engine_symbols.json`, schema `wz-capi-c-engine-symbols/1`, one row a cooperative
case:

    {"beside": "<the tokio case>", "delta": [<names>, sorted, each once] or null}

Its rows are exactly the pairs of the swap table. A row of null is not read yet; a row of [] is
locked empty.

## The rules of --check

    a name in a pair's delta that its row does not hold             FAIL
    a table whose rows are not the swap table's beside pairs        FAIL
    a pair whose case the size gate does not have                   FAIL
    a malformed table                                               FAIL
    a pair with a library not built, or a row of null               NOT-MEASURED
    a row holding a name the cooperative library now defines       PASS, the tighter row printed

The exit status is 1 for a FAIL, 3 for NOT-MEASURED and no FAIL, 0 when every pair was judged and
held. A row moves only by `--fill` in a commit that says why.

## Modes

    --selftest          every rule driven through a fixture that breaks it, and a clean one
    --declared          the table well formed and its rows the beside pairs (no build)
    --check             judge every built pair's libraries against its row
    --fill              print the rows the built libraries write, to commit
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from collections.abc import Iterable, Mapping
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import capability_cost_gate  # noqa: E402  (the size cases and their libraries)
import engine_swap_perf_gate  # noqa: E402  (the swaps and the builds marked beside)

ROOT = Path(__file__).resolve().parents[2]
TABLE = Path("deploy/capi_c_engine_symbols.json")
SCHEMA = "wz-capi-c-engine-symbols/1"
TABLE_KEYS = {"about", "schema", "pairs"}
ROW_KEYS = {"beside", "delta"}
# Symbol types of a defined dynamic symbol that a caller cannot bind: the absolute entries a
# version script writes for each version it defines.
NOT_CALLABLE = {"A"}
NOT_MEASURED = 3


class Malformed(ValueError):
    """A table that cannot be judged."""


def exported_names(listing: str) -> set[str]:
    """The names an `nm -D --defined-only` listing defines, without their symbol version."""
    out: set[str] = set()
    for line in listing.splitlines():
        parts = line.split()
        if len(parts) != 3 or parts[1] in NOT_CALLABLE or parts[1] in ("U", "w", "v"):
            continue
        out.add(parts[2].split("@", 1)[0])
    return out


def beside_pairs(swaps: Mapping) -> dict[str, str]:
    """Each cooperative case of the swap table that stands beside a tokio case, with that case."""
    pairs: dict[str, str] = {}
    for name, swap in swaps["swaps"].items():
        for build in swap["builds"]:
            if "beside" not in build:
                continue
            if build["case"] in pairs:
                raise Malformed(f"swap {name}: {build['case']} stands beside a case twice")
            pairs[build["case"]] = build["beside"]
    return pairs


def parse_table(text: str, pairs: Mapping[str, str]) -> dict:
    try:
        table = json.loads(text)
    except json.JSONDecodeError as err:
        raise Malformed(f"the table is not JSON: {err}") from None
    if not isinstance(table, dict) or set(table) != TABLE_KEYS:
        raise Malformed(f"the table's keys are not {sorted(TABLE_KEYS)}")
    if table["schema"] != SCHEMA:
        raise Malformed(f"the table's schema is {table['schema']!r}, not {SCHEMA!r}")
    rows = table["pairs"]
    if not isinstance(rows, dict):
        raise Malformed("`pairs` is not an object")
    if sorted(rows) != sorted(pairs):
        missing = sorted(set(pairs) - set(rows))
        extra = sorted(set(rows) - set(pairs))
        raise Malformed(f"the table's rows are not the swap table's beside pairs (missing "
                        f"{missing}, not a pair {extra})")
    for case, row in rows.items():
        if not isinstance(row, dict) or set(row) != ROW_KEYS:
            raise Malformed(f"{case}: its keys are not {sorted(ROW_KEYS)}")
        if row["beside"] != pairs[case]:
            raise Malformed(f"{case}: beside {row['beside']!r} in the table and {pairs[case]!r} "
                            "in the swap table")
        delta = row["delta"]
        if delta is None:
            continue
        if not (isinstance(delta, list) and all(isinstance(n, str) and n for n in delta)):
            raise Malformed(f"{case}: `delta` is a list of names or null")
        if delta != sorted(set(delta)):
            raise Malformed(f"{case}: `delta` is sorted and names each symbol once")
    return table


def judge(table: dict, readings: Mapping[str, tuple[set[str], set[str]] | None],
          cases: Iterable[str]) -> tuple[list[str], list[str]]:
    """The FAIL lines and the other lines of the readings (the tokio library's names and the
    cooperative one's, keyed by the cooperative case; None: a library not built)."""
    fails: list[str] = []
    notes: list[str] = []
    known = set(cases)
    for case, row in sorted(table["pairs"].items()):
        partner = row["beside"]
        absent = [c for c in (case, partner) if c not in known]
        if absent:
            fails.append(f"FAIL {case}: {', '.join(absent)} is no size case, so its library is "
                         "built by no lane")
            continue
        got = readings.get(case)
        if got is None:
            notes.append(f"NOT-MEASURED {case}: a library of the pair is not built")
            continue
        tokio, coop = got
        delta = sorted(tokio - coop)
        only_coop = len(coop - tokio)
        if row["delta"] is None:
            notes.append(f"NOT-MEASURED {case}: no row yet; the reading is {len(delta)} names "
                         f"{delta}")
            continue
        held = set(row["delta"])
        grown = [n for n in delta if n not in held]
        if grown:
            fails.append(f"FAIL {case}: {partner} exports {len(grown)} names {case} does not and "
                         f"its row does not hold: {', '.join(grown)}")
        elif len(delta) < len(held):
            notes.append(f"PASS {case}: {len(delta)} names beside {partner}, below its row of "
                         f"{len(held)}: write the tighter row with --fill")
        else:
            notes.append(f"PASS {case}: {len(delta)} names beside {partner}"
                         + (" (locked empty)" if not held else ""))
        if only_coop:
            notes.append(f"  {case} exports {only_coop} names {partner} does not (not judged)")
    return fails, notes


def read_libraries(pairs: Mapping[str, str], cases: Mapping[str, object]
                   ) -> dict[str, tuple[set[str], set[str]] | None]:
    triple = capability_cost_gate.host_triple()

    def names(case_id: str) -> set[str] | None:
        lib = capability_cost_gate.case_lib(cases[case_id], triple)
        if not lib.is_file():
            return None
        listing = subprocess.run(["nm", "-D", "--defined-only", str(lib)],
                                 capture_output=True, text=True, check=True).stdout
        return exported_names(listing)

    out: dict[str, tuple[set[str], set[str]] | None] = {}
    for case, partner in pairs.items():
        if case not in cases or partner not in cases:
            continue
        tokio, coop = names(partner), names(case)
        out[case] = None if tokio is None or coop is None else (tokio, coop)
    return out


def swap_pairs() -> dict[str, str]:
    swaps = engine_swap_perf_gate.parse_table(
        (ROOT / engine_swap_perf_gate.TABLE).read_text(encoding="utf-8"))
    return beside_pairs(swaps)


# --- selftest -------------------------------------------------------------------------------------


DOORS = ("wz_capi_c_config_disposition", "wz_capi_c_config_honoured",
         "wz_capi_c_config_honoured_count", "wz_capi_c_layout", "wz_capi_c_layout_name")


def selftest() -> int:
    failures: list[str] = []
    ran = 0

    def expect(label: str, ok: bool) -> None:
        nonlocal ran
        ran += 1
        if not ok:
            failures.append(label)

    listing = ("0000000000012340 T z_open\n"
               "0000000000012400 T wz_capi_c_layout@@WZ_1.0\n"
               "0000000000020000 D z_static_data\n"
               "0000000000000000 A WZ_1.0\n"
               "                 U malloc@GLIBC_2.2.5\n"
               "                 w __gmon_start__\n"
               "0000000000012500 W z_weak_forward\n")
    expect("a listing's defined names are read without their version, the version entries "
           "and anything undefined left out",
           exported_names(listing) == {"z_open", "wz_capi_c_layout", "z_static_data",
                                       "z_weak_forward"})

    swaps = {"swaps": {
        "client": {"builds": [{"case": "capic-a"}, {"case": "capic-a-coop", "beside": "capic-a"}]},
        "router": {"builds": [{"case": "capic-r"}, {"case": "capic-r-coop", "beside": "capic-r"}]},
    }}
    pairs = beside_pairs(swaps)
    expect("the pairs are the builds marked beside, in every swap",
           pairs == {"capic-a-coop": "capic-a", "capic-r-coop": "capic-r"})
    cases = ["capic-a", "capic-a-coop", "capic-r", "capic-r-coop"]

    def table(a: object, r: object) -> dict:
        return {"about": "fixture", "schema": SCHEMA,
                "pairs": {"capic-a-coop": {"beside": "capic-a", "delta": a},
                          "capic-r-coop": {"beside": "capic-r", "delta": r}}}

    def run(t: dict, readings: dict, of: list[str] = cases) -> tuple[list[str], list[str]]:
        return judge(parse_table(json.dumps(t), pairs), readings, of)

    common = {"z_open", "z_close", "z_put"}
    doors = set(DOORS)
    fails, notes = run(table([], []), {"capic-a-coop": (common, set(common)),
                                       "capic-r-coop": (common, set(common))})
    expect("control: two libraries with the same names pass, each pair locked empty",
           fails == [] and sum("(locked empty)" in n for n in notes) == 2)
    fails, notes = run(table(sorted(doors), []), {"capic-a-coop": (common | doors, set(common)),
                                                  "capic-r-coop": (common, set(common))})
    expect("the five doors missing from the cooperative library pass against a row holding them",
           fails == [] and any(n.startswith("PASS capic-a-coop: 5 names") for n in notes))
    fails, _ = run(table([], []), {"capic-a-coop": (common | {"z_get"}, set(common)),
                                   "capic-r-coop": (common, set(common))})
    expect("a name the tokio library exports and the cooperative one does not, not in the row, "
           "fails and is named",
           any(f.startswith("FAIL capic-a-coop") and "z_get" in f for f in fails))
    fails, _ = run(table(sorted(doors), []),
                   {"capic-a-coop": (common | doors | {"z_get"}, set(common)),
                    "capic-r-coop": (common, set(common))})
    expect("a delta that grows past its row fails, the held names not repeated",
           any(f.startswith("FAIL capic-a-coop: capic-a exports 1 names") for f in fails))
    fails, notes = run(table(sorted(doors), []),
                       {"capic-a-coop": (common | doors, common | {"wz_capi_c_layout"}),
                        "capic-r-coop": (common, set(common))})
    expect("a delta that fell below its row passes and asks for the tighter row",
           fails == [] and any("write the tighter row" in n for n in notes))
    fails, notes = run(table([], []), {"capic-a-coop": (set(common), common | {"z_coop_only"}),
                                       "capic-r-coop": (common, set(common))})
    expect("a name only the cooperative library exports is reported, not judged",
           fails == [] and any("exports 1 names capic-a does not" in n for n in notes))
    fails, notes = run(table(None, []), {"capic-a-coop": (common, set(common)),
                                         "capic-r-coop": None})
    expect("an unfilled row and an unbuilt library are NOT-MEASURED, never a pass",
           fails == [] and sum(n.startswith("NOT-MEASURED") for n in notes) == 2)
    fails, _ = run(table([], []), {}, ["capic-a", "capic-a-coop", "capic-r"])
    expect("a pair whose case the size gate lacks fails",
           any(f.startswith("FAIL capic-r-coop") for f in fails))

    def refused(t: dict) -> bool:
        try:
            parse_table(json.dumps(t), pairs)
        except Malformed:
            return True
        return False

    bad = table([], [])
    del bad["pairs"]["capic-r-coop"]
    expect("a table missing a pair is refused", refused(bad))
    bad = table([], [])
    bad["pairs"]["capic-x-coop"] = {"beside": "capic-x", "delta": []}
    expect("a table with a row the swap table does not pair is refused", refused(bad))
    bad = table([], [])
    bad["pairs"]["capic-a-coop"]["beside"] = "capic-r"
    expect("a row beside another case than the swap table's is refused", refused(bad))
    expect("an unsorted delta is refused", refused(table(["z_b", "z_a"], [])))
    expect("a delta naming a symbol twice is refused", refused(table(["z_a", "z_a"], [])))
    expect("a delta that is not a list of names is refused", refused(table("z_a", [])))
    bad = table([], [])
    bad["schema"] = "wz-capi-c-engine-symbols/0"
    expect("another schema is refused", refused(bad))
    twice = {"swaps": {"one": {"builds": [{"case": "capic-a-coop", "beside": "capic-a"}]},
                       "two": {"builds": [{"case": "capic-a-coop", "beside": "capic-b"}]}}}
    try:
        beside_pairs(twice)
        expect("a case beside two cases is refused", False)
    except Malformed:
        expect("a case beside two cases is refused", True)
    real = swap_pairs()
    sizes = {c.id for c in capability_cost_gate.CASES}
    expect("the swap table's beside pairs are read as the population, each a pair of size cases",
           real != {} and all(c in sizes and p in sizes for c, p in real.items()))

    if failures:
        for label in failures:
            print(f"capi_c_engine_symbol_gate selftest: FAIL {label}")
        return 1
    print(f"capi_c_engine_symbol_gate selftest: {ran} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    for flag in ("--selftest", "--declared", "--check", "--fill"):
        mode.add_argument(flag, action="store_true")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    try:
        pairs = swap_pairs()
        table = parse_table((ROOT / TABLE).read_text(encoding="utf-8"), pairs)
    except (Malformed, engine_swap_perf_gate.Malformed, OSError) as err:
        print(f"capi_c_engine_symbol_gate: FAIL {err}")
        return 1
    cases = {c.id: c for c in capability_cost_gate.CASES}
    if args.declared:
        absent = sorted({c for pair in pairs.items() for c in pair} - set(cases))
        if absent:
            print(f"capi_c_engine_symbol_gate: FAIL no size case {absent}")
            return 1
        print(f"capi_c_engine_symbol_gate: PASS the table holds the {len(pairs)} beside pairs")
        return 0
    readings = read_libraries(pairs, cases)
    if args.fill:
        rows = {case: {"beside": row["beside"],
                       "delta": (sorted(readings[case][0] - readings[case][1])
                                 if readings.get(case) is not None else row["delta"])}
                for case, row in sorted(table["pairs"].items())}
        sys.stdout.write(json.dumps(rows, indent=2) + "\n")
        return 0
    fails, notes = judge(table, readings, cases)
    for line in fails + notes:
        print(f"capi_c_engine_symbol_gate: {line}")
    if fails:
        print("capi_c_engine_symbol_gate: FAIL")
        return 1
    if any(n.startswith("NOT-MEASURED") for n in notes):
        print("capi_c_engine_symbol_gate: NOT-MEASURED")
        return NOT_MEASURED
    print("capi_c_engine_symbol_gate: PASS")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
