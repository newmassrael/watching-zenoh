#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a leg's test filter names a test the leg's build compiles.

## The defect

A leg runs `cargo test` with a filter, and the filter is a name: when the test it named is
removed or renamed, the filter stays and selects nothing. Nothing read that before the leg ran:
the leg's judge (`scripts/lib/test_legs.py`) refuses a leg that lists no test, but only when the
leg runs, and a leg of the non-default table runs at night. A refactor that dropped the tests of a
feature left a leg of the table filtering on a module that no longer held one, and the first word
of it was the night's `lists no test`.

The test can also be there and out of the leg's build: a module put under a new feature
(`#[cfg(feature = "push")] mod reader_room;`) leaves every leg that builds without the default set
and does not name the feature with the filter it had and no test.

## What is read

The legs are those of the non-default table (`scripts/lib/nondefault_test_legs.toml`; a `--test=`
or `--test-target=` filter selects the tests of that file or target, no filter those of the package) and
every `_runci_guarded_test` call of `scripts/run-ci.sh` whose `cargo test` names its package and a
filter in literal words: the words before `--` that are no option's value, and those after it.
A word the shell computes (`$features`, an array) is not read, and the count of such filters is
printed. The tests are read from the sources (`rust_tests`, over `lane_graph`'s tokens of a Rust text): from each root of the
targets the leg selects (all of the package's when its words select none this reader reads), every
module its `mod` items load, and in each the functions a test attribute marks. A filter selects
a test when libtest would: the test's path holds it (equals it under `--exact`). An identifier a macro invoked where an item
stands is given, and a module path where such a macro stands, so a test a macro defines is not read
as missing; an identifier so given may name a module the macro makes, so a filter that ends at it
with `::` selects too; a module that holds no test and invokes no macro names nothing.

Each is read with what the `cfg`s on it and on the modules that hold it ask of the package's features
(`lane_graph.Needs`; a target's `required-features` too), and the leg with the features its build may
turn on: those it names and the default set unless it refuses it, what those turn on, and what the
packages its build reaches turn on of its package (`lane_graph.feature_sets`, which is never narrower
than cargo). A test whose needs those features do not meet is in no build of the leg.

A filter that names nothing of the targets its leg selects is a finding, with the leg and the
filter, and so is one whose every test is out of the leg's build, with what the nearest of them asks.
What this does not see: a `cfg` that asks for no feature (`not(..)`, a build script's, the target's)
and leaves the named test out (the judge reads that when the leg runs), a leg whose build does not
compile, and a test a macro names by an identifier it computes. A leg whose features the shell
computes, or whose package no workspace of the tree reads, is read without them and counted.

The lane that runs it (Layer C0s) judges main after a landing, so `land_preflight.py` asks it of the
item before one, over what the item changes (`--range`): a move of tests that leaves a filter on
their old path is said to the folder that made it, and a filter main already had so is not.

  python3 scripts/lib/leg_filter_gate.py --check
  python3 scripts/lib/leg_filter_gate.py --range <base>..<tip>
  python3 scripts/lib/leg_filter_gate.py --selftest
"""

from __future__ import annotations

import argparse
import posixpath
import re
import shlex
import sys
from pathlib import Path
from typing import Iterable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import lane_graph  # noqa: E402 -- after the path insert
import row_table  # noqa: E402
from git_tree import GitError, GitTree, MemoryTree, WorkTree, git  # noqa: E402

RUNCI = "scripts/run-ci.sh"
LEGS_TABLE = row_table.LEGS_TABLE
#: Where the packages a leg tests are: the workspace the legs' cargo runs in. Its Rust sources and
#: manifests are what this gate reads (`decl` of Layer C0s in `scripts/lib/lanes.toml`).
CRATES = "crates"

#: cargo's options that take the next word (or the one after their `=`) as a value.
_CARGO_VALUES = frozenset({"-p", "--package", "--features", "-F", "--manifest-path", "--target", "--target-dir",
                           "--profile", "--message-format", "-j", "--jobs", "--config", "--color", "-Z",
                           "--exclude", "--test", "--bin", "--example", "--bench"})
#: libtest's options that take a value.
_LIBTEST_VALUES = frozenset({"--skip", "--test-threads", "--format", "--logfile", "--color", "--shuffle-seed",
                             "-Z", "--report-time"})
#: A redirection: what follows it is no argument of the command.
_REDIRECT = re.compile(r"[0-9]*(?:[<>]|&>)")
#: The words that end a shell command.
_ENDS = frozenset({"||", "&&", ";", "|", "&", ")", ";;"})


#: What asks nothing of a package's features.
_ANY: lane_graph.Needs = ((),)
#: A name a filter may select, with what the `cfg`s over it ask.
Item = tuple[str, lane_graph.Needs]


def _both(a: lane_graph.Needs, b: lane_graph.Needs) -> lane_graph.Needs:
    """What `a` and `b` ask together."""
    if a == _ANY or a == b:
        return b
    return a if b == _ANY else lane_graph._all_needs([a, b])


class RustTests(NamedTuple):
    """The tests a Rust text defines and the modules it declares, by their paths inside it, each
    with what the `cfg`s of the text ask of the package's features over it."""

    #: the path of each function a test attribute marks (`_TEST_ATTRIBUTES`), through the
    #: inline modules that hold it (`tests::a`)
    tests: tuple[Item, ...]
    #: (the inline modules that hold it, its name, its `#[path]` literal, what is asked) of each
    #: `mod name;`
    decls: tuple[tuple[tuple[str, ...], str, str | None, lane_graph.Needs], ...]
    #: the path of each identifier a macro invoked where an item stands is given: a test such a
    #: macro defines is named by one of them
    made: tuple[Item, ...]
    #: the path of the module (`""` the text's own) of each macro invoked where an item stands,
    #: which may define a test under a name its text does not spell
    macros: tuple[Item, ...]


#: The last segment of an attribute that makes a function a test: libtest's, an async runtime's
#: (`tokio::test`) and a test-case framework's.
_TEST_ATTRIBUTES = frozenset({"test", "rstest", "test_case"})
#: The stack entry of a `macro_rules!` body.
_TEMPLATE = "<macro_rules>"


def rust_tests(text: str) -> RustTests:
    """The tests a Rust text defines (each function a test attribute marks, inside a macro's
    tokens too, where such a macro passes it through) and the modules it declares, each by its path
    through the inline modules that hold it and with what the `cfg`s over it ask."""
    toks = lane_graph._rust_tokens(text, lane_graph._RUST_ALL_MARK)
    # Per open bracket: the inline module whose body it is, `_TEMPLATE` for a `macro_rules!` body
    # (whose items are made where the macro is invoked), else None.
    stack: list[str | None] = []
    # What is asked of every item of the text, then of every one inside each open bracket.
    asked: list[lane_graph.Needs] = [_ANY]
    template = False
    attrs: list[str] = []
    needs = _ANY
    path: str | None = None
    opens: tuple[str, lane_graph.Needs] | None = None
    tests: list[Item] = []
    macros: list[Item] = []
    decls: list[tuple[tuple[str, ...], str, str | None, lane_graph.Needs]] = []
    made: list[Item] = []
    n = len(toks)
    i = 0
    while i < n:
        kind, value = toks[i][0], toks[i][1]
        held = tuple(s for s in stack if s is not None and s is not _TEMPLATE)
        if _TEMPLATE in stack:
            if kind == "p" and value in lane_graph._OPENS:
                stack.append(None)
                asked.append(asked[-1])
            elif kind == "p" and value in lane_graph._CLOSES and stack:
                stack.pop()
                asked.pop()
            i += 1
            continue
        if kind == "i" and value == "macro_rules":
            template = True
        if kind == "p" and value == "#":
            whole = i + 1 < n and lane_graph._is(toks[i + 1], "p", "!")
            at = i + 2 if whole else i + 1
            if at < n and lane_graph._is(toks[at], "p", "["):
                close = lane_graph._closing(toks, at)
                inner = toks[at + 1:close] if close is not None else toks[at + 1:]
                names: list[str] = []
                for tok in inner:
                    if tok[0] != "i":
                        break
                    names.append(tok[1])
                if names == ["cfg"] and len(inner) > 3 and lane_graph._is(inner[1], "p", "("):
                    asks = lane_graph._cfg_needs(inner[2:-1])
                    # An inner attribute is of the module it stands in.
                    if whole:
                        asked[-1] = _both(asked[-1], asks)
                    else:
                        needs = _both(needs, asks)
                attrs.append("::".join(names))
                if names == ["path"] and len(inner) > 1 and inner[1][0] == "s":
                    path = inner[1][1]
                i = n if close is None else close + 1
                continue
        if kind == "i" and value == "mod" and i + 2 < n and toks[i + 1][0] == "i":
            name = toks[i + 1][1]
            if lane_graph._is(toks[i + 2], "p", ";"):
                decls.append((held, name, path, _both(asked[-1], needs)))
            elif lane_graph._is(toks[i + 2], "p", "{"):
                opens = (name, needs)
            attrs, path, needs = [], None, _ANY
            i += 2
            continue
        if kind == "i" and value == "fn" and i + 1 < n and toks[i + 1][0] == "i":
            if any(a.rsplit("::", 1)[-1] in _TEST_ATTRIBUTES for a in attrs):
                tests.append(("::".join((*held, toks[i + 1][1])), _both(asked[-1], needs)))
            attrs, path, needs = [], None, _ANY
            i += 2
            continue
        if (kind == "p" and value == "!" and i >= 1 and toks[i - 1][0] == "i" and toks[i - 1][1] != "macro_rules"
                and i + 1 < n and toks[i + 1][0] == "p" and toks[i + 1][1] in lane_graph._OPENS):
            close = lane_graph._closing(toks, i + 1)
            if close is not None and all(s is not None for s in stack):
                asks = _both(asked[-1], needs)
                macros.append(("::".join(held), asks))
                made.extend(("::".join((*held, t[1])), asks) for t in toks[i + 2:close] if t[0] == "i")
        # A brace or a semicolon ends an item, and the attributes before it are that item's; the
        # parentheses of `pub(crate)` or of a where clause end none.
        if kind == "p" and value in lane_graph._OPENS:
            name, of = opens if opens is not None and value == "{" else (None, needs)
            stack.append(_TEMPLATE if template else name)
            asked.append(_both(asked[-1], of))
            opens, template = None, False
            if value == "{":
                attrs, path, needs = [], None, _ANY
        elif kind == "p" and value in lane_graph._CLOSES:
            if stack:
                stack.pop()
                asked.pop()
            if value == "}":
                attrs, path, needs = [], None, _ANY
        elif kind == "p" and value == ";":
            attrs, path, needs, template = [], None, _ANY, False
        i += 1
    return RustTests(tuple(tests), tuple(decls), tuple(made), tuple(macros))


class Names(NamedTuple):
    """What a filter may select in some targets of a package, with what the `cfg`s over it ask."""

    tests: frozenset[Item]
    #: the path of each identifier a macro invoked where an item stands is given
    made: frozenset[Item]
    #: the path of each module in which a macro is invoked where an item stands
    macros: frozenset[Item]

    def selected(self, filt: str, exact: bool) -> Iterable[lane_graph.Needs]:
        """What is asked of each name `filt` selects."""
        if exact:
            yield from (asks for t, asks in self.tests if t == filt)
            yield from (asks for m, asks in self.made if m == filt)
            return
        # A macro's tests are under its module, by names its text may not spell, and under a module
        # it makes of an identifier it is given (a closure family's `tests: <name>`).
        yield from (asks for t, asks in self.tests if filt in t)
        yield from (asks for m, asks in self.made if filt in m + "::")
        yield from (asks for m, asks in self.macros if filt in (m + "::" if m else ""))


class Leg(NamedTuple):
    """One leg's filters: where it is, its package, the targets it selects (None for every one)
    and its literal filters."""

    where: str
    package: str
    targets: frozenset[str] | None
    filters: tuple[str, ...]
    exact: bool
    #: the features its build names and whether it builds the default set; None where they are not read
    asks: tuple[frozenset[str], bool] | None


def package_dirs(tree) -> dict[str, list[str]]:
    """{package name: the directories under `CRATES` whose manifest declares it}."""
    out: dict[str, list[str]] = {}
    for path in tree.under(CRATES):
        if posixpath.basename(path) != "Cargo.toml":
            continue
        name = lane_graph.package_name(tree.text(path) or "")
        if name:
            out.setdefault(name, []).append(posixpath.dirname(path))
    return out


def target_roots(tree, d: str, targets: frozenset[str] | None) -> list[str]:
    """The roots of the targets of the package in `d` that `targets` selects: `lib`, `bins`, a kind
    of `lane_graph.TARGET_TABLES`, `<table>:<name>` of one target or `root:<path below d>` of the one
    whose root that is; None selects every one."""
    found, _ = lane_graph.package_targets_of(tree, d)
    manifest = tree.text(posixpath.join(d, "Cargo.toml")) or ""
    section = re.search(r"(?ms)^\[lib\][ \t]*$(.*?)(?=^\[|\Z)", manifest)
    declared = re.search(r'(?m)^\s*path\s*=\s*"([^"]+)"', section.group(1)) if section else None
    lib = [posixpath.normpath(posixpath.join(d, declared.group(1) if declared else "src/lib.rs"))]
    named_bins = bin_targets(tree, d)
    groups: dict[str, list[str]] = {"lib": lib, "bins": sorted(named_bins.values())}
    groups.update({f"bin:{name}": [root] for name, root in named_bins.items()})
    for kind, (one, _) in lane_graph.TARGET_TABLES.items():
        groups[kind] = [places[0] for places in found[kind].values() if places]
        for name, places in found[kind].items():
            if places:
                groups[f"{one}:{name}"] = [places[0]]
    groups.update({f"root:{posixpath.relpath(r, d)}": [r] for roots in list(groups.values()) for r in roots})
    chosen = groups.keys() if targets is None else targets
    return sorted({root for key in chosen for root in groups.get(key, [])})


def bin_targets(tree, d: str) -> dict[str, str]:
    """{name: root} of the binaries of the package in `d`, as cargo finds them: `src/main.rs` under
    the package's name and `src/bin/<name>.rs` or `src/bin/<name>/main.rs` unless `autobins` is
    false, and each `[[bin]]` the manifest gives, at its `path` or where its name places it."""
    manifest = tree.text(posixpath.join(d, "Cargo.toml")) or ""
    package = lane_graph.package_name(manifest) or ""
    out: dict[str, str] = {}
    if not re.search(r"(?m)^\s*autobins\s*=\s*false\b", manifest):
        main = posixpath.join(d, "src/main.rs")
        if main in tree.entries:
            out[package] = main
        for p in tree.under(posixpath.join(d, "src/bin")):
            m = re.fullmatch(re.escape(posixpath.join(d, "src/bin")) + r"/(?:([^/]+)\.rs|([^/]+)/main\.rs)", p)
            if m:
                out[m.group(1) or m.group(2)] = p
    for body in re.findall(r"(?ms)^\[\[bin\]\][ \t]*$(.*?)(?=^\[|\Z)", manifest):
        name = re.search(r'(?m)^\s*name\s*=\s*"([^"]+)"', body)
        path = re.search(r'(?m)^\s*path\s*=\s*"([^"]+)"', body)
        if name is None:
            continue
        if path is not None:
            out[name.group(1)] = posixpath.normpath(posixpath.join(d, path.group(1)))
        elif name.group(1) not in out:
            for cand in ("src/main.rs", f"src/bin/{name.group(1)}.rs", f"src/bin/{name.group(1)}/main.rs"):
                if posixpath.join(d, cand) in tree.entries and (cand != "src/main.rs" or name.group(1) == package):
                    out[name.group(1)] = posixpath.join(d, cand)
                    break
    return out


def required_features(tree, d: str) -> dict[str, lane_graph.Needs]:
    """{root: what its `required-features` ask} of the targets of the package in `d` that state
    them: cargo leaves such a target out of a build without them."""
    try:
        doc = lane_graph.read_toml(tree.text(posixpath.join(d, "Cargo.toml")) or "")
    except lane_graph.TomlError:
        return {}
    roots = {f"bin:{name}": root for name, root in bin_targets(tree, d).items()}
    found, _ = lane_graph.package_targets_of(tree, d)
    for kind, (one, _) in lane_graph.TARGET_TABLES.items():
        roots.update({f"{one}:{name}": places[0] for name, places in found[kind].items() if places})
    out: dict[str, lane_graph.Needs] = {}
    for one in ("bin", *(one for one, _ in lane_graph.TARGET_TABLES.values())):
        for spec in doc.get(one) or ():
            root = roots.get(f"{one}:{spec.get('name')}")
            if root is not None and spec.get("required-features"):
                out[root] = (tuple(sorted(spec["required-features"])),)
    return out


def crate_names(tree, roots: dict[str, lane_graph.Needs], texts: dict[str, RustTests]) -> Names:
    """The tests, modules and macro-given names of the crates whose roots are `roots`, each from
    its root through every module a `mod` item loads, with what is asked on the way: `roots` gives
    what its target asks. `texts` keeps each text read, as the targets of a package share modules and
    its legs select them apart."""
    tests: set[Item] = set()
    made: set[Item] = set()
    macros: set[Item] = set()
    for root, target_asks in roots.items():
        queue: list[tuple[str, tuple[str, ...], bool, lane_graph.Needs]] = [(root, (), True, target_asks)]
        seen: set[tuple[str, tuple[str, ...], lane_graph.Needs]] = set()
        while queue:
            path, prefix, mod_rs, over = queue.pop()
            if (path, prefix, over) in seen or path not in tree.entries:
                continue
            seen.add((path, prefix, over))
            if path not in texts:
                texts[path] = rust_tests(tree.text(path) or "")
            found = texts[path]
            head = "::".join(prefix)

            def full(name: str) -> str:
                return f"{head}::{name}" if head else name

            tests.update((full(t), _both(over, asks)) for t, asks in found.tests)
            made.update((full(m), _both(over, asks)) for m, asks in found.made)
            macros.update((full(m) if m else head, _both(over, asks)) for m, asks in found.macros)
            children = posixpath.dirname(path) if mod_rs else path[:-3]
            for inner, name, lit, asks in found.decls:
                asks = _both(over, asks)
                base = posixpath.join(children, *inner)
                if lit is not None:
                    at = posixpath.dirname(path) if not inner else base
                    child = posixpath.normpath(posixpath.join(at, lit))
                    queue.append((child, (*prefix, *inner, name), True, asks))
                    continue
                for child, child_mod_rs in ((posixpath.join(base, f"{name}.rs"), False),
                                            (posixpath.join(base, name, "mod.rs"), True)):
                    if child in tree.entries:
                        queue.append((child, (*prefix, *inner, name), child_mod_rs, asks))
                        break
    return Names(frozenset(tests), frozenset(made), frozenset(macros))


def table_legs(tree, dirs: dict[str, list[str]]) -> list[Leg]:
    """The legs of the non-default table, a package's directories in `dirs`. The test file a filter
    names is a target of its own or a module of a merged one (`scripts/lib/test_target.sh`)."""
    out: list[Leg] = []
    for leg in row_table.legs(row_table.parse(tree.text(LEGS_TABLE) or "")):
        targets: frozenset[str] | None = None
        filt = leg.filter
        kind, eq, name = filt.partition("=")
        if eq and kind == "--test-target":
            targets, filt = frozenset({f"test:{name}"}), ""
        elif eq and kind == "--test":
            alone = any(posixpath.join(d, f"tests/{name}.rs") in tree.entries for d in dirs.get(leg.package, ()))
            targets = frozenset({f"root:tests/{name}.rs" if alone else "tests"})
            filt = "" if alone else f"files::{name}::"
        asks = (frozenset(t for t in leg.tokens if t != "-default" and not t.startswith("@")),
                "-default" not in leg.tokens)
        out.append(Leg(f"{LEGS_TABLE} leg {leg.name}", leg.package, targets, (filt,), False, asks))
    return out


def _commands(text: str) -> Iterable[tuple[int, str]]:
    """(line number, text) of each logical line of a shell text, its continuations joined."""
    lines = text.split("\n")
    i = 0
    while i < len(lines):
        start, line = i + 1, lines[i]
        while line.endswith("\\") and i + 1 < len(lines):
            i += 1
            line = line[:-1] + " " + lines[i].strip()
        yield start, line
        i += 1


def guarded_legs(tree) -> tuple[list[Leg], int]:
    """The legs of run-ci.sh's `_runci_guarded_test` calls whose package is a literal word, and the
    number of filters this reader cannot read (a computed word, or a call whose package is)."""
    out: list[Leg] = []
    unread = 0
    for line_no, line in _commands(tree.text(RUNCI) or ""):
        at = line.find("_runci_guarded_test ")
        if at < 0 or line.lstrip().startswith("#"):
            continue
        try:
            lexer = shlex.shlex(line[at:], posix=True, punctuation_chars=";&|()")
            lexer.whitespace_split = True
            words = list(lexer)
        except ValueError:
            unread += 1
            continue
        words = words[1:]
        for k, w in enumerate(words):
            if w in _ENDS or _REDIRECT.match(w):
                words = words[:k]
                break
        if not words:
            continue
        label, words = words[0], words[1:]
        try:
            c = next(k for k in range(len(words) - 1) if words[k] == "cargo" and words[k + 1] == "test")
        except StopIteration:
            continue
        leg = _read_call(f"{RUNCI}:{line_no} ({label})", words[c + 2:])
        if leg is None:
            unread += 1
        else:
            out.append(leg)
            unread += sum(1 for w in leg.filters if "$" in w)
    return [leg._replace(filters=tuple(f for f in leg.filters if "$" not in f)) for leg in out], unread


def _read_call(where: str, args: list[str]) -> Leg | None:
    """The leg a `cargo test` call's arguments make; None when its package is no literal word."""
    package: str | None = None
    targets: set[str] = set()
    filters: list[str] = []
    features: set[str] = set()
    default = read = True
    exact = False
    i = 0
    after = False
    while i < len(args):
        w = args[i]
        if not after and w == "--":
            after = True
        elif not after:
            flag, eq, value = w.partition("=")
            if flag in _CARGO_VALUES:
                if not eq:
                    value = args[i + 1] if i + 1 < len(args) else ""
                    i += 1
                if flag in ("-p", "--package"):
                    package = value
                elif flag in ("--features", "-F"):
                    features.update(value.replace(",", " ").split())
                elif flag in ("--test", "--bin", "--example", "--bench"):
                    targets.add(f"{flag[2:]}:{value}")
            elif w in ("--lib", "--bins", "--tests", "--examples", "--benches"):
                targets.add(w[2:])
            elif w == "--no-default-features":
                default = False
            elif w == "--all-targets" or "$" in w and w.startswith("-") or "WZ_TEST_ARGS" in w:
                targets.add("*")
            elif not w.startswith("-"):
                filters.append(w)
        else:
            flag, eq, _ = w.partition("=")
            if flag in _LIBTEST_VALUES:
                i += 0 if eq else 1
            elif w == "--exact":
                exact = True
            elif not w.startswith("-"):
                filters.append(w)
        i += 1
    # A word the shell computes may name a feature, and every feature is named by no word.
    read = not any("$" in w or w == "--all-features" for w in args[:args.index("--") if "--" in args else None])
    asks = (frozenset(features), default) if read else None
    if package is None or "$" in package or not filters:
        return None if package is None or "$" in package else Leg(where, package, None, (), exact, asks)
    return Leg(where, package, None if not targets or "*" in targets else frozenset(targets), tuple(filters), exact, asks)


class Built:
    """The features of its package a leg's build may turn on."""

    def __init__(self, tree) -> None:
        self.tree = tree
        self.spaces = lane_graph.workspaces(tree)
        self.known: dict[tuple[str, tuple[frozenset[str], bool]], frozenset[str] | None] = {}

    def features(self, leg: Leg) -> frozenset[str] | None:
        """None where they are not read, and every `cfg` is then taken as met."""
        if leg.asks is None:
            return None
        key = (leg.package, leg.asks)
        if key not in self.known:
            self.known[key] = self._read(*key)
        return self.known[key]

    def _read(self, package: str, asks: tuple[frozenset[str], bool]) -> frozenset[str] | None:
        found = [(ws, key) for ws in self.spaces.values() for key in ws.find(package) if key in ws.members]
        if len(found) != 1:
            return None
        ws, key = found[0]
        return lane_graph.feature_sets(self.tree, ws, {key: lane_graph.Ask(*asks)}).get(key)


class Verdict(NamedTuple):
    #: each filter that names nothing, and each whose every test is out of its leg's build
    findings: list[str]
    #: the leg and the filter of each finding, in their order
    stale: list[tuple[Leg, str]]
    #: the number of filters read
    read: int
    #: the number of filters the shell computes
    computed: int
    #: the number of legs whose tests all ask for a feature, and whose build's features are not read
    unbuilt: int


def every_leg(tree, dirs: dict[str, list[str]]) -> tuple[list[Leg], int]:
    """The legs of the table and of run-ci.sh, and the number of filters the shell computes."""
    guarded, unread = guarded_legs(tree)
    return table_legs(tree, dirs) + guarded, unread


def findings(tree) -> Verdict:
    dirs = package_dirs(tree)
    legs, unread = every_leg(tree, dirs)
    return judge(tree, dirs, Built(tree), legs, unread)


def judge(tree, dirs: dict[str, list[str]], built: Built, legs: Iterable[Leg], unread: int) -> Verdict:
    out: list[str] = []
    stale: list[tuple[Leg, str]] = []
    read = unbuilt = 0
    names: dict[tuple[str, frozenset[str] | None], Names] = {}
    texts: dict[str, RustTests] = {}
    for leg in legs:
        if not leg.filters:
            continue
        if leg.package not in dirs:
            out.append(f"{leg.where}: its package {leg.package} is no package of the tree")
            stale.append((leg, ""))
            continue
        key = (leg.package, leg.targets)
        if key not in names:
            roots: dict[str, lane_graph.Needs] = {}
            for d in dirs[leg.package]:
                stated = required_features(tree, d)
                roots.update({r: stated.get(r, _ANY) for r in target_roots(tree, d, leg.targets)})
            names[key] = crate_names(tree, roots, texts)
        # The features of a leg's build are the dear part of the reading, and a test that asks for none
        # is in every build.
        asked = [(filt, set(names[key].selected(filt, leg.exact))) for filt in leg.filters]
        read += len(asked)
        asked = [(filt, selected) for filt, selected in asked if _ANY not in selected]
        if not asked:
            continue
        features = built.features(leg)
        unbuilt += features is None
        for filt, selected in asked:
            if any(features is None or lane_graph._needs_met(asks, features) for asks in selected):
                continue
            stale.append((leg, filt))
            how = "exactly " if leg.exact else ""
            of = "every target" if leg.targets is None else ", ".join(sorted(leg.targets))
            if not selected:
                out.append(f"{leg.where}: the filter {filt!r} {how}names no test or module of {leg.package} "
                           f"({of}): the leg would list no test")
                continue
            # `cfg(any())` is met by no build, so it has no nearest set.
            missing = min((sorted(set(alt) - features) for asks in selected for alt in asks),
                          key=lambda lacks: (len(lacks), lacks), default=["what no build has"])
            out.append(f"{leg.where}: every test of {leg.package} ({of}) the filter {filt!r} {how}names is behind "
                       f"a feature the leg does not build (the nearest asks {', '.join(missing)}): the leg would "
                       "list no test")
    return Verdict(out, stale, read, unread, unbuilt)


def _identity(leg: Leg) -> str:
    """What a leg is called wherever its line of run-ci.sh stands."""
    return re.sub(rf"^{re.escape(RUNCI)}:\d+ ", f"{RUNCI} ", leg.where)


#: A module loaded from above the directory of the file that names it.
_LENT_SOURCE = re.compile(r'\s*#\[path = "(\.\./[^"]+)"')


def moved(tip, base, changed: list[str], lines: Iterable[tuple[str, str]]) -> tuple[Verdict, int]:
    """What the change of the paths `changed` from the tree `base` to `tip` adds: the verdict of the legs
    it can have moved, less what was so at `base`, and the number of those legs. A leg is moved by a change
    of its own row or call, of a source of its package or of a package that lends it one (`lines`, each
    (file, line) of `tip` that may name a module's file above its own directory), and of a manifest,
    where the features of its build are others for it."""
    if not changed:
        return Verdict([], [], 0, 0, 0), 0
    dirs, dirs_before = package_dirs(tip), package_dirs(base)
    legs, _ = every_leg(tip, dirs)
    before = {_identity(leg): leg for leg in every_leg(base, dirs_before)[0]}
    owner = {d: name for table in (dirs_before, dirs) for name, found in table.items() for d in found}

    def package_of(path: str) -> str | None:
        while path:
            path = posixpath.dirname(path)
            if path in owner:
                return owner[path]
        return None

    sources = {package_of(p) for p in changed if p.endswith((".rs", "Cargo.toml"))}
    lent = [(package_of(path), package_of(posixpath.normpath(posixpath.join(posixpath.dirname(path), m.group(1)))))
            for path, line in lines if (m := _LENT_SOURCE.match(line))]
    more = True
    while more:
        taken = {borrower for borrower, lender in lent if lender in sources} - sources
        sources |= taken
        more = bool(taken)
    built, built_before = Built(tip), Built(base)
    # A build turns on features of its package by what the manifests it reaches say, and of a package
    # whose manifests stand as they were, nothing moved.
    manifests = {package_of(p) for p in changed if p.endswith("Cargo.toml")}
    reaches = {ws.packages[k].name for side in (built, built_before) for ws in side.spaces.values()
               for k in lane_graph.reverse_closure(ws, [k for k, p in ws.packages.items() if p.name in manifests])}

    def touched(leg: Leg) -> bool:
        was = before.get(_identity(leg))
        return (leg.package in sources or was is None or was._replace(where=leg.where) != leg
                or leg.package in reaches and built.features(leg) != built_before.features(leg))

    asked = [leg for leg in legs if touched(leg)]
    seen = judge(tip, dirs, built, asked, 0)
    old = [before[k] for k in {_identity(leg) for leg, _ in seen.stale} if k in before]
    known = {(_identity(leg), filt) for leg, filt in judge(base, dirs_before, built_before, old, 0).stale}
    kept = [(said, at) for said, at in zip(seen.findings, seen.stale) if (_identity(at[0]), at[1]) not in known]
    return seen._replace(findings=[said for said, _ in kept], stale=[at for _, at in kept]), len(asked)


def of_range(root: Path, span: str) -> tuple[Verdict, int]:
    """What the commits of `<base>..<tip>` since the merge base add (`moved`)."""
    ends = span.split("..")
    if len(ends) != 2 or not all(ends):
        raise ValueError(f"{span!r} is no <base>..<tip>")
    tip = GitTree(root, ends[1])
    base = GitTree(root, git(root, "merge-base", ends[0], ends[1]).decode().strip())
    changed = git(root, "diff", "--name-only", "--no-renames", "-z", base.commit, tip.commit, "--",
                  CRATES, LEGS_TABLE, RUNCI).decode("utf-8", "replace").split("\0")[:-1]
    # The lines are asked of git, which reads the workspace in a second where this reader takes many; a
    # module is lent somewhere at every commit, so no match (git grep's exit 1) is an error like another.
    said = git(root, "grep", "-F", "-z", '#[path = "../', tip.commit, "--", f"{CRATES}/*.rs") if changed else b""
    lines = [line.partition("\0") for line in said.decode("utf-8", "replace").splitlines()]
    return moved(tip, base, changed, [(named.partition(":")[2], text) for named, _, text in lines])


def check_range(root: Path, span: str) -> int:
    seen, legs = of_range(root, span)
    for line in seen.findings:
        print(f"leg-filter: FAIL -- {line}")
    print(f"leg-filter: {legs} leg(s) the range can have moved, {seen.read} filter(s) read, {len(seen.findings)} "
          f"it leaves with no test, {seen.unbuilt} leg(s) read without the features of their build")
    return 1 if seen.findings else 0


def check(tree) -> int:
    seen = findings(tree)
    for line in seen.findings:
        print(f"leg-filter: FAIL -- {line}")
    print(f"leg-filter: {seen.read} filter(s) read, {len(seen.findings)} select no test, {seen.computed} computed "
          f"by the shell and not read, {seen.unbuilt} leg(s) read without the features of their build")
    return 1 if seen.findings else 0


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"leg-filter selftest: {name} FAILED {detail}")
        cases += 1

    # The reader of a text: which functions are tests and where, which modules it declares.
    text = ('#![allow(dead_code)]\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn a() {}\n'
            '    #[tokio::test(flavor = "multi_thread")]\n    async fn b() {}\n    #[cfg(all(test, feature = "x"))]\n'
            '    #[test]\n    pub(crate) fn c() {}\n    fn helper() {}\n    #[path = "far/d.rs"]\n    mod d;\n'
            '    proptest! {\n        #[test]\n        fn e(x in 0..1u8) {}\n    }\n}\n#[test]\nfn f() {}\n'
            'macro_rules! m { ($n:ident) => { #[test] fn $n() {} } }\nm!(g);\nstruct S;\nimpl S { #[inline] fn h() {} }\n'
            '#[cfg(feature = "y")]\nmod t;\n#[cfg(feature = "z")]\nmod u {\n    #![cfg(not(feature = "w"))]\n'
            '    #[cfg(any(feature = "p", feature = "q"))]\n    #[test]\n    pub(super) fn i() {}\n    m!(j);\n}\n'
            '#[test]\nfn k() {}\n')
    read = rust_tests(text)
    # Red if an attribute's parentheses, an async test, a `pub(crate)` or a macro's braces hide a test,
    # or a function no test attribute marks reads as one.
    expect("the tests of a text are each function a test attribute marks, by its module path",
           sorted(t for t, _ in read.tests) == ["f", "k", "tests::a", "tests::b", "tests::c", "tests::e", "u::i"],
           read.tests)
    expect("a module declaration is read with its module, its path literal and what its cfg asks",
           read.decls == ((("tests",), "d", "far/d.rs", _ANY), ((), "t", None, (("y",),))), read.decls)
    macros, made = {m for m, _ in read.macros}, {m for m, _ in read.made}
    expect("an item macro's module and the identifiers it is given are read",
           ("" in macros and "g" in made and "tests" in macros), (macros, made))
    # Red if a cfg is read as of the item before or after its own, if a module's is not of what it
    # holds, or if one that asks for no feature (`test`, `not(..)`) is read as asking.
    asked = {**dict(read.tests), **dict(read.made)}
    expect("each test is read with what the cfgs on it and on its modules ask",
           [asked[t] for t in ("tests::a", "tests::b", "tests::c", "u::i", "u::j", "k")]
           == [_ANY, _ANY, (("x",),), (("p", "z"), ("q", "z")), (("z",),), _ANY], asked)
    # Red if an inner attribute is read as of the next item, or as of nothing.
    whole = rust_tests('#![cfg(all(unix, feature = "x"))]\nuse a::b;\n#[test]\nfn a() {}\n')
    expect("a text's own cfg is asked of every test of it", whole.tests == (("a", (("x",),)),), whole.tests)

    legs = ('# the header\n\n"core:--test=t:00000003" = "core|hook|--test=t|"\n"core:--test=t:00000003 x" = ""\n'
            '"core:files::t:::00000001" = "core|hook|files::t::|"\n"core:files::t:::00000001 x" = ""\n'
            '"core:gone:::00000002" = "core|hook|gone::|"\n"core:gone:::00000002 x" = ""\n')
    runci = ('layer_x() {\n    _runci_guarded_test "X one" \\\n        cargo test -p core --test it -- files::t::a --exact\n'
             '    _runci_guarded_test "X lib" cargo test -p core --lib -- unit::b || return 1\n'
             '    _runci_guarded_test "X made" cargo test -p core --lib -- case_c\n'
             '    _runci_guarded_test "X wrong target" cargo test -p core --lib -- files::t::\n'
             '    _runci_guarded_test "X computed" cargo test -p core --features "$f" -- "$name"\n'
             '    _runci_guarded_test "X gone" cargo test -p core -- removed_test\n'
             '    _runci_guarded_test "X bin" cargo test -p core --bin core tool::tests::c >"$log" 2>&1 && return 0\n'
             '    _runci_guarded_test "X exact" cargo test -p core --test it -- files::t --exact\n'
             '    _runci_guarded_test "X made module" cargo test -p core --lib -- family_tests::\n}\n')
    files = {
        "crates/core/Cargo.toml": '[package]\nname = "core"\nversion = "0.1.0"\n',
        "crates/core/src/lib.rs": ("mod unit;\nmacro_rules! case { ($n:ident) => { #[test] fn $n() {} } }\ncase!(case_c);\n"
                                   "macro_rules! family { (tests: $t:ident) => { mod $t { #[test] fn one() {} } } }\n"
                                   "family!(tests: family_tests);\n"),
        "crates/core/src/main.rs": "mod tool;\n",
        "crates/core/src/tool.rs": "#[cfg(all(test, feature = \"x\"))]\nmod tests {\n    #[test]\n    fn c() {}\n}\n",
        # An expression macro's words name no test: `removed_test` stays gone.
        "crates/core/src/unit.rs": ("#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() {}\n}\n#[tokio::test]\nasync fn b() {}\n"
                                    "fn helper(removed_test: u8) {\n    println!(\"{}\", removed_test);\n}\n"),
        "crates/core/tests/it/main.rs": "mod files;\n",
        "crates/core/tests/it/files/mod.rs": "mod t;\n",
        "crates/core/tests/it/files/t.rs": "#[test]\nfn a() {}\n",
        LEGS_TABLE: legs,
        RUNCI: runci,
    }
    tree = MemoryTree(files)
    found, _, read, unread, _ = findings(tree)
    # Red if a filter whose test is gone reads as one that names a test, or one whose test is
    # defined (in an integration target, an inline module, an async test, a macro) reads as gone.
    expect("each filter that names nothing is a finding, and only those", sorted(found) == sorted([
        f"{LEGS_TABLE} leg core:gone:::00000002: the filter 'gone::' names no test or module of core (every "
        "target): the leg would list no test",
        f"{RUNCI}:6 (X wrong target): the filter 'files::t::' names no test or module of core (lib): the leg "
        "would list no test",
        f"{RUNCI}:8 (X gone): the filter 'removed_test' names no test or module of core (every target): the "
        "leg would list no test",
        f"{RUNCI}:10 (X exact): the filter 'files::t' exactly names no test or module of core (test:it): the "
        "leg would list no test",
    ]), found)
    expect("a computed filter is counted and not read", (read, unread) == (11, 1), (read, unread))
    # Red if a module a macro makes of an identifier it is given reads as missing under its `::`.
    expect("a filter that ends at a module a macro makes selects its tests",
           not any("family_tests" in f for f in found), found)
    expect("a test the tree still defines selects its filter",
           not any("files::t::'" in f and "leg core:files" in f for f in found), found)
    # Red if a test removed from the tree is still read as there: the fixture without it.
    gone = MemoryTree({**files, "crates/core/tests/it/files/t.rs": "fn helper() {}\n"})
    after = findings(gone).findings
    expect("removing a test turns its filters red",
           any("leg core:files::t:::00000001" in f for f in after) and any("(X one)" in f for f in after), after)

    # A package a workspace reads, so a leg's features are known: `push` is on by default and by
    # `put`, and the gated modules hold every test their filters name.
    manifest = ('[package]\nname = "gate"\nversion = "0.1.0"\n\n[features]\ndefault = ["push"]\npush = []\nput = ["push"]\n'
                'room = []\n\n[dependencies]\nbase = { path = "../base" }\n\n[[test]]\nname = "asks"\npath = "tests/asks.rs"\n'
                'required-features = ["room"]\n')
    built = {
        "crates/Cargo.toml": '[workspace]\nmembers = ["gate", "base"]\n',
        "crates/Cargo.lock": ('version = 3\n\n[[package]]\nname = "base"\nversion = "0.1.0"\n\n[[package]]\nname = "gate"\n'
                              'version = "0.1.0"\ndependencies = [\n "base",\n]\n'),
        "crates/base/Cargo.toml": '[package]\nname = "base"\nversion = "0.1.0"\n',
        "crates/base/src/lib.rs": "",
        "crates/gate/Cargo.toml": manifest,
        "crates/gate/src/lib.rs": "#[cfg(test)]\nmod tests;\n",
        "crates/gate/src/tests.rs": ('#[cfg(feature = "push")]\nmod reader_room;\nmod split {\n    #[cfg(feature = "room")]\n'
                                     '    #[test]\n    fn a() {}\n    #[cfg(feature = "push")]\n    #[test]\n    fn b() {}\n}\n'),
        "crates/gate/src/tests/reader_room.rs": "#[test]\nfn a() {}\n",
        "crates/gate/tests/asks.rs": "#[test]\nfn a() {}\n",
        "crates/gate/tests/held.rs": '#![cfg(feature = "room")]\n#[test]\nfn a() {}\n',
        "crates/gate/tests/it/main.rs": "mod files;\n",
        "crates/gate/tests/it/files/mod.rs": '#[cfg(feature = "push")]\nmod put;\n',
        "crates/gate/tests/it/files/put.rs": "#[test]\nfn a() {}\n",
    }

    def of(rows: list[str], calls: str = "") -> Verdict:
        return findings(MemoryTree({**built, LEGS_TABLE: row_table.legs_text(rows), RUNCI: calls}))

    out = of(["gate|hook|-default|tests::reader_room::", "gate|hook|-default,room|tests::reader_room::",
              "gate|hook|-default,push|tests::reader_room::", "gate|hook|-default,put|tests::reader_room::",
              "gate|hook|room|tests::reader_room::", "gate|hook|-default|tests::split::", "gate|hook|-default,room|tests::split::",
              "gate|hook|-default|--test=put", "gate|hook|room|--test=put", "gate|hook|-default|--test=held",
              "gate|hook|room|--test=held", "gate|hook|push|--test-target=asks", "gate|hook|room|--test-target=asks",
              "gate|hook|@env:WZ_A=b,-default|"])
    behind = ("every test of gate ({}) the filter {!r} names is behind a feature the leg does not build (the nearest "
              "asks {}): the leg would list no test")
    # Red if a leg without the default set passes a filter whose every test asks for a feature of that set
    # (the two `reader_room` rows), if one that names the feature, or one that turns it on, is refused,
    # or if a filter that keeps one test is. The table's rows are sorted, so the names carry their places.
    expect("a filter whose every test is behind a feature the leg does not build is a finding", sorted(out.findings) == sorted([
        f"{LEGS_TABLE} leg gate:tests::reader_room:::0: " + behind.format("every target", "tests::reader_room::", "push"),
        f"{LEGS_TABLE} leg gate:tests::reader_room:::1: " + behind.format("every target", "tests::reader_room::", "push"),
        f"{LEGS_TABLE} leg gate:tests::split:::5: " + behind.format("every target", "tests::split::", "push"),
        f"{LEGS_TABLE} leg gate:--test=put:7: " + behind.format("tests", "files::put::", "push"),
        f"{LEGS_TABLE} leg gate:--test=held:9: " + behind.format("root:tests/held.rs", "", "room"),
        f"{LEGS_TABLE} leg gate:--test-target=asks:11: " + behind.format("test:asks", "", "room"),
        f"{LEGS_TABLE} leg gate:*:13: " + behind.format("every target", "", "push"),
    ]), "\n".join(out.findings))
    expect("the features of every leg of a package a workspace reads are read", out.unbuilt == 0, out.unbuilt)
    calls = ('layer_x() {\n    _runci_guarded_test "a" cargo test -p gate --no-default-features --lib -- reader_room::\n'
             '    _runci_guarded_test "b" cargo test -p gate --no-default-features --features "room,put" --lib -- reader_room::\n'
             '    _runci_guarded_test "c" cargo test -p gate --no-default-features --features "$f" --lib -- reader_room::\n'
             '    _runci_guarded_test "d" cargo test -p gate --no-default-features --all-features --lib -- reader_room::\n'
             '    _runci_guarded_test "e" cargo test -p gate --lib -- reader_room::\n}\n')
    out = of([], calls)
    # Red if a call's feature words are read into its filters, or a computed one is taken for none.
    expect("a call is read with the features it names, and one that computes them without", (out.findings, out.unbuilt) == (
        [f"{RUNCI}:2 (a): " + behind.format("lib", "reader_room::", "push")], 2), out)
    # A range: the tests move with no word to the table, main is already wrong about another package, and
    # a third loads the first's sources.
    def package(name: str) -> str:
        return f'[package]\nname = "{name}"\nversion = "0.1.0"\n\n[features]\nroom = []\n'

    def table(*rows: str) -> dict[str, str]:
        return {LEGS_TABLE: row_table.legs_text(list(rows))}

    def shift(old: dict[str, str], new: dict[str, str | None]) -> tuple[dict[str, str], tuple[Verdict, int]]:
        """The files after a change, and what `moved` says of it."""
        now = {path: text for path, text in {**old, **new}.items() if text is not None}
        lines = [(p, line) for p, text in now.items() if p.endswith(".rs") for line in text.splitlines()]
        return now, moved(MemoryTree(now), MemoryTree(old), list(new), lines)

    names = ("borrower", "core", "far", "mid", "other")
    deps = {"far": "mid", "mid": "far"}

    def mid(on: str) -> str:
        return package("mid") + f'\n[dependencies]\nfar = {{ path = "../far"{on} }}\n'

    core, borrower, other = "core|hook||old::|", "borrower|hook||shared::old::|", "other|hook||gone::|"
    start = {
        "crates/Cargo.toml": f"[workspace]\nmembers = {list(names)}\n".replace("'", '"'),
        "crates/Cargo.lock": "version = 3\n" + "".join(
            f'\n[[package]]\nname = "{n}"\nversion = "0.1.0"\n'
            + (f'dependencies = [\n "{deps[n]}",\n]\n' if n in deps else "") for n in names),
        **{f"crates/{n}/Cargo.toml": package(n) for n in names},
        "crates/far/Cargo.toml": package("far") + '\n[dev-dependencies]\nmid = { path = "../mid" }\n',
        "crates/mid/Cargo.toml": mid(', features = ["room"]'), "crates/mid/src/lib.rs": "",
        "crates/core/src/lib.rs": "mod old;\n", "crates/core/src/old.rs": "#[test]\nfn a() {}\n",
        "crates/other/src/lib.rs": "#[test]\nfn b() {}\n",
        "crates/borrower/src/lib.rs": '#[path = "../../core/src/lib.rs"]\nmod shared;\n',
        "crates/far/src/lib.rs": '#[cfg(feature = "room")]\nmod held {\n    #[test]\n    fn c() {}\n}\n',
        RUNCI: 'layer_x() {\n    _runci_guarded_test "gone" cargo test -p other -- gone::\n}\n',
        **table(core, other, borrower, "far|hook||held::|")}
    expect("CONTROL: before the change one leg and one call name no test",
           [leg.package for leg, _ in findings(MemoryTree(start)).stale] == ["other", "other"])
    to_new: dict[str, str | None] = {"crates/core/src/lib.rs": "mod new;\n", "crates/core/src/old.rs": None,
                                     "crates/core/src/new.rs": "#[test]\nfn a() {}\n"}
    stale, got = shift(start, to_new)
    # Red if a moved test is not said of its own package or of one that loads its source, or if what
    # main had already is laid on the change.
    expect("a change that moves tests answers for the filters it leaves, and for no other",
           ([leg.package for leg, _ in got[0].stale], got[1]) == (["borrower", "core"], 2), got)
    _, got = shift(start, {**to_new, **table("core|hook||new::|", other, "borrower|hook||shared::new::|", "far|hook||held::|")})
    expect("CONTROL: the same move with its rows passes", got[0].findings == [] and got[1] == 2, got)
    # Red if what main had wrong of a package the change moves is laid on it: the call's line moves too.
    _, got = shift(start, {"crates/other/src/lib.rs": "#[test]\nfn e() {}\n", RUNCI: "\n" + start[RUNCI]})
    expect("a package main already had wrong is asked and not refused", got[0].findings == [] and got[1] == 2, got)
    # Red if a row whose filter a change writes wrong is not read, though no source moved.
    _, got = shift(start, table(core, other, borrower, "far|hook||hold::|"))
    expect("a change that writes a leg answers for it", [leg.package for leg, _ in got[0].stale] == ["far"], got)
    # Red if a manifest of another package that stops turning the feature on is passed over: `mid`,
    # which the tests of `far` use, asks for `far` with it, and no source or row moves.
    _, got = shift(start, {"crates/mid/Cargo.toml": mid("")})
    expect("a manifest that turns a feature off answers for the legs it leaves",
           ([leg.package for leg, _ in got[0].stale], got[1]) == (["far"], 1), got)
    expect("a change of nothing it reads is asked nothing", shift(start, {})[1][1] == 0)
    print(f"leg-filter selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="the checkout's tree")
    mode.add_argument("--range", metavar="BASE..TIP", help="what the commits since the merge base leave with no test")
    mode.add_argument("--selftest", action="store_true")
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.range is None:
        return check(WorkTree(args.root))
    try:
        return check_range(args.root, args.range)
    except (GitError, ValueError) as err:
        print(f"leg-filter: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
