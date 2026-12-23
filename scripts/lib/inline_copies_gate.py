#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4619 (debt-pico-host-size-ceiling) -- the inline copies of the pico C ABI's package library:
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
debug sections (the cost gate's case target, whose code the packaged file carries unchanged). Its
frames are the size ledger's: that gate reads each case's `.debug_info` once, for its areas
(`dwarf_reading`, the one reader of a build's inline trees), and writes what it read as the
case's frames record (`frames_path`, `frames_bytes`), with the sha256 of the library it read.
This gate reads that record and parses no debug section itself, so a case's `.debug_info` is
parsed once in Layer C1cs. A record of another build than the one the case's target holds, of
another case, or of no function is refused (`frames_of`): the ledger's leg runs before this one,
and a record left by an earlier build is never read as this build's. A frame is a function with
code in the library or a call inlined into it (DW_TAG_inlined_subroutine), with its addresses,
its depth, the function's name (its linkage name where an entry states one, through
DW_AT_abstract_origin and DW_AT_specification, else its DW_AT_name) and its place in the source
(`placed_frames`): the file it is written in and the first line of it the copy holds.

The case builds are built with line tables only (`wz_package.SHIP_DEBUG`, the one build the
packaged file is stripped from), and such a build states no linkage name, no namespace and no
declared file of a Rust function: its entry is a DW_AT_name (`get<u8, 4>`, `{closure#0}<T>`).
So a function's place is read from the line table: the file the rows of its own bytes name, or
the file its own inlined calls are written in.

A COPY is one inlined call: one entry, however many address ranges its code lies in. Its FAMILY,
for a function named by its DW_AT_name alone, is that name without rustc's generic arguments
(`plain_name`) in the module its file is (`source_module`, the size ledger's `RustSources`):
`wz_session_core::slot_map::get`. Every instantiation of one function is one family, and so are
the functions of one name in one file (an inherent `as_str` and a trait's `as_str` that inlines
it), which a build of line tables only does not tell apart. For a function named by its linkage
name, the family is that name demangled (as the ledger's `--explain` names bodies), the hashes
of the build removed and every generic argument list taken off (`generic_key`), and an inherent
impl's brackets dropped (`<a::B>::f` is `a::B::f`; a trait impl keeps `<a::B as c::D>::f`).

A copy's BYTES are the bytes of its ranges, less those of a closure handed to it. A closure is the
code of the function it is written in, so its bytes inlined inside a copy of the function it was
handed to are its writer's: they are taken off every frame between the closure and the frame of
its writer in the byte's inline chain, and a closure is no family of its own. A linkage name
names the writer (`f::{closure#N}`); a DW_AT_name does not, and the writer is read from the
text, a closure being written inside it: the frame of the closure's own file whose first line is
the last at or before the closure's (`writer_at`). Each byte is one copy's: the innermost frame
that holds it and is counted (a family's, not a closure's handed down nor the language runtime's).
So a function that only forwards to another and is inlined with it over the same bytes is no copy
of its own, and a copy nested in another takes its bytes out of the outer one: no byte is a cost
of two families.

A function written in a file of the language runtime (Rust's core, alloc and std, a C
toolchain's headers; `language_runtime_file`) is no family: its inlined code is its caller's, by
the rule the size ledger reads areas with, and the remedy for it is never one body of its own.

## The rule

A family is OVER the threshold when it has at least `threshold.copies` copies and their bytes are at
least `threshold.bytes`. Each case of the table holds a row per family over the threshold,
`{"copies": N, "bytes": B}`, the reading it was set from: a ratchet, moving down only.

- A family whose copies hold no more bytes than the calls that would replace them is no cost of
  copying, whatever its count: outlined, each copy would be a call, and the body would be added.
  It is read as under the threshold. Each copy's call is read at that copy, from the library's
  own instructions (`objdump -d`, `copy_call`): a copy that already is a call of one body out of
  line (calls or tail jumps of that body, on one path or several, beside them nothing that
  computes: register moves, stack spills, the enclosing function's frame code and its own jumps)
  is those calls, its outlining done; any other copy would be a `call rel32`
  handing its first operand, formed as the copy forms it (the `lea` of its first memory operand's
  address, a register move where it reads none). The reader knows x86-64 code; a library of
  another machine reads no call, and exempts nothing.
- A family over the threshold with no row fails: "outline it: one body, or name it hot with the
  reason". Outlining is the textbook form of base-sessions.md 6.5: the control's work one
  non-generic body out of line, its entry point `#[inline(never)]`. A family the receive, the
  delivery or the put keeps in line for its instructions is named in `hot` with the reason, and its
  row is committed with it.
- A family over its row, in copies or in bytes, fails; a hot family's row is raised only in the
  commit that says why the hot path needs the copies.
- A family whose code wz does not write (generated, vendored) is outlined where it is written, so
  `waits` names the item outside the tree that will do it: its failure names that owner and
  still fails, and its row is not raised for the wait.
- A reading under its row prints the tighter row to commit; a row whose family reads under the
  threshold, or no copy, is printed as a row that can go.
- A case whose rows are null is unfilled and fails with the rows this run reads; `--measure` prints
  every row. The rows are set from a measurement, never written by hand.

A row that is not hot is carried under the table's `debt` (`debt-<id>`, an entry of the store's
inventory).

## Where it runs

Layer C1cs, as the leg after the size ledger's, whose frames records it reads: with `--shards N
--shard K`, or a part of the fleet (`--part case-<id>` or `--part shard-K-of-N`), a case is read
only on the shard the cost gate deals it to, which is the shard the ledger read it on, and every
shard checks the table itself, which needs no build. By hand, `size_ledger_gate.py --measure ID`
writes the record this gate's `--measure ID` reads.
Layer C0 runs `--selftest`, which holds the family names, the frame reader's names on a synthetic
`.debug_info`, the record's freshness, the closure rule, the threshold and the ratchet on
synthetic frames, the families of a slice of a real case's frames, the call read at a copy on
listings of a real case's copies (one call, one access, a body of its own) and one copy of two
functions inlined over the same bytes, and the committed table to its own rules.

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
import bisect
import json
import pathlib
import re
import struct
import subprocess
import sys
from collections.abc import Callable, Iterable, Mapping, Sequence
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
TABLE_KEYS = frozenset(("about", "schema", "threshold", "debt", "hot", "waits", "cases"))
COUNT_KEYS = frozenset(("copies", "bytes"))
MEASURE = "python3 scripts/lib/inline_copies_gate.py --measure"
REMEDY = "outline it: one body, or name it hot with the reason"
# A closure's name: the function it is written in, then its own segment.
_CLOSURE = re.compile(r"(.+)::\{closure#\d+\}")
FAMILIES_SHOWN = 40
# The machines an ELF header names that the gate tells apart: x86-64, whose code it reads, and
# 32-bit Arm, which its selftest reads a header of in the other byte order.
EM_X86_64, EM_ARM = 62, 40
# x86-64: a call by a 32-bit displacement (E8 cd), and a move of one 64-bit register into another
# (REX.W 89 /r), which hands an operand a copy holds in a register.
CALL_REL32 = 5
MOVE_REGISTER = 3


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


def plain_name(name: str) -> str:
    """A function's DW_AT_name without the generic arguments rustc writes after it: `get<u8>` is
    `get` and `{closure#0}<T>` is `{closure#0}`. One segment of a path, never a path."""
    return name.split("<", 1)[0] or name


def placed_family(module: str, name: str) -> str:
    """The family of a function named by its DW_AT_name alone, in the module (or, outside every
    crate, the file) its code is written in."""
    return f"{module}::{plain_name(name)}"


def writer_at(chain: ledger.Chain, families: list[str | None], at: int,
              by_place: bool) -> int | None:
    """The index in `chain` (innermost first) of the frame the closure at `at` is written in, or
    None when the chain holds none. A closure named by its linkage name names its writer
    (`closure_writer`), the nearest frame of that family. One named by its DW_AT_name alone
    names no writer, and its text is read instead: a closure is written inside its writer, so the
    writer is the frame of the closure's own file whose first line read (`Frame.line`) is the
    last at or before the closure's; a function the closure is handed to begins after it or before
    its writer."""
    if not by_place:
        named = families[at]
        writer = closure_writer(named) if named is not None else None
        return next((j for j in range(at + 1, len(chain)) if families[j] == writer), None)
    closure = chain[at]
    if closure.home is None or closure.line is None:
        return None
    found: int | None = None
    found_line = 0
    for j in range(at + 1, len(chain)):
        frame = chain[j]
        if (frame.home == closure.home and frame.line is not None
                and found_line < frame.line <= closure.line):
            found, found_line = j, frame.line
    return found


# ── the copies of each family ──────────────────────────────────────────────────────────────────


@dataclass(frozen=True)
class Family:
    """What a library holds of one inlined function: its copies (inlined calls with a byte of
    their own), their bytes (each byte once, a closure handed to a copy taken off), the bytes of
    its largest copy, how many bodies (functions out of line) hold a copy, and the bytes of the
    calls that would replace its copies (`copy_call`; 0 where no copy's call is read)."""
    name: str
    copies: int
    bytes: int
    largest: int
    bodies: int
    call: int = 0


def read_families(frames: Iterable[ledger.Frame], demangled: Mapping[str, str],
                  place: Callable[[str], str],
                  call_of: Callable[[Sequence[tuple[int, int]], int], int] | None = None
                  ) -> tuple[dict[str, Family], int]:
    """Each family of the inlined calls among `frames` (module doc, "What is read"), by its name,
    and the number of inlined calls with no family: no entry names their function, or only its
    DW_AT_name does and no file of it was read. `demangled` maps a linkage name (`symbol_text`)
    to its demangled text; a name it lacks, or maps to itself, is no linkage name. `place` names
    the module a source file is (`source_module`). `call_of` reads the call that would replace
    a copy from its own address ranges and its bytes; none reads no call."""
    names: dict[tuple[str, str | None], tuple[str | None, bool]] = {}

    def family_of(frame: ledger.Frame) -> tuple[str | None, bool]:
        """The frame's family, and whether it is named by its place in the source rather than by
        its linkage name."""
        if frame.function is None:
            return None, False
        key = (frame.function, frame.home)
        if key not in names:
            text = symbol_text(frame.function)
            linked = demangled.get(text, text)
            if linked != text:
                names[key] = (family_name(linked), False)
            elif frame.home is None:
                names[key] = (None, True)
            else:
                names[key] = (placed_family(place(frame.home), frame.function), True)
        return names[key]

    held = [frame for frame in frames if frame.end > frame.start]
    unnamed = {frame.entry for frame in held
               if frame.depth > 0 and frame.entry is not None and family_of(frame)[0] is None}
    own: dict[int, int] = {}
    ranges: dict[int, list[tuple[int, int]]] = {}
    family_of_copy: dict[int, str] = {}
    body_of_copy: dict[int, int | None] = {}
    total: dict[str, int] = {}
    for start, end, chain in ledger.frame_chains(held):
        size = end - start
        read = [family_of(frame) for frame in chain]
        families = [family for family, _ in read]
        handed: set[int] = set()
        for i, (family, by_place) in enumerate(read):
            if family is None or closure_writer(family) is None:
                continue
            writer = writer_at(chain, families, i, by_place)
            if writer is not None:
                handed.update(range(i + 1, writer))
        body = chain[-1].entry if chain[-1].depth == 0 else None
        for i, frame in enumerate(chain):
            family = families[i]
            if (frame.depth == 0 or i in handed or frame.entry is None or family is None
                    or closure_writer(family) is not None
                    or (frame.home is not None and ledger.language_runtime_file(frame.home))):
                continue
            own[frame.entry] = own.get(frame.entry, 0) + size
            ranges.setdefault(frame.entry, []).append((start, end))
            family_of_copy[frame.entry] = family
            body_of_copy[frame.entry] = body
            total[family] = total.get(family, 0) + size
            break
    sizes: dict[str, list[int]] = {}
    bodies: dict[str, set[int]] = {}
    calls: dict[str, int] = {}
    for entry, size in own.items():
        family = family_of_copy[entry]
        sizes.setdefault(family, []).append(size)
        where = body_of_copy[entry]
        if where is not None:
            bodies.setdefault(family, set()).add(where)
        if call_of is not None:
            calls[family] = calls.get(family, 0) + call_of(ranges[entry], size)
    return ({family: Family(family, len(listed), total[family], max(listed),
                            len(bodies.get(family, ())), calls.get(family, 0))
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
    waits = table.get("waits")
    cases = table.get("cases")
    rowed = ({name for rows in cases.values() if isinstance(rows, dict) for name in rows}
             if isinstance(cases, dict) else set())
    if not isinstance(waits, dict):
        out.append(f"{where}: waits is no object of family names to the item each waits on")
    else:
        for name, reason in waits.items():
            if not name or not isinstance(reason, str) or not reason.strip():
                out.append(f"{where}: the waiting family {name!r} names no item it waits on")
            elif isinstance(hot, dict) and name in hot:
                out.append(f"{where}: {name!r} is named hot and waiting: it is kept in line or "
                           f"outlined, not both")
            elif name not in rowed:
                out.append(f"{where}: the waiting family {name!r} has no row in any case: the "
                           f"wait can go")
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


def elf_machine(head: bytes) -> int | None:
    """The machine an ELF file's header names (`e_machine`, in the byte order it states), or None
    for a file that is no ELF."""
    if len(head) < 20 or head[:4] != b"\x7fELF" or head[5] not in (1, 2):
        return None
    return struct.unpack_from("<H" if head[5] == 1 else ">H", head, 18)[0]


@dataclass(frozen=True)
class Instruction:
    """One instruction of a library's code: its address, its length in bytes, and its text as
    `objdump -d -w -M intel` prints it (the mnemonic, then the operands), the comment objdump adds
    after it taken off."""
    at: int
    size: int
    text: str


class CodeUnread(Exception):
    """A library's code could not be listed."""


_LISTED = re.compile(r"\s*([0-9a-f]+):\t((?:[0-9a-f]{2} )+)\s*\t([^#]*)")
# Prefixes objdump writes before a mnemonic, none of which changes what a copy would cost as a call.
_PREFIXES = frozenset(("bnd", "notrack", "cs", "ds", "data16", "addr32"))
# A jump to the first byte of a function (objdump names its target with no `+offset`): a tail call.
_TO_A_FUNCTION = re.compile(r"[0-9a-f]+ <[^+>]+>")
# A jump to a place inside a function (objdump names its target with an `+offset`).
_LOCAL_JUMP = re.compile(r"[0-9a-f]+ <[^>]*\+0x[0-9a-f]+>")
# The code of the function a copy lies in, which it keeps with a call in the copy's place.
_FRAME_CODE = frozenset(("push", "pop", "ret", "nop", "endbr64", "int3"))
# A move of data (`mov` and its sized, extending and vector forms) or the forming of an address.
_MOVES = re.compile(r"mov[a-z]*|lea")
_ADDRESS = re.compile(r"\[([^\]]+)\]")
_SIB_BASES = frozenset(("rsp", "r12"))
_DISPLACED_BASES = frozenset(("rbp", "r13"))


def listed_code(text: str) -> list[Instruction]:
    """The instructions of an `objdump -d -w -M intel` listing that shows their bytes, in address
    order."""
    out = [Instruction(int(found.group(1), 16), len(found.group(2).split()), found.group(3).strip())
           for found in map(_LISTED.match, text.splitlines()) if found is not None]
    out.sort(key=lambda insn: insn.at)
    return out


def split_text(text: str) -> tuple[str, str]:
    """An instruction's mnemonic, its prefixes (`_PREFIXES`) taken off, and its operands."""
    words = text.split()
    while len(words) > 1 and words[0] in _PREFIXES:
        words = words[1:]
    return (words[0] if words else ""), " ".join(words[1:])


def calls_a_body(insn: Instruction) -> bool:
    """Whether the instruction calls a body out of line: a call, or a jump to a function's first
    byte."""
    mnemonic, operands = split_text(insn.text)
    return mnemonic == "call" or (mnemonic == "jmp"
                                  and _TO_A_FUNCTION.fullmatch(operands) is not None)


def beside_a_call(insn: Instruction) -> bool:
    """Whether the instruction is what a call keeps beside it and computes nothing of its own: the
    enclosing function's frame code and its jumps to a place of its own, a register zeroed, a move
    into a register (an argument handed, or a value kept or reloaded across the call), or a spill
    to the stack."""
    mnemonic, operands = split_text(insn.text)
    target, _, source = operands.partition(",")
    if mnemonic in _FRAME_CODE or (mnemonic in ("add", "sub") and target == "rsp"):
        return True
    if mnemonic == "jmp":
        return _LOCAL_JUMP.fullmatch(operands) is not None
    if mnemonic == "xor":
        return target == source
    if _MOVES.fullmatch(mnemonic) is None or not source:
        return False
    return ("[" not in target and "PTR" not in target) or "[rsp" in target


def address_bytes(address: str) -> int:
    """The bytes of a `lea` that forms `address` (an Intel operand's text between its brackets) in
    a 64-bit register: REX.W, the opcode and ModRM; a SIB byte for an index, for a base of rsp or
    r12, or for an address of no base; and the shortest displacement the address takes (none for
    0 off a base other than rbp or r13, one byte to 127 either way, else four; four off rip)."""
    base: str | None = None
    index = False
    displacement = 0
    for term in re.findall(r"[+-]?[^+-]+", address.replace(" ", "")):
        sign = -1 if term.startswith("-") else 1
        term = term.lstrip("+-")
        if "*" in term:
            index = True
        elif term[:1].isdigit():
            displacement += sign * int(term, 0)
        else:
            base = term
    if base == "rip":
        return 3 + 4
    if base is None:
        return 3 + 1 + 4
    sib = 1 if index or base in _SIB_BASES else 0
    if displacement == 0 and base not in _DISPLACED_BASES:
        return 3 + sib
    return 3 + sib + (1 if -128 <= displacement <= 127 else 4)


def copy_call(code: Sequence[Instruction], size: int) -> int:
    """The bytes of the call that would replace a copy of `size` bytes whose own instructions are
    `code` (x86-64; module doc, "The rule"): the copy's own bytes when it already is a call of
    one body out of line (`calls_a_body`, one target, made once or on each of several paths, with
    nothing beside it but `beside_a_call`); else a
    `call rel32` and the forming of the operand it would hand, the address of the copy's first
    memory operand (`address_bytes`), or a register move where it reads none. A copy none of whose
    instructions is read is no call (0)."""
    if not code:
        return 0
    calls = [insn for insn in code if calls_a_body(insn)]
    if (len({split_text(insn.text)[1] for insn in calls}) == 1
            and all(calls_a_body(insn) or beside_a_call(insn) for insn in code)):
        return size
    for insn in code:
        mnemonic, operands = split_text(insn.text)
        found = _ADDRESS.search(operands) if mnemonic not in _FRAME_CODE else None
        if found is not None:
            return CALL_REL32 + address_bytes(found.group(1))
    return CALL_REL32 + MOVE_REGISTER


def code_in(code: Sequence[Instruction], starts: Sequence[int],
            ranges: Iterable[tuple[int, int]]) -> list[Instruction]:
    """The instructions of `code` (in address order, `starts` their addresses) that begin in one
    of `ranges`."""
    out: list[Instruction] = []
    for start, end in ranges:
        at = bisect.bisect_left(starts, start)
        while at < len(code) and code[at].at < end:
            out.append(code[at])
            at += 1
    return out


def read_code(lib: pathlib.Path) -> list[Instruction]:
    """`lib`'s instructions in address order, as objdump lists them; CodeUnread when it cannot."""
    try:
        proc = subprocess.run(["objdump", "-d", "-w", "-M", "intel", str(lib)],
                              capture_output=True, text=True, errors="replace")
    except OSError as e:
        raise CodeUnread(f"objdump could not be run: {e}") from e
    if proc.returncode != 0:
        raise CodeUnread(f"objdump -d failed ({proc.returncode}): {proc.stderr.strip()[-300:]}")
    code = listed_code(proc.stdout)
    if not code:
        raise CodeUnread(f"objdump listed no instruction of {lib}")
    return code


def call_reader(lib: pathlib.Path) -> Callable[[Sequence[tuple[int, int]], int], int] | None:
    """The reader of the call that would replace a copy in `lib` from the copy's address ranges
    and bytes (`copy_call` over its own instructions); None for a library of a machine whose code
    the gate does not read."""
    with lib.open("rb") as f:
        machine = elf_machine(f.read(20))
    if machine != EM_X86_64:
        return None
    code = read_code(lib)
    starts = [insn.at for insn in code]
    return lambda ranges, size: copy_call(code_in(code, starts, ranges), size)


def call_sized(family: Family) -> bool:
    """Whether the family's copies hold no more bytes than the calls that would replace them, each
    read at its copy (`copy_call`)."""
    return family.bytes <= family.call


def over(family: Family, threshold: Mapping[str, int]) -> bool:
    return (family.copies >= threshold["copies"] and family.bytes >= threshold["bytes"]
            and not call_sized(family))


def row_line(name: str, row: Mapping[str, int]) -> str:
    return f"{json.dumps(name)}: {json.dumps(dict(row))}"


def grade(case_id: str, families: Mapping[str, Family], rows: Mapping[str, object] | None,
          table: Mapping[str, object]
          ) -> tuple[list[str], list[str], dict[str, dict[str, int]]]:
    """The findings, the notes and the rows this reading sets (each family over the threshold,
    most bytes first) of one case against its rows (module doc, "The rule"); `table` has passed
    `table_findings`."""
    threshold = table["threshold"]
    hot = table["hot"]
    waits = table["waits"]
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
            if name in hot:
                remedy = (f"it is hot ({hot[name]}), and its row is raised only in the commit "
                          f"that says why the hot path needs the copies")
            elif name in waits:
                remedy = f"it is outlined where it is written, and waits on {waits[name]}"
            else:
                remedy = REMEDY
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


def shard_case_ids(selection: cost.Selection) -> list[str]:
    """The cases the cost gate deals to a shard or a part (`cost.Selection`)."""
    weights = census_shard_plan.read_weights(cost.CASE_WEIGHTS.read_text(encoding="utf-8"))
    notes: list[str] = []
    ids = cost.selection_cases(selection, weights, notes)
    for note in notes:
        print(f"  inline-copies: {note}", file=sys.stderr)
    return ids


def source_module(reader: ledger.RustSources, path: str) -> str:
    """The module a source file of the build is, as the size ledger names its owners
    (`RustSources`): the crate and module its path names, or the module whose `include!` brings
    it in; a file of no crate (C) by its path in the checkout, else as the build wrote it."""
    return reader.owner(path) or reader.includer(path) or reader.checkout_file(path) or path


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
              ) -> tuple[dict[str, Family], int, list[str], bool]:
    """The families of one case's build, read from the frames the size ledger wrote when it read
    the same build (`frames_of`), each with the calls that would replace its copies read from
    the library's code (`call_reader`), the inlined calls no entry names, the notes of the names'
    demangling (a note means the names stand mangled) and whether the library's calls were read."""
    lib = cost.case_build(case, env, prefixes=prefixes).lib
    record = ledger.frames_path(case.id)
    if not record.is_file():
        raise FramesUnread(f"no frames record at {record}: the size ledger's leg writes it when "
                           f"it reads the case ({ledger.MEASURE} {case.id})")
    frames = frames_of(record.read_bytes(), case.id, ledger.library_digest(lib))
    texts = {symbol_text(frame.function) for frame in frames
             if frame.depth > 0 and frame.function is not None}
    demangled, notes = ledger.demangle_names(texts)
    reader = ledger.RustSources(ledger.rust_roots(prefixes), ledger.ROOT)
    call_of = call_reader(lib)
    families, unnamed = read_families(frames, demangled,
                                      lambda path: source_module(reader, path), call_of)
    return families, unnamed, notes, call_of is not None


def run_case(mode: str, case: cost.Case, rows: Mapping[str, object] | None, table: dict,
             env: Mapping[str, str], prefixes: build_normalization.Prefixes) -> int:
    try:
        families, unnamed, demangling, calls_read = read_case(case, env, prefixes)
    except (*ledger.READ_ERRORS, FramesUnread, CodeUnread, ValueError) as e:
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
    sized = sorted(f"{f.name} ({f.bytes} B, calls {f.call} B)" for f in families.values()
                   if f.copies >= threshold["copies"] and f.bytes >= threshold["bytes"]
                   and call_sized(f))
    if sized:
        print(f"  inline-copies: {case.id}: note: at or over the threshold with copies no larger "
              f"than the calls that would replace them, each read at its copy, so outlining "
              f"takes nothing back: {', '.join(sized)}")
    if not calls_read:
        print(f"  inline-copies: {case.id}: note: the library is no x86-64 build, whose code the "
              f"gate reads: no copy's call is read, and no family is read as no larger than its "
              f"calls")
    if unnamed:
        print(f"  inline-copies: {case.id}: note: {unnamed} inlined call(s) whose function no "
              f"entry names, or whose name is its DW_AT_name and no row names its file, counted "
              f"in no family")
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


def cmd_run(mode: str, shard: cost.Selection | None, only: Iterable[str]) -> int:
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
            planned = set(shard_case_ids(shard))
        except (OSError, ValueError) as e:
            print(f"  inline-copies: {cost.CASE_WEIGHTS.name}: {e}", file=sys.stderr)
            return 2
        for case_id in chosen:
            if case_id not in planned:
                print(f"  inline-copies: {case_id} is not built by {cost.selection_name(shard)}; "
                      f"this run checked the table itself")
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
    of the second, each with the file and the line of its call (one by its low and high pc, one by
    a range list of two ranges), the first of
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
              + u(0x0B) + u(0x59) + u(0x0B) + u(0x31) + u(0x13) + b"\x00\x00"
              + u(5) + u(0x1D) + b"\x01" + u(0x55) + u(0x17) + u(0x58) + u(0x0B) + u(0x59)
              + u(0x0B) + u(0x31) + u(0x13) + b"\x00\x00"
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
    put("first", u(4) + q8(0x1010) + u4(0x20) + bytes([1, 7]) + u4(at["inner"]))
    put("handed", u(4) + q8(0x1018) + u4(8) + bytes([1, 8]) + u4(at["closure"]) + b"\x00")
    entries.extend(b"\x00")
    put("second", u(5) + u4(0) + bytes([1, 9]) + u4(at["inner"]) + b"\x00")
    entries.extend(b"\x00")
    put("c", u(6) + b"z_put\x00" + bytes([2]) + q8(0x2000) + u4(0x10))
    entries.extend(b"\x00")
    unit = struct.pack("<HIB", 4, 0, 8) + bytes(entries)
    ranges = q8(0x1040) + q8(0x1050) + q8(0x1060) + q8(0x1070) + q8(0) + q8(0)
    return ({".debug_info": u4(len(unit)) + unit, ".debug_abbrev": abbrev,
             ".debug_ranges": ranges}, at)


def _real_slice() -> tuple[list[ledger.Frame], dict[str, str]]:
    """Frames of four bodies of pico-client-coop-nostd's library as the size ledger reads them
    (a build with line tables only: each function named by its DW_AT_name, placed by
    `placed_frames`), and the module of each file. Every frame is copied with its addresses,
    entries, lines and files; a body keeps only the copies the selftest reads, and a name's generic
    arguments are shortened, which a family drops."""
    core = "/rustc/2d8144b7880597b6e6d3dfd63a9a9efae3f533d3/library/core/src/"
    option, non_null, ptr = core + "option.rs", core + "ptr/non_null.rs", core + "ptr/mod.rs"
    capi, session = "/wz/crates/wz-capi-coop/src/", "/wz/crates/wz-session-core/src/"
    engine, direct, region = capi + "engine.rs", capi + "engine/direct.rs", capi + "region.rs"
    tables, slots, bounded = (session + "session_tables.rs", session + "slot_map.rs",
                              session + "bounded.rs")
    keys, resolve = session + "key_arena.rs", session + "wireexpr_resolve.rs"
    rows = [
        # release_keyexpr: live_on_link is handed a closure the body writes, in another file.
        (0x1FF50, 0x1FFC3, 0, None, "release_keyexpr<IpLinks, PosixClock>", 186182, None,
         engine, 12193),
        (0x1FF66, 0x1FFB6, 1, engine, "live_on_link<IpLinks, PosixClock>", 186199, 12196, direct,
         4247),
        (0x1FF6B, 0x1FF74, 2, direct, "as_mut<DialHeld>", 186220, 4248, option, 764),
        (0x1FF74, 0x1FF79, 2, direct, "parts<IpLinks, PosixClock>", 186241, 4248, direct, 1076),
        (0x1FF79, 0x1FFB1, 2, direct, "{closure#0}<IpLinks, PosixClock>", 186262, 4249, engine,
         12198),
        (0x1FF79, 0x1FFB1, 3, engine, "let_go_of_keyexpr<IpLinks, PosixClock>", 186283, 12198,
         engine, 6686),
        (0x1FF88, 0x1FF8F, 4, engine, "deref_mut<Registry>", 186304, 6687, region, 104),
        (0x1FF88, 0x1FF8F, 5, region, "as_mut<Registry>", 186325, 104, non_null, 478),
        (0x1FF8F, 0x1FF9E, 4, engine, "undeclare_keyexpr<CoopRows, Region>", 186346, 6687,
         tables, 2751),
        (0x1FFB1, 0x1FFB6, 2, direct, "drop_glue<Option<DialHeld>>", 186369, 4250, ptr, 825),
        (0x1FFB1, 0x1FFB6, 3, ptr, "drop_glue<DialHeld>", 186390, 825, ptr, 825),
        # keyexpr_row_at: SlotMap::get of the keyexpr table.
        (104064, 104243, 0, None, "keyexpr_row_at<CoopRows, Region>", 124989, None, tables, 2810),
        (104107, 104189, 3, tables, "get<Keyexpr, KeyexprRow, 306, Region>", 125048, 2815, slots,
         1287),
        (104107, 104127, 4, slots, "deref<Meta, 306, Region>", 125069, 1288, bounded, 1536),
        (104111, 104123, 5, bounded, "as_slice<Meta>", 125090, 1536, bounded, 2188),
        (104111, 104123, 6, bounded, "rows<Meta>", 125111, 2188, bounded, 1615),
        (104131, 104143, 4, slots, "rows_at<Option<KeyexprRow>, 306, Region>", 125134, 1289,
         slots, 792),
        (104131, 104143, 5, slots, "deref<Option<KeyexprRow>, 306, Region>", 125155, 792,
         bounded, 1536),
        (104131, 104143, 6, bounded, "as_slice<Option<KeyexprRow>>", 125176, 1536, bounded,
         2188),
        (104131, 104143, 7, bounded, "rows<Option<KeyexprRow>>", 125197, 2188, bounded, 1615),
        (104143, 104150, 4, slots, "place<Keyexpr>", 125221, 1291, slots, 92),
        (104143, 104147, 5, slots, "from", 125242, 92, core + "convert/num.rs", 82),
        (104147, 104150, 5, slots, "saturating_sub", 125262, 92, core + "num/uint_macros.rs",
         2472),
        (104178, 104183, 4, slots, "branch<NonNull<u8>>", 125283, 1287, option, 2775),
        (104183, 104189, 4, slots, "as_ref<KeyexprRow>", 125304, 1296, option, 742),
        # undeclare_write_filter: SlotMap::get of the write filter table, another instantiation.
        (136816, 137146, 0, None, "undeclare_write_filter<IpLinks, PosixClock>", 200872, None,
         engine, 12982),
        (136916, 137001, 4, engine, "get<WriteFilter, WriteFilterRow, 104, Region>", 201071, 4480,
         slots, 1287),
        (136916, 136944, 5, slots, "deref<Meta, 104, Region>", 201092, 1288, bounded, 1536),
        (136987, 136992, 5, slots, "branch<NonNull<u8>>", 201306, 1287, option, 2775),
        (136992, 137001, 5, slots, "as_ref<WriteFilterRow>", 201327, 1296, option, 742),
        # resolve_parts: KeyBacking::as_str of KeyRef inlining KeyRef::as_str, one file.
        (54672, 55026, 0, None, "resolve_parts<Region, Region, Region>", 14548, None, resolve,
         1332),
        (54858, 54889, 4, core + "ops/function.rs", "as_str", 14835, 250, keys, 964),
        (54858, 54889, 5, keys, "as_str", 14855, 964, keys, 858),
        (54871, 54875, 6, keys, "as_ref<KeyStore>", 14876, 863, non_null, 441),
        (54878, 54889, 6, keys, "text", 14897, 863, keys, 232),
        (54881, 54889, 7, keys, "add<u8>", 14918, 232, core + "ptr/mut_ptr.rs", 961),
    ]
    frames = [ledger.Frame(start, end, depth, call, None, function, entry, call_line, home, line)
              for start, end, depth, call, function, entry, call_line, home, line in rows]
    modules = {engine: "wz_capi_coop::engine", direct: "wz_capi_coop::engine::direct",
               region: "wz_capi_coop::region", tables: "wz_session_core::session_tables",
               slots: "wz_session_core::slot_map", bounded: "wz_session_core::bounded",
               keys: "wz_session_core::key_arena", resolve: "wz_session_core::wireexpr_resolve"}
    return frames, modules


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

    # Red if a part of one case reads another case's frames.
    expect("a part of one case reads that case alone",
           shard_case_ids("case-pico-client-coop-nostd") == ["pico-client-coop-nostd"])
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
           "abstract origin names, else by its own name, reads each call's line, and gives the "
           "ranges of one inlined call one entry",
           [(f.start, f.end, f.depth, f.origin, f.function, f.entry, f.call_line) for f in frames]
           == [(0x1000, 0x1100, 0, lib_rs, "L_outer", at["body"], None),
               (0x1010, 0x1030, 1, lib_rs, "L_inner", at["first"], 7),
               (0x1018, 0x1020, 2, lib_rs, "L_closure", at["handed"], 8),
               (0x1040, 0x1050, 1, lib_rs, "L_inner", at["second"], 9),
               (0x1060, 0x1070, 1, lib_rs, "L_inner", at["second"], 9),
               (0x2000, 0x2010, 0, api_c, "z_put", at["c"], None)])

    placed: list[str] = []

    def unplaced(path: str) -> str:
        placed.append(path)
        return path

    read, unnamed = read_families(frames, {"L_outer": "wz_x::caller",
                                           "L_inner": "<wz_x::Inner<u8>>::get",
                                           "L_closure": "wz_x::caller::{closure#0}"}, unplaced)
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
           and unnamed == 0 and placed == [])

    core_rs = "/rustc/0123456789abcdef/library/core/src/ptr/mod.rs"
    nested = [ledger.Frame(0x3000, 0x3100, 0, None, lib_rs, "R_body", 100),
              ledger.Frame(0x3000, 0x3040, 1, lib_rs, lib_rs, "R_f", 101),
              ledger.Frame(0x3010, 0x3018, 2, lib_rs, lib_rs, "R_f_closure", 102),
              ledger.Frame(0x3020, 0x3030, 2, lib_rs, core_rs, "R_core", 103, home=core_rs),
              ledger.Frame(0x3030, 0x3038, 2, lib_rs, lib_rs, "R_f", 104),
              ledger.Frame(0x3050, 0x3060, 1, lib_rs, lib_rs, "R_f.llvm.7", 105),
              ledger.Frame(0x3070, 0x3078, 1, lib_rs, None, None, 106),
              ledger.Frame(0x3080, 0x3080, 1, lib_rs, lib_rs, "R_g", 107)]
    read, unnamed = read_families(nested, {"R_body": "wz_x::body", "R_f": "wz_x::f",
                                           "R_f_closure": "wz_x::f::{closure#0}",
                                           "R_core": "core::ptr::read::<u8>"}, unplaced)
    expect("a closure written in the copy's own function is its bytes, a runtime function is no "
           "family and its inlined code its caller's, a copy nested in a copy of its own family "
           "takes its bytes out of the outer one, and a call no entry names is counted apart",
           read == {"wz_x::f": Family("wz_x::f", 3, 0x40 + 0x10, 0x38, 1)} and unnamed == 1
           and placed == [])

    expect("a function named by its DW_AT_name alone is its name without rustc's generic "
           "arguments in the module its code is written in",
           plain_name("get<u8, 4>") == "get" and plain_name("{closure#0}<a::B>") == "{closure#0}"
           and plain_name("z_put") == "z_put"
           and placed_family("wz_x::slot_map", "get<wz_x::Row, 306>") == "wz_x::slot_map::get"
           and closure_writer(placed_family("wz_x::e", "{closure#1}<T>")) == "wz_x::e")
    same_file = [ledger.Frame(0x5000, 0x5100, 0, None, None, "w", 200, home=lib_rs, line=40),
                 ledger.Frame(0x5010, 0x5060, 1, lib_rs, None, "after<T>", 201, 41, lib_rs, 80),
                 ledger.Frame(0x5020, 0x5040, 2, lib_rs, None, "{closure#0}<T>", 202, 82, lib_rs,
                              43),
                 ledger.Frame(0x5080, 0x50C0, 1, lib_rs, None, "before", 203, 45, lib_rs, 20),
                 ledger.Frame(0x5090, 0x50A0, 2, lib_rs, None, "{closure#1}", 204, 22, lib_rs, 46),
                 ledger.Frame(0x50C0, 0x50C8, 1, lib_rs, None, "lost", 205, 47)]
    read, unnamed = read_families(same_file, {}, lambda path: "wz_x")
    expect("a closure named by its DW_AT_name alone is its writer's, the frame of its file whose "
           "first line is the last at or before the closure's, whether the function it is "
           "handed to begins after it or before its writer; a call of no file is counted apart",
           read == {"wz_x::after": Family("wz_x::after", 1, 0x30, 0x30, 1),
                    "wz_x::before": Family("wz_x::before", 1, 0x30, 0x30, 1)}
           and unnamed == 1)
    real_frames, real_modules = _real_slice()
    read, unnamed = read_families(real_frames, {}, lambda path: real_modules.get(path, path))
    expect("a slice of pico-client-coop-nostd: every instantiation of one function is one family, "
           "each byte is the innermost copy's (the trait's as_str and the inherent one it inlines "
           "are one copy, a lookup's bytes inside a get are the lookup's), a closure handed to "
           "live_on_link is its writer's in another file, and no function of the language runtime "
           "is a family",
           {name: (f.copies, f.bytes, f.largest, f.bodies) for name, f in read.items()}
           == {"wz_session_core::slot_map::get": (2, 100, 57, 2),
               "wz_session_core::slot_map::place": (1, 7, 7, 1),
               "wz_session_core::bounded::deref": (2, 36, 28, 2),
               "wz_session_core::bounded::rows": (2, 24, 12, 1),
               "wz_session_core::key_arena::as_str": (1, 20, 20, 1),
               "wz_session_core::key_arena::text": (1, 11, 11, 1),
               "wz_capi_coop::engine::direct::live_on_link": (1, 0x13, 0x13, 1),
               "wz_capi_coop::engine::direct::parts": (1, 5, 5, 1),
               "wz_capi_coop::engine::let_go_of_keyexpr": (1, 0x38 - 7 - 15, 0x38 - 7 - 15, 1),
               "wz_capi_coop::region::deref_mut": (1, 7, 7, 1),
               "wz_session_core::session_tables::undeclare_keyexpr": (1, 15, 15, 1)}
           and unnamed == 0)
    reader = ledger.RustSources([("/wz", ROOT)], ROOT)
    expect("a source file's module is the crate and module its path names in the checkout, and a "
           "file of no crate is its path in the checkout",
           source_module(reader, "/wz/crates/wz-session-core/src/key_arena.rs")
           == "wz_session_core::key_arena"
           and source_module(reader, "/wz/crates/wz-capi-coop/src/engine/direct.rs")
           == "wz_capi_coop::engine::direct"
           and source_module(reader, "/wz/p/src/api/api.c") == "p/src/api/api.c")

    threshold = {"copies": 4, "bytes": 600}
    table = {"threshold": threshold, "hot": {"wz_x::Hot::get": "the put reads it"},
             "waits": {"wz_x::Made::kind": "the generator's item 9"}}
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
    store = Family("wz_x::runtime_cell::store", 84, 660, 12, 30, 672)
    grown = Family("wz_x::runtime_cell::store", 84, 673, 12, 30, 672)
    unread_calls = Family("wz_x::runtime_cell::store", 84, 660, 12, 30)
    sized, sized_notes, sized_read = grade("c", {store.name: store}, {}, table)
    unsized, _, _ = grade("c", {unread_calls.name: unread_calls}, {}, table)
    outgrown, _, _ = grade("c", {grown.name: grown}, {}, table)
    _, gone_notes, _ = grade("c", {store.name: store},
                             {store.name: {"copies": 84, "bytes": 660}}, table)
    expect("copies no larger than the calls that would replace them are no cost, whatever their "
           "count; one byte more than the calls, or calls not read, and they are",
           sized == [] and sized_notes == [] and sized_read == {}
           and len(unsized) == 1 and "with no row: " + REMEDY in unsized[0]
           and len(outgrown) == 1 and "673 B outside its own body" in outgrown[0]
           and gone_notes == ["wz_x::runtime_cell::store: 84 copies, 660 B, under the threshold: "
                              "its row can go"]
           and call_sized(store) and not call_sized(grown) and not call_sized(unread_calls)
           and family_lines({store.name: store}, threshold, {}) == [])
    head = bytearray(64)
    head[:6] = b"\x7fELF\x02\x01"
    struct.pack_into("<H", head, 18, EM_X86_64)
    big = bytearray(head)
    big[5] = 2
    struct.pack_into(">H", big, 18, EM_ARM)
    expect("an ELF header's machine is read in the byte order it states, and a file that is no "
           "ELF names none",
           elf_machine(bytes(head)) == EM_X86_64 and elf_machine(bytes(big)) == EM_ARM
           and elf_machine(b"MZ" + bytes(62)) is None and elf_machine(bytes(head[:10])) is None)
    listing = "\n".join((
        "Disassembly of section .text:",
        "   4d21e:\t48 8d 3d 3b af 05 00 \tlea    rdi,[rip+0x5af3b]        # a8160 <ROWS_LOCK>",
        "   4d225:\te8 f6 63 fc ff \tcall   13620 <RawLock4lock>",
        "   302cd:\t48 89 df \tmov    rdi,rbx",
        "   302d0:\t48 83 c4 08 \tadd    rsp,0x8",
        "   302d4:\t5b \tpop    rbx",
        "   302d5:\t41 5e \tpop    r14",
        "   302d7:\te9 64 33 fe ff \tjmp    13640 <RawLock6unlock>",
        "   303ab:\t48 89 df \tmov    rdi,rbx",
        "   303ae:\t49 89 d6 \tmov    r14,rdx",
        "   303b1:\te8 6a 32 fe ff \tcall   13620 <RawLock4lock>",
        "   46040:\t41 57 \tpush   r15",
        "   46042:\t41 56 \tpush   r14",
        "   46044:\t41 54 \tpush   r12",
        "   46046:\t53 \tpush   rbx",
        "   46047:\t48 83 ec 28 \tsub    rsp,0x28",
        "   4604b:\t48 8d 3d 0e 21 06 00 \tlea    rdi,[rip+0x6210e]        # a8160 <ROWS_LOCK>",
        "   46052:\te8 c9 d5 fc ff \tcall   13620 <RawLock4lock>",
        "   4d48c:\t41 0f b6 8f f0 06 00 00 \tmovzx  ecx,BYTE PTR [r15+0x6f0]",
        "   4d494:\t84 c9 \ttest   cl,cl",
        "   93c4a:\t4d 85 ff \ttest   r15,r15",
        "   93c4d:\t0f 84 87 00 00 00 \tje     93cda <write_form_in+0xda>",
        "   93cda:\t4d 85 f6 \ttest   r14,r14",
        "   93cdd:\t74 0c \tje     93ceb <write_form_in+0xeb>",
        "   93cdf:\t49 83 fe 01 \tcmp    r14,0x1",
        "   93ce3:\t75 12 \tjne    93cf7 <write_form_in+0xf7>",
        "   93ce5:\t31 c0 \txor    eax,eax",
        "   93ce7:\t31 f6 \txor    esi,esi",
        "   93ce9:\teb 45 \tjmp    93d30 <write_form_in+0x130>",
        "   93cf7:\t4c 89 f1 \tmov    rcx,r14",
        "   93cfa:\t48 83 e1 fe \tand    rcx,0xfffffffffffffffe",
        "   93cfe:\t49 8d 54 24 18 \tlea    rdx,[r12+0x18]",
        "   93d03:\t31 c0 \txor    eax,eax",
        "   93d05:\t48 c7 c7 ff ff ff ff \tmov    rdi,0xffffffffffffffff",
        "   93d0c:\t31 f6 \txor    esi,esi",
        "   93d0e:\t48 03 72 f0 \tadd    rsi,QWORD PTR [rdx-0x10]",
        "   93d12:\t48 0f 42 f7 \tcmovb  rsi,rdi",
        "   93d16:\t48 03 32 \tadd    rsi,QWORD PTR [rdx]",
        "   93d19:\t48 0f 42 f7 \tcmovb  rsi,rdi",
        "   93d1d:\t48 83 c0 02 \tadd    rax,0x2",
        "   93d21:\t48 83 c2 20 \tadd    rdx,0x20",
        "   93d25:\t48 39 c1 \tcmp    rcx,rax",
        "   93d28:\t75 e4 \tjne    93d0e <write_form_in+0x10e>",
        "   93d2a:\t41 f6 c6 01 \ttest   r14b,0x1",
        "   93d2e:\t74 14 \tje     93d44 <write_form_in+0x144>",
        "   93d30:\t48 c1 e0 04 \tshl    rax,0x4",
        "   93d34:\t49 03 74 04 08 \tadd    rsi,QWORD PTR [r12+rax*1+0x8]",
        "   93d39:\t48 c7 c0 ff ff ff ff \tmov    rax,0xffffffffffffffff",
        "   93d40:\t48 0f 42 f0 \tcmovb  rsi,rax",
    ))
    code = listed_code(listing)
    starts = [insn.at for insn in code]

    def called(*ranges: tuple[int, int]) -> int:
        size = sum(end - start for start, end in ranges)
        return copy_call(code_in(code, starts, ranges), size)

    take, release = (0x4D21E, 0x4D22A), (0x302CD, 0x302DC)
    kept, headed = (0x303AB, 0x303B6), (0x46040, 0x46057)
    access = (0x4D48C, 0x4D496)
    run = ((0x93C4A, 0x93C53), (0x93CDA, 0x93CEB), (0x93CF7, 0x93D44))
    expect("objdump's listing reads as each instruction's address, length and text, its comment "
           "taken off",
           len(code) == 48 and code[0] == Instruction(0x302CD, 3, "mov    rdi,rbx")
           and Instruction(0x4D21E, 7, "lea    rdi,[rip+0x5af3b]") in code
           and Instruction(0x4D225, 5, "call   13620 <RawLock4lock>") in code)
    expect("a copy that already is one call of one body out of line is that call, whatever the "
           "register moves and the frame code beside it (listings of pico-api-coop-nostd's "
           "copies of the lock's take and release)",
           called(take) == 12 and called(release) == 15 and called(kept) == 11
           and called(headed) == 23)
    expect("a copy that is one access would be a call handing the address it reads, which this "
           "site forms in 7 B, so a copy of 10 B is no larger than its call",
           called(access) == 5 + 7)
    expect("a copy that is a body of its own would be a call handing its first operand, so a "
           "copy of 103 B is a cost however its operands are formed",
           called(*run) == 5 + 5 and sum(end - start for start, end in run) == 103)
    expect("a copy that calls one body on each of two paths, reloading values and jumping back "
           "into its function, is those calls",
           copy_call([Instruction(0, 3, "mov    rdi,r14"), Instruction(3, 1, "pop    rbx"),
                      Instruction(4, 5, "jmp    13640 <unlock>"),
                      Instruction(9, 3, "mov    rdi,r14"),
                      Instruction(12, 5, "call   13640 <unlock>"),
                      Instruction(17, 5, "mov    r15,QWORD PTR [rsp+0x10]"),
                      Instruction(22, 4, "movaps xmm0,XMMWORD PTR [rsp+0x30]"),
                      Instruction(26, 2, "xor    esi,esi"),
                      Instruction(28, 5, "jmp    1773e <user+0x4e>")], 33) == 33)
    expect("a copy of calls of two bodies, of a call and work beside it, of a call and a store "
           "that is no spill, or of a jump that is no tail call, is no call; a copy of no "
           "instruction read is no call",
           copy_call([Instruction(0, 5, "call   10 <f>"), Instruction(5, 5, "call   20 <g>")], 10)
           == 5 + 3
           and copy_call([Instruction(0, 4, "mov    QWORD PTR [rbx+0x8],rax"),
                          Instruction(4, 5, "call   10 <f>")], 12) == 5 + 4
           and copy_call([Instruction(0, 2, "xor    eax,ecx"),
                          Instruction(2, 5, "call   10 <f>")], 7) == 5 + 3
           and copy_call([Instruction(0, 3, "cmp    rdi,rsi"),
                          Instruction(3, 5, "jmp    20 <g>")], 8) == 5 + 3
           and copy_call([Instruction(0, 5, "jmp    20 <g+0x8>")], 5) == 5 + 3
           and copy_call([], 9) == 0)
    expect("a lea forms an address in REX.W, its opcode, ModRM, a SIB byte where one is needed "
           "and the shortest displacement",
           address_bytes("rip+0x5af3b") == 7 and address_bytes("r15+0x6f0") == 7
           and address_bytes("rsp+0x8") == 5 and address_bytes("rbx") == 3
           and address_bytes("rbp") == 4 and address_bytes("rdx-0x10") == 4
           and address_bytes("r12+rax*1+0x8") == 5 and address_bytes("rax*8+0x10") == 8)
    host_rs = "/wz/crates/wz-host-sync/src/lib.rs"
    place_rs = "/wz/crates/wz-host-sync/src/in_place.rs"
    cell_rs = "/wz/crates/wz-session-core/src/runtime_cell.rs"
    run_rs = "/sce/backends/rust/forge-runtime/src/table/layout.rs"
    modules = {lib_rs: "wz_x", host_rs: "wz_host_sync", place_rs: "wz_host_sync::in_place",
               cell_rs: "wz_session_core::runtime_cell", run_rs: "sce_forge_runtime::table::layout"}
    forwarded = [ledger.Frame(0x4D200, 0x4D500, 0, None, None, "user", 300, home=lib_rs, line=1),
                 ledger.Frame(*take, 1, lib_rs, None, "lock<T>", 301, 5, place_rs, 110),
                 ledger.Frame(*take, 2, place_rs, None, "lock", 302, 112, host_rs, 503),
                 ledger.Frame(*access, 1, lib_rs, None, "load", 303, 9, cell_rs, 140),
                 ledger.Frame(0x93C00, 0x93E00, 0, None, None, "writer", 304, home=lib_rs,
                              line=20)]
    forwarded += [ledger.Frame(*part, 1, lib_rs, None, "len", 305, 30, run_rs, 570)
                  for part in run]
    read, unnamed = read_families(forwarded, {}, modules.__getitem__,
                                  lambda ranges, size: copy_call(code_in(code, starts, ranges),
                                                                 size))
    expect("a function inlined with another over the same bytes is one copy, the innermost's, and "
           "each family carries the calls that would replace its copies",
           read == {"wz_host_sync::lock": Family("wz_host_sync::lock", 1, 12, 12, 1, 12),
                    "wz_session_core::runtime_cell::load":
                        Family("wz_session_core::runtime_cell::load", 1, 10, 10, 1, 12),
                    "sce_forge_runtime::table::layout::len":
                        Family("sce_forge_runtime::table::layout::len", 1, 103, 103, 1, 10)}
           and unnamed == 0
           and [f.name for f in read.values() if call_sized(f)]
           == ["wz_host_sync::lock", "wz_session_core::runtime_cell::load"])
    made = Family("wz_x::Made::kind", 9, 856, 95, 2)
    waiting, _, _ = grade("c", {made.name: made},
                          {made.name: {"copies": 9, "bytes": 838}}, table)
    expect("a waiting family over its row still fails, naming the item it waits on",
           waiting == ["c: wz_x::Made::kind: 9 inline copies, 856 B outside its own body, over its "
                       "row (9 copies, 838 B): it is outlined where it is written, and waits on "
                       "the generator's item 9"])
    expect("a hot name no family of the reading has is named, and one a family has is not",
           hot_unread(["wz_x::Hot::get", "wz_x::Renamed::get"], families)
           == ["wz_x::Renamed::get"])

    good = {"about": "x", "schema": SCHEMA, "threshold": {"copies": 4, "bytes": 600},
            "debt": "debt-pico-host-size-ceiling", "hot": {"wz_x::Hot::get": "the put"},
            "waits": {"wz_x::f": "the generator's item 9"},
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
              ({**good, "cases": {"p": []}}, "are no object"),
              ({**good, "waits": {"wz_x::f": " "}}, "names no item it waits on"),
              ({**good, "waits": {"wz_x::Hot::get": "x"}}, "named hot and waiting"),
              ({**good, "waits": {"wz_x::g": "x"}}, "has no row in any case"),
              ({**good, "waits": []}, "waits is no object")]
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
    shard: cost.Selection | None = None
    if args.part is not None:
        if args.shards is not None or args.shard is not None:
            print("  inline-copies: give a part or --shards N --shard K, not both", file=sys.stderr)
            return 2
        try:
            cost.part_cases(args.part, {}, [])
        except ValueError as e:
            print(f"  inline-copies: {e}", file=sys.stderr)
            return 2
        shard = args.part
    elif args.shards is not None or args.shard is not None:
        if args.shards is None or args.shard is None or not 0 <= args.shard < args.shards:
            print("  inline-copies: give --shards N and --shard K with 0 <= K < N",
                  file=sys.stderr)
            return 2
        shard = (args.shards, args.shard)
    sys.stdout.reconfigure(line_buffering=True)
    return cmd_run(argv[1][2:], shard, args.ids)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv))
