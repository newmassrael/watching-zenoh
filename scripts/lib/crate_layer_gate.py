#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the layers of a Cargo workspace and the link-time hooks of
its programs, held to one table: a dependency points down, a library leaves a hook to the program
and never fills it, and every program fills each hook it needs exactly once.

    crate_layer_gate.py --check [--table PATH]
    crate_layer_gate.py --selftest
    crate_layer_gate.py --hook-of SYMBOL [--table PATH]

## Why

A C program linked against the zenoh-c library of the tokio engine found
`_critical_section_1_0_acquire` undefined. The chain: a door that reads a certificate named
the whole rustls channel crate, which named the cooperative runtime, which asks the program for a
`critical-section` implementation, and nothing in that program gives one. A `cdylib`
links with the symbol undefined, and the C program's link is the first to say so. Each step of the
chain was a reasonable local choice; what was missing is a rule about the whole: which crates may
stand on which, and who answers for the few things a program has exactly one of.

The rule is the textbook one. Dependencies point from the less stable to the more stable, so a
workspace is a stack of layers and an edge goes down (the Acyclic and Stable Dependencies
Principles). A library states that it needs a global (an allocator, a panic handler, a critical
section) and the final artifact chooses it, as Rust does for `#[global_allocator]`,
`#[panic_handler]` and `critical_section::set_impl!`. Cargo features only add, so a
feature never turns another off. The table (`deploy/crate_layers.toml`, or the `--table`
given) states the layers and the hooks, and this gate holds the workspace to it. The last evidence
is the built library itself: the symbols it leaves its program to define, which
`--hook-of` names the hook of (docs/design/crate-layers-and-hooks.md, section 5).

The table names its workspace by its manifest, from the root the table names, so any Cargo
workspace is held by a table of its own (a pinning repository's included).

## The table

    schema = "wz-crate-layers/1"
    manifest = "Cargo.toml"                 the workspace, from the root
    root = ".."                             the root, from the table's directory
    runtimes = ["tokio", ...]               crates that are an async runtime
    shipped = ["x.toml", ...]               the files that list what is built to ship, from the
                                            table's directory

    [[layer]]                               bottom first
    name, about, members = [...]
    runtime_free = true                     reaches no runtime, directly or through a crate
    chooses = true                          a program's last crate: may fill a hook
    build_only = true                       named only as a build-dependency
    tests = true                            test programs and their support

    [[peer]]  crate, on = [...]             an edge inside one layer, declared
    [[hook]]  name, about, symbols = [...], counted = true|false
    [[need]]  hook, crate, when = [...], unless = [...], waived_by = [...], targets = [...], why
    [[provide]] hook = [...], crate + feature | macro, test_only, why
    [[form]]  name, package, manifest, features, default_features, target, outside, about
    [[accepted]] rule, subject, why         a finding not yet repaid, and why

A need holds when its crate is in the program with every feature of `when`, none of `unless`
and none of `waived_by`, on a target of `targets` when it names any. The two lists differ in
who may name them: `unless` is a form of the crate that takes another path (a host's own lock
under `std`), which any crate may select; `waived_by` is a statement about the whole program
(one context of execution, so no section is needed), which only the program may make, as only it
may fill a hook. A provide is a crate's feature, or a macro the program's own source expands. A form is one
program: a package built with its features for a target; `outside` names the hooks its
non-Rust part fills (a C image's glue). A hook is counted when the toolchain does not count it
itself: a missing or second `#[global_allocator]` is refused by rustc, a missing
`critical-section` implementation is found by the C program's linker.

## The rules

    UNLAYERED     a workspace member in no layer, or in two; a layer member that is no member
    UPWARD        a dependency (normal or build, optional or not) on a crate of a higher layer
    PEER          a dependency inside one layer no peer row declares; a peer row naming none
    RUNTIME       a crate of a runtime-free layer that reaches a runtime crate
    BUILD-ONLY    a build-only crate named as a normal dependency, or a build-dependency on a
                  crate that is not build-only
    FORMLESS      a member with a program target (bin, cdylib, staticlib) and no form
    CHOSEN-BELOW  a library that turns a provider or a waiver on for every program it is in: in a
                  dependency's own feature list, or in its default features (a feature of its own
                  that forwards one is the choice of whoever turns it on); or whose own code
                  fills a hook outside a macro its program expands
    TEST-ONLY     a test-only provider turned on by anything but a dev-dependency, or in a form; and
                  a crate's `test-support` feature turned on outside a tests layer by anything but a
                  dev-dependency (a dependency's own feature list, any other feature of any crate),
                  in a form with no crate of a tests layer, or by name in a `shipped` file
    UNFILLED      a form that needs a counted hook and fills it nowhere
    FILLED-TWICE  a form that fills a counted hook more than once
    EXCLUSIVE     a library guard (`compile_error!`) that refuses the union of two selections
                  it accepts: the feature sets the crate builds with are not closed under union,
                  so two dependents that each chose well break the program they meet in
    STALE         an accepted row that holds no current finding
    MALFORMED     the table, a manifest or a form does not read

An accepted row holds its finding out of the verdict and is printed with its reason; a finding with
no row fails. The rows only fall: one whose finding is gone is STALE.

## Exit status

0 when the workspace holds, 1 for a finding, 2 for a table or a workspace that does not read.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from collections.abc import Callable, Iterable, Mapping
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from itertools import product
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rust_comments import strip_comments  # noqa: E402
from verify_plan import LANE_ENV, parse_tree  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402
from wz_config import TEST_SUPPORT_FEATURE  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_TABLE = ROOT / "deploy" / "crate_layers.toml"
SCHEMA = "wz-crate-layers/1"

PROGRAM_KINDS = frozenset({"bin", "cdylib", "staticlib"})
LIBRARY_KINDS = frozenset({"lib", "rlib", "cdylib", "staticlib", "proc-macro"})
IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
VALUE = re.compile(r'"([^"]*)"')

Atom = Callable[[str, "str | None"], "bool | None"]


class Malformed(Exception):
    """A table or a workspace that does not read, said in a sentence."""


# ---------------------------------------------------------------------------------------------
# The table
# ---------------------------------------------------------------------------------------------


@dataclass(frozen=True)
class Layer:
    name: str
    rank: int
    members: tuple[str, ...]
    runtime_free: bool = False
    chooses: bool = False
    build_only: bool = False
    tests: bool = False


@dataclass(frozen=True)
class Hook:
    name: str
    symbols: tuple[str, ...]
    counted: bool


@dataclass(frozen=True)
class Need:
    hook: str
    crate: str
    when: tuple[str, ...] = ()
    unless: tuple[str, ...] = ()
    waived_by: tuple[str, ...] = ()
    targets: tuple[str, ...] = ()


@dataclass(frozen=True)
class Provide:
    hooks: tuple[str, ...]
    crate: str | None = None
    feature: str | None = None
    macro: str | None = None
    test_only: bool = False


@dataclass(frozen=True)
class Form:
    name: str
    package: str
    manifest: str
    features: tuple[str, ...] = ()
    default_features: bool = True
    target: str | None = None
    outside: tuple[str, ...] = ()


@dataclass(frozen=True)
class Accepted:
    rule: str
    subject: str
    why: str


@dataclass
class Table:
    manifest: str
    root: Path
    runtimes: frozenset[str]
    layers: list[Layer]
    peers: dict[str, frozenset[str]]
    hooks: dict[str, Hook]
    needs: list[Need]
    provides: list[Provide]
    forms: list[Form]
    accepted: list[Accepted]
    shipped: tuple[Path, ...] = ()

    def layer_of(self, crate: str) -> Layer | None:
        for layer in self.layers:
            if crate in layer.members:
                return layer
        return None


def _strs(row: Mapping, key: str, where: str) -> tuple[str, ...]:
    value = row.get(key, [])
    if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
        raise Malformed(f"{where}: {key} is not a list of strings")
    return tuple(value)


def _str(row: Mapping, key: str, where: str, default: str | None = None) -> str:
    value = row.get(key, default)
    if not isinstance(value, str) or not value:
        raise Malformed(f"{where}: {key} is not a string")
    return value


def _bool(row: Mapping, key: str, where: str, default: bool = False) -> bool:
    value = row.get(key, default)
    if not isinstance(value, bool):
        raise Malformed(f"{where}: {key} is not true or false")
    return value


def _known(row: Mapping, keys: set[str], where: str) -> None:
    extra = sorted(set(row) - keys)
    if extra:
        raise Malformed(f"{where}: unknown key(s) {', '.join(extra)}")


def read_table(text: str, base: Path) -> Table:
    """The table in `text`, its root named from `base` (the table's directory)."""
    try:
        doc = read_decl_toml(text)
    except ValueError as e:
        raise Malformed(f"the table does not read: {e}") from None
    _known(doc, {"schema", "manifest", "root", "runtimes", "shipped", "layer", "peer", "hook", "need",
                 "provide", "form", "accepted"}, "the table")
    if doc.get("schema") != SCHEMA:
        raise Malformed(f"the table's schema is {doc.get('schema')!r}, not {SCHEMA!r}")
    manifest = _str(doc, "manifest", "the table")
    root = (base / _str(doc, "root", "the table", ".")).resolve()
    layers: list[Layer] = []
    for rank, row in enumerate(doc.get("layer", [])):
        where = f"layer {rank + 1}"
        _known(row, {"name", "about", "members", "runtime_free", "chooses", "build_only", "tests"},
               where)
        name = _str(row, "name", where)
        if any(layer.name == name for layer in layers):
            raise Malformed(f"{where}: layer {name} is named twice")
        where = f"layer {name}"
        _str(row, "about", where)
        layers.append(Layer(name, rank, _strs(row, "members", where),
                            _bool(row, "runtime_free", where), _bool(row, "chooses", where),
                            _bool(row, "build_only", where), _bool(row, "tests", where)))
    if not layers:
        raise Malformed("the table has no layer")
    peers: dict[str, frozenset[str]] = {}
    for row in doc.get("peer", []):
        _known(row, {"crate", "on"}, "a peer row")
        crate = _str(row, "crate", "a peer row")
        if crate in peers:
            raise Malformed(f"peer row of {crate}: named twice")
        peers[crate] = frozenset(_strs(row, "on", f"peer row of {crate}"))
    hooks: dict[str, Hook] = {}
    for row in doc.get("hook", []):
        _known(row, {"name", "about", "symbols", "counted"}, "a hook row")
        name = _str(row, "name", "a hook row")
        if name in hooks:
            raise Malformed(f"hook {name}: named twice")
        _str(row, "about", f"hook {name}")
        hooks[name] = Hook(name, _strs(row, "symbols", f"hook {name}"),
                           _bool(row, "counted", f"hook {name}"))
    needs: list[Need] = []
    for row in doc.get("need", []):
        _known(row, {"hook", "crate", "when", "unless", "waived_by", "targets", "why"}, "a need row")
        need = Need(_str(row, "hook", "a need row"), _str(row, "crate", "a need row"),
                    _strs(row, "when", "a need row"), _strs(row, "unless", "a need row"),
                    _strs(row, "waived_by", "a need row"), _strs(row, "targets", "a need row"))
        if need.hook not in hooks:
            raise Malformed(f"need of {need.crate}: no hook {need.hook}")
        needs.append(need)
    provides: list[Provide] = []
    for row in doc.get("provide", []):
        _known(row, {"hook", "crate", "feature", "macro", "test_only", "why"}, "a provide row")
        names = _strs(row, "hook", "a provide row")
        crate, feature, macro = row.get("crate"), row.get("feature"), row.get("macro")
        if (crate is None) == (macro is None) or (crate is not None and not feature):
            raise Malformed(f"provide of {', '.join(names)}: a crate and its feature, or a macro")
        for name in names:
            if name not in hooks:
                raise Malformed(f"provide of {crate or macro}: no hook {name}")
        provides.append(Provide(names, crate, feature, macro,
                                _bool(row, "test_only", "a provide row")))
    forms: list[Form] = []
    for row in doc.get("form", []):
        _known(row, {"name", "package", "manifest", "features", "default_features", "target",
                     "outside", "about"}, "a form row")
        name = _str(row, "name", "a form row")
        if any(form.name == name for form in forms):
            raise Malformed(f"form {name}: named twice")
        where = f"form {name}"
        target = row.get("target")
        if target is not None and not isinstance(target, str):
            raise Malformed(f"{where}: target is not a string")
        outside = _strs(row, "outside", where)
        for hook in outside:
            if hook not in hooks:
                raise Malformed(f"{where}: no hook {hook}")
        forms.append(Form(name, _str(row, "package", where), _str(row, "manifest", where, manifest),
                          _strs(row, "features", where), _bool(row, "default_features", where, True),
                          target, outside))
    accepted = []
    for row in doc.get("accepted", []):
        _known(row, {"rule", "subject", "why"}, "an accepted row")
        accepted.append(Accepted(_str(row, "rule", "an accepted row"),
                                 _str(row, "subject", "an accepted row"),
                                 _str(row, "why", "an accepted row")))
    return Table(manifest, root, frozenset(_strs(doc, "runtimes", "the table")), layers, peers,
                 hooks, needs, provides, forms, accepted,
                 tuple(base / name for name in _strs(doc, "shipped", "the table")))


# ---------------------------------------------------------------------------------------------
# cfg predicates, read three-valued: True, False, or None for an atom nothing here can know
# ---------------------------------------------------------------------------------------------


def parse_cfg(text: str) -> tuple:
    """A `cfg(...)` body as a tree: ("all" | "any", [...]), ("not", x), ("atom", key, value)."""
    pos = 0

    def skip() -> None:
        nonlocal pos
        while pos < len(text) and text[pos].isspace():
            pos += 1

    def node() -> tuple:
        nonlocal pos
        skip()
        m = IDENT.match(text, pos)
        if not m:
            raise ValueError(f"no predicate at {pos} of {text!r}")
        word, pos = m.group(0), m.end()
        skip()
        if word in ("all", "any", "not") and text[pos:pos + 1] == "(":
            pos += 1
            items = []
            skip()
            while pos < len(text) and text[pos] != ")":
                items.append(node())
                skip()
                if text[pos:pos + 1] == ",":
                    pos += 1
                    skip()
            if pos >= len(text):
                raise ValueError(f"an unclosed {word}( in {text!r}")
            pos += 1
            if word == "not":
                if len(items) != 1:
                    raise ValueError(f"not() of {len(items)} predicates in {text!r}")
                return ("not", items[0])
            return (word, items)
        if text[pos:pos + 1] == "=":
            pos += 1
            skip()
            m = VALUE.match(text, pos)
            if not m:
                raise ValueError(f"no value for {word} in {text!r}")
            pos = m.end()
            return ("atom", word, m.group(1))
        return ("atom", word, None)

    tree = node()
    skip()
    if pos != len(text):
        raise ValueError(f"text after the predicate in {text!r}")
    return tree


def eval_cfg(tree: tuple, atom: Atom) -> bool | None:
    if tree[0] == "atom":
        return atom(tree[1], tree[2])
    if tree[0] == "not":
        inner = eval_cfg(tree[1], atom)
        return None if inner is None else not inner
    values = [eval_cfg(t, atom) for t in tree[1]]
    if tree[0] == "all":
        if False in values:
            return False
        return None if None in values else True
    if True in values:
        return True
    return None if None in values else False


def cfg_atoms(tree: tuple) -> set[tuple[str, str | None]]:
    if tree[0] == "atom":
        return {(tree[1], tree[2])}
    if tree[0] == "not":
        return cfg_atoms(tree[1])
    out: set[tuple[str, str | None]] = set()
    for t in tree[1]:
        out |= cfg_atoms(t)
    return out


def target_atom(triple: str | None) -> Atom:
    """What a target triple alone says of `unix`, `windows` and the `target_*`
    keys; the host's when no triple is named, which is unknown here."""
    if triple is None:
        return lambda key, value: None
    parts = triple.split("-")
    arch = parts[0]
    system = parts[2] if len(parts) > 2 else "none"
    env = parts[3] if len(parts) > 3 else ""
    system = {"darwin": "macos"}.get(system, system)
    unix = ("linux", "macos", "freebsd", "netbsd", "openbsd", "android", "illumos")
    family = "unix" if system in unix else "windows" if system == "windows" else None

    def atom(key: str, value: str | None) -> bool | None:
        if value is None:
            return {"unix": family == "unix", "windows": family == "windows"}.get(key)
        if key == "target_os":
            return system == value
        if key == "target_family":
            return family == value
        if key == "target_env":
            return env == value
        if key == "target_arch":
            return arch.startswith(("arm", "thumb")) if value == "arm" else arch.startswith(value)
        return None

    return atom


def _not_test(key: str, value: str | None) -> bool | None:
    """A library's own build: not its test build, and every other atom unknown."""
    return False if (key, value) == ("test", None) else None


# ---------------------------------------------------------------------------------------------
# Rust sources: what a program's own code expands, and what a library's own code defines
# ---------------------------------------------------------------------------------------------


def _match(code: str, start: int, opening: str, closing: str) -> int:
    """The offset after the bracket that closes the one at `start`."""
    depth = 0
    for i in range(start, len(code)):
        if code[i] == opening:
            depth += 1
        elif code[i] == closing:
            depth -= 1
            if depth == 0:
                return i + 1
    return len(code)


def _item_end(code: str, start: int) -> int:
    """The end of the item that starts after an attribute: its block, or the `;` that ends
    it when that comes first; attributes in between are the item's own."""
    depth = 0
    for i in range(start, len(code)):
        c = code[i]
        if c in "([":
            depth += 1
        elif c in ")]":
            depth -= 1
        elif c == ";" and depth <= 0:
            return i + 1
        elif c == "{" and depth <= 0:
            return _match(code, i, "{", "}")
    return len(code)


@dataclass
class SourceFile:
    """One file with its comments gone (`text`) and its literals blanked too (`code`,
    offset for offset), the spans each `cfg` attribute gates, and the macro definitions."""

    path: Path
    text: str
    code: str
    gated: list[tuple[int, int, tuple]] = field(default_factory=list)
    macro_bodies: list[tuple[int, int]] = field(default_factory=list)

    @classmethod
    def read(cls, path: Path) -> SourceFile:
        return cls.of(path, strip_comments(path.read_text(encoding="utf-8", errors="replace")))

    @classmethod
    def of(cls, path: Path, text: str) -> SourceFile:
        code = strip_comments(text, blank_literals=True)
        out = cls(path, text, code)
        for m in re.finditer(r"#\[cfg\(", code):
            inner_end = _match(code, m.end() - 1, "(", ")")
            try:
                tree = parse_cfg(text[m.end():inner_end - 1])
            except ValueError:
                continue
            close = code.find("]", inner_end - 1)
            out.gated.append((m.start(), _item_end(code, close + 1 if close >= 0 else inner_end),
                              tree))
        for m in re.finditer(r"\bmacro_rules!\s*\w+\s*\{", code):
            out.macro_bodies.append((m.start(), _match(code, m.end() - 1, "{", "}")))
        return out

    def in_macro(self, offset: int) -> bool:
        return any(a <= offset < b for a, b in self.macro_bodies)

    def gated_off(self, offset: int, atom: Atom) -> bool:
        """Whether a cfg the offset stands under is false under `atom`."""
        return any(eval_cfg(tree, atom) is False for a, b, tree in self.gated if a <= offset < b)

    def gates(self, offset: int) -> list[tuple]:
        return [tree for a, b, tree in self.gated if a <= offset < b]

    def line(self, offset: int) -> int:
        return self.text.count("\n", 0, offset) + 1


MOD_DECL = re.compile(r"\bmod\s+(\w+)\s*;")
PATH_ATTR = re.compile(r'#\[path\s*=\s*"([^"]+)"\]\s*(?:#\[[^\]]*\]\s*|pub(?:\([^)]*\))?\s+)*$')


def module_files(root: Path, atom: Atom) -> list[SourceFile]:
    """The files of the crate whose root file is `root`, walked through its `mod`
    declarations; a declaration under a cfg `atom` judges false (a test module) is not
    followed."""
    seen: dict[Path, SourceFile] = {}
    queue: list[tuple[Path, bool]] = [(root, True)]
    while queue:
        path, owns_dir = queue.pop()
        path = path.resolve()
        if path in seen or not path.is_file():
            continue
        src = SourceFile.read(path)
        seen[path] = src
        here = path.parent if owns_dir else path.parent / path.stem
        for m in MOD_DECL.finditer(src.code):
            if src.in_macro(m.start()) or src.gated_off(m.start(), atom):
                continue
            explicit = PATH_ATTR.search(src.text[max(0, m.start() - 300):m.start()])
            if explicit is not None:
                child = path.parent / explicit.group(1)
                queue.append((child, child.name == "mod.rs"))
                continue
            for cand, owns in ((here / f"{m.group(1)}.rs", False), (here / m.group(1) / "mod.rs", True)):
                if cand.is_file():
                    queue.append((cand, owns))
                    break
    return list(seen.values())


@dataclass(frozen=True)
class Site:
    """Where a source fills a hook: the file, the line, and the words that do."""

    path: str
    line: int
    what: str


FILLS = (
    (re.compile(r"#\[global_allocator\]"), "global-allocator", "#[global_allocator]"),
    (re.compile(r"#\[panic_handler\]"), "panic-handler", "#[panic_handler]"),
    (re.compile(r"\bset_impl!\s*\("), "critical-section", "critical_section::set_impl!"),
    (re.compile(r"\bfn\s+_critical_section_1_0_acquire\b"), "critical-section",
     "fn _critical_section_1_0_acquire"),
)


def _rel(path: Path, root: Path) -> str:
    try:
        return str(path.resolve().relative_to(root.resolve()))
    except ValueError:
        return str(path)


def library_fills(files: Iterable[SourceFile], root: Path) -> list[tuple[str, Site]]:
    """The hooks a library's own code fills outside a macro definition and outside its tests: each
    is filled in every program the library is in."""
    out = []
    for src in files:
        for pattern, hook, what in FILLS:
            for m in pattern.finditer(src.code):
                if not src.in_macro(m.start()) and not src.gated_off(m.start(), _not_test):
                    out.append((hook, Site(_rel(src.path, root), src.line(m.start()), what)))
    return out


def program_fills(files: Iterable[SourceFile], macros: Mapping[str, tuple[str, ...]], atom: Atom,
                  root: Path) -> list[tuple[str, Site]]:
    """The hooks a program's own code fills: each macro it expands that fills one, and each fill
    written out, under the cfgs it stands in (one judged false is not in the program)."""
    out = []
    for src in files:
        for name, hooks in macros.items():
            for m in re.finditer(rf"(?<![\w$])(?:\w+::)*{re.escape(name)}!\s*[(\[{{]", src.code):
                if src.in_macro(m.start()) or src.gated_off(m.start(), atom):
                    continue
                site = Site(_rel(src.path, root), src.line(m.start()), f"{name}!")
                out += [(hook, site) for hook in hooks]
        for pattern, hook, what in FILLS:
            for m in pattern.finditer(src.code):
                if not src.in_macro(m.start()) and not src.gated_off(m.start(), atom):
                    out.append((hook, Site(_rel(src.path, root), src.line(m.start()), what)))
    return out


def union_breaker(tree: tuple) -> tuple[tuple[str, ...], tuple[str, ...]] | None:
    """Two feature sets a `compile_error!` guard leaves alone and whose union it refuses,
    under one assignment of its other atoms; None when every refused union has a refused part, as a
    guard that asks one feature for another has."""
    atoms = sorted(cfg_atoms(tree), key=lambda a: (a[0], a[1] or ""))
    feats = sorted({v for k, v in atoms if k == "feature" and v is not None})
    others = [a for a in atoms if a[0] != "feature" and a != ("test", None)]
    if not feats or len(feats) > 8 or len(others) > 6:
        return None

    def named(mask: int) -> tuple[str, ...]:
        return tuple(feats[k] for k in range(len(feats)) if mask >> k & 1)

    for values in product((False, True), repeat=len(others)):
        fixed = dict(zip(others, values))
        verdicts: dict[int, bool | None] = {}
        for mask in range(1 << len(feats)):
            on = set(named(mask))

            def atom(key: str, value: str | None, on: set[str] = on) -> bool | None:
                if key == "feature":
                    return value in on
                return False if (key, value) == ("test", None) else fixed.get((key, value))

            verdicts[mask] = eval_cfg(tree, atom)
        accepted = [mask for mask, refused in verdicts.items() if refused is False]
        for i, a in enumerate(accepted):
            for b in accepted[i + 1:]:
                if verdicts[a | b] is True:
                    return named(a), named(b)
    return None


def exclusive_errors(files: Iterable[SourceFile], root: Path) -> list[tuple[str, Site]]:
    """The `compile_error!` guards of a library that refuse a union (`union_breaker`)."""
    out = []
    for src in files:
        for m in re.finditer(r"\bcompile_error!", src.code):
            if src.in_macro(m.start()):
                continue
            for tree in src.gates(m.start()):
                pair = union_breaker(tree)
                if pair is not None:
                    a, b = pair
                    out.append((f"{'+'.join(a)} | {'+'.join(b)}",
                                Site(_rel(src.path, root), src.line(m.start()), "compile_error!")))
    return out


# ---------------------------------------------------------------------------------------------
# The workspace, read
# ---------------------------------------------------------------------------------------------


@dataclass
class Workspace:
    """What the rules read: the members' manifests (`cargo metadata --no-deps`), the resolve
    with every feature on (the reach of every selection), each form's packages with the features
    cargo gives them (`cargo tree`), and the sources of a library and of a program."""

    metadata: dict
    resolve: dict
    trees: dict[str, object]
    library_sources: Callable[[str], list[SourceFile]]
    program_sources: Callable[[Form, Atom], list[list[SourceFile]]]
    #: Each `shipped` file of the table, read, by its name.
    shipped: Mapping[str, object] = field(default_factory=dict)

    def members(self) -> dict[str, dict]:
        ids = set(self.metadata["workspace_members"])
        return {p["name"]: p for p in self.metadata["packages"] if p["id"] in ids}


def _cargo(args: list[str], cwd: Path) -> subprocess.CompletedProcess:
    env = {k: v for k, v in os.environ.items() if k not in LANE_ENV}
    return subprocess.run(["cargo", *args], cwd=cwd, env=env, capture_output=True, text=True,
                          check=False)


def tree_args(form: Form) -> list[str]:
    """The `cargo tree` that lists a form's packages, each with the features it is built with."""
    args = ["tree", "--manifest-path", form.manifest, "-p", form.package, "-e", "normal",
            "--prefix", "none", "--format", "{p}|{f}", "--locked"]
    if not form.default_features:
        args.append("--no-default-features")
    if form.features:
        args += ["--features", ",".join(form.features)]
    if form.target:
        args += ["--target", form.target]
    return args


def _metadata(manifest: str, root: Path, *extra: str) -> dict:
    proc = _cargo(["metadata", *extra, "--format-version", "1", "--locked",
                   "--manifest-path", manifest], root)
    if proc.returncode != 0:
        raise Malformed(f"cargo metadata of {manifest} failed: {proc.stderr.strip()[-400:]}")
    return json.loads(proc.stdout)


def read_workspace(table: Table) -> Workspace:
    root = table.root
    metadata = _metadata(table.manifest, root, "--no-deps")
    resolve = _metadata(table.manifest, root, "--all-features")

    def one(form: Form) -> tuple[str, object]:
        proc = _cargo(tree_args(form), root)
        if proc.returncode != 0:
            return form.name, proc.stderr.strip()[-400:]
        return form.name, parse_tree(proc.stdout)

    with ThreadPoolExecutor(max_workers=8) as pool:
        trees = dict(pool.map(one, table.forms))
    others: dict[str, dict] = {table.manifest: metadata}

    def package(manifest: str, name: str) -> dict | None:
        if manifest not in others:
            others[manifest] = _metadata(manifest, root, "--no-deps")
        return next((p for p in others[manifest]["packages"] if p["name"] == name), None)

    def library_sources(crate: str) -> list[SourceFile]:
        pkg = package(table.manifest, crate)
        files: list[SourceFile] = []
        for target in (pkg or {}).get("targets", []):
            if LIBRARY_KINDS & set(target["kind"]):
                files += module_files(Path(target["src_path"]), _not_test)
        return files

    def program_sources(form: Form, atom: Atom) -> list[list[SourceFile]]:
        pkg = package(form.manifest, form.package)
        return [module_files(Path(t["src_path"]), atom) for t in (pkg or {}).get("targets", [])
                if PROGRAM_KINDS & set(t["kind"])]

    shipped: dict[str, object] = {}
    for path in table.shipped:
        try:
            shipped[_rel(path, root)] = read_decl_toml(path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as e:
            raise Malformed(f"the shipped file {path} does not read: {e}") from None
    return Workspace(metadata, resolve, trees, library_sources, program_sources, shipped)


# ---------------------------------------------------------------------------------------------
# The rules
# ---------------------------------------------------------------------------------------------


@dataclass(frozen=True)
class Finding:
    rule: str
    subject: str
    detail: str


def layer_findings(table: Table, ws: Workspace) -> list[Finding]:
    """UNLAYERED, UPWARD, PEER and BUILD-ONLY of the members' own manifests."""
    out: list[Finding] = []
    members = ws.members()
    placed: dict[str, list[str]] = {}
    for layer in table.layers:
        for crate in layer.members:
            placed.setdefault(crate, []).append(layer.name)
    for crate in sorted(members):
        where = placed.get(crate, [])
        if len(where) != 1:
            out.append(Finding("UNLAYERED", crate,
                               "in no layer" if not where else f"in layers {', '.join(where)}"))
    for crate in sorted(set(placed) - set(members)):
        out.append(Finding("UNLAYERED", crate, "a member of a layer and of no workspace"))
    for crate in sorted(set(table.peers) - set(members)):
        out.append(Finding("PEER", crate, "the peer row of no workspace member"))
    for name, pkg in sorted(members.items()):
        mine = table.layer_of(name)
        if mine is None:
            continue
        used: set[str] = set()
        for dep in pkg.get("dependencies", []):
            other, kind = dep["name"], dep.get("kind")
            theirs = table.layer_of(other) if other in members else None
            if theirs is None or kind == "dev":
                continue
            edge = f"{name} -> {other}"
            if kind == "build":
                if not theirs.build_only:
                    out.append(Finding("BUILD-ONLY", edge, f"a build-dependency on {other} "
                                       f"({theirs.name}), which is no build-only crate"))
            elif theirs.build_only:
                if not (mine.build_only or mine.chooses):
                    out.append(Finding("BUILD-ONLY", edge, f"{other} is build-only and named as "
                                       "a normal dependency"))
            elif mine.build_only:
                continue
            elif theirs.rank > mine.rank:
                out.append(Finding("UPWARD", edge, f"{mine.name} depends on {theirs.name}, "
                                   "a layer above it"))
            elif theirs.rank == mine.rank:
                if other in table.peers.get(name, frozenset()):
                    used.add(other)
                else:
                    out.append(Finding("PEER", edge,
                                       f"an edge inside {mine.name} that no peer row declares"))
        for other in sorted(table.peers.get(name, frozenset()) - used):
            out.append(Finding("PEER", f"{name} -> {other}",
                               "a declared peer with no dependency inside the layer"))
    return out


def runtime_findings(table: Table, ws: Workspace) -> list[Finding]:
    """A crate of a runtime-free layer that names a runtime, or reaches one through any crate it
    stands on, the workspace's or not, with every feature of the workspace on: the shortest such
    path, once per runtime."""
    out: list[Finding] = []
    members = ws.members()
    names = {p["id"]: p["name"] for p in ws.resolve.get("packages", [])}
    nodes = {n["id"]: n for n in (ws.resolve.get("resolve") or {}).get("nodes", [])}
    workspace = set(ws.resolve.get("workspace_members", []))
    for layer in table.layers:
        if not layer.runtime_free:
            continue
        for crate in layer.members:
            if crate not in members:
                continue
            start = next((i for i in workspace if names.get(i) == crate), None)
            seen: set[str] = set() if start is None else {start}
            queue = [] if start is None else [(start, [crate])]
            while queue:
                cur, path = queue.pop(0)
                for d in nodes.get(cur, {}).get("deps", []):
                    if d["pkg"] in seen:
                        continue
                    if not any(k.get("kind") is None for k in d.get("dep_kinds", [])):
                        continue
                    seen.add(d["pkg"])
                    step = [*path, names[d["pkg"]]]
                    if step[-1] in table.runtimes:
                        out.append(Finding("RUNTIME", f"{crate} reaches {step[-1]}",
                                           f"{layer.name} is runtime-free: {' -> '.join(step)}"))
                    else:
                        queue.append((d["pkg"], step))
    return out


def _feature_keys(pkg: Mapping) -> dict[str, tuple[str, str | None]]:
    """A dependency's key in a manifest (its rename or its name) -> (package, kind); a normal
    dependency's kind wins over a dev one under the same key."""
    keys: dict[str, tuple[str, str | None]] = {}
    for dep in pkg.get("dependencies", []):
        key = dep.get("rename") or dep["name"]
        if key not in keys or dep.get("kind") is None:
            keys[key] = (dep["name"], dep.get("kind"))
    return keys


def _feature_targets(name: str, pkg: Mapping, item: str) -> tuple[str, str, str | None] | None:
    """What one item of a feature's list turns on: (package, feature, the dependency's kind), the
    crate's own feature for a bare name, None for `dep:` items."""
    if item.startswith("dep:"):
        return None
    if "/" not in item:
        return (name, item, None)
    key, feature = item.split("/", 1)
    found = _feature_keys(pkg).get(key.rstrip("?"))
    return (found[0], feature, found[1]) if found else None


def choosers(table: Table, members: Mapping[str, Mapping]) -> dict[tuple[str, str], str]:
    """Every (crate, feature) that fills a hook or states a need away, the table's own and each
    member feature that forwards one under its own name, with what it forwards: the choice stays
    with whoever turns the forwarding feature on."""
    out: dict[tuple[str, str], str] = {}
    for p in table.provides:
        if p.crate is not None and p.feature is not None:
            out[(p.crate, p.feature)] = f"{p.crate}/{p.feature}"
    for n in table.needs:
        for w in n.waived_by:
            out[(n.crate, w)] = f"{n.crate}/{w}"
    changed = True
    while changed:
        changed = False
        for name, pkg in members.items():
            for own, items in pkg.get("features", {}).items():
                if (name, own) in out:
                    continue
                for item in items:
                    # A weak item (`dep?/feature`) turns nothing on by itself: whoever turns the
                    # dependency on makes the choice, and is held there.
                    hit = None if "?/" in item else _feature_targets(name, pkg, item)
                    if hit is not None and hit[2] != "dev" and (hit[0], hit[1]) in out:
                        out[(name, own)] = out[(hit[0], hit[1])]
                        changed = True
                        break
    return out


def choice_findings(table: Table, ws: Workspace) -> list[Finding]:
    """CHOSEN-BELOW and TEST-ONLY of the members' manifests, and CHOSEN-BELOW of a library's code.

    A library may forward a choice under a feature of its own (`std = ["dep/std"]`): whoever
    turns that feature on chooses. It chooses for every program it is in when it turns the choice
    on in a dependency's own feature list, which nothing above it can turn off."""
    out: list[Finding] = []
    members = ws.members()
    chosen = choosers(table, members)
    providers = {(p.crate, p.feature): p for p in table.provides if p.crate is not None}
    needs = {f"{n.crate}/{w}": n for n in table.needs for w in n.waived_by}
    for name, pkg in sorted(members.items()):
        layer = table.layer_of(name)
        if layer is None:
            continue
        for dep in pkg.get("dependencies", []):
            for feature in dep.get("features", []):
                key = (dep["name"], feature)
                subject = f"{name} -> {dep['name']}/{feature}"
                if feature == TEST_SUPPORT_FEATURE:
                    if dep.get("kind") != "dev" and not layer.tests:
                        out.append(Finding("TEST-ONLY", subject, "turns on what tests alone have "
                                           "for every program with it"))
                    continue
                provider = providers.get(key)
                if provider is not None and provider.test_only:
                    if dep.get("kind") != "dev":
                        out.append(Finding("TEST-ONLY", subject, "turns on a test program's "
                                           "provider for every program with it"))
                    continue
                if key not in chosen or dep.get("kind") == "dev" or layer.chooses:
                    continue
                origin = chosen[key]
                through = "" if origin == f"{key[0]}/{key[1]}" else f" (which turns on {origin})"
                if origin in needs:
                    need = needs[origin]
                    what = f"waives {need.crate}'s need of {need.hook}"
                else:
                    what = f"fills {'/'.join(providers[tuple(origin.split('/', 1))].hooks)}"
                out.append(Finding("CHOSEN-BELOW", subject,
                                   f"turns on {dep['name']}/{feature}{through} in its dependency, "
                                   f"so it {what} in every program with {name}"))
        if (name, "default") in chosen and not layer.chooses:
            origin = chosen[(name, "default")]
            out.append(Finding("CHOSEN-BELOW", f"{name} -> default",
                               f"its default features turn on {origin}, so every dependent that "
                               "keeps them makes that choice for its program"))
        for own, items in pkg.get("features", {}).items():
            for item in items:
                hit = _feature_targets(name, pkg, item)
                if hit is None or hit[2] == "dev":
                    continue
                if hit[1] == TEST_SUPPORT_FEATURE and own != hit[1] and not layer.tests:
                    out.append(Finding("TEST-ONLY", f"{name}/{own} -> {hit[0]}/{hit[1]}",
                                       "a feature a program may ask for turns on what tests "
                                       "alone have"))
                provider = providers.get((hit[0], hit[1]))
                if provider is not None and provider.test_only and hit[0] != name:
                    out.append(Finding("TEST-ONLY", f"{name} -> {hit[0]}/{hit[1]}",
                                       f"its feature {own} turns on a test program's provider "
                                       "through a dependency no test alone names"))
    for layer in table.layers:
        if layer.chooses or layer.build_only:
            continue
        for crate in layer.members:
            for hook, site in library_fills(ws.library_sources(crate), table.root):
                out.append(Finding("CHOSEN-BELOW", f"{crate} fills {hook}",
                                   f"{site.what} at {site.path}:{site.line}, outside a macro its "
                                   "program expands"))
    return out


def form_findings(table: Table, ws: Workspace) -> list[Finding]:
    """FORMLESS, TEST-ONLY of a form, UNFILLED and FILLED-TWICE."""
    out: list[Finding] = []
    formed = {f.package for f in table.forms if f.manifest == table.manifest}
    for name, pkg in sorted(ws.members().items()):
        kinds = {k for t in pkg["targets"] for k in t["kind"]} & PROGRAM_KINDS
        if kinds and name not in formed:
            out.append(Finding("FORMLESS", name,
                               f"has a program target ({', '.join(sorted(kinds))}) and no form"))
    macros = {p.macro: p.hooks for p in table.provides if p.macro is not None}
    for form in table.forms:
        tree = ws.trees.get(form.name)
        if not isinstance(tree, dict):
            out.append(Finding("MALFORMED", f"form {form.name}",
                               f"cargo tree does not resolve it: {tree}"))
            continue
        for p in table.provides:
            if p.test_only and p.crate in tree and p.feature in tree[p.crate]:
                out.append(Finding("TEST-ONLY", f"form {form.name}",
                                   f"has the test-only provider {p.crate}/{p.feature}"))
        # A form with a crate of a tests layer in it is a test program, whatever it is named.
        layers = [table.layer_of(crate) for crate in tree]
        if not any(layer is not None and layer.tests for layer in layers):
            for crate, on in sorted(tree.items()):
                if TEST_SUPPORT_FEATURE in on:
                    out.append(Finding("TEST-ONLY", f"form {form.name}: {crate}",
                                       f"is built with {crate}/{TEST_SUPPORT_FEATURE}, which "
                                       "tests alone turn on"))
        own = set(tree.get(form.package, []))
        triple = target_atom(form.target)

        def atom(key: str, value: str | None, own: set[str] = own,
                 triple: Atom = triple) -> bool | None:
            if key == "feature":
                return value in own
            return False if (key, value) == ("test", None) else triple(key, value)

        for files in ws.program_sources(form, atom) or [[]]:
            filled = program_fills(files, macros, atom, table.root)
            for hook in table.hooks.values():
                if not hook.counted:
                    continue
                needers = sorted({n.crate for n in table.needs
                                  if n.hook == hook.name and n.crate in tree
                                  and all(w in tree[n.crate] for w in n.when)
                                  and not any(u in tree[n.crate] for u in n.unless + n.waived_by)
                                  and (not n.targets or form.target in n.targets)})
                fillers = [f"{p.crate}/{p.feature}" for p in table.provides
                           if hook.name in p.hooks and p.crate is not None
                           and p.feature in tree.get(p.crate, [])]
                fillers += [f"{s.what} ({s.path}:{s.line})" for h, s in filled if h == hook.name]
                if hook.name in form.outside:
                    fillers.append("the program's own glue (outside)")
                subject = f"form {form.name}: {hook.name}"
                if needers and not fillers:
                    out.append(Finding("UNFILLED", subject,
                                       f"needed by {', '.join(needers)}; nothing in it fills it"))
                if len(fillers) > 1:
                    out.append(Finding("FILLED-TWICE", subject, f"filled by {', '.join(fillers)}"))
    return out


def _strings(value: object) -> Iterable[str]:
    """Every string of a parsed file that is a value, however deep."""
    if isinstance(value, str):
        yield value
    elif isinstance(value, Mapping):
        for held in value.values():
            yield from _strings(held)
    elif isinstance(value, list):
        for held in value:
            yield from _strings(held)


def shipped_findings(ws: Workspace) -> list[Finding]:
    """TEST-ONLY of the files that list what is built to ship: one that names the feature itself,
    its crate before it or not. One that names a feature that turns it on is `choice_findings`'."""
    return [Finding("TEST-ONLY", f"{path}: {word}", "a list of what ships names what tests alone "
                    "turn on")
            for path, doc in sorted(ws.shipped.items()) for word in sorted(set(_strings(doc)))
            if word.rsplit("/", 1)[-1] == TEST_SUPPORT_FEATURE]


def exclusive_findings(table: Table, ws: Workspace) -> list[Finding]:
    out: list[Finding] = []
    for layer in table.layers:
        if layer.chooses or layer.build_only:
            continue
        for crate in layer.members:
            for pair, site in exclusive_errors(ws.library_sources(crate), table.root):
                out.append(Finding("EXCLUSIVE", f"{crate}: {pair}",
                                   f"{site.path}:{site.line} refuses the union of two "
                                   "selections it accepts"))
    return out


def judge(table: Table, ws: Workspace) -> tuple[list[Finding], list[tuple[Finding, Accepted]],
                                                 list[Accepted]]:
    """The findings no row holds, the findings an accepted row holds, and the rows that hold none."""
    found = (layer_findings(table, ws) + runtime_findings(table, ws) + choice_findings(table, ws)
             + form_findings(table, ws) + shipped_findings(ws) + exclusive_findings(table, ws))
    unique: dict[tuple[str, str], Finding] = {}
    for f in found:
        unique.setdefault((f.rule, f.subject), f)
    rows = {(a.rule, a.subject): a for a in table.accepted}
    left = [f for key, f in unique.items() if key not in rows]
    held = [(f, rows[key]) for key, f in unique.items() if key in rows]
    stale = [a for key, a in rows.items() if key not in unique]
    return left, held, stale


def hook_of(table: Table, symbol: str) -> Hook | None:
    """The hook whose symbol a library leaves its program to define."""
    return next((h for h in table.hooks.values() if symbol in h.symbols), None)


# ---------------------------------------------------------------------------------------------
# The command
# ---------------------------------------------------------------------------------------------


def load(path: Path) -> Table:
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as e:
        raise Malformed(f"{path} does not read: {e}") from None
    return read_table(text, path.parent)


def check(path: Path) -> int:
    try:
        table = load(path)
        ws = read_workspace(table)
    except Malformed as e:
        print(f"crate-layer: MALFORMED {e}")
        return 2
    left, held, stale = judge(table, ws)
    by_why: dict[str, list[Finding]] = {}
    for f, a in held:
        by_why.setdefault(" ".join(a.why.split()), []).append(f)
    for why, found in by_why.items():
        print(f"crate-layer: accepted {len(found)}, {why}")
        for f in sorted(found, key=lambda f: (f.rule, f.subject)):
            print(f"crate-layer:   {f.rule} {f.subject}")
    for f in sorted(left, key=lambda f: (f.rule, f.subject)):
        print(f"crate-layer: FAIL {f.rule} {f.subject}: {f.detail}")
    for a in stale:
        print(f"crate-layer: FAIL STALE {a.rule} {a.subject}: the accepted row holds no finding")
    print(f"crate-layer: {len(ws.members())} member(s) in {len(table.layers)} layer(s), "
          f"{len(table.hooks)} hook(s), {len(table.forms)} form(s): {len(left)} finding(s), "
          f"{len(held)} accepted, {len(stale)} stale")
    if left or stale:
        return 1
    print("crate-layer: PASS")
    return 0


def explain(path: Path, symbol: str) -> int:
    try:
        table = load(path)
    except Malformed as e:
        print(f"crate-layer: MALFORMED {e}")
        return 2
    hook = hook_of(table, symbol)
    if hook is None:
        print(f"crate-layer: {symbol} is the symbol of no hook")
        return 1
    fillers = [f"{p.macro}!" if p.macro else f"{p.crate}/{p.feature}"
               for p in table.provides if hook.name in p.hooks and not p.test_only]
    needers = sorted({n.crate for n in table.needs if n.hook == hook.name})
    print(f"crate-layer: {symbol} is hook {hook.name}: needed by {', '.join(needers) or 'none'}; "
          f"a program fills it with one of {', '.join(fillers) or 'its own code'}")
    return 0


# ---------------------------------------------------------------------------------------------
# The selftest: a table, manifests, trees and sources of its own, and no process
# ---------------------------------------------------------------------------------------------

SELF_TABLE = """
schema = "wz-crate-layers/1"
manifest = "w/Cargo.toml"
runtimes = ["tokio"]

[[layer]]
name = "core"
about = "no runtime"
members = ["a", "b"]
runtime_free = true

[[layer]]
name = "runtime"
about = "a runtime"
members = ["rt", "port"]

[[layer]]
name = "artifact"
about = "programs"
members = ["lib", "image"]
chooses = true

[[layer]]
name = "tool"
about = "build scripts"
members = ["gen"]
build_only = true

[[peer]]
crate = "b"
on = ["a"]

[[peer]]
crate = "port"
on = ["rt"]

[[hook]]
name = "critical-section"
about = "one per program"
symbols = ["_critical_section_1_0_acquire", "_critical_section_1_0_release"]
counted = true

[[need]]
hook = "critical-section"
crate = "rt"
unless = ["host-lock"]
waived_by = ["single-context"]

[[provide]]
hook = ["critical-section"]
crate = "critical-section"
feature = "std"

[[provide]]
hook = ["critical-section"]
crate = "port"
feature = "stand-in"
test_only = true

[[provide]]
hook = ["critical-section"]
macro = "image_glue"

[[form]]
name = "lib"
package = "lib"

[[form]]
name = "image"
package = "image"
target = "thumbv7m-none-eabi"
"""


def _pkg(name: str, deps: list[dict] | None = None, features: dict | None = None,
         kinds: tuple[str, ...] = ("lib",)) -> dict:
    return {"name": name, "id": f"{name} 0.1.0", "dependencies": deps or [],
            "features": features or {},
            "targets": [{"kind": list(kinds), "src_path": f"/w/{name}/src/lib.rs"}]}


def _dep(name: str, kind: str | None = None, features: tuple[str, ...] = ()) -> dict:
    return {"name": name, "kind": kind, "features": list(features)}


def _ws(packages: list[dict], trees: Mapping[str, object], lib_src: Mapping[str, str],
        prog_src: Mapping[str, str], resolve_deps: Mapping[str, list[str]] | None = None
        ) -> Workspace:
    ids = {p["name"]: p["id"] for p in packages}
    extra = sorted({d for deps in (resolve_deps or {}).values() for d in deps} - set(ids))
    meta = {"packages": packages, "workspace_members": list(ids.values())}
    resolve = {"packages": [{"id": i, "name": n} for n, i in ids.items()]
               + [{"id": f"{n} 1.0.0", "name": n} for n in extra],
               "workspace_members": list(ids.values()),
               "resolve": {"nodes": [{"id": ids.get(n, f"{n} 1.0.0"),
                                      "deps": [{"pkg": ids.get(d, f"{d} 1.0.0"),
                                                "dep_kinds": [{"kind": None}]} for d in deps]}
                                     for n, deps in (resolve_deps or {}).items()]}}

    def source(name: str, text: str | None) -> list[SourceFile]:
        return [SourceFile.of(Path(f"/w/{name}/src/lib.rs"), strip_comments(text))] if text else []

    return Workspace(meta, resolve, dict(trees), lambda crate: source(crate, lib_src.get(crate)),
                     lambda form, atom: [source(form.package, prog_src.get(form.package))])


def _packages() -> list[dict]:
    return [
        _pkg("a"),
        _pkg("b", [_dep("a")]),
        _pkg("rt", [_dep("a"), _dep("critical-section"), _dep("critical-section", "dev", ("std",))],
             {"single-context": [], "host-lock": []}),
        _pkg("port", [_dep("rt"), _dep("critical-section")], {"stand-in": ["critical-section/std"]}),
        _pkg("lib", [_dep("rt", features=("single-context",)), _dep("gen", "build")],
             kinds=("cdylib",)),
        _pkg("image", [_dep("rt"), _dep("port", "dev", ("stand-in",))], kinds=("bin",)),
        _pkg("gen"),
    ]


def _trees() -> dict:
    return {"lib": {"lib": [], "rt": ["single-context"], "a": [], "critical-section": []},
            "image": {"image": [], "rt": [], "a": [], "critical-section": []}}


IMAGE = "image_glue!();\nfn main() {}\n"


def selftest() -> int:
    failures: list[str] = []

    def expect(label: str, cond: bool, detail: object = "") -> None:
        if not cond:
            failures.append(f"{label}: {detail}")

    table = read_table(SELF_TABLE, Path("/"))

    def rules(packages: list[dict], trees: dict | None = None, lib_src: dict | None = None,
              prog_src: dict | None = None, tab: Table = table,
              resolve_deps: dict | None = None) -> set[tuple[str, str]]:
        ws = _ws(packages, _trees() if trees is None else trees, lib_src or {},
                 {"image": IMAGE} if prog_src is None else prog_src, resolve_deps)
        return {(f.rule, f.subject) for f in judge(tab, ws)[0]}

    got = rules(_packages())
    expect("a workspace that holds has no finding", got == set(), got)

    bad = _packages()
    bad[0]["dependencies"].append(_dep("rt"))
    expect("an edge up the stack is UPWARD", ("UPWARD", "a -> rt") in rules(bad), rules(bad))
    bad = _packages()
    bad[0]["dependencies"].append(_dep("b"))
    expect("an undeclared edge inside a layer is PEER", ("PEER", "a -> b") in rules(bad))
    bad = _packages()
    bad[1]["dependencies"] = []
    expect("a peer row with no edge is PEER", ("PEER", "b -> a") in rules(bad))
    bad = _packages() + [_pkg("stray")]
    expect("a member of no layer is UNLAYERED", ("UNLAYERED", "stray") in rules(bad))
    got = rules([p for p in _packages() if p["name"] != "a"])
    expect("a layer member that is no workspace member is UNLAYERED", ("UNLAYERED", "a") in got, got)

    got = rules(_packages(), resolve_deps={"a": ["tokio"]})
    expect("a runtime-free crate naming a runtime is RUNTIME", ("RUNTIME", "a reaches tokio") in got,
           got)
    got = rules(_packages(), resolve_deps={"b": ["a"], "a": ["helper"], "helper": ["tokio"],
                                          "rt": ["tokio"]})
    expect("a runtime-free crate reaching a runtime through any crate is RUNTIME",
           {("RUNTIME", "a reaches tokio"), ("RUNTIME", "b reaches tokio")} <= got
           and ("RUNTIME", "rt reaches tokio") not in got, got)

    bad = _packages()
    bad[2]["dependencies"].append(_dep("gen"))
    expect("a build-only crate as a normal dependency is BUILD-ONLY",
           ("BUILD-ONLY", "rt -> gen") in rules(bad))
    bad = _packages()
    bad[4]["dependencies"].append(_dep("a", "build"))
    expect("a build-dependency on a library is BUILD-ONLY", ("BUILD-ONLY", "lib -> a") in rules(bad))

    tab = read_table(SELF_TABLE.replace('["lib", "image"]', '["lib", "image", "tool"]'), Path("/"))
    got = rules(_packages() + [_pkg("tool", kinds=("bin",))], tab=tab)
    expect("a program with no form is FORMLESS", ("FORMLESS", "tool") in got, got)

    bad = _packages()
    bad[1]["dependencies"].append(_dep("critical-section", features=("std",)))
    got = rules(bad)
    expect("a library turning a provider on is CHOSEN-BELOW",
           ("CHOSEN-BELOW", "b -> critical-section/std") in got, got)
    bad = _packages()
    bad[3]["dependencies"][0]["features"] = ["single-context"]
    got = rules(bad)
    expect("a library waiving a need in its dependency is CHOSEN-BELOW",
           ("CHOSEN-BELOW", "port -> rt/single-context") in got, got)
    fwd = _packages()
    fwd[3]["features"]["host"] = ["rt/single-context"]
    got = rules(fwd)
    expect("a library forwarding a choice under a feature of its own is no finding", got == set(),
           got)
    bad = _packages()
    bad[3]["dependencies"][0]["features"] = ["host-lock"]
    got = rules(bad)
    expect("a library selecting a form that takes another path is no finding", got == set(), got)
    bad = _packages()
    bad[3]["features"].update({"default": ["host"], "host": ["rt/single-context"]})
    got = rules(bad)
    expect("a library whose default features waive a need is CHOSEN-BELOW",
           ("CHOSEN-BELOW", "port -> default") in got, got)
    bad = _packages()
    bad[3]["features"].update({"default": ["host"], "host": ["rt?/single-context"]})
    got = rules(bad)
    expect("a default that waives only through a weak item is no finding", got == set(), got)
    trees = _trees()
    trees["lib"]["rt"] = ["host-lock"]
    got = rules(_packages(), trees)
    expect("a form of the runtime that takes another path needs no section", got == set(), got)
    tab = read_table(SELF_TABLE.replace('["rt", "port"]', '["rt", "port", "svc"]')
                     + '\n[[peer]]\ncrate = "svc"\non = ["port"]\n', Path("/"))
    fwd.append(_pkg("svc", [_dep("port", features=("host",))]))
    got = rules(fwd, tab=tab)
    expect("a library turning on a feature that forwards a choice is CHOSEN-BELOW",
           ("CHOSEN-BELOW", "svc -> port/host") in got, got)
    got = rules(_packages(), lib_src={"a": "#[global_allocator]\nstatic A: X = X;\n"})
    expect("a library's own #[global_allocator] is CHOSEN-BELOW",
           ("CHOSEN-BELOW", "a fills global-allocator") in got, got)
    got = rules(_packages(), lib_src={"a": (
        "#[macro_export]\nmacro_rules! glue {\n    () => {\n        #[global_allocator]\n"
        "        static A: X = X;\n    };\n}\n#[cfg(test)]\nmod tests {\n    #[global_allocator]\n"
        "    static B: X = X;\n}\nfn f() { let s = \"}\"; }\n")})
    expect("a fill inside a macro or a test module is no finding", got == set(), got)

    bad = _packages()
    bad[1]["features"]["fake"] = ["port/stand-in"]
    bad[1]["dependencies"].append(_dep("port"))
    got = rules(bad)
    expect("a feature turning on a test-only provider of a normal dependency is TEST-ONLY",
           ("TEST-ONLY", "b -> port/stand-in") in got, got)
    bad = _packages()
    bad[5]["dependencies"].append(_dep("port", features=("stand-in",)))
    trees = _trees()
    trees["image"]["port"] = ["stand-in"]
    got = rules(bad, trees)
    expect("a normal dependency on a test-only provider is TEST-ONLY",
           ("TEST-ONLY", "image -> port/stand-in") in got, got)
    expect("a form holding a test-only provider is TEST-ONLY", ("TEST-ONLY", "form image") in got,
           got)

    # `test-support`: `port` has it, `probe` is a crate of a tests layer.
    tested = read_table(SELF_TABLE + '\n[[layer]]\nname = "test"\nabout = "tests"\n'
                        'members = ["probe"]\ntests = true\n', Path("/"))

    def supported(*more: dict) -> list[dict]:
        packages = _packages() + [_pkg("probe", [_dep("port", features=("test-support",))]), *more]
        packages[3]["features"]["test-support"] = []
        packages[4]["dependencies"].append(_dep("port", "dev", ("test-support",)))
        return packages

    got = rules(supported(), tab=tested)
    expect("test-support of a dev-dependency or of a test crate is no finding", got == set(), got)
    bad = supported()
    bad[4]["dependencies"].append(_dep("port", features=("test-support",)))
    got = rules(bad, tab=tested)
    expect("a dependency that turns test-support on is TEST-ONLY",
           got == {("TEST-ONLY", "lib -> port/test-support")}, got)
    for own, item, told in (("default", "test-support", "port/default -> port/test-support"),
                            ("sim", "port?/test-support", "lib/sim -> port/test-support")):
        bad = supported()
        bad[3 if own == "default" else 4]["features"][own] = [item]
        if own == "sim":
            bad[4]["dependencies"].append(_dep("port"))
        got = rules(bad, tab=tested)
        expect(f"a feature {own} that turns test-support on is TEST-ONLY",
               got == {("TEST-ONLY", told)}, got)
    chained = supported()
    chained[4]["features"]["test-support"] = ["port/test-support"]
    chained[4]["dependencies"].append(_dep("port"))
    got = rules(chained, tab=tested)
    expect("test-support that turns on that of a crate below is no finding", got == set(), got)
    trees = _trees()
    trees["lib"]["port"] = ["test-support"]
    got = rules(supported(), trees, tab=tested)
    expect("a form built with test-support is TEST-ONLY", got == {("TEST-ONLY", "form lib: port")},
           got)
    trees["lib"]["probe"] = []
    got = rules(supported(), trees, tab=tested)
    expect("a form with a test crate in it may be built with test-support", got == set(), got)
    listing = _ws(_packages(), _trees(), {}, {"image": IMAGE})
    listing.shipped = {"forms.toml": {"form": [{"features": ["host", "port/test-support"]},
                                               {"features": ["test-support"], "about": "tests"}]},
                       "clean.toml": {"form": [{"name": "no-test-support", "features": ["host"]}]}}
    got = {(f.rule, f.subject) for f in judge(table, listing)[0]}
    expect("a list of what ships that names test-support is TEST-ONLY",
           got == {("TEST-ONLY", "forms.toml: port/test-support"),
                   ("TEST-ONLY", "forms.toml: test-support")}, got)

    trees = _trees()
    trees["lib"]["rt"] = []
    got = rules(_packages(), trees)
    expect("a library with the runtime and no section is UNFILLED",
           ("UNFILLED", "form lib: critical-section") in got, got)
    got = rules(_packages(), prog_src={"image": "fn main() {}\n"})
    expect("an image that expands no glue is UNFILLED",
           ("UNFILLED", "form image: critical-section") in got, got)
    got = rules(_packages(), prog_src={"image": (
        '#[cfg(feature = "heap")]\nimage_glue!();\n#[cfg(not(feature = "heap"))]\n'
        "crate::image_glue!();\nfn main() {}\n")})
    expect("one of two glues a cfg chooses between fills once", got == set(), got)
    trees = _trees()
    trees["image"]["critical-section"] = ["std"]
    got = rules(_packages(), trees)
    expect("a provider feature beside the glue is FILLED-TWICE",
           ("FILLED-TWICE", "form image: critical-section") in got, got)
    got = rules(_packages(), prog_src={"image": IMAGE + "critical_section::set_impl!(Mine);\n"})
    expect("a glue and a set_impl! are FILLED-TWICE",
           ("FILLED-TWICE", "form image: critical-section") in got, got)
    trees = _trees()
    trees["image"] = "error: no such package"
    got = rules(_packages(), trees)
    expect("a form cargo cannot resolve is MALFORMED", ("MALFORMED", "form image") in got, got)

    guards = ('#[cfg(all(feature = "one", feature = "two"))]\ncompile_error!("one of them");\n'
              '#[cfg(all(feature = "lean", not(any(feature = "std", feature = "host"))))]\n'
              'compile_error!("lean asks for a host");\n'
              '#[cfg(not(any(feature = "std", feature = "host")))]\ncompile_error!("a host");\n'
              '#[cfg(all(feature = "std", not(any(unix, windows))))]\ncompile_error!("a target");\n')
    got = rules(_packages(), lib_src={"a": guards})
    expect("a guard refusing two features together is EXCLUSIVE",
           ("EXCLUSIVE", "a: one | two") in got, got)
    expect("a guard that asks one feature for another, or a target, is no finding",
           {s for r, s in got if r == "EXCLUSIVE"} == {"a: one | two"}, got)

    tab = read_table(SELF_TABLE + '\n[[accepted]]\nrule = "RUNTIME"\nsubject = "a reaches tokio"\n'
                     'why = "repaid by its own item"\n', Path("/"))
    left, held, stale = judge(tab, _ws(_packages(), _trees(), {}, {"image": IMAGE}, {"a": ["tokio"]}))
    expect("an accepted finding is held out", not left and len(held) == 1 and not stale,
           (left, held, stale))
    left, held, stale = judge(tab, _ws(_packages(), _trees(), {}, {"image": IMAGE}))
    expect("an accepted row with no finding is STALE", len(stale) == 1 and not held, stale)

    for broken, why in (
        (SELF_TABLE.replace('"wz-crate-layers/1"', '"wz-crate-layers/0"'), "another schema"),
        (SELF_TABLE + '\n[[need]]\nhook = "nothing"\ncrate = "a"\n', "a need of no hook"),
        (SELF_TABLE + '\n[[provide]]\nhook = ["critical-section"]\ncrate = "x"\n', "no feature"),
        (SELF_TABLE + '\n[[layer]]\nname = "core"\nabout = "again"\nmembers = []\n', "a layer twice"),
        (SELF_TABLE + '\n[[form]]\nname = "lib"\npackage = "lib"\n', "a form twice"),
        (SELF_TABLE + '\n[[peer]]\ncrate = "a"\non = []\nwhat = "x"\n', "an unknown key"),
    ):
        try:
            read_table(broken, Path("/"))
        except Malformed:
            continue
        failures.append(f"a table with {why} reads")

    linux = target_atom("x86_64-unknown-linux-gnu")
    tree = parse_cfg('all(unix, not(feature = "x"), any(target_os = "linux", windows))')
    expect("a host triple answers unix and target_os",
           eval_cfg(tree, lambda k, v: False if k == "feature" else linux(k, v)) is True)
    expect("an atom no triple answers is unknown", eval_cfg(parse_cfg("foo"), linux) is None)
    expect("a bare-metal triple is neither unix nor windows",
           eval_cfg(parse_cfg("any(unix, windows)"), target_atom("thumbv7m-none-eabi")) is False)
    expect("a hook is found by its symbol",
           hook_of(table, "_critical_section_1_0_release") is table.hooks["critical-section"])

    for line in failures:
        print(f"crate-layer selftest: FAIL {line}")
    if failures:
        return 1
    print("crate-layer selftest: PASS")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="The layers of a Cargo workspace and the hooks its "
                                             "programs fill once, held to a table.")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="hold the workspace to the table")
    mode.add_argument("--selftest", action="store_true", help="run the gate's own fixtures")
    mode.add_argument("--hook-of", metavar="SYMBOL",
                      help="name the hook a symbol a library leaves undefined belongs to")
    ap.add_argument("--table", type=Path, default=DEFAULT_TABLE,
                    help="the table (default: deploy/crate_layers.toml)")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.hook_of:
        return explain(args.table, args.hook_of)
    return check(args.table)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
