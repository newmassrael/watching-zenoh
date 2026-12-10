#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a commit's submodules at its gitlinks, placed below a tree of
the commit as far as cargo reads them.

## The defect

`git archive` leaves a gitlink an empty directory, and a checkout holds in a submodule's directory
whatever its caller checked out there, or nothing. cargo loading a workspace reads the manifest of
each path dependency, and a member of `crates/` names one inside `vendor/sce`: so `cargo metadata`
of a commit read from either fails with `failed to load manifest for workspace member`. The
hosted plan (`lane_verdicts.cargo_loads`, on a checkout made without submodules) failed so on
every run from 2026-12-09 on, and a plan that fails reuses nothing.

## The rule

`place` writes below a directory each submodule of a commit at the commit's own gitlink, read from
the submodule's repository among the clone's git directories (`<common dir>/modules/<path>`, then
the worktree's own `<git dir>/modules/<path>`), never from the work tree's submodule, which is the
caller's state, not the commit's. A gitlink no such repository holds is fetched into the first of
them from its `origin`, one commit deep when that repository is shallow (a hosted checkout's is);
one that still cannot be had raises `Missing`, naming it. Of each submodule only what cargo reads
to load its package graph is written (`place_graph`, `lane_graph.manifest_inputs`).

`cargo_tree` is a directory holding a commit's files for cargo: the clone itself when its HEAD is
the commit, nothing tracked is modified and every submodule is checked out at its gitlink;
otherwise the commit's tree unpacked (`lane_digest._unpack`) with its submodules placed.

The readers: `dll_lanes.py` (the derivation of a commit's DLL lanes) and `lane_verdicts.py` (the
plan's `cargo_loads`).

    python3 scripts/lib/gitlinks.py --selftest
"""

from __future__ import annotations

import contextlib
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Callable, Iterator

sys.path.insert(0, str(Path(__file__).resolve().parent))
import git_tree  # noqa: E402
import lane_graph  # noqa: E402

#: How a commit missing from a submodule's repository is fetched: (repository, commit) -> why
#: not, or None.
Fetch = Callable[[Path, str], "str | None"]


class Missing(Exception):
    """A gitlink of the commit is in no repository of its submodule and could not be fetched."""


def fetch_commit(repo: Path, commit: str) -> str | None:
    """Fetch `commit` into the submodule repository `repo` from its `origin`, one commit deep when
    `repo` is shallow: deepening a shallow clone would fetch the history the shallow clone was made
    to leave out, and a full clone is not made shallow. Why not, or None."""
    try:
        shallow = git_tree.git(repo, "rev-parse", "--is-shallow-repository").decode().strip() == "true"
        git_tree.git(repo, "fetch", "--quiet", "--no-tags", *(["--depth=1"] if shallow else []), "origin", commit)
    except git_tree.GitError as err:
        return str(err)
    return None


def submodule_repos(root: Path, path: str) -> list[Path]:
    """The repositories of the submodule at `path` in the clone at `root`, from its git
    directories alone: the main checkout's (`<common dir>/modules/<path>`, which `bx-wt
    submodules` takes a worktree's from) and the worktree's own (`<git dir>/modules/<path>`), those
    that exist. The work tree's submodule is not one: what is checked out there is the caller's
    state, not the commit's."""
    dirs = git_tree.git(root, "rev-parse", "--path-format=absolute", "--git-common-dir", "--git-dir")
    out: list[Path] = []
    for line in dirs.decode().split("\n"):
        repo = Path(line.strip()) / "modules" / path if line.strip() else None
        if repo is not None and repo.is_dir() and repo not in out:
            out.append(repo)
    return out


def holding(repos: list[Path], commit: str) -> Path | None:
    """The first of `repos` that holds `commit`."""
    for repo in repos:
        try:
            git_tree.git(repo, "cat-file", "-e", f"{commit}^{{commit}}")
        except git_tree.GitError:
            continue
        return repo
    return None


def place_graph(subtree, into: Path) -> int:
    """Write below `into` what cargo reads of `subtree` to load its package graph and nothing
    else (`lane_graph.manifest_inputs`: the manifests, locks, toolchain pins and cargo
    configurations, and the paths that decide which targets cargo discovers); the count written."""
    paths, _links = lane_graph.manifest_inputs(subtree)
    written = 0
    for path in sorted(paths):
        data = subtree.read(path)
        if data is None:
            continue
        dest = into / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)
        written += 1
    return written


def place(root: Path, tree, into: Path, fetch: Fetch = fetch_commit) -> int:
    """Each submodule of `tree` (a commit of the clone at `root`) at its gitlink, placed below
    `into` as far as cargo reads it (module docstring); the count of files placed. `Missing` names
    a gitlink that cannot be had."""
    placed = 0
    for path, commit in sorted(tree.gitlinks().items()):
        repos = submodule_repos(root, path)
        repo = holding(repos, commit)
        if repo is None:
            why = fetch(repos[0], commit) if repos else "no repository of it among the clone's git directories"
            repo = holding(repos[:1], commit) if why is None else None
            if repo is None:
                why = why or "the fetch did not bring it"
                raise Missing(f"{path} {commit} is in no repository of the submodule "
                              f"({why if not repos else 'fetch: ' + why})")
        placed += place_graph(git_tree.GitTree(repo, commit), into / path)
    return placed


def at_gitlinks(root: Path, tree) -> bool:
    """Whether every submodule of `tree` is checked out in the clone at `root` at its gitlink. A
    directory that is no checkout of its own reads its superproject's HEAD, which no gitlink
    names."""
    for path, commit in tree.gitlinks().items():
        where = Path(root) / path
        if not (where / ".git").exists():
            return False
        try:
            if git_tree.git(where, "rev-parse", "HEAD").decode().strip() != commit:
                return False
        except git_tree.GitError:
            return False
    return True


@contextlib.contextmanager
def cargo_tree(root: Path, tree, fetch: Fetch = fetch_commit) -> Iterator[Path]:
    """A directory holding `tree`'s files and its submodules as far as cargo reads them (module
    docstring): `root` when it is that commit, clean, with every submodule at its gitlink; else
    the commit unpacked into a temporary directory, its submodules placed (`Missing` when one
    cannot be had)."""
    head = git_tree.git(root, "rev-parse", "HEAD^{tree}").decode().strip()
    dirty = git_tree.git(root, "status", "--porcelain", "--untracked-files=no").strip()
    if head == tree.tree and not dirty and at_gitlinks(root, tree):
        yield Path(root)
        return
    import lane_digest

    with tempfile.TemporaryDirectory(prefix="wz-cargo-tree-") as tmp:
        lane_digest._unpack(Path(root), tree.commit, Path(tmp))
        place(Path(root), tree, Path(tmp), fetch)
        yield Path(tmp)


# -- selftest --------------------------------------------------------------------------------------


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"gitlinks selftest: {name} FAILED {detail}")
        cases += 1

    # What a submodule gives the tree: what cargo reads of its graph, nothing else.
    sub = git_tree.MemoryTree({"rt/Cargo.toml": '[package]\nname = "rt"\nversion = "0.1.0"\n',
                               "rt/src/lib.rs": "pub fn r() {}\n", "rt/build.rs": "fn main() {}\n",
                               "docs/big.md": "not read\n", "tools/x.py": "print()\n"}, {})
    with tempfile.TemporaryDirectory(prefix="wz-gitlinks-selftest-") as tmp:
        placed = place_graph(sub, Path(tmp) / "vendor" / "sub")
        listed = sorted(str(p.relative_to(tmp)) for p in Path(tmp).rglob("*") if p.is_file())
    expect("a submodule's manifests and target files are placed, its other files not",
           placed == 3 and listed == ["vendor/sub/rt/Cargo.toml", "vendor/sub/rt/build.rs", "vendor/sub/rt/src/lib.rs"],
           (placed, listed))

    # A submodule at the commit's own gitlink, from the clone's git directories alone. Red if the
    # work tree's submodule is read (here a repository at another commit that lacks the pinned
    # one), a commit no repository holds is not fetched, or one that cannot be had is not named.
    def commit_all(repo: Path, message: str, add: bool = True) -> str:
        if add:
            git_tree.git(repo, "add", "-A")
        git_tree.git(repo, "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", "-c", "user.name=s",
                     "-c", "user.email=s@s", "commit", "-q", "-m", message)
        return git_tree.git(repo, "rev-parse", "HEAD").decode().strip()

    def manifest(repo: Path, version: str) -> None:
        (repo / "rt").mkdir(parents=True, exist_ok=True)
        (repo / "rt" / "Cargo.toml").write_text(f'[package]\nname = "rt"\nversion = "{version}"\n', encoding="utf-8")

    def pinning(at: Path, pinned: str) -> Path:
        at.mkdir()
        git_tree.git(at, "init", "-q")
        (at / "README.md").write_text("sup\n", encoding="utf-8")
        git_tree.git(at, "add", "README.md")
        git_tree.git(at, "update-index", "--add", "--cacheinfo", f"160000,{pinned},vendor/sub")
        commit_all(at, "pin", add=False)
        return at

    def version_in(where: Path) -> str:
        got = where / "vendor" / "sub" / "rt" / "Cargo.toml"
        return got.read_text(encoding="utf-8").split('"')[-2] if got.is_file() else ""

    def placed_version(root: Path, fetch: Fetch | None = None) -> str:
        with tempfile.TemporaryDirectory(prefix="wz-gitlinks-selftest-") as into:
            kw = {} if fetch is None else {"fetch": fetch}
            place(root, git_tree.GitTree(root, "HEAD"), Path(into), **kw)
            return version_in(Path(into))

    with tempfile.TemporaryDirectory(prefix="wz-gitlinks-selftest-") as tmp:
        src = Path(tmp) / "src"
        src.mkdir()
        git_tree.git(src, "init", "-q")
        manifest(src, "0.0.1")
        commit_all(src, "first")
        early = pinning(Path(tmp) / "early", "2" * 40)
        git_tree.git(Path(tmp), "clone", "-q", "--bare", str(src), str(early / ".git" / "modules" / "vendor" / "sub"))
        manifest(src, "0.1.0")
        pinned = commit_all(src, "pinned")
        sup = pinning(Path(tmp) / "sup", pinned)
        git_tree.git(Path(tmp), "clone", "-q", "--bare", str(src), str(sup / ".git" / "modules" / "vendor" / "sub"))

        # A checkout made without submodules (a hosted plan job's): red if cargo is given the clone
        # itself, whose submodule directory is empty, as the plan was until 2026-12-10.
        with cargo_tree(sup, git_tree.GitTree(sup, "HEAD")) as where:
            bare = (where != sup, version_in(where))
        expect("a clone at the commit whose submodule is not checked out gives a tree with it placed",
               bare == (True, "0.1.0"), bare)
        own = sup / "vendor" / "sub"
        git_tree.git(Path(tmp), "clone", "-q", str(src), str(own))
        git_tree.git(own, "checkout", "-q", pinned)
        with cargo_tree(sup, git_tree.GitTree(sup, "HEAD")) as where:
            whole = where == sup
        expect("a clone at the commit with every submodule at its gitlink is given as it is", whole)
        manifest(own, "9.9.9")
        commit_all(own, "the work tree's own")
        with cargo_tree(sup, git_tree.GitTree(sup, "HEAD")) as where:
            moved = (where != sup, version_in(where))
        expect("a clone whose submodule is at another commit is not read; the gitlink's commit is placed",
               moved == (True, "0.1.0"), moved)
        expect("a submodule is read at the gitlink from the clone's modules, not from its work tree",
               placed_version(sup) == "0.1.0", placed_version(sup))

        late = pinning(Path(tmp) / "late", pinned)
        (late / ".git" / "modules" / "vendor").mkdir(parents=True)
        (early / ".git" / "modules" / "vendor" / "sub").rename(late / ".git" / "modules" / "vendor" / "sub")
        expect("a gitlink no repository holds is fetched from the submodule's origin",
               placed_version(late) == "0.1.0", placed_version(late))

        # A shallow repository is fetched one commit deep: red if the fetch deepens it to the
        # whole history (here the first commit too).
        manifest(src, "0.2.0")
        commit_all(src, "later")
        shallow = pinning(Path(tmp) / "shallow", pinned)
        (shallow / ".git" / "modules" / "vendor").mkdir(parents=True)
        git_tree.git(Path(tmp), "clone", "-q", "--bare", "--depth=1", f"file://{src}",
                     str(shallow / ".git" / "modules" / "vendor" / "sub"))
        repo = shallow / ".git" / "modules" / "vendor" / "sub"
        got = placed_version(shallow)
        count = git_tree.git(repo, "rev-list", "--count", pinned).decode().strip()
        expect("a gitlink a shallow repository lacks is fetched one commit deep", (got, count) == ("0.1.0", "1"),
               (got, count))

        lost = pinning(Path(tmp) / "lost", "1" * 40)
        git_tree.git(Path(tmp), "clone", "-q", "--bare", str(src), str(lost / ".git" / "modules" / "vendor" / "sub"))
        asked: list[tuple[str, str]] = []

        def no_fetch(repo: Path, commit: str) -> str | None:
            asked.append((repo.name, commit))
            return "no network"

        refusals = []
        for root in (lost, pinning(Path(tmp) / "bare", pinned)):
            try:
                placed_version(root, no_fetch)
                refusals.append("")
            except Missing as err:
                refusals.append(str(err))
        expect("a gitlink that cannot be had is named, with its submodule and why",
               refusals == [f"vendor/sub {'1' * 40} is in no repository of the submodule (fetch: no network)",
                            f"vendor/sub {pinned} is in no repository of the submodule (no repository of it "
                            "among the clone's git directories)"]
               and asked == [("sub", "1" * 40)], (refusals, asked))
    print(f"gitlinks selftest: {cases} cases ok")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
