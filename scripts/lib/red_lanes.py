#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3353 (no register item) -- the lanes red on main, `deploy/red-lanes.json`, and its gate.

The citation is the round that first kept verification receipts, which a row names by the tip
whose record holds its failure (`scripts/lib/postsubmit.py`); the register item of the
postsubmit tier lives in the operator's notes, which have no store id.

## What a row is

A unit red on main is a row here: one hosted CI judged red (`source: hosted`, landed by the red
sheriff, `scripts/lib/red_life.py --sheriff --land`), or one the
fleet's postsubmit tier confirmed red (two failures at one digest, `postsubmit.py`, "Flakes"),
written by the clone that runs that tier for main (`git config wz.postsubmit-sheriff true`). Its
life, from the run that saw it to the run that saw it go, is docs/design/red-lifecycle.md. While
the row stands, a landing may say it repays the unit (`Repays: <unit>`); a row of a test case also
closes the queue to an item that moves the unit and does not say so (pre-push gate 0t, MOVES). A
row of a lane, a part or a hosted job closes nothing: such a unit is moved by most landings, so
holding them would close the whole queue (red-lifecycle.md 5). The row goes when a run observes the
unit pass at a later commit, and only then: a repay's claim does not reopen it, a green verdict
does. A flaky or quarantined unit is no row (`deploy/quarantine.json`).

The file is tracked, so what is closed is a function of main's tree: the judge reads it from the
tree it merged, every session reads it from its own checkout, and its history is the record of
each closing and reopening.

## The file

    {
      "about": "...",
      "rows": [
        {
          "lane":    "C1co",          the unit: a lane of scripts/lib/lanes.toml, a part of one
                                      ("C1cs:shard-0-of-2"), a hosted job that runs no lane step
                                      ("job:pico-dll-windows"), a form a landing compiles
                                      ("form:<package>.<crc>", `leg_forms.Form.unit_id`), or a
                                      test case ("<unit> :: <package>|<target>|<test path>",
                                      `TEST_CASE`)
          "digest":  "<64 hex>",      D(L, tip), the digest it failed at
          "tip":     "<40 hex>",      the first tip of main it failed at: the landing the
                                      culprit search named, else the tip judged red
          "culprit": "I<40 hex>",     the Change-Id of the landing that turned it red, or null
                                      while the search has named none
          "since":   "YYYY-MM-DD",    the day the row was written
          "note":    "..."            optional
          "owner":   "..."            optional: who repays it (a lane, a session)
          "source":  "hosted"         optional: "hosted", "postsubmit" or "land" (a form compiled
                                      right after its landing, `red_life.py --forms`), who
                                      judged it red
          "evidence": {               optional: where it was seen red first
            "run": 123, "job": "...", "unit": "<hosted unit id>", "line": "<first failing line>",
            "tests": ["<package>|<target>|<test path>", ...]   the tests its leg failed (test_legs FAILED)
            "legs": ["<leg>", ...]      the legs of a part of a lane parted by its legs that
                                        its ledger failed (runci_plan.failed_legs)
          }
        }
      ],
      "sheriff": {                    optional, only while the hosted runs cannot be read
        "unread": "...", "since": "YYYY-MM-DD"
      },
      "owners": {                     optional: who owns a red the sheriff opens, by area
        "<unit>" | "<lane>" | "<prefix>*" | "*": "<owner>"
      }
    }

## Owners

A row the sheriff opens takes its owner from `owners` (`owner_for`): the row's unit, then its lane,
then the longest `<prefix>*` its unit starts with, then `*`. So no red waits for someone to name
its owner: the coordinator writes the areas once, and `red_life.py --own` still names another
owner for one row. A row of a form compiled after its landing is owned by the landing's item.

## --judge BASE..HEAD (pre-push gate 0t)

A landing is HEAD on main's tip BASE, judged on main's rows at BASE. Each is a refusal:

  MOVES      a test case with a row whose key the landing moves, when no commit of BASE..HEAD
             carries `Repays: <unit>` (COMMIT_FORMAT.md 3a); a row of a lane, a part or a job
             holds no landing
  UNMOVED    a `Repays: <unit>` of a red unit the landing does not move (`lane_digest.told`, else
             the two digests; a job unit by any change; every unit by a change of a workflow): it
             cannot change the unit's verdict, and the next run would judge it at the key it failed
             at (red-lifecycle.md 6); a move that cannot be told refuses nothing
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
  LANE       a row whose lane is not one of scripts/lib/lanes.toml (a form's row names a form)
  OWNERS     an owners table that is not an object of non-empty owners by unit, lane or pattern
  JOB        a row of a hosted job that no hosted workflow defines as a job unit, or that two
             of them define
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

## --merge BASE OURS THEIRS (the landing queue's merge driver)

The file is merged row by row (`merge_texts`), as `[land.merge.red-lanes]` of bx.toml asks: an
item that names an owner and the sheriff's item that opens or closes rows meet in this file as a
text conflict though no row conflicts. A field both sides changed differently refuses, and the item
is returned as a conflict.

Modes (one required): --check, --selftest, --judge BASE..HEAD, --merge BASE OURS THEIRS.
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
import test_legs  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
RED_LANES = "deploy/red-lanes.json"
SIZE_LEDGER = "deploy/size_ledger.json"
ABOUT = ("The units red on main until a run sees them go: hosted CI's, landed by the red sheriff "
         "(scripts/lib/red_life.py --sheriff --land), and the postsubmit tier's, written by its "
         "sheriff's clone; a test case's row closes the landing queue to the items that move it. "
         "Held by scripts/lib/red_lanes.py --check (Layer C0); read by pre-push gate 0t from the "
         "merged tree; life and states in docs/design/red-lifecycle.md.")
REQUIRED = ("lane", "digest", "tip", "culprit", "since")
OPTIONAL = ("note", "owner", "source", "evidence")
SOURCES = ("hosted", "postsubmit", "land")
EVIDENCE = {"run": int, "job": str, "unit": str, "line": str, "tests": list, "legs": list}
#: The most failed tests a row's evidence names.
TESTS_MAX = 20
#: The most failed legs a row's evidence names: a part of a lane parted by its legs holds a gate and
#: the legs it leans on (runci_plan.leg_parts), seventeen at most when this was written.
LEGS_MAX = 20
#: A leg's name as a leg ledger takes it (`_runci_leg`, scripts/run-ci.sh).
LEG_NAME = r"[a-z0-9][a-z0-9._-]*"
#: The prefix of a hosted job unit's id: a job that runs no lane step (lane_verdicts.py, "Units").
JOB = "job"
#: The prefix of a form's unit id: a form a landing compiles (`leg_forms.FORM_UNIT`).
FORM = "form"
#: A form's unit id: the package and the CRC of its command.
FORM_ID = re.compile(r"^form:[A-Za-z0-9_.-]+\.[0-9a-f]{8}$")
#: An owners table's key: a unit, a lane, `<prefix>*`, or `*`.
OWNER_KEY = re.compile(r"^(\*|[A-Za-z0-9_.-]+(:[A-Za-z0-9_.-]+)?\*?)$")
#: A test case: `<unit> :: <name>`, the unit that runs it (a lane, or a part of one) and the test's
#: name as a test leg records it (test_legs.py: `<package>|<target>|<test path>`, the target as
#: cargo prints it, `doc`, or `<stem>|bin` with the stem in the package's place), the separator
#: deploy/test-sets puts between a leg and a name (`test_legs.SEP`; docs/design/test-fixtures.md E,
#: docs/design/red-lifecycle.md 10). A unit name has no space (`runci_plan.UNIT_NAME`), so an id is
#: a test case when it holds the separator. The name is taken as a leg wrote it, never built here.
#: Only a test case's row closes the queue (MOVES).
TEST_NAME = r"[^|\s]+\|[^|\s]+\|\S(?:.*\S)?"
TEST_CASE = re.compile(r"^(?P<unit>[A-Za-z0-9_.-]+(?::[A-Za-z0-9_.-]+)?)" + re.escape(test_legs.SEP)
                       + r"(?P<name>" + TEST_NAME + r")$")

EXIT_OK, EXIT_FAIL, EXIT_USAGE = 0, 1, 2

DIGEST = re.compile(r"^[0-9a-f]{64}$")
COMMIT = re.compile(r"^[0-9a-f]{40}$")
CHANGE_ID = re.compile(r"^I[0-9a-f]{40}$")
DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
#: A field one copy of a row does not have, in a merge.
_ABSENT = object()
UNIT = re.compile(r"^[A-Za-z0-9_.-]+(:[A-Za-z0-9_.-]+)?$")
#: The workflow files a hosted unit is moved by, whatever it reads (its job's definition is in K).
WORKFLOWS = ".github/workflows/"
#: The trailer by which a commit says it repays a red unit (COMMIT_FORMAT.md 3a): a unit, or a
#: test case of one (`TEST_CASE`).
REPAYS = re.compile(r"^Repays: ([A-Za-z0-9_.-]+(?::[A-Za-z0-9_.-]+)?(?:" + re.escape(test_legs.SEP)
                    + r"\S(?:.*\S)?)?)$")


def is_test_case(unit: str) -> bool:
    """Whether a row's unit is a test case: a unit name has no space (`TEST_CASE`)."""
    return test_legs.SEP in unit


def lane_of(unit: str) -> str:
    """The lane a unit belongs to: a part's, a test case's unit's; `JOB` for a hosted job."""
    return unit.split(test_legs.SEP, 1)[0].split(":", 1)[0]


def check_row(i: int, row, lane_ids: set[str], job_ids: dict[str, list[str]] | None = None) -> list[str]:
    """The problems of one row; `job_ids` maps each hosted job unit's id to the workflows that
    define it (None: a job row is not checked against the workflows)."""
    if not isinstance(row, dict):
        return [f"FIELD row #{i + 1}: not an object"]
    tag = f"row #{i + 1} ({row.get('lane')})"
    out = [f"FIELD {tag}: `{key}` is missing" for key in REQUIRED if key not in row]
    out += [f"FIELD {tag}: `{key}` is not a field this file knows"
            for key in row if key not in REQUIRED and key not in OPTIONAL]
    lane = row.get("lane")
    if not isinstance(lane, str) or not (TEST_CASE.match(lane) if is_test_case(lane) else UNIT.match(lane)):
        out.append(f"FIELD {tag}: `lane` is a unit id: a lane, `lane:part`, `job:<job>` or a test case "
                   f"`<unit> :: <package>|<target>|<test path>`")
    elif lane_of(lane) == FORM:
        if is_test_case(lane) or not FORM_ID.match(lane):
            out.append(f"FIELD {tag}: a form's unit is `form:<package>.<crc of its command>`")
    elif lane_of(lane) == JOB and not is_test_case(lane):
        job = lane.split(":", 1)[1] if ":" in lane else ""
        defined = (job_ids or {}).get(job, [])
        if job_ids is not None and len(defined) != 1:
            out.append(f"JOB {tag}: {job or '(none)'} is "
                       + (f"a job unit of {len(defined)} workflows ({', '.join(defined)})" if defined
                          else "no job unit of a hosted workflow"))
    elif lane_of(lane) not in lane_ids:
        out.append(f"LANE {tag}: {lane_of(lane)} is not a lane of {lane_decl.DECL_PATH}")
    if "owner" in row and not (isinstance(row["owner"], str) and row["owner"].strip()):
        out.append(f"FIELD {tag}: `owner` is empty")
    if "source" in row and row["source"] not in SOURCES:
        out.append(f"FIELD {tag}: `source` is one of {', '.join(SOURCES)}")
    if "evidence" in row:
        seen = row["evidence"]
        if not isinstance(seen, dict) or not {"run", "job"} <= set(seen) or not set(seen) <= set(EVIDENCE) \
                or any(type(seen[k]) is not EVIDENCE[k] for k in seen) \
                or ("tests" in seen and not (0 < len(seen["tests"]) <= TESTS_MAX and all(
                    isinstance(t, str) and re.fullmatch(TEST_NAME, t) for t in seen["tests"]))) \
                or ("legs" in seen and not (0 < len(seen["legs"]) <= LEGS_MAX and all(
                    isinstance(g, str) and re.fullmatch(LEG_NAME, g) for g in seen["legs"]))):
            out.append(f"FIELD {tag}: `evidence` is {{run (a number), job, and optionally unit, line, tests "
                       f"(1 to {TESTS_MAX} names a test leg writes) and legs (1 to {LEGS_MAX} ledger leg names)}}")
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


def check(doc, lane_ids: set[str], job_ids: dict[str, list[str]] | None = None) -> list[str]:
    if not isinstance(doc, dict) or not isinstance(doc.get("rows"), list):
        return [f"FIELD {RED_LANES}: an object with a `rows` list"]
    problems = [f"FIELD {RED_LANES}: `{k}` is not a field this file knows" for k in doc
                if k not in ("about", "rows", "sheriff", "owners")]
    owners = doc.get("owners")
    if "owners" in doc and not (isinstance(owners, dict) and all(
            isinstance(k, str) and OWNER_KEY.match(k) and isinstance(v, str) and v.strip()
            for k, v in owners.items())):
        problems.append(f"OWNERS {RED_LANES}: `owners` is {{a unit, a lane, `<prefix>*` or `*`: a non-empty owner}}")
    note = doc.get("sheriff")
    if "sheriff" in doc and not (isinstance(note, dict) and set(note) == {"unread", "since"}
                                 and isinstance(note["unread"], str) and note["unread"].strip()
                                 and isinstance(note["since"], str) and DATE.match(note["since"])):
        problems.append(f"FIELD {RED_LANES}: `sheriff` is {{unread (why), since (an ISO date)}}")
    seen: dict[str, int] = {}
    for i, row in enumerate(doc["rows"]):
        problems += check_row(i, row, lane_ids, job_ids)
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


def sheriff_of(text: str | None) -> dict | None:
    """The sheriff's note of the file (why the hosted runs could not be read, since when), or None."""
    try:
        doc = json.loads(text) if text else {}
    except ValueError:
        return None
    note = doc.get("sheriff") if isinstance(doc, dict) else None
    return dict(note) if isinstance(note, dict) else None


def owners_of(text: str | None) -> dict[str, str]:
    """The file's owners table (`## Owners`), or {} when it has none or does not read."""
    try:
        doc = json.loads(text) if text else {}
    except ValueError:
        return {}
    owners = doc.get("owners") if isinstance(doc, dict) else None
    return {str(k): str(v) for k, v in owners.items()} if isinstance(owners, dict) else {}


def owner_for(owners: dict[str, str], unit: str) -> str | None:
    """Who owns a red of `unit` by the table: the unit, its lane, the longest `<prefix>*` it
    starts with, then `*`; None when the table names none."""
    for key in (unit, lane_of(unit)):
        if key in owners:
            return owners[key]
    prefixes = sorted((k for k in owners if k.endswith("*") and k != "*" and unit.startswith(k[:-1])),
                      key=len, reverse=True)
    if prefixes:
        return owners[prefixes[0]]
    return owners.get("*")


def _text(rows: list[dict], note: dict | None = None, owners: dict[str, str] | None = None) -> str:
    doc: dict = {"about": ABOUT, "rows": sorted(rows, key=lambda r: str(r.get("lane")))}
    if note:
        doc["sheriff"] = note
    if owners:
        doc["owners"] = dict(sorted(owners.items()))
    return json.dumps(doc, indent=2) + "\n"


def with_sheriff(text: str | None, unread: str | None, day: str) -> str:
    """The file with the sheriff's note: `unread` why the hosted runs could not be read today
    (`day`), keeping the day an earlier note began; None removes the note (a reading succeeded).
    ValueError when the file does not read."""
    rows, problems = load(text)
    if problems:
        raise ValueError("; ".join(problems))
    held = sheriff_of(text)
    note = {"unread": unread, "since": (held or {}).get("since") or day} if unread else None
    return _text(rows, note, owners_of(text))


def closed(text: str | None, row: dict) -> str:
    """The file `text` (None: no file) with `row` as its unit's row, replacing one it had.
    ValueError when the file does not read, or the row is not one this file holds."""
    rows, problems = load(text)
    problems += check_row(0, row, {lane_of(str(row.get("lane")))})
    if problems:
        raise ValueError("; ".join(problems))
    return _text([r for r in rows if r.get("lane") != row["lane"]] + [dict(row)], sheriff_of(text), owners_of(text))


def opened(text: str | None, unit_id: str) -> str:
    """The file `text` without the row of `unit_id` (the same rows when it has none).
    ValueError when the file does not read."""
    rows, problems = load(text)
    if problems:
        raise ValueError("; ".join(problems))
    return _text([r for r in rows if r.get("lane") != unit_id], sheriff_of(text), owners_of(text))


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
    workflow_moved = any(p.startswith(WORKFLOWS) for p in changed)
    for unit, subject in said.items():
        if lane_of(unit) not in (JOB, FORM) and lane_of(unit) not in lane_ids:
            out.append(f"UNKNOWN `Repays: {unit}` ({subject}) names no lane of {lane_decl.DECL_PATH}")
        elif row_of(rows, unit) is None:
            out.append(f"STALE `Repays: {unit}` ({subject}): {unit} has no row in {RED_LANES}, so it is not "
                       f"red on main and the claim repays nothing; take the trailer out of the message")
        elif not workflow_moved and not (lane_of(unit) in (JOB, FORM) and not is_test_case(unit) and changed):
            try:
                unmoved = not moved(unit)
            except ValueError:
                unmoved = False
            if unmoved:
                out.append(f"UNMOVED `Repays: {unit}` ({subject}): the landing moves nothing {unit} reads, so "
                           f"the next run judges it at the inputs it failed at, and a pass there would be a "
                           f"retry, not a repair (docs/design/red-lifecycle.md 6); repair what it reads, or "
                           f"take the trailer out")
    for row in rows:
        unit = str(row.get("lane"))
        if unit in said or not is_test_case(unit):
            continue
        try:
            if not moved(unit):
                continue
            how = "moves it"
        except ValueError as err:
            how = f"may move it (whether it does could not be told: {err})"
        out.append(f"MOVES {unit} is red on main since {row.get('since')} (at tip {str(row.get('tip'))[:12]}, "
                   f"culprit Change-Id {row.get('culprit') or 'not named yet'}) and this landing {how} with no "
                   f"commit that says it repays it. Fix the test and end the fixing commit's message with the "
                   f"trailer `Repays: {unit}` (COMMIT_FORMAT.md 3a)")
    return out


def _three(base, ours, theirs, where: str):
    """One value merged three ways: the side that changed it; ValueError when both changed it
    differently."""
    if ours == theirs or theirs == base:
        return ours
    if ours == base:
        return theirs
    raise ValueError(f"{where} was changed differently on both sides")


def merge_texts(base: str | None, ours: str | None, theirs: str | None) -> str:
    """The file three copies merge to, row by row (a row is its unit's): a row one side wrote,
    changed or removed is that side's; a row both sides changed is merged field by field, and a
    field both changed differently refuses (ValueError); a row one side removed and the other
    changed is removed, since a removed row is a red closed, and nothing of a closed red is kept.
    The sheriff's note is the side's that changed it, or ours when both did: the sheriff's next
    reading writes it again. The owners table is merged key by key, as a row's fields are."""
    sides = []
    for which, text in (("the ancestor's", base), ("our", ours), ("their", theirs)):
        rows, problems = load(text)
        if problems:
            raise ValueError(f"{which} copy: {'; '.join(problems)}")
        sides.append({str(r.get("lane")): r for r in rows})
    b, o, t = sides
    out: list[dict] = []
    for unit in sorted(set(b) | set(o) | set(t)):
        rb, ro, rt = b.get(unit), o.get(unit), t.get(unit)
        if ro is None or rt is None:
            # Added on one side, or removed on one side (closed, whatever the other changed).
            if rb is None and (ro or rt) is not None:
                out.append(ro if ro is not None else rt)
            continue
        row: dict = {}
        for key in sorted(set(rb or {}) | set(ro) | set(rt), key=lambda k: (k not in REQUIRED, k)):
            value = _three((rb or {}).get(key, _ABSENT), ro.get(key, _ABSENT), rt.get(key, _ABSENT),
                           f"the `{key}` of {unit}'s row")
            if value is not _ABSENT:
                row[key] = value
        out.append(row)
    nb, no, nt = sheriff_of(base), sheriff_of(ours), sheriff_of(theirs)
    note = no if no == nt or nt == nb else nt if no == nb else no
    ob, oo, ot = owners_of(base), owners_of(ours), owners_of(theirs)
    owners: dict[str, str] = {}
    for key in sorted(set(ob) | set(oo) | set(ot)):
        value = _three(ob.get(key, _ABSENT), oo.get(key, _ABSENT), ot.get(key, _ABSENT), f"the owner of {key}")
        if value is not _ABSENT:
            owners[key] = value
    return _text(out, note, owners)


def git_text_merge(base: Path, ours: Path, theirs: Path, marker_size: int) -> None:
    """git's text merge of the three copies, written into `ours` with its conflict markers."""
    subprocess.run(["git", "merge-file", "-q", f"--marker-size={marker_size}", "-L", f"{RED_LANES} (ours)",
                    "-L", f"{RED_LANES} (ancestor)", "-L", f"{RED_LANES} (theirs)", str(ours), str(base),
                    str(theirs)], check=False, capture_output=True)


def merge_files(base: Path, ours: Path, theirs: Path, marker_size: int = 7,
                text_merge: Callable[[Path, Path, Path, int], None] = git_text_merge) -> tuple[int, str | None]:
    """A git merge driver's work (`--merge`): the merge written into `ours` and 0, or git's text
    merge of the three copies written there (`text_merge`) and 1 with why the rows do not merge."""
    try:
        texts = [p.read_text(encoding="utf-8") if p.is_file() and p.stat().st_size else None
                 for p in (base, ours, theirs)]
        merged = merge_texts(*texts)
    except (ValueError, OSError, UnicodeDecodeError) as err:
        text_merge(base, ours, theirs, marker_size)
        return 1, f"the rows of {RED_LANES} do not merge, so it is left as git's text merge: {err}"
    # Bytes, so no platform turns the file's line ends into its own.
    ours.write_bytes(merged.encode("utf-8"))
    return 0, None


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


def hosted_jobs(root: Path) -> dict[str, list[str]]:
    """Each hosted job unit's job id (a job that runs no lane step, `lane_verdicts.units`) with the
    workflows that define it."""
    import lane_verdicts  # noqa: PLC0415 -- the workflows are read only to check a job row

    out: dict[str, list[str]] = {}
    for workflow, doc in sorted(lane_verdicts.load_docs(root).items()):
        for job in sorted({u.job for u in lane_verdicts.units(workflow, doc) if not u.lane}):
            out.setdefault(job, []).append(workflow)
    return out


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
    problems = check(doc, lane_ids, hosted_jobs(ROOT))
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
    expect("an unknown field is refused", kinds(dict(good, keeper="x")) == ["FIELD"])
    seen = {"run": 48530782076, "job": "validate (Layers A + C0)", "unit": "validate/A4", "line": "[A4-3] x",
            "tests": ["wz-x|src/lib.rs|a::two", "leaf|doc|src/lib.rs - f (line 3)"]}
    hosted = dict(good, owner="reds-1210", source="hosted", evidence=seen)
    # Red when a hosted row's owner, source or evidence is not read, or a malformed one is.
    expect("a hosted row with its owner, source and evidence holds", kinds(hosted) == [], check({"rows": [hosted]}, lanes))
    # Red when the legs a part failed are refused in its row's evidence, or a malformed list of them
    # is read: none, a name no ledger leg can have, or more than a row keeps.
    part_row = dict(hosted, lane="C1cs:shard-0-of-2", evidence=dict(seen, legs=["a.check", "b_2-x"]))
    expect("a part's row may name the legs it failed", kinds(part_row) == [], check({"rows": [part_row]}, lanes))
    for bad in ([], ["Bad"], ["a b"], [3], ["a"] * (LEGS_MAX + 1)):
        expect(f"evidence legs {bad!r:.40} are refused", kinds(dict(part_row, evidence=dict(seen, legs=bad))) == ["FIELD"],
               kinds(dict(part_row, evidence=dict(seen, legs=bad))))
    for key, bad in (("owner", ""), ("source", "night"), ("evidence", {"run": "48530782076", "job": "j"}),
                     ("evidence", {"run": 1, "job": "j", "colour": "red"}), ("evidence", {"job": "j"}),
                     ("evidence", dict(seen, tests=[])), ("evidence", dict(seen, tests=["a::two"])),
                     ("evidence", dict(seen, tests=["p|t|x"] * (TESTS_MAX + 1)))):
        expect(f"a malformed {key} is refused", kinds(dict(hosted, **{key: bad})) == ["FIELD"],
               kinds(dict(hosted, **{key: bad})))
    jobs = {"pico-dll-windows": ["platform.yml"], "twice": ["ci.yml", "nightly.yml"]}

    def job_kinds(unit: str) -> list[str]:
        return sorted({p.split(" ", 1)[0] for p in check({"rows": [dict(good, lane=unit)]}, lanes, jobs)})

    # Red when a hosted job's row is refused, or one no workflow (or two) defines is let through.
    expect("a row of a hosted job unit holds", job_kinds("job:pico-dll-windows") == [], job_kinds("job:pico-dll-windows"))
    expect("a row of a job no workflow defines, or two do, is refused",
           job_kinds("job:gone") == ["JOB"] and job_kinds("job:twice") == ["JOB"],
           (job_kinds("job:gone"), job_kinds("job:twice")))
    case = "Z8 :: wz-session-core|src/lib.rs|retry::tests::backoff_doubles"
    doc_case = "C1cs:leaf-file :: leaf|doc|src/lib.rs - files::t (line 12)"
    # Red when a test case's row is not read as one, or one of an undeclared lane is let through.
    expect("a row of a test case holds, a doc test's and a direct binary's too, told by the separator",
           job_kinds(case) == [] and job_kinds(doc_case) == [] and job_kinds("Z8 :: wz_tap|bin|live::a") == []
           and job_kinds("C1cs:leaf-file :: leaf|tests/it/main.rs|files::t::t0") == []
           and is_test_case(case) and not is_test_case("C1cs:shard-0-of-2") and not is_test_case("job:x")
           and lane_of(doc_case) == "C1cs", (job_kinds(case), job_kinds(doc_case)))
    expect("a test case of an undeclared lane, a name of fewer than three parts, or a target path with "
           "a '/' but no separator, is refused",
           job_kinds("Q9 :: p|src/lib.rs|t") == ["LANE"] and job_kinds("Z8 :: p|t") == ["FIELD"]
           and job_kinds("Z8/p/lib/t") == ["FIELD"],
           (job_kinds("Q9 :: p|src/lib.rs|t"), job_kinds("Z8 :: p|t"), job_kinds("Z8/p/lib/t")))
    # Red when the sheriff's note is lost by a write, or a malformed one is let through.
    noted = with_sheriff(closed(None, good), "gh: HTTP 401", "2026-12-10")
    expect("the sheriff's note is kept by every write and removed by a reading",
           sheriff_of(closed(noted, dict(good, lane="Z8"))) == {"unread": "gh: HTTP 401", "since": "2026-12-10"}
           and sheriff_of(opened(noted, "Z8")) is not None
           and sheriff_of(with_sheriff(noted, None, "2026-12-11")) is None
           and check(json.loads(noted), lanes) == [], noted)
    expect("an unread note keeps the day it began",
           sheriff_of(with_sheriff(noted, "gh: HTTP 502", "2026-12-12")) == {"unread": "gh: HTTP 502",
                                                                            "since": "2026-12-10"})
    expect("a malformed sheriff note is refused",
           [p.split(" ", 1)[0] for p in check({"rows": [], "sheriff": {"unread": ""}}, lanes)] == ["FIELD"])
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

    # Red when a merge loses a row one side wrote, keeps a row one side closed, or lets two
    # different owners through.
    base_t = closed(None, good)
    owner_t = closed(base_t, dict(good, owner="reds-1210"))
    sheriff_t = closed(base_t, dict(good, lane="Z8"))
    merged_rows, _ = load(merge_texts(base_t, owner_t, sheriff_t))
    expect("an owner one side named and a row the other opened both land",
           row_of(merged_rows, good["lane"]).get("owner") == "reds-1210" and row_of(merged_rows, "Z8") is not None,
           merged_rows)
    merged_rows, _ = load(merge_texts(base_t, owner_t, opened(base_t, good["lane"])))
    expect("a row one side closed is closed, though the other named its owner",
           row_of(merged_rows, good["lane"]) is None, merged_rows)
    try:
        merge_texts(base_t, owner_t, closed(base_t, dict(good, owner="other")))
        expect("two owners of one row refuse", False)
    except ValueError as err:
        expect("two owners of one row refuse", "owner" in str(err), err)
    noted_t = with_sheriff(base_t, "gh: HTTP 401", "2026-12-10")
    expect("the sheriff's note is the side's that changed it",
           sheriff_of(merge_texts(base_t, owner_t, noted_t)) == {"unread": "gh: HTTP 401", "since": "2026-12-10"}
           and sheriff_of(merge_texts(noted_t, noted_t, with_sheriff(noted_t, None, "2026-12-11"))) is None)
    with tempfile.TemporaryDirectory() as scratch:
        o_p, a_p, b_p = (Path(scratch) / n for n in ("o", "a", "b"))
        o_p.write_text(base_t, encoding="utf-8")
        a_p.write_text(owner_t, encoding="utf-8")
        b_p.write_text(sheriff_t, encoding="utf-8")
        rc, why = merge_files(o_p, a_p, b_p)
        expect("the driver writes the merge into ours",
               rc == 0 and why is None and row_of(load(a_p.read_text(encoding="utf-8"))[0], "Z8") is not None)
        b_p.write_text("{", encoding="utf-8")
        rc, why = merge_files(o_p, a_p, b_p, 9)
        expect("a copy that does not read refuses and leaves git's text merge, its markers as long as asked",
               rc == 1 and bool(why) and "<" * 9 + " " in a_p.read_text(encoding="utf-8"), (why, a_p.read_text()))

    trailer = ("fix(ci): Repair it\n\n- a bullet\n\nRepays: C1cs:shard-0-of-2\nRepays: " + case + "\nChange-Id: I"
               + "c" * 40 + "\n")
    expect("a repay is read from the trailer paragraph alone, a test case's too",
           repays_of(trailer) == ["C1cs:shard-0-of-2", case]
           and repays_of("x\n\nRepays: " + doc_case + "\n") == [doc_case]
           and repays_of("fix: x\n\n- Repays: Z8\n") == [] and repays_of("Repays: Z8\n") == [],
           repays_of(trailer))
    red = [dict(good, lane=case)]
    lane_red = [dict(good, lane="Z8")]

    def kinds_of(rows: list[dict], changed: list[str], messages: list[str], moves: set[str],
                 lowers: bool = False) -> list[str]:
        def moved(unit: str) -> bool:
            if unit.startswith("C1cs"):
                raise ValueError("no record")
            return unit in moves
        return [p.split(" ", 1)[0] for p in judge(rows, changed, messages, lanes, moved, lowers)]

    item = ["feat(x): y\n\n- z\n"]
    repaying = [f"feat(x): y\n\n- z\n\nRepays: {case}\n"]
    # Red when a landing that moves a red test case passes without a repay, or one that does not
    # move it, or repays it, or changes the red file alone, is held.
    expect("no row holds nothing", kinds_of([], ["a.rs"], item, {case}) == [])
    expect("a landing that does not move a red test case passes", kinds_of(red, ["a.rs"], item, set()) == [])
    expect("a landing that moves a red test case and repays it passes",
           kinds_of(red, ["a.rs"], repaying, {case}) == [])
    expect("a landing that moves a red test case and does not repay it is refused",
           kinds_of(red, ["a.rs"], item, {case}) == ["MOVES"])
    expect("a landing whose move of a red test case cannot be told is refused",
           kinds_of([dict(good, lane="C1cs:p :: x|src/lib.rs|t")], ["a.rs"], item, set()) == ["MOVES"])
    # Red when a lane's, a part's or a job's row holds a landing that moves it (red-lifecycle.md 5).
    expect("a row of a lane, a part or a job holds no landing that moves it",
           kinds_of(lane_red, ["a.rs"], item, {"Z8"}) == [] and kinds_of([good], ["a.rs"], item, set()) == []
           and kinds_of([dict(good, lane="job:w")], ["a.rs"], item, {"job:w"}) == [])
    expect("a repay of a unit that is not red is a stale claim", kinds_of([], ["a.rs"], repaying, set()) == ["STALE"])
    expect("a repay of a lane that is not declared is refused",
           kinds_of(red, ["a.rs"], ["fix: y\n\n- z\n\nRepays: Q9\n"], {case}) == ["UNKNOWN", "MOVES"])
    expect("a landing that changes the red file alone is not held",
           kinds_of(red, [RED_LANES], item + ["fix: y\n\n- z\n\nRepays: Q9\n"], {case}) == [])
    lane_repay = ["fix(x): y\n\n- z\n\nRepays: Z8\n"]
    # Red when a repay that moves nothing of its unit lands, or one that moves it is held.
    expect("a repay of a red unit the landing does not move is refused",
           kinds_of(lane_red, ["a.rs"], lane_repay, set()) == ["UNMOVED"]
           and kinds_of(red, ["a.rs"], repaying, set()) == ["UNMOVED"])
    expect("a repay of a red unit the landing moves lands, and so does one whose move cannot be told",
           kinds_of(lane_red, ["a.rs"], lane_repay, {"Z8"}) == []
           and kinds_of([good], ["a.rs"], ["fix: y\n\n- z\n\nRepays: C1cs:shard-0-of-2\n"], set()) == [])
    expect("a change of a workflow moves every hosted unit, and any change moves a job unit",
           kinds_of(lane_red, [WORKFLOWS + "ci.yml"], lane_repay, set()) == []
           and kinds_of([dict(good, lane="job:w")], ["a.rs"], ["fix: y\n\n- z\n\nRepays: job:w\n"], set()) == [])
    # Red when the sheriff's lowering of the size ledger is held by a red unit it moves, or a
    # landing that changes the ledger otherwise, or beside other files, is let through.
    expect("a landing that only lowers the size ledger's ceilings, with the red rows or alone, is not held",
           kinds_of(red, [RED_LANES, SIZE_LEDGER], item, {"Z8"}, lowers=True) == []
           and kinds_of(red, [SIZE_LEDGER], item, {"Z8"}, lowers=True) == [])
    expect("a landing that changes the size ledger otherwise, or other files beside it, is judged",
           kinds_of(red, [SIZE_LEDGER], item, {case}) == ["MOVES"]
           and kinds_of(red, [SIZE_LEDGER, "a.rs"], item, {case}, lowers=True) == ["MOVES"])
    text_refused = judge(red, ["a.rs"], item, lanes, lambda unit: True)
    expect("a refusal names the unit, its culprit and the trailer that repays it",
           len(text_refused) == 1 and case in text_refused[0] and good["culprit"] in text_refused[0]
           and f"Repays: {case}" in text_refused[0], text_refused)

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
        reopened = commit({RED_LANES: opened(closed(None, red[0]), case)}, "chore: reopen the test case")

        def ranged(head: str) -> list[str]:
            return [p.split(" ", 1)[0] for p in judge_range(repo, base, head, lambda unit: unit == case)]

        # Red when the range is not read from git as `judge` reads it: main's rows at the base, the
        # trailers of every commit of the range, and the paths it changes.
        expect("a landing read from git is judged by main's rows at its base",
               [ranged(plain), ranged(paid), ranged(reopened)] == [["MOVES"], [], []],
               [ranged(plain), ranged(paid), ranged(reopened)])

    # A form a landing compiles is a unit of its own: its row holds by its id alone, a malformed id is
    # refused, and a `Repays:` of it is moved by any change, as a hosted job's is. Red when a form's
    # row is read as a lane's, or its repay as an unknown lane's.
    form_row = dict(good, lane="form:wz-capi-coop.0a1b2c3d", source="land", owner="the item of 8ebb4494af")
    expect("a form's row holds", kinds(form_row) == [], check({"rows": [form_row]}, lanes))
    for bad in ("form:wz-capi-coop", "form:wz-capi-coop.0A1B2C3D", "form:x.0a1b2c3"):
        expect(f"a form's unit {bad!r} is refused", kinds(dict(form_row, lane=bad)) == ["FIELD"],
               kinds(dict(form_row, lane=bad)))
    form_repay = [f"fix(capi-coop): Compile the pipeline form\n\nRepays: {form_row['lane']}\n"]
    expect("a repay of a red form by a change is no refusal",
           judge([form_row], ["crates/wz-capi-coop/src/lib.rs"], form_repay, lanes, lambda unit: False) == [],
           judge([form_row], ["crates/wz-capi-coop/src/lib.rs"], form_repay, lanes, lambda unit: False))

    # The owners table: a unit, its lane, the longest pattern, then the default. Red when a red the
    # sheriff opens could be owned by a shorter pattern than one the table names, or by none while
    # the table has a default.
    owners = {"*": "reds", "C1*": "c1-area", "C1cs*": "size", "Irg": "opcount", "job:pico-dll-windows": "dll"}
    expect("an owner is read by unit, lane, longest pattern, then the default",
           [owner_for(owners, u) for u in ("Irg", "C1cs:case-x", "C1bnl:shard-3", "job:pico-dll-windows", "Z8:2")]
           == ["opcount", "size", "c1-area", "dll", "reds"],
           [owner_for(owners, u) for u in ("Irg", "C1cs:case-x", "C1bnl:shard-3", "job:pico-dll-windows", "Z8:2")])
    expect("a table with no default leaves a red unowned", owner_for({"Irg": "opcount"}, "Z8") is None)
    expect("an owners table holds", check({"rows": [], "owners": owners}, lanes) == [])
    for bad in ({"*": ""}, {"a b": "x"}, ["*"], {"*": 3}):
        expect(f"an owners table {bad!r:.30} is refused",
               [p.split(" ", 1)[0] for p in check({"rows": [], "owners": bad}, lanes)] == ["OWNERS"],
               check({"rows": [], "owners": bad}, lanes))
    with_owners = _text([good], None, owners)
    expect("a row written or closed keeps the owners table",
           owners_of(closed(with_owners, form_row)) == owners and owners_of(opened(with_owners, good["lane"])) == owners
           and owners_of(with_sheriff(with_owners, "gh: HTTP 401", "2026-12-19")) == owners)
    more = _text([good], None, dict(owners, Z8="z8-area"))
    other = _text([good], None, dict(owners, Irg="opcount-2"))
    expect("two sides' owners merge key by key",
           owners_of(merge_texts(with_owners, more, other)) == dict(owners, Z8="z8-area", Irg="opcount-2"),
           owners_of(merge_texts(with_owners, more, other)))
    try:
        merge_texts(with_owners, _text([good], None, dict(owners, Irg="a")), other)
        expect("an owner both sides changed differently refuses", False)
    except ValueError as err:
        expect("an owner both sides changed differently refuses", "owner of Irg" in str(err), err)

    print(f"red lanes gate selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return run_check()
    if len(argv) == 2 and argv[0] == "--judge":
        return run_judge(argv[1])
    marker = re.fullmatch(r"--marker-size=(\d+)", argv[4]) if len(argv) == 5 else None
    if argv[:1] == ["--merge"] and (len(argv) == 4 or marker):
        rc, why = merge_files(Path(argv[1]), Path(argv[2]), Path(argv[3]), int(marker.group(1)) if marker else 7)
        if why:
            print(f"red lanes merge: {why}", file=sys.stderr)
        return rc
    print("usage: red_lanes.py --check | --selftest | --judge BASE..HEAD | --merge BASE OURS THEIRS "
          "[--marker-size=N]", file=sys.stderr)
    return EXIT_USAGE


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
