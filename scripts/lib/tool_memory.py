#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the memory budget of every python tool of scripts/lib: declared
in one table, held while the tool runs, and measured on its representative input.

## Why

A tool that reads a whole input into one object grows with its input, not with its work. One
python process of a gate held 13 GB of anonymous memory and 14 GB of swap on a 31 GB workstation
before the kernel killed it, and the session around it with it; it had forked a worker per core
when it held 1.2 GB and grew after, so each copy-on-write page it then wrote was written twice.
Nothing in the tree said how much any tool may hold, so no change that made a tool grow was ever
refused. docs/design/tool-memory-budgets.md is the design.

## The table

`TABLE` (scripts/lib/tool_budgets.toml) is the one place a budget is written. Each tool run is a
table `[tool."<script> <flag>"]`, and `[tool."<script>"]` is the tool's budget for a run whose
flag has no table of its own:

    [tool."lane_digest.py --check"]
    mem_mb = 6144
    where = "bx"

`mem_mb` is the most MB the run may hold: the proportional anonymous memory and swap of the tool's
own process and of every process it forks, each page once. `where` is "local" or "bx"; a run the
table sends to bx is refused on a session's own machine by the session's guard, which reads this
table. The tables are sorted by name, each its two keys in that order, each but the first after a
blank line, comment lines above a table its own (`render` writes the one text of a table). The
floor interpreter has no tomllib, so `parse` reads this shape and no other.

## Held while it runs (`hold`)

A tool's `__main__` calls `tool_memory.hold(__file__)` before it does anything else. `hold` picks
the run's table (the first argument that names one, else the tool's own) and holds the tool to its
`mem_mb`, or to `CEILING_SHARE` of the line its cgroup ends it at where that is less (`memory.max` of
each level less what others there hold; a bx grant is what bx planned with, not a line), counted
over its own process and its forks. A program it runs is not counted: what a build holds is the
compiler's and the job count's, which no reading of the tool bounds, and a tool it runs holds
itself. A watcher, a process of its own, reads them every `HOLD_SECONDS`: the tool has no timer
whose signal would cut what it is in (an `unlink` is not retried after EINTR) and no thread, so a
fork of it is not a fork of a threaded process. Past the limit the watcher ends what the tool runs
(a pool's workers, its programs), says so and tells the tool once (`STOP_SIGNAL`), which raises
`OverBudget` there, a SystemExit of status `OVER_BUDGET` that no `except Exception` catches, so its
finally blocks run and it ends; a tool that comes to hold `HARD_FACTOR` times the limit after that
is killed. The watcher ends with the tool. `room_mb` is what a tool may still take and `pool_size` how many
workers of a size it has room for. Before it runs, a tool outside bx reserves its MB in a
ledger every held tool of the machine reads under a lock (`reserve`), and waits while the
reservations would pass `MACHINE_SHARE` of the machine: a caller that starts one per commit and
lane starts as many as the machine holds. A tool another held tool runs is inside that one's
reservation (`HELD_ENV`), and a bx run inside its grant. A copy of a tool in a tree with no table (a selftest's scratch
tree) is not held; nor is a tool on a platform with no /proc (Windows, macOS).

## Measured (`--check`, `--census`)

`measure` runs a tool in a child that writes its own `ru_maxrss` when it ends, and reads the group
from /proc while it runs; a cap stops the group, so a measurement cannot take a machine down.
`--check` is red where a tool of scripts/lib (a file with a `__main__` block) has no table, or does
not call `hold`; where a table names no script, a flag its script does not name, or a value out of
its form; and, for each `--selftest` table of a tool the change touches (all of them with `--all`),
where that run held more than its budget or failed. A selftest is the tool's representative
input and takes seconds, so the check is a gate a push can run.

    python3 scripts/lib/tool_memory.py --check [--all] [--base REV]
    python3 scripts/lib/tool_memory.py --measure [--cap-mb N] [--timeout S] -- SCRIPT [ARGS...]
    python3 scripts/lib/tool_memory.py --census [--cap-mb N] [--timeout S] [--out FILE] [--also 'SCRIPT ARGS']...
    python3 scripts/lib/tool_memory.py --selftest

Exit codes: 0 pass (or the measurement made); 1 a finding, or a measured run that failed;
2 usage. A tool stopped by `hold` ends `OVER_BUDGET`.
"""

from __future__ import annotations

import ast
import atexit
import contextlib
import importlib
import os
import pathlib
import re
import select
import signal
import subprocess
import sys
import time
from dataclasses import dataclass

ROOT = pathlib.Path(__file__).resolve().parents[2]
TABLE = "scripts/lib/tool_budgets.toml"
LIB = "scripts/lib"
WHERE = ("local", "bx")
#: The status a tool past its budget ends with.
OVER_BUDGET = 75
#: The status of a tool its watcher ended (SIGKILL).
KILLED = -9
#: Every how many seconds a held tool's watcher reads it.
HOLD_SECONDS = 0.05
#: The variable a bx run is told the memory it was granted by, in MB.
GRANT_ENV = "BX_GRANT_MEM_MB"
#: Where the cgroups are, and the share of the line one ends a run at that a tool holds itself to.
CGROUP_ROOT = pathlib.Path("/sys/fs/cgroup")
CEILING_SHARE = 15 / 16
#: What tells a held tool it is stopped (none off POSIX, where none is held).
STOP_SIGNAL = getattr(signal, "SIGUSR2", 0)
#: Of the machine's memory, the share the held tools running on it may reserve between them
#: (`reserve`), and the variables that name another share (in MB) and another ledger directory.
MACHINE_SHARE = 0.5
SHARE_ENV = "WZ_TOOL_MEMORY_SHARE_MB"
LEDGER_ENV = "WZ_TOOL_MEMORY_LEDGER"
#: Set by a held tool for what it runs: a held tool inside another is inside its reservation.
HELD_ENV = "WZ_TOOL_MEMORY_HELD"
#: How long a tool waiting for the machine's share sleeps between looks.
WAIT_SECONDS = 0.25
#: prctl's option that names the signal a process gets when the thread that forked it ends.
PR_SET_PDEATHSIG = 1
PR_GET_PDEATHSIG = 2
#: A stopped tool past this many times its limit is ended at once.
HARD_FACTOR = 1.25
#: How often a measured child is read, and every how many reads its whole group.
POLL_SECONDS = 0.1
GROUP_POLLS = 5
DEFAULT_CAP_MB = 4096
DEFAULT_TIMEOUT = 600.0
#: The directories --census walks.
CENSUS_DIRS = ("scripts/lib", "scripts/host-bench")
_FLAG = re.compile(r"""["'](--[a-z][a-z0-9-]*)["']""")
_HEADER = re.compile(r'\[tool\."([^"\\]+)"\]')
_INT = re.compile(r"mem_mb = ([1-9][0-9]*)")
_WHERE = re.compile(r'where = "([a-z]+)"')


class Malformed(ValueError):
    """A text that is not a table of budgets in its one form."""


class OverBudget(SystemExit):
    """What is raised, once, in a held tool past its budget."""


@dataclass(frozen=True)
class Budget:
    name: str
    mem_mb: int
    where: str
    comments: tuple[str, ...] = ()

    @property
    def script(self) -> str:
        return self.name.split(" ", 1)[0]

    @property
    def flag(self) -> str | None:
        words = self.name.split(" ", 1)
        return words[1] if len(words) == 2 else None


def render(header: tuple[str, ...], budgets: list[Budget]) -> str:
    lines = [*header]
    for b in budgets:
        if lines:
            lines.append("")
        lines += [*b.comments, f'[tool."{b.name}"]', f"mem_mb = {b.mem_mb}", f'where = "{b.where}"']
    return "\n".join(lines) + "\n"


def parse(text: str) -> tuple[tuple[str, ...], list[Budget]]:
    """The header comments and the budgets of a table; `Malformed`, naming the line, for any text
    `render` would not write."""
    lines = text.split("\n")
    if lines[-1] != "":
        raise Malformed("the text does not end in a line end")
    lines.pop()
    n = 0
    header: list[str] = []
    while n < len(lines) and lines[n].startswith("#"):
        header.append(lines[n])
        n += 1
    budgets: list[Budget] = []
    while n < len(lines):
        if lines[n] != "" and (header or budgets):
            raise Malformed(f"line {n + 1}: a table follows one blank line")
        n += 1 if lines[n] == "" else 0
        comments = []
        while n < len(lines) and lines[n].startswith("#"):
            comments.append(lines[n])
            n += 1
        if n + 3 > len(lines):
            raise Malformed(f"line {n + 1}: a table is its header, mem_mb and where")
        head, mem, where = _HEADER.fullmatch(lines[n]), _INT.fullmatch(lines[n + 1]), _WHERE.fullmatch(lines[n + 2])
        if not head:
            raise Malformed(f'line {n + 1}: no [tool."<script> <flag>"] header')
        if not mem:
            raise Malformed(f"line {n + 2}: no mem_mb = <whole MB above 0>")
        if not where or where.group(1) not in WHERE:
            raise Malformed(f'line {n + 3}: no where = "local" or "bx"')
        name = head.group(1)
        words = name.split(" ")
        if not re.fullmatch(r"[a-z0-9_]+\.py", words[0]) or len(words) > 2 or (
                len(words) == 2 and not re.fullmatch(r"--[a-z][a-z0-9-]*", words[1])):
            raise Malformed(f"line {n + 1}: {name!r} is no script of scripts/lib with at most one flag")
        if budgets and name <= budgets[-1].name:
            raise Malformed(f"line {n + 1}: {name!r} does not sort after {budgets[-1].name!r}")
        budgets.append(Budget(name, int(mem.group(1)), where.group(1), tuple(comments)))
        n += 3
    if render(tuple(header), budgets) != text:
        raise Malformed("the blank lines are not where the form puts them")
    return tuple(header), budgets


def read_table(root: pathlib.Path = ROOT) -> dict[str, Budget]:
    return {b.name: b for b in parse((root / TABLE).read_text(encoding="utf-8"))[1]}


def budget_of(budgets: dict[str, Budget], script: str, args: list[str]) -> Budget | None:
    """The budget of a run: the table of the first argument that names one, else the script's own."""
    for word in args:
        if f"{script} {word}" in budgets:
            return budgets[f"{script} {word}"]
    return budgets.get(script)


# -- reading a process ------------------------------------------------------------------------------


def _read(path: str) -> bytes:
    """A /proc or cgroup file; empty once it has gone."""
    try:
        fd = os.open(path, os.O_RDONLY)
    except OSError:
        return b""
    try:
        chunks = []
        while True:
            chunk = os.read(fd, 1 << 16)
            if not chunk:
                return b"".join(chunks)
            chunks.append(chunk)
    except OSError:
        return b""
    finally:
        os.close(fd)


def _fields(data: bytes, names: tuple[bytes, ...]) -> dict[bytes, int]:
    out = {}
    for line in data.split(b"\n"):
        name, _, rest = line.partition(b":")
        if name in names:
            out[name] = int(rest.split()[0])
    return out


def _status_kb(pid: int) -> tuple[int, int]:
    """A process's resident peak (VmHWM) and its resident anonymous memory and swap, in KB."""
    f = _fields(_read(f"/proc/{pid}/status"), (b"VmHWM", b"RssAnon", b"VmSwap"))
    return f.get(b"VmHWM", 0), f.get(b"RssAnon", 0) + f.get(b"VmSwap", 0)


def _pss_kb(pid: int) -> int:
    """A process's proportional anonymous memory and swap, in KB: a page it shares with N others is
    a (N+1)th of a page here."""
    f = _fields(_read(f"/proc/{pid}/smaps_rollup"), (b"Pss_Anon", b"SwapPss"))
    return f.get(b"Pss_Anon", 0) + f.get(b"SwapPss", 0)


def _children(pid: int) -> list[int]:
    out = []
    for task in os.listdir(f"/proc/{pid}/task") if os.path.isdir(f"/proc/{pid}/task") else ():
        out += [int(c) for c in _read(f"/proc/{pid}/task/{task}/children").split()]
    return out


def _descendants(pid: int) -> list[int]:
    out, todo = [], [pid]
    while todo:
        for child in _children(todo.pop()):
            out.append(child)
            todo.append(child)
    return out


def _group_parts(root: int, forks_only: bool) -> list[tuple[int, int, bytes]]:
    """(KB, pid, command line) of `root` and each descendant: its proportional anonymous memory and
    swap; with `forks_only`, of those that still run `root`'s command line (its forks, not the
    programs it runs)."""
    line = _read(f"/proc/{root}/cmdline")
    out = []
    for pid in [root, *_descendants(root)]:
        argv = _read(f"/proc/{pid}/cmdline")
        if pid == root or not forks_only or argv == line:
            out.append((_pss_kb(pid), pid, argv))
    return out


def _group_kb(root: int) -> int:
    """What a budget holds: `root` and its forks, in KB."""
    return sum(kb for kb, _, _ in _group_parts(root, True))


def _named(parts: list[tuple[int, int, bytes]], root_line: bytes, most: int = 6) -> str:
    """The largest of `parts` as `MB name`, a fork of the root named `fork`, then how many more."""
    named = []
    for kb, pid, argv in sorted(parts, reverse=True):
        words = [w.decode(errors="replace") for w in argv.split(b"\0") if w]
        if argv == root_line:
            name = "self" if not named and pid == min(p for _, p, _ in parts) else "fork"
        else:
            name = " ".join(os.path.basename(w) if "/" in w else w for w in words[:3])[:60] or str(pid)
        named.append(f"{kb // 1024} MB {name}")
    rest = len(named) - most
    return ", ".join(named[:most]) + (f", {rest} more" if rest > 0 else "")


# -- held while it runs ------------------------------------------------------------------------------

_HELD: dict[str, object] = {}


def ceiling_mb(proc_cgroup: str, root: pathlib.Path, own_kb: int) -> int | None:
    """The line the cgroups of this process end it at, in MB: of each level from its own up that sets a
    `memory.max`, that max less what the rest of the level holds (its `memory.current` less `own_kb`,
    this process's); the tightest. None where no level sets one (or no cgroup v2 is named)."""
    found = re.search(r"^0::(/\S*)$", proc_cgroup, re.MULTILINE)
    if found is None:
        return None
    parts = [p for p in found.group(1).split("/") if p]
    lines = []
    for n in range(len(parts), -1, -1):
        level = root.joinpath(*parts[:n])
        most = _read(str(level / "memory.max")).strip()
        used = _read(str(level / "memory.current")).strip()
        if most.isdigit() and used.isdigit():
            lines.append(int(most) - max(0, int(used) - own_kb * 1024))
    return max(0, min(lines)) >> 20 if lines else None


def limit_mb(budget: Budget, ceiling: int | None = None) -> int:
    """What a run holds itself to: its budget, or `CEILING_SHARE` of the line its cgroup ends it at
    (`ceiling_mb`) where that is less. A bx grant is not a line: bx plans with it (bx RFC 0007)."""
    if ceiling:
        return max(1, min(budget.mem_mb, int(ceiling * CEILING_SHARE)))
    return budget.mem_mb


def hold(script: str, argv: list[str] | None = None, root: pathlib.Path | None = None) -> int:
    """Hold this process and its forks under the budget of this run of `script` (its `__file__`); the
    MB it holds itself to. Called from the main thread, first. A tool with no table is a
    `LookupError` its author meets on its first run."""
    path = pathlib.Path(script).resolve()
    base = root if root is not None else path.parents[2]
    name = path.name
    argv = sys.argv[1:] if argv is None else argv
    if not (base / TABLE).is_file():
        # A copy of the tool outside its tree (a selftest's scratch tree): no table, nothing held.
        return 0
    budget = budget_of(read_table(base), name, argv)
    if budget is None:
        raise LookupError(f"{name} holds itself to its budget, and {TABLE} has no table "
                          f'[tool."{name}"] or [tool."{name} <flag>"] for this run')
    owner = os.getpid()
    if not sys.platform.startswith("linux") or not os.path.exists(f"/proc/{owner}/status"):
        # No /proc to read (Windows, macOS): the budget is read and not held there.
        return budget.mem_mb
    mb = limit_mb(budget, ceiling_mb(_read("/proc/self/cgroup").decode(errors="replace"), CGROUP_ROOT,
                                     _status_kb(owner)[1]))
    if not os.environ.get(GRANT_ENV) and not os.environ.get(HELD_ENV):
        # A bx run was admitted by bx; a tool another held tool runs is inside that one's.
        reserve(budget.name, mb)
        atexit.register(unreserve)
    os.environ[HELD_ENV] = str(owner)
    sites = os.environ.get(SITES_ENV, "")
    if sites.isdigit() and int(sites):
        _trace(budget.name, int(sites))
    _prctl()
    state = {"over": False, "parent": owner}
    _HELD.update(budget=budget, owner=owner, limit_mb=mb, watched=_start_watcher(owner, mb, budget.name))

    def stop(signum: int, _frame: object) -> None:
        # Once: the watcher goes on telling it, which from here on interrupts nothing.
        signal.signal(signum, signal.SIG_IGN)
        state["over"] = True
        raise OverBudget(OVER_BUDGET)

    def forking() -> None:
        state["parent"] = os.getpid()

    def forked() -> None:
        # A fork ends with the process that forked it, and is ended by a SIGTERM (a pool's
        # terminate). It lets go of what the watcher takes for the tool's life.
        die_with_parent(state["parent"])
        signal.signal(signal.SIGTERM, signal.SIG_DFL)
        release()

    def terminated(signum: int, _frame: object) -> None:
        # Ended from outside: what it runs is told to end too, not left running under init, and
        # its own finally blocks run.
        for pid in _descendants(os.getpid()):
            with contextlib.suppress(OSError):
                os.kill(pid, signal.SIGTERM)
        raise SystemExit(128 + signum)

    def ended() -> None:
        # A tool stopped past its limit ends OVER_BUDGET though it caught the stop and ended well:
        # what it made is short of what it was asked.
        if state["over"] and os.getpid() == owner:
            with contextlib.suppress(Exception):
                unreserve()
            for stream in (sys.stdout, sys.stderr):
                with contextlib.suppress(Exception):
                    stream.flush()
            os._exit(OVER_BUDGET)

    atexit.register(ended)
    signal.signal(STOP_SIGNAL, stop)
    signal.signal(signal.SIGTERM, terminated)
    os.register_at_fork(before=forking, after_in_child=forked)
    atexit.register(release)
    return mb


def _trace(name: str, most: int) -> None:
    """Trace what this process allocates from here on, and write the `most` lines that hold most of
    it at its exit or on SIGUSR1, which ends it."""
    import tracemalloc  # noqa: PLC0415 -- a tracer no other run loads

    me = os.getpid()
    tracemalloc.start()

    def sites() -> None:
        if os.getpid() != me or not tracemalloc.is_tracing():
            return
        stats = tracemalloc.take_snapshot().statistics("lineno")
        tracemalloc.stop()
        os.write(2, (f"{name}: {sum(s.size for s in stats) >> 20} MB traced, held most by:\n" + "".join(
            f"  {s.size >> 10:8d} KB {s.count:9d} blocks  {s.traceback}\n" for s in stats[:most])).encode())

    def asked(_signum: int, _frame: object) -> None:
        sites()
        os._exit(OVER_BUDGET)

    signal.signal(signal.SIGUSR1, asked)
    atexit.register(sites)


def _start_watcher(owner: int, mb: int, name: str) -> int:
    """Start `_watch` in a process of its own, no child of the tool (which may wait for any child it
    has); the end of a pipe the tool holds while it is to be watched."""
    ended, held = os.pipe()
    first = os.fork()
    if first == 0:
        try:
            if os.fork() == 0:
                # It holds nothing of the tool's open but its stderr: a reader of a pipe the tool
                # was given waits for the tool alone.
                quiet = os.open(os.devnull, os.O_RDWR)
                os.dup2(quiet, 0)
                os.dup2(quiet, 1)
                for fd in [int(n) for n in os.listdir("/proc/self/fd")]:
                    if fd > 2 and fd != ended:
                        with contextlib.suppress(OSError):
                            os.close(fd)
                _watch(ended, owner, mb, name)
        finally:
            os._exit(0)
    os.close(ended)
    os.waitpid(first, 0)
    return held


def _watch(ended: int, owner: int, mb: int, name: str) -> None:
    """Until the pipe `ended` ends with the tool `owner`: read what it and its forks hold every
    `HOLD_SECONDS` (less often where the reading itself takes long, as the proportional sum of
    gigabytes does). The first time they hold more than `mb`, end what the tool runs and tell it
    (`STOP_SIGNAL`), which it heeds once; past `HARD_FACTOR` times that, end it."""
    told = False
    killed: set[int] = set()
    took = 0.0
    while not select.select([ended], [], [], max(HOLD_SECONDS, min(took, 1.0)))[0]:
        start = time.monotonic()
        line = _read(f"/proc/{owner}/cmdline")
        pids = [owner, *(p for p in _descendants(owner) if p not in killed and _read(f"/proc/{p}/cmdline") == line)]
        held = sum(_status_kb(p)[1] for p in pids)
        if held > mb * 1024 and len(pids) > 1:
            # Forks share pages, which that sum counts once each.
            held = sum(_pss_kb(p) for p in pids)
        took = time.monotonic() - start
        if told:
            # A signal that comes as the tool enters a sleep or a wait is not seen before that ends.
            with contextlib.suppress(OSError):
                os.kill(owner, STOP_SIGNAL)
        if held <= mb * 1024 * (HARD_FACTOR if told else 1):
            continue
        # What it runs ends first: a pool's workers left running while the tool's finally blocks
        # wait on them go on growing past the limit (a pool of 15 took a 16 GB grant so), and
        # what they make is not used by a tool that is ending.
        for pid in _descendants(owner):
            # One takes a while to give back what it held.
            killed.add(pid)
            with contextlib.suppress(OSError):
                os.kill(pid, signal.SIGKILL)
        said = (f"still {held // 1024} MB; ended" if told else
                f"holds {held // 1024} MB with its forks, over the {mb} MB it holds itself to ({TABLE}); "
                f"stopped with what it runs (docs/design/tool-memory-budgets.md)")
        with contextlib.suppress(OSError):
            os.write(2, f"{name}: {said}\n".encode())
        with contextlib.suppress(OSError):
            os.kill(owner, signal.SIGKILL if told else STOP_SIGNAL)
        if told:
            return
        told = True


_PRCTL: list = []


def _prctl():  # noqa: ANN202 -- a ctypes function, or None
    """libc's prctl, loaded once (before a fork, by `hold`), or None off Linux."""
    if not _PRCTL:
        found = None
        if sys.platform.startswith("linux"):
            try:
                import ctypes  # noqa: PLC0415 -- held tools on Linux only

                found = ctypes.CDLL(None, use_errno=True).prctl
            except (OSError, AttributeError):
                found = None
        _PRCTL.append(found)
    return _PRCTL[0]


def die_with_parent(parent: int) -> None:
    """In a forked worker: have the kernel end it when `parent` (the process that forked it) ends,
    and end now if `parent` is already gone. Off Linux, nothing."""
    prctl = _prctl()
    if prctl is None:
        return
    prctl(PR_SET_PDEATHSIG, signal.SIGKILL, 0, 0, 0)
    if os.getppid() != parent:
        os._exit(1)


def death_signal() -> int | None:
    """The signal this process gets when its parent ends (0: none), None off Linux."""
    prctl = _prctl()
    if prctl is None:
        return None
    import ctypes  # noqa: PLC0415

    got = ctypes.c_int(0)
    prctl(PR_GET_PDEATHSIG, ctypes.byref(got), 0, 0, 0)
    return got.value


def _started(pid: int) -> str:
    """A process's start time (its /proc stat field 22), which a reused pid does not share."""
    fields = _read(f"/proc/{pid}/stat").rpartition(b")")[2].split()
    return fields[19].decode() if len(fields) > 19 else ""


def _ledger(env: dict[str, str] | None = None) -> str:
    env = os.environ if env is None else env
    if env.get(LEDGER_ENV):
        return env[LEDGER_ENV]
    runtime = env.get("XDG_RUNTIME_DIR")
    if not runtime:
        import tempfile  # noqa: PLC0415 -- only where the session names no runtime directory
        runtime = tempfile.gettempdir()
    return os.path.join(runtime, f"wz-tool-memory-{os.getuid()}")


def share_mb(env: dict[str, str] | None = None) -> int:
    """The MB the held tools of this machine may reserve between them."""
    asked = (os.environ if env is None else env).get(SHARE_ENV, "")
    if asked.isdigit() and int(asked) > 0:
        return int(asked)
    total = _fields(_read("/proc/meminfo"), (b"MemTotal",)).get(b"MemTotal", 0)
    return int(total / 1024 * MACHINE_SHARE)


def _live(lines: list[str]) -> list[str]:
    out = []
    for line in lines:
        words = line.split()
        if len(words) >= 3 and words[0].isdigit() and words[2].isdigit() and _started(int(words[0])) == words[1]:
            out.append(line)
    return out


def reserve(name: str, mb: int) -> None:
    """Wait until this machine's held tools reserve no more than `share_mb` with this one's `mb`,
    then reserve it, in one ledger every tool of the machine reads under a lock: a caller that
    starts a tool once per commit and lane starts as many as the machine holds, the rest waiting,
    whoever the caller is. A reservation of a process that has ended is no reservation; a tool
    with no other live reservation is let in whatever its size."""
    import fcntl  # noqa: PLC0415 -- POSIX; hold reaches here only where /proc is

    directory = _ledger()
    os.makedirs(directory, exist_ok=True)
    path = os.path.join(directory, "ledger")
    mine = f"{os.getpid()} {_started(os.getpid())} {mb} {name}"
    share = share_mb()
    said = False
    while True:
        with open(path, "a+", encoding="utf-8") as ledger:
            fcntl.flock(ledger, fcntl.LOCK_EX)
            ledger.seek(0)
            live = _live(ledger.read().splitlines())
            held = sum(int(line.split()[2]) for line in live)
            admitted = not live or held + mb <= share
            ledger.seek(0)
            ledger.truncate()
            ledger.write("".join(f"{line}\n" for line in live + ([mine] if admitted else [])))
        if admitted:
            return
        if not said:
            os.write(2, (f"{name}: waits for {mb} MB of the {share} MB this machine's tools may hold; "
                         f"{held} MB are held by {len(live)} ({path})\n").encode())
            said = True
        time.sleep(WAIT_SECONDS)


def unreserve() -> None:
    """Take this process's reservation out of the ledger (at exit)."""
    import fcntl  # noqa: PLC0415

    path = os.path.join(_ledger(), "ledger")
    me = f"{os.getpid()} "
    try:
        with open(path, "r+", encoding="utf-8") as ledger:
            fcntl.flock(ledger, fcntl.LOCK_EX)
            kept = [line for line in ledger.read().splitlines() if not line.startswith(me)]
            ledger.seek(0)
            ledger.truncate()
            ledger.write("".join(f"{line}\n" for line in kept))
    except OSError:
        pass


def release() -> None:
    """End the watching of this process: at its exit."""
    fd = _HELD.pop("watched", None)
    if isinstance(fd, int):
        with contextlib.suppress(OSError):
            os.close(fd)


def room_mb() -> int:
    """What this tool may still take: what it holds itself to less what it and its forks hold now
    (0 when over, or when it is not held)."""
    mb = _HELD.get("limit_mb")
    if not isinstance(mb, int):
        return 0
    held = _group_kb(int(_HELD["owner"])) // 1024  # type: ignore[arg-type]
    return max(0, mb - held)


def room_for(most: int, per_mb: int) -> int:
    """How many more workers of about `per_mb` each a held tool has room for now, 0 to `most`;
    `most` where the tool is not held."""
    if not isinstance(_HELD.get("limit_mb"), int):
        return most
    return max(0, min(most, room_mb() // max(per_mb, 1)))


def pss_mb(pid: int) -> int:
    """A process's proportional anonymous memory and swap, in MB: what one more like it costs."""
    return _pss_kb(pid) // 1024


def pool_size(most: int, per_mb: int) -> int:
    """How many workers of about `per_mb` each a held tool has room for beside what it holds now:
    at most `most`, at least 1; `most` where the tool is not held. A forked worker comes to hold,
    as its own, each page of its parent it touches (a reference count is a write)."""
    if not isinstance(_HELD.get("limit_mb"), int):
        return most
    return max(1, min(most, room_mb() // max(per_mb, 1)))


# -- measured ----------------------------------------------------------------------------------------

#: With `--sites N`: the N source lines whose allocations a held tool holds most, the measured one
#: and each it runs, written when it ends or is stopped past the cap (asked with SIGUSR1 first).
SITES_ENV = "WZ_TOOL_MEMORY_SITES"
#: How long a run stopped past its cap has to write its sites before it is killed.
SITES_SECONDS = 120.0

# The child: run the script as __main__ and, at exit, write its own peak (KB) to the pipe, which
# ru_maxrss is not: the kernel starts it at what the process that started this one held.
_BOOT = (
    "import atexit, os, re, runpy, sys\n"
    "fd = int(sys.argv[1]); script = sys.argv[2]\n"
    "sys.argv = [script] + sys.argv[3:]\n"
    "sys.path.insert(0, os.path.dirname(os.path.abspath(script)))\n"
    "def peak():\n"
    "    try:\n"
    "        with open('/proc/self/status', encoding='ascii', errors='replace') as status:\n"
    "            return int(re.search(r'VmHWM:\\s+(\\d+)', status.read()).group(1))\n"
    "    except (OSError, AttributeError):\n"
    "        import resource\n"
    "        return resource.getrusage(resource.RUSAGE_SELF).ru_maxrss\n"
    "atexit.register(lambda: os.write(fd, b'%d\\n' % peak()))\n"
    "runpy.run_path(script, run_name='__main__')\n"
)


@dataclass(frozen=True)
class Measured:
    """One run: `peak_kb` the child's own resident peak, `held_kb` the most anonymous memory and
    swap it held, `forks_kb` the most it and its forks held (proportionally: what its budget
    holds), `group_kb` the most its whole group held (the programs it runs too), `biggest` its
    largest processes when the group held most, `rc` its status (None when stopped), `stopped` why
    ("" when it ended by itself). `peak_mb` is what the budget is judged against, as `hold` counts
    it: the tool and its forks."""
    peak_kb: int
    held_kb: int
    forks_kb: int
    group_kb: int
    rc: int | None
    stopped: str
    seconds: float
    biggest: str = ""

    @property
    def peak_mb(self) -> float:
        return max(self.peak_kb, self.held_kb, self.forks_kb) / 1024


def measure(script: str, args: list[str], cap_mb: int = DEFAULT_CAP_MB,
            timeout: float = DEFAULT_TIMEOUT, cwd: pathlib.Path = ROOT,
            out: int | None = subprocess.DEVNULL, sites: int = 0) -> Measured:
    """Run `python3 SCRIPT ARGS` from `cwd` and measure it (above); with `sites`, the run and
    each held tool it runs write the `sites` source lines that hold most of what they allocated
    (`SITES_ENV`) to `out`."""
    read_end, write_end = os.pipe()
    start = time.monotonic()
    try:
        # The run is judged against its own table, and reserves its own share of the machine: a
        # grant or a reservation this process was given is its own, not the measured tool's.
        env = {k: v for k, v in os.environ.items() if k not in (GRANT_ENV, HELD_ENV, SITES_ENV)}
        if sites:
            env[SITES_ENV] = str(sites)
        child = subprocess.Popen([sys.executable, "-I", "-c", _BOOT, str(write_end), script, *args],
                                 cwd=cwd, stdin=subprocess.DEVNULL, stdout=out, stderr=out, env=env,
                                 pass_fds=(write_end,), start_new_session=True)
    finally:
        os.close(write_end)
    hwm = held = forks = group = polls = 0
    stopped = biggest = ""
    line = b""
    while child.poll() is None:
        now_hwm, now_held = _status_kb(child.pid)
        hwm, held = max(hwm, now_hwm), max(held, now_held)
        if polls % GROUP_POLLS == 0:
            line = line or _read(f"/proc/{child.pid}/cmdline")
            parts = _group_parts(child.pid, False)
            now = sum(kb for kb, _, _ in parts)
            if now > group:
                group, biggest = now, _named(parts, line)
            forks = max(forks, sum(kb for kb, _, argv in parts if argv == line))
        polls += 1
        if max(held, group) > cap_mb * 1024:
            stopped = f"held {max(held, group) // 1024} MB, over the cap of {cap_mb} MB"
        elif time.monotonic() - start > timeout:
            stopped = f"ran past {timeout:g} s"
        if stopped:
            if sites:
                asked = [child.pid, *_descendants(child.pid)]
                for pid in asked:
                    with contextlib.suppress(OSError):
                        os.kill(pid, signal.SIGUSR1)
                until = time.monotonic() + SITES_SECONDS
                while time.monotonic() < until and (child.poll() is None or any(_read(f"/proc/{p}/cmdline") for p in asked)):
                    time.sleep(POLL_SECONDS)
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
    return Measured(peak, held, forks, group, None if stopped else child.returncode, stopped, seconds, biggest)


def verdict(name: str, mem_mb: int, got: Measured) -> str | None:
    """What is wrong with a measured run's memory, None when nothing is. A run that failed on its
    own is its own lane's red, not this gate's: what it held is judged all the same."""
    if got.stopped:
        return f"{name}: stopped, {got.stopped}"
    if got.rc in (OVER_BUDGET, KILLED):
        return f"{name}: ended {got.rc}, stopped by its own budget of {mem_mb} MB ({TABLE})"
    if got.peak_mb > mem_mb:
        return (f"{name}: held {got.peak_mb:.0f} MB, over its budget of {mem_mb} MB ({TABLE}); a tool "
                f"that grows with its input reads it as a stream (docs/design/tool-memory-budgets.md)")
    return None


def main_block(text: str) -> list[ast.stmt] | None:
    """The statements of a module's own `if __name__ == "__main__":` block, None where it has none: read
    as Python, so a block written inside a string (a fixture) is no block."""
    try:
        tree = ast.parse(text)
    except SyntaxError:
        return None
    blocks = [n.body for n in tree.body if isinstance(n, ast.If) and isinstance(n.test, ast.Compare)
              and isinstance(n.test.left, ast.Name) and n.test.left.id == "__name__"
              and len(n.test.ops) == 1 and isinstance(n.test.ops[0], ast.Eq)
              and isinstance(n.test.comparators[0], ast.Constant) and n.test.comparators[0].value == "__main__"]
    return blocks[-1] if blocks else None


def holds_first(block: list[ast.stmt]) -> bool:
    """True where the block calls `tool_memory.hold(__file__)` before anything but imports and
    statements that put a path on sys.path."""
    for stmt in block:
        if isinstance(stmt, (ast.Import, ast.ImportFrom)):
            continue
        call = stmt.value if isinstance(stmt, ast.Expr) and isinstance(stmt.value, ast.Call) else None
        func = call.func if call is not None else None
        if not isinstance(func, ast.Attribute):
            return False
        owner = func.value
        if (isinstance(owner, ast.Attribute) and owner.attr == "path" and isinstance(owner.value, ast.Name)
                and owner.value.id == "sys"):
            continue
        if isinstance(owner, ast.Name) and owner.id == "tool_memory" and func.attr == "hold":
            return [ast.dump(a) for a in call.args] == [ast.dump(ast.Name("__file__", ast.Load()))]
        return False
    return False


def tools(root: pathlib.Path) -> dict[str, tuple[str, bool]]:
    """Each tool of scripts/lib (a module with a `__main__` block of its own), its text, and whether
    the block holds it first."""
    out = {}
    for path in sorted((root / LIB).glob("*.py")):
        text = path.read_text(encoding="utf-8", errors="replace")
        block = main_block(text)
        if block is not None:
            out[path.name] = (text, holds_first(block))
    return out


def table_findings(root: pathlib.Path, budgets: dict[str, Budget]) -> list[str]:
    found = []
    texts = tools(root)
    for name, (text, held) in texts.items():
        if name not in budgets:
            found.append(f'{name}: a tool with no [tool."{name}"] in {TABLE}')
        if name != pathlib.Path(__file__).name and not held:
            found.append(f"{name}: a tool whose __main__ does not call tool_memory.hold(__file__) first")
        if "--selftest" in _FLAG.findall(text) and f"{name} --selftest" not in budgets:
            found.append(f'{name}: has a --selftest and no [tool."{name} --selftest"] in {TABLE}')
    for b in budgets.values():
        if b.script not in texts:
            found.append(f"{b.name}: names no tool of {LIB}")
        elif b.flag is not None and b.flag not in _FLAG.findall(texts[b.script][0]):
            found.append(f"{b.name}: {b.script} names no {b.flag}")
    return found


def changed_tools(root: pathlib.Path, base: str) -> set[str] | None:
    """The files of scripts/lib a change from `base` touches (committed or not); None when git
    cannot say, so every tool is measured. A change to the table measures every tool."""
    done = subprocess.run(["git", "-C", str(root), "diff", "--name-only", base, "--", LIB],
                          capture_output=True, text=True)
    if done.returncode != 0:
        return None
    return {pathlib.PurePosixPath(p).name for p in done.stdout.split()}


def check(root: pathlib.Path = ROOT, every: bool = True, base: str = "origin/main") -> list[str]:
    try:
        budgets = read_table(root)
    except (OSError, Malformed) as e:
        return [f"{TABLE}: {e}"]
    found = table_findings(root, budgets)
    touched = None if every else changed_tools(root, base)
    runs = [b for b in budgets.values()
            if b.flag == "--selftest" and b.where == "local" and (root / LIB / b.script).is_file()
            and (touched is None or b.script in touched or pathlib.Path(TABLE).name in touched)]
    if not runs:
        return found
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import concurrent.futures  # noqa: PLC0415 -- a held tool does not measure
    import jobs as wz_jobs  # noqa: PLC0415

    def run(b: Budget) -> Measured:
        return measure(f"{LIB}/{b.script}", ["--selftest"], cap_mb=max(4 * b.mem_mb, 512), cwd=root)

    # Side by side: a run's memory is its own and its forks', whatever runs beside it.
    with concurrent.futures.ThreadPoolExecutor(max_workers=wz_jobs.workers(len(runs))) as pool:
        for b, got in zip(runs, pool.map(run, runs)):
            print(f"  {got.peak_mb:7.0f} MB of {b.mem_mb:5d}  {got.seconds:6.1f} s  {b.name}"
                  + (f"  (ended {got.rc})" if got.rc not in (0, None) else ""), flush=True)
            finding = verdict(b.name, b.mem_mb, got)
            if finding:
                found.append(finding)
    return found


def census_commands(root: pathlib.Path = ROOT) -> list[tuple[str, list[str]]]:
    """Every `--selftest` and `--check` a script under `CENSUS_DIRS` names, sorted."""
    out = []
    for directory in CENSUS_DIRS:
        for path in sorted((root / directory).glob("*.py")):
            if path.name == pathlib.Path(__file__).name:
                continue
            modes = {f for f in _FLAG.findall(path.read_text(encoding="utf-8", errors="replace"))
                     if f in ("--selftest", "--check")}
            out.extend((f"{directory}/{path.name}", [mode]) for mode in sorted(modes, reverse=True))
    return out


def census(out_path: pathlib.Path | None, cap_mb: int, timeout: float, also: list[str]) -> int:
    """Measure each `also` command line, then every census command, one after another, a line each
    as it ends: own peak, most held, most it and its forks held, most the group held (KB), seconds,
    status, command."""
    sink = open(out_path, "w", encoding="utf-8", buffering=1) if out_path else None
    try:
        extra = [(words[0], words[1:]) for words in (line.split() for line in also) if words]
        for script, args in [*extra, *census_commands()]:
            got = measure(script, args, cap_mb=cap_mb, timeout=timeout)
            line = "\t".join((str(got.peak_kb), str(got.held_kb), str(got.forks_kb), str(got.group_kb),
                              f"{got.seconds:.1f}",
                              "stopped" if got.rc is None else str(got.rc), " ".join([script, *args]),
                              got.stopped))
            print(line.rstrip("\t"), flush=True)
            if sink:
                sink.write(line.rstrip("\t") + "\n")
    finally:
        if sink:
            sink.close()
    return 0


# -- selftest ----------------------------------------------------------------------------------------


def selftest() -> int:
    import tempfile  # noqa: PLC0415 -- only the selftest makes a tree; a held tool does not pay for it

    failures = cases = 0

    def expect(what: str, ok: bool, got: object = None) -> None:
        nonlocal failures, cases
        cases += 1
        if not ok:
            failures += 1
            print(f"tool_memory selftest: FAIL {what}: got {got!r}")

    here = pathlib.Path(__file__).resolve().parent

    def tool(body: str, holds: bool = True) -> str:
        """A tool of scripts/lib: `body` is its run, held when `holds`."""
        return (f"import sys\nsys.path.insert(0, {str(here)!r})\nimport tool_memory\n\n\ndef run():\n"
                + "".join(f"    {line}\n" for line in body.splitlines())
                + '\n\nif __name__ == "__main__":\n' + ("    tool_memory.hold(__file__)\n" if holds else "")
                + "    run()\n")

    grow = ("import time\nkept = []\nwhile True:\n    kept.append(bytearray(4 << 20))\n"
            "    for i in range(0, len(kept[-1]), 4096):\n        kept[-1][i] = 1\n    time.sleep(0.005)")

    def table(*rows: tuple[str, int, str]) -> str:
        return render(("# budgets",), [Budget(n, m, w) for n, m, w in rows])

    # The form.
    text = table(("a.py", 10, "local"), ("a.py --check", 20, "bx"), ("b_c.py --selftest", 5, "local"))
    head, budgets = parse(text)
    expect("a table reads back as it was written", head == ("# budgets",)
           and [(b.name, b.mem_mb, b.where) for b in budgets] == [("a.py", 10, "local"), ("a.py --check", 20, "bx"),
                                                                  ("b_c.py --selftest", 5, "local")], budgets)
    try:
        # 3.11 and on, so by name: the floor (3.10) has none and reads with parse.
        tomllib = importlib.import_module("tomllib")
        expect("tomllib reads the same tables", tomllib.loads(text)["tool"] == {
            b.name: {"mem_mb": b.mem_mb, "where": b.where} for b in budgets})
        if (ROOT / TABLE).is_file():
            expect("tomllib reads the tree's table as parse does",
                   tomllib.loads((ROOT / TABLE).read_text(encoding="utf-8"))["tool"] == {
                       b.name: {"mem_mb": b.mem_mb, "where": b.where} for b in read_table(ROOT).values()})
    except ModuleNotFoundError:
        pass
    for bad, why in ((text.replace("mem_mb = 10", "mem_mb = 0"), "a zero budget"),
                     (text.replace("mem_mb = 10", "mem_mb = 1.5"), "a fraction"),
                     (text.replace('where = "bx"', 'where = "pc2"'), "an unknown place"),
                     (text.replace('"a.py --check"', '"a.py --check --x"'), "two flags"),
                     (text.replace('"a.py"', '"../a.py"'), "a path"),
                     (text.replace('"b_c.py --selftest"', '"a.py --b"'), "an unsorted table"),
                     (text.replace("\n\n[tool.\"a.py --check\"]", "\n[tool.\"a.py --check\"]"), "a missing blank"),
                     (text + "x = 1\n", "a stray key"), (text[:-1], "no last line end")):
        try:
            parse(bad)
            expect(f"a table with {why} is refused", False, bad)
        except Malformed:
            expect(f"a table with {why} is refused", True)
    by_name = {b.name: b for b in budgets}
    expect("a run takes the table of its flag", budget_of(by_name, "a.py", ["x", "--check"]).mem_mb == 20)
    expect("a run of no flag of its own takes the tool's", budget_of(by_name, "a.py", ["--lanes"]).mem_mb == 10)
    expect("a tool of no table has none", budget_of(by_name, "z.py", []) is None)

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        # The selftest's tools reserve in a ledger of their own, not the machine's.
        held_env = {k: os.environ.pop(k) for k in (LEDGER_ENV, HELD_ENV, GRANT_ENV, SHARE_ENV) if k in os.environ}
        os.environ[LEDGER_ENV] = str(root / "ledger")
        lib = root / LIB
        lib.mkdir(parents=True)
        (lib / "tool_budgets.toml").write_text(table(
            ("balloons.py", 4000, "local"), ("builds.py", 64, "local"), ("cleans.py", 100, "local"), ("decoy.py", 100, "local"), ("fails.py", 100, "local"), ("fails.py --selftest", 100, "local"),
            ("forks.py", 64, "local"), ("grows.py", 48, "local"), ("grows.py --selftest", 48, "local"), ("holds.py", 500, "local"),
            ("holds.py --big", 400, "local"), ("holds.py --selftest", 100, "local"),
            ("late.py", 100, "local"), ("lingers.py", 64, "local"), ("missing.py", 10, "local"), ("nester.py", 100, "local"), ("nohold.py", 100, "local"),
            ("nohold.py --check", 10, "local"), ("orphans.py", 100, "local"), ("pathed.py", 100, "local"), ("quiet.py", 100, "local"), ("sleeper.py", 100, "local"), ("spawns.py", 400, "local"), ("stampede.py", 150, "local"), ("swallows.py", 48, "local"),
            ("terminated.py", 400, "local"), ("waits.py", 64, "local")))
        # A tool that holds N MB of its own (--big: 72, else 8), for S seconds.
        (lib / "holds.py").write_text(tool(
            "import time\nwords = sys.argv[1:]\nn = 72 if '--big' in words else int(words[0]) if words[:1] and "
            "words[0].isdigit() else 8\nblock = bytearray(n << 20)\nfor i in range(0, len(block), 4096):\n"
            "    block[i] = 1\ntime.sleep(float(words[1]) if len(words) > 1 else 0)\nSELFTEST = '--selftest'"))
        (lib / "spawns.py").write_text(tool(
            "import pathlib, subprocess\nhere = pathlib.Path(__file__).parent\n"
            "subprocess.run([sys.executable, str(here / 'holds.py'), '96', '1.2'], check=True)"))
        # A tool that waits on a fork holding 96 MB for 20 s, its budget 64.
        (lib / "waits.py").write_text(tool(
            "import os, time\npid = os.fork()\nif pid == 0:\n    block = bytearray(b'1') * (96 << 20)\n"
            "    time.sleep(20)\n    os._exit(0)\nos.waitpid(pid, 0)"))
        # A tool of a 64 MB budget that runs a build: a program holding 96 MB for 2 s.
        (lib / "builds.py").write_text(tool(
            "import pathlib, subprocess\nhere = pathlib.Path(__file__).parent\n"
            "subprocess.run([sys.executable, str(here / 'sleeps.py'), '96', '2'], check=True)"))
        # A tool past its budget that swallows what it is told, its program's pid where the selftest
        # reads it.
        (lib / "lingers.py").write_text(tool(
            "import pathlib, subprocess\nhere = pathlib.Path(__file__).parent\n"
            "child = subprocess.Popen([sys.executable, str(here / 'holds.py'), '8', '30'])\n"
            "(here / 'lingers.pid').write_text(str(child.pid))\nwhile True:\n    try:\n"
            "        block = bytearray(72 << 20)\n        for i in range(0, len(block), 4096):\n            block[i] = 1\n"
            "        child.wait()\n        break\n    except BaseException:\n        pass"))
        # A tool that forks a worker and is killed: the worker's pid where the selftest reads it.
        (lib / "orphans.py").write_text(tool(
            "import os, pathlib, signal, time\npid = os.fork()\nif pid == 0:\n    time.sleep(30)\n    os._exit(0)\n"
            "(pathlib.Path(__file__).parent / 'orphans.pid').write_text(str(pid))\n"
            "os.kill(os.getpid(), signal.SIGKILL)"))
        # A tool whose three forks hold 100 MB each, its budget 150: in its finally block it writes
        # how many of them are still running a second after it was stopped.
        (lib / "stampede.py").write_text(tool(
            "import os, pathlib, time\nkids = []\nfor _ in range(3):\n    pid = os.fork()\n    if pid == 0:\n"
            "        kept = []\n        for _ in range(50):\n            kept.append(bytearray(2 << 20))\n"
            "            for i in range(0, 2 << 20, 4096):\n                kept[-1][i] = 1\n"
            "            time.sleep(0.01)\n        time.sleep(30)\n        os._exit(0)\n    kids.append(pid)\n"
            "try:\n    time.sleep(30)\nfinally:\n    alive = set(kids)\n    for _ in range(20):\n"
            "        alive = {k for k in alive if os.waitpid(k, os.WNOHANG) == (0, 0)}\n"
            "        if not alive:\n            break\n        time.sleep(0.05)\n"
            "    (pathlib.Path(__file__).parent / 'stampede.alive').write_text(str(len(alive)))"))
        # A tool that waits on a program for 30 s; the selftest ends it with SIGTERM.
        (lib / "terminated.py").write_text(tool(
            "import pathlib, subprocess\nhere = pathlib.Path(__file__).parent\n"
            "child = subprocess.Popen([sys.executable, str(here / 'holds.py'), '8', '30'])\n"
            "(here / 'terminated.pid').write_text(str(child.pid))\nchild.wait()"))
        # A tool that says whether it has a timer, a thread of its own or a child it did not start.
        (lib / "quiet.py").write_text(tool(
            "import os, signal, threading\nprint(signal.getitimer(signal.ITIMER_REAL) == (0.0, 0.0),"
            " signal.getitimer(signal.ITIMER_PROF) == (0.0, 0.0), threading.active_count() == 1)\n"
            "try:\n    os.waitpid(-1, os.WNOHANG)\n    print(False)\nexcept ChildProcessError:\n    print(True)"))
        # A tool past its 100 MB whose finally block works for half a second holding 110, unlinking
        # files, and writes 'done' when it is through.
        (lib / "cleans.py").write_text(tool(
            "import os, pathlib, shutil, tempfile, time\ntry:\n    block = bytearray(b'1') * (103 << 20)\n"
            "    time.sleep(60)\nfinally:\n    end = time.monotonic() + 0.5\n    while time.monotonic() < end:\n"
            "        scratch = tempfile.mkdtemp(dir=pathlib.Path(__file__).parent)\n        for n in range(20):\n"
            "            open(os.path.join(scratch, str(n)), 'w').close()\n        shutil.rmtree(scratch)\n"
            "    (pathlib.Path(__file__).parent / 'cleans.done').write_text('done')"))
        (lib / "sleeper.py").write_text(tool("import time\ntime.sleep(float(sys.argv[1]))"))
        # A tool whose read is interrupted by the next tick, as a read of a large process tree on
        # a loaded machine is: each read it makes calls the handler again, and it prints how many.
        (lib / "reenters.py").write_text(tool(
            "import signal\nsignal.setitimer(signal.ITIMER_REAL, 0)\nread = signal.getsignal(signal.SIGALRM)\n"
            "depth = [0]\nown = tool_memory._status_kb\ndef ticked(pid):\n    depth[0] += 1\n"
            "    if depth[0] < 200:\n        read(signal.SIGALRM, None)\n    return own(pid)\n"
            "tool_memory._status_kb = ticked\nread(signal.SIGALRM, None)\nprint(depth[0])"))
        (lib / "nester.py").write_text(tool(
            "import pathlib, subprocess\nhere = pathlib.Path(__file__).parent\n"
            "sys.exit(subprocess.run([sys.executable, str(here / 'sleeper.py'), '0']).returncode)"))
        (lib / "balloons.py").write_text(tool(grow))
        (lib / "grows.py").write_text(tool(grow + "\nSELFTEST = '--selftest'"))
        (lib / "swallows.py").write_text(tool(
            "kept = []\nwhile True:\n    try:\n        kept.append(bytearray(4 << 20))\n"
            "        for i in range(0, len(kept[-1]), 4096):\n            kept[-1][i] = 1\n"
            "    except BaseException:\n        pass"))
        # A tool of 40 MB that forks a worker; the worker writes its copy and then works for a while.
        (lib / "forks.py").write_text(tool(
            "import os, time\nblock = bytearray(40 << 20)\nfor i in range(0, len(block), 4096):\n"
            "    block[i] = 1\npid = os.fork()\nif pid == 0:\n    for i in range(0, len(block), 4096):\n"
            "        block[i] = 2\n    start = time.process_time()\n    while time.process_time() - start < 4:\n"
            "        pass\n    os._exit(0)\n_, status = os.waitpid(pid, 0)\n"
            "sys.exit(os.waitstatus_to_exitcode(status))"))
        (lib / "fails.py").write_text(tool("SELFTEST = '--selftest'\nsys.exit(3)"))
        (lib / "nohold.py").write_text(tool("CHECK = '--check'", holds=False))
        (lib / "norow.py").write_text(tool("pass"))
        (lib / "helper.py").write_text("VALUE = 1\n")
        # A tool whose fixture string holds a held main block, and whose own block holds nothing.
        (lib / "decoy.py").write_text(tool("pass", holds=False).replace(
            "def run():", "FIXTURE = '''\nif __name__ == \"__main__\":\n    tool_memory.hold(__file__)\n'''\n\n\ndef run():"))
        # A tool that puts its directory on sys.path in its block before it holds itself: no finding.
        (lib / "pathed.py").write_text(tool("pass").replace(
            '    tool_memory.hold(__file__)\n',
            '    sys.path.insert(0, str(__import__("pathlib").Path(__file__).resolve().parent))\n'
            '    tool_memory.hold(__file__)\n'))
        # A tool that works before it holds itself.
        (lib / "late.py").write_text(tool("pass").replace("    tool_memory.hold(__file__)\n",
                                                          "    run()\n    tool_memory.hold(__file__)\n"))
        (lib / "untested.py").write_text(tool("SELFTEST = '--selftest'"))
        (lib / "sleeps.py").write_text(
            "import sys, time\nblock = bytearray(int((sys.argv[1:] or [0])[0]) << 20)\nfor i in range(0, len(block), 4096):\n"
            "    block[i] = 1\ntime.sleep(float((sys.argv[2:] or [30])[0]))\n")

        small = measure(f"{LIB}/holds.py", [], cwd=root)
        large = measure(f"{LIB}/holds.py", ["--big"], cwd=root)
        # Red if the child's peak were not read: both would read the same.
        expect("a tool holding 64 MB more is measured 64 MB higher, within 8",
               56 <= large.peak_kb / 1024 - small.peak_kb / 1024 <= 72, (small, large))
        expect("a tool that ends by itself has its status and no stop", large.rc == 0 and not large.stopped,
               large)
        spawned = measure(f"{LIB}/spawns.py", [], cwd=root)
        # Red if the own peak began at what the measuring process held (ru_maxrss does): a check
        # that had grown to 100 MB measured every selftest at 100 MB.
        ballast = bytearray(b"\1") * (160 << 20)
        beside = measure(f"{LIB}/holds.py", [], cwd=root)
        del ballast
        expect("a tool is measured alike by a process that holds much",
               abs(beside.peak_kb - small.peak_kb) < 16 << 10, (small, beside))
        # Red if the own peak counted the tool's children (RUSAGE_BOTH, or a wait4 rusage).
        expect("memory a tool's child holds is not its own peak", spawned.rc == 0
               and spawned.peak_kb < small.peak_kb + (40 << 10), (small, spawned))
        # Red if the group were not read: the child's 96 MB would be seen nowhere.
        expect("memory a tool's child holds is its group's", spawned.group_kb >= 80 << 10, spawned)
        # Red if the group's largest were not named: the 96 MB child is a program, not a fork.
        expect("the group's largest process at its peak is named by its program",
               spawned.biggest.split(", ")[0].endswith("holds.py 96"), spawned)
        # Red if the budget judged what a program the tool runs holds: a build's compilers hold more
        # than any reading of the tool bounds.
        expect("memory a program the tool runs holds is not what its budget judges",
               spawned.peak_mb < small.peak_mb + 40, spawned)
        capped = measure(f"{LIB}/balloons.py", [], cap_mb=64, cwd=root)
        expect("a run past the cap is stopped, its status None", capped.rc is None
               and "over the cap of 64 MB" in capped.stopped, capped)
        # Red if a run stopped past its cap died before naming where it held its memory.
        with tempfile.TemporaryFile() as said:
            sited = measure(f"{LIB}/balloons.py", [], cap_mb=64, cwd=root, out=said.fileno(), sites=3)
            said.seek(0)
            told = said.read().decode(errors="replace")
        expect("a run stopped past its cap names the lines that hold its memory", sited.rc is None
               and "held most by:" in told and "balloons.py:" in told, told[-400:])
        # Red if a tool the measured one runs were not traced: what a run holds is often there.
        with tempfile.TemporaryFile() as said:
            measure(f"{LIB}/nester.py", [], cwd=root, out=said.fileno(), sites=3)
            said.seek(0)
            told = said.read().decode(errors="replace")
        expect("a held tool the measured one runs names the lines that hold its memory too",
               "nester.py: " in told and "sleeper.py: " in told, told[-400:])
        slept = measure(f"{LIB}/sleeps.py", [], timeout=0.5, cwd=root)
        expect("a run past its time is stopped", slept.rc is None and "ran past" in slept.stopped, slept)
        failed = measure(f"{LIB}/fails.py", [], cwd=root)
        expect("a tool's status is kept", failed.rc == 3, failed)
        expect("a run that failed on its own within its budget is no finding", verdict("fails.py", 100, failed) is None)
        expect("a run that failed on its own over its budget is a finding",
               verdict("fails.py", 1, failed) is not None)
        expect("a run within its budget is no finding", verdict("holds.py --big", 200, large) is None)
        # Red if the comparison were the other way or against another field.
        expect("a run over its budget is a finding naming it",
               "over its budget of 40 MB" in (verdict("holds.py --big", 40, large) or ""))

        # Held: red if hold did not read, read against another table, or did not raise.
        grown = subprocess.run([sys.executable, "-I", str(lib / "grows.py")], capture_output=True, text=True,
                               timeout=60)
        expect("a tool past its budget ends OVER_BUDGET, saying why", grown.returncode == OVER_BUDGET
               and "grows.py: holds" in grown.stderr and "over the 48 MB it holds itself to" in grown.stderr,
               (grown.returncode, grown.stderr[-300:]))
        # Red if the hard end were missing: a tool that swallows what it is told grows on.
        swallowed = measure(f"{LIB}/swallows.py", [], cap_mb=1024, cwd=root)
        expect("a tool that swallows its stop and grows on is killed", swallowed.rc == KILLED
               and not swallowed.stopped, swallowed)
        # Red if the forks were not read: the forked child writes its 40 MB copy, and the two then
        # hold 80 MB of the 64 the budget allows.
        forked = measure(f"{LIB}/forks.py", [], cap_mb=1024, cwd=root)
        expect("a forked worker that takes the group past its budget ends OVER_BUDGET",
               forked.rc == OVER_BUDGET, forked)
        expect("a tool's forks are what its budget judges: the fork is ended before its 4 s of work",
               forked.seconds < 4, forked)
        # Red if what a fork holds were not read while the tool waits on it: the fork's 96 MB would
        # be held its 20 s to the end.
        waited = measure(f"{LIB}/waits.py", [], cap_mb=1024, cwd=root)
        expect("a tool that waits on a fork past its budget ends OVER_BUDGET, the fork with it",
               waited.rc == OVER_BUDGET and waited.seconds < 19, waited)
        # Red if hold counted what a program holds: a build of 96 MB stopped a tool of 64.
        built = measure(f"{LIB}/builds.py", [], cap_mb=1024, cwd=root)
        expect("a tool whose build holds more than its budget runs to its end", built.rc == 0 and built.group_kb >= 80 << 10,
               built)
        # Red if a bx grant were read as a line: it is what bx planned the run with, and the line
        # that ends a run is its cgroup's memory.max (bx RFC 0007). The run's table allows 500 MB.
        granted = subprocess.run([sys.executable, "-I", str(lib / "holds.py"), "120", "1"], capture_output=True,
                                 text=True, timeout=60, env={**os.environ, GRANT_ENV: "64"})
        expect("a run granted less than its budget is not stopped at the grant",
               granted.returncode == 0, (granted.returncode, granted.stderr[-300:]))
        # Red if the cgroup's line were not read, or read without what others in it hold.
        levels = root / "cgroups"
        (levels / "run" / "unit").mkdir(parents=True)
        for level, most, used in (("", "max", "9999999999"), ("run", str(4096 << 20), str(1024 << 20)),
                                  ("run/unit", "max", str(900 << 20))):
            (levels / level / "memory.max").write_text(most + "\n")
            (levels / level / "memory.current").write_text(used + "\n")
        expect("the line of a cgroup is its tightest memory.max less what others in it hold",
               ceiling_mb("0::/run/unit\n", levels, 512 << 10) == 4096 - (1024 - 512)
               and ceiling_mb("0::/\n", levels, 0) is None and ceiling_mb("", levels, 0) is None,
               ceiling_mb("0::/run/unit\n", levels, 512 << 10))
        expect("a tool holds itself to its table under a cgroup line above it, to its share below",
               limit_mb(Budget("x.py", 100, "local"), 4096) == 100 and limit_mb(Budget("x.py", 100, "local"), 64) == 60
               and limit_mb(Budget("x.py", 100, "local"), None) == 100)
        # Red if a held tool had a timer, whose signal interrupts what the tool is in (an unlink is
        # not retried after EINTR, PEP 475), or a child that a wait for any child of it would take.
        quiet = subprocess.run([sys.executable, "-I", str(lib / "quiet.py")], capture_output=True, text=True,
                               timeout=60)
        expect("a held tool is read by another process: it has no timer, thread or child for it",
               quiet.stdout.split() == ["True"] * 4, (quiet.stdout, quiet.stderr[-300:]))
        # Red if a stopped tool were told again while its finally block works past its limit.
        cleaned = subprocess.run([sys.executable, "-I", str(lib / "cleans.py")], capture_output=True, text=True,
                                 timeout=60)
        expect("a stopped tool is told once: its cleanup past the limit runs to its end, and it ends 75",
               cleaned.returncode == OVER_BUDGET and (lib / "cleans.done").exists(),
               (cleaned.returncode, cleaned.stderr[-300:]))
        # Red if a measurement passed its own grant on: the measured run would end at the
        # measuring run's share, not at its own table.
        os.environ[GRANT_ENV] = "64"
        try:
            ungranted = measure(f"{LIB}/holds.py", ["120", "1"], cwd=root)
        finally:
            del os.environ[GRANT_ENV]
        expect("a measured run is held to its table, not to the grant of the run measuring it",
               ungranted.rc == 0, ungranted)
        # Red if the stop left the tool's programs running, or a tool that caught it ended well:
        # it would end and its program stay.
        lingered = subprocess.run([sys.executable, "-I", str(lib / "lingers.py")], capture_output=True, text=True,
                                  timeout=60)
        time.sleep(0.5)
        left = (lib / "lingers.pid").read_text()
        state = _fields(_read(f"/proc/{left}/status"), (b"State",)) if left.isdigit() else {}
        stat = _read(f"/proc/{left}/stat").split(b") ")[-1][:1]
        expect("a tool that swallows OverBudget ends, and what it runs is ended with it",
               lingered.returncode in (OVER_BUDGET, KILLED) and stat in (b"", b"Z"), (lingered.returncode, stat, state))
        def gone(pid_file: str) -> bool:
            pid = (lib / pid_file).read_text() if (lib / pid_file).exists() else ""
            for _ in range(20):
                state = _read(f"/proc/{pid}/stat").rpartition(b")")[2].split()[:1] if pid.isdigit() else []
                if state in ([], [b"Z"]):
                    return True
                time.sleep(0.1)
            os.kill(int(pid), signal.SIGKILL)
            return False

        # Red if a fork did not end with the process that forked it: killed, the tool would leave
        # its worker running under init.
        subprocess.run([sys.executable, "-I", str(lib / "orphans.py")], timeout=60)
        expect("a held tool's fork ends when the tool is killed", gone("orphans.pid"))
        # Red if SIGTERM ended the tool without its finally blocks: its program would run on.
        ended = subprocess.Popen([sys.executable, "-I", str(lib / "terminated.py")])
        for _ in range(50):
            if (lib / "terminated.pid").exists():
                break
            time.sleep(0.1)
        time.sleep(0.3)
        ended.send_signal(signal.SIGTERM)
        ended_rc = ended.wait(timeout=30)
        expect("a held tool ended by SIGTERM ends the program it waits on", ended_rc == 128 + signal.SIGTERM
               and gone("terminated.pid"), ended_rc)
        # Red if a stopped tool's forks ran on while its finally blocks waited for them: they grow
        # past its limit until the hard end, and past a grant before it.
        stampede = subprocess.run([sys.executable, "-I", str(lib / "stampede.py")], timeout=60, capture_output=True)
        alive = (lib / "stampede.alive").read_text() if (lib / "stampede.alive").exists() else "never written"
        expect("a tool stopped past its limit ends what it runs before its finally blocks",
               stampede.returncode == OVER_BUDGET and alive == "0", (stampede.returncode, alive))
        # The machine's share: two tools of 100 MB where 150 may be held run one after the other.
        # Red if hold did not reserve: the second would end long before the first.
        shared = {**os.environ, SHARE_ENV: "150"}
        first = subprocess.Popen([sys.executable, "-I", str(lib / "sleeper.py"), "1.5"], env=shared)
        time.sleep(0.5)
        began = time.monotonic()
        second = subprocess.run([sys.executable, "-I", str(lib / "sleeper.py"), "0"], env=shared, capture_output=True,
                                text=True, timeout=60)
        waited = time.monotonic() - began
        first.wait()
        expect("a tool waits while the machine's share holds no room for it, saying so",
               second.returncode == 0 and waited >= 0.7 and "waits for 100 MB of the 150 MB" in second.stderr,
               (second.returncode, round(waited, 2), second.stderr[-300:]))
        # Red if a reservation of an ended process counted: this one would wait for ever.
        (root / "ledger" / "ledger").write_text("999999999 1 100000 ended.py\n")
        began = time.monotonic()
        alone = subprocess.run([sys.executable, "-I", str(lib / "sleeper.py"), "0"], env=shared, timeout=60)
        expect("a reservation of a process that has ended holds nothing",
               alone.returncode == 0 and time.monotonic() - began < 2, round(time.monotonic() - began, 2))
        # Red if a tool run by a held tool reserved again: it would wait for its parent, which
        # waits for it.
        try:
            nested = subprocess.run([sys.executable, "-I", str(lib / "nester.py")], env=shared, timeout=10)
            nested_rc: object = nested.returncode
        except subprocess.TimeoutExpired:
            nested_rc = "waited for ever"
        expect("a tool another held tool runs is inside that one's reservation", nested_rc == 0, nested_rc)
        # Red if a bx run reserved: bx admitted it, and a full ledger here would hold it back.
        (root / "ledger" / "ledger").write_text(f"{os.getpid()} {_started(os.getpid())} 100000 busy.py\n")
        try:
            granted_rc: object = subprocess.run([sys.executable, "-I", str(lib / "sleeper.py"), "0"],
                                                env={**shared, GRANT_ENV: "4096"}, timeout=10).returncode
        except subprocess.TimeoutExpired:
            granted_rc = "waited for ever"
        expect("a bx run, admitted by its grant, reserves nothing here", granted_rc == 0, granted_rc)
        (root / "ledger" / "ledger").write_text("")
        norow = subprocess.run([sys.executable, "-I", str(lib / "norow.py")], capture_output=True, text=True)
        expect("a tool that holds itself with no table stops on its first run",
               norow.returncode != 0 and "has no table" in norow.stderr, norow.stderr[-300:])
        with tempfile.TemporaryDirectory() as away:
            copy = pathlib.Path(away) / LIB / "grows.py"
            copy.parent.mkdir(parents=True)
            copy.write_text((lib / "grows.py").read_text().replace("while True:", "for _ in range(30):"))
            loose = subprocess.run([sys.executable, "-I", str(copy)], capture_output=True, text=True)
            # Red if hold read a table that is not there: the copy would end 1 with no table.
            expect("a copy of a tool in a tree with no table runs unheld", loose.returncode == 0,
                   (loose.returncode, loose.stderr[-300:]))
        spawn_ok = subprocess.run([sys.executable, "-I", str(lib / "holds.py"), "8", "0.3"])
        expect("a held tool that ends within its budget ends 0", spawn_ok.returncode == 0, spawn_ok.returncode)

        # Red if pool_size did not read the room: a held tool would start every worker it asked for.
        try:
            _HELD.clear()
            free = pool_size(32, 64)
            _HELD.update(limit_mb=_group_kb(os.getpid()) // 1024 + 10 * 64, owner=os.getpid())
            roomy = pool_size(32, 64)
            tight = pool_size(32, 1 << 20)
        finally:
            _HELD.clear()
        expect("a tool that is not held starts the workers it asks for", free == 32, free)
        expect("a held tool starts the workers its room holds", 7 <= roomy <= 10, roomy)
        expect("a held tool with no room for one starts one", tight == 1, tight)
        try:
            _HELD.update(limit_mb=_group_kb(os.getpid()) // 1024 + 10 * 64, owner=os.getpid())
            more = (room_for(32, 64), room_for(32, 1 << 20))
        finally:
            _HELD.clear()
        expect("a held tool has room for no more workers where its room holds none", 7 <= more[0] <= 10
               and more[1] == 0 and room_for(5, 1 << 20) == 5, more)
        if sys.platform.startswith("linux"):
            probe = os.fork()
            if probe == 0:
                die_with_parent(os.getppid())
                os._exit(0 if death_signal() == signal.SIGKILL else 1)
            _, probed = os.waitpid(probe, 0)
            expect("a worker that dies with its parent says SIGKILL is its death signal",
                   os.waitstatus_to_exitcode(probed) == 0, probed)

        found = check(root)
        want = ("grows.py --selftest: ended 75, stopped by its own budget",
                "nohold.py: a tool whose __main__ does not call",
                # Red if a hold written in a string counted, or one after the tool's work.
                "decoy.py: a tool whose __main__ does not call",
                "late.py: a tool whose __main__ does not call",
                "norow.py: a tool with no",
                "untested.py: a tool with no",
                "untested.py: has a --selftest and no",
                "missing.py: names no tool")
        expect("check names each thing wrong and only those", len(found) == len(want)
               and all(any(f.startswith(w) for f in found) for w in want), found)
        expect("a library with no __main__ needs no table", not any(f.startswith("helper.py") for f in found))
        (lib / "holds.py").write_text((lib / "holds.py").read_text().replace("else 8", "else 200"))
        over = check(root)
        expect("a selftest over its budget is a finding", any(f.startswith("holds.py --selftest: ") for f in over),
               over)
        expect("a check of a table that is no table is one finding",
               len(check(root.parent / "no-such-tree")) == 1)
        listed = [c for c in census_commands(root) if c[0].endswith("nohold.py")]
        expect("the census lists a script's --check", listed == [(f"{LIB}/nohold.py", ["--check"])], listed)
        os.environ.pop(LEDGER_ENV, None)
        os.environ.update(held_env)

    if failures:
        print(f"tool_memory selftest: {failures} of {cases} cases FAIL")
        return 1
    print(f"tool_memory selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    import argparse  # noqa: PLC0415 -- a held tool imports this module and does not parse with it

    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--measure", action="store_true")
    mode.add_argument("--census", action="store_true")
    parser.add_argument("--all", action="store_true", help="with --check: measure every selftest")
    parser.add_argument("--base", default="origin/main", help="with --check: what a change is from")
    parser.add_argument("--cap-mb", type=int, default=DEFAULT_CAP_MB)
    parser.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT)
    parser.add_argument("--out", type=pathlib.Path)
    parser.add_argument("--also", action="append", default=[], metavar="'SCRIPT ARGS'")
    parser.add_argument("--sites", type=int, default=0, metavar="N",
                        help="with --measure: the N source lines holding most of what the tool allocated")
    parser.add_argument("command", nargs="*")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.census:
        return census(args.out, args.cap_mb, args.timeout, args.also)
    if args.measure:
        if not args.command:
            parser.error("--measure takes -- SCRIPT [ARGS...]")
        got = measure(args.command[0], args.command[1:], args.cap_mb, args.timeout, cwd=pathlib.Path.cwd(),
                      out=None, sites=args.sites)
        print(f"tool_memory: {got.peak_kb // 1024} MB own peak, {got.held_kb // 1024} MB held at most, "
              f"{got.forks_kb // 1024} MB with its forks, {got.group_kb // 1024} MB by its group "
              f"(at most: {got.biggest or '-'}), {got.seconds:.1f} s, "
              f"{got.stopped or f'ended {got.rc}'} :: {' '.join(args.command)}", file=sys.stderr)
        return 0 if got.rc == 0 else 1
    if args.command:
        parser.error("--check takes no command")
    found = check(every=args.all, base=args.base)
    for line in found:
        print(f"tool_memory: FAIL {line}")
    if found:
        return 1
    print(f"tool_memory: PASS -- every tool of {LIB} has its budget in {TABLE} and holds itself to it")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
