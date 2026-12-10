#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- how many workers a pool of this workspace's Python tools starts.

The one count every pool follows, by the rule of the Rust tools' `wz_corpus::jobs`
(`tools/wz-verify/wz-corpus/src/jobs.rs`): what the caller asks (`WZ_JOBS`), else the cores bx
granted the run (`BX_GRANT_CORES`), else one, and never more than the CPUs this process may run
on (its affinity mask). The count is the runner's to give: a run shares its machine with builds
and other runs, and takes more of it only where the runner says it may. A hosted job's runner is
the job's alone, so each job gives its pools every CPU (`WZ_JOBS`, set by the job's first step).

What a pool finds does not depend on the count; each pool's module holds that in its selftest,
with a `SerialPool` in the pool's place: a pool function takes the pool it runs on
(`thread_pool`, `process_pool`), so the selftest of what it finds starts no thread or process.

    python3 scripts/lib/jobs.py --selftest
    python3 scripts/lib/jobs.py             the count this process would start
"""

from __future__ import annotations

import concurrent.futures
import os
import sys
from collections.abc import Callable, Iterable, Mapping
from typing import Any

#: The variable a caller asks for workers with.
JOBS_ENV = "WZ_JOBS"
#: The cores bx granted the run, the count where no caller asks.
GRANT_ENV = "BX_GRANT_CORES"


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


def read(asked: str | None, granted: str | None, cpus: int) -> tuple[int, str]:
    """The count of `jobs` from what it reads (the two variables' values and the CPUs), and the
    one it was read from. A value that is no positive count is read as unset."""
    for value, name in ((asked, JOBS_ENV), (granted, GRANT_ENV)):
        wanted = count(value)
        if wanted is not None:
            return max(1, min(wanted, cpus)), name
    return 1, "the default of one"


def jobs_of(asked: str | None, granted: str | None, cpus: int) -> int:
    """`jobs` of what it reads."""
    return read(asked, granted, cpus)[0]


def jobs(env: Mapping[str, str] | None = None) -> int:
    """How many workers a pool starts: `WZ_JOBS`, else `BX_GRANT_CORES`, else one, at most the
    CPUs of this process's mask."""
    env = os.environ if env is None else env
    return jobs_of(env.get(JOBS_ENV), env.get(GRANT_ENV), cpus())


def workers(items: int, env: Mapping[str, str] | None = None) -> int:
    """The workers of a pool over `items` items: `jobs`, no more than the items, at least one."""
    return max(1, min(items, jobs(env)))


#: How a pool function is given the pool it runs on, from its count of calls: `thread_pool` or
#: `process_pool` for a run, `SerialPool` for a selftest.
PoolOf = Callable[[int], Any]


def thread_pool(items: int) -> concurrent.futures.ThreadPoolExecutor:
    """A pool of threads for `items` calls, `workers(items)` at a time."""
    return concurrent.futures.ThreadPoolExecutor(max_workers=workers(items))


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
    # Red if a pool starts more than one worker unasked, more than the variable asks or the grant
    # gives, more than the CPUs, or reads the grant where WZ_JOBS asks. The same table as the Rust
    # rule's test, with a non-ASCII digit, which `str.isdigit` alone would take.
    expect("the count asked, else granted, else one, at most the CPUs",
           got == [1, 1, 4, 8, 1, 1, 1, 1, 8, 6, 8, 2, 6, 1], got)
    sources = [read("4", "6", 8)[1], read(None, "6", 8)[1], read("0", "x", 8)[1]]
    expect("each count names what it was read from",
           sources == [JOBS_ENV, GRANT_ENV, "the default of one"], sources)
    mask = cpus()
    seen = [jobs({}), jobs({JOBS_ENV: str(mask + 7)}), jobs({GRANT_ENV: str(mask + 7)}),
            jobs({JOBS_ENV: "1", GRANT_ENV: str(mask + 7)}), jobs({"OTHER": "9"})]
    # Red if `jobs` reads other variables, puts the grant before the ask, or does not hold to
    # this process's CPU mask.
    expect("jobs reads WZ_JOBS, the grant and the mask", seen == [1, mask, mask, 1, 1],
           (seen, mask))
    widths = [workers(0, {JOBS_ENV: "4"}), workers(2, {JOBS_ENV: str(mask + 7)}), workers(9, {})]
    expect("a pool has no more workers than items, and at least one",
           widths == [1, min(2, mask), 1], widths)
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
    for f in fails:
        print(f"jobs selftest FAIL: {f}", file=sys.stderr)
    if fails:
        return 1
    print("jobs selftest: ok")
    return 0


if __name__ == "__main__":
    if sys.argv[1:] == ["--selftest"]:
        sys.exit(selftest())
    if not sys.argv[1:]:
        print(jobs())
        sys.exit(0)
    print("usage: jobs.py --selftest | (no argument: the count)", file=sys.stderr)
    sys.exit(2)
