#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4610 (no register item) -- what the verification lanes measure: the crates of the cooperative
engine, each in the feature sets the two builds give it.

## Why a set is read and not written

A coverage figure, a sanitizer's silence and the interpreter's are claims about one build, and
the builds this tree makes are two: the pico C library (the package's profile, resolved by the
pinned Kconfig interpreter: `wz_config.py --resolve-features pico configs/profiles/host-peer-ext-admin.conf`)
and the MCU kit images (`deploy/zephyr-*/rust`). A feature list typed here would drift from both the
day either moved, and the lanes would go on measuring a build nobody makes. So a unit names where
its set comes from, and the set is resolved when the lane runs:

  * `library`: the C library's own crate takes the profile's whole build as it resolves
    (`wz_config.py --resolve-build`): its cargo arguments, and the limits and policies its build is
    run with, as the package library is built; a crate under it takes the features cargo enables for
    it in that build (`cargo tree -e normal` over the library's arguments, read with
    `--format '{p}|{f}'`);
  * `kit:<image>`: the features cargo enables for the crate in a kit image's build, for the image's
    target, from the image's committed lock file (`KITS` names each image's manifest and the
    arguments its overlays select, which the image's CMake derives from Kconfig);
  * `args`: a set written here, for a path a lane exists to look at that neither build reaches with
    its tests on a host (the read task of the cooperative engine's multi-threaded arm, the host
    lock), or a unit the interpreter can run at all.

A crate whose tests are written behind a feature the build leaves out (the engine's behind `std`,
which the library is built without) is tested with it added (`Unit.tests_with`): built as the
library is, it compiles none of those tests and its unit passes on the few that are left.

A resolved feature the crate does not declare (one cargo reports for an optional dependency the
crate names with `dep:`) is dropped. A crate the build does not reach is a failure, never an empty
set: a unit with no build to measure would pass by measuring nothing.

## What a unit runs

`cargo test -p <crate> <cargo arguments> -- <test arguments> <harness arguments>`, from `crates/`,
under the lane's compiler and flags (`scripts/verify.sh`), in the unit's environment. The cargo
arguments carry the features and the targets (`--lib`, `--tests` where the crate's integration
tests drive its C ABI, `--test <name>` for a target named); the test arguments are the name filters
of a unit the interpreter runs, whose other tests open sockets or call the host's C library, which a
run naming tests replaces; the harness arguments are what the unit's tests are run with whatever is
named (`--ignored` for tests no default sweep runs). A target a unit names by `--test` is held to
run a test of its own (`--held`): a unit's count is the sum of its targets', which one target alone
can fill. A run of the whole unit is held to the fewest tests that pass in it (`Unit.least`), so tests a
feature or a `cfg` takes out of the build are said by the lane that lost them; no tree says how many
a run passes, so the number is written, and moves only when it falls.

## The interpreter's units

The interpreter's lane runs the units written here and those `miri_inventory.py` makes of the tree:
the tests of every module of a library whose own code is unsafe, in as few builds of each crate as
hold them. A written unit is a form the inventory does not make (a build script's environment, a
module of the host's calls whose calls the interpreter has, a few tests named of many), and the
inventory leaves to it the tests it runs. Every filter of a unit of that lane is held to a test that
passed under it (`--filtered`): a filter of tests the build left out reads nothing.

## Modes

    --selftest           every reading and refusal driven through a fixture
    --units LANE         one line a unit, resolved: `<unit>|<crate>|<cargo arguments>|<test
                         arguments>|<environment>|<harness arguments>|<fewest tests>`
    --crates LANE        the crates the lane's units test, one a line (no resolution)
    --parts LANE         the parts the gate judges the lane in, one a line (no resolution; the
                         interpreter's lane reads the tree's sources for its made units): each unit
                         as `<unit>.<crate>` and, for a sanitizer's lane, its legs `programs` and
                         `upstream`, whose names no unit has (`runci_plan.VERIFY_PARTED`)
    --shard K/N          with --parts, the parts shard K of N runs, those whose position is K modulo N:
                         the hosted jobs one lane is split over
    --library-features   the C library's capabilities without its engine, comma separated: the list
                         `scripts/pico-c-program.sh` takes beside `WZ_PICO_ENGINE=coop`
    --library-env        the limits and policies the C library's build is run with, one `NAME=value`
                         a line: the environment `scripts/pico-c-program.sh` builds it in
    --programs           the C programs the sanitizer lanes run against the library, `<source>|<what>`
    --upstream           the arguments of scripts/lib/pico_upstream_programs.py the sanitizer lanes run
                         zenoh-pico's own tests with against the library, one a line
    --held LOG TARGET... whether each test target named passed a test in a captured run
    --filtered LOG FILTER...
                         whether each libtest filter named passed a test in a captured run
    --executables FILE   the test executables cargo's JSON report of a build names, one a line

LANE is one of `coverage`, `tsan`, `asan` and `miri`.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LANES = ("coverage", "tsan", "asan", "miri")

# The C library: the package's profile, its crate, and the engine the profile must resolve to
# (the package carries the cooperative engine; a profile that resolves to another is refused rather
# than measured).
LIBRARY_PROFILE = "configs/profiles/host-peer-ext-admin.conf"
LIBRARY_CRATE = "wz-capi-pico"
LIBRARY_ENGINE = "os-host"
PROFILE_PREFIX = ("--no-default-features", "--features")

# The kit images: the manifest of the image's Rust half, the cargo arguments of its build and the
# target it is built for. `client-fixed-get` is the T2G client of the fixed-memory profile that asks
# (overlays t2g_zeth, t2g_client, t2g_client_fixed and t2g_client_get, through the axes of
# `deploy/zephyr-admin-node/wz_axes.cmake`); `pico-abi` is the pico C ABI image on Zephyr's own driver
# with zenoh-pico's multi-threaded arm.
KITS: dict[str, tuple[str, tuple[str, ...], str]] = {
    "client-fixed-get": (
        "deploy/zephyr-admin-node/rust",
        ("--no-default-features", "--features", "net-zephyr-sockets,fixed-client,get,initial-sn-compact"),
        "thumbv7em-none-eabihf",
    ),
    "pico-abi": (
        "deploy/zephyr-capi-pico/rust",
        ("--no-default-features", "--features", "multi-thread"),
        "thumbv7em-none-eabihf",
    ),
}

# The cooperative engine's planes with the read task of the multi-threaded arm: the set Layer C1p32
# tests the engine in, and the arm whose threads the race detector is for.
COOP_THREADS = ("os-host,peer,multi-thread,link-udp,link-tcp,query,queryable,liveliness,"
                "liveliness-get,advanced,unstable-api,connectivity,app-transport")
# The lent records of the slot profile, as Layer C1ns tests `lent_tests` in.
LENT_RECORDS = ("alloc,no_std,session-unicast,session-unicast-open,session-unicast-accept,"
                "codec-init-body,codec-open-body,codec-close,codec-frame,codec-keep-alive,"
                "transport-keepalive,codec-push,pubsub-put,keyexpr-wildcard-single,"
                "keyexpr-wildcard-double,keyexpr-includes,codec-declare,codec-request,codec-response,"
                "codec-response-final,declare-subscriber,declare-queryable,query-queryable,"
                "liveliness-token,liveliness-subscriber,liveliness-get,session-slot")

LIB = ("--lib",)
LIB_TESTS = ("--lib", "--tests")
MEASURED = frozenset({"coverage", "tsan", "asan"})
SAFETY = frozenset({"coverage", "asan"})
SANITIZED = frozenset({"tsan", "asan"})
RACES = frozenset({"tsan"})
MIRI = frozenset({"miri"})
# The tests of rows a holder reaches past their table's borrows (units `row-holds`): each filter
# names tests every form of the unit builds.
ROW_HOLDS = ("slot_map::tests::two_rows_of_one_walk_",
             "slot_map::tests::a_table_keeps_its_rows_apart_",
             "_tables_head_kept_past_its_borrows_",
             "session_tables::tests::a_hold_kept_across_",
             "session_tables::tests::a_retracted_hold_",
             "session_tables::tests::a_key_expression_declaration_names_its_row",
             "session_tables::tests::a_declarations_facts_are_read_at_its_counts_address",
             "session_tables::tests::one_declaration_puts_an_entity_of_every_kind_in_its_own_table")
# Between a unit and its crate in a part's name, which neither holds; and the legs a sanitizer's lane
# runs beside its units (`scripts/verify.sh`).
PART_SEP = "."
SANITIZER_LEGS = ("programs", "upstream")

# zenoh-pico's own tests the sanitizer lanes run against the C library built as the package is, under
# the lane's sanitizer (scripts/lib/pico_upstream_programs.py --sanitizer): its API tests, its client
# test and its other test programs of public calls, each beside zenoh-pico's own build of its peers.
# The example sets, which the lanes without a sanitizer play (docs/pico-windows-proof.md L22,
# L23), are left out to keep the lane within its job's time; the script set is left out too, as its
# leak case runs its programs under valgrind, which no sanitizer's process can be run under.
UPSTREAM_SETS = ("tests",)


@dataclass(frozen=True)
class Unit:
    """One cargo test run: a crate, where its feature set comes from, its targets, the lanes that
    run it and, for the interpreter, the test name filters."""

    unit: str
    crate: str
    source: str
    args: tuple[str, ...] = ()
    targets: tuple[str, ...] = LIB
    lanes: frozenset = MEASURED
    filters: tuple[str, ...] = ()
    # What the unit's build is run with besides its arguments, each `NAME=value`: a form the build
    # script chooses by the environment (`WZ_COOP_VALUE_LOCKS`), which no feature names.
    env: tuple[str, ...] = ()
    # What its tests are run with past the filters, kept when a run names its own tests.
    harness: tuple[str, ...] = ()
    # The features of its crate its tests are written behind and the build it is of leaves out: a crate
    # built without `std` whose tests need it would compile none of them, and its unit would pass on
    # what is left. A unit of its own adds so the tasks the build leaves out (`library-tasks`).
    tests_with: tuple[str, ...] = ()
    # The fewest tests that pass in any of its lanes: a run of the whole unit that passes fewer fails, as
    # tests gone from its build are gone from the lane with nothing red. A change that takes tests
    # out lowers it in its own commit; one that adds them need not raise it.
    least: int = 1


UNITS: tuple[Unit, ...] = (
    Unit("library", "wz-capi-pico", "library", targets=LIB_TESTS, least=2005),
    # The library is built without `std`, which the engine's tests are written on.
    Unit("library", "wz-capi-coop", "library", tests_with=("std",), least=1926),
    # The engine with every task a program may ask of a session beside its reads, which the package's
    # profile leaves out: a team that reads its links (`read-team`, of `link-tasks`), a lease and a
    # dispatch task of a path's own (`link-dispatch`), tasks started with attributes and deadlines of
    # the program's (`task-deadlines`), and a close that tells each link's peer from the thread that
    # calls it. Beside them what the profile leaves out and those tasks reach: values handed to the
    # session's own subscribers and queryables, an entity changed as they read it, the detail of a
    # link one of them ended and the pace it is dialled again at. The threads a lane that observes
    # races is for, so that lane alone runs it.
    Unit("library-tasks", "wz-capi-coop", "library", lanes=RACES,
         tests_with=("std", "close-tells-peers", "link-dispatch", "task-deadlines", "entity-change",
                     "link-loss-detail", "local-queryable", "local-subscriber", "reconnect-pace")),
    Unit("library", "wz-runtime-coop", "library", least=886),
    Unit("library", "wz-session-core", "library", lanes=SAFETY, least=5538),
    # The C library's memory instruments, `#[ignore]`d in every default sweep: an allocation failed at
    # every point of a call, each a process of its own, and the allocations of each operation family
    # after open, in the library's build. One test at a time, as each sweep runs its processes at once.
    Unit("library-memory", "wz-capi-pico", "library",
         targets=("--test", "allocation_faults", "--test", "no_heap_after_open"), lanes=SANITIZED,
         harness=("--ignored", "--test-threads=1"), least=12),
    Unit("coop-threads", "wz-capi-pico", "args", ("--no-default-features", "--features", COOP_THREADS),
         targets=LIB_TESTS, least=878),
    Unit("kit-client", "wz-session-mcu", "kit:client-fixed-get", lanes=SAFETY, least=147),
    Unit("kit-client", "wz-runtime-coop", "kit:client-fixed-get", lanes=SAFETY, least=295),
    Unit("kit-client", "wz-session-core", "kit:client-fixed-get", lanes=SAFETY, least=2204),
    Unit("kit-pico", "wz-runtime-coop", "kit:pico-abi", lanes=SAFETY, least=680),
    Unit("kit-pico", "wz-session-core", "kit:pico-abi", lanes=SAFETY, least=4601),
    # The interpreter's written units: forms miri_inventory.py does not make (a few tests named of
    # a module whose other tests open sockets, which it does not have; a build script's
    # environment; a module of the host's calls the interpreter has). It makes the rest.
    Unit("arena-cells", "wz-session-core", "args",
         ("--features", "codec-push,codec-declare,declare-final,request-query,codec-response,codec-response-final"),
         lanes=MIRI,
         filters=("key_arena::", "bounded::", "lent_control::", "lent_push::", "lent_request::",
                  "lent_response::", "test_axes::")),
    Unit("arena-cells-fixed", "wz-session-core", "args",
         ("--no-default-features", "--features", "alloc,bounded-heapless"), lanes=MIRI,
         filters=("key_arena::", "bounded::")),
    # A table's rows taken a page at a time: a row's place read through the list of the pages'
    # places, a list given back when its first page is refused, and every page given back.
    Unit("paged-rows", "wz-session-core", "args", (), lanes=MIRI,
         filters=("slot_map::tests::a_paged_", "slot_map::tests::a_page_holds_")),
    Unit("lent-records", "wz-session-core", "args", ("--no-default-features", "--features", LENT_RECORDS),
         lanes=MIRI, filters=("lent_tests",)),
    # A row a holder reaches by its address past the table's borrows, two rows one walk hands held
    # at once, and a hold whose declaration went read while its slot takes later ones on another
    # thread: on the growable, on-use and region tables, and in the fixed form on the fixed tables
    # too, whose rows lie in them.
    Unit("row-holds", "wz-session-core", "args", (), lanes=MIRI, filters=ROW_HOLDS),
    Unit("row-holds-fixed", "wz-session-core", "args",
         ("--no-default-features", "--features", "alloc,bounded-heapless"), lanes=MIRI,
         filters=ROW_HOLDS),
    Unit("lane-arena", "wz-capi-coop", "args", (), lanes=MIRI, filters=("tests::arena::",)),
    # The same tables in the one-lock form (`wz_one_lock`: a read task beside the program's calls,
    # no lock of a value's own), where every link's values lie under the session's one lock and a
    # link's transmit half, batching as every build of the engine does, resolves its link through
    # its row's gate as it is dropped: the lifetime of a gate a place outlives its link on is read
    # by the interpreter, not only by a native run.
    Unit("lane-arena-one-lock", "wz-capi-coop", "args", ("--features", "threads"), lanes=MIRI,
         filters=("tests::arena::",), env=("WZ_COOP_VALUE_LOCKS=off",)),
    # A link's one outbound region: the bodies that read a slot's bytes by stride and count, and the
    # claim of a pool's slot, read by the interpreter in each form the region holds.
    Unit("link-records", "wz-session-core", "args",
         ("--features", "session-unicast,session-unicast-accept"), lanes=MIRI,
         filters=("link::records::",)),
    # A platform socket held by value in a link's words, moved and dropped through its type's table.
    Unit("erased-socket", "wz-runtime-coop", "args",
         ("--features", "session-unicast,alloc,session-unicast-accept"), lanes=MIRI,
         filters=("erased_socket::",)),
    Unit("host-os", "wz-platform", "args", (), lanes=MIRI, filters=("os::",)),
    # A value of its own lock in the form of threads: two threads write it, one trying it first,
    # and the guard's hand-back across threads is read by the interpreter.
    Unit("held-by-threads", "wz-runtime-coop", "args", ("--features", "alloc,session-unicast,std"),
         lanes=MIRI, filters=("sync::held_by_threads_interpreted::",)),
    # The host's lock word: a release that finds a sleeper counted hands the lock over instead of
    # freeing it, and only a thread back from its sleep takes a handed word. Read by the
    # interpreter on the tests that sleep, wake and hand over across threads, which are the
    # system target's where the host's own wake is their subject.
    Unit("raw-lock", "wz-host-sync", "args", (), lanes=MIRI,
         targets=("--lib", "--test", "wz_host_sync_system"),
         filters=("interpreted::a_lock_handed_to_its_sleeper_and_taken_again_orders_every_write",
                  "tests::an_uncontended_release_frees_the_word",
                  "waits::a_sleeper_counts_itself_on_the_lock_and_its_release_wakes_it",
                  "waits::a_waiter_wakes_on_the_notification_and_sees_the_write")),
    # The turn: a record posted while another thread holds it is run by that holder as it lets
    # go, a record pushed as the holder lets go is run by the let-go's second look or the
    # poster's try, and a record's drop waits for its run; the interpreter reads each hand-over
    # of a record that lies in its poster's frame.
    Unit("turn", "wz-host-sync", "args", (), lanes=MIRI, filters=("turn::",)),
    # The reader's seat: what the reader owns stays in its place (an `UnsafeCell`) and sitting
    # only marks it taken, under a lock and condition in a build of threads and a flag in one of
    # one thread; the interpreter reads each form's hand-over of that place.
    Unit("seat", "wz-capi-coop", "args", (), lanes=MIRI, filters=("seat::",)),
    Unit("seat-one-thread", "wz-capi-coop", "args",
         ("--no-default-features", "--features", "std,declare"), lanes=MIRI, filters=("seat::",)),
    # A watch of a time base dropped from inside its own wake, and from inside another's: what the
    # wake reads after it, read by the interpreter. One dropped while another thread wakes its waker
    # is searched in every schedule by the model checker (`time_base::tests::interleavings::`), whose
    # build this lane does not make.
    Unit("time-base-watch", "wz-node-time", "args", ("--features", "time-base,threads"), lanes=MIRI,
         filters=("time_base::tests::a_watch_dropped_",)),
)

# What a lane sets for its own builds and a resolution must not see: the feature sets are read with
# the workspace's own toolchain and flags, as the two builds resolve them. A sanitizer's flags
# reaching `cargo tree` make it probe the target with them, which the workspace's stable compiler
# refuses; a nightly named for the lane would resolve with another cargo than the build's.
LANE_ENV = ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTDOCFLAGS", "RUSTUP_TOOLCHAIN",
            "LLVM_PROFILE_FILE", "MIRIFLAGS", "MIRI_SYSROOT")

# The C programs of the pico C ABI the sanitizer lanes build against the library and run: the
# examples of the package, as the Platform workflow's `capi-examples` job runs them.
PROGRAMS: tuple[tuple[str, str], ...] = (
    ("crates/wz-capi-pico/examples/c/profiles.c", "example of pub/sub and query under profiles"),
    ("crates/wz-capi-pico/examples/c/transports.c", "example of tcp, udp and a group"),
    ("crates/wz-capi-pico/tests/c/pico_app_transport.c", "a transport the program supplies"),
    ("crates/wz-capi-pico/tests/c/pico_app_transport_dial.c", "a dial over the program's transport, woken by its report"),
    ("crates/wz-capi-pico/examples/c/own_transport.c", "a network stack of the program's own"),
    ("crates/wz-capi-pico/examples/c/batching.c", "batching on and off with a flush"),
    ("crates/wz-capi-pico/examples/c/e2e.c", "end-to-end protection across a session"),
    ("crates/wz-capi-pico/examples/c/supervision.c", "supervision of a periodic stream"),
    ("crates/wz-capi-pico/examples/c/periodic.c", "a program's own periodic task"),
    ("crates/wz-capi-pico/examples/c/periodic_step.c", "a session stepped on the program's cycle and time"),
    ("crates/wz-capi-pico/examples/c/group_cycle.c", "a member of a group that sends at set times"),
    ("crates/wz-capi-pico/examples/c/keyed.c", "a keyed topic with a last value per instance"),
    ("crates/wz-capi-pico/examples/c/history.c", "history for a late subscriber"),
    ("crates/wz-capi-pico/examples/c/redial.c", "a client that dials its lost link again"),
    ("crates/wz-capi-pico/examples/c/config_file.c", "a session configured from one file"),
)


class Refused(Exception):
    """A set that cannot be resolved, said in a sentence."""


def lane_units(lane: str) -> tuple[Unit, ...]:
    """The units written here and, for the interpreter's lane, those `miri_inventory.py` makes of
    the tree: the tests of every module of unsafe code no written unit runs."""
    if lane != "miri":
        return UNITS
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import miri_inventory

    try:
        made = miri_inventory.made_units(ROOT)
    except (ValueError, miri_inventory.TomlError) as error:
        raise Refused(f"the interpreter's units were not made: {error}") from error
    return UNITS + tuple(Unit(m.unit, m.crate, "args", m.args, lanes=MIRI, filters=m.filters, env=m.env)
                         for m in made)


def units_of(lane: str, units: tuple[Unit, ...] | None = None) -> list[Unit]:
    if lane not in LANES:
        raise Refused(f"no lane {lane!r}: the lanes are {', '.join(LANES)}")
    return [u for u in (lane_units(lane) if units is None else units) if lane in u.lanes]


def crates_of(lane: str, units: tuple[Unit, ...] | None = None) -> list[str]:
    """The crates the lane's units test, in the order first named."""
    out: list[str] = []
    for unit in units_of(lane, units):
        if unit.crate not in out:
            out.append(unit.crate)
    return out


def parts_of(lane: str, units: tuple[Unit, ...] | None = None) -> list[str]:
    """The parts the lane is judged in (`--parts`), its units in their order first. Refused where two
    would share a name: `scripts/verify.sh` runs a unit by its name and its crate, so one verdict
    would stand for both."""
    out = [f"{u.unit}{PART_SEP}{u.crate}" for u in units_of(lane, units)]
    if lane in SANITIZED:
        out += SANITIZER_LEGS
    for part in out:
        if out.count(part) > 1 or (part not in SANITIZER_LEGS and part.count(PART_SEP) != 1):
            raise Refused(f"lane {lane}: part {part} does not name one unit")
    return out


def shard_of(parts: list[str], shard: str) -> list[str]:
    """The parts shard `K/N` of a lane runs (`--shard`): those whose position is congruent to K
    modulo N, so that the N shards of one count hold every part once. Refused for a shard that is
    not K of N with N at least 2, and for one that holds no part."""
    m = re.fullmatch(r"(0|[1-9][0-9]*)/([1-9][0-9]*)", shard)
    if m is None or int(m.group(2)) < 2 or int(m.group(1)) >= int(m.group(2)):
        raise Refused(f"shard {shard!r} is not K/N with N at least 2 and K below N")
    held = parts[int(m.group(1))::int(m.group(2))]
    if not held:
        raise Refused(f"shard {shard} of {len(parts)} part(s) holds none")
    return held


def parse_profile_args(text: str) -> tuple[str, ...]:
    """The cargo arguments `wz_config.py --resolve-features` printed for the library."""
    tokens = tuple(text.split())
    if len(tokens) != 3 or tokens[:2] != PROFILE_PREFIX:
        raise Refused(f"the library profile resolved to {text.strip()!r}, not "
                      f"`--no-default-features --features <list>`")
    if LIBRARY_ENGINE not in tokens[2].split(","):
        raise Refused(f"the library profile does not resolve to the cooperative engine "
                      f"({LIBRARY_ENGINE}): {text.strip()}")
    return tokens


def parse_profile_env(lines: list[str]) -> tuple[str, ...]:
    """The limits and policies `wz_config.py --resolve-build` printed after the library's arguments,
    one `NAME=value` a line, each a word a unit's line can carry."""
    out = []
    for line in lines:
        line = line.strip()
        if not line:
            continue
        name, sep, value = line.partition("=")
        if not sep or not re.fullmatch(r"[A-Z][A-Z0-9_]*", name) or re.search(r"[\s|]", value):
            raise Refused(f"the library profile's build states {line!r}, not one `NAME=value` word")
        out.append(line)
    return tuple(out)


def passed_by_target(text: str) -> dict[str, int]:
    """The tests each target of a captured `cargo test` run passed, by the target's name: the test
    executable each `Running` line names, without the hash cargo appends, read up to the summary
    after it."""
    out: dict[str, int] = {}
    current = None
    for line in text.splitlines():
        running = re.match(r"^\s*Running (?:unittests )?\S+ \((?:.*/)?([^/()]+?)-[0-9a-f]+(?:\.exe)?\)\s*$", line)
        if running is not None:
            current = running.group(1)
            out.setdefault(current, 0)
            continue
        result = re.match(r"^test result: (?:ok|FAILED)\. (\d+) passed", line)
        if result is not None and current is not None:
            out[current] += int(result.group(1))
            current = None
    return out


def filtered_findings(text: str, filters: list[str]) -> list[str]:
    """Each libtest filter of a captured run that no test passed under: a filter of a module whose
    tests the build left out, or the interpreter ignores, reads nothing, and its unit would pass on
    the others' tests."""
    passed = re.findall(r"^test (\S+) \.\.\. ok$", text, re.M)
    return [f"the filter {f} ran no test that passed" for f in filters if not any(f in name for name in passed)]


def held_findings(text: str, targets: list[str]) -> list[str]:
    """Each target named that passed no test in a captured run, said."""
    passed = passed_by_target(text)
    return [f"the test target {name} {'passed no test' if name in passed else 'did not run'}"
            for name in targets if passed.get(name, 0) == 0]


def judge_run(named: list[str], findings, flag: str, what: str) -> None:
    """The mode `flag` over its words: a captured run, then each `what` that `findings` holds it to."""
    if len(named) < 2:
        raise Refused(f"{flag} takes a captured run and at least one {what}")
    missing = findings(Path(named[0]).read_text(encoding="utf-8", errors="replace"), named[1:])
    if missing:
        raise Refused("; ".join(missing))


def upstream_args(profile_path: str = LIBRARY_PROFILE, sets: tuple[str, ...] = UPSTREAM_SETS) -> list[str]:
    """The arguments of scripts/lib/pico_upstream_programs.py that run zenoh-pico's tests the lanes
    take against the library of the profile: the profile by its registered name."""
    return ["--host-library", Path(profile_path).stem, "--sets", ",".join(sets)]


def library_features(profile_args: tuple[str, ...]) -> str:
    """The library's capabilities without its engine, which pico-c-program.sh names itself."""
    return ",".join(f for f in profile_args[2].split(",") if f != LIBRARY_ENGINE)


def parse_tree(text: str) -> dict[str, list[str]]:
    """Each package of `cargo tree --prefix none --format '{p}|{f}'` output with the features cargo
    enabled for it, read from the first line that names it (a repeated package is the same build)."""
    found: dict[str, list[str]] = {}
    for line in text.splitlines():
        if "|" not in line:
            continue
        package, _, features = line.partition("|")
        name = package.strip().split(" ")[0]
        if not name or name in found:
            continue
        features = features.strip()
        if features.endswith("(*)"):
            features = features[: -len("(*)")].strip()
        found[name] = [f for f in features.split(",") if f]
    return found


def feature_args(crate: str, enabled: dict[str, list[str]], declared: dict[str, set[str]],
                 where: str, tests_with: tuple[str, ...] = ()) -> tuple[str, ...]:
    """The cargo arguments that build `crate` with exactly the features `where` gives it, and
    those of `tests_with` its tests are written behind. One of these the crate does not declare, or
    `where` gives it already, is refused: it would name a need the unit does not have."""
    if crate not in enabled:
        raise Refused(f"{where} does not reach {crate}, so it gives the crate no build to measure")
    if crate not in declared:
        raise Refused(f"{crate} is not a package of the crates workspace")
    kept = [f for f in enabled[crate] if f in declared[crate] and f != "default"]
    for feature in tests_with:
        if feature not in declared[crate]:
            raise Refused(f"{crate} declares no feature {feature}, which its unit's tests are said to need")
        if feature in kept:
            raise Refused(f"{where} gives {crate} {feature} already, so its unit's tests need none added")
        kept.append(feature)
    return ("--no-default-features", "--features", ",".join(kept)) if kept else ("--no-default-features",)


def parse_executables(text: str) -> list[str]:
    """The test executables a `cargo test --no-run --message-format=json` report names."""
    out: list[str] = []
    for line in text.splitlines():
        if not line.startswith("{"):
            continue
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if (msg.get("reason") == "compiler-artifact" and msg.get("executable")
                and (msg.get("profile") or {}).get("test")):
            if msg["executable"] not in out:
                out.append(msg["executable"])
    return out


class Resolver:
    """Runs the commands a resolution needs, each once."""

    def __init__(self) -> None:
        self._profile: tuple[str, ...] | None = None
        self._profile_env: tuple[str, ...] = ()
        self._trees: dict[str, dict[str, list[str]]] = {}
        self._declared: dict[str, set[str]] | None = None

    @staticmethod
    def _run(cmd: list[str]) -> str:
        env = resolution_env(os.environ)
        proc = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, env=env)
        if proc.returncode != 0:
            raise Refused(f"`{' '.join(cmd)}` exited {proc.returncode}: {proc.stderr.strip()[-800:]}")
        return proc.stdout

    def profile(self) -> tuple[str, ...]:
        """The library's cargo arguments, the first line of its whole build."""
        if self._profile is None:
            lines = self._run([sys.executable, "scripts/lib/wz_config.py", "--resolve-build", "pico",
                               LIBRARY_PROFILE]).splitlines()
            self._profile = parse_profile_args(lines[0] if lines else "")
            self._profile_env = parse_profile_env(lines[1:])
        return self._profile

    def profile_env(self) -> tuple[str, ...]:
        """The limits and policies the library's build is run with, the rest of its whole build."""
        self.profile()
        return self._profile_env

    def unit_env(self, unit: Unit) -> tuple[str, ...]:
        """What a unit's build is run with: its own, and the library's limits and policies for the
        library's own crate built as the library is."""
        if unit.source == "library" and unit.crate == LIBRARY_CRATE:
            return (*unit.env, *self.profile_env())
        return unit.env

    def declared(self) -> dict[str, set[str]]:
        if self._declared is None:
            meta = json.loads(self._run(["cargo", "metadata", "--format-version", "1", "--no-deps",
                                         "--manifest-path", "Cargo.toml"]))
            self._declared = {p["name"]: set(p.get("features", {})) for p in meta["packages"]}
        return self._declared

    def tree(self, key: str) -> dict[str, list[str]]:
        if key not in self._trees:
            fmt = ["-e", "normal", "--prefix", "none", "--format", "{p}|{f}", "--locked"]
            if key == "library":
                cmd = ["cargo", "tree", "--manifest-path", "Cargo.toml", "-p", LIBRARY_CRATE,
                       *self.profile(), *fmt]
            else:
                manifest, args, target = KITS[key]
                cmd = ["cargo", "tree", "--manifest-path", f"{manifest}/Cargo.toml", *args,
                       "--target", target, *fmt]
            self._trees[key] = parse_tree(self._run(cmd))
        return self._trees[key]

    def cargo_args(self, unit: Unit) -> tuple[str, ...]:
        if unit.source == "args":
            return unit.args
        if unit.source == "library":
            if unit.crate == LIBRARY_CRATE:
                return self.profile()
            return feature_args(unit.crate, self.tree("library"), self.declared(),
                                f"the C library ({LIBRARY_PROFILE})", unit.tests_with)
        if unit.source.startswith("kit:"):
            kit = unit.source[len("kit:"):]
            if kit not in KITS:
                raise Refused(f"unit {unit.unit} of {unit.crate} names no kit image {kit!r}")
            return feature_args(unit.crate, self.tree(kit), self.declared(), f"the kit image {kit}",
                                unit.tests_with)
        raise Refused(f"unit {unit.unit} of {unit.crate} has no source {unit.source!r}")


def resolution_env(environ: object) -> dict[str, str]:
    """The environment a resolution runs in: the caller's, without what a lane sets for its builds."""
    return {key: value for key, value in dict(environ).items() if key not in LANE_ENV}


def unit_line(unit: Unit, cargo_args: tuple[str, ...], env: tuple[str, ...] | None = None) -> str:
    fields = (unit.unit, unit.crate, " ".join((*cargo_args, *unit.targets)), " ".join(unit.filters),
              " ".join(unit.env if env is None else env), " ".join(unit.harness), str(unit.least))
    for value in fields:
        if "|" in value or "\n" in value:
            raise Refused(f"unit {unit.unit} of {unit.crate} carries a separator in {value!r}")
    return "|".join(fields)


def selftest() -> int:
    cases = 0

    # Every lane has a unit, and every unit a lane and a source this file resolves.
    for lane in LANES:
        assert units_of(lane), f"lane {lane} has no unit"
    assert all(u.lanes and u.lanes <= set(LANES) for u in UNITS), "a unit names no lane or an unknown one"
    assert all(u.source in ("args", "library") or u.source[len("kit:"):] in KITS for u in UNITS)
    assert all(u.filters for u in UNITS if "miri" in u.lanes), "an interpreter unit without filters"
    # Red if a written unit of the interpreter's lane is resolved: miri_inventory.py reads its
    # arguments as written to know which tests it runs.
    assert all(u.source == "args" for u in UNITS if "miri" in u.lanes), "an interpreter unit not of args"
    assert crates_of("coverage") == ["wz-capi-pico", "wz-capi-coop", "wz-runtime-coop",
                                     "wz-session-core", "wz-session-mcu"], crates_of("coverage")
    try:
        units_of("valgrind")
    except Refused:
        cases += 1
    else:
        raise AssertionError("an unknown lane was given units")
    cases += 1

    # The parts a lane is judged in: every unit once and a sanitizer's legs, so no unit's verdict is
    # another's. Written out: a unit added to the lane is a part added to the gate.
    assert parts_of("asan") == [
        "library.wz-capi-pico", "library.wz-capi-coop", "library.wz-runtime-coop", "library.wz-session-core",
        "library-memory.wz-capi-pico", "coop-threads.wz-capi-pico", "kit-client.wz-session-mcu",
        "kit-client.wz-runtime-coop", "kit-client.wz-session-core", "kit-pico.wz-runtime-coop",
        "kit-pico.wz-session-core", "programs", "upstream"], parts_of("asan")
    assert not set(SANITIZER_LEGS) & set(parts_of("coverage")), parts_of("coverage")
    cases += 1
    # The engine's tasks run under the detector of races alone, in the library's build with what
    # starts them added.
    assert [part for lane in LANES[:3] for part in parts_of(lane) if part.startswith("library-tasks")] \
        == ["library-tasks.wz-capi-coop"], [parts_of(lane) for lane in LANES[:3]]
    tasks = next(u for u in UNITS if u.unit == "library-tasks")
    assert tasks.lanes == RACES and tasks.source == "library", tasks
    assert {"std", "link-dispatch"} <= set(tasks.tests_with), tasks.tests_with
    cases += 1
    for twice in ((Unit("u", "c", "args"), Unit("u", "c", "args", ("--features", "x"))), (Unit("u.v", "c", "args"),)):
        try:
            parts_of("asan", twice)
        except Refused as error:
            assert "does not name one unit" in str(error), str(error)
            cases += 1
        else:
            raise AssertionError(f"{twice} were given parts")
    # The shards of one count hold every part once, in its order within each, and a shard that is
    # not one of its count, or holds nothing, is refused rather than run as none.
    five = ["a.c", "b.c", "c.c", "d.c", "e.c"]
    assert (shard_of(five, "0/2"), shard_of(five, "1/2")) == (["a.c", "c.c", "e.c"], ["b.c", "d.c"])
    assert sorted(p for k in range(3) for p in shard_of(five, f"{k}/3")) == five
    cases += 1
    for bad in ("2/2", "0/1", "1", "a/2", "01/2", "-1/2", "1/-2"):
        try:
            shard_of(five, bad)
        except Refused as error:
            assert "is not K/N" in str(error), str(error)
            cases += 1
        else:
            raise AssertionError(f"shard {bad!r} was dealt")
    try:
        shard_of(["a.c"], "1/2")
    except Refused as error:
        assert "holds none" in str(error), str(error)
        cases += 1
    else:
        raise AssertionError("a shard of no part was dealt")

    # The aliasing model the interpreter's lane judges by is a variable of its caller's
    # (`WZ_MIRI_BORROWS`, scripts/verify-miri.sh), and bx gives a run, and keys its call and its kept
    # verdict by, only the variables bx.toml's `[env] pass` names: one it did not name ran the
    # default model under the other's key. Red if bx.toml stops passing it, or the lane reads the
    # model by another name.
    passed = re.search(r"^pass = \[(.*)\]$", (ROOT / "bx.toml").read_text(encoding="utf-8"), re.MULTILINE)
    verify_text = (ROOT / "scripts" / "verify-miri.sh").read_text(encoding="utf-8")
    assert "${WZ_MIRI_BORROWS:-stacked}" in verify_text, "verify-miri.sh reads the model by another name"
    assert passed is not None and '"WZ_MIRI_BORROWS"' in passed.group(1).split(", "), passed and passed.group(1)
    cases += 1

    # The profile's arguments: the shape wz_config prints, the engine, and the list without it.
    args = parse_profile_args("--no-default-features --features os-host,peer,query\n")
    assert args == ("--no-default-features", "--features", "os-host,peer,query"), args
    assert library_features(args) == "peer,query"
    for bad, needle in (("--no-default-features --features peer,query", "cooperative engine"),
                        ("--no-default-features", "not "),
                        ("--features os-host extra words", "not ")):
        try:
            parse_profile_args(bad)
        except Refused as error:
            assert needle in str(error), (bad, str(error))
            cases += 1
        else:
            raise AssertionError(f"{bad!r} was read as the library's arguments")

    # cargo tree's lines: the first naming of a package wins, a repeat marker and an empty list read.
    tree = parse_tree("wz-capi-pico v0.1.0 (/x/crates/wz-capi-pico)|os-host,peer\n"
                      "wz-session-core v0.1.0 (/x/crates/wz-session-core)|alloc,codec-push\n"
                      "wz-session-core v0.1.0 (/x/crates/wz-session-core)|alloc (*)\n"
                      "wz-capi-port v0.1.0 (/x/crates/wz-capi-port)| (*)\n"
                      "noise without a separator\n")
    assert tree == {"wz-capi-pico": ["os-host", "peer"], "wz-session-core": ["alloc", "codec-push"],
                    "wz-capi-port": []}, tree
    cases += 1

    # A resolved set keeps what the crate declares, drops an optional dependency's name and
    # `default`, and an empty one is a build with no feature; a crate the build does not reach fails.
    declared = {"wz-session-core": {"alloc", "codec-push", "default"}, "wz-capi-port": {"std"}}
    enabled = {"wz-session-core": ["alloc", "hashbrown", "default", "codec-push"], "wz-capi-port": []}
    assert feature_args("wz-session-core", enabled, declared, "w") == (
        "--no-default-features", "--features", "alloc,codec-push")
    assert feature_args("wz-capi-port", enabled, declared, "w") == ("--no-default-features",)
    for crate, needle in (("wz-session-mcu", "does not reach"), ("wz-other", "does not reach")):
        try:
            feature_args(crate, enabled, declared, "the build")
        except Refused as error:
            assert needle in str(error), str(error)
            cases += 1
        else:
            raise AssertionError(f"{crate} was given a set by a build that does not reach it")
    try:
        feature_args("wz-session-mcu", {"wz-session-mcu": ["alloc"]}, declared, "the build")
    except Refused as error:
        assert "not a package" in str(error), str(error)
        cases += 1
    else:
        raise AssertionError("a crate of no workspace was given a set")

    # What a crate's tests are written behind is added to the build's own features; one the crate has
    # not, or the build gives already, is refused.
    coop = ({"wz-capi-coop": ["host-sys", "listen"]}, {"wz-capi-coop": {"host-sys", "listen", "std"}})
    assert feature_args("wz-capi-coop", *coop, "w", ("std",)) == (
        "--no-default-features", "--features", "host-sys,listen,std")
    for asked, needle in ((("nostd",), "declares no feature nostd"), (("listen",), "gives wz-capi-coop listen already")):
        try:
            feature_args("wz-capi-coop", *coop, "w", asked)
        except Refused as error:
            assert needle in str(error), str(error)
            cases += 1
        else:
            raise AssertionError(f"{asked} was added")
    # The engine's own tests, and not only those of its parts, are in the library's unit. Red where the
    # unit runs the crate with no `std`, or passes on no test.
    engine = [u for u in UNITS if u.unit == "library" and u.crate == "wz-capi-coop"]
    assert len(engine) == 1 and engine[0].tests_with == ("std",), engine
    assert all(u.least >= 1 for u in UNITS), [u for u in UNITS if u.least < 1]
    assert not [u for u in UNITS if u.tests_with and (u.source == "args" or u.crate == LIBRARY_CRATE)], \
        "a unit whose arguments are its own names features beside them"
    cases += 1

    # A unit's line: its targets after its features, its filters, what it is run with, and the fewest tests
    # that pass; and a separator refused.
    line = unit_line(Unit("u", "wz-capi-coop", "args", filters=("tests::lane::", "os::")),
                     ("--features", "a,b"))
    assert line == "u|wz-capi-coop|--features a,b --lib|tests::lane:: os::|||1", line
    line = unit_line(Unit("u", "c", "args", filters=("f",), env=("A=1", "B=2")), ())
    assert line == "u|c|--lib|f|A=1 B=2||1", line
    # A resolved environment takes the unit's place, and the harness arguments come last.
    line = unit_line(Unit("u", "c", "args", targets=("--test", "t"), env=("A=1",), harness=("--ignored",),
                          least=7),
                     ("--no-default-features",), ("A=1", "WZ_LIMIT_X=3"))
    assert line == "u|c|--no-default-features --test t||A=1 WZ_LIMIT_X=3|--ignored|7", line
    cases += 1

    # The memory instruments run under each sanitizer in the library's build, each target named, their
    # ignored tests one at a time; they are no unit of the coverage or the interpreter.
    memory = [u for u in UNITS if u.unit == "library-memory"]
    assert len(memory) == 1 and memory[0].crate == LIBRARY_CRATE and memory[0].source == "library", memory
    assert memory[0].lanes == {"tsan", "asan"}, memory[0].lanes
    assert memory[0].targets == ("--test", "allocation_faults", "--test", "no_heap_after_open"), memory[0].targets
    assert memory[0].harness == ("--ignored", "--test-threads=1"), memory[0].harness
    assert all("library-memory" != u.unit for u in units_of("coverage") + units_of("miri"))
    cases += 1

    # The profile's whole build: its arguments, then its limits and policies; a line that is no word is
    # refused. Only the library's own crate built as the library takes them.
    assert parse_profile_env(["WZ_LIMIT_PICO_FRAG_MAX_BYTES=300000", "", "WZ_POLICY_HANDSHAKE_COOKIE=fixed\n"]) == (
        "WZ_LIMIT_PICO_FRAG_MAX_BYTES=300000", "WZ_POLICY_HANDSHAKE_COOKIE=fixed")
    for bad in ("NO_VALUE", "lower=1", "A=two words", "A=x|y"):
        try:
            parse_profile_env([bad])
        except Refused:
            cases += 1
        else:
            raise AssertionError(f"{bad!r} was read as a word of the build")
    stated = Resolver()
    stated._profile = ("--no-default-features", "--features", "os-host")
    stated._profile_env = ("WZ_LIMIT_X=3",)
    assert stated.unit_env(Unit("library", LIBRARY_CRATE, "library", env=("A=1",))) == ("A=1", "WZ_LIMIT_X=3")
    assert stated.unit_env(Unit("library", "wz-capi-coop", "library")) == ()
    assert stated.unit_env(Unit("u", LIBRARY_CRATE, "args", env=("A=1",))) == ("A=1",)
    cases += 1

    # A captured run's tests by target: a target that passed none, or did not run, is said.
    run = "\n".join((
        "     Running unittests src/lib.rs (/t/x86_64-unknown-linux-gnu/debug/deps/wz_capi_pico-0123abcd)",
        "test result: ok. 4 passed; 0 failed; 0 ignored",
        "     Running tests/allocation_faults.rs (/t/debug/deps/allocation_faults-89abcdef01234567)",
        "running 9 tests",
        "test result: ok. 9 passed; 0 failed; 0 ignored",
        "     Running tests/no_heap_after_open.rs (target/debug/deps/no_heap_after_open-fedcba98)",
        "test result: ok. 0 passed; 0 failed; 1 ignored",
        "   Doc-tests wz_capi_pico",
        "test result: ok. 3 passed; 0 failed",
    ))
    assert passed_by_target(run) == {"wz_capi_pico": 4, "allocation_faults": 9, "no_heap_after_open": 0}, \
        passed_by_target(run)
    assert held_findings(run, ["allocation_faults"]) == []
    # A filter is held to a test that passed under it: one the run ignored, or whose tests failed,
    # is said.
    ran = "test a::tests::one ... ok\ntest b::tests::two ... ignored\ntest c::tests::three ... FAILED\n"
    assert filtered_findings(ran, ["a::tests::", "a::"]) == []
    assert filtered_findings(ran, ["b::tests::", "c::", "d::"]) == [
        "the filter b::tests:: ran no test that passed", "the filter c:: ran no test that passed",
        "the filter d:: ran no test that passed"], filtered_findings(ran, ["b::tests::", "c::", "d::"])
    assert held_findings(run, ["no_heap_after_open", "open_heap"]) == [
        "the test target no_heap_after_open passed no test", "the test target open_heap did not run"]
    cases += 1

    # zenoh-pico's tests run by the profile's name, of the sets the lanes take.
    assert upstream_args() == ["--host-library", "host-peer-ext-admin", "--sets", "tests"], upstream_args()
    assert upstream_args("configs/profiles/p.conf", ("tests", "c11")) == ["--host-library", "p", "--sets", "tests,c11"]
    cases += 1
    try:
        unit_line(Unit("u", "c", "args"), ("--features", "a|b"))
    except Refused:
        cases += 1
    else:
        raise AssertionError("a separator inside a field was written")

    # The resolver: an args unit is itself, a kit the table lacks is refused.
    resolver = Resolver()
    assert resolver.cargo_args(Unit("u", "c", "args", ("--features", "x"))) == ("--features", "x")
    for unit, needle in ((Unit("u", "c", "kit:nowhere"), "no kit image"), (Unit("u", "c", "elsewhere"), "no source")):
        try:
            resolver.cargo_args(unit)
        except Refused as error:
            assert needle in str(error), str(error)
            cases += 1
        else:
            raise AssertionError(f"{unit.source} was resolved")

    # Red if the interpreter's program (`miri_units.py`), which resolves no unit, says one otherwise
    # than the resolver does, or a unit written for its lane has arguments to resolve.
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import miri_units

    for unit in (u for u in UNITS if "miri" in u.lanes):
        assert miri_units.line_of(unit) == unit_line(unit, resolver.cargo_args(unit), resolver.unit_env(unit)), unit
    cases += 1

    # A resolution does not see a lane's flags or its nightly, and keeps the rest of the caller's.
    clean = resolution_env({"RUSTFLAGS": "-Zsanitizer=thread", "CARGO_ENCODED_RUSTFLAGS": "-Zx",
                            "RUSTUP_TOOLCHAIN": "nightly", "MIRI_SYSROOT": "/s", "PATH": "/bin"})
    assert clean == {"PATH": "/bin"}, clean
    cases += 1

    # cargo's report: only test executables, each once, and a line that is not JSON passes by.
    report = "\n".join((
        json.dumps({"reason": "compiler-artifact", "executable": "/t/deps/a-1", "profile": {"test": True}}),
        json.dumps({"reason": "compiler-artifact", "executable": "/t/deps/a-1", "profile": {"test": True}}),
        json.dumps({"reason": "compiler-artifact", "executable": "/t/build/b", "profile": {"test": False}}),
        json.dumps({"reason": "compiler-artifact", "executable": None, "profile": {"test": True}}),
        json.dumps({"reason": "build-finished", "success": True}),
        "{not json",
        "   Compiling a v0.1.0",
    ))
    assert parse_executables(report) == ["/t/deps/a-1"], parse_executables(report)
    cases += 1

    # A lane asks the machine for the nightly and its components, and installs neither
    # (`toolchain` of scripts/lib/verify-units.sh). Red if one that lacks something goes on, says it
    # without its name, or is taken for a pass; or if rustup is asked for anything but the list.
    def asked(installed: str | None, *components: str) -> tuple[int, str, str]:
        with tempfile.TemporaryDirectory() as held:
            tools, calls = Path(held), Path(held) / "calls"
            answer = "exit 1" if installed is None else f"printf '%s\\n' {installed}"
            for name, body in (("cargo", ""), ("rustc", "echo 'host: x-y-z'"),
                               ("rustup", f'echo "$*" >>"{calls}"\n{answer}')):
                (tools / name).write_text(f"#!/usr/bin/env bash\n{body}\n", encoding="utf-8")
                (tools / name).chmod(0o755)
            run = subprocess.run(
                ["bash", "-euo", "pipefail", "-c",
                 'plan_py=none; source "$1/scripts/lib/verify-units.sh"; shift; toolchain "$@"; echo "host=$host"',
                 "lane", str(ROOT), *components],
                cwd=ROOT, capture_output=True, text=True, env={**os.environ, "PATH": f"{tools}:{os.environ['PATH']}"})
            return run.returncode, run.stdout + run.stderr, calls.read_text(encoding="utf-8")

    held = "llvm-tools-x-y-z rust-src rust-std-x-y-z"
    status, said, calls = asked(held, "llvm-tools", "rust-src")
    assert (status, said) == (0, "host=x-y-z\n"), (status, said)
    status, said, more = asked(held, "llvm-tools", "miri", "rust")
    assert status == 2 and "NOT MEASURED" in said and said.endswith("lacks: miri rust\n"), (status, said)
    status, said, none = asked(None, "rust-src")
    assert status == 2 and "NOT MEASURED -- this machine has no toolchain nightly-" in said, (status, said)
    asks = (calls + more + none).splitlines()
    assert len(asks) == 3 and all(re.fullmatch(r"component list --toolchain nightly-[0-9-]+ --installed", a)
                                  for a in asks), asks
    cases += 4

    # What puts them there names every component a lane asks for: the fleet's tool, for each lane that
    # asks, and the hosted jobs' steps. Red if a lane comes to need one that no machine is given.
    table = re.search(r"(?ms)^\[platform\.linux\.tools\.rust-nightly\]\n(.*?)^\[",
                      (ROOT / "bx.toml").read_text(encoding="utf-8"))
    assert table is not None, "bx.toml declares no rust-nightly for linux"
    given = re.search(r'^install = ".* --component ([^"]*)"$', table.group(1), re.MULTILINE)
    assert given is not None, table.group(1)
    hosted = (ROOT / ".github" / "workflows" / "nightly.yml").read_text(encoding="utf-8")
    stepped = set(re.findall(r'toolchain install "\$channel" --profile minimal ((?:--component [\w-]+ )+)', hosted))
    for script in ("verify.sh", "verify-coverage.sh", "verify-miri.sh"):
        needs = re.findall(r"^ +toolchain ([\w -]+)$", (ROOT / "scripts" / script).read_text(encoding="utf-8"),
                           re.MULTILINE)
        assert len(needs) == 1, f"{script} asks for its toolchain {len(needs)} times"
        assert set(needs[0].split()) <= set(given.group(1).split()), (script, needs, given.group(1))
        assert "".join(f"--component {c} " for c in needs[0].split()) in stepped, (script, needs, stepped)
        assert f'"scripts/{script}"' in table.group(1), f"rust-nightly's needed_by does not name {script}"
    for lane in ("Vcov", "Vtsan", "Vasan", "Vmiri"):
        assert f'"--layer {lane}"' in table.group(1), f"rust-nightly's needed_by does not name {lane}"
    cases += 1

    print(f"verify_plan selftest: {cases} cases pass")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="the units the verification lanes run")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--units", metavar="LANE")
    mode.add_argument("--crates", metavar="LANE")
    mode.add_argument("--parts", metavar="LANE")
    mode.add_argument("--library-features", action="store_true")
    mode.add_argument("--library-env", action="store_true")
    mode.add_argument("--programs", action="store_true")
    mode.add_argument("--upstream", action="store_true")
    mode.add_argument("--held", nargs="+", metavar="LOG_THEN_TARGET")
    mode.add_argument("--filtered", nargs="+", metavar="LOG_THEN_FILTER")
    mode.add_argument("--executables", type=Path, metavar="FILE")
    ap.add_argument("--shard", metavar="K/N")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.shard is not None and args.parts is None:
        ap.error("--shard takes --parts")
    try:
        if args.units is not None:
            resolver = Resolver()
            lines = [unit_line(unit, resolver.cargo_args(unit), resolver.unit_env(unit))
                     for unit in units_of(args.units)]
            print("\n".join(lines))
        elif args.crates is not None:
            print("\n".join(crates_of(args.crates)))
        elif args.parts is not None:
            parts = parts_of(args.parts)
            print("\n".join(parts if args.shard is None else shard_of(parts, args.shard)))
        elif args.library_features:
            print(library_features(Resolver().profile()))
        elif args.library_env:
            print("\n".join(Resolver().profile_env()))
        elif args.programs:
            print("\n".join(f"{source}|{what}" for source, what in PROGRAMS))
        elif args.upstream:
            print("\n".join(upstream_args()))
        elif args.held is not None:
            judge_run(args.held, held_findings, "--held", "test target")
        elif args.filtered is not None:
            judge_run(args.filtered, filtered_findings, "--filtered", "filter")
        else:
            found = parse_executables(args.executables.read_text(encoding="utf-8", errors="replace"))
            if not found:
                raise Refused(f"{args.executables} names no test executable")
            print("\n".join(found))
    except (Refused, OSError) as error:
        print(f"  verify-plan FAIL: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
