#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R5013 (no register item) -- how many workers a pool of this workspace's Python tools starts.

The one count every pool follows, by the rule of the Rust tools' `wz_corpus::jobs`
(`tools/wz-verify/wz-corpus/src/jobs.rs`): what the caller asks (`WZ_JOBS`), else the cores bx
granted the run (`BX_GRANT_CORES`), else one, and never more than the CPUs this process may run
on (its affinity mask). The count is the runner's to give: a run shares its machine with builds
and other runs, and takes more of it only where the runner says it may. A hosted job's runner is
the job's alone, so each job gives its pools every CPU (`WZ_JOBS`, set by the job's first step).

What a pool finds does not depend on the count, nor on the order its calls end in; each pool's
module holds that in its selftest with `InOrder`, a stand-in that runs the calls in an order the
test chooses, so no selftest starts a thread or a process of its own for it.

    python3 scripts/lib/jobs.py --selftest
    python3 scripts/lib/jobs.py             the count this process would start
"""

from __future__ import annotations

import concurrent.futures
import os
import sys
from collections.abc import Callable, Iterator, Mapping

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


class InOrder:
    """A pool's stand-in in a selftest: no thread and no process. A call submitted runs when a
    result is first asked or the pool is shut down, every waiting call then, one after another, in
    the order submitted or (`reverse`) the opposite one. A selftest that gives a function this
    where it takes a pool holds that what the function finds does not depend on the order its
    calls end in, as the docstring above asks of each pool's module, with no thread of its own
    (docs/deterministic-tests.md, section 10)."""

    def __init__(self, reverse: bool = False) -> None:
        self.reverse = reverse
        self.waiting: list[tuple[_Deferred, Callable, tuple, dict]] = []

    def submit(self, fn: Callable, /, *args: object, **kwargs: object) -> concurrent.futures.Future:
        future = _Deferred(self)
        self.waiting.append((future, fn, args, kwargs))
        return future

    def map(self, fn: Callable, *iterables: object) -> Iterator:
        futures = [self.submit(fn, *args) for args in zip(*iterables)]  # type: ignore[call-overload]
        return (f.result() for f in futures)

    def shutdown(self, wait: bool = True, *, cancel_futures: bool = False) -> None:
        if cancel_futures:
            for future, *_ in self.waiting:
                future.cancel()
            self.waiting.clear()
        self.run_waiting()

    def run_waiting(self) -> None:
        while self.waiting:
            future, fn, args, kwargs = self.waiting.pop(-1 if self.reverse else 0)
            if not future.set_running_or_notify_cancel():
                continue
            try:
                future.set_result(fn(*args, **kwargs))
            except BaseException as err:  # noqa: BLE001 -- the call's own outcome, as a pool keeps it
                future.set_exception(err)

    def __enter__(self) -> InOrder:
        return self

    def __exit__(self, *_exc: object) -> None:
        self.shutdown()


class _Deferred(concurrent.futures.Future):
    """A future of `InOrder`: asking its outcome runs the pool's waiting calls first."""

    def __init__(self, pool: InOrder) -> None:
        super().__init__()
        self._pool = pool

    def result(self, timeout: float | None = None) -> object:
        self._pool.run_waiting()
        return super().result(timeout)

    def exception(self, timeout: float | None = None) -> BaseException | None:
        self._pool.run_waiting()
        return super().exception(timeout)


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
    ran: list[str] = []

    def call(name: str) -> str:
        ran.append(name)
        if name == "bad":
            raise ValueError(name)
        return name.upper()

    for reverse in (False, True):
        ran.clear()
        with InOrder(reverse) as pool:
            futures = [pool.submit(call, n) for n in ("a", "bad", "c")]
            before = list(ran)
            first = futures[0].result()
        # Red if a call runs before a result is asked, the calls run in another order than the one
        # asked, or a call's error is another call's.
        expect("the calls wait for a result, then run in order or reversed, each with its own outcome",
               before == [] and ran == (["c", "bad", "a"] if reverse else ["a", "bad", "c"])
               and first == "A" and futures[2].result() == "C"
               and isinstance(futures[1].exception(), ValueError), (reverse, before, ran))
    with InOrder(True) as pool:
        mapped = list(pool.map(lambda x, y: x * y, [1, 2, 3], [4, 5, 6]))
    expect("map gives the results in the order of its items, whatever order they ran in", mapped == [4, 10, 18],
           mapped)
    ran.clear()
    pool = InOrder()
    left = pool.submit(call, "x")
    pool.shutdown(cancel_futures=True)
    # Red if a pool shut down with its waiting calls cancelled runs them, or one shut down plainly
    # leaves a call unrun.
    expect("a shutdown that cancels runs nothing, one that waits runs every call",
           ran == [] and left.cancelled(), ran)
    pool = InOrder()
    waited = pool.submit(call, "y")
    pool.shutdown()
    expect("a shutdown that waits runs every waiting call", ran == ["y"] and waited.result() == "Y", ran)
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
