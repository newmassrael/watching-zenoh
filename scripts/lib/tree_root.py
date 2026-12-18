#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a build root outside the checkout is named by the tree it builds.

A lane that builds the checkout into a directory outside it (a root in the machine's cache) names
that directory by the identity of the tree it builds, never by the checkout's path. One path holds
many trees: every bx slot of a repository runs at the same path, and a worktree changes branch in
place. Cargo judges a path dependency fresh by modification times, and a file carries the time it
was written into its slot, so in a root another tree built at the same path an edit older than
that build is judged built: a build script runs with the other tree's inputs, or not at all. A
root named by the tree holds builds of that tree alone, whatever the times say.

    tree_root.py --identity --tree TREE                      the identity of TREE
    tree_root.py --claim --base BASE --tree TREE [--keep N] [--budget STORE]
                                                             claim the root of TREE under BASE
    tree_root.py --selftest

The identity (`identity`) is a sha256, read without writing to the repository, of: the HEAD
tree; each file the working tree changes against it (`git diff HEAD --name-only`) and each
untracked file that is not ignored, by path, content and executable bit; and the same for every
checked-out submodule under its path, an uninitialised one by the commit its gitlink names. The
path of the tree is no part of it, and neither are the times. Ignored files are no part of it
either: they are products, or settings of one machine.

The protocol, the same from Python (`held`) and from a shell (Layer Ero in scripts/run-ci.sh):

1. claim (`claim`, `--claim`): under the lock of `BASE/.lock`, make `BASE/<identity>`, set its
   time to now, and retire every root beyond the `keep` used last (the claimed one counts); the
   base carries bx's empty mark `.bx-keyed-by-tree`, so bx does not report its builds as one path's;
2. take an exclusive `flock` of the root directory and hold it while the root is used;
3. check that the locked directory is still the one at its path; when it is not, claim again.

A claim that names its base's row of the machine's cache table (`--budget`, scripts/lib/cache_budget.py)
then holds the base to that row's budget and window, under the same locks, sparing the root claimed.

A root is retired only by a claimer that took its lock without waiting, so a root in use is never
retired; the one race left, a root retired between 1 and 2, is what 3 catches. Two runs of one
tree wait for each other in 2 rather than write one target at once. Retiring renames the root to
`BASE/.gone-<name>-<pid>` under the base's lock and deletes it once that lock is let go, so a
claim never waits for a large tree to be deleted; a `.gone-` that a run left when it died is
deleted by the next claim. A name of 12 hex digits is a root of the path-keyed layout this
replaces, and is retired by the same rule.

Exit 0 on success, 2 on a usage error or a tree it cannot name.
"""

from __future__ import annotations

import argparse
import contextlib
import fcntl
import hashlib
import io
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Iterator

sys.path.insert(0, str(Path(__file__).resolve().parent))

import cache_budget  # noqa: E402
from git_tree import Fixture, GitError, git  # noqa: E402

#: The name of a root: the identity of the tree it builds.
ROOT_NAME = re.compile(r"[0-9a-f]{64}")
#: The name of a root of the layout keyed by the checkout's path, retired as any other.
PATH_KEYED_NAME = re.compile(r"[0-9a-f]{12}")
GONE = ".gone-"
LOCK = ".lock"
#: bx's mark of a directory whose builds are named by their tree (bx-agent `holdings::KEYED_BY_TREE`):
#: a target at or below a directory holding this empty file is not a build that many trees share
#: at one path, which bx's disk walk otherwise reports (`DiskOnePathBuild`).
KEYED_BY_TREE = ".bx-keyed-by-tree"
#: Roots kept by default, the claimed one among them: the tree built now and the one before it,
#: so a run of either again finds its build.
DEFAULT_KEEP = 2
CLAIM_TRIES = 3

#: git reads the tree without taking the index lock or refreshing the index on disk.
_READ_ONLY = {"GIT_OPTIONAL_LOCKS": "0"}


class Unusable(Exception):
    """The tree cannot be named, or the base cannot hold its root."""


def _record(h: "hashlib._Hash", kind: str, path: str, data: bytes) -> None:
    for part in (kind.encode(), path.encode("utf-8", "surrogateescape"), data):
        h.update(len(part).to_bytes(8, "big"))
        h.update(part)


def _content(path: Path) -> bytes:
    """What a build reads of one path: a link's target, a file's bytes and executable bit."""
    try:
        st = path.lstat()
    except FileNotFoundError:
        return b"absent"
    if stat.S_ISLNK(st.st_mode):
        return b"link\0" + os.fsencode(os.readlink(path))
    if stat.S_ISREG(st.st_mode):
        digest = hashlib.sha256()
        with path.open("rb") as f:
            for block in iter(lambda: f.read(1 << 20), b""):
                digest.update(block)
        return (b"exec\0" if st.st_mode & 0o111 else b"file\0") + digest.digest()
    return b"other"


def _paths(raw: bytes) -> list[str]:
    return sorted(p.decode("utf-8", "surrogateescape") for p in raw.split(b"\0") if p)


def _feed(h: "hashlib._Hash", repo: Path, prefix: str) -> None:
    try:
        head = git(repo, "rev-parse", "--verify", "--quiet", "HEAD^{tree}", env=_READ_ONLY).strip()
    except GitError as e:
        raise Unusable(f"{repo} has no commit to name its tree by: {e}") from e
    _record(h, "head", prefix, head)
    changed = git(repo, "diff", "HEAD", "--name-only", "-z", "--no-renames", "--ignore-submodules=all",
                  env=_READ_ONLY)
    for rel in _paths(changed):
        _record(h, "changed", prefix + rel, _content(repo / rel))
    untracked = git(repo, "ls-files", "-z", "--others", "--exclude-standard", env=_READ_ONLY)
    for rel in _paths(untracked):
        _record(h, "untracked", prefix + rel, _content(repo / rel))
    for record in git(repo, "ls-files", "-z", "-s", env=_READ_ONLY).split(b"\0"):
        if not record.startswith(b"160000 "):
            continue
        meta, rel_bytes = record.split(b"\t", 1)
        rel = rel_bytes.decode("utf-8", "surrogateescape")
        if (repo / rel / ".git").exists():
            _feed(h, repo / rel, prefix + rel + "/")
        else:
            _record(h, "gitlink", prefix + rel, meta.split()[1])


def identity(tree: Path) -> str:
    """The identity of the tree checked out at `tree` (see the module docstring)."""
    h = hashlib.sha256()
    _feed(h, Path(tree), "")
    return h.hexdigest()


def _inside(path: Path, tree: Path) -> bool:
    for p in {Path(os.path.normpath(path)), Path(os.path.realpath(path))}:
        for t in {Path(os.path.normpath(tree)), Path(os.path.realpath(tree))}:
            if p == t or t in p.parents:
                return True
    return False


def _same(fd: int, path: Path) -> bool:
    """Whether the directory open as `fd` is the one at `path`."""
    held = os.fstat(fd)
    try:
        there = os.stat(path)
    except FileNotFoundError:
        return False
    return (held.st_dev, held.st_ino) == (there.st_dev, there.st_ino)


def _retire(base: Path, own: str, keep: int) -> list[Path]:
    """Under the base's lock: rename every root beyond the `keep` used last whose lock is free, and
    return them with the `.gone-` directories a run left, to be deleted once the lock is let go."""
    gone: list[Path] = []
    roots: list[tuple[int, str]] = []
    with os.scandir(base) as entries:
        for entry in entries:
            if not entry.is_dir(follow_symlinks=False):
                continue
            if entry.name.startswith(GONE):
                gone.append(Path(entry.path))
            elif entry.name != own and (ROOT_NAME.fullmatch(entry.name) or PATH_KEYED_NAME.fullmatch(entry.name)):
                roots.append((entry.stat(follow_symlinks=False).st_mtime_ns, entry.name))
    roots.sort(reverse=True)
    for _, name in roots[max(keep - 1, 0):]:
        fd = os.open(base / name, os.O_RDONLY | os.O_DIRECTORY)
        try:
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                continue
            away = base / f"{GONE}{name}-{os.getpid()}"
            os.rename(base / name, away)
            gone.append(away)
        finally:
            os.close(fd)
    return gone


def claim(base: Path, name: str, keep: int = DEFAULT_KEEP, budget: str | None = None) -> Path:
    """Step 1 of the protocol: the root `base/name`, made and timed now, the old roots retired, and
    the base held to the row `budget` of the machine's cache table where one is named."""
    if not ROOT_NAME.fullmatch(name):
        raise ValueError(f"{name!r} is not the identity of a tree")
    if keep < 1:
        raise ValueError(f"keep must be at least 1, got {keep}")
    if budget is not None:
        cache_budget.row(budget)
    base = Path(base)
    base.mkdir(parents=True, exist_ok=True)
    (base / KEYED_BY_TREE).touch(exist_ok=True)
    root = base / name
    fd = os.open(base / LOCK, os.O_RDWR | os.O_CREAT, 0o644)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        root.mkdir(exist_ok=True)
        os.utime(root)
        gone = _retire(base, name, keep)
    finally:
        os.close(fd)
    for path in gone:
        shutil.rmtree(path, ignore_errors=True)
    if budget is not None:
        cache_budget.prune(budget, base, spare=[root])
    return root


def _base_for(base: Path, tree: Path) -> Path:
    if not base.is_absolute():
        raise Unusable(f"the base of the roots must be an absolute path, got {str(base)!r}")
    if _inside(base, tree):
        raise Unusable(f"the base of the roots {base} is inside the tree {tree}, which a root must stay out of")
    return base


@contextlib.contextmanager
def held(base: Path, tree: Path, keep: int = DEFAULT_KEEP, budget: str | None = None) -> Iterator[Path]:
    """The root of `tree` under `base`, claimed (`claim`) and locked for the body of the `with`."""
    base = _base_for(Path(base), Path(tree))
    name = identity(Path(tree))
    for _ in range(CLAIM_TRIES):
        root = claim(base, name, keep, budget)
        try:
            fd = os.open(root, os.O_RDONLY | os.O_DIRECTORY)
        except FileNotFoundError:
            continue
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            if _same(fd, root):
                yield root
                return
        finally:
            os.close(fd)
    raise Unusable(f"the root {base / name} was retired under each of {CLAIM_TRIES} claims")


# ---------------------------------------------------------------------------------------------
# Self-test


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"tree_root selftest: {name} FAILED {detail}")
        cases += 1

    files = {"a.txt": "a\n", "src/b.rs": "fn b() {}\n", ".gitignore": "out/\n"}
    with Fixture() as one, Fixture() as two:
        one.commit(files)
        two.commit(files)
        first = identity(one.root)
        # Red if the tree's path enters the identity: two checkouts of one tree are one tree.
        expect("one tree at two paths has one identity", identity(two.root) == first, (first, identity(two.root)))
        expect("the identity names a root", bool(ROOT_NAME.fullmatch(first)), first)
        edited = one.root / "a.txt"
        edited.write_text("A\n", encoding="utf-8")
        expect("a working edit is another tree", identity(one.root) != first)
        edited.write_text("a\n", encoding="utf-8")
        os.utime(edited, ns=(1, 1))
        # Red if a time enters the identity: the bytes are the tree, the time a slot wrote them is not.
        expect("an edit undone is the tree again, whatever its time", identity(one.root) == first)
        edited.chmod(0o755)
        expect("an executable bit is part of the tree", identity(one.root) != first)
        edited.chmod(0o644)
        (one.root / "out").mkdir()
        (one.root / "out" / "product").write_text("x", encoding="utf-8")
        expect("an ignored file is no part of the tree", identity(one.root) == first)
        (one.root / "new.txt").write_text("n\n", encoding="utf-8")
        with_new = identity(one.root)
        expect("an untracked file is part of the tree", with_new != first)
        (one.root / "new.txt").write_text("m\n", encoding="utf-8")
        expect("an untracked file is read by its content", identity(one.root) not in (first, with_new))
        (one.root / "new.txt").unlink()
        (one.root / "src" / "b.rs").unlink()
        expect("a removed file is another tree", identity(one.root) != first)
        git(one.root, "checkout", "-q", "--", "src/b.rs")
        expect("the checkout restored is the tree again", identity(one.root) == first)

        sub_commit = git(two.root, "rev-parse", "HEAD").decode().strip()
        one.commit({}, {"vendor/sub": sub_commit})
        bare = identity(one.root)
        git(one.root, "clone", "-q", str(two.root), str(one.root / "vendor" / "sub"))
        checked_out = identity(one.root)
        # Red if a checked-out submodule is read by its gitlink alone.
        expect("a checked-out submodule is read as a tree of its own", checked_out != bare)
        (one.root / "vendor" / "sub" / "a.txt").write_text("sub edit\n", encoding="utf-8")
        expect("an edit inside a submodule is another tree", identity(one.root) != checked_out)
        shutil.rmtree(one.root / "vendor" / "sub")
        (one.root / "vendor" / "sub").mkdir()
        expect("an uninitialised submodule is read by its gitlink", identity(one.root) == bare)
        one.commit({}, {"vendor/sub": "1" * 40})
        expect("another gitlink is another tree", identity(one.root) != bare)

    with tempfile.TemporaryDirectory(prefix="wz-tree-root-") as tmp:
        empty = Path(tmp) / "empty"
        empty.mkdir()
        git(empty, "init", "-q")
        try:
            identity(empty)
            refused = False
        except Unusable:
            refused = True
        expect("a repository with no commit has no identity", refused)

        base = Path(tmp) / "base"
        names = [f"{i:x}" * 64 for i in (1, 2, 3)]
        for n, name in enumerate(names[:2]):
            claim(base, name, keep=3)
            os.utime(base / name, ns=(n * 10**9, n * 10**9))
        legacy = base / "0123456789ab"
        legacy.mkdir()
        os.utime(legacy, ns=(5 * 10**8, 5 * 10**8))
        other = base / "not-a-root"
        other.mkdir()
        left = base / f"{GONE}{'4' * 64}-1"
        (left / "deep").mkdir(parents=True)
        root = claim(base, names[2], keep=2)
        present = sorted(p.name for p in base.iterdir() if p.name not in (LOCK, KEYED_BY_TREE))
        # Red if the claimed root is not kept, more than `keep` roots stay, or anything not named
        # as a root is removed.
        expect("a claim keeps the roots used last and retires the rest, a path-keyed one among them",
               root == base / names[2] and present == sorted([names[1], names[2], "not-a-root"]), present)
        expect("a claim leaves its root timed now", (base / names[2]).stat().st_mtime > 10**9)
        mark = base / KEYED_BY_TREE
        # Red if the base does not carry bx's mark, or carries it with content bx does not ask for.
        expect("a claim marks its base as keyed by the tree for bx",
               mark.is_file() and mark.stat().st_size == 0, sorted(p.name for p in base.iterdir()))

        busy = base / names[1]
        fd = os.open(busy, os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            os.utime(busy, ns=(0, 0))
            claim(base, names[0], keep=1)
            # Red if a root whose lock is held is retired: a build is running in it.
            expect("a root in use is never retired", busy.is_dir() and not (base / names[2]).exists(),
                   sorted(p.name for p in base.iterdir()))
            expect("the lock still held is the root at its path", _same(fd, busy))
            os.rename(busy, base / "moved")
            expect("a root renamed away is not the one at its path", not _same(fd, busy))
            busy.mkdir()
            expect("a root made again at the path is not the one held", not _same(fd, busy))
        finally:
            os.close(fd)
        for bad in ("A" * 64, "1" * 12, "../" + "1" * 61):
            try:
                claim(base, bad)
                refused = False
            except ValueError:
                refused = True
            expect(f"a claim of {bad!r} is refused", refused)
        try:
            claim(base, names[0], keep=0)
            refused = False
        except ValueError:
            refused = True
        expect("a claim that keeps nothing is refused", refused)

        budgeted = Path(tmp) / "budgeted"
        idle, recent = (claim(budgeted, n, keep=3) for n in names[:2])
        then = idle.stat().st_mtime - 3 * 86400
        os.utime(idle, (then, then))
        mine = claim(budgeted, names[2], keep=3, budget="ro-tree")
        # Red if a claim that names its row does not hold the base to it: a root idle past the
        # row's window goes though `keep` would keep it; one used now and the one claimed stay.
        expect("a claim that names its budget lets go of a root idle past the row's window",
               not idle.exists() and recent.exists() and mine.exists(), sorted(p.name for p in budgeted.iterdir()))
        try:
            claim(budgeted, "5" * 64, keep=3, budget="no-such-store")
            refused = False
        except KeyError:
            refused = True
        expect("a claim that names a row the table does not have is refused before it claims",
               refused and not (budgeted / ("5" * 64)).exists())

    with Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-tree-root-") as tmp:
        fx.commit(files)
        base = Path(tmp) / "roots"
        with held(base, fx.root) as root:
            expect("held gives the root named by the tree", root == base / identity(fx.root), root)
            fd = os.open(root, os.O_RDONLY | os.O_DIRECTORY)
            try:
                try:
                    fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    locked = False
                except BlockingIOError:
                    locked = True
            finally:
                os.close(fd)
            # Red if `held` gives the root without holding its lock for the body.
            expect("held holds the root's lock for its body", locked)
        for bad_base in (fx.root / "roots", Path("relative/roots")):
            try:
                with held(bad_base, fx.root):
                    pass
                refused = False
            except Unusable:
                refused = True
            expect(f"a base {bad_base} inside the tree or relative is refused", refused)
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = main(["--claim", "--base", str(base), "--tree", str(fx.root)])
        expect("--claim prints the root held names", (code, out.getvalue()) == (0, f"{base / identity(fx.root)}\n"),
               (code, out.getvalue()))
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = main(["--identity", "--tree", str(fx.root)])
        expect("--identity prints the identity", (code, out.getvalue()) == (0, identity(fx.root) + "\n"))
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            code = main(["--claim", "--base", str(fx.root / "inside"), "--tree", str(fx.root)])
        expect("--claim of a base inside the tree exits 2", code == 2 and not (fx.root / "inside").exists(),
               err.getvalue())

    print(f"tree_root selftest: {cases} cases pass")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--identity", action="store_true", help="print the identity of --tree")
    mode.add_argument("--claim", action="store_true", help="claim the root of --tree under --base and print it")
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--tree", type=Path, help="the checkout whose tree is built")
    ap.add_argument("--base", type=Path, help="the directory that holds the roots (absolute, outside --tree)")
    ap.add_argument("--keep", type=int, default=DEFAULT_KEEP, help=f"roots kept, the claimed one among them "
                    f"(default {DEFAULT_KEEP})")
    ap.add_argument("--budget", metavar="STORE", help="the base's row of the machine's cache table "
                    "(scripts/lib/cache_budget.py), which the claim holds it to")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.tree is None or (args.claim and args.base is None):
        ap.error("--identity reads --tree; --claim reads --tree and --base")
    if args.keep < 1:
        ap.error(f"--keep must be at least 1, got {args.keep}")
    try:
        if args.identity:
            print(identity(args.tree))
            return 0
        base = _base_for(args.base, args.tree)
        print(claim(base, identity(args.tree), args.keep, args.budget))
        return 0
    except (Unusable, GitError, OSError, KeyError, ValueError) as e:
        print(f"tree_root: {e.args[0] if isinstance(e, KeyError) and e.args else e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
