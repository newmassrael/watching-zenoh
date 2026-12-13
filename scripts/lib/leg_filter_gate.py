#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a leg's test filter names a test or a module the tree defines.

## The defect

A leg runs `cargo test` with a filter, and the filter is a name: when the test it named is
removed or renamed, the filter stays and selects nothing. Nothing read that before the leg ran:
the leg's judge (`scripts/lib/test_legs.py`) refuses a leg that lists no test, but only when the
leg runs, and a leg of the non-default table runs at night. A refactor that dropped the tests of a
feature left a leg of the table filtering on a module that no longer held one, and the first word
of it was the night's `lists no test`.

## What is read

The legs are those of the non-default table (`scripts/lib/nondefault_test_legs.toml`, a filter that
is a module path or a bare name; a `--test=` or `--test-target=` filter is `row_table`'s) and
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

A filter that names nothing of the targets its leg selects is a finding, with the leg and the
filter. What this does not see: a cfg that leaves the named test out of the leg's build (the judge
reads that when the leg runs), and a test a macro names by an identifier it computes.

  python3 scripts/lib/leg_filter_gate.py --check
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
from git_tree import MemoryTree, WorkTree  # noqa: E402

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


class RustTests(NamedTuple):
    """The tests a Rust text defines and the modules it declares, by their paths inside it."""

    #: the path of each function a test attribute marks (`_TEST_ATTRIBUTES`), through the
    #: inline modules that hold it (`tests::a`)
    tests: tuple[str, ...]
    #: (the inline modules that hold it, its name, its `#[path]` literal) of each `mod name;`
    decls: tuple[tuple[tuple[str, ...], str, str | None], ...]
    #: the path of each identifier a macro invoked where an item stands is given: a test such a
    #: macro defines is named by one of them
    made: tuple[str, ...]
    #: the path of the module (`""` the text's own) of each macro invoked where an item stands,
    #: which may define a test under a name its text does not spell
    macros: tuple[str, ...]


#: The last segment of an attribute that makes a function a test: libtest's, an async runtime's
#: (`tokio::test`) and a test-case framework's.
_TEST_ATTRIBUTES = frozenset({"test", "rstest", "test_case"})
#: The stack entry of a `macro_rules!` body.
_TEMPLATE = "<macro_rules>"


def rust_tests(text: str) -> RustTests:
    """The tests a Rust text defines (each function a test attribute marks, inside a macro's
    tokens too, where such a macro passes it through) and the modules it declares, each by its path
    through the inline modules that hold it."""
    toks = lane_graph._rust_tokens(text, lane_graph._RUST_ALL_MARK)
    # Per open bracket: the inline module whose body it is, `_TEMPLATE` for a `macro_rules!` body
    # (whose items are made where the macro is invoked), else None.
    stack: list[str | None] = []
    template = False
    attrs: list[str] = []
    path: str | None = None
    opens: str | None = None
    tests: list[str] = []
    macros: list[str] = []
    decls: list[tuple[tuple[str, ...], str, str | None]] = []
    made: list[str] = []
    n = len(toks)
    i = 0
    while i < n:
        kind, value = toks[i][0], toks[i][1]
        held = tuple(s for s in stack if s is not None and s is not _TEMPLATE)
        if _TEMPLATE in stack:
            if kind == "p" and value in lane_graph._OPENS:
                stack.append(None)
            elif kind == "p" and value in lane_graph._CLOSES and stack:
                stack.pop()
            i += 1
            continue
        if kind == "i" and value == "macro_rules":
            template = True
        if kind == "p" and value == "#":
            at = i + 2 if i + 1 < n and lane_graph._is(toks[i + 1], "p", "!") else i + 1
            if at < n and lane_graph._is(toks[at], "p", "["):
                close = lane_graph._closing(toks, at)
                inner = toks[at + 1:close] if close is not None else toks[at + 1:]
                names: list[str] = []
                for tok in inner:
                    if tok[0] != "i":
                        break
                    names.append(tok[1])
                attrs.append("::".join(names))
                if names == ["path"] and len(inner) > 1 and inner[1][0] == "s":
                    path = inner[1][1]
                i = n if close is None else close + 1
                continue
        if kind == "i" and value == "mod" and i + 2 < n and toks[i + 1][0] == "i":
            name = toks[i + 1][1]
            if lane_graph._is(toks[i + 2], "p", ";"):
                decls.append((held, name, path))
            elif lane_graph._is(toks[i + 2], "p", "{"):
                opens = name
            attrs, path = [], None
            i += 2
            continue
        if kind == "i" and value == "fn" and i + 1 < n and toks[i + 1][0] == "i":
            if any(a.rsplit("::", 1)[-1] in _TEST_ATTRIBUTES for a in attrs):
                tests.append("::".join((*held, toks[i + 1][1])))
            attrs, path = [], None
            i += 2
            continue
        if (kind == "p" and value == "!" and i >= 1 and toks[i - 1][0] == "i" and toks[i - 1][1] != "macro_rules"
                and i + 1 < n and toks[i + 1][0] == "p" and toks[i + 1][1] in lane_graph._OPENS):
            close = lane_graph._closing(toks, i + 1)
            if close is not None and all(s is not None for s in stack):
                macros.append("::".join(held))
                made.extend("::".join((*held, t[1])) for t in toks[i + 2:close] if t[0] == "i")
        # A brace or a semicolon ends an item, and the attributes before it are that item's; the
        # parentheses of `pub(crate)` or of a where clause end none.
        if kind == "p" and value in lane_graph._OPENS:
            stack.append(_TEMPLATE if template else opens if value == "{" else None)
            opens, template = None, False
            if value == "{":
                attrs, path = [], None
        elif kind == "p" and value in lane_graph._CLOSES:
            if stack:
                stack.pop()
            if value == "}":
                attrs, path = [], None
        elif kind == "p" and value == ";":
            attrs, path, template = [], None, False
        i += 1
    return RustTests(tuple(tests), tuple(decls), tuple(made), tuple(macros))


class Names(NamedTuple):
    """What a filter may select in some targets of a package."""

    tests: frozenset[str]
    #: the path of each identifier a macro invoked where an item stands is given
    made: frozenset[str]
    #: the path of each module in which a macro is invoked where an item stands
    macros: frozenset[str]

    def selects(self, filt: str, exact: bool) -> bool:
        if exact:
            return filt in self.tests or filt in self.made
        # A macro's tests are under its module, by names its text may not spell, and under a module
        # it makes of an identifier it is given (a closure family's `tests: <name>`).
        return (any(filt in t for t in self.tests) or any(filt in m + "::" for m in self.made)
                or any(filt in (m + "::" if m else "") for m in self.macros))


class Leg(NamedTuple):
    """One leg's filters: where it is, its package, the targets it selects (None for every one)
    and its literal filters."""

    where: str
    package: str
    targets: frozenset[str] | None
    filters: tuple[str, ...]
    exact: bool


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
    """The roots of the targets of the package in `d` that `targets` selects: `lib`, `bins`,
    a kind of `lane_graph.TARGET_TABLES` or `<table>:<name>` of one target; None selects every one."""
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


def crate_names(tree, roots: Iterable[str]) -> Names:
    """The tests, modules and macro-given names of the crates whose roots are `roots`, each from
    its root through every module a `mod` item loads."""
    tests: set[str] = set()
    made: set[str] = set()
    macros: set[str] = set()
    for root in roots:
        queue: list[tuple[str, tuple[str, ...], bool]] = [(root, (), True)]
        seen: set[tuple[str, tuple[str, ...]]] = set()
        while queue:
            path, prefix, mod_rs = queue.pop()
            if (path, prefix) in seen or path not in tree.entries:
                continue
            seen.add((path, prefix))
            found = rust_tests(tree.text(path) or "")
            head = "::".join(prefix)

            def full(name: str) -> str:
                return f"{head}::{name}" if head else name

            tests.update(full(t) for t in found.tests)
            made.update(full(m) for m in found.made)
            macros.update(full(m) if m else head for m in found.macros)
            children = posixpath.dirname(path) if mod_rs else path[:-3]
            for inner, name, lit in found.decls:
                base = posixpath.join(children, *inner)
                if lit is not None:
                    at = posixpath.dirname(path) if not inner else base
                    child = posixpath.normpath(posixpath.join(at, lit))
                    queue.append((child, (*prefix, *inner, name), True))
                    continue
                for child, child_mod_rs in ((posixpath.join(base, f"{name}.rs"), False),
                                            (posixpath.join(base, name, "mod.rs"), True)):
                    if child in tree.entries:
                        queue.append((child, (*prefix, *inner, name), child_mod_rs))
                        break
    return Names(frozenset(tests), frozenset(made), frozenset(macros))


def table_legs(tree) -> list[Leg]:
    """The legs of the non-default table whose filter is a name libtest reads."""
    out: list[Leg] = []
    for leg in row_table.legs(row_table.parse(tree.text(LEGS_TABLE) or "")):
        if not leg.filter or leg.filter.startswith(("--test=", "--test-target=")):
            continue
        out.append(Leg(f"{LEGS_TABLE} leg {leg.name}", leg.package, None, (leg.filter,), False))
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
                elif flag in ("--test", "--bin", "--example", "--bench"):
                    targets.add(f"{flag[2:]}:{value}")
            elif w in ("--lib", "--bins", "--tests", "--examples", "--benches"):
                targets.add(w[2:])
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
    if package is None or "$" in package or not filters:
        return None if package is None or "$" in package else Leg(where, package, None, (), exact)
    return Leg(where, package, None if not targets or "*" in targets else frozenset(targets), tuple(filters), exact)


def findings(tree) -> tuple[list[str], int, int]:
    """(each filter that names nothing, the number of filters read, the number not read)."""
    dirs = package_dirs(tree)
    guarded, unread = guarded_legs(tree)
    out: list[str] = []
    read = 0
    names: dict[tuple[str, frozenset[str] | None], Names] = {}
    for leg in table_legs(tree) + guarded:
        if not leg.filters:
            continue
        if leg.package not in dirs:
            out.append(f"{leg.where}: its package {leg.package} is no package of the tree")
            continue
        key = (leg.package, leg.targets)
        if key not in names:
            roots = [r for d in dirs[leg.package] for r in target_roots(tree, d, leg.targets)]
            names[key] = crate_names(tree, roots)
        for filt in leg.filters:
            read += 1
            if not names[key].selects(filt, leg.exact):
                how = "exactly " if leg.exact else ""
                selected = "every target" if leg.targets is None else ", ".join(sorted(leg.targets))
                out.append(f"{leg.where}: the filter {filt!r} {how}names no test or module of {leg.package} "
                           f"({selected}): the leg would list no test")
    return out, read, unread


def check(root: Path) -> int:
    found, read, unread = findings(WorkTree(root))
    for line in found:
        print(f"leg-filter: FAIL -- {line}")
    print(f"leg-filter: {read} filter(s) read, {len(found)} name nothing, {unread} computed by the shell "
          "and not read")
    return 1 if found else 0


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
            '#[cfg(feature = "y")]\nmod t;\n')
    read = rust_tests(text)
    # Red if an attribute's parentheses, an async test, a `pub(crate)` or a macro's braces hide a test,
    # or a function no test attribute marks reads as one.
    expect("the tests of a text are each function a test attribute marks, by its module path",
           sorted(read.tests) == ["f", "tests::a", "tests::b", "tests::c", "tests::e"], read.tests)
    expect("a module declaration is read with its module and its path literal",
           read.decls == ((("tests",), "d", "far/d.rs"), ((), "t", None)), read.decls)
    expect("an item macro's module and the identifiers it is given are read",
           ("" in read.macros and "g" in read.made and "tests" in read.macros), (read.macros, read.made))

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
    found, read, unread = findings(tree)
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
    expect("a computed filter is counted and not read", (read, unread) == (10, 1), (read, unread))
    # Red if a module a macro makes of an identifier it is given reads as missing under its `::`.
    expect("a filter that ends at a module a macro makes selects its tests",
           not any("family_tests" in f for f in found), found)
    expect("a test the tree still defines selects its filter",
           not any("files::t::'" in f and "leg core:files" in f for f in found), found)
    # Red if a test removed from the tree is still read as there: the fixture without it.
    gone = MemoryTree({**files, "crates/core/tests/it/files/t.rs": "fn helper() {}\n"})
    after, _, _ = findings(gone)
    expect("removing a test turns its filters red",
           any("leg core:files::t:::00000001" in f for f in after) and any("(X one)" in f for f in after), after)
    print(f"leg-filter selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    return check(args.root)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
