#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the memory a python tool of this tree holds, measured, and
held under the ceiling the tool declares.

## Why

A tool that reads a whole input into one object grows with its input, not with its work: a
python process of one gate held 13 GB of anonymous memory and 14 GB of swap on a 31 GB
workstation before the kernel killed it, and the session around it with it. Nothing in the
tree said how much any tool may hold, so no change that made a tool grow was ever refused.
docs/design/tool-memory.md is the design; this module is its measuring half.

## What it measures

A tool runs in a child python started by `measure`: the child runs the script as `__main__`
(`runpy`), and when it ends it writes its own `ru_maxrss` (RUSAGE_SELF) to a pipe. That is the
peak of the tool's own resident memory and nothing else: a cargo build or an `nm` the tool
starts is the tool's child and is not counted, because what is judged is the python's own
structure. While the child runs, its `/proc` status is read every `POLL_SECONDS`, and every
`GROUP_POLLS` polls the proportional anonymous memory and swap (`Pss_Anon` + `SwapPss`) of every
process of its group, which counts the workers a tool forks once each and its build children too.
Either above the cap (`--cap-mb`) stops the whole group, so a measurement cannot take a machine
down the way the tool it measures did. A ceiling is judged against the larger of the tool's own
peak and its group's, so a tool cannot pass by moving its work into forked workers.

## The ceilings

`TABLE` (scripts/lib/tool_budgets.toml) is a row table (`row_table.parse`) of two kinds of row,
each valued in MB:

* A script alone (`"lib/lane_digest.py"`) is that tool's ceiling on any input. The tool holds
  itself to it: its `main` calls `hold(__file__)`, which reads the row and reads the process
  every `HOLD_SECONDS` of the CPU time it spends (`ITIMER_PROF`, so no thread, and memory grows
  only while it runs), in every process it forks too; a process past its ceiling says so and ends
  with `OVER_CEILING` before it can take the machine. `--check` refuses a ceiling row whose
  script does not call `hold`, and a script that calls it with no row.
* A command line (`"lib/lane_digest.py --selftest"`) is a representative input of a tool with a
  ceiling row, and its value what that run may hold. `--check` runs each one and is red where it
  held more, ended other than 0, or could not be run. Each takes seconds, so the check is a gate
  a push can run; a tool that starts to grow with its input grows past its row here first.

    python3 scripts/lib/tool_memory.py --check
    python3 scripts/lib/tool_memory.py --measure [--cap-mb N] [--timeout S] -- SCRIPT [ARGS...]
    python3 scripts/lib/tool_memory.py --census [--cap-mb N] [--timeout S] [--out FILE]
                                    every --selftest and --check of scripts/lib and
                                    scripts/host-bench, one line each as it ends
    python3 scripts/lib/tool_memory.py --selftest

Exit codes: 0 every row within its ceiling (or the measurement made); 1 a row over its ceiling,
failed or unrunnable; 2 usage. A tool stopped by `hold` ends `OVER_CEILING`.
"""

from __future__ import annotations

import argparse
import atexit
import os
import pathlib
import re
import signal
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import row_table  # noqa: E402 -- after the path insert

ROOT = pathlib.Path(__file__).resolve().parents[2]
TABLE = "scripts/lib/tool_budgets.toml"
#: How often a running child's memory is read against the cap.
POLL_SECONDS = 0.1
#: Every how many polls the whole group is read (a walk of /proc).
GROUP_POLLS = 5
#: What a measurement lets a child hold before it stops it, when no --cap-mb is given.
DEFAULT_CAP_MB = 4096
DEFAULT_TIMEOUT = 600.0
#: The status a tool `hold` stops ends with (EX_SOFTWARE is taken by too much; this says memory).
OVER_CEILING = 75
#: Every how many seconds of CPU time `hold` reads its process.
HOLD_SECONDS = 0.05
#: The directories --census walks.
CENSUS_DIRS = ("scripts/lib", "scripts/host-bench")
_MODE = re.compile(r"""["'](--selftest|--check)["']""")

# The child: run the script as __main__ and, at exit, write its own peak (KB) to the pipe.
_BOOT = (
    "import atexit, os, resource, runpy, sys\n"
    "fd = int(sys.argv[1]); script = sys.argv[2]\n"
    "sys.argv = [script] + sys.argv[3:]\n"
    "sys.path.insert(0, os.path.dirname(os.path.abspath(script)))\n"
    "atexit.register(lambda: os.write(fd, b'%d\\n' % resource.getrusage(resource.RUSAGE_SELF).ru_maxrss))\n"
    "runpy.run_path(script, run_name='__main__')\n"
)


@dataclass(frozen=True)
class Measured:
    """One run: `peak_kb` the child's own resident peak (its `ru_maxrss`, or the most `/proc`
    showed when it ended without reporting), `held_kb` the most resident anonymous memory and
    swap `/proc` showed of it, `group_kb` the most its whole process group held (`_group_kb`),
    `rc` its exit status (None when it was stopped), `stopped` why it was stopped ("" when it
    ended by itself), `seconds` how long it ran."""
    peak_kb: int
    held_kb: int
    group_kb: int
    rc: int | None
    stopped: str
    seconds: float

    @property
    def peak_mb(self) -> float:
        return max(self.peak_kb, self.held_kb, self.group_kb) / 1024


def _status_kb(pid: int) -> tuple[int, int]:
    """The process's resident peak (VmHWM) and its resident anonymous memory plus swap, in KB;
    zeros once it has gone. Read with no codec and no lock, since `hold` reads it from a signal
    handler, in forked children too."""
    try:
        fd = os.open(f"/proc/{pid}/status", os.O_RDONLY)
    except OSError:
        return 0, 0
    try:
        data = os.read(fd, 1 << 16)
    finally:
        os.close(fd)
    fields = {}
    for line in data.split(b"\n"):
        name, _, rest = line.partition(b":")
        if name in (b"VmHWM", b"RssAnon", b"VmSwap"):
            fields[name] = int(rest.split()[0])
    return fields.get(b"VmHWM", 0), fields.get(b"RssAnon", 0) + fields.get(b"VmSwap", 0)


def _group_kb(pgid: int) -> int:
    """The anonymous memory and swap the processes of a group hold, each page counted once over
    the processes that share it (`Pss_Anon` + `SwapPss` of smaps_rollup), in KB."""
    total = 0
    for entry in os.scandir("/proc"):
        if not entry.name.isdigit():
            continue
        try:
            stat = pathlib.Path(entry.path, "stat").read_text(encoding="ascii", errors="replace")
            if int(stat[stat.rindex(")") + 2:].split()[2]) != pgid:
                continue
            rollup = pathlib.Path(entry.path, "smaps_rollup").read_text(encoding="ascii", errors="replace")
        except (OSError, ValueError, IndexError):
            continue
        for line in rollup.splitlines():
            name, _, rest = line.partition(":")
            if name in ("Pss_Anon", "SwapPss"):
                total += int(rest.split()[0])
    return total


def measure(script: str, args: list[str], cap_mb: int = DEFAULT_CAP_MB,
            timeout: float = DEFAULT_TIMEOUT, cwd: pathlib.Path = ROOT,
            out: int | None = subprocess.DEVNULL) -> Measured:
    """Run `python3 SCRIPT ARGS` from `cwd` and measure its own memory (above)."""
    read_end, write_end = os.pipe()
    start = time.monotonic()
    try:
        child = subprocess.Popen([sys.executable, "-I", "-c", _BOOT, str(write_end), script, *args],
                                 cwd=cwd, stdin=subprocess.DEVNULL, stdout=out, stderr=out,
                                 pass_fds=(write_end,), start_new_session=True)
    finally:
        os.close(write_end)
    hwm = held = group = polls = 0
    stopped = ""
    while child.poll() is None:
        now_hwm, now_held = _status_kb(child.pid)
        hwm, held = max(hwm, now_hwm), max(held, now_held)
        if polls % GROUP_POLLS == 0:
            group = max(group, _group_kb(child.pid))
        polls += 1
        if max(held, group) > cap_mb * 1024:
            stopped = f"held {max(held, group) // 1024} MB, over the cap of {cap_mb} MB"
        elif time.monotonic() - start > timeout:
            stopped = f"ran past {timeout:g} s"
        if stopped:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait()
            break
        time.sleep(POLL_SECONDS)
    seconds = time.monotonic() - start
    with os.fdopen(read_end, "rb") as pipe:
        reported = pipe.read().split()
    peak = int(reported[-1]) if reported else hwm
    return Measured(max(peak, 0), held, group, None if stopped else child.returncode, stopped, seconds)


def _own_kb() -> int:
    """This process's resident anonymous memory and swap, in KB."""
    return _status_kb(os.getpid())[1]


def hold(script: str) -> int:
    """Hold this process, and every process it forks, under the ceiling row of `script` (its
    `__file__`) in the table of the tree it is in; the ceiling in MB. A process past it prints why
    on stderr and ends `OVER_CEILING` at once: what it was doing is lost either way, and a tool
    that is let grow takes the processes around it with it. A script with no row is a usage
    error the tool's author meets on the first run (`LookupError`). Called from the main thread
    (it sets a signal handler). A thread would make every fork of the tool a fork of a threaded
    process; a CPU-time timer is not inherited by a fork and is set again in the child, so a
    program the tool runs (a fork, then an exec) never has it. It is stopped at exit, before the
    interpreter gives SIGPROF its default action back, and `release` stops it before a tool
    replaces itself with another program (`os.exec*`), which keeps a timer."""
    path = pathlib.Path(script).resolve()
    root = path.parents[2]
    key = path.relative_to(root / "scripts").as_posix()
    ceiling_mb = ceilings((root / TABLE).read_text(encoding="utf-8")).get(key)
    if ceiling_mb is None:
        raise LookupError(f"{key} holds itself to its ceiling, and {TABLE} has no row {key!r}")

    said = (f"{key}: holds %d MB, over its ceiling of {ceiling_mb} MB ({TABLE}); stopped "
            f"(docs/design/tool-memory.md)\n").encode()

    def read(_signum: int, _frame: object) -> None:
        held = _own_kb()
        if held > ceiling_mb * 1024:
            os.write(2, said % (held // 1024))
            os._exit(OVER_CEILING)

    def arm() -> None:
        signal.setitimer(signal.ITIMER_PROF, HOLD_SECONDS, HOLD_SECONDS)

    signal.signal(signal.SIGPROF, read)
    arm()
    os.register_at_fork(after_in_child=arm)
    atexit.register(release)
    return ceiling_mb


def release() -> None:
    """Stop `hold`'s reading of this process."""
    signal.setitimer(signal.ITIMER_PROF, 0)


def command_of(key: str) -> tuple[str, list[str]]:
    """A row's key as the script (from the root) and its arguments; `ValueError` for a key that
    names no python script under scripts/."""
    words = key.split()
    if not words or not words[0].endswith(".py") or ".." in words[0] or words[0].startswith("/"):
        raise ValueError(f"{key!r} is no command: a key is a python script under scripts/ and "
                         f"its arguments")
    return f"scripts/{words[0]}", words[1:]


def ceilings(text: str) -> dict[str, int]:
    """The rows of a table of ceilings, each command's MB; `row_table.Malformed` for a text that is
    no row table, a value that is no positive whole number, or a key that is no command."""
    out: dict[str, int] = {}
    for row in row_table.parse(text).rows:
        if not re.fullmatch(r"[1-9][0-9]*", row.value):
            raise row_table.Malformed(f"{row.key!r}: the ceiling {row.value!r} is no whole number of MB")
        try:
            command_of(row.key)
        except ValueError as e:
            raise row_table.Malformed(str(e)) from e
        out[row.key] = int(row.value)
    return out


_HOLDS = re.compile(r"\btool_memory\.hold\(__file__\)")


def holds(text: str) -> bool:
    """Whether a script's source holds itself to its ceiling."""
    return bool(_HOLDS.search(text))


def verdict(key: str, ceiling_mb: int, got: Measured) -> str | None:
    """What is wrong with a row's run, None when nothing is."""
    if got.stopped:
        return f"{key}: stopped, {got.stopped}"
    if got.rc != 0:
        return f"{key}: ended {got.rc}, so its memory measures no complete run"
    if got.peak_mb > ceiling_mb:
        return (f"{key}: held {got.peak_mb:.0f} MB, over its ceiling of {ceiling_mb} MB "
                f"({TABLE}); a tool that grows with its input reads it as a stream "
                f"(docs/design/tool-memory.md)")
    return None


def check(root: pathlib.Path = ROOT, table: str = TABLE) -> list[str]:
    try:
        rows = ceilings((root / table).read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        return [f"{table}: {e}"]
    findings = []
    held = {command_of(key)[0] for key in rows if not command_of(key)[1]}
    for script in sorted(held):
        try:
            text = (root / script).read_text(encoding="utf-8")
        except OSError:
            findings.append(f"{script}: a ceiling row names no script")
            continue
        if not holds(text):
            findings.append(f"{script}: has a ceiling row and does not call tool_memory.hold(__file__)")
    for directory in CENSUS_DIRS:
        for path in sorted((root / directory).glob("*.py")):
            rel = f"{directory}/{path.name}"
            if rel not in held and path.name != pathlib.Path(__file__).name and \
                    holds(path.read_text(encoding="utf-8", errors="replace")):
                findings.append(f"{rel}: calls tool_memory.hold and {table} has no ceiling row for it")
    for key, ceiling_mb in rows.items():
        script, args = command_of(key)
        if not args:
            continue
        if script not in held:
            findings.append(f"{key}: a representative input of a tool with no ceiling row")
        if not (root / script).is_file():
            findings.append(f"{key}: no {script}")
            continue
        # The cap stops a run well past its ceiling; the ceiling itself is judged after.
        got = measure(script, args, cap_mb=max(4 * ceiling_mb, 256), cwd=root)
        print(f"  {got.peak_mb:7.0f} MB of {ceiling_mb:5d}  {got.seconds:6.1f} s  {key}")
        finding = verdict(key, ceiling_mb, got)
        if finding:
            findings.append(finding)
    return findings


def census_commands(root: pathlib.Path = ROOT) -> list[tuple[str, list[str]]]:
    """Every `--selftest` and `--check` a script under `CENSUS_DIRS` names, sorted."""
    out = []
    for directory in CENSUS_DIRS:
        for path in sorted((root / directory).glob("*.py")):
            if path.name == pathlib.Path(__file__).name:
                continue
            modes = sorted(set(_MODE.findall(path.read_text(encoding="utf-8", errors="replace"))),
                           reverse=True)
            out.extend((f"{directory}/{path.name}", [mode]) for mode in modes)
    return out


def census(out_path: pathlib.Path | None, cap_mb: int, timeout: float, also: list[str]) -> int:
    """Measure every census command and each `also` command line (a script from the root and its
    arguments) one after another, each line written as its run ends: the tool's own peak, the most
    it held, the most its group held (KB), seconds, status and the command."""
    sink = open(out_path, "w", encoding="utf-8", buffering=1) if out_path else None
    try:
        extra = [(words[0], words[1:]) for words in (line.split() for line in also) if words]
        for script, args in [*extra, *census_commands()]:
            got = measure(script, args, cap_mb=cap_mb, timeout=timeout)
            line = (f"{got.peak_kb}\t{got.held_kb}\t{got.group_kb}\t{got.seconds:.1f}\t"
                    f"{got.rc if got.rc is not None else 'stopped'}\t{script} {' '.join(args)}"
                    f"{chr(9) + got.stopped if got.stopped else ''}")
            print(line, flush=True)
            if sink:
                sink.write(line + "\n")
    finally:
        if sink:
            sink.close()
    return 0


def selftest() -> int:
    failures = 0
    cases = 0

    def expect(what: str, ok: bool, got: object = None) -> None:
        nonlocal failures, cases
        cases += 1
        if not ok:
            failures += 1
            print(f"tool_memory selftest: FAIL {what}: got {got!r}")

    here = pathlib.Path(__file__).resolve().parent
    held_prelude = (f"import sys\nsys.path.insert(0, {str(here)!r})\nimport tool_memory\n"
                    "tool_memory.hold(__file__)\n")
    grow = ("import time\nheld = []\nwhile True:\n    held.append(bytearray(8 << 20))\n"
            "    for i in range(0, len(held[-1]), 4096):\n        held[-1][i] = 1\n"
            "    time.sleep(0.01)\n")
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        lib = root / "scripts" / "lib"
        lib.mkdir(parents=True)
        (lib / "tool_budgets.toml").write_text(
            "# ceilings\n\n"
            '"lib/fails.py" = "100"\n"lib/fails.py --x" = "100"\n"lib/forks.py" = "48"\n'
            '"lib/grows.py" = "48"\n"lib/holds.py" = "500"\n"lib/holds.py 72" = "40"\n'
            '"lib/holds.py 8" = "100"\n"lib/missing.py --x" = "100"\n"lib/unheld.py" = "100"\n')
        # A tool that holds N MB of its own, touched so that it is resident, for M seconds.
        (lib / "holds.py").write_text(
            held_prelude + "import time\nblock = bytearray(int(sys.argv[1]) << 20)\n"
            "for i in range(0, len(block), 4096):\n    block[i] = 1\n"
            "time.sleep(float(sys.argv[2]) if len(sys.argv) > 2 else 0)\n")
        # A tool whose child holds the memory and which holds little itself.
        (lib / "spawns.py").write_text(
            "import pathlib, subprocess, sys\n"
            "here = pathlib.Path(__file__).parent\n"
            "subprocess.run([sys.executable, str(here / 'holds.py'), '96', '1.2'], check=True)\n")
        (lib / "balloons.py").write_text(grow)
        (lib / "grows.py").write_text(held_prelude + grow)
        (lib / "forks.py").write_text(
            held_prelude + "import os\npid = os.fork()\nif pid == 0:\n"
            + "".join("    " + line + "\n" for line in grow.splitlines())
            + "_, status = os.waitpid(pid, 0)\nsys.exit(os.waitstatus_to_exitcode(status))\n")
        (lib / "sleeps.py").write_text("import time\ntime.sleep(30)\n")
        (lib / "fails.py").write_text(held_prelude + "sys.exit(3)\n")
        (lib / "unheld.py").write_text("print('no hold')\n")
        (lib / "unrowed.py").write_text(held_prelude)

        small = measure("scripts/lib/holds.py", ["8"], cwd=root)
        large = measure("scripts/lib/holds.py", ["72"], cwd=root)
        # Red if the child's peak were not read: both would read the same.
        expect("a tool holding 64 MB more is measured 64 MB higher, within 8",
               56 <= large.peak_mb - small.peak_mb <= 72, (small, large))
        expect("a tool that ends by itself has its status and no stop", large.rc == 0 and not large.stopped,
               large)
        spawned = measure("scripts/lib/spawns.py", [], cwd=root)
        # Red if the measurement counted the tool's children (RUSAGE_BOTH, or a wait4 rusage).
        expect("memory a tool's child holds is not the tool's own peak", spawned.rc == 0
               and spawned.peak_kb < small.peak_kb + (40 << 10), (small, spawned))
        # Red if the group were not read: the child's 96 MB would be seen nowhere.
        expect("memory a tool's child holds is the group's", spawned.group_kb >= 80 << 10, spawned)
        grown = measure("scripts/lib/balloons.py", [], cap_mb=64, cwd=root)
        expect("a tool past the cap is stopped, its status None", grown.rc is None
               and "over the cap of 64 MB" in grown.stopped, grown)
        expect("a stopped tool is a finding", verdict("lib/balloons.py", 1000, grown) is not None)
        slept = measure("scripts/lib/sleeps.py", [], timeout=0.5, cwd=root)
        expect("a tool past its time is stopped", slept.rc is None and "ran past" in slept.stopped
               and slept.seconds < 10, slept)
        failed = measure("scripts/lib/fails.py", [], cwd=root)
        expect("a tool's exit status is kept", failed.rc == 3, failed)
        expect("a failed run is a finding", "ended 3" in (verdict("lib/fails.py", 1000, failed) or ""))
        expect("a run within its ceiling is no finding", verdict("lib/holds.py 72", 200, large) is None)
        # Red if the comparison were the other way or against the wrong field.
        expect("a run over its ceiling is a finding naming both",
               "over its ceiling of 40 MB" in (verdict("lib/holds.py 72", 40, large) or ""))

        # Red if hold did not watch, or watched against another row.
        held = measure("scripts/lib/grows.py", [], cap_mb=1024, cwd=root)
        expect("a tool past its own ceiling ends OVER_CEILING before the cap",
               held.rc == OVER_CEILING and held.peak_mb < 1024, held)
        # Red if the watch did not restart in a forked child: the child would grow to the cap.
        forked = measure("scripts/lib/forks.py", [], cap_mb=1024, cwd=root)
        expect("a forked child past the ceiling ends OVER_CEILING", forked.rc == OVER_CEILING, forked)
        unrowed = subprocess.run([sys.executable, "-I", str(lib / "unrowed.py")], capture_output=True, text=True)
        expect("a tool that holds itself with no row stops on its first run",
               unrowed.returncode != 0 and "has no row 'lib/unrowed.py'" in unrowed.stderr, unrowed.stderr[-300:])

        found = check(root)
        want = ("lib/holds.py 72: held", "lib/fails.py --x: ended 3",
                "lib/missing.py --x: a representative input of a tool with no ceiling row",
                "lib/missing.py --x: no scripts/lib/missing.py",
                "scripts/lib/unheld.py: has a ceiling row and does not call",
                "scripts/lib/unrowed.py: calls tool_memory.hold and")
        expect("check names each row wrong and only those", len(found) == len(want)
               and all(any(f.startswith(w) for f in found) for w in want), found)
        header = "# ceilings\n\n"
        for bad, why in ((header + '"lib/holds.py" = "0"\n', "zero"),
                         (header + '"lib/holds.py" = "1.5"\n', "fraction"),
                         (header + '"holds" = "10"\n', "no script"),
                         (header + '"lib/../x.py" = "10"\n', "outside scripts/"),
                         (header + '"lib/b.py" = "10"\n"lib/a.py" = "10"\n', "unsorted")):
            try:
                ceilings(bad)
                expect(f"a table with a {why} row is refused", False, bad)
            except row_table.Malformed:
                expect(f"a table with a {why} row is refused", True)
        expect("check of a table that is no table is one finding",
               len(check(root, "scripts/lib/holds.py")) == 1)
        (lib / "modes.py").write_text('import sys\nif "--selftest" in sys.argv: pass\nMODE = "--check"\n')
        listed = [c for c in census_commands(root) if c[0].endswith("modes.py")]
        expect("the census lists a script's --selftest and --check", listed == [
            ("scripts/lib/modes.py", ["--selftest"]), ("scripts/lib/modes.py", ["--check"])], listed)

    if failures:
        print(f"tool_memory selftest: {failures} of {cases} cases FAIL")
        return 1
    print(f"tool_memory selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--measure", action="store_true")
    mode.add_argument("--census", action="store_true")
    parser.add_argument("--cap-mb", type=int, default=DEFAULT_CAP_MB)
    parser.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT)
    parser.add_argument("--out", type=pathlib.Path)
    parser.add_argument("--also", action="append", default=[], metavar="'SCRIPT ARGS'",
                        help="with --census: measure this command line first (repeatable)")
    parser.add_argument("command", nargs="*")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.census:
        return census(args.out, args.cap_mb, args.timeout, args.also)
    if args.measure:
        if not args.command:
            parser.error("--measure takes -- SCRIPT [ARGS...]")
        got = measure(args.command[0], args.command[1:], args.cap_mb, args.timeout,
                      cwd=pathlib.Path.cwd(), out=None)
        print(f"tool_memory: {got.peak_kb // 1024} MB own peak, {got.held_kb // 1024} MB held at most, "
              f"{got.group_kb // 1024} MB by its group, "
              f"{got.seconds:.1f} s, {got.stopped or f'ended {got.rc}'} :: {' '.join(args.command)}",
              file=sys.stderr)
        return 0 if got.rc == 0 else 1
    if args.command:
        parser.error("--check takes no command")
    findings = check()
    for line in findings:
        print(f"tool_memory: FAIL {line}")
    if findings:
        return 1
    print(f"tool_memory: PASS -- every command of {TABLE} within its ceiling")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
