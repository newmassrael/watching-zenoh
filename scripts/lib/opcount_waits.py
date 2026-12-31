#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what an operation of the pico C library costs with its waits taken out, and what one
wait costs.

    opcount_waits.py --lo FILE --hi FILE --ops N --op OP --arm ARM --role ROLE [--tsv FILE] [--functions FILE]
    opcount_waits.py --lo FILE --hi FILE --ops N --op OP --arm ARM --parts FILE
    opcount_waits.py --lo FILE --hi FILE --ops N --op OP --arm ARM --lines N
    opcount_waits.py --selftest

FILE is what callgrind counted of the two runs of a cell (scripts/pico-compare.sh opcount), the smaller and the larger,
and N the operations the larger did past the smaller.

A session's read task waits on its link for at most Z_CONFIG_SOCKET_TIMEOUT (100 ms) and then looks again, so how often
it waited is how long the run lived and how the host scheduled it, and not what the library does: two runs of one
library waited 300 and 274 times over the same 200 gets. What one wait executes is the library's, and the same each
time. So the two are told apart:

    held    the instructions of an operation outside the wait, (hi - lo) / N of each run's count less its waits'
    waits   the waits of an operation, (hi - lo) / N: the machine's as much as the library's, so it is read and judged
            by nothing
    each    the instructions of one wait, over those of the larger run

A wait is an entry into one of WAITS from a function that is none of them, with what it cost whole: the poll, what the
library does around it, and the instructions of the wait it calls in turn, counted once. The turn the read task makes
after a wait that found nothing is not in it, because callgrind counts that turn in the same function as the turns that
found a message: pico-compare.sh paces the runs so that a get's two counts have as many of them.

With --tsv the line `OP ARM ROLE held waits each` is appended to FILE, tab-separated (opcount_agree.py read_waits); with
--functions a line `OP ARM ROLE ir FUNCTION` for each function with a share of `held`, by its own instructions, which add
up to it.

THE PARTS. With --parts the line of an operation that has some (PARTS: an open, its call and its close) is cut in them,
of any arm, waits and all: a part is what the program's thread executed inside the one function of op_probe.c that does
it, and `beside` is the rest of the line, the read task's thread and the loop. So a change of the close moves no figure
of the call, and what the two threads do beside each other is told apart from both. A line `OP ARM PART ir` each is
appended to FILE, and they add up to the operation's line in per-op.tsv.

THE LINES. With --lines N the instructions of an operation are printed by source line: the N lines with the most, under
the functions they were compiled in, in the order of what those lines come to. The functions of a wait have none. What
one function costs more than in another build is told from it line by line, a body inlined into it under its own file.

Exit status: 0; 2 a file that does not read, a run that entered no wait, whose library names it otherwise, or a part
that was not entered once an operation.
"""

from __future__ import annotations

import argparse
import fnmatch
import re
import sys
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host-bench"))

from op_stages import Profile, Refused, parse_callgrind, profile_of  # noqa: E402

#: The functions the cooperative engine waits for its links in, as shell patterns over callgrind's names: the read
#: task's wait, the platform's under it, which a handshake enters on its own, and the sleep where there is no link.
WAITS = ("*::IdleWait>::wait*", "*::wait_ready", "wz_runtime_posix::net::poll_on", "*::engine::sleep_idle")

#: The parts of an operation: the function of op_probe.c each is, as a shell pattern, since the compiler may end its name
#: with a mark of its own.
PARTS = {"open": (("call", "opens_session*"), ("close", "closes_session*"))}
BESIDE = "beside"

#: What the compiler ends a function's name with, which another build of the same source ends otherwise.
_BUILD_HASH = re.compile(r"::h[0-9a-f]{16}(?=$|')")
#: The least a function is written for, in instructions an operation.
LEAST_OWN = 0.05


class Waited(NamedTuple):
    """One run: what it executed outside its waits, how many it entered, and what they executed."""

    held: int
    waits: int
    ir: int


class Cell(NamedTuple):
    held: float
    waits: float
    each: float


def waits_in(prof: Profile) -> set[str]:
    return {name for name in prof.calls if any(fnmatch.fnmatchcase(name, pattern) for pattern in WAITS)}


def waited(prof: Profile, where: str) -> Waited:
    waits = waits_in(prof)
    entered = [(caller, callee) for caller, callees in prof.arcs.items() if caller not in waits
               for callee in callees if callee in waits]
    count = sum(prof.arc_calls[caller][callee] for caller, callee in entered)
    if count == 0:
        raise Refused(f"{where}: it entered none of {', '.join(WAITS)}")
    ir = sum(prof.arcs[caller][callee] for caller, callee in entered)
    return Waited(prof.total - ir, count, ir)


def own_of(prof: Profile) -> dict[str, int]:
    """The instructions of each function's own outside the waits: what a wait calls is taken from what it calls."""
    waits = waits_in(prof)
    out: dict[str, int] = {}
    for name, ir in [*prof.exclusive.items(), *((callee, -ir) for wait in waits for callee, ir in prof.arcs.get(wait, {}).items())]:
        if name not in waits:
            name = _BUILD_HASH.sub("", name)
            out[name] = out.get(name, 0) + ir
    return out


def functions_of(lo: Profile, hi: Profile, ops: int) -> dict[str, float]:
    """The instructions of an operation outside its waits by function, the most first."""
    less, more = own_of(lo), own_of(hi)
    each = {name: (more.get(name, 0) - less.get(name, 0)) / ops for name in {*less, *more}}
    return dict(sorted(((n, ir) for n, ir in each.items() if abs(ir) >= LEAST_OWN), key=lambda of: (-of[1], of[0])))


def lines_of(lo: Profile, hi: Profile, ops: int, most: int) -> dict[str, dict[tuple[str, int], float]]:
    """The `most` source lines an operation executes the most instructions of outside its waits, by function."""
    if ops <= 0:
        raise Refused(f"{ops} operations past the smaller run")
    each: dict[tuple[str, str, int], float] = {}
    for prof, sign in ((lo, -1), (hi, 1)):
        waits = waits_in(prof)
        for (name, file, line), ir in prof.lines.items():
            if name not in waits:
                place = (_BUILD_HASH.sub("", name), file, line)
                each[place] = each.get(place, 0) + sign * ir / ops
    first = sorted(((place, ir) for place, ir in each.items() if ir >= LEAST_OWN), key=lambda of: (-of[1], of[0]))[:most]
    out: dict[str, dict[tuple[str, int], float]] = {}
    for (name, file, line), ir in first:
        out.setdefault(name, {})[(file, line)] = ir
    return dict(sorted(out.items(), key=lambda of: (-sum(of[1].values()), of[0])))


def parts_of(lo: Profile, hi: Profile, op: str, ops: int) -> dict[str, float]:
    """The instructions of an operation by part, in the order of PARTS, the rest of its line last."""
    if op not in PARTS:
        raise Refused(f"{op} has no parts")
    if ops <= 0:
        raise Refused(f"{ops} operations past the smaller run")
    out: dict[str, float] = {}
    for part, pattern in PARTS[op]:
        entered, cost = [0, 0], [0, 0]
        for at, prof in enumerate((lo, hi)):
            for caller, callees in prof.arcs.items():
                for callee, ir in callees.items():
                    if fnmatch.fnmatchcase(callee, pattern):
                        entered[at] += prof.arc_calls[caller][callee]
                        cost[at] += ir
        if entered[1] - entered[0] != ops:
            raise Refused(f"{pattern} was entered {entered[0]} and {entered[1]} times, not once in each of {ops} operations")
        out[part] = (cost[1] - cost[0]) / ops
    out[BESIDE] = (hi.total - lo.total) / ops - sum(out.values())
    return out


def cell_of(lo: Waited, hi: Waited, ops: int) -> Cell:
    if ops <= 0:
        raise Refused(f"{ops} operations past the smaller run")
    return Cell((hi.held - lo.held) / ops, (hi.waits - lo.waits) / ops, hi.ir / hi.waits)


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, got: object, want: object) -> None:
        nonlocal ok, bad
        if got == want:
            ok += 1
        else:
            bad += 1
            print(f"  opcount-waits selftest FAIL: {name}: {got!r}, not {want!r}", file=sys.stderr)

    def refused(name: str, call, why: str) -> None:
        nonlocal ok, bad
        try:
            call()
        except Refused as said:
            if why in str(said):
                ok += 1
                return
        bad += 1
        print(f"  opcount-waits selftest FAIL: {name}: not refused for {why!r}", file=sys.stderr)

    idle = ("<wz_runtime_coop::faces::wait::IdleWait>::wait::<wz_runtime_posix::net::PosixWaits, "
            "wz_capi_coop::engine::sleep_idle>")
    ready = "<wz_runtime_posix::net::PosixWaits as wz_runtime_coop::session_drive::LinkWaits>::wait_ready"

    def text(work: int, idles: int, polls: int = 0, wait: str = idle) -> str:
        """A run: the read task's pump enters the wait `idles` times, 288 instructions each in three nested functions
        and poll, a handshake polls `polls` times on its own, 153 each, and everything else costs `work`."""
        lines = ["events: Ir", f"summary: {work + 288 * idles + 153 * polls}", "fn=(1) pump", f"0 {work}"]
        if idles:
            lines += [f"cfn=(2) {wait}", f"calls={idles} 0", f"0 {288 * idles}", "fn=(2)", f"0 {27 * idles}",
                      f"cfn=(3) {ready}", f"calls={idles} 0", f"0 {261 * idles}", "fn=(3)", f"0 {66 * idles}",
                      "cfn=(4) wz_runtime_posix::net::poll_on", f"calls={idles} 0", f"0 {195 * idles}"]
        if polls:
            lines += ["fn=(6) handshake", "0 0", "cfn=(4) wz_runtime_posix::net::poll_on", f"calls={polls} 0",
                      f"0 {153 * polls}"]
        if idles or polls:
            lines += ["fn=(4) wz_runtime_posix::net::poll_on", f"0 {139 * idles + 97 * polls}", "cfn=(5) poll",
                      f"calls={idles + polls} 0", f"0 {56 * (idles + polls)}", "fn=(5)", f"0 {56 * (idles + polls)}"]
        return "\n".join(lines) + "\n"

    def read(*said: object) -> Waited:
        return waited(parse_callgrind(text(*said), "a run"), "a run")

    expect("the wait is taken out once, whatever it calls", read(1000, 10), Waited(1000, 10, 2880))
    expect("a poll of the handshake's own is a wait too", read(1000, 10, 2), Waited(1000, 12, 2880 + 306))
    quiet, busy = read(5000, 274), read(5000, 300)
    much = read(15000, 1270)
    expect("26 waits more in one run move no figure of an operation",
           (cell_of(quiet, much, 1000).held, cell_of(busy, much, 1000).held), (10.0, 10.0))
    expect("they are said", (cell_of(quiet, much, 1000).waits, cell_of(busy, much, 1000).waits), (0.996, 0.97))
    expect("one wait costs what it costs", (cell_of(quiet, much, 1000).each, read(1, 7).ir / 7), (288.0, 288.0))
    expect("work past the wait is the operation's", cell_of(quiet, read(15580, 1270), 1000).held, 10.58)
    expect("a wait under a name not here is entered at the platform's", read(1000, 10, 0, "<wz::Reader>::rest"),
           Waited(1000 + 27 * 10, 10, 2610))
    runs = parse_callgrind(text(15000, 1270, 2), "a run"), parse_callgrind(text(35000, 1300, 4), "a run")
    # Red when a wait's own instructions, or those of the poll it calls, are a function's of the operation.
    expect("the functions' own add up to the operation's, and a wait is in none of them",
           (functions_of(*runs, 1000), cell_of(*(waited(run, "a run") for run in runs), 1000).held), ({"pump": 20.0}, 20.0))
    hashed = [parse_callgrind(f"events: Ir\nfn=(1) a::b::h{end * 16}\n0 {ir}\nfn=(2) c\n0 {ir + 7}\n", "a run")
              for end, ir in (("0", 100), ("f", 300))]
    expect("one function of two builds is one name, the most first", list(functions_of(*hashed, 100).items()), [("a::b", 2.0), ("c", 2.0)])
    at = [parse_callgrind(f"events: Ir\nfl=(1) a.rs\nfn=(1) f::h{end * 16}\n7 {2 * ir}\nfi=(2) b.rs\n9 {ir}\nfn=(2) g\n3 {4 * ir}\n"
                          f"cfn=(3) wz_runtime_posix::net::poll_on\ncalls=1 0\n4 {9 * ir}\nfn=(3)\n5 {9 * ir}\n", "a run") for end, ir in (("0", 100), ("f", 300))]
    # Red when a wait's lines are an operation's, or a function is another in another build.
    expect("the lines of each function, the function with the most first", lines_of(*at, 100, 9),
           {"g": {("b.rs", 3): 8.0}, "f": {("a.rs", 7): 4.0, ("b.rs", 9): 2.0}})
    expect("no more lines than asked", lines_of(*at, 100, 2), {"g": {("b.rs", 3): 8.0}, "f": {("a.rs", 7): 4.0}})
    refused("the lines of no operation", lambda: lines_of(*at, 0, 9), "0 operations")
    def opens(count: int, call: int, close: int, task: int, mark: str = "") -> Profile:
        """A run of `count` opens: what one executes in its call, its close and the read task, and 7 of the loop's own."""
        return parse_callgrind(
            f"events: Ir\nsummary: {(call + close + task + 7) * count}\nfn=(1) op_open\n0 {7 * count}\n"
            f"cfn=(2) opens_session{mark}\ncalls={count} 0\n0 {call * count}\n"
            f"cfn=(3) closes_session\ncalls={count} 0\n0 {close * count}\n"
            f"fn=(2)\n0 0\ncfn=(5) z_open\ncalls={count} 0\n0 {call * count}\nfn=(5)\n0 {call * count}\n"
            f"fn=(3)\n0 {close * count}\nfn=(4) read_task\n0 {task * count}\n", "a run")

    few = opens(20, 900, 300, 50)
    # Red when what a part calls is left out of it, or what is in no part is lost.
    expect("an open's parts add up to its line", parts_of(few, opens(120, 900, 300, 50), "open", 100),
           {"call": 900.0, "close": 300.0, BESIDE: 57.0})
    dear = parse_callgrind(
        "events: Ir\nsummary: 151700\nfn=(1) op_open\n0 840\ncfn=(2) opens_session.isra.0\ncalls=120 0\n0 108000\n"
        "cfn=(3) closes_session\ncalls=120 0\n0 37000\nfn=(2)\n0 108000\nfn=(3)\n0 37000\nfn=(4) read_task\n0 5860\n", "a run")
    expect("a close that costs more moves its own part alone",
           (parts_of(few, dear, "open", 100)["call"], parts_of(few, dear, "open", 100)["close"]), (900.0, 310.0))
    refused("a part not entered once an operation", lambda: parts_of(few, opens(119, 900, 300, 50), "open", 100), "20 and 119 times")
    refused("the parts of an operation that has none", lambda: parts_of(few, few, "put", 100), "put has no parts")
    refused("the parts of no operation", lambda: parts_of(few, few, "open", 0), "0 operations")
    refused("a run with no wait", lambda: read(1000, 0), "entered none")
    refused("a cell of no operation", lambda: cell_of(quiet, much, 0), "0 operations")
    print(f"opcount-waits selftest: {ok} passed, {bad} failed")
    return 1 if bad else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--selftest", action="store_true")
    parser.add_argument("--lo", type=Path)
    parser.add_argument("--hi", type=Path)
    parser.add_argument("--ops", type=int)
    for name in ("--op", "--arm", "--role"):
        parser.add_argument(name)
    parser.add_argument("--tsv", type=Path)
    parser.add_argument("--functions", type=Path)
    parser.add_argument("--parts", type=Path)
    parser.add_argument("--lines", type=int)
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    readings = [reading for reading in (args.role, args.parts, args.lines) if reading is not None]
    if None in (args.lo, args.hi, args.ops, args.op, args.arm) or len(readings) != 1:
        parser.error("a cell is --lo, --hi, --ops, --op, --arm and one of --role, --parts and --lines")
    try:
        runs = [profile_of(path) for path in (args.lo, args.hi)]
        if args.parts is not None:
            parts = parts_of(*runs, args.op, args.ops)
            print(f"  op={args.op} arm={args.arm} role=op by part: " + ", ".join(f"{part} {ir:.1f}" for part, ir in parts.items()))
            with args.parts.open("a", encoding="utf-8") as into:
                into.writelines(f"{args.op}\t{args.arm}\t{part}\t{ir:.1f}\n" for part, ir in parts.items())
            return 0
        if args.lines is not None:
            print(f"    top {args.lines} source lines by Ir per operation outside its waits, by function:")
            for name, lines in lines_of(*runs, args.ops, args.lines).items():
                print(f"    {sum(lines.values()):10.3f}  {name}")
                for (file, line), ir in sorted(lines.items()):
                    print(f"        {ir:10.3f}  {file}:{line}")
            return 0
        lo, hi = (waited(run, str(path)) for run, path in zip(runs, (args.lo, args.hi)))
        cell = cell_of(lo, hi, args.ops)
    except (Refused, OSError, ValueError) as why:
        print(f"opcount-waits: refused: {why}", file=sys.stderr)
        return 2
    print(f"  op={args.op} arm={args.arm} role={args.role}: outside its waits {cell.held:.1f} an operation; "
          f"{cell.waits:.3f} waits an operation ({lo.waits} and {hi.waits}), {cell.each:.2f} a wait")
    if args.tsv is not None:
        with args.tsv.open("a", encoding="utf-8") as into:
            into.write(f"{args.op}\t{args.arm}\t{args.role}\t{cell.held:.1f}\t{cell.waits:.3f}\t{cell.each:.2f}\n")
    if args.functions is not None:
        with args.functions.open("a", encoding="utf-8") as into:
            into.writelines(f"{args.op}\t{args.arm}\t{args.role}\t{ir:.3f}\t{name}\n" for name, ir in functions_of(*runs, args.ops).items())
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
