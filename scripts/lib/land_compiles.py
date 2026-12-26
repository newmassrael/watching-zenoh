#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4954 (no register item) -- what a landing puts together for the first time, asked in one build whether it compiles.

The citation is the round that first compiled build shapes as units of a set (`scripts/lib/preflight_shapes.py`), whose
runner these run by.

## What is asked

An item's author compiled the item's own commit, and main compiled as it stood. What neither has seen is a crate of the
merged tree that is made of files of both. So the set `land-compiles` reads, of a range of main's landings, the packages of
the repository's own workspace whose build is made of files that are neither those it was made of at the range's base nor
those it was made of at any item's own commit (`joined`): the crates that changed and those that use them. An item that
holds all of main, or that touches crates nothing else moved, asks for nothing.

Of those one build is asked for, whatever their number (`one_of`):

- the library that ships (`LIBRARY`) where it is one of them, since its build compiles the session core, the engine and the C
  interface over it, and a main that has not compiled those is what this set is against;
- else one that changed, that in whose build the most of those that changed are; and where none changed, as where a
  crate uses two that two items changed, the least of them, which is where the two meet.

The packages it leaves are `postsubmit-forms`'s, which compiles every form of every package after the landing and lints it.
The build is `cargo check -p <package>`: the library and the programs of the package with its default features. No test is
compiled, no lint is asked and nothing is run.

## What is asked whoever wrote it

A default build turns off most of what the C interface can do, and so do most of the forms an author builds, so a line two
features hold together was compiled by nobody until the forms after the landing came to it: on 2026-12-26 a program's
library in such a form had not compiled for hours, and no set had said so. So the interface is also built with every
feature a host holds at once (`WIDE`, `wide_of`), whenever what it is made of moved, by one item or by two. After a landing it is
asked for in place of the default build of the library, whose crates it compiles, and no more often than
`postsubmit_forms.WIDE_SECS`; between two of it the library is asked for, `LIBRARY_SECS` after the last answer of either, once
what it is made of moved. The landings between two answers are answered together.

## Who asks

- `--ahead`, which is the command of `[land.ahead]` where bx.toml has one: beside the derive and the judge of a candidate (bx
  RFC 0024, 4.5j and 4.5k). A unit that fails there returns the item, once bx has asked main the same and main passed. The
  judge waits for nothing of it: one that ends first ends the set, and the candidate lands unanswered.
- `[land] after`, once the candidate is on main (`postsubmit_forms.py --plan-compiles`), for what the first had no answer of.

Both print the same unit with the same inputs, so a build one of them ran is not run by the other where bx kept it.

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
    #: By member of the workspace, the packages its build compiles.
    held: dict[str, frozenset[str]]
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
    return Made(files, held, whole)


def items_of(root: Path, base: str, tip: str) -> list[str]:
    """The commits of the items merged on main's first parents after `base` up to `tip`."""
    said = git(root, "rev-list", "--first-parent", "--parents", f"{base}..{tip}").decode().splitlines()
    return [parent for line in said for parent in line.split()[2:]]


def joined(tip: Made, others: Iterable[Made]) -> set[str]:
    """The packages whose build at `tip` is made of files that no tree of `others` makes it of."""
    others = list(others)
    return {key for key, whole in tip.whole.items() if all(whole != other.whole.get(key) for other in others)}


def forms_of(tree, ws: lane_graph.Workspace) -> dict[str, leg_forms.Form]:
    """The plain build of every package of the workspace the host builds, by package."""
    images = leg_forms.board_images(tree, HOST)
    return {key: leg_forms.Form(SPACE, key, p.name, (), lint=False, plain=True)
            for key, p in ws.packages.items() if p.member and len(p.dirs) == 1 and p.dirs[0] not in images}


def one_of(tip: Made, others: Iterable[Made], packages: set[str], library: set[str]) -> str:
    """The package of `packages` whose build is asked for in the name of them all."""
    if shipped := sorted(library & packages):
        return shipped[0]
    others = list(others)
    changed = {key for key in packages if any(tip.files[key] != other.files.get(key) for other in others)}
    return min(changed or packages, key=lambda key: (-len(tip.held[key] & changed), len(tip.held[key]), key))


class Asked(NamedTuple):
    """What a range asks for: the items it merged, the packages it put together (`joined`), and the one build of them asked for,
    or none, with those of the packages it compiles."""
    items: list[str]
    packages: set[str]
    builds: dict[str, frozenset[str]]
    forms: dict[str, leg_forms.Form]
    stamps: dict[str, str]
    tree: GitTree
    #: the build of `WIDE`, asked for whatever the range put together
    wide: leg_forms.Form

    def names(self) -> list[str]:
        return [self.forms[key].unit_id() for key in self.builds]

    def every(self) -> dict[str, leg_forms.Form]:
        """The builds of the tree the set can ask for, by unit."""
        return {form.unit_id(): form for form in (*self.forms.values(), self.wide)}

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


def asked_of(root: Path, base: str, tip: str) -> Asked:
    """What the range `base`..`tip` of main, or of a candidate on it, asks for; nothing where no `base` is named, since nothing
    says then what was put together."""
    tree = GitTree(root, tip)
    ws = workspace(tree)
    now, forms = made_of(tree), forms_of(tree, ws)
    library = {key for key, form in forms.items() if form.package == LIBRARY}
    if not library:
        raise ValueError(f"no package of the host is named {LIBRARY}")
    items = items_of(root, base, tip) if base else []
    others = [made_of(GitTree(root, rev)) for rev in dict.fromkeys([base, *items])] if base else []
    packages = joined(now, others) & set(forms) if base else set()
    builds = {key: now.held[key] & packages for key in ([one_of(now, others, packages, library)] if packages else [])}
    return Asked(items, packages, builds, forms, now.whole, tree, wide_of(tree, forms))


def ahead(root: Path, base: str, tip: str, find: Callable[[], object] = preflight.find_bx,
          start: Callable[[str, list[str]], object] = os.execv) -> int:
    """Asks for the units of `base`..`tip` in place of this process, or nothing where there is none: a set asked for nothing would
    take a place of the queue's to say so."""
    asked = asked_of(root, base, tip)
    units = [asked.line(asked.forms[key]) for key in asked.builds]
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
    if not asked.packages:
        return "0 package(s) are made of files no item nor main had together"
    ((key, held),) = asked.builds.items()
    return (f"{len(asked.packages)} package(s) are made of files no item nor main had together: {asked.forms[key].unit_id()} "
            f"compiles {len(held)} of them, and the forms after the landing the rest")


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
USES = {"engine": (), "app": ("engine",), LIBRARY: ("engine",), WIDE[0]: ("engine",), "other": (), "tool": ("other",), "meet": ("engine", "other")}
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

        def met(one: dict[str, str], two: dict[str, str], start: dict[str, str]) -> tuple[str, str, str, str]:
            """Main at `start`, then with an item that made `one` of it, then with one cut from `start` that made `two`: those three
            and the second item."""
            first = made(start)
            item, late = made({**start, **one}, first), made({**start, **two}, first)
            held = made({**start, **one}, first, item)
            return first, held, made({**start, **one, **two}, held, late), late

        def asks(one: dict[str, str], two: dict[str, str], start: dict[str, str] | None = None) -> dict[str, list[str]]:
            """What the second landing of `met` asks for: the packages each of its builds is taken for."""
            _, held, tip, _ = met(one, two, start or fixture_tree())
            asked = asked_of(root, held, tip)
            names = {key: form.package for key, form in asked.forms.items()}
            return {names[key]: sorted(names[k] for k in taken) for key, taken in asked.builds.items()}

        engine, app = {"engine/src/lib.rs": "//! new\n"}, {"app/src/lib.rs": "//! new\n"}
        first, held, tip, late = met(engine, app, fixture_tree())
        expect("the items of a range are what its merges brought", items_of(root, held, tip) == [late] and len(items_of(root, first, tip)) == 2)
        # Red if what an author compiled is compiled again, which is every landing on a main that did not move.
        expect("an item put on the main it was cut from asks for nothing", asked_of(root, first, held).packages == set())
        expect("nor does a range of no base", asked_of(root, "", tip).packages == set() and len(asked_of(root, "", tip).forms) == len(USES))
        expect("one that uses what another item changed is asked for", asks(engine, app) == {"app": ["app"]}, asks(engine, app))
        # Red if a range of two landings leaves out what they put together, or asks for what one item changed alone.
        both = asked_of(root, first, tip)
        expect("so is it of the range of both landings, and no more than it", both.names() == ["compile:app"], both.names())
        expect("two items of packages that do not meet ask for nothing", asks(engine, {"tool/src/lib.rs": "//! new\n"}) == {})
        more = {"engine/src/more.rs": "//! more\n"}
        # Red if a landing asks for a build of each package it put together.
        shipped = asks(engine, {**more, **app})
        expect("where the shipped library is one of them it is the one build", shipped == {LIBRARY: ["engine", LIBRARY]}, shipped)
        apart = asks({"tool/src/lib.rs": "//! new\n", **app}, {"other/src/lib.rs": "//! new\n", **engine})
        expect("of those that changed and do not meet one is asked for", apart == {"app": ["app"]}, apart)
        wide = asks({"tool/src/lib.rs": "//! new\n", "other/src/a.rs": "//! a\n"}, {"other/src/lib.rs": "//! new\n"})
        expect("of those that do, the one that compiles the most of them", wide == {"tool": ["other", "tool"]}, wide)
        between = asks(engine, {"other/src/lib.rs": "//! new\n"})
        expect("a package neither item changed is asked for where it uses what both did", between == {"meet": ["meet"]}, between)
        for name, one, two in (("tests", {"engine/tests/a.rs": "//! a\n"}, {"app/tests/b.rs": "//! b\n"}),
                               ("examples", {"engine/examples/a.rs": "//! a\n"}, {"app/src/lib.rs": "//! new\n"}),
                               ("pages of words", {"engine/README.md": "a\n"}, app), ("files of no package", {"docs/a.txt": "a\n"}, app)):
            expect(f"{name} are not what a package is built of", asks(one, two) == {}, asks(one, two))
        expect("a module named tests below the sources is", asks({"engine/src/tests/a.rs": "//! a\n"}, app) == {"app": ["app"]})
        expect("so are its generated sources", asks({"out/engine/a.rs": "//! a\n"}, app) == {"app": ["app"]})
        expect("so is its manifest", asks({"engine/Cargo.toml": fixture_tree()["engine/Cargo.toml"] + "# new\n"}, app) == {"app": ["app"]})
        pinned = asks({"rust-toolchain.toml": "# new\n"}, {**app, "other/src/lib.rs": "//! new\n"})
        expect("a file every package is built by is each one's", pinned == {"other": ["other"]}, pinned)
        image = {**fixture_tree(), leg_forms.LAYERS: '[[form]]\nmanifest = "app/Cargo.toml"\ntarget = "thumbv7m-none-eabi"\n',
                 "app/Cargo.toml": fixture_tree()["app/Cargo.toml"] + '\n[lib]\ncrate-type = ["staticlib"]\n'}
        expect("an image of a board is not built for the host", asks(engine, app, image) == {})
        try:
            asks(engine, app, {path: text.replace(LIBRARY, "renamed") for path, text in fixture_tree().items()})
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
            asks(engine, app, {path: text.replace('name = "host"', 'name = "hosted"') for path, text in fixture_tree().items()})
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

        first, held, tip, late = met(engine, app, fixture_tree())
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
            none = ahead(root, first, held, lambda: "/bx", lambda _program, argv: ran.append(argv))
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
    held = wide_of(tree, forms_of(tree, workspace(tree))).features
    expect("the widest build of this tree holds the features whose code stood uncompiled", {"link-tasks", "config-drive"} <= set(held), held)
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
