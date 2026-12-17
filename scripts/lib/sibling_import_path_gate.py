#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a module of scripts/lib that imports another module of
scripts/lib puts its own directory on sys.path first, so it runs the same under `python3 -I`.

## The defect

`python3 script.py` puts the script's directory at sys.path[0]; `python3 -I script.py` does not
(isolated mode). A module of scripts/lib that imports a sibling (`import lane_decl`) without
putting its directory on sys.path first works when it is called the one way and dies with
ModuleNotFoundError when it is called the other, and both spellings are in the tree: the hooks call
their gates with `-I`, the lanes mostly without. So a gate's verdict depended on how it was
called, and a caller that switched to `-I` met the failure first.

## What is checked

The POPULATION is every tracked `scripts/lib/*.py`, read by `ast`; a SIBLING is a module of that
population. The LINE is the one statement

    sys.path.insert(0, str(Path(__file__).resolve().parent))

with `Path` spelt `Path` or `pathlib.Path`, as the module imports it. A line COVERS an import
when it comes before the import in a block that holds the import, directly or through the blocks
nested in it (a function, a class, an `if`, a `try`, a loop): it runs before the import on every
path that reaches the import. A finding is

- an import of a sibling (`import m`, `from m import x`) no line covers, named by file and line;
  when another statement that puts a path on sys.path covers it, the finding names that line, to be
  written as the one form;
- a module that does not parse;
- a population of no file: the gate lost its subject;
- a sparse checkout that holds a module and not one it imports (below).

## A sparse checkout

A hosted job that only reads the API checks out the few files it runs (`sparse-checkout: |` of a
workflow's checkout step). A module those files import, and the list does not name, is not on that
runner: the script dies with ModuleNotFoundError there and runs everywhere else. One import added
to every tool's entry ended the dispatch of the nights, the range's verdict and the readers of the
runs that way, in each run, with no gate red before it landed. So each `scripts/lib/*.py` a sparse
list names is held to it: each sibling it imports as it is loaded or entered (a statement outside
every function, its `__main__` block's included), and what those import in turn, is in the list too,
by name or by a directory above it. A list in a form the gate does not read is a finding.

A module whose gate tools/wz-verify/PORTING.md marks `wired` is not read: the port is the gate,
and the script stays only for the modules that import it, which put the directory on sys.path
before they do.

## An action's inputs

An action of bx.toml (`[actions.<name>]`) runs on a tree of the paths its `inputs` name, on whichever
machine bx places it: a module of scripts/lib its `run` reaches, and the inputs do not name, is not
there. `size-ship` ran `size_image.py`, whose first lines import `pinned_cc`, with an inputs list that
left `pinned_cc.py` out while the three other images' lists named it, so the ship image could not be
measured on a fleet machine and every lane that asked it read nothing. So each action whose `run`
names a `scripts/lib/*.py` and that lists its inputs is held to them as a sparse checkout is: the
module its `run` names, every module its inputs name, and each sibling those import as they are
loaded or entered, and what those import in turn, is named by an input (a path, or a pattern that
covers it). An action with no `inputs` is not read.

## What this does not claim

- An import by a name held in a string (`importlib.import_module(name)`).
- That the module runs: only that its own directory is on sys.path before it imports from it.
- An import inside a function, or a data file, of a script a sparse checkout or an action runs:
  which of its functions a job's arguments reach is not read.

    python3 scripts/lib/sibling_import_path_gate.py --check       the checkout's tracked modules
    python3 scripts/lib/sibling_import_path_gate.py --check :     the index (the pre-commit hook)
    python3 scripts/lib/sibling_import_path_gate.py --selftest
"""

from __future__ import annotations

import ast
import fnmatch
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LIB = "scripts/lib/"
PORTING = "tools/wz-verify/PORTING.md"
GITHUB = ".github/"
BX = "bx.toml"
LINE = "sys.path.insert(0, str(Path(__file__).resolve().parent))"

#: A row of the PORTING.md work list: the module in the first cell, its status in the last.
_ROW = re.compile(r"^\| `([A-Za-z0-9_]+)` \|(?:.*\|)?\s*([a-z]+)\s*\|\s*$", re.M)


def in_population(path: str) -> bool:
    return path.startswith(LIB) and path.endswith(".py") and "/" not in path[len(LIB):]


def wired(porting: str | None) -> set[str]:
    """The modules whose gate PORTING.md marks wired."""
    if porting is None:
        return set()
    return {m.group(1) for m in _ROW.finditer(porting) if m.group(2) == "wired"}


def _is_sys_path(node: ast.expr) -> bool:
    return (isinstance(node, ast.Attribute) and node.attr == "path"
            and isinstance(node.value, ast.Name) and node.value.id == "sys")


def is_line(stmt: ast.stmt) -> bool:
    """True for the one statement that puts the module's own directory on sys.path."""
    if not (isinstance(stmt, ast.Expr) and isinstance(stmt.value, ast.Call)):
        return False
    call = stmt.value
    if not (isinstance(call.func, ast.Attribute) and call.func.attr == "insert" and _is_sys_path(call.func.value)):
        return False
    if call.keywords or len(call.args) != 2:
        return False
    first, second = call.args
    if not (isinstance(first, ast.Constant) and type(first.value) is int and first.value == 0):
        return False
    if not (isinstance(second, ast.Call) and isinstance(second.func, ast.Name) and second.func.id == "str"
            and len(second.args) == 1 and not second.keywords):
        return False
    parent = second.args[0]
    if not (isinstance(parent, ast.Attribute) and parent.attr == "parent" and isinstance(parent.value, ast.Call)):
        return False
    resolve = parent.value
    if resolve.args or resolve.keywords or not (
            isinstance(resolve.func, ast.Attribute) and resolve.func.attr == "resolve"
            and isinstance(resolve.func.value, ast.Call)):
        return False
    path = resolve.func.value
    if len(path.args) != 1 or path.keywords or not (
            isinstance(path.args[0], ast.Name) and path.args[0].id == "__file__"):
        return False
    func = path.func
    return ((isinstance(func, ast.Name) and func.id == "Path")
            or (isinstance(func, ast.Attribute) and func.attr == "Path"
                and isinstance(func.value, ast.Name) and func.value.id == "pathlib"))


def is_other_path_statement(stmt: ast.stmt) -> bool:
    """A statement that puts some path on sys.path, in a form that is not the line."""
    return (isinstance(stmt, ast.Expr) and isinstance(stmt.value, ast.Call)
            and isinstance(stmt.value.func, ast.Attribute) and stmt.value.func.attr in ("insert", "append")
            and _is_sys_path(stmt.value.func.value) and not is_line(stmt))


def _blocks(stmt: ast.stmt) -> list[list[ast.stmt]]:
    """The statement lists nested directly in a compound statement."""
    out: list[list[ast.stmt]] = []
    for _name, value in ast.iter_fields(stmt):
        if not isinstance(value, list):
            continue
        for item in value:
            if isinstance(item, ast.stmt):
                out.append(value)
                break
            if isinstance(item, (ast.excepthandler, ast.match_case)):
                out.extend(child.body for child in value)
                break
    return out


def _imported(stmt: ast.stmt, siblings: set[str]) -> list[str]:
    """The siblings an import statement names, in its order."""
    if isinstance(stmt, ast.Import):
        tops = [alias.name.split(".")[0] for alias in stmt.names]
    elif isinstance(stmt, ast.ImportFrom) and stmt.level == 0 and stmt.module:
        tops = [stmt.module.split(".")[0]]
    else:
        return []
    return [t for t in dict.fromkeys(tops) if t in siblings]


def file_findings(path: str, text: str, siblings: set[str]) -> list[str]:
    """The findings for one module; `siblings` excludes the module itself."""
    try:
        tree = ast.parse(text, filename=path)
    except SyntaxError as error:
        return [f"{path}:{error.lineno}: does not parse ({error.msg}); its imports cannot be read"]
    out: list[str] = []

    def walk(body: list[ast.stmt], covered: bool, other: int | None) -> None:
        for stmt in body:
            if is_line(stmt):
                covered = True
                continue
            if is_other_path_statement(stmt) and other is None:
                other = stmt.lineno
            names = _imported(stmt, siblings)
            if names and not covered:
                said = ", ".join(names)
                finding = (f"{path}:{stmt.lineno}: imports {said} from its own directory with no "
                           f"`{LINE}` before it, so the import fails under `python3 -I`, which "
                           f"leaves the script's directory off sys.path")
                if other is not None:
                    finding += f"; line {other} puts a path there in another form: write it as the line"
                out.append(finding)
            for block in _blocks(stmt):
                walk(block, covered, other)

    walk(tree.body, False, None)
    return out


def grade(files: dict[str, str], porting: str | None) -> list[str]:
    """The findings for the tracked files `files` (path to text) and the PORTING.md text."""
    population = {p: t for p, t in files.items() if in_population(p)}
    if not population:
        return ["the population is empty: no tracked scripts/lib/*.py the gate reads"]
    modules = {Path(p).stem for p in population}
    skip = wired(porting)
    out: list[str] = []
    for path, text in sorted(population.items()):
        stem = Path(path).stem
        if stem in skip:
            continue
        out.extend(file_findings(path, text, modules - {stem}))
    return out


def _is_main_block(stmt: ast.stmt) -> bool:
    """True for `if __name__ == "__main__":`, which runs only when the module is the program."""
    test = stmt.test if isinstance(stmt, ast.If) else None
    return (isinstance(test, ast.Compare) and isinstance(test.left, ast.Name) and test.left.id == "__name__"
            and len(test.comparators) == 1 and isinstance(test.comparators[0], ast.Constant)
            and test.comparators[0].value == "__main__")


def _entered(body: list[ast.stmt], as_main: bool = True) -> list[ast.stmt]:
    """The statements that run when a module is loaded or, `as_main`, run as the program: every one
    outside a function, those nested in a block or a class included, and its `__main__` block only
    when it is the program."""
    out: list[ast.stmt] = []
    for stmt in body:
        if not as_main and _is_main_block(stmt):
            continue
        out.append(stmt)
        if not isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef)):
            for block in _blocks(stmt):
                out.extend(_entered(block, as_main))
    return out


def entry_imports(text: str, siblings: set[str], as_main: bool = True) -> set[str]:
    """The siblings a module imports as it is loaded or, `as_main`, run; none of one that does not
    parse, which `file_findings` names."""
    try:
        tree = ast.parse(text)
    except SyntaxError:
        return set()
    return {name for stmt in _entered(tree.body, as_main) for name in _imported(stmt, siblings)}


#: The key of a checkout step that names what it checks out, and its value.
_SPARSE = re.compile(r"^(\s*)sparse-checkout:(.*)$")


def sparse_lists(text: str) -> list[tuple[int, list[str] | None]]:
    """(line, paths) of each sparse checkout of a workflow: a literal block's lines, or the one path
    on the key's own line; None for a value in another form."""
    out: list[tuple[int, list[str] | None]] = []
    lines = text.splitlines()
    for at, line in enumerate(lines):
        key = _SPARSE.match(line)
        if key is None:
            continue
        value = key.group(2).split(" #")[0].strip()
        if value in ("|", "|-", "|+"):
            paths: list[str] = []
            for below in lines[at + 1:]:
                if not below.strip():
                    continue
                if len(below) - len(below.lstrip()) <= len(key.group(1)):
                    break
                paths.append(below.strip())
            out.append((at + 1, paths))
        elif re.fullmatch(r"[A-Za-z0-9_./-]+", value):
            out.append((at + 1, [value]))
        else:
            out.append((at + 1, None))
    return out


def _held(path: str, paths: list[str]) -> bool:
    """True when a sparse list names `path` or a directory above it."""
    return any(path == p.strip("/") or path.startswith(p.strip("/") + "/") for p in paths)


def sparse_findings(workflows: dict[str, str], files: dict[str, str]) -> list[str]:
    """The findings for the sparse checkouts of `workflows` (path to text), over the modules `files`."""
    modules = {Path(p).stem: p for p in files if in_population(p)}
    names = set(modules)
    out: list[str] = []
    for where, text in sorted(workflows.items()):
        for line, paths in sparse_lists(text):
            if paths is None:
                out.append(f"{where}:{line}: a sparse-checkout in a form this gate does not read; write a `|` "
                           f"block of paths, or one path")
                continue
            held = {stem for stem, path in modules.items() if _held(path, paths)}
            # What the job runs is what the list names; a module reached twice is named once, by the
            # first that imports it.
            todo = sorted(held)
            seen = set(held)
            while todo:
                stem = todo.pop(0)
                for name in sorted(entry_imports(files[modules[stem]], names - {stem}) - seen):
                    seen.add(name)
                    todo.append(name)
                    out.append(f"{where}:{line}: the sparse checkout leaves out {modules[name]}, which "
                               f"{modules[stem]} imports as it starts: the job ends there with "
                               f"ModuleNotFoundError")
    return out


#: A table header of bx.toml, and the action's name when it is one of `[actions.<name>]`.
_HEADER = re.compile(r"^\[+([^\]]*)\]+\s*(?:#.*)?$")
_ACTION = re.compile(r"actions\.([A-Za-z0-9_-]+)")
_RUN = re.compile(r'^run\s*=\s*"(.*)"\s*(?:#.*)?$')
_INPUTS = re.compile(r"^inputs\s*=\s*\[(.*)$")
_STRING = re.compile(r'"([^"]*)"')
_MODULE = re.compile(r"(?<![A-Za-z0-9_./-])(scripts/lib/[A-Za-z0-9_]+\.py)(?![A-Za-z0-9_./-])")


def bx_actions(text: str) -> list[tuple[str, int, str, list[str] | None]]:
    """(name, line, run, inputs) of each `[actions.<name>]` of bx.toml's text: its `run` as written
    on its one line, and its `inputs`, an array of strings on one line or several; None where it
    lists none."""
    out: list[tuple[str, int, str, list[str] | None]] = []
    current: list | None = None
    lines = text.splitlines()
    at = 0
    while at < len(lines):
        line = lines[at].strip()
        at += 1
        header = _HEADER.match(line)
        if header:
            action = _ACTION.fullmatch(header.group(1).strip())
            current = [action.group(1), at, "", None] if action else None
            if current is not None:
                out.append(current)  # type: ignore[arg-type]
            continue
        if current is None:
            continue
        run = _RUN.match(line)
        if run:
            current[2] = run.group(1)
            continue
        inputs = _INPUTS.match(line)
        if inputs:
            rest = inputs.group(1)
            while "]" not in rest.split("#")[0] and at < len(lines):
                rest += " " + lines[at].strip()
                at += 1
            current[3] = _STRING.findall(rest.split("]")[0])
    return [(name, line, run, inputs) for name, line, run, inputs in out]


def _covered(path: str, inputs: list[str]) -> bool:
    """True when an input names `path`, as a path, a directory above it or a pattern."""
    for entry in inputs:
        if entry.endswith("/**") and path.startswith(entry[:-2]):
            return True
        if path == entry.rstrip("/") or path.startswith(entry.rstrip("/") + "/") or fnmatch.fnmatchcase(path, entry):
            return True
    return False


def action_findings(bx_text: str | None, files: dict[str, str]) -> list[str]:
    """The findings for the actions of bx.toml's text, over the modules `files`."""
    if bx_text is None:
        return []
    modules = {Path(p).stem: p for p in files if in_population(p)}
    names = set(modules)
    out: list[str] = []
    for name, line, run, inputs in bx_actions(bx_text):
        ran = [Path(m).stem for m in _MODULE.findall(run) if Path(m).stem in modules]
        if inputs is None or not ran:
            continue
        where = f"{BX}:{line}: [actions.{name}]"
        for stem in ran:
            if not _covered(modules[stem], inputs):
                out.append(f"{where}: its inputs leave out {modules[stem]}, which its run names")
        # The module the run names runs as the program; every other is imported, so its `__main__`
        # block does not run.
        held = {stem for stem, path in modules.items() if _covered(path, inputs)}
        todo = sorted(set(ran) | held)
        seen = set(todo)
        while todo:
            stem = todo.pop(0)
            for imported in sorted(entry_imports(files[modules[stem]], names - {stem}, stem in ran) - seen):
                seen.add(imported)
                todo.append(imported)
                if not _covered(modules[imported], inputs):
                    out.append(f"{where}: its inputs leave out {modules[imported]}, which {modules[stem]} "
                               f"imports as it starts: the action ends there with ModuleNotFoundError")
    return out


def _git(*args: str, data: bytes | None = None) -> bytes:
    return subprocess.run(["git", "-C", str(ROOT), *args], input=data, check=True, capture_output=True).stdout


def is_workflow(path: str) -> bool:
    return path.startswith(GITHUB) and path.endswith((".yml", ".yaml"))


#: The modules, the workflows, the PORTING.md text and bx.toml's a check reads.
Tree = tuple[dict[str, str], dict[str, str], "str | None", "str | None"]


def _checkout() -> Tree:
    texts: dict[str, str] = {}
    for raw in _git("ls-files", "-z", "--", LIB, GITHUB).split(b"\0"):
        path = raw.decode()
        if not (in_population(path) or is_workflow(path)):
            continue
        try:
            texts[path] = (ROOT / path).read_text(encoding="utf-8")
        except FileNotFoundError:
            continue
    porting = ROOT / PORTING
    bx = ROOT / BX
    return _split(texts, porting.read_text(encoding="utf-8") if porting.is_file() else None,
                  bx.read_text(encoding="utf-8") if bx.is_file() else None)


def _split(texts: dict[str, str], porting: str | None, bx: str | None) -> Tree:
    return ({p: t for p, t in texts.items() if in_population(p)},
            {p: t for p, t in texts.items() if is_workflow(p)}, porting, bx)


def _index() -> Tree:
    """The staged blobs of the modules, the workflows and PORTING.md, read through one cat-file."""
    wanted: list[tuple[str, str]] = []
    for raw in _git("ls-files", "-s", "-z", "--", LIB, GITHUB, PORTING, BX).split(b"\0"):
        if not raw:
            continue
        meta, path = raw.decode().split("\t", 1)
        if in_population(path) or is_workflow(path) or path in (PORTING, BX):
            wanted.append((path, meta.split()[1]))
    blob = _git("cat-file", "--batch", data="".join(f"{sha}\n" for _, sha in wanted).encode())
    texts: dict[str, str] = {}
    at = 0
    for path, _sha in wanted:
        head_end = blob.index(b"\n", at)
        size = int(blob[at:head_end].split()[2])
        texts[path] = blob[head_end + 1:head_end + 1 + size].decode("utf-8")
        at = head_end + 1 + size + 1
    porting = texts.pop(PORTING, None)
    bx = texts.pop(BX, None)
    return _split(texts, porting, bx)


def check(spec: str | None) -> int:
    files, workflows, porting, bx = _index() if spec == ":" else _checkout()
    findings = grade(files, porting) + sparse_findings(workflows, files) + action_findings(bx, files)
    if findings:
        for f in findings:
            print(f"  sibling-import-path: {f}", file=sys.stderr)
        print(f"  sibling-import-path FAIL: {len(findings)} finding(s)", file=sys.stderr)
        return 1
    where = "the index" if spec == ":" else "the checkout"
    print(f"  sibling-import-path OK: {len(files)} module(s) of {where} read; each import of a sibling "
          f"comes after the line that puts its directory on sys.path, and each of "
          f"{sum(len(sparse_lists(t)) for t in workflows.values())} sparse checkout(s) and each of "
          f"{sum(1 for a in bx_actions(bx or '') if a[3] is not None)} action input list(s) hold what its modules import")
    return 0


def selftest() -> int:
    head = "import sys\nfrom pathlib import Path\n\n"
    line = "sys.path.insert(0, str(Path(__file__).resolve().parent))\n"
    porting = ("| Script | Status |\n|---|---|\n| `wired_gate` | wired |\n"
               "| `runci_plan` |  | not |\n")
    base = {"scripts/lib/armed_oracle_census.py": "X = 1\n", "scripts/lib/lane_decl.py": "Y = 2\n",
            "scripts/lib/wired_gate.py": head + "import lane_decl\n"}
    plan = "scripts/lib/runci_plan.py"
    rows = [
        ("runci_plan's shape: siblings imported with no line", {plan: (
            "from __future__ import annotations\n\nimport argparse\nimport sys\nfrom pathlib import Path\n\n"
            "import armed_oracle_census as census\nimport lane_decl\n")},
         [f"{plan}:7: imports armed_oracle_census", f"{plan}:8: imports lane_decl"]),
        ("the line, then the siblings", {plan: head + line + "import armed_oracle_census  # noqa: E402\n"}, []),
        ("the line through pathlib", {plan: "import pathlib\nimport sys\n\n"
                                      "sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))\n"
                                      "from lane_decl import Y  # noqa: E402\n"}, []),
        ("the line after the import", {plan: head + "import lane_decl\n" + line}, [f"{plan}:4: imports lane_decl"]),
        ("another form", {plan: head + "HERE = Path(__file__).resolve().parent\nsys.path.insert(0, str(HERE))\n"
                          "import lane_decl\n"}, [f"{plan}:6: imports lane_decl", "line 5 puts a path there"]),
        ("the parent of the root's scripts/lib", {plan: head + 'ROOT = Path(__file__).resolve().parents[2]\n'
                                                  'sys.path.insert(0, str(ROOT / "scripts" / "lib"))\n'
                                                  "from armed_oracle_census import X\n"},
         [f"{plan}:6: imports armed_oracle_census"]),
        ("the line at the head of the function that imports", {plan: head + "def f():\n    " + line
                                                                + "    import lane_decl\n"}, []),
        ("the line in another function", {plan: head + "def g():\n    " + line + "\n\ndef f():\n"
                                          "    import lane_decl\n"}, [f"{plan}:9: imports lane_decl"]),
        ("a function above the line", {plan: head + "def f():\n    import lane_decl\n\n\n" + line},
         [f"{plan}:5: imports lane_decl"]),
        ("the line in a try, the import in it", {plan: head + "try:\n    " + line + "    import lane_decl\n"
                                                 "except ImportError:\n    pass\n"}, []),
        ("the line in a try, the import in its handler", {plan: head + "try:\n    " + line + "except OSError:\n"
                                                         "    import lane_decl\n"},
         [f"{plan}:7: imports lane_decl"]),
        ("the line in a module-level if covers its own block only", {plan: head + "if True:\n    " + line
                                                                     + "import lane_decl\n"},
         [f"{plan}:6: imports lane_decl"]),
        ("a standard module needs no line", {plan: head + "import json\nfrom collections import Counter\n"}, []),
        ("an import named in a string or a comment", {plan: head + "# import lane_decl\nX = 'import lane_decl'\n"}, []),
        ("a module of the same name below scripts/lib is no sibling",
         {plan: head + "import lane_decl\n", "scripts/lib/lane_decl.py": None, "scripts/lib/sub/lane_decl.py": "Z = 3\n"},
         []),
        ("sys.path.append is another form", {plan: head + "sys.path.append(str(Path(__file__).resolve().parent))\n"
                                             "import lane_decl\n"}, [f"{plan}:5: imports lane_decl", "line 4"]),
        ("a wired gate is not read", {}, []),
        ("a wired gate is read when PORTING.md is gone", {"porting": None}, ["scripts/lib/wired_gate.py:4: imports lane_decl"]),
        ("a module that does not parse", {plan: "def (:\n"}, [f"{plan}:1: does not parse"]),
    ]
    bad = 0
    for name, extra, needles in rows:
        files = dict(base)
        text = porting
        for key, value in extra.items():
            if key == "porting":
                text = value
            elif value is None:
                files.pop(key, None)
            else:
                files[key] = value
        findings = grade(files, text)
        ok = (not findings) if not needles else (
            len(findings) == len([n for n in needles if ":" in n]) and all(any(n in f for f in findings) for n in needles))
        print(f"  selftest {'ok  ' if ok else 'BAD '} {name}")
        if not ok:
            bad += 1
            for f in findings:
                print(f"      {f}", file=sys.stderr)
    findings = grade({"docs/a.md": "x\n", "scripts/lib/sub/a.py": "import b\n"}, porting)
    ok = findings == ["the population is empty: no tracked scripts/lib/*.py the gate reads"]
    print(f"  selftest {'ok  ' if ok else 'BAD '} an empty population")
    bad += 0 if ok else 1
    # A sparse checkout, over the shape that ended the night dispatch: each tool imports `held` in
    # its __main__ block, `held` imports `base` as it loads, and `lazy` inside a function.
    main = head + "def f():\n    import lazy\n\n\nif __name__ == '__main__':\n    " + line + "    import held\n"
    tree = {"scripts/lib/tool.py": main, "scripts/lib/held.py": head + line + "try:\n    import base\nexcept OSError:\n    raise\n",
            "scripts/lib/base.py": "X = 1\n", "scripts/lib/lazy.py": "Y = 1\n", "scripts/lib/plain.py": "Z = 1\n"}
    step = "    steps:\n      - uses: actions/checkout@v4\n        with:\n          sparse-checkout: "
    end = "\n          sparse-checkout-cone-mode: false\n"

    def block(*paths: str) -> str:
        return step + "|\n" + "".join(f"            {p}\n" for p in paths) + end.lstrip("\n")

    sparse = [
        ("a sparse checkout without what its script imports", block("scripts/lib/tool.py", "deploy/a.json"),
         ["w.yml:4: the sparse checkout leaves out scripts/lib/held.py, which scripts/lib/tool.py imports",
          "leaves out scripts/lib/base.py, which scripts/lib/held.py imports"]),
        ("one without what an import of its script imports", block("scripts/lib/tool.py", "scripts/lib/held.py"),
         ["leaves out scripts/lib/base.py"]),
        ("one with both", block("scripts/lib/tool.py", "", "scripts/lib/held.py", "scripts/lib/base.py"), []),
        ("one of the directory", block("scripts/lib/"), []),
        ("one path on the key's line", step + "scripts/lib/tool.py" + end,
         ["leaves out scripts/lib/held.py", "leaves out scripts/lib/base.py"]),
        ("one of a script that imports no sibling", block("scripts/lib/plain.py"), []),
        ("a list in another form", step + "[scripts/lib/tool.py]" + end, ["in a form this gate does not read"]),
        ("a whole checkout", "    steps:\n      - uses: actions/checkout@v4\n", []),
        ("the list ends where the block does", block("scripts/lib/tool.py") + "          scripts/lib/held.py\n",
         ["leaves out scripts/lib/held.py", "leaves out scripts/lib/base.py"]),
    ]
    for name, text, needles in sparse:
        findings = sparse_findings({"w.yml": text}, tree)
        ok = len(findings) == len(needles) and all(any(n in f for f in findings) for n in needles)
        print(f"  selftest {'ok  ' if ok else 'BAD '} {name}")
        if not ok:
            bad += 1
            for f in findings:
                print(f"      {f}", file=sys.stderr)
    # An action of bx.toml over the same tree: its run names `tool`, which imports `held` in its
    # __main__ block, and `held` imports `base` as it loads.
    head_of = '[actions.size-x]\nrun = "python3 -I scripts/lib/tool.py build x"\n'
    acts = [
        ("an action whose inputs leave out what its run imports",
         head_of + 'inputs = ["scripts/lib/tool.py", "scripts/lib/held.py"]\n',
         ["bx.toml:1: [actions.size-x]: its inputs leave out scripts/lib/base.py, which scripts/lib/held.py imports"]),
        ("one whose list spans lines and holds them all",
         head_of + 'inputs = ["scripts/lib/tool.py",\n          "scripts/lib/held.py", "scripts/lib/base.py"]\n', []),
        ("one that leaves out the module its run names", head_of + 'inputs = ["scripts/lib/held.py", "scripts/lib/base.py"]\n',
         ["leave out scripts/lib/tool.py, which its run names"]),
        ("one of a pattern", head_of + 'inputs = ["scripts/lib/*.py"]\n', []),
        ("one of the directory", head_of + 'inputs = ["scripts/lib/**"]\n', []),
        ("one with no inputs", head_of + 'products = ["p"]\n', []),
        ("a module an input names is held too", '[actions.other]\nrun = "python3 scripts/lib/plain.py"\n'
         'inputs = ["scripts/lib/plain.py", "scripts/lib/held.py"]\n',
         ["leave out scripts/lib/base.py, which scripts/lib/held.py imports"]),
        ("a module imported, not run, imports nothing its __main__ block does",
         '[actions.other]\nrun = "python3 scripts/lib/plain.py"\ninputs = ["scripts/lib/plain.py", "scripts/lib/tool.py"]\n',
         []),
        ("a table that is no action", '[checks.size-x]\nrun = "python3 -I scripts/lib/tool.py"\ninputs = []\n', []),
        ("an action after another table", '[land]\nx = 1\n\n' + head_of + 'inputs = ["scripts/lib/tool.py"]\n',
         ["bx.toml:4: [actions.size-x]: its inputs leave out scripts/lib/held.py", "leave out scripts/lib/base.py"]),
    ]
    for name, text, needles in acts:
        findings = action_findings(text, tree)
        ok = len(findings) == len(needles) and all(any(n in f for f in findings) for n in needles)
        print(f"  selftest {'ok  ' if ok else 'BAD '} {name}")
        if not ok:
            bad += 1
            for f in findings:
                print(f"      {f}", file=sys.stderr)
    if bad:
        print(f"  sibling-import-path selftest FAIL: {bad} row(s)", file=sys.stderr)
        return 1
    print("  sibling-import-path selftest: every row held")
    return 0


def main(argv: list[str]) -> int:
    if argv[1:] == ["--selftest"]:
        return selftest()
    if argv[1:2] == ["--check"] and (len(argv) == 2 or argv[2:] == [":"]):
        return check(argv[2] if len(argv) == 3 else None)
    print("usage: sibling_import_path_gate.py --check [:] | --selftest (a mode is required; there is no default)",
          file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv))
