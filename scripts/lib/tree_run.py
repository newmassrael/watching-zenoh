#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- checks of scripts/lib run over the files of a tree object, each
check's own copy among them.

    tree_run.py TREE RUN [--then RUN]...
    tree_run.py --selftest

    RUN: [--with PATH | --with-if-held PATH]... -- SCRIPT [ARG]...

## The defect

A gate of scripts/lib reads the checkout it stands in (its ROOT, two directories above it). The
commit hook grades what a commit carries, the tree of its index, and a commit made of some paths
(`git commit -- PATHS`) carries neither the checkout's other edits nor its untracked files. So a
gate written for the checkout could be asked before a commit only of the wrong files, and was left
to Layer C0, after the landing: on 2026-12-15 three public types of the package's headers landed
with no comment, and the reference export a package makes of them failed on main.

## The rule

TREE (a tree or a commit, as git names it; the hook gives `git write-tree`) is written into a
temporary directory, and SCRIPT, a path of the tree, is run there with ARGs by this interpreter
(`-I -B`), so its ROOT is that directory and every file it reads is the tree's, its own code
included. git run in the directory reads this repository's objects and refs, through a `.git` file
naming its git directory, and an index of TREE of its own, so a gate that asks git for a merge base
or an older blob is answered as in the checkout. A tree holds a submodule as a gitlink and no file
of it: each PATH of `--with` is linked to the checkout's submodule there when the checkout has
it at the tree's gitlink, and otherwise the script is not run (3), the caller saying the tree is
not judged here. `--with-if-held` links it the same way, and otherwise runs the script without it,
the submodule's directory empty, and says so.

## Several runs over one tree

The files of this repository's tree are some 280 MB, so a caller that asks several scripts of one
tree names them in one command and the tree is written once. Each run is judged as it would be
alone:

- it is run whatever the runs before it answered, and its own code is said on a line of its own;
- it sees the submodules it names and no other run's, and an index of its own;
- it sees no file another run wrote. A run after which any file of the tree was added, removed or
  written is refused (2) whatever its script answered, and no later run is made over that tree, each
  said as refused (2) too. The files are compared by what the file system records of them (type,
  mode, size, inode, times of content and of status), which no rewrite of a file leaves as it was,
  a script's own setting of its times included. A lone run is held to the same.

Exit of a lone run: SCRIPT's own code; 2 for a usage error, a TREE git does not name, a SCRIPT that
is no file of it, a PATH that is no gitlink of it or a script that wrote into the tree; 3 when a
submodule of `--with` is not checked out at its gitlink. Exit of several: 1 when any run is red, its
script's code (3 among them) or its refusal not 0; else 3 when any was not run for its submodule;
else 0; and 2 for a usage error or a TREE git does not name, where nothing is run.
"""

from __future__ import annotations

import os
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import git_tree  # noqa: E402  (git run with the caller's repository-locating variables removed)

ROOT = Path(__file__).resolve().parents[2]
NOT_HERE = 3
THEN = "--then"
WITH, WITH_IF_HELD = "--with", "--with-if-held"
USAGE = ("usage: tree_run.py TREE RUN [--then RUN]... | --selftest, "
         "RUN: [--with PATH | --with-if-held PATH]... -- SCRIPT [ARG]...")


class Refusal(Exception):
    """A usage error or a tree, script or submodule that cannot be had (exit 2)."""


class Run(NamedTuple):
    """One script to run over the tree: the submodules it is given and whether it needs each."""
    links: tuple[tuple[str, bool], ...]
    script: str
    args: tuple[str, ...]


class Outcome(NamedTuple):
    """What a run came to: its code, and whether its script answered it or was not run for a
    submodule that is not at its gitlink."""
    code: int
    not_here: bool = False


def tree_of(root: Path, spec: str) -> str:
    """The id of the tree `spec` names in the repository at `root`."""
    try:
        return git_tree.git(root, "rev-parse", "--verify", "--quiet", f"{spec}^{{tree}}").decode().strip()
    except git_tree.GitError:
        raise Refusal(f"{spec} names no tree of {root}") from None


def gitlink(root: Path, tree: str, path: str) -> str | None:
    """The commit `tree` pins at `path`, None where `path` is no gitlink of it."""
    listed = git_tree.git(root, "ls-tree", tree, "--", path).decode().split("\n")[0].split()
    return listed[2] if len(listed) == 4 and listed[0] == "160000" and listed[3] == path else None


def checked_out(root: Path, path: str) -> str | None:
    """The commit the checkout at `root` has at `path` as a repository of its own, or None."""
    where = root / path
    if not (where / ".git").exists():
        return None
    try:
        return git_tree.git(where, "rev-parse", "HEAD").decode().strip()
    except git_tree.GitError:
        return None


def unpack(root: Path, tree: str, into: Path) -> None:
    """`tree`'s files written into `into`, streamed from `git archive` through `tar`."""
    with tempfile.TemporaryFile() as said:
        archive = subprocess.Popen(["git", "-C", str(root), "archive", "--format=tar", tree],
                                   stdout=subprocess.PIPE, stderr=said, env=git_tree.repo_env(root))
        try:
            untar = subprocess.run(["tar", "-x", "-f", "-", "-C", str(into)], stdin=archive.stdout,
                                   capture_output=True, check=False)
        finally:
            archive.stdout.close()
            archive.wait()
        said.seek(0)
        git_said = said.read().decode("utf-8", "replace").strip()
    if archive.returncode != 0:
        raise Refusal(f"git archive {tree} failed (rc={archive.returncode}): {git_said}")
    if untar.returncode != 0:
        raise Refusal(f"tar could not unpack the tree {tree} (rc={untar.returncode}): "
                      f"{untar.stderr.decode('utf-8', 'replace').strip()}")


def held_links(root: Path, tree: str, run: Run) -> dict[str, Path] | None:
    """The checkout's submodule for each path 'run' is given one at, None when one it needs is not
    checked out at the tree's gitlink."""
    links = {}
    for path, needed in run.links:
        pinned = gitlink(root, tree, path)
        if pinned is None:
            raise Refusal(f"{path} is no submodule of the tree {tree}")
        held = checked_out(root, path)
        if held == pinned:
            links[path] = root / path
            continue
        print(f"tree-run: {path} is checked out at {held or 'nothing'} and the tree pins {pinned}: "
              f"{run.script} is {'not run' if needed else 'run without it'} over the tree", file=sys.stderr)
        if needed:
            return None
    return links


def state(files: Path) -> dict[str, tuple]:
    """What the file system records of every entry under 'files', by its path there. A directory's
    times are left out: an entry it gained or lost is a path of the record itself."""
    found: dict[str, tuple] = {}
    todo = [files]
    while todo:
        with os.scandir(todo.pop()) as entries:
            for entry in entries:
                seen = entry.stat(follow_symlinks=False)
                path = os.path.relpath(entry.path, files)
                if stat.S_ISDIR(seen.st_mode):
                    found[path] = (seen.st_mode,)
                    todo.append(Path(entry.path))
                else:
                    found[path] = (seen.st_mode, seen.st_size, seen.st_ino, seen.st_mtime_ns, seen.st_ctime_ns)
    return found


def moved(before: dict[str, tuple], after: dict[str, tuple]) -> list[str]:
    """The paths two records of 'state' do not hold alike."""
    return sorted(path for path in before.keys() | after.keys() if before.get(path) != after.get(path))


def run_one(root: Path, tree: str, files: Path, index: Path, as_unpacked: dict[str, tuple],
            run: Run) -> tuple[Outcome, bool]:
    """'run' made over the tree written at 'files', whose record is 'as_unpacked', and whether the tree
    is as it was after it. 'index' is the run's own copy of the tree's index."""
    links = held_links(root, tree, run)
    if links is None:
        return Outcome(NOT_HERE, not_here=True), True
    if not (files / run.script).is_file():
        raise Refusal(f"{run.script} is no file of the tree {tree}")
    for path, target in links.items():
        if (files / path).is_dir():
            (files / path).rmdir()
        (files / path).symlink_to(target, target_is_directory=True)
    given = state(files)
    done = subprocess.run([sys.executable, "-I", "-B", str(files / run.script), *run.args], cwd=files,
                          env={**git_tree.clean_env(), "GIT_INDEX_FILE": str(index)}, check=False)
    written = moved(given, state(files))
    if not written:
        for path in links:
            (files / path).unlink()
            if path in as_unpacked:
                (files / path).mkdir()
                (files / path).chmod(stat.S_IMODE(as_unpacked[path][0]))
        # What a process an earlier run left behind wrote since: 'given' holds it already.
        written = moved(as_unpacked, state(files))
    if written:
        print(f"tree-run: {run.script} is refused: {len(written)} path(s) of the tree it was run over are "
              f"not as they were, {', '.join(written[:5])}{' and more' if len(written) > 5 else ''}; a check "
              "writes into a temporary directory of its own", file=sys.stderr)
        return Outcome(2), False
    return Outcome(done.returncode), True


def run_all(root: Path, spec: str, runs: list[Run]) -> list[Outcome]:
    """Each of 'runs' made over the files of the tree 'spec' names, written once (module docstring)."""
    tree = tree_of(root, spec)
    gitdir = git_tree.git(root, "rev-parse", "--absolute-git-dir").decode().strip()
    outcomes: list[Outcome] = []
    with tempfile.TemporaryDirectory(prefix="wz-tree-run-") as tmp:
        files, index = Path(tmp) / "tree", Path(tmp) / "index"
        files.mkdir()
        unpack(root, tree, files)
        (files / ".git").write_text(f"gitdir: {gitdir}\n", encoding="utf-8")
        git_tree.git(root, "read-tree", tree, env={"GIT_INDEX_FILE": str(index)})
        as_unpacked = state(files)
        as_written = True
        for at, run in enumerate(runs):
            if not as_written:
                print(f"tree-run: {run.script} is refused: the tree it would read was written into",
                      file=sys.stderr)
                outcomes.append(Outcome(2))
                continue
            own = Path(tmp) / f"index-{at}"
            shutil.copyfile(index, own)
            try:
                outcome, as_written = run_one(root, tree, files, own, as_unpacked, run)
            except Refusal as refusal:
                print(f"tree-run: {refusal}", file=sys.stderr)
                outcome = Outcome(2)
            outcomes.append(outcome)
    return outcomes


def exit_code(outcomes: list[Outcome]) -> int:
    """The exit of a command of these outcomes (module docstring, Exit)."""
    if len(outcomes) == 1:
        return outcomes[0].code
    if any(outcome.code != 0 and not outcome.not_here for outcome in outcomes):
        return 1
    return NOT_HERE if any(outcome.not_here for outcome in outcomes) else 0


def said_of(run: Run, outcome: Outcome) -> str:
    """The line that says what one of several runs came to."""
    word = "not run here" if outcome.not_here else "ok" if outcome.code == 0 else "RED"
    return f"tree-run: {' '.join([run.script, *run.args])}: exit {outcome.code} ({word})"


def parse_run(words: list[str]) -> Run:
    if "--" not in words:
        raise Refusal(USAGE)
    split = words.index("--")
    rest, tail = words[:split], words[split + 1:]
    if not tail:
        raise Refusal(USAGE)
    links: list[tuple[str, bool]] = []
    while rest:
        if rest[0] not in (WITH, WITH_IF_HELD) or len(rest) < 2:
            raise Refusal(f"{rest[0]} is no option. {USAGE}")
        if rest[1] in (path for path, _ in links):
            raise Refusal(f"{rest[1]} is given twice to one run. {USAGE}")
        links.append((rest[1], rest[0] == WITH))
        rest = rest[2:]
    return Run(tuple(links), tail[0], tuple(tail[1:]))


def parse_args(argv: list[str]) -> tuple[str, list[Run]]:
    if not argv or argv[0].startswith("-"):
        raise Refusal(USAGE)
    parts: list[list[str]] = [[]]
    for word in argv[1:]:
        if word == THEN:
            parts.append([])
        else:
            parts[-1].append(word)
    return argv[0], [parse_run(part) for part in parts]


# -- selftest --------------------------------------------------------------------------------------

PROBE = """import os, subprocess, sys
from pathlib import Path
root = Path(__file__).resolve().parents[2]
head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=root, capture_output=True, text=True).stdout.strip()
clean = subprocess.run(["git", "status", "--porcelain", "--untracked-files=no"], cwd=root,
                       capture_output=True, text=True)
sub = root / "vendor" / "sub" / "pinned.txt"
Path(sys.argv[1]).write_text("|".join([(root / "data.txt").read_text().strip(), head,
                                       repr(clean.stdout.strip()), str(clean.returncode),
                                       sub.read_text().strip() if sub.is_file() else "-"]))
sys.exit(int(sys.argv[2]))
"""

# Writes into the tree it is run over, as its argument says, and answers 0.
WRITER = """import os, subprocess, sys
from pathlib import Path
root = Path(__file__).resolve().parents[2]
data, how = root / "data.txt", sys.argv[1]
if how == "rewrites":
    was = data.stat()
    data.write_text("s" + data.read_text()[1:].upper())  # the same size
    os.utime(data, ns=(was.st_atime_ns, was.st_mtime_ns))
elif how == "adds":
    (root / "scripts" / "lib" / "left.txt").write_text("left")
elif how == "removes":
    data.unlink()
elif how == "fills":
    (root / "vendor" / "sub" / "pinned.txt").write_text("left")
elif how == "relinks":
    (root / "vendor" / "sub").unlink()
    (root / "vendor" / "sub").mkdir()
elif how == "stages":
    subprocess.run(["git", "rm", "-q", "--cached", "data.txt"], cwd=root, check=True)
"""


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool, got: object = "") -> None:
        print(f"  {'ok  ' if ok else 'FAIL'}  {what}" + ("" if ok else f": {got!r}"))
        if not ok:
            failures.append(what)

    def fixture_git(where: Path, *args: str) -> str:
        return git_tree.git(where, *args, env=git_tree.FIXTURE_COMMIT_ENV).decode().strip()

    def outcome(root: Path, spec: str, with_: list[str], script: str, args: list[str]) -> int:
        try:
            return exit_code(run_all(root, spec, [Run(tuple((path, True) for path in with_), script, tuple(args))]))
        except Refusal:
            return 2

    def codes(root: Path, spec: str, *runs: Run) -> tuple[list[int], int]:
        outcomes = run_all(root, spec, list(runs))
        return [one.code for one in outcomes], exit_code(outcomes)

    with tempfile.TemporaryDirectory(prefix="tree-run-selftest-") as tmp:
        top = Path(tmp)
        repo, sub, said = top / "repo", top / "sub", top / "said.txt"
        for where in (repo, sub):
            where.mkdir()
            fixture_git(where, "init", "-q", "-b", "main")
        (sub / "pinned.txt").write_text("pinned\n")
        fixture_git(sub, "add", "pinned.txt")
        fixture_git(sub, "commit", "-q", "-m", "pinned")
        pinned = fixture_git(sub, "rev-parse", "HEAD")
        (repo / "scripts" / "lib").mkdir(parents=True)
        (repo / "scripts" / "lib" / "probe.py").write_text(PROBE)
        (repo / "scripts" / "lib" / "writer.py").write_text(WRITER)
        (repo / "data.txt").write_text("committed\n")
        fixture_git(repo, "add", "-A")
        fixture_git(repo, "commit", "-q", "-m", "fixture")
        head = fixture_git(repo, "rev-parse", "HEAD")
        (repo / "data.txt").write_text("staged\n")
        fixture_git(repo, "add", "data.txt")
        (repo / "data.txt").write_text("in the checkout alone\n")
        (repo / "untracked.txt").write_text("untracked\n")
        staged = fixture_git(repo, "write-tree")

        rc = outcome(repo, staged, [], "scripts/lib/probe.py", [str(said), "0"])
        seen = said.read_text().split("|") if said.is_file() else []
        expect("the script reads the staged bytes, not the checkout's", rc == 0 and seen[:1] == ["staged"], seen)
        expect("git run by the script answers this repository's HEAD", seen[1:2] == [head], seen)
        expect("and finds the files the tree's own, its change from HEAD staged alone",
               seen[2:4] == ["'M  data.txt'", "0"], seen)
        rc = outcome(repo, "HEAD", [], "scripts/lib/probe.py", [str(said), "0"])
        expect("a commit is read as its own tree", rc == 0 and said.read_text().startswith("committed|"),
               said.read_text())
        expect("RED: the script's own exit code is the run's",
               outcome(repo, staged, [], "scripts/lib/probe.py", [str(said), "1"]) == 1)
        expect("a script that is no file of the tree is refused (2)",
               outcome(repo, staged, [], "scripts/lib/absent.py", [str(said), "0"]) == 2)
        expect("a tree git does not name is refused (2)",
               outcome(repo, "no-such-rev", [], "scripts/lib/probe.py", [str(said), "0"]) == 2)
        expect("a path that is no gitlink of the tree is refused (2)",
               outcome(repo, staged, ["data.txt"], "scripts/lib/probe.py", [str(said), "0"]) == 2)

        fixture_git(repo, "clone", "-q", str(sub), "vendor/sub")
        fixture_git(repo, "update-index", "--add", "--cacheinfo", f"160000,{pinned},vendor/sub")
        linked = fixture_git(repo, "write-tree")
        said.unlink()
        rc = outcome(repo, linked, ["vendor/sub"], "scripts/lib/probe.py", [str(said), "0"])
        expect("a submodule checked out at its gitlink is read through --with",
               rc == 0 and said.read_text().endswith("|pinned"), said.read_text() if said.is_file() else rc)
        rc = outcome(repo, linked, [], "scripts/lib/probe.py", [str(said), "0"])
        expect("and one not asked for is no file of the tree", rc == 0 and said.read_text().endswith("|-"),
               said.read_text())

        # Several runs over one tree.
        other = top / "other.txt"

        def probe(where: Path, code: int, *links: tuple[str, bool]) -> Run:
            return Run(links, "scripts/lib/probe.py", (str(where), str(code)))

        def writer(how: str, *links: tuple[str, bool]) -> Run:
            return Run(links, "scripts/lib/writer.py", (how,))

        needs, takes = ("vendor/sub", True), ("vendor/sub", False)
        written: list[str] = []
        real_unpack, real_moved = unpack, moved

        def counted(root: Path, tree: str, into: Path) -> None:
            written.append(tree)
            real_unpack(root, tree, into)

        globals()["unpack"] = counted
        try:
            got = codes(repo, linked, probe(said, 0), probe(other, 0))
        finally:
            globals()["unpack"] = real_unpack
        expect("two runs write the tree once", got == ([0, 0], 0) and written == [linked], (got, written))
        for red in (1, 2, NOT_HERE):
            other.unlink(missing_ok=True)
            got = codes(repo, linked, probe(said, red), probe(other, 0))
            expect(f"RED: a first script that answers {red} makes the command red and the second still runs",
                   got == ([red, 0], 1) and other.is_file(), got)
        got = codes(repo, linked, probe(said, 0), probe(other, 1))
        expect("RED: a last script that answers 1 makes the command red", got == ([0, 1], 1), got)
        got = codes(repo, linked, Run((), "scripts/lib/absent.py", ()), probe(other, 0))
        expect("RED: a script that is no file of the tree is refused alone", got == ([2, 0], 1), got)
        got = codes(repo, linked, probe(said, 0, needs), probe(other, 0), probe(top / "third.txt", 0, needs))
        expect("a submodule one run names is no file of the next, and is linked again for a later one",
               got == ([0, 0, 0], 0) and said.read_text().endswith("|pinned") and other.read_text().endswith("|-")
               and (top / "third.txt").read_text().endswith("|pinned"), (got, other.read_text()))

        # What the check of the tree is there for: without it a run reads what the one before it wrote.
        globals()["moved"] = lambda before, after: []
        try:
            got = codes(repo, linked, writer("rewrites"), probe(other, 0))
        finally:
            globals()["moved"] = real_moved
        expect("CONTROL: with no check of the tree, the next run reads a rewritten file and passes",
               got == ([0, 0], 0) and other.read_text().startswith("sTAGED|"), (got, other.read_text()))
        for how, links in (("rewrites", ()), ("adds", ()), ("removes", ()), ("fills", ()), ("relinks", (needs,))):
            other.unlink(missing_ok=True)
            got = codes(repo, linked, writer(how, *links), probe(other, 0))
            expect(f"RED: a script that {how} is refused and nothing runs after it",
                   got == ([2, 2], 1) and not other.exists(), got)
        expect("RED: a lone script that writes is refused",
               outcome(repo, linked, [], "scripts/lib/writer.py", ["adds"]) == 2)
        expect("a script that writes nothing is not", codes(repo, linked, writer("nothing")) == ([0], 0))
        got = codes(repo, linked, writer("stages"), probe(other, 0))
        expect("what a script stages is in an index no other run reads",
               got == ([0, 0], 0) and "D  data.txt" not in other.read_text(), (got, other.read_text()))
        expect("the checkout's submodule is as it was",
               (repo / "vendor" / "sub" / "pinned.txt").read_text() == "pinned\n")
        (repo / "vendor" / "sub" / "pinned.txt").write_text("moved\n")
        fixture_git(repo / "vendor" / "sub", "commit", "-q", "-am", "moved")
        said.unlink()
        rc = outcome(repo, linked, ["vendor/sub"], "scripts/lib/probe.py", [str(said), "0"])
        expect("RED: a submodule checked out off its gitlink runs nothing (3)",
               rc == NOT_HERE and not said.exists(), rc)
        other.unlink(missing_ok=True)
        got = codes(repo, linked, probe(said, 0, needs), probe(other, 0))
        expect("off its gitlink, the run that needs it is not made and the next is",
               got == ([NOT_HERE, 0], NOT_HERE) and not said.exists() and other.is_file(), got)
        got = codes(repo, linked, probe(said, 0, needs), probe(other, 1))
        expect("RED: a run not made hides no red of another", got == ([NOT_HERE, 1], 1), got)
        got = codes(repo, linked, probe(said, 0, takes), probe(other, 1, takes))
        expect("off its gitlink, a run that takes it if held is made without it, its code its own",
               got == ([0, 1], 1) and said.read_text().endswith("|-"), got)

    for argv in ([], ["--", "x.py"], ["t", "x.py"], ["t", "--frob", "--", "x.py"], ["t", "--"],
                 ["t", "--", "x.py", "--then"], ["t", "--then", "--", "x.py"], ["t", "--with", "--", "x.py"],
                 ["t", "--with", "a", "--with-if-held", "a", "--", "x.py"]):
        try:
            parse_args(argv)
            expect(f"{argv} is a usage error", False)
        except Refusal:
            expect(f"{argv} is a usage error", True)
    expect("a command line is read", parse_args(["t", "--with", "a", "--with", "b", "--", "s.py", "--check"])
           == ("t", [Run((("a", True), ("b", True)), "s.py", ("--check",))]))
    expect("and one of several runs",
           parse_args(["t", "--with-if-held", "a", "--", "s.py", "--check", "--then", "--", "r.py"])
           == ("t", [Run((("a", False),), "s.py", ("--check",)), Run((), "r.py", ())]))
    expect("each outcome's line names its script and its code",
           [said_of(Run((), "s.py", ("--check",)), one) for one in (Outcome(0), Outcome(3), Outcome(3, not_here=True))]
           == ["tree-run: s.py --check: exit 0 (ok)", "tree-run: s.py --check: exit 3 (RED)",
               "tree-run: s.py --check: exit 3 (not run here)"])
    print(f"tree_run selftest: {'FAIL' if failures else 'OK'} ({len(failures)} failure(s))")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    try:
        spec, runs = parse_args(argv)
        outcomes = run_all(ROOT, spec, runs)
    except Refusal as refusal:
        print(f"tree-run: {refusal}", file=sys.stderr)
        return 2
    if len(runs) > 1:
        for run, outcome in zip(runs, outcomes):
            print(said_of(run, outcome), file=sys.stderr)
    return exit_code(outcomes)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
