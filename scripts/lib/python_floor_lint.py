#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y606 (no register item) — reject a gate script the HOSTED runner's python cannot run.

## The defect this closes

`dissect_feature_census.py` landed at R311y605 with `import tomllib`, which is
stdlib only from Python 3.11. The hosted lanes run `ubuntu-22.04`, whose
python3 is 3.10. Layer C0 therefore died in `import` on the first hosted run
after the gate landed, took the 29 steps behind it down with it (C1, C2, the
whole E family, Layer D, Layer L), and stayed GREEN on the 3.12 workstation
that wrote it -- which is where the round's own verification ran.

A workstation's python is newer than the floor, so whatever this lint asks of
the interpreter it runs on, it asks of the wrong one. Its verdict is therefore
the floor's own, the same on every interpreter: what the floor's grammar takes,
and what the floor's stdlib holds as the floor itself listed it.

## What the gate asserts

Every python source the CI lanes execute must PARSE and find its names on the
oldest python any workflow runner provides. Two independent arms:

1. **Grammar** -- `ast.parse(..., feature_version=FLOOR)`, which rejects
   `except*` (3.11), PEP 695 type parameters and `type` aliases (3.12) against
   a 3.10 floor while accepting `match` (3.10). CPython calls that parameter a
   best effort, and what it lets by is asked here (`newer_grammar`): an
   expression of an f-string that only PEP 701 (3.12) reads, and a starred
   subscript or a starred `*args` annotation (PEP 646, 3.11). The one form known
   to pass is an asynchronous comprehension inside another (3.11).

2. **Stdlib names** -- `NAMES` (scripts/lib/python_floor_names.txt), the
   modules of the floor's stdlib and the public names of each, written by a
   python of that version (`--write-names`). A script that imports a module, takes
   a name from one, or reads an attribute of one that the table does not hold is
   a finding. A run on a python of the floor's version, which the hosted lane
   is, holds the table to that python, so it is wrong nowhere unseen.

## Why the floor is derived, not written down

A hardcoded `(3, 10)` is a second copy of a fact whose original lives in
`runs-on:`. Bump the image to `ubuntu-24.04` and the constant is silently
pessimistic; the reverse direction is silently WRONG. So the floor is read out
of the workflows: every runner image named anywhere in `.github/workflows/`
(literal `runs-on:` plus matrix `os:` arrays) is looked up in `RUNNER_PYTHON`,
and the floor is the minimum. An image this table does not know is a FAIL that
demands its python3 be recorded -- the gate must not guess an interpreter. The
names table says which python wrote it, and one of another version than the
floor is a FAIL that says how to write it again.

Taking the minimum over ALL images, rather than only over the jobs that
actually run python, is deliberate: telling those two sets apart needs a YAML
parse, and `python3-yaml` is installed by a LATER step than this one. The
minimum is conservative in the safe direction -- an image that runs no python
can only make the floor stricter, never blind -- and the cost of that
conservatism is a comment, not a silent gap.

## What it deliberately does NOT check

- **Third-party imports.** A gate script that needs `yaml` has a provisioning
  question, not a version question, and the lanes answer it with an install
  step: `NOT_STDLIB` names those modules, so an import neither the floor nor the
  tree nor that list holds is a finding and not a guess.
- **What a value holds at run time.** A method a class gained, a keyword a
  function gained, and a program kept in a string pass here. The backstop for
  those stays the hosted lane.

    python3 scripts/lib/python_floor_lint.py [--check]
    python3 scripts/lib/python_floor_lint.py --selftest
    python3.10 scripts/lib/python_floor_lint.py --write-names

Exit codes: 0 no finding; 1 a finding, or a floor or a table that cannot be read; 2 usage.
"""

from __future__ import annotations

import argparse
import ast
import contextlib
import importlib
import io
import pkgutil
import re
import sys
import token
import tokenize
import types
import warnings
from collections.abc import Iterator
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github" / "workflows"
#: The floor's stdlib as the floor lists it (module docstring, arm 2).
NAMES = Path(__file__).resolve().with_name("python_floor_names.txt")

# Python source the CI lanes execute. `scripts/**` is the whole surface today;
# the glob is recursive so a new subdirectory is in scope the day it lands.
SCAN_ROOTS = (ROOT / "scripts",)

# The default `python3` each GitHub-hosted runner image ships, from the image
# manifests (actions/runner-images). Recorded rather than probed because the
# gate has to know the answer for images it is not currently running on.
RUNNER_PYTHON: dict[str, tuple[int, int]] = {
    "ubuntu-22.04": (3, 10),
    "ubuntu-24.04": (3, 12),
    "macos-latest": (3, 13),
    "windows-latest": (3, 13),
}

#: Modules a lane installs: whether one is there is no question of the python's version.
NOT_STDLIB = frozenset({"yaml"})
#: Names the floor has on another platform than the one the table was written on.
OTHER_PLATFORM = frozenset({
    "ctypes.WinDLL", "signal.CTRL_BREAK_EVENT", "socket.SO_EXCLUSIVEADDRUSE", "subprocess.CREATE_NEW_PROCESS_GROUP",
})
#: Modules the table leaves out: importing one opens a window, a browser or prints a poem, or gives
#: another's module (`distutils`, which an installed setuptools puts its own in the place of).
UNLISTED = frozenset({"antigravity", "distutils", "idlelib", "lib2to3", "pydoc_data", "test", "this", "tkinter",
                      "turtle", "turtledemo"})
#: Names a python of the floor's version may list and the runner image's does not: a later patch
#: added them, or its C library was older (the STREAMS requests, which glibc 2.30 took out).
NOT_THE_RUNNERS = re.compile(r"(?:genericpath|ntpath|os\.path|posixpath)\.ALLOW_MISSING|tarfile\.LinkFallbackError"
                             r"|fcntl\.I_\w+")
#: The table's line of every top-level module of the floor's stdlib, whatever the platform.
STDLIB_LINE = "(stdlib)"

Names = dict[str, frozenset[str]]

RUNS_ON = re.compile(r"^\s*runs-on:\s*(?P<image>[A-Za-z0-9._-]+)\s*$")
MATRIX_OS = re.compile(r"^\s*os:\s*\[(?P<images>[^\]]*)\]\s*$")


def runner_images() -> tuple[set[str], list[str]]:
    """Every runner image the workflows name, plus any name not in the table."""
    images: set[str] = set()
    for wf in sorted(WORKFLOWS.glob("*.yml")) + sorted(WORKFLOWS.glob("*.yaml")):
        for line in wf.read_text(encoding="utf-8").splitlines():
            m = RUNS_ON.match(line)
            if m:
                images.add(m.group("image"))
                continue
            m = MATRIX_OS.match(line)
            if m:
                for name in m.group("images").split(","):
                    name = name.strip().strip("'\"")
                    if name:
                        images.add(name)
    unknown = sorted(i for i in images if i not in RUNNER_PYTHON)
    return images, unknown


def _said(version: tuple[int, int]) -> str:
    return f"{version[0]}.{version[1]}"


# --- the grammar ----------------------------------------------------------------------------------


def _fstring_findings(src: str) -> Iterator[tuple[int, str]]:
    """Each place of `src` where an expression of an f-string holds what only PEP 701 reads: a
    backslash, a comment, the f-string's own quote, or a line's end in an f-string of one line. A
    python before 3.12 has no such token and refuses the text itself."""
    start, middle, end = (getattr(token, f"FSTRING_{part}", None) for part in ("START", "MIDDLE", "END"))
    if start is None:
        return
    quotes: list[str] = []
    row = 0
    for tok in tokenize.generate_tokens(io.StringIO(src).readline):
        # A nested f-string's own text is part of the outer one's expression; the outermost's is not.
        around = quotes[:-1] if tok.type in (middle, end) else quotes
        if around:
            if "\\" in tok.string or (tok.start[0] > row and row):
                yield tok.start[0], "f-string expression part cannot include a backslash"
            elif tok.type == token.COMMENT:
                yield tok.start[0], "f-string expression part cannot include '#'"
            elif any(quote in tok.string for quote in around):
                yield tok.start[0], "f-string expression part cannot include the f-string's quote"
            elif tok.type in (token.NL, token.NEWLINE) and any(len(quote) == 1 for quote in around):
                yield tok.start[0], "f-string of one line cannot go on to the next"
        if tok.type == start:
            quotes.append(tok.string.lstrip("rRfFbBuU"))
        elif tok.type == end:
            quotes.pop()
        # A line that goes on after no NL token was joined by a backslash.
        row = tok.end[0] + (tok.type in (token.NL, token.NEWLINE)) if quotes else 0


def newer_grammar(src: str, tree: ast.AST, floor: tuple[int, int]) -> list[tuple[int, str]]:
    """What of `src` a python of `floor` does not parse and `ast.parse` with that feature version does."""
    out: list[tuple[int, str]] = []
    if floor < (3, 12):
        # One finding a line: the tokens after a bad one are read as the newer grammar reads them.
        out.extend({line: (line, why) for line, why in reversed(list(_fstring_findings(src)))}.values())
    if floor < (3, 11):
        lines = src.splitlines()
        for node in ast.walk(tree):
            if isinstance(node, ast.arg) and isinstance(node.annotation, ast.Starred):
                out.append((node.lineno, "a starred annotation is new in 3.11"))
            elif isinstance(node, ast.Subscript) and isinstance(node.slice, ast.Tuple) \
                    and any(isinstance(e, ast.Starred) for e in node.slice.elts):
                # The parenthesized tuple is an older form: the same tree, one character on.
                line = lines[node.slice.lineno - 1].encode("utf-8")
                if line[node.slice.col_offset:node.slice.col_offset + 1] != b"(":
                    out.append((node.lineno, "a starred subscript is new in 3.11"))
    return out


# --- the names ------------------------------------------------------------------------------------


def _listed() -> Names:
    """The stdlib of the python that runs this: each module it imports, with its public names. A
    module is no name of another: one imported for itself is none of its, and a package has a
    module of its own as a name only once something imported that (`newer_names` asks its line)."""
    out: Names = {STDLIB_LINE: frozenset(sys.stdlib_module_names)}

    def add(name: str) -> None:
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                module = importlib.import_module(name)
        except Exception:  # noqa: BLE001 -- another platform's module fails as it likes
            return
        out[name] = frozenset(
            n for n in dir(module) if not n.startswith("_") and n.isidentifier()
            and (name == "os" or not isinstance(getattr(module, n, None), types.ModuleType))
            and not NOT_THE_RUNNERS.fullmatch(f"{name}.{n}"))
        if name == "os":
            add("os.path")  # a module, though `os` is no package
        for inner in pkgutil.iter_modules(getattr(module, "__path__", ())):
            if not inner.name.startswith("_") and inner.name not in ("test", "tests"):
                add(f"{name}.{inner.name}")

    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        for name in sorted(sys.stdlib_module_names):
            if not name.startswith("_") and name not in UNLISTED:
                add(name)
    return out


def written(names: Names, version: tuple[int, int]) -> str:
    """The table's text."""
    return ("# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial\n"
            "# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael\n"
            f"# The stdlib of python {_said(version)}, each module with its public names, as that python lists it:\n"
            f"# python{_said(version)} scripts/lib/python_floor_lint.py --write-names\n"
            + "".join(f"{name}: {' '.join(sorted(held))}".rstrip() + "\n" for name, held in sorted(names.items())))


def read_names(text: str) -> tuple[tuple[int, int], Names]:
    """The version a table was written by, and its names. ValueError where it is no table."""
    version = re.search(r"^# The stdlib of python (\d+)\.(\d+),", text, re.M)
    if version is None:
        raise ValueError("it does not say which python wrote it")
    names: Names = {}
    for line in text.splitlines():
        if line and not line.startswith("#"):
            name, colon, held = line.partition(":")
            if not colon:
                raise ValueError(f"a line with no module: {line[:40]!r}")
            names[name] = frozenset(held.split())
    if STDLIB_LINE not in names:
        raise ValueError(f"no line {STDLIB_LINE}")
    return (int(version[1]), int(version[2])), names


def table_findings(names: Names, here: Names) -> list[str]:
    """Where the table names what the python of its version that runs this does not have. A module that
    python has not (its build left it out) is not judged, nor a name a later patch of it added."""
    return [f"  {NAMES.name}: {module} has no {', '.join(sorted(held - here[module]))} here"
            for module, held in sorted(names.items()) if module in here and held - here[module]]


def _bound(tree: ast.AST) -> set[str]:
    """The names a source binds other than by an import: one bound so may be no module where it is read."""
    out: set[str] = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Name) and not isinstance(node.ctx, ast.Load):
            out.add(node.id)
        elif isinstance(node, ast.arg):
            out.add(node.arg)
        elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            out.add(node.name)
        elif isinstance(node, ast.ExceptHandler) and node.name:
            out.add(node.name)
    return out


def newer_names(tree: ast.AST, names: Names, ours: frozenset[str]) -> list[tuple[int, str]]:
    """What a source asks of the stdlib that the floor's, `names`, does not hold; `ours` are the
    modules of the tree."""
    out: list[tuple[int, str]] = []
    modules: dict[str, str] = {}
    stdlib = names[STDLIB_LINE]

    def held(name: str, line: int) -> bool:
        """Whether `name` is a module of the floor whose names are listed; a finding where it is none."""
        top = name.split(".", 1)[0]
        if top in ours or top in NOT_STDLIB or top == "__future__":
            return False
        if top not in stdlib:
            out.append((line, f"imports {name!r}, which is no module of its stdlib"))
            return False
        if name not in names and top in names:
            out.append((line, f"imports {name!r}, which its {top!r} does not have"))
        return name in names

    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for alias in node.names:
                if held(alias.name, node.lineno):
                    modules[alias.asname or alias.name.split(".", 1)[0]] = (
                        alias.name if alias.asname else alias.name.split(".", 1)[0])
        elif isinstance(node, ast.ImportFrom) and node.level == 0 and node.module and held(node.module, node.lineno):
            for alias in node.names:
                inner = f"{node.module}.{alias.name}"
                if inner in names:
                    modules[alias.asname or alias.name] = inner
                elif not alias.name.startswith(("_", "*")) and alias.name not in names[node.module]:
                    out.append((node.lineno, f"takes {alias.name!r} from {node.module!r}, which does not have it"))
    for name in _bound(tree):
        modules.pop(name, None)
    for node in ast.walk(tree):
        if not isinstance(node, ast.Attribute):
            continue
        chain: list[str] = []
        at: ast.expr = node
        while isinstance(at, ast.Attribute):
            chain.append(at.attr)
            at = at.value
        module = modules.get(at.id) if isinstance(at, ast.Name) else None
        # The chain's own last attribute alone: each shorter one is a node of its own.
        for name in reversed(chain[1:]):
            module = f"{module}.{name}" if f"{module}.{name}" in names else None
            if module is None:
                break
        if module and not chain[0].startswith("_") and chain[0] not in names[module] \
                and not {f"{module}.{chain[0]}"} & (OTHER_PLATFORM | names.keys()):
            out.append((node.lineno, f"reads {module}.{chain[0]}, which its {module!r} does not have"))
    return out


def source_findings(src: str, floor: tuple[int, int], names: Names, ours: frozenset[str]) -> list[tuple[int, str]]:
    """What a python of `floor` cannot run of a script's text, by line."""
    try:
        tree = ast.parse(src, feature_version=floor)
    except SyntaxError as err:
        return [(err.lineno or 0, f"does not parse: {err.msg}")]
    return sorted([(line, f"does not parse: {why}") for line, why in newer_grammar(src, tree, floor)]
                  + newer_names(tree, names, ours))


# --- the gate -------------------------------------------------------------------------------------


def check() -> int:
    images, unknown = runner_images()
    if not images:
        print(f"python-floor lint: found NO runner image in {WORKFLOWS} -- the read is broken, not the workflows",
              file=sys.stderr)
        return 1
    if unknown:
        print("python-floor lint: unrecognised runner image(s): " + ", ".join(unknown), file=sys.stderr)
        print("\nLayer C0 FAIL: the floor cannot be derived, and this gate must not guess an\ninterpreter. Record "
              "each image's default python3 in RUNNER_PYTHON.\n", file=sys.stderr)
        return 1
    floor = min(RUNNER_PYTHON[i] for i in images)
    try:
        by, names = read_names(NAMES.read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        print(f"python-floor lint: {NAMES.name} cannot be read: {err}", file=sys.stderr)
        return 1
    if by != floor:
        print(f"python-floor lint: {NAMES.name} is of python {_said(by)} and the floor is {_said(floor)}: write it "
              f"again with python{_said(floor)} scripts/lib/python_floor_lint.py --write-names", file=sys.stderr)
        return 1
    findings = table_findings(names, _listed()) if sys.version_info[:2] == floor else []

    sources = sorted({p for root in SCAN_ROOTS for p in root.rglob("*.py")}, key=lambda p: p.as_posix())
    if not sources:
        # A version that scanned nothing would exit 0 forever and read as
        # coverage, so an empty scope is a failure.
        print(f"python-floor lint: found NO python source under {SCAN_ROOTS} -- the scan is broken, not the tree",
              file=sys.stderr)
        return 1
    ours = frozenset(p.stem for p in sources) | frozenset(p.parent.name for p in sources)
    for path in sources:
        rel = path.relative_to(ROOT).as_posix()
        findings.extend(f"  {rel}:{line}: {why}"
                        for line, why in source_findings(path.read_text(encoding="utf-8"), floor, names, ours))

    print(f"python-floor lint: {len(sources)} script(s) read as python {_said(floor)} reads them (min of {len(images)} "
          f"runner image(s)), {len(findings)} finding(s)")
    if findings:
        print("\nLayer C0 FAIL: a script the CI lanes execute cannot run on the oldest python\nany runner provides, "
              "which fails HOSTED, in a step whose failure hides every step\nbehind it. Fix: use a construct the floor "
              "has, or ask a tool that already knows the\nanswer (`cargo metadata` for manifests, `json` for anything "
              "cargo emits).\n", file=sys.stderr)
        for finding in findings:
            print(finding, file=sys.stderr)
        return 1
    return 0


# --- the selftest ---------------------------------------------------------------------------------

#: Sources and whether a python 3.10 takes each, as python 3.10 answered; on it `selftest` asks again.
GRAMMAR_310 = (
    ('x = f"{a}"', True),
    ("x = f\"{b(r'\\d', a)}\"", False),
    ("x = f\"{f'\\n{a}'}\"", False),
    ("x = f\"{f'{a}'}\\n\"", True),
    ('x = f"{a:\\n}"', True),
    ('x = f"{a["b"]}"', False),
    ("x = f\"{a['b']}\"", True),
    ('x = f"""{a["b"]}"""', True),
    ('x = f"""{\na}\nb"""', True),
    ('x = f"""{\na # c\n}"""', False),
    ('x = f"{a + \\\nb}"', False),
    ('x = f"{\na}"', False),
    ("x = a[*b]", False),
    ("x = a['\u00e9', *b]", False),
    ("x = a[(*b,)]", True),
    ("x = a[b, 1]", True),
    ("def f(*a: *b): pass", False),
    ("def f(*a: b): pass", True),
    ("try:\n    pass\nexcept* E:\n    pass", False),
    ("type X = int", False),
    ("def f[T](x): pass", False),
    ("match x:\n    case 1:\n        pass", True),
)


def selftest() -> int:
    cases = 0

    def expect(what: str, ok: bool, got: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"python_floor_lint selftest: {what} FAILED {got}")
        cases += 1

    floor = (3, 10)
    names: Names = {STDLIB_LINE: frozenset({"os", "contextlib", "importlib", "ctypes", "_thread"}),
                    "os": frozenset({"stat", "path"}), "os.path": frozenset({"join"}),
                    "contextlib": frozenset({"suppress"}), "importlib": frozenset({"import_module", "util"}),
                    "importlib.util": frozenset({"find_spec"}), "ctypes": frozenset({"CDLL"})}

    def found(src: str) -> list[tuple[int, str]]:
        return source_findings(src, floor, names, frozenset({"git_tree"}))

    # Red if a form the running python takes and the floor does not is let by, or one the floor takes is refused.
    for src, takes in GRAMMAR_310:
        said = found(src)
        expect(f"{src!r} is {'taken' if takes else 'refused'}", (said == []) is takes, said)
        if sys.version_info[:2] == floor:
            try:
                compile(src, "<case>", "exec")
                here = True
            except SyntaxError:
                here = False
            expect(f"python 3.10 answers {src!r} as the case says", here is takes, here)
    expect("a finding of the grammar names its line", [line for line, _ in found('a = 1\nx = f"{c(\'\\n\')}"')] == [2])
    if sys.version_info >= (3, 12):
        expect("a floor that reads PEP 701 is held to none of it", source_findings(
            'x = f"{a["b"]}"', (3, 12), names, frozenset()) == [])

    # Red if a module, a name taken or an attribute the floor's stdlib does not hold passes.
    for src, why in (("import tomllib", "imports 'tomllib', which is no module"),
                     ("import importlib.newer", "imports 'importlib.newer', which its 'importlib'"),
                     ("from contextlib import chdir", "takes 'chdir' from 'contextlib'"),
                     ("import contextlib\nwith contextlib.chdir(a):\n    pass", "reads contextlib.chdir"),
                     ("import contextlib as c\nc.chdir", "reads contextlib.chdir"),
                     ("import os.path\nos.path.newer(a)", "reads os.path.newer"),
                     ("from importlib import util\nutil.newer", "reads importlib.util.newer"),
                     ("def f():\n    import contextlib\n    contextlib.chdir", "reads contextlib.chdir"),
                     ("import unknown_to_anyone", "imports 'unknown_to_anyone'")):
        said = found(src)
        expect(f"{src!r} is refused", len(said) == 1 and said[0][1].startswith(why), said)
    # CONTROL: what the floor holds, what is no question of its stdlib, and a name that may be no module.
    for src in ("import os\nos.stat(a).newer\nos.path.join(a)\nos._exit(0)", "from importlib import import_module as i\ni.newer",
                "import yaml\nyaml.newer", "import git_tree\ngit_tree.newer", "from . import newer", "from os import *",
                "from __future__ import annotations", "import ctypes\nctypes.WinDLL",
                "import _thread\n_thread.newer", "import contextlib\ndef f(contextlib):\n    contextlib.newer"):
        expect(f"{src!r} is let by", found(src) == [], found(src))

    # The table.
    text = written(names, floor)
    expect("a table reads back as it was written", read_names(text) == (floor, names), text)
    for broken in (text.replace("# The stdlib of python 3.10,", "#"), text.replace(STDLIB_LINE, "x"), text + "words alone\n"):
        try:
            read_names(broken)
        except ValueError:
            continue
        expect("a text that is no table is refused", False, broken)
    # Red if a name the floor's own python does not have stands in the table unsaid.
    expect("a python of the floor's version refuses a name it does not have", table_findings(
        names, {"os": frozenset({"stat"})}) == [f"  {NAMES.name}: os has no path here"])
    expect("CONTROL: a module it was built without and a name a patch of it added are none", table_findings(
        names, {"os": frozenset({"stat", "path", "later"})}) == [])
    here = _listed()
    expect("the running python lists its modules and names", "suppress" in here["contextlib"] and "os.path" in here
           and "importlib.util" in here and "abc" not in here["contextlib"], sorted(here)[:3])
    # Red if the table differs with what was imported before, a later patch, another C library or an
    # installed setuptools.
    expect("a listing holds no name that another python of its version may lack", "util" not in here["importlib"]
           and "distutils" not in here and "ALLOW_MISSING" not in here["os.path"]
           and not any(n.startswith("I_") for n in here.get("fcntl", ())), sorted(here["importlib"]))

    print(f"python-floor lint: selftest PASS ({cases} cases)")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="the gate, which no flag asks too")
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--write-names", action="store_true", help=f"write {NAMES.name} from this python's stdlib")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.write_names:
        NAMES.write_text(written(_listed(), sys.version_info[:2]), encoding="utf-8")
        return 0
    return check()


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
