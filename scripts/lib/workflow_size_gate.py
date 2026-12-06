#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<round> (no register item) -- no workflow file grows to the size at which GitHub stops starting
its runs.

GitHub Actions starts no run of a workflow file larger than 500 KB: "Each workflow file in the
.github/workflows directory must be 500 KB or smaller to trigger a run"
(https://docs.github.com/en/actions/reference/limits, "Workflow file size"). The refusal is quiet:
a push creates a run with no jobs whose only word is "workflow file issue", and every push after it
does the same, so the hosted verdict of every lane in the file is gone with nothing red to read.
ci.yml crossed the limit that way (a run of it at 510,000 bytes started, one at 517,361 bytes did
not, so the 500 KB is 512,000 bytes), and its once-a-night lanes moved to nightly.yml to bring it
back under. Nothing measured the size before, so the file grew to it one job at a time.

    workflow_size_gate.py --check      every workflow file under .github/workflows
    workflow_size_gate.py --selftest   each rule on sizes made here

A workflow file (`*.yml` or `*.yaml` directly under .github/workflows) larger than CEILING bytes
fails. CEILING stays below the limit by a margin a few jobs fill, so the gate turns red while every
run still starts, and the file can be split (a second workflow, a reusable workflow or a composite
action, as GitHub's text advises) before a push loses its verdicts. No workflow file at all fails
too: a gate that reads nothing judges nothing.
"""

from __future__ import annotations

import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github" / "workflows"

#: GitHub's 500 KB, in the bytes the runs above measured it at.
LIMIT = 512_000
#: The largest size this gate passes: about 30 KB, a few jobs of ci.yml, under LIMIT.
CEILING = 480_000


def judge(sizes: dict[str, int]) -> list[str]:
    """The problems of a set of workflow files, by name, with their sizes in bytes."""
    if not sizes:
        return ["no workflow file under .github/workflows: the gate has nothing to judge"]
    problems = []
    for name in sorted(sizes):
        size = sizes[name]
        if size > CEILING:
            past = "past GitHub's limit, so no run of it starts" if size > LIMIT else (
                f"{LIMIT - size:,} bytes under GitHub's limit of {LIMIT:,}")
            problems.append(
                f"{name} is {size:,} bytes, over the ceiling of {CEILING:,} ({past}); move jobs "
                "to another workflow, a reusable workflow or a composite action")
    return problems


def workflow_sizes(root: pathlib.Path) -> dict[str, int]:
    """Each workflow file directly under `root`, by name, with its size in bytes."""
    if not root.is_dir():
        return {}
    return {p.name: p.stat().st_size for p in root.iterdir()
            if p.is_file() and p.suffix in (".yml", ".yaml")}


def check() -> int:
    sizes = workflow_sizes(WORKFLOWS)
    problems = judge(sizes)
    for problem in problems:
        print(f"FAIL workflow_size_gate: {problem}")
    if problems:
        return 1
    largest = max(sizes, key=lambda name: sizes[name])
    print(f"OK workflow_size_gate: {len(sizes)} workflow files, each at most {CEILING:,} bytes; "
          f"the largest is {largest} at {sizes[largest]:,}")
    return 0


def selftest() -> int:
    cases = [
        ("every file under the ceiling", {"ci.yml": 431_179, "nightly.yml": 93_000}, []),
        ("a file at the ceiling exactly", {"ci.yml": CEILING}, []),
        ("a file one byte over the ceiling", {"ci.yml": CEILING + 1, "fuzz.yml": 10_000},
         ["ci.yml is 480,001 bytes, over the ceiling"]),
        ("a file past GitHub's limit", {"ci.yml": 517_361},
         ["ci.yml is 517,361 bytes", "no run of it starts"]),
        ("each file over the ceiling is named", {"a.yml": 490_000, "b.yaml": 500_000},
         ["a.yml is 490,000 bytes", "b.yaml is 500,000 bytes"]),
        ("no workflow file", {}, ["nothing to judge"]),
    ]
    failed = 0
    for name, sizes, needles in cases:
        problems = judge(sizes)
        text = "\n".join(problems)
        ok = bool(problems) == bool(needles) and all(n in text for n in needles)
        if not ok:
            failed += 1
            print(f"FAIL workflow_size_gate selftest: {name}: got {problems!r}")
    if CEILING >= LIMIT:
        failed += 1
        print(f"FAIL workflow_size_gate selftest: CEILING {CEILING} is not under LIMIT {LIMIT}")
    if failed:
        return 1
    print(f"OK workflow_size_gate selftest: {len(cases)} cases")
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
