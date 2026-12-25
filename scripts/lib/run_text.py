#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R<landing> (no register item) -- the code a traced run of a C library executes, laid out together by
the library's link (docs/size/win-budget/rss.md section 5.4, docs/design/rss-parity.md section 7).

    run_text.py trace OUT PROGRAM ARG...
    run_text.py make LIBRARY SCRIPT TRACE...
    run_text.py check LIBRARY SCRIPT
    run_text.py order SCRIPT LISTING OUT [--underscored]
    run_text.py same FIRST SECOND
    run_text.py key LIBRARY WORD...
    run_text.py --selftest

A read fault on a library's text maps the whole fault-around window, so functions a process runs, spread
over the text, hold it resident nearly whole; laid out together they hold their own bytes. A LIST names
them: a GNU ld script (`run_text_body`), one line a function, which the link of a GNU/Linux library takes
as it is and from which the order file of a Windows one is made.

`trace` runs PROGRAM in this process's place under callgrind, its profile written to OUT and the
process's pid. `make` writes into SCRIPT the list of the functions of LIBRARY that the profiles say ran
(`-` prints the figures alone; a SCRIPT that does not exist is made, one that does keeps its head).
`check` says whether SCRIPT still lays LIBRARY out. `order` writes to
OUT lld-link's order file (`/ORDER:@OUT`) of the functions SCRIPT lists, by the names LISTING holds: a map
of the library's first link (`/lldmap` with `/demangle:no`), or a list of names. A 32-bit x86 link writes
each name behind one underscore and reads an order file without it, which `--underscored` says.
`same` says whether SECOND, a library linked again by a list, holds the functions of FIRST, the link it was made
from, at their sizes: the second link moves where code lies and never what it is. `key` prints the key a list made
from a trace of LIBRARY is kept by, the WORDs saying what the trace ran (`plan_key`).

The list is of one set of features: a library with others runs other functions, so a repository that
builds a library of its own makes its own list, from its own programs' run of it
(`capi_library_build.release_command`, which links a library by a list).
"""

from __future__ import annotations

import contextlib
import fnmatch
import hashlib
import io
import json
import os
import pathlib
import re
import struct
import subprocess
import sys
import tempfile
from collections.abc import Callable
from dataclasses import dataclass

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import elf_facts  # noqa: E402  (a library's sections)

ROOT = pathlib.Path(__file__).resolve().parents[2]


class Refused(Exception):
    """An input that cannot be read, or a file of the wrong shape."""


ELF_PT_LOAD = 1
ELF_PF_X = 1
ELF_PHDR = struct.Struct("<IIQQQQQQ")


def exec_segment(data: bytes) -> tuple[int, int]:
    """The address and memory size of the one executable loaded segment of a 64-bit little-endian ELF file,
    which the probe's page map of the library's executable mapping covers from its first page. Another file,
    or one with no or several such segments, is refused (Refused)."""
    if len(data) < 64 or data[:4] != b"\x7fELF" or data[4] != 2 or data[5] != 1:
        raise Refused("not a 64-bit little-endian ELF file")
    (phoff,) = struct.unpack_from("<Q", data, 0x20)
    phentsize, phnum = struct.unpack_from("<HH", data, 0x36)
    if phentsize < ELF_PHDR.size or phoff + phnum * phentsize > len(data):
        raise Refused("its program headers do not fit the file")
    found = []
    for index in range(phnum):
        p_type, p_flags, _, p_vaddr, _, _, p_memsz, _ = ELF_PHDR.unpack_from(data, phoff + index * phentsize)
        if p_type == ELF_PT_LOAD and p_flags & ELF_PF_X:
            found.append((p_vaddr, p_memsz))
    if len(found) != 1:
        raise Refused(f"it has {len(found)} executable loaded segments, and a page map covers one")
    return found[0]


def text_symbols(listing: str) -> list[tuple[int, int, str]]:
    """The text symbols that have a size in `nm --defined-only -S -C` output, as (address, size, name); a
    demangled name may hold spaces, so it is the rest of its line."""
    out = []
    for line in listing.splitlines():
        words = line.split(maxsplit=3)
        if len(words) == 4 and words[2] in ("t", "T"):
            with contextlib.suppress(ValueError):
                out.append((int(words[0], 16), int(words[1], 16), words[3]))
    return out


#: What a run with --trace-text starts each probe under: callgrind counts every function a process executes, a
#: path run once (the open, the handshake) as surely as the loop, where a sampling profile misses what runs
#: rarely; the names stay mangled, as the library's sections are named. Valgrind runs one thread at a time, under a
#: lock of its own; its default lock goes back to whichever thread takes it first, in practice the one that just let
#: it go, so a ping that spins on its answer kept it while the read task that held the answer waited past every round
#: trip's timeout, and the trace ran the round trips' code once in a second. Its fair lock hands it to the threads in
#: the order they asked for it, so a thread that waits for it runs at the spinner's next system call.
TEXT_TRACE_TOOL = ("valgrind", "-q", "--tool=callgrind", "--fair-sched=yes", "--demangle=no")
#: The window a read fault on a file mapping maps around it from the page cache (the kernel's
#: `fault_around_bytes`, 65536 unless an administrator changed it): the unit in which a library's text becomes
#: resident.
FAULT_AROUND_BYTES = 65536
#: The hash a legacy-mangled Rust name's path ends in, which changes with the build while the path does not; a
#: suffix the compiler gives a copy of the function (`.llvm.<n>`) may follow it.
RUST_NAME_HASH = re.compile(r"17h[0-9a-f]{16}E(?=\.|$)")
#: What the hash is matched by in a section pattern: any sixteen characters.
RUST_HASH_PATTERN = "17h" + "?" * 16 + "E"
#: A v0-mangled Rust name (RFC 2603, the compiler's default mangling): `_R`, an optional encoding version, the path,
#: an optional instantiating crate and an optional suffix of the compiler's (`.llvm.<n>`). Unlike a legacy name, it
#: spells out what the build chose beside the function's path (`V0Stem`): each crate's disambiguator (`Cs<base-62>_`,
#: a hash of cargo's metadata of that crate, which moves with a dependency, a feature or the compiler), an impl's
#: disambiguator (its place among the module's impls), every generic argument (the whole instantiation: the engine's
#: type stack, which every function of the engine carries and a change to any of its types renames), the crate that
#: instantiated a generic (whichever crate the compiler shared the copy from) and each back-reference (an offset into
#: the name). Matched by any characters, they leave the path a legacy name keeps before its hash, so a line holds
#: while the function's path does, every instantiation of it matched by one line.
V0_PREFIX = "_R"
#: A base-62 number of the v0 grammar, its terminator included; an empty one (`_`) is zero.
V0_BASE62 = re.compile(r"[0-9A-Za-z]*_")
#: A decimal number of the v0 grammar: an identifier's length, the encoding version.
V0_DECIMAL = re.compile(r"0|[1-9][0-9]*")
#: The data of a constant of a basic type: an optional sign, its hexadecimal digits, the terminator.
V0_CONST_DATA = re.compile(r"n?[0-9a-f]*_")
#: What a part of the build is written as in a section pattern: any characters up to the part's terminator.
V0_ANY = "*_"
#: What a list of generic arguments is written as: any characters up to the list's terminator.
V0_ANY_ARGS = "*E"
#: What an instantiating crate is written as: any characters to the end of the name.
V0_ANY_CRATE = "*"
#: What an impl's disambiguator is written as, present or not: it counts the impls of the same path before it in the
#: build, and the first has none, so one impl is `M` in one build and `Ms0_` in the next.
V0_ANY_IMPL = "*"
#: The characters a GNU ld input section pattern takes unquoted that a Rust name of either mangling or a C name
#: holds; a function of a name with any other is left in the linker's own order.
SECTION_NAME = re.compile(r"[A-Za-z0-9_.$]+")
#: The output section the script lays the run's code in, ahead of `.text` in the same executable segment.
RUN_TEXT_SECTION = ".text.run"
#: The output section the script lays the code every process runs at the library's load in, ahead of the run's
#: code: the C runtime's constructor and what it calls (`frame_dummy`, `register_tm_clones`, in crtbegin's
#: `.text`), which the linker's own order puts in `.text` past the run, so every process held a window past the
#: run for a few hundred bytes. Its own section, written whatever the list, so RUN_TEXT_SECTION is the list's alone
#: and a list that placed nothing still leaves none.
LOAD_TEXT_SECTION = ".text.load"
#: What the load section takes: crtbegin's code, by its file as the linkers' own scripts name it for its
#: constructors (GCC's `crtbeginS.o`, compiler-rt's `clang_rt.crtbegin.o`).
LOAD_TEXT_INPUT = "*crtbegin*.o(.text)"
#: The head of a list made where there was none.
NEW_HEAD = ("/* The functions a traced run of the library executed, laid out together by its link. Written by wz's\n"
            " * scripts/lib/run_text.py make. */\n")
#: Where the script's statement starts: the first line that is the word alone.
RUN_TEXT_START = re.compile(r"^SECTIONS\n", re.MULTILINE)
#: How the statement lists one function: the patterns of its sections inside `*( )`.
RUN_TEXT_LINE = re.compile(r"    \*\((.+)\)")
#: A traced probe's profile as `traced_command` names it: its cell's tag (`Matrix.cell`: repetition, arm,
#: transport, batching, workload, size, and a paced throughput run's rate), its role and its pid.
TRACE_NAME = re.compile(r"r\d+-[^-.]+-(?P<transport>[^-.]+)-[bn]-[^-.]+-\d+(?:-paced\d+)?\.(?P<role>[a-z]+)\.\d+")


def traced_command(program: list[str], out: pathlib.Path) -> list[str]:
    """`program` started under callgrind (TEXT_TRACE_TOOL), its profile written to `out` and the process's pid, so
    a cell run again writes a profile of its own."""
    return [*TEXT_TRACE_TOOL, f"--callgrind-out-file={out}.%p", *program]


def traced_functions(text: str, library: str) -> set[str]:
    """The functions of the object whose file name is `library` that a callgrind profile says ran: each `fn=` under
    an `ob=` of it, and each `cfn=` whose `cob=` is it, or that has no `cob=` and is called from it. Callgrind
    names a string once with its id, `(3) name`, and by `(3)` alone after, objects and functions each in a table
    of their own; a name it marks with a recursion depth (`'2`) is the function's."""
    objects: dict[str, str] = {}
    functions: dict[str, str] = {}

    def named(table: dict[str, str], value: str) -> str:
        found = re.fullmatch(r"\((\d+)\)(?: (.*))?", value.strip())
        if found is None:
            return value.strip()
        if found.group(2) is not None:
            table[found.group(1)] = found.group(2).strip()
        return table.get(found.group(1), "")

    out: set[str] = set()
    ob = ""
    cob: str | None = None
    for line in text.splitlines():
        key, eq, value = line.partition("=")
        if not eq:
            continue
        if key == "ob":
            ob = named(objects, value)
        elif key == "cob":
            cob = named(objects, value)
        elif key in ("fn", "cfn"):
            name = re.sub(r"'\d+$", "", named(functions, value))
            where = ob if key == "fn" or cob is None else cob
            if key == "cfn":
                cob = None
            if name and pathlib.PurePath(where).name == library:
                out.add(name)
    return out


class V0Stem:
    """A v0-mangled name read once by the grammar of RFC 2603 and written back with the build's parts of it (V0_PREFIX)
    matched by any characters: a crate's disambiguator and each back-reference as V0_ANY, an impl's disambiguator,
    written or not, as V0_ANY_IMPL, each list of generic arguments as V0_ANY_ARGS and the instantiating crate as
    V0_ANY_CRATE; every other part as it is. The
    grammar is read, not searched for: an identifier may hold the letters a disambiguator or a back-reference starts
    with (`16BoxedLinkDriver`). A name the grammar does not take (a constant of a structured type, a pattern type)
    raises ValueError."""

    def __init__(self, name: str):
        self.name = name
        self.at = 0
        self.out: list[str] = []

    def peek(self) -> str:
        return self.name[self.at:self.at + 1]

    def eat(self, chars: str) -> bool:
        """Copies the next character when it is one of `chars`, and says whether it was."""
        found = self.peek()
        if not found or found not in chars:
            return False
        self.out.append(found)
        self.at += 1
        return True

    def need(self, chars: str) -> None:
        if not self.eat(chars):
            raise ValueError(f"expected one of {chars!r} at {self.at} of {self.name}")

    def matched(self, pattern: re.Pattern, kept: bool) -> str:
        """Reads `pattern` at the cursor, copied when `kept` and written as V0_ANY when not."""
        found = pattern.match(self.name, self.at)
        if found is None:
            raise ValueError(f"no {pattern.pattern} at {self.at} of {self.name}")
        self.out.append(found.group() if kept else V0_ANY)
        self.at = found.end()
        return found.group()

    def until_end(self, read: Callable[[], None]) -> None:
        """Reads with `read` up to and including the list's terminator `E`."""
        while not self.eat("E"):
            if not self.peek():
                raise ValueError(f"{self.name} ends inside a list")
            read()

    def undisambiguated(self) -> None:
        self.eat("u")
        length = int(self.matched(V0_DECIMAL, True))
        self.eat("_")
        if self.at + length > len(self.name):
            raise ValueError(f"an identifier of {self.name} runs past its end")
        self.out.append(self.name[self.at:self.at + length])
        self.at += length

    def identifier(self, crate: bool = False) -> None:
        """An identifier, its disambiguator kept unless it is a crate's (`crate`)."""
        if self.eat("s"):
            self.matched(V0_BASE62, not crate)
        self.undisambiguated()

    def backref(self) -> None:
        self.need("B")
        self.matched(V0_BASE62, False)

    def lifetime(self) -> None:
        self.need("L")
        self.matched(V0_BASE62, True)

    def path(self) -> None:
        kind = self.peek()
        if kind == "B":
            self.backref()
            return
        self.need("CMXYNI")
        if kind == "C":
            self.identifier(crate=True)
        elif kind in "MX":
            if self.peek() == "s":
                found = V0_BASE62.match(self.name, self.at + 1)
                if found is None:
                    raise ValueError(f"no impl disambiguator at {self.at} of {self.name}")
                self.at = found.end()
            self.out.append(V0_ANY_IMPL)
            self.path()
            self.type()
            if kind == "X":
                self.path()
        elif kind == "Y":
            self.type()
            self.path()
        elif kind == "N":
            if not self.peek().isalpha():
                raise ValueError(f"no namespace at {self.at} of {self.name}")
            self.eat(self.peek())
            self.path()
            self.identifier()
        else:
            self.path()
            written = len(self.out)
            self.until_end(self.generic_arg)
            del self.out[written:]
            self.out.append(V0_ANY_ARGS)

    def generic_arg(self) -> None:
        if self.peek() == "L":
            self.lifetime()
        elif self.eat("K"):
            self.const()
        else:
            self.type()

    def const(self) -> None:
        kind = self.peek()
        if kind == "B":
            self.backref()
        elif not self.eat("p"):
            if not ("a" <= kind <= "z"):
                raise ValueError(f"a constant of a structured type at {self.at} of {self.name}")
            self.eat(kind)
            self.matched(V0_CONST_DATA, True)

    def type(self) -> None:
        kind = self.peek()
        if "a" <= kind <= "z":
            self.eat(kind)
        elif kind == "B":
            self.backref()
        elif kind in ("A", "S", "T", "R", "Q", "P", "O", "F", "D"):
            self.eat(kind)
            if kind == "A":
                self.type()
                self.const()
            elif kind == "T":
                self.until_end(self.type)
            elif kind == "F":
                self.fn_sig()
            elif kind == "D":
                if self.eat("G"):
                    self.matched(V0_BASE62, True)
                self.until_end(self.dyn_trait)
                self.lifetime()
            else:
                if kind in "RQ" and self.peek() == "L":
                    self.lifetime()
                self.type()
        else:
            self.path()

    def fn_sig(self) -> None:
        if self.eat("G"):
            self.matched(V0_BASE62, True)
        self.eat("U")
        if self.eat("K") and not self.eat("C"):
            self.undisambiguated()
        self.until_end(self.type)
        self.type()

    def dyn_trait(self) -> None:
        self.path()
        while self.eat("p"):
            self.undisambiguated()
            self.type()

    def stem(self) -> str:
        if not self.name.startswith(V0_PREFIX):
            raise ValueError(f"{self.name} is not v0-mangled")
        self.out.append(V0_PREFIX)
        self.at = len(V0_PREFIX)
        if self.peek().isdigit():
            self.matched(V0_DECIMAL, True)
        self.path()
        if self.peek() and self.peek() not in ".$":
            written = len(self.out)
            self.path()
            del self.out[written:]
            self.out.append(V0_ANY_CRATE)
        if self.peek() and self.peek() not in ".$":
            raise ValueError(f"{self.name} goes on past its path at {self.at}")
        self.out.append(self.name[self.at:])
        return "".join(self.out)


def v0_stem(name: str) -> str | None:
    """`name`, a v0-mangled Rust name, with the parts of it that are the build's matched by any characters
    (`V0Stem`); None for a name the grammar does not take, which is then placed by itself as it is."""
    try:
        return V0Stem(name).stem()
    except (ValueError, RecursionError):
        return None


def section_patterns(name: str) -> str | None:
    """The GNU ld input section patterns that match the function `name` where the compiler put it: its own section
    (`.text.<name>`, one a function) and the one of a function the compiler judged cold (`.text.unlikely.<name>`),
    the parts of a Rust name that are the build's matched by any (a legacy name's hash, RUST_HASH_PATTERN; a v0
    name's crate disambiguators and back-references, `v0_stem`), so the pattern holds across builds while the
    function's path does; None for a name a pattern does not take unquoted."""
    if not SECTION_NAME.fullmatch(name):
        return None
    stem = (v0_stem(name) if name.startswith(V0_PREFIX) else None) or RUST_NAME_HASH.sub(RUST_HASH_PATTERN, name)
    return f".text.{stem} .text.unlikely.{stem}"


def run_text_body(patterns: list[str]) -> str:
    """The script's SECTIONS statement: the code run at the library's load (LOAD_TEXT_SECTION), then one output
    section, RUN_TEXT_SECTION, of the functions `patterns` name (a line each, in the order given), both inserted
    before `.text`, so the run's code lies together right after the executable segment's head and every function no
    line names keeps the linker's own order. With no line the run's section is empty, and the linker writes none."""
    lines = "".join(f"    *({pattern})\n" for pattern in patterns)
    return (f"SECTIONS\n{{\n  {LOAD_TEXT_SECTION} :\n  {{\n    {LOAD_TEXT_INPUT}\n  }}\n"
            f"  {RUN_TEXT_SECTION} :\n  {{\n{lines}  }}\n}}\nINSERT BEFORE .text;\n")


def run_text_parts(script: str) -> tuple[str, list[str]]:
    """A run-text script's head (everything before its SECTIONS statement) and the patterns its statement lists; a
    script with no statement, or with one `run_text_body` does not write, is refused (Refused)."""
    found = RUN_TEXT_START.search(script)
    if found is None:
        raise Refused("it holds no SECTIONS statement at the start of a line")
    head, body = script[:found.start()], script[found.start():]
    patterns = [m.group(1) for line in body.splitlines() if (m := RUN_TEXT_LINE.fullmatch(line))]
    if run_text_body(patterns) != body:
        raise Refused("its SECTIONS statement is not one `run-text` writes")
    return head, patterns


def trace_group(path: pathlib.Path) -> str:
    """The group a traced profile is counted in for the list's order: its transport and its role (`<transport>
    <role>`), the processes that run the same code whatever the cell's arm, batching, workload size, repetition or
    pacing; a profile of another name is a group of its own, by its name without its pid."""
    found = TRACE_NAME.fullmatch(path.name)
    if found is not None:
        return f"{found['transport']} {found['role']}"
    return re.sub(r"\.\d+$", "", path.name)


def run_text_order(groups: dict[str, set[str]], line_bytes: dict[str, int]) -> list[str]:
    """The lines of `groups` (each group's lines, of `line_bytes` each) in the order the script lays them out: the
    lines every group ran first, then group after group, the one whose lines not yet laid out are the fewest bytes
    first (ties by the group's name), each group's own lines by name. A process holds the fault-around windows of
    the run's head and of every function it ran, so a group holds about the windows from the head to its last
    line: the shared code at the head, and the groups by the fewest bytes each adds, keep the sum of those spans
    least (the shortest-processing-time rule); a list sorted by name alone spreads every group over the whole
    run. A group with no line is no group."""
    held = [lines for lines in groups.values() if lines]
    if not held:
        return []
    shared = set.intersection(*held)
    order = sorted(shared)
    laid = set(shared)
    left = {group: lines for group, lines in groups.items() if lines}
    while left:
        group = min(left, key=lambda g: (sum(line_bytes[line] for line in left[g] - laid), g))
        own = sorted(left.pop(group) - laid)
        order += own
        laid.update(own)
    return order


def merged_names(symbols: list[tuple[int, int, str]]) -> dict[str, list[str]]:
    """Each text symbol of `symbols` (`text_symbols`) that starts where another does, with every name that starts
    there, itself among them, sorted. The compiler merges functions of identical code (LLVM's MergeFunctions: the
    C doors that hand back their argument) into one body that the others are aliases of; the body lies in the
    section of whichever of them it kept, which no symbol says, and a profile names whichever it likes, so a line
    is written for each of them (`placed_lines`)."""
    at: dict[int, list[str]] = {}
    for address, _, name in symbols:
        at.setdefault(address, []).append(name)
    return {name: sorted(names) for names in at.values() if len(names) > 1 for name in names}


def placed_lines(name: str, merged: dict[str, list[str]]) -> list[str]:
    """The lines that place the function `name`: its own patterns, and those of each function the compiler merged
    with it (`merged_names`), one of which is the section its code lies in; none for a name no pattern takes."""
    return [line for alias in merged.get(name, [name]) if (line := section_patterns(alias)) is not None]


def run_text_plan(traced: dict[str, set[str]], sizes: dict[str, int],
                  merged: dict[str, list[str]] | None = None) -> tuple[list[str], list[str], list[str]]:
    """Of the names each group of profiles ran (`traced`, by `trace_group`), the functions the library defines a
    text symbol of (`sizes`, by name) and the ones of them a pattern places, each sorted, and the script's lines for
    those in the order `run_text_order` lays them out, a line's bytes those of every function it places; a function
    the compiler merged with others (`merged`, `merged_names`) by the lines of each of them."""
    merged = merged or {}
    ran = sorted({name for names in traced.values() for name in names if name in sizes})
    placed = [name for name in ran if section_patterns(name) is not None]
    listed = {line for name in placed for line in placed_lines(name, merged)}
    line_bytes = {line: size for line, size in line_sizes(sizes).items() if line in listed}
    groups = {group: {line for name in names for line in placed_lines(name, merged) if line in line_bytes}
              for group, names in traced.items()}
    return ran, placed, run_text_order(groups, line_bytes)


def line_sizes(sizes: dict[str, int]) -> dict[str, int]:
    """The bytes a line would place of the library whose text symbols are `sizes` (by name): those of every
    function its patterns match, each instantiation of a generic one among them."""
    out: dict[str, int] = {}
    for name, size in sizes.items():
        if (pattern := section_patterns(name)) is not None:
            out[pattern] = out.get(pattern, 0) + size
    return out


def group_spans(traced: dict[str, set[str]], sizes: dict[str, int], lines: list[str]) -> dict[str, int]:
    """For each group of `traced` a line of `lines` places code of, the bytes of the laid-out run from its head to
    the end of the group's last line, padding between functions not counted: about what of the run the group's
    processes hold."""
    line_bytes = line_sizes(sizes)
    end, ends = 0, {}
    for line in lines:
        end += line_bytes.get(line, 0)
        ends[line] = end
    spans = {}
    for group, names in traced.items():
        own = [ends[line] for name in names if (line := section_patterns(name)) in ends]
        if own:
            spans[group] = max(own)
    return spans


def list_change(before: list[str], after: list[str]) -> tuple[int, int]:
    """The lines a list made again adds, and the lines it drops, against the list it replaces."""
    return len(set(after) - set(before)), len(set(before) - set(after))


def order_names(lines: list[str], sections: list[list[str]]) -> list[str]:
    """The names that place the functions the run-text list `lines` lists, for a linker that orders sections by
    the name each is defined by (lld-link's `/ORDER:@file`, rss.md section 5.4). `sections` is the names of each
    section of a link, its own first (`link_sections`): a section is placed when the patterns
    (`section_patterns`) of any of its names are a line of the list, by its own name, so a build whose hashes are
    another target's is placed by the lines a Linux trace made. In the order of the first line that lists each
    and by name within a line, each name once."""
    rank = {line: at for at, line in enumerate(lines)}
    placed: dict[str, int] = {}
    for names in sections:
        listed = [rank[pattern] for name in names
                  if (pattern := section_patterns(name)) is not None and pattern in rank]
        if listed:
            placed[names[0]] = min([*listed, *([placed[names[0]]] if names[0] in placed else [])])
    return sorted(placed, key=lambda name: (placed[name], name))


#: A name in lld-link's map (`/lldmap`): its address and no size and no alignment of its own, under the line of
#: the section that holds it.
MAP_NAME_RE = re.compile(r"\s*([0-9a-fA-F]+)\s+0+\s+0\s+(\S+)\s*")


def link_sections(text: str, underscored: bool = False) -> list[list[str]]:
    """The names a listing holds, a section's together. lld-link's map (`/lldmap` with `/demangle:no`) writes
    under each section the names that start it, its own ahead of the others: functions of one body are one
    section, the compiler making the rest of their names other names of the first (`z_bytes_move` of
    `z_bytes_loan`) and the linker folding sections alike. Any other line, a list's or `nm`'s, is a section of the
    one name its last word is; a word that is no function's name places nothing (`order_names`)."""
    sections: list[list[str]] = []
    start = None
    for line in text.splitlines():
        if not (words := line.split()):
            continue
        name = words[-1].removeprefix("_") if underscored else words[-1]
        held = MAP_NAME_RE.fullmatch(line)
        if held is not None and held[1] == start:
            sections[-1].append(name)
        else:
            sections.append([name])
        start = held[1] if held is not None else None
    return sections


#: The share of a run-text list's lines that must still name a function of the build it lays out (`run_text_held`):
#: a line that names none is a function the compiler inlined, renamed or dropped since the trace, and code that took
#: its place lies outside the run, every window it lands in held by the processes that run it; below this share the
#: list is made again from a trace of the build.
RUN_TEXT_HELD_SHARE = 0.9


def run_text_held(lines: list[str], sizes: dict[str, int]) -> tuple[list[str], int]:
    """Of a run-text list's `lines`, those that name a function of the library whose text symbols are `sizes` (by
    name), and the bytes they place. A line names a function when its patterns are the function's own
    (`section_patterns`), as `order_names` reads a Windows build: a lower bound of what the linker's wildcards
    match."""
    placed = line_sizes(sizes)
    held = [line for line in lines if line in placed]
    return held, sum(placed[line] for line in held)


#: The share of a list's lines that must name a function of the DLL whose second link it orders (`Placing`): the
#: round number under the least a plan of the DLL's own build held, 96.26 percent (docs/design/rss-parity.md section
#: 7.7). What such a plan lacks is what its host alone has, the sockets and waits of Linux the trace ran, so a list
#: that lacks more is of other code.
DLL_HELD_SHARE = 0.95
#: An output section's line of lld-link's map: its address, size and alignment, one space, and its name. The line of an
#: input section or of a name is indented past those columns.
MAP_OUTPUT_RE = re.compile(r"\s*[0-9a-fA-F]+\s+[0-9a-fA-F]+\s+\d+ (\S+)\s*")


def code_sections(text: str, underscored: bool = False) -> list[list[str]]:
    """`link_sections` of what lld-link's map `text` writes under its `.text`, its data's names left out."""
    code, lines = False, []
    for line in text.splitlines():
        if (output := MAP_OUTPUT_RE.fullmatch(line)) is not None:
            code = output[1] == ".text"
        elif code:
            lines.append(line)
    return link_sections("\n".join(lines), underscored)


def names_patterns(names: list[str]) -> set[str]:
    """The patterns (`section_patterns`) of those of `names` that have one."""
    return {pattern for name in names if (pattern := section_patterns(name)) is not None}


@dataclass(frozen=True)
class Placing:
    """What a list of functions does to a DLL's second link: the `names` that order it (`order_names`), the list's
    number of `lines`, those `absent`, which name no function of the DLL, and, where the functions of the link the list
    was traced on are known, how many functions the DLL has of its `own`: its platform's sockets and waits, which no
    trace on another host names, so they stay where the linker puts them."""

    names: tuple[str, ...]
    lines: int
    absent: tuple[str, ...]
    own: int | None

    @property
    def held(self) -> int:
        return self.lines - len(self.absent)

    def lays_out(self) -> bool:
        """Whether the list is of this DLL's build (DLL_HELD_SHARE)."""
        return bool(self.names) and self.held >= DLL_HELD_SHARE * self.lines


def placing(lines: list[str], listing: str, underscored: bool = False,
            functions: list[str] | None = None) -> Placing:
    """The `Placing` of the list `lines` on the DLL whose first link wrote the map `listing`, `functions` the patterns
    of every function of the link the list was traced on."""
    sections = link_sections(listing, underscored)
    present = names_patterns([name for names in sections for name in names])
    own = None
    if functions is not None:
        traced = set(functions)
        own = sum(1 for names in code_sections(listing, underscored)
                  if (patterns := names_patterns(names)) and not patterns & traced)
    return Placing(tuple(order_names(lines, sections)), len(lines),
                   tuple(line for line in lines if line not in present), own)


#: The form of a plan kept in a file of its own (`BuildPlan`), moved when what it states changes.
BUILD_PLAN_FORMAT = "run-text build plan 1"


@dataclass(frozen=True)
class BuildPlan:
    """The plan of one build, made on a host that traces and read on one that links: the `source` and the `build` it is
    of (the digest of the features and limits), the `crate` whose library it is, its `lines` (`run_text_plan`), and
    the patterns of every function of the link it was traced on (`functions`)."""

    source: str
    build: str
    crate: str
    lines: tuple[str, ...]
    functions: tuple[str, ...]

    def text(self) -> str:
        return json.dumps({"format": BUILD_PLAN_FORMAT, "source": self.source, "build": self.build,
                           "crate": self.crate, "lines": list(self.lines), "functions": list(self.functions)},
                          indent=1) + "\n"


def read_build_plan(text: str) -> BuildPlan:
    """The plan `BuildPlan.text` wrote as `text`; anything else, and a plan of no line, is refused (Refused)."""
    try:
        held = json.loads(text)
    except ValueError as why:
        raise Refused(f"it is no plan of a build: {why}") from None
    words = ("source", "build", "crate")
    rows = ("lines", "functions")
    if (not isinstance(held, dict) or set(held) != {"format", *words, *rows} or held["format"] != BUILD_PLAN_FORMAT
            or not all(isinstance(held[key], str) and held[key] for key in words)
            or not all(isinstance(held[key], list) and all(isinstance(row, str) for row in held[key])
                       for key in rows)):
        raise Refused(f"it is no plan of a build of the form '{BUILD_PLAN_FORMAT}'")
    if not held["lines"]:
        raise Refused("the plan lists no function")
    return BuildPlan(*(held[key] for key in words), *(tuple(held[key]) for key in rows))


def library_functions(library: pathlib.Path) -> tuple[str, ...]:
    """The patterns of every function of the ELF library `library`, sorted."""
    return tuple(sorted(names_patterns([name for _, _, name in text_symbols(nm_listing(library))])))


def run_section(data: bytes) -> tuple[int, int] | None:
    """The address and size of the code a run-text list laid out together (RUN_TEXT_SECTION) in an ELF library;
    None when its link wrote no such section (no list, or a list that placed nothing). A file whose section
    headers do not read is refused (Refused)."""
    try:
        found = [section for section in elf_facts.sections(data) if section.name == RUN_TEXT_SECTION]
    except (elf_facts.ElfError, struct.error) as why:
        raise Refused(f"its section headers do not read: {why}") from None
    return (found[0].addr, found[0].size) if found else None


def script_parts(script: pathlib.Path) -> tuple[str, list[str]]:
    """`run_text_parts` of the file `script`; the head of a list made anew, and no line, where there is none."""
    return run_text_parts(script.read_text(encoding="utf-8")) if script.exists() else (NEW_HEAD, [])


def nm_listing(library: pathlib.Path) -> str:
    """`nm --defined-only -S` output of `library`; Refused when nm reads no symbol table of it, OSError when nm
    cannot start."""
    run = subprocess.run(["nm", "--defined-only", "-S", str(library)], capture_output=True, text=True)
    if run.returncode != 0:
        raise Refused(f"nm {library} exited {run.returncode}: {run.stderr.strip()}")
    return run.stdout


def make(library: pathlib.Path, script: pathlib.Path, traces: list[pathlib.Path]) -> int:
    """`make_listed` of `library` by its nm listing."""
    return make_listed(library, script, traces, nm_listing)


def make_listed(library: pathlib.Path, script: pathlib.Path, traces: list[pathlib.Path],
                listing_of: Callable[[pathlib.Path], str]) -> int:
    """The functions of `library` the callgrind profiles `traces` say ran, and the SECTIONS statement of `script`
    (none for `-`) that lays them out together, its head kept (rss.md section 5.4): exit 0 when read, 2 when an
    input was refused, 3 when no profile names a text symbol of `library`."""
    writes = str(script) != "-"
    try:
        _, text_bytes = exec_segment(library.read_bytes())
        listing = listing_of(library)
        head, before = script_parts(script) if writes else ("", [])
        traced: dict[str, set[str]] = {}
        for trace in traces:
            traced.setdefault(trace_group(trace), set()).update(
                traced_functions(trace.read_text(encoding="utf-8", errors="replace"), library.resolve().name))
    except (OSError, ValueError, struct.error, Refused) as why:
        print(f"run-text refused: {why}", file=sys.stderr, flush=True)
        return 2
    symbols = text_symbols(listing)
    sizes = {name: size for _, size, name in symbols}
    ran, placed, lines = run_text_plan(traced, sizes, merged_names(symbols))
    every = set().union(*traced.values())
    if not ran:
        print(f"run-text NOT-MEASURED, none of {len(traces)} profile(s) names a text symbol of "
              f"{library.name} (a run with --trace-text writes them)", flush=True)
        return 3
    ran_bytes = sum(sizes[name] for name in ran)
    placed_bytes = sum(sizes[name] for name in placed)
    windows = -(-placed_bytes // FAULT_AROUND_BYTES) + 1
    print(f"run-text {library.name}: {len(ran)} function(s) ran, {ran_bytes} of the {text_bytes} "
          f"byte(s) of its executable segment; {len(placed)} placed by {len(lines)} line(s), {placed_bytes} "
          f"byte(s), which laid out together span at most {windows} window(s) of {FAULT_AROUND_BYTES} bytes; "
          f"{len(ran) - len(placed)} left in the linker's order by their name; {len(every) - len(ran)} traced "
          f"name(s) of no text symbol it defines", flush=True)
    for group, span in sorted(group_spans(traced, sizes, lines).items(), key=lambda item: (item[1], item[0])):
        print(f"run-text {group}: its code within the first {span} byte(s) of the run, "
              f"{-(-span // FAULT_AROUND_BYTES)} window(s)", flush=True)
    if writes:
        script.write_text(head + run_text_body(lines), encoding="utf-8")
        added, dropped = list_change(before, lines)
        print(f"run-text wrote {script}: {added} line(s) added and {dropped} dropped against the list "
              "it replaced", flush=True)
    return 0


def check(library: pathlib.Path, script: pathlib.Path) -> int:
    """`check_listed` of `library` by its nm listing."""
    return check_listed(library, script, nm_listing)


def check_listed(library: pathlib.Path, script: pathlib.Path, listing_of: Callable[[pathlib.Path], str]) -> int:
    """Whether the run-text list of `script` still lays out the build of `library` (`run_text_held`), with the
    size of the library's RUN_TEXT_SECTION: exit 0 when at least RUN_TEXT_HELD_SHARE of its lines name a function
    of it, 1 when fewer do (STALE: `scripts/pico-compare.sh run-text` makes it again), 2 when an input was
    refused, 3 when the list has no line, or lines name functions of the library and it holds no
    RUN_TEXT_SECTION (a form linked without the list: nothing to judge)."""
    try:
        _, lines = run_text_parts(script.read_text(encoding="utf-8"))
    except (OSError, Refused) as why:
        print(f"run-text check: refused: {why}", file=sys.stderr, flush=True)
        return 2
    if not lines:
        print(f"run-text check: NOT-MEASURED, {script} lists no function", flush=True)
        return 3
    try:
        span = run_section(library.read_bytes())
        listing = listing_of(library)
    except (OSError, Refused) as why:
        print(f"run-text check: refused: {why}", file=sys.stderr, flush=True)
        return 2
    held, held_bytes = run_text_held(lines, {name: size for _, size, name in text_symbols(listing)})
    laid = f"its {RUN_TEXT_SECTION} is {span[1]} byte(s)" if span is not None else f"it holds no {RUN_TEXT_SECTION}"
    print(f"run-text check: {library.name}: {len(held)} of the {len(lines)} line(s) of {script.name} "
          f"name a function of it, placing {held_bytes} byte(s); {laid}", flush=True)
    if span is None and held:
        print(f"run-text check: NOT-MEASURED, {library.name} was linked without the list", flush=True)
        return 3
    if len(held) < RUN_TEXT_HELD_SHARE * len(lines):
        print(f"run-text check: STALE, fewer than {RUN_TEXT_HELD_SHARE:.0%} of the list's lines name a "
              f"function of {library.name}: the list is made again (scripts/pico-compare.sh run-text)", flush=True)
        return 1
    return 0


def symbol_shapes(listing: str) -> dict[str, list[int]]:
    """The text symbols of `nm --defined-only -S` output `listing`, each under what of its name holds across builds
    (the patterns a list places it by, `section_patterns`; the name itself where none does), with the sorted sizes of
    the functions under it: two links of one compilation agree on these whatever hash a name carries."""
    out: dict[str, list[int]] = {}
    for _, size, name in text_symbols(listing):
        out.setdefault(section_patterns(name) or name, []).append(size)
    return {key: sorted(sizes) for key, sizes in out.items()}


def shape_changes(first: dict[str, list[int]], second: dict[str, list[int]]) -> list[str]:
    """Where `second` (`symbol_shapes`) differs from `first`, a line a name, sorted: none where the second link holds
    the first's functions at their sizes and nothing else."""
    out = []
    for key in sorted(set(first) | set(second)):
        before, after = first.get(key, []), second.get(key, [])
        if before != after:
            out.append(f"{key}: {before or 'none'} then {after or 'none'}")
    return out


def same(first: pathlib.Path, second: pathlib.Path) -> int:
    """Whether `second`, a library linked again by a list, holds the functions of `first`, the link the list was made
    from, at their sizes (`symbol_shapes`): a list moves where code lies and never what it is, so a difference is a
    compilation that changed between the two links, and the list would place another library's code. Exit 0 the
    same, 1 not (the first differences printed), 2 an input refused."""
    try:
        shapes = [symbol_shapes(nm_listing(library)) for library in (first, second)]
    except (OSError, Refused) as why:
        print(f"run-text same: refused: {why}", file=sys.stderr, flush=True)
        return 2
    if not shapes[0]:
        print(f"run-text same: refused: {first} defines no text symbol", file=sys.stderr, flush=True)
        return 2
    changes = shape_changes(*shapes)
    if changes:
        print(f"run-text same: {second} is not {first} laid out: {len(changes)} name(s) differ, first "
              f"{'; '.join(changes[:5])}", flush=True)
        return 1
    print(f"run-text same: {second} holds the {sum(map(len, shapes[0].values()))} function(s) of {first} at their "
          "sizes", flush=True)
    return 0


#: The form of a list's key (`plan_key`), moved when what the key is made of changes.
PLAN_KEY_FORM = b"run-text plan key 1"


def plan_key(library: bytes, words: list[str]) -> str:
    """The key a list made from a trace of the library `library` is kept by, a derivation being an action addressed
    by its content: the library's bytes, the `words` that say what the trace ran (its cells, its programs' sources),
    and this module's own text, which makes the list from the trace. Each part is counted before it is read, so no
    two lists of words are one key."""
    digest = hashlib.sha256()
    for part in (PLAN_KEY_FORM, hashlib.sha256(library).digest(), pathlib.Path(__file__).read_bytes(),
                 *(word.encode() for word in words)):
        digest.update(len(part).to_bytes(8, "little"))
        digest.update(part)
    return digest.hexdigest()


def order(script: pathlib.Path, listing: pathlib.Path, out: pathlib.Path, underscored: bool = False) -> int:
    """lld-link's order file of the functions the run-text list of `script` places, of the names the link listing
    `listing` holds (`link_sections`), one a line, written to `out` (rss.md section 5.4): exit 0 when written, 2
    when an input was refused, 3 when no name of the listing is one the list places, and nothing is written."""
    try:
        _, lines = run_text_parts(script.read_text(encoding="utf-8"))
        sections = link_sections(listing.read_text(encoding="utf-8", errors="replace"), underscored)
    except (OSError, Refused) as why:
        print(f"run-text order: refused: {why}", file=sys.stderr, flush=True)
        return 2
    ordered = order_names(lines, sections)
    if not ordered:
        print(f"run-text order: NOT-MEASURED, none of the {sum(map(len, sections))} name(s) of {listing} is a "
              f"function the {len(lines)} line(s) of {script} place", flush=True)
        return 3
    try:
        out.write_text("".join(f"{name}\n" for name in ordered), encoding="utf-8")
    except OSError as why:
        print(f"run-text order: refused: {why}", file=sys.stderr, flush=True)
        return 2
    print(f"run-text order: wrote {out}: {len(ordered)} name(s), placed by "
          f"{len({section_patterns(name) for name in ordered})} of the list's {len(lines)} line(s)", flush=True)
    return 0


def trace(out: pathlib.Path, program: list[str]) -> int:
    """`program` in this process's place, traced (`traced_command`); returns only when it cannot start: 2."""
    command = traced_command(program, out)
    try:
        os.execvp(command[0], command)
    except OSError as why:
        print(f"run-text trace refused: {command[0]}: {why.strerror}", file=sys.stderr, flush=True)
        return 2


def coff_object(functions: list[tuple[bytes, list[str]]]) -> bytes:
    """An x64 COFF object of `functions`, each a section of its own (a COMDAT) of the code and the names given,
    written as the compiler writes them: the name the section is defined by beside the section's own symbol, and
    the other names after every section's."""
    strings = bytearray(b"\0" * 4)

    def symbol(name: str, section: int, storage: int, aux: bytes = b"") -> bytes:
        at = len(strings)
        strings.extend(name.encode() + b"\0")
        return struct.pack("<IIIhHBB", 0, at, 0, section, 0x20 if storage == 2 else 0, storage, len(aux) // 18) + aux

    code_at = 20 + 40 * len(functions)
    headers, code, own, others = b"", b"", [], []
    for number, (body, names) in enumerate(functions, 1):
        # CNT_CODE, LNK_COMDAT, ALIGN_16BYTES, MEM_EXECUTE and MEM_READ.
        headers += struct.pack("<8sIIIIIIHHI", b".text", 0, 0, len(body), code_at + len(code), 0, 0, 0, 0, 0x60501020)
        code += body
        own += [symbol(".text", number, 3, struct.pack("<IHHIHBxxx", len(body), 0, 0, 0, number, 1)),
                symbol(names[0], number, 2)]
        others += [symbol(name, number, 2) for name in names[1:]]
    symbols = b"".join([*own, *others])
    strings[:4] = struct.pack("<I", len(strings))
    return (struct.pack("<HHIIIHH", 0x8664, len(functions), 0, code_at + len(code), len(symbols) // 18, 0, 0)
            + headers + code + symbols + bytes(strings))


def lld_order_cases(expect: Callable[[str, bool], None]) -> None:
    """The map and the order file held to the linker itself, the `rust-lld` of the pinned toolchain, on a DLL of
    five functions whose sections have other names and fold into one another. Skipped, and said, where the
    toolchain has none."""
    asked = subprocess.run(["rustc", "--print", "sysroot"], cwd=ROOT / "crates", capture_output=True, text=True,
                           check=False)
    sysroot = pathlib.Path(asked.stdout.strip())
    found = sorted(sysroot.glob("lib/rustlib/*/bin/rust-lld")) if asked.returncode == 0 else []
    if not found:
        print("run-text selftest: the cases lld itself answers are SKIPPED, the toolchain has no rust-lld")
        return
    empty, open_, other = b"\xc3".ljust(16, b"\xcc"), b"\x31\xc0\xc3".ljust(16, b"\xcc"), b"\x0f\x0b".ljust(16, b"\xcc")
    functions = [(other, ["z_other"]), (empty, ["z_bytes_loan", "z_bytes_move", "z_task_loan"]),
                 (empty, ["z_task_move"]), (open_, ["z_open"])]
    with tempfile.TemporaryDirectory() as scratch:
        where = pathlib.Path(scratch)
        (where / "in.obj").write_bytes(coff_object(functions))

        def link(names: list[str] | None) -> tuple[str, list[list[str]]]:
            """What lld said of a link ordered by `names`, and the sections of its map."""
            given = []
            if names is not None:
                (where / "order.txt").write_text("".join(f"{name}\n" for name in names), encoding="utf-8")
                given = [f"/order:@{where / 'order.txt'}"]
            done = subprocess.run(
                [str(found[0]), "-flavor", "link", "/dll", "/noentry", "/opt:ref,icf", "/demangle:no",
                 f"/lldmap:{where / 'out.map'}", f"/out:{where / 'out.dll'}", *given,
                 *(f"/export:{name}" for _, names_ in functions for name in names_), str(where / "in.obj")],
                capture_output=True, text=True, check=False)
            if done.returncode != 0:
                return f"exit {done.returncode}: {done.stdout}{done.stderr}", []
            sections = code_sections((where / "out.map").read_text(encoding="utf-8"))
            return done.stdout + done.stderr, [names_ for names_ in sections if names_[0].startswith("z_")]

        said, first = link(None)
        expect("lld's map writes a section's names together, its own first, with those of a section folded into it"
               + (f": {said}" if not first else ""),
               [names[0] for names in first] == ["z_other", "z_bytes_loan", "z_open"]
               and sorted(first[1]) == ["z_bytes_loan", "z_bytes_move", "z_task_loan", "z_task_move"])
        lines = [section_patterns(name) or "" for name in ("z_open", "z_task_loan", "z_bytes_move")]
        ordered = order_names(lines, first)
        said, second = link(ordered)
        expect("lld lays the listed functions out in the list's order, and misses none of the names it is given",
               ordered == ["z_open", "z_bytes_loan"] and "LNK4037" not in said
               and [names[0] for names in second] == ["z_open", "z_bytes_loan", "z_other"])
        said, _ = link(["z_task_loan"])
        expect("a name that is another name of a section orders nothing: lld says it is missing",
               "LNK4037" in said and "z_task_loan" in said)


def selftest() -> int:
    passed = failed = 0

    def expect(name: str, condition: bool) -> None:
        nonlocal passed, failed
        passed, failed = passed + bool(condition), failed + (not condition)
        if not condition:
            print(f"  run-text selftest FAIL: {name}", file=sys.stderr)

    def refused_call(call) -> bool:
        try:
            call()
        except Refused:
            return True
        return False

    profile = ("version: 1\ncmd: perf_probe_W sub -l tcp/127.0.0.1:1 a=b\nevents: Ir\n"
               "ob=(1) /r/lib-W/libwz_capi_pico.so\nfl=(1) ???\nfn=(1) z_open\n0 12\n"
               "cob=(2) /usr/lib/libc.so.6\ncfi=(2) ???\ncfn=(2) malloc\ncalls=1 0\n0 30\n"
               "cfn=(3) _ZN14wz_session_core4open17h0123456789abcdefE\ncalls=1 0\n0 40\n"
               "fn=(4) _ZN9wz_codecs5frame4read17hfedcba9876543210E'2\n0 5\n"
               "ob=(2)\nfn=(2)\n0 7\nfn=(5) free\n0 2\nob=(1)\nfn=(1)\n0 1\n")
    expect("a callgrind profile names the functions of one object that ran, a name by its id after its first",
           traced_functions(profile, "libwz_capi_pico.so")
           == {"z_open", "_ZN14wz_session_core4open17h0123456789abcdefE",
               "_ZN9wz_codecs5frame4read17hfedcba9876543210E"}
           and traced_functions(profile, "libc.so.6") == {"malloc", "free"}
           and traced_functions(profile, "libzenohpico.so") == set() and traced_functions("", "x") == set())
    hashed = "_ZN14wz_session_core4open17h0123456789abcdefE"
    stem = "_ZN14wz_session_core4open17h" + "?" * 16 + "E"
    expect("a function's sections are matched by its name, a Rust name's hash by any, a C name as it is",
           section_patterns(hashed) == f".text.{stem} .text.unlikely.{stem}"
           and section_patterns("z_open") == ".text.z_open .text.unlikely.z_open"
           and section_patterns("_ZN4core3ptr13drop_in_place$LT$u8$GT$17h0000000000000000E")
           == ".text._ZN4core3ptr13drop_in_place$LT$u8$GT$17h" + "?" * 16 + "E"
           + " .text.unlikely._ZN4core3ptr13drop_in_place$LT$u8$GT$17h" + "?" * 16 + "E"
           and section_patterns("_ZN3foo3bar17h0123E")
           == ".text._ZN3foo3bar17h0123E .text.unlikely._ZN3foo3bar17h0123E")
    expect("a name a pattern does not take unquoted is not placed",
           section_patterns("z_open@plt") is None and section_patterns("a b") is None and section_patterns("") is None)
    v0_before = ("_RINvMs9_NtCs6ANzbiuEkhA_9wz_codecs8wireexprNtB6_12WireexprWire12write_sourceINtB6_10WireexprIn"
                 "INtNtCsc5lbmJjdADJ_17sce_forge_runtime7storage4LentNtNtB8_4node4NodeEENtNtCsfERMjwFQOQu_15wz_session_"
                 "core6tx_buf6TxSinkEB2G_")
    v0_after = ("_RINvMse_NtCsjqEQUXnqiT_9wz_codecs8wireexprNtB6_12WireexprWire12write_sourceINtB6_10WireexprIn"
                "INtNtCsiU9NJU4BHbP_17sce_forge_runtime7storage4LentNtNtB8_4node4NodeEENtNtCsljq9MuREzXs_15wz_session_"
                "core6tx_buf6TxSinkEB2F_")
    v0_stem_of = "_RINvM*NtCs*_9wz_codecs8wireexprNtB*_12WireexprWire12write_source*E*"
    expect("a v0 name's crate and impl disambiguators, back-references, generic arguments and instantiating crate "
           "are matched by any, so one function of two builds is one pattern that matches both",
           v0_stem(v0_before) == v0_stem_of and v0_stem(v0_after) == v0_stem_of
           and section_patterns(v0_before) == f".text.{v0_stem_of} .text.unlikely.{v0_stem_of}"
           and fnmatch.fnmatchcase(f".text.{v0_after}", f".text.{v0_stem_of}")
           and not fnmatch.fnmatchcase(f".text.{v0_after}".replace("12write_source", "12write_sink__"),
                                       f".text.{v0_stem_of}"))
    expect("a v0 name is read by its grammar: an identifier holding a back-reference's letter, a trait impl, a "
           "suffix of the compiler's and an instantiating crate written either way",
           v0_stem("_RNvNtCs1a_3foo3bar15BoxedLinkDriver") == "_RNvNtCs*_3foo3bar15BoxedLinkDriver"
           and v0_stem("_RNvXs0_Cs1a_3fooNtCs1a_3foo3BarNtNtCs2b_4core3fmt7Display3fmt")
           == "_RNvX*Cs*_3fooNtCs*_3foo3BarNtNtCs*_4core3fmt7Display3fmt"
           and v0_stem("_RNvCs1a_3foo3bar.llvm.123") == "_RNvCs*_3foo3bar.llvm.123"
           and v0_stem("_RINvCs1a_3foo3bazRShECs2b_3bar") == v0_stem("_RINvCs1a_3foo3bazRShEB2_")
           == "_RINvCs*_3foo3baz*E*")
    first_impl = "_RNvMNtCs1a_3foo3barNtB2_3Baz3new"
    later_impl = "_RNvMs0_NtCs1a_3foo3barNtB6_3Baz3new"
    expect("an impl's disambiguator is matched by any whether the build wrote one or not, so a method whose impl "
           "moved from first in its module to later is one pattern",
           v0_stem(first_impl) == v0_stem(later_impl) == "_RNvM*NtCs*_3foo3barNtB*_3Baz3new"
           and all(fnmatch.fnmatchcase(f".text.{name}", f".text.{v0_stem(first_impl)}")
                   for name in (first_impl, later_impl))
           and v0_stem("_RNvMs_NtCs1a_3foo3barNtB5_3Baz3new") == v0_stem(first_impl)
           and v0_stem("_RNvMs!_NtCs1a_3foo3barNtB5_3Baz3new") is None)
    merged = merged_names([(0x100, 4, "z_bytes_loan"), (0x100, 4, "z_session_loan"), (0x104, 8, "z_open"),
                           (0x200, 4, "a b"), (0x200, 4, "z_scout")])
    expect("functions the compiler merged are each a name of the others, and a function of its own is not merged",
           merged == {"z_bytes_loan": ["z_bytes_loan", "z_session_loan"],
                      "z_session_loan": ["z_bytes_loan", "z_session_loan"],
                      "a b": ["a b", "z_scout"], "z_scout": ["a b", "z_scout"]}
           and placed_lines("z_session_loan", merged)
           == [".text.z_bytes_loan .text.unlikely.z_bytes_loan", ".text.z_session_loan .text.unlikely.z_session_loan"]
           and placed_lines("z_scout", merged) == [".text.z_scout .text.unlikely.z_scout"]
           and placed_lines("z_open", merged) == [".text.z_open .text.unlikely.z_open"]
           and placed_lines("a b", {}) == [])
    merged_plan = run_text_plan({"tcp ping": {"z_session_loan", "z_open"}},
                                {"z_bytes_loan": 4, "z_session_loan": 4, "z_open": 8}, merged)
    expect("a run of a merged function lays out the lines of every name of it, and counts the one that ran",
           merged_plan[0] == ["z_open", "z_session_loan"] and merged_plan[1] == ["z_open", "z_session_loan"]
           and set(merged_plan[2]) == {".text.z_bytes_loan .text.unlikely.z_bytes_loan",
                                      ".text.z_session_loan .text.unlikely.z_session_loan",
                                      ".text.z_open .text.unlikely.z_open"}
           and run_text_plan({"tcp ping": {"z_session_loan"}}, {"z_bytes_loan": 4, "z_session_loan": 4})[2]
           == [".text.z_session_loan .text.unlikely.z_session_loan"])
    expect("a v0 name the grammar does not take is placed by itself, as it is",
           v0_stem("_RINvCs1a_3foo3bazKAj1_EE") is None and v0_stem("_RNvCs1a_3foo3ba") is None
           and v0_stem("_RNvCs1a_3foo3barX") is None and v0_stem("z_open") is None
           and section_patterns("_RNvCs1a_3foo3ba") == ".text._RNvCs1a_3foo3ba .text.unlikely._RNvCs1a_3foo3ba")
    body = run_text_body([".text.a .text.unlikely.a", ".text.b .text.unlikely.b"])
    expect("the script's statement is the load code's section and the run's, with a line a function, inserted "
           "before .text, and reads back",
           body == ("SECTIONS\n{\n  .text.load :\n  {\n    *crtbegin*.o(.text)\n  }\n"
                    "  .text.run :\n  {\n    *(.text.a .text.unlikely.a)\n"
                    "    *(.text.b .text.unlikely.b)\n  }\n}\nINSERT BEFORE .text;\n")
           and run_text_body([]) == ("SECTIONS\n{\n  .text.load :\n  {\n    *crtbegin*.o(.text)\n  }\n"
                                     "  .text.run :\n  {\n  }\n}\nINSERT BEFORE .text;\n")
           and run_text_parts("/* head */\n" + body) == ("/* head */\n", [".text.a .text.unlikely.a",
                                                                         ".text.b .text.unlikely.b"])
           and run_text_parts(run_text_body([])) == ("", []))
    expect("a script with no statement, or with a statement run-text does not write, is refused",
           refused_call(lambda: run_text_parts("/* SECTIONS\n */\n"))
           and refused_call(lambda: run_text_parts(body.replace("BEFORE", "AFTER")))
           and refused_call(lambda: run_text_parts(body.replace("    *crtbegin*.o(.text)\n", "")))
           and refused_call(lambda: run_text_parts(body + "/* more */\n")))
    ran, placed, lines = run_text_plan({"tcp ping": {"z_put", hashed, "z_open@plt", "not_in_it"}},
                                       {"z_put": 16, hashed: 64, "z_open@plt": 8, "other": 4})
    expect("the plan keeps the traced names the library defines, places those a pattern takes, a line each",
           ran == sorted([hashed, "z_open@plt", "z_put"]) and placed == sorted([hashed, "z_put"])
           and lines == sorted([f".text.{stem} .text.unlikely.{stem}", ".text.z_put .text.unlikely.z_put"]))
    expect("two builds of one function are one line",
           run_text_plan({"tcp ping": {hashed, hashed.replace("0123456789abcdef", "fedcba9876543210")}},
                         {hashed: 1, hashed.replace("0123456789abcdef", "fedcba9876543210"): 1})[2]
           == [f".text.{stem} .text.unlikely.{stem}"])
    expect("a profile is counted by its transport and its role, whatever its arm, batching, size, run or pacing",
           trace_group(pathlib.Path("/t/r1-W-tcp-n-rtt-8.ping.123")) == "tcp ping"
           and trace_group(pathlib.Path("r3-P-multicast-b-thr-1024-paced5004917.pub.77")) == "multicast pub"
           and trace_group(pathlib.Path("r2-W-udp-b-thr-64.sub.9")) == "udp sub"
           and trace_group(pathlib.Path("other.sub.5")) == "other.sub"
           and trace_group(pathlib.Path("r1-W-tcp-x-rtt-8.ping.1")) == "r1-W-tcp-x-rtt-8.ping")
    order_bytes = {"core": 4, "tcp": 10, "mcast": 30, "both": 2}
    expect("the lines every group ran lead, then each group's own lines, the group that adds the fewest bytes first",
           run_text_order({"mcast ping": {"core", "mcast", "both"}, "tcp ping": {"core", "tcp", "both"},
                           "tcp pong": {"core", "tcp", "both"}}, order_bytes) == ["both", "core", "tcp", "mcast"]
           and run_text_order({"b": {"core", "tcp"}, "a": {"core", "mcast"}, "c": {"core"}}, order_bytes)
           == ["core", "tcp", "mcast"]
           and run_text_order({"b": {"tcp"}, "a": {"both"}}, {"tcp": 2, "both": 2}) == ["both", "tcp"]
           and run_text_order({"a": set(), "b": {"tcp"}}, order_bytes) == ["tcp"] and run_text_order({}, {}) == [])
    grouped = run_text_plan({"mcast pong": {"z_a", "z_m", "z_c", "z_x@plt"}, "tcp ping": {"z_a", "z_t", "z_c"},
                             "tcp pong": {"z_t", "z_a", "z_c", "not_in_it"}, "P only": {"zp_other"}},
                            {"z_a": 8, "z_c": 8, "z_t": 16, "z_m": 64, "z_x@plt": 4})
    expect("the plan lays out the groups' lines in that order, a group with no function of the library none",
           grouped[0] == ["z_a", "z_c", "z_m", "z_t", "z_x@plt"] and grouped[1] == ["z_a", "z_c", "z_m", "z_t"]
           and grouped[2] == [section_patterns(n) for n in ("z_a", "z_c", "z_t", "z_m")])
    expect("a group's span is the run from its head to its last line's end",
           group_spans({"tcp ping": {"z_a", "z_t"}, "mcast pong": {"z_m", "z_a"}, "none": {"zp_other"}},
                       {"z_a": 8, "z_c": 8, "z_t": 16, "z_m": 64}, grouped[2])
           == {"tcp ping": 32, "mcast pong": 96})
    with tempfile.TemporaryDirectory() as kept_dir:
        kept = pathlib.Path(kept_dir) / "kept.ld"
        kept.write_text("/* head */\n" + body, encoding="utf-8")
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            no_library = make_listed(ROOT / "no-such-library.so", kept, [], lambda library: "")
        expect("run-text refuses a library it cannot read, and writes no script",
               no_library == 2 and kept.read_text(encoding="utf-8") == "/* head */\n" + body)
    expect("a traced probe's threads take valgrind's lock in the order they asked for it, so a spinning ping "
           "cannot keep it from the read task that holds its answer",
           "--fair-sched=yes" in TEXT_TRACE_TOOL)
    expect("a traced probe runs under callgrind, its profile named by its cell, its role and its pid",
           traced_command(["/b/perf_probe_W", "sub", "-l", "x"], pathlib.Path("/t/r1.sub"))
           == [*TEXT_TRACE_TOOL, "--callgrind-out-file=/t/r1.sub.%p", "/b/perf_probe_W", "sub", "-l", "x"])
    suffixed = "_ZN3foo3bar17h" + "?" * 16 + "E.llvm.42"
    expect("a hash a suffix of the compiler's follows is matched by any, the suffix as it is, and a hash inside a "
           "path is not one",
           section_patterns("_ZN3foo3bar17h0123456789abcdefE.llvm.42") == f".text.{suffixed} .text.unlikely.{suffixed}"
           and section_patterns("_ZN3foo3bar17h0123456789abcdefEx")
           == ".text._ZN3foo3bar17h0123456789abcdefEx .text.unlikely._ZN3foo3bar17h0123456789abcdefEx")
    expect("a list made again counts the lines it adds and the lines it drops",
           list_change(["a", "b"], ["b", "c", "d"]) == (2, 1) and list_change([], []) == (0, 0))
    linux = ["z_put", hashed, "_ZN9wz_codecs5frame4read17hfedcba9876543210E"]
    listed = run_text_plan({"tcp ping": set(linux)}, dict.fromkeys(linux, 8))[2]
    windows = ["_ZN9wz_codecs5frame4read17h1111111111111111E", "z_put", "z_other",
               "_ZN14wz_session_core4open17h2222222222222222E", "z_put", "a b"]
    ordered = ["_ZN14wz_session_core4open17h2222222222222222E", "_ZN9wz_codecs5frame4read17h1111111111111111E",
               "z_put"]
    expect("lld-link's order is the other build's own names of the functions the list places, in the list's order",
           order_names(listed, [[name] for name in windows]) == ordered
           and order_names(listed, [["z_other"]]) == [] and order_names([], [[name] for name in windows]) == [])
    expect("a section is placed by its own name whichever of its names the list holds, at the first line of them",
           order_names([section_patterns(n) for n in ("z_open", "z_move", "z_put", "z_loan")],
                       [["z_put"], ["z_take", "z_loan", "z_move"], ["z_other", "z_more"], ["z_open"]])
           == ["z_open", "z_take", "z_put"])
    expect("a listing's names are the last word of each line: a list's, nm's, a map's",
           link_sections("z_put\n0000000000001000 T z_open\n\n  140001000 00000010 16  z_bare\n")
           == [["z_put"], ["z_open"], ["z_bare"]])
    a_map = ("Address  Size     Align Out     In      Symbol\n00001000 00000030  4096 .text\n"
             "00001000 00000010    16         a b.o:(.text)\n00001000 00000000     0                 _z_loan\n"
             "00001000 00000000     0                 _z_move\n00001004 00000000     0                 _z_inner\n"
             "00001010 00000010    16         a b.o:(.text)\n00001010 00000000     0                 __RNvCs1a_3foo\n")
    expect("a map's names that start one section are together, and a name inside it is another's",
           [names for names in link_sections(a_map) if names[0].startswith("_")]
           == [["_z_loan", "_z_move"], ["_z_inner"], ["__RNvCs1a_3foo"]])
    expect("a 32-bit x86 listing's names are read without the underscore its link writes before each",
           [names for names in link_sections(a_map, True) if names[0].startswith(("z_", "_R"))]
           == [["z_loan", "z_move"], ["z_inner"], ["_RNvCs1a_3foo"]]
           and link_sections("_z_put\nz_bare\n", True) == [["z_put"], ["z_bare"]])
    plan_map = ("Address  Size     Align Out     In      Symbol\n00001000 00000040  4096 .text\n"
                "00001000 00000010    16         b.o:(.text)\n00001000 00000000     0                 z_put\n"
                "00001010 00000010    16         b.o:(.text)\n00001010 00000000     0                 z_loan\n"
                "00001010 00000000     0                 win_wait\n"
                "00001020 00000010    16         b.o:(.text)\n00001020 00000000     0                 win_send\n"
                "00002000 00000010  4096 .rdata\n00002000 00000010    16         b.o:(.rdata)\n"
                "00002000 00000000     0                 win_table\n")
    linux_lines = [section_patterns(name) or "" for name in ("z_loan", "epoll_turn", "z_put")]
    linux_code = [*linux_lines, section_patterns("z_other") or ""]
    laid = placing(linux_lines, plan_map, False, linux_code)
    expect("a list's placing on a DLL states the names in its order, the lines that name none of its functions, and "
           "the DLL's own functions, its data and a body folded with a traced one no such function",
           laid == Placing(("z_loan", "z_put"), 3, (linux_lines[1],), 1) and laid.held == 2
           and placing(linux_lines, plan_map).own is None)
    whole = [f"f{n}" for n in range(100)]
    share = round(DLL_HELD_SHARE * len(whole))
    expect("a list lays out a DLL that has its share of the list's functions, and not one that has a line fewer, nor "
           "one that has none",
           placing([section_patterns(n) or "" for n in whole], "\n".join(whole[:share])).lays_out()
           and not placing([section_patterns(n) or "" for n in whole], "\n".join(whole[:share - 1])).lays_out()
           and not placing([], "z_put").lays_out())
    kept_plan = BuildPlan("commit=a", "d1", "wz-lib", tuple(linux_lines), tuple(linux_code))
    held_plan = json.loads(kept_plan.text())

    def unread(text: str) -> bool:
        try:
            read_build_plan(text)
        except Refused:
            return True
        return False

    expect("a build's plan reads back as it was written, and a text that is none, one of another form, one that "
           "misses a part, and one of no line are refused",
           read_build_plan(kept_plan.text()) == kept_plan and unread("SECTIONS") and unread("[]")
           and unread(json.dumps({**held_plan, "format": "another"})) and unread(json.dumps({**held_plan, "lines": []}))
           and unread(json.dumps({key: value for key, value in held_plan.items() if key != "source"}))
           and unread(json.dumps({**held_plan, "functions": [1]})) and unread(json.dumps({**held_plan, "build": ""})))
    lld_order_cases(expect)
    with tempfile.TemporaryDirectory() as scratch:
        where = pathlib.Path(scratch)
        (where / "run-text.ld").write_text("/* head */\n" + run_text_body(listed), encoding="utf-8")
        (where / "map.txt").write_text("\n".join(windows[:4]) + "\n", encoding="utf-8")
        (where / "other.txt").write_text("z_other\n", encoding="utf-8")
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            wrote = order(where / "run-text.ld", where / "map.txt", where / "order.txt")
            unplaced = order(where / "run-text.ld", where / "other.txt", where / "none.txt")
            unread = order(where / "missing.ld", where / "map.txt", where / "missing.txt")
        expect("run-text-order writes the order file of a listing, and nothing when no name is placed or an input "
               "is refused",
               wrote == 0 and (where / "order.txt").read_text(encoding="utf-8") == "".join(f"{n}\n" for n in ordered)
               and unplaced == 3 and not (where / "none.txt").exists()
               and unread == 2 and not (where / "missing.txt").exists())
    held_lines = [section_patterns("z_put"), section_patterns(hashed), ".text.z_gone .text.unlikely.z_gone"]
    expect("a list's lines that name a function of a build, and the bytes they place, every build of it counted",
           run_text_held(held_lines, {"z_put": 16, hashed: 64, "z_other": 4,
                                      hashed.replace("0123456789abcdef", "fedcba9876543210"): 8})
           == (held_lines[:2], 88)
           and run_text_held([], {"z_put": 1}) == ([], 0) and run_text_held(held_lines, {}) == ([], 0))
    with tempfile.TemporaryDirectory() as scratch:
        where = pathlib.Path(scratch)
        (where / "empty.ld").write_text("/* head */\n" + run_text_body([]), encoding="utf-8")
        (where / "list.ld").write_text("/* head */\n" + run_text_body(held_lines), encoding="utf-8")
        (where / "bad.ld").write_text("/* no statement */\n", encoding="utf-8")
        expect("a list is made where there is none, under a head of its own, and one that is there keeps its head",
               script_parts(where / "new.ld") == (NEW_HEAD, [])
               and run_text_parts(NEW_HEAD + run_text_body(held_lines)) == (NEW_HEAD, held_lines)
               and script_parts(where / "list.ld") == ("/* head */\n", held_lines)
               and refused_call(lambda: script_parts(where / "bad.ld")))
        (where / "laid.so").write_bytes(elf_facts.build_elf([
            (".text", elf_facts.SHT_PROGBITS, b"\x90" * 16, None),
            (RUN_TEXT_SECTION, elf_facts.SHT_PROGBITS, b"\x90" * 48, None)]))
        (where / "unlaid.so").write_bytes(elf_facts.build_elf([
            (".text", elf_facts.SHT_PROGBITS, b"\x90" * 64, None)]))
        for name in ("all.so", "nosyms.so"):
            (where / name).write_bytes((where / "laid.so").read_bytes())
        put = "0000000000001000 0000000000000010 T z_put\n"
        open_ = f"0000000000001010 0000000000000040 T {hashed}\n"
        listings = {"laid.so": put + open_, "all.so": put + open_ + "0000000000001050 0000000000000004 t z_gone\n",
                    "unlaid.so": put}

        def listing_of(library: pathlib.Path) -> str:
            if library.name not in listings:
                raise Refused(f"{library.name}: no symbols")
            return listings[library.name]

        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            checked = tuple(check_listed(where / library, where / script, listing_of) for library, script in (
                ("laid.so", "empty.ld"), ("missing.so", "list.ld"), ("laid.so", "bad.ld"), ("nosyms.so", "list.ld"),
                ("laid.so", "list.ld"), ("unlaid.so", "list.ld"), ("all.so", "list.ld")))
        expect("run-text-check says an empty list judges nothing, refuses what it cannot read (a library, a list, a "
               "library nm reads no symbols of), calls a list fewer of whose lines name a function of the build stale, "
               "says a build linked without the list judges nothing, and holds a list whose lines name its functions",
               checked == (3, 2, 2, 2, 1, 3, 0))
    code = (".text", elf_facts.SHT_PROGBITS, b"\x90" * 16, None)
    expect("a library's laid-out run is its .text.run section, a library without one has none, and a file that is "
           "no ELF is refused",
           run_section(elf_facts.build_elf([code, (RUN_TEXT_SECTION, elf_facts.SHT_PROGBITS, b"\x90" * 48, None)]))
           == (0, 48)
           and run_section(elf_facts.build_elf([code])) is None
           and refused_call(lambda: run_section(b"MZ" + bytes(80))))
    hashed = "0000000000001000 0000000000000010 T _ZN3foo3bar17h0123456789abcdefE\n"
    rehashed = "0000000000002000 0000000000000010 T _ZN3foo3bar17hfedcba9876543210E\n"
    c_name = "0000000000003000 0000000000000008 t z_put\n"
    first = symbol_shapes(hashed + c_name)
    expect("a second link holds the first's functions where only the hashes of their names and their places moved",
           shape_changes(first, symbol_shapes(rehashed + c_name.replace("3000", "1000"))) == [])
    expect("a function whose size moved, one gone and one added are each a difference",
           len(shape_changes(first, symbol_shapes(hashed.replace("0010 T", "0011 T") + c_name))) == 1
           and shape_changes(first, symbol_shapes(hashed)) == [f"{section_patterns('z_put')}: [8] then none"]
           and len(shape_changes(first, symbol_shapes(hashed + c_name + "0000000000004000 0000000000000004 T z_get\n")))
           == 1
           and symbol_shapes("0000000000001000 0000000000000010 D data\n") == {})
    key = plan_key(b"lib", ["cells tcp", "probe 1"])
    expect("a list's key is the library's bytes and the trace's words, every byte and word and its place counted",
           key == plan_key(b"lib", ["cells tcp", "probe 1"]) and len(key) == 64
           and len({key, plan_key(b"lib!", ["cells tcp", "probe 1"]), plan_key(b"lib", ["cells udp", "probe 1"]),
                    plan_key(b"lib", ["probe 1", "cells tcp"]), plan_key(b"lib", ["cells tcpprobe 1"])}) == 5)
    print(f"  run-text selftest: {passed}/{passed + failed} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    words = argv[1:]
    if words == ["--selftest"]:
        return selftest()
    if len(words) >= 3 and words[0] == "trace":
        return trace(pathlib.Path(words[1]), words[2:])
    if len(words) >= 4 and words[0] == "make":
        return make(pathlib.Path(words[1]), pathlib.Path(words[2]), [pathlib.Path(w) for w in words[3:]])
    if len(words) == 3 and words[0] == "check":
        return check(pathlib.Path(words[1]), pathlib.Path(words[2]))
    if len(words) == 3 and words[0] == "same":
        return same(pathlib.Path(words[1]), pathlib.Path(words[2]))
    if len(words) >= 2 and words[0] == "key":
        try:
            library = pathlib.Path(words[1]).read_bytes()
        except OSError as why:
            print(f"run-text key: refused: {why}", file=sys.stderr, flush=True)
            return 2
        print(plan_key(library, words[2:]))
        return 0
    underscored = words[-1:] == ["--underscored"]
    if underscored:
        words = words[:-1]
    if len(words) == 4 and words[0] == "order":
        return order(pathlib.Path(words[1]), pathlib.Path(words[2]), pathlib.Path(words[3]), underscored)
    print(__doc__, file=sys.stderr)
    return 64


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv))
