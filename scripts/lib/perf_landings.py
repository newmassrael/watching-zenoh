#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the performance of main read after each landing, on every board,
and what a landing made worse written under its name.

    perf_landings.py [--board NAME]... [--since COMMIT] [--at COMMIT] [--write]
    perf_landings.py --count-plan
    perf_landings.py --count-unit UNIT --since COMMIT
    perf_landings.py --boards
    perf_landings.py --pair-units SET
    perf_landings.py --check
    perf_landings.py --selftest

The size of a change's images is judged before it lands (scripts/size-verdict.sh); what a landing costs
in time, rate, CPU, memory and instructions is read here, after it. No landing waits for it
and none is refused by it: main is read after it has moved, and each landing that made a figure worse
is a row of what is owed (deploy/perf_landings.json).

## The boards

A board is one measurement of the tree (BOARDS): the bx command that makes it, what its run leaves,
read into rows, and the files that are its instrument. Each row is a figure of a cell, in one of two
kinds:

- a COUNT (instructions per operation, read by callgrind): deterministic, one run reads it. Two counts
  differ when they differ by more than scripts/host-bench/opcount_agree.py's tolerance, and only
  counts of one instrument (the tools a count depends on besides the tree, as each run records them)
  are compared: a reading of another instrument is no reading of the same thing.
- a COST RATIO of a sampled figure (a time, a rate, CPU or resident memory), wz's over the reference
  measured in the same run (zenoh-pico, the other engine), with its 95% bootstrap interval: below 1 is
  wz ahead. The reference is the run's own control, so what the machine did to the run is in both
  arms and out of the ratio. Two ratios differ only when their intervals do not meet: worse when the
  later interval lies wholly above the earlier one. Anything else is no difference, never a retry.

A board whose run cannot yet be made by bx says why (its gap) and is not read. The board of the counts, pico-ir, is
judged after each landing ("The counts") and is not read here.

The Windows widths are boards of one commit each (pico-windows-x64, pico-windows-x86): their commands
(bx.toml `[commands.pico-perf-windows-<width>]`) build the commit's package of zenoh-pico's preset on a Windows
measurement machine, run the matrix there as a measured lane and bring its run directory back, whose perf.json is
read here (`read_perf_run`). A Windows machine is sent the files and no .git, so a commit's run is told the tree
by `WZ_BUILD_SOURCE`, which the checkout that asks states (`stated_source`).

A run that measured arm X, an external library of the pico API, which the matrix measures only when the
environment names one (perf_matrix.py, `WZ_PERF_EXTERNAL_LIB`), has W over X as rows of its own beside W over
P (`external_rows`), each named by the digest of the library and by no name of it, so a row is compared with a
reading of the same library alone and the register holds no library's name. Their target, W over X below 1, is
the table of W over X outside the repository (`WZ_PERF_EXTERNAL_TABLE`).

## What is read

The landings are main's first parents. A board reads a landing that changed something the measured
build is made from (BUILT_FROM) or the board's instrument. A landing that changed the instrument begins
the board anew: the rows are read against its reading from then on, and nothing across it is compared.
Only the newest landing is measured, against the board's last reading; where a row is worse, the
landings between are halved, the half that is worse halved again, until each worsening is one
landing's. A span whose halves are each no difference, or with a landing between that could not be
measured, is written with `since`, unnamed. Every reading is kept by tree and board, so no tree is
measured twice.

## The paired boards

A paired board (pico-linux) measures a landing beside main before it, in one run: bx builds the arms of each
commit once, outside the measurement machine, as the product actions of the board's check set (bx.toml
[checks.perf-pair], sources `head` and `base`), and the set's one unit measures both in one admission of a
measurement machine, each repetition starting one arm later. A row is read three ways: each commit's figure
over the reference of the same run, and the commit's over the one before, whose interval alone says worse,
better or the same. A worse stretch is halved by measuring each half as a pair. Both commits are built and
measured by the scripts of the commit main is read at, so no landing begins the board anew; a pair is kept by
the two trees and that instrument. A row a pair owes runs from the figure before, as the run read it, to that
times the lower end of the step's interval.

## The counts

What an operation of the pico C library executes is judged after each landing, by a check set bx runs then
(bx.toml [checks.postsubmit-counts], `[land] after`), so no landing waits for it. `--count-plan` is the set's
plan: a unit for each form of the library (COUNT_UNITS), or none where the landing changed nothing the library is
made from (`library_reads`). A unit reads one pair, the library of a commit before and the landing's, both built
and counted in one run (`scripts/pico-compare.sh opcount-pair`), and compares the cells of the counts' ratchet
(scripts/lib/opcount_ratchet.py) by its tolerance. A pair needs no row and no instrument of an earlier run.

The commit before is the last one the unit passed at, so a unit that is red stays red until the figure is back or
its rise is explained, and landings that came while a pair ran are read as one pair after it. A rise is explained
where the ratchet's rows are: a row `raised`, with its reason and owner, at a commit after the one before
(`opcount_ratchet.py --write --raise`); the cell is then held to what that commit reads. Any other rise ends the
unit red with the landing it came in by, found by halving the landings between, each reading a pair with the same
tip; what that cell's functions moved by stands above the last line, the largest first (functions.tsv of the
run). The unit says too how many lines the library is written in at both ends, tests and comments left out
(`code_lines`), and its last line is the whole of it in one sentence: what that has no room for is left out whole, and it
ends with the file that holds every function of the cells that rose (`RISEN`), which bx brings back with the run.

## Goals

Every figure a measurement read is on a board, with its baseline, its target and, while it falls short, its
owner (GOALS, deploy/perf_goals.json): wz's figure and the reference's of one run, where and when it was read,
a bound `at_most` of the board's figure, and the id of the recorded item that pays the gap: an open debt of
the store's inventory (an entry of the open-debt register that is active) or a step of the size register that
is not withdrawn (`owners_of`). A board whose gate judges by a table of its own names that table instead
(`Board.goals`); its rows carry their owners there: a held row its debt, an engine swap's cell the debt its
`loses` mark is filed under. `--check` refuses a goal or a row that falls short of its target (for a table,
of a WIN: a tie is none) and names no owner, or names one neither register has.

## What is owed

A row holds a figure from `before` to `after` of one board's row: for a count the two counts, for a
ratio the upper end of the earlier interval and the lower end of the later one, the part the two
readings prove. The rows of a figure are a stack over the best it was read at: a landing that makes it
worse puts its part on the stack, a reading proven better (its upper end, or its count) takes off the
top, whichever landing it is. A row a person accepted (`accepted`, the reason) keeps its part out of what
is owed. A repetition wz lost (a defect, not noise) is a row with `lost`, gone when a reading measures
the cell again.

## A reading

What was read last is `landings.jsonl` beside the readings
(`$WZ_PERF_RECEIPTS`). `--write` writes the register in the checkout for a session to commit; without it
a run says what it would write and keeps nothing. `--at` reads main at COMMIT. The first run reads the
newest landing against main before it; `--since` reads from the landing that brought COMMIT. A commit is
measured in `$WZ_PERF_BASE_WT` (made once: `bx-wt new perf-base`), moved to it under a lock, with
`bx --command`. A sampled board's command goes to a measurement machine alone (`only_on` in bx.toml), of the
platform its command runs on; `$WZ_PERF_HOST` chooses among the Linux ones and `$WZ_PERF_WINDOWS_HOST` among the
Windows ones (HOST_VARIABLES; bx asks for a reason with either), and with neither bx places the run on any.

Exit status: 0 read, or nothing to read; 1 (--count-unit) a cell rose and no row says why; 2 the checkout or the
register cannot be used; 3 a board's newest landing, or a cell of the counts, could not be measured.
"""

from __future__ import annotations

import argparse
import collections
import datetime as dt
import contextlib
import fcntl
import hashlib
import io
import itertools
import json
import math
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable, Iterator
from dataclasses import dataclass, replace
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host-bench"))

import kit_compare  # noqa: E402
import lane_graph  # noqa: E402
import opcount_agree  # noqa: E402
import opcount_ratchet  # noqa: E402
import opcount_waits  # noqa: E402
import perf_matrix as pm  # noqa: E402
import postsubmit_forms as turns  # noqa: E402
import rust_comments  # noqa: E402
from git_tree import FIXTURE_COMMIT_ENV, Fixture, GitError, GitTree  # noqa: E402
from red_life import git  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
REGISTER = "deploy/perf_landings.json"
#: Each figure's baseline, target and the recorded item that pays its gap (module doc, Goals).
GOALS = "deploy/perf_goals.json"
GOALS_SCHEMA = "wz-perf-goals/1"
#: The two registers an owner is named from: the size register's steps (one not withdrawn), and the open debts of
#: the store's inventory (an entry of the open-debt register that is active).
SIZE_REGISTER = "deploy/size-steps/register"
STORE = "docs/.atomic/workspace.atomic.json"
OPEN_DEBT_SOURCE = "open-debt register"
#: The tables of held rows a board's own gate judges, each row `{"held": ..., "debt": ...}` (perf_matrix.py,
#: mcu_speed.py, ap_matrix.py), the engine swaps' table, and the debt a row names before it is filed.
HELD_TABLES = ("wz-pico-perf-ceiling/2", "wz-pico-perf-ceiling-mcu/1", "wz-ap-superiority/1")
SWAP_TABLE = "wz-engine-swap-perf/3"
UNFILED_DEBT = "debt-TBD"
SCHEMA = "wz-perf-landings/1"
RECEIPT_SCHEMA = "wz-perf-landing-reading/1"
PAIR_SCHEMA = "wz-perf-landing-pair/1"
JOURNAL = "landings.jsonl"
#: What a measured build is made from: the sources, the pins, the declared features and the scripts
#: that build it. A path that ends in `/` is everything under it.
BUILT_FROM = (
    "crates/", "out/", "vendor/", "third-party/", "configs/", ".cargo/", "rust-toolchain.toml",
    "deploy/wz-config.toml", "scripts/lib/capability_cost_gate.py", "scripts/lib/build_normalization.py",
    "scripts/lib/decl_toml.py", "scripts/lib/wz_config.py",
)
#: How many landings a run looks back over.
DEPTH = 400
COUNT, RATIO = "count", "ratio"
LOST = "wz-lost"
WORSE, BETTER, SAME, UNKNOWN = "worse", "better", "same", "unknown"
EXIT_OK, EXIT_ROSE, EXIT_USAGE, EXIT_UNREAD = 0, 1, 2, 3
#: The check set of bx.toml the counts are judged by after each landing (module doc, The counts), and its units: the
#: form of the library each reads. `mt` is the package's.
COUNTS_SET = turns.COUNTS_SET
COUNT_UNITS = ("counts-mt",)
#: The library the counts are of, and what its build reads that is none of its packages.
COUNTS_LIBRARY = "wz-capi-pico-lib"
COUNTS_RECIPE = tuple(path for path in BUILT_FROM if path not in ("crates/", "out/", "vendor/", "third-party/"))
#: Where a run of the counts leaves what it read (pico-compare.sh, by the host's name).
COUNTS_LAST = "target/pico-compare/opcount-last"
#: The tools a run of the counts needs, as `[commands.pico-opcount]` of bx.toml names them.
COUNTS_NEEDS = ("valgrind", "callgrind_annotate", "cmake", "cc")
#: Where a unit leaves every function of the cells that rose, which its last line has no room for.
RISEN = "target/pico-compare/{}.tsv"
#: The most characters of a unit's last line, which bx keeps with a verdict and the queue's table shows.
SAID_MOST = turns.gate_turn.SAID_CHARS
#: The most functions that sentence names of a cell, and what of a function's path is not its own name.
MOST_SAID = 8
_GENERICS = re.compile(r"<[^<>]*>")
_OWN_NAME = re.compile(r"(?!h[0-9a-f]{16}$)[A-Za-z_]\w*")
#: How many functions of a cell that rose a unit names.
FUNCTIONS_NAMED = 20
OWED_KEYS = {"board": str, "row": str, "landing": str, "subject": str, "date": str}
OWED_OPTIONAL = {"before": (int, float), "after": (int, float), "lost": str, "since": str, "instrument": str,
                 "accepted": str, "owner": str}


class Unread(Exception):
    """A commit's board could not be measured, or a row is not in its reading."""


@dataclass(frozen=True)
class Row:
    """One figure of a reading: a count (`lo`, `point` and `hi` the count) or a cost ratio with its
    interval, or a state with no figure (`why`)."""

    state: str
    point: float = 0.0
    lo: float = 0.0
    hi: float = 0.0
    why: str = ""

    def figure(self) -> bool:
        return self.state in (COUNT, RATIO)

    def doc(self) -> dict:
        return {"state": self.state, "point": self.point, "lo": self.lo, "hi": self.hi, "why": self.why}


def row_of(doc: dict) -> Row:
    return Row(doc["state"], float(doc["point"]), float(doc["lo"]), float(doc["hi"]), doc.get("why", ""))


@dataclass(frozen=True)
class Reading:
    """What one run of a board read at one commit: its rows, the instrument it read them with, and the run."""

    board: str
    commit: str
    instrument: str
    rows: dict[str, Row]
    run: str = ""

    def doc(self) -> dict:
        return {"schema": RECEIPT_SCHEMA, "board": self.board, "commit": self.commit, "instrument": self.instrument,
                "run": self.run, "rows": {k: r.doc() for k, r in sorted(self.rows.items())}}


def reading_of(doc: dict) -> Reading:
    if doc.get("schema") != RECEIPT_SCHEMA:
        raise Unread(f"a kept reading is not of schema {RECEIPT_SCHEMA}")
    return Reading(doc["board"], doc["commit"], doc["instrument"],
                   {k: row_of(v) for k, v in doc["rows"].items()}, doc.get("run", ""))


#: Reads a board's run: (its log, the directory its files were brought back to, the commit) to a reading's
#: instrument and rows.
Reader = Callable[[str, Path, str], "tuple[str, dict[str, Row]]"]


@dataclass(frozen=True)
class Pair:
    """What one run of a paired board read of a commit (`end`) beside one before it (`start`): the rows of each over
    the reference of the same run (`before`, `after`), the commit's over the one before's (`step`), and the
    instrument both were measured with."""

    board: str
    start: str
    end: str
    instrument: str
    before: dict[str, Row]
    after: dict[str, Row]
    step: dict[str, Row]
    run: str = ""

    def doc(self) -> dict:
        def rows(got: dict[str, Row]) -> dict:
            return {k: r.doc() for k, r in sorted(got.items())}

        return {"schema": PAIR_SCHEMA, "board": self.board, "start": self.start, "end": self.end,
                "instrument": self.instrument, "run": self.run, "before": rows(self.before),
                "after": rows(self.after), "step": rows(self.step)}


def pair_of(doc: dict) -> Pair:
    if doc.get("schema") != PAIR_SCHEMA:
        raise Unread(f"a kept pair is not of schema {PAIR_SCHEMA}")

    def rows(name: str) -> dict[str, Row]:
        return {k: row_of(v) for k, v in doc[name].items()}

    return Pair(doc["board"], doc["start"], doc["end"], doc["instrument"], rows("before"), rows("after"),
                rows("step"), doc.get("run", ""))


#: Reads a paired board's run: (its log, the directory its files were brought back to, the commit before, the
#: commit) to the instrument and the rows `before`, `after` and `step` of a Pair.
PairReader = Callable[[str, Path, str, str], "tuple[str, dict[str, Row], dict[str, Row], dict[str, Row]]"]


@dataclass(frozen=True)
class Board:
    """One measurement of the tree: `command` of bx.toml makes it, `read` reads what its run leaves,
    `instrument` are the files whose change begins the board anew, `sampled` whether its run takes the
    measurement machine, `artifacts` what its run leaves that bx brings back (bx RFC 0008 4.7), and `gap`, when
    set, what bx cannot yet do that the run needs. `platform` is the bx platform its command runs on, and
    `built_from` the files beyond BUILT_FROM the measured build is made from. `goals` is the committed file that holds each row's baseline
    and target (deploy/perf_goals.json, or the table a board's own gate judges by). A paired board reads its runs with `pair` and has no `read`:
    `first` is the command of bx.toml whose products `command`'s run is sent, made of the same tree before it, in a
    tree that declares it. `command` is then the check set whose one unit measures a commit beside the one before it (module doc, The
    paired boards), and that unit's plan line says what comes back. A board `judged_after` is its check set's, which bx
    runs after each landing, and is not read here (module doc, The counts)."""

    name: str
    kind: str
    command: str
    read: Reader | None
    instrument: tuple[str, ...]
    sampled: bool
    artifacts: tuple[str, ...] = ()
    timeout: str = "4h"
    gap: str = ""
    pair: PairReader | None = None
    goals: str = GOALS
    platform: str = "linux"
    built_from: tuple[str, ...] = ()
    judged_after: bool = False
    first: str = ""


def digest(fields: dict[str, object]) -> str:
    return hashlib.sha256(json.dumps(fields, sort_keys=True).encode()).hexdigest()[:16]


# -- the readers ---------------------------------------------------------------------------------------------


#: The figures of a fan-in round the stock board reads, by whether each is better lower or higher (fanin.py
#: FIGURES): the subscriber's latency, the publishers' put, the peak memory of each side, and what arrived.
FANIN_STOCK = {"lat_us_p50": "lower", "lat_us_p99": "lower", "put_us_p99": "lower", "rss_kib_sub": "lower",
               "rss_kib_pub_max": "lower", "delivered": "higher"}
#: Where a fan-in run leaves its files (pico-compare.sh fanin, `bench_keep_last`).
FANIN_LAST = "target/pico-compare/last/fanin"


def read_fanin_stock(log: str, files: Path, commit: str) -> tuple[str, dict[str, Row]]:
    """rust-stock: the fan-in run of `commit` (record.txt's tree) whose pairs hold upstream's zenoh on both sides
    (PP) and the family on both sides (WW), among the runs bx brought back under FANIN_LAST. A row is a figure of
    FANIN_STOCK, the cost ratio of the median of WW's rounds to PP's with its 95% bootstrap interval (a figure
    better higher turned over, so below 1 is wz ahead); a defect of a WW round is a repetition wz lost, and a
    figure either pair has fewer than three clean rounds of, or a reference median that is not positive, has no
    ratio. The instrument is the run's shape and its reference: the rounds, publishers, size, rate, seconds and
    congestion control, and the upstream version."""
    found = []
    for rounds in sorted(files.rglob("rounds.jsonl")):
        if f"/{FANIN_LAST}/" not in rounds.as_posix() or not (rounds.parent / "record.txt").is_file():
            continue
        said = dict(line.split("=", 1) for line in (rounds.parent / "record.txt").read_text(
            encoding="utf-8", errors="replace").splitlines() if "=" in line)
        if said.get("tree") == commit and re.search(r"\bpairs=(?:\S*,)?PP(?:,|\s)", said.get("rounds", "")) \
                and re.search(r"\bpairs=(?:\S*,)?WW(?:,|\s)", said.get("rounds", "")):
            found.append((rounds, said))
    if len(found) != 1:
        raise Unread(f"{len(found)} fan-in run(s) of {commit[:12]} with pairs PP and WW under {FANIN_LAST}")
    rounds, said = found[0]
    try:
        ran = [json.loads(line) for line in rounds.read_text(encoding="utf-8").splitlines() if line.strip()]
    except ValueError as why:
        raise Unread(f"{rounds} does not read: {why}") from None
    lost = [f"round {r.get('round')}: {r['defects'][0]}" for r in ran
            if r.get("pair") == "WW" and r.get("ran") and r.get("defects")]
    rows: dict[str, Row] = {}
    for figure, better in FANIN_STOCK.items():
        if lost:
            rows[figure] = Row(LOST, why=f"wz lost {len(lost)} round(s) ({lost[0]})")
            continue
        wz, ref = ([float(r[figure]) for r in ran if r.get("pair") == pair and r.get("ran") and not r.get("defects")
                    and isinstance(r.get(figure), (int, float))] for pair in ("WW", "PP"))
        if min(len(wz), len(ref)) < pm.MIN_REPS or min(statistics.median(wz), statistics.median(ref)) <= 0:
            rows[figure] = Row("too-few", why=f"{len(wz)} clean round(s) of WW and {len(ref)} of PP gave {figure}")
            continue
        point, lo, hi = (kit_compare.bootstrap_ratio(wz, ref) if better == "lower"
                         else kit_compare.bootstrap_ratio(ref, wz))
        rows[figure] = Row(RATIO, point, lo, hi)
    shape = re.sub(r"\bpairs=\S*\s*", "", said.get("rounds", ""))
    return digest({"shape": shape, "reference": said.get("reference", "")}), rows


#: The name of the pair of W over arm X, which starts each of its rows (`external_rows`).
EXTERNAL_ROW = pm.PAIR_NAMES["X"]


def run_instrument(platform: str, record: dict) -> str:
    """The instrument of a run of the pico ABI performance matrix: the build arm W was measured as, the platform, the
    engine, the standard library and the preset."""
    return digest({"platform": platform, **{k: record.get(k) for k in ("engine", "stdlib", "preset")}})


def run_result(files: Path, last: str, platform: str) -> tuple[Path, dict, list[dict]]:
    """The one result (perf.json) a run of the pico ABI performance matrix left under `last` among the files bx
    brought back, of `platform`, its probes untraced, a measured lane's: its path, its record and the cells a verdict
    stands on, so a cell its sequential test left undecided has no row (perf_matrix.py measured_lane_cells)."""
    found = sorted(p for p in files.rglob("perf.json") if f"/{last}/" in p.as_posix())
    if len(found) != 1:
        raise Unread(f"the run left {len(found)} result(s) under {last}, and a reading is one run's")
    try:
        doc = json.loads(found[0].read_text(encoding="utf-8"))
    except (OSError, ValueError) as why:
        raise Unread(f"{found[0]} does not read: {why}") from None
    record = doc.get("record") if isinstance(doc, dict) else None
    if not isinstance(record, dict) or doc.get("schema") != pm.SCHEMA or not isinstance(doc.get("cells"), list):
        raise Unread(f"{found[0]} is not a result of schema {pm.SCHEMA}")
    if pm.traced_record(record):
        raise Unread("the run's probes ran under a tracer, so its figures are the tracer's")
    if record.get("platform", pm.DEFAULT_PLATFORM) != platform:
        raise Unread(f"the run is of the platform {record.get('platform')}, and the board's is {platform}")
    try:
        cells, _ = pm.measured_lane_cells(record, doc["cells"], platform, str(found[0]))
    except (pm.Refused, KeyError, TypeError, ValueError) as why:
        raise Unread(f"the run is no measured lane's: {why}") from None
    return found[0], record, cells


def external_rows(record: dict, cells: list[dict]) -> dict[str, Row]:
    """The rows of W over arm X of a run whose record says arm X was built (perf_matrix.py external_record), each
    `W/X:<the first 12 of its library's digest>:<row>`, so a row is read against a reading of the same library alone
    and names none; none where the run measured no arm X. A run that says it built arm X and names no digest of its
    library is unread: its rows could not be told from another library's."""
    external = record.get("external")
    if not isinstance(external, dict) or external.get("status") != "built":
        return {}
    library = external.get("library_sha256")
    if not isinstance(library, str) or not re.fullmatch(r"[0-9a-f]{64}", library):
        raise Unread("the run says it built arm X and names no digest of its library")
    return {f"{EXTERNAL_ROW}:{library[:12]}:{key}": row
            for key, row in ratio_rows(pm.readings(cells, "X", "arm X")).items()}


def read_perf_run(platform: str, last: str) -> Reader:
    """A board of the pico ABI performance matrix of one commit: the one result its run left under `last`
    (`run_result`), of `platform`, of the commit, of a tree without changes. Each row is the matrix's row, its cost
    ratio of W over P with its interval, or the state it was read in, and W over X where the run measured arm X
    (`external_rows`). The instrument is the build arm W was measured as (`run_instrument`)."""

    def read(log: str, files: Path, commit: str) -> tuple[str, dict[str, Row]]:
        path, record, cells = run_result(files, last, platform)
        if record.get("tree") != commit or record.get("tree_dirty") is not False:
            raise Unread(f"the run is of the tree {record.get('tree')} (changes: {record.get('tree_dirty')}), "
                         f"not of {commit}")
        try:
            rows = {**ratio_rows(pm.readings(cells, "P")), **external_rows(record, cells)}
        except (KeyError, TypeError, ValueError) as why:
            raise Unread(f"{path} holds a cell that does not read: {why!r}") from None
        return run_instrument(platform, record), rows

    return read


#: Where a run of a pair leaves its matrix (pico-compare.sh perf-pair, `bench_keep_last`), which its unit brings back.
PERF_PAIR_LAST = "target/pico-compare/last/perf-pair"
#: The run of the router's engine pair (PAIR_UNITS router-engines) and the cells of the AP matrix it reads: the
#: cells the router's swap in deploy/engine_swap_perf.json is read on (ap_matrix.py ENGINE_SWAP_CELLS).
ROUTER_ENGINES_RUN = "target/ap-matrix/router-engines/run"
ROUTER_ENGINES_CELLS = ("router/fanout/r1/1,router/fanout/r1/16,router/thr/r1/8,router/multihop/r2/8,"
                        "router/scaling/r1/*,router/heap/r1/1024")


def read_perf_pair(platform: str) -> PairReader:
    """A paired board of the pico ABI performance matrix: the one result a run left under PERF_PAIR_LAST
    (`run_result`), of `platform`, whose arm W was built from the commit and arm B from the one before (the records
    of the two builds name them) on one engine and standard library (perf_matrix.py base_refusal). `after` is W over
    P and `before` B over P, each the matrix's row with its interval, and `step` W over B, read by the rule the gate
    reports it by (perf_matrix.py base_report). The instrument is the build arm W was measured as, as a run of the
    commit alone names it (`run_instrument`)."""

    def read(log: str, files: Path, start: str, end: str) -> tuple[str, dict[str, Row], dict[str, Row],
                                                                  dict[str, Row]]:
        path, record, cells = run_result(files, PERF_PAIR_LAST, platform)
        builds, before = record.get("builds"), record.get("base_package")
        head = builds.get("commit") if isinstance(builds, dict) else None
        base = before.get("commit") if isinstance(before, dict) else None
        if head != end or base != start:
            raise Unread(f"the run is of arm W {head} beside arm B {base}, not of {end} beside {start}")
        refusal = pm.base_refusal(before, record)
        if refusal:
            raise Unread(f"the build before {refusal}")
        # B over P is read as W over P is, B standing in W's place.
        as_w = [dict(c, arm="W") if c.get("arm") == pm.BASE_ARM else c for c in cells if c.get("arm") != "W"]
        try:
            rows = (ratio_rows(pm.readings(as_w, "P")), ratio_rows(pm.readings(cells, "P")),
                    ratio_rows(pm.readings(cells, pm.BASE_ARM, "the commit before")))
        except (KeyError, TypeError, ValueError) as why:
            raise Unread(f"{path} holds a cell that does not read: {why!r}") from None
        return (run_instrument(platform, record), *rows)

    return read


def json_in_log(log: str, wanted: Callable[[dict], bool]) -> dict:
    """The last JSON object a run printed whole into its log (a command that ends by printing its reading) that
    `wanted` takes."""
    found = None
    decoder = json.JSONDecoder()
    at = 0
    for line in log.splitlines(keepends=True):
        if line.startswith("{"):
            try:
                doc, _ = decoder.raw_decode(log, at)
            except ValueError:
                doc = None
            if isinstance(doc, dict) and wanted(doc):
                found = doc
        at += len(line)
    if found is None:
        raise Unread("the log holds no reading its board reads")
    return found


def ratio_rows(found: dict[str, pm.Reading]) -> dict[str, Row]:
    """Readings of D10's shape (perf_matrix.Reading) as rows: a cost ratio with its interval, or its state."""
    return {key: (Row(RATIO, r.point, r.lo, r.hi) if r.state == "ratio" else Row(r.state, why=r.why))
            for key, r in found.items()}


def read_mcu(log: str, files: Path, commit: str) -> tuple[str, dict[str, Row]]:
    """mcu-speed: the run's mcu-speed.json among the runs bx brought back (`target/mcu-speed/runs`, the one
    `last-run` names), of the commit, read by the MCU gate's own readings (instructions of the emulated core,
    times, RAM) with its image RAM where the run recorded it. The instrument is the board, the QEMU machine, the
    -icount shift and the Zephyr tree and modules the images were built from."""
    import mcu_speed

    named = files / "target/mcu-speed/last-run"
    runs = sorted(files.glob("target/mcu-speed/runs/*/mcu-speed.json"))
    if named.is_file():
        runs = [p for p in runs if p.parent.name == Path(named.read_text(encoding="utf-8").strip()).name]
    docs = [doc for doc in (json.loads(p.read_text(encoding="utf-8")) for p in runs)
            if doc.get("record", {}).get("tree") == commit]
    if len(docs) != 1:
        raise Unread(f"{len(docs)} MCU run(s) of {commit[:12]} among what bx brought back")
    doc = docs[0]
    record = doc["record"]
    if record.get("trace"):
        raise Unread("the run was traced, and a traced run's cells are not timed")
    try:
        cells = mcu_speed.with_ram(doc["cells"], mcu_speed.run_statics(doc, None))
    except (pm.Refused, KeyError, ValueError):
        cells = doc["cells"]
    rows = ratio_rows(mcu_speed.readings(cells, record["platform"]["qemu_machine"]))
    return digest({k: record.get(k) for k in ("platform", "zephyr", "zephyr_modules")}), rows


def read_ap(log: str, files: Path, commit: str) -> tuple[str, dict[str, Row]]:
    """An AP matrix run (ap_matrix.py run), whose command prints its reading.json into its log: each row W over
    upstream as the matrix's gate reads it. The instrument is the AP matrix's version of the reading."""
    import ap_matrix

    doc = json_in_log(log, lambda d: d.get("schema") == ap_matrix.READING_SCHEMA)
    try:
        ap_matrix.check_reading(doc, "the reading in the log")
    except pm.Refused as why:
        raise Unread(str(why)) from None
    tree = doc.get("record", {}).get("tree")
    if tree is not None and tree != commit:
        raise Unread(f"the reading is of the tree {tree}, not of {commit}")
    return digest({"schema": doc["schema"]}), ratio_rows(ap_matrix.readings(doc["cells"]))


#: Where a parity run of the zenoh-c family leaves its files (pico-compare.sh parity, `bench_keep_last`).
PARITY_C_LAST = "target/pico-compare/last/parity-c"
#: The cells of a parity run that are one figure of a build and not of its boots: sizes, which the size gate
#: judges (capability_cost_gate.py) and this board does not read.
PARITY_SIZE_METRICS = ("text", "file_bytes")


def read_parity(log: str, files: Path, commit: str) -> tuple[str, dict[str, Row]]:
    """c: the parity run of the zenoh-c family of `commit` (record.txt's tree, family c) among the runs bx brought
    back under PARITY_C_LAST, read by its rows (kit_compare.py --format rows): a row `<image>/<metric>` for each build of
    the run against upstream zenoh-c, the cost ratio of the median of its boots over the reference's with its 95%
    bootstrap interval, a figure better higher turned over, so below 1 is wz ahead. A cell with no interval has its
    reason. The instrument is the run's shape: its steps and fan-ins, its boots and sizes, and the reference."""
    found = []
    for record in sorted(files.rglob("record.txt")):
        if f"/{PARITY_C_LAST}/" not in record.as_posix() or not (record.parent / "rows.json").is_file():
            continue
        said = dict(line.split("=", 1) for line in record.read_text(encoding="utf-8", errors="replace").splitlines()
                    if "=" in line)
        if said.get("tree") == commit and said.get("family") == "c":
            found.append((record.parent, said))
    if len(found) != 1:
        raise Unread(f"{len(found)} parity run(s) of the zenoh-c family of {commit[:12]} under {PARITY_C_LAST}")
    run, said = found[0]
    try:
        cells = json.loads((run / "rows.json").read_text(encoding="utf-8"))
    except (OSError, ValueError) as why:
        raise Unread(f"{run / 'rows.json'} does not read: {why}") from None
    if not isinstance(cells, list) or not all(isinstance(c, dict) for c in cells):
        raise Unread(f"{run / 'rows.json'} is not a list of rows")
    rows: dict[str, Row] = {}
    for cell in cells:
        if cell.get("metric") in PARITY_SIZE_METRICS:
            continue
        key = f"{cell.get('image')}/{cell.get('metric')}"
        interval = cell.get("interval")
        if cell.get("ratio") is None or not interval:
            rows[key] = Row("too-few", why=f"boots {cell.get('boots')} gave no interval")
            continue
        point, lo, hi = float(cell["ratio"]), float(interval[0]), float(interval[1])
        if min(point, lo, hi) <= 0:
            rows[key] = Row("too-few", why=f"the ratio {point} [{lo}, {hi}] is not positive")
            continue
        if cell.get("better") == "higher":
            lo, hi, point = 1 / hi, 1 / lo, 1 / point
        rows[key] = Row(RATIO, point, lo, hi)
    return digest({k: said.get(k, "") for k in ("steps", "boots", "reference")}), rows


#: The files of the pico ABI performance matrix's instrument: the program, its runners and the gate.
PERF_MATRIX_INSTRUMENT = (
    "scripts/host-bench/perf_probe.c", "scripts/host-bench/perf_matrix.py", "scripts/host-bench/cpu_layout.py",
    "scripts/host-bench/windows/", "scripts/pico-compare.sh", "scripts/lib/kit_compare.py",
    "scripts/lib/sequential_rates.py",
)
#: The files of the AP matrix's instrument: its runner and gate, and the rule of the CPUs it runs on.
AP_INSTRUMENT = ("scripts/host-bench/ap_matrix.py", "scripts/host-bench/cpu_layout.py", "scripts/lib/kit_compare.py")
#: Where a run of the matrix on Windows leaves its runs (pico_upstream_windows_run.py --run-perf), which its command
#: brings back, by the width.
WINDOWS_RUNS = "build/pico-perf-windows-{arch}/work/runs"
#: The instrument of a run of the matrix on Windows: the matrix's, and the run that builds, plans and measures it there.
WINDOWS_PERF_INSTRUMENT = (*PERF_MATRIX_INSTRUMENT, "scripts/lib/pico_upstream_windows_run.py")
#: What the package a run on Windows measures is made by, beyond what every measured build is made from.
WINDOWS_BUILT_FROM = ("scripts/lib/pico_windows_package.py",)
#: The command that makes the plans the two packages of such a run are laid out by, on a Linux machine.
WINDOWS_PLANS = "pico-windows-plans"

#: The tables of held rows no board reads whose short rows name owners all the same: the engine swaps', whose
#: gate (scripts/lib/engine_swap_perf_gate.py) judges what is left of them.
OWNED_TABLES = ("deploy/engine_swap_perf.json",)
BOARDS: dict[str, Board] = {board.name: board for board in (
    Board("pico-ir", COUNT, COUNTS_SET, None, opcount_ratchet.FILES, sampled=False, judged_after=True),
    Board("pico-linux", RATIO, "perf-pair", None, PERF_MATRIX_INSTRUMENT, sampled=True, timeout="8h",
          pair=read_perf_pair("linux"), goals="deploy/pico_perf_ceiling.json"),
    Board("pico-windows-x64", RATIO, "pico-perf-windows-x64",
          read_perf_run("windows-x64", WINDOWS_RUNS.format(arch="x64")), WINDOWS_PERF_INSTRUMENT, sampled=True, artifacts=(WINDOWS_RUNS.format(arch="x64"),), timeout="8h",
          goals="deploy/pico_perf_ceiling_windows.json", platform="windows", built_from=WINDOWS_BUILT_FROM,
          first=WINDOWS_PLANS),
    Board("pico-windows-x86", RATIO, "pico-perf-windows-x86",
          read_perf_run("windows-x86", WINDOWS_RUNS.format(arch="x86")), WINDOWS_PERF_INSTRUMENT, sampled=True, artifacts=(WINDOWS_RUNS.format(arch="x86"),), timeout="8h",
          goals="deploy/pico_perf_ceiling_windows_x86.json", platform="windows", built_from=WINDOWS_BUILT_FROM,
          first=WINDOWS_PLANS),
    Board("mcu", RATIO, "mcu-speed", read_mcu,
          ("scripts/mcu-speed.sh", "scripts/host-bench/mcu_speed.py", "scripts/host-bench/perf_probe.c",
           "deploy/zephyr-mcu-speed/", "deploy/zephyr-patches/", "scripts/lib/kit_compare.py"),
          sampled=False, artifacts=("target/mcu-speed/runs", "target/mcu-speed/last-run"),
          goals="deploy/pico_perf_ceiling_mcu.json"),
    Board("ap", RATIO, "ap-matrix", read_ap, AP_INSTRUMENT, sampled=True, goals="deploy/ap_superiority.json"),
    Board("c", RATIO, "pico-parity-c", read_parity,
          ("scripts/pico-compare.sh", "scripts/host-bench/parity.py", "scripts/host-bench/rtt_clock.c",
           "scripts/lib/kit_compare.py"), sampled=True, timeout="12h", artifacts=(PARITY_C_LAST,)),
    Board("rust-stock", RATIO, "fanin-stock", read_fanin_stock,
          ("scripts/pico-compare.sh", "scripts/host-bench/fanin.py", "scripts/lib/kit_compare.py",
           "scripts/lib/upstream_feature_census.py"), sampled=True, artifacts=(FANIN_LAST,)),
)}

#: The units of each paired check set, by the set, which prints them as its plan (`--pair-units SET`, one line each)
#: since the floor's reader of bx.toml (scripts/lib/wz_config.py) reads no array of unit tables. A unit reads the
#: products of the set's two actions, runs on a measurement machine alone as a measured lane, and brings back its
#: run. perf-pair is a board's (its host read quiet first, each cell to where its sequential test stops it:
#: perf_matrix.py run --sequential). router-engines is no board's and runs only when a call asks for it: the cells of
#: the router's engine swap (deploy/engine_swap_perf.json), the tokio arm built from the last tree that has that
#: engine and the cooperative arm from the commit judged (deploy/router-engines.json), read in one run by the
#: engine form of the AP matrix, whose engine_swap.json engine_swap_perf_gate.py --fill puts in the table.
PAIR_UNITS: dict[str, tuple[dict, ...]] = {
    "perf-pair": ({"name": "pico-linux",
                   "argv": ["bash", "scripts/pico-compare.sh", "perf-pair", "products/perf-base", "products/perf-head",
                            "sequential", "8,64,1024"],
                   "only_on": ["measure"], "cache": False, "artifacts": [PERF_PAIR_LAST]},),
    "router-engines": ({"name": "router-engines",
                        "argv": ["python3", "-I", "scripts/host-bench/ap_matrix.py", "run", "--router-engines",
                                 "--engine-arms", "U=products/router-tokio,W=products/router-coop",
                                 "--cells", ROUTER_ENGINES_CELLS, "--run", ROUTER_ENGINES_RUN],
                        "only_on": ["measure"], "capabilities": ["quiet-measurement"], "cache": False,
                        "artifacts": [ROUTER_ENGINES_RUN]},),
}


# -- comparing -----------------------------------------------------------------------------------------------


def moved(before: Row, after: Row) -> str:
    """Whether a row is worse, better or the same from one reading to the next, or cannot be said (UNKNOWN).
    Counts by the tolerance of opcount_agree.py, ratios by intervals that do not meet, and a repetition wz
    lost is worse than any figure."""
    if before.figure() and after.state == LOST:
        return WORSE
    if before.state == LOST and after.figure():
        return BETTER
    if before.state != after.state or not before.figure():
        return UNKNOWN
    if before.state == COUNT:
        if opcount_agree.within(before.point, after.point, opcount_agree.REL, opcount_agree.ABS):
            return SAME
        return WORSE if after.point > before.point else BETTER
    if after.lo > before.hi:
        return WORSE
    if after.hi < before.lo:
        return BETTER
    return SAME


class Step(NamedTuple):
    """A stretch of the landings, from one commit to another, with the row read at both, and for a paired board
    the row of the one over the other read in the same run (`step`)."""

    start: str
    end: str
    before: Row
    after: Row
    whole: bool
    worse: bool
    step: Row | None = None


def stretches(points: list[str], before: Row, after: Row, read: Callable[[str], Row]) -> Iterator[Step]:
    """The stretches of `points` (a commit and the landings after it, oldest first) that make up the way from
    `before`, read at the first, to `after`, read at the last, in order. A stretch that is worse is halved
    until it is one landing's; one whose halves are each no worse, or with a landing inside that could not
    be read, is worse as a whole and not one landing's (`whole` false)."""
    worse = moved(before, after) == WORSE
    if len(points) == 2 or not worse:
        yield Step(points[0], points[-1], before, after, True, worse)
        return
    mid = len(points) // 2
    try:
        between = read(points[mid])
    except Unread as why:
        print(f"perf-landings: {points[mid][:12]} could not be read: {why}")
        yield Step(points[0], points[-1], before, after, False, True)
        return
    halves = [*stretches(points[:mid + 1], before, between, read), *stretches(points[mid:], between, after, read)]
    if not any(step.worse for step in halves):
        yield Step(points[0], points[-1], before, after, False, True)
        return
    yield from halves


def pair_moved(before: Row, after: Row, step: Row) -> str:
    """`moved` for a row of a pair: by the interval of the commit's figure over the one before's, read in one run,
    which the two rows over the reference only bound. A repetition wz lost is worse than any figure, and a figure
    the step has no interval for, or either end none, cannot be said."""
    if before.figure() and after.state == LOST:
        return WORSE
    if before.state == LOST and after.figure():
        return BETTER
    if step.state != RATIO or not before.figure() or not after.figure():
        return UNKNOWN
    if step.lo > 1.0:
        return WORSE
    if step.hi < 1.0:
        return BETTER
    return SAME


#: A row of a pair of two commits: (its row before, its row after, the step between), or Unread.
PairRow = Callable[[str, str], "tuple[Row, Row, Row]"]


def pair_stretches(points: list[str], first: tuple[Row, Row, Row], read: PairRow) -> Iterator[Step]:
    """`stretches` for a paired board, whose stretches are each read as a pair of its own ends: `first` is the
    pair of the ends of `points`, and a worse stretch is halved by reading each half as a pair."""
    before, after, step = first
    worse = pair_moved(before, after, step) == WORSE
    if len(points) == 2 or not worse:
        yield Step(points[0], points[-1], before, after, True, worse, step)
        return
    mid = len(points) // 2
    try:
        left, right = read(points[0], points[mid]), read(points[mid], points[-1])
    except Unread as why:
        print(f"perf-landings: the halves at {points[mid][:12]} could not be read: {why}")
        yield Step(points[0], points[-1], before, after, False, True, step)
        return
    halves = [*pair_stretches(points[:mid + 1], left, read), *pair_stretches(points[mid:], right, read)]
    if not any(half.worse for half in halves):
        yield Step(points[0], points[-1], before, after, False, True, step)
        return
    yield from halves


# -- what is owed --------------------------------------------------------------------------------------------


def level_of(row: Row) -> float:
    """What a reading proves a figure is at most: a count itself, a ratio the upper end of its interval."""
    return row.hi


def settled(owed: list[dict], board: str, key: str, row: Row, instrument: str) -> list[dict]:
    """The rows once a figure is read as `row`: the part above what it proves is gone, and a lost repetition is
    gone once the cell is measured. Rows of another instrument are not touched."""
    out = []
    for got in owed:
        if got["board"] == board and got["row"] == key and got.get("instrument") == instrument:
            if "lost" in got:
                if row.figure():
                    continue
            elif row.figure() and got["after"] > level_of(row):
                if got["before"] >= level_of(row):
                    continue
                got = {**got, "after": level_of(row)}
        out.append(got)
    return out


def owed_after(owed: list[dict], board: str, key: str, instrument: str, steps: list[Step],
               row_for: Callable[[Step], dict]) -> list[dict]:
    """The rows after the stretches of one figure's way, first to last. A row made anew for a landing that had
    one keeps what a person wrote in it."""
    said = {got["landing"]: {k: got[k] for k in ("owner", "accepted") if k in got}
            for got in owed if got["board"] == board and got["row"] == key}
    out = settled(owed, board, key, steps[0].before, instrument)
    for step in steps:
        out = settled(out, board, key, step.after, instrument)
        if step.worse:
            made = row_for(step)
            out.append({**made, **said.get(made["landing"], {})})
    return sorted(out, key=owed_order)


def owed_order(got: dict) -> tuple:
    """A figure's rows from the bottom of its stack up; a lost repetition, which has no figure, below them."""
    return (got["board"], got["row"], got.get("before", -math.inf), got["landing"])


def made_row(board: str, key: str, instrument: str, step: Step, subject: str, today: dt.date) -> dict:
    got = {"board": board, "row": key, "landing": step.end, "subject": subject, "date": today.isoformat(),
           "instrument": instrument}
    if step.after.state == LOST:
        got["lost"] = step.after.why
    elif step.before.state == COUNT:
        got.update(before=step.before.point, after=step.after.point)
    elif step.step is not None:
        # One run read both ends: the figure before as it read it, and that times the least the step proves.
        got.update(before=step.before.point, after=step.before.point * step.step.lo)
    else:
        got.update(before=step.before.hi, after=step.after.lo)
    if not step.whole:
        got["since"] = step.start
    return got


ABOUT = ("What main's landings owe in performance, written by scripts/lib/perf_landings.py after each landing and "
         "never by hand but for `accepted` and `owner`: each row a figure of one board (a count of instructions, "
         "or a cost ratio of a time, a rate, CPU or memory against the reference of the same run) that the landing "
         "named made worse, from `before` to `after`, the part the two readings prove; `since` when the worsening "
         "could not be given to one landing, `lost` when wz lost a repetition of the cell. A later reading proven "
         "better takes the part off the top. docs/pico-perf-matrix.md section 7.")


def render(owed: list[dict]) -> str:
    return json.dumps({"about": ABOUT, "schema": SCHEMA, "owed": sorted(owed, key=owed_order)},
                      indent=2, ensure_ascii=False) + "\n"


def parse_register(text: str, table: dict[str, Board] | None = None) -> tuple[list[dict] | None, list[str]]:
    """The owed rows of the register, and what is wrong with it."""
    try:
        doc = json.loads(text)
    except ValueError as why:
        return None, [f"not JSON: {why}"]
    if not isinstance(doc, dict) or doc.get("schema") != SCHEMA or not isinstance(doc.get("owed"), list):
        return None, [f"not a register of schema {SCHEMA} with a list of owed rows"]
    found: list[str] = []
    seen: set[tuple[str, str, str]] = set()
    for at, got in enumerate(doc["owed"]):
        where = f"owed[{at}]"
        if not isinstance(got, dict):
            found.append(f"{where}: not an object")
            continue
        for name, kind in OWED_KEYS.items():
            if not isinstance(got.get(name), kind) or not got.get(name):
                found.append(f"{where}: no {name}")
        for name in got:
            if name not in OWED_KEYS and name not in OWED_OPTIONAL:
                found.append(f"{where}: {name} is no field of a row")
            elif name in OWED_OPTIONAL and (not isinstance(got[name], OWED_OPTIONAL[name])
                                           or isinstance(got[name], bool)):
                found.append(f"{where}: {name} is not of its type")
        if found and found[-1].startswith(where):
            continue
        if got["board"] not in (BOARDS if table is None else table):
            found.append(f"{where}: no board {got['board']}")
        if ("lost" in got) == ("before" in got or "after" in got) or ("before" in got) != ("after" in got):
            found.append(f"{where}: a row holds either a figure from before to after or a lost repetition")
        elif "before" in got and not got["after"] > got["before"]:
            found.append(f"{where}: after ({got['after']}) is not above before ({got['before']})")
        if "accepted" in got and not got["accepted"].strip():
            found.append(f"{where}: accepted gives no reason")
        mark = (got["board"], got["row"], got["landing"])
        if mark in seen:
            found.append(f"{where}: {'/'.join(mark)} twice")
        seen.add(mark)
    if not found and render(doc["owed"]) != text:
        found.append("not written as perf_landings.py writes it (sorted rows, the about, indent 2)")
    return (doc["owed"] if not found else None), found


GOALS_ABOUT = ("Each figure a measurement read, on the board that reads it (scripts/lib/perf_landings.py, BOARDS), with "
               "its baseline (wz's figure and the reference's of the same run, where and when it was read), its target "
               "(`at_most`, of the board's figure: a count for a count, the cost ratio wz over the reference for a "
               "ratio) and, while the baseline falls short of the target, the owner: the id of the recorded item that "
               "pays the gap, an open debt of the store's inventory or a step of deploy/size-steps/register. "
               "docs/pico-perf-matrix.md section 7.")
GOAL_FIELDS = {"board": str, "row": str, "unit": str, "baseline": dict, "target": dict}
BASELINE_NUMBERS = ("wz", "reference")
BASELINE_TEXT = {"commit": str, "host": str, "date": str, "run": str}


def render_goals(goals: list[dict]) -> str:
    return json.dumps({"about": GOALS_ABOUT, "schema": GOALS_SCHEMA,
                       "goals": sorted(goals, key=lambda goal: (goal["board"], goal["row"]))},
                      indent=2, ensure_ascii=False) + "\n"


def goal_figure(board: Board, goal: dict) -> float:
    """What a goal's baseline puts on its board: a count wz's own, a ratio wz's cost over the reference's (turned
    over for a figure better higher)."""
    wz, reference = goal["baseline"]["wz"], goal["baseline"]["reference"]
    if board.kind == COUNT:
        return float(wz)
    return reference / wz if goal.get("better") == "higher" else wz / reference


def step_ids(text: str) -> set[str]:
    """The ids of the [[step]] tables of the size register that are not withdrawn: a step given up pays nothing."""
    steps: list[dict[str, str]] = []
    table = ""
    for line in text.splitlines():
        if line.startswith("["):
            table = line.strip()
            if table == "[[step]]":
                steps.append({})
        elif table == "[[step]]":
            got = re.match(r'^(id|status) = "([^"]+)"', line)
            if got:
                steps[-1].setdefault(got.group(1), got.group(2))
    return {step["id"] for step in steps if "id" in step and step.get("status") != "withdrawn"}


def open_debts(text: str) -> set[str]:
    """The ids of the store's open debts: each entry of its inventory the open-debt register filed that is active."""
    doc = json.loads(text)
    entries = doc.get("inventory_entries") if isinstance(doc, dict) else None
    if not isinstance(entries, dict):
        raise ValueError("the store has no inventory")
    return {key for key, entry in entries.items()
            if isinstance(entry, dict) and entry.get("status") == "active"
            and str(entry.get("source", "")).startswith(OPEN_DEBT_SOURCE)}


def register_steps(root: Path) -> str:
    """The size register's steps as the [[step]] tables of one text: a step is a file of SIZE_REGISTER,
    its id the file's name (scripts/lib/size_register_gate.py, "What is where")."""
    place = root / SIZE_REGISTER
    if not place.is_dir():
        raise OSError(f"{SIZE_REGISTER} is no directory")
    return "".join(f'[[step]]\nid = "{path.stem}"\n{path.read_text(encoding="utf-8")}\n'
                   for path in sorted(place.glob("*.toml")))


def owners_of(root: Path) -> set[str]:
    """Every id an owner may name: the size register's steps and the store's open debts."""
    return step_ids(register_steps(root)) | open_debts((root / STORE).read_text(encoding="utf-8"))


def short_rows(text: str) -> list[tuple[str, str | None]]:
    """The rows of a board's own table that fall short of a WIN, each with the owner it names (None for none). A
    held row (`HELD_TABLES`) is short when a run filled it and it is no lock, a cell the reference lost every
    repetition of and a shortfall of 0 aside, and is owned by its debt (`debt-TBD` is none yet). A measured cell
    of an engine swap is short when the whole interval of the cooperative engine's cost is not below 1 (a tie is
    no win), and is owned by the debt its `loses` mark is filed under. A table of another schema is refused."""
    doc = json.loads(text)
    schema = doc.get("schema") if isinstance(doc, dict) else None
    out: list[tuple[str, str | None]] = []
    if schema in HELD_TABLES:
        for key, row in doc["rows"].items():
            held = row.get("held") if isinstance(row, dict) else None
            if (not isinstance(held, dict) or held.get("locked") is True or "reference_lost" in held
                    or held.get("shortfall_at_most") == 0):
                continue
            debt = row.get("debt")
            out.append((key, debt if isinstance(debt, str) and debt != UNFILED_DEBT else None))
    elif schema == SWAP_TABLE:
        for swap, spec in doc["swaps"].items():
            for cell, row in spec["cells"].items():
                interval = row.get("interval")
                if not interval:
                    continue
                lo, hi = float(interval[0]), float(interval[1])
                if row.get("better") == "higher":
                    lo, hi = 1 / hi, 1 / lo
                if hi < 1:
                    continue
                mark = row.get("loses")
                out.append((f"{swap}/{cell}", mark.get("paid_by") if isinstance(mark, dict) else None))
    else:
        raise ValueError(f"schema {schema} is no table of held rows and no engine swaps' table")
    return out


def owner_findings(name: str, text: str, owners: set[str]) -> list[str]:
    """What is wrong with the owners of the short rows of the table `name`: a row that names none, and an owner
    that is no open debt of the store and no step of the size register, one line an owner with its rows counted."""
    try:
        short = short_rows(text)
    except (ValueError, KeyError, TypeError, AttributeError) as why:
        return [f"{name}: its short rows cannot be read: {why}"]
    found = [f"{name}: {key} falls short of a WIN and names no owner" for key, owner in short if owner is None]
    stray: dict[str, list[str]] = {}
    for key, owner in short:
        if owner is not None and owner not in owners:
            stray.setdefault(owner, []).append(key)
    found += [f"{name}: {len(keys)} short row(s) ({keys[0]}{', ...' if len(keys) > 1 else ''}) name {owner}, which "
              f"is no open debt of {STORE} and no step of {SIZE_REGISTER}" for owner, keys in sorted(stray.items())]
    return found


def parse_goals(text: str, owners: set[str], table: dict[str, Board] | None = None) -> tuple[list[dict] | None,
                                                                                                 list[str]]:
    """The goals of the goals file, and what is wrong with it: a goal of a board whose goals are elsewhere, a
    baseline without its two figures or a target without its bound, one figure twice, and a goal whose baseline
    falls short of its target that names no owner, or one that is no id of `owners` (`owners_of`)."""
    boards = BOARDS if table is None else table
    try:
        doc = json.loads(text)
    except ValueError as why:
        return None, [f"not JSON: {why}"]
    if not isinstance(doc, dict) or doc.get("schema") != GOALS_SCHEMA or not isinstance(doc.get("goals"), list) \
            or set(doc) != {"about", "schema", "goals"}:
        return None, [f"not goals of schema {GOALS_SCHEMA}: an about, the schema and a list of goals"]
    found: list[str] = []
    seen: set[tuple[str, str]] = set()
    for at, goal in enumerate(doc["goals"]):
        where = f"goals[{at}]"
        if not isinstance(goal, dict) or not all(isinstance(goal.get(k), t) and goal.get(k)
                                                 for k, t in GOAL_FIELDS.items()):
            found.append(f"{where}: a goal has a board, a row, a unit, a baseline and a target")
            continue
        extra = set(goal) - set(GOAL_FIELDS) - {"owner", "better"}
        if extra:
            found.append(f"{where}: {', '.join(sorted(extra))} is no field of a goal")
        board = boards.get(goal["board"])
        if board is None:
            found.append(f"{where}: no board {goal['board']}")
            continue
        if board.goals != GOALS:
            found.append(f"{where}: the goals of board {board.name} are {board.goals}'s")
        baseline, target = goal["baseline"], goal["target"]
        numbers = [baseline.get(k) for k in BASELINE_NUMBERS]
        if not all(isinstance(v, (int, float)) and not isinstance(v, bool) and v > 0 for v in numbers) \
                or any(k not in (*BASELINE_NUMBERS, *BASELINE_TEXT) for k in baseline) \
                or not all(isinstance(baseline[k], str) and baseline[k] for k in BASELINE_TEXT if k in baseline) \
                or not re.fullmatch(r"\d{4}-\d{2}-\d{2}", str(baseline.get("date", ""))):
            found.append(f"{where}: a baseline has wz's and the reference's figures, above 0, and its date, and "
                         f"its commit, host and run at most besides")
            continue
        bound = target.get("at_most")
        if set(target) != {"at_most"} or not isinstance(bound, (int, float)) or isinstance(bound, bool) \
                or bound <= 0:
            found.append(f"{where}: a target is one bound, at_most, above 0")
            continue
        if goal.get("better", "lower") not in ("lower", "higher") or (board.kind == COUNT and "better" in goal):
            found.append(f"{where}: better is lower or higher, and a count is better lower")
        owner = goal.get("owner")
        short = goal_figure(board, goal) > bound
        if owner is not None and (not isinstance(owner, str) or owner not in owners):
            found.append(f"{where}: its owner {owner} is no open debt of {STORE} and no step of {SIZE_REGISTER}")
        elif short and owner is None:
            found.append(f"{where}: {goal['board']} {goal['row']} is {goal_figure(board, goal):g} against a target "
                         f"of {bound:g} and names no owner")
        mark = (goal["board"], goal["row"])
        if mark in seen:
            found.append(f"{where}: {'/'.join(mark)} twice")
        seen.add(mark)
    if not found and render_goals(doc["goals"]) != text:
        found.append("not written as perf_landings.py writes it (sorted goals, the about, indent 2)")
    return (doc["goals"] if not found else None), found


def owed_line(got: dict) -> str:
    what = (f"lost a repetition ({got['lost']})" if "lost" in got
            else f"{got['before']:g} -> {got['after']:g}")
    span = f" since {got['since'][:12]}" if "since" in got else ""
    return f"{got['board']} {got['row']}: {what} at {got['landing'][:12]}{span} ({got['subject']})"


# -- the landings --------------------------------------------------------------------------------------------


def touches(path: str, prefixes: tuple[str, ...]) -> bool:
    return any(path.startswith(p) if p.endswith("/") else path == p for p in prefixes)


def changed(root: Path, commit: str) -> list[str]:
    return git(root, "diff", "--name-only", f"{commit}^1", commit).splitlines()


def landing_of(root: Path, chain: list[str], commit: str) -> str:
    """The landing of `chain` (newest first) that brought `commit`; ValueError when none did."""
    sha = git(root, "rev-parse", "--verify", f"{commit}^{{commit}}").strip()
    brought = None
    for landing in chain:
        if subprocess.run(["git", "-C", str(root), "merge-base", "--is-ancestor", sha, landing],
                          check=False).returncode != 0:
            break
        brought = landing
    if brought is None:
        raise ValueError(f"main holds no {commit}")
    return brought


def subject_of(root: Path, landing: str, paths: tuple[str, ...]) -> str:
    """What a landing says it did: the newest of its commits that changed what the board reads."""
    said = git(root, "log", "--no-merges", "-1", "--format=%s", f"{landing}^1..{landing}", "--", *paths).strip()
    return said or git(root, "log", "-1", "--format=%s", landing).strip()


# -- the reading ---------------------------------------------------------------------------------------------


def receipts() -> Path:
    return Path(os.environ.get("WZ_PERF_RECEIPTS") or Path.home() / ".cache/watching-zenoh/perf-receipts")


def base_worktree(root: Path) -> Path:
    if os.environ.get("WZ_PERF_BASE_WT"):
        return Path(os.environ["WZ_PERF_BASE_WT"])
    common = Path(git(root, "rev-parse", "--path-format=absolute", "--git-common-dir").strip())
    return common.parent / ".claude/worktrees/perf-base"


#: The variable that names the measurement machine a sampled board's run goes to, by the platform of its command: a
#: machine of one platform is none of the other's.
HOST_VARIABLES = {"linux": "WZ_PERF_HOST", "windows": "WZ_PERF_WINDOWS_HOST"}


def bx_argv(board: Board) -> list[str]:
    host = os.environ.get(HOST_VARIABLES[board.platform], "") if board.sampled else ""
    brought = [word for path in board.artifacts for word in ("--artifact", path)]
    return ["bx", "--timeout", board.timeout, *(["--host", host] if host else []), *brought, "--command", board.command]


#: Measures a board at a commit.
Measure = Callable[[Board, str], Reading]


def log_of_run(said: str) -> Path | None:
    """The full log a bx run names (`full log: <path>`), the last it names."""
    found = re.findall(r"full log: (\S+)", said)
    return Path(found[-1]) if found else None


def kept_files(at: Path, board: Board, log: Path, what: str) -> Path:
    """The log of a run of `board` (`what` names it) and the files bx brought back for it (`<log>.artifacts`, bx RFC
    0008 4.7), copied to `<at>/<board>.files`, so what the run left is read on this machine after its run directory
    on the machine that ran it is gone."""
    if not log.is_file():
        raise Unread(f"{what}: the run's log {log} is not on this machine")
    files = at / f"{board.name}.files"
    if files.exists():
        shutil.rmtree(files)
    files.mkdir(parents=True)
    shutil.copy2(log, files / "run.log")
    brought = Path(f"{log}.artifacts")
    if brought.is_dir():
        shutil.copytree(brought, files, dirs_exist_ok=True)
    return files


def kept_run(store: Path, board: Board, commit: str, tree: str, log: Path) -> Reading:
    """A board's run of `commit` (tree `tree`), whose bx log is `log`, kept under the store: its log and files
    under `<tree>/<board>.files` (`kept_files`), and its reading."""
    if board.read is None:
        raise Unread(f"{board.name} reads no run of one commit")
    files = kept_files(store / tree, board, log, f"{board.name} at {commit[:12]}")
    instrument, rows = board.read(log.read_text(encoding="utf-8", errors="replace"), files, commit)
    if not rows:
        raise Unread(f"{board.name} at {commit[:12]} read no row from {log}")
    got = Reading(board.name, commit, instrument, rows, str(log))
    (store / tree / f"{board.name}.json").write_text(json.dumps(got.doc(), indent=1) + "\n", encoding="utf-8")
    return got


def measure(root: Path, store: Path) -> Measure:
    """A board's reading of a commit: the one kept for the commit's tree, or the run of its command in the base
    worktree moved to the commit, under that worktree's lock, kept by tree (`kept_run`)."""

    def read(board: Board, commit: str) -> Reading:
        if board.gap:
            raise Unread(f"{board.name} is not read: {board.gap}")
        tree = git(root, "rev-parse", f"{commit}^{{tree}}").strip()
        kept = store / tree / f"{board.name}.json"
        if kept.is_file():
            return reading_of(json.loads(kept.read_text(encoding="utf-8")))
        log = run_in_base(root, store, commit, bx_argv(board), f"{board.name} at {commit[:12]}",
                          stated=board.platform != "linux", first=board.first)
        return kept_run(store, board, commit, tree, log)

    return read


def stated_source(wt: Path) -> str:
    """What the packager says the tree at `wt` is (`pico_windows_package.py --source --clean`), which a machine sent
    the files and no .git is told by `WZ_BUILD_SOURCE`; a tree with changes is refused, since a reading is a
    commit's."""
    done = subprocess.run([sys.executable, "-I", "scripts/lib/pico_windows_package.py", "--source", "--clean"],
                          cwd=wt, check=False, capture_output=True, text=True)
    if done.returncode != 0:
        raise Unread(f"the packager states no source of {wt}: {(done.stdout + done.stderr).strip()[-300:]!r}")
    return done.stdout.strip()


def made_first(wt: Path, first: str, env: dict[str, str], what: str) -> None:
    """The command `first` run in the worktree `wt`, whose products the run after it is sent; nothing where the tree
    does not declare it, as one from before the command. A run of it that fails leaves nothing to measure by."""
    if not first or f"[commands.{first}]\n" not in (wt / "bx.toml").read_text(encoding="utf-8"):
        return
    done = subprocess.run(["bx", "--command", first], cwd=wt, check=False, capture_output=True, text=True, env=env)
    if done.returncode != 0:
        raise Unread(f"{what}: bx --command {first}, which the run needs first, exited {done.returncode}: "
                     f"{(done.stdout + done.stderr).strip()[-300:]!r}")


def run_in_base(root: Path, store: Path, commit: str, argv: list[str], what: str, stated: bool = False,
                first: str = "") -> Path:
    """The bx log of `argv` run in the base worktree moved to `commit`, under that worktree's lock; where `stated`, a
    run on a machine that gets no .git, told the tree (`stated_source`), and after `first` (`made_first`)."""
    wt = base_worktree(root)
    if not wt.is_dir():
        raise Unread(f"no base worktree at {wt} (make it once: bx-wt new perf-base)")
    store.mkdir(parents=True, exist_ok=True)
    with (store / f"base.{wt.name}.lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        git(wt, "checkout", "-q", "--detach", commit)
        subprocess.run(["bx-wt", "submodules", str(wt)], cwd=root, check=True, capture_output=True)
        told = {"WZ_BUILD_SOURCE": stated_source(wt)} if stated else {}
        env = {**os.environ, "BX_CLASS": "background", **told}
        made_first(wt, first, env, what)
        done = subprocess.run(argv, cwd=wt, check=False, capture_output=True, text=True, env=env)
    log = log_of_run(done.stdout + done.stderr)
    if log is None:
        raise Unread(f"{what}: bx named no log (exit {done.returncode}): "
                     f"{(done.stdout + done.stderr).strip()[-300:]!r}")
    return log


#: Measures a paired board at a commit beside one before it.
MeasurePair = Callable[[Board, str, str], Pair]


def bx_pair_argv(board: Board, start: str, end: str) -> list[str]:
    """A paired board's run: its check set over the commit (source `head`) and the one before (source `base`), each
    built by a product action of the set (bx RFC 0107, 4.5.4). Its one unit goes to a measurement machine by its
    plan line's `only_on` and brings back what the line names, so no machine and no artifact is asked for here."""
    return ["bx", "--timeout", board.timeout, "--checks", board.command, "--source", f"head={end}",
            "--source", f"base={start}"]


def pair_key(root: Path, board: Board, start: str, end: str, driver: str) -> str:
    """What a pair's reading is kept by: the trees of its two commits, and the board's instrument in the commit
    whose checkout measures them (`driver`), whose probe and build rules both arms are made with."""
    trees = [git(root, "rev-parse", f"{commit}^{{tree}}").strip() for commit in (start, end)]
    tools = git(root, "ls-tree", "-r", driver, "--", *board.instrument)
    return digest({"trees": trees, "instrument": tools})


def kept_pair(at: Path, board: Board, start: str, end: str, log: Path) -> Pair:
    """A paired board's run of `end` beside `start`, whose bx log is `log`, kept under `at` as `kept_run` keeps one."""
    if board.pair is None:
        raise Unread(f"{board.name} is no paired board")
    what = f"{board.name} at {end[:12]} beside {start[:12]}"
    files = kept_files(at, board, log, what)
    instrument, before, after, step = board.pair(log.read_text(encoding="utf-8", errors="replace"), files, start,
                                                 end)
    if not step:
        raise Unread(f"{what} read no row of the step from {log}")
    got = Pair(board.name, start, end, instrument, before, after, step, str(log))
    (at / f"{board.name}.json").write_text(json.dumps(got.doc(), indent=1) + "\n", encoding="utf-8")
    return got


def measure_pair(root: Path, store: Path, driver: str) -> MeasurePair:
    """A paired board's reading of a commit beside one before it: the one kept under `pairs/<pair_key>`, or the run
    of its check set in the base worktree moved to `driver` (the commit main is read at, so every pair of one
    pair of a run is measured with one instrument), kept (`kept_pair`)."""

    def read(board: Board, start: str, end: str) -> Pair:
        if board.gap:
            raise Unread(f"{board.name} is not read: {board.gap}")
        at = store / "pairs" / pair_key(root, board, start, end, driver)
        kept = at / f"{board.name}.json"
        if kept.is_file():
            return pair_of(json.loads(kept.read_text(encoding="utf-8")))
        log = run_in_base(root, store, driver, bx_pair_argv(board, start, end),
                          f"{board.name} at {end[:12]} beside {start[:12]}")
        return kept_pair(at, board, start, end, log)

    return read


# -- the counts, judged after each landing (module doc, The counts) --------------------------------------------


def library_reads(tree: GitTree) -> dict[str, str]:
    """What the counted library is made from at `tree`: each tracked file its packages compile in the package's default
    form, without a dependency's tests, what those files name outside their packages, the submodules they lie in and
    the build's recipe (COUNTS_RECIPE), each with what it holds."""
    spaces = lane_graph.workspaces(tree)
    space = spaces.get("")
    found = space.find(COUNTS_LIBRARY) if space is not None else []
    if len(found) != 1:
        raise ValueError(f"the workspace of {tree.commit[:12]} holds {len(found)} package(s) {COUNTS_LIBRARY}")
    key = found[0]
    asks = {key: lane_graph.Ask(frozenset(), True, frozenset({"lib"}), False)}
    paths, links, _ = lane_graph.inputs(tree, space, {key}, asks)
    # A manifest names its dependencies' directories and its own test targets, so one read here would keep their tests.
    sources = {path for path in paths if Path(path).name != "Cargo.toml"}
    dropped, views = lane_graph.test_free(tree, spaces, {"": {key}}, sources, {"": asks})
    kept = paths - dropped
    # Nor is what one names read: it lies in the package it is of, but for a target's own path, a test's too.
    named, named_links = lane_graph.named_reach(tree, spaces, {path for path in kept if Path(path).name != "Cargo.toml"}, views)
    kept |= named | {path for path in tree.entries if touches(path, COUNTS_RECIPE)}
    return {**{path: views.get(path) or tree.entries[path].oid for path in kept}, **links, **named_links}


def code_lines(tree: GitTree, reads: dict[str, str], known: dict[str, int]) -> tuple[int, int]:
    """The lines of Rust the library of `tree` is written in, and those generated: neither tests nor comments nor
    blank lines. `known` holds the lines of a source by what it holds, for the next tree."""
    written = generated = 0
    # A test's own file is read where a kept source names the directory it lies in, and no build of the library compiles it.
    tests = {place for path in reads if path.endswith(".rs") for name, at in lane_graph._scan_of(tree, path).test_mods
             for place in lane_graph._mod_places(path, name, at)}
    for path, held in reads.items():
        if not path.endswith(".rs") or lane_graph._held(path, tests):
            continue
        if held not in known:
            text = tree.text(path) or ""
            text = rust_comments.strip_comments(lane_graph.without_test_items(text) or text)
            known[held] = sum(1 for line in text.splitlines() if line.strip())
        if path.startswith("out/") or path.endswith("_generated.rs"):
            generated += known[held]
        else:
            written += known[held]
    return written, generated


def count_plan(root: Path, tip: str, landed: str, known: dict[str, turns.Last],
               reads: Callable[[GitTree], dict[str, str]] = library_reads, sought: str = "") -> list[dict]:
    """The units of a turn at the landing `tip`, as the lines of a bx plan. A unit's pair begins at the last commit it
    passed at; one that never passed, at the commit its last question began at (its stamp), or at `landed`, up to which
    the turns before read. A unit whose turn runs still is left to the next landing, whose pair begins where this one's
    would, and one that would read what its last verdict read is not asked again. The unit `sought`, which bx asks for by
    name at a landing it looks for a red's beginning at, is planned whatever that landing changed: a plan without it
    ends the search with no answer."""
    now = reads(GitTree(root, tip))
    table = git(root, "rev-parse", f"{tip}:{opcount_ratchet.TABLE}").strip()
    held = digest({"reads": now, "table": table})
    out = []
    for unit in [sought] if sought in COUNT_UNITS else COUNT_UNITS:
        was = known.get(unit)
        if was is not None and was.asked == "running" and unit != sought:
            continue
        base = landed
        if was is not None:
            begun = next((stamp.partition("/")[0] for stamp in (was.stamp, was.asked_stamp) if stamp), "")
            base = was.green or begun or landed
        stamp = f"{base}/{held}"
        red = was is not None and was.red
        if not base:
            continue
        if unit != sought and (was.stamp == stamp if red else reads(GitTree(root, base)) == now):
            continue
        out.append({"name": unit, "stamp": stamp, "commit": True, "cache": False, "needs": list(COUNTS_NEEDS),
                    "argv": ["python3", "scripts/lib/perf_landings.py", "--count-unit", unit, "--since", base],
                    "artifacts": [RISEN.format(unit)], "parallelism": 8, "mem_gb": 8, "secs": 900, "unmeasured_status": [EXIT_USAGE, EXIT_UNREAD],
                    "broke": "an operation of the pico C library executes more instructions, and no row says why"})
    return out


def print_count_plan(root: Path, env: dict[str, str], reads: Callable[[GitTree], dict[str, str]] = library_reads) -> int:
    """The plan as bx reads it: no line and exit 0 is the answer that nothing is to be judged."""
    def every(tip: str) -> list[dict]:
        """Each unit, beside the landing before, whatever this one changed: a question by hand is asked for its answer."""
        before = git(root, "rev-parse", f"{tip}^1").strip()
        return [line for unit in COUNT_UNITS for line in count_plan(root, tip, before, {}, reads, unit)]

    return turns.print_units(COUNTS_SET, env,
                             lambda tip, known, _: count_plan(root, tip, env.get(turns.BASE_ENV, ""), known, reads,
                                                          env.get(turns.UNIT_ENV, "")),
                             lambda _names: COUNT_UNITS, hand=lambda: turns.by_hand(root, (), lambda _tip, _unit: [], every))


class PairRead(NamedTuple):
    """What the run of a pair left: the cells, and by cell the instructions of an operation in each function, the
    commit's and the tip's."""

    cells: dict[str, opcount_ratchet.Cell]
    functions: dict[str, dict[str, tuple[float, float]]] = {}


#: Reads the counts of a commit beside the tip's, of the operations named (all when none is).
CountPair = Callable[[str, "tuple[str, ...]"], PairRead]


def count_pair(root: Path, tip: str) -> CountPair:
    """The pair of a commit and the checkout at `root`, which is `tip`: the run's own output is the unit's log."""
    def read(commit: str, ops: tuple[str, ...]) -> PairRead:
        shutil.rmtree(root / COUNTS_LAST, ignore_errors=True)
        cores = os.environ.get("BX_GRANT_CORES", "")
        trials = str(2 * int(cores)) if cores.isdigit() and int(cores) > 0 else "8"
        began = time.monotonic()
        done = subprocess.run(["bash", "scripts/pico-compare.sh", "opcount-pair", commit, *([",".join(ops)] if ops else [])],
                              cwd=root, check=False, env={**os.environ, "PICO_CMP_OPPROF_TRIALS": trials})
        print(f"perf-landings: the pair of {commit[:12]} and {tip[:12]} took {time.monotonic() - began:.0f} s, up to "
              f"{trials} trial(s) at once, and ended {done.returncode}", flush=True)
        return count_cells(root, commit, tip)

    return read


def read_functions(text: str) -> dict[str, dict[str, tuple[float, float]]]:
    """The functions.tsv of a pair (opcount_waits.py) by cell; a function of one arm alone took none in the other."""
    out: dict[str, dict[str, tuple[float, float]]] = {}
    for line in text.splitlines():
        op, arm, role, ir, name = line.split("\t", 4)
        was, now = out.setdefault(f"{op}/{role}", {}).get(name, (0.0, 0.0))
        out[f"{op}/{role}"][name] = (float(ir), now) if arm == "B" else (was, float(ir))
    return out


def count_cells(root: Path, commit: str, tip: str) -> PairRead:
    """What the one run of the pair `commit` and `tip` left under COUNTS_LAST."""
    found = sorted((root / COUNTS_LAST).glob("*/record.txt"))
    if len(found) != 1:
        raise Unread(f"the pair of {commit[:12]} and {tip[:12]} left {len(found)} run(s)")
    try:
        run = opcount_agree.read_run(found[0].parent)
        if (run.record.get("base"), run.record.get("tree")) != (commit, tip):
            raise Unread(f"the run is of {run.record.get('base')} and {run.record.get('tree')}, not of {commit} and {tip}")
        # The programs of a run are the ones of its own tree, which both libraries are read by.
        cells = opcount_ratchet.cells_of(run, opcount_ratchet.instrument_of(run, dict.fromkeys(opcount_ratchet.FILES, "")))
        by_function = found[0].parent / "functions.tsv"
        return PairRead(cells, read_functions(by_function.read_text(encoding="utf-8")) if by_function.is_file() else {})
    except opcount_agree.Refused as why:
        raise Unread(str(why)) from None


def holds(root: Path, commit: str, ancestor: str) -> bool:
    return subprocess.run(["git", "-C", str(root), "merge-base", "--is-ancestor", ancestor, commit],
                          check=False, capture_output=True).returncode == 0


def explained_from(root: Path, row: dict, base: str, tip: str) -> str:
    """The commit a cell's rise is explained up to: its row's, where it says why it is `raised` and is of a commit
    after `base`; none else."""
    at = str(row.get("commit", ""))
    return at if "raised" in row and holds(root, tip, at) and not holds(root, base, at) else ""


def by_function(key: str, moves: dict[str, tuple[float, float]]) -> list[str]:
    """What the functions of a cell moved by, the largest first, and the rest of them in one line."""
    if not moves:
        return [f"{key}: the run left no count by function"]
    order = sorted(moves, key=lambda name: (-abs(moves[name][1] - moves[name][0]), name))
    order = [name for name in order if abs(moves[name][1] - moves[name][0]) >= opcount_waits.LEAST_OWN]
    out = [f"{key} by function, instructions an operation, the largest moves of {len(order)}:"]
    out += [f"{key} {moves[name][1] - moves[name][0]:+10.1f}  {moves[name][0]:.1f} -> {moves[name][1]:.1f}  {name}"
            for name in order[:FUNCTIONS_NAMED]]
    rest = sum(moves[name][1] - moves[name][0] for name in order[FUNCTIONS_NAMED:])
    return out + ([f"{key} {rest:+10.1f}  in the {len(order) - FUNCTIONS_NAMED} others"] if len(order) > FUNCTIONS_NAMED else [])


def own_path(name: str) -> tuple[str, ...]:
    """The path of a demangled function with no type argument in it: `a::B::f` of `<a::B<c::D<e::F>> as g::H>::f`. What is
    made of one function by its type arguments has one path, however deep they go."""
    # The arrow of a function's type closes no argument list.
    bare = name.replace("->", "")
    # The front of a method's name says the type it is of, which is a part of the path and no argument.
    if bare.startswith("<"):
        depth = itertools.accumulate({"<": 1, ">": -1}.get(char, 0) for char in bare)
        end = next((at for at, open_lists in enumerate(depth) if open_lists == 0), None)
        if end is not None:
            bare = f"{own_type(bare[1:end])}{bare[end + 1:]}"
    parts = tuple(part for part in without_arguments(bare).split("::") if _OWN_NAME.fullmatch(part))
    return parts or (name,)


def without_arguments(name: str) -> str:
    """`name` with its argument lists gone, from the innermost out."""
    while (less := _GENERICS.sub("", name)) != name:
        name = less
    return name


def own_type(said: str) -> str:
    """The type of `<said>::method`, without the trait it is seen as."""
    return without_arguments(said).partition(" as ")[0]


def moved_most(moves: dict[str, tuple[float, float]], most: int = MOST_SAID) -> str:
    """The `most` functions a cell moved most by, for its one sentence: each by its own name, with as much of its path before
    it as tells it from another of that name, and the others' sum. A cell's rise is no landing's where the functions that
    wait are all that rose, and the queue keeps of a red unit its last line alone."""
    sums: dict[tuple[str, ...], float] = {}
    for name, (was, now) in moves.items():
        path = own_path(name)
        sums[path] = sums.get(path, 0.0) + now - was
    order = sorted((path for path, by in sums.items() if abs(by) >= opcount_waits.LEAST_OWN), key=lambda path: (-abs(sums[path]), path[::-1]))
    if not order:
        return " (no count by function)"
    shared = collections.Counter(path[at:] for path in order for at in range(len(path)))

    def told(path: tuple[str, ...]) -> str:
        return "::".join(next((path[at:] for at in range(len(path) - 1, -1, -1) if shared[path[at:]] == 1), path))

    named = [f"{told(path)} {sums[path]:+.1f}" for path in order[:most]]
    rest = order[most:]
    return f" ({', '.join(named + ([f'{len(rest)} others {sum(sums[path] for path in rest):+.1f}'] if rest else []))})"


def landing_said(root: Path, landing: str, paths: tuple[str, ...]) -> str:
    """A landing as whoever owes for it knows it: the commit submitted, and the first sentence of the round it carried;
    of one that carried none, what its own commits say. Its branch is no name of main's history."""
    parents = git(root, "rev-list", "--parents", "-1", landing).split()[1:]
    item = f" (item {parents[1][:12]})" if len(parents) > 1 else ""
    for path in git(root, "diff", "--name-only", "--diff-filter=A", parents[0], landing, "--",
                    turns.preflight.ROUNDS_PENDING).splitlines():
        try:
            said = read_decl_toml(GitTree(root, landing).text(path) or "").get("decision")
        except ValueError:
            continue
        if isinstance(said, str) and said.strip():
            first = re.split(r"[.:](?:\s|$)", said.strip(), maxsplit=1)[0]
            return f'{landing[:12]}{item} "{first}"'
    return f'{landing[:12]}{item} "{subject_of(root, landing, paths)}"'


class Rise(NamedTuple):
    """A cell that rose: by how much, what its functions took before and after, and the landings it came in by, as whoever
    owes for one knows it and by their commits alone."""

    cell: str
    by: float
    moves: dict[str, tuple[float, float]]
    landings: str
    commits: str


def sentence(head: str, rises: list[Rise], most: int | None = None) -> str:
    """`head` and the cells that rose, in `most` characters. What has no room is left out whole and never cut: the words of
    the landings, then their commits, then functions, which the others' sum takes in, and cells last, which are counted."""
    def of(cells: list[Rise], functions: int, landings: Callable[[Rise], str]) -> str:
        said = "; ".join(f"{rise.cell} {rise.by:+.1f}{moved_most(rise.moves, functions) if functions else ''}" for rise in cells)
        # Every cell with its functions before any landing.
        by = [(rise.cell, landings(rise)) for rise in cells if landings(rise)]
        said += "".join(f"; {cell} by {words}" for cell, words in by) if len(cells) > 1 else "".join(f" by {words}" for _, words in by)
        return "; ".join(part for part in (said, f"+{len(rises) - len(cells)} more cell(s)" if len(cells) < len(rises) else "") if part)

    ways = itertools.chain(((rises, MOST_SAID, lambda rise: rise.landings), (rises, MOST_SAID, lambda rise: rise.commits)),
                           ((rises, functions, lambda _: "") for functions in range(MOST_SAID, -1, -1)),
                           ((rises[:cells], 0, lambda _: "") for cells in range(len(rises) - 1, -1, -1)))
    line = head
    for cells, functions, landings in ways if rises else ():
        line = f"{head}: {of(cells, functions, landings)}"
        if most is None or len(line) <= most:
            break
    return line


def risen(rises: list[Rise]) -> str:
    """Every function of the cells that rose, the largest move first, as the file `RISEN` holds them."""
    out = ["cell\tbefore\tafter\tmove\tfunction\n"]
    for rise in rises:
        out.append(f"# {rise.cell} {rise.by:+.1f} by {rise.landings}\n")
        for name, (was, now) in sorted(rise.moves.items(), key=lambda one: (-abs(one[1][1] - one[1][0]), one[0])):
            if abs(now - was) >= opcount_waits.LEAST_OWN:
                out.append(f"{rise.cell}\t{was:.1f}\t{now:.1f}\t{now - was:+.1f}\t{name}\n")
    return "".join(out)


class Counted(NamedTuple):
    """What a pair said: the unit's exit status, a line for each cell that moved or was not read, the counts of the cells, what the
    functions of the worse ones moved by, and those cells."""

    rc: int
    lines: list[str]
    head: str
    functions: list[str] = []
    rises: list[Rise] = []

    @property
    def said(self) -> str:
        """The sentence of the cells, whole."""
        return sentence(self.head, self.rises)


def judge_counts(root: Path, base: str, tip: str, read: CountPair, rows: dict[str, dict], paths: set[str]) -> Counted:
    """The cells of `tip` beside `base` (module doc, The counts): `rows` are the ratchet's, by cell, and `paths` what
    the library is made from at either end."""
    def row(figure: float) -> Row:
        return Row(COUNT, figure, figure, figure)

    cells, moves = read(base, ())
    lines = [f"{key}: not measured: {cell.why}" for key, cell in cells.items() if cell.ir is None]
    states = {key: moved(row(cell.base_ir), row(cell.ir)) for key, cell in cells.items()
              if cell.ir is not None and cell.base_ir is not None}
    better = [key for key, state in states.items() if state == BETTER]
    lines += [f"{key}: {cells[key].base_ir:g} -> {cells[key].ir:g}, less" for key in better]
    worse = [key for key, state in states.items() if state == WORSE]
    ops = tuple(dict.fromkeys(key.partition("/")[0] for key in worse))
    taken: dict[str, dict[str, opcount_ratchet.Cell] | Unread] = {}

    def figure(key: str, commit: str) -> Row:
        if commit not in taken:
            try:
                taken[commit] = read(commit, ops).cells
            except Unread as why:
                taken[commit] = why
        got = taken[commit]
        if isinstance(got, Unread):
            raise got
        if key not in got or got[key].base_ir is None:
            raise Unread(f"the pair of {commit[:12]} and {tip[:12]} did not measure {key}")
        return row(got[key].base_ir)

    unread, rises, functions = len(cells) - len(states), [], []
    for key in worse:
        start, before, after = base, row(cells[key].base_ir), row(cells[key].ir)
        at = explained_from(root, rows.get(key, {}), base, tip)
        said = f"{key} {before.point:g} -> {after.point:g}"
        if at:
            try:
                start, before = at, figure(key, at)
            except Unread as why:
                unread += 1
                lines.append(f"{said}: what it was at {at[:12]}, where its row says why, was not measured: {why}")
                continue
            if moved(before, after) != WORSE:
                lines.append(f"{said}: {rows[key]['raised']['reason']} ({rows[key]['raised']['owner']})")
                continue
        landings = [c for c in git(root, "rev-list", "--first-parent", "--reverse", f"{start}..{tip}").split()
                    if any(path in paths for path in changed(root, c))]
        steps = [step for step in stretches([start, *landings], before, after, lambda c, key=key: figure(key, c))
                 if step.worse] if landings else []
        by = [(landing_said(root, step.end, tuple(sorted(paths))) if step.whole
               else f"a landing after {step.start[:12]}, up to {step.end[:12]}") for step in steps]
        by = by or [f"no landing after {start[:12]}"]
        commits = [step.end[:12] if step.whole else f"{step.start[:12]}..{step.end[:12]}" for step in steps]
        rises.append(Rise(key, after.point - before.point, moves.get(key, {}), ", ".join(by), ", ".join(commits)))
        lines.append(f"{said}: more, by {', '.join(by)}")
        functions += by_function(key, moves.get(key, {}))
    head = f"{len(rises)} cell(s) worse, {len(better)} better, {unread} not measured"
    return Counted(EXIT_ROSE if rises else EXIT_UNREAD if unread else EXIT_OK, lines, head, functions, rises)


def cmd_count_unit(root: Path, unit: str, since: str, read_pair: Callable[[Path, str], CountPair]) -> int:
    """One unit of a turn at the checkout's commit, beside `since`."""
    base, tip = (git(root, "rev-parse", "--verify", f"{commit}^{{commit}}").strip() for commit in (since, "HEAD"))
    trees = [GitTree(root, commit) for commit in (base, tip)]
    reads = [library_reads(tree) for tree in trees]
    if reads[0] == reads[1]:
        print(f"{unit} since {base[:12]}: the library is made from the same files, so no operation executes more")
        return EXIT_OK
    known: dict[str, int] = {}
    lines = [code_lines(tree, held, known) for tree, held in zip(trees, reads)]
    try:
        got = judge_counts(root, base, tip, read_pair(root, tip), opcount_ratchet.committed()[0]["cells"],
                           set(reads[0]) | set(reads[1]))
    except (Unread, opcount_agree.Refused) as why:
        print(f"{unit}: not measured beside {base[:12]}: {why}")
        return EXIT_UNREAD
    for line in got.lines:
        print(f"{unit}: {line}")
    print(f"{unit}: code lines {lines[0][0]} -> {lines[1][0]}, generated {lines[0][1]} -> {lines[1][1]}")
    # Last but the sentence: of a red unit the queue keeps the end of what it printed.
    for line in got.functions:
        print(f"  {line}")
    head = f"{unit} since {base[:12]}: {got.head}"
    if not got.rises:
        print(head)
        return got.rc
    place = root / RISEN.format(unit)
    place.parent.mkdir(parents=True, exist_ok=True)
    place.write_text(risen(got.rises), encoding="utf-8")
    end = f"; all in {RISEN.format(unit)}"
    print(sentence(head, got.rises, SAID_MOST - len(end)) + end)
    return got.rc


# -- a reading of main ---------------------------------------------------------------------------------------------


def last_read(journal: Path, board: str, chain: list[str]) -> tuple[str | None, set[str]]:
    """The last landing of `chain` the journal read for a board, and those it could not measure after it."""
    base: str | None = None
    unread: set[str] = set()
    for line in (journal.read_text(encoding="utf-8").splitlines() if journal.is_file() else []):
        entry = json.loads(line)
        if entry.get("board") != board or entry["commit"] not in chain:
            continue
        if "unread" in entry:
            unread.add(entry["commit"])
        else:
            base, unread = entry["commit"], set()
    return base, unread


def keep(journal: Path, entry: dict) -> None:
    journal.parent.mkdir(parents=True, exist_ok=True)
    with journal.open("a", encoding="utf-8") as out:
        out.write(json.dumps(entry, sort_keys=True) + "\n")


class Read(NamedTuple):
    """What one board's reading made of the rows, and what to keep in the journal."""

    owed: list[dict]
    entry: dict | None
    rc: int


def read_board(root: Path, board: Board, chain: list[str], journal: Path, read: Measure, owed: list[dict],
               today: dt.date, since: str | None, read_pair: MeasurePair | None = None) -> Read:
    """One board over the landings since its last reading (module doc)."""
    reaches = BUILT_FROM + board.built_from + board.instrument
    base, unread = last_read(journal, board.name, chain)
    if since is not None:
        base = git(root, "rev-parse", f"{landing_of(root, chain, since)}^1").strip()
    if base is not None and base in chain:
        landings = [c for c in reversed(chain[:chain.index(base)]) if any(touches(p, reaches) for p in changed(root, c))]
    elif base is not None:
        print(f"perf-landings: {board.name}: {base[:12]} lies more than {DEPTH} landings back", file=sys.stderr)
        return Read(owed, None, EXIT_USAGE)
    else:
        newest = next((c for c in chain[:-1] if any(touches(p, reaches) for p in changed(root, c))), None)
        landings = [newest] if newest is not None else []
        base = git(root, "rev-parse", f"{newest}^1").strip() if newest is not None else None
    if not landings or base is None:
        print(f"perf-landings: {board.name}: no landing since the last reading changed what it reads")
        return Read(owed, None, EXIT_OK)
    tip = landings[-1]
    if tip in unread:
        print(f"perf-landings: {board.name}: {tip[:12]} could not be measured before, and nothing landed on it since")
        return Read(owed, None, EXIT_OK)
    if board.pair is not None:
        if read_pair is None:
            print(f"perf-landings: {board.name}: a paired board, and this run measures no pairs", file=sys.stderr)
            return Read(owed, None, EXIT_USAGE)
        return read_pair_board(root, board, base, landings, read_pair, owed, today)
    anew = [c for c in landings if any(touches(p, board.instrument) for p in changed(root, c))]
    if anew:
        # A landing that changed the instrument begins the board anew: nothing across it is compared.
        print(f"perf-landings: {board.name}: {anew[-1][:12]} changed the instrument; read from it anew")
        base, landings = anew[-1], landings[landings.index(anew[-1]) + 1:]
        if not landings:
            try:
                got = read(board, base)
            except Unread as why:
                return Read(owed, {"board": board.name, "commit": base, "unread": str(why)}, EXIT_UNREAD)
            return Read(owed, {"board": board.name, "commit": base, "instrument": got.instrument}, EXIT_OK)
        tip = landings[-1]
    try:
        after = read(board, tip)
        before = read(board, base)
    except Unread as why:
        print(f"perf-landings: {board.name}: {tip[:12]} against {base[:12]} could not be measured: {why}",
              file=sys.stderr)
        return Read(owed, {"board": board.name, "commit": tip, "unread": str(why)}, EXIT_UNREAD)
    if after.instrument != before.instrument:
        print(f"perf-landings: {board.name}: {tip[:12]} was read with another instrument than {base[:12]} "
              f"({after.instrument} against {before.instrument}); read from it anew")
        return Read(owed, {"board": board.name, "commit": tip, "instrument": after.instrument}, EXIT_OK)
    points = [base, *landings]

    def row_at(key: str) -> Callable[[str], Row]:
        def at(commit: str) -> Row:
            got = read(board, commit)
            if got.instrument != after.instrument or key not in got.rows:
                raise Unread(f"{key} is not in a reading of the same instrument")
            return got.rows[key]
        return at

    worse = 0
    for key in sorted(set(before.rows) & set(after.rows)):
        steps = list(stretches(points, before.rows[key], after.rows[key], row_at(key)))
        owed = owed_after(owed, board.name, key, after.instrument, steps,
                          lambda step: made_row(board.name, key, after.instrument, step,
                                                subject_of(root, step.end, reaches), today))
        worse += sum(step.worse for step in steps)
    print(f"perf-landings: {board.name}: {base[:12]} to {tip[:12]}, {len(landings)} landing(s), "
          f"{len(set(before.rows) & set(after.rows))} row(s) read at both, {worse} worse")
    return Read(owed, {"board": board.name, "commit": tip, "instrument": after.instrument}, EXIT_OK)


def read_pair_board(root: Path, board: Board, base: str, landings: list[str], read: MeasurePair, owed: list[dict],
                    today: dt.date) -> Read:
    """A paired board over `landings` since `base` (module doc, The paired boards). Both ends of every pair are
    measured with the instrument of the checkout that measures them, so no landing begins the board anew."""
    reaches = BUILT_FROM + board.built_from + board.instrument
    tip = landings[-1]
    try:
        whole = read(board, base, tip)
    except Unread as why:
        print(f"perf-landings: {board.name}: {tip[:12]} beside {base[:12]} could not be measured: {why}",
              file=sys.stderr)
        return Read(owed, {"board": board.name, "commit": tip, "unread": str(why)}, EXIT_UNREAD)
    points = [base, *landings]

    def row_of_pair(key: str) -> PairRow:
        def at(start: str, end: str) -> tuple[Row, Row, Row]:
            got = read(board, start, end)
            if got.instrument != whole.instrument or not all(key in rows for rows in (got.before, got.after,
                                                                                       got.step)):
                raise Unread(f"{key} is not in a pair of the same instrument")
            return got.before[key], got.after[key], got.step[key]
        return at

    keys = sorted(set(whole.before) & set(whole.after) & set(whole.step))
    worse = 0
    for key in keys:
        steps = list(pair_stretches(points, (whole.before[key], whole.after[key], whole.step[key]),
                                    row_of_pair(key)))
        owed = owed_after(owed, board.name, key, whole.instrument, steps,
                          lambda step: made_row(board.name, key, whole.instrument, step,
                                                subject_of(root, step.end, reaches), today))
        worse += sum(step.worse for step in steps)
    print(f"perf-landings: {board.name}: {base[:12]} to {tip[:12]}, {len(landings)} landing(s), "
          f"{len(keys)} row(s) read in pairs, {worse} worse")
    return Read(owed, {"board": board.name, "commit": tip, "instrument": whole.instrument}, EXIT_OK)


def read_main(root: Path, journal: Path, read: Measure, today: dt.date, boards: list[str] | None = None,
            since: str | None = None, at: str = "HEAD", write: bool = False,
            table: dict[str, Board] | None = None, read_pair: MeasurePair | None = None) -> int:
    """One run (module doc) on the checkout `root`, of main at `at`, over `boards` (all when None), the paired ones
    by `read_pair`: the rows written in the checkout (`write`), or said."""
    path = root / REGISTER
    text = path.read_text(encoding="utf-8")
    was, found = parse_register(text, BOARDS if table is None else table)
    if was is None:
        print(f"perf-landings: {REGISTER} does not read: {'; '.join(found)}", file=sys.stderr)
        return EXIT_USAGE
    chain = git(root, "rev-list", "--first-parent", f"--max-count={DEPTH}", at).split()
    owed, entries, rc = list(was), [], EXIT_OK
    table = BOARDS if table is None else table
    for name in boards or list(table):
        board = table[name]
        if board.gap or board.judged_after:
            print(f"perf-landings: {name}: not read: "
                  f"{board.gap or f'judged after each landing, by the check set {board.command}'}")
            continue
        got = read_board(root, board, chain, journal, read, owed, today, since, read_pair)
        owed = got.owed
        rc = max(rc, got.rc)
        if got.entry is not None:
            entries.append(got.entry)
    for row in owed:
        if row not in was and "accepted" not in row:
            print(f"perf-landings: OWED {owed_line(row)}")
    if not write:
        print("perf-landings: read alone (--write writes the rows)")
        return rc
    after = render(owed)
    if after != text:
        path.write_text(after, encoding="utf-8")
        print(f"perf-landings: {REGISTER} written")
    for entry in entries:
        keep(journal, entry)
    return rc


def bx_commands(text: str) -> set[str]:
    return set(re.findall(r"^\[commands\.([A-Za-z0-9_-]+)\]\s*$", text, re.M))


def bx_checks(text: str) -> set[str]:
    return set(re.findall(r"^\[checks\.([A-Za-z0-9_-]+)\]\s*$", text, re.M))


def sets_after(text: str) -> list[str]:
    """The check sets bx.toml has bx run after each landing (`[land] after`)."""
    said = re.search(r"^\[land\]\n(?:(?!\[).*\n)*?after\s*=\s*\[([^\]]*)\]", text, re.M)
    return re.findall(r'"([^"]+)"', said.group(1)) if said else []


def command_findings(board: Board, declared: set[str]) -> list[str]:
    """What is wrong with a board of one commit's run beside the commands bx.toml `declared`: it is read when its
    command is declared, and one whose command is not is a finding unless it names its gap, why bx cannot run it yet;
    one that names its gap while its command is declared is a finding too, since the gap would keep it unread."""
    if board.pair is not None or board.judged_after:
        return []
    if not board.gap and board.command not in declared:
        return [f"{board.name}: bx.toml declares no command {board.command}"]
    if board.gap and board.command in declared:
        return [f"{board.name}: bx.toml declares {board.command}, and the board still names its gap"]
    return []


def check(root: Path) -> list[str]:
    """The committed register reads, every board's command is declared in bx.toml unless the board names its
    gap (a paired board's check set, with the units `--pair-units` prints), each board reads one commit's run or
    a pair's, every instrument file of a board is in the tree, every board's goals are, the goals file reads
    (`parse_goals`), and every row of a board's own table, or of OWNED_TABLES, that falls short of a WIN names
    an owner of `owners_of` (`owner_findings`)."""
    _, found = parse_register((root / REGISTER).read_text(encoding="utf-8"))
    text = (root / "bx.toml").read_text(encoding="utf-8")
    declared, sets = bx_commands(text), bx_checks(text)
    try:
        owners = owners_of(root)
    except (OSError, ValueError) as why:
        return [*found, f"the owners cannot be read ({SIZE_REGISTER}, {STORE}): {why}"]
    _, said = parse_goals((root / GOALS).read_text(encoding="utf-8"), owners)
    found += [f"{GOALS}: {line}" for line in said]
    for name in sorted({*OWNED_TABLES, *(board.goals for board in BOARDS.values())} - {GOALS}):
        if (root / name).is_file():
            found += owner_findings(name, (root / name).read_text(encoding="utf-8"), owners)
    try:
        made = library_reads(GitTree(root, "HEAD"))
        if not any(path.startswith("crates/") and path.endswith(".rs") for path in made):
            found.append(f"the counts: {COUNTS_LIBRARY} is made from no source of crates/, so no landing would be counted")
    except (GitError, ValueError) as why:
        found.append(f"the counts: what {COUNTS_LIBRARY} is made from is not read: {why}")
    for board in BOARDS.values():
        if not (root / board.goals).is_file():
            found.append(f"{board.name}: its goals {board.goals} are not in the tree")
        if [board.read is not None, board.pair is not None, board.judged_after].count(True) != 1:
            found.append(f"{board.name}: a board reads one commit's run or a pair's, or is judged after each landing")
        if board.judged_after and (board.command not in sets or board.command not in sets_after(text)):
            found.append(f"{board.name}: bx.toml runs no check set {board.command} after each landing")
        if board.pair is not None:
            if board.command not in sets or board.command not in PAIR_UNITS:
                found.append(f"{board.name}: bx.toml declares no check set {board.command} whose units "
                             "--pair-units prints")
        found += command_findings(board, declared)
        for path in (*board.built_from, *board.instrument):
            if not (root / path).exists():
                found.append(f"{board.name}: its instrument {path} is not in the tree")
    return found


# -- selftest ------------------------------------------------------------------------------------------------


@contextlib.contextmanager
def fixture_commits() -> Iterator[None]:
    """Inside it every commit of a fixture carries FIXTURE_COMMIT_ENV's identity and date: a commit id hashes both, and the selftest prints the ids it
    reads, so they are a function of this script only where no clock or host names them."""
    kept = {key: os.environ.get(key) for key in FIXTURE_COMMIT_ENV}
    os.environ.update(FIXTURE_COMMIT_ENV)
    try:
        yield
    finally:
        for key, value in kept.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value


def counts_selftest(expect: Callable[..., None]) -> None:
    """The arms of the counts judged after each landing: a library of two packages whose source says what its operations
    cost, over a history of its own, and what a pair's run leaves."""
    def sources(put: str, idle: str = "100.0") -> dict[str, str]:
        return {"crates/lib/src/lib.rs": f"mod made_generated;\npub const PUT: f64 = {put};\npub const NONE: f64 = {idle};\n"}

    package = '[package]\nname = "{}"\nversion = "0.1.0"\n'
    dep = "//! Words.\npub fn rows() -> u32 {{\n    {} // one\n}}\n\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn {}() {{}}\n}}\n"
    with Fixture() as fx, tempfile.TemporaryDirectory() as tmp:
        root = fx.root
        first = fx.commit({
            "Cargo.toml": '[workspace]\nmembers = ["crates/lib", "crates/dep"]\n',
            "Cargo.lock": ('version = 3\n\n[[package]]\nname = "dep"\nversion = "0.1.0"\n\n[[package]]\n'
                           f'name = "{COUNTS_LIBRARY}"\nversion = "0.1.0"\ndependencies = [\n "dep",\n]\n'),
            "crates/lib/Cargo.toml": package.format(COUNTS_LIBRARY) + '\n[dependencies]\ndep = { path = "../dep" }\n',
            "crates/lib/src/made_generated.rs": "pub fn made() {}\n", **sources("1000.0"),
            "crates/dep/Cargo.toml": package.format("dep"), "crates/dep/src/lib.rs": dep.format(1, "holds"),
            "crates/dep/tests/t.rs": "#[test]\nfn t() {}\n", "rust-toolchain.toml": "one\n",
            opcount_ratchet.TABLE: "{}\n"})
        reads = library_reads(GitTree(root, first))
        named = fx.commit({"crates/dep/src/lib.rs": dep.format(1, "holds") + "\n#[cfg(test)]\nmod apart;\n", "crates/dep/src/apart.rs": "fn t() {}\n",
                           "crates/dep/tests/t.rs": "#[test]\nfn t() {}\n", "crates/dep/build.rs": 'fn main() {\n    walk("src");\n}\n'})
        whole = library_reads(GitTree(root, named))
        expect("the library is written in the lines of its packages that are neither tests nor comments, the generated apart",
               code_lines(GitTree(root, first), reads, {}) == (6, 1) and "crates/dep/src/apart.rs" in whole
               and code_lines(GitTree(root, named), whole, {}) == (9, 1), (code_lines(GitTree(root, named), whole, {}), whole))
        fx.commit({"crates/dep/src/apart.rs": None, "crates/dep/build.rs": None})
        beside = fx.commit({"crates/dep/src/lib.rs": dep.format(1, "holds_still"), "crates/dep/tests/t.rs": "#[test]\nfn u() {}\n",
                            "docs/x.md": "words\n"})
        # Red when a landing that builds the same library is counted, or one that builds another is not.
        expect("a test, a page and a comment's neighbour leave what the library is made from as it was",
               library_reads(GitTree(root, beside)) == reads)
        for files in ({"crates/dep/src/lib.rs": dep.format(2, "holds")}, {"rust-toolchain.toml": "two\n"}):
            expect(f"{next(iter(files))} is part of it", library_reads(GitTree(root, fx.commit(files))) != reads)
        began = fx.commit({"crates/dep/src/lib.rs": dep.format(1, "holds"), "rust-toolchain.toml": "one\n"})
        slow = fx.commit(sources("1100.0"))
        page = fx.commit({"docs/x.md": "more words\n"})

        def units(tip: str, landed: str = "", sought: str = "", **known: turns.Last) -> list[dict]:
            return count_plan(root, tip, landed, {name.replace("_", "-"): last for name, last in known.items()}, sought=sought)

        asked = units(slow, began)
        expect("a landing that changed the library asks for its pair with the commit up to which main was read",
               [u["argv"][-2:] for u in asked] == [["--since", began]] and asked[0]["commit"] is True, asked)
        expect("one that did not asks for nothing", units(page, slow) == [] and units(beside, first) == [])
        expect("a unit that passed is read from there, and not at all while the library is that one's",
               [u["argv"][-1] for u in units(slow, page, counts_mt=turns.Last(green=first))] == [first]
               and units(beside, page, counts_mt=turns.Last(green=first)) == [])
        expect("one that runs is left to the next landing", units(slow, began, counts_mt=turns.Last(asked="running")) == [])
        red = turns.Last(stamp=asked[0]["stamp"], red=True, green=began)
        # Red when a red is asked for again though nothing moved, or lost once a landing that changes nothing is on it.
        expect("a red one is not asked for again while neither the library nor the rows moved", units(page, slow, counts_mt=red) == [])
        # Red when a search ends with no answer at a landing that changed nothing the library is made from (2026-12-25).
        sought = units(page, slow, sought=COUNT_UNITS[0], counts_mt=turns.Last(green=slow, asked="unanswered"))
        expect("a unit a search names is asked for though the library is the one it passed with",
               [u["argv"][-1] for u in sought] == [slow] and [u["name"] for u in sought] == [COUNT_UNITS[0]], sought)
        expect("nor does its red of the same reading, or its running, leave it out",
               len(units(page, slow, sought=COUNT_UNITS[0], counts_mt=red)) == len(units(slow, began, sought=COUNT_UNITS[0], counts_mt=turns.Last(asked="running"))) == 1)
        expect("a name that is no unit is passed over", units(page, slow, sought="gone") == [] and len(units(slow, began, sought="gone")) == 1)
        ruled = fx.commit({opcount_ratchet.TABLE: "{ }\n"})
        expect("a row written since asks for it again", [u["argv"][-1] for u in units(ruled, page, counts_mt=red)] == [began])
        expect("one that never passed is read from where its last question began",
               [u["argv"][-1] for last in (turns.Last(asked="unanswered", asked_stamp=f"{first}/x"), turns.Last(stamp=f"{first}/x", red=True))
                for u in units(ruled, page, counts_mt=last)] == [first, first])
        kept = Path(tmp) / "known"
        kept.write_text(json.dumps({"unit": COUNT_UNITS[0], "last": {"commit": slow, "at": 1, "stamp": red.stamp}, "red_since": slow,
                                    "green": began}) + "\n", encoding="utf-8")
        for env, want in (({turns.TIP_ENV: ruled}, (EXIT_USAGE, 0)), ({}, (EXIT_OK, len(COUNT_UNITS))), ({turns.TIP_ENV: ruled, turns.KNOWN_ENV: str(kept)}, (EXIT_OK, 1)),
                          ({turns.TIP_ENV: page, turns.KNOWN_ENV: str(kept)}, (EXIT_OK, 0)),
                          ({turns.TIP_ENV: page, turns.KNOWN_ENV: str(kept), turns.UNIT_ENV: COUNT_UNITS[0]}, (EXIT_OK, 1)),
                          ({turns.TIP_ENV: "0" * 40, turns.KNOWN_ENV: str(kept)}, (EXIT_USAGE, 0))):
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()):
                code = print_count_plan(root, env)
            expect(f"the plan of a turn as bx takes it: {want}", (code, len(out.getvalue().splitlines())) == want, out.getvalue())

        pairs: list[tuple[str, tuple[str, ...]]] = []

        def pair_of_tip(there: Path, tip: str) -> CountPair:
            def figures(commit: str) -> dict[str, float | None]:
                said = re.findall(r"^pub const (\w+): f64 = (\S+);$", GitTree(there, commit).text("crates/lib/src/lib.rs") or "", re.M)
                return {f"{name.lower()}/op": None if value == "lost" else float(value) for name, value in said}

            def read(commit: str, ops: tuple[str, ...]) -> PairRead:
                pairs.append((commit, ops))
                was = figures(commit)
                if commit != pairs[0][0] and None in was.values():
                    raise Unread("does not build")
                cells = {key: opcount_ratchet.Cell(ir, "1 2", {}, tip, "" if ir is not None else "lost", commit, was[key])
                         for key, ir in figures(tip).items() if not ops or key.partition("/")[0] in ops}
                return PairRead(cells, {key: {"send": (cell.base_ir, cell.ir), "still": (7.0, 7.0)} for key, cell in cells.items()
                                       if cell.ir is not None and cell.base_ir is not None})
            return read

        def judged(base: str, tip: str, rows: dict[str, dict] | None = None) -> Counted:
            pairs.clear()
            return judge_counts(root, base, tip, pair_of_tip(root, tip), rows or {}, set(reads))

        got = judged(began, slow)
        expect("a cell that rose ends the unit red with the landing it came in by, read by one pair",
               got.rc == EXIT_ROSE and pairs == [(began, ())] and got.said.startswith("1 cell(s) worse, 0 better, 0 not measured: put/op +100.0 (send +100.0) by ")
               and slow[:12] in got.said, (got, pairs))
        expect("and with what the functions of that cell alone moved by, from the pair's first reading",
               got.functions == ["put/op by function, instructions an operation, the largest moves of 1:",
                                 "put/op     +100.0  1000.0 -> 1100.0  send"], got.functions)
        slower = fx.commit(sources("1200.0"))
        got = judged(began, slower)
        # Red when the landings between are not told apart, or one that changed nothing the library is made from is read.
        expect("the landings between are halved by pairs with the same tip, of the operations that rose alone",
               got.rc == EXIT_ROSE and pairs == [(began, ()), (slow, ("put",))] and slow[:12] in got.said and slower[:12] in got.said
               and page[:12] not in got.said and ruled[:12] not in got.said, (got, pairs))
        why = {"put/op": {"commit": slow, "raised": {"from": 1000.0, "reason": "the reason", "owner": "an-owner"}}}
        got = judged(began, slow, why)
        expect("a rise whose row says why at the commit that made it is none", got.rc == EXIT_OK and got.said.startswith("0 cell(s) worse")
               and any("the reason (an-owner)" in line for line in got.lines), got)
        got = judged(began, slower, why)
        expect("what rose past that commit is", got.rc == EXIT_ROSE and "put/op +100.0" in got.said and slower[:12] in got.said
               and slow[:12] not in got.said, got)
        expect("a row raised before the pair began explains nothing of it", judged(slow, slower, why).rc == EXIT_ROSE)
        got = judged(slower, slow)
        expect("a cell that fell is counted and passes", got.rc == EXIT_OK and got.said.startswith("0 cell(s) worse, 1 better"), got)
        near = fx.commit(sources("1201.0", "100.4"))
        expect("a move inside the tolerance is none", judged(slower, near) == Counted(EXIT_OK, [], "0 cell(s) worse, 0 better, 0 not measured"),
               judged(slower, near))
        gone = fx.commit(sources("lost"))
        got = judged(near, gone)
        expect("a cell with no figure is no pass", got.rc == EXIT_UNREAD and got.said.endswith("1 not measured"), got)
        after = fx.commit(sources("1300.0"))
        got = judged(near, after)
        expect("a rise over a landing that could not be read is no one landing's",
               got.rc == EXIT_ROSE and f"by a landing after {near[:12]}, up to {after[:12]}" in got.said, got)

        got = judged(after, fx.commit(sources("1400.0", "300.0")))
        expect("of two cells both are said with their functions before any landing", got.rc == EXIT_ROSE
               and got.said.partition(" by ")[0].count("(send +") == 2 and got.said.count(" by ") == 2, got)
        fx.commit(sources("1300.0"))

        def unit(read_pair: Callable[[Path, str], CountPair], since: str = first) -> tuple[int, list[str]]:
            pairs.clear()
            with contextlib.redirect_stdout(io.StringIO()) as out:
                code = cmd_count_unit(root, COUNT_UNITS[0], since, read_pair)
            return code, out.getvalue().splitlines()

        code, said = unit(pair_of_tip)
        expect("a unit ends with one line of the whole of it, that a verdict can hold", code == EXIT_ROSE and len(said) > 1
               and said[-1].startswith(f"{COUNT_UNITS[0]} since {first[:12]}: 1 cell(s) worse") and len(said[-1]) <= SAID_MOST
               and said[-1].endswith(f"; all in {RISEN.format(COUNT_UNITS[0])}")
               and f"{COUNT_UNITS[0]}: code lines 6 -> 6, generated 1 -> 1" in said and said[-2].endswith("  send"), said)
        # Red if a cell's sentence names a function by its whole path, gives what is made of one function two places, or says
        # nothing of the rest.
        few = {"a::seat_wait": (1.0, 9.0), "<a::B<c::D> as e::F>::pump::h0123456789abcdef": (2.0, 7.0),
               "<a::B<c::G<c::D>> as e::F>::pump::{closure#0}": (0.0, 1.0), "x": (9.0, 5.0), "y": (0.0, 3.0), "z": (0.0, 2.0),
               "w": (3.0, 1.0), "still": (4.0, 4.0)}
        expect("a cell's sentence names the functions that moved most, by their own names",
               (moved_most(few, 4), moved_most({}))
               == (" (seat_wait +8.0, pump +6.0, x -4.0, y +3.0, 2 others +0.0)", " (no count by function)"), moved_most(few, 4))
        # Red if a type argument's path is read as the function's: that name is one module for every function given the type.
        given = "p::Parts<q::Links<r::Socket>, q::Clock, s::callbacks::Told>"
        expect("a function is named by its own path, however deep its type arguments go",
               [own_path(name) for name in (f"a::engine::seat_wait::<{given}>", f"<a::Face<{given}> as b::Reads<{given}>>::pump",
                                            f"core::drop_glue::<dyn Fn(&u8) -> v::Vec<{given}>>", "<&str as t::Said>::said", "memcpy", "[u8]")]
               == [("a", "engine", "seat_wait"), ("a", "Face", "pump"), ("core", "drop_glue"), ("said",), ("memcpy",), ("[u8]",)])
        # Red if two functions of one name are one sum, or a name no other shares has its path before it.
        expect("two functions of one name are told apart by the least of their paths",
               moved_most({f"a::link::receive::<{given}>": (9.0, 1.0), "b::group::receive": (0.0, 7.0), "b::one::group::turn": (0.0, 6.0),
                           "b::two::group::turn": (0.0, 5.0), "read": (0.0, 4.0), "b::read": (0.0, 3.0), "b::wait": (0.0, 2.0)})
               == " (link::receive -8.0, group::receive +7.0, one::group::turn +6.0, two::group::turn +5.0, read +4.0, b::read +3.0, wait +2.0)")
        many = by_function("put/op", {**{f"f{n:02}": (0.0, float(n)) for n in range(1, 24)}, "gone": (99.0, 0.0), "near": (1.0, 1.01)})
        expect("the largest moves are first, up or down, and what is past them is one line's sum",
               (many[0].endswith("of 24:"), many[1].split()[1:3], many[2].split()[-1], len(many), many[-1])
               == (True, ["-99.0", "99.0"], "f23", FUNCTIONS_NAMED + 2, "put/op      +10.0  in the 4 others"), many)
        expect("a run that left no functions is said", by_function("put/op", {}) == ["put/op: the run left no count by function"])
        git(root, "switch", "-q", "-c", "lane")
        item = fx.commit({f"{turns.preflight.ROUNDS_PENDING}r.toml": "impact = [\"a\"]\ndecision = '''\nA put is slower. By much.\n'''\n"})
        git(root, "switch", "-q", "-")
        git(root, "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null",
            "merge", "-q", "--no-ff", "-m", "Merge commit", "lane")
        merge = git(root, "rev-parse", "HEAD").strip()
        expect("a landing is said by the commit submitted and its round, one with none by its own commit",
               landing_said(root, merge, ()) == f'{merge[:12]} (item {item[:12]}) "A put is slower"'
               and landing_said(root, slow, ()) == f'{slow[:12]} "{subject_of(root, slow, ())}"', landing_said(root, merge, ()))

        def no_run(there: Path, tip: str) -> CountPair:
            return lambda commit, ops: count_cells(there, commit, tip)

        code, said = unit(no_run)
        expect("one whose run left nothing gave no verdict", code == EXIT_UNREAD and "left 0 run(s)" in said[-1], said)
        fx.commit({"docs/x.md": "words again\n"})
        code, said = unit(pair_of_tip, after)
        expect("a pair of one library passes and is not run", code == EXIT_OK and pairs == [] and len(said) == 1 and "the same files" in said[0], said)
        # Red if a name, a figure or a commit is cut in two, or what is left out is not the least of it first.
        two = [Rise("a/op", 9.0, {"m::one": (0.0, 6.0), "m::the_second": (0.0, 3.0)}, 'c1 (item i1) "Why"', "c1"),
               Rise("the_other/op", 4.0, {"m::six": (1.0, 5.0), "m::near": (1.0, 1.01)}, "c2", "c2")]
        whole = 'H: a/op +9.0 (one +6.0, the_second +3.0); the_other/op +4.0 (six +4.0); a/op by c1 (item i1) "Why"; the_other/op by c2'
        lines = [whole, "H: a/op +9.0 (one +6.0, the_second +3.0); the_other/op +4.0 (six +4.0); a/op by c1; the_other/op by c2",
                 "H: a/op +9.0 (one +6.0, the_second +3.0); the_other/op +4.0 (six +4.0)",
                 "H: a/op +9.0 (one +6.0, 1 others +3.0); the_other/op +4.0 (six +4.0)",
                 "H: a/op +9.0; the_other/op +4.0", "H: a/op +9.0; +1 more cell(s)", "H: +2 more cell(s)"]
        fits = [line for line, longer in zip(lines[1:], lines) if len(line) < len(longer)]
        expect("a sentence with no room leaves out whole parts, the words of the landings first and cells last",
               sentence("H", two) == whole and [sentence("H", two, len(line)) for line in fits] == fits and len(fits) == 6
               and sentence("H", []) == "H", [sentence("H", two, len(line)) for line in fits])
        expect("the file has every function that moved of every cell that rose", risen(two).splitlines()
               == ["cell\tbefore\tafter\tmove\tfunction", '# a/op +9.0 by c1 (item i1) "Why"', "a/op\t0.0\t6.0\t+6.0\tm::one",
                   "a/op\t0.0\t3.0\t+3.0\tm::the_second", "# the_other/op +4.0 by c2", "the_other/op\t1.0\t5.0\t+4.0\tm::six"], risen(two))
        left = (root / RISEN.format(COUNT_UNITS[0])).read_text(encoding="utf-8").splitlines()
        expect("a unit that is red leaves that file, and its plan brings it back",
               left[1].startswith("# put/op +") and left[2].endswith("\tsend") and asked[0]["artifacts"] == [RISEN.format(COUNT_UNITS[0])], (left, asked))

        run = Path(tmp) / COUNTS_LAST / "h"
        run.mkdir(parents=True)
        built = "wz_build=pico (the size gate's pico-default)"
        (run / "record.txt").write_text(
            f"tree={slow}\nbase={first}\nvalgrind=v\nvalgrind_cpuid=avx2\nglibc=g\ncc=c\nrustc=r\ntransport=tcp\n"
            f"separate_threads=0\nget_link=relay\nops=put,none size=8\nwz={built}\nwz_base={built}\n", encoding="utf-8")
        (run / "per-op.tsv").write_text("".join(f"{op}\t{arm}\top\t9.0\t-\n" for op in ("put", "none") for arm in "BW"), encoding="utf-8")
        (run / "waits.tsv").write_text("put\tB\top\t8.0\t1.0\t5.0\nput\tW\top\t9.5\t1.0\t5.0\nnone\tB\top\t1.0\t1.0\t5.0\n", encoding="utf-8")
        (run / "functions.tsv").write_text("put\tB\top\t8.000\ta b\nput\tW\top\t8.500\ta b\nput\tW\top\t1.000\tc\n", encoding="utf-8")
        cells, functions = count_cells(Path(tmp), first, slow)
        expect("its functions are each beside the commit's, one it had not at none",
               functions == {"put/op": {"a b": (8.0, 8.5), "c": (0.0, 1.0)}}, functions)
        expect("a pair's cells are the ratchet's, outside the waits, each beside the commit's",
               (cells["put/op"].base_ir, cells["put/op"].ir) == (8.0, 9.5) and cells["none/op"].ir is None, cells)
        for commit, tip in ((slow, slow), (first, first)):
            try:
                count_cells(Path(tmp), commit, tip)
                expect("a run of another pair is not this one's", False)
            except Unread as why_not:
                expect("a run of another pair is not this one's", "the run is of" in str(why_not), why_not)


def selftest() -> int:
    failures: list[str] = []
    arms = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal arms
        arms += 1
        if not ok:
            failures.append(name)
            print(f"  perf-landings selftest: FAIL {name}: {detail}", file=sys.stderr)

    def count(value: float) -> Row:
        return Row(COUNT, value, value, value)

    def ratio(lo: float, hi: float) -> Row:
        return Row(RATIO, (lo + hi) / 2, lo, hi)

    # Comparing two readings of a row.
    expect("two counts within the tolerance are the same", moved(count(10_000), count(10_009)) == SAME)
    expect("a count past the tolerance is worse", moved(count(10_000), count(10_011)) == WORSE)
    expect("a count past it the other way is better", moved(count(10_000), count(9_989)) == BETTER)
    expect("a small count is held to half an instruction", moved(count(165), count(165.4)) == SAME
           and moved(count(165), count(165.6)) == WORSE)
    expect("ratios whose intervals meet are the same", moved(ratio(0.9, 1.1), ratio(1.05, 1.3)) == SAME)
    expect("a ratio wholly above the earlier interval is worse", moved(ratio(0.9, 1.1), ratio(1.11, 1.3)) == WORSE)
    expect("a ratio wholly below it is better", moved(ratio(0.9, 1.1), ratio(0.7, 0.89)) == BETTER)
    expect("a repetition wz lost is worse than a figure", moved(ratio(0.9, 1.1), Row(LOST, why="r2")) == WORSE)
    expect("a figure again after a lost repetition is better", moved(Row(LOST, why="r2"), ratio(2, 3)) == BETTER)
    expect("a figure of another kind, or none, cannot be compared",
           moved(count(1), ratio(1, 2)) == UNKNOWN and moved(Row("too-few"), ratio(1, 2)) == UNKNOWN
           and moved(ratio(1, 2), Row("reference-lost")) == UNKNOWN)

    # Halving a worsening into one landing's.
    def walked(rows: list[Row | None]) -> tuple[list[tuple], list[str]]:
        points = [f"p{at}" for at in range(len(rows))]
        asked: list[str] = []

        def at(point: str) -> Row:
            asked.append(point)
            got = rows[points.index(point)]
            if got is None:
                raise Unread("no build")
            return got

        steps = list(stretches(points, rows[0], rows[-1], at))  # type: ignore[arg-type]
        return [(s.start, s.end, s.whole, s.worse) for s in steps], asked

    flat = walked([count(100), count(500), count(101), count(100)])
    expect("a count no worse at the newest landing is looked into no further",
           flat == ([("p0", "p3", True, False)], []), flat)
    one = walked([count(100), count(100), count(100), count(150), count(150)])
    expect("a worsening is its one landing's, found by halving",
           one == ([("p0", "p2", True, False), ("p2", "p3", True, True), ("p3", "p4", True, False)], ["p2", "p3"]),
           one)
    spread = walked([ratio(1.0, 1.1), ratio(1.05, 1.15), ratio(1.12, 1.2)])
    expect("a ratio worse only across its halves is not named one landing's",
           spread[0] == [("p0", "p2", False, True)], spread)
    gap = walked([count(100), count(100), None, count(100), count(150)])
    expect("a landing between that could not be read leaves the span unnamed",
           gap[0] == [("p0", "p4", False, True)], gap)

    # The stack of what is owed.
    def owed_by(rows: list[dict], *steps: Step) -> list[tuple]:
        out = owed_after(rows, "b", "r", "i", list(steps),
                         lambda s: made_row("b", "r", "i", s, "subject", dt.date(2026, 12, 11)))
        return [(r["row"], r["landing"], r.get("before"), r.get("after"), r.get("lost"), r.get("accepted"))
                for r in out]

    def step(a: Row, b: Row, end: str = "l") -> Step:
        return Step("s", end, a, b, True, moved(a, b) == WORSE)

    first = {"board": "b", "row": "r", "landing": "l1", "subject": "x", "date": "2026-12-01", "instrument": "i",
             "before": 100.0, "after": 112.0}
    other = {**first, "row": "q", "before": 1.0, "after": 900.0}
    old = {**first, "instrument": "h", "landing": "l0"}
    expect("a worse count is put on the stack, from count to count",
           owed_by([first], step(count(112), count(115), "l2"))
           == [("r", "l1", 100.0, 112.0, None, None), ("r", "l2", 112.0, 115.0, None, None)])
    expect("a better reading takes off the top, and a row read under its start goes",
           owed_by([first, other], step(count(112), count(105))) == [("q", "l1", 1.0, 900.0, None, None),
                                                                      ("r", "l1", 100.0, 105.0, None, None)]
           and owed_by([first], step(count(112), count(99))) == [])
    expect("a worse ratio owes the part its two intervals prove",
           owed_by([], step(ratio(0.9, 1.1), ratio(1.2, 1.4), "l3")) == [("r", "l3", 1.1, 1.2, None, None)])
    expect("a ratio is taken back only as far as the upper end of a reading",
           owed_by([{**first, "before": 1.1, "after": 1.2}], step(ratio(1.2, 1.4), ratio(1.0, 1.15)))
           == [("r", "l1", 1.1, 1.15, None, None)])
    lost = owed_by([], step(ratio(0.9, 1.1), Row(LOST, why="r2: open failed"), "l4"))
    expect("a lost repetition is a row of its own", lost == [("r", "l4", None, None, "r2: open failed", None)], lost)
    lost_row = {k: v for k, v in first.items() if k not in ("before", "after")}
    expect("a lost row goes when a figure is read, and no count is put",
           owed_by([{**lost_row, "lost": "r2"}], step(Row(LOST, why="r2"), ratio(0.9, 1.0))) == [])
    expect("a row of another instrument is left as it was",
           owed_by([old], step(count(112), count(50))) == [("r", "l0", 100.0, 112.0, None, None)])
    expect("a landing read again keeps what a person wrote in its row",
           owed_by([{**first, "accepted": "a feature"}], step(count(100), count(112), "l1"))
           == [("r", "l1", 100.0, 112.0, None, "a feature")])

    # The register.
    good = render([first, other, {**lost_row, "landing": "l9", "lost": "r2", "accepted": "known"}])
    expect("a register as written reads", parse_register(good, {"b": BOARDS["pico-ir"]})[1] == [],
           parse_register(good, {"b": BOARDS["pico-ir"]})[1])

    def refused(rows: list[dict], text: str | None = None) -> list[str]:
        return parse_register(text if text is not None else render(rows), {"b": BOARDS["pico-ir"]})[1]

    expect("a row without a landing is refused", refused([{**first, "landing": ""}]) != [])
    expect("a row of no board is refused", any("no board" in f for f in refused([{**first, "board": "z"}])))
    expect("a row with a figure and a lost repetition is refused", refused([{**first, "lost": "r1"}]) != [])
    expect("a row whose after is not above before is refused", refused([{**first, "after": 100.0}]) != [])
    expect("an acceptance without a reason is refused", refused([{**first, "accepted": " "}]) != [])
    expect("a row twice is refused", any("twice" in f for f in refused([first, dict(first)])))
    expect("a field no row has is refused", refused([{**first, "note": "x"}]) != [])
    expect("a register not as written is refused", refused([], good.replace("\n  ", "\n ")) != [])

    counts_selftest(expect)

    with tempfile.TemporaryDirectory() as tmp, fixture_commits():
        base = Path(tmp)

        files = base / "files"
        files.mkdir()

        def unread(call: Callable[[], object]) -> bool:
            try:
                call()
            except Unread:
                return True
            return False

        expect("a log with no reading of the board is unread",
               unread(lambda: read_ap('{"run": "r"}\n', files, "a" * 40)))
        expect("the last reading a log printed is the one read",
               json_in_log('{"k": 1}\n{"k": 2}\n', lambda d: "k" in d) == {"k": 2})
        mcu_runs = files / "target/mcu-speed"
        (mcu_runs / "runs/r1").mkdir(parents=True)
        (mcu_runs / "runs/r2").mkdir(parents=True)
        mcu_doc = {"record": {"tree": "a" * 40, "platform": {"qemu_machine": "mps2-an385"}, "zephyr": "z"},
                   "cells": []}
        (mcu_runs / "runs/r1/mcu-speed.json").write_text(json.dumps(mcu_doc), encoding="utf-8")
        (mcu_runs / "runs/r2/mcu-speed.json").write_text(json.dumps(mcu_doc), encoding="utf-8")
        expect("two MCU runs of one commit and no last-run are not one reading",
               unread(lambda: read_mcu("", files, "a" * 40)))
        (mcu_runs / "last-run").write_text("/slot/target/mcu-speed/runs/r2\n", encoding="utf-8")
        mcu_instrument, _ = read_mcu("", files, "a" * 40)
        (mcu_runs / "runs/r2/mcu-speed.json").write_text(json.dumps({**mcu_doc, "record": {
            **mcu_doc["record"], "zephyr": "patched"}}), encoding="utf-8")
        expect("the MCU run last-run names is read, and its Zephyr tree is its instrument",
               read_mcu("", files, "a" * 40)[0] != mcu_instrument)
        expect("an MCU run of another commit is unread", unread(lambda: read_mcu("", files, "b" * 40)))

        # rust-stock: a fan-in run of upstream's zenoh beside the family, wz's cost over upstream's.
        fan = files / FANIN_LAST / "h1"
        fan.mkdir(parents=True)

        def fan_run(pairs: str = "PP,WW", tree: str = "a" * 40, defect: str = "") -> None:
            (fan / "record.txt").write_text(
                f"run=r\ntree={tree}\nrounds=3 of each pair, alternating; pairs={pairs} publishers=3 size=4000000 "
                "hz=20 seconds=10 cc=block\nreference=zenoh-1.10.2 image=x\n", encoding="utf-8")
            ran = [{"pair": pair, "round": k, "ran": True, "problems": [],
                    "defects": [defect] if defect and pair == "WW" and k == 1 else [], "delivered": 1.0,
                    "lat_us_p50": base * 1000.0 + k, "lat_us_p99": base * 2000.0 + k, "put_us_p99": base * 500.0,
                    "rss_kib_sub": base * 30000.0, "rss_kib_pub_max": base * 15000.0}
                   for k in range(3) for pair, base in zip(pairs.split(","), (1.0, 10.0))]
            (fan / "rounds.jsonl").write_text("".join(json.dumps(r) + "\n" for r in ran), encoding="utf-8")

        fan_run()
        fan_instrument, fanned = read_fanin_stock("", files, "a" * 40)
        expect("a fan-in run is read as the family's cost over upstream's zenoh, each figure with its interval",
               fanned["lat_us_p50"].state == RATIO and fanned["lat_us_p50"].lo > 9.0
               and fanned["rss_kib_pub_max"].state == RATIO and fanned["delivered"].point == 1.0
               and set(fanned) == set(FANIN_STOCK), fanned)
        fan_run(defect="pub0: 3 of 10 sample(s) did not arrive")
        expect("a defect of the family's round is a repetition wz lost",
               read_fanin_stock("", files, "a" * 40)[1]["lat_us_p50"].state == LOST)
        fan_run(pairs="WW,CC")
        expect("an engine pair's run, or a run of another tree, is no stock run",
               unread(lambda: read_fanin_stock("", files, "a" * 40)))
        fan_run(tree="b" * 40)
        expect("and the instrument is the run's shape, not its tree",
               unread(lambda: read_fanin_stock("", files, "a" * 40))
               and read_fanin_stock("", files, "b" * 40)[0] == fan_instrument)
        shutil.rmtree(fan)

        # c: a parity run of the zenoh-c family, each build's cost over upstream zenoh-c's.
        par = files / PARITY_C_LAST / "h1"
        par.mkdir(parents=True)

        def parity_run(tree: str = "a" * 40, family: str = "c", steps: str = "all fan_in=1:0,4:0,4:1",
                       rows_text: str | None = None) -> None:
            (par / "record.txt").write_text(
                f"run=r\nfamily={family}\ntree={tree}\nboots=24 of each image, taking turns; sizes=8,1024\n"
                f"steps={steps}\nreference=zenoh-c-1.10.2 image=wz\nwz_cargo_args=-p wz-capi-c\n", encoding="utf-8")
            cells = [{"image": "wz", "metric": "rtt_us", "ratio": 0.9, "interval": [0.85, 0.95], "better": "lower"},
                     {"image": "wz-c", "metric": "throughput_nodrop_8B", "ratio": 1.25, "interval": [1.1, 1.4],
                      "better": "higher"},
                     {"image": "wz-c", "metric": "rss_kib_rtt", "ratio": None, "interval": None, "boots": [1, 24],
                      "better": "lower"},
                     {"image": "wz", "metric": "text", "ratio": 0.5, "interval": None, "better": None}]
            (par / "rows.json").write_text(json.dumps(cells) if rows_text is None else rows_text, encoding="utf-8")

        parity_run()
        par_instrument, parred = read_parity("", files, "a" * 40)
        expect("a parity run is read as each build's cost over zenoh-c's, a rate turned over, a size cell left out",
               parred["wz/rtt_us"] == Row(RATIO, 0.9, 0.85, 0.95)
               and abs(parred["wz-c/throughput_nodrop_8B"].point - 0.8) < 1e-9
               and abs(parred["wz-c/throughput_nodrop_8B"].lo - 1 / 1.4) < 1e-9
               and parred["wz-c/rss_kib_rtt"].state == "too-few" and "wz/text" not in parred, parred)
        refused = [unread(lambda: read_parity("", files, "b" * 40))]
        for shape in ({"family": "pico"}, {"rows_text": "{"}, {"rows_text": "{}"}):
            parity_run(**shape)
            refused.append(unread(lambda: read_parity("", files, "a" * 40)))
        expect("a parity run of another tree or another family, or with no rows that read, is unread",
               refused == [True] * 4, refused)
        parity_run(tree="b" * 40)
        same = read_parity("", files, "b" * 40)[0] == par_instrument
        parity_run(steps="rtt fan_in=none")
        expect("the instrument of a parity run is its shape, not its tree",
               same and read_parity("", files, "a" * 40)[0] != par_instrument)
        shutil.rmtree(par)

        # The goals: a baseline, a target, and the owner of a gap.
        gboards = {"r": Board("r", RATIO, "c", read_ap, (), sampled=True),
                   "n": Board("n", COUNT, "c", read_ap, (), sampled=False),
                   "t": Board("t", RATIO, "c", read_ap, (), sampled=True, goals="deploy/table.json")}
        short = {"board": "r", "row": "lat", "unit": "us", "owner": "debt-gap",
                 "baseline": {"wz": 200, "reference": 100, "host": "h", "date": "2026-12-11"},
                 "target": {"at_most": 1.0}}
        met = {"board": "n", "row": "put/op", "unit": "Ir",
               "baseline": {"wz": 90, "reference": 100, "commit": "c" * 10, "date": "2026-12-11"},
               "target": {"at_most": 100}}

        def goals_said(goals: list[dict], text: str | None = None) -> list[str]:
            return parse_goals(text if text is not None else render_goals(goals), {"S3-1c", "debt-gap"}, gboards)[1]

        expect("goals as written read, a gap with its owner and a figure that meets its target with none",
               goals_said([short, met]) == [] and goals_said([{**short, "owner": "S3-1c"}]) == [],
               goals_said([short, met]))
        expect("a goal short of its target with no owner, or an owner no register has, is refused",
               any("names no owner" in f for f in goals_said([{k: v for k, v in short.items() if k != "owner"}]))
               and any("no open debt" in f for f in goals_said([{**short, "owner": "gone"}])))
        expect("a count is held to its own figure, a ratio to wz's cost over the reference, turned over when "
               "better higher",
               goal_figure(gboards["n"], met) == 90.0 and goal_figure(gboards["r"], short) == 2.0
               and goal_figure(gboards["r"], {**short, "better": "higher"}) == 0.5
               and any("names no owner" in f for f in goals_said([{**met, "target": {"at_most": 80}}])))
        expect("a goal of a board whose goals are another table's, of no board, or twice is refused",
               any("deploy/table.json" in f for f in goals_said([{**short, "board": "t"}]))
               and any("no board" in f for f in goals_said([{**short, "board": "z"}]))
               and any("twice" in f for f in goals_said([short, dict(short)])))
        expect("a baseline without its date or its two figures, a target of another bound, a field no goal has, "
               "and a file with more than its goals are refused",
               goals_said([{**short, "baseline": {"wz": 2, "reference": 1}}]) != []
               and goals_said([{**short, "baseline": {**short["baseline"], "reference": 0}}]) != []
               and goals_said([{**short, "target": {"ratio": 1.0}}]) != []
               and goals_said([{**short, "note": "x"}]) != []
               and goals_said([], json.dumps({**json.loads(render_goals([])), "items": []})) != [])
        expect("goals not as written are refused",
               goals_said([], render_goals([]).replace("\n  ", "\n ")) != [])
        expect("the steps of the size register are its [[step]] tables' ids, a withdrawn step aside",
               step_ids('[[family]]\nid = "f"\n\n[[step]]\nid = "S1"\ntitle = "x"\n\n[[row]]\nid = "r"\n'
                        '\n[[step]]\nid = "S2"\nstatus = "withdrawn"\n\n[[step]]\nid = "S3"\nstatus = "branch"\n')
               == {"S1", "S3"})
        with tempfile.TemporaryDirectory() as tmp:
            steps_dir = Path(tmp) / SIZE_REGISTER
            steps_dir.mkdir(parents=True)
            (steps_dir / "S1.toml").write_text('title = "x"\nstatus = "not-started"\n', encoding="utf-8")
            (steps_dir / "S2.toml").write_text('title = "y"\nstatus = "withdrawn"\n', encoding="utf-8")
            (steps_dir / "notes.md").write_text('status = "branch"\n', encoding="utf-8")
            expect("the steps of the size register are its files' names, a withdrawn step and a file of no step "
                   "aside", step_ids(register_steps(Path(tmp))) == {"S1"}, register_steps(Path(tmp)))
            try:
                register_steps(Path(tmp) / "none")
                no_steps = False
            except OSError:
                no_steps = True
            expect("a tree with no steps directory cannot name its owners", no_steps)

        def refuses(call: Callable[[], object]) -> bool:
            try:
                call()
            except ValueError:
                return True
            return False

        expect("the open debts are the store's inventory entries of the open-debt register that are active",
               open_debts(json.dumps({"inventory_entries": {
                   "debt-a": {"status": "active", "source": OPEN_DEBT_SOURCE},
                   "debt-b": {"status": "deprecated", "source": OPEN_DEBT_SOURCE},
                   "debt-c": {"status": "active", "source": f"{OPEN_DEBT_SOURCE}, carry axis"},
                   "access-acl": {"status": "active", "source": "zenoh-acl plugin"}}})) == {"debt-a", "debt-c"}
               and refuses(lambda: open_debts("{}")))

        # The owners of a board's own table: every row short of a WIN names one an owner register has.
        def held_table(rows: dict, schema: str = HELD_TABLES[0]) -> str:
            return json.dumps({"schema": schema, "rows": rows})

        held = held_table({"a": {"held": {"ratio_at_most": 1.2}, "debt": "debt-gap"},
                           "b": {"held": {"locked": True}, "debt": None},
                           "c": {"held": None, "debt": None},
                           "d": {"held": {"reference_lost": "why"}, "debt": "debt-gap"},
                           "e": {"held": {"shortfall_at_most": 0}, "debt": None},
                           "f": {"held": {"shortfall_at_most": 2}, "debt": UNFILED_DEBT},
                           "g": {"held": {"ratio_at_most": 1.1}, "debt": "debt-gone"}})
        expect("a held row a run filled that is no lock is short, owned by its debt; a lock, a row not filled, a cell "
               "the reference lost and a shortfall of 0 are not; debt-TBD names no owner",
               short_rows(held) == [("a", "debt-gap"), ("f", None), ("g", "debt-gone")], short_rows(held))
        expect("a short row with no owner, and an owner no register has, are found, one line an owner",
               owner_findings("t.json", held, {"debt-gap"})
               == ["t.json: f falls short of a WIN and names no owner",
                   "t.json: 1 short row(s) (g) name debt-gone, which is no open debt of "
                   f"{STORE} and no step of {SIZE_REGISTER}"]
               and owner_findings("t.json", held_table({"a": {"held": {"ratio_at_most": 1.2}, "debt": "S2-4"}},
                                                       HELD_TABLES[2]), {"S2-4"}) == [],
               owner_findings("t.json", held, {"debt-gap"}))

        def swap_cell(interval: list | None, better: str = "lower", **mark: str) -> dict:
            return {"better": better, "interval": interval, **({"loses": mark} if mark else {})}

        swaps = json.dumps({"schema": SWAP_TABLE, "swaps": {"s": {"cells": {
            "won": swap_cell([0.8, 0.9]), "won-higher": swap_cell([1.1, 1.2], "higher"),
            "tie": swap_cell([0.963, 1.0]), "lost-higher": swap_cell([0.8, 0.9], "higher", why="w", paid_by="debt-gap"),
            "unread": swap_cell(None)}}}})
        expect("an engine swap's measured cell not won (a tie included) is short, owned by its mark's debt; a cell won, "
               "either way better, or not measured is not",
               short_rows(swaps) == [("s/tie", None), ("s/lost-higher", "debt-gap")], short_rows(swaps))
        expect("a table of another schema is found, not read as having no short row",
               refuses(lambda: short_rows(json.dumps({"schema": "x", "rows": {}})))
               and owner_findings("x.json", json.dumps({"schema": "x"}), set()) != [])

        # A run kept: its log and the files bx brought back, read on this machine.
        log = base / "logs/run.log"
        brought = base / "logs/run.log.artifacts/target/counted/last"
        brought.mkdir(parents=True)
        log.write_text("BX_REMOTE_ARTIFACTS files=2\n", encoding="utf-8")
        (brought / "figure").write_text("2506.0\n", encoding="utf-8")
        (brought / "put-W-3000.callgrind").write_text("events: Ir\n", encoding="utf-8")

        def read_figure(_log: str, there: Path, _commit: str) -> tuple[str, dict[str, Row]]:
            return "i", {"put/op": count(float((there / "target/counted/last/figure").read_text(encoding="utf-8")))}

        counted = Board("counted", COUNT, "a-count", read_figure, ("scripts/probe.c",), sampled=False,
                        artifacts=("target/counted/last", "target/counted/more"))
        store = base / "store"
        got = kept_run(store, counted, "a" * 40, "t" * 40, log)
        kept_files = store / ("t" * 40) / "counted.files"
        expect("a kept run holds its log, every file bx brought back, and its reading",
               (kept_files / "run.log").is_file()
               and (kept_files / "target/counted/last/put-W-3000.callgrind").is_file()
               and reading_of(json.loads((store / ("t" * 40) / "counted.json").read_text(encoding="utf-8"))) == got
               and got.rows["put/op"] == count(2506.0))
        expect("a log not on this machine is unread",
               unread(lambda: kept_run(store, counted, "a" * 40, "t" * 40, base / "none.log")))
        expect("the log a bx run names is its last", log_of_run("x\nfull log: /a\nfull log: /b c\n") == Path("/b"))
        os.environ.pop("WZ_PERF_HOST", None)
        argv = bx_argv(counted)
        expect("a board's run asks bx for what it leaves, and its command by name",
               argv[-2:] == ["--command", "a-count"]
               and argv.count("--artifact") == 2 and "target/counted/more" in argv
               and "--host" not in argv, argv)
        os.environ["WZ_PERF_HOST"] = "m"
        expect("a sampled board goes to the machine named, a count to any",
               bx_argv(BOARDS["ap"])[3:5] == ["--host", "m"] and "--host" not in bx_argv(counted))
        # Red when a Windows board is sent to the Linux measurement machine named, or to none of its own.
        stood_windows = os.environ.pop("WZ_PERF_WINDOWS_HOST", None)
        windows_argv = bx_argv(BOARDS["pico-windows-x86"])
        expect("a Windows board goes to no machine the Linux boards' variable names",
               "--host" not in windows_argv and windows_argv[-2:] == ["--command", "pico-perf-windows-x86"]
               and windows_argv[1:3] == ["--timeout", "8h"]
               and windows_argv[windows_argv.index("--artifact") + 1] == WINDOWS_RUNS.format(arch="x86"), windows_argv)
        os.environ["WZ_PERF_WINDOWS_HOST"] = "w"
        expect("a Windows board goes to the Windows measurement machine named, a Linux board to the Linux one",
               bx_argv(BOARDS["pico-windows-x64"])[3:5] == ["--host", "w"] and bx_argv(BOARDS["ap"])[3:5] == ["--host", "m"])
        os.environ.pop("WZ_PERF_WINDOWS_HOST", None)
        if stood_windows is not None:
            os.environ["WZ_PERF_WINDOWS_HOST"] = stood_windows
        os.environ.pop("WZ_PERF_HOST", None)

        # Red when the command a board's run needs first is not run, its failure is read as a run, or a tree from
        # before it is refused.
        asked_first = base / "first"
        (asked_first / "bin").mkdir(parents=True)
        fake_bx = asked_first / "bin/bx"
        fake_bx.write_text('#!/bin/sh\necho "$@" >> "$(dirname "$0")/asked"\nexit "$FAKE_RC"\n', encoding="utf-8")
        fake_bx.chmod(0o755)
        first_env = {"PATH": f"{asked_first / 'bin'}:{os.environ.get('PATH', '')}", "FAKE_RC": "0"}
        stood_path = os.environ.get("PATH", "")
        os.environ["PATH"] = first_env["PATH"]
        try:
            (asked_first / "bx.toml").write_text("[commands.other]\n", encoding="utf-8")
            made_first(asked_first, WINDOWS_PLANS, first_env, "w")
            made_first(asked_first, "", first_env, "w")
            unasked = not (asked_first / "bin/asked").exists()
            (asked_first / "bx.toml").write_text(f"[commands.{WINDOWS_PLANS}]\n", encoding="utf-8")
            made_first(asked_first, WINDOWS_PLANS, first_env, "w")
            expect("the command a run needs first is run in a tree that declares it alone, and its failure leaves the "
                   "board unread",
                   unasked and (asked_first / "bin/asked").read_text(encoding="utf-8") == f"--command {WINDOWS_PLANS}\n"
                   and unread(lambda: made_first(asked_first, WINDOWS_PLANS, {**first_env, "FAKE_RC": "1"}, "w")))
        finally:
            os.environ["PATH"] = stood_path

        # A reading of a repository whose landings move one count.
        repo, journal = base / "repo", base / "receipts" / JOURNAL
        repo.mkdir()

        def g(*args: str) -> str:
            return git(repo, *args).strip()

        git(base, "init", "-q", "-b", "main", str(repo))
        for key, value in (("user.email", "t@example.com"), ("user.name", "t"), ("commit.gpgsign", "false"),
                           ("core.hooksPath", "/dev/null")):
            g("config", key, value)
        for directory in ("deploy", "crates", "scripts"):
            (repo / directory).mkdir()
        (repo / REGISTER).write_text(render([]), encoding="utf-8")
        (repo / "scripts/probe.c").write_text("one\n", encoding="utf-8")

        def landing(value: str, subject: str, path: str = "crates/image") -> str:
            (repo / path).write_text(f"{value}\n{subject}\n", encoding="utf-8")
            g("add", path, REGISTER, "scripts/probe.c")
            g("commit", "-q", "-m", subject)
            return g("rev-parse", "HEAD")

        def reader(log: str, files: Path, commit: str) -> tuple[str, dict[str, Row]]:
            raise AssertionError("this test measures by its own reader")

        test_board = Board("b", COUNT, "c", reader, ("scripts/probe.c",), sampled=False)
        gapped = Board("w", RATIO, "d", reader, ("scripts/probe.c",), sampled=True, gap="no such machine")
        table = {"b": test_board, "w": gapped}
        asked: list[str] = []
        memo: dict[str, Reading] = {}

        def measured(board: Board, commit: str) -> Reading:
            if commit in memo:
                return memo[commit]
            asked.append(commit)
            value = g("show", f"{commit}:crates/image").splitlines()[0]
            if value == "None":
                raise Unread("does not build")
            probe = g("show", f"{commit}:scripts/probe.c").splitlines()[0]
            memo[commit] = Reading(board.name, commit, probe, {"put/op": count(float(value))})
            return memo[commit]

        def run(**how) -> int:
            asked.clear()
            return read_main(repo, journal, measured, dt.date(2026, 12, 11), table=table, **how)

        def rows() -> list[tuple]:
            got_rows, _ = parse_register((repo / REGISTER).read_text(encoding="utf-8"), table)
            return [(r["landing"], r.get("before"), r.get("after"), r["subject"]) for r in got_rows or []]

        landing("1000", "feat: the image")
        grew = landing("1100", "feat: more")
        expect("a fixture's commit is dated and signed by FIXTURE_COMMIT_ENV, so its id is the same every run",
               g("log", "-1", "--format=%at %ct %an %cn", grew) == "0 0 fixture fixture",
               g("log", "-1", "--format=%at %ct %an %cn", grew))
        expect("a run that writes nothing reads the newest landing against main before it, and keeps nothing",
               run() == EXIT_OK and rows() == [] and not journal.exists()
               and asked == [grew, g("rev-parse", grew + "^")], asked)
        expect("the first run that writes writes its row, in the register alone",
               run(write=True) == EXIT_OK and rows() == [(grew, 1000.0, 1100.0, "feat: more")]
               and g("status", "--porcelain") == f"M {REGISTER}", (g("status", "--porcelain"), rows()))
        expect("nothing is read twice, nor a board with a gap", run(write=True) == EXIT_OK and asked == [], asked)
        landing("0", "docs: nothing read", path="deploy/other")
        expect("nor a landing that changes nothing a board reads", run(write=True) == EXIT_OK and asked == [])
        landing("1101", "fix: within the tolerance")
        twice = landing("1200", "feat: twice")
        landing("1200", "docs: beside", path="deploy/other")
        expect("a worsening is found among the landings between",
               run(write=True) == EXIT_OK
               and rows() == [(grew, 1000.0, 1100.0, "feat: more"), (twice, 1101.0, 1200.0, "feat: twice")], rows())
        landing("1050", "fix: most of it")
        expect("a better reading takes off the top",
               run(write=True) == EXIT_OK
               and rows() == [(grew, 1000.0, 1050.0, "feat: more")], rows())
        (repo / "scripts/probe.c").write_text("two\n", encoding="utf-8")
        anew = landing("5000", "build: another probe")
        expect("a landing that changes the instrument begins the board anew and owes nothing",
               run(write=True) == EXIT_OK and asked == [anew] and rows() == [(grew, 1000.0, 1050.0, "feat: more")],
               (asked, rows()))
        later = landing("5100", "feat: on the new probe")
        expect("the next landing is read against the reading the instrument began with",
               run(write=True) == EXIT_OK and asked == [later]
               and rows()[-1] == (later, 5000.0, 5100.0, "feat: on the new probe"), (asked, rows()))
        broken = landing("None", "feat: broken")
        expect("a landing that does not build is said once",
               run(write=True) == EXIT_UNREAD and run(write=True) == EXIT_OK and asked == [], asked)
        fixed = landing("5300", "fix: builds, more")
        expect("the next one is read, and a span over one that could not be read is not named one landing's",
               run(write=True) == EXIT_OK and broken in asked
               and [r[:3] for r in rows()][-1] == (fixed, 5100.0, 5300.0), (asked, rows()))
        text = (repo / REGISTER).read_text(encoding="utf-8")
        expect("the register says the span", '"since"' in text, text)
        expect("main is read at a commit", run(since=twice, at=twice, write=True) == EXIT_OK and twice in [r[0] for r in rows()], rows())

        # A paired board: each row read as a pair, and a worse pair halved by pairs.
        expect("a pair is worse, better or the same by its step's interval alone",
               pair_moved(ratio(0.9, 1.1), ratio(1.0, 1.2), ratio(1.01, 1.1)) == WORSE
               and pair_moved(ratio(0.9, 1.1), ratio(1.0, 1.2), ratio(0.9, 0.99)) == BETTER
               and pair_moved(ratio(0.9, 1.1), ratio(1.2, 1.4), ratio(0.98, 1.05)) == SAME
               and pair_moved(ratio(0.9, 1.1), Row(LOST, why="r1"), Row(LOST, why="r1")) == WORSE
               and pair_moved(Row(LOST, why="r1"), ratio(0.9, 1.1), Row("reference-lost")) == BETTER
               and pair_moved(ratio(0.9, 1.1), ratio(1.0, 1.2), Row("too-few")) == UNKNOWN
               and pair_moved(Row("too-few"), ratio(1.0, 1.2), ratio(1.1, 1.2)) == UNKNOWN)

        def ends(a: float, b: float) -> tuple[Row, Row, Row]:
            return ratio(a * 0.99, a * 1.01), ratio(b * 0.99, b * 1.01), ratio(b / a * 0.995, b / a * 1.005)

        def paired(values: list[float | None]) -> tuple[list[tuple], list[tuple]]:
            points = [f"p{at}" for at in range(len(values))]
            pairs: list[tuple] = []

            def at(start: str, end: str) -> tuple[Row, Row, Row]:
                pairs.append((start, end))
                a, b = values[points.index(start)], values[points.index(end)]
                if a is None or b is None:
                    raise Unread("no build")
                return ends(a, b)

            whole = ends(values[0], values[-1])  # type: ignore[arg-type]
            steps = list(pair_stretches(points, whole, at))
            return [(s.start, s.end, s.whole, s.worse) for s in steps], pairs

        one_pair = paired([1.0, 1.0, 1.0, 1.5, 1.5])
        expect("a worse pair is the one landing's that made it, found by reading the halves as pairs",
               one_pair == ([("p0", "p2", True, False), ("p2", "p3", True, True), ("p3", "p4", True, False)],
                            [("p0", "p2"), ("p2", "p4"), ("p2", "p3"), ("p3", "p4")]), one_pair)
        expect("a pair worse only across its halves, or over a landing that could not be read, is not named "
               "one landing's",
               paired([1.0, 1.004, 1.008])[0] == [("p0", "p2", False, True)]
               and paired([1.0, None, 1.5])[0] == [("p0", "p2", False, True)])
        pair_step = Step("s", "l5", ratio(0.9, 1.1), ratio(1.2, 1.4), True, True, ratio(1.2, 1.3))
        made = made_row("b", "r", "i", pair_step, "subject", dt.date(2026, 12, 11))
        expect("a pair owes the figure before as its run read it, up to that times the least its step proves",
               (made["before"], round(made["after"], 9)) == (1.0, 1.2), made)

        # The pico ABI matrix as a pair: one run, arm B the commit before.
        rate_key = pm.row_key("tcp", False, "thr", 8, "msgs_per_s")

        def pcell(arm: str, rep: int, rate: float) -> dict:
            # Arm W costs more than P in every figure the gate holds, so its sequential test stops the cell.
            cost = 2.0 if arm == "W" else 1.0
            return {"arm": arm, "transport": "tcp", "batching": False, "workload": "thr", "size": 8, "rep": rep,
                    "status": "measured",
                    "figures": {"msgs_per_s": rate, "cpu_ns_per_msg": 100.0 * cost,
                                "cpu_ns_per_msg_sub": 50.0 * cost, "rss_kib": 1000 * cost}}

        pair_quiet = {"seconds": pm.QUIET_S, "cpus": "4,5", "busy_share_max": 0.001, "irq_share_max": 0.0,
                      "limit": pm.FOREIGN_LIMITS["linux"], "quiet": True}
        pair_record = {"platform": "linux", "engine": "coop", "stdlib": "nostd", "preset": "zenoh-pico",
                       "builds": {"commit": "e" * 40},
                       "base_package": {"commit": "s" * 40, "wz_engine": "coop", "wz_stdlib": "nostd",
                                        "wz_udp_features": []},
                       "host_quiet": pair_quiet, "sequential": pm.sequential_rules()}
        pair_stop = pm.sequential_stops([pcell(arm, rep, rate) for rep in range(1, pm.SEQUENTIAL_MAX_REPS + 1)
                                         for arm, rate in (("P", 1000.0), ("W", 500.0))])
        pair_reps = pair_stop[("tcp", False, "thr", 8)]["stop"]
        pair_cells = [pcell(arm, rep, rate + rep) for rep in range(1, pair_reps + 1)
                      for arm, rate in (("P", 1000.0), ("B", 1000.0), ("W", 500.0))]
        pair_files = base / "pair-files"
        pair_dir = pair_files / "u0" / PERF_PAIR_LAST / "h1"
        pair_dir.mkdir(parents=True)

        def pair_result(**change: object) -> str:
            return json.dumps({"schema": pm.SCHEMA, "record": {**pair_record, **change}, "cells": pair_cells})

        (pair_dir / "perf.json").write_text(pair_result(), encoding="utf-8")
        linux_pair = read_perf_pair("linux")
        p_instrument, p_before, p_after, p_step = linux_pair("", pair_files, "s" * 40, "e" * 40)
        expect("a pair's run is read as the commit before's and the commit's each over P, and the one over the "
               "other, with the instrument a run of the commit alone is read with",
               p_step[rate_key].state == RATIO and p_step[rate_key].lo > 1.0
               and abs(p_before[rate_key].point - 1.0) < 0.05 and p_after[rate_key].point > 1.5
               and p_instrument == run_instrument("linux", pair_record), (p_before.get(rate_key), p_after.get(rate_key), p_step.get(rate_key)))

        def pair_unread(**change: object) -> bool:
            (pair_dir / "perf.json").write_text(pair_result(**change), encoding="utf-8")
            return unread(lambda: linux_pair("", pair_files, "s" * 40, "e" * 40))

        expect("a run of other commits, of another platform, traced, or whose build before is of another engine "
               "or names no udp features is unread",
               pair_unread(builds={"commit": "x" * 40}) and pair_unread(base_package={"commit": "x" * 40})
               and pair_unread(platform="windows-x64") and pair_unread(text_trace=True)
               and pair_unread(base_package={**pair_record["base_package"], "wz_engine": "tokio"})
               and pair_unread(base_package={k: v for k, v in pair_record["base_package"].items()
                                             if k != "wz_udp_features"}))
        expect("a pair's run is a measured lane's: one whose host was not read quiet, or that states no sequential "
               "rule, is unread",
               pair_reps == 10 and pair_unread(host_quiet=None) and pair_unread(sequential=None)
               and pair_unread(host_quiet=dict(pair_quiet, quiet=False, busy_share_max=0.5)), pair_reps)
        (pair_dir / "perf.json").write_text(pair_result(), encoding="utf-8")
        (pair_files / "u1" / PERF_PAIR_LAST / "h2").mkdir(parents=True)
        (pair_files / "u1" / PERF_PAIR_LAST / "h2" / "perf.json").write_text(pair_result(), encoding="utf-8")
        expect("two results are not one pair's run", unread(lambda: linux_pair("", pair_files, "s" * 40, "e" * 40)))
        pair_log = base / "logs/pair.log"
        pair_log.write_text("x\n", encoding="utf-8")
        brought_pair = Path(f"{pair_log}.artifacts") / "u0" / PERF_PAIR_LAST / "h1"
        brought_pair.mkdir(parents=True)
        (brought_pair / "perf.json").write_text(pair_result(), encoding="utf-8")
        kept_pairs = store / "pairs" / "k"
        got_pair = kept_pair(kept_pairs, BOARDS["pico-linux"], "s" * 40, "e" * 40, pair_log)
        expect("a kept pair holds its log and files and reads back as it was read",
               pair_of(json.loads((kept_pairs / "pico-linux.json").read_text(encoding="utf-8"))) == got_pair
               and (kept_pairs / "pico-linux.files/run.log").is_file() and rate_key in got_pair.step
               and got_pair.run == str(pair_log))
        expect("a paired board's run is of no one commit, and a board of one commit is no pair",
               unread(lambda: kept_run(store, BOARDS["pico-linux"], "a" * 40, "t" * 40, pair_log))
               and unread(lambda: kept_pair(kept_pairs, BOARDS["ap"], "s" * 40, "e" * 40, pair_log)))
        expect("a paired board's run is its check set over the commit and the one before, each a source",
               bx_pair_argv(BOARDS["pico-linux"], "s" * 40, "e" * 40)
               == ["bx", "--timeout", "8h", "--checks", "perf-pair", "--source", f"head={'e' * 40}",
                   "--source", f"base={'s' * 40}"])

        # A board of the matrix on Windows: the one result its run brought back, with W over X where arm X was built.
        win_last = WINDOWS_RUNS.format(arch="x64")
        win_quiet = dict(pair_quiet, limit=pm.FOREIGN_LIMITS["windows-x64"])
        win_record = {"platform": "windows-x64", "engine": "coop", "stdlib": "nostd", "preset": "zenoh-pico",
                      "tree": "a" * 40, "tree_dirty": False, "host_quiet": win_quiet, "sequential": pm.sequential_rules(),
                      "external": {"status": "not-measured", "why": "not run on Windows"}}
        win_cells = [pcell(arm, rep, rate + rep) for rep in range(1, pair_reps + 1)
                     for arm, rate in (("P", 1000.0), ("W", 500.0), ("X", 600.0))]
        library = "ab" * 32
        built_x = {"status": "built", "library_sha256": library}
        win_files = base / "win-files"
        win_dir = win_files / win_last / "windows-20261215T000000"
        win_dir.mkdir(parents=True)

        def win_result(cells: list[dict] | None = None, **change: object) -> str:
            return json.dumps({"schema": pm.SCHEMA, "record": {**win_record, **change},
                               "cells": win_cells if cells is None else cells})

        windows = read_perf_run("windows-x64", win_last)
        no_x = [c for c in win_cells if c["arm"] != "X"]
        (win_dir / "perf.json").write_text(win_result(no_x), encoding="utf-8")
        w_instrument, w_rows = windows("", win_files, "a" * 40)
        # Red when the board reads another figure than the run's W over P, or a run with no arm X gets rows of it.
        expect("a run of the matrix on Windows is read as its rows of W over P, with the instrument of its build",
               w_rows == ratio_rows(pm.readings(no_x, "P")) and w_rows[rate_key].state == RATIO
               and w_rows[rate_key].lo > 1.0 and not any(key.startswith(EXTERNAL_ROW) for key in w_rows)
               and w_instrument == run_instrument("windows-x64", win_record)
               and w_instrument != run_instrument("windows-x86", win_record), (w_instrument, w_rows.get(rate_key)))
        (win_dir / "perf.json").write_text(win_result(external=built_x), encoding="utf-8")
        _, x_rows = windows("", win_files, "a" * 40)
        x_key = f"{EXTERNAL_ROW}:{library[:12]}:{rate_key}"
        # Red when a run that measured arm X leaves no row of W over X, or names it by anything but its digest.
        expect("a run that measured arm X has W over X as rows of their own, named by the library's digest",
               x_rows[x_key] == ratio_rows(pm.readings(win_cells, "X", "arm X"))[rate_key]
               and x_rows[x_key].state == RATIO and x_rows[x_key].lo > 1.0
               and {k for k in x_rows if not k.startswith(EXTERNAL_ROW)} == set(w_rows)
               and len(x_rows) == 2 * len(w_rows), sorted(x_rows))
        expect("a run of no arm X has none of its rows, and one built with no digest of its library is unread",
               external_rows(win_record, win_cells) == {}
               and external_rows(dict(win_record, external=None), win_cells) == {}
               and unread(lambda: external_rows(dict(win_record, external={"status": "built"}), win_cells))
               and unread(lambda: external_rows(dict(win_record, external=dict(built_x, library_sha256="x")),
                                                win_cells)))

        def win_unread(**change: object) -> bool:
            (win_dir / "perf.json").write_text(win_result(**change), encoding="utf-8")
            return unread(lambda: windows("", win_files, "a" * 40))

        expect("a run of another tree, a tree with changes, another platform or width, traced, or no measured lane's "
               "is unread",
               win_unread(tree="b" * 40) and win_unread(tree_dirty=True) and win_unread(tree_dirty=None)
               and win_unread(platform="windows-x86") and win_unread(platform="linux") and win_unread(text_trace=True)
               and win_unread(host_quiet=None) and win_unread(sequential=None))
        (win_dir / "perf.json").write_text(win_result(), encoding="utf-8")
        (win_files / win_last / "windows-2").mkdir()
        (win_files / win_last / "windows-2" / "perf.json").write_text(win_result(), encoding="utf-8")
        expect("two results are not one run's", unread(lambda: windows("", win_files, "a" * 40)))
        win_log = base / "logs/win.log"
        win_log.write_text("x\n", encoding="utf-8")
        brought_win = Path(f"{win_log}.artifacts") / win_last / "windows-1"
        brought_win.mkdir(parents=True)
        (brought_win / "perf.json").write_text(win_result(no_x), encoding="utf-8")
        win_board = BOARDS["pico-windows-x64"]
        got_win = kept_run(store, win_board, "a" * 40, "w" * 40, win_log)
        # Red when the board reads another place than its command brings back, or keeps what it read elsewhere.
        expect("a Windows board reads its run where its command brings it back, and keeps it by tree",
               win_board.artifacts == (win_last,) and got_win.rows == w_rows
               and reading_of(json.loads((store / ("w" * 40) / "pico-windows-x64.json").read_text(encoding="utf-8")))
               == got_win, got_win.rows.keys())

        # A reading of a paired board.
        prepo, pjournal = base / "prepo", base / "preceipts" / JOURNAL
        git(base, "init", "-q", "-b", "main", str(prepo))
        for key, value in (("user.email", "t@example.com"), ("user.name", "t"), ("commit.gpgsign", "false"),
                           ("core.hooksPath", "/dev/null")):
            git(prepo, "config", key, value)
        for directory in ("deploy", "crates", "scripts"):
            (prepo / directory).mkdir()
        (prepo / REGISTER).write_text(render([]), encoding="utf-8")
        (prepo / "scripts/probe.c").write_text("one\n", encoding="utf-8")

        def plant(value: str, subject: str) -> str:
            (prepo / "crates/image").write_text(f"{value}\n{subject}\n", encoding="utf-8")
            git(prepo, "add", "crates/image", REGISTER, "scripts/probe.c")
            git(prepo, "commit", "-q", "-m", subject)
            return git(prepo, "rev-parse", "HEAD").strip()

        def pair_reader(log: str, files: Path, start: str, end: str) -> tuple:
            raise AssertionError("this test measures pairs by its own reader")

        paired_board = Board("p", RATIO, "s", None, ("scripts/probe.c",), sampled=True, pair=pair_reader)
        pairs_asked: list[tuple[str, str]] = []

        def measured_pair(board: Board, start: str, end: str) -> Pair:
            pairs_asked.append((start, end))
            values = [git(prepo, "show", f"{commit}:crates/image").splitlines()[0] for commit in (start, end)]
            if "None" in values:
                raise Unread("does not build")
            before_row, after_row, step_row = ends(float(values[0]), float(values[1]))
            return Pair(board.name, start, end, "i", {"r": before_row}, {"r": after_row}, {"r": step_row})

        def prun(**how: object) -> int:
            pairs_asked.clear()
            return read_main(prepo, pjournal, measured, dt.date(2026, 12, 11), table={"p": paired_board}, write=True,
                           **how)  # type: ignore[arg-type]

        def prows() -> list[tuple]:
            got_rows, _ = parse_register((prepo / REGISTER).read_text(encoding="utf-8"), {"p": paired_board})
            return [(r["landing"], round(r["before"], 6), round(r["after"], 6)) for r in got_rows or []]

        plant("1.0", "feat: the image")
        p_grew = plant("1.1", "feat: more")
        expect("a paired board reads the newest landing beside main before it, and owes what its step proves",
               prun(read_pair=measured_pair) == EXIT_OK
               and pairs_asked == [(git(prepo, "rev-parse", p_grew + "^").strip(), p_grew)]
               and prows() == [(p_grew, 1.0, round(1.1 * 0.995, 6))], (pairs_asked, prows()))
        p_same = plant("1.1", "fix: the same")
        p_worse = plant("1.4", "feat: slower")
        expect("the next run halves a worse pair by pairs to the landing that made it",
               prun(read_pair=measured_pair) == EXIT_OK
               and pairs_asked == [(p_grew, p_worse), (p_grew, p_same), (p_same, p_worse)]
               and prows()[-1] == (p_worse, 1.1, round(1.4 * 0.995, 6)), (pairs_asked, prows()))
        plant("1.4", "fix: again")
        expect("a paired board is not read by a run given no measure of pairs, and nothing is kept",
               prun() == EXIT_USAGE and pairs_asked == [])
        plant("None", "feat: broken")
        expect("a pair that could not be measured is said, and kept as unread",
               prun(read_pair=measured_pair) == EXIT_UNREAD and '"unread"' in pjournal.read_text(encoding="utf-8"))

    # What this tree declares is `--check`'s to judge, a leg of its own beside this one.
    expect("every board reads by a kind this module compares", all(b.kind in (COUNT, RATIO) for b in BOARDS.values()))
    # Red when a board whose command is declared stays unread, or one whose command is not is taken as read.
    windows_boards = [BOARDS[name] for name in ("pico-windows-x64", "pico-windows-x86")]
    gapped_windows = [replace(board, gap="no machine") for board in windows_boards]
    expect("a Windows board whose command is declared is read; one whose command is not is a finding unless it "
           "names its gap, and a gap beside a declared command is one too",
           all(command_findings(board, {board.command}) == [] and not board.gap for board in windows_boards)
           and all(len(command_findings(board, set())) == 1 and board.name in command_findings(board, set())[0]
                   for board in windows_boards)
           and all(command_findings(board, set()) == [] for board in gapped_windows)
           and all(len(command_findings(board, {board.command})) == 1 for board in gapped_windows)
           and command_findings(BOARDS["pico-linux"], set()) == [])
    expect("both Windows boards make the plans of their packages first, by a command this tree declares",
           all(board.first == WINDOWS_PLANS for board in windows_boards)
           and f"[commands.{WINDOWS_PLANS}]\n" in (ROOT / "bx.toml").read_text(encoding="utf-8")
           and not any(board.first for board in BOARDS.values() if board not in windows_boards))
    script = (ROOT / "scripts/pico-compare.sh").read_text(encoding="utf-8")
    declared = (ROOT / "bx.toml").read_text(encoding="utf-8")

    def table(header: str) -> str:
        start = declared.find(f"[{header}]\n")
        end = declared.find("\n[", start + 1)
        return declared[start:end] if start >= 0 else ""

    def block(command: str) -> str:
        return table(f"commands.{command}")

    expect("a sampled board's command runs on a measurement machine alone, a counted one on any machine",
           all(('only_on = ["measure"]' in block(board.command)) == board.sampled
               for board in BOARDS.values() if not board.gap and board.name != "mcu" and board.pair is None), [
               board.name for board in BOARDS.values() if not board.gap and board.pair is None
               and ('only_on = ["measure"]' in block(board.command)) != board.sampled])
    expect("what a board asks bx to bring back is what its command declares, and pico-compare.sh leaves its runs there",
           all(f'"{path}"' in block(board.command) for board in BOARDS.values() for path in board.artifacts)
           and "bench_keep_last" in script and all(f"last/{mode}" in declared for mode in ("perf", "opprofile", "fanin")))
    expect("a pair of counts leaves its run where its unit reads it, and needs the tools the counts' command names",
           COUNTS_LAST.removeprefix("target/") in script and "PICO_CMP_OPPROF_TRIALS" in script
           and f"needs = {json.dumps(COUNTS_NEEDS)}" in block("pico-opcount"), block("pico-opcount"))

    # Red when a Windows board's command runs on Linux, measures the other width, or leaves its runs elsewhere.
    expect("each Windows board's command runs on the Windows platform, measures the board's width and brings back "
           "the runs the board reads",
           all('platform = "windows"' in block(board.command)
               and f"--run-perf build/pico-perf-windows-{arch} --width {arch}\"" in block(board.command)
               and board.artifacts == (WINDOWS_RUNS.format(arch=arch),) and board.platform == "windows"
               for board, arch in zip(windows_boards, ("x64", "x86"))), [block(b.command) for b in windows_boards])

    units = PAIR_UNITS["perf-pair"]
    expect("the pair's one unit runs on a measurement machine alone, over the two builds, and brings back its run",
           len(units) == 1 and units[0]["name"] == BOARDS["pico-linux"].name and units[0]["only_on"] == ["measure"]
           and units[0]["cache"] is False and units[0]["artifacts"] == [PERF_PAIR_LAST]
           and units[0]["argv"][:6] == ["bash", "scripts/pico-compare.sh", "perf-pair", "products/perf-base",
                                        "products/perf-head", "sequential"]
           and 'perf-pair) perf_pair "$@" ;;' in script and "bench_keep_last perf-pair" in script, units)
    pair_set = table("checks.perf-pair")
    expect("bx.toml's pair set prints its units and uses two builds, each an action of a commit that makes the "
           "products the unit reads",
           '"--pair-units", "perf-pair"' in pair_set and 'uses = ["perf-base-arms", "perf-head-arms"]' in pair_set
           and all(f'products = ["{path}"]' in table(f"actions.{name}") and 'git = "self"' in table(f"actions.{name}")
                   and f"perf-{side}arms products/{source}-src products/perf-{side or 'head-'}".replace("head-head", "head")
                   for name, path, side, source in (("perf-base-arms", "products/perf-base", "base-", "base"),
                                                    ("perf-head-arms", "products/perf-head", "", "head")))
           and (ROOT / "deploy/perf-pair.commit").is_file(), pair_set)
    engine_units = PAIR_UNITS["router-engines"]
    engine_set = table("checks.router-engines")
    expect("the router's engine pair is one unit on a quiet measurement machine over the arms of two commits, "
           "and no board reads it, so it runs only when a call asks for it",
           len(engine_units) == 1 and engine_units[0]["only_on"] == ["measure"]
           and engine_units[0]["capabilities"] == ["quiet-measurement"] and engine_units[0]["cache"] is False
           and engine_units[0]["artifacts"] == [ROUTER_ENGINES_RUN]
           and engine_units[0]["argv"][2:7] == ["scripts/host-bench/ap_matrix.py", "run", "--router-engines",
                                                "--engine-arms", "U=products/router-tokio,W=products/router-coop"]
           and '"--pair-units", "router-engines"' in engine_set
           and 'uses = ["router-arm-tokio", "router-arm-coop"]' in engine_set
           and all('git = "self"' in table(f"actions.router-arm-{arm}")
                   and f'commit_field = "{arm}"' in table(f"actions.router-arm-{arm}")
                   and f'products = ["products/router-{arm}"]' in table(f"actions.router-arm-{arm}")
                   and f"engine-arm products/{arm}-src products/router-{arm}" in table(f"actions.router-arm-{arm}")
                   for arm in ("tokio", "coop"))
           and all(board.command != "router-engines" for board in BOARDS.values())
           and (ROOT / "deploy/router-engines.json").is_file(), engine_set)

    if failures:
        print(f"perf-landings selftest: {len(failures)} of {arms} arm(s) FAILED", file=sys.stderr)
        return 1
    print(f"perf-landings selftest: {arms} arm(s) OK")
    return 0


# -- main ----------------------------------------------------------------------------------------------------


def cmd_keep(board: str, commit: str, log: Path) -> int:
    """A run of a board's command made by hand (`bx --command <command>`, which names its full log): kept with its
    files and read, so a later reading finds it by tree."""
    if BOARDS[board].read is None:
        print(f"perf-landings: --keep refused: {board} reads no run of one commit", file=sys.stderr)
        return EXIT_USAGE
    try:
        sha = git(ROOT, "rev-parse", "--verify", f"{commit}^{{commit}}").strip()
        tree = git(ROOT, "rev-parse", f"{sha}^{{tree}}").strip()
        got = kept_run(receipts(), BOARDS[board], sha, tree, log)
    except (Unread, ValueError, OSError) as why:
        print(f"perf-landings: --keep refused: {why}", file=sys.stderr)
        return EXIT_UNREAD
    print(f"perf-landings: kept {board} at {sha[:12]}: {len(got.rows)} row(s), instrument {got.instrument}, "
          f"under {receipts() / tree}")
    return EXIT_OK


def cmd_boards() -> int:
    for board in BOARDS.values():
        state = f"NOT READ: {board.gap}" if board.gap else "read"
        machine = (f"a {board.platform} measurement machine (${HOST_VARIABLES[board.platform]})" if board.sampled
                   else "any machine")
        if board.judged_after:
            print(f"{board.name}: {board.kind}, judged after each landing, beside main before it, by bx --checks "
                  f"{board.command} on {machine}")
        elif board.pair is not None:
            print(f"{board.name}: {board.kind}, a landing beside main before it, bx --checks {board.command} on a "
                  f"measurement machine; {state}")
        else:
            print(f"{board.name}: {board.kind}, bx --command {board.command} on {machine}; {state}")
        print(f"  instrument: {', '.join(board.instrument)}")
    return EXIT_OK


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--boards", action="store_true")
    mode.add_argument("--keep", nargs=3, metavar=("BOARD", "COMMIT", "LOG"))
    mode.add_argument("--pair-units", metavar="SET")
    mode.add_argument("--count-plan", action="store_true")
    mode.add_argument("--count-unit", choices=COUNT_UNITS)
    parser.add_argument("--board", action="append", choices=sorted(BOARDS))
    parser.add_argument("--since")
    parser.add_argument("--at", default="HEAD")
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.check:
        found = check(ROOT)
        for line in found:
            print(f"perf-landings check: FAIL {line}", file=sys.stderr)
        print(f"perf-landings check: {'FAIL' if found else 'OK'} ({len(BOARDS)} boards)")
        return 1 if found else 0
    if args.boards:
        return cmd_boards()
    if args.pair_units is not None:
        if args.pair_units not in PAIR_UNITS:
            print(f"perf-landings: no paired check set {args.pair_units} ({', '.join(sorted(PAIR_UNITS))})",
                  file=sys.stderr)
            return EXIT_USAGE
        for unit in PAIR_UNITS[args.pair_units]:
            print(json.dumps(unit, sort_keys=True))
        return EXIT_OK
    if args.keep:
        if args.keep[0] not in BOARDS:
            print(f"perf-landings: no board {args.keep[0]} (--boards lists them)", file=sys.stderr)
            return EXIT_USAGE
        return cmd_keep(args.keep[0], args.keep[1], Path(args.keep[2]))
    if args.count_plan:
        return print_count_plan(ROOT, dict(os.environ))
    if args.count_unit is not None:
        if args.since is None:
            parser.error("--count-unit goes with --since, the commit its pair begins at")
        return cmd_count_unit(ROOT, args.count_unit, args.since, count_pair)
    store = receipts()
    driver = git(ROOT, "rev-parse", "--verify", f"{args.at}^{{commit}}").strip()
    return read_main(ROOT, store / JOURNAL, measure(ROOT, store), dt.date.today(), boards=args.board,
                   since=args.since, at=args.at, write=args.write, read_pair=measure_pair(ROOT, store, driver))


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
