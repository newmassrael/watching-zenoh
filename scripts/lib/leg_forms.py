# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the feature forms a change has to be compiled in before it lands,
read from the table of legs: the mode `forms` of `nondefault_legs.py`.

    nondefault_legs.py forms --range <base>..<tip>    what the commits since the merge base changed
    nondefault_legs.py forms <file>...                every line of the files, as HEAD holds them, and
                                                      no use elsewhere: what changed is not known
    leg_forms.py --selftest                           the reading, over a fixture repository

Each line that is no comment is one command; run them all. The order is by how many conditions a
form is the first to answer, so a run cut short has read the most it could.

## Why

No lane runs before a landing (docs/design/two-tier-verification.md, section 11), so what a change
is compiled in is what its author runs. A form picked by hand misses the one that counts: a method
that no form its author built used was removed, and its one use stood under a cfg the crate's build
script sets for two features together, which none of those forms turned on.

## What a change asks

Conditions: the cfg predicates one place in a crate stands under, those of the attributes around it
and of the `mod` items its file is reached by. A change asks for the condition of:

* every line of code it adds or changes, and the code on either side of one it removes;
* every use of an item whose interface it changes or removes: the signature of a function, a
  constant, a static, a type alias or a module, and the whole of a struct, an enum, a union, a trait
  or a macro, the attributes on it among them. A use is read by name, where the item can be named:
  its module and those below, its package (`pub(..)`), or every package that depends on it (`pub`);
  a function's, where the name is called or is the end of a path. So a public name many items
  share asks for more than the change needs. An item a change adds has no use but the lines the
  change wrote.

The legs whose filter names the changed module are not the answer: they say where its tests run,
and the use that breaks stands in another module, under a cfg the module itself does not name.

## What answers it

The plain build of each package that holds a condition, and each leg of that package. A form's
features are `lane_graph.feature_sets`'s, in each package it builds, which may hold more than cargo
turns on and never less. A cfg that is no feature is the target's (`rustc --print cfg`) or the build
script's, and the script itself says it: `rustc` compiles it and it is run with the features, the
environment words and the dependencies' statements (`DEP_*`) of the form, as cargo runs it. A form
answers a condition of another package than its own only outside that package's tests and the targets
beside its library, which no dependent compiles.

The plain build of each changed package is always taken; then the form that answers the most
conditions still open, the fewest tokens among equals, until none answers one.

## What is said and not decided

* NO FORM: a condition no form answers, with its place: a target's, or a combination no leg builds.
* UNKNOWN: one whose cfgs no form could read, for the build script behind it is UNREAD: it needs
  more than rustc (build dependencies, a file outside its modules) or it refused the form.
* UNPLACED: a changed source no target's modules load.

An item left without a use in some form, which the compiler warns of, is seen only in the forms
taken. Whether a form compiles is the compiler's to say.
"""

from __future__ import annotations

import contextlib
import io
import os
import posixpath
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath
from typing import Iterable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lane_graph  # noqa: E402 -- after the path insert
import platform_surface_matrix as surface  # noqa: E402 -- the reader of cfg attributes and modules
import row_table  # noqa: E402 -- the table of legs
from git_tree import Fixture, GitError, GitTree, MemoryTree, git  # noqa: E402 -- the trees of commits

DEFINES = re.compile(r"\b(fn|struct|enum|union|trait|type|const|static|mod|macro_rules!)\s+"
                     r"(?:mut\s+)?(?:r#)?([A-Za-z_]\w*)")
#: What follows const in a const fn, and no item's name.
NO_NAME = frozenset({"_", "fn", "unsafe", "extern", "async"})
#: The items whose body is their interface: a change inside one changes what its uses compile to.
WHOLE = frozenset({"struct", "enum", "union", "trait", "macro_rules!"})
BLOCK = re.compile(r"\b((?:impl\b|trait\s)[^{};]*)\{")
IMPL_FOR = re.compile(r"\bfor\s+(?!<)")
HUNK = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")


class Unread(ValueError):
    """A build script this reader cannot run; the message says why."""


class Change(NamedTuple):
    """The lines of one source a change removed (of the base) and added (of the tip), and the
    lines of the tip beside a removal."""
    old: frozenset[int]
    new: frozenset[int]
    beside: frozenset[int] = frozenset()


@dataclass(frozen=True)
class Condition:
    """The predicates a place stands under, in the package of the directory; own when only a build
    of that package's tests or of a target beside its library compiles it."""
    package: str
    own: bool
    trees: frozenset[tuple]


@dataclass(frozen=True)
class Form:
    root: str
    key: str
    package: str
    tokens: tuple[str, ...]
    legs: tuple[str, ...] = ()

    @property
    def default(self) -> bool:
        return "-default" not in self.tokens

    @property
    def env(self) -> tuple[str, ...]:
        return tuple(t[len("@env:"):] for t in self.tokens if t.startswith("@env:"))

    @property
    def features(self) -> tuple[str, ...]:
        return tuple(t for t in self.tokens if t != "-default" and not t.startswith("@"))

    def command(self) -> str:
        manifest = f"{self.root}/Cargo.toml" if self.root else "Cargo.toml"
        env = f"env {' '.join(self.env)} " if self.env else ""
        return (f"bx -- {env}cargo clippy --manifest-path {manifest} -p {self.package}"
                + ("" if self.default else " --no-default-features")
                + (f" --features {','.join(self.features)}" if self.features else "")
                + " --all-targets -- -D warnings")


# -- what a change touches --------------------------------------------------------------------------


def changes(diff: str) -> dict[str, Change]:
    """{path: its changed lines} of the Rust sources of a "git diff -U0 --no-renames"."""
    out: dict[str, Change] = {}
    old: set[int] = set()
    new: set[int] = set()
    beside: set[int] = set()
    path = None

    def keep() -> None:
        if path is not None and path.endswith(".rs"):
            out[path] = Change(frozenset(old), frozenset(new), frozenset(beside))

    for line in diff.splitlines():
        if line.startswith("diff --git "):
            keep()
            path, old, new, beside = None, set(), set(), set()
        elif line.startswith("--- a/"):
            path = line[6:].split("\t")[0]
        elif line.startswith("+++ b/"):
            path = line[6:].split("\t")[0]
        else:
            m = HUNK.match(line)
            if m:
                a, b, c, d = (int(g) if g is not None else 1 for g in m.groups())
                old.update(range(a, a + b))
                new.update(range(c, c + d))
                if not d:
                    beside.update((c, c + 1))
    keep()
    return out


class Defined(NamedTuple):
    """An item of a source: what its uses read of it lies on the lines first to last."""
    name: str
    function: bool
    #: where a use of it can stand: "pub" in every dependent, "crate" in its package, "" in its
    #: module and the ones below
    reach: str
    first: int
    last: int


def definitions(src: surface.SourceFile) -> list[Defined]:
    """The items of a source a place elsewhere can name. Left out: an item of a test module, which
    its own file alone names, and a method of an impl of a trait, whose name is the trait's."""
    masked = src.masked
    bodies = [(m.start(), m.end() - 1, surface._close_bracket(masked, m.end() - 1), m.group(1))
              for m in BLOCK.finditer(masked)]
    tests = [s.span for s in src.sites if s.tree == ("id", "test")]
    out: list[Defined] = []
    for m in DEFINES.finditer(masked):
        kind, name = m.groups()
        if name in NO_NAME or any(a <= m.start() < b for a, b in tests):
            continue
        within = [(start, head) for start, a, b, head in bodies if a < m.start() < b]
        head_at, head = max(within, default=(0, ""))
        if head.startswith("impl") and IMPL_FOR.search(head):
            continue
        line = masked.rfind("\n", 0, m.start()) + 1
        said = masked[line:m.start()]
        if head and not head.startswith("impl"):
            # A trait's item is as visible as the trait.
            said = masked[masked.rfind("\n", 0, head_at) + 1:head_at] + head
        if re.search(r"\bpub\s*\(", said):
            reach = "crate"
        else:
            reach = "pub" if kind == "macro_rules!" or re.search(r"\bpub\b", said) else ""
        start = surface._attr_run_start(masked, line)
        while start < len(masked) and masked[start].isspace():
            start += 1
        if kind in WHOLE:
            end = surface.item_span(masked, line)[1]
        else:
            depth, end = 0, len(masked)
            for i in range(m.end(), len(masked)):
                c = masked[i]
                if c in "([":
                    depth += 1
                elif c in ")]":
                    depth -= 1
                elif c in "{;" and depth <= 0:
                    end = i
                    break
        first = masked.count("\n", 0, start) + 1
        out.append(Defined(name, kind == "fn", reach, first, first + masked.count("\n", start, end)))
    return out


class Use(NamedTuple):
    """Where the uses of a changed item are looked for: in the sources under the path prefix, as
    the word the pattern reads."""
    name: str
    pattern: str
    prefix: str
    #: whether the packages that depend on the item's may name it
    dependents: bool


def uses_of(src: surface.SourceFile, path: str, package: str, lines: frozenset[int]) -> set[Use]:
    """What has to be looked for of the items of a source whose interface holds one of the lines."""
    out: set[Use] = set()
    for item in definitions(src):
        if not any(item.first <= n <= item.last for n in lines):
            continue
        word = re.escape(item.name)
        pattern = rf"(?:\b{word}\s*(?:\(|::\s*<)|::\s*{word}\b)" if item.function else rf"\b{word}\b"
        if item.reach:
            out.add(Use(item.name, pattern, f"{package}/" if package else "", item.reach == "pub"))
        else:
            stem = path[:-len(".rs")]
            below = posixpath.dirname(path) if posixpath.basename(path) in ("lib.rs", "main.rs", "mod.rs") else stem
            out.add(Use(item.name, pattern, path, False))
            out.add(Use(item.name, pattern, f"{below}/", False))
    return out


class Sources:
    """The Rust sources of one tree, each read and masked once, and the modules of its packages."""

    def __init__(self, tree) -> None:
        self.tree = tree
        self._read: dict[str, surface.SourceFile] = {}

    def has(self, path: str) -> bool:
        return posixpath.normpath(path) in self.tree.entries

    def source(self, path: str) -> surface.SourceFile:
        path = posixpath.normpath(path)
        if path not in self._read:
            self._read[path] = surface.source(self.tree.text(path) or "", PurePosixPath(path))  # type: ignore[arg-type]
        return self._read[path]

    def placed(self, d: str) -> list[tuple[str, bool, tuple[tuple, ...]]]:
        """(source, whether a target beside the library loads it, the predicates its modules are
        under) of every source a target of the package in d loads."""
        out: list[tuple[str, bool, tuple[tuple, ...]]] = []
        prefix = f"{d}/" if d else ""
        lib = f"{prefix}src/lib.rs"
        roots = {p for p in lane_graph.package_targets_of(self.tree, d)[1] if self.has(p)}
        roots |= {p for p in self.tree.under(d) if p in (lib, f"{prefix}src/main.rs")
                  or re.fullmatch(re.escape(prefix) + r"src/bin/(?:[^/]+\.rs|[^/]+/main\.rs)", p)}
        for root in sorted(roots):
            files, _ = surface.walk(PurePosixPath(root), lambda p: self.source(str(p)),  # type: ignore[arg-type]
                                    lambda p: self.has(str(p)))
            beside = root != lib and not (lib not in roots and "/src/" in root)
            out += [(str(src.path), beside, ctx) for src, ctx in files]
        return out


def conditions(tree, sources: Sources, dirs: Iterable[str], uses: set[Use], touched: dict[str, frozenset[int]]
               ) -> tuple[dict[Condition, str], set[str]]:
    """{condition: the first place that asks for it} of the touched lines and of the uses looked for
    in the packages of dirs, and the touched sources a target of theirs loads."""
    out: dict[Condition, str] = {}
    reached: set[str] = set()
    patterns: dict[tuple[str, ...], re.Pattern[str]] = {}

    def finder(path: str) -> re.Pattern[str] | None:
        here = tuple(sorted({u.pattern for u in uses if u.dependents or path.startswith(u.prefix)}))
        if here and here not in patterns:
            patterns[here] = re.compile("|".join(here))
        return patterns.get(here)

    def holds(path: str) -> bool:
        found = finder(path) if path.endswith(".rs") else None
        return path in touched or bool(found and found.search(tree.text(path) or ""))

    for d in sorted(dirs):
        wanted = {p for p in tree.under(d) if holds(p)}
        if not wanted:
            continue
        for path, beside, ctx in sources.placed(d):
            if path not in wanted:
                continue
            src = sources.source(path)
            spots: set[int] = set()
            if path in touched:
                reached.add(path)
                starts = [0] + [i + 1 for i, c in enumerate(src.masked) if c == "\n"]
                gates = {s.line: s.span[0] for s in src.sites}
                for n in touched[path]:
                    if not 1 <= n <= len(starts):
                        continue
                    end = starts[n] - 1 if n < len(starts) else len(src.masked)
                    code = src.masked[starts[n - 1]:end]
                    if code.strip():
                        spots.add(starts[n - 1] + len(code) - len(code.lstrip()))
                    if n in gates:
                        spots.add(gates[n])
            found = finder(path)
            if found is not None:
                spots.update(m.start() for m in found.finditer(src.masked))
            for pos in sorted(spots):
                trees = frozenset((*ctx, *surface.context_at(src.sites, pos)))
                out.setdefault(Condition(d, beside, trees), f"{path}:{src.masked.count(chr(10), 0, pos) + 1}")
    return out, reached


# -- what a form compiles ------------------------------------------------------------------------------


def truth(tree: tuple, atom) -> bool | None:
    """Whether a predicate holds, None where an atom that decides it is unknown."""
    tag = tree[0]
    if tag == "not":
        inner = truth(tree[1][0], atom)
        return None if inner is None else not inner
    if tag in ("all", "any"):
        values = [truth(a, atom) for a in tree[1]]
        decides = tag == "any"
        if decides in values:
            return decides
        return None if None in values else not decides
    return atom(tree[1], tree[2] if tag == "kv" else None)


@dataclass
class Scripts:
    """The build scripts of one tree, each compiled once and run once for what it is given."""
    tree: object
    sources: Sources
    work: Path
    target: frozenset[str]
    host: str
    _built: dict[str, tuple[Path, Path] | Unread] = field(default_factory=dict)
    _ran: dict[tuple, tuple[frozenset[str], dict[str, str]] | Unread] = field(default_factory=dict)

    def build(self, d: str, build_deps: bool) -> tuple[Path, Path]:
        if d not in self._built:
            try:
                self._built[d] = self._build(d, build_deps)
            except Unread as err:
                self._built[d] = err
        got = self._built[d]
        if isinstance(got, Unread):
            raise got
        return got

    def _build(self, d: str, build_deps: bool) -> tuple[Path, Path]:
        if build_deps:
            raise Unread("it has build dependencies")
        root = f"{d}/build.rs"
        files, _ = surface.walk(PurePosixPath(root), lambda p: self.sources.source(str(p)),  # type: ignore[arg-type]
                                lambda p: self.sources.has(str(p)))
        home = self.work / str(len(self._built))
        for src, _ctx in files:
            place = home / str(src.path)
            place.parent.mkdir(parents=True, exist_ok=True)
            place.write_text(src.text, encoding="utf-8")
        program = home / "build-script"
        (home / "out").mkdir(parents=True, exist_ok=True)
        try:
            done = subprocess.run(["rustc", "--edition", "2021", "--cap-lints", "allow", "--crate-name",
                                   "build_script_build", "-o", str(program), str(home / root)],
                                  capture_output=True, text=True, check=False)
        except OSError as err:
            raise Unread(f"rustc did not start: {err}") from err
        if done.returncode:
            said = next((x for x in done.stderr.splitlines() if x.startswith("error")), "rustc failed")
            raise Unread(f"rustc alone does not build it: {said}")
        return program, home / d

    def run(self, d: str, build_deps: bool, features: frozenset[str], env: tuple[str, ...],
            stated: tuple[tuple[str, str], ...]) -> tuple[frozenset[str], dict[str, str]]:
        """The cfgs a script sets, and its statements to the packages that depend on it."""
        key = (d, features, env, stated)
        if key not in self._ran:
            try:
                self._ran[key] = self._run(d, build_deps, features, env, stated)
            except Unread as err:
                self._ran[key] = err
        got = self._ran[key]
        if isinstance(got, Unread):
            raise got
        return got

    def _run(self, d: str, build_deps: bool, features: frozenset[str], env: tuple[str, ...],
             stated: tuple[tuple[str, str], ...]) -> tuple[frozenset[str], dict[str, str]]:
        program, home = self.build(d, build_deps)
        given = {k: os.environ[k] for k in ("PATH", "HOME") if k in os.environ}
        given.update({"CARGO_MANIFEST_DIR": str(home), "OUT_DIR": str(program.parent / "out"), "PROFILE": "debug",
                      "TARGET": self.host, "HOST": self.host, "CARGO_PKG_VERSION": "0.0.0", "CARGO_PKG_NAME": home.name})
        values: dict[str, list[str]] = {}
        for line in self.target:
            name, eq, value = line.partition("=")
            values.setdefault(name, []).extend([value.strip('"')] if eq else [])
        given.update({f"CARGO_CFG_{k.upper()}": ",".join(sorted(v)) for k, v in values.items()})
        given.update({f"CARGO_FEATURE_{f.upper().replace('-', '_')}": "1" for f in features
                      if "/" not in f and ":" not in f})
        given.update(stated)
        given.update(tuple(w.split("=", 1)) for w in env)  # type: ignore[arg-type]
        done = subprocess.run([str(program)], cwd=home, env=given, capture_output=True, text=True, check=False)
        if done.returncode:
            said = next((x for x in done.stderr.splitlines() if x.strip() and not x.startswith("thread ")),
                        f"exit {done.returncode}")
            raise Unread(f"it refused the form: {said.strip()[:160]}")
        cfgs: set[str] = set()
        says: dict[str, str] = {}
        for line in done.stdout.splitlines():
            m = re.match(r"cargo::?(?:metadata=)?([A-Za-z0-9_-]+)=(.*)$", line)
            if m and m.group(1) == "rustc-cfg":
                cfgs.add(m.group(2).strip())
            elif m and not m.group(1).startswith(("rustc-", "rerun-", "warning")):
                says[m.group(1)] = m.group(2)
        return frozenset(cfgs), says


class Package(NamedTuple):
    d: str
    links: str | None
    script: bool
    build_deps: bool
    model: lane_graph.FeatureModel | None

    def needs(self, features: frozenset[str]) -> frozenset[str]:
        """The packages of the normal dependencies a build with these features turns on, whose
        statements cargo hands its build script: an optional one is none where only another package
        of the build asks for it, and an item of it with a `?` turns nothing on."""
        if self.model is None:
            return frozenset()
        named = {item[4:] for items in self.model.features.values() for item in items if item.startswith("dep:")}
        implied = {d.name for d in self.model.deps if d.optional} - named
        on = lane_graph._enabled(self.model, {f for f in features if f in self.model.features or f in implied},
                                 False, False)
        return frozenset(d.package for d in self.model.deps if d.kind == "normal" and (on is None or d.name in on))


class Reader:
    """What each form compiles each package of one workspace with."""

    def __init__(self, tree, ws: lane_graph.Workspace, scripts: Scripts) -> None:
        self.tree, self.ws, self.scripts = tree, ws, scripts
        self.unread: dict[str, str] = {}
        self._packages: dict[str, Package | None] = {}
        self._sets: dict[tuple[str, tuple[str, ...]], dict[str, frozenset[str] | None]] = {}

    def package(self, key: str) -> Package | None:
        if key not in self._packages:
            p = self.ws.packages[key]
            made = None
            if not p.source and len(p.dirs) == 1 and not p.gitlinks:
                d = p.dirs[0]
                doc = lane_graph.read_toml(self.tree.text(f"{d}/Cargo.toml") or "")
                top = f"{self.ws.root}/Cargo.toml" if self.ws.root else "Cargo.toml"
                model = lane_graph.feature_model(self.tree.text(f"{d}/Cargo.toml") or "", self.tree.text(top) or "")
                made = Package(d, (doc.get("package") or {}).get("links"), f"{d}/build.rs" in self.tree.entries,
                               bool(doc.get("build-dependencies")), model)
            self._packages[key] = made
        return self._packages[key]

    def sets(self, form: Form) -> dict[str, frozenset[str] | None]:
        at = (form.key, form.tokens)
        if at not in self._sets:
            self._sets[at] = lane_graph.feature_sets(
                self.tree, self.ws, {form.key: lane_graph.Ask(frozenset(form.features), form.default)})
        return self._sets[at]

    def script(self, form: Form, key: str) -> tuple[frozenset[str], dict[str, str]]:
        """What the build script of a package says in a form; Unread where it cannot be asked."""
        p = self.package(key)
        features = self.sets(form).get(key)
        if p is None or not p.script:
            return frozenset(), {}
        if features is None:
            raise Unread("its features are not read")
        stated: dict[str, str] = {}
        needs = p.needs(features)
        for dep in sorted(self.ws.edges[key]):
            q = self.package(dep) if dep in self.sets(form) and self.ws.packages[dep].name in needs else None
            if q is None or not q.links or not q.script:
                continue
            try:
                for name, value in self.script(form, dep)[1].items():
                    stated[f"DEP_{q.links.upper().replace('-', '_')}_{name.upper().replace('-', '_')}"] = value
            except Unread as err:
                raise Unread(f"a statement of {q.d} is not read: {err}") from err
        return self.scripts.run(p.d, p.build_deps, features, form.env, tuple(sorted(stated.items())))

    def answers(self, form: Form, key: str, asked: Iterable[Condition]) -> tuple[set[Condition], set[Condition]]:
        """The conditions of the package key a form answers, and those it leaves unknown."""
        sets = self.sets(form)
        if key not in sets:
            return set(), set()
        features = sets[key]
        own = key == form.key
        try:
            cfgs: frozenset[str] | None = self.script(form, key)[0]
        except Unread as err:
            cfgs = None
            self.unread.setdefault(self.ws.packages[key].dirs[0], str(err))
        yes: set[Condition] = set()
        unknown: set[Condition] = set()
        for asked_one in asked:
            got = []
            for test in (False, True) if own else (False,):
                if asked_one.own and not own:
                    continue

                def atom(name: str, value: str | None) -> bool | None:
                    if name == "feature":
                        return None if features is None else value in features
                    if value is None and name in ("test", "debug_assertions"):
                        return test if name == "test" else True
                    word = name if value is None else f'{name}="{value}"'
                    if word in self.scripts.target:
                        return True
                    if name.startswith("target_") or name in ("unix", "windows", "doc", "docsrs", "miri", "panic"):
                        return False
                    return None if cfgs is None else word in cfgs

                values = [truth(t, atom) for t in asked_one.trees]
                got.append(False if False in values else None if None in values else True)
            if True in got:
                yes.add(asked_one)
            elif None in got:
                unknown.add(asked_one)
        return yes, unknown


def cover(asked: set[Condition], answers: dict[Form, set[Condition]], first: Iterable[Form]) -> list[tuple[Form, int]]:
    """The forms taken, each with the conditions it was the first to answer: first whatever they
    answer, then the one that answers the most still open, the fewest tokens among equals."""
    left = set(asked)
    taken: list[tuple[Form, int]] = []
    for form in first:
        got = answers.get(form, set()) & left
        left -= got
        taken.append((form, len(got)))
    while left:
        best = min(answers, key=lambda f: (-len(answers[f] & left), len(f.tokens), f.package, f.tokens), default=None)
        if best is None or not answers[best] & left:
            break
        taken.append((best, len(answers[best] & left)))
        left -= answers[best]
    return taken


@dataclass
class Report:
    forms: list[tuple[Form, int]]
    asked: dict[Condition, str]
    names: set[str]
    #: a condition no form answers, its place, and whether a form left it unknown
    open: list[tuple[Condition, str, bool]]
    unread: dict[str, str]
    unplaced: list[str]
    tried: int

    def lines(self) -> list[str]:
        out = [f"# {len(self.asked)} condition(s) of the change, {len(self.names)} name(s) it redefines; "
               f"{len(self.forms)} of {self.tried} form(s)"]
        for form, count in self.forms:
            held = f"leg {form.legs[0]}" + (f" and {len(form.legs) - 1} more" if len(form.legs) > 1 else "") \
                if form.legs else "the plain build"
            out += [f"# {held}: {count} condition(s)", form.command()]
        for asked, place, unknown in self.open:
            said = " and ".join(sorted(map(surface.render, asked.trees))) or "no predicate"
            out.append(f"# {'UNKNOWN' if unknown else 'NO FORM'} {place}: {said}")
        out += [f"# UNREAD {d}/build.rs: {why}" for d, why in sorted(self.unread.items())]
        out += [f"# UNPLACED {p}: no target's modules load it" for p in self.unplaced]
        return out


def rustc(*args: str) -> str:
    try:
        done = subprocess.run(["rustc", *args], capture_output=True, text=True, check=False)
    except OSError as err:
        raise Unread(f"rustc did not start: {err}") from err
    if done.returncode:
        raise Unread(f"rustc {' '.join(args)} failed: {done.stderr.strip()[:160]}")
    return done.stdout


def forms(tip, base, changed: dict[str, Change], legs_text: str) -> Report:
    """The forms a change asks for. base is the tree the removed lines are read from, None for
    files whose every line is asked for and no use of their items."""
    spaces = lane_graph.workspaces(tip)
    sources = Sources(tip)
    before = Sources(base) if base is not None else None
    touched: dict[str, frozenset[int]] = {}
    uses: set[Use] = set()
    at: dict[str, set[str]] = {}
    for path, change in sorted(changed.items()):
        for root, key in lane_graph.owners(spaces, path):
            if not spaces[root].packages[key].member:
                continue
            at.setdefault(root, set()).add(key)
            # An item a change adds has no use it did not write, and that use is a line of its own.
            home = spaces[root].packages[key].dirs[0]
            if before is not None and before.has(path):
                uses |= uses_of(before.source(path), path, home, change.old)
        if path in tip.entries:
            touched[path] = change.new | change.beside
    asked_all: dict[Condition, str] = {}
    report = Report([], asked_all, {u.name for u in uses}, [], {}, [], 0)
    reached: set[str] = set()
    if not at:
        report.unplaced = sorted(touched)
        return report
    listed = row_table.legs(row_table.parse(legs_text))
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
        host = next(x[6:] for x in rustc("-vV").splitlines() if x.startswith("host: "))
        scripts = Scripts(tip, sources, Path(work), frozenset(rustc("--print", "cfg").split("\n")) - {""}, host)
        for root, keys in sorted(at.items()):
            ws = spaces[root]
            local = {k: ws.packages[k].dirs[0] for k in lane_graph.reverse_closure(ws, keys)
                     if ws.packages[k].member and len(ws.packages[k].dirs) == 1}
            asked, got = conditions(tip, sources, local.values(), uses, touched)
            reached |= got
            asked_all.update(asked)
            by_dir: dict[str, set[Condition]] = {}
            for c in asked:
                by_dir.setdefault(c.package, set()).add(c)
            held = {k: by_dir[d] for k, d in local.items() if d in by_dir}
            plain = {k: Form(root, k, ws.packages[k].name, ()) for k in set(held) | keys}
            legs_of: dict[tuple[str, tuple[str, ...]], list[str]] = {}
            for leg in listed:
                for r, k in lane_graph.resolve(spaces, leg.package):
                    if r == root and k in held:
                        legs_of.setdefault((k, leg.tokens), []).append(leg.name)
            tried = list(plain.values()) + [Form(root, k, ws.packages[k].name, tokens, tuple(legs))
                                            for (k, tokens), legs in legs_of.items() if tokens]
            reader = Reader(tip, ws, scripts)
            answers: dict[Form, set[Condition]] = {}
            unknown: set[Condition] = set()
            for form in tried:
                answers[form] = set()
                for k, conds in held.items():
                    yes, unsure = reader.answers(form, k, conds)
                    answers[form] |= yes
                    unknown |= unsure
            report.forms += cover(set(asked), answers, [plain[k] for k in sorted(keys)])
            answered = set().union(*answers.values()) if answers else set()
            report.open += [(c, asked[c], c in unknown) for c in sorted(set(asked) - answered, key=lambda c: asked[c])]
            report.unread.update(reader.unread)
            report.tried += len(tried)
    report.unplaced = sorted(p for p in touched if p not in reached)
    return report


def of_range(root: Path, span: str) -> tuple[GitTree, GitTree, dict[str, Change]]:
    """The tip, the merge base and the changed lines of `<base>..<tip>`."""
    ends = span.split("..")
    if len(ends) != 2 or not all(ends):
        raise ValueError(f"{span!r} is no <base>..<tip>")
    tip = GitTree(root, ends[1])
    base = GitTree(root, git(root, "merge-base", ends[0], ends[1]).decode().strip())
    diff = git(root, "diff", "-U0", "--no-renames", "--no-ext-diff", "--no-color", base.commit, tip.commit, "--", "*.rs")
    return tip, base, changes(diff.decode("utf-8", "replace"))


def of_files(root: Path, paths: list[str]) -> tuple[GitTree, None, dict[str, Change]]:
    """HEAD's tree, and every line of the named sources of it."""
    tip = GitTree(root, "HEAD")
    out: dict[str, Change] = {}
    for path in paths:
        text = tip.text(path) if path.endswith(".rs") else None
        if text is None:
            raise ValueError(f"{path} is no Rust source of HEAD, named from the root of the repository")
        out[path] = Change(frozenset(), frozenset(range(1, text.count("\n") + 2)))
    return tip, None, out


def main(root: Path, span: str | None, paths: list[str]) -> int:
    if (span is None) == (not paths):
        print("leg-forms: give --range <base>..<tip> or files, and not both", file=sys.stderr)
        return 2
    try:
        tip, base, changed = of_range(root, span) if span is not None else of_files(root, paths)
        report = forms(tip, base, changed, tip.text(row_table.LEGS_TABLE) or "")
    except (GitError, Unread, ValueError) as err:
        print(f"leg-forms: {err}", file=sys.stderr)
        return 2
    print("\n".join(report.lines()))
    return 0


# -- the selftest ----------------------------------------------------------------------------------------

#: The change that landed broken, in small: `GroupPump::read_to_bound` is used once, by the engine's
#: reader, under a cfg the build script sets for `team` where the core it stands on says it waits.
FIXTURE = {
    "w/Cargo.toml": '[workspace]\nmembers = ["core", "engine", "app", "tool"]\n',
    "w/Cargo.lock": ('version = 3\n\n[[package]]\nname = "app"\nversion = "0.1.0"\ndependencies = [\n "engine",\n]\n\n'
                     '[[package]]\nname = "core"\nversion = "0.1.0"\n\n'
                     '[[package]]\nname = "engine"\nversion = "0.1.0"\ndependencies = [\n "core",\n]\n\n'
                     '[[package]]\nname = "tool"\nversion = "0.1.0"\n'),
    "w/core/Cargo.toml": '[package]\nname = "core"\nversion = "0.1.0"\nlinks = "core"\n\n[features]\nwaits = []\n',
    "w/core/build.rs": 'fn main() {\n    let on = std::env::var_os("CARGO_FEATURE_WAITS").is_some();\n'
                       '    println!("cargo:waits={}", u8::from(on));\n}\n',
    "w/core/src/lib.rs": "pub struct Clock;\nimpl Clone for Clock {\n    fn clone(&self) -> Self {\n        Clock\n    }\n}\n",
    "w/engine/Cargo.toml": ('[package]\nname = "engine"\nversion = "0.1.0"\n\n[dependencies]\ncore = { path = "../core" }\n\n'
                            '[features]\ndefault = ["std"]\nstd = []\ngroup = []\nteam = ["core/waits"]\n'
                            'spare = []\nlone = []\n'),
    "w/engine/build.rs": '#[path = "src/said.rs"]\nmod said;\n\nfn main() {\n'
                         '    println!("cargo:rustc-check-cfg=cfg(owners)");\n'
                         '    let waits = std::env::var("DEP_CORE_WAITS").is_ok_and(|x| x == "1");\n'
                         '    let off = std::env::var("ENGINE_LOCKS").is_ok_and(|x| x == "off");\n'
                         '    if said::set("CARGO_FEATURE_TEAM") && waits && !off {\n'
                         '        println!("cargo:rustc-cfg=owners");\n    }\n}\n',
    "w/engine/src/said.rs": "pub fn set(name: &str) -> bool {\n    std::env::var_os(name).is_some()\n}\n",
    "w/engine/src/lib.rs": '#[cfg(feature = "group")]\nmod group;\nmod reader;\n',
    "w/engine/src/group.rs": ("pub(super) struct Pump;\n\nimpl Pump {\n    pub(super) fn turn(&self) {}\n"
                              "    // Whether the last step read to its bound.\n"
                              "    pub(super) fn read_to_bound(&self) -> bool {\n        note()\n    }\n}\n\n"
                              "fn note() -> bool {\n    true\n}\n\n#[cfg(test)]\nmod tests {\n"
                              "    #[test]\n    fn turns() {}\n}\n"),
    "w/engine/src/reader.rs": ("pub fn read() {}\n\nfn note() {}\n\n#[cfg(owners)]\nfn own_pass() {\n"
                               '    #[cfg(feature = "group")]\n    {\n        super::group::Pump.read_to_bound();\n    }\n}\n\n'
                               '#[cfg(not(owners))]\nfn alone() {\n    note();\n}\n\n'
                               '#[cfg(all(feature = "spare", feature = "lone"))]\nfn both() {}\n'),
    "w/app/Cargo.toml": '[package]\nname = "app"\nversion = "0.1.0"\n\n[dependencies]\nengine = { path = "../engine" }\n',
    "w/app/src/lib.rs": "pub fn run() {\n    engine::read();\n}\n",
    "w/tool/Cargo.toml": '[package]\nname = "tool"\nversion = "0.1.0"\n\n[build-dependencies]\ncc = "1"\n\n[features]\nx = []\n',
    "w/tool/build.rs": "fn main() {}\n",
    "w/tool/src/lib.rs": "#[cfg(made)]\npub fn made() {}\n\npub fn plain() {}\n",
}


def selftest() -> None:
    legs = row_table.legs_text(["engine|hook|group|group::|", "engine|hook|team|reader::|",
                                "engine|hook|group,team|host::|", "engine|hook|spare||",
                                "engine|hook|@env:ENGINE_LOCKS=off,team||", "engine|hook|-default,lone||", "tool|hook|x||"])
    before = MemoryTree(FIXTURE)
    group, reader = "w/engine/src/group.rs", "w/engine/src/reader.rs"

    def line_of(tree: MemoryTree, path: str, text: str) -> int:
        return (tree.text(path) or "").split("\n").index(text) + 1

    def asked(files: dict[str, str], changed: dict[str, Change]) -> Report:
        return forms(MemoryTree({**FIXTURE, **files}), before, changed, legs)

    def taken(report: Report) -> list[tuple[str, tuple[str, ...]]]:
        return [(form.package, form.tokens) for form, _ in report.forms]

    # A diff is read as the lines of each side, and as the neighbours of a removal.
    read = changes("diff --git a/a.rs b/a.rs\nindex 1..2\n--- a/a.rs\n+++ b/a.rs\n@@ -4,2 +3,0 @@ fn x\n-a\n-b\n"
                   "@@ -9 +8,2 @@\n-c\n+d\n+e\ndiff --git a/b.py b/b.py\n--- a/b.py\n+++ b/b.py\n@@ -1 +1 @@\n-a\n+b\n"
                   "diff --git a/n.rs b/n.rs\nnew file mode 100644\n--- /dev/null\n+++ b/n.rs\n@@ -0,0 +1,2 @@\n+a\n+b\n")
    assert read == {"a.rs": Change(frozenset({4, 5, 9}), frozenset({8, 9}), frozenset({3, 4})),
                    "n.rs": Change(frozenset(), frozenset({1, 2}))}, read

    # The method is gone and its use is not: the form of both features is asked for, though no line
    # of the reader moved. Red if a removed item's uses are not looked for, or if the cfg of the
    # build script, or the statement of the core it reads, is not its own answer.
    text = FIXTURE[group]
    gone = text.replace("    pub(super) fn read_to_bound(&self) -> bool {\n        note()\n    }\n", "")
    at = line_of(before, group, "    pub(super) fn read_to_bound(&self) -> bool {")
    removed = {group: Change(frozenset({at, at + 1, at + 2}), frozenset(), frozenset({at - 1, at}))}
    report = asked({group: gone}, removed)
    assert taken(report)[0] == ("engine", ()) and ("engine", ("group", "team")) in taken(report), report.lines()
    assert report.names == {"read_to_bound"} and not report.open and not report.unread, report.lines()
    # Its words, since a command written out is read as one of this workspace's (prose_feature_gate).
    assert ["bx", "--", "cargo", "clippy", "--manifest-path", "w/Cargo.toml", "-p", "engine", "--features", "group,team",
            "--all-targets", "--", "-D", "warnings"] in [x.split() for x in report.lines()], report.lines()
    # With no leg of the two together the use is said, not passed over.
    few = row_table.legs_text(["engine|hook|group|group::|", "engine|hook|team|reader::|"])
    report = forms(MemoryTree({**FIXTURE, group: gone}), before, removed, few)
    assert [(place.rsplit(":", 1)[0], unknown) for _, place, unknown in report.open] == [(reader, False)], report.lines()
    assert any(x.startswith(f"# NO FORM {reader}:") and "owners" in x for x in report.lines()), report.lines()

    # A private function's name in another module is another function; its body is no interface.
    at = line_of(before, group, "fn note() -> bool {")
    report = asked({group: text.replace("fn note() -> bool {", "fn note() -> u8 {")},
                   {group: Change(frozenset({at}), frozenset({at}))})
    assert report.names == {"note"} and {c.package for c in report.asked} == {"w/engine"} \
        and all(place.startswith(f"{group}:") for place in report.asked.values()), report.lines()
    report = asked({group: text.replace("    true\n", "    false\n")},
                   {group: Change(frozenset({at + 1}), frozenset({at + 1}))})
    assert not report.names and taken(report) == [("engine", ()), ("engine", ("group",))], report.lines()

    # A public function is named in the packages that depend on it, where it is called.
    report = asked({reader: FIXTURE[reader].replace("pub fn read() {}", "pub fn read() -> u8 { 0 }")},
                   {reader: Change(frozenset({1}), frozenset({1}))})
    assert {c.package for c in report.asked} == {"w/engine", "w/app"} \
        and taken(report) == [("engine", ()), ("app", ())], report.lines()

    # A method of an implemented trait, and an item of a test module, are no names to look for.
    src = Sources(before)
    assert [d.name for d in definitions(src.source("w/core/src/lib.rs"))] == ["Clock"]
    assert [(d.name, d.reach) for d in definitions(src.source(group))] == [
        ("Pump", "crate"), ("turn", "crate"), ("read_to_bound", "crate"), ("note", "")]

    # A comment asks for nothing but the plain build.
    at = line_of(before, group, "    // Whether the last step read to its bound.")
    report = asked({group: text.replace("read to its bound", "read all it may")},
                   {group: Change(frozenset({at}), frozenset({at}))})
    assert not report.asked and taken(report) == [("engine", ())], report.lines()

    # What a leg's environment keeps the build script from setting is answered by that leg, and a
    # build without the default set is spelled so.
    whole = forms(before, None, {reader: Change(frozenset(), frozenset(range(1, 30)))}, legs)
    assert ("engine", ("group", "team")) in taken(whole), whole.lines()
    locked = Form("w", "", "engine", ("@env:ENGINE_LOCKS=off", "team"))
    words = locked.command().split()
    assert words[:6] == ["bx", "--", "env", "ENGINE_LOCKS=off", "cargo", "clippy"] \
        and words[words.index("--features") + 1] == "team", words
    assert " --no-default-features --features lone " in Form("w", "", "engine", ("-default", "lone")).command()
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
        spaces = lane_graph.workspaces(before)
        key = spaces["w"].find("engine")[0]
        reading = Reader(before, spaces["w"], Scripts(before, Sources(before), Path(work), frozenset({"unix"}), "host"))
        said = {tokens: reading.script(Form("w", key, "engine", tokens), key)[0]
                for tokens in ((), ("team",), ("@env:ENGINE_LOCKS=off", "team"))}
    assert said == {(): frozenset(), ("team",): frozenset({"owners"}),
                    ("@env:ENGINE_LOCKS=off", "team"): frozenset()}, said
    # An optional dependency another package of the build asks for states nothing to this one's
    # script, though a `?` item of this one's names it.
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
        weak = MemoryTree({**FIXTURE,
                           "w/engine/Cargo.toml": (FIXTURE["w/engine/Cargo.toml"]
                                                   .replace('core = { path = "../core" }',
                                                            'core = { path = "../core", optional = true }\n'
                                                            'app = { path = "../app" }')
                                                   .replace('team = ["core/waits"]',
                                                            'team = ["core?/waits"]\nown = ["dep:core"]')),
                           "w/app/Cargo.toml": FIXTURE["w/app/Cargo.toml"].replace(
                               'engine = { path = "../engine" }', 'core = { path = "../core", features = ["waits"] }'),
                           "w/Cargo.lock": (FIXTURE["w/Cargo.lock"]
                                            .replace(' "core",\n', ' "app",\n "core",\n')
                                            .replace(' "engine",\n', ' "core",\n'))})
        space = lane_graph.workspaces(weak)["w"]
        key = space.find("engine")[0]
        reading = Reader(weak, space, Scripts(weak, Sources(weak), Path(work), frozenset({"unix"}), "host"))
        said = {tokens: reading.script(Form("w", key, "engine", tokens), key)[0] for tokens in (("team",), ("own", "team"))}
        assert space.find("core")[0] in reading.sets(Form("w", key, "engine", ("team",)))
    assert said == {("team",): frozenset(), ("own", "team"): frozenset({"owners"})}, said
    # The pair no leg builds is said of the whole file.
    assert any("NO FORM" in x and "lone" in x and "spare" in x for x in whole.lines()), whole.lines()

    # A build script that needs more than rustc leaves its cfgs unknown, and says so.
    tool = "w/tool/src/lib.rs"
    report = forms(before, None, {tool: Change(frozenset(), frozenset({2, 4}))}, legs)
    assert [(place, unknown) for _, place, unknown in report.open] == [(f"{tool}:2", True)], report.lines()
    assert report.unread == {"w/tool": "it has build dependencies"}, report.lines()

    # A source no module loads is named.
    stray = "w/engine/src/stray.rs"
    report = forms(MemoryTree({**FIXTURE, stray: "fn x() {}\n"}), before, {stray: Change(frozenset(), frozenset({1}))}, legs)
    assert report.unplaced == [stray], report.lines()

    # The same of commits: the range starts where the tip left the base, so what the base gained
    # since is no change of the tip's; and a file's own lines, with no use of its items.
    with Fixture() as repo:
        start = repo.commit({**FIXTURE, row_table.LEGS_TABLE: legs})
        later = repo.commit({"w/app/src/lib.rs": "pub fn run() {}\n"})
        git(repo.root, "checkout", "-q", "--detach", start)
        tip = repo.commit({group: gone})

        def said(*args) -> tuple[int, list[str]]:
            out, err = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                status = main(repo.root, *args)
            return status, (out.getvalue() or err.getvalue()).splitlines()

        status, lines = said(f"{later}..{tip}", [])
        assert status == 0 and any("--features group,team " in x for x in lines) \
            and not any("-p app " in x for x in lines), lines
        status, lines = said(None, [group])
        assert status == 0 and any(" -p engine --features group " in x for x in lines) \
            and not any("--features group,team " in x for x in lines), lines
        for wrong in ((None, []), (f"{start}..{tip}", [group]), (tip, []), (None, ["w/gone.rs"]), (None, ["w/Cargo.toml"])):
            assert said(*wrong)[0] == 2, wrong

    # The forms that answer more come first, and the fewest tokens among equals.
    a, b, c = (Condition("d", False, frozenset({("id", x)})) for x in "abc")
    one, two, three = (Form("w", "k", "p", t) for t in (("x",), ("x", "y"), ("z",)))
    assert cover({a, b, c}, {one: {a}, two: {a, b}, three: {c}}, []) == [(two, 2), (three, 1)]
    assert cover({a}, {two: {a}, one: {a}}, []) == [(one, 1)]
    # A predicate an unknown atom decides is unknown, and one it does not is not.
    atoms = {"t": True, "f": False}.get
    assert truth(("any", (("id", "t"), ("id", "u"))), lambda n, v: atoms(n)) is True
    assert truth(("all", (("id", "t"), ("id", "u"))), lambda n, v: atoms(n)) is None
    assert truth(("not", (("id", "u"),)), lambda n, v: atoms(n)) is None


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    if sys.argv[1:] != ["--selftest"]:
        print("usage: leg_forms.py --selftest; `nondefault_legs.py forms` asks for a change's forms", file=sys.stderr)
        sys.exit(2)
    selftest()
    print("leg-forms selftest: OK")
