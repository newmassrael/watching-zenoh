#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The MCU speed matrix of the pico C ABI (docs/mcu-speed-matrix.md): instructions per put and per received
sample, the round trip, the throughput and the stack and heap of one program of the pico API on an emulated
MCU, built against zenoh-pico (arm P) and linked to wz's pico C ABI (arm W) on the same board, kernel and
network stack, and the gate that holds a run's cells to the committed rows of
deploy/pico_perf_ceiling_mcu.json.

`scripts/mcu-speed.sh` builds the images and the host peer and runs this; the subcommands are its steps.

    mcu_speed.py run --images DIR --peer FILE --pacer FILE --zenohd FILE --run DIR [--board mps2/an385]
                     [--qemu-machine MACHINE] [--qemu qemu-system-arm] [--reps 3] [--sizes 8,64,1024]
                     [--threads st,mt] [--workloads put,sub,rtt,frag-rel,frag-be,hold] [--puts 2000] [--window-ms 2000]
                     [--warmup-ms 500] [--offer-rate 1000] [--offer-bytes 128000] [--round-trips 500]
                     [--warmup-round-trips 50] [--timeout-ms 200] [--router-log FILTER] [--zephyr-tree TEXT]
                     [--zephyr-modules FILE] [--trace exec|alloc]
        the matrix; DIR (--images) holds <arm>-<threads>.elf for each arm and threading arm asked, and for the
        hold cell W-<threads>-preset.elf (image_name), --peer the host probe
        (scripts/host-bench/perf_probe.c built against zenoh-pico on the host), --pacer the host
        publisher that offers a stated rate (scripts/host-bench/paced_pub.c, built the same way), --zenohd the
        router both images dial. --qemu-machine, when given, must be the board's own machine. --router-log
        hands the router a log filter (its RUST_LOG), by default ROUTER_LOG_DEFAULT, which says when it
        ended a session whose lease ran out; a wider one reads what it was sent and what it answered.
        --zephyr-tree is what the images were built from against the pinned Zephyr tree and its patch
        queue (scripts/lib/zephyr_patch_queue.py --describe), kept in the record as `zephyr`; --zephyr-modules
        names the file of the workspace modules the images were built with, one path a line, kept as
        `zephyr_modules` with the digest that compares two runs' sets. Each image read is refused unless its
        <name>.source beside it, written when it was built, is the source the checkout builds now
        (image_source over IMAGE_SOURCES): an image of another commit is not run as this one's. The source
        is kept in the record as `image_source`.
        --offer-rate is OFFER_RATE (1000) unless stated, and TRACED_OFFER_RATE (20) in a traced run.
        --trace has QEMU log each cell into <stem>.qemu-trace for scripts/host-bench/mcu_profile.py:
        exec every block it ran (where the window's instructions go, function by function), alloc the
        registers at each entry of the kernel heap's doors (where the heap goes). Logging changes how
        fast the guest runs against the host's real time, so a traced run is read, never gated, and a
        traced cell whose guest's network refused a frame is invalid (traced_cell_error).
    mcu_speed.py --gate RESULT [--table TABLE] [--images DIR]
        the gate over a run's mcu-speed.json: every cell of W over P held to its row of TABLE (by default the
        committed deploy/pico_perf_ceiling_mcu.json). The images' static RAM is the run's record of it, or
        read from DIR's images for a run that recorded none (a DIR whose images differ from what the
        run recorded is refused). Exit 0 every row held, 1 a row failed, 2 an input refused, 3
        nothing failed but a row was not measured
    mcu_speed.py --check-table TABLE
        the committed table's shape, and that its rows are the population of the default matrix of its
        platform
    mcu_speed.py --image-source
        the source the checkout builds the images from now (image_source), which scripts/mcu-speed.sh
        writes beside each image it builds as <name>.source; exit 2 when git cannot name it
    mcu_speed.py --selftest
        the readers, the figures, the readings and the gate on synthetic consoles and runs

THE TARGET. One QEMU machine Zephyr runs on with its own Ethernet driver (BOARDS), the board the Zephyr
lanes already boot with a network (Layer Qza). QEMU runs with -icount: each guest instruction advances the
guest's clock by 2^shift ns, so the cycles the kernel counts while a thread runs are a count of the
instructions it ran, the same on every run of the same work whatever the host is doing. The guest sleeps in
real time (sleep=on), because the host peer answers in real time: with sleep=off an idle guest would jump
to its next deadline while a datagram from the host is still on its way, and its timeouts and leases would
fire where a board's would not. So an instruction count is the emulator's and deterministic, and a time is
the guest's work at one instruction per 2^shift ns plus the real time the host side took, which is the same
host, router and probe for both arms.

A CELL is one arm, threading arm, workload and payload size in one repetition, and one boot: QEMU starts the
image with the cell on its command line (semihosting), the image opens a client session to the router over
QEMU's user network and runs the workload against the host probe, which is a peer of the same router:

  * put  the probe subscribes (perf/thr), the image puts --puts samples as fast as the session takes them
         once its publisher matches; figures: instructions per put (the cycles the core was awake, every
         thread's and interrupt's, over the loop and the network stack's tail), puts a second over the loop, and the share the probe got.
  * sub  the image subscribes, the pacer puts --offer-rate samples a second, held to --offer-bytes of
         the guest's link a second (size plus 64 bytes of headers a sample), once it matches; from the
         image's first sample it waits --warmup-ms, then counts over a --window-ms window: instructions
         per sample, samples a second of the window, and samples a second of busy time (the most the core
         could take if receiving were all it did). The offer is paced because a publisher that puts as fast
         as its session takes them floods QEMU's user network: it drops what the guest cannot take, the
         guest's session starves and the router ends it, and nothing is delivered to either arm. The
         byte budget is the 64-byte rate both arms are carried at: 1,000 samples a second of 1,024
         bytes stopped the emulated card for both, so a large size is offered the same bytes a second
         (117 samples at 1,024 bytes), not the same count.
  * frag-rel, frag-be  the sub workload at FRAG_SIZE bytes, past the batch both libraries advertise, so the
         router sends every sample in fragments and both rejoin it; the pacer publishes reliable in one and
         best effort in the other, so each reliability's chain is rejoined. Their heap is the two libraries'
         under the same reassembly: zenoh-pico's buffer of a reliability taken when its first fragment comes,
         wz's reserved at the open. The --sizes list does not apply to them.
  * hold the frag-rel workload run by a program that first holds every payload block and config the
         preset holds for a program at once (HOLD), held by its RAM alone: the same promise in both arms.
         Arm W runs it on an image of its own (image_name), which reserves the preset's values; every
         other cell's image reserves what this matrix's program holds, as zenoh-pico's heap does.
  * rtt  the probe answers perf/ping on perf/pong; the image times --round-trips after
         --warmup-round-trips, each waited for up to --timeout-ms: the percentiles of the instructions the
         guest ran over a round trip (the cycles the core was awake), the instructions per round trip, and
         the percentiles in microseconds, which carry the host side's real time and are read, not held.

After its workload the image says the sum of every thread's stack high-water mark and the kernel heap's
peak, and a cell's RAM is its heap's peak plus the image's static RAM (THE RAM). A cell whose image or probe did not give its figures is LOST with the reason. A cell in which QEMU
could not hand the guest's card a frame is INVALID: it measured the emulator, so it is no repetition of
either arm, and a row left with too few repetitions is NOT-MEASURED with the reason, never wz's loss.
Every cell also carries its LAYERS (layers_of): the count of each layer its samples crossed, from the
publisher through the router, the host's sockets, the emulated wire (QEMU's dump of the guest's link) and
the card to the guest's stack and the subscriber, so a cell that lost samples says where.
The order of the arms
alternates by repetition, so a drift of the host falls on both.

THE GATE reads each row as perf_matrix.py's does (decision D10 of docs/upstream-parity.md): the cost ratio
of the medians, wz over the reference when lower is better and the reference over wz when higher is
better, with its bootstrap 95% interval over at least three repetitions of each arm, D1's verdict, and
perf_matrix.py's judge, lock, ratchet and debt order. A row key is
<machine>/<threads>/<workload>/<size>/<figure>, and a table states the platform its rows were read on: a
run on another machine or at another -icount shift is refused against it.

THE RAM a library needs is held, not its heap. Where a reservation lies, in the kernel's heap or in the
image's own static storage, is the build's choice: a figure a reservation's move from one to the other
changes would read the move as a gain, and the target structure of a heap-free open makes exactly that
move (docs/size/steps/mcu-heap-over-pico.md 3.3). A cell's ram_bytes is the image's static RAM (static_ram_of:
every section the image lays out in RAM but Zephyr's noinit, which holds the kernel heap's pool, the
threads' stacks and the network's buffers, sized alike in both arms, whose use heap_peak_bytes and
stack_bytes read) plus the cell's heap peak. One image runs every cell, so the RAM it needs is its worst
cell's: the gate holds one row per image, <machine>/<threads>/image/worst/ram_bytes, the largest
ram_bytes of each repetition that ran every cell of the run on that threading arm but the hold cell. A
cell's heap and RAM are read and reported, not held, since a cell compares the reservations one library
makes at its open with what the other took for that cell alone; the hold cell, whose program holds what
its image of arm W reserves for, holds its RAM. Every image's own RAM is said beside them (image_lines),
the preset's among them, compared with nothing.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import pathlib
import re
import signal
import socket
import statistics
import struct
import subprocess
import sys
import tempfile
import threading
import time
from collections.abc import Callable
from dataclasses import dataclass

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))

import perf_matrix as pm  # noqa: E402  -- D10's reading, verdict, judge and ratchet

SCHEMA = "wz-mcu-speed/1"
TABLE_SCHEMA = "wz-pico-perf-ceiling-mcu/1"
TABLE = ROOT / "deploy" / "pico_perf_ceiling_mcu.json"
PAIR = "W/P"
ARMS = ("P", "W")
THREADS = ("st", "mt")
WORKLOADS = ("put", "sub", "rtt", "frag-rel", "frag-be", "hold")
DEFAULT_SIZES = (8, 64, 1024)
#: The workloads that receive samples rejoined from fragments, each the image's `sub` offered by a
#: publisher of one reliability: zenoh-pico keeps a defragmentation buffer for each reliability and takes
#: it when a chain's first fragment comes
#: (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);`),
#: so a heap read under them holds the buffer the other workloads never make it take.
FRAG_WORKLOADS = {"frag-rel": "reliable", "frag-be": "best-effort"}
#: The payload of a fragmenting cell: past the 2,048-byte batch both libraries advertise, so it is sent
#: in fragments, and within the 4,096-byte message both rejoin, with its key and headers.
FRAG_SIZE = 3072
#: The workload of the same promise (THE RAM): the image's `sub` at FRAG_SIZE, reliable, run by a
#: program that first holds every payload block and config the preset holds for it at once
#: (deploy/zephyr-mcu-speed/src/main.c, run_hold), so the two libraries' RAM is read under the
#: promise arm W reserves for at its open.
HOLD = "hold"
#: What the name of arm W's image of the pico preset's held values ends in (image_name).
PRESET = "preset"
#: How a run may have QEMU log its cells (--trace): not at all, or a mode of mcu_profile.py.
TRACE_MODES = ("", "exec", "alloc")
#: The samples a second the pacer offers when a run states none: the matrix's, and a traced run's. The
#: pacer keeps the host's real time and a traced guest runs many times slower against it, so at the
#: matrix's rate (and at 200) the emulated card dropped frames by the thousand in every traced cell
#: and two of four windows got no sample; at 20 none was dropped.
OFFER_RATE = 1000
TRACED_OFFER_RATE = 20
#: The guest's clock advances 2^ICOUNT_SHIFT ns per instruction. At 0 the emulated core is faster than the
#: host emulates it, so a busy guest's clock runs behind the host's and no lease the guest holds expires
#: early; and the busy nanoseconds are the instructions themselves.
ICOUNT_SHIFT = 0
#: The probe's payload carries its sequence number in its first eight bytes, and the image's buffer holds
#: a kilobyte.
MIN_SIZE, MAX_SIZE = 8, 1024


@dataclass(frozen=True)
class Board:
    machine: str
    cpu: str


#: The boards the matrix runs on: the Zephyr board, and the QEMU machine and core that run its image.
BOARDS = {"mps2/an385": Board("mps2-an385", "cortex-m3")}
DEFAULT_BOARD = "mps2/an385"
#: Where QEMU's user network answers for the host, and the MAC it gives the guest.
GUEST_HOST = "10.0.2.2"
GUEST_MAC = "52:54:00:12:34:56"
#: The id of the guest's user network, which the dump of its link is attached to.
WIRE_NETDEV = "wire"

#: Every figure a cell can carry, and which way it is better.
METRICS = {
    "instr_per_put": "lower", "put_msgs_per_s": "higher", "put_failed": "lower", "delivered_share": "higher",
    "instr_per_sample": "lower", "sub_msgs_per_s": "higher", "sub_bytes_per_s": "higher",
    "sub_msgs_per_busy_s": "higher",
    "rtt_p50_us": "lower", "rtt_p90_us": "lower", "rtt_p99_us": "lower", "rtt_mean_us": "lower",
    "rtt_min_us": "lower", "rtt_max_us": "lower", "instr_per_rtt": "lower", "lost": "lower",
    "rtt_p50_instr": "lower", "rtt_p90_instr": "lower", "rtt_p99_instr": "lower",
    "stack_bytes": "lower", "heap_peak_bytes": "lower", "ram_bytes": "lower", "nic_refused": "lower",
    "udp_drop": "lower",
}
#: The figures the gate holds, per workload. The share the probe got of a put loop is read, not held: a
#: datagram the emulator's network drops is the network's, and both arms send into the same one. A round
#: trip's microseconds are read, not held: an idle guest's clock follows the host's real time (sleep=on),
#: so they hold the host side's scheduling as much as either library; its instructions are the guest's.
#: Their 99th percentile is read too: work a timer starts lands in a few round trips, which ones the host's
#: time chooses, so zenoh-pico's own spread over it was past the control docs/mcu-speed-matrix.md fixed.
GATED = {
    "put": ("instr_per_put", "put_msgs_per_s", "stack_bytes"),
    "sub": ("instr_per_sample", "sub_msgs_per_busy_s", "stack_bytes"),
    "rtt": ("rtt_p50_instr", "instr_per_rtt", "stack_bytes"),
    "frag-rel": ("instr_per_sample", "sub_msgs_per_busy_s", "stack_bytes"),
    "frag-be": ("instr_per_sample", "sub_msgs_per_busy_s", "stack_bytes"),
    HOLD: ("ram_bytes",),
}
#: The row of one image (THE RAM): the workload and size its key carries in their places, and its figures.
IMAGE, IMAGE_SIZE = "image", "worst"
IMAGE_GATED = ("ram_bytes",)
#: Zephyr's RAM section the image leaves uninitialised: the kernel heap's pool, the threads' stacks and the
#: network's buffers, configured alike in both arms; what of them a cell uses is heap_peak_bytes and
#: stack_bytes.
NOINIT_SECTION = "noinit"
SHF_WRITE, SHF_ALLOC, SHF_TLS = 0x1, 0x2, 0x400


def image_workload(workload: str) -> str:
    """The workload the image runs for a cell of `workload`: a fragmenting cell is its `sub`."""
    return "sub" if workload in FRAG_WORKLOADS or workload == HOLD else workload


def image_name(arm: str, threads: str, workload: str) -> str:
    """The image a cell runs: its arm's of its threading arm, and for arm W's hold cell the one that
    reserves the pico preset's held values, which its program holds at once (deploy/zephyr-mcu-speed,
    arm_w_preset.conf). Zenoh-pico reserves for no held value, so arm P's one image runs every cell."""
    name = f"{arm}-{threads}"
    return f"{name}-{PRESET}" if arm == "W" and workload == HOLD else name


def sizes_of(workload: str, sizes) -> tuple[int, ...]:
    """The payload sizes a workload's cells run at: a fragmenting one at FRAG_SIZE alone."""
    return (FRAG_SIZE,) if workload in FRAG_WORKLOADS or workload == HOLD else tuple(sizes)

TAG = "MCU-SPEED"
RESULT_KEYS = {
    "put": ("size", "sent", "failed", "loop_cycles", "busy_cycles", "hz"),
    "sub": ("size", "received", "bytes", "window_cycles", "busy_cycles", "hz"),
    "rtt": ("size", "round_trips", "lost", "attempts", "p50_cycles", "p90_cycles", "p99_cycles", "min_cycles",
            "max_cycles", "mean_cycles", "busy_cycles", "busy_p50_cycles", "busy_p90_cycles", "busy_p99_cycles",
            "hz"),
}
MEMORY_KEYS = ("stack_used", "heap_peak", "heap_size")
NET_KEYS = ("bytes_received", "ipv4_recv", "ipv4_drop", "udp_recv", "udp_drop", "processing_error", "ipv4_sent",
            "udp_sent")
#: The line the emulator's user network writes for a frame the guest's network card would not take.
NIC_REFUSED = "Failed to send packet"
#: The router's log filter when the run names none: errors, and the debug lines of its unicast links,
#: which say when it ends a session whose lease ran out
#: (`io/zenoh-transport/src/unicast/universal/link.rs` @ `expired after {} milliseconds", lease_tracker.timeout()`).
ROUTER_LOG_DEFAULT = "error,zenoh_transport::unicast::universal::link=debug"
LEASE_EXPIRED = "expired after"
#: The bytes of each frame the emulator's dump of the guest's link keeps: the Ethernet, IPv4 and UDP
#: headers and the first byte of the zenoh batch, which is all the layer count reads.
WIRE_SNAPLEN = 128

#: Seconds: a probe's declarations before the image boots, an image's boot to its READY line, a cell's
#: whole run, and the router's start.
SETTLE_S = 1.0
READY_S = 60.0
#: Seconds the run waits, once a put cell's image is done, for the probe to say the end marker came.
MARKER_S = 10.0
CELL_S = 300.0
#: The attempts a cell (an arm, threading arm, workload and size) may spend, over all its repetitions,
#: on running again a repetition the emulator did not carry (Invalid: QEMU's user network could not
#: hand the guest's card a frame, so the attempt measured the emulator). Such an attempt is no
#: repetition of either arm, so it is thrown away and the cell run again, to fill the repetitions an
#: interval needs. The bound keeps a host whose emulator cannot carry the cell from running it without
#: end: the matrix's runs carried all but one attempt in 132, so three spare attempts per cell leave a
#: cell short only on a host that fails it again and again, and then the rows are not measured, which
#: says so, and not red.
INVALID_RETRIES = 3
ROUTER_S = 20.0


class Lost(Exception):
    """A cell that gave no figures: the reason is the message, and `layers` what each layer of the
    path counted, when the cell got that far."""

    def __init__(self, why: str, layers: dict | None = None):
        super().__init__(why)
        self.layers = layers


class Invalid(Lost):
    """A cell the emulator's network did not carry: QEMU could not hand the guest's card a frame, so
    the cell measured the emulator and not the stacks. It is no repetition of either arm."""


# -- reading a console ---------------------------------------------------------------------------------------

def words(line: str) -> dict[str, str]:
    """The key=value words of a line."""
    out = {}
    for word in line.split():
        key, eq, value = word.partition("=")
        if eq:
            out[key] = value
    return out


def tagged(text: str, kind: str) -> list[str]:
    """The lines of a console that are the image's lines of one kind, the emulator's carriage returns gone."""
    head = f"{TAG} {kind}"
    out = []
    for raw in text.splitlines():
        line = raw.replace("\r", "").strip()
        if line == head or line.startswith(head + " "):
            out.append(line)
    return out


def integers(line: str, keys: tuple[str, ...]) -> dict[str, int] | None:
    """The integer values of the keys in a line, or None when one is missing or no number."""
    found = words(line)
    out = {}
    for key in keys:
        value = found.get(key, "")
        if not value.isdigit():
            return None
        out[key] = int(value)
    return out


def result_of(text: str, workload: str) -> dict[str, int] | None:
    for line in reversed(tagged(text, "RESULT")):
        if words(line).get("workload") == workload:
            return integers(line, RESULT_KEYS[workload])
    return None


def memory_of(text: str) -> dict[str, int] | None:
    lines = tagged(text, "MEMORY")
    return integers(lines[-1], MEMORY_KEYS) if lines else None


def stacks_of(text: str) -> list[dict]:
    out = []
    for line in tagged(text, "STACK"):
        found = words(line)
        if found.get("used", "").isdigit() and found.get("size", "").isdigit():
            out.append({"thread": found.get("thread", "unnamed"), "used": int(found["used"]),
                        "size": int(found["size"])})
    return out


def net_of(text: str) -> dict[str, int] | None:
    lines = tagged(text, "NET")
    return integers(lines[-1], NET_KEYS) if lines else None


def failure_of(text: str) -> str | None:
    lines = tagged(text, "FAIL")
    return words(lines[-1]).get("why", "no reason given") if lines else None


def delivered_of(text: str) -> int | None:
    """What the probe was handed of a put loop: the count at the first end marker (perf_probe.c), which
    follows the counted puts on their one path, so it is every put that path delivered whenever the probe
    was stopped; None when no marker reached the probe, since a count taken at a time is no figure."""
    for raw in text.splitlines():
        if raw.startswith("perf_probe sub end "):
            value = words(raw).get("received_before_end", "")
            return int(value) if value.isdigit() else None
    return None


def probe_total(text: str) -> int | None:
    """What the host probe's subscriber was handed in all, from its last line (perf_probe.c)."""
    for raw in reversed(text.splitlines()):
        if raw.startswith("perf_probe sub total="):
            value = words(raw).get("total", "")
            return int(value) if value.isdigit() else None
    return None


# -- the figures ---------------------------------------------------------------------------------------------

def instructions(cycles: int, hz: int, shift: int) -> float:
    """The guest instructions that many cycles of the kernel's counter are under -icount shift=SHIFT."""
    return cycles * 1e9 / hz / (1 << shift)


def micros(cycles: int, hz: int) -> float:
    return cycles * 1e6 / hz


def memory_figures(memory: dict[str, int] | None) -> dict[str, float]:
    if memory is None:
        raise Lost("the image did not report its memory")
    return {"stack_bytes": float(memory["stack_used"]), "heap_peak_bytes": float(memory["heap_peak"])}


def static_ram_of(image: bytes) -> dict[str, int]:
    """The RAM an ELF32 image lays out before it runs, by section: every allocated, writable section but
    thread-local templates and NOINIT_SECTION. ValueError when it is no such image."""
    if len(image) < 52 or image[:4] != b"\x7fELF" or image[4] != 1 or image[5] not in (1, 2):
        raise ValueError("not a 32-bit ELF image")
    end = "<" if image[5] == 1 else ">"
    shoff = struct.unpack_from(end + "I", image, 0x20)[0]
    shentsize, shnum, shstrndx = struct.unpack_from(end + "HHH", image, 0x2E)
    if shentsize < 40 or shstrndx >= shnum or shoff + shnum * shentsize > len(image):
        raise ValueError("its section headers are not within it")

    def header(index: int) -> tuple[int, ...]:
        # sh_name, sh_type, sh_flags, sh_addr, sh_offset, sh_size
        return struct.unpack_from(end + "6I", image, shoff + index * shentsize)

    names_at = header(shstrndx)[4]
    out: dict[str, int] = {}
    for index in range(shnum):
        name_at, _kind, flags, _addr, _offset, size = header(index)
        start = names_at + name_at
        stop = image.find(b"\0", start)
        if start >= len(image) or stop < 0:
            raise ValueError("a section's name is not within it")
        name = image[start:stop].decode("ascii", errors="replace")
        if (flags & (SHF_WRITE | SHF_ALLOC) == SHF_WRITE | SHF_ALLOC and not flags & SHF_TLS and size
                and name != NOINIT_SECTION):
            out[name] = out.get(name, 0) + size
    return out


def image_static_ram(path: pathlib.Path) -> int:
    """The static RAM of the image at `path` (static_ram_of). OSError or ValueError when it cannot be read."""
    return sum(static_ram_of(path.read_bytes()).values())


def with_ram(cells: list[dict], statics: dict[str, int]) -> list[dict]:
    """The cells, each measured one whose image's static RAM is known (by image_name) with its
    ram_bytes: that static RAM plus its heap's peak. The cells given are not changed."""
    out = []
    for cell in cells:
        figures = cell.get("figures")
        static = statics.get(image_name(cell.get("arm"), cell.get("threads"), cell.get("workload")))
        heap = figures.get("heap_peak_bytes") if isinstance(figures, dict) else None
        if (cell.get("status") == "measured" and isinstance(static, int) and not isinstance(static, bool)
                and isinstance(heap, (int, float)) and not isinstance(heap, bool)):
            cell = dict(cell, figures=dict(figures, ram_bytes=float(static + heap)))
        out.append(cell)
    return out


def image_lines(cells: list[dict], statics: dict[str, int]) -> list[str]:
    """Each image's RAM, said and compared with nothing: its static RAM, and the largest ram_bytes of the
    cells it ran, where it ran one (`cells` as with_ram gives them)."""
    worst: dict[str, float] = {}
    for cell in cells:
        ram = (cell.get("figures") or {}).get("ram_bytes")
        if isinstance(ram, (int, float)) and not isinstance(ram, bool):
            name = image_name(cell["arm"], cell["threads"], cell["workload"])
            worst[name] = max(worst.get(name, 0.0), ram)
    return [f"image {name}: static RAM {statics[name]} B"
            + (f", at most {worst[name]:.0f} B with a cell's heap" if name in worst else "")
            + (" (the pico preset's held values)" if name.endswith(f"-{PRESET}") else "")
            for name in sorted(statics)]


def put_figures(result: dict[str, int], memory: dict[str, int] | None, delivered: int | None,
                shift: int) -> dict[str, float | None]:
    hz, sent = result["hz"], result["sent"]
    if hz <= 0:
        raise Lost("the image reported no cycle rate")
    if sent == 0:
        raise Lost(f"no put returned success ({result['failed']} failed)")
    if result["loop_cycles"] <= 0:
        raise Lost("the put loop took no cycles")
    figures: dict[str, float | None] = {
        "instr_per_put": instructions(result["busy_cycles"], hz, shift) / sent,
        "put_msgs_per_s": sent * hz / result["loop_cycles"],
        "put_failed": float(result["failed"]),
        "delivered_share": None if delivered is None else delivered / sent,
    }
    figures.update(memory_figures(memory))
    return figures


def sub_figures(result: dict[str, int], memory: dict[str, int] | None, shift: int) -> dict[str, float | None]:
    hz, received = result["hz"], result["received"]
    if hz <= 0:
        raise Lost("the image reported no cycle rate")
    if received == 0:
        raise Lost("nothing was delivered in the window")
    if result["window_cycles"] <= 0:
        raise Lost("the window took no cycles")
    figures: dict[str, float | None] = {
        "instr_per_sample": instructions(result["busy_cycles"], hz, shift) / received,
        "sub_msgs_per_s": received * hz / result["window_cycles"],
        "sub_bytes_per_s": result["bytes"] * hz / result["window_cycles"],
        "sub_msgs_per_busy_s": received * hz / result["busy_cycles"] if result["busy_cycles"] > 0 else None,
    }
    figures.update(memory_figures(memory))
    return figures


def rtt_figures(result: dict[str, int], memory: dict[str, int] | None, shift: int) -> dict[str, float | None]:
    hz = result["hz"]
    if hz <= 0:
        raise Lost("the image reported no cycle rate")
    if result["round_trips"] == 0 or result["attempts"] == 0:
        raise Lost("no round trip was answered")
    if result["lost"] * 10 > result["attempts"]:
        raise Lost(f"{result['lost']} of {result['attempts']} round trips were lost")
    figures: dict[str, float | None] = {
        "rtt_p50_us": micros(result["p50_cycles"], hz), "rtt_p90_us": micros(result["p90_cycles"], hz),
        "rtt_p99_us": micros(result["p99_cycles"], hz), "rtt_mean_us": micros(result["mean_cycles"], hz),
        "rtt_min_us": micros(result["min_cycles"], hz), "rtt_max_us": micros(result["max_cycles"], hz),
        "rtt_p50_instr": instructions(result["busy_p50_cycles"], hz, shift),
        "rtt_p90_instr": instructions(result["busy_p90_cycles"], hz, shift),
        "rtt_p99_instr": instructions(result["busy_p99_cycles"], hz, shift),
        "instr_per_rtt": instructions(result["busy_cycles"], hz, shift) / result["attempts"],
        "lost": float(result["lost"]),
    }
    figures.update(memory_figures(memory))
    return figures


def cell_figures(workload: str, console: str, probe: str, shift: int) -> dict[str, float | None]:
    """A cell's figures from the image's console and the probe's output, or Lost with the reason."""
    why = failure_of(console)
    if why is not None:
        raise Lost(f"the image failed: {why}")
    kind = image_workload(workload)
    result = result_of(console, kind)
    if result is None:
        raise Lost("the image gave no result line")
    memory = memory_of(console)
    if kind == "put":
        return put_figures(result, memory, delivered_of(probe), shift)
    if kind == "sub":
        return sub_figures(result, memory, shift)
    return rtt_figures(result, memory, shift)


# -- the processes of a cell ---------------------------------------------------------------------------------

def free_port(kind: int) -> int:
    with socket.socket(socket.AF_INET, kind) as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def stop_process(proc: subprocess.Popen) -> None:
    if proc.poll() is None:
        proc.send_signal(signal.SIGTERM)
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


class Console:
    """A program whose standard output is read line by line as it comes, and written to a log; its
    standard error goes to a file of its own. The emulator writes its own complaints there (its user
    network's "Failed to send packet" among them) at any byte of a line the guest is printing, so a
    stream that merged the two cut the guest's lines apart."""

    def __init__(self, argv: list[str], log: pathlib.Path, errors: pathlib.Path):
        self.lines: list[str] = []
        self.lock = threading.Lock()
        self.log = log.open("w", encoding="utf-8")
        self.errors = errors.open("w", encoding="utf-8")
        self.proc = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                     stderr=self.errors)
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self) -> None:
        assert self.proc.stdout is not None
        for raw in self.proc.stdout:
            line = raw.decode("utf-8", errors="replace").replace("\r", "").rstrip("\n")
            with self.lock:
                self.lines.append(line)
            self.log.write(line + "\n")
            self.log.flush()

    def wait_for(self, kinds: tuple[str, ...], seconds: float) -> str | None:
        """The first of the image's lines of one of the kinds, or None when none came in time or the
        program ended without one."""
        until = time.monotonic() + seconds
        seen = 0
        while True:
            ended = self.proc.poll() is not None and not self.reader.is_alive()
            with self.lock:
                fresh = self.lines[seen:]
                seen = len(self.lines)
            for line in fresh:
                for kind in kinds:
                    if line.strip().startswith(f"{TAG} {kind}"):
                        return line.strip()
            if ended or time.monotonic() >= until:
                return None
            time.sleep(0.05)

    def text(self) -> str:
        with self.lock:
            return "\n".join(self.lines) + "\n"

    def stop(self) -> str:
        stop_process(self.proc)
        self.reader.join(timeout=5)
        self.log.close()
        self.errors.close()
        return self.text()


class Probe:
    """One run of the host probe, its output in a file."""

    def __init__(self, argv: list[str], out: pathlib.Path):
        self.out = out
        self.fh = out.open("w", encoding="utf-8")
        self.proc = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=self.fh, stderr=subprocess.STDOUT)

    def wait_for(self, prefix: str, seconds: float) -> bool:
        """Whether the probe printed a line that begins with `prefix` within `seconds`."""
        until = time.monotonic() + seconds
        while True:
            self.fh.flush()
            if any(line.startswith(prefix)
                   for line in self.out.read_text(encoding="utf-8", errors="replace").splitlines()):
                return True
            if self.proc.poll() is not None or time.monotonic() >= until:
                return False
            time.sleep(0.05)

    def stop(self) -> str:
        stop_process(self.proc)
        self.fh.close()
        return self.out.read_text(encoding="utf-8", errors="replace")


@dataclass(frozen=True)
class Plan:
    """What every cell of a run is given."""

    qemu: str
    board: str
    peer: str
    pacer: str
    offer_rate: int
    offer_bytes: int
    endpoint: str  # the host probe's way to the router
    locator: str  # the image's way to the router
    shift: int
    puts: int
    window_ms: int
    warmup_ms: int
    round_trips: int
    warmup_round_trips: int
    timeout_ms: int
    trace: str = ""  # "", or the mode QEMU logs a cell in (mcu_profile.qemu_log_args)


def cell_args(plan: Plan, workload: str, size: int) -> list[str]:
    """The image's command line for one cell (src/main.c of deploy/zephyr-mcu-speed)."""
    kind = image_workload(workload)
    if kind == "put":
        tail = [plan.puts, 0, 0]
    elif kind == "sub":
        tail = [plan.window_ms, plan.warmup_ms, 1 if workload == HOLD else 0]
    else:
        tail = [plan.round_trips, plan.warmup_round_trips, plan.timeout_ms]
    return ["mcu-speed", plan.locator, kind, str(size)] + [str(v) for v in tail]


def qemu_argv(plan: Plan, image: pathlib.Path, args: list[str], capture: pathlib.Path | None = None,
              log: pathlib.Path | None = None) -> list[str]:
    """QEMU for one cell. With `capture` the emulator dumps every frame of the guest's link, both ways,
    to that file (its own pcap writer, a filter on the user network), cut to WIRE_SNAPLEN bytes: the
    frames it took from the router and handed the card, refused or not, and the frames the card sent.
    With `log` and a traced plan (--trace) it logs the cell there for scripts/host-bench/mcu_profile.py."""
    board = BOARDS[plan.board]
    traced = []
    if plan.trace:
        import mcu_profile  # imported here: it reads this module's consoles

        traced = mcu_profile.qemu_log_args(plan.trace, str(image), str(log))
    argv = [plan.qemu, "-machine", board.machine, "-cpu", board.cpu, "-nographic", "-monitor", "none",
            "-serial", "stdio", "-icount", f"shift={plan.shift},align=off,sleep=on",
            "-nic", f"user,id={WIRE_NETDEV},model=lan9118,mac={GUEST_MAC}"]
    if capture is not None:
        # QEMU's option syntax writes a comma of a value twice.
        argv += ["-object", f"filter-dump,id=wire-dump,netdev={WIRE_NETDEV},"
                            f"file={str(capture).replace(',', ',,')},maxlen={WIRE_SNAPLEN}"]
    return argv + ["-semihosting-config", "enable=on,target=native," + ",".join(f"arg={a}" for a in args),
                   *traced, "-kernel", str(image)]


#: The bytes a sample of the receiving workload takes on the guest's link beyond its payload: the
#: zenoh push and frame headers, UDP, IPv4 and Ethernet, rounded up.
WIRE_OVERHEAD = 64


def offer_rate_of(given: int, trace: str) -> int:
    """The rate a run offers: the one it states, else its mode's (OFFER_RATE, TRACED_OFFER_RATE)."""
    if given:
        return given
    return TRACED_OFFER_RATE if trace else OFFER_RATE


def traced_cell_error(trace: str, net: dict[str, int] | None) -> str | None:
    """Why a traced cell measured the emulator and not the stacks: its guest's network refused
    frames, so the window holds that stack's work over frames that never reached the session, or it
    printed no network line to tell. None for a cell that was not traced, or whose network took
    every frame."""
    if not trace:
        return None
    if net is None:
        return "the traced cell printed no network line, so a window over refused frames is not ruled out"
    if net["processing_error"]:
        return (f"the guest's network refused {net['processing_error']} frame(s) while QEMU logged the cell: "
                "its window holds that work and not the session's (offer a lower rate)")
    return None


def offered_rate(plan: Plan, size: int) -> int:
    """The samples a second the pacer offers at `size`: --offer-rate, held to --offer-bytes of the
    guest's link a second. The emulated card (QEMU's LAN9118 behind its user network) takes frames
    only as fast as the guest drains its FIFO, and a link it cannot keep up with stops for both arms
    (a run at 1,024 bytes and 1,000 samples a second lost both); so a size is offered the bytes a
    second the smaller sizes are carried at, and not the same count."""
    return max(1, min(plan.offer_rate, plan.offer_bytes // (size + WIRE_OVERHEAD)))


def probe_argv(plan: Plan, role: str, size: int, best_effort: bool = False) -> list[str]:
    """The host probe in its role, a peer of the router. Its long durations are ended by the run. The
    pacer publishes best effort when `best_effort` is set, reliable otherwise."""
    base = [plan.peer, role, "-m", "peer", "-e", plan.endpoint]
    if role == "sub":
        return base + ["-w", "0", "-t", "3600"]
    if role == "pub":
        # The pacer reads its options from the first word, and waits for its publisher to match. The run
        # stops it with a signal when the image's window is over, and -x has it say then what it sent.
        return [plan.pacer, "-m", "peer", "-e", plan.endpoint, "-k", "perf/thr", "-s", str(size),
                "-r", str(offered_rate(plan, size)), "-t", "3600", "-x", "-w"] + (["-u"] if best_effort else [])
    return base


@dataclass(frozen=True)
class RouterSide:
    """The run's router as a cell reads it: its process, for the datagrams the kernel turned away at its
    sockets, and its log, for the sessions it ended."""

    pid: int
    log: pathlib.Path

    def drops(self) -> int | None:
        return udp_drops(self.pid)

    def log_size(self) -> int:
        try:
            return self.log.stat().st_size
        except OSError:
            return 0

    def lease_expired_since(self, offset: int) -> int | None:
        try:
            with self.log.open("rb") as fh:
                fh.seek(offset)
                text = fh.read().decode("utf-8", errors="replace")
        except OSError:
            return None
        return text.count(LEASE_EXPIRED)


def router_port(plan: Plan) -> int:
    """The router's UDP port, the one the image's locator names."""
    return int(plan.locator.rsplit(":", 1)[1])


def run_cell(plan: Plan, image: pathlib.Path, workload: str, size: int, stem: pathlib.Path,
             router: RouterSide | None = None) -> tuple[dict, dict]:
    """One cell: its figures and what each layer of its path counted (layers_of), or Lost with the
    layers it got to count."""
    capture = stem.with_name(stem.name + ".pcap")
    qemu = qemu_argv(plan, image, cell_args(plan, workload, size), capture,
                     log=stem.with_name(stem.name + ".qemu-trace"))
    kind = image_workload(workload)
    probe = None
    console = None
    console_text = ""
    probe_text = ""
    problem = None
    slirp_dropped = None
    router_before = router.drops() if router is not None else None
    log_from = router.log_size() if router is not None else 0
    try:
        if kind in ("put", "rtt"):
            probe = Probe(probe_argv(plan, "sub" if kind == "put" else "pong", size),
                          stem.with_name(stem.name + ".probe"))
            time.sleep(SETTLE_S)
            console = Console(qemu, stem.with_name(stem.name + ".console"),
                              stem.with_name(stem.name + ".qemu-stderr"))
        else:
            console = Console(qemu, stem.with_name(stem.name + ".console"),
                              stem.with_name(stem.name + ".qemu-stderr"))
            ready = console.wait_for(("READY", "FAIL"), READY_S)
            if ready is None:
                problem = f"the image said nothing ready in {READY_S:.0f} s"
            elif not ready.startswith(f"{TAG} FAIL"):
                best_effort = FRAG_WORKLOADS.get(workload) == "best-effort"
                probe = Probe(probe_argv(plan, "pub", size, best_effort), stem.with_name(stem.name + ".probe"))
                # The publisher stops once the image's window is over or it gave up, before the image
                # reads its stack's counters (QUIET_MS of src/main.c), so both count the same samples.
                if console.wait_for(("RESULT", "FAIL"), CELL_S) is None:
                    problem = f"the image did not finish in {CELL_S:.0f} s"
                else:
                    probe_text = probe.stop()
                    probe = None
        # Every workload ends with the image's NET line, its FAIL or not; a workload that did not fail
        # then reports its memory and says DONE.
        if problem is None and console.wait_for(("NET",), CELL_S) is None:
            problem = f"the image did not finish in {CELL_S:.0f} s"
        if problem is None and not tagged(console.text(), "FAIL") and console.wait_for(("DONE",), CELL_S) is None:
            problem = "the image reported its network and did not finish"
        if problem is None and kind == "put" and probe is not None:
            # What was delivered is read at the image's end marker, which follows its puts on their one
            # path; a run that stopped the probe a fixed time after the loop read what a router slowed by
            # the host had forwarded by then, a share that moved from run to run on the same code.
            probe.wait_for("perf_probe sub end ", MARKER_S)
    finally:
        if console is not None:
            # Read before QEMU exits, while its user network's sockets are still open.
            slirp_dropped = udp_drops(console.proc.pid)
            console_text = console.stop()
        if probe is not None:
            probe_text = probe.stop()
    errors = stem.with_name(stem.name + ".qemu-stderr")
    refused = errors.read_text(encoding="utf-8", errors="replace").count(NIC_REFUSED) if errors.exists() else 0
    net = net_of(console_text)
    router_after = router.drops() if router is not None else None
    try:
        wire = wire_of(capture.read_bytes(), router_port(plan)) if capture.exists() else None
    except OSError:
        wire = None
    layers = layers_of(workload, console_text, probe_text, wire, refused, slirp_dropped,
                       None if router_before is None or router_after is None else router_after - router_before,
                       router.lease_expired_since(log_from) if router is not None else None)
    if problem is not None:
        raise Lost(f"{problem}{network_note(refused, net)}", layers)
    if refused:
        raise Invalid(f"the emulator measured itself{network_note(refused, net)}", layers)
    traced_error = traced_cell_error(plan.trace, net)
    if traced_error:
        raise Invalid(traced_error, layers)
    try:
        figures = cell_figures(workload, console_text, probe_text, plan.shift)
    except Lost as why:
        raise Lost(f"{why}{network_note(refused, net)}", layers) from None
    figures["nic_refused"] = float(refused)
    if net is not None:
        figures["udp_drop"] = float(net["udp_drop"])
    return figures, layers


def network_note(refused: int, net: dict[str, int] | None) -> str:
    """What the network did in a lost cell: the frames the emulator could not hand the guest's card,
    and what the guest's stack took in and dropped."""
    note = ""
    if refused:
        note += f"; the emulator's network could not hand the guest {refused} frame(s)"
    if net is not None:
        note += (f"; the guest's stack took {net['udp_recv']} UDP datagram(s) and dropped "
                 f"{net['udp_drop']} ({net['ipv4_drop']} at IPv4)")
    return note


# -- the layers a cell's traffic crossed ---------------------------------------------------------------------
#
# A sample the probe or the image never counted was lost at one layer of its path, and each layer has a
# count of its own: the publisher's (the image's puts, the pacer's sent), the router's sessions it ended
# and the datagrams the kernel turned away at its socket, the emulator's user network's socket, the frames
# on the emulated wire (the emulator's dump of the guest's link), the frames the card refused, the guest
# stack's IPv4 and UDP counters, and the subscriber's count. layers_of puts them side by side, so a loss is
# read off as the first layer whose count falls short of the one before it.

#: The order the layers are said in: the guest's sending path, then its receiving path.
LAYER_ORDER = ("puts", "guest_udp_sent", "guest_ipv4_sent", "wire_out_datagrams", "router_dropped",
               "probe_received", "probe_total", "pacer_sent", "router_lease_expired", "slirp_dropped",
               "wire_in_ipv4", "wire_in_datagrams", "wire_in_split", "wire_in_frames", "wire_in_fragments",
               "wire_in_fragments_last", "wire_in_keepalives", "wire_in_other", "card_refused", "guest_link_lost",
               "guest_l2_dropped",
               "guest_ipv4_recv", "guest_ipv4_drop", "guest_udp_recv", "guest_udp_drop", "samples",
               "round_trips")
WIRE_KEYS = ("in_ipv4", "in_datagrams", "in_split", "in_frames", "in_fragments", "in_fragments_last",
             "in_keepalives", "in_other", "out_datagrams")
#: zenoh's transport message ids and flags, the first byte of a batch on a datagram link
#: (`vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/transport.h` @ `#define _Z_MID_T_FRAGMENT 0x06`).
Z_MID_MASK, Z_MID_KEEP_ALIVE, Z_MID_FRAME, Z_MID_FRAGMENT, Z_FLAG_FRAGMENT_M = 0x1F, 0x04, 0x05, 0x06, 0x40


def udp_drops_of(tables: str, inodes: set[str]) -> int:
    """The datagrams the kernel turned away at the UDP sockets of `inodes`: the last column of a
    socket's row of /proc/net/udp and udp6, which counts what its full receive buffer could not take."""
    total = 0
    for line in tables.splitlines():
        fields = line.split()
        if len(fields) >= 13 and fields[9] in inodes and fields[-1].isdigit():
            total += int(fields[-1])
    return total


def udp_drops(pid: int) -> int | None:
    """What the kernel turned away at the UDP sockets process `pid` holds, or None when its sockets or
    its network namespace's tables cannot be read."""
    inodes = set()
    try:
        names = os.listdir(f"/proc/{pid}/fd")
        for name in names:
            try:
                target = os.readlink(f"/proc/{pid}/fd/{name}")
            except OSError:
                continue
            if target.startswith("socket:[") and target.endswith("]"):
                inodes.add(target[len("socket:["):-1])
        tables = "".join(pathlib.Path(f"/proc/{pid}/net/{table}").read_text(encoding="ascii", errors="replace")
                         for table in ("udp", "udp6"))
    except OSError:
        return None
    return udp_drops_of(tables, inodes)


def wire_of(capture: bytes, port: int) -> dict[str, int] | None:
    """What the dump of the guest's link holds (a pcap of Ethernet frames), or None when it is no such
    file: the IPv4 frames to the guest; the UDP datagrams the router's `port` sent it, each counted
    once at its first or only IPv4 fragment, how many of them came in fragments, and what each batch
    begins with (a frame, a fragment and whether it was a chain's last, a keep-alive, anything else);
    and the UDP datagrams the guest sent to that port."""
    if len(capture) < 24:
        return None
    if capture[:4] in (b"\xd4\xc3\xb2\xa1", b"\x4d\x3c\xb2\xa1"):
        endian = "<"
    elif capture[:4] in (b"\xa1\xb2\xc3\xd4", b"\xa1\xb2\x3c\x4d"):
        endian = ">"
    else:
        return None
    if struct.unpack(endian + "I", capture[20:24])[0] != 1:
        return None
    guest = bytes.fromhex(GUEST_MAC.replace(":", ""))
    counts = dict.fromkeys(WIRE_KEYS, 0)
    at = 24
    while at + 16 <= len(capture):
        taken = struct.unpack(endian + "I", capture[at + 8:at + 12])[0]
        frame = capture[at + 16:at + 16 + taken]
        at += 16 + taken
        if len(frame) < 34 or frame[12:14] != b"\x08\x00":
            continue
        to_guest, from_guest = frame[0:6] == guest, frame[6:12] == guest
        ip = frame[14:]
        head = (ip[0] & 0x0F) * 4
        flags = int.from_bytes(ip[6:8], "big")
        if to_guest:
            counts["in_ipv4"] += 1
        if ip[9] != 17 or flags & 0x1FFF or len(ip) < head + 8:
            continue
        source, destination = int.from_bytes(ip[head:head + 2], "big"), int.from_bytes(ip[head + 2:head + 4], "big")
        if to_guest and source == port:
            counts["in_datagrams"] += 1
            if flags & 0x2000:
                counts["in_split"] += 1
            if len(ip) > head + 8:
                first = ip[head + 8]
                mid = first & Z_MID_MASK
                if mid == Z_MID_FRAME:
                    counts["in_frames"] += 1
                elif mid == Z_MID_FRAGMENT:
                    counts["in_fragments"] += 1
                    if not first & Z_FLAG_FRAGMENT_M:
                        counts["in_fragments_last"] += 1
                elif mid == Z_MID_KEEP_ALIVE:
                    counts["in_keepalives"] += 1
                else:
                    counts["in_other"] += 1
        elif from_guest and destination == port:
            counts["out_datagrams"] += 1
    return counts


def pacer_sent(text: str) -> int | None:
    """What the pacer said it put, from its last line (paced_pub.c)."""
    for raw in reversed(text.splitlines()):
        if raw.startswith("paced_pub sent="):
            value = words(raw).get("sent", "")
            return int(value) if value.isdigit() else None
    return None


def samples_of(console: str) -> int | None:
    """Every sample the image's subscriber was handed over the boot, from its sub result line."""
    for line in reversed(tagged(console, "RESULT")):
        found = words(line)
        if found.get("workload") == "sub":
            value = found.get("total", "")
            return int(value) if value.isdigit() else None
    return None


def layers_of(workload: str, console: str, probe: str, wire: dict[str, int] | None, refused: int,
              slirp_dropped: int | None, router_dropped: int | None, lease_expired: int | None) -> dict:
    """Each layer's count for one cell, keyed as LAYER_ORDER says; None where a layer could not be read."""
    kind = image_workload(workload)
    result = result_of(console, kind)
    net = net_of(console)
    layers: dict = {}
    if kind == "put":
        layers["puts"] = result["sent"] if result else None
        layers["probe_received"] = delivered_of(probe)
        layers["probe_total"] = probe_total(probe)
    elif kind == "sub":
        layers["pacer_sent"] = pacer_sent(probe)
        layers["samples"] = samples_of(console)
    else:
        layers["round_trips"] = result["round_trips"] if result else None
    for key in ("udp_sent", "ipv4_sent", "ipv4_recv", "ipv4_drop", "udp_recv", "udp_drop"):
        layers[f"guest_{key}"] = net[key] if net else None
    for key in WIRE_KEYS:
        layers[f"wire_{key}"] = wire[key] if wire else None
    layers.update(card_refused=refused, slirp_dropped=slirp_dropped, router_dropped=router_dropped,
                  router_lease_expired=lease_expired)
    # The guest's Ethernet driver drops a frame it cannot take into a buffer and counts nothing, so its
    # layer is the IPv4 frames the card was handed and did not refuse less what the stack's core counted:
    # what reached IPv4 and what its Ethernet layer discarded (the stack's processing errors). The stack
    # counts a datagram it reassembled from fragments at IPv4 once more, when it hands it back to itself,
    # so each datagram the wire carried split is one more count expected there: a lost fragment counts
    # itself and the reassembly it broke, and a guest that lost nothing counts 0.
    layers["guest_l2_dropped"] = net["processing_error"] if net else None
    layers["guest_link_lost"] = ((wire["in_ipv4"] + wire["in_split"] - refused - net["ipv4_recv"]
                                  - net["processing_error"]) if wire and net else None)
    return layers


def layers_line(layers: dict) -> str:
    return " ".join(f"{key}={'?' if layers[key] is None else layers[key]}" for key in LAYER_ORDER if key in layers)


def start_router(zenohd: str, udp: int, tcp: int, log: pathlib.Path, log_filter: str = "") -> subprocess.Popen:
    fh = log.open("w", encoding="utf-8")
    env = dict(os.environ, RUST_LOG=log_filter) if log_filter else None
    proc = subprocess.Popen([zenohd, "--no-multicast-scouting", "-l", f"udp/127.0.0.1:{udp}",
                             "-l", f"tcp/127.0.0.1:{tcp}"], stdin=subprocess.DEVNULL, stdout=fh,
                            stderr=subprocess.STDOUT, env=env)
    until = time.monotonic() + ROUTER_S
    while time.monotonic() < until:
        if proc.poll() is not None:
            raise Lost(f"the router exited ({proc.returncode}); see {log}")
        try:
            with socket.create_connection(("127.0.0.1", tcp), timeout=0.5):
                return proc
        except OSError:
            time.sleep(0.2)
    stop_process(proc)
    raise Lost(f"the router did not listen in {ROUTER_S:.0f} s; see {log}")


def modules_record(listing: pathlib.Path | None) -> dict | str:
    """The workspace modules the images were built with (scripts/mcu-speed.sh keeps them, one path a
    line), and the digest that says whether two runs, of two Zephyr trees, built with the same set."""
    if listing is None or not listing.is_file():
        return "not recorded"
    paths = sorted(line for line in listing.read_text(encoding="utf-8").splitlines() if line)
    digest = hashlib.sha256("\n".join(paths).encode("utf-8")).hexdigest()[:16]
    return {"digest": digest, "count": len(paths), "paths": paths}


def first_line(argv: list[str]) -> str:
    try:
        done = subprocess.run(argv, capture_output=True, text=True, timeout=30, check=False)
    except (OSError, subprocess.TimeoutExpired):
        return "unknown"
    lines = (done.stdout or done.stderr).strip().splitlines()
    return lines[0] if lines else ""


#: What the images are built from in this checkout (scripts/mcu-speed.sh): the program, the parts it shares
#: with the pico C ABI image, the Zephyr patch queue, the crates with the generated code and the cargo
#: settings they build with, the toolchain, and zenoh-pico. Each image records them as they were when it
#: was built (<name>.source beside its ELF), and a run refuses an image whose record is not the checkout's.
IMAGE_SOURCES = (".cargo", "crates", "deploy/zephyr-capi-pico", "deploy/zephyr-common", "deploy/zephyr-mcu-speed",
                 "deploy/zephyr-patches", "out", "rust-toolchain.toml", "vendor/zenoh-pico")
#: The object of a path whose content no object names: a submodule with changes of its own.
UNNAMED = "unnamed"


def source_lines(listing: str, status: str, object_of: Callable[[str], str]) -> list[str]:
    """The lines `<object> <path>` of a source: one for each entry of `listing` (`git ls-tree HEAD` of
    IMAGE_SOURCES), and one for each path `status` (`git status --porcelain=v1 -z` of them) names, its
    content now by `object_of` (`deleted` for a path that is gone, a renamed one's origin among them), so
    two checkouts that would build the same image give the same lines whatever their commits."""
    objects = {}
    for entry in listing.splitlines():
        meta, _, path = entry.partition("\t")
        objects[path] = meta.split()[2]
    tokens = status.split("\0")
    i = 0
    while i < len(tokens):
        token = tokens[i]
        i += 1
        if len(token) < 4:
            continue
        flags, path = token[:2], token[3:]
        objects[path] = object_of(path)
        if "R" in flags or "C" in flags:
            if "R" in flags and i < len(tokens) and tokens[i]:
                objects[tokens[i]] = "deleted"
            i += 1
    return sorted(f"{obj} {path}" for path, obj in objects.items())


def image_source(root: pathlib.Path) -> str:
    """The source an image built from `root` now is built from (source_lines). Raises OSError when git
    cannot say, or when a path of IMAGE_SOURCES is not in the checkout's HEAD."""
    def git(where: pathlib.Path, *argv: str) -> str:
        try:
            done = subprocess.run(["git", "-C", str(where), *argv], capture_output=True, text=True, timeout=120,
                                  check=False)
        except (OSError, subprocess.TimeoutExpired) as why:
            raise OSError(f"git {argv[0]} in {where}: {why}") from why
        if done.returncode != 0:
            raise OSError(f"git {argv[0]} in {where}: {(done.stderr or done.stdout).strip()[:300]}")
        return done.stdout

    def object_of(path: str) -> str:
        full = root / path
        if not full.exists():
            return "deleted"
        if full.is_dir():
            # A submodule checked out at another commit: named by it while it has no changes of its own.
            if git(full, "status", "--porcelain").strip():
                return UNNAMED
            return git(full, "rev-parse", "HEAD").strip()
        return git(root, "hash-object", "--", path).strip()

    listing = git(root, "ls-tree", "HEAD", "--", *IMAGE_SOURCES)
    named = {entry.partition("\t")[2] for entry in listing.splitlines()}
    absent = [path for path in IMAGE_SOURCES if path not in named]
    if absent:
        raise OSError(f"HEAD has no {', '.join(absent)}, which the images are built from")
    status = git(root, "status", "--porcelain=v1", "-z", "--untracked-files=all", "--", *IMAGE_SOURCES)
    return "\n".join(source_lines(listing, status, object_of))


def source_differences(built: str, now: str) -> list[str]:
    """The paths whose object differs between two sources, or that either names by no object."""
    def objects(text: str) -> dict[str, str]:
        return {path: obj for obj, _, path in (line.partition(" ") for line in text.splitlines() if line)}
    a, b = objects(built), objects(now)
    return sorted(path for path in set(a) | set(b) if a.get(path) != b.get(path) or a.get(path) == UNNAMED)


def stale_images(images: pathlib.Path, names: set[str], now: str) -> list[str]:
    """Why each image of `names` under `images` cannot be run against a checkout of source `now`: it
    records no source, or another one (the paths that differ, the first six)."""
    refusals = []
    for name in sorted(names):
        record = images / f"{name}.source"
        if not record.is_file():
            refusals.append(f"{name}.elf records no source it was built from (no {record.name}): build it again")
            continue
        differ = source_differences(record.read_text(encoding="utf-8"), now)
        if differ:
            more = f" and {len(differ) - 6} more" if len(differ) > 6 else ""
            refusals.append(f"{name}.elf was built from another source than this checkout's ({', '.join(differ[:6])}"
                            f"{more}): build it again")
    return refusals


def platform_of(board: str, shift: int) -> dict:
    return {"board": board, "qemu_machine": BOARDS[board].machine, "qemu_cpu": BOARDS[board].cpu,
            "icount_shift": shift}


def summarize(cells: list[dict]) -> list[dict]:
    """Per threading arm, workload and size: each arm's measured and lost repetitions and medians, and W
    over P of each figure both have."""
    groups: dict[tuple, dict[str, list[dict]]] = {}
    for cell in cells:
        key = (cell["threads"], cell["workload"], cell["size"])
        groups.setdefault(key, {}).setdefault(cell["arm"], []).append(cell)
    out = []
    for key in sorted(groups, key=lambda k: (THREADS.index(k[0]), WORKLOADS.index(k[1]), k[2])):
        threads, workload, size = key
        row: dict = {"threads": threads, "workload": workload, "size": size, "arms": {}}
        medians: dict[str, dict[str, float]] = {}
        for arm, runs in groups[key].items():
            measured = [c["figures"] for c in runs if c["status"] == "measured"]
            med = {}
            for metric in METRICS:
                values = [f[metric] for f in measured if isinstance(f.get(metric), (int, float))]
                if values:
                    med[metric] = statistics.median(values)
            medians[arm] = med
            row["arms"][arm] = {"measured": len(measured),
                                "lost": sum(c["status"] == "lost" for c in runs),
                                "invalid": sum(c["status"] == "invalid" for c in runs), "median": med}
        if "W" in medians and "P" in medians:
            row["w_over_p"] = {m: medians["W"][m] / medians["P"][m] for m in medians["W"]
                               if medians["P"].get(m)}
        out.append(row)
    return out


def report_lines(rows: list[dict]) -> list[str]:
    out = []
    for row in rows:
        out.append(f"{row['threads']} {row['workload']} {row['size']} B")
        for arm in ARMS:
            got = row["arms"].get(arm)
            if got is None:
                continue
            shown = ", ".join(f"{m} {v:.3f}" for m, v in got["median"].items())
            out.append(f"  {arm}: {got['measured']} measured, {got['lost']} lost, "
                       f"{got.get('invalid', 0)} invalid; {shown}")
        if row.get("w_over_p"):
            out.append("  W/P: " + ", ".join(f"{m} {v:.3f}" for m, v in row["w_over_p"].items()))
    return out


def cmd_run(args: argparse.Namespace) -> int:
    board = args.board
    if board not in BOARDS:
        print(f"mcu-speed: no board {board}; the boards are {', '.join(BOARDS)}", file=sys.stderr)
        return 2
    if args.qemu_machine and args.qemu_machine != BOARDS[board].machine:
        print(f"mcu-speed: {board} runs on the QEMU machine {BOARDS[board].machine}, not {args.qemu_machine}",
              file=sys.stderr)
        return 2
    try:
        sizes = [int(s) for s in args.sizes.split(",") if s]
    except ValueError:
        print(f"mcu-speed: --sizes is a comma list of numbers, not {args.sizes}", file=sys.stderr)
        return 2
    threads = [t for t in args.threads.split(",") if t]
    workloads = [w for w in args.workloads.split(",") if w]
    bad = ([str(s) for s in sizes if not MIN_SIZE <= s <= MAX_SIZE] + [t for t in threads if t not in THREADS]
           + [w for w in workloads if w not in WORKLOADS])
    if bad or not sizes or not threads or not workloads or args.reps < 1:
        print(f"mcu-speed: refused: {', '.join(bad) or 'an empty list or no repetition'}", file=sys.stderr)
        return 2
    images = pathlib.Path(args.images)
    wanted = {image_name(a, t, w) for a in ARMS for t in threads for w in workloads}
    missing = [f"{name}.elf" for name in sorted(wanted) if not (images / f"{name}.elf").is_file()]
    if missing:
        print(f"mcu-speed: refused: {images} holds no {', '.join(missing)}", file=sys.stderr)
        return 2
    statics: dict[str, int] = {}
    for name in sorted(wanted | {image_name("W", t, HOLD) for t in threads}):
        # The preset's image is read whether a cell of this run is its or not, and is not asked for.
        if name not in wanted and not (images / f"{name}.elf").is_file():
            continue
        try:
            statics[name] = image_static_ram(images / f"{name}.elf")
        except (OSError, ValueError) as why:
            print(f"mcu-speed: refused: {images / (name + '.elf')}: {why}", file=sys.stderr)
            return 2
    # An image left by an earlier build of another commit runs as quietly as this one's: refuse it by name.
    try:
        source = image_source(ROOT)
    except OSError as why:
        print(f"mcu-speed: refused: the checkout's source cannot be named: {why}", file=sys.stderr)
        return 2
    stale = stale_images(images, set(statics), source)
    if stale:
        for why in stale:
            print(f"mcu-speed: refused: {why}", file=sys.stderr)
        return 2
    if args.trace not in TRACE_MODES:
        print(f"mcu-speed: refused: --trace is exec or alloc, not {args.trace}", file=sys.stderr)
        return 2
    offer_rate = offer_rate_of(args.offer_rate, args.trace)
    if offer_rate < 1 or args.offer_bytes < 1:
        print("mcu-speed: refused: --offer-rate and --offer-bytes are at least one a second", file=sys.stderr)
        return 2
    for tool in (args.peer, args.pacer, args.zenohd):
        if not os.access(tool, os.X_OK):
            print(f"mcu-speed: refused: {tool} is not an executable", file=sys.stderr)
            return 2

    run = pathlib.Path(args.run)
    run.mkdir(parents=True, exist_ok=True)
    udp, tcp = free_port(socket.SOCK_DGRAM), free_port(socket.SOCK_STREAM)
    plan = Plan(qemu=args.qemu, board=board, peer=args.peer, pacer=args.pacer, offer_rate=offer_rate,
                offer_bytes=args.offer_bytes,
                endpoint=f"tcp/127.0.0.1:{tcp}",
                locator=f"udp/{GUEST_HOST}:{udp}", shift=ICOUNT_SHIFT, puts=args.puts, window_ms=args.window_ms,
                warmup_ms=args.warmup_ms, round_trips=args.round_trips,
                warmup_round_trips=args.warmup_round_trips, timeout_ms=args.timeout_ms, trace=args.trace)
    record = {
        "platform": platform_of(board, ICOUNT_SHIFT),
        "static_ram_bytes": statics,
        "tree": first_line(["git", "-C", str(ROOT), "rev-parse", "HEAD"]),
        "changes": first_line(["git", "-C", str(ROOT), "status", "--porcelain", "--untracked-files=no"]) != "",
        "qemu": first_line([args.qemu, "--version"]), "zenohd": first_line([args.zenohd, "--version"]),
        "host": socket.gethostname(), "sizes": sizes, "threads": threads, "workloads": workloads,
        "reps": args.reps, "puts": args.puts, "window_ms": args.window_ms, "warmup_ms": args.warmup_ms,
        "offer_rate": offer_rate, "offer_bytes": args.offer_bytes, "router_log": args.router_log,
        "round_trips": args.round_trips, "warmup_round_trips": args.warmup_round_trips,
        "timeout_ms": args.timeout_ms, "trace": args.trace, "start": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "zephyr": args.zephyr_tree,
        "zephyr_modules": modules_record(args.zephyr_modules),
        "image_source": source.splitlines(),
    }
    try:
        router = start_router(args.zenohd, udp, tcp, run / "zenohd.log", args.router_log)
    except Lost as why:
        print(f"mcu-speed: refused: {why}", file=sys.stderr)
        return 2
    side = RouterSide(router.pid, run / "zenohd.log")
    cells: list[dict] = []
    spares: dict[tuple, int] = {}
    try:
        with (run / "cells.jsonl").open("w", encoding="utf-8") as jsonl:
            for rep in range(1, args.reps + 1):
                order = ARMS if rep % 2 else tuple(reversed(ARMS))
                for thread_arm in threads:
                    for workload in workloads:
                        for size in sizes_of(workload, sizes):
                            for arm in order:
                                if router.poll() is not None:
                                    print(f"mcu-speed: refused: the router exited ({router.returncode})",
                                          file=sys.stderr)
                                    return 2
                                name = f"r{rep}-{arm}-{thread_arm}-{workload}-{size}"

                                def attempt(number: int, arm: str = arm, thread_arm: str = thread_arm,
                                            workload: str = workload, size: int = size, rep: int = rep,
                                            name: str = name) -> dict:
                                    cell = {"arm": arm, "threads": thread_arm, "workload": workload,
                                            "size": size, "rep": rep}
                                    if image_workload(workload) == "sub":
                                        cell["offered_rate"] = offered_rate(plan, size)
                                    stem = name if number == 1 else f"{name}-a{number}"
                                    try:
                                        image = image_name(arm, thread_arm, workload)
                                        cell["figures"], cell["layers"] = run_cell(
                                            plan, images / f"{image}.elf", workload, size,
                                            run / stem, side)
                                        cell["status"] = "measured"
                                    except Invalid as why:
                                        cell["status"] = "invalid"
                                        cell["why"] = str(why)
                                        if why.layers is not None:
                                            cell["layers"] = why.layers
                                        print(f"mcu-speed: r{rep} {arm} {thread_arm} {workload} {size} B attempt "
                                              f"{number} not carried: {why}", flush=True)
                                    except Lost as why:
                                        cell["status"] = "lost"
                                        cell["why"] = str(why)
                                        if why.layers is not None:
                                            cell["layers"] = why.layers
                                    return cell

                                key = (arm, thread_arm, workload, size)
                                cell, spares[key] = retried(attempt, spares.get(key, INVALID_RETRIES))
                                cells.append(cell)
                                jsonl.write(json.dumps(cell, sort_keys=True) + "\n")
                                jsonl.flush()
                                said = f": {cell['why']}" if "why" in cell else ""
                                print(f"mcu-speed: r{rep} {arm} {thread_arm} {workload} {size} B "
                                      f"{cell['status']}{said}", flush=True)
                                if "layers" in cell:
                                    print(f"mcu-speed:   layers {layers_line(cell['layers'])}", flush=True)
    finally:
        stop_process(router)
    record["end"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    read = with_ram(cells, statics)
    rows = summarize(read)
    lines = report_lines(rows) + image_lines(read, statics)
    doc = {"schema": SCHEMA, "record": record, "metrics": METRICS, "cells": cells, "summary": rows}
    (run / "mcu-speed.json").write_text(json.dumps(doc, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    (run / "report.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines), flush=True)
    print(f"mcu-speed: {sum(c['status'] == 'measured' for c in cells)} of {len(cells)} cell(s) measured; "
          f"{run / 'mcu-speed.json'}", flush=True)
    return 0


def retried(attempt: Callable[[int], dict], spare: int) -> tuple[dict, int]:
    """One repetition of a cell: `attempt(n)` runs its n-th attempt, and an attempt the emulator did not
    carry is thrown away and the repetition run again while the cell has `spare` attempts left. The
    repetition says how many attempts it took and why each thrown-away one was not carried; returned
    with the spare attempts left. A repetition the stacks lost is a result and is not run again."""
    thrown: list[str] = []
    while True:
        cell = attempt(len(thrown) + 1)
        if cell["status"] != "invalid" or spare == 0:
            break
        thrown.append(cell.get("why", "no reason given"))
        spare -= 1
    cell["attempts"] = len(thrown) + 1
    if thrown:
        cell["invalid_attempts"] = thrown
    return cell, spare


# -- the gate ------------------------------------------------------------------------------------------------

def row_key(machine: str, threads: str, workload: str, size: int | str, metric: str) -> str:
    return f"{machine}/{threads}/{workload}/{size}/{metric}"


def population(machine: str, sizes: tuple[int, ...] = DEFAULT_SIZES) -> list[str]:
    """Every row a full run of the matrix on one machine gives: each threading arm, workload, size and held
    figure, and each threading arm's image row."""
    return [key for t in THREADS
            for key in [row_key(machine, t, w, s, m) for w in WORKLOADS for s in sizes_of(w, sizes)
                        for m in GATED[w]] + [row_key(machine, t, IMAGE, IMAGE_SIZE, m) for m in IMAGE_GATED]]


def cost_ratio(metric: str, wz: list[float], ref: list[float]) -> tuple[float, float, float]:
    """D10's cost ratio, so below 1 is wz ahead whichever way the figure is better."""
    if METRICS[metric] == "lower":
        return pm.bootstrap_ratio(wz, ref)
    return pm.bootstrap_ratio(ref, wz)


def held_values(figures: list[dict], metric: str) -> list[float]:
    return [float(f[metric]) for f in figures
            if isinstance(f.get(metric), (int, float)) and not isinstance(f.get(metric), bool) and f[metric] > 0]


def readings(cells: list[dict], machine: str) -> dict[str, pm.Reading]:
    """Every row of W over P that a run's cells have, read. Any lost repetition of wz fails its rows: no
    other work shares the emulated core, so what wz could not do once is a defect. A reference that lost
    every repetition leaves its rows without a ratio, once wz has the repetitions a ratio needs; with
    fewer the row is not measured."""
    groups: dict[tuple, dict[str, dict]] = {}
    for cell in cells:
        key = (cell["threads"], cell["workload"], cell["size"])
        arm = groups.setdefault(key, {}).setdefault(cell["arm"], {"figures": [], "lost": [], "invalid": []})
        if cell["status"] == "measured":
            arm["figures"].append(cell["figures"])
        elif cell["status"] == "lost":
            arm["lost"].append(f"r{cell['rep']}: {cell.get('why', 'no reason given')}")
        elif cell["status"] == "invalid":
            arm["invalid"].append(f"r{cell['rep']}: {cell.get('why', 'no reason given')}")
    out: dict[str, pm.Reading] = {}
    for (threads, workload, size), arms in groups.items():
        wz, ref = arms.get("W"), arms.get("P")
        if wz is None or ref is None or workload not in GATED:
            continue
        for metric in GATED[workload]:
            key = row_key(machine, threads, workload, size, metric)
            if wz["lost"]:
                out[key] = pm.Reading("wz-lost", f"wz lost {len(wz['lost'])} repetition(s) ({wz['lost'][0]})")
                continue
            ws, rs = held_values(wz["figures"], metric), held_values(ref["figures"], metric)
            # A reference that lost every repetition speaks for the row only beside a wz that was
            # measured: a row the table says the reference loses would otherwise pass with no wz figure.
            if not ref["figures"] and ref["lost"] and len(ws) >= pm.MIN_REPS:
                out[key] = pm.Reading("reference-lost",
                                      f"the reference lost every repetition ({ref['lost'][0]})")
                continue
            if len(ws) < pm.MIN_REPS or len(rs) < pm.MIN_REPS:
                invalid = wz["invalid"] + ref["invalid"]
                said = f"; {len(invalid)} repetition(s) the emulator did not carry ({invalid[0]})" if invalid else ""
                out[key] = pm.Reading("too-few", f"{len(ws)} repetition(s) of wz and {len(rs)} of the reference "
                                                 f"gave {metric}, and an interval needs {pm.MIN_REPS} of each"
                                                 f"{said}")
                continue
            point, lo, hi = cost_ratio(metric, ws, rs)
            out[key] = pm.Reading("ratio", point=point, lo=lo, hi=hi, verdict=pm.verdict_of(lo, hi))
    for threads in sorted({key[0] for key in groups}):
        found = image_reading(cells, threads)
        if found is not None:
            out[row_key(machine, threads, IMAGE, IMAGE_SIZE, "ram_bytes")] = found
    return out


def image_reading(cells: list[dict], threads: str) -> pm.Reading | None:
    """The image row of one threading arm (THE RAM): W over P of the largest ram_bytes of each repetition
    in which an arm measured every cell the run has on that threading arm, so the two arms' worst cells
    are over the same cells. A cell wz lost fails the row, as it fails its own; None when an arm ran no
    cell of it."""
    mine = [c for c in cells if c["threads"] == threads and c["workload"] in GATED and c["workload"] != HOLD]
    wanted = {(c["workload"], c["size"]) for c in mine}
    worst: dict[str, list[float]] = {}
    lost: dict[str, list[str]] = {}
    for arm in ARMS:
        runs = [c for c in mine if c["arm"] == arm]
        if not runs:
            return None
        lost[arm] = [f"r{c['rep']} {c['workload']} {c['size']} B: {c.get('why', 'no reason given')}"
                     for c in runs if c["status"] == "lost"]
        reps: dict[int, dict[tuple, object]] = {}
        for c in runs:
            if c["status"] == "measured":
                reps.setdefault(c["rep"], {})[(c["workload"], c["size"])] = c["figures"].get("ram_bytes")
        worst[arm] = []
        for got in reps.values():
            values = list(got.values())
            if set(got) == wanted and all(isinstance(v, (int, float)) and not isinstance(v, bool) and v > 0
                                          for v in values):
                worst[arm].append(float(max(values)))
    if lost["W"]:
        return pm.Reading("wz-lost", f"wz lost {len(lost['W'])} cell(s) of the image ({lost['W'][0]})")
    if not worst["P"] and lost["P"]:
        return pm.Reading("reference-lost", f"the reference lost a cell of every repetition ({lost['P'][0]})")
    ws, rs = worst["W"], worst["P"]
    if len(ws) < pm.MIN_REPS or len(rs) < pm.MIN_REPS:
        return pm.Reading("too-few", f"{len(ws)} repetition(s) of wz and {len(rs)} of the reference ran every "
                                     f"cell of the image with its RAM known (the run's record of its images' "
                                     f"static RAM, or --images), and an interval needs {pm.MIN_REPS} of each")
    point, lo, hi = cost_ratio("ram_bytes", ws, rs)
    return pm.Reading("ratio", point=point, lo=lo, hi=hi, verdict=pm.verdict_of(lo, hi))


def key_error(key: str, machine: str) -> str | None:
    parts = key.split("/")
    if len(parts) != 5:
        return "the key is not <machine>/<threads>/<workload>/<size>/<figure>"
    on, threads, workload, size, metric = parts
    if on != machine:
        return f"the key is of the machine {on}, and the table's platform is {machine}"
    if threads not in THREADS:
        return f"the threading arm is one of {', '.join(THREADS)}"
    if workload == IMAGE:
        if size != IMAGE_SIZE:
            return f"an image row's size is {IMAGE_SIZE}, its worst cell"
        if metric not in IMAGE_GATED:
            return f"the figure of an image row is one of {', '.join(IMAGE_GATED)}"
        return None
    if workload not in WORKLOADS:
        return f"the workload is one of {', '.join(WORKLOADS)}, or {IMAGE}"
    if not size.isdigit():
        return "the size is a number of bytes"
    if metric not in GATED[workload]:
        return f"the figure is one the gate holds of {workload}: {', '.join(GATED[workload])}"
    return None


#: The register item a row of this table that is not a WIN is filed under (decision D5 of
#: docs/upstream-parity.md): the gate writes it into each ratchet it prints, and a ratchet that names
#: none is refused.
DEBT_DEFAULT = "debt-mcu-speed-behind-pico"
DEBT_ID = re.compile(r"debt-[a-z0-9][a-z0-9-]*")


def entry_error(row: object) -> str | None:
    """Why one row of a table is malformed, or None: `{"held": <a row of perf_matrix's four shapes>,
    "debt": <a debt id or null>}`, and a held row that is not a WIN names its debt."""
    if not isinstance(row, dict) or set(row) != {"held", "debt"}:
        return 'a row is {"held": ..., "debt": ...} and nothing else'
    held, debt = row["held"], row["debt"]
    error = pm.row_error(held)
    if error:
        return error
    if debt is not None and not (isinstance(debt, str) and DEBT_ID.fullmatch(debt)):
        return "a row's debt is debt-<id> of the store's inventory, or null"
    if isinstance(held, dict) and not held.get("locked") and debt is None:
        return f"a row that is not locked names its debt ({DEBT_DEFAULT}, or the item it is filed under)"
    return None


def held_rows(rows: dict) -> dict:
    """What the judge reads of a table's rows: each key's held row."""
    return {key: row["held"] for key, row in rows.items()}


def parse_table(text: str) -> tuple[dict, float, dict]:
    """The rows, the tolerance and the platform of a table."""
    try:
        doc = json.loads(text, object_pairs_hook=pm.refuse_duplicates)
    except ValueError as error:
        raise pm.Refused(f"not JSON: {error}") from None
    if not isinstance(doc, dict) or doc.get("schema") != TABLE_SCHEMA:
        raise pm.Refused(f"the schema is not {TABLE_SCHEMA}")
    if doc.get("pair") != PAIR:
        raise pm.Refused(f"the table is of the pair {doc.get('pair')}, and this gate judges {PAIR}")
    platform = doc.get("platform")
    shift = platform.get("icount_shift") if isinstance(platform, dict) else None
    if (not isinstance(platform, dict) or platform.get("board") not in BOARDS or isinstance(shift, bool)
            or not isinstance(shift, int) or platform != platform_of(platform["board"], shift)):
        raise pm.Refused(f"`platform` is the board, QEMU machine, QEMU core and -icount shift of one of "
                         f"{', '.join(BOARDS)}, as a run records them")
    tolerance = doc.get("tolerance")
    if isinstance(tolerance, bool) or not isinstance(tolerance, (int, float)) or not 0 <= tolerance < 1:
        raise pm.Refused("`tolerance` is a number from 0 up to, not including, 1")
    rows = doc.get("rows")
    if not isinstance(rows, dict):
        raise pm.Refused("`rows` is an object of row keys")
    machine = platform["qemu_machine"]
    for key, value in rows.items():
        error = key_error(key, machine) or entry_error(value)
        if error:
            raise pm.Refused(f"{key}: {error}")
    return rows, float(tolerance), platform


def load_table(path: pathlib.Path) -> tuple[dict, float, dict]:
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as error:
        raise pm.Refused(f"{path} cannot be read: {error}") from None
    try:
        return parse_table(text)
    except pm.Refused as why:
        raise pm.Refused(f"{path}: {why}") from None


def run_statics(doc: dict, images: pathlib.Path | None) -> dict[str, int]:
    """The static RAM of a run's images by image_name: its record's, or read from `images` for a run
    that recorded none; images that differ from what the run recorded are refused."""
    recorded = doc.get("record", {}).get("static_ram_bytes")
    if recorded is not None and not (isinstance(recorded, dict) and all(
            isinstance(v, int) and not isinstance(v, bool) and v >= 0 for v in recorded.values())):
        raise pm.Refused("the run's `static_ram_bytes` is an object of image names and byte counts")
    if images is None:
        return dict(recorded or {})
    given = {}
    for name in sorted({image_name(c["arm"], c["threads"], c["workload"]) for c in doc["cells"]}):
        path = images / f"{name}.elf"
        try:
            given[name] = image_static_ram(path)
        except (OSError, ValueError) as why:
            raise pm.Refused(f"{path}: {why}") from None
    differ = sorted(name for name in given if (recorded or {}).get(name, given[name]) != given[name])
    if differ:
        raise pm.Refused(f"the run recorded the static RAM of {', '.join(differ)}, and {images} holds other "
                         f"images of them: give the images the run ran")
    return given


def gate(doc: dict, table: pathlib.Path, images: pathlib.Path | None = None) -> str:
    """Judge a run's cells against the table's rows: the outcome, printed with its rows, edits and debts."""
    if not isinstance(doc, dict) or doc.get("schema") != SCHEMA:
        raise pm.Refused(f"the result is not of schema {SCHEMA}")
    if doc.get("record", {}).get("trace"):
        raise pm.Refused(f"the run was traced ({doc['record']['trace']}): QEMU's logging changed how fast the "
                         "guest ran against the host, so its cells are read with mcu_profile.py, not gated")
    rows, tolerance, platform = load_table(table)
    ran_on = doc.get("record", {}).get("platform")
    if ran_on != platform:
        raise pm.Refused(f"the run was made on {json.dumps(ran_on)}, and {table} holds rows read on "
                         f"{json.dumps(platform)}: judge it against a table of its own platform")
    statics = run_statics(doc, images)
    cells = with_ram(doc["cells"], statics)
    judged = pm.judge(readings(cells, platform["qemu_machine"]), held_rows(rows), tolerance)
    outcome = pm.print_pair(f"{PAIR} on {platform['board']}", str(table), tolerance, judged)
    for line in image_lines(cells, statics):
        print(f"mcu-speed-gate: {line}", flush=True)
    edits = {j.key: j.edit for j in judged if j.edit is not None}
    if edits:
        print("mcu-speed-gate: the same rows in this table's shape, each with its debt:", flush=True)
        for key, held in edits.items():
            debt = rows.get(key, {}).get("debt") or (None if held.get("locked") else DEBT_DEFAULT)
            print(f"  {json.dumps(key)}: {json.dumps({'held': held, 'debt': debt})},", flush=True)
    return outcome


def cmd_gate(result: pathlib.Path, table: pathlib.Path, images: pathlib.Path | None = None) -> int:
    try:
        doc = json.loads(result.read_text(encoding="utf-8"))
        outcome = gate(doc, table, images)
    except (OSError, ValueError, KeyError, TypeError, AttributeError, pm.Refused) as why:
        print(f"mcu-speed-gate: refused: {why}", file=sys.stderr, flush=True)
        return 2
    return pm.exit_status([outcome])


def check_table(path: pathlib.Path) -> int:
    """The committed table's shape, and its rows exactly the population of the default matrix."""
    try:
        rows, tolerance, platform = load_table(path)
    except pm.Refused as why:
        print(f"mcu-speed-gate table: refused: {why}", file=sys.stderr)
        return 2
    wanted = set(population(platform["qemu_machine"]))
    missing = sorted(wanted - set(rows))
    extra = sorted(set(rows) - wanted)
    for key in missing:
        print(f"  mcu-speed-gate table FAIL: no row for {key}, a cell of the default matrix", file=sys.stderr)
    for key in extra:
        print(f"  mcu-speed-gate table FAIL: the row {key} is no cell of the default matrix", file=sys.stderr)
    if missing or extra:
        return 1
    filled = sum(row["held"] is not None for row in rows.values())
    print(f"  mcu-speed-gate table: {len(rows)} row(s), the population of the default matrix on "
          f"{platform['board']}; {filled} filled, {len(rows) - filled} not yet (tolerance {tolerance})")
    return 0


# -- the selftest --------------------------------------------------------------------------------------------

def _console(workload: str, result: str, memory: str = "stack_used=9000 heap_peak=4000 heap_size=262144") -> str:
    return ("*** Booting Zephyr OS ***\r\nMCU-SPEED BOOT arm=W threads=st\r\n"
            f"MCU-SPEED READY workload={workload} size=64\r\n"
            f"MCU-SPEED RESULT workload={workload} size=64 {result}\r\n"
            "MCU-SPEED STACK thread=main used=3000 size=16384\r\n"
            f"MCU-SPEED MEMORY {memory}\r\nMCU-SPEED DONE\r\n")


def _cells(wz: list[float], ref: list[float], workload: str = "put", lost: str = "",
           invalid: str = "") -> list[dict]:
    """Synthetic cells of one threading arm, workload and size: every held figure of a repetition takes
    the repetition's value, so a row's ratio is the two lists'."""
    out = []
    for arm, values in (("W", wz), ("P", ref)):
        for rep, value in enumerate(values, 1):
            cell = {"arm": arm, "threads": "st", "workload": workload, "size": 64, "rep": rep}
            if arm == lost:
                cell.update(status="lost", why="the image failed: open")
            elif arm == invalid:
                cell.update(status="invalid", why="the emulator measured itself")
            else:
                cell.update(status="measured", figures={m: value for m in GATED[workload]})
            out.append(cell)
    return out


def _elf(sections: list[tuple[str, int, int, int]]) -> bytes:
    """A little-endian ELF32 of section headers only: each (name, flags, size, type), and its names."""
    names = b"\0" + b"".join(name.encode("ascii") + b"\0" for name, _, _, _ in sections) + b".shstrtab\0"
    shoff = 52 + len(names)
    headers = [bytes(40)]
    at = 1
    for name, flags, size, kind in sections:
        headers.append(struct.pack("<10I", at, kind, flags, 0x20000000, 0, size, 0, 0, 4, 0))
        at += len(name) + 1
    headers.append(struct.pack("<10I", at, 3, 0, 0, 52, len(names), 0, 0, 1, 0))
    head = b"\x7fELF\x01\x01\x01" + bytes(9) + struct.pack("<HHIIIIIHHHHHH", 2, 40, 1, 0, 0, shoff, 0, 52, 32, 0,
                                                            40, len(headers), len(headers) - 1)
    return head + names + b"".join(headers)


def _raises(call) -> Exception | None:
    try:
        call()
    except Exception as why:  # noqa: BLE001  -- the selftest reads what a refusal says
        return why
    return None


def cmd_selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  mcu-speed selftest FAIL: {name}", file=sys.stderr)

    def lost(call) -> str:
        try:
            call()
        except Lost as why:
            return str(why)
        return ""

    def refused(call) -> str:
        try:
            call()
        except pm.Refused as why:
            return str(why)
        return ""

    # The console.
    put = _console("put", "sent=1000 failed=0 loop_cycles=2500000 busy_cycles=1250000 hz=25000000")
    result = result_of(put, "put")
    expect("a result line is read through the emulator's carriage returns",
           result is not None and result["busy_cycles"] == 1250000 and result["hz"] == 25000000)
    expect("a result of another workload is not read", result_of(put, "rtt") is None)
    expect("a result line missing a key is no result",
           result_of("MCU-SPEED RESULT workload=put size=64 sent=1\n", "put") is None)
    expect("the memory line is read", (memory_of(put) or {}).get("stack_used") == 9000)
    expect("a stack line is read", stacks_of(put) == [{"thread": "main", "used": 3000, "size": 16384}])
    expect("a failure says why", failure_of("MCU-SPEED FAIL why=open\n") == "open")
    net_line = ("MCU-SPEED NET bytes_received=10 ipv4_recv=5 ipv4_drop=1 udp_recv=4 udp_drop=2 processing_error=0 "
                "ipv4_sent=7 udp_sent=6\r\n")
    net = net_of(net_line)
    expect("the network line is read, what the stack sent with what it took",
           net is not None and net["udp_recv"] == 4 and net["udp_drop"] == 2 and net["udp_sent"] == 6)
    expect("a network line without the stack's sending counts is no network line",
           net_of("MCU-SPEED NET bytes_received=10 ipv4_recv=5 ipv4_drop=1 udp_recv=4 udp_drop=2 "
                  "processing_error=0\n") is None)
    expect("a lost cell says what the network refused and dropped",
           network_note(3, net) == "; the emulator's network could not hand the guest 3 frame(s); the guest's "
                                   "stack took 4 UDP datagram(s) and dropped 2 (1 at IPv4)")
    expect("a cell whose network did nothing of note says nothing", network_note(0, None) == "")
    expect("a line that only begins like the tag is not the image's",
           tagged("MCU-SPEEDY RESULT x=1\n", "RESULT") == [])
    expect("the probe's total is read",
           probe_total("perf_probe sub received=1 bytes=2 window_ns=3\n"
                       "perf_probe sub total=900 last_growth_ns=1 peers=1\n") == 900)

    # The layers: the kernel's drops at a process's sockets, the dump of the guest's link, the pacer's count.
    udp_table = ("  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout "
                 "inode ref pointer drops\n"
                 "  1: 0100007F:1D27 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 4242 2 "
                 "0000000000000000 17\n"
                 "  2: 00000000:9C40 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 9999 2 "
                 "0000000000000000 5\n")
    expect("the drops of a process's sockets are the last column of their rows",
           udp_drops_of(udp_table, {"4242"}) == 17 and udp_drops_of(udp_table, {"4242", "9999"}) == 22)
    expect("a socket the process does not hold is not counted", udp_drops_of(udp_table, {"1"}) == 0)
    guest_mac = bytes.fromhex(GUEST_MAC.replace(":", ""))
    host_mac = bytes.fromhex("525400123502")

    def eth(dst: bytes, src: bytes, flags: int, sport: int, dport: int, first: int | None,
            kind: bytes = b"\x08\x00") -> bytes:
        body = sport.to_bytes(2, "big") + dport.to_bytes(2, "big") + b"\x00\x10\x00\x00"
        body += b"" if first is None else bytes([first])
        ip = (bytes([0x45, 0]) + (20 + len(body)).to_bytes(2, "big") + b"\x00\x01" + flags.to_bytes(2, "big")
              + bytes([64, 17, 0, 0, 10, 0, 2, 2, 10, 0, 2, 15]))
        return dst + src + kind + ip + body

    frames = [eth(guest_mac, host_mac, 0, 7447, 40000, 0x25),  # a reliable frame
              eth(guest_mac, host_mac, 0x2000, 7447, 40000, 0x66),  # a fragment, more to come, split by IPv4
              eth(guest_mac, host_mac, 0x00B9, 0, 0, None),  # the datagram's second IPv4 fragment
              eth(guest_mac, host_mac, 0, 7447, 40000, 0x26),  # a chain's last fragment
              eth(guest_mac, host_mac, 0, 7447, 40000, 0x04),  # a keep-alive
              eth(host_mac, guest_mac, 0, 40000, 7447, 0x25),  # the guest's own datagram to the router
              eth(guest_mac, host_mac, 0, 53, 40000, 0x00),  # another sender's datagram
              eth(guest_mac, host_mac, 0, 7447, 40000, 0x25, kind=b"\x08\x06")]  # no IPv4
    capture = struct.pack("<IHHiIII", 0xA1B2C3D4, 2, 4, 0, 0, WIRE_SNAPLEN, 1)
    for one in frames:
        capture += struct.pack("<IIII", 0, 0, len(one), len(one)) + one
    wire = wire_of(capture, 7447)
    expect("the dump counts the IPv4 frames to the guest, fragments and other senders' included",
           wire is not None and wire["in_ipv4"] == 6)
    expect("a datagram of the router's is counted once, at its first fragment",
           wire is not None and wire["in_datagrams"] == 4 and wire["in_split"] == 1)
    expect("each batch is read by what it begins with",
           wire is not None and (wire["in_frames"], wire["in_fragments"], wire["in_fragments_last"],
                                 wire["in_keepalives"], wire["in_other"]) == (1, 2, 1, 1, 0))
    expect("what the guest sent the router is counted apart", wire is not None and wire["out_datagrams"] == 1)
    expect("a file that is no Ethernet pcap gives no count",
           wire_of(b"\x00" * 40, 7447) is None
           and wire_of(capture[:20] + struct.pack("<I", 101) + capture[24:], 7447) is None)
    pacer_text = "paced_pub sent=2500 failed=0 elapsed_s=2.500 late_slots=0 stopped_by=signal\n"
    expect("the pacer's count is its last line's", pacer_sent(pacer_text) == 2500 and pacer_sent("") is None)
    sub_layers = _console("sub", "received=500 bytes=4000 window_cycles=50000000 busy_cycles=25000000 "
                                 "hz=25000000 total=2400") + net_line
    layers = layers_of("sub", sub_layers, pacer_text, wire, 3, 0, 5, 1)
    expect("a receiving cell's layers run from the pacer to the image's samples",
           (layers["pacer_sent"], layers["router_dropped"], layers["router_lease_expired"], layers["slirp_dropped"],
            layers["wire_in_frames"], layers["card_refused"], layers["guest_udp_recv"], layers["samples"])
           == (2500, 5, 1, 0, 1, 3, 4, 2400))
    # The wire holds six IPv4 frames, one datagram of them split in two; the stack counted five at IPv4.
    expect("the guest's link lost the frames the card took and its stack did not, a broken reassembly with them",
           layers_of("sub", sub_layers, pacer_text, wire, 0, 0, 0, 0)["guest_link_lost"] == 6 + 1 - 5
           and layers_of("sub", sub_layers.replace("ipv4_recv=5", "ipv4_recv=7"), pacer_text, wire, 0, 0, 0,
                         0)["guest_link_lost"] == 0
           and layers_of("sub", sub_layers, pacer_text, None, 0, 0, 0, 0)["guest_link_lost"] is None
           and layers_of("sub", "", pacer_text, wire, 0, 0, 0, 0)["guest_link_lost"] is None)
    l2_layers = layers_of("sub", sub_layers.replace("processing_error=0", "processing_error=1"), pacer_text, wire,
                          0, 0, 0, 0)
    expect("a frame the guest's Ethernet layer discarded is its own layer and not the driver's",
           l2_layers["guest_l2_dropped"] == 1 and l2_layers["guest_link_lost"] == 1)
    # The probe of a put cell: 800 samples before the end marker, five more of the next loop's after it.
    put_probe = ("perf_probe sub end pub_sent=1000 received_before_end=800\n"
                 "perf_probe sub total=805 last_growth_ns=1 peers=1\n")
    expect("what a put loop delivered is the probe's count at the end marker",
           delivered_of(put_probe) == 800
           and delivered_of("perf_probe sub total=805 last_growth_ns=1 peers=1\n") is None
           and delivered_of("perf_probe sub end pub_sent=1000 received_before_end=x\n") is None)
    with tempfile.TemporaryDirectory() as listed:
        one, two = pathlib.Path(listed) / "one", pathlib.Path(listed) / "two"
        one.write_text("/ws/modules/b\n/ws/modules/a\n", encoding="utf-8")
        two.write_text("/ws/modules/a\n/ws/modules/b\n\n", encoding="utf-8")
        expect("two runs built with one module set have one digest, whatever the order",
               modules_record(one) == modules_record(two) and modules_record(one)["count"] == 2)
        two.write_text("/ws/modules/a\n", encoding="utf-8")
        expect("and another set another digest; no listing is not recorded",
               modules_record(one)["digest"] != modules_record(two)["digest"]
               and modules_record(None) == "not recorded" and modules_record(one.with_name("x")) == "not recorded")
    layers = layers_of("put", put, put_probe, None, 0, None, None, None)
    expect("a put cell's layers run from the image's puts to the probe's count, unread layers unknown",
           layers["puts"] == 1000 and layers["probe_received"] == 800 and layers["probe_total"] == 805
           and layers["wire_out_datagrams"] is None and layers["guest_udp_sent"] is None
           and layers["guest_link_lost"] is None)
    expect("the layers are said in the order of the path, an unread one as a question mark",
           layers_line({"samples": 5, "pacer_sent": None, "puts": 2}) == "puts=2 pacer_sent=? samples=5")
    expect("a lost cell carries the layers it counted", Invalid("x", {"puts": 1}).layers == {"puts": 1}
           and Lost("x").layers is None)

    # The figures: 1,250,000 cycles of a 25 MHz counter are 50 ms, 50,000,000 instructions at shift 0.
    figs = cell_figures("put", put, put_probe, 0)
    expect("instructions per put are the busy cycles at one instruction a nanosecond",
           math.isclose(figs["instr_per_put"], 50000.0))
    expect("a shift of 1 halves the instructions",
           math.isclose(cell_figures("put", put, "", 1)["instr_per_put"], 25000.0))
    with_threads = put.replace("busy_cycles=1250000", "busy_cycles=1250000 thread_cycles=400000")
    expect("the threads' count beside the awake cycles is read, and the figures are the awake cycles'",
           cell_figures("put", with_threads, put_probe, 0) == figs)
    expect("puts a second are over the loop's cycles", math.isclose(figs["put_msgs_per_s"], 10000.0))
    expect("the share the probe got is read", math.isclose(figs["delivered_share"], 0.8))
    expect("a probe that printed no total leaves the share unknown",
           cell_figures("put", put, "", 0)["delivered_share"] is None)
    expect("a probe that no end marker reached leaves the share unknown, whatever it counted when stopped",
           cell_figures("put", put, "perf_probe sub total=1000 last_growth_ns=1 peers=1\n", 0)["delivered_share"]
           is None)
    expect("the stack and heap are the memory line's",
           figs["stack_bytes"] == 9000 and figs["heap_peak_bytes"] == 4000)
    sub = _console("sub", "received=500 bytes=32000 window_cycles=50000000 busy_cycles=25000000 hz=25000000")
    figs = cell_figures("sub", sub, "", 0)
    expect("instructions per sample", math.isclose(figs["instr_per_sample"], 2000000.0))
    expect("samples a second over the window", math.isclose(figs["sub_msgs_per_s"], 250.0))
    expect("samples a second of busy time are the core's capacity",
           math.isclose(figs["sub_msgs_per_busy_s"], 500.0))
    expect("a fragmenting cell is read from the image's sub lines, as a sub cell is",
           cell_figures("frag-rel", sub, "", 0) == figs and cell_figures("frag-be", sub, "", 0) == figs)
    rtt = _console("rtt", "round_trips=100 lost=0 attempts=100 p50_cycles=2500 p90_cycles=5000 p99_cycles=25000 "
                          "min_cycles=2000 max_cycles=30000 mean_cycles=3000 busy_cycles=250000 busy_p50_cycles=500 "
                          "busy_p90_cycles=600 busy_p99_cycles=900 hz=25000000")
    figs = cell_figures("rtt", rtt, "", 0)
    expect("a percentile is microseconds",
           math.isclose(figs["rtt_p50_us"], 100.0) and math.isclose(figs["rtt_p99_us"], 1000.0))
    expect("instructions per round trip are over every attempt", math.isclose(figs["instr_per_rtt"], 100000.0))
    expect("a round trip's percentiles of instructions are its busy cycles at one instruction a nanosecond",
           math.isclose(figs["rtt_p50_instr"], 20000.0) and math.isclose(figs["rtt_p90_instr"], 24000.0)
           and math.isclose(figs["rtt_p99_instr"], 36000.0))
    expect("a round trip is held by its median instructions, its 99th percentile and microseconds read",
           "rtt_p50_instr" in GATED["rtt"]
           and not {"rtt_p99_instr", "rtt_p50_us", "rtt_p99_us"} & set(GATED["rtt"]))
    expect("an image that says no busy percentiles gives no result",
           "no result" in lost(lambda: cell_figures("rtt", rtt.replace(" busy_p99_cycles=900", ""), "", 0)))
    expect("a failed image is lost with its reason",
           "open" in lost(lambda: cell_figures("put", "MCU-SPEED FAIL why=open\n", "", 0)))
    expect("a console with no result is lost",
           "no result" in lost(lambda: cell_figures("put", "MCU-SPEED BOOT\n", "", 0)))
    expect("a put loop with nothing sent is lost", "no put" in lost(lambda: cell_figures(
        "put", _console("put", "sent=0 failed=5 loop_cycles=10 busy_cycles=10 hz=25000000"), "", 0)))
    expect("a window that delivered nothing is lost", "nothing" in lost(lambda: cell_figures(
        "sub", _console("sub", "received=0 bytes=0 window_cycles=10 busy_cycles=10 hz=25000000"), "", 0)))
    expect("a run that lost over a tenth of its round trips is lost", "were lost" in lost(lambda: cell_figures(
        "rtt", _console("rtt", "round_trips=80 lost=20 attempts=100 p50_cycles=1 p90_cycles=1 p99_cycles=1 "
                               "min_cycles=1 max_cycles=1 mean_cycles=1 busy_cycles=1 busy_p50_cycles=1 "
                               "busy_p90_cycles=1 busy_p99_cycles=1 hz=25000000"), "", 0)))
    expect("a console with no memory line is lost", "memory" in lost(lambda: cell_figures(
        "put", put.replace("MCU-SPEED MEMORY", "MCU-SPEED SOMETHING"), "", 0)))

    # The command lines of a cell.
    plan = Plan(qemu="qemu-system-arm", board=DEFAULT_BOARD, peer="/p", pacer="/q", offer_rate=1000,
                offer_bytes=128000, endpoint="tcp/127.0.0.1:2",
                locator="udp/10.0.2.2:1", shift=0, puts=2000, window_ms=2000, warmup_ms=500, round_trips=500,
                warmup_round_trips=50, timeout_ms=200)
    argv = qemu_argv(plan, pathlib.Path("/i.elf"), cell_args(plan, "rtt", 64))
    expect("QEMU runs the board's machine and core", argv[1:5] == ["-machine", "mps2-an385", "-cpu", "cortex-m3"])
    expect("the guest's user network is named, and no dump is asked of a cell given no file",
           argv[argv.index("-nic") + 1] == f"user,id={WIRE_NETDEV},model=lan9118,mac={GUEST_MAC}"
           and "-object" not in argv)
    dumped = qemu_argv(plan, pathlib.Path("/i.elf"), cell_args(plan, "rtt", 64), pathlib.Path("/r/a,b.pcap"))
    expect("a cell's dump is a filter on the guest's user network, a comma of its file written twice",
           dumped[dumped.index("-object") + 1]
           == f"filter-dump,id=wire-dump,netdev={WIRE_NETDEV},file=/r/a,,b.pcap,maxlen={WIRE_SNAPLEN}")
    expect("the router's port is the image's locator's", router_port(plan) == 1)
    expect("QEMU counts instructions and sleeps in real time",
           argv[argv.index("-icount") + 1] == "shift=0,align=off,sleep=on")
    expect("the cell is the image's command line", argv[argv.index("-semihosting-config") + 1] ==
           "enable=on,target=native,arg=mcu-speed,arg=udp/10.0.2.2:1,arg=rtt,arg=64,arg=500,arg=50,arg=200")
    expect("an untraced cell logs nothing", "-d" not in argv and "-D" not in argv and argv[-2] == "-kernel")
    traced_argv = qemu_argv(Plan(**{**plan.__dict__, "trace": "exec"}), pathlib.Path("/i.elf"),
                            cell_args(plan, "rtt", 64), log=pathlib.Path("/r/c.qemu-trace"))
    expect("a traced cell logs every block it runs, before its image",
           traced_argv[-6:] == ["-d", "in_asm,exec,nochain", "-D", "/r/c.qemu-trace", "-kernel", "/i.elf"])
    # A traced cell is read only where the guest's network took every frame the host sent it.
    net = {"bytes_received": 1, "ipv4_recv": 1, "ipv4_drop": 0, "udp_recv": 1, "udp_drop": 0, "processing_error": 3}
    expect("a traced cell whose guest's network refused frames is invalid",
           "3 frame" in (traced_cell_error("exec", net) or ""))
    expect("an untraced cell is judged as before", traced_cell_error("", net) is None)
    expect("a traced cell whose network refused nothing is read",
           traced_cell_error("alloc", dict(net, processing_error=0)) is None)
    expect("a traced cell with no network line is invalid", traced_cell_error("exec", None) is not None)
    expect("a traced run is offered the traced rate unless it states one",
           offer_rate_of(0, "exec") == TRACED_OFFER_RATE and offer_rate_of(300, "exec") == 300)
    expect("an untraced run is offered the matrix's rate unless it states one",
           offer_rate_of(0, "") == OFFER_RATE and offer_rate_of(300, "") == 300)
    expect("a put cell carries its puts", cell_args(plan, "put", 8)[4:] == ["2000", "0", "0"])
    expect("a sub cell carries its window and warm-up", cell_args(plan, "sub", 8)[4:] == ["2000", "500", "0"])
    expect("the hold cell runs the image's sub workload at the fragmenting size, holding the promise first",
           cell_args(plan, HOLD, FRAG_SIZE)[2:] == ["sub", str(FRAG_SIZE), "2000", "500", "1"]
           and sizes_of(HOLD, DEFAULT_SIZES) == (FRAG_SIZE,) and image_workload(HOLD) == "sub")
    expect("the hold cell's pacer publishes reliable", "-u" not in probe_argv(plan, "pub", FRAG_SIZE,
                                                                          FRAG_WORKLOADS.get(HOLD) == "best-effort"))
    expect("a fragmenting cell runs the image's sub workload at its size",
           cell_args(plan, "frag-be", FRAG_SIZE)[2:] == ["sub", str(FRAG_SIZE), "2000", "500", "0"])
    expect("the best-effort cell's pacer publishes best effort, and every other publishes reliable",
           probe_argv(plan, "pub", FRAG_SIZE, True)[-1] == "-u" and "-u" not in probe_argv(plan, "pub", FRAG_SIZE))
    expect("the pacer says what it sent when the run stops it", "-x" in probe_argv(plan, "pub", 8))
    expect("a fragmenting size is offered the bytes a second of the small sizes",
           offered_rate(plan, FRAG_SIZE) == 128000 // (FRAG_SIZE + WIRE_OVERHEAD) == 40)
    expect("the fragmenting size is past the batch and within the largest rejoined message",
           2048 < FRAG_SIZE <= 4096 - 1024)
    pacer = probe_argv(plan, "pub", 64)
    expect("the sub cell's publisher is the pacer, at the offered rate, on the probe's key",
           pacer[0] == "/q" and pacer[pacer.index("-r") + 1] == "1000" and pacer[pacer.index("-k") + 1] == "perf/thr")
    expect("the small sizes are offered the whole rate",
           offered_rate(plan, 8) == 1000 and offered_rate(plan, 64) == 1000)
    expect("a large size is offered the small sizes' bytes a second, not their count",
           offered_rate(plan, 1024) == 128000 // (1024 + WIRE_OVERHEAD) == 117)
    pacer = probe_argv(plan, "pub", 1024)
    expect("the pacer is given the rate of its size", pacer[pacer.index("-r") + 1] == "117")
    expect("a size larger than the byte budget is still offered a sample a second",
           offered_rate(plan, 1 << 20) == 1)
    expect("the probe is a peer of the router",
           probe_argv(plan, "pong", 64)[2:6] == ["-m", "peer", "-e", "tcp/127.0.0.1:2"])

    # The readings.
    found = readings(_cells([1.0, 1.0, 1.0], [2.0, 2.0, 2.0]), "m")
    expect("a figure better lower and smaller in wz is a WIN", found["m/st/put/64/instr_per_put"].verdict == "WIN")
    expect("a rate better higher and smaller in wz is a LOSS",
           found["m/st/put/64/put_msgs_per_s"].verdict == "LOSS")
    found = readings(_cells([1.0, 1.0, 1.0], [1.0, 1.0, 1.0]), "m")
    expect("equal figures are a TIE", found["m/st/put/64/stack_bytes"].verdict == "TIE")
    found = readings(_cells([1.0, 1.0], [2.0, 2.0, 2.0]), "m")
    expect("two repetitions give no interval", found["m/st/put/64/instr_per_put"].state == "too-few")
    found = readings(_cells([1.0, 1.0, 1.0], [2.0, 2.0, 2.0], lost="W"), "m")
    expect("a repetition wz lost fails its rows", found["m/st/put/64/instr_per_put"].state == "wz-lost")
    found = readings(_cells([1.0, 1.0, 1.0], [2.0, 2.0, 2.0], lost="P"), "m")
    expect("a reference that lost every repetition says so",
           found["m/st/put/64/instr_per_put"].state == "reference-lost")
    found = readings(_cells([1.0, 1.0, 1.0], [2.0, 2.0, 2.0], invalid="W"), "m")
    row = found["m/st/put/64/instr_per_put"]
    expect("a repetition the emulator did not carry is no loss of wz but leaves its row unmeasured",
           row.state == "too-few" and "did not carry" in row.why)
    found = readings(_cells([1.0, 1.0, 1.0], [2.0, 2.0, 2.0], invalid="P"), "m")
    expect("a reference repetition the emulator did not carry leaves its row unmeasured",
           found["m/st/put/64/instr_per_put"].state == "too-few")
    expect("a cell the emulator did not carry is a kind of lost cell to its caller",
           issubclass(Invalid, Lost))
    found = readings(_cells([1.0, 1.0, 1.0], [2.0, 2.0, 2.0], lost="P", invalid="W"), "m")
    row = found["m/st/put/64/instr_per_put"]
    expect("a reference that lost every repetition does not stand for a wz the emulator never carried",
           row.state == "too-few" and "did not carry" in row.why)
    reference_lost = {"reference_lost": "the reference rejoins no message this size"}
    judged = pm.judge(readings(_cells([1.0, 1.0, 1.0], [2.0, 2.0, 2.0], lost="P", invalid="W"), "m"),
                      {"m/st/put/64/instr_per_put": reference_lost}, 0.05)
    expect("a row the reference loses is not passed while wz was not measured",
           [j.outcome for j in judged if j.key == "m/st/put/64/instr_per_put"] == ["NOT-MEASURED"])
    for frag in FRAG_WORKLOADS:
        cells = [dict(c, size=FRAG_SIZE) for c in _cells([1.0, 1.0, 1.0], [2.0, 2.0, 2.0], workload=frag)]
        for cell in cells:
            cell.pop("figures")
            cell.update(status="lost", why="the image failed: no_sample_arrived")
        key = f"m/st/{frag}/{FRAG_SIZE}/instr_per_sample"
        judged = pm.judge(readings(cells, "m"), {key: reference_lost}, 0.05)
        expect(f"a {frag} cell no arm received a sample in fails, whatever its row says",
               [j.outcome for j in judged if j.key == key] == ["FAIL"])
    found = readings(_cells([1.0, 1.0, 1.0], [2.0, 2.0, 2.0], workload="rtt"), "m")
    expect("a round-trip cell gives its held rows and its image's row",
           sorted(found) == sorted([row_key("m", "st", "rtt", 64, m) for m in GATED["rtt"]]
                                   + ["m/st/image/worst/ram_bytes"]))
    expect("an image whose static RAM no run recorded is not measured",
           found["m/st/image/worst/ram_bytes"].state == "too-few" and "--images" in found["m/st/image/worst/ram_bytes"].why)

    # The RAM. An image whose session moved from the kernel's heap into its own static storage reads a
    # heap near nothing and a RAM no smaller: the move is no gain, so the figure held is the RAM.
    moved = [{"arm": arm, "threads": "st", "workload": "put", "size": 64, "rep": rep, "status": "measured",
              "figures": {"heap_peak_bytes": heap, "ram_bytes": heap + static}}
             for arm, heap, static in (("W", 200.0, 87000.0), ("P", 28000.0, 19848.0)) for rep in (1, 2, 3)]
    found = readings(moved, "m")
    expect("the heap is read and not held: a reservation moved into static storage wins no row",
           "m/st/put/64/heap_peak_bytes" not in found)
    expect("the image's RAM, its statics and its heap, is held and reads the move as no gain",
           getattr(found.get("m/st/image/worst/ram_bytes"), "verdict", None) == "LOSS")

    # An image's static RAM, from a synthetic ELF32 of the sections a Zephyr image has.
    elf = _elf([("text", 0x6, 4000, 1), ("datas", 0x3, 892, 1), ("tbss", 0x403, 8, 8), ("bss", 0x3, 18084, 8),
                ("noinit", 0x3, 330944, 8), ("rodata", 0x2, 3768, 1)])
    expect("the static RAM is every allocated, writable section but thread-local templates and noinit",
           static_ram_of(elf) == {"datas": 892, "bss": 18084})
    expect("an image that is no ELF32 is refused", "ELF" in str(_raises(lambda: static_ram_of(b"\x7fELF\x02" + bytes(60)))))
    expect("section headers past the image's end are refused",
           "within" in str(_raises(lambda: static_ram_of(elf[:len(elf) - 10]))))
    cells = [{"arm": "W", "threads": "st", "workload": "put", "size": 8, "rep": 1, "status": "measured",
              "figures": {"heap_peak_bytes": 100.0}},
             {"arm": "W", "threads": "st", "workload": "put", "size": 8, "rep": 2, "status": "lost", "why": "open"},
             {"arm": "P", "threads": "mt", "workload": "put", "size": 8, "rep": 1, "status": "measured",
              "figures": {"heap_peak_bytes": 100.0}}]
    ram = with_ram(cells, {"W-st": 1000})
    expect("a measured cell's RAM is its image's static RAM and its heap's peak",
           ram[0]["figures"] == {"heap_peak_bytes": 100.0, "ram_bytes": 1100.0})
    expect("a lost cell, and a cell of an image whose static RAM is unknown, get no RAM",
           ram[1] == cells[1] and "ram_bytes" not in ram[2]["figures"])
    expect("the cells given are not changed", "ram_bytes" not in cells[0]["figures"])
    expect("arm W's hold cell runs the image of the preset's held values, and no other cell does",
           image_name("W", "mt", HOLD) == "W-mt-preset" and image_name("P", "mt", HOLD) == "P-mt"
           and {image_name("W", "st", w) for w in WORKLOADS if w != HOLD} == {"W-st"})
    held_cells = [{"arm": arm, "threads": "st", "workload": w, "size": FRAG_SIZE, "rep": 1, "status": "measured",
                   "figures": {"heap_peak_bytes": 10.0}} for arm in ARMS for w in ("frag-rel", HOLD)]
    statics = {"P-st": 100, "W-st": 200, "W-st-preset": 700}
    ram = with_ram(held_cells, statics)
    expect("each cell's RAM is that of the image it ran",
           [c["figures"]["ram_bytes"] for c in ram] == [110.0, 110.0, 210.0, 710.0])
    expect("every image's RAM is said, the preset's by what it is",
           image_lines(ram, statics) == ["image P-st: static RAM 100 B, at most 110 B with a cell's heap",
                                         "image W-st: static RAM 200 B, at most 210 B with a cell's heap",
                                         "image W-st-preset: static RAM 700 B, at most 710 B with a cell's heap "
                                         "(the pico preset's held values)"])
    expect("an image no cell ran is said by its static RAM alone",
           image_lines([], {"W-st-preset": 700}) == ["image W-st-preset: static RAM 700 B (the pico preset's held values)"])
    expect("a cell of an image whose static RAM is unknown gets no other image's",
           "ram_bytes" not in with_ram(held_cells, {"W-st": 200})[3]["figures"])

    def image_cells(wz: list[dict], ref: list[dict]) -> list[dict]:
        """Cells of the st image: per arm, a list of repetitions, each {(workload, size): ram or a reason}."""
        out = []
        for arm, reps in (("W", wz), ("P", ref)):
            for rep, got in enumerate(reps, 1):
                for (workload, size), value in got.items():
                    cell = {"arm": arm, "threads": "st", "workload": workload, "size": size, "rep": rep}
                    if isinstance(value, str):
                        cell.update(status="lost", why=value)
                    else:
                        cell.update(status="measured", figures={"ram_bytes": value})
                    out.append(cell)
        return out

    both = {("put", 8): 60000.0, ("frag-rel", FRAG_SIZE): 61000.0}
    small = {("put", 8): 20000.0, ("frag-rel", FRAG_SIZE): 30000.0}
    row = image_reading(image_cells([both] * 3, [small] * 3), "st")
    expect("an image row is W over P of each repetition's worst cell",
           row.state == "ratio" and math.isclose(row.point, 61000.0 / 30000.0) and row.verdict == "LOSS")
    row = image_reading(image_cells([both] * 3, [small, small, {("put", 8): 20000.0}]), "st")
    expect("a repetition that did not measure every cell of the image gives no worst cell",
           row.state == "too-few" and row.why.startswith("3 repetition(s) of wz and 2 of the reference"))
    row = image_reading(image_cells([both, both, {("put", 8): 60000.0, ("frag-rel", FRAG_SIZE): "open"}],
                                    [small] * 3), "st")
    expect("a cell of the image wz lost fails the image's row", row.state == "wz-lost" and "frag-rel" in row.why)
    expect("an image an arm ran no cell of has no row", image_reading(image_cells([both] * 3, []), "st") is None)
    held_too = [{**got, (HOLD, FRAG_SIZE): 99000.0} for got in [both] * 3]
    row = image_reading(image_cells(held_too, [small] * 3), "st")
    expect("the hold cell is no cell of the image's row",
           row.state == "ratio" and math.isclose(row.point, 61000.0 / 30000.0))
    found = readings(image_cells(held_too, [{**got, (HOLD, FRAG_SIZE): 90000.0} for got in [small] * 3]), "m")
    expect("the hold cell's RAM is held", math.isclose(found[f"m/st/{HOLD}/{FRAG_SIZE}/ram_bytes"].point, 1.1))
    with tempfile.TemporaryDirectory() as tmp:
        images = pathlib.Path(tmp)
        (images / "W-st.elf").write_bytes(elf)
        (images / "P-st.elf").write_bytes(elf)
        run_doc = {"record": {}, "cells": image_cells([both], [small])}
        expect("a run that recorded no static RAM is given its images'",
               run_statics(run_doc, images) == {"P-st": 18976, "W-st": 18976})
        expect("a run's recorded static RAM is read without images",
               run_statics({"record": {"static_ram_bytes": {"W-st": 5}}, "cells": []}, None) == {"W-st": 5})
        recorded = dict(run_doc, record={"static_ram_bytes": {"W-st": 23216, "P-st": 18976}})
        expect("images that are not the ones the run recorded are refused",
               "W-st" in refused(lambda: run_statics(recorded, images)))
        expect("a run's static RAM that is no table of counts is refused",
               "static_ram_bytes" in refused(lambda: run_statics({"record": {"static_ram_bytes": {"W-st": "1"}}},
                                                                 None)))
        expect("an image that cannot be read is refused",
               "M-st.elf" in refused(lambda: run_statics({"record": {}, "cells": [
                   {"arm": "M", "threads": "st", "workload": "put", "size": 8, "rep": 1, "status": "lost"}]}, images)))

    # A repetition the emulator did not carry is thrown away and the cell run again, within the spare
    # attempts its cell has; a repetition the stacks lost is a result and is not run again.
    def attempts_of(statuses: list[str], value: float):
        said = iter(statuses)

        def attempt(number: int) -> dict:
            status = next(said)
            if status == "measured":
                return {"status": status, "figures": {m: value for m in GATED["put"]}, "number": number}
            return {"status": status, "why": f"attempt {number}: the emulator measured itself"
                    if status == "invalid" else f"attempt {number}: the image failed"}
        return attempt

    cell, spare = retried(attempts_of(["invalid", "measured"], 1.0), INVALID_RETRIES)
    expect("a repetition the emulator did not carry is run again, and the attempt that was carried counts",
           cell["status"] == "measured" and cell["number"] == 2 and cell["attempts"] == 2
           and cell["invalid_attempts"] == ["attempt 1: the emulator measured itself"]
           and spare == INVALID_RETRIES - 1)
    cell, spare = retried(attempts_of(["lost"], 1.0), INVALID_RETRIES)
    expect("a repetition the stacks lost is not run again",
           cell["status"] == "lost" and cell["attempts"] == 1 and "invalid_attempts" not in cell
           and spare == INVALID_RETRIES)
    cell, spare = retried(attempts_of(["invalid"] * 3, 1.0), 2)
    expect("past the cell's spare attempts the repetition stays one the emulator did not carry",
           cell["status"] == "invalid" and cell["attempts"] == 3 and len(cell["invalid_attempts"]) == 2
           and spare == 0)
    key = "m/st/put/64/instr_per_put"
    spares = {"W": INVALID_RETRIES, "P": INVALID_RETRIES}
    cells = []
    for arm, value, plan_of in (("W", 1.0, {1: ["invalid", "measured"]}), ("P", 2.0, {})):
        for rep in (1, 2, 3):
            cell, spares[arm] = retried(attempts_of(plan_of.get(rep, ["measured"]), value), spares[arm])
            cells.append(dict(cell, arm=arm, threads="st", workload="put", size=64, rep=rep))
    # The row the gate prints to paste, from this run's reading, is the row the next run is judged by.
    filled = pm.fill_row(readings(cells, "m")[key])
    expect("a cell one repetition of which the emulator did not carry is measured three times of three",
           readings(cells, "m")[key].state == "ratio" and filled is not None
           and [j.outcome for j in pm.judge(readings(cells, "m"), {key: filled}, 0.05) if j.key == key] == ["PASS"])
    cells = []
    for arm, value in (("W", 1.0), ("P", 2.0)):
        spare = INVALID_RETRIES
        for rep in (1, 2, 3):
            cell, spare = retried(attempts_of(["invalid"] * (INVALID_RETRIES + 1) if arm == "P" and rep == 1
                                              else ["measured"], value), spare)
            cells.append(dict(cell, arm=arm, threads="st", workload="put", size=64, rep=rep))
    expect("a cell past its spare attempts is not measured, and not red",
           [j.outcome for j in pm.judge(readings(cells, "m"), {key: filled}, 0.05) if j.key == key]
           == ["NOT-MEASURED"])
    expect("the spare attempts of a cell are a stated number", isinstance(INVALID_RETRIES, int) and INVALID_RETRIES > 0)

    # The table.
    machine = BOARDS[DEFAULT_BOARD].machine
    expect("the default matrix is two threading arms, each workload at its sizes, and their figures",
           len(population(machine)) == len(THREADS) * (sum(len(sizes_of(w, DEFAULT_SIZES)) * len(GATED[w])
                                                            for w in WORKLOADS) + len(IMAGE_GATED)))
    expect("a fragmenting workload's rows are at its one size past the batch",
           f"{machine}/st/frag-be/{FRAG_SIZE}/stack_bytes" in population(machine)
           and f"{machine}/st/frag-be/8/stack_bytes" not in population(machine))
    expect("each threading arm has its image row, and no cell's heap is held",
           [k for k in population(machine) if "/image/" in k]
           == [f"{machine}/{t}/image/worst/ram_bytes" for t in THREADS]
           and not [k for k in population(machine) if k.endswith("/heap_peak_bytes")])

    def table_text(rows: dict, **head) -> str:
        doc = {"schema": TABLE_SCHEMA, "pair": PAIR, "platform": platform_of(DEFAULT_BOARD, 0),
               "tolerance": 0.05, "rows": rows}
        doc.update(head)
        return json.dumps(doc)

    rows_null = {key: {"held": None, "debt": None} for key in population(machine)}
    expect("a table of null rows is read", parse_table(table_text(rows_null))[0] == rows_null)
    expect("another schema is refused", "schema" in refused(lambda: parse_table(table_text({}, schema="x"))))
    expect("another pair is refused", "pair" in refused(lambda: parse_table(table_text({}, pair="W/X"))))
    expect("a platform that is not the board's is refused", "platform" in refused(
        lambda: parse_table(table_text({}, platform=dict(platform_of(DEFAULT_BOARD, 0), qemu_machine="virt")))))
    expect("a tolerance of 1 is refused", "tolerance" in refused(lambda: parse_table(table_text({}, tolerance=1))))
    empty = {"held": None, "debt": None}
    expect("a key of another machine is refused", "machine" in refused(
        lambda: parse_table(table_text({"virt/st/put/8/instr_per_put": empty}))))
    expect("a figure the gate does not hold is refused", "figure" in refused(
        lambda: parse_table(table_text({f"{machine}/st/put/8/delivered_share": empty}))))
    put8 = f"{machine}/st/put/8/instr_per_put"
    expect("a row of no known shape is refused", "row" in refused(
        lambda: parse_table(table_text({put8: {"held": {"win": True}, "debt": None}}))))
    expect("a row that is no held-and-debt pair is refused", "row" in refused(
        lambda: parse_table(table_text({put8: {"locked": True}}))))
    expect("a ratchet that names no debt is refused", "debt" in refused(
        lambda: parse_table(table_text({put8: {"held": {"ratio_at_most": 1.2}, "debt": None}}))))
    expect("a debt that is no id is refused", "debt" in refused(
        lambda: parse_table(table_text({put8: {"held": {"ratio_at_most": 1.2}, "debt": "later"}}))))
    expect("a ratchet with its debt and a lock without one are read", parse_table(table_text({
        put8: {"held": {"ratio_at_most": 1.2}, "debt": DEBT_DEFAULT},
        f"{machine}/st/put/8/stack_bytes": {"held": {"locked": True}, "debt": None}}))[0][put8]["debt"] == DEBT_DEFAULT)
    expect("an image row of a size that is no worst cell is refused", "worst" in refused(
        lambda: parse_table(table_text({f"{machine}/st/image/8/ram_bytes": empty}))))
    expect("an image row of another figure is refused", "figure" in refused(
        lambda: parse_table(table_text({f"{machine}/st/image/worst/heap_peak_bytes": empty}))))
    expect("a cell's heap is not held", "figure" in refused(
        lambda: parse_table(table_text({f"{machine}/st/put/8/heap_peak_bytes": empty}))))
    expect("a key written twice is refused", "twice" in refused(
        lambda: parse_table('{"schema": "%s", "schema": "%s"}' % (TABLE_SCHEMA, TABLE_SCHEMA))))

    # The gate, end to end, over a run of one cell and a table in a temporary directory.
    cells = _cells([1.0, 1.0, 1.0], [2.0, 2.0, 2.0])
    run = {"schema": SCHEMA, "record": {"platform": platform_of(DEFAULT_BOARD, 0)}, "cells": cells}
    rate = f"{machine}/st/put/64/put_msgs_per_s"
    with tempfile.TemporaryDirectory() as tmp:
        table = pathlib.Path(tmp) / "t.json"
        table.write_text(table_text(rows_null), encoding="utf-8")
        with open(os.devnull, "w", encoding="utf-8") as sink:
            stdout, sys.stdout = sys.stdout, sink
            try:
                outcome_null = gate(run, table)
                held = dict(rows_null)
                for key in readings(cells, machine):
                    held[key] = {"held": {"locked": True}, "debt": None}
                held[rate] = {"held": {"ratio_at_most": 2.0}, "debt": DEBT_DEFAULT}
                table.write_text(table_text(held), encoding="utf-8")
                outcome_held = gate(run, table)
                locked = dict(held)
                locked[rate] = {"held": {"locked": True}, "debt": None}
                outcome_lost_lock = pm.outcome_of(pm.judge(readings(cells, machine), held_rows(locked), 0.05))
                other = dict(run, record={"platform": platform_of(DEFAULT_BOARD, 1)})
                why_other = refused(lambda: gate(other, table))
                traced = dict(run, record={"platform": platform_of(DEFAULT_BOARD, 0), "trace": "exec"})
                why_traced = refused(lambda: gate(traced, table))
            finally:
                sys.stdout = stdout
    expect("a null row fails", outcome_null == "FAIL")
    expect("a run that holds every row it has and misses the rest is not measured", outcome_held == "NOT-MEASURED")
    expect("a locked row that reads a LOSS fails", outcome_lost_lock == "FAIL")
    expect("a run on another platform is refused", "platform" in why_other)
    expect("a traced run is refused", "traced" in why_traced)

    # The images' source: an image of another commit, or of none recorded, is refused by name.
    listing = ("040000 tree aaa\tcrates\n100644 blob bbb\trust-toolchain.toml\n"
               "160000 commit ccc\tvendor/zenoh-pico\n")
    clean = source_lines(listing, "", lambda path: "x")
    expect("a clean checkout's source is HEAD's object of each path",
           clean == ["aaa crates", "bbb rust-toolchain.toml", "ccc vendor/zenoh-pico"])
    edited = source_lines(listing, " M crates/a.rs\0?? crates/b.rs\0 M vendor/zenoh-pico\0R  crates/n.rs\0crates/o.rs\0",
                          lambda path: UNNAMED if path == "vendor/zenoh-pico" else "h-" + path)
    expect("a changed or new file is named by its content, a renamed one's origin is gone",
           "h-crates/a.rs crates/a.rs" in edited and "h-crates/b.rs crates/b.rs" in edited
           and "h-crates/n.rs crates/n.rs" in edited and "deleted crates/o.rs" in edited)
    expect("a submodule with changes of its own is named by no object", f"{UNNAMED} vendor/zenoh-pico" in edited)
    now = "\n".join(clean)
    expect("the same source differs in nothing", source_differences(now, now) == [])
    expect("another commit's crates differ by their path",
           source_differences(now.replace("aaa crates", "zzz crates"), now) == ["crates"])
    expect("an edit on top of HEAD differs by the file it changed",
           source_differences(now, "\n".join(clean + ["h crates/a.rs"])) == ["crates/a.rs"])
    unnamed = "\n".join(edited)
    expect("a source with an unnamed path matches not even itself", "vendor/zenoh-pico" in source_differences(unnamed, unnamed))
    with tempfile.TemporaryDirectory() as tmp:
        images = pathlib.Path(tmp)
        (images / "W-st.source").write_text(now + "\n", encoding="utf-8")
        (images / "P-st.source").write_text(now.replace("aaa crates", "zzz crates"), encoding="utf-8")
        stale = stale_images(images, {"W-st", "P-st", "W-mt"}, now)
    expect("an image of this source runs, an old one and one that records none are refused",
           len(stale) == 2 and stale[0].startswith("P-st.elf was built from another source")
           and "(crates)" in stale[0] and stale[1].startswith("W-mt.elf records no source"))

    print(f"  mcu-speed selftest: {ok} passed, {bad} failed")
    return 1 if bad else 0


def main(argv: list[str]) -> int:
    if argv[1:] == ["--selftest"]:
        return cmd_selftest()
    if argv[1:] == ["--image-source"]:
        try:
            print(image_source(ROOT))
        except OSError as why:
            print(f"mcu-speed: the checkout's source cannot be named: {why}", file=sys.stderr)
            return 2
        return 0
    if len(argv) == 3 and argv[1] == "--check-table":
        return check_table(pathlib.Path(argv[2]))
    if len(argv) >= 2 and argv[1] == "--gate":
        parser = argparse.ArgumentParser(prog="mcu_speed.py --gate")
        parser.add_argument("result")
        parser.add_argument("--table", default=str(TABLE))
        parser.add_argument("--images", default=None)
        args = parser.parse_args(argv[2:])
        return cmd_gate(pathlib.Path(args.result), pathlib.Path(args.table),
                        pathlib.Path(args.images) if args.images else None)
    if len(argv) < 2 or argv[1] != "run":
        print(__doc__, file=sys.stderr)
        return 64
    parser = argparse.ArgumentParser(prog="mcu_speed.py run")
    parser.add_argument("--images", required=True)
    parser.add_argument("--peer", required=True)
    parser.add_argument("--pacer", required=True)
    parser.add_argument("--zenohd", required=True)
    parser.add_argument("--run", required=True)
    parser.add_argument("--board", default=DEFAULT_BOARD)
    parser.add_argument("--qemu-machine", default="")
    parser.add_argument("--qemu", default="qemu-system-arm")
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--sizes", default=",".join(map(str, DEFAULT_SIZES)))
    parser.add_argument("--threads", default=",".join(THREADS))
    parser.add_argument("--workloads", default=",".join(WORKLOADS))
    parser.add_argument("--puts", type=int, default=2000)
    parser.add_argument("--window-ms", type=int, default=2000)
    parser.add_argument("--warmup-ms", type=int, default=500)
    parser.add_argument("--offer-rate", type=int, default=0)
    parser.add_argument("--offer-bytes", type=int, default=128000)
    parser.add_argument("--router-log", default=ROUTER_LOG_DEFAULT)
    parser.add_argument("--round-trips", type=int, default=500)
    parser.add_argument("--warmup-round-trips", type=int, default=50)
    parser.add_argument("--timeout-ms", type=int, default=200)
    parser.add_argument("--zephyr-tree", default="not recorded")
    parser.add_argument("--zephyr-modules", type=pathlib.Path, default=None)
    parser.add_argument("--trace", default="")
    return cmd_run(parser.parse_args(argv[2:]))


if __name__ == "__main__":
    sys.exit(main(sys.argv))
