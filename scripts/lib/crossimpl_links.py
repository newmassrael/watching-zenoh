#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the foreign adjudicators of Layer A4 (`[A4-9]`), held by name.

    crossimpl_links.py --check       the record against the tests of the tree
    crossimpl_links.py --write       writes it whole from them, the lost links left out
    crossimpl_links.py --file        adds the links it lacks, refusing while one is lost: what the
                                     landing queue derives on a candidate (bx.toml, crossimpl-links)
    crossimpl_links.py --selftest

## What it holds

A link is an atom and a test that a foreign implementation answers it through: a `wz-proves:` claim
of a kind whose foreign class the test's own call graph reaches (`crossimpl_corpus.py`). An atom is
proven or not by one bit, so the loss of one of its several witnesses moves nothing there; the record
is what sees it. `RECORD` is a row table (`row_table.py`) of one row a link, `"<atom> <file under
crates/>::<test>" = ""`.

The audit accepts a claim by more than that (the atom is in the inventory, is built, and is in the
binary's features), and each claim it does not accept is its own failure. So a link is read here from
the tests alone, and the two agree on a tree the audit passes.

## The verdict

* A listed link no test gives is red, and named: its test is gone, claims the atom no more, or reaches
  no such implementation. A test retired on purpose takes its rows out in the same commit, which is
  where the loss is said. --file refuses it too, so it returns at the queue and never reddens main.
* A link the record lacks is printed and is not red: the claim that made it is a line of the same
  diff, and the landing files its row. No item writes one.

## Why names, and who writes them

The record was a count, red both ways. Two branches that each added a witness wrote the same new
number, which merges without a conflict and is one short, and a branch that forgot it left main red
for whoever ran the lane next, with no word of which link moved. Rows of two branches merge as the
two facts they are. Filed by the landing, a witness is held from the landing that brings it; filed by
hand, one added and lost in between would have gone unseen.

The action that files reads the record it writes, so it is not cached, and no other action may read
the record: bx would run this one before it (`derive_outputs_gate.py`, `chain_findings`). That is why
the record is under docs/ and not beside the tables of deploy/.
"""

from __future__ import annotations

import sys
from pathlib import Path
from typing import Iterable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import crossimpl_corpus as corpus  # noqa: E402 -- after the path insert
import row_table  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
RECORD = Path("docs/crossimpl/links.toml")
FILE_RUN = "python3 -I scripts/lib/crossimpl_links.py --file"
CRATES = "crates/"


class Link(NamedTuple):
    atom: str
    #: the test's file from the repository's root, and its name
    file: str
    test: str

    @property
    def key(self) -> str:
        return f"{self.atom} {self.file.removeprefix(CRATES)}::{self.test}"


def links(files: Iterable[corpus.CorpusFile]) -> list[Link]:
    """The links of the corpus: its claims whose kind's foreign class the test itself reaches."""
    return [Link(atom, cf.path.relative_to(ROOT).as_posix(), t.name)
            for cf in files for t in cf.tests for atom, kind, _partial in t.claims
            if corpus.KIND_CLASS[kind] & cf.classes & t.classes]


def render(old: str, links: Iterable[Link]) -> str:
    """The record of these links, under the old one's header and with its rows' comments."""
    table = row_table.parse(old)
    notes = {row.key: row.comments for row in table.rows}
    keys = sorted({link.key for link in links})
    return row_table.render(row_table.Table(table.header, tuple(row_table.Row(k, "", notes.get(k, ())) for k in keys)))


def judge(text: str, links: Iterable[Link]) -> tuple[list[str], list[str]]:
    """(the listed links that were not measured, the measured ones that are not listed)."""
    listed = row_table.parse(text).values()
    measured = {link.key for link in links}
    return sorted(set(listed) - measured), sorted(measured - set(listed))


def report(text: str | None, links: Iterable[Link]) -> tuple[bool, list[str]]:
    """Whether the record holds, and what to print of it."""
    if text is None:
        return False, [f"FAIL [A4-9] no record at {RECORD}"]
    try:
        gone, new = judge(text, links)
    except row_table.Malformed as err:
        return False, [f"FAIL [A4-9] {RECORD} is no row table: {err}"]
    out = []
    if gone:
        out += [f"FAIL [A4-9] {len(gone)} listed foreign witness(es) no test gives now:", *(f"    - {k}" for k in gone),
                "    The test is gone, claims the atom no more, or reaches no implementation of the claim's kind.",
                f"    A test retired on purpose takes its rows out of {RECORD} in the same commit."]
    if new:
        out += [f"  {len(new)} foreign witness(es) the landing will list:", *(f"    + {k}" for k in new)]
    return not gone, out


def filed(text: str | None, found: list[Link]) -> tuple[str | None, list[str]]:
    """(the record with the links it lacks, or None while a listed one is lost, what to print)."""
    held, said = report(text, found)
    return render(text or "", found) if held else None, said


def run(mode: str, root: Path = ROOT) -> int:
    path = root / RECORD
    text = path.read_text(encoding="utf-8") if path.is_file() else None
    found = links(corpus.scan_all())
    if not found:
        print("FAIL [A4-9] the corpus gives no foreign witness", file=sys.stderr)
        return 1
    if mode == "--write":
        path.write_text(render(text or "", found), encoding="utf-8")
        return 0
    new, said = filed(text, found)
    print("\n".join([*said, f"  FOREIGN WITNESSES [A4-9]: {len({link.key for link in found})} of the tests' claims"]))
    if new is None:
        return 1
    if mode == "--file" and new != text:
        path.write_text(new, encoding="utf-8")
    return 0


def selftest() -> None:
    a = Link("codec-hello", "crates/t/tests/a.rs", "reads")
    b = Link("codec-init-body", "crates/t/tests/a.rs", "reads")
    c = Link("codec-hello", "crates/t/tests/b.rs", "refuses")
    empty = "# links\n\n"
    text = render(empty, [c, a, a])
    assert text == ('# links\n\n"codec-hello t/tests/a.rs::reads" = ""\n"codec-hello t/tests/b.rs::refuses" = ""\n'), text
    assert report(text, [a, c]) == (True, []), report(text, [a, c])

    # Red if one witness of an atom that keeps another goes unseen.
    held, said = report(text, [c])
    assert not held and "    - codec-hello t/tests/a.rs::reads" in said, said
    # One that moved to another test is the loss of the first and a new one.
    moved = a._replace(test="reads_again")
    held, said = report(text, [moved, c])
    assert not held and any(x.startswith("    + ") and x.endswith("::reads_again") for x in said), said
    # A new one is said and is not red.
    held, said = report(text, [a, b, c])
    assert held and said[1:] == ["    + codec-init-body t/tests/a.rs::reads"], said

    # What the landing files: the new one's row, and nothing while one is lost.
    assert filed(text, [a, b, c])[0] == render(text, [a, b, c])
    assert filed(text, [a, c])[0] == text
    assert filed(text, [b, c])[0] is None and filed(None, [a])[0] is None

    # A claim is a link where its own test reaches the kind's implementation, not only its file.
    cf = corpus.CorpusFile(ROOT / a.file)
    cf.classes = {"codec"}
    for name, classes in ((a.test, {"codec"}), ("alone", set())):
        t = corpus.TestFn(name, 1)
        t.claims, t.classes = [(a.atom, "wz->pico", True), (a.atom, "wz->pico", False)], classes
        cf.tests.append(t)
    assert set(links([cf])) == {a}, links([cf])

    # What two branches each added merges to both, where a count written twice merged to one.
    ours, theirs = render(text, [a, b, c]), render(text, [a, c, moved])
    merged = row_table.merge_tables(text, ours, theirs)
    assert judge(merged, [a, b, c, moved]) == ([], []), merged

    # A row's note stays with it, and a record that is none is red.
    noted = text.replace('"codec-hello t/tests/b.rs', '\n# the only one\n"codec-hello t/tests/b.rs')
    assert "# the only one\n" in render(noted, [b, c]), render(noted, [b, c])
    for wrong in (None, "x"):
        assert not report(wrong, [a])[0], wrong


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    if len(sys.argv) != 2 or sys.argv[1] not in ("--check", "--write", "--file", "--selftest"):
        print("usage: crossimpl_links.py --check | --write | --file | --selftest", file=sys.stderr)
        sys.exit(2)
    if sys.argv[1] != "--selftest":
        sys.exit(run(sys.argv[1]))
    selftest()
    print("crossimpl-links selftest: OK")
