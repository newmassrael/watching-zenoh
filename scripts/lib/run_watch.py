# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a run that hangs is ended by the program that started it, which can say in what.

bx ends a run that has said nothing for half an hour and keeps the last line it printed, which names what passed before. On
2026-12-26 two turns of the legs after a landing were held 42 and 48 minutes by one leg each, whose red said that its build had
passed. So `gate_turn.py` and `nondefault_legs.py` run their legs by `call_watching`.

The arms are in the selftest of scripts/lib/gate_turn.py."""

from __future__ import annotations

import contextlib
import os
import queue
import re
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path
from typing import Callable, Iterable, NamedTuple

#: The share of a core under which a run stands still, above what the loops that wait for a leg take: a unit bx ended had used
#: 16 s of CPU in half an hour.
IDLE_SHARE = 0.02
#: How long a run stands still before it is ended, and how often it is looked at, in seconds.
IDLE_SECS, LOOK_SECS = 300.0, 5.0
#: How many of the commands a hung run waits in are said, and how much of each.
ENDS_SAID, WORDS_OF_ONE = 3, 90
#: The commands that wait for the run itself, so say nothing of why it stands still: its log's tee and a leg's reader.
_WAITS_FOR_THE_RUN = re.compile(r"^tee |\bleg_output\.py --follow\b")


class Process(NamedTuple):
    """One process of a run: its parent, the CPU seconds it and the children it waited for used, and its command."""

    parent: int
    cpu: float
    words: str


def processes_of(root: int, proc: Path = Path("/proc")) -> dict[int, Process]:
    """The process `root` and all it started, by their ids, as `proc` says them now."""
    tick = os.sysconf("SC_CLK_TCK")
    every: dict[int, Process] = {}
    for entry in proc.iterdir():
        if not entry.name.isdigit():
            continue
        try:
            stat = (entry / "stat").read_text(encoding="utf-8", errors="replace")
            command = (entry / "cmdline").read_bytes().decode("utf-8", "replace")
        except OSError:
            continue
        # The name, in parentheses, may hold a blank or a parenthesis of its own.
        name, _, rest = stat.partition("(")[2].rpartition(")")
        fields = rest.split()
        words = [word.rpartition("/")[2] or word for word in command.split("\0") if word]
        every[int(entry.name)] = Process(int(fields[1]), sum(map(int, fields[11:15])) / tick, " ".join(words) or name)
    found = {pid: every[pid] for pid in [root] if pid in every}
    grown = True
    while grown:
        more = {pid: one for pid, one in every.items() if pid not in found and one.parent in found}
        found.update(more)
        grown = bool(more)
    return found


def waiting(run: dict[int, Process]) -> str:
    """What the processes of a run that stands still wait in: the commands of those that started none that still runs, and
    those that wait for the run itself only where there is no other."""
    parents = {one.parent for one in run.values()}
    every = [run[pid].words for pid in sorted(run) if pid not in parents]
    ends = list(dict.fromkeys(words[:WORDS_OF_ONE] for words in [w for w in every if not _WAITS_FOR_THE_RUN.search(w)] or every))
    return "; ".join(ends[:ENDS_SAID]) + (f"; {len(ends) - ENDS_SAID} more" if len(ends) > ENDS_SAID else "")


class Still:
    """How long a run has stood still: since it last printed, or its processes last worked `IDLE_SHARE` of a core."""

    def __init__(self, now: float, idle: float) -> None:
        self.idle, self._from, self._cpu = idle, now, 0.0

    def heard(self, now: float) -> None:
        self._from, self._cpu = now, -1.0

    def looked(self, now: float, cpu: float) -> bool:
        """Whether the run, which has used `cpu` seconds in all, has stood still for `idle` seconds. Fewer than before is a
        process that ended and was waited for by none of the run."""
        if self._cpu < 0 or cpu < self._cpu or cpu - self._cpu > IDLE_SHARE * self.idle:
            self._from, self._cpu = now if self._cpu >= 0 else self._from, cpu
        return now - self._from >= self.idle


class Hung(Exception):
    """A run was ended for standing still, or for saying nothing for longer than it was given; it says what its processes
    waited in, and `why` which of the two it was."""

    def __init__(self, waits: str, why: str) -> None:
        super().__init__(waits)
        self.why = why


def _rest(lines: queue.SimpleQueue[bytes]) -> Iterable[bytes]:
    """What a run that was ended had printed and nobody read, its last line unfinished as it may be: until its stream ends, or
    has nothing for a second, since a process the run left behind may hold it open."""
    with contextlib.suppress(queue.Empty):
        while line := lines.get(timeout=1.0):
            yield line


def call_watching(argv: list[str], env: dict[str, str], feed: Callable[[str], None], idle: float, look: float,
                  spent: Callable[[float], None] | None = None, *, cwd: Path | None = None, pass_fds: tuple[int, ...] = (),
                  silent: float | None = None, beside: bool = False, clock: Callable[[], float] = time.monotonic) -> int:
    """Run `argv` as `runci_plan.call_feeding` does. One that stands still for `idle` seconds is ended, and `Hung` raised; with
    `silent` so is one that prints nothing for that long, whatever it works. With `spent`, which is told the core-seconds of the
    run, it is one of several: what it prints is only given to `feed`. With `beside` the work of whatever else this process
    started counts as the run's: one that waits for a lock another of them holds hangs only once nothing works. The seconds
    are `clock`'s, asked at each look."""
    sys.stdout.flush()
    child = subprocess.Popen(argv, env=env, cwd=cwd, pass_fds=pass_fds, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    assert child.stdout is not None
    lines: queue.SimpleQueue[bytes] = queue.SimpleQueue()
    # What a run leaves behind may hold its stream open, so the reader is not waited for.
    threading.Thread(target=lambda out: [lines.put(line) for line in iter(out.readline, b"")] + [lines.put(b"")],
                     args=(child.stdout,), daemon=True).start()
    heard = clock()
    still = Still(heard, idle)
    while True:
        try:
            line = lines.get(timeout=look)
        except queue.Empty:
            run, now = processes_of(child.pid), clock()
            works = {pid: one for pid, one in processes_of(os.getpid()).items() if pid != os.getpid()} if beside else run
            stands, says_nothing = still.looked(now, sum(one.cpu for one in works.values())), silent is not None and now - heard >= silent
            if not stands and not says_nothing:
                continue
            for pid in run:
                with contextlib.suppress(ProcessLookupError):
                    os.kill(pid, signal.SIGKILL)
            child.wait()
            for line in _rest(lines):
                feed(line.decode("utf-8", "replace"))
            raise Hung(waiting(run), f"stood still for {idle:g} s" if stands else f"worked and said nothing for {silent:g} s") from None
        if not line and spent is not None:
            _, status, used = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
            spent(used.ru_utime + used.ru_stime)
            return child.returncode
        if not line:
            return child.wait()
        if spent is None:
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
        heard = clock()
        still.heard(heard)
        feed(line.decode("utf-8", "replace"))
