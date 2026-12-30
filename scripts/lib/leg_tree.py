#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a test binary run so that every process it started ends with it.

## Why

A test ends what it starts in a `Drop`, and a test process that aborts runs none: a panic that
crosses a function that cannot unwind left the router of an interop test alive, under init, with the
port it listened on and every descriptor it had been given. No guard inside the test process can
help, since the process that would run it is the one that died.

## How

This process makes itself the one its descendants' orphans are handed to
(`PR_SET_CHILD_SUBREAPER`), runs the command, and when the command ends, however it ends, ends each
process left under it, one that opened a session or a process group of its own among them, and says
which. The command is told to end where this process ends first. Its status is the command's, and
128 and the signal's number where a signal ended it, as a shell says it.

`_runci_isolated_runner` (scripts/lib/guarded-test.sh) makes it the runner cargo starts each test
binary by, and `traced_lane.py` ends what a traced lane leaves by the same `adopt` and `end_left`. A process that ends on its own while the command runs is nobody's fault and is not named;
one left when the command ends is ended and named, and is no failure of the test's: what a test
leaves is its own to judge.

Usage:
    leg_tree.py -- COMMAND [ARGS...]
    leg_tree.py --selftest

Exit codes: the command's; 2 usage; 126 a command that would not start.
"""

from __future__ import annotations

import contextlib
import os
import pathlib
import signal
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import tool_memory  # noqa: E402  (a sibling: the budget this holds itself to, and its prctl)

#: prctl's option that hands this process the orphans of its descendants.
PR_SET_CHILD_SUBREAPER = 36
#: The reservation this process was started inside, before `hold` names its own.
INSIDE = os.environ.get(tool_memory.HELD_ENV)
#: What the interpreter ignores for itself and a program expects as the system gives it.
RESTORED = ("SIGPIPE", "SIGXFSZ")


def adopt() -> None:
    """Have the kernel hand this process every descendant whose parent ends."""
    prctl = tool_memory._prctl()
    if prctl is None or prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) != 0:
        print("leg_tree: this system hands no orphans over; what the command leaves is left", file=sys.stderr)


def start(argv: list[str]) -> int:
    """The process that runs `argv`. `hold` has it end with this one (its fork hook)."""
    pid = os.fork()
    if pid:
        return pid
    try:
        # What the command runs is not inside this process's few MB, only inside what it was in.
        if INSIDE is None:
            os.environ.pop(tool_memory.HELD_ENV, None)
        else:
            os.environ[tool_memory.HELD_ENV] = INSIDE
        for name in RESTORED:
            signal.signal(getattr(signal, name), signal.SIG_DFL)
        os.execvp(argv[0], argv)
    except OSError as err:
        os.write(2, f"leg_tree: {argv[0]}: {err}\n".encode())
    finally:
        os._exit(126)


def ended(pid: int) -> int:
    """The status of `pid` when it ends, the orphans that end before it reaped as they do."""
    while True:
        got, status = os.waitpid(-1, 0)
        if got == pid:
            code = os.waitstatus_to_exitcode(status)
            return code if code >= 0 else 128 - code


def named(pid: int) -> str:
    """`pid` and its command line, cut to one line's worth."""
    words = tool_memory._read(f"/proc/{pid}/cmdline").replace(b"\0", b" ").decode(errors="replace").strip()
    return f"{pid} {words[:200]}"


def end_left() -> list[str]:
    """End every process under this one, those the end of another hands over included; what each was."""
    left: list[str] = []
    beyond: set[int] = set()
    while True:
        with contextlib.suppress(ChildProcessError):
            while os.waitpid(-1, os.WNOHANG)[0]:
                pass
        found = [pid for pid in tool_memory._children(os.getpid()) if pid not in beyond]
        if not found:
            return left
        for pid in found:
            left.append(named(pid))
            try:
                os.kill(pid, signal.SIGKILL)
            except PermissionError:
                beyond.add(pid)
                left[-1] += " (another user's: left running)"
        for pid in found:
            if pid not in beyond:
                with contextlib.suppress(ChildProcessError):
                    os.waitpid(pid, 0)


def run(argv: list[str]) -> int:
    adopt()
    pid = start(argv)
    try:
        return ended(pid)
    except KeyboardInterrupt:
        return 128 + signal.SIGINT
    finally:
        for what in end_left():
            print(f"leg_tree: {pathlib.PurePath(argv[0]).name} ended and left {what}; ended with it", file=sys.stderr)


# ─── selftest ────────────────────────────────────────────────────────────────

#: Prints its pid once it runs, and runs until it is ended.
STAYS = "import os,signal; print(os.getpid(), flush=True); signal.pause()"
#: Starts `STAYS` in a session of its own, its stderr this one's, says its pid, and ends by a signal.
LEAVES = f"""import os, signal, subprocess, sys
kept = subprocess.Popen([sys.executable, "-c", {STAYS!r}], stdout=subprocess.PIPE, text=True,
                        start_new_session=True)
print("left", kept.stdout.readline().strip(), flush=True)
os.kill(os.getpid(), signal.SIGKILL)
"""
#: How long a run of the selftest may take before it is read as one that never ends.
HANGS = 60


def selftest() -> int:
    failed: list[str] = []
    ran = 0

    def expect(what: str, got: object, want: object) -> None:
        nonlocal ran
        ran += 1
        if got != want:
            failed.append(f"{what}: got {got!r}, want {want!r}")

    def through(*argv: str, inside: str | None = None) -> tuple[int | None, str]:
        """The status and everything written, read until nobody holds the pipe: a process left with
        it keeps the read open. The runner is started inside the reservation `inside`, or in none."""
        env = {k: v for k, v in os.environ.items() if k != tool_memory.HELD_ENV}
        if inside is not None:
            env[tool_memory.HELD_ENV] = inside
        with subprocess.Popen([sys.executable, __file__, "--", *argv], stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT, text=True, env=env) as run_of:
            try:
                said, _ = run_of.communicate(timeout=HANGS)
            except subprocess.TimeoutExpired as late:
                run_of.kill()
                read = late.output or b""
                return None, read if isinstance(read, str) else read.decode()
            return run_of.returncode, said

    def gone(pid: str) -> bool:
        alive = os.path.exists(f"/proc/{pid}")
        if alive:
            with contextlib.suppress(OSError):
                os.kill(int(pid), signal.SIGKILL)
        return not alive

    status, said = through(sys.executable, "-c", LEAVES)
    expect("a command ended by a signal says 128 and its number", status, 128 + signal.SIGKILL)
    pid = next((line.split()[1] for line in said.splitlines() if line.startswith("left ")), "")
    expect("the command said what it left", bool(pid), True)
    expect("what it left in a session of its own ended with it", bool(pid) and gone(pid), True)
    expect("and is named", f"left {pid} " in said.partition("\n")[2], True)

    status, said = through("sh", "-c", "(exit 0) & wait; exit 7")
    expect("the status is the command's", (status, said), (7, ""))
    asks = f"import os; print(os.environ.get({tool_memory.HELD_ENV!r}))"
    status, said = through(sys.executable, "-c", asks)
    expect("the command is inside no reservation of this tool's", (status, said), (0, "None\n"))
    status, said = through(sys.executable, "-c", asks, inside="1")
    expect("and stays inside the one this tool was started in", (status, said), (0, "1\n"))
    status, said = through("/no/such/command")
    expect("a command that is not there is said", (status, "/no/such/command" in said), (126, True))

    # The runner ended first, by what no handler sees: the command ends with it, so the read ends.
    with subprocess.Popen([sys.executable, __file__, "--", sys.executable, "-c", STAYS],
                          stdout=subprocess.PIPE, text=True) as run_of:
        run_of.stdout.readline()
        run_of.kill()
        try:
            rest: str | None = run_of.communicate(timeout=HANGS)[0]
        except subprocess.TimeoutExpired:
            rest = None
    expect("a command ends with the runner", rest, "")

    for line in failed:
        print(f"  selftest FAIL {line}")
    print(f"leg_tree selftest: {'FAIL' if failed else 'OK'} ({ran} arms)")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) < 2 or argv[0] != "--":
        print("usage: leg_tree.py -- COMMAND [ARGS...] | --selftest", file=sys.stderr)
        return 2
    return run(argv[1:])


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
