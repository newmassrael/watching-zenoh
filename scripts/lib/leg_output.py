#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a leg of a lane writes, read on its way to the run's log:
held to the leg's output budget, and searched for the diagnostics it carries.

## Why

A lane's legs write into the one log of the run (scripts/run-ci.sh tees its whole output), and a
leg that writes without end makes the log of every lane unreadable: one interop leg of Layer Z
printed the same backtrace for 3.3 million lines, and the run's log of 1.2 GB could not be opened
to read which lanes passed. Nothing bounded what a leg may write, so the defect read as a large
log and not as a red leg. A first error also hid every error after it, since cargo stops at the
first crate that fails and at the first test binary that fails; the runner now asks cargo to go on
(scripts/lib/artifact-root-bin/cargo, `WZ_CARGO_KEEP_GOING`), and what that brings out is counted
here, once per diagnostic, however many legs and forms print it.

## The budget (`--follow`)

The leg ledger (`_runci_leg` in scripts/run-ci.sh) runs a leg's command with each stream that
goes where the ledger's goes sent into a file of its own, and runs this beside it on those files:
what the leg writes is passed to the stream it was written to, as it arrives. A leg may write its
budget, M bytes (the lane's `_runci_legs_budget`, else the ledger's default). Of a leg past it,
the first and last K bytes are kept, K being half the budget rounded up, so a leg within it is
passed whole: the first K bytes as they arrive, the rest when the leg ends. Of one past it the
line

    <L> leg <name> wrote N bytes, over its budget M; kept the first and last K

stands between the two, and the run ends `OVER` (3), which the ledger reads as a failed leg: a
leg that writes without end is a defect, and keeping its ends is no pass. The two streams of a leg
share one count; where both go to one place they are one file, so their order is the order the
leg wrote them in. The ledger creates `--done` when the leg's command has returned; what arrives
after that (a process the leg left behind) is not read. A command that ends the shell it runs in
(`exit`) leaves no `--done`: the reader ends too once `--shell`, that shell, is no longer its parent,
passing what the leg wrote. One that read on would hold the run's log open, and the run with it.

## The diagnostics (`--diagnostics`, `--count`)

Every byte the leg wrote is read for diagnostics, the ones a budget drops included: a compiler
diagnostic (`error` or `warning`, its code if any, its message and the location of its
`-->` line; one with a code and no location, and the build failures rustc and cargo report with
none, by message), and a test libtest reports FAILED, by the test binary that ran it. The leg's
distinct ones are left in a file of the directory `--diagnostics` names; `--count` reads that
directory when the lane ends and prints

    <L> diagnostics: N distinct (E error(s), W warning(s), T failed test(s); R leg(s) read)

each counted once however many legs and forms print it. Cargo's own summaries (`could not
compile`, `generated N warnings`) carry no location and count nothing.

Usage:
    leg_output.py --follow --lane L --leg NAME --budget BYTES --done FILE --shell PID
                  [--out FILE] [--err FILE] [--diagnostics DIR]
    leg_output.py --count DIR --lane L
    leg_output.py --budget-bytes TEXT
    leg_output.py --selftest

Exit codes: 0 the leg within its budget (or the count printed); 3 `OVER`: past it; 2 usage;
1 the output could not be read or the diagnostics not left.
"""

from __future__ import annotations

import argparse
import os
import pathlib
import re
import signal
import sys
import tempfile
import threading
import time
from collections import deque
from typing import Callable

#: The status of a leg that wrote past its budget.
OVER = 3
#: How long the reader waits for more output when there is none, in seconds.
POLL_SECONDS = 0.02
#: The most a read takes of a file at once.
CHUNK = 1 << 16
#: The longest line read for diagnostics; the rest of a longer one is no part of any.
LINE_CAP = 1 << 16
#: The suffix of a leg's file of diagnostics in the lane's directory.
KEYS_SUFFIX = ".diagnostics"

_BUDGET = re.compile(r"^([1-9][0-9]*)([KMG]?)$")
_UNITS = {"": 1, "K": 1 << 10, "M": 1 << 20, "G": 1 << 30}

# A compiler diagnostic's first line and the location line that follows it.
_HEADER = re.compile(r"^(error|warning)(\[[A-Za-z0-9_:]+\])?: (.+?)\s*$")
_SPAN = re.compile(r"^\s*--> (\S.*?)\s*$")
# The build failures rustc and cargo report with no location: a link, a build script, a library.
_SPANLESS = re.compile(r"^error: (linking with |failed to run custom build command for |"
                       r"could not find native static library )")
# libtest's lines: the binary a run is of, and a test that failed.
_RUNNING = re.compile(r"^\s*Running (?:unittests )?(\S.*?) \((.+)\)\s*$")
_DOCTESTS = re.compile(r"^\s*Doc-tests (\S+)\s*$")
_TEST_FAILED = re.compile(r"^test (.+?) \.\.\. FAILED\s*$")
_HASH = re.compile(r"-[0-9a-f]{16}$")

KINDS = ("error", "warning", "test")


def budget_bytes(text: str) -> int:
    """The bytes a budget names: a count, or a count of KiB, MiB or GiB (`512K`, `16M`)."""
    m = _BUDGET.match(text.strip())
    if m is None:
        raise ValueError(f"a budget is a count of bytes, or of K, M or G of them; got '{text}'")
    return int(m.group(1)) * _UNITS[m.group(2)]


def kept_of(budget: int) -> int:
    """The bytes kept of each end of a leg past its budget: half of it, rounded up, so that a leg
    within its budget is passed whole."""
    return (budget + 1) // 2


def binary_of(path: str) -> str:
    """A test binary's name as libtest's `Running` line gives its path, its hash left out."""
    name = path.replace("\\", "/").rsplit("/", 1)[-1]
    if name.endswith(".exe"):
        name = name[:-4]
    return _HASH.sub("", name)


class Diagnostics:
    """The distinct diagnostics of what one leg wrote, read a line at a time per stream."""

    def __init__(self) -> None:
        self.keys: set[tuple[str, str]] = set()
        self._partial: dict[int, bytes] = {}
        self._pending: dict[int, tuple[str, str, str] | None] = {}
        self._binary: dict[int, str] = {}

    def feed(self, stream: int, data: bytes) -> None:
        buf = self._partial.get(stream, b"") + data
        lines = buf.split(b"\n")
        rest = lines.pop()
        for raw in lines:
            self._line(stream, raw[:LINE_CAP].decode("utf-8", "replace").rstrip("\r"))
        self._partial[stream] = rest[:LINE_CAP]

    def close(self) -> None:
        for stream, rest in list(self._partial.items()):
            if rest:
                self._line(stream, rest.decode("utf-8", "replace").rstrip("\r"))
            self._partial[stream] = b""
            self._settle(stream, None)

    def _settle(self, stream: int, location: str | None) -> None:
        """The header read on the line before: a diagnostic at `location`, else one by its code
        alone, else none (a summary)."""
        pending = self._pending.pop(stream, None)
        if pending is None:
            return
        level, code, message = pending
        if location is not None:
            self.keys.add((level, f"{level}{code}: {message} @ {location}"))
        elif code:
            self.keys.add((level, f"{level}{code}: {message}"))

    def _line(self, stream: int, line: str) -> None:
        span = _SPAN.match(line)
        if span and self._pending.get(stream) is not None:
            self._settle(stream, span.group(1))
            return
        self._settle(stream, None)
        header = _HEADER.match(line)
        if header:
            if _SPANLESS.match(line):
                self.keys.add(("error", line.strip()))
                return
            self._pending[stream] = (header.group(1), header.group(2) or "", header.group(3))
            return
        running = _RUNNING.match(line)
        if running:
            self._binary[stream] = binary_of(running.group(2))
            return
        doc = _DOCTESTS.match(line)
        if doc:
            self._binary[stream] = f"doc {doc.group(1)}"
            return
        failed = _TEST_FAILED.match(line)
        if failed:
            self.keys.add(("test", f"{self._binary.get(stream, '?')} :: {failed.group(1)}"))

    def rows(self) -> list[str]:
        return sorted(f"{kind}\t{text}" for kind, text in self.keys)


class Bounded:
    """What a leg writes, passed to the stream it was written to and held to its budget."""

    def __init__(self, outs: dict[int, object], lane: str, leg: str, budget: int,
                 marker_stream: int) -> None:
        self.outs = outs
        self.lane = lane
        self.leg = leg
        self.budget = budget
        self.keep = kept_of(budget)
        self.marker_stream = marker_stream
        self.total = 0
        self.head_room = self.keep
        self.tail: deque[list[object]] = deque()
        self.tail_len = 0
        self.last: dict[int, bytes] = {}
        self.diagnostics = Diagnostics()

    def _write(self, stream: int, data: bytes) -> None:
        if not data:
            return
        out = self.outs[stream]
        out.write(data)  # type: ignore[attr-defined]
        out.flush()  # type: ignore[attr-defined]
        self.last[stream] = data[-1:]

    def feed(self, stream: int, data: bytes) -> None:
        self.total += len(data)
        self.diagnostics.feed(stream, data)
        if self.head_room > 0:
            head = data[: self.head_room]
            self._write(stream, head)
            self.head_room -= len(head)
            data = data[len(head):]
        if not data:
            return
        self.tail.append([stream, data])
        self.tail_len += len(data)
        while self.tail_len > self.keep:
            excess = self.tail_len - self.keep
            first = self.tail[0]
            if len(first[1]) <= excess:  # type: ignore[arg-type]
                self.tail.popleft()
                self.tail_len -= len(first[1])  # type: ignore[arg-type]
            else:
                first[1] = first[1][excess:]  # type: ignore[index]
                self.tail_len -= excess

    def over(self) -> bool:
        return self.total > self.budget

    def finish(self) -> int:
        """Pass what is held, with the line that says what was dropped when the leg was past its
        budget; the run's status."""
        self.diagnostics.close()
        if self.over():
            line = (f"  {self.lane} leg {self.leg} wrote {self.total} bytes, over its budget "
                    f"{self.budget}; kept the first and last {self.keep}\n").encode()
            if self.last.get(self.marker_stream, b"\n") != b"\n":
                line = b"\n" + line
            self._write(self.marker_stream, line)
        for stream, data in self.tail:
            self._write(stream, data)  # type: ignore[arg-type]
        self.tail.clear()
        self.tail_len = 0
        return OVER if self.over() else 0


def follow(sources: list[tuple[pathlib.Path, int]], done: pathlib.Path, bounded: Bounded,
           idle: Callable[[], None], stop: threading.Event | None = None) -> int:
    """Read each source file as the leg writes it, until `done` exists and every source is read
    to its end; the run's status. `idle` is called each time every source is read to its end and
    the leg has not: the machine waits there for the leg to write more."""
    handles = [(open(path, "rb"), stream) for path, stream in sources]
    try:
        while True:
            moved = False
            for handle, stream in handles:
                data = handle.read(CHUNK)
                if data:
                    bounded.feed(stream, data)
                    moved = True
            if moved:
                continue
            if done.exists() or (stop is not None and stop.is_set()):
                for handle, stream in handles:
                    while True:
                        data = handle.read(CHUNK)
                        if not data:
                            break
                        bounded.feed(stream, data)
                break
            idle()
    finally:
        for handle, _ in handles:
            handle.close()
    return bounded.finish()


def waits_for(shell: int, stop: threading.Event, parent: Callable[[], int] = os.getppid,
              sleep: Callable[[float], None] = time.sleep) -> Callable[[], None]:
    """What `follow` does while the leg has written nothing more: wait, or end where `shell`, which
    runs the leg and would mark its end, is no longer this process's parent."""
    def idle() -> None:
        if parent() != shell:
            stop.set()
        else:
            sleep(POLL_SECONDS)
    return idle


def leave_diagnostics(directory: pathlib.Path, leg: str, rows: list[str]) -> None:
    """The leg's distinct diagnostics, one a line, in a file of its own in `directory`."""
    directory.mkdir(parents=True, exist_ok=True)
    fd, name = tempfile.mkstemp(prefix=f"{leg}.", suffix=KEYS_SUFFIX, dir=str(directory))
    with os.fdopen(fd, "w", encoding="utf-8") as handle:
        handle.write("".join(f"{row}\n" for row in rows))


def count_line(directory: pathlib.Path, lane: str) -> str | None:
    """The lane's summary of the diagnostics its legs left, or None when no leg left a file."""
    if not directory.is_dir():
        return None
    files = sorted(p for p in directory.iterdir() if p.name.endswith(KEYS_SUFFIX))
    if not files:
        return None
    rows: set[str] = set()
    for path in files:
        rows.update(line for line in path.read_text(encoding="utf-8").splitlines() if line)
    by_kind = {kind: sum(1 for row in rows if row.split("\t", 1)[0] == kind) for kind in KINDS}
    return (f"{lane} diagnostics: {len(rows)} distinct ({by_kind['error']} error(s), "
            f"{by_kind['warning']} warning(s), {by_kind['test']} failed test(s); "
            f"{len(files)} leg(s) read)")


# ---------------------------------------------------------------------------
# selftest
# ---------------------------------------------------------------------------

RUSTC_OUT = """\
   Compiling wz-x v0.1.0 (/w/crates/wz-x)
error[E0425]: cannot find value `y` in this scope
  --> crates/wz-x/src/lib.rs:10:5
   |
10 |     y
   |     ^ not found in this scope

warning: unused variable: `z`
 --> crates/wz-x/src/lib.rs:3:9
  |
3 |     let z = 1;
  |         ^ help: if this is intentional, prefix it with an underscore: `_z`

warning: unused variable: `z`
 --> crates/wz-x/src/other.rs:7:9

error[E0463]: can't find crate for `core`

warning: `wz-x` (lib) generated 2 warnings
error: could not compile `wz-x` (lib) due to 2 previous errors
warning: build failed, waiting for other jobs to finish...
error: failed to run custom build command for `wz-sys v0.1.0 (/w/crates/wz-sys)`
"""

TEST_OUT = """\
     Running unittests src/lib.rs (target/debug/deps/wz_x-0123456789abcdef)
test a::one ... ok
test a::two ... FAILED
     Running tests/e2e.rs (target/debug/deps/e2e-fedcba9876543210)
test a::two ... FAILED
test walks ... ok
   Doc-tests wz_x
test src/lib.rs - Thing (line 3) ... FAILED
"""


class _Sink:
    def __init__(self) -> None:
        self.data = b""

    def write(self, data: bytes) -> None:
        self.data += data

    def flush(self) -> None:
        pass


def _run(chunks: list[tuple[int, bytes]], budget: int, marker: int = 2,
         lane: str = "FX", leg: str = "noisy") -> tuple[int, _Sink, _Sink, Bounded]:
    out, err = _Sink(), _Sink()
    bounded = Bounded({1: out, 2: err}, lane, leg, budget, marker)
    for stream, data in chunks:
        bounded.feed(stream, data)
    return bounded.finish(), out, err, bounded


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, cond: bool, detail: object = "") -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  leg-output selftest FAIL: {name} {detail!r}", file=sys.stderr)

    # The budget.
    expect("a budget is a count of bytes", budget_bytes("4096") == 4096)
    expect("or of K, M or G of them", (budget_bytes("512K"), budget_bytes("16M"), budget_bytes("1G"))
           == (512 << 10, 16 << 20, 1 << 30))
    for word in ("", "0", "-1", "16MB", "1.5M", "M"):
        try:
            budget_bytes(word)
            expect(f"a budget of '{word}' is refused", False)
        except ValueError:
            expect(f"a budget of '{word}' is refused", True)
    expect("half a budget is kept of each end, rounded up", (kept_of(10), kept_of(11)) == (5, 6))

    data = bytes(range(256)) * 4
    status, out, err, _ = _run([(1, data[:300]), (1, data[300:])], len(data))
    expect("a leg at its budget passes whole", status == 0 and out.data == data and err.data == b"",
           (status, len(out.data)))
    status, out, err, _ = _run([(1, b"a\n"), (2, b"b\n"), (1, b"c\n")], 100)
    expect("each stream gets what was written to it",
           status == 0 and out.data == b"a\nc\n" and err.data == b"b\n", (out.data, err.data))
    big = b"".join(f"line {i:05d}\n".encode() for i in range(1000))
    status, out, err, bounded = _run([(1, big[i:i + 333]) for i in range(0, len(big), 333)], 1001)
    marker = f"  FX leg noisy wrote {len(big)} bytes, over its budget 1001; kept the first and last 501\n"
    expect("a leg past its budget ends OVER", status == OVER, status)
    expect("its first and last bytes are kept", out.data == big[:501] + big[-501:], len(out.data))
    expect("and the line says what it wrote and kept", err.data == marker.encode(), err.data)
    status, out, err, _ = _run([(1, big)], 1001, marker=1)
    expect("the line stands between the two ends, on a line of its own",
           out.data == big[:501] + b"\n" + marker.encode() + big[-501:], out.data[495:520])
    status, out, err, _ = _run([(1, b"x" * 6), (2, b"y" * 6), (1, b"z" * 6)], 10)
    expect("two streams share one count and keep their own tails",
           status == OVER and out.data == b"xxxxx" + b"zzzzz"
           and err.data == b"  FX leg noisy wrote 18 bytes, over its budget 10; kept the first and last 5\n",
           (out.data, err.data))
    status, out, err, bounded = _run([(2, RUSTC_OUT.encode())], 64)
    expect("what a budget drops is still read for diagnostics",
           status == OVER and ("error", "error[E0425]: cannot find value `y` in this scope @ "
                                         "crates/wz-x/src/lib.rs:10:5") in bounded.diagnostics.keys,
           sorted(bounded.diagnostics.keys))

    # The diagnostics.
    diag = Diagnostics()
    diag.feed(2, RUSTC_OUT.encode())
    diag.feed(2, RUSTC_OUT.encode())
    diag.close()
    rows = diag.rows()
    expect("a compiler diagnostic is read by its level, code, message and location, once",
           "error\terror[E0425]: cannot find value `y` in this scope @ crates/wz-x/src/lib.rs:10:5" in rows
           and len([r for r in rows if "E0425" in r]) == 1, rows)
    expect("one message at two locations is two",
           len([r for r in rows if r.startswith("warning\twarning: unused variable")]) == 2, rows)
    expect("a diagnostic with a code and no location is read by its code",
           "error\terror[E0463]: can't find crate for `core`" in rows, rows)
    expect("a build script's failure is read with no location",
           "error\terror: failed to run custom build command for `wz-sys v0.1.0 (/w/crates/wz-sys)`" in rows,
           rows)
    expect("cargo's summaries are no diagnostic",
           not any("could not compile" in r or "generated 2 warnings" in r or "build failed" in r
                   for r in rows), rows)
    expect("and nothing else is", len(rows) == 5, rows)
    diag = Diagnostics()
    text = RUSTC_OUT.encode()
    for i in range(0, len(text), 7):
        diag.feed(1, text[i:i + 7])
    diag.close()
    expect("a diagnostic split across reads is read the same", sorted(diag.rows()) == rows, diag.rows())
    diag = Diagnostics()
    diag.feed(1, TEST_OUT.encode())
    diag.close()
    expect("a failed test is read by its binary",
           diag.rows() == ["test\tdoc wz_x :: src/lib.rs - Thing (line 3)", "test\te2e :: a::two",
                           "test\twz_x :: a::two"], diag.rows())
    diag = Diagnostics()
    diag.feed(1, b"error: cannot find value\n")
    diag.feed(2, b"  --> crates/x/src/lib.rs:1:1\n")
    diag.close()
    expect("a location on the other stream is no header's", diag.rows() == [], diag.rows())
    diag = Diagnostics()
    diag.feed(1, b"warning: unused import: `a`")
    diag.close()
    expect("a last line with no newline and no location is no diagnostic", diag.rows() == [], diag.rows())

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        expect("no directory is no summary", count_line(root / "none", "FX") is None)
        lane = root / "diagnostics"
        leave_diagnostics(lane, "one", rows)
        leave_diagnostics(lane, "two", rows[:2] + ["test\twz_x :: a::two"])
        leave_diagnostics(lane, "three", [])
        expect("the lane counts each diagnostic once, over every leg read",
               count_line(lane, "FX") == "FX diagnostics: 6 distinct (3 error(s), 2 warning(s), "
               "1 failed test(s); 3 leg(s) read)", count_line(lane, "FX"))

        # The reader of a leg's files, as the ledger runs it: the leg writes while it is read.
        out_file, err_file, done = root / "out", root / "err", root / "done"
        out_file.write_bytes(b"")
        err_file.write_bytes(b"")

        # The leg writes one line to each file each time the reader has caught up with it, and
        # marks its end after the last: every write lands between two reads.
        steps = []

        def write_next() -> None:
            i = len(steps)
            steps.append(i)
            if i == 50:
                done.write_bytes(b"")
                return
            with open(out_file, "ab") as o, open(err_file, "ab") as e:
                o.write(f"o{i}\n".encode())
                e.write(f"e{i}\n".encode())

        out, err = _Sink(), _Sink()
        bounded = Bounded({1: out, 2: err}, "FX", "live", 1 << 20, 2)
        status = follow([(out_file, 1), (err_file, 2)], done, bounded, write_next)
        expect("a leg read while it writes is passed whole once it ends",
               status == 0 and out.data == b"".join(f"o{i}\n".encode() for i in range(50))
               and err.data == b"".join(f"e{i}\n".encode() for i in range(50)), (status, out.data[:20]))
        expect("the reader waits only when it has read all the leg wrote, once a write",
               len(steps) == 51, len(steps))
        with open(out_file, "ab") as o:
            o.write(b"after the end\n")
        out = _Sink()
        bounded = Bounded({1: out}, "FX", "late", 1 << 20, 1)
        expect("what a leg's file holds when it is read is read, done or not",
               follow([(out_file, 1)], done, bounded, lambda: steps.append(-1)) == 0
               and out.data.endswith(b"after the end\n") and len(steps) == 51,
               (out.data[-20:], len(steps)))

        # Red if a leg that ended its own shell, so that nothing marks its end, is read for ever, or
        # what it wrote as it ended is lost, or a reader whose shell still runs ends.
        done.unlink()
        out_file.write_bytes(b"before\n")
        parents = iter([7, 7, 1])
        waited: list[float] = []

        def parent_of() -> int:
            now = next(parents)
            if now == 1:
                with open(out_file, "ab") as o:
                    o.write(b"as it ended\n")
            return now

        out, stopped = _Sink(), threading.Event()
        status = follow([(out_file, 1)], done, Bounded({1: out}, "FX", "cut", 1 << 20, 1),
                        waits_for(7, stopped, parent_of, waited.append), stopped)
        expect("a leg that ended the shell it ran in is read to its end, and the reader ends",
               status == 0 and out.data == b"before\nas it ended\n" and waited == [POLL_SECONDS] * 2,
               (status, out.data, waited))

    print(f"leg-output selftest: {ok} passed, {bad} failed")
    return 1 if bad else 0


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="leg_output.py", description=(__doc__ or "").splitlines()[0])
    mode = p.add_mutually_exclusive_group(required=True)
    mode.add_argument("--follow", action="store_true",
                      help="pass a leg's output from --out and --err, held to --budget")
    mode.add_argument("--count", type=pathlib.Path, metavar="DIR",
                      help="print the lane's summary of the diagnostics its legs left in DIR")
    mode.add_argument("--budget-bytes", metavar="TEXT", help="print the bytes a budget names")
    mode.add_argument("--selftest", action="store_true")
    p.add_argument("--lane")
    p.add_argument("--leg")
    p.add_argument("--budget")
    p.add_argument("--done", type=pathlib.Path)
    p.add_argument("--shell", type=int, metavar="PID", help="the shell that runs the leg and starts this")
    p.add_argument("--out", type=pathlib.Path, help="the file the leg's stdout is written to")
    p.add_argument("--err", type=pathlib.Path, help="the file the leg's stderr is written to")
    p.add_argument("--diagnostics", type=pathlib.Path, metavar="DIR",
                   help="the lane's directory of the diagnostics its legs left")
    args = p.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.budget_bytes is not None:
        try:
            print(budget_bytes(args.budget_bytes))
        except ValueError as err:
            print(f"leg-output: {err}", file=sys.stderr)
            return 2
        return 0
    if args.count is not None:
        if not args.lane:
            print("leg-output: --count takes --lane L", file=sys.stderr)
            return 2
        line = count_line(args.count, args.lane)
        if line is not None:
            print(line)
        return 0
    if (not (args.lane and args.leg and args.budget and args.done and args.shell)
            or (args.out is None and args.err is None)):
        print("leg-output: --follow takes --lane --leg --budget --done --shell and --out or --err", file=sys.stderr)
        return 2
    try:
        budget = budget_bytes(args.budget)
    except ValueError as err:
        print(f"leg-output: {err}", file=sys.stderr)
        return 2
    sources = [(path, stream) for path, stream in ((args.out, 1), (args.err, 2)) if path is not None]
    bounded = Bounded({1: sys.stdout.buffer, 2: sys.stderr.buffer}, args.lane, args.leg, budget,
                      2 if args.err is not None else 1)
    # A run stopped from outside still passes what it holds before it ends.
    stop = threading.Event()
    signal.signal(signal.SIGTERM, lambda *_: stop.set())
    try:
        status = follow(sources, args.done, bounded, waits_for(args.shell, stop), stop)
    except OSError as err:
        print(f"  {args.lane} leg {args.leg}: its output could not be read: {err}", file=sys.stderr)
        return 1
    if args.diagnostics is not None:
        try:
            leave_diagnostics(args.diagnostics, args.leg, bounded.diagnostics.rows())
        except OSError as err:
            print(f"  {args.lane} leg {args.leg}: its diagnostics could not be left in "
                  f"{args.diagnostics}: {err}", file=sys.stderr)
            return 1
    return status


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
