#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""Whether two runs of scripts/pico-compare.sh opcount (or opprofile) of one tree, on two machines, read
the same instruction counts: the test that a count taken off the measurement machine is the count
(docs/pico-perf-matrix.md section 3.1, THE COUNT ON ANY MACHINE in pico-compare.sh).

    opcount_agree.py [--rel R] [--abs A] RUN_A RUN_B
        RUN_A and RUN_B are directories a run left, each with its record.txt and per-op.tsv: a run's
        own directory under target/pico-compare/opprofile-runs/, or target/pico-compare/opcount-last/<host>/,
        which `bx --command pico-opcount --host <host>` brings back, each machine's beside the others'. Prints the instrument each run names and whether the two name the same,
        then every cell of per-op.tsv (operation, role, arm; its figure and, for the peer role, its net)
        side by side with the difference, and W over P of each operation in each run.
    opcount_agree.py --selftest
        the reading and the judgement over synthetic runs

THE SETTINGS must be the same, or the two runs are not two readings of one count and nothing is
compared: the tree, the operations with the payload, seconds and guard (ops=), each operation's two
counts, the seconds of an operation with a span of its own, the transport, whether the threads were
kept apart, the get's link, and the arms with the commit a pair of counts reads this tree beside.

THE INSTRUMENT is what a count depends on besides the tree, and two machines may differ in it: the C
library (glibc's string functions are chosen by the CPUID the program sees), valgrind and the class of
the CPUID it gives the program (valgrind_cpuid), the compilers, the kernel and each counted binary's
SHA-256. It is reported and does not refuse: a difference in it is where to look when the counts differ.

THE TOLERANCE. Two figures agree when they differ by at most --rel of the larger (0.001) or --abs
instructions (0.5), whichever is more. Its basis is the spread of runs of one build on one machine held
alone: the P arm, zenoh-pico's library the same in each, read by three runs on pc5 at three trees of wz
on 2026-12-10, moved by at most 11.3 Ir per operation in 49,932 on the open (0.023%), 0.6 in
10,282 on the get's queryable and 0.4 in 11,832 on the get, and not at all on the put and the
declarations; the per-operation time before each run's instant, which no clock check covers, is the
cause the tolerance leaves room for. --abs is a floor for the small figures (the paced loop's 165, of
which 0.1% is a sixth of an instruction). A cell gap is read against W/P < 1.0, so a
tolerance of a tenth of a percent decides no cell by itself.

Exit 0 every cell of either run is in both and agrees; 1 a cell differs past the tolerance or only one
run has it; 2 refused (a file missing or malformed, a setting not the same).
"""

from __future__ import annotations

import argparse
import pathlib
import sys
import tempfile
from typing import NamedTuple

SETTINGS = ("tree", "ops", "transport", "separate_threads", "get_link", "arms", "base")
SETTING_PREFIXES = ("counts ", "seconds ")
INSTRUMENT = ("valgrind", "valgrind_cpuid", "glibc", "cc", "rustc", "kernel", "wz")
INSTRUMENT_PREFIXES = ("sha256 ",)
#: zenoh-pico, wz, and B, the wz library of the earlier commit a pair of counts names (pico-compare.sh opcount-pair).
ARMS = ("P", "W", "B")
REL = 0.001
ABS = 0.5


class Refused(Exception):
    """An input this reader does not take; exit 2."""


class Waits(NamedTuple):
    """What scripts/lib/opcount_waits.py read of a cell: its Ir per operation outside the waits, the waits of an
    operation, and the Ir of one wait."""

    held: float
    waits: float
    each: float


class Run:
    """One run's record (key to value), cells ((operation, role, arm, figure) to Ir per operation,
    figure being per or net) and, of the arms whose waits were read, waits ((operation, role, arm))."""

    def __init__(self, where: str, record: dict[str, str], cells: dict[tuple[str, str, str, str], float],
                 waits: dict[tuple[str, str, str], Waits] | None = None) -> None:
        self.where = where
        self.record = record
        self.cells = cells
        self.waits = waits or {}


def read_record(text: str, where: str) -> dict[str, str]:
    record: dict[str, str] = {}
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        key, sep, value = line.partition("=")
        if not sep or not key:
            raise Refused(f"{where}:{number}: not a key=value line: {line!r}")
        if key in record:
            raise Refused(f"{where}:{number}: {key} twice")
        record[key] = value
    return record


def read_cells(text: str, where: str) -> dict[tuple[str, str, str, str], float]:
    cells: dict[tuple[str, str, str, str], float] = {}
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        fields = line.split("\t")
        if len(fields) != 5:
            raise Refused(f"{where}:{number}: {len(fields)} fields, not 5: {line!r}")
        op, arm, role, per, net = fields
        if arm not in ARMS:
            raise Refused(f"{where}:{number}: arm {arm!r} is not {', '.join(ARMS)}")
        if (op, role, arm, "per") in cells:
            raise Refused(f"{where}:{number}: {op} {role} {arm} twice")
        try:
            cells[(op, role, arm, "per")] = float(per)
            if net != "-":
                cells[(op, role, arm, "net")] = float(net)
        except ValueError as err:
            raise Refused(f"{where}:{number}: not a figure: {line!r}") from err
    if not cells:
        raise Refused(f"{where}: no cell")
    return cells


def read_waits(text: str, where: str) -> dict[tuple[str, str, str], Waits]:
    out: dict[tuple[str, str, str], Waits] = {}
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        fields = line.split("\t")
        if len(fields) != 6:
            raise Refused(f"{where}:{number}: {len(fields)} fields, not 6: {line!r}")
        op, arm, role, *figures = fields
        if arm not in ARMS:
            raise Refused(f"{where}:{number}: arm {arm!r} is not {', '.join(ARMS)}")
        if (op, role, arm) in out:
            raise Refused(f"{where}:{number}: {op} {role} {arm} twice")
        try:
            out[(op, role, arm)] = Waits(*(float(figure) for figure in figures))
        except ValueError as err:
            raise Refused(f"{where}:{number}: not a figure: {line!r}") from err
    return out


def read_run(directory: pathlib.Path) -> Run:
    """A run, with no waits where it left no waits.tsv."""
    record_path = directory / "record.txt"
    cells_path = directory / "per-op.tsv"
    waits_path = directory / "waits.tsv"
    for path in (record_path, cells_path):
        if not path.is_file():
            raise Refused(f"{path}: no such file")
    return Run(str(directory), read_record(record_path.read_text(encoding="utf-8"), str(record_path)),
               read_cells(cells_path.read_text(encoding="utf-8"), str(cells_path)),
               read_waits(waits_path.read_text(encoding="utf-8"), str(waits_path)) if waits_path.is_file() else {})


def keys_of(a: Run, b: Run, names: tuple[str, ...], prefixes: tuple[str, ...]) -> list[str]:
    found = {key for run in (a, b) for key in run.record if key.startswith(prefixes)}
    return list(names) + sorted(found)


def within(x: float, y: float, rel: float, absolute: float) -> bool:
    return abs(x - y) <= max(absolute, rel * max(abs(x), abs(y)))


def compare(a: Run, b: Run, rel: float, absolute: float) -> tuple[int, list[str]]:
    """The exit status and the lines of the comparison; Refused when the settings are not the same."""
    if not a.record.get("tree"):
        raise Refused(f"{a.where}: its record names no tree")
    unlike = [f"{key} ({a.record.get(key)!r} against {b.record.get(key)!r})"
              for key in keys_of(a, b, SETTINGS, SETTING_PREFIXES) if a.record.get(key) != b.record.get(key)]
    if unlike:
        raise Refused("the runs are not of one tree and one setting: " + "; ".join(unlike))
    lines = [f"opcount-agree: a {a.where} (host {a.record.get('host', '?')}), "
             f"b {b.where} (host {b.record.get('host', '?')}), tree {a.record['tree']}"]
    differing = []
    lines.append("  instrument:")
    for key in keys_of(a, b, INSTRUMENT, INSTRUMENT_PREFIXES):
        x, y = a.record.get(key, "-"), b.record.get(key, "-")
        if x == y:
            lines.append(f"    {key:<26} same       {x}")
        else:
            differing.append(key)
            lines.append(f"    {key:<26} DIFFERS    a {x} | b {y}")
    lines.append(f"  cells, Ir per operation (agree: within {rel:.3%} or {absolute} Ir, whichever is more):")
    lines.append(f"    {'operation':<14} {'role':<5} {'arm':<4} {'figure':<6} {'a':>12} {'b':>12} {'b-a':>9} "
                 f"{'rel':>8}  verdict")
    outside = []
    for cell in sorted(set(a.cells) | set(b.cells)):
        op, role, arm, figure = cell
        head = f"    {op:<14} {role:<5} {arm:<4} {figure:<6}"
        if cell not in a.cells or cell not in b.cells:
            outside.append(cell)
            side = "a" if cell in a.cells else "b"
            lines.append(f"{head} only in run {side}")
            continue
        x, y = a.cells[cell], b.cells[cell]
        share = (y - x) / max(abs(x), abs(y)) if max(abs(x), abs(y)) else 0.0
        verdict = "same" if within(x, y, rel, absolute) else "DIFFERS"
        if verdict != "same":
            outside.append(cell)
        lines.append(f"{head} {x:>12.1f} {y:>12.1f} {y - x:>9.1f} {share:>8.3%}  {verdict}")
    lines.append("  W/P of each operation's figure, in a and in b:")
    for op, role, figure in sorted({(op, role, figure) for op, role, _, figure in a.cells}):
        ratios = []
        for run in (a, b):
            p, w = run.cells.get((op, role, "P", figure)), run.cells.get((op, role, "W", figure))
            ratios.append(f"{w / p:.3f}" if p and w is not None else "-")
        lines.append(f"    {op:<14} {role:<5} {figure:<6} {ratios[0]:>8} {ratios[1]:>8}")
    if not outside:
        lines.append(f"opcount-agree: AGREE, {len(a.cells)} cells")
        return 0, lines
    named = ", ".join(" ".join(cell) for cell in outside)
    where = f"; the instrument differs in {', '.join(differing)}" if differing else "; the instrument is the same"
    lines.append(f"opcount-agree: DIFFER, {len(outside)} of {len(set(a.cells) | set(b.cells))} cells: {named}{where}")
    return 1, lines


def run_text(tree: str = "abc", kernel: str = "6.8", counts: str = "2000 12000", seconds: str = "180") -> str:
    return (f"tree={tree}\nhost=h\nkernel={kernel}\nvalgrind=valgrind-3.22.0\nvalgrind_cpuid=avx2+f16c\n"
            f"ops=put,open size=8 seconds=20 guard_ms=1000\ntransport=tcp\nseparate_threads=0\n"
            f"get_link=get_relay\ncounts put={counts}\ncounts open=20 120\nseconds open={seconds}\n"
            f"sha256 op_probe_W=00ff\n"
            f"layout={{\"a\": \"b=c\"}}\n")


def cells_text(put_w: float = 2944.9, peer_net: str = "28721.1") -> str:
    return (f"put\tP\top\t2540.0\t-\nput\tW\top\t{put_w}\t-\nnone\tP\top\t165.0\t-\nnone\tW\top\t165.0\t-\n"
            f"get\tW\tpeer\t28819.8\t{peer_net}\n")


def cmd_selftest() -> int:
    ok = bad = 0

    def expect(name: str, got: object, want: object) -> None:
        nonlocal ok, bad
        if got == want:
            ok += 1
        else:
            bad += 1
            print(f"  opcount-agree selftest FAIL: {name}: {got!r}, not {want!r}", file=sys.stderr)

    def refused(name: str, call) -> None:
        nonlocal ok, bad
        try:
            call()
        except Refused:
            ok += 1
            return
        bad += 1
        print(f"  opcount-agree selftest FAIL: {name}: not refused", file=sys.stderr)

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)

        def run(name: str, record: str, cells: str | None) -> Run:
            directory = root / name
            directory.mkdir()
            (directory / "record.txt").write_text(record, encoding="utf-8")
            if cells is not None:
                (directory / "per-op.tsv").write_text(cells, encoding="utf-8")
            return read_run(directory)

        a = run("a", run_text(), cells_text())
        expect("the record: a value holding = is read whole", a.record["layout"], '{"a": "b=c"}')
        expect("the record: a key holding a space", a.record["counts put"], "2000 12000")
        expect("the cells: an op row has its figure and no net", (("put", "op", "W", "net") in a.cells,
               a.cells[("put", "op", "W", "per")]), (False, 2944.9))
        expect("the cells: a peer row has its net", a.cells[("get", "peer", "W", "net")], 28721.1)
        expect("one run against itself agrees", compare(a, a, REL, ABS)[0], 0)
        b = run("b", run_text(kernel="6.11"), cells_text(put_w=2947.0))
        status, lines = compare(a, b, REL, ABS)
        expect("2.1 in 2,947 (0.07%) on another kernel agrees", status, 0)
        expect("the other kernel is named", any("kernel" in line and "DIFFERS" in line for line in lines), True)
        c = run("c", run_text(), cells_text(put_w=2974.0))
        status, lines = compare(a, c, REL, ABS)
        expect("29.1 in 2,974 (1%) differs", status, 1)
        named = "opcount-agree: DIFFER, 1 of 6 cells: put op W per"
        expect("the cell that differs is named", lines[-1].startswith(named), True)
        expect("the same instrument is said", lines[-1].endswith("the instrument is the same"), True)
        d = run("d", run_text(), cells_text(peer_net="-"))
        status, lines = compare(a, d, REL, ABS)
        expect("a cell only one run has differs", status, 1)
        expect("it is named as only in a", any(line.strip().endswith("only in run a") for line in lines), True)
        refused("another tree", lambda: compare(a, run("e", run_text(tree="def"), cells_text()), REL, ABS))
        expect("a pair of counts has arm B", run("n", run_text(), "put\tB\top\t2540.0\t-\n").cells,
               {("put", "op", "B", "per"): 2540.0})
        (root / "n" / "waits.tsv").write_text("put\tB\top\t2401.5\t0.001\t288.35\n", encoding="utf-8")
        expect("the waits beside the cells", read_run(root / "n").waits,
               {("put", "op", "B"): Waits(2401.5, 0.001, 288.35)})
        expect("a run that left none has none", a.waits, {})
        refused("waits of five fields", lambda: read_waits("put\tB\top\t2401.5\t0.001\n", "s"))
        refused("waits that are no figure", lambda: read_waits("put\tB\top\tmany\t0.001\t288.35\n", "s"))
        refused("the waits of a cell twice", lambda: read_waits("put\tB\top\t1\t0\t288\n" * 2, "s"))
        refused("the waits of an arm no run has", lambda: read_waits("put\tX\top\t1\t0\t288\n", "s"))
        refused("another count", lambda: compare(a, run("f", run_text(counts="1000 6000"), cells_text()), REL, ABS))
        refused("another span", lambda: compare(a, run("o", run_text(seconds="20"), cells_text()), REL, ABS))
        refused("no per-op.tsv", lambda: run("g", run_text(), None))
        refused("a row of four fields", lambda: run("h", run_text(), "put\tP\top\t2540.0\n"))
        refused("an arm no run has", lambda: run("i", run_text(), "put\tX\top\t2540.0\t-\n"))
        refused("a figure not a number", lambda: run("j", run_text(), "put\tP\top\tmany\t-\n"))
        refused("a row twice", lambda: run("k", run_text(), "put\tP\top\t1\t-\nput\tP\top\t2\t-\n"))
        refused("no cell", lambda: run("l", run_text(), "\n"))
        refused("a record line with no =", lambda: run("m", "tree abc\n", cells_text()))
        expect("the floor: 165.0 and 165.4 agree", within(165.0, 165.4, REL, ABS), True)
        expect("the floor: 165.0 and 165.6 do not", within(165.0, 165.6, REL, ABS), False)
        expect("the share: 49,926.5 and 49,976.0 agree", within(49926.5, 49976.0, REL, ABS), True)
        expect("the share: 49,926.5 and 49,977.0 do not", within(49926.5, 49977.0, REL, ABS), False)
        own = compare(a, a, REL, ABS)[1]
        ratios = own[next(i for i, line in enumerate(own) if line.startswith("  W/P")) + 1:]
        ratio_line = next(line for line in ratios if line.strip().startswith("put "))
        expect("W/P of the put in both runs", ratio_line.split()[-2:], ["1.159", "1.159"])
    print(f"opcount-agree selftest: {ok} passed, {bad} failed")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    if argv[1:] == ["--selftest"]:
        return cmd_selftest()
    parser = argparse.ArgumentParser(prog="opcount_agree.py", description=__doc__.splitlines()[0])
    parser.add_argument("--rel", type=float, default=REL)
    parser.add_argument("--abs", type=float, default=ABS, dest="absolute")
    parser.add_argument("run_a")
    parser.add_argument("run_b")
    args = parser.parse_args(argv[1:])
    try:
        status, lines = compare(read_run(pathlib.Path(args.run_a)), read_run(pathlib.Path(args.run_b)),
                                args.rel, args.absolute)
    except (Refused, OSError, UnicodeDecodeError) as err:
        print(f"opcount-agree: REFUSED, {err}", file=sys.stderr)
        return 2
    print("\n".join(lines))
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv))
