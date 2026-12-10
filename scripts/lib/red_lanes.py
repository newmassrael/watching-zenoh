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
unless the item says it repays it (pre-push gate 0t): a red lane closes the queue to the changes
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
          "tip":     "<40 hex>",      the first tip of main it failed at: the landing the
                                      culprit search named, else the tip judged red
          "culprit": "I<40 hex>",     the Change-Id of the landing that turned it red, or null
                                      while the search has named none
          "since":   "YYYY-MM-DD",    the day the row was written
          "note":    "..."            optional
        }
      ]
    }

## --judge BASE..HEAD (pre-push gate 0t)

A landing is HEAD on main's tip BASE, judged on main's rows at BASE. Each is a refusal:

  MOVES      a unit with a row whose digest the landing moves (`lane_digest.told`, else the two
             digests), when no commit of BASE..HEAD carries `Repays: <unit>` (COMMIT_FORMAT.md 3a)
  STALE      a `Repays: <unit>` of a unit with no row: it is not red on main, so the claim repays
             nothing and would stand as one on main's record
  UNKNOWN    a `Repays: <unit>` whose lane is not one of scripts/lib/lanes.toml at HEAD

A landing that changes this file alone (the sheriff closing or reopening a unit) is not held, nor
one that changes it, or not, with `deploy/size_ledger.json` whose change only lowers job ceilings
(the sheriff's lowering of the ratchet to the API twin's reading, `size_ledger_gate.lowers_only`):
the ledger is an input of the size lanes, and a red row of one of them would hold the lowering.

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
    repays_of(message) -> units                  the units a commit message's trailers repay
    judge(rows, changed, messages, lane_ids, moved) -> refusals
    judge_range(root, base, head) -> refusals    the same, read from git and lane_digest

Exit codes: 0 every row holds; 1 a rule failed; 2 usage.

Modes (one required): --check, --selftest, --judge BASE..HEAD.
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
import tempfile
from collections.abc import Callable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import lane_decl  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
RED_LANES = "deploy/red-lanes.json"
SIZE_LEDGER = "deploy/size_ledger.json"
ABOUT = ("The units the postsubmit tier confirmed red on main, each closing the landing queue to "
         "the items that move it until a later tip passes it. Written only by the postsubmit "
         "sheriff's clone; held by scripts/lib/red_lanes.py --check (Layer C0); read by pre-push "
         "gate 0t from the merged tree.")
REQUIRED = ("lane", "digest", "tip", "culprit", "since")
OPTIONAL = ("note",)

EXIT_OK, EXIT_FAIL, EXIT_USAGE = 0, 1, 2

DIGEST = re.compile(r"^[0-9a-f]{64}$")
COMMIT = re.compile(r"^[0-9a-f]{40}$")
CHANGE_ID = re.compile(r"^I[0-9a-f]{40}$")
DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
UNIT = re.compile(r"^[A-Za-z0-9_.-]+(:[A-Za-z0-9_.-]+)?$")
#: The trailer by which a commit says it repays a red unit (COMMIT_FORMAT.md 3a).
REPAYS = re.compile(r"^Repays: ([A-Za-z0-9_.-]+(?::[A-Za-z0-9_.-]+)?)$")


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


def repays_of(message: str) -> list[str]:
    """The units the trailer paragraph of a commit message says the commit repays: its last
    paragraph, after the subject's."""
    paragraphs = [p for p in message.strip().split("\n\n") if p.strip()]
    if len(paragraphs) < 2:
        return []
    return [m.group(1) for line in paragraphs[-1].splitlines() if (m := REPAYS.match(line.strip()))]


def judge(rows: list[dict], changed: list[str], messages: list[str], lane_ids: set[str],
          moved: Callable[[str], bool], ledger_lowers_only: bool = False) -> list[str]:
    """The refusals of a landing (see "--judge"): `rows` main's rows at its base, `changed` the
    paths the landing changes, `messages` its commits' messages, `lane_ids` the lanes at its head,
    `moved(unit)` whether it moves the unit's digest (ValueError: it could not be told), and
    `ledger_lowers_only` whether its change of the size ledger only lowers job ceilings."""
    if set(changed) <= {RED_LANES} or (set(changed) <= {RED_LANES, SIZE_LEDGER} and ledger_lowers_only):
        return []
    said: dict[str, str] = {}
    for message in messages:
        for unit in repays_of(message):
            said.setdefault(unit, message.strip().splitlines()[0])
    out: list[str] = []
    for unit, subject in said.items():
        if unit.split(":", 1)[0] not in lane_ids:
            out.append(f"UNKNOWN `Repays: {unit}` ({subject}) names no lane of {lane_decl.DECL_PATH}")
        elif row_of(rows, unit) is None:
            out.append(f"STALE `Repays: {unit}` ({subject}): {unit} has no row in {RED_LANES}, so it is not "
                       f"red on main and the claim repays nothing; take the trailer out of the message")
    for row in rows:
        unit = str(row.get("lane"))
        if unit in said:
            continue
        try:
            if not moved(unit):
                continue
            how = "moves it"
        except ValueError as err:
            how = f"may move it (whether it does could not be told: {err})"
        out.append(f"MOVES {unit} is red on main since {row.get('since')} (at tip {str(row.get('tip'))[:12]}, "
                   f"culprit Change-Id {row.get('culprit') or 'not named yet'}) and this landing {how} with no "
                   f"commit that says it repays it. Fix the unit and end the fixing commit's message with the "
                   f"trailer `Repays: {unit}` (COMMIT_FORMAT.md 3a); the files of its round come from "
                   f"`python3 scripts/lib/postsubmit.py culprit --lane {unit} --tip {row.get('tip')}`")
    return out


def _git(root: Path, *args: str) -> str:
    done = subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True, check=False)
    if done.returncode != 0:
        raise ValueError(f"git {' '.join(args)}: {done.stderr.strip()}")
    return done.stdout


def judge_range(root: Path, base: str, head: str, moved: Callable[[str], bool]) -> list[str]:
    """`judge` of the landing `head` on main's tip `base`, read from git; `moved` tells whether
    the landing moves a unit (`digest_moved` asks `lane_digest`)."""
    try:
        listed = _git(root, "ls-tree", "--name-only", base, "--", RED_LANES).strip()
        text = _git(root, "show", f"{base}:{RED_LANES}") if listed else None
        lanes_text = _git(root, "show", f"{head}:{lane_decl.DECL_PATH}")
        changed = [p for p in _git(root, "diff", "--name-only", "-z", base, head).split("\0") if p]
        messages = [m for m in _git(root, "log", "--format=%B%x00", f"{base}..{head}").split("\0") if m.strip()]
    except ValueError as err:
        return [f"READ the landing could not be read: {err}"]
    rows, problems = load(text)
    if problems:
        return [f"READ main's {RED_LANES} at {base[:12]} does not read: {'; '.join(problems)}"]
    lowers = False
    if SIZE_LEDGER in changed and set(changed) <= {RED_LANES, SIZE_LEDGER}:
        import size_ledger_gate  # noqa: E402  (its readers are heavy; only this landing needs them)
        try:
            lowers = size_ledger_gate.lowers_only(_git(root, "show", f"{base}:{SIZE_LEDGER}"),
                                                  _git(root, "show", f"{head}:{SIZE_LEDGER}"))
        except ValueError:
            lowers = False
    return judge(rows, changed, messages, set(lane_decl.ids(lanes_text)), moved, lowers)


def digest_moved(root: Path, base: str, head: str) -> Callable[[str], bool]:
    """Whether the landing `head` on `base` moves a unit, as `lane_digest` tells it (`told`, else
    the digests at both); a unit it cannot tell of is a ValueError."""
    import lane_digest  # noqa: PLC0415 -- only a landing judged on a red row asks for digests

    def moved(unit: str) -> bool:
        try:
            got = lane_digest.told(root, base, head, unit)
            if got is None:
                got = lane_digest.digest(root, base, unit) != lane_digest.digest(root, head, unit)
        except (lane_digest.DigestError, lane_digest.GitError, lane_digest.lane_graph.GraphError) as err:
            raise ValueError(str(err)) from err
        return got

    return moved


def run_judge(spec: str) -> int:
    base, sep, head = spec.partition("..")
    if not (base and sep and head):
        print("usage: red_lanes.py --judge BASE..HEAD", file=sys.stderr)
        return EXIT_USAGE
    refusals = judge_range(ROOT, base, head, digest_moved(ROOT, base, head))
    for line in refusals:
        print(f"red lanes gate REFUSED: {line}", file=sys.stderr)
    if not refusals:
        print(f"  red lanes gate: {spec} moves no red unit it does not repay, and claims no repay of a unit "
              f"that is not red")
    return EXIT_FAIL if refusals else EXIT_OK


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

    trailer = "fix(ci): Repair it\n\n- a bullet\n\nRepays: C1cs:shard-0-of-2\nChange-Id: I" + "c" * 40 + "\n"
    expect("a repay is read from the trailer paragraph alone",
           repays_of(trailer) == ["C1cs:shard-0-of-2"]
           and repays_of("fix: x\n\n- Repays: Z8\n") == [] and repays_of("Repays: Z8\n") == [],
           repays_of(trailer))
    red = [dict(good, lane="Z8")]

    def kinds_of(rows: list[dict], changed: list[str], messages: list[str], moves: set[str],
                 lowers: bool = False) -> list[str]:
        def moved(unit: str) -> bool:
            if unit.startswith("C1cs"):
                raise ValueError("no record")
            return unit in moves
        return [p.split(" ", 1)[0] for p in judge(rows, changed, messages, lanes, moved, lowers)]

    item = ["feat(x): y\n\n- z\n"]
    repaying = ["feat(x): y\n\n- z\n\nRepays: Z8\n"]
    # Red when a landing that moves a red unit passes without a repay, or one that does not move
    # it, or repays it, or changes the red file alone, is held.
    expect("no row holds nothing", kinds_of([], ["a.rs"], item, {"Z8"}) == [])
    expect("a landing that does not move a red unit passes", kinds_of(red, ["a.rs"], item, set()) == [])
    expect("a landing that moves a red unit and repays it passes", kinds_of(red, ["a.rs"], repaying, {"Z8"}) == [])
    expect("a landing that moves a red unit and does not repay it is refused",
           kinds_of(red, ["a.rs"], item, {"Z8"}) == ["MOVES"])
    expect("a landing whose move cannot be told is refused", kinds_of([good], ["a.rs"], item, set()) == ["MOVES"]
           and kinds_of([dict(good, lane="C1cs")], ["a.rs"], item, set()) == ["MOVES"])
    expect("a repay of a unit that is not red is a stale claim", kinds_of([], ["a.rs"], repaying, set()) == ["STALE"])
    expect("a repay of a lane that is not declared is refused",
           kinds_of(red, ["a.rs"], ["fix: y\n\n- z\n\nRepays: Q9\n"], {"Z8"}) == ["UNKNOWN", "MOVES"])
    expect("a landing that changes the red file alone is not held",
           kinds_of(red, [RED_LANES], item + ["fix: y\n\n- z\n\nRepays: Q9\n"], {"Z8"}) == [])
    # Red when the sheriff's lowering of the size ledger is held by a red unit it moves, or a
    # landing that changes the ledger otherwise, or beside other files, is let through.
    expect("a landing that only lowers the size ledger's ceilings, with the red rows or alone, is not held",
           kinds_of(red, [RED_LANES, SIZE_LEDGER], item, {"Z8"}, lowers=True) == []
           and kinds_of(red, [SIZE_LEDGER], item, {"Z8"}, lowers=True) == [])
    expect("a landing that changes the size ledger otherwise, or other files beside it, is judged",
           kinds_of(red, [SIZE_LEDGER], item, {"Z8"}) == ["MOVES"]
           and kinds_of(red, [SIZE_LEDGER, "a.rs"], item, {"Z8"}, lowers=True) == ["MOVES"])
    text_refused = judge(red, ["a.rs"], item, lanes, lambda unit: True)
    expect("a refusal names the unit, its culprit and the repay command",
           len(text_refused) == 1 and "Z8" in text_refused[0] and good["culprit"] in text_refused[0]
           and "Repays: Z8" in text_refused[0] and f"postsubmit.py culprit --lane Z8 --tip {good['tip']}" in text_refused[0],
           text_refused)

    with tempfile.TemporaryDirectory() as scratch:
        repo = Path(scratch)

        def git(*args: str) -> str:
            return _git(repo, "-c", "user.name=fixture", "-c", "user.email=fixture@invalid",
                        "-c", "commit.gpgsign=false", *args).strip()

        def commit(files: dict[str, str], message: str) -> str:
            for name, body in files.items():
                (repo / name).parent.mkdir(parents=True, exist_ok=True)
                (repo / name).write_text(body, encoding="utf-8")
            git("add", "-A")
            git("commit", "-q", "-m", message)
            return git("rev-parse", "HEAD")

        git("init", "-q")
        base = commit({lane_decl.DECL_PATH: '[[lane]]\nid = "Z8"\n', RED_LANES: closed(None, red[0]),
                       "a.rs": "1\n"}, "base")
        plain = commit({"a.rs": "2\n"}, item[0])
        paid = commit({"a.rs": "3\n"}, repaying[0])
        git("checkout", "-q", "--detach", base)
        reopened = commit({RED_LANES: opened(closed(None, red[0]), "Z8")}, "chore: reopen Z8")

        def ranged(head: str) -> list[str]:
            return [p.split(" ", 1)[0] for p in judge_range(repo, base, head, lambda unit: unit == "Z8")]

        # Red when the range is not read from git as `judge` reads it: main's rows at the base, the
        # trailers of every commit of the range, and the paths it changes.
        expect("a landing read from git is judged by main's rows at its base",
               [ranged(plain), ranged(paid), ranged(reopened)] == [["MOVES"], [], []],
               [ranged(plain), ranged(paid), ranged(reopened)])

    print(f"red lanes gate selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return run_check()
    if len(argv) == 2 and argv[0] == "--judge":
        return run_judge(argv[1])
    print("usage: red_lanes.py --check | --selftest | --judge BASE..HEAD", file=sys.stderr)
    return EXIT_USAGE


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
