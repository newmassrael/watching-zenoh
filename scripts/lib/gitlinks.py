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
caller's state, not the commit's. A clone need not hold every submodule (a pinning repository's
fills only those it builds), nor every commit of one: a gitlink no repository of the clone holds
is read from a bare repository of that submodule in the user's cache (`cache_dir`,
`~/.cache/wz-gitlinks/<path>.git`), fetched there when it lacks it from the URL the commit's own
.gitmodules names: that commit alone, one deep and whole, in one fetch. The clone is never written.

A placing reads much of a submodule's tree (every file below a manifest's directory that decides
the targets cargo discovers: thousands of blobs of `vendor/sce`), and git fetches a blob a partial
clone lacks alone, when it is read: a commit fetched without blobs (`--filter=blob:none`) costs a
fetch per blob read. A filter fits a reader of a few blobs, and no reader here is one. So a commit
is read only from a repository that holds it whole (`whole`, asked without fetching), and one
fetch is the most a gitlink costs; a repository of the clone that holds the commit without its
blobs is passed over, and a cache repository a filtered fetch left is made whole again.

A gitlink that still cannot be had (no URL, a relative one, no cache directory, a fetch that
failed) raises `Missing`, naming it and why: the caller cannot read the commit and says so
(`dll_lanes.py` exits 2). Of each submodule only what cargo reads to load its package graph is
written (`place_graph`, `lane_graph.manifest_inputs`).

`cargo_tree` is a directory holding a commit's files for cargo: the clone itself when its HEAD is
the commit, nothing tracked is modified and every submodule is checked out at its gitlink;
otherwise the commit's tree unpacked (`lane_digest._unpack`) with its submodules placed.

The readers: `dll_lanes.py` (the derivation of a commit's DLL lanes) and `lane_verdicts.py` (the
plan's `cargo_loads`).

    python3 scripts/lib/gitlinks.py --selftest
"""

from __future__ import annotations

import contextlib
import os
import sys
import tempfile
from pathlib import Path
from typing import Callable, Iterator

sys.path.insert(0, str(Path(__file__).resolve().parent))
import git_tree  # noqa: E402
import lane_graph  # noqa: E402

#: How a commit missing from every repository of the clone is fetched into the cache: (the cache's
#: repository of the submodule, the URL the commit's .gitmodules names, the commit) -> why not, or
#: None.
Fetch = Callable[[Path, str, str], "str | None"]
#: The directory under the user's cache that keeps a bare repository per submodule (`cache_dir`).
CACHE = "wz-gitlinks"


class Missing(Exception):
    """A gitlink of the commit is in no repository of the clone and could not be fetched."""


def cache_dir() -> Path | None:
    """Where the submodules' commits the clones lack are kept for every clone of the machine
    (`CACHE` under `$XDG_CACHE_HOME`, by default `~/.cache`), or None without a home."""
    base = os.environ.get("XDG_CACHE_HOME")
    try:
        return (Path(base) if base else Path.home() / ".cache") / CACHE
    except RuntimeError:
        return None


#: The configuration that makes a repository a partial clone: its remote a promisor, from which git
#: fetches each object the repository lacks alone, when read, and the filter a later fetch takes.
PROMISOR_KEYS = frozenset({"remote.origin.promisor", "remote.origin.partialclonefilter", "extensions.partialclone"})


def fetch_commit(repo: Path, url: str, commit: str) -> str | None:
    """Fetch `commit` alone from `url` into the bare repository `repo`, made when missing: one
    commit deep and whole, in one fetch (module docstring), into a repository that is no partial
    clone, so that no read of it fetches again. Why not, or None."""
    try:
        if not (repo / "HEAD").is_file():
            repo.mkdir(parents=True, exist_ok=True)
            git_tree.git(repo, "init", "-q", "--bare")
        remotes = git_tree.git(repo, "remote").decode().split()
        git_tree.git(repo, "remote", "set-url" if "origin" in remotes else "add", "origin", url)
        held = set(git_tree.git(repo, "config", "--local", "--name-only", "--list").decode().split())
        for key in sorted(held & PROMISOR_KEYS):
            git_tree.git(repo, "config", "--local", "--unset-all", key)
        # A repository a filtered fetch left names the commit without its blobs, and a fetch that
        # negotiates is sent nothing for a commit the repository names.
        git_tree.git(repo, "fetch", "--quiet", "--no-tags", "--depth=1", "--refetch", "origin", commit)
    except git_tree.GitError as err:
        return str(err)
    return None


def urls_of(root: Path, commit: str) -> dict[str, str]:
    """{submodule path: URL} as the .gitmodules of `commit` names them; none without one."""
    try:
        said = git_tree.git(root, "config", "--blob", f"{commit}:.gitmodules", "--get-regexp",
                            r"^submodule\..*\.(path|url)$").decode()
    except git_tree.GitError:
        return {}
    paths: dict[str, str] = {}
    urls: dict[str, str] = {}
    for line in said.splitlines():
        key, _, value = line.partition(" ")
        name, _, field = key[len("submodule."):].rpartition(".")
        (paths if field == "path" else urls)[name] = value
    return {paths[n]: urls[n] for n in paths if n in urls}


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


def whole(repo: Path, commit: str) -> bool:
    """Whether `repo` holds `commit` and every object of its tree. A partial clone can hold the
    commit without its blobs, and reading one there fetches it alone. Asked without fetching:
    `rev-list --missing` lists what is missing instead (where `cat-file -e` would fetch it), and
    GIT_NO_LAZY_FETCH says so again to a git that reads it (2.44 on)."""
    try:
        listed = git_tree.git(repo, "rev-list", "--objects", "--no-walk", "--missing=print", commit,
                              env={"GIT_NO_LAZY_FETCH": "1"})
    except git_tree.GitError:
        return False
    return not any(line.startswith(b"?") for line in listed.splitlines())


def holding(repos: list[Path], commit: str) -> Path | None:
    """The first of `repos` that holds `commit` whole (`whole`)."""
    for repo in repos:
        if whole(repo, commit):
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


def place(root: Path, tree, into: Path, fetch: Fetch = fetch_commit, cache: Path | None = None) -> int:
    """Each submodule of `tree` (a commit of the clone at `root`) at its gitlink, placed below
    `into` as far as cargo reads it (module docstring): read from the clone's repository of it that
    holds the commit, else from `cache`'s (`cache_dir` by default), fetched there from the URL the
    commit's .gitmodules names when it lacks it. The clone is never written. The count of files
    placed; `Missing` names a gitlink that cannot be had, and why."""
    placed = 0
    urls: dict[str, str] | None = None
    for path, commit in sorted(tree.gitlinks().items()):
        repo = holding(submodule_repos(root, path), commit)
        if repo is None:
            if urls is None:
                urls = urls_of(root, tree.commit)
            repo = cached(root, path, commit, urls.get(path), cache if cache is not None else cache_dir(), fetch)
        try:
            placed += place_graph(git_tree.GitTree(repo, commit), into / path)
        except git_tree.GitError as err:
            # It was whole when found: only a repository changed since (pruned by another process).
            raise Missing(f"{path} {commit}: its manifests could not be read from {repo}: {err}") from err
    return placed


def cached(root: Path, path: str, commit: str, url: str | None, cache: Path | None, fetch: Fetch) -> Path:
    """The cache's repository of the submodule at `path`, holding `commit` (fetched from `url`
    when it does not), or `Missing` and why."""
    lack = f"{path} {commit} is in no repository of the clone, and"
    if not url:
        raise Missing(f"{lack} the commit's .gitmodules names no url for it")
    if url.startswith(("./", "../")):
        raise Missing(f"{lack} the commit's .gitmodules names it by a relative url ({url})")
    if cache is None:
        raise Missing(f"{lack} there is no cache directory to fetch it into")
    repo = cache / (path.strip("/").replace("/", "-") + ".git")
    if holding([repo] if repo.is_dir() else [], commit) is None:
        why = fetch(repo, url, commit)
        if why is None and holding([repo], commit) is None:
            why = "the fetch did not bring it whole"
        if why is not None:
            raise Missing(f"{lack} fetching it from {url} failed: {why}")
    return repo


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

    def pinning(at: Path, pinned: str, url: str | None = None) -> Path:
        at.mkdir()
        git_tree.git(at, "init", "-q")
        (at / "README.md").write_text("sup\n", encoding="utf-8")
        git_tree.git(at, "add", "README.md")
        if url is not None:
            (at / ".gitmodules").write_text(f'[submodule "vendor/sub"]\n\tpath = vendor/sub\n\turl = {url}\n',
                                            encoding="utf-8")
            git_tree.git(at, "add", ".gitmodules")
        git_tree.git(at, "update-index", "--add", "--cacheinfo", f"160000,{pinned},vendor/sub")
        commit_all(at, "pin", add=False)
        return at

    def version_in(where: Path) -> str:
        got = where / "vendor" / "sub" / "rt" / "Cargo.toml"
        return got.read_text(encoding="utf-8").split('"')[-2] if got.is_file() else ""

    def placed_version(root: Path, cache: Path, fetch: Fetch | None = None) -> str:
        with tempfile.TemporaryDirectory(prefix="wz-gitlinks-selftest-") as into:
            kw = {} if fetch is None else {"fetch": fetch}
            place(root, git_tree.GitTree(root, "HEAD"), Path(into), cache=cache, **kw)
            return version_in(Path(into))

    with tempfile.TemporaryDirectory(prefix="wz-gitlinks-selftest-") as tmp:
        src = Path(tmp) / "src"
        cache = Path(tmp) / "cache"
        src.mkdir()
        git_tree.git(src, "init", "-q")
        # What a host such as GitHub serves: a commit asked by its id, and a fetch without blobs.
        git_tree.git(src, "config", "uploadpack.allowAnySHA1InWant", "true")
        git_tree.git(src, "config", "uploadpack.allowFilter", "true")
        (src / "docs").mkdir()
        (src / "docs" / "big.md").write_text("not read by cargo\n", encoding="utf-8")
        manifest(src, "0.0.1")
        # Beside the manifest, files whose presence decides cargo's targets: a placing reads them too.
        (src / "rt" / "src").mkdir()
        (src / "rt" / "src" / "lib.rs").write_text("pub fn r() {}\n", encoding="utf-8")
        (src / "rt" / "build.rs").write_text("fn main() {}\n", encoding="utf-8")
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
            as_is = where == sup
        expect("a clone at the commit with every submodule at its gitlink is given as it is", as_is)
        manifest(own, "9.9.9")
        commit_all(own, "the work tree's own")
        with cargo_tree(sup, git_tree.GitTree(sup, "HEAD")) as where:
            moved = (where != sup, version_in(where))
        expect("a clone whose submodule is at another commit is not read; the gitlink's commit is placed",
               moved == (True, "0.1.0"), moved)
        expect("a submodule is read at the gitlink from the clone's modules, not from its work tree",
               placed_version(sup, cache) == "0.1.0" and not cache.exists(), placed_version(sup, cache))

        url = f"file://{src}"
        manifest(src, "0.2.0")
        commit_all(src, "later")
        # Every fetch a repository makes from its origin, `src`, served through a program that
        # counts it: the fetch asked for and each fetch git makes alone for an object a partial
        # clone lacks when it is read.
        tally = Path(tmp) / "fetches"
        serve = Path(tmp) / "upload-pack"
        serve.write_text(f'#!/bin/sh\necho fetch >> "{tally}"\nexec git-upload-pack "$@"\n', encoding="utf-8")
        serve.chmod(0o755)

        def served(repo: Path) -> Path:
            git_tree.git(repo, "config", "remote.origin.uploadpack", str(serve))
            return repo

        def fetches() -> int:
            """The fetches counted since the last call."""
            n = len(tally.read_text(encoding="utf-8").splitlines()) if tally.is_file() else 0
            tally.unlink(missing_ok=True)
            return n

        def unread() -> None:
            """Forget the blobs this process has read: one read before is served from memory, and
            the read of a repository whose fetches a case counts would not reach it."""
            git_tree._BLOBS.clear()
            git_tree._TEXTS.clear()

        def partial_clone(repo: Path) -> bool:
            said = git_tree.git(repo, "config", "--local", "--name-only", "--list").decode().split()
            return bool(PROMISOR_KEYS & set(said))

        # A clone that fills only some submodules (a pinning repository's): the gitlink its git
        # directories lack is fetched from the URL the commit's .gitmodules names, into the user's
        # cache, that commit alone, one deep and whole, in one fetch. Red if it is refused for want
        # of a repository of the clone, as the derivation was on 2026-12-10, if the clone's
        # repository that lacks it is written into, if the cache holds history, or if a blob the
        # placing reads is fetched alone (one fetch and one per blob read, with `blob:none`).
        foreign = pinning(Path(tmp) / "foreign", pinned, url)
        kept = cache / "vendor-sub.git"
        git_tree.git(Path(tmp), "init", "-q", "--bare", str(kept))
        git_tree.git(kept, "remote", "add", "origin", url)
        served(kept)
        unread()
        got = (placed_version(foreign, cache), fetches())
        expect("a gitlink no repository of the clone holds is read from the cache, fetched from .gitmodules "
               "in one fetch", got == ("0.1.0", 1), got)
        count = git_tree.git(kept, "rev-list", "--count", pinned).decode().strip()
        expect("the cache holds that commit one deep and whole, and is no partial clone",
               count == "1" and whole(kept, pinned) and not partial_clone(kept), (count, whole(kept, pinned)))

        # A cache repository a filtered fetch left: the commit there, its blobs not. Red if it is
        # read as it is (a fetch per blob read) or fetched again filtered.
        left = Path(tmp) / "left" / "vendor-sub.git"
        git_tree.git(Path(tmp), "init", "-q", "--bare", str(left))
        git_tree.git(left, "remote", "add", "origin", url)
        git_tree.git(served(left), "fetch", "-q", "--no-tags", "--depth=1", "--filter=blob:none", "origin", pinned)
        stale = (whole(left, pinned), partial_clone(left), fetches())
        unread()
        got = (placed_version(foreign, left.parent), fetches(), whole(left, pinned), partial_clone(left))
        expect("a cache repository holding the commit without its blobs is made whole in one fetch",
               stale == (False, True, 1) and got == ("0.1.0", 1, True, False), (stale, got))

        # A repository of the clone that holds the commit without its blobs (a partial clone of
        # the submodule) is passed over for the cache's, which holds it whole. Red if it is read:
        # each blob read there is fetched alone from its origin.
        thin = pinning(Path(tmp) / "thin", pinned, url)
        mods = thin / ".git" / "modules" / "vendor" / "sub"
        git_tree.git(Path(tmp), "clone", "-q", "--bare", "--filter=blob:none", url, str(mods))
        served(mods)
        fetches()
        unread()
        got = (placed_version(thin, cache, lambda *_: "no network"), fetches(), whole(mods, pinned))
        expect("a repository of the clone holding the commit without its blobs is not read",
               got == ("0.1.0", 0, False), got)
        late = pinning(Path(tmp) / "late", pinned, url)
        (late / ".git" / "modules" / "vendor").mkdir(parents=True)
        (early / ".git" / "modules" / "vendor" / "sub").rename(late / ".git" / "modules" / "vendor" / "sub")
        held = late / ".git" / "modules" / "vendor" / "sub"
        asked: list[tuple[str, str, str]] = []

        def no_fetch(repo: Path, url_: str, commit: str) -> str | None:
            asked.append((repo.name, url_, commit))
            return "no network"
        unread()
        got = (placed_version(late, cache, no_fetch), fetches())
        expect("a gitlink the cache holds is read from it again, with no fetch, and the clone is not written",
               got == ("0.1.0", 0) and asked == [] and holding([held], pinned) is None, (got, asked))

        refusals = []
        for root in (pinning(Path(tmp) / "lost", "1" * 40, url), pinning(Path(tmp) / "unnamed", pinned),
                     pinning(Path(tmp) / "relative", pinned, "../sub.git")):
            try:
                placed_version(root, Path(tmp) / "fresh", no_fetch)
                refusals.append("")
            except Missing as err:
                refusals.append(str(err))
        try:
            placed_version(pinning(Path(tmp) / "gone", pinned, f"file://{tmp}/no-such-repo"), Path(tmp) / "fresh")
            refusals.append("")
        except Missing as err:
            refusals.append(str(err).split(" failed: ")[0])
        expect("a gitlink that cannot be had is named, with its submodule and why",
               refusals == [f"vendor/sub {'1' * 40} is in no repository of the clone, and fetching it from {url} "
                            "failed: no network",
                            f"vendor/sub {pinned} is in no repository of the clone, and the commit's .gitmodules "
                            "names no url for it",
                            f"vendor/sub {pinned} is in no repository of the clone, and the commit's .gitmodules "
                            "names it by a relative url (../sub.git)",
                            f"vendor/sub {pinned} is in no repository of the clone, and fetching it from "
                            f"file://{tmp}/no-such-repo"]
               and asked == [("vendor-sub.git", url, "1" * 40)], (refusals, asked))
    print(f"gitlinks selftest: {cases} cases ok")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
