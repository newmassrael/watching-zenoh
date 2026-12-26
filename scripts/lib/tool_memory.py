#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the memory budget of every python tool of scripts/lib: declared
in one table, and held while the tool runs.

## Why

A tool that reads a whole input into one object grows with its input, not with its work. One
python process of a gate held 13 GB of anonymous memory and 14 GB of swap on a 31 GB workstation
before the kernel killed it, and the session around it with it; it had forked a worker per core
when it held 1.2 GB and grew after, so each copy-on-write page it then wrote was written twice.
Nothing in the tree said how much any tool may hold, so no change that made a tool grow was ever
refused. docs/design/tool-memory-budgets.md is the design.

## The table

`TABLE` (tool_budgets.toml beside the tools) is the one place a budget is written. Each tool run is a
table `[tool."<script> <flag>"]`, and `[tool."<script>"]` is the tool's budget for a run whose
flag has no table of its own:

    [tool."lane_digest.py --check"]
    mem_mb = 6144
    where = "bx"

`mem_mb` is the most MB the run may hold: the proportional anonymous memory and swap of the tool's
own process and of every process it forks that holds memory of its own (`_one_memory`), each page
once. `where` is "local" or "bx"; a run the table sends to bx is refused on a session's own machine by the session's guard, which reads this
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
finally blocks run and it ends; a tool that comes to hold `HARD_SHARE` of the limit more than it held
when it was told is killed. The watcher ends with the tool. `room_mb` is what a tool may still take and `pool_size` how many
workers of a size it has room for. Before it runs, a tool outside bx reserves its MB in a
ledger every held tool of the machine reads under a lock (`reserve`), and waits while the
reservations would pass `MACHINE_SHARE` of the machine: a caller that starts one per commit and
lane starts as many as the machine holds. A tool another held tool runs is inside that one's
reservation (`HELD_ENV`), and a bx run inside its grant. In an action of bx (`ACTION_ENV`) a tool reads no table
and is not held: bx makes an action's product again when a file it reads moves, and a budget changes
no byte of one, so a table read there made every tool's products again for the row of any. What
bounds such a run is the memory its action declares, or what bx learned it takes. A copy of a tool in a tree with no table (a selftest's scratch
tree) is not held; nor is a tool on a platform with no /proc (Windows, macOS).

A budget is measured and judged by `tool_memory_gate.py`, not here: every tool imports this module,
so what this module names, every tool is read as reading. It names no file of the tree.
"""

from __future__ import annotations

import atexit
import contextlib
import mmap
import os
import pathlib
import re
import select
import signal
import sys
import time
from dataclasses import dataclass

#: The table of budgets, a file beside the tool.
TABLE = "tool_budgets.toml"
WHERE = ("local", "bx")
#: The status a tool past its budget ends with.
OVER_BUDGET = 75
#: The status of a tool its watcher ended (SIGKILL).
KILLED = -9
#: Every how many seconds a held tool's watcher reads it.
HOLD_SECONDS = 0.05
#: The variable a bx run is told the memory it was granted by, in MB.
GRANT_ENV = "BX_GRANT_MEM_MB"
#: What bx names the action by to a run of one.
ACTION_ENV = "BX_ACTION"
#: Where the cgroups are, and the share of the line one ends a run at that a tool holds itself to.
CGROUP_ROOT = pathlib.Path("/sys/fs/cgroup")
CEILING_SHARE = 15 / 16
#: What tells a held tool it is stopped (none off POSIX, where none is held).
STOP_SIGNAL = getattr(signal, "SIGUSR2", 0)
#: What the watcher sends until the tool has looked at the signals it was sent. A signal that comes as the
#: tool enters a wait sets its mark after the interpreter's last look and before the wait, which then runs
#: to its own end. Of no meaning of its own, and ignored by a program the tool starts.
LOOK_SIGNAL = getattr(signal, "SIGURG", 0)
LOOKED = b"\0"
#: Of what a tool holds itself to, the share past which `most_held` says it is near.
NEAR_SHARE = 3 / 4
#: Of the machine's memory, the share the held tools running on it may reserve between them
#: (`reserve`), and the variables that name another share (in MB) and another ledger directory.
MACHINE_SHARE = 0.5
SHARE_ENV = "WZ_TOOL_MEMORY_SHARE_MB"
LEDGER_ENV = "WZ_TOOL_MEMORY_LEDGER"
#: Set by a held tool for what it runs: a held tool inside another is inside its reservation.
HELD_ENV = "WZ_TOOL_MEMORY_HELD"
#: With `--sites N` of a measurement: the N source lines whose allocations a held tool holds most, the
#: measured one and each it runs, written when it ends or is stopped past the cap (asked with SIGUSR1).
SITES_ENV = "WZ_TOOL_MEMORY_SITES"
#: How long a tool waiting for the machine's share sleeps between looks.
WAIT_SECONDS = 0.25
#: The number of the kcmp system call by machine, and what it compares two processes by: their memory.
_KCMP = {"x86_64": 312, "aarch64": 272}
_KCMP_VM = 1
#: prctl's option that names the signal a process gets when the thread that forked it ends.
PR_SET_PDEATHSIG = 1
PR_GET_PDEATHSIG = 2
#: A stopped tool that comes to hold this share of its limit more than it did when it was told is ended
#: at once. What it held then is the machine's: a watcher that reads late finds a tool far past its limit,
#: and how long the tool takes to end is not its to choose. That it grows on is.
HARD_SHARE = 0.25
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
            raise Malformed(f"line {n + 1}: {name!r} is no tool's file name with at most one flag")
        if budgets and name <= budgets[-1].name:
            raise Malformed(f"line {n + 1}: {name!r} does not sort after {budgets[-1].name!r}")
        budgets.append(Budget(name, int(mem.group(1)), where.group(1), tuple(comments)))
        n += 3
    if render(tuple(header), budgets) != text:
        raise Malformed("the blank lines are not where the form puts them")
    return tuple(header), budgets


def read_table(path: pathlib.Path) -> dict[str, Budget]:
    return {b.name: b for b in parse(path.read_text(encoding="utf-8"))[1]}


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
    """The children of each thread of `pid`; none for a process that has ended, which it may do at any
    moment of a reading: its /proc entries go with it, and every reader here reads that as an end."""
    try:
        tasks = os.listdir(f"/proc/{pid}/task")
    except (FileNotFoundError, ProcessLookupError):
        return []
    out = []
    for task in tasks:
        out += [int(c) for c in _read(f"/proc/{pid}/task/{task}/children").split()]
    return out


def _begun_by(pid: int) -> list[tuple[int, int]]:
    """Each descendant of `pid` with the process that started it, that one first."""
    out, todo = [], [pid]
    while todo:
        parent = todo.pop()
        for child in _children(parent):
            out.append((child, parent))
            todo.append(child)
    return out


def _descendants(pid: int) -> list[int]:
    return [child for child, _ in _begun_by(pid)]


def _one_memory(pid: int, other: int) -> bool:
    """Whether two processes run in one address space: a child between its vfork and its exec, which is how
    `subprocess` starts a program, is its parent's memory and not a copy of it. Each reads as holding the
    whole, so a tool of N MB whose threads start two programs at once read as 3N. False where the kernel
    does not say (`kcmp` refused, or no number for this machine)."""
    libc, number = _libc(), _KCMP.get(os.uname().machine)
    return libc is not None and number is not None and libc.syscall(number, pid, other, _KCMP_VM, 0, 0) == 0


def _forks(owner: int) -> list[int]:
    """The forks of a tool that hold memory of their own: they run its command line, not a program's."""
    line = _read(f"/proc/{owner}/cmdline")
    return [pid for pid, parent in _begun_by(owner)
            if _read(f"/proc/{pid}/cmdline") == line and not _one_memory(pid, parent)]


def _group_parts(root: int, forks_only: bool) -> list[tuple[int, int, bytes]]:
    """(KB, pid, command line) of `root` and each descendant that holds memory of its own
    (`_one_memory`): its proportional anonymous memory and swap; with `forks_only`, of `root` and its
    forks (`_forks`), not the programs it runs."""
    pids = _forks(root) if forks_only else [p for p, parent in _begun_by(root) if not _one_memory(p, parent)]
    line = _read(f"/proc/{root}/cmdline")
    # The command line is read after the memory: a child that ran its program between the two is no fork,
    # and what was read is the program's.
    parts = [(_pss_kb(pid), pid, _read(f"/proc/{pid}/cmdline")) for pid in [root, *pids]]
    return [(kb, pid, argv) for kb, pid, argv in parts if pid == root or not forks_only or argv == line]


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


#: What of a cgroup's `memory.current` (the fields of its `memory.stat`) the kernel takes back before it
#: ends anything there: the files its processes have read and written, and the slab that indexes them.
CACHED = (b"active_file", b"inactive_file", b"slab_reclaimable")


def held_bytes(current: str, stat: bytes) -> int:
    """What a cgroup's processes hold, of its `memory.current` and `memory.stat`: the rest is cache
    (`CACHED`), which a build's outputs fill to the cgroup's limit without holding a byte of it."""
    cached = 0
    for line in stat.split(b"\n"):
        name, _, value = line.partition(b" ")
        if name in CACHED and value.strip().isdigit():
            cached += int(value)
    return max(0, int(current) - cached)


def ceiling_mb(proc_cgroup: str, root: pathlib.Path, own_kb: int) -> int | None:
    """The line the cgroups of this process end it at, in MB: of each level from its own up that sets a
    `memory.max`, that max less what the rest of the level holds (`held_bytes`, less `own_kb`, this
    process's); the tightest. None where no level sets one (or no cgroup v2 is named)."""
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
            held = held_bytes(used.decode(), _read(str(level / "memory.stat")))
            lines.append(int(most) - max(0, held - own_kb * 1024))
    return max(0, min(lines)) >> 20 if lines else None


def limit_mb(budget: Budget, ceiling: int | None = None) -> int:
    """What a run holds itself to: its budget, or `CEILING_SHARE` of the line its cgroup ends it at
    (`ceiling_mb`) where that is less. A bx grant is not a line: bx plans with it (bx RFC 0007)."""
    if ceiling:
        return max(1, min(budget.mem_mb, int(ceiling * CEILING_SHARE)))
    return budget.mem_mb


def hold(script: str, argv: list[str] | None = None) -> int:
    """Hold this process and its forks under the budget of this run of `script` (its `__file__`); the
    MB it holds itself to, 0 where it is not held. Called from the main thread, first. A tool with no table is a
    `LookupError` its author meets on its first run."""
    if os.environ.get(ACTION_ENV):
        # Before the table is looked at: bx refuses an action's run that looks at a file it does not declare.
        return 0
    path = pathlib.Path(script).resolve()
    table = path.with_name(TABLE)
    name = path.name
    argv = sys.argv[1:] if argv is None else argv
    if not table.is_file():
        # A copy of the tool outside its tree (a selftest's scratch tree): no table, nothing held.
        return 0
    budget = budget_of(read_table(table), name, argv)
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
    # The page the watcher writes the most it read into, for the tool to say.
    _HELD.update(budget=budget, owner=owner, limit_mb=mb, most=mmap.mmap(-1, mmap.PAGESIZE))

    def stop(signum: int, _frame: object) -> None:
        # Once: the watcher goes on telling it, which from here on interrupts nothing.
        signal.signal(signum, signal.SIG_IGN)
        _looked()
        state["over"] = True
        raise OverBudget(OVER_BUDGET)

    # Before the watcher that sends it: a tool past its limit already would end by the signal.
    signal.signal(STOP_SIGNAL, stop)
    if not (sites.isdigit() and int(sites)):
        # A traced run holds its traces too: what ends it is the measuring run's cap.
        _HELD["watched"] = _start_watcher(owner, mb, budget.name)

    if isinstance(fd := _HELD.get("watched"), int):
        # Called after the handlers of the signals before it.
        signal.signal(LOOK_SIGNAL, lambda _signum, _frame: _looked())
        os.set_blocking(fd, False)
        signal.set_wakeup_fd(fd, warn_on_full_buffer=False)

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
        _looked()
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
    signal.signal(signal.SIGTERM, terminated)
    os.register_at_fork(before=forking, after_in_child=forked)
    atexit.register(release)
    return mb


def _trace(name: str, most: int) -> None:
    """Trace what this process allocates from here on, and write the `most` lines that hold most of
    it at its exit or on SIGUSR1, which ends it. A fork of it writes its own on SIGUSR1."""
    import tracemalloc  # noqa: PLC0415 -- a tracer no other run loads

    me = os.getpid()
    tracemalloc.start()

    def sites() -> None:
        if not tracemalloc.is_tracing():
            return
        stats = tracemalloc.take_snapshot().statistics("lineno")
        tracemalloc.stop()
        who = name if os.getpid() == me else f"{name}, a fork"
        os.write(2, (f"{who}: {sum(s.size for s in stats) >> 20} MB traced, held most by:\n" + "".join(
            f"  {s.size >> 10:8d} KB {s.count:9d} blocks  {s.traceback}\n" for s in stats[:most])).encode())

    def asked(_signum: int, _frame: object) -> None:
        sites()
        os._exit(OVER_BUDGET)

    signal.signal(signal.SIGUSR1, asked)
    atexit.register(lambda: sites() if os.getpid() == me else None)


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


def _unheard(before: bool, said: bytes) -> bool:
    """Whether a signal the tool was sent is not heard yet, `said` read of it since `before`."""
    _, looked, since = said.rpartition(LOOKED)
    return (before and not looked) or since.strip(bytes([LOOK_SIGNAL])) != b""


def _watch(ended: int, owner: int, mb: int, name: str) -> None:
    """Until the pipe `ended` ends with the tool `owner`: read what it and its forks hold every
    `HOLD_SECONDS` (less often where the reading itself takes long, as the proportional sum of
    gigabytes does). The first time they hold more than `mb`, tell the tool (`STOP_SIGNAL`), which it
    heeds once, and end what it runs; a tool that grows by `HARD_SHARE` of `mb` after that is ended.
    The pipe says the number of each signal the tool is sent as it comes (its wakeup descriptor): from
    then on the tool is sent `LOOK_SIGNAL` until it says it has looked at them (`LOOKED`)."""
    told = unheard = False
    line_kb = mb * 1024
    killed: set[int] = set()
    took = 0.0
    while True:
        if select.select([ended], [], [], max(HOLD_SECONDS, min(took, 1.0)))[0]:
            said = os.read(ended, 4096)
            if not said:
                return
            unheard = _unheard(unheard, said)
            continue
        if unheard:
            with contextlib.suppress(OSError):
                os.kill(owner, LOOK_SIGNAL)
        start = time.monotonic()
        pids = [owner, *(p for p in _forks(owner) if p not in killed)]
        held = sum(_status_kb(p)[1] for p in pids)
        if held > line_kb and len(pids) > 1:
            # Forks share pages, which that sum counts once each.
            held = sum(kb for kb, pid, _ in _group_parts(owner, True) if pid not in killed)
        _most_kb(held)
        took = time.monotonic() - start
        if told:
            # A signal that comes as the tool enters a sleep or a wait is not seen before that ends.
            with contextlib.suppress(OSError):
                os.kill(owner, STOP_SIGNAL)
        if held <= line_kb:
            continue
        runs = _descendants(owner)
        # Told before what it waits on ends: the end of a worker it waits for would let the tool run on
        # to its own end, 0, before it was told.
        with contextlib.suppress(OSError):
            os.kill(owner, signal.SIGKILL if told else STOP_SIGNAL)
        if not told:
            # Read once the tool was told: it may grow for as long as this process waits for a core.
            line_kb = max(line_kb, _status_kb(owner)[1]) + int(mb * 1024 * HARD_SHARE)
        # What it runs ends with it: a pool's workers left running while the tool's finally blocks
        # wait on them go on growing past the limit (a pool of 15 took a 16 GB grant so), and
        # what they make is not used by a tool that is ending.
        for pid in runs:
            # One takes a while to give back what it held.
            killed.add(pid)
            with contextlib.suppress(OSError):
                os.kill(pid, signal.SIGKILL)
        said = (f"still {held // 1024} MB; ended" if told else
                f"holds {held // 1024} MB with its forks, over the {mb} MB it holds itself to ({TABLE}); "
                f"stopped with what it runs (tool-memory-budgets.md)")
        with contextlib.suppress(OSError):
            os.write(2, f"{name}: {said}\n".encode())
        if told:
            return
        told = True


_LIBC: list = []


def _libc():  # noqa: ANN202 -- a ctypes library, or None
    """libc, loaded once (before a fork, by `hold`), or None off Linux."""
    if not _LIBC:
        found = None
        if sys.platform.startswith("linux"):
            try:
                import ctypes  # noqa: PLC0415 -- held tools on Linux only

                found = ctypes.CDLL(None, use_errno=True)
            except OSError:
                found = None
        _LIBC.append(found)
    return _LIBC[0]


def _prctl():  # noqa: ANN202 -- a ctypes function, or None
    return getattr(_libc(), "prctl", None)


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
    named = (os.environ if env is None else env).get(LEDGER_ENV)
    if named:
        return named
    # The user's runtime directory by its place and not by XDG_RUNTIME_DIR, which a hook, a timer or
    # another user's shell leaves out or names otherwise: every tool of the user reads one ledger.
    runtime = f"/run/user/{os.getuid()}"
    if not os.access(runtime, os.W_OK):
        import tempfile  # noqa: PLC0415 -- only where the session has no runtime directory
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


def _looked() -> None:
    """Say to the watcher that the signals sent to this process are heard."""
    fd = _HELD.get("watched")
    if isinstance(fd, int):
        with contextlib.suppress(OSError):
            os.write(fd, LOOKED)


def release() -> None:
    """End the watching of this process: at its exit."""
    fd = _HELD.pop("watched", None)
    if isinstance(fd, int):
        signal.set_wakeup_fd(-1)
        with contextlib.suppress(OSError):
            os.close(fd)


def _most_kb(now: int) -> int:
    """The most this tool and its forks were read holding, `now` among it, in KB."""
    page = _HELD["most"]
    assert isinstance(page, mmap.mmap)
    most = max(now, int.from_bytes(page[:8], "little"))
    page[:8] = most.to_bytes(8, "little")
    return most


def most_held_mb() -> int | None:
    """What this tool held at most so far; None where it is not held."""
    if not isinstance(_HELD.get("limit_mb"), int):
        return None
    return _most_kb(_status_kb(os.getpid())[1]) // 1024


def most_held() -> str | None:
    """What this tool held at most so far of what it holds itself to, and whether that is near it; None
    where it is not held."""
    most, mb = most_held_mb(), _HELD.get("limit_mb")
    return said_most(most, mb) if most is not None and isinstance(mb, int) else None


def is_near(most: int, mb: int) -> bool:
    return most >= mb * NEAR_SHARE


def said_most(most: int, mb: int) -> str:
    near = f"; NEAR it, past {NEAR_SHARE:.0%}" if is_near(most, mb) else ""
    return f"held {most} MB at most of the {mb} MB it holds itself to{near}"


def room_mb() -> int:
    """What this tool may still take: what it holds itself to less what it and its forks hold now
    (0 when over, or when it is not held)."""
    mb = _HELD.get("limit_mb")
    if not isinstance(mb, int):
        return 0
    held = _group_kb(int(_HELD["owner"])) // 1024  # type: ignore[arg-type]
    return max(0, mb - held)


def held_room_mb() -> int | None:
    """`room_mb` where this tool holds itself to a budget; None where it is not held, which a caller
    reads as no bound of this kind rather than as no room."""
    if not isinstance(_HELD.get("limit_mb"), int):
        return None
    return room_mb()


def room_for(most: int, per_mb: int) -> int:
    """How many more workers of about `per_mb` each a held tool has room for now, 0 to `most`;
    `most` where the tool is not held."""
    if not isinstance(_HELD.get("limit_mb"), int):
        return most
    return max(0, min(most, room_mb() // max(per_mb, 1)))


def pss_mb(pid: int) -> int:
    """A process's proportional anonymous memory and swap, in MB: what one more like it costs."""
    return _pss_kb(pid) // 1024


def peak_mb(pid: int) -> int:
    """A process's resident peak (VmHWM), in MB: the pages a fork shares with its parent are each
    counted whole, as the line a cgroup ends it at counts them once for both."""
    return _status_kb(pid)[0] // 1024


def pool_size(most: int, per_mb: int) -> int:
    """How many workers of about `per_mb` each a held tool has room for beside what it holds now:
    at most `most`, at least 1; `most` where the tool is not held. A forked worker comes to hold,
    as its own, each page of its parent it touches (a reference count is a write)."""
    if not isinstance(_HELD.get("limit_mb"), int):
        return most
    return max(1, min(most, room_mb() // max(per_mb, 1)))
