#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a row table: a registry kept as data, one row a line, read by every program
that reads it through this module.

## Why a table is data

Two registries this tree's changes grow side by side were code: the legs of
`nondefault-tests-gate.sh` (a bash array whose rows ran over many lines) and the `OFF_AXIS` and
`AXIS_REACHABLE` rows of `feature_public_surface_census.py` (python dicts, a package's features
in one set and their reasons in one sentence). Two changes that each add a leg at one place, a
feature to one leg or one package, or a clause to one package's sentence met as one text conflict
though no row of theirs conflicts, and five programs read the bash array with five parsers. A row
table keeps each fact on a line of its own under a key, so two changes meet in one line only when
they change the same fact, and a program reads it with `parse`.

## The format

A row table is a TOML document of one shape, which `tomllib` reads as a flat table of strings:

    # the header: comment lines, ended by the first blank line

    # a comment is kept with the row below it
    "<key>" = "<value>"

* A row is one line, `"<key>" = "<value>"`, both TOML basic strings. A key holds no `"`, no
  backslash and no control character, and neither starts nor ends with a space; a value escapes
  a backslash and a `"` and holds no control character.
* The rows are sorted by key, in code point order, and no key is there twice.
* The comment lines directly above a row are that row's. A row with comments follows a blank
  line and a row without follows the row before it, so the text is the one `render` writes of
  its rows, and an edit that does not keep that form is refused where it is made, not merged.
* The header is the comment lines before the first blank line.

What a key and a value mean is the table's: `legs` reads `LEGS_TABLE`, and the census reads
`SURFACE_TABLE` itself.

## Merging a table by its rows

`--merge O A B [P]` is a git merge driver (`%O %A %B %P`). It merges the three copies key by
key: a row is its value and its comments, and of the ancestor's, our and their copy of a row
(each possibly absent) it takes the one side changed, or the one both sides agree on. A row both
sides changed differently, a row one side changed and the other removed, and a header both sides
changed differently are refused, and so is a leg of one name both sides added with other tokens:
merged row by row it would be one leg neither side wrote, and the other test run lost. The merged rows are then read as the table at P is read
(`legs` for `LEGS_TABLE`, `grouped` for `SURFACE_TABLE`), so a token row left without its leg
is refused too. A refused merge leaves git's text merge of the three copies in A, conflict
markers and all, and exits 1, so the path stays unmerged as it would with no driver.

Two changes that each add a leg, a token to one leg, a feature or a clause to one package merge
with no conflict, because each is a row of its own: that is what the form is for. What a merge
cannot judge (a feature the merged manifests no longer declare, a leg whose test moved) is judged
by the readers' own checks on the merged tree.

`.gitattributes` names the driver `wz-row-table` for these tables; git config keeps a driver's
command, so each clone registers it once
with `python3 scripts/lib/merge_drivers.py --install`, which registers each merge bx.toml
declares: its command, then
`|| { [ $? -eq 2 ] && git merge-file --marker-size=%L %A %O %B; }`.

%L is the size of the conflict markers git asks the merge for. Where a history has two merge
bases, git first merges the bases into one, and asks that inner merge for markers two longer than
the outer merge's, so the conflicts it leaves stay inside the outer conflict's ancestor part, where
a reader of the outer regions (`merge_keeps_parents_gate.py`) finds them closed at their own
size. A text merge this driver leaves is written at that size.

git runs the program of our side's tree, and one from before --merge or --marker-size existed
refuses the argument with status 2 and writes nothing: the second half then gives that merge git's
text merge. --merge itself ends 0 or 1, never 2. The landing queue's integrator installs the driver from
`[land.merge.row-table]` of bx.toml.

## Tables of one line a row

A table of `LINE_TABLES` is a file of comment lines, a line that names the columns where the table
has one, and one line a row, whose key its `LineShape` says: its first cells between tabs, or its
first word. A comment above a row, past the head, is the row's. Its readers are its own; what is
here is its merge, by
the same driver. `merge_lines` takes each row from the side that added, changed or removed it: rows
that stand side by side are no conflict. A row both sides changed differently, one that one side
changed and the other removed, and a head both changed differently are refused; lines each side only
added to the head's comments are both kept, as a row's notes are. Where every copy
holds its rows in key order so does the merge; elsewhere a row the other side added goes after the
row before it on its side. A person decides what a refused row says: a digest of retired-scripts.tsv
says its port was read against that text, and no program writes it. `doc_rows.py` merges the rows
of the notes' Markdown tables with `merge_lines` too.

Every tracked `.tsv` file is a table of `LINE_TABLES` or a row of `UNKEYED_TSV`, which says why its
rows have no key, and git merges each table by this driver. `--check` reads the names and the merge
of each from git (`undriven`): two lanes that each added a row to a table nobody had listed met in it
as a text conflict, which returned the item behind, and nothing had said that the table lacked its
driver. `merge_drivers.py --check` holds each path `.gitattributes` names to the integrator's list.

The reasons of `REASONS` are merged by keys as the other tables are, for a row goes again when its
test is listed again and a union would bring it back; but two sides that give one test other words
are no conflict, since both say that it went, and `_pick_reason` keeps one of the two.

A pending file of test names (`PENDING_ROWS`) is named by its rows, so the copies two items carry
under one name hold the same rows: `merge_pending` compares them without the comment lines, which
once named the run each came from, and keeps the copy that says less.

## Interface

    LINE_TABLES                          the tables of one line a row, each with its LineShape
    line_table(text, shape) -> (comments, columns, rows)
                                         a table of LINE_TABLES: its head's comments, the line that
                                         names its columns, and the rows, each under its comments
    merge_lines(base, ours, theirs, key) the lines of three copies merged by the keys key(line) gives;
                                         `Refused` when they do not
    TABLES, LEGS_TABLE, SURFACE_TABLE, LANE_FORMS, LANE_FORMS_DERIVED, FORMS_TABLES
                                         the row tables of this tree, from the root
    Malformed                            a ValueError: a text that is no row table, or a table
                                         whose rows mean nothing to their reader
    parse(text) -> Table                 Table(header, rows), each Row(key, value, comments)
    render(table) -> str
    grouped(table, prefix) -> {name: (value, {member: value})}
                                         the rows `"<prefix> <name>"` and
                                         `"<prefix> <name> <member>"` of a table
    legs(table) -> list[Leg]             the legs of a table of legs, in key order
    forms(tables, name, base=None) -> [(member, features)]
                                         the forms of a set of the tables of lane forms, on a base
    form(tables, name, member) -> str    the features of one form of a set
    hold(tables, name, member, actual, what) -> str | None
                                         None when the form's row says `actual`; else the
                                         sentence that names the row, where it is, what it says,
                                         what the build reads and how the row is set right
    legs_text(rows) -> str               a table of legs from `package|scope|tokens|filter|handoff`
                                         rows, each named for its place, for a selftest's fixture
    merge_tables(base, ours, theirs, path=None) -> str
                                         the table three copies merge to; `Refused` when they
                                         do not

    python3 scripts/lib/row_table.py --selftest    the cases, the replay, and every table of TABLES
                                                   read as tomllib reads it where the interpreter
                                                   has one (3.11+; the floor is 3.10)
    python3 scripts/lib/row_table.py --check       every table of TABLES is in the form, its
                                                   reader takes it, no two legs are one test
                                                   run (`repeated_runs`), and every leg's filter
                                                   covers its tests by construction
                                                   (`filter_findings`); each table of LINE_TABLES
                                                   holds rows of one key each, and each tracked
                                                   `.tsv` is one that git merges by its rows
    python3 scripts/lib/row_table.py --new-legs BASE..HEAD
                                                   each leg the table of HEAD holds and that of BASE
                                                   does not is named by its rows (`new_leg_findings`);
                                                   2 where either is not read. Whoever asks names both
                                                   (land_preflight.py, gate `rows`): a clone's own
                                                   `origin/main` is as old as its last fetch
    python3 scripts/lib/row_table.py --merge O A B [P] [--marker-size=N]
                                                   merge three copies into A (above), a text
                                                   merge left with markers of N characters (7)
"""

from __future__ import annotations

import argparse
import contextlib
import dataclasses
import difflib
import hashlib
import importlib
import io
import itertools
import json
import pathlib
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from typing import Callable, Hashable, Iterable, Sequence

#: What `--check` reads of the tree (changed_gate_selftests.py).
ARM_READS = {
    "--check": ("scripts/lib/*.toml", "scripts/lib/*.tsv", "deploy/**", "docs/**",
                "scripts/host-bench/op_stages.tsv", "bx.toml", ".gitattributes",
                "crates/*/Cargo.toml", "crates/*/tests/**"),
}

ROOT = pathlib.Path(__file__).resolve().parents[2]

#: The legs of `scripts/lib/nondefault-tests-gate.sh`.
LEGS_TABLE = "scripts/lib/nondefault_test_legs.toml"
#: The `OFF_AXIS` and `AXIS_REACHABLE` rows of `scripts/lib/feature_public_surface_census.py`.
SURFACE_TABLE = "scripts/lib/feature_surface_rows.toml"
#: The feature lists of the builds a lane makes in turn (`forms`): what a lane builds and what
#: reads its builds' forms (`lane_digest.py`, `form_coverage_gate.py`) read the one table.
LANE_FORMS = "scripts/lib/lane_forms.toml"
#: The forms derived from other files, which scripts/lib/wz_config.py writes (`--write`) and judges
#: (`--check`): read beside LANE_FORMS, each set held by one of the two.
LANE_FORMS_DERIVED = "scripts/lib/lane_forms_derived.toml"
FORMS_TABLES = (LANE_FORMS, LANE_FORMS_DERIVED)
TABLES = (LEGS_TABLE, SURFACE_TABLE, LANE_FORMS, LANE_FORMS_DERIVED)


@dataclass(frozen=True)
class LineShape:
    """What a table of one line a row has: a key of the first `cells` cells between tabs, or of the
    first word where that is 0; and `columns`, a line that names the columns, at the end of its head."""

    cells: int = 1
    columns: bool = False


_COLUMNS = LineShape(columns=True)
_CELL = LineShape()
_WORD = LineShape(cells=0)
#: The tables of one line a row, which the rows of many lanes meet in.
LINE_TABLES = {
    "deploy/c11/footprint.tsv": _CELL,
    "deploy/c11/refusals.tsv": _CELL,
    "docs/config-key-effect-witnesses.tsv": _COLUMNS,
    "docs/deterministic-tests/python-nondeterministic.tsv": _COLUMNS,
    "docs/deterministic-tests/python-system-layer.tsv": _COLUMNS,
    "docs/z8-examples-expected.tsv": _CELL,
    "docs/z8-expected.tsv": _CELL,
    "scripts/lib/c1bnl_build_weights.tsv": _WORD,
    "scripts/lib/c1bnl_leg_weights.tsv": _WORD,
    "scripts/lib/c1bzr_crate_weights.tsv": _WORD,
    "scripts/lib/c1cf_member_weights.tsv": _WORD,
    "scripts/lib/c1cn_census_weights.tsv": _WORD,
    "scripts/lib/c1cs_case_weights.tsv": _WORD,
    "scripts/lib/retired-scripts.tsv": _COLUMNS,
    "scripts/lib/verdict_leg_killers.tsv": LineShape(cells=2),
    "scripts/lib/z8_row_weights.tsv": _WORD,
}
#: Each tracked `.tsv` file whose rows have no key, and why.
UNKEYED_TSV = {
    "scripts/host-bench/op_stages.tsv": "its rows are rules read in order, the first that matches a function, so where "
                                        "a row stands is part of it",
}
#: What git calls this module's merge in a session's clone (`.gitattributes`).
DRIVER = "wz-row-table"
#: The reasons the recorded tests that went are given (test_sets.py): a row's value is prose for a reader.
REASONS = "deploy/test-sets/removed.toml"
#: Where the files of rows a landing is owed lie, each named by its rows (test_sets.py, `pending_name`).
PENDING_ROWS = "deploy/test-sets/pending/"
#: The header line of a table no person writes: a row of it is set right where it is derived from.
GENERATED_MARK = "GENERATED"
# A feature of the package, or of a dependency through it (`<dependency>/<feature>`).
_FEATURE = r"[a-z0-9][a-z0-9_-]*(?:/[a-z0-9][a-z0-9_-]*)?"
_FEATURE_LIST = re.compile(rf"(?:{_FEATURE}(?:,{_FEATURE})*)?")
#: The size of a conflict marker where git asks for none other (its `conflict-marker-size`).
MARKER_SIZE = 7
#: The merges whose copies of the two tables met as a text conflict before the tables were rows,
#: replayed by `--selftest`. A case holds the rows where the ancestor, both parents and the result a
#: person wrote differ, with the row of each token's leg and each feature's package (`rows`, each
#: `[key, value]` or `[key, value, comments]`; a census value and each comment line as a digest of
#: its text, which is all a merge compares), the rows of each of the four (`ancestor`, `ours`,
#: `theirs`, `human`, indexes into `rows`), the verdict the driver gives it, and why, where the
#: verdict is not the person's rows and notes. The legs of a historic copy are named across the
#: four as a leg keeps its name here: a leg one side edited keeps the ancestor's leg's name.
REPLAY = "scripts/lib/row_table_replay.json"
#: A replay case's verdict: the person's rows and comments, the person's rows with other comments,
#: other rows, or a refusal.
VERDICTS = ("same", "same-rows", "differs", "refused")

_KEY = r'[^"\\\x00-\x1f\x7f]+'
_VALUE = r'(?:[^"\\\x00-\x1f\x7f]|\\["\\])*'
_ROW = re.compile(rf'"({_KEY})" = "({_VALUE})"')
_UNESCAPE = re.compile(r'\\(["\\])')


class Malformed(ValueError):
    pass


class Refused(ValueError):
    """Three copies of a table that do not merge by their rows."""


@dataclass(frozen=True)
class Row:
    key: str
    value: str
    comments: tuple[str, ...] = ()


@dataclass(frozen=True)
class Table:
    header: tuple[str, ...]
    rows: tuple[Row, ...]

    def values(self) -> dict[str, str]:
        return {row.key: row.value for row in self.rows}


def _quote(text: str) -> str:
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def render(table: Table) -> str:
    lines = [*table.header, ""]
    for n, row in enumerate(table.rows):
        if row.comments and n:
            lines.append("")
        lines.extend(row.comments)
        lines.append(f"{_quote(row.key)} = {_quote(row.value)}")
    return "\n".join(lines) + "\n"


def parse(text: str) -> Table:
    """The table `text` is; `Malformed`, naming the line, where it is not one in the form."""
    if not text.endswith("\n"):
        raise Malformed("the text does not end in a line end")
    lines = text[:-1].split("\n")
    header: list[str] = []
    n = 0
    while n < len(lines) and lines[n] != "":
        if not lines[n].startswith("#"):
            raise Malformed(f"line {n + 1}: the header holds only comment lines, ended by a blank line")
        header.append(lines[n])
        n += 1
    if n == len(lines):
        raise Malformed("no blank line ends the header")
    rows: list[Row] = []
    comments: list[str] = []
    for number, line in enumerate(lines[n + 1:], n + 2):
        if line.startswith("#"):
            comments.append(line)
            continue
        if line == "":
            continue
        m = _ROW.fullmatch(line)
        if m is None:
            raise Malformed(f'line {number}: no row: a row is "<key>" = "<value>" on one line')
        key = m.group(1)
        if key != key.strip(" "):
            raise Malformed(f"line {number}: the key {key!r} starts or ends with a space")
        if rows and key <= rows[-1].key:
            raise Malformed(f"line {number}: the key {key!r} does not sort after {rows[-1].key!r}")
        rows.append(Row(key, _UNESCAPE.sub(r"\1", m.group(2)), tuple(comments)))
        comments = []
    if comments:
        raise Malformed("the last lines are comments that no row follows")
    table = Table(tuple(header), tuple(rows))
    if render(table) != text:
        got = render(table).split("\n")
        line = next(i for i, (a, b) in enumerate(zip(got, text.split("\n")), 1) if a != b)
        raise Malformed(f"line {line}: the blank lines are not where the form puts them (a row "
                        "with comments follows one blank line, a row without none)")
    return table


def grouped(table: Table, prefix: str) -> dict[str, tuple[str, dict[str, str]]]:
    """The rows `"<prefix> <name>" = "<value>"` and `"<prefix> <name> <member>" = "<value>"` of
    `table`: name -> (its value, {member: value}). A member row with no row of its name is
    `Malformed`."""
    out: dict[str, tuple[str, dict[str, str]]] = {}
    for row in table.rows:
        words = row.key.split(" ")
        if words[0] != prefix:
            continue
        if len(words) == 2:
            out[words[1]] = (row.value, {})
        elif len(words) == 3 and words[1] in out:
            out[words[1]][1][words[2]] = row.value
        else:
            raise Malformed(f"the row {row.key!r} is neither `{prefix} <name>` nor a member of "
                            "a name whose row is above it")
    return out


def _lane_forms(table: Table) -> tuple[dict[str, str], dict[str, tuple[str, dict[str, str]]]]:
    """The bases and the sets of a table of lane forms: the rows `"base <name>" = "<features>"`,
    and the rows `"forms <set>" = "<what it is>"` with their members `"forms <set> <member>" =
    "<features>"`. Any other row, a feature list that is not one, a base with no feature and a
    set with no member are `Malformed`."""
    bases: dict[str, str] = {}
    for row in table.rows:
        words = row.key.split(" ")
        if words[0] == "base" and len(words) == 2:
            if not row.value or not _FEATURE_LIST.fullmatch(row.value):
                raise Malformed(f"the base {words[1]!r} is no feature list: {row.value!r}")
            bases[words[1]] = row.value
        elif words[0] != "forms":
            raise Malformed(f"the row {row.key!r} is neither `base <name>` nor `forms <set> ...`")
    sets = grouped(table, "forms")
    for name, (_what, members) in sets.items():
        if not members:
            raise Malformed(f"the set {name!r} has no form")
        for member, value in members.items():
            if not _FEATURE_LIST.fullmatch(value):
                raise Malformed(f"the form {name} {member} is no feature list: {value!r}")
    return bases, sets


def _lane_forms_of(tables: Table | Sequence[Table]
                   ) -> tuple[dict[str, str], dict[str, tuple[str, dict[str, str]]]]:
    """The bases and sets of the tables of lane forms (`_lane_forms` of each) as one: a base or a
    set two of them hold is `Malformed`, since a lane would read whichever came first."""
    bases: dict[str, str] = {}
    sets: dict[str, tuple[str, dict[str, str]]] = {}
    for table in [tables] if isinstance(tables, Table) else tables:
        own_bases, own_sets = _lane_forms(table)
        for name in sorted((set(own_bases) & set(bases)) | (set(own_sets) & set(sets))):
            raise Malformed(f"{name!r} is held by two tables of lane forms")
        bases.update(own_bases)
        sets.update(own_sets)
    return bases, sets


def forms(tables: Table | Sequence[Table], name: str, base: str | None = None) -> list[tuple[str, str]]:
    """The forms of set `name` of the tables of lane forms, in key order: each member and its
    feature list, the base's features first when `base` names one. A set or a base no table has
    is `Malformed`: a lane that asks for one would build nothing, and pass."""
    bases, sets = _lane_forms_of(tables)
    if name not in sets:
        raise Malformed(f"no set {name!r}")
    if base is not None and base not in bases:
        raise Malformed(f"no base {base!r}")
    head = bases[base] if base is not None else ""
    return [(member, ",".join(part for part in (head, value) if part))
            for member, value in sets[name][1].items()]


def form(tables: Table | Sequence[Table], name: str, member: str) -> str:
    """The feature list of the form `member` of set `name`; one the set does not hold is
    `Malformed`, as a lane that read none would build the crate's defaults under its name."""
    got = dict(forms(tables, name))
    if member not in got:
        raise Malformed(f"the set {name!r} has no form {member!r}")
    return got[member]


def hold(tables: Sequence[tuple[str, str]], name: str, member: str, actual: str, what: str) -> str | None:
    """None when the form `member` of set `name` in `tables` (each (path, text)) is `actual`, the
    feature list `what` reads; else the sentence a lane fails with: the row, the line of the file
    that holds it, the list it says and the one the build reads, and how the row is set right:
    written over in a table a person writes, derived again in one the header marks GENERATED.
    The comparison is of the two lists alone: a change of what the build reads them from that
    leaves the list as it was holds."""
    parsed = [(path, text, parse(text)) for path, text in tables]
    declared = form([table for _, _, table in parsed], name, member)
    if declared == actual:
        return None
    key = f'"forms {name} {member}" = '
    for path, text, table in parsed:
        number = next((n for n, line in enumerate(text.split("\n"), 1) if line.startswith(key)), None)
        if number is None:
            continue
        if any(GENERATED_MARK in line for line in table.header):
            remedy = ("the table is derived (its header says from what), so what derives it and the "
                      "build disagree: correct that, and write the table again")
        else:
            remedy = f"write {actual!r} in that row"
        return (f'the row "forms {name} {member}" ({path}:{number}) says {declared!r}, and {what} '
                f"is {actual!r}: {remedy}")
    raise Malformed(f"no row of the form {name} {member}")


@dataclass(frozen=True)
class Leg:
    name: str
    package: str
    scope: str
    tokens: tuple[str, ...]
    filter: str
    handoff: str

    @property
    def row(self) -> str:
        return "|".join((self.package, self.scope, ",".join(self.tokens), self.filter, self.handoff))


def legs(table: Table) -> list[Leg]:
    """The legs of a table of legs: a row `"<name>" = "<package>|<scope>|<filter>|<handoff>"` and
    a row `"<name> <token>" = ""` for each token of the leg's feature list. A name starts with its
    package and a colon; a token row of no leg, or a value where none belongs, is `Malformed`."""
    out: list[Leg] = []
    for row in table.rows:
        name, _, token = row.key.partition(" ")
        if token:
            if not out or out[-1].name != name or " " in token:
                raise Malformed(f"the row {row.key!r} is no token of a leg whose row is above it")
            if row.value:
                raise Malformed(f"the token row {row.key!r} holds a value; a token row holds none")
            last = out[-1]
            out[-1] = Leg(last.name, last.package, last.scope, (*last.tokens, token), last.filter,
                          last.handoff)
            continue
        fields = row.value.split("|")
        if len(fields) != 4:
            raise Malformed(f"the leg {name!r} is not `package|scope|filter|handoff`: {row.value!r}")
        package, scope, filt, handoff = fields
        if not package or not name.startswith(package + ":"):
            raise Malformed(f"the leg {name!r} is not named `{package}:<filter or *>:<word>`")
        out.append(Leg(name, package, scope, (), filt, handoff))
    return out


def _cksum_table() -> tuple[int, ...]:
    out = []
    for byte in range(256):
        crc = byte << 24
        for _ in range(8):
            crc = ((crc << 1) ^ 0x04C11DB7 if crc & 0x80000000 else crc << 1) & 0xFFFFFFFF
        out.append(crc)
    return tuple(out)


_CKSUM = _cksum_table()


def cksum(data: bytes) -> int:
    """POSIX `cksum`'s CRC of `data`, the word the gate's `leg_keys` named its legs by; zlib's
    crc32 is another CRC (reflected, with no length appended) and gives another word."""
    tail = []
    length = len(data)
    while length:
        tail.append(length & 0xFF)
        length >>= 8
    crc = 0
    for byte in (*data, *tail):
        crc = ((crc << 8) & 0xFFFFFFFF) ^ _CKSUM[(crc >> 24) ^ byte]
    return crc ^ 0xFFFFFFFF


def leg_name(leg: Leg) -> str:
    """The name a leg takes when it first appears: its package, its filter or `*`, and the
    `cksum` of its feature field, its tokens joined by commas in table order."""
    return f"{leg.package}:{leg.filter or '*'}:{cksum(','.join(leg.tokens).encode('utf-8')):08x}"


def leg_part(name: str) -> str:
    """The part of a lane parted by its table of legs (`runci_plan.LEG_TABLE_PARTED`) whose first leg
    is `name` (`names_by_part`): its package and the first twelve hex digits of the SHA-256 of its name, a
    word a unit's name holds (`runci_plan.PART_NAME`). A leg keeps its name when its rows change
    (`new_leg_findings`), so it keeps its part, and the weight measured under it."""
    package = name.split(":", 1)[0]
    return f"{package}.{hashlib.sha256(name.encode('utf-8')).hexdigest()[:12]}"


def names_by_part(forms: Iterable[tuple[str, Hashable]]) -> dict[str, list[str]]:
    """The parts of a lane parted by its table of legs, each with the names of its legs, from each leg's name and what its build is
    made of, in table order: the legs of one build are one part, named by the first of them (`leg_part`), so that they build once.
    ValueError where two builds would share a part."""
    out: dict[str, list[str]] = {}
    part_of: dict[Hashable, str] = {}
    for name, form in forms:
        if form not in part_of:
            part = part_of[form] = leg_part(name)
            if part in out:
                raise ValueError(f"the leg {name!r} is the part {part}, which another build is")
            out[part] = []
        out[part_of[form]].append(name)
    return out


def legs_by_part(listed: Sequence[Leg]) -> dict[str, list[Leg]]:
    """`names_by_part` of the legs of a table: those of one package and one set of tokens are one build, whatever their filters."""
    named = {leg.name: leg for leg in listed}
    return {part: [named[name] for name in names]
            for part, names in names_by_part((leg.name, (leg.package, frozenset(leg.tokens))) for leg in listed).items()}


def new_leg_findings(base_names: set[str], listed: list[Leg], base: str) -> list[str]:
    """A leg whose name `base`'s table does not hold carries the name its rows give it
    (`leg_name`), or that name and `~<n>` where another leg holds it. A name the base holds is
    kept when the leg's rows change, so the weight measured under it stays the leg's; two
    branches that each add one leg so name it alike, and `repeated_runs` refuses the rest."""
    out: list[str] = []
    for leg in listed:
        if leg.name in base_names:
            continue
        want = leg_name(leg)
        if re.fullmatch(re.escape(want) + r"(?:~[1-9][0-9]*)?", leg.name) is None:
            out.append(f"the leg {leg.name!r}, which {base}'s table does not hold, is not named by "
                       f"its rows: {want!r} (the package, the filter or `*`, and the cksum of its "
                       "tokens joined by commas in table order)")
    return out


def range_findings(root: pathlib.Path, span: str) -> list[str]:
    """What `new_leg_findings` says of the legs the commit after `..` in `span` holds and the one before it
    does not. The rows of the base are read one by one, so that a base whose table is out of the form
    judges the item that repairs it. ValueError where either commit's table is not to be had."""
    base, dots, head = span.partition("..")
    if not (base and dots and head):
        raise ValueError(f"{span!r} is no range BASE..HEAD")
    texts = []
    for rev in (base, head):
        shown = subprocess.run(["git", "-C", str(root), "show", f"{rev}:{LEGS_TABLE}"],
                               capture_output=True, text=True, encoding="utf-8", check=False)
        if shown.returncode != 0:
            raise ValueError(f"{rev}:{LEGS_TABLE} was not read: {shown.stderr.strip()}")
        texts.append(shown.stdout)
    held = {row.group(1) for row in map(_ROW.fullmatch, texts[0].split("\n")) if row is not None}
    try:
        listed = legs(parse(texts[1]))
    except Malformed as err:
        return [f"{LEGS_TABLE}: {err}"]
    return [f"{LEGS_TABLE}: {line}" for line in new_leg_findings(held, listed, base[:10])]


def _declares_test(manifest: pathlib.Path, target: str) -> bool:
    """Whether `manifest` declares the test target `target`: a `name` within the four lines after a
    `[[test]]`, as the gate reads it (`grep -A4 '[[test]]' | grep '^name *= *"<target>"'`)."""
    try:
        lines = manifest.read_text(encoding="utf-8").splitlines()
    except OSError:
        return False
    named = re.compile(r'name *= *"' + re.escape(target) + '"')
    return any(named.match(line) for n, head in enumerate(lines) if "[[test]]" in head
               for line in lines[n + 1:n + 5])


def filter_findings(listed: list[Leg], root: pathlib.Path) -> list[str]:
    """The legs whose filter covers its tests by how they are named and not by where they are, and
    the legs whose filter names a test file or target the package does not hold. The gate
    (`nondefault-tests-gate.sh`, `leg_filter_check`) refuses such a row before it runs any leg,
    so one row stops every leg of the lane that runs the table; read here on every commit, the row
    is refused where it is written. A filter covers its tests by construction as `--test=<file>`,
    a test file of `crates/<package>` (`tests/<file>.rs` or `tests/*/files/<file>.rs`, as
    `wz_test_args` finds it), as `--test-target=<target>`, a target the package declares, as a
    path holding `::`, or as a bare name that is a module of the package (`src/<name>.rs` or
    `src/<name>/mod.rs`); any other bare name is a name prefix. The package is read under
    `crates/<package>`, the directory the gate reads."""
    out: list[str] = []
    for leg in listed:
        crate = root / "crates" / leg.package
        filt = leg.filter
        if filt.startswith("--test="):
            name = filt[len("--test="):]
            if not (crate / "tests" / f"{name}.rs").is_file() and not any(
                    (crate / "tests").glob(f"*/files/{name}.rs")):
                out.append(f"the leg {leg.name!r} filters on {filt!r}, but crates/{leg.package} has no "
                           f"test file {name!r} (tests/{name}.rs or tests/*/files/{name}.rs): the "
                           "leg would fail before it ran a test")
        elif filt.startswith("--test-target="):
            target = filt[len("--test-target="):]
            if not (crate / "tests" / f"{target}.rs").is_file() and not _declares_test(
                    crate / "Cargo.toml", target):
                out.append(f"the leg {leg.name!r} filters on {filt!r}, but crates/{leg.package} "
                           f"declares no test target {target!r}: the leg would run nothing")
        elif filt and "::" not in filt and not (crate / "src" / f"{filt}.rs").is_file() \
                and not (crate / "src" / filt / "mod.rs").is_file():
            out.append(f"the leg {leg.name!r} filters on {filt!r}, which is no module of "
                       f"crates/{leg.package} but a name prefix: a test named otherwise is run by "
                       "nothing; name a module path, `--test=<file>` or `--test-target=<target>`")
    return out


def repeated_runs(listed: list[Leg]) -> list[str]:
    """The legs that run what a leg above them runs: one package, filter, feature set and hand-off
    is one test run whatever the legs are named (the scope says only where it runs), and a second
    leg of it is what two branches that each name a leg their own way leave behind when both land.
    A property of the whole table, so the merge, which also reads the replay's partial legs, leaves
    it to `--check` and `leg_table.py` on the merged tree."""
    seen: dict[tuple, str] = {}
    out: list[str] = []
    for leg in listed:
        run = (leg.package, leg.filter, frozenset(leg.tokens), leg.handoff)
        if run in seen:
            out.append(f"the legs {seen[run]!r} and {leg.name!r} are one test run (package "
                       f"{leg.package}, filter {leg.filter or '*'}, features "
                       f"{','.join(leg.tokens) or 'none'}, hand-off {leg.handoff or 'none'}); keep one")
        else:
            seen[run] = leg.name
    return out


def legs_text(rows: list[str], header: str = "# legs") -> str:
    """A table of legs from `package|scope|tokens|filter|handoff` rows, the n-th named
    `<package>:<filter or *>:<n>`, for a selftest's fixture."""
    out: list[Row] = []
    for n, spec in enumerate(rows):
        fields = (spec.split("|") + ["", ""])[:5]
        package, scope, tokens, filt, handoff = fields
        name = f"{package}:{filt or '*'}:{n}"
        out.append(Row(name, "|".join((package, scope, filt, handoff))))
        out.extend(Row(f"{name} {t}", "") for t in sorted(set(tokens.split(","))) if t)
    return render(Table((header,), tuple(sorted(out, key=lambda r: r.key))))


# --- the merge ------------------------------------------------------------------------------------


def _pick(what: str, base: object, ours: object, theirs: object) -> object:
    if ours == theirs or theirs == base:
        return ours
    if ours == base:
        return theirs
    raise Refused(f"{what} was changed on both sides, differently")


def _pick_reason(base: object, ours: str, theirs: str) -> str:
    """The reason a row of `REASONS` keeps: the one side's that moved it, or, where both sides gave one,
    the shorter, whichever side it is on. Two lanes that each say why one test went agree that it
    went, which is all a reader of the table judges."""
    if ours == base:
        return theirs
    if theirs == base:
        return ours
    return min(ours, theirs, key=lambda text: (len(text), text))


def _insertions(base: tuple[str, ...], side: tuple[str, ...]) -> list[list[str]] | None:
    """The lines `side` inserted before each line of `base` and after the last, or None where it
    changed or removed one."""
    gaps: list[list[str]] = [[] for _ in range(len(base) + 1)]
    for op, b0, b1, s0, s1 in difflib.SequenceMatcher(None, base, side, autojunk=False).get_opcodes():
        if op == "insert":
            gaps[b0].extend(side[s0:s1])
        elif op != "equal":
            return None
    return gaps


def _comments(what: str, base: tuple[str, ...], ours: tuple[str, ...],
              theirs: tuple[str, ...]) -> tuple[str, ...]:
    """The comments of a row or a head: one side's change, or, where each side only inserted lines, the ancestor's
    lines with both sides' insertions at each place, ours first. Two notes written above one row
    on two branches are both kept, as a person merging them keeps them."""
    if ours == theirs or theirs == base:
        return ours
    if ours == base:
        return theirs
    mine, yours = _insertions(base, ours), _insertions(base, theirs)
    if mine is None or yours is None:
        raise Refused(f"{what} were changed on both sides, differently")
    out: list[str] = []
    for n, (a, b) in enumerate(zip(mine, yours)):
        out.extend(a)
        out.extend(b if b != a else [])
        if n < len(base):
            out.append(base[n])
    return tuple(out)


def _legs_added_alike(base: dict[str, object], ours: dict[str, object], theirs: dict[str, object]) -> None:
    """A leg is its row and its token rows, one test run. Merged row by row, two legs of one name
    each branch added with other tokens would come out as one leg neither side wrote, and one test
    run of the two would be gone without a conflict; so two branches add one leg of a name only
    when they add the same rows."""

    def rows_of(side: dict[str, object], name: str) -> dict[str, object]:
        return {key: copy[0] for key, copy in side.items() if key == name or key.startswith(name + " ")}

    for name in sorted(key for key in ours if " " not in key and key in theirs and key not in base):
        if rows_of(ours, name) != rows_of(theirs, name):
            raise Refused(f"the leg {name!r} was added on both sides with other tokens: two legs "
                          "of one name, which merged would lose one")


def _read_as(table: Table, path: str | None) -> None:
    if path == LEGS_TABLE:
        legs(table)
    elif path == SURFACE_TABLE:
        for prefix in ("off_axis", "axis_reachable"):
            grouped(table, prefix)
    elif path in FORMS_TABLES:
        _lane_forms(table)


def merge_lines(base: list[str], ours: list[str], theirs: list[str], key: Callable[[str], str]) -> list[str]:
    """The lines of three copies merged by their keys (the module's docstring); `Refused`. `key` raises
    ValueError for a line that is no row."""
    keyed: list[dict[str, str]] = []
    for side, lines in (("the ancestor's", base), ("our", ours), ("their", theirs)):
        rows: dict[str, str] = {}
        for line in lines:
            try:
                name = key(line)
            except ValueError as err:
                raise Refused(f"{side} side holds {err}") from None
            if name in rows:
                raise Refused(f"{side} side holds the key {name!r} twice")
            rows[name] = line
        keyed.append(rows)
    b, o, t = keyed

    def merged(name: str) -> str | None:
        lb, lo, lt = b.get(name), o.get(name), t.get(name)
        if lo == lt:
            return lo
        if lb == lo:
            return lt
        if lb == lt:
            return lo
        what = ("added on both sides, differently" if lb is None
                else "changed on one side and removed on the other" if lo is None or lt is None
                else "changed on both sides, differently")
        raise Refused(f"the row {name!r} was {what}")

    out: list[tuple[str, str | None]] = [(name, merged(name)) for name in o]
    order = list(t)
    for i, name in enumerate(order):
        if name in o:
            continue
        line = merged(name)
        if line is None:
            continue
        keys = [k for k, _ in out]
        at = 0
        for before in reversed(order[:i]):
            if before in keys:
                at = keys.index(before) + 1
                break
        # Past the rows our side added there, so two sides' additions at one place keep ours first.
        while at < len(out) and out[at][0] not in b and out[at][0] not in t:
            at += 1
        out.insert(at, (name, line))
    if all(list(side) == sorted(side) for side in (b, o, t)):
        return [line for _, line in sorted((k, line) for k, line in out if line is not None)]
    return [line for _, line in out if line is not None]


def line_table(text: str, shape: LineShape) -> tuple[tuple[str, ...], str | None, list[str]]:
    """The comments a table of `LINE_TABLES` opens with, the line that names its columns (None where
    `shape` has none) and its rows, each with the comment lines right above it; `Malformed`."""
    if not text.endswith("\n"):
        raise Malformed("the last line has no end")
    lines = text[:-1].split("\n")
    at = sum(1 for _ in itertools.takewhile(lambda line: line.startswith("#"), lines))
    comments, columns = tuple(lines[:at]), None
    if shape.columns:
        if at == len(lines) or "\t" not in lines[at]:
            raise Malformed("no line names the columns, tabs between them")
        columns, at = lines[at], at + 1
    rows: list[str] = []
    above: list[str] = []
    for line in lines[at:]:
        above.append(line)
        if not line.startswith("#"):
            rows.append("\n".join(above))
            above = []
    if above:
        raise Malformed(f"a comment above no row: {above[0][:60]!r}")
    return comments, columns, rows


def line_key(row: str, shape: LineShape) -> str:
    """The key of a row of a table of `LINE_TABLES`; `Malformed` for a line that is no row."""
    line = row.rsplit("\n", 1)[-1]
    cells = line.split("\t") if shape.cells else line.split(None, 1)
    names = cells[:shape.cells or 1]
    if len(cells) <= len(names) or not all(name and name == name.strip() for name in names) \
            or not line.startswith(names[0]):
        raise Malformed(f"a line that is no row: {line[:60]!r}")
    return "\t".join(names)


def merge_line_tables(base_text: str, ours_text: str, theirs_text: str, shape: LineShape) -> str:
    """The table of `LINE_TABLES` three copies merge to; `Refused` when they do not."""
    sides = []
    for which, text in (("the ancestor's", base_text), ("our", ours_text), ("their", theirs_text)):
        if not text and which == "the ancestor's":
            sides.append((None, None, []))
            continue
        try:
            sides.append(line_table(text, shape))
        except Malformed as err:
            raise Refused(f"{which} copy is no table: {err}") from None
    base, ours, theirs = sides
    # A file both sides added has no ancestor, which git hands as an empty one: nothing says what
    # either side added to its head.
    comments = _pick("the head", None, ours[0], theirs[0]) if base[0] is None \
        else _comments("the head's comments", base[0], ours[0], theirs[0])
    columns = _pick("the head's columns", base[1], ours[1], theirs[1])
    rows = merge_lines(base[2], ours[2], theirs[2], lambda row: line_key(row, shape))
    return "".join(line + "\n" for line in [*comments, *([] if columns is None else [columns]), *rows])


def merge_pending(ours_text: str, theirs_text: str) -> str:
    """The pending file of one name two sides hold. Its name is made of its rows, so the rows are the
    same and only what was said above them may differ: the side that says less is kept, whichever it
    is. Rows that differ are `Refused`."""
    rows = [[line for line in text.splitlines() if line and not line.startswith("#")] for text in (ours_text, theirs_text)]
    if rows[0] != rows[1]:
        raise Refused("the two sides hold other rows under one name, which is made of the rows")
    return min(ours_text, theirs_text, key=lambda text: (len(text), text))


def merge_tables(base_text: str, ours_text: str, theirs_text: str, path: str | None = None) -> str:
    """The table three copies merge to, in the form `render` writes; `Refused` when they do not."""
    if path is not None and path.startswith(PENDING_ROWS):
        return merge_pending(ours_text, theirs_text)
    if path in LINE_TABLES:
        return merge_line_tables(base_text, ours_text, theirs_text, LINE_TABLES[path])
    sides = []
    for which, text in (("the ancestor's", base_text), ("our", ours_text), ("their", theirs_text)):
        try:
            sides.append(parse(text))
        except Malformed as err:
            raise Refused(f"{which} copy is no row table: {err}") from None
    base, ours, theirs = sides
    header = _pick("the header", base.header, ours.header, theirs.header)
    rows = [{row.key: (row.value, row.comments) for row in side.rows} for side in sides]
    merged: list[Row] = []
    for key in sorted(set(rows[0]) | set(rows[1]) | set(rows[2])):
        copies = [side.get(key) for side in rows]
        if copies[1] is not None and copies[2] is not None:
            # A row both sides hold, or both added: its value as one fact, its comments as notes.
            base_value, base_comments = copies[0] if copies[0] is not None else (None, ())
            value = (_pick_reason(base_value, copies[1][0], copies[2][0]) if path == REASONS
                     else _pick(f"the row {key!r}", base_value, copies[1][0], copies[2][0]))
            comments = _comments(f"the comments of the row {key!r}", base_comments, copies[1][1], copies[2][1])
            merged.append(Row(key, value, comments))
            continue
        got = _pick(f"the row {key!r}", *copies)
        if got is not None:
            merged.append(Row(key, *got))
    if path == LEGS_TABLE:
        _legs_added_alike(*rows)
    table = Table(header, tuple(merged))
    try:
        _read_as(table, path)
    except Malformed as err:
        raise Refused(f"the merged rows make no table its reader takes: {err}") from None
    return render(table)


def merge_files(base: pathlib.Path, ours: pathlib.Path, theirs: pathlib.Path,
                path: str | None, marker_size: int = MARKER_SIZE) -> tuple[int, str | None]:
    """A git merge driver's work: the merge written into `ours` and 0, or git's text merge of the
    three copies written there, its conflict markers `marker_size` characters long (git's %L),
    and 1 with the reason the rows did not merge."""
    try:
        texts = [p.read_bytes().decode("utf-8") for p in (base, ours, theirs)]
        merged = merge_tables(*texts, path)
    except (Refused, OSError, UnicodeDecodeError) as err:
        label = path or str(ours)
        try:
            subprocess.run(["git", "merge-file", "-q", f"--marker-size={marker_size}",
                            "-L", f"{label} (ours)", "-L", f"{label} (ancestor)",
                            "-L", f"{label} (theirs)", str(ours), str(base), str(theirs)],
                           check=False, capture_output=True)
        except OSError:
            pass
        return 1, (f"the rows of {label} do not merge, so it is left as git's text merge of the "
                   f"three copies: {err}")
    # Bytes, so no platform turns the table's line ends into its own.
    ours.write_bytes(merged.encode("utf-8"))
    return 0, None



@dataclass
class Replayed:
    counts: dict[str, dict[str, int]]
    mismatches: list[str]


def replay(cases: list[dict]) -> Replayed:
    """Each case merged by `merge_tables` and judged against the person's rows."""
    counts: dict[str, dict[str, int]] = {}
    mismatches: list[str] = []
    for case in cases:
        path = LEGS_TABLE if case["table"] == "legs" else SURFACE_TABLE
        rows = [Row(r[0], r[1], tuple(r[2]) if len(r) > 2 else ()) for r in case["rows"]]
        copies = [render(Table(("# replay",), tuple(sorted((rows[i] for i in case[side]), key=lambda x: x.key))))
                  for side in ("ancestor", "ours", "theirs", "human")]
        try:
            merged = parse(merge_tables(*copies[:3], path))
        except Refused as err:
            verdict, detail = "refused", str(err)
        else:
            human = parse(copies[3])
            if merged.rows == human.rows:
                verdict, detail = "same", ""
            else:
                got, want = merged.values(), human.values()
                verdict = "same-rows" if got == want else "differs"
                detail = (f"only merged: {sorted(set(got.items()) - set(want.items()))}; "
                          f"only the person's: {sorted(set(want.items()) - set(got.items()))}")
        if verdict not in VERDICTS or case["verdict"] != verdict:
            mismatches.append(f"{case['merge']} {case['table']}: {verdict}, recorded {case['verdict']}: {detail}")
        table = counts.setdefault(case["table"], dict.fromkeys(VERDICTS, 0))
        table[verdict] += 1
    return Replayed(counts, mismatches)

# --- the check ------------------------------------------------------------------------------------


def tracked_tsv(root: pathlib.Path) -> dict[str, str]:
    """Each `.tsv` file git tracks below `root`, and the merge git gives it there."""
    def git(*args: str, said: bytes = b"") -> list[str]:
        run = subprocess.run(["git", *args], cwd=root, input=said, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True)
        return run.stdout.decode("utf-8").split("\0")[:-1]

    paths = git("ls-files", "-z", "--", "*.tsv")
    said = git("check-attr", "-z", "--stdin", "merge", said="".join(p + "\0" for p in paths).encode("utf-8"))
    return dict(zip(said[::3], said[2::3]))


def undriven(tracked: dict[str, str]) -> list[str]:
    """What the `.tsv` files git tracks and the tables here say of each other, `tracked` each file
    with the merge git gives it: a file that is no table of `LINE_TABLES` and no row of `UNKEYED_TSV`, a
    table another merge is given, and a row of either whose file is gone."""
    out = [f"{path}: a tracked .tsv that is no table of LINE_TABLES (scripts/lib/row_table.py), so two items that each "
           "add a row beside one another meet in it as a text conflict: give it its LineShape there, and its path in "
           ".gitattributes and in [land.merge.row-table] of bx.toml, or say in UNKEYED_TSV why its rows have no key"
           for path in sorted(tracked.keys() - LINE_TABLES.keys() - UNKEYED_TSV.keys())]
    out += [f"{path}: git merges it by {tracked[path]!r}, not by its rows: name it merge={DRIVER} in .gitattributes, "
            "and in the paths of [land.merge.row-table] of bx.toml"
            for path in LINE_TABLES if tracked.get(path, DRIVER) != DRIVER]
    out += [f"{path}: git tracks no such file: drop its row of scripts/lib/row_table.py"
            for path in sorted((LINE_TABLES.keys() | UNKEYED_TSV.keys()) - tracked.keys())]
    return out


def check(root: pathlib.Path = ROOT) -> list[str]:
    """The findings of every table, each read of this tree alone (`range_findings` judges what a change adds)."""
    findings: list[str] = []
    for path in TABLES:
        try:
            text = (root / path).read_text(encoding="utf-8")
            table = parse(text)
            if path == LEGS_TABLE:
                listed = legs(table)
                findings.extend(f"{path}: {line}" for line in repeated_runs(listed))
                findings.extend(f"{path}: {line}" for line in filter_findings(listed, root))
            else:
                _read_as(table, path)
        except (OSError, ValueError) as err:
            findings.append(f"{path}: {err}")
    for path, shape in LINE_TABLES.items():
        try:
            merge_line_tables(*[(root / path).read_text(encoding="utf-8")] * 3, shape)
        except (OSError, ValueError) as err:
            findings.append(f"{path}: {err}")
    try:
        findings.extend(undriven(tracked_tsv(root)))
    except (OSError, subprocess.CalledProcessError) as err:
        findings.append(f"the tracked .tsv files and their merges were not read from git: {err}")
    try:
        _lane_forms_of([parse((root / path).read_text(encoding="utf-8")) for path in FORMS_TABLES])
    except (OSError, ValueError) as err:
        # Each table read alone above; this is the two read as one, as a lane reads them.
        if not any(f.startswith(FORMS_TABLES) for f in findings):
            findings.append(f"{' and '.join(FORMS_TABLES)}: {err}")
    return findings


# --- selftest -------------------------------------------------------------------------------------


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"row_table selftest: {name} FAILED {detail}")
        cases += 1

    def refused(name: str, text: str, word: str) -> None:
        try:
            parse(text)
        except Malformed as err:
            expect(name, word in str(err), err)
        else:
            expect(name, False, "it was read")

    # Red if a leg's part is not its package and a hash of its whole name (two legs of one package
    # would share one), or holds a word a unit's name may not.
    part = leg_part("wz-capi-pico:key_ids::tests:::c6f801e4")
    expect("a leg's part is its package and a hash of its name",
           re.fullmatch(r"wz-capi-pico\.[0-9a-f]{12}", part) is not None
           and part != leg_part("wz-capi-pico:key_ids::tests:::c6f801e5")
           and part == "wz-capi-pico." + hashlib.sha256(b"wz-capi-pico:key_ids::tests:::c6f801e4").hexdigest()[:12],
           part)
    # Red if legs of one build are parts of their own (each would build it again), if a part holds a leg of another build, is
    # named by another leg than its first, or if two builds share one.
    alike = legs(parse(legs_text(["a|hook|x,y||", "a|lane|y,x|m::|", "a|lane|x||", "a|lane|x,y,-default||", "a|lane|x,y,@env:V=1||",
                                  "b|lane|x,y||", "a|lane|x,y|n::|t"])))
    of_part = [[leg.name for leg in of_it] for of_it in legs_by_part(alike).values()]
    expect("the legs of one package and one set of tokens are one part, whatever their scope, filter or handoff",
           sorted(of_part) == [["a:*:0", "a:m:::1", "a:n:::6"], ["a:*:2"], ["a:*:3"], ["a:*:4"], ["b:*:5"]], of_part)
    expect("named by the first of them", list(legs_by_part(alike)) == [leg_part(names[0]) for names in of_part], of_part)
    try:
        names_by_part([("a:m:::1", "one"), ("a:m:::1", "two")])
        expect("two builds of one part are refused", False)
    except ValueError as err:
        expect("two builds of one part are refused", "another build" in str(err), err)
    good = ('# head\n\n"a" = "x \\"q\\" \\\\ y"\n"b" = ""\n\n# about c\n# more\n"c" = "z"\n')
    table = parse(good)
    # Red if a value is read without its escapes undone, or a comment leaves its row.
    expect("rows, values and comments read", table.rows == (
        Row("a", 'x "q" \\ y'), Row("b", ""), Row("c", "z", ("# about c", "# more"))), table)
    expect("the header reads", table.header == ("# head",), table.header)
    # Red if `render` writes another text than the one it read.
    expect("render writes the text back", render(table) == good)
    # Agreement with TOML is a property of the reader, so it is held here and not by --check, whose
    # verdict would otherwise hang on the interpreter's version. The floor has no `tomllib`, so the
    # import is by name and the arm runs where one exists.
    try:
        stdlib_toml = importlib.import_module("tomllib")
    except ImportError:
        stdlib_toml = None
    if stdlib_toml is not None:
        expect("tomllib reads the same rows", stdlib_toml.loads(good) == table.values(),
               stdlib_toml.loads(good))
        for path in TABLES:
            text = (ROOT / path).read_text(encoding="utf-8")
            expect(f"{path} reads as tomllib reads it",
                   stdlib_toml.loads(text) == parse(text).values())
    refused("an unsorted table", '# h\n\n"b" = ""\n"a" = ""\n', "does not sort")
    refused("a key twice", '# h\n\n"a" = ""\n"a" = ""\n', "does not sort")
    refused("a row over two lines", '# h\n\n"a" = """x\ny"""\n', "no row")
    refused("a blank line the form does not write", '# h\n\n"a" = ""\n\n"b" = ""\n', "blank lines")
    refused("a commented row with no blank line", '# h\n\n"a" = ""\n# c\n"b" = ""\n', "blank lines")
    refused("comments no row follows", '# h\n\n"a" = ""\n\n# c\n', "no row follows")
    refused("a header line that is no comment", 'h\n\n"a" = ""\n', "header")
    refused("a key that ends in a space", '# h\n\n"a " = ""\n', "space")
    refused("a text with no line end", '# h\n\n"a" = ""', "line end")

    surface = parse('# h\n\n"off_axis p" = "why"\n"off_axis p f" = "clause"\n"off_axis p g" = ""\n'
                    '"reach q" = ""\n')
    # Red if a member is read under another name or the prefix does not select.
    expect("members group under their name", grouped(surface, "off_axis") == {
        "p": ("why", {"f": "clause", "g": ""})}, grouped(surface, "off_axis"))
    try:
        grouped(parse('# h\n\n"off_axis p f" = ""\n'), "off_axis")
    except Malformed:
        cases += 1
    else:
        raise AssertionError("row_table selftest: a member of no name was read")

    text = legs_text(["wz-a|hook|f2,-default,f1|mod::|x::y", "wz-b|lane|@env:WZ_K=v,g|"])
    got = legs(parse(text))
    # Red if a leg's tokens are not its rows in key order, or a field moves.
    expect("legs read with their tokens in key order", got == [
        Leg("wz-a:mod:::0", "wz-a", "hook", ("-default", "f1", "f2"), "mod::", "x::y"),
        Leg("wz-b:*:1", "wz-b", "lane", ("@env:WZ_K=v", "g"), "", "")], got)
    expect("a leg's row is the gate's", got[0].row == "wz-a|hook|-default,f1,f2|mod::|x::y", got[0].row)
    # Red if a package in its own default form, which names no token, is refused or loses the field.
    default_form = legs(parse(legs_text(["wz-a|lane|||"])))
    expect("a leg of no token keeps its feature field, empty", [leg.row for leg in default_form] == [
        "wz-a|lane|||"], default_form)
    twice = legs(parse(legs_text(["wz-a|hook|f2,f1|mod::|", "wz-a|lane|f1,f2|mod::|", "wz-a|hook|f1|mod::|",
                                  "wz-a|hook|f1,f2|mod::|x::"])))
    # Red if a leg named another way but running the same tests passes, or if a leg that differs in
    # its features or its hand-off is taken for one.
    expect("a second leg of one run is refused by both names", repeated_runs(twice) == [
        "the legs 'wz-a:mod:::0' and 'wz-a:mod:::1' are one test run (package wz-a, filter mod::, "
        "features f1,f2, hand-off none); keep one"], repeated_runs(twice))
    # Red if the word is zlib's crc32 (bc47754b for this field) or the field is not joined as the
    # gate joins it.
    expect("cksum is the gate's", cksum(b"-default,os-host,gossip") == 0xB759C326, hex(cksum(b"-default,os-host,gossip")))
    kept = Leg("wz-a:mod:::00000000", "wz-a", "hook", ("f1", "f2"), "mod::", "")
    fresh = Leg("", "wz-a", "hook", ("-default", "f1"), "t", "")
    want = leg_name(fresh)
    named = [kept, dataclasses.replace(fresh, name=want), dataclasses.replace(fresh, name=want + "~1"),
             dataclasses.replace(fresh, name="wz-a:t:bc47754b")]
    got = new_leg_findings({"wz-a:mod:::00000000"}, named, "the base")
    # Red if a name the base holds is judged by its rows, or a new name that is not the rows' passes.
    expect("only a new name is held to its rows", want == f"wz-a:t:{cksum(b'-default,f1'):08x}" and got == [
        f"the leg 'wz-a:t:bc47754b', which the base's table does not hold, is not named by its rows: "
        f"{want!r} (the package, the filter or `*`, and the cksum of its tokens joined by commas in "
        "table order)"], got)
    with tempfile.TemporaryDirectory(prefix="wz-row-table-range-") as held:
        root = pathlib.Path(held)

        def git(*words: str) -> str:
            return subprocess.run(["git", "-C", held, "-c", "user.name=t", "-c", "user.email=t@invalid", *words],
                                  capture_output=True, text=True, check=True).stdout.strip()

        def at(*names: str, tail: str = "") -> str:
            text = render(Table(("# legs",), tuple(Row(name, "wz-a|hook||") for name in sorted(names))))
            (root / LEGS_TABLE).write_text(text + tail, encoding="utf-8")
            git("add", LEGS_TABLE)
            git("commit", "-q", "--no-verify", "-m", "t")
            return git("rev-parse", "HEAD")

        git("init", "-q")
        (root / LEGS_TABLE).parent.mkdir(parents=True)
        own = leg_name(Leg("", "wz-a", "hook", (), "", ""))
        old = at("wz-a:gone")
        base = at("wz-a:gone", "wz-a:kept")
        bad = at("wz-a:gone", "wz-a:kept", "wz-a:new")
        good = at("wz-a:gone", "wz-a:kept", own)
        broken = at("wz-a:kept", tail="no row\n")
        # The clone's own main, older than the base: red if it is what a leg is held to.
        git("update-ref", "refs/remotes/origin/main", old)
        found = range_findings(root, f"{base}..{bad}")
        expect("a leg the range adds is held to its rows, and one the base holds is not",
               len(found) == 1 and f"'wz-a:new', which {base[:10]}'s table does not hold" in found[0], found)
        expect("a new leg named by its rows passes", range_findings(root, f"{base}..{good}") == [])
        expect("a base out of the form still says what it holds", range_findings(root, f"{broken}..{base}") == [
            line.replace("wz-a:new", "wz-a:gone").replace(base[:10], broken[:10]) for line in found])
        expect("a table the range leaves out of the form is refused",
               "no row" in "".join(range_findings(root, f"{base}..{broken}")))
        for span in (base, f"{base}..", f"{'0' * 40}..{base}", f"{base}..{'0' * 40}"):
            try:
                range_findings(root, span)
                refusal = ""
            except ValueError as err:
                refusal = str(err)
            # Red if a range that was not read is a pass.
            expect("a range that is not read is not judged", refusal, span)
        with contextlib.redirect_stderr(io.StringIO()) as told:
            expect("and the command says so", main(["--new-legs", "HEAD"]) == 2 and "NOT JUDGED" in told.getvalue(), told.getvalue())
    with tempfile.TemporaryDirectory(prefix="wz-row-table-filters-") as held:
        root = pathlib.Path(held)
        crate = root / "crates" / "wz-a"
        for rel, text in (("src/lib.rs", ""), ("src/mod_a.rs", ""), ("src/dir_m/mod.rs", ""),
                          ("tests/one.rs", ""), ("tests/it/files/merged_f.rs", ""),
                          ("Cargo.toml", '[package]\nname = "wz-a"\n\n[[test]]\nname = "declared"\n')):
            (crate / rel).parent.mkdir(parents=True, exist_ok=True)
            (crate / rel).write_text(text, encoding="utf-8")
        shaped = [Leg(f"wz-a:{n}", "wz-a", "hook", ("f",), filt, "") for n, filt in enumerate((
            "", "mod_a", "dir_m", "x::y::", "--test=one", "--test=merged_f", "--test-target=one",
            "--test-target=declared", "quic", "--test=nope", "--test-target=nope"))]
        got = filter_findings(shaped, root)
        # Red if a filter that covers its tests by where they are is refused, or if a name prefix,
        # a test file the package lacks or a target it does not declare passes.
        expect("a filter covers its tests by construction or is refused", [
            line.split("'")[1] for line in got] == ["wz-a:8", "wz-a:9", "wz-a:10"], got)
        # Red if the finding does not say which shape the row should take.
        expect("a name prefix is told the shapes that cover by construction",
               "name a module path" in got[0] and "name prefix" in got[0], got[0])
    for name, bad, word in (
        ("a token of no leg", '# h\n\n"a:*:0 f" = ""\n', "no token"),
        ("a token with a value", '# h\n\n"a:*:0" = "a|hook||"\n"a:*:0 f" = "x"\n', "holds a value"),
        ("a leg of three fields", '# h\n\n"a:*:0" = "a|hook|"\n', "package|scope"),
        ("a leg named for another package", '# h\n\n"b:*:0" = "a|hook||"\n', "is not named"),
    ):
        try:
            legs(parse(bad))
        except Malformed as err:
            expect(f"refused: {name}", word in str(err), err)
        else:
            raise AssertionError(f"row_table selftest: {name} was read")

    def table(*rows: tuple, header: str = "# h") -> str:
        return render(Table((header,), tuple(sorted((Row(*r) for r in rows), key=lambda x: x.key))))

    def refused_merge(name: str, word: str, *copies: str, path: str | None = LEGS_TABLE) -> None:
        try:
            # By its name: after starred copies, a reader of this file cannot say which parameter the
            # path is, and counts it as a file read (lane_digest.py).
            merge_tables(*copies, path=path)
        except Refused as err:
            expect(f"refused: {name}", word in str(err), err)
        else:
            expect(f"refused: {name}", False, "it merged")

    a, b = ("a:*:0", "a|hook||"), ("b:*:1", "b|lane||")
    base_m = table(a, ("a:*:0 f", ""), b, ("b:*:1 g", ""))
    ours_m = table(a, ("a:*:0 f", ""), ("a:*:0 x", ""), b, ("b:*:1 g", ""), ("c:*:2", "c|hook||"),
                   ("c:*:2 h", ""))
    theirs_m = table(a, ("a:*:0 f", ""), ("a:*:0 y", ""), b, ("d:*:3", "d|hook||"), ("d:*:3 k", ""))
    # Red if a row one side added is lost, a row one side removed comes back, or the rows of the
    # merge are not in key order.
    got = merge_tables(base_m, ours_m, theirs_m, LEGS_TABLE)
    expect("legs and tokens both sides add merge, and a removal holds", got == table(
        a, ("a:*:0 f", ""), ("a:*:0 x", ""), ("a:*:0 y", ""), b, ("c:*:2", "c|hook||"),
        ("c:*:2 h", ""), ("d:*:3", "d|hook||"), ("d:*:3 k", "")), got)
    commented = table(("a:*:0", "a|hook||", ("# why a",)), ("a:*:0 f", ""), b, ("b:*:1 g", ""))
    got = merge_tables(base_m, commented, table(a, ("a:*:0 f", ""), b), LEGS_TABLE)
    expect("a comment one side wrote merges with the other side's removal", got == table(
        ("a:*:0", "a|hook||", ("# why a",)), ("a:*:0 f", ""), b), got)
    expect("a row both sides added alike is one row", merge_tables(base_m, ours_m, ours_m) == ours_m)
    noted = table(("a:*:0", "a|hook||", ("# one",)), ("a:*:0 f", ""), b, ("b:*:1 g", ""))
    mine = table(("a:*:0", "a|hook||", ("# one", "# mine")), ("a:*:0 f", ""), b, ("b:*:1 g", ""))
    yours = table(("a:*:0", "a|hook||", ("# yours", "# one")), ("a:*:0 f", ""), b, ("b:*:1 g", ""))
    # Red if a note one side added above a row is dropped when the other side added one too.
    got = merge_tables(noted, mine, yours, LEGS_TABLE)
    expect("notes both sides added above one row are both kept", got == table(
        ("a:*:0", "a|hook||", ("# yours", "# one", "# mine")), ("a:*:0 f", ""), b, ("b:*:1 g", "")), got)
    added = (table(b), table(b, ("c:*:2", "c|hook||", ("# mine",))), table(b, ("c:*:2", "c|hook||", ("# yours",))))
    # Red if a row both sides added alike is refused for its notes, or loses one.
    got = merge_tables(*added, LEGS_TABLE)
    expect("a row both sides added keeps both notes", got == table(b, ("c:*:2", "c|hook||", ("# mine", "# yours"))), got)
    refused_merge("a row both sides added differently", "both sides", table(b), table(b, ("c:*:2", "c|hook||")),
                  table(b, ("c:*:2", "c|lane||")))
    # Red if two legs of one name both sides added are merged into one leg of both tokens.
    refused_merge("a leg of one name both sides added with other tokens", "added on both sides",
                  table(b), table(b, ("c:*:2", "c|hook||"), ("c:*:2 h", "")),
                  table(b, ("c:*:2", "c|hook||"), ("c:*:2 h", ""), ("c:*:2 k", "")))
    got = merge_tables(table(b), table(b, ("c:*:2", "c|hook||", ("# mine",)), ("c:*:2 h", "")),
                       table(b, ("c:*:2", "c|hook||"), ("c:*:2 h", "")), LEGS_TABLE)
    expect("a leg both sides added with the same tokens is one leg",
           got == table(b, ("c:*:2", "c|hook||", ("# mine",)), ("c:*:2 h", "")), got)
    # The ancestor's legs are not one test run a side wrote: tokens both sides add to one merge.
    got = merge_tables(table(b), table(b, ("b:*:1 x", "")), table(b, ("b:*:1 y", "")), LEGS_TABLE)
    expect("tokens both sides add to an ancestor's leg merge",
           got == table(b, ("b:*:1 x", ""), ("b:*:1 y", "")), got)
    refused_merge("comments one side rewrote and the other added to", "comments", noted,
                  table(("a:*:0", "a|hook||", ("# 1",)), ("a:*:0 f", ""), b, ("b:*:1 g", "")), mine)
    refused_merge("a row both sides changed differently", "both sides",
                  base_m, table(a, ("a:*:0 f", ""), ("b:*:1", "b|hook||"), ("b:*:1 g", "")),
                  table(a, ("a:*:0 f", ""), ("b:*:1", "b|lane|t::|"), ("b:*:1 g", "")))
    refused_merge("a row one side changed and the other removed", "both sides",
                  base_m, table(a, ("a:*:0 f", ""), ("b:*:1", "b|hook||"), ("b:*:1 g", "")),
                  table(a, ("a:*:0 f", "")))
    refused_merge("a header both sides changed differently", "the header", base_m,
                  table(a, ("a:*:0 f", ""), b, ("b:*:1 g", ""), header="# one"),
                  table(a, ("a:*:0 f", ""), b, ("b:*:1 g", ""), header="# two"))
    orphan = (base_m, table(a, ("a:*:0 f", "")),
              table(a, ("a:*:0 f", ""), b, ("b:*:1 g", ""), ("b:*:1 h", "")))
    # Red if the merged rows are not read as the table the path names.
    refused_merge("a token row left without its leg", "reader takes", *orphan)
    expect("a table of no known path is not read as legs", "b:*:1 h" in merge_tables(*orphan, None))
    refused_merge("a copy that is no table", "no row table", base_m, "x\n", base_m)
    p = ("off_axis p", "why")
    got = merge_tables(table(p), table(p, ("off_axis p f", "`f` gates x")),
                       table(p, ("off_axis p g", "`g` gates y")), SURFACE_TABLE)
    expect("two clauses for one package merge as two rows", got == table(
        p, ("off_axis p f", "`f` gates x"), ("off_axis p g", "`g` gates y")), got)
    # Red if a test two lanes let go with other words is a conflict, if the reason kept is the side's
    # and not the words', or if a row one side took back (its test is listed again) comes back.
    gone = (table(b), table(b, ("L :: p|t|x", "replaced by y")), table(b, ("L :: p|t|x", "held by y"), ("L :: p|t|z", "w")))
    got = merge_tables(*gone, path=REASONS)
    expect("one test two lanes let go keeps one reason, whichever side holds it",
           got == merge_tables(gone[0], gone[2], gone[1], REASONS)
           == table(b, ("L :: p|t|x", "held by y"), ("L :: p|t|z", "w")), got)
    expect("a reason one side reworded is that side's",
           merge_tables(gone[1], gone[1], table(b, ("L :: p|t|x", "replaced by another test")), REASONS)
           == table(b, ("L :: p|t|x", "replaced by another test")))
    expect("a row one side took back stays away beside the other's new row",
           merge_tables(gone[1], table(b), table(b, ("L :: p|t|x", "replaced by y"), ("L :: p|t|z", "w")), REASONS)
           == table(b, ("L :: p|t|z", "w")))
    refused_merge("a reason one side reworded and the other took back", "both sides",
                  gone[1], table(b), table(b, ("L :: p|t|x", "other")), path=REASONS)
    refused_merge("two values of a table that is no list of reasons", "both sides", *gone, path=SURFACE_TABLE)
    # Red if the text merge a refused merge leaves is not written at the marker size git asked for
    # (%L): the inner merge of a history's two merge bases asks for markers two longer than the
    # outer merge's, and its conflicts stay inside the outer region only at that size.
    with tempfile.TemporaryDirectory(prefix="wz-row-table-") as held:
        for size in (MARKER_SIZE, MARKER_SIZE + 2):
            o, x, y = (pathlib.Path(held, name) for name in ("o", "a", "b"))
            o.write_text(base_m, encoding="utf-8")
            x.write_text(table(a, ("a:*:0 f", ""), ("b:*:1", "b|hook||"), ("b:*:1 g", "")), encoding="utf-8")
            y.write_text(table(a, ("a:*:0 f", ""), ("b:*:1", "b|lane|t::|"), ("b:*:1 g", "")),
                         encoding="utf-8")
            status, _why = merge_files(o, x, y, LEGS_TABLE, size)
            got = sorted({len(run) for run in re.findall(r"^(<+|>+) ", x.read_text(encoding="utf-8"), re.M)})
            expect(f"a refused merge leaves markers of the {size} characters asked for",
                   status == 1 and got == [size], (status, got))
    lines = "docs/deterministic-tests/python-system-layer.tsv"

    def tsv(*rows: str, head: str = "# h") -> str:
        return "\n".join([head, "path\twhy", *rows]) + "\n"

    one, two, three, four = "a.rs\t1", "b.rs\t2", "c.rs\t3", "d.rs\t4"
    # Red if two rows that stand side by side are a conflict, which is what the merge is for.
    got = merge_tables(tsv(two, three), tsv("b.rs\t9", three), tsv(two, "c.rs\t8"), lines)
    expect("two sides that change neighbouring rows merge", got == tsv("b.rs\t9", "c.rs\t8"), got)
    got = merge_tables(tsv(two), tsv(one, two, four), tsv(three), lines)
    expect("rows added and removed at one place merge in key order", got == tsv(one, three, four), got)
    got = merge_tables(tsv(two, one), tsv(two, one, four), tsv(two, three, one), lines)
    expect("a table not in key order keeps its order, a row after the one before it on its side",
           got == tsv(two, three, one, four), got)
    # Red if a table both sides added is a conflict, though its rows are not.
    got = merge_tables("", tsv(one), tsv(two), lines)
    expect("a table both sides added holds the rows of both", got == tsv(one, two), got)
    refused_merge("a line both sides changed differently", "changed on both sides",
                  tsv(one), tsv("a.rs\t5"), tsv("a.rs\t6"), path=lines)
    refused_merge("a line one side changed and the other removed", "removed on the other",
                  tsv(one, two), tsv("a.rs\t5", two), tsv(two), path=lines)
    refused_merge("a line both sides added differently", "added on both sides",
                  tsv(two), tsv(one, two), tsv("a.rs\t5", two), path=lines)
    refused_merge("a head both sides changed differently", "the head",
                  tsv(one), tsv(one, head="# x"), tsv(one, head="# y"), path=lines)
    refused_merge("a line table with a key twice", "twice", tsv(one), tsv(one, "a.rs\t5"), tsv(one), path=lines)
    refused_merge("a line that is no row", "that is no row", tsv(one), tsv(one, "note"), tsv(one), path=lines)
    refused_merge("a file with no columns", "no table", tsv(one), "# h\n", tsv(one), path=lines)
    refused_merge("a comment above no row", "above no row", tsv(one), tsv(one, "# note"), tsv(one), path=lines)
    headed = [tsv(one, head=h) for h in ("# h", "# h\n# mine", "# h\n# yours")]
    # Red if a note each side added to the head is a conflict, or one of the two is lost.
    got = merge_tables(*headed, lines)
    expect("notes both sides added to the head are both kept", got == tsv(one, head="# h\n# mine\n# yours"), got)
    weights = "scripts/lib/c1cn_census_weights.tsv"
    # Red if a table keyed by a row's first word is read by its first cell, whose rows hold no tab, or a
    # comment past the head leaves the row it stands above.
    got = merge_tables("# w\na:*:1 3\nc:*:2 4\n", "# w\na:*:1 3\nb:*:9 7  # b\nc:*:2 4\n",
                       "# w\na:*:1 3\n# of the first\nbb:*:8 6\nc:*:2 5\n", weights)
    expect("rows of a first word, two added at one place and one changed, merge with their comments",
           got == "# w\na:*:1 3\nb:*:9 7  # b\n# of the first\nbb:*:8 6\nc:*:2 5\n", got)
    refused_merge("a weight both sides changed differently", "changed on both sides",
                  "a:*:1 3\n", "a:*:1 4\n", "a:*:1 5\n", path=weights)
    refused_merge("a row of a first word alone", "no row", "a:*:1 3\n", "a:*:1 3\nb:*:2\n", "a:*:1 3\n", path=weights)
    refused_merge("a row that opens with a space", "no row", "a:*:1 3\n", "a:*:1 3\n b:*:2 1\n", "a:*:1 3\n", path=weights)
    killers = "scripts/lib/verdict_leg_killers.tsv"
    # Red if two rows whose first cells are one are read as one key where the key is two cells.
    got = merge_tables("A\tsever\tx\n", "A\tsever\tx\nA\twiden\ty\n", "A\tboundary\tz\nA\tsever\tx\n", killers)
    expect("a key of two cells", got == "A\tboundary\tz\nA\tsever\tx\nA\twiden\ty\n", got)
    held_by = dict.fromkeys(LINE_TABLES, DRIVER) | dict.fromkeys(UNKEYED_TSV, "unspecified")
    expect("the tables git merges by their rows are no finding", undriven(held_by) == [], undriven(held_by))
    # Red if a table nobody listed, or one git merges as text, is let past: what a lane then learns
    # of it is a text conflict that returns its item.
    unlisted = undriven(held_by | {"docs/new.tsv": "unspecified"})
    expect("a tracked .tsv nobody listed is refused", len(unlisted) == 1 and unlisted[0].startswith("docs/new.tsv: "), unlisted)
    textual = undriven(held_by | {weights: "unspecified"})
    expect("a listed table git merges as text is refused", len(textual) == 1 and "'unspecified'" in textual[0], textual)
    gone = undriven({path: how for path, how in held_by.items() if path != killers})
    expect("a listed table git tracks no more is refused", len(gone) == 1 and gone[0].startswith(killers), gone)
    pend = f"{PENDING_ROWS}C1z.0123456789ab.txt"
    # Red if a file two items carry under one name is a conflict for what was written above its rows, or
    # the merge says other than that by which side it is asked from.
    plain, noted = "# h\na :: p|t|x\n", "# h\n# Carried from a run\na :: p|t|x\n"
    expect("one pending file of two items merges to the one that says its rows alone",
           merge_tables("", plain, noted, pend) == plain and merge_tables("", noted, plain, pend) == plain)
    refused_merge("a pending file of other rows under one name", "other rows", "", plain, plain + "b :: p|t|y\n", path=pend)
    lane = parse('# forms\n\n"base b" = "x,y"\n"forms s" = "a set"\n"forms s m" = "z"\n"forms s n" = ""\n')
    expect("a set's forms on a base are the base's features and each member's",
           forms(lane, "s", "b") == [("m", "x,y,z"), ("n", "x,y")], forms(lane, "s", "b"))
    expect("a set's forms on no base are its members' own", forms(lane, "s") == [("m", "z"), ("n", "")],
           forms(lane, "s"))
    for what, text, name, base, word in (
            ("a set the table does not have", lane, "t", None, "no set"),
            ("a base the table does not have", lane, "s", "c", "no base"),
            ("a set with no form", parse('# f\n\n"forms s" = "a set"\n'), "s", None, "no form"),
            ("a member that is no feature list", parse('# f\n\n"forms s" = "x"\n"forms s m" = "a b"\n'),
             "s", None, "no feature list"),
            ("a base with no feature", parse('# f\n\n"base b" = ""\n"forms s" = "x"\n"forms s m" = "a"\n'),
             "s", "b", "no feature list"),
            ("a row of neither kind", parse('# f\n\n"forms s" = "x"\n"forms s m" = "a"\n"other" = "a"\n'),
             "s", None, "neither")):
        try:
            got_forms: object = forms(text, name, base)
        except Malformed as err:
            got_forms = str(err)
        # Red if a lane that asks for a form the table does not hold is handed an empty matrix.
        expect(f"{what} is refused", isinstance(got_forms, str) and word in got_forms, got_forms)
    derived = parse('# GENERATED by a deriver\n\n"forms d" = "derived"\n"forms d x" = "p,q"\n')
    # Red if a set of the derived table is not read beside the written one.
    expect("the tables of lane forms are read as one", forms([lane, derived], "d") == [("x", "p,q")]
           and forms([lane, derived], "s", "b") == [("m", "x,y,z"), ("n", "x,y")])
    twice = parse('# f\n\n"forms s" = "again"\n"forms s m" = "a"\n')
    try:
        doubled: object = forms([lane, twice], "s")
    except Malformed as err:
        doubled = str(err)
    # Red if a set two tables hold is read from whichever comes first.
    expect("a set two tables hold is refused", isinstance(doubled, str) and "two tables" in doubled, doubled)
    expect("one form of a set is its feature list", form([lane, derived], "s", "m") == "z")
    try:
        absent: object = form([lane], "s", "o")
    except Malformed as err:
        absent = str(err)
    # Red if a lane that names a form the set lacks is handed an empty feature list, the defaults.
    expect("a form the set lacks is refused", isinstance(absent, str) and "no form 'o'" in absent, absent)
    written = '# forms\n\n"forms r" = "a resolution"\n"forms r c" = "a,b"\n'
    # Red if a resolution read again after its manifests moved, giving the same list, fails the lane:
    # only the list is compared, not the inputs it came from.
    expect("a row that says what the build reads holds",
           hold([("t.toml", written)], "r", "c", "a,b", "cargo's resolution") is None)
    moved = hold([("t.toml", written)], "r", "c", "a,c", "cargo's resolution")
    # Red if a resolution that moved passes, or the sentence does not say which row, where, from
    # what to what, and that the row is written over.
    expect("a row that says other than the build reads fails, naming the row, its line and both lists",
           moved == """the row "forms r c" (t.toml:4) says 'a,b', and cargo's resolution is 'a,c': """
                    "write 'a,c' in that row", moved)
    regenerated = hold([("d.toml", render(derived))], "d", "x", "p", "the header")
    # Red if a derived row is to be written over by hand, which the next derivation would undo.
    expect("a derived row that the build contradicts names the derivation, not the row",
           regenerated is not None and "(d.toml:4)" in regenerated and "write the table again" in regenerated,
           regenerated)
    replayed = replay(json.loads((ROOT / REPLAY).read_text(encoding="utf-8")))
    for line in replayed.mismatches:
        print(f"row_table selftest: replay {line}")
    # Red if a merge of the replay comes out other than its recorded verdict.
    expect("every replayed merge has its recorded verdict", not replayed.mismatches, len(replayed.mismatches))
    expect("the replay has cases of both tables", set(replayed.counts) == {"legs", "surface"}, replayed.counts)
    for name, counts in sorted(replayed.counts.items()):
        print(f"row_table selftest: replay {name}: " + ", ".join(f"{counts[v]} {v}" for v in VERDICTS))
    print(f"row_table selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--new-legs", metavar="BASE..HEAD")
    mode.add_argument("--merge", nargs="+", type=pathlib.Path, metavar="PATH",
                      help="the ancestor's, our and their copy, and the table's path")
    parser.add_argument("--marker-size", type=int, default=MARKER_SIZE, metavar="N",
                        help="the size of the conflict markers git asks the merge for (%%L)")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.merge:
        if len(args.merge) not in (3, 4):
            print("row_table: FAIL --merge takes O A B and the table's path", file=sys.stderr)
            return 1
        path = args.merge[3].as_posix() if len(args.merge) == 4 else None
        status, why = merge_files(*args.merge[:3], path, args.marker_size)
        if why:
            print(f"row_table: FAIL {why}", file=sys.stderr)
        return status
    if args.new_legs:
        try:
            findings = range_findings(ROOT, args.new_legs)
        except ValueError as err:
            print(f"row_table: NOT JUDGED: {err}", file=sys.stderr)
            return 2
        for line in findings:
            print(f"row_table: FAIL {line}")
        return 1 if findings else 0
    findings = check(ROOT)
    for line in findings:
        print(f"row_table: FAIL {line}")
    if findings:
        return 1
    print(f"row_table: PASS -- {len(TABLES) + len(LINE_TABLES)} tables in the form")
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
