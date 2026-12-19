#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the performance of main read after each landing, on every board,
and what a landing made worse written under its name.

    perf_landings.py [--board NAME]... [--since COMMIT] [--land | [--at COMMIT] [--write]]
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

A board whose run cannot yet be made by bx says why (its gap) and is not read.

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

## The sheriff

`--land` commits the register alone and lands it as an item (scripts/land.sh) when a row changes, and
waits for the item's end. What was read last is `landings.jsonl` beside the readings
(`$WZ_PERF_RECEIPTS`). `--write` writes the register in the checkout for a session to commit; with neither,
a run says what it would write and keeps nothing. `--at` reads main at COMMIT. The first run reads the
newest landing against main before it; `--since` reads from the landing that brought COMMIT. A commit is
measured in `$WZ_PERF_BASE_WT` (made once: `bx-wt new perf-base`), moved to it under a lock, with
`bx --command`. A sampled board's command goes to a measurement machine alone (`only_on` in bx.toml), of the
platform its command runs on; `$WZ_PERF_HOST` chooses among the Linux ones and `$WZ_PERF_WINDOWS_HOST` among the
Windows ones (HOST_VARIABLES, with its reason in `$BX_HOST_REASON`), and with neither bx places the run on any.

Exit status: 0 read, or nothing to read; 1 the queue returned the item; 2 the checkout or the register
cannot be used; 3 a board's newest landing could not be measured.
"""

from __future__ import annotations

import argparse
import datetime as dt
import contextlib
import fcntl
import hashlib
import json
import math
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
from collections.abc import Callable, Iterator
from dataclasses import dataclass, replace
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host-bench"))

import kit_compare  # noqa: E402
import opcount_agree  # noqa: E402
import perf_matrix as pm  # noqa: E402
import red_life  # noqa: E402
from git_tree import FIXTURE_COMMIT_ENV  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
REGISTER = "deploy/perf_landings.json"
#: The branch a reading's change of the register is committed on, before the commit it is read at
#: (red_life.land_change): deploy/perf-sheriff/run.sh deletes those that landed.
SHERIFF_BRANCH = "perf-sheriff"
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
SWAP_TABLE = "wz-engine-swap-perf/2"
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
    "scripts/lib/wz_config.py",
)
#: How many landings a run looks back over.
DEPTH = 400
COUNT, RATIO = "count", "ratio"
LOST = "wz-lost"
WORSE, BETTER, SAME, UNKNOWN = "worse", "better", "same", "unknown"
EXIT_OK, EXIT_RETURNED, EXIT_USAGE, EXIT_UNREAD = 0, 1, 2, 3
LAND_SUBJECT = "chore(perf): Write what main's landings owe in time and Ir"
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
    `command` is then the check set whose one unit measures a commit beside the one before it (module doc, The
    paired boards), and that unit's plan line says what comes back."""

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


def digest(fields: dict[str, object]) -> str:
    return hashlib.sha256(json.dumps(fields, sort_keys=True).encode()).hexdigest()[:16]


# -- the readers ---------------------------------------------------------------------------------------------


def read_opcount(log: str, files: Path, commit: str) -> tuple[str, dict[str, Row]]:
    """pico-opcount: the run's record.txt and per-op.tsv, which bx brings back under
    target/pico-compare/opcount-last/<host>/ with the rest of the run's files; the one of `commit`. A row is arm W's instructions per
    operation of an operation and a role (`<op>/<role>`), and arm P's beside it as `ref/<op>/<role>`, so a
    move of the reference is seen apart. The instrument is what opcount_agree.py names a count's
    instrument and its settings, less the tree and wz's engine, which the tree decides."""
    runs = []
    for record in sorted((files / "target/pico-compare/opcount-last").glob("*/record.txt")):
        run = opcount_agree.read_run(record.parent)
        if run.record.get("tree") == commit:
            runs.append(run)
    if len(runs) != 1:
        raise Unread(f"{len(runs)} opcount run(s) of {commit[:12]} under target/pico-compare/opcount-last")
    run = runs[0]
    said = {key: value for key, value in run.record.items()
            if (key in opcount_agree.INSTRUMENT or key in opcount_agree.SETTINGS
                or key.startswith(opcount_agree.SETTING_PREFIXES)) and key not in ("tree", "wz", "rustc")}
    rows: dict[str, Row] = {}
    for (op, role, arm, figure), value in run.cells.items():
        key = f"{op}/{role}" if arm == "W" else f"ref/{op}/{role}"
        if figure == "net":
            rows[f"{key}/net"] = Row(COUNT, value, value, value)
            continue
        rows[key] = Row(COUNT, value, value, value)
        # The op role's net is the summary's: its line less the paced loop's (`none`), which every paced
        # operation carries; declare-recv runs no loop, so its net is its line.
        loop = run.cells.get(("none", role, arm, "per"))
        if role == "op" and op == "declare-recv":
            rows[f"{key}/net"] = Row(COUNT, value, value, value)
        elif role == "op" and op != "none" and loop is not None:
            rows[f"{key}/net"] = Row(COUNT, value - loop, value - loop, value - loop)
    return digest(said), rows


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


def read_swap(log: str, files: Path, commit: str) -> tuple[str, dict[str, Row]]:
    """An engine swap's cells as its run printed them (`engine_swap_perf_gate.py --cells-of-run`, or the router's
    engine_swap.json): each `<swap>/<cell>` the cost of the cooperative engine over the tokio engine, a figure better
    higher read as tokio over coop, so below 1 is the cooperative engine ahead. A cell the run could not read has its
    reason."""
    doc = json_in_log(log, lambda d: isinstance(d.get("swaps"), dict) and "run" in d)
    rows: dict[str, Row] = {}
    for swap, cells in doc["swaps"].items():
        for cell, got in cells.items():
            interval = got.get("interval")
            if got.get("ratio") is None or not interval:
                rows[f"{swap}/{cell}"] = Row("too-few", why="the run read no interval")
                continue
            lo, hi, point = float(interval[0]), float(interval[1]), float(got["ratio"])
            if got.get("better") == "higher":
                lo, hi, point = 1 / hi, 1 / lo, 1 / point
            rows[f"{swap}/{cell}"] = Row(RATIO, point, lo, hi)
    for cell, why in (doc.get("not_measured") or {}).items():
        rows.setdefault(f"not-measured/{cell}", Row("too-few", why=str(why)))
    return digest({"kind": "engine-swap"}), rows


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

#: The table the engine swaps' gate judges each swap's cells by, which holds their targets.
ENGINE_SWAP_GOALS = "deploy/engine_swap_perf.json"
BOARDS: dict[str, Board] = {board.name: board for board in (
    Board("pico-ir", COUNT, "pico-opcount", read_opcount,
          ("scripts/host-bench/op_probe.c", "scripts/host-bench/get_relay.c", "scripts/host-bench/op_stages.py",
           "scripts/host-bench/op_stages.tsv", "scripts/host-bench/opcount_agree.py", "scripts/pico-compare.sh"),
          sampled=False, artifacts=("target/pico-compare/opcount-last", "target/pico-compare/last/opprofile")),
    Board("pico-linux", RATIO, "perf-pair", None, PERF_MATRIX_INSTRUMENT, sampled=True, timeout="8h",
          pair=read_perf_pair("linux"), goals="deploy/pico_perf_ceiling.json"),
    Board("pico-windows-x64", RATIO, "pico-perf-windows-x64",
          read_perf_run("windows-x64", WINDOWS_RUNS.format(arch="x64")), WINDOWS_PERF_INSTRUMENT, sampled=True, artifacts=(WINDOWS_RUNS.format(arch="x64"),), timeout="8h",
          goals="deploy/pico_perf_ceiling_windows.json", platform="windows", built_from=WINDOWS_BUILT_FROM),
    Board("pico-windows-x86", RATIO, "pico-perf-windows-x86",
          read_perf_run("windows-x86", WINDOWS_RUNS.format(arch="x86")), WINDOWS_PERF_INSTRUMENT, sampled=True, artifacts=(WINDOWS_RUNS.format(arch="x86"),), timeout="8h",
          goals="deploy/pico_perf_ceiling_windows_x86.json", platform="windows", built_from=WINDOWS_BUILT_FROM),
    Board("mcu", RATIO, "mcu-speed", read_mcu,
          ("scripts/mcu-speed.sh", "scripts/host-bench/mcu_speed.py", "scripts/host-bench/perf_probe.c",
           "deploy/zephyr-mcu-speed/", "deploy/zephyr-patches/", "scripts/lib/kit_compare.py"),
          sampled=False, artifacts=("target/mcu-speed/runs", "target/mcu-speed/last-run"),
          goals="deploy/pico_perf_ceiling_mcu.json"),
    Board("ap", RATIO, "ap-matrix", read_ap, AP_INSTRUMENT, sampled=True, goals="deploy/ap_superiority.json"),
    Board("c", RATIO, "pico-parity-c", read_parity,
          ("scripts/pico-compare.sh", "scripts/host-bench/parity.py", "scripts/host-bench/rtt_clock.c",
           "scripts/lib/kit_compare.py"), sampled=True, timeout="12h", artifacts=(PARITY_C_LAST,)),
    Board("rust-engines", RATIO, "fanin-engines", read_swap,
          ("scripts/pico-compare.sh", "scripts/host-bench/fanin.py", "scripts/lib/engine_swap_perf_gate.py",
           "scripts/lib/kit_compare.py"), sampled=True, artifacts=(FANIN_LAST,), goals=ENGINE_SWAP_GOALS),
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


git = red_life.git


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
        raise Unread(f"{board.name} is a paired board, whose runs are of two commits")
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
                          stated=board.platform != "linux")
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


def run_in_base(root: Path, store: Path, commit: str, argv: list[str], what: str, stated: bool = False) -> Path:
    """The bx log of `argv` run in the base worktree moved to `commit`, under that worktree's lock; where `stated`, a
    run on a machine that gets no .git, told the tree (`stated_source`)."""
    wt = base_worktree(root)
    if not wt.is_dir():
        raise Unread(f"no base worktree at {wt} (make it once: bx-wt new perf-base)")
    store.mkdir(parents=True, exist_ok=True)
    with (store / f"base.{wt.name}.lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        git(wt, "checkout", "-q", "--detach", commit)
        subprocess.run(["bx-wt", "submodules", str(wt)], cwd=root, check=True, capture_output=True)
        told = {"WZ_BUILD_SOURCE": stated_source(wt)} if stated else {}
        done = subprocess.run(argv, cwd=wt, check=False, capture_output=True, text=True,
                              env={**os.environ, "BX_CLASS": "background", **told})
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
    sheriff's run is measured with one instrument), kept (`kept_pair`)."""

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


# -- the sheriff ---------------------------------------------------------------------------------------------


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


def land_message(before: list[dict], after: list[dict]) -> str:
    """The message of the sheriff's item: the rows it adds and the rows that went, a function of the change."""
    def marks(rows: list[dict]) -> set[tuple[str, str, str]]:
        return {(r["board"], r["row"], r["landing"]) for r in rows}

    added, gone = marks(after) - marks(before), marks(before) - marks(after)
    bullets = []
    if added:
        landings = sorted({landing[:10] for _, _, landing in added})
        more = f" and {len(landings) - 3} more" if len(landings) > 3 else ""
        bullets.append(f"- {len(added)} row(s) worse at {', '.join(landings[:3])}{more}")
    if gone:
        bullets.append(f"- {len(gone)} row(s) read better again")
    return LAND_SUBJECT + "\n\n" + "\n".join(bullets or ["- the rows as read again"]) + "\n"


def sheriff(root: Path, journal: Path, read: Measure, today: dt.date, boards: list[str] | None = None,
            since: str | None = None, at: str = "HEAD", write: bool = False,
            submit: Callable[[Path, str], int] | None = None, table: dict[str, Board] | None = None,
            read_pair: MeasurePair | None = None) -> int:
    """One run (module doc) on the checkout `root`, of main at `at`, over `boards` (all when None), the paired ones
    by `read_pair`: the rows landed by `submit`, or written in the checkout (`write`), or said."""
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
        if board.gap:
            print(f"perf-landings: {name}: not read: {board.gap}")
            continue
        got = read_board(root, board, chain, journal, read, owed, today, since, read_pair)
        owed = got.owed
        rc = max(rc, got.rc)
        if got.entry is not None:
            entries.append(got.entry)
    for row in owed:
        if row not in was and "accepted" not in row:
            print(f"perf-landings: OWED {owed_line(row)}")
    if submit is None and not write:
        print("perf-landings: read alone (--land lands the rows, --write writes them)")
        return rc
    after = render(owed)
    if after != text and submit is None:
        path.write_text(after, encoding="utf-8")
        print(f"perf-landings: {REGISTER} written")
    elif after != text:
        landed, why = red_life.land_change(root, REGISTER, SHERIFF_BRANCH, after, land_message(was, owed), submit)
        print(f"perf-landings: {why}")
        if landed != 0:
            return landed if landed == EXIT_USAGE else EXIT_RETURNED
    for entry in entries:
        keep(journal, entry)
    return rc


def bx_commands(text: str) -> set[str]:
    return set(re.findall(r"^\[commands\.([A-Za-z0-9_-]+)\]\s*$", text, re.M))


def bx_checks(text: str) -> set[str]:
    return set(re.findall(r"^\[checks\.([A-Za-z0-9_-]+)\]\s*$", text, re.M))


def command_findings(board: Board, declared: set[str]) -> list[str]:
    """What is wrong with a board of one commit's run beside the commands bx.toml `declared`: it is read when its
    command is declared, and one whose command is not is a finding unless it names its gap, why bx cannot run it yet;
    one that names its gap while its command is declared is a finding too, since the gap would keep it unread."""
    if board.pair is not None:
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
    (`parse_goals`), and every row of a board's own table that falls short of a WIN names an owner of
    `owners_of` (`owner_findings`)."""
    _, found = parse_register((root / REGISTER).read_text(encoding="utf-8"))
    text = (root / "bx.toml").read_text(encoding="utf-8")
    declared, sets = bx_commands(text), bx_checks(text)
    try:
        owners = owners_of(root)
    except (OSError, ValueError) as why:
        return [*found, f"the owners cannot be read ({SIZE_REGISTER}, {STORE}): {why}"]
    _, said = parse_goals((root / GOALS).read_text(encoding="utf-8"), owners)
    found += [f"{GOALS}: {line}" for line in said]
    for name in sorted({board.goals for board in BOARDS.values()} - {GOALS}):
        if (root / name).is_file():
            found += owner_findings(name, (root / name).read_text(encoding="utf-8"), owners)
    for board in BOARDS.values():
        if not (root / board.goals).is_file():
            found.append(f"{board.name}: its goals {board.goals} are not in the tree")
        if (board.read is None) == (board.pair is None):
            found.append(f"{board.name}: a board reads one commit's run or a pair's, not both or neither")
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
    """Inside it every commit, a fixture's and the one `red_life.land_change` makes for it, carries
    FIXTURE_COMMIT_ENV's identity and date: a commit id hashes both, and the selftest prints the ids it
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

    message = land_message([first], [{**first, "landing": "f" * 40}, other])
    expect("the item says what its rows add, in lines a commit may hold",
           message.splitlines()[0] == LAND_SUBJECT and "2 row(s) worse at ffffffffff" in message
           and "1 row(s) read better again" in message
           and all(len(line.encode()) <= 72 for line in message.splitlines()), message)
    many = land_message([], [{**first, "landing": f"{n}" * 40} for n in range(1, 9)])
    expect("an item of many rows keeps to a commit's lines",
           all(len(line.encode()) <= 72 for line in many.splitlines()) and "and 5 more" in many, many)

    with tempfile.TemporaryDirectory() as tmp, fixture_commits():
        base = Path(tmp)

        # pico-ir: the run of the commit, among the runs bx brought back.
        files = base / "files"
        record = ("tree={tree}\nhost=h\nkernel=k\nvalgrind=valgrind-3.22.0\nvalgrind_cpuid=avx2\nglibc=glibc 2.39\n"
                  "cc=cc 13\nrustc=rustc 1.90\nops=put size=8 seconds=20 guard_ms=1000\ntransport=tcp\n"
                  "separate_threads=0\nget_link=relay\ncounts put=1000 3000\nwz=coop\nsha256 a=1\n")
        for host, tree in (("h1", "a" * 40), ("h2", "b" * 40)):
            run = files / "target/pico-compare/opcount-last" / host
            run.mkdir(parents=True)
            (run / "record.txt").write_text(record.format(tree=tree), encoding="utf-8")
            (run / "per-op.tsv").write_text("put\tP\top\t2389.0\t-\nput\tW\top\t2506.0\t-\nget\tW\tpeer\t9.0\t4.0\n"
                                            "none\tW\top\t100.0\t-\nnone\tP\top\t90.0\t-\n"
                                            "declare-recv\tW\top\t50.0\t-\n", encoding="utf-8")
        instrument, rows = read_opcount("", files, "a" * 40)
        expect("an opcount run is read as W's count of each operation and role, P's apart, and each one's net: the "
               "peer's own, the op role's less the paced loop, declare-recv's its line",
               rows == {"put/op": count(2506.0), "ref/put/op": count(2389.0), "get/peer": count(9.0),
                        "get/peer/net": count(4.0), "none/op": count(100.0), "ref/none/op": count(90.0),
                        "put/op/net": count(2406.0), "ref/put/op/net": count(2299.0),
                        "declare-recv/op": count(50.0), "declare-recv/op/net": count(50.0)}, rows)
        other_instrument, _ = read_opcount("", files, "b" * 40)
        expect("the tree is no part of the instrument", other_instrument == instrument)
        (files / "target/pico-compare/opcount-last/h2/record.txt").write_text(
            record.format(tree="b" * 40).replace("3.22.0", "3.23.0"), encoding="utf-8")
        expect("valgrind is", read_opcount("", files, "b" * 40)[0] != instrument)
        try:
            read_opcount("", files, "c" * 40)
            missing = False
        except Unread:
            missing = True
        expect("a commit no run is of is unread", missing)

        def unread(call: Callable[[], object]) -> bool:
            try:
                call()
            except Unread:
                return True
            return False

        # A reading a run printed whole into its log.
        printed = 'noise {"x": 1}\n{\n "run": "r",\n "swaps": {"s": {"thr": {"ratio": 1.25, "interval": [1.1, 1.4], ' \
                  '"better": "higher"}, "lat": {"ratio": 0.8, "interval": [0.7, 0.9], "better": "lower"}, ' \
                  '"gone": {"ratio": null, "interval": null, "better": "lower"}}},\n "not_measured": {"n": "few"}\n}\nend\n'
        _, swapped = read_swap(printed, files, "a" * 40)
        expect("an engine swap's cells are read as the cooperative engine's cost, a rate turned over",
               swapped["s/lat"] == Row(RATIO, 0.8, 0.7, 0.9)
               and abs(swapped["s/thr"].point - 0.8) < 1e-9 and abs(swapped["s/thr"].lo - 1 / 1.4) < 1e-9
               and abs(swapped["s/thr"].hi - 1 / 1.1) < 1e-9
               and swapped["s/gone"].state == "too-few" and swapped["not-measured/n"].state == "too-few", swapped)
        expect("a log with no reading of the board is unread",
               unread(lambda: read_swap('{"run": "r"}\n', files, "a" * 40)))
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
        gboards = {"r": Board("r", RATIO, "c", read_swap, (), sampled=True),
                   "n": Board("n", COUNT, "c", read_swap, (), sampled=False),
                   "t": Board("t", RATIO, "c", read_swap, (), sampled=True, goals="deploy/table.json")}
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
        brought = base / "logs/run.log.artifacts/target/pico-compare/opcount-last/h1"
        brought.mkdir(parents=True)
        log.write_text("BX_REMOTE_ARTIFACTS files=3\n", encoding="utf-8")
        for name in ("record.txt", "per-op.tsv"):
            shutil.copy2(files / "target/pico-compare/opcount-last/h1" / name, brought / name)
        (brought / "put-W-3000.callgrind").write_text("events: Ir\n", encoding="utf-8")
        store = base / "store"
        got = kept_run(store, BOARDS["pico-ir"], "a" * 40, "t" * 40, log)
        kept_files = store / ("t" * 40) / "pico-ir.files"
        expect("a kept run holds its log, every file bx brought back, and its reading",
               (kept_files / "run.log").is_file()
               and (kept_files / "target/pico-compare/opcount-last/h1/put-W-3000.callgrind").is_file()
               and reading_of(json.loads((store / ("t" * 40) / "pico-ir.json").read_text(encoding="utf-8"))) == got
               and got.rows["put/op"] == count(2506.0))
        expect("a log not on this machine is unread",
               unread(lambda: kept_run(store, BOARDS["pico-ir"], "a" * 40, "t" * 40, base / "none.log")))
        expect("the log a bx run names is its last", log_of_run("x\nfull log: /a\nfull log: /b c\n") == Path("/b"))
        os.environ.pop("WZ_PERF_HOST", None)
        argv = bx_argv(BOARDS["pico-ir"])
        expect("a board's run asks bx for what it leaves, and its command by name",
               argv[-2:] == ["--command", "pico-opcount"]
               and argv.count("--artifact") == 2 and "target/pico-compare/last/opprofile" in argv
               and "--host" not in argv, argv)
        os.environ["WZ_PERF_HOST"] = "m"
        expect("a sampled board goes to the machine named, a count to any",
               bx_argv(BOARDS["ap"])[3:5] == ["--host", "m"] and "--host" not in bx_argv(BOARDS["pico-ir"]))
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

        # The sheriff, on a repository whose landings move one count.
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
            raise AssertionError("the sheriff's test measures by its own reader")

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

        answers: list[int] = []
        submitted: list[str] = []

        def submit(_root: Path, commit: str) -> int:
            submitted.append(commit)
            rc = answers.pop(0) if answers else 0
            g("checkout", "-q", "main")
            if rc == 0:
                g("merge", "-q", "--no-ff", "-m", "Merge the item", commit)
            return rc

        def run(**how) -> int:
            asked.clear()
            return sheriff(repo, journal, measured, dt.date(2026, 12, 11), table=table, **how)

        def rows() -> list[tuple]:
            got_rows, _ = parse_register((repo / REGISTER).read_text(encoding="utf-8"), table)
            return [(r["landing"], r.get("before"), r.get("after"), r["subject"]) for r in got_rows or []]

        landing("1000", "feat: the image")
        grew = landing("1100", "feat: more")
        expect("a fixture's commit is dated and signed by FIXTURE_COMMIT_ENV, so its id is the same every run",
               g("log", "-1", "--format=%at %ct %an %cn", grew) == "0 0 fixture fixture",
               g("log", "-1", "--format=%at %ct %an %cn", grew))
        expect("a run that lands nothing reads the newest landing against main before it, and keeps nothing",
               run() == EXIT_OK and rows() == [] and not submitted and not journal.exists()
               and asked == [grew, g("rev-parse", grew + "^")], asked)
        expect("the first run that lands lands its row, the register alone",
               run(submit=submit) == EXIT_OK and rows() == [(grew, 1000.0, 1100.0, "feat: more")]
               and len(submitted) == 1 and g("show", "--name-only", "--format=", submitted[0]).split() == [REGISTER],
               rows())
        expect("its own landing is not read, nor a board with a gap",
               run(submit=submit) == EXIT_OK and asked == [] and len(submitted) == 1, asked)
        landing("0", "docs: nothing read", path="deploy/other")
        expect("nor a landing that changes nothing a board reads", run(submit=submit) == EXIT_OK and asked == [])
        landing("1101", "fix: within the tolerance")
        twice = landing("1200", "feat: twice")
        landing("1200", "docs: beside", path="deploy/other")
        answers.append(1)
        expect("an item the queue returned is no reading",
               run(submit=submit) == EXIT_RETURNED and rows() == [(grew, 1000.0, 1100.0, "feat: more")], rows())
        expect("and is made again, the worsening found among the landings between",
               run(submit=submit) == EXIT_OK
               and rows() == [(grew, 1000.0, 1100.0, "feat: more"), (twice, 1101.0, 1200.0, "feat: twice")], rows())
        landing("1050", "fix: most of it")
        expect("a better reading takes off the top",
               run(submit=submit) == EXIT_OK
               and rows() == [(grew, 1000.0, 1050.0, "feat: more")], rows())
        (repo / "scripts/probe.c").write_text("two\n", encoding="utf-8")
        anew = landing("5000", "build: another probe")
        expect("a landing that changes the instrument begins the board anew and owes nothing",
               run(submit=submit) == EXIT_OK and asked == [anew] and rows() == [(grew, 1000.0, 1050.0, "feat: more")],
               (asked, rows()))
        later = landing("5100", "feat: on the new probe")
        expect("the next landing is read against the reading the instrument began with",
               run(submit=submit) == EXIT_OK and asked == [later]
               and rows()[-1] == (later, 5000.0, 5100.0, "feat: on the new probe"), (asked, rows()))
        broken = landing("None", "feat: broken")
        expect("a landing that does not build is said once",
               run(submit=submit) == EXIT_UNREAD and run(submit=submit) == EXIT_OK and asked == [], asked)
        fixed = landing("5300", "fix: builds, more")
        expect("the next one is read, and a span over one that could not be read is not named one landing's",
               run(submit=submit) == EXIT_OK and broken in asked
               and [r[:3] for r in rows()][-1] == (fixed, 5100.0, 5300.0), (asked, rows()))
        text = (repo / REGISTER).read_text(encoding="utf-8")
        expect("the register says the span", '"since"' in text, text)
        kept, landed = journal.read_text(encoding="utf-8"), len(submitted)
        expect("main is read at a commit, the register written in the checkout and not landed",
               run(since=twice, at=twice, write=True) == EXIT_OK and g("status", "--porcelain") == f"M {REGISTER}"
               and len(submitted) == landed and twice in [r[0] for r in rows()], (g("status", "--porcelain"), rows()))
        g("checkout", "-q", "--", REGISTER)
        journal.write_text(kept, encoding="utf-8")
        (repo / "crates/dirty").write_text("x\n", encoding="utf-8")
        g("add", "crates/dirty")
        landing("6000", "feat: worse again")
        (repo / "crates/stray").write_text("x\n", encoding="utf-8")
        expect("a checkout that is not clean lands nothing", run(submit=submit) == EXIT_USAGE)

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
        expect("a paired board is kept by the sheriff alone, and a board of one commit is no pair",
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

        # The sheriff over a paired board.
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
            raise AssertionError("the sheriff's test measures pairs by its own reader")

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
            return sheriff(prepo, pjournal, measured, dt.date(2026, 12, 11), table={"p": paired_board}, write=True,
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

    found_here = check(ROOT)
    expect("the committed register reads, every board's command is declared or its gap named, and every "
           "instrument is in the tree", found_here == [], found_here)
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
    sheriff_files = ROOT / "deploy/perf-sheriff"
    run_sh = (sheriff_files / "run.sh").read_text(encoding="utf-8")
    service = (sheriff_files / "wz-perf-sheriff.service").read_text(encoding="utf-8")
    install = (sheriff_files / "install.sh").read_text(encoding="utf-8")
    expect("the sheriff's timer runs one reading of --land on main in a clone of its own, cleans the branches "
           "its landings make, and is installed with both its units",
           "exec python3 -I scripts/lib/perf_landings.py --land" in run_sh
           and "git switch -q --detach origin/main" in run_sh and f"'refs/heads/{SHERIFF_BRANCH}-*'" in run_sh
           and "Type=oneshot" in service
           and "ExecStart=/usr/bin/env bash ${WZ_PERF_SHERIFF_CLONE}/deploy/perf-sheriff/run.sh" in service
           and "EnvironmentFile=%E/wz-perf-sheriff/env" in service and 'envdir="$config/wz-perf-sheriff"' in install
           and '"$here/wz-perf-sheriff.service" "$here/wz-perf-sheriff.timer"' in install)

    if failures:
        print(f"perf-landings selftest: {len(failures)} of {arms} arm(s) FAILED", file=sys.stderr)
        return 1
    print(f"perf-landings selftest: {arms} arm(s) OK")
    return 0


# -- main ----------------------------------------------------------------------------------------------------


def cmd_keep(board: str, commit: str, log: Path) -> int:
    """A run of a board's command made by hand (`bx --command <command>`, which names its full log): kept with its
    files and read, so a later reading finds it by tree."""
    if BOARDS[board].pair is not None:
        print(f"perf-landings: --keep refused: {board} is a paired board, whose runs the sheriff keeps by their two "
              "commits", file=sys.stderr)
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
        if board.pair is not None:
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
    mode.add_argument("--land", action="store_true")
    mode.add_argument("--pair-units", metavar="SET")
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
    if args.land and (args.write or args.at != "HEAD"):
        print("perf-landings: --land reads the checkout's main and lands; --write and --at are for a session",
              file=sys.stderr)
        return EXIT_USAGE
    store = receipts()
    driver = git(ROOT, "rev-parse", "--verify", f"{args.at}^{{commit}}").strip()
    return sheriff(ROOT, store / JOURNAL, measure(ROOT, store), dt.date.today(), boards=args.board,
                   since=args.since, at=args.at, write=args.write,
                   submit=red_life.submit_item if args.land else None, read_pair=measure_pair(ROOT, store, driver))


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
