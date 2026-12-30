#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- one lane run under strace for the night's audit, and its trace handed to the judge.

A night runs again a share of the units whose key holds a pass (docs/design/hosted-verdict-flow.md,
2.7). Those runs are the ones traced, so the audit runs no lane that would not have run:
"scripts/run-ci.sh" starts this in its own place for a unit the plan names (WZ_TRACED_UNITS), and
the judge ("lane_input_closure.py --strace") names each tracked file the lane read and its key does
not hold.

    python3 -I scripts/lib/traced_lane.py --lane <lane> -- <command>...
    python3 -I scripts/lib/traced_lane.py --probe       what the tracer itself does, on this machine
    python3 -I scripts/lib/traced_lane.py --selftest    every verdict, over runs of its own words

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
read from the lane, and what is left after GRACE seconds is said, and is ended before the trace is
read. The tracer's own end does not end it: the kernel hands this process the orphans, and each is
ended and its end read here, by the one body that does it ("leg_tree.py").
"""

from __future__ import annotations

import argparse
import contextlib
import io
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Callable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import leg_tree  # noqa: E402  (a sibling: the one body that ends what a command leaves)
import tool_memory  # noqa: E402  (a sibling: the budget this holds itself to)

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


def trace(command: list[str], out: Path, env: dict[str, str],
          by: tuple[str, ...] = STRACE) -> tuple[int | None, bool]:
    """(the command's exit status, whether it left a process behind) of a run whose trace is one
    file a process in "out"; None where the tracer ended before the command said its status. No
    process of the run stands when this returns, so nothing writes the trace that is read next."""
    leg_tree.adopt()
    read, write = os.pipe()
    try:
        tracer = subprocess.Popen([*by, "-o", str(out / "t"), "bash", "-c", _WRAP, "bash", str(write), *command],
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
    left = bool(leg_tree.end_left()) or left
    return (int(status) if status.isdigit() else None), left


def not_measured(unit: str, why: str, summary: str | None) -> None:
    line = f"{unit} was drawn for the audit and its reads were NOT MEASURED: {why}"
    print(f"::warning title=reads not measured::{line}", flush=True)
    if summary:
        with open(summary, "a", encoding="utf-8") as fh:
            fh.write(f"- {line}\n")


class Host(NamedTuple):
    """What a drawn unit's run asks of its machine."""
    #: whether strace is here
    tracer: Callable[[], bool]
    #: a command's run under the tracer (`trace`)
    under: Callable[[list[str], Path, dict[str, str]], tuple[int | None, bool]]
    #: a command's run, and its exit status
    alone: Callable[[list[str], dict[str, str]], int]


def call(command: list[str], env: dict[str, str]) -> int:
    return subprocess.call(command, env=env)


def install() -> bool:
    """Whether strace is here, after installing it on a hosted runner that lacks it."""
    if shutil.which("strace") is None and os.environ.get("GITHUB_ACTIONS") == "true":
        subprocess.call(["bash", "scripts/lib/apt-install.sh", "strace"])
    return shutil.which("strace") is not None


def run(unit: str, lane: str, judge: list[str], command: list[str], env: dict[str, str], host: Host) -> int:
    """The verdict of one drawn unit (see the module docstring)."""
    summary = env.get("GITHUB_STEP_SUMMARY")
    env = {k: v for k, v in env.items() if k != ENV}
    why = UNTRACED.get(lane)
    if why is None and not host.tracer():
        why = "this machine has no strace, and none could be installed"
    if why is not None:
        not_measured(unit, why, summary)
        return host.alone(command, env)
    with tempfile.TemporaryDirectory(prefix="wz-traced-lane-") as tmp:
        status, left = host.under(command, Path(tmp), env)
        if left:
            print(f"traced_lane: {unit} left a process behind, which was ended with it", flush=True)
        if status != 0:
            said = "the tracer ended before it did" if status is None else f"it exited {status} under the tracer"
            not_measured(unit, f"{said}; it runs again without one, and that verdict stands", summary)
            return host.alone(command, env)
        judged = host.alone([*judge, "--lane", lane, "--strace", tmp], env)
    print(f"traced_lane: {unit}: {CACHE_LIMIT}", flush=True)
    if judged not in (0, 1):
        not_measured(unit, f"it passed, and the judge gave no verdict (exit {judged})", summary)
        return 0
    return judged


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

    with tempfile.TemporaryDirectory(prefix="wz-traced-selftest-") as tmp:
        summary = Path(tmp) / "summary"
        env = {"GITHUB_STEP_SUMMARY": str(summary), ENV: told}

        def verdict(status: int | None = 0, judged: int = 0, alone: int = 0, lane: str = "L", have: bool = True,
                    left: bool = False) -> tuple[int, str, list[str]]:
            """The verdict of a lane that ends "status" under the tracer and "alone" without one, whose judge
            exits "judged"; what the summary says; and each thing the machine was asked, in order."""
            asked: list[str] = []

            def traced(command: list[str], out: Path, given: dict[str, str]) -> tuple[int | None, bool]:
                (out / "t.1").write_text("what it opened")
                asked.append(f"traced {' '.join(command)}{' told' if ENV in given else ''}")
                return status, left

            def called(command: list[str], given: dict[str, str]) -> int:
                if command[0] != "judge":
                    asked.append(f"ran {' '.join(command)}{' told' if ENV in given else ''}")
                    return alone
                asked.append(f"judged {command[2]} on {(Path(command[4]) / 't.1').read_text()}")
                return judged
            summary.write_text("")
            with contextlib.redirect_stdout(io.StringIO()) as said:
                got = run("a/L", lane, ["judge"], ["it"], env, Host(lambda: have, traced, called))
            return got, summary.read_text() + (said.getvalue() if left else ""), asked

        # Red if the judge is handed no trace, or if a lane sees the plan's draw and traces one it runs.
        expect("a lane that passes is judged on what it opened, and runs once",
               verdict() == (0, "", ["traced it", "judged L on what it opened"]), verdict())
        expect("a read outside the key fails the unit", verdict(judged=1)[:2] == (1, ""), verdict(judged=1))
        got, said, _ = verdict(judged=2)
        # Red if a judge that could not judge fails the lane, or passes for a measurement.
        expect("a judge with no verdict leaves the lane's, and the unit is named",
               got == 0 and "a/L" in said and "NOT MEASURED" in said and "exit 2" in said, (got, said))
        got, said, asked = verdict(status=7, alone=7)
        expect("a lane that fails with and without the tracer fails with its status, unjudged, and is named",
               got == 7 and "exited 7 under the tracer" in said and asked == ["traced it", "ran it"], (got, said, asked))
        got, said, asked = verdict(status=9)
        # Red if what only the tracer breaks fails the lane, or is not said.
        expect("a lane only the tracer fails passes unmeasured",
               got == 0 and "exited 9 under the tracer" in said and asked == ["traced it", "ran it"], (got, said, asked))
        got, said, _ = verdict(status=None, alone=3)
        expect("a tracer that ends before the lane says its status leaves the lane's own run",
               got == 3 and "the tracer ended before it did" in said, (got, said))
        expect("a process the lane left behind is said", "left a process behind" in verdict(left=True)[1])
        for lane, have, words in (("C1st", True, "takes no second tracer"), ("L", False, "no strace")):
            got, said, asked = verdict(alone=3, lane=lane, have=have)
            expect(f"an unmeasured unit has its own verdict and its reason ({words})",
                   got == 3 and words in said and asked == ["ran it"], (got, said, asked))
    print(f"traced_lane selftest: {cases} cases pass")
    return 0


def probe() -> int:
    """Whether the tracer does here what `trace` says of it; 1 names what it does not, and 2 a machine
    with none."""
    if shutil.which("strace") is None:
        print("traced_lane probe: this machine has no strace, so nothing was traced", file=sys.stderr)
        return 2
    bad: list[str] = []
    with tempfile.TemporaryDirectory(prefix="wz-traced-probe-") as tmp:
        root, env = Path(tmp), dict(os.environ)
        read = root / "read-me"
        read.write_text("kept\n")

        def under(script: str, name: str) -> tuple[int | None, bool, str]:
            out = root / name
            out.mkdir()
            return (*trace(["sh", "-c", script], out, env), "".join(p.read_text(errors="replace") for p in out.iterdir()))
        status, left, text = under(f'cat "{read}" > /dev/null; exit 7', "reads")
        if (status, left) != (7, False) or str(read) not in text:
            bad.append(f"a command's status and what its child opened: {(status, left)}, {'read' if str(read) in text else 'no read'}")
        status, _, _ = under("grep -q 'NoNewPrivs:.1' /proc/self/status", "rights")
        if status != 0:
            bad.append("no_new_privs, which --seccomp-bpf sets: a set-user-ID program keeps its rights here, so the docstring is wrong")
        pid = root / "pid"
        # What it leaves ends by no clock, so a run that returns has ended it.
        status, left, _ = under(f'sleep infinity & echo $! > "{pid}"', "leaves")
        stands = Path(f"/proc/{pid.read_text().strip()}").exists()
        if (status, left, stands) != (0, True, False):
            bad.append(f"a command that leaves a process behind ends when it does, and nothing is left: {(status, left, stands)}")
        # A stand-in for the tracer, which ends with the command and ends nothing itself.
        plain = ("sh", "-c", 'shift 2; exec "$@"', "sh")
        got = trace(["sh", "-c", f'sleep infinity & echo $! > "{pid}"; exit 7'], root, env, plain)
        stands = Path(f"/proc/{pid.read_text().strip()}").exists()
        if (*got, stands) != (7, True, False):
            bad.append(f"what a run leaves is ended and said, whatever its tracer ends: {(got, stands)}")
        if (got := trace(["true"], root, env, plain)) != (0, False):
            bad.append(f"a run that leaves nothing says so: {got}")
    for line in bad:
        print(f"traced_lane probe: FAIL -- {line}", file=sys.stderr)
    if not bad:
        print("traced_lane probe: strace says what a command opened, how it ended and what it left behind")
    return 1 if bad else 0


def main() -> int:
    ap = argparse.ArgumentParser(description="one lane run under strace for the night's audit")
    ap.add_argument("--lane")
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--probe", action="store_true")
    ap.add_argument("command", nargs="*")
    args = ap.parse_args()
    if args.selftest:
        return selftest()
    if args.probe:
        return probe()
    if not args.lane or not args.command:
        ap.error("give --lane and the command after --")
    found = drawn(os.environ.get(ENV, ""), os.environ.get("GITHUB_JOB", ""), args.lane, os.environ.get(ROW))
    if found is None:
        env = {k: v for k, v in os.environ.items() if k != ENV}
        return subprocess.call(args.command, env=env)
    unit, judge = found
    return run(unit, args.lane, [sys.executable, "-I", judge], args.command, dict(os.environ),
               Host(install, trace, call))


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main())
