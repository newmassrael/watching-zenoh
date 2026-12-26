#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4954 (no register item) -- what a landing changes is compiled before main takes it, and the widest build after it.

The citation is the round that first compiled build shapes as units of a set (`scripts/lib/preflight_shapes.py`), whose
runner these run by.

## What is compiled before a landing

Only what compiles enters main (owner, 2026-12-26). Of a candidate `BASE`..`TIP` the set `land-compiles` asks for:

- the library that ships (`LIBRARY`), where a file of a package it compiles moved, or what every package is built by: its build
  is that of the session core, the engine and the C interface over it;
- each package that changed and that no build asked for compiles, in the fewest builds that compile them all (`cover`): one that
  uses another compiles it too. The programs of a package are compiled by its own build alone, so one that has any and
  changed is asked for by itself;
- the library of the session core with every feature on (`FULL`, `full_of`), where what that build compiles moved. The library
  that ships turns on half of them, so what two others make together, a type past the size it is held to among it, is
  compiled by no build above: on 2026-12-26 such an assertion entered main.

Any other build is `cargo check -p <package>`: the library and the programs of the package with its default features. No test
is compiled, no lint is asked and nothing is run: those, and every other form, are `postsubmit-forms`'s after the landing. So
is a package that did not change and uses one that did, where no build asked for compiles it.

## What is compiled after it

A default build turns off most of what the C interface can do, and so do most of the forms an author builds, so a line two
features hold together was compiled by nobody until the forms after the landing came to it: on 2026-12-26 a program's
library in such a form had not compiled for hours, and no set had said so. So the interface is also built with every
feature a host holds at once (`WIDE`, `wide_of`), once what it is made of moved, no more often than
`postsubmit_forms.WIDE_SECS`: the landings between two answers are answered together.

And so is the library of the session core with every feature off (`BARE`, `bare_of`), at every turn since what it is made of
moved. An item whose uses each stand under a feature, and which stands under none, is used by nobody there and is an
error, and the packages that ask the core for little of it do not compile. No build with its uses on says so, the one
before the landing among them; a landing waits for that one and not for this, since what this finds is seldom more than
an item left over.

## Who asks

- Pre-push gate 1p, the hook's last, on the integrator's clone: it waits for every build, so a candidate one of whose builds failed is
  returned and one whose builds were not measured holds the queue.
- `[land.ahead]` of bx.toml, the same command word for word (`push_verdict_gate.py`): the integrator starts it beside the derive
  and the hook (bx RFC 0024, 4.5j and 4.5k), so the gate finds the builds done or on their way. It passes nothing by itself.
- `[land] after`, once the candidate is on main (`postsubmit_forms.py --plan-compiles`), for the widest build, the barest and what stands red.

Each prints the same unit with the same inputs, so a build one of them ran is not run by the other where bx kept it.

## The plan reads no build

It is made while a landing goes on, so it reads the packages' trees and the lock and runs no build script: a package's files
are those below its directory and its generated ones (`GENERATED`), its tests, benches and examples aside, and four files
every package is built by (`EVERY`). That holds more than a build opens and never less, so a package is asked for that need not
be, and none is left out for a file of its own.

    python3 -I scripts/lib/land_compiles.py --ahead BASE TIP
    python3 -I scripts/lib/land_compiles.py --given UNIT...
    python3 -I scripts/lib/land_compiles.py --selftest

Exit: 0 nothing to ask, or every unit passed; 1 a unit failed; 2 usage, or what to ask could not be read; else as bx ends.
"""

from __future__ import annotations

import argparse
import contextlib
import dataclasses
import hashlib
import io
import json
import os
import platform
import sys
from pathlib import Path
from typing import Callable, Iterable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import land_preflight as preflight  # noqa: E402
import lane_graph  # noqa: E402
import leg_forms  # noqa: E402
import tool_memory  # noqa: E402
from git_tree import FIXTURE_COMMIT_ENV, Fixture, GitError, GitTree, git  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
EXIT_OK, EXIT_USAGE = 0, 2
#: The set of checks, as bx.toml names it.
SET = "land-compiles"
#: The workspace whose packages are asked for: the repository's own. Those of the others build an upstream or an image.
SPACE = ""
#: The package of the library that ships, whose build compiles the crates of the C interface down to the session core.
LIBRARY = "wz-capi-pico-lib"
#: The package of its C interface and, of the sets of features its manifest declares (`feature-sets`), the one of a host: the
#: most it holds at once there.
WIDE = ("wz-capi-pico", "host")
#: The package whose library is also asked for with every feature on, and what that build is called.
FULL = ("wz-session-core", "all")
#: The package whose library is asked for after the landing with every feature off, and what that build is called.
BARE = ("wz-session-core", "bare")
#: The directory below which a package's generated sources are, in one of its name.
GENERATED = "out"
#: The files every package of the workspace is built by.
EVERY = (".cargo/config.toml", "Cargo.toml", "deploy/wz-config.toml", "rust-toolchain.toml")
#: The directories of a package its library and programs are not made of.
ASIDE = frozenset({"tests", "benches", "examples"})
#: What the units build for.
HOST = f"{platform.machine()}-unknown-linux-gnu"


def digest(value: object) -> str:
    return hashlib.sha256(json.dumps(value, separators=(",", ":")).encode()).hexdigest()


def workspace(tree) -> lane_graph.Workspace:
    spaces = lane_graph.workspaces(tree)
    if SPACE not in spaces:
        raise ValueError("the repository's own workspace is not read")
    return spaces[SPACE]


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


class Made(NamedTuple):
    """What a tree makes the workspace's packages of."""
    #: By package, the digest of the files of its own.
    files: dict[str, str]
    #: By member, the digest of all its build is made of: the files of those packages, what the lock says of them, and the
    #: files `EVERY` package is built by.
    whole: dict[str, str]


def made_of(tree) -> Made:
    ws = workspace(tree)
    files = own(tree, ws)
    every = [(path, tree.entries[path].oid) for path in EVERY if path in tree.entries]
    held: dict[str, frozenset[str]] = {}
    for key, package in ws.packages.items():
        if not package.member:
            continue
        seen: set[str] = set()
        left = [key]
        while left:
            k = left.pop()
            if k not in seen:
                seen.add(k)
                left.extend(ws.edges[k] - ws.dev_only.get(k, frozenset()))
        held[key] = frozenset(seen)
    whole = {key: digest([every, sorted((k, ws.packages[k].checksum, files[k]) for k in seen)]) for key, seen in held.items()}
    return Made(files, whole)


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
    that changed each is asked for."""
    changed: set[str]
    builds: dict[str, frozenset[str]]
    forms: dict[str, leg_forms.Form]
    stamps: dict[str, str]
    tree: GitTree
    #: the build of `WIDE`, asked for whatever the range changed
    wide: leg_forms.Form
    #: that of `BARE`, which no range asks for either
    bare: leg_forms.Form
    #: the build of `FULL`, and whether the range asks for it
    full: leg_forms.Form
    filled: bool

    def asked(self) -> list[leg_forms.Form]:
        """The builds asked for."""
        return [*(self.forms[key] for key in self.builds), *([self.full] if self.filled else [])]

    def names(self) -> list[str]:
        return [form.unit_id() for form in self.asked()]

    def every(self) -> dict[str, leg_forms.Form]:
        """The builds of the tree the set can ask for, by unit."""
        return {form.unit_id(): form for form in (*self.forms.values(), self.wide, self.bare, self.full)}

    def line(self, form: leg_forms.Form) -> dict:
        """The line of a bx plan that asks for a build. Its pass is kept: it is of what the unit names."""
        return {**leg_forms.unit(form, self.tree), "cache": True, "stamp": self.stamps[form.key]}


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


def bare_of(forms: dict[str, leg_forms.Form]) -> leg_forms.Form:
    """The build of `BARE`."""
    package, label = BARE
    return dataclasses.replace(of_package(forms, package), tokens=("-default",), label=label, words=("--lib", "--no-default-features"))


def full_of(tree, ws: lane_graph.Workspace, forms: dict[str, leg_forms.Form]) -> leg_forms.Form:
    """The build of `FULL`. Its features are read from the manifest, since what they make it compile is what asks for it."""
    package, label = FULL
    form = of_package(forms, package)
    manifest = f"{ws.packages[form.key].dirs[0]}/Cargo.toml"
    model = lane_graph.feature_model(tree.text(manifest) or "", tree.text("Cargo.toml") or "")
    if model is None:
        raise ValueError(f"{manifest} is not read, so which features the package has is not known")
    return dataclasses.replace(form, tokens=tuple(sorted(model.features)), label=label, words=("--lib", "--all-features"))


def asked_of(root: Path, base: str, tip: str) -> Asked:
    """What the range `base`..`tip` asks for; no build where no `base` is named, since nothing says then what changed."""
    tree = GitTree(root, tip)
    ws = workspace(tree)
    now, forms = made_of(tree), forms_of(tree, ws)
    library = next((key for key, form in forms.items() if form.package == LIBRARY), "")
    if not library:
        raise ValueError(f"no package of the host is named {LIBRARY}")
    full, filled = full_of(tree, ws, forms), False
    changed: set[str] = set()
    builds: dict[str, frozenset[str]] = {}
    if base:
        old = GitTree(root, base)
        was, old_ws = made_of(old), workspace(old)
        changed = {key for key in forms if now.files[key] != was.files.get(key)}
        shipped = compiled(tree, ws, forms[library])
        moved = {key for key in ws.packages if now.files[key] != was.files.get(key)
                 or ws.packages[key].checksum != (old_ws.packages[key].checksum if key in old_ws.packages else None)}
        every = any(tree.entries.get(path) != old.entries.get(path) for path in EVERY)
        if every or moved & shipped:
            builds[library] = frozenset(changed & shipped)
        filled = every or bool(moved & compiled(tree, ws, full))
        left = {key for key in changed if key not in builds
                and (library not in builds or key not in shipped or has_programs(tree, ws.packages[key]))}
        alone = {key for key in left if has_programs(tree, ws.packages[key])}
        builds.update(cover(left, lambda key: compiled(tree, ws, forms[key]) - alone))
    return Asked(changed, builds, forms, now.whole, tree, wide_of(tree, forms), bare_of(forms), full, filled)


def ahead(root: Path, base: str, tip: str, find: Callable[[], object] = preflight.find_bx,
          start: Callable[[str, list[str]], object] = os.execv) -> int:
    """Asks for the units of `base`..`tip` in place of this process, or nothing where there is none: a set asked for nothing would
    take a place of the queue's to say so."""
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
        BARE[0]: ("spare",), "spare": ()}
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
        for name, uses in sorted(USES.items()))
    out = {"Cargo.toml": f"[workspace]\nmembers = {json.dumps(sorted(USES))}\n", "Cargo.lock": lock, "rust-toolchain.toml": "",
           "scripts/lib/shape_runner.py": "", "scripts/run-ci.sh": "", ".github/workflows/ci.yml": "jobs: {}\n"}
    for name, uses in USES.items():
        deps = "".join(f'{use} = {{ path = "../{use}" }}\n' for use in uses)
        more, sets = ("one = []\ntwo = []\nboard = []\n", SETS) if name == WIDE[0] else ("", "")
        out[f"{name}/Cargo.toml"] = (f'[package]\nname = "{name}"\nversion = "0.1.0"\n{sets}\n[features]\ndefault = ["extra"]\nextra = []\n'
                                     f"{more}\n[dependencies]\n{deps}")
        out[f"{name}/src/lib.rs"] = f"//! {name}\n"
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
        first, held, tip = met(engine, app, fixture_tree())
        both = asked_of(root, first, tip)
        none_named = asked_of(root, "", tip)
        expect("a range of no base asks for no build", (none_named.builds, none_named.changed) == ({}, set()) and len(none_named.forms) == len(USES))
        expect("nor does one that moved nothing", asked_of(root, tip, tip).builds == {})
        # Red if a change is asked for only where two items met: what its author did not compile then enters main.
        expect("a package that changed is asked for, whoever else landed", asks(app) == {"app": ["app"]}, asks(app))
        expect("the library is where a package it compiles did, and stands for that one", asks(engine) == {LIBRARY: ["engine"]}, asks(engine))
        expect("a range of two landings asks for what both changed", both.names() == [f"compile:{LIBRARY}", "compile:app"], both.names())
        # Red if a landing asks for a build of each package it changed, or for none of one no other compiles.
        apart = asks({**app, "tool/src/lib.rs": "//! new\n", "other/src/lib.rs": "//! new\n"})
        expect("one that compiles another that changed stands for it", apart == {"tool": ["other", "tool"], "app": ["app"]}, apart)
        program = asks({**engine, "engine/src/main.rs": "fn main() {}\n"})
        expect("one with a program is asked for though another compiles it", program == {LIBRARY: ["engine"], "engine": ["engine"]}, program)
        named = {**fixture_tree(), "other/Cargo.toml": fixture_tree()["other/Cargo.toml"] + '\n[[bin]]\nname = "o"\npath = "src/o.rs"\n'}
        program = asks({"tool/src/lib.rs": "//! new\n", "other/src/lib.rs": "//! new\n"}, named)
        expect("and with one its manifest names", program == {"tool": ["tool"], "other": ["other"]}, program)
        # Red if a build is taken to compile what its features leave out.
        spare = {**fixture_tree(), f"{LIBRARY}/Cargo.toml": fixture_tree()[f"{LIBRARY}/Cargo.toml"].replace(
            'engine = { path = "../engine" }', 'engine = { path = "../engine", optional = true }')}
        expect("a package the library compiles only with a feature that is off is asked for by itself", asks(engine, spare) == {"engine": ["engine"]},
               asks(engine, spare))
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
        bare, full = "compile:wz-session-core.bare", "compile:wz-session-core.all"
        expect("the core is built with every feature beside its own build", named_by(core) == [f"compile:{BARE[0]}", full], named_by(core))
        expect("so it is where what it is made of changed", named_by(below) == ["compile:spare", full], named_by(below))
        expect("and where a file every package is built by did", named_by({"rust-toolchain.toml": "# new\n"}) == [f"compile:{LIBRARY}", full])
        expect("no other package asks for that", named_by({**engine, **app}) == [f"compile:{LIBRARY}", "compile:app"], named_by({**engine, **app}))
        # Red if its features are read as the default ones: a package a feature that is off by default brings in is then not of it.
        lean = {**fixture_tree(), f"{BARE[0]}/Cargo.toml": fixture_tree()[f"{BARE[0]}/Cargo.toml"].replace(
            'default = ["extra"]\nextra = []', 'default = ["extra"]\nextra = []\nmore = ["dep:spare"]').replace(
            'spare = { path = "../spare" }', 'spare = { path = "../spare", optional = true }')}
        expect("one it holds only with a feature does", named_by(below, lean) == ["compile:spare", full], named_by(below, lean))
        most = asked_of(root, "", made(lean)).full
        expect("it is its library alone, with every feature its manifest names", (most.unit_id(), most.cargo(), set(most.features)) == (
            full, ["check", "--manifest-path", "Cargo.toml", "-p", FULL[0], "--lib", "--all-features"], {"default", "extra", "more"}), most)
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
               and both.line(broad)["stamp"] == both.stamps[broad.key])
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
        expect("a unit names its package, whichever build of it that is", {package_of(name) for name in both.every()} == set(USES))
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
            expect("a unit of another set is refused", main(["--given", json.dumps({**unit, "name": "form:app"})]) == EXIT_USAGE)
    # The tree's own manifest. Red if the set loses the features of a path's receive task or of a session its program drives:
    # the code of the two together is what no set had compiled.
    tree = GitTree(ROOT, "HEAD")
    ws = workspace(tree)
    held = wide_of(tree, forms_of(tree, ws)).features
    expect("the widest build of this tree holds the features whose code stood uncompiled", {"link-tasks", "config-drive"} <= set(held), held)
    # Red if it is taken for the build with every feature, or that one leaves out what the assertion of 2026-12-26 stood on.
    most = full_of(tree, ws, forms_of(tree, ws)).features
    expect("the fullest build of the core holds the features whose size stood unread", {"transport-lowlatency", "tx-fragment-credit"} <= set(most), most)
    # Red if this tree's own packages cannot be asked for, which the hook would say of a candidate, or its library is read as one that
    # compiles none of what it stands on.
    (library,) = ws.find(LIBRARY)
    names = {ws.packages[key].name for key in compiled(tree, ws, forms_of(tree, ws)[library])}
    expect("the library of this tree is asked for with the packages below it", {LIBRARY, "wz-session-core", WIDE[0]} <= names, names)
    expect("and a commit of it asks for nothing against itself", asked_of(ROOT, "HEAD", "HEAD").builds == {})
    print(f"land_compiles selftest: {cases} case(s) passed")
    return EXIT_OK


def main(argv: list[str], root: Path = ROOT) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    what = parser.add_mutually_exclusive_group(required=True)
    what.add_argument("--ahead", nargs=2, metavar=("BASE", "TIP"))
    what.add_argument("--given", nargs="+", metavar="UNIT")
    what.add_argument("--selftest", action="store_true")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    try:
        if args.ahead:
            return ahead(root, *args.ahead)
        for unit in leg_forms.plan_units(args.given, leg_forms.COMPILE_UNIT):
            print(json.dumps(unit, separators=(",", ":")))
        return EXIT_OK
    except (GitError, OSError, ValueError, KeyError, leg_forms.Unread) as err:
        print(f"{SET}: what the landing asks for could not be read: {err!r}", file=sys.stderr)
        return EXIT_USAGE


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
