#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the instructions an operation of the pico C library executes never grow
unsaid: each is held to the least it was read at.

    opcount_ratchet.py --judge RUN...     judge what the runs read against the table
    opcount_ratchet.py --write RUN...     write what they read into the table
                       [--raise CELL --reason WHY --owner ID]
    opcount_ratchet.py --check            the table well formed, and no figure raised without its reason
    opcount_ratchet.py --selftest

A RUN is what one scripts/pico-compare.sh opcount left: a directory with its record.txt and per-op.tsv, or the
full log of the bx run that brought it back (`bx --command pico-opcount`, whose files stand in `<log>.artifacts`).
The count is callgrind's and not a time, so any machine reads it (docs/pico-perf-matrix.md section 3.1).

## The table

deploy/opcount_ratchet.json, schema wz-opcount-ratchet/1: one row a cell of CELLS, an operation and the process of
it that is counted (`<op>/op` the one that does it, `get/peer` the queryable that answers the get), each its run's line:
wz's instructions per operation as per-op.tsv writes them, the paced loop (`none`) in the line and not taken off,
since it has a cell of its own.

    {"ir": N, "commit": SHA, "date": DAY, "counts": "BASE COUNT", "instrument": ID,
     "raised": {"from": N, "reason": WHY, "owner": ID}}

`commit` is the one that was read, `counts` the two counts the line is the difference of, `instrument` names an entry of
the table's `instruments`, and `raised` stands only on a row that went up, until a reading lowers it. zenoh-pico's
figures are not here: what a landing costs wz is read against wz, and the gap to zenoh-pico is a goal
(deploy/perf_goals.json).

## The instrument

What a count depends on besides the tree (INSTRUMENT, SETTINGS, FILES): valgrind and the CPUID it gives the program,
the C library, the two compilers, the run's payload, seconds and link, the form the library is built in, and the
programs and the script that make the run, each by its content at the commit read. A figure is compared only with one
of the same instrument. Under another it says nothing of the tree, so the cell is not judged, and the answer says what
differs.

## The rules of --judge

    a cell above its row by more than 0.1% of the larger and 0.5 instructions
    (opcount_agree.py's tolerance, and its basis)                            ROSE          exit 1
    a cell of an operation the run names that it did not measure             NOT-MEASURED  exit 3
    a cell read with another instrument than its row's                       NOT-MEASURED  exit 3
    a cell the table has no row for                                          NOT-MEASURED  exit 3
    a cell below its row past the tolerance                                  LOWER, the row to write
    anything else                                                            SAME

A cell of an operation the run does not name is not its business: a lane runs some of them. NOT-MEASURED is never a
pass, and a ROSE beside one is still exit 1.

--write puts the LOWER cells and the ones with no row in the table and leaves the SAME ones, so a drift inside the
tolerance is held against the figure it began at. It raises a cell only where --raise names it, with the reason and
the recorded item that owes it: an open debt of the store's inventory or a step of deploy/size_register.toml, as a goal's
owner (perf_landings.py owners_of).

## The rules of --check

    a table that is not of the schema, or not as --write writes it           FAIL
    a `raised` with no reason, or whose owner is neither                     FAIL
    a figure above the one of the table this change began from, with no
    `raised` that says it rose from there                                    FAIL
    a row that table has and this one does not                               FAIL

The table a change began from is the one at its merge base with origin/main, and on main the one before the landing. Where
neither is in the clone the comparison is not made, which is said.

Exit status of --judge: 0, 1 and 3 as above, 2 a run or the table that does not read. The other modes: 0, or 1 with each
fault named, and 2.
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host-bench"))

import opcount_agree  # noqa: E402
from opcount_agree import Refused, Run  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
TABLE = "deploy/opcount_ratchet.json"
SCHEMA = "wz-opcount-ratchet/1"
#: The cells held, in the order the table writes them.
CELLS = ("put/op", "get/op", "get/peer", "declare-sub/op", "declare-pub/op", "declare-qbl/op", "declare-recv/op",
         "open/op", "none/op")
#: The record's keys that name the instrument, and those of its settings besides each operation's counts.
INSTRUMENT = ("valgrind", "valgrind_cpuid", "glibc", "cc", "rustc")
SETTINGS = ("transport", "separate_threads", "get_link")
#: The programs and the script of a run, read at the commit it was of.
FILES = ("scripts/host-bench/bench_api.h", "scripts/host-bench/bench_window.h", "scripts/host-bench/count_sub.c",
         "scripts/host-bench/get_relay.c", "scripts/host-bench/op_probe.c", "scripts/pico-compare.sh")
#: The form the library of a run was built in, as its record's build line ends (perf_matrix.py preset_arm_words).
FORM = re.compile(r"\(the size gate's ([^,)]+)[^)]*\)")
SAME, LOWER, ROSE, UNMEASURED = "SAME", "LOWER", "ROSE", "NOT-MEASURED"
EXIT_OK, EXIT_ROSE, EXIT_REFUSED, EXIT_UNMEASURED = 0, 1, 2, 3
ROW_KEYS = {"ir", "commit", "date", "counts", "instrument"}
RAISED_KEYS = {"from", "reason", "owner"}
ABOUT = ("The instructions per operation the pico C library executes, each held to the least it was read at "
         "(scripts/lib/opcount_ratchet.py, written by its --write and never by hand): a row is one operation and the "
         "process counted, wz's line of a scripts/pico-compare.sh opcount run, the commit that run was of and the "
         "instrument that read it. A reading above a row past 0.1% or 0.5 instructions is red; one below it becomes "
         "the row; a row goes up only with a reason and the recorded item that owes it.")


class Cell(NamedTuple):
    """What a run says of a cell: its figure, or none with why, the counts it is of and the instrument."""

    ir: float | None
    counts: str
    instrument: dict[str, str]
    commit: str
    why: str = ""


class Verdict(NamedTuple):
    state: str
    cell: str
    said: str


# -- a run ---------------------------------------------------------------------------------------------------


def instrument_of(run: Run, files: dict[str, str]) -> dict[str, str]:
    """The instrument of a run whose programs and script are `files` (path to content id). A run of a library that is
    not a release's form with nothing turned on over it is refused: its count is of another library."""
    record = run.record
    built = record.get("wz", "")
    form = FORM.search(built)
    if form is None or "capabilities turned on" in built:
        raise Refused(f"{run.where}: its library is not the release's ({built or 'no build named'!r})")
    missing = [key for key in (*INSTRUMENT, *SETTINGS) if not record.get(key)]
    if missing:
        raise Refused(f"{run.where}: its record names no {', '.join(missing)}")
    _, _, shape = record.get("ops", "").partition(" ")
    said = {key: record[key] for key in (*INSTRUMENT, *SETTINGS)}
    return {**said, "shape": shape, "form": form.group(1), **{Path(path).name: files[path] for path in sorted(files)}}


def cells_of(run: Run, instrument: dict[str, str]) -> dict[str, Cell]:
    """Each held cell of the operations a run names, the ones it did not measure among them."""
    commit = run.record.get("tree", "")
    if re.fullmatch(r"[0-9a-f]{40}", commit) is None:
        raise Refused(f"{run.where}: its record names no commit ({commit!r})")
    ops = run.record.get("ops", "").partition(" ")[0].split(",")
    out = {}
    for key in CELLS:
        op, _, role = key.partition("/")
        if op not in ops:
            continue
        ir = run.cells.get((op, role, "W", "per"))
        out[key] = Cell(ir, run.record.get(f"counts {op}", ""), instrument, commit,
                        "" if ir is not None else "the run did not measure it")
    if not out:
        raise Refused(f"{run.where}: it names no operation the table holds")
    return out


def together(runs: list[dict[str, Cell]]) -> dict[str, Cell]:
    """The cells of several runs; one read twice is refused, since nothing says which reading stands."""
    out: dict[str, Cell] = {}
    for run in runs:
        twice = sorted(set(out) & set(run))
        if twice:
            raise Refused(f"two runs read {', '.join(twice)}")
        out.update(run)
    return out


def digest(instrument: dict[str, str]) -> str:
    return hashlib.sha256(json.dumps(instrument, sort_keys=True).encode()).hexdigest()[:12]


# -- judging -------------------------------------------------------------------------------------------------


def unlike(row: dict, held: dict[str, str], cell: Cell) -> list[str]:
    """What differs between the instrument a row was read with and a cell's."""
    said = [f"{key} {held.get(key, 'none')!r} -> {cell.instrument.get(key, 'none')!r}"
            for key in sorted(set(held) | set(cell.instrument)) if held.get(key) != cell.instrument.get(key)]
    if row["counts"] != cell.counts:
        said.append(f"counts {row['counts']!r} -> {cell.counts!r}")
    return said


def judge(table: dict, cells: dict[str, Cell]) -> list[Verdict]:
    """Each cell of the runs against its row."""
    out = []
    for key, cell in cells.items():
        row = table["cells"].get(key)
        if cell.ir is None:
            out.append(Verdict(UNMEASURED, key, cell.why))
            continue
        if row is None:
            out.append(Verdict(UNMEASURED, key, f"{cell.ir:g}, and the table has no row for it"))
            continue
        other = unlike(row, table["instruments"][row["instrument"]], cell)
        if other:
            out.append(Verdict(UNMEASURED, key, "its row was read with another instrument: " + "; ".join(other)))
            continue
        said = f"{row['ir']:g} at {row['commit'][:10]} -> {cell.ir:g} at {cell.commit[:10]} ({cell.ir - row['ir']:+.1f})"
        if opcount_agree.within(row["ir"], cell.ir, opcount_agree.REL, opcount_agree.ABS):
            out.append(Verdict(SAME, key, said))
        else:
            out.append(Verdict(ROSE if cell.ir > row["ir"] else LOWER, key, said))
    return out


def exit_of(verdicts: list[Verdict]) -> int:
    states = {v.state for v in verdicts}
    return EXIT_ROSE if ROSE in states else EXIT_UNMEASURED if UNMEASURED in states else EXIT_OK


def written(table: dict, cells: dict[str, Cell], today: str, raised: dict[str, dict]) -> dict:
    """The table with what the runs read in it. `raised` gives the reason and the owner of each cell that may go up;
    a cell that rose without one, one read with another instrument or not measured, and a raise of a cell that did not
    rise are refused."""
    rows, instruments = dict(table["cells"]), dict(table["instruments"])
    states = {v.cell: v for v in judge(table, cells)}
    for key in raised:
        if key not in states or states[key].state != ROSE:
            raise Refused(f"{key} did not rise, so there is nothing to raise")
    for key, cell in cells.items():
        state, said = states[key].state, states[key].said
        if state == SAME:
            continue
        if state == UNMEASURED and (cell.ir is None or key in rows):
            raise Refused(f"{key}: {said}")
        if state == ROSE and key not in raised:
            raise Refused(f"{key} rose, {said}: say why and who owes it (--raise {key} --reason --owner), or repair it")
        row = {"ir": cell.ir, "commit": cell.commit, "date": today, "counts": cell.counts,
               "instrument": digest(cell.instrument)}
        if key in raised:
            row["raised"] = {"from": rows[key]["ir"], **raised[key]}
        rows[key] = row
        instruments[row["instrument"]] = cell.instrument
    used = {row["instrument"] for row in rows.values()}
    return {"cells": rows, "instruments": {k: v for k, v in instruments.items() if k in used}}


# -- the table -----------------------------------------------------------------------------------------------


def render(table: dict) -> str:
    cells = {key: table["cells"][key] for key in CELLS if key in table["cells"]}
    return json.dumps({"about": ABOUT, "schema": SCHEMA, "cells": cells,
                       "instruments": {k: dict(sorted(v.items())) for k, v in sorted(table["instruments"].items())}},
                      indent=2, ensure_ascii=False) + "\n"


def row_faults(key: str, row: object, instruments: dict) -> list[str]:
    if key not in CELLS:
        return [f"{key} is no cell held here"]
    if not isinstance(row, dict) or set(row) - {"raised"} != ROW_KEYS:
        return [f"{key}: a row has {', '.join(sorted(ROW_KEYS))} and at most raised"]
    out = []
    if not isinstance(row["ir"], (int, float)) or isinstance(row["ir"], bool) or row["ir"] <= 0:
        out.append(f"{key}: its figure {row['ir']!r} is no count above 0")
    if re.fullmatch(r"[0-9a-f]{40}", str(row["commit"])) is None:
        out.append(f"{key}: its commit {row['commit']!r} is no commit id")
    if re.fullmatch(r"\d{4}-\d{2}-\d{2}", str(row["date"])) is None:
        out.append(f"{key}: its date {row['date']!r} is no day")
    if re.fullmatch(r"\d+ \d+", str(row["counts"])) is None:
        out.append(f"{key}: its counts {row['counts']!r} are not two counts")
    if row["instrument"] not in instruments:
        out.append(f"{key}: its instrument {row['instrument']!r} is not in the table")
    raised = row.get("raised")
    if raised is not None:
        if not isinstance(raised, dict) or set(raised) != RAISED_KEYS or not str(raised.get("reason", "")).strip():
            out.append(f"{key}: a raise says what it rose from, a reason and an owner")
        elif not isinstance(raised["from"], (int, float)) or not raised["from"] < row["ir"]:
            out.append(f"{key}: it was raised from {raised['from']!r}, which is not below {row['ir']:g}")
    return out


def parse(text: str) -> tuple[dict | None, list[str]]:
    """The table, and what is wrong with it."""
    try:
        doc = json.loads(text)
    except ValueError as why:
        return None, [f"not JSON: {why}"]
    if not isinstance(doc, dict) or doc.get("schema") != SCHEMA or set(doc) != {"about", "schema", "cells",
                                                                               "instruments"} \
            or not isinstance(doc["cells"], dict) or not isinstance(doc["instruments"], dict):
        return None, [f"not a table of schema {SCHEMA}: an about, the schema, cells and instruments"]
    found = [fault for key, row in doc["cells"].items() for fault in row_faults(key, row, doc["instruments"])]
    for name, instrument in doc["instruments"].items():
        if not isinstance(instrument, dict) or digest(instrument) != name:
            found.append(f"the instrument {name} is not named by its content")
    if not found and set(doc["instruments"]) != {row["instrument"] for row in doc["cells"].values()}:
        found.append("an instrument no row names")
    if not found and render(doc) != text:
        found.append("not written as --write writes it")
    return (None if found else {"cells": doc["cells"], "instruments": doc["instruments"]}), found


def raise_faults(table: dict, before: dict | None, owners: set[str]) -> list[str]:
    """The raises that are not accounted for: an owner that is no recorded item, and a figure above, or a row gone
    from, the table `before` this change."""
    out = []
    for key, row in table["cells"].items():
        owner = row.get("raised", {}).get("owner")
        if owner is not None and owner not in owners:
            out.append(f"{key}: its owner {owner!r} is no open debt of the store and no step of the size register")
    if before is None:
        return out
    for key, was in before["cells"].items():
        row = table["cells"].get(key)
        if row is None:
            out.append(f"{key}: its row is gone")
        elif row["ir"] > was["ir"] and row.get("raised", {}).get("from") != was["ir"]:
            out.append(f"{key}: it went up from {was['ir']:g} to {row['ir']:g} and does not say why "
                       f"(--write --raise {key} --reason --owner)")
    return out


# -- the facts -----------------------------------------------------------------------------------------------


def git(*words: str) -> str | None:
    done = subprocess.run(["git", "-C", str(ROOT), *words], capture_output=True, text=True, check=False)
    return done.stdout if done.returncode == 0 else None


def files_at(commit: str) -> dict[str, str]:
    """The content ids of FILES at a commit."""
    out = {}
    for path in FILES:
        blob = git("rev-parse", "--verify", "--quiet", f"{commit}:{path}")
        if blob is None:
            raise Refused(f"{commit[:12]} is not in this clone, or has no {path}")
        out[path] = blob.strip()[:16]
    return out


def run_directory(said: Path) -> Path:
    """The directory of a run: the one given, or the one bx brought back beside the log given."""
    if said.is_dir() and (said / "record.txt").is_file():
        return said
    brought = said if said.is_dir() else Path(f"{said}.artifacts")
    found = sorted(path.parent for path in brought.rglob("record.txt") if path.parent.parent.name == "opcount-last")
    if len(found) != 1:
        raise Refused(f"{said}: {len(found)} opcount run(s) under {brought}")
    return found[0]


def read(runs: list[Path]) -> dict[str, Cell]:
    out = []
    for said in runs:
        run = opcount_agree.read_run(run_directory(said))
        out.append(cells_of(run, instrument_of(run, files_at(run.record.get("tree", "")))))
    return together(out)


def table_before() -> tuple[dict | None, str]:
    """The table this change began from, and where that is; none where the clone does not hold it."""
    head, base = git("rev-parse", "HEAD"), git("merge-base", "HEAD", "origin/main")
    if base is None or base == head:
        base = git("rev-parse", "--verify", "--quiet", "HEAD^1")
    if base is None:
        return None, "the commit before this change is not in this clone: what went up is not judged"
    text = git("show", f"{base.strip()}:{TABLE}")
    if text is None:
        return None, f"{base[:10]} holds no {TABLE}: nothing went up"
    table, found = parse(text)
    return table, (f"{base[:10]}'s table does not read ({found[0]}): what went up is not judged" if found
                   else f"against {base[:10]}")


def committed() -> dict:
    table, found = parse((ROOT / TABLE).read_text(encoding="utf-8"))
    if table is None:
        raise Refused(f"{TABLE}: {found[0]}")
    return table


def recorded_owners() -> set[str]:
    import perf_landings

    return perf_landings.owners_of(ROOT)


# -- modes ---------------------------------------------------------------------------------------------------


def cmd_judge(runs: list[Path]) -> int:
    verdicts = judge(committed(), read(runs))
    for v in verdicts:
        print(f"opcount-ratchet: {v.state:<12} {v.cell:<15} {v.said}")
    status = exit_of(verdicts)
    if any(v.state == LOWER for v in verdicts):
        print(f"opcount-ratchet: lower than its row: --write puts it in {TABLE}")
    print(f"opcount-ratchet: {({EXIT_OK: 'held', EXIT_ROSE: 'RED', EXIT_UNMEASURED: UNMEASURED})[status]}")
    return status


def cmd_write(runs: list[Path], raised: dict[str, dict]) -> int:
    table, cells = committed(), read(runs)
    strangers = sorted({said["owner"] for said in raised.values()} - recorded_owners()) if raised else []
    if strangers:
        raise Refused(f"{', '.join(strangers)} is no open debt of the store and no step of the size register")
    now = written(table, cells, dt.date.today().isoformat(), raised)
    for key in CELLS:
        was, row = table["cells"].get(key), now["cells"].get(key)
        if row != was:
            print(f"opcount-ratchet: {key} {was['ir'] if was else 'no row'} -> {row['ir']:g} at {row['commit'][:10]}")
    (ROOT / TABLE).write_text(render(now), encoding="utf-8")
    return EXIT_OK


def cmd_check() -> int:
    table, found = parse((ROOT / TABLE).read_text(encoding="utf-8"))
    said = ""
    if table is not None:
        before, said = table_before()
        found = raise_faults(table, before, recorded_owners())
    for line in found:
        print(f"opcount-ratchet check: FAIL {line}", file=sys.stderr)
    held = 0 if table is None else len(table["cells"])
    print(f"opcount-ratchet check: {'FAIL' if found else 'OK'} ({held} of {len(CELLS)} cells held; {said or 'no table'})")
    return 1 if found else 0


# -- selftest ------------------------------------------------------------------------------------------------


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, got: object, want: object) -> None:
        nonlocal ok, bad
        if got == want:
            ok += 1
        else:
            bad += 1
            print(f"  opcount-ratchet selftest FAIL: {name}: {got!r}, not {want!r}", file=sys.stderr)

    def refused(name: str, call, why: str) -> None:
        nonlocal ok, bad
        try:
            call()
        except Refused as said:
            if why in str(said):
                ok += 1
                return
            bad += 1
            print(f"  opcount-ratchet selftest FAIL: {name}: refused for {said}", file=sys.stderr)
            return
        bad += 1
        print(f"  opcount-ratchet selftest FAIL: {name}: not refused", file=sys.stderr)

    blobs = {path: "0" * 16 for path in FILES}
    built = "wz_build=pico --features x; stdlib nostd (the size gate's pico-default) wz_build_env=A=1 "

    def run(commit: str = "a" * 40, ops: str = "put,get,none", wz: str = built, get: str = "15164.0",
            peer: str = "28819.8", **record: str) -> Run:
        said = {"tree": commit, "valgrind": "valgrind-3.22.0", "valgrind_cpuid": "avx2", "glibc": "glibc 2.39",
                "cc": "cc 13", "rustc": "rustc 1", "transport": "tcp", "separate_threads": "0", "get_link": "relay",
                "ops": f"{ops} size=8 seconds=20 guard_ms=1000", "wz": wz,
                **{f"counts {op}": "200 1200" if op == "get" else "2000 12000" for op in ops.split(",")}, **record}
        lines = {"put": "put\tP\top\t2378.0\t-\nput\tW\top\t2944.9\t-\n", "none": "none\tW\top\t165.0\t-\n",
                 "get": f"get\tW\top\t{get}\t-\nget\tW\tpeer\t{peer}\t28721.1\n"}
        return Run("a run", said, opcount_agree.read_cells("".join(lines[op] for op in ops.split(",")), "a run"))

    def cells(**said: str) -> dict[str, Cell]:
        got = run(**said)
        return cells_of(got, instrument_of(got, blobs))

    empty = {"cells": {}, "instruments": {}}
    read_cells = cells()
    expect("the cells are wz's lines of the operations the run names",
           {key: cell.ir for key, cell in read_cells.items()},
           {"put/op": 2944.9, "get/op": 15164.0, "get/peer": 28819.8, "none/op": 165.0})
    expect("a cell of an empty table is not judged", exit_of(judge(empty, read_cells)), EXIT_UNMEASURED)
    table = written(empty, read_cells, "2026-12-13", {})
    expect("the first reading fills the table", sorted(table["cells"]), ["get/op", "get/peer", "none/op", "put/op"])
    expect("and one instrument reads it", len(table["instruments"]), 1)
    expect("the table reads back as it was written", parse(render(table)), (table, []))
    expect("a run against its own table holds", {v.state for v in judge(table, read_cells)}, {SAME})
    expect("and exits 0", exit_of(judge(table, read_cells)), EXIT_OK)

    # The tolerance, above it and below it: 15164 moves by more than 15.164.
    for get, state, status in (("15179.0", SAME, EXIT_OK), ("15180.0", ROSE, EXIT_ROSE), ("15148.0", LOWER, EXIT_OK),
                               ("15149.0", SAME, EXIT_OK)):
        judged = judge(table, cells(commit="b" * 40, get=get))
        expect(f"the get at {get}", ({v.cell: v.state for v in judged}["get/op"], exit_of(judged)), (state, status))
    expect("the queryable is a cell of its own",
           {v.cell for v in judge(table, cells(peer="28900.0")) if v.state == ROSE}, {"get/peer"})

    # What --write does with each.
    lower = written(table, cells(commit="b" * 40, get="14584.0", peer="28820.0"), "2026-12-14", {})
    expect("a lower reading becomes the row", (lower["cells"]["get/op"]["ir"], lower["cells"]["get/op"]["commit"]),
           (14584.0, "b" * 40))
    expect("and a reading within the tolerance leaves its row", lower["cells"]["get/peer"], table["cells"]["get/peer"])
    higher = cells(commit="c" * 40, get="15500.0")
    refused("a higher reading is not written", lambda: written(table, higher, "2026-12-14", {}), "get/op rose")
    why = {"get/op": {"reason": "the answer is checked", "owner": "debt-a"}}
    up = written(table, higher, "2026-12-14", why)
    expect("unless its reason and its owner are given", up["cells"]["get/op"]["raised"],
           {"from": 15164.0, "reason": "the answer is checked", "owner": "debt-a"})
    refused("a cell that did not rise is not raised", lambda: written(table, read_cells, "2026-12-14", why),
            "did not rise")
    back = written(up, cells(commit="d" * 40), "2026-12-15", {})
    expect("a reading that lowers the row takes the raise off it", "raised" in back["cells"]["get/op"], False)

    # Another instrument says nothing of the tree.
    for name, other in (("valgrind", cells(valgrind="valgrind-3.24.0")), ("the counts", cells(**{"counts get": "9 99"})),
                        ("the compiler", cells(get="15500.0", cc="cc 14"))):
        judged = judge(table, other)
        expect(f"{name}: the get is not judged", {v.cell: v.state for v in judged}["get/op"], UNMEASURED)
        expect(f"{name}: and that is no pass", exit_of(judged), EXIT_UNMEASURED)
        refused(f"{name}: nor written", lambda other=other: written(table, other, "2026-12-14", {}),
                "another instrument")
    moved = run()
    script = dict(blobs, **{FILES[-1]: "1" * 16})
    expect("nor is it when the script that counts has changed",
           {v.state for v in judge(table, cells_of(moved, instrument_of(moved, script)))}, {UNMEASURED})

    # What a run must be.
    refused("a run of a library with capabilities turned on",
            lambda: cells(wz=built.replace(") ", "), capabilities turned on over the preset: shm ")), "the release's")
    refused("a run that names no build", lambda: cells(wz="coop"), "the release's")
    refused("a run whose record names no valgrind", lambda: cells(valgrind=""), "no valgrind")
    refused("a run of no commit", lambda: cells(commit="HEAD"), "names no commit")
    refused("a cell read twice", lambda: together([read_cells, cells(ops="get")]), "two runs read get/op, get/peer")
    expect("two runs of other operations are one reading",
           sorted(together([cells(ops="get"), cells(ops="put,none")])), sorted(read_cells))
    lost = run()
    del lost.cells[("get", "peer", "W", "per")]
    judged = judge(table, cells_of(lost, instrument_of(lost, blobs)))
    expect("a cell of an operation named and not measured",
           [(v.cell, v.state) for v in judged if v.state != SAME], [("get/peer", UNMEASURED)])
    expect("a run that rose and left a cell out is red", exit_of([*judged, Verdict(ROSE, "put/op", "")]), EXIT_ROSE)

    # --check.
    expect("a table that says why it rose", raise_faults(up, table, {"debt-a"}), [])
    expect("an owner nobody recorded", len(raise_faults(up, table, {"debt-b"})), 1)
    silent = json.loads(json.dumps(up))
    del silent["cells"]["get/op"]["raised"]
    expect("a figure that went up and does not say so",
           [said.split(":")[0] for said in raise_faults(silent, table, set())], ["get/op"])
    later = json.loads(json.dumps(up))
    later["cells"]["get/op"]["ir"] = 15600.0
    expect("nor from where it was", len(raise_faults(later, up, {"debt-a"})), 1)
    expect("a row gone", len(raise_faults({"cells": {}}, table, set())), 4)
    expect("a raise that stands from before", raise_faults(up, up, {"debt-a"}), [])
    expect("no table before", raise_faults(silent, None, set()), [])
    for name, change in (("a stray cell", {"cells": {"sing/op": table["cells"]["put/op"]}}),
                         ("an instrument no row names", {"cells": {}}),
                         ("a row with no commit", {"cells": {"put/op": {**table["cells"]["put/op"], "commit": "main"}}}),
                         ("a raise with no reason", {"cells": {"put/op": {**table["cells"]["put/op"], "raised": {
                             "from": 1.0, "reason": " ", "owner": "debt-a"}}}})):
        expect(f"{name} is a fault", parse(render_raw({**table, **change}))[0], None)
    expect("a table written by hand is a fault", parse(render(table).replace("\n  ", "\n "))[0], None)
    print(f"opcount-ratchet selftest: {ok} passed, {bad} failed")
    return 1 if bad else 0


def render_raw(table: dict) -> str:
    """A table as --write would lay it out, whatever its cells are."""
    return json.dumps({"about": ABOUT, "schema": SCHEMA, **table}, indent=2, ensure_ascii=False) + "\n"


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--judge", nargs="+", type=Path, metavar="RUN")
    mode.add_argument("--write", nargs="+", type=Path, metavar="RUN")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    parser.add_argument("--raise", dest="raised", action="append", default=[], choices=CELLS, metavar="CELL")
    parser.add_argument("--reason", default="")
    parser.add_argument("--owner", default="")
    args = parser.parse_args(argv)
    if args.raised and (not args.write or not args.reason.strip() or not args.owner.strip()):
        parser.error("--raise goes with --write, --reason and --owner")
    if args.selftest:
        return selftest()
    if args.check:
        return cmd_check()
    try:
        if args.judge:
            return cmd_judge(args.judge)
        return cmd_write(args.write, {key: {"reason": args.reason, "owner": args.owner} for key in args.raised})
    except (Refused, OSError) as why:
        print(f"opcount-ratchet: refused: {why}", file=sys.stderr)
        return EXIT_REFUSED


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
