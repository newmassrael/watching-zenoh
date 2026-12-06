#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""(no register item) -- a row table: a registry kept as data, one row a line, read by every program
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

## Interface

    TABLES, LEGS_TABLE, SURFACE_TABLE    the row tables of this tree, from the root
    Malformed                            a ValueError: a text that is no row table, or a table
                                         whose rows mean nothing to their reader
    parse(text) -> Table                 Table(header, rows), each Row(key, value, comments)
    render(table) -> str
    grouped(table, prefix) -> {name: (value, {member: value})}
                                         the rows `"<prefix> <name>"` and
                                         `"<prefix> <name> <member>"` of a table
    legs(table) -> list[Leg]             the legs of a table of legs, in key order
    legs_text(rows) -> str               a table of legs from `package|scope|tokens|filter|handoff`
                                         rows, each named for its place, for a selftest's fixture

    python3 scripts/lib/row_table.py --selftest
    python3 scripts/lib/row_table.py --check       every table of TABLES is in the form, reads as
                                                   tomllib reads it, and its reader takes it
    python3 scripts/lib/row_table.py --legs PATH   the legs of a table, one a line: the name, a
                                                   tab, and `package|scope|tokens|filter|handoff`
                                                   with the tokens joined by commas
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys
import tomllib
from dataclasses import dataclass

ROOT = pathlib.Path(__file__).resolve().parents[2]

#: The legs of `scripts/lib/nondefault-tests-gate.sh`.
LEGS_TABLE = "scripts/lib/nondefault_test_legs.toml"
#: The `OFF_AXIS` and `AXIS_REACHABLE` rows of `scripts/lib/feature_public_surface_census.py`.
SURFACE_TABLE = "scripts/lib/feature_surface_rows.toml"
TABLES = (LEGS_TABLE, SURFACE_TABLE)

_KEY = r'[^"\\\x00-\x1f\x7f]+'
_VALUE = r'(?:[^"\\\x00-\x1f\x7f]|\\["\\])*'
_ROW = re.compile(rf'"({_KEY})" = "({_VALUE})"')
_UNESCAPE = re.compile(r'\\(["\\])')


class Malformed(ValueError):
    pass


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


# --- the check ------------------------------------------------------------------------------------


def check(root: pathlib.Path = ROOT) -> list[str]:
    findings: list[str] = []
    for path in TABLES:
        try:
            text = (root / path).read_text(encoding="utf-8")
            table = parse(text)
            if tomllib.loads(text) != table.values():
                findings.append(f"{path}: tomllib reads other rows than this reader")
            if path == LEGS_TABLE:
                legs(table)
            else:
                for prefix in ("off_axis", "axis_reachable"):
                    grouped(table, prefix)
        except (OSError, ValueError, tomllib.TOMLDecodeError) as err:
            findings.append(f"{path}: {err}")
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

    good = ('# head\n\n"a" = "x \\"q\\" \\\\ y"\n"b" = ""\n\n# about c\n# more\n"c" = "z"\n')
    table = parse(good)
    # Red if a value is read without its escapes undone, or a comment leaves its row.
    expect("rows, values and comments read", table.rows == (
        Row("a", 'x "q" \\ y'), Row("b", ""), Row("c", "z", ("# about c", "# more"))), table)
    expect("the header reads", table.header == ("# head",), table.header)
    # Red if `render` writes another text than the one it read.
    expect("render writes the text back", render(table) == good)
    expect("tomllib reads the same rows", tomllib.loads(good) == table.values(), tomllib.loads(good))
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
    print(f"row_table selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--legs", type=pathlib.Path, metavar="PATH")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.legs:
        try:
            listed = legs(parse(args.legs.read_text(encoding="utf-8")))
        except (OSError, ValueError) as err:
            print(f"row_table: FAIL {args.legs}: {err}", file=sys.stderr)
            return 1
        for leg in listed:
            print(f"{leg.name}\t{leg.row}")
        return 0
    findings = check()
    for line in findings:
        print(f"row_table: FAIL {line}")
    if findings:
        return 1
    print(f"row_table: PASS -- {len(TABLES)} tables in the form")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
