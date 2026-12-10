#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""Record the pinned zenohd's transport behaviours for the transport chart's judge.

The judge reads an upstream run as a behaviour of the proposed transport chart
(sources/session/proposed/transport.scxml) under partial observation, as
docs/formal/transport/upstream-traces.md states: the frames on the wire are
observed, the chart's timers and the host's classifications are not. This lane
makes the observations and nothing else; the port from a capture to a trace and
the judge itself are not here.

Each scenario starts upstream processes inside the user and network namespace of
scripts/lib/netns-sandbox.sh, drives one behaviour, and writes a pcap of the
namespace's loopback (captured by the play itself, with the kernel's per-packet
timestamps) beside the wall-clock instant of every stimulus it applied. A
scenario passes when the wire
half of each of its catalogue rows is in its capture, read with wz's dissector
(wz-analyze); a capture holding no transport message fails every row it was
meant to show, and so does a capture the dissector did not read whole.

Modes:
    upstream_traces.py [--only NAME[,NAME...]]
        the lane: build wz-analyze, provision zenohd at the pin, play the
        scenarios in the sandbox under the artifact root's
        target/upstream-traces, then judge them
    upstream_traces.py --check DIR [--wz-analyze PATH] [--only ...]
        judge the captures under DIR again, playing nothing
    upstream_traces.py --play DIR --zenohd PATH [--only ...]
        inside the sandbox only: play the scenarios into DIR
    upstream_traces.py --selftest
        the reader and every scenario's judgement over synthetic documents,
        the empty capture among them
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts" / "lib"))

import oracle_pin_gate  # noqa: E402
from artifact_root import artifact  # noqa: E402

SANDBOX = ROOT / "scripts" / "lib" / "netns-sandbox.sh"
BUILD_ZENOHD = ROOT / "scripts" / "build-zenohd.sh"
OUT_REL = "target/upstream-traces"
ZENOHD_REL = "target/zenohd/zenohd"
DOC = "docs/formal/transport/upstream-traces.md"

HOST = "127.0.0.1"
GROUP = "224.0.0.225"
# Short enough that a lease elapses inside a scenario of a few seconds; the
# keep-alive interval upstream derives is LEASE_MS / KEEP_ALIVE.
LEASE_MS = 2000
KEEP_ALIVE = 4
JOIN_INTERVAL_MS = 500
# The dialer's retry schedule, shortened from upstream's default so that a
# refused or failed dial is retried several times inside one scenario.
RETRY = {"period_init_ms": 500, "period_max_ms": 2000, "period_increase_factor": 2}
LOG_FILTER = "zenoh_transport=debug,zenoh::net::runtime=debug,zenoh=info"
# A member silent for its lease is expired by the others; in packet order that
# is a run of at least this many Joins of the other members with none of its.
MEMBER_GAP_JOINS = 6
PLAY_BOUND_S = 600
READY_BOUND_S = 15.0


class ScenarioError(Exception):
    """A scenario could not be played as written."""


class LaneError(Exception):
    """The lane's premises are missing: a tool, the dissector or the pinned zenohd."""


def tcp(port: int) -> str:
    return f"tcp/{HOST}:{port}"


def ep(port: int) -> str:
    return f"{HOST}:{port}"


# ---------------------------------------------------------------------------
# The catalogue. One row per transport behaviour the chart claims; the docs page
# is the prose of the same table. "chart" is the run through the chart, with the
# inputs the wire does not show in brackets; "wire" is what this lane checks.
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Row:
    name: str
    scenario: str
    side: str
    chart: str
    wire: str


CATALOGUE: tuple[Row, ...] = (
    Row("open-initiator", "open", "dialer (B)",
        "Idle -[link.open]-> Dialing -[dial.made]-> Opening.SentInitSyn (send_init_syn) "
        "-init_ack.received-> Opening.GotInitAck (send_open_syn) -open_ack.received-> "
        "Established",
        "B sends InitSyn then OpenSyn; A answers InitAck then OpenAck"),
    Row("accept-responder", "open", "listener (A)",
        "Idle -[link.taken]-> Accepting.AwaitingInitSyn -init_syn.received-> "
        "Accepting.SentInitAck (send_init_ack_with_cookie) -open_syn.received-> "
        "Established (send_open_ack)",
        "the same flow, read from A's side"),
    Row("keepalive", "open", "both",
        "Established -[keepalive.tick]-> Established (send_keep_alive), repeated; "
        "-[lease.check]-> Established while the peer is heard",
        "at least 3 KeepAlive each way after the handshake, no Close"),
    Row("lease-expiry", "lease", "dialer (A), its listener (B) stopped",
        "Established -[lease.check]-> Closing (close_reason 5, send_close_frame_with_reason) "
        "-[closing.timeout | link.lost]-> Released -[dial.next]-> Dialing -[dial.made]-> "
        "Opening.SentInitSyn (send_init_syn)",
        "A keeps sending KeepAlive (at least 2 more than B) and no Close; "
        "a later flow carries A's InitSyn and nothing from B"),
    Row("close-generic-sender", "close-generic", "client",
        "Established -[session.close]-> Closing (close_reason 0, "
        "send_close_frame_with_reason) -[link.lost]-> Released -[dial.ended]-> Closed",
        "the client's last message is Close(0) with S clear"),
    Row("close-generic-receiver", "close-generic", "listener (A)",
        "Established -peer.close-> Released -[link.gone]-> Closed",
        "the same flow; A sends no Close"),
    Row("auth-refused-responder", "auth", "listener (A)",
        "Accepting.SentInitAck -[establishment.ext_rejected]-> Closing (close_reason 0, "
        "send_close_frame_with_reason) -[link.lost]-> Released",
        "A answers OpenSyn with Close(0), never OpenAck"),
    Row("auth-refused-initiator", "auth", "dialer (B)",
        "Opening.GotInitAck -peer.close-> Released -[dial.exhausted]-> Backoff "
        "-[backoff.over]-> Dialing -[dial.made]-> Opening.SentInitSyn",
        "at least 2 flows refused the same way: B dials again after the refusal"),
    Row("close-self", "self", "listener and dialer (A, one process)",
        "Accepting.SentInitAck -(no input writes reason 7)-> ; dialer: Opening.GotInitAck "
        "-peer.close-> Released",
        "A's accepting side answers its own OpenSyn with Close(7), never OpenAck"),
    Row("close-max-sessions", "max-sessions", "listener (A), dialers (B, C)",
        "Accepting.SentInitAck -(no admission input)-> ; refused dialer: Opening.GotInitAck "
        "-peer.close-> Released",
        "B is admitted (OpenAck); C's OpenSyn is answered with Close(2)"),
    Row("close-max-links", "max-links", "listener (A), dialer (B) on two endpoints",
        "Accepting.SentInitAck -(no admission input)-> ; refused link: Opening.GotInitAck "
        "-peer.close-> Released",
        "one link is admitted (OpenAck); the other's OpenSyn is answered with Close(4)"),
    Row("dial-backoff", "dial-backoff", "dialer (A)",
        "Idle -[link.open]-> Dialing (dial_endpoint) -[dial.exhausted]-> Backoff "
        "-[backoff.over]-> Dialing ... -[dial.made]-> Opening.SentInitSyn -> Established",
        "at least 3 refused connection attempts with no message, then a full handshake"),
    Row("group-join", "multicast", "each member",
        "Idle -[group.create]-> GroupOpening (open_multicast_link) -[link.ready]-> "
        "GroupRunning (enter_running, send_join) -[join.tick]-> GroupRunning (send_join), "
        "repeated",
        "Joins from 2 sources to the group, at least 3 each"),
    Row("member-discovered", "multicast", "each member's row of the other",
        "Idle -[member.discovered]-> MemberActive (init_rx_seq)",
        "each member's Joins reach the group the other listens on"),
    Row("member-lost", "multicast", "A's row of the stopped member B",
        "MemberActive -[lease.check]-> MemberExpired (emit_peer_lost) "
        "-[member.recycle]-> Idle -[member.discovered]-> MemberActive",
        f"a run of at least {MEMBER_GAP_JOINS} Joins of the other source between two of B's"),
)


# ---------------------------------------------------------------------------
# Reading wz-analyze's document.
# ---------------------------------------------------------------------------


@dataclass
class Message:
    token: str
    offset: int
    s: object = None


class Flow:
    def __init__(self, a: str, b: str) -> None:
        self.ends = (a, b)
        self.sent: dict[str, list[Message]] = {a: [], b: []}
        self.listed = 0

    def tokens(self, sender: str) -> list[str]:
        return [m.token for m in self.sent.get(sender, [])]

    def closes(self, sender: str) -> list[Message]:
        return [m for m in self.sent.get(sender, []) if m.token.startswith("Close(")]


def message_token(field: dict) -> tuple[str, object]:
    """The name a check compares: InitSyn, InitAck, OpenSyn, OpenAck, Close(<reason>), or
    the dissector's own name for anything else; with a Close's S flag."""
    kids: dict[str, object] = {}
    for child in field.get("fields", []) or []:
        if isinstance(child, dict) and child.get("name") not in kids:
            kids[child.get("name")] = child.get("value")
    name = str(field.get("name"))
    if name in ("Init", "Open"):
        return name + ("Ack" if kids.get("a") is True else "Syn"), None
    if name == "Close":
        return f"Close({kids.get('reason')})", kids.get("s")
    return name, None


class Reading:
    """One capture as the dissector read it: the TCP flows with each side's messages in
    stream order, the Joins in packet order, and anything that makes the reading partial."""

    def __init__(self, doc: dict) -> None:
        self.flows: dict[frozenset, Flow] = {}
        self.joins: list[tuple[int, str, str]] = []
        self.problems: list[str] = []
        self.messages = 0
        for f in doc.get("flows", []) or []:
            low, high = str(f.get("low")), str(f.get("high"))
            flow = self._flow(low, high)
            flow.listed = int(f.get("messages") or 0)
            if f.get("message_list_omitted"):
                self.problems.append(f"{low} <-> {high}: {f['message_list_omitted']} message(s) not listed")
            for row in f.get("message_list", []) or []:
                if row.get("space") == "transport" and row.get("name") == "Join":
                    src, dst = (low, high) if row.get("direction") == "A" else (high, low)
                    self.joins.append((int(row.get("offset", 0)), src, dst))
        for row in doc.get("fields", []) or []:
            src, dst = str(row.get("from")), str(row.get("to"))
            if "declined" in row:
                self.problems.append(f"{src} -> {dst}: a message the dissector declined: {row['declined']}")
                continue
            field = row.get("field")
            if not isinstance(field, dict):
                continue
            token, s = message_token(field)
            self._flow(src, dst).sent[src].append(Message(token, int(row.get("stream_offset", 0)), s))
            self.messages += 1
        for flow in self.flows.values():
            for msgs in flow.sent.values():
                msgs.sort(key=lambda m: m.offset)
        self.joins.sort()

    def _flow(self, a: str, b: str) -> Flow:
        key = frozenset((a, b))
        if key not in self.flows:
            self.flows[key] = Flow(a, b)
        return self.flows[key]

    def unicast(self, ports: list[int]) -> list[tuple[Flow, str, str]]:
        """Each flow to one of these listening ports, with its listener and its dialer."""
        listeners = {ep(p) for p in ports}
        out = []
        for flow in self.flows.values():
            a, b = flow.ends
            if (a in listeners) == (b in listeners):
                continue
            listener, dialer = (a, b) if a in listeners else (b, a)
            out.append((flow, listener, dialer))
        return out


def admitted(flow: Flow, listener: str, dialer: str) -> bool:
    return (flow.tokens(dialer)[:2] == ["InitSyn", "OpenSyn"]
            and flow.tokens(listener)[:2] == ["InitAck", "OpenAck"])


def refused(flow: Flow, listener: str, dialer: str, reason: int) -> bool:
    """OpenSyn answered by Close(reason) with S clear, and no OpenAck on that flow."""
    lt = flow.tokens(listener)
    closes = flow.closes(listener)
    return (flow.tokens(dialer)[:2] == ["InitSyn", "OpenSyn"]
            and lt[:2] == ["InitAck", f"Close({reason})"]
            and "OpenAck" not in lt
            and bool(closes) and closes[0].s is False)


Verdict = dict[str, tuple[bool, str]]


def judge_open(r: Reading) -> Verdict:
    flows = r.unicast([7501])
    good = [x for x in flows if admitted(*x)]
    held = [(f, lis, dia) for f, lis, dia in good
            if f.tokens(dia).count("KeepAlive") >= 3 and f.tokens(lis).count("KeepAlive") >= 3
            and not f.closes(dia) and not f.closes(lis)]
    seen = f"{len(good)} of {len(flows)} flow(s) to :7501 admitted"
    return {
        "open-initiator": (bool(good), seen),
        "accept-responder": (bool(good), seen),
        "keepalive": (bool(held), f"{len(held)} admitted flow(s) with >= 3 KeepAlive each way and no Close"),
    }


def judge_lease(r: Reading) -> Verdict:
    flows = r.unicast([7511])
    held = [(f, lis, dia) for f, lis, dia in flows if admitted(f, lis, dia)
            and not f.closes(dia) and not f.closes(lis)
            and f.tokens(dia).count("KeepAlive") - f.tokens(lis).count("KeepAlive") >= 2]
    redial = [x for x in flows if x[0].tokens(x[2])[:1] == ["InitSyn"] and not x[0].tokens(x[1])]
    return {"lease-expiry": (bool(held) and bool(redial),
                             f"{len(held)} admitted flow(s) where A outlasted B by >= 2 KeepAlive "
                             f"with no Close; {len(redial)} later dial(s) answered by nothing")}


def judge_close_generic(r: Reading) -> Verdict:
    flows = r.unicast([7521])
    closed = []
    for f, lis, dia in flows:
        mine = f.sent.get(dia, [])
        if (admitted(f, lis, dia) and mine and mine[-1].token == "Close(0)" and mine[-1].s is False
                and not f.closes(lis)):
            closed.append(f)
    seen = f"{len(closed)} of {len(flows)} flow(s) to :7521 ended by the client's Close(0), S clear"
    return {"close-generic-sender": (bool(closed), seen),
            "close-generic-receiver": (bool(closed), seen)}


def judge_auth(r: Reading) -> Verdict:
    flows = r.unicast([7531])
    ref = [x for x in flows if refused(*x, 0)]
    acked = [x for x in flows if "OpenAck" in x[0].tokens(x[1])]
    return {
        "auth-refused-responder": (bool(ref) and not acked,
                                   f"{len(ref)} OpenSyn answered by Close(0); {len(acked)} OpenAck"),
        "auth-refused-initiator": (len(ref) >= 2 and not acked,
                                   f"{len(ref)} refused flow(s); 2 show the dial taken again"),
    }


def judge_refusal(row: str, ports: list[int], reason: int,
                  need_admitted: bool) -> Callable[[Reading], Verdict]:
    def judge(r: Reading) -> Verdict:
        flows = r.unicast(ports)
        ref = [x for x in flows if refused(*x, reason)]
        ok_flows = [x for x in flows if admitted(*x)]
        ok = bool(ref) and (bool(ok_flows) if need_admitted else not ok_flows)
        return {row: (ok, f"{len(ref)} OpenSyn answered by Close({reason}); {len(ok_flows)} admitted")}
    return judge


def judge_dial_backoff(r: Reading) -> Verdict:
    flows = r.unicast([7571])
    empty = [x for x in flows if x[0].listed == 0 and not x[0].tokens(x[1]) and not x[0].tokens(x[2])]
    good = [x for x in flows if admitted(*x)]
    return {"dial-backoff": (len(empty) >= 3 and bool(good),
                             f"{len(empty)} connection attempt(s) with no message; {len(good)} admitted")}


def judge_multicast(r: Reading) -> Verdict:
    group = f"{GROUP}:7581"
    joins = [(off, src) for off, src, dst in r.joins if dst == group]
    counts: dict[str, int] = {}
    for _, src in joins:
        counts[src] = counts.get(src, 0) + 1
    sources = sorted(counts)
    widest = 0
    for src in sources:
        at = [i for i, (_, s) in enumerate(joins) if s == src]
        for i, j in zip(at, at[1:]):
            widest = max(widest, j - i - 1)
    two = len(sources) >= 2
    return {
        "group-join": (two and all(n >= 3 for n in counts.values()),
                       f"Joins per source: {counts or 'none'}"),
        "member-discovered": (two, f"{len(sources)} source(s) of Joins to {group}"),
        "member-lost": (two and widest >= MEMBER_GAP_JOINS,
                        f"widest run of other members' Joins between two of one member's: {widest}"),
    }


# ---------------------------------------------------------------------------
# Playing the scenarios, inside the sandbox.
# ---------------------------------------------------------------------------


def socket_ports(table: str, state: str | None = None) -> list[int]:
    """Local ports of a /proc/net/{tcp,udp} table, one per socket, optionally of one state."""
    ports = []
    for line in table.splitlines()[1:]:
        parts = line.split()
        if len(parts) < 4 or ":" not in parts[1]:
            continue
        if state is not None and parts[3] != state:
            continue
        ports.append(int(parts[1].rsplit(":", 1)[1], 16))
    return ports


def _proc_table(names: tuple[str, ...]) -> str:
    text = ""
    for name in names:
        try:
            body = Path("/proc/net", name).read_text(encoding="ascii").splitlines()
        except OSError:
            continue
        text += "\n".join(body[1:] if text else body) + "\n"
    return text


# ---------------------------------------------------------------------------
# The loopback capture, in the play process.
# ---------------------------------------------------------------------------

# Classic pcap as pcap-savefile(5) lays it out and crates/wz-capture/src/pcap.rs
# reads it: the nanosecond magic, version 2.4 and Ethernet frames (lo hands a
# packet socket its frames behind a zeroed Ethernet header), little-endian.
PCAP_MAGIC_NS = 0xA1B23C4D
PCAP_SNAPLEN = 262144
LINKTYPE_ETHERNET = 1
PCAP_HEADER = struct.Struct("<IHHiIII")
PCAP_RECORD = struct.Struct("<IIII")
# From <linux/if_ether.h>, <linux/if_packet.h> and <asm-generic/socket.h>
# (the SO_TIMESTAMPNS of x86 and arm), which the socket module does not name.
ETH_P_ALL = 0x0003
PACKET_HOST = 0
PACKET_OUTGOING = 4
SOL_PACKET = 263
PACKET_STATISTICS = 6
PACKET_AUXDATA = 8
TP_STATUS_CSUMNOTREADY = 1 << 3
SO_TIMESTAMPNS = 35
# The timespec SO_TIMESTAMPNS carries is two longs on every word size,
# PACKET_STATISTICS answers struct tpacket_stats (two unsigned ints) and
# PACKET_AUXDATA struct tpacket_auxdata (status, length, snaplen, then four
# 16-bit fields).
TIMESPEC = struct.Struct("@ll")
TPACKET_STATS = struct.Struct("@II")
AUXDATA = struct.Struct("@IIIHHHH")
ETHERTYPE_IPV4 = 0x0800
ETHERTYPE_IPV6 = 0x86DD
IP_TCP_UDP = (6, 17)
CAPTURE_RCVBUF = 8 << 20
CAPTURE_POLL_S = 0.1
CAPTURE_DRAIN_S = 1.0


def kept(frame: bytes, pkttype: int) -> bool:
    """Whether a frame read from lo goes into the capture.

    lo hands a packet socket each packet twice, as it is sent (PACKET_OUTGOING)
    and as it is received (PACKET_HOST); only the received copy is kept, so each
    packet is in the pcap once. Of the rest only TCP and UDP over IPv4 or IPv6
    are kept, the filter "tcp or udp" a capture tool would have been given.
    """
    if pkttype == PACKET_OUTGOING or len(frame) < 14:
        return False
    ethertype = int.from_bytes(frame[12:14], "big")
    if ethertype == ETHERTYPE_IPV4:
        return len(frame) > 23 and frame[23] in IP_TCP_UDP
    if ethertype == ETHERTYPE_IPV6:
        return len(frame) > 20 and frame[20] in IP_TCP_UDP
    return False


def timestamp_of(ancdata: list[tuple[int, int, bytes]]) -> tuple[int, int] | None:
    """The kernel's (seconds, nanoseconds) for a frame, from its recvmsg ancillary data."""
    for level, kind, body in ancdata:
        if level == socket.SOL_SOCKET and kind == SO_TIMESTAMPNS and len(body) >= TIMESPEC.size:
            return TIMESPEC.unpack_from(body)
    return None


def auxdata_of(ancdata: list[tuple[int, int, bytes]]) -> tuple[int, int] | None:
    """The kernel's (tp_status, tp_len) for a frame, from its recvmsg ancillary data."""
    for level, kind, body in ancdata:
        if level == SOL_PACKET and kind == PACKET_AUXDATA and len(body) >= AUXDATA.size:
            status, length = AUXDATA.unpack_from(body)[:2]
            return status, length
    return None


def pcap_header() -> bytes:
    return PCAP_HEADER.pack(PCAP_MAGIC_NS, 2, 4, 0, 0, PCAP_SNAPLEN, LINKTYPE_ETHERNET)


def pcap_record(sec: int, nsec: int, frame: bytes) -> bytes:
    return PCAP_RECORD.pack(sec, nsec, len(frame), len(frame)) + frame


@dataclass(frozen=True)
class Captured:
    """One kept frame: its pcap record, and whether the kernel left its checksum unfinished."""
    record: bytes
    checksum_not_ready: bool


def capture_record(data: bytes, ancdata: list[tuple[int, int, bytes]], flags: int,
                   address: tuple) -> Captured | None:
    """The pcap record of one recvmsg() on the lo socket; None for a frame not kept.

    The record's length is the frame's length on lo (tp_len, before any cut),
    and a frame read shorter than that fails the capture: lo's MTU is under the
    snaplen, so a cut is bytes lost and not a capture setting.
    """
    if not kept(data, address[2]):
        return None
    aux = auxdata_of(ancdata)
    if aux is None:
        raise ScenarioError("a frame came without the kernel's packet status")
    status, length = aux
    if flags & socket.MSG_TRUNC or length != len(data):
        raise ScenarioError(f"a frame of {length} bytes on lo was read as {len(data)}")
    stamp = timestamp_of(ancdata)
    if stamp is None:
        raise ScenarioError("a frame came without the kernel's timestamp")
    return Captured(pcap_record(stamp[0], stamp[1], data), bool(status & TP_STATUS_CSUMNOTREADY))


class LoopbackCapture:
    """The namespace loopback's TCP and UDP, written as pcap by a thread of this process.

    The capture is the play's own rather than tcpdump's: a host confines its
    tcpdump (AppArmor on Ubuntu) and the confinement follows it into the
    sandbox, where it refused tcpdump the capture path and the play the signal
    that stops it. A packet socket needs only the CAP_NET_RAW the sandbox
    holds, and is stopped by an event, with no child and no signal.

    It also counts the frames whose checksum the kernel left for a device to
    finish (TP_STATUS_CSUMNOTREADY): classic pcap has no place for that status,
    and it is what answers the reader's uncorroborated checksums on lo (see
    unread()).
    """

    def __init__(self, path: Path) -> None:
        self.path = path
        self.ready = threading.Event()
        self.stop = threading.Event()
        self.error: str | None = None
        self.packets = 0
        self.checksum_not_ready = 0
        self.drops = 0
        self.thread = threading.Thread(target=self._run, name="capture-lo", daemon=True)

    def start(self) -> None:
        self.thread.start()
        if not self.ready.wait(READY_BOUND_S):
            raise ScenarioError("the capture on lo was not bound in time")
        if self.error is not None:
            raise ScenarioError(f"capture on lo: {self.error}")

    def finish(self) -> None:
        self.stop.set()
        self.thread.join(CAPTURE_DRAIN_S + 5)
        if self.thread.is_alive():
            raise ScenarioError("the capture on lo did not stop")
        if self.error is not None:
            raise ScenarioError(f"capture on lo: {self.error}")
        if self.drops:
            # A pcap missing packets would judge zenohd by a wire it did not send.
            raise ScenarioError(f"the kernel dropped {self.drops} packet(s) of the capture on lo")

    def _run(self) -> None:
        try:
            # Protocol 0 until bound: a packet socket opened for ETH_P_ALL
            # would take every interface's frames before bind() narrows it.
            with socket.socket(socket.AF_PACKET, socket.SOCK_RAW, 0) as sock, \
                    open(self.path, "wb") as out:
                sock.setsockopt(socket.SOL_SOCKET, SO_TIMESTAMPNS, 1)
                sock.setsockopt(SOL_PACKET, PACKET_AUXDATA, 1)
                sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, CAPTURE_RCVBUF)
                sock.bind(("lo", ETH_P_ALL))
                sock.settimeout(CAPTURE_POLL_S)
                ancillary = socket.CMSG_SPACE(TIMESPEC.size) + socket.CMSG_SPACE(AUXDATA.size)
                out.write(pcap_header())
                self.ready.set()
                drain_until: float | None = None
                while True:
                    if drain_until is None and self.stop.is_set():
                        drain_until = time.monotonic() + CAPTURE_DRAIN_S
                    if drain_until is not None and time.monotonic() > drain_until:
                        break
                    try:
                        data, ancdata, flags, address = sock.recvmsg(PCAP_SNAPLEN, ancillary)
                    except TimeoutError:
                        if drain_until is not None:
                            break
                        continue
                    frame = capture_record(data, ancdata, flags, address)
                    if frame is not None:
                        out.write(frame.record)
                        self.packets += 1
                        self.checksum_not_ready += frame.checksum_not_ready
                stats = sock.getsockopt(SOL_PACKET, PACKET_STATISTICS, TPACKET_STATS.size)
                self.drops = TPACKET_STATS.unpack(stats)[1]
        except ScenarioError as e:
            self.error = str(e)
        except OSError as e:
            where = traceback.extract_tb(e.__traceback__)[-1]
            self.error = f"{type(e).__name__} at line {where.lineno} ({where.line}): {e}"
        except Exception as e:  # noqa: BLE001 - a thread that died silently would pass a cut pcap
            self.error = f"{type(e).__name__}: {e}"
        finally:
            self.ready.set()


class Stage:
    """One scenario's processes, capture and stimuli."""

    def __init__(self, out: Path, zenohd: Path) -> None:
        self.out = out
        self.zenohd = zenohd
        self.examples = zenohd.parent
        self.procs: dict[str, subprocess.Popen] = {}
        self.events: list[dict] = []
        self.configs: dict[str, str] = {}
        self.capture: LoopbackCapture | None = None
        self.capture_summary: dict | None = None

    def note(self, what: str, process: str | None = None, **detail: object) -> None:
        self.events.append({"at_ns": time.time_ns(), "mono_ns": time.monotonic_ns(),
                            "what": what, "process": process, **detail})

    def hold(self, seconds: float) -> None:
        self.note("hold", seconds=seconds)
        time.sleep(seconds)

    def spawn(self, name: str, argv: list[str]) -> None:
        with open(self.out / f"{name}.log", "wb") as log:
            proc = subprocess.Popen(argv, stdout=log, stderr=subprocess.STDOUT,
                                    env=dict(os.environ, RUST_LOG=LOG_FILTER),
                                    start_new_session=True)
        self.procs[name] = proc
        self.note("start", name, argv=argv, pid=proc.pid)

    def zenohd_up(self, name: str, listen: list[str], connect: list[str] | None = None,
                  extra: dict | None = None, mode: str = "router") -> None:
        cfg: dict = {
            "mode": mode,
            "listen": {"endpoints": listen},
            "connect": {"endpoints": connect or [], "retry": dict(RETRY)},
            "scouting": {"multicast": {"enabled": False}, "gossip": {"enabled": False}},
            "transport": {"link": {"tx": {"lease": LEASE_MS, "keep_alive": KEEP_ALIVE}}},
        }
        merge(cfg, extra or {})
        path = self.out / f"{name}.json5"
        path.write_text(json.dumps(cfg, indent=2) + "\n", encoding="utf-8")
        self.configs[name] = path.name
        self.spawn(name, [str(self.zenohd), "-c", str(path)])

    def deliver(self, name: str, sig: signal.Signals) -> None:
        self.note(sig.name, name)
        self.procs[name].send_signal(sig)

    def _until(self, what: str, ready: Callable[[], bool]) -> None:
        deadline = time.monotonic() + READY_BOUND_S
        while not ready():
            for name, proc in self.procs.items():
                if proc.poll() is not None and name != "client":
                    raise ScenarioError(f"{name} exited rc={proc.returncode} while waiting for {what}")
            if time.monotonic() > deadline:
                raise ScenarioError(f"{what} not reached in {READY_BOUND_S:.0f} s")
            time.sleep(0.05)
        self.note("ready", condition=what)

    def wait_listen(self, port: int) -> None:
        self._until(f"a TCP listener on :{port}",
                    lambda: port in socket_ports(_proc_table(("tcp", "tcp6")), "0A"))

    def wait_bound(self, port: int, count: int) -> None:
        self._until(f"{count} UDP socket(s) on :{port}",
                    lambda: socket_ports(_proc_table(("udp", "udp6"))).count(port) >= count)

    def wait_exit(self, name: str, seconds: float) -> None:
        try:
            rc = self.procs[name].wait(timeout=seconds)
        except subprocess.TimeoutExpired as e:
            raise ScenarioError(f"{name} did not exit in {seconds:.0f} s") from e
        self.note("exit", name, rc=rc)

    def capture_start(self) -> None:
        self.capture = LoopbackCapture(self.out / "capture.pcap")
        self.capture.start()
        self.note("capture.start", None, interface="lo")

    def capture_stop(self) -> None:
        if self.capture is None:
            return
        # The scenario's last packets are on their way when its play returns.
        time.sleep(0.3)
        self.note("capture.stop")
        capture, self.capture = self.capture, None
        try:
            capture.finish()
        finally:
            self.capture_summary = {"packets": capture.packets,
                                    "checksum_not_ready": capture.checksum_not_ready,
                                    "drops": capture.drops, "error": capture.error}

    def teardown(self) -> None:
        for proc in self.procs.values():
            if proc.poll() is None:
                try:
                    os.kill(proc.pid, signal.SIGCONT)
                except ProcessLookupError:
                    pass
                proc.kill()
        for proc in self.procs.values():
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                pass


def merge(into: dict, extra: dict) -> None:
    for key, value in extra.items():
        if isinstance(value, dict) and isinstance(into.get(key), dict):
            merge(into[key], value)
        else:
            into[key] = value


def play_open(st: Stage) -> None:
    st.zenohd_up("A", [tcp(7501)])
    st.wait_listen(7501)
    st.zenohd_up("B", [tcp(7502)], [tcp(7501)])
    st.hold(5.0)


def play_lease(st: Stage) -> None:
    st.zenohd_up("B", [tcp(7511)])
    st.wait_listen(7511)
    st.zenohd_up("A", [tcp(7512)], [tcp(7511)])
    st.hold(2.5)
    st.deliver("B", signal.SIGSTOP)
    st.hold(3 * LEASE_MS / 1000)


def play_close_generic(st: Stage) -> None:
    st.zenohd_up("A", [tcp(7521)])
    st.wait_listen(7521)
    z_get = st.examples / "zenoh_z_get"
    st.spawn("client", [str(z_get), "-m", "client", "-e", tcp(7521), "--no-multicast-scouting",
                        "-s", "upstream/traces/**", "-o", "1000"])
    st.wait_exit("client", 20)
    st.hold(1.0)


def play_auth(st: Stage) -> None:
    dictionary = st.out / "usrpwd.txt"
    dictionary.write_text("trace:right\n", encoding="utf-8")
    st.zenohd_up("A", [tcp(7531)],
                 extra={"transport": {"auth": {"usrpwd": {"dictionary_file": str(dictionary)}}}})
    st.wait_listen(7531)
    st.zenohd_up("B", [tcp(7532)], [tcp(7531)],
                 extra={"transport": {"auth": {"usrpwd": {"user": "trace", "password": "wrong"}}}})
    st.hold(4.0)


def play_self(st: Stage) -> None:
    st.zenohd_up("A", [tcp(7541)], [tcp(7541)])
    st.hold(4.0)


def play_max_sessions(st: Stage) -> None:
    st.zenohd_up("A", [tcp(7551)], extra={"transport": {"unicast": {"max_sessions": 1}}})
    st.wait_listen(7551)
    st.zenohd_up("B", [tcp(7552)], [tcp(7551)])
    st.hold(2.0)
    st.zenohd_up("C", [tcp(7553)], [tcp(7551)])
    st.hold(4.0)


def play_max_links(st: Stage) -> None:
    st.zenohd_up("A", [tcp(7561), tcp(7562)])
    st.wait_listen(7561)
    st.wait_listen(7562)
    st.zenohd_up("B", [tcp(7563)], [tcp(7561), tcp(7562)])
    st.hold(5.0)


def play_dial_backoff(st: Stage) -> None:
    st.zenohd_up("A", [tcp(7572)], [tcp(7571)])
    st.hold(4.0)
    st.zenohd_up("B", [tcp(7571)])
    st.wait_listen(7571)
    st.hold(3.0)


def play_multicast(st: Stage) -> None:
    member = {"transport": {"multicast": {"join_interval": JOIN_INTERVAL_MS}}}
    group = f"udp/{GROUP}:7581#iface=lo"
    st.zenohd_up("A", [group], extra=member, mode="peer")
    st.wait_bound(7581, 1)
    st.zenohd_up("B", [group], extra=member, mode="peer")
    st.wait_bound(7581, 2)
    st.hold(3.0)
    st.deliver("B", signal.SIGSTOP)
    st.hold(2.5 * LEASE_MS / 1000)
    st.deliver("B", signal.SIGCONT)
    st.hold(3.0)


@dataclass(frozen=True)
class Scenario:
    name: str
    summary: str
    play: Callable[[Stage], None]
    judge: Callable[[Reading], Verdict]

    def rows(self) -> list[str]:
        return [row.name for row in CATALOGUE if row.scenario == self.name]


SCENARIOS: tuple[Scenario, ...] = (
    Scenario("open", "router B dials router A and both stay idle for several keep-alive intervals",
             play_open, judge_open),
    Scenario("lease", "router A dials router B, B is stopped with SIGSTOP and A's lease of it elapses",
             play_lease, judge_lease),
    Scenario("close-generic", "a client (z_get) opens to router A, queries, and closes its session",
             play_close_generic, judge_close_generic),
    Scenario("auth", "router B dials router A with a wrong user-password",
             play_auth, judge_auth),
    Scenario("self", "router A dials its own listener",
             play_self, judge_refusal("close-self", [7541], 7, need_admitted=False)),
    Scenario("max-sessions", "router A admits one session; B is admitted, C refused",
             play_max_sessions, judge_refusal("close-max-sessions", [7551], 2, need_admitted=True)),
    Scenario("max-links", "router B dials two endpoints of router A, which admits one link a session",
             play_max_links, judge_refusal("close-max-links", [7561, 7562], 4, need_admitted=True)),
    Scenario("dial-backoff", "router A dials an endpoint nobody listens on until B comes up",
             play_dial_backoff, judge_dial_backoff),
    Scenario("multicast", "peers A and B join one group on lo; B is stopped past its lease and resumed",
             play_multicast, judge_multicast),
)


def selected(only: str | None) -> list[Scenario]:
    if not only:
        return list(SCENARIOS)
    names = [n for n in only.split(",") if n]
    known = {s.name for s in SCENARIOS}
    unknown = [n for n in names if n not in known]
    if unknown:
        raise LaneError(f"no scenario named {', '.join(unknown)} (known: {', '.join(sorted(known))})")
    return [s for s in SCENARIOS if s.name in names]


def play(out: Path, zenohd: Path, only: str | None) -> int:
    if os.environ.get("WZ_NETNS_SANDBOX") != "1":
        print("upstream-traces: --play runs only inside scripts/lib/netns-sandbox.sh", file=sys.stderr)
        return 2
    failed = 0
    for sc in selected(only):
        d = out / sc.name
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True)
        st = Stage(d, zenohd)
        error = None
        try:
            st.capture_start()
            sc.play(st)
        except ScenarioError as e:
            error = str(e)
        except (OSError, subprocess.SubprocessError) as e:
            # Not a scenario's own refusal: name the call that failed, since
            # an errno alone ("[Errno 13] Permission denied") says nothing of
            # which step of the play met it.
            where = traceback.extract_tb(e.__traceback__)[-1]
            error = f"{type(e).__name__} at line {where.lineno} ({where.line}): {e}"
        finally:
            try:
                st.capture_stop()
            except ScenarioError as e:
                error = error or str(e)
            except OSError as e:
                where = traceback.extract_tb(e.__traceback__)[-1]
                error = error or (f"{type(e).__name__} at line {where.lineno} "
                                  f"({where.line}), stopping the capture: {e}")
            st.teardown()
        rows = [row.__dict__ for row in CATALOGUE if row.scenario == sc.name]
        (d / "stimuli.json").write_text(json.dumps(st.events, indent=1) + "\n", encoding="utf-8")
        (d / "scenario.json").write_text(json.dumps({
            "scenario": sc.name, "summary": sc.summary, "doc": DOC, "lease_ms": LEASE_MS,
            "keep_alive": KEEP_ALIVE, "join_interval_ms": JOIN_INTERVAL_MS, "retry": RETRY,
            "configs": st.configs, "capture": st.capture_summary, "rows": rows,
            "played": error is None, "error": error,
        }, indent=1) + "\n", encoding="utf-8")
        print(f"upstream-traces: played {sc.name}: {'ok' if error is None else error}")
        failed += error is not None
    return 1 if failed else 0


# ---------------------------------------------------------------------------
# Judging, outside the sandbox.
# ---------------------------------------------------------------------------


def judge_scenario(sc: Scenario, doc: dict | None, why: str | None) -> Verdict:
    """Every row of the scenario, failed with the reason when the capture cannot be judged."""
    rows = sc.rows()
    if doc is None:
        return {row: (False, why or "no capture") for row in rows}
    reading = Reading(doc)
    if reading.problems:
        return {row: (False, "the capture was not read whole: " + "; ".join(reading.problems)) for row in rows}
    if reading.messages == 0 and not reading.joins:
        return {row: (False, "the capture holds no zenoh transport message") for row in rows}
    verdict = sc.judge(reading)
    if sorted(verdict) != sorted(rows):
        raise LaneError(f"{sc.name}: judged rows {sorted(verdict)}, catalogue rows {sorted(rows)}")
    return verdict


# The one reason wz-analyze names for an incomplete reading that this lane
# answers from its own capture; see unread().
UNCORROBORATED = "checksums_uncorroborated"


def nonzero_counters(group: object, prefix: str) -> list[str]:
    """Every nonzero count in a document group, as path=value."""
    if isinstance(group, dict):
        found: list[str] = []
        for key, value in group.items():
            found += nonzero_counters(value, f"{prefix}.{key}")
        return found
    if isinstance(group, bool) or not isinstance(group, int) or group == 0:
        return []
    return [f"{prefix}={group}"]


def unread(doc: dict, capture: dict | None) -> tuple[str | None, str, str]:
    """Why wz-analyze did not read the capture whole (None when it did), its verdict, its counters.

    The verdict is the document's `complete` and the `reasons` it names
    (`reasons()` in crates/wz-capture/src/report.rs), and every reason fails
    the scenario but one. On lo no transport checksum is ever finished: the
    stack leaves the field for a device to complete and loopback has none, so
    the reader counts each such segment partial, and with none verified names
    checksums_uncorroborated, a claim that nothing corroborates the payloads
    and not that any were lost. The kernel states the same of each frame
    (TP_STATUS_CSUMNOTREADY), which the capture counts, and the reason is
    answered when no checksum failed and the segments the reader left partial
    are no more than the frames the kernel marked.
    """
    reasons = doc.get("reasons")
    complete = doc.get("complete")
    health = doc.get("health") if isinstance(doc.get("health"), dict) else {}
    counters = "; ".join(nonzero_counters(doc.get("capture"), "capture")
                         + nonzero_counters(health, "health"))
    if not isinstance(reasons, list) or not isinstance(complete, bool):
        return "wz-analyze's document carries no complete/reasons verdict", "no verdict", counters
    said = f"complete={str(complete).lower()} reasons=[{', '.join(map(str, reasons))}]"
    if complete and not reasons:
        return None, said, counters
    if reasons == [UNCORROBORATED]:
        streams = health.get("streams") if isinstance(health.get("streams"), dict) else {}
        partial = streams.get("transport_checksum_partial")
        invalid = streams.get("transport_checksum_invalid")
        marked = (capture or {}).get("checksum_not_ready")
        if (isinstance(partial, int) and isinstance(invalid, int) and isinstance(marked, int)
                and invalid == 0 and 0 < partial <= marked):
            return None, (f"{said}, answered: the kernel left {marked} frame(s) for a device "
                          f"to checksum, the reader found {partial} partial and 0 failed"), counters
    return f"wz-analyze did not see the capture whole: {said}", said, counters


def capture_line(capture: dict | None) -> str:
    if not capture:
        return "capture: no summary"
    return (f"capture: {capture.get('packets')} packet(s), {capture.get('drops')} dropped, "
            f"{capture.get('checksum_not_ready')} left for a device to checksum"
            + (f", error {capture['error']}" if capture.get("error") else ""))


def played_of(d: Path) -> tuple[dict | None, str | None, str]:
    """What the play left of a scenario in its directory: (the capture's summary, why there is no
    capture to read, None when there is one, and the line naming what the capture held)."""
    meta = d / "scenario.json"
    if not meta.is_file():
        return None, "the scenario wrote no scenario.json", "no scenario.json"
    played = json.loads(meta.read_text(encoding="utf-8"))
    capture = played.get("capture") if isinstance(played.get("capture"), dict) else None
    seen = capture_line(capture)
    if not played.get("played"):
        return capture, f"the scenario did not play: {played.get('error')}", seen
    if not (d / "capture.pcap").is_file():
        return capture, "no capture.pcap", seen
    return capture, None, seen


def read_capture(analyzer: Path, d: Path) -> tuple[dict | None, str | None, str]:
    """A scenario's capture read by wz-analyze: (document, why it cannot be judged, the reading).

    The reading is one line naming what the capture held and what the reader
    said of it, printed in the lane's log since the captures stay on the host
    that ran the lane.
    """
    capture, why, seen = played_of(d)
    if why is not None:
        return None, why, seen
    pcap = d / "capture.pcap"
    proc = subprocess.run([str(analyzer), str(pcap), "--messages", "--fields", "--health", "--json"],
                          capture_output=True, text=True, timeout=300)
    (d / "dissect.json").write_text(proc.stdout, encoding="utf-8")
    stderr = proc.stderr.strip()[-400:]
    if proc.returncode not in (0, 1):
        return None, f"wz-analyze failed rc={proc.returncode}: {stderr or 'no message'}", seen
    try:
        doc = json.loads(proc.stdout)
    except json.JSONDecodeError as e:
        return None, f"wz-analyze rc={proc.returncode} wrote no JSON document: {e}", seen
    why, said, counters = unread(doc, capture)
    reading = (f"{seen}; wz-analyze rc={proc.returncode} {said}"
               + (f"; nonzero: {counters}" if counters else "")
               + (f"; stderr: {stderr}" if stderr else ""))
    whole = doc.get("complete") is True and not doc.get("reasons")
    if (proc.returncode == 0) != whole:
        return None, f"wz-analyze rc={proc.returncode} disagrees with its document: {said}", reading
    if why is not None:
        return None, why, reading
    return doc, None, reading


def check(out: Path, analyzer: Path, only: str | None) -> int:
    report = []
    for sc in selected(only):
        doc, why, reading = read_capture(analyzer, out / sc.name)
        print(f"  READ  {sc.name:<14} {reading}")
        for row, (ok, evidence) in judge_scenario(sc, doc, why).items():
            report.append({"scenario": sc.name, "row": row, "ok": ok, "evidence": evidence,
                           "reading": reading})
            print(f"  {'PASS' if ok else 'FAIL'}  {sc.name:<14} {row:<24} {evidence}")
    (out / "verdict.json").write_text(json.dumps(report, indent=1) + "\n", encoding="utf-8")
    failed = [r for r in report if not r["ok"]]
    if not report:
        print("upstream-traces: FAIL -- no row was judged", file=sys.stderr)
        return 1
    print(f"upstream-traces: {len(report) - len(failed)} of {len(report)} row(s) shown on the wire; "
          f"captures under {out}")
    return 1 if failed else 0


# ---------------------------------------------------------------------------
# The lane.
# ---------------------------------------------------------------------------


def build_analyzer() -> Path:
    proc = subprocess.run(["cargo", "build", "-p", "wz-analyze", "--bin", "wz-analyze",
                           "--message-format=json-render-diagnostics"],
                          cwd=ROOT / "crates", stdout=subprocess.PIPE, text=True)
    if proc.returncode != 0:
        raise LaneError("cargo build -p wz-analyze failed")
    exe = None
    for line in proc.stdout.splitlines():
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if (msg.get("reason") == "compiler-artifact" and msg.get("executable")
                and msg.get("target", {}).get("name") == "wz-analyze"):
            exe = msg["executable"]
    if exe is None:
        raise LaneError("cargo named no wz-analyze executable")
    return Path(exe)


def provision_zenohd() -> Path:
    override = os.environ.get("WZ_ZENOHD_BIN")
    if not override and subprocess.run(["bash", str(BUILD_ZENOHD)], cwd=ROOT).returncode != 0:
        raise LaneError("scripts/build-zenohd.sh failed")
    zenohd = Path(override) if override else artifact(ZENOHD_REL)
    for program in (zenohd, zenohd.parent / "zenoh_z_get"):
        if not os.access(program, os.X_OK):
            raise LaneError(f"{program} is not an executable (bash scripts/build-zenohd.sh provisions it)")
    pinned = oracle_pin_gate.pin(BUILD_ZENOHD.read_text(encoding="utf-8"))
    said = subprocess.run([str(zenohd), "--version"], capture_output=True, text=True, timeout=30)
    m = oracle_pin_gate.VERSION_RE.search(said.stdout + said.stderr)
    if m is None or m.group(1) != pinned:
        raise LaneError(f"{zenohd} says {m.group(1) if m else 'no version'}, the pin is {pinned}")
    return zenohd


def lane(only: str | None) -> int:
    selected(only)
    missing = [t for t in ("bwrap", "ip", "cargo") if shutil.which(t) is None]
    if missing:
        raise LaneError(f"not on PATH: {', '.join(missing)}")
    if subprocess.run(["bwrap", "--bind", "/", "/", "--unshare-user", "--unshare-net", "--", "true"],
                      stderr=subprocess.DEVNULL).returncode != 0:
        raise LaneError("bwrap cannot make a user and network namespace on this host")
    analyzer = build_analyzer()
    zenohd = provision_zenohd()
    out = artifact(OUT_REL)
    out.mkdir(parents=True, exist_ok=True)
    argv = ["bash", str(SANDBOX), sys.executable, str(Path(__file__).resolve()),
            "--play", str(out), "--zenohd", str(zenohd)]
    if only:
        argv += ["--only", only]
    try:
        played = subprocess.run(argv, timeout=PLAY_BOUND_S).returncode
    except subprocess.TimeoutExpired:
        played = 124
    if played != 0:
        print(f"upstream-traces: the sandboxed play ended rc={played}", file=sys.stderr)
    judged = check(out, analyzer, only)
    return 1 if (played or judged) else 0


# ---------------------------------------------------------------------------
# Selftest.
# ---------------------------------------------------------------------------


def _field(token: str) -> dict:
    if token.endswith("Syn") or token.endswith("Ack"):
        name, ack = token[:-3], token.endswith("Ack")
        return {"name": name, "kind": "nested",
                "fields": [{"name": "a", "kind": "flag", "value": ack}]}
    if token.startswith("Close("):
        session = token.endswith("!s")
        reason = int(token[len("Close("):token.index(")")])
        return {"name": "Close", "kind": "nested",
                "fields": [{"name": "s", "kind": "flag", "value": session},
                           {"name": "reason", "kind": "uint", "value": reason}]}
    return {"name": token, "kind": "nested", "fields": []}


def _doc(tcp_flows: list[tuple[int, int, list[str], list[str]]] = (),
         joins: list[tuple[int, str]] = (), extra_flows: list[dict] = ()) -> dict:
    """A document in wz-analyze's shape: (dialer port, listener port, dialer tokens,
    listener tokens) per TCP flow, and (packet index, source) per Join to the group."""
    flows, fields = [], []
    for dport, lport, dt, lt in tcp_flows:
        dialer, listener = ep(dport), ep(lport)
        low, high = sorted((dialer, listener))
        listing = []
        for sender, receiver, tokens in ((dialer, listener, dt), (listener, dialer, lt)):
            direction = "A" if sender == low else "B"
            for i, token in enumerate(tokens):
                fields.append({"from": sender, "to": receiver, "direction": direction,
                               "stream_offset": 100 + 16 * i, "field": _field(token)})
                listing.append({"space": "transport", "direction": direction, "offset": 100 + 16 * i,
                                "batch": 0, "name": _field(token)["name"]})
        flows.append({"low": low, "high": high, "framing": "stream", "messages": len(listing),
                      "message_list": listing, "message_list_omitted": 0})
    group = f"{GROUP}:7581"
    by_source: dict[str, list[dict]] = {}
    for index, source in joins:
        low, _ = sorted((source, group))
        by_source.setdefault(source, []).append(
            {"space": "transport", "direction": "A" if source == low else "B", "offset": index,
             "batch": 0, "name": "Join"})
    for source, listing in by_source.items():
        low, high = sorted((source, group))
        flows.append({"low": low, "high": high, "framing": "datagram", "messages": len(listing),
                      "message_list": listing, "message_list_omitted": 0})
    flows.extend(extra_flows)
    return {"flows": flows, "fields": fields}


HANDSHAKE_D = ["InitSyn", "OpenSyn"]
HANDSHAKE_L = ["InitAck", "OpenAck"]
KA3 = ["KeepAlive"] * 3


def _good_docs() -> dict[str, dict]:
    mc = []
    for k in range(4):
        mc += [(2 * k, f"{HOST}:40001"), (2 * k + 1, f"{HOST}:40002")]
    mc += [(10 + k, f"{HOST}:40001") for k in range(MEMBER_GAP_JOINS)]
    mc += [(30, f"{HOST}:40002"), (31, f"{HOST}:40001")]
    return {
        "open": _doc([(40100, 7501, HANDSHAKE_D + ["Frame"] + KA3, HANDSHAKE_L + ["Frame"] + KA3)]),
        "lease": _doc([(40110, 7511, HANDSHAKE_D + ["KeepAlive"] * 6, HANDSHAKE_L + ["KeepAlive"] * 3),
                       (40111, 7511, ["InitSyn"], [])]),
        "close-generic": _doc([(40120, 7521, HANDSHAKE_D + ["Frame", "Close(0)"], HANDSHAKE_L + ["Frame"])]),
        "auth": _doc([(40130, 7531, HANDSHAKE_D, ["InitAck", "Close(0)"]),
                      (40131, 7531, HANDSHAKE_D, ["InitAck", "Close(0)"])]),
        "self": _doc([(40140, 7541, HANDSHAKE_D, ["InitAck", "Close(7)"])]),
        "max-sessions": _doc([(40150, 7551, HANDSHAKE_D, HANDSHAKE_L),
                              (40151, 7551, HANDSHAKE_D, ["InitAck", "Close(2)"])]),
        "max-links": _doc([(40160, 7561, HANDSHAKE_D, HANDSHAKE_L),
                           (40161, 7562, HANDSHAKE_D, ["InitAck", "Close(4)"])]),
        "dial-backoff": _doc([(40170, 7571, HANDSHAKE_D, HANDSHAKE_L)], extra_flows=[
            {"low": ep(7571), "high": ep(40171 + k), "framing": "undecided", "messages": 0,
             "message_list": [], "message_list_omitted": 0} for k in range(3)]),
        "multicast": _doc(joins=mc),
    }


def _broken_docs() -> list[tuple[str, str, dict]]:
    """(scenario, row that must fail, document) for one defect each."""
    return [
        ("open", "open-initiator", _doc([(40100, 7501, HANDSHAKE_D + KA3, ["InitAck"] + KA3)])),
        ("open", "keepalive", _doc([(40100, 7501, HANDSHAKE_D + KA3, HANDSHAKE_L + ["KeepAlive"] * 2)])),
        ("open", "keepalive", _doc([(40100, 7501, HANDSHAKE_D + KA3 + ["Close(0)"], HANDSHAKE_L + KA3)])),
        ("lease", "lease-expiry", _doc([(40110, 7511, HANDSHAKE_D + ["KeepAlive"] * 6,
                                         HANDSHAKE_L + ["KeepAlive"] * 3)])),
        ("lease", "lease-expiry", _doc([(40110, 7511, HANDSHAKE_D + ["KeepAlive"] * 4,
                                         HANDSHAKE_L + ["KeepAlive"] * 3), (40111, 7511, ["InitSyn"], [])])),
        ("lease", "lease-expiry", _doc([(40110, 7511, HANDSHAKE_D + ["KeepAlive"] * 6 + ["Close(5)"],
                                         HANDSHAKE_L + ["KeepAlive"] * 3), (40111, 7511, ["InitSyn"], [])])),
        ("close-generic", "close-generic-sender",
         _doc([(40120, 7521, HANDSHAKE_D + ["Close(2)"], HANDSHAKE_L)])),
        ("close-generic", "close-generic-sender",
         _doc([(40120, 7521, HANDSHAKE_D + ["Close(0)!s"], HANDSHAKE_L)])),
        ("close-generic", "close-generic-receiver",
         _doc([(40120, 7521, HANDSHAKE_D + ["Close(0)"], HANDSHAKE_L + ["Close(0)"])])),
        ("auth", "auth-refused-initiator", _doc([(40130, 7531, HANDSHAKE_D, ["InitAck", "Close(0)"])])),
        ("auth", "auth-refused-responder", _doc([(40130, 7531, HANDSHAKE_D, ["InitAck", "Close(0)"]),
                                                 (40131, 7531, HANDSHAKE_D, HANDSHAKE_L)])),
        ("self", "close-self", _doc([(40140, 7541, HANDSHAKE_D, ["InitAck", "Close(0)"])])),
        ("self", "close-self", _doc([(40140, 7541, HANDSHAKE_D, ["InitAck", "Close(7)!s"])])),
        ("max-sessions", "close-max-sessions", _doc([(40151, 7551, HANDSHAKE_D, ["InitAck", "Close(2)"])])),
        ("max-links", "close-max-links", _doc([(40160, 7561, HANDSHAKE_D, HANDSHAKE_L),
                                               (40161, 7562, HANDSHAKE_D, ["InitAck", "Close(2)"])])),
        ("dial-backoff", "dial-backoff", _doc([(40170, 7571, HANDSHAKE_D, HANDSHAKE_L)], extra_flows=[
            {"low": ep(7571), "high": ep(40171 + k), "framing": "undecided", "messages": 0,
             "message_list": [], "message_list_omitted": 0} for k in range(2)])),
        ("dial-backoff", "dial-backoff", _doc(extra_flows=[
            {"low": ep(7571), "high": ep(40171 + k), "framing": "undecided", "messages": 0,
             "message_list": [], "message_list_omitted": 0} for k in range(4)]
            + [{"low": ep(7572), "high": ep(40180), "framing": "stream", "messages": 0,
                "message_list": [], "message_list_omitted": 0}])),
        ("multicast", "group-join", _doc(joins=[(k, f"{HOST}:40001") for k in range(8)])),
        ("multicast", "member-discovered", _doc(joins=[(k, f"{HOST}:40001") for k in range(8)])),
        ("multicast", "member-lost", _doc(joins=[(k, f"{HOST}:4000{1 + k % 2}") for k in range(20)])),
    ]


def _frame(ethertype: int, proto_at: int, proto: int) -> bytes:
    frame = bytearray(54)
    frame[12:14] = ethertype.to_bytes(2, "big")
    frame[proto_at] = proto
    return bytes(frame)


def _read_pcap(blob: bytes) -> tuple[int, str, list[tuple[int, int, bytes]]] | None:
    """A classic pcap read back by the rules of crates/wz-capture/src/pcap.rs.

    The first word as a little-endian u32 names the byte order and timestamp
    unit, version 2.4 follows in that order, thiszone and sigfigs are zero,
    the link type is the header's last word, and each record is ts_sec,
    ts_frac, incl_len and orig_len followed by incl_len bytes.
    """
    magics = {0xA1B2C3D4: ("<", "us"), 0xD4C3B2A1: (">", "us"),
              0xA1B23C4D: ("<", "ns"), 0x4D3CB2A1: (">", "ns")}
    if len(blob) < PCAP_HEADER.size or struct.unpack_from("<I", blob)[0] not in magics:
        return None
    order, unit = magics[struct.unpack_from("<I", blob)[0]]
    _, major, minor, zone, sigfigs, _, link = struct.unpack_from(order + "IHHiIII", blob)
    if (major, minor, zone, sigfigs) != (2, 4, 0, 0):
        return None
    packets = []
    at = PCAP_HEADER.size
    while at < len(blob):
        if len(blob) - at < PCAP_RECORD.size:
            return None
        sec, frac, incl, orig = struct.unpack_from(order + "IIII", blob, at)
        data = blob[at + PCAP_RECORD.size:at + PCAP_RECORD.size + incl]
        if len(data) != incl or orig < incl:
            return None
        packets.append((sec, frac, data))
        at += PCAP_RECORD.size + incl
    return link, unit, packets


def selftest() -> int:
    failures: list[str] = []

    def expect(ok: bool, what: str) -> None:
        if not ok:
            failures.append(what)

    names = [s.name for s in SCENARIOS]
    expect(len(set(names)) == len(names), "two scenarios share a name")
    expect(len({r.name for r in CATALOGUE}) == len(CATALOGUE), "two catalogue rows share a name")
    for row in CATALOGUE:
        expect(row.scenario in names, f"row {row.name} names no scenario")
    for sc in SCENARIOS:
        expect(bool(sc.rows()), f"scenario {sc.name} has no catalogue row")

    good = _good_docs()
    expect(sorted(good) == sorted(names), "a scenario has no synthetic good document")
    for sc in SCENARIOS:
        for row, (ok, evidence) in judge_scenario(sc, good[sc.name], None).items():
            expect(ok, f"{sc.name}/{row} fails its good document: {evidence}")
        # Never pass empty: no document, an empty one, and one of another scenario's ports.
        for doc in (None, {}, {"flows": [], "fields": []}, good["open" if sc.name != "open" else "self"]):
            for row, (ok, _) in judge_scenario(sc, doc, "absent").items():
                expect(not ok, f"{sc.name}/{row} passes a capture that does not show it")
    for scenario, row, doc in _broken_docs():
        sc = next(s for s in SCENARIOS if s.name == scenario)
        ok, evidence = judge_scenario(sc, doc, None)[row]
        expect(not ok, f"{scenario}/{row} passes a broken document ({evidence})")

    partial = _good_docs()["open"]
    partial["fields"].append({"from": ep(7501), "to": ep(40100), "direction": "B",
                              "stream_offset": 900, "declined": "bounded"})
    expect(not any(ok for ok, _ in judge_scenario(SCENARIOS[0], partial, None).values()),
           "a declined message leaves a row passing")
    cut = _good_docs()["open"]
    cut["flows"][0]["message_list_omitted"] = 3
    expect(not any(ok for ok, _ in judge_scenario(SCENARIOS[0], cut, None).values()),
           "an omitted listing leaves a row passing")

    expect(message_token(_field("InitAck")) == ("InitAck", None), "InitAck token")
    expect(message_token(_field("OpenSyn")) == ("OpenSyn", None), "OpenSyn token")
    expect(message_token(_field("Close(7)")) == ("Close(7)", False), "Close token")
    expect(message_token({"name": "KeepAlive"}) == ("KeepAlive", None), "KeepAlive token")

    table = ("  sl  local_address rem_address   st tx_queue rx_queue\n"
             "   0: 0100007F:1D4D 00000000:0000 0A 00000000:00000000\n"
             "   1: 0100007F:9C40 0100007F:1D4D 01 00000000:00000000\n")
    expect(socket_ports(table, "0A") == [7501], f"listener ports: {socket_ports(table, '0A')}")
    expect(socket_ports(table) == [7501, 40000], f"all ports: {socket_ports(table)}")

    cfg = {"a": {"b": 1, "c": 2}}
    merge(cfg, {"a": {"c": 3}, "d": 4})
    expect(cfg == {"a": {"b": 1, "c": 3}, "d": 4}, f"merge: {cfg}")
    try:
        selected("open,nosuch")
        expect(False, "an unknown --only name is accepted")
    except LaneError:
        pass

    # What a play leaves, read from fixture directories; the analyzer's run is the lane's.
    with tempfile.TemporaryDirectory() as tmp:
        d = Path(tmp)
        capture, why, seen = played_of(d)
        expect(capture is None and why == "the scenario wrote no scenario.json",
               f"a scenario with no scenario.json is read: {why}")
        summary = {"packets": 3, "checksum_not_ready": 3, "drops": 0, "error": None}
        (d / "scenario.json").write_text(json.dumps({"played": False, "error": "x",
                                                     "capture": summary}), encoding="utf-8")
        capture, why, _ = played_of(d)
        expect(capture == summary and "did not play: x" in (why or ""),
               f"an unplayed scenario is read: {why}")
        (d / "scenario.json").write_text(json.dumps({"played": True, "capture": summary}),
                                         encoding="utf-8")
        _, why, _ = played_of(d)
        expect(why == "no capture.pcap", f"a played scenario with no pcap is read: {why}")
        (d / "capture.pcap").write_bytes(pcap_header())
        capture, why, seen = played_of(d)
        expect(capture == summary and why is None, f"a played capture is not read: {why}")
        expect(seen == "capture: 3 packet(s), 0 dropped, 3 left for a device to checksum",
               f"the capture line: {seen}")

    # The capture: one copy of each loopback packet, TCP and UDP only, and the
    # pcap bytes of two packets as wz-analyze's reader takes them.
    tcp4 = _frame(ETHERTYPE_IPV4, 23, 6)
    udp4 = _frame(ETHERTYPE_IPV4, 23, 17)
    tcp6 = _frame(ETHERTYPE_IPV6, 20, 6)
    expect(kept(tcp4, PACKET_HOST) and kept(udp4, PACKET_HOST) and kept(tcp6, PACKET_HOST),
           "a TCP or UDP frame received on lo is left out")
    expect(not kept(tcp4, PACKET_OUTGOING), "the sent copy of a loopback packet is kept too")
    expect(not kept(_frame(ETHERTYPE_IPV4, 23, 1), PACKET_HOST), "an ICMP frame is kept")
    expect(not kept(_frame(0x0806, 23, 6), PACKET_HOST), "an ARP frame is kept")
    expect(not kept(tcp4[:20], PACKET_HOST), "a frame shorter than its IP protocol field is kept")
    received = ("lo", ETH_P_ALL, PACKET_HOST, 772, bytes(6))
    sent = ("lo", ETH_P_ALL, PACKET_OUTGOING, 772, bytes(6))

    def stamped(sec: int, nsec: int, length: int, status: int = TP_STATUS_CSUMNOTREADY
                ) -> list[tuple[int, int, bytes]]:
        return [(socket.SOL_SOCKET, SO_TIMESTAMPNS, TIMESPEC.pack(sec, nsec)),
                (SOL_PACKET, PACKET_AUXDATA, AUXDATA.pack(status, length, length, 0, 14, 0, 0))]

    expect(timestamp_of(stamped(7, 9, 54)) == (7, 9), "the kernel's timestamp is not read")
    expect(timestamp_of([]) is None, "a timestamp is read from no ancillary data")
    expect(auxdata_of(stamped(7, 9, 54, 1)) == (1, 54), "the kernel's packet status is not read")
    blob = pcap_header()
    marked = 0
    for data, anc, address in ((tcp4, stamped(1_700_000_000, 123_456_789, len(tcp4)), sent),
                               (tcp4, stamped(1_700_000_000, 123_456_789, len(tcp4)), received),
                               (udp4, stamped(1_700_000_001, 5, len(udp4), 0), received)):
        frame = capture_record(data, anc, 0, address)
        if frame is not None:
            blob += frame.record
            marked += frame.checksum_not_ready
    expect(marked == 1, f"{marked} kept frame(s) read as left for a device to checksum, not 1")
    expect(blob[:PCAP_HEADER.size].hex() == "4d3cb2a1" "02000400" "00000000" "00000000"
           "00000400" "01000000", f"pcap file header: {blob[:PCAP_HEADER.size].hex()}")
    read = _read_pcap(blob)
    expect(read == (LINKTYPE_ETHERNET, "ns", [(1_700_000_000, 123_456_789, tcp4),
                                              (1_700_000_001, 5, udp4)]),
           f"the pcap of two packets reads back as {read}")
    expect(len(blob) == PCAP_HEADER.size + 2 * PCAP_RECORD.size + len(tcp4) + len(udp4),
           f"the pcap of two packets is {len(blob)} bytes")
    for anc, flags, what in ((stamped(1, 2, len(tcp4))[1:], 0, "without a timestamp"),
                             (stamped(1, 2, len(tcp4))[:1], 0, "without a packet status"),
                             (stamped(1, 2, len(tcp4) + 8), 0, "shorter than on lo"),
                             (stamped(1, 2, len(tcp4)), socket.MSG_TRUNC, "cut by the buffer")):
        try:
            capture_record(tcp4, anc, flags, received)
            expect(False, f"a frame {what} is recorded")
        except ScenarioError:
            pass

    # The reader's verdict: whole, one reason answered by the kernel's count,
    # and every other shape refused with the reason named.
    def verdict(complete: bool, reasons: list[str], partial: int = 0, invalid: int = 0) -> dict:
        return {"complete": complete, "reasons": reasons,
                "capture": {"packets_skipped": 0, "stream_flows": 2},
                "health": {"streams": {"transport_checksum_valid": 0,
                                       "transport_checksum_invalid": invalid,
                                       "transport_checksum_partial": partial}}}

    lo = {"packets": 40, "checksum_not_ready": 40, "drops": 0}
    expect(unread(verdict(True, []), lo)[0] is None, "a whole reading is refused")
    why, said, counters = unread(verdict(False, [UNCORROBORATED], partial=38), lo)
    expect(why is None and "answered" in said, f"loopback checksums are not answered: {why}")
    for doc, cap, what in ((verdict(False, [UNCORROBORATED], partial=41), lo, "more partial than marked"),
                           (verdict(False, [UNCORROBORATED], partial=38, invalid=1), lo, "a failed checksum"),
                           (verdict(False, [UNCORROBORATED], partial=38), None, "no capture summary"),
                           (verdict(False, [UNCORROBORATED, "gaps_forced"], partial=38), lo, "a second reason"),
                           (verdict(False, ["desyncs"]), lo, "a desync"),
                           (verdict(False, []), lo, "no reason"),
                           ({"flows": []}, lo, "no verdict")):
        why, _, _ = unread(doc, cap)
        expect(why is not None, f"a reading with {what} is taken as whole")
    why, _, counters = unread(verdict(False, ["gaps_forced"], partial=3), lo)
    expect("gaps_forced" in (why or ""), f"the reason is not named: {why}")
    expect(counters == "capture.stream_flows=2; health.streams.transport_checksum_partial=3",
           f"nonzero counters: {counters}")

    for f in failures:
        print(f"upstream-traces selftest FAIL: {f}", file=sys.stderr)
    if failures:
        return 1
    print(f"upstream-traces selftest: OK ({len(SCENARIOS)} scenarios, {len(CATALOGUE)} rows)")
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="upstream_traces.py", description=__doc__.splitlines()[0])
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--play", metavar="DIR")
    ap.add_argument("--check", metavar="DIR")
    ap.add_argument("--zenohd", metavar="PATH")
    ap.add_argument("--wz-analyze", metavar="PATH")
    ap.add_argument("--only", metavar="NAME[,NAME...]")
    args = ap.parse_args(argv)
    try:
        if args.selftest:
            return selftest()
        if args.play:
            if not args.zenohd:
                ap.error("--play needs --zenohd")
            return play(Path(args.play), Path(args.zenohd), args.only)
        if args.check:
            analyzer = Path(args.wz_analyze) if args.wz_analyze else build_analyzer()
            return check(Path(args.check), analyzer, args.only)
        return lane(args.only)
    except LaneError as e:
        print(f"upstream-traces: FAIL -- {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
