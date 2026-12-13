#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the foreign adjudicators of Layer A4 (`[A4-9]`), held by name.

    crossimpl_links.py --selftest
    bash scripts/audit-crossimpl-proof.sh            judges the record, with the rest of Layer A4
    bash scripts/audit-crossimpl-proof.sh --write    writes it from the links the audit measured

## What it holds

A link is an atom and a test that a foreign implementation answers it through: a `wz-proves:` claim
the audit accepted (`crossimpl_audit.py`). An atom is proven or not by one bit, so the loss of one of
its several witnesses moves nothing there; the record is what sees it. `RECORD` is a row table
(`row_table.py`) of one row a link, `"<atom> <file under crates/>::<test>" = ""`.

## The verdict

* A listed link the audit did not measure is red, and named: its test is gone, claims the atom no
  more, or is refused by another of the audit's rules. A test retired on purpose takes its rows out
  in the same commit, which is where the loss is said.
* A measured link the record lacks is printed and is not red. The claim that made it is a line of
  the same diff, so nothing is left to declare; until `--write` lists it, its loss is not seen.

## Why names

The record was a count, red both ways. Two branches that each added a witness wrote the same new
number, which merges without a conflict and is one short, and a branch that forgot it left main red
for whoever ran the lane next, with no word of which link moved. Rows of two branches merge as the
two facts they are.
"""

from __future__ import annotations

import sys
from pathlib import Path
from typing import Iterable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import row_table  # noqa: E402 -- after the path insert

RECORD = "deploy/crossimpl-links.toml"
WRITE = "bash scripts/audit-crossimpl-proof.sh --write"
CRATES = "crates/"


class Link(NamedTuple):
    atom: str
    #: the test's file from the repository's root, and its name
    file: str
    test: str

    @property
    def key(self) -> str:
        return f"{self.atom} {self.file.removeprefix(CRATES)}::{self.test}"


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
    try:
        gone, new = judge(text or "", links)
    except row_table.Malformed as err:
        return False, [f"FAIL [A4-9] {RECORD} is no row table: {err}"]
    out = []
    if gone:
        out += [f"FAIL [A4-9] {len(gone)} listed foreign witness(es) no test gives now:", *(f"    - {k}" for k in gone),
                "    The test is gone, claims the atom no more, or another rule above refuses the claim.",
                f"    A test retired on purpose takes its rows out of {RECORD} in the same commit."]
    if new:
        out += [f"  {len(new)} foreign witness(es) not listed yet ({WRITE}):", *(f"    + {k}" for k in new)]
    return not gone, out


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
    if sys.argv[1:] != ["--selftest"]:
        print(f"usage: crossimpl_links.py --selftest; `{WRITE}` writes the record", file=sys.stderr)
        sys.exit(2)
    selftest()
    print("crossimpl-links selftest: OK")
