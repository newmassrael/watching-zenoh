#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The server side of a host bench run is ready when the kernel lists its socket, the one fact per transport the
runners of scripts/host-bench (parity.py, perf_matrix.py, fanin.py) start the client side on, never a lead of time:

  * tcp        a socket in state LISTEN on the port (/proc/net/tcp, /proc/net/tcp6): a dial before it fails;
  * udp        a socket bound to the port (/proc/net/udp, /proc/net/udp6), which is all a datagram listener is; a
               multicast group's member is such a socket on the group's port too;
  * unix       a listening AF_UNIX stream of the abstract name (/proc/net/unix, `@NAME`, flag __SO_ACCEPTCON), the
               program transport of perf_probe.c (-T NAME).

The programs those runners start are upstream's examples and wz's probes, which say nothing of their readiness, so
the kernel's tables are read for it, a tenth of a second apart, while the process lives, up to a bound that only
ends a run that would wait for ever (scripts/pico-compare.sh bench_listening is the same read for its modes).
What follows the bind (the declarations reaching the publisher, a group's member heard) is each client's own wait.

    readiness.py --selftest      the table readers and the wait on synthetic tables and a clock of its own, and
                                 the kernel's table read back for a listener of this process
"""

from __future__ import annotations

import socket
import sys
import tempfile
import time
from collections.abc import Callable
from pathlib import Path

#: How long a server side may take to bind: a bound that ends a run that would wait for ever, and starts nothing.
BOUND_S = 30.0
#: The seconds between two reads of the tables while a server side is waited for.
LOOK_S = 0.1
#: The kernel's tables of each kind of socket.
TABLES = {
    "tcp": ("/proc/net/tcp", "/proc/net/tcp6"),
    "udp": ("/proc/net/udp", "/proc/net/udp6"),
    "unix": ("/proc/net/unix",),
}
#: The state of a TCP socket that listens, as the tables write it.
TCP_LISTEN = "0A"
#: The flag of a listening AF_UNIX socket in /proc/net/unix (__SO_ACCEPTCON).
UNIX_ACCEPTING = 0x00010000


def endpoint_fact(where: str) -> tuple[str, str]:
    """The kind of socket and its key that a server side listening on the zenoh endpoint `where` binds:
    `tcp/127.0.0.1:20000` is ("tcp", "20000"), `udp/224.0.0.224:20000#iface=lo` is ("udp", "20000")."""
    proto, _, address = where.partition("/")
    if proto not in ("tcp", "udp"):
        raise ValueError(f"no socket fact for the endpoint {where}")
    return proto, address.split("#", 1)[0].rsplit(":", 1)[1]


def listed(kind: str, key: str, tables: tuple[str, ...] | None = None) -> bool:
    """Whether the kernel lists the server's socket: for tcp and udp `key` is the port, for unix the abstract
    name. Tables that cannot be read list nothing."""
    found = False
    for table in tables if tables is not None else TABLES[kind]:
        try:
            rows = Path(table).read_text(encoding="ascii", errors="replace").splitlines()[1:]
        except OSError:
            continue
        for row in rows:
            fields = row.split()
            if kind == "unix":
                found |= (len(fields) >= 8 and fields[7] == "@" + key
                          and int(fields[3], 16) & UNIX_ACCEPTING != 0)
            elif len(fields) >= 4:
                port = int(fields[1].rsplit(":", 1)[1], 16)
                found |= port == int(key) and (kind != "tcp" or fields[3] == TCP_LISTEN)
    return found


def await_listed(alive: Callable[[], bool], kind: str, key: str, seconds: float = BOUND_S,
                 tables: tuple[str, ...] | None = None, clock: Callable[[], float] = time.monotonic,
                 sleep: Callable[[float], None] = time.sleep) -> str | None:
    """Waits for the server's socket to be listed (`listed`) while `alive()` says the server runs: None once
    it is, else why not (the server ended first, or the bound ran out). The bound is read on `clock` and the
    tables a `LOOK_S` `sleep` apart, the host's monotonic clock unless a caller hands its own, as the selftest
    does so that its verdicts are of its fixtures and not of the time the host took."""
    deadline = clock() + seconds
    while True:
        if listed(kind, key, tables):
            return None
        if not alive():
            return None if listed(kind, key, tables) else f"the server ended before its {kind} socket {key} was listed"
        if clock() >= deadline:
            return f"no {kind} socket {key} was listed in {seconds:g} s"
        sleep(LOOK_S)


def selftest() -> int:
    failed = 0

    def check(what: str, got, want) -> None:
        nonlocal failed
        print(f"  {'ok  ' if got == want else 'FAIL'} {what}" + ("" if got == want else f": {got!r}, not {want!r}"))
        failed |= got != want

    with tempfile.TemporaryDirectory() as tmp:
        tcp = Path(tmp, "tcp")
        tcp.write_text("  sl  local_address rem_address   st tx_queue rx_queue\n"
                       "   0: 0100007F:4E20 00000000:0000 0A 00000000:00000000\n"
                       "   1: 0100007F:4E21 0100007F:9C40 01 00000000:00000000\n", encoding="ascii")
        check("tcp: a LISTEN row on the port is a listener", listed("tcp", "20000", (str(tcp),)), True)
        check("tcp: a connection on the port is no listener", listed("tcp", "20001", (str(tcp),)), False)
        udp = Path(tmp, "udp")
        udp.write_text("   sl  local_address rem_address   st tx_queue rx_queue\n"
                       "  10: 00000000:4E22 00000000:0000 07 00000000:00000000\n", encoding="ascii")
        check("udp: a socket bound to the port is listed, whatever its state", listed("udp", "20002", (str(udp),)),
              True)
        check("udp: a port no socket holds is not", listed("udp", "20003", (str(udp),)), False)
        unix = Path(tmp, "unix")
        unix.write_text("Num       RefCount Protocol Flags    Type St Inode Path\n"
                        "0000000000000000: 00000002 00000000 00010000 0001 01 101 @wz-perf-1-1\n"
                        "0000000000000000: 00000003 00000000 00000000 0001 03 102 @wz-perf-1-2\n", encoding="ascii")
        check("unix: a listening stream of the name is listed", listed("unix", "wz-perf-1-1", (str(unix),)), True)
        check("unix: a connected stream of the name is not", listed("unix", "wz-perf-1-2", (str(unix),)), False)
        # The wait's clock moves only when the wait sleeps, so each verdict is of the tables and the looks.
        elapsed = [0.0]

        def clock() -> float:
            return elapsed[0]

        def sleep(seconds: float) -> None:
            elapsed[0] += seconds

        check("await_listed: a server that ended unbound is gone, with no look waited",
              (await_listed(lambda: False, "udp", "20003", 5.0, (str(udp),), clock=clock, sleep=sleep), elapsed[0]),
              ("the server ended before its udp socket 20003 was listed", 0.0))
        elapsed[0] = 0.0
        check("await_listed: a server unbound past its bound is not ready",
              await_listed(lambda: True, "udp", "20003", 2 * LOOK_S, (str(udp),), clock=clock, sleep=sleep),
              f"no udp socket 20003 was listed in {2 * LOOK_S:g} s")
        late = Path(tmp, "late")
        late.write_text(tcp.read_text(encoding="ascii").splitlines(keepends=True)[0], encoding="ascii")

        def bind_while_waited(seconds: float) -> None:
            sleep(seconds)
            late.write_text(tcp.read_text(encoding="ascii"), encoding="ascii")

        elapsed[0] = 0.0
        check("await_listed: a server that binds while waited for is ready at the next look",
              (await_listed(lambda: True, "tcp", "20000", 5.0, (str(late),), clock=clock, sleep=bind_while_waited),
               elapsed[0]), (None, LOOK_S))
    check("endpoint_fact: a tcp endpoint is its port", endpoint_fact("tcp/127.0.0.1:20000"), ("tcp", "20000"))
    check("endpoint_fact: a group is a udp socket on its port", endpoint_fact("udp/224.0.0.224:20001#iface=lo"),
          ("udp", "20001"))
    server = socket.socket()
    server.bind(("127.0.0.1", 0))
    server.listen()
    port = str(server.getsockname()[1])
    check("listed: this process's own listener is in the kernel's tables", listed("tcp", port), True)
    server.close()
    print("readiness: selftest " + ("FAILED" if failed else "passed"))
    return 1 if failed else 0


if __name__ == "__main__":
    if sys.argv[1:] == ["--selftest"]:
        sys.exit(selftest())
    print(__doc__)
    sys.exit(2)
