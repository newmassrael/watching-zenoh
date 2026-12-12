#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the row tables of the design notes and of the logic census:
a row added now takes a name, not the next number, and a merge keeps the rows both sides added.

## The defect

The rows of the logic census's slices (`docs/zenoh-logic-as-sce-kinds/S*.md`) and of the tokio
exit's tables (`docs/design/tokio-engine-exit.md`, section 3.8 above all) are cited by their id
("S7 row 216", "section 3.8, row 12"), from other notes, from code comments and from the frozen
ledger. A lane that added a row took the next number on the base it branched from. Lanes run in
parallel, so two lanes took one number for two rows, and the two rows also met at one place, the
end of the table, as a text conflict, though no row of theirs conflicted. Each merge then
renumbered a row by hand and rewrote the citations of it, which in the frozen ledger cannot be
rewritten. Of the merges from 2026-12-03 to 2026-12-07 whose parents, merged again, conflicted in
these files (56 merges, 66 files, 75 conflicts): 60 conflicts held table rows alone, 10 of them a
number both sides gave to a row of their own, 7 a row both sides changed; 15 held prose.

## The rule, and why it is two parts

A number is the next free one on a base; it is a fact of the order in which lanes reach main,
which no lane knows. The ledger's rounds and the ABI's numbers are such facts that programs read,
so the landing queue gives them at landing (`scripts/file-round.sh`,
`docs/design/abi-revision-at-landing.md`). A row's id is read only by the citations of it, so it
needs no order at all, only a name no other row of its file carries, which the lane that writes
the row can choose alone: an id made without coordination, as a Change-Id is, or as Alembic's
revision ids are where Django's numbered migrations collide and need a merge migration.
Numbering at landing was not taken: the queue would rewrite citations in other files, and the
frozen ledger cites rows by number.

Names end the collisions of ids, not the text conflict at the shared end of a table. That is the
conflict git's `merge=union` and the changelog-fragment tools (towncrier, reno) exist for, and
this tree already merges its TOML row tables key by key (`scripts/lib/row_table.py`). A union
alone was not taken: it keeps both lines of an id two rows carry, and makes two rows of a row
both sides changed. So the merge here is by key, as row_table's is.

* A table whose header's first cell is `#` is a row table, and a row's first cell is its id.
* The ids the files of `CLOSED` held when numbering closed stay, so every citation of them
  holds. A row added after takes a NAME: lowercase words of letters and digits joined by `-`
  (`driven-reader`), no other row of its file carrying it, cited as "S7 row driven-reader".
  A name says what the row is; nothing about it depends on where or when it was added.

## Merging the files by their rows

`--merge O A B [P]` is a git merge driver (`%O %A %B %P`). It makes git's text merge of the three
copies (`git merge-file --zdiff3`) and leaves every line that merged as git merged it. Each
conflict whose three sides hold table rows alone is merged by the rows' first cells: a row is
taken from the side that changed, added or removed it, or from either where both agree. Where
every side holds its rows in key order (the census's tables of crates and of files), so does the
merge; elsewhere a row the other side lacks goes after the row before it on its side and after
the rows our side added there. A conflict that holds a table's rule (two tables added at one
place), a conflict that holds any other line, a key twice in one side, a row both sides added or
changed differently, and a row one side changed and the other removed stay as git's conflict, with
the ancestor's lines. The driver ends 0 when no conflict is left and 1 otherwise, so the path
stays unmerged as it would with no driver; it never ends 2. Only lines inside git's conflicts are
written, so a re-merge without the driver (`scripts/lib/merge_keeps_parents_gate.py`) differs from
the driver's merge inside conflict regions alone.

What a merge cannot judge, a name both sides gave to two rows at two places of one file, is
judged by `--check` on the merged tree, as the readers of row_table's tables judge theirs, and by
the landing preflight on each merge it makes (`made_findings`, `scripts/lib/land_preflight.py`),
which returns the item whose merge makes such a finding as a conflict.

`.gitattributes` names the driver `wz-doc-rows` for `PATHS`; git config keeps a driver's command, so
each clone registers it once:

    git config merge.wz-doc-rows.driver \
      'python3 scripts/lib/doc_rows.py --merge %O %A %B %P --marker-size=%L || { [ $? -eq 2 ] && git merge-file --marker-size=%L %A %O %B; }'

%L is the size of the conflict markers git asks the merge for: two more than the outer merge's
where git first merges a history's two merge bases into one, so that inner merge's conflicts stay
inside the outer conflict's ancestor part. The text merge is made, and its conflicts read, at that
size.

git runs the program of our side's tree, and a tree from before this module, or from before
--marker-size, has none that takes the arguments: python ends 2 and writes nothing, and the second
half gives that merge git's text merge. The
landing queue's integrator installs the driver from `[land.merge.doc-rows]` of bx.toml.

## Interface

    PATHS, CLOSED                        the files the driver merges; the ids each numbered file
                                         held when numbering closed
    ROW_ID_LINE                          a table line whose first cell is a row id, numbered or
                                         named (the logic census's gate reads rows with it)
    row_key(line) -> str | None          a table line's first cell
    tables(text) -> list[Table]
    merge_rows(base, ours, theirs)       the lines of one conflict merged; `Refused` when not
    merge_files(O, A, B, path, marker_size=7)
                                         the driver's work, into A
    made_findings(path, before, after, closed)
                                         what --check finds of `after` that `before` did not hold

    python3 scripts/lib/doc_rows.py --selftest    the cases and the replay of the merges above
    python3 scripts/lib/doc_rows.py --check       every id of PATHS' row tables closed or a
                                                  name, no name or id twice, and .gitattributes
                                                  and [land.merge.doc-rows] naming PATHS
    python3 scripts/lib/doc_rows.py --merge O A B [P] [--marker-size=N]
                                                  merge three copies into A (above), its
                                                  conflicts with markers of N characters (7)
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import subprocess
import sys
import tempfile
from collections import Counter
from dataclasses import dataclass

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from wz_config import read_decl_toml  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]

CENSUS_DIR = "docs/zenoh-logic-as-sce-kinds"
#: The ids each file's row tables held when numbering closed: numbers, a run of them as
#: `<first>-<last>` under one prefix, and the other ids as they are. Never grows: a new row takes a name.
CLOSED: dict[str, str] = {
    "docs/design/tokio-engine-exit.md": "1-25",
    "docs/zenoh-logic-as-sce-kinds/S1.md": "1-103",
    "docs/zenoh-logic-as-sce-kinds/S2.md": "1-47 49-76 48a 48b 48c",
    "docs/zenoh-logic-as-sce-kinds/S3.md": "1-69",
    "docs/zenoh-logic-as-sce-kinds/S4.md": "1-100",
    "docs/zenoh-logic-as-sce-kinds/S5.md": "1-67 C1-C12 C15-C30 M1-M21",
    "docs/zenoh-logic-as-sce-kinds/S6.md": "1-116",
    "docs/zenoh-logic-as-sce-kinds/S7.md": "1-118 121-232",
    "docs/zenoh-logic-as-sce-kinds/S8.md": "1-77",
    "docs/zenoh-logic-as-sce-kinds/S9.md": "1-113",
    "docs/zenoh-logic-as-sce-kinds/S10.md": "1-98",
    "docs/zenoh-logic-as-sce-kinds/S11.md": "1-46",
    "docs/zenoh-logic-as-sce-kinds/S12.md": "1-59",
}
#: The files the driver merges: the numbered ones, and the census's tables keyed by a crate and a path.
PATHS = tuple(CLOSED) + (f"{CENSUS_DIR}/crates.md", f"{CENSUS_DIR}/files.md")
#: The name .gitattributes gives the driver.
DRIVER = "wz-doc-rows"
#: The landing queue's declaration of the driver: `[land.merge.<BX_MERGE>]` of bx.toml.
BX_TOML = "bx.toml"
BX_MERGE = "doc-rows"
BX_DRIVER = "python3 scripts/lib/doc_rows.py --merge %O %A %B %P --marker-size=%L"
#: The size of a conflict marker where git asks for none other (its `conflict-marker-size`).
MARKER_SIZE = 7
REPLAY = "scripts/lib/doc_rows_replay.json"
#: A replay case's verdict: the person's lines, the person's lines in another order, other lines,
#: merged where the person's lines could not be found, or refused.
VERDICTS = ("same", "same-rows", "differs", "unanchored", "refused")

LEGACY_ID = r"[0-9A-Z][0-9A-Za-z.-]*"
NAME = r"[a-z][a-z0-9]*(?:-[a-z0-9]+)*"
ROW_ID_LINE = re.compile(rf"^\|\s*({LEGACY_ID}|{NAME})\s*\|")
_LEGACY = re.compile(rf"{LEGACY_ID}\Z")
_NAME = re.compile(rf"{NAME}\Z")
_RULE = re.compile(r"^\|\s*:?-{3,}")
_CELL = re.compile(r"(?<!\\)\|")
_RUN = re.compile(r"([A-Z]*)(\d+)-([A-Z]*)(\d+)\Z")


class Refused(ValueError):
    """A conflict whose rows do not merge by key."""


def row_key(line: str) -> str | None:
    """The first cell of a table line, stripped; None for a line that is no table line."""
    if not line.startswith("|"):
        return None
    cells = _CELL.split(line)
    return cells[1].strip() if len(cells) > 2 else None


@dataclass(frozen=True)
class Table:
    line: int                              # the header's line, from 1
    head: str                              # the header's first cell
    rows: tuple[tuple[int, str], ...]      # each row below the rule: its line and its key


def tables(text: str) -> list[Table]:
    """Every table of a Markdown text: a run of table lines whose second line is the rule."""
    lines = text.split("\n")
    out: list[Table] = []
    i = 0
    while i < len(lines):
        if row_key(lines[i]) is None:
            i += 1
            continue
        start = i
        while i < len(lines) and lines[i].startswith("|"):
            i += 1
        if i - start < 2 or not _RULE.match(lines[start + 1]):
            continue
        rows = tuple((n + 1, key) for n in range(start + 2, i) if (key := row_key(lines[n])) is not None)
        out.append(Table(start + 1, row_key(lines[start]) or "", rows))
    return out


def closed_ids(spec: str) -> frozenset[str]:
    out: set[str] = set()
    for token in spec.split():
        m = _RUN.match(token)
        if m is not None and m.group(1) == m.group(3):
            out.update(f"{m.group(1)}{n}" for n in range(int(m.group(2)), int(m.group(4)) + 1))
        else:
            out.add(token)
    return frozenset(out)


# --- the merge ------------------------------------------------------------------------------------


def merge_rows(base: list[str], ours: list[str], theirs: list[str]) -> list[str]:
    """The lines of one conflict merged by their rows' keys (the module's docstring); `Refused`."""
    keyed: list[dict[str, str]] = []
    for side, lines in (("the ancestor's", base), ("our", ours), ("their", theirs)):
        rows: dict[str, str] = {}
        for line in lines:
            key = row_key(line)
            if key is None:
                raise Refused(f"{side} side holds a line that is no table row: {line[:60]!r}")
            # Two tables each side added at one place would be merged into one under our header.
            if _RULE.match(line):
                raise Refused(f"{side} side holds a table's rule, so the conflict is not rows of one table")
            if key in rows:
                raise Refused(f"{side} side holds the key {key!r} twice")
            rows[key] = line
        keyed.append(rows)
    b, o, t = keyed

    def merged(key: str) -> str | None:
        lb, lo, lt = b.get(key), o.get(key), t.get(key)
        if lo == lt:
            return lo
        if lb == lo:
            return lt
        if lb == lt:
            return lo
        what = ("added on both sides, differently" if lb is None
                else "changed on one side and removed on the other" if lo is None or lt is None
                else "changed on both sides, differently")
        raise Refused(f"the row {key!r} was {what}")

    out: list[tuple[str, str | None]] = [(key, merged(key)) for key in o]
    order = list(t)
    for i, key in enumerate(order):
        if key in o:
            continue
        line = merged(key)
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
        out.insert(at, (key, line))
    if all(list(side) == sorted(side) for side in (b, o, t)):
        return [line for _, line in sorted((k, line) for k, line in out if line is not None)]
    return [line for _, line in out if line is not None]


def _labels(label: str) -> tuple[str, str, str]:
    return f"{label} (ours)", f"{label} (ancestor)", f"{label} (theirs)"


def text_merge(base: pathlib.Path, ours: pathlib.Path, theirs: pathlib.Path, label: str,
               marker_size: int = MARKER_SIZE) -> tuple[str, int]:
    """git's text merge of the three copies, the ancestor's lines in each conflict, its markers
    `marker_size` characters long, and the count of conflicts."""
    mine, common, other = _labels(label)
    done = subprocess.run(["git", "merge-file", "-p", "--zdiff3", f"--marker-size={marker_size}",
                           "-L", mine, "-L", common, "-L", other,
                           str(ours), str(base), str(theirs)], capture_output=True)
    if done.returncode < 0 or done.returncode > 127:
        raise OSError(f"git merge-file failed (rc={done.returncode}): "
                      f"{done.stderr.decode('utf-8', 'replace').strip()}")
    return done.stdout.decode("utf-8"), done.returncode


def resolve(text: str, label: str, marker_size: int = MARKER_SIZE) -> tuple[str, list[str]]:
    """A text merge with each conflict of rows alone merged by key, and why each other one stays;
    the conflicts are those whose markers are `marker_size` characters long."""
    mine, common, other = (f"{'<' * marker_size} {_labels(label)[0]}",
                           f"{'|' * marker_size} {_labels(label)[1]}",
                           f"{'>' * marker_size} {_labels(label)[2]}")
    lines = text.split("\n")
    out: list[str] = []
    left: list[str] = []
    i = 0
    while i < len(lines):
        if lines[i] != mine:
            out.append(lines[i])
            i += 1
            continue
        sides: dict[str, list[str]] = {"ours": [], "base": [], "theirs": []}
        side = "ours"
        j = i + 1
        while j < len(lines) and lines[j] != other:
            if side == "ours" and lines[j] == common:
                side = "base"
            elif side == "base" and lines[j] == "=" * marker_size:
                side = "theirs"
            else:
                sides[side].append(lines[j])
            j += 1
        if j == len(lines) or side != "theirs":
            left.append(f"line {len(out) + 1}: a conflict this does not read")
            out.extend(lines[i:])
            break
        try:
            out.extend(merge_rows(sides["base"], sides["ours"], sides["theirs"]))
        except Refused as err:
            left.append(f"line {len(out) + 1}: {err}")
            out.extend(lines[i:j + 1])
        i = j + 1
    return "\n".join(out), left


def merge_files(base: pathlib.Path, ours: pathlib.Path, theirs: pathlib.Path,
                path: str | None, marker_size: int = MARKER_SIZE) -> tuple[int, str | None]:
    """A git merge driver's work: the merge written into `ours` and 0, or with the conflicts it
    leaves, their markers `marker_size` characters long (git's %L), and 1 with why each stays."""
    label = path or str(ours)
    try:
        text, conflicts = text_merge(base, ours, theirs, label, marker_size)
    except (OSError, UnicodeDecodeError) as err:
        mine, common, other = _labels(label)
        try:
            subprocess.run(["git", "merge-file", "-q", f"--marker-size={marker_size}",
                            "-L", mine, "-L", common, "-L", other,
                            str(ours), str(base), str(theirs)], check=False, capture_output=True)
        except OSError:
            pass
        return 1, f"{label} is left as git's text merge of the three copies: {err}"
    left: list[str] = []
    if conflicts:
        text, left = resolve(text, label, marker_size)
    # Bytes, so no platform turns the note's line ends into its own.
    ours.write_bytes(text.encode("utf-8"))
    if left:
        return 1, f"{label}: {len(left)} conflict(s) stay as git's: " + "; ".join(left)
    return 0, None


# --- the check ------------------------------------------------------------------------------------


def _id_marks(path: str, text: str, closed: frozenset[str]) -> list[tuple[str, str, int, str]]:
    """What id_findings finds, each as what it is, of which id, how many rows it holds, and the
    finding: what made_findings counts, since a finding's lines move with every row above it."""
    out: list[tuple[str, str, int, str]] = []
    named: dict[str, list[int]] = {}
    for table in tables(text):
        if table.head != "#":
            continue
        seen: dict[str, list[int]] = {}
        for line, key in table.rows:
            seen.setdefault(key, []).append(line)
            if key in closed:
                continue
            if _NAME.match(key):
                named.setdefault(key, []).append(line)
            elif _LEGACY.match(key):
                out.append(("unclosed", key, 1,
                            f"{path}:{line}: the row {key} takes an id the file's rows did not hold when "
                            f"numbering closed; a row added now takes a name (lowercase words joined by '-')"))
            else:
                out.append(("unnamed", key, 1,
                            f"{path}:{line}: the row id {key!r} is neither one the file held when numbering "
                            f"closed nor a name (lowercase words joined by '-')"))
        for key, at in sorted(seen.items()):
            if len(at) > 1 and key not in named:
                out.append(("in-table", key, len(at),
                            f"{path}:{table.line}: the table carries the id {key} on {len(at)} rows (lines "
                            f"{', '.join(map(str, at))})"))
    for key, at in sorted(named.items()):
        if len(at) > 1:
            out.append(("in-file", key, len(at),
                        f"{path}: the name {key} is carried by {len(at)} rows (lines {', '.join(map(str, at))}), "
                        f"which a citation of it cannot tell apart"))
    return out


def id_findings(path: str, text: str, closed: frozenset[str]) -> list[str]:
    """Where a row table of a numbered file carries an id neither closed nor a name, an id twice
    in one table, or a name twice in the file."""
    return [said for *_, said in _id_marks(path, text, closed)]


def made_findings(path: str, before: str, after: str, closed: frozenset[str]) -> list[str]:
    """The findings of `after` that `before` does not hold: of each kind and id, those where
    `after` holds more rows than `before` did. A merge onto `before` that keeps a row each side
    added under one name at two places makes one, as git merges those rows cleanly; what the file
    carried already is not the merge's."""
    held: Counter[tuple[str, str]] = Counter()
    for what, key, rows, _ in _id_marks(path, before, closed):
        held[(what, key)] += rows
    marks = _id_marks(path, after, closed)
    now: Counter[tuple[str, str]] = Counter()
    for what, key, rows, _ in marks:
        now[(what, key)] += rows
    return [said for what, key, _, said in marks if now[(what, key)] > held[(what, key)]]


def _tracked(root: pathlib.Path) -> list[str]:
    listed = subprocess.run(["git", "-C", str(root), "ls-files", "-z"], capture_output=True, text=True, check=True)
    return [p for p in listed.stdout.split("\0") if p]


def attributed_paths(root: pathlib.Path) -> set[str]:
    """The tracked paths and PATHS that .gitattributes gives `merge=wz-doc-rows`, as git reads them."""
    names = sorted(set(_tracked(root)) | set(PATHS))
    run = subprocess.run(["git", "-C", str(root), "check-attr", "-z", "--stdin", "merge"],
                         input="\0".join(names) + "\0", capture_output=True, text=True, check=True)
    fields = run.stdout.split("\0")
    return {fields[i] for i in range(0, len(fields) - 2, 3) if fields[i + 2] == DRIVER}


def merge_table(bx_text: str) -> dict:
    """bx.toml read as far as `[land.merge.<BX_MERGE>]`, the table's own lines up to the next header."""
    m = re.search(rf"(?ms)^\[land\.merge\.{re.escape(BX_MERGE)}\]$.*?(?=^\[|\Z)", bx_text)
    return {} if m is None else read_decl_toml(m.group(0))


def declaration_findings(attributed: set[str], bx: dict) -> list[str]:
    """Where .gitattributes or `[land.merge.doc-rows]` of bx.toml does not name exactly PATHS."""
    out: list[str] = []
    want = set(PATHS)
    for p in sorted(want - attributed):
        out.append(f"{p}: .gitattributes does not give it merge={DRIVER}")
    for p in sorted(attributed - want):
        out.append(f"{p}: .gitattributes gives it merge={DRIVER}, but PATHS does not hold it")
    decl = bx.get("land", {}).get("merge", {}).get(BX_MERGE)
    if not isinstance(decl, dict):
        return out + [f"{BX_TOML}: no [land.merge.{BX_MERGE}], so the landing queue merges the rows as text"]
    if decl.get("driver") != BX_DRIVER:
        out.append(f"{BX_TOML}: [land.merge.{BX_MERGE}] driver is {decl.get('driver')!r}, not {BX_DRIVER!r}")
    paths = decl.get("paths")
    if not isinstance(paths, list) or not all(isinstance(p, str) for p in paths):
        return out + [f"{BX_TOML}: [land.merge.{BX_MERGE}] paths is no list of paths"]
    for p in sorted(want - set(paths)):
        out.append(f"{p}: [land.merge.{BX_MERGE}] of {BX_TOML} does not name it")
    for p in sorted(set(paths) - want):
        out.append(f"{p}: [land.merge.{BX_MERGE}] of {BX_TOML} names it, but PATHS does not hold it")
    return out


def check(root: pathlib.Path = ROOT) -> list[str]:
    out: list[str] = []
    for path in PATHS:
        try:
            text = (root / path).read_text(encoding="utf-8")
        except OSError as err:
            out.append(f"{path}: does not read: {err}")
            continue
        if path in CLOSED:
            if not any(t.head == "#" for t in tables(text)):
                out.append(f"{path}: no row table, so nothing here holds its rows")
            out += id_findings(path, text, closed_ids(CLOSED[path]))
    try:
        bx = merge_table((root / BX_TOML).read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        return out + [f"{BX_TOML}: [land.merge.{BX_MERGE}] does not read: {err}"]
    return out + declaration_findings(attributed_paths(root), bx)


# --- the replay -----------------------------------------------------------------------------------


def _rendered(lines: list) -> list[str]:
    """A replay side's lines: a row as its key and the digest of its line, any other line as the
    digest alone, which is all `merge_rows` compares."""
    return [f"| {key} | {digest} |" if key is not None else str(digest) for key, digest in lines]


def replay_verdict(case: dict) -> str:
    try:
        got = merge_rows(*(_rendered(case[side]) for side in ("ancestor", "ours", "theirs")))
    except Refused:
        return "refused"
    if case.get("human") is None:
        return "unanchored"
    human = _rendered(case["human"])
    return "same" if got == human else "same-rows" if sorted(got) == sorted(human) else "differs"


def replay(cases: list[dict]) -> tuple[dict[str, int], list[str]]:
    """Each conflict of the replay merged by `merge_rows` and judged against the person's lines."""
    counts = {v: 0 for v in VERDICTS}
    mismatches: list[str] = []
    for case in cases:
        verdict = replay_verdict(case)
        counts[verdict] += 1
        if case["verdict"] != verdict:
            mismatches.append(f"{case['merge']} {case['path']} conflict {case['conflict']}: "
                              f"recorded {case['verdict']}, merged {verdict}")
    return counts, mismatches


# --- the selftest ---------------------------------------------------------------------------------


def selftest() -> int:
    failures: list[str] = []
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        cases += 1
        if not ok:
            failures.append(name)
            print(f"doc_rows selftest: FAIL {name}: {detail}")

    def refused(name: str, word: str, base: list[str], ours: list[str], theirs: list[str]) -> None:
        try:
            got = merge_rows(base, ours, theirs)
        except Refused as err:
            expect(f"refused: {name}", word in str(err), err)
        else:
            expect(f"refused: {name}", False, f"it merged: {got}")

    r = {k: f"| {k} | {k} text |" for k in ("1", "2", "3", "a-row", "b-row", "c-row")}
    # Red if a row one side appended at the table's end is lost, or ours does not come first.
    got = merge_rows([], [r["a-row"]], [r["b-row"]])
    expect("rows both sides appended at one place are both kept, ours first", got == [r["a-row"], r["b-row"]], got)
    got = merge_rows([r["1"]], [r["1"], r["a-row"]], [r["1"], r["b-row"], r["c-row"]])
    expect("their rows go after the row before them and after the rows ours added there",
           got == [r["1"], r["a-row"], r["b-row"], r["c-row"]], got)
    changed = "| 1 | 1 changed |"
    got = merge_rows([r["1"], r["2"]], [changed, r["2"]], [r["1"]])
    expect("a change on one side and a removal of another row on the other both hold", got == [changed], got)
    got = merge_rows([r["1"], r["2"]], [r["1"], r["2"], r["a-row"]], [r["2"], r["1"]])
    expect("a row both sides kept keeps our place", got == [r["1"], r["2"], r["a-row"]], got)
    got = merge_rows([], [r["a-row"]], [r["a-row"]])
    expect("a row both sides added alike is one row", got == [r["a-row"]], got)
    got = merge_rows([r["1"], r["3"]], [r["1"], r["a-row"], r["3"]], [r["3"], r["b-row"]])
    expect("a row their side removed goes, and theirs follows its own row before it",
           got == [r["a-row"], r["3"], r["b-row"]], got)
    # Red if the next number both sides took for two rows is merged into one of them, or into both.
    refused("one id both sides gave to two rows", "added on both sides", [r["1"]], [r["1"], "| 2 | ours |"],
            [r["1"], "| 2 | theirs |"])
    refused("a row both sides changed", "changed on both sides", [r["1"]], ["| 1 | x |"], ["| 1 | y |"])
    refused("a row one side changed and the other removed", "removed on the other", [r["1"], r["2"]],
            ["| 1 | x |", r["2"]], [r["2"]])
    refused("prose in a conflict", "no table row", [], ["text", r["1"]], [r["2"]])
    refused("a blank line in a conflict", "no table row", [], ["", r["1"]], [r["2"]])
    refused("a key twice on one side", "twice", [], [r["1"], "| 1 | again |"], [r["2"]])
    # Red if two tables both sides added at one place are merged into one under our header.
    refused("a table each side added at one place", "rule", [], ["| what |", "|---|", r["1"]],
            ["| debt |", "|---|", r["2"]])
    # Red if a side's rows in key order come out of it, as the census's table of files would.
    got = merge_rows([], [r["b-row"]], [r["a-row"], r["c-row"]])
    expect("rows every side holds in key order merge in key order", got == [r["a-row"], r["b-row"], r["c-row"]], got)
    got = merge_rows([r["3"]], [r["3"], r["1"]], [r["3"], r["2"]])
    expect("rows out of key order keep ours first", got == [r["3"], r["1"], r["2"]], got)
    expect("a cell's escaped pipe is no cell's end", row_key(r"| a\|b | c |") == r"a\|b", row_key(r"| a\|b | c |"))
    expect("a line of one pipe is no row", row_key("| a") is None and row_key("text |") is None)

    note = ("# Note\n\n| # | what |\n|---|---|\n| 1 | one |\n| 2 | two |\n\nprose\n\n"
            "| step | x |\n|---|---|\n| T0 | y |\n")
    found = tables(note)
    expect("the tables of a text, each with its header and rows",
           [(t.line, t.head, t.rows) for t in found] == [(3, "#", ((5, "1"), (6, "2"))), (10, "step", ((12, "T0"),))],
           found)
    expect("a run of table lines with no rule is no table", tables("| a | b |\n| c | d |\n") == [])
    closed = closed_ids("1-3 C1-C2 48a")
    expect("a closed spec reads runs, prefixed runs and single ids",
           closed == frozenset({"1", "2", "3", "C1", "C2", "48a"}), sorted(closed))
    rows = "| # | what |\n|---|---|\n"
    # Red if a row added after numbering closed may take a number again.
    found = id_findings("n.md", rows + "| 1 | a |\n| 4 | b |\n| driven-reader | c |\n", closed)
    expect("a number past the closed ids is a finding, a name is not",
           len(found) == 1 and "n.md:4: the row 4" in found[0], found)
    found = id_findings("n.md", rows + "| one-row | a |\n\n" + rows + "| one-row | b |\n", closed)
    expect("a name twice in one file is a finding", len(found) == 1 and "the name one-row" in found[0], found)
    found = id_findings("n.md", rows + "| 1 | a |\n| 1 | b |\n\n" + rows + "| 1 | c |\n", closed)
    expect("a closed id twice in one table is a finding, in two tables is not",
           len(found) == 1 and "the id 1 on 2 rows" in found[0], found)
    found = id_findings("n.md", rows + "| Row_x | a |\n| -x | b |\n", closed)
    expect("an id of neither form is a finding", len(found) == 2 and "'Row_x'" in found[0], found)
    expect("a table of another header is not held",
           id_findings("n.md", "| step | x |\n|---|---|\n| 9 | y |\n", closed) == [])
    # What a merge makes of the file, against what its first parent held: red when two rows each
    # side named alike at two places pass, or when what the file already carried is charged to it.
    ours = rows + "| 1 | a |\n| one-row | a |\n\n" + rows + "| 2 | b |\n"
    found = made_findings("n.md", ours, ours + "| one-row | b |\n", closed)
    expect("a merge that keeps one name at two places makes a finding",
           len(found) == 1 and "the name one-row is carried by 2 rows" in found[0], found)
    held = rows + "| 9 | x |\n\n" + rows + "| 9 | y |\n"
    found = made_findings("n.md", held, "a line above\n\n" + held + "| other-row | z |\n", closed)
    expect("CONTROL: findings the file held already, moved down a line, make none", found == [], found)
    found = made_findings("n.md", held, held + "| 9 | w |\n", closed)
    expect("one more row of an id already taken makes its findings again",
           any("the row 9 takes an id" in f for f in found) and any("on 2 rows" in f for f in found), found)
    expect("a row line is one of an id of either form",
           [bool(ROW_ID_LINE.match(x)) for x in ("| 12 | a |", "| C3 | a |", "| driven-reader | a |",
                                                  "| a row | b |", "| `x` | b |")] == [True, True, True, False, False])
    bx = merge_table('[land]\nx = 1\n\n[land.merge.doc-rows]\npaths  = [\n    "a.md",\n]\n'
                     f'driver = "{BX_DRIVER}"\n\n[other]\ny = 2\n')
    found = declaration_findings(set(PATHS) | {"extra.md"}, bx)
    expect("the declarations name PATHS, no more and no fewer",
           any("extra.md: .gitattributes gives it" in f for f in found)
           and any(f"{PATHS[0]}: [land.merge.{BX_MERGE}]" in f for f in found)
           and any("a.md: [land.merge.doc-rows] of bx.toml names it" in f for f in found), found)
    expect("a bx.toml with no merge table is a finding",
           any("no [land.merge.doc-rows]" in f for f in declaration_findings(set(PATHS), merge_table("[a]\nx = 1\n"))))

    with tempfile.TemporaryDirectory() as tmp:
        d = pathlib.Path(tmp)

        def driven(base: str, ours: str, theirs: str, size: int = MARKER_SIZE) -> tuple[int, str, str | None]:
            for name, text in (("o", base), ("a", ours), ("b", theirs)):
                (d / name).write_bytes(text.encode("utf-8"))
            status, why = merge_files(d / "o", d / "a", d / "b", "n.md", size)
            return status, (d / "a").read_bytes().decode("utf-8"), why

        head = "# N\n\n| # | what |\n|---|---|\n| 1 | one |\n"
        tail = "\nAfter the table.\n"
        status, text, why = driven(head + tail, head + "| ours-row | o |\n" + tail,
                                   head + "| theirs-row | t |\n" + tail)
        # Red if the driver leaves the shared end of a table as a conflict, or loses a side's row.
        expect("the driver merges rows both sides appended", status == 0 and text == head
               + "| ours-row | o |\n| theirs-row | t |\n" + tail, (status, text, why))
        status, text, why = driven("p\n" + head + tail, "q\n" + head + "| ours-row | o |\n" + tail,
                                   "r\n" + head + "| theirs-row | t |\n" + tail)
        expect("a conflict of prose stays, with its ancestor, and the rows still merge",
               status == 1 and "<<<<<<< n.md (ours)\nq\n||||||| n.md (ancestor)\np\n=======\nr\n>>>>>>> n.md (theirs)\n"
               in text and "| ours-row | o |\n| theirs-row | t |\n" in text and "no table row" in (why or "")
               and "1 conflict(s)" in (why or ""), (status, text, why))
        status, text, why = driven(head, head + "| 2 | o |\n", head + "| 2 | t |\n")
        expect("one number both sides took stays a conflict", status == 1 and "| 2 | o |" in text
               and "| 2 | t |" in text and "added on both sides" in (why or ""), (status, text, why))
        # Red if the conflicts are written or read at another marker size than git asked for (%L):
        # the inner merge of a history's two merge bases asks for markers two longer than the
        # outer merge's, and its conflicts stay inside the outer region only at that size.
        wide = MARKER_SIZE + 2
        status, text, why = driven("p\n" + head + tail, "q\n" + head + "| ours-row | o |\n" + tail,
                                   "r\n" + head + "| theirs-row | t |\n" + tail, wide)
        expect("at the marker size asked for, prose stays a conflict of that size and rows merge",
               status == 1 and f"{'<' * wide} n.md (ours)\nq\n{'|' * wide} n.md (ancestor)\np\n{'=' * wide}\nr\n"
               f"{'>' * wide} n.md (theirs)\n" in text and "| ours-row | o |\n| theirs-row | t |\n" in text
               and "1 conflict(s)" in (why or ""), (status, text, why))
        status, text, why = driven(head, head + "| ours-row | o |\n", head)
        expect("a merge with no conflict is git's", status == 0 and text == head + "| ours-row | o |\n", text)

    data = json.loads((ROOT / REPLAY).read_text(encoding="utf-8"))
    counts, mismatches = replay(data["cases"])
    for line in mismatches:
        print(f"doc_rows selftest: replay {line}")
    # Red if a merge of the replay comes out other than its recorded verdict.
    expect("every replayed conflict has its recorded verdict", not mismatches, len(mismatches))
    expect("the replay has conflicts it merges and conflicts it refuses",
           counts["refused"] > 0 and counts["same"] > 0, counts)
    print("doc_rows selftest: replay: " + ", ".join(f"{counts[v]} {v}" for v in VERDICTS))
    if failures:
        print(f"doc_rows selftest: FAIL {len(failures)} of {cases} cases")
        return 1
    print(f"doc_rows selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--merge", nargs="+", type=pathlib.Path, metavar="PATH",
                      help="the ancestor's, our and their copy, and the file's path")
    parser.add_argument("--marker-size", type=int, default=MARKER_SIZE, metavar="N",
                        help="the size of the conflict markers git asks the merge for (%%L)")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.merge:
        if len(args.merge) not in (3, 4):
            print("doc_rows: FAIL --merge takes O A B and the file's path", file=sys.stderr)
            return 1
        path = args.merge[3].as_posix() if len(args.merge) == 4 else None
        status, why = merge_files(*args.merge[:3], path, args.marker_size)
        if why:
            print(f"doc_rows: FAIL {why}", file=sys.stderr)
        return status
    findings = check(ROOT)
    for line in findings:
        print(f"doc_rows: FAIL {line}")
    if findings:
        return 1
    print(f"doc_rows: PASS -- {len(PATHS)} files, every row id closed or a name, the driver declared")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
