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
- `gates:0` and on, `SHARDS` of them: the rest, a part of the lane (`runci_plan.leg_parts`) whole in one of them, which one
  being told by its name alone, so that a leg stays where it is when another is added.

A gate is graded here whatever its own selftest says, which the lane does not do: the two may be in different units. Both
are named where both are red.

## What a unit says

bx keeps the last line a unit printed, cut to 240 characters, so that line tells every red leg first and then why, as far
as it goes (`last_line`), and the lines before it say why of each. Where the names alone are longer, those it has no room
for are told by the code of each (`code_of`), four letters and figures. It says too how long the unit ran, how much of that went
before its first leg and which leg took longest (`Times`): bx keeps when a unit was answered and not when it began, so
without it the wait for a machine and the run read as one. `postsubmit_forms.py --show` reads it back
(`read_last`) and puts each gate in its table by its own name."""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import io
import itertools
import json
import os
import re
import subprocess
import sys
import time
import zlib
from pathlib import Path
from typing import Callable, Iterable
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import lane_decl  # noqa: E402
import leg_words  # noqa: E402
import runci_plan  # noqa: E402
import tool_memory  # noqa: E402

LANE = "C0"
#: How the units are named, and how many hold the legs that are neither asked at once nor slow.
UNIT, ASKED, SLOW_ONES, SHARDS = "gates", "gates:asked", "gates:slow", 3
#: The legs that took a hosted runner of four cores minutes each on 2026-12-24 and 12-25, by the time between their part's
#: line and the next leg's: 186 to 275 s, 63 to 154 s, 154 to 357 s, and over 505 s.
SLOW = ("lane_verdicts", "tool_memory_gate", "verdict_ledger", "apt_package_census")
#: The cores and GB a unit is given: `ask` holds near 4 GB and took 26 to 38 s with 17 cores; a unit of legs runs as many at
#: once as it has cores.
ROOM = {ASKED: (12, 6)}
ROOM_OF_LEGS = (8, 10)
#: The characters bx keeps of the line a run tells its reason in.
SAID_CHARS = 240
CODE_LENGTH = 4
#: How much of what a red gate said is printed: its end, which holds its verdict.
GATE_LINES = 200
#: How many of a unit's longest legs are printed.
LONGEST = 10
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


def units_of(body: str) -> dict[str, list[str]]:
    """Each unit and its legs. ValueError unless every leg the lane declares is in one unit and no more, for a leg of
    `SLOW` the lane has not, and for a unit left with none."""
    ran = commands(body)
    parts = runci_plan.leg_parts(body)
    lost = [leg for leg in SLOW if leg not in ran]
    if lost:
        raise ValueError(f"{', '.join(lost)}: named in SLOW and no leg of {LANE}")
    asked: dict[str, str] = {}
    for leg, command in ran.items():
        if asked_gate(command):
            asked.setdefault(asked_gate(command), leg)
    units: dict[str, list[str]] = {ASKED: list(asked.values()), SLOW_ONES: list(SLOW)}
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
    return lines_of(whole, units_of(lane_body(Path("."))))


def lines_of(whole: dict, units: Iterable[str]) -> list[dict]:
    """The plan line of each of `units`, `whole` being the lane's. The unit that asks writes nothing in the tree, so it
    does not take turns with a lane of its machine."""
    out = []
    for name in units:
        cores, mem_gb = ROOM.get(name, ROOM_OF_LEGS)
        line = {**whole, "name": name, "argv": ["python3", "scripts/lib/gate_turn.py", "--run", name], "parallelism": cores, "mem_gb": mem_gb}
        if name == ASKED:
            line = {key: value for key, value in line.items() if key != "exclusive"}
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


class Times:
    """How long a unit runs from its making, by `clock`: when its first leg began, and the seconds of each leg that ended."""

    def __init__(self, clock: Callable[[], float] = time.monotonic) -> None:
        self._clock, self._from = clock, clock()
        self._open: dict[str, float] = {}
        self.first: float | None = None
        self.legs: dict[str, float] = {}

    def begin(self) -> float:
        """The seconds so far, at which a leg begins."""
        now = self._clock() - self._from
        if self.first is None:
            self.first = now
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

    def longest(self) -> list[tuple[str, float]]:
        return sorted(self.legs.items(), key=lambda leg: (-leg[1], leg[0]))

    def said(self) -> str:
        """` in <n> s (<n> to begin, <longest leg> <n>)`, short of what is not known."""
        known = [] if self.first is None else [f"{self.first:.0f} to begin"]
        known += [f"{leg} {secs:.0f}" for leg, secs in self.longest()[:1]]
        return f" in {self._clock() - self._from:.0f} s" + (f" ({', '.join(known)})" if known else "")


def last_line(reds: dict[str, str], total: int, took: str = "") -> str:
    """The line bx keeps: how many of the unit's legs are red, and what it `took` (`Times.said`); their names, the last of them by their codes where the names
    have no room, and by their number where the codes have none; then why of each, as far as `SAID_CHARS` go."""
    if not reds:
        return f"gates: none of {total} red{took}"
    head, names = f"gates: {len(reds)} of {total} red{took}: ", list(reds)

    def told(named: int, coded: int) -> str:
        left = len(names) - named
        more = f" +{left - coded} more" if left > coded else ""
        codes = f"+{left}: {' '.join(map(code_of, names[named:named + coded]))}{more}"
        return head + ", ".join(names[:named] + ([codes] if left else []))

    whole = ((named, len(names) - named) for named in range(len(names), -1, -1))
    part = ((0, coded) for coded in range(len(names) - 1, 0, -1))
    line = next(line for line in (told(*how) for how in itertools.chain(whole, part)) if len(line) <= SAID_CHARS)
    if len(names) > 1 and names[-1] not in line:
        return line
    for leg, why in reds.items():
        said = f"{line} | {leg}: {' '.join(why.replace(' | ', ' / ').split())}"
        if len(said) > SAID_CHARS:
            return said[:SAID_CHARS] if len(line) + len(leg) + 24 < SAID_CHARS else line
        line = said
    return line


def read_last(said: str, legs: Iterable[str] = ()) -> dict[str, str] | None:
    """The red legs a line of `last_line` tells, each with why ("" where the line does not reach it): one it names, one of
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
    for why in whys:
        leg, _, text = why.partition(": ")
        if leg in reds:
            reds[leg] = text
    counted = sum(int(more.group(1)) if (more := _MORE.match(name)) else 1 for name in reds)
    return reds if counted == int(match.group(1)) else None


def answers(printed: str, legs: dict[str, str], times: Times) -> dict[str, str]:
    """The reds of what `wz-verify ask` `printed`, by leg, `legs` being the leg of each gate asked, whose seconds go to
    `times`; a gate it gave no answer of is red. Says each red gate's own words. ValueError where it printed no answer at all."""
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
            reds[leg] = reader.said() or f"exit {row['code']}, and it printed nothing"
            print(f"---- {leg}: exit {row['code']} in {row['secs']:.1f} s, asked for `{gate}`")
            for line in said[-GATE_LINES:]:
                print(f"  {line}")
    return reds


def run_asked(legs: list[str], ran: dict[str, list[str]], hosted: dict[str, runci_plan.Hosted], times: Times) -> dict[str, str]:
    """The reds of the gates one call answers, asked in the environment the hosted job gives the lane."""
    of = hosted[LANE]
    code = runci_plan.provision(LANE, of, dict(os.environ))
    if code != 0:
        raise ValueError(f"what the lane is provisioned with failed (exit {code})")
    gates = {asked_gate(ran[leg]): leg for leg in legs}
    times.begin()
    asked = subprocess.run(["bash", "scripts/wz-verify.sh", "ask", *gates], env={**os.environ, **of.env}, stdout=subprocess.PIPE,
                           text=True, check=False)
    if asked.returncode != 0:
        raise ValueError(f"wz-verify ask ended {asked.returncode}")
    return answers(asked.stdout, gates, times)


def run_legs(unit: str, legs: list[str], hosted: dict[str, runci_plan.Hosted], times: Times) -> dict[str, str]:
    """The reds of `legs`, run by the lane's own ledger as one part of it."""
    red = leg_words.RedLegs(LANE)

    def feed(line: str) -> None:
        times.feed(line)
        red.feed(line)

    code = runci_plan.run_lane(LANE, hosted, unit.partition(":")[2], legs=legs,
                               call=lambda _lane, argv, env: runci_plan.call_feeding(argv, env, feed))
    return red.ended(code)


def run(unit: str, body: str, judge: Callable[[str, list[str], Times], dict[str, str]]) -> int:
    """Judge `unit` by `judge`, and say what is red: a line a leg, then the line bx keeps. 1 where a leg is red, 2 where
    the unit could not be judged."""
    times = Times()
    try:
        units = units_of(body)
        if unit not in units:
            raise ValueError(f"no unit {unit} ({', '.join(units)})")
        reds = judge(unit, units[unit], times)
    except (OSError, ValueError) as err:
        print(f"gates: {unit} was not judged: {err}", flush=True)
        return 2
    print(f"gates: the longest: {', '.join(f'{leg} {secs:.1f} s' for leg, secs in times.longest()[:LONGEST])}")
    for leg, why in reds.items():
        print(f"gates: red: {leg}: {why}")
    print(last_line(reds, len(units[unit]), times.said()), flush=True)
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
    units = units_of(body)
    # Red if a gate `ask` answers is run by itself too, or one it asks in another form is taken for it.
    expect("a gate in the form the lane runs it by is asked", units[ASKED] == ["a", "b"], units)
    expect("the slow legs are a unit, without their selftests", units[SLOW_ONES] == list(SLOW), units)
    rest = {leg: unit for unit, legs in units.items() for leg in legs if unit not in (ASKED, SLOW_ONES)}
    expect("every other leg is in one of the rest", {"a.selftest", "c", "built", f"{SLOW[0]}.selftest", "part0"} <= rest.keys()
           and len(set(rest.values())) == SHARDS, rest)
    # Red if adding a leg moves others, by which a red would seem to have come in where its unit changed.
    grown = units_of(body + "    _runci_leg zz -- true\n")
    expect("a leg stays in its unit when another is added", all(leg in grown[unit] for leg, unit in rest.items()), grown)
    expect("a slow leg the lane has not is refused", SLOW[0] in refused(lambda: units_of(body.replace(f"_runci_leg {SLOW[0]} ", "_runci_leg other "))))
    expect("a unit left with no leg is refused", "holds no leg" in refused(lambda: units_of(slow)))
    # Red if one of two legs that ask one gate alike is in no unit, or is told green by the other's answer.
    twice = units_of(body + "    _runci_leg a.again -- bash scripts/wz-verify.sh a\n")
    expect("a gate is asked for one leg", twice[ASKED] == ["a", "b"] and sum("a.again" in legs for legs in twice.values()) == 1, twice)

    whole = {"name": "C0:gates", "argv": ["x"], "exclusive": ["one"], "tools": ["t"]}
    asked, other = lines_of(whole, [ASKED, "gates:0"])
    expect("a line asks what the lane's does", asked["tools"] == other["tools"] == ["t"] and other["exclusive"] == ["one"], (asked, other))
    expect("and names its own unit and room", (other["name"], other["argv"][-1], other["parallelism"], other["mem_gb"])
           == ("gates:0", "gates:0", *ROOM_OF_LEGS), other)
    expect("the unit that asks waits for no lane", "exclusive" not in asked, asked)

    reds = {"one_gate": "FAIL -- scripts/a.py:3 is wrong | twice", "two_gate": "exit 2, and it printed nothing"}
    line = last_line(reds, 125)
    expect("the line names each red and says why", line == "gates: 2 of 125 red: one_gate, two_gate | one_gate: FAIL -- scripts/a.py:3 is wrong "
           "/ twice | two_gate: exit 2, and it printed nothing", line)
    expect("and reads back", read_last(line) == {"one_gate": "FAIL -- scripts/a.py:3 is wrong / twice", "two_gate": reds["two_gate"]}, read_last(line))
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
    expect("and its line reads back", line == "gates: 1 of 9 red in 231 s (80 to begin, b 105): b | b: why" and read_last(line) == {"b": "why"}, line)
    line = last_line(many, 70, times.said())
    expect("the line keeps every name beside it", len(line) <= SAID_CHARS and list(read_last(line, many) or {}) == list(many), line)
    expect("a unit with none red says it too", last_line({}, 4, times.said()) == "gates: none of 4 red in 231 s (80 to begin, b 105)")

    printed = json.dumps({"gates": [{"gate": "a", "why": "a", "code": 0, "secs": 7.0, "said": "a: OK\n"},
                                    {"gate": "b_gate", "why": "b", "code": 1, "secs": 1.0, "said": "b: read\nb: FAIL -- no row\nlast\n"},
                                    {"gate": "d", "why": "d", "code": 101, "secs": 1.0, "said": ""}], "left": []})
    with contextlib.redirect_stdout(io.StringIO()) as out:
        times = Times()
        told = answers(printed, {"a": "a", "b_gate": "b", "d": "d.leg", "e": "e"}, times)
    expect("and its own words are printed", "  b: read\n" in out.getvalue() and "a: OK" not in out.getvalue(), out.getvalue())
    expect("each red gate is told by its leg, one with no answer among them",
           told == {"b": "b: FAIL -- no row", "d.leg": "exit 101, and it printed nothing", "e": "wz-verify ask gave no answer of it"}, told)
    expect("the seconds of a gate are its answer's, green or red", times.legs == {"a": 7.0, "b": 1.0, "d.leg": 1.0}, times.legs)
    expect("no answer is no pass", "printed no answer" in refused(lambda: answers("", {"a": "a"}, Times())))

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

    def fails(_unit: str, _legs: list[str], _times: Times) -> dict[str, str]:
        raise ValueError("no machine")

    # Red if a unit that judged nothing passes.
    with contextlib.redirect_stdout(io.StringIO()):
        ended = [run(ASKED, body, judge) for judge in (lambda _u, _l, _t: {}, lambda _u, _l, _t: {"a": "why"}, fails)] + [run("gates:none", body, fails)]
    expect("how a unit ends", ended == [0, 1, 2, 2], ended)
    root = Path(__file__).resolve().parents[2]
    here = units_of(lane_body(root))
    # Red if the lane's own legs do not divide, which every turn would find first.
    expect("this tree's lane divides", len(here) == SHARDS + 2 and len(here[ASKED]) > 100, {unit: len(legs) for unit, legs in here.items()})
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
            lines = plan_lines()
        except (OSError, ValueError) as err:
            print(f"gate_turn: FAIL -- {err}")
            return 1
        held = [f"{line['name']} {len(units[line['name']])}" for line in lines]
        print(f"gate_turn: OK -- the legs of {LANE} by unit: {', '.join(held)}")
        return 0
    hosted = runci_plan.hosted_runs(runci_plan.read_workflows())
    return run(args.run, body, lambda unit, legs, times: run_asked(legs, commands(body), hosted, times) if unit == ASKED else
               run_legs(unit, legs, hosted, times))


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
