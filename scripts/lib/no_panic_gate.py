#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the no-panic gate: which exported doors of a shipped C library
reach a panic, read from the linked library's call graph (docs/c-abi-engine-and-memory.md, decision
Q5).

## Why this exists

A C library cannot let a panic cross its boundary: an unwind into a C frame is undefined, so a
door either catches it (the zenoh-c ABI's `ffi::guarded`, which answers an error code and needs
the library to unwind) or the process ends (the pico ABI, and every library built to abort).
Decision Q5 moves the shipped profile to `panic = "abort"` only once a gate shows that no door
reaches a panic, so that "no door panics" is a measured property of the library before the
unwinding machinery is taken out. This is that gate. It reads the library the build made, not the
source: what LTO inlined, what it proved dead and what it kept are the library's facts, and a
source reading cannot see them.

## What is read

Each case of capability_cost_gate.py the table names (`deploy/no_panic_reach.json`, `cases`),
built as the size gate builds it (the profile it ships with, the ship rule, its symbols kept), on
an x86-64 ELF host. Four readings of the one file:

  objdump -d -C -w --no-show-raw-insn  every function of every code section and its instructions;
  objdump -R                           the dynamic relocations: what each GOT slot and each pointer
                                       written into data holds once the library is loaded;
  objdump -h -w                        the sections, code or data;
  nm -D --defined-only                 the exported functions, the doors.

## The graph

A node is a function (the span from its label to the next) or a region of data (the span from an
address the code or a relocation names to the next such address, a symbol or the section's end).
Its edges, each read from one instruction or one relocation:

- a direct call or jump (conditional jumps included) to an address outside the function: the
  function there. A jump inside the function is no edge;
- a call or jump through a GOT slot (`call *X(%rip)`): the function the slot's relocation names,
  as the slot is fixed once the library is loaded. A slot that names an imported symbol is a call
  out of the library, which reaches no Rust code of it;
- an address taken (`lea` of a code address, or a load of a GOT slot that holds one): that
  function, as whoever holds the address may call it (a thread's entry handed to the C library, a
  closure handed to the catch machinery);
- any other reference of the code to data (`lea` or a memory operand on `%rip`): that region; a
  region's edges are the relocations inside it (a vtable's methods, a table of handlers, a pointer
  to another region).

What no edge can say is a call through a register or through memory that is no GOT slot (a
`dyn` method, a C callback, a function pointer read from writable memory). Such an instruction
is an UNRESOLVED call, counted as reaching a panic (the conservative reading: its target is not
known, so it is not known to be safe), and the doors that reach a panic only through one are
counted apart (`indirect_only`). The one indirect jump read as no call is LLVM's position-
independent jump table: `movslq (%B,%I,4),%R` then `add %B,%R` then `jmp *%R`, whose targets
are offsets inside the function; any other `jmp *` is an unresolved call.

## Panic entries, end entries, and what is neither

A PANIC ENTRY is a function that starts a panic: every function of `core::panicking` (the funnel
of `panic!`, the bounds, `unwrap` and arithmetic checks), `std::panicking`'s `begin_panic`,
`panic_with_hook` and handler, `rust_begin_unwind`, and `std::panic::resume_unwind` and
`panic_any`. What a panic does depends on the profile: it unwinds to the door's catch, or, built to
abort, ends the process; that difference is what decision Q5 turns on.

An END ENTRY ends the process whatever the profile: the allocation-failure handler
(`handle_alloc_error`, the handlers it calls and `std::alloc::rust_oom`) and `std::process::abort`.
An allocation failure unwinds in no form a shipped library takes, read from the pinned toolchain's
own libraries (1.97.0):

- with `std`, `rust_oom` calls the allocation-error hook and then `std::process::abort` (the
  hook is the default one: a program sets another only with an unstable feature);
- without `std`, over `wz-cdylib-runtime`'s heap, `alloc`'s default handler
  `__rdl_alloc_error_handler` calls `core::panicking::panic_nounwind_fmt`, a panic that cannot
  unwind, and that crate's panic handler ends it in an abort;
- a library with no heap links neither.

So an end entry is counted apart from the panic entries: the abort profile changes nothing on its
paths, and they are repaid otherwise (an allocation that cannot fail, or one that answers its
failure). A path ends at the first entry of either kind.

The unwinding CONTINUATIONS are not entries and are not followed: `_Unwind_Resume`,
`core::panicking::panic_cannot_unwind` and `panic_in_cleanup` (the abort a landing pad of an
`extern "C"` function calls when an unwind reaches it), and the catch side of `catch_unwind`
(`do_catch`, `cleanup`, `__rust_panic_cleanup`). Each runs only while a panic is already
unwinding, so it is reached only where a panic entry is, and that entry is what is counted. The
one way around that is an exception of another language thrown through a C callback, which is
undefined behaviour of the C program and not read here.

## What is reported

A function is OWN when it is a door or its demangled path starts with a `wz_` crate (a trait
impl for a `wz_` type included); every other function (the standard library, the crates of
crates.io) is FOREIGN. A SITE is an own function with an edge (through data regions or not) to a
foreign function that reaches a panic entry through foreign functions alone: the place where
wz's code hands control to something that can panic, which is what a repayment changes (an
error returned instead, or an invariant that makes the call unreachable). For each door the
report names the path to its nearest site, the site, and the foreign chain from it to the entry.

The reading of a case:

  exports         the exported functions;
  reaching        the doors with a path to a panic entry;
  indirect_only   the doors with no such path that reach an unresolved call;
  sites           the distinct (own function, foreign callee) pairs reached from a door;
  ending          the doors with a path to an end entry;
  end_sites       the sites of the end entries, as `sites` are of the panic entries;
  unresolved      the unresolved calls reached from a door (printed, not held).

## The rule

Each case of the table holds a row of the five counts `reaching`, `indirect_only`, `sites`,
`ending` and `end_sites`: a ratchet. A reading above its row, in any of them, fails with the
sites it names; a reading below it prints the tighter row to commit, as the inline copies gate
does. A case whose row is null, or a count of it that is null, is unfilled and fails with the row
this run reads; `--measure` prints every row and every door's paths. The rows only go down. The
decision's end state is the panic counts at zero, after which the shipped profile aborts (Q5);
the end counts go down beside them and do not hold the profile.

A library this reader cannot read (no x86-64 ELF, no symbol table, no door) is exit 2, never a
pass.

## Where it runs

Layer C1cs, a leg beside the size gate's, reading each case on the shard the size gate deals it to
(`--shards N --shard K` or `--part shard-K-of-N`); every shard checks the table itself. Layer C0
runs `--selftest`: the graph rules on synthetic disassembly, and the whole reader on two small
libraries it compiles with the pinned toolchain, one with a door that panics and one without.

Usage:
    no_panic_gate.py --check [--shards N --shard K | --part P] [CASE...]
    no_panic_gate.py --measure [--shards N --shard K | --part P] [CASE...]
    no_panic_gate.py --image LIB      read one library a build made and print its reading
    no_panic_gate.py --selftest

Exit codes: 0 the table holds, 1 a finding, 2 a usage error or a library that cannot be read.
"""

from __future__ import annotations

import argparse
import bisect
import json
import pathlib
import re
import subprocess
import sys
import tempfile
from collections import deque
from collections.abc import Iterable, Mapping
from dataclasses import dataclass, field

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
TABLE = ROOT / "deploy" / "no_panic_reach.json"
SCHEMA = 2
ROW_KEYS = ("reaching", "indirect_only", "sites", "ending", "end_sites")
TABLE_KEYS = frozenset(("about", "schema", "cases"))
MEASURE = "python3 scripts/lib/no_panic_gate.py --measure"
#: Sites printed by --check; --measure and --image print every one.
SITES_SHOWN = 60
#: A library whose disassembly names fewer functions is one whose symbol table is gone (stripped),
#: which this reader cannot judge: its call targets have no names to tell a panic entry by.
MIN_FUNCTIONS = 20

# ── names ────────────────────────────────────────────────────────────────────────────────────────

#: The suffixes a toolchain puts after a symbol (LTO's `.llvm.<n>`, a split cold part) and the
#: hash legacy mangling leaves after demangling.
_SUFFIX = re.compile(r"(?:\.(?:llvm|cold|part|isra|constprop)\.?\d*)+$")
_LEGACY_HASH = re.compile(r"::h[0-9a-f]{16}$")

#: The namespace the v0 mangling demangles the toolchain's own symbols into
#: (`__rustc::rust_begin_unwind`); a legacy-mangled library names them bare.
_RUSTC = r"(?:__rustc::)?"
ENTRY = re.compile(
    r"^(?:core::panicking::(?!panic_cannot_unwind$|panic_in_cleanup$)"
    r"|std::panicking::(?:begin_panic|panic_with_hook|rust_panic|panic_handler|begin_panic_handler)"
    r"|std::panic::(?:resume_unwind|panic_any)"
    rf"|{_RUSTC}(?:rust_begin_unwind|__rust_start_panic|rust_panic)$)"
)
END_ENTRY = re.compile(
    r"^(?:alloc::alloc::handle_alloc_error|std::alloc::rust_oom|std::process::abort$"
    rf"|{_RUSTC}(?:__rust_alloc_error_handler|__rg_oom|__rdl_oom|__rdl_alloc_error_handler)$)"
)
CONTINUATION = re.compile(
    r"^(?:_Unwind_Resume|core::panicking::panic_(?:cannot_unwind|in_cleanup)$"
    r"|std::panicking::(?:try|catch_unwind)::(?:cleanup|do_catch)"
    rf"|{_RUSTC}(?:__rust_panic_cleanup|__rust_drop_panic|__rust_foreign_exception)$|panic_unwind::)"
)
#: The first segment of an own function's path.
_OWN_CRATE = re.compile(r"wz_\w*")


def clean(name: str) -> str:
    """A demangled name without the PLT mark, the toolchain's suffixes and a legacy hash."""
    base = name[:-4] if name.endswith("@plt") else name
    return _LEGACY_HASH.sub("", _SUFFIX.sub("", base))


def first_segment(name: str) -> str:
    """The crate a demangled path starts with: past the brackets, references and `dyn` of a trait
    impl's self type (`<&mut wz_a::B as core::fmt::Debug>::fmt` starts with `wz_a`)."""
    rest = name.lstrip("<")
    while True:
        for lead in ("&", "*const ", "*mut ", "mut ", "dyn ", "["):
            if rest.startswith(lead):
                rest = rest[len(lead):]
                break
        else:
            break
    return re.split(r"::|<|>| |,|;|\]", rest, maxsplit=1)[0]


def is_entry(name: str) -> bool:
    return bool(ENTRY.match(name))


def is_end(name: str) -> bool:
    return bool(END_ENTRY.match(name))


def is_continuation(name: str) -> bool:
    return bool(CONTINUATION.match(name))


def is_own(name: str, doors: frozenset[str]) -> bool:
    return name in doors or bool(_OWN_CRATE.fullmatch(first_segment(name)))


# ── reading the library ──────────────────────────────────────────────────────────────────────────

_LABEL = re.compile(r"^([0-9a-f]+) <(.*)>:$")
_INSN = re.compile(r"^\s*([0-9a-f]+):\t(.*)$")
_SECTION = re.compile(r"^Disassembly of section (\S+):$")
_PREFIX = re.compile(r"^(?:(?:notrack|bnd|rex\.W|cs|ds|lock)\s+)+")
_BRANCH = re.compile(r"^(call|jmp|j[a-z]{1,5}|loop[a-z]*)q?\s+(.*)$")
_DIRECT = re.compile(r"^([0-9a-f]+) <")
_COMMENT = re.compile(r"\s#\s*([0-9a-f]+)(?:\s+<.*>)?\s*$")
_RIP = "(%rip)"
_REG_JMP = re.compile(r"^\*%(\w+)$")
_JT_ADD = re.compile(r"^add\s+%(\w+),%(\w+)$")
_JT_LOAD = re.compile(r"^movslq\s+\(%(\w+),%\w+,4\),%(\w+)$")
_RELOC = re.compile(r"^([0-9a-f]+)\s+(R_X86_64_\w+)\s+(.*)$")
_HEADER = re.compile(r"^\s*\d+\s+(\S+)\s+([0-9a-f]+)\s+([0-9a-f]+)\s+[0-9a-f]+\s+[0-9a-f]+\s+\S+\s+(.*)$")
_FORMAT = re.compile(r"file format (\S+)")


class Unreadable(Exception):
    """The library cannot be read by this reader: the verdict is exit 2, never a pass."""


@dataclass
class Function:
    start: int
    name: str
    section: str
    insns: list[tuple[int, str]] = field(default_factory=list)


@dataclass(frozen=True)
class Section:
    name: str
    start: int
    end: int
    code: bool


@dataclass
class Image:
    """What the four readings of one library say."""
    functions: list[Function]
    sections: list[Section]
    #: GOT slot or data word -> what it holds once loaded: an address of the library, or the name
    #: of an imported symbol.
    relocs: dict[int, int | str]
    #: Exported function name -> address.
    doors: dict[str, int]
    #: Start addresses of data symbols, which bound the regions.
    data_symbols: list[int] = field(default_factory=list)


def parse_disassembly(text: str) -> tuple[list[Function], str]:
    """The functions of an `objdump -d -C -w --no-show-raw-insn` listing, in address order, and the
    file format its header names."""
    fmt = ""
    section = ""
    functions: list[Function] = []
    current: Function | None = None
    for line in text.splitlines():
        insn = _INSN.match(line)
        if insn is not None:
            if current is not None:
                current.insns.append((int(insn.group(1), 16), insn.group(2)))
            continue
        label = _LABEL.match(line)
        if label is not None:
            current = Function(int(label.group(1), 16), label.group(2), section)
            functions.append(current)
            continue
        sec = _SECTION.match(line)
        if sec is not None:
            section = sec.group(1)
            current = None
            continue
        if not fmt:
            found = _FORMAT.search(line)
            if found is not None:
                fmt = found.group(1)
    functions.sort(key=lambda f: f.start)
    return functions, fmt


def parse_relocs(text: str, symbols: Mapping[str, int]) -> dict[int, int | str]:
    """Each relocated word of an `objdump -R` listing and what it holds: an address of the library
    (a relative relocation, or a symbol the library defines, `symbols`), or an imported name."""
    out: dict[int, int | str] = {}
    for line in text.splitlines():
        found = _RELOC.match(line.strip())
        if found is None:
            continue
        where, kind, value = int(found.group(1), 16), found.group(2), found.group(3).strip()
        if kind in ("R_X86_64_RELATIVE", "R_X86_64_IRELATIVE"):
            plus = value.rsplit("+", 1)
            if len(plus) == 2:
                out[where] = int(plus[1], 16)
        elif kind in ("R_X86_64_GLOB_DAT", "R_X86_64_JUMP_SLOT", "R_X86_64_64"):
            name, _, addend = value.partition("+")
            name = name.split("@", 1)[0].strip()
            if name in symbols:
                out[where] = symbols[name] + (int(addend, 16) if addend else 0)
            elif name:
                out[where] = name
    return out


def parse_sections(text: str) -> list[Section]:
    """The allocated sections of an `objdump -h -w` listing."""
    out = []
    for line in text.splitlines():
        found = _HEADER.match(line)
        if found is None:
            continue
        flags = found.group(4)
        if "ALLOC" not in flags:
            continue
        start, size = int(found.group(3), 16), int(found.group(2), 16)
        out.append(Section(found.group(1), start, start + size, "CODE" in flags))
    return sorted(out, key=lambda s: s.start)


def parse_doors(text: str) -> dict[str, int]:
    """The exported functions of an `nm -D --defined-only` listing, their version suffix left off."""
    out = {}
    for line in text.splitlines():
        parts = line.split()
        if len(parts) == 3 and parts[1] in ("T", "W", "i"):
            out[parts[2].split("@", 1)[0]] = int(parts[0], 16)
    return out


def parse_data_symbols(text: str) -> list[int]:
    """The start of each defined data symbol of an `nm --defined-only` listing."""
    out = []
    for line in text.splitlines():
        parts = line.split(None, 2)
        if len(parts) == 3 and parts[1] in "dDrRbBvVgGsS" and len(parts[1]) == 1:
            try:
                out.append(int(parts[0], 16))
            except ValueError:
                continue
    return sorted(set(out))


def _tool(argv: list[str]) -> str:
    try:
        proc = subprocess.run(argv, capture_output=True, text=True, errors="replace")
    except FileNotFoundError as e:
        raise Unreadable(f"{argv[0]} is not on this host") from e
    if proc.returncode != 0:
        raise Unreadable(f"{' '.join(argv[:2])} failed ({proc.returncode}): {proc.stderr.strip()[-300:]}")
    return proc.stdout


def read_image(lib: pathlib.Path) -> Image:
    """The four readings of `lib`, refused (`Unreadable`) where this reader cannot judge it."""
    if not lib.is_file():
        raise Unreadable(f"{lib} is not a file")
    functions, fmt = parse_disassembly(_tool(["objdump", "-d", "-C", "-w", "--no-show-raw-insn", str(lib)]))
    if fmt != "elf64-x86-64":
        raise Unreadable(f"{lib} is {fmt or 'of no format objdump names'}; the reader knows x86-64 ELF")
    if len(functions) < MIN_FUNCTIONS:
        raise Unreadable(f"{lib} names {len(functions)} functions: its symbol table is gone")
    doors = parse_doors(_tool(["nm", "-D", "--defined-only", str(lib)]))
    if not doors:
        raise Unreadable(f"{lib} exports no function")
    symtab = _tool(["nm", "--defined-only", str(lib)])
    symbols = {}
    for line in symtab.splitlines():
        parts = line.split(None, 2)
        if len(parts) == 3:
            try:
                symbols.setdefault(parts[2], int(parts[0], 16))
            except ValueError:
                continue
    symbols.update(doors)
    return Image(functions, parse_sections(_tool(["objdump", "-h", "-w", str(lib)])),
                 parse_relocs(_tool(["objdump", "-R", str(lib)]), symbols), doors,
                 parse_data_symbols(symtab))


# ── the graph ────────────────────────────────────────────────────────────────────────────────────

#: A data region's node id: its start with this bit set, apart from every function's start.
DATA = 1 << 62


@dataclass
class Graph:
    names: dict[int, str]  # function start -> clean name
    edges: dict[int, set[tuple[int, str]]]  # node -> {(node, kind)}; kind: call, addr, data
    unresolved: dict[int, list[int]]  # function start -> addresses of its unresolved calls
    imports: dict[int, set[str]]  # function start -> names it calls out of the library
    doors: dict[str, int]  # door -> its function's start


def _jump_table(insns: list[tuple[int, str]], at: int, reg: str) -> bool:
    """Whether the `jmp *%reg` at index `at` is LLVM's position-independent jump table."""
    base = None
    for _, text in reversed(insns[max(0, at - 3):at]):
        found = _JT_ADD.match(_PREFIX.sub("", text))
        if found is not None and found.group(2) == reg:
            base = found.group(1)
            break
    if base is None:
        return False
    for _, text in reversed(insns[max(0, at - 8):at]):
        found = _JT_LOAD.match(_PREFIX.sub("", text))
        if found is not None and found.group(1) == base and found.group(2) == reg:
            return True
    return False


def build_graph(image: Image) -> Graph:
    """The call graph of `image` (module doc, "The graph")."""
    funcs = image.functions
    starts = [f.start for f in funcs]
    code = [s for s in image.sections if s.code]
    data_sections = [s for s in image.sections if not s.code]

    def section_of(addr: int, among: list[Section]) -> Section | None:
        for s in among:
            if s.start <= addr < s.end:
                return s
        return None

    def function_at(addr: int) -> Function | None:
        i = bisect.bisect_right(starts, addr) - 1
        if i < 0:
            return None
        f = funcs[i]
        if section_of(addr, code) is None:
            return None
        return f

    names = {f.start: clean(f.name) for f in funcs}
    edges: dict[int, set[tuple[int, str]]] = {}
    unresolved: dict[int, list[int]] = {}
    imports: dict[int, set[str]] = {}
    refs: list[tuple[int, int]] = []  # (function start, data address)

    def target_node(addr: int, kind: str, src: int) -> None:
        f = function_at(addr)
        if f is not None:
            if f.start != src or kind != "call":
                edges.setdefault(src, set()).add((f.start, kind))
            return
        if section_of(addr, data_sections) is not None:
            refs.append((src, addr))

    named: set[int] = set()  # every data address any instruction names, a bound of the regions
    for i, f in enumerate(funcs):
        end = funcs[i + 1].start if i + 1 < len(funcs) else 1 << 62
        name = names[f.start]
        if is_continuation(name) or is_entry(name) or is_end(name) or f.name.endswith("@plt"):
            for _, raw in f.insns:
                comment = _COMMENT.search(raw)
                if comment is not None and _RIP in raw:
                    named.add(int(comment.group(1), 16))
            continue
        for k, (addr, raw) in enumerate(f.insns):
            text = _PREFIX.sub("", raw)
            branch = _BRANCH.match(text)
            comment = _COMMENT.search(text)
            if branch is not None:
                op = branch.group(2).strip()
                if op.startswith("*"):
                    if _RIP in op and comment is not None:
                        held = image.relocs.get(int(comment.group(1), 16))
                        if isinstance(held, int):
                            target_node(held, "call", f.start)
                            continue
                        if isinstance(held, str):
                            imports.setdefault(f.start, set()).add(held)
                            continue
                    reg = _REG_JMP.match(op)
                    if branch.group(1) == "jmp" and reg is not None and _jump_table(f.insns, k, reg.group(1)):
                        continue
                    unresolved.setdefault(f.start, []).append(addr)
                    continue
                direct = _DIRECT.match(op)
                if direct is not None:
                    target = int(direct.group(1), 16)
                    if f.start <= target < end:
                        continue
                    callee = function_at(target)
                    if callee is not None and callee.name.endswith("@plt"):
                        imports.setdefault(f.start, set()).add(callee.name[:-4])
                    elif callee is not None:
                        edges.setdefault(f.start, set()).add((callee.start, "call"))
                    else:
                        unresolved.setdefault(f.start, []).append(addr)
                continue
            if comment is None or _RIP not in text:
                continue
            where = int(comment.group(1), 16)
            held = image.relocs.get(where)
            if text.startswith("lea"):
                target_node(where, "addr", f.start)
            elif isinstance(held, int):
                target_node(held, "addr", f.start)
            elif held is None:
                target_node(where, "addr", f.start)

    # Data regions: bounded by every address code or a relocation names, every data symbol and
    # every section's start, so a region never spans two objects something names apart.
    pointed = [v for v in image.relocs.values() if isinstance(v, int)]
    bounds = sorted(set([a for _, a in refs] + [a for a in named if section_of(a, data_sections)]
                        + [v for v in pointed if section_of(v, data_sections)]
                        + image.data_symbols + [s.start for s in data_sections]
                        + [s.end for s in data_sections]))
    words = sorted(image.relocs)

    def region(addr: int) -> int:
        return bisect.bisect_right(bounds, addr) - 1

    for src, addr in refs:
        edges.setdefault(src, set()).add((DATA | bounds[region(addr)], "data"))
    todo = deque(sorted({bounds[region(a)] for _, a in refs}))
    seen = set(todo)
    while todo:
        start = todo.popleft()
        i = bisect.bisect_right(bounds, start)
        stop = bounds[i] if i < len(bounds) else start
        sec = section_of(start, data_sections)
        if sec is not None:
            stop = min(stop, sec.end)
        lo = bisect.bisect_left(words, start)
        while lo < len(words) and words[lo] < stop:
            held = image.relocs[words[lo]]
            lo += 1
            if not isinstance(held, int):
                continue
            f = function_at(held)
            if f is not None:
                edges.setdefault(DATA | start, set()).add((f.start, "data"))
            elif section_of(held, data_sections) is not None:
                nxt = bounds[region(held)]
                edges.setdefault(DATA | start, set()).add((DATA | nxt, "data"))
                if nxt not in seen:
                    seen.add(nxt)
                    todo.append(nxt)

    doors = {}
    for door, addr in image.doors.items():
        f = function_at(addr)
        if f is not None:
            doors[door] = f.start
    return Graph(names, edges, unresolved, imports, doors)


# ── the reading ──────────────────────────────────────────────────────────────────────────────────


@dataclass
class Site:
    own: int  # the own function
    callee: int  # the foreign function it reaches a panic through
    kind: str  # the edge kind: call, addr or data
    chain: list[int]  # callee ... entry, foreign functions alone


@dataclass
class Reading:
    exports: int
    reaching: list[str]
    indirect_only: list[str]
    sites: list[Site]
    unresolved: int
    #: door -> (path of function starts from the door to its nearest site holder, the site), for
    #: each reaching door; and door -> path to its nearest unresolved call, for each indirect one.
    paths: dict[str, tuple[list[int], Site | None]]
    #: The same three for the end entries: the doors with a path to one, the sites, the paths.
    ending: list[str] = field(default_factory=list)
    end_sites: list[Site] = field(default_factory=list)
    end_paths: dict[str, tuple[list[int], Site | None]] = field(default_factory=dict)

    def row(self) -> dict[str, int]:
        return {"reaching": len(self.reaching), "indirect_only": len(self.indirect_only),
                "sites": len(self.sites), "ending": len(self.ending), "end_sites": len(self.end_sites)}


def _reverse(edges: Mapping[int, set[tuple[int, str]]]) -> dict[int, set[int]]:
    out: dict[int, set[int]] = {}
    for src, outs in edges.items():
        for dst, _ in outs:
            out.setdefault(dst, set()).add(src)
    return out


def _back_closure(seeds: Iterable[int], back: Mapping[int, set[int]],
                  keep=lambda node: True) -> set[int]:
    seen = set(seeds)
    todo = deque(seen)
    while todo:
        node = todo.popleft()
        for prev in back.get(node, ()):
            if prev not in seen and keep(prev):
                seen.add(prev)
                todo.append(prev)
    return seen


def _next_hops(goal: Iterable[int], back: Mapping[int, set[int]], keep=lambda node: True) -> dict[int, int]:
    """For each node with a path to `goal` through nodes `keep` accepts, the next node of a shortest
    such path (a node of `goal` maps to itself)."""
    hop = {node: node for node in goal}
    todo = deque(sorted(hop))
    while todo:
        node = todo.popleft()
        for prev in sorted(back.get(node, ())):
            if prev not in hop and keep(prev):
                hop[prev] = node
                todo.append(prev)
    return hop


def _follow(start: int, hop: Mapping[int, int]) -> list[int]:
    path = [start]
    while hop[path[-1]] != path[-1]:
        path.append(hop[path[-1]])
    return path


def read(graph: Graph) -> Reading:
    """The reading of one library's graph (module doc, "What is reported")."""
    door_names = frozenset(graph.doors)
    names = graph.names
    back = _reverse(graph.edges)

    def foreign(node: int) -> bool:
        return bool(node & DATA) or not is_own(names.get(node, ""), door_names)

    reach = set(graph.doors.values())
    todo = deque(sorted(reach))
    while todo:
        node = todo.popleft()
        for nxt, _ in sorted(graph.edges.get(node, ())):
            if nxt not in reach:
                reach.add(nxt)
                todo.append(nxt)

    through: dict[int, list[int]] = {}

    def functions_through(region: int) -> list[int]:
        """The functions a data region leads to through data regions alone."""
        if region not in through:
            seen, found, queue = {region}, set(), deque([region])
            while queue:
                node = queue.popleft()
                for nxt, _ in graph.edges.get(node, ()):
                    if nxt & DATA:
                        if nxt not in seen:
                            seen.add(nxt)
                            queue.append(nxt)
                    else:
                        found.add(nxt)
            through[region] = sorted(found)
        return through[region]

    owns = sorted(n for n in reach if not n & DATA and not foreign(n))

    def reading_of(entries: set[int]) -> tuple[list[str], list[Site], dict[str, tuple[list[int], Site | None]]]:
        """The doors with a path to one of `entries`, the sites, and each such door's path. An entry's
        body is no node's edges (`build_graph`), so a path ends at the first entry of either kind."""
        closure = _back_closure(entries, back)
        foreign_hop = _next_hops(entries, back, foreign)
        sites: dict[tuple[int, int], Site] = {}
        for own in owns:
            for nxt, kind in sorted(graph.edges.get(own, ())):
                callees = functions_through(nxt) if nxt & DATA else [nxt]
                for callee in callees:
                    if foreign(callee) and callee in foreign_hop and (own, callee) not in sites:
                        chain = [n for n in _follow(callee, foreign_hop) if not n & DATA]
                        sites[(own, callee)] = Site(own, callee, "data" if nxt & DATA else kind, chain)
        nearest: dict[int, Site] = {}
        for key in sorted(sites):
            nearest.setdefault(sites[key].own, sites[key])
        site_hop = _next_hops(nearest, back, lambda node: node in closure)
        doors, paths = [], {}
        for door, start in sorted(graph.doors.items()):
            if start not in closure:
                continue
            doors.append(door)
            if start in site_hop:
                path = [n for n in _follow(start, site_hop) if not n & DATA]
                paths[door] = (path, nearest[path[-1]])
            else:
                paths[door] = ([start], None)
        return doors, [sites[k] for k in sorted(sites)], paths

    reaching, sites, paths = reading_of({n for n, name in names.items() if is_entry(name)})
    ending, end_sites, end_paths = reading_of({n for n, name in names.items() if is_end(name)})
    unresolved_hop = _next_hops(graph.unresolved, back)
    indirect_only = []
    for door, start in sorted(graph.doors.items()):
        if door not in paths and start in unresolved_hop:
            indirect_only.append(door)
            paths[door] = ([n for n in _follow(start, unresolved_hop) if not n & DATA], None)
    unresolved = sum(len(v) for k, v in graph.unresolved.items() if k in reach)
    return Reading(len(graph.doors), reaching, indirect_only, sites, unresolved, paths,
                   ending, end_sites, end_paths)


def describe(reading: Reading, graph: Graph, case_id: str, shown: int | None) -> list[str]:
    """The reading as lines: the counts, then each site and each end site with a door that reaches
    it, then each door's paths (all of them when `shown` is None)."""
    name = graph.names.get
    lines = [f"no-panic: {case_id}: {reading.exports} doors, {len(reading.reaching)} reach a panic, "
             f"{len(reading.indirect_only)} more reach an unresolved call, {len(reading.sites)} sites, "
             f"{reading.unresolved} unresolved calls reached; {len(reading.ending)} reach an end, "
             f"{len(reading.end_sites)} end sites"]
    # One path from a door to each function, shortest from the first door that reaches it.
    parent: dict[int, int] = {}
    origin: dict[int, str] = {}
    queue = deque()
    for door, start in sorted(graph.doors.items()):
        if start not in parent:
            parent[start], origin[start] = start, door
            queue.append(start)
    while queue:
        node = queue.popleft()
        for nxt, _ in sorted(graph.edges.get(node, ())):
            if nxt not in parent:
                parent[nxt], origin[nxt] = node, origin[node]
                queue.append(nxt)

    def route_to(node: int) -> tuple[str, list[int]]:
        path = [node]
        while parent[path[-1]] != path[-1]:
            path.append(parent[path[-1]])
        return origin[node], [n for n in reversed(path) if not n & DATA]

    for label, sites in (("site", reading.sites), ("end site", reading.end_sites)):
        for i, site in enumerate(sites):
            if shown is not None and i >= shown:
                lines.append(f"  ... {len(sites) - shown} more {label}s ({MEASURE} {case_id})")
                break
            chain = " -> ".join(name(n, hex(n)) for n in site.chain)
            lines.append(f"  {label} {name(site.own)} =[{site.kind}]=> {chain}")
            if site.own in parent:
                door, route = route_to(site.own)
                lines.append(f"    from {door}: " + " -> ".join(name(n, hex(n)) for n in route))
    if shown is None:
        for verb, door_paths in (("panics", reading.paths), ("ends", reading.end_paths)):
            for door, (path, site) in sorted(door_paths.items()):
                route = " -> ".join(name(n, hex(n)) for n in path)
                if site is None and door in reading.indirect_only:
                    lines.append(f"  door {door}: unresolved call in {route}")
                elif site is None:
                    lines.append(f"  door {door} {verb}: through no site: {route}")
                else:
                    lines.append(f"  door {door} {verb}: {route} =[{site.kind}]=> "
                                 + " -> ".join(name(n, hex(n)) for n in site.chain))
    return lines


# ── the table ────────────────────────────────────────────────────────────────────────────────────


def table_findings(table: object, known: Iterable[str]) -> list[str]:
    """What is wrong with the table itself."""
    if not isinstance(table, dict):
        return ["the table is not an object"]
    out = []
    extra = sorted(set(table) - TABLE_KEYS)
    if extra:
        out.append(f"keys no reader reads: {extra}")
    if table.get("schema") != SCHEMA:
        out.append(f"schema is {table.get('schema')!r}, the reader's is {SCHEMA}")
    cases = table.get("cases")
    if not isinstance(cases, dict) or not cases:
        return out + ["`cases` is not an object of case id to row"]
    known = set(known)
    for case_id, row in cases.items():
        if case_id not in known:
            out.append(f"`cases`: {case_id} is no size case of capability_cost_gate.py")
        if row is None:
            continue
        if (not isinstance(row, dict) or set(row) != set(ROW_KEYS)
                or not all(v is None or (isinstance(v, int) and not isinstance(v, bool) and v >= 0)
                           for v in row.values())):
            out.append(f"`cases`: {case_id}'s row is not {{{', '.join(ROW_KEYS)}}} of counts or nulls")
    return out


def grade(case_id: str, got: Mapping[str, int],
          row: Mapping[str, int | None] | None) -> tuple[list[str], list[str]]:
    """The findings of one case's reading against its row, and the notes of a row to tighten."""
    unfilled = list(ROW_KEYS) if row is None else [key for key in ROW_KEYS if row[key] is None]
    findings, notes = [], []
    if unfilled:
        findings.append(f"{case_id}: the row is unfilled in {', '.join(unfilled)}; commit the row this "
                        f"run reads: {json.dumps(dict(got), sort_keys=False)}")
    if row is None:
        return findings, notes
    for key in ROW_KEYS:
        if row[key] is None:
            continue
        if got[key] > row[key]:
            findings.append(f"{case_id}: {key} {got[key]}, above its row of {row[key]}: a change made "
                            "a door reach a panic or an end; return an error where it panics or "
                            "allocates, or prove the call unreachable")
        elif got[key] < row[key]:
            notes.append(f"{case_id}: {key} {got[key]}, under its row of {row[key]}: lower the row to "
                         f"{got[key]}")
    return findings, notes


# ── running ──────────────────────────────────────────────────────────────────────────────────────


def shard_case_ids(cost, shards: int, shard: int) -> list[str]:
    """The cases the size gate deals to shard `shard` of `shards`."""
    import census_shard_plan  # noqa: PLC0415 -- the shard plan of Layer C1cs

    weights = census_shard_plan.read_weights(cost.CASE_WEIGHTS.read_text(encoding="utf-8"))
    notes: list[str] = []
    ids = cost.shard_cases(shards, shard, weights, notes)
    for note in notes:
        print(f"  no-panic: {note}", file=sys.stderr)
    return ids


def case_library(cost, case_id: str, env: Mapping[str, str], prefixes: object) -> pathlib.Path:
    """The library of one size case, built as the size gate builds it (a build the size gate's leg
    already made is cargo's no-op)."""
    case = {c.id: c for c in cost.CASES}[case_id]
    plan = cost.case_build(case, env, prefixes=prefixes)
    cost.refuse_unshipped(plan)
    cost.run_held(list(plan.cmd), plan.env, None)
    return plan.lib


def cmd_run(mode: str, shard: tuple[int, int] | None, only: list[str]) -> int:
    import capability_cost_gate as cost  # noqa: PLC0415 -- the builds this gate reads

    table = json.loads(TABLE.read_text(encoding="utf-8"))
    blocking = table_findings(table, (c.id for c in cost.CASES))
    for finding in blocking:
        print(f"  no-panic FAIL: {finding}", file=sys.stderr)
    if blocking:
        return 1
    chosen = [c for c in table["cases"] if not only or c in only]
    unknown = sorted(set(only) - set(table["cases"]))
    if unknown:
        print(f"  no-panic: {unknown} are no case of {TABLE.relative_to(ROOT)}", file=sys.stderr)
        return 2
    if shard is not None:
        planned = set(shard_case_ids(cost, *shard))
        chosen = [c for c in chosen if c in planned]
    if not chosen:
        print("  no-panic: no case on this shard")
        return 0
    env, prefixes = cost.build_env()
    rc = 0
    for case_id in chosen:
        try:
            graph = build_graph(read_image(case_library(cost, case_id, env, prefixes)))
        except Unreadable as e:
            print(f"  no-panic FAIL: {case_id}: {e}", file=sys.stderr)
            rc = 2
            continue
        reading = read(graph)
        for line in describe(reading, graph, case_id, None if mode == "measure" else SITES_SHOWN):
            print(line)
        got = reading.row()
        if mode == "measure":
            print(json.dumps({case_id: got}))
            continue
        findings, notes = grade(case_id, got, table["cases"][case_id])
        for note in notes:
            print(f"  no-panic: tighter row: {note}")
        for finding in findings:
            print(f"  no-panic FAIL: {finding}", file=sys.stderr)
        if findings:
            rc = max(rc, 1)
    return rc


def cmd_image(lib: str) -> int:
    try:
        graph = build_graph(read_image(pathlib.Path(lib)))
    except Unreadable as e:
        print(f"  no-panic: {e}", file=sys.stderr)
        return 2
    reading = read(graph)
    for line in describe(reading, graph, lib, None):
        print(line)
    print(json.dumps(reading.row()))
    return 0


# ── selftest ─────────────────────────────────────────────────────────────────────────────────────

# A synthetic library: one code section, a data section, a GOT. Doors: d_clean, d_bounds (calls an
# own helper that indexes), d_got (calls the entry through a GOT slot), d_table (a jump table and
# nothing else), d_indirect (a call through a register), d_tail (an indirect jump that is no
# table), d_lea (takes a closure's address), d_vtable (references a vtable whose method panics),
# d_unwind (a landing pad to the continuations only), d_import (calls the C library through a GOT
# slot and a PLT entry), d_generic (a foreign generic that calls back an own closure which panics),
# d_alloc (an own helper calls a foreign function that both panics and fails an allocation), d_oom
# (an own helper calls a foreign function that only fails an allocation, whose handler calls through
# a register).
_SYNTH_DIS = """
liba.so:     file format elf64-x86-64

Disassembly of section .plt:

0000000000000f00 <memcpy@plt>:
     f00:\tjmp    *0x2000(%rip)        # 3000 <memcpy@GLIBC>

Disassembly of section .text:

0000000000001000 <d_clean>:
    1000:\tmov    %edi,%eax
    1002:\tret
0000000000001010 <d_bounds>:
    1010:\tcall   1100 <wz_a::pick>
    1015:\tret
0000000000001020 <d_got>:
    1020:\tcall   *0x1fda(%rip)        # 3008 <_DYNAMIC+0x8>
    1026:\tret
0000000000001030 <d_table>:
    1030:\tlea    0x100(%rip),%rcx        # 2000 <anon.table>
    1037:\tmovslq (%rcx,%rax,4),%rax
    103b:\tadd    %rcx,%rax
    103e:\tjmp    *%rax
    1040:\tret
0000000000001050 <d_indirect>:
    1050:\tcall   *%rcx
    1052:\tret
0000000000001060 <d_tail>:
    1060:\tmov    %rdi,%rax
    1063:\tjmp    *%rax
0000000000001070 <d_lea>:
    1070:\tlea    0x10(%rip),%rax        # 1180 <wz_a::d_lea::{closure#0}>
    1077:\tjmp    1090 <d_lea_helper>
0000000000001090 <d_lea_helper>:
    1090:\tret
00000000000010a0 <d_vtable>:
    10a0:\tlea    0x100(%rip),%rax        # 2010 <anon.vtable>
    10a7:\tret
00000000000010b0 <d_unwind>:
    10b0:\tcall   1000 <d_clean>
    10b5:\tret
    10b6:\tcall   *0x1f54(%rip)        # 3010 <_DYNAMIC+0x10>
    10bc:\tcall   1500 <_Unwind_Resume@plt>
00000000000010c0 <d_import>:
    10c0:\tcall   *0x1f42(%rip)        # 3018 <_DYNAMIC+0x18>
    10c6:\tcall   f00 <memcpy@plt>
    10cb:\tret
00000000000010d0 <d_generic>:
    10d0:\tcall   1200 <core::slice::sort::insertion_sort::<wz_a::Row, wz_a::d_generic::{closure#0}>>
    10d5:\tret
00000000000010e0 <d_alloc>:
    10e0:\tcall   1220 <wz_a::reserve>
    10e5:\tret
00000000000010f0 <d_oom>:
    10f0:\tcall   1230 <wz_a::grow>
    10f5:\tret
0000000000001100 <wz_a::pick>:
    1100:\tcmp    $0x2,%rsi
    1104:\tja     110a <wz_a::pick+0xa>
    1106:\tret
    110a:\tcall   1300 <core::panicking::panic_bounds_check>
0000000000001180 <wz_a::d_lea::{closure#0}>:
    1180:\tcall   1320 <core::option::unwrap_failed>
0000000000001190 <<wz_a::Thing as core::fmt::Display>::fmt>:
    1190:\tjmp    1340 <alloc::raw_vec::capacity_overflow>
0000000000001200 <core::slice::sort::insertion_sort::<wz_a::Row, wz_a::d_generic::{closure#0}>>:
    1200:\tcall   1210 <wz_a::d_generic::{closure#0}>
    1205:\tret
0000000000001210 <wz_a::d_generic::{closure#0}>:
    1210:\tje     1300 <core::panicking::panic_bounds_check>
    1216:\tret
0000000000001220 <wz_a::reserve>:
    1220:\tcall   1360 <alloc::raw_vec::handle_error>
    1225:\tret
0000000000001230 <wz_a::grow>:
    1230:\tcall   1370 <<alloc::raw_vec::RawVec>::grow_one>
    1235:\tret
0000000000001300 <core::panicking::panic_bounds_check>:
    1300:\tcall   1400 <core::panicking::panic_fmt>
0000000000001320 <core::option::unwrap_failed>:
    1320:\tcall   1400 <core::panicking::panic_fmt>
0000000000001340 <alloc::raw_vec::capacity_overflow>:
    1340:\tcall   1400 <core::panicking::panic_fmt>
0000000000001360 <alloc::raw_vec::handle_error>:
    1360:\tje     1340 <alloc::raw_vec::capacity_overflow>
    1366:\tjmp    1380 <alloc::alloc::handle_alloc_error>
0000000000001370 <<alloc::raw_vec::RawVec>::grow_one>:
    1370:\tjmp    1380 <alloc::alloc::handle_alloc_error>
0000000000001380 <alloc::alloc::handle_alloc_error>:
    1380:\tcall   1390 <__rustc::__rust_alloc_error_handler>
0000000000001390 <__rustc::__rust_alloc_error_handler>:
    1390:\tcall   *%rax
0000000000001400 <core::panicking::panic_fmt>:
    1400:\tcall   *%rax
0000000000001450 <core::panicking::panic_in_cleanup>:
    1450:\tcall   1400 <core::panicking::panic_fmt>
0000000000001500 <_Unwind_Resume@plt>:
    1500:\tjmp    *0x1b00(%rip)        # 3020 <_DYNAMIC+0x20>
"""
_SYNTH_SECTIONS = """
Sections:
Idx Name          Size      VMA               LMA               File off  Algn  Flags
  0 .plt          00000100  0000000000000f00  0000000000000f00  00000f00  2**4  CONTENTS, ALLOC, LOAD, READONLY, CODE
  1 .text         00000700  0000000000001000  0000000000001000  00001000  2**4  CONTENTS, ALLOC, LOAD, READONLY, CODE
  2 .data.rel.ro  00000100  0000000000002000  0000000000002000  00002000  2**3  CONTENTS, ALLOC, LOAD, DATA
  3 .got          00000100  0000000000003000  0000000000003000  00003000  2**3  CONTENTS, ALLOC, LOAD, DATA
  4 .debug_info   00000100  0000000000000000  0000000000000000  00004000  2**0  CONTENTS, READONLY, DEBUGGING
"""
_SYNTH_RELOCS = """
DYNAMIC RELOCATION RECORDS
OFFSET           TYPE              VALUE
0000000000002018 R_X86_64_RELATIVE  *ABS*+0x0000000000001190
0000000000003000 R_X86_64_JUMP_SLOT  memcpy@GLIBC_2.14
0000000000003008 R_X86_64_RELATIVE  *ABS*+0x0000000000001300
0000000000003010 R_X86_64_RELATIVE  *ABS*+0x0000000000001450
0000000000003018 R_X86_64_GLOB_DAT  strlen@GLIBC_2.2.5
0000000000003020 R_X86_64_JUMP_SLOT  _Unwind_Resume@GCC_3.0
"""
_SYNTH_DOORS = ["d_clean", "d_bounds", "d_got", "d_table", "d_indirect", "d_tail", "d_lea",
                "d_vtable", "d_unwind", "d_import", "d_generic", "d_alloc", "d_oom"]


def _synthetic(dis: str = _SYNTH_DIS, relocs: str = _SYNTH_RELOCS) -> tuple[Graph, Reading]:
    functions, _ = parse_disassembly(dis)
    by_name = {f.name: f.start for f in functions}
    image = Image(functions, parse_sections(_SYNTH_SECTIONS), parse_relocs(relocs, {}),
                  {d: by_name[d] for d in _SYNTH_DOORS}, [0x2000, 0x2010])
    graph = build_graph(image)
    return graph, read(graph)


_FIXTURE_PANICS = """
use std::hint::black_box;
#[no_mangle]
pub extern "C" fn np_plain(x: u32) -> u32 { black_box(x).wrapping_mul(3) }
#[no_mangle]
pub extern "C" fn np_door(i: usize) -> u32 { let v = black_box([1u32, 2, 3]); v[black_box(i)] }
#[no_mangle]
pub extern "C" fn np_callback(f: extern "C" fn(u32) -> u32, x: u32) -> u32 { f(black_box(x)) }
"""
_FIXTURE_CLEAN = """
use std::hint::black_box;
#[no_mangle]
pub extern "C" fn np_plain(x: u32) -> u32 { black_box(x).wrapping_mul(3) }
#[no_mangle]
pub extern "C" fn np_door(i: usize) -> u32 {
    let v = black_box([1u32, 2, 3]);
    v.get(black_box(i)).copied().unwrap_or(0)
}
#[no_mangle]
pub extern "C" fn np_box(x: u64) -> *mut u64 { Box::into_raw(Box::new(black_box(x))) }
"""


def _compile_fixture(work: pathlib.Path, name: str, source: str, panic: str) -> pathlib.Path:
    """A cdylib of `source`, compiled by the pinned toolchain (the compiler run from the root, where
    `rust-toolchain.toml` names it) with `panic` as its strategy."""
    src = work / f"{name}.rs"
    src.write_text(source, encoding="utf-8")
    out = work / f"lib{name}.so"
    try:
        proc = subprocess.run(["rustc", "--edition", "2021", "--crate-type", "cdylib", "--crate-name", name,
                               "-C", "opt-level=2", "-C", f"panic={panic}", "-o", str(out), str(src)],
                              cwd=ROOT, capture_output=True, text=True)
    except FileNotFoundError as e:
        raise Unreadable("rustc is not on this host") from e
    if proc.returncode != 0:
        raise Unreadable(f"rustc failed on the fixture {name}: {proc.stderr.strip()[-400:]}")
    return out


def cmd_selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool) -> None:
        print(f"  {'ok  ' if ok else 'FAIL'} {what}")
        if not ok:
            failures.append(what)

    # Names.
    expect("a legacy hash, an LTO suffix and a PLT mark are taken off",
           clean("core::panicking::panic_fmt::h0123456789abcdef") == "core::panicking::panic_fmt"
           and clean("wz_a::f.llvm.1234") == "wz_a::f" and clean("_Unwind_Resume@plt") == "_Unwind_Resume")
    expect("every core::panicking function is an entry, and the two continuations are not",
           is_entry("core::panicking::panic_bounds_check") and is_entry("core::panicking::panic_fmt")
           and not is_entry("core::panicking::panic_cannot_unwind")
           and not is_entry("core::panicking::panic_in_cleanup"))
    expect("std's panic starts are panic entries, under either mangling's name",
           is_entry("std::panicking::begin_panic::<&str>") and is_entry("std::panicking::panic_with_hook")
           and is_entry("rust_begin_unwind") and is_entry("__rustc::rust_begin_unwind"))
    ends = ("alloc::alloc::handle_alloc_error", "std::alloc::rust_oom", "std::process::abort",
            "__rustc::__rust_alloc_error_handler", "__rustc::__rdl_alloc_error_handler", "__rg_oom")
    expect("the allocation-failure handlers and abort are end entries and no panic entries",
           all(is_end(x) and not is_entry(x) for x in ends))
    expect("CONTROL: a capacity overflow is a panic, and what only leads to an allocation failure no end",
           is_entry("core::panicking::panic_fmt") and not is_end("alloc::raw_vec::capacity_overflow")
           and not is_end("alloc::raw_vec::handle_error") and not is_end("std::process::abort_internal")
           and not is_entry("alloc::alloc::handle_alloc_error"))
    expect("CONTROL: a function that only mentions panicking in its generics is no entry",
           not is_entry("core::ptr::drop_glue::<std::sync::RwLockReadGuard<std::panicking::Hook>>"))
    expect("the catch side and the unwinder are continuations",
           is_continuation("std::panicking::catch_unwind::cleanup")
           and is_continuation("std::panicking::try::do_catch::<F, R>")
           and is_continuation("_Unwind_Resume") and is_continuation("__rust_panic_cleanup")
           and is_continuation("__rustc::__rust_panic_cleanup"))
    doors = frozenset({"z_open"})
    expect("a wz crate's function, a trait impl for a wz type and a door are own",
           is_own("wz_a::b::c", doors) and is_own("<wz_a::T as core::fmt::Display>::fmt", doors)
           and is_own("<&mut wz_a::T as core::fmt::Debug>::fmt", doors) and is_own("z_open", doors))
    expect("CONTROL: a std function generic over a wz type is foreign, so is a C name no door has",
           not is_own("core::ptr::drop_in_place::<wz_a::T>", doors)
           and not is_own("<core::option::Option<wz_a::T> as core::fmt::Debug>::fmt", doors)
           and not is_own("memcpy", doors))

    # The graph on the synthetic library.
    graph, reading = _synthetic()
    by_name = {v: k for k, v in graph.names.items()}
    n = by_name.get
    expect("an own helper's bounds check makes its door reach a panic",
           "d_bounds" in reading.reaching)
    expect("a call through a GOT slot is the call its relocation names",
           "d_got" in reading.reaching and (n("core::panicking::panic_bounds_check"), "call")
           in graph.edges.get(n("d_got"), set()))
    expect("CONTROL: a door that calls nothing reaches nothing", "d_clean" not in reading.reaching
           and "d_clean" not in reading.indirect_only)
    expect("a position-independent jump table is no call", "d_table" not in reading.reaching
           and "d_table" not in reading.indirect_only and n("d_table") not in graph.unresolved)
    expect("a call through a register is unresolved and its door counted apart",
           "d_indirect" in reading.indirect_only and "d_indirect" not in reading.reaching)
    expect("an indirect jump that is no table is an unresolved call", "d_tail" in reading.indirect_only)
    expect("a closure whose address is taken is reached",
           "d_lea" in reading.reaching
           and (n("wz_a::d_lea::{closure#0}"), "addr") in graph.edges.get(n("d_lea"), set()))
    expect("a vtable's method is reached through the data region that holds it",
           "d_vtable" in reading.reaching)
    expect("a landing pad to the continuations reaches no panic",
           "d_unwind" not in reading.reaching and "d_unwind" not in reading.indirect_only)
    expect("a call out of the library through a GOT slot or a PLT entry is no edge and no unresolved call",
           "d_import" not in reading.reaching and "d_import" not in reading.indirect_only
           and graph.imports.get(n("d_import")) == {"strlen", "memcpy"})
    expect("a foreign generic that calls back an own closure: the site is the closure's",
           "d_generic" in reading.reaching
           and any(graph.names[s.own] == "wz_a::d_generic::{closure#0}" for s in reading.sites)
           and not any(graph.names[s.own] == "d_generic" for s in reading.sites))
    site_pairs = sorted((graph.names[s.own], graph.names[s.callee], s.kind) for s in reading.sites)
    expect(f"the sites are where own code hands control to a foreign panic: {site_pairs}",
           site_pairs == sorted([
               ("<wz_a::Thing as core::fmt::Display>::fmt", "alloc::raw_vec::capacity_overflow", "call"),
               ("d_got", "core::panicking::panic_bounds_check", "call"),
               ("wz_a::d_generic::{closure#0}", "core::panicking::panic_bounds_check", "call"),
               ("wz_a::d_lea::{closure#0}", "core::option::unwrap_failed", "call"),
               ("wz_a::pick", "core::panicking::panic_bounds_check", "call"),
               ("wz_a::reserve", "alloc::raw_vec::handle_error", "call"),
           ]))
    end_pairs = sorted((graph.names[s.own], graph.names[s.callee], [graph.names[c] for c in s.chain])
                       for s in reading.end_sites)
    expect(f"the end sites are where own code hands control to a foreign allocation failure: {end_pairs}",
           end_pairs == [
               ("wz_a::grow", "<alloc::raw_vec::RawVec>::grow_one",
                ["<alloc::raw_vec::RawVec>::grow_one", "alloc::alloc::handle_alloc_error"]),
               ("wz_a::reserve", "alloc::raw_vec::handle_error",
                ["alloc::raw_vec::handle_error", "alloc::alloc::handle_alloc_error"]),
           ])
    expect("a door whose helper both panics and fails an allocation reaches a panic and an end",
           "d_alloc" in reading.reaching and "d_alloc" in reading.ending)
    expect("a door that only fails an allocation reaches an end and no panic",
           reading.ending == ["d_alloc", "d_oom"] and "d_oom" not in reading.reaching
           and "d_oom" not in reading.indirect_only)
    expect("the end entries' own indirect call is not read: a path ends at the first entry",
           n("__rustc::__rust_alloc_error_handler") not in graph.unresolved
           and n("alloc::alloc::handle_alloc_error") not in graph.edges)
    path, site = reading.end_paths.get("d_oom", ([], None))
    expect("an ending door's path ends at its nearest end site holder",
           [graph.names[p] for p in path] == ["d_oom", "wz_a::grow"] and site is not None)
    chain = next((s.chain for s in reading.sites if graph.names[s.own] == "wz_a::pick"), [])
    expect("a site's chain runs through foreign functions to the entry",
           [graph.names[c] for c in chain] == ["core::panicking::panic_bounds_check"])
    path, site = reading.paths.get("d_bounds", ([], None))
    expect("a door's path ends at its nearest site holder",
           [graph.names[p] for p in path] == ["d_bounds", "wz_a::pick"] and site is not None
           and graph.names[site.own] == "wz_a::pick")
    expect("the reading counts doors, reaching, indirect-only, sites, ending and end sites",
           reading.exports == len(_SYNTH_DOORS)
           and reading.row() == {"reaching": 6, "indirect_only": 2, "sites": 6, "ending": 2, "end_sites": 2})
    expect("the entry's own indirect call is not read: a path ends at the entry",
           n("core::panicking::panic_fmt") not in graph.unresolved)
    cut = _SYNTH_DIS.replace("    110a:\tcall   1300 <core::panicking::panic_bounds_check>\n", "")
    _, without = _synthetic(cut)
    expect("CONTROL: the helper's panic taken out, its door reaches nothing",
           "d_bounds" not in without.reaching and "d_bounds" not in without.indirect_only)

    # The table and the rule.
    row = {"reaching": 3, "indirect_only": 2, "sites": 4, "ending": 1, "end_sites": 1}
    expect("a reading at its row holds", grade("c", dict(row), row) == ([], []))
    found, _ = grade("c", {**row, "end_sites": 2}, row)
    expect("an end count above its row fails as a panic count does",
           len(found) == 1 and "end_sites 2" in found[0])
    found, _ = grade("c", {**row, "sites": 5}, row)
    expect("a reading above its row in any count fails", len(found) == 1 and "sites 5" in found[0])
    _, notes = grade("c", {**row, "reaching": 1}, row)
    expect("a reading under its row prints the tighter row", any("lower the row to 1" in x for x in notes))
    found, _ = grade("c", row, None)
    expect("an unfilled row fails with the row this run reads",
           len(found) == 1 and "unfilled" in found[0] and '"sites": 4' in found[0])
    found, _ = grade("c", {**row, "sites": 5}, {**row, "ending": None})
    expect("a null count is unfilled, and the counts beside it still hold",
           len(found) == 2 and any("unfilled in ending" in f and '"ending": 1' in f for f in found)
           and any("sites 5" in f for f in found))
    good = {"about": "x", "schema": SCHEMA, "cases": {"a": row, "b": None, "c": {**row, "ending": None}}}
    expect("a well-formed table has no finding", table_findings(good, ["a", "b", "c"]) == [])
    expect("a case the size gate does not have is refused",
           any("no size case" in f for f in table_findings(good, ["a", "b"])))
    expect("a row that is not the five counts is refused, and so is a count that is no number",
           any("row is not" in f for f in table_findings({**good, "cases": {"a": {"reaching": 1}}}, ["a"]))
           and any("row is not" in f
                   for f in table_findings({**good, "cases": {"a": {**row, "sites": "4"}}}, ["a"])))
    committed = table_findings(json.loads(TABLE.read_text(encoding="utf-8")), _size_case_ids())
    expect("a part that names no shard of the lane is a usage error",
           main(["no_panic_gate.py", "--check", "--part", "shard-2-of-2"]) == 2)
    expect("a shard out of range is a usage error",
           main(["no_panic_gate.py", "--check", "--shards", "2", "--shard", "2"]) == 2)
    expect(f"the committed table holds to its own rules: {committed}", committed == [])

    # The whole reader on two libraries the pinned toolchain compiles.
    try:
        with tempfile.TemporaryDirectory(prefix="no-panic-") as tmp:
            work = pathlib.Path(tmp)
            planted_graph = build_graph(read_image(_compile_fixture(work, "planted", _FIXTURE_PANICS, "unwind")))
            planted = read(planted_graph)
            clean_lib = read(build_graph(read_image(_compile_fixture(work, "clean", _FIXTURE_CLEAN, "unwind"))))
            aborting = read(build_graph(read_image(_compile_fixture(work, "aborting", _FIXTURE_PANICS, "abort"))))
    except Unreadable as e:
        expect(f"the fixtures compile and read: {e}", False)
    else:
        expect(f"a planted bounds panic is found, unwinding: {planted.row()} {planted.reaching}",
               planted.reaching == ["np_door"] and planted.indirect_only == ["np_callback"])
        expect(f"... and aborting: {aborting.row()} {aborting.reaching}",
               aborting.reaching == ["np_door"] and aborting.indirect_only == ["np_callback"])
        named = sorted((planted_graph.names[s.own], planted_graph.names[s.callee]) for s in planted.sites)
        expect(f"the planted panic's site is the door handing control to the bounds check: {named}",
               named == [("np_door", "core::panicking::panic_bounds_check")])
        expect(f"CONTROL: the panic taken out, no door reaches one: {clean_lib.row()}",
               clean_lib.exports == 3 and clean_lib.reaching == [] and clean_lib.indirect_only == []
               and clean_lib.sites == [])
        expect(f"a door that allocates reaches the allocation-failure handler, an end: {clean_lib.ending}",
               clean_lib.ending == ["np_box"] and len(clean_lib.end_sites) == 1)
    print(f"no-panic selftest: {'FAIL' if failures else 'OK'}")
    return 1 if failures else 0


def _size_case_ids() -> list[str]:
    import capability_cost_gate as cost  # noqa: PLC0415 -- the size cases the table names

    return [c.id for c in cost.CASES]


def main(argv: list[str]) -> int:
    modes = ("--check", "--measure", "--image", "--selftest")
    if len(argv) < 2 or argv[1] not in modes or (argv[1] == "--selftest" and len(argv) != 2):
        print(__doc__, file=sys.stderr)
        return 2
    if argv[1] == "--selftest":
        return cmd_selftest()
    if argv[1] == "--image":
        if len(argv) != 3:
            print(__doc__, file=sys.stderr)
            return 2
        return cmd_image(argv[2])
    parser = argparse.ArgumentParser(prog=f"no_panic_gate.py {argv[1]}", add_help=False)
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
            print("  no-panic: give a part or --shards N --shard K, not both", file=sys.stderr)
            return 2
        import capability_cost_gate as cost  # noqa: PLC0415 -- the shard a part names

        try:
            shard = cost.part_shard(args.part)
        except ValueError as e:
            print(f"  no-panic: {e}", file=sys.stderr)
            return 2
    elif args.shards is not None or args.shard is not None:
        if args.shards is None or args.shard is None or not 0 <= args.shard < args.shards:
            print("  no-panic: give --shards N and --shard K with 0 <= K < N", file=sys.stderr)
            return 2
        shard = (args.shards, args.shard)
    sys.stdout.reconfigure(line_buffering=True)
    return cmd_run(argv[1][2:], shard, args.ids)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
