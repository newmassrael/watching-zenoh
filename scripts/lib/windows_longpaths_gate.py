#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4796 (no register item) -- every hosted job that may run on Windows lets git write long paths
before it checks out.

Git for Windows keeps the 260-character path limit unless `core.longpaths` is set, and the SCE
submodule holds file names past it (docs/adr/0170-... of SCE is 214 characters), so a checkout with
submodules on a Windows runner fails before the job does anything. Round 4796 added the step
`git config --system core.longpaths true` to every Windows job that existed then; a job written
later without it went red on every run (the pinned-library package job of platform.yml, and the
release's Windows packages), and nothing refused it. This gate holds the rule for every job.

    windows_longpaths_gate.py --check      every workflow under .github/workflows
    windows_longpaths_gate.py --selftest   each rule on workflows made here

A job may run on Windows when its `runs-on` names windows, or when `runs-on` is an expression
and the job's own text names a Windows runner image (a matrix row). Such a job that checks out
(`actions/checkout`) must run the longpaths step before its first checkout. A text read of the
workflow files, no YAML library: the job blocks are the two-space keys under `jobs:`, as the
other workflow gates of this tree read them.
"""

from __future__ import annotations

import pathlib
import re
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github" / "workflows"
STEP = "git config --system core.longpaths true"

JOB_KEY = re.compile(r"^  ([A-Za-z_][A-Za-z0-9_-]*):\s*(?:#.*)?$")
RUNS_ON = re.compile(r"^    runs-on:\s*(.*)$")
WINDOWS_IMAGE = re.compile(r"\bwindows-(?:latest|\d{4}|11-arm)\b")
CHECKOUT = re.compile(r"^\s*(?:-\s+)?uses:\s*actions/checkout@")


def jobs_of(text: str) -> dict[str, list[tuple[int, str]]]:
    """Each job's lines (1-based number, text), by its key under `jobs:`."""
    lines = text.splitlines()
    start = next((i for i, line in enumerate(lines) if line.rstrip() == "jobs:"), None)
    if start is None:
        return {}
    jobs: dict[str, list[tuple[int, str]]] = {}
    current = None
    for index in range(start + 1, len(lines)):
        line = lines[index]
        if line and not line.startswith((" ", "#")):
            break
        match = JOB_KEY.match(line)
        if match:
            current = match.group(1)
            jobs[current] = []
        elif current is not None:
            jobs[current].append((index + 1, line))
    return jobs


def may_run_on_windows(body: list[tuple[int, str]]) -> bool:
    runs_on = [m.group(1) for _, line in body if (m := RUNS_ON.match(line))]
    if not runs_on:
        return False
    if "windows" in runs_on[0].lower():
        return True
    return "${{" in runs_on[0] and any(WINDOWS_IMAGE.search(line.lower()) for _, line in body)


def findings_of(name: str, text: str) -> list[str]:
    out = []
    for job, body in jobs_of(text).items():
        if not may_run_on_windows(body):
            continue
        checkouts = [number for number, line in body if CHECKOUT.match(line)]
        if not checkouts:
            continue
        steps = [number for number, line in body if STEP in line and not line.lstrip().startswith("#")]
        if not steps or min(steps) > checkouts[0]:
            out.append(f"{name}: job {job} may run on Windows and checks out at line {checkouts[0]} "
                       f"before any step runs `{STEP}`")
    return out


def scan(directory: pathlib.Path) -> tuple[list[str], int]:
    """The findings of every workflow in `directory`, and how many jobs may run on Windows. No such
    job at all means the reader no longer reads this tree's workflows, which is a finding too."""
    findings, judged = [], 0
    for path in sorted(directory.glob("*.yml")):
        text = path.read_text(encoding="utf-8")
        judged += sum(1 for body in jobs_of(text).values() if may_run_on_windows(body))
        findings += findings_of(path.name, text)
    if judged == 0:
        findings.append("no job of any workflow may run on Windows; the reader is broken")
    return findings, judged


def check() -> int:
    findings, judged = scan(WORKFLOWS)
    for line in findings:
        print(f"windows-longpaths: FAIL {line}")
    if findings:
        return 1
    print(f"windows-longpaths: OK -- {judged} job(s) may run on Windows, each lets git write long "
          "paths before it checks out")
    return 0


STEP_LINES = f"""      - name: Let git write paths longer than 260 characters
        if: runner.os == 'Windows'
        shell: bash
        run: {STEP}
"""
CHECKOUT_LINES = """      - name: Checkout (with submodules)
        uses: actions/checkout@v4
        with:
          submodules: recursive
"""


def workflow(job: str, runs_on: str, steps: str, extra: str = "") -> str:
    return f"on: push\njobs:\n  {job}:\n    runs-on: {runs_on}\n{extra}    steps:\n{steps}"


def selftest() -> int:
    failures = []

    def expect(label: str, ok: bool) -> None:
        if not ok:
            failures.append(label)

    expect("a Windows job with the step first passes",
           not findings_of("w", workflow("a", "windows-latest", STEP_LINES + CHECKOUT_LINES)))
    expect("a Windows job with no step is refused",
           bool(findings_of("w", workflow("a", "windows-latest", CHECKOUT_LINES))))
    expect("a Windows job with the step after its checkout is refused",
           bool(findings_of("w", workflow("a", "windows-latest", CHECKOUT_LINES + STEP_LINES))))
    expect("a step only in a comment is no step",
           bool(findings_of("w", workflow("a", "windows-latest",
                                          f"      # {STEP}\n" + CHECKOUT_LINES))))
    matrix = "    strategy:\n      matrix:\n        os: [ubuntu-latest, windows-latest]\n"
    expect("a matrix row on Windows makes the job a Windows job",
           bool(findings_of("w", workflow("m", "${{ matrix.os }}", CHECKOUT_LINES, matrix))))
    expect("a Linux job needs no step",
           not findings_of("w", workflow("l", "ubuntu-latest", CHECKOUT_LINES)))
    expect("a Windows job that checks nothing out needs no step",
           not findings_of("w", workflow("n", "windows-latest", "      - run: echo\n")))
    two = ("on: push\njobs:\n  a:\n    runs-on: windows-latest\n    steps:\n" + STEP_LINES
           + CHECKOUT_LINES + "  b:\n    runs-on: windows-latest\n    steps:\n" + CHECKOUT_LINES)
    expect("the step of one job does not cover the next",
           [f.split()[2] for f in findings_of("w", two)] == ["b"])
    with tempfile.TemporaryDirectory() as tmp:
        found, judged = scan(pathlib.Path(tmp))
        expect("a tree with no Windows job is refused as a broken reader",
               judged == 0 and any("reader is broken" in line for line in found))
    for label in failures:
        print(f"windows-longpaths selftest: FAIL {label}")
    if failures:
        return 1
    print("windows-longpaths selftest: PASS")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--check"]:
        return check()
    if argv == ["--selftest"]:
        return selftest()
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
