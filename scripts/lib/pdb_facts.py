# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R4759 (debt-pico-host-size-ceiling) -- facts read from a PDB's bytes, without a tool of the
toolchain's: the procedures of a Windows image with the line rows and the inline frames of their
code, its public names and the linker's section groups.

docs/c-abi-migration/dll-explain.md is the design. The size ledger's DLL reading
(size_ledger_gate.py, --explain --dll) places these facts by area under the ledger's own rules;
this module is the format alone, in the standard library only, as elf_facts.py is for an ELF file,
so that a DLL built on a Windows host reads on any host.

## What is read

A PDB is an MSF 7.00 container: blocks of one size, a directory of streams, each stream the list
of blocks it occupies. Of its streams:

  * the PDB information stream (1): the GUID and the age a DLL's CodeView debug record names, so a
    PDB of another build is told apart, and the named stream map, which finds /names;
  * the DBI stream (3): the machine, the module list (each module's name, the object or library
    file it came from, its symbol stream, the bytes of its symbols and of its C13 line
    information), the stream of the global symbol records, and the section contributions: each
    run of bytes of an output section that one module's input section put there, with the
    module's index in the module list (a module with no symbol stream included);
  * each module's stream: its procedures with the inline sites nested in each and their binary
    annotations; its data records (S_LDATA32 and S_GDATA32, a function's static among them: a
    name, a place and a type index, whose bytes the contribution that holds them states, as the
    reader does not read the type stream); the linker module's output sections and section
    groups; and its C13
    subsections: each procedure's line block, the file checksum entries that name each file, and
    each inlined function's declaration line;
  * /names, the string table the file checksum entries point into;
  * the global symbol records: the public names.

## How a frame's code is described, and what this reader keeps of it

A procedure's line block (one per function, LLVM's and MSVC's) gives each byte of the function the
line of the OUTERMOST function: a byte inlined into it carries the line of the call. Where an
inlined function's code lies, and its own lines, are the binary annotations of its inline site,
whose code offsets count from the start of the procedure, whose starting file and line are the
inlinee's declaration (the module's inlinee lines), and which describe a site nested in them the
same way, by its call. So the reader keeps, per procedure, its line rows and, per site, its depth,
its parent and its ranges, each range with the file and line the annotations give it. Which byte
goes to which file is the reader's caller's rule.

## Refusals

A file that is no MSF 7.00 container, a block index past the file, a directory or a stream that
ends inside what it states, a record that runs past its stream, a scope left open or closed twice,
and a binary annotation this format does not define are each a PdbError naming what was
malformed, never a shorter answer: a reader that dropped a module it could not read would move
its bytes out of every area unseen.

## The test builder

`build_test_pdb` writes a container with exactly the streams a test states (`msf_file`), and the
record helpers write the symbol records and annotations a module holds, so every arm of the size
ledger's selftest that reads a DLL is driven by a PDB whose content is known.
"""

from __future__ import annotations

import io
import struct
from collections.abc import Iterable, Iterator, Mapping, Sequence
from dataclasses import dataclass
from typing import BinaryIO

MSF_MAGIC = b"Microsoft C/C++ MSF 7.00\r\n\x1aDS\0\0\0"
MSF_BLOCK_SIZES = frozenset((512, 1024, 2048, 4096, 8192, 16384, 32768))
#: The most bytes of a stream `MsfFile.parts` hands on at once.
MSF_PART = 1 << 20
NIL_STREAM = 0xFFFFFFFF
PDB_STREAM = 1
DBI_STREAM = 3
NAMES = "/names"
NAMES_SIGNATURE = 0xEFFEEFFE
PDB_VERSION = 20000404
DBI_VERSION = 19990903
DBI_HEADER = 64
MODULE_HEADER = 64
NO_STREAM = 0xFFFF
C13_SIGNATURE = 4

# Symbol record kinds (CodeView's SYM_ENUM_e).
S_END = 0x0006
S_THUNK32 = 0x1102
S_BLOCK32 = 0x1103
S_WITH32 = 0x1104
S_LDATA32 = 0x110C
S_GDATA32 = 0x110D
S_PUB32 = 0x110E
S_LPROC32 = 0x110F
S_GPROC32 = 0x1110
S_SEPCODE = 0x1132
S_SECTION = 0x1136
S_COFFGROUP = 0x1137
S_LPROC32_ID = 0x1146
S_GPROC32_ID = 0x1147
S_INLINESITE = 0x114D
S_INLINESITE_END = 0x114E
S_PROC_ID_END = 0x114F
S_LPROC32_DPC = 0x1155
S_LPROC32_DPC_ID = 0x1156
S_INLINESITE2 = 0x115D

PROCEDURES = frozenset((S_LPROC32, S_GPROC32, S_LPROC32_ID, S_GPROC32_ID, S_LPROC32_DPC,
                        S_LPROC32_DPC_ID))
SITES = frozenset((S_INLINESITE, S_INLINESITE2))
# Records that open a scope closed by an end record, besides the procedures and the sites.
OTHER_SCOPES = frozenset((S_THUNK32, S_BLOCK32, S_WITH32, S_SEPCODE))
SCOPE_ENDS = frozenset((S_END, S_PROC_ID_END, S_INLINESITE_END))
DATA = frozenset((S_LDATA32, S_GDATA32))

# The section contribution substream's versions, each with the bytes of one of its entries (the
# second adds the index of the input section in its object file).
SECTION_CONTRIBUTIONS_V60 = 0xEFFE0000 + 19970605
SECTION_CONTRIBUTIONS_V2 = 0xEFFE0000 + 20140516
CONTRIBUTION_ENTRY = {SECTION_CONTRIBUTIONS_V60: 28, SECTION_CONTRIBUTIONS_V2: 32}

# C13 subsection kinds (DEBUG_S_SUBSECTION_TYPE) and the flag that has a reader skip one.
DEBUG_S_LINES = 0xF2
DEBUG_S_FILECHKSMS = 0xF4
DEBUG_S_INLINEELINES = 0xF6
DEBUG_S_IGNORE = 0x80000000
CV_LINES_HAVE_COLUMNS = 0x0001
LINE_NUMBER_MASK = 0x00FFFFFF
INLINEE_SOURCE_LINE = 0x0
INLINEE_SOURCE_LINE_EXTRA_FILES = 0x1
# The lines a compiler writes for code of no line of source: LLVM's line 0, and the two values
# the format reserves for code a debugger steps into, or over, without a line.
NO_SOURCE_LINES = frozenset((0, 0xFEEFEE, 0xF00F00))

# Binary annotation opcodes (BinaryAnnotationsOpCode).
BA_INVALID = 0
BA_CODE_OFFSET = 1
BA_CHANGE_CODE_OFFSET_BASE = 2
BA_CHANGE_CODE_OFFSET = 3
BA_CHANGE_CODE_LENGTH = 4
BA_CHANGE_FILE = 5
BA_CHANGE_LINE_OFFSET = 6
BA_CHANGE_LINE_END_DELTA = 7
BA_CHANGE_RANGE_KIND = 8
BA_CHANGE_COLUMN_START = 9
BA_CHANGE_COLUMN_END_DELTA = 10
BA_CHANGE_CODE_OFFSET_AND_LINE_OFFSET = 11
BA_CHANGE_CODE_LENGTH_AND_CODE_OFFSET = 12
BA_CHANGE_COLUMN_END = 13
# The opcodes whose operand says nothing of where code lies or what file and line it has.
BA_SKIPPED = frozenset((BA_CHANGE_LINE_END_DELTA, BA_CHANGE_RANGE_KIND, BA_CHANGE_COLUMN_START,
                        BA_CHANGE_COLUMN_END_DELTA, BA_CHANGE_COLUMN_END))


class PdbError(ValueError):
    """A PDB this reader cannot read, with what was malformed."""


@dataclass(frozen=True)
class CodeLine:
    """A row of a procedure's line block: the offset it starts at in the block's code, the id of
    its file in its module (the offset of the file's checksum entry) and its line."""
    offset: int
    file: int
    line: int


@dataclass(frozen=True)
class LineBlock:
    """The line block of one function's code: where the code starts (segment and offset), its
    bytes, and every file block's rows in the order of their offsets."""
    segment: int
    offset: int
    size: int
    rows: tuple[CodeLine, ...]


@dataclass(frozen=True)
class SiteRange:
    """Code bytes [start, end) of an inline site, as offsets from the start of its procedure, with
    the file id and the line its annotations give them; the file is None when the module states no
    declaration for the inlinee and no annotation names a file."""
    start: int
    end: int
    file: int | None
    line: int


@dataclass(frozen=True)
class InlineSite:
    """A call inlined into a procedure: the index of the site it is nested in among the
    procedure's sites (-1 for a call inlined into the procedure itself), its depth (1 for such a
    call), the id of its inlined function, and the code ranges its annotations describe."""
    parent: int
    depth: int
    inlinee: int
    ranges: tuple[SiteRange, ...]


@dataclass(frozen=True)
class Procedure:
    """A function's record: its code's segment, offset and bytes, its name, and the calls inlined
    into it, in the order of their records (a site comes after the site it is nested in)."""
    segment: int
    offset: int
    size: int
    name: str
    sites: tuple[InlineSite, ...]


@dataclass(frozen=True)
class SectionRecord:
    """An output section, as the linker's module records it."""
    number: int
    rva: int
    size: int
    characteristics: int
    name: str


@dataclass(frozen=True)
class Group:
    """A group of the input sections of one name in an output section (segment), as the linker's
    module records it: its offset in the section and its bytes."""
    segment: int
    offset: int
    size: int
    characteristics: int
    name: str


@dataclass(frozen=True)
class DataSymbol:
    """A data record of a module's symbols: where the data is (segment and offset), its type
    index, its name, and whether the record is S_GDATA32 (a global) or S_LDATA32 (a static, of the
    module or of a function); a record nested in a procedure is kept with the module's others."""
    segment: int
    offset: int
    type: int
    name: str
    is_global: bool


@dataclass(frozen=True)
class Module:
    """One module of the DBI stream: its name and the object or library file it came from, its
    procedures, its line blocks by where their code starts, its file names by id, each inlined
    function's declared file id and line, the linker's section and group records when it is the
    linker's module, and its data records."""
    name: str
    object_file: str
    procedures: tuple[Procedure, ...]
    lines: Mapping[tuple[int, int], LineBlock]
    files: Mapping[int, str]
    inlinees: Mapping[int, tuple[int, int]]
    sections: tuple[SectionRecord, ...]
    groups: tuple[Group, ...]
    data: tuple[DataSymbol, ...]


@dataclass(frozen=True)
class Contribution:
    """A section contribution of the DBI stream: bytes [offset, offset + size) of output section
    `segment` that one input section put there, that input section's characteristics, and the
    module it came from: its index in the DBI module list, its name and its object or library
    file."""
    segment: int
    offset: int
    size: int
    characteristics: int
    module: int
    module_name: str
    object_file: str


@dataclass(frozen=True)
class Public:
    """A public symbol: where it is (segment and offset), its flags and its name as the linker
    knows it."""
    segment: int
    offset: int
    flags: int
    name: str


@dataclass(frozen=True)
class Pdb:
    guid: bytes
    age: int
    machine: int
    modules: tuple[Module, ...]
    publics: tuple[Public, ...]
    contributions: tuple[Contribution, ...]


class _Cursor:
    """Reads little-endian fields from `data` between `at` and `end`; a read past `end` is a
    PdbError that names `what`."""

    def __init__(self, data: bytes, what: str, at: int = 0, end: int | None = None) -> None:
        self.data = data
        self.what = what
        self.at = at
        self.end = len(data) if end is None else end
        if not 0 <= self.at <= self.end <= len(data):
            raise PdbError(f"{what} lies outside the bytes that hold it")

    def take(self, n: int) -> bytes:
        if n < 0 or self.at + n > self.end:
            raise PdbError(f"{self.what} ends inside a field it states")
        out = self.data[self.at:self.at + n]
        self.at += n
        return out

    def u8(self) -> int:
        return self.take(1)[0]

    def u16(self) -> int:
        return int.from_bytes(self.take(2), "little")

    def u32(self) -> int:
        return int.from_bytes(self.take(4), "little")

    def cstring(self) -> str:
        stop = self.data.find(b"\0", self.at, self.end)
        if stop < 0:
            raise PdbError(f"{self.what} holds a name with no terminating NUL")
        text = self.data[self.at:stop].decode("utf-8", "replace")
        self.at = stop + 1
        return text

    def align(self, n: int, origin: int = 0) -> None:
        self.at = min(self.at + (-(self.at - origin) % n), self.end)

    def left(self) -> int:
        return self.end - self.at


def _string_at(table: bytes, offset: int, what: str) -> str:
    if not 0 <= offset < len(table):
        raise PdbError(f"{what} points at offset {offset} of a string table of {len(table)} bytes")
    return _Cursor(table, what, offset).cstring()


# ── the container ──────────────────────────────────────────────────────────────────────────────


class MsfFile:
    """The streams of the MSF 7.00 container in `file`, by index, a nil stream empty. It holds the
    directory alone and reads a stream's blocks as they are asked for, since a library's symbols can be
    hundreds of megabytes; a container that is malformed is refused here, before a stream is read."""

    def __init__(self, file: BinaryIO) -> None:
        self._file = file
        held = file.seek(0, io.SEEK_END)
        file.seek(0)
        head = file.read(len(MSF_MAGIC) + 24)
        if len(head) < len(MSF_MAGIC) + 24 or head[:len(MSF_MAGIC)] != MSF_MAGIC:
            raise PdbError("not a PDB: no MSF 7.00 superblock")
        self._block, _free_map, self._blocks, directory_bytes, _unknown, map_at = struct.unpack_from(
            "<6I", head, len(MSF_MAGIC))
        if self._block not in MSF_BLOCK_SIZES:
            raise PdbError(f"not a PDB: a block size of {self._block} bytes")
        if self._blocks * self._block > held:
            raise PdbError(f"the superblock counts {self._blocks} blocks of {self._block} bytes and the file "
                           f"holds {held} bytes")
        needed = -(-directory_bytes // self._block)
        if needed * 4 > self._block:
            raise PdbError(f"the stream directory of {directory_bytes} bytes needs more than one block "
                           f"of block indices, which this reader does not follow")
        indices = struct.unpack_from(f"<{needed}I", self._read(map_at))
        cur = _Cursor(b"".join(map(self._read, indices))[:directory_bytes], "the stream directory")
        self._streams: list[tuple[int, tuple[int, ...]]] = []
        for size in [cur.u32() for _ in range(cur.u32())]:
            if size == NIL_STREAM:
                size = 0
            n = -(-size // self._block)
            listed = struct.unpack_from(f"<{n}I", cur.take(4 * n))
            self._held(max(listed, default=0))
            self._streams.append((size, listed))

    def __len__(self) -> int:
        return len(self._streams)

    def _held(self, index: int) -> int:
        if index >= self._blocks:
            raise PdbError(f"a block index {index} past the {self._blocks} blocks of the file")
        return index

    def _read(self, index: int) -> bytes:
        self._file.seek(self._held(index) * self._block)
        return self._file.read(self._block)

    def parts(self, stream: int) -> Iterator[bytes]:
        """The bytes of a stream in order, at most `MSF_PART` at a time: a text can lie
        across two of them."""
        left, listed = self._streams[stream]
        step = MSF_PART // self._block
        for at in range(0, len(listed), step):
            part = b"".join(map(self._read, listed[at:at + step]))[:left]
            left -= len(part)
            yield part


def msf_streams(data: bytes) -> list[bytes]:
    """Every stream of the MSF 7.00 container `data`, whole (`MsfFile`)."""
    held = MsfFile(io.BytesIO(data))
    return [b"".join(held.parts(stream)) for stream in range(len(held))]


def _information(stream: bytes) -> tuple[bytes, int, dict[str, int]]:
    """(GUID, age, the named streams by name) of the PDB information stream."""
    cur = _Cursor(stream, "the PDB information stream")
    cur.u32()
    cur.u32()
    age = cur.u32()
    guid = cur.take(16)
    strings = cur.take(cur.u32())
    present_count = cur.u32()
    cur.u32()
    present = [cur.u32() for _ in range(cur.u32())]
    for _ in range(cur.u32()):
        cur.u32()
    named: dict[str, int] = {}
    for word in present:
        for bit in range(32):
            if word >> bit & 1:
                key, value = cur.u32(), cur.u32()
                named[_string_at(strings, key, "the named stream map")] = value
    if len(named) != present_count:
        raise PdbError(f"the named stream map states {present_count} names and holds "
                       f"{len(named)}")
    return guid, age, named


def _names(stream: bytes) -> bytes:
    """The string buffer of /names."""
    cur = _Cursor(stream, NAMES)
    if cur.u32() != NAMES_SIGNATURE:
        raise PdbError(f"{NAMES} does not begin with its signature")
    cur.u32()
    return cur.take(cur.u32())


@dataclass(frozen=True)
class _ModuleRow:
    name: str
    object_file: str
    stream: int
    symbols: int
    c11: int
    c13: int


def _dbi(stream: bytes) -> tuple[int, int, list[_ModuleRow], list[Contribution]]:
    """(machine, the global symbol records' stream, each module's row, the section
    contributions) of the DBI stream."""
    if len(stream) < DBI_HEADER:
        raise PdbError("the DBI stream is shorter than its header")
    fields = struct.unpack_from("<iIIHHHHHHiiiiiIiiHHI", stream, 0)
    records, modules_size, contributions_size, machine = (fields[7], fields[9], fields[10],
                                                          fields[18])
    cur = _Cursor(stream, "the DBI stream's module list", DBI_HEADER, DBI_HEADER + modules_size)
    rows: list[_ModuleRow] = []
    while cur.left() > 0:
        start = cur.at
        cur.take(4 + 28 + 2)
        index = cur.u16()
        symbols, c11, c13 = cur.u32(), cur.u32(), cur.u32()
        cur.take(2 + 2 + 4 + 4 + 4)
        name = cur.cstring()
        object_file = cur.cstring()
        cur.align(4, DBI_HEADER)
        if cur.at - start < MODULE_HEADER:
            raise PdbError("a module row of the DBI stream is shorter than its header")
        rows.append(_ModuleRow(name, object_file, index, symbols, c11, c13))
    at = DBI_HEADER + modules_size
    return machine, records, rows, _contributions(stream, at, contributions_size, rows)


def _contributions(stream: bytes, at: int, size: int, rows: Sequence[_ModuleRow]
                   ) -> list[Contribution]:
    """The section contribution substream ([at, at + size) of the DBI stream), each entry with the
    name and the file of the module whose index it holds; a substream of no bytes holds none."""
    if size == 0:
        return []
    what = "the DBI stream's section contributions"
    cur = _Cursor(stream, what, at, at + size)
    version = cur.u32()
    entry = CONTRIBUTION_ENTRY.get(version)
    if entry is None:
        raise PdbError(f"{what} are of version {version:#x}, which the format does not define")
    out: list[Contribution] = []
    while cur.left() > 0:
        body = _Cursor(cur.take(entry), "a section contribution")
        segment = body.u16()
        body.take(2)
        offset, length, characteristics, module = body.u32(), body.u32(), body.u32(), body.u16()
        if module >= len(rows):
            raise PdbError(f"a section contribution names module {module} of {len(rows)}")
        row = rows[module]
        out.append(Contribution(segment, offset, length, characteristics, module, row.name,
                                row.object_file))
    return out


# ── a module ───────────────────────────────────────────────────────────────────────────────────


def _compressed(data: bytes, at: int) -> tuple[int, int]:
    """A compressed unsigned number of a binary annotation at `at`, and where the next begins."""
    if at >= len(data):
        raise PdbError("a binary annotation ends inside its operand")
    first = data[at]
    if first & 0x80 == 0:
        return first, at + 1
    if first & 0xC0 == 0x80:
        if at + 2 > len(data):
            raise PdbError("a binary annotation ends inside its operand")
        return (first & 0x3F) << 8 | data[at + 1], at + 2
    if first & 0xE0 == 0xC0:
        if at + 4 > len(data):
            raise PdbError("a binary annotation ends inside its operand")
        return ((first & 0x1F) << 24 | data[at + 1] << 16 | data[at + 2] << 8 | data[at + 3],
                at + 4)
    raise PdbError(f"a binary annotation's number begins with {first:#04x}, which encodes none")


def _signed(value: int) -> int:
    """A signed operand: its magnitude shifted left, its sign in the low bit."""
    return -(value >> 1) if value & 1 else value >> 1


def site_ranges(annotations: bytes, file: int | None, line: int) -> tuple[SiteRange, ...]:
    """The code ranges of an inline site's binary annotations, from the inlinee's declared `file`
    and `line`: an opcode that moves the code offset opens a range there with the file and line of
    that moment and ends the open one; a code length ends the open range that many bytes after its
    start; the first zero opcode (the record's padding) ends the annotations. A range no length
    and no later range ends is not kept."""
    ranges: list[list] = []
    offset = base = 0
    at = 0

    def open_range(length: int | None) -> None:
        start = base + offset
        if ranges and ranges[-1][1] is None:
            ranges[-1][1] = start
        ranges.append([start, None if length is None else start + length, file, line])

    while at < len(annotations):
        op, at = _compressed(annotations, at)
        if op == BA_INVALID:
            break
        if op == BA_CODE_OFFSET:
            offset, at = _compressed(annotations, at)
        elif op == BA_CHANGE_CODE_OFFSET_BASE:
            base, at = _compressed(annotations, at)
        elif op == BA_CHANGE_CODE_OFFSET:
            delta, at = _compressed(annotations, at)
            offset += delta
            open_range(None)
        elif op == BA_CHANGE_CODE_LENGTH:
            length, at = _compressed(annotations, at)
            if ranges and ranges[-1][1] is None:
                ranges[-1][1] = ranges[-1][0] + length
            offset += length
        elif op == BA_CHANGE_FILE:
            file, at = _compressed(annotations, at)
        elif op == BA_CHANGE_LINE_OFFSET:
            delta, at = _compressed(annotations, at)
            line += _signed(delta)
        elif op == BA_CHANGE_CODE_OFFSET_AND_LINE_OFFSET:
            both, at = _compressed(annotations, at)
            offset += both & 0xF
            line += _signed(both >> 4)
            open_range(None)
        elif op == BA_CHANGE_CODE_LENGTH_AND_CODE_OFFSET:
            length, at = _compressed(annotations, at)
            delta, at = _compressed(annotations, at)
            offset += delta
            open_range(length)
        elif op in BA_SKIPPED:
            _, at = _compressed(annotations, at)
        else:
            raise PdbError(f"binary annotation opcode {op}, which the format does not define")
    return tuple(SiteRange(start, end, f, n) for start, end, f, n in ranges
                 if end is not None and end > start)


def _subsections(data: bytes) -> list[tuple[int, bytes]]:
    """(kind, bytes) of each C13 subsection of a module, each starting at a 4-byte boundary."""
    out: list[tuple[int, bytes]] = []
    cur = _Cursor(data, "a module's C13 line information")
    while cur.left() >= 8:
        kind, size = cur.u32(), cur.u32()
        out.append((kind, cur.take(size)))
        cur.align(4)
    if cur.left():
        raise PdbError("a module's C13 line information ends inside a subsection header")
    return out


def _checksums(data: bytes) -> dict[int, int]:
    """Each file checksum entry's id (its offset in the subsection) -> its name's offset in
    /names."""
    cur = _Cursor(data, "a file checksum subsection")
    out: dict[int, int] = {}
    while cur.left() > 0:
        at = cur.at
        name = cur.u32()
        size = cur.u8()
        cur.u8()
        cur.take(size)
        cur.align(4)
        out[at] = name
    return out


def _line_block(data: bytes) -> LineBlock:
    """A line block subsection: where its code starts, its bytes, and the rows of all its file
    blocks sorted by offset (a stable sort: two rows at one offset keep their order)."""
    cur = _Cursor(data, "a line block subsection")
    offset, segment, flags, size = cur.u32(), cur.u16(), cur.u16(), cur.u32()
    rows: list[CodeLine] = []
    while cur.left() > 0:
        start = cur.at
        file, count, block = cur.u32(), cur.u32(), cur.u32()
        stated = 12 + 8 * count + (4 * count if flags & CV_LINES_HAVE_COLUMNS else 0)
        if block < stated:
            raise PdbError(f"a file block states {block} bytes for {count} rows that need {stated}")
        for _ in range(count):
            at, word = cur.u32(), cur.u32()
            rows.append(CodeLine(at, file, word & LINE_NUMBER_MASK))
        cur.at = start
        cur.take(block)
    rows.sort(key=lambda row: row.offset)
    return LineBlock(segment, offset, size, tuple(rows))


def _inlinee_lines(data: bytes) -> dict[int, tuple[int, int]]:
    """Each inlined function's id -> the file id and the line of its declaration."""
    cur = _Cursor(data, "an inlinee lines subsection")
    kind = cur.u32()
    if kind not in (INLINEE_SOURCE_LINE, INLINEE_SOURCE_LINE_EXTRA_FILES):
        raise PdbError(f"an inlinee lines subsection of kind {kind:#x}")
    out: dict[int, tuple[int, int]] = {}
    while cur.left() > 0:
        inlinee, file, line = cur.u32(), cur.u32(), cur.u32()
        if kind == INLINEE_SOURCE_LINE_EXTRA_FILES:
            cur.take(4 * cur.u32())
        out.setdefault(inlinee, (file, line))
    return out


def _symbols(data: bytes, end: int, inlinees: Mapping[int, tuple[int, int]], what: str
             ) -> tuple[list[Procedure], list[SectionRecord], list[Group], list[DataSymbol]]:
    """The procedures, the linker's section and group records and the data records of a module's
    symbols ([4, end) of its stream), each procedure with the inline sites nested in it."""
    cur = _Cursor(data, what, 4, end)
    procedures: list[Procedure] = []
    sections: list[SectionRecord] = []
    groups: list[Group] = []
    held: list[DataSymbol] = []
    # Each open scope: "procedure", "site" with the site's index, or "other".
    scopes: list[tuple[str, int]] = []
    head: tuple[int, int, int, str] | None = None
    sites: list[InlineSite] = []
    while cur.left() > 0:
        length = cur.u16()
        if length < 2:
            raise PdbError(f"{what} holds a record of {length} bytes")
        kind = cur.u16()
        body = _Cursor(cur.take(length - 2), f"a record of kind {kind:#06x} of {what}")
        if kind in PROCEDURES:
            if head is not None:
                raise PdbError(f"{what} opens a procedure inside a procedure")
            body.take(12)
            size = body.u32()
            body.take(12)
            offset, segment = body.u32(), body.u16()
            body.u8()
            head = (segment, offset, size, body.cstring())
            sites = []
            scopes.append(("procedure", -1))
        elif kind in SITES:
            if head is None:
                raise PdbError(f"{what} holds an inline site outside every procedure")
            body.take(8)
            inlinee = body.u32()
            if kind == S_INLINESITE2:
                body.u32()
            parents = [index for scope, index in scopes if scope == "site"]
            file, line = inlinees.get(inlinee, (None, 0))
            sites.append(InlineSite(parents[-1] if parents else -1, len(parents) + 1, inlinee,
                                    site_ranges(body.take(body.left()), file, line)))
            scopes.append(("site", len(sites) - 1))
        elif kind in OTHER_SCOPES:
            scopes.append(("other", -1))
        elif kind in SCOPE_ENDS:
            if not scopes:
                raise PdbError(f"{what} closes a scope it never opened")
            scope, _ = scopes.pop()
            if scope == "procedure" and head is not None:
                procedures.append(Procedure(*head, tuple(sites)))
                head = None
        elif kind == S_SECTION:
            number = body.u16()
            body.take(2)
            rva, size, characteristics = body.u32(), body.u32(), body.u32()
            sections.append(SectionRecord(number, rva, size, characteristics, body.cstring()))
        elif kind == S_COFFGROUP:
            size, characteristics, offset, segment = body.u32(), body.u32(), body.u32(), body.u16()
            groups.append(Group(segment, offset, size, characteristics, body.cstring()))
        elif kind in DATA:
            type_index, offset, segment = body.u32(), body.u32(), body.u16()
            held.append(DataSymbol(segment, offset, type_index, body.cstring(),
                                   kind == S_GDATA32))
    if scopes:
        raise PdbError(f"{what} leaves {len(scopes)} scope(s) open at its end")
    return procedures, sections, groups, held


def _module(stream: bytes, row: _ModuleRow, names: bytes) -> Module:
    what = f"the symbols of module {row.name}"
    if row.symbols + row.c11 + row.c13 > len(stream):
        raise PdbError(f"module {row.name} states more bytes than its stream holds")
    if row.symbols and (row.symbols < 4
                        or int.from_bytes(stream[:4], "little") != C13_SIGNATURE):
        raise PdbError(f"module {row.name}'s symbols are not of the C13 format")
    at = row.symbols + row.c11
    checksums: dict[int, int] = {}
    lines: dict[tuple[int, int], LineBlock] = {}
    inlinees: dict[int, tuple[int, int]] = {}
    for kind, data in _subsections(stream[at:at + row.c13]):
        if kind & DEBUG_S_IGNORE:
            continue
        if kind == DEBUG_S_FILECHKSMS:
            checksums.update(_checksums(data))
        elif kind == DEBUG_S_LINES:
            block = _line_block(data)
            lines.setdefault((block.segment, block.offset), block)
        elif kind == DEBUG_S_INLINEELINES:
            for inlinee, place in _inlinee_lines(data).items():
                inlinees.setdefault(inlinee, place)
    files = {file: _string_at(names, offset, f"a file of module {row.name}")
             for file, offset in checksums.items()}
    procedures, sections, groups, held = (_symbols(stream, row.symbols, inlinees, what)
                                          if row.symbols else ([], [], [], []))
    return Module(row.name, row.object_file, tuple(procedures), lines, files, inlinees,
                  tuple(sections), tuple(groups), tuple(held))


def _publics(stream: bytes) -> list[Public]:
    """The public symbols of the global symbol records."""
    cur = _Cursor(stream, "the global symbol records")
    out: list[Public] = []
    while cur.left() > 0:
        length = cur.u16()
        if length < 2:
            raise PdbError(f"the global symbol records hold a record of {length} bytes")
        kind = cur.u16()
        body = _Cursor(cur.take(length - 2), "a global symbol record")
        if kind == S_PUB32:
            flags, offset, segment = body.u32(), body.u32(), body.u16()
            out.append(Public(segment, offset, flags, body.cstring()))
    return out


def read_pdb(data: bytes) -> Pdb:
    """Every fact this module reads from the PDB `data` (module doc, "What is read")."""
    streams = msf_streams(data)
    if len(streams) <= DBI_STREAM:
        raise PdbError(f"a PDB of {len(streams)} streams, which has no DBI stream")
    guid, age, named = _information(streams[PDB_STREAM])
    index = named.get(NAMES)
    if index is None or index >= len(streams):
        raise PdbError(f"the PDB names no {NAMES} stream, which every file name is in")
    names = _names(streams[index])
    machine, records, rows, contributions = _dbi(streams[DBI_STREAM])
    modules: list[Module] = []
    for row in rows:
        if row.stream == NO_STREAM:
            continue
        if row.stream >= len(streams):
            raise PdbError(f"module {row.name} names stream {row.stream} of {len(streams)}")
        modules.append(_module(streams[row.stream], row, names))
    publics = (_publics(streams[records]) if records != NO_STREAM and records < len(streams)
               else [])
    return Pdb(guid, age, machine, tuple(modules), tuple(publics), tuple(contributions))


# ── the test builder ───────────────────────────────────────────────────────────────────────────


def compressed(value: int) -> bytes:
    """A binary annotation's compressed unsigned number."""
    if value < 0x80:
        return bytes((value,))
    if value < 0x4000:
        return bytes((0x80 | value >> 8, value & 0xFF))
    if value < 0x20000000:
        return bytes((0xC0 | value >> 24, value >> 16 & 0xFF, value >> 8 & 0xFF, value & 0xFF))
    raise ValueError(f"{value} has no compressed form")


def signed_operand(value: int) -> int:
    """A signed operand of a binary annotation, before it is compressed."""
    return (-value) << 1 | 1 if value < 0 else value << 1


def annotations(ops: Iterable[Sequence[int]]) -> bytes:
    """The binary annotations of `ops`, each an opcode and its operands (a signed one already
    through `signed_operand`)."""
    return b"".join(compressed(op[0]) + b"".join(compressed(v) for v in op[1:]) for op in ops)


def record(kind: int, body: bytes) -> bytes:
    """A symbol record of `kind` holding `body`, padded with zeros to a 4-byte boundary."""
    body = body + b"\0" * (-(len(body) + 4) % 4)
    return struct.pack("<HH", len(body) + 2, kind) + body


def procedure_record(segment: int, offset: int, size: int, name: str,
                     kind: int = S_GPROC32) -> bytes:
    return record(kind, struct.pack("<8IHB", 0, 0, 0, size, 0, size, 0, offset, segment, 0)
                  + name.encode() + b"\0")


def site_record(inlinee: int, ops: Iterable[Sequence[int]], kind: int = S_INLINESITE) -> bytes:
    invocations = struct.pack("<I", 1) if kind == S_INLINESITE2 else b""
    return record(kind, struct.pack("<3I", 0, 0, inlinee) + invocations + annotations(ops))


def section_record(number: int, rva: int, size: int, characteristics: int, name: str) -> bytes:
    return record(S_SECTION, struct.pack("<HBBIII", number, 12, 0, rva, size, characteristics)
                  + name.encode() + b"\0")


def group_record(segment: int, offset: int, size: int, characteristics: int, name: str) -> bytes:
    return record(S_COFFGROUP, struct.pack("<IIIH", size, characteristics, offset, segment)
                  + name.encode() + b"\0")


def data_record(segment: int, offset: int, name: str, type_index: int = 0,
                kind: int = S_GDATA32) -> bytes:
    return record(kind, struct.pack("<IIH", type_index, offset, segment) + name.encode() + b"\0")


def public_record(segment: int, offset: int, name: str, flags: int = 2) -> bytes:
    return record(S_PUB32, struct.pack("<IIH", flags, offset, segment) + name.encode() + b"\0")


def built_file_id(index: int) -> int:
    """The id `build_test_pdb` gives a module's file `index`: its checksum entries hold no
    checksum, so each is 8 bytes once aligned."""
    return 8 * index


@dataclass(frozen=True)
class ModuleSpec:
    """A module `build_test_pdb` writes: its name, its files (ids by `built_file_id`), its symbol
    records (the record helpers), its line blocks as (segment, offset, size, rows of (offset,
    file index, line)), its inlinee lines as (inlinee, file index, line), the object or library
    file it came from, its section contributions as (segment, offset, size, characteristics), and
    whether its row names no stream (`streamless`, which writes none of its symbols or lines)."""
    name: str
    files: tuple[str, ...] = ()
    symbols: tuple[bytes, ...] = ()
    lines: tuple[tuple[int, int, int, tuple[tuple[int, int, int], ...]], ...] = ()
    inlinees: tuple[tuple[int, int, int], ...] = ()
    object_file: str = ""
    contributions: tuple[tuple[int, int, int, int], ...] = ()
    streamless: bool = False


def _subsection(kind: int, data: bytes) -> bytes:
    return struct.pack("<II", kind, len(data)) + data + b"\0" * (-len(data) % 4)


def _module_stream(module: ModuleSpec, file_names: Mapping[str, int]) -> tuple[bytes, int, int]:
    """(stream, symbol bytes, C13 bytes) of a module `build_test_pdb` writes: its rows grouped
    into one file block per run of rows of one file."""
    symbols = struct.pack("<I", C13_SIGNATURE) + b"".join(module.symbols)
    c13 = b""
    if module.files:
        c13 += _subsection(DEBUG_S_FILECHKSMS, b"".join(
            struct.pack("<IBB", file_names[name], 0, 0) + b"\0\0" for name in module.files))
    for segment, offset, size, rows in module.lines:
        blocks = b""
        n = 0
        while n < len(rows):
            run = 0
            while n + run < len(rows) and rows[n + run][1] == rows[n][1]:
                run += 1
            same = rows[n:n + run]
            blocks += struct.pack("<III", built_file_id(rows[n][1]), run, 12 + 8 * run)
            blocks += b"".join(struct.pack("<II", at, line | 0x80000000) for at, _, line in same)
            n += run
        c13 += _subsection(DEBUG_S_LINES, struct.pack("<IHHI", offset, segment, 0, size) + blocks)
    if module.inlinees:
        c13 += _subsection(DEBUG_S_INLINEELINES, struct.pack("<I", INLINEE_SOURCE_LINE) + b"".join(
            struct.pack("<III", inlinee, built_file_id(index), line)
            for inlinee, index, line in module.inlinees))
    return symbols + c13, len(symbols), len(c13)


def msf_file(streams: Sequence[bytes | None], block: int = 512) -> bytes:
    """An MSF 7.00 container of `streams` (None for a nil stream): the superblock, two free block
    maps, each stream's blocks, the directory's blocks and the block that lists them."""
    blocks: list[bytes] = [b"", b"\0" * block, b"\0" * block]
    listed: list[list[int]] = []
    for stream in streams:
        data = stream or b""
        indices: list[int] = []
        for at in range(0, len(data), block):
            indices.append(len(blocks))
            blocks.append(data[at:at + block].ljust(block, b"\0"))
        listed.append(indices)
    directory = (struct.pack("<I", len(streams))
                 + b"".join(struct.pack("<I", NIL_STREAM if s is None else len(s)) for s in streams)
                 + b"".join(struct.pack(f"<{len(i)}I", *i) for i in listed))
    held: list[int] = []
    for at in range(0, len(directory), block):
        held.append(len(blocks))
        blocks.append(directory[at:at + block].ljust(block, b"\0"))
    map_at = len(blocks)
    blocks.append(struct.pack(f"<{len(held)}I", *held).ljust(block, b"\0"))
    blocks[0] = (MSF_MAGIC + struct.pack("<6I", block, 1, len(blocks), len(directory), 0, map_at)
                 ).ljust(block, b"\0")
    return b"".join(blocks)


def build_test_pdb(guid: bytes, age: int, machine: int, modules: Sequence[ModuleSpec],
                   publics: Sequence[bytes] = (), block: int = 512,
                   contribution_version: int = SECTION_CONTRIBUTIONS_V60) -> bytes:
    """A PDB of `modules` and of the public records `publics` (`public_record`), with the GUID, age
    and machine given: streams 0, 2 and 4 empty, 1 the information stream, 3 the DBI stream, 5
    /names, 6 the global symbol records, and each module's stream after them. The modules'
    section contributions, in the order of their sections and offsets, are a substream of
    `contribution_version` (an entry of 32 bytes for the second version, of 28 for any other),
    written only when a module states one."""
    table = b"\0"
    file_names: dict[str, int] = {}
    for name in sorted({name for module in modules for name in module.files}):
        file_names[name] = len(table)
        table += name.encode() + b"\0"
    names = struct.pack("<III", NAMES_SIGNATURE, 1, len(table)) + table + struct.pack("<I", 0)
    strings = NAMES.encode() + b"\0"
    information = (struct.pack("<III", PDB_VERSION, 0, age) + guid
                   + struct.pack("<I", len(strings)) + strings
                   + struct.pack("<7I", 1, 1, 1, 1, 0, 0, 5))
    streams: list[bytes] = []
    rows = b""
    for module in modules:
        if module.streamless:
            index, symbols, c13 = NO_STREAM, 0, 0
        else:
            stream, symbols, c13 = _module_stream(module, file_names)
            index = 7 + len(streams)
            streams.append(stream)
        row = (b"\0" * (4 + 28 + 2) + struct.pack("<HIII", index, symbols, 0, c13)
               + b"\0" * (2 + 2 + 4 + 4 + 4) + module.name.encode() + b"\0"
               + module.object_file.encode() + b"\0")
        rows += row + b"\0" * (-len(row) % 4)
    entries = sorted((segment, offset, n, size, characteristics)
                     for n, module in enumerate(modules)
                     for segment, offset, size, characteristics in module.contributions)
    extra = b"\0" * 4 if contribution_version == SECTION_CONTRIBUTIONS_V2 else b""
    contributions = (struct.pack("<I", contribution_version) + b"".join(
        struct.pack("<HHIIIHHII", segment, 0, offset, size, characteristics, n, 0, 0, 0) + extra
        for segment, offset, n, size, characteristics in entries) if entries else b"")
    dbi = struct.pack("<iIIHHHHHHiiiiiIiiHHI", -1, DBI_VERSION, age, NO_STREAM, 0, NO_STREAM, 0, 6,
                      0, len(rows), len(contributions), 0, 0, 0, 0, 0, 0, 0, machine,
                      0) + rows + contributions
    return msf_file([b"", information, b"", dbi, b"", names, b"".join(publics), *streams], block)
