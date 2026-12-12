#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The boots of a host parity run (docs/upstream-parity.md section 5b): upstream's own example programs,
built once against the original (arm P), once against the wz preset that stands in for it (arm W) and
once against each other wz build a family ships in that place (an --arm, such as C), run on one host in
boots that take turns. It writes a run directory of the shape the verdict module reads
(`scripts/lib/kit_compare.py --run <dir>`), the shape the kit lane's compare runs have:

    <run>/manifest.tsv              one line per boot: round, image, the boot's directory
    <run>/<image>-r<round>/host.json   the boot's figures, one per metric, and the workloads it lost
    <run>/<image>-r<round>/*.out    what each program printed
    <run>/sizes/<image>/binary      a copy of the file the size cells read, and `binary.stripped`

A BOOT is one image running every workload once, each program started afresh:

  * rtt        z_pong listens, z_ping connects and makes --pings round trips of 8 bytes after its
               warm-up; the boot's figure is the median round trip (microseconds). The C families read it
               in nanoseconds: rtt_clock.c (--rtt-clock-shim), preloaded into z_ping of both arms, times the
               interval z_ping times on CLOCK_MONOTONIC, and the figure is the nearest-rank median of those
               round trips, as perf_probe.c takes its p50, held to the microsecond of the one z_ping
               printed. The other families read what z_ping printed;
  * nodrop_<n>B  the throughput cell: the no-drop rate of n bytes (nodrop.py's search, RFC 2544: the
               highest rate OFFERED at which every message is delivered), paced_pub and count_sub both of
               the arm, and the CPU of the two per message in a trial at that rate with the publisher
               sleeping between its slots (nanoseconds); the Rust family has no paced pair and loses it;
  * thr_<n>B   a DIAGNOSTIC, written to the boot's `diagnostic` and never graded: z_sub_thr listens,
               z_pub_thr connects and publishes n bytes as fast as it can; after
               --warmup-s the subscriber's reports of --window-s seconds are read: the boot's
               throughput is their median (messages a second), and the CPU of both processes over the
               same window (/proc/<pid>/stat) divided by what the median rate delivers in it is the
               CPU per message (nanoseconds); a window short of the subscriber's reports is lost with
               the publisher's own reports beside them where it prints any (zenoh-pico's does), so a
               subscriber that stopped receiving under the flood is told from a host that was busy;
  * pubsub     z_sub listens, z_put connects, puts once and leaves; the subscriber must print the sample;
  * query      z_queryable listens, z_get connects and must print a reply;
  * heap       pubsub, query and thr at the largest size run again with heap_peak.so preloaded: the
               heap peak of the two processes, summed (bytes). The timed workloads run without it, so
               the shim's cost is in no time or CPU figure;
  * fanin_<n>p_<w>us_<s>B  one per --fan-in N:W[:S], the C families only: work_sub.c listens and spins W
               microseconds in each call of its callback, n of upstream's z_pub_thr connect and publish
               s bytes (8 unless S says) as fast as they can; after --warmup-s, the boot's throughput is
               the samples work_sub counted in --window-s seconds over the time between its first and
               last report in the window (messages a second), and its own CPU over the window divided
               by what that rate delivers in it is the subscriber's CPU per message (nanoseconds). It
               reads one subscriber against several faces, which the pair steps never load.

--steps names the steps a boot runs, each a step's name or the part before an underscore of several
(nodrop, heap, fanin, and thr for the diagnostic); without it a boot runs all of them. Only the
programs of the steps run must be in DIR.

The RSS of a workload is the peak resident set of each of its two processes, summed (KiB). Each program
is started under the launcher --rss-wrapper (fork_rss.c), which forks it and reports its maxrss: the
maxrss of a child this runner reaps itself is at least this runner's own resident set, which Linux keeps
across the child's exec, so every program would read as at least the runner. Every figure of a pair is
the sum of its two processes, because both arms run both sides: a cost moved from one side to the other
is the same cost.

A timed workload (rtt, thr) is VALID only when the CPUs it was pinned to were used by nothing else
(nodrop.py's rule: the busy time of those CPUs less the CPU time of the two processes, over the CPU
seconds the workload had, at most 10 percent); an invalid one is run again, up to six times. A
functional workload (pubsub, query) that did not deliver is run again, up to three times. A workload
that never became valid leaves its metrics out of the boot and says why in `lost`.

The ORDER of the boots turns by round: with two images it alternates (A B, B A, A B, ...) as the kit
lane's compare does, and with more each round starts one image later (A B C, B C A, C A B, ...), so a
drift of the host over the run falls on every image alike.

    parity.py --family pico|c|rust --bin-dir DIR --run DIR --boots N --image KEY --reference KEY
              --rss-wrapper PATH [--sizes 8,1024] [--client-cpus CPUS] [--server-cpus CPUS] [--pings 20000]
              [--warmup-s 3] [--window-s 10] [--nodrop-trial-s 3] [--heap-shim PATH] [--rtt-clock-shim PATH]
              [--arm ARM=KEY ...] [--size-binary ARM=PATH ...] [--steps rtt,fanin,...] [--fan-in N:W[:S] ...]
    parity.py --selftest
              the launcher, built here with cc, read from a runner that holds BALLAST_MIB

DIR holds <program>_P, <program>_W and <program>_<ARM> of each --arm for z_put z_sub z_get z_queryable
z_pub_thr z_sub_thr z_ping z_pong, and for the C families paced_pub and count_sub. The client side
(z_ping, z_pub_thr, z_put, z_get, paced_pub) is pinned to the client role and the server side to the
server role of the one rule of cpu_layout.py (plan pair): a side whose flag names CPUs is held to them
once checked, a side whose flag is unset is derived from the host's topology, and the runner itself is
pinned to the harness's core. Every boot's host.json carries the layout (`layout`, the record), which
kit_compare.py holds to one per run; a boot written before the record is read as the old fixed default,
LEGACY_LAYOUT.
"""

from __future__ import annotations

import argparse
import contextlib
import json
import os
import pathlib
import random
import re
import shutil
import signal
import statistics
import struct
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import cpu_layout  # noqa: E402
from nodrop import FOREIGN_LIMIT, MAX_RUNS, busy_seconds, cpu_list, search, trial  # noqa: E402
from readiness import await_listed, endpoint_fact  # noqa: E402

CLOCK_TICKS = os.sysconf("SC_CLK_TCK")
#: The CPUs a boot written before the layout record ran on unless it was told others: the flags' old defaults.
LEGACY_LAYOUT = {"client": "4-7", "server": "8-11"}
PROGRAMS = ("z_put", "z_sub", "z_get", "z_queryable", "z_pub_thr", "z_sub_thr", "z_ping", "z_pong")
FAMILIES = ("pico", "c", "rust")
#: The paced pair of the no-drop search (scripts/host-bench/paced_pub.c and count_sub.c), C sources that
#: bench_api.h builds against a zenoh-pico or a zenoh-c API; the Rust family has no such pair.
NODROP_PROGRAMS = ("paced_pub", "count_sub")
NODROP_FAMILIES = ("pico", "c")
#: The fan-in step's programs: upstream's free-running publisher, several of it, and work_sub.c, which is C
#: as the paced pair is.
FANIN_PROGRAMS = ("z_pub_thr", "work_sub")
FANIN_FAMILIES = NODROP_FAMILIES
#: The payload of a fan-in whose --fan-in names none.
FANIN_SIZE = 8
#: A fan-in step's name, as fanin_name writes it.
FANIN_NAME = re.compile(r"^fanin_(\d+)p_(\d+)us_(\d+)B$")
#: work_sub.c's report: what it counted since its start, and when it read the count (CLOCK_MONOTONIC).
WORK_REPORT = re.compile(r"^work_sub received=(\d+) at_ns=(\d+)$")
#: A functional workload that did not deliver is run again this many times in all.
FUNCTIONAL_RUNS = 3
#: The fewest subscriber reports a throughput window must hold to give a median.
MIN_REPORTS = 5

#: zenoh-c and zenoh print `rtt=<n>µs`; zenoh-pico prints the bare number.
RTT_TAGGED = re.compile(r"rtt=(\d+(?:\.\d+)?)")
#: A throughput report: zenoh-pico prints the bare rate, zenoh-c and zenoh `<rate> msg/s`. The lines a
#: subscriber prints when it is dropped (`Received ... msg/s`, `Stats being dropped ...`) do not match.
BARE_NUMBER = re.compile(r"^\s*(\d+(?:\.\d+)?)\s*(?:msg/s)?\s*$")
#: z_sub of all three: `>> [Subscriber] Received (...)` or `Received PUT (...)`.
DELIVERED = re.compile(r">> \[Subscriber\] Received")
#: z_get of all three prints a reply as `>> Received ('key': 'value')` (zenoh-pico: `>> Received PUT (`);
#: zenoh-pico also prints `>> Received query final notification`, which is no reply.
REPLIED = re.compile(r">> Received[^\n]*\('")
#: The lines of a launcher's report (fork_rss.c), each read only once its newline is written.
REPORT_PID = re.compile(r"^pid=(\d+)\n", re.M)
REPORT_RSS = re.compile(r"^peak_rss_kib=(\d+)\n", re.M)
#: The seconds a launcher is given to fork its program.
LAUNCH_WAIT_S = 5.0


class Lost(Exception):
    """A workload that did not give a valid figure: the reason is the message."""


def fanin_name(publishers: int, work_us: int, size: int) -> str:
    return f"fanin_{publishers}p_{work_us}us_{size}B"


def parse_fan_in(text: str) -> tuple[int, int, int]:
    """--fan-in N:W[:S]: N publishers (at least one), W microseconds of callback work, S bytes a sample."""
    words = text.split(":")
    if len(words) not in (2, 3) or not all(w.isdigit() for w in words):
        raise ValueError(f"--fan-in takes N:W or N:W:S, whole numbers, not {text!r}")
    publishers, work_us = int(words[0]), int(words[1])
    size = int(words[2]) if len(words) == 3 else FANIN_SIZE
    if publishers < 1 or size < 1:
        raise ValueError(f"--fan-in {text!r}: a fan-in has at least one publisher and a payload of a byte")
    return publishers, work_us, size


#: The arms every run has: the original and the wz preset that stands in for it.
BASE_ARMS = ("P", "W")
#: An arm's name, the suffix of its programs in the bin directory.
ARM_NAME = re.compile(r"^[A-Z]$")


def parse_arm(text: str, taken: set[str]) -> tuple[str, str]:
    """--arm ARM=KEY: one more wz image of the run, its programs <program>_<ARM> and its boots keyed KEY. ARM is
    one capital letter no arm of `taken` is; KEY is not empty."""
    arm, sep, key = text.partition("=")
    if not sep or not ARM_NAME.match(arm) or not key:
        raise ValueError(f"--arm takes ARM=KEY, ARM one capital letter and KEY not empty, not {text!r}")
    if arm in taken:
        raise ValueError(f"--arm {text!r}: the run has an arm {arm} already")
    return arm, key


def boot_order(arms: list[str], rnd: int) -> list[str]:
    """The arms of round `rnd` (from 1) in the order they boot: the list turned one place a round, so two arms
    alternate and each of several holds each place once in as many rounds."""
    turn = (rnd - 1) % len(arms)
    return arms[turn:] + arms[:turn]


def wanted(steps: list[str] | None, name: str) -> bool:
    return steps is None or any(name == s or name.startswith(s + "_") for s in steps)


def step_plan(sizes: list[int], heap: bool, fan_ins: list[tuple[int, int, int]],
              steps: list[str] | None) -> list[tuple[str, bool]]:
    """Every step a boot runs, in order, with whether it is graded: the free-running pairs come last and
    are diagnostics (Boot.run)."""
    graded = ["rtt", *(f"nodrop_{s}B" for s in sizes), "pubsub", "query"]
    if heap:
        graded += ["heap_pubsub", "heap_query", f"heap_thr_{max(sizes)}B"]
    graded += [fanin_name(*spec) for spec in fan_ins]
    plan = [(name, True) for name in graded] + [(f"thr_{s}B", False) for s in sizes]
    return [(name, grade) for name, grade in plan if wanted(steps, name)]


def programs_of_step(family: str, name: str) -> tuple[str, ...]:
    """The programs a step runs; none for a step its family loses without running anything (a C program
    of a family that has none)."""
    kind = name.removeprefix("heap_").partition("_")[0]
    if kind == "nodrop":
        return NODROP_PROGRAMS if family in NODROP_FAMILIES else ()
    if kind == "fanin":
        return FANIN_PROGRAMS if family in FANIN_FAMILIES else ()
    return {"rtt": ("z_ping", "z_pong"), "pubsub": ("z_sub", "z_put"), "query": ("z_queryable", "z_get"),
            "thr": ("z_sub_thr", "z_pub_thr")}[kind]


def programs_needed(family: str, plan: list[tuple[str, bool]]) -> list[str]:
    """The programs a run of the plan needs in the bin directory, each as <program>_<arm> of every arm."""
    return list(dict.fromkeys(p for name, _ in plan for p in programs_of_step(family, name)))


def work_reports(lines: list[str]) -> list[tuple[int, int]]:
    """work_sub's reports among the lines it printed, (count, instant in ns)."""
    return [(int(m.group(1)), int(m.group(2))) for m in map(WORK_REPORT.match, lines) if m]


def report_rate(reports: list[tuple[int, int]]) -> float:
    """The rate between the first and the last report, counts a second; 0 when no time passed between them."""
    (n0, t0), (n1, t1) = reports[0], reports[-1]
    return (n1 - n0) / ((t1 - t0) / 1e9) if t1 > t0 else 0.0


def rates(lines: list[str]) -> list[float]:
    """The positive rates among the lines a throughput program printed."""
    found = [float(m.group(1)) for m in map(BARE_NUMBER.match, lines) if m]
    return [r for r in found if r > 0]


def rtt_median(rtts: list[float]) -> float:
    """The median round trip of a run in microseconds. The examples print whole microseconds, and two
    engines whose round trips are a few percent apart then print the same one, so the median of whole
    numbers is read inside the microsecond it falls in: as far through it as the runs that printed it
    are, taken as spread evenly over it (`statistics.median_grouped`)."""
    if all(rtt.is_integer() for rtt in rtts):
        return statistics.median_grouped(rtts, interval=1)
    return statistics.median(rtts)


def clock_median_us(data: bytes, pings: int) -> float:
    """The median round trip of z_ping, in microseconds with the nanoseconds kept, from what rtt_clock.c
    wrote while it ran: its last `pings` words are the measured loop's, one a ping, after the warm-up's.
    The nearest-rank median, as perf_probe.c takes its p50. Lost when the file holds fewer, or a word of
    a start the shim did not see made (-1), or a write cut short."""
    if pings < 1:
        raise Lost("no round trip was asked of z_ping")
    if len(data) % 8:
        raise Lost(f"rtt_clock.c left {len(data)} bytes, not whole words: a write was cut short")
    words = struct.unpack(f"={len(data) // 8}q", data)
    if len(words) < pings:
        raise Lost(f"rtt_clock.c timed {len(words)} intervals, fewer than the {pings} round trips "
                   "(was the shim preloaded?)")
    trips = sorted(words[len(words) - pings:])
    if trips[0] < 0:
        raise Lost("rtt_clock.c was asked the time since a start it did not see made")
    return trips[(pings + 1) // 2 - 1] / 1000.0


def agrees_with_printed(timed: float, printed: list[float]) -> bool:
    """Whether the shim's median round trip (clock_median_us) is the one z_ping printed in whole
    microseconds, the nearest-rank median of its lines: in that microsecond, or the one beside it either
    way, since the shim's reads stand a few nanoseconds from the library's and can carry a round trip that
    ends at a microsecond's edge across it."""
    whole = sorted(printed)[(len(printed) + 1) // 2 - 1] if printed else -2.0
    return whole - 1.0 <= timed < whole + 2.0


def shortfall(before: list[float], window: list[float], published: list[float]) -> str:
    """Why a throughput window holds fewer than MIN_REPORTS rates of the subscriber, from its rates
    before the window and in it and the publisher's own rates in it. zenoh-pico's z_pub_thr prints its
    rate as its subscriber does (zenoh-c's and zenoh's print none), and a publisher that goes on
    reporting while its subscriber is silent is a pair whose link stopped delivering: a failure of the
    pair under the flood, which a busy host or a slow start does not explain and a retry does not cure."""
    said = f"the subscriber reported {len(window)} rates in the window, fewer than {MIN_REPORTS}"
    if len(published) < MIN_REPORTS:
        return said
    if before:
        return (f"{said}, and {len(before)} before it, while the publisher reported {len(published)} in "
                "the window: the subscriber stopped receiving while the publisher went on putting")
    return (f"{said} and none before it, while the publisher reported {len(published)} in the window: "
            "nothing the publisher put was received")


def endpoint() -> str:
    return f"tcp/127.0.0.1:{20000 + random.randrange(20000)}"


def common(family: str, role: str, where: str) -> list[str]:
    """The session's arguments, as each family's examples take them: peer mode, one endpoint, and for
    zenoh-c and zenoh the multicast scouting off, so a session meets only the other side and never a
    node of another run on the host (zenoh-pico's peer does not scout here)."""
    words = ["-m", "peer", "-l" if role == "listen" else "-e", where]
    if family != "pico":
        words.append("--no-multicast-scouting")
    return words


def ping_args(family: str, pings: int, warmup_s: float, where: str) -> list[str]:
    if family == "pico":
        return ["-s", "8", "-n", str(pings), "-w", str(int(warmup_s * 1000)), *common(family, "connect", where)]
    if family == "c":
        return ["8", "-n", str(pings), "-w", str(int(warmup_s * 1000)), *common(family, "connect", where)]
    return ["8", "-n", str(pings), "-w", f"{warmup_s:g}", *common(family, "connect", where)]


def pub_thr_args(family: str, size: int, where: str) -> list[str]:
    if family == "pico":
        return ["-s", str(size), *common(family, "connect", where)]
    return [str(size), *common(family, "connect", where)]


def thr_key(family: str) -> str:
    """The key upstream's z_pub_thr publishes on: thr in zenoh-pico's examples, test/thr in zenoh-c's."""
    return "thr" if family == "pico" else "test/thr"


def work_sub_args(family: str, work_us: int, where: str) -> list[str]:
    words = ["-m", "peer", "-l", where, "-k", thr_key(family), "-w", str(work_us)]
    if family != "pico":
        words.append("-n")
    return words


def sub_thr_args(family: str, where: str) -> list[str]:
    if family == "pico":
        return common(family, "listen", where)
    # Rounds of upstream's default size, and more of them than a window holds: the subscriber is
    # stopped, it does not stop by itself inside the window.
    return ["-s", "1000000", *common(family, "listen", where)]


class Process:
    """One program of a workload, pinned, its output line-buffered into a file. It is reaped with
    wait4, which gives its resource use whether it exited or was stopped by a signal.

    Started under the launcher `rss_wrapper` (fork_rss.c), the program is forked by the launcher and
    not by this runner, and the launcher's report holds the program's pid and its peak resident set:
    the maxrss of a child this runner reaps is at least this runner's own resident set, which Linux keeps
    across the child's exec. `pid` is then the launcher's, which is waited for and signalled (it passes a
    stop on), and `program_pid` the program's, whose /proc entries are read."""

    def __init__(self, argv: list[str], cpus: str, out: pathlib.Path, env: dict[str, str],
                 rss_wrapper: str | None = None):
        self.out_path = out
        self.out = out.open("wb")
        pinned = ["taskset", "-c", cpus, "stdbuf", "-oL", "-eL", *argv]
        self.report: pathlib.Path | None = None
        if rss_wrapper is None:
            full = dict(os.environ)
            full.update(env)
            self.popen = subprocess.Popen(pinned, stdout=self.out, stderr=subprocess.STDOUT, env=full)
        else:
            self.report = out.with_suffix(".rss")
            # A retried workload starts under the same name: a report left by the last try is not this one's.
            self.report.unlink(missing_ok=True)
            # Set after the launcher's fork, so a preloaded shim counts the program and never the launcher.
            assigned = [f"{name}={value}" for name, value in env.items()]
            self.popen = subprocess.Popen([rss_wrapper, str(self.report), *(["env", *assigned] if assigned else []),
                                           *pinned], stdout=self.out, stderr=subprocess.STDOUT)
        self.pid = self.popen.pid
        self.status: int | None = None
        self.rusage = None
        self.program_pid = self.pid if self.report is None else self.forked_pid()

    def report_text(self) -> str:
        try:
            return "" if self.report is None else self.report.read_text(encoding="ascii", errors="replace")
        except OSError:
            return ""

    def forked_pid(self) -> int | None:
        """The program's pid once the launcher's report names it; None when the launcher ended, or did
        not fork it in LAUNCH_WAIT_S."""
        deadline = time.monotonic() + LAUNCH_WAIT_S
        while True:
            # Read after the look at the launcher, so a launcher that wrote the line and ended is not missed.
            ended = self.reap(0)
            found = REPORT_PID.search(self.report_text())
            if found is not None:
                return int(found.group(1))
            if ended or time.monotonic() >= deadline:
                return None
            time.sleep(0.005)

    def reap(self, timeout: float) -> bool:
        deadline = time.monotonic() + timeout
        while self.rusage is None:
            pid, status, rusage = os.wait4(self.pid, os.WNOHANG)
            if pid == self.pid:
                self.status, self.rusage = status, rusage
                # The Popen object must not wait for a child that is gone.
                self.popen.returncode = os.waitstatus_to_exitcode(status)
                break
            if time.monotonic() >= deadline:
                return False
            time.sleep(0.02)
        return True

    def stop(self) -> None:
        if self.rusage is None:
            try:
                os.kill(self.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            if not self.reap(5.0):
                # The program is killed and not its launcher, so the launcher still reaps it and reports.
                launched = self.report is not None and self.program_pid is not None
                with contextlib.suppress(ProcessLookupError):
                    os.kill(self.program_pid if launched else self.pid, signal.SIGKILL)
                if not self.reap(5.0) and launched:
                    os.kill(self.pid, signal.SIGKILL)
                    self.reap(5.0)
        self.out.close()

    def cpu_seconds(self) -> float | None:
        """User and system time of all the program's threads so far, or None when it has ended."""
        if self.program_pid is None:
            return None
        try:
            text = pathlib.Path(f"/proc/{self.program_pid}/stat").read_text(encoding="ascii", errors="replace")
        except OSError:
            return None
        fields = text[text.rindex(")") + 2:].split()
        if fields[0] == "Z":
            return None
        return (int(fields[11]) + int(fields[12])) / CLOCK_TICKS

    def own_seconds(self) -> float:
        return 0.0 if self.rusage is None else self.rusage.ru_utime + self.rusage.ru_stime

    def rss_kib(self) -> int:
        """The program's peak resident set, as its launcher read it. Raises Lost when there is none: a
        program started without the launcher, whose reaped maxrss is at least this runner's, or one whose
        launcher ended before it could report."""
        if self.report is None:
            raise Lost(f"{self.out_path.name} was started without the launcher that reads its peak resident set")
        found = REPORT_RSS.search(self.report_text())
        if found is None:
            raise Lost(f"{self.out_path.name}: its launcher reported no peak resident set")
        return int(found.group(1))

    def text(self) -> str:
        return self.out_path.read_text(encoding="utf-8", errors="replace")


class Boot:
    """One image's boot: where its programs are, how they are pinned, and where they write."""

    def __init__(self, args: argparse.Namespace, arm: str, directory: pathlib.Path):
        self.args = args
        self.family = args.family
        self.arm = arm
        self.dir = directory
        self.cpus = sorted(set(cpu_list(args.client_cpus)) | set(cpu_list(args.server_cpus)))
        #: A step that gave some of its figures and lost the others says here why.
        self.partly_lost: dict[str, str] = {}

    def program(self, name: str) -> str:
        return str(pathlib.Path(self.args.bin_dir) / f"{name}_{self.arm}")

    def start(self, name: str, argv: list[str], side: str, tag: str, heap: bool = False,
              clock: bool = False) -> Process:
        env = {}
        if heap:
            env = {"LD_PRELOAD": self.args.heap_shim, "HEAP_PEAK_FILE": str(self.dir / f"{tag}.{name}.heap")}
        elif clock:
            env = {"LD_PRELOAD": self.args.rtt_clock_shim, "RTT_CLOCK_FILE": str(self.dir / f"{tag}.{name}.rtt")}
        cpus = self.args.client_cpus if side == "client" else self.args.server_cpus
        return Process([self.program(name), *argv], cpus, self.dir / f"{tag}.{name}.out", env,
                       self.args.rss_wrapper)

    def heap_peak(self, tag: str, name: str) -> int:
        path = self.dir / f"{tag}.{name}.heap"
        data = path.read_bytes() if path.exists() else b""
        if len(data) < 16:
            raise Lost(f"{name} left no heap figures in {path.name} (was the shim preloaded?)")
        return struct.unpack("<qq", data[:16])[0]

    @staticmethod
    def await_server(proc: Process, name: str, where: str) -> None:
        """Returns once the kernel lists the socket of the server side `proc` listening on `where` (readiness.py),
        the fact the other side dials; raises Lost when it ended first or was not bound in readiness.BOUND_S."""
        why = await_listed(lambda: not proc.reap(0), *endpoint_fact(where))
        if why is not None:
            raise Lost(f"{name} was not ready: {why}")

    # -- the timed workloads ------------------------------------------------------------------------

    def timed(self, body) -> dict[str, float]:
        """Run `body` until it gave figures while the pinned CPUs were used by nothing else (up to
        six runs; a run that gave no figures counts as one)."""
        reasons = []
        for _ in range(MAX_RUNS):
            busy0, wall0 = busy_seconds(self.cpus), time.monotonic()
            try:
                figures, procs = body()
            except Lost as why:
                reasons.append(str(why))
                time.sleep(1)
                continue
            wall = time.monotonic() - wall0
            own = sum(p.own_seconds() for p in procs)
            foreign = max(0.0, busy_seconds(self.cpus) - busy0 - own) / (wall * len(self.cpus))
            if foreign <= FOREIGN_LIMIT:
                return figures
            reasons.append(f"the pinned CPUs were {foreign * 100:.0f}% used by something else")
            time.sleep(5)
        raise Lost("no valid run in " + str(MAX_RUNS) + ": " + "; ".join(reasons))

    def rtt(self) -> dict[str, float]:
        args = self.args

        # zenoh-c's clock doors are what the shim stands in front of, so the families built against its
        # header are read in nanoseconds and the others as they print.
        clocked = self.family == "c"
        if clocked and not args.rtt_clock_shim:
            raise Lost("a C family's round trip is read in nanoseconds by rtt_clock.c (--rtt-clock-shim), "
                       "and none was given")

        def body():
            where = endpoint()
            pong = self.start("z_pong", common(self.family, "listen", where), "server", "rtt")
            try:
                self.await_server(pong, "z_pong", where)
                ping = self.start("z_ping", ping_args(self.family, args.pings, args.warmup_s, where), "client", "rtt",
                                  clock=clocked)
                done = ping.reap(args.warmup_s + 120.0)
                ping.stop()
            finally:
                pong.stop()
            if not done:
                raise Lost("z_ping did not finish in time")
            reader = BARE_NUMBER.match if self.family == "pico" else RTT_TAGGED.search
            rtts = [float(m.group(1)) for m in map(reader, ping.text().splitlines()) if m]
            if len(rtts) != args.pings:
                raise Lost(f"z_ping printed {len(rtts)} round trips of {args.pings}")
            figure = rtt_median(rtts)
            if clocked:
                path = self.dir / "rtt.z_ping.rtt"
                figure = clock_median_us(path.read_bytes() if path.exists() else b"", args.pings)
                if not agrees_with_printed(figure, rtts):
                    raise Lost(f"the shim's median round trip, {figure:.3f} us, is not in the microsecond of the "
                               "one z_ping printed: it timed other intervals than z_ping's")
            return {"rtt_us": figure, "rss_kib_rtt": ping.rss_kib() + pong.rss_kib()}, [ping, pong]

        return self.timed(body)

    def thr(self, size: int) -> dict[str, float]:
        args = self.args

        def body():
            where = endpoint()
            sub = self.start("z_sub_thr", sub_thr_args(self.family, where), "server", f"thr{size}")
            pub = None
            try:
                self.await_server(sub, "z_sub_thr", where)
                pub = self.start("z_pub_thr", pub_thr_args(self.family, size, where), "client", f"thr{size}")
                time.sleep(args.warmup_s)
                lines0 = len(sub.text().splitlines())
                pub0 = len(pub.text().splitlines())
                cpu0 = (pub.cpu_seconds(), sub.cpu_seconds())
                t0 = time.monotonic()
                time.sleep(args.window_s)
                cpu1 = (pub.cpu_seconds(), sub.cpu_seconds())
                t1 = time.monotonic()
                lines = sub.text().splitlines()
                pub_lines = pub.text().splitlines()
            finally:
                if pub is not None:
                    pub.stop()
                sub.stop()
            if None in cpu0 or None in cpu1:
                raise Lost("a side of the throughput pair ended inside the window")
            reports = rates(lines[lines0:])
            if len(reports) < MIN_REPORTS:
                raise Lost(shortfall(rates(lines[:lines0]), reports, rates(pub_lines[pub0:])))
            rate = statistics.median(reports)
            cpu = (cpu1[0] - cpu0[0]) + (cpu1[1] - cpu0[1])
            return {f"throughput_{size}B": rate,
                    f"cpu_ns_per_msg_{size}B": cpu / (t1 - t0) / rate * 1e9,
                    f"rss_kib_thr_{size}B": pub.rss_kib() + sub.rss_kib()}, [pub, sub]

        return self.timed(body)

    def nodrop(self, size: int) -> dict[str, float]:
        """The throughput cell: the arm's no-drop rate (nodrop.py's search, RFC 2544: the highest rate
        offered at which every message is delivered, its publisher and subscriber both of this arm), and
        the CPU per message of the two processes in a trial at that rate with the publisher sleeping
        between its slots, so the CPU read is the library's and not the pacer's spin. A trial at the
        rate that does not pass on an idle host in MAX_RUNS leaves the CPU cell out and says why."""
        args = self.args
        if self.family not in NODROP_FAMILIES:
            raise Lost(f"the {self.family} family has no paced pair ({', '.join(NODROP_PROGRAMS)} are C)")
        rate, trials, note = search(args.bin_dir, self.arm, self.arm, size, args.nodrop_trial_s,
                                    args.client_cpus, args.server_cpus, "")
        if rate is None:
            raise Lost(f"no no-drop rate in {trials} trials: {note}")
        figures = {f"throughput_nodrop_{size}B": rate}
        reasons = []
        for _ in range(MAX_RUNS):
            at = trial(args.bin_dir, self.arm, self.arm, size, rate, args.nodrop_trial_s,
                       args.client_cpus, args.server_cpus, "", sleep_wait=True)
            if "foreign" not in at:
                reasons.append(at["why"])
            elif at["foreign"] > FOREIGN_LIMIT:
                reasons.append(f"the pinned CPUs were {at['foreign'] * 100:.0f}% used by something else")
            elif not at["passed"]:
                reasons.append(at["why"])
            else:
                figures[f"cpu_ns_per_msg_nodrop_{size}B"] = at["cpu_s"] / at["put"] * 1e9
                return figures
            time.sleep(1)
        self.partly_lost[f"cpu_nodrop_{size}B"] = (f"no passing trial at the no-drop rate {rate:.0f} in "
                                                   f"{MAX_RUNS}: " + "; ".join(reasons))
        return figures

    def fanin(self, publishers: int, work_us: int, size: int) -> dict[str, float]:
        args = self.args
        if self.family not in FANIN_FAMILIES:
            raise Lost(f"the {self.family} family has no fan-in subscriber (work_sub is C)")
        tag = fanin_name(publishers, work_us, size)

        def body():
            where = endpoint()
            sub = self.start("work_sub", work_sub_args(self.family, work_us, where), "server", tag)
            pubs: list[Process] = []
            try:
                self.await_server(sub, "work_sub", where)
                for i in range(publishers):
                    pubs.append(self.start("z_pub_thr", pub_thr_args(self.family, size, where), "client",
                                           f"{tag}.p{i}"))
                time.sleep(args.warmup_s)
                lines0 = len(sub.text().splitlines())
                cpu0 = [sub.cpu_seconds(), *(p.cpu_seconds() for p in pubs)]
                t0 = time.monotonic()
                time.sleep(args.window_s)
                cpu1 = [sub.cpu_seconds(), *(p.cpu_seconds() for p in pubs)]
                t1 = time.monotonic()
                lines = sub.text().splitlines()
            finally:
                for pub in pubs:
                    pub.stop()
                sub.stop()
            if None in cpu0 or None in cpu1:
                raise Lost("a program of the fan-in ended inside the window")
            reports = work_reports(lines[lines0:])
            if len(reports) < MIN_REPORTS:
                raise Lost(f"work_sub reported {len(reports)} counts in the window, fewer than {MIN_REPORTS}")
            rate = report_rate(reports)
            if rate <= 0:
                raise Lost("work_sub received nothing in the window")
            return {f"throughput_{tag}": rate,
                    f"cpu_ns_per_msg_sub_{tag}": (cpu1[0] - cpu0[0]) / (t1 - t0) / rate * 1e9}, [sub, *pubs]

        return self.timed(body)

    # -- the functional workloads -------------------------------------------------------------------

    def functional(self, body) -> dict[str, float]:
        reasons = []
        for _ in range(FUNCTIONAL_RUNS):
            try:
                return body()
            except Lost as why:
                reasons.append(str(why))
                time.sleep(1)
        raise Lost("; ".join(reasons))

    def pair(self, server: str, client: str, tag: str, proof: re.Pattern, proof_of: str,
             heap: bool) -> tuple[Process, Process]:
        where = endpoint()
        srv = self.start(server, common(self.family, "listen", where), "server", tag, heap)
        cli = None
        try:
            self.await_server(srv, server, where)
            cli = self.start(client, common(self.family, "connect", where), "client", tag, heap)
            done = cli.reap(30.0)
            watched = srv if proof_of == "server" else cli
            deadline = time.monotonic() + 5.0
            while not proof.search(watched.text()) and time.monotonic() < deadline:
                time.sleep(0.05)
            delivered = bool(proof.search(watched.text()))
        finally:
            if cli is not None:
                cli.stop()
            srv.stop()
        if not done:
            raise Lost(f"{client} did not finish in time")
        if not delivered:
            raise Lost(f"{proof_of} side printed no {'sample' if proof is DELIVERED else 'reply'}")
        return srv, cli

    def pubsub(self, heap: bool) -> dict[str, float]:
        def body():
            sub, put = self.pair("z_sub", "z_put", "pubsub" + (".heap" if heap else ""), DELIVERED, "server", heap)
            if heap:
                return {"heap_peak_pubsub": self.heap_peak("pubsub.heap", "z_sub")
                        + self.heap_peak("pubsub.heap", "z_put")}
            return {"rss_kib_pubsub": sub.rss_kib() + put.rss_kib()}

        return self.functional(body)

    def query(self, heap: bool) -> dict[str, float]:
        def body():
            qbl, get = self.pair("z_queryable", "z_get", "query" + (".heap" if heap else ""), REPLIED, "client", heap)
            if heap:
                return {"heap_peak_query": self.heap_peak("query.heap", "z_queryable")
                        + self.heap_peak("query.heap", "z_get")}
            return {"rss_kib_query": qbl.rss_kib() + get.rss_kib()}

        return self.functional(body)

    def thr_heap(self, size: int) -> dict[str, float]:
        args = self.args

        def body():
            where = endpoint()
            tag = f"thr{size}.heap"
            sub = self.start("z_sub_thr", sub_thr_args(self.family, where), "server", tag, heap=True)
            pub = None
            try:
                self.await_server(sub, "z_sub_thr", where)
                pub = self.start("z_pub_thr", pub_thr_args(self.family, size, where), "client", tag, heap=True)
                time.sleep(args.warmup_s + args.window_s)
                alive = pub.cpu_seconds() is not None and sub.cpu_seconds() is not None
            finally:
                if pub is not None:
                    pub.stop()
                sub.stop()
            if not alive:
                raise Lost("a side of the throughput pair ended before it was stopped")
            if not any(BARE_NUMBER.match(line) for line in sub.text().splitlines()):
                raise Lost("the subscriber reported no rate")
            return {f"heap_peak_thr_{size}B": self.heap_peak(tag, "z_sub_thr") + self.heap_peak(tag, "z_pub_thr")}

        return self.functional(body)

    def step(self, name: str) -> dict[str, float]:
        """Runs the step step_plan named."""
        if name == "rtt":
            return self.rtt()
        if name in ("pubsub", "heap_pubsub"):
            return self.pubsub(name == "heap_pubsub")
        if name in ("query", "heap_query"):
            return self.query(name == "heap_query")
        fan = FANIN_NAME.match(name)
        if fan is not None:
            return self.fanin(*(int(g) for g in fan.groups()))
        kind, _, size = name.rpartition("_")
        by_size = {"nodrop": self.nodrop, "heap_thr": self.thr_heap, "thr": self.thr}
        return by_size[kind](int(size.removesuffix("B")))

    def run(self) -> dict:
        values: dict[str, float] = {}
        lost: dict[str, str] = {}
        # The free-running pair of upstream's throughput examples is kept as a diagnostic beside the cells
        # and never graded: it says how a pair behaves when the publisher floods it, which the reference of
        # a family may not survive (docs/upstream-parity.md section 5b), and a figure it gives is not a rate
        # at which nothing was lost.
        diagnostic: dict[str, float] = {}
        diagnostic_lost: dict[str, str] = {}
        for name, graded in self.args.plan:
            try:
                (values if graded else diagnostic).update(self.step(name))
            except Lost as why:
                (lost if graded else diagnostic_lost)[name] = str(why)
        lost.update(self.partly_lost)
        return {"values": values, "lost": lost, "diagnostic": diagnostic, "diagnostic_lost": diagnostic_lost}


def keep_sizes(run: pathlib.Path, key: str, binary: str) -> None:
    """The file the size cells read, copied into the run with a stripped copy beside it: the run keeps
    what was measured, whatever is rebuilt after it."""
    where = run / "sizes" / key
    where.mkdir(parents=True, exist_ok=True)
    shutil.copy2(os.path.realpath(binary), where / "binary")
    subprocess.run(["strip", "--strip-unneeded", "-o", str(where / "binary.stripped"), str(where / "binary")],
                   check=True)


# -- the selftest -------------------------------------------------------------------------------------------

#: What the selftest's runner holds while it starts a program, and what that program holds of its own.
BALLAST_MIB = 200
CHILD_MIB = 32


def gone(pid: int | None, seconds: float) -> bool:
    """Whether process `pid` no longer runs within `seconds`: it has no /proc entry, or is a zombie that
    whoever adopted it has not reaped yet."""
    deadline = time.monotonic() + seconds
    while pid is not None:
        try:
            text = pathlib.Path(f"/proc/{pid}/stat").read_text(encoding="ascii", errors="replace")
        except OSError:
            return True
        if text[text.rindex(")") + 2:].startswith("Z"):
            return True
        if time.monotonic() >= deadline:
            return False
        time.sleep(0.02)
    return True


def rss_or_none(proc: Process) -> int | None:
    try:
        return proc.rss_kib()
    except Lost:
        return None


def within(rss: int | None, low: int, high: int) -> bool:
    return rss is not None and low <= rss < high


def cmd_selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  parity selftest FAIL: {name}", file=sys.stderr)

    with tempfile.TemporaryDirectory(prefix="parity-selftest-") as tmp:
        where = pathlib.Path(tmp)
        launcher = str(where / "fork_rss")
        source = pathlib.Path(__file__).resolve().parent / "fork_rss.c"
        if shutil.which("cc") is None:
            print("  parity selftest FAIL: no cc on PATH to build fork_rss.c", file=sys.stderr)
            return 1
        built = subprocess.run(["cc", "-O2", "-Wall", "-Wextra", "-Werror", "-o", launcher, str(source)],
                               capture_output=True, text=True)
        if built.returncode != 0:
            print(f"  parity selftest FAIL: fork_rss.c did not build:\n{built.stdout}{built.stderr}", file=sys.stderr)
            return 1
        ballast = bytes([1]) * (BALLAST_MIB << 20)
        held = len(ballast) >> 10
        cpu = str(min(os.sched_getaffinity(0)))
        holds = [sys.executable, "-I", "-c", f"held = bytes([1]) * ({CHILD_MIB} << 20)\n"
                 "import os, sys, time\n"
                 "print('mark=' + os.environ.get('PARITY_SELFTEST_MARK', ''), flush=True)\n"
                 "if sys.argv[1:] == ['wait']:\n"
                 "    time.sleep(60)\n"]

        ended = Process(holds, cpu, where / "ended.out", {}, launcher)
        reaped = ended.reap(30.0)
        ended.stop()
        expect("a program started under the launcher is waited for through it, and its status is the program's",
               reaped and ended.status is not None and os.waitstatus_to_exitcode(ended.status) == 0)
        expect("the launcher reports the program's pid, not its own",
               ended.program_pid is not None and ended.program_pid != ended.pid)
        expect("the peak RSS read of a program that ended is its own, not its runner's",
               within(rss_or_none(ended), CHILD_MIB << 10, held))

        stopped = Process([*holds, "wait"], cpu, where / "stopped.out", {"PARITY_SELFTEST_MARK": "set"}, launcher)
        deadline = time.monotonic() + 30.0
        while "mark=" not in stopped.text() and time.monotonic() < deadline:
            time.sleep(0.05)
        try:
            launcher_env = pathlib.Path(f"/proc/{stopped.pid}/environ").read_bytes()
        except OSError:
            launcher_env = b"unread"
        running = stopped.cpu_seconds() is not None
        stopped.stop()
        expect("an environment given for the program is the program's and not the launcher's",
               "mark=set" in stopped.text() and b"unread" != launcher_env
               and b"PARITY_SELFTEST_MARK=" not in launcher_env)
        expect("the CPU read of a running program is the program's", running)
        expect("a stop sent to the launcher ends the program, and the launcher ends as a shell reports it",
               stopped.status is not None and os.waitstatus_to_exitcode(stopped.status) == 128 + signal.SIGTERM
               and gone(stopped.program_pid, 5.0))
        expect("the peak RSS read of a program stopped by a signal is its own, not its runner's",
               within(rss_or_none(stopped), CHILD_MIB << 10, held))

        killed = Process([*holds, "wait"], cpu, where / "killed.out", {}, launcher)
        os.kill(killed.pid, signal.SIGKILL)
        killed.reap(5.0)
        killed.stop()
        expect("a launcher killed hard leaves no program behind, and no peak RSS to read",
               gone(killed.program_pid, 5.0) and rss_or_none(killed) is None)

        bare = Process(holds, cpu, where / "bare.out", {})
        bare.reap(30.0)
        bare.stop()
        expect("control: the maxrss of a child this runner reaps itself carries the runner's resident set",
               bare.rusage is not None and int(bare.rusage.ru_maxrss) >= held)
        expect("a program started without the launcher is refused a peak RSS", rss_or_none(bare) is None)

        # The clock shim, over a stand-in for the library's two clock doors and a program that calls them as
        # z_ping does: a warm-up that asks one start many times, then round trips of one start each.
        stub = where / "stub"
        stub.mkdir()
        (stub / "zenoh.h").write_text(
            "#include <stdint.h>\n"
            "typedef struct z_clock_t { uint64_t t; const void *t_base; } z_clock_t;\n"
            "uint64_t z_clock_elapsed_us(const struct z_clock_t *time);\n"
            "struct z_clock_t z_clock_now(void);\n", encoding="ascii")
        (stub / "clock.c").write_text(
            "#include <time.h>\n#include \"zenoh.h\"\n"
            "static uint64_t ns(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t);\n"
            "  return (uint64_t)t.tv_sec * 1000000000u + (uint64_t)t.tv_nsec; }\n"
            "z_clock_t z_clock_now(void) { z_clock_t c = {ns(), 0}; return c; }\n"
            "uint64_t z_clock_elapsed_us(const z_clock_t *c) { return (ns() - c->t) / 1000u; }\n", encoding="ascii")
        (stub / "ping.c").write_text(
            "#include <stdio.h>\n#include <string.h>\n#include <time.h>\n#include \"zenoh.h\"\n"
            "int main(int argc, char **argv) {\n"
            "  struct timespec pause = {0, 2000000};\n"
            "  z_clock_t warm = z_clock_now();\n"
            "  for (int i = 0; i < 5; i++) z_clock_elapsed_us(&warm);\n"
            "  for (int i = 0; i < 3; i++) {\n"
            "    z_clock_t start = z_clock_now();\n"
            "    nanosleep(&pause, NULL);\n"
            "    printf(\"8 bytes: seq=%d rtt=%luus, lat=%luus\\n\", i, (unsigned long)z_clock_elapsed_us(&start), 0ul);\n"
            "  }\n"
            "  if (argc > 1 && strcmp(argv[1], \"forged\") == 0) {\n"
            "    z_clock_t forged = {1, 0};\n"
            "    z_clock_elapsed_us(&forged);\n"
            "  }\n"
            "  return 0;\n}\n", encoding="ascii")
        shim_source = pathlib.Path(__file__).resolve().parent / "rtt_clock.c"
        builds = [
            ["cc", "-O2", "-Wall", "-Wextra", "-Werror", "-shared", "-fPIC", f"-I{stub}", "-o",
             str(where / "rtt_clock.so"), str(shim_source)],
            ["cc", "-O2", "-shared", "-fPIC", f"-I{stub}", "-o", str(stub / "libzclock.so"), str(stub / "clock.c")],
            ["cc", "-O2", f"-I{stub}", "-o", str(stub / "ping"), str(stub / "ping.c"), f"-L{stub}", "-lzclock",
             f"-Wl,-rpath,{stub}"],
        ]
        failed = next((b for b in (subprocess.run(c, capture_output=True, text=True) for c in builds)
                       if b.returncode != 0), None)
        if failed is not None:
            print(f"  {failed.args}:\n{failed.stdout}{failed.stderr}", file=sys.stderr)
        expect("rtt_clock.c builds against the clock doors' header with every warning an error", failed is None)

        def clocked(*argv: str, preload: bool = True) -> tuple[str, bytes]:
            out = where / "clocked.rtt"
            out.unlink(missing_ok=True)
            env = dict(os.environ, RTT_CLOCK_FILE=str(out))
            if preload:
                env["LD_PRELOAD"] = str(where / "rtt_clock.so")
            ran = subprocess.run([str(stub / "ping"), *argv], capture_output=True, text=True, env=env, timeout=30)
            return ran.stdout, out.read_bytes() if out.exists() else b""

        def lost_of(data: bytes, pings: int) -> str:
            try:
                clock_median_us(data, pings)
            except Lost as why:
                return str(why)
            return ""

        if failed is None:
            printed, data = clocked()
            trips = [float(m.group(1)) for m in map(RTT_TAGGED.search, printed.splitlines()) if m]
            timed = None if lost_of(data, 3) else clock_median_us(data, 3)
            expect("the shim writes a word for each time asked, the warm-up's and the round trips'",
                   len(data) == 8 * (5 + 3))
            expect("the shim's round trips are the program's, in nanoseconds, within the microsecond it printed",
                   len(trips) == 3 and timed is not None and timed >= 2000.0
                   and agrees_with_printed(timed, trips))
            expect("the shim hands the program the library's answer: what it printed is whole microseconds",
                   all(t.is_integer() for t in trips))
            _, forged = clocked("forged")
            expect("a start the shim did not see made is a word of -1, and refuses the reading",
                   len(forged) == 8 * (5 + 3 + 1) and struct.unpack("=q", forged[-8:])[0] == -1
                   and "did not see made" in lost_of(forged, 4)
                   and not lost_of(forged[:-8], 3))
            _, bare = clocked(preload=False)
            expect("control: the program run without the shim leaves no words, and no reading",
                   bare == b"" and "fewer than the 3 round trips" in lost_of(bare, 3))
    words = struct.pack("=7q", 99999, 99999, 1500, 2600, 2400, 2500, 2700)
    expect("the round trips are the last words, the warm-up's before them left out",
           clock_median_us(words, 5) == 2.5)
    expect("the median of an even count is the nearest rank's, the lower middle, as perf_probe.c takes its p50",
           clock_median_us(words, 4) == 2.5 and clock_median_us(struct.pack("=4q", 1000, 2000, 3000, 4000), 4) == 2.0)
    expect("a file cut inside a word is refused", "not whole words" in lost_of(words[:-3], 5))
    expect("no round trip asked is refused, not read as a median", "no round trip" in lost_of(words, 0))
    expect("a timed median in the printed one's microsecond, or one beside it, agrees with it, and one past is not",
           agrees_with_printed(26.4, [25.0, 26.0, 27.0]) and agrees_with_printed(25.0, [26.0])
           and agrees_with_printed(27.99, [26.0]) and not agrees_with_printed(28.0, [26.0])
           and not agrees_with_printed(24.99, [26.0]) and not agrees_with_printed(0.0, []))

    full = step_plan([8, 1024], True, [], None)
    expect("a family with a paced pair needs it beside upstream's programs, and the Rust family does not",
           set(programs_needed("pico", full)) == set(PROGRAMS + NODROP_PROGRAMS)
           and set(programs_needed("c", full)) == set(PROGRAMS + NODROP_PROGRAMS)
           and set(programs_needed("rust", full)) == set(PROGRAMS))
    expect("a boot without --steps runs every step, the free-running pairs last and ungraded",
           [n for n, _ in full] == ["rtt", "nodrop_8B", "nodrop_1024B", "pubsub", "query", "heap_pubsub",
                                    "heap_query", "heap_thr_1024B", "thr_8B", "thr_1024B"]
           and [n for n, g in full if not g] == ["thr_8B", "thr_1024B"])
    fans = [parse_fan_in("1:0"), parse_fan_in("4:0"), parse_fan_in("4:1"), parse_fan_in("2:5:64")]
    engines = step_plan([8], False, fans, ["rtt", "fanin"])
    expect("--fan-in N:W names a fan-in of 8 bytes, and N:W:S one of S",
           fans == [(1, 0, 8), (4, 0, 8), (4, 1, 8), (2, 5, 64)])
    expect("--steps keeps the steps it names and every step of a kind it names, and nothing else",
           engines == [("rtt", True), ("fanin_1p_0us_8B", True), ("fanin_4p_0us_8B", True),
                       ("fanin_4p_1us_8B", True), ("fanin_2p_5us_64B", True)])
    expect("a run of the round trip and the fan-in needs their programs and no other",
           programs_needed("c", engines) == ["z_ping", "z_pong", "z_pub_thr", "work_sub"])
    expect("a family without the C subscriber needs no program for a fan-in it loses",
           programs_needed("rust", engines) == ["z_ping", "z_pong"])
    expect("--steps thr is the diagnostic pair, not the heap step of the same pair",
           step_plan([8], True, [], ["thr"]) == [("thr_8B", False)])
    expect("two arms alternate by round, P first, as the kit lane's compare does",
           [boot_order(["P", "W"], r) for r in range(1, 5)] == [["P", "W"], ["W", "P"], ["P", "W"], ["W", "P"]])
    turns = [boot_order(["P", "W", "C"], r) for r in range(1, 5)]
    expect("three arms each hold each place once in three rounds, and the fourth round is the first again",
           turns[:3] == [["P", "W", "C"], ["W", "C", "P"], ["C", "P", "W"]] and turns[3] == turns[0]
           and all(sorted(t[i] for t in turns[:3]) == ["C", "P", "W"] for i in range(3)))
    expect("--arm C=KEY names arm C keyed KEY",
           parse_arm("C=wz-host-c-peer", set(BASE_ARMS)) == ("C", "wz-host-c-peer"))
    unnamed = []
    for text in ("C", "C=", "c=x", "CD=x", "1=x", "P=x", "W=x"):
        try:
            parse_arm(text, set(BASE_ARMS))
        except ValueError:
            unnamed.append(text)
    expect("an arm with no key, a name not one capital letter, or the name of an arm the run has is refused",
           unnamed == ["C", "C=", "c=x", "CD=x", "1=x", "P=x", "W=x"])
    refused = []
    for text in ("4", "0:1", "4:x", "4:1:0", "1:2:3:4"):
        try:
            parse_fan_in(text)
        except ValueError:
            refused.append(text)
    expect("a fan-in of no publisher, no payload, or not N:W[:S] is refused",
           refused == ["4", "0:1", "4:x", "4:1:0", "1:2:3:4"])
    printed = ["Press CTRL-C to quit...", "work_sub received=100 at_ns=1000000000",
               "work_sub received=1100 at_ns=1500000000", "work_sub received=3100 at_ns=2000000000"]
    expect("work_sub's rate is the count between its first and last report over the time between them",
           work_reports(printed) == [(100, 1000000000), (1100, 1500000000), (3100, 2000000000)]
           and report_rate(work_reports(printed)) == 3000.0)
    expect("two reports read at one instant give no rate", report_rate([(5, 7), (9, 7)]) == 0.0)
    expect("work_sub listens on the key its family's z_pub_thr publishes on, and zenoh-c's scouts no other run",
           work_sub_args("c", 1, "tcp/x") == ["-m", "peer", "-l", "tcp/x", "-k", "test/thr", "-w", "1", "-n"]
           and work_sub_args("pico", 0, "tcp/x") == ["-m", "peer", "-l", "tcp/x", "-k", "thr", "-w", "0"])
    expect("every step the plan names is one a boot runs",
           all(FANIN_NAME.match(n) or n.rpartition("_")[0] in ("nodrop", "heap_thr", "thr")
               or n in ("rtt", "pubsub", "heap_pubsub", "query", "heap_query") for n, _ in full + engines))
    expect("a throughput program's rates are its positive bare numbers, with or without msg/s",
           rates(["3965575.130", "0.000", "Received 5 msg/s", "12 msg/s", "Stats being dropped"]) == [3965575.13, 12.0])
    expect("two runs of whole microseconds that share a median are told apart inside it",
           round(rtt_median([26.0, 26.0, 26.0, 27.0]), 3) == 26.167
           and round(rtt_median([26.0, 27.0, 27.0, 27.0]), 3) == 26.833
           and statistics.median([25.0, 26.0, 26.0, 26.0]) == statistics.median([26.0, 26.0, 26.0, 27.0])
           and rtt_median([25.0, 26.0, 26.0, 26.0]) < rtt_median([26.0, 26.0, 26.0, 27.0]))
    expect("round trips printed in fractions are read as they are", rtt_median([26.25, 26.5, 27.75]) == 26.5)
    flood = [1.5e7] * 100
    expect("a subscriber that reported and went silent while its publisher reported is a link that stopped",
           "stopped receiving while the publisher went on putting" in shortfall([3.9e6] * 4, [], flood))
    expect("a subscriber that never reported while its publisher did received nothing",
           "nothing the publisher put was received" in shortfall([], [], flood))
    expect("without the publisher's rates the shortfall is the subscriber's count alone",
           shortfall([3.9e6] * 4, [1.0], []) == f"the subscriber reported 1 rates in the window, fewer than {MIN_REPORTS}")
    print(f"  parity selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main() -> int:
    if sys.argv[1:] == ["--selftest"]:
        return cmd_selftest()
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--family", required=True, choices=FAMILIES)
    parser.add_argument("--bin-dir", required=True)
    parser.add_argument("--run", required=True)
    parser.add_argument("--boots", type=int, required=True, help="boots of each image")
    parser.add_argument("--image", required=True, help="the key of arm W (wz) in the run")
    parser.add_argument("--reference", required=True, help="the key of arm P (the original) in the run")
    parser.add_argument("--sizes", default="8,1024")
    parser.add_argument("--client-cpus", default="", help="the client side's CPUs; unset, derived (cpu_layout.py)")
    parser.add_argument("--server-cpus", default="", help="the server side's CPUs; unset, derived (cpu_layout.py)")
    parser.add_argument("--pings", type=int, default=20000)
    parser.add_argument("--warmup-s", type=float, default=3.0)
    parser.add_argument("--window-s", type=float, default=10.0)
    parser.add_argument("--nodrop-trial-s", type=int, default=3, help="seconds of a trial of the no-drop search")
    parser.add_argument("--heap-shim", default="")
    parser.add_argument("--rtt-clock-shim", default="",
                        help="rtt_clock.c built against the zenoh-c headers, which times a C family's round trips")
    parser.add_argument("--rss-wrapper", required=True, help="the launcher built from fork_rss.c")
    parser.add_argument("--arm", action="append", default=[],
                        help="ARM=KEY, one more wz image beside W, its programs <program>_<ARM>")
    parser.add_argument("--size-binary", action="append", default=[], help="ARM=PATH, the file of an arm's size cells")
    parser.add_argument("--steps", default="", help="the steps a boot runs, comma separated; all when empty")
    parser.add_argument("--fan-in", action="append", default=[], help="N:W[:S], a fan-in step (the C families)")
    args = parser.parse_args()
    try:
        fan_ins = [parse_fan_in(text) for text in args.fan_in]
    except ValueError as why:
        print(f"parity: {why}", flush=True)
        return 64
    keys = dict(zip(BASE_ARMS, (args.reference, args.image)))
    try:
        for text in args.arm:
            arm, key = parse_arm(text, set(keys))
            keys[arm] = key
    except ValueError as why:
        print(f"parity: {why}", flush=True)
        return 64
    if len(set(keys.values())) != len(keys):
        print(f"parity: two arms share a key ({', '.join(f'{a}={k}' for a, k in keys.items())}), and a key is "
              "the image its boots are read as", flush=True)
        return 64
    steps = [s for s in args.steps.split(",") if s] or None
    args.plan = step_plan([int(s) for s in args.sizes.split(",")], bool(args.heap_shim), fan_ins, steps)
    if not args.plan:
        print(f"parity: --steps {args.steps} names no step of this run", flush=True)
        return 64

    missing = [f"{p}_{arm}" for p in programs_needed(args.family, args.plan) for arm in keys
               if not os.access(pathlib.Path(args.bin_dir) / f"{p}_{arm}", os.X_OK)]
    if missing:
        print(f"parity: NOT-MEASURED, {args.bin_dir} lacks {', '.join(missing)}", flush=True)
        return 2
    if args.heap_shim and not os.path.isfile(args.heap_shim):
        print(f"parity: NOT-MEASURED, no heap shim at {args.heap_shim}", flush=True)
        return 2
    if args.rtt_clock_shim and not os.path.isfile(args.rtt_clock_shim):
        print(f"parity: NOT-MEASURED, no clock shim at {args.rtt_clock_shim}", flush=True)
        return 2
    if not os.access(args.rss_wrapper, os.X_OK):
        print(f"parity: NOT-MEASURED, no launcher that reads a peak resident set at {args.rss_wrapper}", flush=True)
        return 2
    try:
        layout = cpu_layout.resolve("pair", {"client": args.client_cpus, "server": args.server_cpus},
                                    {"client": "--client-cpus", "server": "--server-cpus"})
    except cpu_layout.Refused as why:
        print(f"parity: NOT-MEASURED, no layout on this host: {why}", flush=True)
        return 2
    args.client_cpus, args.server_cpus = layout.spec("client"), layout.spec("server")
    run = pathlib.Path(args.run)
    run.mkdir(parents=True, exist_ok=False)
    for spec in args.size_binary:
        arm, _, path = spec.partition("=")
        if arm not in keys or not path:
            print(f"parity: --size-binary takes ARM=PATH of an arm of the run ({', '.join(keys)}), not {spec}",
                  flush=True)
            return 64
        keep_sizes(run, keys[arm], path)

    images = ", ".join(f"{key} ({arm})" for arm, key in keys.items())
    print(f"parity: family {args.family}, {args.boots} boots of each of {images}, taking turns; "
          f"client side on {args.client_cpus}, server side on {args.server_cpus}; "
          f"sizes {args.sizes}; {args.pings} round trips; no-drop trials of {args.nodrop_trial_s} s; "
          f"free-running throughput (diagnostic) window {args.window_s:g} s after {args.warmup_s:g} s; "
          f"heap shim {'on' if args.heap_shim else 'off'}; steps {', '.join(n for n, _ in args.plan)}", flush=True)
    print(f"parity: layout {layout.said()}", flush=True)
    layout.pin_harness()
    with (run / "manifest.tsv").open("w", encoding="utf-8") as manifest:
        for rnd in range(1, args.boots + 1):
            for arm in boot_order(list(keys), rnd):
                key = keys[arm]
                sub = f"{key}-r{rnd}"
                (run / sub).mkdir()
                result = Boot(args, arm, run / sub).run()
                result.update({"image": key, "arm": arm, "round": rnd, "family": args.family,
                               "layout": layout.record()})
                (run / sub / "host.json").write_text(json.dumps(result, indent=1, sort_keys=True) + "\n",
                                                     encoding="utf-8")
                manifest.write(f"{rnd}\t{key}\t{sub}\n")
                manifest.flush()
                shown = ", ".join(f"{k} {v:.4g}" for k, v in sorted(result["values"].items()))
                print(f"  parity {key} r{rnd}: {shown}", flush=True)
                for name, why in sorted(result["lost"].items()):
                    print(f"  parity {key} r{rnd}: LOST {name}: {why}", flush=True)
                shown = ", ".join(f"{k} {v:.4g}" for k, v in sorted(result["diagnostic"].items()))
                print(f"  parity {key} r{rnd}: diagnostic, not graded: {shown or 'none'}", flush=True)
                for name, why in sorted(result["diagnostic_lost"].items()):
                    print(f"  parity {key} r{rnd}: diagnostic {name} gave nothing: {why}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
