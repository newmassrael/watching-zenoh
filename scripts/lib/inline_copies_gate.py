#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4619 (debt-pico-host-size-ceiling) -- the inline copies of the pico C ABI's release library:
per inlined function, how many copies of it the build holds and how many bytes they take outside
its own body, each family over a threshold held by a ratchet in deploy/inline_copies.json
(docs/c-abi-migration/base-sessions.md section 6).

The citation is the round of the size ledger this gate reads beside, and the open-debt item both
measure: an inlined copy of control code is a part of the pico ceiling's excess, and every family
the table carries that is not named hot is carried under that item.

## Why this exists

The size ledger (size_ledger_gate.py) reads a library by AREA, each byte by the source file of the
function it was written in. An inlined copy of a function is that function's file, so ten copies of
one lookup read as ten times its bytes in the lookup's area, and nothing says they are copies. The
outlining steps of base-sessions.md section 6 took such families out of line, one attribute each
(`#[inline(never)]` on the one function whose copies were counted). A later change that inlines the
same function again, or a new function written into twenty callers, shows in the ledger only as an
area grown by its sum, and only once the sum passes the area's tolerance. This gate reads the copies
themselves, so a family that comes back is refused in the commit that brings it, by name.

## What is read

Each case of capability_cost_gate.py the table names (`cases`), from the build that keeps its
debug sections (the cost gate's case target, whose code the shipped file carries unchanged). Its
frames are the size ledger's: that gate reads each case's `.debug_info` once, for its areas
(`dwarf_reading`, the one reader of a build's inline trees), and writes what it read as the
case's frames record (`frames_path`, `frames_bytes`), with the sha256 of the library it read.
This gate reads that record and parses no debug section itself, so a case's `.debug_info` is
parsed once in Layer C1cs. A record of another build than the one the case's target holds, of
another case, or of no function is refused (`frames_of`): the ledger's leg runs before this one,
and a record left by an earlier build is never read as this build's. A frame is a function with
code in the library or a call inlined into it (DW_TAG_inlined_subroutine), with its addresses,
its depth, the file its function is declared in and the function's linkage name, through
DW_AT_abstract_origin and DW_AT_specification.

A COPY is one inlined call: one entry, however many address ranges its code lies in. Its FAMILY is
its function's linkage name demangled (`c++filt`, as the ledger's `--explain` names bodies), the
hashes of the build removed and every generic argument list taken off (`generic_key`), and an
inherent impl's brackets dropped (`<a::B>::f` is `a::B::f`; a trait impl keeps `<a::B as c::D>::f`):
the copies of every instantiation of one function are one family.

A copy's BYTES are the bytes of its ranges, less those of a closure handed to it. A closure is the
code of the function it is written in (its name is that function's, with `{closure#N}` after
it), so its bytes inlined inside a copy of the function it was handed to are its writer's: they are
taken off every frame between the closure and the frame of its writer in the byte's inline chain,
and a closure is no family of its own. A function inlined into another is counted in both
families; a family's bytes count each byte once however deeply its copies nest in each other.

A function declared in a file of the language runtime (Rust's core, alloc and std, a C
toolchain's headers; `language_runtime_file`) is no family: its inlined code is its caller's, by
the rule the size ledger reads areas with, and the remedy for it is never one body of its own.

## The rule

A family is OVER the threshold when it has at least `threshold.copies` copies and their bytes are at
least `threshold.bytes`. Each case of the table holds a row per family over the threshold,
`{"copies": N, "bytes": B}`, the reading it was set from: a ratchet, moving down only.

- A family over the threshold with no row fails: "outline it: one body, or name it hot with the
  reason". Outlining is the textbook form of base-sessions.md 6.5: the control's work one
  non-generic body out of line, its entry point `#[inline(never)]`. A family the receive, the
  delivery or the put keeps in line for its instructions is named in `hot` with the reason, and its
  row is committed with it.
- A family over its row, in copies or in bytes, fails; a hot family's row is raised only in the
  commit that says why the hot path needs the copies.
- A reading under its row prints the tighter row to commit; a row whose family reads under the
  threshold, or no copy, is printed as a row that can go.
- A case whose rows are null is unfilled and fails with the rows this run reads; `--measure` prints
  every row. The rows are set from a measurement, never written by hand.

A row that is not hot is carried under the table's `debt` (`debt-<id>`, an entry of the store's
inventory).

## Where it runs

Layer C1cs, as the leg after the size ledger's, whose frames records it reads: with `--shards N
--shard K`, or the part of the fleet that names that shard (`--part shard-K-of-N`), a case is read
only on the shard the cost gate deals it to, which is the shard the ledger read it on, and every
shard checks the table itself, which needs no build. By hand, `size_ledger_gate.py --measure ID`
writes the record this gate's `--measure ID` reads.
Layer C0 runs `--selftest`, which holds the family names, the frame reader's names on a synthetic
`.debug_info`, the record's freshness, the closure rule, the threshold and the ratchet on
synthetic frames, and the committed table to its own rules.

Usage:
    inline_copies_gate.py --check [--shards N --shard K | --part P] [ID...]
                               read each case (or the named ones), grade every family over the
                               threshold against its row
    inline_copies_gate.py --measure [--shards N --shard K | --part P] [ID...]
                               read the same and print the rows to commit
    inline_copies_gate.py --selftest

Exit codes: 0 the table holds, 1 a finding, 2 a usage error or a host that cannot read a case.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import struct
import sys
from collections.abc import Iterable, Mapping
from dataclasses import dataclass

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import build_normalization  # noqa: E402  (the prefixes a build's paths are mapped by)
import capability_cost_gate as cost  # noqa: E402  (the builds this gate reads, one copy)
import census_shard_plan  # noqa: E402  (the shard plan of Layer C1cs)
import size_ledger_gate as ledger  # noqa: E402  (the one reader of a build's inline trees)
from pico_host_ceiling import DEBT_ID, DEBT_PLACEHOLDER  # noqa: E402  (the shape of a debt id)

ROOT = pathlib.Path(__file__).resolve().parents[2]
TABLE = ROOT / "deploy" / "inline_copies.json"
SCHEMA = 1
TABLE_KEYS = frozenset(("about", "schema", "threshold", "debt", "hot", "cases"))
COUNT_KEYS = frozenset(("copies", "bytes"))
MEASURE = "python3 scripts/lib/inline_copies_gate.py --measure"
REMEDY = "outline it: one body, or name it hot with the reason"
# A closure's name: the function it is written in, then its own segment.
_CLOSURE = re.compile(r"(.+)::\{closure#\d+\}")
FAMILIES_SHOWN = 40


# ── a family's name ────────────────────────────────────────────────────────────────────────────


def family_name(demangled: str) -> str:
    """The family of a demangled function name: every generic argument list taken off
    (`generic_key`), and the brackets of an inherent impl's path dropped, so `<a::B<T>>::f` is
    `a::B::f`; a trait impl's `<a::B as c::D>::f` keeps them, the impl being the trait's."""
    key = ledger.generic_key(demangled)
    if not key.startswith("<"):
        return key
    depth = 0
    for i, c in enumerate(key):
        if key.startswith("->", i):
            continue
        if c == "<":
            depth += 1
        elif c == ">" and key[i - 1] != "-":
            depth -= 1
            if depth == 0:
                inner = key[1:i]
                return key if " as " in inner else inner + key[i + 1:]
    return key


def closure_writer(family: str) -> str | None:
    """The function a closure is written in, for a family that is a closure; None otherwise."""
    found = _CLOSURE.fullmatch(family)
    return None if found is None else found.group(1)


def symbol_text(function: str) -> str:
    """A linkage name without the suffix a toolchain adds after its first `.` (`.llvm.<n>`)."""
    return function.split(".", 1)[0]


# ── the copies of each family ──────────────────────────────────────────────────────────────────


@dataclass(frozen=True)
class Family:
    """What a library holds of one inlined function: its copies (inlined calls with a byte of
    their own), their bytes (each byte once, a closure handed to a copy taken off), the bytes of
    its largest copy, and how many bodies (functions out of line) hold a copy."""
    name: str
    copies: int
    bytes: int
    largest: int
    bodies: int


def read_families(frames: Iterable[ledger.Frame],
                  demangled: Mapping[str, str]) -> tuple[dict[str, Family], int]:
    """Each family of the inlined calls among `frames` (module doc, "What is read"), by its name,
    and the number of inlined calls whose function no entry names. `demangled` maps a linkage name
    (`symbol_text`) to its demangled text; a name it lacks stands for itself."""
    names: dict[str, str] = {}

    def family_of(function: str | None) -> str | None:
        if function is None:
            return None
        if function not in names:
            text = symbol_text(function)
            names[function] = family_name(demangled.get(text, text))
        return names[function]

    held = [frame for frame in frames if frame.end > frame.start]
    unnamed = {frame.entry for frame in held
               if frame.depth > 0 and frame.function is None and frame.entry is not None}
    own: dict[int, int] = {}
    family_of_copy: dict[int, str] = {}
    body_of_copy: dict[int, int | None] = {}
    total: dict[str, int] = {}
    for start, end, chain in ledger.frame_chains(held):
        size = end - start
        families = [family_of(frame.function) for frame in chain]
        handed: set[int] = set()
        for i, family in enumerate(families):
            writer = closure_writer(family) if family is not None else None
            if writer is None:
                continue
            for j in range(i + 1, len(chain)):
                if families[j] == writer:
                    handed.update(range(i + 1, j))
                    break
        body = chain[-1].entry if chain[-1].depth == 0 else None
        counted: set[str] = set()
        for i, frame in enumerate(chain):
            family = families[i]
            if (frame.depth == 0 or i in handed or frame.entry is None or family is None
                    or closure_writer(family) is not None
                    or (frame.origin is not None and ledger.language_runtime_file(frame.origin))):
                continue
            own[frame.entry] = own.get(frame.entry, 0) + size
            family_of_copy[frame.entry] = family
            body_of_copy[frame.entry] = body
            if family not in counted:
                counted.add(family)
                total[family] = total.get(family, 0) + size
    sizes: dict[str, list[int]] = {}
    bodies: dict[str, set[int]] = {}
    for entry, size in own.items():
        family = family_of_copy[entry]
        sizes.setdefault(family, []).append(size)
        where = body_of_copy[entry]
        if where is not None:
            bodies.setdefault(family, set()).add(where)
    return ({family: Family(family, len(listed), total[family], max(listed),
                            len(bodies.get(family, ())))
             for family, listed in sizes.items()}, len(unnamed))


# ── the table and the grade ────────────────────────────────────────────────────────────────────


def load_table(path: pathlib.Path = TABLE) -> object:
    if not path.is_file():
        return None
    return json.loads(path.read_text(encoding="utf-8"))


def _count(value: object) -> bool:
    return type(value) is int and value >= 1


def table_findings(table: object, case_ids: Iterable[str]) -> list[str]:
    """What keeps the table from being read or held: its shape, its threshold, its debt, its hot
    names and the shape of every row. Static, so every shard and the selftest run it."""
    where = TABLE.relative_to(ROOT)
    if not isinstance(table, dict):
        return [f"{where} is missing or is no object: the inline copies are held there"]
    if table.get("schema") != SCHEMA:
        return [f"{where} is not schema {SCHEMA}"]
    out = [f"{where} has the unknown key {key!r}" for key in sorted(set(table) - TABLE_KEYS)]
    out += [f"{where} has no {key}" for key in sorted(TABLE_KEYS - set(table))]
    threshold = table.get("threshold")
    if (not isinstance(threshold, dict) or set(threshold) != COUNT_KEYS
            or not all(_count(threshold[key]) for key in COUNT_KEYS)):
        out.append(f"{where}: threshold must state exactly its copies and its bytes, each a count "
                   f"of at least 1")
    debt = table.get("debt")
    if not isinstance(debt, str) or not DEBT_ID.fullmatch(debt) or debt == DEBT_PLACEHOLDER:
        out.append(f"{where}: debt {debt!r} is no registered debt (`debt-<id>`, an entry of the "
                   f"store's inventory) that the rows not named hot are carried under")
    hot = table.get("hot")
    if not isinstance(hot, dict):
        out.append(f"{where}: hot is no object of family names to the reason each is kept in line")
    else:
        out += [f"{where}: the hot family {name!r} states no reason" for name, reason in hot.items()
                if not name or not isinstance(reason, str) or not reason.strip()]
    cases = table.get("cases")
    known = set(case_ids)
    if not isinstance(cases, dict) or not cases:
        out.append(f"{where}: cases is no object of the cases whose copies it holds")
        return out
    for case_id, rows in cases.items():
        if case_id not in known:
            out.append(f"{where}: case {case_id!r} is no case of the size ledger "
                       f"({ledger.LEDGER.relative_to(ROOT)}), whose leg writes the frames record "
                       f"this gate reads")
        if rows is None:
            continue
        if not isinstance(rows, dict):
            out.append(f"{where}: {case_id}: its rows are no object (null is unfilled)")
            continue
        for name, row in rows.items():
            if (not name or not isinstance(row, dict) or set(row) != COUNT_KEYS
                    or not all(_count(row[key]) for key in COUNT_KEYS)):
                out.append(f"{where}: {case_id}: the row of {name!r} must state exactly its copies "
                           f"and its bytes, each a count of at least 1")
            elif closure_writer(name) is not None:
                out.append(f"{where}: {case_id}: {name!r} is a closure, whose bytes are the "
                           f"function's it is written in, and no family")
    return out


def ledger_case_ids() -> list[str]:
    """The cases of the size ledger, the only cases whose frames records its leg writes."""
    return list(ledger.ledger_cases(ledger.load_ledger()))


def over(family: Family, threshold: Mapping[str, int]) -> bool:
    return family.copies >= threshold["copies"] and family.bytes >= threshold["bytes"]


def row_line(name: str, row: Mapping[str, int]) -> str:
    return f"{json.dumps(name)}: {json.dumps(dict(row))}"


def grade(case_id: str, families: Mapping[str, Family], rows: Mapping[str, object] | None,
          table: Mapping[str, object]) -> tuple[list[str], list[str], dict[str, dict[str, int]]]:
    """The findings, the notes and the rows this reading sets (each family over the threshold,
    most bytes first) of one case against its rows (module doc, "The rule"); `table` has passed
    `table_findings`."""
    threshold = table["threshold"]
    hot = table["hot"]
    read = {f.name: {"copies": f.copies, "bytes": f.bytes}
            for f in sorted(families.values(), key=lambda f: (-f.bytes, f.name))
            if over(f, threshold)}
    if rows is None:
        return ([f"{case_id}: its rows in {TABLE.relative_to(ROOT)} are null (unfilled): "
                 f"{MEASURE} {case_id} prints the rows to commit"], [], read)
    findings: list[str] = []
    notes: list[str] = []
    for name, now in read.items():
        row = rows.get(name)
        said = (f"{name}: {now['copies']} inline copies, {now['bytes']} B outside its own body")
        if not isinstance(row, dict):
            if name in hot:
                findings.append(f"{case_id}: {said}, named hot, with no row: commit its row "
                                f"{row_line(name, now)}")
            else:
                findings.append(f"{case_id}: {said}, at or over the threshold "
                                f"({threshold['copies']} copies and {threshold['bytes']} B) "
                                f"with no row: {REMEDY}")
        elif now["copies"] > row["copies"] or now["bytes"] > row["bytes"]:
            remedy = (f"it is hot ({hot[name]}), and its row is raised only in the commit that "
                      f"says why the hot path needs the copies" if name in hot else REMEDY)
            findings.append(f"{case_id}: {said}, over its row ({row['copies']} copies, "
                            f"{row['bytes']} B): {remedy}")
        elif now != row:
            notes.append(f"{name}: under its row ({row['copies']} copies, {row['bytes']} B): "
                         f"commit the tighter row {row_line(name, now)}")
    for name in rows:
        if name in read:
            continue
        family = families.get(name)
        if family is None:
            notes.append(f"{name}: no inline copy read: its row can go")
        else:
            notes.append(f"{name}: {family.copies} copies, {family.bytes} B, under the "
                         f"threshold: its row can go")
    return findings, notes, read


def hot_unread(hot: Iterable[str], families: Mapping[str, Family]) -> list[str]:
    """The hot names no family of a reading has: a name that names nothing the build inlines, a
    function renamed or moved since it was named."""
    return [name for name in hot if name not in families]


def family_lines(families: Mapping[str, Family], threshold: Mapping[str, int],
                 hot: Mapping[str, str]) -> list[str]:
    """The families over the threshold, most bytes first, as a table."""
    shown = sorted((f for f in families.values() if over(f, threshold)),
                   key=lambda f: (-f.bytes, f.name))
    lines = [f"    {f.copies:5d} copies {f.bytes:7d} B  largest {f.largest:5d} B  in "
             f"{f.bodies:3d} bodies  {f.name}{'  (hot)' if f.name in hot else ''}"
             for f in shown[:FAMILIES_SHOWN]]
    if len(shown) > FAMILIES_SHOWN:
        lines.append(f"    ... {len(shown) - FAMILIES_SHOWN} more")
    return lines


# ── reading a case ─────────────────────────────────────────────────────────────────────────────


def shard_case_ids(shards: int, shard: int) -> list[str]:
    """The cases the cost gate deals to shard `shard` of `shards`."""
    weights = census_shard_plan.read_weights(cost.CASE_WEIGHTS.read_text(encoding="utf-8"))
    notes: list[str] = []
    ids = cost.shard_cases(shards, shard, weights, notes)
    for note in notes:
        print(f"  inline-copies: {note}", file=sys.stderr)
    return ids


class FramesUnread(Exception):
    """The size ledger's frames record of a case is missing, does not read, or is of another
    build than the one the case's target holds."""


def frames_of(data: bytes, case_id: str, digest: str) -> list[ledger.Frame]:
    """The frames of a case's record (`size_ledger_gate.frames_bytes`), when it is the record of
    `case_id` read from the build whose bytes have `digest` and holds a function; else
    FramesUnread saying which."""
    try:
        recorded, read_from, frames = ledger.frames_from_bytes(data)
    except ValueError as e:
        raise FramesUnread(str(e)) from e
    if recorded != case_id:
        raise FramesUnread(f"the record is of the case {recorded!r}")
    if read_from != digest:
        raise FramesUnread(f"the record was read from a build of sha256 {read_from[:12]}, and the "
                           f"case's library is {digest[:12]}: the size ledger has not read this "
                           f"build")
    if not any(frame.depth == 0 for frame in frames):
        raise FramesUnread("the record holds no function: a build with no .debug_info has no "
                           "frame, which is not a build that inlines nothing")
    return frames


def read_case(case: cost.Case, env: Mapping[str, str], prefixes: build_normalization.Prefixes
              ) -> tuple[dict[str, Family], int, list[str]]:
    """The families of one case's build, read from the frames the size ledger wrote when it read
    the same build (`frames_of`), the inlined calls no entry names, and the notes of the names'
    demangling; a note means the names stand mangled."""
    lib = cost.case_build(case, env, prefixes=prefixes).lib
    record = ledger.frames_path(case.id)
    if not record.is_file():
        raise FramesUnread(f"no frames record at {record}: the size ledger's leg writes it when "
                           f"it reads the case ({ledger.MEASURE} {case.id})")
    frames = frames_of(record.read_bytes(), case.id, ledger.library_digest(lib))
    texts = {symbol_text(frame.function) for frame in frames
             if frame.depth > 0 and frame.function is not None}
    demangled, notes = ledger.demangle_names(texts)
    families, unnamed = read_families(frames, demangled)
    return families, unnamed, notes


def run_case(mode: str, case: cost.Case, rows: Mapping[str, object] | None, table: dict,
             env: Mapping[str, str], prefixes: build_normalization.Prefixes) -> int:
    try:
        families, unnamed, demangling = read_case(case, env, prefixes)
    except (*ledger.READ_ERRORS, FramesUnread, ValueError) as e:
        print(f"  inline-copies FAIL: {case.id}: its frames could not be read: {e}",
              file=sys.stderr)
        return 1
    if demangling:
        for note in demangling:
            print(f"  inline-copies FAIL: {case.id}: {note}, and a mangled name is no family's",
                  file=sys.stderr)
        return 2
    threshold = table["threshold"]
    print(f"  inline-copies: {case.id}: {len(families)} inlined functions outside the language "
          f"runtime, {sum(f.copies for f in families.values())} copies; the families at or over "
          f"{threshold['copies']} copies and {threshold['bytes']} B:")
    for line in family_lines(families, threshold, table["hot"]):
        print(line)
    if unnamed:
        print(f"  inline-copies: {case.id}: note: {unnamed} inlined call(s) whose function no "
              f"entry names, counted in no family")
    unread = hot_unread(table["hot"], families)
    if unread:
        print(f"  inline-copies: {case.id}: note: the hot names no copy of this case is read "
              f"under: {', '.join(unread)}")
    findings, notes, read = grade(case.id, families, rows, table)
    if mode == "measure" or findings:
        print(f"  inline-copies: {case.id}: the rows this run reads for {json.dumps(case.id)} in "
              f"{TABLE.relative_to(ROOT)} (`cases`):")
        for n, (name, row) in enumerate(read.items(), 1):
            print(f"    {row_line(name, row)}{',' if n < len(read) else ''}")
    for note in notes:
        print(f"  inline-copies: {case.id}: note: {note}")
    if mode == "measure":
        for finding in findings:
            print(f"  inline-copies: {case.id}: note: {finding}")
        return 0
    for finding in findings:
        print(f"  inline-copies FAIL: {finding}", file=sys.stderr)
    if findings:
        return 1
    print(f"  inline-copies: {case.id}: {len(read)} famil(ies) at or over the threshold, each "
          f"under its row")
    return 0


def cmd_run(mode: str, shard: tuple[int, int] | None, only: Iterable[str]) -> int:
    """`mode` is check or measure; only check grades the rows. `only` names the cases of the
    table to read, every case when it names none."""
    table = load_table()
    blocking = table_findings(table, ledger_case_ids())
    for finding in blocking:
        print(f"  inline-copies FAIL: {finding}", file=sys.stderr)
    if blocking or not isinstance(table, dict):
        return 1
    cases = table["cases"]
    named = list(only)
    unknown = [case_id for case_id in named if case_id not in cases]
    if unknown:
        print(f"  inline-copies: no case of {TABLE.relative_to(ROOT)}: {unknown}", file=sys.stderr)
        return 2
    chosen = [case_id for case_id in cases if not named or case_id in named]
    if shard is not None:
        try:
            planned = set(shard_case_ids(*shard))
        except (OSError, ValueError) as e:
            print(f"  inline-copies: {cost.CASE_WEIGHTS.name}: {e}", file=sys.stderr)
            return 2
        for case_id in chosen:
            if case_id not in planned:
                print(f"  inline-copies: {case_id} is built on another shard of {shard[0]}; this "
                      f"shard checked the table itself")
        chosen = [case_id for case_id in chosen if case_id in planned]
    if not chosen:
        return 0
    try:
        env, prefixes = cost.build_env()
    except (ValueError, RuntimeError) as e:
        print(f"  inline-copies: {e}", file=sys.stderr)
        return 2
    by_id = {c.id: c for c in cost.CASES}
    rc = 0
    for case_id in chosen:
        rc = max(rc, run_case(mode, by_id[case_id], cases[case_id], table, env, prefixes))
    return rc


# ── selftest ───────────────────────────────────────────────────────────────────────────────────


def _uleb(value: int) -> bytes:
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def _fixture_info() -> tuple[dict[str, bytes], dict[str, int]]:
    """A DWARF 4 unit of one library: three functions written in Rust, each an abstract entry
    with its linkage name, its name and its file; one body of the first holding two inlined calls
    of the second (one by its low and high pc, one by a range list of two ranges), the first of
    them holding the third, a closure; and a C function with a name and no linkage name. Returns
    the sections and the offset of each entry the selftest names."""

    def q8(value: int) -> bytes:
        return struct.pack("<Q", value)

    def u4(value: int) -> bytes:
        return struct.pack("<I", value)

    u = _uleb
    abbrev = (u(1) + u(0x11) + b"\x01" + u(0x10) + u(0x17) + u(0x11) + u(0x01) + b"\x00\x00"
              + u(2) + u(0x2E) + b"\x00" + u(0x6E) + u(0x08) + u(0x03) + u(0x08) + u(0x3A)
              + u(0x0B) + b"\x00\x00"
              + u(3) + u(0x2E) + b"\x01" + u(0x11) + u(0x01) + u(0x12) + u(0x06) + u(0x31)
              + u(0x13) + b"\x00\x00"
              + u(4) + u(0x1D) + b"\x01" + u(0x11) + u(0x01) + u(0x12) + u(0x06) + u(0x58)
              + u(0x0B) + u(0x31) + u(0x13) + b"\x00\x00"
              + u(5) + u(0x1D) + b"\x01" + u(0x55) + u(0x17) + u(0x58) + u(0x0B) + u(0x31)
              + u(0x13) + b"\x00\x00"
              + u(6) + u(0x2E) + b"\x00" + u(0x03) + u(0x08) + u(0x3A) + u(0x0B) + u(0x11)
              + u(0x01) + u(0x12) + u(0x06) + b"\x00\x00" + b"\x00")
    # A DWARF 4 unit's header is its length, its version, its abbreviations' offset and its
    # address size: 11 bytes, which a unit-relative reference counts from.
    entries = bytearray(u(1) + u4(0) + q8(0))
    at: dict[str, int] = {}

    def put(name: str, entry: bytes) -> None:
        at[name] = 11 + len(entries)
        entries.extend(entry)

    put("outer", u(2) + b"L_outer\x00outer\x00" + bytes([1]))
    put("inner", u(2) + b"L_inner\x00get\x00" + bytes([1]))
    put("closure", u(2) + b"L_closure\x00{closure#0}\x00" + bytes([1]))
    put("body", u(3) + q8(0x1000) + u4(0x100) + u4(at["outer"]))
    put("first", u(4) + q8(0x1010) + u4(0x20) + bytes([1]) + u4(at["inner"]))
    put("handed", u(4) + q8(0x1018) + u4(8) + bytes([1]) + u4(at["closure"]) + b"\x00")
    entries.extend(b"\x00")
    put("second", u(5) + u4(0) + bytes([1]) + u4(at["inner"]) + b"\x00")
    entries.extend(b"\x00")
    put("c", u(6) + b"z_put\x00" + bytes([2]) + q8(0x2000) + u4(0x10))
    entries.extend(b"\x00")
    unit = struct.pack("<HIB", 4, 0, 8) + bytes(entries)
    ranges = q8(0x1040) + q8(0x1050) + q8(0x1060) + q8(0x1070) + q8(0) + q8(0)
    return ({".debug_info": u4(len(unit)) + unit, ".debug_abbrev": abbrev,
             ".debug_ranges": ranges}, at)


def cmd_selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  inline-copies selftest FAIL: {name}", file=sys.stderr)

    expect("a family is its function without generic arguments, an inherent impl's brackets "
           "dropped and a trait impl's kept",
           family_name("<wz_x::slot_map::SlotMap<u8, 4>>::get") == "wz_x::slot_map::SlotMap::get"
           and family_name("wz_x::tables::text::<wz_x::KeyRef>") == "wz_x::tables::text"
           and family_name("<wz_x::KeyRef as wz_x::bounded::KeyBacking>::as_str")
           == "<wz_x::KeyRef as wz_x::bounded::KeyBacking>::as_str"
           and family_name("<wz_x::Fan<fn() -> u8>>::new") == "wz_x::Fan::new"
           and family_name("z_put") == "z_put")
    expect("a closure is written in the function its name names, its innermost closure segment "
           "off; a function is no closure",
           closure_writer("wz_x::E::turn::{closure#0}") == "wz_x::E::turn"
           and closure_writer("wz_x::E::turn::{closure#0}::{closure#2}")
           == "wz_x::E::turn::{closure#0}"
           and closure_writer("wz_x::E::turn") is None
           and symbol_text("_RNvCs1_4wz_x1f.llvm.123") == "_RNvCs1_4wz_x1f")

    lib_rs, api_c = "/wz/crates/wz-x/src/lib.rs", "/wz/p/src/api/api.c"
    sections, at = _fixture_info()
    frames = ledger.code_frames(sections, True, [(0x1000, 0x1100), (0x2000, 0x2100)],
                                {0: {1: lib_rs, 2: api_c}.get})
    expect("the frame reader names each frame's function by the linkage name of the entry its "
           "abstract origin names, else by its own name, and gives the ranges of one inlined call "
           "one entry",
           [(f.start, f.end, f.depth, f.origin, f.function, f.entry) for f in frames]
           == [(0x1000, 0x1100, 0, lib_rs, "L_outer", at["body"]),
               (0x1010, 0x1030, 1, lib_rs, "L_inner", at["first"]),
               (0x1018, 0x1020, 2, lib_rs, "L_closure", at["handed"]),
               (0x1040, 0x1050, 1, lib_rs, "L_inner", at["second"]),
               (0x1060, 0x1070, 1, lib_rs, "L_inner", at["second"]),
               (0x2000, 0x2010, 0, api_c, "z_put", at["c"])])
    read, unnamed = read_families(frames, {"L_outer": "wz_x::caller",
                                           "L_inner": "<wz_x::Inner<u8>>::get",
                                           "L_closure": "wz_x::caller::{closure#0}"})
    record = ledger.frames_bytes("p", "cd" * 32, frames)

    def refused(data: bytes, case_id: str, digest: str) -> bool:
        try:
            frames_of(data, case_id, digest)
        except FramesUnread:
            return True
        return False

    expect("the frames are read from the size ledger's record of the same build of the same "
           "case, and a record of another build, of another case, of no function or that does "
           "not read is refused",
           frames_of(record, "p", "cd" * 32) == frames
           and refused(record, "p", "ef" * 32) and refused(record, "q", "cd" * 32)
           and refused(ledger.frames_bytes("p", "cd" * 32, frames[1:2]), "p", "cd" * 32)
           and refused(b"no record", "p", "cd" * 32))
    expect("an inlined call is one copy however many ranges it has, and the closure its caller "
           "handed it is the caller's bytes, not the copy's",
           read == {"wz_x::Inner::get": Family("wz_x::Inner::get", 2, 0x18 + 0x20, 0x20, 1)}
           and unnamed == 0)

    core_rs = "/rustc/0123456789abcdef/library/core/src/ptr/mod.rs"
    nested = [ledger.Frame(0x3000, 0x3100, 0, None, lib_rs, "R_body", 100),
              ledger.Frame(0x3000, 0x3040, 1, lib_rs, lib_rs, "R_f", 101),
              ledger.Frame(0x3010, 0x3018, 2, lib_rs, lib_rs, "R_f_closure", 102),
              ledger.Frame(0x3020, 0x3030, 2, lib_rs, core_rs, "R_core", 103),
              ledger.Frame(0x3030, 0x3038, 2, lib_rs, lib_rs, "R_f", 104),
              ledger.Frame(0x3050, 0x3060, 1, lib_rs, lib_rs, "R_f.llvm.7", 105),
              ledger.Frame(0x3070, 0x3078, 1, lib_rs, None, None, 106),
              ledger.Frame(0x3080, 0x3080, 1, lib_rs, lib_rs, "R_g", 107)]
    read, unnamed = read_families(nested, {"R_body": "wz_x::body", "R_f": "wz_x::f",
                                           "R_f_closure": "wz_x::f::{closure#0}",
                                           "R_core": "core::ptr::read::<u8>"})
    expect("a closure written in the copy's own function is its bytes, a runtime function is no "
           "family and its inlined code its caller's, a copy nested in a copy of its own family "
           "counts its bytes once, and a call no entry names is counted apart",
           read == {"wz_x::f": Family("wz_x::f", 3, 0x40 + 0x10, 0x40, 1)} and unnamed == 1)

    threshold = {"copies": 4, "bytes": 600}
    table = {"threshold": threshold, "hot": {"wz_x::Hot::get": "the put reads it"}}
    families = {name: Family(name, copies, size, size // copies, copies)
                for name, copies, size in (("wz_x::New::look", 5, 900),
                                           ("wz_x::Kept::find", 6, 700),
                                           ("wz_x::Hot::get", 8, 1200),
                                           ("wz_x::Small::one", 3, 2000),
                                           ("wz_x::Shrunk::two", 4, 650))}
    rows = {"wz_x::Kept::find": {"copies": 6, "bytes": 650},
            "wz_x::Hot::get": {"copies": 8, "bytes": 1100},
            "wz_x::Shrunk::two": {"copies": 5, "bytes": 700},
            "wz_x::Gone::away": {"copies": 4, "bytes": 800}}
    findings, notes, measured = grade("c", families, rows, table)
    expect("a new family at or over the threshold fails with the remedy, a family over its row "
           "fails, a hot one with the reason its row is raised by, and one under the threshold "
           "in copies is held by nothing",
           findings == [
               "c: wz_x::Hot::get: 8 inline copies, 1200 B outside its own body, over its row "
               "(8 copies, 1100 B): it is hot (the put reads it), and its row is raised only in "
               "the commit that says why the hot path needs the copies",
               "c: wz_x::New::look: 5 inline copies, 900 B outside its own body, at or over the "
               "threshold (4 copies and 600 B) with no row: " + REMEDY,
               "c: wz_x::Kept::find: 6 inline copies, 700 B outside its own body, over its row "
               "(6 copies, 650 B): " + REMEDY]
           and list(measured) == ["wz_x::Hot::get", "wz_x::New::look", "wz_x::Kept::find",
                                  "wz_x::Shrunk::two"])
    expect("a reading under its row prints the tighter row, and a row whose family is gone can go",
           notes == ['wz_x::Shrunk::two: under its row (5 copies, 700 B): commit the tighter row '
                     '"wz_x::Shrunk::two": {"copies": 4, "bytes": 650}',
                     "wz_x::Gone::away: no inline copy read: its row can go"])
    hot_new, _, _ = grade("c", {"wz_x::Hot::get": families["wz_x::Hot::get"]}, {}, table)
    unfilled, _, _ = grade("c", families, None, table)
    held, held_notes, _ = grade("c", {"wz_x::Kept::find": families["wz_x::Kept::find"]},
                                {"wz_x::Kept::find": {"copies": 6, "bytes": 700}}, table)
    expect("a hot family still needs its row, an unfilled case fails with the command that "
           "prints its rows, and a family at its row passes",
           hot_new == ["c: wz_x::Hot::get: 8 inline copies, 1200 B outside its own body, named "
                       'hot, with no row: commit its row "wz_x::Hot::get": '
                       '{"copies": 8, "bytes": 1200}']
           and len(unfilled) == 1 and unfilled[0].endswith(f"{MEASURE} c prints the rows to commit")
           and held == [] and held_notes == [])
    expect("a hot name no family of the reading has is named, and one a family has is not",
           hot_unread(["wz_x::Hot::get", "wz_x::Renamed::get"], families)
           == ["wz_x::Renamed::get"])

    good = {"about": "x", "schema": SCHEMA, "threshold": {"copies": 4, "bytes": 600},
            "debt": "debt-pico-host-size-ceiling", "hot": {"wz_x::Hot::get": "the put"},
            "cases": {"p": None, "q": {"wz_x::f": {"copies": 4, "bytes": 600}}}}
    expect("a table of the right shape has no finding",
           table_findings(good, ["p", "q"]) == [])
    broken = [({**good, "schema": 2}, "is not schema"),
              ({**good, "extra": 1}, "unknown key 'extra'"),
              ({**good, "threshold": {"copies": 0, "bytes": 600}}, "threshold must state"),
              ({**good, "debt": DEBT_PLACEHOLDER}, "no registered debt"),
              ({**good, "hot": {"wz_x::Hot::get": " "}}, "states no reason"),
              ({**good, "cases": {"r": None}}, "no case of the size ledger"),
              ({**good, "cases": {"p": {"wz_x::f": {"copies": 4}}}}, "must state exactly"),
              ({**good, "cases": {"p": {"wz_x::f::{closure#0}": {"copies": 4, "bytes": 600}}}},
               "is a closure"),
              ({**good, "cases": {"p": []}}, "are no object")]
    expect("a table of the wrong shape names what is wrong",
           all(any(said in finding for finding in table_findings(t, ["p", "q"]))
               for t, said in broken)
           and table_findings(None, []) != [])
    committed = table_findings(load_table(), ledger_case_ids())
    for finding in committed:
        print(f"  inline-copies selftest: {finding}", file=sys.stderr)
    expect(f"the committed table ({TABLE.relative_to(ROOT)}) holds to its own rules",
           committed == [])

    print(f"  inline-copies selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    modes = ("--check", "--measure", "--selftest")
    if len(argv) < 2 or argv[1] not in modes or (argv[1] == "--selftest" and len(argv) != 2):
        print(__doc__, file=sys.stderr)
        return 2
    if argv[1] == "--selftest":
        return cmd_selftest()
    parser = argparse.ArgumentParser(prog=f"inline_copies_gate.py {argv[1]}", add_help=False)
    parser.add_argument("--shards", type=int)
    parser.add_argument("--shard", type=int)
    parser.add_argument("--part")
    parser.add_argument("ids", nargs="*")
    try:
        args = parser.parse_intermixed_args(argv[2:])
    except SystemExit:
        return 2
    shard = None
    if args.part is not None:
        if args.shards is not None or args.shard is not None:
            print("  inline-copies: give a part or --shards N --shard K, not both", file=sys.stderr)
            return 2
        try:
            shard = cost.part_shard(args.part)
        except ValueError as e:
            print(f"  inline-copies: {e}", file=sys.stderr)
            return 2
    elif args.shards is not None or args.shard is not None:
        if args.shards is None or args.shard is None or not 0 <= args.shard < args.shards:
            print("  inline-copies: give --shards N and --shard K with 0 <= K < N",
                  file=sys.stderr)
            return 2
        shard = (args.shards, args.shard)
    sys.stdout.reconfigure(line_buffering=True)
    return cmd_run(argv[1][2:], shard, args.ids)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
