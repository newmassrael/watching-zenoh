#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4954 (no register item) -- what a landing changes is compiled before main takes it, and the widest build after it.

The citation is the round that first compiled build shapes as units of a set (`scripts/lib/preflight_shapes.py`), whose
runner these run by.

## What is compiled before a landing

Only what compiles enters main (owner, 2026-12-26). Of a candidate `BASE`..`TIP` the set `land-compiles` asks for:

- the library that ships (`LIBRARY`, `ships_of`), where a file of a package it compiles moved, or what every package is built
  by, or the features it ships with: its builds are those of the session core, the engine and the C interface over it, with the
  features of each profile a package for a host is built from (`SHIPPED`), the library with threads and the one without. Its
  default build turns on none of the packages' own doors: on 2026-12-27 a function of one of them that did not compile entered
  main, and a constant under three of them was on its way there;
- each package that changed and that no build asked for compiles, in the fewest builds that compile them all (`cover`): one that
  uses another compiles it too. The programs of a package are compiled by its own build alone, so one that has any and
  changed is asked for by itself;
- the library of the session core with every feature on (`FULL`, `full_of`), where what that build compiles moved. The library
  that ships turns on half of them, so what two others make together, a type past the size it is held to among it, is
  compiled by no build above: on 2026-12-26 such an assertion entered main;
- the same library with every feature but those that raise a bound its assertions hold a type to (`LESS`, `less_of`), where it is
  asked for with every one. A bound that grows with a feature is widest where all of them are on, so what a build without that
  feature holds past its own is not said there: on 2026-12-27 the state of a send place was, in every such build that held the rest;
- the engine under the C interface by its own default features (`BESIDE`), where a file of that package changed and nothing the session
  core is made of did. The library that ships compiles it with more features on, so what stands unused without them passes there: on
  2026-12-28 a variant that only a session which listens is given back did. Where the core changed too the build costs twice that, and
  all of them would take the day of these builds past the 240 core-minutes the owner gives it, so those are read after the landing;
- the library of the engine that leaves with its unit tests (`TESTED`, `tested_of`), where a file of that package changed. Its default build
  leaves off what stands under `cfg(test)`: on 2026-12-28 two items, each compiling by itself, had between them deleted the callers of a
  function only its tests used, and no test of the package was built until a third took it out. What another package's change breaks
  in those tests is read after the landing;
- the DLL of the library that ships, linked for Windows in each width (`WINDOWS_LINK`, `links_of`), where a file of the table
  `WINDOWS_FILES` moved. A build here is `cargo check`, which links nothing, and compiles nothing that stands for Windows alone. The
  packager links it as a package's (`--dll-check-shipped`), on this host; the other profiles, and the arms of a switch, are Layer C1pd's
  after the landing;
- the core on a board, in the few builds that stand for the images of them (`BOARDS`, `boards_of`), each where what it compiles
  moved: the cooperative runtime with a session and an allocator, and the session core as the image of the pico C ABI is built with
  it, for the target with no compare-and-swap, the image that links no allocator for the one its machine runs, and the engine
  with its groups alone, whose state is held to a size that only a 32-bit board's build asserts. Every build
  above is the host's, which has the standard library and every atomic: on 2026-12-29 a landing took that for granted in the
  session core, and it was read two days later, when the boards' layers were run by hand. The first three cost some 60 core-seconds
  of a landing that moved the core (2026-12-31), and the last 18 to 31, or 7 of one that moved the engine alone (2027-01-01). The other targets, the kernels' own C and what runs in an emulator are Layers G's and
  Q's;
- the package that reads each case of what another says (`READER`), where that other changed: a case more is no error in the
  package that has it, and one in the package that must answer it, which did not change and is asked for by nothing above.

An item is also judged alone before it joins a batch, and that pass by itself lands nothing: bx says so in `JUDGING_ENV` (its
RFC 0024, 4.7f and 4.7m). Nothing is asked for there: what lands is compiled in the batch that lands it, and where one of these
builds fails in a batch, bx asks that one, by name, of each item. Any other word, or none, asks for all of it.

Any other build is `cargo check -p <package>`: the library and the programs of the package with its default features. No other test
is compiled, no lint is asked and nothing is run: those, and every other form, are `postsubmit-forms`'s after the landing. So
is a package that did not change and uses one that did, where no build asked for compiles it.

## What is compiled after it

The engine under the C interface is built with its own default features and with few (`LEAN`, `lean_of`), first of a turn and at
every one since what it is made of moved. The library that ships turns on features of the engine that its default leaves off, a
session that listens and one of a group among them, so an import that stands under one of those is there in that build and gone in
the engine's own; and no build before a landing leaves off what the default holds, nor, where the core changed, is the default one. Two landings of 2026-12-27 broke the one and two the
other. Asked for before each landing the two would take some 100 core-minutes of a day beside its other builds.

A default build turns off most of what the C interface can do, and so do most of the forms an author builds, so a line two
features hold together was compiled by nobody until the forms after the landing came to it: on 2026-12-26 a program's
library in such a form had not compiled for hours, and no set had said so. So the interface is also built with every
feature a host holds at once (`WIDE`, `wide_of`), once what it is made of moved, no more often than
`postsubmit_forms.WIDE_SECS`: the landings between two answers are answered together.

So is the library of the engine under that interface, twice and no more often either (`ENGINE`, `engine_of`): with its unit
tests, and as one thread steps it. Its default features take no link in and run several threads, so neither the tests of a
session that listens nor what one thread's sends do is compiled before a landing: on 2026-12-26 one landing broke each. A build
of every feature is no third way to say it, since a feature that is on takes away what stands where it is off. Asked for
before each landing they would take some 440 core-minutes of a day by themselves (183 core-seconds for the two, of 80 candidates
that changed the engine and 64 of their items judged alone in the day to 2026-12-27), past the 240 all the builds a landing waits
for are given, so none waits for them.

And so is the library of the session core with every feature off (`BARE`, `bare_of`), at every turn since what it is made of
moved. An item whose uses each stand under a feature, and which stands under none, is used by nobody there and is an
error, and the packages that ask the core for little of it do not compile. No build with its uses on says so, the one
before the landing among them; a landing waits for that one and not for this, since what this finds is seldom more than
an item left over.

## What is compiled of a branch other branches were merged into

What lands is asked for above; what is merged into a branch that lands later was asked for by nobody: most of the compile reds of
the release cut on 2026-12-30 came in with such merges. `--beyond` asks for those of a range by hand, by the same rules and in the
same set, and then for the forms after them: each time the one that holds the most conditions of the change that no build asked for
so far holds (`leg_forms.forms`, `Report.beyond`), a greedy cover, as far as the day's limit goes (`DAY_SECS`). So a change is
compiled where its own cfgs say it may break and not in one more form of a list. Those of a landing are not asked for: how long
reading them holds one was not measured, and the record says it.

It waits, says which failed with its place, and keeps a line a build in `RECORD` of the clone: whether the order puts first what
breaks is read there. The builds named by hand above (`FULL`, `LESS`, `BESIDE`, `TESTED`, `READER`) go once it shows the order finds
what they do.

## Who asks

- Pre-push gate 1p, the hook's last, on the integrator's clone: it waits for every build, so a candidate one of whose builds failed is
  returned and one whose builds were not measured holds the queue.
- `[land.ahead]` of bx.toml, the same command word for word (`push_verdict_gate.py`): the integrator starts it beside the derive
  and the hook (bx RFC 0024, 4.5j and 4.5k), so the gate finds the builds done or on their way. It passes nothing by itself.
- `[land] after`, once the candidate is on main (`postsubmit_forms.py --plan-compiles`), for the widest build, the barest, those of the engine and what stands red.

Each prints the same unit with the same inputs, so a build one of them ran is not run by the other where bx kept it.

## The plan reads no build

It is made while a landing goes on, so it reads the packages' trees and the lock and runs no build script: a package's files
are those below its directory and its generated ones (`GENERATED`), its tests, benches and examples aside, and four files
every package is built by (`EVERY`). That holds more than a build opens and never less, so a package is asked for that need not
be, and none is left out for a file of its own.

    python3 -I scripts/lib/land_compiles.py --ahead BASE TIP
    python3 -I scripts/lib/land_compiles.py --ahead BASE TIP --beyond
    python3 -I scripts/lib/land_compiles.py --given UNIT...
    python3 -I scripts/lib/land_compiles.py --selftest

Exit: 0 nothing to ask, or every unit passed; 1 a unit failed; 2 usage, or what to ask could not be read; else as bx ends. With
`--beyond` a build that was not measured is 2 where none failed.
"""

from __future__ import annotations

import argparse
import contextlib
import dataclasses
import fnmatch
import hashlib
import io
import json
import os
import platform
import sys
import time
from pathlib import Path
from typing import Callable, Iterable, Mapping, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import land_preflight as preflight  # noqa: E402
import lane_graph  # noqa: E402
import leg_forms  # noqa: E402
import row_table  # noqa: E402
import tool_memory  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402
from git_tree import FIXTURE_COMMIT_ENV, Fixture, GitError, GitTree, git  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
EXIT_OK, EXIT_USAGE = 0, 2
#: The set of checks, as bx.toml names it.
SET = "land-compiles"
#: The workspace whose packages are asked for: the repository's own. Those of the others build an upstream or an image.
SPACE = ""
#: The package of the library that ships, whose build compiles the crates of the C interface down to the session core.
LIBRARY = "wz-capi-pico-lib"
#: The set of `row_table.LANE_FORMS_DERIVED` whose forms are the features it ships with, by the profile of each package, as its C
#: interface's package names them. A build is called by its profile.
SHIPPED = "pico-shipped"
#: What bx says a judgement is of, and its word for one whose pass by itself lands nothing (`ahead`).
JUDGING_ENV, ALONE = "BX_LAND_JUDGING", "alone"
#: The name under which its manifest depends on that package.
INTERFACE = "abi"
#: The libraries of C that one of its packages compiles for the target, by the `links` name of its manifest. A check links nothing, so
#: cargo is told what their build scripts would say of the link and runs none of them, as the package's own check is
#: (`UNBUILT_LINKS` of pico_windows_package.py, which holds that they say no more).
UNBUILT = ("wz_tls_mbedtls",)
#: The package of its C interface and, of the sets of features its manifest declares (`feature-sets`), the one of a host: the
#: most it holds at once there.
WIDE = ("wz-capi-pico", "host")
#: The package whose library is also asked for with every feature on, and what that build is called.
FULL = ("wz-session-core", "all")
#: The package whose library is also asked for with every feature but those named here and what turns one of them on, and what that build is
#: called. `link-loss-detail` widens what a send place counts of a lost batch and, by as much, the size its state is held to.
LESS = ("wz-session-core", "less-detail", ("link-loss-detail",))
#: A package that says what it found by a case of an enum, and the one whose program answers each case in words.
READER = ("wz-capture", "wz-analyze")
#: The package asked for by its default build though the library that ships compiles it, where what the package of `FULL` is made of did not
#: change.
BESIDE = "wz-capi-coop"
#: The package whose library is also asked for with its unit tests, by its default features, and what that build is called. A unit keeps
#: the words of `cargo check`, so no test is linked or run.
TESTED = ("wz-runtime-tokio", "tests")
#: The package whose library is asked for after the landing with every feature off, and what that build is called.
BARE = ("wz-session-core", "bare")
#: The package of the engine whose library is also asked for after the landing in the builds named here: each with every feature but those it leaves
#: out and what turns one of them on, and cargo's words for its targets. `link-pipeline` makes the links of the allocator, so
#: the rows a session's own memory lends them, and their tests, stand where it is off; `face-send-places` parts the sends of the
#: faces as threads do.
ENGINE = ("wz-capi-coop", (("tests", ("link-pipeline",), ("--lib", "--profile", "test")),
                           ("one-thread", ("threads", "face-send-places"), ("--lib",))))
#: The package of the engine asked for after the landing with its default features, the features its library is also asked for with
#: alone, and what that build is called: one thread, which declares nothing and counts its transports.
LEAN = ("wz-capi-coop", "lean", ("std", "transport-stats"))
#: The table of the files that can break the link of the library's DLL for Windows, and the option of the packager that links it here
#: for a width, with those widths. The links of one machine build in one target directory, whose name keeps two of them apart.
WINDOWS_FILES = "scripts/lib/windows_link.toml"
WINDOWS_LINK, WIDTHS = "--dll-check-shipped", ("x64", "x86")
LINK_TARGET = "target-of-pico-dll-check"
#: The directory below which a package's generated sources are, in one of its name.
GENERATED = "out"
#: The files every package of the workspace is built by.
EVERY = (".cargo/config.toml", "Cargo.toml", "deploy/wz-config.toml", "rust-toolchain.toml")
#: The directories of a package its library and programs are not made of.
ASIDE = frozenset({"tests", "benches", "examples"})
#: The cores a build is given (`parallelism` of its plan line). bx gives a unit whose line says none one core, whatever its machine has
#: free: cargo then compiles one crate at a time. The build of `wz-ap-demo`, 135 crates with nothing compiled before, is 61
#: processor seconds; at three cores it took 38 and never held more than 2.4 of them. The session core's own compile, one process,
#: is 19 of those, so more cores give nothing.
CORES = 3
#: The seconds, each form on the one core bx gives a unit that says none, that the forms past a range's own builds may take of a day.
DAY_SECS = 30 * 60
#: What a form is taken to cost while none of its package is in the record; after that, the most one of its package took.
UNMEASURED_SECS = 300
#: The record of what was asked past a landing's builds, below the clone's common git directory: a JSON object a line.
RECORD = "wz-land-compiles/beyond.jsonl"
#: The set and the command that prints the units it is given, as `leg_forms.bx_run` takes them.
DOOR = (SET, "scripts/lib/land_compiles.py", "--given")
#: What the units build for.
HOST = f"{platform.machine()}-unknown-linux-gnu"


def digest(value: object) -> str:
    return hashlib.sha256(json.dumps(value, separators=(",", ":")).encode()).hexdigest()


def workspace(tree, space: str = SPACE) -> lane_graph.Workspace:
    spaces = lane_graph.workspaces(tree)
    if space not in spaces:
        raise ValueError(f"the workspace of {space} is not read" if space else "the repository's own workspace is not read")
    return spaces[space]


def own(tree, ws: lane_graph.Workspace) -> dict[str, str]:
    """By package, the digest of the files of its own that its library and its programs are made of, or more; "" for a package
    of a registry."""
    at: dict[str, set[str]] = {}
    for key, package in ws.packages.items():
        for d in package.dirs:
            at.setdefault(d, set()).add(key)
            at.setdefault(f"{GENERATED}/{package.name}", set()).add(key)
        for link in package.gitlinks:
            at.setdefault(link, set()).add(key)
    held: dict[str, list[tuple[str, str]]] = {}
    for path, entry in tree.entries.items():
        if path.endswith(".md"):
            continue
        parts = path.split("/")
        top = next((n for n in range(len(parts), 0, -1) if "/".join(parts[:n]) in at), None)
        if top is None or (top < len(parts) and parts[top] in ASIDE):
            continue
        for key in at["/".join(parts[:top])]:
            held.setdefault(key, []).append((path, entry.oid))
    return {key: digest(sorted(held[key])) if key in held else "" for key in ws.packages}


class Board(NamedTuple):
    """A build for a board."""
    #: Its workspace, and the package of it that is built.
    space: str
    package: str
    target: str
    #: The set and the form of the lane forms' tables (`row_table.FORMS_TABLES`) that hold its features; None for the default ones.
    row: tuple[str, str] | None = None
    #: Whether those stand beside the package's default ones.
    default: bool = True
    #: Cargo's words that say what of the package is compiled, and how.
    words: tuple[str, ...] = ()


#: The builds for a board a landing waits for. The first two are for the target that has least: no compare-and-swap. The third links
#: no allocator, which no package of the repository's own workspace says by itself. The last is the one whose engine asserts what a
#: group's state takes of a board.
BOARDS = (Board(SPACE, "wz-runtime-coop", "thumbv6m-none-eabi", ("coop-unicast-image", "alloc")),
          Board(SPACE, "wz-session-core", "thumbv6m-none-eabi", ("image-session-core", "zephyr-capi-pico"), default=False),
          Board("deploy/mcu-noheap-probe", "mcu-noheap-probe", "thumbv7m-none-eabi", words=("--release", "--bin", "mcu-noheap-probe")),
          Board(SPACE, "wz-capi-coop", "thumbv7em-none-eabihf", ("coop-group-image", "thumbv7em-none-eabihf"), default=False))


class Made(NamedTuple):
    """What a tree makes the workspace's packages of."""
    #: By package, the digest of the files of its own.
    files: dict[str, str]
    #: By member, the digest of all its build is made of: the files of those packages, what the lock says of them, and the
    #: files `EVERY` package is built by.
    whole: dict[str, str]
    #: The same of the build of its tests, which takes in the packages only those use.
    tested: dict[str, str]


def made_of(tree, space: str = SPACE) -> Made:
    ws = workspace(tree, space)
    files = own(tree, ws)
    every = [(path, tree.entries[path].oid) for path in EVERY if path in tree.entries]

    def digested(key: str, *more: str) -> str:
        """Of the build of `key` with the packages `more` beside it."""
        seen: set[str] = set()
        left = [key, *more]
        while left:
            k = left.pop()
            if k not in seen:
                seen.add(k)
                left.extend(ws.edges[k] - ws.dev_only.get(k, frozenset()))
        return digest([every, sorted((k, ws.packages[k].checksum, files[k]) for k in seen)])

    members = [key for key, package in ws.packages.items() if package.member]
    return Made(files, {key: digested(key) for key in members},
                {key: digested(key, *ws.dev_only.get(key, ())) for key in members})


def forms_of(tree, ws: lane_graph.Workspace) -> dict[str, leg_forms.Form]:
    """The plain build of every package of the workspace the host builds, by package."""
    images = leg_forms.unbuilt(tree, {SPACE: ws}, HOST)
    return {key: leg_forms.Form(SPACE, key, p.name, (), lint=False, plain=True)
            for key, p in ws.packages.items() if p.member and len(p.dirs) == 1 and p.dirs[0] not in images}


def compiled(tree, ws: lane_graph.Workspace, form: leg_forms.Form) -> frozenset[str]:
    """The packages the build `form` compiles."""
    return frozenset(lane_graph.feature_closure(tree, ws, {form.key: form.ask()}))


def has_programs(tree, package: lane_graph.Package) -> bool:
    """Whether the package makes a program, or lays one out: a build of another package compiles none of it."""
    return any(path == f"{d}/src/main.rs" or path.startswith(f"{d}/src/bin/") for d in package.dirs for path in tree.under(d)) \
        or any("[[bin]]" in (tree.text(f"{d}/Cargo.toml") or "") for d in package.dirs)


def cover(left: Iterable[str], builds: Callable[[str], frozenset[str]]) -> dict[str, frozenset[str]]:
    """The fewest of the packages of `left` found whose `builds` hold them all, each with those it is asked for."""
    rest, out = set(left), {}
    held = {key: builds(key) & rest | {key} for key in rest}
    while rest:
        most = min(rest, key=lambda key: (-len(held[key] & rest), key))
        out[most] = held[most] & rest
        rest -= out[most]
    return out


class Asked(NamedTuple):
    """What a range asks for: the packages that changed, and the plain builds asked for, by package, with those of the packages
    that changed, or that read one that did (`READER`), each is asked for."""
    changed: set[str]
    builds: dict[str, frozenset[str]]
    forms: dict[str, leg_forms.Form]
    made: Made
    tree: GitTree
    #: the builds of `LIBRARY`: its default one and those that ship, of which `forms` holds the first of those the range is asked by
    library: list[leg_forms.Form]
    #: the build of `WIDE`, asked for whatever the range changed
    wide: leg_forms.Form
    #: that of `BARE`, which no range asks for either
    bare: leg_forms.Form
    #: the builds of `FULL` and of `LESS`, and whether the range asks for them
    full: leg_forms.Form
    less: leg_forms.Form
    filled: bool
    #: the build of `TESTED`, which the range asks for where it changed that package
    tested: leg_forms.Form
    #: those of `ENGINE`, which no range asks for either
    engine: list[leg_forms.Form]
    #: the plain build of the package of `LEAN` and that of its few features, which no range asks for either
    first: list[leg_forms.Form]
    #: the links of the DLL for Windows (`links_of`), and whether the range asks for them
    links: list[leg_forms.Form]
    linked: bool
    #: the builds of `BOARDS`, those of them the range asks for, and what those of a workspace of their own are made of, by workspace
    boards: list[leg_forms.Form]
    boarded: list[leg_forms.Form]
    apart: dict[str, Made]

    def asked(self) -> list[leg_forms.Form]:
        """The builds asked for."""
        ships = self.library[1:]
        return [*(form for key in self.builds for form in (ships if self.forms[key] in ships else [self.forms[key]])), *([self.full, self.less] if self.filled else []),
                *([self.tested] if self.tested.key in self.changed else []), *self.boarded, *(self.links if self.linked else [])]

    def names(self) -> list[str]:
        return [form.unit_id() for form in self.asked()]

    def every(self) -> dict[str, leg_forms.Form]:
        """The builds of the tree the set can ask for, by unit."""
        return {form.unit_id(): form for form in (*self.forms.values(), *self.library, self.wide, self.bare, self.full, self.less, self.tested, *self.engine, *self.first, *self.boards, *self.links)}

    def stamp(self, form: leg_forms.Form) -> str:
        """What the build is made of."""
        if form.run:
            return digest([self.made.whole[form.key], *windows_files(self.tree)])
        made = self.apart.get(form.root, self.made)
        return (made.tested if form.ask().dev else made.whole)[form.key]

    def line(self, form: leg_forms.Form) -> dict:
        """The line of a bx plan that asks for a build. Its pass is kept: it is of what the unit names."""
        return {**leg_forms.unit(form, self.tree), "cache": True, "stamp": self.stamp(form), "parallelism": CORES,
                **({"exclusive": [LINK_TARGET]} if form.run else {})}


def wide_of(tree, forms: dict[str, leg_forms.Form]) -> leg_forms.Form:
    """The build of `WIDE`: its library with the features of that set. No image is made and no lint asked, as of the others."""
    package, label = WIDE
    keys = [key for key, form in forms.items() if form.package == package]
    planned = leg_forms.planned_forms(tree, lane_graph.workspaces(tree), SPACE, keys, lint=False)
    for form in planned.get(keys[0], ()) if keys else ():
        if form.label == label:
            words = tuple(word for word in form.words if word != "--all-targets")
            return dataclasses.replace(form, words=("--lib", *words), plain=True)
    raise ValueError(f"no package {package} of the host declares the set of features `{label}`")


def of_package(forms: dict[str, leg_forms.Form], package: str) -> leg_forms.Form:
    """The plain build of the package named."""
    for form in forms.values():
        if form.package == package:
            return form
    raise ValueError(f"no package of the host is named {package}")


def shipped_features(tree) -> dict[str, tuple[str, ...]]:
    """The features the library ships with, by profile; none in a tree whose table does not hold them."""
    text = tree.text(row_table.LANE_FORMS_DERIVED)
    if text is None:
        return {}
    try:
        return {profile: tuple(features.split(",")) for profile, features in row_table.forms(row_table.parse(text), SHIPPED)}
    except row_table.Malformed:
        return {}


def ships_of(tree, forms: dict[str, leg_forms.Form]) -> list[leg_forms.Form]:
    """The builds of `LIBRARY` a landing waits for."""
    form = of_package(forms, LIBRARY)
    held = {profile: tuple(f"{INTERFACE}/{name}" for name in names) for profile, names in shipped_features(tree).items()}
    if not held:
        raise ValueError(f"{row_table.LANE_FORMS_DERIVED} does not say the features {LIBRARY} ships with (`forms {SHIPPED}`)")
    unbuilt = [word for links in UNBUILT for word in ("--config", f"target.{HOST}.{links}.rustc-link-lib=[]")]
    return [dataclasses.replace(form, tokens=("-default", *names), label=profile,
                                words=("--no-default-features", f"--features={','.join(names)}", *unbuilt)) for profile, names in held.items()]


def windows_files(tree, *others) -> list[list[tuple[str, str]]]:
    """Of `tree` and each of `others`, the files the table of `tree` says can break the DLL's link for Windows (`WINDOWS_FILES`), each with
    its digest. ValueError for a table that is not read, or a pattern of no file of `tree`: a file renamed away from it would be asked
    for no more, and nobody told."""
    doc = read_decl_toml(tree.text(WINDOWS_FILES) or "")
    groups = doc.get("files")
    if set(doc) != {"files"} or not isinstance(groups, dict) or not groups or not all(
            isinstance(held, list) and held and all(isinstance(p, str) for p in held) for held in groups.values()):
        raise ValueError(f"{WINDOWS_FILES} is not a table of files by their groups")
    patterns = [p for held in groups.values() for p in held]

    def held_by(of, pattern: str) -> set[tuple[str, str]]:
        return {(path, entry.oid) for path, entry in of.entries.items()
                if fnmatch.fnmatchcase(path, pattern) and not ASIDE.intersection(path.split("/"))}

    for pattern in patterns:
        if not held_by(tree, pattern):
            raise ValueError(f"{WINDOWS_FILES}: no file is `{pattern}`")
    return [sorted(set().union(*(held_by(of, pattern) for pattern in patterns))) for of in (tree, *others)]


def links_of(tree, forms: dict[str, leg_forms.Form]) -> list[leg_forms.Form]:
    """The links of the DLL for Windows, one a width; none in a tree whose packager makes none so."""
    if WINDOWS_LINK not in (tree.text(leg_forms.SHIPPED_PROGRAM) or ""):
        return []
    return [dataclasses.replace(of_package(forms, LIBRARY), label=f"windows-{width}",
                                run=("python3", leg_forms.SHIPPED_PROGRAM, WINDOWS_LINK, width)) for width in WIDTHS]


def features_of_board(tree, board: Board) -> str | None:
    """The features the row of `board` holds in `tree`, "" for a board of none; None where no table there has the row."""
    if board.row is None:
        return ""
    try:
        return row_table.form([row_table.parse(text) for path in row_table.FORMS_TABLES for text in (tree.text(path),) if text is not None], *board.row)
    except row_table.Malformed:
        return None


def boards_of(tree) -> list[leg_forms.Form]:
    """The builds of `BOARDS`."""
    out = []
    for board in BOARDS:
        keys = workspace(tree, board.space).find(board.package)
        held = features_of_board(tree, board)
        if len(keys) != 1:
            raise ValueError(f"{len(keys)} packages of {board.space or 'the repository'} are named {board.package}, which is built for {board.target}")
        if held is None:
            raise ValueError(f"no table says the features {board.package} is built with for {board.target} (`forms {' '.join(board.row or ())}`)")
        out.append(leg_forms.Form(
            board.space, keys[0], board.package, (*(() if board.default else ("-default",)), *(held.split(",") if held else ())), lint=False, plain=True,
            label=board.target, words=(*board.words, "--target", board.target, *(() if board.default else ("--no-default-features",)),
                                       *((f"--features={held}",) if held else ()))))
    return out


def bare_of(forms: dict[str, leg_forms.Form]) -> leg_forms.Form:
    """The build of `BARE`."""
    package, label = BARE
    return dataclasses.replace(of_package(forms, package), tokens=("-default",), label=label, words=("--lib", "--no-default-features"))


def full_of(tree, ws: lane_graph.Workspace, forms: dict[str, leg_forms.Form]) -> leg_forms.Form:
    """The build of `FULL`. Its features are read from the manifest, since what they make it compile is what asks for it."""
    package, label = FULL
    form = of_package(forms, package)
    return dataclasses.replace(form, tokens=tuple(sorted(features_of(tree, ws, form))), label=label, words=("--lib", "--all-features"))


def features_of(tree, ws: lane_graph.Workspace, form: leg_forms.Form) -> dict[str, tuple[str, ...]]:
    """The features the manifest of the form's package names, each with what it turns on."""
    manifest = f"{ws.packages[form.key].dirs[0]}/Cargo.toml"
    model = lane_graph.feature_model(tree.text(manifest) or "", tree.text("Cargo.toml") or "")
    if model is None:
        raise ValueError(f"{manifest} is not read, so which features the package has is not known")
    return model.features


def of_features(form: leg_forms.Form, label: str, held: Iterable[str], words: Iterable[str] = ("--lib",)) -> leg_forms.Form:
    """The build of the form's package with the features `held` and no other, for the targets cargo's `words` name."""
    held = tuple(sorted(held))
    return dataclasses.replace(form, tokens=("-default", *held), label=label,
                               words=(*words, "--no-default-features", f"--features={','.join(held)}"))


def without(form: leg_forms.Form, features: dict[str, tuple[str, ...]], label: str, left_out: Iterable[str],
            words: Iterable[str] = ("--lib",)) -> leg_forms.Form:
    """The build of the form's package with every one of its `features` but those `left_out` and what turns one of them on."""
    off, before = set(left_out), 0
    if not off <= set(features):
        raise ValueError(f"{form.package} has no feature {', '.join(sorted(off - set(features)))}, which its build `{label}` leaves out")
    while len(off) > before:
        before = len(off)
        off |= {name for name, on in features.items() if off.intersection(on)}
    # The default set turns some of them on, so it is named by what it holds and not taken.
    return of_features(form, label, set(features) - off - {"default"}, words)


def less_of(tree, ws: lane_graph.Workspace, forms: dict[str, leg_forms.Form]) -> leg_forms.Form:
    """The build of `LESS`."""
    package, label, left_out = LESS
    form = of_package(forms, package)
    return without(form, features_of(tree, ws, form), label, left_out)


def tested_of(forms: dict[str, leg_forms.Form]) -> leg_forms.Form:
    """The build of `TESTED`."""
    package, label = TESTED
    return dataclasses.replace(of_package(forms, package), label=label, words=("--lib", "--profile", "test"))


def engine_of(tree, ws: lane_graph.Workspace, forms: dict[str, leg_forms.Form]) -> list[leg_forms.Form]:
    """The builds of `ENGINE`. Their features are read from the manifest, so one it gains is in both."""
    package, builds = ENGINE
    form = of_package(forms, package)
    features = features_of(tree, ws, form)
    return [without(form, features, label, left_out, words) for label, left_out, words in builds]


def lean_of(tree, ws: lane_graph.Workspace, forms: dict[str, leg_forms.Form]) -> list[leg_forms.Form]:
    """The plain build of the package of `LEAN`, and that of the features named there."""
    package, label, held = LEAN
    form = of_package(forms, package)
    features = features_of(tree, ws, form)
    if not set(held) <= set(features):
        raise ValueError(f"{package} has no feature {', '.join(sorted(set(held) - set(features)))}, which its build `{label}` holds")
    return [form, of_features(form, label, held)]


def asked_of(root: Path, base: str, tip: str) -> Asked:
    """What the range `base`..`tip` asks for; no build where no `base` is named, since nothing says then what changed."""
    tree = GitTree(root, tip)
    ws = workspace(tree)
    now, forms = made_of(tree), forms_of(tree, ws)
    ships = ships_of(tree, forms)
    library = ships[0].key
    of_library = [forms[library], *ships]
    forms[library] = ships[0]
    full, filled = full_of(tree, ws, forms), False
    links, linked = links_of(tree, forms), False
    boards, boarded = boards_of(tree), []
    apart = {form.root: made_of(tree, form.root) for form in boards if form.root != SPACE}
    told, reader = (of_package(forms, package).key for package in READER)
    changed: set[str] = set()
    builds: dict[str, frozenset[str]] = {}
    if base:
        old = GitTree(root, base)
        was, before = made_of(old), lane_graph.workspaces(old)

        def moved_in(space: str, files: dict[str, str], had: dict[str, str]) -> set[str]:
            """The packages of the workspace whose files, or what its lock says of them, are others than `old`'s."""
            here, there = workspace(tree, space).packages, before[space].packages if space in before else {}
            return {key for key in here if files[key] != had.get(key)
                    or here[key].checksum != (there[key].checksum if key in there else None)}

        changed = {key for key in forms if now.files[key] != was.files.get(key)}
        shipped = frozenset().union(*(compiled(tree, ws, form) for form in ships))
        moved = moved_in(SPACE, now.files, was.files)
        every = any(tree.entries.get(path) != old.entries.get(path) for path in EVERY)
        if every or moved & shipped or shipped_features(old) != shipped_features(tree):
            builds[library] = frozenset(changed & shipped)
        filled = every or bool(moved & compiled(tree, ws, full))
        moved_by = {SPACE: moved, **{space: moved_in(space, made.files, made_of(old, space).files if space in before else {})
                                     for space, made in apart.items()}}
        boarded = [form for board, form in zip(BOARDS, boards) if every or features_of_board(old, board) != features_of_board(tree, board)
                   or moved_by[form.root] & compiled(tree, workspace(tree, form.root), form)]
        if links:
            here, there = windows_files(tree, old)
            linked = here != there
        left = {key for key in changed if key not in builds
                and (library not in builds or key not in shipped or has_programs(tree, ws.packages[key]))}
        if told in changed:
            left.add(reader)
        own_build = {key for key in left if has_programs(tree, ws.packages[key])}
        builds.update(cover(left, lambda key: compiled(tree, ws, forms[key]) - own_build))
        beside = of_package(forms, BESIDE).key
        if beside in changed and not filled:
            builds.setdefault(beside, frozenset({beside}))
    return Asked(changed, builds, forms, now, tree, of_library, wide_of(tree, forms), bare_of(forms), full, less_of(tree, ws, forms), filled, tested_of(forms),
                 engine_of(tree, ws, forms), lean_of(tree, ws, forms), links, linked, boards, boarded, apart)


def ahead(root: Path, base: str, tip: str, find: Callable[[], object] = preflight.find_bx,
          start: Callable[[str, list[str]], object] = os.execv, env: Mapping[str, str] = os.environ) -> int:
    """Asks for the units of `base`..`tip` in place of this process, or nothing where there is none: a set asked for nothing would
    take a place of the queue's to say so."""
    if env.get(JUDGING_ENV) == ALONE:
        print(f"{SET}: an item judged alone, whose pass lands nothing, is asked for no build; the batch that lands it is", flush=True)
        return EXIT_OK
    asked = asked_of(root, base, tip)
    units = [asked.line(form) for form in asked.asked()]
    print(f"{SET}: {said(asked)}", flush=True)
    if not units:
        return EXIT_OK
    bx = find()
    if bx is None:
        print(f"{SET}: no bx on PATH or at ~/.local/bin", file=sys.stderr)
        return EXIT_USAGE
    argv = [str(bx), "--checks", SET, "--", "python3", "-I", "scripts/lib/land_compiles.py", "--given", *leg_forms.unit_words(units)]
    start(argv[0], argv)
    raise OSError(f"{argv[0]} did not start")


def record_of(path: Path) -> list[dict]:
    """The lines of the record; none where there is no record. One that is no line of it is an error: the day's cost is read from it."""
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()] if path.is_file() else []


def within(order: Iterable[tuple[leg_forms.Form, int]], record: list[dict], now: float
           ) -> tuple[list[tuple[int, leg_forms.Form, int]], list[tuple[int, leg_forms.Form, int]]]:
    """Of the forms in order, those the day's limit has room for at `now` and those it has not, each with its place from 1."""
    past = [row for row in record if row["place"].startswith("beyond ")]
    left = DAY_SECS - sum(row["secs"] or 0 for row in past if row["at"] > now - 24 * 3600)
    dearest: dict[str, float] = {}
    for row in past:
        package = package_of(row["unit"])
        dearest[package] = max(dearest.get(package, 0), row["secs"] or 0)
    taken, over = [], []
    for place, (form, holds) in enumerate(order, 1):
        cost = dearest.get(form.package) or UNMEASURED_SECS
        (taken if cost <= left else over).append((place, form, holds))
        left -= cost if cost <= left else 0
    return taken, over


def order_of(root: Path, base: str, tip: str, made: list[leg_forms.Form]) -> list[tuple[leg_forms.Form, int]]:
    """The forms of the range after the builds `made`."""
    new, old, changed = leg_forms.of_range(root, f"{base}..{tip}")
    return leg_forms.forms(new, old, changed, new.text(row_table.LEGS_TABLE) or "", made).beyond


def beyond(root: Path, base: str, tip: str, run: Callable[..., leg_forms.Ran] = leg_forms.bx_run,
           order: Callable[..., list[tuple[leg_forms.Form, int]]] = order_of, clock: Callable[[], float] = time.time) -> int:
    """Asks for the builds of `base`..`tip` and for the forms after them that the day has room for, waits for them, says which
    failed and keeps what each said."""
    began, asked = clock(), asked_of(root, base, tip)
    own = asked.asked()
    # A board's build holds no condition of the host's, so none is taken for compiled by it.
    forms = order(root, base, tip, [form for form in own if form not in asked.boards])
    now = clock()
    path = Path(git(root, "rev-parse", "--path-format=absolute", "--git-common-dir").decode().strip()) / RECORD
    taken, over = within(forms, record_of(path), now)
    chosen = [*(("own", n, form, 0) for n, form in enumerate(own, 1)), *(("beyond", *one) for one in taken)]
    print(f"{SET}: {said(asked)}; then {len(taken)} of the {len(forms)} form(s) that hold what those do not, read in {now - began:.0f} s", flush=True)
    for kind, place, form, holds in chosen:
        print(f"{SET}: {kind} {place}: {form.unit_id()}" + (f", {holds} condition(s) more: {form.command()}" if holds else ""), flush=True)
    for place, form, holds in over:
        print(f"{SET}: not asked, past the day's {DAY_SECS // 60} core-minutes: beyond {place}: {form.unit_id()}, {holds} condition(s): {form.command()}", flush=True)
    if not chosen:
        return EXIT_OK
    units = [asked.line(form) if kind == "own" else leg_forms.unit(form, asked.tree) for kind, _, form, _ in chosen]
    ran = run(root, asked.tree.commit, units, door=DOOR)
    errors = {form.unit_id(): error for _, form, error in leg_forms.failed([(place, form, holds) for _, place, form, holds in chosen], ran)}
    path.parent.mkdir(parents=True, exist_ok=True)
    silent = 0
    with open(path, "a", encoding="utf-8") as kept:
        for kind, place, form, holds in chosen:
            unit = form.unit_id()
            row = ran.results.get(unit, {})
            red = unit in errors
            silent += not red and row.get("exit") != 0
            kept.write(json.dumps({"at": now, "base": base, "tip": asked.tree.commit, "place": f"{kind} {place}", "of": len(forms), "unit": unit,
                                   "conditions": holds, "exit": row.get("exit"), "secs": row.get("secs"), "read_secs": round(now - began, 1),
                                   "error": errors.get(unit, "")}) + "\n")
            if red:
                print(f"{SET}: FAIL {kind} {place} of {len(own if kind == 'own' else forms)}, {unit}: {errors[unit] or 'no error printed'}\n"
                      f"  {form.command()}", file=sys.stderr)
    if errors:
        return 1
    if silent or ran.status != 0:
        print(f"{SET}: {silent} build(s) were not measured (bx ended {ran.status}): the range is not judged", file=sys.stderr)
        return EXIT_USAGE
    print(f"{SET}: the {len(chosen)} build(s) compile at {asked.tree.commit[:12]}")
    return EXIT_OK


def said(asked: Asked) -> str:
    if not asked.asked():
        return "no package of the host changed, nor what the library that ships is built by"
    return (f"{len(asked.changed)} package(s) changed, compiled in {len(asked.asked())} build(s): "
            + ", ".join(asked.names()))


def package_of(unit: str) -> str:
    """The package a unit of the set builds: a name of cargo's holds no dot, and what follows one says which build of it."""
    return unit.partition(":")[2].partition(".")[0]


def met_at(root: Path, landing: str, package: str) -> list[str]:
    """The merges on main, newest first, of the items that changed what `package` is built of after the item last merged at
    `landing` was cut from main: those it was never compiled with before it landed."""
    parents = git(root, "log", "-1", "--first-parent", "--merges", "--format=%P", landing).decode().split()
    if len(parents) < 2:
        return []
    main, item = parents[:2]
    ws = workspace(GitTree(root, landing))
    held = [ws.packages[k] for key in ws.find(package) if ws.packages[key].member for k in lane_graph.closure(ws, [key])]
    places = sorted({d for p in held for d in p.dirs} | {f"{GENERATED}/{p.name}" for p in held if p.dirs})
    if not places:
        return []
    base = git(root, "merge-base", main, item).decode().strip()
    return git(root, "log", "--first-parent", "--merges", "--format=%H", f"{base}..{main}", "--", *places).decode().split()


# -- the selftest -----------------------------------------------------------------------------------


#: The packages of the selftest's tree, each with those it uses.
USES = {"engine": (), "app": ("engine",), LIBRARY: ("engine",), WIDE[0]: ("engine",), "other": (), "tool": ("other",), "meet": ("engine", "other"),
        BARE[0]: ("spare",), "spare": (), ENGINE[0]: ("rows",), "rows": (), "witness": (), READER[0]: (), READER[1]: (READER[0],),
        TESTED[0]: ("other",), BOARDS[0].package: (BARE[0],), "cell": ()}
#: The package of a workspace of its own there, which uses one of the repository's that no other does.
ALONE = BOARDS[2]
#: Those only the tests of one use.
TESTED_BY = {ENGINE[0]: ("witness",)}
#: The features the package of `ENGINE` has there beside those of every package: one that turns another on, for each a build leaves out,
#: and those `LEAN` holds.
STEPPED = "threads = []\nteam = ['threads']\nlead = ['team']\nlink-pipeline = []\nface-send-places = []\nstd = []\ntransport-stats = []\n"
#: Those the package of `LESS` has: the one its build leaves out, and one that turns it on.
DETAILED = "link-loss-detail = []\nreport = ['link-loss-detail']\n"
#: What says there which features the library ships with, in two packages: one of its features is on in the first alone, and in no
#: default build.
ROWS = (f'# The forms.\n\n"forms {BOARDS[1].row[0]}" = "the core of the images"\n"forms {" ".join(BOARDS[1].row)}" = "extra"\n'
        f'"forms {SHIPPED}" = "what ships"\n"forms {SHIPPED} package" = "extra,door"\n"forms {SHIPPED} stepped" = "extra"\n')
#: The table a person writes there.
WRITTEN = (f'# The forms.\n\n"forms {BOARDS[3].row[0]}" = "the engine of the images"\n"forms {" ".join(BOARDS[3].row)}" = "extra"\n'
           f'"forms {BOARDS[0].row[0]}" = "the runtime of the images"\n"forms {" ".join(BOARDS[0].row)}" = "extra"\n')
#: The sets of features the package of `WIDE` declares there: its default build holds one of the three of its host's.
SETS = """
[package.metadata.wz-docs]
feature-sets = [
    { name = "host", except = ["board"] },
    { name = "board", except = ["extra"] },
]
"""


def fixture_tree() -> dict[str, str]:
    """A workspace of `USES`."""
    lock = "version = 3\n" + "".join(
        f'\n[[package]]\nname = "{name}"\nversion = "0.1.0"\n' + (f"dependencies = {json.dumps(uses)}\n" if uses else "")
        for name, uses in sorted((name, (*uses, *TESTED_BY.get(name, ()))) for name, uses in USES.items()))
    out = {"Cargo.toml": f"[workspace]\nmembers = {json.dumps(sorted(USES))}\n", "Cargo.lock": lock, "rust-toolchain.toml": "",
           "scripts/lib/shape_runner.py": "", row_table.LANE_FORMS: WRITTEN, row_table.LANE_FORMS_DERIVED: ROWS, "scripts/run-ci.sh": "", ".github/workflows/ci.yml": "jobs: {}\n"}
    for name, uses in USES.items():
        deps = "".join(f'{use} = {{ path = "../{use}" }}\n' for use in uses)
        if name in TESTED_BY:
            deps += "\n[dev-dependencies]\n" + "".join(f'{use} = {{ path = "../{use}" }}\n' for use in TESTED_BY[name])
        if name == LIBRARY:
            deps = f'{INTERFACE} = {{ package = "engine", path = "../engine" }}\n'
        more, sets = {WIDE[0]: ("one = []\ntwo = []\nboard = []\n", SETS), ENGINE[0]: (STEPPED, ""), LESS[0]: (DETAILED, ""),
                      "engine": ("door = []\n", "")}.get(name, ("", ""))
        out[f"{name}/Cargo.toml"] = (f'[package]\nname = "{name}"\nversion = "0.1.0"\n{sets}\n[features]\ndefault = ["extra"]\nextra = []\n'
                                     f"{more}\n[dependencies]\n{deps}")
        out[f"{name}/src/lib.rs"] = f"//! {name}\n"
    at = "../" * len(ALONE.space.split("/"))
    out[f"{ALONE.space}/Cargo.toml"] = (f'[workspace]\n\n[package]\nname = "{ALONE.package}"\nversion = "0.1.0"\n\n'
                                        f'[dependencies]\ncell = {{ path = "{at}cell" }}\n')
    out[f"{ALONE.space}/Cargo.lock"] = (f'version = 3\n\n[[package]]\nname = "cell"\nversion = "0.1.0"\n\n[[package]]\nname = "{ALONE.package}"\n'
                                        'version = "0.1.0"\ndependencies = ["cell"]\n')
    out[f"{ALONE.space}/src/main.rs"] = "//! alone\n"
    return out


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: object, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"land_compiles selftest: {name} FAILED {detail}")
        cases += 1

    with Fixture() as fx:
        root = fx.root
        laid: dict[str, str] = {}

        def made(files: dict[str, str], *parents: str) -> str:
            """A commit of exactly `files` on `parents`."""
            of = fx.commit({**{path: None for path in laid if path not in files}, **files})
            laid.clear()
            laid.update(files)
            return git(root, "commit-tree", *(word for p in parents for word in ("-p", p)), "-m", "Merge", f"{of}^{{tree}}",
                       env=FIXTURE_COMMIT_ENV).decode().strip()

        def met(one: dict[str, str], two: dict[str, str], start: dict[str, str]) -> tuple[str, str, str]:
            """Main at `start`, then with an item that made `one` of it, then with one cut from `start` that made `two`."""
            first = made(start)
            item, late = made({**start, **one}, first), made({**start, **two}, first)
            held = made({**start, **one}, first, item)
            return first, held, made({**start, **one, **two}, held, late)

        def asks(change: dict[str, str], start: dict[str, str] | None = None) -> dict[str, list[str]]:
            """What a landing that made `change` asks for: by package of a build, the changed ones it is asked for."""
            start = start or fixture_tree()
            base = made(start)
            asked = asked_of(root, base, made({**start, **change}, base))
            names = {key: form.package for key, form in asked.forms.items()}
            return {names[key]: sorted(names[k] for k in taken) for key, taken in asked.builds.items()}

        engine, app = {"engine/src/lib.rs": "//! new\n"}, {"app/src/lib.rs": "//! new\n"}
        ships = [f"compile:{LIBRARY}.{profile}" for profile in ("package", "stepped")]
        first, held, tip = met(engine, app, fixture_tree())
        both = asked_of(root, first, tip)
        none_named = asked_of(root, "", tip)
        expect("a range of no base asks for no build", (none_named.builds, none_named.changed) == ({}, set()) and len(none_named.forms) == len(USES))
        expect("nor does one that moved nothing", asked_of(root, tip, tip).builds == {})
        # Red if a change is asked for only where two items met: what its author did not compile then enters main.
        expect("a package that changed is asked for, whoever else landed", asks(app) == {"app": ["app"]}, asks(app))
        expect("the library is where a package it compiles did, and stands for that one", asks(engine) == {LIBRARY: ["engine"]}, asks(engine))
        expect("a range of two landings asks for what both changed", both.names() == [*ships, "compile:app"], both.names())
        # Red if a landing asks for a build of each package it changed, or for none of one no other compiles.
        apart = asks({**app, "tool/src/lib.rs": "//! new\n", "other/src/lib.rs": "//! new\n"})
        expect("one that compiles another that changed stands for it", apart == {"tool": ["other", "tool"], "app": ["app"]}, apart)
        program = asks({**engine, "engine/src/main.rs": "fn main() {}\n"})
        expect("one with a program is asked for though another compiles it", program == {LIBRARY: ["engine"], "engine": ["engine"]}, program)
        named = {**fixture_tree(), "other/Cargo.toml": fixture_tree()["other/Cargo.toml"] + '\n[[bin]]\nname = "o"\npath = "src/o.rs"\n'}
        program = asks({"tool/src/lib.rs": "//! new\n", "other/src/lib.rs": "//! new\n"}, named)
        expect("and with one its manifest names", program == {"tool": ["tool"], "other": ["other"]}, program)
        # Red if a build is taken to compile what its features leave out.
        manifest, lock = f"{LIBRARY}/Cargo.toml", fixture_tree()["Cargo.lock"]
        others, uses = {"other/src/lib.rs": "//! new\n"}, f'name = "{LIBRARY}"\nversion = "0.1.0"\ndependencies = ["engine"'
        for ending, by in ((" }\n", LIBRARY), (", optional = true }\n", "other")):
            more = {**fixture_tree(), manifest: fixture_tree()[manifest] + 'other = { path = "../other"' + ending,
                    "Cargo.lock": lock.replace(uses, uses + ', "other"')}
            got = asks(others, more)
            expect("a package the library compiles only with a feature that is off is asked for by itself, and another is not",
                   got == {by: ["other"]}, got)
        # Red if a landing compiles the library with its default features, where no door of the package's is on, or if the package's
        # library of C is built for it.
        built, stepped_too = (both.every()[name].cargo() for name in ships)
        expect("the library is built with what the table says it ships with",
               built == ["check", "--manifest-path", "Cargo.toml", "-p", LIBRARY, "--no-default-features", "--features=abi/extra,abi/door",
                         "--config", f"target.{HOST}.wz_tls_mbedtls.rustc-link-lib=[]"], built)
        # Red if what one package holds stands for another's: the library without threads leaves out what the other has.
        expect("and once for each package", stepped_too == [word.replace(",abi/door", "") for word in built], stepped_too)
        plain = f"compile:{LIBRARY}"
        expect("the set holds its default build beside that", {name for name in both.every() if package_of(name) == LIBRARY} == {*ships, plain})
        turned = asks({row_table.LANE_FORMS_DERIVED: ROWS.replace("extra,door", "extra")})
        expect("a landing that only turns one of those off or on asks for it", turned == {LIBRARY: []}, turned)
        early = {**fixture_tree(), row_table.LANE_FORMS_DERIVED: "# The forms.\n"}
        expect("so does the one whose main has no such row", asks({row_table.LANE_FORMS_DERIVED: ROWS}, early) == {LIBRARY: []})
        try:
            asks(app, early)
            lost = ""
        except ValueError as err:
            lost = str(err)
        expect("a tree that does not say them is an error, and no smaller build", SHIPPED in lost, lost)
        for name, change in (("tests", {"engine/tests/a.rs": "//! a\n"}), ("examples", {"engine/examples/a.rs": "//! a\n"}),
                             ("pages of words", {"engine/README.md": "a\n"}), ("files of no package", {"docs/a.txt": "a\n"})):
            expect(f"{name} are not what a package is built of", asks(change) == {}, asks(change))
        expect("a module named tests below the sources is", asks({"app/src/tests/a.rs": "//! a\n"}) == {"app": ["app"]})
        expect("so are its generated sources", asks({"out/app/a.rs": "//! a\n"}) == {"app": ["app"]})
        expect("so is its manifest", asks({"app/Cargo.toml": fixture_tree()["app/Cargo.toml"] + "# new\n"}) == {"app": ["app"]})
        pinned = asks({"rust-toolchain.toml": "# new\n"})
        expect("a file every package is built by asks for the library", pinned == {LIBRARY: []}, pinned)

        def named_by(change: dict[str, str], start: dict[str, str] | None = None) -> list[str]:
            """The builds a landing that made `change` asks for."""
            start = start or fixture_tree()
            base = made(start)
            return asked_of(root, base, made({**start, **change}, base)).names()

        # Red if the core is compiled before a landing with the features of the library alone: what two others make together then
        # enters main, or if a landing waits for the build with none of them.
        core, below = {f"{BARE[0]}/src/lib.rs": "//! new\n"}, {"spare/src/lib.rs": "//! new\n"}
        bare, full, less = "compile:wz-session-core.bare", "compile:wz-session-core.all", "compile:wz-session-core.less-detail"
        of_core = [f"compile:{board.package}.{board.target}" for board in BOARDS[:2]]
        alone = f"compile:{ALONE.package}.{ALONE.target}"
        of_engine = f"compile:{BOARDS[3].package}.{BOARDS[3].target}"
        # Red if a landing is not asked for the build without what raises a bound: a type past its own bound there enters main.
        expect("the core is built with every feature, and without what raises a bound, beside its own build",
               named_by(core) == [f"compile:{BARE[0]}", full, less, *of_core], named_by(core))
        expect("so it is where what it is made of changed", named_by(below) == ["compile:spare", full, less, *of_core], named_by(below))
        # Red if a landing is not asked for what a board's image is made of where it moved, or for a board's build of what did not.
        expect("an image with a workspace of its own is asked for where what it is made of changed", named_by({"cell/src/lib.rs": "//! new\n"})
               == ["compile:cell", alone], named_by({"cell/src/lib.rs": "//! new\n"}))
        for what, change in (("a file of its own", {f"{ALONE.space}/src/main.rs": "//! new\n"}),
                             ("what its own lock says", {f"{ALONE.space}/Cargo.lock": fixture_tree()[f"{ALONE.space}/Cargo.lock"].replace(
                                 'name = "cell"\nversion = "0.1.0"\n', 'name = "cell"\nversion = "0.1.0"\n\n[[package]]\nname = "far"\nversion = "1.0.0"\n'
                                 'source = "registry+x"\nchecksum = "aa"\n').replace('["cell"]', '["cell", "far"]'),
                                 f"{ALONE.space}/Cargo.toml": fixture_tree()[f"{ALONE.space}/Cargo.toml"] + 'far = "1"\n'})):
            expect(f"so it is for {what}, and no build of the host is", named_by(change) == [alone], (what, named_by(change)))
        for path, of, name, held in ((row_table.LANE_FORMS, WRITTEN, of_core[0], BOARDS[0].row), (row_table.LANE_FORMS_DERIVED, ROWS, of_core[1], BOARDS[1].row),
                                     (row_table.LANE_FORMS, WRITTEN, of_engine, BOARDS[3].row)):
            row = next(line for line in of.splitlines() if line.endswith('"extra"') and " ".join(held) in line)
            moved_row = {path: of.replace(row, row.replace('"extra"', '""'))}
            expect(f"{name} is asked for where its row alone moved", named_by(moved_row) == [name], named_by(moved_row))
            try:
                asks(app, {**fixture_tree(), path: of.replace(row, row.replace(held[1], "renamed"))})
                lost = ""
            except ValueError as err:
                lost = str(err)
            expect("a board's build with no row is an error, and no build of the default features", package_of(name) in lost and "no table says" in lost, lost)
        fresh = {path: text for path, text in fixture_tree().items() if not path.startswith(ALONE.space)}
        base = made(fresh)
        expect("one whose workspace main has not is asked for", alone in asked_of(root, base, made(fixture_tree(), base)).names())
        try:
            asks(app, fresh)
            lost = ""
        except ValueError as err:
            lost = str(err)
        expect("a tree without it is an error, and no smaller question", ALONE.space in lost, lost)
        expect("a board's build is the package's own for its target, with its row's features and the default ones where it says so",
               [form.cargo() for form in both.boards] == [
                   ["check", "--manifest-path", "Cargo.toml", "-p", BOARDS[0].package, "--target", "thumbv6m-none-eabi", "--features=extra"],
                   ["check", "--manifest-path", "Cargo.toml", "-p", BARE[0], "--target", "thumbv6m-none-eabi", "--no-default-features", "--features=extra"],
                   ["check", "--manifest-path", f"{ALONE.space}/Cargo.toml", "-p", ALONE.package, "--release", "--bin", ALONE.package,
                    "--target", "thumbv7m-none-eabi"],
                   ["check", "--manifest-path", "Cargo.toml", "-p", BOARDS[3].package, "--target", "thumbv7em-none-eabihf", "--no-default-features",
                    "--features=extra"]], [form.cargo() for form in both.boards])
        base = made(fixture_tree())
        was, now = asked_of(root, "", base), asked_of(root, "", made({**fixture_tree(), "cell/src/lib.rs": "//! new\n"}, base))
        same = [was.stamp(form) == now.stamp(form) for form in was.boards]
        expect("its stamp says what its own workspace makes it of", same == [True, True, False, True], same)
        expect("the set names them among its builds, so a red one is asked for again", {*of_core, alone, of_engine} <= set(both.every()))
        tests, single = "compile:wz-capi-coop.tests", "compile:wz-capi-coop.one-thread"
        expect("and where a file every package is built by did", named_by({"rust-toolchain.toml": "# new\n"}) == [*ships, full, less, *of_core, alone, of_engine])
        default = both.every()[plain]
        expect("the default build of the library is its own targets with its default features",
               default.cargo() == ["check", "--manifest-path", "Cargo.toml", "-p", LIBRARY], default.cargo())
        expect("no other package asks for that", named_by({**engine, **app}) == [*ships, "compile:app"], named_by({**engine, **app}))
        # Red if a landing waits for the two other builds of the engine, whose day is past what the owner allows a landing's builds.
        stepped = {f"{ENGINE[0]}/src/lib.rs": "//! new\n"}
        # Red if a landing that changed the engine is not asked for its build for a board, which alone asserts what a group takes there.
        expect("a landing waits for the engine's own build and its board's alone", named_by(stepped) == [f"compile:{ENGINE[0]}", of_engine], named_by(stepped))
        by_label = {form.unit_id(): form for form in both.engine}
        expect("its tests are built with every feature but the one that takes the place of what they stand on",
               (by_label[tests].cargo()[5:10], set(by_label[tests].features), by_label[tests].default)
               == (["--lib", "--profile", "test", "--no-default-features", "--features=extra,face-send-places,lead,std,team,threads,transport-stats"],
                   {"extra", "face-send-places", "lead", "std", "team", "threads", "transport-stats"}, False), by_label[tests].cargo())
        # Red if a feature that turns on one left out stays, by however many others.
        expect("one thread's build is the library alone, with no feature that brings a thread in", by_label[single].cargo()[5:]
               == ["--lib", "--no-default-features", "--features=extra,link-pipeline,std,transport-stats"], by_label[single].cargo())
        # Red if the library that ships stands for the engine's own build, or if a landing that changed the core too waits for that one.
        over = {**fixture_tree(), manifest: fixture_tree()[manifest] + f'{BESIDE} = {{ path = "../{BESIDE}" }}\n',
                "Cargo.lock": lock.replace(uses, uses + f', "{BESIDE}"')}
        expect("the engine is built by itself beside the library that compiles it", named_by(stepped, over) == [*ships, f"compile:{BESIDE}", of_engine],
               named_by(stepped, over))
        expect("and not where the core changed too", named_by({**stepped, **core}, over) == [*ships, f"compile:{BARE[0]}", full, less, *of_core, of_engine],
               named_by({**stepped, **core}, over))
        expect("nor where only what it uses did, which its board's build compiles", named_by({"rows/src/lib.rs": "//! new\n"}, over) == [*ships, of_engine],
               named_by({"rows/src/lib.rs": "//! new\n"}, over))
        # Red if a landing that changed the package is asked for its library alone, or one that changed what it uses for its tests too.
        tested = f"compile:{TESTED[0]}.{TESTED[1]}"
        expect("the engine that leaves is built with its unit tests beside its own build, where it changed",
               named_by({f"{TESTED[0]}/src/lib.rs": "//! new\n"}) == [f"compile:{TESTED[0]}", tested])
        expect("and not where what it uses did", named_by({"other/src/lib.rs": "//! new\n"}) == ["compile:other"])
        expect("that build is its default one with the tests of the library", (both.tested.unit_id(), both.tested.cargo(), both.tested.default)
               == (tested, ["check", "--manifest-path", "Cargo.toml", "-p", TESTED[0], "--lib", "--profile", "test"], True), both.tested.cargo())
        expect("and one of the set's, so a red one is asked for again", tested in both.every())
        # Red if the pass of the tests' build is kept over a change of what only they use.
        base = made(fixture_tree())
        was, now = asked_of(root, "", base), asked_of(root, "", made({**fixture_tree(), "witness/src/lib.rs": "//! new\n"}, base))
        same = {form.unit_id(): was.stamp(form) == now.stamp(form) for form in was.engine}
        expect("the stamp of the tests' build says what only they use, and the other's does not", same == {tests: False, single: True}, same)
        expect("the set names both among its builds", {tests, single} <= set(both.every()))
        try:
            asks(app, {path: text.replace("link-pipeline", "renamed") for path, text in fixture_tree().items()})
            lost = ""
        except ValueError as err:
            lost = str(err)
        expect("a feature left out that the manifest has not is an error, and no wider build", "link-pipeline" in lost and "`tests`" in lost, lost)
        # Red if the bound's feature stays by one that turns it on, or takes another feature with it.
        expect("the build without what raises a bound is its library alone, with every other feature", both.less.cargo()
               == ["check", "--manifest-path", "Cargo.toml", "-p", LESS[0], "--lib", "--no-default-features", "--features=extra"], both.less.cargo())
        # Red if the library's build stands for the engine's own, or the one of few features holds one of the default's.
        own_one, lean_one = both.first
        expect("the engine is built by itself and with few features", (own_one.unit_id(), own_one.cargo(), lean_one.unit_id(), lean_one.cargo())
               == ("compile:wz-capi-coop", ["check", "--manifest-path", "Cargo.toml", "-p", LEAN[0]], "compile:wz-capi-coop.lean",
                   ["check", "--manifest-path", "Cargo.toml", "-p", LEAN[0], "--lib", "--no-default-features", "--features=std,transport-stats"]),
               (own_one.cargo(), lean_one.cargo()))
        expect("the set names both among its builds and the core's without that feature", {"compile:wz-capi-coop.lean", less} <= set(both.every()))
        for package, old, label in ((LEAN[0], "transport-stats", LEAN[1]), (LESS[0], "link-loss-detail", LESS[1])):
            try:
                asks(app, {path: text.replace(old, "renamed") for path, text in fixture_tree().items()})
                lost = ""
            except ValueError as err:
                lost = str(err)
            expect(f"a feature of {label} that the manifest has not is an error", package in lost and old in lost and f"`{label}`" in lost, lost)
        # Red if a case more in what one package says is compiled only where that package is.
        told, both_said = {f"{READER[0]}/src/lib.rs": "//! new\n"}, [READER[1], READER[0]]
        expect("the package that answers what another says is asked for where that one changed", asks(told) == {READER[1]: both_said}, asks(told))
        alone = asks({f"{READER[1]}/src/lib.rs": "//! new\n"})
        expect("and that one is not where only its reader did", alone == {READER[1]: [READER[1]]}, alone)
        programs = asks({**told, f"{READER[1]}/src/main.rs": "fn main() {}\n"})
        expect("one whose reader has a program stands under that build too", programs == {READER[1]: both_said}, programs)
        # Red if its features are read as the default ones: a package a feature that is off by default brings in is then not of it.
        lean = {**fixture_tree(), f"{BARE[0]}/Cargo.toml": fixture_tree()[f"{BARE[0]}/Cargo.toml"].replace(
            'default = ["extra"]\nextra = []', 'default = ["extra"]\nextra = []\nmore = ["dep:spare"]').replace(
            'spare = { path = "../spare" }', 'spare = { path = "../spare", optional = true }')}
        expect("one it holds only with a feature does", named_by(below, lean) == ["compile:spare", full, less], named_by(below, lean))
        most = asked_of(root, "", made(lean)).full
        expect("it is its library alone, with every feature its manifest names", (most.unit_id(), most.cargo(), set(most.features)) == (
            full, ["check", "--manifest-path", "Cargo.toml", "-p", FULL[0], "--lib", "--all-features"], {"default", "extra", "link-loss-detail", "more", "report"}), most)
        lone = both.bare
        expect("the barest is its library alone, with no feature", (lone.unit_id(), lone.cargo(), lone.features, lone.default)
               == (bare, ["check", "--manifest-path", "Cargo.toml", "-p", BARE[0], "--lib", "--no-default-features"], (), False), lone.cargo())
        expect("the set names both among its builds, so a red one is asked for again after the landing that mends it", {bare, full} <= set(both.every()))
        try:
            asks(app, {path: text.replace(BARE[0], "renamed") for path, text in fixture_tree().items()})
            lost = ""
        except ValueError as err:
            lost = str(err)
        expect("a tree with no such package is an error, and no smaller question", BARE[0] in lost, lost)
        # Red if a landing that can break the DLL's link for Windows does not wait for it, or one that cannot does.
        table = '[files]\nc = ["csrc/*", "vendor/c"]\nsystem = ["*windows*.rs"]\n'
        linking = {**fixture_tree(), leg_forms.SHIPPED_PROGRAM: f"# {WINDOWS_LINK}\n", WINDOWS_FILES: table, "csrc/a/b.c": "int a;\n",
                   "vendor/c": "c\n", "app/src/windows.rs": "//! w\n"}
        links = [f"compile:{LIBRARY}.windows-{width}" for width in WIDTHS]
        for what, change in (("a file below a directory of the table", "csrc/a/b.c"), ("a file it names", "vendor/c")):
            expect(f"{what} asks for the link of each width and no other build", named_by({change: "new\n"}, linking) == links, named_by({change: "new\n"}, linking))
        expect("a source for Windows asks for them beside its package", named_by({"app/src/windows.rs": "//! new\n"}, linking) == ["compile:app", *links])
        for what, change in (("a source for every host", "app/src/lib.rs"), ("a test for Windows", "app/tests/windows.rs"), ("the table alone", WINDOWS_FILES)):
            expect(f"{what} asks for no link", not set(links) & set(named_by({change: table + "# new\n"}, linking)), change)
        # Red if a file that is taken away moves nothing.
        base = made(linking)
        away = asked_of(root, base, made({path: text for path, text in {**linking, "csrc/c.c": "int c;\n"}.items() if path != "csrc/a/b.c"}, base))
        expect("one taken away asks for them, and one that joins", away.names() == links, away.names())
        still = asked_of(root, base, made({**{path: text for path, text in linking.items() if path != "app/src/windows.rs"}, "app/src/of_windows.rs": "//! w\n",
                                           "csrc/a/b.c": "int a;\n"}, base))
        expect("so does one renamed", set(links) <= set(still.names()), still.names())
        x64 = away.links[0]
        line = away.line(x64)
        expect("a link is made by the packager for its width, no two of them on a machine at once",
               (line["argv"], line["exclusive"]) == (["python3", leg_forms.SHIPPED_PROGRAM, WINDOWS_LINK, "x64"], [LINK_TARGET]), line)
        expect("no other build is held apart so", not any("exclusive" in away.line(form) for form in away.every().values() if not form.run))
        whole = asked_of(root, "", base)
        expect("its stamp says the files of the table", whole.stamp(whole.links[0]) != away.stamp(x64)
               and set(links) <= set(whole.every()) and whole.names() == [])
        expect("a tree whose packager makes no such link is asked for none", both.links == [] and not both.linked)
        for what, text, word in (("a pattern of no file", table.replace("csrc/*", "gone/*"), "gone/*"), ("no table", None, "not a table"),
                                 ("a group that holds nothing", table.replace('["vendor/c"]', "[]").replace('"csrc/*", "vendor/c"', ""), "not a table")):
            try:
                named_by({"app/src/lib.rs": "//! new\n"}, {path: held for path, held in {**linking, WINDOWS_FILES: text}.items() if held is not None})
                lost = ""
            except ValueError as err:
                lost = str(err)
            expect(f"{what} is an error, and no smaller question", WINDOWS_FILES in lost and word in lost, lost)
        image = {**fixture_tree(), leg_forms.LAYERS: '[[form]]\nmanifest = "app/Cargo.toml"\ntarget = "thumbv7m-none-eabi"\n',
                 "app/Cargo.toml": fixture_tree()["app/Cargo.toml"] + '\n[lib]\ncrate-type = ["staticlib"]\n'}
        expect("an image of a board is not built for the host", asks(app, image) == {}, asks(app, image))
        try:
            asks(app, {path: text.replace(LIBRARY, "renamed") for path, text in fixture_tree().items()})
            lost = ""
        except ValueError as err:
            lost = str(err)
        expect("a library of another name is an error, and no smaller question", LIBRARY in lost, lost)
        # Red if the features only a wide build holds together are compiled by none, or a set taken from the manifest is lost there.
        broad = both.wide
        expect("the widest build is the interface's library with every feature its host's set holds",
               (broad.unit_id(), broad.cargo()[:7]) == ("compile:wz-capi-pico.host", ["check", "--manifest-path", "Cargo.toml", "-p", WIDE[0],
                                                                                     "--lib", "--no-default-features"])
               and set(broad.cargo()[7].partition("=")[2].split(",")) >= {"extra", "one", "two"} and "board" not in broad.cargo()[7], broad.cargo())
        expect("the set names it among its builds and gives it the stamp of its package", "compile:wz-capi-pico.host" in both.every()
               and both.line(broad)["stamp"] == both.stamp(broad) == both.made.whole[broad.key])
        # Red if a build a landing waits for says no cores of its own, which bx reads as one.
        said_cores = {both.line(form).get("parallelism") for form in both.every().values()}
        expect("each build says the cores it is given", said_cores == {CORES} and CORES > 1, said_cores)
        try:
            asks(app, {path: text.replace('name = "host"', 'name = "hosted"') for path, text in fixture_tree().items()})
            lost = ""
        except ValueError as err:
            lost = str(err)
        expect("a manifest with no such set is an error, and no smaller question", "`host`" in lost, lost)
        gone = {path: text for path, text in fixture_tree().items() if path not in ("Cargo.toml", "Cargo.lock")}
        nothing = made(gone)
        with contextlib.redirect_stderr(io.StringIO()) as err:
            code = main(["--ahead", nothing, nothing], root)
        expect("a tree whose workspace is not read is an error, and no answer that nothing is asked",
               code == EXIT_USAGE and "could not be read" in err.getvalue(), err.getvalue())

        first, held, tip = met(engine, app, fixture_tree())
        expect("the landing a package met is the one that changed what it is built of", met_at(root, tip, "app") == [held], met_at(root, tip, "app"))
        expect("a unit names its package, whichever build of it that is", {package_of(name) for name in both.every()} == {*USES, ALONE.package})
        expect("a commit of the integrator's own after it says the same", met_at(root, made({**laid, "docs/r.txt": "r\n"}, tip), "app") == [held])
        expect("one it is not built of is none", met_at(root, tip, "tool") == [])
        expect("a landing on the main its item was cut from met none, nor does a commit that merges nothing",
               met_at(root, held, "app") == [] == met_at(root, first, "app"))

        form = asked_of(root, held, tip).forms
        words = {f.package: f.cargo() for f in form.values()}
        expect("a build is the package's own targets with its default features",
               words["app"] == ["check", "--manifest-path", "Cargo.toml", "-p", "app"], words)
        ran: list[list[str]] = []
        with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
            none = ahead(root, tip, tip, lambda: "/bx", lambda _program, argv: ran.append(argv))
            expect("nothing to ask starts no set", (none, ran) == (EXIT_OK, []))
            expect("no bx is no pass", ahead(root, held, tip, lambda: None) == EXIT_USAGE)
            lost = False
            try:
                ahead(root, held, tip, lambda: "/bx", lambda _program, argv: ran.append(argv))
            except OSError:
                lost = True
        expect("what does not become the set is an error", lost)

        def started(env: dict[str, str]) -> list[str]:
            """The units the set is given for the engine's change, where bx says `env`."""
            ran: list[list[str]] = []
            start = fixture_tree()
            base = made(start)
            with contextlib.redirect_stdout(io.StringIO()), contextlib.suppress(OSError):
                if ahead(root, base, made({**start, **engine}, base), lambda: "/bx", lambda _program, argv: ran.append(argv), env) == EXIT_OK:
                    return []
            with contextlib.redirect_stdout(io.StringIO()) as out:
                main(ran[0][ran[0].index("--given"):])
            return [json.loads(line)["name"] for line in out.getvalue().splitlines()]

        # Red if a judgement whose pass is main's, or one bx does not say the kind of, is asked for nothing; or if one alone is asked for what
        # the batch is asked for again.
        expect("what bx says of a judgement is read, and only its word for one alone asks for nothing",
               [started({JUDGING_ENV: word} if word else {}) for word in (ALONE, "candidate", "other", "")] == [[], ships, ships, ships])
        expect("the set is named, and given its units", ran[0][:3] == ["/bx", "--checks", SET] and "compile:app" in out.getvalue(), ran)
        given = ran[0][ran[0].index("--given"):]
        with contextlib.redirect_stdout(io.StringIO()) as out:
            code = main(given)
        units = [json.loads(line) for line in out.getvalue().splitlines()]
        expect("its plan prints them as they were given", code == EXIT_OK and [u["name"] for u in units] == ["compile:app"], out.getvalue())
        (unit,) = units
        expect("a unit keeps its pass and names what it reads, no test of the package among it", unit["cache"] is True and unit["stamp"]
               and "engine/**" in unit.get("inputs", ()) and not {"other/**", "other/src/**"}.intersection(unit["inputs"]), (unit, err.getvalue()))
        with contextlib.redirect_stderr(io.StringIO()):
            expect("a unit of another set is refused", main(["--given", json.dumps({**unit, "name": "lane:app"})]) == EXIT_USAGE)

        # A branch others were merged into: the builds of a landing first, then the forms the order gives, as far as the day goes.
        key = next(k for k, f in asked_of(root, first, tip).forms.items() if f.package == "app")
        some = [leg_forms.Form(SPACE, key, "app", (name,)) for name in ("one", "two", "three")]
        given_made: list[list[str]] = []
        sent: list[tuple[list[str], tuple[str, ...]]] = []

        def merged(exits: dict[str, int | None], status: int, secs: float, now: float) -> tuple[int, str, list[dict]]:
            """Judges the merges `first`..`tip`: what is returned, what is said and the record's lines of it."""
            def order(_root: Path, _base: str, _tip: str, made: list[leg_forms.Form]) -> list[tuple[leg_forms.Form, int]]:
                given_made.append([form.unit_id() for form in made])
                return [(form, 9 - n) for n, form in enumerate(some)]

            def run(_root: Path, _tip: str, units: list[dict], door: tuple[str, ...]) -> leg_forms.Ran:
                sent.append(([u["name"] for u in units], door))
                rows = {u["name"]: {"name": u["name"], "exit": exits.get(u["name"], 0), "secs": secs} for u in units}
                return leg_forms.Ran(status, rows, {})

            path = root / ".git" / RECORD
            before = len(record_of(path))
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(out):
                code = beyond(root, first, tip, run, order, lambda: now)
            return code, out.getvalue(), record_of(path)[before:]

        own_builds, (one, two, three) = [*ships, "compile:app"], [form.unit_id() for form in some]
        code, text, rows = merged({}, 0, 700.0, 1000.0)
        # Red if the order is asked for without what the landing's builds hold, or if a form goes before one of them.
        expect("the builds of the range are asked for first, in the landing's own set, and the order is told of them",
               code == EXIT_OK and given_made == [own_builds] and sent == [([*own_builds, one, two, three], DOOR)], (code, given_made, sent, text))
        expect("a line is kept of each, with its place and what it took", [(r["place"], r["unit"], r["secs"], r["exit"]) for r in rows]
               == [(f"own {n}", u, 700.0, 0) for n, u in enumerate(own_builds, 1)] + [(f"beyond {n}", u, 700.0, 0) for n, u in enumerate((one, two, three), 1)], rows)
        # Red if the day's limit counts what a landing's builds took, or nothing: three forms took 2,100 of its 1,800 s.
        code, text, rows = merged({}, 0, 700.0, 2000.0)
        expect("a day that is spent asks for the range's builds alone and names what it leaves out",
               code == EXIT_OK and sent[-1][0] == own_builds and text.count("not asked") == 3 and two in text, (sent[-1], text))
        code, text, rows = merged({two: 101, three: None}, 1, 700.0, 1000.0 + 25 * 3600)
        expect("a day later there is room for as many as one of the package took before",
               sent[-1][0] == [*own_builds, one, two] and text.count("not asked") == 1, (sent[-1], text))
        expect("a form that fails is said with its place and kept with it",
               code == 1 and f"FAIL beyond 2 of 3, {two}" in text and [r["place"] for r in rows if r["exit"]] == ["beyond 2"], (code, text, rows))
        # Red if a build no machine measured is taken for one that compiles.
        code, text, rows = merged({"compile:app": None}, 2, 1.0, 1000.0 + 99 * 3600)
        expect("one that was not measured is no pass", code == EXIT_USAGE and "not judged" in text, (code, text))
        with contextlib.redirect_stdout(io.StringIO()):
            nothing_asked = beyond(root, tip, tip, None, lambda *_: [])
        expect("a range that asks for nothing runs nothing", nothing_asked == EXIT_OK)
        # Red if what is handed to the real order is not what it takes.
        expect("the order of a range is leg_forms' own, past the builds it is told of", order_of(root, tip, tip, []) == [])
        refused = None
        with contextlib.redirect_stderr(io.StringIO()):
            try:
                main(["--given", "x", "--beyond"])
            except SystemExit as err:
                refused = err.code
        expect("--beyond is of a range, and refused without one", refused == EXIT_USAGE, refused)
    # The tree's own manifest. Red if the set loses the features of a path's receive task or of a session its program drives:
    # the code of the two together is what no set had compiled.
    tree = GitTree(ROOT, "HEAD")
    ws = workspace(tree)
    held = wide_of(tree, forms_of(tree, ws)).features
    expect("the widest build of this tree holds the features whose code stood uncompiled", {"link-tasks", "config-drive"} <= set(held), held)
    # Red if it is taken for the build with every feature, or that one leaves out what the assertion of 2026-12-26 stood on.
    most = full_of(tree, ws, forms_of(tree, ws)).features
    expect("the fullest build of the core holds the features whose size stood unread", {"transport-lowlatency", "tx-fragment-credit"} <= set(most), most)
    # Red if it loses what the assertion of 2026-12-27 stood on, or takes back the feature that hid it.
    fewer = less_of(tree, ws, forms_of(tree, ws)).features
    expect("the core's build without what raises a bound holds what a send place keeps besides", {"transport-lowlatency", "transport-stats", "session-multicast"}
           <= set(fewer) and "link-loss-detail" not in fewer, fewer)
    # Red if the engine's build of few features comes to turn on what its break of 2026-12-27 stood on the lack of.
    lean_one = lean_of(tree, ws, forms_of(tree, ws))[1]
    on = lane_graph.feature_sets(tree, ws, {lean_one.key: lean_one.ask()})[lean_one.key]
    expect("the engine's build of few features declares nothing and steps on one thread", on is not None and "transport-stats" in on
           and not {"declare", "threads", "listen", "group"} & on, on)
    # Red if either leaves the features off that the two breaks of 2026-12-26 stood on, or takes one that hides them.
    split = {form.label: set(form.features) for form in engine_of(tree, ws, forms_of(tree, ws))}
    expect("the engine's tests are built with sessions that listen on lent links", {"listen", "push", "threads"} <= split["tests"]
           and "link-pipeline" not in split["tests"], split["tests"])
    expect("and one thread's build with a get its own queryable answers", {"listen", "query", "local-queryable"} <= split["one-thread"]
           and not {"threads", "face-send-places", "read-team"} & split["one-thread"], split["one-thread"])
    # Red if a board's build of this tree loses what its breaks of 2026-12-29 stood on, or if bx cannot be told what one reads: it is then run
    # again for a change of any file.
    boards = boards_of(tree)
    expect("the builds for a board hold a session, its liveness and an allocator, and the one with none", [
        {"session-unicast"} <= set(boards[0].features), {"alloc", "no_std", "codec-keep-alive"} <= set(boards[1].features), boards[2].features]
        == [True, True, ()], [form.features for form in boards])
    keyed = {form.unit_id(): leg_forms.inputs(form, tree) for form in boards}
    expect("each says what it reads", all(any(path.startswith("crates/wz-session-core") for path in read) for read in keyed.values())
           and f"{ALONE.space}/src/main.rs" in {path for path in tree.entries if any(fnmatch.fnmatchcase(path, one) for one in keyed[boards[2].unit_id()])}, keyed)
    # Red if this tree's own packages cannot be asked for, which the hook would say of a candidate, or its library is read as one that
    # compiles none of what it stands on.
    (library,) = ws.find(LIBRARY)
    ships = ships_of(tree, forms_of(tree, ws))
    names = [{ws.packages[key].name for key in compiled(tree, ws, form)} for form in ships]
    expect("the library of this tree is asked for with the packages below it", {form.key for form in ships} == {library}
           and all({LIBRARY, "wz-session-core", WIDE[0]} <= held for held in names), names)
    # Red if the features of its package's doors are not on in the interface it is made of, as on 2026-12-27.
    of_interface = [lane_graph.feature_sets(tree, ws, {library: form.ask()})[ws.find(WIDE[0])[0]] or frozenset() for form in ships]
    expect("its interface is built with the features it ships with", all({"replay-cache", "transfer-sender", "config-document", "shared-key-ids"}
           <= set(names) <= on for names, on in zip(shipped_features(tree).values(), of_interface)), of_interface)
    expect("once with threads and once without", [("multi-thread" in on) for on in of_interface] == [True, False], of_interface)
    # Red if a library of C is named here that no package of the tree compiles: its build script would then run.
    linked = {lane_graph.read_toml(text).get("package", {}).get("links") for path in tree.entries if path.endswith("/Cargo.toml")
              for text in (tree.text(path) or "",) if "links" in text}
    expect("each library of C it leaves unbuilt is a package's of the tree", set(UNBUILT) <= linked, linked)
    # Red if the table loses the C the library links or what defines the names it calls, as on 2026-12-30.
    (held,) = windows_files(tree)
    expect("the files that can break the DLL's link hold its C, the runtime's names and the system's calls",
           {"crates/wz-tls-mbedtls/csrc/wz_tls.c", "vendor/mbedtls", "crates/wz-msvc-runtime/src/symbols.rs", "crates/wz-host-sync/src/windows.rs"}
           <= {path for path, _ in held})
    expect("and this tree's packager makes the link of each width", [form.run[-1] for form in links_of(tree, forms_of(tree, ws))] == list(WIDTHS)
           and f"\nRELEASE_DLL_CHECK_ARCHES = ({', '.join(map(json.dumps, WIDTHS))})\n" in (tree.text(leg_forms.SHIPPED_PROGRAM) or ""))
    expect("and a commit of it asks for nothing against itself", asked_of(ROOT, "HEAD", "HEAD").builds == {})
    print(f"land_compiles selftest: {cases} case(s) passed")
    return EXIT_OK


def main(argv: list[str], root: Path = ROOT) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    what = parser.add_mutually_exclusive_group(required=True)
    what.add_argument("--ahead", nargs=2, metavar=("BASE", "TIP"))
    what.add_argument("--given", nargs="+", metavar="UNIT")
    what.add_argument("--selftest", action="store_true")
    parser.add_argument("--beyond", action="store_true", help="with --ahead: the forms after the range's builds too, waited for")
    args = parser.parse_args(argv)
    if args.beyond and not args.ahead:
        parser.error("--beyond goes with --ahead")
    if args.selftest:
        return selftest()
    try:
        if args.ahead:
            return (beyond if args.beyond else ahead)(root, *args.ahead)
        for unit in leg_forms.plan_units(args.given, leg_forms.COMPILE_UNIT, leg_forms.FORM_UNIT):
            print(json.dumps(unit, separators=(",", ":")))
        return EXIT_OK
    except (GitError, OSError, ValueError, KeyError, leg_forms.Unread) as err:
        print(f"{SET}: what the landing asks for could not be read: {err!r}", file=sys.stderr)
        return EXIT_USAGE


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
