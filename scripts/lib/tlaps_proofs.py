#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- run the TLAPS proofs of docs/formal with the prover SCE pins.

    tlaps_proofs.py [--dir DIR] [--module NAME]... [--jobs N] [--threads N] [--logs DIR] [--measure]
    tlaps_proofs.py --selftest

The prover is the TLAPS the toolchain of the SCE revision wz pins names, at the place its installer
keeps it (`~/.local/tlaps/<version>/bin/tlaps`, `[platform.linux.tools.tlaps]` of bx.toml), found by
formal_tools.py. A tlapm or a z3 on PATH is never read: another build of the prover can prove what
the pinned one fails, or fail what it proves, so a verdict is only the pinned prover's. Where it is
absent the run gives no verdict (exit 2); `bx --command tlaps-proofs` runs it on a machine that
holds it.

DIR (by default docs/formal/app-transport/proof) holds the proof modules, and its parent the
modules they extend (`-I ..`). Each module of DIR that states a THEOREM is run on its own, two
at a time with four threads each by default (the model's README says why: one run of every step
spends most of an hour in tlapm's single-threaded preprocessing, and six at once ran a 32 GB
machine out of memory); a module that states none, the base of the assumptions, is read by those
that extend it. The modules are copied into a directory of the run's own first, so tlapm's cache
and its temporary files never land in the checkout. Each module's output is kept in LOGS (a new
directory under the system's temporary one unless given), whose path is printed.

A module passes when it declares its budget (`USE SMTT("rN")`, a count of z3's work and not a
clock) and tlapm's last line says every obligation proved. --measure gives tlapm the z3 of the
pinned build, run with tlapm's own options and its statistics, as the SMT solver, and also fails
an obligation that needs more than a tenth of its module's budget, the rule the README states;
the three largest of each module are printed with the step of the module each comes from.

Exit 0: every module passes. 1: one fails. 2: no verdict (no prover, no module).

`--selftest` checks the reading of a module, of tlapm's last line and of the solver's counts, and the
copy of the sources, on literals; it runs no prover.
"""

import argparse
import concurrent.futures
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import formal_tools  # noqa: E402  (a sibling: the one supply path of the TLA+ tools)

DEFAULT_DIR = os.path.join("docs", "formal", "app-transport", "proof")
#: z3's units one unit of a budget `rN` stands for, as tlapm writes `SMTT("rN")`.
RLIMIT_UNIT = 3000000
#: The share of a module's budget one obligation may need, so a change of z3 or of the order of the
#: hypotheses has room before it fails.
MARGIN = 10
#: The options tlapm runs z3 with, given to the pinned z3 when it is the measured solver.
Z3_OPTIONS = "-smt2 -v:0 AUTO_CONFIG=false smt.MBQI=true"

THEOREM = re.compile(r"^\s*(?:THEOREM|LEMMA|PROPOSITION|COROLLARY)\b", re.M)
BUDGET = re.compile(r"^\s*USE\s+SMTT\(\s*\"r(\d+)\"\s*\)", re.M)
PROVED = re.compile(r"All (\d+) obligations? proved\.")


def proof_modules(directory, wanted=None):
    """The modules of `directory` that state a theorem, by name, sorted; `wanted` narrows them and
    names one that is not there as a ValueError."""
    found = []
    for entry in sorted(os.listdir(directory)):
        if not entry.endswith(".tla"):
            continue
        with open(os.path.join(directory, entry), "r", encoding="utf-8") as f:
            if THEOREM.search(f.read()):
                found.append(entry[:-len(".tla")])
    if not wanted:
        return found
    missing = [name for name in wanted if name not in found]
    if missing:
        raise ValueError("no module stating a theorem named %s in %s" % (", ".join(missing), directory))
    return [name for name in found if name in wanted]


def budget(text):
    """The rlimit the module's `USE SMTT("rN")` declares, or None where it declares none."""
    declared = BUDGET.search(text)
    return int(declared.group(1)) * RLIMIT_UNIT if declared else None


def verdict(output):
    """(proved, count, last line) of what tlapm printed of one module: proved only when its last
    line says that every obligation it counted is proved."""
    lines = [line.strip() for line in output.splitlines() if line.strip()]
    last = lines[-1] if lines else "(tlapm printed nothing)"
    said = PROVED.search(last)
    return (said is not None, int(said.group(1)) if said else None, last)


def counts(log):
    """The obligations the measured solver ran, as (count or None, file), from its log's lines
    `<rlimit-count> <file>`; a count is None where z3 reported none."""
    read = []
    for line in log.splitlines():
        if not line.strip():
            continue
        head, _, rest = line.partition(" ")
        if head.isdigit():
            read.append((int(head), rest.strip()))
        else:
            read.append((None, line.strip()))
    return read


def copy_sources(directory, work):
    """Copy the modules of `directory` and of its parent into `work`, as they stand there; the
    copy of `directory` is returned."""
    parent = os.path.dirname(os.path.abspath(directory))
    proof = os.path.join(work, os.path.basename(os.path.abspath(directory)))
    os.makedirs(proof)
    for source, target in ((parent, work), (directory, proof)):
        for entry in os.listdir(source):
            if entry.endswith(".tla"):
                shutil.copyfile(os.path.join(source, entry), os.path.join(target, entry))
    return proof


SOLVER = """#!/bin/sh
out=$(%(z3)s %(options)s -st "$1")
echo "$(printf '%%s\\n' "$out" | grep -o 'rlimit-count *[0-9]*' | grep -o '[0-9]*$') $1" >>"$2"
printf '%%s\\n' "$out" | head -1
"""


def step_of(path):
    """The line of the obligation's file that names the step it comes from."""
    try:
        with open(path, "r", encoding="utf-8", errors="replace") as f:
            for line in f:
                if "Generated from" in line:
                    return line.strip().lstrip(";").strip()
    except OSError:
        pass
    return path


def prove(tool, proof, name, args, logs, solver):
    """Run tlapm on one module; its findings, as lines, and whether it passes."""
    with open(os.path.join(proof, name + ".tla"), "r", encoding="utf-8") as f:
        limit = budget(f.read())
    if limit is None:
        return False, ["FAIL %s: declares no budget (USE SMTT(\"rN\"))" % name]
    cmd = [tool, "-I", "..", "--method", "smt", "--threads", str(args.threads)]
    measured = os.path.join(proof, name + ".rlimit")
    if solver:
        cmd += ["--nofp", "--debug", "tempfiles", "--solver",
                "%s \"$file\" %s" % (shlex.quote(solver), shlex.quote(measured))]
    log = os.path.join(logs, name + ".log")
    with open(log, "w", encoding="utf-8") as out:
        subprocess.run(cmd + [name + ".tla"], cwd=proof, stdout=out, stderr=subprocess.STDOUT,
                       stdin=subprocess.DEVNULL, check=False)
    with open(log, "r", encoding="utf-8", errors="replace") as f:
        proved, count, last = verdict(f.read())
    found = [("PASS %s: %d obligations" % (name, count)) if proved
             else ("FAIL %s: %s (%s)" % (name, last, log))]
    passes = proved
    if solver:
        try:
            with open(measured, "r", encoding="utf-8") as f:
                read = counts(f.read())
        except OSError:
            read = []
        if not read:
            found.append("FAIL %s: the measured solver ran no obligation" % name)
            passes = False
        for units, path in read:
            where = path if os.path.isabs(path) else os.path.join(proof, path)
            if units is None:
                found.append("FAIL %s: z3 reported no count for %s" % (name, step_of(where)))
                passes = False
            elif units * MARGIN > limit:
                found.append("FAIL %s: %d of the budget %d, over a tenth: %s"
                             % (name, units, limit, step_of(where)))
                passes = False
        largest = sorted((r for r in read if r[0] is not None), key=lambda r: r[0], reverse=True)[:3]
        for units, path in largest:
            where = path if os.path.isabs(path) else os.path.join(proof, path)
            found.append("  %s: %d %s" % (name, units, step_of(where)))
    return passes, found


def run(args):
    try:
        tool, z3 = formal_tools.find_tlaps()
    except formal_tools.Missing as e:
        print("tlaps_proofs: no verdict: %s" % e, file=sys.stderr)
        return 2
    directory = os.path.join(REPO, args.dir) if not os.path.isabs(args.dir) else args.dir
    try:
        names = proof_modules(directory, args.module)
    except (OSError, ValueError) as e:
        print("tlaps_proofs: no verdict: %s" % e, file=sys.stderr)
        return 2
    if not names:
        print("tlaps_proofs: no verdict: no module of %s states a theorem" % directory, file=sys.stderr)
        return 2
    logs = args.logs or tempfile.mkdtemp(prefix="wz-tlaps-logs-")
    os.makedirs(logs, exist_ok=True)
    print("tlaps_proofs: %s on %d module(s) of %s; logs in %s" % (tool, len(names), directory, logs))
    work = tempfile.mkdtemp(prefix="wz-tlaps-work-")
    try:
        proof = copy_sources(directory, work)
        solver = None
        if args.measure:
            solver = os.path.join(work, "solver")
            with open(solver, "w", encoding="utf-8") as f:
                f.write(SOLVER % {"z3": shlex.quote(z3), "options": Z3_OPTIONS})
            os.chmod(solver, 0o755)
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
            done = list(pool.map(lambda name: prove(tool, proof, name, args, logs, solver), names))
    finally:
        shutil.rmtree(work, ignore_errors=True)
    failed = 0
    for passes, found in done:
        for line in found:
            print(line)
        failed += 0 if passes else 1
    print("tlaps_proofs: %d of %d module(s) pass" % (len(names) - failed, len(names)))
    return 1 if failed else 0


def _selftest_reading():
    fails = []
    # Red if the budget is read from anything but the module's own USE SMTT("rN").
    if budget('EXTENDS M\n\nUSE SMTT("r10")\n') != 30000000:
        fails.append("USE SMTT(\"r10\") is not a budget of 30,000,000")
    if budget('EXTENDS M\n\\* USE SMTT("r10")\nUSE SMT\n') is not None:
        fails.append("a module that declares no budget is given one")
    # Red if a run that failed an obligation, or printed nothing, is read as proved.
    cases = (
        ("[INFO]: All 57 obligations proved.\n", (True, 57)),
        ("[INFO]: All 1 obligation proved.\n\n", (True, 1)),
        ("[INFO]: All 57 obligations proved.\n[ERROR]: 2/57 obligations failed.\n", (False, None)),
        ("[ERROR]: Could not parse module\n", (False, None)),
        ("", (False, None)),
    )
    for output, want in cases:
        got = verdict(output)[:2]
        if got != want:
            fails.append("tlapm printing %r is read as %r, not %r" % (output, got, want))
    # Red if an obligation z3 gave no count for is dropped, or a count is misread.
    read = counts("120 a/1.smt\n\n 7 b/2.smt\n3000001 c/3.smt\n")
    if read != [(120, "a/1.smt"), (None, "7 b/2.smt"), (3000001, "c/3.smt")]:
        fails.append("the solver's log is read as %r" % (read,))
    return fails


def _selftest_files(work):
    fails = []
    model = os.path.join(work, "model")
    proof = os.path.join(model, "proof")
    os.makedirs(proof)
    texts = {
        os.path.join(model, "M.tla"): "---- MODULE M ----\n====\n",
        os.path.join(model, "M.cfg"): "INIT Init\n",
        os.path.join(proof, "Base.tla"): "---- MODULE Base ----\nASSUME A == TRUE\n====\n",
        os.path.join(proof, "Step.tla"): "---- MODULE Step ----\nTHEOREM T == TRUE\n====\n",
        os.path.join(proof, "Lemma.tla"): "---- MODULE Lemma ----\n  LEMMA L == TRUE\n====\n",
        os.path.join(proof, "notes.txt"): "THEOREM\n",
    }
    for path, text in texts.items():
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
    # Red if the base, which states no theorem, is run on its own, or a module that does is left out.
    if proof_modules(proof) != ["Lemma", "Step"]:
        fails.append("the modules run are %r" % (proof_modules(proof),))
    if proof_modules(proof, ["Step"]) != ["Step"]:
        fails.append("a module named is not the one run")
    for wanted in (["Base"], ["Absent"]):
        try:
            proof_modules(proof, wanted)
            fails.append("a module named %r that states no theorem is run" % wanted)
        except ValueError:
            pass
    # Red if the copy misses a module the proofs extend or carries anything but modules.
    copy = os.path.join(work, "copy")
    os.makedirs(copy)
    copied = copy_sources(proof, copy)
    held = sorted(os.listdir(copy)), sorted(os.listdir(copied))
    if held != (["M.tla", "proof"], ["Base.tla", "Lemma.tla", "Step.tla"]):
        fails.append("the copy holds %r" % (held,))
    return fails


def selftest():
    fails = _selftest_reading()
    work = tempfile.mkdtemp(prefix="wz-tlaps-proofs-")
    try:
        fails += _selftest_files(work)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    if not os.path.isdir(os.path.join(REPO, DEFAULT_DIR)):
        fails.append("no proofs at %s" % DEFAULT_DIR)
    for f in fails:
        print("FAIL %s" % f)
    print("tlaps_proofs selftest: %d failure(s)" % len(fails))
    return 1 if fails else 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--dir", default=DEFAULT_DIR)
    ap.add_argument("--module", action="append")
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--logs")
    ap.add_argument("--measure", action="store_true")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.jobs < 1 or args.threads < 1:
        ap.error("--jobs and --threads are at least 1")
    return run(args)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
