#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a check of scripts/lib run over the files of a tree object, the
check's own copy among them.

    tree_run.py TREE [--with PATH]... -- SCRIPT [ARG]...
    tree_run.py --selftest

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
it at the tree's gitlink, and otherwise nothing is run (exit 3), the caller saying the tree is
not judged here.

Exit: SCRIPT's own code; 2 for a usage error, a TREE git does not name, a SCRIPT that is no file
of it or a PATH that is no gitlink of it; 3 when a submodule of `--with` is not checked out at
its gitlink.
"""

from __future__ import annotations

import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import git_tree  # noqa: E402  (git run with the caller's repository-locating variables removed)

ROOT = Path(__file__).resolve().parents[2]
NOT_HERE = 3
USAGE = "usage: tree_run.py TREE [--with PATH]... -- SCRIPT [ARG]... | --selftest"


class Refusal(Exception):
    """A usage error or a tree, script or submodule that cannot be had (exit 2)."""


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


def run(root: Path, spec: str, with_: list[str], script: str, args: list[str]) -> int:
    """SCRIPT run over the files of the tree `spec` names (module docstring)."""
    tree = tree_of(root, spec)
    links = {}
    for path in with_:
        pinned = gitlink(root, tree, path)
        if pinned is None:
            raise Refusal(f"{path} is no submodule of the tree {tree}")
        held = checked_out(root, path)
        if held != pinned:
            print(f"tree-run: {path} is checked out at {held or 'nothing'} and the tree pins {pinned}: "
                  f"{script} is not run over the tree", file=sys.stderr)
            return NOT_HERE
        links[path] = root / path
    gitdir = git_tree.git(root, "rev-parse", "--absolute-git-dir").decode().strip()
    with tempfile.TemporaryDirectory(prefix="wz-tree-run-") as tmp:
        files, index = Path(tmp) / "tree", Path(tmp) / "index"
        files.mkdir()
        unpack(root, tree, files)
        if not (files / script).is_file():
            raise Refusal(f"{script} is no file of the tree {tree}")
        for path, target in links.items():
            if (files / path).is_dir():
                (files / path).rmdir()
            (files / path).symlink_to(target, target_is_directory=True)
        (files / ".git").write_text(f"gitdir: {gitdir}\n", encoding="utf-8")
        git_tree.git(root, "read-tree", tree, env={"GIT_INDEX_FILE": str(index)})
        done = subprocess.run([sys.executable, "-I", "-B", str(files / script), *args], cwd=files,
                              env={**git_tree.clean_env(), "GIT_INDEX_FILE": str(index)}, check=False)
        return done.returncode


def parse_args(argv: list[str]) -> tuple[str, list[str], str, list[str]]:
    if "--" not in argv:
        raise Refusal(USAGE)
    split = argv.index("--")
    head, tail = argv[:split], argv[split + 1:]
    if not head or head[0].startswith("-") or not tail:
        raise Refusal(USAGE)
    with_: list[str] = []
    rest = head[1:]
    while rest:
        if rest[0] != "--with" or len(rest) < 2:
            raise Refusal(f"{rest[0]} is no option. {USAGE}")
        with_.append(rest[1])
        rest = rest[2:]
    return head[0], with_, tail[0], tail[1:]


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
            return run(root, spec, with_, script, args)
        except Refusal:
            return 2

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
        (repo / "vendor" / "sub" / "pinned.txt").write_text("moved\n")
        fixture_git(repo / "vendor" / "sub", "commit", "-q", "-am", "moved")
        said.unlink()
        rc = outcome(repo, linked, ["vendor/sub"], "scripts/lib/probe.py", [str(said), "0"])
        expect("RED: a submodule checked out off its gitlink runs nothing (3)",
               rc == NOT_HERE and not said.exists(), rc)

    for argv in ([], ["--", "x.py"], ["t", "x.py"], ["t", "--frob", "--", "x.py"], ["t", "--"]):
        try:
            parse_args(argv)
            expect(f"{argv} is a usage error", False)
        except Refusal:
            expect(f"{argv} is a usage error", True)
    expect("a command line is read", parse_args(["t", "--with", "a", "--with", "b", "--", "s.py", "--check"])
           == ("t", ["a", "b"], "s.py", ["--check"]))
    print(f"tree_run selftest: {'FAIL' if failures else 'OK'} ({len(failures)} failure(s))")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    try:
        spec, with_, script, args = parse_args(argv)
        return run(ROOT, spec, with_, script, args)
    except Refusal as refusal:
        print(f"tree-run: {refusal}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
