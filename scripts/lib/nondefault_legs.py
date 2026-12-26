#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4802 (no register item) -- the legs of `nondefault-tests-gate.sh` as BUILD KEYS: what cargo
compiles for a leg, so that a key is compiled once and its legs run on what it built.

The design is `docs/design/nondefault-build-once.md`. The gate keeps the tables and the row
checks, one spelling of a leg; it hands this module one record per leg it runs
(`emit_leg_records`), and this module plans them.

## A build key

What cargo compiles for a leg is fixed by its package, the feature set cargo RESOLVES for it and
the `@env` words it builds in, on the gate's one profile and host. The resolved set is what
`cargo tree -p <pkg> <feature arguments> -e normal,build,dev -f {f}` reports for the package: the
row's features and the default ones, every feature they imply, and those a dev-dependency turns on
for the package (resolver 2 unifies them for its tests). Two rows that spell one set differently
(an order, a feature another implies, the defaults named or not) are one key and one build. Legs
that agree share it; the filter only selects among what it built. A row's `<dependency>/<feature>`
words are no feature of the package, so the resolved set leaves them out, and they change what the
dependencies are built with (and which `required-features` targets build at all): they are part
of the key as the row writes them. A key is built with `--no-default-features --features <the
resolved set> <those words>`, which cargo resolves to the same build. A key's TARGETS are the union of its legs': every test
target when a leg names none (`cargo test`'s default selection), else exactly the targets its
legs name. Its id is the package and the CRC of that spelling, so it does not move when rows do.

## Shards take keys

`WZ_LEGS_SHARDS` jobs split the KEYS, dealt by `census_shard_plan.plan` (heaviest first to the
least loaded shard), so no key is compiled by two shards. A key weighs its build
(`c1bnl_build_weights.tsv`, by key id) and its legs' runs (`c1bnl_leg_weights.tsv`, by leg key);
a leg with no row weighs the median of those that have one, and is named. A build is weighed by its
key's NAME, its first leg's, with the id it was measured on beside it, so a manifest that moves the
features a build resolves to leaves its weight in place, counted as measured on other features. A
plan of shards in which fewer than `WEIGHED_SHARE` of the keys or of the legs have a row is said
before the legs and after them, and is no verdict: the weights decide the balance of the shards,
never which legs run or how they are judged, and a shard dealt so much that it overruns its time
fails by that. Every shard computes the same plan from the same records. A run given `--times`
writes there each line it prints after a build and after a passed leg, the file a hosted shard
keeps whatever its verdict, and `weights-from-log <log or times file>...` writes both tables from
those lines. Given `--timed-tier`, as on a hosted machine, it says each passed leg's time as a line of
`test_sets.py` too (its "Timings"), which a landing files into `deploy/test-sets/times/C1bnl.txt`:
`weights-from-log` reads that record as it reads a log. The run and its plan do not read the record: a lane
that did would run again after each landing that files one. `--check` (`check_tables`) holds a commit to the same share of the leg table, and to no
row of a leg that is gone. It holds no new leg to a row: the time of a leg is known once the leg has
run, which is after the commit that adds it has landed.

## The run (`leg_run.py run`)

A shard process takes a TARGET SLOT, one directory per cargo that may build beside another on one
checkout: slot 0 is the gate's target (a hosted runner, one shard per machine, keeps the cache it
restores there), slot n is `<slots>/slot-<n>`, each held by an exclusive `flock` on its
`.wz-ndt-slot` for the life of the process. Four shards started in one tree take four slots and
build side by side; cargo's lock of one directory no longer makes them wait for each other.

In its slot the process builds its keys one by one (`build_argv`, the messages kept per key) on a
builder thread, and runs the legs of each built key on the main thread while the next key builds.
At most `WZ_LEGS_AHEAD` (default 2) keys wait built and not run, because every test executable of
every feature set held at once took 90 GB of a build machine. After a key's last leg its test units
are given back with `artifact_reap.evict`, by the builder between two builds, when no cargo of this
slot holds a lock; `WZ_KEEP_TEST_EXECUTABLES=1` keeps them. The slot is this process's alone, so
the run lock `run_tests.py` holds against another runner's eviction is not taken between the two
threads; a key whose `@env` words may rebuild a unit in place is built only once every key before it
has run, and the key after it waits for it the same way.

A leg is run by its own `cargo test` (`leg_argv`, the cargo driver), which finds every unit of its key
current and runs. A key whose build fails does not fail its legs by itself: each leg then runs its
own `cargo test` through `run_tests.py`, as before this module, so a leg whose own target
builds is judged as it was. A leg is judged by the names its harness lists (`scripts/lib/test_legs.py`,
`judge`): each command it runs is run once listing (`--list`) and once running, both with
`--format pretty`, and it passes when every test listed ran and passed, nothing ran that was not
listed, and at least one test is listed and passed. A non-zero exit is a FAIL, and a leg that never
ran because the run stopped is a FAIL too. So is one whose tests hang: they are ended here
(`run_watch.py`), and the leg says which had not ended.

## Two drivers

`WZ_LEGS_DRIVER` names how a leg runs once its key is built. `exec` (the default) runs the test
executables the build recorded for the key (`read_manifest`), those the leg selects
(`selected`), each with the arguments (`exec_argv`), the working directory and the environment
cargo gives a test (`exec_env`), and the library's doc tests, which rustdoc compiles when it runs
them, through `cargo test --doc` run by the BUILDER right after the key's build (`doc_tests`), so
the runner takes no lock of cargo. `cargo` runs the leg's own `cargo test`, which takes cargo's
lock of the target to find its units current and so waits for the builder's next build: on a
cargo-driver run a key's first leg read 42 s where the next key's build read 20 s. `both` runs the
two and FAILs a leg whose two drivers ran different tests; on int-1202a's four shards it found the driver's own
defects (a key that dropped a row's dependency features, a closed jobserver) and two tests that
failed alike under either driver, which were the tests' and were fixed in them.

## The RocksDB engine

Two keys of the table hold `librocksdb-sys` in their build (the legs that name
`storage-backend-filesystem`). Their build does not compile RocksDB's C++: before the first build,
a shard whose keys reach the crate (`cargo tree -i`) links the workspace's shared engine
(`scripts/build-rocksdb-engine.sh`, the hosted job's recipe), built once per machine into
`$XDG_CACHE_HOME/watching-zenoh/rocksdb-engine` and reused, with the `ROCKSDB_LIB_DIR` and
`LD_LIBRARY_PATH` it prints. An engine the environment already names (the hosted job's step) is
taken as it is. When the engine cannot be had, every leg of those keys FAILs with the reason: a
leg is not run on a second engine.

## What a run reached

The lane that runs this table (`_runci_table_legs` in `scripts/run-ci.sh`) names a file in
`WZ_LANE_LEG_REACH`, and `run` appends to it `planned <n>`, the legs of its keys, before its
first build, and `ran <leg key>` once each leg has run, whatever it found (`reach`). A leg that
never ran (its engine could not be had, the build phase stopped) writes nothing. The lane reads the
file to tell a run that judged its legs from one that stopped before them, which exits the same.

## The names a run listed

A run given `--names` writes there what each leg's harness listed, whatever the leg came to: one block a
leg, `leg <key>`, a line `test <name>` each and `end <key> <count>` (`keep_names`). A leg one of whose
commands did not list writes none, and a block with no `end` was cut. The census of the tests no leg runs
(`nondefault-tests-census.sh`) joins these to what the crates hold, so it builds no leg a second time.

## The forms a change asks for

`forms` prints, for a range of commits or for files, the clippy commands of the legs' feature sets
that compile every place the change reaches, ranked by the conditions each answers. No lane runs
before a landing, so its author runs them. `--first N` and `--after N` cut the ranking, `--units`
prints the forms as the units of bx.toml's `[checks.land-forms]`, whose plan is `form-units` (the
units it is handed, printed back). `leg_forms.py` says what is asked, what answers it and where a
landing's forms are compiled.

## What `leg_run.py plan` refuses

Its own plan, when a leg is in no key or in two, when a leg disagrees with its key on what cargo
builds, or when a key's targets miss a leg's target: each would run a leg on a build that is not
its own.
"""

from __future__ import annotations

import argparse
import collections
import contextlib
import fcntl
import io
import json
import os
import queue
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import zlib
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(Path(__file__).resolve().parent))
import artifact_filenames  # noqa: E402  (a sibling: cargo's JSON messages, read one way)
import artifact_reap  # noqa: E402  (a sibling: the eviction of a build's test units)
import census_shard_plan  # noqa: E402  (a sibling: the one rule that deals items to shards)
import test_legs  # noqa: E402  (a sibling: a leg judged by the names its harness lists)
import jobs as wz_jobs  # noqa: E402  (a sibling: the one count of every pool's workers)
import row_table  # noqa: E402  (a sibling: the table of legs, and the part that runs one leg)
import run_watch  # noqa: E402  (a sibling: a run that hangs is ended by who started it)
# lane-digest: builds in . -- a leg is a package of the workspace of the tree itself

#: What `--check` reads of the tree (changed_gate_selftests.py).
ARM_READS = {"--check": ("scripts/lib/*.toml", "scripts/lib/*.tsv")}

#: The fields of a record, as `emit_leg_records` writes them.
FIELDS = ("idx", "key", "scope", "pkg", "env", "features", "filter", "skips", "label")
#: What joins the arguments of one field.
US = "\x1f"
#: The profile and host every key of this gate is built for, written into the key so a leg on
#: another one would be another key.
PROFILE = "test"
HOST = "host"
#: The lock file that makes a target directory one process's slot.
SLOT_LOCK = ".wz-ndt-slot"
SLOTS = 64
DRIVERS = ("cargo", "exec", "both")
#: How long the tests of a leg may print nothing though they work, in seconds, and the exit such a one is given, which is
#: `timeout`'s. The harness prints each test as it ends, the longest leg of the table takes 451 s, and bx ends a run that is
#: silent for half an hour.
SILENT_SECS, HUNG = 1500.0, 124
#: The crate types of a library cargo runs doc tests for (cargo's `Target::doctestable`).
DOCTESTABLE = ("lib", "rlib", "proc-macro")
#: What `scripts/build-rocksdb-engine.sh` prints for a build to link the engine.
ENGINE_VARS = ("ROCKSDB_LIB_DIR", "LD_LIBRARY_PATH")
#: The file a lane names for a run to say what it reached (see "What a run reached").
REACH_ENV = "WZ_LANE_LEG_REACH"


@dataclass(frozen=True)
class Leg:
    idx: int
    key: str
    scope: str
    pkg: str
    env: tuple[str, ...]
    features: tuple[str, ...]
    filter: tuple[str, ...]
    skips: tuple[str, ...]
    label: str


@dataclass(frozen=True)
class Spelling:
    """What cargo compiles for a leg, its targets aside."""

    pkg: str
    features: tuple[str, ...]
    #: The `<dependency>/<feature>` words the row names: no feature of the package, so the
    #: resolved set does not hold them, but they change what its dependencies are built with.
    dep_features: tuple[str, ...]
    env: tuple[str, ...]


@dataclass(frozen=True)
class Key:
    id: str
    spelling: Spelling
    targets: tuple[str, ...] | None
    legs: tuple[Leg, ...]

    @property
    def name(self) -> str:
        """What `c1bnl_build_weights.tsv` weighs the build by: the name of its first leg. A leg
        keeps its name when its rows change, where the id moves with every feature the build
        resolves to, so a build keeps its measured weight through a change of a manifest; the id
        written beside it says whether it was measured on the build planned now."""
        return min(leg.key for leg in self.legs)


def parse_records(text: str) -> list[Leg]:
    legs: list[Leg] = []
    for number, line in enumerate(text.splitlines(), 1):
        if not line:
            continue
        fields = line.split("\t")
        if len(fields) != len(FIELDS):
            raise ValueError(f"record {number} has {len(fields)} fields, not {len(FIELDS)}")

        def args(field: str) -> tuple[str, ...]:
            return tuple(field.split(US)) if field else ()

        legs.append(Leg(int(fields[0]), fields[1], fields[2], fields[3], args(fields[4]),
                        args(fields[5]), args(fields[6]), args(fields[7]), fields[8]))
    return legs


def requested(leg: Leg) -> tuple[bool, tuple[str, ...]]:
    """What a leg's feature arguments ask: whether without the defaults, and the names, sorted."""
    no_default = False
    names: set[str] = set()
    words = list(leg.features)
    while words:
        word = words.pop(0)
        if word == "--no-default-features":
            no_default = True
        elif word == "--features" and words:
            names.update(n for n in words.pop(0).split(",") if n)
        else:
            raise ValueError(f"leg {leg.key}: feature argument {word!r} is none this plan knows")
    return no_default, tuple(sorted(names))


#: Resolves a package's requested features (package, without defaults, names) to the set cargo
#: builds it with.
Resolver = Callable[[str, bool, tuple[str, ...]], tuple[str, ...]]


def spelling(leg: Leg, resolve: Resolver) -> Spelling:
    no_default, names = requested(leg)
    return Spelling(leg.pkg, resolve(leg.pkg, no_default, names),
                    tuple(n for n in names if "/" in n), tuple(sorted(leg.env)))


def key_id(s: Spelling) -> str:
    canon = "\n".join((s.pkg, ",".join(s.features), ",".join(s.dep_features), " ".join(s.env),
                       PROFILE, HOST))
    return f"{s.pkg}:{zlib.crc32(canon.encode()):08x}"


def leg_target(leg: Leg) -> str | None:
    """The test target a leg names (`--test <target>` first in its filter), or None for all."""
    if leg.filter and leg.filter[0] == "--test":
        if len(leg.filter) < 2:
            raise ValueError(f"leg {leg.key}: --test names no target")
        return leg.filter[1]
    return None


def group(legs: list[Leg], resolve: Resolver) -> list[Key]:
    by: dict[Spelling, list[Leg]] = {}
    for leg in legs:
        by.setdefault(spelling(leg, resolve), []).append(leg)
    keys = []
    for s, members in by.items():
        named = [leg_target(leg) for leg in members]
        targets = None if None in named else tuple(sorted({t for t in named if t is not None}))
        keys.append(Key(key_id(s), s, targets, tuple(sorted(members, key=lambda leg: leg.idx))))
    ids = [k.id for k in keys]
    if len(set(ids)) != len(ids):
        raise ValueError("two build keys share an id: the CRC of their spellings collides")
    return sorted(keys, key=lambda k: k.id)


def check_plan(legs: list[Leg], keys: list[Key], resolve: Resolver) -> list[str]:
    problems = []
    seen: dict[int, str] = {}
    for key in keys:
        for leg in key.legs:
            if leg.idx in seen:
                problems.append(f"leg {leg.key} is in key {seen[leg.idx]} and in key {key.id}")
            seen[leg.idx] = key.id
            if spelling(leg, resolve) != key.spelling:
                problems.append(f"leg {leg.key} builds otherwise than its key {key.id}")
            target = leg_target(leg)
            if key.targets is not None and (target is None or target not in key.targets):
                problems.append(f"key {key.id} does not build the target of leg {leg.key}")
    for leg in legs:
        if leg.idx not in seen:
            problems.append(f"leg {leg.key} is in no key")
    return problems


def key_feature_args(key: Key) -> list[str]:
    """The resolved set and the row's dependency features, spelled so that cargo resolves exactly
    them again."""
    args = ["--no-default-features"]
    names = (*key.spelling.features, *key.spelling.dep_features)
    if names:
        args += ["--features", ",".join(names)]
    return args


def build_argv(key: Key) -> list[str]:
    argv = ["test", "-p", key.spelling.pkg, *key_feature_args(key)]
    for target in key.targets or ():
        argv += ["--test", target]
    return argv + ["--no-run", "--message-format=json-render-diagnostics"]


#: The feature that states a build of one thread: its host locks keep no other thread out, and a
#: debug build ends the process where two meet at one (`wz-host-sync`'s `one-thread`).
ONE_THREAD = "single-thread"


def harness_args(leg: Leg) -> tuple[str, ...]:
    """What the test harness of a leg is given after its filter: the tests it hands off, and one
    thread where the leg's build is of one, since its tests share the locks of the process."""
    one = ("--test-threads=1",) if ONE_THREAD in requested(leg)[1] else ()
    return (*one, *leg.skips)


def leg_argv(leg: Leg) -> list[str]:
    """The `cargo test` arguments of a leg, as the gate's run loop spelled them."""
    argv = ["test", "-p", leg.pkg, *leg.features, *leg.filter, "--quiet"]
    if harness_args(leg):
        argv += ["--", *harness_args(leg)]
    return argv


def shown(env: tuple[str, ...], argv: list[str]) -> str:
    head = f"env {' '.join(env)} " if env else ""
    return head + "cargo " + shlex.join(argv)


@dataclass
class Reading:
    """What one driver read of a leg: the exit of the first command that failed (else 0), what
    the commands printed, and the findings and names of `test_legs.judge` over their listings."""
    status: int
    output: str
    findings: list[str] = field(default_factory=list)
    names: list[str] = field(default_factory=list)
    #: The tests the leg's harness lists, sorted; None where a command of it did not list.
    listed: list[str] | None = None


#: The last line of a listing whose command failed (`listing_told`), whose names are not all of them.
UNLISTED = "nondefault-legs: the listing ended with exit "


def listing_told(returncode: int, printed: str) -> str:
    """What a listing whose command ended `returncode` gives: one that failed ends with a line that says so (`UNLISTED`)."""
    return printed if returncode == 0 else f"{printed}\n{UNLISTED}{exit_status(returncode)}\n"


def names_listed(listings: list[str]) -> list[str] | None:
    """The tests the listings of a leg's commands give, or None when one of them did not list to its end."""
    if any(line.startswith(UNLISTED) for text in listings for line in text.splitlines()[-1:]):
        return None
    return sorted({name for text in listings for name in test_legs.listed(text.splitlines())})


#: What the harness prints, as a line, of a test that runs long and, of a test that ended, before its result; with one thread it
#: prints a test's name as the test begins.
_RUNS_LONG = re.compile(r"^test (.+) has been running for over \d+ seconds$")
_TEST_LINE = re.compile(r"^test (.+?)(?: - should panic(?: with .*)?)? \.\.\. ?(.*)$")


def hung_in(output: str) -> list[str]:
    """The tests a run that was ended had begun and not ended, as far as its harness said so."""
    begun: dict[str, None] = {}
    for line in output.splitlines():
        if (long := _RUNS_LONG.match(line)) is not None:
            begun[long.group(1)] = None
        elif (one := _TEST_LINE.match(line)) is not None:
            if one.group(2):
                begun.pop(one.group(1), None)
            else:
                begun[one.group(1)] = None
    return list(begun)


def hung_told(output: str, why: str, waits: str) -> tuple[int, str]:
    """The exit and the words of tests that were ended for `why` while their processes waited in `waits`."""
    return HUNG, f"FAIL: ended, having {why}, in {', '.join(hung_in(output)) or 'no test its harness named'}; it waits in: {waits}\n{output}"


#: What `test_legs.judge` says of one command that lists or passes nothing, which a leg of several
#: commands (a binary whose tests all cfg out beside one that runs) may hold: the leg as a whole
#: is held to it (`read_leg`).
_EMPTY = ("the command lists no test", "no test passed")


def read_leg(parts: list[tuple[int, str, str, list[str]]]) -> Reading:
    """A leg's reading from its commands, each (exit, run output, listing, the command run):
    every command judged by the names its listing gives (`test_legs.judge`), the findings and
    names of all of them together, and a leg none of whose commands ran a test is red."""
    output = "".join(p[1] for p in parts)
    listed = names_listed([p[2] for p in parts])
    findings: list[str] = []
    names: list[str] = []
    passed = 0
    for status, out, listing, argv in parts:
        if status != 0:
            return Reading(status, output, listed=listed)
        said, ran = test_legs.judge(listing, out, 0, argv)
        findings += [f for f in said if not f.startswith(_EMPTY)]
        names += ran
        passed += test_legs.summed(out)[0]
    if not names:
        findings.append("the leg lists no test: its filter, features or cfg select nothing, the "
                        "shape a renamed or moved module leaves behind; re-point it in LEGS")
    elif passed == 0:
        findings.append("no test of the leg passed: every one it listed was ignored")
    return Reading(0, output, findings, sorted(set(names)), listed)


def judge(leg: Leg, reading: Reading, seconds: int) -> tuple[bool, str, str]:
    """A leg's verdict, and what it prints on stdout and on stderr."""
    shown_out = reading.output.rstrip("\n") + "\n"
    if reading.status != 0:
        return False, "", f"nondefault-tests: FAIL -- {leg.label} [{leg.key}] (exit {reading.status})\n" + shown_out
    if reading.findings:
        return False, "", (f"nondefault-tests: FAIL -- {leg.label} [{leg.key}]\n"
                           + "".join(f"  {f}\n" for f in reading.findings) + shown_out)
    # The leg's key and its own cost, so that the weights can be refreshed from a run log.
    return True, (f"  nondefault-tests: {leg.label} -> {len(reading.names)} test(s) "
                  f"[{leg.key}, {seconds}s]\n"), ""


def keep_time(path: Path | None, line: str) -> None:
    """A line of a time (a build's, a passed leg's) appended to the file a run was given
    (`--times`), which `weights-from-log` reads as it reads a log; nothing without one. A hosted
    shard keeps that file whatever its verdict, where its whole log is kept only when it fails, so
    every run measures the tables and not only a red one."""
    if path is not None:
        with path.open("a", encoding="utf-8") as fh:
            fh.write(line if line.endswith("\n") else line + "\n")


def keep_names(path: Path | None, key: str, names: list[str] | None) -> None:
    """What a leg listed, one block appended whole to the file a run was given (`--names`), its last line the
    count, so that a reader tells a block that was cut; nothing without a file or of a leg that did not list."""
    if path is not None and names is not None:
        with path.open("a", encoding="utf-8") as fh:
            fh.write("".join([f"leg {key}\n", *(f"test {name}\n" for name in names), f"end {key} {len(names)}\n"]))


#: The share of the build keys, and of the legs, a plan must weigh by a measured row for the
#: shards it deals to be a plan and not a guess, said with the run: run 48298372495 planned 474
#: keys at the median and every one of its eight shards overran its 30 minutes.
WEIGHED_SHARE = 0.9


def read_build_weights(text: str) -> dict[str, tuple[int, str | None]]:
    """The rows of `c1bnl_build_weights.tsv`: `<key name> <seconds> <key id>`, the id the one
    the build was measured on; a row of an id alone (`<key id> <seconds>`) is from before the
    keys had names, and weighs the build of that id."""
    rows: dict[str, tuple[int, str | None]] = {}
    for number, raw in enumerate(text.splitlines(), 1):
        fields = raw.split("#", 1)[0].split()
        if not fields:
            continue
        if len(fields) not in (2, 3) or not fields[1].isdigit():
            raise ValueError(f"line {number}: {raw!r} is not '<key name> <seconds> <key id>'")
        if fields[0] in rows:
            raise ValueError(f"line {number}: {fields[0]} has a second row")
        rows[fields[0]] = (int(fields[1]), fields[2] if len(fields) == 3 else None)
    return rows


@dataclass(frozen=True)
class Weighing:
    """How much of a plan its tables weigh: its keys, those whose build has a row measured on the
    build planned now and those whose row was measured on other features (still nearer than the
    median), and its legs and those with a row."""

    keys: int
    current: int
    stale: int
    legs: int
    legs_weighed: int

    def short(self) -> list[str]:
        """What a plan of shards lacks, a sentence each; nothing when both tables weigh enough."""
        out = []
        if self.keys and self.current + self.stale < WEIGHED_SHARE * self.keys:
            out.append(f"{self.current + self.stale} of {self.keys} build keys have a build weight "
                       f"({self.stale} of them measured on other features), under the "
                       f"{WEIGHED_SHARE:.0%} a plan of shards needs")
        if self.legs and self.legs_weighed < WEIGHED_SHARE * self.legs:
            out.append(f"{self.legs_weighed} of {self.legs} legs have a weight, under the "
                       f"{WEIGHED_SHARE:.0%} a plan of shards needs")
        return out


def key_weights(keys: list[Key], leg_weights: dict[str, int],
                build_rows: dict[str, tuple[int, str | None]],
                notes: list[str]) -> tuple[dict[str, int], Weighing]:
    """A key weighs its build and its legs' runs. A build is weighed by the row of its name, and by
    the row of its id when its name has none; a leg with no run row weighs the median run and is
    named; a key with no build row weighs the median build (none while no build is measured, the
    legs' rows then carrying their builds as they were measured before the build keys)."""
    known = [leg_weights[leg.key] for k in keys for leg in k.legs if leg.key in leg_weights]
    fallback = int(statistics.median(known)) if known else 1
    measured: dict[str, tuple[int, bool]] = {}
    for key in keys:
        if key.name in build_rows:
            seconds, on = build_rows[key.name]
            measured[key.id] = (seconds, on == key.id)
        elif key.id in build_rows:
            measured[key.id] = (build_rows[key.id][0], True)
    builds = [seconds for seconds, _ in measured.values()]
    build_fallback = int(statistics.median(builds)) if builds else 0
    unbuilt = len(keys) - len(measured)
    stale = sum(not current for _, current in measured.values())
    if builds and unbuilt:
        notes.append(f"{unbuilt} key(s) have no build weight; planned at the median, "
                     f"{build_fallback} s")
    if stale:
        notes.append(f"{stale} key(s) weigh a build measured on other features")
    weights = {}
    legs = weighed = 0
    for key in keys:
        total = measured.get(key.id, (build_fallback, False))[0]
        for leg in key.legs:
            legs += 1
            if leg.key in leg_weights:
                weighed += 1
                total += leg_weights[leg.key]
            else:
                total += fallback
                notes.append(f"{leg.key} has no weight; planned at the median, {fallback} s")
        weights[key.id] = total
    return weights, Weighing(len(keys), len(measured) - stale, stale, legs, weighed)


#: What the gate prints after a leg and after a build, read back from a run log (a hosted log
#: prefixes each line with its time).
LEG_TIME = re.compile(r"nondefault-tests: (.*) -> \d+ test\(s\) \[(\S+), (\d+)s\]\s*$")
#: A row of the record a landing files the timed lines into (`test_sets.render_times`).
RECORD_TIME = re.compile(r'"[^"/]+/(\S+)" = "(\S+) (\d+)(?:\.\d+)?"')
#: What a run prints of each leg it planned before it builds (`run`), its label and its key: a leg
#: a run planned and judged neither way was never reached, which a reader of the log tells apart
#: from a leg another shard ran (scripts/lib/verdict_ledger.py).
PLANNED = re.compile(r"nondefault-tests: planned (.*) \[(\S+)\]\s*$")
#: A build's line names its key and the id it was built at; a line of a log from before the keys had
#: names gives the id alone.
BUILD_TIME = re.compile(r"nondefault-tests: build (\S+)(?: (\S+))? -> (\d+)s\s*$")


def timed_line(tier: str, key: str, seconds: int, at: float) -> str:
    """A passed leg's time as `test_sets.times_from_log` reads it."""
    return f"test-sets timed: C1bnl {tier} {key} {time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime(at))} {seconds}\n"


def record_times(lines) -> dict[str, int]:
    """The seconds of each leg in the lines of a times record, the latest of the tiers that hold it."""
    rows = sorted((m[2], m[1], int(m[3])) for m in map(RECORD_TIME.fullmatch, lines) if m)
    return {key: seconds for _, key, seconds in rows}


def log_times(lines) -> tuple[dict[str, tuple[int, str]], dict[str, tuple[int, str | None]]]:
    """The run seconds and label of each leg, and the build seconds of each key with the id it was
    built at, a run log prints; a later line of one name wins."""
    legs: dict[str, tuple[int, str]] = {}
    builds: dict[str, tuple[int, str | None]] = {}
    for line in lines:
        if m := BUILD_TIME.search(line):
            builds[m[1]] = (int(m[3]), m[2])
        elif m := LEG_TIME.search(line):
            legs[m[2]] = (int(m[3]), m[1])
    return legs, builds


def merged_table(text: str, updates: dict[str, tuple[int, str | None]],
                 ids: dict[str, str | None] | None = None) -> str:
    """A weights table with `updates` written over its rows: its leading comment kept, a row
    kept unless updated, a comment kept unless the update brings one, rows by name. With `ids`,
    the field after the seconds of each updated row is its id there (the build's, none for a row
    of an id alone); a row not updated keeps its own."""
    head: list[str] = []
    rows: dict[str, tuple[int, str | None, str | None]] = {}
    for raw in text.splitlines():
        line, sep, comment = raw.partition("#")
        if not line.strip():
            if not rows:
                head.append(raw)
            continue
        name, seconds, *field = line.split()
        rows[name] = (int(seconds), field[0] if field else None, comment.strip() if sep else None)
    for name, (seconds, comment) in updates.items():
        _, field, kept = rows.get(name, (0, None, None))
        if ids is not None and name in ids:
            field = ids[name]
        rows[name] = (seconds, field, comment if comment is not None else kept)
    body = [f"{name} {seconds}" + (f" {field}" if field else "") + (f"  # {comment}" if comment else "")
            for name, (seconds, field, comment) in sorted(rows.items())]
    return "\n".join(head + body) + "\n"


def deal(keys: list[Key], weights: dict[str, int], shards: int) -> dict[str, int]:
    """The shard of each key."""
    parts = census_shard_plan.plan([(k.id, "all-targets") for k in keys], weights, shards, [])
    return {kid: shard for shard, part in enumerate(parts) for kid in part}


def build_order(keys: list[Key], weights: dict[str, int]) -> list[Key]:
    """A shard's keys in the order it builds them: a package's keys together, since they share
    most units, the heaviest package first and its heaviest key first."""
    per_pkg: dict[str, int] = {}
    for key in keys:
        per_pkg[key.spelling.pkg] = per_pkg.get(key.spelling.pkg, 0) + weights[key.id]
    return sorted(keys, key=lambda k: (-per_pkg[k.spelling.pkg], k.spelling.pkg,
                                       -weights[k.id], k.id))


def plan_lines(legs: list[Leg], keys: list[Key], owner: dict[str, int],
               weights: dict[str, int], shards: int) -> list[str]:
    lines = []
    for shard in range(shards):
        mine = [k for k in keys if owner[k.id] == shard]
        for position, key in enumerate(build_order(mine, weights)):
            targets = "*" if key.targets is None else ",".join(key.targets)
            lines.append("\t".join(("key", key.id, str(shard), str(position),
                                    shown(key.spelling.env, build_argv(key)), targets)))
    of_leg = {leg.idx: key.id for key in keys for leg in key.legs}
    for leg in sorted(legs, key=lambda leg: leg.idx):
        lines.append("\t".join(("leg", leg.key, of_leg[leg.idx], leg.scope, leg.label,
                                shown(leg.env, leg_argv(leg)))))
    return lines


def tree_features(crates: Path, pkg: str, no_default: bool, names: tuple[str, ...]) -> list[str]:
    """The features cargo resolves for `pkg` when its tests are built with these arguments."""
    argv = ["cargo", "tree", "-p", pkg, "-e", "normal,build,dev", "--depth", "0", "--prefix",
            "none", "-f", "{p}|{f}", "--quiet"]
    if no_default:
        argv.append("--no-default-features")
    if names:
        argv += ["--features", ",".join(names)]
    done = subprocess.run(argv, cwd=crates, capture_output=True, text=True, errors="replace",
                          check=False)
    line = next((ln for ln in done.stdout.splitlines() if ln.startswith(f"{pkg} ") and "|" in ln),
                None)
    if done.returncode != 0 or line is None:
        tail = " ".join(done.stderr.split()[-40:])
        raise ValueError(f"cargo tree could not resolve the features of {pkg} for "
                         f"{'--no-default-features ' if no_default else ''}{','.join(names)}: {tail}")
    return sorted(f for f in line.split("|", 1)[1].strip().split(",") if f)


def tree_resolver(crates: Path, legs: list[Leg], cache: Path | None,
                  ask: Callable[[Path, str, bool, tuple[str, ...]], list[str]],
                  pool: wz_jobs.PoolOf) -> Resolver:
    """A resolver over `cargo tree` (`ask`, `tree_features` for a run), asked once for each
    spelling the legs use, on `pool` (`wz_jobs.thread_pool` for a run). The shard and the run of
    one gate invocation share the answers through `cache`."""
    def name(pkg: str, no_default: bool, names: tuple[str, ...]) -> str:
        return f"{pkg}\t{int(no_default)}\t{','.join(names)}"

    known: dict[str, list[str]] = {}
    if cache is not None and cache.is_file() and cache.stat().st_size:
        known = json.loads(cache.read_text(encoding="utf-8"))
    wanted = sorted({(leg.pkg, *requested(leg)) for leg in legs})
    missing = [w for w in wanted if name(*w) not in known]
    with pool(len(missing)) as running:
        for w, got in zip(missing, running.map(lambda w: ask(crates, *w), missing)):
            known[name(*w)] = got
    if cache is not None and missing:
        cache.write_text(json.dumps(known, sort_keys=True), encoding="utf-8")
    return lambda pkg, no_default, names: tuple(known[name(pkg, no_default, names)])


def only_part(legs: list[Leg], part: str | None) -> list[Leg]:
    """The legs a run of one part of Layer C1bnl runs: those of the build `part` names
    (`row_table.names_by_part`), or every leg for none. ValueError where no build is that part."""
    if part is None:
        return legs
    names = row_table.names_by_part((leg.key, (leg.pkg, frozenset(leg.env), requested(leg))) for leg in legs).get(part)
    if names is None:
        raise ValueError(f"no build of this run is the part {part} (row_table.names_by_part)")
    return [leg for leg in legs if leg.key in names]


def parts(table_text: str) -> list[str]:
    """The parts of a lane that runs the table of legs `table_text`, one a build, in table order."""
    return list(row_table.legs_by_part(row_table.legs(row_table.parse(table_text))))


def weights_of(part: str | None, weights_file: Path, build_file: Path
               ) -> tuple[dict[str, int], dict[str, tuple[int, str | None]]]:
    """The run and build weights a plan deals by. A run of one part is one build on no shard, so nothing
    is dealt and neither table is opened: `lane_digest.LEG_WEIGHTS` leaves both out of its key."""
    if part is not None:
        return {}, {}
    return (census_shard_plan.read_weights(weights_file.read_text(encoding="utf-8")),
            read_build_weights(build_file.read_text(encoding="utf-8")))


def planned(records: Path, weights_file: Path, build_file: Path, shards: int,
            notes: list[str], cache: Path | None, part: str | None = None
            ) -> tuple[list[Leg], list[Key], dict[str, int], dict[str, int], Weighing]:
    legs = only_part(parse_records(records.read_text(encoding="utf-8")), part)
    resolve = tree_resolver(HERE.parents[1] / "crates", legs, cache, tree_features, wz_jobs.thread_pool)
    keys = group(legs, resolve)
    problems = check_plan(legs, keys, resolve)
    if problems:
        raise ValueError("the plan is refused: " + "; ".join(problems))
    leg_rows, build_rows = weights_of(part, weights_file, build_file)
    weights, weighing = key_weights(keys, leg_rows, build_rows, notes if part is None else [])
    return legs, keys, weights, deal(keys, weights, shards), weighing


@dataclass(frozen=True)
class TestExe:
    name: str
    kind: str
    path: str
    package_id: str


def read_manifest(lines) -> tuple[list[TestExe], dict[str, str], list[str]]:
    """From a key's build messages: its test executables, each package's `OUT_DIR`, and the native
    library directories its build scripts linked."""
    exes: dict[str, TestExe] = {}
    out_dirs: dict[str, str] = {}
    linked: list[str] = []
    for msg in artifact_filenames.messages_of(lines):
        reason = msg.get("reason")
        if (reason == "compiler-artifact" and (msg.get("profile") or {}).get("test") is True
                and msg.get("executable")):
            target = msg.get("target") or {}
            kinds = target.get("kind") or [""]
            exes[msg["executable"]] = TestExe(target.get("name", ""), kinds[0], msg["executable"],
                                              msg.get("package_id", ""))
        elif reason == "build-script-executed":
            if msg.get("out_dir"):
                out_dirs[msg.get("package_id", "")] = msg["out_dir"]
            for path in msg.get("linked_paths") or []:
                linked.append(path.split("=", 1)[1] if "=" in path else path)
    return list(exes.values()), out_dirs, linked


def kind_rank(kind: str) -> int:
    """cargo's order of a package's test binaries: the library, then bins, then test targets."""
    return {"bin": 1, "test": 2, "example": 3, "bench": 4}.get(kind, 0)


def selected(leg: Leg, exes: list[TestExe], package_id: str) -> list[TestExe]:
    target = leg_target(leg)
    mine = [e for e in exes if e.package_id == package_id]
    if target is not None:
        mine = [e for e in mine if e.kind == "test" and e.name == target]
    return sorted(mine, key=lambda e: (kind_rank(e.kind), e.name))


def run_filter(leg: Leg) -> tuple[str, ...]:
    """The leg's filter without the target it names: what a test binary is given."""
    return leg.filter[2:] if leg_target(leg) is not None else leg.filter


def exec_argv(leg: Leg, exe: TestExe) -> list[str]:
    return [exe.path, *run_filter(leg), "--quiet", *harness_args(leg)]


def doc_argv(leg: Leg) -> list[str]:
    argv = ["test", "-p", leg.pkg, *leg.features, "--doc", *run_filter(leg), "--quiet"]
    if harness_args(leg):
        argv += ["--", *harness_args(leg)]
    return argv


def has_doctests(pkg: dict) -> bool:
    return any(t.get("doctest") and set(t.get("kind") or ()) & set(DOCTESTABLE)
               for t in pkg.get("targets") or ())


def exec_env(base: dict[str, str], pkg: dict, exe: TestExe, out_dir: str | None,
             dylib: list[str], cargo: str) -> dict[str, str]:
    """The environment cargo gives a test it runs: the package's `CARGO_*` variables, `OUT_DIR`
    when the package has a build script, and the library path with the target's directories."""
    env = dict(base)
    manifest = Path(pkg["manifest_path"])
    version = pkg["version"]
    core, _, pre = version.partition("-")
    major, minor, patch = (core.split(".") + ["0", "0", "0"])[:3]
    env.update({
        "CARGO": cargo,
        "CARGO_MANIFEST_DIR": str(manifest.parent),
        "CARGO_MANIFEST_PATH": str(manifest),
        "CARGO_PKG_NAME": pkg["name"],
        "CARGO_PKG_VERSION": version,
        "CARGO_PKG_VERSION_MAJOR": major,
        "CARGO_PKG_VERSION_MINOR": minor,
        "CARGO_PKG_VERSION_PATCH": patch,
        "CARGO_PKG_VERSION_PRE": pre,
        "CARGO_PKG_AUTHORS": ":".join(pkg.get("authors") or ()),
        "CARGO_PKG_DESCRIPTION": pkg.get("description") or "",
        "CARGO_PKG_HOMEPAGE": pkg.get("homepage") or "",
        "CARGO_PKG_REPOSITORY": pkg.get("repository") or "",
        "CARGO_PKG_LICENSE": pkg.get("license") or "",
        "CARGO_PKG_LICENSE_FILE": pkg.get("license_file") or "",
        "CARGO_PKG_RUST_VERSION": pkg.get("rust_version") or "",
        "CARGO_PKG_README": pkg.get("readme") or "",
        "CARGO_CRATE_NAME": exe.name.replace("-", "_"),
        "CARGO_PRIMARY_PACKAGE": "1",
    })
    if out_dir:
        env["OUT_DIR"] = out_dir
    if exe.kind == "bin":
        env["CARGO_BIN_NAME"] = exe.name
    path = list(dylib)
    if base.get("LD_LIBRARY_PATH"):
        path.append(base["LD_LIBRARY_PATH"])
    env["LD_LIBRARY_PATH"] = os.pathsep.join(path)
    return env


def disagreement(cargo: Reading, exe: Reading) -> str | None:
    """Why the two drivers' readings of one leg differ, or None when they agree: an exit, or the
    tests each ran. A test is compared by its path alone, since the cargo driver names a binary by
    its target and the exec driver by its file."""
    def said(r: Reading) -> str:
        return f"ran {len(r.names)}" if r.status == 0 else f"failed (exit {r.status})"

    def paths(r: Reading) -> collections.Counter[str]:
        return collections.Counter(name.split("|", 2)[-1] for name in r.names)

    if said(cargo) != said(exe):
        return f"the drivers disagree: cargo {said(cargo)}, exec {said(exe)}"
    if paths(cargo) != paths(exe):
        alone = sorted((paths(cargo) - paths(exe)).elements())[:3]
        other = sorted((paths(exe) - paths(cargo)).elements())[:3]
        return (f"the drivers ran different tests: cargo alone {', '.join(alone) or 'none'}; "
                f"exec alone {', '.join(other) or 'none'}")
    return None


def engine_env(printed: str) -> dict[str, str]:
    """The variables the engine script printed, one `NAME=value` a line; others are ignored."""
    out = {}
    for line in printed.splitlines():
        name, sep, value = line.partition("=")
        if sep and name in ENGINE_VARS:
            out[name] = value
    return out


def reaches_rocksdb(crates: Path, pkg: str, extra: list[str]) -> bool:
    """Whether a build of `pkg` with the feature arguments `extra` holds `librocksdb-sys`. A
    graph cargo could not resolve counts as holding it: the engine is then provisioned for nothing
    at worst, where the other reading would let a leg compile the crate's own engine unseen."""
    done = subprocess.run(["cargo", "tree", "-p", pkg, *extra, "-e", "normal,build,dev",
                           "-i", "librocksdb-sys", "--depth", "0", "--quiet"],
                          cwd=crates, capture_output=True, text=True, errors="replace",
                          check=False)
    if done.returncode == 0:
        return "librocksdb-sys" in done.stdout
    return "did not match any packages" not in done.stderr


def rocksdb_keys(crates: Path, order: list[Key], reaches: Callable[[Path, str, list[str]], bool],
                 pool: wz_jobs.PoolOf) -> list[Key]:
    """The keys whose build holds `librocksdb-sys` (`reaches`, `reaches_rocksdb` for a run),
    asked on `pool` (`wz_jobs.thread_pool` for a run): a package that cannot reach it with every
    feature on is not asked again key by key."""
    pkgs = sorted({k.spelling.pkg for k in order})
    with pool(len(order)) as running:
        can = dict(zip(pkgs, running.map(lambda p: reaches(crates, p, ["--all-features"]), pkgs)))
        asked = [k for k in order if can[k.spelling.pkg]]

        holds = list(running.map(lambda k: reaches(crates, k.spelling.pkg, key_feature_args(k)),
                                 asked))
    return [k for k, held in zip(asked, holds) if held]


def engine_store() -> Path:
    base = os.environ.get("XDG_CACHE_HOME") or str(Path.home() / ".cache")
    return Path(base) / "watching-zenoh" / "rocksdb-engine"


def provision_engine(repo: Path) -> tuple[dict[str, str] | None, str]:
    """The engine's variables, or None and why it could not be had."""
    env = dict(os.environ)
    env["WZ_ROCKSDB_ENGINE_STORE"] = str(engine_store())
    done = subprocess.run(["bash", str(repo / "scripts" / "build-rocksdb-engine.sh")], cwd=repo,
                          env=env, capture_output=True, text=True, errors="replace", check=False)
    if done.returncode != 0:
        tail = "\n".join(done.stderr.splitlines()[-15:])
        return None, f"scripts/build-rocksdb-engine.sh exited {exit_status(done.returncode)}:\n{tail}"
    got = engine_env(done.stdout)
    if "ROCKSDB_LIB_DIR" not in got:
        return None, "scripts/build-rocksdb-engine.sh printed no ROCKSDB_LIB_DIR"
    return got, ""


def split_ready(built: dict[Path, set[str]], held: set[str]) -> tuple[list[Path], list[Path]]:
    """The finished keys' build messages whose test units may be given back now, and those to keep
    for later: a unit that a key still in flight also lists (built or found current) is that key's
    too, so no unit of a finished key is evicted while another key may still run it."""
    now = [log for log, exes in built.items() if not exes & held]
    later = [log for log, exes in built.items() if exes & held]
    return now, later


#: How make names the descriptors of its jobserver in `MAKEFLAGS`.
JOBSERVER = re.compile(r"--jobserver-(?:auth|fds)=(\d+),(\d+)")


def jobserver_fds(env: dict[str, str]) -> tuple[int, ...]:
    """The descriptors of the jobserver the environment names (`--jobserver-auth=R,W`, the last one
    of each variable, as make reads it); a fifo jobserver (`fifo:PATH`) needs no descriptor."""
    fds: list[int] = []
    for name in ("CARGO_MAKEFLAGS", "MAKEFLAGS", "MFLAGS"):
        found = JOBSERVER.findall(env.get(name, ""))
        if found:
            for fd in map(int, found[-1]):
                if fd not in fds:
                    fds.append(fd)
    return tuple(fds)


def open_fds(fds: tuple[int, ...]) -> tuple[int, ...]:
    def is_open(fd: int) -> bool:
        try:
            os.fstat(fd)
        except OSError:
            return False
        return True

    return tuple(fd for fd in fds if is_open(fd))


def exit_status(code: int) -> int:
    return 128 - code if code < 0 else code


@dataclass
class Facts:
    """What the exec driver needs of the workspace and the toolchain."""

    packages: dict[str, dict]
    sysroot_libs: list[str]
    cargo: str


def gather_facts(crates: Path) -> Facts:
    def out(*argv: str) -> str:
        return subprocess.run(argv, cwd=crates, capture_output=True, text=True, check=True).stdout

    meta = json.loads(out("cargo", "metadata", "--no-deps", "--format-version", "1"))
    host = next((ln.split(":", 1)[1].strip() for ln in out("rustc", "-vV").splitlines()
                 if ln.startswith("host:")), None)
    if host is None:
        raise RuntimeError("rustc -vV names no host")
    sysroot = Path(out("rustc", "--print", "sysroot").strip())
    return Facts({p["name"]: p for p in meta["packages"]},
                 [str(sysroot / "lib" / "rustlib" / host / "lib")],
                 os.environ.get("CARGO") or shutil.which("cargo") or "cargo")


def take_slot(base: Path, root: Path) -> tuple[int, Path, int]:
    """The first target directory no other process holds, and the descriptor that holds it."""
    for n in range(SLOTS):
        where = base if n == 0 else root / f"slot-{n}"
        where.mkdir(parents=True, exist_ok=True)
        fd = os.open(where / SLOT_LOCK, os.O_RDWR | os.O_CREAT | os.O_CLOEXEC, 0o644)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            os.close(fd)
            continue
        return n, where, fd
    raise RuntimeError(f"all {SLOTS} target slots under {root} are held")


@dataclass
class Built:
    status: int
    output: str
    messages: Path
    seconds: int
    #: The doc tests of each leg that selects the library, run by the builder (`doc_tests`): the
    #: leg's index, then the exit and the output of its `cargo test --doc`.
    #: Each leg's doc tests as the builder ran them: (exit, run output, listing, the command).
    docs: dict[int, tuple[int, str, str, list[str]]] = field(default_factory=dict)


class Slot:
    """One process's builds and runs in its target slot (the docstring's run)."""

    def __init__(self, repo: Path, target: Path, order: list[Key], ahead: int, keep: bool,
                 driver: str, facts: Facts | None, times: Path | None = None, tier: str | None = None,
                 names: Path | None = None):
        self.crates = repo / "crates"
        self.target = target
        self.profile = target / "debug"
        self.order = order
        self.ahead = queue.Queue(maxsize=ahead)
        self.keep = keep
        self.driver = driver
        self.facts = facts
        self.times = times
        self.tier = tier
        self.names = names
        # The jobserver the environment names is handed on to every child, as cargo hands it on:
        # a child that reads `MAKEFLAGS` without its descriptors warns that it cannot reach it.
        self.pass_fds = open_fds(jobserver_fds(dict(os.environ)))
        self.done = {k.id: threading.Event() for k in order}
        self.pending: list[Path] = []
        # The build messages of the keys built and not yet finished, by key id.
        self.inflight: dict[str, Path] = {}
        self.ran: set[int] = set()
        self.failed = False
        self.lock = threading.Lock()
        self.tmp = Path(tempfile.mkdtemp(prefix="wz-nondefault-legs-"))

    def say(self, out: str = "", err: str = "") -> None:
        with self.lock:
            if out:
                sys.stdout.write(out)
                sys.stdout.flush()
            if err:
                sys.stderr.write(err)
                sys.stderr.flush()

    def timed(self, out: str) -> None:
        """Says a time line and keeps it (`keep_time`); the builder and the legs both write one."""
        self.say(out)
        with self.lock:
            keep_time(self.times, out)

    def fail(self, err: str = "") -> None:
        with self.lock:
            self.failed = True
        self.say(err=err)

    def env_with(self, words: tuple[str, ...]) -> dict[str, str]:
        env = dict(os.environ)
        env["CARGO_TARGET_DIR"] = str(self.target)
        for word in words:
            name, _, value = word.partition("=")
            env[name] = value
        return env

    def compile_key(self, position: int, key: Key) -> Built:
        messages = self.tmp / f"{position}.json"
        started = time.monotonic()
        with messages.open("w", encoding="utf-8") as log:
            done = subprocess.run(["cargo", *build_argv(key)], cwd=self.crates,
                                  env=self.env_with(key.spelling.env), stdout=log,
                                  stderr=subprocess.PIPE, text=True, errors="replace", check=False,
                                  pass_fds=self.pass_fds)
        return Built(exit_status(done.returncode), done.stderr, messages,
                     round(time.monotonic() - started))

    def give_back(self, wait: bool) -> None:
        """Evict the test units of the keys whose legs have all run, except a unit a key in flight
        lists too.

        Two keys of different spellings were one unit to cargo when keys were the spelling: a
        feature one row names and another row's feature implies resolved to the same set, and the
        second key's build found the first's units current. Evicting the first key's units after
        its last leg then took the executable the second key's legs were about to run (exit 101, no
        test output, its key built in 0 s). Keys are now the resolved feature set, so two rows of
        one set are one key; two keys still name the same units when they differ only in `@env`
        words, which cargo's unit hash does not hold, or in a `<dependency>/<feature>` word the
        package's features already turn on. The `@env` barrier orders the first, and this hold is
        the guard that keeps a key in flight from losing a unit to a finished one in both: a finished key whose units a key in flight lists waits until that key has
        finished as well."""
        if self.keep:
            return
        with self.lock:
            ready, self.pending = self.pending, []
            inflight = list(self.inflight.values())
        if not ready or not self.profile.is_dir():
            with self.lock:
                self.pending = ready + self.pending
            return
        held: set[str] = set()
        for messages in inflight:
            with messages.open(encoding="utf-8", errors="replace") as fh:
                held |= {exe.path for exe in read_manifest(fh)[0]}
        built: dict[Path, set[str]] = {}
        for messages in ready:
            with messages.open(encoding="utf-8", errors="replace") as fh:
                built[messages] = artifact_filenames.built_executables(fh)
        now, later = split_ready(built, held)
        with self.lock:
            self.pending = later + self.pending
        if not now:
            return
        sink = io.StringIO()
        code = artifact_reap.evict(self.profile, now, wait, out=sink)
        self.say(sink.getvalue())
        if code == artifact_reap.EX_TEMPFAIL:
            with self.lock:
                self.pending = now + self.pending
            return
        if code != 0:
            self.fail(f"nondefault-tests: FAIL -- the eviction of the legs' test units exited "
                      f"{code}; the units stay whole in the target\n")
        for messages in now:
            messages.unlink(missing_ok=True)

    def builder(self) -> None:
        try:
            after_env = False
            for position, key in enumerate(self.order):
                if key.spelling.env or after_env:
                    for earlier in self.order[:position]:
                        self.done[earlier.id].wait()
                self.give_back(wait=True)
                built = self.compile_key(position, key)
                with self.lock:
                    self.inflight[key.id] = built.messages
                if built.status == 0:
                    self.timed(f"  nondefault-tests: build {key.name} {key.id} -> {built.seconds}s\n")
                    if self.driver != "cargo":
                        self.doc_tests(key, built)
                else:
                    self.say(f"  nondefault-tests: build {key.name} {key.id} failed (exit {built.status});"
                             " each of its legs builds its own\n")
                self.ahead.put((key, built))
                after_env = bool(key.spelling.env)
        except Exception as err:  # noqa: BLE001  (any stop is reported, and the legs left FAIL)
            self.fail(f"nondefault-tests: FAIL -- the build phase stopped: {err}\n")
        finally:
            self.ahead.put(None)

    def doc_tests(self, key: Key, built: Built) -> None:
        """Run the doc tests of the key's legs that select the library, here, between two builds.

        rustdoc compiles a doc test when it runs it, under cargo's lock of the target, so a doc
        test run by the runner would wait for the builder's next build; run by the builder it
        holds the lock only when no build does, and the runner takes no lock of cargo at all."""
        pkg = self.facts.packages.get(key.spelling.pkg) if self.facts else None
        if pkg is None or not has_doctests(pkg):
            return
        for leg in key.legs:
            if leg_target(leg) is not None:
                continue
            argv = ["cargo", *doc_argv(leg)]
            env = self.env_with(leg.env)
            status, output = self.told(test_legs.leg_argv(argv, False), self.crates, env)
            built.docs[leg.idx] = (status, output, self.list_tests(test_legs.leg_argv(argv, True), self.crates, env), argv)

    def list_tests(self, argv: list[str], cwd: Path, env: dict[str, str]) -> str:
        """What the harness of a leg lists, by `argv` (`listing_told`)."""
        done = subprocess.run(argv, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace",
                              check=False, pass_fds=self.pass_fds)
        return listing_told(done.returncode, done.stdout)

    def told(self, argv: list[str], cwd: Path, env: dict[str, str]) -> tuple[int, str]:
        """How the tests `argv` runs ended, and what they printed. Tests that hang are ended here, and the first line says
        which: bx keeps one line of a red leg. One that waits for cargo's lock of the target hangs only once the builder
        that holds it stands still too."""
        lines: list[str] = []
        try:
            status = run_watch.call_watching(argv, env, lines.append, run_watch.IDLE_SECS, run_watch.LOOK_SECS, lambda _spent: None,
                                             cwd=cwd, pass_fds=self.pass_fds, silent=SILENT_SECS, beside=True)
        except run_watch.Hung as err:
            return hung_told("".join(lines), err.why, str(err))
        return exit_status(status), "".join(lines)

    def cargo_leg(self, leg: Leg, built: Built) -> Reading:
        argv = ["cargo", *leg_argv(leg)]
        run, listing = test_legs.leg_argv(argv, False), test_legs.leg_argv(argv, True)
        if built.status != 0:
            # The key's build failed: the leg builds what it selects, as it did alone, its units
            # recorded with the key's so that they are given back with them. The listing after it
            # finds them built.
            run = ["python3", str(self.crates.parent / "scripts" / "lib" / "run_tests.py"), "--profile",
                   str(self.profile), "--messages", str(built.messages), "--", *run[1:]]
        env = self.env_with(leg.env)
        status, output = self.told(run, self.crates, env)
        return read_leg([(status, output, self.list_tests(listing, self.crates, env), argv)])

    def exec_leg(self, leg: Leg, built: Built, manifest) -> Reading:
        exes, out_dirs, linked = manifest
        pkg = self.facts.packages.get(leg.pkg) if self.facts else None
        if pkg is None:
            return Reading(1, f"cargo metadata names no package {leg.pkg}\n")
        inside = str(self.target) + os.sep
        dylib = [p for p in linked if p.startswith(inside)]
        dylib += [str(self.profile), *self.facts.sysroot_libs]
        parts: list[tuple[int, str, str, list[str]]] = []
        ended = False
        base = self.env_with(leg.env)
        for exe in selected(leg, exes, pkg["id"]):
            argv = exec_argv(leg, exe)
            at, env = Path(pkg["manifest_path"]).parent, exec_env(base, pkg, exe, out_dirs.get(pkg["id"]), dylib, self.facts.cargo)
            # Once one has failed the rest are listed and not run: the leg's names are all of them.
            status, output = (0, "") if ended else self.told(test_legs.leg_argv(argv, False), at, env)
            parts.append((status, output, self.list_tests(test_legs.leg_argv(argv, True), at, env), argv))
            ended = ended or status != 0
        if leg.idx in built.docs:
            parts.append(built.docs[leg.idx])
        elif leg_target(leg) is None and has_doctests(pkg):
            return Reading(1, "".join(p[1] for p in parts) + "the builder ran no doc tests for this leg\n")
        return read_leg(parts)

    def leg(self, leg: Leg, built: Built, manifest) -> None:
        self.ran.add(leg.idx)
        started = time.monotonic()
        other = None
        if built.status != 0 or self.driver == "cargo":
            reading = self.cargo_leg(leg, built)
        elif self.driver == "exec":
            reading = self.exec_leg(leg, built, manifest)
        else:
            reading = self.cargo_leg(leg, built)
            other = self.exec_leg(leg, built, manifest)
        reach(f"ran {leg.key}")
        self.settle(leg, reading, other, round(time.monotonic() - started), time.time())

    def settle(self, leg: Leg, reading: Reading, other: Reading | None, seconds: int, at: float) -> None:
        """Judges what a leg gave, says it and keeps its names and its time, `at` being when it ended."""
        keep_names(self.names, leg.key, reading.listed)
        passed, out, err = judge(leg, reading, seconds)
        why = disagreement(reading, other) if other is not None else None
        if why is not None and other is not None:
            passed = False
            err += (f"nondefault-tests: FAIL -- {leg.label} [{leg.key}]: {why}\n"
                    + other.output.rstrip("\n") + "\n")
        if passed:
            self.timed(out)
            if self.tier is not None:
                self.say(timed_line(self.tier, leg.key, seconds, at))
        else:
            self.say(out, err)
            self.fail()

    def drive(self) -> int:
        thread = threading.Thread(target=self.builder, daemon=True)
        thread.start()
        try:
            while True:
                item = self.ahead.get()
                if item is None:
                    break
                key, built = item
                manifest = None
                if built.status == 0 and self.driver != "cargo":
                    with built.messages.open(encoding="utf-8", errors="replace") as fh:
                        manifest = read_manifest(fh)
                for leg in key.legs:
                    self.leg(leg, built, manifest)
                with self.lock:
                    self.inflight.pop(key.id, None)
                    self.pending.append(built.messages)
                self.done[key.id].set()
        finally:
            for event in self.done.values():
                event.set()
        thread.join()
        self.give_back(wait=True)
        shutil.rmtree(self.tmp, ignore_errors=True)
        for key in self.order:
            for leg in key.legs:
                if leg.idx not in self.ran:
                    self.fail(f"nondefault-tests: FAIL -- {leg.label} [{leg.key}] was not run: the build "
                              "phase stopped before its key\n")
        return 1 if self.failed else 0


def reach(line: str) -> None:
    """One line of what this run reached, appended to the file the lane names; nothing when no lane
    named one (a run of the hook, or by hand)."""
    path = os.environ.get(REACH_ENV)
    if path:
        with open(path, "a", encoding="utf-8") as fh:
            fh.write(line + "\n")


def run(order: list[Key], drive: Callable[[list[Key]], int]) -> int:
    """Says what this run planned before anything builds, so a shard that owns no key still says 0,
    then has `drive` (`drive_keys` for the command) build and run the keys; no key drives nothing."""
    reach(f"planned {sum(len(key.legs) for key in order)}")
    for key in order:
        for leg in key.legs:
            print(f"  nondefault-tests: planned {leg.label} [{leg.key}]", flush=True)
    if not order:
        return 0
    return drive(order)


def drive_keys(repo: Path, target: Path, slots: Path, order: list[Key], times: Path | None = None,
               tier: str | None = None, names: Path | None = None) -> int:
    driver = os.environ.get("WZ_LEGS_DRIVER", "exec")
    if driver not in DRIVERS:
        print(f"nondefault-tests: FAIL -- WZ_LEGS_DRIVER={driver} is none of {', '.join(DRIVERS)}",
              file=sys.stderr)
        return 1
    ahead = os.environ.get("WZ_LEGS_AHEAD", "2")
    if not ahead.isdigit() or int(ahead) < 1:
        print(f"nondefault-tests: FAIL -- WZ_LEGS_AHEAD={ahead} is not a positive count",
              file=sys.stderr)
        return 1
    failed = False
    engine_keys = rocksdb_keys(repo / "crates", order, reaches_rocksdb, wz_jobs.thread_pool)
    if engine_keys and "ROCKSDB_LIB_DIR" in os.environ:
        print(f"  rocksdb: the engine the environment names, {os.environ['ROCKSDB_LIB_DIR']}",
              flush=True)
    elif engine_keys:
        got, why = provision_engine(repo)
        if got is None:
            failed = True
            for key in engine_keys:
                for leg in key.legs:
                    print(f"nondefault-tests: FAIL -- {leg.label} [{leg.key}]: its build links the shared "
                          f"RocksDB engine, which could not be had: {why}", file=sys.stderr)
            order = [k for k in order if k not in engine_keys]
        else:
            os.environ.update(got)
            print(f"  rocksdb: the shared engine, {got['ROCKSDB_LIB_DIR']}", flush=True)
    if not order:
        return 1 if failed else 0
    facts = None
    if driver != "cargo":
        try:
            facts = gather_facts(repo / "crates")
        except (subprocess.SubprocessError, ValueError, KeyError) as err:
            raise RuntimeError(f"the exec driver could not read the workspace: {err}") from err
    n, where, _held = take_slot(target, slots)
    print(f"  legs: target slot {n} ({where}), {len(order)} build key(s), driver {driver}",
          flush=True)
    slot = Slot(repo, where, order, int(ahead), os.environ.get("WZ_KEEP_TEST_EXECUTABLES") == "1",
                driver, facts, times, tier, names)
    return 1 if slot.drive() != 0 or failed else 0


def selftest() -> int:
    # What this module's own imports loaded, before a case below loads the mode `forms`.
    loaded = {"leg_forms", "lane_digest", "runci_plan"} & set(sys.modules)

    def rec(idx, key, pkg, feats, filt="", env="", skips="", scope="hook"):
        return "\t".join((str(idx), key, scope, pkg, env, feats, filt, skips, f"label {key}"))

    text = "\n".join((
        rec(0, "a:*:1", "a", US.join(("--features", "x,y"))),
        rec(1, "a:m:::2", "a", US.join(("--features", "y,x")), "m::", skips=US.join(("--skip", "t"))),
        rec(2, "a:--test=f:3", "a", US.join(("--features", "x")), US.join(("--test", "f"))),
        rec(3, "a:--test=g:3", "a", US.join(("--features", "x")), US.join(("--test", "it", "files::g::"))),
        rec(4, "a:*:4", "a", US.join(("--features", "x")), env="WZ_A=off"),
        rec(5, "b:*:5", "b", US.join(("--no-default-features", "--features", "z"))),
    )) + "\n"
    legs = parse_records(text)
    assert [leg.idx for leg in legs] == [0, 1, 2, 3, 4, 5], legs
    # Red if a part leaves out a leg of its build, runs one of another (its package, its features or its environment differ),
    # every leg, or nothing without saying so; and if the name of a leg that is not the first of its build is a part.
    assert [leg.key for leg in only_part(legs, row_table.leg_part("a:*:1"))] == ["a:*:1", "a:m:::2"], legs
    assert [leg.key for leg in only_part(legs, row_table.leg_part("a:--test=f:3"))] == ["a:--test=f:3", "a:--test=g:3"], legs
    assert [leg.key for leg in only_part(legs, row_table.leg_part("a:*:4"))] == ["a:*:4"], legs
    assert only_part(legs, None) == legs
    # Red if a run of one part opens a table of weights, which its key does not hold.
    no_file = Path("no-such-table.tsv")
    assert weights_of("a.1", no_file, no_file) == ({}, {})
    try:
        raise AssertionError(weights_of(None, no_file, no_file))
    except FileNotFoundError:
        pass
    for gone in ("c:*:9", "a:m:::2"):
        try:
            only_part(legs, row_table.leg_part(gone))
            raise AssertionError(f"{gone}, which no part is named by, was planned")
        except ValueError:
            pass
    listed = parts(row_table.legs_text(["a|hook|x|m::|", "b|lane|-default,z||", "a|lane|x|n::|"]))
    assert listed == [row_table.leg_part("a:m:::0"), row_table.leg_part("b:*:1")], listed
    # What cargo resolves each spelling to, as `cargo tree` would answer: the defaults joined.
    resolved = {("a", False, ("x", "y")): ("default", "x", "y"), ("a", False, ("x",)): ("default", "x"),
                ("a", True, ("default", "x", "y")): ("default", "x", "y"), ("b", True, ("z",)): ("z",),
                ("a", False, ("w",)): ("default", "w", "x", "y")}

    def resolve(pkg: str, no_default: bool, names: tuple[str, ...]) -> tuple[str, ...]:
        return resolved[(pkg, no_default, names)]

    keys = group(legs, resolve)
    # A feature set spelled in two orders is one build; an env word makes another.
    assert len(keys) == 4, keys
    # The defaults named or not, and a feature that implies others, are keyed by what they resolve
    # to: one spelling that names the defaults is the same build, one that adds `w` is not.
    named = parse_records(rec(6, "a:*:6", "a", US.join(("--no-default-features", "--features",
                                                         "default,x,y"))) + "\n" +
                          rec(7, "a:*:7", "a", US.join(("--features", "w"))) + "\n")
    merged = group([legs[0], *named], resolve)
    assert [[leg.idx for leg in k.legs] for k in sorted(merged, key=lambda k: k.legs[0].idx)] == [
        [0, 6], [7]], merged
    # A dependency's feature is no feature of the package: the resolved set is the same, the build
    # is not, so the row is a key of its own and its build names the word.
    resolved[("a", False, ("wz-dep/q", "x", "y"))] = ("default", "x", "y")
    with_dep = parse_records(rec(8, "a:*:8", "a", US.join(("--features", "x,y,wz-dep/q"))) + "\n")
    split = sorted(group([legs[0], *with_dep], resolve), key=lambda k: k.legs[0].idx)
    assert [[leg.idx for leg in k.legs] for k in split] == [[0], [8]], split
    assert split[1].spelling.dep_features == ("wz-dep/q",) and build_argv(split[1])[3:6] == [
        "--no-default-features", "--features", "default,x,y,wz-dep/q"], build_argv(split[1])
    # Red if a record of no feature argument, a package in its own default form, is refused or is
    # built as anything but what the defaults resolve to.
    resolved[("a", False, ())] = ("default",)
    (plain,) = group(parse_records(rec(9, "a:*:9", "a", "") + "\n"), resolve)
    assert leg_argv(plain.legs[0])[:4] == ["test", "-p", "a", "--quiet"], leg_argv(plain.legs[0])
    assert build_argv(plain)[3:6] == ["--no-default-features", "--features", "default"], build_argv(plain)
    by_first = {k.legs[0].idx: k for k in keys}
    assert [leg.idx for leg in by_first[0].legs] == [0, 1] and by_first[0].targets is None
    # Legs that each name a target build exactly the union of the targets.
    assert by_first[2].targets == ("f", "it"), by_first[2]
    assert by_first[4].spelling.env == ("WZ_A=off",) and by_first[4].id != by_first[2].id
    assert by_first[5].spelling.features == ("z",) and by_first[0].spelling.features == (
        "default", "x", "y")
    assert not check_plan(legs, keys, resolve)
    # Red if a resolver's answers or the keys found to hold the engine depend on the order the
    # cargo asks end in (the serial pool runs them last first).
    spellings = sorted({(leg.pkg, *requested(leg)) for leg in legs})
    resolver = tree_resolver(Path("."), legs, None, lambda _c, *w: list(resolve(*w)), wz_jobs.SerialPool)
    answers = [resolver(*w) for w in spellings]
    assert answers == [resolve(*w) for w in spellings], answers

    def engine(_crates: Path, pkg: str, args: list[str]) -> bool:
        return pkg == "a" and ("--all-features" in args or "y" in ",".join(args).split(","))

    held = [k.id for k in rocksdb_keys(Path("."), keys, engine, wz_jobs.SerialPool)]
    assert held == [k.id for k in keys if k.spelling.pkg == "a" and "y" in k.spelling.features] \
        and held, held
    # The plan refuses a leg in no key, a leg on another key's build, and a target not built.
    assert any("in no key" in p for p in check_plan(legs, keys[1:], resolve))
    stray = Key(by_first[2].id, by_first[2].spelling, ("f",), by_first[2].legs)
    assert any("does not build the target" in p
               for p in check_plan(legs, [stray] + [k for k in keys if k is not by_first[2]],
                                   resolve))
    moved = Key(by_first[5].id, by_first[5].spelling, None, by_first[5].legs + (legs[0],))
    problems = check_plan(legs, [moved] + [k for k in keys if k is not by_first[5]], resolve)
    assert any("builds otherwise" in p for p in problems), problems
    assert any("is in key" in p for p in problems), problems
    # The build and the legs are spelled as cargo is called.
    assert build_argv(by_first[0]) == ["test", "-p", "a", "--no-default-features", "--features",
                                       "default,x,y", "--no-run",
                                       "--message-format=json-render-diagnostics"]
    assert build_argv(by_first[2]) == ["test", "-p", "a", "--no-default-features", "--features",
                                       "default,x", "--test", "f", "--test", "it", "--no-run",
                                       "--message-format=json-render-diagnostics"], by_first[2]
    assert leg_argv(legs[1]) == ["test", "-p", "a", "--features", "y,x", "m::", "--quiet",
                                 "--", "--skip", "t"]
    assert shown(legs[4].env, leg_argv(legs[4])) == "env WZ_A=off cargo test -p a --features x --quiet"
    # A key weighs its legs; an unweighed leg weighs the median and is named.
    notes: list[str] = []
    weights, weighing = key_weights(keys, {"a:*:1": 10, "a:m:::2": 30, "a:--test=f:3": 4, "b:*:5": 6},
                                    {}, notes)
    # Red if the legs a plan weighs are counted other than by their rows, or a plan that guesses
    # two of its six legs and every build is taken as a plan.
    assert weighing == Weighing(4, 0, 0, 6, 4), weighing
    assert [s.split(" have")[0] for s in weighing.short()] == ["0 of 4 build keys", "4 of 6 legs"], weighing
    assert weights[by_first[0].id] == 40 and weights[by_first[4].id] == 8, weights
    assert sorted(notes) == ["a:*:4 has no weight; planned at the median, 8 s",
                             "a:--test=g:3 has no weight; planned at the median, 8 s"], notes
    # A key's build is added once; an unmeasured build weighs the median of the measured ones.
    with_builds, _ = key_weights(keys, {"a:*:1": 10, "a:m:::2": 30, "a:--test=f:3": 4, "b:*:5": 6},
                                 {by_first[0].id: (100, None), by_first[5].id: (20, None),
                                  "gone:0": (9, None)}, [])
    assert with_builds[by_first[0].id] == 140 and with_builds[by_first[5].id] == 26, with_builds
    assert with_builds[by_first[2].id] == 60 + 12, with_builds
    # A build is weighed by its first leg's name, which stays when the features it resolves to move:
    # red if the row of the name is not read, if a row measured on another id is not used, or if
    # it is counted as current.
    assert by_first[0].name == "a:*:1" and by_first[2].name == "a:--test=f:3", by_first[2]
    named_notes: list[str] = []
    by_name, named = key_weights(keys, {leg.key: 1 for leg in legs},
                                 {"a:*:1": (100, by_first[0].id), "a:--test=f:3": (50, "a:00000000"),
                                  by_first[4].id: (30, None), "b:*:5": (20, by_first[5].id)},
                                 named_notes)
    assert (by_name[by_first[0].id], by_name[by_first[2].id], by_name[by_first[4].id]) == (102, 52, 31), by_name
    assert named == Weighing(4, 3, 1, 6, 6) and named.short() == [], named
    assert "1 key(s) weigh a build measured on other features" in named_notes, named_notes
    # Red if a plan that weighs nine of ten keys, the share it needs, is refused, or eight is not.
    assert Weighing(10, 6, 3, 10, 10).short() == [] and len(Weighing(10, 5, 3, 10, 9).short()) == 1
    assert read_build_weights("# head\na:*:1 7 a:0000000a  # label\na:0000000b 3\n") == {
        "a:*:1": (7, "a:0000000a"), "a:0000000b": (3, None)}
    for bad in ("a 1 2 3\n", "a x\n", "a 1\na 2\n"):
        try:
            read_build_weights(bad)
            raise AssertionError(f"a build table {bad!r} was read")
        except ValueError:
            pass
    # Red if a leg row of a name no leg has, or a build row of no leg's name and no key's id, is
    # taken: either is a leg renamed or removed without its weight.
    legs_toml = row_table.legs_text(["a|hook|x|m::|", "b|lane|-default,z||"])
    leg_names = sorted(leg.name for leg in row_table.legs(row_table.parse(legs_toml)))
    both = "".join(f"{name} 3\n" for name in leg_names)
    found, said = check_tables(legs_toml, f"# head\n{both}", f"{leg_names[1]} 9 b:0000000c\nb:0000000d 4\n")
    assert found == [] and said.startswith("2 of 2 legs have a weight"), (found, said)
    found, _ = check_tables(legs_toml, f"{both}a:gone:1 2\n", "b:renamed:2 9\n")
    assert [f.split(" weighs ")[1].split(",")[0] for f in found] == ["a:gone:1", "b:renamed:2"], found
    # A leg added with no row is taken while nine legs of ten have one: red if the share is not held, or
    # one leg with no row is refused again.
    ten_toml = row_table.legs_text([f"a|hook|{f}|m::|" for f in "bcdefghijk"])
    ten = sorted(leg.name for leg in row_table.legs(row_table.parse(ten_toml)))
    share = [check_tables(ten_toml, "".join(f"{name} 3\n" for name in ten[:n]), "")[0] for n in (9, 8)]
    assert share[0] == [] and len(share[1]) == 1 and share[1][0].startswith("8 of 10 legs have a row"), share
    # A refresh takes the times of the legs the table has now and drops the rest, so an older log
    # writes no row --check refuses: red if a leg or a build of a name no leg has (and no key's id)
    # is kept, a current one or a key's id is dropped, or a dropped name is not said.
    kept_legs, kept_builds, dropped = current_times(
        {leg_names[0]: (3, "l"), "a:gone:1": (2, "g")},
        {leg_names[1]: (9, "b:0000000c"), "b:0000000d": (4, None), "b:renamed:2": (5, "b:0000000e")},
        set(leg_names))
    assert kept_legs == {leg_names[0]: (3, "l")}, kept_legs
    assert kept_builds == {leg_names[1]: (9, "b:0000000c"), "b:0000000d": (4, None)}, kept_builds
    assert dropped == ["a:gone:1", "b:renamed:2"], dropped
    assert check_tables(legs_toml, merged_table(both, {
        k: (s, label) for k, (s, label) in kept_legs.items()}), merged_table("", {
            k: (s, None) for k, (s, _) in kept_builds.items()}, {k: i for k, (_, i) in kept_builds.items()}))[0] == []
    # What the plan's weights lack decides no verdict of a run: a run of a plan its tables weigh too
    # little of whose legs all pass passes, and says the shortfall without a FAIL; one whose leg
    # failed fails. Red if the shortfall fails the run again (`status or (1 if short else 0)`),
    # or the run's own status is dropped.
    short = weighing.short()
    assert short, weighing
    for status in (0, 1):
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            got = shard_run(keys, deal(keys, weights, 1), 0, weights, short, lambda _order: status)
        assert got == status, (status, got)
        notes_said = [x for x in printed.getvalue().splitlines() if "the plan's weights" in x]
        assert len(notes_said) == len(short) and not any("FAIL" in x for x in notes_said), printed.getvalue()
    # A run given a times file keeps there each line `weights-from-log` reads, a build's and a passed
    # leg's: red if either is lost, or a run with no file writes one.
    with tempfile.TemporaryDirectory() as kept:
        times = Path(kept) / "shard-0.log"
        slot = Slot(Path("."), Path(kept), [], 1, True, "exec", None, times)
        with contextlib.redirect_stdout(io.StringIO()):
            slot.timed("  nondefault-tests: build a:*:1 a:0000000b -> 41s\n")
        shutil.rmtree(slot.tmp, ignore_errors=True)
        keep_time(times, "  nondefault-tests: label a:*:1 -> 2 test(s) [a:*:1, 7s]\n")
        keep_time(None, "  nondefault-tests: build a:*:9 a:0000000c -> 1s\n")
        assert log_times(times.read_text(encoding="utf-8").splitlines()) == (
            {"a:*:1": (7, "label a:*:1")}, {"a:*:1": (41, "a:0000000b")}), times.read_text()
        assert [p.name for p in Path(kept).iterdir()] == ["shard-0.log"]
    # Red if a leg that failed, or that lists nothing, keeps no block; if one whose listing failed keeps the names it
    # had; if a leg of several commands keeps the first one's alone; or if a run given no file writes one.
    with tempfile.TemporaryDirectory() as kept, contextlib.redirect_stdout(io.StringIO()), \
            contextlib.redirect_stderr(io.StringIO()):
        named_in = Path(kept) / "shard-0.names"
        slot = Slot(Path("."), Path(kept), [], 1, True, "exec", None, names=named_in)
        nothing = Slot(Path("."), Path(kept), [], 1, True, "exec", None)
        refused = listing_told(3, "m::z: test\n")
        assert refused.splitlines()[-1] == f"{UNLISTED}3" and listing_told(0, "m::z: test\n") == "m::z: test\n", refused
        for leg, commands in ((legs[0], [(101, "", "m::b: test\nm::a: test\n", ["x"]), (0, "", "n::c: test\nm::a: test\n", ["y"])]),
                              (legs[1], [(0, "", "0 tests, 0 benchmarks\n", ["x"])]),
                              (legs[2], [(0, "", "m::a: test\n", ["x"]), (0, "", refused, ["y"])])):
            slot.settle(leg, read_leg(commands), None, 1, 0.0)
            nothing.settle(leg, read_leg(commands), None, 1, 0.0)
        for made in (slot, nothing):
            shutil.rmtree(made.tmp, ignore_errors=True)
        assert named_in.read_text(encoding="utf-8") == (
            f"leg {legs[0].key}\ntest m::a\ntest m::b\ntest n::c\nend {legs[0].key} 3\n"
            f"leg {legs[1].key}\nend {legs[1].key} 0\n"), named_in.read_text()
        assert [p.name for p in Path(kept).iterdir()] == ["shard-0.names"]
    # Red if a leg whose tests hang says no more than that its build passed, names a test that had ended for the one that had
    # not, or is no failure.
    long = "test {} has been running for over 60 seconds\n"
    for said, want in ((f"running 3 tests\ntest a::x ... ok\n{long.format('a::y')}{long.format('a::z')}test a::y ... ok\n", ["a::z"]),
                       ("test a::x ... ok\ntest a::y ... ", ["a::y"]), ("test a::x - should panic ... ok\ntest a::y - should panic ... ", ["a::y"]),
                       ("test src/lib.rs - f (line 3) ... ok\ntest src/lib.rs - g (line 9) ... ", ["src/lib.rs - g (line 9)"]), ("running 1 test\n", [])):
        assert hung_in(said) == want, (said, hung_in(said))
    hung = hung_told("test a::y ... ", "stood still for 300 s", "a-1 --format pretty")
    assert hung == (HUNG, "FAIL: ended, having stood still for 300 s, in a::y; it waits in: a-1 --format pretty\ntest a::y ... "), hung
    passed, _, err = judge(legs[0], read_leg([(*hung, "a::y: test\n", ["x"])]), 300)
    assert not passed and err.splitlines()[1] == hung[1].splitlines()[0], err
    # Red if a passed leg's time is not said as the record's own reader takes it, a failed leg's is, a run given no
    # tier says one, or the record a landing writes of it does not read back.
    import test_sets  # noqa: PLC0415 -- the record's reader, which a run does not need

    for tier, status, want in (("hosted-ubuntu22", 0, {"hosted-ubuntu22/a:*:1"}), ("hosted-ubuntu22", 101, set()),
                               (None, 0, set())):
        with tempfile.TemporaryDirectory() as kept, contextlib.redirect_stdout(io.StringIO()) as told, \
                contextlib.redirect_stderr(io.StringIO()):
            slot = Slot(Path("."), Path(kept), [], 1, True, "exec", None, None, tier)
            slot.settle(legs[0], Reading(status, "", [], ["a|lib|m::x"]), None, 0, 0.0)
            shutil.rmtree(slot.tmp, ignore_errors=True)
        rows = test_sets.times_from_log(told.getvalue()).get("C1bnl", {})
        assert rows.keys() == want and told.getvalue().count(test_sets.TIMED) == len(want), (tier, status, told.getvalue())
        assert record_times(test_sets.render_times(rows).splitlines()) == {k.partition("/")[2]: 0 for k in want}, rows
    held = {"hosted-a/x:y/z:1": "2026-12-02T00:00:00Z 3", "hosted-b/x:y/z:1": "2026-12-01T00:00:00Z 9.5", "hosted-b/q:*:2":
            "2026-12-01T00:00:00Z 9.5"}
    assert record_times(test_sets.render_times(held).splitlines()) == {"x:y/z:1": 3, "q:*:2": 9}, held
    # Red if the refresh does not take a record's rows, or takes the comment of a row with its seconds.
    named_leg = row_table.legs(row_table.parse((HERE / "nondefault_test_legs.toml").read_text(encoding="utf-8")))[0].name
    with tempfile.TemporaryDirectory() as kept, contextlib.redirect_stdout(io.StringIO()):
        record, weights_at, builds_at = (Path(kept) / name for name in ("C1bnl.txt", "legs.tsv", "builds.tsv"))
        record.write_text(test_sets.render_times({f"hosted-a/{named_leg}": "2026-12-02T00:00:00Z 3"}), encoding="utf-8")
        weights_at.write_text(f"{named_leg} 9  # its label\n", encoding="utf-8")
        builds_at.write_text("a:0000000c 4\n", encoding="utf-8")
        assert refresh([record], weights_at, builds_at) == 0
        assert (weights_at.read_text(encoding="utf-8"), builds_at.read_text(encoding="utf-8")) == (
            f"{named_leg} 3  # its label\n", "a:0000000c 4\n")
    # A run log refreshes the tables: a timestamped line reads, the later line of a name wins.
    log = ["2026-12-01T00:00:00Z   nondefault-tests: build a:0000000a -> 40s",
           "  nondefault-tests: build a:*:1 a:0000000b -> 41s",
           "  nondefault-tests: a --features <2> m:: -> 3 test(s) [a:m:::2, 5s]",
           "  nondefault-tests: a --features <2> m:: -> 3 test(s) [a:m:::2, 6s]",
           "nondefault-tests: FAIL -- a --features <1> <whole crate> (exit 101)"]
    assert log_times(log) == ({"a:m:::2": (6, "a --features <2> m::")},
                              {"a:0000000a": (40, None), "a:*:1": (41, "a:0000000b")}), log_times(log)
    table = "# head\n#\nb:x 3  # old b\na:y 1\n"
    assert merged_table(table, {"a:y": (2, "new a"), "b:x": (4, None), "c:z": (5, None)}) == (
        "# head\n#\na:y 2  # new a\nb:x 4  # old b\nc:z 5\n")
    # Red if a build's row loses the id it was measured at, or a row not measured again loses its own.
    assert merged_table("a:y 1 a:0000000a\nb:x 3 b:0000000b\n", {"a:y": (2, None)}, {"a:y": "a:0000000c"}) == (
        "a:y 2 a:0000000c\nb:x 3 b:0000000b\n")
    # Shards take whole keys, every key once, the same whatever the order of the keys.
    for shards in (1, 2, 3, 9):
        owner = deal(keys, weights, shards)
        assert sorted(owner) == sorted(k.id for k in keys) and owner == deal(keys[::-1], weights, shards)
    # A shard builds a package's keys together, the heavier package first.
    order = build_order(keys, weights)
    assert [k.spelling.pkg for k in order] == ["a", "a", "a", "b"], order
    assert order[0] is by_first[0], order
    # The leg lines are the legs' keys in table order, as --list-legs prints them.
    lines = plan_lines(legs, keys, deal(keys, weights, 2), weights, 2)
    assert [ln.split("\t")[1] for ln in lines if ln.startswith("leg\t")] == [leg.key for leg in legs]
    assert sum(ln.startswith("key\t") for ln in lines) == 4, lines
    # A record of the wrong shape and a feature argument the plan does not know are refused.
    for bad in ("1\t2\n", rec(0, "c", "c", "--all-features") + "\n"):
        try:
            group(parse_records(bad), resolve)
        except ValueError:
            continue
        raise AssertionError(f"accepted {bad!r}")
    # A leg is judged by the names its commands list against the names they ran.
    head = "     Running unittests src/lib.rs (target/debug/deps/a-0123456789abcdef)\n"
    listing = head + "m::x: test\nm::y: test\n"
    ran = head + "test m::x ... ok\ntest m::y ... ok\ntest result: ok. 2 passed; 0 failed\n"
    cargo = ["cargo", *leg_argv(legs[0])]
    two = read_leg([(0, ran, listing, cargo)])
    assert (two.status, two.findings, two.names) == (0, [], ["a|src/lib.rs|m::x", "a|src/lib.rs|m::y"]), two
    passed, out, err = judge(legs[0], two, 7)
    assert passed and out == "  nondefault-tests: label a:*:1 -> 2 test(s) [a:*:1, 7s]\n" and not err
    # Red if a test the listing names did not run, though the exit is 0 and one test passed.
    one = read_leg([(0, ran.replace("test m::y ... ok\n", "").replace("2 passed", "1 passed"), listing, cargo)])
    passed, out, err = judge(legs[0], one, 1)
    assert not passed and "listed and not run: m::y" in err and not out, err
    # Red if the leg lists nothing: a filter that selects nothing still exits 0.
    none = read_leg([(0, head + "test result: ok. 0 passed; 0 failed\n", head, cargo)])
    passed, out, err = judge(legs[0], none, 1)
    assert not passed and "lists no test" in err, err
    # Red if every test listed was ignored.
    ignored = read_leg([(0, head + "test m::x ... ignored\ntest result: ok. 0 passed; 0 failed\n",
                         head + "m::x: test\n", cargo)])
    assert ignored.findings == ["no test of the leg passed: every one it listed was ignored"], ignored
    # A command of several that lists nothing is no finding while another ran a test.
    exe = ["/t/debug/deps/it-0123456789abcdef", "m::", "--quiet"]
    both = read_leg([(0, "test result: ok. 0 passed; 0 failed\n", "", exe), (0, ran, listing, cargo)])
    assert both.findings == [] and len(both.names) == 2, both
    passed, out, err = judge(legs[0], Reading(101, "boom\n"), 1)
    assert not passed and err.startswith("nondefault-tests: FAIL -- label a:*:1 [a:*:1] (exit 101)\n"), err
    assert exit_status(-9) == 137 and exit_status(3) == 3
    # The exec driver runs what the build recorded, as cargo would.
    msgs = [json.dumps(m) for m in (
        {"reason": "compiler-artifact", "package_id": "P", "profile": {"test": True},
         "target": {"name": "it", "kind": ["test"]}, "executable": "/t/debug/deps/it-1"},
        {"reason": "compiler-artifact", "package_id": "P", "profile": {"test": True},
         "target": {"name": "a", "kind": ["lib"]}, "executable": "/t/debug/deps/a-2"},
        {"reason": "compiler-artifact", "package_id": "P", "profile": {"test": False},
         "target": {"name": "a", "kind": ["lib"]}, "executable": None},
        {"reason": "compiler-artifact", "package_id": "P", "profile": {"test": True},
         "target": {"name": "f", "kind": ["test"]}, "executable": "/t/debug/deps/f-3"},
        {"reason": "build-script-executed", "package_id": "P", "out_dir": "/t/debug/build/a-4/out",
         "linked_paths": ["native=/t/debug/build/a-4/out/lib", "/usr/lib"]},
    )]
    exes, out_dirs, linked = read_manifest(msgs)
    assert [e.name for e in selected(legs[0], exes, "P")] == ["a", "f", "it"], exes
    assert [e.name for e in selected(legs[3], exes, "P")] == ["it"]
    assert selected(legs[0], exes, "Q") == []
    assert out_dirs == {"P": "/t/debug/build/a-4/out"}
    assert linked == ["/t/debug/build/a-4/out/lib", "/usr/lib"]
    assert exec_argv(legs[3], exes[0]) == ["/t/debug/deps/it-1", "files::g::", "--quiet"]
    assert exec_argv(legs[1], exes[1]) == ["/t/debug/deps/a-2", "m::", "--quiet", "--skip", "t"]
    assert doc_argv(legs[1]) == ["test", "-p", "a", "--features", "y,x", "--doc", "m::", "--quiet",
                                 "--", "--skip", "t"]
    # Red if a build of one thread has its tests run beside each other, by any of the three ways a
    # leg's tests are run; a leg of any other build is given no count (the asserts above).
    (alone,) = parse_records(rec(10, "a:*:10", "a", US.join(("--features", "single-thread,x"))) + "\n")
    assert exec_argv(alone, exes[1]) == ["/t/debug/deps/a-2", "--quiet", "--test-threads=1"]
    for argv in (leg_argv(alone), doc_argv(alone)):
        assert argv[-2:] == ["--", "--test-threads=1"], argv
    pkg = {"name": "a", "version": "1.2.3-rc.1", "manifest_path": "/w/a/Cargo.toml",
           "targets": [{"kind": ["staticlib", "rlib"], "doctest": True}]}
    env = exec_env({"LD_LIBRARY_PATH": "/old", "KEEP": "1"}, pkg, exes[1], "/o", ["/t/debug/deps"],
                   "/bin/cargo")
    assert (env["CARGO_MANIFEST_DIR"], env["CARGO_PKG_VERSION_MINOR"], env["CARGO_PKG_VERSION_PRE"],
            env["OUT_DIR"], env["LD_LIBRARY_PATH"], env["KEEP"], env["CARGO_CRATE_NAME"]) == (
        "/w/a", "2", "rc.1", "/o", "/t/debug/deps:/old", "1", "a"), env
    assert has_doctests(pkg) and not has_doctests({"targets": [{"kind": ["cdylib"], "doctest": True}]})
    by_file = Reading(0, "", [], ["a|bin|m::x", "a|bin|m::y"])
    assert disagreement(two, by_file) is None
    assert disagreement(two, one) == "the drivers disagree: cargo ran 2, exec ran 1"
    assert disagreement(two, Reading(0, "", [], ["a|bin|m::x", "a|bin|m::z"])) == \
        "the drivers ran different tests: cargo alone m::y; exec alone m::z"
    assert disagreement(two, Reading(101, "")) == "the drivers disagree: cargo ran 2, exec failed (exit 101)"
    # A finished key's units wait while a key in flight lists one of them: two spellings can be one
    # unit, and the second key's legs run the executable the first key's build made.
    first, second = Path("/m/0.json"), Path("/m/1.json")
    built_by = {first: {"/t/debug/deps/a-2", "/t/debug/deps/f-3"}, second: {"/t/debug/deps/b-5"}}
    assert split_ready(built_by, {"/t/debug/deps/a-2"}) == ([second], [first])
    assert split_ready(built_by, set()) == ([first, second], [])
    assert split_ready({}, {"/t/debug/deps/a-2"}) == ([], [])
    # The jobserver's descriptors are read as make reads them; a fifo jobserver names none.
    assert jobserver_fds({"MAKEFLAGS": " -j --jobserver-auth=3,4"}) == (3, 4)
    assert jobserver_fds({"MAKEFLAGS": "-j --jobserver-fds=5,6 --jobserver-auth=7,8",
                          "CARGO_MAKEFLAGS": "-j --jobserver-auth=7,8"}) == (7, 8)
    assert jobserver_fds({"MAKEFLAGS": "-j --jobserver-auth=fifo:/tmp/j"}) == ()
    assert jobserver_fds({}) == ()
    # The engine's variables are read from what the script prints, and nothing else.
    assert engine_env("ROCKSDB_LIB_DIR=/e/lib\nLD_LIBRARY_PATH=/e/lib:/x\nOTHER=1\nnoise\n") == {
        "ROCKSDB_LIB_DIR": "/e/lib", "LD_LIBRARY_PATH": "/e/lib:/x"}
    # A run says what it planned before it builds, so a shard that owns no key still says 0; a
    # run that no lane asks writes nothing; no key drives nothing, and the keys' drive is the run's.
    held = os.environ.pop(REACH_ENV, None)
    try:
        with tempfile.TemporaryDirectory() as tmp:
            said = Path(tmp) / "reach"
            driven: list[tuple[list[Key], str]] = []

            def drive(order: list[Key]) -> int:
                driven.append((order, said.read_text(encoding="utf-8") if said.exists() else ""))
                return 7

            assert run([], drive) == 0 and not said.exists() and driven == []
            os.environ[REACH_ENV] = str(said)
            assert run([], drive) == 0 and driven == []
            reach(f"ran {legs[0].key}")
            assert said.read_text(encoding="utf-8") == f"planned 0\nran {legs[0].key}\n", said.read_text()
            said.unlink()
            printed = io.StringIO()
            with contextlib.redirect_stdout(printed):
                assert run([by_first[0]], drive) == 7, driven
            assert driven == [([by_first[0]], "planned 2\n")], driven
            # Each leg planned is printed by its key before anything builds, as a reader of the log
            # reads it, so a leg a cancelled run never reached is told from one another shard ran.
            assert [m.group(2) for m in map(PLANNED.search, printed.getvalue().splitlines()) if m] == [
                leg.key for leg in by_first[0].legs], printed.getvalue()
            assert not any(LEG_TIME.search(x) for x in printed.getvalue().splitlines()), printed.getvalue()
    finally:
        os.environ.pop(REACH_ENV, None)
        if held is not None:
            os.environ[REACH_ENV] = held
    # Red if this module loads the planner of every lane at its import: each leg's key would hold what
    # that reads. And if leg_run.py answers a mode that is not its own, or loses one of the three.
    assert loaded == set(), loaded
    import leg_run  # noqa: PLC0415 -- the program that answers `legs_mode`, for its selftest alone

    given = ("--records", "r", "--weights", "w", "--build-weights", "b", "--shard", "3")
    for mode in ("plan", "shard", "run"):
        more = ("--repo", ".", "--target", "t", "--slots", "s") if mode == "run" else ()
        read = leg_run.arguments().parse_args([mode, *given, *more])
        assert (read.mode, read.shard, read.shards) == (mode, 3, 1), read
    assert [is_shard(*x) for x in ((0, 1), (3, 4), (3, 1), (1, 1), (-1, 2), (0, 0))] == [
        True, True, False, False, False, False]
    for words in ([], ["forms"], ["parts", "--table", "x"], ["shard", *given[2:]]):
        with contextlib.redirect_stderr(io.StringIO()):
            try:
                raise AssertionError(leg_run.arguments().parse_args(words))
            except SystemExit as err:
                assert err.code == 2, words
    # The mode `forms` hands what it was given to the one that answers (`leg_forms.main`, which
    # refuses neither a range nor a file, and both).
    asked: list[tuple] = []

    def answer(_root: Path, span: str | None, paths: list[str], **cut) -> int:
        asked.append((span, paths, cut["first"], cut["after"], cut["units"]))
        return 2

    for words in ([], ["--range", "a..b", "c.rs"], ["a.rs", "b.rs"], ["--range", "a..b", "--first", "3", "--units"],
                  ["--range", "a..b", "--after", "30"]):
        assert forms_mode(arguments().parse_args(["forms", *words]), answer) == 2, words
    assert asked == [(None, [], None, None, False), ("a..b", ["c.rs"], None, None, False),
                     (None, ["a.rs", "b.rs"], None, None, False), ("a..b", [], 3, None, True),
                     ("a..b", [], None, 30, False)], asked
    # The set's plan prints the units it is handed and refuses what is no unit of a form.
    unit_word = json.dumps({"name": "form:p.0a1b2c3d", "argv": ["python3", "x.py"]})
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        assert form_units_mode([unit_word]) == 0
    assert [json.loads(x) for x in out.getvalue().splitlines()] == [json.loads(unit_word)], out.getvalue()
    with contextlib.redirect_stderr(io.StringIO()):
        assert form_units_mode([json.dumps({"name": "C1:x", "argv": []})]) == 2
        assert form_units_mode(["not json"]) == 2
    print("nondefault-legs selftest: OK")
    return 0


#: The id of a build key, which a row of `c1bnl_build_weights.tsv` from before the keys had names
#: is written by.
KEY_ID = re.compile(r"[^:\s]+:[0-9a-f]{8}")


def current_times(legs_t: dict[str, tuple[int, str | None]], builds_t: dict[str, tuple[int, str | None]],
                  names: set[str]
                  ) -> tuple[dict[str, tuple[int, str | None]], dict[str, tuple[int, str | None]], list[str]]:
    """The times of a log that the tables can take now, and the names dropped: a leg's by a leg of
    the table, a build's by a leg's name or a key's id, as `check_tables` holds the rows. A log
    older than the table names legs since renamed or removed, and writing their rows would leave
    rows `--check` refuses."""
    legs = {k: v for k, v in legs_t.items() if k in names}
    builds = {k: v for k, v in builds_t.items() if k in names or KEY_ID.fullmatch(k)}
    dropped = sorted({*legs_t.keys() - legs.keys(), *builds_t.keys() - builds.keys()})
    return legs, builds, dropped


def refresh(logs: list[Path], weights: Path, build_weights: Path) -> int:
    """Writes the times of `logs` (a run's log, a shard's times file, or the record) over the rows of both tables."""
    legs_t: dict[str, tuple[int, str | None]] = {}
    builds_t: dict[str, tuple[int, str | None]] = {}
    for log in logs:
        lines = log.read_text(encoding="utf-8", errors="replace").splitlines()
        got_legs, got_builds = log_times(lines)
        legs_t.update((key, (seconds, None)) for key, seconds in record_times(lines).items())
        legs_t.update(got_legs)
        builds_t.update(got_builds)
    if not legs_t and not builds_t:
        print("nondefault-legs: FAIL -- the logs print no leg and no build time", file=sys.stderr)
        return 1
    try:
        legs_text = (HERE / "nondefault_test_legs.toml").read_text(encoding="utf-8")
        names = {leg.name for leg in row_table.legs(row_table.parse(legs_text))}
    except (OSError, ValueError, row_table.Malformed) as err:
        print(f"nondefault-legs: FAIL -- {err}", file=sys.stderr)
        return 1
    legs_t, builds_t, dropped = current_times(legs_t, builds_t, names)
    if dropped:
        print(f"nondefault-legs: {len(dropped)} time(s) dropped, their names no leg of the table "
              f"now: {', '.join(dropped)}")
    refreshed = merged_table(weights.read_text(encoding="utf-8"),
                             {k: (s, label) for k, (s, label) in legs_t.items()})
    weights.write_text(refreshed, encoding="utf-8")
    build_weights.write_text(merged_table(
        build_weights.read_text(encoding="utf-8"),
        {k: (s, None) for k, (s, _) in builds_t.items()},
        {k: built_at for k, (_, built_at) in builds_t.items()}), encoding="utf-8")
    print(f"nondefault-legs: {len(legs_t)} leg and {len(builds_t)} build time(s) written")
    return 0


def check_tables(legs_text: str, leg_weights_text: str, build_text: str) -> tuple[list[str], str]:
    """What a commit can be held to of the weight tables. A row of a name no leg has is a leg
    renamed or removed without its weight, which would plan the leg at the median from then on;
    renaming the row repays it. The legs with a row may not fall under the share a plan of shards
    wants (`WEIGHED_SHARE`): the rows are then too old to deal the shards by, and a refresh from the
    runs since repays it. How much of the build keys has a row is no finding here: which legs share a
    build is cargo's resolution of their features, which only a plan reads (`Weighing.short`)."""
    names = {leg.name for leg in row_table.legs(row_table.parse(legs_text))}
    leg_rows = census_shard_plan.read_weights(leg_weights_text)
    findings = [f"c1bnl_leg_weights.tsv weighs {name}, which no leg of nondefault_test_legs.toml "
                f"is: give the row the leg's name, or take it out" for name in sorted(set(leg_rows) - names)]
    findings += [f"c1bnl_build_weights.tsv weighs {name}, which is no leg's name and no key's id: "
                 f"give the row the name of the first leg of its build, or take it out"
                 for name in sorted(read_build_weights(build_text))
                 if name not in names and not KEY_ID.fullmatch(name)]
    weighed = len(names & set(leg_rows))
    if weighed < WEIGHED_SHARE * len(names):
        findings.append(f"{weighed} of {len(names)} legs have a row in c1bnl_leg_weights.tsv, under the "
                        f"{WEIGHED_SHARE:.0%} a plan of shards needs: write the times of the last runs into "
                        f"it (`weights-from-log`)")
    return findings, (f"{weighed} of {len(names)} legs have a weight; every row names a leg (a plan of "
                      f"shards wants {WEIGHED_SHARE:.0%} of its legs and its keys)")


def shard_run(keys: list[Key], owner: dict[str, int], shard: int, weights: dict[str, int],
              short: list[str], drive: Callable[[list[Key]], int]) -> int:
    """The run of one shard (`run` over its keys) and its verdict, which its legs alone decide:
    what the plan's weights lack is said after them, and a run whose legs all passed passes."""
    status = run(build_order([k for k in keys if owner[k.id] == shard], weights), drive)
    for line in short:
        print(f"  nondefault-tests: the plan's weights: {line}; the shards may be uneven, which "
              f"decides no verdict. Write the times of every shard into the tables with "
              f"`python3 scripts/lib/nondefault_legs.py weights-from-log <each shard's times "
              f"file or log> --weights scripts/lib/c1bnl_leg_weights.tsv --build-weights "
              f"scripts/lib/c1bnl_build_weights.tsv`", flush=True)
    return status


def forms_mode(args: argparse.Namespace, ask: Callable[..., int]) -> int:
    """The mode `forms` over this checkout, answered by `ask` (`leg_forms.main`)."""
    return ask(HERE.parents[1], args.range, args.files, first=args.first, after=args.after, units=args.units)


def form_units_mode(words: list[str]) -> int:
    """The plan of bx.toml's `[checks.land-forms]`: the units its caller hands it, one JSON line each
    (`leg_forms.plan_units`)."""
    import leg_forms  # noqa: PLC0415 -- the planner of every lane, which no run of a leg loads

    try:
        units = leg_forms.plan_units(words)
    except ValueError as err:
        print(f"nondefault-legs: FAIL -- {err}", file=sys.stderr)
        return 2
    for unit in units:
        print(json.dumps(unit, sort_keys=True))
    return 0


def run_arguments(sub) -> None:
    """The modes `legs_mode` answers, on the subparsers `sub` (`leg_run.py`)."""
    for mode in ("plan", "shard", "run"):
        p = sub.add_parser(mode)
        p.add_argument("--records", type=Path, required=True)
        p.add_argument("--shards", type=int, default=1)
        p.add_argument("--shard", type=int, default=0)
        p.add_argument("--weights", type=Path, required=True)
        p.add_argument("--build-weights", type=Path, required=True)
        p.add_argument("--resolved", type=Path, default=None)
        p.add_argument("--only-part", metavar="PART",
                       help="plan the legs of the build PART names (row_table.names_by_part)")
        if mode == "run":
            p.add_argument("--repo", type=Path, required=True)
            p.add_argument("--target", type=Path, required=True)
            p.add_argument("--slots", type=Path, required=True)
            p.add_argument("--times", type=Path, default=None,
                           help="write each build's and each passed leg's time line here too")
            p.add_argument("--timed-tier", metavar="TIER", default=None,
                           help="say each passed leg's time as measured on this tier of host, for the times record")
            p.add_argument("--names", type=Path, default=None,
                           help="write the tests each leg lists here, for the census of the tests no leg runs")


def arguments() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--selftest", action="store_true")
    parser.add_argument("--check", action="store_true",
                        help="hold the weight tables to the table of legs (`check_tables`)")
    sub = parser.add_subparsers(dest="mode")
    lister = sub.add_parser("parts", help="print the parts of a lane that runs a table of legs, one a leg")
    lister.add_argument("--table", type=Path, required=True)
    refresh = sub.add_parser("weights-from-log")
    refresh.add_argument("logs", type=Path, nargs="+")
    refresh.add_argument("--weights", type=Path, required=True)
    refresh.add_argument("--build-weights", type=Path, required=True)
    reached = sub.add_parser("forms", help="the clippy commands of the forms a change has to compile in")
    reached.add_argument("--range", metavar="BASE..TIP", help="what the commits since the merge base changed")
    cut = reached.add_mutually_exclusive_group()
    cut.add_argument("--first", type=int, metavar="N", help="the forms up to rank N")
    cut.add_argument("--after", type=int, metavar="N", help="the forms past rank N")
    reached.add_argument("--units", action="store_true", help="as the units of [checks.land-forms]")
    reached.add_argument("files", nargs="*", help="sources, every line of them asked for")
    planned_units = sub.add_parser("form-units", help="the plan of [checks.land-forms]: the units it is given")
    planned_units.add_argument("units", nargs="+", help="a unit a form's leg_forms.unit printed, as JSON")
    return parser


def main(argv: list[str]) -> int:
    parser = arguments()
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.check:
        try:
            findings, said = check_tables(
                (HERE / "nondefault_test_legs.toml").read_text(encoding="utf-8"),
                (HERE / "c1bnl_leg_weights.tsv").read_text(encoding="utf-8"),
                (HERE / "c1bnl_build_weights.tsv").read_text(encoding="utf-8"))
        except (OSError, ValueError, row_table.Malformed) as err:
            findings, said = [str(err)], ""
        for finding in findings:
            print(f"nondefault-legs: FAIL -- {finding}", file=sys.stderr)
        if not findings:
            print(f"nondefault-legs: OK -- {said}")
        return 1 if findings else 0
    if args.mode is None:
        parser.error("give --selftest or a mode")
    if args.mode == "forms":
        import leg_forms  # noqa: PLC0415 -- as `form_units_mode`
        import tool_memory

        rc = forms_mode(args, leg_forms.main)
        # By how many items a landing holds: the turn after a landing derives the forms of all of them.
        if said := tool_memory.most_held():
            print(f"nondefault-legs: forms {said}", file=sys.stderr)
        return rc
    if args.mode == "form-units":
        return form_units_mode(args.units)
    if args.mode == "parts":
        try:
            names = parts(args.table.read_text(encoding="utf-8"))
        except (OSError, ValueError, row_table.Malformed) as err:
            print(f"nondefault-legs: FAIL -- {err}", file=sys.stderr)
            return 1
        print("\n".join(names))
        return 0
    return refresh(args.logs, args.weights, args.build_weights)


def is_shard(shard: int, shards: int) -> bool:
    """Whether `shard` is one of a positive count of `shards`."""
    return 0 <= shard < shards


def legs_mode(args: argparse.Namespace) -> int:
    """The mode `plan`, `shard` or `run` of `run_arguments`."""
    if not is_shard(args.shard, args.shards):
        print("nondefault-tests: FAIL -- the shard is not one of a positive count", file=sys.stderr)
        return 2
    notes: list[str] = []
    try:
        legs, keys, weights, owner, weighing = planned(
            args.records, args.weights, args.build_weights, args.shards, notes, args.resolved,
            args.only_part)
    except (OSError, ValueError) as err:
        print(f"nondefault-tests: FAIL -- {err}", file=sys.stderr)
        return 1
    short = weighing.short() if args.shards > 1 else []
    if args.mode == "run":
        try:
            for kept in (args.times, args.names):
                if kept is not None:
                    kept.parent.mkdir(parents=True, exist_ok=True)
                    kept.write_text("", encoding="utf-8")
            return shard_run(keys, owner, args.shard, weights, short,
                             lambda order: drive_keys(args.repo, args.target, args.slots, order,
                                                      args.times, args.timed_tier, args.names))
        except (OSError, RuntimeError) as err:
            print(f"nondefault-tests: FAIL -- {err}", file=sys.stderr)
            return 1
    for line in short:
        notes.append(f"the plan's weights: {line}; the shards may be uneven, which decides no verdict")
    for note in notes:
        print(f"nondefault-legs: {note}", file=sys.stderr)
    if args.mode == "plan":
        print("\n".join(plan_lines(legs, keys, owner, weights, args.shards)))
        return 0
    mine = sorted(leg.idx for k in keys if owner[k.id] == args.shard for leg in k.legs)
    print("\n".join(str(i) for i in mine))
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
