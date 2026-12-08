#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4978 (no register item) -- a commit that removes a python module leaves no caller of it.

The citation is `no register item`: the owner asked for this check directly (2026-12-08), and no
item of the register names it.

    removed_module_callers_gate.py ':'                  the commit being made, from the index
    removed_module_callers_gate.py COMMIT               a commit already made, against its parent
    removed_module_callers_gate.py --range BASE..TIP    what a push moves a ref by (pre-push)
    removed_module_callers_gate.py --selftest

## The defect, measured

A branch deleted `scripts/lib/subsystem_spawn_gate.py` and `scripts/lib/host_lock_gate.py`
(92d16b6bb0, under its tip 40632fb8ef) while `limit_read_gate.py`, `log_facade_gate.py` and
`policy_read_gate.py` still imported them. No local check refused the commit: none asked what a
deletion leaves behind, and each lane that loads one of the three then dies on its import, found
one lane at a time.

## What is read

The removed modules are the `.py` paths the commit deletes and the old names of the `.py` paths
it renames (`git diff --name-status -M --diff-filter=DR`). The callers are read from what the
commit carries and never from the checkout: the staged bytes of a commit being made (`':'`), the
tree of a commit already made.

A range is judged on its tip, which is what the ref will hold. Its removed modules are those the
tip does not have that BASE had or that a commit of the range removed against its first parent
(a merge among them): a landing's merge runs no pre-commit hook, and a module one branch removes
meets there the caller another branch added, which neither branch's own commits held together.

A file calls a removed module when it is

  * a python file whose code imports it (`import`, `from ... import`, a relative import,
    `importlib.import_module` or `__import__` with a constant name), read by `ast`, so a
    comment or a docstring that names the module calls nothing;
  * a python file with a string constant outside a docstring that names its path;
  * a shell, YAML, TOML or Rust file, or a git hook, that names its path on a line that is not
    a comment (Rust's `include_str!` and `include!` among them).

A path is matched by its literal tail, the segments after the last variable, substitution or
parent step (`$ROOT/scripts/lib/x.py`, `../../scripts/lib/x.py`), which must end the removed
path. A tail that could name another file the commit keeps (the file name alone,
`HERE / "x.py"`, or an import of the bare module name) is a call only where it resolves to the
removed path from the caller's own directory: a guess between two files would refuse a commit
for a file it never touched. A bare import of a name the standard library has is read the same
way.

## What this does not see

A module name or a path assembled at run time. A commit inside a pushed range that left a caller
a later commit of the range repaired is not named: the ref never holds that tree as its tip.
"""

from __future__ import annotations

import ast
import posixpath
import re
import subprocess
import sys
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HOOK = ".githooks/pre-commit"
PUSH_HOOK = ".githooks/pre-push"
#: The source spelling of the index, as `git show ":<path>"` reads it.
INDEX = ":"
#: The files whose removal is judged.
REMOVED_SUFFIXES = (".py",)
#: The files read for callers, as git pathspecs (a pathspec's `*` crosses directories).
CALLER_PATHSPECS = ("*.py", "*.sh", "*.yml", "*.yaml", "*.toml", "*.rs", ".githooks/*")
#: A character a path token is made of.
PATH_CHAR = re.compile(r"[\w.$/{}()~@+-]")
#: A segment that is not literal: a variable, a substitution, a home, the current or the parent step.
NOT_LITERAL = re.compile(r"[${}()~@]|^\.\.?$")
#: The comment openers of the files read line by line, by suffix; a hook is read as shell.
COMMENT_OPENERS = {".sh": ("#",), ".yml": ("#",), ".yaml": ("#",), ".toml": ("#",), ".rs": ("//",)}


class Refusal(Exception):
    """What the gate cannot read, which is no pass."""


@dataclass(frozen=True)
class Call:
    removed: str
    caller: str
    line: int
    how: str
    text: str


def segments(path: str) -> tuple[str, ...]:
    return tuple(s for s in path.split("/") if s)


def ends_with(whole: tuple[str, ...], tail: tuple[str, ...]) -> bool:
    return 0 < len(tail) <= len(whole) and whole[len(whole) - len(tail):] == tail


class Kept:
    """The files the commit keeps, by file name, for the question whether a tail could mean one."""

    def __init__(self, paths: list[str]) -> None:
        self.by_name: dict[str, list[tuple[str, ...]]] = {}
        for path in paths:
            segs = segments(path)
            if segs:
                self.by_name.setdefault(segs[-1], []).append(segs)

    def could_mean(self, tail: tuple[str, ...]) -> bool:
        return any(ends_with(segs, tail) for segs in self.by_name.get(tail[-1], ()))


def is_call(removed: str, caller: str, tail: tuple[str, ...], kept: Kept, package: bool = False) -> bool:
    """Whether the literal tail `tail` named in `caller` is the path `removed`: the whole of it, or
    its end where the caller's own directory resolves the tail to it, or its end where no file the
    commit keeps (nor, for an import, a package of that name) could be meant instead."""
    whole = segments(removed)
    if not ends_with(whole, tail):
        return False
    if tail == whole or segments(posixpath.join(posixpath.dirname(caller), *tail)) == whole:
        return True
    if package and kept.could_mean((*tail[:-1], tail[-1][:-3], "__init__.py")):
        return False
    return not kept.could_mean(tail)


def path_tails(text: str, name: str) -> list[tuple[int, tuple[str, ...]]]:
    """Each place `text` names the file `name` as a path: its offset and the path's literal tail,
    ending in the name. A name glued to a variable (`${x}.py`) is no path of it."""
    out = []
    for m in re.finditer(rf"(?<![\w.$-]){re.escape(name)}(?![\w.-])", text):
        start = m.start()
        while start > 0 and PATH_CHAR.match(text[start - 1]):
            start -= 1
        prefix = text[start:m.start()]
        if prefix and not prefix.endswith("/"):
            continue
        literal: list[str] = []
        for seg in reversed(segments(prefix)):
            if NOT_LITERAL.search(seg):
                break
            literal.append(seg)
        out.append((m.start(), (*reversed(literal), name)))
    return out


def import_tail(dotted: str) -> tuple[str, ...]:
    """The path tail a dotted module name is a file of: `a.b` is `a/b.py`."""
    parts = tuple(p for p in dotted.split(".") if p)
    return (*parts[:-1], parts[-1] + ".py") if parts else ()


def python_calls(caller: str, text: str, removed: list[str], kept: Kept) -> list[tuple[str, int, str]]:
    """The calls the python file `caller` (its text `text`) makes of each of `removed`:
    (removed, line, how). A file that does not parse is read as text, every line but a comment."""
    try:
        tree = ast.parse(text)
    except SyntaxError:
        return [(r, n, "path") for r, n in text_calls(caller, text, removed, kept, ("#",))]
    found: set[tuple[str, int, str]] = set()
    caller_dir = segments(posixpath.dirname(caller))
    docstrings = {id(node.value) for node in ast.walk(tree)
                  if isinstance(node, ast.Expr) and isinstance(node.value, ast.Constant)
                  and isinstance(node.value.value, str)}

    def imported(tail: tuple[str, ...], line: int) -> None:
        if not tail:
            return
        for path in removed:
            if len(tail) == 1 and tail[0][:-3] in sys.stdlib_module_names \
                    and (*caller_dir, *tail) != segments(path):
                continue
            if is_call(path, caller, tail, kept, package=True):
                found.add((path, line, "import"))

    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for alias in node.names:
                imported(import_tail(alias.name), node.lineno)
        elif isinstance(node, ast.ImportFrom):
            module = tuple(p for p in (node.module or "").split(".") if p)
            if node.level:
                base = caller_dir[:len(caller_dir) - (node.level - 1)]
                for path in removed:
                    whole = segments(path)
                    if module and (*base, *module[:-1], module[-1] + ".py") == whole:
                        found.add((path, node.lineno, "import"))
                    if any((*base, *module, alias.name + ".py") == whole for alias in node.names):
                        found.add((path, node.lineno, "import"))
            elif module:
                imported(import_tail(node.module or ""), node.lineno)
                for alias in node.names:
                    imported(import_tail(f"{node.module}.{alias.name}"), node.lineno)
        elif isinstance(node, ast.Call) and node.args:
            func = node.func
            named = func.attr if isinstance(func, ast.Attribute) else func.id if isinstance(func, ast.Name) else ""
            first = node.args[0]
            if named in ("import_module", "__import__") and isinstance(first, ast.Constant) \
                    and isinstance(first.value, str):
                imported(import_tail(first.value), node.lineno)
        elif isinstance(node, ast.Constant) and isinstance(node.value, str) and id(node) not in docstrings:
            for path in removed:
                name = posixpath.basename(path)
                if name not in node.value:
                    continue
                for offset, tail in path_tails(node.value, name):
                    if is_call(path, caller, tail, kept):
                        found.add((path, node.lineno + node.value.count("\n", 0, offset), "path"))
    return sorted(found, key=lambda f: (f[1], f[0], f[2]))


def text_calls(caller: str, text: str, removed: list[str], kept: Kept,
               comments: tuple[str, ...]) -> list[tuple[str, int]]:
    """The lines of `text` (of `caller`) that name a path of `removed`, a line whose first word
    opens a comment (`comments`) left out: (removed, line)."""
    found = []
    for number, line in enumerate(text.splitlines(), 1):
        if line.lstrip().startswith(comments):
            continue
        for path in removed:
            name = posixpath.basename(path)
            if name in line and any(is_call(path, caller, tail, kept) for _, tail in path_tails(line, name)):
                found.append((path, number))
    return found


def calls(removed: list[str], kept_paths: list[str], candidates: list[str],
          read: Callable[[str], str]) -> list[Call]:
    """Every call of a module of `removed` from the files `candidates`, each read by `read`, the
    commit keeping `kept_paths`."""
    kept = Kept(kept_paths)
    out: list[Call] = []
    for caller in sorted(candidates):
        text = read(caller)
        lines = text.splitlines()

        def said(number: int) -> str:
            return lines[number - 1].strip()[:120] if 0 < number <= len(lines) else ""

        if caller.endswith(".py"):
            for path, number, how in python_calls(caller, text, removed, kept):
                out.append(Call(path, caller, number, how, said(number)))
            continue
        suffix = posixpath.splitext(caller)[1]
        if suffix not in COMMENT_OPENERS and not caller.startswith(".githooks/"):
            continue
        for path, number in text_calls(caller, text, removed, kept, COMMENT_OPENERS.get(suffix, ("#",))):
            out.append(Call(path, caller, number, "path", said(number)))
    return out


def removed_paths(listing: str) -> list[str]:
    """The paths of `REMOVED_SUFFIXES` a `git diff -z --name-status` listing removes: each deleted
    path and the old name of each renamed one."""
    fields = listing.split("\0")
    out: set[str] = set()
    i = 0
    while i + 1 < len(fields):
        status = fields[i]
        if not status:
            i += 1
            continue
        if status[:1] in ("R", "C"):
            if status[:1] == "R" and fields[i + 1].endswith(REMOVED_SUFFIXES):
                out.add(fields[i + 1])
            i += 3
        else:
            if status[:1] == "D" and fields[i + 1].endswith(REMOVED_SUFFIXES):
                out.add(fields[i + 1])
            i += 2
    return sorted(out)


def git(*args: str, ok: tuple[int, ...] = (0,)) -> str:
    proc = subprocess.run(["git", *args], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          encoding="utf-8", errors="replace")
    if proc.returncode not in ok:
        raise Refusal(f"`git {' '.join(args)}` exited {proc.returncode}: {proc.stderr.strip()}")
    return proc.stdout


@dataclass(frozen=True)
class Subject:
    """What one verdict reads: the modules removed, the paths kept, and where callers are read."""

    where: str
    removed: list[str]
    kept: list[str]
    #: The tree `git grep` reads (`--cached` for the index) and the prefix `git show` reads a path
    #: under, which `git grep` also puts before each path it lists from a tree.
    source: str
    prefix: str


def commit_of(spec: str) -> str:
    return git("rev-parse", "--verify", "--end-of-options", f"{spec}^{{commit}}").strip()


def tree_paths(sha: str) -> list[str]:
    return [p for p in git("ls-tree", "-r", "-z", "--name-only", sha).split("\0") if p]


def range_removed(net: str, each: str, at_tip: set[str]) -> list[str]:
    """The removed modules of a range from two listings: `net`, BASE against TIP, and `each`, every
    commit of the range against its first parent; a module the tip holds again is not removed."""
    return sorted({p for p in removed_paths(net) + removed_paths(each) if p not in at_tip})


def index_subject() -> Subject:
    has_head = subprocess.run(["git", "rev-parse", "-q", "--verify", "HEAD"], cwd=ROOT,
                              stdout=subprocess.DEVNULL).returncode == 0
    listing = git("diff", "--cached", "-z", "--name-status", "-M", "--diff-filter=DR", "HEAD") if has_head else ""
    kept = [p for p in git("ls-files", "-z").split("\0") if p]
    return Subject("this commit", removed_paths(listing), kept, "--cached", INDEX)


def commit_subject(spec: str) -> Subject:
    sha = commit_of(spec)
    parent = subprocess.run(["git", "rev-parse", "-q", "--verify", f"{sha}^"], cwd=ROOT,
                            stdout=subprocess.PIPE, encoding="utf-8").stdout.strip()
    listing = git("diff", "-z", "--name-status", "-M", "--diff-filter=DR", parent, sha) if parent else ""
    return Subject(spec, removed_paths(listing), tree_paths(sha), sha, f"{sha}:")


def range_ends(spec: str) -> tuple[str, str]:
    """The base and the tip `spec` names as BASE..TIP, or a Refusal of any other form."""
    base_spec, sep, tip_spec = spec.partition("..")
    if not sep or not base_spec or not tip_spec or tip_spec.startswith("."):
        raise Refusal(f"`{spec}` is not BASE..TIP")
    return base_spec, tip_spec


def range_subject(spec: str) -> Subject:
    base_spec, tip_spec = range_ends(spec)
    base, tip = commit_of(base_spec), commit_of(tip_spec)
    kept = tree_paths(tip)
    net = git("diff", "-z", "--name-status", "-M", "--diff-filter=DR", base, tip)
    each = git("log", "-z", "--format=", "--name-status", "-M", "--diff-filter=DR",
               "--diff-merges=first-parent", f"{base}..{tip}")
    return Subject(f"the range {spec}", range_removed(net, each, set(kept)), kept, tip, f"{tip}:")


def judge(subject: Subject) -> int:
    """The verdict on `subject`: 0 when no module it removes is still called, 1 with each call named
    by file and line."""
    removed = subject.removed
    if not removed:
        return 0
    stems = sorted({posixpath.basename(p)[:-3] for p in removed})
    patterns = [arg for stem in stems for arg in ("-e", stem)]
    listed = git("grep", "-l", "-z", "-F", *patterns, subject.source, "--", *CALLER_PATHSPECS, ok=(0, 1))
    prefix = subject.prefix if subject.prefix != INDEX else ""
    candidates = [p[len(prefix):] if prefix and p.startswith(prefix) else p for p in listed.split("\0") if p]

    def read(path: str) -> str:
        return git("show", f"{subject.prefix}{path}")

    found = calls(removed, subject.kept, candidates, read)
    where = subject.where
    for path in removed:
        mine = [c for c in found if c.removed == path]
        if mine:
            print(f"removed-module-callers: {path} is removed by {where} and still called:", file=sys.stderr)
            for c in mine:
                print(f"  {c.caller}:{c.line}: {c.how}: {c.text}", file=sys.stderr)
    print(f"removed-module-callers: {len(removed)} module(s) removed by {where}, {len(found)} call(s) "
          f"left: {'FAIL' if found else 'OK'}", file=sys.stderr if found else sys.stdout)
    return 1 if found else 0


def selftest() -> int:
    failures: list[str] = []

    def expect(label: str, cond: bool) -> None:
        if not cond:
            failures.append(label)

    def run(removed: list[str], files: dict[str, str], others: tuple[str, ...] = ()) -> list[Call]:
        return calls(removed, [*files, *others], list(files), files.__getitem__)

    # The case this gate was written against, under a fixture root (a path of this tree here
    # would make this file a caller of the module the next commit removes): two gates removed
    # while three others still import them.
    spawn, lock = "fixture/lib/subsystem_spawn_gate.py", "fixture/lib/host_lock_gate.py"
    head = ('"""A gate that reads `subsystem_spawn_gate`\'s spans (subsystem_spawn_gate.py)."""\n'
            "# host_lock_gate.py\n")
    case = {
        "fixture/lib/limit_read_gate.py": head + "from subsystem_spawn_gate import cfg_test_files, cfg_test_spans\n",
        "fixture/lib/log_facade_gate.py": head + "import host_lock_gate\n"
                                          "from subsystem_spawn_gate import cfg_test_files, cfg_test_spans\n",
        "fixture/lib/policy_read_gate.py": head + "from subsystem_spawn_gate import cfg_test_files\n",
    }
    got = run([spawn, lock], case)
    expect("RED: each importer of a removed gate is named by file and line, while the docstring and "
           "the comment that name it call nothing",
           sorted((c.caller.rsplit("/", 1)[1], c.line, c.removed.rsplit("/", 1)[1]) for c in got) == [
               ("limit_read_gate.py", 3, "subsystem_spawn_gate.py"),
               ("log_facade_gate.py", 3, "host_lock_gate.py"),
               ("log_facade_gate.py", 4, "subsystem_spawn_gate.py"),
               ("policy_read_gate.py", 3, "subsystem_spawn_gate.py")]
           and all(c.how == "import" for c in got))
    expect("CONTROL: the same removal with its importers moved off it calls nothing",
           run([spawn, lock], {k: head + "import cfg_spans\n" for k in case}) == [])
    expect("CONTROL: a module that is kept is no subject, whatever imports it", run([], case) == [])

    # Paths, file kind by file kind; the comment line before each call line calls nothing.
    by_path = {
        "fixture/run.sh": "# python3 fixture/lib/host_lock_gate.py\n"
                          "python3 \"$ROOT/fixture/lib/host_lock_gate.py\" --check\n",
        ".github/workflows/w.yml": "# run: python3 fixture/lib/host_lock_gate.py\n"
                                   "      run: python3 fixture/lib/host_lock_gate.py --selftest\n",
        "fixture/c.toml": "# fixture/lib/host_lock_gate.py\nscript = \"fixture/lib/host_lock_gate.py\"\n",
        "fixture/src/a.rs": "// ../../fixture/lib/host_lock_gate.py\n"
                            "const S: &str = include_str!(\"../../fixture/lib/host_lock_gate.py\");\n",
        ".githooks/pre-commit": "#!/usr/bin/env bash\npython3 -I fixture/lib/host_lock_gate.py ':'\n",
        "fixture/m.py": "MESSAGE = f\"run {ROOT}/fixture/lib/host_lock_gate.py first\"\n",
        "fixture/n.py": "TOOL = ROOT / \"fixture\" / \"lib\" / \"host_lock_gate.py\"\n",
    }
    got = run([lock], by_path)
    expect("RED: a path called from shell, a workflow, TOML, Rust's include_str!, a hook, a python "
           "f-string and a python path join is named at its line, and no comment line is",
           sorted((c.caller, c.line, c.how) for c in got) == sorted([
               (".github/workflows/w.yml", 2, "path"), (".githooks/pre-commit", 2, "path"),
               ("fixture/c.toml", 2, "path"), ("fixture/m.py", 1, "path"), ("fixture/n.py", 1, "path"),
               ("fixture/run.sh", 2, "path"), ("fixture/src/a.rs", 2, "path")]))
    expect("CONTROL: a longer name ending in the removed one, and one glued to a variable, are other files",
           run([lock], {"fixture/o.sh": "python3 fixture/lib/old_host_lock_gate.py\n"
                                       "python3 \"${dir}host_lock_gate.py\"\n"}) == [])

    # A name that could mean another file.
    amb = {"fixture/lib/z.py": "import x\n", "other/y.py": "import x\n", "other/p.sh": "bash x.py\n",
           "fixture/lib/q.sh": "python3 \"$(dirname \"$0\")/x.py\"\n"}
    got = run(["fixture/lib/x.py"], amb, ("other/x.py",))
    expect("RED/CONTROL: a bare import or file name calls the removed module from its own directory, "
           "and calls nothing where another kept file of the name is meant",
           sorted((c.caller, c.line) for c in got) == [("fixture/lib/q.sh", 1), ("fixture/lib/z.py", 1)])
    got = run(["fixture/lib/x.py"], {"tools/a.py": "import x\n"})
    expect("RED: a bare import from another directory calls the removed module where no other file of "
           "the name is kept", [(c.caller, c.how) for c in got] == [("tools/a.py", "import")])
    got = run(["fixture/lib/x.py"], {"tools/a.py": "import x\n"}, ("tools/x/__init__.py",))
    expect("CONTROL: a bare import calls nothing removed where a kept package has the name", got == [])
    std = {"tools/a.py": "import json\n", "fixture/lib/k.py": "import json\n"}
    expect("RED/CONTROL: a module named as the standard library's is called only from its own directory",
           [c.caller for c in run(["fixture/lib/json.py"], std)] == ["fixture/lib/k.py"])

    # The other import forms.
    rel = {"fixture/pkg/user.py": "from . import mod\nfrom .mod import f\nfrom .. import other\n",
           "tools/b.py": "import importlib\nM = importlib.import_module(\"mod\")\nfrom fixture.pkg import mod\n"}
    got = run(["fixture/pkg/mod.py"], rel, ("fixture/pkg/__init__.py",))
    expect("RED: relative imports, importlib.import_module and a dotted from-import are calls, and a "
           "relative import of another module is not",
           sorted((c.caller, c.line) for c in got) == [
               ("fixture/pkg/user.py", 1), ("fixture/pkg/user.py", 2), ("tools/b.py", 2), ("tools/b.py", 3)])

    # The listing of what a commit removes.
    listing = "D\0fixture/lib/a.py\0D\0fixture/lib/notes.md\0R087\0fixture/lib/b.py\0fixture/lib/c.py\0"
    expect("a deletion and a rename's old name are removed; another file kind and a new name are not",
           removed_paths(listing) == ["fixture/lib/a.py", "fixture/lib/b.py"] and removed_paths("") == [])

    # A range, judged on its tip.
    net = "D\0fixture/lib/a.py\0"
    each = "D\0fixture/lib/b.py\0\0D\0fixture/lib/c.py\0R100\0fixture/lib/d.py\0fixture/lib/e.py\0"
    expect("a range removes what its base had and its tip lacks and what a commit of it removed, "
           "across the commits' listings; a module its tip holds again is not removed",
           range_removed(net, each, {"fixture/lib/c.py", "fixture/lib/e.py"})
           == ["fixture/lib/a.py", "fixture/lib/b.py", "fixture/lib/d.py"])
    expect("CONTROL: a range that removes nothing has no subject", range_removed("", "", set()) == [])
    refused = []
    for bad in ("HEAD", "..HEAD", "HEAD..", "a...b"):
        try:
            range_ends(bad)
        except Refusal:
            refused.append(bad)
    expect("a range that is not BASE..TIP is refused, not read as one commit",
           refused == ["HEAD", "..HEAD", "HEAD..", "a...b"])
    expect("CONTROL: BASE..TIP is read as its two ends", range_ends("main..HEAD") == ("main", "HEAD"))

    # The hooks run this gate on the index and on what a push moves a ref by, the populations it
    # was written for.
    name = Path(__file__).name
    hook = (ROOT / HOOK).read_text(encoding="utf-8")
    expect(f"{HOOK} runs this gate on the index", f"scripts/lib/{name} ':'" in hook)
    push_hook = (ROOT / PUSH_HOOK).read_text(encoding="utf-8")
    expect(f"{PUSH_HOOK} runs this gate on the pushed range", f"scripts/lib/{name} --range" in push_hook)

    for failure in failures:
        print(f"removed-module-callers selftest: FAIL: {failure}", file=sys.stderr)
    print(f"removed-module-callers selftest: {'FAIL' if failures else 'OK'}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    try:
        if argv == ["--selftest"]:
            return selftest()
        if len(argv) == 2 and argv[0] == "--range":
            return judge(range_subject(argv[1]))
        if len(argv) == 1 and not argv[0].startswith("-"):
            return judge(index_subject() if argv[0] == INDEX else commit_subject(argv[0]))
    except Refusal as err:
        print(f"removed-module-callers: REFUSED: {err}", file=sys.stderr)
        return 2
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
