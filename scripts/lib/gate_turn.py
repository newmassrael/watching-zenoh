#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the static gates of a landing, in a few units: how Layer C0 is judged on main.

    gate_turn.py --run <unit>    judge the legs of one unit (`UNITS`) at this checkout
    gate_turn.py --check         this tree's lane divides into units a plan can say, each with how many legs
    gate_turn.py --selftest

## Why

Layer C0 has over five hundred legs, a second or two each at the median. A turn of bx's after-landing set judged them as 263
units, a gate and what leans on it. On 2026-12-25 it had answered 97 units in two hours, while eighteen gates were red on
main and nobody heard. Of eight units asked alone, 671 s went to provisioning and 663 s to the legs; planning them took
257 s more, a digest a unit; and each of the eight waited for a machine by itself.

So the legs are judged in the few units of `units_of`, provisioned once each, and the plan reads `run-ci.sh` and no digest:

- `gates:asked`: every leg that is `scripts/wz-verify.sh <gate>` in the form the lane runs that gate by. One call of
  `wz-verify ask` answers them all over one reading of the tree.
- `gates:slow`: the legs of `SLOW`, each longer than all the others of a unit together, so that no other answer waits for them.
- `gates:scripts` and `gates:baselines`, the units of `APART`: dear legs few landings move, a unit's line carrying a stamp, the
  content of all they read, so that it is asked again only once that moved ("A unit with a stamp", below).
- `gates:0` and on, `SHARDS` of them: the rest, a part of the lane (`runci_plan.leg_parts`) whole in one of them, which one
  being told by its name alone, so that a leg stays where it is when another is added.

A gate is graded here whatever its own selftest says, which the lane does not do: the two may be in different units. Both
are named where both are red.

## A unit with a stamp

A gate's selftest is a function of the gate's own code, of the modules it imports and of the few files of the tree it reads,
and so are some checks. The legs of `APART` took 391 of the 1,058 core-seconds of a turn on 2026-12-26, and each landing ran
them all, where 71 of the 245 landings before it moved what those of `gates:scripts` read, and 44 what those of
`gates:baselines` read. So such a unit is planned with a stamp (`stamps_of`, `changed_gate_selftests.Checkout.pass_key`): the
content of its modules, of every module of scripts/lib they import and of the files its row names, and the day. bx hands the
stamp back with the last answer, a pass or a red, and `postsubmit_forms.py` asks for no unit answered at its stamp.

The legs of one unit are moved by much the same files: each unit waits for a place of its own, so six of one leg each took
939 s for 313 s of work.

What a row leaves out is not believed: each leg runs under the audit of `changed_gate_selftests.py` (`run_apart`), and one that
reads a tracked file neither its row nor an import names is red by that file. A program it starts is not seen into and is
named; what such a one reads and no row says is met by the day in the stamp.

## What a unit says

bx keeps the last line a unit printed, cut to 240 characters, so that line tells every red leg first and then why, as far
as it goes (`last_line`), and the lines before it say why of each, and what the unit used: the core-seconds before its first leg and those of its dearest
legs, all of which stand in the file `KEPT` names. Where the names alone are longer, those it has no room
for are told by the code of each (`code_of`), four letters and figures. It says too how long the unit ran, how much of that went
before its first leg and which leg took longest (`Times`): bx keeps when a unit was answered and not when it began, so
without it the wait for a machine and the run read as one. `postsubmit_forms.py --show` reads it back
(`read_last`) and puts each gate in its table by its own name.

## A leg that hangs

The legs of a unit share one run, so one that never ends would take the answers of all with it: bx ends a run that has
said nothing for half an hour and keeps the last line it printed, which names a leg that passed. So a unit whose
processes have neither printed nor worked for `IDLE_SECS` is ended here. The legs that ended are judged as they said,
the one that hangs is red with the commands its processes are waiting in (`waiting`), and one the run did not reach is
red as not judged."""

from __future__ import annotations

import argparse
import concurrent.futures
import contextlib
import hashlib
import io
import itertools
import json
import os
import queue
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
import zlib
from pathlib import Path
from typing import Callable, Collection, Iterable, NamedTuple
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import changed_gate_selftests as arms  # noqa: E402
import lane_decl  # noqa: E402
import leg_words  # noqa: E402
import runci_plan  # noqa: E402
import tool_memory  # noqa: E402

LANE = "C0"
#: How the units are named, and how many hold the legs that are neither asked at once nor slow.
UNIT, ASKED, SLOW_ONES, SHARDS = "gates", "gates:asked", "gates:slow", 3
#: The legs that took a hosted runner of four cores minutes each on 2026-12-24 and 12-25, by the time between their part's
#: line and the next leg's: 186 to 275 s, 154 to 357 s, and over 505 s.
SLOW = ("lane_verdicts", "verdict_ledger", "apt_package_census")


class Bundle(NamedTuple):
    """The legs of a unit with a stamp, the dearest first, and the globs of the tracked files they read past their modules and what
    those import. `first` are the legs of the lane that provision what these need, run by the lane before them."""

    legs: tuple[str, ...]
    reads: tuple[str, ...]
    first: tuple[str, ...] = ()


#: The units with a stamp. A leg is in one for its processor time (145.8 to 8.1 core-seconds each on 2026-12-26), where few
#: landings move what it reads: one that reads the sources of the crates is moved by most, and one that reads the tree through
#: git, as `verdict_ledger` does each job's scripts, reads past what the audit sees. What the modules of a folder or
#: their data are read for is named by the folder.
APART: dict[str, Bundle] = {
    f"{UNIT}:scripts": Bundle(
        ("tool_memory_gate", "land_preflight.selftest", "reason_citation_gate.selftest", "lane_digest.selftest",
         "merge_keeps_parents_gate.selftest", "dll_lanes.selftest"),
        ("scripts/**", ".githooks/pre-push", ".githooks/pre-commit", ".gitattributes", ".gitignore", "bx.toml", "README.md",
         "tools/wz-verify/wz-plan/lane_units.toml", "deploy/capi-reference*.json", "crates/wz-zenoh*/**/*.rs")),
    # What the baselines are read from is what the landing's `abi-file` writes them from (bx.toml), and the selftest lays a
    # tree of every file `MACRO_TREE_RE` of the gate names.
    f"{UNIT}:baselines": Bundle(
        ("capi_abi_baseline_gate", "capi_abi_baseline_gate.selftest"),
        ("Cargo.toml", "**/Cargo.toml", "scripts/lib/*.py", "scripts/lib/*.toml", "crates/wz-capi-core/src/lib.rs",
         "crates/wz-capi-c/src/lib.rs", "docs/abi/**", "crates/wz-capi-*/include/**", "crates/wz-capi-pico/Cargo.toml", "crates/wz-capi-pico/examples/c/**",
         "crates/wz-capi-pico/src/lib.rs", "crates/wz-capi-pico/src/revision_generated.rs", "crates/wz-zenoh/DEFAULT_CONFIG.json5",
         "configs/**", "deploy/Kconfig*", "deploy/wz-config.toml", "vendor/zenoh-pico", "bx.toml", "scripts/abi-file.sh",
         "scripts/requirements-kconfig.txt", "scripts/provision-zig.sh"),
        first=("zig",)),
}
#: The cores and GB a unit is given: `ask` holds near 4 GB and took 26 to 38 s with 17 cores; a unit of legs runs as many at
#: once as it has cores.
ROOM_OF_LEGS = (8, 10)
ROOM = {ASKED: (12, 6)}
#: How many legs of a unit with a stamp run at once: the dearest has a pool of its own.
AT_ONCE = 4
#: The characters bx keeps of the line a run tells its reason in.
SAID_CHARS = 240
CODE_LENGTH = 4
#: The fewest characters what a leg found is told in, and the word before the file that holds what every red leg said.
BRIEFEST, ALL_IN = 20, "all in "
#: Where a unit leaves what its red legs said, by its name after the colon.
KEPT = "target/gates/{}.txt"
#: How much of what a red gate said is printed: its end, which holds its verdict.
GATE_LINES = 200
#: How many of a unit's longest legs are printed.
LONGEST = 10
#: How long a unit stands still before it is ended, in seconds: bx ends one that says nothing for half an hour. The share
#: of a core under which it stands still is above what the loops that wait for a leg take: a unit bx ended had used 16 s
#: of CPU in half an hour. And how often it is looked at.
IDLE_SECS, IDLE_SHARE, LOOK_SECS = 300.0, 0.02, 5.0
#: How many of the commands a hung run waits in are said, and how much of each.
ENDS_SAID, WORDS_OF_ONE = 3, 90
#: The commands that wait for the run itself, so say nothing of why it stands still: its log's tee and a leg's reader.
_WAITS_FOR_THE_RUN = re.compile(r"^tee |\bleg_output\.py --follow\b")
_SAID = re.compile(r"^gates: (\d+) of \d+ red(?: in \d+ s[^:]*)?: (.*)$")
_MORE = re.compile(r"^\+(\d+) more$")
_CODED = re.compile(rf"^\+(\d+): ((?:[0-9a-z]{{{CODE_LENGTH}}} ?)+?)(?: \+(\d+) more)?$")


def commands(body: str) -> dict[str, list[str]]:
    """The command of each leg of the lane body `body`, its redirections left out."""
    lines = body.split("\n")
    out = {}
    for first, last, name, _ in runci_plan.leg_statements(body):
        words = " ".join(line.rstrip().rstrip("\\") for line in lines[first:last + 1]).split()
        out[name] = [w for w in words[words.index("--") + 1:] if not w.startswith((">", "2>"))] if "--" in words else []
    return out


def asked_gate(command: list[str]) -> str:
    """The gate `wz-verify ask` answers in place of `command`, "" where it answers another form or none."""
    if command[:2] == ["bash", "scripts/wz-verify.sh"] and command[3:] in ([], ["--check"]) and not command[2].startswith("-"):
        return command[2]
    return ""


def arm_of(command: list[str]) -> arms.Arm | None:
    """The selftest or the check of a module of scripts/lib `command` runs, None where it is another command."""
    if len(command) > 2 and command[0] == "python3" and arms.is_lib_module(command[1]) and command[2] in (arms.SELFTEST, "--check"):
        return arms.Arm(command[1], " ".join(command[2:]), "")
    return None


def units_of(body: str, own: dict[str, Bundle] = APART) -> dict[str, list[str]]:
    """Each unit and its legs. ValueError unless every leg the lane declares is in one unit and no more, for a leg of `SLOW` or of
    `own` the lane has not, for one of `own` that is no module's arm, and for a unit left with none."""
    ran = commands(body)
    parts = runci_plan.leg_parts(body)
    judged = [leg for bundle in own.values() for leg in bundle.legs]
    for table, legs in (("SLOW", SLOW), ("APART", [*judged, *(leg for bundle in own.values() for leg in bundle.first)])):
        lost = [leg for leg in legs if leg not in ran]
        if lost:
            raise ValueError(f"{', '.join(lost)}: named in {table} and no leg of {LANE}")
    other = [leg for leg in judged if arm_of(ran[leg]) is None]
    if other:
        raise ValueError(f"{', '.join(other)}: named in APART and no arm of a module of {arms.LIB_PREFIX}")
    asked: dict[str, str] = {}
    for leg, command in ran.items():
        if asked_gate(command):
            asked.setdefault(asked_gate(command), leg)
    units: dict[str, list[str]] = {ASKED: list(asked.values()), SLOW_ONES: list(SLOW),
                                   **{unit: [*bundle.first, *bundle.legs] for unit, bundle in own.items()}}
    units.update({f"{UNIT}:{n}": [] for n in range(SHARDS)})
    apart = {leg for legs in units.values() for leg in legs}
    for part, legs in parts.items():
        units[f"{UNIT}:{zlib.crc32(part.encode()) % SHARDS}"] += [leg for leg in legs if leg not in apart]
    found = runci_plan.leg_partition_findings([name for _, _, name, _ in runci_plan.leg_statements(body)], list(units.values()))
    if found:
        raise ValueError(f"the units are no partition of {LANE}'s legs: {'; '.join(found)}")
    return units


def legs_here(root: Path, unit: str) -> list[str]:
    """The legs of `unit` in the tree at `root`, none where the tree says none."""
    try:
        return units_of(lane_body(root)).get(unit, [])
    except (OSError, ValueError):
        return []


def lane_body(root: Path) -> str:
    return runci_plan.lane_bodies((root / runci_plan.RUNCI).read_text(encoding="utf-8")).get(LANE, "")


def plan_lines() -> list[dict]:
    """The units as the lines of a bx plan, each asking of its machine what the lane's own does. Run from the root."""
    decl, bx = Path(lane_decl.DECL_PATH), runci_plan.BX_TOML
    whole, = runci_plan.plan(runci_plan.RUNCI.read_text(encoding="utf-8"), [LANE], runci_plan.hosted_runs(runci_plan.read_workflows()),
                             parts={LANE: [UNIT]}, doors=runci_plan.checkout_doors(),
                             resources_by_lane=runci_plan.lane_resources(decl.read_text(encoding="utf-8")),
                             image=runci_plan.tree_image(bx.read_text(encoding="utf-8")))
    body = lane_body(Path("."))
    return lines_of(whole, units_of(body), stamps_of(arms.checkout_at(Path(".").resolve()), commands(body), time.strftime("%Y-%m-%d", time.gmtime())))


def stamps_of(tree: arms.Checkout, ran: dict[str, list[str]], day: str, own: dict[str, Bundle] = APART) -> dict[str, str]:
    """The stamp of each unit of `own` in `tree` on `day`; none for one a leg of which has none, which is asked every time."""
    out = {}
    for unit, bundle in own.items():
        keys = [tree.pass_key(arm, day, bundle.reads) if (arm := arm_of(ran.get(leg, []))) is not None else None for leg in bundle.legs]
        if None not in keys:
            out[unit] = hashlib.sha256(json.dumps(keys).encode()).hexdigest()
    return out


def idle_rows(tracked: Collection[str], own: dict[str, Bundle] = APART) -> list[str]:
    """Each glob of `own` that names no path of `tracked`, with its unit: a row says what is read, not what might be."""
    return [f"{unit} {glob}" for unit, bundle in own.items() for glob in bundle.reads if not any(arms.matches(path, (glob,)) for path in tracked)]


def unanswered(lines: list[dict], last: Callable[[str], str]) -> list[dict]:
    """Those of `lines` that ask what the last answer of their unit does not say, `last` giving the stamp that one was made at."""
    return [line for line in lines if not line.get("stamp") or line["stamp"] != last(line["name"])]


def lines_of(whole: dict, units: Iterable[str], stamps: dict[str, str] | None = None) -> list[dict]:
    """The plan line of each of `units`, `whole` being the lane's, with its stamp of `stamps`. The unit that asks and those of
    `APART` write their own `KEPT` alone in the tree, so they do not take turns with a lane of their machine."""
    out = []
    for name in units:
        cores, mem_gb = ROOM.get(name, ROOM_OF_LEGS)
        line = {**whole, "name": name, "argv": ["python3", "scripts/lib/gate_turn.py", "--run", name], "parallelism": cores, "mem_gb": mem_gb,
                "artifacts": [*whole.get("artifacts", ()), KEPT.format(name.partition(":")[2])]}
        if name == ASKED or name in APART:
            line = {key: value for key, value in line.items() if key != "exclusive"}
        if name in (stamps or {}):
            line["stamp"] = stamps[name]
        out.append(line)
    return out


def code_of(leg: str) -> str:
    """The code a leg is told by where its name has no room, of its name alone."""
    figures = "0123456789abcdefghijklmnopqrstuvwxyz"
    left, code = int.from_bytes(hashlib.sha256(leg.encode()).digest()[:8], "big"), ""
    for _ in range(CODE_LENGTH):
        left, one = divmod(left, len(figures))
        code += figures[one]
    return code


#: What the ledger writes of a leg at `WZ_RUNCI_LEGS_SPENT`: the lane, the leg, and its user and system time.
_SPENT = re.compile(r"^(\S+) (\S+) (\d+)m([\d.,]+)s (\d+)m([\d.,]+)s$")


def _used() -> float:
    """The core-seconds of the processes this one has waited for, and of those they waited for."""
    now = os.times()
    return now.children_user + now.children_system


class Times:
    """How long a unit runs from its making, by `clock`: when its first leg began, and the seconds of each leg that ended. And
    what its processes used, by `used`: the core-seconds that went before the first leg, and those of each leg."""

    def __init__(self, clock: Callable[[], float] = time.monotonic, used: Callable[[], float] = _used) -> None:
        self._clock, self._from, self._used, self._used_from = clock, clock(), used, used()
        self.before = 0.0
        self.cores: dict[str, float] = {}
        self._open: dict[str, float] = {}
        self.first: float | None = None
        self.legs: dict[str, float] = {}

    def begin(self) -> float:
        """The seconds so far, at which a leg begins."""
        now = self._clock() - self._from
        if self.first is None:
            self.first, self.before = now, self._used() - self._used_from
        return now

    def feed(self, line: str) -> None:
        """Read a line of the ledger as it comes. A close names each red leg again, which ended before."""
        match = leg_words.LEG_SAID.search(line)
        if match is None:
            return
        word, _, leg = match.groups()
        if word == leg_words.BEGAN:
            self._open[leg] = self.begin()
        elif leg in self._open:
            self.legs[leg] = self._clock() - self._from - self._open.pop(leg)

    def running(self) -> dict[str, float]:
        """How long each leg that began and has not ended has run."""
        return {leg: self._clock() - self._from - began for leg, began in self._open.items()}

    def longest(self) -> list[tuple[str, float]]:
        return sorted(self.legs.items(), key=lambda leg: (-leg[1], leg[0]))

    def spent(self, written: str) -> None:
        """Read what each leg used from the lines the ledger `written` (scripts/run-ci.sh, `WZ_RUNCI_LEGS_SPENT`)."""
        for line in written.splitlines():
            if (match := _SPENT.match(line)) is not None:
                _, leg, *both = match.groups()
                self.cores[leg] = sum(int(minutes) * 60 + float(secs.replace(",", ".")) for minutes, secs in zip(both[::2], both[1::2]))

    def dearest(self) -> list[tuple[str, float]]:
        return sorted(self.cores.items(), key=lambda leg: (-leg[1], leg[0]))

    def used(self) -> str:
        """What the unit used, and of that what went before its legs and what each of its dearest used."""
        known = [f"{self.before:.0f} before the legs", *(f"{leg} {secs:.1f}" for leg, secs in self.dearest()[:LONGEST])]
        return f"{self._used() - self._used_from:.0f} core-seconds: {', '.join(known)}"

    def said(self) -> str:
        """` in <n> s (<n> to begin, <longest leg> <n>)`, short of what is not known."""
        known = [] if self.first is None else [f"{self.first:.0f} to begin"]
        known += [f"{leg} {secs:.0f}" for leg, secs in self.longest()[:1]]
        return f" in {self._clock() - self._from:.0f} s" + (f" ({', '.join(known)})" if known else "")


#: A file a finding names, with its line; and one named with none, which has a directory. The second is as often the
#: remedy's or the rule's as what is wrong, so no word gives way to it.
_PLACE = re.compile(r"(?<![\w./-])(?:[\w.@+-]+/)*[\w.@+-]+\.[a-z]{1,6}:\d+")
_FILE = re.compile(r"(?<![\w./-])(?:[\w.@+-]+/)+[\w.@+-]+\.[a-z]{1,6}\b")
#: The line a selftest says its own failure in. What its arms make fail prints marks too.
_SELFTEST_RED = re.compile(r"(?i:selftest)\b.*\b(FAIL|(?i:[1-9]\d* fail))|\bFAIL\w*\b.*\b(?i:selftest)")
_SAID_OK = re.compile(r"^\s*(ok|PASS)\b|: ok$")


def finding(leg: str, lines: list[str], why: str = "") -> str:
    """The first thing a red leg found, of the `lines` it printed, `why` where they say none. A gate's is the first line with a place
    from its first mark (`leg_words.RED_MARK`) on, as the mark is often a heading; the first with a file under the mark; the first
    with a place before it, as it is often the sum of what stands over it; or the mark and the line after it. A
    selftest's is the line in which it says so itself."""
    said = [line.strip() for line in lines if line.strip() and not _SAID_OK.search(line)]
    if leg.endswith("selftest"):
        return next((line for line in said if _SELFTEST_RED.search(line)), why)
    at = next((n for n, line in enumerate(said) if leg_words.RED_MARK.search(line)), None)
    if at is None:
        return why
    placed = next(itertools.chain((line for line in said[at:] if _PLACE.search(line)), (line for line in said[at + 1:] if _FILE.search(line)),
                                  (line for line in said[:at] if _PLACE.search(line))), "")
    return re.sub(r"^[-*] ", "", placed) or " ".join(said[at:at + 2] if said[at].endswith((":", "FAIL")) else said[at:at + 1])


def brief(why: str, most: int) -> str:
    """`why` in `most` characters, with the place it names kept whole: its directories go before it does."""
    if len(why) <= most:
        return why
    place = _PLACE.search(why)
    if place is not None and place.end() > most:
        named = place.group() if len(place.group()) <= most else place.group().rpartition("/")[2]
        why = f"{named} {why[place.end():].lstrip(' :')}"
        if len(named) >= most:
            return named
    return why if len(why) <= most else why[:most + 1].rpartition(" ")[0] or why[:most]


def last_line(reds: dict[str, str], total: int, took: str = "", place: str = "") -> str:
    """The line bx keeps: how many of the unit's legs are red, and what it `took` (`Times.said`); their names, the last of them by
    their codes where the names have no room, and by their number where the codes have none; then what each found, in the
    order of the names. Where that has no room each is told as briefly as the others (`brief`), then those that have room, and
    the line ends with `place`, the file that holds them all."""
    if not reds:
        return f"gates: none of {total} red{took}"
    names = list(reds)
    whys = [" ".join(why.replace(" | ", " / ").split()).removeprefix(f"{leg}: ") or "-" for leg, why in reds.items()]
    short, end = took.partition(" (")[0], f" | {ALL_IN}{place}" if place else ""

    def told(named: int, coded: int, spent: str = short) -> str:
        left = len(names) - named
        more = f" +{left - coded} more" if left > coded else ""
        codes = f"+{left}: {' '.join(map(code_of, names[named:named + coded]))}{more}"
        return f"gates: {len(reds)} of {total} red{spent}: " + ", ".join(names[:named] + ([codes] if left else []))

    def lines() -> Iterable[str]:
        every = len(names)
        for spent in (took, short):
            yield " | ".join([told(every, 0, spent), *whys])
        for most in range(SAID_CHARS, BRIEFEST - 1, -5):
            yield " | ".join([told(every, 0), *(brief(why, most) for why in whys)]) + end
        for few in range(every - 1, -1, -1):
            yield " | ".join([told(every, 0), *(brief(why, BRIEFEST) for why in whys[:few])]) + end
        for tail in dict.fromkeys((end, "")):
            yield from (told(named, every - named) + tail for named in range(every, -1, -1))
        yield from (told(0, coded) for coded in range(every - 1, 0, -1))

    return next(line for line in lines() if len(line) <= SAID_CHARS)


def read_last(said: str, legs: Iterable[str] = ()) -> dict[str, str] | None:
    """The red legs a line of `last_line` tells, each with what it found ("" where the line does not reach it): one it names, one of
    `legs` (the unit's) by its code, a code none of them has as itself, one that two of them have as both; and those it only
    counts, as `+<n> more`. None for another line."""
    match = _SAID.match(said.strip())
    if match is None:
        return None
    names, *whys = match.group(2).split(" | ")
    *plain, last = names.split(", ")
    coded = _CODED.match(last)
    if coded:
        by_code: dict[str, list[str]] = {}
        for leg in legs:
            by_code.setdefault(code_of(leg), []).append(leg)
        codes = coded.group(2).split()
        plain += [" or ".join(by_code.get(code, [code])) for code in codes]
        if coded.group(3):
            plain.append(f"+{coded.group(3)} more")
        if int(coded.group(1)) != len(codes) + int(coded.group(3) or 0):
            return None
    else:
        plain.append(last)
    reds = dict.fromkeys(plain, "")
    # The lines before 2026-12-26 say the leg before each why; those since are in the order of the names.
    if whys and whys[0].startswith(f"{plain[0]}: "):
        reds.update((leg, text) for leg, _, text in (why.partition(": ") for why in whys) if leg in reds)
    else:
        reds.update(zip(plain, (why for why in whys if not why.startswith(ALL_IN))))
    counted = sum(int(more.group(1)) if (more := _MORE.match(name)) else 1 for name in reds)
    return reds if counted == int(match.group(1)) else None


def answers(printed: str, legs: dict[str, str], times: Times, kept: dict[str, list[str]]) -> dict[str, str]:
    """The reds of what `wz-verify ask` `printed`, by leg, `legs` being the leg of each gate asked, whose seconds go to
    `times` and the lines of a red one to `kept`; a gate it gave no answer of is red. Says each red gate's own words. ValueError
    where it printed no answer at all."""
    try:
        rows = {row["gate"]: row for row in json.loads(printed)["gates"]}
    except (KeyError, TypeError, ValueError) as err:
        raise ValueError(f"wz-verify ask printed no answer: {err!r}") from err
    reds = {}
    for gate, leg in legs.items():
        row = rows.get(gate)
        if row is None:
            reds[leg] = "wz-verify ask gave no answer of it"
            continue
        times.legs[leg] = row["secs"]
        if row["code"] != 0:
            reader = leg_words.RedReader(LANE)
            said = str(row["said"]).splitlines()
            for line in said:
                reader.feed(line)
            kept[leg] = said
            reds[leg] = finding(leg, said, reader.said()) or f"exit {row['code']}, and it printed nothing"
            print(f"---- {leg}: exit {row['code']} in {row['secs']:.1f} s, asked for `{gate}`")
            for line in said[-GATE_LINES:]:
                print(f"  {line}")
    return reds


def run_asked(legs: list[str], ran: dict[str, list[str]], hosted: dict[str, runci_plan.Hosted], times: Times,
              kept: dict[str, list[str]]) -> dict[str, str]:
    """The reds of the gates one call answers, asked in the environment the hosted job gives the lane."""
    of = hosted[LANE]
    runci_plan.provision(LANE, of, dict(os.environ))
    gates = {asked_gate(ran[leg]): leg for leg in legs}
    times.begin()
    asked = subprocess.run(["bash", "scripts/wz-verify.sh", "ask", *gates], env={**os.environ, **of.env}, stdout=subprocess.PIPE,
                           text=True, check=False)
    if asked.returncode != 0:
        raise ValueError(f"wz-verify ask ended {asked.returncode}")
    return answers(asked.stdout, gates, times, kept)


class LegLines:
    """The lines each leg the ledger failed printed, which stand before the line that says it failed."""

    def __init__(self, kept: dict[str, list[str]]) -> None:
        self.kept, self._lines = kept, []
        self._failed = re.compile(rf"^  {re.escape(LANE)} FAIL: leg (\S+) ")

    def feed(self, line: str) -> None:
        match, said = self._failed.match(line), leg_words.LEG_SAID.search(line)
        if match is not None:
            self.kept.setdefault(match.group(1), self._lines)
            self._lines = []
        elif (wrote := leg_words.LEG_WROTE.search(line)) is not None and wrote.group(1) == LANE:
            self._lines = []
        elif said is None:
            self._lines.append(line.rstrip())
        elif said.group(1) != leg_words.FAILED:
            self._lines = []


class Process(NamedTuple):
    """One process of a run: its parent, the CPU seconds it and the children it waited for used, and its command."""

    parent: int
    cpu: float
    words: str


def processes_of(root: int, proc: Path = Path("/proc")) -> dict[int, Process]:
    """The process `root` and all it started, by their ids, as `proc` says them now."""
    tick = os.sysconf("SC_CLK_TCK")
    every: dict[int, Process] = {}
    for entry in proc.iterdir():
        if not entry.name.isdigit():
            continue
        try:
            stat = (entry / "stat").read_text(encoding="utf-8", errors="replace")
            command = (entry / "cmdline").read_bytes().decode("utf-8", "replace")
        except OSError:
            continue
        # The name, in parentheses, may hold a blank or a parenthesis of its own.
        name, _, rest = stat.partition("(")[2].rpartition(")")
        fields = rest.split()
        words = [word.rpartition("/")[2] or word for word in command.split("\0") if word]
        every[int(entry.name)] = Process(int(fields[1]), sum(map(int, fields[11:15])) / tick, " ".join(words) or name)
    found = {pid: every[pid] for pid in [root] if pid in every}
    grown = True
    while grown:
        more = {pid: one for pid, one in every.items() if pid not in found and one.parent in found}
        found.update(more)
        grown = bool(more)
    return found


def waiting(run: dict[int, Process]) -> str:
    """What the processes of a run that stands still wait in: the commands of those that started none that still runs, and
    those that wait for the run itself only where there is no other."""
    parents = {one.parent for one in run.values()}
    every = [run[pid].words for pid in sorted(run) if pid not in parents]
    ends = list(dict.fromkeys(words[:WORDS_OF_ONE] for words in [w for w in every if not _WAITS_FOR_THE_RUN.search(w)] or every))
    return "; ".join(ends[:ENDS_SAID]) + (f"; {len(ends) - ENDS_SAID} more" if len(ends) > ENDS_SAID else "")


class Still:
    """How long a run has stood still: since it last printed, or its processes last worked `IDLE_SHARE` of a core."""

    def __init__(self, now: float, idle: float) -> None:
        self.idle, self._from, self._cpu = idle, now, 0.0

    def heard(self, now: float) -> None:
        self._from, self._cpu = now, -1.0

    def looked(self, now: float, cpu: float) -> bool:
        """Whether the run, which has used `cpu` seconds in all, has stood still for `idle` seconds. Fewer than before is a
        process that ended and was waited for by none of the run."""
        if self._cpu < 0 or cpu < self._cpu or cpu - self._cpu > IDLE_SHARE * self.idle:
            self._from, self._cpu = now if self._cpu >= 0 else self._from, cpu
        return now - self._from >= self.idle


class Hung(Exception):
    """A run was ended for standing still; it says what its processes waited in."""


def call_watching(argv: list[str], env: dict[str, str], feed: Callable[[str], None], idle: float, look: float,
                  spent: Callable[[float], None] | None = None) -> int:
    """Run `argv` as `runci_plan.call_feeding` does. One that stands still for `idle` seconds is ended, and `Hung` raised. With
    `spent`, which is told the core-seconds of the run, it is one of several: what it prints is only given to `feed`."""
    sys.stdout.flush()
    child = subprocess.Popen(argv, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    assert child.stdout is not None
    lines: queue.SimpleQueue[bytes] = queue.SimpleQueue()
    # What a run leaves behind may hold its stream open, so the reader is not waited for.
    threading.Thread(target=lambda out: [lines.put(line) for line in iter(out.readline, b"")] + [lines.put(b"")],
                     args=(child.stdout,), daemon=True).start()
    still = Still(time.monotonic(), idle)
    while True:
        try:
            line = lines.get(timeout=look)
        except queue.Empty:
            run = processes_of(child.pid)
            if not still.looked(time.monotonic(), sum(one.cpu for one in run.values())):
                continue
            for pid in run:
                with contextlib.suppress(ProcessLookupError):
                    os.kill(pid, signal.SIGKILL)
            child.wait()
            raise Hung(waiting(run)) from None
        if not line and spent is not None:
            _, status, used = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
            spent(used.ru_utime + used.ru_stime)
            return child.returncode
        if not line:
            return child.wait()
        if spent is None:
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
        still.heard(time.monotonic())
        feed(line.decode("utf-8", "replace"))


def hung_reds(legs: list[str], said: dict[str, str], shown: dict[str, str], ran: dict[str, float], waits: str) -> dict[str, str]:
    """The reds of a run ended for standing still: `said` is the last word of each leg, `shown` why each red leg is that
    the run had shown, and `ran` how long each leg that had not ended ran."""
    hung = [leg for leg, word in said.items() if word == leg_words.BEGAN]
    reds = {leg: f"hung, {ran.get(leg, 0):.0f} s after it began, in: {waits}" for leg in hung}
    reds.update({leg: shown.get(leg) or f"it failed, and its words were held behind {', '.join(hung) or 'the run'}"
                 for leg, word in said.items() if word == leg_words.FAILED})
    reds.update({leg: f"not judged: {', '.join(hung) or 'the run'} hung" for leg in legs if leg not in said})
    return reds or {LANE: f"hung with no leg running, in: {waits}"}


def run_legs(unit: str, legs: list[str], hosted: dict[str, runci_plan.Hosted], times: Times, kept: dict[str, list[str]]
             ) -> dict[str, str]:
    """The reds of `legs`, run by the lane's own ledger as one part of it, the lines of each red one in `kept`."""
    red, printed = leg_words.RedLegs(LANE), LegLines(kept)
    ledger: list[str] = []

    def feed(line: str) -> None:
        times.feed(line)
        red.feed(line)
        printed.feed(line)
        if leg_words.LEG_SAID.search(line):
            ledger.append(line.rstrip())

    with tempfile.TemporaryDirectory(prefix="wz-gate-turn-") as made:
        spent = Path(made, "spent")
        try:
            code = runci_plan.run_lane(LANE, hosted, unit.partition(":")[2], legs=legs, call=lambda _lane, argv, env: call_watching(
                argv, {**env, "WZ_RUNCI_LEGS_SPENT": str(spent)}, feed, IDLE_SECS, LOOK_SECS))
        except Hung as err:
            reds = hung_reds(legs, leg_words.legs_said("\n".join(ledger), LANE), red.reds, times.running(), str(err))
        else:
            reds = red.ended(code)
        if spent.is_file():
            times.spent(spent.read_text(encoding="utf-8"))
    return {leg: finding(leg, kept[leg], why) if leg in kept else why for leg, why in reds.items()}


def run_apart(leg: str, arm: arms.Arm, globs: tuple[str, ...], tree: arms.Checkout, env: dict[str, str], times: Times,
              kept: dict[str, list[str]]) -> dict[str, str]:
    """The red of `arm`, the leg `leg`, run in `tree` under the audit: what it said where it failed, and each tracked
    file it read that neither `globs` nor an import of its module names. What it printed is printed whole once it ended."""
    lines: list[str] = []
    times.feed(f"runci legs began: {LANE} {leg}")
    with tempfile.TemporaryDirectory(prefix="wz-gate-turn-") as made:
        out = Path(made, "reads")
        try:
            status = call_watching(*arms.audited(arm.module, arm.arm, sys.executable, env, str(out)), lines.append, IDLE_SECS, LOOK_SECS,
                                   lambda secs: times.cores.__setitem__(leg, secs))
        except Hung as err:
            kept[leg] = [line.rstrip() for line in lines]
            print(f"{''.join(lines)}gates: {leg} was ended", flush=True)
            return {leg: f"hung, {times.running().get(leg, 0):.0f} s after it began, in: {err}"}
        times.feed(f"runci legs passed: {LANE} {leg}")
        read = out.read_text(encoding="utf-8").splitlines() if out.is_file() else []
    reads, started = arms.tracked_reads(read, str(tree.root), set(tree.oids) - tree.gitlinks, tree.gitlinks)
    closure = tree.closure(arm.module)
    past = arms.undeclared(reads, closure, globs + arms.inherited_reads(closure, arms.READ_THROUGH))
    print(f"{''.join(lines)}gates: {leg} read {len(reads)} tracked file(s), {len(past)} past its row of APART{': ' if past else ''}{' '.join(past)}"
          f"{'; it started ' + ', '.join(sorted(started)) if started else ''}", flush=True)
    if status == 0 and not past:
        return {}
    kept[leg] = [line.rstrip() for line in lines] + past
    return {leg: finding(leg, kept[leg], f"exit {status}: {arms.reason(''.join(lines))}") if status
            else f"it reads what its row of APART does not name: {', '.join(past)}"}


def run_bundle(bundle: Bundle, before: Callable[[tuple[str, ...]], dict[str, str]], one: Callable[[str], dict[str, str]]) -> dict[str, str]:
    """The reds of `bundle`: of the legs `before` runs first, and of its own, `AT_ONCE` of them at a time by `one`. Where one of the
    first is red its own are not run, and are red by it."""
    reds = before(bundle.first) if bundle.first else {}
    if reds:
        return {**reds, **{leg: f"not judged: it needs {', '.join(reds)}" for leg in bundle.legs}}
    with concurrent.futures.ThreadPoolExecutor(AT_ONCE) as pool:
        return {leg: why for found in pool.map(one, bundle.legs) for leg, why in found.items()}


def run(unit: str, body: str, judge: Callable[[str, list[str], Times, dict[str, list[str]]], dict[str, str]], root: Path = Path(".")) -> int:
    """Judge `unit` by `judge`, and say what is red: a line a leg, then the line bx keeps, and all the red legs printed in the
    file `KEPT` under `root`. 1 where a leg is red, 2 where the unit could not be judged."""
    times, kept = Times(), {}
    try:
        units = units_of(body)
        if unit not in units:
            raise ValueError(f"no unit {unit} ({', '.join(units)})")
        reds = judge(unit, units[unit], times, kept)
        place = root / KEPT.format(unit.partition(":")[2])
        place.parent.mkdir(parents=True, exist_ok=True)
        place.write_text("".join(f"==== {leg}: {why}\n" + "".join(f"{line}\n" for line in kept.get(leg, ())) for leg, why in reds.items())
                         + "".join(["==== the core-seconds of each leg\n"] * bool(times.cores) + [f"{secs:.1f} {leg}\n" for leg, secs in times.dearest()]),
                         encoding="utf-8")
    except (OSError, ValueError) as err:
        print(f"gates: {unit} was not judged: {err}", flush=True)
        return 2
    print(f"gates: the longest: {', '.join(f'{leg} {secs:.1f} s' for leg, secs in times.longest()[:LONGEST])}")
    print(f"gates: {times.used()}")
    for leg, why in reds.items():
        print(f"gates: red: {leg}: {why}")
    print(last_line(reds, len(units[unit]), times.said(), KEPT.format(unit.partition(":")[2])), flush=True)
    return 1 if reds else 0


def selftest() -> int:
    cases = 0

    def expect(what: str, holds: object, seen: object = "") -> None:
        nonlocal cases
        cases += 1
        if not holds:
            raise AssertionError(f"{what}: {seen}")

    def refused(call: Callable[[], object]) -> str:
        try:
            call()
        except ValueError as err:
            return str(err)
        return ""

    slow = "".join(f"    _runci_leg {leg}.selftest -- python3 {leg}.py --selftest\n"
                   f"    _runci_leg {leg} --after {leg}.selftest -- python3 {leg}.py --check\n" for leg in SLOW)
    wide = "".join(f"    _runci_leg part{n} -- true\n" for n in range(24))
    body = (slow + wide
            + "    _runci_leg a.selftest -- bash scripts/wz-verify.sh a --selftest\n"
            + "    _runci_leg a --after a.selftest -- bash scripts/wz-verify.sh a --check >/dev/null\n"
            + "    _runci_leg b --after a.selftest -- \\\n        bash scripts/wz-verify.sh b_gate\n"
            + "    _runci_leg c -- bash scripts/wz-verify.sh c --no-new\n"
            + "    _runci_leg built -- bash scripts/wz-verify.sh --build\n")
    own = [leg for bundle in APART.values() for leg in bundle.legs]
    first = [leg for bundle in APART.values() for leg in bundle.first]
    body += "".join(f"    _runci_leg {leg} -- true\n" for leg in first)
    body += "".join(f"    _runci_leg {leg} -- python3 scripts/lib/{leg.partition('.')[0]}.py {'--selftest' if '.' in leg else '--check --all'}\n" for leg in own)
    units = units_of(body)
    # Red if a gate `ask` answers is run by itself too, or one it asks in another form is taken for it.
    expect("a gate in the form the lane runs it by is asked", units[ASKED] == ["a", "b"], units)
    expect("the slow legs are a unit, without their selftests", units[SLOW_ONES] == list(SLOW), units)
    # Red if a leg moved by other files runs beside those with a stamp, whose answers would be asked again with it, or one runs
    # without the leg that provisions it.
    expect("each row of the table is a unit, what it needs first", [units[unit] for unit in APART] == [[*b.first, *b.legs] for b in APART.values()], units)
    rest = {leg: unit for unit, legs in units.items() for leg in legs if unit not in (ASKED, SLOW_ONES, *APART)}
    expect("every other leg is in one of the rest", {"a.selftest", "c", "built", f"{SLOW[0]}.selftest", "part0"} <= rest.keys()
           and len(set(rest.values())) == SHARDS, rest)
    # Red if adding a leg moves others, by which a red would seem to have come in where its unit changed.
    grown = units_of(body + "    _runci_leg zz -- true\n")
    expect("a leg stays in its unit when another is added", all(leg in grown[unit] for leg, unit in rest.items()), grown)
    expect("a slow leg the lane has not is refused", SLOW[0] in refused(lambda: units_of(body.replace(f"_runci_leg {SLOW[0]} ", "_runci_leg other "))))
    expect("a unit left with no leg is refused", "holds no leg" in refused(lambda: units_of(slow, {})))

    def beside(*legs: str, first: tuple[str, ...] = ()) -> str:
        return refused(lambda: units_of(body, {**APART, "gates:other": Bundle(legs, (), first)}))

    expect("and one of the other table", "no leg of" in beside("gone.selftest"))
    expect("and one it needs first", "gone: named in APART and no leg" in beside("a.selftest", first=("gone",)))
    expect("a leg with a stamp that is no module's arm is refused", "no arm of a module" in beside("part0"))
    expect("and a leg in two of its rows", "no partition" in beside(own[0]), beside(own[0]))
    # Red if one of two legs that ask one gate alike is in no unit, or is told green by the other's answer.
    twice = units_of(body + "    _runci_leg a.again -- bash scripts/wz-verify.sh a\n")
    expect("a gate is asked for one leg", twice[ASKED] == ["a", "b"] and sum("a.again" in legs for legs in twice.values()) == 1, twice)

    whole = {"name": "C0:gates", "argv": ["x"], "exclusive": ["one"], "tools": ["t"]}
    asked, other = lines_of(whole, [ASKED, "gates:0"])
    expect("a line asks what the lane's does", asked["tools"] == other["tools"] == ["t"] and other["exclusive"] == ["one"], (asked, other))
    expect("and names its own unit and room", (other["name"], other["argv"][-1], other["parallelism"], other["mem_gb"])
           == ("gates:0", "gates:0", *ROOM_OF_LEGS), other)
    expect("the unit that asks waits for no lane", "exclusive" not in asked, asked)
    one, other = lines_of(whole, list(APART)[:2], {next(iter(APART)): "s"})
    expect("one of the table is stamped and waits for none either", (one["stamp"], one["parallelism"], "exclusive" in one, "stamp" in other)
           == ("s", ROOM_OF_LEGS[0], False, False), (one, other))
    # Red if one that moved, or has no stamp, is taken for answered, or one answered at its stamp is asked again.
    left = unanswered([{"name": "a", "stamp": "1"}, {"name": "b", "stamp": "2"}, {"name": "c"}], {"a": "1", "b": "1", "c": ""}.__getitem__)
    expect("a unit answered at its stamp is asked for no more", [line["name"] for line in left] == ["b", "c"], left)
    files = {"scripts/lib/x.py": "import y\n", "scripts/lib/y.py": "", "scripts/lib/changed_gate_selftests.py": "", "t/a": "", "u": ""}

    def stamped(**ids: str) -> dict[str, str]:
        tree = arms.Checkout(Path("/w"), [f"100644 {ids.get(Path(rel).stem, '1')} 0\t{rel}" for rel in files], [], files.get)
        ran = {"x.selftest": ["python3", "scripts/lib/x.py", "--selftest"], "x": ["bash", "scripts/x.sh", "--check"],
               "y": ["python3", "scripts/lib/y.py", "--check"]}
        return stamps_of(tree, ran, "d", {"gates:x": Bundle(("x.selftest",), ("t/*",)), "gates:both": Bundle(("y", "x.selftest"), ("t/*",)),
                                          "gates:sh": Bundle(("x.selftest", "x"), ("t/*",)), "gates:gone": Bundle(("gone.selftest",), ())})

    first = stamped()
    # Red if a unit is stamped by some of its legs alone: one that has no stamp would be answered with the rest.
    expect("a stamp is of what all the legs of a unit read, and of nothing else", list(first) == ["gates:x", "gates:both"] and first == stamped(u="2")
           and all(len({stamped(**{name: "2"})[unit] for name in "xya"} | {first[unit]}) == 4 for unit in first), first)
    expect("a glob of the table that names no file is said", idle_rows(files, {"gates:x": Bundle((), ("t/*", "t/b"))}) == ["gates:x t/b"])

    ran_one: list[str] = []

    def one_of(leg: str) -> dict[str, str]:
        ran_one.append(leg)
        return {} if leg == "b" else {leg: f"{leg} is red"}

    three = Bundle(("a", "b", "c"), (), ("tool",))
    expect("the reds of a unit's legs stand in its order", run_bundle(three, lambda _: {}, one_of) == {"a": "a is red", "c": "c is red"}, ran_one)
    # Red if legs whose tool was not made are judged, whose reds would be told as their own.
    unmade = run_bundle(three, lambda legs: {leg: "exited 1" for leg in legs}, one_of)
    expect("legs whose provision is red are not run", len(ran_one) == 3 and unmade
           == {"tool": "exited 1", **{leg: "not judged: it needs tool" for leg in three.legs}}, (ran_one, unmade))

    reds = {"one_gate": "FAIL -- scripts/a.py:3 is wrong | twice", "two_gate": "exit 2, and it printed nothing"}
    line = last_line(reds, 125)
    expect("the line names each red and says why", line == "gates: 2 of 125 red: one_gate, two_gate | FAIL -- scripts/a.py:3 is wrong "
           "/ twice | exit 2, and it printed nothing", line)
    back = {"one_gate": "FAIL -- scripts/a.py:3 is wrong / twice", "two_gate": reds["two_gate"]}
    expect("and reads back", read_last(line) == back, read_last(line))
    expect("as one that says each leg before its why does", read_last("gates: 2 of 125 red: one_gate, two_gate | one_gate: FAIL -- scripts/a.py:3 is wrong "
           "/ twice | two_gate: exit 2, and it printed nothing") == back)
    # Red if the first red's words take the room of the others', or a place is cut within its name.
    found = {f"gate_{n}": f"crates/a-long-crate-name/src/deep/file_{n}.rs:{n}1: words that say more of it than there is any room for here" for n in range(4)}
    line = last_line(found, 9, " in 72 s (0 to begin, gate_9 8)", KEPT.format("asked"))
    expect("each red's place is said where their words have no room", len(line) <= SAID_CHARS and line.startswith("gates: 4 of 9 red in 72 s: gate_0, gate_1,")
           and all(f"file_{n}.rs:{n}1" in why for n, why in enumerate((read_last(line) or {}).values())) and line.endswith(" | all in target/gates/asked.txt"), line)
    crowd = {f"a_gate_of_a_long_name_{n}": f"crates/x/src/file_{n}.rs:{n}1: words" for n in range(6)}
    line = last_line(crowd, 131, " in 72 s", KEPT.format("asked"))
    back = read_last(line) or {}
    expect("those that have no room are left to the file, and no name is", len(line) <= SAID_CHARS and list(back) == list(crowd) and "" in back.values()
           and line.endswith(" | all in target/gates/asked.txt"), line)
    named = f"{'deep_name'}.rs:7"
    expect("a short word is told whole beside a long one", brief("no row", 20) == "no row" and brief(f"x/y/{named}: a b", 14) == named
           and brief("a heading of words x/y.rs:7: far", 16) == "x/y.rs:7 far" and brief("no record (x/land.sh), so", 12) == "no record" and brief("one two three", 8) == "one two" and brief("abcdef", 3) == "abc")
    # Red if a long reason takes the place of a name, or a name that found none is not counted.
    long = {f"gate_number_{n}": "x" * 400 for n in range(5)}
    line = last_line(long, 9)
    expect("the names stand before a reason that is cut", len(line) <= SAID_CHARS and list(read_last(line) or {}) == list(long)
           and (read_last(line) or {})["gate_number_0"].startswith("xxx"), line)
    # Red if a gate is lost where the names of the reds are longer than the line, or is told as another.
    many = {f"gate_number_{n:03}_of_a_long_name": "why" for n in range(20)}
    line = last_line(many, 70)
    back = read_last(line, [*many, "another"]) or {}
    expect("a name with no room is told by its code", len(line) <= SAID_CHARS and list(back) == list(many) and "gate_number_000_of" in line, line)
    expect("a code no leg of the unit has stands as itself", len(set(read_last(line) or {}) - set(many)) == 20 - line.count("gate_number"), line)
    expect("the line of a turn cut within its names is none", read_last(line[:-2]) is None, line)
    with mock.patch(f"{__name__}.code_of", lambda leg: "same"):
        expect("two legs of one code are both told", list(read_last("gates: 1 of 9 red: +1: same", ["a", "b"]) or {}) == ["a or b"])
    most = {f"gate_number_{n:03}": "why" for n in range(90)}
    line = last_line(most, 90)
    back = read_last(line, most) or {}
    expect("codes past the line are counted", len(line) <= SAID_CHARS and line.endswith(f" +{90 - len(back) + 1} more") and len(back) > 35
           and list(back)[:-1] == list(most)[:len(back) - 1], line)
    # A line an earlier turn left, which counted the names it had no room for.
    expect("a count alone reads", read_last("gates: 3 of 9 red: a, +2 more") == {"a": "", "+2 more": ""})
    # Red if another unit's words, or a line bx cut within its names, is read as gates.
    expect("another line is none", [read_last(said) for said in ("", "runci_plan: C0 is red: x", line[:120])] == [None] * 3)
    expect("nothing red says so", last_line({}, 4) == "gates: none of 4 red" and read_last("gates: none of 4 red") is None)

    now = [100.0]
    times = Times(lambda: now[0])
    expect("a unit no leg of which began says how long it ran", times.said() == " in 0 s")
    for at, said in ((180.0, f"runci legs began: {LANE} a"), (185.0, f"runci legs began: {LANE} b"), (190.0, f"runci legs passed: {LANE} a"),
                     (290.0, f"runci legs failed: {LANE} b"), (330.0, f"runci legs failed: {LANE} b"), (331.0, "another line")):
        now[0] = at
        times.feed(said)
    # Red if the wait before the legs is told as theirs, or a red leg's time as up to the close that names it again.
    expect("the unit says what it ran, what went before its legs and the longest", times.legs == {"a": 10.0, "b": 105.0}
           and times.said() == " in 231 s (80 to begin, b 105)", (times.legs, times.said()))
    line = last_line({"b": "why"}, 9, times.said())
    expect("and its line reads back", line == "gates: 1 of 9 red in 231 s (80 to begin, b 105): b | why" and read_last(line) == {"b": "why"}, line)
    line = last_line(many, 70, times.said())
    expect("the line keeps every name beside it", len(line) <= SAID_CHARS and list(read_last(line, many) or {}) == list(many), line)
    expect("a unit with none red says it too", last_line({}, 4, times.said()) == "gates: none of 4 red in 231 s (80 to begin, b 105)")

    # Red if what provisioning used is told as the legs', or a leg's minutes or a locale's comma are lost.
    now, took = [0.0], [3.0]
    times = Times(lambda: now[0], lambda: took[0])
    took[0] = 34.0
    times.feed(f"runci legs began: {LANE} a")
    took[0] = 200.0
    times.spent(f"{LANE} a 0m1.500s 0m0.250s\n{LANE} b.selftest 2m3,000s 0m7.000s\nno line of the ledger\n")
    expect("a unit says the core-seconds it used, those before its legs and those of each leg", times.cores == {"a": 1.75, "b.selftest": 130.0}
           and times.used() == "197 core-seconds: 31 before the legs, b.selftest 130.0, a 1.8", (times.cores, times.used()))

    printed = json.dumps({"gates": [{"gate": "a", "why": "a", "code": 0, "secs": 7.0, "said": "a: OK\n"},
                                    {"gate": "b_gate", "why": "b", "code": 1, "secs": 1.0, "said": "b: read\nb: FAIL -- no row\nlast\n"},
                                    {"gate": "d", "why": "d", "code": 101, "secs": 1.0, "said": ""}], "left": []})
    with contextlib.redirect_stdout(io.StringIO()) as out:
        times = Times()
        kept: dict[str, list[str]] = {}
        told = answers(printed, {"a": "a", "b_gate": "b", "d": "d.leg", "e": "e"}, times, kept)
    expect("and its own words are printed", "  b: read\n" in out.getvalue() and "a: OK" not in out.getvalue(), out.getvalue())
    expect("each red gate is told by its leg, one with no answer among them",
           told == {"b": "b: FAIL -- no row", "d.leg": "exit 101, and it printed nothing", "e": "wz-verify ask gave no answer of it"}, told)
    expect("the seconds of a gate are its answer's, green or red", times.legs == {"a": 7.0, "b": 1.0, "d.leg": 1.0}, times.legs)
    expect("no answer is no pass", "printed no answer" in refused(lambda: answers("", {"a": "a"}, Times(), {})))
    expect("what the red ones printed is kept whole", kept == {"b": ["b: read", "b: FAIL -- no row", "last"], "d.leg": []}, kept)

    # Red if a heading, or the mark an arm of a selftest printed of a tree it made, is told for what the leg found.
    for leg, printed_by, want in (
            ("limit_read_gate", ["limit-read: read 3", "limit-read FAIL:", "  crates/a/src/b.rs:12: a limit no reader names"], "crates/a/src/b.rs:12: a limit no reader names"),
            ("x_gate", ["scripts/z.py:1 read", "x: FAIL -- 1 finding(s)", "  - `scripts/lib/y.py` has no row"], "`scripts/lib/y.py` has no row"),
            ("x_gate", ["x: FAIL", "  - one row too many", "  - two"], "x: FAIL - one row too many"),
            ("x_gate", ["x: FAIL -- no place", "read more"], "x: FAIL -- no place"),
            # Red if a file the remedy or the rule names is told for the place.
            ("x_gate", ["  x-lint: crates/a/src/b.rs:7: join(p)", "x-lint: FAIL -- 1 path(s); see scripts/lib/x.sh"], "x-lint: crates/a/src/b.rs:7: join(p)"),
            ("x_gate", ["x: FAIL -- no record of a layer: the next landing (scripts/land.sh), so repay it"],
             "x: FAIL -- no record of a layer: the next landing (scripts/land.sh), so repay it"),
            ("x_gate", ["nothing marked", "scripts/z.py:1"], "told"),
            ("x.selftest", ["merge gate FAIL: 1 of 1 merge(s)", "  ok: x selftest FAIL is read", "  x selftest FAIL: an arm got 3", "x selftest: 1 FAILED"], "x selftest FAIL: an arm got 3"),
            ("x.selftest", ["y selftest: ok (0 failing)", "z selftest: 33 passed, 0 failed", "x selftest: 9 passed, 10 failed"], "x selftest: 9 passed, 10 failed"),
            ("x.selftest", ["merge gate FAIL: a tree of its own"], "told")):
        expect(f"what {leg} found is said first: {want}", finding(leg, printed_by, "told") == want, finding(leg, printed_by, "told"))
    kept = {}
    lines_of_legs = LegLines(kept)
    for said in ("before", f"runci legs began: {LANE} a", "a: FAIL", f"  {LANE} FAIL: leg a exited 1", f"runci legs failed: {LANE} a",
                 "of c", f"runci legs passed: {LANE} c", "FAIL: b's row", "more", f"  {LANE} FAIL: leg b.selftest exited 2", f"runci legs failed: {LANE} a"):
        lines_of_legs.feed(said)
    expect("the lines of a leg that failed are its own", kept == {"a": ["a: FAIL"], "b.selftest": ["FAIL: b's row", "more"]}, kept)

    # Red if what a green leg wrote is told for the red one shown after it, one that wrote nothing among them.
    kept = {}
    lines_of_legs, wide = LegLines(kept), leg_words.RedLegs(LANE)
    for said in (f"runci legs passed: {LANE} a.selftest", f"runci legs failed: {LANE} b.selftest", f"runci legs failed: {LANE} c", f"  {LANE} leg a.selftest wrote:",
                 "FAIL: a tree a.selftest made", f"  {LANE} leg b.selftest wrote:", "b selftest FAIL: two", f"  {LANE} FAIL: leg b.selftest exited 1",
                 f"  {LANE} leg d wrote:", f"no newline  {LANE} leg c wrote:", f"  {LANE} FAIL: leg c exited 1"):
        lines_of_legs.feed(said)
        wide.feed(said)
    expect("a leg shown at a width has its own words alone", kept == {"b.selftest": ["b selftest FAIL: two"], "c": []}, kept)
    expect("and its own reason", wide.ended(1) == {"b.selftest": "b selftest FAIL: two", "c": "exited 1, and printed nothing"}, wide.reds)

    red = leg_words.RedLegs(LANE)
    for said in ("first", "error: no such file", f"  {LANE} FAIL: leg a exited 1", f"runci legs failed: {LANE} a", "FAIL: b's row",
                 f"  {LANE} FAIL: leg b.selftest exited 2", f"runci legs passed: {LANE} c", f"  {LANE} FAIL: leg d exited 1",
                 f"[t] ERROR Layer {LANE} FAIL (rc=1, 3s)"):
        red.feed(said)
    expect("every leg a run failed is told, each with its own words",
           red.ended(1) == {"a": "error: no such file", "b.selftest": "FAIL: b's row", "d": "exited 1, and printed nothing"}, red.reds)
    bare = leg_words.RedLegs(LANE)
    bare.feed("provisioning failed")
    expect("a run that failed no leg is red for what it said", bare.ended(3) == {LANE: "provisioning failed"}, bare.reds)
    expect("and one that passed is not", leg_words.RedLegs(LANE).ended(0) == {})

    # Red if a run that works in silence is taken for one that hangs, or one whose loop wakes to look is taken for work.
    still = Still(0.0, 300.0)
    seen = [still.looked(at, cpu) for at, cpu in ((100.0, 1.0), (299.0, 5.0), (301.0, 6.5), (600.0, 9.0), (602.0, 10.0))]
    expect("a run stands still once it neither printed nor worked for so long", seen == [False, False, False, False, True], seen)
    still.heard(700.0)
    seen = [still.looked(at, cpu) for at, cpu in ((710.0, 20.0), (999.0, 21.0), (1000.0, 21.0))]
    expect("what it prints is a sign of life, and its work is counted from there", seen == [False, False, True], seen)
    still.heard(2000.0)
    seen = [still.looked(at, cpu) for at, cpu in ((2010.0, 50.0), (2299.0, 40.0), (2301.0, 40.0))]
    expect("so is a process that ended", seen == [False, False, False], seen)

    with tempfile.TemporaryDirectory() as made:
        for pid, name, parent, ticks, command in ((7, "run-ci.sh", 1, 3, "bash\0scripts/run-ci.sh\0"), (8, "a (b) c", 7, 5, "python3\0/x/y/leg_output.py\0--leg\0cut\0"),
                                                  (9, "tail", 8, 0, "sleep\0" "60\0"), (10, "gone", 7, 0, ""), (11, "other", 1, 900, "other\0")):
            (at := Path(made, str(pid))).mkdir()
            (at / "stat").write_text(f"{pid} ({name}) S {parent} 0 0 0 0 0 0 0 0 0 {ticks} 0 0 0 20 0\n", encoding="utf-8")
            (at / "cmdline").write_bytes(command.encode())
        Path(made, "self").mkdir()
        tree = processes_of(7, Path(made))
    expect("a run's processes are those it started", sorted(tree) == [7, 8, 9, 10] and tree[8].cpu == 5 / os.sysconf("SC_CLK_TCK"), tree)
    expect("it waits in those that started none", waiting(tree) == "sleep 60; gone", waiting(tree))
    log, reader = Process(0, 0.0, "tee run-ci-1.log"), Process(0, 0.0, "python3 -I leg_output.py --follow --lane C0")
    expect("what waits for the run is not what it waits in", waiting({1: log, 2: reader, 3: Process(0, 0.0, "sleep 9")}) == "sleep 9")
    expect("but where nothing else runs", waiting({1: log, 2: reader}) == f"{log.words}; {reader.words}")
    expect("the commands past the room are counted", waiting({n: Process(0, 0.0, f"c{n}") for n in range(1, 6)}) == "c1; c2; c3; 2 more")

    heard: list[str] = []
    with contextlib.redirect_stdout(io.TextIOWrapper(io.BytesIO())):
        ended = call_watching(["bash", "-c", "echo one; echo two >&2; exit 3"], dict(os.environ), heard.append, 60.0, 0.05)
        try:
            call_watching(["bash", "-c", "echo three; sleep 61 & wait"], dict(os.environ), heard.append, 0.5, 0.05)
            waits = "it was not ended"
        except Hung as err:
            waits = str(err)
    expect("a run is read to its end and its exit handed back", (ended, heard) == (3, ["one\n", "two\n", "three\n"]), (ended, heard))
    expect("one that stands still is ended and says in what", waits == "sleep 61", waits)

    said = {"a": "passed", "b": "failed", "c": "began", "d": "failed"}
    told = hung_reds(["a", "b", "c", "d", "e"], said, {"b": "b: FAIL"}, {"c": 320.4}, "sleep 61")
    expect("a hung run says which leg, and keeps what the others said",
           list(told.items()) == [("c", "hung, 320 s after it began, in: sleep 61"), ("b", "b: FAIL"),
                                  ("d", "it failed, and its words were held behind c"), ("e", "not judged: c hung")], told)
    # Red if a run ended between two legs passes for having no red leg.
    expect("one with no leg running is red too", hung_reds(["a"], {"a": "passed"}, {}, {}, "x") == {LANE: "hung with no leg running, in: x"})
    now[0] = 400.0
    times = Times(lambda: now[0])
    times.feed(f"runci legs began: {LANE} a")
    now[0] = 420.0
    expect("a leg that has not ended says how long it ran", times.running() == {"a": 20.0}, times.running())

    # Red if a leg that passes and reads past its row is told green, or one that fails is told by what it read.
    with tempfile.TemporaryDirectory() as made:
        root = Path(made).resolve()
        for rel, text in (("scripts/lib/x.py", "import pathlib, sys\nprint('x selftest FAIL: no row' if (read := pathlib.Path('t/a').read_text()) == 'bad' else 'ok')\nsys.exit(read == 'bad')\n"),
                          ("t/a", "good")):
            (root / rel).parent.mkdir(parents=True, exist_ok=True)
            (root / rel).write_text(text, encoding="utf-8")
        tree = arms.Checkout(root, [f"100644 1 0\t{rel}" for rel in ("scripts/lib/x.py", "t/a")], [], lambda rel: (root / rel).read_text(encoding="utf-8"))
        arm = arms.Arm("scripts/lib/x.py", arms.SELFTEST, "")

        spent = Times()

        def ran_apart(globs: tuple[str, ...]) -> dict[str, str]:
            with contextlib.redirect_stdout(io.TextIOWrapper(io.BytesIO())), contextlib.chdir(root):
                return run_apart("x.selftest", arm, globs, tree, {}, spent, {})

        told = [ran_apart(("t/*",)), ran_apart(())]
        (root / "t/a").write_text("bad", encoding="utf-8")
        told.append(ran_apart(()))
    expect("a leg apart is green, red for what its row leaves out, or red for what it says",
           spent.cores["x.selftest"] > 0 and told == [{}, {"x.selftest": "it reads what its row of APART does not name: t/a"}, {"x.selftest": "x selftest FAIL: no row"}], told)

    def fails(_unit: str, _legs: list[str], _times: Times, _kept: dict[str, list[str]]) -> dict[str, str]:
        raise ValueError("no machine")

    # Red if a unit that judged nothing passes.
    def finds(_unit: str, _legs: list[str], took: Times, kept: dict[str, list[str]]) -> dict[str, str]:
        took.cores.update(b=1.0, a=20.0)
        kept["a"] = ["a: FAIL", "  - x/y.rs:7: wrong"]
        return {"a": "x/y.rs:7: wrong"}

    with contextlib.redirect_stdout(io.StringIO()) as out, tempfile.TemporaryDirectory() as made:
        ended = [run(ASKED, body, finds, Path(made))]
        left = Path(made, KEPT.format("asked")).read_text(encoding="utf-8")
        ended += [run(ASKED, body, judge, Path(made)) for judge in (lambda *_: {}, fails)] + [run("gates:none", body, fails, Path(made))]
    expect("how a unit ends", ended == [1, 0, 2, 2], ended)
    expect("it leaves all a red leg said", left == "==== a: x/y.rs:7: wrong\na: FAIL\n  - x/y.rs:7: wrong\n==== the core-seconds of each leg\n20.0 a\n1.0 b\n" and "red: a: x/y.rs:7: wrong" in out.getvalue(), left)
    root = Path(__file__).resolve().parents[2]
    here = units_of(lane_body(root))
    # Red if the lane's own legs do not divide, which every turn would find first.
    expect("this tree's lane divides", len(here) == SHARDS + 2 + len(APART) and len(here[ASKED]) > 100, {unit: len(legs) for unit, legs in here.items()})
    print(f"gate_turn selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    what = parser.add_mutually_exclusive_group(required=True)
    what.add_argument("--run", metavar="UNIT")
    what.add_argument("--check", action="store_true")
    what.add_argument("--selftest", action="store_true")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    body = lane_body(Path("."))
    if args.check:
        try:
            units = units_of(body)
            began = time.monotonic()
            stamps = stamps_of(arms.checkout_at(Path(".").resolve()), commands(body), "")
            took = time.monotonic() - began
            lines = plan_lines()
            idle = idle_rows(arms.checkout_at(Path(".").resolve()).oids)
            if idle:
                raise ValueError(f"APART names what no tracked file is: {', '.join(idle)}")
        except (OSError, ValueError) as err:
            print(f"gate_turn: FAIL -- {err}")
            return 1
        held = [f"{line['name']} {len(units[line['name']])}" for line in lines]
        print(f"gate_turn: OK -- the legs of {LANE} by unit: {', '.join(held)}; {len(stamps)} stamp(s) in {took:.1f} s")
        return 0
    hosted = runci_plan.hosted_runs(runci_plan.read_workflows())

    def judge(unit: str, legs: list[str], times: Times, kept: dict[str, list[str]]) -> dict[str, str]:
        if unit == ASKED:
            return run_asked(legs, commands(body), hosted, times, kept)
        if unit in APART:
            bundle, ran, tree = APART[unit], commands(body), arms.checkout_at(Path(".").resolve())
            armed = {leg: arm for leg in bundle.legs if (arm := arm_of(ran[leg])) is not None}
            # What the hosted job's environment requires, its provisioning made: the legs before these run it.
            env = hosted[LANE].env if bundle.first else {}
            return run_bundle(bundle, lambda first: run_legs(unit, list(first), hosted, times, kept),
                              lambda leg: run_apart(leg, armed[leg], bundle.reads, tree, env, times, kept))
        return run_legs(unit, legs, hosted, times, kept)

    return run(args.run, body, judge)


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
