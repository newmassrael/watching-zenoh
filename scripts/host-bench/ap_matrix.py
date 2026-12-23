#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The AP superiority matrix (docs/ap-superiority-matrix.md, docs/upstream-parity.md D13): the
application-processor presets of wz held against upstream zenoh in every aspect the matrix names
(performance, size and memory, completeness), as a ratchet and a debt loop. The reading, the verdict
and the ratchet of a figure are the pico performance matrix's (D10), imported from perf_matrix.py.

TWO PAIRS, each measured on one host in one run, its two arms alternating by repetition:

  * router  arm W is the wz router preset (wz-ap-demo reading a stock zenohd configuration document
            with --config), arm U is zenohd at UPSTREAM_VERSION; both start on the same document.
            The programs around the router are upstream's examples built against upstream zenoh in
            both arms, so a difference is the router's.
  * api     arm W is upstream's example programs built against wz-zenoh (the family patched in),
            arm U the same sources built against upstream zenoh (z8_upstream_suite.py examples:
            one manifest and upstream's release profile for both). A cell through a router uses
            zenohd in both arms, so a difference is the API's.

The router pair has an ENGINE FORM, run --router-engines --engine-arms U=DIR,W=DIR
(docs/design/tokio-engine-exit.md, A5): arm U is the zenoh-c ABI's router node on the tokio engine,
arm W the same node on the cooperative engine. Each is the library of wz-capi-c that `engine-arm`
built from a tree of its own, a commit as bx lays a source, with the features that tree's size case
ENGINE_ROUTER_CASE names (its own scripts/lib/capability_cost_gate.py) and the layout that tree reads
off zenoh-c's own headers: the tokio engine is read in the last tree that has it, beside the
cooperative engine of the tree being judged. Each is opened on the router document by
scripts/host-bench/router_node.c, compiled here against those headers, which holds that the library
read the document as written and that a client of its port finds the router it says it is. The
programs around it are upstream's, as in the router pair. A core-scaling cell of N cores gives each
router one CPU of N physical cores and has it read its faces on N threads (ENGINE_WIDTH_OF_ARM); every
other cell reads each engine at the width it takes unnamed, two threads. It measures the cells the router's swap in
deploy/engine_swap_perf.json is read on (ENGINE_SWAP_CELLS) and no other, is judged by no table here,
and writes DIR/engine_swap.json: those cells as that table holds them (each engine's median over the
repetitions, their ratio and its bootstrap interval), which engine_swap_perf_gate.py --fill puts in it.

The workloads upstream's examples do not drive (a thousand keys at mixed rates, a looping getter,
liveliness token churn) are roles of one program of wz's own, conformance/host-bench/ap_load.rs, written
against the zenoh API and generated into both arms' examples package beside upstream's programs, so the
same source runs over either crate. The plugin rows give zenohd's storage manager and REST plugin
configuration to each router and compare what each answers to one scripted exchange.

    ap_matrix.py --selftest
        every rule of the gate and every reader of the runner, on synthetic input
    ap_matrix.py --check-table [TABLE]
        the committed table (deploy/ap_superiority.json): its shape, its rows exactly the population
        of the matrix, a debt on every row that is not locked, and every filled completeness row
        held to the figure the tree states now (those figures need no run)
    ap_matrix.py --gate READING [--table TABLE]
        a run's reading judged row by row. Exit 0 every row held, 1 a row failed, 2 an input refused,
        3 nothing failed and a row was not measured (a narrowed run, a cell with no harness)
    ap_matrix.py --fill READING [--table TABLE] [--write]
        the rows the reading writes (a null row filled, a ratchet tightened, a WIN locked), printed;
        with --write, written into TABLE. A row only moves toward WIN.
    ap_matrix.py cells [SELECTOR]
        the cells of the matrix, each with its kind and, where it has none, why it has no harness
    ap_matrix.py plan --cells SELECTOR[,SELECTOR...] [--client-cpus CPUS] [--server-cpus CPUS]
                      [--router-cpus CPUS]
        the layout each selected cell runs on here, or why this host cannot hold it, as `run` derives
        them, building and measuring nothing. Exit 0 every cell has a layout, 2 no layout of the plan
        fits this host, 3 a cell is refused
    ap_matrix.py run --cells SELECTOR[,SELECTOR...] --run DIR [--reps 5] [--client-cpus CPUS]
                     [--server-cpus CPUS] [--router-cpus CPUS] [--warmup-s 3] [--window-s 10]
                     [--pings 20000] [--queries 20000] [--bin-dir DIR] [--table TABLE]
                     [--router-engines --engine-arms U=DIR,W=DIR]
        build both sides (unless --bin-dir names the programs of an earlier run), measure the
        selected cells and write DIR/reading.json, then judge it. SELECTOR is a shell pattern over
        cell keys (<pair>/<workload>/<topology>/<parameter>), or all. The client, server and router
        sides are the roles of cpu_layout.py's plan `routed`: a side whose flag names CPUs is held to
        them once checked, a side whose flag is unset is derived from the host's topology, and a host
        no tier of the plan fits is refused before anything is built. A cell that asks a side more
        CPUs than the plan's tiers give (a fan-out's subscribers' side, in proportion to its
        subscribers: cell_floor) runs on a layout of its own, which the record states under
        `cell_layouts`; a cell no layout of this host holds is not measured, its reason under
        `not_measured`, and its rows are NOT-MEASURED. The runner pins itself to the harness's core
        once its build is done, and the reading's record carries the run's layout (`layout`).
    ap_matrix.py build --run DIR [--router-engines --engine-arms U=DIR,W=DIR]
        build both sides into DIR/bin as run does, record the build in DIR/build.json and judge
        nothing: the programs a run with a tool of its own around a cell gives to run --bin-dir.
    ap_matrix.py engine-arm SRC DIR --commit COMMIT
        one arm of the engine form, built from the tree SRC into DIR and judged by nothing: the
        library of that tree's ENGINE_ROUTER_CASE and its record (engine_arm). bx.toml's actions
        router-arm-tokio and router-arm-coop make the two arms its check set router-engines reads.

A ROW is one figure of one cell, keyed <pair>/<workload>/<topology>/<parameter>/<figure>. A
performance or size row reads the COST RATIO of D10 (wz's figure over upstream's when lower is
better, upstream's over wz's when higher is better, so below 1 is wz ahead) with its bootstrap 95%
interval over the repetitions, and its verdict is D1's: WIN, TIE or LOSS. A completeness row reads a
SHORTFALL: how many of upstream's own tests, scenarios or configuration keys wz does not yet meet,
held toward 0. A row of the table is {"held": H, "debt": D}: H is null (not filled: NOT-MEASURED
when the run did not measure it, a failure that prints the row when it did), {"locked": true} (only
a WIN, or a shortfall of 0, passes), {"ratio_at_most": R} or {"shortfall_at_most": N} (the ratchet:
a reading may not be worse, and a better one prints the tighter row) or {"reference_lost": WHY}; D is
the open-debt item of a row that is not locked (debt-<id> of the store's inventory, or debt-TBD
until it is filed, which a filled row may not keep).
"""

from __future__ import annotations

import argparse
import dataclasses
import fnmatch
import hashlib
import http.client
import json
import math
import os
import pathlib
import re
import shutil
import socket
import statistics
import struct
import subprocess
import sys
import tempfile
import threading
import time
from collections.abc import Callable

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
LIB = ROOT / "scripts" / "lib"
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(LIB))

import cpu_layout  # noqa: E402  -- the one rule of the CPUs a measurement runs on
import pinned_cc  # noqa: E402  -- the C compiler a measured build is made with
import perf_matrix as pm  # noqa: E402  -- D10's reading, verdict and ratchet
from nodrop import FOREIGN_LIMIT, MAX_RUNS, busy_seconds, foreign_tasks, task_seconds  # noqa: E402
from parity import BARE_NUMBER, MIN_REPORTS, RTT_TAGGED, Lost, Process  # noqa: E402

TABLE = ROOT / "deploy" / "ap_superiority.json"
TABLE_SCHEMA = "wz-ap-superiority/1"
READING_SCHEMA = "wz-ap-reading/1"
PAIRS = ("router", "api")
#: U upstream zenoh (zenohd, or a program built against upstream's crates), W wz.
ARMS = ("U", "W")
DEBT_PLACEHOLDER = "debt-TBD"
#: The roles of a run's layout and the keys its record states their CPU lists under; and the CPUs a reading
#: made before the layout record ran on when it records none: the flags' old fixed defaults.
LAYOUT_FLAGS = {"client": "client_cpus", "server": "server_cpus", "router": "router_cpus"}
LEGACY_LAYOUT = {"client": "4-7", "server": "8-11", "router": "12-19"}
DEBT_ID = re.compile(r"debt-[a-z0-9][a-z0-9-]*")
COMPLETE_KINDS = ("locked", "shortfall_at_most")

#: Every figure a row can hold: which way it is better, and its unit.
METRICS = {
    "msgs_per_s": ("higher", "messages a second delivered"),
    "cpu_ns_per_msg": ("lower", "nanoseconds of CPU per delivered message"),
    "rss_kib": ("lower", "KiB of resident set"),
    "rtt_p50_us": ("lower", "microseconds"),
    "rtt_p99_us": ("lower", "microseconds"),
    "query_rtt_p50_us": ("lower", "microseconds"),
    "query_rtt_p99_us": ("lower", "microseconds"),
    "queries_per_s": ("higher", "queries answered a second"),
    "tokens_per_s": ("higher", "liveliness tokens declared and undeclared a second"),
    "open_us": ("lower", "microseconds"),
    "heap_peak_kib": ("lower", "KiB held through the C allocator at its peak"),
    "stripped_bytes": ("lower", "bytes"),
    "shortfall": ("lower", "upstream items wz does not meet"),
}

#: How a cell is read. TIMED: a figure of time or CPU, valid only while the pinned CPUs were used by
#: nothing else. FUNCTIONAL: a figure of memory, read once per repetition. SINGLE: one figure per
#: build. STATIC: a figure the tree states, read with no build. PROBED: a completeness figure a run
#: reads once by asking both routers the same questions (PLUGIN_CELLS).
TIMED, FUNCTIONAL, SINGLE, STATIC, PROBED = "timed", "functional", "single", "static", "probed"
WORKLOAD_KIND = {
    "thr": TIMED, "lat": TIMED, "fanout": TIMED, "multihop": TIMED, "scaling": TIMED, "flows": TIMED,
    "query": TIMED, "churn": TIMED, "open": TIMED, "idle": FUNCTIONAL, "heap": FUNCTIONAL,
    "size": SINGLE, "complete": STATIC,
}
#: The completeness cells that are probed, not read from the tree, and the plugin of zenohd's
#: configuration each starts on both routers.
PLUGIN_CELLS = {"router/complete/plugin-storage-manager/0": "storage_manager",
                "router/complete/plugin-rest/0": "rest"}

SIZES = (8, 1024, 65536)
LAT_SIZES = (8, 1024)
FANOUT = (1, 16, 128)
CORES = (1, 2, 4, 8)
FLOWS = 1000
THR = ("msgs_per_s", "cpu_ns_per_msg", "rss_kib")
LAT = ("rtt_p50_us", "rtt_p99_us")
#: The pair and the topology of the cells that run upstream's throughput and round-trip programs:
#: peer to peer, and through one router.
STREAMS = (("api", "p2p"), ("api", "r1"), ("router", "r1"))

#: The cells no harness measures, as (shell pattern, why): each row of them is NOT-MEASURED in every
#: run and listed as a debt. Every cell of the matrix has a harness now; a cell added without one
#: names itself here.
NO_HARNESS: tuple[tuple[str, str], ...] = ()

#: The programs of upstream's examples package both API arms are built with (z8_upstream_suite.py
#: PARITY_EXAMPLES).
PROGRAMS = ("z_put", "z_sub", "z_get", "z_queryable", "z_pub_thr", "z_sub_thr", "z_ping", "z_pong")
#: wz's own program of the workloads upstream's examples do not drive, one of the programs
#: z8_upstream_suite.py generates into both arms' package beside upstream's (WZ_PARITY_PROGRAMS); its
#: roles are its first argument.
LOAD = "ap_load"
#: The microseconds between two probes of the flows driver, and the fewest probe round trips a window
#: must hold for its 99th percentile.
PROBE_US = 1000
MIN_PROBES = 100
#: The share of a side's CPUs over a stream's window at which that side, not the one the figure reads, bound it:
#: the layout rule's, which sizes a fan-out's subscribers' side to stay under it.
SIDE_SATURATED = cpu_layout.SIDE_SATURATED
#: The keys the churn declarer cycles its tokens through.
CHURN_KEYS = 1000
#: The queries the getter keeps outstanding in its rate phase.
QUERY_INFLIGHT = 16
#: What the getter may take past its warm-up and its rate window.
QUERY_BOUND_S = 120.0
#: zenohd's plugin libraries, installed beside it by scripts/build-zenohd.sh from a source tree (a
#: crates.io zenohd has none); a run without one does not measure its plugin cell.
PLUGIN_LIBRARIES = {"storage_manager": "libzenoh_plugin_storage_manager.so", "rest": "libzenoh_plugin_rest.so"}
#: The questions each plugin cell asks both routers, in order (Runner.storage_answers,
#: Runner.rest_answers); a check whose answer differs is one item of the shortfall.
PLUGIN_CHECKS = {
    "storage_manager": ("starts", "get-one", "get-wild", "overwrite", "admin"),
    "rest": ("starts", "get-json", "get-raw", "put", "delete", "admin", "delivered"),
}
#: The key spaces of the plugin probes.
STORE = "ap/store"
REST = "ap/rest"
#: How an answer that shows no behaviour starts (no reply, a refused connection, an HTTP error, a router
#: that did not start). zenohd may give none: such a check would measure nothing.
FAILED = "! "
#: The seconds a router is given, once it listens, for the plugins of its document to start.
PLUGIN_START_S = 2.0
#: The seconds a storage is given to take a put before it is asked.
STORE_SETTLE_S = 1.0
#: The longest one of upstream's client programs may take in a probe.
CLIENT_BOUND_S = 30.0
#: The wz router preset: wz-ap-demo's default features with the router run-mode and the reader of a
#: stock zenohd configuration document. The declaration has no zenohd original whose defconfig
#: would derive these (docs/ap-superiority-matrix.md, section 7), so they are stated here.
ROUTER_FEATURES = ("routing-router", "zenoh-config")
#: The engine form of the router pair (run --router-engines): the size case each arm is built from, as
#: the arm's own tree defines it (its capability_cost_gate.py), so a tree whose case runs on the tokio
#: engine gives arm U and one whose case runs on the cooperative engine gives arm W.
ENGINE_ROUTER_CASE = "capic-router-node"
#: The manifest feature of wz-capi-c each arm's engine is selected by; an arm carries its own and not
#: the other's, so the two arms differ in their engine.
ENGINE_FEATURE_OF_ARM = {"U": "engine-tokio", "W": "os-host"}
#: What `engine-arm` leaves in its directory: the library and the record of how it was built.
ENGINE_ARM_LIBRARY = "libwz_capi_c.so"
ENGINE_ARM_RECORD = "arm.json"
#: The header of zenoh-c's install the layout of an arm is read off, whose digest an arm records so
#: that a run refuses an arm laid out for other headers than the ones router_node.c is compiled with.
LAYOUT_HEADER = pathlib.Path("include") / "zenoh_configure.h"
#: The capabilities of the C library's default build each arm of the engine form carries past its size
#: case. The default reads several faces at once, as zenoh-c reads each link on a task of its own: the
#: tokio engine does whatever is named, the cooperative engine only with the capability, so an arm W
#: without it reads every face of its router on one thread beside an arm U with a thread each.
ENGINE_ROUTER_CAPABILITIES = ("concurrent-reads",)
ENGINE_OF_ARM = {"U": "the tokio engine", "W": "the cooperative engine"}
#: How each engine's router is told how many threads read its faces: the variable the library reads at
#: its first open, and the text of it for a width of {width}. Unnamed, either engine takes two whatever
#: the CPUs it runs on.
ENGINE_WIDTH_OF_ARM = {"U": ("WZ_CAPI_WORKER_THREADS", "{width}"),
                       "W": ("ZENOH_RUNTIME", "(rx: (worker_threads: {width}))")}
#: The program that opens each engine's router node on the router document.
ROUTER_NODE = HERE / "router_node.c"
#: The table of the engine swaps, whose router swap the engine form measures.
ENGINE_SWAP_TABLE = ROOT / "deploy" / "engine_swap_perf.json"
#: Each cell of the router's swap in ENGINE_SWAP_TABLE, and the cell and figure of this matrix it is
#: read off.
ENGINE_SWAP_CELLS = {
    "fan-out-16-subscribers-throughput": ("router/fanout/r1/16", "msgs_per_s"),
    "fan-out-16-subscribers-cpu-per-message": ("router/fanout/r1/16", "cpu_ns_per_msg"),
    "fan-out-1-subscriber-throughput": ("router/fanout/r1/1", "msgs_per_s"),
    "router-8B-throughput": ("router/thr/r1/8", "msgs_per_s"),
    "multi-hop-throughput": ("router/multihop/r2/8", "msgs_per_s"),
    "core-scaling-1-core": ("router/scaling/r1/1", "msgs_per_s"),
    "core-scaling-2-cores": ("router/scaling/r1/2", "msgs_per_s"),
    "core-scaling-4-cores": ("router/scaling/r1/4", "msgs_per_s"),
    "core-scaling-8-cores": ("router/scaling/r1/8", "msgs_per_s"),
    "heap-peak": ("router/heap/r1/1024", "heap_peak_kib"),
}
#: What router_node says once its checks held and it serves, with the zid it serves as.
ROUTER_READY = re.compile(r"^router_node: ready zid=([0-9a-f]{32})$", re.M)
#: The seconds router_node is given to say it is ready once it listens: past the ten it waits for a
#: router it dials to answer.
READY_WAIT_S = 15.0
#: The seconds a server side is given before the client side starts (parity.py's).
SETTLE_S = 1.5
#: The longest a router is given to accept a connection on its port.
ROUTER_WAIT_S = 20.0
#: The seconds two routers are given to link before a client opens.
LINK_S = 2.0
#: The seconds an idle program is left before its resident set is read.
IDLE_S = 5.0
#: The opens of z_put one repetition of an open cell times.
OPEN_SAMPLES = 20
#: The longest one z_put may take, open, put and close.
OPEN_BOUND_S = 30.0
#: What z_ping may take past its warm-up.
PING_BOUND_S = 120.0


class Fatal(Exception):
    """A figure the tree states that cannot be read. Never a silent pass."""


class Refusal(Exception):
    """An input or a build a run cannot measure from: the run is NOT-MEASURED (exit 2)."""


class Skipped(Exception):
    """A cell this host cannot run as asked (too few cores on a side, a side the stream saturated): neither
    arm's loss."""


# -- the matrix -------------------------------------------------------------------------------------

def matrix() -> list[tuple[str, tuple[str, ...]]]:
    """Every cell of the matrix and the figures each holds, in the order a run measures them."""
    out: list[tuple[str, tuple[str, ...]]] = []
    for pair, topo in STREAMS:
        out += [(f"{pair}/thr/{topo}/{size}", THR) for size in SIZES]
    for pair, topo in STREAMS:
        out += [(f"{pair}/lat/{topo}/{size}", LAT) for size in LAT_SIZES]
    for pair in PAIRS:
        out += [(f"{pair}/fanout/r1/{n}", THR) for n in FANOUT]
    out.append(("router/multihop/r2/8", ("msgs_per_s", *LAT)))
    out += [(f"router/scaling/r1/{cores}", ("msgs_per_s",)) for cores in CORES]
    out.append((f"router/flows/r1/{FLOWS}", ("msgs_per_s", "rtt_p99_us")))
    for pair, topo in STREAMS:
        out.append((f"{pair}/query/{topo}/0", ("query_rtt_p50_us", "query_rtt_p99_us", "queries_per_s")))
    out += [(f"{pair}/churn/r1/0", ("tokens_per_s",)) for pair in ("api", "router")]
    out += [(f"api/open/{topo}/0", ("open_us",)) for topo in ("p2p", "r1")]
    out += [("router/idle/r1/0", ("rss_kib",)), ("api/idle/p2p/0", ("rss_kib",))]
    out += [("router/heap/r1/1024", ("heap_peak_kib",)), ("api/heap/p2p/1024", ("heap_peak_kib",))]
    out += [("router/size/bin/0", ("stripped_bytes",)), ("api/size/bin/0", ("stripped_bytes",))]
    out += [(f"{cell}/0", ("shortfall",)) for cell in (
        "api/complete/z8-tests", "api/complete/z8-examples", "router/complete/config-keys",
        "router/complete/plugin-storage-manager", "router/complete/plugin-rest")]
    return out


def population() -> list[str]:
    """Every row of the matrix, in its order."""
    return [f"{cell}/{metric}" for cell, metrics in matrix() for metric in metrics]


def cell_of(key: str) -> str:
    return key.rsplit("/", 1)[0]


def workload_of(cell: str) -> str:
    return cell.split("/")[1]


def kind_of(cell: str) -> str:
    return PROBED if cell in PLUGIN_CELLS else WORKLOAD_KIND[workload_of(cell)]


def is_complete(key: str) -> bool:
    return key.split("/")[1] == "complete"


def metrics_of(cell: str) -> tuple[str, ...]:
    return dict(matrix()).get(cell, ())


def no_harness(cell: str) -> str | None:
    for pattern, why in NO_HARNESS:
        if fnmatch.fnmatchcase(cell, pattern):
            return why
    return None


def cell_floor(cell: str) -> dict[str, cpu_layout.Floor]:
    """What a cell asks of a side of the routed plan beyond its tiers: a fan-out's N subscribers each take the
    whole stream, so its subscribers' (server) side is given CPUs in proportion to N (cpu_layout.fanout_floor),
    whichever pair's figure the cell reads. No other cell asks one."""
    if workload_of(cell) != "fanout":
        return {}
    return {"server": cpu_layout.fanout_floor(int(cell.rsplit("/", 1)[1]))}


def row_order(key: str) -> tuple[int, str]:
    order = {k: i for i, k in enumerate(population())}
    return order.get(key, len(order)), key


def select(spec: str) -> list[str]:
    """The cells a comma list of shell patterns names, in the matrix's order; `all` is every cell. A
    pattern that names no cell is a ValueError."""
    cells = [cell for cell, _ in matrix()]
    patterns = [p.strip() for p in spec.split(",") if p.strip()]
    if not patterns:
        raise ValueError("no cell selector was given")
    if patterns == ["all"]:
        return cells
    picked: set[str] = set()
    for pattern in patterns:
        hit = {cell for cell in cells if fnmatch.fnmatchcase(cell, pattern)}
        if not hit:
            raise ValueError(f"the selector {pattern} names no cell (ap_matrix.py cells lists them)")
        picked |= hit
    return [cell for cell in cells if cell in picked]


# -- the table --------------------------------------------------------------------------------------

def is_locked(held: object) -> bool:
    return isinstance(held, dict) and held.get("locked") is True


def complete_held_error(held: object) -> str | None:
    if held is None:
        return None
    if not isinstance(held, dict) or len(held) != 1 or next(iter(held)) not in COMPLETE_KINDS:
        return ('a completeness row holds null, {"locked": true} or {"shortfall_at_most": N}, not '
                + json.dumps(held))
    kind, given = next(iter(held.items()))
    if kind == "locked" and given is not True:
        return "`locked` is true or the row is something else"
    if kind == "shortfall_at_most" and (isinstance(given, bool) or not isinstance(given, int) or given < 1):
        return "`shortfall_at_most` is a count of at least 1; a shortfall of 0 is a locked row"
    return None


def entry_error(key: str, row: object) -> str | None:
    """Why one row of a table is malformed, or None."""
    parts = key.split("/")
    if len(parts) != 5 or parts[0] not in PAIRS or not parts[3].isdigit() or parts[4] not in METRICS:
        return (f"the key is not <pair>/<workload>/<topology>/<parameter>/<figure> with a pair of "
                f"{', '.join(PAIRS)} and a figure of METRICS")
    if not isinstance(row, dict) or set(row) != {"held", "debt"}:
        return 'a row is {"held": ..., "debt": ...} and nothing else'
    held, debt = row["held"], row["debt"]
    error = complete_held_error(held) if is_complete(key) else pm.row_error(held)
    if error:
        return error
    if is_locked(held):
        if debt is not None and not (isinstance(debt, str) and DEBT_ID.fullmatch(debt)):
            return "a locked row's debt is null, or the debt-<id> its WIN closed"
    elif not (isinstance(debt, str) and (debt == DEBT_PLACEHOLDER or DEBT_ID.fullmatch(debt))):
        return (f"a row that is not locked names its debt: debt-<id> of the store's inventory, or "
                f"{DEBT_PLACEHOLDER} until one is filed")
    return None


def parse_table(text: str) -> tuple[dict[str, dict], float]:
    """The rows and the tolerance of a table."""
    try:
        doc = json.loads(text, object_pairs_hook=pm.refuse_duplicates)
    except ValueError as error:
        raise pm.Refused(f"not JSON: {error}") from None
    if not isinstance(doc, dict) or doc.get("schema") != TABLE_SCHEMA:
        raise pm.Refused(f"the schema is not {TABLE_SCHEMA}")
    tolerance = doc.get("tolerance")
    if isinstance(tolerance, bool) or not isinstance(tolerance, (int, float)) or not 0 <= tolerance < 1:
        raise pm.Refused("`tolerance` is a number from 0 up to, not including, 1")
    rows = doc.get("rows")
    if not isinstance(rows, dict):
        raise pm.Refused("`rows` is an object of row keys")
    for key, row in rows.items():
        error = entry_error(key, row)
        if error:
            raise pm.Refused(f"{key}: {error}")
    return rows, float(tolerance)


def load_table(path: pathlib.Path) -> tuple[dict[str, dict], float]:
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as error:
        raise pm.Refused(f"{path} cannot be read: {error}") from None
    try:
        return parse_table(text)
    except pm.Refused as why:
        raise pm.Refused(f"{path}: {why}") from None


def table_text(doc: dict) -> str:
    """A table as it is committed: its head keys, then one line per row in the matrix's order."""
    lines = ["{"]
    for key, value in doc.items():
        if key != "rows":
            lines.append(f"  {json.dumps(key)}: {json.dumps(value, ensure_ascii=False)},")
    lines.append('  "rows": {')
    keys = sorted(doc["rows"], key=row_order)
    for i, key in enumerate(keys):
        comma = "," if i < len(keys) - 1 else ""
        lines.append(f"    {json.dumps(key)}: {json.dumps(doc['rows'][key])}{comma}")
    lines += ["  }", "}"]
    return "\n".join(lines) + "\n"


# -- the figures the tree states (completeness) -----------------------------------------------------

def short_list(names: list[str], limit: int = 6) -> str:
    if not names:
        return "none"
    shown = ", ".join(names[:limit])
    return shown if len(names) <= limit else f"{shown} and {len(names) - limit} more"


def by_status(statuses) -> str:
    """How many rows have each status, the commonest first: an unmeasured row is told from one that
    was measured short."""
    counts: dict[str, int] = {}
    for status in statuses:
        counts[status] = counts.get(status, 0) + 1
    return ", ".join(f"{n} {s}" for s, n in sorted(counts.items(), key=lambda kv: (-kv[1], kv[0])))


def completeness_figures(tests_text: str | None = None, examples_text: str | None = None,
                         unhonoured: list[str] | None = None) -> dict[str, tuple[int, str]]:
    """Each completeness cell that has a reader, as (shortfall, what it says). The figures are read
    from the tables the API-compatibility program grades its runs against, and from the reader's
    own list of the zenohd configuration keys it does not honour; nothing is run."""
    import deepenable_audit
    import z8_expectation_gate as zeg

    try:
        tests = zeg.parse_table(zeg.EXPECTED.read_text(encoding="utf-8") if tests_text is None else tests_text)
        scenarios = zeg.parse_examples_table(
            zeg.EXAMPLES_EXPECTED.read_text(encoding="utf-8") if examples_text is None else examples_text)
        keys = deepenable_audit.rust_const("UNHONOURED_UPSTREAM_CONFIG_KEYS") if unhonoured is None else unhonoured
    except (OSError, ValueError, SystemExit) as why:
        raise Fatal(str(why)) from None
    if not tests or not scenarios:
        raise Fatal("a table of the API-compatibility program declares no row: nothing would be read")
    out: dict[str, tuple[int, str]] = {}
    short = sorted(name for name, (status, _minimum, _lane, _reason) in tests.items()
                   if status not in ("pass", "empty"))
    out["api/complete/z8-tests/0"] = (
        len(short), f"{len(tests) - len(short)} of {len(tests)} files of upstream's tests pass (or run no "
                    f"test upstream either) against wz-zenoh by docs/z8-expected.tsv "
                    f"({by_status(s for s, _m, _l, _r in tests.values())}); the rest: {short_list(short)}")
    short = sorted(name for name, scenario in scenarios.items() if scenario.status != "same")
    out["api/complete/z8-examples/0"] = (
        len(short), f"{len(scenarios) - len(short)} of {len(scenarios)} scenarios of upstream's examples show "
                    f"the same on wz-zenoh by docs/z8-examples-expected.tsv "
                    f"({by_status(s.status for s in scenarios.values())}); the rest: {short_list(short)}")
    out["router/complete/config-keys/0"] = (
        len(keys), f"{len(keys)} key(s) of zenohd's configuration the wz reader does not honour "
                   f"(UNHONOURED_UPSTREAM_CONFIG_KEYS): {short_list(sorted(keys))}")
    return out


def judge_complete(figures: dict[str, tuple[int, str]], rows: dict[str, object],
                   unread: dict[str, str] | None = None) -> list[pm.Judged]:
    """Every completeness row of the table and every completeness figure read, judged. `unread` says
    why a run could not read a cell it tried (a probe whose reference showed nothing)."""
    out: list[pm.Judged] = []
    keys = {f"{cell}/shortfall" for cell in figures} | set(rows)
    for key in sorted(keys, key=row_order):
        cell = cell_of(key)
        got = figures.get(cell)
        if got is None:
            why = no_harness(cell)
            said = (unread or {}).get(cell)
            out.append(pm.Judged(key, "NOT-MEASURED", f"no harness: {why}" if why else
                                 f"this run could not read the figure: {said}" if said else
                                 "this run did not read the figure"))
            continue
        value, said = got
        fill = {"locked": True} if value == 0 else {"shortfall_at_most": value}
        if key not in rows:
            out.append(pm.Judged(key, "FAIL", f"the run reads this figure and the table has no row for it "
                                              f"({said})", fill))
            continue
        held = rows[key]
        if held is None:
            out.append(pm.Judged(key, "FAIL", f"the row is not filled; paste the row below ({said})", fill))
        elif is_locked(held):
            if value == 0:
                out.append(pm.Judged(key, "PASS", said))
            else:
                out.append(pm.Judged(key, "FAIL", f"locked at a shortfall of 0, and reads {value}: {said}"))
        else:
            limit = held["shortfall_at_most"]
            if value > limit:
                out.append(pm.Judged(key, "FAIL", f"a shortfall of {value} is over the ratchet {limit}: {said}"))
            elif value == 0:
                out.append(pm.Judged(key, "PASS", f"met: {said}; lock the row", {"locked": True}))
            elif value < limit:
                out.append(pm.Judged(key, "PASS", f"{value} is under the ratchet {limit}, so tighten it: {said}",
                                     {"shortfall_at_most": value}))
            else:
                out.append(pm.Judged(key, "PASS", f"within the ratchet {limit}: {said}"))
    return out


# -- the readings of a run --------------------------------------------------------------------------

def positive(value: object) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool) and value > 0


def cost_ratio(metric: str, wz: list[float], ref: list[float]) -> tuple[float, float, float]:
    """D10's cost ratio: wz over upstream when the figure is better lower, upstream over wz when
    better higher, so below 1 is wz ahead either way, with its bootstrap 95% interval."""
    if METRICS[metric][0] == "lower":
        return pm.bootstrap_ratio(wz, ref)
    return pm.bootstrap_ratio(ref, wz)


def readings(cells: list[dict]) -> dict[str, pm.Reading]:
    """Every row a run's repetitions read, as D10 reads them: a repetition the host disturbed is no
    repetition, any other repetition wz lost fails its rows, a reference that lost every repetition
    leaves the rows without a ratio, and fewer than three measured repetitions of an arm give none."""
    groups: dict[str, dict[str, dict]] = {}
    for cell in cells:
        arm = groups.setdefault(cell["cell"], {}).setdefault(cell["arm"], {"figures": [], "lost": []})
        if cell["status"] == "measured":
            arm["figures"].append(cell["figures"])
        elif cell["status"] == "lost" and not cell.get("disturbed"):
            arm["lost"].append(f"r{cell['rep']}: {cell.get('why', 'no reason given')}")
    out: dict[str, pm.Reading] = {}
    for name, arms in groups.items():
        wz, ref = arms.get("W"), arms.get("U")
        if wz is None or ref is None:
            continue
        for metric in metrics_of(name):
            key = f"{name}/{metric}"
            if wz["lost"]:
                out[key] = pm.Reading("wz-lost", f"wz lost {len(wz['lost'])} repetition(s) ({wz['lost'][0]})")
                continue
            if not ref["figures"] and ref["lost"]:
                out[key] = pm.Reading("reference-lost", f"upstream lost every repetition ({ref['lost'][0]})")
                continue
            ws = [f[metric] for f in wz["figures"] if positive(f.get(metric))]
            rs = [f[metric] for f in ref["figures"] if positive(f.get(metric))]
            if len(ws) < pm.MIN_REPS or len(rs) < pm.MIN_REPS:
                out[key] = pm.Reading("too-few", f"{len(ws)} repetition(s) of wz and {len(rs)} of upstream gave "
                                                 f"{metric}, and an interval needs {pm.MIN_REPS} of each")
                continue
            point, lo, hi = cost_ratio(metric, ws, rs)
            out[key] = pm.Reading("ratio", point=point, lo=lo, hi=hi, verdict=pm.verdict_of(lo, hi))
    return out


def size_readings(sizes: dict) -> dict[str, pm.Reading]:
    """A size is one figure per build (D1): its ratio is exact, WIN when wz is smaller."""
    out: dict[str, pm.Reading] = {}
    for name, arms in sizes.items():
        for metric in metrics_of(name):
            key = f"{name}/{metric}"
            wz, ref = arms.get("W"), arms.get("U")
            if not positive(wz) or not positive(ref):
                side = "wz" if not positive(wz) else "upstream"
                out[key] = pm.Reading("too-few", f"the reading has no size of {side}")
                continue
            ratio = wz / ref
            out[key] = pm.Reading("ratio", point=ratio, lo=ratio, hi=ratio, verdict=pm.verdict_of(ratio, ratio))
    return out


def reading_document(cells: list[dict], sizes: dict | None = None, completeness: dict | None = None,
                     record: dict | None = None, not_measured: dict | None = None) -> dict:
    """The one shape of a reading: what the runner writes, what the gate reads (check_reading) and
    what the selftest builds. `cells` is a list of cell records ({cell, arm, rep, status, figures |
    why}), `sizes` maps a size cell to {W, U}, `completeness` maps a completeness cell to {shortfall,
    said}. Nothing is coerced, so a value of the wrong shape reaches check_reading and is refused."""
    return {"schema": READING_SCHEMA, "record": {} if record is None else record, "cells": cells,
            "sizes": {} if sizes is None else sizes, "completeness": {} if completeness is None else completeness,
            "not_measured": {} if not_measured is None else not_measured}


def load_reading(path: pathlib.Path) -> dict:
    try:
        doc = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as why:
        raise pm.Refused(f"{path} cannot be read: {why}") from None
    return check_reading(doc, str(path))


def check_reading(doc: object, where: str) -> dict:
    if not isinstance(doc, dict) or doc.get("schema") != READING_SCHEMA:
        raise pm.Refused(f"{where} is not a reading of schema {READING_SCHEMA}")
    for name, kind in (("cells", list), ("sizes", dict), ("completeness", dict)):
        if not isinstance(doc.get(name), kind):
            raise pm.Refused(f"{where}: `{name}` is not a {kind.__name__}")
    for cell in doc["cells"]:
        if not isinstance(cell, dict) or not {"cell", "arm", "rep", "status"} <= set(cell):
            raise pm.Refused(f"{where}: a cell record lacks one of cell, arm, rep, status: {json.dumps(cell)[:120]}")
    try:
        if doc["cells"] or doc["sizes"]:
            reading_layout(doc)
        cell_layouts(doc)
    except (cpu_layout.Refused, ValueError) as why:
        raise pm.Refused(f"{where}: {why}") from None
    return doc


def cell_layouts(doc: dict) -> dict[str, dict]:
    """The layout of each cell a reading ran on a layout of its own (`record.cell_layouts`), each checked as a
    layout record; none for a reading made before a cell could ask one."""
    record = doc.get("record")
    found = record.get("cell_layouts", {}) if isinstance(record, dict) else {}
    if not isinstance(found, dict):
        raise cpu_layout.Refused("`record.cell_layouts` is not an object of cells")
    return {cell: cpu_layout.check_record(layout, f"the layout of {cell}") for cell, layout in found.items()}


def reading_layout(doc: dict) -> dict:
    """The CPU layout a reading ran on: its record's, or for a reading made before the record, the CPUs of its
    recorded flags (or the flags' old defaults), marked LEGACY."""
    return cpu_layout.recorded(doc.get("record"), LAYOUT_FLAGS, LEGACY_LAYOUT)


# -- the gate ---------------------------------------------------------------------------------------

def grade(doc: dict, rows: dict[str, dict], tolerance: float) -> list[pm.Judged]:
    """Every row of the table and every row the reading has, judged: the performance and size rows
    by D10's judge, the completeness rows by their shortfall, and a filled row that is not locked
    fails while it names no registered debt."""
    found = readings(doc.get("cells", []))
    found.update(size_readings(doc.get("sizes", {})))
    perf_rows = {key: row["held"] for key, row in rows.items() if not is_complete(key)}
    unread = doc.get("not_measured") or {}
    judged = []
    for j in pm.judge(found, perf_rows, tolerance):
        why = no_harness(cell_of(j.key))
        if j.outcome == "NOT-MEASURED" and j.reading is None and why:
            j = dataclasses.replace(j, sentence=f"no harness: {why}")
        elif j.outcome == "NOT-MEASURED" and j.reading is None and cell_of(j.key) in unread:
            j = dataclasses.replace(j, sentence=f"this run could not measure the cell: {unread[cell_of(j.key)]}")
        judged.append(j)
    figures = {name: (int(value["shortfall"]), str(value.get("said", "")))
               for name, value in doc.get("completeness", {}).items()}
    judged += judge_complete(figures, {key: row["held"] for key, row in rows.items() if is_complete(key)},
                             doc.get("not_measured") or {})
    out = []
    for j in judged:
        row = rows.get(j.key)
        locks = j.edit is not None and j.edit.get("locked") is True
        if (row is not None and j.outcome == "PASS" and row["held"] is not None and not is_locked(row["held"])
                and row["debt"] == DEBT_PLACEHOLDER and not locks):
            j = dataclasses.replace(j, outcome="FAIL", sentence=(
                f"{j.sentence}; the row names no registered debt ({DEBT_PLACEHOLDER}): a cell that is no WIN is "
                f"an open-debt item (D5), so file it in the store's inventory and write its debt-<id>"))
        out.append(j)
    return out


def fill_edits(judged: list[pm.Judged], rows: dict[str, dict]) -> dict[str, dict]:
    """The rows a judgement writes, each replacing the row of its key: only rows of the matrix, and
    only the edits the judge prints (a fill, a tighter ratchet, a lock), so a row moves only toward
    WIN. A lock drops a placeholder debt; any other edit keeps the row's debt."""
    wanted = set(population())
    out: dict[str, dict] = {}
    for j in judged:
        if j.edit is None or j.key not in wanted:
            continue
        debt = rows.get(j.key, {}).get("debt", DEBT_PLACEHOLDER)
        registered = isinstance(debt, str) and DEBT_ID.fullmatch(debt) is not None
        if j.edit.get("locked") is True:
            debt = debt if registered else None
        elif not registered:
            debt = DEBT_PLACEHOLDER
        out[j.key] = {"held": j.edit, "debt": debt}
    return out


def print_judged(judged: list[pm.Judged], rows: dict[str, dict], table: str, tolerance: float) -> str:
    outcome = pm.outcome_of(judged)
    counts = {o: sum(j.outcome == o for j in judged) for o in ("PASS", "FAIL", "NOT-MEASURED")}
    print(f"ap-gate: {len(judged)} row(s), {counts['PASS']} pass, {counts['FAIL']} fail, "
          f"{counts['NOT-MEASURED']} not measured (table {table}, tolerance {tolerance})", flush=True)
    harnessless = [j for j in judged if j.outcome == "NOT-MEASURED" and j.sentence.startswith("no harness")]
    for j in judged:
        if j not in harnessless and (j.outcome != "PASS" or j.edit is not None):
            print(f"  {j.outcome} {j.key}: {j.sentence}", flush=True)
    edits = fill_edits(judged, rows)
    if edits:
        print("ap-gate: rows to write into the table's rows (each replaces the row of its key; "
              "ap_matrix.py --fill --write writes them):", flush=True)
        for key, value in edits.items():
            print(f"  {json.dumps(key)}: {json.dumps(value)},", flush=True)
    owed = pm.debts([j for j in judged if not is_complete(j.key)])
    if owed:
        print(f"ap-gate: {len(owed)} row(s) not WIN, the debts, largest ratio first:", flush=True)
        for j in owed:
            print(f"  {j.key}: {j.reading.shown()} ({rows.get(j.key, {}).get('debt', 'no row')})", flush=True)
    short = [j for j in judged if is_complete(j.key) and j.outcome != "NOT-MEASURED"
             and not (j.edit or {}).get("locked") and not is_locked(rows.get(j.key, {}).get("held"))]
    if short:
        print(f"ap-gate: {len(short)} completeness row(s) short of upstream, each a debt:", flush=True)
        for j in short:
            print(f"  {j.key}: {j.sentence} ({rows.get(j.key, {}).get('debt', 'no row')})", flush=True)
    if harnessless:
        cells = sorted({cell_of(j.key) for j in harnessless}, key=lambda c: row_order(f"{c}/{metrics_of(c)[0]}"))
        print(f"ap-gate: {len(harnessless)} row(s) of {len(cells)} cell(s) have no harness, each a debt:", flush=True)
        for cell in cells:
            print(f"  {cell}: {no_harness(cell)}", flush=True)
    print(f"ap-gate: {outcome}", flush=True)
    return outcome


def cmd_gate(reading: pathlib.Path, table: pathlib.Path) -> int:
    try:
        doc = load_reading(reading)
        rows, tolerance = load_table(table)
        judged = grade(doc, rows, tolerance)
    except (KeyError, TypeError, ValueError, pm.Refused) as why:
        print(f"ap-gate: refused: {why}", file=sys.stderr, flush=True)
        return 2
    if doc["cells"] or doc["sizes"]:
        print(f"ap-gate: the reading's layout: {cpu_layout.describe(reading_layout(doc))}", flush=True)
    for cell, layout in sorted(cell_layouts(doc).items()):
        print(f"ap-gate: the layout of {cell}: {cpu_layout.describe(layout)}", flush=True)
    return pm.exit_status([print_judged(judged, rows, str(table), tolerance)])


def cmd_fill(reading: pathlib.Path, table: pathlib.Path, write: bool) -> int:
    try:
        doc = load_reading(reading)
        rows, tolerance = load_table(table)
        edits = fill_edits(grade(doc, rows, tolerance), rows)
    except (KeyError, TypeError, ValueError, pm.Refused) as why:
        print(f"ap-fill: refused: {why}", file=sys.stderr, flush=True)
        return 2
    if not edits:
        print("ap-fill: the reading writes no row", flush=True)
        return 0
    for key, value in edits.items():
        print(f"  {json.dumps(key)}: {json.dumps(value)},", flush=True)
    if write:
        whole = json.loads(table.read_text(encoding="utf-8"))
        whole["rows"].update(edits)
        table.write_text(table_text(whole), encoding="utf-8")
        print(f"ap-fill: {len(edits)} row(s) written into {table}", flush=True)
    return 0


def check_table(path: pathlib.Path) -> int:
    """The committed table's shape, its rows exactly the matrix's population, and each filled
    completeness row held to the figure the tree states now."""
    try:
        rows, tolerance = load_table(path)
    except pm.Refused as why:
        print(f"ap-gate table: refused: {why}", file=sys.stderr)
        return 2
    wanted = population()
    missing = [key for key in wanted if key not in rows]
    extra = sorted(set(rows) - set(wanted))
    for key in missing:
        print(f"  ap-gate table FAIL: no row for {key}, a row of the matrix", file=sys.stderr)
    for key in extra:
        print(f"  ap-gate table FAIL: the row {key} is no row of the matrix", file=sys.stderr)
    if missing or extra:
        return 1
    try:
        figures = completeness_figures()
    except Fatal as why:
        print(f"ap-gate table: refused: a completeness figure cannot be read: {why}", file=sys.stderr)
        return 2
    # A probed row is held by a run's reading (--gate), not by the tree.
    filled = {key: row["held"] for key, row in rows.items()
              if is_complete(key) and kind_of(cell_of(key)) == STATIC and row["held"] is not None}
    held = [j for j in judge_complete(figures, filled) if j.key in filled]
    failed = [j for j in held if j.outcome == "FAIL"]
    for j in failed:
        print(f"  ap-gate table FAIL {j.key}: {j.sentence}", file=sys.stderr)
    for j in held:
        if j.outcome == "PASS" and j.edit is not None:
            print(f"  ap-gate table: {j.key}: {j.sentence}; the row to write: {json.dumps(j.edit)}")
    for key in wanted:
        if is_complete(key) and rows[key]["held"] is None and cell_of(key) in figures:
            value, said = figures[cell_of(key)]
            fill = {"locked": True} if value == 0 else {"shortfall_at_most": value}
            print(f"  ap-gate table: {key} is not filled; the tree reads {json.dumps(fill)} ({said})")
    if failed:
        return 1
    count = sum(row["held"] is not None for row in rows.values())
    harnessless = sum(no_harness(cell_of(key)) is not None for key in rows)
    placeholders = sum(row["debt"] == DEBT_PLACEHOLDER for row in rows.values())
    print(f"  ap-gate table: {len(rows)} row(s), the population of the matrix; {count} filled, "
          f"{len(rows) - count} not yet; {harnessless} with no harness; {placeholders} under {DEBT_PLACEHOLDER} "
          f"(tolerance {tolerance})")
    return 0


# -- the readers of the runner ----------------------------------------------------------------------

def percentile(values: list[float], q: float) -> float:
    """The nearest-rank percentile q (0 < q <= 1) of the values."""
    ordered = sorted(values)
    return ordered[max(1, math.ceil(q * len(ordered))) - 1]


def window_rates(lines: list[str], mark: int) -> list[float]:
    """The rates z_sub_thr reported after the first `mark` lines of its output."""
    return [r for r in (float(m.group(1)) for m in map(BARE_NUMBER.match, lines[mark:]) if m) if r > 0]


def round_size(size: int, subscribers: int) -> int:
    """The messages of one report of z_sub_thr (its -n): a report every few hundred milliseconds at
    the rates each size reaches, so that a window holds enough of them, and fewer per report when
    one publisher's rate is shared by many subscribers."""
    base = 100_000 if size <= 1024 else 2_000
    return max(200, base // subscribers)


def open_gap(stamps: list[tuple[float, str]]) -> float:
    """The microseconds z_put spent opening its session: from its line before the open to its line
    after it, as the lines arrived."""
    for i, (at, line) in enumerate(stamps):
        if line.strip() == "Opening session...":
            for later, text in stamps[i + 1:]:
                if text.startswith("Putting Data"):
                    return (later - at) * 1e6
            break
    raise Lost("z_put did not print its line before and its line after the open")


#: A line of ap_load: `ap <figure> <value>`, and `ap error <why>` before a non-zero exit.
AP_FIGURE = re.compile(r"^ap ([a-z_]+) (\d+(?:\.\d+)?)\s*$")
AP_ERROR = re.compile(r"^ap error (.*)$")


def ap_values(lines: list[str], figure: str) -> list[float]:
    """The values of one figure ap_load printed, in the order it printed them."""
    return [float(m.group(2)) for m in map(AP_FIGURE.match, lines) if m and m.group(1) == figure]


def ap_error(lines: list[str]) -> str | None:
    """Why ap_load gave up, when it said so."""
    for line in lines:
        m = AP_ERROR.match(line)
        if m:
            return m.group(1)
    return None


def window_median(lines: list[str], figure: str) -> float:
    """The median of the rate reports of a window: at least MIN_REPORTS of them, and above 0, since a
    role that delivered nothing over the window gave no figure."""
    reports = ap_values(lines, figure)
    if len(reports) < MIN_REPORTS:
        raise Lost(f"{len(reports)} report(s) of {figure} in the window, fewer than {MIN_REPORTS}")
    median = statistics.median(reports)
    if median <= 0:
        raise Lost(f"the median of {len(reports)} report(s) of {figure} is 0: nothing was delivered")
    return median


def harness_bound(pair: str, router_cpu_s: float, subscriber_cpu_s: float, publisher_cpu_s: float,
                  window_s: float, router_cpus: int, server_cpus: int, client_cpus: int) -> str | None:
    """Why a stream's figure reads the harness rather than the preset, or None. The router pair's figure is the
    router's, so its programs, upstream's in both arms, must have had CPU to spare on both their sides: the
    subscribers on the server side and the publishers on the client side, either of which a small host's layout
    of one core a side can saturate. The API pair's figure is the programs', so its router, zenohd in both arms,
    must have had CPU to spare. A side that used at least SIDE_SATURATED of its CPUs over the window bounded the
    stream, and the cell says so instead of crediting either arm with it."""
    shares = side_shares(router_cpu_s, subscriber_cpu_s, publisher_cpu_s, window_s, router_cpus, server_cpus,
                         client_cpus)
    if pair == "router":
        sides = [("subscribers' (server)", "server", server_cpus), ("publishers' (client)", "client", client_cpus)]
    else:
        sides = [("router", "router", router_cpus)]
    for side, role, cpus in sides:
        share = shares[role]
        if share >= SIDE_SATURATED:
            return (f"the {side} side used {share * 100:.0f}% of its {cpus} CPU(s) over the window, so the stream "
                    f"read that side, not the {pair}'s: give it more CPUs")
    return None


def side_shares(router_cpu_s: float, subscriber_cpu_s: float, publisher_cpu_s: float, window_s: float,
                router_cpus: int, server_cpus: int, client_cpus: int) -> dict[str, float]:
    """Each side's share of its CPUs over a stream's window: the router side, the subscribers' (server) and the
    publishers' (client); 0 for a side of no CPU or a window of no length."""
    def share(used: float, cpus: int) -> float:
        return used / (window_s * cpus) if window_s > 0 and cpus > 0 else 0.0

    return {"router": share(router_cpu_s, router_cpus), "server": share(subscriber_cpu_s, server_cpus),
            "client": share(publisher_cpu_s, client_cpus)}


def run_layouts(given: dict[str, str], cells: list[str], topology: cpu_layout.Topology | None = None
                ) -> tuple[cpu_layout.Layout, dict[str, cpu_layout.Layout], dict[str, str]]:
    """The run's layout (the routed plan, each side held to its flag's CPUs when `given` names them), and of
    `cells` the layout of each that asks a floor (cell_floor) and why each this host cannot hold is refused.
    cpu_layout.Refused when no layout of the plan fits the host at all. This host's topology unless one is
    given."""
    topology = topology or cpu_layout.read_topology()
    roles = tuple(LAYOUT_FLAGS)
    labels = {role: f"--{role}-cpus" for role in roles}
    base = cpu_layout.derive(topology, "routed", roles, given, labels)
    placed: dict[str, cpu_layout.Layout] = {}
    refused: dict[str, str] = {}
    for cell in cells:
        floor = cell_floor(cell)
        if not floor:
            continue
        try:
            placed[cell] = cpu_layout.derive(topology, "routed", roles, given, labels, floor=floor)
        except cpu_layout.Refused as why:
            refused[cell] = f"no layout of this host holds the cell: {why}"
    return base, placed, refused


def record_plan(doc: dict, placed: dict[str, cpu_layout.Layout], refused: dict[str, str]) -> None:
    """A run's plan in its reading: the layout of each cell that asked one of its own, beside the run's
    (`record.cell_layouts`), and each cell this host could not hold as not measured, with why."""
    doc["record"]["cell_layouts"] = {cell: layout.record() for cell, layout in sorted(placed.items())}
    doc["not_measured"].update(refused)


def scaling_cpus(layout: cpu_layout.Layout, cores: int) -> str:
    """The router CPUs of a core-scaling cell of `cores` cores: one CPU of each of the router side's first
    `cores` physical cores, since that many CPUs of SMT siblings would read the threads of fewer cores; Skipped
    when the router side has fewer."""
    have = len(layout.cores("router"))
    if have < cores:
        raise Skipped(f"the router side has {have} physical core(s) and the cell asks {cores}")
    return ",".join(map(str, layout.spread("router")[:cores]))


def cell_width(cell: str) -> int | None:
    """The threads each engine's router reads its faces on in `cell`: a core-scaling cell of N cores names N,
    as the cell reads what each engine makes of the cores it is given, and two threads fill two cores at the
    most; None for every other cell, which reads each engine at its default."""
    _, workload, _, param = cell.split("/")
    return int(param) if workload == "scaling" else None


def router_width(arm: str, width: int) -> dict[str, str]:
    """The environment that has the engine router of `arm` read its faces on `width` threads."""
    variable, text = ENGINE_WIDTH_OF_ARM[arm]
    return {variable: text.format(width=width)}


def flows_figures(sink: list[str], driver: list[str]) -> dict[str, float]:
    """The flows cell from two windows' lines: the sink's median delivery rate under the whole load, and the 99th
    percentile of the round trips of the probes the driver mixed into the paced keys alone (`--paced-only`). Under
    the whole load the publisher holds back on a full queue, so a probe's round trip there is the queue's depth over
    the rate, a figure of the rate already read; over the paced keys it is the router's latency under a thousand
    keys."""
    rtts = ap_values(driver, "rtt_us")
    if len(rtts) < MIN_PROBES:
        raise Lost(f"{len(rtts)} probe round trip(s) in the window, fewer than {MIN_PROBES}")
    return {"msgs_per_s": window_median(sink, "msgs_per_s"), "rtt_p99_us": percentile(rtts, 0.99)}


def query_figures(lines: list[str], queries: int) -> dict[str, float]:
    """The query cell from the getter's output: the percentiles of the queries it timed one at a time,
    every one of them, and the one rate it completed queries at with several outstanding."""
    rtts = ap_values(lines, "query_rtt_us")
    if len(rtts) != queries:
        raise Lost(f"the getter printed {len(rtts)} round trips of {queries}")
    rates = ap_values(lines, "queries_per_s")
    if len(rates) != 1 or rates[0] <= 0:
        raise Lost(f"the getter printed {len(rates)} rate(s) of queries, not one above 0")
    return {"query_rtt_p50_us": percentile(rtts, 0.50), "query_rtt_p99_us": percentile(rtts, 0.99),
            "queries_per_s": rates[0]}


#: A reply upstream's z_get prints, and a sample its z_sub prints.
Z_GET_REPLY = re.compile(r"^>> Received \('([^']*)': '(.*)'\)$")
Z_SUB_SAMPLE = re.compile(r"^>> \[Subscriber\] Received (\w+) \('([^']*)': '(.*)'\)")
#: The zenoh id an admin key names its node by: the one part of it two routers cannot share.
ADMIN_ZID = re.compile(r"^@/[0-9a-f]+/")


def admin_key(key: str) -> str:
    return ADMIN_ZID.sub("@/<zid>/", key)


def plugin_document(plugin: str, port: int, library: str, http_port: int | None) -> dict:
    """The configuration both routers of a plugin cell start on: the router document with zenohd's
    section of the plugin, required (zenohd exits when it cannot load it) and loaded from the library
    beside it. The storage manager hosts one storage of the memory volume; the REST plugin serves HTTP
    on the loopback."""
    section: dict = {"__required__": True, "__path__": library}
    if plugin == "storage_manager":
        section["storages"] = {"ap": {"key_expr": f"{STORE}/**", "volume": "memory"}}
    else:
        section["http_port"] = f"127.0.0.1:{http_port}"
    return dict(router_document(port, None), plugins={plugin: section})


def z_get_answer(text: str, keys_only: bool = False) -> str:
    """What one z_get received, comparable across the two routers: its replies sorted, each
    `key: value`, or for an admin query only the keys (the values carry each implementation's
    version), the zenoh id in an admin key replaced."""
    found = sorted(admin_key(m.group(1)) if keys_only else f"{m.group(1)}: {m.group(2)}"
                   for m in map(Z_GET_REPLY.match, text.splitlines()) if m)
    return "; ".join(found) if found else f"{FAILED}no reply"


def z_sub_answer(text: str) -> str:
    """What one z_sub received, in the order it arrived: each `KIND key: value`."""
    found = [f"{m.group(1)} {m.group(2)}: {m.group(3)}" for m in map(Z_SUB_SAMPLE.match, text.splitlines()) if m]
    return "; ".join(found) if found else f"{FAILED}nothing delivered"


def http_answer(status: int, content_type: str, body: bytes, keys_only: bool = False) -> str:
    """One HTTP exchange with the REST plugin, comparable across the two routers: its status and its
    body, with what each run mints dropped (a sample's timestamp, the zenoh id of an admin key) and,
    for an admin query, only the keys kept. A status that is no success shows no behaviour."""
    text = body.decode("utf-8", errors="replace")
    if content_type.split(";")[0].strip() == "application/json":
        try:
            doc = json.loads(text)
        except ValueError:
            doc = None
        if isinstance(doc, list) and all(isinstance(item, dict) for item in doc):
            rows: list[object] = []
            for item in doc:
                kept = {k: v for k, v in item.items() if k != "timestamp"}
                if "key" in kept:
                    kept["key"] = admin_key(str(kept["key"]))
                rows.append(kept["key"] if keys_only and "key" in kept else kept)
            text = json.dumps(sorted(rows, key=lambda row: json.dumps(row, sort_keys=True)), sort_keys=True)
    said = f"{status} {text}".rstrip()
    return said if 200 <= status < 300 else FAILED + said


def http_exchange(port: int, method: str, path: str, body: bytes | None = None, keys_only: bool = False) -> str:
    """One request to a REST plugin on the loopback, answered as http_answer reads it; no connection is
    an answer too, one that shows no behaviour."""
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        connection.request(method, path, body=body, headers={"Content-Type": "text/plain"} if body else {})
        response = connection.getresponse()
        return http_answer(response.status, response.getheader("Content-Type", ""), response.read(), keys_only)
    except (OSError, http.client.HTTPException) as why:
        return f"{FAILED}{type(why).__name__}: {why}"
    finally:
        connection.close()


def plugin_shortfall(plugin: str, answers: dict[str, dict[str, str]]) -> tuple[int, str, dict]:
    """A plugin cell's figure: the checks the wz router (W) answers unlike zenohd (U), what that says,
    and both answers of each check. Lost when zenohd showed nothing in a check, since such a check
    would measure nothing and agreeing with it would be no completeness."""
    checks = PLUGIN_CHECKS[plugin]
    ref, wz = answers["U"], answers["W"]
    for name in checks:
        said = ref.get(name, f"{FAILED}no answer")
        if said.startswith(FAILED):
            raise Lost(f"zenohd showed nothing in the check {name} of {plugin}: {said}")
    short = [name for name in checks if wz.get(name) != ref[name]]
    table = {name: {"U": ref[name], "W": wz.get(name, f"{FAILED}no answer"), "same": name not in short}
             for name in checks}
    return len(short), (f"{len(checks) - len(short)} of {len(checks)} checks of zenohd's {plugin} configuration "
                        f"answer on the wz router as on zenohd; the rest: {short_list(short)}"), table


def vm_rss_kib(status: str) -> int | None:
    """The resident set of /proc/<pid>/status text, in KiB."""
    m = re.search(r"^VmRSS:\s+(\d+)\s+kB", status, re.M)
    return int(m.group(1)) if m else None


def upstream_release_profile(manifest: str) -> dict[str, str]:
    """The [profile.release] of upstream's root manifest as the CARGO_PROFILE_RELEASE_* environment
    that builds the wz router with the same profile (lto, codegen-units, opt-level, panic, debug)."""
    m = re.search(r"(?ms)^\[profile\.release\]\n(.*?)(?=^\[|\Z)", manifest)
    env: dict[str, str] = {}
    for line in (m.group(1) if m else "").splitlines():
        line = line.split("#", 1)[0].strip()
        if "=" not in line:
            continue
        key, value = (part.strip() for part in line.split("=", 1))
        env["CARGO_PROFILE_RELEASE_" + key.upper().replace("-", "_")] = value.strip('"')
    return env


def router_document(port: int, connect: int | None) -> dict:
    """The configuration both routers start on: a router listening on the loopback, multicast
    scouting off so that no node of another run on the host joins, and the router it dials."""
    doc: dict = {"mode": "router", "listen": {"endpoints": [f"tcp/127.0.0.1:{port}"]},
                 "scouting": {"multicast": {"enabled": False}}}
    if connect is not None:
        doc["connect"] = {"endpoints": [f"tcp/127.0.0.1:{connect}"]}
    return doc


def peer_args(role: str, port: int) -> list[str]:
    return ["-m", "peer", "-l" if role == "listen" else "-e", f"tcp/127.0.0.1:{port}", "--no-multicast-scouting"]


def client_args(port: int) -> list[str]:
    return ["-m", "client", "-e", f"tcp/127.0.0.1:{port}", "--no-multicast-scouting"]


def client_arm(pair: str, arm: str) -> str:
    """The arm of the programs around the router: upstream's in the router pair, the cell's in the
    API pair."""
    return "U" if pair == "router" else arm


def router_arm(pair: str, arm: str) -> str:
    """The arm of the router: the cell's in the router pair, zenohd in the API pair."""
    return arm if pair == "router" else "U"


def router_argv(arm: str, doc: pathlib.Path, port: int, connect: int | None, engines: bool) -> list[str]:
    """What a router of `arm` is started with on the document `doc`: zenohd's -c, the wz router's
    --config, and in the engine form router_node's serve with the endpoints the document names, which
    it holds the library to have read."""
    if not engines:
        return ["-c" if arm == "U" else "--config", str(doc)]
    argv = ["serve", "--config", str(doc), "--listen", f"tcp/127.0.0.1:{port}"]
    if connect is not None:
        argv += ["--connect", f"tcp/127.0.0.1:{connect}"]
    return argv


def ready_zid(text: str) -> str | None:
    """The zid router_node said it serves as, once its checks held; None before it said so."""
    found = ROUTER_READY.search(text)
    return found.group(1) if found else None


def engine_cells(cells: list[str]) -> list[str]:
    """The cells of a run of the engine form, refused (ValueError) when the selection names a cell the
    router's swap is not read on, whose figure no table would take."""
    wanted = {cell for cell, _ in ENGINE_SWAP_CELLS.values()}
    other = [cell for cell in cells if cell not in wanted]
    if other:
        raise ValueError(f"--router-engines measures the cells of the router's swap alone "
                         f"({ENGINE_SWAP_TABLE.relative_to(ROOT)}); {', '.join(other)} is not one")
    return cells


def engine_swap_figures(records: list[dict], run_name: str, table: dict) -> dict:
    """The cells of the router's swap a run measured, in the shape `engine_swap_perf_gate.py --fill`
    puts in ENGINE_SWAP_TABLE: each the table's cell (`table`, parsed) with the median of the run's
    repetitions on the tokio engine (arm U) and on the cooperative one (arm W), the ratio of the
    second to the first, its 95% bootstrap interval (`kit_compare.bootstrap_ratio`, as a parity
    run's rows hold it), the repetitions of each, and the run's name. A cell the run read on either
    engine fewer times than an interval is drawn from is listed with why instead."""
    import engine_swap_perf_gate as esg
    import kit_compare

    swap = next(name for name, s in table["swaps"].items() if s["router"])
    out: dict = {"run": run_name, "swaps": {swap: {}}, "not_measured": {}}
    for name, (cell, metric) in ENGINE_SWAP_CELLS.items():
        ran = [r for r in records if r["cell"] == cell]
        if not ran:
            continue
        by_arm = {arm: [r["figures"][metric] for r in ran if r["arm"] == arm and r["status"] == "measured"
                        and metric in r.get("figures", {})] for arm in ARMS}
        short = [ENGINE_OF_ARM[arm] for arm in ARMS if len(by_arm[arm]) < esg.MIN_BOOTS]
        if short:
            out["not_measured"][name] = (f"{cell} has fewer than {esg.MIN_BOOTS} measured repetitions "
                                         f"on {' or '.join(short)}, the fewest an interval is drawn from")
            continue
        tokio, coop = by_arm["U"], by_arm["W"]
        ratio, low, high = kit_compare.bootstrap_ratio(coop, tokio)
        row = esg.read_cell(
            table["swaps"][swap]["cells"][name], tokio=statistics.median(tokio),
            coop=statistics.median(coop), ratio=round(ratio, esg.RATIO_PLACES),
            interval=[round(low, esg.RATIO_PLACES), round(high, esg.RATIO_PLACES)],
            boots={"tokio": len(tokio), "coop": len(coop)}, run=run_name)
        try:
            esg.measured_cell(f"swap {swap}, cell {name}", row)
        except esg.Malformed as why:
            out["not_measured"][name] = f"{cell} read figures the table cannot hold: {why}"
            continue
        out["swaps"][swap][name] = row
    return out


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def resolve_upstream(resolver=None, at_pin=None, version: str | None = None) -> pathlib.Path:
    """The pinned upstream tree, from upstream_root() and no other resolver, at UPSTREAM_VERSION and
    no other version. Refused when there is none."""
    if resolver is None or at_pin is None or version is None:
        import upstream_citation_anchor_gate as anchors
        import upstream_feature_census as ufc

        resolver = resolver or anchors.upstream_root
        at_pin = at_pin or anchors.checkout_at_pin
        version = version or ufc.UPSTREAM_VERSION
    root = resolver()
    if root is None:
        raise Refusal(f"upstream_root() found no checkout of zenoh {version} "
                      f"(scripts/lib/upstream_citation_anchor_gate.py); the matrix compares with that version only")
    if not at_pin(root, version):
        raise Refusal(f"{root} is not a checkout of zenoh {version}")
    return pathlib.Path(root)


def artifact_of(report: str, name: str, kind: str) -> pathlib.Path | None:
    """The executable of the target `name` of the kind `kind` (bin, example) a cargo JSON report names."""
    for line in report.splitlines():
        if not line.startswith("{"):
            continue
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        target = msg.get("target") or {}
        if (msg.get("reason") == "compiler-artifact" and target.get("name") == name
                and kind in target.get("kind", []) and msg.get("executable")):
            return pathlib.Path(msg["executable"])
    return None


# -- the runner -------------------------------------------------------------------------------------

def capture(argv: list[str], log: pathlib.Path, env: dict[str, str] | None = None,
            cwd: pathlib.Path = ROOT) -> str:
    """Run a build step: its standard output is returned and its errors kept in the log. A failure
    refuses the run."""
    full = dict(os.environ)
    full.update(env or {})
    with log.open("w", encoding="utf-8") as err:
        done = subprocess.run(argv, cwd=cwd, env=full, stdout=subprocess.PIPE, stderr=err, text=True, check=False)
    if done.returncode != 0:
        raise Refusal(f"{' '.join(argv)} failed with exit {done.returncode} (see {log})")
    return done.stdout


def build(run: pathlib.Path, arms: dict[str, pathlib.Path] | None = None) -> tuple[dict[str, pathlib.Path], dict]:
    """Both sides of both pairs, built on this host into run/bin: the API arms from upstream's
    examples package generated over the tree upstream_root() resolves, zenohd as Layer Z provisions
    it at UPSTREAM_VERSION (its version asserted from the binary), the wz router with upstream's
    release profile, and the heap shim. The engine form, whose `arms` are the directories
    `engine-arm` built by arm, builds upstream's programs of arm U alone, which surround the router
    in both its arms, and the router node of each engine (`engine_routers`) in place of zenohd and
    the wz router."""
    import upstream_feature_census as ufc
    import z8_upstream_suite as z8
    from artifact_root import artifact

    engines = arms is not None
    version = ufc.UPSTREAM_VERSION
    root = resolve_upstream()
    bins = run / "bin"
    logs = run / "build"
    bins.mkdir(parents=True, exist_ok=True)
    logs.mkdir(parents=True, exist_ok=True)
    capture(["bash", "scripts/provision-kconfiglib.sh"], logs / "kconfiglib.log")
    preset = capture(["python3", "-I", "scripts/lib/wz_config.py", "--original-features", "zenoh"], logs / "preset.log")
    m = re.search(r"--features (\S+)", preset)
    core = m.group(1) if m else ""
    for arm, side in (("stock", "U"),) if engines else (("stock", "U"), ("wz", "W")):
        pkg = artifact(f"target/ap-matrix/examples-{arm}")
        capture(["python3", "-I", "scripts/lib/z8_upstream_suite.py", "examples", "--arm", arm,
                 "--core-features", core], logs / f"generate-{arm}.log",
                {"Z8_UPSTREAM_SRC": str(root), "Z8_OUT": str(pkg)})
        report = capture(["cargo", "build", "--release", "--target-dir", str(pkg / "target"),
                          *[w for p in (*PROGRAMS, LOAD) for w in ("--example", p)],
                          "--message-format", "json-render-diagnostics"], logs / f"build-{arm}.log", cwd=pkg)
        for program in (*PROGRAMS, LOAD):
            exe = z8.executable_of(report, program)
            if exe is None:
                raise Refusal(f"the {arm} examples built no {program} (see {logs / f'build-{arm}.log'})")
            shutil.copy2(exe, bins / f"{program}_{side}")
    record: dict = {"upstream_version": version, "upstream_root": str(root), "api_core_features": core}
    if arms is not None:
        record.update(engine_routers(bins, logs, arms))
    else:
        capture(["bash", "scripts/build-zenohd.sh"], logs / "zenohd.log", {"ZENOHD_VERSION": version})
        zenohd = artifact("target/zenohd/zenohd")
        said = capture([str(zenohd), "--version"], logs / "zenohd-version.log").strip()
        if version not in said:
            raise Refusal(f"{zenohd} answers {said!r}, not zenoh {version}: the matrix compares with that version only")
        shutil.copy2(zenohd, bins / "router_U")
        plugins = [lib for lib in PLUGIN_LIBRARIES.values() if (zenohd.parent / lib).is_file()]
        for library in plugins:
            shutil.copy2(zenohd.parent / library, bins / library)
        profile = upstream_release_profile((root / "Cargo.toml").read_text(encoding="utf-8"))
        target = artifact("target/ap-matrix/router")
        report = capture(["cargo", "build", "--release", "-p", "wz-ap-demo", "--features", ",".join(ROUTER_FEATURES),
                          "--target-dir", str(target), "--message-format", "json-render-diagnostics"],
                         logs / "build-router.log", profile, cwd=ROOT / "crates")
        exe = artifact_of(report, "wz-ap-demo", "bin")
        if exe is None:
            raise Refusal(f"the wz router built no wz-ap-demo (see {logs / 'build-router.log'})")
        shutil.copy2(exe, bins / "router_W")
        record.update({"zenohd": said, "router_features": list(ROUTER_FEATURES), "router_profile": profile,
                       "plugin_libraries": plugins})
    capture(["cc", "-O2", "-shared", "-fPIC", "-o", str(bins / "heap_peak.so"), str(HERE / "heap_peak.c")],
            logs / "heap-shim.log")
    capture(["cc", "-O2", "-o", str(bins / "fork_rss"), str(HERE / "fork_rss.c")], logs / "fork-rss.log")
    record["rustc"] = capture(["rustc", "-V"], logs / "rustc.log", cwd=ROOT / "crates").strip()
    return given_bins(bins, engines), record


def library_of(report: str, name: str) -> pathlib.Path | None:
    """The shared library of the cdylib target `name` a cargo JSON report names."""
    for line in report.splitlines():
        if not line.startswith("{"):
            continue
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        target = msg.get("target") or {}
        if msg.get("reason") == "compiler-artifact" and target.get("name") == name and "cdylib" in target.get(
                "kind", []):
            for path in msg.get("filenames", []):
                if path.endswith(".so"):
                    return pathlib.Path(path)
    return None


def zenoh_c_headers(logs: pathlib.Path) -> tuple[pathlib.Path, pathlib.Path]:
    """zenoh-c's oracle source and its install without unstable doors, made here as
    `scripts/pico-compare.sh parity c` makes them: the headers an arm is laid out for and
    router_node.c is compiled against."""
    import zenoh_c_archive_arm
    from artifact_root import artifact

    ref = zenoh_c_archive_arm.oracle_source()
    prefix = artifact("target/zenoh-c-nounstable")
    if not (ref / "examples" / "z_ping.c").is_file():
        # The zenoh-c fixture, unless the caller names its own oracle (install-zenoh-c.sh).
        capture(["bash", "scripts/install-zenoh-c.sh"], logs / "zenoh-c-source.log")
    capture(["bash", "scripts/install-zenoh-c-arm.sh", "nounstable", str(prefix)], logs / "zenoh-c.log",
            {"WZ_ZENOH_C_REF": str(ref)})
    return ref, prefix


def header_digest(prefix: pathlib.Path) -> str:
    """The SHA-256 of the layout header of zenoh-c's install at `prefix` (LAYOUT_HEADER)."""
    return hashlib.sha256((prefix / LAYOUT_HEADER).read_bytes()).hexdigest()


def parse_engine_arms(text: str) -> dict[str, pathlib.Path]:
    """`U=DIR,W=DIR` as the directory of each arm; ValueError unless it names each of ARMS once."""
    arms: dict[str, pathlib.Path] = {}
    for part in (p.strip() for p in text.split(",") if p.strip()):
        arm, sep, where = part.partition("=")
        if not sep or arm not in ARMS or not where:
            raise ValueError(f"--engine-arms takes {','.join(f'{a}=DIR' for a in ARMS)}, not {part!r}")
        if arm in arms:
            raise ValueError(f"--engine-arms names arm {arm} twice")
        arms[arm] = pathlib.Path(where)
    missing = [arm for arm in ARMS if arm not in arms]
    if missing:
        raise ValueError(f"--engine-arms names no directory of arm {', '.join(missing)}")
    return arms


def engine_arm_problems(records: dict[str, dict], headers: str) -> list[str]:
    """What keeps the arms `engine-arm` recorded (`records`, by arm) from being read against each
    other here: each carries the router node and its own engine's feature and not the other arm's
    (ENGINE_FEATURE_OF_ARM), and each is laid out for the headers of digest `headers` that
    router_node.c is compiled against here."""
    found = []
    for arm in ARMS:
        record = records.get(arm)
        if record is None:
            found.append(f"arm {arm} has no record")
            continue
        features = set(str(record.get("features", "")).split(","))
        own = ENGINE_FEATURE_OF_ARM[arm]
        other = [ENGINE_FEATURE_OF_ARM[a] for a in ARMS if a != arm]
        if own not in features:
            found.append(f"arm {arm} ({record.get('commit', '?')}) is built without {own}, the feature of "
                         f"{ENGINE_OF_ARM[arm]}")
        found += [f"arm {arm} ({record.get('commit', '?')}) is built with {f}, the other arm's engine"
                  for f in other if f in features]
        if "router-node" not in features:
            found.append(f"arm {arm} ({record.get('commit', '?')}) is built without router-node")
        if record.get("headers") != headers:
            found.append(f"arm {arm} ({record.get('commit', '?')}) is laid out for zenoh-c headers of digest "
                         f"{record.get('headers')}, and router_node.c is compiled here against {headers}")
    return found


#: The program run in an arm's tree that prints that tree's ENGINE_ROUTER_CASE as its build names it:
#: argv[1] the case, argv[2] the capabilities added to it. The tree's own definition is read, since the
#: features of a case are a fact of the tree it is built from.
CASE_OF_TREE = """import json, sys
sys.path.insert(0, "scripts/lib")
import capability_cost_gate as ccg
case = {c.id: c for c in ccg.CASES}.get(sys.argv[1])
if case is None or case.features is None:
    sys.exit(f"{sys.argv[1]} is no size case with features of its own in capability_cost_gate.py")
added = [f for f in sys.argv[2].split(",") if f]
print(json.dumps({"package": ccg.artifact_package(case.package),
                  "features": ccg.artifact_features(case.package, ",".join((case.features, *added))),
                  "profile": case.profile}))
"""


def engine_arm(src: pathlib.Path, into: pathlib.Path, commit: str) -> dict:
    """One arm of the engine form: wz-capi-c's shared library built from the tree `src` (of
    `commit`) into `into`, with the package, features and profile of that tree's own
    ENGINE_ROUTER_CASE and ENGINE_ROUTER_CAPABILITIES and the layout that tree's wz_config.py reads
    off the headers of zenoh-c's install made here. It is built in a writable copy of the tree, whose
    pending ABI records are numbered first, as `scripts/pico-compare.sh` builds a tree as it
    lands. Writes into/ENGINE_ARM_LIBRARY and into/ENGINE_ARM_RECORD and returns the record."""
    from artifact_root import artifact

    if not (src / "crates" / "wz-capi-c" / "Cargo.toml").is_file() \
            or not (src / "scripts" / "lib" / "capability_cost_gate.py").is_file():
        raise Refusal(f"{src} holds no tree of this repository with the C library")
    if into.exists() and any(into.iterdir()):
        raise Refusal(f"{into} is not empty; an arm is built into a directory of its own")
    logs = into / "build"
    logs.mkdir(parents=True, exist_ok=True)
    ref, prefix = zenoh_c_headers(logs)
    with tempfile.TemporaryDirectory(prefix="ap-matrix-arm-") as work:
        tree = pathlib.Path(work) / "tree"
        shutil.copytree(src, tree, symlinks=True)
        for here, dirs, files in os.walk(tree):
            for name in (*dirs, *files):
                path = pathlib.Path(here) / name
                if not path.is_symlink():
                    path.chmod(path.stat().st_mode | 0o200)
        register = tree / "scripts" / "lib" / "abi_register.py"
        if register.is_file() and capture(["python3", "-I", "-B", str(register), "--pending"],
                                          logs / "abi-pending.log", cwd=tree).strip():
            capture(["python3", "-I", "-B", str(register), "generate"], logs / "abi-generate.log", cwd=tree)
        capture(["bash", "scripts/provision-kconfiglib.sh"], logs / "kconfiglib.log", cwd=tree)
        case = json.loads(capture(["python3", "-I", "-c", CASE_OF_TREE, ENGINE_ROUTER_CASE,
                                   ",".join(ENGINE_ROUTER_CAPABILITIES)], logs / "case.log", cwd=tree))
        layout = capture(["python3", "-I", "scripts/lib/wz_config.py", "--drop-in-features", "c",
                          str(prefix / LAYOUT_HEADER)], logs / "layout.log", cwd=tree).split()
        target = artifact(f"target/ap-matrix/router-arm-{commit[:12]}")
        report = capture(["cargo", "build", "--profile", case["profile"], "-p", case["package"],
                          "--no-default-features", "--features", case["features"], *layout, "--target-dir",
                          str(target), "--message-format", "json-render-diagnostics"],
                         logs / "build.log", cwd=tree / "crates")
        lib = library_of(report, "wz_capi_c")
        if lib is None:
            raise Refusal(f"{case['package']} of {commit} built no shared library (see {logs / 'build.log'})")
        shutil.copy2(lib, into / ENGINE_ARM_LIBRARY)
        rustc = capture(["rustc", "-V"], logs / "rustc.log", cwd=tree / "crates").strip()
    record = {"commit": commit, "case": ENGINE_ROUTER_CASE, **case, "layout": layout, "rustc": rustc,
              "headers": header_digest(prefix), "zenoh_c_ref": str(ref)}
    (into / ENGINE_ARM_RECORD).write_text(json.dumps(record, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    return record


def engine_routers(bins: pathlib.Path, logs: pathlib.Path, arms: dict[str, pathlib.Path]) -> dict:
    """router_U and router_W of the engine form: router_node.c compiled against zenoh-c's headers and
    linked against the library `engine-arm` built for the arm in `arms`, refused unless the two
    differ in their engine and are laid out for these headers (`engine_arm_problems`), so the one
    thing the two differ in is the engine."""
    _, prefix = zenoh_c_headers(logs)
    records = {}
    for arm, where in arms.items():
        held = where / ENGINE_ARM_RECORD
        if not held.is_file() or not (where / ENGINE_ARM_LIBRARY).is_file():
            raise Refusal(f"{where} holds no arm engine-arm built ({ENGINE_ARM_RECORD}, {ENGINE_ARM_LIBRARY})")
        records[arm] = json.loads(held.read_text(encoding="utf-8"))
    problems = engine_arm_problems(records, header_digest(prefix))
    if problems:
        raise Refusal("the engine arms are not one pair: " + "; ".join(problems))
    for arm, where in arms.items():
        lib = bins / f"lib-{arm}"
        lib.mkdir(exist_ok=True)
        shutil.copy2(where / ENGINE_ARM_LIBRARY, lib / ENGINE_ARM_LIBRARY)
        capture(["cc", "-std=gnu11", "-O2", str(ROUTER_NODE), f"-I{prefix / 'include'}", "-o",
                 str(bins / f"router_{arm}"), f"-L{lib}", "-lwz_capi_c", f"-Wl,-rpath,{lib}", "-lpthread"],
                logs / f"router-node-{arm}.log")
    return {"router_arms": records}


def given_bins(directory: pathlib.Path, engines: bool = False) -> dict[str, pathlib.Path]:
    """The programs a run measures, from a directory of an earlier build; refused when one lacks. zenohd's
    plugin libraries are taken when they are there and not asked for: without one, its plugin cell is
    not measured and the others are. The engine form asks upstream's programs of arm U alone, which
    surround both its routers."""
    sides = ("U",) if engines else ARMS
    names = ([f"{p}_{a}" for p in (*PROGRAMS, LOAD) for a in sides] + [f"router_{a}" for a in ARMS]
             + ["heap_peak.so", "fork_rss"])
    missing = [n for n in names if not (directory / n).is_file()]
    if missing:
        raise Refusal(f"{directory} lacks {', '.join(missing)}")
    found = {n: directory / n for n in names}
    found.update({lib: directory / lib for lib in PLUGIN_LIBRARIES.values() if (directory / lib).is_file()})
    return found


@dataclasses.dataclass
class Stream:
    """What one run of upstream's throughput programs read: each subscriber's median rate over the
    window, the CPU seconds the routers and the programs used in it, and the processes."""

    rates: list[float]
    cpu_routers: float
    cpu_clients: float
    window_s: float
    routers: list[Process]
    clients: list[Process]
    cpu_subscribers: float = 0.0

    @property
    def delivered(self) -> float:
        return sum(self.rates)

    def own(self) -> float:
        return sum(p.own_seconds() for p in self.routers + self.clients)


def heap_peak(proc: Process) -> int:
    """The heap peak the shim wrote for a process (heap_peak.c), in bytes."""
    path = proc.out_path.with_suffix(".heap")
    data = path.read_bytes() if path.exists() else b""
    if len(data) < 16:
        raise Lost(f"{proc.out_path.name} left no heap figures (was the shim preloaded?)")
    return struct.unpack("<qq", data[:16])[0]


class Runner:
    def __init__(self, args: argparse.Namespace, run: pathlib.Path, bins: dict[str, pathlib.Path],
                 layout: cpu_layout.Layout, cell_layouts: dict[str, cpu_layout.Layout] | None = None):
        self.args = args
        # The run's layout, the layout of each cell that asked one of its own, and the layout of the cell being
        # measured, whose sides every program of that cell is started on.
        self.base = layout
        self.cell_layouts = dict(cell_layouts or {})
        self.layout = layout
        self.bins = bins
        self.logs = run / "logs"
        self.logs.mkdir(parents=True, exist_ok=True)
        self.sizes = run / "sizes"
        self.serial = 0
        self.engines = bool(getattr(args, "router_engines", False))
        # The threads the engine routers of the cell being measured are told to read their faces on: a
        # core-scaling cell's cores, None where the cell leaves each engine its own default.
        self.width: int | None = None
        # The CPU seconds of the processes a timed run starts beside its workload (an engine
        # router's probe), counted as the run's own and not as something else on its CPUs.
        self.side_s = 0.0
        # Each side's share of its CPUs over the last stream's window (side_shares), kept with the repetition.
        self.sides: dict[str, float] | None = None

    @property
    def cpus(self) -> list[int]:
        """The measured CPUs of the layout of the cell being measured."""
        return self.layout.measured()

    def side(self, role: str) -> str:
        """The CPUs of one side of the layout of the cell being measured."""
        return self.layout.spec(role)

    def place(self, cell: str) -> None:
        """Puts the cell's own layout in force, or the run's when it asked none, and the width the cell's
        engine routers are told."""
        self.layout = self.cell_layouts.get(cell, self.base)
        self.width = cell_width(cell) if self.engines else None

    def log(self, label: str) -> pathlib.Path:
        self.serial += 1
        return self.logs / f"{self.serial:05d}.{label}.out"

    def start(self, program: str, arm: str, argv: list[str], cpus: str, label: str, heap: bool = False,
              also: dict[str, str] | None = None) -> Process:
        """`program` of `arm` on `cpus`, with the environment `also` names over the run's own."""
        out = self.log(label)
        env = dict(also or {})
        if heap:
            env.update(LD_PRELOAD=str(self.bins["heap_peak.so"]), HEAP_PEAK_FILE=str(out.with_suffix(".heap")))
        return Process([str(self.bins[f"{program}_{arm}"]), *argv], cpus, out, env, str(self.bins["fork_rss"]))

    def router(self, arm: str, port: int, connect: int | None, label: str, cpus: str | None = None,
               heap: bool = False, document: dict | None = None) -> Process:
        doc = self.logs / f"{label}.json5"
        doc.write_text(json.dumps(router_document(port, connect) if document is None else document),
                       encoding="utf-8")
        argv = router_argv(arm, doc, port, connect, self.engines)
        named = router_width(arm, self.width) if self.engines and self.width is not None else None
        proc = self.start("router", arm, argv, cpus or self.side("router"), label, heap, named)
        deadline = time.monotonic() + ROUTER_WAIT_S
        while True:
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                    break
            except OSError:
                pass
            if proc.cpu_seconds() is None or time.monotonic() > deadline:
                proc.stop()
                raise Lost(f"the router of arm {arm} did not listen on {port} ({pm.last_words(proc.text())})")
            time.sleep(0.1)
        if self.engines:
            self.engine_ready(proc, arm, port, label)
        return proc

    def engine_ready(self, proc: Process, arm: str, port: int, label: str) -> None:
        """An engine router that listens, held to what router_node checks: lost unless it says it is
        ready (the library read the document as written, and a router it dials answered as one), and
        a client of its port, in a process of its own, finds the router of the zid it serves as."""
        deadline = time.monotonic() + READY_WAIT_S
        while (zid := ready_zid(proc.text())) is None:
            if proc.cpu_seconds() is None or time.monotonic() > deadline:
                proc.stop()
                raise Lost(f"the router of arm {arm} did not say it is ready ({pm.last_words(proc.text())})")
            time.sleep(0.05)
        probe = Process([str(self.bins[f"router_{arm}"]), "probe", "--connect", f"tcp/127.0.0.1:{port}",
                         "--zid", zid], self.side("client"), self.log(f"{label}.probe"), {})
        ended = probe.reap(CLIENT_BOUND_S)
        if not ended:
            probe.stop()
        self.side_s += probe.own_seconds()
        probe.out.close()
        if not ended or probe.popen.returncode != 0:
            proc.stop()
            said = pm.last_words(probe.text())
            raise Lost(f"a client of the router of arm {arm} did not find it as the router it serves as ({said})")

    def routers(self, pair: str, topo: str, arm: str, label: str, cpus: str | None = None,
                heap: bool = False) -> tuple[list[Process], int, int]:
        """The routers of a topology (none, one, or two linked), and the ports the publishing and the
        subscribing programs dial."""
        if topo == "p2p":
            return [], 0, 0
        first = free_port()
        procs = [self.router(router_arm(pair, arm), first, None, f"{label}.router1", cpus, heap)]
        if topo == "r1":
            return procs, first, first
        try:
            last = free_port()
            procs.append(self.router(router_arm(pair, arm), last, first, f"{label}.router2", cpus, heap))
        except Lost:
            procs[0].stop()
            raise
        time.sleep(LINK_S)
        return procs, first, last

    def stream(self, pair: str, topo: str, arm: str, label: str, size: int, subs: int = 1, pubs: int = 1,
               cpus: str | None = None, heap: str = "") -> Stream:
        """z_sub_thr and z_pub_thr of the cell's arm around its routers: after the warm-up, each
        subscriber's reports over the window, and the CPU of the routers and of the programs."""
        ca = client_arm(pair, arm)
        routers, pub_port, sub_port = self.routers(pair, topo, arm, label, cpus, heap == "router")
        subscribers: list[Process] = []
        publishers: list[Process] = []
        try:
            port = free_port()
            for i in range(subs):
                where = peer_args("listen", port) if topo == "p2p" else client_args(sub_port)
                subscribers.append(self.start("z_sub_thr", ca, ["-s", "1000000", "-n", str(round_size(size, subs)),
                                                                *where], self.side("server"), f"{label}.sub{i}",
                                              heap == "clients"))
            time.sleep(SETTLE_S)
            for i in range(pubs):
                where = peer_args("connect", port) if topo == "p2p" else client_args(pub_port)
                publishers.append(self.start("z_pub_thr", ca, [str(size), *where], self.side("client"),
                                             f"{label}.pub{i}", heap == "clients"))
            time.sleep(self.args.warmup_s)
            marks = [len(p.text().splitlines()) for p in subscribers]
            cpu0 = [p.cpu_seconds() for p in routers + subscribers + publishers]
            t0 = time.monotonic()
            time.sleep(self.args.window_s)
            cpu1 = [p.cpu_seconds() for p in routers + subscribers + publishers]
            window = time.monotonic() - t0
            texts = [p.text().splitlines() for p in subscribers]
        finally:
            for p in publishers + subscribers + routers[::-1]:
                p.stop()
        ended = [p for p, a, b in zip(routers + subscribers + publishers, cpu0, cpu1) if a is None or b is None]
        if ended:
            more = f" and {len(ended) - 1} other program(s)" if len(ended) > 1 else ""
            raise Lost(f"{ended[0].out_path.name} ended inside the window ({pm.last_words(ended[0].text())}){more}")
        rates = []
        for i, (lines, mark) in enumerate(zip(texts, marks)):
            reports = window_rates(lines, mark)
            if len(reports) < MIN_REPORTS:
                raise Lost(f"subscriber {i} reported {len(reports)} rates in the window, fewer than {MIN_REPORTS}")
            rates.append(statistics.median(reports))
        used = [b - a for a, b in zip(cpu0, cpu1)]
        return Stream(rates, sum(used[:len(routers)]), sum(used[len(routers):]), window, routers,
                      subscribers + publishers, sum(used[len(routers):len(routers) + len(subscribers)]))

    def pingpong(self, pair: str, topo: str, arm: str, label: str, size: int) -> tuple[list[float], list[Process]]:
        """z_pong and z_ping of the cell's arm around its routers: the round trips z_ping printed."""
        ca = client_arm(pair, arm)
        routers, ping_port, pong_port = self.routers(pair, topo, arm, label)
        pong = ping = None
        done = False
        try:
            port = free_port()
            where = peer_args("listen", port) if topo == "p2p" else client_args(pong_port)
            pong = self.start("z_pong", ca, where, self.side("server"), f"{label}.pong")
            time.sleep(SETTLE_S)
            where = peer_args("connect", port) if topo == "p2p" else client_args(ping_port)
            ping = self.start("z_ping", ca, [str(size), "-n", str(self.args.pings), "-w", f"{self.args.warmup_s:g}",
                                             *where], self.side("client"), f"{label}.ping")
            done = ping.reap(self.args.warmup_s + PING_BOUND_S)
        finally:
            for p in [ping, pong, *routers[::-1]]:
                if p is not None:
                    p.stop()
        if not done:
            raise Lost("z_ping did not finish in time")
        rtts = [float(m.group(1)) for m in map(RTT_TAGGED.search, ping.text().splitlines()) if m]
        if len(rtts) != self.args.pings:
            raise Lost(f"z_ping printed {len(rtts)} round trips of {self.args.pings}")
        return rtts, [ping, pong, *routers]

    def one_open(self, arm: str, where: list[str], label: str) -> tuple[float, float]:
        """One z_put of the arm: the microseconds of its open, and the CPU seconds it used."""
        argv = ["taskset", "-c", self.side("client"), str(self.bins[f"z_put_{arm}"]), *where]
        proc = subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        stamps: list[tuple[float, str]] = []

        def read() -> None:
            for raw in proc.stdout:
                stamps.append((time.monotonic(), raw.decode("utf-8", errors="replace").rstrip("\n")))

        reader = threading.Thread(target=read, daemon=True)
        reader.start()
        deadline = time.monotonic() + OPEN_BOUND_S
        rusage = None
        while rusage is None:
            pid, status, usage = os.wait4(proc.pid, os.WNOHANG)
            if pid == proc.pid:
                rusage = usage
                proc.returncode = os.waitstatus_to_exitcode(status)
            elif time.monotonic() > deadline:
                proc.kill()
                _, status, _ = os.wait4(proc.pid, 0)
                proc.returncode = os.waitstatus_to_exitcode(status)
                reader.join(5)
                proc.stdout.close()
                raise Lost("z_put did not end in time")
            else:
                time.sleep(0.01)
        reader.join(5)
        proc.stdout.close()
        self.log(label).write_text("".join(f"{at:.6f} {line}\n" for at, line in stamps), encoding="utf-8")
        if proc.returncode != 0:
            raise Lost(f"z_put exited {proc.returncode}")
        return open_gap(stamps), rusage.ru_utime + rusage.ru_stime

    def opens(self, topo: str, arm: str, label: str) -> tuple[list[float], float]:
        """OPEN_SAMPLES opens of z_put of the arm, to a peer z_sub of the same arm or to zenohd."""
        routers, port, _ = self.routers("api", topo, arm, label)
        standing = list(routers)
        samples: list[float] = []
        own = 0.0
        try:
            if topo == "p2p":
                port = free_port()
                standing.append(self.start("z_sub", arm, peer_args("listen", port), self.side("server"),
                                           f"{label}.sub"))
                time.sleep(SETTLE_S)
            where = peer_args("connect", port) if topo == "p2p" else client_args(port)
            for i in range(OPEN_SAMPLES):
                gap, cpu = self.one_open(arm, where, f"{label}.put{i}")
                samples.append(gap)
                own += cpu
        finally:
            for p in standing[::-1]:
                p.stop()
        return samples, own + sum(p.own_seconds() for p in standing)

    def windowed(self, pair: str, topo: str, arm: str, label: str, standing: list[str],
                 driving: list[str]) -> tuple[list[str], list[str], list[Process]]:
        """ap_load of the cell's arm around its routers, its standing role (the sink, the watcher) started
        before its driving one: the lines each printed over the window after the warm-up."""
        ca = client_arm(pair, arm)
        routers, drive_port, stand_port = self.routers(pair, topo, arm, label)
        roles: list[Process] = []
        try:
            port = free_port()
            where = peer_args("listen", port) if topo == "p2p" else client_args(stand_port)
            roles.append(self.start(LOAD, ca, [*standing, *where], self.side("server"), f"{label}.stand"))
            time.sleep(SETTLE_S)
            where = peer_args("connect", port) if topo == "p2p" else client_args(drive_port)
            roles.append(self.start(LOAD, ca, [*driving, *where], self.side("client"), f"{label}.drive"))
            time.sleep(self.args.warmup_s)
            marks = [len(p.text().splitlines()) for p in roles]
            time.sleep(self.args.window_s)
            ended = [p for p in roles if p.cpu_seconds() is None]
            texts = [p.text().splitlines() for p in roles]
        finally:
            for p in roles[::-1] + routers[::-1]:
                p.stop()
        if ended:
            said = ap_error([line for text in texts for line in text]) or pm.last_words(ended[0].text())
            raise Lost(f"{LOAD} ended inside the window ({said})")
        return texts[0][marks[0]:], texts[1][marks[1]:], roles + routers

    def asked(self, pair: str, topo: str, arm: str, label: str) -> tuple[list[str], list[Process]]:
        """ap_load's queryable and getter of the cell's arm around its routers: what the getter printed,
        once it ended by itself."""
        ca = client_arm(pair, arm)
        routers, get_port, serve_port = self.routers(pair, topo, arm, label)
        roles: list[Process] = []
        done = False
        try:
            port = free_port()
            where = peer_args("listen", port) if topo == "p2p" else client_args(serve_port)
            roles.append(self.start(LOAD, ca, ["query-serve", *where], self.side("server"), f"{label}.serve"))
            time.sleep(SETTLE_S)
            where = peer_args("connect", port) if topo == "p2p" else client_args(get_port)
            roles.append(self.start(LOAD, ca, ["query-get", "-w", f"{self.args.warmup_s:g}", "-n",
                                               str(self.args.queries), "--window", f"{self.args.window_s:g}",
                                               "--inflight", str(QUERY_INFLIGHT), *where],
                                    self.side("client"), f"{label}.get"))
            done = roles[1].reap(self.args.warmup_s + self.args.window_s + QUERY_BOUND_S)
        finally:
            for p in roles[::-1] + routers[::-1]:
                p.stop()
        getter = roles[1]
        lines = getter.text().splitlines()
        if not done:
            raise Lost("the getter did not finish in time")
        if getter.popen.returncode != 0:
            said = ap_error(lines) or pm.last_words(getter.text())
            raise Lost(f"the getter exited {getter.popen.returncode} ({said})")
        return lines, roles + routers

    def client(self, program: str, argv: list[str], label: str) -> str:
        """One of upstream's client programs, built against upstream zenoh, run to its end: what it
        printed."""
        command = ["taskset", "-c", self.side("client"), str(self.bins[f"{program}_U"]), *argv]
        try:
            done = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                  timeout=CLIENT_BOUND_S, check=False)
            text = done.stdout.decode("utf-8", errors="replace")
        except subprocess.TimeoutExpired as late:
            text = (late.stdout or b"").decode("utf-8", errors="replace") + f"\n(stopped after {CLIENT_BOUND_S:g} s)"
        self.log(label).write_text(text, encoding="utf-8")
        return text

    def storage_answers(self, port: int, label: str) -> dict[str, str]:
        """The storage manager's checks, asked through the router on `port` with upstream's z_put and
        z_get: a put read back, a wildcard over two, an overwrite, and the plugin's admin keys."""
        where = client_args(port)

        def put(key: str, value: str, tag: str) -> None:
            self.client("z_put", ["-k", key, "-p", value, *where], f"{label}.put-{tag}")
            time.sleep(STORE_SETTLE_S)

        def get(selector: str, tag: str, keys_only: bool = False) -> str:
            text = self.client("z_get", ["-s", selector, "-o", "3000", *where], f"{label}.get-{tag}")
            return z_get_answer(text, keys_only)

        out = {"starts": "listening"}
        put(f"{STORE}/a", "one", "a")
        out["get-one"] = get(f"{STORE}/a", "one")
        put(f"{STORE}/b", "two", "b")
        out["get-wild"] = get(f"{STORE}/**", "wild")
        put(f"{STORE}/a", "three", "again")
        out["overwrite"] = get(f"{STORE}/a", "overwrite")
        out["admin"] = get("@/*/router/status/plugins/storage_manager/**", "admin", keys_only=True)
        return out

    def rest_answers(self, port: int, http_port: int, label: str) -> dict[str, str]:
        """The REST plugin's checks over HTTP on `http_port`, around upstream's z_queryable and z_sub as
        clients of the router on `port`: a GET rendered as JSON and raw, a PUT and a DELETE delivered
        to the subscriber, and the plugin's admin keys."""
        where = client_args(port)
        standing = [self.start("z_queryable", "U", ["-k", f"{REST}/q", "-p", "answer", *where],
                               self.side("server"), f"{label}.queryable"),
                    self.start("z_sub", "U", ["-k", f"{REST}/**", *where], self.side("server"), f"{label}.sub")]
        try:
            time.sleep(SETTLE_S)
            out = {"starts": "listening",
                   "get-json": http_exchange(http_port, "GET", f"/{REST}/q"),
                   "get-raw": http_exchange(http_port, "GET", f"/{REST}/q?_raw=true"),
                   "put": http_exchange(http_port, "PUT", f"/{REST}/p", b"one"),
                   "delete": http_exchange(http_port, "DELETE", f"/{REST}/p"),
                   "admin": http_exchange(http_port, "GET", "/@/local/router/status/plugins/rest/**", keys_only=True)}
            time.sleep(SETTLE_S)
        finally:
            for p in standing[::-1]:
                p.stop()
        out["delivered"] = z_sub_answer(standing[1].text())
        return out

    def plugin_answers(self, plugin: str, arm: str, library: pathlib.Path, label: str) -> dict[str, str]:
        """Every check of a plugin cell asked of one router started on the plugin's document. A router
        that does not start on it answers every check so."""
        port = free_port()
        http_port = free_port() if plugin == "rest" else 0
        document = plugin_document(plugin, port, str(library), http_port or None)
        try:
            router = self.router(arm, port, None, f"{label}.{arm}.router", document=document)
        except Lost as why:
            return {name: f"{FAILED}the router did not start on the document: {why}" for name in PLUGIN_CHECKS[plugin]}
        try:
            time.sleep(PLUGIN_START_S)
            if plugin == "storage_manager":
                return self.storage_answers(port, f"{label}.{arm}")
            return self.rest_answers(port, http_port, f"{label}.{arm}")
        finally:
            router.stop()

    def probe(self, cell: str) -> tuple[int, str, dict]:
        """A plugin cell: zenohd's configuration of the plugin given to each router, the same checks
        asked of both, and the shortfall of the wz router's answers against zenohd's."""
        plugin = PLUGIN_CELLS[cell]
        self.place(cell)
        library = self.bins.get(PLUGIN_LIBRARIES[plugin])
        if library is None:
            raise Lost(f"no {PLUGIN_LIBRARIES[plugin]} beside zenohd (scripts/build-zenohd.sh installs it from a "
                       f"source tree only)")
        label = cell.replace("/", "_")
        return plugin_shortfall(plugin, {arm: self.plugin_answers(plugin, arm, library, label) for arm in ARMS})

    def timed(self, body) -> dict[str, float]:
        """The figures of body() from a run in which the pinned CPUs were used by nothing else
        (nodrop.py's rule), up to MAX_RUNS runs; a program's own failure is lost at once."""
        reasons = []
        mine = {int(tid) for tid in os.listdir("/proc/self/task")}
        for _ in range(MAX_RUNS):
            tasks0 = task_seconds()
            busy0, wall0 = busy_seconds(self.cpus), time.monotonic()
            self.side_s = 0.0
            figures, own = body()
            own += self.side_s
            wall = time.monotonic() - wall0
            foreign = max(0.0, busy_seconds(self.cpus) - busy0 - own) / (wall * len(self.cpus))
            if foreign <= FOREIGN_LIMIT:
                return figures
            who = foreign_tasks(tasks0, task_seconds(), set(self.cpus), mine)
            reasons.append(f"the pinned CPUs were {foreign * 100:.0f}% used by something else ({who})")
            time.sleep(5)
        raise pm.Disturbed("no valid run in " + str(MAX_RUNS) + ": " + "; ".join(reasons))

    def stream_figures(self, pair: str, s: Stream) -> dict[str, float]:
        """The throughput figures of a stream: the routers' CPU and resident set in the router pair,
        the programs' in the API pair."""
        cpu, procs = (s.cpu_routers, s.routers) if pair == "router" else (s.cpu_clients, s.clients)
        return {"msgs_per_s": s.delivered, "cpu_ns_per_msg": cpu / s.window_s / s.delivered * 1e9,
                "rss_kib": sum(p.rss_kib() for p in procs)}

    def measure(self, cell: str, arm: str, rep: int) -> dict[str, float]:
        """One repetition of one cell on one arm."""
        pair, workload, topo, param = cell.split("/")
        value = int(param)
        label = f"{cell.replace('/', '_')}.{arm}.r{rep}"
        self.place(cell)
        if workload in ("thr", "fanout"):
            size, subs = (8, value) if workload == "fanout" else (value, 1)

            def body():
                s = self.stream(pair, topo, arm, label, size, subs=subs)
                self.refuse_harness_bound(pair, s)
                return self.stream_figures(pair, s), s.own()
            return self.timed(body)
        if workload == "lat":
            def body():
                rtts, procs = self.pingpong(pair, topo, arm, label, value)
                return ({"rtt_p50_us": percentile(rtts, 0.50), "rtt_p99_us": percentile(rtts, 0.99)},
                        sum(p.own_seconds() for p in procs))
            return self.timed(body)
        if workload == "multihop":
            def body():
                s = self.stream(pair, topo, arm, f"{label}.thr", value)
                rtts, procs = self.pingpong(pair, topo, arm, f"{label}.lat", value)
                return ({"msgs_per_s": s.delivered, "rtt_p50_us": percentile(rtts, 0.50),
                         "rtt_p99_us": percentile(rtts, 0.99)}, s.own() + sum(p.own_seconds() for p in procs))
            return self.timed(body)
        if workload == "scaling":
            cpus = scaling_cpus(self.layout, value)

            def body():
                s = self.stream(pair, topo, arm, label, 8, subs=value, pubs=value, cpus=cpus)
                self.refuse_harness_bound(pair, s, value)
                return {"msgs_per_s": s.delivered}, s.own()
            return self.timed(body)
        if workload == "flows":
            drive = ["flows-drive", "--keys", str(value), "--probe-us", str(PROBE_US)]

            def body():
                sink, _, loaded = self.windowed(pair, topo, arm, f"{label}.load", ["flows-sink"], drive)
                _, probes, paced = self.windowed(pair, topo, arm, f"{label}.paced", ["flows-sink"],
                                                 [*drive, "--paced-only"])
                return flows_figures(sink, probes), sum(p.own_seconds() for p in loaded + paced)
            return self.timed(body)
        if workload == "query":
            def body():
                lines, procs = self.asked(pair, topo, arm, label)
                return query_figures(lines, self.args.queries), sum(p.own_seconds() for p in procs)
            return self.timed(body)
        if workload == "churn":
            def body():
                watched, _declared, procs = self.windowed(pair, topo, arm, label, ["churn-watch"],
                                                          ["churn-declare", "--keys", str(CHURN_KEYS)])
                return ({"tokens_per_s": window_median(watched, "tokens_per_s")},
                        sum(p.own_seconds() for p in procs))
            return self.timed(body)
        if workload == "open":
            def body():
                samples, own = self.opens(topo, arm, label)
                return {"open_us": statistics.median(samples)}, own
            return self.timed(body)
        if workload == "idle":
            return self.idle(pair, arm, label)
        if workload == "heap":
            s = self.stream(pair, topo, arm, label, value, heap="router" if pair == "router" else "clients")
            held = s.routers if pair == "router" else s.clients
            return {"heap_peak_kib": sum(heap_peak(p) for p in held) / 1024}
        raise Lost(f"no harness measures {cell}")

    def refuse_harness_bound(self, pair: str, s: Stream, router_cpus: int | None = None) -> None:
        """Skipped when the side a stream's figure does not read was saturated (`harness_bound`); each side's share
        is kept with the repetition either way."""
        counts = (router_cpus or len(self.layout.cpus("router")), len(self.layout.cpus("server")),
                  len(self.layout.cpus("client")))
        figures = (s.cpu_routers, s.cpu_subscribers, s.cpu_clients - s.cpu_subscribers, s.window_s)
        self.sides = {role: round(share, 4) for role, share in side_shares(*figures, *counts).items()}
        bound = harness_bound(pair, *figures, *counts)
        if bound is not None:
            raise Skipped(bound)

    def idle(self, pair: str, arm: str, label: str) -> dict[str, float]:
        if pair == "router":
            proc = self.router(arm, free_port(), None, label)
        else:
            proc = self.start("z_sub", arm, peer_args("listen", free_port()), self.side("server"), label)
        try:
            time.sleep(IDLE_S)
            pid = proc.program_pid
            try:
                rss = None if pid is None else vm_rss_kib(
                    pathlib.Path(f"/proc/{pid}/status").read_text(encoding="ascii", errors="replace"))
            except OSError:
                rss = None
        finally:
            proc.stop()
        if rss is None:
            raise Lost(f"the program ended before its idle resident set was read ({pm.last_words(proc.text())})")
        return {"rss_kib": rss}

    def size(self, cell: str) -> dict[str, int]:
        """The stripped bytes of each arm's file: the router, or the smallest client program."""
        program = "router" if cell.startswith("router/") else "z_put"
        self.sizes.mkdir(parents=True, exist_ok=True)
        out = {}
        for arm in ARMS:
            stripped = self.sizes / f"{program}_{arm}.stripped"
            subprocess.run(["strip", "--strip-unneeded", "-o", str(stripped), str(self.bins[f"{program}_{arm}"])],
                           check=True)
            out[arm] = stripped.stat().st_size
        return out


def measure_all(runner: Runner, cells: list[str], reps: int, sink) -> list[dict]:
    """Every repetition of every cell on both arms, the order of the arms alternating by repetition,
    and one more pass over the repetitions the host disturbed in all their runs."""
    records = []
    for rep in range(1, reps + 1):
        order = ("U", "W") if rep % 2 else ("W", "U")
        for cell in cells:
            for arm in order:
                records.append(measure_one(runner, cell, arm, rep, sink))
    for i, record in enumerate(list(records)):
        if record["status"] == "lost" and record.get("disturbed"):
            again = measure_one(runner, record["cell"], record["arm"], record["rep"], sink)
            again["second_pass"] = True
            records[i] = again
    return records


def measure_one(runner: Runner, cell: str, arm: str, rep: int, sink) -> dict:
    record: dict = {"cell": cell, "arm": arm, "rep": rep}
    runner.sides = None
    try:
        record.update(status="measured", figures=runner.measure(cell, arm, rep))
    except Skipped as why:
        record.update(status="skipped", why=str(why))
    except pm.Disturbed as why:
        record.update(status="lost", disturbed=True, why=str(why))
    except Lost as why:
        record.update(status="lost", why=str(why))
    if runner.sides is not None:
        record["sides"] = runner.sides
    if runner.width is not None:
        record["router_threads"] = runner.width
    sink(record)
    return record


def host_record(args: argparse.Namespace) -> dict:
    def first(argv: list[str]) -> str:
        try:
            return subprocess.run(argv, capture_output=True, text=True, check=False).stdout.strip().splitlines()[0]
        except (OSError, IndexError):
            return "unknown"

    cpu = "unknown"
    try:
        found = re.search(r"^model name\s*:\s*(.*)$", pathlib.Path("/proc/cpuinfo").read_text(), re.M)
        cpu = found.group(1) if found else cpu
    except OSError:
        pass
    return {"date": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "host": socket.gethostname(),
            "kernel": os.uname().release, "cpu": cpu, "threads": os.cpu_count(),
            "tree": first(["git", "-C", str(ROOT), "rev-parse", "HEAD"]),
            "client_cpus": args.client_cpus, "server_cpus": args.server_cpus, "router_cpus": args.router_cpus,
            "reps": args.reps, "warmup_s": args.warmup_s, "window_s": args.window_s, "pings": args.pings,
            "queries": args.queries}


def cmd_run(args: argparse.Namespace) -> int:
    try:
        cells = select(args.cells)
    except ValueError as why:
        print(f"ap-matrix: {why}", file=sys.stderr)
        return 64
    engines = bool(getattr(args, "router_engines", False))
    try:
        arms = engine_arms_of(engines, getattr(args, "engine_arms", ""), bool(args.bin_dir))
        if engines:
            engine_cells(cells)
    except ValueError as why:
        print(f"ap-matrix: {why}", file=sys.stderr)
        return 64
    if args.reps < pm.MIN_REPS:
        print(f"ap-matrix: --reps {args.reps} gives no interval; D10 reads {pm.MIN_REPS} at the least",
              file=sys.stderr)
        return 64
    run = pathlib.Path(args.run)
    if run.exists() and any(run.iterdir()):
        print(f"ap-matrix: {run} is not empty; a run writes a directory of its own", file=sys.stderr)
        return 2
    measured = [c for c in cells if kind_of(c) != STATIC and not no_harness(c)]
    layout = None
    placed: dict[str, cpu_layout.Layout] = {}
    refused: dict[str, str] = {}
    if measured:
        try:
            layout, placed, refused = run_layouts({role: getattr(args, key) for role, key in LAYOUT_FLAGS.items()},
                                                  measured)
        except cpu_layout.Refused as why:
            print(f"ap-matrix: NOT-MEASURED, no layout on this host: {why}", flush=True)
            return 2
        for role, key in LAYOUT_FLAGS.items():
            setattr(args, key, layout.spec(role))
        print(f"ap-matrix: layout {layout.said()}", flush=True)
        for cell, own in sorted(placed.items()):
            print(f"ap-matrix: layout of {cell}: {own.said()}", flush=True)
        for cell, why in sorted(refused.items()):
            print(f"  ap-matrix {cell}: not measured, {why}", flush=True)
        measured = [c for c in measured if c not in refused]
    run.mkdir(parents=True, exist_ok=True)
    doc = reading_document([], record=host_record(args))
    doc["record"]["layout"] = layout.record() if layout is not None else None
    record_plan(doc, placed, refused)
    for cell in cells:
        why = no_harness(cell)
        if why:
            doc["not_measured"][cell] = why
    if any(kind_of(c) == STATIC and not no_harness(c) for c in cells):
        try:
            figures = completeness_figures()
        except Fatal as why:
            print(f"ap-matrix: NOT-MEASURED, a completeness figure cannot be read: {why}", flush=True)
            return 2
        for cell in cells:
            if cell in figures:
                doc["completeness"][cell] = {"shortfall": figures[cell][0], "said": figures[cell][1]}
    if measured and layout is not None:
        try:
            if args.bin_dir:
                bins = given_bins(pathlib.Path(args.bin_dir), engines)
                doc["record"]["programs"] = f"given ({args.bin_dir})"
            else:
                bins, built = build(run, arms)
                doc["record"].update(built)
        except Refusal as why:
            print(f"ap-matrix: NOT-MEASURED, {why}", flush=True)
            return 2
        layout.pin_harness()
        runner = Runner(args, run, bins, layout, placed)
        for cell in measured:
            if kind_of(cell) == SINGLE:
                doc["sizes"][cell] = runner.size(cell)
                print(f"  ap-matrix {cell}: {doc['sizes'][cell]}", flush=True)
            elif kind_of(cell) == PROBED:
                try:
                    shortfall, said, checks = runner.probe(cell)
                except Lost as why:
                    doc["not_measured"][cell] = str(why)
                    print(f"  ap-matrix {cell}: not measured, {why}", flush=True)
                    continue
                doc["completeness"][cell] = {"shortfall": shortfall, "said": said, "checks": checks}
                print(f"  ap-matrix {cell}: {said}", flush=True)
        with (run / "cells.jsonl").open("a", encoding="utf-8") as sink:
            def keep(record: dict) -> None:
                sink.write(json.dumps(record, sort_keys=True) + "\n")
                sink.flush()
                said = record.get("figures") or record.get("why", "")
                print(f"  ap-matrix {record['cell']} {record['arm']} r{record['rep']}: {record['status']} {said}",
                      flush=True)

            doc["cells"] = measure_all(runner, [c for c in measured if kind_of(c) in (TIMED, FUNCTIONAL)], args.reps,
                                       keep)
    reading = run / "reading.json"
    reading.write_text(json.dumps(doc, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    print(f"ap-matrix: the reading is {reading}", flush=True)
    if engines:
        return engine_report(doc, run, cells)
    return cmd_gate(reading, pathlib.Path(args.table))


#: What makes a run's programs into run/bin (`build`, or a selftest's): the run's directory and, when its
#: routers are the engine form's, the directory of each arm, to the programs by name and what the build recorded.
Make = Callable[[pathlib.Path, dict[str, pathlib.Path] | None], tuple[dict[str, pathlib.Path], dict]]


def engine_arms_of(engines: bool, text: str, given: bool) -> dict[str, pathlib.Path] | None:
    """The arms a build of the engine form links (`--engine-arms`), None for a build of no engine form;
    ValueError for arms named outside the engine form, or an engine form that builds its routers
    (`given` false: no --bin-dir) and names none."""
    if text and not engines:
        raise ValueError("--engine-arms names the arms of the engine form, and --router-engines is not given")
    if engines and not text and not given:
        raise ValueError("--router-engines builds a router of each arm, and --engine-arms names no arm "
                         "(engine-arm builds one)")
    return parse_engine_arms(text) if text else None


def cmd_build(run: pathlib.Path, arms: dict[str, pathlib.Path] | None, make: Make) -> int:
    """The programs of a run built into run/bin and judged by nothing, for a run that reads a cell with a
    tool of its own around it (a profile, a trace) through `run --bin-dir run/bin`: `run` reads at least
    D10's repetitions and judges them, which such a run neither needs nor wants. What the build recorded
    is kept in run/build.json."""
    if run.exists() and any(run.iterdir()):
        print(f"ap-matrix: {run} is not empty; a build writes a directory of its own", file=sys.stderr)
        return 2
    run.mkdir(parents=True, exist_ok=True)
    try:
        _, record = make(run, arms)
    except Refusal as why:
        print(f"ap-matrix: NOT-BUILT, {why}", flush=True)
        return 2
    (run / "build.json").write_text(json.dumps(record, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    print(f"ap-matrix: the programs are in {run / 'bin'}", flush=True)
    return 0


def build_door(words: list[str], make: Make) -> int:
    """`build --run DIR [--router-engines --engine-arms U=DIR,W=DIR]`: its words read and the run's
    programs made by `make` (`cmd_build`)."""
    parser = argparse.ArgumentParser(prog="ap_matrix.py build")
    parser.add_argument("--run", required=True)
    parser.add_argument("--router-engines", action="store_true")
    parser.add_argument("--engine-arms", default="")
    args = parser.parse_args(words)
    try:
        arms = engine_arms_of(args.router_engines, args.engine_arms, False)
    except ValueError as why:
        print(f"ap-matrix: {why}", file=sys.stderr)
        return 64
    return cmd_build(pathlib.Path(args.run), arms, make)


def engine_arm_door(words: list[str], make: Callable[[pathlib.Path, pathlib.Path, str], dict]) -> int:
    """`engine-arm SRC DIR --commit COMMIT`: one arm of the engine form made by `make` (`engine_arm`)
    from the tree SRC of COMMIT into DIR. COMMIT is a commit's id, as bx names the commit of the source
    it lays (BX_SOURCE_<NAME>_COMMIT), and not a ref: the arm's record names the tree a reading
    compares, so an arm of no commit is refused before anything is built."""
    parser = argparse.ArgumentParser(prog="ap_matrix.py engine-arm")
    parser.add_argument("src")
    parser.add_argument("into")
    parser.add_argument("--commit", default="")
    args = parser.parse_args(words)
    src = pathlib.Path(args.src)
    commit = args.commit
    if not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", commit):
        print(f"ap-matrix: engine-arm names the commit of {src} by its id (--commit), not {commit!r}",
              file=sys.stderr)
        return 64
    try:
        record = make(src, pathlib.Path(args.into), commit)
    except Refusal as why:
        print(f"ap-matrix: NOT-BUILT, {why}", flush=True)
        return 2
    print(f"ap-matrix: arm of {commit[:12]} ({record.get('features', '')}) is in {args.into}", flush=True)
    return 0


def engine_report(doc: dict, run: pathlib.Path, cells: list[str]) -> int:
    """The engine form's end: its cells in run/engine_swap.json, which `engine_swap_perf_gate.py
    --fill` puts in ENGINE_SWAP_TABLE, and not a verdict on the matrix's table, whose arms are zenohd
    and the wz router. Each cell is printed with what that gate reads it as. 0 when every cell of
    the swap the run selected was measured on both engines, 3 when one was not."""
    import engine_swap_perf_gate as esg

    record = doc.get("record", {})
    arms = record.get("router_arms") or {}
    trees = (f"tokio {str(arms['U'].get('commit', ''))[:10]}, coop {str(arms['W'].get('commit', ''))[:10]}"
             if all(arm in arms for arm in ARMS) else f"tree {str(record.get('tree', ''))[:10]}")
    name = (f"{run.name} ({record.get('host', 'unknown host')}, {trees}, "
            f"{record.get('reps', '?')} alternating repetitions of each engine)")
    table = esg.parse_table(ENGINE_SWAP_TABLE.read_text(encoding="utf-8"))
    figures = engine_swap_figures(doc.get("cells", []), name, table)
    read = {cell for rows in figures["swaps"].values() for cell in rows}
    for cell_name, (cell, _) in ENGINE_SWAP_CELLS.items():
        if cell in cells and cell_name not in read and cell_name not in figures["not_measured"]:
            why = (doc.get("not_measured") or {}).get(cell)
            figures["not_measured"][cell_name] = (f"{cell} was not measured: {why}" if why else
                                                  f"{cell} was selected and has no record")
    out = run / "engine_swap.json"
    out.write_text(json.dumps(figures, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    for rows in figures["swaps"].values():
        for cell_name, row in sorted(rows.items()):
            low, high = row["interval"]
            said = "won" if esg.cell_state(row) == "won" else "not won"
            print(f"  ap-matrix engine swap {cell_name}: tokio {row['tokio']:g}, coop {row['coop']:g}, "
                  f"ratio {row['ratio']:g} [{low:g}, {high:g}], {said}", flush=True)
    for cell_name, why in sorted(figures["not_measured"].items()):
        print(f"  ap-matrix engine swap {cell_name}: not measured, {why}", flush=True)
    print(f"ap-matrix: the engine cells are {out}; python3 scripts/lib/engine_swap_perf_gate.py --fill {out} "
          "puts them in the table", flush=True)
    return 3 if figures["not_measured"] else 0


def cmd_plan(args: argparse.Namespace) -> int:
    """The layout of each selected cell on this host, or why the host cannot hold it, as `run` derives them."""
    try:
        cells = select(args.cells)
    except ValueError as why:
        print(f"ap-plan: {why}", file=sys.stderr)
        return 64
    measured = [c for c in cells if kind_of(c) in (TIMED, FUNCTIONAL) and not no_harness(c)]
    try:
        base, placed, refused = run_layouts({role: getattr(args, key) for role, key in LAYOUT_FLAGS.items()},
                                            measured)
    except cpu_layout.Refused as why:
        print(f"ap-plan: no layout on this host: {why}", flush=True)
        return 2
    print(f"ap-plan: the run's layout: {base.said()}", flush=True)
    for cell in measured:
        if cell in refused:
            print(f"ap-plan: {cell}: refused, {refused[cell]}", flush=True)
        elif cell in placed:
            print(f"ap-plan: {cell}: {placed[cell].said()}", flush=True)
    print(f"ap-plan: {len(measured) - len(placed) - len(refused)} cell(s) on the run's layout, {len(placed)} on a "
          f"layout of its own, {len(refused)} refused", flush=True)
    return 3 if refused else 0


def cmd_cells(spec: str) -> int:
    try:
        cells = select(spec)
    except ValueError as why:
        print(f"ap-matrix: {why}", file=sys.stderr)
        return 64
    for cell in cells:
        why = no_harness(cell)
        print(f"{cell}  {kind_of(cell)}  {','.join(metrics_of(cell))}" + (f"  no harness: {why}" if why else ""))
    return 0



# -- the selftest -----------------------------------------------------------------------------------

def cmd_selftest() -> int:
    # The harnessless path is exercised under a synthetic entry while every cell has a harness.
    global NO_HARNESS
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  ap-matrix selftest FAIL: {name}", file=sys.stderr)

    def raises(kind, call) -> bool:
        try:
            call()
        except kind:
            return True
        return False

    # The matrix.
    rows_all = population()
    cells = [cell for cell, _ in matrix()]
    expect("every row of the matrix is one key", len(rows_all) == len(set(rows_all)))
    expect("every key is <pair>/<workload>/<topology>/<parameter>/<figure> of a known pair and figure",
           all(entry_error(k, {"held": None, "debt": DEBT_PLACEHOLDER}) is None for k in rows_all))
    expect("every workload has a kind", all(workload_of(c) in WORKLOAD_KIND for c in cells))
    expect("every figure of METRICS is held by some row",
           {k.rsplit("/", 1)[1] for k in rows_all} == set(METRICS))
    expect("every pattern of NO_HARNESS names a cell",
           all(any(fnmatch.fnmatchcase(c, p) for c in cells) for p, _ in NO_HARNESS))
    expect("the runner measures exactly the workloads that have a harness",
           {workload_of(c) for c in cells if not no_harness(c) and kind_of(c) not in (STATIC, SINGLE, PROBED)}
           == {"thr", "fanout", "lat", "multihop", "scaling", "flows", "query", "churn", "open", "idle", "heap"})
    expect("every cell of the matrix has a harness", not any(no_harness(c) for c in cells))
    expect("the plugin cells are the probed ones, each with its checks, the other completeness cells static",
           {c for c in cells if kind_of(c) == PROBED} == set(PLUGIN_CELLS)
           and set(PLUGIN_CELLS.values()) == set(PLUGIN_CHECKS) == set(PLUGIN_LIBRARIES)
           and all(PLUGIN_CHECKS[p][0] == "starts" for p in PLUGIN_CHECKS)
           and kind_of("router/complete/config-keys/0") == STATIC)
    import z8_upstream_suite as z8
    expect("the load program is one of the programs the examples package builds, its source in the tree",
           LOAD in z8.WZ_PARITY_PROGRAMS and (z8.WZ_PARITY_SOURCES / f"{LOAD}.rs").is_file())
    expect("both pairs carry throughput, latency, fan-out, memory and size cells",
           all(any(c.startswith(f"{pair}/{w}/") for c in cells) for pair in PAIRS
               for w in ("thr", "lat", "fanout", "idle", "heap", "size", "complete")))
    expect("a selector picks its cells in the matrix's order, and all picks every cell",
           select("router/thr/*") == ["router/thr/r1/8", "router/thr/r1/1024", "router/thr/r1/65536"]
           and select("all") == cells and select("api/open/*,api/open/p2p/0") == ["api/open/p2p/0", "api/open/r1/0"])
    expect("a selector that names no cell is refused", raises(ValueError, lambda: select("router/nothing/*")))

    # The table.
    blank = {key: {"held": None, "debt": DEBT_PLACEHOLDER} for key in rows_all}
    doc = {"about": "x", "schema": TABLE_SCHEMA, "tolerance": 0.05, "rows": blank}
    parsed, tolerance = parse_table(table_text(doc))
    expect("a table of null rows under the placeholder reads back as it was written",
           parsed == blank and tolerance == 0.05)
    thr = "api/thr/p2p/8/msgs_per_s"
    short_key = "api/complete/z8-tests/0/shortfall"
    expect("a row without its debt is refused", entry_error(thr, {"held": None}) is not None)
    expect("a row that is not locked and names no debt is refused",
           entry_error(thr, {"held": {"ratio_at_most": 1.2}, "debt": None}) is not None)
    expect("a locked row under the placeholder is refused",
           entry_error(thr, {"held": {"locked": True}, "debt": DEBT_PLACEHOLDER}) is not None)
    expect("a locked row with no debt, and a ratchet under a registered debt, are rows",
           entry_error(thr, {"held": {"locked": True}, "debt": None}) is None
           and entry_error(thr, {"held": {"ratio_at_most": 1.2}, "debt": "debt-ap-x"}) is None)
    expect("a completeness row holds no ratio, and a shortfall of 0 is a lock",
           entry_error(short_key, {"held": {"ratio_at_most": 1.2}, "debt": "debt-x"}) is not None
           and entry_error(short_key, {"held": {"shortfall_at_most": 0}, "debt": "debt-x"}) is not None
           and entry_error(short_key, {"held": {"shortfall_at_most": 3}, "debt": "debt-x"}) is None)
    expect("a performance row holds no shortfall",
           entry_error(thr, {"held": {"shortfall_at_most": 3}, "debt": "debt-x"}) is not None)
    expect("a key of an unknown figure or pair is refused",
           entry_error("api/thr/p2p/8/speed", {"held": None, "debt": DEBT_PLACEHOLDER}) is not None
           and entry_error("pico/thr/p2p/8/msgs_per_s", {"held": None, "debt": DEBT_PLACEHOLDER}) is not None)
    head = '{"schema": "' + TABLE_SCHEMA + '", "tolerance": 0.05, "rows": '
    expect("a key written twice is refused",
           raises(pm.Refused, lambda: parse_table(head + '{"' + thr + '": {"held": null, "debt": "debt-TBD"}, "'
                                                 + thr + '": {"held": null, "debt": "debt-TBD"}}}')))
    expect("a table of another schema or a tolerance of 1 is refused",
           raises(pm.Refused, lambda: parse_table('{"schema": "x", "tolerance": 0.05, "rows": {}}'))
           and raises(pm.Refused, lambda: parse_table(
               '{"schema": "' + TABLE_SCHEMA + '", "tolerance": 1, "rows": {}}')))

    # The readings.
    def cells_of(cell: str, w: list[dict], u: list[dict]) -> list[dict]:
        out = [{"cell": cell, "arm": "W", "rep": i + 1, "status": "measured", "figures": f} for i, f in enumerate(w)]
        return out + [{"cell": cell, "arm": "U", "rep": i + 1, "status": "measured", "figures": f}
                      for i, f in enumerate(u)]

    rate = "api/thr/p2p/8"
    lat = "api/lat/p2p/8"
    fast = cells_of(rate, [{"msgs_per_s": v, "cpu_ns_per_msg": 50, "rss_kib": 900} for v in (200, 210, 205)],
                    [{"msgs_per_s": v, "cpu_ns_per_msg": 100, "rss_kib": 1000} for v in (100, 105, 102)])
    found = readings(fast)
    expect("wz faster on a rate is a WIN at a cost ratio below 1",
           found[f"{rate}/msgs_per_s"].verdict == "WIN" and found[f"{rate}/msgs_per_s"].point < 1)
    expect("wz cheaper on a figure better lower is a WIN",
           found[f"{rate}/cpu_ns_per_msg"].verdict == "WIN" and found[f"{rate}/rss_kib"].verdict == "WIN")
    slow = readings(cells_of(lat, [{"rtt_p50_us": v, "rtt_p99_us": v} for v in (20, 21, 22)],
                             [{"rtt_p50_us": v, "rtt_p99_us": v} for v in (10, 11, 12)]))
    expect("wz slower on a figure better lower is a LOSS", slow[f"{lat}/rtt_p50_us"].verdict == "LOSS")
    tie_cells = cells_of(lat, [{"rtt_p50_us": v, "rtt_p99_us": v} for v in (10, 12, 14)],
                         [{"rtt_p50_us": v, "rtt_p99_us": v} for v in (9, 11, 13)])
    tie = readings(tie_cells)
    expect("intervals that straddle 1 are a TIE", tie[f"{lat}/rtt_p50_us"].verdict == "TIE")
    lost = fast + [{"cell": rate, "arm": "W", "rep": 4, "status": "lost", "why": "z_sub_thr reported nothing"}]
    expect("a repetition wz lost on its own fails its rows", readings(lost)[f"{rate}/msgs_per_s"].state == "wz-lost")
    disturbed = fast + [{"cell": rate, "arm": "W", "rep": 4, "status": "lost", "disturbed": True, "why": "busy"}]
    expect("a repetition the host disturbed is no repetition",
           readings(disturbed)[f"{rate}/msgs_per_s"].verdict == "WIN")
    gone = [c for c in fast if c["arm"] == "W"] + [{"cell": rate, "arm": "U", "rep": 1, "status": "lost", "why": "x"}]
    expect("a reference that lost every repetition leaves the row without a ratio",
           readings(gone)[f"{rate}/msgs_per_s"].state == "reference-lost")
    expect("two repetitions give no interval", readings(fast[1:3] + fast[4:6])[f"{rate}/msgs_per_s"].state == "too-few")
    skipped = [{"cell": "router/scaling/r1/8", "arm": a, "rep": 1, "status": "skipped", "why": "4 CPUs"} for a in ARMS]
    expect("a cell the host could not run is measured by neither arm",
           readings(skipped)["router/scaling/r1/8/msgs_per_s"].state == "too-few")
    sizes = size_readings({"router/size/bin/0": {"W": 900, "U": 1000}, "api/size/bin/0": {"W": 1000, "U": 1000}})
    expect("a size is exact: smaller is a WIN, the same a TIE",
           sizes["router/size/bin/0/stripped_bytes"].verdict == "WIN"
           and sizes["api/size/bin/0/stripped_bytes"].verdict == "TIE")

    # The gate.
    def judged_of(cells_read: list[dict], rows: dict, sizes_read: dict | None = None,
                  complete: dict | None = None, unread: dict | None = None) -> dict[str, pm.Judged]:
        reading = check_reading(reading_document(cells_read, sizes_read, complete, not_measured=unread),
                                "the selftest's reading")
        return {j.key: j for j in grade(reading, rows, 0.05)}

    j = judged_of(fast, blank)
    expect("a null row the run measured fails and prints its lock",
           j[f"{rate}/msgs_per_s"].outcome == "FAIL" and j[f"{rate}/msgs_per_s"].edit == {"locked": True})
    expect("a row the run did not measure is NOT-MEASURED", j[f"{lat}/rtt_p50_us"].outcome == "NOT-MEASURED")
    rest_row = "router/complete/plugin-rest/0/shortfall"
    unread_rest = judged_of(fast, blank, unread={cell_of(rest_row): "zenohd showed nothing"})[rest_row]
    expect("a probed row the run did not read is NOT-MEASURED, with the run's reason when it tried",
           j[rest_row].outcome == "NOT-MEASURED" and j[rest_row].sentence == "this run did not read the figure"
           and unread_rest.outcome == "NOT-MEASURED" and unread_rest.sentence.endswith("zenohd showed nothing"))
    probed = judged_of(fast, blank, complete={cell_of(rest_row): {"shortfall": 3, "said": "3 short"}})[rest_row]
    expect("a probed figure is judged as a completeness figure",
           probed.outcome == "FAIL" and probed.edit == {"shortfall_at_most": 3})
    saved, NO_HARNESS = NO_HARNESS, (("router/flows/*", "a synthetic reason"),)
    try:
        flows_row = judged_of(fast, blank)["router/flows/r1/1000/msgs_per_s"]
    finally:
        NO_HARNESS = saved
    expect("a row with no harness is NOT-MEASURED and says so, never a pass",
           flows_row.outcome == "NOT-MEASURED" and flows_row.sentence == "no harness: a synthetic reason")
    locked = dict(blank, **{f"{rate}/{m}": {"held": {"locked": True}, "debt": None} for m in THR})
    expect("a locked row that reads a WIN passes",
           all(judged_of(fast, locked)[f"{rate}/{m}"].outcome == "PASS" for m in THR))
    expect("a locked row that reads a TIE fails",
           judged_of(tie_cells, dict(blank, **{f"{lat}/rtt_p50_us": {"held": {"locked": True}, "debt": None}}))
           [f"{lat}/rtt_p50_us"].outcome == "FAIL")
    over = cells_of(lat, [{"rtt_p50_us": 110, "rtt_p99_us": 110}] * 3, [{"rtt_p50_us": 100, "rtt_p99_us": 100}] * 3)

    def ratchet(at_most: float, debt: str) -> pm.Judged:
        rows = dict(blank, **{f"{lat}/rtt_p50_us": {"held": {"ratio_at_most": at_most}, "debt": debt}})
        return judged_of(over, rows)[f"{lat}/rtt_p50_us"]

    expect("a reading under its ratchet passes and prints the tighter row",
           ratchet(1.2, "debt-ap-x").outcome == "PASS" and ratchet(1.2, "debt-ap-x").edit == {"ratio_at_most": 1.1})
    expect("a reading within its ratchet passes and writes nothing",
           ratchet(1.1, "debt-ap-x").outcome == "PASS" and ratchet(1.1, "debt-ap-x").edit is None)
    expect("a reading over its ratchet by more than the tolerance fails", ratchet(1.0, "debt-ap-x").outcome == "FAIL")
    expect("a filled row that names no registered debt fails", ratchet(1.2, DEBT_PLACEHOLDER).outcome == "FAIL")
    won = dict(blank, **{f"{rate}/msgs_per_s": {"held": {"ratio_at_most": 1.3}, "debt": DEBT_PLACEHOLDER}})
    expect("a ratchet that reads a WIN passes and prints its lock, with or without its debt",
           judged_of(fast, won)[f"{rate}/msgs_per_s"].outcome == "PASS"
           and judged_of(fast, won)[f"{rate}/msgs_per_s"].edit == {"locked": True})
    stray = {k: v for k, v in blank.items() if k != f"{rate}/rss_kib"}
    expect("a row the run has and the table lacks fails", judged_of(fast, stray)[f"{rate}/rss_kib"].outcome == "FAIL")
    def won_by_wz(cell: str) -> list[dict]:
        wz = [{m: 1.0 for m in metrics_of(cell)}] * 3
        up = [{m: 2.0 if METRICS[m][0] == "lower" else 0.5 for m in metrics_of(cell)}] * 3
        return cells_of(cell, wz, up)

    all_locked = {key: {"held": {"locked": True}, "debt": None} for key in rows_all}

    def whole_run() -> list[pm.Judged]:
        every = []
        for cell in cells:
            if kind_of(cell) in (TIMED, FUNCTIONAL) and not no_harness(cell):
                every += won_by_wz(cell)
        return list(judged_of(every, all_locked, {c: {"W": 1, "U": 2} for c in cells if kind_of(c) == SINGLE},
                              {c: {"shortfall": 0, "said": "met"} for c in cells
                               if kind_of(c) in (STATIC, PROBED) and not no_harness(c)}).values())

    full = whole_run()
    expect("a run that wins every cell and meets every completeness figure passes",
           pm.outcome_of(full) == "PASS" and pm.exit_status([pm.outcome_of(full)]) == 0)
    saved, NO_HARNESS = NO_HARNESS, (("router/flows/*", "a synthetic reason"),)
    try:
        full = whole_run()
    finally:
        NO_HARNESS = saved
    expect("a run that wins every measured cell is still NOT-MEASURED while a cell has no harness",
           pm.outcome_of(full) == "NOT-MEASURED" and not any(j.outcome == "FAIL" for j in full)
           and pm.exit_status([pm.outcome_of(full)]) == 3)
    fan16 = "router/fanout/r1/16"
    every_but = [c for cell in cells if kind_of(cell) in (TIMED, FUNCTIONAL) and cell != fan16
                 for c in won_by_wz(cell)]
    held_out = judged_of(every_but, all_locked, {c: {"W": 1, "U": 2} for c in cells if kind_of(c) == SINGLE},
                         {c: {"shortfall": 0, "said": "met"} for c in cells if kind_of(c) in (STATIC, PROBED)},
                         {fan16: "no layout of this host holds the cell: too few cores"})
    fan_rows = [held_out[f"{fan16}/{m}"] for m in THR]
    expect("a cell the layout refused is NOT-MEASURED with its reason, and the run is not green",
           all(j.outcome == "NOT-MEASURED" and j.sentence == "this run could not measure the cell: no layout of "
               "this host holds the cell: too few cores" for j in fan_rows)
           and pm.outcome_of(list(held_out.values())) == "NOT-MEASURED"
           and pm.exit_status([pm.outcome_of(list(held_out.values()))]) == 3)

    # The completeness rows.
    def complete(value: int, held: object) -> pm.Judged:
        return judge_complete({cell_of(short_key): (value, "said")}, {short_key: held})[0]

    expect("a null completeness row fails and prints its row",
           complete(0, None).outcome == "FAIL" and complete(0, None).edit == {"locked": True}
           and complete(3, None).edit == {"shortfall_at_most": 3})
    expect("a locked completeness row passes at 0 and fails above it",
           complete(0, {"locked": True}).outcome == "PASS" and complete(1, {"locked": True}).outcome == "FAIL")
    expect("a completeness ratchet only moves down, and locks at 0",
           complete(6, {"shortfall_at_most": 5}).outcome == "FAIL"
           and complete(3, {"shortfall_at_most": 5}).edit == {"shortfall_at_most": 3}
           and complete(0, {"shortfall_at_most": 5}).edit == {"locked": True}
           and complete(5, {"shortfall_at_most": 5}).edit is None
           and complete(5, {"shortfall_at_most": 5}).outcome == "PASS")
    tests_tsv = ("# a comment\na\tpass\t3\tyes\tall pass\nb\tempty\t0\tno\tignored upstream\n"
                 "c\tfail\t2\tyes\tone test waits\nd\tunmeasured\t0\tno\tnot measured yet\n")
    examples_tsv = ("pubsub\tsub:stand=z_sub -l {ep} ; put:run:5=z_put -e {ep}\tsub >=1 Received\tsame\tyes\t"
                    "shown\nquery\tq:stand=z_queryable -l {ep} ; g:run:5=z_get -e {ep}\tg >=1 Received\t"
                    "differs\tno\tdiffers\n")
    figures = completeness_figures(tests_tsv, examples_tsv, ["a/b", "c"])
    expect("the shortfall of upstream's tests counts every file that neither passes nor is empty upstream",
           figures["api/complete/z8-tests/0"][0] == 2)
    expect("the shortfall of upstream's examples counts every scenario that is not the same",
           figures["api/complete/z8-examples/0"][0] == 1)
    expect("a figure says how many rows have each status",
           "(1 differs, 1 same)" in figures["api/complete/z8-examples/0"][1]
           and "(1 empty, 1 fail, 1 pass, 1 unmeasured)" in figures["api/complete/z8-tests/0"][1])
    expect("the shortfall of zenohd's configuration is the keys the reader does not honour",
           figures["router/complete/config-keys/0"][0] == 2)
    expect("every static completeness cell has a reader",
           all(c in figures for c in cells if kind_of(c) == STATIC))
    expect("a table of the API-compatibility program with no row is refused",
           raises(Fatal, lambda: completeness_figures("# nothing\n", examples_tsv, [])))

    # The edits.
    edits = fill_edits([pm.Judged(thr, "PASS", "", {"locked": True}),
                        pm.Judged(f"{lat}/rtt_p50_us", "PASS", "", {"ratio_at_most": 1.1}),
                        pm.Judged("api/thr/p2p/9/msgs_per_s", "FAIL", "", {"locked": True})],
                       dict(blank, **{f"{lat}/rtt_p50_us": {"held": {"ratio_at_most": 1.2}, "debt": "debt-ap-x"}}))
    expect("a lock drops the placeholder, a ratchet keeps its debt, and no row outside the matrix is written",
           edits == {thr: {"held": {"locked": True}, "debt": None},
                     f"{lat}/rtt_p50_us": {"held": {"ratio_at_most": 1.1}, "debt": "debt-ap-x"}})

    # The readers of the runner.
    expect("a percentile is the nearest rank",
           percentile(list(range(1, 101)), 0.5) == 50 and percentile(list(range(1, 101)), 0.99) == 99
           and percentile([7.0], 0.99) == 7.0)
    sub_lines = ["Press CTRL-C to quit...", "100.5 msg/s", "200 msg/s", "Received 5 messages over 1.00s: 5msg/s"]
    expect("the window's rates are the reports after the mark, and a closing line is no report",
           window_rates(sub_lines, 1) == [100.5, 200.0] and window_rates(sub_lines, 2) == [200.0])
    expect("a report holds fewer messages when many subscribers share a publisher",
           round_size(8, 1) == 100_000 and round_size(65536, 1) == 2_000 and round_size(8, 128) == 781
           and round_size(65536, 128) == 200)
    expect("an open is timed from the line before it to the line after it",
           abs(open_gap([(1.0, "Opening session..."), (1.0025, "Putting Data ('a': 'b')...")]) - 2500) < 1e-3)
    expect("a z_put that did not say both lines is lost",
           raises(Lost, lambda: open_gap([(1.0, "Opening session...")])))
    with tempfile.TemporaryDirectory(prefix="ap-matrix-selftest-") as tmp:
        earlier = pathlib.Path(tmp)
        for name in [f"{p}_{a}" for p in (*PROGRAMS, LOAD) for a in ARMS] + [f"router_{a}" for a in ARMS] + ["heap_peak.so"]:
            (earlier / name).write_bytes(b"")
        refused = raises(Refusal, lambda: given_bins(earlier))
        (earlier / "fork_rss").write_bytes(b"")
        expect("programs of an earlier build without the launcher that reads a peak resident set are refused",
               refused and given_bins(earlier)["fork_rss"] == earlier / "fork_rss")
    expect("the idle resident set is read from the status file",
           vm_rss_kib("Name:\tz_sub\nVmRSS:\t   1234 kB\n") == 1234 and vm_rss_kib("Name:\tz\n") is None)
    manifest = ('[workspace]\nmembers = []\n\n[profile.release]\ncodegen-units = 1\n'
                'debug = false     # a comment\nlto = "fat"\nopt-level = 3\npanic = "abort"\n\n'
                '[profile.dev]\ndebug = true\n')
    expect("upstream's release profile becomes the environment of the router's build",
           upstream_release_profile(manifest) == {
               "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "1", "CARGO_PROFILE_RELEASE_DEBUG": "false",
               "CARGO_PROFILE_RELEASE_LTO": "fat", "CARGO_PROFILE_RELEASE_OPT_LEVEL": "3",
               "CARGO_PROFILE_RELEASE_PANIC": "abort"})
    expect("both routers start on one document: a router on the loopback, multicast scouting off",
           router_document(7447, None) == {"mode": "router", "listen": {"endpoints": ["tcp/127.0.0.1:7447"]},
                                            "scouting": {"multicast": {"enabled": False}}}
           and router_document(7448, 7447)["connect"] == {"endpoints": ["tcp/127.0.0.1:7447"]})
    expect("the router pair runs upstream's programs around each router, the API pair zenohd under each arm",
           client_arm("router", "W") == "U" and router_arm("router", "W") == "W"
           and client_arm("api", "W") == "W" and router_arm("api", "W") == "U")
    expect("peers listen and dial, clients dial the router, none scouts",
           peer_args("listen", 1) == ["-m", "peer", "-l", "tcp/127.0.0.1:1", "--no-multicast-scouting"]
           and client_args(2) == ["-m", "client", "-e", "tcp/127.0.0.1:2", "--no-multicast-scouting"])
    expect("no upstream tree, or one of another version, is refused",
           raises(Refusal, lambda: resolve_upstream(lambda: None, lambda r, v: True, "9.9.9"))
           and raises(Refusal, lambda: resolve_upstream(lambda: "/u", lambda r, v: False, "9.9.9"))
           and resolve_upstream(lambda: "/u", lambda r, v: v == "9.9.9", "9.9.9") == pathlib.Path("/u"))
    built = json.dumps({"reason": "compiler-artifact", "target": {"name": "wz-ap-demo", "kind": ["bin"]},
                        "executable": "/t/release/wz-ap-demo"})
    expect("the router's file is read from cargo's report",
           artifact_of(f"Compiling\n{built}\n", "wz-ap-demo", "bin") == pathlib.Path("/t/release/wz-ap-demo")
           and artifact_of(built, "wz-ap-demo", "example") is None)
    other = dict(reading_document([]), schema="x")
    expect("a reading of another schema is refused", raises(pm.Refused, lambda: check_reading(other, "r")))
    expect("a reading whose cells are not a list of records is refused",
           raises(pm.Refused, lambda: check_reading(reading_document({rate: fast}), "r"))
           and raises(pm.Refused, lambda: check_reading(reading_document([{"cell": rate, "arm": "W"}]), "r")))
    expect("the reading the runner starts from is one the gate reads",
           check_reading(reading_document([], record={"host": "h"}), "r")["cells"] == [])

    # The readers of the load program and of the plugin probes.
    load_lines = ["Opening", "ap msgs_per_s 10.0", "ap rtt_us 12.5", "ap error a put was refused: x",
                  "ap msgs_per_s 30"]
    expect("ap_load's lines are read by figure, and its reason to give up is found",
           ap_values(load_lines, "msgs_per_s") == [10.0, 30.0] and ap_values(load_lines, "rtt_us") == [12.5]
           and ap_error(load_lines) == "a put was refused: x" and ap_error(load_lines[:3]) is None)
    sink = [f"ap msgs_per_s {r}" for r in (100, 300, 200, 250, 150)]
    probes = [f"ap rtt_us {v}" for v in range(1, 201)]
    expect("the flows figures are the sink's median rate and the probes' 99th percentile",
           flows_figures(sink, probes) == {"msgs_per_s": 200.0, "rtt_p99_us": 198.0})
    expect("a flows window of too few reports, of no delivery or of too few probes is lost",
           raises(Lost, lambda: flows_figures(sink[:MIN_REPORTS - 1], probes))
           and raises(Lost, lambda: flows_figures(["ap msgs_per_s 0"] * MIN_REPORTS, probes))
           and raises(Lost, lambda: flows_figures(sink, probes[:MIN_PROBES - 1])))
    asked = [f"ap query_rtt_us {v}" for v in range(1, 101)] + ["ap queries_per_s 5000.0"]
    expect("the query figures are the percentiles of every timed query and the one rate",
           query_figures(asked, 100) == {"query_rtt_p50_us": 50.0, "query_rtt_p99_us": 99.0,
                                         "queries_per_s": 5000.0})
    expect("a getter that printed fewer round trips, or no rate, is lost",
           raises(Lost, lambda: query_figures(asked, 101)) and raises(Lost, lambda: query_figures(asked[:-1], 100)))
    expect("the churn figure is the watcher's median rate",
           window_median([f"ap tokens_per_s {r}" for r in (5, 1, 3, 4, 2)], "tokens_per_s") == 3.0)
    expect("a router-pair stream whose subscribers' side was saturated read the harness, not the router",
           harness_bound("router", 1.0, 36.0, 1.0, 10.0, 8, 4, 4) is not None
           and harness_bound("router", 79.0, 35.0, 1.0, 10.0, 8, 4, 4) is None)
    expect("a router-pair stream whose publishers' side was saturated read the harness, not the router",
           (harness_bound("router", 30.0, 5.0, 37.0, 10.0, 8, 4, 4) or "").startswith("the publishers' (client)")
           and harness_bound("router", 30.0, 5.0, 35.0, 10.0, 8, 4, 4) is None)
    expect("on a small host's layout of one two-thread core a side, a side is saturated sooner and caught",
           (harness_bound("router", 30.0, 2.0, 18.5, 10.0, 2, 2, 2) or "").startswith("the publishers' (client)")
           and (harness_bound("router", 30.0, 19.0, 2.0, 10.0, 2, 2, 2) or "").startswith("the subscribers'")
           and harness_bound("router", 30.0, 17.0, 17.0, 10.0, 2, 2, 2) is None)
    expect("an API-pair stream whose router was saturated read the router, not the programs",
           harness_bound("api", 72.0, 39.0, 39.0, 10.0, 8, 4, 4) is not None
           and harness_bound("api", 0.0, 40.0, 40.0, 10.0, 0, 4, 4) is None)
    with tempfile.TemporaryDirectory(prefix="ap-matrix-selftest-") as tmp:
        # Sixteen cores of two threads, core i holding CPUs i and i + 16: the router side's eight cores.
        wide = cpu_layout.read_topology(cpu_layout.fake_sys(pathlib.Path(tmp) / "wide",
                                                            [[i, i + 16] for i in range(16)]),
                                        set(range(32)), pathlib.Path(tmp) / "none")
        # Four cores of two threads, core i holding CPUs i and i + 4: one core a side.
        small = cpu_layout.read_topology(cpu_layout.fake_sys(pathlib.Path(tmp) / "small",
                                                             [[i, i + 4] for i in range(4)]),
                                         set(range(8)), pathlib.Path(tmp) / "none")
    routed = cpu_layout.derive(wide, "routed", tuple(LAYOUT_FLAGS))
    expect("a core-scaling cell takes one CPU of each of its cores, never two threads of one",
           scaling_cpus(routed, 2) == "5,6" and scaling_cpus(routed, 8) == "5,6,7,8,9,10,11,12")
    expect("a core-scaling cell names its cores as the width of either engine's router, and no other cell names one",
           [cell_width(f"router/scaling/r1/{n}") for n in CORES] == list(CORES)
           and all(cell_width(c) is None for c in cells if kind_of(c) == TIMED and workload_of(c) != "scaling")
           and router_width("U", 4) == {"WZ_CAPI_WORKER_THREADS": "4"}
           and router_width("W", 4) == {"ZENOH_RUNTIME": "(rx: (worker_threads: 4))"})
    one_core = cpu_layout.derive(small, "routed", tuple(LAYOUT_FLAGS))
    expect("a core-scaling cell of more cores than the router side has is skipped, though it has the CPUs",
           len(one_core.cpus("router")) == 2 and raises(Skipped, lambda: scaling_cpus(one_core, 2))
           and scaling_cpus(one_core, 1) == "3")
    # A fan-out's shape: its subscribers' side in proportion to its subscribers, refused where it does not fit.
    expect("a fan-out cell asks its subscribers' side CPUs in proportion, and no other cell asks a floor",
           cell_floor("router/fanout/r1/16") == {"server": cpu_layout.fanout_floor(16)}
           and cell_floor("api/fanout/r1/128") == {"server": cpu_layout.fanout_floor(128)}
           and all(not cell_floor(c) for c in cells if workload_of(c) != "fanout"))
    fan_cells = ["router/thr/r1/8", "router/fanout/r1/1", "router/fanout/r1/16", "router/fanout/r1/128"]
    derive_all = {role: "" for role in LAYOUT_FLAGS}
    small_base, small_placed, small_refused = run_layouts(derive_all, fan_cells, small)
    small_why = small_refused.get("router/fanout/r1/16", "")
    expect("on eight threads the sixteen-subscriber cell is refused before anything runs, and says why",
           set(small_refused) == {"router/fanout/r1/16", "router/fanout/r1/128"}
           and small_why.startswith("no layout of this host holds the cell: this host has 3 whole cores")
           and "server 3 CPUs at the least for a fan-out to 16 subscribers" in small_why
           and set(small_placed) == {"router/fanout/r1/1"}
           and small_placed["router/fanout/r1/1"].groups == small_base.groups == one_core.groups)
    wide_base, wide_placed, wide_refused = run_layouts(derive_all, fan_cells, wide)
    expect("on thirty-two threads every fan-out cell is placed, its subscribers' side in whole cores enough",
           not wide_refused and wide_base.groups == routed.groups
           and wide_placed["router/fanout/r1/16"].cpus("server") == [3, 4, 19, 20]
           and len(wide_placed["router/fanout/r1/128"].cpus("server")) == 18
           and wide_placed["router/fanout/r1/128"].whole("server")
           and "router/thr/r1/8" not in wide_placed)
    given_small = run_layouts({"client": "", "server": "2,6", "router": ""}, fan_cells, wide)[2]
    expect("a subscribers' side given by hand with fewer CPUs than a fan-out cell asks refuses that cell",
           set(given_small) == {"router/fanout/r1/16", "router/fanout/r1/128"}
           and "server (--server-cpus=2,6) gives 2 CPUs" in given_small["router/fanout/r1/16"])
    planned = reading_document([], record={"layout": small_base.record()})
    record_plan(planned, small_placed, small_refused)
    planned = check_reading(json.loads(json.dumps(planned)), "the planned reading")
    expect("a reading carries the layout of each cell that asked one and the reason of each refused",
           cell_layouts(planned)["router/fanout/r1/1"]["floor"]["server"]["cpus"] == 1
           and cell_layouts(planned)["router/fanout/r1/1"]["roles"] == small_base.record()["roles"]
           and planned["not_measured"]["router/fanout/r1/16"] == small_why)
    expect("a reading whose cell layout is no layout record is refused",
           raises(pm.Refused, lambda: check_reading(reading_document(
               [], record={"cell_layouts": {"router/fanout/r1/16": {"schema": "x"}}}), "r"))
           and raises(pm.Refused, lambda: check_reading(reading_document([], record={"cell_layouts": []}), "r")))
    expect("each side's share of its CPUs is read over the window, and a side of no CPU reads none",
           side_shares(5.0, 20.0, 9.0, 10.0, 1, 2, 3) == {"router": 0.5, "server": 1.0, "client": 0.3}
           and side_shares(5.0, 20.0, 9.0, 10.0, 0, 2, 3)["router"] == 0.0)
    expect("a reading with no layout is read as its recorded flags, or the old fixed layout, marked LEGACY",
           reading_layout(reading_document([], record={"client_cpus": "1,5", "server_cpus": "2,6",
                                                        "router_cpus": "3,7"}))["legacy"] == "flags"
           and reading_layout(reading_document([]))["roles"]["router"] == list(range(12, 20)))
    expect("a reading's own layout is read, and one of another shape is refused",
           reading_layout(reading_document([], record={"layout": routed.record()})) == routed.record()
           and raises(pm.Refused, lambda: check_reading(
               reading_document([{"cell": "c", "arm": "W", "rep": 1, "status": "lost"}],
                                record={"layout": {"schema": "x"}}), "r")))
    import nodrop
    stat_line = "4242 (kworker/12:1-events) S 2 0 0 0 -1 69238880 0 0 0 0 30 20 " + " ".join(["0"] * 23) + " 12 0"
    parsed = nodrop.task_stat(stat_line)
    expect("a task's stat line gives its name, the CPU it last ran on and its CPU seconds",
           parsed is not None and parsed[0] == "kworker/12:1-events" and parsed[1] == 12
           and abs(parsed[2] - 50 / nodrop.CLOCK_TICKS) < 1e-9 and nodrop.task_stat("4242 (cut") is None)
    before = {1: ("kworker/12:1", 12, 1.0), 2: ("cc1", 13, 0.0), 3: ("runner", 12, 0.0), 4: ("elsewhere", 2, 0.0)}
    after = {1: ("kworker/12:1", 12, 1.5), 2: ("cc1", 13, 2.0), 3: ("runner", 12, 9.0), 4: ("elsewhere", 2, 9.0),
             5: ("born-late", 12, 7.0)}
    expect("the foreign tasks are those that lived through the run on a pinned CPU, not the runner's, most first",
           foreign_tasks(before, after, {12, 13}, {3}) == "cc1 2.00 s, kworker/12:1 0.50 s"
           and foreign_tasks(before, before, {12}, set()) == "no task that lived through the run")
    store = plugin_document("storage_manager", 7447, "/z/libzenoh_plugin_storage_manager.so", None)
    rest = plugin_document("rest", 7447, "/z/libzenoh_plugin_rest.so", 8000)
    expect("a plugin document is the router document with zenohd's section of the plugin, required",
           {k: v for k, v in store.items() if k != "plugins"} == router_document(7447, None)
           and store["plugins"] == {"storage_manager": {
               "__required__": True, "__path__": "/z/libzenoh_plugin_storage_manager.so",
               "storages": {"ap": {"key_expr": "ap/store/**", "volume": "memory"}}}}
           and rest["plugins"] == {"rest": {"__required__": True, "__path__": "/z/libzenoh_plugin_rest.so",
                                            "http_port": "127.0.0.1:8000"}})
    expect("z_get's replies are compared sorted, an admin query's by key with the zenoh id replaced",
           z_get_answer(">> Received ('ap/store/b': 'two')\n>> Received ('ap/store/a': 'one')\nother\n")
           == "ap/store/a: one; ap/store/b: two"
           and z_get_answer(">> Received ('@/0a1b/router/status/plugins/x/version': 'v1')\n", keys_only=True)
           == "@/<zid>/router/status/plugins/x/version"
           and z_get_answer("Opening session...\n") == f"{FAILED}no reply")
    expect("z_sub's deliveries are compared in the order they arrived",
           z_sub_answer(">> [Subscriber] Received PUT ('ap/rest/p': 'one')\n"
                        ">> [Subscriber] Received DELETE ('ap/rest/p': '')\n")
           == "PUT ap/rest/p: one; DELETE ap/rest/p: " and z_sub_answer("") == f"{FAILED}nothing delivered")
    sample = b'[{"key":"ap/rest/q","value":"answer","encoding":"zenoh/string","timestamp":"7/0a"}]'
    admin = b'[{"key":"@/0a1b/router/status/plugins/rest/port","value":8000}]'
    expect("an HTTP answer drops what each run mints, keeps the rest, and a failed status shows nothing",
           http_answer(200, "application/json", sample)
           == '200 [{"encoding": "zenoh/string", "key": "ap/rest/q", "value": "answer"}]'
           and http_answer(200, "text/plain", b"answer") == "200 answer"
           and http_answer(200, "application/json; charset=utf-8", admin, keys_only=True)
           == '200 ["@/<zid>/router/status/plugins/rest/port"]'
           and http_answer(404, "text/plain", b"").startswith(FAILED))
    checked = PLUGIN_CHECKS["storage_manager"]
    reference = {name: f"answer {name}" for name in checked}
    unlike = dict(reference, **{"get-one": f"{FAILED}no reply", "admin": "other"})
    short, said, table = plugin_shortfall("storage_manager", {"U": reference, "W": unlike})
    expect("a plugin's shortfall counts the checks the wz router answers unlike zenohd",
           short == 2 and said.startswith(f"{len(checked) - 2} of {len(checked)} checks")
           and said.endswith("get-one, admin") and table["admin"] == {"U": "answer admin", "W": "other", "same": False}
           and plugin_shortfall("storage_manager", {"U": reference, "W": dict(reference)})[0] == 0)
    expect("a check zenohd itself showed nothing in is refused, never counted",
           raises(Lost, lambda: plugin_shortfall("storage_manager", {"U": unlike, "W": reference})))
    try:
        given_bins(pathlib.Path("/nonexistent-ap-matrix-bins"))
        lacked = ""
    except Refusal as why:
        lacked = str(why)
    expect("a run's programs include ap_load of each arm, and zenohd's plugin libraries are not required",
           f"{LOAD}_U" in lacked and f"{LOAD}_W" in lacked and "libzenoh_plugin" not in lacked)
    swap = json.loads(ENGINE_SWAP_TABLE.read_text(encoding="utf-8"))["swaps"]["router"]["cells"]
    expect("the engine form reads every cell of the router's swap, each off a cell of the matrix that has its figure",
           set(ENGINE_SWAP_CELLS) == set(swap)
           and all(cell in cells and metric in metrics_of(cell) for cell, metric in ENGINE_SWAP_CELLS.values()))
    expect("the engine form refuses a cell the router's swap is not read on and takes the swap's cells",
           raises(ValueError, lambda: engine_cells(["router/fanout/r1/16", "api/thr/p2p/8"]))
           and engine_cells(["router/heap/r1/1024", "router/scaling/r1/2"])
           == ["router/heap/r1/1024", "router/scaling/r1/2"])

    def ran(cell: str, arm: str, figure: dict, status: str = "measured") -> dict:
        return {"cell": cell, "arm": arm, "rep": 0, "status": status, "figures": figure}

    import engine_swap_perf_gate as esg
    import kit_compare

    swap_text = ENGINE_SWAP_TABLE.read_text(encoding="utf-8")
    table = esg.parse_table(swap_text)

    def spec_of(row: dict) -> dict:
        return {k: v for k, v in row.items() if k not in esg.CELL_FIGURES}

    swept = engine_swap_figures(
        [ran("router/thr/r1/8", "U", {"msgs_per_s": v}) for v in (3.0, 1.0, 2.0)]
        + [ran("router/thr/r1/8", "W", {"msgs_per_s": v}) for v in (5.0, 4.0)]
        + [ran("router/heap/r1/1024", "U", {"heap_peak_kib": v}) for v in (9.0, 8.0)]
        + [ran("router/heap/r1/1024", "W", {"heap_peak_kib": 7.0}),
           ran("router/heap/r1/1024", "W", {}, "lost")], "run-1", table)
    thr = swept["swaps"].get("router", {}).get("router-8B-throughput", {})
    _, low, high = kit_compare.bootstrap_ratio([5.0, 4.0], [3.0, 1.0, 2.0])
    expect("an engine cell is the table's with each engine's median, their ratio, its bootstrap "
           "interval and the repetitions of each",
           swept["run"] == "run-1" and list(swept["swaps"]) == ["router"]
           and thr.get("tokio") == 2.0 and thr.get("coop") == 4.5 and thr.get("ratio") == 2.25
           and thr.get("interval") == [round(low, 4), round(high, 4)]
           and thr.get("boots") == {"tokio": 3, "coop": 2} and thr.get("run") == "run-1"
           and spec_of(thr) == spec_of(table["swaps"]["router"]["cells"]["router-8B-throughput"]))
    short = swept["not_measured"].get("heap-peak", "")
    expect("a cell read on one engine fewer times than an interval needs is named with that engine",
           set(swept["not_measured"]) == {"heap-peak"} and "the cooperative engine" in short
           and "the tokio engine" not in short)
    # The cell as a table holds it before a run: the live table's has figures, or the other mark, once
    # one has read it.
    unread = esg.parse_table(swap_text)
    cells_of_swap = unread["swaps"]["router"]["cells"]
    cells_of_swap["core-scaling-2-cores"] = {
        **{k: v for k, v in cells_of_swap["core-scaling-2-cores"].items()
           if k not in (esg.LOSES, esg.UNREAD, esg.UNMEASURED)},
        **dict.fromkeys(esg.CELL_FIGURES), esg.UNREAD: {"why": "no machine reads it"}}
    scaled_cells = engine_swap_figures([ran("router/scaling/r1/2", arm, {"msgs_per_s": v})
                                        for arm, v in (("U", 4.0), ("U", 5.0), ("W", 2.0), ("W", 2.5))],
                                       "run-2", unread)
    scaled = scaled_cells["swaps"]["router"].get("core-scaling-2-cores", {})
    filled = esg.parse_table(esg.fill_table(esg.table_text(unread), scaled_cells))
    expect("--fill takes the engine cells as they are written, a cell's unread mark taken off, "
           "and the gate reads the cell",
           bool(scaled) and esg.UNREAD not in scaled
           and filled["swaps"]["router"]["cells"]["core-scaling-2-cores"] == scaled
           and esg.cell_state(scaled) == "lost")
    with tempfile.TemporaryDirectory() as scratch:
        run_name = pathlib.Path(scratch).name
        reported = engine_report({"record": {"host": "h", "tree": "0123456789abcdef", "reps": 2},
                                  "cells": [ran("router/thr/r1/8", arm, {"msgs_per_s": v})
                                            for arm, v in (("U", 1.0), ("U", 1.0), ("W", 2.0), ("W", 2.0))]},
                                 pathlib.Path(scratch), ["router/thr/r1/8"])
        written = json.loads((pathlib.Path(scratch) / "engine_swap.json").read_text(encoding="utf-8"))
        paired = engine_report({"record": {"host": "h", "tree": "0123456789abcdef", "reps": 2,
                                           "router_arms": {"U": {"commit": "a" * 40}, "W": {"commit": "b" * 40}}},
                                "cells": [ran("router/thr/r1/8", arm, {"msgs_per_s": v})
                                          for arm, v in (("U", 1.0), ("U", 1.0), ("W", 2.0), ("W", 2.0))]},
                               pathlib.Path(scratch), ["router/thr/r1/8"])
        paired_cell = json.loads((pathlib.Path(scratch) / "engine_swap.json").read_text(
            encoding="utf-8"))["swaps"]["router"].get("router-8B-throughput", {})
        unreported = engine_report({"cells": []}, pathlib.Path(scratch), ["router/scaling/r1/1"])
        left = json.loads((pathlib.Path(scratch) / "engine_swap.json").read_text(encoding="utf-8"))
    reported_cell = written["swaps"]["router"].get("router-8B-throughput", {})
    expect("the engine form's end writes the cells --fill takes, 0 when each selected cell was measured "
           "and 3 when one has no record",
           reported == 0 and reported_cell.get("ratio") == 2.0 and reported_cell.get("interval") == [2.0, 2.0]
           and reported_cell.get("run") == f"{run_name} (h, tree 0123456789, 2 alternating repetitions of each engine)"
           and unreported == 3 and set(left["not_measured"]) == {"core-scaling-1-core"}
           and left["swaps"] == {"router": {}})
    expect("a run of two trees' arms is named by the commit of each engine's arm",
           paired == 0 and paired_cell.get("run") == f"{run_name} (h, tokio {'a' * 10}, coop {'b' * 10}, "
                                                      "2 alternating repetitions of each engine)")
    zid = "0123456789abcdef0123456789abcdef"
    expect("router_node's ready line gives the zid it serves as, and nothing before it is said",
           ready_zid(f"router_node: opening\nrouter_node: ready zid={zid}\n") == zid
           and ready_zid("router_node: opening\n") is None
           and ready_zid(f"router_node: ready zid={zid[:-1]}\n") is None)
    doc_path = pathlib.Path("/r/doc.json5")
    expect("a router starts on the document as zenohd's -c, the wz router's --config, or router_node's serve",
           router_argv("U", doc_path, 7447, None, False) == ["-c", str(doc_path)]
           and router_argv("W", doc_path, 7447, None, False) == ["--config", str(doc_path)]
           and router_argv("W", doc_path, 7447, 7448, True)
           == ["serve", "--config", str(doc_path), "--listen", "tcp/127.0.0.1:7447",
               "--connect", "tcp/127.0.0.1:7448"]
           and router_argv("U", doc_path, 7447, None, True)
           == ["serve", "--config", str(doc_path), "--listen", "tcp/127.0.0.1:7447"])
    try:
        given_bins(pathlib.Path("/nonexistent-ap-matrix-bins"), engines=True)
        lacked_engines = ""
    except Refusal as why:
        lacked_engines = str(why)
    expect("the engine form's programs are upstream's of arm U and a router of each engine",
           all(f"{n}, " in lacked_engines + ", " for n in ("router_U", "router_W", "z_pub_thr_U", f"{LOAD}_U"))
           and "z_pub_thr_W" not in lacked_engines and f"{LOAD}_W" not in lacked_engines)
    import capability_cost_gate as ccg
    cases = {case.id: case for case in ccg.CASES}
    own = (cases[ENGINE_ROUTER_CASE].features or "").split(",") if ENGINE_ROUTER_CASE in cases else []
    expect("this tree's router-node size case gives arm W: the router node on the cooperative engine",
           "router-node" in own and ENGINE_FEATURE_OF_ARM["W"] in own and ENGINE_FEATURE_OF_ARM["U"] not in own)
    said = subprocess.run(["python3", "-I", "-c", CASE_OF_TREE, ENGINE_ROUTER_CASE, ",".join(ENGINE_ROUTER_CAPABILITIES)],
                          cwd=ROOT, capture_output=True, text=True, check=False)
    told = json.loads(said.stdout) if said.returncode == 0 else {}
    expect("an arm's tree tells its case as its build names it, with the capabilities added",
           told.get("package") == ccg.artifact_package(cases[ENGINE_ROUTER_CASE].package)
           and set(str(told.get("features", "")).split(",")) >= {"router-node", "os-host", *ENGINE_ROUTER_CAPABILITIES}
           and told.get("profile") == cases[ENGINE_ROUTER_CASE].profile)
    unknown = subprocess.run(["python3", "-I", "-c", CASE_OF_TREE, "no-such-case", ""], cwd=ROOT,
                             capture_output=True, text=True, check=False)
    expect("an arm's tree refuses a case it does not define", unknown.returncode != 0 and "no-such-case" in unknown.stderr)
    arm_dirs = {"U": pathlib.Path("/arms/tokio"), "W": pathlib.Path("/arms/coop")}
    expect("--engine-arms names the directory of each arm once",
           parse_engine_arms("U=/arms/tokio,W=/arms/coop") == arm_dirs
           and raises(ValueError, lambda: parse_engine_arms("U=/arms/tokio"))
           and raises(ValueError, lambda: parse_engine_arms("U=/a,U=/b,W=/c"))
           and raises(ValueError, lambda: parse_engine_arms("X=/a,U=/b,W=/c"))
           and raises(ValueError, lambda: parse_engine_arms("U=,W=/c")))
    expect("the arms belong to the engine form, which builds its routers from them or takes them built",
           engine_arms_of(True, "U=/arms/tokio,W=/arms/coop", False) == arm_dirs
           and engine_arms_of(True, "", True) is None and engine_arms_of(False, "", False) is None
           and raises(ValueError, lambda: engine_arms_of(False, "U=/a,W=/b", False))
           and raises(ValueError, lambda: engine_arms_of(True, "", False)))
    digest = "d" * 64

    def arm_record(commit: str, features: str, headers: str = digest) -> dict:
        return {"commit": commit, "features": features, "headers": headers}

    pair = {"U": arm_record("a" * 40, "engine-tokio,router-node,concurrent-reads"),
            "W": arm_record("b" * 40, "os-host,router-node,concurrent-reads")}
    same = {"U": pair["U"], "W": arm_record("b" * 40, "engine-tokio,os-host,router-node")}
    nodeless = {"U": pair["U"], "W": arm_record("b" * 40, "os-host")}
    other_headers = {"U": arm_record("a" * 40, pair["U"]["features"], "e" * 64), "W": pair["W"]}
    expect("two arms are one pair when each carries its own engine and the router node, laid out for these headers",
           engine_arm_problems(pair, digest) == [])
    expect("an arm that carries the other arm's engine, no router node, other headers or no record is refused",
           any("the other arm's engine" in p for p in engine_arm_problems(same, digest))
           and any("without router-node" in p for p in engine_arm_problems(nodeless, digest))
           and any("headers of digest" in p for p in engine_arm_problems(other_headers, digest))
           and engine_arm_problems({"W": pair["W"]}, digest) == ["arm U has no record"]
           and any("without engine-tokio" in p for p in engine_arm_problems({"U": pair["W"], "W": pair["W"]}, digest)))
    with tempfile.TemporaryDirectory(prefix="ap-matrix-arm-") as scratch:
        empty = pathlib.Path(scratch) / "empty"
        empty.mkdir()
        used = pathlib.Path(scratch) / "used"
        used.mkdir()
        (used / "left").write_text("", encoding="utf-8")
        expect("an arm is refused from a directory that holds no tree, and into one already written, before it "
               "builds anything",
               raises(Refusal, lambda: engine_arm(empty, pathlib.Path(scratch) / "into", "c" * 40))
               and raises(Refusal, lambda: engine_arm(ROOT, used, "c" * 40)))
        asked_arm: list = []

        def made_arm(src: pathlib.Path, into: pathlib.Path, commit: str) -> dict:
            asked_arm.append((src, into, commit))
            return {"features": "os-host"}

        def refused_arm(src: pathlib.Path, into: pathlib.Path, commit: str) -> dict:
            raise Refusal("the selftest's arm refuses")

        expect("engine-arm builds the tree it is given into its directory for the commit named",
               engine_arm_door([str(empty), str(used), "--commit", "c" * 40], made_arm) == 0
               and asked_arm == [(empty, used, "c" * 40)])
        expect("engine-arm refuses an arm of no known commit and builds nothing, and a refused build exits 2",
               engine_arm_door([str(empty), str(used)], made_arm) == 64
               and engine_arm_door([str(empty), str(used), "--commit", "main"], made_arm) == 64
               and len(asked_arm) == 1
               and engine_arm_door([str(empty), str(used), "--commit", "c" * 40], refused_arm) == 2)
    manifest = (ROOT / "crates" / "wz-capi-c" / "Cargo.toml").read_text(encoding="utf-8")
    default = re.search(r"^default = \[$(.*?)^\]$", manifest, re.M | re.S)
    expect("the engine form's routers carry capabilities of the C library's default, and reads of several faces",
           default is not None
           and all(re.search(rf'^ +"{name}",$', default.group(1), re.M) for name in ENGINE_ROUTER_CAPABILITIES)
           and "concurrent-reads" in ENGINE_ROUTER_CAPABILITIES)
    # The build-only door: what it builds and records, a refused build, and a directory it does not reuse.
    with tempfile.TemporaryDirectory(prefix="ap-matrix-build-") as scratch:
        asked: list = []

        def made(run: pathlib.Path, arms: dict[str, pathlib.Path] | None) -> tuple[dict[str, pathlib.Path], dict]:
            asked.append((run, arms))
            (run / "bin").mkdir()
            return {}, {"rustc": "rustc selftest"}

        def refused(run: pathlib.Path, arms: dict[str, pathlib.Path] | None) -> tuple[dict[str, pathlib.Path], dict]:
            raise Refusal("the selftest's build refuses")

        built = pathlib.Path(scratch) / "built"
        said = cmd_build(built, arm_dirs, made)
        kept = built / "build.json"
        expect("build builds into the run's directory, passes the engine arms on and records what it built",
               said == 0 and asked == [(built, arm_dirs)] and (built / "bin").is_dir()
               and kept.is_file() and json.loads(kept.read_text(encoding="utf-8")) == {"rustc": "rustc selftest"})
        expect("build into a directory a run already wrote is refused, and nothing is built",
               cmd_build(built, None, made) == 2 and len(asked) == 1)
        failed = pathlib.Path(scratch) / "failed"
        expect("a refused build exits 2 and records nothing",
               cmd_build(failed, None, refused) == 2 and not (failed / "build.json").exists())
        expect("the build subcommand refuses a used directory before it builds anything",
               build_door(["--run", str(built)], made) == 2 and len(asked) == 1)
        fresh = pathlib.Path(scratch) / "fresh"
        expect("the build subcommand refuses the engine form with no arms, and arms with no engine form",
               build_door(["--run", str(fresh), "--router-engines"], made) == 64
               and build_door(["--run", str(fresh), "--engine-arms", "U=/arms/tokio,W=/arms/coop"], made) == 64
               and len(asked) == 1 and not fresh.exists())
        expect("the build subcommand passes its directory and the engine arms on",
               build_door(["--run", str(fresh), "--router-engines", "--engine-arms", "U=/arms/tokio,W=/arms/coop"],
                          made) == 0 and asked[-1] == (fresh, arm_dirs))
    compiler = shutil.which("cc")
    if compiler is None:
        expect("router_node's own selftest needs a C compiler (cc), and none is on PATH", False)
    else:
        with tempfile.TemporaryDirectory() as scratch:
            program = pathlib.Path(scratch) / "router_node_selftest"
            made = subprocess.run([compiler, "-std=gnu11", "-DROUTER_NODE_SELFTEST", str(ROUTER_NODE), "-o",
                                   str(program)], capture_output=True, text=True, check=False)
            said = subprocess.run([str(program)], capture_output=True, text=True, check=False) \
                if made.returncode == 0 else None
        expect(f"router_node's own selftest passes ({made.stderr.strip() or (said.stdout.strip() if said else '')})",
               made.returncode == 0 and said is not None and said.returncode == 0)
    print(f"  ap-matrix selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    if argv[1:] == ["--selftest"]:
        return cmd_selftest()
    if len(argv) in (2, 3) and argv[1] == "--check-table":
        return check_table(pathlib.Path(argv[2]) if len(argv) == 3 else TABLE)
    if len(argv) >= 2 and argv[1] in ("--gate", "--fill"):
        parser = argparse.ArgumentParser(prog=f"ap_matrix.py {argv[1]}")
        parser.add_argument("reading")
        parser.add_argument("--table", default=str(TABLE))
        if argv[1] == "--fill":
            parser.add_argument("--write", action="store_true")
            args = parser.parse_args(argv[2:])
            return cmd_fill(pathlib.Path(args.reading), pathlib.Path(args.table), args.write)
        args = parser.parse_args(argv[2:])
        return cmd_gate(pathlib.Path(args.reading), pathlib.Path(args.table))
    if len(argv) in (2, 3) and argv[1] == "cells":
        return cmd_cells(argv[2] if len(argv) == 3 else "all")
    if len(argv) >= 2 and argv[1] in ("build", "run", "engine-arm"):
        # Every program of a run and its probes is built with the pinned C compiler, given to this
        # process and so to cargo's link and each `cc` (pinned_cc.py); a machine without it is not
        # measured with its own. Readings made before the pin were made with the machine's cc.
        try:
            pinned_cc.use()
        except pinned_cc.Refused as why:
            print(f"ap-matrix: NOT-MEASURED, {why}", flush=True)
            return 2
    if len(argv) >= 2 and argv[1] == "build":
        return build_door(argv[2:], build)
    if len(argv) >= 2 and argv[1] == "engine-arm":
        return engine_arm_door(argv[2:], engine_arm)
    if len(argv) < 2 or argv[1] not in ("run", "plan"):
        print(__doc__, file=sys.stderr)
        return 64
    parser = argparse.ArgumentParser(prog=f"ap_matrix.py {argv[1]}")
    parser.add_argument("--cells", required=True)
    parser.add_argument("--client-cpus", default="", help="the client side's CPUs; unset, derived (cpu_layout.py)")
    parser.add_argument("--server-cpus", default="", help="the server side's CPUs; unset, derived (cpu_layout.py)")
    parser.add_argument("--router-cpus", default="", help="the router side's CPUs; unset, derived (cpu_layout.py)")
    if argv[1] == "plan":
        return cmd_plan(parser.parse_args(argv[2:]))
    parser.add_argument("--run", required=True)
    parser.add_argument("--reps", type=int, default=5)
    parser.add_argument("--warmup-s", type=float, default=3.0)
    parser.add_argument("--window-s", type=float, default=10.0)
    parser.add_argument("--pings", type=int, default=20000)
    parser.add_argument("--queries", type=int, default=20000)
    parser.add_argument("--bin-dir", default="")
    parser.add_argument("--table", default=str(TABLE))
    parser.add_argument("--router-engines", action="store_true")
    parser.add_argument("--engine-arms", default="")
    return cmd_run(parser.parse_args(argv[2:]))


if __name__ == "__main__":
    sys.exit(main(sys.argv))
