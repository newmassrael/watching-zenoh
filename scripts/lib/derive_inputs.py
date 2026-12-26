#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a derivation of a commit's DLL lanes reads of the commit,
declared, and the commit's projection onto it, by which a derivation is kept
(docs/design/derive-content-addressed.md).

## The defect

A derivation (`dll_lanes.derive`) was kept by the commit's whole tree id, so a commit that moved
nothing it reads (a ledger round, a record under docs/) was derived again, minutes of analyses, and
nothing said what it read: its key could not be narrower than the tree.

## The declaration

`DECLARATION` (`git_tree.Declaration`) names what a derivation reads of the commit, measured with
`dll_lanes.py --check` (which derives a commit on its projection, keeps every read outside the
declaration, and compares the answer with the whole tree's):

- `CONTENT`, the paths whose bytes it reads: every Rust source (an analysis scans the sources of
  each package a lane builds for its test-only modules and `include!`, `lane_graph.test_free`),
  every manifest, lock, toolchain pin and cargo configuration (the package graph of every workspace), `.gitmodules` (the submodules' URLs), the
  crates and the generated sources (the closure's files, their test-only modules and `include!`),
  the scripts and the workflows (the lanes and their analyses), the profiles and the Kconfig
  sources with `deploy/wz-config.toml`, and `bx.toml`, whose tool entry places the pinned
  kconfiglib that resolves a profile (the DLL's builds); and what the listers of the parted lanes
  (`runci_plan.PARTED_LANES`, each a process run in a checkout of the tree, which no guard sees)
  read outside those: `deploy/upstream_parity.json` and `deploy/mutation_ratchet.json`.
- `PRESENCE`, the paths whose presence alone it reads: every path, since the analyses list the
  whole tree (a directory a script names, the root a walk covers).
- every gitlink, by its commit.

## The projection and the key

`projection(root, commit)` is the commit's path table less what the declaration does not name: a
`CONTENT` path (a gitlink, a symbolic link) with its object, a path present alone with the empty
blob. Its tree id is computed from the path table alone (no blob is read), so the key is had
before anything is fetched or derived. `write` makes the projection's objects and its commit
(`git update-index` into an index of its own, `write-tree`, `commit-tree` with
`FIXTURE_COMMIT_ENV`, so one projection is one commit on every machine) inside the caller's
object scope (`git_tree.objects_beside`); a derivation runs on that commit, and its reader is held
to the declaration (`git_tree.guarded`).

`key(tree, reader)` is `<projection tree id>-<reader hash's first 16 digits>`: the contract a
pinning repository's watcher reads a derivation by (the design, section 4.2).

    python3 scripts/lib/derive_inputs.py --selftest
"""

from __future__ import annotations

import subprocess
import sys
import tempfile
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import git_tree  # noqa: E402

CONTENT = (
    "**/*.rs",
    "**/Cargo.toml",
    "**/Cargo.lock",
    "**/rust-toolchain",
    "**/rust-toolchain.toml",
    "**/.cargo/**",
    ".gitmodules",
    "crates/**",
    "out/**",
    "scripts/**",
    ".github/**",
    "configs/**",
    "deploy/Kconfig",
    "deploy/Kconfig.*",
    "deploy/wz-config.toml",
    "bx.toml",
    "deploy/upstream_parity.json",
    "deploy/mutation_ratchet.json",
)
PRESENCE = ("**",)
DECLARATION = git_tree.Declaration(CONTENT, PRESENCE)
#: The object every path present alone holds in a projection.
EMPTY_BLOB = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
MESSAGE = "a projection of a commit onto what its derivation reads\n"
#: The modes whose object a projection keeps whatever the declaration says: a gitlink is its
#: commit, and a symbolic link's target is no file's bytes.
KEPT_MODES = ("160000", "120000")


class Projection(NamedTuple):
    #: the commit projected
    source: str
    #: the projection's tree id
    tree: str
    #: {path: entry} of the projection
    entries: dict[str, git_tree.Entry]


def project(root: Path, commit: str, declaration: git_tree.Declaration = DECLARATION) -> Projection:
    """The projection of `commit` of the repository at `root` onto `declaration` (module
    docstring), its tree id computed, nothing written."""
    full = git_tree._ls(git_tree.git(root, "ls-tree", "-r", "-z", "--full-tree", commit))
    entries: dict[str, git_tree.Entry] = {}
    for path, entry in full.items():
        if entry.mode in KEPT_MODES or declaration.reads(path):
            entries[path] = entry
        elif declaration.lists(path):
            entries[path] = git_tree.Entry(entry.mode, "blob", EMPTY_BLOB)
    return Projection(commit, git_tree._tree_id(entries), entries)


def key(tree: str, reader: str) -> str:
    """The key a derivation of the projection `tree` by the reader whose hash is `reader` is kept
    by (module docstring)."""
    return f"{tree}-{reader[:16]}"


def _git_in(root: Path, args: list[str], data: bytes, env: dict[str, str] | None = None) -> str:
    done = subprocess.run(["git", "-C", str(root), *args], input=data, capture_output=True,
                          env={**git_tree.repo_env(root), **(env or {})}, check=False)
    if done.returncode != 0:
        raise git_tree.GitError(f"git {' '.join(args)} in {root} failed (rc={done.returncode}): "
                                f"{done.stderr.decode('utf-8', 'replace').strip()}")
    return done.stdout.decode().strip()


def write(root: Path, projection: Projection, given: bytes = b"") -> str:
    """The commit of `projection`, its objects written where the caller's object scope of `root`
    writes (`git_tree.objects_beside`), `given` among them, which the projection has where the commit
    holds other bytes; GitError when git cannot, or when the tree git writes is not the one computed."""
    if _git_in(root, ["hash-object", "-w", "--stdin"], given) != git_tree.blob_id(given):
        raise git_tree.GitError("git hashes a blob otherwise than this module")
    with tempfile.TemporaryDirectory(prefix="wz-derive-index-") as tmp:
        index = {"GIT_INDEX_FILE": str(Path(tmp) / "index")}
        records = b"".join(f"{e.mode} {e.oid}\t".encode() + p.encode("utf-8", "surrogateescape") + b"\0"
                           for p, e in sorted(projection.entries.items()))
        _git_in(root, ["update-index", "-z", "--index-info"], records, index)
        tree = _git_in(root, ["write-tree"], b"", index)
    if tree != projection.tree:
        raise git_tree.GitError(f"the projection of {projection.source} is tree {tree} in git, {projection.tree} "
                                "computed")
    return _git_in(root, ["commit-tree", tree, "-m", MESSAGE.strip()], b"", git_tree.FIXTURE_COMMIT_ENV)


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"derive_inputs selftest: {name} FAILED {detail}")
        cases += 1

    decl = git_tree.Declaration(("crates/**", "**/Cargo.toml"), ("**",))
    with git_tree.Fixture() as fx:
        base = {"crates/a/Cargo.toml": "[package]\n", "crates/a/src/lib.rs": "fn a() {}\n",
                "docs/n.md": "one\n", "Cargo.toml": "[workspace]\n"}
        first = fx.commit(base, {"vendor/sub": "1" * 40})
        docs = fx.commit({"docs/n.md": "two\n"})
        added = fx.commit({"docs/m.md": "new\n"})
        source = fx.commit({"crates/a/src/lib.rs": "fn b() {}\n"})
        p = {c: project(fx.root, c, decl) for c in (first, docs, added, source)}
        e = p[first].entries
        # Red if a path present alone keeps its bytes, a declared path loses them, or a gitlink is
        # dropped: the key would move with what is not read, or not move with what is.
        expect("a projection keeps a read path's object, a gitlink, and gives a path present alone the empty blob",
               e["docs/n.md"].oid == EMPTY_BLOB and e["crates/a/src/lib.rs"].oid != EMPTY_BLOB
               and e["vendor/sub"].oid == "1" * 40 and set(e) == {*base, "vendor/sub"}, e)
        expect("a commit that moves only the bytes of a path present alone has the same projection",
               p[docs].tree == p[first].tree, (p[docs].tree, p[first].tree))
        expect("a path added or a read path moved gives another projection",
               len({p[first].tree, p[added].tree, p[source].tree}) == 3)
        narrow = project(fx.root, first, git_tree.Declaration(("crates/**",)))
        expect("a path the declaration does not name is not in the projection",
               set(narrow.entries) == {"crates/a/Cargo.toml", "crates/a/src/lib.rs", "vendor/sub"}, narrow.entries)
        with tempfile.TemporaryDirectory(prefix="wz-derive-objects-") as objects:
            loose = git_tree.git(fx.root, "count-objects").decode()
            with git_tree.objects_beside(fx.root, Path(objects)):
                made = write(fx.root, p[first])
                again = write(fx.root, p[docs])
                tree = git_tree.GitTree(fx.root, made)
                said = (tree.tree, tree.text("crates/a/src/lib.rs"), tree.read("docs/n.md"), tree.gitlinks())
                entry = {"a.rs": git_tree.Entry("100644", "blob", git_tree.blob_id(b"given\n"))}
                bare = write(fx.root, Projection(first, git_tree._tree_id(entry), entry), b"given\n")
                read = git_tree.GitTree(fx.root, bare).text("a.rs")
            # Red if git writes another tree than the one computed, if the projection's commit
            # differs between two commits of one projection, or if it lands in the repository.
            expect("a written projection is the tree computed, read through the scope, one commit for one tree",
                   said == (p[first].tree, "fn a() {}\n", b"", {"vendor/sub": "1" * 40}) and made == again, said)
            # Red if what a projection holds in a file's place is not written, and its commit cannot be read.
            expect("what the projection gives in a file's place is read of its commit", read == "given\n", read)
            expect("a written projection's objects stay out of the repository's own store",
                   git_tree.git(fx.root, "count-objects").decode() == loose)
    expect("the key is the projection's tree and the reader's first 16 digits",
           key("a" * 40, "b" * 64) == "a" * 40 + "-" + "b" * 16)
    print(f"derive_inputs selftest: {cases} cases ok")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    from pathlib import Path

    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
