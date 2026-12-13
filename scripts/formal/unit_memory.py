#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""Measure what each unit of Layer FM holds, and write the record its memory is read from
(`formal_units.MEMORY_RECORD`; scripts/lib/formal_units.py, THE MEMORY OF A UNIT).

    unit_memory.py --bin BIN --out FILE [--all] [--samples N] [--part PART ...]
    unit_memory.py --selftest

A unit is run as the lane runs it: one call of the judge `BIN`, with the workers the lane's entry of
lanes.toml declares and the memory named (`formal models --unit U --workers W --memory MB`). First
`--samples` runs (1) at the memory of a unit nothing measured (`UNMEASURED_GB`). Then the judge is
given the least whole GB above the most those runs held, and a GB more until it ends as declared
there without holding that much: the judge sizes the heap of its tools to what it is told, so a
maximum read under another memory does not say the unit ends under this one. That last memory is the
unit's; every run that ended as declared is a sample.

WHAT A RUN HELD is the most of two readings. The anonymous memory and swap of the judge and of every
program under it, each page once, summed every `EVERY` seconds (`tool_memory._group_parts`): what a
machine must find for it. And the largest resident peak of one process of them, which the kernel
keeps (`wait4`) and which no reading between two others can miss.

Units whose key the tree's record already measured are left as they are; `--all` runs them again and
joins the samples to theirs; `--part` names the units to run, by their parts. FILE holds the tree's
record with what this run measured, written after each unit, without the units the judge no longer
lists. The commit named is HEAD's, so the models must be as HEAD has them. Exit 0: every unit asked
for was measured. 1: one did not end as declared, and is as the tree's record had it. 2: nothing
was run.
"""

from __future__ import annotations

import argparse
import contextlib
import io
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Callable, NamedTuple

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts" / "lib"))

import formal_units  # noqa: E402
import lane_decl  # noqa: E402
import tool_memory  # noqa: E402
from formal_units import KB_OF_GB, UNMEASURED_GB, Measured, Measurements, Refused, Unit, gb_above  # noqa: E402

#: Every how many seconds a run is read.
EVERY = 0.2
#: How many GB a unit is tried at before it is given up, so a unit that holds all it is given ends.
MOST_GB = 4 * UNMEASURED_GB


class Ran(NamedTuple):
    """One run of the judge: its exit status and the most KB it held."""
    status: int
    max_kb: int


Judge = Callable[[list[str]], Ran]


def run_held(argv: list[str], cwd: Path) -> Ran:
    """`argv` run from `cwd` to its end, its output left as it is, and what it held (module
    docstring)."""
    child = subprocess.Popen(argv, cwd=cwd)
    most = 0
    try:
        while True:
            pid, status, usage = os.wait4(child.pid, os.WNOHANG)
            if pid:
                child.returncode = os.waitstatus_to_exitcode(status)
                return Ran(child.returncode, max(most, usage.ru_maxrss))
            most = max(most, sum(kb for kb, _, _ in tool_memory._group_parts(child.pid, False)))
            time.sleep(EVERY)
    finally:
        if child.returncode is None:
            child.kill()
            child.wait()


def argv_of(binary: str, unit: Unit, workers: int, gb: int) -> list[str]:
    """The call of the judge for `unit`, as `layer_fm_formal_models` makes it."""
    return [binary, "formal", "models", "--manifest", unit.manifest, "--unit", unit.unit,
            "--workers", str(workers), "--memory", str(gb * 1024)]


def measure(judge: Judge, binary: str, unit: Unit, workers: int, samples: int, commit: str) -> Measured:
    """The measurement of `unit` (module docstring); Refused when the judge does not end as declared
    at `UNMEASURED_GB`, or at any memory up to `MOST_GB` that holds what it takes there."""
    most = taken = 0
    for _ in range(samples):
        ran = judge(argv_of(binary, unit, workers, UNMEASURED_GB))
        if ran.status != 0:
            raise Refused(f"{unit.part}: the judge did not end as declared at {UNMEASURED_GB} GB (exit {ran.status})")
        most, taken = max(most, ran.max_kb), taken + 1
    gb = gb_above(most)
    while gb != UNMEASURED_GB:
        if gb > MOST_GB:
            raise Refused(f"{unit.part}: at {MOST_GB} GB the judge does not end as declared, or holds more")
        ran = judge(argv_of(binary, unit, workers, gb))
        if ran.status == 0:
            most, taken = max(most, ran.max_kb), taken + 1
            if gb_above(most) <= gb:
                break
        gb += 1
    return Measured(unit.key, gb, taken, max(most, 1), workers, commit)


def joined(old: Measured | None, new: Measured) -> Measured:
    """`new` with the samples of `old`, when that is a measurement of the same unit by as many
    workers; else `new`."""
    if old is None or (old.key, old.workers) != (new.key, new.workers):
        return new
    return new._replace(mem_gb=max(old.mem_gb, new.mem_gb), samples=old.samples + new.samples,
                        max_kb=max(old.max_kb, new.max_kb))


def asked(units: list[Unit], rows: Measurements, everything: bool, parts: list[str]) -> list[Unit]:
    """The units to run: those `parts` names, else every one, less those `rows` measured unless
    `everything` is asked; Refused for a part that names no unit."""
    unknown = sorted(set(parts) - {u.part for u in units})
    if unknown:
        raise Refused(f"no unit of this tree is part {', '.join(unknown)}")
    named = [u for u in units if u.part in parts] if parts else units
    return [u for u in named if everything or formal_units.memory_of(
        rows, u.manifest, u.unit, u.key).basis != formal_units.MEASURED]


def lane_workers(root: Path) -> int:
    """The workers the lane gives TLC: the parallelism its entry of lanes.toml declares."""
    entries, _ = lane_decl.parse((root / lane_decl.DECL_PATH).read_text(encoding="utf-8"))
    found = [e.resources for e in entries if e.id == formal_units.LANE and e.resources is not None]
    if not found:
        raise Refused(f"lane {formal_units.LANE} declares no resources in {lane_decl.DECL_PATH}")
    return found[0][0]


def head_of(root: Path) -> str:
    """The commit measured; Refused when the models are not as it has them."""
    commit = formal_units.commit_of(root, "HEAD", formal_units.system_run)
    moved = formal_units.system_run(
        ["git", "-C", str(root), "status", "--porcelain", "--", formal_units.FORMAL_ROOT,
         f":(exclude){formal_units.MEMORY_RECORD}"], root)
    if moved.returncode != 0 or moved.stdout.strip():
        raise Refused(f"the models are not as {commit[:12]} has them, so no commit names what would be measured: "
                      f"{(moved.stdout or moved.stderr).strip()}")
    return commit


def write(out: Path, rows: Measurements) -> None:
    """`rows` at `out`, whole or not at all."""
    out.parent.mkdir(parents=True, exist_ok=True)
    tmp = out.with_name(out.name + ".tmp")
    tmp.write_text(formal_units.memory_text(rows), encoding="utf-8")
    tmp.replace(out)


def take(judge: Judge, binary: str, units: list[Unit], rows: Measurements, todo: list[Unit], workers: int,
         samples: int, commit: str, out: Path) -> int:
    """Measure `todo` of the tree's `units` into `out` beside what `rows` holds of them; the exit
    status (module docstring)."""
    listed = {(u.manifest, u.unit) for u in units}
    rows = {at: row for at, row in rows.items() if at in listed}
    write(out, rows)
    failed = 0
    for n, unit in enumerate(todo, 1):
        at = (unit.manifest, unit.unit)
        try:
            rows[at] = joined(rows.get(at), measure(judge, binary, unit, workers, samples, commit))
        except Refused as err:
            failed += 1
            print(f"formal-unit-memory: {n}/{len(todo)} FAIL -- {err}", file=sys.stderr, flush=True)
            continue
        write(out, rows)
        got = rows[at]
        print(f"formal-unit-memory: {n}/{len(todo)} {unit.part}: {got.mem_gb} GB, {got.samples} sample(s), "
              f"at most {got.max_kb / KB_OF_GB:.2f} GB", flush=True)
    print(f"formal-unit-memory: {len(todo) - failed} of {len(todo)} unit(s) measured, "
          f"{len(units) - len(rows)} of {len(units)} with no measurement: {out}")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="unit_memory.py", description=__doc__.split("\n\n")[0])
    ap.add_argument("--bin", metavar="BIN")
    ap.add_argument("--out", metavar="FILE")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--samples", type=int, default=1)
    ap.add_argument("--part", action="append", default=[], metavar="PART")
    ap.add_argument("--selftest", action="store_true")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if not args.bin or not args.out or args.samples < 1:
        ap.error("--bin and --out, and --samples from 1")
    try:
        commit = head_of(ROOT)
        workers = lane_workers(ROOT)
        rows = formal_units.measurements(ROOT)
        units = formal_units.read_product(json.dumps(
            formal_units.list_with(args.bin, ROOT, formal_units.system_run)))
        todo = asked(units, rows, args.all, args.part)
    except Refused as err:
        print(f"formal-unit-memory: {err}", file=sys.stderr)
        return 2
    return take(lambda call: run_held(call, ROOT), args.bin, units, rows, todo, workers, args.samples, commit,
                Path(args.out))


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"unit_memory selftest: {name} FAILED {detail!r}")
        cases += 1

    def refused(call: Callable[[], object]) -> str:
        try:
            call()
        except Refused as err:
            return str(err)
        return ""

    manifest, commit = "docs/formal/models.json", "1" * 40
    units = [Unit(formal_units.part_name(manifest, name), manifest, name, "run", 1, key * 64, (("a", key * 64),))
             for name, key in (("A/A.cfg", "a"), ("B/B.cfg", "b"))]
    calls: list[list[str]] = []

    def judge_of(needs_gb: float, holds_gb: Callable[[int], float]) -> Judge:
        """A judge of a unit that ends where it is given `needs_gb`, and holds `holds_gb` of what it is given."""
        def judge(argv: list[str]) -> Ran:
            calls.append(argv)
            gb = int(argv[-1]) // 1024
            return Ran(0 if gb >= needs_gb else 1, int(holds_gb(gb) * KB_OF_GB))
        return judge

    def given() -> list[int]:
        got = [int(argv[-1]) // 1024 for argv in calls]
        calls.clear()
        return got

    # Red if the judge is called otherwise than the lane calls it, or told GB for MB.
    expect("the judge is called as the lane calls it", argv_of("judge", units[0], 8, 3) == [
        "judge", "formal", "models", "--manifest", manifest, "--unit", "A/A.cfg", "--workers", "8", "--memory", "3072"])
    # Red if the memory recorded is one the judge never ended at, if a run that did not end is a
    # sample, or if what a later run held is dropped.
    plain = measure(judge_of(1, lambda gb: 2.5), "judge", units[0], 8, 2, commit)
    expect("the GB above the most it held, ended at", plain == Measured("a" * 64, 3, 3, int(2.5 * KB_OF_GB), 8, commit)
           and given() == [8, 8, 3], plain)
    tight = measure(judge_of(5, lambda gb: min(gb, 3.5)), "judge", units[0], 8, 1, commit)
    expect("a GB more until it ends", (tight.mem_gb, tight.samples) == (5, 2) and given() == [8, 4, 5], tight)
    grows = measure(judge_of(1, lambda gb: 2.5 if gb == 8 else 3.2), "judge", units[0], 8, 1, commit)
    expect("a run that held the GB it was given is not the last", (grows.mem_gb, grows.max_kb) == (
        4, int(3.2 * KB_OF_GB)) and given() == [8, 3, 4], grows)
    full = measure(judge_of(1, lambda gb: 7.5), "judge", units[0], 8, 1, commit)
    expect("a unit that takes the bound ended there already", full.mem_gb == 8 and given() == [8], full)
    over = measure(judge_of(1, lambda gb: 8.5), "judge", units[0], 8, 1, commit)
    expect("a unit that holds more than the bound is given more", over.mem_gb == 9 and given() == [8, 9], over)
    small = measure(judge_of(1, lambda gb: 0), "judge", units[0], 8, 1, commit)
    expect("a run too short to be read held something", (small.mem_gb, small.max_kb) == (1, 1), small)
    calls.clear()
    broken = refused(lambda: measure(judge_of(9, lambda gb: 1), "judge", units[0], 8, 1, commit))
    expect("a unit that does not end at the bound is no measurement", "did not end as declared" in broken, broken)
    endless = refused(lambda: measure(judge_of(1, lambda gb: gb), "judge", units[0], 8, 1, commit))
    expect("a unit that holds all it is given is given up", f"at {MOST_GB} GB" in endless, endless)
    calls.clear()

    # Red if the samples of another key, or of another number of workers, are joined to a unit's.
    again = plain._replace(mem_gb=4, samples=2, max_kb=5)
    expect("the samples of one unit are joined", joined(plain, again) == plain._replace(mem_gb=4, samples=5))
    for other in (plain._replace(key="c" * 64), plain._replace(workers=4)):
        expect("another unit's, or another number of workers', are not", joined(other, again) == again)
    expect("a unit not measured before is as it was measured", joined(None, again) == again)

    # Red if a measured unit is run though nothing asks it, or one whose key moved is not.
    rows: Measurements = {(manifest, "A/A.cfg"): plain, (manifest, "Gone/g.cfg"): plain}
    expect("the units not measured are run", asked(units, rows, False, []) == [units[1]])
    expect("a unit whose key moved is run", asked(units, {(manifest, "A/A.cfg"): again._replace(key="c" * 64)}, False, [])
           == units)
    expect("every unit is run when asked", asked(units, rows, True, []) == units)
    expect("a part named is run, unless it is measured", asked(units, rows, False, [units[1].part]) == [units[1]]
           and asked(units, rows, False, [units[0].part]) == [] and asked(units, rows, True, [units[0].part]) == [units[0]])
    expect("a part that is no unit is refused", "is part root.X" in refused(lambda: asked(units, rows, False, ["root.X"])))

    # Red if a unit that fails stops the others, is recorded, or loses what it had; if the record
    # keeps a unit the judge no longer lists; or if it does not read back.
    with tempfile.TemporaryDirectory(prefix="wz-unit-memory-") as tmp:
        out = Path(tmp) / "build" / "unit-memory.json"

        def a_fails(argv: list[str]) -> Ran:
            return Ran(1, 5) if "A/A.cfg" in argv else Ran(0, KB_OF_GB)

        said, why = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(why):
            status = take(a_fails, "judge", units, rows, units, 8, 1, commit, out)
        got = formal_units.read_memory(out.read_text(encoding="utf-8"))
        expect("a unit that fails is as the record had it, and the others are measured",
               status == 1 and got == {(manifest, "A/A.cfg"): plain,
                                       (manifest, "B/B.cfg"): Measured("b" * 64, 2, 2, KB_OF_GB, 8, commit)}, got)
        expect("and is said", "1/2 FAIL -- root.A.A.cfg" in why.getvalue() and "1 of 2 unit(s) measured" in said.getvalue(),
               (said.getvalue(), why.getvalue()))
        with contextlib.redirect_stdout(io.StringIO()):
            none = take(a_fails, "judge", units, {}, [], 8, 1, commit, out)
        expect("a run of no unit writes the record it had", none == 0
               and formal_units.read_memory(out.read_text(encoding="utf-8")) == {})

    # Red if the bound of a unit nothing measured and the memory the lane declares part: bx would
    # grant the trace checker, or a unit of a tree from before its memory was said, another.
    entries, _ = lane_decl.parse((ROOT / lane_decl.DECL_PATH).read_text(encoding="utf-8"))
    declared = {e.id: e.resources for e in entries}[formal_units.LANE]
    expect("the bound is the lane's declared memory", declared == (lane_workers(ROOT), UNMEASURED_GB), declared)
    formal_units.measurements(ROOT)
    expect("the tree's record reads", (ROOT / formal_units.MEMORY_RECORD).is_file())
    print(f"unit_memory selftest: {cases} cases pass")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
