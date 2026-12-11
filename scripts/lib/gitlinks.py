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
is read from the machine's one store of them (`store`, `~/.cache/wz-gitlinks/store.git`),
fetched there when it lacks it from the URL the commit's own .gitmodules names. The clone is never
written.

A placing writes what cargo reads to load a submodule's package graph (`place_graph`): the bytes
of its manifests, locks, toolchain pins and cargo configurations (`lane_graph.graph_file`), and
the presence alone of the paths that decide the targets cargo discovers, each written empty. So it
reads a few blobs of a submodule, not thousands, and a repository is read when it holds the
commit's trees and those blobs (`readable`, asked without fetching). git fetches an object a
partial clone lacks alone, when it is read; no repository is read for a blob it lacks, and the
store is no partial clone, so no read fetches.

The store fetches a commit in two fetches at most: the commit and its trees, no blob
(`fetch_trees`), kept by a ref of its own (`REFS`) so that nothing prunes it and every later
fetch offers it as a `have` (a new pin brings only the trees that moved); then the blobs a
placing reads that it lacks, by their ids, in one fetch (`fetch_blobs`). A commit it holds
costs no fetch. Its fetches move no remote-tracking ref (`fetch_ref_gate.py`).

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
import hashlib
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Callable, Iterator, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import git_tree  # noqa: E402
import lane_graph  # noqa: E402

#: The directory under the user's cache that holds the store (`cache_dir`).
CACHE = "wz-gitlinks"
#: The machine's one repository of the submodules' commits the clones lack (`store`).
STORE = "store.git"
#: The store's refs, one per commit fetched below its remote's name (module docstring).
REFS = "refs/wz-gitlinks"
#: Asked of a repository whose reads must not fetch: git reads it from 2.44 on.
NO_LAZY_FETCH = {"GIT_NO_LAZY_FETCH": "1"}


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


def remote_of(url: str) -> str:
    """The store's remote for `url`, named by the URL's hash: one URL is one remote."""
    return "u" + hashlib.sha256(url.encode("utf-8")).hexdigest()[:16]


def store(cache: Path) -> Path:
    """The store under `cache`, made when missing: bare, and never collected by git on its own,
    since it holds commits without the blobs no placing reads, which a repack cannot pack."""
    repo = cache / STORE
    if not (repo / "HEAD").is_file():
        repo.mkdir(parents=True, exist_ok=True)
        git_tree.git(repo, "init", "-q", "--bare")
        git_tree.git(repo, "config", "gc.auto", "0")
    return repo


def unpromise(repo: Path) -> None:
    """Make `repo` no partial clone: a fetch with a filter makes its remote a promisor, from which
    git then fetches each object the repository lacks alone, when it is read."""
    held = git_tree.git(repo, "config", "--local", "--name-only", "--list").decode().split()
    for key in sorted(set(held)):
        if key == "extensions.partialclone" or (key.startswith("remote.")
                                                and key.endswith((".promisor", ".partialclonefilter"))):
            git_tree.git(repo, "config", "--local", "--unset-all", key)


def fetch_trees(repo: Path, url: str, commit: str) -> str | None:
    """Fetch `commit` and its trees, no blob, from `url` into the store `repo`, in one fetch kept
    by a ref of its own (module docstring). Why not, or None."""
    remote = remote_of(url)
    try:
        git_tree.git(repo, "config", f"remote.{remote}.url", url)
        git_tree.git(repo, "fetch", "--quiet", "--refmap=", "--no-tags", "--no-write-fetch-head", "--depth=1",
                     "--filter=blob:none", remote, f"+{commit}:{REFS}/{remote}/{commit}")
        unpromise(repo)
    except git_tree.GitError as err:
        return str(err)
    return None


def fetch_blobs(repo: Path, url: str, oids: list[str]) -> str | None:
    """Fetch the blobs `oids` from `url` into the store `repo`, by their ids, in one fetch. Why
    not, or None."""
    remote = remote_of(url)
    try:
        git_tree.git(repo, "config", f"remote.{remote}.url", url)
        # No haves: the store holds the commits whose trees name these blobs, and a host takes a
        # have for every object it reaches, so a negotiated fetch is sent none of them.
        done = subprocess.run(["git", "-C", str(repo), "-c", "fetch.negotiationAlgorithm=noop", "fetch",
                               "--quiet", "--refmap=", "--no-tags",
                               "--no-write-fetch-head", "--stdin", remote],
                              input="".join(f"{oid}\n" for oid in oids).encode(), capture_output=True,
                              env=git_tree.repo_env(repo), check=False)
        if done.returncode != 0:
            return f"git fetch of {len(oids)} blob(s) failed (rc={done.returncode}): " \
                   + done.stderr.decode("utf-8", "replace").strip()
        unpromise(repo)
    except git_tree.GitError as err:
        return str(err)
    return None


class Fetch(NamedTuple):
    """How the store fetches what it lacks of a commit (module docstring): `trees(store, url,
    commit)` and `blobs(store, url, oids)`, each why not, or None."""

    trees: Callable[[Path, str, str], "str | None"]
    blobs: Callable[[Path, str, list[str]], "str | None"]


def network() -> Fetch:
    """The fetches from the remotes the commit's .gitmodules names, over git."""
    return Fetch(fetch_trees, fetch_blobs)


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


def _listed(repo: Path, commit: str, *args: str) -> list[bytes] | None:
    """`rev-list --objects` of `commit` alone in `repo`, each object it lacks listed `?<id>`
    and not fetched (where `cat-file -e` would fetch it); None when `repo` lacks the commit."""
    try:
        return git_tree.git(repo, "rev-list", "--objects", "--no-walk", "--missing=print", *args, commit,
                            env=NO_LAZY_FETCH).splitlines()
    except git_tree.GitError:
        return None


def has_trees(repo: Path, commit: str) -> bool:
    """Whether `repo` holds `commit` and every tree of it, asked without fetching."""
    listed = _listed(repo, commit, "--filter=blob:none")
    return listed is not None and not any(line.startswith(b"?") for line in listed)


def graph_blobs(subtree) -> set[str]:
    """The blobs a placing of `subtree` reads (`place_graph`)."""
    paths, _links = lane_graph.manifest_inputs(subtree)
    return {subtree.entries[p].oid for p in paths
            if lane_graph.graph_file(p) and subtree.entries[p].kind == "blob"}


def lacked(repo: Path, commit: str) -> set[str] | None:
    """The blobs a placing of `commit` reads that `repo` lacks; None when it lacks the commit or
    a tree of it. Asked without fetching."""
    if not has_trees(repo, commit):
        return None
    listed = _listed(repo, commit)
    held = {line.split(b" ")[0].decode() for line in listed or [] if not line.startswith(b"?")}
    return graph_blobs(git_tree.GitTree(repo, commit)) - held


def readable(repo: Path, commit: str) -> bool:
    """Whether a placing of `commit` reads `repo` without a fetch (`lacked`)."""
    return lacked(repo, commit) == set()


def place_graph(subtree, into: Path) -> int:
    """Write below `into` what cargo reads of `subtree` to load its package graph and nothing
    else (`lane_graph.manifest_inputs`): the bytes of its manifests, locks, toolchain pins and
    cargo configurations (`lane_graph.graph_file`), and each path that decides which targets cargo
    discovers, empty, since cargo reads only that it is there; the count written."""
    paths, _links = lane_graph.manifest_inputs(subtree)
    written = 0
    for path in sorted(paths):
        entry = subtree.entries.get(path)
        if entry is None or entry.kind != "blob":
            continue
        data = subtree.read(path) if lane_graph.graph_file(path) else b""
        if data is None:
            continue
        dest = into / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)
        written += 1
    return written


def place(root: Path, tree, into: Path, fetch: Fetch | None = None, cache: Path | None = None) -> int:
    """Each submodule of `tree` (a commit of the clone at `root`) at its gitlink, placed below
    `into` as far as cargo reads it (module docstring): read from the clone's repository of it that
    holds what a placing reads, else from the store under `cache` (`cache_dir` by default),
    fetched there by `fetch` (`network` by default) from the URL the commit's .gitmodules names when
    it lacks it. The clone is never written. The count of files placed; `Missing` names a gitlink that cannot be had, and why."""
    placed = 0
    urls: dict[str, str] | None = None
    for path, commit in sorted(tree.gitlinks().items()):
        repo = next((r for r in submodule_repos(root, path) if readable(r, commit)), None)
        if repo is None:
            if urls is None:
                urls = urls_of(root, tree.commit)
            repo = stored(path, commit, urls.get(path), cache if cache is not None else cache_dir(),
                          fetch or network())
        try:
            placed += place_graph(git_tree.GitTree(repo, commit), into / path)
        except git_tree.GitError as err:
            # It held what a placing reads when found: only a repository changed since.
            raise Missing(f"{path} {commit}: its manifests could not be read from {repo}: {err}") from err
    return placed


def stored(path: str, commit: str, url: str | None, cache: Path | None, fetch: Fetch) -> Path:
    """The store under `cache`, holding what a placing of `commit` reads (its trees, then the
    blobs it lacks, each fetched from `url` when it does not), or `Missing` and why."""
    lack = f"{path} {commit} is in no repository of the clone, and"
    if not url:
        raise Missing(f"{lack} the commit's .gitmodules names no url for it")
    if url.startswith(("./", "../")):
        raise Missing(f"{lack} the commit's .gitmodules names it by a relative url ({url})")
    if cache is None:
        raise Missing(f"{lack} there is no cache directory to fetch it into")
    try:
        repo = store(cache)
    except (git_tree.GitError, OSError) as err:
        raise Missing(f"{lack} the store under {cache} cannot be made: {err}") from err
    if not has_trees(repo, commit):
        why = fetch.trees(repo, url, commit)
        if why is None and not has_trees(repo, commit):
            why = "the fetch did not bring its trees"
        if why is not None:
            raise Missing(f"{lack} fetching it from {url} failed: {why}")
    want = lacked(repo, commit) or set()
    if want:
        why = fetch.blobs(repo, url, sorted(want))
        if why is None and lacked(repo, commit):
            why = "the fetch did not bring the blobs a placing reads"
        if why is not None:
            raise Missing(f"{lack} fetching its manifests from {url} failed: {why}")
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
def cargo_tree(root: Path, tree, fetch: Fetch | None = None) -> Iterator[Path]:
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

    # What a submodule gives the tree: what cargo reads of its graph, the target files empty, and
    # nothing else. Red if a target file's bytes are read: a placing would read thousands of blobs.
    sub = git_tree.MemoryTree({"rt/Cargo.toml": '[package]\nname = "rt"\nversion = "0.1.0"\n',
                               "rt/src/lib.rs": "pub fn r() {}\n", "rt/build.rs": "fn main() {}\n",
                               "docs/big.md": "not read\n", "tools/x.py": "print()\n"}, {})
    with tempfile.TemporaryDirectory(prefix="wz-gitlinks-selftest-") as tmp:
        placed = place_graph(sub, Path(tmp) / "vendor" / "sub")
        listed = {str(p.relative_to(tmp)): p.read_text(encoding="utf-8")
                  for p in sorted(Path(tmp).rglob("*")) if p.is_file()}
    expect("a submodule's manifests are placed, its target files empty, its other files not",
           placed == 3 and listed == {"vendor/sub/rt/Cargo.toml": '[package]\nname = "rt"\nversion = "0.1.0"\n',
                                      "vendor/sub/rt/build.rs": "", "vendor/sub/rt/src/lib.rs": ""},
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
            place(root, git_tree.GitTree(root, "HEAD"), Path(into), fetch, cache)
            return version_in(Path(into))

    with tempfile.TemporaryDirectory(prefix="wz-gitlinks-selftest-") as tmp:
        src = Path(tmp) / "src"
        cache = Path(tmp) / "cache"
        src.mkdir()
        git_tree.git(src, "init", "-q")
        # What a host such as GitHub serves: an object asked by its id, and a fetch without blobs.
        git_tree.git(src, "config", "uploadpack.allowAnySHA1InWant", "true")
        git_tree.git(src, "config", "uploadpack.allowFilter", "true")
        (src / "docs").mkdir()
        (src / "docs" / "big.md").write_text("not read by cargo\n", encoding="utf-8")
        manifest(src, "0.0.1")
        # Beside the manifest, files whose presence decides cargo's targets.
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
        later = commit_all(src, "later")
        # Every fetch from `src`, served through a program that counts it: each fetch asked for and
        # each git makes alone for an object a partial clone lacks when it is read.
        tally = Path(tmp) / "fetches"
        serve = Path(tmp) / "upload-pack"
        serve.write_text(f'#!/bin/sh\necho fetch >> "{tally}"\nexec git-upload-pack "$@"\n', encoding="utf-8")
        serve.chmod(0o755)
        kept = cache / STORE

        def served(repo: Path, remote: str) -> Path:
            git_tree.git(repo, "config", f"remote.{remote}.uploadpack", str(serve))
            return repo

        def fetches() -> int:
            """The fetches counted since the last call."""
            n = len(tally.read_text(encoding="utf-8").splitlines()) if tally.is_file() else 0
            tally.unlink(missing_ok=True)
            return n

        def received() -> int:
            """The objects the store holds in its packs: a fetch keeps each pack it is sent
            (`transfer.unpackLimit` 1), so an object sent twice is counted twice."""
            said = git_tree.git(kept, "count-objects", "-v").decode()
            return sum(int(line.split()[-1]) for line in said.splitlines()
                       if line.startswith(("count:", "in-pack:")))

        def unread() -> None:
            """Forget the blobs this process has read: one read before is served from memory, and
            the read of a repository whose fetches a case counts would not reach it."""
            git_tree._BLOBS.clear()
            git_tree._TEXTS.clear()

        def partial_clone(repo: Path) -> bool:
            said = git_tree.git(repo, "config", "--local", "--name-only", "--list").decode().split()
            return any(k == "extensions.partialclone" or k.endswith(".promisor") for k in said)

        # A clone that fills only some submodules (a pinning repository's): the gitlink its git
        # directories lack is fetched into the machine's store from the URL the commit's
        # .gitmodules names, its trees and then the blobs a placing reads. Red if a placing fetches
        # more than twice, the store holds history or is a partial clone, or a second pin is sent
        # the trees the first brought (here docs/ and rt/src/).
        foreign = pinning(Path(tmp) / "foreign", pinned, url)
        served(store(cache), remote_of(url))
        git_tree.git(kept, "config", "transfer.unpackLimit", "1")
        unread()
        got = (placed_version(foreign, cache), fetches(), received())
        expect("a gitlink no repository of the clone holds is read from the store, fetched from .gitmodules in "
               "two fetches: the commit with its trees, and the one blob a placing reads", got == ("0.1.0", 2, 6), got)
        count = git_tree.git(kept, "rev-list", "--count", pinned).decode().strip()
        expect("the store keeps that commit by a ref of its own, one deep, and is no partial clone",
               count == "1" and not partial_clone(kept) and readable(kept, pinned)
               and git_tree.git(kept, "rev-parse", f"{REFS}/{remote_of(url)}/{pinned}").decode().strip() == pinned,
               (count, partial_clone(kept)))
        moved_on = pinning(Path(tmp) / "moved-on", later, url)
        unread()
        got = (placed_version(moved_on, cache), fetches(), received() - 6)
        expect("a second pin is sent the commit, the trees that moved and the blob a placing reads, no more",
               got == ("0.2.0", 2, 4), got)

        # A store a tree fetch left (the blob fetch failed): the blobs alone are fetched, once.
        third = pinning(Path(tmp) / "third", pinned + "", url)
        manifest(src, "0.3.0")
        latest = commit_all(src, "latest")
        cut = pinning(Path(tmp) / "cut", latest, url)
        unread()
        try:
            placed_version(cut, cache, Fetch(fetch_trees, lambda *_: "no network"))
            first_try = ""
        except Missing as err:
            first_try = str(err).split(" failed: ")[-1]
        unread()
        got = (first_try, fetches(), placed_version(cut, cache), fetches(), placed_version(third, cache), fetches())
        expect("a store holding a commit's trees without the blobs a placing reads fetches those alone",
               got == ("no network", 1, "0.3.0", 1, "0.1.0", 0), got)

        # A repository of the clone that holds the commit without its blobs (a partial clone of
        # the submodule) is passed over for the store, which holds what a placing reads. Red if it
        # is read: each blob read there is fetched alone from its origin.
        thin = pinning(Path(tmp) / "thin", pinned, url)
        mods = thin / ".git" / "modules" / "vendor" / "sub"
        git_tree.git(Path(tmp), "clone", "-q", "--bare", "--filter=blob:none", url, str(mods))
        served(mods, "origin")
        fetches()
        unread()
        nothing = Fetch(lambda *_: "no network", lambda *_: "no network")
        got = (placed_version(thin, cache, nothing), fetches(), readable(mods, pinned))
        expect("a repository of the clone holding the commit without the blobs a placing reads is not read",
               got == ("0.1.0", 0, False), got)
        late = pinning(Path(tmp) / "late", pinned, url)
        (late / ".git" / "modules" / "vendor").mkdir(parents=True)
        (early / ".git" / "modules" / "vendor" / "sub").rename(late / ".git" / "modules" / "vendor" / "sub")
        held = late / ".git" / "modules" / "vendor" / "sub"
        asked: list[tuple[str, str, str]] = []

        def no_trees(repo: Path, url_: str, commit: str) -> str | None:
            asked.append((repo.name, url_, commit))
            return "no network"

        refused = Fetch(no_trees, lambda *_: "no network")
        unread()
        got = (placed_version(late, cache, refused), fetches())
        expect("a gitlink the store holds is read from it again, with no fetch, and the clone is not written",
               got == ("0.1.0", 0) and asked == [] and not readable(held, pinned), (got, asked))

        refusals = []
        for root in (pinning(Path(tmp) / "lost", "1" * 40, url), pinning(Path(tmp) / "unnamed", pinned),
                     pinning(Path(tmp) / "relative", pinned, "../sub.git")):
            try:
                placed_version(root, Path(tmp) / "fresh", refused)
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
               and asked == [(STORE, url, "1" * 40)], (refusals, asked))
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
