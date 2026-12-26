#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- each wire and memory capability of the cooperative engine is
tested in each form its locks take.

    lock_form_gate.py --check [--rev REV]      the table, then what it lacks that no row lists
    lock_form_gate.py --gaps [--rev REV]       every missing cell, as the rows of `ROWS`
    lock_form_gate.py --selftest

## Why

The engine (`wz-capi-coop`) is built under one of several lock forms, and a send, a wait and a
close take other paths in each. A leg names its features by hand, so it is easy for every leg of a
capability to name the same form: each leg of `transport-shm` turned `face-send-places` on, and
three tests of it failed in a build without it that no leg was (2026-12-14). The gates beside this
one count a feature at a time: whether a build compiles each arm of it (`form_coverage_gate`) and
whether a leg turns it on (`nondefault_feature_legs_gate`). A pair of features is in neither.

## What it reads

* **The forms** (`FORMS`): each face's send place apart (`face-places`, the cfg `wz_face_places`),
  one send lock of the session's (`send-lock`, `wz_send_lock`), and one thread (`one-thread`, no
  `threads`). Which one a leg builds is the crate's build script's own answer, run with the
  features, the environment and the dependencies' statements of the leg
  (`leg_forms.Reader.script`). A build of threads that takes no face past the dial role's, or whose
  target has no lock for the faces (`WZ_COOP_VALUE_LOCKS=off`), is none of the three.
* **The capabilities**: the features of the crate that a row `class <feature>` of `ROWS` calls
  `wire` or `memory`. Every feature of the manifest has such a row, so a new one is said to be one
  or not to be.
* **The runs**: the rows of the legs' table (Layer C1bnl) on the crate, and each `cargo test -p
  wz-capi-coop` of run-ci.sh whose words are literal.
* **The tests**: each `#[test]` a target of the crate loads, with its path and the cfgs it stands
  under, its target's `required-features` among them.

## What covers a cell

A run covers a capability in the form it builds when it runs a test the capability brings: one its
filter selects, that its build compiles, and that the same build without the capability, and without
each feature that turns it on, would not. A leg that only names the feature covers nothing, and no
more does one whose filter selects none of its tests.

A cell that cannot be is left out: a capability that needs `threads` in one thread, one that needs
`face-send-places` under the send lock, and one a row `never <capability> <form>` says has nothing
to do there, with why.

## The verdict

A missing cell is a finding unless a row `gap <capability> <form>` lists it. The rows hold the
cells missing when this gate came, each a debt, and only shrink: a listed cell that is covered, or
that is none, is a finding too, as is a `never` a run covers. Each missing cell is printed with what
it lacks: a test (no build of the form compiles one the capability brings), a leg of the form, or a
filter.

## What it does NOT see

Whether a test asserts what the form changes. A test that no cfg ties to the capability it
exercises, which covers nothing here. The runs of the crates above this one, and the workspace's
own (Layer C1), whose features are the union its members ask for.
"""

from __future__ import annotations

import argparse
import re
import shlex
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Iterable, NamedTuple

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import lane_graph  # noqa: E402 -- after the path insert
import leg_forms  # noqa: E402 -- what a leg's build script says
import platform_surface_matrix as surface  # noqa: E402 -- the reader of cfg attributes and modules
import row_table  # noqa: E402 -- the table of legs, and the form of ROWS
from git_tree import GitTree, MemoryTree  # noqa: E402 -- the trees of commits

ENGINE = "wz-capi-coop"
ROWS = "scripts/lib/lock_form_rows.toml"
RUNCI = "scripts/run-ci.sh"
EXIT_PASS, EXIT_FAIL, EXIT_USAGE = 0, 1, 2

THREADS, PLACES = "threads", "face-send-places"
FACE_PLACES, SEND_LOCK, ONE_THREAD = "face-places", "send-lock", "one-thread"
FORMS = (FACE_PLACES, SEND_LOCK, ONE_THREAD)
#: What no build of a form turns on.
EXCLUDES = {FACE_PLACES: frozenset(), SEND_LOCK: frozenset({PLACES}), ONE_THREAD: frozenset({THREADS})}
#: The classes a feature may have: what a link carries, where a row or a payload lies, what the form
#: itself is made of, and anything else.
COUNTED = ("wire", "memory")
CLASSES = (*COUNTED, "lock", "none")

TEST = re.compile(r"#\[\s*(?:[A-Za-z_]\w*::)*test\b[^\]]*\]")
FN = re.compile(r"(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z_]\w*)")
IGNORED = re.compile(r"#\[\s*ignore\b")
MODULE = re.compile(r"\bmod\s+(?:r#)?([A-Za-z_]\w*)\s*\{")


class Test(NamedTuple):
    name: str
    #: the test target that holds it, None for the library
    target: str | None
    trees: tuple[tuple, ...]
    ignored: bool


class Run(NamedTuple):
    """One cargo test of the crate: what it builds and which tests it selects."""
    where: str
    tokens: tuple[str, ...]
    #: the targets it runs: ("*",) every one, ("lib",) the library, else test targets by name
    targets: tuple[str, ...]
    filters: tuple[str, ...]
    skips: tuple[str, ...] = ()
    ignored: bool = False

    def selects(self, t: Test) -> bool:
        return (("*" in self.targets or (t.target or "lib") in self.targets) and t.ignored == self.ignored
                and (not self.filters or any(f in t.name for f in self.filters))
                and not any(s in t.name for s in self.skips))


# -- the tests -------------------------------------------------------------------------------------


def tests_of(src: surface.SourceFile, rel: str, outer: tuple[tuple, ...]) -> list[Test]:
    """The tests of one source of the crate, at rel under its directory, reached under outer."""
    top, _, rest = rel.partition("/")
    parts = rest[:-len(".rs")].split("/")
    target = None
    if top == "tests":
        target, parts = parts[0], parts[1:]
    if parts and parts[-1] in ("lib", "mod", "main"):
        parts = parts[:-1]
    masked = src.masked
    inline = [(m.group(1), *surface.item_span(masked, m.start())) for m in MODULE.finditer(masked)]
    out = []
    for m in TEST.finditer(masked):
        # The attributes of the test's item, above its own and below.
        start = surface._attr_run_start(masked, m.start())
        end = surface._skip_attrs(masked, m.start())
        fn = FN.match(masked, end)
        if fn is None:
            continue
        held = [name for name, a, b in inline if a <= m.start() < b]
        out.append(Test("::".join((*parts, *held, fn.group(1))), target,
                        (*outer, *surface.context_at(src.sites, fn.start())), bool(IGNORED.search(masked[start:end]))))
    return out


def crate_tests(tree, sources: leg_forms.Sources, d: str) -> list[Test]:
    doc = lane_graph.read_toml(tree.text(f"{d}/Cargo.toml") or "")
    needs = {t.get("name"): tuple(("kv", "feature", f) for f in t.get("required-features") or ())
             for t in doc.get("test") or []}
    out: dict[Test, None] = {}
    for path, _, ctx in sources.placed(d):
        # A file a test target loads from another crate is that crate's.
        if not path.startswith(f"{d}/"):
            continue
        for t in tests_of(sources.source(path), path[len(d) + 1:], ctx):
            out[t._replace(trees=(*needs.get(t.target, ()), *t.trees))] = None
    return list(out)


# -- the runs --------------------------------------------------------------------------------------


def table_runs(text: str, package: str) -> list[Run]:
    out = []
    for leg in row_table.legs(row_table.parse(text)):
        if leg.package != package:
            continue
        target = re.fullmatch(r"--test(?:-target)?=(.+)", leg.filter)
        out.append(Run(f"leg {leg.name}", leg.tokens, (target.group(1),) if target else ("*",),
                       () if target or not leg.filter else (leg.filter,),
                       tuple(h for h in leg.handoff.split(",") if h)))
    return out


def lane_runs(text: str, package: str) -> tuple[list[Run], list[str]]:
    """The `cargo test -p <package>` calls of the dispatch script, and where one stands that a word
    the shell computes keeps from being read."""
    out: list[Run] = []
    unread: list[str] = []
    for at, line in _commands(text):
        if line.lstrip().startswith("#") or not re.search(rf"\bcargo test\b.*\s-p {re.escape(package)}(?:\s|$)", line):
            continue
        where = f"{RUNCI}:{at}"
        try:
            words = shlex.split(line, comments=True)
        except ValueError:
            words = ["$"]
        start = next((i + 2 for i, pair in enumerate(zip(words, words[1:])) if pair == ("cargo", "test")), None)
        words = words[start:] if start is not None else ["$"]
        words = words[:next((i for i, w in enumerate(words) if re.match(r"\d*[<>|&;]|\)", w)), len(words))]
        run = None if any("$" in w for w in words) else _run_of(where, words)
        if run is None:
            unread.append(where)
        else:
            # A call of several packages names each feature by its own; this crate's is read bare.
            out.append(run._replace(tokens=tuple(t.removeprefix(f"{package}/") for t in run.tokens)))
    return out, unread


def _commands(text: str) -> Iterable[tuple[int, str]]:
    """(line number, text) of each line, its continuations joined."""
    at, held = 0, ""
    for n, line in enumerate(text.split("\n"), 1):
        at = at or n
        if line.endswith("\\"):
            held += line[:-1] + " "
            continue
        yield at, held + line
        at, held = 0, ""


def _run_of(where: str, words: list[str]) -> Run | None:
    """The run of a call's words after `cargo test`; None with an option this reader does not know."""
    tokens: list[str] = []
    targets: list[str] = []
    filters: list[str] = []
    skips: list[str] = []
    ignored = False
    at = 0
    libtest = False

    def value(word: str) -> str:
        nonlocal at
        _, eq, held = word.partition("=")
        if eq:
            return held
        at += 1
        return words[at] if at < len(words) else ""

    while at < len(words):
        word = words[at]
        flag = word.partition("=")[0]
        if word == "--":
            libtest = True
        elif not word.startswith("-"):
            filters.append(word)
        elif libtest and flag == "--skip":
            skips.append(value(word))
        elif libtest and flag in ("--test-threads", "--format"):
            value(word)
        elif libtest and word == "--ignored":
            ignored = True
        elif word in ("--quiet", "-q", "--nocapture", "--no-fail-fast"):
            pass
        elif libtest:
            return None
        elif flag in ("-p", "--package"):
            value(word)
        elif flag in ("--features", "-F"):
            tokens += [f for f in re.split(r"[ ,]", value(word)) if f]
        elif word == "--no-default-features":
            tokens.append("-default")
        elif word == "--lib":
            targets.append("lib")
        elif flag == "--test":
            targets.append(value(word))
        else:
            return None
        at += 1
    return Run(where, tuple(tokens), tuple(targets) or ("*",), tuple(filters), tuple(skips), ignored)


# -- what a build is ---------------------------------------------------------------------------------


class Build(NamedTuple):
    features: frozenset[str]
    cfgs: frozenset[str]
    #: what the crate's dependencies state to its build script there
    stated: tuple[tuple[str, str], ...] = ()

    @property
    def form(self) -> str | None:
        if THREADS not in self.features:
            return ONE_THREAD
        return FACE_PLACES if "wz_face_places" in self.cfgs else SEND_LOCK if "wz_send_lock" in self.cfgs else None


class Crate:
    """The crate of one tree: its features, its tests and what each leg builds of it."""

    def __init__(self, tree, package: str, work: Path, target: frozenset[str], host: str) -> None:
        spaces = lane_graph.workspaces(tree)
        got = lane_graph.resolve(spaces, package)
        if len(got) != 1:
            raise leg_forms.Unread(f"{package} is {len(got)} packages of the tree, not one")
        self.root, self.key = got[0]
        ws = spaces[self.root]
        self.name = package
        self.dir = ws.packages[self.key].dirs[0]
        top = f"{self.root}/Cargo.toml" if self.root else "Cargo.toml"
        model = lane_graph.feature_model(tree.text(f"{self.dir}/Cargo.toml") or "", tree.text(top) or "")
        if model is None:
            raise leg_forms.Unread(f"the manifest of {package} is not read")
        self.model = model
        sources = leg_forms.Sources(tree)
        self.scripts = leg_forms.Scripts(tree, sources, work, target, host)
        self.reader = leg_forms.Reader(tree, ws, self.scripts)
        self.tests = crate_tests(tree, sources, self.dir)
        #: {feature: every feature of the crate it turns on, itself among them}
        self.turns_on = {f: self._closure([f]) for f in model.features}
        #: where a build was read without what its dependencies state, and why
        self.unstated: dict[str, str] = {}
        self._builds: dict[tuple[str, ...], Build] = {}

    def _closure(self, asked: Iterable[str]) -> frozenset[str]:
        on: set[str] = set()
        stack = list(asked)
        while stack:
            f = stack.pop()
            if f not in on and f in self.model.features:
                on.add(f)
                stack.extend(self.model.features[f])
        return frozenset(on)

    def build(self, run: Run) -> Build:
        tokens = tuple(sorted(set(run.tokens)))
        if tokens not in self._builds:
            form = leg_forms.Form(self.root, self.key, self.name, tokens)
            features = self.reader.sets(form).get(self.key)
            if features is None:
                raise leg_forms.Unread(f"{run.where}: its features are not read")
            stated: tuple[tuple[str, str], ...] = ()
            try:
                stated = self.reader.stated(form, self.key)
                cfgs = self.reader.script(form, self.key)[0]
            except leg_forms.Unread as err:
                # No cfg of a lock is read from a dependency's statement.
                self.unstated[run.where] = str(err)
                cfgs = self._script(features, form.env)
            self._builds[tokens] = Build(features, cfgs, stated)
        return self._builds[tokens]

    def _script(self, features: frozenset[str], env: tuple[str, ...] = (),
                stated: tuple[tuple[str, str], ...] = ()) -> frozenset[str]:
        package = self.reader.package(self.key)
        if package is None or not package.script:
            return frozenset()
        return self.scripts.run(self.dir, package.build_deps, features, env, stated)[0]

    def widest(self, form: str, without: frozenset[str] = frozenset()) -> Build:
        """Every feature a build of the form may name, together, but those left out."""
        features = frozenset(f for f, on in self.turns_on.items() if not on & (EXCLUDES[form] | without))
        return Build(features, self._script(features))

    def testable(self, form: str, feature: str) -> bool:
        """Whether some build of the form compiles a test the feature brings: the widest that leaves
        out each feature the test is compiled without."""
        wide = self.widest(form)
        less = self.widest(form, frozenset({feature}))
        words = {f for f, on in self.turns_on.items() if feature in on} | (wide.cfgs ^ less.cfgs)
        for test in self.tests:
            if words.isdisjoint(_words(test.trees)):
                continue
            build = self.widest(form, frozenset(_words(test.trees, refused=True)))
            if self.holds(test, build) and self.brought([test], build, feature):
                return True
        return False

    def holds(self, test: Test, build: Build) -> bool:
        def atom(name: str, value: str | None) -> bool:
            if name == "feature":
                return value in build.features
            if value is None and name in ("test", "debug_assertions"):
                return True
            word = name if value is None else f'{name}="{value}"'
            return word in self.scripts.target or word in build.cfgs

        return all(leg_forms.truth(t, atom) for t in test.trees)

    def brought(self, tests: Iterable[Test], build: Build, feature: str) -> list[Test]:
        """Of the tests a build compiles, those it would not without the feature."""
        if feature not in build.features:
            return []
        features = frozenset(f for f in build.features if f != feature and feature not in self.turns_on.get(f, ()))
        # What the build script sets for the feature goes with it; its dependencies' statements stay,
        # and are given to both runs: a cfg set for the feature only where a dependency states a word
        # would else be in neither, and its tests be read as standing without the feature.
        on, off = (self._script(some, stated=build.stated) for some in (build.features, features))
        less = Build(features, (build.cfgs - (on - off)) | (off - on), build.stated)
        return [t for t in tests if not self.holds(t, less)]


def _words(trees: Iterable[tuple], refused: bool = False) -> set[str]:
    """The cfgs a place's predicates name, a feature by its name; with refused, the features a
    `not` names."""
    out: set[str] = set()
    stack = [(t, not refused) for t in trees]
    while stack:
        tree, taken = stack.pop()
        if tree[0] in ("all", "any", "not"):
            stack += [(t, taken or tree[0] == "not") for t in tree[1]]
        elif taken and (tree[0] == "kv" and tree[1] == "feature"):
            out.add(tree[2])
        elif taken and not refused:
            out.add(tree[1])
    return out


# -- the table -------------------------------------------------------------------------------------


@dataclass
class Cell:
    #: each run that covers it, with how many tests of the capability it runs
    runs: list[tuple[str, int]] = field(default_factory=list)
    #: why it cannot be, or what it lacks
    never: str = ""
    lacks: str = ""

    @property
    def missing(self) -> bool:
        return not self.runs and not self.never


@dataclass
class Reading:
    #: {capability: (its class, {form: cell})}
    cells: dict[str, tuple[str, dict[str, Cell]]]
    listed: set[tuple[str, str]]
    findings: list[str]
    runs: dict[str | None, int]
    notes: list[str]

    @property
    def gaps(self) -> set[tuple[str, str]]:
        return {(c, f) for c, (_, row) in self.cells.items() for f, cell in row.items() if cell.missing}


class Rows(NamedTuple):
    #: {feature: class}
    classes: dict[str, str]
    #: the gaps listed
    gaps: set[tuple[str, str]]
    #: {(capability, form): why it has nothing to do there}
    nevers: dict[tuple[str, str], str]


def read_rows(text: str, features: Iterable[str]) -> tuple[Rows, list[str]]:
    """The rows of the text of ROWS, and what is wrong with them."""
    classes: dict[str, str] = {}
    listed: set[tuple[str, str]] = set()
    nevers: dict[tuple[str, str], str] = {}
    wrong: list[str] = []
    for row in row_table.parse(text).rows:
        words = row.key.split(" ")
        if words[0] == "class" and len(words) == 2 and row.value in CLASSES:
            classes[words[1]] = row.value
        elif words[0] == "gap" and len(words) == 3 and words[2] in FORMS and not row.value:
            listed.add((words[1], words[2]))
        elif words[0] == "never" and len(words) == 3 and words[2] in FORMS and row.value:
            nevers[words[1], words[2]] = row.value
        else:
            wrong.append(f"ROW {row.key!r} = {row.value!r}: a row is \"class <feature>\" = \"{'|'.join(CLASSES)}\", "
                         f"\"gap <capability> <{'|'.join(FORMS)}>\" = \"\" or \"never <capability> <form>\" = \"<why>\"")
    known = set(features) - {"default"}
    wrong += [f"UNCLASSED {f}: say in {ROWS} what it is: \"class {f}\" = \"{'|'.join(CLASSES)}\""
              for f in sorted(known - set(classes))]
    wrong += [f"STALE class {f}: the manifest declares no such feature" for f in sorted(set(classes) - known)]
    return Rows({f: c for f, c in classes.items() if f in known}, listed, nevers), wrong


def judge(crate: Crate, runs: list[Run], rows: Rows) -> Reading:
    listed = rows.gaps
    counted = {f: c for f, c in sorted(rows.classes.items()) if c in COUNTED}
    cells = {f: (c, {form: Cell() for form in FORMS}) for f, c in counted.items()}
    built: dict[tuple[str, str], int] = {}
    tally: dict[str | None, int] = {form: 0 for form in (*FORMS, None)}
    held: dict[Build, list[Test]] = {}
    for run in runs:
        build = crate.build(run)
        tally[build.form] += 1
        if build.form is None:
            continue
        if build not in held:
            held[build] = [t for t in crate.tests if crate.holds(t, build)]
        tests = [t for t in held[build] if run.selects(t)]
        for f in counted:
            if f in build.features:
                built[f, build.form] = built.get((f, build.form), 0) + 1
                if got := crate.brought(tests, build, f):
                    cells[f][1][build.form].runs.append((run.where, len(got)))
    for form in FORMS:
        for f, (_, row) in cells.items():
            if needs := crate.turns_on[f] & EXCLUDES[form]:
                row[form].never = f"it needs {', '.join(sorted(needs))}"
            elif row[form].missing and (f, form) in rows.nevers:
                row[form].never = rows.nevers[f, form]
            elif row[form].missing:
                row[form].lacks = (
                    "a test: no build of this form compiles one that it brings" if not crate.testable(form, f)
                    else f"a filter: {built[f, form]} run(s) build it here and run none of its tests" if (f, form) in built
                    else "a leg: no run builds it here")
    out = Reading(cells, listed, [], tally, [])
    out.findings += [f"NEW gap {f} {form}: the capability lacks {cells[f][1][form].lacks}"
                     for f, form in sorted(out.gaps - listed)]
    for f, form in sorted(listed - out.gaps):
        cell = cells[f][1][form] if f in cells else None
        why = ("the feature is no wire or memory capability" if cell is None else
               cell.never or f"{cell.runs[0][0]} covers it")
        out.findings.append(f"STALE gap {f} {form}: {why}; take the row out of {ROWS}")
    out.findings += [f"STALE never {f} {form}: " + (f"{cells[f][1][form].runs[0][0]} covers it" if f in cells else
                                                    "the feature is no wire or memory capability")
                     for f, form in sorted(rows.nevers) if f not in cells or cells[f][1][form].runs]
    return out


def read(tree, package: str = ENGINE) -> Reading:
    runs = table_runs(tree.text(row_table.LEGS_TABLE) or "", package)
    more, unread = lane_runs(tree.text(RUNCI) or "", package)
    host = next(x[6:] for x in leg_forms.rustc("-vV").splitlines() if x.startswith("host: "))
    with tempfile.TemporaryDirectory(prefix="wz-lock-forms-") as work:
        crate = Crate(tree, package, Path(work), frozenset(leg_forms.rustc("--print", "cfg").split("\n")) - {""}, host)
        rows, wrong = read_rows(tree.text(ROWS) or "", crate.model.features)
        out = judge(crate, runs + more, rows)
    out.findings = wrong + out.findings
    out.notes += [f"not read, a word of it is computed: {where}" for where in unread]
    out.notes += [f"read without its dependencies' statements: {where}: {why}" for where, why in crate.unstated.items()]
    return out


def lines(r: Reading) -> list[str]:
    out = [f"lock-form: {len(r.cells)} capability(ies) in {len(FORMS)} form(s); runs: "
           + ", ".join(f"{r.runs[f]} {f}" for f in FORMS) + f", {r.runs[None]} of another form; "
           f"{len(r.gaps)} cell(s) missing, {len(r.listed)} listed; {len(r.findings)} finding(s)"]
    width = max((len(f) for f in r.cells), default=0)

    def said(cell: Cell) -> str:
        return "-" if cell.never else "MISSING" if cell.missing else f"{len(cell.runs)} run(s)"

    out.append(f"  {'':{width}}  {'class':6}  " + "  ".join(f"{f:11}" for f in FORMS).rstrip())
    out += [(f"  {f:{width}}  {c:6}  " + "  ".join(f"{said(row[form]):11}" for form in FORMS)).rstrip()
            for f, (c, row) in r.cells.items()]
    out += [f"  listed: {f} {form} lacks {r.cells[f][1][form].lacks}" for f, form in sorted(r.gaps & r.listed)]
    out += [f"  note: {n}" for n in r.notes]
    return out + [f"  {f}" for f in r.findings]


def check(tree) -> int:
    try:
        got = read(tree)
    except (leg_forms.Unread, ValueError) as err:
        print(f"lock-form: FAIL -- {err}")
        return EXIT_FAIL
    print("\n".join(lines(got)))
    return EXIT_FAIL if got.findings else EXIT_PASS


# -- the selftest ------------------------------------------------------------------------------------


#: An engine in small, whose build script gives the locks' cfgs as the crate's does.
FIXTURE = {
    "Cargo.toml": '[workspace]\nmembers = ["e"]\n',
    "Cargo.lock": 'version = 3\n\n[[package]]\nname = "e"\nversion = "0.1.0"\n',
    "e/Cargo.toml": ('[package]\nname = "e"\nversion = "0.1.0"\n\n[features]\ndefault = ["threads", "face-send-places"]\n'
                     'threads = []\nface-send-places = []\nlisten = []\nshm = []\nshm-more = ["shm"]\nquiet = []\n'
                     'runs = ["threads"]\nholds = ["face-send-places"]\ntls = []\njoins = []\n\n'
                     '[[test]]\nname = "sealed"\nrequired-features = ["tls"]\n'),
    "e/build.rs": ('fn set(f: &str) -> bool {\n    std::env::var_os(format!("CARGO_FEATURE_{f}")).is_some()\n}\n'
                   'fn main() {\n    let off = std::env::var("E_LOCKS").is_ok_and(|w| w == "off");\n'
                   '    if set("THREADS") && set("LISTEN") && !off {\n'
                   '        let places = set("FACE_SEND_PLACES");\n'
                   '        println!("cargo:rustc-cfg={}", if places { "wz_face_places" } else { "wz_send_lock" });\n'
                   '    }\n    if set("JOINS") {\n        println!("cargo:rustc-cfg=joined");\n    }\n}\n'),
    "e/src/lib.rs": '#[cfg(test)]\nmod tests;\n',
    "e/src/tests.rs": ('mod put {\n    #[test]\n    fn plain() {}\n}\n#[cfg(feature = "shm")]\nmod shared;\n'
                       '#[cfg(all(feature = "runs", wz_face_places))]\n#[test]\nfn a_run() {}\n'
                       '#[cfg(all(joined, not(feature = "shm")))]\n#[test]\nfn a_join() {}\n'
                       '#[cfg(feature = "holds")]\n#[test]\n#[ignore = "by hand"]\nfn held() {}\n'),
    "e/src/tests/shared.rs": ('#[test]\nfn a_buffer() {}\nmod by_name {\n    #[test]\n    #[should_panic]\n'
                              '    fn a_slice() {}\n}\n'),
    "e/tests/sealed.rs": "#[test]\nfn a_link() {}\n",
}
FIXTURE_ROWS = {"class face-send-places": "lock", "class holds": "wire", "class joins": "wire",
                "class listen": "lock", "class quiet": "none", "class runs": "wire", "class shm": "memory",
                "class shm-more": "none", "class threads": "lock", "class tls": "wire"}


def selftest() -> None:
    def rows(classes: dict[str, str] = FIXTURE_ROWS, **gaps: str) -> str:
        held = {**classes, **{f"gap {f.replace('_', '-')} {form}": "" for f, listed in gaps.items()
                                   for form in listed.split()}}
        return row_table.render(row_table.Table(("# rows",), tuple(row_table.Row(k, held[k]) for k in sorted(held))))

    def reading(legs: list[str], text: str = rows(), runci: str = "", files: dict[str, str] | None = None) -> Reading:
        return read(MemoryTree({**FIXTURE, row_table.LEGS_TABLE: row_table.legs_text(legs), ROWS: text, RUNCI: runci,
                                **(files or {})}), "e")

    def covered(r: Reading) -> dict[str, set[str]]:
        return {f: {form for form, cell in row.items() if cell.runs} for f, (_, row) in r.cells.items()}

    # The case this gate came for: every leg of the capability turns the faces' places on, beside legs
    # of the other two forms that do not name it. Red if a form is read from a leg's words (the first
    # leg has both locks' features from the default set) or if a leg of a form covers what it lacks.
    places = ["e|hook|listen,shm|tests::shared::|", "e|hook|-default,threads,listen||", "e|hook|-default||"]
    got = reading(places)
    assert covered(got)["shm"] == {FACE_PLACES}, lines(got)
    assert {("shm", SEND_LOCK), ("shm", ONE_THREAD)} <= got.gaps, got.gaps
    assert [f for f in got.findings if " shm " in f] == [
        "NEW gap shm one-thread: the capability lacks a leg: no run builds it here",
        "NEW gap shm send-lock: the capability lacks a leg: no run builds it here"], got.findings
    # One leg of each, through a feature that turns it on, closes it.
    got = reading([*places, "e|hook|-default,threads,listen,shm-more|tests::shared::|",
                   "e|lane|-default,shm|shared::by_name::|"])
    assert covered(got)["shm"] == set(FORMS) and not [f for f in got.findings if " shm " in f], lines(got)
    assert got.cells["shm"][1][FACE_PLACES].runs[0][1] == 2 and got.cells["shm"][1][ONE_THREAD].runs[0][1] == 1

    # A leg that names the capability and runs none of its tests covers nothing, and neither does one
    # that hands them off.
    for leg in ("e|hook|-default,shm|tests::put::|", "e|hook|-default,shm|tests::shared::|tests::shared::a_buffer,a_slice"):
        got = reading([leg])
        assert covered(got)["shm"] == set(), lines(got)
        assert got.cells["shm"][1][ONE_THREAD].lacks.startswith("a filter: 1 run(s)"), lines(got)

    # A build of threads with no face past the dial's, or whose environment keeps the locks, is of no
    # form counted.
    got = reading(["e|hook|shm||", "e|hook|@env:E_LOCKS=off,listen,shm||"])
    assert covered(got)["shm"] == set() and got.runs[None] == 2, lines(got)

    # A cell the capability's own needs rule out is none; a test that stands in one form only leaves the
    # others lacking a test; one run by hand is no plain run's.
    got = reading(["e|hook|listen,runs,holds||"])
    assert got.cells["runs"][1][ONE_THREAD].never == "it needs threads", lines(got)
    assert got.cells["holds"][1][SEND_LOCK].never == "it needs face-send-places", lines(got)
    assert got.cells["runs"][1][SEND_LOCK].lacks.startswith("a test:"), lines(got)
    assert {f for f, on in covered(got).items() if on} == {"runs"} and covered(got)["runs"] == {FACE_PLACES}, lines(got)

    # A test under a cfg the build script sets for the capability is the capability's.
    got = reading(["e|hook|-default,joins||"])
    assert covered(got)["joins"] == {ONE_THREAD}, lines(got)
    # One compiled only without another capability is lacked by a leg and not by the sources.
    assert got.cells["joins"][1][SEND_LOCK].lacks.startswith("a leg:"), lines(got)

    # So is one under a cfg the script sets for the capability where a dependency states a word. Red
    # where the script is asked what the capability brings without the words its dependencies state.
    walks = {
        "Cargo.toml": '[workspace]\nmembers = ["c", "e"]\n',
        "Cargo.lock": ('version = 3\n\n[[package]]\nname = "c"\nversion = "0.1.0"\n\n'
                       '[[package]]\nname = "e"\nversion = "0.1.0"\ndependencies = [\n "c",\n]\n'),
        "c/Cargo.toml": '[package]\nname = "c"\nversion = "0.1.0"\nlinks = "c"\n',
        "c/build.rs": 'fn main() {\n    println!("cargo:walks=1");\n}\n',
        "c/src/lib.rs": "",
        "e/Cargo.toml": FIXTURE["e/Cargo.toml"].replace("[features]", '[dependencies]\nc = { path = "../c" }\n\n[features]'),
        "e/build.rs": FIXTURE["e/build.rs"].replace(
            'if set("JOINS")', 'if set("JOINS") && std::env::var("DEP_C_WALKS").is_ok_and(|w| w == "1")'),
    }
    got = reading(["e|hook|-default,joins||"], files=walks)
    assert covered(got)["joins"] == {ONE_THREAD} and not got.notes, lines(got)
    got = reading(["e|hook|-default,joins||"], files={**walks, "c/build.rs": walks["c/build.rs"].replace("=1", "=0")})
    assert covered(got)["joins"] == set(), lines(got)

    # A test target's required features bring its tests, where the leg runs the target.
    got = reading(["e|hook|-default,tls|--test=sealed|", "e|hook|-default,threads,listen,tls|tests::put::|"])
    assert covered(got)["tls"] == {ONE_THREAD}, lines(got)

    # The lanes' own calls are runs, --ignored ones of the tests run by hand; one the shell computes
    # is said and not counted.
    # Its words apart, since a command written out is read as one of this workspace's (prose_feature_gate).
    run, bare, on = "cargo test -p e", "--no-default-features", "--features"
    script = (f"lane() {{\n    # {run} {bare} {on} shm\n    {run} {bare} \\\n        {on} threads,listen,shm "
              f"--lib tests::shared:: --quiet\n    {run} {on} e/listen,holds -- --ignored --test-threads=1 > log\n"
              f'    {run} {bare} {on} shm -- "${{filters[@]}}"\n    {run}2 --lib\n}}\n')
    got = reading([], runci=script)
    assert {f: on for f, on in covered(got).items() if on} == {"shm": {SEND_LOCK}, "holds": {FACE_PLACES}}, lines(got)
    assert got.notes == [f"not read, a word of it is computed: {RUNCI}:6"], got.notes
    assert _run_of("x", ["--tests"]) is None and _run_of("x", ["a::", "--", "--skip", "b", "c"]) == Run(
        "x", (), ("*",), ("a::", "c"), ("b",))

    # Listed gaps pass; a listed cell that is covered, ruled out or of no capability is stale.
    every = {**dict.fromkeys(("joins", "shm", "tls"), " ".join(FORMS)), "runs": "face-places send-lock",
             "holds": "face-places one-thread"}
    got = reading([], rows(**every))
    assert not got.findings and len(got.gaps) == len(got.listed) == 13, lines(got)
    got = reading(["e|hook|-default,shm||"], rows(**{**every, "holds": " ".join(FORMS), "quiet": "send-lock"}))
    assert [f.split(":")[0] for f in got.findings] == [
        "STALE gap holds send-lock", "STALE gap quiet send-lock", "STALE gap shm one-thread"], got.findings

    # A cell a row says has nothing to do there is none, until a run covers it.
    text = rows({**FIXTURE_ROWS, "never shm one-thread": "it moves nothing"})
    assert reading([], text).cells["shm"][1][ONE_THREAD].never == "it moves nothing"
    got = reading(["e|hook|-default,shm||"], text)
    assert covered(got)["shm"] == {ONE_THREAD}
    assert [f for f in got.findings if f.startswith("STALE")] == [
        "STALE never shm one-thread: leg e:*:0 covers it"], got.findings

    # A feature with no class is a finding, as is a class of no feature and a row that is neither.
    wrong = {**FIXTURE_ROWS, "class gone": "none", "class tls": "link"}
    del wrong["class quiet"]
    said = [f.split(":")[0] for f in reading([], rows(wrong)).findings if not f.startswith("NEW")]
    assert said == ["ROW 'class tls' = 'link'", "UNCLASSED quiet", "UNCLASSED tls", "STALE class gone"], said


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="lock_form_gate.py", description=__doc__.split("\n\n")[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--gaps", action="store_true", help="print every missing cell as a row of " + ROWS)
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--rev", default="HEAD")
    ap.add_argument("--root", type=Path, default=ROOT)
    try:
        args = ap.parse_args(argv)
    except SystemExit as exit_:
        return EXIT_USAGE if exit_.code else EXIT_PASS
    if args.selftest:
        selftest()
        print("lock-form selftest: OK")
        return EXIT_PASS
    tree = GitTree(args.root.resolve(), args.rev)
    if args.check:
        return check(tree)
    for f, form in sorted(read(tree).gaps):
        print(f'"gap {f} {form}" = ""')
    return EXIT_PASS


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
