#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a script writes a git object no ref will name only in a scope
of its own objects.

A tree, a blob or a commit a gate makes only to read (a re-merge, a trial merge, a changed tree to
plan) is reachable from no ref. Written into the repository's own object store it stays there as a
loose object until `git gc` removes it two weeks later, and a clone shared by every worktree held
over fifty thousand of them in a day: git's automatic collection then stops ("too many unreachable
loose objects") and stays off until someone removes `gc.log`. git's own answer is the quarantine
receive-pack writes a push into (`tmp_objdir`): an objects directory of the process's own, read
before the repository's (`GIT_OBJECT_DIRECTORY`, `GIT_ALTERNATE_OBJECT_DIRECTORIES`), removed when
the work ends. Here that is `git_tree.scratch_objects` (removed with the scope), `objects_beside`
(kept in a directory of the caller's), and, for a shell script, `git_tree.py --scratch`.

## What is judged (`--check`)

Every tracked Python and shell script under `scripts/` and `.githooks/` that runs one of the git
commands that write an object (`write-tree`, `commit-tree`, `mktree`, `merge-tree`, `hash-object
-w`) runs it in one of:

  * a `with` of `scratch_objects(...)`, `objects_beside(...)` or `Fixture()` (a repository of the
    selftest's own), lexically around the call;
  * a function that asks `git_tree.in_scratch`, so a call outside a scope is refused when it runs;
  * a reasoned exception of `ALLOWED` below, by file, function and command: an object that becomes
    a commit's (the hook's tree of the index), a repository of the script's own, or a call whose
    caller holds the scope. An exception that names nothing found is itself a finding, so the list
    says only what is true.

A Python call is found by its words (a call or a list whose string arguments name the command), a
shell one by its line; a docstring and a formatted message are not calls. What is not judged: the
Rust tools under `tools/` (their writes go through `wz_corpus::git::ScratchObjects`) and a git
command spelled through a variable.

Usage:
    scratch_objects_gate.py --check
    scratch_objects_gate.py --selftest
"""

from __future__ import annotations

import argparse
import ast
import pathlib
import re
import sys
from typing import Iterable, NamedTuple

ROOT = pathlib.Path(__file__).resolve().parents[2]
DIRS = ("scripts/", ".githooks/")
#: This file names the commands as data (its tables and its selftest's scripts), and runs none.
SELF = "scripts/lib/scratch_objects_gate.py"
WRITERS = ("write-tree", "commit-tree", "mktree", "merge-tree")
HASH_WRITE = "hash-object -w"
#: The scopes a `with` opens around a write: git_tree's two, and a fixture repository of its own.
SCOPES = frozenset({"scratch_objects", "objects_beside", "Fixture"})
SHELL_WRITE = re.compile(r"\bgit\b[^\n;|&]*?\s(write-tree|commit-tree|mktree|merge-tree|hash-object\b[^\n;|&]*\s-w)\b")
SHELL_FUNC = re.compile(r"^\s*(?:function\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*\(\)\s*\{?\s*(?:#.*)?$")

#: (file, function, command) -> why the write is not a scope's. A shell script's top level is "".
ALLOWED: dict[tuple[str, str, str], str] = {
    (".githooks/pre-commit", "", "write-tree"):
        "the tree of the index being committed: the commit records the same tree",
    ("scripts/lib/change-gates.sh", "_wz_change_asked", "write-tree"):
        "the selftest's own repository (git init in a temporary directory)",
    ("scripts/lib/derive_inputs.py", "write", HASH_WRITE):
        "written through git_tree.repo_env inside the caller's objects_beside scope (dll_lanes.written)",
    ("scripts/lib/derive_inputs.py", "write", "write-tree"):
        "written through git_tree.repo_env inside the caller's objects_beside scope (dll_lanes.written)",
    ("scripts/lib/derive_inputs.py", "write", "commit-tree"):
        "written through git_tree.repo_env inside the caller's objects_beside scope (dll_lanes.written)",
    ("scripts/lib/derived_merge.py", "GitHost.merged_tree", "merge-tree"):
        "GitHost._keep_objects has this driver's git write in the merge's kept entry first",
    ("scripts/lib/derived_merge.py", "_rustfmt_case", "write-tree"):
        "the selftest's own repository (GIT_DIR in its scratch directory)",
    ("scripts/lib/land_preflight.py", "_judge_size", "commit-tree"):
        "called by preflight alone, inside its scratch_objects scope",
    ("scripts/lib/land_preflight.py", "_stack", "commit-tree"):
        "called by _preflight_merges alone, inside preflight's scratch_objects scope",
    ("scripts/lib/lane_digest.py", "_paths_changed.change", HASH_WRITE):
        "runs through _changed_commit's runner, which refuses outside a scratch_objects scope",
    ("scripts/lib/merge_keeps_parents_gate.py", "attr_source", HASH_WRITE):
        "the environment it is given is as_git_merge's, made inside its scratch_objects scope",
    ("scripts/lib/merge_keeps_parents_gate.py", "attr_source", "mktree"):
        "the environment it is given is as_git_merge's, made inside its scratch_objects scope",
    ("scripts/lib/merge_keeps_parents_gate.py", "remerge", "merge-tree"):
        "the environment it is given is as_git_merge's, made inside its scratch_objects scope",
    ("scripts/lib/pinned_library_gate.py", "snapshot", HASH_WRITE):
        "a bare repository of its own, whose one commit a pinned build fetches",
    ("scripts/lib/pinned_library_gate.py", "snapshot", "write-tree"):
        "a bare repository of its own, whose one commit a pinned build fetches",
    ("scripts/lib/pinned_library_gate.py", "snapshot", "commit-tree"):
        "a bare repository of its own, whose one commit a pinned build fetches",
    ("scripts/lib/push-refs.sh", "wz_empty_base", HASH_WRITE):
        "the empty tree, one fixed object on every machine",
    ("scripts/lib/push-refs.sh", "wz_empty_base", "commit-tree"):
        "one commit of fixed identity and dates: the same object every time",
    ("scripts/lib/tree_run.py", "selftest", "write-tree"):
        "the selftest's own fixture repository",
}


class Site(NamedTuple):
    """A write: where it is, in which function, the command, and whether a scope holds it."""
    path: str
    line: int
    function: str
    command: str
    scoped: bool


def _command(words: list[str]) -> str | None:
    """The writing command `words` run, or None."""
    for word in words:
        if word in WRITERS:
            return None if word == "merge-tree" and "--trivial-merge" in words else word
    return HASH_WRITE if "hash-object" in words and "-w" in words else None


def _words(node: ast.AST) -> list[str]:
    """The string words of a call's arguments or of a list's items, a list argument's included."""
    items = list(node.args) if isinstance(node, ast.Call) else list(getattr(node, "elts", []))
    out: list[str] = []
    for item in items:
        if isinstance(item, ast.Starred):
            item = item.value
        if isinstance(item, ast.Constant) and isinstance(item.value, str):
            out.append(item.value)
        elif isinstance(item, (ast.List, ast.Tuple)):
            out += [e.value for e in item.elts if isinstance(e, ast.Constant) and isinstance(e.value, str)]
    return out


def _called(node: ast.AST) -> str:
    """The name a call calls, its attribute's for `a.b(...)`."""
    if not isinstance(node, ast.Call):
        return ""
    func = node.func
    return func.attr if isinstance(func, ast.Attribute) else func.id if isinstance(func, ast.Name) else ""


def _git_tree_guards(tree: ast.Module) -> set[str]:
    """The names this module calls git_tree's `in_scratch` by."""
    names = {"git_tree.in_scratch"}
    for node in ast.walk(tree):
        if isinstance(node, ast.ImportFrom) and node.module == "git_tree":
            names |= {a.asname or a.name for a in node.names if a.name == "in_scratch"}
    return names


def _asks_guard(fn: ast.AST, guards: set[str]) -> bool:
    for node in ast.walk(fn):
        if isinstance(node, ast.Call):
            f = node.func
            spelled = (f.id if isinstance(f, ast.Name) else
                       f"{f.value.id}.{f.attr}" if isinstance(f, ast.Attribute) and isinstance(f.value, ast.Name) else "")
            if spelled in guards:
                return True
    return False


def _docstrings(tree: ast.Module) -> set[int]:
    out = set()
    for node in ast.walk(tree):
        if isinstance(node, (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)) and node.body:
            first = node.body[0]
            if isinstance(first, ast.Expr) and isinstance(first.value, ast.Constant):
                out.add(id(first.value))
    return out


def python_sites(path: str, text: str) -> list[Site]:
    """Every write of the Python module `text`."""
    tree = ast.parse(text)
    guards, docs = _git_tree_guards(tree), _docstrings(tree)
    found: dict[tuple[int, str], Site] = {}

    def visit(node: ast.AST, stack: tuple[str, ...], scoped: bool) -> None:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            inner = scoped or (not isinstance(node, ast.ClassDef) and _asks_guard(node, guards))
            for child in ast.iter_child_nodes(node):
                visit(child, (*stack, node.name), inner)
            return
        if isinstance(node, (ast.With, ast.AsyncWith)):
            for item in node.items:
                visit(item.context_expr, stack, scoped)
            inner = scoped or any(_called(i.context_expr) in SCOPES for i in node.items)
            for child in node.body:
                visit(child, stack, inner)
            return
        if isinstance(node, ast.JoinedStr):
            return
        command = None
        if isinstance(node, (ast.Call, ast.List, ast.Tuple)):
            command = _command(_words(node))
        elif isinstance(node, ast.Constant) and isinstance(node.value, str) and id(node) not in docs:
            met = SHELL_WRITE.search(node.value)
            command = _shell_command(met) if met else None
        if command:
            found.setdefault((node.lineno, command), Site(path, node.lineno, ".".join(stack), command, scoped))
        for child in ast.iter_child_nodes(node):
            visit(child, stack, scoped)

    visit(tree, (), False)
    return sorted(found.values())


def _shell_command(met: re.Match) -> str:
    word = met.group(1).split()[0]
    return HASH_WRITE if word == "hash-object" else word


def shell_sites(path: str, text: str) -> list[Site]:
    """Every write of the shell script `text`, in the function whose body it is in ("" at the top)."""
    sites = []
    function = ""
    for number, line in enumerate(text.splitlines(), 1):
        header = SHELL_FUNC.match(line)
        if header:
            function = header.group(1)
            continue
        if line.startswith("}"):
            function = ""
            continue
        if line.lstrip().startswith("#"):
            continue
        met = SHELL_WRITE.search(re.sub(r"\s#.*$", "", line))
        if met:
            sites.append(Site(path, number, function, _shell_command(met), False))
    return sites


def kind(path: str, text: str) -> str | None:
    """"py", "sh" or None: what a tracked file is, by its name or its first line."""
    first = text.split("\n", 1)[0]
    if path.endswith(".py") or (first.startswith("#!") and "python" in first):
        return "py"
    if path.endswith(".sh") or path.startswith(".githooks/") or (first.startswith("#!") and
                                                                 re.search(r"\b(ba|z)?sh\b", first)):
        return "sh"
    return None


def findings(files: Iterable[tuple[str, str]], allowed: dict[tuple[str, str, str], str]) -> list[str]:
    """What is wrong with `files` (path, text): each write outside a scope that `allowed` does not
    give a reason for, and each entry of `allowed` that names no write."""
    out, used = [], set()
    for path, text in files:
        which = kind(path, text)
        if which is None:
            continue
        try:
            sites = python_sites(path, text) if which == "py" else shell_sites(path, text)
        except SyntaxError as err:
            out.append(f"{path}: not read as Python ({err.msg}, line {err.lineno})")
            continue
        for site in sites:
            key = (site.path, site.function, site.command)
            if site.scoped:
                continue
            if key in allowed:
                used.add(key)
                continue
            out.append(f"{site.path}:{site.line}: `git {site.command}` in {site.function or 'the top level'} "
                       "writes into the repository's object store: run it in git_tree.scratch_objects "
                       "(a shell's: git_tree.py --scratch), or give its reason in ALLOWED")
    for key in sorted(set(allowed) - used):
        out.append(f"ALLOWED names {key}, and no such write is outside a scope: drop it")
    return out


def tracked(root: pathlib.Path) -> list[tuple[str, str]]:
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import git_tree  # noqa: E402

    tree = git_tree.WorkTree(root)
    out = []
    for path in tree.paths():
        if not path.startswith(DIRS) or path == SELF:
            continue
        data = tree.read(path)
        if data is None:
            continue
        try:
            out.append((path, data.decode("utf-8")))
        except UnicodeDecodeError:
            continue
    return out


def check(root: pathlib.Path) -> int:
    found = findings(tracked(root), ALLOWED)
    for line in found:
        print(f"FAIL: {line}", file=sys.stderr)
    if found:
        return 1
    print(f"scratch_objects_gate: every object write of {', '.join(DIRS)} is a scope's or reasoned")
    return 0


def selftest() -> int:
    cases = 0
    failed = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        cases += 1
        if not ok:
            failed.append(f"{name}: {detail}")

    bare = ('import subprocess\n\n\ndef plan(root):\n'
            '    return subprocess.run(["git", "-C", root, "merge-tree", "--write-tree", "a", "b"])\n')
    # Red if a re-merge in the repository's own objects passes.
    met = findings([("scripts/lib/x.py", bare)], {})
    expect("a merge-tree outside a scope is refused", len(met) == 1 and "x.py:5" in met[0], met)
    scoped = ('from git_tree import git, scratch_objects\n\n\ndef plan(root):\n'
              '    with scratch_objects(root):\n        return git(root, "commit-tree", "t", "-m", "m")\n')
    # Red if a write inside git_tree's scope is refused.
    expect("a commit-tree inside scratch_objects passes", findings([("scripts/lib/x.py", scoped)], {}) == [])
    guarded = ('from git_tree import in_scratch\n\n\ndef make(root, run):\n    if not in_scratch(root):\n'
               '        raise RuntimeError("no scope")\n    return run("write-tree")\n')
    expect("a function that asks git_tree.in_scratch passes", findings([("scripts/lib/x.py", guarded)], {}) == [])
    other = guarded.replace("from git_tree import in_scratch", "from derived_merge import in_scratch")
    # Red if a guard of another module's `in_scratch` (a directory, not an object scope) counts.
    expect("another module's in_scratch is no guard", len(findings([("scripts/lib/x.py", other)], {})) == 1)
    words = ('import subprocess\n\n\ndef put(data):\n    """git hash-object -w, in a docstring."""\n'
             '    raise SystemExit(f"git write-tree failed: {data}")\n'
             '    return subprocess.run(["git", "hash-object", "--stdin"], input=data)\n')
    # Red if a docstring, a formatted message or a hash that writes nothing is taken for a write.
    expect("a docstring, a message and a hash-object without -w are no writes",
           findings([("scripts/lib/x.py", words)], {}) == [])
    shell = '#!/bin/bash\nmake() {\n    # git write-tree in a comment\n    git -C "$1" hash-object -w --stdin\n}\ngit write-tree\n'
    sites = shell_sites("scripts/x.sh", shell)
    expect("a shell write is found in its function, a comment is not",
           [(s.line, s.function, s.command) for s in sites] == [(4, "make", HASH_WRITE), (6, "", "write-tree")], sites)
    reason = {("scripts/x.sh", "make", HASH_WRITE): "a fixed object", ("scripts/x.sh", "", "write-tree"): "the commit's"}
    expect("a reasoned exception passes", findings([("scripts/x.sh", shell)], reason) == [])
    stale = {**reason, ("scripts/x.sh", "gone", "mktree"): "nothing"}
    # Red if an exception that names nothing is kept.
    met = findings([("scripts/x.sh", shell)], stale)
    expect("an exception that names no write is a finding", len(met) == 1 and "'gone'" in met[0], met)
    expect("a file that is no script is not read", findings([("docs/x.md", bare)], {}) == []
           and kind("scripts/lib/x.toml", "git write-tree\n") is None)
    for line in failed:
        print(f"  FAIL {line}", file=sys.stderr)
    if failed:
        return 1
    print(f"scratch_objects_gate selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    return check(ROOT)


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
