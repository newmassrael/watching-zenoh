#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- every form of main compiles: what bx judges after a landing.

    postsubmit_forms.py --plan-compiles [--unit NAME]... print those a turn of the set of builds judges
    postsubmit_forms.py --plan [--unit NAME]...         print the units a turn of bx's after-landing set of the forms judges
    postsubmit_forms.py --plan-lanes [--unit NAME]...   print those a turn of the set of the lanes judges
    postsubmit_forms.py --plan-legs [--unit NAME]...    print those a turn of the set of the test legs judges
    postsubmit_forms.py --plan-gates [--unit NAME]...   print those a turn of the set of the static gates judges
    postsubmit_forms.py --plan-rest [--unit NAME]...    print those a turn of the set of every other lane judges
    postsubmit_forms.py --plan-long [--unit NAME]...    print those of over an hour a turn of their set judges
    postsubmit_forms.py --show           what is red after a landing, a line a cause, and in the landing queue
    postsubmit_forms.py --selftest

## Why

No form is compiled on a landing's way but the plain builds of what it changed (`land_compiles.py`). The forms a landing
reaches, and those no rule knows to ask for, are compiled here, after the landing and in front of nothing. This is the one place that does it.

Until 2026-12-25 pre-push gate 1l compiled the first 30 before the landing, and every item behind waited for it, as
the queue judges one candidate at a time: of 42 candidates on 2026-12-24 the median took 841 s to derive and judge. The
owner moved it here once each of ten landings had its turn started, and it goes back (the commit that took the gate out
is one revert) if half a day shows landings no faster.

## The plan of a turn bx takes

bx starts a turn of each set of `[land] after` of bx.toml after each landing by itself and keeps its answers (bx RFC 0024,
4.6h). A turn holds no landing back: its units ask for the fleet's lowest band. A plan says which units one judges, at the
commit `BX_LAND_TIP`, over what bx knows of each unit of its set (the file `BX_LAND_KNOWN`).

One turn of a set runs at a time, and the next starts at the newest landing: those between are read with it. The sets
do not wait for each other: these seven (`--plan-compiles`, `--plan-gates`, `--plan-lanes`, `--plan`, `--plan-legs`, `--plan-rest`, `--plan-long`), and that of the counts (`perf_landings.py --count-plan`).

Of what a landing changed, the library that ships and the packages that changed are compiled before it (pre-push gate 1p;
`land_compiles.py` says which). What that asks for only after the landing has a set of its own (`--plan-compiles`), so that it
waits for no hours of forms: the engine under the C interface with its own default features and with few, the interface with every feature a host holds at once and the engine with its tests and
as one thread steps it, each of these three no more often than `WIDE_SECS`, the session core with none, and a build that stands red or got no answer. Its reds head what `--show` says, each with the item it came in with and the items that
one met on main.

The static gates (Layer C0) are judged at every turn of a set of their own (`--plan-gates`), in the few units of
`gate_turn.py`, so that a gate a landing broke is named within minutes of it. The units of its dearest legs say by a
stamp what those read, and are left out while that stands as it was answered.

## What two units share

The units of a turn that one machine takes run in one copy of the tree, beside each
other wherever nothing says they may not. bx gives a turn a loopback, a `/tmp` and process ids of its own on a machine, so one turn
does not meet another there; the units of one turn meet in the copy's build directories, on that loopback and in the scouting
group. `SHARES` names what a unit takes of these, bx runs no two units of a name at once, and each name is its own reason:

* a workspace's target directory: cargo holds it while it builds, so the second build of two waits with its cores taken, and the
  second leaves the programs of its own features where the first one's tests look for theirs;
* the scouting group: a program that says nothing of scouting connects to each such peer it hears;
* a directory one lane's parts all write.

A lane with no row takes the target directory of the repository's workspace. One that builds nothing has to have a row, so
no lane waits for a directory it does not use (`shares_findings`).

## The sets

The lanes of `LANES` have a set of their own (`--plan-lanes`): every part of them that moved. A lane is one of them when a landing can break it and nothing else on the way of that
landing runs it: zenoh on the cooperative engine (E19), C0s, the tests of the static gates with what each reads (C0wv), the
programs of zenoh-pico and of the conformance suite's upper tester against wz's pico library (E), the suite's upper
testers above every library, zenoh-c among them (C1ut), upstream's own tests and examples over that engine (Z8), the shard of Layer C1 that its run leaves out: the tests of
`wz-capture` (C1cap), which no push run judges, and the pico library's tests over memory that faults until it is committed (C1cm),
which read on this host what else is read on Windows alone.
Every other lane that `nightly.yml` does not run goes round in a set of its own (`--plan-rest`, `rest_of`): `ci.yml` alone judged
them, whose last 60 push runs ended without an answer on 2026-12-26 and whose night ended three times in the two weeks before. A turn takes the lanes that have
waited longest, one never judged first, each whole, until `REST` of their units moved since their last answer, and by night as
many for each hour left of it. Half of those places are the answered lanes' that moved since, the ones that gate a landing by
their declaration (`tier`) first and of these the one answered longest ago: nothing asks for them before a landing, so what one broke
is found here, and one never judged is to be waited for behind no more than the other half. Most
landings move most lanes, so an order by how short a lane is would ask the same short ones again: with one day's landings
(2026-12-26) replayed, it answered the median lane 26 hours after it moved, and this one 18. A red of one waits its turn as a pass does.

A turn ends with its last unit and the next waits for it, so the units of over an hour, and the parts of a lane that takes hours (`LONG`), have a set of their own
(`--plan-long`): on 2026-12-26 parts of one lane held a turn of the other lanes, and every landing behind it, for over five hours.
Each is asked once it moved, no sooner than a day after its last answer, red or not.

The forms' set (`--plan`) compiles and runs no test, so whether main compiles waits for no leg; the legs' (`--plan-legs`) are
those of the lanes of `LEG_LANES` and the parts of those of `WAITING_LANES`. Each of the two judges:

1. What `BX_LAND_BASE..BX_LAND_TIP` asks for, the base being the commit the turn before asked at: the first `FRONT` forms
   the rules of `leg_forms` name, the others waiting with those of 3.
2. Every unit that is red, and every form asked for before that got no answer, of those the tree still has.
3. Units that wait: `FILL` of the forms a turn, the one whose last answer is oldest first, so that none waits for ever
   whatever the landings ask for, and `AHEAD` of the legs' builds, a unit each. Of these, first those a turn asked for that were never answered; then,
   one of each at a time, those the landings reach and those that owe an answer all the same, their package
   having changed since the last one or none having been given (`Crates.owed`). The landings reach the legs built in a form of
   1, those of a changed package that owe an answer, and those of a package that uses a changed one and turn a feature around a
   changed line on, by its name or another (`leg_forms.users`), for what the last `LOOK_BACK` turns and this one read as
   changed. Either goes by how long it has waited. What is left goes to the packages that have gone longest without an answer: the
   parts of the lanes of `WAITING_LANES` are judged by this alone.

By night (`NIGHT`) a turn of the legs takes as many as a turn is measured to answer before the night ends: on 2026-12-25
1,019 of the 1,201 legs had never been answered, and the places of the day are `AHEAD` a turn.

Beside its units a plan says, on standard error, whether the turn before ended, with how long after its commit its last answer
came, and that of the legs how many go first, how many the landings reach, how many owe an answer, and the legs of the changed
packages that are asked for neither by it nor by one since the package changed.

The units red for one cause, the same first error at the same place, are asked for by one of them: the others would say the
same again, and on 2026-12-27 one import held 69 of a turn's 232 forms. The stamp of a red asked for again says the cause it was
red for (`RED_MARK`), and bx hands it back with the answer. Once a unit asked so passed, the others red for that cause since before
are all asked for by the next turn, and `--show` counts them as no red of main meanwhile. One that is red for it again after
that stands. A red that names no place in a file is a cause of its own.

A unit whose last answer, a pass or a red, was of the same stamp is left out: the stamp is the digest of its command and
of every file it reads (`leg_forms.read_key`, a lane's own digest), which its line carries and bx hands back. An answer
of the whole tree (its run read past its inputs) is of no stamp. No red is cut for room. What
a landing asks for is, since a turn answers its landings together and the next one waits for its last unit: a turn that asks for
more than it has time for does not say which of them it answers.

A plan nobody gives a turn's words (`bx --checks <set> --at <commit> --unit <name>`, a question asked by hand) is every unit of
the set at the commit it runs in, since bx runs of a plan the units it is asked for by name and no other. `--unit` is that name
said to the plan too, after bx's `--`: those units are all it derives, and one the tree has none of ends it.

An author derives the same change's forms within a budget of memory (`nondefault_legs.py forms`), past which none are
listed. So a turn whose derivation held `tool_memory.NEAR_SHARE` of that budget or more has a unit `MEMORY_UNIT` that
fails and says both numbers, and the next derivation under it has one that passes.

## A red after a landing

bx's record on the remote is the one place it is kept, of these sets and of any other `[land] after` names, so every clone
reads the same. `--show`, which land.sh prints at the end of a submission and in `--status`, is one table of them, a line
for each cause: the first error's place, or the words of a red that names none. It says how many units are red for it, the
commit last answered and how long ago that landed, what they came in with (an item of the queue and its branch, where bx
narrowed the red to a landing), and the command that asks one of them again. Those whose cause is mended, a unit red for it having
passed at a later landing, stand apart below. A unit of the static gates is a line for each gate
its last line names, with the landings since that gate alone came to be named (`gates_of`). An answer whose file a landing has changed
since says nothing of main as it is, so those stand apart below. The forms main does not compile in by the judge of the
queue's tip (queue_forms.py) are in the same table, and its open items that are red or were not judged above it. The last
line says how many legs owe an answer and which has waited longest.

Which landings may have made a unit red is bx's to say: those after the last pass up to the first failure, which it narrows
by asking for the unit alone at the middle one. The plan of such a question is told of that one unit, asked for and not
answered, and names it as it names any other. Where bx gives its name too (`BX_LAND_UNIT`) that unit is the whole plan, and
what the landing changed is not read; a name the tree has no unit of is passed over.

Where bx says it reads the field (`BX_PLAN_FIELDS` holds `gone`), a turn's plan has one line more, `{"gone": [...]}`: the
units bx knows of the set that the tree has no more, as those of a lane another set took. One that is merely not asked for
is none of them, and a plan that could not read the whole of its set fails. A question of one unit says none: at an older
landing a unit is not there yet.

A turn that asks for something has one unit more, `<set>:plan`, which passes: its stamp says what the plan took. bx keeps the
stamp of an answer that passed and no word of its output, and a plan's standard error stays on the machine that planned, so
the stamp is where every clone reads it (`--show`, a line a set). It says the seconds of the whole and of its steps:

- `lanes`: the lanes' reader (`lane_digest.py`), and of it `listing` parts, `scanning` sources, `analysing`, `narrowing` and
  `recording`, as it says them itself
- `tree`: the forms the tree has; `forms`: those the change asks for; `users`: the legs of the users of what changed;
  `owed`: since when each build owes an answer
- `builds` and `gates`: the units of those two sets

and in `MB` what the plan's records take of the disk (`plan_store.py`).

bx keeps a red until the unit is asked again and passes, and one main has no more is never asked: such a red is counted and
not said to be one (`dropped`).

## A hole is red

A layer that ends without an answer and says nothing is what this one replaces. So `--show` says RED too where the record
could not be read, where the last turn of a set that asked for something left a unit without a verdict, and where a landing
of main has gone `GRACE_SECS` with no turn planned at it or after it while none of the set ran.

Exit codes: 0 printed, whatever is red; 2 usage, or a plan that could not be made.
"""

from __future__ import annotations

import argparse
import contextlib
import datetime as dt
import functools
import hashlib
import io
import itertools
import json
import math
import os
import posixpath
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Callable, Collection, Iterable, Iterator, Mapping, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import gate_ledger as ledger  # noqa: E402
import gate_turn  # noqa: E402
import land_compiles  # noqa: E402
import land_preflight as preflight  # noqa: E402
import lane_decl  # noqa: E402
import lane_graph  # noqa: E402
import leg_forms  # noqa: E402
import plan_store  # noqa: E402
import postsubmit  # noqa: E402
import preflight_shapes  # noqa: E402
import queue_forms  # noqa: E402
import row_table  # noqa: E402
import runci_plan  # noqa: E402
import tool_memory  # noqa: E402
from git_tree import FIXTURE_COMMIT_ENV, Fixture, GitError, GitTree, git  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
EXIT_OK, EXIT_USAGE = 0, 2
#: The sets, as bx.toml names them: the two planned here, and the one perf_landings.py plans.
LANES_SET, SET, LEGS_SET = "postsubmit-lanes", "postsubmit-forms", "postsubmit-legs"
COUNTS_SET, GATES_SET, REST_SET, LONG_SET = "postsubmit-counts", "postsubmit-gates", "postsubmit-rest", "postsubmit-long"
COMPILES_SET = land_compiles.SET
SETS = (COMPILES_SET, GATES_SET, LANES_SET, COUNTS_SET, SET, LEGS_SET, REST_SET, LONG_SET)
#: The option that prints the plan of each set planned here.
PLANS = {SET: "--plan", LANES_SET: "--plan-lanes", LEGS_SET: "--plan-legs", GATES_SET: "--plan-gates", REST_SET: "--plan-rest",
         LONG_SET: "--plan-long", COMPILES_SET: "--plan-compiles"}
DAY_SECS = 86400.0
#: How long after an answer of its widest build, or of one of the engine's, `COMPILES_SET` asks for the next.
WIDE_SECS = 96 * 60.0
#: The lanes a set of their own judges.
LANES = ("E19", "C0s", "C0wv", "E", "C1ut", "Z8", "C1cap", "C1cm")
#: What a unit of such a lane leaves beside its answer, by the unit or its lane: a pass of Z8 says that no file of the suite did less than
#: its row, and how many tests of each passed stands in the report alone; a red of it names the tests that failed, and what each wrote
#: is whole in the second file alone (`z8_upstream_suite.FAILED_RUNS`).
LEFT = {"Z8": ["target/z8-suite/report.tsv", "target/z8-suite/report/failed.log.gz"], "Z8:examples": ["target/z8-examples/report.tsv"]}
#: The lanes a unit of which is a leg of a table, by the table: a landing asks for the legs of the forms it asks for.
LEG_LANES = {"C1bnl": row_table.LEGS_TABLE}
#: The lanes whose parts, `<package>.<feature>`, no landing asks for: each is judged when it has waited longest.
WAITING_LANES = ("C1bzr",)
#: The lanes of the hosted night that it gives no answer of, each with why.
NIGHT_LEAVES = {
    "C1st": "its job, which holds the C ABI's lanes, reached GitHub's limit of 360 minutes before the lane's step",
    "C1cc": "the night of 2026-12-24 skipped its step, one before it having failed, and it failed in the four before that ran it",
}
#: The target directory of the repository's own workspace, by the name that keeps two units of a turn from running at once on
#: a machine.
ROOT_TARGET = preflight_shapes.target_key(".")
#: The group and port zenoh finds its peers by when a program says nothing of it.
SCOUTING = "scouting-group"
#: What a unit of a lane shares with the others of its turn on one machine ("What two units share" above), by the unit or its
#: lane. A lane with no row here shares `ROOT_TARGET` alone.
SHARES: dict[str, tuple[str, ...]] = {
    # They read the tree, the gates of tools/wz-verify are built in a store of their own, and C1uw compiles in a temporary
    # directory.
    **dict.fromkeys(("A", "A2", "A3", "A4", "A5", "C0b", "C0d", "C0e", "C0f", "C0g", "C0i", "C0s", "C1uw", "D", "U"), ()),
    # A leg takes a target directory no other process holds (`nondefault_legs.take_slot`).
    "C1bnl": (),
    # Their builds are of programs this file does not read: the recipe of a size image, and Zephyr's CMake.
    **dict.fromkeys(("C1ls", "Qzb"), (ROOT_TARGET,)),
    "C0wv": (preflight_shapes.target_key("tools/wz-verify"),),
    # It builds in a target directory of its own.
    "C1cm": (),
    "E19": (preflight_shapes.target_key("conformance/differential-coop"),),
    "E19:upper-tester-upstream": (preflight_shapes.target_key("conformance/ut-zenoh"),),
    "E19:upper-tester-wz": (preflight_shapes.target_key("conformance/ut-zenoh"),),
    # The upper testers of zenoh's Rust API are built where their own tests build them (scripts/lib/wz-builds.sh).
    "C1ut": (ROOT_TARGET, preflight_shapes.target_key("conformance/ut-zenoh")),
    # The tests of `zenoh`, upstream's among them, the examples of its documentation and some of zenoh-pico's programs open a
    # session of the default configuration, which scouts: one such peer connects to every other it hears.
    "C1": (ROOT_TARGET, SCOUTING),
    "E": (ROOT_TARGET, SCOUTING),
    "Z": (ROOT_TARGET, SCOUTING),
    # Its parts write one report and build one package.
    "Z8": ("z8-suite", SCOUTING),
}
_NO_RECORD = "completeness_gate.py reads the tests it ran, and deploy/test-sets holds no record of it"
_NO_ANSWER = "the newest night of ci.yml that had ended on 2026-12-26 gave no answer of it"
#: Of the other lanes never judged here, the ones to begin with, each with why. It says nothing of a lane once it has an answer
#: here.
REST_FIRST = {
    "C1cc": _NO_RECORD,
    **dict.fromkeys(("C1nh", "C1ns"), "none of the five newest nights of ci.yml that had ended on 2026-12-26 gave an answer of it"),
    **dict.fromkeys(("B2", "Bc", "C1ay", "C1ba", "C1bb", "C1bc", "C1m", "C1n", "E6c"), _NO_ANSWER),
}
#: How many units a turn of every other lane takes by day, and for each hour left of the night. A first value, to be moved by
#: what its first turns take: the jobs of those lanes took some 17 hours of hosted machines together (2026-12-24), five
#: minutes a unit, so eight are a turn of some twenty minutes on two machines.
REST = 8
#: What holds a turn of those lanes for over an hour, which `LONG_SET` judges: a unit, or a lane for each of its units, with the seconds
#: its hosted jobs took, the median of the runs from 2026-12-12 to 2026-12-26: a machine of the fleet took 2.3 times that of the one it was
#: read beside. The parts of Cmut are each made to end within the hour and a half, and one turn asks for all of them.
LONG = {"Z": 3813, "Cmut": 17295}
#: How many units of the packages that waited longest a landing's turns take, so that what no landing asks for is judged too. A first
#: value, to be moved by the age of the oldest answer after ten landings. What it was set by, on 2026-12-25: 1,073 forms,
#: 1,150 legs of C1bnl and about 1,190 parts of C1bzr, so 86 turns answer each once where every one of them moved; main
#: took 27 to 59 landings in three hours of the day before, so that is four to ten hours; a form took 68 s of a machine
#: in the one turn measured, so 40 are 45 minutes of one place in the band everything else goes before.
FILL = 40
#: How many of the forms the landings ask for a turn takes, the first in the order `leg_forms` ranks them in; the rest wait among the
#: others. The lines of a turn say no rank of theirs, so bx gives them out by the age of their answers, and a turn of 600 forms took 143
#: minutes on 2026-12-26: the forms eight breaks of main stood in were its 24th to its 574th answer, and the 3rd to the 12th by
#: rank of five of them.
FRONT = 40
#: How many units a turn of the legs' set takes by day beside those that are red, and how many turns before this one are looked
#: back at for what their changes reach. On 2026-12-26 two turns asked for 401 and 394 and ended, a newer landing waiting, with 111
#: and 95 answers; some 30 units are red. By then 63 legs had been asked for and never answered. The legs of one build being one unit
#: (`row_table.legs_by_part`: 990 of 1,225 legs on 2026-12-27), the day's count is the largest whose units, with the night's, take no more
#: than the 3,520 minutes of one core a day that a unit a leg took. A unit takes 99 s of a core (98 a leg, of six measured, by the 0.81 that
#: the recorded times of the builds and legs give the builds not made again), so 2,137 a day are 840 of the night
#: (`NIGHT_AN_HOUR`) and 72 an hour of the 18 of the day; 60 a turn were 73. The oldest answer is then 14 hours old, where it was 17.
AHEAD, LOOK_BACK = 59, 2
#: When a leg nothing ever answered for began to wait: before any that was answered once.
NEVER = -1.0
#: The hours of the night, from and to, on a clock this many seconds ahead of UTC (Korea's, where the machines stand), and how
#: many units a turn answers in an hour: turns 28 to 31 answered 907, 954, 906 and 982 each in 6.6 to 6.8 hours of the day of
#: 2026-12-25, side by side, so a turn of its own adds that many.
NIGHT, NIGHT_ZONE_SECS, NIGHT_AN_HOUR = (1, 7), 9 * 3600, 140
#: Where the queue's remote holds bx's account of the sets, and the format of it this reads.
ACCOUNT_REF, ACCOUNT_FORMAT = f"refs/bx-land/{preflight.TARGET}/after", 2
#: How many units one call of the lanes' reader names: they are one argument of its command line, which Linux holds to
#: 128 KB, and an id is some 40 bytes.
NAMED_AT_ONCE = 1000
#: What bx hands the plan of its after-landing set: the commit the turn before asked at, main's new tip, what is known.
BASE_ENV, TIP_ENV, KNOWN_ENV = "BX_LAND_BASE", "BX_LAND_TIP", "BX_LAND_KNOWN"
#: The one unit bx asks for where it looks for the landing that made it red.
UNIT_ENV = "BX_LAND_UNIT"
#: The lines of a plan beside its units' that this bx reads, a space between two; one that does not name a line refuses it.
FIELDS_ENV, GONE = "BX_PLAN_FIELDS", "gone"
#: The unit that says a change's derivation came near the budget of the tool that derives it for its author.
MEMORY_UNIT, MEMORY_TOOL = "postsubmit-forms:memory", "nondefault_legs.py"
#: What bx takes as a unit's stamp, in bytes (its `STAMP_MOST`).
STAMP_MOST = 128
#: The line the lanes' reader says its own seconds in.
_READER_SPENT = re.compile(r"^lane_digest: spent (\S+)$")
#: How long a landing of main may be without a turn planned at it or after it, and how far back one is looked for.
GRACE_SECS = 3600
CHAIN = 200
#: The columns of a red's table, how much of its cause it says, and how many of the landings its units came in with.
COLUMNS = "cause | units | last answered at | came in with | landing that changed the file since | ask one again"
CAUSE_MOST, CAME_NAMED = 200, 3
#: What stands before a unit's cause in its last line; a last line that is none; and the place a cause names.
_BEFORE_CAUSE = re.compile(r"^(preflight: first error: |runci_plan: \S+ is red(, rows \S+ of \S+)?: )")
_NO_CAUSE = re.compile(r"run-ci: full log|^nondefault-tests: (build|run|planned)\b")
_PLACE = re.compile(r"((?:[\w.+-]+/)+[\w.+-]+\.\w+):\d+")
_COLUMN = re.compile(r"(\.\w+:\d+):\d+\b")
#: What the same error has beside it in another run: the leg that met it, and the number of the thread it ended.
_ITS_RUN = re.compile(r"^leg \S+: (?=error(?:\[\w+\])?: )|(?<=') \(\d+\)(?= panicked)")
#: What stands between a unit's stamp and the cause it was red for when it was asked for.
RED_MARK = ",red="


class Last(NamedTuple):
    """What bx knows of a unit: the stamp its last answer holds for ("" for none, or one of the whole tree) and when
    that was; whether it is red; whether it was asked for and is `running` or `unanswered`, and at which stamp; the
    commits it answered and was asked for at; the last it passed at; and the cause it is red for, or was when it was asked for
    and passed (`cause_key`)."""
    stamp: str = ""
    at: float = 0.0
    red: bool = False
    asked: str = ""
    asked_stamp: str = ""
    commit: str = ""
    asked_commit: str = ""
    green: str = ""
    cause: str = ""


def _moment(at: object) -> float:
    if isinstance(at, (int, float)) and not isinstance(at, bool):
        return float(at)
    return dt.datetime.fromisoformat(str(at).replace("Z", "+00:00")).timestamp()


def known_units(text: str) -> dict[str, Last]:
    """The lines of `BX_LAND_KNOWN` by unit. ValueError for one that is no such line: a plan over half of what is known
    would leave a red out and say nothing."""
    out: dict[str, Last] = {}
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        try:
            row = json.loads(line)
            last, asked = row.get("last") or {}, row.get("asked") or {}
            state = asked.get("state", "")
            if state not in ("", "running", "unanswered"):
                raise ValueError(f"the state {state!r}")
            stamp, _, was = str(last.get("stamp") or "").partition(RED_MARK)
            red = bool(row.get("red_since"))
            out[str(row["unit"])] = Last("" if last.get("whole_tree") else stamp, _moment(last["at"]) if last else 0.0, red,
                                         state, str(asked.get("stamp") or "").partition(RED_MARK)[0], str(last.get("commit") or ""),
                                         str(asked.get("commit") or ""), str(row.get("green") or ""),
                                         cause_key((last.get("lines") or [""])[-1]) if red else was)
        except (AttributeError, KeyError, TypeError, ValueError) as err:
            raise ValueError(f"line {number} of what is known is not a unit's: {err!r}") from err
    return out


def said_with(stamp: str, last: Last) -> str:
    """The stamp a unit is asked for again with: its own, and what its last answer was red for, which bx hands back with the next one:
    once it passed, that is all that says what the unit was red for."""
    return f"{stamp}{RED_MARK}{last.cause}" if last.red and last.cause else stamp


def one_a_cause(units: Iterable[str], known: dict[str, Last]) -> list[str]:
    """`units` without those red for the cause of one before them, where nothing red for it passed at another landing since they
    were answered."""
    passed: dict[str, Last] = {}
    for last in known.values():
        if last.cause and not last.red and last.at > passed.get(last.cause, Last()).at:
            passed[last.cause] = last
    out, asked = [], set()
    for unit in units:
        last = known.get(unit, Last())
        if last.red and last.cause:
            since = passed.get(last.cause)
            if since is None or since.at <= last.at or since.commit == last.commit:
                if last.cause in asked:
                    continue
                asked.add(last.cause)
        out.append(unit)
    return out


def to_judge(known: dict[str, Last], packages: dict[str, str], called: list[str],
             stamps: Callable[[list[str]], dict[str, str]], most: int = FILL, ahead: Iterable[str] = (),
             places: int = AHEAD, front: int = sys.maxsize, by_cause: bool = False) -> list[tuple[str, str]]:
    """The units a turn judges, each with its stamp, in the order asked for ("The plan of a turn bx takes"):
    `packages` is every unit of the tree with its package, `called` those the landing asks for, `ahead` those that wait in
    front of the others, in their order, up to `places`, a unit named twice there once. Of the called whose answer is due the first `front` are judged, and one past
    them waits as any other unit does, by its own last answer. `by_cause` asks for one of the units red for one cause (`one_a_cause`). `stamps` is asked for the units looked at alone, and for those that only wait a few packages at a
    time."""
    made: dict[str, str] = {}

    def moved(units: list[str]) -> list[tuple[str, str]]:
        unread = [u for u in units if u not in made]
        made.update(stamps(unread) if unread else {})
        return [(u, made[u]) for u in units if made[u] != known.get(u, Last()).stamp]

    def oldest(units: Iterable[str]) -> list[str]:
        return sorted(units, key=lambda u: (known.get(u, Last()).at, u))

    asked = [u for u in dict.fromkeys(called) if u in packages]
    late = {u for u, _ in moved(asked)[front:]} if len(asked) > front else set()
    first = [*(u for u in asked if u not in late), *oldest(u for u, last in known.items() if last.red or last.asked)]
    first = [u for u in dict.fromkeys(first) if u in packages]
    out = moved(first)
    if by_cause:
        due = dict(out)
        out = [(u, due[u]) for u in one_a_cause(due, known)]
    held = set(first)
    sooner, places, placed = [u for u in dict.fromkeys(ahead) if u in packages and u not in held], min(places, most), []
    batch_of = max(2 * AHEAD, places)
    while sooner and len(placed) < places:
        placed += moved(sooner[:batch_of])[:places - len(placed)]
        sooner = sooner[batch_of:]
    out += placed
    grouped: dict[str, list[str]] = {}
    for unit in oldest(set(packages) - set(first) - {u for u, _ in placed}):
        grouped.setdefault(packages[unit], []).append(unit)
    # A dict keeps the order its keys came in: the package of the longest unanswered unit first.
    waiting = list(grouped.values())
    room = look = most - len(placed)
    while waiting and room > 0:
        # Twice as many are looked at each time none of them moved: a landing after which little did would ask the
        # lanes' reader, a process a call, once for each package of the tree.
        batch: list[str] = []
        while waiting and len(batch) < look:
            batch += waiting.pop(0)
        look *= 2
        took = moved(batch)[:room]
        room -= len(took)
        out += took
    return out


class Crates:
    """Which packages of `tree`, the commit `tip` of `root`, changed since a commit, and what a leg waits for."""

    def __init__(self, root: Path, tip: str, tree: GitTree) -> None:
        self.root, self.tip = root, tip
        self.spaces = lane_graph.workspaces(tree)
        self._owners = lane_graph.owners_in(self.spaces)
        self._since: dict[str, frozenset[tuple[str, str]] | None] = {}
        self._first: dict[tuple[str, frozenset[tuple[str, str]]], float] = {}

    def of(self, package: str) -> frozenset[tuple[str, str]]:
        return frozenset(lane_graph.resolve(self.spaces, package))

    def since(self, commit: str) -> frozenset[tuple[str, str]] | None:
        """Those a file of which changed after `commit`, a page of words aside; None where the clone does not hold it."""
        if commit not in self._since:
            try:
                paths = _changed(self.root, commit, self.tip)
                self._since[commit] = frozenset(o for p in paths if not p.endswith(".md") for o in self._owners(p))
            except GitError:
                self._since[commit] = None
        return self._since[commit]

    def owed(self, legs: dict[str, list[row_table.Leg]], last: dict[str, str]) -> dict[str, float]:
        """The units of `legs` (`legs_of`) that owe an answer, each with when that began: when the first landing after the commit it
        answered last (`last`) changed its package, and `NEVER` for one never answered."""
        out: dict[str, float] = {}
        for unit, (leg, *_) in legs.items():
            commit, homes = last.get(unit, ""), self.of(leg.package)
            changed = self.since(commit) if commit else None
            if changed is None:
                out[unit] = NEVER
            elif homes & changed:
                key = commit, homes & changed
                if key not in self._first:
                    dirs = [d or "." for r, k in sorted(key[1]) for d in self.spaces[r].packages[k].dirs]
                    said = git(self.root, "log", "--first-parent", "--reverse", "--format=%ct", f"{commit}..{self.tip}", "--", *dirs)
                    self._first[key] = min(map(float, said.decode().split()), default=0.0)
                out[unit] = self._first[key]
        return out


def legs_of(tree: GitTree) -> dict[str, list[row_table.Leg]]:
    """The legs of `LEG_LANES` in `tree`, by unit: those of one build are one (`row_table.legs_by_part`)."""
    return {f"{lane}:{part}": legs for lane, table_ in LEG_LANES.items()
            for part, legs in row_table.legs_by_part(row_table.legs(row_table.parse(tree.text(table_) or ""))).items()}


def lanes_at(root: Path, tip: str, reader_of: Callable | None = None) -> Callable[[list[str]], list[dict]]:
    """The units of the lanes or parts named, at `tip`, each with its digest, as `lane_digest` prints them."""
    def rows(ids: list[str]) -> list[dict]:
        out = []
        for n in range(0, len(ids), NAMED_AT_ONCE):
            with step("lanes"):
                reader = (reader_of or lane_reader)(root, ids[n:n + NAMED_AT_ONCE])
                out += [{**lane, "digest": reader.digest(tip, lane["id"])} for lane in reader.lanes(tip)]
        return out
    return rows


def parts_here(lane: str) -> list[str]:
    """The parts of `lane` as the planner lists them, of the tree this runs in: a turn's plan runs in the tip's."""
    return runci_plan.read_parts(lane, runci_plan.PARTED_LANES[lane][1])


def looked_back(root: Path, base: str, known: dict[str, Last]) -> str:
    """The commit of the turn `LOOK_BACK` turns before the one at `base`, or of the first that is known; `base` where none
    before it is."""
    commits = {c for last in known.values() for c in (last.commit, last.asked_commit)} - {base}
    turns = [c for c in git(root, "rev-list", "--first-parent", f"-n{CHAIN}", base).decode().split() if c in commits]
    return (turns[:LOOK_BACK] or [base])[-1]


def turn_before(root: Path, base: str, known: dict[str, Last]) -> str:
    """Whether the turn at `base` ended, and how long after that commit its last answer came."""
    answered = [last.at for last in known.values() if last.commit == base]
    left = sum(bool(last.asked) and last.asked_commit == base for last in known.values())
    said = f"the turn before, at {base[:12]}"
    if not answered and not left:
        return f"{said}: nothing is known of it"
    ended = f"ended with {left} unit(s) unanswered" if left else "ended"
    took = ""
    if answered:
        began = float(git(root, "log", "-1", "--format=%ct", base).decode())
        took = f"; its last answer came {_span(max(answered) - began)} after that commit"
    return f"{said}, {ended}: {len(answered)} unit(s) answered{took}"


def no_users(_span_read: str) -> leg_forms.Users:
    return leg_forms.Users({}, {})


def rows_of(lanes: Callable[[list[str]], list[dict]], ids: list[str], tip: str) -> list[dict]:
    """The rows `lanes` gives of the lanes or parts `ids`. ValueError for one it gives none of: nothing would judge it, and
    nothing say so."""
    rows = lanes(ids)
    held = {r["id"] for r in rows} | {ledger.split_id(r["id"])[0] for r in rows}
    lost = [i for i in ids if i not in held]
    if lost:
        raise ValueError(f"the lanes' reader gave no unit for {', '.join(lost[:5])} ({len(lost)} in all) at {tip[:12]}")
    return rows


def plan_lanes(tip: str, known: dict[str, Last], lanes: Callable[[list[str]], list[dict]],
               tell: Callable[[str], None] = lambda _: None, whole: set[str] | None = None) -> list[dict]:
    """The units of a turn of the lanes' set at `tip`, as the lines of a bx plan: the parts of `LANES` whose last answer is
    of another stamp. `whole` is given every part of them. They say no `cache`: a lane hangs on tools of its machine too,
    so bx keeps none of its passes for another set, as `[checks.ci]` does not. A line's rank is its lane's place by the
    oldest answer among the parts asked for: bx gives the smallest rank out first and, of one rank, the unit whose answer is
    the oldest, so a turn begins the parts of one lane before those of the next."""
    rows = {row["id"]: row for row in rows_of(lanes, list(LANES), tip)}
    if whole is not None:
        whole.update(rows)
    judged = to_judge(known, {i: ledger.split_id(i)[0] for i in rows}, list(rows),
                      lambda units: {u: str(rows[u]["digest"]) for u in units}, 0)
    tell(f"{len(judged)} of {len(rows)} unit(s) of {', '.join(LANES)} moved since their last answer")
    lane = {u: ledger.split_id(u)[0] for u, _ in judged}
    oldest = {name: min(known.get(u, Last()).at for u in lane if lane[u] == name) for name in lane.values()}
    order = sorted(oldest, key=lambda name: (oldest[name], LANES.index(name)))
    return [{**lane_line(rows[u], stamp), "rank": order.index(lane[u])} for u, stamp in judged]


def lane_line(row: dict, stamp: str) -> dict:
    """The line of a bx plan that asks a unit of a lane."""
    left = LEFT.get(row["id"], LEFT.get(ledger.split_id(row["id"])[0]))
    line = {**row["unit"], "stamp": stamp, **({"artifacts": left} if left else {})}
    line.pop("exclusive", None)
    shared = shares_of(row["id"])
    return {**line, "exclusive": list(shared)} if shared else line


def shares_of(unit: str) -> tuple[str, ...]:
    """What `unit` shares with the others of its turn on one machine (`SHARES`)."""
    return SHARES.get(unit, SHARES.get(ledger.split_id(unit)[0], (ROOT_TARGET,)))


#: A script a text of the shell names, and the scripts that say nothing of what a lane builds: the wrapper of the gates, which
#: builds in a store of its own, and what every lane runs its legs by.
SCRIPT = re.compile(r"\bscripts/[\w./-]+\.(?:sh|py)\b")
NO_BUILD = frozenset({"scripts/wz-verify.sh", "scripts/run-ci.sh", "scripts/lib/leg_output.py"})


def builds_nothing(runci: str, lane: str, read: Callable[[str], str | None]) -> bool:
    """Whether no text the function of `lane` reaches names cargo: the functions of the dispatch script `runci`, and the scripts
    they name (`read`), a script of the shell with those it names. A Python program names it as a word of an argv."""
    functions = runci_plan._function_bodies(runci)
    todo = [next(m.group(2) for m in runci_plan.DISPATCH.finditer(runci) if m.group(1) == lane)]
    seen: set[str] = set()
    while todo:
        name = todo.pop()
        if name in seen:
            continue
        seen.add(name)
        text = functions.get(name) if name in functions else read(name)
        if text is None:
            continue
        if name.endswith(".py"):
            if re.search(r"""["']cargo["']""", text):
                return False
            continue
        said = "\n".join(part for part in text.splitlines() if not part.lstrip().startswith("#"))
        if re.search(r"\bcargo\b", said):
            return False
        todo += [word for word in set(re.findall(r"\w+", said)) if word in functions]
        todo += set(SCRIPT.findall(said)) - NO_BUILD
    return True


def shares_findings(runci: str, lanes: Iterable[str], read: Callable[[str], str | None],
                    held: dict[str, tuple[str, ...]] | None = None) -> list[str]:
    """What is wrong with `SHARES` for the lanes `lanes` of the dispatch script `runci`: a lane with no row that builds nothing,
    which would wait for a target directory it does not use, and a row of no lane."""
    rows = SHARES if held is None else held
    here = list(lanes)
    known = set(runci_plan.lanes(runci))
    named = {ledger.split_id(unit)[0] for unit in rows}
    return ([f"{lane} builds nothing and has no row, so its unit waits for {ROOT_TARGET}" for lane in here
             if lane not in named and builds_nothing(runci, lane, read)]
            + [f"{lane} is no lane" for lane in sorted(named - known)])


def rest_of(declared: Iterable[lane_decl.LaneDecl], night: Iterable[str]) -> dict[str, str]:
    """The lanes that no other set here judges and the hosted night does not (`night`, those it runs), in their order, each with its
    tier. One of class S is none of them: its answer is a sample of runs, and no one run gives it."""
    elsewhere = {*LANES, *LEG_LANES, *WAITING_LANES, gate_turn.LANE, *LONG, *(set(night) - set(NIGHT_LEAVES))}
    return {lane.id: lane.tier for lane in declared if lane.id not in elsewhere and lane.cls != "S"}


def rest_here() -> dict[str, str]:
    """`rest_of` the tree this runs in: a turn's plan runs in the tip's."""
    import yaml  # as runci_plan reads the workflows

    declared, bad = lane_decl.parse((ROOT / lane_decl.DECL_PATH).read_text(encoding="utf-8"))
    if bad:
        raise ValueError(f"{lane_decl.DECL_PATH} does not read: {bad[0]}")
    return rest_of(declared, runci_plan.hosted_runs(yaml.safe_load((ROOT / runci_plan.NIGHTLY_YML).read_text(encoding="utf-8"))))


def is_long(unit: str) -> bool:
    """Whether `LONG_SET` judges `unit`: it is named in `LONG`, or its lane is."""
    return unit in LONG or ledger.split_id(unit)[0] in LONG


def plan_long(tip: str, known: dict[str, Last], lanes: Callable[[list[str]], list[dict]], tell: Callable[[str], None] = lambda _: None,
              now: float = math.inf) -> list[dict]:
    """The units of a turn of the set of `LONG` at `tip`, made at `now`, as the lines of a bx plan: those that moved since their last
    answer and had none for a day. The others are left out, a red one too, which is asked for sooner by its name."""
    rows = rows_of(lanes, list(LONG), tip)
    due = [row for row in rows if now - known.get(row["id"], Last()).at >= DAY_SECS]
    if len(due) < len(rows):
        tell(f"{len(rows) - len(due)} of {len(rows)} unit(s) of the long lanes were answered within the day")
    return [lane_line(row, str(row["digest"])) for row in due if row["digest"] != known.get(row["id"], Last()).stamp]


def plan_rest(tip: str, known: dict[str, Last], rest: dict[str, str], lanes: Callable[[list[str]], list[dict]], places: int,
              tell: Callable[[str], None] = lambda _: None, first: Iterable[str] = REST_FIRST) -> list[dict]:
    """The units of a turn of the set of the lanes `rest`, by their tier, at `tip`, as the lines of a bx plan: lanes of which a unit
    moved since its last answer, each whole, until `places` units or more are taken. Half are of the answered lanes, those that gate a
    landing first, then the longest unanswered; the others of the lanes that waited longest, one never judged first. The units of
    `LONG` are none of these."""
    # A lane's last answer is the latest of its units': one the tree no longer has would keep its lane the oldest for good.
    last: dict[str, float] = {}
    for unit, of_unit in known.items():
        lane = ledger.split_id(unit)[0]
        last[lane] = max(last.get(lane, 0.0), of_unit.at)
    order = {lane: n for n, lane in enumerate(first)}
    waiting = sorted(rest, key=lambda lane: (last.get(lane, 0.0), order.get(lane, len(order))))
    tell(f"{sum(not last.get(lane) for lane in rest)} of {len(rest)} lane(s) never judged here")
    moved: dict[str, list[dict]] = {}
    out: list[dict] = []

    def take(waiting: list[str], most: int) -> None:
        look = most
        while waiting and len(out) < most:
            batch, waiting = waiting[:look], waiting[look:]
            look *= 2
            unread = [lane for lane in batch if lane not in moved]
            moved.update({lane: [] for lane in unread})
            for row in rows_of(lanes, unread, tip) if unread else []:
                if row["digest"] != known.get(row["id"], Last()).stamp and not is_long(row["id"]):
                    moved[ledger.split_id(row["id"])[0]].append(lane_line(row, str(row["digest"])))
            for lane in batch:
                if len(out) < most:
                    # Taken once, whichever half came to it first.
                    out.extend(moved[lane])
                    moved[lane] = []

    take(sorted((lane for lane in waiting if last.get(lane)), key=lambda lane: (rest[lane] != "presubmit", last[lane])), places // 2)
    take(waiting, places)
    return out


def plan(root: Path, base: str, tip: str, known: dict[str, Last], lanes: Callable[[list[str]], list[dict]],
         parts: Callable[[str], list[str]], report_of: Callable[[str], leg_forms.Report], most: int = FILL,
         users_of: Callable[[str], leg_forms.Users] = no_users, tell: Callable[[str], None] = lambda _: None,
         of: Iterable[str] = (SET, LEGS_SET), places: int = AHEAD, whole: set[str] | None = None, front: int = sys.maxsize) -> list[dict]:
    """The units of a turn at `tip` of the sets `of`, as the lines of a bx plan; `most` is how many that only wait it takes, up to
    `places` of them those that owe an answer, `front` how many of those the landings ask for, `tell` is given what it says beside them, and `whole` every unit the
    sets have at `tip`. A change that cannot be read is an error of the turn, which then asked for nothing, so the next one reads the change with its own."""
    tree = GitTree(root, tip)
    with step("tree"):
        forms = {f.unit_id(): f for f in leg_forms.every_form(tree)}
    if not forms:
        raise ValueError(f"no form of a package was found in {tip[:12]}, which is a tree not read and no answer that all is judged")
    read = bool(base) and base != tip
    with step("forms"):
        asked = [form for _, form, _ in report_of(f"{base}..{tip}").part()] if read else []
    uses: set[str] = set()
    if read:
        since = looked_back(root, base, known)
        if LEGS_SET in of:
            for span in (f"{base}..{tip}", *([f"{since}..{base}"] if since != base else [])):
                with step("users"):
                    users = users_of(span)
                uses |= {*users.named, *users.others}
        tell(turn_before(root, base, known))
    built = {(f.package, frozenset(f.tokens)) for f in asked}
    # A form is one of no group: each waits by its own last answer.
    packages = {unit: unit for unit in forms} if SET in of else {}
    called = [f.unit_id() for f in asked]
    reached: set[str] = set()
    legs = legs_of(tree) if LEGS_SET in of else {}
    lines: dict[str, dict] = {}

    def of_lanes(ids: list[str]) -> list[str]:
        lines.update({row["id"]: row for row in rows_of(lanes, ids, tip)})
        return [i for i in lines if i in ids]

    for unit, (leg, *others) in legs.items():
        packages[unit] = f"{ledger.split_id(unit)[0]}:{leg.package}"
        if (leg.package, frozenset(leg.tokens)) in built or any(one.name in uses for one in (leg, *others)):
            reached.add(unit)
    owed: dict[str, float] = {}
    own: list[str] = []
    if read:
        crates = Crates(root, tip, tree)
        changed = crates.since(base) or frozenset()
        own = [unit for unit, (leg, *_) in legs.items() if crates.of(leg.package) & changed]
        with step("owed"):
            owed = crates.owed(legs, {unit: last.commit for unit, last in known.items()})
    reached |= set(own) & set(owed)
    for lane in WAITING_LANES if LEGS_SET in of else ():
        packages.update({f"{lane}:{part}": f"{lane}:{part.split('.')[0]}" for part in parts(lane)})
    if whole is not None:
        whole.update(packages)
    # What the turns before had no time for waits as the rest do, and does not come on top of a turn's places.
    passed = {unit for unit, last in known.items() if last.asked and not last.red and unit in packages and unit not in forms}
    known = {unit: last._replace(asked="") if unit in passed else last for unit, last in known.items()}
    order = in_turn({*reached, *owed, *passed}, owed, known)
    lost = [unit for unit in order if unit in passed and not known[unit].at]
    waiting = [*lost, *by_turns([unit for unit in order if unit in reached], [unit for unit in order if unit not in reached])]

    def stamps(units: list[str]) -> dict[str, str]:
        unread = [u for u in units if u not in forms and u not in lines]
        if unread:
            of_lanes(unread)
        with step("keys"):
            return {u: leg_forms.read_key(forms[u], tree) if u in forms else str(lines[u]["digest"]) for u in units}

    if legs and read:
        tell(f"{len(lost)} unit(s) asked for and never answered go first, then the {len(reached)} build(s) of legs the landings reach by turns with those "
             f"that waited longest, {min(places, most)} a turn at most beside what is red; {len(owed)} of {len(legs)} owe an answer")
    judged = to_judge(known, packages, called, stamps, most, waiting, places, front, by_cause=True)
    causes = {u: known[u].cause for u, _ in judged if u in known and known[u].red and known[u].cause}
    alike = sum(last.red and last.cause in causes.values() and u in packages and u not in causes for u, last in known.items())
    if alike:
        tell(f"{alike} red unit(s) wait for one red for the same cause to pass, {len(set(causes.values()))} cause(s) being asked for")
    if read and SET in of:
        now = sum(u in forms for u, _ in judged)
        tell(f"{len(asked)} form(s) are of what the landings changed, of which the first {front} whose files moved go now" if len(asked) > front
             else f"{len(asked)} form(s) are of what the landings changed")
        tell(f"{now} form(s) are asked for")
    if legs and read:
        left = sorted((set(own) & set(owed)) - {u for u, _ in judged})
        tell(f"of {len(own)} build(s) of legs of the packages that changed {sum(u in own for u, _ in judged)} are asked for; {len(left)} asked for "
             f"neither now nor since their package changed" + (f": {', '.join(leg.name for u in left for leg in legs[u])}" if left else ""))
    said = {u: said_with(stamp, known.get(u, Last())) for u, stamp in judged}
    return [{**form_line(forms[u], tree), "stamp": said[u]} if u in forms else lane_line(lines[u], said[u]) for u, _ in judged]


def night_left(now: float) -> float:
    """The hours of the night left at `now`; 0 by day."""
    hour = (now + NIGHT_ZONE_SECS) % 86400 / 3600
    return NIGHT[1] - hour if NIGHT[0] <= hour < NIGHT[1] else 0.0


def in_turn(units: Iterable[str], owed: dict[str, float], known: dict[str, Last]) -> list[str]:
    """`units` by how long each has waited: one never answered first, then by when its answer came to be owed, or by its last
    answer where it owes none."""
    return sorted(units, key=lambda u: (owed.get(u, known.get(u, Last()).at), u))


def by_turns(one: list[str], other: list[str]) -> list[str]:
    """The two, one of each at a time and the rest of the longer after, a unit once."""
    return list(dict.fromkeys(unit for pair in itertools.zip_longest(one, other) for unit in pair if unit is not None))


def places_of(name: str, now: float) -> int:
    """How many units nothing asks for a turn of the set `name` planned at `now` takes."""
    if name == SET:
        return FILL
    hours = night_left(now)
    if name == REST_SET:
        return max(REST, int(hours * REST))
    return max(AHEAD, int(hours * NIGHT_AN_HOUR))


def form_line(form: leg_forms.Form, tree: GitTree) -> dict:
    """A form's unit. Its verdict is of what the unit names, and bx follows the reads of a unit it keeps the pass of; a lane's
    is not (`plan_lanes`)."""
    return {**leg_forms.unit(form, tree), "cache": True}


def form_alone(root: Path, tip: str, unit: str, lanes: Callable[[list[str]], list[dict]],
               parts: Callable[[str], list[str]]) -> list[dict]:
    """The line of `unit` as `plan` gives it, read with no other unit and no change; none where the tree has no such unit."""
    tree = GitTree(root, tip)
    if unit.startswith(f"{leg_forms.FORM_UNIT}:"):
        form = next((f for f in leg_forms.every_form(tree) if f.unit_id() == unit), None)
        return [{**form_line(form, tree), "stamp": leg_forms.read_key(form, tree)}] if form is not None else []
    lane, part = ledger.split_id(unit)
    if lane in LEG_LANES:
        return line_alone(tip, unit, lanes) if unit in legs_of(tree) else []
    return line_alone(tip, unit, lanes) if lane in WAITING_LANES and part in parts(lane) else []


def lane_alone(tip: str, unit: str, lanes: Callable[[list[str]], list[dict]], parts: Callable[[str], list[str]],
               of: Iterable[str] = LANES) -> list[dict]:
    """The line of `unit` as `plan_lanes` gives it, or `plan_rest` those of the lanes `of`, as `form_alone`."""
    return line_alone(tip, unit, lanes) if units_in([unit], of, parts) else []


def units_in(names: Iterable[str], lanes: Iterable[str], parts: Callable[[str], list[str]]) -> set[str]:
    """Those of `names` that are a unit of one of `lanes`: a part of it, or the lane itself where it has none."""
    held, listed = set(lanes), functools.cache(lambda lane: parts(lane) if lane in runci_plan.PARTED_LANES else [None])
    return {name for name in names for lane, part in [ledger.split_id(name)] if lane in held and part in listed(lane)}


def line_alone(tip: str, unit: str, lanes: Callable[[list[str]], list[dict]]) -> list[dict]:
    return [lane_line(row, str(row["digest"])) for row in rows_of(lanes, [unit], tip)]


class Steps:
    """The seconds the steps of a plan took, by `clock`, from when this was made, and the bytes its records take (`held`)."""

    def __init__(self, clock: Callable[[], float], held: Callable[[], int] = plan_store.kept_bytes) -> None:
        self.clock, self.held, self.began = clock, held, clock()
        self.secs: dict[str, float] = {}

    def add(self, name: str, secs: float) -> None:
        self.secs[name] = self.secs.get(name, 0.0) + secs

    def heard(self, line: str) -> None:
        """Adds what a line of the lanes' reader says it spent."""
        said = _READER_SPENT.match(line)
        for name, _, secs in (part.partition("=") for part in said.group(1).split(",")) if said else ():
            self.add(name, float(secs))

    def said(self) -> str:
        """The whole and its steps, with the MB of the records, as a stamp may hold them: a step of no second is left out,
        and the shortest where all are too long."""
        whole, held = self.clock() - self.began, self.held()
        steps = sorted(((round(secs), name) for name, secs in self.secs.items() if round(secs)), reverse=True)
        kept = set(steps)
        while True:
            words = [f"total={whole:.0f}", *(f"{name}={round(secs)}" for name, secs in self.secs.items()
                                                                 if (round(secs), name) in kept), f"MB={held >> 20}"]
            if len(",".join(words)) <= STAMP_MOST:
                return ",".join(words)
            kept.discard(steps.pop())


#: The steps of the plan this process makes; None where it says none (a plan asked for by a selftest).
_STEPS: Steps | None = None


@contextlib.contextmanager
def step(name: str) -> Iterator[None]:
    """Counts what runs under it as the step `name` of the plan."""
    steps = _STEPS
    if steps is None:
        yield
        return
    began = steps.clock()
    try:
        yield
    finally:
        steps.add(name, steps.clock() - began)


def plan_unit(name: str) -> str:
    """The unit a turn of the set `name` says its plan by."""
    return f"{name}:plan"


def plan_line(name: str, said: str) -> dict:
    return {"name": plan_unit(name), "argv": ["echo", said], "inputs": ["scripts/lib/postsubmit_forms.py"], "stamp": said}


def _ask_reader(argv: list[str]) -> tuple[int, str]:
    """`argv`'s exit code and output, its standard error passed on as it comes and heard (`Steps.heard`)."""
    # A file takes the output: of two pipes, one unread would fill and stop the program.
    with tempfile.TemporaryFile("w+", encoding="utf-8") as out:
        with subprocess.Popen(argv, stdout=out, stderr=subprocess.PIPE, text=True) as run:
            for line in run.stderr:  # type: ignore[union-attr]
                sys.stderr.write(line)
                if _STEPS is not None:
                    _STEPS.heard(line.rstrip("\n"))
        out.seek(0)
        return run.returncode, out.read()


def lane_reader(root: Path, units: list[str]) -> postsubmit.LaneReader:
    return postsubmit.LaneReader(root, units, _ask_reader)


def memory_budget() -> int:
    """The MB the tool that derives a change's forms for its author holds itself to."""
    return tool_memory.read_table(Path(__file__).with_name(tool_memory.TABLE))[MEMORY_TOOL].mem_mb


def memory_unit(known: dict[str, Last], span: str, most: int, budget: int) -> list[dict]:
    """The unit that says `most` MB is near `budget`, or that it no longer is; none where it never was, or is answered."""
    near = tool_memory.is_near(most, budget)
    if not near and MEMORY_UNIT not in known:
        return []
    said = (f"the forms of {span} took {most} MB to derive, {'near' if near else 'not near'} the {budget} MB past which "
            f"{MEMORY_TOOL} lists none")
    return [{"name": MEMORY_UNIT, "argv": ["sh", "-c", 'echo "$1"; exit "$2"', "sh", said, str(int(near))],
             "inputs": [f"scripts/lib/{tool_memory.TABLE}"], "stamp": stamp}
            for _, stamp in to_judge(known, {MEMORY_UNIT: MEMORY_UNIT}, [MEMORY_UNIT],
                                     lambda units: dict.fromkeys(units, "near" if near else "under"), 0)]


def account_cargo(env: dict[str, str], home: Path) -> None:
    """Give `env` the directory cargo's programs are in, after its own, where its PATH names no `rustc`: a turn's plan is
    started by the queue's integrator, a service, whose PATH is the system's and none of its account's."""
    path = env.get("PATH", os.defpath)
    own = Path(env.get("CARGO_HOME") or home / ".cargo") / "bin"
    if shutil.which("rustc", path=path) is None and os.access(own / "rustc", os.X_OK):
        env["PATH"] = f"{path}{os.pathsep}{own}"


def print_plan(root: Path, env: dict[str, str], lanes: Callable[[list[str]], list[dict]] | None = None,
               parts: Callable[[str], list[str]] = parts_here,
               derive: Callable[[Path, str], leg_forms.Report] | None = None,
               peak: Callable[[], int | None] = tool_memory.most_held_mb,
               users: Callable[[Path, str], leg_forms.Users] | None = None, names: Iterable[str] = (), of: str = SET,
               now: float = 0.0) -> int:
    """The plan of the set `of`, made at `now`, as bx reads it. No line and exit 0 is the answer that nothing is to be judged: bx takes the landing as read
    and the next turn's change starts at it. A turn that could not say what to judge ends otherwise and prints no line, so its
    change is the next turn's."""
    def report_of(span: str) -> leg_forms.Report:
        if derive is not None:
            report = derive(root, span)
        else:
            tree, base, changed = leg_forms.of_range(root, span)
            report = leg_forms.forms(tree, base, changed, tree.text(row_table.LEGS_TABLE) or "")
        # Read here: what the plan holds after it is not the derivation's.
        most = peak()
        if most is not None and of == SET:
            memory.extend(memory_unit(known, span, most, memory_budget()))
        return report

    def users_of(span: str) -> leg_forms.Users:
        if users is not None:
            return users(root, span)
        tree, _, changed = leg_forms.of_range(root, span)
        return leg_forms.users(tree, changed, row_table.legs(row_table.parse(tree.text(row_table.LEGS_TABLE) or "")))

    memory: list[dict] = []
    known: dict[str, Last] = {}
    whole = {MEMORY_UNIT} if of == SET else set()

    def units(tip: str, of_set: dict[str, Last], tell: Callable[[str], None]) -> list[dict]:
        known.update(of_set)
        room = places_of(of, now)
        return plan(root, env.get(BASE_ENV, ""), tip, known, lanes or lanes_at(root, tip), parts, report_of, room,
                    users_of, tell, (of,), room, whole, FRONT if of == SET else sys.maxsize) + memory

    def alone(tip: str, unit: str) -> list[dict]:
        return form_alone(root, tip, unit, lanes or lanes_at(root, tip), parts)

    return print_units(of, env, units, lambda _names: whole, alone, lambda: by_hand(root, names, alone, lambda tip: plan(
        root, "", tip, {}, lanes or lanes_at(root, tip), parts, report_of, sys.maxsize, of=(of,))))


def print_lanes(root: Path, env: dict[str, str], lanes: Callable[[list[str]], list[dict]] | None = None,
                parts: Callable[[str], list[str]] = parts_here, names: Iterable[str] = ()) -> int:
    """The plan of the lanes' set, as `print_plan` prints the forms'."""
    def alone(tip: str, unit: str) -> list[dict]:
        return lane_alone(tip, unit, lanes or lanes_at(root, tip), parts)

    whole: set[str] = set()
    return print_units(LANES_SET, env, lambda tip, known, tell: plan_lanes(tip, known, lanes or lanes_at(root, tip), tell, whole),
                       lambda _names: whole, alone,
                       lambda: by_hand(root, names, alone, lambda tip: plan_lanes(tip, {}, lanes or lanes_at(root, tip))))


def print_rest(root: Path, env: dict[str, str], lanes: Callable[[list[str]], list[dict]] | None = None,
               parts: Callable[[str], list[str]] = parts_here, names: Iterable[str] = (), now: float = 0.0,
               rest: Callable[[], dict[str, str]] = rest_here) -> int:
    """The plan of the set of every other lane, as `print_plan` prints the forms'."""
    def alone(tip: str, unit: str) -> list[dict]:
        return lane_alone(tip, unit, lanes or lanes_at(root, tip), parts, rest())

    return print_units(REST_SET, env,
                       lambda tip, known, tell: plan_rest(tip, known, rest(), lanes or lanes_at(root, tip), places_of(REST_SET, now), tell),
                       lambda known: {u for u in units_in(known, rest(), parts) if not is_long(u)}, alone, lambda: by_hand(root, names, alone,
                                              lambda tip: plan_rest(tip, {}, rest(), lanes or lanes_at(root, tip), sys.maxsize)))


def print_long(root: Path, env: dict[str, str], lanes: Callable[[list[str]], list[dict]] | None = None, names: Iterable[str] = (),
               now: float = 0.0, parts: Callable[[str], list[str]] = parts_here) -> int:
    """The plan of the set of `LONG`, as `print_plan` prints the forms'."""
    def alone(tip: str, unit: str) -> list[dict]:
        return line_alone(tip, unit, lanes or lanes_at(root, tip)) if long_of([unit]) else []

    def long_of(units: Iterable[str]) -> set[str]:
        return {u for u in units_in(units, {ledger.split_id(name)[0] for name in LONG}, parts) if is_long(u)}

    return print_units(LONG_SET, env, lambda tip, known, tell: plan_long(tip, known, lanes or lanes_at(root, tip), tell, now),
                       long_of, alone,
                       lambda: by_hand(root, names, alone, lambda tip: plan_long(tip, {}, lanes or lanes_at(root, tip))))


def print_gates(root: Path, env: dict[str, str], lines: Callable[[], list[dict]] = gate_turn.plan_lines, names: Iterable[str] = ()) -> int:
    """The plan of the static gates' set, as `print_plan` prints the forms'."""
    def alone(_tip: str, unit: str) -> list[dict]:
        return [line for line in lines() if line["name"] == unit]

    def units(_tip: str, known: dict[str, Last], tell: Callable[[str], None]) -> list[dict]:
        with step("gates"):
            every = lines()
        whole.update(line["name"] for line in every)
        asked = gate_turn.unanswered(every, lambda name: known.get(name, Last()).stamp)
        tell(f"{len(asked)} of {len(every)} unit(s) of the static gates have no answer at their stamp")
        return asked

    whole: set[str] = set()
    return print_units(GATES_SET, env, units, lambda _names: whole, alone,
                       lambda: by_hand(root, names, alone, lambda _tip: lines()))


def plan_compiles(root: Path, tip: str, known: dict[str, Last], tell: Callable[[str], None] = lambda _: None,
                  whole: set[str] | None = None, now: float = 0.0) -> list[dict]:
    """The units of a turn of the set of builds (`land_compiles.py`), as the lines of a bx plan: the engine's own and that of few features, which no build before a landing stands for where the core changed, the widest, the engine's others, the barest, and those
    that are red or got no answer, each where what it is built of moved since its last answer. What the landings changed was compiled before
    they landed and is not asked for. Unless it is red, the widest, or one of the engine's, is asked for no sooner than `WIDE_SECS` after that: called for by
    what moved and not by the range, so that what a turn put off is asked for by a later one. `whole` is given every
    build the set can ask for."""
    with step("builds"):
        asked = land_compiles.asked_of(root, "", tip)
    builds, seldom = asked.every(), [form.unit_id() for form in (asked.wide, *asked.engine)]
    if whole is not None:
        whole.update(builds)
    judged = [unit for unit, _ in to_judge(known, {unit: unit for unit in builds}, [*(form.unit_id() for form in asked.first), *seldom, asked.bare.unit_id()],
                                           lambda units: {u: asked.stamp(builds[u]) for u in units}, 0)]
    for unit in seldom:
        last = known.get(unit, Last())
        if unit in judged and last.at and not last.red and now - last.at < WIDE_SECS:
            judged.remove(unit)
            tell(f"{unit} was answered {_span(now - last.at)} ago and is asked for once {_span(WIDE_SECS)} are over")
    lines = [asked.line(builds[unit]) for unit in judged]
    return [{**line, "stamp": said_with(line["stamp"], known.get(line["name"], Last()))} for line in lines]


def print_compiles(root: Path, env: dict[str, str], names: Iterable[str] = (), now: float = 0.0) -> int:
    """The plan of the set of builds, made at `now`, as `print_plan` prints the forms'."""
    def alone(tip: str, unit: str) -> list[dict]:
        asked = land_compiles.asked_of(root, "", tip)
        return [asked.line(form) for name, form in asked.every().items() if name == unit]

    def of_all(tip: str) -> list[dict]:
        asked = land_compiles.asked_of(root, "", tip)
        return [asked.line(form) for form in asked.every().values()]

    whole: set[str] = set()
    return print_units(COMPILES_SET, env, lambda tip, known, tell: plan_compiles(root, tip, known, tell, whole, now),
                       lambda _names: whole, alone, lambda: by_hand(root, names, alone, of_all))


def by_hand(root: Path, names: Iterable[str], alone: Callable[[str, str], list[dict]],
            every: Callable[[str], list[dict]]) -> list[dict]:
    """The plan of a question asked by hand at the checkout's commit: the lines `alone` gives of the units `names`, or
    where none is named `every` unit of the set. ValueError for a name the tree has no unit of."""
    tip = git(root, "rev-parse", "HEAD").decode().strip()
    of = {name: alone(tip, name) for name in names}
    lost = [name for name, lines in of.items() if not lines]
    if lost:
        raise ValueError(f"no unit of the set at {tip[:12]}: {', '.join(lost)}")
    return [line for lines in of.values() for line in lines] if of else every(tip)


def print_units(name: str, env: dict[str, str],
                units: Callable[[str, dict[str, Last], Callable[[str], None]], list[dict]],
                whole: Callable[[Iterable[str]], Collection[str]],
                alone: Callable[[str, str], list[dict]] = lambda _tip, _unit: [],
                hand: Callable[[], list[dict]] | None = None) -> int:
    """Prints the plan `units` makes of a turn of the set `name`: of its commit, what is known, and what it is told by; or
    `alone`, the line of the one unit bx asks for at that commit, where it gives one. `whole`, asked once `units` answered,
    has every unit of the set there, those named to it at least. The plan `hand` makes where no word
    of a turn is given; one given a part of them is refused.
    A turn that asks for something has one unit more, which passes and whose stamp says the seconds of the plan's steps and what
    its records take (`plan_unit`): of an answer that passed, the account keeps the stamp and no word of its output."""
    own = plan_unit(name)
    tip, named, unit = env.get(TIP_ENV, ""), env.get(KNOWN_ENV, ""), env.get(UNIT_ENV, "")
    asked = hand if not any(env.get(word) for word in (BASE_ENV, TIP_ENV, KNOWN_ENV, UNIT_ENV)) else None
    if asked is None and not (tip and named):
        print(f"{name}: a turn bx takes names {TIP_ENV} and {KNOWN_ENV}, and this plan was given a part of its words", file=sys.stderr)
        return EXIT_USAGE
    try:
        if asked is not None:
            made = asked()
        else:
            known = known_units(Path(named).read_text(encoding="utf-8"))
            known.pop(own, None)
            made = ([plan_line(name, "alone")] if unit == own else alone(tip, unit) if unit else []) or units(tip, known, lambda said: print(f"{name}: {said}", file=sys.stderr))
            if GONE in env.get(FIELDS_ENV, "").split() and not unit:
                gone = sorted(set(known) - set(whole(known)))
                both = sorted({line["name"] for line in made}.intersection(gone))
                if both:
                    raise ValueError(f"asked for and no unit of the set: {', '.join(both)}")
            else:
                gone = []
            said = [plan_line(name, _STEPS.said())] if _STEPS is not None and made and not unit else []
            made = [*made, *said, *([{GONE: gone}] if gone else [])]
    except (GitError, OSError, ValueError, KeyError, leg_forms.Unread, ledger.LedgerError) as err:
        print(f"{name}: what the landing asks for could not be planned: {err!r}", file=sys.stderr)
        return EXIT_USAGE
    for line in made:
        print(json.dumps(line, separators=(",", ":")))
    return EXIT_OK


# -- what is said of main ---------------------------------------------------------------------------


def _span(secs: float) -> str:
    return f"{secs / 3600:.1f} h" if secs >= 3600 else f"{max(secs, 0) / 60:.0f} min"


def chain_of(root: Path) -> list[tuple[str, int]]:
    """Main's first parents and when each landed, newest first."""
    said = git(root, "log", "--first-parent", f"-{CHAIN}", "--format=%H %ct", f"{preflight.REMOTE}/{preflight.TARGET}")
    return [(tip, int(at)) for tip, at in (line.split() for line in said.decode().splitlines())]


def _changed(root: Path, before: str, after: str) -> list[str]:
    return [p for p in git(root, "diff", "--name-only", "--no-renames", "-z", before, after).decode().split("\0") if p]


@functools.lru_cache(maxsize=16)
def forms_of(root: Path, commit: str) -> tuple[GitTree, dict[str, leg_forms.Form]]:
    tree = GitTree(root, commit)
    return tree, {f.unit_id(): f for f in leg_forms.every_form(tree)}


def dropped(root: Path, red: dict, main: str, answered: frozenset[str] = frozenset()) -> bool:
    """Whether no turn of its set asks for a red unit any more: a lane another set judges now, a leg the legs' set has given an
    answer of (`answered`), or a form or a leg no row of main names."""
    lane, part = ledger.split_id(red["unit"])
    if is_long(red["unit"]):
        return red["set"] == REST_SET
    if lane in LANES:
        return red["set"] == SET
    if lane == gate_turn.LANE:
        return red["set"] in (SET, LANES_SET)
    if red["set"] == SET and red["unit"] in answered:
        return True
    if lane == leg_forms.FORM_UNIT:
        return red["unit"] not in forms_of(root, main)[1]
    if lane in LEG_LANES:
        return red["unit"] not in legs_of(GitTree(root, main))
    return False


def landed(turns: list[dict]) -> dict[str, list[int]]:
    """The items of each landing the turns read: a turn's own, and those that came before it with no turn of their own."""
    return {of["landing"]: of["items"] for turn in turns for of in (*turn.get("over", []), turn)}


def said_items(landing: str, came: dict[str, list[int]], items: dict[int, dict]) -> str:
    """The items of a landing (`came`), each by its number and its branch where the queue still keeps it."""
    said = [f"item {seq}" + (f" {items[seq]['branch']}" if items.get(seq, {}).get("branch") else "") for seq in came.get(landing, [])]
    return ", ".join(said) or landing[:12]


class Red(NamedTuple):
    """A unit that is red: what it printed last, the commit it was judged at ("" for one the queue's judge asks again at
    each main) and when, and what is known of the landing it came in with."""
    set: str
    unit: str
    said: str
    commit: str
    at: float
    came: str
    #: Of a unit of the static gates, the one this is.
    leg: str = ""


def reason_of(said: str) -> str:
    """What the last line of a red says it is red for, without the column; "" where the run kept no reason."""
    text = _BEFORE_CAUSE.sub("", said.strip())
    return "" if _NO_CAUSE.search(text) else _COLUMN.sub(r"\1", text)


def cause_key(said: str) -> str:
    """A short name of the cause the last line of a red says, the same in every unit red for it; "" where it names no place in a
    file, which says too little to hold two reds for one."""
    text = _ITS_RUN.sub("", reason_of(said))
    return hashlib.sha256(text.encode()).hexdigest()[:12] if _PLACE.search(text) else ""


def cause_of(red: Red) -> tuple[str, str]:
    """What a red says it is red for, without the column, and the file it names ("" for none). A run that kept no reason
    is told by its lane, so that those of one lane are one line."""
    text = reason_of(red.said)
    if not text:
        return f"{ledger.split_id(red.unit)[0]}: the run kept no reason", ""
    place = _PLACE.search(text)
    if place is None:
        return text, ""
    path = posixpath.normpath(place.group(1))
    return text.replace(place.group(1), path), path


def ask_of(red: Red) -> str:
    """The command that asks for one unit at `$main`, planning no other."""
    if red.set not in PLANS:
        return f"bx --checks {red.set} --at $main --unit {red.unit}"
    return (f"bx --checks {red.set} --at $main --unit {red.unit} -- python3 scripts/lib/postsubmit_forms.py {PLANS[red.set]} --unit {red.unit}")


def table(root: Path, reds: list[Red], main: str, now: float, items_of: Callable[[str], str]) -> list[str]:
    """The reds as one table, a row a cause, the most units first; then those whose file a landing changed after the
    answer, which says nothing of main as it is."""
    causes: dict[str, tuple[str, str, list[Red]]] = {}
    for red in reds:
        text, path = cause_of(red)
        place = _PLACE.search(text)
        causes.setdefault(place.group(0) if place else text, (text, path, []))[2].append(red)

    @functools.lru_cache(maxsize=None)
    def moved(commit: str) -> frozenset[str] | None:
        try:
            return frozenset(_changed(root, commit, main))
        except GitError:
            return None

    stands, old = [], []
    for text, path, of in sorted(causes.values(), key=lambda cause: (-len(cause[2]), cause[0])):
        last = max(of, key=lambda red: red.at)
        changed = moved(last.commit) if last.commit else frozenset()
        by = "not named" if not path else "none" if changed is not None else "not read here"
        if path and changed and path in changed:
            by = items_of(git(root, "log", "--first-parent", "-1", "--format=%H", f"{last.commit}..{main}", "--", path).decode().strip())
        came = list(dict.fromkeys(red.came for red in of))
        cheapest = min(of, key=lambda red: (not red.unit.startswith(f"{leg_forms.FORM_UNIT}:"), red.unit))
        row = [text[:CAUSE_MOST], str(len(of)), f"{last.commit[:12] or 'main as the queue judged it'}, {_span(now - last.at) + ' ago' if last.at else 'not held here'}",
               "; ".join(came[:CAME_NAMED]) + (f"; {len(came) - CAME_NAMED} more" if len(came) > CAME_NAMED else ""), by, ask_of(cheapest)]
        (old if path and changed and path in changed else stands).append(" | ".join(row))
    out = [f"main={main}", f"{len(reds)} red unit(s) of {len(causes)} cause(s); {len(stands)} as main is, for all that is known:", COLUMNS, *stands]
    return out + ([f"{len(old)} answered before a landing changed the file named: ask again first", COLUMNS, *old] if old else [])


def passes_of(sets: dict[str, dict]) -> dict[str, list[tuple[str, str]]]:
    """By the cause each was red for when it was asked for again, the units of bx's account that passed, with the commit."""
    out: dict[str, list[tuple[str, str]]] = {}
    for kept in sets.values():
        for unit, marks in kept.get("units", {}).items():
            green = marks.get("green") or {}
            if cause := str(green.get("stamp") or "").partition(RED_MARK)[2]:
                out.setdefault(cause, []).append((unit, green["commit"]))
    return out


def mended(root: Path, reds: list[Red], passed: dict[str, list[tuple[str, str]]]) -> dict[Red, tuple[str, str]]:
    """Those of `reds` whose cause a unit red for the same passed (`passes_of`) at a landing after their answer, each with that
    unit and its commit."""
    @functools.lru_cache(maxsize=None)
    def after(commit: str, answered: str) -> bool:
        try:
            return commit != answered and git(root, "merge-base", commit, answered).decode().strip() == answered
        except GitError:
            return False

    out = {}
    for red in reds:
        by = next((one for one in passed.get(cause_key(red.said), ()) if red.commit and after(one[1], red.commit)), None)
        if by is not None:
            out[red] = by
    return out


def mended_lines(of: dict[Red, tuple[str, str]]) -> list[str]:
    """What is said of the reds whose cause is mended: how many, and a line for each cause."""
    causes: dict[str, list[Red]] = {}
    for red in of:
        causes.setdefault(cause_key(red.said), []).append(red)
    rows = [f"{cause_of(reds[0])[0][:CAUSE_MOST]} | {len(reds)} | {of[reds[0]][0]} passed at {of[reds[0]][1][:12]}" for reds in causes.values()]
    return [f"{len(of)} unit(s) of {len(rows)} mended cause(s), no red of main and to be asked again: one red for the same passed since",
            "cause | units | what passed", *rows] if of else []


def holes(name: str, turns: list[dict], chain: list[tuple[str, int]], now: float) -> list[str]:
    """What the set `name` left unanswered, by its turns, oldest first."""
    mine = [t for t in turns if t["set"] == name]
    if not mine:
        return [f"no turn of {name} was taken"]
    out = []
    # A turn that had nothing to ask answers nothing for the one before it.
    last = next((t for t in reversed(mine) if t.get("end") and (t["end"].get("asked") or t["end"].get("why"))), None)
    if last and (last["end"].get("why") or last["end"].get("unanswered")):
        end = last["end"]
        out.append(f"the last turn of {name} that asked for something and ended, at {last['landing'][:12]} {_span(now - end['at'])} ago, gave no verdict of "
                   f"{len(end.get('unanswered', []))} of {end.get('asked', 0)} unit(s): {end.get('why') or 'no cause was kept'}")
    planned = {t["landing"] for t in mine if t.get("planned")}
    waiting = list(itertools.takewhile(lambda at: at[0] not in planned, chain))
    # The next turn starts when the one that runs ends, at the newest landing.
    if waiting and now - waiting[-1][1] > GRACE_SECS and all(t.get("end") for t in mine):
        tip, landed = waiting[-1]
        out.append(f"{len(waiting)} landing(s) of main have no turn of {name} planned at them or after them, the oldest "
                   f"{tip[:12]}, {_span(now - landed)} ago")
    return out


def landed_at(root: Path, commit: str, when: dict[str, int]) -> float:
    """When a landing's commit was made, 0 for one this clone does not hold."""
    try:
        return when.get(commit) or float(git(root, "log", "-1", "--format=%ct", commit).decode())
    except GitError:
        return 0.0


def came_with(red: dict, items_of: Callable[[str], str]) -> str:
    since = red["since"]["commit"]
    if not red.get("green"):
        return "never passed"
    return f"one of {len(red['between']) + 1} landings up to {since[:12]}" if red["between"] else items_of(since)


def gates_of(root: Path, red: Red, marks: dict, items_of: Callable[[str], str]) -> list[Red]:
    """The red of each gate that the last line of a unit of the static gates names, with the landings it came in with: those
    after the last answer of the unit that did not name it, of the reds bx's account keeps (`marks`), the oldest first."""
    legs = gate_turn.legs_here(root, red.unit)
    named = gate_turn.read_last(red.said, legs)
    if named is None:
        return [red]
    history = [(mark["commit"], gate_turn.read_last(mark.get("said") or "", legs) or {}) for mark in marks.get("red") or []]

    def came(leg: str) -> str:
        since = list(itertools.takewhile(lambda one: leg in one[1], reversed(history)))
        if not since:
            return red.came
        before = history[len(history) - len(since) - 1][0] if len(since) < len(history) else (marks.get("green") or {}).get("commit")
        if not before:
            return "red since the first answer"
        try:
            landings = int(git(root, "rev-list", "--first-parent", "--count", f"{before}..{since[-1][0]}").decode())
        except GitError:
            return "not read here"
        return items_of(since[-1][0]) if landings == 1 else f"one of {landings} landings up to {since[-1][0][:12]}"

    return [red._replace(leg=leg, said=f"{leg}: {why or 'its reason is in the log of the unit'}", came=came(leg)) for leg, why in named.items()]


def apart(root: Path, red: Red, landing: str, items_of: Callable[[str], str]) -> str:
    """The line of a build that fails of files its items never had together: its first error, the landing it came in with, the
    items that landed since that one's was cut from main and changed what it is built of, and the command that asks again."""
    try:
        met = [items_of(at) for at in land_compiles.met_at(root, landing, land_compiles.package_of(red.unit))]
    except (GitError, ValueError, KeyError, lane_graph.GraphError):
        met = ["not read here"]
    return (f"RED: main does not compile: {cause_of(red)[0][:CAUSE_MOST]} | {red.unit} | with {red.came} | after "
            f"{'; '.join(met[:CAME_NAMED]) or 'no other it is built of'}{f'; {len(met) - CAME_NAMED} more' if len(met) > CAME_NAMED else ''} | {ask_of(red)}")


def queue_reds(kept: dict, waiting: dict[str, dict], moved: Mapping[str, str]) -> tuple[list[Red], list[str]]:
    """What the judge of the queue's tip knows (queue_forms.py): the forms main does not compile in, and a line for each
    item still in the queue that is red or was not judged. A form of `moved` (`queue_forms.stale_reds`) is no red of main as it is,
    and its line says so."""
    reds = [Red(SET, name, told["error"] or "", "", told["since"], told["branch"] or told["item"] or "no item known")
            for name, told in kept.get("main", {}).items() if name not in moved]
    lines = [moved[name] for name in kept.get("main", {}) if name in moved]
    lines += [line for told in kept.get("failing", {}).values() for line in queue_forms.failing_lines(told)]
    for item, row in kept["items"].items():
        if item not in waiting:
            continue
        if row["state"] == queue_forms.RED:
            lines += queue_forms.red_lines(item, row)
        elif row["state"] != queue_forms.PASSED:
            lines.append(f"{row['name']}: {row['state']} at {row['tip'][:12]}, {row['why']}")
    return reds, lines


def show(root: Path, doc: dict, chain: list[tuple[str, int]], now: float, kept: dict | None = None,
         answered: frozenset[str] = frozenset(), gates: dict[str, dict] | None = None,
         passed: dict[str, list[tuple[str, str]]] | None = None) -> list[str]:
    """What the queue's document says of the sets judged after its landings, and `kept`, the verdicts of the queue's tip,
    of its open items and of main; `answered` is every unit the legs' set has given an answer of, `gates` what bx's
    account keeps of each unit of the static gates, and `passed` the units that passed by the cause they were red for (`passes_of`)."""
    items = {item["seq"]: item for item in doc.get("items") or []}
    kept = kept or {"items": {}}
    reds, out = queue_reds(kept, {item["id"]: item for item in items.values() if item.get("state") == "open"},
                           queue_forms.stale_reds(root, kept, chain[0][0]) if kept.get("main") and chain else {})
    after = doc.get("after")
    if not isinstance(after, dict):
        unread = doc.get("unread")
        why = "; ".join(f"{part}: {said}" for part, said in unread.items()) if isinstance(unread, dict) and unread else "it holds none"
        return [*out, f"RED: what was judged after main's landings was not read ({why})"]
    turns = after["turns"]
    came = landed(turns)

    by_commit = {item.get("commit"): seq for seq, item in items.items()}

    def items_of(landing: str) -> str:
        if landing not in came:
            # One no turn is kept of: the queue's integrator merges an item's commit as the second parent.
            merged = git(root, "log", "-1", "--format=%P", landing).decode().split()[1:]
            came[landing] = [by_commit[at] for at in merged if at in by_commit]
        return said_items(landing, came, items)

    out += [f"RED: {hole}" for name in dict.fromkeys([*SETS, *(t["set"] for t in turns)]) for hole in holes(name, turns, chain, now)]
    gone = [red for red in after["red"] if chain and dropped(root, red, chain[0][0], answered)]
    when = dict(chain)
    broken: list[str] = []
    for red in after["red"]:
        if red not in gone:
            last = (red.get("last") or red["since"])["commit"]
            one = Red(red["set"], red["unit"], red.get("said") or "", last, landed_at(root, last, when), came_with(red, items_of))
            if one.set == COMPILES_SET:
                broken.append(apart(root, one, red["since"]["commit"], items_of))
                continue
            reds += gates_of(root, one, (gates or {}).get(one.unit, {}), items_of) if one.set == GATES_SET else [one]
    out = [*broken, *out]
    no_more = mended(root, reds, passed or {})
    reds = [red for red in reds if red not in no_more]
    if reds:
        # A form both judges hold red is one unit.
        out += table(root, list({(red.unit, red.leg): red for red in reds}.values()), chain[0][0], now, items_of)
    out += mended_lines(no_more)
    if gone:
        out.append(f"{len(gone)} unit(s) red once and asked for by no turn any more, {gone[0]['unit']} the first")
    return out or [f"no unit judged after a landing is red; the last turn is at {turns[-1]['landing'][:12]}"]


def queue_here(root: Path) -> tuple[dict | None, str]:
    bx = preflight.find_bx()
    return preflight.queue_doc(root, bx) if bx else (None, "no bx on PATH or at ~/.local/bin")


def account_here(root: Path) -> dict:
    """bx's account of the sets judged after the landings, off the queue's remote: `bx --land-queue --json` gives its reds
    and not when a unit that is none was answered. The commit is fetched by its id and no ref of the clone is written: its
    worktrees land side by side, and of two that write one ref git refuses one."""
    held = git(root, "ls-remote", "--exit-code", preflight.REMOTE, ACCOUNT_REF).decode().split()[0]
    git(root, "fetch", "-q", "--refmap=", "--no-tags", "--no-write-fetch-head", preflight.REMOTE, held)
    return json.loads(git(root, "show", f"{held}:after.json"))


def answers_of(marks: dict) -> list[dict]:
    """The answers bx's account keeps of a unit."""
    return [*filter(None, [marks.get("green")]), *(marks.get("red") or [])]


def waits(root: Path, account: dict, main: str, now: float) -> str:
    """How many legs of `main` owe an answer (`Crates.owed`) by bx's `account`, and which waits longest."""
    if account["format"] != ACCOUNT_FORMAT:
        raise ValueError(f"the account's format is {account['format']}, and {ACCOUNT_FORMAT} is what is read here")
    answers: dict[str, list[dict]] = {}
    for name in (SET, LEGS_SET):
        for unit, marks in account["sets"].get(name, {}).get("units", {}).items():
            answers.setdefault(unit, []).extend(answers_of(marks))
    last = {unit: max(marks, key=lambda mark: mark["n"])["commit"] for unit, marks in answers.items() if marks}
    tree = GitTree(root, main)
    legs = legs_of(tree)
    owed = Crates(root, main, tree).owed(legs, last)
    since, unit = min(((at, u) for u, at in owed.items() if at != NEVER), default=(0.0, ""))
    return (f"{len(owed)} of {len(legs)} build(s) of legs owe an answer, their package having changed since: {sum(at == NEVER for at in owed.values())} "
            f"never judged" + (f"; of the others the longest waits {_span(now - since)}, {legs[unit][0].name}" if unit else ""))


def lately(turns: list[dict], now: float) -> str:
    """What the set of builds asked of main's landings in the last day: the builds, which of their answers were red and at which
    landings, whether they passed since or not, and how long after a landing they came. bx keeps the turns of its last landings alone, so a
    line of fewer hours says so."""
    begun = [t["at"] for t in turns if "at" in t]
    if not begun:
        return f"{COMPILES_SET}: no turn is kept"
    held = now - min(begun)
    mine = [t for t in turns if t["set"] == COMPILES_SET and now - t.get("at", 0) <= DAY_SECS]
    ends = [(t, t["end"]) for t in mine if t.get("end") and t["end"].get("asked")]
    asked = sum(end["asked"] for _, end in ends)
    red: dict[str, list[str]] = {}
    for turn, end in ends:
        for unit in end.get("failed", []):
            red.setdefault(unit, []).append(turn["landing"][:12])
    took = sorted(end["at"] - min(over["at"] for over in [*t.get("over", []), {"at": t["landed_at"]}]) for t, end in ends)
    span = "the last day" if held >= DAY_SECS else f"the last {_span(held)}, which is what bx keeps"
    said = f"{COMPILES_SET}, {span}: {len(mine)} turn(s) asked {asked} build(s), {sum(map(len, red.values()))} red"
    if red:
        said += " (" + "; ".join(f"{unit} at {','.join(landings)}" for unit, landings in sorted(red.items())) + ")"
    if took:
        said += f"; from a landing to its answer {took[len(took) // 2]:.0f} s in the middle and {took[-1]:.0f} s at most"
    return said


def plans(sets: dict[str, dict]) -> list[str]:
    """What the last plan of each set said of its seconds, a line a set."""
    out = []
    for name in SETS:
        green = sets.get(name, {}).get("units", {}).get(plan_unit(name), {}).get("green") or {}
        if green.get("stamp"):
            out.append(f"the plan of {name} at {green['commit'][:12]}, in seconds: {green['stamp'].replace(',', ' ')}")
    return out


def print_show(root: Path, now: float, queue: Callable[[Path], tuple[dict | None, str]] = queue_here,
               account: Callable[[Path], dict] = account_here) -> int:
    doc, why = queue(root)
    answered: frozenset[str] = frozenset()
    gates: dict[str, dict] = {}
    passed: dict[str, list[tuple[str, str]]] = {}
    asked = f"what {COMPILES_SET} asked was not read"
    planned: list[str] = []
    try:
        kept = account(root)
        asked = lately(kept["turns"], now)
        gates = kept["sets"].get(GATES_SET, {}).get("units", {})
        planned = plans(kept["sets"])
        passed = passes_of(kept["sets"])
        waited = waits(root, kept, chain_of(root)[0][0], now)
        answered = frozenset(u for u, marks in kept["sets"].get(LEGS_SET, {}).get("units", {}).items() if answers_of(marks))
    except (GitError, KeyError, TypeError, ValueError) as err:
        waited = f"how long the legs wait was not read: {err!r}"
    try:
        lines = [f"RED: what was judged after main's landings was not read ({why})"] if doc is None else \
            show(root, doc, chain_of(root), now, queue_forms.read(queue_forms.home(root)), answered, gates, passed)
    except (GitError, KeyError, TypeError, ValueError) as err:
        lines = [f"RED: what was judged after main's landings does not read: {err!r}"]
    lines += [waited, asked, *planned]
    print("main after its landings:")
    for line in lines:
        print(f"  {line}")
    return EXIT_OK


# -- the selftest -----------------------------------------------------------------------------------


def _steps_selftest(steps: Steps, expect: Callable[..., None]) -> None:
    """What a plan says of itself. `steps` counts five seconds at each look at its clock, and three MB of records."""
    global _STEPS  # noqa: PLW0603 -- given back below
    with step("unheard"):
        pass
    expect("a plan that says nothing counts nothing", steps.secs == {}, steps.secs)
    own = plan_unit("s")
    with Fixture() as fx:
        known = fx.root / "known"
        known.write_text(json.dumps({"unit": own, "last": {"verdict": "pass", "commit": "c", "at": 9, "stamp": "total=1"}}) + "\n",
                         encoding="utf-8")
        env = {TIP_ENV: "t", KNOWN_ENV: str(known), FIELDS_ENV: GONE}

        def printed(made: list[dict], **more: str) -> tuple[int, list[dict]]:
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()):
                code = print_units("s", {**env, **more}, lambda _tip, of_set, _tell: made + [{"name": n} for n in of_set], lambda _: {"a"})
            return code, [json.loads(text) for text in out.getvalue().splitlines()]

        expect("nor does it have the unit, and the one bx knows of is not gone", printed([{"name": "a"}]) == (EXIT_OK, [{"name": "a"}]))
        _STEPS = steps
        try:
            with contextlib.suppress(ValueError), step("lanes"):
                raise ValueError("a step that fails is counted")
            with contextlib.redirect_stderr(io.StringIO()) as err:
                answer = _ask_reader([sys.executable, "-I", "-c", "import sys; print('out'); "
                                      "print('a word\\nlane_digest: spent listing=7.4,scanning=0.2', file=sys.stderr); sys.exit(3)"])
            expect("the reader's answer and exit code are its own, and its words are passed on", answer == (3, "out\n")
                   and err.getvalue() == "a word\nlane_digest: spent listing=7.4,scanning=0.2\n", (answer, err.getvalue()))
            said = "total=15,lanes=5,listing=7,MB=3"
            expect("a turn that asks has the unit that says its plan's seconds, a step of none left out",
                   printed([{"name": "a"}]) == (EXIT_OK, [{"name": "a"}, plan_line("s", said)]))
            expect("one that asks for nothing has none", printed([]) == (EXIT_OK, []))
            expect("a question of one unit has none beside it", printed([{"name": "a"}], **{UNIT_ENV: "a"}) == (EXIT_OK, [{"name": "a"}]))
            expect("and one of it is answered", [u["name"] for u in printed([], **{UNIT_ENV: own})[1]] == [own])
        finally:
            _STEPS = None
    # Red if a plan of many steps is refused by bx, or leaves out a long one before a short one.
    for n in range(20):
        steps.add(f"step-{n}", 100.0 + n)
    said = steps.said()
    expect("the shortest steps are left out where a stamp cannot hold all", len(said) <= STAMP_MOST and "step-19=119" in said
           and "step-0=" not in said and "lanes=" not in said and said.startswith("total=") and said.endswith(",MB=3"), said)
    expect("and it is of the characters a stamp may have", re.fullmatch(r"[A-Za-z0-9._:+/=@,-]+", said))
    expect("the last plan of each set is told, and nothing of a set that has none",
           plans({SET: {"units": {plan_unit(SET): {"green": {"commit": "c" * 40, "stamp": "total=9,MB=3"}}}}, LEGS_SET: {"units": {}}})
           == [f"the plan of {SET} at {'c' * 12}, in seconds: total=9 MB=3"])


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: object, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"postsubmit_forms selftest: {name} FAILED {detail}")
        cases += 1

    plain, extra, app = (leg_forms.Form("w", "", package, tokens).unit_id()
                         for package, tokens in (("engine", ()), ("engine", ("extra",)), ("app", ())))
    lib = queue_forms.TREE["w/engine/src/lib.rs"]
    use = queue_forms.TREE["w/app/src/lib.rs"].replace("rows", "table")
    with Fixture() as fx:
        root = fx.root

        def forms_at(tip: str) -> dict[str, leg_forms.Form]:
            return {f.unit_id(): f for f in leg_forms.every_form(GitTree(root, tip))}

        first = fx.commit({**queue_forms.TREE, "w/app/src/lib.rs": use, "scripts/run-ci.sh": "",
                           ".github/workflows/ci.yml": "jobs: {}\n", "scripts/lib/shape_runner.py": "",
                           "rust-toolchain.toml": ""})
        expect("every form of the tree is one of the tier's", set(forms_at(first)) == {plain, extra, app}, forms_at(first))

        # What is red after a landing: an item that changes a file a red names, one that does not, and a commit of the
        # integrator's own.
        def made(tree: str, *parents: str) -> str:
            return git(root, "commit-tree", *(word for p in parents for word in ("-p", p)), "-m", "Merge", f"{tree}^{{tree}}",
                       env=FIXTURE_COMMIT_ENV).decode().strip()

        breaks = fx.commit({"w/engine/src/lib.rs": "//! two\n" + lib})
        words = fx.commit({"docs/x.md": "words\n"})
        one = made(breaks, first, breaks)
        two = made(words, one, words)
        filed = made(words, two)
        came = landed([{"landing": two, "items": [8, 9], "over": [{"landing": one, "items": [7], "at": 1}]}])
        kept_items = {7: {"seq": 7, "branch": "its-branch"}, 8: {"seq": 8}}

        def items_of(landing: str) -> str:
            return said_items(landing, came, kept_items)

        # Red if a landing read with a later one's turn loses its items.
        expect("a landing's items are said by their numbers, with their branches where the queue keeps them",
               [items_of(at) for at in (one, two, filed)] == ["item 7 its-branch", "item 8, item 9", filed[:12]])
        passed = {"since": {"commit": two}, "green": {"commit": first}}
        expect("what a red came in with is the landing where one is left, the range where more are, and none it never passed before",
               [came_with({**passed, **more}, items_of) for more in ({"between": []}, {"between": [one]}, {"between": [], "green": None})]
               == ["item 8, item 9", f"one of 2 landings up to {two[:12]}", "never passed"])

        engine = "w/engine/src/lib.rs"

        def red_of(unit: str, said: str, at: str = first, name: str = SET, when: float = 1000.0) -> Red:
            return Red(name, unit, said, at, when, "never passed")

        for said, want in ((f"preflight: first error: error[E1]: no x --> {engine}:3:9", (f"error[E1]: no x --> {engine}:3", engine)),
                           ("error: far --> w/app/src/../../engine/src/lib.rs:3:9", (f"error: far --> {engine}:3", engine)),
                           ("runci_plan: C0 is red: leg a: FAIL two of one name", ("leg a: FAIL two of one name", "")),
                           # Red if two builds red for one cause are two lines of the table.
                           ("runci_plan: C1bnl is red, rows 24b1f6a5 of t.toml: leg a: FAIL two of one name", ("leg a: FAIL two of one name", "")),
                           ("run-ci: full log -> run-ci-1.log", ("C0: the run kept no reason", "")),
                           ("nondefault-tests: build a:b -> 17s", ("C0: the run kept no reason", "")), ("", ("C0: the run kept no reason", ""))):
            expect(f"the cause of {said!r}", cause_of(red_of("C0:x", said)) == want, cause_of(red_of("C0:x", said)))
        broken = f"preflight: first error: error: gone --> {engine}:3:"
        # Red if two builds red for one error are two causes, or two that only share a place, or say no place, are one.
        thread = "runci_plan: C1 is red: thread 'a::b' ({}) panicked at " + engine + ":3:1"
        expect("one error at one place is one cause, whatever run met it", cause_key(broken + "1") == cause_key(f"runci_plan: C1 is red: leg x.y: error: gone --> {engine}:3:9")
               != "" and cause_key(thread.format(1)) == cause_key(thread.format(22)) != "", (cause_key(broken + "1"), cause_key(thread.format(1))))
        expect("another error there is another, and one that names no place is none that two share", cause_key(broken + "1") != cause_key(f"error: lost --> {engine}:3:1")
               and [cause_key(said) for said in ("", "leg a: FAIL two", "run-ci: full log -> run-ci-1.log")] == [""] * 3)
        # Red if a red stands for main while its cause is seen mended, or is taken for mended by a pass no landing after its answer gave.
        marked = passes_of({SET: {"units": {app: {"green": {"commit": two, "stamp": f"s{RED_MARK}{cause_key(broken + '1')}"}}, plain: {"green": {"commit": two, "stamp": "s"}},
                                            extra: {"red": [{"commit": two, "stamp": f"s{RED_MARK}{cause_key(broken + '1')}"}]}}}})
        expect("a unit asked for by its cause that passed says so, and no other", marked == {cause_key(broken + "1"): [(app, two)]}, marked)
        same = [red_of(unit, broken + "1", at) for unit, at in (("C0:x", first), ("C0:y", one), ("C0:z", two), ("C0:w", filed), ("C0:v", "0" * 40), ("C0:u", ""))]
        same.append(red_of("C0:t", "error: lost --> a/b.rs:1", first))
        folded = mended(root, same, marked)
        expect("the reds of its cause answered before it are mended, and none answered at it, after it, where nothing says when, or for another",
               folded == dict.fromkeys(same[:2], (app, two)), folded)
        expect("they are said in a line a cause", mended_lines(folded)[2:] == [f"error: gone --> {engine}:3 | 2 | {app} passed at {two[:12]}"]
               and mended_lines(folded)[0].startswith("2 unit(s) of 1 mended cause(s)") and mended_lines({}) == [], mended_lines(folded))
        told = table(root, [red_of("C0:x", broken + "1"), red_of(app, broken + "9"), red_of("C0:y", "FAIL y"), red_of("C1bnl:z", "", name=LANES_SET)],
                     filed, 1000.0 + 7200, items_of)
        # Red if a unit of one cause is a line of its own, or an answer older than the landing that changed its file stands as main's.
        expect("a cause is one line, and the command asks for the cheapest of its units",
               told[:2] == [f"main={filed}", "4 red unit(s) of 3 cause(s); 2 as main is, for all that is known:"]
               and told[-1] == f"error: gone --> {engine}:3 | 2 | {first[:12]}, 2.0 h ago | never passed | item 7 its-branch | "
                               f"bx --checks {SET} --at $main --unit {app} -- python3 scripts/lib/postsubmit_forms.py --plan --unit {app}", told)
        expect("one whose file changed after its answer stands apart, below", len(told) == 8 and told[5].startswith("1 answered before a landing")
               and "not named" in told[4] and "--plan-lanes" in told[3], told)
        told = table(root, [red_of(app, broken, two), red_of("C0:x", "FAIL docs/x.md:1", "0" * 40, "another-set", 0.0)], filed, 2000.0, items_of)
        expect("one judged after it stands, and one at a commit this clone does not hold says so", len(told) == 5
               and any("| none |" in x for x in told) and any("not held here" in x and "not read here" in x
                                                               and x.endswith("bx --checks another-set --at $main --unit C0:x") for x in told), told)

        row = {"name": "item 5 (id5)", "tip": filed, "why": "it conflicts", "forms": [{"unit": app, "command": "c", "error": "e"}]}
        judged = {"items": {"id5": {**row, "state": queue_forms.UNJUDGED}, "id6": {**row, "state": queue_forms.RED}, "id7": {**row, "state": queue_forms.PASSED},
                            "old": {**row, "state": queue_forms.RED}},
                  "main": {extra: {"error": broken, "since": 900.0, "branch": "b", "item": "id1"}}}
        reds, lines = queue_reds(judged, dict.fromkeys(("id5", "id6", "id7"), {}), {})
        # Red if the verdicts of every item the queue ever held are said again.
        expect("of the queue's items the open ones that are red or not judged are said, and main's forms are reds of the table",
               reds == [Red(SET, extra, broken, "", 900.0, "b")] and lines[0].startswith("item 5 (id5): unjudged")
               and sum("does not compile" in x for x in lines) == 1, (reds, lines))
        expect("a form whose files moved since it was red is no red of main, and is said",
               queue_reds(judged, {}, {extra: "it moved"}) == ([], ["it moved"]), queue_reds(judged, {}, {extra: "it moved"}))
        expect("a form main's judge asks again at each main is as main is", "main as the queue judged it" in table(root, reds, filed, 1000.0, items_of)[3])

        # The hole. `turns` are oldest first.
        def turn(landing: str, name: str = SET, planned: bool = True, **end: object) -> dict:
            return {"n": 1, "set": name, "landing": landing, "items": [7], "planned": planned, **({"end": {"at": 4000, **end}} if end else {})}

        chain = [(filed, 5000), (two, 4000), (one, 3000)]
        late = 5000.0 + GRACE_SECS
        good = [turn(two, asked=2, passed=2)]
        expect("a landing past its hour with no turn is red, and one within it is not", holes(SET, good, chain, late) == []
               and [f"1 landing(s) of main have no turn of {SET}" in x for x in holes(SET, good, chain, late + 1)] == [True], holes(SET, good, chain, late + 1))
        told = holes(SET, [turn(one, asked=0)], chain, 4001.0 + GRACE_SECS)
        expect("the oldest landing that waits is the one the hour is counted from", len(told) == 1 and told[0].startswith("2 landing(s)"), told)
        # Red if the hours a turn takes are said to be a hole at each landing meanwhile, or a set whose turns ended is let wait.
        expect("while a turn runs the landings after its own wait for the next one", holes(SET, [turn(one)], chain, 1e9) == []
               == holes(SET, [turn(one, planned=False)], chain, 1e9) and holes(LANES_SET, [turn(one), turn(one, LANES_SET, asked=1)], chain, 1e9) != [])
        told = holes(SET, [turn(filed, planned=False, asked=0, why="its plan failed")], chain, late + 1)
        expect("one whose plan failed answers for no landing", len(told) == 2 and "no turn of" in told[1], told)
        told = holes(SET, [turn(two, asked=3, unanswered=["a"]), turn(filed, asked=0)], chain, late)
        expect("and stays so past a turn that had nothing to ask", len(told) == 1 and "1 of 3 unit(s)" in told[0], told)
        for end, want in (({"asked": 3, "unanswered": ["a", "b"]}, "2 of 3 unit(s): no cause was kept"),
                          ({"asked": 0, "why": "its plan failed"}, "0 of 0 unit(s): its plan failed")):
            told = holes(SET, [turn(filed, **end), turn(filed)], chain, late)
            expect(f"the last turn that ended is red where it left a unit without a verdict: {want}", len(told) == 1 and told[0].endswith(want), told)
        expect("a red answer is an answer", holes(SET, [turn(filed, asked=1, failed=["a"])], chain, late) == [])
        both = [turn(filed, name, asked=1, passed=1) for name in SETS]
        doc = {"items": [], "after": {"turns": list(both), "red": []}}
        expect("with nothing red one line says so", len(show(root, doc, chain, late)) == 1 and not show(root, doc, chain, late)[0].startswith("RED"))
        doc["after"]["turns"].append(turn(filed, "another-set", asked=1, why="x"))
        expect("each set judged after a landing is said, not these alone", "another-set" in show(root, doc, chain, late)[0])
        doc["after"]["red"].append({"set": "another-set", "unit": "C0:x", "since": {"commit": filed}, "between": [], "green": {"commit": one}})
        expect("and its red units", any("1 red unit(s)" in x for x in show(root, doc, chain, late)))
        a_red = {"set": SET, "unit": app, "said": broken + "1", "since": {"commit": first}, "between": [], "green": None}
        of_two = {"items": [], "after": {"turns": both, "red": [a_red, {**a_red, "unit": plain, "since": {"commit": two}}]}}
        told = show(root, of_two, chain, late, passed=marked)
        expect("a red whose cause is mended is counted apart from those of main", any(x.startswith("1 red unit(s) of 1 cause(s)") for x in told)
               and any(x.startswith("1 unit(s) of 1 mended cause(s)") for x in told), told)
        expect("and with nothing that passed both are red", any(x.startswith("2 red unit(s) of 1 cause(s)") for x in show(root, of_two, chain, late)))
        doc["after"]["red"][-1]["said"], doc["items"] = f"{engine}:1:2: x", [{"seq": 7, "id": "id7", "commit": breaks, "branch": "its-branch", "state": "landed"}]
        doc["after"]["red"][-1].update(since={"commit": first}, last={"commit": first}, green=None)
        doc["after"]["turns"] = [{**t, "landing": filed} for t in both]
        expect("a landing no turn is kept of is known by the commit it merged", any("| item 7 its-branch |" in x for x in show(root, doc, chain, late)),
               show(root, doc, chain, late))
        # Red if a unit nothing asks for any more is a red of main for ever, or if one main has is taken for such a unit.
        mains = fx.commit({row_table.LEGS_TABLE: row_table.legs_text(["app|hook|||"])})
        leg = row_table.legs(row_table.parse(row_table.legs_text(["app|hook|||"])))[0]
        stands = [(LANES_SET, f"{LANES[1]}:x"), (SET, app), (SET, f"C1bnl:{row_table.leg_part(leg.name)}"), (SET, f"{WAITING_LANES[0]}:a.b")]
        for name, unit in stands:
            expect(f"{unit} is a red of {name} while main has it", not dropped(root, {"set": name, "unit": unit}, mains))
        lost = [(SET, f"{LANES[1]}:x"), (SET, "form:gone.00000000"), (SET, "C1bnl:gone"), (LANES_SET, f"{gate_turn.LANE}:x")]
        for name, unit in lost:
            expect(f"{unit} is none of {name} once main has it no more", dropped(root, {"set": name, "unit": unit}, mains))
        moved_to = stands[2][1]
        expect("a leg the forms' set holds red is none once the legs' set has answered it, and its own red stands",
               [dropped(root, {"set": name, "unit": moved_to}, mains, frozenset({moved_to})) for name in (SET, LEGS_SET)] == [True, False])
        reds = [{"set": name, "unit": unit, "since": {"commit": filed}, "green": None} for name, unit in [*stands, *lost]]
        told = show(root, {"items": [], "after": {"turns": both, "red": reds}}, [(mains, 5000), *chain], late)
        expect("they are counted and not said to be red", any(x.startswith(f"{len(stands)} red unit(s)") for x in told)
               and told[-1].startswith(f"{len(lost)} unit(s) red once") and not any("gone" in x for x in told[:-1]), told)
        # Red if a gate is not in the table by its own name, or is laid at the landing its unit turned red with for another.
        unit = f"{gate_turn.UNIT}:0"
        both_red, one_red = (gate_turn.last_line(of, 9) for of in ({"a_gate": f"FAIL {engine}:3", "b_gate": "FAIL b"}, {"a_gate": "FAIL a"}))
        marks = {"green": {"commit": first}, "red": [{"commit": one, "said": one_red}, {"commit": two, "said": both_red}]}
        gate = Red(GATES_SET, unit, both_red, two, 1000.0, "its unit's")
        expect("each gate of a unit came in with the landing that made it red",
               [(red.leg, red.came) for red in gates_of(root, gate, marks, items_of)] == [("a_gate", "item 7 its-branch"), ("b_gate", "item 8, item 9")],
               gates_of(root, gate, marks, items_of))
        never = [red.came for red in gates_of(root, gate, {"red": marks["red"][1:]}, items_of)]
        expect("one that never passed says so, and one not in the account what its unit's says", never == ["red since the first answer"] * 2
               and gates_of(root, gate, {}, items_of)[0].came == "its unit's", never)
        skipped = {**marks, "red": [{"commit": two, "said": one_red}]}
        expect("more landings than one are a range", gates_of(root, gate._replace(said=one_red), skipped, items_of)[0].came == f"one of 2 landings up to {two[:12]}")
        expect("a unit that names no gate is one red", gates_of(root, gate._replace(said="gates: x was not judged"), marks, items_of)[0].leg == "")
        shown = show(root, {"items": [], "after": {"turns": both, "red": [{"set": GATES_SET, "unit": unit, "said": both_red, "since": {"commit": one},
                                                                             "last": {"commit": two}, "green": {"commit": first}, "between": []}]}},
                     chain, late, gates={unit: marks})
        expect("the table names both and asks for their unit", any(x.startswith("2 red unit(s) of 2 cause(s)") for x in shown)
               and any(x.startswith("b_gate: FAIL b | 1 |") and x.endswith(f"--plan-gates --unit {unit}") for x in shown), shown)
        with contextlib.redirect_stdout(io.StringIO()) as out:
            codes = [print_gates(root, env, lambda: [{"name": unit}, {"name": "gates:1"}], names) for env, names in (
                ({}, ()), ({}, ("gates:1",)), ({TIP_ENV: two, KNOWN_ENV: os.devnull}, ()), ({TIP_ENV: two, KNOWN_ENV: os.devnull, UNIT_ENV: unit}, ()))]
        expect("a turn asks every unit of the gates, and a question by name that one", codes == [EXIT_OK] * 4 and [json.loads(x)["name"] for x in
               out.getvalue().splitlines()] == [unit, "gates:1", "gates:1", unit, "gates:1", unit], out.getvalue())
        with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()):
            kept = Path(root, "known-gates")
            kept.write_text("\n".join(json.dumps({"unit": name, "last": {"verdict": "fail", "commit": "c", "at": 1, "stamp": stamp}})
                                      for name, stamp in (("gates:a", "s"), ("gates:b", "s"))), encoding="utf-8")
            code = print_gates(root, {TIP_ENV: two, KNOWN_ENV: str(kept)}, lambda: [
                {"name": "gates:a", "stamp": "s"}, {"name": "gates:b", "stamp": "t"}, {"name": "gates:0"}])
        expect("a turn leaves out the unit answered at its stamp, a red one too", code == EXIT_OK and [
            json.loads(x)["name"] for x in out.getvalue().splitlines()] == ["gates:b", "gates:0"], out.getvalue())
        # Red if a build two landings broke between them is a line among the others, or names the landing it came in with alone.
        told = show(root, {"items": [], "after": {"turns": [{**t, "landing": two, "items": [8], "over": [{"landing": one, "items": [7], "at": 1}]} for t in both],
                                                  "red": [{"set": COMPILES_SET, "unit": "compile:app", "said": broken + "1", "since": {"commit": two},
                                                           "green": {"commit": first}, "between": []}]}}, chain, late)
        expect("a build two landings broke between them is said first, by its first error",
               told[0].startswith(f"RED: main does not compile: error: gone --> {engine}:3 | compile:app | with item 8 | after ")
               and told[0].endswith(f"{PLANS[COMPILES_SET]} --unit compile:app"), told)
        expect("a set no turn was taken of is red", show(root, {"after": {"turns": [], "red": []}}, chain, 0.0)
               == [f"RED: no turn of {name} was taken" for name in SETS])
        # Red if the account is read through a ref of the clone, which another landing of it may hold.
        with Fixture() as far:
            for said in ("one", "two"):
                git(far.root, "update-ref", ACCOUNT_REF, far.commit({"after.json": json.dumps({"said": said})}))
                if said == "one":
                    git(root, "remote", "add", preflight.REMOTE, str(far.root))
                before = git(root, "for-each-ref")
                got = account_here(root)
                expect("the account is the remote's own, and no ref is written", got == {"said": said} and git(root, "for-each-ref") == before, got)
            git(far.root, "update-ref", "-d", ACCOUNT_REF)
            try:
                got = account_here(root)
            except GitError as err:
                got = str(err)
            expect("a remote that holds none is not read as an empty one", isinstance(got, str), got)
            git(root, "remote", "remove", preflight.REMOTE)
        git(root, "update-ref", f"refs/remotes/{preflight.REMOTE}/{preflight.TARGET}", filed)
        for queue, want in (((None, "bx ended 2"), "was not read (bx ended 2)"), (({"after": None, "unread": {"the sets": "no ref"}}, ""), "the sets: no ref"),
                            (({}, ""), "it holds none"), (({"after": {}}, ""), "does not read"), (({"after": {"turns": both, "red": []}}, ""), "is red;")):
            with contextlib.redirect_stdout(io.StringIO()) as out:
                code = print_show(root, late, lambda _root, queue=queue: queue)
            # Red if a record nobody could read is printed as nothing red.
            expect(f"the queue's answer {want!r} is said", code == EXIT_OK and want in out.getvalue()
                   and ("RED" in out.getvalue()) == (want != "is red;"), out.getvalue())

        # What the set of builds asked. Red if a turn older than the day counts, the wait is counted from the newest of the
        # landings a turn answers, or a red a later turn passed is a number without its name.
        def built(at: float, asked: int, over: list[float] | None = None, **end: object) -> dict:
            return {"set": COMPILES_SET, "landing": f"{int(at):040d}", "at": at, "landed_at": at - 50, "over": [{"at": since} for since in over or []],
                    "end": {"at": at + 60, "asked": asked, **end}}

        day = 10 * DAY_SECS
        some = [built(day - 2 * DAY_SECS, 99), built(day - 300, 1, failed=["compile:app"]), built(day - 200, 2, [day - 400]),
                {**built(day - 100, 0), "end": None}, {**built(day - 100, 50), "set": SET}]
        expect("the builds of the last day are said with their reds and their wait", lately(some, day)
               == f"{COMPILES_SET}, the last day: 3 turn(s) asked 3 build(s), 1 red (compile:app at {'0' * 12}); from a landing to its answer 260 s "
                  "in the middle and 260 s at most", lately(some, day))
        two = [{**built(day - 90, 1, failed=["compile:app", "compile:a"]), "landing": "a" * 40}, {**built(day - 50, 1, failed=["compile:app"]), "landing": "b" * 40},
               {**built(day - 9, 1, passed=1), "landing": "c" * 40}]
        expect("each red is named with its landings, though the unit passed since",
               f", 3 red (compile:a at {'a' * 12}; compile:app at {'a' * 12},{'b' * 12});" in lately(two, day), lately(two, day))
        expect("hours that are all bx keeps are no day", lately(some[1:2], day).startswith(f"{COMPILES_SET}, the last 5 min, which is what bx keeps: "),
               lately(some[1:2], day))
        with contextlib.redirect_stdout(io.StringIO()) as out:
            print_show(root, day, lambda _root: (None, "x"), lambda _root: {"turns": some, "sets": {}, "format": ACCOUNT_FORMAT})
        expect("and what is printed has the line, read of bx's account", f"\n  {lately(some, day)}\n" in out.getvalue(), out.getvalue())
        expect("with no turn kept it says that", lately([], day) == f"{COMPILES_SET}: no turn is kept")

        # A plan started by a service. Red if it has no compiler where its account has one: 23 turns in a row of
        # 2026-12-25 ended so and judged nothing.
        account = root / "account"
        found = account / ".cargo" / "bin" / "rustc"
        found.parent.mkdir(parents=True)
        found.write_text("#!/bin/sh\n", encoding="utf-8")
        found.chmod(0o755)
        bare = {"PATH": "/nowhere"}
        account_cargo(bare, account)
        expect("a plan with no rustc on its PATH has the account's", bare["PATH"] == f"/nowhere{os.pathsep}{found.parent}", bare)
        said_once, had, none = dict(bare), {"PATH": str(found.parent)}, {"PATH": "/nowhere"}
        account_cargo(bare, account)
        account_cargo(had, root / "another")
        account_cargo(none, root / "another")
        expect("one that has one, or whose account has none, is left as it is",
               bare == said_once and had == {"PATH": str(found.parent)} and none == {"PATH": "/nowhere"}, (bare, had, none))
        elsewhere = {"PATH": "/nowhere", "CARGO_HOME": str(account / ".cargo")}
        account_cargo(elsewhere, root / "another")
        expect("and CARGO_HOME says where the account's is", elsewhere["PATH"].endswith(str(found.parent)), elsewhere)

        # The plan of a turn bx takes. Three packages wait: `b` longest, one of its units never answered.
        def line(unit: str, **more: object) -> str:
            return json.dumps({"unit": unit, **more})

        def pass_at(at: object, stamp: str = "s", **more: object) -> dict:
            return {"last": {"verdict": "pass", "commit": "c", "at": at, "stamp": stamp, **more}}

        looked: list[list[str]] = []

        def stamps_of(units: list[str]) -> dict[str, str]:
            looked.append(units)
            return {u: "s2" if u.endswith("!") else "s" for u in units}

        def judged_of(text: str, units: str, called: str = "", most: int = 9) -> list[str]:
            looked.clear()
            every_one = {u: u[0] for u in units.split()}
            return [u for u, _ in to_judge(known_units(text), every_one, called.split(), stamps_of, most)]

        rows_known = "\n".join([line("a1", **pass_at(50)), line("a2!", **pass_at(60)), line("b1", **pass_at("1970-01-01T00:00:40Z")),
                                line("c1!", **pass_at(70), red_since="x"), line("d1", red_since="x"), line("", **{"last": None})]) + "\n\n"
        got_units = judged_of(rows_known, "a1 a2! b1 b2 c1! d1", "a2! a1 zz")
        # Red if a unit answered at its stamp is judged again, one a landing calls or a red is left out or put behind
        # those that wait, or a unit no longer of the tree is asked for.
        expect("what the landing calls, then the red, then the package that waited longest", got_units == ["a2!", "d1", "c1!", "b2"]
               and known_units(rows_known)["b1"].at == 40.0, (got_units, looked))
        expect("a red answered at its stamp stays the red it is", judged_of(line("a1", **pass_at(1), red_since="x"), "a1") == [])
        expect("a run that read past its inputs answers for no stamp",
               judged_of(line("a1", **pass_at(1, whole_tree=True)), "a1") == ["a1"])
        # Red if what a turn could not finish is dropped.
        for stamp in ("s", ""):
            text = line("a1", asked={"commit": "c", "state": "unanswered", "stamp": stamp})
            expect(f"a unit unanswered at {stamp or 'no stamp'} is judged", judged_of(text, "a1", "", 0) == ["a1"] == judged_of(text, "a1", "a1", 0))
        expect("an unanswered unit answered since at its stamp is not judged again",
               judged_of(line("a1", **pass_at(1), asked={"commit": "c", "state": "unanswered"}), "a1") == [])
        # Red if the cut reaches what must be judged, or looks at more packages than it has room for.
        many = "b1 b2 b3 c1 c2 c3"
        expect("the cut is of the waiting alone, in the order they wait",
               judged_of(line("c3", red_since="x"), many, "c1 c2", 2) == ["c1", "c2", "c3", "b1", "b2"] and looked[1:] == [["b1", "b2", "b3"]],
               looked)
        expect("the package waiting longest is first, whatever its name",
               judged_of("\n".join(line(u, **pass_at(t)) for u, t in (("a1!", 50), ("b1!", 40), ("c1!", 10))), "a1! b1! c1!") == ["c1!", "b1!", "a1!"])
        # Red if a package whose units are all answered ends the look, or each package is asked of the reader alone.
        quiet_known = "\n".join(line(u, **pass_at(n)) for n, u in enumerate("a1 b1 c1 d1 e1 f1 g1".split()))
        expect("what is answered is looked past, twice as many each time",
               judged_of(quiet_known + "\n" + line("h1!", **pass_at(99)), "a1 b1 c1 d1 e1 f1 g1 h1!", "", 1) == ["h1!"]
               and [len(x) for x in looked] == [1, 2, 4, 1], looked)
        expect("with no room none that waits is looked at", judged_of("", many, "", 0) == [] and looked == [], looked)

        def front_of(many: int) -> list[str]:
            return [f"f{n}" for n in range(many)]

        def in_front(text: str, units: str, ahead: str, most: int, called: str = "") -> list[str]:
            return [u for u, _ in to_judge(known_units(text), {u: u[0] for u in units.split()}, called.split(), stamps_of, most, ahead.split())]

        # Red if a leg a change reaches by another name waits behind the oldest, or takes every place there is.
        old_first = "\n".join(line(u, **pass_at(t)) for u, t in (("a1!", 1), ("b1!", 9), ("c1!", 5)))
        expect("what goes before those that wait is in front of the oldest, in its order",
               in_front(old_first, "a1! b1! c1!", "b1! c1! zz", 3) == ["b1!", "c1!", "a1!"])
        # Red if the answered ones among them end the look, or all of them are looked at for a few places.
        still = "\n".join(line(u, **pass_at(5)) for u in front_of(2 * AHEAD + 10))
        expect("the answered are looked past, some at a time", in_front(still, *[" ".join([*front_of(2 * AHEAD + 10), "z1"])] * 2, 1) == ["z1"]
               and [len(x) for x in looked[-2:]] == [2 * AHEAD, 11], looked[-2:])
        front = front_of(AHEAD + 5)
        rest_known = "\n".join([line("w1", **pass_at(1, "x")), *(line(u, **pass_at(5, "x")) for u in front)])
        expect("and leaves the rest of the places to them",
               [u[0] for u in in_front(rest_known, " ".join(["w1", *front]), " ".join(front), AHEAD + 1)] == ["f"] * AHEAD + ["w"])
        expect("one that is called is not counted for a place", in_front("", "a1 b1 c1", "a1 b1", 1, "a1") == ["a1", "b1"])
        expect("with no room none of them is looked at", in_front("", "a1", "a1", 0) == [])
        # Red if a turn takes every form its landings ask for, if a red or one that is answered takes a place of theirs, or if one
        # past them is not among those that wait.
        def in_turn_of(text: str, units: str, called: str, most: int, front: int) -> list[str]:
            return [u for u, _ in to_judge(known_units(text), {u: u for u in units.split()}, called.split(), stamps_of, most, front=front)]

        ranked_known = "\n".join([line("a1", **pass_at(1)), line("e1!", **pass_at(1), red_since="x"), line("c1!", **pass_at(9)), line("d1!", **pass_at(2))])
        expect("the first of what the landings ask for are judged, and the reds",
               in_turn_of(ranked_known, "a1 b1! c1! d1! e1!", "a1 b1! c1! d1! e1!", 0, 1) == ["b1!", "e1!"], looked)
        expect("one past them is among those that wait, the oldest answer first",
               in_turn_of(ranked_known, "a1 b1! c1! d1! e1!", "a1 b1! c1! d1! e1!", 1, 1) == ["b1!", "e1!", "d1!"])
        # Red if a turn asks for each unit red for one cause, if the others are asked for before one of them passed, or if they
        # are not once it did.
        def of_cause(*rows: str, called: str = "", by_cause: bool = True) -> list[str]:
            return [u for u, _ in to_judge(known_units("\n".join(rows)), dict.fromkeys(("a1!", "b1!", "c1!", "d1!", "e1"), "p"), called.split(), stamps_of, 0,
                                           by_cause=by_cause)]

        def red_at(unit: str, at: int, said: str, commit: str = "c") -> str:
            return line(unit, last={"verdict": "failed", "commit": commit, "at": at, "stamp": "s", "lines": ["x", said]}, red_since="x")

        gone_there, lost_there = "error: gone --> a/b.rs:3:1", "error: lost --> a/b.rs:9:1"
        three = [red_at("a1!", 5, gone_there), red_at("b1!", 4, gone_there), red_at("c1!", 6, lost_there), red_at("e1", 1, gone_there)]
        expect("of the reds of a cause the one that waited longest is asked for, of those whose files moved", of_cause(*three) == ["b1!", "c1!"], of_cause(*three))
        expect("or the one a landing asks for", of_cause(*three, called="a1!") == ["a1!", "c1!"], of_cause(*three, called="a1!"))
        expect("a set that does not ask by cause asks for each", of_cause(*three, by_cause=False) == ["b1!", "a1!", "c1!"])
        key = cause_key(gone_there)
        for what, at, commit, stamp, want in (("once one passed at a later landing the others are", 9, "d", f"s{RED_MARK}{key}", ["b1!", "a1!", "c1!"]),
                                              ("a pass before they were red says nothing", 3, "d", f"s{RED_MARK}{key}", ["b1!", "c1!"]),
                                              ("nor one at the commit they were red at", 9, "c", f"s{RED_MARK}{key}", ["b1!", "c1!"]),
                                              ("nor one asked for with no cause", 9, "d", "s", ["b1!", "c1!"])):
            rows_there = [*three, line("d1!", last={"verdict": "passed", "commit": commit, "at": at, "stamp": stamp})]
            expect(what, of_cause(*rows_there) == want, of_cause(*rows_there))
        unsaid = [red_at(u, n, "leg x: FAIL y") for n, u in enumerate(("a1!", "b1!"))]
        expect("reds that name no place are each asked for", of_cause(*unsaid) == ["a1!", "b1!"], of_cause(*unsaid))
        expect("the mark of a stamp is none of the stamp", of_cause(line("e1", last={"verdict": "passed", "commit": "c", "at": 1, "stamp": f"s{RED_MARK}{key}"}), called="e1") == [])
        # Red if a form the landings ask for behind the first at every turn is never judged: here every file moves at every
        # turn, and the forms are ranked alike in each.
        sixty = [f"x{n:02}" for n in range(60)]
        answered: dict[str, float] = {}
        for turn_at in range(1, 7):
            before = {u: Last("old", at) for u, at in answered.items()}
            took = to_judge(before, {u: u for u in sixty}, sixty, lambda us: dict.fromkeys(us, "new"), 10, front=10)
            answered.update((u, float(turn_at)) for u, _ in took)
        expect("one that is past the first at every turn is answered in its turn", set(answered) == set(sixty), sorted(set(sixty) - set(answered)))
        for bad in ("cut", "[]", '{"last": {}}', '{"unit": "a", "last": {"stamp": "s"}}', '{"unit": "a", "asked": {"state": "lost"}}'):
            try:
                known_units(line("ok") + "\n" + bad)
                expect(f"{bad} is refused", False)
            except ValueError as err:
                expect(f"{bad} is refused by its line", "line 2" in str(err), err)

        legs_now = row_table.legs_text(["app|hook|||", "engine|hook|extra||", "engine|hook|extra,@env:WZ_A=1|other|", "engine|hook|extra|some|"])
        based = fx.commit({"w/engine/src/lib.rs": lib, row_table.LEGS_TABLE: legs_now})
        tip = fx.commit({"w/app/src/lib.rs": "//! four\n" + use})
        leg_units = {unit: legs[0].tokens for unit, legs in legs_of(GitTree(root, tip)).items()}
        lane_units = {f"{lane}:{part}" for lane in LANES for part in ("one", "two")}
        lane_asks: list[list[str]] = []

        def lane_rows(ids: list[str]) -> list[dict]:
            lane_asks.append(ids)
            names = sorted(lane_units) if ids == list(LANES) else [i for i in ids if i not in LANES]
            return [{"id": n, "unit": {"name": n, "argv": ["run", n]}, "digest": "d" + n} for n in names]

        listed_parts = ["app.x", "app.y", "engine.extra"]

        def parts_of(lane: str) -> list[str]:
            expect("a lane whose parts wait is one the planner parts", lane in runci_plan.PARTED_LANES)
            return listed_parts

        def called_by(units: list[str]) -> Callable[[str], leg_forms.Report]:
            def report_of(span: str) -> leg_forms.Report:
                expect("the change read is the one since the last turn's", span == f"{based}..{tip}", span)
                return leg_forms.Report([(f, 1) for u, f in forms_at(tip).items() if u in units], {}, set(), [], {}, [], 0)
            return report_of

        planned = {u["name"]: u for u in plan(root, based, tip, {}, lane_rows, parts_of, called_by([extra]), len(leg_units))}
        # Red if a leg of a form the landing asks for is not run with it, or one of another form is.
        expect("a landing's forms, the legs built in them, those of a changed package, and no lane", set(planned)
               == {extra, *leg_units}, planned)
        # Where the form `--features advanced,tables-on-use` stood in what the landing bd451fe66a8 asked for; main got it not
        # compiling. Red if a turn's plan is cut where the compile of the queue's tip is.
        crowded = leg_forms.Report([*((leg_forms.Form("w", f"n{n}", f"p{n}", ()), 9) for n in range(leg_forms.LAND_FIRST + 3)),
                                    (forms_at(tip)[extra], 3)], {}, set(), [], {}, [], 0)
        expect("the last form of a landing's list is asked for, however long it is, where nothing says how many a turn takes",
               extra in {u["name"] for u in plan(root, based, tip, {}, lane_rows, parts_of, lambda _span: crowded, 0)})
        told_of: list[str] = []
        of_front = [u["name"] for u in plan(root, based, tip, {}, lane_rows, parts_of, called_by([plain, extra, app]), 0, tell=told_of.append, of=(SET,), front=1)]
        expect("and a turn of so many forms takes those", len(of_front) == 1 and any("the first 1 whose files moved go now" in x for x in told_of)
               and told_of[-1] == "1 form(s) are asked for", (of_front, told_of))
        expect("the two legs of that form are one unit, and the one of another environment is its own",
               sorted(leg_units.values()) == [(), ("@env:WZ_A=1", "extra"), ("extra",)], leg_units)
        tree_now = GitTree(root, tip)
        by_leg_unit = next(u for u, tokens in leg_units.items() if tokens == ("extra",))
        expect("a line is the form's unit with its key, or the leg's with its digest",
               planned[extra] == {**leg_forms.unit(forms_at(tip)[extra], tree_now), "cache": True, "stamp": leg_forms.read_key(forms_at(tip)[extra], tree_now)}
               and planned[by_leg_unit] == {"name": by_leg_unit, "argv": ["run", by_leg_unit], "stamp": f"d{by_leg_unit}"},
               planned)
        same = known_units("\n".join(line(n, **pass_at(9, str(u["stamp"]))) for n, u in planned.items()))
        expect("a turn over what is answered asks for nothing", plan(root, based, tip, same, lane_rows, parts_of, called_by([extra]), 0) == [])
        expect("with room every unit of the tree is reached", {u["name"] for u in plan(root, tip, tip, {}, lane_rows, parts_of, called_by([]))}
               == {*forms_at(tip), *leg_units, *(f"{WAITING_LANES[0]}:{p}" for p in listed_parts)})
        part_red = known_units(line(f"{WAITING_LANES[0]}:app.y", red_since="x") + "\n" + line(f"{WAITING_LANES[0]}:gone.z", red_since="x"))
        expect("a red part of a lane no landing asks for is asked for, and one the tree lacks is not",
               {u["name"] for u in plan(root, tip, tip, part_red, lane_rows, parts_of, called_by([]), 0)} == {f"{WAITING_LANES[0]}:app.y"})

        # The set of the lanes. Red if a part answered at its stamp is asked again, one that moved, is red or got no answer is
        # not, or a second turn is asked while one runs.
        def lanes_of(known_text: str) -> tuple[list[str], str]:
            told: list[str] = []
            return [u["name"] for u in plan_lanes(tip, known_units(known_text), lane_rows, told.append)], told[0]

        every_lane = sorted(lane_units)
        done, moved_on, unanswered, late = every_lane[:4]
        answered_all = {u: line(u, **pass_at(9, f"d{u}")) for u in every_lane}
        expect("with nothing known the lanes' turn asks for every part", sorted(lanes_of("")[0]) == every_lane, lanes_of(""))
        expect("a line of it is the lane's unit with its digest, and says nothing of a cache", plan_lanes(tip, {}, lane_rows)[0]
               == {"name": done, "argv": ["run", done], "stamp": f"d{done}", "rank": 1, **({"exclusive": list(shares_of(done))} if shares_of(done) else {})}, plan_lanes(tip, {}, lane_rows)[0])
        # Red if a lane that waited longest is given out after another, one never answered among them, or two parts of one lane apart.
        def ranked(known_text: str) -> dict[str, int]:
            return {u["name"]: u["rank"] for u in plan_lanes(tip, known_units(known_text), lane_rows)}

        by_lane = {name: [u for u in every_lane if ledger.split_id(u)[0] == name] for name in LANES}
        by_lane = {name: units for name, units in by_lane.items() if units}
        in_table = list(by_lane)
        ages = {u: len(by_lane) - at for at, name in enumerate(in_table) for u in by_lane[name]}
        old_stamps = "\n".join(line(u, **pass_at(at, "old")) for u, at in ages.items())
        expect("the lane whose answer is the oldest is given out first, and its parts together",
               ranked(old_stamps) == {u: at - 1 for u, at in ages.items()}, ranked(old_stamps))
        with_parts = next(name for name, units in by_lane.items() if len(units) > 1)
        one_late = "\n".join(line(u, **pass_at(at, "old")) for u, at in ages.items() if u != by_lane[with_parts][-1])
        expect("a lane with a part that never answered goes before every lane that did", {ranked(one_late)[u] for u in by_lane[with_parts]} == {0}, ranked(one_late))
        expect("where all waited alike they go in the order of the table", ranked("") == {u: in_table.index(ledger.split_id(u)[0]) for u in every_lane}, ranked(""))
        # Red if the planner's one name for every lane reaches a turn's line, a lane that shares nothing waits for another, or
        # two that share a directory run at once.
        planned_row = {"id": "C0s", "unit": {"name": "C0s", "argv": ["x"], "exclusive": [runci_plan.EXCLUSIVE]}}
        expect("a lane that shares nothing waits for no other", "exclusive" not in lane_line(planned_row, "s"), lane_line(planned_row, "s"))
        expect("nor does a leg, which has a target of its own", "exclusive" not in lane_line({**planned_row, "id": f"{next(iter(LEG_LANES))}:app.x"}, "s"))
        expect("one with no row holds the workspace's target", lane_line({**planned_row, "id": "C1x"}, "s")["exclusive"] == [ROOT_TARGET])
        expect("a part's own row is before its lane's", not set(shares_of("E19:upper-tester-wz")) & set(shares_of("E19:zenoh-edges"))
               and bool(set(shares_of("E19:upper-tester-wz")) & set(shares_of("C1ut"))))
        expect("each name is one bx takes", all(preflight_shapes.BX_NAME.fullmatch(name) for held in SHARES.values() for name in held), SHARES)
        runci_text = ("run_layer R layer_r || overall=1\nrun_layer S layer_s || overall=1\nrun_layer T layer_t || overall=1\n"
                      "layer_r() {\n    # cargo is not run\n    bash scripts/wz-verify.sh g\n    _made\n}\n_made() {\n    bash scripts/a.sh\n}\n"
                      "layer_s() {\n    cargo test\n}\nlayer_t() {\n    python3 scripts/t.py\n}\n")
        files = {"scripts/a.sh": "bash scripts/b.sh\n", "scripts/b.sh": "true\n", "scripts/t.py": 'run(["cargo", "test"])\n', "scripts/wz-verify.sh": "cargo build\n"}
        expect("a lane that builds nothing is asked for its row, and no other is",
               [f.split()[0] for f in shares_findings(runci_text, ["R", "S", "T"], files.get, {})] == ["R"])
        expect("what a script it reaches builds is its own", shares_findings(runci_text, ["R"], {**files, "scripts/b.sh": "cargo test\n"}.get, {}) == [])
        expect("a row says it, and one of no lane is named", shares_findings(runci_text, ["R"], files.get, {"R:part": (), "Q": ()}) == ["Q is no lane"])
        # Red if the report of upstream's tests stays on the machine that made it, or another lane's unit is asked for one.
        expect("a unit of the lane whose pass says no number leaves its report, and no other does",
               {u["name"]: u["artifacts"] for u in plan_lanes(tip, {}, lane_rows) if "artifacts" in u}
               == {f"Z8:{part}": LEFT["Z8"] for part in ("one", "two")}, plan_lanes(tip, {}, lane_rows))
        expect("the part that runs the examples leaves the report it writes",
               lane_line({**planned_row, "id": "Z8:examples"}, "s")["artifacts"] == ["target/z8-examples/report.tsv"])
        # The set of every other lane. Red if a lane that never answered waits behind one that did, a lane is cut, one answered at
        # its stamp takes a place, or a unit the tree lost keeps its lane the first of every turn.
        of_rest = {"R1": ["R1"], "R2": ["R2:a", "R2:b", "R2:c"], "R3": ["R3"], "R4": ["R4"]}
        of_tier, rest_asks = dict.fromkeys(of_rest, "presubmit"), []

        def rest_rows(ids: list[str]) -> list[dict]:
            rest_asks.append(ids)
            return [{"id": n, "unit": {"name": n, "argv": ["run", n]}, "digest": "d" + n}
                    for lane, names in of_rest.items() for n in names if lane in ids or n in ids]

        def rest_turn(known_text: str, places: int) -> tuple[list[str], list[list[str]], str]:
            told: list[str] = []
            rest_asks.clear()
            got = plan_rest(tip, known_units(known_text), of_tier, rest_rows, places, told.append)
            return [u["name"] for u in got], [*rest_asks], told[0]

        aged = {"R1": 5, "R2:a": 2, "R2:b": 3, "R3": 9, "R4": 1}
        old = "\n".join(line(u, **pass_at(at, "older")) for u, at in aged.items())
        expect("of the other lanes those never judged are first, a parted one whole, and no more are read than have room",
               rest_turn("", 2) == (["R1", "R2:a", "R2:b", "R2:c"], [["R1", "R2"]], "4 of 4 lane(s) never judged here"), rest_turn("", 2))
        expect("of those never judged the named ones begin, in their order, and a name is none before an older answer",
               [plan_rest(tip, known_units(text), of_tier, rest_rows, 1, first=("R4", "R3"))[0]["name"] for text in ("", old)] == ["R4", "R4"]
               and plan_rest(tip, known_units(old), of_tier, rest_rows, 1, first=("R3",))[0]["name"] == "R4")
        expect("then the one whose last answer is oldest", rest_turn(old, 1)[0] == ["R4"] and rest_turn(old, 2)[0] == ["R4", "R2:a", "R2:b", "R2:c"],
               rest_turn(old, 2))
        expect("a unit the tree lost does not hold its lane the oldest", rest_turn(old + "\n" + line("R3:gone", **pass_at(0.5, "older")), 1)[0] == ["R4"])
        stood = "\n".join([line("R4", **pass_at(1, "dR4")), *(line(u, **pass_at(9, "older")) for u in ("R1", "R2:a", "R2:b", "R2:c", "R3"))])
        expect("one answered at its stamp takes no place, and the next is looked at", rest_turn(stood, 1)[:2] == (["R1"], [["R4"], ["R1", "R2"]]),
               rest_turn(stood, 1))
        expect("with all of them answered at their stamps none is asked for",
               rest_turn("\n".join(line(n, **pass_at(9, "d" + n)) for names in of_rest.values() for n in names), 3)[0] == [])
        # Red if a lane a landing broke waits behind every lane never judged, or those behind it get no place.
        two = "\n".join([line("R1", **pass_at(1, "older")), line("R3", **pass_at(9, "older"))])
        expect("half of the places are of the answered lanes that moved, the one longest unanswered first", rest_turn(two, 2)[0] == ["R1", "R2:a", "R2:b", "R2:c"],
               rest_turn(two, 2))
        of_tier["R1"] = "postsubmit"
        expect("of these one that gates a landing is before one that does not", rest_turn(two, 2)[0][0] == "R3", rest_turn(two, 2))
        of_tier["R1"] = "presubmit"
        stands = "\n".join([line("R1", **pass_at(1, "dR1")), line("R3", **pass_at(9, "dR3"))])
        expect("with none of these moved the places are the others'", rest_turn(stands, 4)[0] == ["R2:a", "R2:b", "R2:c", "R4"], rest_turn(stands, 4))
        expect("a lane of both halves is taken once", sorted(rest_turn(old, sys.maxsize)[0]) == sorted(n for names in of_rest.values() for n in names))

        # Red if a unit of over an hour holds a turn of the other lanes, is judged by no set, or by its own without end.
        long_ones = {name: LONG.pop(name) for name in list(LONG)}
        LONG.update({"R2:b": 7200, "R4": 7200})
        try:
            def long_turn(known_text: str, now: float = 9 + DAY_SECS) -> tuple[list[str], list[str]]:
                told: list[str] = []
                return [u["name"] for u in plan_long(tip, known_units(known_text), rest_rows, told.append, now)], told

            expect("a turn of the other lanes leaves it, and the others of its lane stand",
                   rest_turn("", 8)[0] == ["R1", "R2:a", "R2:c", "R3"], rest_turn("", 8))
            expect("the long units' own set asks for it", long_turn("") == (["R2:b", "R4"], []), long_turn(""))
            expect("and not at the stamp it was answered at", long_turn(line("R4", **pass_at(9, "dR4"))) == (["R2:b"], []))
            again, long_asked = line("R4", **pass_at(9, "older"), red_since="x"), {TIP_ENV: tip, KNOWN_ENV: os.devnull}
            expect("nor within a day of its answer, red or not, which is said", (long_turn(again), long_turn(again, 8 + DAY_SECS))
                   == ((["R2:b", "R4"], []), (["R2:b"], ["1 of 2 unit(s) of the long lanes were answered within the day"])), long_turn(again))
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()):
                codes = [print_long(root, env, rest_rows, now=9.0 + DAY_SECS) for env in (long_asked, {**long_asked, UNIT_ENV: "R4"}, {})]
            expect("its plan is printed as the forms' is, of one unit too, and by hand", codes == [EXIT_OK] * 3
                   and [json.loads(text)["name"] for text in out.getvalue().splitlines()] == ["R2:b", "R4", "R4", "R2:b", "R4"], out.getvalue())
            # Red if a lane named whole is judged by both sets, or by its own under the lane's name alone, which no unit has.
            LONG.pop("R2:b")
            LONG["R2"] = 7200
            expect("a lane named whole is asked for part by part, each by its own answer",
                   long_turn(line("R2:a", **pass_at(9, "older")), 8 + DAY_SECS)
                   == (["R2:b", "R2:c", "R4"], ["1 of 4 unit(s) of the long lanes were answered within the day"]), long_turn(""))
            expect("and the other lanes' set has none of them", rest_turn("", 8)[0] == ["R1", "R3"], rest_turn("", 8))
            expect("a red of it that the other lanes' set answered is no longer that set's",
                   [dropped(root, {"set": name, "unit": "R4"}, tip) for name in (REST_SET, LONG_SET)] == [True, False])
        finally:
            LONG.clear()
            LONG.update(long_ones)
        entry = lane_decl.LaneDecl("R1", "layer_r1", "D", "", (), (), (), "", "presubmit")
        every_kind = [entry, entry._replace(id="R2", cls="S"), entry._replace(id="R3"),
                      *(entry._replace(id=i) for i in (*LANES, *LEG_LANES, *WAITING_LANES, gate_turn.LANE, *NIGHT_LEAVES))]
        # Red if a lane another set or the night judges is judged twice, or one the night runs and does not answer is by none.
        expect("the other lanes are those no set here and no night answers",
               rest_of(every_kind, ["R3", *NIGHT_LEAVES]) == dict.fromkeys(("R1", *NIGHT_LEAVES), "presubmit"),
               rest_of(every_kind, ["R3", *NIGHT_LEAVES]))
        here = rest_here()
        # Red if a lane named here is no lane of the tree, so that a name says nothing.
        expect("of this tree there are some, the ones named here among them", len(here) > len(LANES) and {*NIGHT_LEAVES, *REST_FIRST} <= set(here), here)

        # Red if a unit of over an hour, or a lane of them, changes its name, so that no set judges the one of the new name apart.
        every_id = {lane.id for lane in lane_decl.parse((ROOT / lane_decl.DECL_PATH).read_text(encoding="utf-8"))[0]}
        expect("the long units are units or lanes of this tree, and a lane of one of them is none of the others",
               units_in(LONG, every_id, parts_here) | (every_id & set(LONG)) == set(LONG) and not set(LONG) & set(here), LONG)

        def script_here(path: str) -> str | None:
            return (ROOT / path).read_text(encoding="utf-8") if (ROOT / path).is_file() else None

        # Red if a lane of these sets waits for a directory it does not use, or a row outlives its lane.
        shares_here = shares_findings(runci_plan.RUNCI.read_text(encoding="utf-8"),
                                      [*LANES, *here, *(ledger.split_id(unit)[0] for unit in LONG)], script_here)
        expect("each lane judged here that builds nothing has a row of what it shares", shares_here == [], shares_here)

        def rest_said(env: dict[str, str], *names: str, now: float = 0.0) -> tuple[int, list[str], str]:
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
                code = print_rest(root, env, rest_rows, lambda _: ["a", "b", "c"], names, now, lambda: of_tier)
            return code, [json.loads(text)["name"] for text in out.getvalue().splitlines()], err.getvalue()

        all_rest = [n for names in of_rest.values() for n in names]
        a_turn = {TIP_ENV: tip, KNOWN_ENV: os.devnull}
        expect("their plan is printed as the forms' is, under its own set's name", rest_said(a_turn)
               == (EXIT_OK, all_rest, f"{REST_SET}: 4 of 4 lane(s) never judged here\n"), rest_said(a_turn))
        expect("a search that names one of them derives it alone", rest_said({**a_turn, UNIT_ENV: "R3"})[:2] == (EXIT_OK, ["R3"]) and rest_asks[-1] == ["R3"])
        expect("and by hand it is every one, or the one that is named", (rest_said({})[1], rest_said({}, "R4")[1]) == (all_rest, ["R4"]))
        some = {**answered_all, moved_on: line(moved_on, **pass_at(9, "older")),
                unanswered: line(unanswered, asked={"commit": based, "state": "unanswered", "stamp": f"d{unanswered}"}),
                late: line(late, last={"verdict": "fail", "commit": based, "at": 9, "stamp": f"d{late}"}, red_since="x")}
        expect("a turn of it asks for what moved and what got no answer, and a red answered at its stamp stays the red it is",
               lanes_of("\n".join(some.values())) == ([moved_on, unanswered],
                                                       f"2 of {len(every_lane)} unit(s) of {', '.join(LANES)} moved since their last answer"),
               lanes_of("\n".join(some.values())))
        # bx looks for the landing that made a unit red by a plan at one between, told of that unit alone. Red if the plan
        # does not name it, as the range then stays as wide as it was.
        for unit in (every_lane[0], every_lane[-1]):
            expect(f"a search for {unit} finds it in the lanes' plan", unit in lanes_of(line(unit, asked={"commit": tip, "state": "unanswered"}))[0])
        for unit in (plain, app, next(iter(leg_units)), f"{WAITING_LANES[0]}:app.y"):
            # A leg takes a place, the first of its turn; a form takes none.
            sought = known_units(line(unit, asked={"commit": tip, "state": "unanswered"}))
            expect(f"a search for {unit} finds it in the forms' plan, though no landing asks for it",
                   unit in {u["name"] for u in plan(root, based, tip, sought, lane_rows, parts_of, called_by([]), int(unit not in (plain, app)))})

        def sought_alone(program: Callable[..., int], unit: str, *words: Callable) -> tuple[int, list[dict], str]:
            (root / "known").write_text(line(unit, asked={"commit": tip, "state": "unanswered"}), encoding="utf-8")
            env = {BASE_ENV: based, TIP_ENV: tip, KNOWN_ENV: str(root / "known"), UNIT_ENV: unit}
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
                code = program(root, env, *words)
            return code, [json.loads(text) for text in out.getvalue().splitlines()], err.getvalue()

        def unread(_root: Path, span: str) -> leg_forms.Report:
            raise ValueError(f"{span} was read")

        # Red if a named unit's plan reads the change (`unread`) or the lanes of any other unit, holds a line of another unit, or
        # holds another line of it than a turn's plan does.
        in_a_turn = {u["name"]: u for u in plan(root, tip, tip, {}, lane_rows, parts_of, called_by([]))}
        for unit in (extra, next(iter(leg_units)), f"{WAITING_LANES[0]}:app.y"):
            lane_asks.clear()
            got_alone = sought_alone(print_plan, unit, lane_rows, parts_of, unread)
            expect(f"a search that names {unit} derives it alone", got_alone == (EXIT_OK, [in_a_turn[unit]], "")
                   and lane_asks == ([] if unit == extra else [[unit]]), (got_alone, lane_asks))
        lane_asks.clear()
        parted = f"{LANES[0]}:one"
        got_alone = sought_alone(print_lanes, parted, lane_rows, lambda _: ["one", "two"])
        # A line asked for alone has no others to be given out before or after, so it says no rank.
        in_turn_of_lanes = [{key: value for key, value in u.items() if key != "rank"} for u in plan_lanes(tip, {}, lane_rows) if u["name"] == parted]
        expect("one that names a lane's part derives it alone", got_alone == (EXIT_OK, in_turn_of_lanes, "")
               and lane_asks[0] == [parted], (got_alone, lane_asks))
        # Red if a name the tree has no unit of empties the plan or ends it: bx takes no line as nothing to judge.
        for unit in ("C1bnl:gone", f"{WAITING_LANES[0]}:gone.z", f"{leg_forms.FORM_UNIT}:gone", MEMORY_UNIT, "gone"):
            got_alone = sought_alone(print_plan, unit, lane_rows, parts_of, lambda _root, span: called_by([extra])(span), lambda: None)
            expect(f"a search that names {unit}, which the tree lacks, is planned as a turn is",
                   got_alone[0] == EXIT_OK and extra in {u["name"] for u in got_alone[1]} and "the turn before" in got_alone[2], got_alone)
        for unit in (f"{LANES[0]}:gone", "C0s:gone", "gone"):
            got_alone = sought_alone(print_lanes, unit, lane_rows, lambda _: ["one", "two"])
            expect(f"and one that names {unit} in the lanes' plan is planned as a turn of it is",
                   got_alone[0] == EXIT_OK and len(got_alone[1]) == len(every_lane), got_alone)
        # The legs of a package that uses what changed. Red if one that turns the feature on, by its name or another, is dropped or
        # put behind the oldest, if one is asked for past a turn's places, or if what the turns before read as changed is forgotten.
        by_leg = {legs[0].name: unit for unit, legs in legs_of(GitTree(root, tip)).items()}
        one, two, three = by_leg
        beside = next(legs[1].name for legs in legs_of(GitTree(root, tip)).values() if len(legs) > 1)
        chain = git(root, "rev-list", "--first-parent", based).decode().split()
        spans: list[str] = []

        def used(named: list[str], others: list[str], back: list[str]) -> Callable[[str], leg_forms.Users]:
            def users_of(span: str) -> leg_forms.Users:
                spans.append(span)
                return leg_forms.Users(*({n: "at" for n in names} for names in ((named, others) if span == f"{based}..{tip}" else (back, back))))
            return users_of

        # Each leg answered at the tip, of another stamp: none owes an answer, so what is asked for is what the change reaches.
        settled = "\n".join(line(unit, **pass_at(9, "x", commit=tip)) for unit in leg_units) + "\n"

        def planned_of(known_text: str, users_of: Callable, most: int, base: str = based) -> tuple[list[str], list[str]]:
            told: list[str] = []
            spans.clear()
            got = plan(root, base, tip, known_units(settled + known_text), lane_rows, parts_of, called_by([]), most, users_of, told.append)
            return [u["name"] for u in got], told

        expect("the legs that turn a feature around the change on, by its name or another, go before those that wait",
               planned_of("", used([one], [two], []), 2)[0] == sorted([by_leg[one], by_leg[two]]))
        expect("and take a place as those do", planned_of("", used([one], [two], []), 0)[0] == [])
        expect("one that turns it on by another name is first where it is alone", planned_of("", used([], [two], []), 1)[0] == [by_leg[two]])
        # Red if a unit is reached by the first of its legs alone.
        expect("a leg that shares another's build brings its unit", planned_of("", used([beside], [], []), 1)[0] == [by_leg[two]])
        turned_at = [line("x", **pass_at(1, commit=chain[3])), line("y", asked={"commit": chain[2], "state": "unanswered"}),
                     line("z", **pass_at(2, commit=chain[1])), line("w", **pass_at(3, commit=based))]
        expect("so is one of what the turns before read as changed", planned_of("\n".join(turned_at), used([], [], [three]), 1)[0] == [by_leg[three]]
               and spans == [f"{based}..{tip}", f"{chain[LOOK_BACK]}..{based}"], spans)
        expect("with no turn known before this one none is looked back at", planned_of(turned_at[-1], used([], [], []), 0) and len(spans) == 1, spans)
        expect("a turn over no change asks for no users", planned_of("", used([one], [two], []), 0, tip) == ([], []) and not spans, spans)

        # The legs of a package that changed. Red if one is neither asked for in its turn nor said to be left, if one answered
        # since its package changed is asked for, or if either of those reached and those that wait takes the places of both.
        tail = fx.commit({"w/engine/src/lib.rs": "//! five\n" + lib})
        narrow = by_leg[three]

        def of_engine(known_text: str, most: int) -> tuple[list[str], str]:
            told: list[str] = []
            got = plan(root, tip, tail, known_units(known_text), lane_rows, parts_of, lambda _span: leg_forms.Report([], {}, set(), [], {}, [], 0),
                       most, tell=told.append)
            return [u["name"] for u in got], told[-1]

        near, far = sorted([two, three], key=by_leg.__getitem__)
        by_unit = legs_of(GitTree(root, tip))
        got_own = of_engine("", 1)
        expect("a leg of a changed package is first, and one of it that finds no place is named",
               got_own == ([by_leg[near]], f"of 2 build(s) of legs of the packages that changed 1 are asked for; 1 asked for neither now nor since "
                                           f"their package changed: {', '.join(leg.name for leg in by_unit[by_leg[far]])}"), got_own)
        got_own = of_engine("", 3)
        expect("those of it and those that wait go by turns", got_own[0] == [by_leg[near], by_leg[one], by_leg[far]]
               and got_own[1].endswith("0 asked for neither now nor since their package changed"), got_own)
        expect("one answered since its package changed is not", of_engine(line(by_leg[two], **pass_at(1, "x", commit=tail)), 2)[0] == [narrow, by_leg[one]])
        expect("they go by how long they waited",
               in_turn("abcde", {"a": 9.0, "b": 5.0, "c": NEVER, "d": NEVER}, {"e": Last(at=7.0)}) == ["c", "d", "b", "e", "a"])
        expect("the rest of the longer list is after, and one of both is there once", by_turns(["a", "b", "c"], ["d", "a"]) == ["a", "d", "b", "c"])
        crates = Crates(root, tail, GitTree(root, tail))
        got_owed = crates.owed(by_unit, {by_leg[one]: tip, by_leg[two]: tail, narrow: based})
        expect("a leg owes an answer from the first landing that changed its package after the last one it gave",
               got_owed == {narrow: float(git(root, "log", "-1", "--format=%ct", tail).decode())}, got_owed)
        expect("and one last answered at a commit the clone does not hold as one never answered",
               crates.owed(by_unit, {by_leg[one]: "0" * 40, by_leg[two]: tail, narrow: tail}) == {by_leg[one]: NEVER})
        marks = {by_leg[one]: {"green": {"n": 1, "commit": tip}}, narrow: {"green": {"n": 1, "commit": tail}, "red": [{"n": 2, "commit": based}]}}
        # Either set's answer is one. Red if the legs' own are not read.
        held = {"format": ACCOUNT_FORMAT, "sets": {SET: {"units": {u: m for u, m in marks.items() if u != narrow}},
                                                   LEGS_SET: {"units": {narrow: marks[narrow]}}}}
        got_wait = waits(root, held, tail, got_owed[narrow] + 7200)
        expect("the status says how many wait, and which the longest", got_wait == "2 of 3 build(s) of legs owe an answer, their package having changed since: "
               f"1 never judged; of the others the longest waits 2.0 h, {three}", got_wait)
        # Red if an account of another form is read as one where nothing waits.
        try:
            waits(root, {**held, "format": ACCOUNT_FORMAT + 1}, tail, 0.0)
            expect("an account of another format is refused", False)
        except ValueError as err:
            expect("an account of another format is refused", "format" in str(err), err)
        expect("a page of a package changes nothing its legs run", Crates(root, fx.commit({"w/engine/notes.md": "x\n"}), GitTree(root, tail)).since(tail) == frozenset())

        # Two sets of one turn's change. Red if the forms wait for the legs, or a unit is in neither.
        def of_set(name: str, most: int, known_text: str = "", places: int = AHEAD) -> list[str]:
            return [u["name"] for u in plan(root, tip, tail, known_units(known_text), lane_rows, parts_of, called_by_any([extra]), most, of=(name,), places=places)]

        def called_by_any(units: list[str]) -> Callable[[str], leg_forms.Report]:
            return lambda _span: leg_forms.Report([(f, 1) for u, f in forms_at(tail).items() if u in units], {}, set(), [], {}, [], 0)

        got_forms, got_legs = of_set(SET, sys.maxsize), of_set(LEGS_SET, sys.maxsize)
        expect("the forms' set asks for forms alone, the landing's first, and the legs' set for the rest", got_forms[0] == extra
               and set(got_forms) == set(forms_at(tail)) and set(got_legs) == {*leg_units, *(f"{lane}:{p}" for lane in WAITING_LANES for p in listed_parts)},
               (got_forms, got_legs))
        expect("what the other set was asked for is not asked for by it", of_set(SET, 0, line(narrow, asked={"commit": tip, "state": "unanswered"})) == [extra])
        # A leg asked for before with no answer. Red if one never answered waits behind any other, if one is taken past a turn's
        # places or dropped, if one no table names is asked for, or if a red waits for a place.
        lost_asks = "\n".join([line(by_leg[one], **pass_at(3, commit=tail), asked={"commit": tail, "state": "unanswered", "stamp": "x"}),
                               line(by_leg[two], **pass_at(3, commit=tail)), line("C1bnl:gone", asked={"commit": tip, "state": "unanswered"})])
        def quiet_legs(known_text: str, most: int) -> list[str]:
            return [u["name"] for u in plan(root, tip, tail, known_units(known_text), lane_rows, parts_of, called_by_any([]), most, of=(LEGS_SET,), places=most)]

        expect("a leg asked for by a change before is asked for again, in its turn, of those the tree has",
               (quiet_legs(lost_asks, 0), quiet_legs(lost_asks, 2)) == ([], [narrow, by_leg[one]]), quiet_legs(lost_asks, 2))
        expect("one that never had an answer is before what the landing reaches",
               quiet_legs(line(by_leg[one], asked={"commit": tail, "state": "unanswered"}), 1) == [by_leg[one]])
        # bx refuses the whole plan where a unit stands in it twice, so the turn judges nothing. Red if a leg that is both never
        # answered and reached by the landing is given a line for each.
        for n, known_text in enumerate(("", lost_asks, "\n".join(line(unit, asked={"commit": tail, "state": "unanswered"}) for unit in by_leg.values()),
                                        "\n".join(line(unit, **pass_at(3, commit=tail), red_since="x", asked={"commit": tail, "state": "unanswered"})
                                                  for unit in by_leg.values()))):
            for most in (1, 2, 3, sys.maxsize):
                got_once = quiet_legs(known_text, most)
                expect(f"a unit is in the plan once: account {n}, {most} place(s)", len(set(got_once)) == len(got_once), got_once)
        expect("a unit that waits for two reasons takes one place", quiet_legs(line(by_leg[one], asked={"commit": tail, "state": "unanswered"}), 2)
               in ([by_leg[one], by_leg[two]], [by_leg[one], narrow]))
        expect("and a red takes no place", quiet_legs(line(by_leg[two], **pass_at(3, commit=tail), red_since="x"), 0) == [by_leg[two]])
        alike, told_alike = known_units("\n".join(red_at(by_leg[leg], n, gone_there, tail) for n, leg in enumerate((one, two), 1))), []
        lines_alike = plan(root, tip, tail, alike, lane_rows, parts_of, called_by_any([]), 0, of=(LEGS_SET,), places=0, tell=told_alike.append)
        # Red if the plan asks for both, or for the one with no word of its cause, by which its pass would say nothing of the other.
        expect("of two legs red for one cause one is asked for, by it", [(u["name"], u["stamp"].partition(RED_MARK)[2]) for u in lines_alike] == [(by_leg[one], key)]
               and any(x.startswith("1 red unit(s) wait for one red for the same cause to pass, 1 cause(s)") for x in told_alike), (lines_alike, told_alike))

        midnight = 1_798_156_800.0 - NIGHT_ZONE_SECS
        expect("the night is its hours on Korea's clock", [night_left(midnight + h * 3600) for h in (0.99, 1, 6.5, 7, 13)] == [0.0, 6.0, 0.5, 0.0, 0.0])
        expect("a turn's places are what it answers in the hours of the night left, and by day the legs' of a landing's",
               [places_of(LEGS_SET, midnight + h * 3600) for h in (1, 6.5, 6.99, 12)] == [6 * NIGHT_AN_HOUR, NIGHT_AN_HOUR // 2, AHEAD, AHEAD]
               and places_of(SET, midnight + 2 * 3600) == FILL)
        expect("and the other lanes' by the same clock", [places_of(REST_SET, midnight + h * 3600) for h in (1, 6.5, 12)] == [6 * REST, REST, REST])

        # What a turn says of the one before it.
        # What a turn says of the one before it.
        landed_at = float(git(root, "log", "-1", "--format=%ct", based).decode())
        done_at = [line("a", **pass_at(landed_at + 60, commit=based)), line("b", **pass_at(landed_at + 600, commit=based)),
                 line("c", **pass_at(landed_at + 6000, commit=chain[1]))]
        open_ones = [line(f"d{n}", asked={"commit": based, "state": "unanswered"}) for n in range(2)]
        for known_text, want in (("\n".join(done_at), "ended: 2 unit(s) answered; its last answer came 10 min after that commit"),
                                 ("\n".join(done_at + open_ones), "ended with 2 unit(s) unanswered: 2 unit(s) answered; "
                                                                "its last answer came 10 min after that commit"),
                                 (open_ones[0], "ended with 1 unit(s) unanswered: 0 unit(s) answered"),
                                 (done_at[-1], "nothing is known of it")):
            told = planned_of(known_text, used([one], [two], []), 0)[1]
            expect(f"the turn before {want}", told[0] in (f"the turn before, at {based[:12]}, {want}", f"the turn before, at {based[:12]}: {want}")
                   and told[1].startswith("0 unit(s) asked for and never answered go first, then the 2 build(s) of legs the landings reach by turns"), told)
        calls: list[int] = []

        class Reader:
            def __init__(self, _root: Path, ids: list[str]) -> None:
                self.ids = ids
                calls.append(len(ids))

            def lanes(self, rev: str) -> list[dict]:
                return [{"id": i, "unit": {"name": i}} for i in self.ids if rev == tip]

            def digest(self, rev: str, lane: str) -> str:
                return f"{rev}/{lane}"

        crowd = [f"L:{n}" for n in range(NAMED_AT_ONCE + 1)]
        rows = lanes_at(root, tip, Reader)(crowd)
        expect("the lanes' reader is asked for as many units as its command line holds, and for all of them",
               calls == [NAMED_AT_ONCE, 1] and [r["id"] for r in rows] == crowd and rows[-1]["digest"] == f"{tip}/{crowd[-1]}", calls)
        lane_asks.clear()
        quiet = fx.commit({})
        plan(root, quiet, fx.commit({"docs/x.md": "a page\n"}), {}, lane_rows, parts_of, lambda _span: leg_forms.Report([], {}, set(), [], {}, [], 0), 0, of=(SET,))
        expect("no lane is read that no one asks for", lane_asks == [], lane_asks)
        with contextlib.redirect_stderr(io.StringIO()) as told:
            codes = [print_plan(root, {BASE_ENV: tip}), print_plan(root, {TIP_ENV: tip}),
                     print_plan(root, {TIP_ENV: tip, KNOWN_ENV: str(root / "gone")})]
            (root / "known").write_text("cut\n", encoding="utf-8")
            codes.append(print_plan(root, {TIP_ENV: tip, KNOWN_ENV: str(root / "known")}))
        expect("a plan with no turn's words, or with words it cannot read, is refused",
               codes == [EXIT_USAGE] * 4 and told.getvalue().count("could not be planned") == 2, (codes, told.getvalue()))

        # An empty answer moves the start of the next turn's change to this landing, so it may only be said where everything
        # was read. Red if a failure is said as one, or if what is answered is not.
        def said(known_text: str, at: str = tip, base: str = tip, lanes=lane_rows, parts=lambda _: listed_parts, of: str = SET) -> tuple[int, int, str]:
            (root / "known").write_text(known_text, encoding="utf-8")
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
                code = print_plan(root, {BASE_ENV: base, TIP_ENV: at, KNOWN_ENV: str(root / "known")}, lanes, parts, of=of)
            return code, len(out.getvalue().splitlines()), err.getvalue()

        whole = plan(root, tip, tip, {}, lane_rows, parts_of, called_by([]), of=(SET,))
        answered = "\n".join(line(u["name"], **pass_at(9, str(u["stamp"]))) for u in whole)
        expect("with nothing known every unit is a line, and the answer is one", said("")[:2] == (EXIT_OK, len(whole)) and whole, said(""))
        expect("with every unit answered no line is the answer", said(answered) == (EXIT_OK, 0, ""), said(answered))

        # Red if a question by hand is refused, leaves out a unit of the set, derives another than the one it names, or
        # answers with none for a name the tree lacks: bx would say then that the set has no such unit, and not why.
        git(root, "checkout", "-q", "--detach", tip)

        def handed(program: Callable[..., int], *names: str) -> tuple[int, list[dict], str]:
            lane_asks.clear()
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
                code = program(root, {}, lane_rows, lambda _: ["one", "two"] if program is print_lanes else listed_parts, names=names)
            return code, [json.loads(text) for text in out.getvalue().splitlines()], err.getvalue()

        by_name = {u["name"]: u for u in whole}
        by_name |= {u["name"]: u for u in plan(root, tip, tip, {}, lane_rows, parts_of, called_by([]), of=(LEGS_SET,))}
        code, lines, told_of = handed(print_plan)
        expect("a plan asked for by hand is every unit of the set", (code, {u["name"]: u for u in lines}, told_of) == (EXIT_OK, {u["name"]: u for u in whole}, ""), lines)
        code, lines, told_of = handed(print_lanes)
        expect("and so is the lanes'", (code, sorted(u["name"] for u in lines), told_of) == (EXIT_OK, every_lane, ""), lines)
        some = [next(iter(leg_units)), extra]
        expect("one that names units derives those alone", handed(print_plan, *some) == (EXIT_OK, [by_name[u] for u in some], "")
               and lane_asks == [[some[0]]], lane_asks)
        expect("and a lane's", [u["name"] for u in handed(print_lanes, parted)[1]] == [parted])
        code, lines, told_of = handed(print_plan, extra, "C1bnl:gone")
        expect("a name the tree has no unit of ends it", (code, lines) == (EXIT_USAGE, []) and "C1bnl:gone" in told_of and extra not in told_of, told_of)

        # Red if a derivation near the hook's budget is not named, stays named after one that is not near, or is named
        # again at each turn between; or if the turn that never came near pays for the unit.
        budget = memory_budget()
        line_mb = math.ceil(budget * tool_memory.NEAR_SHARE)

        def named_at(known_text: str, most: int | None) -> list[dict]:
            (root / "known").write_text(known_text, encoding="utf-8")
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
                code = print_plan(root, {BASE_ENV: based, TIP_ENV: tip, KNOWN_ENV: str(root / "known")}, lane_rows, parts_of,
                                  lambda _root, span: called_by([])(span), lambda: most)
            assert code == EXIT_OK and "the turn before, at" in err.getvalue(), (code, err.getvalue())
            return [u for u in map(json.loads, out.getvalue().splitlines()) if u["name"] == MEMORY_UNIT]

        near_red = line(MEMORY_UNIT, last={"verdict": "fail", "commit": "c", "at": 5, "stamp": "near"}, red_since="x")
        for what, known_text, most, want in (("near and new", "", line_mb, ["1"]), ("under and new", "", line_mb - 1, []),
                                             ("not held", "", None, []), ("near and red", near_red, budget, []),
                                             ("under and red", near_red, line_mb - 1, ["0"]),
                                             ("under and passed", line(MEMORY_UNIT, **pass_at(6, "under")), 1, [])):
            got_named = named_at(known_text, most)
            expect(f"a derivation {what} asks for the unit that says so: {want}", [u["argv"][-1] for u in got_named] == want, got_named)
        ran = [subprocess.run(u["argv"], capture_output=True, text=True, check=False) for u in named_at("", line_mb)]
        expect("the unit fails and says both numbers", [r.returncode for r in ran] == [1]
               and f"took {line_mb} MB" in ran[0].stdout and f"near the {budget} MB" in ran[0].stdout, ran)

        def broken(_ids: list[str]) -> list[dict]:
            raise ledger.LedgerError("the reader ended 1")

        treeless = fx.commit({"w/Cargo.toml": None, "w/Cargo.lock": None})
        for what, got_said in (("a reader of the lanes that failed", said("", lanes=broken, of=LEGS_SET)),
                               ("a reader that gave a leg no unit", said("", lanes=lambda _: [], of=LEGS_SET)),
                               ("a base this clone does not hold", said(answered, base="0" * 40)),
                               ("a tree no form was read of", said(answered, treeless, treeless))):
            expect(f"{what} is no answer", got_said[:2] == (EXIT_USAGE, 0) and "could not be planned" in got_said[2], got_said)

        def said_of_lanes(known_text: str, lanes=lane_rows) -> tuple[int, int, str]:
            (root / "known").write_text(known_text, encoding="utf-8")
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
                code = print_lanes(root, {TIP_ENV: tip, KNOWN_ENV: str(root / "known")}, lanes)
            return code, len(out.getvalue().splitlines()), err.getvalue()

        expect("the lanes' plan is printed as the forms' is, a line a unit", said_of_lanes("")[:2] == (EXIT_OK, len(every_lane)), said_of_lanes(""))
        expect("with every part answered no line is the answer", said_of_lanes("\n".join(answered_all.values()))[:2] == (EXIT_OK, 0))

        # What bx knows and the set has no more. Red if a unit whose lane left is not named, one that is only not asked for is, one
        # the plan asks for may be, a bx that did not say it reads the line is given it, or a set half read is an answer.
        def going(program: Callable[..., int], known_text: str, *words: object, fields: str = "commands gone", **more: object) -> tuple[int, list[str], list]:
            (root / "known").write_text(known_text, encoding="utf-8")
            env = {BASE_ENV: tip, TIP_ENV: tip, KNOWN_ENV: str(root / "known"), FIELDS_ENV: fields}
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()):
                code = program(root, env, *words, **more)
            printed = [json.loads(text) for text in out.getvalue().splitlines()]
            return code, [x["name"] for x in printed if "name" in x], [x[GONE] for x in printed if GONE in x]

        def unlisted(_lane: str) -> list[str]:
            raise ValueError("the lane's own list ended 1")

        two_parts, moved_away, taken = (lambda _: ["one", "two"]), "C0:moved.leg", f"{LANES[0]}:of.no.lane"
        red_still = {**answered_all, late: line(late, last={"verdict": "fail", "commit": based, "at": 9, "stamp": f"d{late}"}, red_since="x"),
                     moved_away: line(moved_away, **pass_at(9)), taken: line(taken, red_since="x", **pass_at(9))}
        of_lanes = "\n".join(red_still.values())
        expect("a unit whose lane the set has no more is gone, and a red at its stamp is not",
               going(print_lanes, of_lanes, lane_rows, two_parts) == (EXIT_OK, [], [sorted([moved_away, taken])]), going(print_lanes, of_lanes, lane_rows, two_parts))
        expect("with every unit of the set still there no line says so",
               going(print_lanes, "\n".join(answered_all.values()), lane_rows, two_parts) == (EXIT_OK, [], []))
        for fields in ("", "commands", "commands gone-by"):
            expect(f"a bx that reads {fields!r} is given no such line", going(print_lanes, of_lanes, lane_rows, two_parts, fields=fields) == (EXIT_OK, [], []))
        lane_of_parts = min(runci_plan.PARTED_LANES)

        def part_rows(ids: list[str]) -> list[dict]:
            return [{"id": f"{i}:{n}", "unit": {"name": f"{i}:{n}"}, "digest": "d"} for i in ids for n in ("one", "two")]

        its_part, its_rest = line(f"{lane_of_parts}:one", **pass_at(9, "older")), {"rest": lambda: {lane_of_parts: "presubmit"}}
        for what, listed, want in (("could not be read", unlisted, (EXIT_USAGE, [], [])), ("lack a unit it asks for", lambda _: ["two"], (EXIT_USAGE, [], [])),
                                   ("hold it", two_parts, (EXIT_OK, [f"{lane_of_parts}:one", f"{lane_of_parts}:two"], []))):
            got = going(print_rest, its_part, part_rows, listed, **its_rest)
            expect(f"a set whose lanes' parts {what} ends {want[0]}", got == want, got)
        for broken_by in (lambda _ids: [], lambda _ids: unlisted("")):
            expect("and one whose lanes could not be read is no answer", going(print_lanes, of_lanes, broken_by, two_parts) == (EXIT_USAGE, [], []))
        (root / "known").write_text(of_lanes, encoding="utf-8")
        with contextlib.redirect_stdout(io.StringIO()) as out:
            code = print_lanes(root, {TIP_ENV: tip, KNOWN_ENV: str(root / "known"), FIELDS_ENV: GONE, UNIT_ENV: late}, lane_rows, two_parts)
        expect("a question of one unit says of none that it is gone", (code, [json.loads(x)["name"] for x in out.getvalue().splitlines()]) == (EXIT_OK, [late]))
        a_leg, lost = next(iter(leg_units)), "x:gone.y"
        for of_set, there in ((SET, [plain, MEMORY_UNIT]), (LEGS_SET, [a_leg, f"{WAITING_LANES[0]}:app.y"])):
            told_of = "\n".join(line(u, **pass_at(9)) for u in [*there, lost])
            got = going(print_plan, told_of, lane_rows, parts_of, called_by([]), lambda: None, lambda _root, _span: leg_forms.Users([], []), of=of_set)
            expect(f"the plan of {of_set} names the unit that is gone and none it has", (got[0], got[2]) == (EXIT_OK, [[lost]]), got)
        told_of = "\n".join(line(u, **pass_at(9)) for u in ("R1", "R9", "gates:1", "gates:9"))
        got = going(print_rest, told_of, rest_rows, parts_of, rest=lambda: of_tier)
        expect("so does the plan of every other lane", (got[0], got[2]) == (EXIT_OK, [["R9", "gates:1", "gates:9"]]), got)
        got = going(print_gates, told_of, lambda: [{"name": "gates:1"}])
        expect("and the static gates'", got == (EXIT_OK, ["gates:1"], [["R1", "R9", "gates:9"]]), got)
        (root / "known").write_text("", encoding="utf-8")
        words = {BASE_ENV: based, TIP_ENV: tip, KNOWN_ENV: str(root / "known")}
        with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
            code = print_plan(root, words, lane_rows, parts_of, derive=lambda _root, span: called_by([extra])(span),
                              users=lambda _root, _span: leg_forms.Users([], []), of=LEGS_SET, now=midnight)
        printed = [json.loads(x)["name"] for x in out.getvalue().splitlines()]
        expect("the legs' plan is printed as the forms' is, under its own set's name, with no form in it", code == EXIT_OK and set(leg_units) <= set(printed)
               and not any(n.startswith("form:") for n in printed) and err.getvalue().startswith(f"{LEGS_SET}: "), (printed, err.getvalue()))
        short = said_of_lanes("", lambda _: [r for r in lane_rows(list(LANES)) if not r["id"].startswith(LANES[1])])
        expect("a lane its reader gives no unit of is no answer, and is named", short[:2] == (EXIT_USAGE, 0) and LANES[1] in short[2]
               and "postsubmit-lanes: what the landing asks for could not be planned" in short[2], short)

    # The plan of the builds after a landing, over two commits of a workspace of its own.
    with Fixture() as fx:
        start = land_compiles.fixture_tree()
        base = fx.commit(start)
        tip = fx.commit({"engine/src/lib.rs": "//! one\n", "app/src/lib.rs": "//! two\n"})
        wide, library, bare = "compile:wz-capi-pico.host", f"compile:{land_compiles.LIBRARY}.package", "compile:wz-session-core.bare"
        engine = ["compile:wz-capi-coop.tests", "compile:wz-capi-coop.one-thread"]
        first = ["compile:wz-capi-coop", "compile:wz-capi-coop.lean"]
        lines = {line["name"]: line["stamp"] for line in plan_compiles(fx.root, tip, {})}
        # Red if what was compiled before the landing is compiled again after it.
        expect("a turn asks first for the engine's own build and its lean one, then for the widest, the engine's others and the barest alone",
               list(lines) == [*first, wide, *engine, bare], lines)
        builds = land_compiles.asked_of(fx.root, "", tip)
        stamp = builds.stamp(builds.every()["compile:app"])

        def planned(at: str, known: dict[str, Last], now: float = 5.0 + WIDE_SECS) -> list[str]:
            """What a turn asks for, the builds no landing waits for answered of the files of `tip` unless `known` says else."""
            answered = {unit: Last(lines[unit], 5.0) for unit in (*first, wide, *engine, bare)}
            return [unit["name"] for unit in plan_compiles(fx.root, at, {**answered, **known}, now=now)]

        expect("and not again for the same files", planned(tip, {}) == [])
        # Red if the widest is asked for at every landing.
        stale = {wide: Last("s", 5.0)}
        expect("it is asked for once what it is made of moved", planned(tip, stale) == [wide])
        expect("and not before its time is over since its last answer", planned(tip, stale, 4.0 + WIDE_SECS) == [])
        expect("a red one does not wait for that", planned(tip, {wide: Last("s", 5.0, red=True)}, 6.0) == [wide])
        # Red if either build of the engine is asked for at every landing, by none, or only when the other is.
        for unit in engine:
            expect(f"{unit} is asked for once what it is made of moved", planned(tip, {unit: Last("s", 5.0)}) == [unit])
            expect(f"{unit} not before its time is over since its last answer", planned(tip, {unit: Last("s", 5.0)}, 4.0 + WIDE_SECS) == [])
            expect(f"{unit} red does not wait for that", planned(tip, {unit: Last("s", 5.0, red=True)}, 6.0) == [unit])
        # Red if the barest, which no landing waits for, is asked for by no turn or waits as the widest does.
        expect("the barest is asked for by the next turn once what it is made of moved", planned(tip, {bare: Last("s", 5.0)}, 6.0) == [bare])
        # Red if a landing that broke one of these two is said so only once the widest is due.
        for unit in first:
            expect(f"so is {unit}", planned(tip, {unit: Last("s", 5.0)}, 6.0) == [unit])
        told: list[str] = []
        plan_compiles(fx.root, tip, {**{unit: Last(lines[unit], 5.0) for unit in engine}, **stale}, told.append, now=65.0)
        expect("and what it waits for is said", told == [f"{wide} was answered 1 min ago and is asked for once {_span(WIDE_SECS)} are over"], told)
        expect("a build that passed before is asked for by no turn, whatever moved", planned(tip, {library: Last("s", 4.0), "compile:app": Last("s", 4.0)}) == [])
        expect("one that was asked for and got no answer is", planned(tip, {library: Last("s", 4.0, asked="unanswered")}) == [library])
        # Red if a build that failed is not asked for again by the landing that mends it, whoever changed what.
        repaired = fx.commit({"app/src/lib.rs": "//! mended\n"})
        expect("a red one is asked for once what it is built of moved",
               planned(repaired, {"compile:app": Last(stamp, 5.0, red=True), "compile:tool": Last("s", 5.0)}) == ["compile:app"])
        expect("and while it did not move the red stands", planned(tip, {"compile:app": Last(stamp, 5.0, red=True)}) == [])
        # Red if a board's build a landing left red waits for a night to say it was mended.
        on_board = "compile:{0.package}.{0.target}".format(land_compiles.BOARDS[1])
        board_red = {on_board: Last(builds.stamp(builds.every()[on_board]), 5.0, red=True)}
        spare_mended = fx.commit({"spare/src/lib.rs": "//! mended\n"})
        expect("so is a board's", [planned(at, board_red).count(on_board) for at in (tip, spare_mended)] == [0, 1])
        # Red if a build that passes after a red leaves nothing that says what it was red for.
        for last, mark in ((Last(stamp, 5.0, red=True, cause="k"), f"{RED_MARK}k"), (Last("s", 5.0, asked="unanswered", cause="k"), "")):
            again = {line["name"]: line["stamp"] for line in plan_compiles(fx.root, repaired, {"compile:app": last})}["compile:app"]
            expect(f"one asked for again after {'a red' if last.red else 'a pass'} says {'its cause' if mark else 'no cause'}", again.endswith(mark) and (RED_MARK in again) == bool(mark), again)
        (fx.root / "known").write_text(json.dumps({"unit": "compile:gone", "last": {"verdict": "pass", "commit": base, "at": 9, "stamp": "s"}}) + "\n",
                                       encoding="utf-8")
        with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
            code = print_compiles(fx.root, {BASE_ENV: base, TIP_ENV: tip, KNOWN_ENV: str(fx.root / "known"), FIELDS_ENV: GONE})
        printed = [json.loads(text) for text in out.getvalue().splitlines()]
        expect("the plan is printed as the other sets' are, with the unit whose package is gone", code == EXIT_OK
               and [x.get("name", x.get(GONE)) for x in printed] == [*first, wide, *engine, bare, ["compile:gone"]], (printed, err.getvalue()))
        with contextlib.redirect_stdout(io.StringIO()) as out:
            code = print_compiles(fx.root, {BASE_ENV: base, TIP_ENV: tip, KNOWN_ENV: str(fx.root / "known"), UNIT_ENV: "compile:tool"})
        expect("a question of one build gives that one", (code, [json.loads(x)["name"] for x in out.getvalue().splitlines()]) == (EXIT_OK, ["compile:tool"]))
        with contextlib.redirect_stdout(io.StringIO()) as out:
            code = print_compiles(fx.root, {BASE_ENV: base, TIP_ENV: tip, KNOWN_ENV: str(fx.root / "known"), UNIT_ENV: wide})
        expect("the widest by its name too", (code, [json.loads(x)["name"] for x in out.getvalue().splitlines()]) == (EXIT_OK, [wide]))

    ticks = iter(range(0, 1000, 5))
    steps = Steps(lambda: float(next(ticks)), lambda: 3 << 20)
    _steps_selftest(steps, expect)
    print(f"postsubmit_forms selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    what = parser.add_mutually_exclusive_group(required=True)
    for flag in (*PLANS.values(), "--show", "--selftest"):
        what.add_argument(flag, action="store_true")
    parser.add_argument("--unit", action="append", default=[], metavar="NAME",
                        help="of a plan asked for by hand: derive this unit alone (repeatable)")
    args = parser.parse_args(argv)
    if args.unit and (args.show or args.selftest):
        parser.error("--unit names a unit of a plan")
    if args.selftest:
        return selftest()
    if args.show:
        return print_show(ROOT, time.time())
    account_cargo(os.environ, Path.home())
    global _STEPS  # noqa: PLW0603 -- one plan a process
    _STEPS = Steps(time.monotonic)
    if args.plan_gates:
        return print_gates(ROOT, dict(os.environ), names=args.unit)
    if args.plan_compiles:
        return print_compiles(ROOT, dict(os.environ), names=args.unit, now=time.time())
    if args.plan_lanes:
        return print_lanes(ROOT, dict(os.environ), names=args.unit)
    if args.plan_long:
        return print_long(ROOT, dict(os.environ), names=args.unit, now=time.time())
    if args.plan_rest:
        return print_rest(ROOT, dict(os.environ), names=args.unit, now=time.time())
    return print_plan(ROOT, dict(os.environ), names=args.unit, of=SET if args.plan else LEGS_SET, now=time.time())


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
