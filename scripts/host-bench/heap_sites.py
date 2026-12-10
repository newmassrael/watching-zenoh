#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""Where a router's heap peak lies, by allocation site: the reading behind the AP matrix's heap cell
(router/heap/r1/1024/heap_peak_kib, docs/ap-superiority-matrix.md), whose figure heap_peak.c counts
without saying where a byte was asked for. Each arm's router runs under valgrind's massif in the
cell's topology (one router, upstream's z_sub_thr and z_pub_thr as its clients, 1,024-byte samples),
once alone (the idle phase: what the open and the listener hold) and once under the stream (the load
phase), and each massif file is read by massif_sites.py, the judgement half, whose selftest holds the
reader over synthetic output: this half runs the host's processes and holds none of the reading. Massif
slows the router, so its peak is not the cell's figure: the cell stays heap_peak.c's in ap_matrix.py,
and this says where that kind of peak lies.

    heap_sites.py run --bin-dir DIR --run DIR [--arms W,U] [--size 1024] [--seconds 30]
                      [--router-cpus CPUS] [--server-cpus CPUS] [--client-cpus CPUS] [--top 25]
        the programs of an earlier ap_matrix.py run (its bin directory), each arm's router under massif
        idle and under the stream, and the read of each (massif_sites.py); files under DIR, the CPU layout
        among them (DIR/layout.json). The sides are the roles of the AP matrix's layout (cpu_layout.py, plan
        routed): a flag that names CPUs holds its side to them once checked, an unset one is derived

Exit 0 read; 2 an input refused (a program missing, a router that did not listen or left no massif
file, a file massif_sites.py refused).
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import signal
import socket
import sys
import time

from massif_sites import Refused, report

HERE = pathlib.Path(__file__).resolve().parent
ROUTER_WAIT_S = 120.0


def cmd_run(args: argparse.Namespace) -> int:
    sys.path.insert(0, str(HERE))
    import ap_matrix as ap  # noqa: E402  -- the matrix's programs, configuration and arguments
    from parity import Process  # noqa: E402

    import cpu_layout  # noqa: E402

    try:
        layout = cpu_layout.resolve("routed", {role: getattr(args, key) for role, key in ap.LAYOUT_FLAGS.items()},
                                    {role: f"--{role}-cpus" for role in ap.LAYOUT_FLAGS})
    except cpu_layout.Refused as why:
        raise Refused(f"no layout on this host: {why}") from None
    for role, key in ap.LAYOUT_FLAGS.items():
        setattr(args, key, layout.spec(role))
    bins = pathlib.Path(args.bin_dir)
    run = pathlib.Path(args.run)
    run.mkdir(parents=True, exist_ok=True)
    (run / "layout.json").write_text(json.dumps(layout.record(), indent=1, sort_keys=True) + "\n",
                                  encoding="utf-8")
    print(f"  heap sites, layout {layout.said()}")
    layout.pin_harness()
    status = 0
    for arm in [a for a in args.arms.split(",") if a]:
        router_bin = bins / f"router_{arm}"
        sub_bin, pub_bin = bins / "z_sub_thr_U", bins / "z_pub_thr_U"
        for path in (router_bin, sub_bin, pub_bin):
            if not path.is_file():
                raise Refused(f"{path} is missing (--bin-dir names the bin directory of an ap_matrix.py run)")
        files = {}
        for phase in ("idle", "load"):
            port = ap.free_port()
            doc = run / f"router-{arm}-{phase}.json5"
            doc.write_text(json.dumps(ap.router_document(port, None)), encoding="utf-8")
            massif = run / f"router-{arm}-{phase}.massif"
            massif.unlink(missing_ok=True)
            flag = "-c" if arm == "U" else "--config"
            router = Process(["valgrind", "--tool=massif", f"--massif-out-file={massif}", "--peak-inaccuracy=0",
                              "--threshold=0.1", str(router_bin), flag, str(doc)], args.router_cpus,
                             run / f"router-{arm}-{phase}.out", {})
            clients: list = []
            try:
                deadline = time.monotonic() + ROUTER_WAIT_S
                while True:
                    try:
                        with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                            break
                    except OSError:
                        pass
                    if router.reap(0) or time.monotonic() > deadline:
                        raise Refused(f"the router of arm {arm} did not listen on {port} under massif "
                                      f"(see {router.out_path})")
                    time.sleep(0.2)
                if phase == "load":
                    clients.append(Process([str(sub_bin), "-s", "1000000", "-n", str(ap.round_size(args.size, 1)),
                                            *ap.client_args(port)], args.server_cpus,
                                           run / f"sub-{arm}.out", {}))
                    time.sleep(ap.SETTLE_S)
                    clients.append(Process([str(pub_bin), str(args.size), *ap.client_args(port)], args.client_cpus,
                                           run / f"pub-{arm}.out", {}))
                time.sleep(args.seconds)
            finally:
                for proc in clients[::-1]:
                    proc.stop()
                # Massif writes its file as the router ends: a stop is a SIGTERM and the time to write.
                if router.rusage is None:
                    try:
                        os.kill(router.pid, signal.SIGTERM)
                    except ProcessLookupError:
                        pass
                    router.reap(ROUTER_WAIT_S)
                router.stop()
            files[phase] = massif
        try:
            print(f"  heap sites, router arm {arm}, {args.size} B, {args.seconds} s a phase:")
            for line in report(files["load"], files["idle"], args.top):
                print(line)
        except Refused as err:
            print(f"  heap sites, router arm {arm}: NOT-READ, {err}")
            status = 2
    return status


def main(argv: list[str]) -> int:
    if len(argv) < 2 or argv[1] != "run":
        print(__doc__, file=sys.stderr)
        return 2
    parser = argparse.ArgumentParser(prog="heap_sites.py run")
    parser.add_argument("--top", type=int, default=25)
    parser.add_argument("--bin-dir", required=True)
    parser.add_argument("--run", required=True)
    parser.add_argument("--arms", default="W,U")
    parser.add_argument("--size", type=int, default=1024)
    parser.add_argument("--seconds", type=int, default=30)
    parser.add_argument("--router-cpus", default="", help="the router side's CPUs; unset, derived (cpu_layout.py)")
    parser.add_argument("--server-cpus", default="", help="the server side's CPUs; unset, derived (cpu_layout.py)")
    parser.add_argument("--client-cpus", default="", help="the client side's CPUs; unset, derived (cpu_layout.py)")
    args = parser.parse_args(argv[2:])
    try:
        return cmd_run(args)
    except (Refused, OSError, ValueError) as err:
        print(f"heap_sites: REFUSED, {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
