#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- every form of main compiles: the postsubmit tier's part of the forms.

    postsubmit_forms.py --start          take a turn apart from the caller, and end
    postsubmit_forms.py --ask            take a turn now, in this process
    postsubmit_forms.py --judge <commit> the turn's judging, asked of that commit's own copy by --ask
    postsubmit_forms.py --show           what the tier knows, a hole or a red in it said as red
    postsubmit_forms.py --rows <file>    write the red forms as rows of that copy of deploy/red-lanes.json
    postsubmit_forms.py --plan           print the units a turn of bx's after-landing set of the forms judges
    postsubmit_forms.py --plan-lanes     print those a turn of the set of the lanes judges
    postsubmit_forms.py --selftest

## Why

No form is compiled on a landing's way. The forms a landing reaches, and those no rule knows to ask for, are
compiled here, after the landing and in front of nothing. This is the one place that does it.

Until 2026-12-25 pre-push gate 1l compiled the first 30 before the landing, and every item behind waited for it, as
the queue judges one candidate at a time: of 42 candidates on 2026-12-24 the median took 841 s to derive and judge. The
owner moved it here once each of ten landings had its turn started, and it goes back (the commit that took the gate out
is one revert) if half a day shows landings no faster.

## A turn

One runs at a time in a clone and one more waits (`queue_forms.turn`); scripts/land.sh starts one after each
submission and scripts/postsubmit.sh takes one at each tip it judges, so none needs a machine of its own. It judges
main's newest tip:

1. What main gained since the last tip read is read as one change, for every form it asks for (`leg_forms.forms`):
   those forms are OWED.
2. The red forms, every owed one, and those of the package one of whose forms has gone longest without an answer,
   which no landing may ever ask for, are compiled as one set.
3. A form that compiled over the same command and the same inputs (`leg_forms.read_key`, the derivation its bx unit
   is given) is answered by that verdict and compiled no more. One whose run read past those inputs answers its own
   tree and no other (`leg_forms.judged_key`). The verdicts are this tier's receipts, beside its
   others in the clone's store; bx's own cache is not asked and not changed.

A turn has no count and no clock. How many units run at once is what bx finds free, and it holds no landing back: its
units ask for the fleet's lowest band (`queue_forms.BAND`), of which bx starts none that would delay a waiting run of a
higher one, and it takes the place back between two units when such a run waits (bx RFC 0114, 4.2; 0090, 4.6). Main
moves faster than its forms compile, so what is said of a tip is how old the oldest answer is and how many forms have none.

## Whose code judges a tip

The tip's own. A turn may wait an hour behind another in a worktree whose session or landing moves it to another
commit meanwhile, and a tree older than main refuses main's lanes (on 2026-12-25 two turns judged none of `LANES`: the
planner that ran named a lane the tip did not have) or loses a module it was to import. So the process that waits
holds all it needs (`queue_forms.started`), and when its turn comes it moves the tier's own worktree of the clone
to main's tip (`queue_forms.own_copy`, `COPY`, locked so that no sweep takes it) and has that copy's `--judge` do
the rest. bx is asked from it too.

## The lanes of a turn

A lane of `LANES` is judged at each turn beside the forms, in the same band, by `scripts/postsubmit.sh --only`:
its receipts are the lane's by the digest of what it reads, so a main that did not move them runs nothing, a failure
is confirmed once and its landing searched for, and the outcomes come back here (`--outcomes`). One already red is run
again only when what it reads moves, once, and keeps the landing it was charged to (`postsubmit.py`, "Flakes"). A lane
is one of them when a landing can break it and nothing else on the way of that landing runs it: zenoh on the cooperative
engine (E19), and the static gates (C0, a verdict a gate with what follows it, and C0s), which the hosted run judges at
the commits it is not cancelled at, and the tests of those gates with what each reads (C0wv).

## The plan of a turn bx takes

bx starts a turn of each set of `[land] after` of bx.toml after each landing by itself and keeps its answers. A plan says
which units one judges, at the commit `BX_LAND_TIP`, over what bx knows of each unit of its set (the file `BX_LAND_KNOWN`).

The lanes of `LANES` have a set of their own (`--plan-lanes`): every part of them that moved, and none while another turn
of the set runs, so main's tip is asked again when that one ends and not once for each landing meanwhile. A turn's
answers are read at its end, and on 2026-12-25 one of 1,517 units, 339 of them the lanes', had no end in 95 minutes: no
gate of main was heard of all day. What this leaves is the tip of a landing nothing lands after while a turn runs.

The forms' set (`--plan`) judges:

1. What `BX_LAND_BASE..BX_LAND_TIP` asks for, the base being the commit the turn before asked at: the forms the rules
   of `leg_forms` name; each leg of a lane of `LEG_LANES` built in one of those forms; each such leg of a package that uses
   a changed one, which names a feature around a changed line and turns it on (`leg_forms.users`).
2. Every unit that is red, and every one asked for before that got no answer.
3. Up to `FILL` of the rest. First, for `AHEAD` of them at most, the legs that turn such a feature on by another name,
   for what the last `LOOK_BACK` turns and this one read as changed: a leg of these that found no place waits some turns
   and not days, and the rest of `FILL` stays with those that nothing asks for. Then those of the packages that have gone
   longest without an answer: the parts of the lanes of `WAITING_LANES` are judged by this alone.

Beside its units it says, on standard error, how many legs those of a changed package's users are, and whether the turn
before ended, with how long after its commit its last answer came.

A unit whose last answer, a pass or a red, was of the same stamp is left out: the stamp is the digest of its command and
of every file it reads (`leg_forms.read_key`, a lane's own digest), which its line carries and bx hands back. An answer
of the whole tree (its run read past its inputs) is of no stamp. One that runs in another turn at the same stamp is left
to it. The first two parts are never cut: a change none of whose units is judged is what this tier exists against.

An author derives the same change's forms within a budget of memory (`nondefault_legs.py forms`), past which none are
listed. So a turn whose derivation held `tool_memory.NEAR_SHARE` of that budget or more has a unit `MEMORY_UNIT` that
fails and says both numbers, and the next derivation under it has one that passes.

## A red form

It is charged by git alone: of the landings after the last commit it compiled at, those that changed a file it reads. One
is the landing it starts failing at; of several each is said, the newest `SUSPECTS_NAMED`. No commit between is compiled:
the turn that halved them held the next landing's forms back for over an hour, a set of one form at a time (2026-12-25).
One the tier never saw compile is charged to nobody, and the landings since main asked for it are said. A failure in
which the compiler named no error is the machine's and is no verdict. It stays red until it compiles, or no leg names
it; once main has changed a file it reads, `--show` says it is to be asked again (`to_ask_again`), as no red.

## A hole is red

A layer that ends without an answer and says nothing is what this one replaces. So `--show`, which land.sh prints at
the end of a submission and in `--status`, says RED where the last turn got no answer at all, with why, where a
landing of main has gone `GRACE_SECS` with no turn at it or after it, and where a lane of `LANES` did not pass, ran
to no verdict or was never judged.

Exit codes: 0 answered, started, shown, or (--rows) nothing to write; 2 usage, or git or the file could not be
read; 10 (--rows) written.
"""

from __future__ import annotations

import argparse
import contextlib
import datetime as dt
import io
import json
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Callable, Iterable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import gate_ledger as ledger  # noqa: E402
import land_preflight as preflight  # noqa: E402
import leg_forms  # noqa: E402
import postsubmit  # noqa: E402
import queue_forms  # noqa: E402
import red_lanes  # noqa: E402
import row_table  # noqa: E402
import runci_plan  # noqa: E402
import tool_memory  # noqa: E402
from git_tree import FIXTURE_COMMIT_ENV, Fixture, GitError, GitTree, git  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
EXIT_OK, EXIT_USAGE, EXIT_WRITTEN = 0, 2, 10
#: The tier's directory in the clone's receipt store, and its files there.
HOME = ("postsubmit", "forms")
KNOWN, LOG = "known.json", "log"
MAIN_REF = "refs/wz/postsubmit-forms/main"
#: The set perf_landings.py plans, as bx.toml names it.
COUNTS_SET = "postsubmit-counts"
#: The lanes each turn judges beside the forms ("The lanes of a turn").
LANES = ("E19", "C0", "C0s", "C0wv")
#: The lanes a unit of which is a leg of a table, by the table: a landing asks for the legs of the forms it asks for.
LEG_LANES = {"C1bnl": row_table.LEGS_TABLE}
#: The lanes whose parts, `<package>.<feature>`, no landing asks for: each is judged when it has waited longest.
WAITING_LANES = ("C1bzr",)
#: How many units of the packages that waited longest a turn takes, so that what no landing asks for is judged too. A first
#: value, to be moved by the age of the oldest answer after ten landings. What it was set by, on 2026-12-25: 1,073 forms,
#: 1,150 legs of C1bnl and about 1,190 parts of C1bzr, so 86 turns answer each once where every one of them moved; main
#: took 27 to 59 landings in three hours of the day before, so that is four to ten hours; a form took 68 s of a machine
#: in the one turn measured, so 40 are 45 minutes of one place in the band everything else goes before.
FILL = 40
#: How many of those are the legs a change reaches by another name, and how many turns before this one are looked back at
#: for them. Over the seven landings of 2026-12-24 from 17:32 to 22:08 a change reached 0 to 115 such legs, 57 at the mean:
#: of 30 a turn, three turns' changes read, one waited three turns and none longer; with no turn looked back at, one waited
#: six; and with every place of `FILL` theirs, five of the seven turns judged nothing that waited longest.
AHEAD, LOOK_BACK = 30, 2
#: How many units one call of the lanes' reader names: they are one argument of its command line, which Linux holds to
#: 128 KB, and an id is some 40 bytes.
NAMED_AT_ONCE = 1000
#: What bx hands the plan of its after-landing set: the commit the turn before asked at, main's new tip, what is known.
BASE_ENV, TIP_ENV, KNOWN_ENV = "BX_LAND_BASE", "BX_LAND_TIP", "BX_LAND_KNOWN"
#: The unit that says a change's derivation came near the budget of the tool that derives it for its author.
MEMORY_UNIT, MEMORY_TOOL = "postsubmit-forms:memory", "nondefault_legs.py"
#: How long a landing of main may be without a turn at it or after it.
GRACE_SECS = 3600
#: How many tips' results are kept, and how far back on main's first parents they are looked for.
TIPS_KEPT = 200
#: The tier's own worktree (`queue_forms.COPIES`). scripts/land.sh asks its `--show`, which no session moves.
COPY = "postsubmit-forms"
#: How many of the landings that may have broken a form are said, the newest.
SUSPECTS_NAMED = 5
#: What separates a row's command from the compiler's error in its note.
NOTE = " -- does not compile on main: "


def home(root: Path) -> Path:
    return ledger.store_root(root).joinpath(*HOME)


def fresh() -> dict:
    """What a tier that judged nothing knows: of each form its last pass (`passed`), while main's asking for it is
    not answered the last tip read before (`owed`), and where it fails (`red`); of each tip what a turn at it got; the
    last tip read; the forms of the last tip; of each lane of `LANES` its last outcome."""
    return {"v": 1, "passed": {}, "owed": {}, "red": {}, "tips": {}, "read": "", "last": "", "forms": [],
            "lanes": {}}


def read(at: Path) -> dict:
    try:
        doc = json.loads((at / KNOWN).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return fresh()
    if not isinstance(doc, dict) or doc.get("v") != 1:
        return fresh()
    # A part an earlier form of the file does not hold is one nothing is known of.
    doc = {**fresh(), **doc}
    return doc if all(type(doc[k]) is type(v) for k, v in fresh().items()) else fresh()


def keep(at: Path, doc: dict) -> None:
    made = at / f"{KNOWN}.{os.getpid()}.tmp"
    made.write_text(json.dumps(doc, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    os.replace(made, at / KNOWN)


# -- a turn -----------------------------------------------------------------------------------------


class Chosen(NamedTuple):
    #: the forms to compile, each with its key
    run: list[tuple[leg_forms.Form, str]]
    #: how many were answered by a verdict of the same key
    kept: int


def wanted(doc: dict, every: dict[str, leg_forms.Form]) -> list[str]:
    """The forms a turn asks for: the red, the owed, and those of the package one of whose others has gone longest
    without an answer."""
    def since(unit: str) -> tuple[float, str]:
        return doc["passed"].get(unit, {}).get("at", 0), unit

    out = {u for u in every if u in doc["red"] or u in doc["owed"]}
    others = set(every) - out
    if others:
        package = every[min(others, key=since)].package
        out |= {u for u in others if every[u].package == package}
    return sorted(out)


def choose(doc: dict, every: dict[str, leg_forms.Form], tip: str, now: float,
           key_of: Callable[[leg_forms.Form], str], whole_of: Callable[[leg_forms.Form], str]) -> Chosen:
    """The `wanted` forms to compile; one a kept verdict of its key answers is answered by it, and so is one a verdict
    of this very tree does (`leg_forms.tree_key`): what its run read past its inputs is the same here."""
    run: list[tuple[leg_forms.Form, str]] = []
    kept = 0
    for unit in wanted(doc, every):
        key = key_of(every[unit])
        answered = {key, whole_of(every[unit])}
        passed = doc["passed"].get(unit)
        if doc["red"].get(unit, {}).get("key") in answered:
            kept += 1
        elif unit not in doc["red"] and passed is not None and passed["key"] in answered:
            passed.update(commit=tip, at=now)
            kept += 1
        else:
            run.append((every[unit], key))
            continue
        doc["owed"].pop(unit, None)
    return Chosen(run, kept)


class Last(NamedTuple):
    """What bx knows of a unit: the stamp its last answer holds for ("" for none, or one of the whole tree) and when
    that was; whether it is red; whether it was asked for and is `running` or `unanswered`, and at which stamp; the
    commits it answered and was asked for at; and the last it passed at."""
    stamp: str = ""
    at: float = 0.0
    red: bool = False
    asked: str = ""
    asked_stamp: str = ""
    commit: str = ""
    asked_commit: str = ""
    green: str = ""


def _moment(at: object) -> float:
    if isinstance(at, (int, float)) and not isinstance(at, bool):
        return float(at)
    return dt.datetime.fromisoformat(str(at).replace("Z", "+00:00")).timestamp()


def known_units(text: str) -> dict[str, Last]:
    """The lines of `BX_LAND_KNOWN` by unit. ValueError for one that is no such line: a plan over half of what is known
    would leave a red out and say nothing."""
    out: dict[str, Last] = {}
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        try:
            row = json.loads(line)
            last, asked = row.get("last") or {}, row.get("asked") or {}
            state = asked.get("state", "")
            if state not in ("", "running", "unanswered"):
                raise ValueError(f"the state {state!r}")
            out[str(row["unit"])] = Last("" if last.get("whole_tree") else str(last.get("stamp") or ""),
                                         _moment(last["at"]) if last else 0.0, bool(row.get("red_since")),
                                         state, str(asked.get("stamp") or ""), str(last.get("commit") or ""),
                                         str(asked.get("commit") or ""), str(row.get("green") or ""))
        except (AttributeError, KeyError, TypeError, ValueError) as err:
            raise ValueError(f"line {number} of what is known is not a unit's: {err!r}") from err
    return out


def to_judge(known: dict[str, Last], packages: dict[str, str], called: list[str],
             stamps: Callable[[list[str]], dict[str, str]], most: int = FILL, ahead: Iterable[str] = ()) -> list[tuple[str, str]]:
    """The units a turn judges, each with its stamp, in the order asked for ("The plan of a turn bx takes"):
    `packages` is every unit of the tree with its package, `called` those the landing asks for, `ahead` those that wait in
    front of the others. `stamps` is asked for the units looked at alone, and for those that only wait a few packages at a
    time."""
    def moved(units: list[str]) -> list[tuple[str, str]]:
        made = stamps(units) if units else {}
        return [(u, made[u]) for u in units if made[u] != known.get(u, Last()).stamp
                and not (known.get(u, Last()).asked == "running" and known[u].asked_stamp == made[u])]

    first = [*called, *sorted(u for u, last in known.items() if last.red or last.asked)]
    first = [u for u in dict.fromkeys(first) if u in packages]
    def oldest(units: Iterable[str]) -> list[str]:
        return sorted(units, key=lambda u: (known.get(u, Last()).at, u))

    out = moved(first)
    placed = moved(oldest((set(ahead) & set(packages)) - set(first)) if most > 0 else [])[:min(AHEAD, most)]
    out += placed
    grouped: dict[str, list[str]] = {}
    for unit in oldest(set(packages) - set(first) - {u for u, _ in placed}):
        grouped.setdefault(packages[unit], []).append(unit)
    # A dict keeps the order its keys came in: the package of the longest unanswered unit first.
    waiting = list(grouped.values())
    room = look = most - len(placed)
    while waiting and room > 0:
        # Twice as many are looked at each time none of them moved: a landing after which little did would ask the
        # lanes' reader, a process a call, once for each package of the tree.
        batch: list[str] = []
        while waiting and len(batch) < look:
            batch += waiting.pop(0)
        look *= 2
        took = moved(batch)[:room]
        room -= len(took)
        out += took
    return out


def lanes_at(root: Path, tip: str, reader_of: Callable = postsubmit.LaneReader) -> Callable[[list[str]], list[dict]]:
    """The units of the lanes or parts named, at `tip`, each with its digest, as `lane_digest` prints them."""
    def rows(ids: list[str]) -> list[dict]:
        out = []
        for n in range(0, len(ids), NAMED_AT_ONCE):
            reader = reader_of(root, ids[n:n + NAMED_AT_ONCE])
            out += [{**lane, "digest": reader.digest(tip, lane["id"])} for lane in reader.lanes(tip)]
        return out
    return rows


def parts_here(lane: str) -> list[str]:
    """The parts of `lane` as the planner lists them, of the tree this runs in: a turn's plan runs in the tip's."""
    return runci_plan.read_parts(lane, runci_plan.PARTED_LANES[lane][1])


def looked_back(root: Path, base: str, known: dict[str, Last]) -> str:
    """The commit of the turn `LOOK_BACK` turns before the one at `base`, or of the first that is known; `base` where none
    before it is."""
    commits = {c for last in known.values() for c in (last.commit, last.asked_commit)} - {base}
    turns = [c for c in git(root, "rev-list", "--first-parent", f"-n{TIPS_KEPT}", base).decode().split() if c in commits]
    return (turns[:LOOK_BACK] or [base])[-1]


def turn_before(root: Path, base: str, known: dict[str, Last]) -> str:
    """Whether the turn at `base` ended, and how long after that commit its last answer came."""
    answered = [last.at for last in known.values() if last.commit == base]
    left = [last.asked for last in known.values() if last.asked and last.asked_commit == base]
    said = f"the turn before, at {base[:12]}"
    if not answered and not left:
        return f"{said}: nothing is known of it"
    ended = f"has not ended, {left.count('running')} unit(s) running and {left.count('unanswered')} with no answer" if left else "ended"
    took = ""
    if answered:
        began = float(git(root, "log", "-1", "--format=%ct", base).decode())
        took = f"; its last answer came {_span(max(answered) - began)} after that commit"
    return f"{said}, {ended}: {len(answered)} unit(s) answered{took}"


def no_users(_span_read: str) -> leg_forms.Users:
    return leg_forms.Users({}, {})


def rows_of(lanes: Callable[[list[str]], list[dict]], ids: list[str], tip: str) -> list[dict]:
    """The rows `lanes` gives of the lanes or parts `ids`. ValueError for one it gives none of: nothing would judge it, and
    nothing say so."""
    rows = lanes(ids)
    held = {r["id"] for r in rows} | {ledger.split_id(r["id"])[0] for r in rows}
    lost = [i for i in ids if i not in held]
    if lost:
        raise ValueError(f"the lanes' reader gave no unit for {', '.join(lost[:5])} ({len(lost)} in all) at {tip[:12]}")
    return rows


def plan_lanes(tip: str, known: dict[str, Last], lanes: Callable[[list[str]], list[dict]],
               tell: Callable[[str], None] = lambda _: None) -> list[dict]:
    """The units of a turn of the lanes' set at `tip`, as the lines of a bx plan: the parts of `LANES` whose last answer is
    of another stamp, and none while a turn of the set runs. They say no `cache`: a lane hangs on tools of its machine too,
    so bx keeps none of its passes for another set, as `[checks.ci]` does not."""
    running = {last.asked_commit for last in known.values() if last.asked == "running"}
    if running:
        tell(f"asks for nothing: the turn at {', '.join(sorted(c[:12] for c in running))} has not ended")
        return []
    rows = {row["id"]: row for row in rows_of(lanes, list(LANES), tip)}
    judged = to_judge(known, {i: ledger.split_id(i)[0] for i in rows}, list(rows),
                      lambda units: {u: str(rows[u]["digest"]) for u in units}, 0)
    tell(f"{len(judged)} of {len(rows)} unit(s) of {', '.join(LANES)} moved since their last answer")
    return [{**rows[u]["unit"], "stamp": stamp} for u, stamp in judged]


def plan(root: Path, base: str, tip: str, known: dict[str, Last], lanes: Callable[[list[str]], list[dict]],
         parts: Callable[[str], list[str]], report_of: Callable[[str], leg_forms.Report], most: int = FILL,
         users_of: Callable[[str], leg_forms.Users] = no_users, tell: Callable[[str], None] = lambda _: None) -> list[dict]:
    """The units of a turn at `tip`, as the lines of a bx plan; `tell` is given what it says beside them. A change that
    cannot be read is an error of the turn, which then asked for nothing, so the next one reads the change with its own."""
    tree = GitTree(root, tip)
    forms = {f.unit_id(): f for f in leg_forms.every_form(tree)}
    if not forms:
        raise ValueError(f"no form of a package was found in {tip[:12]}, which is a tree not read and no answer that all is judged")
    read = bool(base) and base != tip
    asked = [form for _, form, _ in report_of(f"{base}..{tip}").part()] if read else []
    users = users_of(f"{base}..{tip}") if read else no_users("")
    sooner = set(users.others)
    if read:
        since = looked_back(root, base, known)
        if since != base:
            sooner |= set(users_of(f"{since}..{base}").others)
        tell(turn_before(root, base, known))
    built = {(f.package, frozenset(f.tokens)) for f in asked}
    packages = {unit: f.package for unit, f in forms.items()}
    called = [f.unit_id() for f in asked]
    ahead: list[str] = []
    lines: dict[str, dict] = {}

    def of_lanes(ids: list[str]) -> list[str]:
        lines.update({row["id"]: row for row in rows_of(lanes, ids, tip)})
        return [i for i in lines if i in ids]

    for lane, table in LEG_LANES.items():
        for leg in row_table.legs(row_table.parse(tree.text(table) or "")):
            unit = f"{lane}:{row_table.leg_part(leg.name)}"
            packages[unit] = f"{lane}:{leg.package}"
            if (leg.package, frozenset(leg.tokens)) in built or leg.name in users.named:
                called.append(unit)
            elif leg.name in sooner:
                ahead.append(unit)
    for lane in WAITING_LANES:
        packages.update({f"{lane}:{part}": f"{lane}:{part.split('.')[0]}" for part in parts(lane)})

    def stamps(units: list[str]) -> dict[str, str]:
        unread = [u for u in units if u not in forms and u not in lines]
        if unread:
            of_lanes(unread)
        return {u: leg_forms.read_key(forms[u], tree) if u in forms else str(lines[u]["digest"]) for u in units}

    if read:
        tell(f"{len(users.named)} leg(s) of packages that use a changed one are asked for, and {len(ahead)} more go before those "
             f"that wait, {min(AHEAD, most)} a turn at most")
    # A form's verdict is of what its unit names, and bx follows the reads of a unit it keeps the pass of; a lane's is not
    # (`plan_lanes`).
    return [{**({**leg_forms.unit(forms[u], tree), "cache": True} if u in forms else lines[u]["unit"]), "stamp": stamp}
            for u, stamp in to_judge(known, packages, called, stamps, most, ahead)]


def memory_budget() -> int:
    """The MB the tool that derives a change's forms for its author holds itself to."""
    return tool_memory.read_table(Path(__file__).with_name(tool_memory.TABLE))[MEMORY_TOOL].mem_mb


def memory_unit(known: dict[str, Last], span: str, most: int, budget: int) -> list[dict]:
    """The unit that says `most` MB is near `budget`, or that it no longer is; none where it never was, or is answered."""
    near = tool_memory.is_near(most, budget)
    if not near and MEMORY_UNIT not in known:
        return []
    said = (f"the forms of {span} took {most} MB to derive, {'near' if near else 'not near'} the {budget} MB past which "
            f"{MEMORY_TOOL} lists none")
    return [{"name": MEMORY_UNIT, "argv": ["sh", "-c", 'echo "$1"; exit "$2"', "sh", said, str(int(near))],
             "inputs": [f"scripts/lib/{tool_memory.TABLE}"], "stamp": stamp}
            for _, stamp in to_judge(known, {MEMORY_UNIT: MEMORY_UNIT}, [MEMORY_UNIT],
                                     lambda units: dict.fromkeys(units, "near" if near else "under"), 0)]


def account_cargo(env: dict[str, str], home: Path) -> None:
    """Give `env` the directory cargo's programs are in, after its own, where its PATH names no `rustc`: a turn's plan is
    started by the queue's integrator, a service, whose PATH is the system's and none of its account's."""
    path = env.get("PATH", os.defpath)
    own = Path(env.get("CARGO_HOME") or home / ".cargo") / "bin"
    if shutil.which("rustc", path=path) is None and os.access(own / "rustc", os.X_OK):
        env["PATH"] = f"{path}{os.pathsep}{own}"


def print_plan(root: Path, env: dict[str, str], lanes: Callable[[list[str]], list[dict]] | None = None,
               parts: Callable[[str], list[str]] = parts_here,
               derive: Callable[[Path, str], leg_forms.Report] | None = None,
               peak: Callable[[], int | None] = tool_memory.most_held_mb,
               users: Callable[[Path, str], leg_forms.Users] | None = None) -> int:
    """The plan as bx reads it. No line and exit 0 is the answer that nothing is to be judged: bx takes the landing as read
    and the next turn's change starts at it. A turn that could not say what to judge ends otherwise and prints no line, so its
    change is the next turn's."""
    def report_of(span: str) -> leg_forms.Report:
        if derive is not None:
            report = derive(root, span)
        else:
            tree, base, changed = leg_forms.of_range(root, span)
            report = leg_forms.forms(tree, base, changed, tree.text(row_table.LEGS_TABLE) or "")
        # Read here: what the plan holds after it is not the derivation's.
        most = peak()
        if most is not None:
            memory.extend(memory_unit(known, span, most, memory_budget()))
        return report

    def users_of(span: str) -> leg_forms.Users:
        if users is not None:
            return users(root, span)
        tree, _, changed = leg_forms.of_range(root, span)
        return leg_forms.users(tree, changed, row_table.legs(row_table.parse(tree.text(row_table.LEGS_TABLE) or "")))

    memory: list[dict] = []
    known: dict[str, Last] = {}

    def units(tip: str, of_set: dict[str, Last], tell: Callable[[str], None]) -> list[dict]:
        known.update(of_set)
        return plan(root, env.get(BASE_ENV, ""), tip, known, lanes or lanes_at(root, tip), parts, report_of,
                    users_of=users_of, tell=tell) + memory

    return print_units("postsubmit-forms", env, units)


def print_lanes(root: Path, env: dict[str, str], lanes: Callable[[list[str]], list[dict]] | None = None) -> int:
    """The plan of the lanes' set, as `print_plan` prints the forms'."""
    return print_units("postsubmit-lanes", env, lambda tip, known, tell: plan_lanes(tip, known, lanes or lanes_at(root, tip), tell))


def print_units(name: str, env: dict[str, str],
                units: Callable[[str, dict[str, Last], Callable[[str], None]], list[dict]]) -> int:
    """Prints the plan `units` makes of a turn of the set `name`: of its commit, what is known, and what it is told by."""
    tip, named = env.get(TIP_ENV, ""), env.get(KNOWN_ENV, "")
    if not tip or not named:
        print(f"{name}: a plan is of a turn bx takes, which names {TIP_ENV} and {KNOWN_ENV}", file=sys.stderr)
        return EXIT_USAGE
    try:
        made = units(tip, known_units(Path(named).read_text(encoding="utf-8")), lambda said: print(f"{name}: {said}", file=sys.stderr))
    except (GitError, OSError, ValueError, KeyError, leg_forms.Unread, ledger.LedgerError) as err:
        print(f"{name}: what the landing asks for could not be planned: {err!r}", file=sys.stderr)
        return EXIT_USAGE
    for unit in made:
        print(json.dumps(unit, separators=(",", ":")))
    return EXIT_OK


def owe(root: Path, doc: dict, tip: str, report_of: Callable[[str], leg_forms.Report]) -> list[str]:
    """Ask for the forms of what main gained since the last tip read, as one change; what could not be read is said and
    left to the longest unanswered, which is every form in time. A tier that read none starts at the tip."""
    last, doc["read"] = doc["read"], tip
    if not last or last == tip or not ledger.is_ancestor(root, last, tip):
        return []
    try:
        for _, form, _ in report_of(f"{last}..{tip}").part():
            doc["owed"].setdefault(form.unit_id(), {"after": last})
    except (GitError, leg_forms.Unread, ValueError) as err:
        return [f"the forms {last[:12]}..{tip[:12]} asks for could not be read: {err}"]
    return []


def _first_parents(root: Path, after: str, tip: str) -> list[str]:
    """Main's tips after `after`, oldest first."""
    return git(root, "rev-list", "--first-parent", "--reverse", f"{after}..{tip}").decode().split()


def landed_item(root: Path, landing: str) -> tuple[str, str]:
    """A landing's item and who owns a red it left: (its Change-Id or "", the owner's words). The
    queue lands an item as a merge whose second parent is the item's commit; a landing that is no
    merge is its own item. The branches of this clone that hold the item are named when there are."""
    parents = git(root, "rev-list", "--parents", "-n", "1", landing).decode().split()
    item = parents[2] if len(parents) > 2 else landing
    message = git(root, "log", "-1", "--format=%B", item).decode("utf-8", "replace")
    subject = message.strip().splitlines()[0] if message.strip() else ""
    change = next((m.group(1) for m in re.finditer(r"^Change-Id: (I[0-9a-f]{40})\s*$", message, re.M)), "")
    branches = git(root, "branch", "--format=%(refname:short)", "--contains", item).decode().split()[:3]
    return change, f"the item {item[:12]} ({subject})" + (f", branch {', '.join(branches)}" if branches else "")


def _changed(root: Path, before: str, after: str) -> list[str]:
    return [p for p in git(root, "diff", "--name-only", "--no-renames", "-z", before, after).decode().split("\0") if p]


def reads_any(patterns: list[str], paths: Iterable[str]) -> bool:
    """Whether a form of those bx input patterns (`leg_forms.patterns`; none where they could not be said, which is
    every file) reads what one of the files `paths` holds. A directory whose names alone it takes is none of them."""
    held = {p for p in patterns if not p.startswith(leg_forms.LOOK)}
    return any(not held or path in held or any(f"{path[:i]}/**" in held for i, c in enumerate(path) if c == "/")
               for path in paths)


def reads_of(form: leg_forms.Form | None, tree: GitTree) -> list[str]:
    try:
        return leg_forms.inputs(form, tree) if form is not None else []
    except leg_forms.Unread:
        return []


def blame(root: Path, doc: dict, tip: str, broke: list[tuple[leg_forms.Form, str, str]]) -> None:
    """Write each form that broke at the tip as red, with the landings that may have broken it (the module's words).
    Nothing is compiled for it."""
    tree = GitTree(root, tip)
    # Of each commit a form last had an answer at, or was asked for after: its tree, and what each landing since changed.
    since: dict[str, tuple[GitTree, dict[str, list[str]]]] = {}
    for form, key, error in broke:
        unit = form.unit_id()
        good = doc["passed"].get(unit, {}).get("commit", "")
        low = good or doc["owed"].get(unit, {}).get("after", "")
        reads = reads_of(form, tree)
        found: list[str] = []
        if low and low != tip and ledger.is_ancestor(root, low, tip):
            if low not in since:
                since[low] = GitTree(root, low), {x: _changed(root, f"{x}^1", x) for x in _first_parents(root, low, tip)}
            before, landings = since[low]
            # A file taken away since is read where it stood: the tip's reads do not name it.
            both = [*reads, *reads_of(queue_forms.at_tree(form, before), before)] if reads else []
            found = [x for x, paths in landings.items() if reads_any(both, paths)]
        named = bool(good) and len(found) == 1
        change, owner = landed_item(root, found[0]) if named else ("", "")
        doc["red"][unit] = {"command": form.command(), "error": error, "key": key, "tip": found[0] if named else tip,
                            "good": good, "named": named, "change": change, "owner": owner, "judged": tip, "reads": reads,
                            "among": len(found),
                            "suspects": [] if named else [f"{x[:12]}, {landed_item(root, x)[1]}" for x in found[-SUSPECTS_NAMED:]]}
        doc["passed"].pop(unit, None)
        doc["owed"].pop(unit, None)


def to_ask_again(root: Path, doc: dict, main: str) -> set[str]:
    """The red forms of which `main` changed a file they read since they failed: what they give now nobody knows."""
    out: set[str] = set()
    since: dict[str, list[str]] = {}
    for unit, row in doc["red"].items():
        judged = row.get("judged", "")
        if not judged or not ledger.is_ancestor(root, judged, main):
            continue
        if judged not in since:
            since[judged] = _changed(root, judged, main)
        if reads_any(row["reads"], since[judged]):
            out.add(unit)
    return out


def judge(root: Path, tip: str, doc: dict, now: float, run=leg_forms.bx_run,
          report_of: Callable[[str], leg_forms.Report] | None = None,
          save: Callable[[dict], None] = lambda _doc: None) -> dict:
    """One turn at the commit `tip` over what the tier knows, `doc`, which it moves on and returns."""
    def asked_by(span: str) -> leg_forms.Report:
        tree, base, changed = leg_forms.of_range(root, span)
        return leg_forms.forms(tree, base, changed, tree.text(row_table.LEGS_TABLE) or "")

    said = owe(root, doc, tip, report_of or asked_by)
    tree = GitTree(root, tip)
    every = {f.unit_id(): f for f in leg_forms.every_form(tree)}
    doc["forms"] = sorted(every)
    for part in ("passed", "owed", "red"):
        doc[part] = {unit: row for unit, row in doc[part].items() if unit in every}
    chosen = choose(doc, every, tip, now, lambda form: leg_forms.read_key(form, tree),
                    lambda form: leg_forms.tree_key(form, tree))
    save(doc)
    got = {"at": int(now), "kept": chosen.kept, "passed": 0, "failed": 0, "unmeasured": 0, "why": ""}
    if chosen.run:
        ran = run(root, tip, [leg_forms.unit(form, tree) for form, _ in chosen.run])
        errors = {f.unit_id(): error for _, f, error in leg_forms.failed([(0, f, 0) for f, _ in chosen.run], ran)}
        broke = []
        for form, key in chosen.run:
            unit = form.unit_id()
            key = leg_forms.judged_key(form, key, ran.results.get(unit, {}), tree)
            if ran.results.get(unit, {}).get("exit") == 0:
                doc["passed"][unit] = {"key": key, "commit": tip, "at": now}
                doc["red"].pop(unit, None)
                doc["owed"].pop(unit, None)
                got["passed"] += 1
            elif errors.get(unit):
                got["failed"] += 1
                # One red already keeps the landing it was charged to.
                if unit in doc["red"]:
                    doc["red"][unit].update(key=key, error=errors[unit], judged=tip, reads=reads_of(form, tree))
                else:
                    broke.append((form, key, errors[unit]))
            else:
                got["unmeasured"] += 1
        blame(root, doc, tip, broke)
        if got["unmeasured"]:
            got["why"] = f"{got['unmeasured']} of {len(chosen.run)} form(s) were not measured, and the set ended {ran.status}"
    elif not chosen.kept:
        got["why"] = "no form was chosen" if every else "the tip has no form"
    ended(doc, tip, got)
    for line in said:
        print(f"postsubmit-forms: {line}")
    return doc


def ended(doc: dict, tip: str, got: dict) -> None:
    """Keep what a turn at a tip got, on top of what earlier turns at it did."""
    before = doc["tips"].get(tip)
    if before:
        got.update({k: got[k] + before[k] for k in ("kept", "passed", "failed")})
    doc["tips"][tip] = got
    doc["last"] = tip
    newest = sorted(doc["tips"], key=lambda t: doc["tips"][t]["at"])[-TIPS_KEPT:]
    doc["tips"] = {t: doc["tips"][t] for t in newest}


def lanes_argv(tip: str, outcomes: Path) -> list[str]:
    return ["bash", "scripts/postsubmit.sh", "--only", ",".join(LANES), "--tip", tip, "--outcomes", str(outcomes)]


def lanes_said(root: Path, code: int, outcomes: Path, now: float) -> dict[str, dict]:
    """What a run of `scripts/postsubmit.sh --only` over `LANES` that ended `code` said of each unit, with the landing
    it turned red at; of a lane it said nothing of, that and why."""
    try:
        rec = json.loads(outcomes.read_text(encoding="utf-8"))
        tip, units = str(rec["tip"]), dict(rec["lanes"])
    except (OSError, ValueError, KeyError, TypeError):
        tip, units = "", {}
    out = {}
    for unit, lane in units.items():
        since, change = "", None
        if lane.get("outcome") == "red":
            since, change = postsubmit.first_red(root, unit, lane.get("red_at") or tip)
        out[unit] = {"at": now, "tip": tip, "outcome": str(lane.get("outcome")), "legs": lane.get("legs") or [],
                     "since": since if change else "", "why": "",
                     "owner": landed_item(root, since)[1] if change else ""}
    for lane in LANES:
        if lane not in {ledger.split_id(unit)[0] for unit in units}:
            out[lane] = {"at": now, "tip": tip, "outcome": "unjudged", "legs": [], "since": "", "owner": "",
                         "why": f"the run ended {code} and said nothing of it"}
    return out


def hole(at: Path, tip: str, now: float, why: str) -> int:
    """A turn that ended with nothing is kept as one: it is what `--show` says."""
    doc = read(at)
    ended(doc, tip, {"at": int(now), "kept": 0, "passed": 0, "failed": 0, "unmeasured": 0, "why": why})
    keep(at, doc)
    print(f"postsubmit-forms: no form was answered at {tip[:12]}: {why}", file=sys.stderr)
    return EXIT_USAGE


def ask(root: Path, submodules: Callable[[Path], None] = queue_forms.submodules_of,
        clock: Callable[[], float] = time.time) -> int:
    """Wait for the turn, and have main's newest tip judged by its own copy ("Whose code judges a tip")."""
    at = home(root)
    at.mkdir(parents=True, exist_ok=True)
    os.environ.setdefault("BX_PRIORITY", queue_forms.BAND)
    with queue_forms.turn(at) as mine:
        if not mine:
            print("postsubmit-forms: one turn runs and one waits for it, which reads main then")
            return EXIT_OK
        try:
            tip = queue_forms.fetched_main(root, MAIN_REF)
        except GitError as err:
            print(f"postsubmit-forms: main could not be fetched: {err}", file=sys.stderr)
            return EXIT_USAGE
        try:
            copy = queue_forms.own_copy(root, COPY, tip, submodules)
        except (GitError, OSError) as err:
            return hole(at, tip, clock(), f"its own copy could not be laid out: {err}")
        before = read(at)["tips"].get(tip)
        code = subprocess.run([sys.executable, "-I", "-B", str(copy / "scripts/lib/postsubmit_forms.py"), "--judge", tip],
                              cwd=copy, stdin=subprocess.DEVNULL, check=False).returncode
        if code != EXIT_OK and read(at)["tips"].get(tip) == before:
            return hole(at, tip, clock(), f"the judging of its own copy ended {code}")
        return code


def judge_tip(root: Path, tip: str) -> int:
    """The lanes and the forms of `tip`, whose copy `root` is."""
    at = home(root)
    with tempfile.TemporaryDirectory(prefix="wz-postsubmit-lanes-") as work:
        outcomes = Path(work) / "outcomes.json"
        lanes = subprocess.Popen(lanes_argv(tip, outcomes), cwd=root, stdin=subprocess.DEVNULL)
        try:
            return judge_forms(root, at, tip)
        finally:
            code = lanes.wait()
            doc = read(at)
            doc["lanes"] = lanes_said(root, code, outcomes, time.time())
            keep(at, doc)


def judge_forms(root: Path, at: Path, tip: str) -> int:
    try:
        keep(at, judge(root, tip, read(at), time.time(), save=lambda d: keep(at, d)))
        return EXIT_OK
    except (GitError, leg_forms.Unread, ValueError) as err:
        return hole(at, tip, time.time(), f"the forms could not be read or judged: {err}")


def start(root: Path) -> int:
    at = home(root)
    at.mkdir(parents=True, exist_ok=True)
    why = queue_forms.started([str(Path(__file__).resolve()), "--ask"], root, at / LOG)
    if why:
        print(f"postsubmit-forms: the compile of main's forms was started and {why}; the log is {at / LOG}", file=sys.stderr)
        return EXIT_USAGE
    print(f"postsubmit-forms: main's forms are compiled apart from this call; the log is {at / LOG}")
    return EXIT_OK


# -- what is said -----------------------------------------------------------------------------------


def answers(got: dict | None) -> int:
    return 0 if got is None else got["kept"] + got["passed"] + got["failed"]


def _span(secs: float) -> str:
    return f"{secs / 3600:.1f} h" if secs >= 3600 else f"{max(secs, 0) / 60:.0f} min"


def holes(doc: dict, chain: list[tuple[str, int]], now: float) -> list[str]:
    """What the tier left unanswered: `chain` is main's first parents and when each landed, newest first."""
    if not doc["last"]:
        return ["no turn has ended in this clone, so no form of main has an answer here"]
    out = []
    last = doc["tips"][doc["last"]]
    if not answers(last):
        out.append(f"the last turn, at {doc['last'][:12]} {_span(now - last['at'])} ago, got no answer: {last['why']}")
    waiting = []
    for tip, landed in chain:
        if answers(doc["tips"].get(tip)):
            break
        waiting.append((tip, landed))
    if waiting and now - waiting[-1][1] > GRACE_SECS:
        tip, landed = waiting[-1]
        out.append(f"{len(waiting)} landing(s) of main have no turn at them or after them, the oldest {tip[:12]}, "
                   f"{_span(now - landed)} ago")
    return out


def lane_lines(doc: dict, now: float) -> list[str]:
    """What each lane of `LANES` came to, one that did not pass as red, whatever kept it from a verdict."""
    judged = {ledger.split_id(unit)[0] for unit in doc["lanes"]}
    out = [f"RED: no turn has judged the lane {lane} in this clone" for lane in LANES if lane not in judged]
    for unit, row in sorted(doc["lanes"].items()):
        said = f"the lane {unit} is {row['outcome']} at {row['tip'][:12] or 'no tip'}, {_span(now - row['at'])} ago"
        if row["outcome"] in ("pass", "quarantined"):
            out.append(said)
            continue
        out.append("RED: " + said + (f", since {row['since'][:12]}, {row['owner']}" if row["since"] else "")
                   + (f"; its red leg(s): {' '.join(row['legs'])}" if row["legs"] else "")
                   + (f"; {row['why']}" if row["why"] else ""))
    return out


def show(doc: dict, chain: list[tuple[str, int]], now: float, moved: set[str] = frozenset()) -> list[str]:
    """The tier's words. A form of `moved` (`to_ask_again`) failed at a commit main has gone on from: it is said to
    be asked again, and as no red."""
    out = [f"RED: {line}" for line in holes(doc, chain, now)]
    if doc["last"]:
        # A red form was answered; what neither passed nor failed has none.
        none = len(doc["forms"]) - len(doc["passed"]) - len(doc["red"])
        oldest = min((row["at"] for row in doc["passed"].values()), default=now)
        got = doc["tips"][doc["last"]]
        out.append(f"{len(doc['forms'])} form(s): {len(doc['passed'])} compiled, the oldest answer {_span(now - oldest)} old, "
                   f"{len(set(doc['red']) - moved)} red, {len(moved)} failed and to be asked again, {none} never answered; {len(doc['owed'])} asked for by a landing and waiting; "
                   f"at {doc['last'][:12]} {got['passed'] + got['failed']} compiled, {got['kept']} kept"
                   + (f"; {got['why']}" if got["why"] else ""))
    for unit, row in sorted(doc["red"].items()):
        if unit in moved:
            out.append(f"to be asked again: {unit} failed at {row['judged'][:12]}, and main changed what it reads since")
            continue
        since = f"since {row['tip'][:12]}, {row['owner']}" if row["named"] else \
            f"since a landing after {row['good'][:12]}, up to {row['tip'][:12]}" if row["good"] else \
            f"already at {row['tip'][:12]}, the first commit it was compiled at"
        among, suspects = row.get("among", 0), row.get("suspects", [])
        out += [f"red {unit} {since}", *([f"    {among} landing(s) changed what it reads, the newest:"] if suspects else []),
                *(f"      {x}" for x in reversed(suspects)), f"    command: {row['command']}", f"    first error: {row['error']}"]
    return out


def chain_of(root: Path) -> list[tuple[str, int]]:
    said = git(root, "log", "--first-parent", f"-{TIPS_KEPT}", "--format=%H %ct", f"{preflight.REMOTE}/{preflight.TARGET}")
    return [(tip, int(at)) for tip, at in (line.split() for line in said.decode().splitlines())]


def rows_text(text: str | None, doc: dict, today: dt.date) -> tuple[str, list[str], list[str]]:
    """The text of deploy/red-lanes.json with a row for each red form that has none and without the row of each
    form that compiled since or that no leg names any more, with the units opened and closed. A row's owner, once
    written, is left as it is."""
    rows, problems = red_lanes.load(text)
    if problems:
        raise ValueError("; ".join(problems))
    out = text or red_lanes._text([])
    opened, closed = [], []
    for row in rows:
        unit = str(row.get("lane"))
        gone = bool(doc["forms"]) and unit not in doc["forms"]
        if row.get("source") == "land" and (unit in doc["passed"] or gone):
            out = red_lanes.opened(out, unit)
            closed.append(unit)
    for unit, red in sorted(doc["red"].items()):
        if red_lanes.row_of(rows, unit) is None:
            row = {"lane": unit, "digest": red["key"], "tip": red["tip"], "culprit": red["change"] or None,
                   "since": today.isoformat(), "note": f"{red['command']}{NOTE}{red['error']}", "source": "land"}
            out = red_lanes.closed(out, {**row, "owner": red["owner"]} if red["owner"] else row)
            opened.append(unit)
    return out, opened, closed


def rows(root: Path, path: Path) -> int:
    try:
        text, opened, closed = rows_text(path.read_text(encoding="utf-8") if path.is_file() else None, read(home(root)),
                                         ledger.today_utc())
    except ValueError as err:
        print(f"postsubmit-forms: {path}: {err}", file=sys.stderr)
        return EXIT_USAGE
    if not opened and not closed:
        return EXIT_OK
    path.write_text(text, encoding="utf-8")
    print(f"postsubmit-forms: rows opened: {', '.join(opened) or 'none'}; closed: {', '.join(closed) or 'none'}")
    return EXIT_WRITTEN


# -- the selftest -----------------------------------------------------------------------------------


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: object, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"postsubmit_forms selftest: {name} FAILED {detail}")
        cases += 1

    asked: list[tuple[str, list[str]]] = []
    silent: set[str] = set()
    wordless: set[str] = set()
    noted: set[str] = set()

    def fleet(root: Path, commit: str, units: list[dict]) -> leg_forms.Ran:
        """Compiles nothing: says of each unit what a compiler would of its package (`queue_forms._broken`)."""
        tree = GitTree(root, commit)
        names = {u["name"]: u["argv"][u["argv"].index("-p") + 1] for u in units}
        asked.append((commit, sorted(names)))
        if commit in silent:
            return leg_forms.Ran(2, {}, {})
        why = {n: queue_forms._broken(tree, p) for n, p in names.items()}
        rows = {n: {"name": n, "exit": 1 if w or commit in wordless else 0, "note": "it read x" if n in noted else ""}
                for n, w in why.items()}
        return leg_forms.Ran(1 if any(r["exit"] for r in rows.values()) else 0, rows,
                             {f"host-{n.replace(':', '_')}.log": f"FAIL\n{w}\n" for n, w in why.items() if w})

    plain, extra, app = (leg_forms.Form("w", "", package, tokens).unit_id()
                         for package, tokens in (("engine", ()), ("engine", ("extra",)), ("app", ())))
    lib = queue_forms.TREE["w/engine/src/lib.rs"]
    use = queue_forms.TREE["w/app/src/lib.rs"].replace("rows", "table")
    with Fixture() as fx, contextlib.redirect_stdout(io.StringIO()) as said:
        root = fx.root
        now = [1000.0]

        def forms_at(tip: str) -> dict[str, leg_forms.Form]:
            return {f.unit_id(): f for f in leg_forms.every_form(GitTree(root, tip))}

        def turn_at(tip: str, doc: dict, asks: dict[str, list[str]] | None = None) -> dict:
            asked.clear()
            now[0] += 100

            def report_of(span: str) -> leg_forms.Report:
                if span not in asks:
                    raise ValueError("a change with no words")
                named = [f for u, f in forms_at(tip).items() if u in asks[span]]
                return leg_forms.Report([(f, 1) for f in named], {}, set(), [], {}, [], 0)

            # What is kept is what the next turn reads: a turn goes through the file's own text.
            return json.loads(json.dumps(judge(root, tip, json.loads(json.dumps(doc)), now[0], fleet,
                                               report_of if asks is not None else None)))

        first = fx.commit({**queue_forms.TREE, "w/app/src/lib.rs": use, "scripts/run-ci.sh": "",
                           ".github/workflows/ci.yml": "jobs: {}\n", "scripts/lib/shape_runner.py": "",
                           "rust-toolchain.toml": ""})
        expect("every form of the tree is one of the tier's", set(forms_at(first)) == {plain, extra, app}, forms_at(first))
        doc = turn_at(first, fresh())
        expect("a tier that knows nothing compiles the forms of one package",
               asked == [(first, [app])] and answers(doc["tips"][first]) == 1 and doc["read"] == first, (asked, doc))
        doc = turn_at(first, doc)
        # Red if a package nobody asks for waits for ever, or is taken a form at a time.
        expect("the package nobody answered is next, whole", asked == [(first, sorted([plain, extra]))], asked)
        doc = turn_at(first, doc)
        # Red if the same command over the same inputs is compiled twice.
        expect("a tip that did not move is answered by what is kept", asked == [] and doc["tips"][first]["kept"] == 1, (asked, doc))
        note = fx.commit({"docs/x.md": "words\n"})
        doc = turn_at(note, doc)
        expect("a landing no form reads moves no form, and the tip is answered",
               asked == [] and answers(doc["tips"][note]) == 2 and doc["passed"][plain]["commit"] == note, (asked, doc))
        noted.add(extra)
        wide = turn_at(note, {**fresh(), "passed": {app: {**doc["passed"][app], "at": 1e9}}})
        same = turn_at(note, wide)
        # Red if a run that read past its inputs is asked again of the very tree it answered.
        expect("a form whose run read past its inputs is answered at that commit", asked == [] and extra in same["passed"],
               (asked, same))
        turn_at(fx.commit({"docs/x.md": "others\n"}), same)
        # Red if a verdict taken over the whole tree answers for the files the form was declared to read.
        expect("and is compiled again at another", [names for _, names in asked] == [[extra]], asked)
        noted.clear()
        old = {**doc, "passed": {**doc["passed"], extra: {**doc["passed"][extra], "at": 1}}}
        turn_at(fx.commit({"w/engine/src/lib.rs": "//! one\n" + lib}), old, asks={})
        expect("the longest unanswered form's package goes", [names for _, names in asked] == [sorted([plain, extra])], asked)
        expect("a change whose forms could not be read is said", "could not be read: a change with no words" in said.getvalue())

        # Three landings, of which the second takes away what the application calls.
        quiet = fx.commit({"w/engine/src/lib.rs": "//! two\n" + lib})
        fx.commit({"w/engine/src/lib.rs": lib.replace("    pub fn table(&self) {}\n", "")})
        git(root, "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "-q", "--amend", "-m",
            f"fix: Take the table\n\nChange-Id: I{'c' * 40}", env=FIXTURE_COMMIT_ENV)
        breaks = git(root, "rev-parse", "HEAD").decode().strip()
        later = fx.commit({"docs/y.md": "words\n"})

        def compiled_at(tip: str) -> dict:
            return {**doc, "passed": {**doc["passed"], app: {**doc["passed"][app], "commit": tip}}}

        several = turn_at(later, compiled_at(git(root, "rev-parse", f"{quiet}^1").decode().strip()))["red"][app]
        # Red if a commit between is compiled, which holds the next landing's forms back, or if one of two is blamed.
        expect("a red form two landings may have broken is charged to neither, and both are said",
               [tip for tip, _ in asked] == [later] and not several["named"] and several["owner"] == ""
               and several["tip"] == later and several["among"] == 2 and several["suspects"][1].startswith(breaks[:12])
               and "fix: Take the table" in several["suspects"][1] and quiet[:12] in several["suspects"][0], (asked, several))
        expect("and what is shown names both, the newest first",
               [i for i, x in enumerate(show({**fresh(), "red": {app: several}}, [], 1.0)) if quiet[:12] in x or breaks[:12] in x]
               == [3, 4], show({**fresh(), "red": {app: several}}, [], 1.0))
        red = turn_at(later, compiled_at(quiet))
        got = red["red"].get(app, {})
        expect("a red form one landing may have broken is charged to it, with its item",
               set(red["red"]) == {app} and got["named"] and got["tip"] == breaks and got["good"] == quiet
               and got["change"] == "I" + "c" * 40 and "fix: Take the table" in got["owner"] and "table" in got["error"],
               (red["red"], asked))
        expect("and is no longer one that compiles", app not in red["passed"] and plain in red["passed"], red)
        shown = show(red, [(later, 0)], 1.0)
        expect("what is shown names the landing, the command and the compiler's words",
               any(f"red {app} since {breaks[:12]}" in x for x in shown) and any("cargo clippy" in x for x in shown)
               and any("first error: error" in x for x in shown) and not any(x.startswith("RED") for x in shown), shown)
        still = turn_at(later, red)
        expect("a red over the same inputs is answered, stays, and is not compiled again",
               asked == [] and still["red"] == red["red"] and still["tips"][later]["kept"] > red["tips"][later]["kept"],
               (asked, still))
        # Another file of its inputs moves and it still fails: it keeps the landing it was charged to.
        words = fx.commit({"docs/x.md": "more\n"})
        more = fx.commit({"w/app/src/lib.rs": "//! more\n" + use})
        # Red if the answer of a commit main has gone on from is said to be main's, or if one no file of its is.
        expect("a red whose files main changed since is to be asked again, and one no landing touched is red",
               to_ask_again(root, red, words) == set() and to_ask_again(root, red, more) == {app}
               and any(x.startswith(f"to be asked again: {app}") for x in show(red, [(more, 0)], 1.0, {app}))
               and not any(x.startswith("red ") for x in show(red, [(more, 0)], 1.0, {app})), red["red"])
        moved = turn_at(more, red)
        expect("a red that fails again keeps its landing", len(asked) == 1 and moved["red"][app]["tip"] == breaks
               and moved["red"][app]["key"] != got["key"] and to_ask_again(root, moved, more) == set(), (asked, moved["red"]))
        back = turn_at(fx.commit({"w/engine/src/lib.rs": lib}), moved)
        expect("a red form that compiles is red no more", back["red"] == {} and app in back["passed"], back)

        # A form failing at the first commit it is compiled at: nobody landed it as far as the tier knows.
        broken = fx.commit({"w/engine/src/lib.rs": lib.replace("table", "sheet")})
        unknown = turn_at(broken, fresh())["red"][app]
        expect("a form red where it is first compiled is charged to nobody", not unknown["named"] and unknown["owner"] == ""
               and unknown["tip"] == broken, unknown)
        # The same with a landing that asked for it: whether it compiled before that landing nobody knows.
        parent = git(root, "rev-parse", f"{broken}^1").decode().strip()
        owed = turn_at(broken, {**fresh(), "read": parent, "passed": {plain: {"at": 1, "key": "", "commit": ""}}},
                       asks={f"{parent}..{broken}": [app]})
        expect("a form main asked for is compiled beside the longest unanswered, and its landing is said and not charged",
               not owed["red"][app]["named"] and owed["red"][app]["among"] == 1 and broken[:12] in owed["red"][app]["suspects"][0]
               and asked == [(broken, sorted([app, plain, extra]))]
               and owed["owed"] == {} and owed["read"] == broken, (owed, asked))
        every = {u: leg_forms.Form("w", "", package, ()) for u, package in
                 (("r", "p"), ("o", "q"), ("b1", "b"), ("b2", "b"), ("c1", "c"), ("c2", "c"))}
        some = {**fresh(), "red": {"r": {}}, "owed": {"o": {"after": "x"}},
                "passed": {"b1": {"at": 9}, "b2": {"at": 9}, "c1": {"at": 12}, "c2": {"at": 3}, "r": {"at": 1}}}
        # Red if a form nobody asks for is left out for as long as others are asked for, or one asked for is.
        expect("the red, the owed and the package that waited longest", wanted(some, every) == ["c1", "c2", "o", "r"],
               wanted(some, every))
        expect("one never answered waited longest", wanted({**some, "passed": {"b1": {"at": 9}, "c1": {"at": 1}, "c2": {"at": 1}}},
                                                          every) == ["b1", "b2", "o", "r"])
        expect("where every form is asked for nothing else is", wanted({**fresh(), "red": dict.fromkeys(every, {})}, every)
               == sorted(every))
        gone = turn_at(fx.commit({row_table.LEGS_TABLE: row_table.legs_text([])}),
                       {**doc, "red": {extra: got}, "owed": {extra: {"after": broken}}, "read": broken}, asks={})
        expect("a form no leg names any more is neither red nor owed",
               extra not in {**gone["red"], **gone["owed"], **gone["passed"]} and gone["forms"] == sorted([plain, app]), gone)

        # Red if a set that measured nothing, or a machine's failure, is an answer.
        start_at = git(root, "rev-parse", "HEAD").decode().strip()
        dead = fx.commit({"w/engine/src/lib.rs": "//! three\n" + lib})
        silent.add(dead)
        nothing = turn_at(dead, {**fresh(), "read": start_at}, asks={f"{start_at}..{dead}": [app]})
        expect("a turn no machine answered is no answer, and what a landing asked stays asked",
               answers(nothing["tips"][dead]) == 0 and nothing["owed"] == {app: {"after": start_at}} and nothing["red"] == {}
               and "the set ended 2" in nothing["tips"][dead]["why"], nothing)
        silent.clear()
        wordless.add(dead)
        machine = turn_at(dead, fresh())
        expect("a failure with no compiler's error is no red", machine["red"] == {} and answers(machine["tips"][dead]) == 0, machine)
        wordless.clear()

        # The hole.
        chain = [(dead, 5000), (broken, 4000), (later, 3000)]
        shown = show(nothing, chain, 5001.0)
        expect("a last turn with no answer is red, with why",
               any(x.startswith("RED: the last turn") and "were not measured" in x for x in shown), shown)
        expect("a tier that never ended a turn is red", show(fresh(), chain, 0.0)[0].startswith("RED: no turn has ended"))
        judged = {**fresh(), "last": broken, "tips": {broken: {"at": 4000, "kept": 1, "passed": 0, "failed": 0, "why": ""}}}
        late = 5000.0 + GRACE_SECS
        expect("a landing past its hour with no turn is red, and one within it is not",
               len(holes(judged, chain, late + 1)) == 1 and not holes(judged, chain, late)
               and "1 landing(s)" in holes(judged, chain, late + 1)[0], holes(judged, chain, late + 1))
        ended(judged, broken, {"at": 6000, "kept": 0, "passed": 0, "failed": 0, "unmeasured": 0, "why": "x"})
        expect("a turn that got nothing takes no answer of the tip away", answers(judged["tips"][broken]) == 1, judged)

        # The rows.
        day = dt.date(2026, 12, 24)
        text, opened, closed = rows_text(None, red, day)
        row = red_lanes.load(text)[0][0]
        expect("a red form is a row its item owns", opened == [app] and closed == [] and row["culprit"] == "I" + "c" * 40
               and row["owner"] == got["owner"] and row["tip"] == breaks and red_lanes.check(json.loads(text), set()) == [], text)
        expect("a row that stands is written once", rows_text(text, red, day)[1:] == ([], []))
        expect("a row whose form was not answered stays", rows_text(text, fresh(), day)[1:] == ([], []))
        cleared, _, went = rows_text(text, back, day)
        expect("a row goes when its form compiles", went == [app] and red_lanes.load(cleared)[0] == [], cleared)
        orphan = rows_text(None, {**fresh(), "red": {extra: got}}, day)[0]
        expect("a row goes when no leg names its form", rows_text(orphan, gone, day)[2] == [extra]
               and rows_text(orphan, fresh(), day)[2] == [], orphan)
        nobody, _, _ = rows_text(None, {**fresh(), "red": {app: unknown}}, day)
        expect("a red nobody is charged with has no owner in its row", "owner" not in red_lanes.load(nobody)[0][0]
               and red_lanes.check(json.loads(nobody), set()) == [], nobody)
        at = root / ".git" / "tier"
        at.mkdir()
        unknown_yet = read(at)
        (at / KNOWN).write_text('{"v": 1, "passed": []}', encoding="utf-8")
        expect("no file, and a file this did not write, read as nothing known", unknown_yet == read(at) == fresh())
        keep(at, red)
        expect("what is kept is read back", read(at) == red)
        earlier = {k: v for k, v in red.items() if k != "lanes"}
        keep(at, earlier)
        expect("a file written before the lanes were judged keeps what it knows", read(at) == {**earlier, "lanes": {}})

        # The lanes. Red if the turn hands the script a word it refuses: no lane is then judged.
        script = (Path(__file__).resolve().parents[1] / "postsubmit.sh").read_text(encoding="utf-8")
        flags = [word for word in lanes_argv(later, Path("o")) if word.startswith("--")]
        expect("the script that judges the lanes reads every flag it is given", len(flags) == 3
               and all(re.search(rf"^\s*(?:\S+\|)?{flag}\)", script, re.M) for flag in flags), flags)
        out = at / "outcomes.json"
        lane = LANES[0]
        named = ledger.store_root(root) / postsubmit.TIPS_DIR / postsubmit.REPAY_DIR / lane / later
        named.mkdir(parents=True)
        merge = git(root, "commit-tree", "-p", quiet, "-p", breaks, "-m", "Merge", f"{breaks}^{{tree}}",
                    env=FIXTURE_COMMIT_ENV).decode().strip()
        (named / "culprit.json").write_text(json.dumps({"culprit": merge}), encoding="utf-8")

        def said_of(**units: dict) -> dict:
            out.write_text(json.dumps({"tip": later, "lanes": units}), encoding="utf-8")
            return lanes_said(root, 1, out, 100.0)

        def lines_of(lanes: dict) -> list[str]:
            """What is said of `lane` and its parts, the other lanes of a turn left out."""
            return [x for x in lane_lines({**fresh(), "lanes": lanes}, 160.0) if re.search(rf" {lane}[ :]", x)]

        broke = said_of(**{lane: {"outcome": "red", "legs": ["edges"]}})
        lines = lines_of(broke)
        expect("a red lane names the landing it turned red at, its item and its leg", broke[lane]["since"] == merge
               and lines == [f"RED: the lane {lane} is red at {later[:12]}, 1 min ago, since {merge[:12]}, "
                             f"{landed_item(root, merge)[1]}; its red leg(s): edges"] and "Take the table" in lines[0], lines)
        # Red if a lane that was red already loses the landing it was charged to at the next tip.
        known = said_of(**{lane: {"outcome": "red", "red_at": later}, f"{lane}:p": {"outcome": "red", "red_at": quiet}})
        out.write_text(json.dumps({"tip": quiet, "lanes": {lane: {"outcome": "red", "red_at": later}}}), encoding="utf-8")
        expect("a lane red since a tip before keeps the landing it was charged to there", known[lane]["since"] == merge
               and known[f"{lane}:p"]["since"] == "" and lanes_said(root, 1, out, 1.0)[lane]["since"] == merge, known)
        for word, red_too in (("pass", False), ("quarantined", False), ("flaky", True), ("unmeasured", True)):
            lines = lines_of(said_of(**{lane: {"outcome": word}}))
            expect(f"a lane that is {word} is {'red' if red_too else 'said'}", len(lines) == 1 and word in lines[0]
                   and lines[0].startswith("RED") == red_too, lines)
        split = said_of(**{f"{lane}:a": {"outcome": "pass"}, f"{lane}:b": {"outcome": "red"}})
        expect("each part of a lane is said, and none stands for another",
               [x.startswith("RED") for x in lines_of(split)] == [False, True], split)
        out.write_text("cut", encoding="utf-8")
        for none in (said_of(), lanes_said(root, 2, at / "nowhere", 1.0)):
            lines = lane_lines({**fresh(), "lanes": none}, 160.0)
            expect("a run that said nothing of a lane is red, with how it ended",
                   len(lines) == len(LANES) and all(x.startswith("RED") and "and said nothing of it" in x for x in lines), lines)
        expect("a lane no turn judged is red", lane_lines(fresh(), 1.0)
               == [f"RED: no turn has judged the lane {x} in this clone" for x in LANES])

        # Whose code judges. A tip whose own program says what it was asked, asked from a tree that has another.
        says = ("import pathlib, sys\nat = pathlib.Path.cwd()\n"
                "print(*sys.argv[1:], pathlib.Path(__file__).resolve() == at / 'scripts/lib/postsubmit_forms.py',\n"
                "      (at / 'sub').read_text(), file=open(at.parents[2] / '.git/said', 'a'))\nsys.exit(STATUS)\n")
        git(root, "remote", "add", preflight.REMOTE, str(root))
        git(root, "config", "commit.gpgsign", "false")
        moved_with: list[Path] = []

        def laid(copy: Path) -> None:
            moved_with.append(copy)
            (copy / "sub").write_text("laid", encoding="utf-8")

        def asked_at(status: int) -> tuple[str, int, dict, list[str]]:
            """A turn at a main whose program ends `status`, while the caller's tree stands elsewhere."""
            tip = fx.commit({"scripts/lib/postsubmit_forms.py": says.replace("STATUS", str(status))})
            git(root, "branch", "-f", preflight.TARGET, tip)
            git(root, "checkout", "-q", "--detach", later)
            (root / ".git" / "said").unlink(missing_ok=True)
            code = ask(root, laid, lambda: 5000.0)
            return tip, code, read(home(root)), (root / ".git" / "said").read_text(encoding="utf-8").splitlines()

        tip, code, doc, words_said = asked_at(0)
        copy = root.joinpath(*queue_forms.COPIES, COPY)
        expect("a tip is judged by its own program, in the tier's copy of it, with its submodules",
               (code, words_said) == (EXIT_OK, [f"--judge {tip} True laid"]) and moved_with == [copy]
               and git(copy, "rev-parse", "HEAD").decode().strip() == tip and doc["tips"] == {}, (code, words_said, doc))
        expect("and the caller's tree is not moved", git(root, "rev-parse", "HEAD").decode().strip() == later
               and "locked" in git(root, "worktree", "list", "--porcelain").decode())
        # Red if a copy left with a file changed, or by a move that was ended, is judged by or ends every turn after it.
        (copy / "scripts/lib/postsubmit_forms.py").write_text("raise SystemExit(7)\n", encoding="utf-8")
        tip, code, doc, words_said = asked_at(3)
        expect("a copy moves to the next tip whatever it was left with", words_said == [f"--judge {tip} True laid"], words_said)
        expect("a judging that ended with nothing kept is a hole", code == EXIT_USAGE and doc["last"] == tip
               and "its own copy ended 3" in doc["tips"][tip]["why"], (code, doc))
        (Path(git(copy, "rev-parse", "--absolute-git-dir").decode().strip()) / "index.lock").write_text("", encoding="utf-8")
        tip, code, _, words_said = asked_at(0)
        expect("one git cannot move is made again", (code, words_said) == (EXIT_OK, [f"--judge {tip} True laid"]), (code, words_said))
        shutil.rmtree(copy)
        tip, code, _, words_said = asked_at(0)
        expect("and so is one that is gone", (code, words_said) == (EXIT_OK, [f"--judge {tip} True laid"]), (code, words_said))

        def no_submodule(_copy: Path) -> None:
            raise GitError("no bx-wt")

        code, doc = ask(root, no_submodule, lambda: 5000.0), read(home(root))
        expect("a copy that could not be laid out is a hole", code == EXIT_USAGE and "no bx-wt" in doc["tips"][tip]["why"], doc)
        git(root, "checkout", "-q", "-B", "master", later)

        # A plan started by a service. Red if it has no compiler where its account has one: 23 turns in a row of
        # 2026-12-25 ended so and judged nothing.
        account = root / "account"
        found = account / ".cargo" / "bin" / "rustc"
        found.parent.mkdir(parents=True)
        found.write_text("#!/bin/sh\n", encoding="utf-8")
        found.chmod(0o755)
        bare = {"PATH": "/nowhere"}
        account_cargo(bare, account)
        expect("a plan with no rustc on its PATH has the account's", bare["PATH"] == f"/nowhere{os.pathsep}{found.parent}", bare)
        said_once, had, none = dict(bare), {"PATH": str(found.parent)}, {"PATH": "/nowhere"}
        account_cargo(bare, account)
        account_cargo(had, root / "another")
        account_cargo(none, root / "another")
        expect("one that has one, or whose account has none, is left as it is",
               bare == said_once and had == {"PATH": str(found.parent)} and none == {"PATH": "/nowhere"}, (bare, had, none))
        elsewhere = {"PATH": "/nowhere", "CARGO_HOME": str(account / ".cargo")}
        account_cargo(elsewhere, root / "another")
        expect("and CARGO_HOME says where the account's is", elsewhere["PATH"].endswith(str(found.parent)), elsewhere)

        # The plan of a turn bx takes. Three packages wait: `b` longest, one of its units never answered.
        def line(unit: str, **more: object) -> str:
            return json.dumps({"unit": unit, **more})

        def pass_at(at: object, stamp: str = "s", **more: object) -> dict:
            return {"last": {"verdict": "pass", "commit": "c", "at": at, "stamp": stamp, **more}}

        looked: list[list[str]] = []

        def stamps_of(units: list[str]) -> dict[str, str]:
            looked.append(units)
            return {u: "s2" if u.endswith("!") else "s" for u in units}

        def judged_of(text: str, units: str, called: str = "", most: int = 9) -> list[str]:
            looked.clear()
            every_one = {u: u[0] for u in units.split()}
            return [u for u, _ in to_judge(known_units(text), every_one, called.split(), stamps_of, most)]

        rows_known = "\n".join([line("a1", **pass_at(50)), line("a2!", **pass_at(60)), line("b1", **pass_at("1970-01-01T00:00:40Z")),
                                line("c1!", **pass_at(70), red_since="x"), line("d1", red_since="x"), line("", **{"last": None})]) + "\n\n"
        got_units = judged_of(rows_known, "a1 a2! b1 b2 c1! d1", "a2! a1 zz")
        # Red if a unit answered at its stamp is judged again, one a landing calls or a red is left out or put behind
        # those that wait, or a unit no longer of the tree is asked for.
        expect("what the landing calls, then the red, then the package that waited longest", got_units == ["a2!", "c1!", "d1", "b2"]
               and known_units(rows_known)["b1"].at == 40.0, (got_units, looked))
        expect("a red answered at its stamp stays the red it is", judged_of(line("a1", **pass_at(1), red_since="x"), "a1") == [])
        expect("a run that read past its inputs answers for no stamp",
               judged_of(line("a1", **pass_at(1, whole_tree=True)), "a1") == ["a1"])
        # Red if what a turn could not finish is dropped, or a unit another turn runs at the same stamp runs twice.
        for state, stamp, units, want in (("unanswered", "s", "a1", ["a1"]), ("running", "s", "a1", []), ("running", "s", "a1!", ["a1!"]),
                                          ("running", "", "a1", ["a1"])):
            text = line(units, asked={"commit": "c", "state": state, "stamp": stamp})
            expect(f"a unit {state} at {stamp or 'no stamp'}, now {units}, is judged: {want}",
                   judged_of(text, units, "", 0) == want == judged_of(text, units, units, 0))
        expect("an unanswered unit answered since at its stamp is not judged again",
               judged_of(line("a1", **pass_at(1), asked={"commit": "c", "state": "unanswered"}), "a1") == [])
        # Red if the cut reaches what must be judged, or looks at more packages than it has room for.
        many = "b1 b2 b3 c1 c2 c3"
        expect("the cut is of the waiting alone, in the order they wait",
               judged_of(line("c3", red_since="x"), many, "c1 c2", 2) == ["c1", "c2", "c3", "b1", "b2"] and looked[1:] == [["b1", "b2", "b3"]],
               looked)
        expect("the package waiting longest is first, whatever its name",
               judged_of("\n".join(line(u, **pass_at(t)) for u, t in (("a1!", 50), ("b1!", 40), ("c1!", 10))), "a1! b1! c1!") == ["c1!", "b1!", "a1!"])
        # Red if a package whose units are all answered ends the look, or each package is asked of the reader alone.
        quiet_known = "\n".join(line(u, **pass_at(n)) for n, u in enumerate("a1 b1 c1 d1 e1 f1 g1".split()))
        expect("what is answered is looked past, twice as many each time",
               judged_of(quiet_known + "\n" + line("h1!", **pass_at(99)), "a1 b1 c1 d1 e1 f1 g1 h1!", "", 1) == ["h1!"]
               and [len(x) for x in looked] == [1, 2, 4, 1], looked)
        expect("with no room none that waits is looked at", judged_of("", many, "", 0) == [] and looked == [], looked)

        def in_front(text: str, units: str, ahead: str, most: int, called: str = "") -> list[str]:
            return [u for u, _ in to_judge(known_units(text), {u: u[0] for u in units.split()}, called.split(), stamps_of, most, ahead.split())]

        # Red if a leg a change reaches by another name waits behind the oldest, or takes every place there is.
        old_first = "\n".join(line(u, **pass_at(t)) for u, t in (("a1!", 1), ("b1!", 9), ("c1!", 5)))
        expect("what goes before those that wait is in front of the oldest, its own oldest first",
               in_front(old_first, "a1! b1! c1!", "b1! c1! zz", 3) == ["c1!", "b1!", "a1!"])
        front = [f"f{n}" for n in range(AHEAD + 5)]
        rest_known = "\n".join([line("w1", **pass_at(1, "x")), *(line(u, **pass_at(5, "x")) for u in front)])
        expect("and leaves the rest of the places to them",
               [u[0] for u in in_front(rest_known, " ".join(["w1", *front]), " ".join(front), AHEAD + 1)] == ["f"] * AHEAD + ["w"])
        expect("one that is called is not counted for a place", in_front("", "a1 b1 c1", "a1 b1", 1, "a1") == ["a1", "b1"])
        expect("with no room none of them is looked at", in_front("", "a1", "a1", 0) == [])
        for bad in ("cut", "[]", '{"last": {}}', '{"unit": "a", "last": {"stamp": "s"}}', '{"unit": "a", "asked": {"state": "lost"}}'):
            try:
                known_units(line("ok") + "\n" + bad)
                expect(f"{bad} is refused", False)
            except ValueError as err:
                expect(f"{bad} is refused by its line", "line 2" in str(err), err)

        legs_now = row_table.legs_text(["app|hook|||", "engine|hook|extra||", "engine|hook|extra|other|"])
        based = fx.commit({"w/engine/src/lib.rs": lib, row_table.LEGS_TABLE: legs_now})
        tip = fx.commit({"w/app/src/lib.rs": "//! four\n" + use})
        leg_units = {f"C1bnl:{row_table.leg_part(leg.name)}": leg.tokens for leg in row_table.legs(row_table.parse(legs_now))}
        lane_units = {f"{lane}:{part}" for lane in LANES for part in ("one", "two")}
        lane_asks: list[list[str]] = []

        def lane_rows(ids: list[str]) -> list[dict]:
            lane_asks.append(ids)
            names = sorted(lane_units) if ids == list(LANES) else [i for i in ids if i not in LANES]
            return [{"id": n, "unit": {"name": n, "argv": ["run", n]}, "digest": "d" + n} for n in names]

        listed_parts = ["app.x", "app.y", "engine.extra"]

        def parts_of(lane: str) -> list[str]:
            expect("a lane whose parts wait is one the planner parts", lane in runci_plan.PARTED_LANES)
            return listed_parts

        def called_by(units: list[str]) -> Callable[[str], leg_forms.Report]:
            def report_of(span: str) -> leg_forms.Report:
                expect("the change read is the one since the last turn's", span == f"{based}..{tip}", span)
                return leg_forms.Report([(f, 1) for u, f in forms_at(tip).items() if u in units], {}, set(), [], {}, [], 0)
            return report_of

        planned = {u["name"]: u for u in plan(root, based, tip, {}, lane_rows, parts_of, called_by([extra]), 0)}
        # Red if a leg of a form the landing asks for is not run with it, or one of another form is.
        expect("a landing's forms and the legs built in them, and no lane", set(planned)
               == {extra, *(u for u, tokens in leg_units.items() if tokens == ("extra",))}, planned)
        expect("two legs of the three are of that form", sum(tokens == ("extra",) for tokens in leg_units.values()) == 2, leg_units)
        tree_now = GitTree(root, tip)
        by_leg_unit = next(u for u, tokens in leg_units.items() if tokens == ("extra",))
        expect("a line is the form's unit with its key, or the leg's with its digest",
               planned[extra] == {**leg_forms.unit(forms_at(tip)[extra], tree_now), "cache": True, "stamp": leg_forms.read_key(forms_at(tip)[extra], tree_now)}
               and planned[by_leg_unit] == {"name": by_leg_unit, "argv": ["run", by_leg_unit], "stamp": f"d{by_leg_unit}"},
               planned)
        same = known_units("\n".join(line(n, **pass_at(9, str(u["stamp"]))) for n, u in planned.items()))
        expect("a turn over what is answered asks for nothing", plan(root, based, tip, same, lane_rows, parts_of, called_by([extra]), 0) == [])
        expect("with room every unit of the tree is reached", {u["name"] for u in plan(root, tip, tip, {}, lane_rows, parts_of, called_by([]))}
               == {plain, extra, app, *leg_units, *(f"{WAITING_LANES[0]}:{p}" for p in listed_parts)})
        part_red = known_units(line(f"{WAITING_LANES[0]}:app.y", red_since="x") + "\n" + line(f"{WAITING_LANES[0]}:gone.z", red_since="x"))
        expect("a red part of a lane no landing asks for is asked for, and one the tree lacks is not",
               {u["name"] for u in plan(root, tip, tip, part_red, lane_rows, parts_of, called_by([]), 0)} == {f"{WAITING_LANES[0]}:app.y"})

        # The set of the lanes. Red if a part answered at its stamp is asked again, one that moved, is red or got no answer is
        # not, or a second turn is asked while one runs.
        def lanes_of(known_text: str) -> tuple[list[str], str]:
            told: list[str] = []
            return [u["name"] for u in plan_lanes(tip, known_units(known_text), lane_rows, told.append)], told[0]

        every_lane = sorted(lane_units)
        done, moved_on, unanswered, late = every_lane[:4]
        answered_all = {u: line(u, **pass_at(9, f"d{u}")) for u in every_lane}
        expect("with nothing known the lanes' turn asks for every part", sorted(lanes_of("")[0]) == every_lane, lanes_of(""))
        expect("a line of it is the lane's unit with its digest, and says nothing of a cache", plan_lanes(tip, {}, lane_rows)[0]
               == {"name": done, "argv": ["run", done], "stamp": f"d{done}"}, plan_lanes(tip, {}, lane_rows)[0])
        some = {**answered_all, moved_on: line(moved_on, **pass_at(9, "older")),
                unanswered: line(unanswered, asked={"commit": based, "state": "unanswered", "stamp": f"d{unanswered}"}),
                late: line(late, last={"verdict": "fail", "commit": based, "at": 9, "stamp": f"d{late}"}, red_since="x")}
        expect("a turn of it asks for what moved and what got no answer, and a red answered at its stamp stays the red it is",
               lanes_of("\n".join(some.values())) == ([moved_on, unanswered],
                                                       f"2 of {len(every_lane)} unit(s) of {', '.join(LANES)} moved since their last answer"),
               lanes_of("\n".join(some.values())))
        some[done] = line(done, asked={"commit": based, "state": "running", "stamp": "older"})
        lane_asks.clear()
        expect("while a turn of it runs another asks for nothing and reads no lane",
               lanes_of("\n".join(some.values())) == ([], f"asks for nothing: the turn at {based[:12]} has not ended") and not lane_asks,
               lanes_of("\n".join(some.values())))
        # The legs of a package that uses what changed. Red if one that names the feature waits, if one that turns it on by
        # another name is dropped or put behind the oldest, or if what the turns before read as changed is forgotten.
        by_leg = {leg.name: f"C1bnl:{row_table.leg_part(leg.name)}" for leg in row_table.legs(row_table.parse(legs_now))}
        one, two, three = by_leg
        chain = git(root, "rev-list", "--first-parent", based).decode().split()
        spans: list[str] = []

        def used(named: list[str], others: list[str], back: list[str]) -> Callable[[str], leg_forms.Users]:
            def users_of(span: str) -> leg_forms.Users:
                spans.append(span)
                return leg_forms.Users(*({n: "at" for n in names} for names in ((named, others) if span == f"{based}..{tip}" else (back, back))))
            return users_of

        def planned_of(known_text: str, users_of: Callable, most: int, base: str = based) -> tuple[list[str], list[str]]:
            told: list[str] = []
            spans.clear()
            got = plan(root, base, tip, known_units(known_text), lane_rows, parts_of, called_by([]), most, users_of, told.append)
            return [u["name"] for u in got], told

        expect("a leg that names a feature around the change is asked for whatever the room",
               planned_of("", used([one], [two], []), 0)[0] == [by_leg[one]])
        expect("one that turns it on by another name is first of those that wait", planned_of("", used([], [two], []), 1)[0] == [by_leg[two]])
        turned_at = [line("x", **pass_at(1, commit=chain[3])), line("y", asked={"commit": chain[2], "state": "running"}),
                     line("z", **pass_at(2, commit=chain[1])), line("w", **pass_at(3, commit=based))]
        expect("so is one of what the turns before read as changed", planned_of("\n".join(turned_at), used([], [], [three]), 1)[0] == [by_leg[three]]
               and spans == [f"{based}..{tip}", f"{chain[LOOK_BACK]}..{based}"], spans)
        expect("with no turn known before this one none is looked back at", planned_of(turned_at[-1], used([], [], []), 0) and len(spans) == 1, spans)
        expect("a turn over no change asks for no users", planned_of("", used([one], [two], []), 0, tip) == ([], []) and not spans, spans)

        # What a turn says of the one before it.
        landed_at = float(git(root, "log", "-1", "--format=%ct", based).decode())
        done_at = [line("a", **pass_at(landed_at + 60, commit=based)), line("b", **pass_at(landed_at + 600, commit=based)),
                 line("c", **pass_at(landed_at + 6000, commit=chain[1]))]
        open_ones = [line("d", asked={"commit": based, "state": state}) for state in ("running", "unanswered", "unanswered")]
        open_ones = [text.replace('"d"', f'"d{n}"') for n, text in enumerate(open_ones)]
        for known_text, want in (("\n".join(done_at), "ended: 2 unit(s) answered; its last answer came 10 min after that commit"),
                                 ("\n".join(done_at + open_ones), "has not ended, 1 unit(s) running and 2 with no answer: 2 unit(s) answered; "
                                                                "its last answer came 10 min after that commit"),
                                 (open_ones[0], "has not ended, 1 unit(s) running and 0 with no answer: 0 unit(s) answered"),
                                 (done_at[-1], "nothing is known of it")):
            told = planned_of(known_text, used([one], [two], []), 0)[1]
            expect(f"the turn before {want}", told[0] in (f"the turn before, at {based[:12]}, {want}", f"the turn before, at {based[:12]}: {want}")
                   and told[1].startswith("1 leg(s) of packages that use a changed one are asked for, and 1 more"), told)
        calls: list[int] = []

        class Reader:
            def __init__(self, _root: Path, ids: list[str]) -> None:
                self.ids = ids
                calls.append(len(ids))

            def lanes(self, rev: str) -> list[dict]:
                return [{"id": i, "unit": {"name": i}} for i in self.ids if rev == tip]

            def digest(self, rev: str, lane: str) -> str:
                return f"{rev}/{lane}"

        crowd = [f"L:{n}" for n in range(NAMED_AT_ONCE + 1)]
        rows = lanes_at(root, tip, Reader)(crowd)
        expect("the lanes' reader is asked for as many units as its command line holds, and for all of them",
               calls == [NAMED_AT_ONCE, 1] and [r["id"] for r in rows] == crowd and rows[-1]["digest"] == f"{tip}/{crowd[-1]}", calls)
        lane_asks.clear()
        plan(root, based, tip, {}, lane_rows, parts_of, called_by([]), 0)
        expect("no lane is read that no one asks for", lane_asks == [], lane_asks)
        with contextlib.redirect_stderr(io.StringIO()) as told:
            codes = [print_plan(root, {}), print_plan(root, {TIP_ENV: tip}),
                     print_plan(root, {TIP_ENV: tip, KNOWN_ENV: str(root / "gone")})]
            (root / "known").write_text("cut\n", encoding="utf-8")
            codes.append(print_plan(root, {TIP_ENV: tip, KNOWN_ENV: str(root / "known")}))
        expect("a plan with no turn's words, or with words it cannot read, is refused",
               codes == [EXIT_USAGE] * 4 and told.getvalue().count("could not be planned") == 2, (codes, told.getvalue()))

        # An empty answer moves the start of the next turn's change to this landing, so it may only be said where everything
        # was read. Red if a failure is said as one, or if what is answered is not.
        def said(known_text: str, at: str = tip, base: str = tip, lanes=lane_rows, parts=lambda _: listed_parts) -> tuple[int, int, str]:
            (root / "known").write_text(known_text, encoding="utf-8")
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
                code = print_plan(root, {BASE_ENV: base, TIP_ENV: at, KNOWN_ENV: str(root / "known")}, lanes, parts)
            return code, len(out.getvalue().splitlines()), err.getvalue()

        whole = plan(root, tip, tip, {}, lane_rows, parts_of, called_by([]))
        answered = "\n".join(line(u["name"], **pass_at(9, str(u["stamp"]))) for u in whole)
        expect("with nothing known every unit is a line, and the answer is one", said("")[:2] == (EXIT_OK, len(whole)) and whole, said(""))
        expect("with every unit answered no line is the answer", said(answered) == (EXIT_OK, 0, ""), said(answered))

        # Red if a derivation near the hook's budget is not named, stays named after one that is not near, or is named
        # again at each turn between; or if the turn that never came near pays for the unit.
        budget = memory_budget()
        line_mb = math.ceil(budget * tool_memory.NEAR_SHARE)

        def named_at(known_text: str, most: int | None) -> list[dict]:
            (root / "known").write_text(known_text, encoding="utf-8")
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
                code = print_plan(root, {BASE_ENV: based, TIP_ENV: tip, KNOWN_ENV: str(root / "known")}, lane_rows, parts_of,
                                  lambda _root, span: called_by([])(span), lambda: most)
            assert code == EXIT_OK and "the turn before, at" in err.getvalue(), (code, err.getvalue())
            return [u for u in map(json.loads, out.getvalue().splitlines()) if u["name"] == MEMORY_UNIT]

        near_red = line(MEMORY_UNIT, last={"verdict": "fail", "commit": "c", "at": 5, "stamp": "near"}, red_since="x")
        for what, known_text, most, want in (("near and new", "", line_mb, ["1"]), ("under and new", "", line_mb - 1, []),
                                             ("not held", "", None, []), ("near and red", near_red, budget, []),
                                             ("under and red", near_red, line_mb - 1, ["0"]),
                                             ("under and passed", line(MEMORY_UNIT, **pass_at(6, "under")), 1, [])):
            got_named = named_at(known_text, most)
            expect(f"a derivation {what} asks for the unit that says so: {want}", [u["argv"][-1] for u in got_named] == want, got_named)
        ran = [subprocess.run(u["argv"], capture_output=True, text=True, check=False) for u in named_at("", line_mb)]
        expect("the unit fails and says both numbers", [r.returncode for r in ran] == [1]
               and f"took {line_mb} MB" in ran[0].stdout and f"near the {budget} MB" in ran[0].stdout, ran)

        def broken(_ids: list[str]) -> list[dict]:
            raise ledger.LedgerError("the reader ended 1")

        treeless = fx.commit({"w/Cargo.toml": None, "w/Cargo.lock": None})
        for what, got_said in (("a reader of the lanes that failed", said(answered, lanes=broken)),
                               ("a reader that gave a leg no unit", said(answered, lanes=lambda _: [])),
                               ("a base this clone does not hold", said(answered, base="0" * 40)),
                               ("a tree no form was read of", said(answered, treeless, treeless))):
            expect(f"{what} is no answer", got_said[:2] == (EXIT_USAGE, 0) and "could not be planned" in got_said[2], got_said)

        def said_of_lanes(known_text: str, lanes=lane_rows) -> tuple[int, int, str]:
            (root / "known").write_text(known_text, encoding="utf-8")
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
                code = print_lanes(root, {TIP_ENV: tip, KNOWN_ENV: str(root / "known")}, lanes)
            return code, len(out.getvalue().splitlines()), err.getvalue()

        expect("the lanes' plan is printed as the forms' is, a line a unit", said_of_lanes("")[:2] == (EXIT_OK, len(every_lane)), said_of_lanes(""))
        expect("with every part answered no line is the answer", said_of_lanes("\n".join(answered_all.values()))[:2] == (EXIT_OK, 0))
        short = said_of_lanes("", lambda _: [r for r in lane_rows(list(LANES)) if not r["id"].startswith(LANES[1])])
        expect("a lane its reader gives no unit of is no answer, and is named", short[:2] == (EXIT_USAGE, 0) and LANES[1] in short[2]
               and "postsubmit-lanes: what the landing asks for could not be planned" in short[2], short)

    print(f"postsubmit_forms selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    what = parser.add_mutually_exclusive_group(required=True)
    for flag in ("--start", "--ask", "--show", "--plan", "--plan-lanes", "--selftest"):
        what.add_argument(flag, action="store_true")
    what.add_argument("--rows", metavar="FILE", type=Path)
    what.add_argument("--judge", metavar="COMMIT")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.plan:
        account_cargo(os.environ, Path.home())
        return print_plan(ROOT, dict(os.environ))
    if args.plan_lanes:
        account_cargo(os.environ, Path.home())
        return print_lanes(ROOT, dict(os.environ))
    if args.start:
        return start(ROOT)
    if args.ask:
        return ask(ROOT)
    if args.judge:
        return judge_tip(ROOT, args.judge)
    if args.rows:
        return rows(ROOT, args.rows)
    try:
        chain = chain_of(ROOT)
    except GitError as err:
        print(f"postsubmit-forms: main could not be read: {err}", file=sys.stderr)
        return EXIT_USAGE
    known = read(home(ROOT))
    try:
        moved = to_ask_again(ROOT, known, chain[0][0]) if chain else set()
    except (GitError, ledger.LedgerError) as err:
        print(f"postsubmit-forms: what main changed since the red forms failed could not be read: {err}", file=sys.stderr)
        moved = set()
    for line in show(known, chain, time.time(), moved) + lane_lines(known, time.time()):
        print(f"postsubmit-forms: {line}")
    return EXIT_OK


if __name__ == "__main__":
    tool_memory.hold(__file__)
    queue_forms.loaded()
    sys.exit(main(sys.argv[1:]))
