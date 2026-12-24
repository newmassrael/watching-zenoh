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
Windows package job), the package DLL, for each width of Windows. A row means the same in
both. A case held to WIN (`TARGET_WIN`) is locked at WIN, or a ratchet set from a stated reading
under the open-debt item the case is registered with, moving only down. A case with no win target
(`TARGET_RATCHET`: the all-doors DLL whole, `pico-peer-all` and each of wz's behaviours over the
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
that reading sets. On the Windows lane, whose host moves its compiler on its own, a case is graded
within one compiler instead (`grade_by_compiler`): what one run's two sides answer, a WIN and a
door's budget, is judged on them whatever compiler built both, and growth only against a reading of
the same compiler. A row states its reading, and beside it (`others`) one of each other compiler the
case has been read with, each naming the commit of wz it measured (`commit`) and the compiler of
wz's side (`wz_compiler`). A compiler the row has no reading of is answered by the row's own commit
built with it.

A row of a library built from a build statement (the all-doors DLL, which
`pico_windows_package.py --size-judge` reads from its package) states in its reading the digest of
what that statement says the library compiles (`wz_config.build_digest`) and names the landing whose
build it measures. A library of another build is another product, a profile that turns a door on
among them: its size is not graded against the row, which is locked again from that reading, naming
the commit that changed the build and why. An entry the catalogue gains off, at its default or at
zenoh-pico's own value is no other build and moves no row. A library of the same build that grows
fails as any growth does.

A ratchet row may owe growth (schema 2). The table states each growth registered to be taken back
once, under `owed`: its id (`WR-1`) to the landing that brought it, its bytes of text at each width
and the lane that takes it back. A row whose reading carries it names it by id in its `owes`, and
owes its bytes at its case's width. Graded, such a row prints beside its bound the ratio it reads
once that growth is taken back (`owed_target`), and a re-lock keeps its `owes`, so the bound never
takes the growth as the case's own; an item paid leaves `owed` and every `owes` in the commit that
locks the rows lower. An id no row owes, and an id a row owes that `owed` does not state, are
refused.

A consumer reads the table through its view (`--view --json`, schema `pico-host-ceiling-view/1`),
not the file: `{"schema", "cases": [{"case", "arch", "crt", "form", "target", "rule", "debt",
"reading", "owed", "ratio_after_owed"}]}` for every case of the Windows lanes, `rule` one of
`"win"`, `{"budget": b}`, `{"ratio_at_most": r}` and `"unfilled"`, `reading` the five facts of its
reading or null, `owed` the items it owes, each `{"id", "landing", "x64", "x86", "lane"}`. A table that is malformed, or of another schema, gives no view: its findings on
standard error and exit 2.

Usage:
    pico_host_ceiling.py --selftest     grade the lock's compiler rule on synthetic readings, the
                                        owed growth and the view; the other rules of a row are
                                        graded by capability_cost_gate.py --selftest
    pico_host_ceiling.py --view --json  the view of the committed table
"""

from __future__ import annotations

import hashlib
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
# Schema 2: the table states the growth registered to be taken back (`OWED`), and a ratchet row
# names what it owes of it (`OWES`). Schema 3: a reading names the commit it measured (`COMMIT`) and
# the compiler of wz's side (`WZ_COMPILER`), and a row holds a reading of each compiler (`OTHERS`).
HOST_CEILING_SCHEMA = 3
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
# not (the all-doors DLL whole, `pico-peer-all`, which carries every extension, and each of wz's own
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
# The commit of wz a reading measured, which a compiler the case has no reading of is answered by
# building, and the version line of the compiler of wz's own C, as the build states it; the
# reference's is the first part of the `toolchain`. The Linux lane states neither: its compiler is
# the one the tree builds.
COMMIT = "commit"
COMMIT_FORM = re.compile(r"[0-9a-f]{40}")
WZ_COMPILER = "wz_compiler"
# A row's readings of other compilers than its `reading`'s, each one `compiler_row` sets a row from.
OTHERS = "others"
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
# The growth ratchet rows' readings carry that is registered to be taken back, item by item: a
# re-lock from a reading of grown text would otherwise hold that growth as the case's own, and the
# ratio, the row's only bound, would no longer show it. The table states each item once (`OWED`, id
# -> item): the landing that brought the growth, its bytes of text at each width (the same bodies
# compiled for each) and the lane that takes it back. A row names the items its reading carries by
# id (`OWES`) and owes their bytes at its case's width, so one item is stated once whichever rows
# carry it. The row's target once every item is paid is its reading's text less those bytes
# (`owed_target`), printed beside the bound; an item paid leaves the table and the rows in the
# commit that locks them again from the smaller readings, so the bound only moves down.
OWED = "owed"
OWES = "owes"
OWED_KEYS = ("landing", "x64", "x86", "lane")
OWED_WIDTHS = ("x64", "x86")
OWED_ID = re.compile(r"[A-Z][A-Z0-9]*-[0-9]+")
TABLE_KEYS = frozenset(("about", "schema", "cases", OWED))
# The width a case of the Windows lanes names (`pico-release-windows-x64`, `pico-api-windows-x86-with-<feature>`).
CASE_WIDTH = re.compile(r"-(x64|x86)(?=-|$)")
ROW_KEYS = frozenset(("target", "verdict", "budget", "ratio_at_most", "debt", "reading", LANDING, OWES, OTHERS))
# What a consumer reads of the table instead of the file (`--view --json`, `ceiling_view`): per case
# of a Windows lane its cell (width, C runtime arm, form), its rule, its debt, its reading and what it
# owes. A change of what the view states is a new name here, as a change of the table's shape is a
# new `HOST_CEILING_SCHEMA`; the selftest holds both shapes to the versions they are recorded under
# (`TABLE_SHAPES`, `VIEW_SHAPES`).
VIEW_SCHEMA = "pico-host-ceiling-view/1"
VIEW_CASE = re.compile(r"pico-(?P<form>release|api)(?P<st>-st)?-windows-(?P<arch>x64|x86)"
                       r"(?:-with-(?P<feature>[a-z0-9]+(?:-[a-z0-9]+)*))?")
UNFILLED = "unfilled"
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
                    door_bytes: int | None = None, build_digest: str | None = None,
                    commit: str | None = None, wz_compiler: str | None = None) -> dict:
    """A reading; `door_bytes` is what a door adds over the library without it, when the run built
    that library too, `build_digest` the digest of what the build statement the library was built
    from says it compiles, when it was built from one, `commit` the commit of wz it measures and
    `wz_compiler` the version line of the compiler of wz's C, where the lane states them."""
    reading = {"date": date, "wz_text": wz_text, "pico_text": pico_text, "pico_pin": pin,
               "toolchain": toolchain}
    if door_bytes is not None:
        reading[DOOR_BYTES] = door_bytes
    if build_digest is not None:
        reading[BUILD_DIGEST] = build_digest
    if commit is not None:
        reading[COMMIT] = commit
    if wz_compiler is not None:
        reading[WZ_COMPILER] = wz_compiler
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


def compiler_row(row: dict, reading: dict) -> dict | None:
    """The row a reading of `reading`'s compiler is graded by: `row` itself where its own reading is
    of that compiler, the row its reading of it among `OTHERS` sets, or None where the case has not
    been read with it."""
    now = reading_compiler(reading)
    if reading_compiler(row["reading"]) == now:
        return row
    then = next((one for one in row.get(OTHERS) or [] if reading_compiler(one) == now), None)
    return None if then is None else row_from(row, then)


def row_from(row: dict, reading: dict) -> dict:
    """The row the reading `reading` of `row`'s case sets, held to what `row` is held to."""
    return ceiling_row(reading, row.get("debt"), row_target(row), row.get("budget"), row.get(LANDING),
                       row.get(OWES))


def commit_to_build(case_id: str, row: object, reading: dict) -> str | None:
    """The commit a lane that builds both sides in one run is to build with this run's compiler to
    grade `reading` by the well-formed row `row` (`grade_by_compiler`): the one the row's reading
    measures, where the row has no reading by that compiler and the run's two sides alone do not
    answer it. None where they do, or where no build answers: an unfilled row, a library of another
    build, a case locked at WIN, or a door locked at its budget that this run read no library without."""
    then = row.get("reading") if isinstance(row, dict) else None
    if not then or build_moved(case_id, row, reading, "") or compiler_row(row, reading) is not None:
        return None
    if "verdict" in row and (row_target(row) == TARGET_WIN or DOOR_BYTES not in reading
                             or within_budget(row["budget"], reading)):
        return None
    return then.get(COMMIT)


def grade_by_compiler(case_id: str, row: dict, reading: dict, remeasure: str = "", owed: dict | None = None,
                      recorded: dict | None = None) -> tuple[list[str], list[str]]:
    """`grade_ceiling` for a lane that builds both sides in the run it grades them in, with whatever
    compiler its host holds (docs/upstream-parity.md D9 rules 4 and 11). A reading is compared with a
    reading of its own compiler alone, so no compiler's move is read as the library's growth or gain:
    `row`'s of that compiler (`compiler_row`), or `recorded`, what the commit `row` measures reads
    built with it in this run. Where there is neither, a lock is judged on this run's two sides alone,
    and a ratchet, or a door over its budget, is a finding that names the commit to build. A case
    locked at WIN is held to it under every compiler; a door whose recorded commit is over its budget
    too is over it by the compiler, and is held to grow no further, its distance printed."""
    then = row.get("reading")
    if not then or build_moved(case_id, row, reading, ""):
        return grade_ceiling(case_id, row, reading, remeasure, owed=owed)
    held = compiler_row(row, reading)
    if held is row:
        return grade_ceiling(case_id, row, reading, remeasure, owed=owed)
    now, was = reading_compiler(reading), reading_compiler(then)
    said = (f"{case_id}: wz text {reading['wz_text']} against zenoh-pico {reading['pico_text']} as the same "
            f"build, both compiled by {now}")
    locked_win = "verdict" in row and row_target(row) == TARGET_WIN
    if locked_win and verdict_size(reading["wz_text"], reading["pico_text"]) != "WIN":
        return [f"{said}. The case is locked at WIN (since {then['date']}, by {was}); {CEILING_NO_BUDGET}"], []
    notes: list[str] = []
    if held is None and recorded is not None:
        if reading_compiler(recorded) != now or recorded.get(COMMIT) != then.get(COMMIT):
            return [f"{said}: the reading given as its recorded commit's is of {recorded.get(COMMIT)} by "
                    f"{reading_compiler(recorded)}, not of {then.get(COMMIT)} by {now}"], []
        notes.append(f"{case_id}: commit {then[COMMIT][:12]} reads {recorded['wz_text']} against "
                     f"{recorded['pico_text']} by {now}, and read {then['wz_text']} against {then['pico_text']} by "
                     f"{was}: the compiler's part, held by nothing. Add its reading to the row's `{OTHERS}`: "
                     f"{json.dumps(recorded)}")
        held = row_from(row, recorded)
    if held is not None:
        found, more = grade_ceiling(case_id, held, reading, remeasure, owed=owed)
        return found, notes + more
    door = reading.get(DOOR_BYTES)
    if locked_win or ("verdict" in row and within_budget(row["budget"], reading)):
        return [], [f"{said}: its lock holds; the row has no reading by that compiler"]
    if "verdict" in row and door is None:
        return [f"{said}. The door is locked at its budget of {row['budget']} bytes, and this run read no "
                f"library without it, so what the door adds is not known"], []
    over = (f"; the door adds {door} bytes, {door - row['budget']} over its budget of {row['budget']}"
            if "verdict" in row else "")
    return [f"{said}{over}. The row was read by {was}, and no reading of it is by this run's compiler, so what "
            f"of a change is the library's is not known: build commit {then.get(COMMIT, 'not stated')} with this "
            f"compiler and grade beside its reading"], []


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
                budget: int | None = None, landing: dict | None = None, owes: list | None = None) -> dict:
    """The row a reading sets (`target_row`); a reading of a build statement's library names the
    landing whose build it measures, `landing` when the caller knows it (the row's own, for a
    reading of the same build), else the unnamed form, which is to be filled in. A ratchet keeps the
    ids of the growth the row it replaces owes (`owes`), so a re-lock never takes it into the case's
    bound; a lock owes nothing."""
    row = target_row(reading, debt, target, budget)
    if BUILD_DIGEST in reading:
        row[LANDING] = dict(landing) if landing else dict(LANDING_UNNAMED)
    if owes and "ratio_at_most" in row:
        row[OWES] = list(owes)
    return row


def case_width(case_id: str) -> str | None:
    found = CASE_WIDTH.search(case_id)
    return found.group(1) if found else None


def table_owed(table: object) -> dict:
    """The growth a table states to be taken back (`OWED`), id -> item; empty for a table that
    states none, or none `owed_findings` accepts."""
    owed = table.get(OWED) if isinstance(table, dict) else None
    return owed if isinstance(owed, dict) else {}


def owed_bytes(case_id: str, row: dict, owed: dict) -> int:
    """The bytes of text a well-formed row owes at its case's width, by the items of `owed` (the
    table's, `table_owed`) it names."""
    width = case_width(case_id)
    return sum(owed[item_id][width] for item_id in row.get(OWES) or []) if width else 0


def owed_target(case_id: str, row: dict, owed: dict) -> float | None:
    """The ratio a well-formed ratchet row's case reads once every growth it owes is taken back: its
    reading's text less the bytes owed at its width, over the same zenoh-pico text, rounded up as a
    ratchet is; None for a row that owes nothing."""
    if not row.get(OWES):
        return None
    reading = row["reading"]
    return ceil_ratio(reading["wz_text"] - owed_bytes(case_id, row, owed), reading["pico_text"])


def owes_findings(case_id: str, row: dict) -> list[str]:
    """What keeps a row's `owes` from naming the growth it is to take back: owes beside no ratchet
    set from a reading (a lock owes nothing, an unfilled row has no reading), a case of no width, or
    no list of ids of the form `WR-1`, each once (a row that owes none states no `owes`). Whether
    the table states each id is the table's finding (`owed_findings`)."""
    if OWES not in row:
        return []
    reading = row.get("reading")
    if row.get("ratio_at_most") is None or not isinstance(reading, dict):
        return [f"{case_id}: a row owes growth only beside a ratchet set from a reading: a lock owes "
                f"nothing, and an unfilled row has no reading to take it back from"]
    if case_width(case_id) is None:
        return [f"{case_id}: growth is owed by width ({', '.join(OWED_WIDTHS)}), and the case names none"]
    owes = row[OWES]
    if not isinstance(owes, list) or not owes:
        return [f"{case_id}: its `{OWES}` is the list of the ids of the growths it is to take back; a "
                f"row that owes none states no `{OWES}`"]
    out: list[str] = []
    seen: set[str] = set()
    for item_id in owes:
        if not (isinstance(item_id, str) and OWED_ID.fullmatch(item_id)):
            out.append(f"{case_id}: it owes {item_id!r}, which is no id of the form WR-1")
        elif item_id in seen:
            out.append(f"{case_id}: it owes {item_id} twice")
        else:
            seen.add(item_id)
    return out


def owed_item_findings(item_id: object, item: object) -> list[str]:
    """What keeps one entry of the table's `owed` from registering a growth: an id not of the form
    `WR-1`, or an item that is not exactly `OWED_KEYS` (a landing and a lane named, a positive byte
    count at each width)."""
    out: list[str] = []
    if not (isinstance(item_id, str) and OWED_ID.fullmatch(item_id)):
        out.append(f"the owed id {item_id!r} is not of the form WR-1")
    if not isinstance(item, dict) or set(item) != set(OWED_KEYS):
        return out + [f"the owed item {item_id!r} states exactly {', '.join(OWED_KEYS)}"]
    for width in OWED_WIDTHS:
        if type(item[width]) is not int or item[width] <= 0:
            out.append(f"the owed item {item_id!r} states no positive byte count at {width}")
    for key in ("landing", "lane"):
        if not isinstance(item[key], str) or not item[key].strip():
            out.append(f"the owed item {item_id!r} names no {key}")
    return out


def owed_findings(table: dict) -> list[str]:
    """What keeps a table's `owed` from being the one statement of the growth its rows owe: an
    `owed` that is no object or an empty one (a table that owes none states none), a malformed item
    (`owed_item_findings`), an id a row owes that `owed` does not state, an id no row owes, and a
    row whose items owe its reading's whole text at its width. A row's own `owes` is held by
    `owes_findings`; a row whose `owes` is no list of ids is left to it."""
    where = HOST_CEILING.relative_to(ROOT).as_posix()
    if OWED in table and (not isinstance(table[OWED], dict) or not table[OWED]):
        return [f"{where}: its `{OWED}` is the object of the growths registered to be taken back, id -> "
                f"item; a table that owes none states no `{OWED}`"]
    owed = table_owed(table)
    out = [f"{where}: {finding}" for item_id, item in owed.items() for finding in owed_item_findings(item_id, item)]
    stated = {item_id for item_id, item in owed.items() if not owed_item_findings(item_id, item)}
    owed_by: set[str] = set()
    for case_id, row in sorted(ceiling_rows(table).items()):
        owes = row.get(OWES) if isinstance(row, dict) else None
        if not isinstance(owes, list) or not all(isinstance(item_id, str) for item_id in owes):
            continue
        owed_by.update(owes)
        unstated = [item_id for item_id in owes if item_id not in owed]
        if unstated:
            out.append(f"{case_id}: it owes {', '.join(unstated)}, which {where} does not state under `{OWED}`")
            continue
        reading = row.get("reading")
        if (case_width(case_id) and set(owes) <= stated and isinstance(reading, dict)
                and type(reading.get("wz_text")) is int and owed_bytes(case_id, row, owed) >= reading["wz_text"]):
            out.append(f"{case_id}: it owes {owed_bytes(case_id, row, owed)} bytes, no less than its "
                       f"reading's whole text")
    out += [f"{where}: no row owes {item_id}: an item every row has paid leaves `{OWED}` in the commit "
            f"that locks the last of them lower" for item_id in sorted(set(owed) - owed_by)]
    return out


def top_findings(table: dict) -> list[str]:
    """The keys of a table that are none of `TABLE_KEYS`."""
    where = HOST_CEILING.relative_to(ROOT).as_posix()
    return [f"{where} has the unknown key {key!r}" for key in sorted(set(table) - TABLE_KEYS)]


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
    beside = [BUILD_DIGEST, COMMIT, WZ_COMPILER] + ([DOOR_BYTES] if door else [])
    if not isinstance(reading, dict) or not set(READING_KEYS) <= set(reading) <= {*READING_KEYS, *beside}:
        return [f"{case_id}: its reading must state exactly {', '.join(READING_KEYS)}, and may state "
                f"{', '.join(beside)}"]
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
    if COMMIT in reading and not (isinstance(reading[COMMIT], str) and COMMIT_FORM.fullmatch(reading[COMMIT])):
        out.append(f"{case_id}: its reading's {COMMIT} is not a commit of wz (40 hex digits)")
    if not out and WZ_COMPILER in reading and reading[WZ_COMPILER] != reading_compiler(reading):
        out.append(f"{case_id}: its reading compares two compilers, wz's library by {reading[WZ_COMPILER]!r} "
                   f"and zenoh-pico by {reading_compiler(reading)!r}")
    return out


def others_findings(case_id: str, row: dict) -> list[str]:
    """What keeps a row's `OTHERS` from being its readings of other compilers: no list, or an empty
    one, beside a reading; a reading malformed, naming no commit or no compiler of wz's side, of a
    compiler the row has already, or of another build than the row's; or, beside a lock at WIN, a
    reading that is no WIN."""
    if OTHERS not in row:
        return []
    then, others = row.get("reading"), row[OTHERS]
    if not isinstance(then, dict) or not isinstance(others, list) or not others:
        return [f"{case_id}: its `{OTHERS}` is the list of its readings by other compilers than its reading's; "
                f"a row with none, or with no reading, states no `{OTHERS}`"]
    door = row_target(row) == TARGET_BUDGET
    out = reading_findings(case_id, then, door)
    for one in others:
        out += reading_findings(case_id, one, door)
    if out:
        return out
    read = {reading_compiler(then)}
    for one in others:
        by = reading_compiler(one)
        if COMMIT not in one or WZ_COMPILER not in one:
            out.append(f"{case_id}: its reading by {by} names no {COMMIT} or no {WZ_COMPILER}")
        if by in read:
            out.append(f"{case_id}: it has two readings by {by}")
        read.add(by)
        if one.get(BUILD_DIGEST) != then.get(BUILD_DIGEST):
            out.append(f"{case_id}: its reading by {by} is of another build than its reading")
        if ("verdict" in row and row_target(row) == TARGET_WIN
                and verdict_size(one["wz_text"], one["pico_text"]) != "WIN"):
            out.append(f"{case_id}: the row is locked at WIN beside a reading by {by} that is no WIN")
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
    sets = ceiling_row(reading, row.get("debt"), row_target(row), row.get("budget"), owes=row.get(OWES))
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
    out += owes_findings(case_id, row)
    out += others_findings(case_id, row)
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
    out: list[str] = top_findings(table)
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
    return out + owed_findings(table)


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
                  win_closes_debt: bool = True, owed: dict | None = None) -> tuple[list[str], list[str]]:
    """The findings and the notes for one case's reading against its well-formed row, by the
    target the row states. Pure, so the selftest can drive it. `remeasure` is the command of the
    lane that measures the case, which an unfilled row names as the one that prints the row again.
    `table` is the file the row is in, which an unfilled row's finding names. `win_closes_debt`
    says whether a reading that reaches WIN closes the row's debt: a case's does, while an area of
    the size ledger (`size_ledger_gate.py`) is one part of its case's debt and closes nothing alone.
    A door's row is graded on its budget first: within it, the row is to be locked whatever the
    ratio, since the ratio moves with the library under the door too. `owed` is the growth the
    table states (`table_owed`), which a row that owes some is graded beside: an id the row owes
    that it does not state is a finding."""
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
                     f"tolerance; commit the tighter row, each id it paid taken out of its `{OWES}`: "
                     f"{format_row(case_id, ceiling_row(reading, debt, target, budget, landing, row.get(OWES)))}")
    owes = row.get(OWES) or []
    unstated = [item_id for item_id in owes if item_id not in (owed or {})]
    if unstated:
        findings.append(f"{case_id}: its row owes {', '.join(unstated)}, and the growth it is graded "
                        f"beside states no such item under `{OWED}` of {table.relative_to(ROOT)}")
    elif owes:
        notes.append(f"{case_id}: ratio {ratio:.4f} against its ratchet {at_most}; it owes "
                     f"{owed_bytes(case_id, row, owed)} bytes of registered growth ({', '.join(owes)}), "
                     f"and its target with that taken back is {owed_target(case_id, row, owed)}")
    return findings, notes


def view_cell(case_id: str) -> dict | None:
    """The cell of a case of the Windows lanes: its width (`arch`), the C runtime arm of zenoh-pico
    it is built in (`crt`: `mt` multi-threaded, `st` single-threaded) and its form (`release`, the
    DLL whole; `api`, its like-for-like twin; `api-with-<feature>`, one feature over the twin);
    None for a case of no such name."""
    found = VIEW_CASE.fullmatch(case_id)
    if found is None or (found["form"] == "release" and found["feature"]):
        return None
    form = found["form"] + (f"-with-{found['feature']}" if found["feature"] else "")
    return {"arch": found["arch"], "crt": "st" if found["st"] else "mt", "form": form}


def view_rule(row: dict) -> object:
    """A well-formed row's rule as the view states it: `win` (locked at WIN), `{"budget": b}` (a door
    locked at its budget), `{"ratio_at_most": r}` (a ratchet) or `unfilled`."""
    if "verdict" in row:
        return TARGET_WIN if row["verdict"] == LOCKED[TARGET_WIN] else {"budget": row["budget"]}
    if row.get("ratio_at_most") is None:
        return UNFILLED
    return {"ratio_at_most": row["ratio_at_most"]}


def ceiling_view(table: dict | None) -> tuple[dict, list[str]]:
    """The view of the table a consumer reads (`VIEW_SCHEMA`) in place of the file: per case of the
    Windows lanes, in the order of its id, its cell (`view_cell`), its target, its rule
    (`view_rule`), its debt, its reading's five facts, what it owes and the ratio it reads once that
    is taken back (`owed_target`); or, for a table of another schema, a malformed row
    (`row_findings`, against the target the row states), a case of the Windows lanes whose name
    gives no cell, or growth owed that the table does not hold (`owed_findings`), no view and the
    findings that refuse it."""
    where = HOST_CEILING.relative_to(ROOT).as_posix()
    if not isinstance(table, dict) or table.get("schema") != HOST_CEILING_SCHEMA:
        return {}, [f"{where} is not schema {HOST_CEILING_SCHEMA}"]
    rows = ceiling_rows(table)
    owed = table_owed(table)
    findings = top_findings(table) + owed_findings(table)
    if findings:
        return {}, findings
    cases: list[dict] = []
    for case_id, row in sorted(rows.items()):
        if "-windows-" not in case_id:
            continue
        cell = view_cell(case_id)
        if cell is None:
            findings.append(f"{case_id}: a case of the Windows lanes whose name gives no cell of the view")
            continue
        found = row_findings(case_id, row, row_target(row) if isinstance(row, dict) else TARGET_WIN)
        if found:
            findings += found
            continue
        reading = row.get("reading")
        cases.append({"case": case_id, **cell, "target": row_target(row), "rule": view_rule(row),
                      "debt": row.get("debt"),
                      "reading": {key: reading[key] for key in READING_KEYS} if isinstance(reading, dict) else None,
                      "owed": [{"id": item_id, **owed[item_id]} for item_id in row.get(OWES) or []],
                      "ratio_after_owed": owed_target(case_id, row, owed)})
    if findings:
        return {}, findings
    return {"schema": VIEW_SCHEMA, "cases": cases}, []


def table_shape() -> str:
    """The shape of a table of this schema: its own keys, the keys of a row, of a reading, of a
    landing and of an owed item, and the targets and verdicts a row states."""
    shape = {"table": sorted(TABLE_KEYS), "row": sorted(ROW_KEYS), "reading": list(READING_KEYS), "reading_beside": [DOOR_BYTES, BUILD_DIGEST, COMMIT, WZ_COMPILER],
             "landing": list(LANDING_KEYS), "owed": list(OWED_KEYS), "targets": [TARGET_WIN, *NO_WIN_TARGETS],
             "locked": sorted(LOCKED.values())}
    return json_digest(shape)


def view_shape(view: object) -> str:
    """The shape of a view: every path its values sit at, each with the type of a value there."""
    paths: set[str] = set()

    def walk(value: object, at: str) -> None:
        if isinstance(value, dict):
            for key, inner in value.items():
                walk(inner, f"{at}.{key}")
        elif isinstance(value, list):
            for inner in value:
                walk(inner, f"{at}[]")
        paths.add(f"{at}:{type(value).__name__}")

    walk(view, "")
    return json_digest(sorted(paths))


def json_digest(value: object) -> str:
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(",", ":")).encode()).hexdigest()[:16]


# The shape each version names, recorded when the version was set: a shape that moved under a
# version that did not is red in the selftest, so a reader never meets two shapes under one name.
TABLE_SHAPES = {3: "64e8e0dc7ce3e500"}
VIEW_SHAPES = {VIEW_SCHEMA: "a21a66a5b5f188e2"}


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

    # A lane that builds both sides in one run: a reading is compared within its own compiler.
    base, tip = "c" * 40, "d" * 40

    def by(wz: int, compiler: str, commit: str = tip, door_bytes: int | None = None, pico: int = 1_000_000) -> dict:
        return ceiling_reading(wz, pico, "6a881c21dad1", f"{compiler}; cmake version 4.5.1", "2026-12-24",
                               door_bytes, commit=commit, wz_compiler=compiler)

    held = ceiling_row(by(2_520_000, then, base), debt)
    expect("a reading of the row's own compiler is graded as any reading is",
           grade_by_compiler("t", held, by(2_530_000, then)) == ([], [])
           and len(grade_by_compiler("t", held, by(2_600_000, then))[0]) == 1)
    alone, _ = grade_by_compiler("t", held, by(2_530_000, now))
    expect("a ratchet read by a compiler it has no reading of is a finding that names the commit to build",
           len(alone) == 1 and base in alone[0] and then in alone[0] and now in alone[0])
    # The new compiler makes the library a tenth larger; the tip adds nothing, then 3 percent.
    moved_record = by(2_772_000, now, base)
    same, same_notes = grade_by_compiler("t", held, by(2_772_000, now), recorded=moved_record)
    grew, _ = grade_by_compiler("t", held, by(2_856_000, now), recorded=moved_record)
    expect("the commit to build is the row's where a ratchet has no reading by the compiler, and none where it "
           "has one, where the case is unfilled or where the library is of another build",
           commit_to_build("t", held, by(2_530_000, now)) == base
           and commit_to_build("t", held, by(2_530_000, then)) is None
           and commit_to_build("t", {**held, OTHERS: [moved_record]}, by(2_530_000, now)) is None
           and commit_to_build("t", {"ratio_at_most": None}, by(2_530_000, now)) is None
           and commit_to_build("t", held, {**by(2_530_000, now), BUILD_DIGEST: "sha256:" + "a" * 64}) is None)
    expect("beside its recorded commit built by the new compiler, the compiler's part passes and is printed "
           "with the reading to add, and the library's own growth fails",
           same == [] and len(same_notes) == 1 and json.dumps(moved_record) in same_notes[0]
           and len(grew) == 1 and "over its ratchet 2.772 " in grew[0])
    shrunk_record = by(2_268_000, now, base)
    hidden, _ = grade_by_compiler("t", held, by(2_400_000, now), recorded=shrunk_record)
    expect("a growth a smaller compiler would hide under the row's old bound fails",
           len(hidden) == 1 and "over its ratchet 2.268 " in hidden[0])
    expect("a recorded reading of another commit, or by another compiler, is no answer",
           all(len(grade_by_compiler("t", held, by(2_772_000, now), recorded=one)[0]) == 1
               for one in (by(2_772_000, now, tip), by(2_772_000, then, base))))
    both = {**held, OTHERS: [moved_record]}
    expect("once the row holds that reading it is graded beside it with no build of the commit",
           row_findings("t", both) == [] and grade_by_compiler("t", both, by(2_780_000, now)) == ([], [])
           and len(grade_by_compiler("t", both, by(2_856_000, now))[0]) == 1
           and grade_by_compiler("t", both, by(2_530_000, then)) == ([], []))
    locked = ceiling_row(by(990_000, then, base), debt)
    expect("a case locked at WIN is judged on the run's two sides by any compiler: a WIN passes, a LOSS fails "
           "even beside a recorded commit that loses too",
           grade_by_compiler("t", locked, by(995_000, now))[0] == []
           and len(grade_by_compiler("t", locked, by(1_010_000, now))[0]) == 1
           and len(grade_by_compiler("t", locked, by(1_010_000, now), recorded=by(1_020_000, now, base))[0]) == 1)
    door_row = ceiling_row(by(2_000_000, then, base, 19_000), None, TARGET_BUDGET, 20_000)
    expect("a door locked at its budget and within it by a new compiler passes, and one over it alone is a "
           "finding that names the commit to build",
           grade_by_compiler("t", door_row, by(2_000_000, now, door_bytes=19_900))[0] == []
           and base in grade_by_compiler("t", door_row, by(2_000_000, now, door_bytes=20_100))[0][0]
           and "is not known" in grade_by_compiler("t", door_row, by(2_000_000, now))[0][0])
    expect("a lock the run's two sides answer needs no commit built, and a door over its budget does",
           commit_to_build("t", locked, by(1_010_000, now)) is None
           and commit_to_build("t", door_row, by(2_000_000, now, door_bytes=19_900)) is None
           and commit_to_build("t", door_row, by(2_000_000, now)) is None
           and commit_to_build("t", door_row, by(2_000_000, now, door_bytes=20_100)) == base)
    by_compiler, by_compiler_notes = grade_by_compiler(
        "t", door_row, by(2_010_000, now, door_bytes=20_100), recorded=by(2_009_000, now, base, 20_050))
    by_code, _ = grade_by_compiler("t", door_row, by(2_010_000, now, door_bytes=20_100),
                                   recorded=by(2_009_000, now, base, 19_950))
    expect("a door over its budget whose recorded commit is over it too is reported and does not fail, and one "
           "whose recorded commit is within it fails",
           by_compiler == [] and any("100 over its budget" in note for note in by_compiler_notes)
           and len(by_code) == 1 and "100 over its budget of 20000" in by_code[0])
    expect("readings of other compilers that are none, name no commit, repeat a compiler, compare two "
           "compilers, are of another build, or lose beside a lock at WIN are refused",
           all(row_findings("t", {**row, OTHERS: others}) != [] for row, others in (
               (held, []), (held, [{k: v for k, v in moved_record.items() if k != COMMIT}]),
               (held, [by(2_520_000, then)]), (held, [moved_record, moved_record]),
               (held, [{**moved_record, WZ_COMPILER: then}]), (held, [{**moved_record, COMMIT: "c1"}]),
               (held, [{**moved_record, BUILD_DIGEST: "sha256:" + "a" * 64}]),
               (locked, [by(1_010_000, now, base)])))
           and row_findings("t", {"ratio_at_most": None, "debt": debt, OTHERS: [moved_record]}) != [])

    # The build a reading is of: an all-doors DLL's row, locked for the landing whose build it
    # measures, refuses growth of that build and grades no other build's size.
    built_then, built_now = "sha256:" + "a" * 64, "sha256:" + "b" * 64
    landing = {"commit": "0123456789", "why": "the host profile turned three doors on"}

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
    expect(f"the table's shape is the one schema {HOST_CEILING_SCHEMA} was recorded with ({table_shape()}): a "
           "change of the shape moves the schema and records its shape",
           TABLE_SHAPES.get(HOST_CEILING_SCHEMA) == table_shape())

    # The growth the table states, the rows that owe it, and the target a row reads once it is taken back.
    owed = {"WR-1": {"landing": "0123456789", "x64": 30_000, "x86": 20_000, "lane": "one reader"},
            "WR-2": {"landing": "abcdef0123", "x64": 10_000, "x86": 5_000, "lane": "one writer"}}
    owes = ["WR-1", "WR-2"]

    def win_rd(wz: int) -> dict:
        return ceiling_reading(wz, 400_000, "6a881c21dad1", f"{now}; cmake version 4.5.1", "2026-12-12")

    def owing_table(cases: dict, stated: object = owed) -> dict:
        return {"schema": HOST_CEILING_SCHEMA, "cases": cases, **({} if stated is None else {OWED: stated})}

    owing = ceiling_row(win_rd(1_000_000), None, TARGET_RATCHET, owes=owes)
    expect("a ratchet row keeps the ids of the growth it owes, and owes its target the reading less the bytes "
           "the table states at its width",
           owing[OWES] == owes and row_findings("pico-release-windows-x64", owing, TARGET_RATCHET) == []
           and owed_target("pico-release-windows-x64", owing, owed) == ceil_ratio(960_000, 400_000) == 2.4
           and owed_target("pico-release-windows-x86", owing, owed) == ceil_ratio(975_000, 400_000)
           and owed_target("pico-release-windows-x64", {k: v for k, v in owing.items() if k != OWES}, owed) is None)
    _, owing_notes = grade_ceiling("pico-release-windows-x64", owing, win_rd(1_000_000), owed=owed)
    over_owing, _ = grade_ceiling("pico-release-windows-x64", owing, win_rd(1_100_000), owed=owed)
    expect("a row that owes growth is graded on its bound and prints beside it the target with the growth taken "
           "back, naming each item",
           any("its target with that taken back is 2.4" in note and "WR-1, WR-2" in note and "40000 bytes" in note
               for note in owing_notes)
           and len(over_owing) == 1 and "refuses growth" in over_owing[0])
    unstated_all, _ = grade_ceiling("pico-release-windows-x64", owing, win_rd(1_000_000))
    unstated_one, _ = grade_ceiling("pico-release-windows-x64", owing, win_rd(1_000_000), owed={"WR-1": owed["WR-1"]})
    expect("a row graded beside growth that does not state an id it owes is a finding naming the id",
           len(unstated_all) == 1 and "owes WR-1, WR-2" in unstated_all[0]
           and len(unstated_one) == 1 and "owes WR-2," in unstated_one[0])
    _, tighter_owing = grade_ceiling("pico-release-windows-x64", owing, win_rd(900_000), owed=owed)
    expect("the tighter row a smaller reading prints keeps the ids the row owes, and a lock owes nothing",
           any(json.dumps(owes) in note for note in tighter_owing)
           and OWES not in ceiling_row(win_rd(300_000), "debt-known", owes=owes))
    rows_refused = [
        {**owing, OWES: []},
        {**owing, OWES: "WR-1"},
        {**owing, OWES: ["WR-1", "WR-1"]},
        {**owing, OWES: ["wr1"]},
        {**owing, OWES: [{"id": "WR-1", **owed["WR-1"]}]},
        {"target": TARGET_RATCHET, "ratio_at_most": None, OWES: owes},
    ]
    expect("an owes that is empty or no list, an id twice, of another form or written as its item, and owes "
           "beside no reading or in a case of no width, are refused by the row",
           all(row_findings("pico-release-windows-x64", bad, TARGET_RATCHET) != [] for bad in rows_refused)
           and row_findings("pico-peer-all", owing, TARGET_RATCHET) != [])
    pair = {"pico-release-windows-x64": owing, "pico-release-windows-x86": owing}
    pair_targets = {case_id: TARGET_RATCHET for case_id in pair}
    orphaned = owing_table(pair, {**owed, "WR-3": {**owed["WR-1"], "lane": "a third"}})
    missing = owing_table(pair, {"WR-1": owed["WR-1"]})
    expect("a table that states each id its rows owe once, and no other, holds them; one that owes none "
           "states no owed",
           owed_findings(owing_table(pair)) == [] and table_findings(owing_table(pair), pair_targets) == []
           and owed_findings(owing_table({"pico-release-windows-x64": ceiling_row(win_rd(1_000_000), None,
                                                                                   TARGET_RATCHET)}, None)) == [])
    expect("an id no row owes, and an id a row owes that the table does not state, are refused by name",
           owed_findings(orphaned) == [f"{HOST_CEILING.relative_to(ROOT).as_posix()}: no row owes "
                                       f"WR-3: an item every row has paid leaves `{OWED}` in the "
                                       f"commit that locks the last of them lower"]
           and len(owed_findings(missing)) == 2 and all("owes WR-2," in f for f in owed_findings(missing))
           and table_findings(orphaned, pair_targets) != [] and table_findings(missing, pair_targets) != []
           and len(owed_findings(owing_table({}))) == 2)
    tables_refused = [
        owing_table(pair, {}),
        owing_table(pair, [owed["WR-1"], owed["WR-2"]]),
        owing_table(pair, {**owed, "WR-1": {**owed["WR-1"], "x86": 0}}),
        owing_table(pair, {**owed, "WR-1": {k: v for k, v in owed["WR-1"].items() if k != "lane"}}),
        owing_table(pair, {**owed, "WR-1": {**owed["WR-1"], "id": "WR-1"}}),
        owing_table(pair, {**owed, "WR-1": {**owed["WR-1"], "landing": " "}}),
        owing_table(pair, {**owed, "WR-1": {**owed["WR-1"], "x64": 1_000_000}}),
        owing_table({**pair, "pico-release-windows-x64": {**owing, OWES: ["wr1"]}}, {**owed, "wr1": owed["WR-1"]}),
    ]
    expect("an owed that is empty or no object, an item with a byte count that is no positive number, a key "
           "missing or more, a landing unnamed, an id of another form, and items that owe a row's whole text, "
           "are refused by the table",
           all(owed_findings(bad) != [] for bad in tables_refused))
    expect("a table with a key it does not know is refused",
           table_findings({**owing_table(pair), "owed_by_row": {}}, pair_targets) != [])
    expect("a table of schema 1 is refused by the gate and gives no view",
           table_findings({"schema": 1, "cases": {}}, {}) != []
           and ceiling_view({"schema": 1, "cases": {}}) == ({}, [f"{HOST_CEILING.relative_to(ROOT).as_posix()} "
                                                                f"is not schema {HOST_CEILING_SCHEMA}"]))

    # The view, over a table that states every form of row.
    synthetic = owing_table({
        "pico-release-windows-x64": owing, "pico-release-windows-x86": owing,
        "pico-release-st-windows-x64": {"target": TARGET_RATCHET, "ratio_at_most": None},
        "pico-api-windows-x64": ceiling_row(win_rd(300_000), "debt-known"),
        "pico-api-windows-x86": ceiling_row(win_rd(500_000), "debt-known"),
        "pico-api-windows-x64-with-door": ceiling_row(rd(2_000_000, then, door_bytes=19_000), None, TARGET_BUDGET,
                                                      20_000),
        "pico-client": ceiling_row(win_rd(300_000), "debt-known")})
    view, view_found = ceiling_view(synthetic)
    by_case = {case["case"]: case for case in view.get("cases", [])}
    expect("the view names each case of the Windows lanes by its cell and leaves the Linux cases out",
           view_found == [] and view["schema"] == VIEW_SCHEMA and "pico-client" not in by_case
           and {k: by_case["pico-release-st-windows-x64"][k] for k in ("arch", "crt", "form")}
           == {"arch": "x64", "crt": "st", "form": "release"}
           and {k: by_case["pico-api-windows-x64-with-door"][k] for k in ("arch", "crt", "form")}
           == {"arch": "x64", "crt": "mt", "form": "api-with-door"}
           and view_cell("pico-release-windows-x64-with-door") is None)
    expect("the view states each rule, the debt, the reading's five facts, the items a case owes and the target "
           "with them taken back",
           by_case["pico-api-windows-x64"]["rule"] == TARGET_WIN
           and by_case["pico-api-windows-x86"]["rule"] == {"ratio_at_most": ceil_ratio(500_000, 400_000)}
           and by_case["pico-api-windows-x86"]["debt"] == "debt-known"
           and by_case["pico-release-st-windows-x64"]["rule"] == UNFILLED
           and by_case["pico-release-st-windows-x64"]["reading"] is None
           and by_case["pico-api-windows-x64-with-door"]["rule"] == {"budget": 20_000}
           and set(by_case["pico-release-windows-x86"]["reading"]) == set(READING_KEYS)
           and by_case["pico-release-windows-x86"]["owed"] == [{"id": item_id, **owed[item_id]} for item_id in owes]
           and by_case["pico-release-windows-x86"]["ratio_after_owed"] == ceil_ratio(975_000, 400_000)
           and by_case["pico-api-windows-x64"]["owed"] == []
           and by_case["pico-api-windows-x64"]["ratio_after_owed"] is None)
    expect("a table with a malformed row, a case of the Windows lanes whose name gives no cell, an id owed and "
           "not stated, or an id stated and not owed, gives no view",
           ceiling_view({**synthetic, "cases": {**synthetic["cases"],
                                                "pico-release-windows-x86": {**owing, OWES: []}}})[1] != []
           and ceiling_view({**synthetic, "cases": {**synthetic["cases"], "pico-odd-windows-x64": owing}})[1] != []
           and ceiling_view({**synthetic, OWED: {"WR-1": owed["WR-1"]}}) == ({}, owed_findings(
               {**synthetic, OWED: {"WR-1": owed["WR-1"]}}))
           and ceiling_view(orphaned)[0] == {})
    expect(f"the view's shape is the one {VIEW_SCHEMA} was recorded with ({view_shape(view)}): a change of the "
           "view is a new view schema",
           VIEW_SHAPES.get(VIEW_SCHEMA) == view_shape(view))
    committed, committed_found = ceiling_view(load_ceiling())
    expect("the committed table gives its view, and each case's target with its owed growth taken back is its "
           "reading less the bytes owed at its width",
           committed_found == [] and committed.get("schema") == VIEW_SCHEMA and committed.get("cases")
           and all(case["ratio_after_owed"] == (ceil_ratio(case["reading"]["wz_text"]
                                                           - sum(item[case["arch"]] for item in case["owed"]),
                                                           case["reading"]["pico_text"]) if case["owed"] else None)
                   for case in committed.get("cases", [])))
    print(f"  pico-host-ceiling selftest: {'PASS' if not fails else f'{fails} FAIL'}")
    return 1 if fails else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--view", "--json"]:
        view, findings = ceiling_view(load_ceiling())
        for finding in findings:
            print(f"  pico-host-ceiling view REFUSED: {finding}", file=sys.stderr)
        if findings:
            return 2
        print(json.dumps(view, indent=1))
        return 0
    print(__doc__.split("Usage:")[1], file=sys.stderr)
    return 64


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
