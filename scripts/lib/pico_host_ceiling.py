#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4583 (debt-pico-host-size-ceiling) -- the pico ceiling of the host libraries
(docs/upstream-parity.md D9): the one reader and judge of `deploy/pico_host_ceiling.json`.

The citation is the round that set the ceiling up and the open-debt item the table measures: every
row that is no WIN is registered under it, and the table is how that debt is read.

Two lanes measure a library of the pico ABI against zenoh-pico built as the same build and hold the
ratio of their texts under a row of that table: `capability_cost_gate.py` (Layer C1cs), the Linux
cdylib of each pico case, and `pico_windows_package.py --size-judge` (the Platform workflow's
Windows package job), the DLL a release ships, for each width of Windows. A row means the same in
both. A case held to WIN (`TARGET_WIN`) is locked at WIN, or a ratchet set from a stated reading
under the open-debt item the case is registered with, moving only down. A case with no win target
(`TARGET_RATCHET`: the release DLL whole, `pico-peer-all` and each of wz's behaviours over the
like-for-like library, which carry work zenoh-pico does not) is a ratchet set from a stated reading
and nothing more: it refuses growth, owes no debt and is
never locked. A door over the like-for-like library (`TARGET_BUDGET`) has no win target either: it
is held to a budget of its own the owner approves, the bytes it adds over that library, by a
ratchet at its reading until it is within the budget, then by a lock at the budget
(docs/upstream-parity.md D9 rule 10). So the rule of a row is written once, here, and each lane
names its own cases, the target of each, and how it reads them; neither lane's builds are this
module's.

The population is the union of the lanes' cases, each with its target: `capability_cost_gate.ceiling_cases`
gives it, and `table_findings` holds the table to it (a case without a row, a row for no case, or a
row that states another target than its lane declares, fails), which Layer C1cs and that gate's
selftest run on every tree.

A lock is held by the compiler that judges it (docs/upstream-parity.md D9 rule 11): a locked row
graded by a reading of another C compiler than the one it was locked from fails, and prints the row
that reading sets.

A row of a library built from a build statement (the release DLL, which
`pico_windows_package.py --size-judge` reads from its package) states in its reading the digest of
what that statement says the library compiles (`wz_config.build_digest`) and names the landing whose
build it measures. A library of another build is another product, a profile that turns a door on
among them: its size is not graded against the row, which is locked again from that reading, naming
the commit that changed the build and why. An entry the catalogue gains off, at its default or at
zenoh-pico's own value is no other build and moves no row. A library of the same build that grows
fails as any growth does.

Usage:
    pico_host_ceiling.py --selftest     grade the lock's compiler rule on synthetic readings; the
                                        other rules of a row are graded by
                                        capability_cost_gate.py --selftest
"""

from __future__ import annotations

import json
import math
import pathlib
import re
import sys
from fractions import Fraction

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from kit_compare import verdict_size  # noqa: E402  (decision D1's size verdict, one copy)

ROOT = pathlib.Path(__file__).resolve().parents[2]

# The committed table: per pico case, the ratio it may not exceed, or its lock at WIN.
HOST_CEILING = ROOT / "deploy" / "pico_host_ceiling.json"
HOST_CEILING_SCHEMA = 1
# How far over its ratchet a ratio may read before the case fails, relative to the ratchet. Two
# readings of one tree on one host are equal (both builds are deterministic), so this is only the
# spread between hosts, and it is MEASURED, not assumed: on 2026-11-21 one tree read
# pico-client-coop at 1,012,762 bytes on the coordinating host and 1,030,646 on a build host
# (1.77 percent), while zenoh-pico read 403,086 on both, so the ratio does NOT cancel what a host
# does to wz's own build (its Rust toolchain's linking, not the C compiler). 2.5 percent covers that
# spread with a margin. It narrows to the spread of one image when every host builds in the image
# the tree declares (the same-build-environment work); until then a row is filled from the hosts
# that grade it. It bounds only what the ratio forgives: the case's byte budget still holds it.
RATIO_TOLERANCE = 0.025
# A ratchet is the reading's ratio rounded UP to four places, so the bound never sits under the
# reading it was set from.
RATIO_PLACES = 10_000
# A debt is an entry of the store's inventory (`debt-<id>`, status active), as every new open
# debt is since 2026-11-13; a row is held to the shape of its id here.
DEBT_ID = re.compile(r"debt-[a-z0-9][a-z0-9-]*")
DEBT_PLACEHOLDER = "debt-TBD"
READING_KEYS = ("date", "wz_text", "pico_text", "pico_pin", "toolchain")
# What a reading of a door states besides: the bytes of text the door adds over the like-for-like
# library without it, both built in the same run. A reading made without that library omits it.
DOOR_BYTES = "door_bytes"
# What a case is held to (docs/upstream-parity.md D9 rule 10; owner, 2026-11-28). The win target is
# zenoh-pico's own preset bundle compared like for like. A library that does work zenoh-pico does
# not (the release DLL whole, `pico-peer-all`, which carries every extension, and each of wz's own
# behaviours over the like-for-like library, D-API-1) has none, and its row only refuses growth. A door over the like-for-like library has none either: it is held to a size
# budget of its own, the bytes it may add over that library, proposed with the reasons of what its
# work costs and approved by the owner. Until a door reaches its budget its row is a ratchet at its
# reading, since a row that failed from its first reading could not see growth; once it reaches it,
# the row is locked at the budget. The lane that grades a case declares its target and the row
# states it, so no case leaves the win target by an edit of its row. A row held to WIN states no
# `target`; every other row states its own.
TARGET_WIN = "win"
TARGET_RATCHET = "ratchet"
TARGET_BUDGET = "budget"
NO_WIN_TARGETS = (TARGET_RATCHET, TARGET_BUDGET)
# The verdict of a row locked, by its target: a WIN against zenoh-pico, or a door within its budget.
LOCKED = {TARGET_WIN: "win", TARGET_BUDGET: "budget"}
# What a reading over the bound of a row is told, by the row's target.
OVER_BOUND = {
    TARGET_WIN: "A ratchet only moves down",
    TARGET_RATCHET: ("The case has no win target and its row refuses growth "
                     "(docs/upstream-parity.md D9 rule 10)"),
    TARGET_BUDGET: ("The case is one door, held to a budget of its own; until it reaches the budget "
                    "its row holds its reading and refuses growth (docs/upstream-parity.md D9 "
                    "rule 10)"),
}
# What a reading of a library built from a build statement states besides: the digest of what the
# statement says it compiles (`wz_config.build_digest`), which names the product by its capabilities
# on and its limits and policies set apart, and by nothing of the catalogue's other entries or of the
# commit it was built at. A reading of a library with no statement omits it.
BUILD_DIGEST = "build_digest"
BUILD_DIGEST_FORM = re.compile(r"sha256:[0-9a-f]{64}")
# A row whose reading states a build names the landing whose build it measures: the commit and why
# the row was locked from it. The row a reading of another build prints carries
# `LANDING_UNNAMED` until the landing is written in, and a row that states that form is refused.
LANDING = "landing"
LANDING_KEYS = ("commit", "why")
LANDING_COMMIT = re.compile(r"[0-9a-f]{10,40}")
LANDING_UNNAMED = {"commit": "<the commit that changed the build>",
                   "why": "<what the change did to the build>"}
ROW_KEYS = frozenset(("target", "verdict", "budget", "ratio_at_most", "debt", "reading", LANDING))
CEILING_NO_BUDGET = ("no budget or row move clears it: take the bytes back, or the owner "
                     "decides (docs/upstream-parity.md D9)")


def load_ceiling(path: pathlib.Path = HOST_CEILING) -> dict | None:
    if not path.is_file():
        return None
    return json.loads(path.read_text(encoding="utf-8"))


def ceiling_rows(table: dict | None) -> dict:
    rows = table.get("cases") if isinstance(table, dict) else None
    return rows if isinstance(rows, dict) else {}


def ceil_ratio(wz_text: int, pico_text: int) -> float:
    """wz text over pico text, rounded up to four places in exact arithmetic."""
    return math.ceil(Fraction(wz_text * RATIO_PLACES, pico_text)) / RATIO_PLACES


def ceiling_reading(wz_text: int, pico_text: int, pin: str, toolchain: str, date: str,
                    door_bytes: int | None = None, build_digest: str | None = None) -> dict:
    """A reading; `door_bytes` is what a door adds over the library without it, when the run built
    that library too, and `build_digest` the digest of what the build statement the library was built
    from says it compiles, when it was built from one."""
    reading = {"date": date, "wz_text": wz_text, "pico_text": pico_text, "pico_pin": pin,
               "toolchain": toolchain}
    if door_bytes is not None:
        reading[DOOR_BYTES] = door_bytes
    if build_digest is not None:
        reading[BUILD_DIGEST] = build_digest
    return reading


def row_target(row: dict) -> str:
    """The target a well-formed row states: `TARGET_WIN` when it states none."""
    return row.get("target", TARGET_WIN)


def reading_compiler(reading: dict) -> str:
    """The C compiler a reading was made with: the first part of its `toolchain`, the compiler's own
    version line, which both lanes write first (`capability_cost_gate.pico_reference_tree` and the
    Windows package job's `scripts/host-bench/windows/size_ceiling.ps1`)."""
    return reading["toolchain"].split(";", 1)[0].strip()


def moved_compiler(row: dict, reading: dict) -> str:
    """What the grade of a locked row adds when `reading` was compiled by another C compiler than
    the reading the row was locked from, or nothing. A lock holds bytes the compiler moves, so it is
    held only by the compiler it was read with (docs/upstream-parity.md D9 rule 11); a ratchet's
    tolerance is the spread between hosts and needs no such clause."""
    then, now = reading_compiler(row["reading"]), reading_compiler(reading)
    if then == now:
        return ""
    return f"; the row was locked from a reading compiled by {then}, and this run's compiler is {now}"


def relock_finding(case_id: str, said: str, moved: str, row: dict) -> str:
    """The failure of a lock graded by another compiler on a reading that holds it, with the row
    that reading sets."""
    return (f"{said}{moved}: a lock is held by the compiler that judges it, and is set only from a "
            f"reading of that compiler, the hosted run's (docs/upstream-parity.md D9 rule 11). When "
            f"this run is that one, replace its row with {format_row(case_id, row)}")


def within_budget(budget: object, reading: dict) -> bool:
    """Whether a door's reading is within an approved budget: the budget is a byte count and the
    reading states the door's bytes, at most it."""
    door = reading.get(DOOR_BYTES)
    return type(budget) is int and type(door) is int and door <= budget


def ceiling_row(reading: dict, debt: str | None, target: str = TARGET_WIN,
                budget: int | None = None, landing: dict | None = None) -> dict:
    """The row a reading sets (`target_row`); a reading of a build statement's library names the
    landing whose build it measures, `landing` when the caller knows it (the row's own, for a
    reading of the same build), else the unnamed form, which is to be filled in."""
    row = target_row(reading, debt, target, budget)
    if BUILD_DIGEST in reading:
        row[LANDING] = dict(landing) if landing else dict(LANDING_UNNAMED)
    return row


def target_row(reading: dict, debt: str | None, target: str = TARGET_WIN,
               budget: int | None = None) -> dict:
    """The row a reading sets. For a case held to WIN: locked when the reading is a WIN (D1), a
    ratchet at its ratio otherwise, under the debt item the case is registered with (a placeholder
    while it has none). For a door: locked at `budget` when the reading is within it, a ratchet at
    its ratio beside the budget otherwise (null while none is approved). For the other cases with no
    win target: a ratchet at its ratio whatever it reads. A case with no win target owes no debt."""
    ratio = ceil_ratio(reading["wz_text"], reading["pico_text"])
    if target == TARGET_BUDGET:
        if within_budget(budget, reading):
            return {"target": target, "verdict": LOCKED[target], "budget": budget, "reading": reading}
        return {"target": target, "budget": budget, "ratio_at_most": ratio, "reading": reading}
    if target != TARGET_WIN:
        return {"target": target, "ratio_at_most": ratio, "reading": reading}
    row: dict = {}
    if verdict_size(reading["wz_text"], reading["pico_text"]) == "WIN":
        row["verdict"] = LOCKED[target]
        if debt and DEBT_ID.fullmatch(debt):
            row["debt"] = debt
    else:
        row["ratio_at_most"] = ratio
        row["debt"] = debt if debt and DEBT_ID.fullmatch(debt) else DEBT_PLACEHOLDER
    row["reading"] = reading
    return row


def format_row(case_id: str, row: dict) -> str:
    return f"{json.dumps(case_id)}: {json.dumps(row)}"


def reading_findings(case_id: str, reading: object, door: bool = False) -> list[str]:
    """What makes `reading` no reading; `door` admits the door's bytes beside its keys."""
    allowed = set(READING_KEYS) | {BUILD_DIGEST} | ({DOOR_BYTES} if door else set())
    if not isinstance(reading, dict) or not set(READING_KEYS) <= set(reading) <= allowed:
        return [f"{case_id}: its reading must state exactly {', '.join(READING_KEYS)}, and may state "
                f"{BUILD_DIGEST}" + (f" and {DOOR_BYTES}" if door else "")]
    out: list[str] = []
    for key in ("wz_text", "pico_text"):
        if type(reading[key]) is not int or reading[key] <= 0:
            out.append(f"{case_id}: its reading's {key} is not a positive byte count")
    for key in ("date", "pico_pin", "toolchain"):
        if not isinstance(reading[key], str) or not reading[key]:
            out.append(f"{case_id}: its reading's {key} is empty")
    if DOOR_BYTES in reading and type(reading[DOOR_BYTES]) is not int:
        out.append(f"{case_id}: its reading's {DOOR_BYTES} is not a byte count")
    if BUILD_DIGEST in reading and not (isinstance(reading[BUILD_DIGEST], str)
                                        and BUILD_DIGEST_FORM.fullmatch(reading[BUILD_DIGEST])):
        out.append(f"{case_id}: its reading's {BUILD_DIGEST} is not a build's digest "
                   f"(sha256: and 64 hex digits)")
    return out


def landing_findings(case_id: str, row: dict) -> list[str]:
    """What keeps a row's `landing` from naming the landing whose build its reading measures: a
    reading of a build and no landing, a landing beside a reading of none, or a landing that names no
    commit or no reason (the unnamed form a re-lock prints among them)."""
    reading = row.get("reading")
    built = isinstance(reading, dict) and BUILD_DIGEST in reading
    if LANDING not in row:
        return ([f"{case_id}: its reading is of the build {reading[BUILD_DIGEST]}, and its row names "
                 f"no `{LANDING}`: the commit whose build it measures and why the row was locked from "
                 f"it"] if built else [])
    if not built:
        return [f"{case_id}: its row names a `{LANDING}`, and its reading states no build"]
    landing = row[LANDING]
    if (not isinstance(landing, dict) or set(landing) != set(LANDING_KEYS)
            or not isinstance(landing["commit"], str) or not LANDING_COMMIT.fullmatch(landing["commit"])
            or not isinstance(landing["why"], str) or not landing["why"].strip()
            or landing["why"] == LANDING_UNNAMED["why"]):
        return [f"{case_id}: its `{LANDING}` states exactly {', '.join(LANDING_KEYS)}: the commit "
                f"(10 to 40 hex digits) whose change of the build the row was locked for, and why; "
                f"the form a re-lock prints is filled in, not committed"]
    return []


def build_moved(case_id: str, row: dict, reading: dict, said: str) -> list[str]:
    """The failure of a row graded by a reading of another build than the one it was locked from,
    with the row that reading sets, its landing to be named. A library of another build is another
    product (a profile that turns a door on is one), so its size is not graded against the row,
    whichever way it moved. Empty when neither states a build, or both the same one."""
    then = row["reading"].get(BUILD_DIGEST)
    now = reading.get(BUILD_DIGEST)
    if then == now:
        return []
    landing = row.get(LANDING)
    of = (f" (locked for {landing['commit']})" if isinstance(landing, dict)
          and isinstance(landing.get("commit"), str) else "")
    sets = ceiling_row(reading, row.get("debt"), row_target(row), row.get("budget"))
    return [f"{said}; the row was read from the build {then or 'of no digest'}{of}, and this library "
            f"is of {now or 'no stated build'}: a library of another build is another product, so its "
            f"size is not graded against the row. Lock the row again from this reading, its "
            f"`{LANDING}` naming the commit that changed the build and why: replace its row with "
            f"{format_row(case_id, sets)}"]


def ratchet_findings(case_id: str, row: dict, door: bool = False) -> list[str]:
    """What makes the bound of a ratchet row no bound set from a stated reading: a `ratio_at_most`
    that is no positive number, a reading malformed, or a bound other than the reading's ratio
    rounded up. A null `ratio_at_most` (the unfilled form) is well formed with no reading."""
    at_most = row["ratio_at_most"]
    if at_most is None:
        if row.get("reading") is not None:
            return [f"{case_id}: an unfilled row (`ratio_at_most` null) states no reading"]
        return []
    if isinstance(at_most, bool) or not isinstance(at_most, (int, float)) or at_most <= 0:
        return [f"{case_id}: its ratio_at_most is not a positive number"]
    found = reading_findings(case_id, row.get("reading"), door)
    if found:
        return found
    reading = row["reading"]
    if at_most != ceil_ratio(reading["wz_text"], reading["pico_text"]):
        return [f"{case_id}: its ratio_at_most {at_most} is not its reading's ratio rounded up "
                f"to four places ({ceil_ratio(reading['wz_text'], reading['pico_text'])}): the "
                f"ratchet is set from a stated reading and from nothing else"]
    return []


def budget_findings(case_id: str, row: dict) -> list[str]:
    """What makes a door's row no row of its budget: no `budget` stated (a byte count the owner
    approved, or null while none is), a lock on anything but a reading within an approved budget,
    a ratchet malformed, or a ratchet set from a reading already within its budget."""
    if "budget" not in row:
        return [f"{case_id}: a door's row states its budget: the bytes the owner approved for the "
                f"door over the library without it, or null while none is"]
    budget = row["budget"]
    if budget is not None and (type(budget) is not int or budget <= 0):
        return [f"{case_id}: its budget {budget!r} is not a positive byte count"]
    locked = "verdict" in row
    if locked == ("ratio_at_most" in row):
        return [f"{case_id}: its row must state either `verdict` (locked at its budget) or "
                f"`ratio_at_most` (a ratchet until it reaches it), and states "
                f"{'both' if locked else 'neither'}"]
    if locked:
        out = []
        if row["verdict"] != LOCKED[TARGET_BUDGET]:
            out.append(f"{case_id}: a door's locked row's verdict is \"{LOCKED[TARGET_BUDGET]}\", "
                       f"not {row['verdict']!r}")
        if budget is None:
            out.append(f"{case_id}: a door is locked at a budget the owner approved, and its row "
                       f"states none")
        found = reading_findings(case_id, row.get("reading"), door=True)
        if found:
            return out + found
        if budget is not None and not within_budget(budget, row["reading"]):
            out.append(f"{case_id}: the row is locked at its budget of {budget} bytes on a reading "
                       f"that states no door's bytes within it")
        return out
    found = ratchet_findings(case_id, row, door=True)
    if found or row["ratio_at_most"] is None:
        return found
    if within_budget(budget, row["reading"]):
        return [f"{case_id}: a ratchet row set from a reading within its budget; lock it: "
                f"{format_row(case_id, ceiling_row(row['reading'], None, TARGET_BUDGET, budget, row.get(LANDING)))}"]
    return []


def row_findings(case_id: str, row: object, target: str = TARGET_WIN) -> list[str]:
    """What makes a row of the table no row of the ceiling for a case its lane holds to `target`.
    A row whose `ratio_at_most` is null is well formed here (the unfilled form) and refused by
    `grade_ceiling`."""
    if not isinstance(row, dict):
        return [f"{case_id}: its row is not an object"]
    out = [f"{case_id}: its row has the unknown key {key!r}" for key in sorted(set(row) - ROW_KEYS)]
    out += landing_findings(case_id, row)
    if "target" in row and row["target"] not in NO_WIN_TARGETS:
        return out + [f"{case_id}: its row states the target {row['target']!r}: a row held to WIN "
                      f"states none, and another states one of {', '.join(NO_WIN_TARGETS)}"]
    if row_target(row) != target:
        return out + [f"{case_id}: its row is held to {row_target(row)} and its lane holds the case to "
                      f"{target}: what a case is held to is the owner's ruling, written in the lane "
                      f"that grades it, never in its row (docs/upstream-parity.md D9 rule 10)"]
    if target != TARGET_WIN:
        stray = ("debt",) if target == TARGET_BUDGET else ("verdict", "debt", "budget")
        out += [f"{case_id}: a row held to {target} states no {key}: the case has no win target, so "
                f"no lock at WIN, no debt and no budget but a door's" for key in stray if key in row]
        if target == TARGET_BUDGET:
            return out + budget_findings(case_id, row)
        if "ratio_at_most" not in row:
            return out + [f"{case_id}: a row held to {target} states its ratio_at_most"]
        return out + ratchet_findings(case_id, row)
    if "budget" in row:
        out.append(f"{case_id}: a row held to WIN states no budget: only a door has one")
    locked = "verdict" in row
    if locked == ("ratio_at_most" in row):
        return out + [f"{case_id}: its row must state either `verdict` (locked) or "
                      f"`ratio_at_most` (ratchet), and states {'both' if locked else 'neither'}"]
    if locked:
        if row["verdict"] != LOCKED[TARGET_WIN]:
            out.append(f"{case_id}: a locked row's verdict is \"win\" and nothing else (D1: only "
                       f"WIN counts), not {row['verdict']!r}")
        found = reading_findings(case_id, row.get("reading"))
        out += found
        if not found and verdict_size(row["reading"]["wz_text"], row["reading"]["pico_text"]) != "WIN":
            out.append(f"{case_id}: the row is locked at WIN on a reading that is no WIN")
        if "debt" in row and not (isinstance(row["debt"], str) and DEBT_ID.fullmatch(row["debt"])):
            out.append(f"{case_id}: a locked row's debt, when stated, is the item its WIN closed "
                       f"(`debt-<id>`, an entry of the store's inventory)")
        return out
    if not isinstance(row.get("debt"), str):
        out.append(f"{case_id}: a ratchet row states the debt item it is registered under")
    found = ratchet_findings(case_id, row)
    out += found
    if found or row["ratio_at_most"] is None:
        return out
    reading = row["reading"]
    if verdict_size(reading["wz_text"], reading["pico_text"]) == "WIN":
        out.append(f"{case_id}: a ratchet row set from a WIN; lock it: "
                   f"{format_row(case_id, ceiling_row(reading, row.get('debt'), landing=row.get(LANDING)))}")
    return out


def table_findings(table: dict | None, cases: dict[str, str]) -> list[str]:
    """What keeps the table from holding each case of `cases` (the case -> the target its lane
    holds it to) with one well-formed row. Static: it needs no build, so a run of some cases still
    grades the whole table."""
    where = HOST_CEILING.relative_to(ROOT)
    if table is None:
        return [f"{where} is missing: every pico case is held under zenoh-pico by its row there"]
    if not isinstance(table, dict) or table.get("schema") != HOST_CEILING_SCHEMA:
        return [f"{where} is not schema {HOST_CEILING_SCHEMA}"]
    rows = table.get("cases")
    if not isinstance(rows, dict):
        return [f"{where} has no `cases` object"]
    out: list[str] = []
    for case_id in cases:
        if case_id not in rows:
            out.append(f"{case_id}: no row in {where}: a pico case is held under zenoh-pico from "
                       f"the commit that adds it, so the population cannot grow past the ceiling; "
                       f"the lane that measures it prints its row")
    for case_id, row in rows.items():
        if case_id not in cases:
            out.append(f"{case_id}: a row in {where} for no case of the lanes that measure one")
        else:
            out += row_findings(case_id, row, cases[case_id])
    return out


def grade_budget(case_id: str, row: dict, reading: dict, said: str) -> tuple[list[str], list[str]]:
    """A door's reading against the budget of its well-formed row: locked, it holds the budget; a
    ratchet whose reading reached the budget is locked from now on; otherwise the distance is
    printed. Empty findings and notes when the row has no budget approved yet."""
    budget = row["budget"]
    door = reading.get(DOOR_BYTES)
    if "verdict" in row:
        moved = moved_compiler(row, reading)
        if door is None:
            return [f"{said}. The door is locked at its budget of {budget} bytes, and this run read "
                    f"no library without it, so what the door adds is not known"], []
        if door > budget:
            return [f"{said}; the door adds {door} bytes over the library without it, {door - budget} "
                    f"over its budget of {budget} (locked since {row['reading']['date']}){moved}; "
                    f"{CEILING_NO_BUDGET}"], []
        if moved:
            return [relock_finding(case_id, said, moved,
                                   ceiling_row(reading, None, TARGET_BUDGET, budget, row.get(LANDING)))], []
        return [], [f"{case_id}: the door adds {door} bytes, within its budget of {budget}"]
    if budget is None:
        return [], [f"{case_id}: no budget is approved for the door yet; its row holds its reading"]
    if door is None:
        return [], [f"{case_id}: this run read no library without the door, so its distance to its "
                    f"budget of {budget} bytes is not known"]
    if door <= budget:
        return [f"{said}; the door adds {door} bytes, within its budget of {budget}. A door that "
                f"reached its budget is locked at it from now on: replace its row with "
                f"{format_row(case_id, ceiling_row(reading, None, TARGET_BUDGET, budget, row.get(LANDING)))}"], []
    return [], [f"{case_id}: the door adds {door} bytes over the library without it, {door - budget} "
                f"over its budget of {budget}"]


def grade_ceiling(case_id: str, row: dict, reading: dict, remeasure: str = "",
                  table: pathlib.Path = HOST_CEILING,
                  win_closes_debt: bool = True) -> tuple[list[str], list[str]]:
    """The findings and the notes for one case's reading against its well-formed row, by the
    target the row states. Pure, so the selftest can drive it. `remeasure` is the command of the
    lane that measures the case, which an unfilled row names as the one that prints the row again.
    `table` is the file the row is in, which an unfilled row's finding names. `win_closes_debt`
    says whether a reading that reaches WIN closes the row's debt: a case's does, while an area of
    the size ledger (`size_ledger_gate.py`) is one part of its case's debt and closes nothing alone.
    A door's row is graded on its budget first: within it, the row is to be locked whatever the
    ratio, since the ratio moves with the library under the door too."""
    wz_text, pico_text = reading["wz_text"], reading["pico_text"]
    ratio = wz_text / pico_text
    verdict = verdict_size(wz_text, pico_text)
    target = row_target(row)
    said = (f"{case_id}: wz text {wz_text} against zenoh-pico {pico_text} as the same build, "
            f"ratio {ratio:.4f}, {verdict}")
    moved_build = build_moved(case_id, row, reading, said) if row.get("reading") else []
    if moved_build:
        return moved_build, []
    landing = row.get(LANDING)
    budget_found: list[str] = []
    budget_notes: list[str] = []
    if target == TARGET_BUDGET:
        budget_found, budget_notes = grade_budget(case_id, row, reading, said)
        if "verdict" in row or budget_found:
            return budget_found, budget_notes
    elif "verdict" in row:
        moved = moved_compiler(row, reading)
        if verdict != "WIN":
            return [f"{said}. The case is locked at WIN (since {row['reading']['date']}){moved}; "
                    f"{CEILING_NO_BUDGET}"], []
        if moved:
            relocked = ceiling_row(reading, row.get("debt"), landing=landing)
            return [relock_finding(case_id, said, moved, relocked)], []
        return [], []
    debt = row.get("debt")
    budget = row.get("budget")
    at_most = row["ratio_at_most"]
    if at_most is None:
        owed = (f", with `debt` the store inventory entry (`debt-<id>`) the case is registered "
                f"under (D5)" if target == TARGET_WIN else "")
        return [f"{said}. Its row in {table.relative_to(ROOT)} states no ratio_at_most, so "
                f"the case is held to nothing. Fill it from the host that grades it: paste "
                f"{format_row(case_id, ceiling_row(reading, debt, target, budget, landing))} over the row{owed}"
                + (f"; {remeasure} prints the same row" if remeasure else "")], []
    findings: list[str] = []
    notes: list[str] = list(budget_notes)
    if target == TARGET_WIN:
        if not (isinstance(debt, str) and DEBT_ID.fullmatch(debt)):
            findings.append(f"{case_id}: its row names no registered debt ({debt!r}): a case that is "
                            f"no WIN is an open-debt item, paid largest ratio first (D5), and its "
                            f"row says which (`debt-<id>`, an entry of the store's inventory)")
        if verdict == "WIN":
            closing = f" and close {debt}" if win_closes_debt else ""
            findings.append(f"{said}. A case that reached WIN is locked at WIN from now on: replace "
                            f"its row with {format_row(case_id, ceiling_row(reading, debt, landing=landing))}{closing}")
            return findings, notes
    limit = at_most * (1 + RATIO_TOLERANCE)
    if ratio > limit:
        then = row["reading"]
        host = ("" if then["toolchain"] == reading["toolchain"] else
                f"; the row was read with {then['toolchain']}, this run with {reading['toolchain']}")
        findings.append(f"{said}, over its ratchet {at_most} (with the {RATIO_TOLERANCE:.1%} "
                        f"tolerance, {limit:.4f}; set {then['date']} from {then['wz_text']} against "
                        f"{then['pico_text']}){host}. {OVER_BOUND[target]}: {CEILING_NO_BUDGET}")
    elif ratio * (1 + RATIO_TOLERANCE) < at_most:
        notes.append(f"{case_id}: ratio {ratio:.4f} is under its ratchet {at_most} by more than the "
                     f"tolerance; commit the tighter row: "
                     f"{format_row(case_id, ceiling_row(reading, debt, target, budget, landing))}")
    return findings, notes


def selftest() -> int:
    """The lock's compiler rule on synthetic readings, beside its controls."""
    fails = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal fails
        print(f"  pico-host-ceiling selftest: {'ok  ' if cond else 'FAIL'} {name}")
        fails += not cond

    then = "Microsoft (R) C/C++ Optimizing Compiler Version 19.44.35216 for x64"
    now = "Microsoft (R) C/C++ Optimizing Compiler Version 19.52.37029 for x64"
    debt = "debt-known"

    def rd(wz: int, compiler: str, cmake: str = "cmake version 4.2.1",
           door_bytes: int | None = None) -> dict:
        return ceiling_reading(wz, 1_000_000, "6a881c21dad1", f"{compiler}; {cmake}; linker LLD 22.1.6",
                               "2026-12-07", door_bytes)

    won = ceiling_row(rd(990_000, then), debt)
    expect("a lock at WIN graded by the compiler it was read with passes",
           grade_ceiling("t", won, rd(995_000, then)) == ([], []))
    expect("a lock at WIN passes when a part of the toolchain other than the compiler moved",
           grade_ceiling("t", won, rd(995_000, then, "cmake version 4.5.0")) == ([], []))
    moved, moved_notes = grade_ceiling("t", won, rd(995_000, now))
    expect("a lock at WIN graded by another compiler fails on a WIN too, naming both compilers",
           len(moved) == 1 and moved_notes == [] and then in moved[0] and now in moved[0])
    expect("that failure prints the row locked again from this run's reading",
           len(moved) == 1 and format_row("t", ceiling_row(rd(995_000, now), debt)) in moved[0])
    lost, _ = grade_ceiling("t", won, rd(1_010_000, now))
    expect("a lock at WIN that reads a LOSS on another compiler fails as locked, naming both "
           "compilers, and prints no row: no row move clears a lock",
           len(lost) == 1 and "locked at WIN" in lost[0] and then in lost[0] and now in lost[0]
           and '"ratio_at_most"' not in lost[0])

    door = ceiling_row(rd(2_000_000, then, door_bytes=19_000), None, TARGET_BUDGET, 20_000)
    kept, kept_notes = grade_ceiling("t", door, rd(2_000_000, then, door_bytes=19_016))
    expect("a door locked at its budget, graded by the compiler it was read with, passes",
           door.get("verdict") == LOCKED[TARGET_BUDGET] and kept == [] and len(kept_notes) == 1)
    shifted, shifted_notes = grade_ceiling("t", door, rd(2_000_000, now, door_bytes=19_016))
    expect("a door locked at its budget, graded by another compiler, fails within its budget too, "
           "and prints the row locked at the same budget from this run's reading",
           len(shifted) == 1 and shifted_notes == [] and then in shifted[0] and now in shifted[0]
           and format_row("t", ceiling_row(rd(2_000_000, now, door_bytes=19_016), None,
                                           TARGET_BUDGET, 20_000)) in shifted[0])
    over, _ = grade_ceiling("t", door, rd(2_000_000, now, door_bytes=20_016))
    expect("a locked door over its budget on another compiler fails over its budget, naming both "
           "compilers, and prints no row: the budget moves only by a ruling",
           len(over) == 1 and "16 over its budget of 20000" in over[0] and then in over[0]
           and now in over[0] and '"target"' not in over[0])
    # The Linux lane's two compilers as they read: a lock read on a 24.04 host, judged by the hosted
    # 22.04 runner, and locked again from the row that runner prints.
    host = "cc (Ubuntu 13.3.0-6ubuntu2~24.04.1) 13.3.0"
    hosted = "cc (Ubuntu 11.4.0-1ubuntu1~22.04.3) 11.4.0"
    linux = ceiling_row(rd(730_000, host, "cmake version 4.4.2"), "debt-pico-host-size-ceiling")
    hosted_reading = rd(726_000, hosted, "cmake version 3.31.6")
    refused, _ = grade_ceiling("t", linux, hosted_reading)
    relocked = ceiling_row(hosted_reading, "debt-pico-host-size-ceiling")
    expect("a Linux lock read with another gcc than the hosted runner's fails there, and the row it "
           "prints, committed, passes the next hosted reading",
           len(refused) == 1 and host in refused[0] and hosted in refused[0]
           and format_row("t", relocked) in refused[0]
           and relocked["reading"]["toolchain"].startswith(hosted)
           and grade_ceiling("t", relocked, rd(728_000, hosted, "cmake version 3.31.6")) == ([], []))
    ratchet = ceiling_row(rd(2_520_000, then), debt)
    expect("a ratchet is not refused for its compiler: its tolerance is the spread between hosts",
           grade_ceiling("t", ratchet, rd(2_530_000, now)) == ([], []))

    # The build a reading is of: a release DLL's row, locked for the landing whose build it
    # measures, refuses growth of that build and grades no other build's size.
    built_then, built_now = "sha256:" + "a" * 64, "sha256:" + "b" * 64
    landing = {"commit": "0123456789", "why": "the release profile turned three doors on"}

    def of(wz: int, digest: str | None) -> dict:
        return ceiling_reading(wz, 400_000, "6a881c21dad1", f"{now}; cmake version 4.5.1", "2026-12-08",
                               build_digest=digest)

    release = ceiling_row(of(2_000_000, built_then), None, TARGET_RATCHET, landing=landing)
    expect("a row read from a build statement states its build's digest and the landing it measures, "
           "and is well formed",
           release.get(LANDING) == landing and release["reading"].get(BUILD_DIGEST) == built_then
           and row_findings("t", release, TARGET_RATCHET) == [])
    expect("a reading of the same build within the tolerance passes",
           grade_ceiling("t", release, of(2_040_000, built_then)) == ([], []))
    grown, _ = grade_ceiling("t", release, of(2_100_000, built_then))
    expect("a reading of the same build past the tolerance fails as growth",
           len(grown) == 1 and "refuses growth" in grown[0] and built_now not in grown[0])
    _, tighter = grade_ceiling("t", release, of(1_800_000, built_then))
    expect("the tighter row a smaller reading of the same build prints keeps the row's landing",
           len(tighter) == 1 and json.dumps(landing) in tighter[0])
    other, other_notes = grade_ceiling("t", release, of(2_000_000, built_now))
    relock = ceiling_row(of(2_000_000, built_now), None, TARGET_RATCHET)
    expect("a reading of another build fails at the row's own size, naming both builds and the "
           "landing, and prints the row locked again with its landing unnamed",
           len(other) == 1 and other_notes == [] and built_then in other[0] and built_now in other[0]
           and landing["commit"] in other[0] and format_row("t", relock) in other[0]
           and relock[LANDING] == LANDING_UNNAMED)
    smaller, _ = grade_ceiling("t", release, of(1_500_000, built_now))
    expect("a smaller library of another build fails too: its size says nothing against the row",
           len(smaller) == 1 and built_now in smaller[0])
    unstated = ceiling_row(of(2_000_000, None), None, TARGET_RATCHET)
    expect("a row of no build graded by a reading of one fails, and one of a build graded by a "
           "reading of none fails",
           LANDING not in unstated
           and len(grade_ceiling("t", unstated, of(2_000_000, built_then))[0]) == 1
           and len(grade_ceiling("t", release, of(2_000_000, None))[0]) == 1)
    expect("a row that names no landing beside a reading of a build, the unnamed landing, or a "
           "landing beside a reading of none, is refused",
           row_findings("t", {k: v for k, v in release.items() if k != LANDING}, TARGET_RATCHET) != []
           and row_findings("t", relock, TARGET_RATCHET) != []
           and row_findings("t", {**unstated, LANDING: landing}, TARGET_RATCHET) != []
           and row_findings("t", {**release, LANDING: {"commit": "a724", "why": "x"}}, TARGET_RATCHET) != [])
    expect("a reading's build digest is a sha256 digest, and the statement's own key is no key of a "
           "reading",
           reading_findings("t", {**release["reading"], BUILD_DIGEST: "a724"}) != []
           and reading_findings("t", {**release["reading"], "statement_digest": built_then}) != []
           and reading_findings("t", release["reading"]) == [])
    print(f"  pico-host-ceiling selftest: {'PASS' if not fails else f'{fails} FAIL'}")
    return 1 if fails else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    print(__doc__.split("Usage:")[1], file=sys.stderr)
    return 64


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
