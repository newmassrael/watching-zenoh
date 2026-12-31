#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a test leg is judged by the names its harness lists, and a
layer's tests may only go away by a row that says why.

## The defect

A leg of `scripts/run-ci.sh` asserted a number its author wrote: `_runci_guarded_test C1ay 395
cargo test ...` passed when libtest printed `395 passed`. A test added under the filter turned
the leg red until someone counted again (2026-12-08: twenty in C1ay, six in C1cb, one in C1i in
one repair), and four gates (`count_guard_lint`, `guarded_count_gate`,
`guarded_count_lattice_gate`, `guarded_count_shell`) existed only to find a stale number before
its lane did. The number was never the fact a leg needs: a leg needs every test its command
selects to run and pass, at least one of them, and none to vanish without a reason.

## The verdict of a leg, and what a layer ran

Both run inside a lane and are `scripts/lib/test_legs.py`'s, which names none of the records, so
that no lane's digest moves when they do: a leg passes when the names its command ran are the
names its listing gives, all passed and at least one; a layer, when it ends, prints the rows its
legs ran. A name is `<package>|<target>|<test path>`, a row `<label> :: <name>`.

## The record of a layer, judged outside the lane (`close`, `--pend`, `--file-pending`)

`deploy/test-sets/<layer>.txt` is a row table (`scripts/lib/row_table.py`) of the names each leg
of the layer has run, a row `"<label> :: <name>"`. No lane reads it: a lane's digest keys its
verdict by what it reads, and a record that moves with every landing would make each lane run
again for nothing. When a layer ends, `close` prints the rows its legs ran (`test-sets ran:`) and
a line that closes the block with their count and digest (`test-sets closed:`), an empty block
for a layer with no guarded leg, and judges nothing. The judgement is `--pend`'s, over the log of a verification run
(`scripts/verify-once.sh`): every name the record holds under a label that ran this time must be
among the names some leg of the layer ran now, so a test moved from one leg to another has not
gone. A name that has gone is red unless `deploy/test-sets/removed.toml` holds the row
`"<layer> :: <name>" = "<why>"`; a name listed again while its row stands is red too. A label
that did not run this time (a leg its host declined) is not judged. The names ran that the
record lacks are no failure. The harness names a doctest by the line it opens on, which any edit
above it moves, so a record names it by its place among the doctests of its item
(`numbered_doctests`). `--pend` writes the grown rows to `deploy/test-sets/pending/` and
the gone ones to `pending/gone/`, in place of an earlier run's rows of the labels it ran (the
rows of a label it did not run, another part of the layer, stay), and the verification run
commits them.

## A pass whose tests cannot be read is no verdict (`unread_tests`)

The log is bx's report of a set (`[<state>] <name>` a unit, its output under it). bx keeps the
start and the end of a long output and of its middle only the lines that say a verdict, so a
block can lose rows, and without `--show-passing` it prints no output of a passing unit at all.
`gate_ledger.judged`, through which every receipt is read, reads the log its run kept with it
(`unread_of`), so the code that reads a pass judges it: a pass is no verdict when its unit's block lost a line
or never closed, when bx cut its output and kept no closing line, or, for a lane whose layer has
a guarded leg (`gate_ledger.guarded_layers`), when the output holds no whole closed block of
that layer, the report not holding the output or no log being kept. A pass is not run again, so
a pass whose tests nothing compared with the record would stand unjudged for good. The blocks
of every other unit are judged, those of a layer's parts together. The landing
queue's `test-sets` action (`--file-pending`), a function of the candidate's tree alone, refuses
a gone row with no removed row, and makes each record its rows and the grown ones less the
names removed.toml lets the layer drop: a union and a difference, so two landings whose pending
files overlap file the same record in either order.

## The count guards are refused (`--check`)

`--check` refuses what the record replaces: a `_runci_guarded_test` given a count before its
command, a libtest summary matched for a number of passed tests in a script or workflow, a
count of a listing held equal to a written number, and the four retired gates. It refuses a label
two legs of one function share, or one a loop runs on every turn: a layer reads its legs back by
label and judges only the labels that ran, so a leg declined under a label another leg ran would
read as tests gone (a label with an expansion is held when it runs, by `test_legs.py --verdict`).
It also reads the record tables and `removed.toml`. It builds and runs
nothing.

## A test run no judge reads is refused (`--check`)

`cargo test` exits 0 when its filter selects no test, so a run of it whose exit is the verdict
passes by silence when a rename or a cfg leaves its filter nothing. `--check` reads every `cargo
test` a shell script or a workflow runs and refuses one that is not the command of a
`_runci_guarded_test` on its line, which holds the run to the names its listing gives and to at
least one. A build of the tests (`--no-run`) and a listing (`-- --list`) run no test and are not
read; nor is a `cargo test` a quoted message or a step's name only mentions.

## A test run by hand (`--run`)

What the scripts may not write, a person types: a filter of one name in a form that has no such test
runs none and exits 0. `--run -- cargo test -p <package> ... <filter>` gives the command to the same
door (`_runci_guarded_test`), so it passes only when what it lists ran and passed, and holds it to more
than a leg is: each filter given must select a test, not the filters together. Of one that selects none it
says where the tests so named stand, the predicates they are compiled under and a command that builds
them (`standing`): the plain build of the package, else a leg of the table with the fewest features, else
the features the test's own predicates name.

## A hosted run's tests (`--harvest`)

Hosted CI runs every lane on each push to main and each layer prints its block there as it does in
the fleet, so a record is gathered from that run rather than from running the lanes again:
`--harvest RUN` reads the logs of the run's jobs (`gh api`), takes the rows of each layer that
passed and every timing a job printed, judges and pends them as `--pend` does, and commits the pending files,
the commit naming the run, its workflow and its commit. The unit is the layer, not the job: a
job that failed holds the layers before its red, passed. A layer is taken when its block is whole
and closed (the rule `unit_readings` reads a unit by) and its log holds the line `run_layer` prints
after the last reading that can refuse the pass (`PASSED`). A run is read only when it is a
completed push, schedule or dispatched run of main and the commit its jobs checked out is an
ancestor of `--base`: a dispatched run given a candidate checks that out and says so in its name
(`judged_commit`), and a lane of nightly cadence runs in a dispatched night alone. A timing is
taken from a failed or cancelled job too, since a lane prints one only for a piece that finished
(below).

## The hosted runs of main, with no one to ask (`--gather`, `--carry`)

A record filled only by a command someone remembers is empty (every layer's was, until 2026-12-24).
When a run of main ends, .github/workflows/lane-verdicts.yml runs `--gather`: every finished run it
has not read is read as `--harvest` reads one, and what the layers that passed ran and main's
records lack is kept as the artifact `HOSTED_NAME`, in the form of the pending files. Every landing
with a round carries what those artifacts hold and main's records still lack (`scripts/land.sh`,
`--carry`), less what an open item of the queue carries already (`--ahead`), and the queue's test-sets
action files it. An item ahead that is returned lands none of it, and the next landing carries it. Up to when
the artifacts were read is main's to say (`hosted_artifacts.py`): what cannot be read now is said and holds
no landing back, and what can be read no more is refused by the runs it was of. Two landings that carry one
run's rows file one record.

A name that went is never carried: the filing refuses a gone name that removed.toml gives no
reason for, so one would return an item that has nothing to do with it. It is judged where it is
seen: the run's rows against the record of the commit the run judged, each name the record holds
under a label that ran and no leg lists is `LOST`, unless main's removed.toml says why it went.
`--gather` then exits 1 and sets the status `LOST_CONTEXT` on the commit, which the next push's
`nightly-verdict` job names among the night's reds.

## The runs of a lane runner of its own tree (`--pend-kept`)

`scripts/lib/dll_lanes.py` and `scripts/postsubmit.sh` run the lanes in a tree of their own and
keep each bx call's report in the store beside the receipts (`gate_ledger.keep_log`), asking bx
for the output of a passing unit too (`--show-passing`). `--pend-kept REV` pends the rows the
logs the receipts of runs at REV keep, as `--pend` pends a log, into the branch that lands them;
REV must be HEAD or an ancestor of it, since rows of a commit off that line could name tests the
landing tree never had.

## An ignored test no leg runs is no verdict (`reach`, `--reach`)

An `#[ignore]`d test runs only where a leg asks for it, so one no leg asks for is a test no run
ever judges. `reach_items` reads every ignored test of the packages of the root `Cargo.toml` at a
commit, and `reach` says, of each, whether a record or a pending file holds a run of it: what a
leg ran, never what a command is read to select. A name of a command that names one package
carries the package, one of several only the binary's stem, and a stem two packages print alike
(`it|tests/it/main.rs`) is no answer, and `--check` refuses one
(`alike_findings`): each package names its merged targets after itself. A test run only as a child of another (it ends the process
the parent watches) is run where its parent is, and only through `CHILD_HELPER`, whose literal
argument is the child's path: a name merely written in the parent's body is no run. The verdict
ledger holds a row of each (`verdict_ledger.py`, family `reach`), and `--reach` names the ones
no record runs.

## A test a change takes away (`drops`, `--check --range`)

A recorded name that goes with no row is found by the lane that runs next, in a change of someone
else. So the change that takes a test's `fn` away is asked for the row: at its commit (pre-commit,
`--range HEAD..:`) and, for the whole item, before it is submitted (`land_preflight.py`), by one
judge, `dropped`. It compares the tests the changed files hold before and after, by the
names a run prints: a file stands at the modules its path gives and at each `mod` whose attribute
names it, in whichever package. A name another file of the tree still holds has not gone. A name
only an item macro's words could make cannot be read: it is said (`UNREAD`) and not refused, as is
one whose `fn` went where such a macro could still make it. Not read: a doctest, a test a `cfg` or
a manifest turns off, a name a macro pastes together. Those the lanes still judge.

A row's reason often says which test holds the promise now: a package, by its name or its directory,
and the test's path as a run prints it, or a module of its tests (`wz-capi-coop
tests::group::a_member_joins`, `_HOLDER`). The row stands for that promise only while the test does,
so the same judge asks it (`unheld_by_change`): of each reason the change writes, that the tree holds
the test it names; and of a test or a module the change takes away, that no reason names it. A
test named otherwise ("its twin", a bare name) is not read. That a leg runs the test is not asked here.

## Timings

A lane that times its pieces prints `test-sets timed: <layer> <tier> <key> <stamp> <seconds>`
(the tier is the class of machine, `[a-z0-9][a-z0-9.-]*`; a key holds no space; the stamp is
ISO 8601 UTC to the second), and only for a piece that finished: one that stopped early says
nothing of its cost. `--pend` writes them beside the grown names (`pending/times/`),
keyed `<tier>/<key>`, `--file-pending` folds them into `deploy/test-sets/times/<layer>.txt`,
and `--timed <layer> --tier <tier>` prints the record and its pending files folded,
`<key> <seconds rounded up>` a line, for a planner that weighs the keys: a key read on the tier
at its reading, any other scaled from the tier sharing the most keys with it, by the median
ratio over those keys (`--same-tier`: the tier's own readings alone, for a count of shards). The fold keeps every key and, of two values, the
larger, which is the later reading: as with the names, order and repetition do not change it.

## The jobs of a sharded lane

A lane too long for one hosted job runs as a job a shard, each dealt its pieces by measured cost, and how many
there are is derived, never chosen: `deploy/test-sets/shards/<lane>.txt` holds the count,
`"hosted-ubuntu22" = "<jobs>"`, and the landing queue writes it again (`COUNT_RUN`, the action `lane-shards` of
bx.toml) after the records are filed, in the same landing. The count is the least whose heaviest job, dealt as the
shards deal, carries no more than a job holds (`lane_times.jobs`): the lane's shards say it of the deal they make
(`lane_times.plan_lines`), and the census's is asked of the units of the crates the legs and the record name. A
count in force is kept while it is no more than the least that fits a tighter share, so a reading's jitter does not
move it. `COUNTED` names the lanes. The workflow states no count: its
plan job reads the file of the commit it judges (`--shards LANE --list --rev REV`, the shards as a JSON list), and
the lane's job takes its matrix from that output and its `<stem>_SHARDS` from its own rows
(`strategy.job-total`), so a change that moves the count moves the file alone, which the landing queue derives on
every candidate that moves the legs, the crate rows or a record. `--check` holds the files to that rule and the workflows'
jobs to that form and to the timeout the count is of. A commit is asked it only of a count it writes
itself (`--check --tree :`), since a lane may not write one.

Usage:
    test_sets.py --pend --log FILE [--log FILE...] --pending DIR
    test_sets.py --file-pending DIR
    test_sets.py --harvest RUN [--base REF] [--pending DIR]
    test_sets.py --gather --repo OWNER/NAME --read FILE --out DIR [--apply]
    test_sets.py --carry --base REV [--ahead REV]...
    test_sets.py --pend-kept REV [--pending DIR]
    test_sets.py --timed LAYER --tier TIER [--same-tier]
    test_sets.py --shards [LANE] [--write | --list [--rev REV]]
    test_sets.py --bootstrap LAYER [--plan]
    test_sets.py --run -- cargo test -p PACKAGE [CARGO WORDS] FILTER...
    test_sets.py --check [--tree :]
    test_sets.py --check --range BASE..HEAD
    test_sets.py --selftest
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import io
import json
import math
import os
import pathlib
import posixpath
import re
import shlex
import subprocess
import sys
import tempfile
from collections.abc import Callable, Iterable, Iterator, Mapping
from pathlib import Path
from typing import Any, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import row_table  # noqa: E402
from test_legs import (CLOSED, RAN, SEP, _without_filters, binaries, binary_key, escape, leg_argv,  # noqa: E402
                       listed, package_of, ran_lines, read_legs, row_key, rows_digest)
import census_shard_plan  # noqa: E402  (the deal a census job plans its units by)
import lane_times  # noqa: E402  (what a sharded lane says of its time, and the count of jobs that gives)
import runci_sandbox  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
RUNCI = "scripts/run-ci.sh"
_DISPATCH = re.compile(r"^run_layer ([A-Za-z0-9]+) ([A-Za-z_][A-Za-z0-9_]*) \|\| overall=1$", re.M)
_SHELL_STOP = {"||", "&&", "|", ";", "&"}
# A library the dispatch script sources by its path from the root.
_SOURCED = re.compile(r"^source (scripts/lib/[A-Za-z0-9_.-]+\.sh)$", re.M)
RECORD_DIR = ROOT / "deploy" / "test-sets"
PENDING_DIR = RECORD_DIR / "pending"
RECORD_HEADER = ("# The names the legs of one layer of scripts/run-ci.sh have run, a row each:",
                 "# \"<leg label> :: <package>|<target>|<test path>\" (scripts/lib/test_sets.py).",
                 "# Filed by the landing queue's test-sets action; a name leaves only by a row of",
                 "# removed.toml.")
REMOVED_HEADER = ("# A test a layer's record names and its legs no longer list: a row",
                  "# \"<layer> :: <package>|<target>|<test path>\" = \"<why it went>\"",
                  "# (scripts/lib/test_sets.py, close).")
GONE_DIR = "gone"
TIMED = lane_times.TIMED
# What a leg of a layer took, the latest reading a key: a row "<key>" = "<stamp> <seconds>", the
# stamp ISO 8601 UTC to the second, so the larger value of two is the later reading.
TIMES_DIR = RECORD_DIR / "times"
TIMES_HEADER = ("# How long each keyed piece of one layer of scripts/run-ci.sh took, the latest reading:",
                "# \"<key>\" = \"<YYYY-MM-DDTHH:MM:SSZ> <seconds>\" (scripts/lib/test_sets.py).",
                "# Filed by the landing queue's test-sets action; read by test_sets.py --timed.")
_STAMP = re.compile(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$")
_SECONDS = re.compile(r"^\d+(?:\.\d+)?$")
# The class of machine a timing was read on: `hosted-<image>` for a hosted runner, `host-<name>`
# for a machine of the fleet. A row's key is `<tier>/<key>`.
_TIER = re.compile(r"^[a-z0-9][a-z0-9.-]*$")
# The modules of the gates the record retires; a script of one of these names under scripts/lib
# is refused.
RETIRED = ("count_guard_lint", "guarded_count_gate", "guarded_count_lattice_gate", "guarded_count_shell")
# The texts a count guard is written in.
GUARDED_FILES = ("scripts/*.sh", "scripts/lib/*.sh", "scripts/lib/*.py", ".github/workflows/*.yml",
                 ".githooks/*")

# A count before the command of a guarded test: digits, '+', or a plain variable (an array's
# expansion is a command).
_COUNT_ARG = re.compile(r"""^["']?(?:\+|[0-9]+|\$\{?[A-Za-z_][A-Za-z0-9_]*\}?)["']?$""")
# The shell helper that summed libtest's `passed` counts, retired with the count guards; its name
# is assembled so this file does not hold it.
_SUMMARY_READER_NAME = "_runci_" + "passed_count"
_SUMMARY_READER = re.compile(rf"\b{_SUMMARY_READER_NAME}\b")
_GUARD_CALL = re.compile(r"""_runci_guarded_test\s+("[^"]*"|'[^']*'|\S+)\s+(\S+)""")
# A libtest summary matched for a number of passed tests. In python only a regex's escaped dot is
# a match: an unescaped one is a fixture of libtest's output, which parsers of it test against.
_PASSED_COUNT = re.compile(r"ok\\{0,2}\.\s*(?:\[1-9\]\[0-9\]\*|[0-9]+|\$\{?\w+\}?)\s+passed")
_PASSED_COUNT_PY = re.compile(r"ok\\{1,2}\.\s*(?:\[1-9\]\[0-9\]\*|[0-9]+|\$\{?\w+\}?|\{\w+\})\s+passed")
# A count of libtest's listing (`grep -c ': test'`) held equal to a positive number written by hand.
# A count of none says the build has no such test, which no listing of names can say.
_LISTED_COUNT = re.compile(r"""grep\s+-c\s+["']?:\s*test\$?["']?\s*\)\s*["']?\s*(?:==?|-eq)\s*["']?0*[1-9]""")

# The scripts whose guarded legs run inside a layer of `run-ci.sh` or a library it sources.
LABEL_FILES = ("scripts/*.sh", "scripts/lib/*.sh")
_FUNCTION = re.compile(r"^\s*(?:function\s+)?([A-Za-z_][A-Za-z0-9_-]*)\s*\(\)\s*\{?\s*$")
_HEREDOC = re.compile(r"<<-?\s*(['\"]?)([A-Za-z_][A-Za-z0-9_]*)\1")
_LOOP_WORD = re.compile(r"(?:^|[\s;&|(])(do|done)(?=$|[\s;&|)])")
_QUOTED = re.compile(r"'[^']*'|\"(?:\\.|[^\"\\])*\"|`[^`]*`")


# ---------------------------------------------------------------------------
# the two commands of a leg
# ---------------------------------------------------------------------------


#: A doctest as rustdoc lists it: its item, and the line its example opens on.
_DOCTEST = re.compile(r"(\S.*\|doc\|.+) \(line (\d+)\)")


def numbered_doctests(rows: set[str]) -> set[str]:
    """`rows` with each doctest named by its place among those the same leg ran of its item
    (`(doctest 1)`), in the order of their lines: a line moves with any edit above it. The rows
    must be all a leg ran, since a part of them would number the rest wrong."""
    out: set[str] = set()
    placed: dict[str, list[int]] = {}
    for row in rows:
        m = _DOCTEST.fullmatch(row)
        if m:
            placed.setdefault(m.group(1), []).append(int(m.group(2)))
        else:
            out.add(row)
    return out | {f"{item} (doctest {n})" for item, at in placed.items() for n in range(1, len(at) + 1)}


def record_rows(text: str | None) -> set[str]:
    """The rows a record or a pending file holds, less one that names a doctest by its line: it
    says nothing of a tree whose lines moved, and the next run gives its numbered row."""
    if text is None:
        return set()
    return {row.key for row in row_table.parse(text).rows if not _DOCTEST.fullmatch(row.key)}


def render_record(keys: set[str], header: tuple[str, ...] = RECORD_HEADER) -> str:
    return row_table.render(row_table.Table(header, tuple(row_table.Row(k, "") for k in sorted(keys))))


def judge_layer(layer: str, ran: set[str], record: set[str],
                removed: set[str]) -> tuple[list[str], set[str], set[str]]:
    """(findings, grown rows, gone rows) of the rows a layer ran against its record and the names
    removed.toml lets it drop. Only a label that ran is judged: a leg a layer skipped says nothing
    of its tests. A recorded name no leg lists now is gone, red without its removed row; a name
    listed again while its removed row stands is red too, since the fold would drop it."""
    labels = {row.partition(SEP)[0] for row in ran}
    now = {row.partition(SEP)[2] for row in ran}
    findings: list[str] = []
    gone = set()
    for key in sorted(record):
        label, _, name = key.partition(SEP)
        if label not in labels or name in now:
            continue
        gone.add(key)
        if name not in removed:
            findings.append(f"{layer}: {name} (leg {label}) is in deploy/test-sets/{layer}.txt and no "
                            f"leg of the layer lists it now; a row \"{layer}{SEP}{name}\" = \"<why>\" "
                            "in deploy/test-sets/removed.toml says why it went")
    for name in sorted(now & removed):
        findings.append(f"{layer}: {name} is listed again; delete its row from "
                        "deploy/test-sets/removed.toml")
    grown = {row for row in ran - record if row.partition(SEP)[2] not in removed}
    return findings, grown, gone




#: A unit's line in a bx set's report (bx-fleet `unit_head`): `[<state>] <name>` or
#: `[<state> <code>] <name>`, then where it ran. The lines under it are indented four blanks.
_UNIT_HEAD = re.compile(r"^\[(?:pass|fail|not-measured|skipped)(?: -?\d+)?\] (\S+)")
#: What bx writes in a unit's output where it left out its middle (bx-agent `read_capped`), and
#: under the output that lacks it (bx-fleet `where_whole`).
_LEFT_OUT = re.compile(r"^\[\.\.\. \d+ byte\(s\) of output left out|^\[the middle of the output was left out")


def unit_outputs(text: str) -> dict[str | None, tuple[list[str], bool]]:
    """The output each unit of a bx set's report printed (its lines `    | `; what a run whose
    status bx did not take printed, `    ! | `, is not the unit's), the last report of a unit
    standing, and whether bx left out part of it. A text with no unit line is the output of no unit."""
    units: dict[str | None, tuple[list[str], bool]] = {}
    name: str | None = None
    lines: list[str] = []
    cut = False
    for line in text.splitlines():
        head = _UNIT_HEAD.match(line)
        if head is not None or (name is not None and not line.startswith("    ")):
            if name is not None:
                units[name] = (lines, cut)
            name, lines, cut = (head.group(1) if head else None), [], False
            continue
        if name is not None and line.startswith("    |"):
            body = line[6:]
            cut = cut or bool(_LEFT_OUT.match(body))
            lines.append(body)
    if name is not None:
        units[name] = (lines, cut)
    if not units:
        lines = text.splitlines()
        units[None] = (lines, any(_LEFT_OUT.match(line.lstrip()) for line in lines))
    return units


def _blocks(lines: list[str]) -> tuple[dict[str, set[str]], set[str], bool]:
    """The rows of each layer's whole block in one unit's output (`ran_lines`), its doctests
    numbered (`numbered_doctests`), the layers whose block lost a line or never closed, and whether
    any block closed."""
    blocks: dict[str, set[str]] = {}
    open_: dict[str, set[str]] = {}
    partial: set[str] = set()
    closed_any = False
    ran, closed = f"{RAN}: ", f"{CLOSED}: "
    for line in lines:
        at = line.find(ran)
        if at >= 0:
            layer, _, key = line[at + len(ran):].rstrip().partition(" ")
            if layer and SEP in key:
                open_.setdefault(layer, set()).add(key)
            continue
        at = line.find(closed)
        if at < 0:
            continue
        closed_any = True
        layer, count, digest = (line[at + len(closed):].split() + ["", "", ""])[:3]
        rows = open_.pop(layer, set())
        if count == str(len(rows)) and digest == rows_digest(rows):
            blocks.setdefault(layer, set()).update(numbered_doctests(rows))
        else:
            partial.add(layer)
    return blocks, partial | set(open_), closed_any


class UnitReading(NamedTuple):
    """What one unit of a bx set's report shows of the tests its layers ran."""

    blocks: dict[str, set[str]]           # the rows of each layer whose block it holds whole and closed
    unread: str | None                    # why its tests cannot be read, or None


def unit_readings(text: str) -> dict[str | None, UnitReading]:
    """Each unit's reading of a bx set's report: the layers it holds a whole block of, and why
    its tests cannot be read, a block that lost a line or never closed, or an output bx cut that
    kept no closing line (every layer that passes closes its block, `test_legs.py --close`)."""
    out: dict[str | None, UnitReading] = {}
    for unit, (lines, cut) in unit_outputs(text).items():
        got, partial, closed_any = _blocks(lines)
        if partial:
            out[unit] = UnitReading({}, f"its output lacks part of the tests {', '.join(sorted(partial))} ran "
                                        f"({'bx left out its middle' if cut else 'a block lost a line'})")
        elif cut and not closed_any:
            out[unit] = UnitReading({}, "bx left out the middle of its output and kept no layer's closing line")
        else:
            out[unit] = UnitReading(got, None)
    return out


def judge_report(text: str) -> tuple[dict[str, set[str]], dict[str | None, str]]:
    """The rows each layer ran, over every unit whose output holds them whole, and why each other
    unit's tests cannot be judged (`unit_readings`)."""
    blocks: dict[str, set[str]] = {}
    unjudged: dict[str | None, str] = {}
    for unit, reading in unit_readings(text).items():
        if reading.unread is not None:
            unjudged[unit] = reading.unread
            continue
        for layer, rows in reading.blocks.items():
            blocks.setdefault(layer, set()).update(rows)
    return blocks, unjudged


def unread_tests(text: str | None, units: list[str], guarded: set[str]) -> dict[str, str]:
    """Why the tests each unit of `units` ran cannot be read from a bx set's report `text` (None:
    the run kept no log), by unit; a unit left out can be read. A unit is `<layer>[:<part>]`; one
    whose layer is in `guarded` (it has a guarded leg) must hold its layer's block whole and
    closed, since a pass that shows no block is one whose tests nothing compared."""
    return unread_of(unit_readings(text) if text is not None else None, units, guarded)


def unread_of(readings: dict[str | None, UnitReading] | None, units: list[str],
              guarded: set[str]) -> dict[str, str]:
    """`unread_tests` over a report's `unit_readings` (None: the run kept no log), so a reader
    of many receipts of one run parses its report once."""
    out: dict[str, str] = {}
    for unit in units:
        layer = unit.partition(":")[0]
        reading = (readings or {}).get(unit)
        if reading is not None and reading.unread is not None:
            out[unit] = reading.unread
        elif layer not in guarded:
            continue
        elif readings is None:
            out[unit] = f"the run kept no log, so the tests Layer {layer}'s legs ran were not read"
        elif reading is None:
            out[unit] = (f"bx's report holds no output of it, so the tests Layer {layer}'s legs ran "
                         "were not read (a passing unit's output is shown with --show-passing)")
        elif layer not in reading.blocks:
            out[unit] = f"its output holds no closing line of the tests Layer {layer}'s legs ran"
    return out


def pending_name(layer: str, rows: set[str]) -> str:
    return f"{layer}.{rows_digest(rows)}.txt"
def write_pending(directory: pathlib.Path, grown: dict[str, set[str]]) -> list[pathlib.Path]:
    """One pending file a layer, named by its rows and holding nothing its name does not say, so
    two items that carry one growth hold one file and their merge has nothing to settle. Where the
    rows came from is the commit's to say."""
    written = []
    for layer, rows in sorted(grown.items()):
        if not rows:
            continue
        directory.mkdir(parents=True, exist_ok=True)
        path = directory / pending_name(layer, rows)
        path.write_text(render_record(rows, RECORD_HEADER), encoding="utf-8")
        written.append(path)
    return written




def write_gone(directory: pathlib.Path, gone: dict[str, set[str]]) -> list[pathlib.Path]:
    """The gone rows of each layer, under `directory/gone/`, as `write_pending` writes grown ones."""
    return write_pending(directory / GONE_DIR, gone)


def removed_names(table: dict[str, str], layer: str) -> set[str]:
    """The names removed.toml's rows let `layer` drop."""
    return {key.partition(SEP)[2] for key in table if key.partition(SEP)[0] == escape(layer)}


def pend_logs(texts: list[str], records: pathlib.Path,
              pending: pathlib.Path) -> tuple[list[str], list[pathlib.Path]]:
    """Judge the rows each layer the logs printed against its record, and write what the landing
    files (`pend_blocks`). (findings, files written)."""
    blocks: dict[str, set[str]] = {}
    times: dict[str, dict[str, str]] = {}
    for text in texts:
        got, _ = judge_report(text)
        for layer, rows in got.items():
            blocks.setdefault(layer, set()).update(rows)
        for layer, table in times_from_log(text).items():
            times[layer] = fold_times(times.get(layer, {}), table)
    return pend_blocks(blocks, times, records, pending)


def pend_blocks(blocks: dict[str, set[str]], times: dict[str, dict[str, str]], records: pathlib.Path,
                pending: pathlib.Path) -> tuple[list[str], list[pathlib.Path]]:
    """Judge the rows each layer ran against its record, and write what the landing files: the
    grown rows and the gone ones, with the rows an earlier run's pending files hold of the labels
    this one did not run, and the timings. (findings, files written)."""
    findings: list[str] = []
    removed_path = records / "removed.toml"
    removed = row_table.parse(removed_path.read_text(encoding="utf-8")).values() \
        if removed_path.is_file() else {}
    grown: dict[str, set[str]] = {}
    gone: dict[str, set[str]] = {}
    for layer, rows in sorted(blocks.items()):
        target = records / f"{layer}.txt"
        record = record_rows(target.read_text(encoding="utf-8")) if target.is_file() else set()
        said, grown[layer], gone[layer] = judge_layer(layer, rows, record, removed_names(removed, layer))
        findings += said
        # This run judged the labels it ran: their rows in an earlier run's pending files are
        # replaced, and the rows of a label it did not run (another part of the layer) are kept.
        ran_labels = {row.partition(SEP)[0] for row in rows}
        for directory, now in ((pending, grown[layer]), (pending / GONE_DIR, gone[layer])):
            for old in directory.glob(f"{layer}.*.txt"):
                now.update(row for row in record_rows(old.read_text(encoding="utf-8"))
                           if row.partition(SEP)[0] not in ran_labels)
                old.unlink()
    written = write_pending(pending, grown) + write_gone(pending, gone)
    return findings, written + write_times_pending(pending / "times", times)


# ---------------------------------------------------------------------------
# --harvest: the tests a hosted run on main printed
# ---------------------------------------------------------------------------

#: What `run_layer` of scripts/run-ci.sh prints when a layer passed, after the last reading that
#: can refuse the pass (`Layer <X> pass` comes before it): `test-sets passed: <layer>`.
PASSED = "test-sets passed"


def layer_passes(text: str) -> tuple[dict[str, set[str]], dict[str, str]]:
    """The rows of each layer a log shows passed, and why each other layer that printed rows is
    not taken. A layer is taken when its block is whole and closed (the rule `unit_readings` reads a
    unit by) and the log holds its `PASSED` line; a failed layer of the same run is not taken."""
    lines = text.splitlines()
    blocks, partial, _ = _blocks(lines)
    marker = f"{PASSED}: "
    passed = {line[line.find(marker) + len(marker):].strip() for line in lines if marker in line}
    taken = {layer: rows for layer, rows in blocks.items() if layer in passed and layer not in partial}
    refused = {layer: "its block lost a line or never closed" for layer in partial}
    refused.update({layer: "no line says it passed after its last reading"
                    for layer in blocks if layer not in passed and layer not in partial})
    return taken, refused


#: The events of a hosted run the records are gathered from.
HARVESTED_EVENTS = ("push", "schedule", "workflow_dispatch")


def judged_commit(run: dict) -> str | None:
    """The commit a hosted run's jobs checked out (`commit_verdict.judged_commit`). None when a
    dispatched run has no name, or one whose candidate is no whole commit id: what it ran is then
    not known."""
    import commit_verdict  # noqa: PLC0415 -- the reader of hosted runs; no lane's reading needs it

    if run.get("event") == "workflow_dispatch":
        name = str(run.get("display_title") or "")
        if not name or (" @ " in name and not commit_verdict.NAMED_SHA.search(name)):
            return None
    return commit_verdict.judged_commit(run) or None


class Harvest(NamedTuple):
    """What a hosted run's logs give the records."""

    blocks: dict[str, set[str]]           # the rows of each layer some job shows passed
    times: dict[str, dict[str, str]]      # the timings every job printed
    said: list[str]                       # each layer or job left out, and why
    refused: str | None                   # why the whole run is not read; None when it is


def hosted_blocks(run: dict, jobs: list[dict], logs: dict[int, str], on_main: bool) -> Harvest:
    """The rows of the layers a hosted run's jobs show passed (`layer_passes`), the unit of a
    verdict being the layer and not its job: a job that failed holds the layers before its red,
    passed; and the timings every job printed, a failed or cancelled one's too. Only a completed run
    of main is read, and only when the commit its jobs checked out (`judged_commit`) is an ancestor
    of the target (`on_main`)."""
    sha = judged_commit(run)
    if run.get("status") != "completed":
        return Harvest({}, {}, [], f"run {run.get('id')} has not completed")
    if run.get("head_branch") != "main" or run.get("event") not in HARVESTED_EVENTS:
        return Harvest({}, {}, [], (f"run {run.get('id')} is a {run.get('event')} run of "
                                    f"{run.get('head_branch')}: only a {' or '.join(HARVESTED_EVENTS)} "
                                    "run of main is read"))
    if sha is None:
        return Harvest({}, {}, [], f"run {run.get('id')} does not say which commit its jobs checked out")
    if not on_main:
        return Harvest({}, {}, [], f"its commit {sha} is not an ancestor of the target")
    blocks: dict[str, set[str]] = {}
    times: dict[str, dict[str, str]] = {}
    said: list[str] = []
    for job in sorted(jobs, key=lambda j: j["id"]):
        text = logs.get(job["id"])
        if text is None:
            continue
        taken, refused = layer_passes(text)
        for layer, rows in taken.items():
            blocks.setdefault(layer, set()).update(rows)
        # A time is printed for a piece that finished and for no other, so it is taken from every
        # job whatever its layers' verdicts: a census shard cancelled at its timeout hands on the
        # times of the units it finished, and the next plan weighs them by what they cost instead
        # of guessing them again.
        for layer, table in times_from_log(text).items():
            times[layer] = fold_times(times.get(layer, {}), table)
        said += [f"job {job.get('name')}: layer {layer} not read, {why}" for layer, why in sorted(refused.items())]
    return Harvest(blocks, times, said, None)


def _gh(*args: str) -> str:
    return subprocess.run(["gh", "api", *args], check=True, stdout=subprocess.PIPE,
                          text=True, errors="replace").stdout


def _job_log(repo: str, job_id: int) -> str | None:
    """The lines of a job's log that say what its layers ran, which is all a record reads: the logs
    of a night hold gigabytes. None for a job GitHub keeps no log of (one cancelled before a step)."""
    import commit_verdict  # noqa: PLC0415 -- the reader of hosted runs; no lane's reading needs it

    text = commit_verdict.job_log(repo, job_id)
    return None if text is None else "".join(line + "\n" for line in text.splitlines() if "test-sets " in line)


def _job_logs(repo: str, jobs: list[dict]) -> dict[int, str]:
    """The logs of a run's jobs. A skipped job ran nothing; any other completed one may hold layers
    that passed."""
    logs = {job["id"]: _job_log(repo, job["id"]) for job in jobs
            if job.get("status") == "completed" and job.get("conclusion") != "skipped"}
    return {job: text for job, text in logs.items() if text is not None}


def harvest(run_id: str, base: str, pending: pathlib.Path) -> int:
    """Pend the tests a hosted run printed and commit the pending files, naming the run and its
    commit; the landing files them (`--file-pending`)."""
    import commit_verdict  # noqa: PLC0415 -- the reader of hosted runs; no lane's reading needs it

    def git(*args: str) -> subprocess.CompletedProcess:
        return subprocess.run(["git", *args], cwd=ROOT, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, text=True)

    if git("status", "--porcelain", "--", str(pending)).stdout.strip():
        print(f"test-sets: {pending} has changes of its own; commit or drop them first", file=sys.stderr)
        return 2
    try:
        run = json.loads(_gh(f"repos/{{owner}}/{{repo}}/actions/runs/{run_id}"))
        jobs = [json.loads(line) for line in _gh(
            "--paginate", f"repos/{{owner}}/{{repo}}/actions/runs/{run_id}/jobs?per_page=100",
            "--jq", ".jobs[] | {id, name, status, conclusion}").splitlines() if line.strip()]
        sha = judged_commit(run) or ""
        ancestry = git("merge-base", "--is-ancestor", sha, base).returncode if sha else 2
        if sha and ancestry not in (0, 1):
            print(f"test-sets: {sha} is not in this clone; fetch {base} first", file=sys.stderr)
            return 2
        logs = _job_logs("{owner}/{repo}", jobs)
    except (subprocess.CalledProcessError, commit_verdict.Unreadable, json.JSONDecodeError, KeyError) as err:
        print(f"test-sets: the run could not be read from the hosted API: {err}", file=sys.stderr)
        return 2
    got = hosted_blocks(run, jobs, logs, ancestry == 0)
    if got.refused is not None:
        print(f"test-sets: FAIL run {run_id} is not read: {got.refused}", file=sys.stderr)
        return 1
    workflow = pathlib.PurePath(str(run.get("path") or "?")).name
    findings, written = pend_blocks(got.blocks, got.times, RECORD_DIR, pending)
    for line in got.said:
        print(f"test-sets: {line}")
    for path in written:
        print(f"test-sets: pending {path}")
    for line in findings:
        print(f"test-sets: FAIL {line}")
    if git("status", "--porcelain", "--", str(pending)).stdout.strip():
        message = (f"chore(ci): Pend the tests hosted run {run_id} printed\n\n"
                   f"- run {run_id} of {workflow} ({run.get('event')}) on main\n"
                   f"- at {sha}, an ancestor of {base}\n"
                   f"- {len(got.blocks)} passed layer(s) read, {len(got.said)} left out\n")
        added = git("add", "--", str(pending))
        done = added if added.returncode else subprocess.run(
            ["git", "commit", "-q", "-F", "-", "--", str(pending)], cwd=ROOT, input=message, text=True)
        if done.returncode:
            print(f"test-sets: the pending files could not be committed (exit {done.returncode})",
                  file=sys.stderr)
            return 2
        print(f"test-sets: committed the pending files of run {run_id}; the landing files them")
    return 1 if findings else 0
# ---------------------------------------------------------------------------
# --gather and --carry: what main's hosted runs ran, to the next landing
# ---------------------------------------------------------------------------

#: The artifact the tests of main's runs are kept as (.github/workflows/lane-verdicts.yml).
HOSTED_NAME = "test-records"
#: The days it is kept: a landing that finds a run of main older and unread refuses (`hosted_artifacts.py`).
HOSTED_DAYS = 30
#: The status a run's reading sets on the commit it judged, before the workflow's file.
LOST_CONTEXT = "tests kept"
#: The seconds one reading starts another run in: the job is stopped at its timeout with what it
#: read kept nowhere, so it ends by itself and the next reading takes the rest.
GATHER_SECS = 900.0
_PENDING_FILE = re.compile(r"(times/)?([A-Za-z0-9]+)\.[0-9a-f]+\.txt")


class Records(NamedTuple):
    """What one commit's deploy/test-sets says of every layer."""

    rows: dict[str, set[str]]
    removed: dict[str, str]
    times: dict[str, dict[str, str]]

    def let_go(self, layer: str) -> set[str]:
        return removed_names(self.removed, layer)


def records_at(root: pathlib.Path, rev: str) -> Records:
    """The records, removed.toml and timings of the tree of `rev`; ValueError for one that does not
    read."""
    place = RECORD_DIR.relative_to(ROOT).as_posix()
    listed = subprocess.run(["git", "ls-tree", "-r", "--name-only", rev, "--", place], cwd=root,
                            capture_output=True, text=True, check=False)
    if listed.returncode != 0:
        raise ValueError(f"the records of {rev} do not read: {listed.stderr.strip()}")
    rows: dict[str, set[str]] = {}
    times: dict[str, dict[str, str]] = {}
    removed: dict[str, str] = {}
    for path in listed.stdout.splitlines():
        at = pathlib.PurePosixPath(path)
        kept = at.parent.relative_to(place).as_posix()
        if at.name == "removed.toml" and kept == ".":
            removed = row_table.parse(git_show(root, rev, path)[0] or "").values()
        elif at.suffix == ".txt" and kept == ".":
            rows[at.stem] = record_rows(git_show(root, rev, path)[0])
        elif at.suffix == ".txt" and kept == TIMES_DIR.name:
            times[at.stem] = times_rows(git_show(root, rev, path)[0])
    return Records(rows, removed, times)


def lacked(blocks: dict[str, set[str]], times: dict[str, dict[str, str]], held: Records
           ) -> tuple[dict[str, set[str]], dict[str, dict[str, str]]]:
    """The rows and the timings `held` lacks, less the names its removed.toml let go: what a filing
    on it would add."""
    grown = {layer: {row for row in rows - held.rows.get(layer, set())
                     if row.partition(SEP)[2] not in held.let_go(layer)} for layer, rows in blocks.items()}
    late = {layer: {key: value for key, value in table.items() if value > held.times.get(layer, {}).get(key, "")}
            for layer, table in times.items()}
    return ({layer: rows for layer, rows in grown.items() if rows},
            {layer: table for layer, table in late.items() if table})


def lost_rows(blocks: dict[str, set[str]], then: Records, now: Records) -> list[str]:
    """The rows of the record the run's own commit held that its legs list no more, less the names
    that commit's or main's removed.toml says why of, as `<layer> :: <row>`. The record is the run's
    commit's and not main's: a test added after that commit is in main's and not gone from the run."""
    out = []
    for layer, rows in sorted(blocks.items()):
        _, _, gone = judge_layer(layer, rows, then.rows.get(layer, set()), set())
        let_go = then.let_go(layer) | now.let_go(layer)
        out += [f"{layer}{SEP}{row}" for row in sorted(gone) if row.partition(SEP)[2] not in let_go]
    return out


def gather(repo: str, read_file: pathlib.Path, out: pathlib.Path, apply: bool) -> int:
    """`--gather` (the module docstring): 1 when a run lost a test or was not read."""
    import time  # noqa: PLC0415

    import lane_verdicts  # noqa: PLC0415 -- the listener's record of the runs it has read

    now = records_at(ROOT, "HEAD")
    blocks: dict[str, set[str]] = {}
    times: dict[str, dict[str, str]] = {}

    def read(run: dict) -> lane_verdicts.Reading:
        run_id, workflow = str(run["id"]), pathlib.PurePath(str(run.get("path") or "?").split("@")[0]).name
        jobs = lane_verdicts._run_jobs(repo, run_id, int(run.get("run_attempt") or 1))
        if lane_verdicts.replaced(run, jobs):
            return lane_verdicts.Reading(False, 0, True)
        sha = judged_commit(run)
        on_main = bool(sha) and _gh(f"repos/{repo}/compare/{sha}...main", "--jq", ".status").strip() in (
            "ahead", "identical")
        got = hosted_blocks(run, jobs, _job_logs(repo, jobs) if on_main else {}, on_main)
        if got.refused is not None or sha is None:
            print(f"test-sets: run {run_id} ({workflow}) is not read: {got.refused}")
            return lane_verdicts.Reading(True, 0, True)
        if git_show(ROOT, sha, RUNCI)[0] is None:
            subprocess.run(["git", "fetch", "-q", "--refmap=", "--no-tags", "--depth=1", "origin", sha], cwd=ROOT,
                           check=True, capture_output=True, text=True)
        went = lost_rows(got.blocks, records_at(ROOT, sha), now)
        for line in went:
            print(f"LOST {line} (run {run_id}, {workflow}, at {sha[:12]}): the record holds it and no leg of the "
                  "layer lists it; a row of deploy/test-sets/removed.toml says why it went")
        for layer, rows in got.blocks.items():
            blocks.setdefault(layer, set()).update(rows)
        for layer, table in got.times.items():
            times[layer] = fold_times(times.get(layer, {}), table)
        print(f"test-sets: run {run_id} ({workflow}) at {sha[:12]}: {len(got.blocks)} passed layer(s) read, "
              f"{len(got.said)} left out, {len(went)} test(s) lost")
        said = (f"{len(went)} recorded test(s) no leg lists, in {', '.join(sorted({w.split(SEP)[0] for w in went}))}"
                if went else "every recorded test of the layers that passed was run")
        settled = not apply or lane_verdicts._set_status(repo, sha, f"{LOST_CONTEXT} ({workflow})", len(went), said,
                                                         run_id)
        return lane_verdicts.Reading(True, len(went), settled)

    record, rc = lane_verdicts.ReadRuns.load(read_file), 0
    todo = lane_verdicts.pending_runs(lane_verdicts.finished_runs(repo), record.runs, repo)
    end = time.monotonic() + GATHER_SECS
    for done, run in enumerate(todo):
        if time.monotonic() > end:
            print(f"test-sets: {len(todo) - done} finished run(s) are left to the next reading")
            break
        record, one = lane_verdicts.read_each([run], record, read)
        rc = rc or one
    grown, late = lacked(blocks, times, now)
    write_pending(out, grown)
    write_times_pending(out / TIMES_DIR.name, late)
    # Last: a reading that ended before its files were written has read no run.
    record.save(read_file)
    print(f"test-sets: {sum(map(len, grown.values()))} name(s) of {len(grown)} layer(s) and "
          f"{sum(map(len, late.values()))} timing(s) main's records lack")
    return rc


def kept_rows(files: dict[str, str]) -> tuple[dict[str, set[str]], dict[str, dict[str, str]], list[str]]:
    """The rows and the timings the files of the artifacts hold, by layer, and why each other file
    is not read. One that does not read is left out whole, so none reaches a filing."""
    blocks: dict[str, set[str]] = {}
    times: dict[str, dict[str, str]] = {}
    said: list[str] = []
    for name, text in files.items():
        named = _PENDING_FILE.fullmatch(name.rpartition(", ")[2])
        try:
            if named is None:
                raise ValueError("no file --gather writes has its name")
            layer = named.group(2)
            if named.group(1):
                table = times_rows(text)
                if not all(map(time_value, table.values())):
                    raise ValueError("a value of it is no timing")
                times[layer] = fold_times(times.get(layer, {}), table)
            else:
                rows = record_rows(text)
                if not all(SEP in row for row in rows):
                    raise ValueError("a row of it names no leg")
                blocks.setdefault(layer, set()).update(rows)
        except ValueError as why:
            said.append(f"{name} is not read: {why}")
    return blocks, times, said


def git_out(args: list[str], given: bytes = b"") -> bytes:
    """What git prints of `args` in this checkout, `given` its input; ValueError where it fails."""
    done = subprocess.run(["git", *args], cwd=ROOT, input=given, capture_output=True, check=False)
    if done.returncode != 0:
        raise ValueError(f"git {args[0]} failed: {done.stderr.decode('utf-8', 'replace').strip()}")
    return done.stdout


def pended_at(commits: list[str], read: Callable[..., bytes]) -> dict[str, str]:
    """The texts of the pending rows and timings the trees of `commits` hold, by their name below the pending
    directory, which is made of their rows; read by `read` (`git_out`)."""
    place = PENDING_DIR.relative_to(ROOT).as_posix() + "/"
    blobs: dict[str, str] = {}
    for commit in commits:
        for line in read(["ls-tree", "-r", commit, "--", place]).decode("utf-8", "replace").splitlines():
            entry, _, path = line.partition("\t")
            if _PENDING_FILE.fullmatch(path[len(place):]):
                blobs[path[len(place):]] = entry.split()[2]
    if not blobs:
        return {}
    return batch_texts(list(blobs), read(["cat-file", "--batch"], "".join(f"{oid}\n" for oid in blobs.values()).encode()))


def with_pended(held: Records, files: dict[str, str]) -> Records:
    """`held` once the pending `files` are filed on it: what the items ahead of a landing leave to it."""
    blocks, times, _ = kept_rows(files)
    return held._replace(
        rows={layer: held.rows.get(layer, set()) | blocks.get(layer, set()) for layer in {*held.rows, *blocks}},
        times={layer: fold_times(held.times.get(layer, {}), times.get(layer, {})) for layer in {*held.times, *times}})


def carry(base: str, ahead: list[str]) -> int:
    """`--carry` (the module docstring): writes the pending files of what main's runs kept and neither the
    records of `base` hold nor an item `ahead` or this one carries, and the mark of what was read, and prints
    them, one a line; the rest is said on stderr. 2 where the runs were not all read, and
    `hosted_artifacts.EXIT_LOST`, with nothing written, where some can be read no more."""
    import hosted_artifacts  # noqa: PLC0415 -- the landing's reader of GitHub; no lane's reading needs it
    import lane_verdicts  # noqa: PLC0415 -- the workflows `--gather` reads

    kind = hosted_artifacts.Kind(HOSTED_NAME, ".txt", 512, 64 << 20, HOSTED_DAYS, lane_verdicts.WORKFLOWS,
                                 "Take the rows of each run again with `python3 scripts/lib/test_sets.py --harvest <run>`")
    try:
        since = hosted_artifacts.read_since(kind, base, ahead)
        counted = with_pended(records_at(ROOT, base), pended_at(list(since.counted), git_out))
        held = with_pended(counted, pended_at(ahead, git_out))
        kept = hosted_artifacts.kept_by_main(kind, since.at)
    except hosted_artifacts.Lost as why:
        print(f"test-sets: {why}", file=sys.stderr)
        return hosted_artifacts.EXIT_LOST
    except (hosted_artifacts.Refused, ValueError) as why:
        print(f"test-sets: {why}", file=sys.stderr)
        return 2
    blocks, times, unread = kept_rows({f"run artifact {one}, {name}": text for (one, name), text in kept.files.items()})
    for line in kept.left + unread:
        print(f"test-sets: {line}", file=sys.stderr)
    grown, late = lacked(blocks, times, held)
    for path in write_pending(PENDING_DIR, grown) + write_times_pending(PENDING_DIR / TIMES_DIR.name, late):
        print(path.relative_to(ROOT).as_posix(), flush=True)
    # What an item the mark does not count on carries is lost with it, and a file that does not read was
    # not read, so no mark says either was.
    if not unread and (grown, late) == lacked(blocks, times, counted):
        for path in hosted_artifacts.write_mark(ROOT, kind, since.at, kept.through, bool(grown or late)):
            print(path, flush=True)
    return 2 if kept.left or unread else 0


def pend_kept(root: pathlib.Path, rev: str, records: pathlib.Path, pending: pathlib.Path) -> int:
    """Pend the tests the logs the clone's receipts of runs at `rev` keep (`gate_ledger.kept_logs`)
    printed, as `--pend` pends a log: a lane runner that keeps its call's log (`dll_lanes.py`,
    `scripts/postsubmit.sh`) runs in a tree of its own, so its rows are pended here, in the branch
    that lands them. `rev` must be HEAD or an ancestor of it: the records are of the tree that
    lands, and rows of a commit off its line could name tests it never had."""
    import gate_ledger  # noqa: PLC0415 -- the store is read only here

    try:
        sha = gate_ledger.resolve(root, rev)
        on_line = gate_ledger.is_ancestor(root, sha, gate_ledger.resolve(root, "HEAD"))
        logs = gate_ledger.kept_logs(root, sha) if on_line else []
    except gate_ledger.LedgerError as err:
        print(f"test-sets: {err}", file=sys.stderr)
        return 2
    return pend_kept_texts(rev, sha, on_line, [log.read_text(encoding="utf-8", errors="replace") for log in logs],
                           records, pending)


def pend_kept_texts(rev: str, sha: str, on_line: bool, texts: list[str], records: pathlib.Path,
                    pending: pathlib.Path) -> int:
    """`pend_kept`'s judgement of what the store gave it: the commit `rev` names (`sha`), whether
    it is HEAD or an ancestor (`on_line`), and the texts of the logs its receipts keep."""
    if not on_line:
        print(f"test-sets: {rev} is not HEAD or an ancestor of it; its rows are not this line's",
              file=sys.stderr)
        return 2
    if not texts:
        print(f"test-sets: no receipt of a run at {sha[:12]} keeps a log", file=sys.stderr)
        return 1
    findings, written = pend_logs(texts, records, pending)
    print(f"test-sets: {len(texts)} kept log(s) of runs at {sha[:12]} read")
    for path in written:
        print(f"test-sets: pending {path}")
    for line in findings:
        print(f"test-sets: FAIL {line}")
    return 1 if findings else 0


def time_value(value: str) -> bool:
    """Whether `value` is a timing row's value, `<stamp> <seconds>`."""
    stamp, _, seconds = value.partition(" ")
    return bool(_STAMP.match(stamp) and _SECONDS.match(seconds))


def timed_lines(layer: str, tier: str, rows: dict[str, str]) -> str:
    return "".join(f"{TIMED}: {layer} {tier} {key} {value}\n" for key, value in sorted(rows.items()))

def times_from_log(text: str) -> dict[str, dict[str, str]]:
    """The timing rows of each layer a run's log printed (`timed_lines`), keyed `<tier>/<key>`,
    folded."""
    out: dict[str, dict[str, str]] = {}
    prefix = f"{TIMED}: "
    for line in text.splitlines():
        at = line.find(prefix)
        if at < 0:
            continue
        layer, _, rest = line[at + len(prefix):].rstrip().partition(" ")
        tier, _, rest = rest.partition(" ")
        words = rest.rsplit(" ", 2)
        if not layer or not _TIER.match(tier) or len(words) != 3 or not words[0] or " " in words[0]:
            continue
        value = f"{words[1]} {words[2]}"
        if time_value(value):
            out[layer] = fold_times(out.get(layer, {}), {f"{tier}/{words[0]}": value})
    return out

def fold_times(*tables: dict[str, str]) -> dict[str, str]:
    """The keys of every table, each with its largest value: the latest reading. A union and a
    maximum, so the order and the number of tables folded give the same answer."""
    out: dict[str, str] = {}
    for table in tables:
        for key, value in table.items():
            if key not in out or value > out[key]:
                out[key] = value
    return out


def times_rows(text: str | None) -> dict[str, str]:
    return {} if text is None else row_table.parse(text).values()


def render_times(rows: dict[str, str]) -> str:
    return row_table.render(row_table.Table(TIMES_HEADER,
                                            tuple(row_table.Row(k, rows[k]) for k in sorted(rows))))


def write_times_pending(directory: pathlib.Path, timed: dict[str, dict[str, str]]) -> list[pathlib.Path]:
    """One pending file a layer under `directory`, named by its rows (`write_pending`)."""
    written = []
    for layer, rows in sorted(timed.items()):
        if not rows:
            continue
        directory.mkdir(parents=True, exist_ok=True)
        path = directory / pending_name(layer, {f"{k}={v}" for k, v in rows.items()})
        path.write_text(render_times(rows), encoding="utf-8")
        written.append(path)
    return written


def timed(records: pathlib.Path, layer: str) -> dict[str, dict[str, float]]:
    """The seconds of each key of a layer by the tier it was read on: its times record and pending
    files, folded."""
    texts = [records / "times" / f"{layer}.txt",
             *sorted((records / "pending" / "times").glob(f"{layer}.*.txt"))]
    return tiers_of(fold_times(*(times_rows(p.read_text(encoding="utf-8")) for p in texts if p.is_file())))


def tiers_of(rows: dict[str, str]) -> dict[str, dict[str, float]]:
    """The seconds of each key of timing rows (`<tier>/<key>` = `<stamp> <seconds>`) by tier."""
    out: dict[str, dict[str, float]] = {}
    for row_key, value in rows.items():
        tier, _, key = row_key.partition("/")
        out.setdefault(tier, {})[key] = float(value.partition(" ")[2])
    return out


def ratios(by_tier: dict[str, dict[str, float]], tier: str) -> dict[str, tuple[float, int]]:
    """For each other tier that shares a key with `tier`: how many seconds on `tier` one second
    there is, the median over the shared keys, and how many keys it shares. A tier that shares
    none has no ratio, and nothing of it is used."""
    mine = by_tier.get(tier, {})
    out = {}
    for other, theirs in by_tier.items():
        if other == tier:
            continue
        shared = sorted(mine[k] / theirs[k] for k in mine.keys() & theirs.keys() if theirs[k] > 0)
        if shared:
            mid = len(shared) // 2
            median = shared[mid] if len(shared) % 2 else (shared[mid - 1] + shared[mid]) / 2
            out[other] = (median, len(shared))
    return out


def weights(records: pathlib.Path, layer: str, tier: str, same_tier: bool = False,
            by_tier: dict[str, dict[str, float]] | None = None) -> dict[str, float]:
    """The seconds of each key of a layer on `tier`: its own reading there, and, unless
    `same_tier`, a key `tier` has not read scaled from the tier that shares the most keys with
    `tier` (by name when two share as many) among those that read it (`ratios`)."""
    by_tier = timed(records, layer) if by_tier is None else by_tier
    out = dict(by_tier.get(tier, {}))
    if same_tier:
        return out
    scale = ratios(by_tier, tier)
    order = sorted(scale, key=lambda o: (-scale[o][1], o))
    for other in order:
        for key, seconds in by_tier[other].items():
            out.setdefault(key, seconds * scale[other][0])
    return out

def timed_report(records: pathlib.Path, layer: str, tier: str,
                 same_tier: bool = False) -> tuple[str, str]:
    """`--timed`: a line a piece, `<key> <whole seconds, rounded up>`, in key order (`weights`),
    and a line for each ratio it scaled by, for stderr."""
    by_tier = timed(records, layer)
    rows = weights(records, layer, tier, same_tier, by_tier)
    said = "" if same_tier else "".join(
        f"test-sets: {layer}: {other} scaled to {tier} by {r:.3f} over {n} shared key(s)\n"
        for other, (r, n) in sorted(ratios(by_tier, tier).items()))
    return "".join(f"{key} {math.ceil(seconds)}\n" for key, seconds in sorted(rows.items())
                   if not key.startswith(lane_times.PLAN)), said


# ---------------------------------------------------------------------------
# the count of a sharded lane's jobs
# ---------------------------------------------------------------------------


class Counted(NamedTuple):
    """A lane whose count of hosted jobs is derived from its record of times (`lane_times.jobs`): the stem of the
    variables its shards are named by (`<stem>_SHARDS`, `<stem>_SHARD`), and the output of the plan job its matrix
    reads. What a job of it may take is `lane_times.BUDGETS`'."""
    lane: str
    stem: str
    output: str

    @property
    def budget(self) -> lane_times.Budget:
        return lane_times.BUDGETS[self.lane]

    @property
    def path(self) -> str:
        return f"{_SHARDS_DIR}{self.lane}.txt"

    @property
    def times(self) -> str:
        return f"deploy/test-sets/times/{self.lane}.txt"

    @property
    def matrix(self) -> str:
        return "${{ fromJSON(needs.plan.outputs.%s) }}" % self.output

    @property
    def list_call(self) -> str:
        """What the plan job's step runs to write that output."""
        return f"scripts/lib/test_sets.py --shards {self.lane} --list"


_SHARDS_DIR = "deploy/test-sets/shards/"
CENSUS_LANE = "C1cn"
#: The lanes whose jobs are counted.
COUNTED = (
    Counted("C1bf", "WZ_ALLFEAT", "allfeat_shards"),
    Counted("C1bnl", "WZ_LEGS", "legs_shards"),
    Counted("C1bzr", "WZ_DOCS", "docs_shards"),
    Counted(CENSUS_LANE, "WZ_CENSUS", "census_shards"),
    Counted("Vmiri", "WZ_VMIRI", "miri_shards"),
)


def counted_lane(name: str) -> Counted:
    return next(lane for lane in COUNTED if lane.lane == name)


#: The tier those jobs run on: `hosted-$ImageOS` of their `runs-on: ubuntu-22.04`.
SHARD_TIER = "hosted-ubuntu22"
#: The table of the legs and the crate rows the census is weighed over (`census_weights` in
#: nondefault-tests-census.sh).
LEGS_TABLE = "scripts/lib/nondefault_test_legs.toml"
CENSUS_WEIGHTS = "scripts/lib/c1cn_census_weights.tsv"
SHARDS_HEADER = ("# How many jobs a sharded lane runs as on a tier: \"<tier>\" = \"<jobs>\"",
                 "# (scripts/lib/test_sets.py, \"The jobs of a sharded lane\"). Written by the landing queue's",
                 "# lane-shards action; the workflow's plan job reads it for the matrix of the lane's job.")
#: How many jobs a matrix has, as GitHub puts it in: the count its shards are given.
JOB_TOTAL = "${{ strategy.job-total }}"
#: The command of the landing's action that writes the counts.
COUNT_RUN = "python3 -I scripts/lib/test_sets.py --shards --write"
_WORKFLOWS = re.compile(r"^\.github/workflows/[^/]+\.ya?ml$")
_JOB = re.compile(r"^  ([A-Za-z0-9_-]+):\s*$")
_SHARD_LIST = re.compile(r"^\s+shard:\s*(.*?)\s*$")


def census_units(legs_text: str, weights_text: str, timed_rows: dict[str, str]
                 ) -> tuple[list[tuple[str, str, list[str]]], dict[str, int]]:
    """The census's units and the weights a census job deals them by, as nondefault-tests-census.sh
    lists them (`census_units`) and weighs them (`census_weights`): a population a crate, each at
    its time on SHARD_TIER, rounded up, before the crate rows. The times of the legs, which the
    record holds from when the census listed them itself, are read by none of the two. The crates are
    those the legs, the record's populations and the crate rows name: the members are cargo's to say,
    and the one way a member is missed here is a crate with a non-default feature that none of the
    three names yet."""
    crate_rows = census_shard_plan.read_weights(weights_text)
    population = census_shard_plan.POPULATION
    seconds = {key: math.ceil(value) for key, value in
               weights(RECORD_DIR, CENSUS_LANE, SHARD_TIER, by_tier=tiers_of(timed_rows)).items()
               if key.endswith(population)}
    crates = ({leg.package for leg in row_table.legs(row_table.parse(legs_text))}
              | {key[:-len(population)] for key in seconds}
              | {name for name in crate_rows if ":" not in name})
    return [(f"pop-{crate}", crate, [f"{crate}{population}"]) for crate in sorted(crates)], {**crate_rows, **seconds}


def shard_jobs(path: str, text: str, stem: str) -> list[tuple[str, str, int | None, str | None, int]]:
    """The jobs of a workflow that state a lane's count of shards: (job, its `<stem>_SHARDS` as written,
    its `timeout-minutes`, its matrix's `shard` as written, its first line), read from the text."""
    lines = text.split("\n")
    count = re.compile(rf"^\s+{stem}_SHARDS:\s*(.*?)\s*$")
    out = []
    for number, line in enumerate(lines):
        stated = count.match(line)
        if not stated:
            continue
        start = next((n for n in range(number, -1, -1) if _JOB.match(lines[n])), 0)
        end = next((n for n in range(number + 1, len(lines)) if _JOB.match(lines[n])
                    or (lines[n][:1].strip() and not lines[n].startswith("#"))), len(lines))
        block = lines[start:end]
        minutes = next((int(m.group(1)) for b in block
                        if (m := re.match(r"^\s+timeout-minutes:\s*(\d+)\s*$", b))), None)
        listed = next((m.group(1) for b in block if (m := _SHARD_LIST.match(b))), None)
        job = _JOB.match(lines[start])
        out.append((job.group(1) if job else "?", stated.group(1).strip("\"'"), minutes, listed, start + 1))
    return out


def stated_count(text: str) -> int | None:
    """The count a shards file `text` states, or None when it is not in its form: one row,
    `"<SHARD_TIER>" = "<jobs>"`, a count of at least one."""
    try:
        table = row_table.parse(text)
    except ValueError:
        return None
    stated = table.values().get(SHARD_TIER, "")
    if [row.key for row in table.rows] != [SHARD_TIER] or not stated.isdigit() or not stated.isascii():
        return None
    return int(stated) if int(stated) >= 1 else None


def shard_rows(text: str) -> list[int] | None:
    """The shards a lane's matrix takes from its shards file `text`: 0 to its count less one."""
    count = stated_count(text)
    return None if count is None else list(range(count))


def git_show(root: pathlib.Path, rev: str, rel: str) -> tuple[str | None, str]:
    """The text of the file `rel` of commit `rev`, and what git says where it has none."""
    shown = subprocess.run(["git", "show", f"{rev}:{rel}"], cwd=root, capture_output=True, text=True, check=False)
    return (shown.stdout if shown.returncode == 0 else None), shown.stderr.strip()


def git_holds(root: pathlib.Path, rev: str, rel: str) -> bool | None:
    """Whether commit `rev` holds the file `rel`; None where git cannot read the commit."""
    listed = subprocess.run(["git", "ls-tree", "--name-only", rev, "--", rel], cwd=root, capture_output=True,
                            text=True, check=False)
    return bool(listed.stdout.strip()) if listed.returncode == 0 else None


def shard_rows_at(root: pathlib.Path, lane: Counted, rev: str | None,
                  show: Callable[[pathlib.Path, str, str], tuple[str | None, str]] = git_show,
                  holds: Callable[[pathlib.Path, str, str], bool | None] = git_holds) -> list[int] | str:
    """`shard_rows` of the lane's shards file of commit `rev`, read by `show`, or of the checkout's for None, or
    why it cannot be read. A commit from before the lane was counted holds no file (`holds`), and its shards are
    the checkout's: a count decides how many jobs share the pieces, never which run."""
    path = root / lane.path
    where = lane.path
    if rev is not None and holds(root, rev, lane.path) is not False:
        text, why = show(root, rev, lane.path)
        where = f"{lane.path} of {rev}"
        if text is None:
            return f"{where} does not read: {why}"
    elif path.is_file():
        text = path.read_text(encoding="utf-8")
    else:
        return f"{lane.path} is not there"
    rows = shard_rows(text)
    return rows if rows is not None else f"{where}: its one row is not \"{SHARD_TIER}\" = \"<jobs>\""


def lane_times_rows(files: dict[str, str], lane: Counted) -> dict[str, str]:
    """The lane's rows of times `files` holds, its record's and its pending files' folded."""
    pending = f"deploy/test-sets/pending/times/{lane.lane}."
    return fold_times(*(times_rows(text) for rel, text in sorted(files.items())
                        if rel == lane.times or (rel.startswith(pending) and rel.endswith(".txt"))))


def lane_count(files: dict[str, str], lane: Counted) -> int | str | None:
    """The count of the lane's jobs, from the texts `files` holds, held to the count its shards file states
    (`lane_times.kept`); why no count fits it; or None where no run on the tier has said one, and the count its
    shards file states is the one it starts from. The census's units are the tree's to say, so its count moves with the
    change that adds one. Any other lane's pieces are listed by a program that asks cargo, so its shards say how many
    jobs the deal they make takes (`lane_times.plan_lines`)."""
    rows = lane_times_rows(files, lane)
    if lane.lane == CENSUS_LANE:
        for rel in (LEGS_TABLE, CENSUS_WEIGHTS):
            if rel not in files:
                return f"{rel} is not there to derive the census's count from"
        try:
            units, seconds = census_units(files[LEGS_TABLE], files[CENSUS_WEIGHTS], rows)
        except ValueError as err:
            return f"the census's units do not read: {err}"
        cost = census_shard_plan.unit_costs(units, seconds, [])
        fits, roomy = (lane_times.jobs(list(cost.values()), lambda count: census_shard_plan.heaviest(cost, count),
                                       lane.budget.holds * share) or 0 for share in (1, lane_times.SHRINK))
    else:
        said = [rows.get(f"{SHARD_TIER}/{key}", "").partition(" ")[2] for key in (lane_times.JOBS, lane_times.ROOMY)]
        if not all(said):
            return None
        fits, roomy = (int(float(value)) for value in said)
    if not fits:
        return (f"a piece of the lane is past the {lane.budget.holds:.0f} s a job of it holds, and no count of jobs fits "
                "it: cut the piece")
    return lane_times.kept(fits, roomy, stated_count(files[lane.path]) if lane.path in files else None)


def render_shards(count: int) -> str:
    return row_table.render(row_table.Table(SHARDS_HEADER, (row_table.Row(SHARD_TIER, str(count)),)))


def shard_findings(files: dict[str, str], lane: Counted, owed: bool = False) -> list[str]:
    """The lane's count of jobs: its shards file states the count its record gives (`lane_count`), and the one
    workflow job that states a count of its shards takes them from the plan job's reading of that file and the
    count from its own rows, and has the timeout the count is of. `owed` says the queue writes the count again
    before anything reads it, so one the record has moved past is no finding."""
    jobs = [(rel, *job) for rel in sorted(files) if _WORKFLOWS.match(rel)
            for job in shard_jobs(rel, files[rel], lane.stem)]
    if lane.path not in files and not jobs:
        return []
    write = "run `python3 scripts/lib/test_sets.py --shards --write`"
    if lane.path not in files:
        return [f"{jobs[0][0]}:{jobs[0][5]}: the job {jobs[0][1]} states a count of shards of {lane.lane} and "
                f"{lane.path} derives none: {write}"]
    count = stated_count(files[lane.path])
    if count is None:
        return [f"{lane.path}: its one row is \"{SHARD_TIER}\" = \"<jobs>\", a count of at least one: {write}"]
    findings = []
    derived = lane_count(files, lane)
    if isinstance(derived, str):
        findings.append(f"{lane.path}: {derived}")
    elif derived is not None and derived != count and not owed:
        findings.append(f"{lane.path}: states {count} job(s), and the record gives {derived}, "
                        f"{lane.budget.holds:.0f} s of pieces to a job: {write}")
    if len(jobs) != 1:
        findings.append(f"{len(jobs)} workflow job(s) state a count of {lane.lane}'s shards ({lane.stem}_SHARDS), and "
                        f"{lane.path} is the count of one")
    for rel, job, shards, minutes, listed, line in jobs:
        where = f"{rel}:{line}: the job {job}"
        # A count or a list written in the workflow is a second copy of the file's, which two
        # changes that move the count each move, and then neither merges.
        if shards != JOB_TOTAL:
            findings.append(f"{where} states {lane.stem}_SHARDS {shards!r}, not {JOB_TOTAL}: the count is "
                            f"its own rows', which the plan job reads from {lane.path}")
        if listed != lane.matrix:
            shown = "no shards" if listed is None else f"its shards as {listed}"
            findings.append(f"{where} lists {shown}, not {lane.matrix}: the plan job's reading of "
                            f"{lane.path} ({lane.list_call})")
        if minutes is None or minutes * 60 != lane.budget.limit:
            findings.append(f"{where} has timeout-minutes {minutes}, and the count is derived for a job "
                            f"of {lane.budget.limit // 60} minutes (lane_times.BUDGETS)")
    return findings


def shard_texts(root: pathlib.Path) -> dict[str, str]:
    """The files the counts are derived from, as the checkout at `root` holds them."""
    pending = root / "deploy" / "test-sets" / "pending" / "times"
    paths = [root / LEGS_TABLE, root / CENSUS_WEIGHTS]
    for lane in COUNTED:
        paths += [root / lane.path, root / lane.times, *sorted(pending.glob(f"{lane.lane}.*.txt"))]
    return {p.relative_to(root).as_posix(): p.read_text(encoding="utf-8") for p in paths if p.is_file()}


def write_shards(root: pathlib.Path) -> list[str]:
    """Write each lane's count of jobs, derived from the checkout at `root`; what was written. A lane no count fits
    keeps the one in force, which `shard_findings` names: a landing that files a time does not wait on it."""
    files = shard_texts(root)
    said = []
    for lane in COUNTED:
        derived = lane_count(files, lane)
        if isinstance(derived, str):
            said.append(f"{lane.lane}: its count stays as it is: {derived}")
            continue
        if derived is not None:
            target = root / lane.path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(render_shards(derived), encoding="utf-8")
        said.append(count_said(lane, derived))
    return said


#: Why a lane's count is the one it started from.
UNSAID = f"no run on {SHARD_TIER} has said how many jobs it takes ({lane_times.JOBS})"


def count_said(lane: Counted, count: int | None) -> str:
    if count is None:
        return f"{lane.lane}: its count stays as it is: {UNSAID}"
    return f"{lane.lane}: {count} job(s) on {SHARD_TIER}, {lane.budget.holds:.0f} s of pieces to a job"


def file_pending(pending: pathlib.Path, records: pathlib.Path) -> tuple[list[str], list[str]]:
    """File every pending file into its layer's record and delete it: (what it filed, findings).
    A layer's record becomes its rows and the grown ones less the names removed.toml lets it drop,
    a union and a difference, so the order the files are filed in, and how many landings they
    came in, give the same record. A gone row whose name has no removed row is a finding, and then
    nothing is filed."""
    removed_path = records / "removed.toml"
    removed = row_table.parse(removed_path.read_text(encoding="utf-8")).values() \
        if removed_path.is_file() else {}
    grown_files = sorted(pending.glob("*.txt")) if pending.is_dir() else []
    gone_files = sorted((pending / GONE_DIR).glob("*.txt")) if (pending / GONE_DIR).is_dir() else []
    findings = []
    for path in gone_files:
        layer = path.name.rsplit(".", 2)[0]
        let_go = removed_names(removed, layer)
        for key in sorted(record_rows(path.read_text(encoding="utf-8"))):
            name = key.partition(SEP)[2]
            if name not in let_go:
                findings.append(f"{layer}: {name} went (pending/{GONE_DIR}/{path.name}) and "
                                f"deploy/test-sets/removed.toml has no row \"{layer}{SEP}{name}\"")
    if findings:
        return [], findings
    said = []
    grown: dict[str, set[str]] = {}
    for path in grown_files:
        grown.setdefault(path.name.rsplit(".", 2)[0], set()).update(
            record_rows(path.read_text(encoding="utf-8")))
    layers = set(grown) | {p.name.rsplit(".", 2)[0] for p in gone_files}
    for layer in sorted(layers):
        target = records / f"{layer}.txt"
        old = record_rows(target.read_text(encoding="utf-8")) if target.is_file() else set()
        let_go = removed_names(removed, layer)
        new = {row for row in old | grown.get(layer, set()) if row.partition(SEP)[2] not in let_go}
        records.mkdir(parents=True, exist_ok=True)
        target.write_text(render_record(new), encoding="utf-8")
        said.append(f"{layer}: {len(new - old)} name(s) filed, {len(old - new)} let go")
    for path in grown_files + gone_files:
        path.unlink()
    times = pending / "times"
    for path in sorted(times.glob("*.txt")) if times.is_dir() else []:
        layer = path.name.rsplit(".", 2)[0]
        target = records / "times" / f"{layer}.txt"
        old_times = times_rows(target.read_text(encoding="utf-8")) if target.is_file() else {}
        folded = fold_times(old_times, times_rows(path.read_text(encoding="utf-8")))
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(render_times(folded), encoding="utf-8")
        path.unlink()
        said.append(f"{layer}: {sum(old_times.get(k) != v for k, v in folded.items())} timing(s) "
                    f"filed from times/{path.name}")
    return said, findings
def recorded(records: pathlib.Path, layer: str) -> set[str]:
    """The names a layer's record and its pending files hold, less the names removed.toml lets go:
    what the tree says the layer's legs run, read without running them."""
    texts = [records / f"{layer}.txt", *sorted((records / "pending").glob(f"{layer}.*.txt"))]
    names = {key.partition(SEP)[2] for path in texts if path.is_file()
             for key in record_rows(path.read_text(encoding="utf-8"))}
    removed = records / "removed.toml"
    gone = set()
    if removed.is_file():
        gone = {row.key.partition(SEP)[2]
                for row in row_table.parse(removed.read_text(encoding="utf-8")).rows
                if row.key.partition(SEP)[0] == escape(layer)}
    return names - gone


# ---------------------------------------------------------------------------
# reach: an ignored test is run by a layer only where a record holds its name
# ---------------------------------------------------------------------------

#: The helper a test runs one test of its own binary through as a child process
#: (`wz-host-test-support`): the one call whose literal argument names the child, so that a run
#: of the parent is a run of the child.
CHILD_HELPER = "child_test"
WORKSPACE = "Cargo.toml"
_ATTR = re.compile(r"#\s*\[")
_IS_TEST = re.compile(r"#\s*\[\s*(?:[A-Za-z_][A-Za-z0-9_]*\s*::\s*)*test\s*(?:\]|\()")
_IS_IGNORE = re.compile(r"#\s*\[\s*(?:ignore\b|cfg_attr\s*\(.*\bignore\b)", re.S)
_FN_AFTER = re.compile(r"(?:pub(?:\s*\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?"
                       r"(?:extern\s+\S*\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)")
_MOD_BEFORE = re.compile(r"\bmod\s+([A-Za-z_][A-Za-z0-9_]*)\s*\Z")
_FN_NAME = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)")
_SCOPE_MARK = re.compile(r"[{}()\[\];]")
_CHILD_CALL = re.compile(rf"\b{CHILD_HELPER}\s*\(")
_RUST_STRING = re.compile(r'\s*"((?:\\.|[^"\\])*)"')
_REACH_GREP = rf"#\s*\[\s*ignore|cfg_attr\s*\(.*\bignore\b|\b{CHILD_HELPER}\s*\("


class Ignored(NamedTuple):
    """An ignored test of a package of the workspace."""

    package: str
    #: the file, from the repository's root
    file: str
    #: the inline modules around it and its name, `::`-joined: a file's own module is not read,
    #: since a `#[path]` names it as the including file likes
    path: str
    line: int
    #: the keys `<stem>|<target>` a cargo run of the file's binary prints (`test_legs.binaries`)
    keys: frozenset[str]
    #: the modules the file's place under its target names (`file_modules`)
    modules: tuple[str, ...] = ()

    @property
    def id(self) -> str:
        return f"{self.package}/{self.file}:{self.path}"


class ChildRun(NamedTuple):
    """A call of `CHILD_HELPER`: the test whose body makes it and the child it names."""

    package: str
    file: str
    #: the inline path of the fn whose body makes the call, empty for a call in no fn
    parent: str
    #: the test path the call's literal names, empty for an argument that is no literal
    child: str
    keys: frozenset[str]


def _bracket_end(code: str, start: int) -> int:
    """The offset past the bracket that closes the one at `start`."""
    opened = code[start]
    closing = {"[": "]", "(": ")", "{": "}"}[opened]
    depth = 0
    for m in re.compile(rf"[\{opened}\{closing}]").finditer(code, start):
        depth += 1 if m.group() == opened else -1
        if depth == 0:
            return m.end()
    return len(code)


def _attribute_runs(code: str) -> Iterator[tuple[list[tuple[int, int]], int]]:
    """The spans of the attributes of each run of them, and where what they are on begins."""
    at = 0
    while (m := _ATTR.search(code, at)) is not None:
        spans: list[tuple[int, int]] = []
        end = m.start()
        while (a := _ATTR.match(code, end)) is not None:
            end = _bracket_end(code, a.end() - 1)
            spans.append((a.start(), end))
            while end < len(code) and code[end].isspace():
                end += 1
        yield spans, end
        at = max(end, m.end())


def _scopes_at(code: str, marks: Iterable[int]) -> dict[int, tuple[tuple[str, str] | None, ...]]:
    """The scopes open at each offset of `marks`, the outermost first: a `mod X {` or a fn's body, by
    its kind and name, None for any other brace."""
    fns = [(f.start(), f.group(1)) for f in _FN_NAME.finditer(code)]
    wanted = sorted(set(marks))
    out: dict[int, tuple[tuple[str, str] | None, ...]] = {}
    scopes: list[tuple[str, str] | None] = []
    # A `;` between parentheses or brackets (`[u8; 4]`) ends no item, so it does not part a fn from
    # its body.
    depth, outer = 0, []
    last_stop, fn_i, at = -1, 0, 0
    for m in _SCOPE_MARK.finditer(code):
        k, ch = m.start(), m.group()
        while at < len(wanted) and wanted[at] <= k:
            out[wanted[at]] = tuple(scopes)
            at += 1
        if ch == "{":
            while fn_i < len(fns) and fns[fn_i][0] < k:
                fn_i += 1
            mod = _MOD_BEFORE.search(code, max(0, k - 256), k)
            if mod is not None:
                scopes.append(("mod", mod.group(1)))
            elif fn_i and fns[fn_i - 1][0] > last_stop:
                scopes.append(("fn", fns[fn_i - 1][1]))
            else:
                scopes.append(None)
            outer.append(depth)
            depth, last_stop = 0, k
        elif ch == "}":
            if scopes:
                scopes.pop()
                depth = outer.pop()
            last_stop = k
        elif ch == ";":
            if depth == 0:
                last_stop = k
        else:
            depth = depth + 1 if ch in "([" else max(0, depth - 1)
    out.update((k, tuple(scopes)) for k in wanted[at:])
    return out


def _modules_in(scopes: tuple[tuple[str, str] | None, ...]) -> list[str]:
    return [s[1] for s in scopes if s is not None and s[0] == "mod"]


def _marked_tests(code: str) -> dict[int, tuple[str, bool]]:
    """Each test of a blanked Rust text by the offset of its name: the name, and whether it is ignored."""
    out: dict[int, tuple[str, bool]] = {}
    for spans, end in _attribute_runs(code):
        fn = _FN_AFTER.match(code, end)
        if fn is not None and any(_IS_TEST.match(code, a, b) for a, b in spans):
            out[fn.start(1)] = (fn.group(1), any(_IS_IGNORE.match(code, a, b) for a, b in spans))
    return out


def rust_items(raw: str) -> tuple[list[tuple[str, int]], list[tuple[str, str]]]:
    """The ignored tests of a Rust text as (inline path, line), and each call of `CHILD_HELPER` as
    (the inline path of the fn whose body makes it, the child its literal names). Read from the
    comment- and string-blanked view, which keeps every offset (`crossimpl_corpus.strip_code`), so
    neither a literal nor a comment opens a scope or an attribute."""
    import crossimpl_corpus  # noqa: PLC0415 -- the one Rust blanker

    code = crossimpl_corpus.strip_code(raw)
    marked = {k: name for k, (name, ignored) in _marked_tests(code).items() if ignored}
    children = {c.start(): c.end() for c in _CHILD_CALL.finditer(code)}
    at = _scopes_at(code, [*marked, *children])
    tests = [("::".join([*_modules_in(at[k]), name]), code.count("\n", 0, k) + 1) for k, name in sorted(marked.items())]
    calls: list[tuple[str, str]] = []
    for k, end in sorted(children.items()):
        lit = _RUST_STRING.match(raw, end)
        inner = max((i for i, s in enumerate(at[k]) if s is not None and s[0] == "fn"), default=None)
        parent = "" if inner is None else "::".join([*_modules_in(at[k][:inner]), at[k][inner][1]])
        calls.append((parent, lit.group(1) if lit else ""))
    return tests, calls


def manifest_tables(text: str) -> list[tuple[str, dict[str, str]]]:
    """Each table of a Cargo manifest, in order, with its keys whose values are plain strings or
    booleans (as the words `true`, `false`)."""
    out: list[tuple[str, dict[str, str]]] = []
    for line in text.splitlines():
        s = line.strip()
        head = re.match(r"^\[\[?\s*([^\]]+?)\s*\]\]?\s*(?:#.*)?$", s)
        if head:
            out.append((head.group(1), {}))
            continue
        kv = re.match(r'^([A-Za-z0-9_-]+)\s*=\s*(?:"([^"]*)"|(true|false))\s*(?:#.*)?$', s)
        if kv and out:
            out[-1][1][kv.group(1)] = kv.group(2) if kv.group(2) is not None else kv.group(3)
    return out


def workspace_members(text: str) -> list[str]:
    """The member directories the workspace's manifest lists, from the root."""
    m = re.search(r"^members\s*=\s*\[(.*?)^\]", text, re.M | re.S)
    if not m:
        return []
    body = "\n".join(line.split("#", 1)[0] for line in m.group(1).splitlines())
    return re.findall(r'"([^"]+)"', body)


class Package(NamedTuple):
    name: str
    #: its directory, from the repository's root
    root: str
    #: the stem its library's test binary prints, and the target path cargo names it by
    lib: tuple[str, str]
    #: the stem of each test target, by the target's path from `root`
    tests: dict[str, str]
    #: whether the library is built as a test (`[lib] test = false` says it is not)
    lib_tested: bool = True


def manifest_package(root_dir: str, manifest: str) -> Package | None:
    """The package a member's manifest declares, or None for one that declares none."""
    tables = manifest_tables(manifest)
    pkg = next((keys for name, keys in tables if name == "package"), {})
    if "name" not in pkg:
        return None
    lib = next((keys for name, keys in tables if name == "lib"), {})
    tests = {keys["path"]: keys["name"] for name, keys in tables if name == "test" and "path" in keys and "name" in keys}
    return Package(pkg["name"], root_dir, ((lib.get("name") or pkg["name"]).replace("-", "_"),
                                           lib.get("path", "src/lib.rs")), tests, lib.get("test") != "false")


def binary_keys(pkg: Package, rel: str) -> frozenset[str]:
    """The keys of the binaries a file of `pkg` (`rel` from its root) is built into, as a run
    prints them: the library's and a main's for a file under `src/`, a bin's under `src/bin/`, a
    test target's under `tests/`, none for any other place; each as cargo names it and as a run of
    the binary by itself does (`<stem>|bin`, `test_legs.binary_key`)."""
    parts = rel.split("/")
    if parts[0] == "tests" and len(parts) >= 2:
        target = rel if len(parts) == 2 else f"tests/{parts[1]}/main.rs"
        built = {(pkg.tests.get(target) or (parts[1].removesuffix(".rs") if len(parts) == 2 else parts[1]), target)}
    elif parts[0] == "src" and len(parts) >= 3 and parts[1] == "bin":
        built = {(parts[2].removesuffix(".rs"), rel if len(parts) == 3 else f"src/bin/{parts[2]}/main.rs")}
    elif parts[0] == "src":
        built = {pkg.lib, (pkg.name, "src/main.rs")}
    else:
        return frozenset()
    named = {(stem.replace("-", "_"), target) for stem, target in built}
    return frozenset({f"{stem}|{target}" for stem, target in named} | {f"{stem}|bin" for stem, _ in named})


def _all_keys(pkg: Package, files: list[str]) -> set[str]:
    """Every key a binary of `pkg` prints, from the files its tree holds (`files` from its root)."""
    out = {f"{pkg.lib[0]}|{pkg.lib[1]}", f"{pkg.lib[0]}|bin"} if pkg.lib_tested and pkg.lib[1] in files else set()
    for rel in files:
        parts = rel.split("/")
        if rel == "src/main.rs" or (parts[0] == "tests" and (len(parts) == 2 and rel.endswith(".rs")
                                                         or len(parts) == 3 and parts[2] == "main.rs")) \
                or (parts[0] == "src" and len(parts) >= 3 and parts[1] == "bin"
                    and (len(parts) == 3 or parts[3] == "main.rs")):
            out |= binary_keys(pkg, rel)
    return out


class _Tree:
    """The tracked files of a checkout: at a commit, as the index holds them (`rev` ":"), or as
    the worktree has them (`rev` None)."""

    def __init__(self, root: pathlib.Path, rev: str | None) -> None:
        self.root, self.rev = root, rev

    def _git(self, *args: str, data: bytes | None = None) -> bytes:
        return subprocess.run(["git", *args], cwd=self.root, check=True, input=data, stdout=subprocess.PIPE).stdout

    def listed(self, where: str) -> list[str]:
        out = (self._git("ls-files", "-z", "--cached", "--", where) if self.rev in (None, ":")
               else self._git("ls-tree", "-r", "-z", "--name-only", self.rev, "--", where))
        return [p for p in out.decode("utf-8", "replace").split("\0") if p]

    def texts(self, paths: list[str]) -> dict[str, str]:
        if self.rev is None:
            return {p: (self.root / p).read_text(encoding="utf-8", errors="replace")
                    for p in paths if (self.root / p).is_file()}
        spec = "".join(f"{self.rev}:{p}\n" if self.rev != ":" else f":{p}\n" for p in paths)
        return batch_texts(paths, self._git("cat-file", "--batch", data=spec.encode()))

    def grep(self, patterns: list[str], where: list[str], fixed: bool = True) -> list[tuple[str, str]]:
        """Each line that holds one of `patterns` in the files of the pathspecs `where`, with its path."""
        if not patterns:
            return []
        at = {None: [], ":": ["--cached"]}.get(self.rev, [self.rev])
        done = subprocess.run(["git", "grep", "-I", "-z", "-F" if fixed else "-E", "-f", "-", *at, "--", *where],
                              cwd=self.root, input="".join(f"{p}\n" for p in patterns).encode(),
                              stdout=subprocess.PIPE)
        if done.returncode > 1:
            raise subprocess.CalledProcessError(done.returncode, done.args)
        lines = [line.partition("\0") for line in done.stdout.decode("utf-8", "replace").splitlines()]
        lead = "" if self.rev in (None, ":") else f"{self.rev}:"
        return [(path.removeprefix(lead), text) for path, _, text in lines]


def workspace_packages(tree: _Tree) -> tuple[list[Package], dict[str, list[str]]]:
    """The packages of the workspace's members, and the files of each, from its root."""
    members = [m.rstrip("/") for m in workspace_members(tree.texts([WORKSPACE]).get(WORKSPACE, ""))]
    manifests = tree.texts([f"{m}/Cargo.toml" for m in members])
    packages = [p for m in members if (p := manifest_package(m, manifests.get(f"{m}/Cargo.toml", ""))) is not None]
    by_root = sorted(packages, key=lambda p: len(p.root), reverse=True)
    files_of: dict[str, list[str]] = {}
    for path in tree.listed("crates"):
        pkg = next((p for p in by_root if path.startswith(p.root + "/")), None)
        if pkg is not None:
            files_of.setdefault(pkg.name, []).append(path[len(pkg.root) + 1:])
    return packages, files_of


def alike_binaries(packages: list[Package], files_of: dict[str, list[str]]) -> dict[str, set[str]]:
    """Each key two or more packages print alike (`_all_keys`), with those packages."""
    printers: dict[str, set[str]] = {}
    for pkg in packages:
        for key in _all_keys(pkg, files_of.get(pkg.name, [])):
            printers.setdefault(key, set()).add(pkg.name)
    return {key: names for key, names in printers.items() if len(names) > 1}


def reach_items(root: pathlib.Path, rev: str) -> tuple[list[Ignored], list[ChildRun], dict[str, set[str]]]:
    """The ignored tests of every package of the workspace at `rev`, the calls of `CHILD_HELPER`,
    and each binary key two or more packages print alike, with those packages."""
    tree = _Tree(root, rev)
    packages, files_of = workspace_packages(tree)
    by_root = sorted(packages, key=lambda p: len(p.root), reverse=True)
    found = subprocess.run(["git", "grep", "-l", "-z", "-E", _REACH_GREP, rev, "--", "crates/*.rs"],
                           cwd=root, stdout=subprocess.PIPE).stdout.decode("utf-8", "replace").split("\0")
    paths = [p.removeprefix(f"{rev}:") for p in found if p]
    ignored: list[Ignored] = []
    calls: list[ChildRun] = []
    for path, text in tree.texts(paths).items():
        pkg = next((p for p in by_root if path.startswith(p.root + "/")), None)
        if pkg is None:
            continue
        rel = path[len(pkg.root) + 1:]
        keys = binary_keys(pkg, rel)
        tests, made = rust_items(text)
        ignored += [Ignored(pkg.name, path, name, line, keys, file_modules(rel)) for name, line in tests]
        calls += [ChildRun(pkg.name, path, parent, child, keys) for parent, child in made]
    return ignored, calls, alike_binaries(packages, files_of)


def alike_findings(root: pathlib.Path, rev: str | None) -> list[str]:
    """A test binary whose name two packages of the workspace give alike: a record of a run of
    several packages cannot say whose test it ran, so each package names its targets apart."""
    packages, files_of = workspace_packages(_Tree(root, rev))
    stems: dict[str, set[str]] = {}
    for key, names in alike_binaries(packages, files_of).items():
        stems.setdefault(key.partition("|")[0], set()).update(names)
    return [f"TARGET {stem}: the test binaries of {', '.join(sorted(names))} are named alike, so a record of a run "
            f"of several packages cannot say whose test it ran; name each after its package ([[test]] name)"
            for stem, names in sorted(stems.items())]


def _row_runs(rows: dict[str, set[str]], keys: frozenset[str], path: str, segments: tuple[str, ...] = ()) -> bool:
    """Whether a row under one of `keys` names a test whose path ends in `path` and, where
    `segments` are given, begins with them."""
    lead = "::".join(segments)
    return any(name == path or name.endswith(f"::{path}")
               for key in keys for name in rows.get(key, ())
               if not lead or name.startswith(f"{lead}::"))


def file_modules(rel: str) -> tuple[str, ...]:
    """The modules a file's place under its target names (`rel` from its package's root):
    `src/a/b.rs` is `a::b`, `tests/it/files/x.rs` is `files::x`, and a target's root or a
    `mod.rs` names nothing of its own."""
    parts = rel.removesuffix(".rs").split("/")
    if parts[:2] == ["src", "bin"] or parts[0] == "tests":
        under = parts[3:] if parts[0] == "src" else parts[2:]
    elif parts[0] == "src":
        under = parts[1:]
    else:
        return ()
    if under and under[-1] in ("mod", "lib", "main"):
        under = under[:-1]
    return tuple(under)


def reach(ignored: list[Ignored], calls: list[ChildRun], shared: dict[str, set[str]],
          names: set[str]) -> dict[str, str | None]:
    """Why each ignored test (by `Ignored.id`) has no run a record holds, None for one that has.
    `names` are the records' names (`<package>|<target>|<path>` of a leg whose command names one
    package, `<stem>|<target>|<path>` of any other, as written; `test_legs.judge`). A test is run
    where a name under its package's or its binary's key ends in its path; where two ignored tests
    of one binary share that path, the name must begin with the modules of its file too. A key two
    packages print alike (`it|tests/it/main.rs`) is no answer: such a row cannot say whose test
    ran. A child is run where a `CHILD_HELPER` call in its binary names it from a test that is run."""
    rows: dict[str, set[str]] = {}
    for name in names:
        first, _, rest = name.partition("|")
        target, _, path = rest.partition("|")
        rows.setdefault(f"{first}|{target}", set()).add(path)
    alike: dict[tuple[frozenset[str], str], int] = {}
    for t in ignored:
        alike[(t.keys, t.path)] = alike.get((t.keys, t.path), 0) + 1

    def own(package: str, keys: frozenset[str]) -> frozenset[str]:
        return frozenset({f"{package}|{k.partition('|')[2]}" for k in keys} | {k for k in keys if k not in shared})

    out: dict[str, str | None] = {}
    for t in ignored:
        modules = t.modules if alike[(t.keys, t.path)] > 1 else ()
        if not t.keys:
            out[t.id] = "it is in no test binary of its package (only src/ and tests/ are read)"
            continue
        if _row_runs(rows, own(t.package, t.keys), escape(t.path), modules):
            out[t.id] = None
            continue
        parents = [c for c in calls if c.package == t.package and c.keys & t.keys and c.child
                   and (c.child == t.path or c.child.endswith(f"::{t.path}"))]
        if any(c.parent and _row_runs(rows, own(c.package, c.keys), escape(c.parent)) for c in parents):
            out[t.id] = None
            continue
        blind = sorted(k for k in t.keys if k in shared and _row_runs(rows, frozenset({k}), escape(t.path), modules))
        if blind:
            out[t.id] = (f"only a command of several packages ran a test of its name, under {blind[0]}, which "
                         f"{', '.join(sorted(shared[blind[0]]))} print alike: no record row says whose test ran")
        elif parents:
            out[t.id] = (f"no record holds a run of {', '.join(sorted({c.parent or '(no fn)' for c in parents}))}, "
                         f"the test(s) that run it through {CHILD_HELPER}")
        else:
            out[t.id] = "no record holds a run of it: no leg of any layer ran it"
    return out


def reach_at(root: pathlib.Path, rev: str) -> dict[str, str | None]:
    """`reach` at `rev`, over the names its records and pending files hold."""
    import gate_ledger  # noqa: PLC0415 -- the records' reader at a commit

    ignored, calls, shared = reach_items(root, rev)
    names = {name for rows in gate_ledger.recorded_at(root, rev).values() for _, name in rows}
    return reach(ignored, calls, shared, names)



# ---------------------------------------------------------------------------
# --bootstrap: a layer's record from its legs' listings, the layer not run
# ---------------------------------------------------------------------------

# ---------------------------------------------------------------------------
# drops: a change that takes a recorded test away says why it went
# ---------------------------------------------------------------------------

#: What an item macro is given or defines: the names a macro makes are among its words.
_MACRO = re.compile(r"\b[A-Za-z_][A-Za-z0-9_]*\s*!\s*(?:[A-Za-z_][A-Za-z0-9_]*\s*)?([({\[])")
_WORD = re.compile(r"\b[A-Za-z_][A-Za-z0-9_]*")
_MOD_NAMED = re.compile(r"(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;")
_MOD_FILE = re.compile(r"\bmod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;")
_PATH_WORD = re.compile(r"\bpath\s*=")
_PATH_NAMED = re.compile(r'path\s*=\s*"([^"\n]+)"')
RECORDS_DIR = "deploy/test-sets"
#: The directories a record or a pending file stands in: `pending/gone` holds what went.
RECORDS_IN = frozenset({RECORDS_DIR, f"{RECORDS_DIR}/pending"})
_RECORDED_ROW = re.compile(r'^"(.+)" = ""$', re.MULTILINE)
REMOVED_FILE = row_table.REASONS
RUST_SOURCES = "crates/*.rs"


class RustText(NamedTuple):
    """What a Rust file says of the tests it holds."""

    #: the inline path of each test whose `fn` is in the text
    tests: frozenset[str] = frozenset()
    #: the words of the macros called or defined outside every fn, and the inline modules
    words: frozenset[str] = frozenset()
    modules: frozenset[str] = frozenset()
    #: the text of those macros, by which two copies of a file are compared
    macros: str = ""
    #: (the inline modules around it, its name, the path) of each `mod` whose file an attribute names
    named: tuple[tuple[tuple[str, ...], str, str], ...] = ()


def rust_text(raw: str) -> RustText:
    import crossimpl_corpus  # noqa: PLC0415 -- the one Rust blanker

    code = crossimpl_corpus.strip_code(raw)
    tests = {k: name for k, (name, _) in _marked_tests(code).items()}
    mods: dict[int, tuple[str, str]] = {}
    for spans, end in _attribute_runs(code):
        mod = _MOD_NAMED.match(code, end)
        paths = [p.group(1) for a, b in spans if (w := _PATH_WORD.search(code, a, b))
                 and (p := _PATH_NAMED.match(raw, w.start()))]
        if mod is not None and paths:
            mods[mod.start(1)] = (mod.group(1), paths[0])
    macros = {m.start(): m.start(1) for m in _MACRO.finditer(code)}
    at = _scopes_at(code, [*tests, *mods, *macros])
    said: list[str] = []
    past = 0
    for k, opened in sorted(macros.items()):
        if k >= past and not any(s is not None and s[0] == "fn" for s in at[k]):
            past = _bracket_end(code, opened)
            said.append(code[k:past])
    macro_text = "\n".join(said)
    return RustText(frozenset("::".join([*_modules_in(at[k]), name]) for k, name in tests.items()),
                    frozenset(_WORD.findall(macro_text)),
                    frozenset(m for scopes in at.values() for m in _modules_in(scopes)), macro_text,
                    tuple((tuple(_modules_in(at[k])), name, path) for k, (name, path) in sorted(mods.items())))


class TestPlaces:
    """Where the tests of a tree's Rust files are named: for a file, each pair of a record's
    `<package>|<target>` and the modules above the file. A file's place under its target names its
    modules (`file_modules`), and so does each `mod` whose attribute gives the file's path, in
    whichever package it stands."""

    def __init__(self, tree: _Tree) -> None:
        self.tree = tree
        packages, self.files_of = workspace_packages(tree)
        self.by_root = sorted(packages, key=lambda p: len(p.root), reverse=True)
        self.read: dict[str, RustText] = {}
        self.naming: dict[str, set[str]] = {}
        for path, line in tree.grep([r'path[[:space:]]*=[[:space:]]*"[^"]*\.rs"'], [RUST_SOURCES], fixed=False):
            for named in _PATH_NAMED.findall(line):
                self.naming.setdefault(named.rpartition("/")[2], set()).add(path)

    def text(self, path: str) -> RustText:
        if path not in self.read:
            raw = self.tree.texts([path]).get(path)
            self.read[path] = RustText() if raw is None else rust_text(raw)
        return self.read[path]

    def named_files(self, path: str) -> list[tuple[str, tuple[str, ...]]]:
        """Each file a `mod` of `path` names by an attribute, and the modules it is under there."""
        above, stem = posixpath.split(path.removesuffix(".rs"))
        out = []
        for inline, name, given in self.text(path).named:
            # Inside an inline module the path starts at that module's directory, which is under the
            # file's own name for a file that is no `mod.rs`.
            starts = {posixpath.join(above, *inline), posixpath.join(above, stem, *inline)} if inline else {above}
            out += [(posixpath.normpath(posixpath.join(start, given)), (*inline, name)) for start in sorted(starts)]
        return out

    def of(self, path: str, seen: tuple[str, ...] = ()) -> set[tuple[str, tuple[str, ...]]]:
        out: set[tuple[str, tuple[str, ...]]] = set()
        if path in seen:
            return out
        for by in sorted(self.naming.get(path.rpartition("/")[2], ())):
            for target, modules in self.named_files(by):
                if target == path:
                    out |= {(key, (*above, *modules)) for key, above in self.of(by, (*seen, path))}
        pkg = next((p for p in self.by_root if path.startswith(p.root + "/")), None)
        if pkg is None:
            return out
        rel = path[len(pkg.root) + 1:]
        files = self.files_of.get(pkg.name, [])
        parts = rel.split("/")
        if parts[0] == "tests" and len(parts) > 2 and f"tests/{parts[1]}/main.rs" not in files:
            # A directory of no target of its own: a module of each target beside it that names it.
            roots = [f for f in files if f.count("/") == 1 and f.startswith("tests/") and f.endswith(".rs")]
            modules = (parts[1], *file_modules(rel))
        else:
            roots, modules = [rel], file_modules(rel)
        for root in roots:
            keys = binary_keys(pkg, root)
            out |= {(key, modules) for key in keys | {f"{pkg.name}|{k.partition('|')[2]}" for k in keys}}
        # The file of the module above, where an attribute names that one.
        above, _, stem = path.removesuffix("/mod.rs").removesuffix(".rs").rpartition("/")
        for parent in (f"{above}.rs", f"{above}/mod.rs"):
            if parent != path and parent.rpartition("/")[2] in self.naming and self.tree.texts([parent]):
                out |= {(key, (*modules, stem)) for key, modules in self.of(parent, (*seen, path))}
        return out


    def could_hold(self, names: Iterable[str]) -> set[str]:
        """The files of the tree whose place is on the way to one of `names`: a module with two files, one
        named by an attribute under some feature, holds a name in either."""
        out: set[str] = set()
        segments: set[str] = set()
        roots = {p.name: p.root for p in self.by_root}
        for name in names:
            package, target, path = name.split("|", 2)
            modules = path.split("::")[:-1]
            segments.update(modules)
            if package in roots and target.endswith(".rs"):
                top = posixpath.dirname(f"{roots[package]}/{target}")
                out.add(f"{roots[package]}/{target}")
                for n in range(1, len(modules) + 1):
                    at = posixpath.join(top, *modules[:n])
                    out |= {f"{at}.rs", f"{at}/mod.rs"}
        held = {f"{p.root}/{f}" for p in self.by_root for f in self.files_of.get(p.name, [])}
        naming = sorted({by for named in self.naming.values() for by in named})
        for by, raw in self.tree.texts(naming).items():
            if segments & set(_MOD_FILE.findall(raw)):
                out |= {target for target, modules in self.named_files(by) if modules[-1] in segments}
        return out & held


class Held(NamedTuple):
    """The tests some files of a tree hold: the names of those whose `fn` they write, and of each
    place whose macros can make a name, what it begins with, their words and the modules inline there."""

    tests: frozenset[str]
    makers: tuple[tuple[str, frozenset[str], frozenset[str]], ...]

    def makes(self, name: str) -> bool:
        """Whether every part of `name` is a word its place's macros are given or define: what a macro
        makes is not read, only that it could make this."""
        for lead, words, modules in self.makers:
            *above, last = name[len(lead):].split("::")
            if name.startswith(lead) and last in words and all(m in words or m in modules for m in above):
                return True
        return False


def held_by(places: TestPlaces, files: Iterable[str]) -> Held:
    tests: set[str] = set()
    makers = []
    for path in sorted(files):
        text = places.text(path)
        if not text.tests and not text.words:
            continue
        for key, modules in sorted(places.of(path)):
            lead = f"{key}|" + "".join(f"{m}::" for m in modules)
            tests |= {escape(lead + test) for test in text.tests}
            makers.append((escape(lead), text.words, text.modules))
    return Held(frozenset(tests), tuple(makers))


def recorded_rows(tree: _Tree, asked: Callable[[str], bool]) -> set[tuple[str, str]]:
    """(layer, name) of each record's or pending row whose name is `asked` for: the rows are read once and each
    name is looked up. What a release takes away is thousands of names, and a search of every line for every
    one of them costs their product."""
    paths = [p for p in tree.listed(RECORDS_DIR) if p.endswith(".txt") and posixpath.dirname(p) in RECORDS_IN]
    return {(posixpath.basename(path).partition(".")[0], name)
            for path, text in tree.texts(paths).items() for row in _RECORDED_ROW.finditer(text)
            if asked(name := row.group(1).partition(SEP)[2])}


def leads_of(name: str) -> Iterable[str]:
    """What a maker's lead could be of `name`: its package and target, and each module after them."""
    at = name.find("|", name.find("|") + 1) + 1
    while at > 0:
        yield name[:at]
        at = name.find("::", at) + 2 if name.find("::", at) >= 0 else 0


def moved_files(was: TestPlaces, now: TestPlaces, changed: list[str]) -> set[str]:
    """The files whose tests a change of `changed` may move: a `mod` with a path that went or came moves
    those of a file the change does not touch."""
    return set(changed) | {target for places in (was, now) for path in changed
                           for target, _ in places.named_files(path)}


def dropped(before: _Tree, after: _Tree, changed: list[str]) -> tuple[list[tuple[str, str]], list[tuple[str, str]]]:
    """The recorded tests a change of the Rust files `changed` takes away with no row of removed.toml,
    each as (layer, name): those whose `fn` went, and those only a macro could make, of which it
    cannot be read whether they went. A test whose name another file of the change holds has not
    gone, and one held at a place in another package, by a `#[path]`, went there too."""
    if not changed:
        return [], []
    was, now = TestPlaces(before), TestPlaces(after)
    files = moved_files(was, now, changed)
    held, holds = held_by(was, files), held_by(now, files)
    lost = held.tests - holds.tests
    if lost:
        holds = held_by(now, files | now.could_hold(lost))
        lost = held.tests - holds.tests
    remade = {path for path in files if was.text(path).macros != now.text(path).macros}
    macros = held_by(was, remade)
    leads = {lead for lead, _, _ in macros.makers}
    recorded = recorded_rows(after, lambda name: name in lost or not leads.isdisjoint(leads_of(name)))
    rows = {row for row in recorded if row[1] in lost}
    made = {row for row in recorded - rows if row[1] not in held.tests and row[1] not in holds.tests
            and macros.makes(row[1]) and not holds.makes(row[1])}
    text = after.texts([REMOVED_FILE]).get(REMOVED_FILE)
    table = {} if text is None else {row.key: row.value for row in row_table.parse(text).rows}
    said = {layer: removed_names(table, layer) for layer, _ in rows | made}
    owed = sorted(row for row in rows | made if row[1] not in said[row[0]])
    unread = [row for row in owed if row in made or holds.makes(row[1])]
    return [row for row in owed if row not in unread], unread


#: A test, or a module of tests, a reason names: its package's name or directory, and its path in it.
_HOLDER = re.compile(r"\b(wz(?:-[a-z0-9]+)+|zenoh)(?:'s)? ((?:\w+::)+\w+)")


def reasons(tree: _Tree) -> dict[str, str]:
    """The rows of the tree's removed.toml."""
    text = tree.texts([REMOVED_FILE]).get(REMOVED_FILE)
    return {} if text is None else {row.key: row.value for row in row_table.parse(text).rows}


def held_names(places: TestPlaces, holder: tuple[str, str]) -> tuple[list[str], set[str]]:
    """The names a run could print for `holder` (a package, by name or directory, and a path), one a target of
    the package, and the files that stand under the path; nothing for a package the tree has not."""
    package, path = holder
    pkg = next((p for p in places.by_root if package in (p.name, posixpath.basename(p.root))), None)
    if pkg is None:
        return [], set()
    files = places.files_of.get(pkg.name, [])
    targets = {key.partition("|")[2] for key in _all_keys(pkg, files)}
    return ([f"{pkg.name}|{target}|{path}" for target in sorted(targets) if target.endswith(".rs")],
            {f"{pkg.root}/{rel}" for rel in files
             if rel.endswith(".rs") and f"{'::'.join(file_modules(rel))}::".startswith(f"{path}::")})


def unheld(places: TestPlaces, asked: Iterable[tuple[str, str]]) -> set[tuple[str, str]]:
    """Those of the holders `asked` that name no test of the tree and no module above one."""
    names = {holder: held_names(places, holder) for holder in asked}
    given = {name for run, _ in names.values() for name in run}
    if not given:
        return set(names)
    # A name may be a module's: its own file is on the way to a test in it, and those under it hold some.
    under = set().union(*(files for _, files in names.values()))
    there = held_by(places, under | places.could_hold(given | {f"{name}::_" for name in given}))
    stand = with_modules(there.tests)
    return {holder for holder, (run, _) in names.items() if not any(n in stand or there.makes(n) for n in run)}


def with_modules(tests: Iterable[str]) -> set[str]:
    """The names of `tests` and of each module above one."""
    out: set[str] = set()
    for test in tests:
        while test and test not in out:
            out.add(test)
            test = test.rpartition("::")[0]
    return out


def unheld_by_change(before: _Tree, after: _Tree, changed: list[str]) -> list[tuple[str, str, str]]:
    """(the row's key, package, path) of each holder a reason of `after` names that no test there is: of
    the reasons the change writes, and of the others where it takes a test of that path away."""
    said, now = reasons(before), reasons(after)
    named = {key: set(_HOLDER.findall(why)) for key, why in now.items()}
    ask = {holder for key, holders in named.items() if said.get(key) != now[key] for holder in holders}
    stands = TestPlaces(after)
    if changed:
        was = TestPlaces(before)
        files = moved_files(was, stands, changed)
        went = with_modules(held_by(was, files).tests - held_by(stands, files).tests)
        if went:
            ask |= {holder for holder in set().union(*named.values()) if went & set(held_names(was, holder)[0])}
    lost = unheld(stands, ask) if ask else set()
    return sorted((key, *holder) for key, holders in named.items() for holder in holders & lost)


def changed_sources(root: pathlib.Path, base: str, head: str) -> list[str]:
    """The Rust files the change from `base` to `head`, a commit or the index (":"), moves."""
    ends = ["--cached", base] if head == ":" else [base, head]
    listed = subprocess.run(["git", "diff", "--name-only", "--no-renames", "-z", *ends, "--", RUST_SOURCES],
                            cwd=root, check=True, stdout=subprocess.PIPE).stdout.decode("utf-8", "replace")
    return [p for p in listed.split("\0") if p]


def unheld_at(root: pathlib.Path, base: str, head: str) -> list[tuple[str, str, str]]:
    """`unheld_by_change` of the change `dropped_at` reads."""
    return unheld_by_change(_Tree(root, base), _Tree(root, head), changed_sources(root, base, head))


def dropped_at(root: pathlib.Path, base: str, head: str) -> tuple[list[tuple[str, str]], list[tuple[str, str]]]:
    """`dropped` of the change from the commit `base` to the commit `head`, or to the index (":")."""
    return dropped(_Tree(root, base), _Tree(root, head), changed_sources(root, base, head))


def check_range(root: pathlib.Path, base: str, head: str) -> int:
    refused, unread = dropped_at(root, base, head)
    unheld_rows = unheld_at(root, base, head)
    for key, package, path in unheld_rows:
        print(f"test-sets: FAIL the row {key!r} says {package} {path} holds what went, and the tree has no such "
              "test: name the one that holds it, by the path a run prints")
    for layer, name in unread:
        print(f"test-sets: UNREAD {layer}{SEP}{name}: only a macro's words name it, so whether the test went "
              "is not read; where it did, give it a removed row")
    for layer, name in refused:
        print(f"test-sets: FAIL {layer} runs {name}, and the change takes its fn away with no row that says why")
    if refused:
        print(f"test-sets: a test that goes is said by whoever takes it away, in the same change: in {REMOVED_FILE},")
        for layer, name in refused:
            print(f'"{escape(layer)}{SEP}{name}" = "<why it went>"')
    if refused or unheld_rows:
        return 1
    print(f"test-sets: PASS -- every recorded test whose fn {base}..{head} takes away has its removed row, "
          "and the tests the rows it moves name are in the tree"
          + (f"; {len(unread)} a macro may have made not read" if unread else ""))
    return 0


def static_words(text: str, lineno: int) -> list[str]:
    """The words of the guarded call that starts at line `lineno` of `text` as written, its
    quotes kept, from `_runci_guarded_test` to the end of its command."""
    lines = text.split("\n")
    logical = ""
    n = lineno - 1
    while n < len(lines):
        line = lines[n].rstrip()
        if line.endswith("\\"):
            logical += line[:-1] + " "
            n += 1
            continue
        logical += line
        break
    try:
        words = shlex.split(logical, posix=False, comments=True)
    except ValueError:
        return []
    if "_runci_guarded_test" not in words:
        return []
    words = words[words.index("_runci_guarded_test") + 1:]
    for i, word in enumerate(words):
        if word in _SHELL_STOP:
            return words[:i]
    return words


def bootstrap_legs(text: str, calls, lister) -> tuple[dict[str, set[str]], list[str]]:
    """The names each label's command lists, and what could not be listed. `calls` are the
    sandbox's (`runci_sandbox.Call`); a call whose words the shell did not assemble faithfully is
    skipped by name. `lister(argv)` returns (exit status, output) of a listing run in crates/."""
    legs: dict[str, set[str]] = {}
    said: list[str] = []
    seen: set[tuple[str, ...]] = set()
    for call in calls:
        if call.kind != "helper" or tuple(call.args) in seen or len(call.args) < 2:
            continue
        seen.add(tuple(call.args))
        label, command = call.args[0], call.args[1:]
        ok, why = runci_sandbox.match_call(static_words(text, call.line), call.args)
        if not ok:
            said.append(f"{RUNCI}:{call.line}: {label}: not listed, {why}; its first run records it")
            continue
        rc, output = lister(leg_argv(command, True))
        if rc != 0:
            said.append(f"{RUNCI}:{call.line}: {label}: the listing exited {rc}")
            continue
        single = None if any(pathlib.PurePath(w).name in ("cargo", "cargo.exe") for w in command) \
            else binary_key(command)
        package = package_of(command)
        names = {f"{package or key.split('|', 1)[0]}|{key.split('|', 1)[1]}|{name}"
                 for key, lines in binaries(output, single).items() for name in listed(lines)}
        if not names:
            said.append(f"{RUNCI}:{call.line}: {label}: the listing names no test")
            continue
        legs.setdefault(label, set()).update(names)
    return legs, said


def lane_function(text: str, layer: str) -> str | None:
    return next((m.group(2) for m in _DISPATCH.finditer(text) if m.group(1) == layer), None)


def list_in_crates(argv: list[str]) -> tuple[int, str]:
    run = subprocess.run(argv, cwd=ROOT / "crates", stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                         text=True, errors="replace", check=False)
    return run.returncode, run.stdout


def bootstrap(layer: str, plan: bool = False) -> int:
    text = (ROOT / RUNCI).read_text(encoding="utf-8")
    fn = lane_function(text, layer)
    if fn is None:
        print(f"test-sets: {RUNCI} dispatches no layer {layer}", file=sys.stderr)
        return 2
    libraries = [ROOT / m.group(1) for m in _SOURCED.finditer(text) if (ROOT / m.group(1)).is_file()]
    calls = runci_sandbox.record_lane(text, runci_sandbox.functions(text), fn, libraries=libraries,
                                      repo_root=ROOT)
    if calls is None:
        print(f"test-sets: the sandbox could not run {fn}", file=sys.stderr)
        return 1
    if plan:
        def lister(argv: list[str]) -> tuple[int, str]:
            print("test-sets: would list: (cd crates && " + shlex.join(argv) + ")")
            return 1, ""
        bootstrap_legs(text, calls, lister)
        return 0
    legs, said = bootstrap_legs(text, calls, list_in_crates)
    for line in said:
        print(f"test-sets: {line}")
    rows = {row_key(label, name) for label, names in legs.items() for name in names}
    rows -= record_rows((RECORD_DIR / f"{layer}.txt").read_text(encoding="utf-8")) \
        if (RECORD_DIR / f"{layer}.txt").is_file() else set()
    for path in write_pending(PENDING_DIR, {layer: rows}):
        print(f"test-sets: pending {path.relative_to(ROOT)} ({len(rows)} name(s))")
    print(f"test-sets: {layer}: {len(legs)} leg label(s) listed, {len(said)} left to the first run")
    return 0


# ---------------------------------------------------------------------------
# --run
# ---------------------------------------------------------------------------

#: The layer a run by hand is judged in; no layer of run-ci.sh has the name.
HAND = "hand"
_DOOR = ('source "$1" || exit 2; shift; rc=0; _runci_guarded_test "$@" || rc=$?; '
         'echo "$_RUNCI_GUARDED_LISTED" >"$_RUNCI_TEST_SETS/listed"; exit "$rc"')
#: How many tests a filter that selects none is answered with.
STANDING_SHOWN = 5


class HandRun(NamedTuple):
    """What the door said of a command: its status, how many tests it listed (None where nothing was judged: it
    did not build), and the paths of those that ran."""
    rc: int
    listed: int | None
    ran: frozenset[str]


class Standing(NamedTuple):
    """Where a test stands: its name as a run prints it, its line, the predicates it is compiled under, and a
    command that builds it, None where none is known."""
    name: str
    at: str
    under: tuple[str, ...]
    command: str | None


def filters_of(argv: list[str]) -> tuple[list[str], bool]:
    """The test-name filters of a cargo command, and whether they are whole names (`--exact`)."""
    kept, taken, n = _without_filters(argv), [], 0
    for word in argv:
        if n < len(kept) and kept[n] == word:
            n += 1
        else:
            taken.append(word)
    return [w for w in taken if w != "--exact"], "--exact" in taken


def selects(word: str, test: str, exact: bool) -> bool:
    return test == word if exact else word in test


def from_crates(argv: list[str], here: Path) -> list[str]:
    """`argv` with the path of its manifest, given from `here`, said from crates/, where the door runs it."""
    out: list[str] = []
    for word in argv:
        named, eq, value = word.partition("=")
        if out and out[-1] == "--manifest-path" and "--" not in out:
            word = os.path.relpath(here / word, ROOT / "crates")
        elif named == "--manifest-path" and eq and "--" not in out:
            word = f"{named}={os.path.relpath(here / value, ROOT / 'crates')}"
        out.append(word)
    return out


def through_the_door(argv: list[str], said: int | None = None) -> HandRun:
    with tempfile.TemporaryDirectory(prefix="wz-hand-run-") as work:
        env = {**os.environ, "_RUNCI_TEST_LAYER": HAND, "_RUNCI_TEST_SETS": work}
        done = subprocess.run(["bash", "-c", _DOOR, "bash", str(ROOT / "scripts/lib/guarded-test.sh"), "run", *argv],
                              env=env, check=False, stdout=said, stderr=said)
        judged = read_legs(Path(work) / HAND)
        if not judged:
            return HandRun(done.returncode, None, frozenset())
        count = int((Path(work) / "listed").read_text(encoding="utf-8"))
        return HandRun(done.returncode, count, frozenset(n.split("|", 2)[2] for names in judged.values() for n in names))


def named_tests(root: pathlib.Path, word: str, exact: bool) -> list[tuple[str, str, int, int]]:
    """(name, file, offset and line of its `fn`) of each test a filter names, in every package of the workspace. A
    name a macro makes is not read."""
    import crossimpl_corpus  # noqa: PLC0415 -- the one Rust blanker

    said = next((part for part in reversed(word.split("::")) if part), "")
    if not said:
        return []
    tree = _Tree(root, None)
    places = TestPlaces(tree)
    packages = {p.name for p in places.by_root}
    files = {path for path, _ in tree.grep([said], [RUST_SOURCES])}
    files |= {path for path in tree.listed("crates") if path.endswith(".rs") and said in path}
    found: dict[tuple[str, str, int], tuple[str, str, int, int]] = {}
    for path in sorted(files):
        # Each place is there by the package's name and by the binary's, the library's file before a main's.
        of = [(key, modules) for key, modules in sorted(places.of(path))
              if key.partition("|")[0] in packages and not key.endswith("|bin")]
        code = crossimpl_corpus.strip_code(tree.texts([path]).get(path, ""))
        marked = _marked_tests(code)
        at = _scopes_at(code, marked)
        for k, (name, _) in sorted(marked.items()):
            for key, modules in of:
                test = "::".join([*modules, *_modules_in(at[k]), name])
                if selects(word, test, exact):
                    found.setdefault((key.partition("|")[0], path, k),
                                     (f"{key}|{test}", path, k, code.count("\n", 0, k) + 1))
    return list(found.values())


def standing(root: pathlib.Path, word: str, exact: bool, package: str) -> tuple[list[Standing], int]:
    """The tests a filter names, those of `package` alone where it has any, up to `STANDING_SHOWN` of them, and how
    many there are."""
    import lane_graph  # noqa: PLC0415 -- the planner's, which no other mode loads
    import leg_forms  # noqa: PLC0415 -- as above
    import platform_surface_matrix as surface  # noqa: PLC0415 -- as above
    from git_tree import WorkTree  # noqa: PLC0415 -- as above

    tests = named_tests(root, word, exact)
    tests = [t for t in tests if t[0].startswith(f"{package}|")] or tests
    if not tests:
        return [], 0
    tree = WorkTree(root)
    spaces, sources = lane_graph.workspaces(tree), leg_forms.Sources(tree)
    legs = row_table.legs(row_table.parse(tree.text(row_table.LEGS_TABLE) or ""))
    out: list[Standing] = []
    with tempfile.TemporaryDirectory(prefix="wz-hand-run-") as work:
        host = next(x[6:] for x in leg_forms.rustc("-vV").splitlines() if x.startswith("host: "))
        cfgs = frozenset(leg_forms.rustc("--print", "cfg").split("\n")) - {""}
        scripts = leg_forms.Scripts(tree, sources, Path(work), cfgs, host)
        for name, path, at, line in tests[:STANDING_SHOWN]:
            of = name.partition("|")[0]
            home = next(iter(lane_graph.resolve(spaces, of)), None)
            trees: list[frozenset[tuple]] = []
            command = None
            if home is not None and len(spaces[home[0]].packages[home[1]].dirs) == 1:
                space, key = spaces[home[0]], home[1]
                d = space.packages[key].dirs[0]
                own = surface.context_at(sources.source(path).sites, at)
                needs = target_needs(lane_graph.read_toml(tree.text(f"{d}/Cargo.toml") or ""), name.split("|")[1])
                trees = [frozenset((*ctx, *own, *needs)) for p, _, ctx in sources.placed(d) if p == path]
                asked = [leg_forms.Condition(d, True, t) for t in trees]
                tokens = sorted({leg.tokens for leg in legs if leg.package.rpartition(":")[2] == of and leg.tokens},
                                key=lambda t: (len(t), t))
                tokens += [tuple(sorted({a[2] for a in atoms if a[:2] == ("kv", "feature")}))
                           for atoms in ([a for tree in t for a in leg_forms.atoms(tree)] for t in trees)]
                reader = leg_forms.Reader(tree, space, scripts)
                form = next((f for f in (leg_forms.Form(home[0], key, of, t) for t in ((), *tokens))
                             if reader.answers(f, key, asked)[0]), None)
                command = None if form is None else hand_command(form, [word, *(["--", "--exact"] if exact else [])])
            under = tuple(sorted({surface.render(t) for some in trees for t in some if t != ("id", "test")}))
            out.append(Standing(name, f"{path}:{line}", under, command))
    return out, len(tests)


def target_needs(manifest: Mapping[str, Any], target: str) -> list[tuple]:
    """The features a manifest asks for before it builds a test target, as predicates."""
    return [("kv", "feature", f) for t in manifest.get("test", [])
            if target in (t.get("path"), f"tests/{t.get('name')}.rs", f"tests/{t.get('name')}/main.rs")
            for f in t.get("required-features", [])]


def hand_command(form, filters: list[str]) -> str:
    """The run by hand of some filters in a form (`leg_forms.Form`)."""
    manifest = f"{form.root}/Cargo.toml" if form.root else "Cargo.toml"
    return shlex.join(["python3", "scripts/lib/test_sets.py", "--run", "--", *(["env", *form.env] if form.env else []),
                       "cargo", "test", "--manifest-path", manifest, "-p", form.package,
                       *([] if form.default else ["--no-default-features"]),
                       *(["--features", ",".join(form.features)] if form.features else []), *filters])


def run_by_hand(argv: list[str], here: Path, door: Callable[[list[str]], HandRun] | None = None,
                stands: Callable[..., tuple[list[Standing], int]] | None = None) -> int:
    """Runs a test command typed by a person through the door of the legs; 0 when it passed there and every filter
    of it selected a test.

    `door` and `stands` are `through_the_door` and `standing` where none are given: named here and by no default,
    which whoever imports this module reads, and with it the records this module names as a program (lane_digest.py)."""
    door, stands = door or through_the_door, stands or standing
    package = package_of(argv)
    cargo = next((n for n, w in enumerate(argv) if w == "cargo"), len(argv))
    if package is None or argv[cargo + 1:cargo + 2] != ["test"]:
        print("test-sets: --run takes -- cargo test -p <package> [cargo's words] <filter>...", file=sys.stderr)
        return 2
    words, exact = filters_of(argv)
    ran = door(from_crates(argv, here))
    if ran.listed is None:
        return ran.rc or 1
    # Of a red run only the tests that ran are known: a filter is judged where every listed one did, or none was.
    none = words if ran.listed == 0 else [] if ran.rc else \
        [w for w in words if not any(selects(w, test, exact) for test in ran.ran)]
    for word in none:
        print(f"test-sets: NONE RAN: {word!r} selects no test of {package} in this form")
        found, count = stands(ROOT, word, exact, package)
        for test in found:
            print(f"  {test.name} ({test.at}) is compiled under {' and '.join(test.under) or 'no cfg'}"
                  + ("" if test.command else ", which no form of the table of legs holds"))
        if count > len(found):
            print(f"  and {count - len(found)} more")
        for command in dict.fromkeys(test.command for test in found if test.command):
            print(f"  run: {command}")
        if not found:
            print("  no file of the workspace writes a test so named (one a macro makes is not read)")
    return 1 if none else ran.rc


# ---------------------------------------------------------------------------
# --check
# ---------------------------------------------------------------------------

def _code(line: str) -> str:
    """A shell or python line without its comment: a `#` at a word's start outside quotes (a label
    `"M a #join= b"` holds one and goes on)."""
    single = double = False
    for i, c in enumerate(line):
        if single:
            single = c != "'"
        elif c == "'" and not double and (i == 0 or line[i - 1] != "\\"):
            single = True
        elif c == '"' and (i == 0 or line[i - 1] != "\\"):
            double = not double
        elif c == "#" and not double and (i == 0 or line[i - 1].isspace()):
            return line[:i]
    return line


def code_lines(text: str) -> list[tuple[int, str]]:
    """The lines of `text` without their comments, a line a backslash continues joined to the next
    and numbered by its first, so a command written over lines is read as one."""
    out: list[tuple[int, str]] = []
    start, held = 0, ""
    for n, line in enumerate(text.splitlines(), 1):
        code = _code(line)
        if not held:
            start = n
        if code.rstrip().endswith("\\"):
            held += code.rstrip()[:-1] + " "
            continue
        out.append((start, held + code))
        held = ""
    if held:
        out.append((start, held))
    return out


def guard_findings(path: str, text: str) -> list[str]:
    passed_count = _PASSED_COUNT_PY if path.endswith(".py") else _PASSED_COUNT
    out = []
    for n, code in code_lines(text):
        for m in _GUARD_CALL.finditer(code):
            if _COUNT_ARG.match(m.group(2)):
                out.append(f"{path}:{n}: _runci_guarded_test is given a count ({m.group(2)}); the "
                           "leg is judged by the names its harness lists (scripts/lib/test_sets.py)")
    for n, line in enumerate(text.splitlines(), 1):
        code = _code(line)
        if not path.endswith(".py") and _LISTED_COUNT.search(code):
            out.append(f"{path}:{n}: a listing's tests are counted against a number; run the command "
                       "through _runci_guarded_test, which holds it to the names it lists")
        if passed_count.search(code):
            out.append(f"{path}:{n}: a libtest summary is matched for a number of passed tests; run "
                       "the command through _runci_guarded_test, which judges the names it lists")
        if _SUMMARY_READER.search(code):
            out.append(f"{path}:{n}: {_SUMMARY_READER_NAME} read a count out of libtest's summary "
                       "and is retired; run the command through _runci_guarded_test")
    return out


def guarded_calls(text: str) -> list[tuple[int, str, bool, str]]:
    """(line, function, inside a loop, label as written) of each `_runci_guarded_test` call of a
    shell text, its quotes kept; the function is "" outside one. Here-documents are skipped, and a
    loop is a `do` not yet closed by its `done`."""
    lines = text.split("\n")
    out: list[tuple[int, str, bool, str]] = []
    function, depth, heredoc, logical, start = "", 0, None, "", 0
    for n, line in enumerate(lines, 1):
        if heredoc is not None:
            if line.strip() == heredoc:
                heredoc = None
            continue
        if not logical:
            start = n
        if line.rstrip().endswith("\\"):
            logical += line.rstrip()[:-1] + " "
            continue
        logical += line
        quoted = [m.span() for m in _QUOTED.finditer(logical)]
        code = _code(_QUOTED.sub("''", logical))
        here = next((m for m in _HEREDOC.finditer(logical.replace("<<<", "   "))
                     if not any(a <= m.start() < b for a, b in quoted)), None)
        logical = ""
        m = _FUNCTION.match(code)
        if m:
            function, depth = m.group(1), 0
        elif code.startswith("}"):
            function, depth = "", 0
        if "_runci_guarded_test" in code and not re.search(r"_runci_guarded_test\s*\(\)", code):
            words = static_words(text, start)
            if words:
                out.append((start, function, depth > 0, words[0]))
        for word in _LOOP_WORD.findall(code):
            depth = depth + 1 if word == "do" else max(depth - 1, 0)
        if here:
            heredoc = here.group(2)
    return out


def label_findings(path: str, text: str) -> list[str]:
    """A label names one leg of a layer: a layer's legs are read back by label
    (`test_legs.read_legs`) and its record judges only the labels that ran, so a leg declined
    under a label another leg ran would read as tests gone. A label with no shell expansion is
    refused when another call of the same function writes it too, or when a loop runs its call;
    one with an expansion is told apart by its value, which `test_legs.py --verdict` holds."""
    out = []
    seen: dict[tuple[str, str], int] = {}
    for n, function, looped, label in guarded_calls(text):
        if "$" in label:
            continue
        if looped:
            out.append(f"{path}:{n}: every turn of a loop runs the leg {label}; put the loop's "
                       "variable in its label, which names one leg of a layer")
        first = seen.setdefault((function, label), n)
        if first != n:
            out.append(f"{path}:{n}: the label {label} names the leg at line {first} too; a label "
                       "names one leg of a layer, so name each by what tells it apart")
    return out


#: The texts whose shell runs are read for a `cargo test` no judge reads.
SHELL_FILES = ("scripts/*.sh", "scripts/lib/*.sh", ".github/workflows/*.yml", ".githooks/*")
#: `cargo test`, also through a function whose name ends in `cargo` and that runs cargo with its
#: words (`_c1c_cargo test ...`).
_CARGO_TEST = re.compile(r"(?<![\w-])[\w-]*cargo(?:\s+\+\S+)?\s+test(?![\w-])")
_STEP_NAME = re.compile(r"^\s*(?:-\s+)?name:")


def _quoted_at(code: str, end: int) -> bool:
    """Whether `code[end]` stands inside a quoted string that the shell does not run: single
    quotes, or double quotes with no command substitution open in them."""
    single = double = False
    opened: list[bool] = []  # for each open `$(`: whether it was opened inside double quotes
    i = 0
    while i < end:
        c = code[i]
        if single:
            single = c != "'"
        elif c == "\\":
            i += 1
        elif c == "'" and not double:
            single = True
        elif c == '"':
            double = not double
        elif code.startswith("$(", i):
            opened.append(double)
            double = False
            i += 1
        elif c == ")" and opened and not double:
            double = opened.pop()
        i += 1
    return single or double


def _command_end(code: str, start: int) -> int:
    """Where the simple command that starts at `start` ends: an operator, a separator or a closing
    parenthesis outside quotes, or the end of the line."""
    single = double = False
    depth = 0
    i = start
    while i < len(code):
        c = code[i]
        if single:
            single = c != "'"
        elif c == "\\":
            i += 1
        elif c == "'" and not double:
            single = True
        elif c == '"':
            double = not double
        elif not double:
            if code.startswith("$(", i):
                depth += 1
                i += 1
            elif c == ")":
                if depth == 0:
                    return i
                depth -= 1
            elif depth == 0 and (c in ";&|" or code.startswith(">", i)):
                return i
        i += 1
    return len(code)


def unjudged_runs(text: str) -> list[tuple[int, str]]:
    """(line, command) of each `cargo test` a shell text runs that no `_runci_guarded_test` on its
    line judges and that runs tests: not a build (`--no-run`) or a listing (`--list`), not words a
    quoted message or a workflow step's name holds. The command is its words from `cargo` to its
    end, its spaces collapsed."""
    out = []
    for n, code in code_lines(text):
        if _STEP_NAME.match(code):
            continue
        for m in _CARGO_TEST.finditer(code):
            if _quoted_at(code, m.start()) or "_runci_guarded_test" in code[:m.start()]:
                continue
            end = _command_end(code, m.start())
            words = code[m.start():end].split()
            if words and words[-1].isdigit() and code.startswith(">", end):
                words.pop()  # the descriptor of a redirection (`2>&1`)
            if "--no-run" in words or "--list" in words:
                continue
            out.append((n, " ".join(words)))
    return out


def unjudged_findings(files: dict[str, str]) -> list[str]:
    """Every run of a shell script or a workflow that no judge reads (`unjudged_runs`)."""
    shells = tuple(_glob(p) for p in SHELL_FILES)
    return [f"{rel}:{n}: a `cargo test` whose exit is its verdict passes when it selects no test; "
            f"run it through _runci_guarded_test ({command})"
            for rel in sorted(files) if any(rx.match(rel) for rx in shells)
            for n, command in unjudged_runs(files[rel])]


def _table_findings(rel: str, text: str, removed: bool) -> list[str]:
    try:
        table = row_table.parse(text)
    except ValueError as err:
        return [f"{rel}: {err}"]
    out = []
    for row in table.rows:
        if removed and (SEP not in row.key or not row.value.strip()):
            out.append(f"{rel}: the row {row.key!r} names no layer and test, or no reason")
        elif not removed and (SEP not in row.key or row.value):
            out.append(f"{rel}: the row {row.key!r} is not \"<label> :: <name>\" = \"\"")
    return out


def _times_findings(rel: str, text: str) -> list[str]:
    try:
        table = row_table.parse(text)
    except ValueError as err:
        return [f"{rel}: {err}"]

    def keyed(key: str) -> bool:
        tier, slash, rest = key.partition("/")
        return bool(slash and _TIER.match(tier) and rest and " " not in rest)

    return [f"{rel}: the row {row.key!r} is not \"<tier>/<key>\" = \"<YYYY-MM-DDTHH:MM:SSZ> <seconds>\""
            for row in table.rows if not keyed(row.key) or not time_value(row.value)]


RECORD_FILES = ("deploy/test-sets/*.txt", "deploy/test-sets/pending/*.txt",
                "deploy/test-sets/pending/gone/*.txt", "deploy/test-sets/times/*.txt",
                "deploy/test-sets/pending/times/*.txt", "deploy/test-sets/removed.toml",
                "deploy/test-sets/shards/*.txt", LEGS_TABLE, CENSUS_WEIGHTS)


def _glob(pattern: str) -> re.Pattern[str]:
    """A path pattern whose `*` matches within one directory, as a regex of the whole path."""
    return re.compile(re.escape(pattern).replace(r"\*", "[^/]*") + r"\Z")


_CHECKED = tuple(_glob(p) for p in GUARDED_FILES + RECORD_FILES)


def worktree_texts(root: pathlib.Path) -> dict[str, str]:
    """The checked files of the checkout at `root`, by their path from it."""
    records = root / "deploy" / "test-sets"
    paths = [p for pattern in GUARDED_FILES for p in root.glob(pattern)]
    for directory in (records, records / "pending", records / "pending" / GONE_DIR, records / "times",
                      records / "pending" / "times", records / "shards"):
        paths += directory.glob("*.txt")
    paths += [records / "removed.toml", root / LEGS_TABLE, root / CENSUS_WEIGHTS]
    return {p.relative_to(root).as_posix(): p.read_text(encoding="utf-8", errors="replace")
            for p in paths if p.is_file()}

def index_texts(root: pathlib.Path) -> dict[str, str]:
    """The checked files as the index of the repository at `root` holds them: what a commit
    carries, read in one `git cat-file --batch`. In a hook the inherited GIT_INDEX_FILE names the
    index being committed (`git commit -- <paths>` builds one of its own)."""
    listed = subprocess.run(["git", "ls-files", "-z", "--cached"], cwd=root, check=True,
                            stdout=subprocess.PIPE).stdout.decode("utf-8", "replace").split("\0")
    wanted = checked_paths(listed)
    blob = subprocess.run(["git", "cat-file", "--batch"], cwd=root, check=True,
                          input="".join(f":{p}\n" for p in wanted).encode(),
                          stdout=subprocess.PIPE).stdout
    return batch_texts(wanted, blob)


def checked_paths(listed: list[str]) -> list[str]:
    """The paths of a listing that are checked files, in its order."""
    return [p for p in listed if p and any(rx.match(p) for rx in _CHECKED)]


def batch_texts(wanted: list[str], blob: bytes) -> dict[str, str]:
    """The texts `git cat-file --batch` printed for `wanted`, one entry each in their order, by
    path: a header `<object> <type> <size>` and that many bytes, or a `<name> missing` line, which
    has no text."""
    out, at = {}, 0
    for path in wanted:
        end = blob.index(b"\n", at)
        head = blob[at:end].split()
        at = end + 1
        if len(head) != 3:
            continue
        size = int(head[2])
        out[path] = blob[at:at + size].decode("utf-8", "replace")
        at += size + 1
    return out


def shards_owed(root: pathlib.Path, texts: dict[str, str]) -> frozenset[str]:
    """The lanes whose count in `texts`, what a commit carries, is a commit's it stands on: the
    landing queue derives the file on the candidate (`COUNT_RUN`), so only a count the commit writes
    itself is judged by it."""
    return frozenset(lane.lane for lane in COUNTED if (held := texts.get(lane.path)) is not None
                     and any(git_show(root, rev, lane.path)[0] == held for rev in ("HEAD", "MERGE_HEAD")))


def check(root: pathlib.Path = ROOT, texts: dict[str, str] | None = None, owed: frozenset[str] = frozenset()) -> list[str]:
    """The findings over the checked files: `texts` (path -> text) when given, else the checkout's.
    `owed` are the lanes whose count the queue owes (`shards_owed`).
    The test binaries of the workspace are read from git apart (`alike_findings`)."""
    files = worktree_texts(root) if texts is None else texts
    findings = []
    me = f"scripts/lib/{pathlib.Path(__file__).name}"
    guarded = tuple(_glob(p) for p in GUARDED_FILES)
    labelled = tuple(_glob(p) for p in LABEL_FILES)
    for rel in sorted(files):
        if rel != me and any(rx.match(rel) for rx in guarded):
            findings += guard_findings(rel, files[rel])
        if any(rx.match(rel) for rx in labelled):
            findings += label_findings(rel, files[rel])
    for name in RETIRED:
        if f"scripts/lib/{name}.py" in files:
            findings.append(f"scripts/lib/{name}.py: a count gate the record retired is back")
    for rel in sorted(files):
        if any(_glob(p).match(rel) for p in ("deploy/test-sets/*.txt", "deploy/test-sets/pending/*.txt",
                                             "deploy/test-sets/pending/gone/*.txt")):
            findings += _table_findings(rel, files[rel], False)
    for rel in sorted(files):
        if rel.startswith(("deploy/test-sets/times/", "deploy/test-sets/pending/times/")):
            findings += _times_findings(rel, files[rel])
    if "deploy/test-sets/removed.toml" in files:
        findings += _table_findings("deploy/test-sets/removed.toml",
                                    files["deploy/test-sets/removed.toml"], True)
    findings += unjudged_findings(files)
    for lane in COUNTED:
        findings += shard_findings(files, lane, lane.lane in owed)
    return findings


# ---------------------------------------------------------------------------
# self test
# ---------------------------------------------------------------------------


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, cond: bool, detail: object = "") -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  test-sets selftest FAIL: {name} {detail}", file=sys.stderr)


    runci = ('layer_x() {\n'
             '    wz_test_args p one\n'
             '    _runci_guarded_test "X $kind" \\\n'
             '        cargo test -p p "${WZ_TEST_ARGS[@]}" -- --ignored || return 1\n'
             '    _runci_guarded_test X2 cargo test -p p --lib "$(f)" || return 1\n'
             '}\n')
    expect("a call's words are read as written, from its label to its command's end",
           static_words(runci, 3) == ['"X $kind"', "cargo", "test", "-p", "p",
                                      '"${WZ_TEST_ARGS[@]}"', "--", "--ignored"],
           static_words(runci, 3))
    expect("an array's expansion stands for any number of words, a variable for one or more",
           runci_sandbox.match_call(static_words(runci, 3),
                                    ["X a", "cargo", "test", "-p", "p", "--test", "it", "files::one::",
                                     "--", "--ignored"])[0]
           and runci_sandbox.match_call(static_words(runci, 3),
                                        ["X a", "cargo", "test", "-p", "p", "--", "--ignored"])[0]
           and not runci_sandbox.match_call(static_words(runci, 3),
                                            ["X ", "cargo", "test", "-p", "p", "--", "--ignored"])[0])

    class Call:
        def __init__(self, line, args):
            self.kind, self.line, self.args = "helper", line, args

    asked: list[list[str]] = []

    def lister(argv: list[str]) -> tuple[int, str]:
        asked.append(argv)
        return 0, ("     Running tests/it/main.rs (target/debug/deps/it-0123456789abcdef)\n"
                   "files::one::a: test\nfiles::one::b: test\n")

    one = ["X a", "cargo", "test", "-p", "p", "--test", "it", "files::one::", "--", "--ignored"]
    legs_, said = bootstrap_legs(runci, [Call(3, one), Call(3, one), Call(5, ["X2", "cargo", "test",
                                                                               "-p", "p", "--lib", ""])],
                                 lister)
    expect("a layer's legs are listed without running them, each command once",
           legs_ == {"X a": {"p|tests/it/main.rs|files::one::a", "p|tests/it/main.rs|files::one::b"}}
           and asked == [leg_argv(one[1:], True)], (legs_, asked))
    expect("a call the shell did not assemble faithfully is left to the first run, by name",
           len(said) == 1 and ":5: X2:" in said[0] and "command substitution" in said[0], said)
    with tempfile.TemporaryDirectory() as scratch:
        records = pathlib.Path(scratch)
        (records / "C1x.txt").write_text(render_record({row_key("l", "p|t|a"), row_key("l", "p|t|b")}))
        write_pending(records / "pending", {"C1x": {row_key("m", "p|t|c")}, "C1y": {row_key("m", "p|t|d")}})
        (records / "removed.toml").write_text(row_table.render(row_table.Table(
            REMOVED_HEADER, (row_table.Row(f"C1x{SEP}p|t|b", "merged into a"),
                             row_table.Row(f"C1y{SEP}p|t|a", "another layer's")))))
        expect("a layer's recorded names are its record and pending files less its removed rows",
               recorded(records, "C1x") == {"p|t|a", "p|t|c"}, recorded(records, "C1x"))

    def rows(legs: dict[str, set[str]]) -> set[str]:
        return {row_key(label, name) for label, names in legs.items() for name in names}

    legs = {"C1x one": {"p|src/lib.rs|a", "p|src/lib.rs|b"}, "C1x two": {"p|tests/t.rs|c"}}
    record = rows(legs)
    findings, grown, gone = judge_layer("C1x", rows(legs), record, set())
    expect("a layer that ran its record passes and grows nothing",
           (findings, grown, gone) == ([], set(), set()), (findings, grown, gone))
    moved = {"C1x one": {"p|src/lib.rs|a"}, "C1x two": {"p|tests/t.rs|c", "p|src/lib.rs|b"}}
    findings, grown, gone = judge_layer("C1x", rows(moved), record, set())
    expect("a test moved to another leg has not gone, and the move is recorded",
           findings == [] and grown == {row_key("C1x two", "p|src/lib.rs|b")} and gone == set(),
           (findings, grown, gone))
    went = {"C1x one": {"p|src/lib.rs|a", "p|src/lib.rs|d"}, "C1x two": {"p|tests/t.rs|c"}}
    findings, grown, gone = judge_layer("C1x", rows(went), record, set())
    expect("a test gone without a row is red, and a new one is grown, not red",
           len(findings) == 1 and "p|src/lib.rs|b" in findings[0]
           and grown == {row_key("C1x one", "p|src/lib.rs|d")}
           and gone == {row_key("C1x one", "p|src/lib.rs|b")}, (findings, grown, gone))
    findings, _, gone = judge_layer("C1x", rows(went), record, {"p|src/lib.rs|b"})
    expect("a removed row lets the test go, and the row still goes to the landing",
           findings == [] and gone == {row_key("C1x one", "p|src/lib.rs|b")}, (findings, gone))
    findings, grown, _ = judge_layer("C1x", rows(legs), record - {row_key("C1x one", "p|src/lib.rs|b")},
                                     {"p|src/lib.rs|b"})
    expect("a removed test listed again is red, and is not grown",
           len(findings) == 1 and "listed again" in findings[0] and grown == set(), (findings, grown))
    findings, _, gone = judge_layer("C1x", rows({"C1x one": {"p|src/lib.rs|a", "p|src/lib.rs|b"}}),
                                    record, set())
    expect("a label that did not run is not judged", (findings, gone) == ([], set()), (findings, gone))
    expect("a name with a quote or a backslash is a key a row table takes",
           record_rows(render_record({row_key("l", 'p|doc|src/a.rs - "x\\y" (doctest 1)')}))
           == {"l :: p|doc|src/a.rs - %22x%5Cy%22 (doctest 1)"})
    # Red when a doctest is known by its line, when the examples of one item are numbered by the
    # text of their lines, or when an item that lost one keeps its count.
    docs = {"C1x doc": {f"p|doc|src/a.rs - a::f (line {n})" for n in (9, 100)} | {"p|doc|src/a.rs - a (line 3)"},
            "C1x lib": {"p|src/lib.rs|a::t"}}
    below = {"C1x doc": {f"p|doc|src/a.rs - a::f (line {n})" for n in (29, 120)} | {"p|doc|src/a.rs - a (line 23)"},
             "C1x lib": {"p|src/lib.rs|a::t"}}
    fewer = {"C1x doc": {"p|doc|src/a.rs - a::f (line 9)", "p|doc|src/a.rs - a (line 3)"}, "C1x lib": docs["C1x lib"]}
    ran_docs, ran_below, ran_fewer = (judge_report(ran_lines("C1x", legs_))[0]["C1x"] for legs_ in (docs, below, fewer))
    expect("a doctest is named by its place among its item's, whatever line it opens on",
           ran_docs == ran_below == {row_key("C1x doc", "p|doc|src/a.rs - a::f (doctest 1)"),
                                     row_key("C1x doc", "p|doc|src/a.rs - a::f (doctest 2)"),
                                     row_key("C1x doc", "p|doc|src/a.rs - a (doctest 1)"),
                                     row_key("C1x lib", "p|src/lib.rs|a::t")}, (ran_docs, ran_below))
    expect("an item that lost a doctest lost its last number",
           judge_layer("C1x", ran_fewer, ran_docs, set())[2] == {row_key("C1x doc", "p|doc|src/a.rs - a::f (doctest 2)")},
           ran_fewer)
    expect("a recorded row that names a doctest by its line is not judged",
           record_rows(render_record(rows(docs))) == {row_key("C1x lib", "p|src/lib.rs|a::t")},
           record_rows(render_record(rows(docs))))

    block = ran_lines("C1x", legs)
    y_block = ran_lines("C1y", {"m": {"p|t|b"}})

    def unit(state: str, name: str, out: str, *, pressure: str = "") -> str:
        said = f"[{state}] {name} on h, 1.0s\n"
        said += "".join(f"    ! | {line}\n" for line in pressure.splitlines())
        return said + "".join(f"    | {line}\n" for line in out.splitlines())

    left_out = "[... 9 byte(s) of output left out; none of their lines says a verdict ...]\n"
    lines = block.splitlines()
    report = ("bx: a line of bx's own\n" + unit("pass", "C1x", "noise\n" + block)
              + unit("pass", "C1y:a", y_block) + unit("pass", "C1y:b", ran_lines("C1y", {"n": {"p|t|c"}}))
              + "ci: 3 unit(s): 3 pass, 0 fail\n")
    expect("the rows each layer ran are read from a set's report, over every unit of the layer",
           judge_report(report) == ({"C1x": rows(legs),
                                     "C1y": {row_key("m", "p|t|b"), row_key("n", "p|t|c")}}, {}),
           judge_report(report))
    expect("a raw log is one output of no unit",
           judge_report("noise\n" + block) == ({"C1x": rows(legs)}, {}), judge_report(block))
    lost = "\n".join(lines[:1] + [left_out.rstrip()] + lines[2:]) + "\n"
    blocks, unjudged = judge_report(unit("pass", "C1x", lost) + unit("pass", "C1y:a", y_block))
    expect("a unit whose block lost a line is not judged and is named, the others are",
           blocks == {"C1y": {row_key("m", "p|t|b")}} and list(unjudged) == ["C1x"]
           and "C1x" in unjudged["C1x"] and "bx left out" in unjudged["C1x"], (blocks, unjudged))
    blocks, unjudged = judge_report(unit("pass", "C1x", "start\n" + left_out + "Layer C1x pass\n"))
    expect("a unit bx cut that kept no closing line is not judged",
           blocks == {} and list(unjudged) == ["C1x"], (blocks, unjudged))
    blocks, unjudged = judge_report(unit("pass", "C1x", "start\n" + left_out + ran_lines("C1x", {})))
    expect("a unit bx cut whose closing line is whole is judged",
           (blocks, unjudged) == ({"C1x": set()}, {}), (blocks, unjudged))
    blocks, unjudged = judge_report(unit("pass", "C1x", block, pressure=lost))
    expect("a run whose status bx did not take is not the unit's output",
           (blocks, unjudged) == ({"C1x": rows(legs)}, {}), (blocks, unjudged))
    blocks, unjudged = judge_report(unit("pass", "C1x", lost) + unit("pass", "C1x", block))
    expect("the last report of a unit stands for it",
           (blocks, unjudged) == ({"C1x": rows(legs)}, {}), (blocks, unjudged))
    # Red when a pass whose tests no block shows is read as judged: a report without a passing
    # unit's output, a unit of a guarded layer whose output closes no block of its layer, a run that
    # kept no log, or a cut block; or when a layer with no guarded leg is asked for a block.
    shown = unit("pass", "C1x:a", block) + unit("pass", "C1z", "Layer C1z pass\n")
    unread = unread_tests(shown, ["C1x:a", "C1y:b", "C1z", "A"], {"C1x", "C1y", "C1z"})
    expect("each pass of a guarded layer whose block is not in the report is named, and no other",
           sorted(unread) == ["C1y:b", "C1z"] and "no output of it" in unread["C1y:b"]
           and "--show-passing" in unread["C1y:b"] and "no closing line" in unread["C1z"], unread)
    unread = unread_tests(None, ["C1x", "A"], {"C1x"})
    expect("a run that kept no log reads no test of a guarded layer",
           list(unread) == ["C1x"] and "kept no log" in unread["C1x"], unread)
    unread = unread_tests(unit("pass", "A", lost), ["A"], set())
    expect("a cut block is unread whatever the layer",
           list(unread) == ["A"] and "bx left out" in unread["A"], unread)
    expect("a block another layer closed is not this layer's",
           list(unread_tests(unit("pass", "C1x", y_block), ["C1x"], {"C1x"})) == ["C1x"])
    # Red when the logs the receipts of a commit keep are not pended, a commit off HEAD's line is
    # pended, or a commit no receipt keeps a log of reads as pended. What the store gives for a
    # commit is gate_ledger's (`kept_logs`, held by its own selftest); this is the judgement of it.
    with tempfile.TemporaryDirectory() as scratch:
        records, pending = pathlib.Path(scratch) / "records", pathlib.Path(scratch) / "pending"
        records.mkdir()
        kept_text = unit("pass", "C1x", block)
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
            rcs = (pend_kept_texts("tip", "a" * 40, True, [kept_text], records, pending),
                   pend_kept_texts("side", "b" * 40, False, [kept_text], records, pending),
                   pend_kept_texts("first", "c" * 40, True, [], records, pending))
        pended = {row for path in pending.glob("C1x.*.txt") for row in record_rows(path.read_text(encoding="utf-8"))}
        expect("a commit's kept logs are pended, one off HEAD's line is refused, and one with none says so",
               rcs == (0, 2, 1) and pended == rows(legs) and "not HEAD or an ancestor" in out.getvalue()
               and "keeps a log" in out.getvalue(), (rcs, pended, out.getvalue()))
    with tempfile.TemporaryDirectory() as scratch:
        base = pathlib.Path(scratch)
        records, pending = base / "records", base / "pending"
        records.mkdir()
        (records / "C1x.txt").write_text(render_record(record), encoding="utf-8")
        write_pending(pending, {"C1x": {row_key("C1x one", "p|t|stale"), row_key("C1x other", "p|t|z")}})
        findings, written = pend_logs([ran_lines("C1x", went)], records, pending)
        names = sorted(p.relative_to(pending).as_posix() for p in pending.rglob("*.txt"))
        expect("--pend judges a layer's rows, and writes its grown and gone rows in place of an "
               "earlier run's rows of the labels it ran, keeping those of a label it did not run",
               len(findings) == 1 and "p|src/lib.rs|b" in findings[0]
               and len(names) == 2 and names[0].startswith("C1x.") and names[1].startswith("gone/C1x.")
               and record_rows((pending / names[0]).read_text())
               == {row_key("C1x one", "p|src/lib.rs|d"), row_key("C1x other", "p|t|z")}
               and record_rows((pending / names[1]).read_text()) == {row_key("C1x one", "p|src/lib.rs|b")}
               and sorted(p.relative_to(pending).as_posix() for p in written) == names, (findings, names))
        said, findings = file_pending(pending, records)
        expect("the landing refuses a gone row with no removed row, and files nothing",
               said == [] and len(findings) == 1 and "p|src/lib.rs|b" in findings[0]
               and record_rows((records / "C1x.txt").read_text()) == record
               and len(list(pending.rglob("*.txt"))) == 2, (said, findings))
        (records / "removed.toml").write_text(row_table.render(row_table.Table(
            REMOVED_HEADER, (row_table.Row(f"C1x{SEP}p|src/lib.rs|b", "merged into a"),))))
        said, findings = file_pending(pending, records)
        expect("with its removed row the landing files the grown row and lets the gone one go",
               findings == [] and record_rows((records / "C1x.txt").read_text())
               == (record | {row_key("C1x one", "p|src/lib.rs|d"), row_key("C1x other", "p|t|z")})
               - {row_key("C1x one", "p|src/lib.rs|b")}
               and not list(pending.rglob("*.txt")), (said, findings))

    with tempfile.TemporaryDirectory() as scratch:
        base = pathlib.Path(scratch)
        start = {row_key("l", "p|t|a")}
        one = {"C1x": {row_key("l", "p|t|b"), row_key("l", "p|t|c")}}
        two = {"C1x": {row_key("l", "p|t|c"), row_key("m", "p|t|d")}, "C1y": {row_key("n", "p|t|e")}}
        results = []
        for n, order in enumerate(((one, two), (two, one), None)):
            records = base / f"r{n}"
            records.mkdir()
            (records / "C1x.txt").write_text(render_record(start), encoding="utf-8")
            left: list[pathlib.Path] = []
            if order is None:
                pend = base / f"p{n}"
                write_pending(pend, one)
                write_pending(pend, two)
                file_pending(pend, records)
                left += pend.glob("*.txt")
            else:
                for m, rows in enumerate(order):
                    pend = base / f"p{n}-{m}"
                    write_pending(pend, rows)
                    file_pending(pend, records)
                    left += pend.glob("*.txt")
            results.append(({p.name: p.read_text(encoding="utf-8") for p in sorted(records.glob("*.txt"))},
                            left))
        expect("two landings' overlapping pending files file the same record in either order, "
               "or in one landing", results[0] == results[1] == results[2]
               and not any(r[1] for r in results), results)
        expect("the filed record is the union",
               record_rows(results[0][0]["C1x.txt"]) == start | one["C1x"] | two["C1x"]
               and record_rows(results[0][0]["C1y.txt"]) == two["C1y"], results[0][0])
        same = base / "same"
        expect("two runs that grew alike write one pending file",
               len({p.name for p in write_pending(same, one) + write_pending(same, one)}) == 1)
        # Red if a pending file holds what its name does not say (the run it came from): two items that
        # carry one growth then hold two texts under one path, and meet in a conflict.
        alike = {"C1x": {row_key("C1x one", "p|t|a")}}
        writers = [write_pending(base / "carried", alike)[0],
                   pend_blocks(alike, {}, base / "none", base / "harvested")[1][0]]
        expect("every writer of one growth writes one file, byte for byte",
               len({(p.name, p.read_bytes()) for p in writers}) == 1, writers)

    log = ("x test-sets timed: C1cn hosted-ubuntu22 wz-a:population 2026-12-08T10:00:00Z 41.5\n"
           f"{TIMED}: C1cn hosted-ubuntu22 leg-b 2026-12-08T09:00:00Z 7\n"
           f"{TIMED}: C1cn hosted-ubuntu22 leg-b 2026-12-08T11:00:00Z 9\n"
           f"{TIMED}: C1cn host-a leg-b 2026-12-08T11:00:00Z 3\n"
           f"{TIMED}: C1cn Host/A leg-b 2026-12-08T11:00:00Z 3\n"
           f"{TIMED}: C1cn hosted-ubuntu22 leg-c yesterday 3\n"
           f"{TIMED}: C1cn leg-d 2026-12-08T11:00:00Z 3\n")
    expect("timed lines are read from a log by tier, the latest reading a key, a malformed one "
           "dropped", times_from_log(log) == {"C1cn": {
               "hosted-ubuntu22/wz-a:population": "2026-12-08T10:00:00Z 41.5",
               "hosted-ubuntu22/leg-b": "2026-12-08T11:00:00Z 9",
               "host-a/leg-b": "2026-12-08T11:00:00Z 3"}}, times_from_log(log))
    expect("a timed line printed is a timed line read",
           times_from_log(timed_lines("C1cn", "host-a", {"k": "2026-12-08T10:00:00Z 2"}))
           == {"C1cn": {"host-a/k": "2026-12-08T10:00:00Z 2"}})
    with tempfile.TemporaryDirectory() as scratch:
        base = pathlib.Path(scratch)
        early = {"C1cn": {"h/k": "2026-12-08T09:00:00Z 5", "h/j": "2026-12-08T09:00:00Z 2"}}
        late = {"C1cn": {"h/k": "2026-12-08T10:00:00Z 3", "h/m": "2026-12-08T10:00:00Z 1.2"}}
        filed = []
        for n, order in enumerate(((early, late), (late, early), None)):
            records = base / f"t{n}"
            if order is None:
                pend = base / f"tp{n}"
                write_times_pending(pend / "times", early)
                write_times_pending(pend / "times", late)
                file_pending(pend, records)
            else:
                for m, rows in enumerate(order):
                    pend = base / f"tp{n}-{m}"
                    write_times_pending(pend / "times", rows)
                    file_pending(pend, records)
            filed.append((records / "times" / "C1cn.txt").read_text(encoding="utf-8"))
        expect("timings filed in either order, or in one landing, keep the latest reading a key",
               filed[0] == filed[1] == filed[2]
               and times_rows(filed[0]) == {"h/j": "2026-12-08T09:00:00Z 2",
                                            "h/k": "2026-12-08T10:00:00Z 3",
                                            "h/m": "2026-12-08T10:00:00Z 1.2"}, filed)
        write_times_pending(base / "t0" / "pending" / "times",
                            {"C1cn": {"h/j": "2026-12-08T12:00:00Z 8"}})
        expect("a layer's timings are its record and its pending files folded, rounded up when told",
               timed_report(base / "t0", "C1cn", "h") == ("j 8\nk 3\nm 2\n", ""),
               timed_report(base / "t0", "C1cn", "h"))
        stamp = "2026-12-08T10:00:00Z"
        tiers = {"C1cn": {"t/a": f"{stamp} 10", "t/b": f"{stamp} 20", "t/c": f"{stamp} 90",
                          "o/a": f"{stamp} 5", "o/b": f"{stamp} 10", "o/c": f"{stamp} 10",
                          "o/x": f"{stamp} 4", "p/a": f"{stamp} 1", "p/x": f"{stamp} 100",
                          "p/y": f"{stamp} 3", "q/z": f"{stamp} 7"}}
        write_times_pending(base / "t3" / "pending" / "times", tiers)
        rows, said = timed_report(base / "t3", "C1cn", "t")
        expect("a key the tier has not read is scaled from the tier sharing the most keys with it, by "
               "the median ratio; a tier sharing none is not used",
               rows == "a 10\nb 20\nc 90\nx 8\ny 30\n"
               and said == ("test-sets: C1cn: o scaled to t by 2.000 over 3 shared key(s)\n"
                            "test-sets: C1cn: p scaled to t by 10.000 over 1 shared key(s)\n"),
               (rows, said))
        # Red if the time a run of legs says is not read, or the plan of its shards does not weigh by what comes back of it.
        import nondefault_legs  # noqa: PLC0415 -- what says a leg's time and weighs by it; no other mode needs it

        told = "".join(lane_times.line("C1bnl", "t", piece, seconds, 0.0) for piece, seconds in (("build/k", 41), ("k", 7)))
        told += lane_times.plan_lines("C1bnl", "t", [48], lambda _count: 48, {"k": 7}, 0.0)
        write_times_pending(base / "t4" / "pending" / "times", times_from_log(told))
        given = base / "seconds"
        given.write_text(timed_report(base / "t4", "C1bnl", "t")[0], encoding="utf-8")
        expect("what a run of the legs says of its times comes back to it from the record",
               told.count(TIMED) == 4 and nondefault_legs.times_of(given) == {"build/k": 41, "k": 7}, told)
        expect("--same-tier weighs the tier's own readings alone",
               timed_report(base / "t3", "C1cn", "t", True) == ("a 10\nb 20\nc 90\n", ""),
               timed_report(base / "t3", "C1cn", "t", True))

    count = "_runci_guarded_test"
    shell = (f'    {count} "C1ay x" 395 \\\n'
             "        cargo test -p a\n"
             f"    {count} C1b + cargo test -p a\n"
             f'    {count} C1c "$expect" cargo test -p a\n'
             f'    {count} C1d "$' + '{wrap[@]}" cargo test -p a\n'
             f"    {count} C1e cargo test -p a -- x\n"
             f"    {count} C1f env A=1 cargo test -p a\n"
             f"    # the old {count} C1g 3 cargo test, in prose\n"
             "    grep -qE '^test result: ok\\. 2 passed' <<<\"$out\"\n"
             "    grep -q '^test result: ok. 1 passed' log\n"
             f"    n=\"$({_SUMMARY_READER_NAME} <<<\"$out\")\"\n"
             "    && test \"$(cargo test -p a -- --list 2>/dev/null | grep -c ': test')\" = \"5\" \\\n"
             "    && test \"$(cargo test -p a -- --list | grep -c ': test')\" -eq 1 \\\n"
             "    && test \"$(cargo test -p a -- --list 2>/dev/null | grep -c ': test')\" = \"0\")\n")
    found = guard_findings("x.sh", shell)
    expect("a count before the command, a matched number of passed tests and a listing counted "
           "against a positive number are refused; a listing held to none is not",
           [f.split(":")[1] for f in found] == ["1", "3", "4", "9", "10", "11", "12", "13"], found)
    continued = (f'    {count} "C1cc $leg" \\\n'
                 "        55 cargo test -p a\n"
                 f'    {count} "C1cc b" \\\n'
                 '        "$n" \\\n'
                 "        cargo test -p a\n"
                 f'    {count} "C1cc c" \\\n'
                 "        cargo test -p a -- 55\n")
    found = guard_findings("x.sh", continued)
    expect("a count on a line the label's line continues is refused, at the call's first line",
           [f.split(":")[1] for f in found] == ["1", "3"] and "(55)" in found[0]
           and '("$n")' in found[1], found)
    labels = ("layer_a() {\n"
              f'    {count} "C1a one" cargo test -p a\n'
              f'    {count} "C1a one" cargo test -p b\n'
              f'    {count} "C1a $kind" cargo test -p a\n'
              f'    {count} "C1a $kind" cargo test -p b\n'
              "    for f in x y; do\n"
              f'        {count} "C1a $f" cargo test -p a -- "$f"\n'
              f"        {count} C1a \\\n"
              '            cargo test -p a -- "$f"\n'
              "    done\n"
              "    python3 - <<'PY'\n"
              f"{count} C1a cargo test -p a\n"
              "PY\n"
              f'    echo "done; {count} C1a"\n'
              f'    [ "$rc" -eq 0 ] && {{ {count} "C1a two" cargo test -p a || rc=1; }}\n'
              "}\n"
              "layer_b() {\n"
              f'    {count} "C1a one" cargo test -p a\n'
              "}\n")
    found = label_findings("x.sh", labels)
    expect("a label written twice in one function and a constant label a loop runs are refused; a "
           "label with an expansion, a here-document, a string and another function are not",
           [f.split(":")[1] for f in found] == ["3", "8"]
           and "names the leg at line 2 too" in found[0] and "every turn of a loop" in found[1],
           found)
    ticks = ("layer_c() {\n"
             "    (cd crates \\\n"
             "        && cargo clippy -p a \\\n"
             "        `# the arms do not offer it` \\\n"
             "        && cargo clippy -p b) || return 1\n"
             f"    {count} C1c cargo test -p a\n"
             "}\n")
    expect("a word of a backquoted comment opens no loop",
           guarded_calls(ticks) == [(6, "layer_c", False, "C1c")], guarded_calls(ticks))
    expect("the calls are read with their function and loop, a continued call at its first line",
           [(n, fn, looped, label) for n, fn, looped, label in guarded_calls(labels)]
           == [(2, "layer_a", False, '"C1a one"'), (3, "layer_a", False, '"C1a one"'),
               (4, "layer_a", False, '"C1a $kind"'), (5, "layer_a", False, '"C1a $kind"'),
               (7, "layer_a", True, '"C1a $f"'), (8, "layer_a", True, "C1a"),
               (15, "layer_a", False, '"C1a two"'), (18, "layer_b", False, '"C1a one"')],
           guarded_calls(labels))
    fixture = ('    OUT = "test result: ok. 2 passed; 0 failed"\n'
               "    PAT = r'^test result: ok\\. 2 passed'\n"
               "    PAT = f'^test result: ok\\\\. {n} passed'\n")
    found = guard_findings("x.py", fixture)
    expect("in python a regex is refused and a fixture of libtest's output is not",
           [f.split(":")[1] for f in found] == ["2", "3"], found)
    with tempfile.TemporaryDirectory() as scratch:
        root = pathlib.Path(scratch)
        (root / "scripts" / "lib").mkdir(parents=True)
        (root / "scripts" / "run-ci.sh").write_text(f"{count} C1e cargo test -p a -- x\n")
        expect("a tree with no count guard passes", check(root) == [], check(root))
        twice = f"{count} C1e cargo test -p a -- x\n{count} C1e cargo test -p a -- y\n"
        expect("--check reads the labels of a dispatch script and its libraries, not a workflow's",
               check(root, {"scripts/run-ci.sh": twice, "scripts/lib/l.sh": twice,
                            ".github/workflows/w.yml": twice})
               == [f"scripts/lib/l.sh:2: the label C1e names the leg at line 1 too; a label names one "
                   "leg of a layer, so name each by what tells it apart",
                   f"scripts/run-ci.sh:2: the label C1e names the leg at line 1 too; a label names one "
                   "leg of a layer, so name each by what tells it apart"],
               check(root, {"scripts/run-ci.sh": twice}))
        (root / "scripts" / "lib" / f"{RETIRED[1]}.py").write_text("")
        (root / "deploy" / "test-sets").mkdir(parents=True)
        (root / "deploy" / "test-sets" / "removed.toml").write_text(
            row_table.render(row_table.Table(REMOVED_HEADER, (row_table.Row(f"C1x{SEP}p|t|a", ""),))))
        found = check(root)
        expect("a retired gate back and a removed row without a reason are refused",
               len(found) == 2 and RETIRED[1] in found[0] and "no reason" in found[1], found)
        (root / "deploy" / "test-sets" / "times").mkdir()
        (root / "deploy" / "test-sets" / "times" / "C1cn.txt").write_text(
            render_times({"h/k": "2026-12-08T10:00:00Z 3", "h/a key": "2026-12-08T10:00:00Z 1",
                          "h/m": "yesterday 4", "n": "2026-12-08T10:00:00Z 2"}))
        found = [f for f in check(root) if f.startswith("deploy/test-sets/times/")]
        expect("the files a commit carries are checked as the checkout's are",
               check(root, worktree_texts(root)) == check(root)
               and check(root, {"scripts/x.sh": "    grep -q 'test result: ok. 3 passed' log\n",
                                "docs/y.sh": "    grep -q 'test result: ok. 3 passed' log\n"})
               == ["scripts/x.sh:1: a libtest summary is matched for a number of passed tests; run "
                   "the command through _runci_guarded_test, which judges the names it lists"],
               check(root, worktree_texts(root)))
        listed = ["", "scripts/run-ci.sh", "README.md", "scripts/lib/x/y.sh", "deploy/test-sets/C1a.txt",
                  ".githooks/pre-push"]
        expect("the checked paths of an index listing are its checked files, in its order",
               checked_paths(listed) == ["scripts/run-ci.sh", "deploy/test-sets/C1a.txt", ".githooks/pre-push"],
               checked_paths(listed))
        first, second = "é\nwide\n".encode(), b"two\n"
        batch = (b"1a blob " + str(len(first)).encode() + b"\n" + first + b"\n"
                 + b":gone.sh missing\n"
                 + b"2b blob " + str(len(second)).encode() + b"\n" + second + b"\n")
        staged = batch_texts(["a.sh", "gone.sh", "b.sh"], batch)
        expect("a batch's texts are read by their sizes in bytes, and a missing path has none",
               staged == {"a.sh": "é\nwide\n", "b.sh": "two\n"}, staged)
        expect("a timing row whose key has no tier or holds a space, or whose value is not a stamp "
               "and seconds, is refused",
               len(found) == 3 and "'h/a key'" in found[0] and "'h/m'" in found[1]
               and "'n'" in found[2], found)

    legs_text = row_table.render(row_table.Table(("# h",), tuple(row_table.Row(k, v) for k, v in (
        ("wz-a:*:00000001", "wz-a|hook||"), ("wz-a:*:00000001 f1", ""),
        ("wz-a:*:00000003", "wz-a|hook||"), ("wz-a:*:00000003 f2", ""),
        ("wz-a:x:::00000002", "wz-a|hook|x::|"), ("wz-a:x:::00000002 f1", ""),
        ("wz-b:*:00000004", "wz-b|hook||"), ("wz-b:*:00000004 g", "")))))
    at = "2026-12-08T10:00:00Z "
    census = counted_lane(CENSUS_LANE)
    census_times = {f"{SHARD_TIER}/wz-a:population": at + "300", f"{SHARD_TIER}/wz-d:population": at + "500",
                    f"{SHARD_TIER}/wz-e:population": at + "199.2", f"{SHARD_TIER}/wz-a:*:00000001": at + "1700"}
    units, rows = census_units(legs_text, "wz-c 30\n", census_times)
    # Red if a leg is a unit again, which C1bnl builds and names, or its old time moves the plan.
    expect("the census's units are a population a crate the legs, the record or the crate rows name, "
           "and no leg",
           units == [(f"pop-wz-{crate}", f"wz-{crate}", [f"wz-{crate}:population"]) for crate in "abcde"]
           and rows == {"wz-a:population": 300, "wz-d:population": 500, "wz-e:population": 200, "wz-c": 30},
           (units, rows))
    workflow = ("jobs:\n  census:\n    name: census\n    timeout-minutes: 30\n    strategy:\n      matrix:\n"
                f"        shard: {census.matrix}\n    env:\n      WZ_CENSUS_SHARDS: {JOB_TOTAL}\n"
                "      WZ_CENSUS_SHARD: ${{ matrix.shard }}\n  other:\n    runs-on: x\n")
    # The populations no run measured, wz-b's and wz-c's, weigh the largest of their kind, 500 s: with wz-d's three
    # of 500, and 300 and 200 deal to two jobs of 1,000 s each, where one holds 1,050.
    census_files = {LEGS_TABLE: legs_text, CENSUS_WEIGHTS: "wz-c 30\n", census.times: render_times(census_times),
                    census.path: render_shards(2), ".github/workflows/n.yml": workflow}
    expect("a census count its record gives, stated alike by its one job, is no finding",
           lane_count(census_files, census) == 2 and shard_findings(census_files, census) == [],
           (lane_count(census_files, census), shard_findings(census_files, census)))
    expect("a tree with no count of a lane and no job that states one has nothing to hold",
           all(shard_findings({LEGS_TABLE: legs_text}, lane) == [] for lane in COUNTED))
    # Any other lane's count is of what its shards said of the whole deal.
    docs = next(lane for lane in COUNTED if lane.lane != CENSUS_LANE)
    of_runs = {docs.times: render_times({f"{SHARD_TIER}/{lane_times.JOBS}": at + "10",
                                         f"{SHARD_TIER}/{lane_times.ROOMY}": at + "12",
                                         f"hosted-other/{lane_times.JOBS}": "2026-12-09T10:00:00Z 1"})}
    newer = {f"deploy/test-sets/pending/times/{docs.lane}.0.txt": render_times(
        {f"{SHARD_TIER}/{key}": "2026-12-09T10:00:00Z 20" for key in (lane_times.JOBS, lane_times.ROOMY)})}
    none = {f"{SHARD_TIER}/{key}": at + "0" for key in (lane_times.JOBS, lane_times.ROOMY)}
    counts = [lane_count(files, docs) for files in (of_runs, of_runs | newer, of_runs | {docs.path: render_shards(11)},
                                                    {docs.times: render_times(none)}, {})]
    # Red if another tier's reading, or an older one, counts the jobs, a count in force between the two moves, or a
    # lane with a piece no job holds, or none of whose runs has said, is given some count.
    expect("a lane's count is what its latest run on the tier said of the whole deal, and none where it cannot be",
           counts[:3] == [10, 20, 11] and "cut the piece" in str(counts[3])
           and counts[4] is None and shard_findings({docs.path: render_shards(7)}, docs) == [
               f"0 workflow job(s) state a count of {docs.lane}'s shards ({docs.stem}_SHARDS), and "
               f"{docs.path} is the count of one"], counts)
    # Red if the workflow may state the count again (a literal count or shard list, the copy two
    # changes of the legs each moved), or if a count the record does not give, another timeout or
    # a second job passes.
    literal = workflow.replace(census.matrix, "[0, 1, 2, 3, 4]").replace(JOB_TOTAL, '"5"')
    past = dict(census_files, **{census.path: render_shards(1)})
    # Red if a commit that adds a leg is refused for the count the queue derives on its candidate, or
    # if what the queue does not write is let past with it.
    expect("a count the legs moved past is no finding where the queue still owes it, and the rest is",
           shard_findings(past, census, True) == []
           and len(shard_findings(dict(past, **{".github/workflows/n.yml": literal}), census, True)) == 2,
           shard_findings(past, census, True))
    with tempfile.TemporaryDirectory() as scratch:
        tree = pathlib.Path(scratch)
        for rel, text in (past | {docs.path: render_shards(7)}).items():
            (tree / rel).parent.mkdir(parents=True, exist_ok=True)
            (tree / rel).write_text(text, encoding="utf-8")
        said_written = write_shards(tree)
        # Red if the landing's action needs a pending file to count again what a leg alone moved, or moves or
        # refuses the count of a lane no run has weighed.
        expect("the count the legs moved past is written again with nothing pending, and a lane with none keeps its own",
               stated_count((tree / census.path).read_text(encoding="utf-8")) == 2
               and stated_count((tree / docs.path).read_text(encoding="utf-8")) == 7
               and any(line.startswith(f"{docs.lane}: its count stays") for line in said_written), said_written)
    drifted = [shard_findings(dict(census_files, **change), census) for change in (
        {census.path: render_shards(1)},
        {".github/workflows/n.yml": literal},
        {".github/workflows/n.yml": workflow.replace("timeout-minutes: 30", "timeout-minutes: 20")},
        {".github/workflows/n.yml": workflow + f"  again:\n    env:\n      WZ_CENSUS_SHARDS: {JOB_TOTAL}\n"})]
    expect("a count the record does not give, a literal count or shard list in the workflow, another "
           "timeout and a second job are each named",
           len(drifted[0]) == 1 and "the record gives 2" in drifted[0][0]
           and len(drifted[1]) == 2 and "states WZ_CENSUS_SHARDS '5'" in drifted[1][0]
           and "lists its shards as [0, 1, 2, 3, 4]" in drifted[1][1]
           and len(drifted[2]) == 1 and "timeout-minutes 20" in drifted[2][0]
           and any(f.startswith("2 workflow job(s)") for f in drifted[3]), drifted)
    # Red if the plan job's reading of a commit is not that commit's file, if a commit it cannot
    # read gives some count rather than why, or if one from before the lane was counted stops the plan.
    commits = {("c", census.path): render_shards(4), ("odd", census.path): "x\n"}

    def show(_root: pathlib.Path, rev: str, rel: str) -> tuple[str | None, str]:
        text = commits.get((rev, rel))
        return text, "" if text is not None else f"fatal: bad object {rev}"

    held_here = {"c": True, "odd": True, "gone": None, "before": False}
    with tempfile.TemporaryDirectory() as scratch:
        tree = pathlib.Path(scratch)
        (tree / census.path).parent.mkdir(parents=True)
        (tree / census.path).write_text(render_shards(2), encoding="utf-8")
        at_rev = [shard_rows_at(tree, census, rev, show, lambda _root, rev, _rel: held_here[rev])
                  for rev in ("c", "odd", "gone", "before")]
    expect("the plan job reads a commit's shards file, says why of a commit it cannot read, and takes the "
           "checkout's of one from before the lane had a count",
           at_rev[0] == [0, 1, 2, 3] and isinstance(at_rev[1], str) and "its one row is not" in at_rev[1]
           and isinstance(at_rev[2], str) and at_rev[2].endswith("of gone does not read: fatal: bad object gone")
           and at_rev[3] == [0, 1], at_rev)
    # Red if the plan job's reading names other shards than the count in force, or reads a file out
    # of its form as some count.
    expect("the shards the plan job reads are 0 to the count less one, and a file out of its form none",
           shard_rows(render_shards(3)) == [0, 1, 2] and shard_rows("x\n") is None
           and shard_rows(render_shards(3).replace('"3"', '"0"')) is None, shard_rows(render_shards(3)))
    unwritten = {k: v for k, v in census_files.items() if k != census.path}
    expect("a job that states a lane's count with no count derived is named, with the command",
           len(shard_findings(unwritten, census)) == 1
           and "--shards --write" in shard_findings(unwritten, census)[0],
           shard_findings(unwritten, census))

    stamp = "2026-12-09T07:00:00.1234567Z "

    def hosted(*parts: str) -> str:
        return "".join(stamp + line + "\n" for part in parts for line in part.splitlines())

    passed_h = ran_lines("C1h", {"h one": {"p|src/lib.rs|a"}}) + f"{PASSED}: C1h\n"
    refused_r = ran_lines("C1r", {"r one": {"p|src/lib.rs|r"}})
    cut_c = "".join(ran_lines("C1c", {"c one": {"p|src/lib.rs|a", "p|src/lib.rs|b"}}).splitlines(True)[1:]) \
        + f"{PASSED}: C1c\n"
    run = {"id": 7, "status": "completed", "head_branch": "main", "event": "push", "head_sha": "ab"}
    jobs = [{"id": 2, "name": "two", "conclusion": "failure"}, {"id": 1, "name": "one", "conclusion": "success"}]
    got = hosted_blocks(run, jobs, {1: hosted(cut_c), 2: hosted(passed_h, refused_r)}, True)
    timed_cut = timed_lines("C1cn", "hosted-ubuntu22", {"wz-a:population": "2026-12-09T07:00:00Z 12"})
    cancelled = hosted_blocks(run, [{"id": 3, "name": "three", "conclusion": "cancelled"}],
                              {3: hosted(timed_cut, cut_c)}, True)
    expect("a job cancelled before its layer closed hands on the timings of the pieces it finished",
           cancelled.blocks == {} and cancelled.times
           == {"C1cn": {"hosted-ubuntu22/wz-a:population": "2026-12-09T07:00:00Z 12"}}, cancelled)
    expect("a layer that passed in a failed job is taken, its lines' stamps and all; a layer its last "
           "reading refused and one whose block lost a line are not",
           got.refused is None and got.blocks == {"C1h": {row_key("h one", "p|src/lib.rs|a")}}
           and len(got.said) == 2 and "layer C1c not read" in got.said[0]
           and "layer C1r not read, no line says it passed" in got.said[1], got)
    # Red if a night of the branch, or a candidate's run, is read at another commit than its jobs
    # checked out, or a run that does not say its commit is read at the branch's.
    night, whole = dict(run, event="workflow_dispatch", display_title="CI night"), "c" * 40
    expect("a dispatched night is read at the branch's commit, a candidate's run at the one it names, "
           "and one that names none is not read",
           [judged_commit(r) for r in (run, dict(run, display_title="fix: a @ b"), night,
                                       dict(night, display_title=f"CI change @ {whole}"),
                                       dict(night, display_title="CI night @ main"),
                                       dict(run, event="workflow_dispatch"))]
           == ["ab", "ab", "ab", whole, None, None]
           and hosted_blocks(night, jobs, {2: hosted(passed_h)}, True).blocks
           == {"C1h": {row_key("h one", "p|src/lib.rs|a")}}
           and "which commit" in str(hosted_blocks(dict(night, display_title="CI night @ main"), jobs, {},
                                                   True).refused))
    # --gather and --carry. Red if a test added after the run's commit is said gone from the run, one
    # with a reason is, or one with none is not.
    def row(name: str, label: str = "h one") -> str:
        return row_key(label, f"p|src/lib.rs|{name}")

    why = {f"C1h{SEP}p|src/lib.rs|told": "it went"}
    then = Records({"C1h": {row("a"), row("went"), row("told"), row("x", "h two")}}, {}, {})
    main_now = Records({"C1h": {row("a"), row("went"), row("later")}}, why, {"C1cn": {"t/k": "2026-12-09T07:00:00Z 9"}})
    ran_now = {"C1h": {row("a"), row("new"), row("told")}, "C1z": {row("z")}}
    expect("a recorded test the run's legs list no more is lost, and one that has a reason, was added after "
           "the run's commit or is of a leg that did not run is not",
           lost_rows({"C1h": {row("a")}}, then, main_now) == [f"C1h{SEP}{row('went')}"]
           and lost_rows({"C1h": {row("a")}}, main_now._replace(rows={"C1h": {row("a")}}), main_now) == []
           and lost_rows({"C1z": {row("z")}}, then, main_now) == [],
           lost_rows({"C1h": {row("a")}}, then, main_now))
    newer = {"C1cn": {"t/k": "2026-12-09T08:00:00Z 3", "t/old": "2026-12-09T07:00:00Z 1"}}
    expect("what main's records lack is kept, with no name they let go and no timing they hold a later of",
           lacked(ran_now, newer, main_now) == ({"C1h": {row("new")}, "C1z": {row("z")}}, newer)
           and lacked({"C1h": {row("a")}}, main_now.times, main_now) == ({}, {}), lacked(ran_now, newer, main_now))
    with tempfile.TemporaryDirectory() as scratch:
        kept_at = pathlib.Path(scratch)
        write_pending(kept_at, ran_now)
        write_times_pending(kept_at / "times", newer)
        texts = {f"run artifact 1, {p.relative_to(kept_at).as_posix()}": p.read_text(encoding="utf-8")
                 for p in kept_at.rglob("*.txt")}
    odd = {"run artifact 2, ../C1h.ab.txt": "", "run artifact 2, C1h.ab.txt": '"no leg"\n',
           "run artifact 2, times/C1h.ab.txt": '"k" = "soon"\n'}
    got_kept = kept_rows({**texts, **odd})
    expect("what a run kept is read back as it was written, and a file of another name or form is said and "
           "left out", got_kept[:2] == (ran_now, newer) and len(got_kept[2]) == 3, got_kept)
    # Red if a landing carries again what an item ahead of it does, or leaves out what none does.
    place = PENDING_DIR.relative_to(ROOT).as_posix()
    carried = {f"{place}/{name.rpartition(', ')[2]}": text for name, text in texts.items() if "C1z" not in name}
    trees = {"bare": {}, "first": carried, "second": {**carried, f"{place}/gone/C1h.ab.txt": "", f"{place}/README.md": "x\n"}}

    def of_trees(args: list[str], given: bytes = b"") -> bytes:
        if args[0] == "ls-tree":
            return "".join(f"100644 blob {path}\t{path}\n" for path in trees[args[2]]).encode()
        return b"".join(f"{path} blob {len(carried[path].encode())}\n{carried[path]}\n".encode()
                        for path in given.decode().splitlines())

    ahead = pended_at(["bare", "first", "second"], of_trees)
    expect("what the items ahead carry is read once, by its file, and no other file with it",
           ahead == {path[len(place) + 1:]: text for path, text in carried.items()} and pended_at([], of_trees) == {}, ahead)
    expect("a landing carries what main and the items ahead of it lack, and no more",
           lacked(ran_now, newer, with_pended(main_now, ahead)) == ({"C1z": {row("z")}}, {}),
           lacked(ran_now, newer, with_pended(main_now, ahead)))
    listener = (ROOT / ".github/workflows/lane-verdicts.yml")
    if listener.is_file():
        text = listener.read_text(encoding="utf-8")
        expect("the listener keeps what a reading wrote under the name a landing asks for",
               len(re.findall(rf"^ +name: {HOSTED_NAME}\n +path: test-records/\n +retention-days: {HOSTED_DAYS}\n",
                              text, re.M)) == 1
               and "--out test-records" in text)
    refusals = [hosted_blocks(dict(run, event="pull_request"), jobs, {}, True).refused,
                hosted_blocks(dict(run, head_branch="other"), jobs, {}, True).refused,
                hosted_blocks(dict(run, status="in_progress"), jobs, {}, True).refused,
                hosted_blocks(run, jobs, {}, False).refused]
    expect("a pull request's run, a run of another branch, an unfinished run and a commit main does not "
           "hold are refused whole",
           all(refusals) and "pull_request" in str(refusals[0]) and "other" in str(refusals[1])
           and "not completed" in str(refusals[2]) and "not an ancestor" in str(refusals[3]), refusals)
    with tempfile.TemporaryDirectory() as scratch:
        base = pathlib.Path(scratch)
        _, written = pend_blocks(got.blocks, got.times, base / "records", base / "pending")
        expect("a hosted run's rows are pended",
               len(written) == 1
               and record_rows(written[0].read_text()) == {row_key("h one", "p|src/lib.rs|a")},
               [p.read_text() for p in written])
    runci_text = (ROOT / RUNCI).read_text(encoding="utf-8")
    expect("run_layer prints the line a harvest takes a layer's rows beside, after its last reading",
           re.search(r'_runci_read_lane "\$name" \|\| reading=\$\?\n(?:.*\n){1,12}?\s*echo "' + PASSED
                     + r': \$name"', runci_text) is not None)

    # Red if a `cargo test` whose exit is its verdict is not found, if a judged run, a build, a
    # listing, a message or a step's name is, or if the list's rows are not held both ways.
    shell = ('  - name: Layer X -- cargo test -p a\n'
             '    run: |\n'
             '      (cd crates && cargo test -p a --lib) && ok=PASS\n'
             '      _runci_guarded_test "X b" cargo test -p b --lib x\n'
             '      cargo test -p c --no-run\n'
             '      out="$(cd crates && cargo test -p d -- --list 2>&1)"\n'
             '      echo "  X FAIL: cargo test -p e exited 1"\n'
             '      got="$(cd crates && cargo test -p f --lib y 2>&1)"\n'
             '      _x_cargo test -p wz-session-core \\\n'
             '          --features storage-profile\n'
             '      (cd crates && cargo test -p a --lib) && again=PASS\n')
    expect("a run no judge reads is found, through a wrapper and a substitution, and nothing else",
           unjudged_runs(shell) == [(3, "cargo test -p a --lib"), (8, "cargo test -p f --lib y"),
                                    (9, "_x_cargo test -p wz-session-core --features storage-profile"), (11, "cargo test -p a --lib")],
           unjudged_runs(shell))
    wf = ".github/workflows/x.yml"
    found = unjudged_findings({wf: shell, "deploy/test-sets/C1x.txt": shell})
    expect("each site of a workflow is refused by its line, and a file no shell reads is not read",
           [f.split(": ", 1)[0] for f in found] == [f"{wf}:{n}" for n in (3, 8, 9, 11)], found)
    expect("a quoted `#` starts no comment, so a label that holds one judges the command after it",
           unjudged_runs('_runci_guarded_test "M a #join= b" \\\n    cargo test -p q x\n') == []
           and _code("a 'b # c' # d") == "a 'b # c' ", _code("a 'b # c' # d"))
    expect("a script is read as a workflow is",
           [f.split(": ", 1)[0] for f in unjudged_findings({"scripts/x.sh": "cargo test -p q x\n"})]
           == ["scripts/x.sh:1"], unjudged_findings({"scripts/x.sh": "cargo test -p q x\n"}))


    # reach: the ignored tests of a text, the binaries a file prints under, and whether a record
    # holds a run of each.
    src = ('/// a doc comment that says #[ignore] opens nothing\n'
           '#[test]\n#[ignore = "a reason, with } and { in it"]\nfn top() {}\n'
           '#[cfg(test)]\nmod tests {\n'
           '    #[test]\n    fn plain() {}\n'
           '    #[ignore]\n    #[tokio::test]\n    async fn above() {}\n'
           '    #[test]\n    #[cfg_attr(not(feature = "x"), ignore)]\n    fn sometimes() {}\n'
           '    #[ignore]\n    fn not_a_test() {}\n'
           '    mod inner {\n        #[test]\n        #[ignore = "child"]\n        fn kid() {}\n    }\n'
           '    #[test]\n    fn parent() {\n        let s = "child_test(\\"no\\")";\n'
           '        child_test("tests::inner::kid").output();\n    }\n'
           '}\n'
           'fn outside() { child_test(name()); }\n')
    tests, made = rust_items(src)
    expect("an ignored test is read with its inline modules and line, whatever order its attributes",
           tests == [("top", 4), ("tests::above", 11), ("tests::sometimes", 14), ("tests::inner::kid", 20)], tests)
    expect("a child call is read with the fn whose body makes it, a literal in a string is none",
           made == [("tests::parent", "tests::inner::kid"), ("outside", "")], made)
    expect("a manifest's members, its package, library and test targets are read",
           workspace_members('[workspace]\nmembers = [\n    "a", # "b"\n    "c/d",\n]\nexclude = ["e"]\n')
           == ["a", "c/d"]
           and manifest_package("crates/a", '[package]\nname = "wz-a"\n[lib]\nname = "liba"\n'
                          '[[test]]\nname = "big"\npath = "tests/big/main.rs"\n')
           == Package("wz-a", "crates/a", ("liba", "src/lib.rs"), {"tests/big/main.rs": "big"}))
    pkg = Package("wz-a", "crates/a", ("wz_a", "src/lib.rs"), {"tests/big/main.rs": "large"})
    expect("a file's binaries: the library's and main's under src/, a bin's, a test target's",
           [sorted(binary_keys(pkg, rel)) for rel in
            ("src/x/y.rs", "src/bin/tool.rs", "tests/one.rs", "tests/big/files/f.rs", "benches/b.rs")]
           == [["wz_a|bin", "wz_a|src/lib.rs", "wz_a|src/main.rs"], ["tool|bin", "tool|src/bin/tool.rs"],
               ["one|bin", "one|tests/one.rs"], ["large|bin", "large|tests/big/main.rs"], []])
    expect("a file's modules under its target",
           [file_modules(rel) for rel in ("src/lib.rs", "src/a/b.rs", "src/a/mod.rs", "tests/it/files/x.rs",
                                          "tests/one.rs", "src/bin/t/m.rs")]
           == [(), ("a", "b"), ("a",), ("files", "x"), (), ("m",)])
    lib = frozenset({"wz_a|src/lib.rs", "wz_a|bin"})
    it_a, it_b = frozenset({"it|tests/it/main.rs"}), frozenset({"it|tests/it/main.rs"})
    ign = [Ignored("wz-a", "crates/a/src/lib.rs", "tests::run", 1, lib),
           Ignored("wz-a", "crates/a/tests/it/files/x.rs", "t", 2, it_a, ("files", "x")),
           Ignored("wz-b", "crates/b/tests/it/files/y.rs", "u", 3, it_b, ("files", "y")),
           Ignored("wz-a", "crates/a/src/one.rs", "tests::same", 4, lib, ("one",)),
           Ignored("wz-a", "crates/a/src/two.rs", "tests::same", 5, lib, ("two",)),
           Ignored("wz-a", "crates/a/src/lib.rs", "tests::kid", 6, lib),
           Ignored("wz-a", "crates/a/benches/b.rs", "b", 7, frozenset())]
    shared = {"it|tests/it/main.rs": {"wz-a", "wz-b"}}
    calls = [ChildRun("wz-a", "crates/a/src/lib.rs", "tests::parent", "tests::kid", lib)]
    got = reach(ign, calls, shared, {"wz_a|src/lib.rs|tests::run", "wz-a|tests/it/main.rs|files::x::t",
                                     "it|tests/it/main.rs|files::y::u", "wz_a|src/lib.rs|one::tests::same"})
    expect("a run under the binary's key or the package's is a run; a shared key's is not",
           got["wz-a/crates/a/src/lib.rs:tests::run"] is None and got["wz-a/crates/a/tests/it/files/x.rs:t"] is None
           and "print alike" in (got["wz-b/crates/b/tests/it/files/y.rs:u"] or ""), got)
    expect("two ignored tests of one path in a binary are told apart by their files' modules",
           got["wz-a/crates/a/src/one.rs:tests::same"] is None
           and "no leg" in (got["wz-a/crates/a/src/two.rs:tests::same"] or ""), got)
    expect("a child whose parent no record runs says so, and a test in no binary says that",
           "tests::parent" in (got["wz-a/crates/a/src/lib.rs:tests::kid"] or "")
           and "no test binary" in (got["wz-a/crates/a/benches/b.rs:b"] or ""), got)
    expect("a run of the test binary by itself is a run",
           reach(ign, calls, shared, {"wz_a|bin|tests::run"})["wz-a/crates/a/src/lib.rs:tests::run"] is None)
    got2 = reach(ign, calls, shared, {"wz-a|src/lib.rs|tests::parent"})
    expect("a child is run where a record runs its parent",
           got2["wz-a/crates/a/src/lib.rs:tests::kid"] is None
           and got2["wz-a/crates/a/src/lib.rs:tests::run"] is not None, got2)
    got3 = reach(ign, [calls[0]._replace(package="wz-b")], shared, {"wz-a|src/lib.rs|tests::parent"})
    expect("a parent of another package runs no child", got3["wz-a/crates/a/src/lib.rs:tests::kid"] is not None, got3)

    pa = Package("wz-a", "crates/a", ("wz_a", "src/lib.rs"), {})
    pb = Package("wz-b", "crates/b", ("wz_b", "src/lib.rs"), {"tests/it/main.rs": "wz_b_it"})
    pc = Package("wz-c", "crates/c", ("wz_a", "src/lib.rs"), {}, False)
    files = {"wz-a": ["src/lib.rs", "tests/it/main.rs"], "wz-b": ["src/lib.rs", "tests/it/main.rs"],
             "wz-c": ["src/lib.rs"]}
    expect("a test binary two packages name alike is found, a named one and an untested library are not",
           alike_binaries([pa, pb, pc], files) == {}
           and alike_binaries([pa, pb._replace(tests={})], files) == {"it|tests/it/main.rs": {"wz-a", "wz-b"},
                                                                      "it|bin": {"wz-a", "wz-b"}},
           alike_binaries([pa, pb._replace(tests={})], files))
    expect("a manifest's boolean is read, and an untested library is said so",
           not manifest_package("crates/c", '[package]\nname = "c"\n[lib]\ntest = false\n').lib_tested)

    # drops: the recorded tests a change takes away. The names are those a reader of the text alone, or
    # of one package alone, once called gone while their legs ran them.
    class Texts(_Tree):
        def __init__(self, files: dict[str, str]) -> None:
            super().__init__(ROOT, None)
            self.files = files

        def listed(self, where: str) -> list[str]:
            return [p for p in self.files if p.startswith(f"{where}/")]

        def texts(self, paths: list[str]) -> dict[str, str]:
            return {p: self.files[p] for p in paths if p in self.files}

        def grep(self, patterns: list[str], where: list[str], fixed: bool = True) -> list[tuple[str, str]]:
            # Red when what the records hold is searched for name by name again.
            assert not fixed, patterns
            return [(path, line) for path, text in self.files.items() if path.startswith("crates/")
                    for line in text.splitlines() if re.search(r'path\s*=\s*"[^"]*\.rs"', line)]

    def fns(*names: str) -> str:
        return "".join(f"    #[test]\n    fn {name}() {{}}\n" for name in names)

    def tests_of(*names: str) -> str:
        return "#[cfg(test)]\nmod tests {\n" + fns(*names) + "}\n"

    row_test, sized_test, embedded, image_test = laid = (
        "a_row_zeroes_the_struct_and_lays_its_fields", "a_sized_struct_is_written_no_further_than_it_declares",
        "an_embedded_struct_takes_its_own_set_under_the_outer_one",
        "an_image_runs_to_its_last_default_and_the_bytes_past_it_are_zeroed")
    datagrams = [form.format(face) for face in ("dialed", "accepted", "group") for form in (
        "a_steady_state_of_{}_datagrams_allocates_nothing", "a_burst_of_{}_datagrams_allocates_nothing",
        "{}_datagrams_held_by_the_session_allocate_nothing", "{}_datagrams_past_the_small_class_allocate_nothing")]
    open_gate = "an_open_gate_has_no_size_and_its_numbers_have_no_value"
    key_layers = ("C1bb", "C1e", "C1as", "C1be", "C1d", "C1c", "C1p")
    shared_rs, core_rs = "crates/wz-capi-pico/src/option_defaults.rs", "crates/wz-session-core/src"
    pool_rs = "crates/wz-runtime-tokio/tests/datagram_rx_pool_allocations.rs"

    def pool(names: list[str], extra: str = "") -> str:
        return ("macro_rules! zero_allocation_tests {\n    ($($name:ident: $path:expr;)*) => {$(\n        #[test]\n"
                "        fn $name() { measure($path); }\n    )*};\n}\n" + extra + "zero_allocation_tests! {\n"
                + "".join(f"    {n}: Path::Dial;\n" for n in names) + "}\n#[test]\nfn plain() {}\n")

    def record(*names: str) -> str:
        return render_record({f"leg{SEP}{name}" for name in names})

    crates = ("wz-capi-c", "wz-capi-pico", "wz-runtime-tokio", "wz-session-core")
    stood = {
        "Cargo.toml": "[workspace]\nmembers = [\n" + "".join(f'    "crates/{c}",\n' for c in crates) + "]\n",
        **{f"crates/{c}/Cargo.toml": f'[package]\nname = "{c}"\n' for c in crates},
        "crates/wz-capi-c/src/lib.rs": '#[path = "../../wz-capi-pico/src/option_defaults.rs"]\nmod option_defaults;\n',
        "crates/wz-capi-pico/src/lib.rs": "mod option_defaults;\n",
        shared_rs: "fn lay(x: [u8; 4]) {}\n" + tests_of(*laid),
        "crates/wz-runtime-tokio/src/lib.rs": "mod a;\n",
        "crates/wz-runtime-tokio/src/a.rs": tests_of("one", "two"),
        "crates/wz-runtime-tokio/tests/other.rs": "mod support;\n",
        "crates/wz-runtime-tokio/tests/support/mod.rs": tests_of("helps"),
        pool_rs: pool(datagrams),
        f"{core_rs}/lib.rs": '#[cfg_attr(not(feature = "key-set-closed"), path = "key_gate_open.rs")]\n'
                             "pub mod key_gate;\n",
        f"{core_rs}/key_gate.rs": tests_of("a_closed_gate_counts", "in_both"),
        f"{core_rs}/key_gate_open.rs": tests_of(open_gate, "in_both"),
        "deploy/test-sets/C1cq.txt": record(*(f"wz-capi-c|src/lib.rs|option_defaults::tests::{n}" for n in laid)),
        "deploy/test-sets/C1bq.txt": record(*(f"wz-runtime-tokio|tests/datagram_rx_pool_allocations.rs|{n}"
                                              for n in (*datagrams, "plain"))),
        "deploy/test-sets/C1f.txt": record("wz-runtime-tokio|src/lib.rs|a::tests::one", "wz_runtime_tokio|bin|a::tests::two",
                                           "wz-runtime-tokio|tests/other.rs|support::tests::helps"),
        **{f"deploy/test-sets/{layer}.txt": record(*(f"wz-session-core|src/lib.rs|key_gate::tests::{n}"
                                                     for n in (open_gate, "in_both"))) for layer in key_layers}}

    def change(**to: str | None) -> tuple[list[tuple[str, str]], list[tuple[str, str]]]:
        """What the change that writes each file of `to` (by its key in `files_at`) drops."""
        given = {files_at[k]: v for k, v in to.items()}
        after = {k: v for k, v in {**stood, **given}.items() if v is not None}
        return dropped(Texts(stood), Texts(after), [p for p in given if p.endswith(".rs")])

    files_at = {"shared": shared_rs, "pool": pool_rs, "a": "crates/wz-runtime-tokio/src/a.rs", "tokio": "crates/wz-runtime-tokio/src/lib.rs",
                "b": "crates/wz-runtime-tokio/src/b.rs", "a_dir": "crates/wz-runtime-tokio/src/a/mod.rs",
                "helper": "crates/wz-runtime-tokio/tests/support/mod.rs", "opened": f"{core_rs}/key_gate_open.rs",
                "closed": f"{core_rs}/key_gate.rs", "capi": "crates/wz-capi-c/src/lib.rs", "removed": REMOVED_FILE,
                "newer": f"{core_rs}/key_gate_none.rs", "core": f"{core_rs}/lib.rs"}

    def gone_row(layer: str, name: str) -> str:
        return row_table.render(row_table.Table(REMOVED_HEADER, (row_table.Row(f"{layer}{SEP}{name}", "why"),)))

    in_c = "wz-capi-c|src/lib.rs|option_defaults::tests::"
    # Red if a file is read at its place under its own package alone, so that a package that takes it by a
    # `#[path]` keeps or loses names nobody says.
    got = change(shared=stood[shared_rs].replace("fn lay", "fn laid"))
    expect("the four tests of a file another package takes stand while the file holds them", got == ([], []), got)
    got = change(shared=tests_of(row_test, sized_test, embedded))
    expect("one taken from the shared file is refused where the other package's leg ran it",
           got == ([("C1cq", in_c + image_test)], []), got)
    got = change(capi="")
    expect("the tests a package takes by a path go with the line that takes them",
           got == ([("C1cq", in_c + n) for n in sorted(laid)], []), got)
    # Red if a name only a macro makes is refused, or if one that went from the macro's words is not said.
    in_pool = "wz-runtime-tokio|tests/datagram_rx_pool_allocations.rs|"
    got = change(pool=pool(datagrams, "static MORE: u8 = 1;\n"))
    expect("the twelve tests a macro makes stand while its words do", got == ([], []), got)
    got = change(pool=pool(datagrams[2:]))
    expect("two taken from a macro's words are said to be unread, and not refused",
           got == ([], sorted(("C1bq", in_pool + n) for n in datagrams[:2])), got)
    got = change(pool=pool([*datagrams, "plain"]).replace("#[test]\nfn plain() {}\n", ""))
    expect("a test whose fn went into a macro's words is unread", got == ([], [("C1bq", in_pool + "plain")]), got)
    got = change(pool=pool(datagrams).replace("#[test]\nfn plain() {}\n", "fn other() { say!(plain); }\n"))
    expect("a word a fn's own macro is given makes no test", got == ([("C1bq", in_pool + "plain")], []), got)
    got = rust_text("fn f(x: [u8; 4]) { say!(plain); }\nmake!(kept);\n")
    expect("a `;` in a fn's own head does not part it from its body", got.words == {"make", "kept"}, got)
    # Red if a module's file named by an attribute is read at the place its own name gives.
    in_gate = "wz-session-core|src/lib.rs|key_gate::tests::"
    got = change(opened=stood[files_at["opened"]] + "// more\n", closed="")
    expect("the open gate's test stands in the seven layers, in the file the attribute names", got == ([], []), got)
    got = change(opened=tests_of("in_both"))
    expect("taken away, it is refused in each of them",
           got == (sorted((layer, in_gate + open_gate) for layer in key_layers), []), got)
    # Red if a name one file of a module lost is refused while the module's other file, untouched, holds it.
    got = change(opened=tests_of(open_gate))
    expect("a test the module's other file holds has not gone", got == ([], []), got)
    got = change(opened=None, newer=stood[files_at["opened"]], core=stood[files_at["core"]].replace("_open", "_none"))
    expect("a file the attribute names anew holds what the old one did", got == ([], []), got)
    # The rule itself.
    in_a = "wz-runtime-tokio|src/lib.rs|a::tests::"
    got = change(a=tests_of("two"))
    expect("a recorded test taken away with no row is refused by its layer", got == ([("C1f", in_a + "one")], []), got)
    got = change(a=tests_of("two"), removed=gone_row("C1f", in_a + "one"))
    expect("its row in removed.toml lets it go", got == ([], []), got)
    got = change(a=tests_of("two"), removed=gone_row("C1g", in_a + "one"))
    expect("another layer's row does not", got == ([("C1f", in_a + "one")], []), got)
    got = change(a=tests_of("one"))
    expect("a name recorded of the binary run by itself is judged too", got == ([("C1f", "wz_runtime_tokio|bin|a::tests::two")], []), got)
    got = change(a=None, a_dir=tests_of("one", "two"))
    expect("a module whose file moved keeps its tests", got == ([], []), got)
    got = change(a=None, b=tests_of("one", "two"), tokio="mod b;\n")
    expect("a module renamed takes the old names away", got[0] == [("C1f", in_a + "one"), ("C1f", "wz_runtime_tokio|bin|a::tests::two")], got)
    got = change(a=tests_of("two").replace("mod tests {", "mod tests { /* #[test] fn one() {} */"))
    expect("a test in a comment is none", got == ([("C1f", in_a + "one")], []), got)
    got = change(helper=tests_of("other"))
    expect("a helper directory's test is a module of the target that names it",
           got == ([("C1f", "wz-runtime-tokio|tests/other.rs|support::tests::helps")], []), got)
    # A reason that names the test that holds the promise now. Red if a name no run prints is taken, if the
    # test it names may go in silence, or if a change is asked for a row it did not write and did not break.
    def names(why: str) -> str:
        return row_table.render(row_table.Table(REMOVED_HEADER, (row_table.Row(f"C1f{SEP}x|src/lib.rs|y", why),)))

    def broken(was: dict[str, str], **to: str | None) -> list[tuple[str, str]]:
        """What the reasons name in vain after the change that writes each file of `to` over `was`."""
        given = {files_at[k]: v for k, v in to.items()}
        after = {k: v for k, v in {**stood, **was, **given}.items() if v is not None}
        rows = unheld_by_change(Texts({**stood, **was}), Texts(after), [p for p in given if p.endswith(".rs")])
        return [(package, path) for _, package, path in rows]

    tokio = "wz-runtime-tokio"
    got = [broken({}, removed=names(f"held by {why}")) for why in (
        f"{tokio} a::tests::one", f"{tokio} a::tests", f"{tokio}'s a::tests::two and wz-capi-c option_defaults::tests")]
    expect("a reason names a test or a module of the tree", got == [[], [], []], got)
    got = broken({}, removed=names(f"held by {tokio} a::one and {tokio} a::tests::two and wz-none a::tests::one"))
    expect("a name without its inline module, or of a package the tree has not, is refused, and the one beside it is not",
           got == [("wz-none", "a::tests::one"), (tokio, "a::one")], got)
    got = broken({}, removed=names("held by its twin, one, and by a_bare_name"))
    expect("a reason that names no path is not read", got == [], got)
    by_dir = {"Cargo.toml": '[workspace]\nmembers = [\n    "crates/wz-z",\n]\n', "crates/wz-z/src/lib.rs": tests_of("in_z"),
              "crates/wz-z/src/deep/links/tests.rs": fns("in_deep"), "crates/wz-z/Cargo.toml": '[package]\nname = "zenoh"\n'}
    got = [broken(by_dir, removed=names(f"held by {package} {path}")) for package, path in (
        ("wz-z", "tests::in_z"), ("zenoh", "tests::in_z"), ("wz-z", "tests::in_y"))]
    expect("a package is named by its directory or its name", got == [[], [], [("wz-z", "tests::in_y")]], got)
    got = [broken(by_dir, removed=names(f"held by wz-z {path}")) for path in ("deep::links", "deep::link")]
    expect("a module is held by the tests of a file under it", got == [[], [("wz-z", "deep::link")]], got)
    said = {REMOVED_FILE: names(f"held by {tokio} a::tests::one")}
    got = broken(said, a=tests_of("two"))
    expect("a test a standing reason names does not go in silence", got == [(tokio, "a::tests::one")], got)
    got = broken(said, a=tests_of("two"), removed=names(f"held by {tokio} a::tests::two"))
    expect("CONTROL: it goes with the reason named anew", got == [], got)
    got = broken({REMOVED_FILE: names(f"held by {tokio} a::tests")}, a="")
    expect("nor does a module of tests one names", got == [(tokio, "a::tests")], got)
    got = broken(said, a=tests_of("one"))
    expect("a test no reason names goes with none asked", got == [], got)
    got = broken({REMOVED_FILE: names(f"held by {tokio} a::never")}, a=tests_of("one"))
    expect("a reason that stood broken is not asked of a change that did not break it", got == [], got)
    # Red if git is asked for another tree than the one named: the parent, the index or a commit.
    with tempfile.TemporaryDirectory() as scratch:
        root = pathlib.Path(scratch)
        # A hook's own repository must not be the one the fixture's git reads.
        saved = {k: os.environ.pop(k) for k in list(os.environ) if k.startswith("GIT_")}
        try:
            def run_git(*args: str) -> None:
                subprocess.run(["git", "-c", "user.name=s", "-c", "user.email=s@invalid", "-c", "core.hooksPath=/dev/null",
                                "-c", "commit.gpgsign=false", *args], cwd=root, check=True, stdout=subprocess.DEVNULL)

            for path, text in stood.items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text, encoding="utf-8")
            run_git("init", "-q")
            run_git("add", ".")
            run_git("commit", "-q", "-m", "stood")
            (root / files_at["a"]).write_text(tests_of("two"), encoding="utf-8")
            unstaged = dropped_at(root, "HEAD", ":")
            run_git("add", ".")
            (root / files_at["a"]).write_text(stood[files_at["a"]], encoding="utf-8")
            staged = dropped_at(root, "HEAD", ":")
            run_git("commit", "-q", "-m", "one goes")
            (root / files_at["shared"]).write_text(tests_of(*laid[:3]), encoding="utf-8")
            run_git("commit", "-q", "-m", "another goes", files_at["shared"])
            landed = dropped_at(root, "HEAD~2", "HEAD~1"), dropped_at(root, "HEAD~2", "HEAD")
        finally:
            os.environ.update(saved)
    one, other = ("C1f", in_a + "one"), ("C1cq", in_c + image_test)
    expect("the index is judged against the parent, and a range by its two commits, never the worktree",
           (unstaged, staged, landed) == (([], []), ([one], []), (([one], []), ([other, one], []))),
           (unstaged, staged, landed))
    # Red if the reader loses a form the real files have: what the records hold at the places of the files
    # the arms above are drawn from is in them, or could be made by their macros.
    real = _Tree(ROOT, None)
    drawn = [shared_rs, pool_rs, f"{core_rs}/key_gate.rs", f"{core_rs}/key_gate_open.rs"]
    if (ROOT / ".git").exists() and len(real.texts(drawn)) == len(drawn):
        there = held_by(TestPlaces(real), drawn)
        text = real.texts([REMOVED_FILE]).get(REMOVED_FILE)
        let_go = {row.key for row in row_table.parse(text).rows} if text else set()
        rows_there = {row for row in recorded_rows(real, lambda name: name.startswith((in_c, in_pool, in_gate)))
                      if f"{row[0]}{SEP}{row[1]}" not in let_go}
        lost_there = sorted(r for r in rows_there if r[1] not in there.tests and not there.makes(r[1]))
        expect("the real files hold what the records say ran of them", bool(rows_there) and not lost_there, lost_there)
    expect("a change of no Rust file is not asked", dropped(Texts(stood), Texts({}), []) == ([], []))

    # -- a run by hand
    typed = ["cargo", "test", "--manifest-path", "Cargo.toml", "-p", "app", "--test", "it", "one", "--", "two", "--skip", "x"]
    expect("a command's filters are its words that are no option and no option's value",
           filters_of(typed) == (["one", "two"], False) and filters_of([*typed, "--exact"]) == (["one", "two"], True),
           filters_of(typed))
    expect("a manifest is named from where it was typed",
           from_crates(["cargo", "test", "--manifest-path", "Cargo.toml", "--", "--manifest-path=x"], ROOT)
           == ["cargo", "test", "--manifest-path", "../Cargo.toml", "--", "--manifest-path=x"]
           and from_crates(["--manifest-path=conformance/Cargo.toml"], ROOT) == ["--manifest-path=../conformance/Cargo.toml"])

    def by_hand(run: HandRun, *typed_words: str, found: tuple[Standing, ...] = ()) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
            rc = run_by_hand(list(typed_words), ROOT, lambda _argv: run, lambda *_: (list(found), len(found)))
        return rc, out.getvalue()

    call = ("cargo", "test", "-p", "app", "gone", "a::kept")
    kept = frozenset({"m::a::kept"})
    got = by_hand(HandRun(1, 0, frozenset()), *call[:5],
                  found=(Standing("app|src/lib.rs|m::gone", "crates/app/src/m.rs:3", ('feature = "deep"',), "COMMAND"),))
    expect("a filter that selects no test is red, and says where the test is and what runs it",
           got[0] == 1 and all(w in got[1] for w in ("'gone'", "crates/app/src/m.rs:3", 'feature = "deep"', "COMMAND")), got)
    got = by_hand(HandRun(0, 1, kept), *call)
    expect("a filter that selects none is red beside one that passed, and it alone is named",
           got[0] == 1 and "'gone'" in got[1] and "kept" not in got[1], got)
    expect("CONTROL: every filter selected and passed is green", by_hand(HandRun(0, 1, kept), *call[:4], "kept") == (0, ""))
    expect("a whole name is not a part of one", by_hand(HandRun(0, 1, kept), *call[:4], "kept", "--", "--exact")[0] == 1)
    expect("a red run says nothing of its filters: which tests it listed is not known",
           by_hand(HandRun(1, 2, kept), *call) == (1, ""))
    expect("a run that was never judged keeps its status", by_hand(HandRun(101, None, frozenset()), *call) == (101, ""))
    expect("only a cargo test of one package is taken",
           [by_hand(HandRun(0, 1, kept), *words)[0] for words in (("cargo", "test", "kept"), ("cargo", "build", "-p", "app"),
                                                                ("cargo", "test", "-p", "a", "-p", "b"))] == [2, 2, 2])

    # A cargo that holds one test, which a filter of its name selects.
    with tempfile.TemporaryDirectory() as scratch:
        fake = pathlib.Path(scratch) / "cargo"
        fake.write_text('#!/bin/sh\necho "     Running unittests src/lib.rs (target/debug/deps/app-0123456789abcdef)" >&2\n'
                        'list=no took=no broken=no\nfor w in "$@"; do\n'
                        '  case "$w" in --list) list=yes ;; kept) took=yes ;; broken) broken=yes ;; esac\ndone\n'
                        '[ "$broken" = no ] || exit 101\n'
                        'if [ "$list" = yes ]; then [ "$took" = no ] || echo "m::kept: test"; exit 0; fi\n'
                        'n=0; [ "$took" = no ] || { n=1; echo "test m::kept ... ok"; }\n'
                        'echo "test result: ok. $n passed; 0 failed; 0 ignored; 0 measured; 0 filtered out"\n', encoding="utf-8")
        fake.chmod(0o755)
        path = os.environ["PATH"]
        os.environ["PATH"] = f"{scratch}{os.pathsep}{path}"
        try:
            went = [through_the_door(["cargo", "test", "-p", "app", word], subprocess.DEVNULL) for word in ("kept", "gone", "broken")]
        finally:
            os.environ["PATH"] = path
    expect("the door says what ran, that a filter selected none, and that nothing was judged",
           went == [HandRun(0, 1, frozenset({"m::kept"})), HandRun(1, 0, frozenset()), HandRun(1, None, frozenset())], went)

    # Where a test stands and what builds it, over a workspace of one package.
    from git_tree import Fixture  # noqa: PLC0415 -- the fixture's alone

    manifest = ('[package]\nname = "app"\nversion = "0.0.0"\nedition = "2021"\n[features]\ndefault = []\nwide = ["deep"]\n'
                'deep = []\nalone = []\nnever = []\nasked = []\n[[test]]\nname = "it"\nrequired-features = ["asked"]\n')
    table = row_table.legs_text(["app|lane|wide|deep::", "app|lane|alone,wide|"])
    saved = {k: os.environ.pop(k) for k in list(os.environ) if k.startswith("GIT_")}
    try:
        with Fixture() as fx:
            fx.commit({"Cargo.toml": '[workspace]\nmembers = [\n    "crates/app",\n]\n',
                       "Cargo.lock": 'version = 4\n\n[[package]]\nname = "app"\nversion = "0.0.0"\n',
                       "crates/app/Cargo.toml": manifest, row_table.LEGS_TABLE: table,
                       "crates/app/tests/it.rs": "#[test]\nfn whole() {}\n",
                       "crates/app/src/lib.rs": '#[cfg(feature = "deep")]\nmod deep;\n' + tests_of("plain"),
                       "crates/app/src/deep.rs": tests_of("held").replace("    #[test]", '    #[cfg(feature = "never")]\n    #[test]\n'
                                                                          "    fn off() {}\n    #[test]", 1)})
            stands = {word: standing(fx.root, word, False, "app")[0] for word in ("plain", "held", "off", "whole", "nowhere")}
            many = standing(fx.root, "tests::", False, "other")
    finally:
        os.environ.update(saved)
    base = "python3 scripts/lib/test_sets.py --run -- cargo test --manifest-path Cargo.toml -p app "
    expect("a test the package's plain build holds is run by it",
           stands["plain"] == [Standing("app|src/lib.rs|tests::plain", "crates/app/src/lib.rs:6", (), base + "plain")],
           stands["plain"])
    expect("a test under a feature its module is under is run by the leg with the fewest features that turns it on",
           stands["held"] == [Standing("app|src/lib.rs|deep::tests::held", "crates/app/src/deep.rs:7", ('feature = "deep"',),
                                       base + "--features wide held")], stands["held"])
    expect("one no leg builds is run by the features its predicates name",
           [t.command for t in stands["off"]] == [base + "--features deep,never off"], stands["off"])
    expect("a target's required features are predicates of its tests",
           [t.command for t in stands["whole"]] == [base + "--features asked whole"], stands["whole"])
    expect("a name no file writes stands nowhere", stands["nowhere"] == [], stands["nowhere"])
    expect("the tests of another package are named where the one asked has none", many[1] == 3, many)
    print(f"  test-sets selftest: {ok}/{ok + bad} arm(s) pass")
    return 1 if bad else 0


# ---------------------------------------------------------------------------
# main
# ---------------------------------------------------------------------------


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = p.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--pend", action="store_true")
    mode.add_argument("--pend-kept", metavar="REV",
                      help="pend the tests the logs the receipts of runs at REV keep printed (--pending DIR)")
    mode.add_argument("--file-pending", type=pathlib.Path, metavar="DIR")
    mode.add_argument("--reach", metavar="REV",
                      help="name each ignored test of the workspace at REV no record holds a run of")
    mode.add_argument("--timed", metavar="LAYER",
                      help="print each timed key of LAYER and its seconds on --tier, rounded up")
    mode.add_argument("--harvest", metavar="RUN",
                      help="pend the tests hosted run RUN of main printed, and commit the pending files")
    mode.add_argument("--gather", action="store_true",
                      help="keep what the finished runs of main not read before ran (--repo, --read, --out)")
    mode.add_argument("--carry", action="store_true",
                      help="write the pending files of what main's runs kept and the records of --base lack")
    p.add_argument("--base", default="origin/main",
                   help="with --harvest: the target the run's commit must be an ancestor of; with --carry: "
                        "the commit whose records are read")
    p.add_argument("--ahead", action="append", default=[], metavar="REV",
                   help="with --carry: a commit that lands before this one, whose pending files are not written again")
    p.add_argument("--repo", help="with --gather: OWNER/NAME")
    p.add_argument("--read", type=pathlib.Path, metavar="FILE", help="with --gather: the runs read before")
    p.add_argument("--out", type=pathlib.Path, metavar="DIR", help="with --gather: where the files go")
    p.add_argument("--apply", action="store_true", help="with --gather: set each run's status on its commit")
    mode.add_argument("--bootstrap", metavar="LAYER",
                      help="write a pending record of LAYER from its legs' listings, the layer not run")
    mode.add_argument("--shards", nargs="?", const="", metavar="LANE", choices=["", *(lane.lane for lane in COUNTED)],
                      help="print the count of jobs each sharded lane's record gives, held to the count in force, or LANE's")
    p.add_argument("--write", action="store_true",
                   help="with --shards: write each count to its file")
    p.add_argument("--list", action="store_true",
                   help="with --shards LANE: print the shards of the count in force, a JSON list "
                        "(the matrix of the lane's job, which the plan job writes)")
    p.add_argument("--rev", help="with --shards LANE --list: read the count of this commit")
    p.add_argument("--plan", action="store_true",
                   help="with --bootstrap: print each leg's listing command and list nothing")
    p.add_argument("--tier", help="with --timed: the class of machine the seconds are of")
    p.add_argument("--same-tier", action="store_true",
                   help="with --timed: only the keys read on --tier, none scaled from another")
    p.add_argument("--tree", choices=[":"],
                   help="with --check: read the files the index holds (what a commit carries)")
    p.add_argument("--range", metavar="BASE..HEAD",
                   help="with --check: judge alone whether each recorded test the change takes away has "
                        "its removed row; HEAD of ':' is the index")
    p.add_argument("--log", type=pathlib.Path, action="append", default=[])
    p.add_argument("--pending", type=pathlib.Path)
    mode.add_argument("--run", action="store_true",
                      help="run the `cargo test` after -- as a leg is run, each filter held to select a test")
    end = argv.index("--") if "--" in argv else len(argv)
    args = p.parse_args(argv[:end])
    command = argv[end + 1:]
    if bool(command) != args.run:
        p.error("--run, and no other mode, takes a command after --")
    if args.run:
        return run_by_hand(command, Path.cwd())
    if args.selftest:
        return selftest()
    if args.pend:
        if not args.log or args.pending is None:
            print("test-sets: --pend takes --log FILE (one or more) and --pending DIR", file=sys.stderr)
            return 2
        findings, written = pend_logs([log.read_text(encoding="utf-8", errors="replace")
                                  for log in args.log], RECORD_DIR, args.pending)
        for path in written:
            print(f"test-sets: pending {path}")
        for line in findings:
            print(f"test-sets: FAIL {line}")
        return 1 if findings else 0
    if args.reach:
        reached = reach_at(ROOT, args.reach)
        left = {test: why for test, why in sorted(reached.items()) if why}
        for test, why in left.items():
            print(f"test-sets: UNREACHED {test}: {why}")
        print(f"test-sets: {len(reached) - len(left)} of {len(reached)} ignored test(s) run by a recorded leg")
        return 1 if left else 0
    if args.pend_kept:
        return pend_kept(ROOT, args.pend_kept, RECORD_DIR, args.pending or PENDING_DIR)
    if args.timed:
        if not args.tier or not _TIER.match(args.tier):
            print("test-sets: --timed takes --tier TIER ([a-z0-9][a-z0-9.-]*)", file=sys.stderr)
            return 2
        rows, said = timed_report(RECORD_DIR, args.timed, args.tier, args.same_tier)
        sys.stderr.write(said)
        sys.stdout.write(rows)
        return 0
    if args.gather:
        if not (args.repo and args.read and args.out):
            print("test-sets: --gather takes --repo OWNER/NAME, --read FILE and --out DIR", file=sys.stderr)
            return 2
        return gather(args.repo, args.read, args.out, args.apply)
    if args.carry:
        return carry(args.base, args.ahead)
    if args.harvest:
        return harvest(args.harvest, args.base, args.pending or PENDING_DIR)
    if args.bootstrap:
        return bootstrap(args.bootstrap, plan=args.plan)
    if args.shards and args.list and not args.write:
        rows = shard_rows_at(ROOT, counted_lane(args.shards), args.rev)
        if isinstance(rows, str):
            print(f"test-sets: FAIL {rows}", file=sys.stderr)
            return 1
        print(json.dumps(rows, separators=(",", ":")))
        return 0
    if args.list or args.rev:
        print("test-sets: --list and --rev go with --shards LANE and without --write", file=sys.stderr)
        return 2
    if args.shards is not None and args.write:
        if args.shards:
            print("test-sets: --shards --write writes every lane's count; name none", file=sys.stderr)
            return 2
        for said_of in write_shards(ROOT):
            print(f"test-sets: {said_of}")
        return 0
    if args.shards is not None:
        files, rc = shard_texts(ROOT), 0
        for lane in COUNTED:
            if args.shards in ("", lane.lane):
                derived = lane_count(files, lane)
                print(f"test-sets: {lane.lane}: FAIL {derived}" if isinstance(derived, str)
                      else f"test-sets: {count_said(lane, derived)}")
                rc |= isinstance(derived, str)
        return int(rc)
    if args.file_pending is not None:
        said, findings = file_pending(args.file_pending, RECORD_DIR)
        for line in said:
            print(f"test-sets: {line}")
        for line in findings:
            print(f"test-sets: FAIL {line}")
        return 1 if findings else 0
    if args.range is not None:
        base, dots, head = args.range.partition("..")
        if not args.check or args.tree or not base or not dots or not head or head.startswith("."):
            print("test-sets: --range BASE..HEAD goes with --check, and without --tree", file=sys.stderr)
            return 2
        return check_range(ROOT, base, head)
    if args.check:
        texts = index_texts(ROOT) if args.tree == ":" else None
        findings = check(ROOT, texts, shards_owed(ROOT, texts) if texts is not None else frozenset()) + alike_findings(ROOT, args.tree)
        for line in findings:
            print(f"test-sets: FAIL {line}")
        if findings:
            return 1
        print("test-sets: PASS -- no count guard, a label to each leg, no test run no judge reads, "
              "the records are in their form, the census runs the count its record "
              "derives, and no two packages name a test binary alike")
        return 0
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
