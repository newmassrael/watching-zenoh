#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the instructions an operation of the pico C library executes never grow
unsaid: each is held to the least it was read at.

    opcount_ratchet.py --judge RUN...     judge what the runs read against the table
                       [--receipt FILE]   and leave the readings below their rows in FILE, the receipt a landing files
    opcount_ratchet.py --write RUN...     write into the table the cells it has no row for, and the raised ones
                       [--raise CELL --reason WHY --owner ID]
    opcount_ratchet.py --lane LANE        the pairs that judge a lane: a commit and the operations, a line each
    opcount_ratchet.py --check            the table well formed, and no figure raised without its reason
    opcount_ratchet.py --selftest

A RUN is what one scripts/pico-compare.sh opcount or opcount-pair left: a directory with its record.txt,
per-op.tsv and waits.tsv (`bx --command pico-opcount` puts it at target/pico-compare/opcount-last/<host>/ of the tree it was called
from), or the full log of a bx run whose files stand in `<log>.artifacts`.
The count is callgrind's and not a time, so any machine reads it (docs/pico-perf-matrix.md section 3.1).

## The table

deploy/opcount_ratchet.json, schema wz-opcount-ratchet/1: one row a cell of CELLS, an operation and the process of
it that is counted (`<op>/op` the one that does it, `get/peer` the queryable that answers the get): wz's instructions
per operation outside the waits of its read task, as waits.tsv writes them (opcount_waits.py), the paced loop (`none`)
in the figure and not taken off, since it has a cell of its own.

How often a session waited is the life of its process and the host's scheduling: one library, run twice, waited 26 times
more in one run than in the other, which was two thirds of the tolerance of the get. So no wait is in a figure, and
what was taken out is kept beside it: `none/wait` is a cell like the others, the instructions of one wait of an idle
session, and `waits` says how many an operation made, which nothing is judged by.

    {"ir": N, "waits": N, "commit": SHA, "date": DAY, "counts": "BASE COUNT", "instrument": ID,
     "raised": {"from": N, "reason": WHY, "owner": ID}, "reread": {"ir": N, "was": N, "commit": SHA}}

`commit` is the one that was read, `counts` the two counts the line is the difference of, `instrument` names an entry of
the table's `instruments`, and `raised` stands only on a row that went up. `reread` stands on
a row written by another instrument than the one before it: that row's figure and commit, and what the new instrument
read at that commit. zenoh-pico's
figures are not here: what a landing costs wz is read against wz, and the gap to zenoh-pico is a goal
(deploy/perf_goals.json).

## The rows that went down

A person writes a first row and a row that goes up. A row goes down with no person: a lane that reads a cell below its
row leaves a receipt, the next landing carries it and its filing writes deploy/opcount-ratchet/lowered.json
(opcount_lowered.py), which nothing else writes. Left to a person, a saving nobody wrote down could be given back and no
lane would say so.

A receipt and that file have one form, schema wz-opcount-lowered/1: rows as above with no `raised` and with
`"of": {"ir": N, "commit": SHA}`, in a receipt the row the cell was read below, in the file the row of the table it
stands in place of. A lowered row stands only while the table holds the row it names, so a raise, which is a new row of
the table, ends it, and a receipt counts only against the row it names, so one from before a raise does not undo it.
Everywhere here "its row" is the lowered one where one stands. The lowest of several receipts of a cell is filed, not
the last: a figure that went down and part of the way up again is red against it.

## The instrument

What a count depends on besides the tree (INSTRUMENT, SETTINGS, FILES): valgrind and the CPUID it gives the program,
the C library, the two compilers, the run's payload, seconds and link, the form the library is built in, and the
programs and the script that make the run, each by its content at the commit read. A figure is compared only with one
of the same instrument: under another it says nothing of the tree.

So the lanes compare no figure of the table. Each reads a pair (`pico-compare.sh opcount-pair <commit>`): the library
of the commit a row is of, built now, and this tree's, in one run, by whatever instrument the machine has. A cell of a
pair is judged against what the run read of its row's commit, and a pair beside another commit judges nothing of it. A
run of this tree alone (`opcount`) is judged against the row's own figure where one instrument read both, and where not
it is not judged and the answer says what differs.

## The rules of --judge

    a cell above its row by more than 0.1% of the larger and 0.5 instructions
    (opcount_agree.py's tolerance, and its basis)                            ROSE          exit 1
    a cell of an operation the run names that it did not measure             NOT-MEASURED  exit 3
    a cell read alone, with another instrument than its row's                NOT-MEASURED  exit 3
    a cell read beside another commit than its row's                         NOT-MEASURED  exit 3
    a cell the table has no row for                                          NOT-MEASURED  exit 3
    a cell below its row past the tolerance                                  LOWER, a row of --receipt
    anything else                                                            SAME

A cell of an operation the run does not name is not its business: a lane runs some of them. NOT-MEASURED is never a
pass, and a ROSE beside one is still exit 1.

A SAME cell leaves its row, so a drift inside the tolerance is held against the figure it began at. --write puts the
cells with no row in the table and raises a cell only where --raise names it, with the reason and the recorded item that owes it: an open debt of the store's inventory or a step of deploy/size-steps/register, as a goal's
owner (perf_landings.py owners_of).

## The rules of --check

    a table that is not of the schema, or not as --write writes it           FAIL
    a lowered file that is not, or not as the filing writes it               FAIL
    a `raised` with no reason, or whose owner is neither                     FAIL
    a figure above the one of the table this change began from, with no
    `raised` that says it rose from there                                    FAIL
    a figure of another instrument than that one, with no `reread` of it     FAIL
    a row that table has and this one does not                               FAIL

The table a change began from is the one of the last landing before the commit judged, told off that commit's own history
and off no ref of the clone, which is as old as its last fetch. Where the clone holds none the comparison is not made,
which is said.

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
#: The rows that went down, written by the landing's filing alone, and the form they share with a lane's receipt.
LOWERED = "deploy/opcount-ratchet/lowered.json"
LOWERED_SCHEMA = "wz-opcount-lowered/1"
#: The cells held, in the order the table writes them.
CELLS = ("put/op", "get/op", "get/peer", "declare-sub/op", "declare-pub/op", "declare-qbl/op", "declare-recv/op",
         "open/op", "none/op", "none/wait")
#: The record's keys that name the instrument, and those of its settings besides each operation's counts.
INSTRUMENT = ("valgrind", "valgrind_cpuid", "glibc", "cc", "rustc")
SETTINGS = ("transport", "separate_threads", "get_link")
#: The programs and the script of a run, read at the commit it was of.
FILES = ("scripts/host-bench/bench_api.h", "scripts/host-bench/bench_window.h", "scripts/host-bench/count_sub.c",
         "scripts/host-bench/get_relay.c", "scripts/host-bench/op_probe.c", "scripts/lib/opcount_waits.py",
         "scripts/pico-compare.sh")
#: The form the library of a run was built in, as its record's build line ends (perf_matrix.py preset_arm_words).
FORM = re.compile(r"\(the size gate's ([^,)]+)[^)]*\)")
SAME, LOWER, ROSE, UNMEASURED = "SAME", "LOWER", "ROSE", "NOT-MEASURED"
EXIT_OK, EXIT_ROSE, EXIT_REFUSED, EXIT_UNMEASURED = 0, 1, 2, 3
ROW_KEYS = {"ir", "waits", "commit", "date", "counts", "instrument"}
RAISED_KEYS = {"from", "reason", "owner"}
REREAD_KEYS = {"ir", "was", "commit"}
PLACE_KEYS = {"ir", "commit"}
#: The three lanes the cells are judged in after a landing (scripts/opcount-ratchet.sh), each with its operations.
LANES = {"get": ("get",), "send": ("put", "none"),
         "declare": ("declare-sub", "declare-pub", "declare-qbl", "declare-recv", "open")}
ABOUT = ("The instructions per operation the pico C library executes, each held to the least it was read at "
         "(scripts/lib/opcount_ratchet.py, written by its --write and never by hand): a row is one operation and the "
         "process counted, wz's instructions outside its waits in a scripts/pico-compare.sh opcount run, the commit "
         "that run was of and the instrument that read it; none/wait is what one wait costs. A reading above a row past 0.1% or 0.5 instructions is red; one below it becomes "
         "the row in deploy/opcount-ratchet/lowered.json, at the next landing; a row goes up only with a reason and the "
         "recorded item that owes it.")
ABOUT_LOWERED = ("Readings below their rows of deploy/opcount_ratchet.json (scripts/lib/opcount_ratchet.py, \"The rows that "
                 "went down\"), written by a lane as a receipt and by the landing's filing into "
                 "deploy/opcount-ratchet/lowered.json, never by hand.")
EMPTY: dict[str, dict] = {"cells": {}, "instruments": {}}


class Cell(NamedTuple):
    """What a run says of a cell: its figure, or none with why, the counts it is of and the instrument; of a pair, the
    commit it was read beside and that commit's figure; and the waits an operation made."""

    ir: float | None
    counts: str
    instrument: dict[str, str]
    commit: str
    why: str = ""
    base: str = ""
    base_ir: float | None = None
    waits: float = 0.0


class Verdict(NamedTuple):
    state: str
    cell: str
    said: str


# -- a run ---------------------------------------------------------------------------------------------------


def instrument_of(run: Run, files: dict[str, str]) -> dict[str, str]:
    """The instrument of a run whose programs and script are `files` (path to content id). A run of a library that is
    not a release's form with nothing turned on over it is refused: its count is of another library."""
    record = run.record
    forms = {}
    for arm in ("wz", "wz_base") if record.get("base") else ("wz",):
        built = record.get(arm, "")
        found = FORM.search(built)
        if found is None or "capabilities turned on" in built:
            raise Refused(f"{run.where}: its library is not the release's ({built or 'no build named'!r})")
        forms[arm] = found.group(1)
    if len(set(forms.values())) != 1:
        raise Refused(f"{run.where}: its two libraries are of two forms ({', '.join(forms.values())})")
    missing = [key for key in (*INSTRUMENT, *SETTINGS) if not record.get(key)]
    if missing:
        raise Refused(f"{run.where}: its record names no {', '.join(missing)}")
    _, _, shape = record.get("ops", "").partition(" ")
    said = {key: record[key] for key in (*INSTRUMENT, *SETTINGS)}
    return {**said, "shape": shape, "form": forms["wz"], **{Path(path).name: files[path] for path in sorted(files)}}


def cells_of(run: Run, instrument: dict[str, str]) -> dict[str, Cell]:
    """Each held cell of the operations a run names, the ones it did not measure among them."""
    commit, base = run.record.get("tree", ""), run.record.get("base", "")
    for name in (commit, base) if "base" in run.record else (commit,):
        if re.fullmatch(r"[0-9a-f]{40}", name) is None:
            raise Refused(f"{run.where}: its record names no commit ({name!r})")
    ops = run.record.get("ops", "").partition(" ")[0].split(",")
    out = {}
    for key in CELLS:
        op, _, role = key.partition("/")
        if op not in ops:
            continue
        own, beside = (run.waits.get((op, "op" if role == "wait" else role, arm)) for arm in ("W", "B"))
        ir, base_ir = (said and (said.each if role == "wait" else said.held) for said in (own, beside))
        why = "" if ir is not None else "the run did not measure it"
        if base and base_ir is None:
            ir, why = None, f"the run did not measure {base[:10]} beside it"
        out[key] = Cell(ir, run.record.get(f"counts {op}", ""), instrument, commit, why, base, base_ir,
                        own.waits if own is not None else 0.0)
    if not out:
        raise Refused(f"{run.where}: it names no operation the table holds")
    return out


def together(runs: list[dict[str, Cell]], rows: dict[str, dict]) -> dict[str, Cell]:
    """The cells of several runs. The reading of a pair is one of the cells whose row its commit is, and of the others
    nothing (an operation of two cells runs in the pair of each); a cell with two readings is refused, since nothing
    says which stands, and one with none but of other pairs is not measured."""
    out: dict[str, Cell] = {}
    aside: dict[str, Cell] = {}
    twice = []
    for run in runs:
        for key, cell in run.items():
            if cell.base and key in rows and rows[key]["commit"] != cell.base:
                aside[key] = cell._replace(ir=None, why=f"it was read beside {cell.base[:10]}, and its row is of "
                                                        f"{rows[key]['commit'][:10]}")
            elif key in out:
                twice.append(key)
            else:
                out[key] = cell
    if twice:
        raise Refused(f"two runs read {', '.join(sorted(twice))}")
    return {key: out.get(key) or aside[key] for key in CELLS if key in out or key in aside}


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
    """Each cell of the runs against its row: of a pair, against what the run read of the row's commit; else against
    the row's own figure, where one instrument read both."""
    out = []
    for key, cell in cells.items():
        row = table["cells"].get(key)
        if cell.ir is None:
            out.append(Verdict(UNMEASURED, key, cell.why))
            continue
        if row is None:
            out.append(Verdict(UNMEASURED, key, f"{cell.ir:g}, and the table has no row for it"))
            continue
        held, how = row["ir"], ""
        if cell.base_ir is not None:
            held, how = cell.base_ir, f", both read in one run; the row is {row['ir']:g}"
        else:
            other = unlike(row, table["instruments"][row["instrument"]], cell)
            if other:
                out.append(Verdict(UNMEASURED, key, "its row was read with another instrument: " + "; ".join(other)))
                continue
        said = f"{held:g} at {row['commit'][:10]} -> {cell.ir:g} at {cell.commit[:10]} ({cell.ir - held:+.1f}){how}; "
        said += f"{cell.waits:g} waits an operation, where the row's had {row['waits']:g}"
        if within(held, cell.ir):
            out.append(Verdict(SAME, key, said))
        else:
            out.append(Verdict(ROSE if cell.ir > held else LOWER, key, said))
    return out


def within(held: float, read: float) -> bool:
    return opcount_agree.within(held, read, opcount_agree.REL, opcount_agree.ABS)


def lane_runs(table: dict, lane: str) -> list[tuple[str, list[str]]]:
    """The pairs that judge a lane: each commit its cells' rows are of, and the operations to read beside it."""
    cells = [key for key in CELLS if key.partition("/")[0] in LANES[lane]]
    rowless = [key for key in cells if key not in table["cells"]]
    if rowless:
        raise Refused(f"{TABLE} has no row for {', '.join(rowless)}, so there is nothing to read beside: --write "
                      "puts a run of scripts/pico-compare.sh opcount in it")
    pairs: dict[str, list[str]] = {}
    for key in cells:
        ops = pairs.setdefault(table["cells"][key]["commit"], [])
        op = key.partition("/")[0]
        if op not in ops:
            ops.append(op)
    return list(pairs.items())


def exit_of(verdicts: list[Verdict]) -> int:
    states = {v.state for v in verdicts}
    return EXIT_ROSE if ROSE in states else EXIT_UNMEASURED if UNMEASURED in states else EXIT_OK


def place(row: dict) -> dict:
    """How a row is named by one that stands below it or in its place."""
    return {"ir": row["ir"], "commit": row["commit"]}


def new_row(cell: Cell, was: dict | None, today: str) -> dict:
    """The row a reading makes over the one before it."""
    row = {"ir": cell.ir, "waits": cell.waits, "commit": cell.commit, "date": today, "counts": cell.counts,
           "instrument": digest(cell.instrument)}
    if was is not None and row["instrument"] != was["instrument"]:
        # Only a pair is judged across instruments, so the run read the row's commit too.
        row["reread"] = {"ir": cell.base_ir, "was": was["ir"], "commit": was["commit"]}
    return row


def before(row: dict, was: dict) -> float:
    """What a row's own instrument read of the row before it."""
    return row["reread"]["ir"] if "reread" in row else was["ir"]


def made(rows: dict[str, dict], instruments: dict[str, dict]) -> dict:
    used = {row["instrument"] for row in rows.values()}
    return {"cells": rows, "instruments": {k: v for k, v in instruments.items() if k in used}}


def written(own: dict, held: dict, cells: dict[str, Cell], today: str, raised: dict[str, dict]) -> dict:
    """The table `own` with the cells `held` (it, under the rows that went down) has no row for, and with the raised
    ones. `raised` gives the reason and the owner of each cell that may go up; a cell that rose without one, one read
    with another instrument or not measured, and a raise of a cell that did not rise are refused."""
    rows, instruments = dict(own["cells"]), dict(own["instruments"])
    states = {v.cell: v for v in judge(held, cells)}
    for key in raised:
        if key not in states or states[key].state != ROSE:
            raise Refused(f"{key} did not rise, so there is nothing to raise")
    for key, cell in cells.items():
        state, said, was = states[key].state, states[key].said, held["cells"].get(key)
        if state in (SAME, LOWER):
            continue
        if state == UNMEASURED and (cell.ir is None or was is not None):
            raise Refused(f"{key}: {said}")
        if state == ROSE and key not in raised:
            raise Refused(f"{key} rose, {said}: say why and who owes it (--raise {key} --reason --owner), or repair it")
        rows[key] = new_row(cell, was, today)
        if was is not None:
            rows[key]["raised"] = {"from": before(rows[key], was), **raised[key]}
        instruments[rows[key]["instrument"]] = cell.instrument
    return made(rows, instruments)


# -- the rows that went down ---------------------------------------------------------------------------------


def receipt(held: dict, cells: dict[str, Cell], today: str) -> dict:
    """The readings below their rows, each naming the row."""
    rows, instruments = {}, {}
    for key in [v.cell for v in judge(held, cells) if v.state == LOWER]:
        rows[key] = {**new_row(cells[key], held["cells"][key], today), "of": place(held["cells"][key])}
        instruments[rows[key]["instrument"]] = cells[key].instrument
    return made(rows, instruments)


def in_place(own: dict, lowered: dict) -> dict[str, dict]:
    """The lowered rows whose row of the table is still the one they name."""
    return {key: row for key, row in lowered["cells"].items()
            if key in own["cells"] and place(own["cells"][key]) == row["of"]}


def standing(own: dict, lowered: dict) -> dict:
    """The rows a reading is judged against: the table's, each under the lowered one that stands in its place."""
    down = {key: {name: said for name, said in row.items() if name != "of"}
            for key, row in in_place(own, lowered).items()}
    return made({**own["cells"], **down}, {**own["instruments"], **lowered["instruments"]})


def not_below(was: dict | None, row: dict) -> str:
    """Why a receipt's row does not lower the row `was` of its cell; empty where it does."""
    if was is None:
        return "the table has no row for it"
    if place(was) != row["of"]:
        return (f"it was read below {row['of']['ir']:g} at {row['of']['commit'][:10]}, and the row is {was['ir']:g} at "
                f"{was['commit'][:10]}")
    reread = row.get("reread")
    if row["instrument"] != was["instrument"] and \
            (reread is None or (reread["was"], reread["commit"]) != (was["ir"], was["commit"])):
        return "another instrument read it, and not beside the row's commit"
    if row["ir"] > before(row, was) or within(before(row, was), row["ir"]):
        return f"{row['ir']:g} is not below {before(row, was):g}"
    return ""


def choose(held: dict, receipts: dict[str, dict]) -> tuple[dict[str, str], list[str]]:
    """The receipt that lowers each cell the most, by its name, and what is left of the others. Receipts of two
    instruments are compared by the part of the row each took off it."""
    chosen: dict[str, str] = {}
    said = []

    def part(name: str, key: str) -> float:
        row = receipts[name]["cells"][key]
        return row["ir"] / before(row, row["of"])

    for name in sorted(receipts):
        for key, row in receipts[name]["cells"].items():
            why = not_below(held["cells"].get(key), row)
            if why:
                said.append(f"{name}: {key} is left, {why}")
            elif key not in chosen or part(name, key) < part(chosen[key], key):
                chosen[key] = name
    return chosen, said


def fold(own: dict, lowered: dict, receipts: dict[str, dict]) -> tuple[dict, list[str]]:
    """The lowered rows with what the receipts lower, and what was done of each."""
    held = standing(own, lowered)
    chosen, said = choose(held, receipts)
    rows, instruments = in_place(own, lowered), dict(lowered["instruments"])
    for key, name in chosen.items():
        row = receipts[name]["cells"][key]
        said.append(f"{name}: {key} {held['cells'][key]['ir']:g} -> {row['ir']:g} at {row['commit'][:10]}")
        rows[key] = {**row, "of": place(own["cells"][key])}
        instruments.update(receipts[name]["instruments"])
    return made(rows, instruments), said


# -- the table -----------------------------------------------------------------------------------------------


def render(table: dict, lowered: bool = False) -> str:
    cells = {key: table["cells"][key] for key in CELLS if key in table["cells"]}
    return json.dumps({"about": ABOUT_LOWERED if lowered else ABOUT, "schema": LOWERED_SCHEMA if lowered else SCHEMA,
                       "cells": cells,
                       "instruments": {k: dict(sorted(v.items())) for k, v in sorted(table["instruments"].items())}},
                      indent=2, ensure_ascii=False) + "\n"


def row_faults(key: str, row: object, instruments: dict, lowered: bool = False) -> list[str]:
    if key not in CELLS:
        return [f"{key} is no cell held here"]
    keys, more = (ROW_KEYS | {"of"}, {"reread"}) if lowered else (ROW_KEYS, {"raised", "reread"})
    if not isinstance(row, dict) or set(row) - more != keys:
        return [f"{key}: a row has {', '.join(sorted(keys))} and at most {' and '.join(sorted(more))}"]
    out = []
    if not isinstance(row["ir"], (int, float)) or isinstance(row["ir"], bool) or row["ir"] <= 0:
        out.append(f"{key}: its figure {row['ir']!r} is no count above 0")
    if not isinstance(row["waits"], (int, float)) or isinstance(row["waits"], bool):
        out.append(f"{key}: its waits {row['waits']!r} are no number")
    if re.fullmatch(r"[0-9a-f]{40}", str(row["commit"])) is None:
        out.append(f"{key}: its commit {row['commit']!r} is no commit id")
    if re.fullmatch(r"\d{4}-\d{2}-\d{2}", str(row["date"])) is None:
        out.append(f"{key}: its date {row['date']!r} is no day")
    if re.fullmatch(r"\d+ \d+", str(row["counts"])) is None:
        out.append(f"{key}: its counts {row['counts']!r} are not two counts")
    if row["instrument"] not in instruments:
        out.append(f"{key}: its instrument {row['instrument']!r} is not in the table")
    reread = row.get("reread")
    if reread is not None and (not isinstance(reread, dict) or set(reread) != REREAD_KEYS
                               or not all(isinstance(reread[name], (int, float)) for name in ("ir", "was"))
                               or re.fullmatch(r"[0-9a-f]{40}", str(reread["commit"])) is None):
        out.append(f"{key}: a reread says the row's figure before, its commit, and what the new instrument read there")
    if lowered and (not isinstance(row["of"], dict) or set(row["of"]) != PLACE_KEYS
                    or isinstance(row["of"]["ir"], bool) or not isinstance(row["of"]["ir"], (int, float))
                    or row["of"]["ir"] <= 0 or re.fullmatch(r"[0-9a-f]{40}", str(row["of"]["commit"])) is None):
        out.append(f"{key}: `of` is the figure and the commit of a row")
    raised = row.get("raised")
    if raised is not None:
        if not isinstance(raised, dict) or set(raised) != RAISED_KEYS or not str(raised.get("reason", "")).strip():
            out.append(f"{key}: a raise says what it rose from, a reason and an owner")
        elif not isinstance(raised["from"], (int, float)) or not raised["from"] < row["ir"]:
            out.append(f"{key}: it was raised from {raised['from']!r}, which is not below {row['ir']:g}")
    return out


def parse(text: str, lowered: bool = False) -> tuple[dict | None, list[str]]:
    """The table, or the rows that went down, and what is wrong with it."""
    schema = LOWERED_SCHEMA if lowered else SCHEMA
    try:
        doc = json.loads(text)
    except (ValueError, RecursionError) as why:
        return None, [f"not JSON: {why}"]
    if not isinstance(doc, dict) or doc.get("schema") != schema or set(doc) != {"about", "schema", "cells",
                                                                               "instruments"} \
            or not isinstance(doc["cells"], dict) or not isinstance(doc["instruments"], dict):
        return None, [f"not a table of schema {schema}: an about, the schema, cells and instruments"]
    found = [fault for key, row in doc["cells"].items() for fault in row_faults(key, row, doc["instruments"], lowered)]
    for name, instrument in doc["instruments"].items():
        if not isinstance(instrument, dict) or digest(instrument) != name:
            found.append(f"the instrument {name} is not named by its content")
    if not found and set(doc["instruments"]) != {row["instrument"] for row in doc["cells"].values()}:
        found.append("an instrument no row names")
    if not found and render(doc, lowered) != text:
        found.append("not written as " + ("a receipt and the filing are" if lowered else "--write writes it"))
    return (None if found else {"cells": doc["cells"], "instruments": doc["instruments"]}), found


def raise_faults(table: dict, earlier: dict | None, owners: set[str]) -> list[str]:
    """The raises that are not accounted for: an owner that is no recorded item, and a figure above, or a row gone
    from, the one `earlier` than this change."""
    out = []
    for key, row in table["cells"].items():
        owner = row.get("raised", {}).get("owner")
        if owner is not None and owner not in owners:
            out.append(f"{key}: its owner {owner!r} is no open debt of the store and no step of the size register")
    if earlier is None:
        return out
    for key, was in earlier["cells"].items():
        row = table["cells"].get(key)
        if row is None:
            out.append(f"{key}: its row is gone")
            continue
        held, reread = was["ir"], row.get("reread")
        if row["instrument"] != was["instrument"]:
            if reread is None or (reread["was"], reread["commit"]) != (was["ir"], was["commit"]):
                out.append(f"{key}: it was read with another instrument than its row before, {was['ir']:g} at "
                           f"{was['commit'][:10]}, and not beside that commit (scripts/pico-compare.sh opcount-pair)")
                continue
            held = reread["ir"]
        if row["ir"] > held and row.get("raised", {}).get("from") != held:
            out.append(f"{key}: it went up from {held:g} to {row['ir']:g} and does not say why "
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
        raise Refused(f"{said}: {len(found)} opcount run(s) under {brought}: name the run's directory, "
                      "target/pico-compare/opcount-last/<host> of the tree bx was called from")
    return found[0]


def read(runs: list[Path], table: dict) -> dict[str, Cell]:
    out = []
    for said in runs:
        run = opcount_agree.read_run(run_directory(said))
        out.append(cells_of(run, instrument_of(run, files_at(run.record.get("tree", "")))))
    return together(out, table["cells"])


def tables_at(rev: str) -> tuple[dict | None, dict, list[str]]:
    """The table and the rows that went down at a commit, and what does not read; no table where it holds none."""
    own, lowered = git("show", f"{rev}:{TABLE}"), git("show", f"{rev}:{LOWERED}")
    if own is None:
        return None, EMPTY, []
    table, found = parse(own)
    down, more = (EMPTY, []) if lowered is None else parse(lowered, lowered=True)
    return table, down or EMPTY, [f"{TABLE}: {fault}" for fault in found] + [f"{LOWERED}: {fault}" for fault in more]


def grew_from() -> str | None:
    """The last landing before this checkout's commit, by its own history (`abi_register.landed_before`)."""
    import abi_register

    try:
        return abi_register.landed_before("HEAD", abi_register.landing_message(ROOT), ROOT)
    except abi_register.Refusal as err:
        raise Refused(str(err)) from err


def held_before(base: str | None, tables: tuple[dict | None, dict, list[str]]) -> tuple[dict | None, str]:
    """The rows this change began from, and where they are, `base` being the landing it grew from and `tables` what that one
    holds (`tables_at`); none where the clone does not hold them."""
    if base is None:
        return None, "this clone holds no landing before the commit: what went up is not judged"
    own, lowered, found = tables
    if found:
        return None, f"{base[:10]}'s rows do not read ({found[0]}): what went up is not judged"
    if own is None:
        return None, f"{base[:10]} holds no {TABLE}: nothing went up"
    return standing(own, lowered), f"against {base[:10]}"


def committed() -> tuple[dict, dict]:
    """This checkout's table and its rows that went down."""
    out = []
    for path, lowered in ((TABLE, False), (LOWERED, True)):
        table, found = parse((ROOT / path).read_text(encoding="utf-8"), lowered)
        if table is None:
            raise Refused(f"{path}: {found[0]}")
        out.append(table)
    return out[0], out[1]


def recorded_owners() -> set[str]:
    import perf_landings

    return perf_landings.owners_of(ROOT)


# -- modes ---------------------------------------------------------------------------------------------------


def cmd_judge(runs: list[Path], kept: Path | None) -> int:
    held = standing(*committed())
    cells = read(runs, held)
    verdicts = judge(held, cells)
    for v in verdicts:
        print(f"opcount-ratchet: {v.state:<12} {v.cell:<15} {v.said}")
    status = exit_of(verdicts)
    down = receipt(held, cells, dt.date.today().isoformat())
    if kept is not None:
        kept.unlink(missing_ok=True)
        if down["cells"]:
            kept.parent.mkdir(parents=True, exist_ok=True)
            kept.write_text(render(down, lowered=True), encoding="utf-8")
    if down["cells"]:
        print(f"opcount-ratchet: lower than its row: {', '.join(down['cells'])}; "
              + (f"the receipt is {kept}" if kept is not None else "--receipt FILE keeps it for a landing to file"))
    print(f"opcount-ratchet: {({EXIT_OK: 'held', EXIT_ROSE: 'RED', EXIT_UNMEASURED: UNMEASURED})[status]}")
    return status


def cmd_write(runs: list[Path], raised: dict[str, dict]) -> int:
    own, lowered = committed()
    held = standing(own, lowered)
    cells = read(runs, held)
    strangers = sorted({said["owner"] for said in raised.values()} - recorded_owners()) if raised else []
    if strangers:
        raise Refused(f"{', '.join(strangers)} is no open debt of the store and no step of the size register")
    now = written(own, held, cells, dt.date.today().isoformat(), raised)
    for key in CELLS:
        was, row = own["cells"].get(key), now["cells"].get(key)
        if row != was:
            print(f"opcount-ratchet: {key} {held['cells'][key]['ir'] if was else 'no row'} -> {row['ir']:g} at "
                  f"{row['commit'][:10]}")
    (ROOT / TABLE).write_text(render(now), encoding="utf-8")
    down = receipt(held, cells, "")["cells"]
    if down:
        print(f"opcount-ratchet: {', '.join(down)} lower than the row: --write lowers none (--judge --receipt FILE, "
              "then opcount_lowered.py --pend FILE)")
    return EXIT_OK


def cmd_lane(lane: str) -> int:
    for commit, ops in lane_runs(standing(*committed()), lane):
        print(commit, ",".join(ops))
    return EXIT_OK


def cmd_check() -> int:
    own, found = parse((ROOT / TABLE).read_text(encoding="utf-8"))
    lowered, more = parse((ROOT / LOWERED).read_text(encoding="utf-8"), lowered=True)
    found = [f"{TABLE}: {fault}" for fault in found] + [f"{LOWERED}: {fault}" for fault in more]
    said, held = "", EMPTY
    if own is not None and lowered is not None:
        held = standing(own, lowered)
        base = grew_from()
        earlier, said = held_before(base, (None, EMPTY, []) if base is None else tables_at(base))
        found = raise_faults(held, earlier, recorded_owners())
    for line in found:
        print(f"opcount-ratchet check: FAIL {line}", file=sys.stderr)
    print(f"opcount-ratchet check: {'FAIL' if found else 'OK'} ({len(held['cells'])} of {len(CELLS)} cells held; "
          f"{said or 'the rows do not read'})")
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

    def arm_of(arm: str, ops: str, get: str, peer: str, waits: str, each: str) -> tuple[str, str]:
        """The two files' rows of an arm: each line of per-op.tsv holds 300 instructions of waits past waits.tsv's."""
        held = {"put": [("put", "op", "2944.9")], "none": [("none", "op", "165.0")],
                "get": [("get", "op", get), ("get", "peer", peer)]}
        rows = [row for op in ops.split(",") for row in held[op]]
        return ("".join(f"{op}\t{arm}\t{role}\t{float(ir) + 300}\t-\n" for op, role, ir in rows),
                "".join(f"{op}\t{arm}\t{role}\t{ir}\t{waits}\t{each}\n" for op, role, ir in rows))

    def run(commit: str = "a" * 40, ops: str = "put,get,none", wz: str = built, get: str = "15164.0",
            peer: str = "28819.8", waits: str = "1.0", each: str = "288.35", **record: str) -> Run:
        said = {"tree": commit, "valgrind": "valgrind-3.22.0", "valgrind_cpuid": "avx2", "glibc": "glibc 2.39",
                "cc": "cc 13", "rustc": "rustc 1", "transport": "tcp", "separate_threads": "0", "get_link": "relay",
                "ops": f"{ops} size=8 seconds=20 guard_ms=1000", "wz": wz,
                **{f"counts {op}": "200 1200" if op == "get" else "2000 12000" for op in ops.split(",")}, **record}
        lines, beside = arm_of("W", ops, get, peer, waits, each)
        return Run("a run", said, opcount_agree.read_cells(lines, "a run"), opcount_agree.read_waits(beside, "a run"))

    def cells(**said: str) -> dict[str, Cell]:
        got = run(**said)
        return cells_of(got, instrument_of(got, blobs))

    def write(table: dict, read_now: dict[str, Cell], day: str, raised: dict[str, dict]) -> dict:
        return written(table, table, read_now, day, raised)

    def lowers(table: dict, read_now: dict[str, Cell], day: str) -> dict:
        """The rows that stand once a landing filed the receipt of a reading."""
        return standing(table, fold(table, EMPTY, {"one": receipt(table, read_now, day)})[0])

    empty = EMPTY
    read_cells = cells()
    expect("the cells are wz's figures outside its waits, of the operations the run names, and one wait",
           {key: cell.ir for key, cell in read_cells.items()},
           {"put/op": 2944.9, "get/op": 15164.0, "get/peer": 28819.8, "none/op": 165.0, "none/wait": 288.35})
    expect("a cell of an empty table is not judged", exit_of(judge(empty, read_cells)), EXIT_UNMEASURED)
    table = write(empty, read_cells, "2026-12-13", {})
    rows = table["cells"]
    expect("the first reading fills the table", sorted(table["cells"]), ["get/op", "get/peer", "none/op", "none/wait", "put/op"])
    expect("a row says the waits an operation made", rows["get/op"]["waits"], 1.0)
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

    expect("an operation that waited more often is the same", exit_of(judge(table, cells(waits="1.026"))), EXIT_OK)
    expect("which is said", "1.026 waits an operation, where the row's had 1" in judge(table, cells(waits="1.026"))[0].said,
           True)
    for each, state in (("288.8", SAME), ("289.0", ROSE), ("280.0", LOWER)):
        expect(f"one wait at {each}", {v.cell: v.state for v in judge(table, cells(each=each))}["none/wait"], state)

    # What a receipt and --write do with each.
    less_get = cells(commit="b" * 40, get="14584.0", peer="28820.0")
    expect("--write lowers no row", write(table, less_get, "2026-12-14", {}), table)
    lower = lowers(table, less_get, "2026-12-14")
    expect("a lower reading becomes the row once it is filed", (lower["cells"]["get/op"]["ir"], lower["cells"]["get/op"]["commit"]),
           (14584.0, "b" * 40))
    expect("and a reading within the tolerance leaves its row", lower["cells"]["get/peer"], table["cells"]["get/peer"])
    higher = cells(commit="c" * 40, get="15500.0")
    refused("a higher reading is not written", lambda: write(table, higher, "2026-12-14", {}), "get/op rose")
    why = {"get/op": {"reason": "the answer is checked", "owner": "debt-a"}}
    up = write(table, higher, "2026-12-14", why)
    expect("unless its reason and its owner are given", up["cells"]["get/op"]["raised"],
           {"from": 15164.0, "reason": "the answer is checked", "owner": "debt-a"})
    refused("a cell that did not rise is not raised", lambda: write(table, read_cells, "2026-12-14", why),
            "did not rise")
    back = lowers(up, cells(commit="d" * 40), "2026-12-15")
    expect("a reading that lowers the row takes the raise off it", "raised" in back["cells"]["get/op"], False)

    # Another instrument says nothing of the tree.
    for name, other in (("valgrind", cells(valgrind="valgrind-3.24.0")), ("the counts", cells(**{"counts get": "9 99"})),
                        ("the compiler", cells(get="15500.0", cc="cc 14"))):
        judged = judge(table, other)
        expect(f"{name}: the get is not judged", {v.cell: v.state for v in judged}["get/op"], UNMEASURED)
        expect(f"{name}: and that is no pass", exit_of(judged), EXIT_UNMEASURED)
        refused(f"{name}: nor written", lambda other=other: write(table, other, "2026-12-14", {}),
                "another instrument")
    moved = run()
    script = dict(blobs, **{FILES[-1]: "1" * 16})
    expect("nor is it when the script that counts has changed",
           {v.state for v in judge(table, cells_of(moved, instrument_of(moved, script)))}, {UNMEASURED})

    # A pair: the row's commit and this one in one run, whatever instrument reads them.
    def pair(get: str, base_get: str, base: str = "a" * 40, peer: str = "28819.8", commit: str = "e" * 40,
             cc: str = "cc 14", **record: str) -> dict[str, Cell]:
        got = run(commit=commit, ops="get", get=get, peer=peer, cc=cc, **{"base": base, "wz_base": built, **record})
        lines, beside = arm_of("B", "get", base_get, "28819.8", "1.0", "288.35")
        got.cells.update(opcount_agree.read_cells(lines, "a run"))
        got.waits.update(opcount_agree.read_waits(beside, "a run"))
        return cells_of(got, instrument_of(got, blobs))

    for name, get, base_get, state in (("the same", "16010.0", "16000.0", SAME), ("more", "16100.0", "16000.0", ROSE),
                                       ("less, and above the row's own figure", "15900.0", "16000.0", LOWER)):
        judged = {v.cell: v.state for v in judge(table, together([pair(get, base_get)], rows))}
        expect(f"under another instrument a pair judges {name}", judged, {"get/op": state, "get/peer": SAME})
    less = lowers(table, together([pair("15900.0", "16000.0")], rows), "2026-12-14")
    expect("a lower reading of another instrument says what it read of the row's commit",
           less["cells"]["get/op"]["reread"], {"ir": 16000.0, "was": 15164.0, "commit": "a" * 40})
    expect("so the figure above the row's is no raise", raise_faults(less, table, set()), [])
    expect("and the table reads back", parse(render(less)), (less, []))
    expect("the one before it stays the other cells'", len(less["instruments"]), 2)
    bare = json.loads(json.dumps(less))
    del bare["cells"]["get/op"]["reread"]
    expect("without it the two figures are not compared", len(raise_faults(bare, table, set())), 1)
    more = write(table, together([pair("16100.0", "16000.0")], rows), "2026-12-14", why)
    expect("a raise is from what the new instrument read", more["cells"]["get/op"]["raised"]["from"], 16000.0)
    expect("and is accounted for", raise_faults(more, table, {"debt-a"}), [])
    silent = json.loads(json.dumps(more))
    del silent["cells"]["get/op"]["raised"]
    expect("or not", len(raise_faults(silent, table, set())), 1)
    same = write(table, together([pair("15300.0", "15164.0", cc="cc 13")], rows), "2026-12-14", why)
    expect("a pair of the row's own instrument rereads nothing", "reread" in same["cells"]["get/op"], False)
    expect("and its raise is from the row", (same["cells"]["get/op"]["raised"]["from"],
                                             raise_faults(same, table, {"debt-a"})), (15164.0, []))
    stray = together([pair("16100.0", "16000.0", base="f" * 40)], rows)
    expect("a pair with another commit judges nothing", {v.state for v in judge(table, stray)}, {UNMEASURED})
    moved_peer = lowers(table, cells(commit="b" * 40, peer="28000.0"), "2026-12-14")
    both = [pair("15164.0", "15164.0"), pair("15164.0", "15164.0", base="b" * 40, peer="28819.8")]
    expect("a get and its queryable of two commits are each read in their own pair",
           {key: cell.base[0] for key, cell in together(both, moved_peer["cells"]).items()},
           {"get/op": "a", "get/peer": "b"})
    expect("the pairs of the lane", lane_runs(moved_peer, "get"), [("a" * 40, ["get"]), ("b" * 40, ["get"])])
    expect("one commit is one pair", lane_runs(table, "send"), [("a" * 40, ["put", "none"])])
    refused("a lane of cells with no row", lambda: lane_runs(table, "declare"), "no row for declare-sub/op")
    expect("the lanes hold every cell once", sorted(op for ops in LANES.values() for op in ops),
           sorted({key.partition("/")[0] for key in CELLS}))
    refused("a pair of two forms", lambda: pair("1.0", "1.0", wz_base=built.replace("pico-default", "pico-std")),
            "two forms")
    refused("a pair whose commit is not named", lambda: pair("1.0", "1.0", base="main"), "names no commit")
    alone = run(commit="e" * 40, ops="get", base="a" * 40, wz_base=built)
    expect("a pair that lost arm B is not measured",
           {v.state for v in judge(table, cells_of(alone, instrument_of(alone, blobs)))}, {UNMEASURED})

    # What a run must be.
    refused("a run of a library with capabilities turned on",
            lambda: cells(wz=built.replace(") ", "), capabilities turned on over the preset: shm ")), "the release's")
    refused("a run that names no build", lambda: cells(wz="coop"), "the release's")
    refused("a run whose record names no valgrind", lambda: cells(valgrind=""), "no valgrind")
    refused("a run of no commit", lambda: cells(commit="HEAD"), "names no commit")
    refused("a cell read twice", lambda: together([read_cells, cells(ops="get")], rows), "two runs read get/op, get/peer")
    expect("two runs of other operations are one reading",
           sorted(together([cells(ops="get"), cells(ops="put,none")], rows)), sorted(read_cells))
    lost = run()
    del lost.waits[("get", "peer", "W")]
    judged = judge(table, cells_of(lost, instrument_of(lost, blobs)))
    expect("a cell of an operation named and not measured",
           [(v.cell, v.state) for v in judged if v.state != SAME], [("get/peer", UNMEASURED)])
    expect("a run that rose and left a cell out is red", exit_of([*judged, Verdict(ROSE, "put/op", "")]), EXIT_ROSE)

    # The rows that went down.
    first = receipt(table, less_get, "2026-12-14")
    expect("a receipt holds the cells below their rows and names the row", (sorted(first["cells"]),
           first["cells"]["get/op"]["of"]), (["get/op"], {"ir": 15164.0, "commit": "a" * 40}))
    expect("and reads back", parse(render(first, lowered=True), lowered=True), (first, []))
    expect("a run below no row leaves an empty one", receipt(table, read_cells, "2026-12-14"), EMPTY)
    filed, said = fold(table, EMPTY, {"one": first})
    expect("a filing says what it lowered", said, ["one: get/op 15164 -> 14584 at bbbbbbbbbb"])
    expect("the same receipt filed again lowers nothing", fold(table, filed, {"one": first})[0], filed)
    lowest = receipt(table, cells(commit="c" * 40, get="14000.0"), "2026-12-14")
    risen = receipt(table, cells(commit="d" * 40, get="14900.0"), "2026-12-15")
    expect("of several the lowest is filed, not the last",
           fold(table, EMPTY, {"1": first, "2": lowest, "3": risen})[0]["cells"]["get/op"]["ir"], 14000.0)
    held = standing(table, filed)
    second = receipt(held, cells(commit="c" * 40, get="14000.0"), "2026-12-15")
    twice, _ = fold(table, filed, {"two": second})
    expect("a second step is read below the first", second["cells"]["get/op"]["of"], {"ir": 14584.0, "commit": "b" * 40})
    expect("and stands in place of the table's row", (twice["cells"]["get/op"]["of"], standing(table, twice)["cells"][
           "get/op"]["ir"]), ({"ir": 15164.0, "commit": "a" * 40}, 14000.0))
    expect("a figure back where it was is red against what was filed",
           {v.cell: v.state for v in judge(held, cells(commit="e" * 40))}["get/op"], ROSE)
    raised_again = written(table, held, cells(commit="e" * 40), "2026-12-16", why)
    expect("a raise is from the lowered row", raised_again["cells"]["get/op"]["raised"]["from"], 14584.0)
    expect("and ends it", standing(raised_again, filed)["cells"]["get/op"]["ir"], 15164.0)
    expect("which --check takes", raise_faults(standing(raised_again, filed), held, {"debt-a"}), [])
    after, said = fold(raised_again, filed, {"one": first, "two": second})
    expect("no receipt from before a raise undoes it", (after, len(said)), (EMPTY, 2))
    across = receipt(table, together([pair("15900.0", "16000.0")], rows), "2026-12-14")
    expect("receipts of two instruments are told apart by the part each took off the row",
           fold(table, EMPTY, {"1": across, "2": first})[0]["cells"]["get/op"]["ir"], 14584.0)
    expect("the filed file keeps only the instruments its rows name",
           sorted(fold(table, EMPTY, {"1": across, "2": first})[0]["instruments"]), sorted(first["instruments"]))
    for name, change in (("higher than its row", {"ir": 15200.0}), ("the row's own figure", {"ir": 15163.0}),
                         ("of another row", {"of": {"ir": 15000.0, "commit": "a" * 40}}),
                         ("of another instrument with no second reading", {"instrument": "f" * 12})):
        bad_one = {**first, "cells": {"get/op": {**first["cells"]["get/op"], **change}}}
        expect(f"a receipt {name} files nothing", fold(table, EMPTY, {"one": bad_one})[0], EMPTY)
    expect("nor one of a cell with no row", fold({**table, "cells": {}}, EMPTY, {"one": first})[0], EMPTY)
    for name, change in (("a raise", {"raised": {"from": 1.0, "reason": "a", "owner": "debt-a"}}),
                         ("no row it stands below", {"of": None}), ("a figure in words", {"of": {"ir": "1", "commit": "a" * 40}})):
        hand = {**first, "cells": {"get/op": {**first["cells"]["get/op"], **change}}}
        expect(f"a receipt with {name} is a fault", parse(render(hand, lowered=True), lowered=True)[0], None)
    expect("a table is no receipt", parse(render(table), lowered=True)[0], None)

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
    expect("a row gone", len(raise_faults({"cells": {}}, table, set())), 5)
    expect("a raise that stands from before", raise_faults(up, up, {"debt-a"}), [])
    expect("no table before", raise_faults(silent, None, set()), [])
    # Red if a clone with no landing before the commit passes for one it judged, or the rows are not the landing's.
    landing = "a" * 40
    expect("the rows a change began from are its landing's", held_before(landing, (table, EMPTY, [])),
           (standing(table, EMPTY), f"against {landing[:10]}"))
    for said, held in (("no landing", held_before(None, (table, EMPTY, []))), ("its table unread", held_before(landing, (table, EMPTY, ["x"]))),
                       ("no table there", held_before(landing, (None, EMPTY, [])))):
        expect(f"{said} is said, and compared with nothing", (held[0], "not judged" in held[1] or "nothing went up" in held[1]), (None, True))
    for name, change in (("a stray cell", {"cells": {"sing/op": table["cells"]["put/op"]}}),
                         ("an instrument no row names", {"cells": {}}),
                         ("a row that does not say its waits", {"cells": {"put/op": {
                             name: said for name, said in table["cells"]["put/op"].items() if name != "waits"}}}),
                         ("a row whose waits are words", {"cells": {"put/op": {**table["cells"]["put/op"], "waits": "1"}}}),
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
    mode.add_argument("--lane", choices=sorted(LANES))
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    parser.add_argument("--receipt", type=Path, metavar="FILE")
    parser.add_argument("--raise", dest="raised", action="append", default=[], choices=CELLS, metavar="CELL")
    parser.add_argument("--reason", default="")
    parser.add_argument("--owner", default="")
    args = parser.parse_args(argv)
    if args.raised and (not args.write or not args.reason.strip() or not args.owner.strip()):
        parser.error("--raise goes with --write, --reason and --owner")
    if args.receipt is not None and not args.judge:
        parser.error("--receipt goes with --judge")
    if args.selftest:
        return selftest()
    try:
        if args.check:
            return cmd_check()
        if args.lane:
            return cmd_lane(args.lane)
        if args.judge:
            return cmd_judge(args.judge, args.receipt)
        return cmd_write(args.write, {key: {"reason": args.reason, "owner": args.owner} for key in args.raised})
    except (Refused, OSError) as why:
        print(f"opcount-ratchet: refused: {why}", file=sys.stderr)
        return EXIT_REFUSED


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
