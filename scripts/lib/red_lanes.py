#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3353 (no register item) -- the lanes red on main, `deploy/red-lanes.json`, and its gate.

The citation is the round that first kept verification receipts, which a row names by the tip
whose record holds its failure (`scripts/lib/postsubmit.py`); the register item of the
postsubmit tier lives in the operator's notes, which have no store id.

## What a row is

The postsubmit tier judges each tip of main in the fleet (`scripts/postsubmit.sh`). A unit it
confirmed red there (two failures at one digest, `postsubmit.py`, "Flakes") is a row here, written
by the one clone that runs that tier for main (`git config wz.postsubmit-sheriff true`) and landed
like any change. While the row stands, the landing judge refuses an item that moves the unit
unless the item says it repays it (pre-push gate 0r): a red lane closes the queue to the changes
that reach it, and to no other. The row goes when the tier observes the unit pass at a later tip,
and only then: a repay's claim does not reopen it, a green verdict does. A flaky or quarantined
unit is no row (`deploy/quarantine.json`).

The file is tracked, so what is closed is a function of main's tree: the judge reads it from the
tree it merged, every session reads it from its own checkout, and its history is the record of
each closing and reopening.

## The file

    {
      "about": "...",
      "rows": [
        {
          "lane":    "C1co",          a unit postsubmit judges: a lane of scripts/lib/lanes.toml,
                                      or one part of one ("C1cs:shard-0-of-2")
          "digest":  "<64 hex>",      D(L, tip), the digest it failed at
          "tip":     "<40 hex>",      the tip of main whose record holds the failure
          "culprit": "I<40 hex>",     the Change-Id of the landing that turned it red, or null
                                      while the search has named none
          "since":   "YYYY-MM-DD",    the day the row was written
          "note":    "..."            optional
        }
      ]
    }

## --check (Layer C0): each a FAIL

  FIELD      a row missing a field, with one of the wrong shape, or with a field this file does
             not know
  LANE       a row whose lane is not one of scripts/lib/lanes.toml
  DUPLICATE  two rows of one unit

## Interface

    load(text) -> (rows, problems)               the file read; no file is no row
    check(doc, lane_ids) -> problems
    row_of(rows, unit_id) -> row | None          the row of that unit
    closed(text, row) -> text                    the file with the unit's row written
    opened(text, unit_id) -> text                the file without the unit's row

Exit codes: 0 every row holds; 1 a rule failed; 2 usage.

Modes (one required): --check, --selftest.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import lane_decl  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
RED_LANES = "deploy/red-lanes.json"
ABOUT = ("The units the postsubmit tier confirmed red on main, each closing the landing queue to "
         "the items that move it until a later tip passes it. Written only by the postsubmit "
         "sheriff's clone; held by scripts/lib/red_lanes.py --check (Layer C0); read by pre-push "
         "gate 0r from the merged tree.")
REQUIRED = ("lane", "digest", "tip", "culprit", "since")
OPTIONAL = ("note",)

EXIT_OK, EXIT_FAIL, EXIT_USAGE = 0, 1, 2

DIGEST = re.compile(r"^[0-9a-f]{64}$")
COMMIT = re.compile(r"^[0-9a-f]{40}$")
CHANGE_ID = re.compile(r"^I[0-9a-f]{40}$")
DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
UNIT = re.compile(r"^[A-Za-z0-9_.-]+(:[A-Za-z0-9_.-]+)?$")


def check_row(i: int, row, lane_ids: set[str]) -> list[str]:
    if not isinstance(row, dict):
        return [f"FIELD row #{i + 1}: not an object"]
    tag = f"row #{i + 1} ({row.get('lane')})"
    out = [f"FIELD {tag}: `{key}` is missing" for key in REQUIRED if key not in row]
    out += [f"FIELD {tag}: `{key}` is not a field this file knows"
            for key in row if key not in REQUIRED and key not in OPTIONAL]
    lane = row.get("lane")
    if not isinstance(lane, str) or not UNIT.match(lane):
        out.append(f"FIELD {tag}: `lane` is a unit id, a lane or `lane:part`")
    elif lane.split(":", 1)[0] not in lane_ids:
        out.append(f"LANE {tag}: {lane.split(':', 1)[0]} is not a lane of {lane_decl.DECL_PATH}")
    shapes = (("digest", DIGEST, "64 hex digits"), ("tip", COMMIT, "a commit id, 40 hex digits"),
              ("since", DATE, "an ISO date"))
    for key, shape, what in shapes:
        if key in row and not (isinstance(row[key], str) and shape.match(row[key])):
            out.append(f"FIELD {tag}: `{key}` is {what}")
    culprit = row.get("culprit")
    if "culprit" in row and culprit is not None and not (isinstance(culprit, str) and CHANGE_ID.match(culprit)):
        out.append(f"FIELD {tag}: `culprit` is a Change-Id (I and 40 hex digits) or null")
    if "note" in row and not (isinstance(row["note"], str) and row["note"].strip()):
        out.append(f"FIELD {tag}: `note` is empty")
    return out


def check(doc, lane_ids: set[str]) -> list[str]:
    if not isinstance(doc, dict) or not isinstance(doc.get("rows"), list):
        return [f"FIELD {RED_LANES}: an object with a `rows` list"]
    problems = [f"FIELD {RED_LANES}: `{k}` is not a field this file knows" for k in doc if k not in ("about", "rows")]
    seen: dict[str, int] = {}
    for i, row in enumerate(doc["rows"]):
        problems += check_row(i, row, lane_ids)
        if isinstance(row, dict) and isinstance(row.get("lane"), str):
            if row["lane"] in seen:
                problems.append(f"DUPLICATE row #{i + 1}: the unit of row #{seen[row['lane']] + 1}")
            seen.setdefault(row["lane"], i)
    return problems


def load(text: str | None) -> tuple[list[dict], list[str]]:
    """The rows of the file's text, and what keeps them from being read; no file is no row."""
    if text is None:
        return [], []
    try:
        doc = json.loads(text)
    except ValueError as exc:
        return [], [f"FIELD {RED_LANES}: not JSON ({exc})"]
    if not isinstance(doc, dict) or not isinstance(doc.get("rows"), list):
        return [], [f"FIELD {RED_LANES}: an object with a `rows` list"]
    return [r for r in doc["rows"] if isinstance(r, dict)], []


def row_of(rows: list[dict], unit_id: str) -> dict | None:
    return next((r for r in rows if r.get("lane") == unit_id), None)


def _text(rows: list[dict]) -> str:
    return json.dumps({"about": ABOUT, "rows": sorted(rows, key=lambda r: str(r.get("lane")))},
                      indent=2) + "\n"


def closed(text: str | None, row: dict) -> str:
    """The file `text` (None: no file) with `row` as its unit's row, replacing one it had.
    ValueError when the file does not read, or the row is not one this file holds."""
    rows, problems = load(text)
    problems += check_row(0, row, {str(row.get("lane")).split(":", 1)[0]})
    if problems:
        raise ValueError("; ".join(problems))
    return _text([r for r in rows if r.get("lane") != row["lane"]] + [dict(row)])


def opened(text: str | None, unit_id: str) -> str:
    """The file `text` without the row of `unit_id` (the same rows when it has none).
    ValueError when the file does not read."""
    rows, problems = load(text)
    if problems:
        raise ValueError("; ".join(problems))
    return _text([r for r in rows if r.get("lane") != unit_id])


def run_check() -> int:
    path = ROOT / RED_LANES
    if not path.is_file():
        print(f"red lanes gate FAIL: {RED_LANES} is missing", file=sys.stderr)
        return EXIT_FAIL
    try:
        doc = json.loads(path.read_text(encoding="utf-8"))
    except ValueError as exc:
        print(f"red lanes gate FAIL: {RED_LANES} is not JSON: {exc}", file=sys.stderr)
        return EXIT_FAIL
    lane_ids = set(lane_decl.ids((ROOT / lane_decl.DECL_PATH).read_text(encoding="utf-8")))
    if not lane_ids:
        print(f"red lanes gate FAIL: {lane_decl.DECL_PATH} names no lane", file=sys.stderr)
        return EXIT_FAIL
    problems = check(doc, lane_ids)
    if problems:
        print(f"red lanes gate FAIL: {len(problems)} problem(s)", file=sys.stderr)
        for p in problems:
            print(f"    {p}", file=sys.stderr)
        return EXIT_FAIL
    rows = doc["rows"]
    print(f"  red lanes gate: {len(rows)} unit(s) red on main"
          + (f": {' '.join(str(r['lane']) for r in rows)}" if rows else ""))
    return EXIT_OK


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + str(detail)}")
        if not ok:
            failures.append(name)

    good = {"lane": "C1cs:shard-0-of-2", "digest": "1" * 64, "tip": "a" * 40, "culprit": "I" + "b" * 40,
            "since": "2026-12-05"}
    lanes = {"C1cs", "Z8"}

    def kinds(row) -> list[str]:
        return sorted({p.split(" ", 1)[0] for p in check({"rows": [row]}, lanes)})

    expect("a whole row holds", kinds(good) == [], check({"rows": [good]}, lanes))
    expect("a row whose culprit is not named yet holds", kinds(dict(good, culprit=None)) == [])
    expect("an empty list holds", check({"about": "x", "rows": []}, lanes) == [])
    # Red when a row names what is not there or is not the shape it says.
    expect("a lane not declared is refused", kinds(dict(good, lane="Q9")) == ["LANE"], kinds(dict(good, lane="Q9")))
    for key, bad in (("digest", "1" * 63), ("tip", "a" * 12), ("culprit", "b" * 40), ("since", "05.12.2026"),
                     ("lane", "C1 cs")):
        expect(f"a malformed {key} is refused", kinds(dict(good, **{key: bad})) == ["FIELD"], kinds(dict(good, **{key: bad})))
    expect("a missing field is refused", kinds({k: v for k, v in good.items() if k != "tip"}) == ["FIELD"])
    expect("an unknown field is refused", kinds(dict(good, owner="x")) == ["FIELD"])
    expect("two rows of one unit are refused", "DUPLICATE" in " ".join(check({"rows": [good, good]}, lanes)))

    # Red when a row written is not read back as written, or one removed stays.
    text = closed(None, good)
    rows, problems = load(text)
    expect("a row written to no file is the file's one row", rows == [good] and problems == [], (rows, problems))
    later = dict(good, digest="2" * 64, tip="c" * 40)
    rows, _ = load(closed(closed(text, dict(good, lane="Z8")), later))
    expect("a row written again replaces the unit's row and keeps the others",
           [r["lane"] for r in rows] == ["C1cs:shard-0-of-2", "Z8"] and row_of(rows, good["lane"]) == later, rows)
    rows, _ = load(opened(closed(text, dict(good, lane="Z8")), good["lane"]))
    expect("opening a unit removes its row alone", [r["lane"] for r in rows] == ["Z8"], rows)
    expect("opening a unit with no row changes nothing", opened(text, "Z8") == text)
    expect("a row of a part is not its lane's", row_of(load(text)[0], "C1cs") is None)
    try:
        closed(text, dict(good, digest="x"))
    except ValueError:
        expect("a malformed row is not written", True)
    else:
        expect("a malformed row is not written", False)
    expect("the file written is the file's own shape", check(json.loads(text), lanes) == [])
    rows, problems = load(None)
    expect("no file is no row", rows == [] and problems == [])
    rows, problems = load("{")
    expect("a file that is not JSON says so", rows == [] and problems != [])

    print(f"red lanes gate selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return run_check()
    print("usage: red_lanes.py --check | --selftest", file=sys.stderr)
    return EXIT_USAGE


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
