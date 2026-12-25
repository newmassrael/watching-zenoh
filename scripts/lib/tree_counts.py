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
by does not move with the comparison.

    tree_counts.py --selftest
"""

from __future__ import annotations

import collections
import hashlib
import json
import sys
import tempfile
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


# -- selftest -----------------------------------------------------------------------------------------------


def selftest() -> int:
    import git_tree

    ended: list[bool] = []

    def expect(what: str, got: object, want: object) -> None:
        ended.append(got == want)
        if got != want:
            print(f"tree-counts selftest FAIL: {what}: got {got!r}, want {want!r}")

    def counts(**held: dict[str, int]) -> Counts:
        return {f"g/{name}": (of, "write fewer") for name, of in held.items()}

    expect("the counts of the parts are the whole's", merged([counts(a={"x": 1}), counts(a={"x": 1, "y": 1}, b={})]),
           counts(a={"x": 2, "y": 1}, b={}))
    # The store is this selftest's own.
    with tempfile.TemporaryDirectory(prefix="tree-counts-") as scratch:
        def lines(files: dict[str, str], keep: Callable, reads: tuple[str, ...] = ("d", "one"),
                  asks: tuple[str, ...] = ("d/a", "one")) -> Counts:
            tree = git_tree.MemoryTree(files)
            return keep(tree, "p", reads, lambda: counts(a={p: len((tree.text(p) or "").split()) for p in asks}))

        def again(files: dict[str, str], module: str = "tree_counts", **more: tuple[str, ...]) -> tuple[Counts, int]:
            keep = Kept(Path(scratch), module)
            return lines(files, keep, **more), keep.made

        had = {"d/a": "1 2", "one": "1", "d.b": "1"}
        want = counts(a={"d/a": 2, "one": 1})
        expect("a part is counted", again(had), (want, 1))
        expect("and told again", again(had), (want, 0))
        # Red when a part is named by the whole tree, and so counted again for a file it does not read.
        expect("whatever else moved", again({**had, "d.b": "2", "e": "1"}), (want, 0))
        # Red when a part is told of files that are not those it was counted of.
        expect("one of its files moved", again({**had, "d/a": "1"}), (counts(a={"d/a": 1, "one": 1}), 1))
        expect("one was added", again({**had, "d/b": "1"})[1], 1)
        expect("one is gone", again({"d/a": "1 2"}), (counts(a={"d/a": 2, "one": 0}), 1))
        expect("another module's is its own", again(had, "git_tree"), (want, 1))
        # Red when a count that read a file the part does not name is told after that file moved.
        beyond = {"reads": ("one",)}
        expect("a part that reads more than it names is kept", (again(had, **beyond), again(had, **beyond)),
               ((want, 1), (want, 0)))
        moved = {**had, "d/a": "1"}
        expect("by that file too", (again(moved, **beyond), again(moved, **beyond), again(had, **beyond)),
               ((counts(a={"d/a": 1, "one": 1}), 1), (counts(a={"d/a": 1, "one": 1}), 0), (want, 0)))
        # Red when what a pattern matched is taken for the content of files.
        listing = Kept(Path(scratch), "tree_counts")
        for files, n in ((had, 1), ({**had, "d/b": "1"}, 2)):
            tree = git_tree.MemoryTree(files)
            expect("a part that lists what it does not name is counted each time",
                   listing(tree, "q", ("one",), lambda: counts(a={"d": len(tree.glob("d/*"))})), counts(a={"d": n}))
        for bad in ("[1]", '{"counts": 1}', '{"reads": []}', "{"):
            for kept in Path(scratch).glob("*.json"):
                kept.write_text(bad, encoding="utf-8")
            expect(f"the record {bad} is counted over", (again(had), again(had)), ((want, 1), (want, 0)))
        expect("nothing is kept unasked", lines(had, anew), want)
    print(f"tree-counts selftest: {ended.count(True)}/{len(ended)} arm(s) pass")
    return 0 if all(ended) else 1


def main(argv: list[str]) -> int:
    if argv != ["--selftest"]:
        print("usage: tree_counts.py --selftest", file=sys.stderr)
        return 2
    return selftest()


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
