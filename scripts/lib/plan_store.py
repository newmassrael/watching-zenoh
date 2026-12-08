#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4654 (no register item) -- where the planner keeps what it read, for every checkout of a clone.

The planner (`lane_digest.py`, `lane_graph.py`, `preflight_shapes.py`) keeps each analysis,
digest, listing and reading it makes, keyed by the content it read and the reader's code: a record
under a key is the record any checkout would make for it. So the records are kept once for the
clone, in its git common directory (`<common>/wz-plan-store/<rel>`), and a new worktree reads back
what another planned; a products directory (`WZ_ARTIFACT_ROOT`, `artifact_root.py`) is one
checkout's and would start every worktree with none.

`WZ_PLAN_STORE` (an absolute path) names another directory, which a selftest gives a process of
its own so it reads back nothing it did not write. A checkout with no git directory (a tree
unpacked to run its gates) keeps them under its products directory.

    python3 scripts/lib/plan_store.py --selftest
    python3 scripts/lib/plan_store.py <rel>        the directory of <rel>
"""

from __future__ import annotations

import os
import pathlib
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from artifact_root import CHECKOUT, artifact  # noqa: E402

#: The variable that names the directory in place of the clone's.
ENV = "WZ_PLAN_STORE"
#: The directory under the git common directory.
SHARED = "wz-plan-store"


def common_dir(checkout: pathlib.Path) -> pathlib.Path | None:
    """The git common directory of `checkout`, read from its files (no git process): `.git`
    itself, or for a worktree the `commondir` of the directory its `.git` file names. None for
    a checkout with no git directory."""
    dot = checkout / ".git"
    if dot.is_dir():
        return dot
    try:
        line = dot.read_text(encoding="utf-8").strip()
    except OSError:
        return None
    if not line.startswith("gitdir:"):
        return None
    gitdir = pathlib.Path(line[len("gitdir:"):].strip())
    if not gitdir.is_absolute():
        gitdir = checkout / gitdir
    try:
        common = (gitdir / "commondir").read_text(encoding="utf-8").strip()
    except FileNotFoundError:
        return pathlib.Path(os.path.normpath(gitdir))
    except OSError:
        return None
    path = pathlib.Path(common)
    return pathlib.Path(os.path.normpath(path if path.is_absolute() else gitdir / path))


def store(rel: str, env: dict[str, str] | None = None, checkout: pathlib.Path = CHECKOUT) -> pathlib.Path:
    """The directory the planner keeps the records of `rel` in (see the module docstring)."""
    if pathlib.PurePath(rel).is_absolute():
        raise ValueError(f"a store is named relative to the shared directory, got {rel!r}")
    value = (os.environ if env is None else env).get(ENV, "")
    if value:
        root = pathlib.Path(value)
        if not root.is_absolute():
            raise ValueError(f"{ENV} must be an absolute path, got {value!r}")
        return root / rel
    common = common_dir(checkout)
    if common is None:
        return artifact(f"target/{SHARED}/{rel}", env, checkout)
    return common / SHARED / rel


def selftest() -> int:
    failures: list[str] = []

    def expect(ok: bool, what: str) -> None:
        if not ok:
            failures.append(what)

    with tempfile.TemporaryDirectory() as tmp:
        base = pathlib.Path(tmp)
        clone = base / "clone"
        (clone / ".git" / "worktrees" / "w").mkdir(parents=True)
        tree = base / "w"
        tree.mkdir()
        (tree / ".git").write_text(f"gitdir: {clone / '.git' / 'worktrees' / 'w'}\n", encoding="utf-8")
        (clone / ".git" / "worktrees" / "w" / "commondir").write_text("../..\n", encoding="utf-8")
        bare = base / "unpacked"
        bare.mkdir()
        unset: dict[str, str] = {}
        # Red if a clone and its worktree keep their records apart, which starts every worktree
        # with none.
        expect(store("a/b", unset, clone) == store("a/b", unset, tree) == clone / ".git" / SHARED / "a/b",
               "a worktree does not share its clone's store")
        # Red if a products directory moves the store, which is one checkout's.
        expect(store("a", {"WZ_ARTIFACT_ROOT": str(base / "out")}, tree) == clone / ".git" / SHARED / "a",
               "a products directory moved the shared store")
        expect(store("a", {ENV: str(base / "own")}, tree) == base / "own" / "a",
               f"{ENV} does not name the store")
        expect(store("a", unset, bare) == bare / "target" / SHARED / "a",
               "a checkout with no git directory does not keep its records under its products")
        for bad in ({ENV: "rel"},):
            try:
                store("a", bad, tree)
                expect(False, f"a relative {ENV} was accepted")
            except ValueError:
                pass
        try:
            store("/abs", unset, tree)
            expect(False, "an absolute store name was accepted")
        except ValueError:
            pass
    for what in failures:
        print(f"plan_store selftest FAIL: {what}", file=sys.stderr)
    if failures:
        return 1
    print("plan_store selftest: ok")
    return 0


if __name__ == "__main__":
    if sys.argv[1:] == ["--selftest"]:
        sys.exit(selftest())
    if len(sys.argv) == 2 and not sys.argv[1].startswith("-"):
        print(store(sys.argv[1]))
        sys.exit(0)
    print("usage: plan_store.py --selftest | <rel>", file=sys.stderr)
    sys.exit(2)
