#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- how a gate counts what a tree owes, and how a count is kept.

A module that counts has `counted(tree, keep)` over a tree of `git_tree.py` and gives its `Counts`;
`held_counts.py` compares those of a landing with main's. Two trees of one push differ in a few files,
and main's tip is a landing counted before, so a count is made in PARTS, each a function of the files it
names, and a part is kept (`Kept`) by the content of those files and by the source of the module and of
every module of scripts/lib it imports. A part that read a file it did not name is kept by that file too.

This module holds what the counting modules share and nothing that compares, so what a kept part is named
by does not move with the comparison. Its arms are in the selftest of `held_counts.py`.
"""

from __future__ import annotations

import collections
import hashlib
import json
import sys
from pathlib import Path
from typing import Callable, Iterable

LIB = Path(__file__).resolve().parent
sys.path.insert(0, str(Path(__file__).resolve().parent))

#: What a gate says of its counts where it was asked of one tree.
NO_BASE = "one tree has no base to compare a count with: a landing is held to main's (scripts/lib/held_counts.py)"

#: By a count's name, what holds it with how many each holds, and what a change does in place of raising it.
Counts = dict[str, tuple[dict[str, int], str]]

#: Gives a part's counts: the tree, the part's name, the files and directories it reads ("" is the whole
#: tree), and what counts it.
Keep = Callable[[object, str, tuple[str, ...], Callable[[], Counts]], Counts]


def tallied(names: Iterable[str]) -> dict[str, int]:
    """How many times each name stands in `names`."""
    return dict(collections.Counter(names))


def merged(parts: Iterable[Counts]) -> Counts:
    """The counts of the whole a tree's parts are."""
    out: Counts = {}
    for part in parts:
        for name, (held, repair) in part.items():
            whole = out.setdefault(name, ({}, repair))[0]
            for holder, n in held.items():
                whole[holder] = whole.get(holder, 0) + n
    return out


def anew(_tree: object, _part: str, _reads: tuple[str, ...], make: Callable[[], Counts]) -> Counts:
    """A `Keep` that keeps nothing."""
    return make()


def code_of(module: str) -> str:
    """The digest of what decides how `module` counts: its source, that of each module of scripts/lib it
    imports at any depth, and the interpreter."""
    from changed_gate_selftests import LIB_PREFIX, import_closure

    def read(rel: str) -> str:
        return (LIB / rel.removeprefix(LIB_PREFIX)).read_text(encoding="utf-8")

    siblings = {LIB_PREFIX + path.name for path in LIB.glob("*.py")}
    said = hashlib.sha256(f"tree-counts 1\0{sys.version}".encode())
    for rel in sorted(import_closure(f"{LIB_PREFIX}{module}.py", read, siblings)):
        said.update(f"\0{rel}\0{read(rel)}".encode())
    return said.hexdigest()


def content(tree, reads: tuple[str, ...]) -> str:
    """What `tree` holds at the paths `reads` names, by git's names."""
    said: list[str] = []
    for named in reads:
        at = [named] if named and named in tree.entries else tree.under(named)
        said.append(f"{named}:")
        said += [f"{entry.mode} {entry.oid} {path}" for path in at for entry in [tree.entries[path]]]
    return "\n".join(said)


class Kept:
    """A `Keep` for one module: a part whose files a tree holds as they were counted is told again from
    `store`. A record is a part's `counts`, or, where making them read files past those that name the
    record, the `reads` that name the one that has them."""

    def __init__(self, store: Path, module: str) -> None:
        self.store = store
        self.code = code_of(module)
        self.parts = 0
        self.made = 0

    def _at(self, tree, part: str, reads: tuple[str, ...]) -> Path:
        said = f"{self.code}\0{part}\0{content(tree, reads)}"
        return self.store / f"{hashlib.sha256(said.encode('utf-8', 'surrogateescape')).hexdigest()}.json"

    def _told(self, tree, part: str, reads: tuple[str, ...]) -> tuple[Counts | None, tuple[str, ...]]:
        """The counts kept, None where they are to be made, and the files known to decide them."""
        import plan_store

        while True:
            try:
                told = json.loads(plan_store.read_text(self._at(tree, part, reads)))
                if "counts" in told:
                    return {name: (dict(held), repair) for name, (held, repair) in told["counts"].items()}, reads
                more = tuple(told["reads"])
            except (OSError, ValueError, TypeError, AttributeError, KeyError):
                return None, reads  # none is kept, or none that reads: it is counted, and written over
            if not set(more) > set(reads):
                return None, reads
            reads = more

    def _write(self, path: Path, record: dict) -> None:
        import plan_store

        try:
            plan_store.write_text(path, json.dumps(record))
        except OSError:
            pass  # a store that cannot be written costs the count again

    def __call__(self, tree, part: str, reads: tuple[str, ...], make: Callable[[], Counts]) -> Counts:
        import git_tree

        self.parts += 1
        told, reads = self._told(tree, part, reads)
        if told is not None:
            return told
        self.made += 1
        globs = tuple(glob for named in reads for glob in ((named, f"{named}/**") if named else ("**",)))
        with git_tree.guarded(tree.tree, git_tree.Declaration(globs), record=True) as guard:
            counts = make()
        if guard.asked["glob"] or guard.asked["under"]:
            return counts  # what a pattern matches is no file's content
        if guard.asked["read"]:
            more = reads + tuple(sorted(guard.asked["read"]))
            self._write(self._at(tree, part, reads), {"reads": more})
            reads = more
        self._write(self._at(tree, part, reads), {"counts": counts})
        return counts
