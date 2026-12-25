#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""One lane run under strace for the night's audit, and its trace handed to the judge.

A night runs again a share of the units whose key holds a pass (docs/design/hosted-verdict-flow.md,
2.7). Those runs are the ones traced, so the audit runs no lane that would not have run:
"scripts/run-ci.sh" starts this in its own place for a unit the plan names (WZ_TRACED_UNITS), and
the judge ("lane_input_closure.py --strace") names each tracked file the lane read and its key does
not hold.

    python3 -I scripts/lib/traced_lane.py --lane <lane> -- <command>...
    python3 -I scripts/lib/traced_lane.py --selftest

The exit status is the command's, and the judge's 1 where the command passed and read outside its
key. The plan names the judge ("judge" of WZ_TRACED_UNITS) and this names it nowhere: the dispatch
script names this file for every lane, so what this names is in every lane's key, and the judge
reads the key.

## A unit that was not measured

Its verdict is then the one it has without a tracer, and a "::warning" and the job's summary name
the unit and why, so none is taken for measured. The reasons: UNTRACED lists the lane; this machine
has no strace and none could be installed; the command failed under the tracer (it runs again
without one, and that verdict stands: a tracer takes time, and the rights of a set-user-ID program,
that the lane has on every other night); the judge gave no verdict.

## What a trace does not show

Cargo opens no source of a crate it finds built, so a lane on a restored cache reads fewer files
than its verdict rests on. Every verdict says so: a clean trace is no proof that the key is whole.

## The tracer

"--seccomp-bpf" stops the lane only at the calls that are traced. It sets no_new_privs, so a sudo of
the lane is refused. A process the lane leaves behind would hold the tracer open: the lane's end is
read from the lane, and what is left after GRACE seconds ends with the tracer, and is said.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Callable

#: The lanes no tracer can run, each with why. A lane is added only for a cause of its own: one that
#: merely fails under the tracer is named by the run that found it.
UNTRACED = {
    "C1st": "it runs programs under strace itself, and a traced process takes no second tracer",
}
#: What the plan tells a job: {"judge": <script>, "units": [<unit id>...]}.
ENV = "WZ_TRACED_UNITS"
#: The value of the job's matrix, or unset for a job with none.
ROW = "WZ_TRACED_ROW"
#: "-I2" lets the tracer be told to end: with "-o" it otherwise blocks every signal that would.
STRACE = ("strace", "-I2", "--seccomp-bpf", "-ff", "-y", "-qq", "-e", "trace=execve,open,openat,openat2",
          "-e", "signal=none")
#: Seconds what a lane leaves behind has to end by itself.
GRACE = 5.0
CACHE_LIMIT = ("cargo opens no source of a crate it finds built, so an input a warm cache hid is not in this "
               "trace: a clean trace is no proof that the key is whole")
#: Runs a command and writes its exit status to a descriptor the command itself does not hold.
_WRAP = 'fd="$1"; shift; ( eval "exec $fd>&-"; exec "$@" ); eval "echo $? >&$fd"'


def drawn(told: str, job: str, lane: str, row: str | None) -> tuple[str, str] | None:
    """(the unit's id, the judge's script) when the plan drew the unit this run is, else None. What
    does not read as the plan writes it draws nothing."""
    try:
        doc = json.loads(told or "{}")
        judge, units = doc.get("judge"), doc.get("units")
    except (ValueError, AttributeError):
        return None
    unit = f"{job}/{lane}" + (f"/{row}" if row else "")
    return (unit, judge) if isinstance(judge, str) and isinstance(units, list) and unit in units else None


def trace(command: list[str], out: Path, env: dict[str, str]) -> tuple[int | None, bool]:
    """(the command's exit status, whether it left a process behind) of a run whose trace is one
    file a process in "out"; None where the tracer ended before the command said its status."""
    read, write = os.pipe()
    try:
        tracer = subprocess.Popen([*STRACE, "-o", str(out / "t"), "bash", "-c", _WRAP, "bash", str(write), *command],
                                  env=env, pass_fds=(write,))
    finally:
        os.close(write)
    with os.fdopen(read) as said:
        status = said.readline().strip()
    try:
        tracer.wait(timeout=GRACE)
        left = False
    except subprocess.TimeoutExpired:
        left = True
        tracer.send_signal(signal.SIGTERM)
        tracer.wait()
    return (int(status) if status.isdigit() else None), left


def not_measured(unit: str, why: str, summary: str | None) -> None:
    line = f"{unit} was drawn for the audit and its reads were NOT MEASURED: {why}"
    print(f"::warning title=reads not measured::{line}", flush=True)
    if summary:
        with open(summary, "a", encoding="utf-8") as fh:
            fh.write(f"- {line}\n")


def install() -> bool:
    """Whether strace is here, after installing it on a hosted runner that lacks it."""
    if shutil.which("strace") is None and os.environ.get("GITHUB_ACTIONS") == "true":
        subprocess.call(["bash", "scripts/lib/apt-install.sh", "strace"])
    return shutil.which("strace") is not None


def run(unit: str, lane: str, judge: list[str], command: list[str], env: dict[str, str],
        have_strace: Callable[[], bool] = install, untraced: dict[str, str] | None = None) -> int:
    """The verdict of one drawn unit (see the module docstring)."""
    summary = env.get("GITHUB_STEP_SUMMARY")
    env = {k: v for k, v in env.items() if k != ENV}
    why = (UNTRACED if untraced is None else untraced).get(lane)
    if why is None and not have_strace():
        why = "this machine has no strace, and none could be installed"
    if why is not None:
        not_measured(unit, why, summary)
        return subprocess.call(command, env=env)
    with tempfile.TemporaryDirectory(prefix="wz-traced-lane-") as tmp:
        status, left = trace(command, Path(tmp), env)
        if left:
            print(f"traced_lane: {unit} left a process behind, which ended with the tracer", flush=True)
        if status != 0:
            said = "the tracer ended before it did" if status is None else f"it exited {status} under the tracer"
            not_measured(unit, f"{said}; it runs again without one, and that verdict stands", summary)
            return subprocess.call(command, env=env)
        judged = subprocess.call([*judge, "--lane", lane, "--strace", tmp], env=env)
    print(f"traced_lane: {unit}: {CACHE_LIMIT}", flush=True)
    if judged not in (0, 1):
        not_measured(unit, f"it passed, and the judge gave no verdict (exit {judged})", summary)
        return 0
    return judged


def running(pid: str) -> bool:
    """Whether a process runs: one that ended and that no parent has read yet does not."""
    try:
        return Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[0] not in "ZX"
    except FileNotFoundError:
        return False


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"traced_lane selftest: {name} FAILED {detail}")
        cases += 1

    told = json.dumps({"judge": "j.py", "units": ["a/L", "b/M/1"]})
    expect("a unit the plan drew is drawn", drawn(told, "a", "L", None) == ("a/L", "j.py"))
    # Red if one shard's draw traces its siblings.
    expect("the shard that was drawn is, and no other",
           drawn(told, "b", "M", "1") == ("b/M/1", "j.py") and drawn(told, "b", "M", "0") is None)
    expect("another job's run of the lane is not drawn", drawn(told, "c", "L", None) is None)
    expect("a text the plan does not write draws nothing",
           [drawn(t, "a", "L", None) for t in ("", "{}", "[]", "x", '{"units": ["a/L"]}')] == [None] * 5)

    if shutil.which("strace") is None:
        print(f"traced_lane selftest: {cases} cases pass; NO STRACE HERE, so no run was traced", file=sys.stderr)
        return 2
    with tempfile.TemporaryDirectory(prefix="wz-traced-selftest-") as tmp:
        root = Path(tmp)
        (root / "read-me").write_text("kept\n")
        summary = root / "summary"
        env = {**os.environ, "GITHUB_STEP_SUMMARY": str(summary), ENV: told}
        judge_seen = root / "judged"
        judge = root / "judge.sh"

        def verdict(script: str, judged: int = 0, lane: str = "L", have: bool = True) -> tuple[int, str]:
            """The verdict of "script" as a lane whose judge exits "judged", and what the summary says."""
            judge.write_text(f'cat "$4"/* > "{judge_seen}"\nexit {judged}\n')
            judge_seen.unlink(missing_ok=True)
            summary.write_text("")
            got = run("a/L", lane, ["sh", str(judge)], ["sh", "-c", script], env, lambda: have, {"U": "why it cannot"})
            return got, summary.read_text()

        reads = f'cat "{root}/read-me" > /dev/null'
        got, said = verdict(reads)
        # Red if the judge is handed no trace, or a trace without what the lane read.
        expect("a lane that passes is judged on what it read",
               (got, said) == (0, "") and str(root / "read-me") in judge_seen.read_text(), (got, said))
        got, said = verdict(reads, judged=1)
        expect("a read outside the key fails the unit", (got, said) == (1, ""), (got, said))
        got, said = verdict(reads, judged=2)
        # Red if a judge that could not judge fails the lane, or passes for a measurement.
        expect("a judge with no verdict leaves the lane's, and the unit is named",
               got == 0 and "a/L" in said and "NOT MEASURED" in said and "exit 2" in said, (got, said))
        got, said = verdict("exit 7")
        expect("a lane that fails with and without the tracer fails with its status, and is named",
               got == 7 and "exited 7 under the tracer" in said and not judge_seen.exists(), (got, said))
        got, said = verdict("grep -q 'NoNewPrivs:.1' /proc/self/status && exit 9; exit 0")
        # Red if what only the tracer breaks fails the lane, or is not said.
        expect("a lane only the tracer fails passes unmeasured",
               got == 0 and "exited 9 under the tracer" in said, (got, said))
        got, said = verdict(f'test -z "${ENV}"')
        expect("a lane does not see the plan's draw, so a lane it runs is not traced again", (got, said) == (0, ""), said)
        for lane, have, words in (("U", True, "why it cannot"), ("L", False, "no strace")):
            got, said = verdict("exit 3", lane=lane, have=have)
            expect(f"an unmeasured unit has its own verdict and its reason ({words})",
                   got == 3 and words in said and not judge_seen.exists(), (got, said))

        pid = root / "pid"
        out = root / "trace"
        out.mkdir()
        started = time.monotonic()
        status, left = trace(["sh", "-c", f'sleep 120 & echo $! > "{pid}"'], out, env)
        took = time.monotonic() - started
        # Red when the tracer is waited for as long as what the lane left behind runs, or leaves it.
        expect("a lane that leaves a process behind ends when it does, it is said, and nothing is left",
               (status, left) == (0, True) and took < 60 and not running(pid.read_text().strip()),
               (status, left, took))
    print(f"traced_lane selftest: {cases} cases pass")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="one lane run under strace for the night's audit")
    ap.add_argument("--lane")
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("command", nargs="*")
    args = ap.parse_args()
    if args.selftest:
        return selftest()
    if not args.lane or not args.command:
        ap.error("give --lane and the command after --")
    found = drawn(os.environ.get(ENV, ""), os.environ.get("GITHUB_JOB", ""), args.lane, os.environ.get(ROW))
    if found is None:
        env = {k: v for k, v in os.environ.items() if k != ENV}
        return subprocess.call(args.command, env=env)
    unit, judge = found
    return run(unit, args.lane, [sys.executable, "-I", judge], args.command, dict(os.environ))


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
