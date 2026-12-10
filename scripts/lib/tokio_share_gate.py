#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the tokio engine's share of the zenoh-c ABI's libraries: the code bytes of each `capic-*` size
case that belong to the tokio engine, held so that they only fall, until the swap takes them to 0.

## Why

docs/design/tokio-engine-exit.md, section 3.1 sizes each step of the exit by the tokio engine's
share of a case's code, read off `nm -C -S` by hand. This gate makes that reading a row: a step of
the exit that moves code off the tokio engine shows as a fall, and a commit that grows the tokio
engine while the exit is under way (A8: no row of another lane closes by porting a body onto it)
fails.

## The reading

Each case's library as the size gate leaves it (`capability_cost_gate.case_lib`, built by its
`--measure`), read with `nm -S -C --defined-only`. Its code bodies are the size gate's
(`capability_cost_gate.code_bodies`: a symbol with a size, of a text type, one per address). A body
belongs to the tokio engine when its demangled name names one of the engine's crates anywhere:

    the size gate's TOKIO_ENGINE pattern (wz_capi_core, wz_runtime_tokio), and
    tokio and the tokio_* crates (tokio_util, tokio_rustls, ...)

anywhere in the name, generic arguments included: an instance of another crate's generic body for
a type of the tokio engine exists because the engine does, and goes with it.

    engine_bytes   the code bytes of the bodies that belong to the tokio engine
    code_bytes     the code bytes of every body

## The table

`deploy/tokio_share.json`, schema `wz-tokio-share/1`: a `tolerance` and one row a case,

    {"engine_bytes": <int or null>, "code_bytes": <int or null>}

Its cases are exactly the size gate's `capic-*` cases. A row of null is not measured yet; a row at
0 engine bytes is locked there.

## The rules of --check

    a case whose engine bytes are above its row times one plus the
    tolerance                                                      FAIL
    a locked case (row at 0) with any engine byte                  FAIL
    a table whose cases are not the size gate's capic-* cases      FAIL
    a malformed table                                              FAIL
    a case with no library built, or a row of null                 NOT-MEASURED
    a case below its row by more than the tolerance                PASS, the tighter row printed

The exit status is 1 for a FAIL, 3 for NOT-MEASURED and no FAIL, 0 when every case was judged and
held. A row moves only by `--fill` in a commit that says why.

## Modes

    --selftest          every rule driven through a fixture that breaks it, and a clean one
    --declared          the table well formed and its cases the size gate's (no build)
    --check             judge every built case's library against its row
    --fill              print the rows the built libraries write, to commit
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from collections.abc import Iterable, Mapping
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import capability_cost_gate  # noqa: E402  (the size cases, their libraries and their code bodies)

ROOT = Path(__file__).resolve().parents[2]
TABLE = Path("deploy/tokio_share.json")
SCHEMA = "wz-tokio-share/1"
TABLE_KEYS = {"about", "schema", "tolerance", "cases"}
ROW_KEYS = {"engine_bytes", "code_bytes"}
CASE_PREFIX = "capic-"
SCOPE = re.compile(capability_cost_gate.TOKIO_ENGINE + r"|\btokio(?:_\w+)?::")
NOT_MEASURED = 3


class Malformed(ValueError):
    """A table that cannot be judged."""


def share(listing: str) -> tuple[int, int]:
    """The engine bytes and the code bytes of an `nm -S -C --defined-only` listing."""
    bodies = capability_cost_gate.code_bodies(listing)
    engine = sum(b.size for b in bodies if SCOPE.search(b.name))
    return engine, sum(b.size for b in bodies)


def _count(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value >= 0


def parse_table(text: str, cases: Iterable[str]) -> dict:
    try:
        table = json.loads(text)
    except json.JSONDecodeError as err:
        raise Malformed(f"the table is not JSON: {err}") from None
    if not isinstance(table, dict) or set(table) != TABLE_KEYS:
        raise Malformed(f"the table's keys are not {sorted(TABLE_KEYS)}")
    if table["schema"] != SCHEMA:
        raise Malformed(f"the table's schema is {table['schema']!r}, not {SCHEMA!r}")
    tol = table["tolerance"]
    if not isinstance(tol, (int, float)) or isinstance(tol, bool) or not 0 <= tol < 1:
        raise Malformed("`tolerance` is a share under 1")
    rows = table["cases"]
    if not isinstance(rows, dict):
        raise Malformed("`cases` is not an object")
    want = sorted(cases)
    if sorted(rows) != want:
        missing = sorted(set(want) - set(rows))
        extra = sorted(set(rows) - set(want))
        raise Malformed(f"the table's cases are not the size gate's {CASE_PREFIX}* cases "
                        f"(missing {missing}, not a case {extra})")
    for case, row in rows.items():
        if not isinstance(row, dict) or set(row) != ROW_KEYS:
            raise Malformed(f"{case}: its keys are not {sorted(ROW_KEYS)}")
        engine, code = row["engine_bytes"], row["code_bytes"]
        if (engine is None) != (code is None):
            raise Malformed(f"{case}: half filled; both figures come from one reading")
        if engine is not None and not (_count(engine) and _count(code) and engine <= code):
            raise Malformed(f"{case}: its figures are counts of bytes, the engine's within the "
                            "code")
    return table


def judge(table: dict,
          readings: Mapping[str, tuple[int, int] | None]) -> tuple[list[str], list[str]]:
    """The FAIL lines and the other lines of the readings (None: no library) against the table."""
    fails: list[str] = []
    notes: list[str] = []
    tol = float(table["tolerance"])
    for case, row in sorted(table["cases"].items()):
        got = readings.get(case)
        if got is None:
            notes.append(f"NOT-MEASURED {case}: no library built")
            continue
        engine, code = got
        pct = f"{100 * engine / code:.1f}%" if code else "n/a"
        if row["engine_bytes"] is None:
            notes.append(f"NOT-MEASURED {case}: no row yet; the reading is {engine} of {code} "
                         f"({pct})")
            continue
        held = row["engine_bytes"]
        if held == 0 and engine > 0:
            fails.append(f"FAIL {case}: locked at 0 and the library holds {engine} bytes of the "
                         "tokio engine")
        elif engine > held * (1 + tol):
            fails.append(f"FAIL {case}: {engine} bytes of the tokio engine, above its row {held} "
                         f"by more than {tol:.1%}")
        elif engine < held * (1 - tol):
            notes.append(f"PASS {case}: {engine} of {code} ({pct}), below its row {held}: write "
                         "the tighter row with --fill")
        else:
            notes.append(f"PASS {case}: {engine} of {code} ({pct})"
                         + (" (locked)" if held == 0 else ""))
    return fails, notes


def capic_cases() -> dict[str, object]:
    return {c.id: c for c in capability_cost_gate.CASES if c.id.startswith(CASE_PREFIX)}


def read_libraries(cases: Mapping[str, object]) -> dict[str, tuple[int, int] | None]:
    triple = capability_cost_gate.host_triple()
    out: dict[str, tuple[int, int] | None] = {}
    for case_id, case in cases.items():
        lib = capability_cost_gate.case_lib(case, triple)
        if not lib.is_file():
            out[case_id] = None
            continue
        listing = subprocess.run(["nm", "-S", "-C", "--defined-only", str(lib)],
                                 capture_output=True, text=True, check=True).stdout
        out[case_id] = share(listing)
    return out


# --- selftest -------------------------------------------------------------------------------------


def _listing(*rows: tuple[int, int, str, str]) -> str:
    return "".join(f"{a:016x} {s:016x} {t} {n}\n" for a, s, t, n in rows)


def selftest() -> int:
    failures: list[str] = []
    ran = 0

    def expect(label: str, ok: bool) -> None:
        nonlocal ran
        ran += 1
        if not ok:
            failures.append(label)

    listing = _listing(
        (0x1000, 0x100, "T", "wz_capi_core::drive::open_blocking"),
        (0x1100, 0x80, "t", "<wz_runtime_tokio::session::Session>::put"),
        (0x1180, 0x40, "t", "tokio::runtime::park::wake"),
        (0x11c0, 0x20, "t", "tokio_rustls::client::connect"),
        (0x11e0, 0x10, "t", "core::ptr::drop_in_place::<wz_capi_core::faces::SharedSession>"),
        (0x1200, 0x200, "T", "wz_session_core::session::Session::step"),
        (0x1400, 0x30, "t", "wz_capi_coop::drive::turn"),
        (0x1430, 0x08, "t", "my_tokio::not_the_engine"),
        (0x1000, 0x100, "T", "wz_capi_core::drive::alias_of_the_first"),
        (0x2000, 0x400, "D", "wz_capi_core::DATA"),
    )
    engine, code = share(listing)
    expect("the engine's bodies are counted by name, generic arguments included, and no other",
           engine == 0x100 + 0x80 + 0x40 + 0x20 + 0x10)
    expect("code bytes are every code body once per address, data left out",
           code == 0x100 + 0x80 + 0x40 + 0x20 + 0x10 + 0x200 + 0x30 + 0x08)

    cases = ["capic-a", "capic-b"]

    def table(a: object, b: object, tol: float = 0.02) -> dict:
        def row(v: object) -> dict:
            return {"engine_bytes": v, "code_bytes": None if v is None else 10_000}
        return {"about": "fixture", "schema": SCHEMA, "tolerance": tol,
                "cases": {"capic-a": row(a), "capic-b": row(b)}}

    def run(t: dict, readings: dict) -> tuple[list[str], list[str]]:
        return judge(parse_table(json.dumps(t), cases), readings)

    fails, notes = run(table(1000, 0), {"capic-a": (1010, 9000), "capic-b": (0, 9000)})
    expect("a case within its row and a locked case at 0 pass",
           fails == [] and any("PASS capic-b" in n and "(locked)" in n for n in notes))
    fails, _ = run(table(1000, 0), {"capic-a": (1030, 9000), "capic-b": (0, 9000)})
    expect("a case above its row by more than the tolerance fails",
           any(f.startswith("FAIL capic-a") for f in fails))
    fails, _ = run(table(1000, 0), {"capic-a": (1000, 9000), "capic-b": (1, 9000)})
    expect("a locked case with one byte of the engine fails",
           any(f.startswith("FAIL capic-b: locked") for f in fails))
    fails, notes = run(table(1000, 0), {"capic-a": (900, 9000), "capic-b": (0, 9000)})
    expect("a fall below the tolerance passes and asks for the tighter row",
           fails == [] and any("write the tighter row" in n for n in notes))
    fails, notes = run(table(None, 0), {"capic-a": (900, 9000), "capic-b": None})
    expect("an unfilled row and an unbuilt library are NOT-MEASURED, never a pass",
           fails == [] and sum(n.startswith("NOT-MEASURED") for n in notes) == 2)

    def refused(t: dict, of: list[str] = cases) -> bool:
        try:
            parse_table(json.dumps(t), of)
        except Malformed:
            return True
        return False

    expect("a table missing a case is refused", refused(table(1, 1), cases + ["capic-c"]))
    expect("a table with a case the size gate lacks is refused", refused(table(1, 1), ["capic-a"]))
    bad = table(1, 1)
    bad["cases"]["capic-a"]["code_bytes"] = None
    expect("a half-filled row is refused", refused(bad))
    bad = table(1, 1)
    bad["cases"]["capic-a"]["engine_bytes"] = 20_000
    expect("engine bytes above the code bytes are refused", refused(bad))
    expect("a tolerance of 1 or more is refused", refused(table(1, 1, tol=1.0)))
    bad = table(1, 1)
    bad["schema"] = "wz-tokio-share/0"
    expect("another schema is refused", refused(bad))
    expect("the size gate's capic cases are read as the population",
           capic_cases() != {} and all(k.startswith(CASE_PREFIX) for k in capic_cases()))

    if failures:
        for label in failures:
            print(f"tokio_share_gate selftest: FAIL {label}")
        return 1
    print(f"tokio_share_gate selftest: {ran} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--declared", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--fill", action="store_true")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    cases = capic_cases()
    try:
        table = parse_table((ROOT / TABLE).read_text(encoding="utf-8"), cases)
    except (Malformed, OSError) as err:
        print(f"tokio_share_gate: FAIL {err}")
        return 1
    if args.declared:
        print(f"tokio_share_gate: PASS the table holds the {len(cases)} {CASE_PREFIX}* cases")
        return 0
    readings = read_libraries(cases)
    if args.fill:
        rows = {case: ({"engine_bytes": got[0], "code_bytes": got[1]} if got is not None
                       else table["cases"][case]) for case, got in sorted(readings.items())}
        sys.stdout.write(json.dumps(rows, indent=2) + "\n")
        return 0
    fails, notes = judge(table, readings)
    for line in fails + notes:
        print(f"tokio_share_gate: {line}")
    if fails:
        print("tokio_share_gate: FAIL")
        return 1
    if any(n.startswith("NOT-MEASURED") for n in notes):
        print("tokio_share_gate: NOT-MEASURED")
        return NOT_MEASURED
    print("tokio_share_gate: PASS")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
