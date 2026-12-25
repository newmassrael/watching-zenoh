#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a script asks of a module of scripts/lib is there, and takes what it is given.

    sibling_call_gate.py --range A..B    what the scripts that range changes, and those that call them, ask
    sibling_call_gate.py --check         what every script of HEAD asks
    sibling_call_gate.py --selftest

## Why

A landing gave a function of `land_preflight.py` another argument. `queue_forms.py` calls it with three, and
judging a form that broke then ended in a TypeError on main. Its selftest says so in seconds, but before a landing
a module's selftest runs where its own source changes, or where it declares what it reads
(`changed_gate_selftests.py`), and four of some two hundred and forty declare it. Python reads a call only when
it makes it, so nothing else says before a landing that a call and what it calls disagree. This reads them all.

## What is judged

Of each `.py` under scripts/, what it takes from a sibling it imports, a module beside it or one of scripts/lib:

- a name, as `module.name` or `from module import name`, is bound at the module's top level;
- a call of one is given every argument it has no default for, none it does not take, and none twice. What a class
  takes is its `__init__`'s, or the fields of a `NamedTuple` or a dataclass.

A name is read in the scope it stands in, so one a function binds itself is not the import of that name.

`--range` reads the changed scripts, and of the others those whose text holds the name of a definition the range
took away or gave other parameters. What was wrong before the range is not the range's.

## What it does not say

A call through a variable, a method, `functools.partial` or an executor's `submit`, one that unpacks its arguments
(`*`, `**`), and one of what a decorator or an assignment made are not judged: what those take is not in the text.
"""

from __future__ import annotations

import ast
import re
import sys
from collections.abc import Iterable
from pathlib import Path, PurePosixPath
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
from git_tree import GitError, GitTree, MemoryTree, git  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS, LIB = "scripts/", "scripts/lib"
#: The decorators that leave a function's parameters as they are written.
KEEPS_PARAMETERS = frozenset({"cache", "lru_cache", "contextmanager"})
GLOBAL = re.compile(r"^\s*global\s", re.M)


class Takes(NamedTuple):
    """The parameters of a definition: those given by position, how many of them by position alone, those that have
    no default, those by name alone, and whether it takes any more of either kind."""
    positional: tuple[str, ...]
    only: int
    needed: frozenset[str]
    named: frozenset[str]
    more: bool
    more_named: bool


class Given(NamedTuple):
    """The arguments of a call."""
    positional: int
    named: tuple[str, ...]


class Use(NamedTuple):
    """What a script asks of a sibling at `line`: its `name`, and the arguments when it calls it."""
    line: int
    module: str
    name: str
    given: Given | None


class Read(NamedTuple):
    """A script: every name its top level binds with what it takes, None where the text does not say; whether it
    may bind others; what it uses of its siblings, None where that was not asked."""
    names: dict[str, tuple[Takes, ...] | None]
    open: bool
    uses: list[Use] | None


# -- what a module defines ----------------------------------------------------------------------------


def _last(node: ast.expr) -> str:
    """The last word of a name, a dotted name, or a call of one."""
    node = node.func if isinstance(node, ast.Call) else node
    return node.attr if isinstance(node, ast.Attribute) else node.id if isinstance(node, ast.Name) else ""


def _parameters(node: ast.FunctionDef | ast.AsyncFunctionDef, bound: int = 0) -> Takes:
    """What `node` takes, past its first `bound` parameters."""
    a = node.args
    every = [x.arg for x in (*a.posonlyargs, *a.args)]
    needed = set(every[bound:len(every) - len(a.defaults)])
    needed |= {x.arg for x, default in zip(a.kwonlyargs, a.kw_defaults) if default is None}
    return Takes(tuple(every[bound:]), max(len(a.posonlyargs) - bound, 0), frozenset(needed),
                 frozenset(x.arg for x in a.kwonlyargs), a.vararg is not None, a.kwarg is not None)


def _fields(node: ast.ClassDef) -> Takes | None:
    """What a class whose fields are its parameters takes; None where one of them is made otherwise."""
    names: list[str] = []
    needed: set[str] = set()
    for item in node.body:
        if not isinstance(item, ast.AnnAssign) or not isinstance(item.target, ast.Name):
            continue
        said = ast.unparse(item.annotation)
        if "ClassVar" in said:
            continue
        if "KW_ONLY" in said or "InitVar" in said:
            return None
        default = item.value is not None
        if isinstance(item.value, ast.Call) and _last(item.value) == "field":
            given = {k.arg: k.value for k in item.value.keywords}
            if "init" in given or "kw_only" in given:
                return None
            default = bool(given.keys() & {"default", "default_factory"})
        names.append(item.target.id)
        if not default:
            needed.add(item.target.id)
    return Takes(tuple(names), 0, frozenset(needed), frozenset(), False, False)


def _takes(node: ast.stmt) -> Takes | None:
    """What a call of the function or class `node` takes; None where its text does not say."""
    if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
        return _parameters(node) if all(_last(d) in KEEPS_PARAMETERS for d in node.decorator_list) else None
    if not isinstance(node, ast.ClassDef) or node.keywords:
        return None
    methods = {m.name: m for m in node.body if isinstance(m, ast.FunctionDef)}
    if "__new__" in methods:
        return None
    if [_last(b) for b in node.bases] == ["NamedTuple"] and not node.decorator_list:
        return _fields(node)
    if node.bases:
        return None
    if not node.decorator_list:
        return _parameters(methods["__init__"], 1) if "__init__" in methods else Takes((), 0, frozenset(), frozenset(),
                                                                                         False, False)
    one = node.decorator_list[0] if len(node.decorator_list) == 1 else None
    if one is None or _last(one) != "dataclass" or "__init__" in methods:
        return None
    if isinstance(one, ast.Call) and any(k.arg in (None, "init", "kw_only") for k in one.keywords):
        return None
    return _fields(node)


# -- what a script binds, scope by scope --------------------------------------------------------------


class _Bound(ast.NodeVisitor):
    """The names the statements of one scope bind, each with the nodes that bind it: an import, a definition, or
    None for a value. What a nested scope binds is its own."""

    def __init__(self) -> None:
        self.names: dict[str, list[ast.AST | None]] = {}
        self.outer: set[str] = set()
        self.star = False

    def add(self, name: str, node: ast.AST | None = None) -> None:
        self.names.setdefault(name, []).append(node)

    def visit_Import(self, node: ast.Import) -> None:
        for alias in node.names:
            plain = alias.asname or "." not in alias.name
            self.add(alias.asname or alias.name.partition(".")[0], ast.Import([alias]) if plain else None)

    def visit_ImportFrom(self, node: ast.ImportFrom) -> None:
        for alias in node.names:
            self.star |= alias.name == "*"
            self.add(alias.asname or alias.name, ast.ImportFrom(node.module, [alias], node.level))

    def visit_FunctionDef(self, node: ast.FunctionDef | ast.AsyncFunctionDef | ast.ClassDef) -> None:
        self.add(node.name, node)
        # What a default or a decorator binds, it binds here.
        for part in (*node.decorator_list, *getattr(node, "bases", ())):
            self.visit(part)

    visit_AsyncFunctionDef = visit_ClassDef = visit_FunctionDef

    def visit_Global(self, node: ast.Global | ast.Nonlocal) -> None:
        self.outer.update(node.names)

    visit_Nonlocal = visit_Global

    def visit_ExceptHandler(self, node: ast.ExceptHandler) -> None:
        if node.name:
            self.add(node.name)
        self.generic_visit(node)

    def visit_Name(self, node: ast.Name) -> None:
        if not isinstance(node.ctx, ast.Load):
            self.add(node.id)

    def _own(self, node: ast.AST) -> None:
        """A scope of its own, of which only a walrus binds here."""
        for part in ast.walk(node):
            if isinstance(part, ast.NamedExpr):
                self.add(part.target.id)

    visit_Lambda = visit_ListComp = visit_SetComp = visit_DictComp = visit_GeneratorExp = _own


def _bound(body: Iterable[ast.AST], parameters: ast.arguments | None = None) -> _Bound:
    out = _Bound()
    if parameters is not None:
        for arg in (*parameters.posonlyargs, *parameters.args, *parameters.kwonlyargs, parameters.vararg, parameters.kwarg):
            if arg is not None:
                out.add(arg.arg)
    for node in body:
        out.visit(node)
    for name in out.outer:
        out.names.pop(name, None)
    return out


class _Uses(ast.NodeVisitor):
    """What a script uses of the siblings `module_of` says its imports name."""

    def __init__(self, module_of) -> None:
        self.module_of = module_of
        self.scopes: list[tuple[bool, dict[str, tuple[str, str] | None]]] = []
        self.uses: list[Use] = []

    def scope(self, bound: _Bound, is_class: bool = False) -> None:
        held: dict[str, tuple[str, str] | None] = {}
        for name, nodes in bound.names.items():
            said = {self._import(node) for node in nodes}
            held[name] = said.pop() if len(said) == 1 else None
        self.scopes.append((is_class, held))

    def _import(self, node: ast.AST | None) -> tuple[str, str] | None:
        """(module, name) of what an import binds, the name "" for the module; None for anything else."""
        if isinstance(node, ast.Import):
            module = self.module_of(node.names[0].name)
            return None if module is None else (module, "")
        if isinstance(node, ast.ImportFrom) and not node.level and node.module and node.names[0].name != "*":
            module = self.module_of(node.module)
            return None if module is None else (module, node.names[0].name)
        return None

    def _named(self, name: str) -> tuple[str, str] | None:
        for depth, (is_class, held) in enumerate(reversed(self.scopes)):
            # The names of a class are seen by its own statements alone.
            if name in held and not (is_class and depth):
                return held[name]
        return None

    def _target(self, node: ast.expr) -> tuple[str, str] | None:
        """The sibling's name `node` reads."""
        if isinstance(node, ast.Name):
            at = self._named(node.id)
            return at if at is not None and at[1] else None
        if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name):
            at = self._named(node.value.id)
            return (at[0], node.attr) if at is not None and not at[1] else None
        return None

    def visit_Attribute(self, node: ast.Attribute) -> None:
        at = self._target(node)
        if at is not None and isinstance(node.ctx, ast.Load):
            self.uses.append(Use(node.lineno, *at, None))
        self.generic_visit(node)

    def visit_ImportFrom(self, node: ast.ImportFrom) -> None:
        for alias in node.names:
            at = self._import(ast.ImportFrom(node.module, [alias], node.level))
            if at is not None:
                self.uses.append(Use(node.lineno, *at, None))

    def visit_Call(self, node: ast.Call) -> None:
        at = self._target(node.func)
        if at is not None and not any(isinstance(a, ast.Starred) for a in node.args) and all(k.arg for k in node.keywords):
            self.uses.append(Use(node.lineno, *at, Given(len(node.args), tuple(k.arg for k in node.keywords))))
        self.generic_visit(node)

    def visit_FunctionDef(self, node: ast.FunctionDef | ast.AsyncFunctionDef) -> None:
        for part in (*node.decorator_list, *node.args.defaults, *(d for d in node.args.kw_defaults if d is not None)):
            self.visit(part)
        self._inside(_bound(node.body, node.args), node.body)

    visit_AsyncFunctionDef = visit_FunctionDef

    def visit_Lambda(self, node: ast.Lambda) -> None:
        for part in (*node.args.defaults, *(d for d in node.args.kw_defaults if d is not None)):
            self.visit(part)
        self._inside(_bound([node.body], node.args), [node.body])

    def visit_ClassDef(self, node: ast.ClassDef) -> None:
        for part in (*node.decorator_list, *node.bases, *(k.value for k in node.keywords)):
            self.visit(part)
        self._inside(_bound(node.body), node.body, True)

    def _comprehension(self, node: ast.ListComp | ast.SetComp | ast.DictComp | ast.GeneratorExp) -> None:
        self._inside(_bound([g.target for g in node.generators]), list(ast.iter_child_nodes(node)))

    visit_ListComp = visit_SetComp = visit_DictComp = visit_GeneratorExp = _comprehension

    def _inside(self, bound: _Bound, body: Iterable[ast.AST], is_class: bool = False) -> None:
        self.scope(bound, is_class)
        for part in body:
            self.visit(part)
        self.scopes.pop()


def read(text: str, module_of=None) -> Read:
    """The script `text`, and with `module_of` (a module's name -> its path, None for no sibling) what it uses."""
    tree = ast.parse(text)
    top = _bound(tree.body)
    names: dict[str, tuple[Takes, ...] | None] = {}
    for name, nodes in top.names.items():
        said = [None if node is None else _takes(node) for node in nodes]
        names[name] = None if None in said else tuple(said)  # type: ignore[assignment]
    # A function that declares a name global may be what binds it.
    for node in ast.walk(tree) if GLOBAL.search(text) else ():
        if isinstance(node, ast.Global):
            for name in node.names:
                names[name] = None
    may_bind_more = top.star or "__getattr__" in top.names
    if module_of is None:
        return Read(names, may_bind_more, None)
    walk = _Uses(module_of)
    walk.scope(top)
    for part in tree.body:
        walk.visit(part)
    return Read(names, may_bind_more, walk.uses)


# -- the judgement ------------------------------------------------------------------------------------


def disagrees(takes: Takes, given: Given) -> str:
    """What is wrong with a call of `given` where `takes` is taken; "" for nothing."""
    by_position = set(takes.positional[:given.positional])
    if given.positional > len(takes.positional) and not takes.more:
        return f"is given {given.positional} arguments by position and takes {len(takes.positional)}"
    by_name = set(takes.positional[takes.only:]) | takes.named
    unknown = sorted(set(given.named) - by_name)
    if unknown and not takes.more_named:
        return f"takes no {', '.join(unknown)}"
    twice = sorted(set(given.named) & by_position & by_name)
    if twice:
        return f"is given {', '.join(twice)} twice"
    missing = [p for p in (*takes.positional, *sorted(takes.named)) if p in takes.needed - by_position - set(given.named)]
    return f"is not given {', '.join(missing)}" if missing else ""


class Finding(NamedTuple):
    script: str
    line: int
    said: str


class Scripts:
    """The scripts of one tree, each parsed when it is asked for and again when what it uses is."""

    def __init__(self, tree) -> None:
        self.tree = tree
        self.paths = sorted(p for p in tree.entries if p.startswith(SCRIPTS) and p.endswith(".py"))
        self._read: dict[str, Read | None] = {}

    def sibling(self, script: str, name: str) -> str | None:
        """The path of the module `name` that `script` imports: one beside it, else one of scripts/lib."""
        for at in (f"{PurePosixPath(script).parent}/{name}.py", f"{LIB}/{name}.py"):
            if at in self.tree.entries:
                return at
        return None

    def read(self, script: str, uses: bool = False) -> Read | None:
        """The script, with what it uses where `uses` asks; None for one that does not parse, which its own run says."""
        held = self._read.get(script)
        if script not in self._read or (uses and held is not None and held.uses is None):
            try:
                held = read(self.tree.text(script) or "", (lambda name: self.sibling(script, name)) if uses else None)
            except SyntaxError:
                held = None
            self._read[script] = held
        return held

    def findings(self, scripts: Iterable[str]) -> list[Finding]:
        out: list[Finding] = []
        # All first, so that a module that is also judged is parsed once.
        for script, got in [(script, self.read(script, uses=True)) for script in scripts]:
            for use in (got.uses or ()) if got is not None else ():
                of = self.read(use.module)
                if of is None or (use.name.startswith("__") and use.name.endswith("__")):
                    continue
                said = ""
                if use.name not in of.names:
                    said = "" if of.open or use.given is not None else "is not there"
                elif use.given is not None and of.names[use.name] is not None:
                    each = [disagrees(takes, use.given) for takes in of.names[use.name] or ()]
                    said = each[0] if each and all(each) else ""
                if said:
                    out.append(Finding(script, use.line, f"{PurePosixPath(use.module).stem}.{use.name} {said}"))
        return out


def moved(before: Read | None, after: Read | None) -> set[str]:
    """The names of a module a change took away or gave other parameters."""
    was = before.names if before is not None else {}
    now = after.names if after is not None else {}
    return {name for name, takes in was.items() if name not in now or now[name] != takes}


def of_range(base, head, changed: Iterable[str]) -> list[Finding]:
    """What the change of `changed` from the tree `base` to `head` made wrong."""
    was, now = Scripts(base), Scripts(head)
    # Taken once: it may be an iterator, which the first of the two passes over it would empty.
    changed = {p for p in changed if p.startswith(SCRIPTS) and p.endswith(".py")}
    scripts = changed & set(now.paths)
    for path in sorted(changed & set(was.paths)):
        names, stem = moved(was.read(path), now.read(path) if path in scripts else None), PurePosixPath(path).stem
        if not names:
            continue
        for script in now.paths:
            text = "" if script in scripts else now.tree.text(script) or ""
            if stem in text and any(name in text for name in names):
                scripts.add(script)
    found = now.findings(sorted(scripts))
    if not found:
        return []
    # A line moves with what is written above it: what was said of the script before the change is not the change's.
    old = {(f.script, f.said) for f in was.findings(sorted({f.script for f in found} & set(was.paths)))}
    return [f for f in found if (f.script, f.said) not in old]


def say(found: list[Finding], judged: str) -> int:
    for f in found:
        print(f"sibling-calls: {f.script}:{f.line}: {f.said}", file=sys.stderr)
    if found:
        print(f"sibling-calls: FAIL -- {len(found)} thing(s) {judged} ask(s) of a module of scripts/lib that it does not give",
              file=sys.stderr)
        return 1
    print(f"sibling-calls: OK, {judged}")
    return 0


def range_findings(root: Path, base: str, head: str) -> list[Finding]:
    """What the scripts under `root` that `base`..`head` changed, and those that call them, ask in vain."""
    changed = git(root, "diff-tree", "-r", "-z", "--no-renames", "--name-only", base, head, "--", SCRIPTS).decode()
    return of_range(GitTree(root, base), GitTree(root, head), filter(None, changed.split("\0")))


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    try:
        if argv == ["--check"]:
            scripts = Scripts(GitTree(ROOT, "HEAD"))
            return say(scripts.findings(scripts.paths), f"{len(scripts.paths)} scripts of HEAD")
        if len(argv) == 2 and argv[0] == "--range" and ".." in argv[1]:
            base, _, head = argv[1].partition("..")
            return say(range_findings(ROOT, base, head), argv[1])
    except GitError as err:
        print(f"sibling-calls: {err}", file=sys.stderr)
        return 2
    print("usage: sibling_call_gate.py --range A..B | --check | --selftest", file=sys.stderr)
    return 2


# -- selftest -----------------------------------------------------------------------------------------

_LENDER = '''
import contextlib
import functools
from dataclasses import dataclass, field
from typing import NamedTuple

LIMIT = 3


def plain(root, base, commit):
    pass


def loose(root, *more, by=None, **named):
    pass


def by_name(root, *, deep, wide=1):
    pass


def first(root, /, at=0):
    pass


@contextlib.contextmanager
def held(path):
    yield path


@functools.wraps(plain)
def wrapped(a):
    pass


class Row(NamedTuple):
    name: str
    size: int = 0


@dataclass(frozen=True)
class Gate:
    name: str
    reads: tuple = field(default_factory=tuple)


class Box:
    def __init__(self, width):
        self.width = width


class Late(Box):
    pass


if LIMIT:
    def either(a):
        pass
else:
    def either(a, b):
        pass


def opens():
    global MADE
    MADE = 1
'''


def selftest() -> int:
    cases = 0

    def expect(what: str, ok: bool, got: object = None) -> None:
        nonlocal cases
        cases += 1
        if not ok:
            raise AssertionError(f"sibling_call_gate selftest: {what}: {got!r}")

    lender, borrower = f"{LIB}/lender.py", f"{LIB}/borrower.py"

    def said(body: str, lent: str = _LENDER, head: str = "import lender\n", more: dict[str, str] | None = None) -> list[str]:
        scripts = Scripts(MemoryTree({lender: lent, borrower: head + body, **(more or {})}))
        return [f.said for f in scripts.findings([borrower])]

    # Red if a call the function refuses passes, or if one it takes is refused.
    for call, want in (("plain(1, 2, 3)", ""), ("plain(1, 2)", "is not given commit"), ("plain(1)", "is not given base, commit"),
                       ("plain(1, 2, 3, 4)", "is given 4 arguments by position and takes 3"), ("plain(1, 2, commit=3)", ""),
                       ("plain(1, 2, 3, commit=3)", "is given commit twice"), ("plain(1, 2, 3, made={})", "takes no made"),
                       ("plain(*x)", ""), ("plain(1, **x)", ""), ("loose()", "is not given root"), ("loose(1, 2, 3, by=1, z=2)", ""),
                       ("by_name(1)", "is not given deep"), ("by_name(1, 2, deep=1)", "is given 2 arguments by position and takes 1"),
                       ("by_name(1, deep=1)", ""), ("first(1, at=2)", ""), ("first(root=1)", "takes no root"),
                       ("held()", "is not given path"), ("wrapped(1, 2, 3)", ""), ("Row()", "is not given name"), ("Row('a', 1)", ""),
                       ("Row('a', 1, 2)", "is given 3 arguments by position and takes 2"), ("Gate()", "is not given name"),
                       ("Gate('a')", ""), ("Gate('a', ())", ""), ("Box()", "is not given width"), ("Box(1)", ""), ("Late()", ""),
                       ("either(1)", ""), ("either(1, 2)", ""), ("either()", "is not given a"), ("gone()", "is not there"),
                       ("MADE", ""), ("LIMIT", ""), ("GONE", "is not there"), ("__doc__", "")):
        name = call.partition("(")[0]
        want_said = [f"lender.{name} {want}"] if want else []
        expect(f"lender.{call}: {want or 'nothing'}", said(f"lender.{call}\n") == want_said, said(f"lender.{call}\n"))
        if name not in ("gone", "GONE"):
            expect(f"{call}, imported by name: {want or 'nothing'}",
                   said(f"as_is.{call[len(name):]}\n".replace("as_is.", "as_is"), head=f"from lender import {name} as as_is\n") == want_said)
    expect("an import of a name that is not there is said", said("", head="from lender import gone\n") == ["lender.gone is not there"])
    expect("a module that may bind more is asked for no name", said("lender.gone()\n", _LENDER + "\nfrom os import *\n") == [])

    # Red if a name a scope binds itself is taken for the import, or if one it does not bind is not.
    wrong = "lender.plain(1)"
    for what, body, seen in (("a parameter", f"def f(lender):\n    {wrong}\n", False), ("a local", f"def f():\n    lender = 1\n    {wrong}\n", False),
                             ("a loop's", f"def f(x):\n    for lender in x:\n        {wrong}\n", False),
                             ("a comprehension's", f"[{wrong} for lender in ()]\n", False), ("a lambda's", f"g = lambda lender: {wrong}\n", False),
                             ("an outer function's", f"def f(lender):\n    def g():\n        {wrong}\n", False),
                             ("a name of another function", f"def g(lender):\n    pass\n\n\ndef f():\n    {wrong}\n", True),
                             ("a class's, in its method", f"class C:\n    lender = 1\n\n    def f(self):\n        {wrong}\n", True),
                             ("a class's, in its body", f"class C:\n    lender = 1\n    x = {wrong}\n", False),
                             ("an except's", f"try:\n    pass\nexcept OSError as lender:\n    {wrong}\n", False),
                             ("nested in a call", f"print([{wrong}])\n", True), ("in a default", f"def f(x={wrong}):\n    pass\n", True)):
        expect(f"{what}: {'the import' if seen else 'its own'}", bool(said(body)) == seen, said(body))
    expect("an import inside a function is that function's", said(f"def f():\n    import lender\n    {wrong}\n", head="") != []
           and said(f"def f():\n    import lender\n\n\ndef g(lender):\n    {wrong}\n", head="") == [])
    beside = Scripts(MemoryTree({lender: _LENDER, "scripts/tools/lender.py": "def plain(a):\n    pass\n",
                                 "scripts/tools/x.py": f"import lender\n{wrong}\n", "scripts/other/x.py": f"import lender\n{wrong}\n"}))
    expect("a module beside the script is the one it imports", [f.script for f in beside.findings(beside.paths)] == ["scripts/other/x.py"])
    expect("a script that does not parse is left to its own run", said("def f(:\n") == [])

    # What a landing changed. Red if a call in a script the landing did not change is passed over, which is how the one
    # that ended in a TypeError reached main; if every script is read for a change of a body; or if what was wrong
    # before is charged to it.
    third, fourth = f"{LIB}/third.py", f"{LIB}/fourth.py"
    was = {lender: _LENDER, borrower: "import lender\nlender.plain(1, 2, 3)\n", third: "import lender\nlender.first(1)\n",
           fourth: "import lender\nlender.gone()\n"}

    def changed_to(now: dict[str, str | None], more: dict[str, str] | None = None) -> list[tuple[str, str]]:
        old = {**was, **(more or {})}
        new = {k: v for k, v in {**old, **now}.items() if v is not None}
        return [(f.script, f.said) for f in of_range(MemoryTree(old), MemoryTree(new), iter(now))]

    wider = _LENDER.replace("def plain(root, base, commit):", "def plain(root, base, commit, made):")
    expect("a parameter added is missed by the caller the landing left alone",
           changed_to({lender: wider}) == [(borrower, "lender.plain is not given made")], changed_to({lender: wider}))
    expect("and is not when the landing changes the caller too", changed_to({lender: wider, borrower: "import lender\nlender.plain(1, 2, 3, {})\n"}) == [])
    expect("a default is no parameter to give", changed_to({lender: _LENDER.replace("base, commit):", "base, commit, made=None):")}) == [])
    expect("a definition taken away is missed", changed_to({lender: _LENDER.replace("def first(", "def last(")})
           == [(third, "lender.first is not there")])
    expect("a field added is missed by who makes the row", changed_to({lender: _LENDER.replace("    size: int = 0", "    size: int")},
                                                                      {third: "import lender\nlender.Row('a')\n"})
           == [(third, "lender.Row is not given size")])
    expect("a module taken away leaves its importers to the gate of imports", changed_to({lender: None}) == [])
    expect("a body that changed asks for nothing", changed_to({lender: _LENDER.replace("LIMIT = 3", "LIMIT = 4")}) == [])
    expect("a changed script is judged by all it asks", changed_to({borrower: "import lender\nlender.plain(1)\n"})
           == [(borrower, "lender.plain is not given base, commit")])
    expect("what was wrong before the change is not its own", changed_to({fourth: "import lender\n\nlender.gone()\n"}) == [])
    scripts_read: list[str] = []
    text_of = Scripts.read

    def counted(self: Scripts, script: str, uses: bool = False) -> Read | None:
        scripts_read.append(script)
        return text_of(self, script, uses)

    Scripts.read = counted  # type: ignore[method-assign]
    try:
        changed_to({lender: wider})
    finally:
        Scripts.read = text_of  # type: ignore[method-assign]
    expect("a script that names nothing that moved is not read", not {third, fourth} & set(scripts_read), scripts_read)

    print(f"sibling_call_gate selftest: {cases} cases pass")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
