#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the modules of the workspace's libraries whose own code is
unsafe, as the interpreter's lane (Layer Vmiri) takes them: the tests of each one the interpreter
can run are a unit of the lane made here, and the modules it reads none of are a count that only
falls.

## Why the modules are read and not listed

The interpreter is the one lane that reads what unsafe code does with the places it is handed: a
reference that outlives its place, a read of memory no one wrote, two writers of one place. A list
of the modules it runs, written by hand, holds the modules someone remembered; a module of unsafe
code added after it is read by nothing, and nothing says so. So the lane's units are made from the
tree: every module of a member's library whose own code holds `unsafe` (a block, a function, an
implementation, a trait or an extern block declared so) is read here, and its tests run under the
interpreter in a unit of its crate.

## What is a module of unsafe code

A source file of a member's library, reached from the library's root by its `mod` declarations,
whose code outside its test-only modules holds `unsafe`. An inline module of the file is the
file's: its tests are the file's tests. A file a test-only declaration reaches (`#[cfg(test)] mod
tests;`) is test code, the tests of the module that declares it.

A module that calls the host's C library, a foreign library or the processor's own instructions is
left out by rule (`ffi`): the interpreter runs none of them. The signs are an extern block
(`extern "C" { .. }`), a path into `libc`, `windows_sys`, `winapi` or a crate named `*_sys`, an
assembly macro, a `#[link]` and `core::arch` or `std::arch`; a member named `*-sys` is all of it.
A module of that kind the lane must read anyway (the host's lock, whose futex the interpreter has)
is a unit written in `scripts/lib/verify_plan.py`, which this file reads as covering what it runs.

A module whose `cfg`s hold only in a build that sets a model checker's own `cfg` (`loom`,
`MODEL_CFGS`) is left out by rule (`model`): that build makes the module's atomics the model's,
and the interpreter's build sets none of those names, so no build of the lane compiles the module.
The rule reads the `cfg`s, not a list of modules: one that holds without the name too
(`any(loom, feature = "x")`) is judged as every other.

## What a unit runs

The tests of a module are each of its test-only modules (`<module>::<name>::`), and each `#[test]`
function of its own (`<module>::<function>`), as libtest filters. A test-only module of the root
is named by its functions, since `tests::` alone is part of every other module's test path.

A test is built where every `cfg` from the library's root down to it holds. The lane builds a
unit with the crate's default features and the fewest more that make each hold
(`--features`); the build is a test build on a 64-bit Linux host under the interpreter, so
`test`, `miri`, `unix`, `target_os = "linux"` and their like hold and `windows` does not. A
`cfg` no added feature makes hold (a default feature it needs off, a feature the crate does not
declare, a `cfg` only a build script sets, which this reads as unset) gives the test no form:
it is not run, and counted.

The tests of one crate are as few units as hold them: a set of tests joins a unit when the union
of the two's features keeps every `cfg` of both holding, so a crate is built once where its features
allow. A unit is `unsafe` for the default set and `unsafe-<8 hex digits of the set>` for another
(`--units` prints the set). A test a written unit of the lane already runs (its filter is part of the test's and its
features make the test's `cfg` hold) is left to that unit.

## The count

A module of unsafe code that is not left out by rule and whose tests the lane runs none of (it has
none, or none has a form) is unread. The number of them is held to `UNREAD_CEILING`: a check
fails when it rises, and when it falls, so that the ceiling is lowered in the change that lowers
the count and cannot rise back unseen. The way down is a test of the module the lane can form, or
the unsafe code moved into a kernel crate whose tests the lane runs, or deleted.

## Modes

    --check      the count against the ceiling, and every member and module read
    --table      the unread modules, one row each: crate, module, file, why
    --units      the units made, one a line: `<unit>|<crate>|<cargo arguments>|<filters>`
    --selftest   every reading and refusal driven through a tree of fixtures
"""

from __future__ import annotations

import argparse
import hashlib
import posixpath
import re
import sys
from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath
from typing import Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))
from lane_graph import TomlError, read_toml  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]

#: The unread modules of unsafe code this tree holds; see "The count".
UNREAD_CEILING = 120

#: The unit of a crate's tests that need no feature past its default ones, and the prefix of one
#: that needs more.
UNIT = "unsafe"
#: The most conjunctions a `cfg` is expanded into before it is read as having no form.
MOST_CLAUSES = 256

# A reader of the tree: the text of a path relative to the root, or None where there is no file.
Reader = Callable[[str], "str | None"]


# --- tokens ---------------------------------------------------------------------------------

# A module's text as the tokens its items are told by, each a string: an identifier as itself, a
# string literal as `"` and its body, and one character of punctuation. Outside an attribute only
# what this file reads is a token: the words that mark unsafe code, a module, a function, the paths
# and macros of the rule's `ffi` (each one token, `libc::`), braces, `;` and `#`. An attribute
# is read whole, since a `cfg` may name anything. Comments, characters and lifetimes are passed over.
_MARK = re.compile(
    r"[{};#]|//|/\*|\"|'"
    r"|\b(?:b\"|c\"|(?:r|br|cr)#*\"|b'"
    r"|unsafe\b|extern\b|impl\b|trait\b"
    r"|(?:mod|fn)\b[ \t\r\n]*(?:r#)?(?:[A-Za-z_][A-Za-z0-9_]*)?"
    r"|(?:libc|windows_sys|winapi)[ \t\r\n]*::|[A-Za-z0-9_]*_sys[ \t\r\n]*::"
    r"|(?:core|std)[ \t\r\n]*::[ \t\r\n]*arch\b"
    r"|(?:global_asm|naked_asm|asm)[ \t\r\n]*!)")
# Inside an attribute: every identifier and every punctuation mark it is made of.
_ATTR_MARK = re.compile(
    r"//|/\*|\"|'"
    r"|(?<![A-Za-z0-9_])(?:b\"|c\"|(?:r|br|cr)#*\"|b')"
    r"|(?<![A-Za-z0-9_])[A-Za-z_][A-Za-z0-9_]*"
    r"|[{}()\[\];,#!=:]")
_BLOCK = re.compile(r"/\*|\*/")
_LIFETIME = re.compile(r"'[A-Za-z_][A-Za-z0-9_]*")
_STRING_END = re.compile(r'(?:[^"\\]|\\.)*"', re.S)
_CHAR = re.compile(r"'(?:[^'\\\n]|\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]*\}|.))'")
_SPACE = re.compile(r"[ \t\r\n]*")
# What a source holds before its tokens say whether it holds it: unsafe code, and a module.
_UNSAFE_HINT = re.compile(r"\bunsafe\b")
_MOD_HINT = re.compile(r"\bmod\b")
_NAMED = re.compile(r"(mod|fn)[ \t\r\n]*(?:r#)?([A-Za-z_][A-Za-z0-9_]*)?")
_GLUED = re.compile(r"[ \t\r\n]+")


def is_ident(tok: str) -> bool:
    return tok[:1].isalpha() or tok[:1] == "_"


def is_string(tok: str) -> bool:
    return tok[:1] == '"'


def tokens(text: str) -> list[str]:
    """The tokens of a module's text (see above)."""
    out: list[str] = []
    n, pos = len(text), 0
    attr = 0  # the depth of the attribute's brackets being read, 0 outside one
    marks = _MARK
    while True:
        m = marks.search(text, pos)
        if m is None:
            return out
        word, start, pos = m.group(0), m.start(), m.end()
        head = word[0]
        if word == "//":
            nl = text.find("\n", pos)
            pos = n if nl < 0 else nl
        elif word == "/*":
            depth = 1
            while depth:
                mark = _BLOCK.search(text, pos)
                if mark is None:
                    pos = n
                    break
                depth += 1 if mark.group(0) == "/*" else -1
                pos = mark.end()
        elif word in ('"', 'b"', 'c"'):
            end = _STRING_END.match(text, pos)
            pos = n if end is None else end.end()
            out.append('"' + text[m.end():pos - 1])
        elif word == "'":
            char = _CHAR.match(text, start) or _LIFETIME.match(text, start)
            if char is not None:
                pos = char.end()
        elif word == "b'":
            char = _CHAR.match(text, start + 1)
            pos = start + 1 if char is None else char.end()
        elif word.endswith('"'):
            close = '"' + "#" * word.count("#")
            end = text.find(close, pos)
            out.append('"' + text[pos:n if end < 0 else end])
            pos = n if end < 0 else end + len(close)
        elif word == "#" and not attr:
            out.append("#")
            # An attribute: `#`, an optional `!`, then its brackets read whole.
            at = _SPACE.match(text, pos).end()
            if text.startswith("!", at):
                out.append("!")
                at = _SPACE.match(text, at + 1).end()
            if text.startswith("[", at):
                out.append("[")
                pos, attr, marks = at + 1, 1, _ATTR_MARK
        elif attr:
            out.append(word)
            if word == "[":
                attr += 1
            elif word == "]":
                attr -= 1
                if not attr:
                    marks = _MARK
        elif head in "mf" and (word.startswith("mod") or word.startswith("fn")):
            named = _NAMED.match(word)
            out.append(named.group(1))
            if named.group(2):
                out.append(named.group(2))
        else:
            out.append(_GLUED.sub("", word))


def _closing(toks: list[str], i: int) -> int:
    """The index of the bracket that closes the one at `i`, or the end."""
    depth = 0
    for j in range(i, len(toks)):
        tok = toks[j]
        if tok in ("(", "[", "{"):
            depth += 1
        elif tok in (")", "]", "}"):
            depth -= 1
            if depth == 0:
                return j
    return len(toks)


# --- cfg --------------------------------------------------------------------------------------

#: What a `cfg` name or `name = "value"` reads in the lane's build; a feature is read apart, and
#: anything else (a name a build script sets) is unset.
TRUE_NAMES = frozenset({"miri", "unix", "debug_assertions", "target_thread_local"})
TRUE_VALUES = {"target_os": {"linux"}, "target_family": {"unix"}, "target_arch": {"x86_64"},
               "target_pointer_width": {"64"}, "target_endian": {"little"}, "target_env": {"gnu"},
               "target_vendor": {"unknown"}, "panic": {"unwind"}}
#: The keys whose every value holds on the lane's host.
ANY_VALUE = frozenset({"target_has_atomic"})
#: The names a model checker's build sets, which the interpreter's never does.
MODEL_CFGS = frozenset({"loom"})

# A predicate: ("all", [..]), ("any", [..]), ("not", p), ("feature", name), ("test",), ("is", bool),
# ("unset", what) for a name this reads as unset.
Pred = tuple


def parse_cfg(toks: list[str]) -> Pred:
    """The predicate of a `cfg(..)`'s tokens. ValueError where they are not one."""
    pred, at = _pred(toks, 0)
    if at != len(toks):
        raise ValueError("tokens after the predicate")
    return pred


def _pred(toks: list[str], i: int) -> tuple[Pred, int]:
    if i >= len(toks) or not is_ident(toks[i]):
        raise ValueError("no predicate")
    name = toks[i]
    if i + 1 < len(toks) and toks[i + 1] == "(":
        if name not in ("all", "any", "not"):
            raise ValueError(f"no predicate {name}(..)")
        args: list[Pred] = []
        j = i + 2
        while j < len(toks) and toks[j] != ")":
            arg, j = _pred(toks, j)
            args.append(arg)
            if j < len(toks) and toks[j] == ",":
                j += 1
        if j >= len(toks):
            raise ValueError("an open predicate")
        if name == "not":
            if len(args) != 1:
                raise ValueError("not(..) of other than one predicate")
            return ("not", args[0]), j + 1
        return (name, args), j + 1
    if i + 2 < len(toks) and toks[i + 1] == "=" and is_string(toks[i + 2]):
        value = toks[i + 2][1:]
        if name == "feature":
            return ("feature", value), i + 3
        if name in ANY_VALUE:
            return ("is", True), i + 3
        if name in TRUE_VALUES:
            return ("is", value in TRUE_VALUES[name]), i + 3
        return ("unset", f'{name} = "{value}"'), i + 3
    if name == "test":
        return ("test",), i + 1
    if name in TRUE_NAMES:
        return ("is", True), i + 1
    if name in ("windows", "doc", "docsrs"):
        return ("is", False), i + 1
    return ("unset", name), i + 1


def holds(pred: Pred, features: frozenset[str], test: bool = True) -> bool:
    """Whether the predicate holds in the lane's build with `features` on (a build that is not a
    test build where `test` is false)."""
    kind = pred[0]
    if kind == "all":
        return all(holds(p, features, test) for p in pred[1])
    if kind == "any":
        return any(holds(p, features, test) for p in pred[1])
    if kind == "not":
        return not holds(pred[1], features, test)
    if kind == "feature":
        return pred[1] in features
    if kind == "test":
        return test
    if kind == "is":
        return pred[1]
    return False


Clause = tuple[frozenset[str], frozenset[str]]  # the features a conjunction needs on, and off


def clauses(pred: Pred, negated: bool = False, test: bool = True) -> list[Clause]:
    """The predicate as conjunctions of features on and off, one of which must hold; none where it
    never holds (in a build that is not a test build where `test` is false). ValueError past
    `MOST_CLAUSES`."""
    kind = pred[0]
    if kind == "not":
        return clauses(pred[1], not negated, test)
    if kind in ("all", "any"):
        conjoin = (kind == "all") != negated
        if conjoin:
            out: list[Clause] = [(frozenset(), frozenset())]
            for p in pred[1]:
                out = [(a_on | b_on, a_off | b_off) for a_on, a_off in out for b_on, b_off in clauses(p, negated, test)
                       if not (a_on | b_on) & (a_off | b_off)]
                if len(out) > MOST_CLAUSES:
                    raise ValueError("too many conjunctions")
            return out
        found: list[Clause] = []
        for p in pred[1]:
            found += clauses(p, negated, test)
        if len(found) > MOST_CLAUSES:
            raise ValueError("too many conjunctions")
        return found
    if kind == "feature":
        return [(frozenset(), frozenset({pred[1]}))] if negated else [(frozenset({pred[1]}), frozenset())]
    value = test if kind == "test" else pred[1] if kind == "is" else False
    return [(frozenset(), frozenset())] if value != negated else []


# --- members ----------------------------------------------------------------------------------


@dataclass(frozen=True)
class Member:
    name: str
    directory: str  # relative to the root
    lib: str  # the library's root source, relative to the root
    features: dict = field(hash=False, compare=False)  # each feature and what it turns on
    default: frozenset[str] = frozenset()  # the crate's own features its default build turns on

    def closure(self, asked) -> frozenset[str]:
        """The crate's own features a build that asks `asked` turns on."""
        seen: set[str] = set()
        todo = list(asked)
        while todo:
            name = todo.pop()
            if name in seen or name not in self.features:
                continue
            seen.add(name)
            todo.extend(e for e in self.features[name] if not e.startswith("dep:") and "/" not in e)
        return frozenset(seen)

    def built(self, args: tuple[str, ...]) -> frozenset[str]:
        """The crate's own features a build with cargo arguments `args` turns on."""
        asked: list[str] = [] if "--no-default-features" in args else ["default"]
        for i, arg in enumerate(args):
            if arg == "--features" and i + 1 < len(args):
                asked += [f for f in re.split(r"[,\s]+", args[i + 1]) if f]
            elif arg.startswith("--features="):
                asked += [f for f in re.split(r"[,\s]+", arg[len("--features="):]) if f]
        return self.closure(asked)


def members(read: Reader) -> list[Member]:
    """The workspace's members under `crates/` that have a library, in the order the workspace
    names them. ValueError for a manifest this does not read."""
    root_text = read("Cargo.toml")
    if root_text is None:
        raise ValueError("Cargo.toml: no workspace manifest")
    listed = (read_toml(root_text).get("workspace") or {}).get("members") or []
    out: list[Member] = []
    for directory in listed:
        if not isinstance(directory, str) or not directory.startswith("crates/"):
            continue
        text = read(f"{directory}/Cargo.toml")
        if text is None:
            raise ValueError(f"{directory}/Cargo.toml: a member with no manifest")
        doc = read_toml(text)
        name = (doc.get("package") or {}).get("name")
        if not isinstance(name, str):
            raise ValueError(f"{directory}/Cargo.toml: no package name")
        lib = (doc.get("lib") or {}).get("path", "src/lib.rs")
        if read(f"{directory}/{lib}") is None:
            continue
        table = {k: [e for e in v if isinstance(e, str)] for k, v in (doc.get("features") or {}).items()
                 if isinstance(v, list)}
        member = Member(name, directory, f"{directory}/{lib}", table)
        out.append(Member(name, directory, member.lib, table, member.closure(["default"])))
    return out


# --- modules ----------------------------------------------------------------------------------

@dataclass
class Test:
    """A libtest filter of a module's tests, and the `cfg`s from the library's root down to it."""

    filter: str
    cfgs: tuple[Pred, ...]
    form: frozenset[str] | None = None  # the features past the default ones it is built with
    unset: tuple[str, ...] = ()  # the names its form reads as unset


@dataclass
class Module:
    crate: str
    file: str
    path: tuple[str, ...]
    cfgs: tuple[Pred, ...]
    unsafe: bool = False
    ffi: str | None = None  # the first sign of the rule's `ffi` its code holds
    model: str | None = None  # the model checker's `cfg` the module is built under alone
    tests: list[Test] = field(default_factory=list)


def _attr(toks: list[str], i: int) -> tuple[int, list[str]]:
    """The tokens inside the attribute whose `#` is at `i`, and the index after it."""
    at = i + 2 if i + 1 < len(toks) and toks[i + 1] == "!" else i + 1
    if at >= len(toks) or toks[at] != "[":
        return i + 1, []
    end = _closing(toks, at)
    return end + 1, toks[at + 1:end]


def _attr_cfg(inner: list[str]) -> Pred | None:
    """The predicate of a `cfg(..)` attribute, None for another attribute. ValueError for a
    `cfg` this does not read."""
    if len(inner) >= 3 and inner[0] == "cfg" and inner[1] == "(":
        return parse_cfg(inner[2:_closing(inner, 1)])
    return None


def _attr_path(inner: list[str]) -> str | None:
    if len(inner) == 3 and inner[0] == "path" and inner[1] == "=" and is_string(inner[2]):
        return inner[2][1:]
    return None


def _set(pred: Pred, name: str) -> Pred:
    """The predicate with the unset name `name` read as set."""
    kind = pred[0]
    if kind in ("all", "any"):
        return (kind, [_set(p, name) for p in pred[1]])
    if kind == "not":
        return ("not", _set(pred[1], name))
    return ("is", True) if pred == ("unset", name) else pred


def _model_only(cfgs: tuple[Pred, ...]) -> str | None:
    """The name of `MODEL_CFGS` the `cfg`s need set to hold at all, whatever the features (in a
    test build or not); None where they hold without one, or hold with none."""
    whole: Pred = ("all", list(cfgs))
    try:
        if clauses(whole) or clauses(whole, test=False):
            return None
        for name in sorted(MODEL_CFGS):
            if clauses(_set(whole, name)):
                return name
    except ValueError:
        return None
    return None


def _requires_test(cfgs: tuple[Pred, ...]) -> bool:
    """Whether the `cfg`s hold in a test build and in no other, whatever the features."""
    try:
        return bool(clauses(("all", list(cfgs)))) and not clauses(("all", list(cfgs)), test=False)
    except ValueError:
        return False


class _Walk:
    """The modules of one member's library, from its root down its `mod` declarations."""

    def __init__(self, member: Member, read: Reader) -> None:
        self.member = member
        self.read = read
        self.modules: list[Module] = []
        self.unread: list[str] = []
        self.seen: set[str] = set()

    def file(self, path: str, modpath: tuple[str, ...], cfgs: tuple[Pred, ...], test: bool,
             owner: Module | None) -> None:
        if path in self.seen:
            return
        text = self.read(path)
        if text is None:
            self.unread.append(f"{path}: declared and not found")
            return
        self.seen.add(path)
        module = owner if test else Module(self.member.name, path, modpath, cfgs, model=_model_only(cfgs))
        # A source with no unsafe code and no module below it says nothing this reads: most of a
        # library, passed over without its tokens.
        if not _MOD_HINT.search(text) and (test or not _UNSAFE_HINT.search(text)):
            if not test:
                self.modules.append(module)
            return
        toks = tokens(text)
        if not test:
            self.modules.append(module)
        name = PurePosixPath(path).name
        children = str(PurePosixPath(path).parent) if name in ("mod.rs", "lib.rs", "main.rs") \
            else str(PurePosixPath(path).with_suffix(""))
        try:
            self.items(toks, 0, len(toks), path, children, modpath, cfgs, test, module)
        except ValueError as error:
            self.unread.append(f"{path}: {error}")

    def items(self, toks: list[str], i: int, end: int, path: str, children: str, modpath: tuple[str, ...],
              cfgs: tuple[Pred, ...], test: bool, module: Module | None) -> None:
        """Reads the items of a module body `toks[i:end]`."""
        pending: list[Pred] = []
        mod_path_attr: str | None = None
        while i < end:
            tok = toks[i]
            if tok == "#":
                nxt, inner = _attr(toks, i)
                inner_attr = i + 1 < len(toks) and toks[i + 1] == "!"
                pred = _attr_cfg(inner)
                if pred is not None:
                    if inner_attr:
                        cfgs = cfgs + (pred,)
                        test = test or _requires_test(cfgs)
                    else:
                        pending.append(pred)
                if inner and inner[0] == "link" and not test and module is not None \
                        and module.ffi is None:
                    module.ffi = "#[link]"
                found_path = _attr_path(inner)
                if found_path is not None:
                    mod_path_attr = found_path
                if inner == ["test"] and not inner_attr and module is not None:
                    fn = self._fn_after(toks, nxt, end)
                    if fn is not None and not test:
                        self.own_test(module, modpath, fn, cfgs + tuple(pending))
                i = nxt
                continue
            if tok == "mod" and i + 1 < end and is_ident(toks[i + 1]):
                name = toks[i + 1]
                inner_cfgs = cfgs + tuple(pending)
                inner_test = test or _requires_test(inner_cfgs)
                if i + 2 < end and toks[i + 2] == ";":
                    if mod_path_attr is not None:
                        child = posixpath.normpath(posixpath.join(posixpath.dirname(path), mod_path_attr))
                    else:
                        child = f"{children}/{name}.rs"
                        if self.read(child) is None:
                            child = f"{children}/{name}/mod.rs"
                    if inner_test and not test:
                        if module is not None:
                            self.test_mod(module, modpath + (name,), inner_cfgs, child)
                    self.file(child, modpath + (name,), inner_cfgs, inner_test,
                              module if inner_test else None)
                    i += 3
                elif i + 2 < end and toks[i + 2] == "{":
                    close = _closing(toks, i + 2)
                    if inner_test and not test and module is not None:
                        self.test_mod(module, modpath + (name,), inner_cfgs, None, toks[i + 3:close])
                    self.items(toks, i + 3, close, path, f"{children}/{name}", modpath + (name,), inner_cfgs,
                               inner_test, module)
                    i = close + 1
                else:
                    i += 1
                pending, mod_path_attr = [], None
                continue
            if not test and module is not None:
                self.facts(toks, i, module)
            if tok in (";", "}"):
                pending, mod_path_attr = [], None
            elif tok == "{":
                close = _closing(toks, i)
                if not test and module is not None:
                    for j in range(i + 1, close):
                        self.facts(toks, j, module)
                i = close + 1
                pending, mod_path_attr = [], None
                continue
            i += 1

    @staticmethod
    def _fn_after(toks: list[str], i: int, end: int) -> str | None:
        """The name of the function the attributes from `i` mark."""
        while i < end:
            if toks[i] == "#":
                i, _ = _attr(toks, i)
                continue
            if toks[i] == "fn":
                return toks[i + 1] if i + 1 < end and is_ident(toks[i + 1]) else None
            if toks[i] in (";", "{", "}"):
                return None
            i += 1
        return None

    def facts(self, toks: list[str], i: int, module: Module) -> None:
        """What the token at `i` says of the module's own code: unsafe, and the rule's `ffi`."""
        tok = toks[i]
        if tok == "unsafe":
            nxt = toks[i + 1] if i + 1 < len(toks) else ""
            if nxt in ("{", "fn", "impl", "extern", "trait"):
                module.unsafe = True
        if module.ffi is not None:
            return
        if tok == "extern":
            if i + 2 < len(toks) and is_string(toks[i + 1]) and toks[i + 2] == "{":
                module.ffi = f'extern "{toks[i + 1][1:]}" {{ .. }}'
        elif is_string(tok):
            return
        elif tok.endswith("::") or tok.endswith("arch") and "::" in tok:
            module.ffi = tok
        elif tok.endswith("!") and len(tok) > 1:
            module.ffi = tok
        elif tok == "#" and i + 2 < len(toks) and toks[i + 1] == "[" and toks[i + 2] == "link":
            # An extern block's own attribute, inside the item that holds it.
            module.ffi = "#[link]"

    def test_mod(self, module: Module, path: tuple[str, ...], cfgs: tuple[Pred, ...], file: str | None,
                 body: list[str] | None = None) -> None:
        """A test-only module of `module`: one filter, or one per function at the library's root."""
        if len(path) > 1:
            module.tests.append(Test("::".join(path) + "::", cfgs))
            return
        if body is None:
            text = self.read(file) if file is not None else None
            body = tokens(text) if text is not None else []
        for j, tok in enumerate(body):
            if tok == "#" and j + 2 < len(body) and body[j + 1] == "[" \
                    and body[j + 2] == "test":
                fn = self._fn_after(body, j, len(body))
                if fn is not None:
                    module.tests.append(Test(f"{path[0]}::{fn}", cfgs))

    @staticmethod
    def own_test(module: Module, modpath: tuple[str, ...], fn: str, cfgs: tuple[Pred, ...]) -> None:
        module.tests.append(Test("::".join(modpath + (fn,)), cfgs))


@dataclass
class Inventory:
    members: list[Member]
    modules: list[Module]
    unread: list[str]  # what was declared and could not be read, said


def inventory(read: Reader) -> Inventory:
    """Every module of every member's library, with what it holds and the form of each test."""
    found = members(read)
    modules: list[Module] = []
    unread: list[str] = []
    for member in found:
        walk = _Walk(member, read)
        walk.file(member.lib, (), (), False, None)
        for module in walk.modules:
            if member.name.endswith("-sys") and module.ffi is None:
                module.ffi = "a member named *-sys"
            for test in module.tests:
                test.form, test.unset = form(member, test.cfgs)
        modules += walk.modules
        unread += walk.unread
    return Inventory(found, modules, unread)


def form(member: Member, cfgs: tuple[Pred, ...]) -> tuple[frozenset[str] | None, tuple[str, ...]]:
    """The fewest features past the member's default ones that make every `cfg` hold, None where
    none does; and the names read as unset on the way."""
    unset = tuple(sorted({u for p in cfgs for u in _unset(p)}))
    try:
        options = clauses(("all", list(cfgs)))
    except ValueError:
        return None, unset
    best: frozenset[str] | None = None
    for on, off in options:
        if not on <= set(member.features):
            continue
        built = member.closure(member.default | on)
        if built & off:
            continue
        extra = frozenset(on - member.default)
        if best is None or (len(extra), sorted(extra)) < (len(best), sorted(best)):
            best = extra
    return best, unset


def _unset(pred: Pred) -> list[str]:
    if pred[0] in ("all", "any"):
        return [u for p in pred[1] for u in _unset(p)]
    if pred[0] == "not":
        return _unset(pred[1])
    return [pred[1]] if pred[0] == "unset" else []


# --- what the lane runs -----------------------------------------------------------------------


@dataclass(frozen=True)
class Written:
    """A unit of the lane written in verify_plan.py: its crate, cargo arguments and filters."""

    crate: str
    args: tuple[str, ...]
    filters: tuple[str, ...]


@dataclass(frozen=True)
class Made:
    unit: str
    crate: str
    args: tuple[str, ...]
    filters: tuple[str, ...]


def unit_name(extra: frozenset[str]) -> str:
    if not extra:
        return UNIT
    return f"{UNIT}-{hashlib.sha256(','.join(sorted(extra)).encode()).hexdigest()[:8]}"


def covered(member: Member, test: Test, written: list[Written]) -> bool:
    """Whether a written unit runs the test: its filter is part of the test's, and its build makes
    every `cfg` of the test hold."""
    for unit in written:
        if unit.crate != member.name:
            continue
        built = member.built(unit.args)
        if any(f in test.filter for f in unit.filters) and all(holds(p, built) for p in test.cfgs):
            return True
    return False


def assess(inv: Inventory, written: list[Written]) -> tuple[list[Made], list[tuple[Module, str]]]:
    """The units the lane runs past the written ones, and each unread module with why."""
    by_name = {m.name: m for m in inv.members}
    groups: dict[tuple[str, frozenset[str]], list[Test]] = {}
    unread: list[tuple[Module, str]] = []
    for module in inv.modules:
        if not module.unsafe or module.ffi is not None or module.model is not None:
            continue
        member = by_name[module.crate]
        if not module.tests:
            unread.append((module, "no test"))
            continue
        formed = [t for t in module.tests if t.form is not None]
        if not formed:
            unset = sorted({u for t in module.tests for u in t.unset})
            unread.append((module, "no form" + (f" (unset: {', '.join(unset)})" if unset else "")))
            continue
        for test in formed:
            if covered(member, test, written):
                continue
            key = (module.crate, test.form)
            if all(t.filter != test.filter for t in groups.setdefault(key, [])):
                groups[key].append(test)
    made = []
    for crate, units in merged(by_name, groups):
        for extra, tests in units:
            args = ("--features", ",".join(sorted(extra))) if extra else ()
            made.append(Made(unit_name(extra), crate, args, tuple(t.filter for t in tests)))
    return made, unread


def merged(by_name: dict[str, Member], groups: dict[tuple[str, frozenset[str]], list[Test]]
           ) -> list[tuple[str, list[tuple[frozenset[str], list[Test]]]]]:
    """Each crate's tests in as few builds as hold them: a set of tests joins a unit of its crate when
    the union of the two's features keeps every `cfg` of both holding, the sets with fewer features
    first, so a crate is built once where its features allow it."""
    crates: dict[str, list[tuple[frozenset[str], list[Test]]]] = {}
    for (crate, extra), tests in sorted(groups.items(), key=lambda g: (len(g[0][1]), sorted(g[0][1]))):
        member = by_name[crate]
        units = crates.setdefault(crate, [])
        for k, (have, held) in enumerate(units):
            union = have | extra
            built = member.closure(member.default | union)
            if all(holds(p, built) for t in (*held, *tests) for p in t.cfgs):
                units[k] = (union, held + [t for t in tests if all(h.filter != t.filter for h in held)])
                break
        else:
            units.append((extra, list(tests)))
    order = list(dict.fromkeys(crate for crate, _ in groups))
    return [(crate, crates[crate]) for crate in order]


def disk(root: Path) -> Reader:
    def read(path: str) -> str | None:
        p = root / path
        try:
            return p.read_text(encoding="utf-8", errors="replace") if p.is_file() else None
        except OSError:
            return None
    return read


# --- the gate ---------------------------------------------------------------------------------


def written_units() -> list[Written]:
    """The lane's units written in verify_plan.py: every one names its cargo arguments."""
    import verify_plan  # a sibling that imports this file for the units it makes

    return [Written(u.crate, u.args, u.filters) for u in verify_plan.UNITS if "miri" in u.lanes]


def made_units(root: Path = ROOT) -> list[Made]:
    """The units the lane runs past the written ones, read from the tree at `root`."""
    return assess(inventory(disk(root)), written_units())[0]


def check(root: Path, ceiling: int = UNREAD_CEILING, written: list[Written] | None = None,
          read: Reader | None = None) -> tuple[int, list[str]]:
    """(exit code, lines said) of the check of the tree at `root`."""
    inv = inventory(read if read is not None else disk(root))
    made, unread = assess(inv, written_units() if written is None else written)
    unsafe = [m for m in inv.modules if m.unsafe]
    ffi = [m for m in unsafe if m.ffi is not None]
    model = [m for m in unsafe if m.ffi is None and m.model is not None]
    said = [f"miri-inventory: {len(inv.members)} librar(ies), {len(inv.modules)} module(s), {len(unsafe)} of "
            f"unsafe code, {len(ffi)} left out by rule (ffi), {len(model)} (model); {len(made)} unit(s) made, "
            f"{sum(len(u.filters) for u in made)} filter(s); {len(unread)} unread"]
    if inv.unread:
        said.append(f"miri-inventory FAIL: {len(inv.unread)} source(s) not read, so no module of them is judged:")
        said += [f"  {line}" for line in inv.unread]
        return 1, said
    if len(unread) > ceiling:
        said.append(f"miri-inventory FAIL: {len(unread)} module(s) of unsafe code the interpreter reads none of, "
                    f"past the ceiling of {ceiling} (UNREAD_CEILING). Give the new one a test the lane can "
                    "form, move its unsafe code where a tested kernel holds it, or delete it "
                    "(`python3 scripts/lib/miri_inventory.py --table` lists them).")
        return 1, said
    if len(unread) < ceiling:
        said.append(f"miri-inventory FAIL: {len(unread)} module(s) unread, under the ceiling of {ceiling}: lower "
                    f"UNREAD_CEILING in scripts/lib/miri_inventory.py to {len(unread)} in this change, so the "
                    "count cannot rise back unseen.")
        return 1, said
    said.append("miri-inventory: OK")
    return 0, said


def table(root: Path) -> list[str]:
    """The unread modules as a table."""
    _, unread = assess(inventory(disk(root)), written_units())
    rows = ["| crate | module | file | why |", "|---|---|---|---|"]
    for module, why in sorted(unread, key=lambda r: (r[0].crate, r[0].file)):
        rows.append(f"| {module.crate} | {'::'.join(module.path) or '(root)'} | {module.file} | {why} |")
    return rows


# --- selftest ---------------------------------------------------------------------------------

_FIXTURE = {
    "Cargo.toml": '[workspace]\nmembers = [\n  # a comment ] with a bracket\n  "crates/a",\n'
                  '  "crates/b-sys",\n  "crates/c",\n  "tools/t",\n]\n',
    "crates/a/Cargo.toml": '[package]\nname = "wz-a"\n[features]\ndefault = ["std"]\nstd = []\n'
                           'extra = []\ngated = ["extra"]\n',
    "crates/a/src/lib.rs": (
        "mod plain;\nmod ffi;\n#[cfg(feature = \"gated\")]\nmod gated;\n#[cfg(not(feature = \"std\"))]\n"
        "mod nostd;\nmod untested;\nmod safe;\nmod written;\n#[cfg(wz_custom)]\nmod custom;\n"
        "#[cfg(any(test, feature = \"extra\"))]\nmod support;\n#[cfg(windows)]\nmod elsewhere;\n"
        "#[cfg(not(feature = \"extra\"))]\nmod apart;\n#[cfg(feature = \"extra\")]\nmod more;\n"
        "#[cfg(all(test, loom))]\nmod modelled;\n"
        "pub fn f() { unsafe {} }\n#[cfg(test)]\nmod tests;\n"),
    "crates/a/src/tests.rs": "#[test]\nfn root_case() {}\n",
    "crates/a/src/plain.rs": (
        "// libc::getpid() in a comment\npub fn p() -> u8 { let _ = \"extern \\\"C\\\" { libc::x }\"; "
        "let _ = r#\"} unsafe {\"#; let _ = '{'; let _ = (\"out of range!\", \"a::\"); "
        "unsafe { core::mem::zeroed() } }\n"
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n"),
    "crates/a/src/ffi.rs": "pub fn f() { unsafe { libc::getpid(); } }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
    "crates/a/src/gated.rs": "pub unsafe fn g() {}\n#[cfg(test)]\nmod tests;\n",
    "crates/a/src/gated/tests.rs": "#[test]\nfn t() { unsafe { libc::getpid(); } }\n",
    "crates/a/src/nostd.rs": "struct X;\nunsafe impl Send for X {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
    "crates/a/src/untested.rs": "pub unsafe fn u() {}\n",
    "crates/a/src/safe.rs": "pub fn s() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() { unsafe {} }\n}\n",
    "crates/a/src/written.rs": "pub fn w() { unsafe {} }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
    "crates/a/src/custom.rs": "pub fn c() { unsafe {} }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
    "crates/a/src/support.rs": "pub fn s() { unsafe {} }\n",
    "crates/a/src/elsewhere.rs": "pub fn e() { unsafe {} }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
    "crates/a/src/apart.rs": "pub fn a() { unsafe {} }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
    "crates/a/src/more.rs": "pub fn m() { unsafe {} }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
    "crates/a/src/modelled.rs": "pub fn l() { unsafe {} }\n#[test]\nfn t() {}\n",
    "crates/b-sys/Cargo.toml": '[package]\nname = "b-sys"\n',
    "crates/b-sys/src/lib.rs": "pub fn b() { unsafe {} }\n",
    "crates/c/Cargo.toml": '[package]\nname = "c"\n',
    "crates/c/src/main.rs": "fn main() { unsafe {} }\n",
}


def selftest() -> int:
    cases = 0

    def read(tree: dict[str, str]) -> Reader:
        return tree.get

    # Red if a comment, a string or a character is read as code, or a raw string ends early.
    toks = tokens("unsafe /* b /* mod */ d */ \"e{\" r#\"f\"g\"# 'h' '{' 'a fn  x // mod\n{ libc :: y "
                  "core::arch std::fs asm ! #[cfg(feature = \"a\")] }")
    assert toks == ["unsafe", '"e{', '"f"g', "fn", "x", "{", "libc::", "core::arch", "asm!", "#", "[", "cfg", "(",
                    "feature", "=", '"a', ")", "]", "}"], toks
    cases += 1

    # Red if a predicate is misread, or one this cannot read is passed.
    def cfg_of(text: str) -> Pred:
        return parse_cfg(tokens(f"#[cfg({text})]")[4:-2])

    pred = cfg_of('all(feature = "a", not(any(windows, feature = "b")), target_os = "linux")')
    assert pred == ("all", [("feature", "a"), ("not", ("any", [("is", False), ("feature", "b")])),
                            ("is", True)]), pred
    assert holds(pred, frozenset({"a"})) and not holds(pred, frozenset({"a", "b"}))
    assert sorted(clauses(pred)) == [(frozenset({"a"}), frozenset({"b"}))], clauses(pred)
    assert clauses(("not", ("all", [("feature", "a"), ("feature", "b")]))) == [
        (frozenset(), frozenset({"a"})), (frozenset(), frozenset({"b"}))]
    assert clauses(("test",), test=False) == [] and clauses(("not", ("test",)), test=False) != []
    for bad in ('foo(bar)', 'all(feature = "a"', 'not(a, b)', 'feature = "a" b'):
        try:
            cfg_of(bad)
        except ValueError:
            cases += 1
        else:
            raise AssertionError(f"{bad!r} was read as a predicate")
    assert _requires_test((("test",),)) and _requires_test((("all", [("test",), ("feature", "a")]),))
    assert not _requires_test((("any", [("test",), ("feature", "a")]),))
    assert not _requires_test((("is", False),))
    cases += 1

    # Red if a module only a model checker's build compiles is judged as one the lane can build, or
    # one that holds without the model's name, or under another unset name, is left out for it.
    assert _model_only((("all", [("test",), ("unset", "loom")]),)) == "loom"
    assert _model_only((("unset", "loom"), ("feature", "a"))) == "loom"
    assert _model_only((("any", [("unset", "loom"), ("feature", "a")]),)) is None
    assert _model_only((("all", [("test",), ("not", ("unset", "loom"))]),)) is None
    assert _model_only((("unset", "wz_custom"),)) is None and _model_only(()) is None
    cases += 1

    # Red if a module is misread: each of the fixture's modules is what its name says.
    inv = inventory(read(_FIXTURE))
    assert [m.name for m in inv.members] == ["wz-a", "b-sys"], inv.members
    assert inv.members[0].default == {"default", "std"}, inv.members[0].default
    assert not inv.unread, inv.unread
    mods = {"::".join(m.path) or "(root)": m for m in inv.modules if m.crate == "wz-a"}
    assert sorted(mods) == ["(root)", "apart", "custom", "elsewhere", "ffi", "gated", "modelled", "more", "nostd",
                            "plain", "safe", "support", "untested", "written"], sorted(mods)
    assert [n for n, m in mods.items() if m.unsafe] == ["(root)", "plain", "ffi", "gated", "nostd", "untested",
                                                        "written", "custom", "support", "elsewhere", "apart",
                                                        "more", "modelled"], mods
    assert mods["ffi"].ffi == "libc::" and mods["plain"].ffi is None and mods["gated"].ffi is None, mods
    assert [n for n, m in mods.items() if m.model is not None] == ["modelled"], mods
    assert mods["modelled"].model == "loom" and [t.filter for t in mods["modelled"].tests] == ["modelled::t"]
    assert [m.ffi for m in inv.modules if m.crate == "b-sys"] == ["a member named *-sys"]
    assert [t.filter for t in mods["(root)"].tests] == ["tests::root_case"], mods["(root)"].tests
    assert [(t.filter, t.form) for t in mods["gated"].tests] == [("gated::tests::", frozenset({"gated"}))], \
        mods["gated"].tests
    assert [t.form for t in mods["nostd"].tests] == [None]
    assert [(t.form, t.unset) for t in mods["custom"].tests] == [(None, ("wz_custom",))]
    assert [t.form for t in mods["elsewhere"].tests] == [None]
    cases += 1

    # Red if a module a written unit runs is made a unit again, tests are built together whose
    # features undo one's cfg (`apart` beside `extra`), or apart where they need not be (`more` and
    # `gated`), or an unread module is missed or one read is counted.
    written = [Written("wz-a", (), ("written::",))]
    made, unread = assess(inv, written)
    assert made == [Made("unsafe", "wz-a", (), ("tests::root_case", "plain::tests::", "apart::tests::")),
                    Made(unit_name(frozenset({"extra", "gated"})), "wz-a", ("--features", "extra,gated"),
                         ("more::tests::", "gated::tests::"))], made
    assert unit_name(frozenset({"gated"})).startswith("unsafe-") and len(unit_name(frozenset({"gated"}))) == 15
    assert sorted(("::".join(m.path), why) for m, why in unread) == [
        ("custom", "no form (unset: wz_custom)"), ("elsewhere", "no form"), ("nostd", "no form"),
        ("support", "no test"), ("untested", "no test")], unread
    cases += 1
    # A written unit whose build leaves the test's cfg unheld does not run it.
    made, _ = assess(inv, [Written("wz-a", ("--no-default-features", "--features", "extra"), ("gated::",))])
    assert any("gated::tests::" in u.filters for u in made), made
    made, _ = assess(inv, [Written("wz-a", ("--features", "extra,gated"), ("gated::",))])
    assert not any("gated::tests::" in u.filters for u in made), made
    cases += 1

    # Red if the ceiling is not held in both directions, or a source not read passes.
    for ceiling, code, needle in ((5, 0, "OK"), (4, 1, "past the ceiling"), (6, 1, "lower UNREAD_CEILING")):
        got, said = check(Path("."), ceiling, written, read(_FIXTURE))
        assert got == code and needle in said[-1], (ceiling, got, said)
        cases += 1
    broken = dict(_FIXTURE)
    broken["crates/a/src/lib.rs"] += "mod missing;\n#[cfg(accessible(x))]\nmod odd;\n"
    got, said = check(Path("."), 5, written, read(broken))
    assert got == 1 and "not read" in said[1] and any("missing" in s for s in said) \
        and any("lib.rs" in s and "predicate" in s for s in said), said
    cases += 1

    print(f"miri_inventory selftest: {cases} case(s) passed")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--table", action="store_true")
    mode.add_argument("--units", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    args = parser.parse_args(argv)
    try:
        if args.selftest:
            return selftest()
        if args.table:
            print("\n".join(table(ROOT)))
            return 0
        if args.units:
            for unit in made_units(ROOT):
                print("|".join((unit.unit, unit.crate, " ".join(unit.args), " ".join(unit.filters))))
            return 0
        code, said = check(ROOT)
    except (ValueError, TomlError) as error:
        print(f"miri-inventory FAIL: {error}", file=sys.stderr)
        return 1
    for line in said:
        print(line, file=sys.stderr if "FAIL" in line or line.startswith("  ") else sys.stdout)
    return code


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
