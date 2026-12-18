#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- how many workers a pool of this workspace's Python tools starts.

The one count every pool follows, by the rule of the Rust tools' `wz_corpus::jobs`
(`tools/wz-verify/wz-corpus/src/jobs.rs`): what the caller asks (`WZ_JOBS`, an explicit
override), else what the run was given, read from the run's resources: the fewest of the CPUs
this process may run on (its affinity mask), the cgroup's CPU quota (the tightest `cpu.max` of
the process's cgroup and those above it, rounded up), the cores bx granted the run
(`BX_GRANT_CORES`), and the workers of WORKER_MB that fit the memory the run may still take beside
the process that starts them (the least of what reserves it: each cgroup's `memory.max` less what
its processes hold, its `memory.current` without the file cache, `GRANT_SHARE` of the memory bx granted, `BX_GRANT_MEM_MB`, less what the process
holds, and a held tool's room, `tool_memory.room_mb`; where nothing reserves it, `MemAvailable` up
to `UNRESERVED_MB` less what it holds, said so); at least one, and never more than the CPU mask. A fixed
default of one left a run without `WZ_JOBS` on one core whatever it held, and a fixed wider one
is what a run that shares its memory with others is killed for.

A process that counts from its own environment says on stderr, once per count, how many it
starts and which limit bound it (`say`), in one line a lane that watches its flow reads:

    wz-jobs: <n> worker(s), bound by <limit>; cpus <n>, cpu.max <n|none>, BX_GRANT_CORES <n|none>,
    memory <MB> MB by <source> / WORKER_MB MB a worker = <n>      (or: memory unknown)

with `, by WZ_JOBS` after the count where the caller asked, the derived count following it.

What a pool finds does not depend on the count; each pool's module holds that in its selftest,
with a `SerialPool` in the pool's place: a pool function takes the pool it runs on
(`thread_pool`, `process_pool`, `program_pool` for calls that each wait on a program, whose memory is
the program's and not this tool's: `programs`), so the selftest of what it finds starts no thread or
process.
`forked` is the pool of work that starts from what this process holds (a tree read, caches filled):
its workers are forks of it, and share no lock a killed one could leave held.

    python3 scripts/lib/jobs.py --selftest
    python3 scripts/lib/jobs.py             the count this process would start
    python3 scripts/lib/jobs.py --cores     the count by the cores alone (`cores`), for one program
                                            that runs that many threads in the memory it sizes itself
"""

from __future__ import annotations

import concurrent.futures
import contextlib
import gc
import math
import multiprocessing
import multiprocessing.connection
import os
import re
import signal
import sys
import time
from collections.abc import Callable, Iterable, Iterator, Mapping
from pathlib import Path
from typing import Any, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import tool_memory  # noqa: E402

#: The variable a caller asks for workers with.
JOBS_ENV = "WZ_JOBS"
#: The cores bx granted the run, one limit of the count where no caller asks.
GRANT_ENV = "BX_GRANT_CORES"
#: The memory in MB bx granted the run, one limit of the memory the workers fit in.
MEM_GRANT_ENV = "BX_GRANT_MEM_MB"
#: The memory one worker may take at its peak, in MB. Measured on the widest pool of the tools,
#: `lane_digest`'s fork workers making every analysis of a tree (`dll_lanes.py --lanes`, 3 workers,
#: an empty plan store, sampled each 50 ms, 2026-12-11): the most a worker held was 352 MB. Rounded
#: up to a multiple of 256 MB; a worker of that pool past it ends (`lane_digest._RETIRE_MB`). A
#: pool whose workers hold less is bound by it all the same: one rule.
WORKER_MB = 512
#: Where nothing reserves the run's memory (no bx grant, no cgroup limit, no budget of a held
#: tool), `MemAvailable` is every process's on the machine to count: two runs side by side would
#: each count all of it. The run takes at most this much of it, and says so.
UNRESERVED_MB = 2048
#: Of a bx grant, the share the workers may fill (`tool_memory.CEILING_SHARE`): the grant is a
#: cgroup that ends the run at once.
GRANT_SHARE = 15 / 16
#: What bound the memory where it was a held tool's budget (`tool_memory.room_mb`).
HELD_BUDGET = "the tool's budget"
#: The cgroup v2 hierarchy, and where a process names its cgroup in it.
CGROUP_ROOT = Path("/sys/fs/cgroup")
PROC_CGROUP = Path("/proc/self/cgroup")
MEMINFO = Path("/proc/meminfo")
#: What bound the count where it was read from a variable or a limit.
MASK = "the CPU mask"
QUOTA = "cgroup cpu.max"
MEMORY = "memory"


class Limits(NamedTuple):
    """What a run was given, as `jobs` reads it: the CPUs of the process's mask, the cgroup's
    CPU quota in whole CPUs (None: no quota), the memory in MB it may still take (None: unknown),
    and where that memory was read."""

    cpus: int
    quota: int | None = None
    memory_mb: int | None = None
    memory_from: str = ""


def cpus() -> int:
    """The CPUs this process may run on."""
    try:
        return len(os.sched_getaffinity(0)) or 1
    except AttributeError:
        return os.cpu_count() or 1


def count(value: str | None) -> int | None:
    """The positive count a variable's value spells (ASCII digits alone), else None."""
    if not value or not (value.isascii() and value.isdigit()):
        return None
    return int(value) or None


def cgroup_of(text: str) -> str | None:
    """The cgroup v2 path a `/proc/<pid>/cgroup` text names (its `0::<path>` line), or None."""
    found = re.search(r"^0::(/\S*)$", text, re.MULTILINE)
    return found.group(1) if found else None


def _levels(root: Path, cgroup: str | None) -> list[Path]:
    """The directories of `cgroup` and of each cgroup above it, below `root`, nearest first."""
    if cgroup is None:
        return []
    parts = [p for p in cgroup.split("/") if p]
    return [root.joinpath(*parts[:n]) for n in range(len(parts), -1, -1)]


def _text(path: Path) -> str | None:
    try:
        return path.read_text(encoding="ascii").strip()
    except (OSError, UnicodeDecodeError):
        return None


def cpu_quota(root: Path, cgroup: str | None) -> int | None:
    """The tightest CPU quota of `cgroup` and the cgroups above it in whole CPUs, rounded up (a
    `cpu.max` of `<quota> <period>`), or None where none sets one (`max`)."""
    quotas = []
    for level in _levels(root, cgroup):
        found = re.fullmatch(r"(\d+) (\d+)", _text(level / "cpu.max") or "")
        if found and int(found.group(2)) > 0:
            quotas.append(max(1, math.ceil(int(found.group(1)) / int(found.group(2)))))
    return min(quotas) if quotas else None


def cgroup_memory_mb(root: Path, cgroup: str | None) -> int | None:
    """The least memory in MB the cgroups of `cgroup` and above it leave (each one's
    `memory.max` less what its processes hold, `tool_memory.held_bytes`), or None where none sets a
    limit."""
    left = []
    for level in _levels(root, cgroup):
        limit, used = _text(level / "memory.max") or "", _text(level / "memory.current") or ""
        if limit.isdigit() and used.isdigit():
            stat = (_text(level / "memory.stat") or "").encode()
            left.append(max(0, int(limit) - tool_memory.held_bytes(used, stat)) // (1 << 20))
    return min(left) if left else None


def available_mb(text: str) -> int | None:
    """The memory the kernel calls available, in MB, from a `/proc/meminfo` text, or None."""
    found = re.search(r"^MemAvailable:\s+(\d+) kB$", text, re.MULTILINE)
    return int(found.group(1)) // 1024 if found else None


def own_mb() -> int:
    """What this process holds now, in MB: its resident anonymous memory and swap."""
    found = dict(re.findall(r"^(RssAnon|VmSwap):\s+(\d+) kB$", _text(Path("/proc/self/status")) or "", re.M))
    return sum(int(v) for v in found.values()) // 1024


def held_room() -> int | None:
    """What a held tool may still take (`tool_memory.held_room_mb`: its budget, or its share of a
    smaller grant, less what it and everything it runs hold now); None where this process is not
    held. Read through the module this one imports, never by a computed name: a module that reaches
    one (`sys.modules`) has no constants a reader of its environment reads can name, so its reads
    of JOBS_ENV and the grants would key no program that runs it (lane_digest `_module_constants`)."""
    return tool_memory.held_room_mb()


def limits(env: Mapping[str, str] | None = None, proc_cgroup: Path = PROC_CGROUP, cgroup_root: Path = CGROUP_ROOT,
           meminfo: Path = MEMINFO, room: Callable[[], int | None] = held_room,
           holds: Callable[[], int] = own_mb) -> Limits:
    """What this process was given (`Limits`): its CPU mask, its cgroup's quota, and the least memory
    it may still take of what reserves it: its cgroups' room, `GRANT_SHARE` of `BX_GRANT_MEM_MB`
    less what it holds (`holds`), and a held tool's room (`room`). Where nothing reserves it,
    `MemAvailable` up to `UNRESERVED_MB`, less what it holds, said as such: the workers fit what is
    left beside the process that starts them, which has read its tree and holds its caches."""
    cgroup = cgroup_of(_text(proc_cgroup) or "")
    grant = count((os.environ if env is None else env).get(MEM_GRANT_ENV))
    own = holds()
    known = [(cgroup_memory_mb(cgroup_root, cgroup), "cgroup memory.max"),
             (None if grant is None else max(0, int(grant * GRANT_SHARE) - own), MEM_GRANT_ENV),
             (room(), HELD_BUDGET)]
    held = [(mb, name) for mb, name in known if mb is not None]
    if held:
        memory, memory_from = min(held, key=lambda h: h[0])
    else:
        free = available_mb(_text(meminfo) or "")
        memory = None if free is None else max(0, min(free, UNRESERVED_MB) - own)
        memory_from = "" if free is None else f"MemAvailable, reserved by nothing: {UNRESERVED_MB} MB at most"
    return Limits(cpus(), cpu_quota(cgroup_root, cgroup), memory, memory_from)


def derive(asked: str | None, granted: str | None, given: Limits,
           worker_mb: int = WORKER_MB, by_memory: bool = True) -> tuple[int, str, str]:
    """The count of `jobs`, the name of what bound it (JOBS_ENV where the caller asked, else
    MASK, QUOTA, GRANT_ENV or MEMORY), and the line `say` prints. A variable's value that is no
    positive count is read as unset. Without `by_memory` the memory bounds nothing (`cores`)."""
    fits = None if given.memory_mb is None or not by_memory else given.memory_mb // worker_mb
    bounds = [(given.cpus, MASK), (given.quota, QUOTA), (count(granted), GRANT_ENV), (fits, MEMORY)]
    held = [(n, name) for n, name in bounds if n is not None]
    least = min(n for n, _ in held)
    derived, bound = max(1, min(least, given.cpus)), next(name for n, name in held if n == least)
    memory = (f"memory {given.memory_mb} MB by {given.memory_from} / {worker_mb} MB a worker = {fits}"
              if fits is not None else "memory unknown" if by_memory else "memory not counted")
    detail = (f"bound by {bound}; cpus {given.cpus}, cpu.max {given.quota or 'none'}, "
              f"{GRANT_ENV} {count(granted) or 'none'}, {memory}")
    wanted = count(asked)
    if wanted is not None:
        n = max(1, min(wanted, given.cpus))
        return n, JOBS_ENV, f"wz-jobs: {n} worker(s), by {JOBS_ENV}; derived {derived}, {detail}"
    return derived, bound, f"wz-jobs: {derived} worker(s), {detail}"


def read(asked: str | None, granted: str | None, cpus: int) -> tuple[int, str]:
    """The count of `jobs` where only the CPU mask is known, and what bound it (`derive`)."""
    n, bound, _line = derive(asked, granted, Limits(cpus))
    return n, bound


def jobs_of(asked: str | None, granted: str | None, cpus: int) -> int:
    """`read`'s count."""
    return read(asked, granted, cpus)[0]


#: The lines this process has said, so each count is said once.
_SAID: set[str] = set()


def say(line: str) -> None:
    """Print `line` on stderr once in this process."""
    if line not in _SAID:
        _SAID.add(line)
        print(line, file=sys.stderr, flush=True)


#: The count every pool of this process takes inside `fixed`; None outside it.
_FIXED: int | None = None


@contextlib.contextmanager
def fixed(n: int) -> Iterator[None]:
    """Inside it every pool of this process takes `n` workers and says nothing: a selftest whose
    pools take what the machine's memory leaves says another line every run."""
    global _FIXED
    was, _FIXED = _FIXED, n
    try:
        yield
    finally:
        _FIXED = was


def _asked(env: Mapping[str, str] | None) -> tuple[str | None, str | None]:
    """`JOBS_ENV` and `GRANT_ENV` of `env`, else of this process's environment, each read by its
    name: a program's key holds the variables it reads by name, and a whole environment read is
    none it can hold."""
    return ((os.environ if env is None else env).get(JOBS_ENV),
            (os.environ if env is None else env).get(GRANT_ENV))


def jobs(env: Mapping[str, str] | None = None, given: Limits | None = None) -> int:
    """How many workers a pool starts (`derive` of `WZ_JOBS`, `BX_GRANT_CORES` and `given`,
    else `limits`). Counted from this process's own environment, it is said on stderr (`say`), or
    it is the count `fixed` gives."""
    own = env is None
    if own and _FIXED is not None:
        return _FIXED
    n, _bound, line = derive(*_asked(env), limits(env) if given is None else given)
    if own:
        say(line)
    return n


def cores(env: Mapping[str, str] | None = None, given: Limits | None = None) -> int:
    """How many threads one program is given that sizes its own memory to what the run may hold (a
    model checker's virtual machine): `jobs`'s rule with the memory left out, `WZ_JOBS` where the
    caller asks, else the least of the CPU mask, the cgroup's quota and `BX_GRANT_CORES`. Its
    workers share one heap, so the WORKER_MB a pool's process needs says nothing of them. Counted
    from this process's own environment, it is said on stderr."""
    own = env is None
    n, _bound, line = derive(*_asked(env), limits(env) if given is None else given, by_memory=False)
    if own:
        say(line)
    return n


def programs(env: Mapping[str, str] | None = None, given: Callable[..., Limits] = limits) -> int:
    """How many programs a tool runs at once (compilers, the jobs of a build it starts): `jobs`, with
    what the tool holds itself to left out of the memory. That budget counts no program the tool runs
    (`tool_memory.hold`), and a tool of a small one ran its builds one compiler at a time whatever the
    run was given. What the run was given bounds them as it bounds a pool's workers: its cgroups, its
    grant, or the machine's memory nothing reserves."""
    return jobs(env, given(env, room=lambda: None))


def workers(items: int, env: Mapping[str, str] | None = None) -> int:
    """The workers of a pool over `items` items: `jobs`, no more than the items, at least one."""
    return max(1, min(items, jobs(env)))


#: How a pool function is given the pool it runs on, from its count of calls: `thread_pool` or
#: `process_pool` or `program_pool` for a run, `SerialPool` for a selftest.
PoolOf = Callable[[int], Any]


def thread_pool(items: int) -> concurrent.futures.ThreadPoolExecutor:
    """A pool of threads for `items` calls, `workers(items)` at a time."""
    return concurrent.futures.ThreadPoolExecutor(max_workers=workers(items))


def program_pool(items: int) -> concurrent.futures.ThreadPoolExecutor:
    """A pool of threads for `items` calls that each wait on a program they run, `programs()` at a time."""
    return concurrent.futures.ThreadPoolExecutor(max_workers=max(1, min(items, programs())))


def process_pool(items: int) -> concurrent.futures.ProcessPoolExecutor:
    """A pool of processes for `items` calls, `workers(items)` at a time."""
    return concurrent.futures.ProcessPoolExecutor(max_workers=workers(items))


class SerialPool:
    """What a pool function's selftest gives it in place of `thread_pool` or `process_pool`:
    each call runs when it is submitted, on the calling thread. `map` runs its calls last first
    and gives their results in the items' order, so a pool function that read its results in the
    order its calls end would read them otherwise here. Built as the pools are, from the count of
    calls, which it does not need."""

    def __init__(self, _items: int = 0) -> None:
        pass

    def __enter__(self) -> SerialPool:
        return self

    def __exit__(self, *_exc: object) -> None:
        pass

    def submit(self, call: Callable[..., Any], /, *args: Any, **kwargs: Any) -> concurrent.futures.Future:
        """The call's future, already done: its result, or what it raised, which `result`
        raises as a pool's future does."""
        future: concurrent.futures.Future = concurrent.futures.Future()
        try:
            future.set_result(call(*args, **kwargs))
        except Exception as err:  # noqa: BLE001 -- held for `result`, as a pool holds it
            future.set_exception(err)
        return future

    def map(self, call: Callable[..., Any], *iterables: Iterable[Any]) -> list[Any]:
        calls = list(zip(*iterables))
        ended = [self.submit(call, *args) for args in reversed(calls)]
        return [future.result() for future in reversed(ended)]

    def shutdown(self, wait: bool = True, *, cancel_futures: bool = False) -> None:
        pass


#: What `forked` gives for an item: what the call returned (None where it raised), the pid of the
#: worker that made it, and the seconds it took.
Made = tuple[Any, int, float]


def forked(work: Callable[[int], Any], start: int, stop: int, most: int,
           room: Callable[[int, list[int]], int] = lambda more, _pids: more,
           full: Callable[[], bool] = lambda: False,
           take: Callable[[Any], Any] = lambda value: value) -> tuple[dict[int, Made], int]:
    """(`work(i)` for each i from `start` to `stop`, in at most `most` forks of this process, each
    given the next i as it ends one; how many forks it started). Each value comes back pickled, so
    it is plain data. An i whose worker died is missing. What is kept of a value is `take` of it,
    made as it arrives: the values as they came are not held together.

    One worker starts first; once it has made an item, `room(most - 1, the pids running)` is how
    many more start. A worker `full()` after an item ends, and a fresh fork takes its place.

    Each worker has a pipe of its own with this process and shares nothing else: a worker killed
    at any point leaves no lock held that another, or this process, would wait for, and its pipe
    ends with it. Each ends with this process (`tool_memory.die_with_parent`)."""
    # A worker flushes the streams it was forked with as it ends: what this process holds unwritten
    # would be written twice.
    sys.stdout.flush()
    sys.stderr.flush()
    context = multiprocessing.get_context("fork")
    running: dict[Any, tuple[Any, int]] = {}
    out: dict[int, Made] = {}
    upcoming, started = start, 0

    def add() -> None:
        nonlocal started
        if upcoming >= stop:
            return
        here, there = context.Pipe()
        worker = context.Process(target=_forked_worker, args=(work, there, [here, *running], os.getpid(), full),
                                 daemon=True)
        worker.start()
        there.close()
        give(here, worker)
        started += 1

    def give(here: Any, worker: Any) -> None:
        nonlocal upcoming
        running[here] = (worker, upcoming)
        # A worker that has died is seen by its pipe's end.
        with contextlib.suppress(OSError):
            here.send(upcoming)
        upcoming += 1

    def ended(here: Any) -> None:
        here.close()
        running.pop(here)[0].join()

    # What this process made before the fork is left out of the workers' collections: a collection
    # writes the header of every object it walks, and each page it writes a worker holds a copy of.
    gc.freeze()
    try:
        add()
        sized = False
        while running:
            for here in multiprocessing.connection.wait(list(running)):
                worker, i = running[here]
                try:
                    value, seconds, last = here.recv()
                except (EOFError, OSError):
                    ended(here)
                    # Its place is taken where no other worker is left to make the rest.
                    if not running:
                        add()
                    continue
                out[i] = (None if value is None else take(value), worker.pid, seconds)
                if not sized:
                    sized = True
                    for _ in range(room(most - 1, [w.pid for w, _ in running.values()]) if most > 1 else 0):
                        add()
                if not last and upcoming < stop:
                    give(here, worker)
                    continue
                ended(here)
                if last:
                    add()
    finally:
        gc.unfreeze()
        for here, (worker, _) in running.items():
            worker.kill()
            here.close()
            worker.join()
    return out, started


def _forked_worker(work: Callable[[int], Any], there: Any, others: list[Any], parent: int,
                   full: Callable[[], bool]) -> None:
    tool_memory.die_with_parent(parent)
    # Its copies of the pipes of the workers before it, which would not end with that process.
    for one in others:
        one.close()
    while True:
        try:
            i = there.recv()
        except EOFError:
            return
        start = time.monotonic()
        try:
            value = work(i)
        except Exception:  # noqa: BLE001 -- the caller makes it again itself, and raises there
            value = None
        seconds = time.monotonic() - start
        last = full()
        there.send((value, seconds, last))
        if last:
            return


def selftest() -> int:
    fails: list[str] = []

    def expect(what: str, ok: bool, got: object = None) -> None:
        if not ok:
            fails.append(f"{what}: {got!r}")

    table = [(None, None, 32), ("", None, 32), ("4", None, 32), ("64", None, 8), ("0", None, 8),
             ("x", None, 8), ("+4", None, 8), ("\u00b2", None, 8),
             ("99999999999999999999999", None, 8),
             (None, "6", 32), (None, "64", 8), ("2", "6", 32), ("x", "6", 32), (None, "0", 32)]
    got = [jobs_of(*row) for row in table]
    # Red if a pool starts more than the variable asks or the grant gives, more than the CPUs,
    # fewer than the CPUs where nothing else bounds it, or reads the grant where WZ_JOBS asks.
    # The same table as the Rust rule's test, with a non-ASCII digit, which `str.isdigit` alone
    # would take.
    expect("the count asked, else the least of the CPUs and the grant",
           got == [32, 32, 4, 8, 8, 8, 8, 8, 8, 6, 8, 2, 6, 32], got)
    sources = [read("4", "6", 8)[1], read(None, "6", 8)[1], read("0", "x", 8)[1]]
    expect("each count names what bound it", sources == [JOBS_ENV, GRANT_ENV, MASK], sources)
    # One program's threads share its memory: red if `cores` lets the memory a pool's workers
    # need bound it, or loses a bound of the cores (the mask, the quota, the grant, WZ_JOBS).
    starved = Limits(32, None, 1024, "MemAvailable")
    expect("the cores of a run whose memory fits two pool workers",
           [cores({}, starved), jobs({}, starved)] == [32, 2], [cores({}, starved), jobs({}, starved)])
    by_core = [cores({GRANT_ENV: "8"}, starved), cores({}, Limits(32, 6, 1024, "x")), cores({}, Limits(4)),
               cores({JOBS_ENV: "3", GRANT_ENV: "8"}, starved), cores({JOBS_ENV: "64"}, Limits(4))]
    expect("the cores are the grant, the quota, the mask, or WZ_JOBS within the mask",
           by_core == [8, 6, 4, 3, 4], by_core)
    said = derive(None, "8", starved, by_memory=False)[2]
    expect("a count by the cores says the memory was not counted",
           "memory not counted" in said and "bound by BX_GRANT_CORES" in said, said)
    # What the run was given bounds the count: red if the memory is not read as workers of
    # WORKER_MB, a quota or a grant does not bound it, or WZ_JOBS does not override them all but
    # the mask.
    ample = Limits(4, None, 64000, "MemAvailable")
    tight = Limits(32, None, 3072, "MemAvailable")
    cases = [derive(None, None, ample)[:2], derive(None, None, tight)[:2],
             derive(None, None, Limits(32, 6, 64000, "MemAvailable"))[:2],
             derive(None, "8", Limits(32, None, 64000, "MemAvailable"))[:2],
             derive("20", None, tight)[:2], derive("64", None, ample)[:2],
             derive(None, None, Limits(8, None, 500, "cgroup memory.max"))[:2],
             derive(None, None, Limits(8))[:2]]
    expect("the least of the mask, the quota, the grant and the workers the memory holds",
           cases == [(4, MASK), (3072 // WORKER_MB, MEMORY), (6, QUOTA), (8, GRANT_ENV),
                     (20, JOBS_ENV), (4, JOBS_ENV), (1, MEMORY), (8, MASK)], cases)
    lines = [derive(None, None, tight)[2], derive("2", "6", Limits(16, 3, None))[2]]
    expect("the line says the count, what bound it and every limit",
           lines == [f"wz-jobs: {3072 // WORKER_MB} worker(s), bound by memory; cpus 32, cpu.max none, "
                     f"BX_GRANT_CORES none, memory 3072 MB by MemAvailable / {WORKER_MB} MB a worker = "
                     f"{3072 // WORKER_MB}",
                     "wz-jobs: 2 worker(s), by WZ_JOBS; derived 3, bound by cgroup cpu.max; cpus 16, cpu.max 3, "
                     "BX_GRANT_CORES 6, memory unknown"], lines)
    # The limits as the kernel writes them. Red if a quota is not the tightest of the cgroup and
    # those above it rounded up, a cgroup's memory is not its limit less what it holds (its file
    # cache is not held), `max` is read as a limit, or the least memory of the three is not the one read.
    import tempfile
    with tempfile.TemporaryDirectory(prefix="wz-jobs-selftest-") as tmp:
        root = Path(tmp) / "cg"
        (root / "a" / "b").mkdir(parents=True)
        files = {"cpu.max": "max 100000\n", "a/cpu.max": "max 100000\n", "a/b/cpu.max": "250000 100000\n",
                 "memory.max": "max\n", "memory.current": "1\n", "a/memory.max": str(4 << 30) + "\n",
                 "a/memory.current": str(2 << 30) + "\n", "a/memory.stat": f"anon 5\ninactive_file {1 << 30}\n",
                 "a/b/memory.max": "max\n", "a/b/memory.current": "5\n"}
        for name, text in files.items():
            (root / name).write_text(text, encoding="ascii")
        proc = Path(tmp) / "cgroup"
        proc.write_text("0::/a/b\n", encoding="ascii")
        meminfo = Path(tmp) / "meminfo"
        meminfo.write_text("MemTotal:       65536000 kB\nMemAvailable:   32768000 kB\n", encoding="ascii")
        read_cgroup = (cgroup_of(proc.read_text(encoding="ascii")), cpu_quota(root, "/a/b"),
                       cgroup_memory_mb(root, "/a/b"), cpu_quota(root, "/a"), cgroup_memory_mb(root, None))
        expect("a cgroup's quota and room, from it and those above it",
               read_cgroup == ("/a/b", 3, 3072, None, None), read_cgroup)
        (root / "a" / "cpu.max").write_text("100000 100000\n", encoding="ascii")
        free, holds_none, holds_much = (lambda: None), (lambda: 0), (lambda: 1500)
        given = [limits({}, proc, root, meminfo, free, holds_none),
                 limits({MEM_GRANT_ENV: "2048"}, proc, root, meminfo, free, holds_none),
                 limits({}, proc, Path(tmp) / "none", meminfo, free, holds_none),
                 limits({}, Path(tmp) / "none", root, Path(tmp) / "none", free, holds_none)]
        mask = cpus()
        unreserved = f"MemAvailable, reserved by nothing: {UNRESERVED_MB} MB at most"
        expect("the limits: the tightest quota, the least of the memories that reserve the run",
               given == [Limits(mask, 1, 3072, "cgroup memory.max"), Limits(mask, 1, 1920, MEM_GRANT_ENV),
                         Limits(mask, None, UNRESERVED_MB, unreserved), Limits(mask, None, None, "")], given)
        # Red if the workers were given the whole grant: the process that starts them holds 1500
        # MB of it already, and the grant's cgroup ends the run when they fill the rest.
        parent = [limits({MEM_GRANT_ENV: "2048"}, proc, Path(tmp) / "none", meminfo, free, holds_much),
                  limits({}, proc, Path(tmp) / "none", meminfo, free, holds_much),
                  limits({}, proc, Path(tmp) / "none", meminfo, lambda: 700, holds_much)]
        expect("the workers fit what the grant, the machine or the tool's budget leaves beside their parent",
               parent == [Limits(mask, None, 420, MEM_GRANT_ENV), Limits(mask, None, UNRESERVED_MB - 1500, unreserved),
                          Limits(mask, None, 700, HELD_BUDGET)], parent)
        # Red if MemAvailable alone counted as the run's: two runs side by side would each take it.
        lone = derive(None, None, limits({}, proc, Path(tmp) / "none", meminfo, free, holds_none))
        expect("a run nothing reserves takes a few workers of the machine's memory, and says why",
               lone[0] <= UNRESERVED_MB // WORKER_MB and "reserved by nothing" in lone[2], lone)
    mask = cpus()
    open_ = Limits(mask)
    seen = [jobs({}, open_), jobs({JOBS_ENV: str(mask + 7)}, open_), jobs({GRANT_ENV: str(mask + 7)}, open_),
            jobs({JOBS_ENV: "1", GRANT_ENV: str(mask + 7)}, open_), jobs({"OTHER": "9"}, open_),
            jobs({GRANT_ENV: "1"})]
    # Red if `jobs` reads other variables, puts the grant before the ask, does not hold to this
    # process's CPU mask, or does not read the limits where none are given.
    expect("jobs reads WZ_JOBS, the grant and the limits", seen == [mask, mask, mask, 1, mask, 1], (seen, mask))
    with tempfile.TemporaryDirectory(prefix="wz-jobs-selftest-") as tmp:
        # A tool held to a budget it fills itself, on a machine whose memory nothing else reserves.
        plenty = Path(tmp) / "meminfo"
        plenty.write_text("MemAvailable:   32768000 kB\n", encoding="ascii")

        def held_to(budget_mb: int | None) -> Callable[..., Limits]:
            return lambda env=None, room=lambda: budget_mb: limits(
                env, Path(tmp) / "none", Path(tmp) / "none", plenty, room, lambda: 0)

        ran_by = [(jobs({}, held_to(mb)({})), programs({}, held_to(mb))) for mb in (None, 0, WORKER_MB)]
        asked_for = [programs({JOBS_ENV: "1"}, held_to(0)), programs({GRANT_ENV: "1"}, held_to(0)),
                     programs({MEM_GRANT_ENV: "1"}, held_to(None))]
    few_mb = min(mask, UNRESERVED_MB // WORKER_MB)
    # Red if the programs a tool runs are counted against its own budget, which counts none of them, or
    # escape a bound of the run: the ask, the cores granted or the memory granted.
    expect("the programs a held tool runs are bound by what the run was given and not by the tool's own budget",
           ran_by == [(few_mb, few_mb), (1, few_mb), (1, few_mb)] and asked_for == [1, 1, 1], (ran_by, asked_for))
    with fixed(1), program_pool(9) as of_programs:
        at_once = of_programs._max_workers  # noqa: SLF001 -- the pool states its width nowhere else
    expect("a pool of programs takes a fixed count as every pool does", at_once == 1, at_once)
    widths = [workers(0, {JOBS_ENV: "4"}), workers(2, {JOBS_ENV: str(mask + 7)}), workers(9, {JOBS_ENV: "1"})]
    expect("a pool has no more workers than items, and at least one",
           widths == [1, min(2, mask), 1], widths)
    with fixed(mask + 7), fixed(mask + 8):
        inner = (jobs(), workers(mask + 9), jobs({JOBS_ENV: "1"}))
    with fixed(mask + 7):
        outer = jobs()
    # Red if a fixed count is read from the machine, outlives its scope, or stands in for a count
    # asked of an environment handed in.
    expect("a fixed count is every pool's of this process, inside its scope alone",
           (inner, outer, _FIXED) == ((mask + 8, mask + 8, 1), mask + 7, None), (inner, outer, _FIXED))
    ran: list[int] = []

    def note(item: int, add: int = 0) -> int:
        ran.append(item)
        return item * 10 + add

    with SerialPool(3) as pool:
        mapped = pool.map(note, [1, 2, 3], [0, 1, 2])
    # Red if the serial pool gives the results in the order its calls ran, or runs them first to
    # last, which would hide a pool function that reads its results in the order calls end.
    expect("the serial pool runs the calls last first and gives the results in the items' order",
           mapped == [10, 21, 32] and ran == [3, 2, 1], (mapped, ran))

    def fails_once(item: int) -> int:
        raise ValueError(item)

    held = SerialPool().submit(fails_once, 7)
    try:
        held.result()
        raised = None
    except ValueError as err:
        raised = err.args
    # Red if a call's error escapes `submit` instead of the future's `result`, as a pool's does.
    expect("a call that raises raises from its future's result", raised == (7,), raised)
    if "fork" in multiprocessing.get_all_start_methods():
        base = 100

        def made(i: int) -> int:
            if i == 3:
                raise ValueError(i)
            return base + i

        alone, wide = forked(made, 1, 6, 1), forked(made, 1, 6, 3)
        want = {1: 101, 2: 102, 3: None, 4: 104, 5: 105}
        order: list[int] = []
        taken = forked(lambda i: len(order), 0, 3, 1, full=lambda: True, take=lambda v: order.append(v) or v)
        # Red if a value is kept as it came, or taken only once every item is made.
        expect("what is kept of a value is made as it arrives",
               [v for v, _, _ in taken[0].values()] == [0, 1, 2], taken)
        few = forked(made, 1, 4, 3)
        expect("as many forks as items start where the room holds them", few[1] == 3, few)
        # Red if a fork does not start from what this process holds, an item is lost or made twice, or
        # a call that raises ends its worker.
        expect("forks make each item once, a call that raises none, whatever their number",
               {i: v for i, (v, _, _) in alone[0].items()} == want == {i: v for i, (v, _, _) in wide[0].items()}
               and (alone[1], wide[1]) == (1, 3) and os.getpid() not in {p for _, p, _ in wide[0].values()},
               (alone, wide))
        # Red if the workers after the first start without room, or a full one goes on.
        asked: list[tuple[int, int]] = []
        narrow = forked(made, 1, 6, 4, room=lambda more, pids: asked.append((more, len(pids))) or 0)
        full = forked(lambda i: os.getpid(), 0, 5, 2, full=lambda: True)
        expect("the workers after the first fit the room, and a full one gives its place to a fresh fork",
               narrow[1] == 1 and asked == [(3, 1)] and full[1] == 5
               and len({v for v, _, _ in full[0].values()}) == 5, (narrow, asked, full))

        def dies(i: int) -> int:
            if i in (0, 2):
                os.kill(os.getpid(), signal.SIGKILL)
            time.sleep(0.05)
            return i

        begun = time.monotonic()
        died = forked(dies, 0, 6, 3)
        # Red if a killed worker's end is not seen, its item's loss ends the rest, or one waits on it.
        expect("a worker that is killed costs the item it had alone",
               sorted(died[0]) == [1, 3, 4, 5] and time.monotonic() - begun < 30, died)
        # Red if a worker did not ask to end with this process.
        dying = forked(lambda i: tool_memory.death_signal(), 0, 2, 2)
        expect("each fork ends with the process that forked it",
               tool_memory.death_signal() is None or {v for v, _, _ in dying[0].values()} == {signal.SIGKILL}, dying)

        def stops(more: int, pids: list[int]) -> int:
            raise KeyboardInterrupt

        left: list[int] = []
        try:
            forked(lambda i: os.getpid(), 0, 3, 2, room=lambda more, pids: left.extend(pids) or stops(more, pids))
        except KeyboardInterrupt:
            pass
        # Red if a pool that is stopped leaves its workers running.
        expect("a pool that is stopped ends its workers", len(left) == 1 and not Path(f"/proc/{left[0]}").exists()
               or not Path("/proc/self").exists(), left)
    for f in fails:
        print(f"jobs selftest FAIL: {f}", file=sys.stderr)
    if fails:
        return 1
    print("jobs selftest: ok")
    return 0


if __name__ == "__main__":
    tool_memory.hold(__file__)
    if sys.argv[1:] == ["--selftest"]:
        sys.exit(selftest())
    if not sys.argv[1:]:
        print(jobs())
        sys.exit(0)
    if sys.argv[1:] == ["--cores"]:
        print(cores())
        sys.exit(0)
    print("usage: jobs.py --selftest | --cores | (no argument: the count)", file=sys.stderr)
    sys.exit(2)
