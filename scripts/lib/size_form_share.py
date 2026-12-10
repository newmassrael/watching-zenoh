#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- how much of a library's text is form: copies of a body or
of a line that one source made more than once, read off one log of
`size_ledger_gate.py --explain --lines`.

## What it reads

The lines listing of each side of a case: each body whose demangled name the expression given to
`--lines` matches, its bytes, and its bytes by the file and line they are read from, each with
the owner of its file. Given `--lines '.'`, that is every body of the case on both sides.

## What it gives

For each side of each case, by area (the areas of deploy/size_ledger.json, placed by the
gate's own `side_rules`, `owner_rule` and name rules) and, where cells are named, by cell. A
cell is `--cell NAME=RE`, which takes a body whose demangled name the expression matches, or
`--cell NAME@owner=RE`, which takes a row whose owner (a wz module path, a pico file) it
matches: each row goes to the first cell, in the order given, that takes its body or itself, so a
cell named for a body's work outranks the owners of the lines inlined into it, and two
expressions under one name add to one cell:

1. GENERIC COPIES: bodies that are instances of one function, the same name once each list of
   generic arguments is taken out (`generic_identity`): every one but the largest.
2. INLINE COPIES: among the bodies left, the bytes one source line puts into more than one body:
   every share of the line but the largest.
3. THE REST: the bytes no copy explains.

(1) and (2) bound what replacing form can take from above: a body held out of line, or made
generic over less, costs a call or a word at each place that reaches it, which is not
subtracted here. (3) is not work shown needed, only work no copy explains.

A row of no source line, or of an owner no rule places, is placed with the area that holds most
of its body's other bytes; a body a name rule matches is that rule's area whole, as the gate
places it. Bytes of a body the listing gives no row stay with its cell and no area.

## What it does not claim

- That its area sums are the gate's: the gate places a byte of no line by its frame, which the
  listing does not print.
- That the instances of one function hold the same code: only that one source made them.

    python3 scripts/lib/size_form_share.py --log LOG [--case CASE] [--cell NAME[@owner]=RE ...]
        [--json]
    python3 scripts/lib/size_form_share.py --selftest
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import size_ledger_gate as ledger  # noqa: E402  (the areas' rules, one copy)

CASE = re.compile(r"^  size-ledger: ([a-z0-9][a-z0-9-]*): ")
SECTION = re.compile(r"^  size-ledger lines: (wz|pico): \d+ bodies ")
BODY = re.compile(r"^    \s*(\d+) B  (.+)$")
ROW = re.compile(r"^      \s*(\d+)  (.+?)  (\S+):(\d+|-)$")
NO_LINE = re.compile(r"^      \s*(\d+)  \(no source line")
UNPLACED = "(unplaced)"
OTHER = "(other)"
PARTS = ("generic", "inline", "rest")
Cells = list[tuple[str, "re.Pattern[str]", bool]]
Shares = dict[str, dict[str, dict[str, int]]]


@dataclass
class Row:
    size: int
    owner: str | None
    source: str | None
    line: int | None

    def key(self) -> tuple[str, int] | None:
        return None if self.source is None or self.line is None else (self.source, self.line)


@dataclass
class Body:
    size: int
    name: str
    rows: list[Row] = field(default_factory=list)


@dataclass
class Listing:
    case: str
    side: str
    bodies: list[Body] = field(default_factory=list)


def read_log(text: str) -> list[Listing]:
    """Each lines listing of the log, under the case the log named last before it."""
    out: list[Listing] = []
    case = ""
    listing: Listing | None = None
    body: Body | None = None
    for line in text.splitlines():
        named = CASE.match(line)
        if named:
            case = named.group(1)
        section = SECTION.match(line)
        if section:
            listing = Listing(case, section.group(1))
            out.append(listing)
            body = None
            continue
        if listing is None:
            continue
        found = BODY.match(line)
        if found:
            body = Body(int(found.group(1)), found.group(2))
            listing.bodies.append(body)
            continue
        row = ROW.match(line)
        bare = NO_LINE.match(line)
        if body is not None and row:
            owner = None if row.group(2) == ledger.NO_OWNER else row.group(2)
            at = None if row.group(4) == "-" else int(row.group(4))
            body.rows.append(Row(int(row.group(1)), owner, row.group(3), at))
        elif body is not None and bare:
            body.rows.append(Row(int(bare.group(1)), None, None, None))
        else:
            # Any other line ends the listing: the log goes on with another report.
            listing = body = None
    return out


def generic_identity(name: str) -> str:
    """The function a body is an instance of: its name with each list of generic arguments (a
    `<` after a name or after `::`) taken out, the `<` of a qualified path kept."""
    out: list[str] = []
    dropped: list[bool] = []
    for i, ch in enumerate(name):
        if ch == "<":
            before = name[:i]
            drop = any(dropped) or before.endswith("::") or before[-1:].isalnum() or before[-1:] == "_"
            dropped.append(drop)
            if not drop:
                out.append(ch)
        elif ch == ">" and dropped and name[i - 1:i] != "-":
            if not dropped.pop():
                out.append(ch)
        elif not any(dropped):
            out.append(ch)
    return re.sub(r"::(?=::|$)", "", "".join(out))


def area_of(rules: ledger.Rules, owner: str | None) -> str | None:
    """The area the owner rules place `owner` in; None for no owner or one no rule places."""
    prefix = None if owner is None else ledger.owner_rule(rules, owner)
    return None if prefix is None else rules.owners[prefix]


def placed(rules: ledger.Rules, body: Body) -> list[tuple[Row, str]]:
    """Each row of `body` with its area: the area of a name rule the body's name matches, else
    the row's owner's, else the area of most of the body's placed bytes."""
    base = ledger.clone_base(body.name)
    for _key, pattern, area in rules.names:
        if pattern.search(base):
            return [(row, area) for row in body.rows]
    weights: dict[str, int] = {}
    for row in body.rows:
        area = area_of(rules, row.owner)
        if area is not None:
            weights[area] = weights.get(area, 0) + row.size
    home = max(sorted(weights), key=lambda a: weights[a]) if weights else UNPLACED
    return [(row, area_of(rules, row.owner) or home) for row in body.rows]


def cell_of(cells: Cells, name: str, owner: str | None = None) -> str:
    """The first cell that takes a row of owner `owner` in the body named `name` (a cell of
    the body by its name, a cell of the row by its owner), or `OTHER`. A row of no owner, and
    the bytes of a body no row gives, are taken by the body's name alone."""
    for cell, pattern, of_owner in cells:
        if pattern.search(name if not of_owner else owner or "") and (not of_owner or owner):
            return cell
    return OTHER


def shares(listing: Listing, rules: ledger.Rules, cells: Cells) -> Shares:
    """Each part's bytes of the listing, by area and by cell: {"area": {area: {part: bytes}},
    "cell": {cell: {part: bytes}}}."""
    out: Shares = {"area": {}, "cell": {}}

    def add(area: str | None, cell: str, part: str, size: int) -> None:
        if area is not None:
            out["area"].setdefault(area, dict.fromkeys(PARTS, 0))[part] += size
        out["cell"].setdefault(cell, dict.fromkeys(PARTS, 0))[part] += size

    instances: dict[str, list[Body]] = {}
    for body in listing.bodies:
        instances.setdefault(generic_identity(body.name), []).append(body)
    kept: list[Body] = []
    for members in instances.values():
        members.sort(key=lambda b: (-b.size, b.name))
        kept.append(members[0])
        for body in members[1:]:
            for row, area in placed(rules, body):
                add(area, cell_of(cells, body.name, row.owner), "generic", row.size)
            add(None, cell_of(cells, body.name), "generic", body.size - sum(row.size for row in body.rows))
    # The one share of each line that is kept: the first of its largest.
    first: dict[tuple[str, int], tuple[int, int]] = {}
    held: dict[tuple[str, int], int] = {}
    for b, body in enumerate(kept):
        for r, row in enumerate(body.rows):
            key = row.key()
            if key is None:
                continue
            held[key] = held.get(key, 0) + 1
            if key not in first or row.size > kept[first[key][0]].rows[first[key][1]].size:
                first[key] = (b, r)
    for b, body in enumerate(kept):
        for r, (row, area) in enumerate(placed(rules, body)):
            key = row.key()
            copy = key is not None and held[key] > 1 and first[key] != (b, r)
            add(area, cell_of(cells, body.name, row.owner), "inline" if copy else "rest", row.size)
        add(None, cell_of(cells, body.name), "rest", body.size - sum(row.size for row in body.rows))
    return out


def table(title: str, groups: dict[str, dict[str, int]]) -> list[str]:
    """The rows of one grouping, largest first, with its total."""
    lines = [f"  {title:<28} {'bytes':>8} {'generic':>8} {'inline':>8} {'rest':>8}"]
    total = dict.fromkeys(PARTS, 0)
    for key, parts in sorted(groups.items(), key=lambda kv: (-sum(kv[1].values()), kv[0])):
        lines.append(f"  {key:<28} {sum(parts.values()):>8} " + " ".join(f"{parts[p]:>8}" for p in PARTS))
        for p in PARTS:
            total[p] += parts[p]
    lines.append(f"  {'total':<28} {sum(total.values()):>8} " + " ".join(f"{total[p]:>8}" for p in PARTS))
    return lines


def parse_cells(given: list[str]) -> Cells:
    """The cells given as NAME=RE (by the body's name) or NAME@owner=RE (by the row's owner), in
    their order."""
    cells: Cells = []
    for item in given:
        name, sep, expr = item.partition("=")
        of_owner = name.endswith("@owner")
        name = name.removesuffix("@owner")
        if not sep or not name:
            raise ValueError(f"a cell is NAME=RE or NAME@owner=RE, not {item!r}")
        cells.append((name, re.compile(expr), of_owner))
    return cells


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="size_form_share.py")
    parser.add_argument("--log", type=Path)
    parser.add_argument("--case")
    parser.add_argument("--cell", action="append", default=[])
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--selftest", action="store_true")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.log is None:
        parser.error("--log or --selftest")
    try:
        cells = parse_cells(args.cell)
    except (ValueError, re.error) as e:
        print(f"size-form-share: {e}", file=sys.stderr)
        return 2
    spec = json.loads(ledger.LEDGER.read_text(encoding="utf-8"))
    listings = [x for x in read_log(args.log.read_text(encoding="utf-8", errors="replace"))
                if args.case in (None, x.case)]
    if not listings:
        print(f"size-form-share: {args.log} holds no lines listing"
              + (f" of {args.case}" if args.case else ""), file=sys.stderr)
        return 1
    report = {f"{x.case}:{x.side}": shares(x, ledger.side_rules(spec, x.side), cells) for x in listings}
    if args.json:
        print(json.dumps(report, indent=1, sort_keys=True))
        return 0
    for where, got in report.items():
        print(f"size-form-share: {where}")
        print("\n".join(table("area", got["area"])))
        if cells:
            print("\n".join(table("cell", got["cell"])))
    return 0


SAMPLE = """\
  size-ledger: case-a: function bytes by area
  size-ledger lines: wz: 4 bodies whose name matches '.', each byte by the file and line
         100 B  <m::S<u8>>::f
              60  wz_session_core::a  /wz/a.rs:10
              40  wz_session_core::a  /wz/a.rs:20
          80 B  <m::S<u16>>::f
              50  wz_session_core::a  /wz/a.rs:10
              30  wz_session_core::a  /wz/a.rs:20
          75 B  m::g
              30  wz_session_core::a  /wz/a.rs:10
              40  (no source line or frame: by the body's symbols)
          20 B  z_put
              20  wz_capi_coop  /wz/x.rs:5
  size-ledger lines: pico: 1 bodies whose name matches '.', each byte by the file and line
          12 B  _z_put
              12  src/api/api.c  /p/src/api/api.c:7
  size-ledger: case-b: something else
"""


def selftest() -> int:
    failures = 0

    def expect(what: str, ok: bool, got: object) -> None:
        nonlocal failures
        if not ok:
            failures += 1
            print(f"  size-form-share selftest FAIL: {what}: {got!r}", file=sys.stderr)

    for name, want in (("<a::S<u8, b::T<i32>>>::f::<X>", "<a::S>::f"),
                       ("core::ptr::drop_in_place::<a::B<C>>", "core::ptr::drop_in_place"),
                       ("<F as core::ops::Fn<(A,)>>::call", "<F as core::ops::Fn>::call"),
                       ("x::<fn() -> u8>", "x"),
                       ("<m::S<u8>>::f::{closure#0}", "<m::S>::f::{closure#0}"),
                       ("z_put", "z_put")):
        expect(f"the identity of {name}", generic_identity(name) == want, generic_identity(name))
    listings = read_log(SAMPLE)
    expect("two listings, the case each is under", [(x.case, x.side, len(x.bodies)) for x in listings]
           == [("case-a", "wz", 4), ("case-a", "pico", 1)], [(x.case, x.side) for x in listings])
    rows = listings[0].bodies[2].rows
    expect("a row of no line is read with no owner", rows[1] == Row(40, None, None, None), rows)
    rules = ledger.Rules(names=(("^_?z[a-z]?_", re.compile("^_?z[a-z]?_"), "doors"),),
                         owners={"wz_session_core": "sessions", "wz_capi_coop": "sessions"}, separator="::")
    got = shares(listings[0], rules, parse_cells([r"put=::f$", r"g=::g$"]))
    expect("the generic copy, an inline copy of a line and the rest by area",
           got["area"] == {"sessions": {"generic": 80, "inline": 30, "rest": 140},
                           "doors": {"generic": 0, "inline": 0, "rest": 20}}, got["area"])
    expect("the bytes a body's rows do not give stay with its cell",
           got["cell"]["g"] == {"generic": 0, "inline": 30, "rest": 45}, got["cell"])
    expect("a body no cell names is the other cell", got["cell"][OTHER]["rest"] == 20, got["cell"])
    expect("the cell of a generic function holds its copies",
           got["cell"]["put"] == {"generic": 80, "inline": 0, "rest": 100}, got["cell"])
    try:
        parse_cells(["no-expression"])
        expect("a cell with no expression is refused", False, "accepted")
    except ValueError:
        pass
    by_owner = shares(listings[0], rules, parse_cells([r"g=::g$", r"door@owner=^wz_capi_coop$",
                                                         r"a@owner=::a$"]))["cell"]
    expect("a cell of the body's name outranks the owner of a line inlined into it",
           by_owner["g"] == {"generic": 0, "inline": 30, "rest": 45}, by_owner)
    expect("a cell of owners takes the rows of its owners, a generic copy's too",
           by_owner["door"]["rest"] == 20 and by_owner["a"] == {"generic": 80, "inline": 0, "rest": 100},
           by_owner)
    expect("two expressions under one name are one cell",
           shares(listings[0], rules, parse_cells([r"x=::g$", r"x@owner=::a$"]))["cell"]["x"]
           == {"generic": 80, "inline": 30, "rest": 145}, "cells")
    expect("a log of no listing holds none", read_log("  size-ledger: c: x\n") == [], "listings")
    if failures:
        return 1
    print("size-form-share selftest: the identity, the reading, the copies and the cells hold")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
