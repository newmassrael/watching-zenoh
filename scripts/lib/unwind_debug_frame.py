#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the call frame information of a C library without unwind
tables, kept for a debugger in the library's debug file.

    unwind_debug_frame.py --selftest
    unwind_debug_frame.py --prove-debugger

## Why

The C library without `std` aborts on a panic, so nothing unwinds through it and its loaded image
carries no unwind table (docs/c-abi-size-diet.md T7). The frames are still described: the compiler
writes a frame description for every function it gives debug information, and a debugger, a
profiler's DWARF call graph and a crash reader walk the stack by them. A function that keeps a
personality routine needs an unwind table entry in LLVM's reading (`needsUnwindTableEntry`), and
rustc leaves one on functions whose landing pads were taken out, so a module that has one such
function writes the descriptions of all its functions to `.eh_frame`, not `.debug_frame`; the
prebuilt `core` and `alloc` carry theirs in `.eh_frame` too. No flag of a stable toolchain moves
them.

So the link routes every `.eh_frame` input section into `.wz_eh_frame`, an output section that is
not loaded, at address 0, and drops `.eh_frame_hdr` (`wz-capi-pico/link/discard-unwind-tables.ld`):
the loaded image is the one a discard of the tables gives, byte for byte. The package then moves
that section into the debug file as `.debug_frame` (`debug_frame_of`), the section a debugger reads
from a separate debug file (GDB reads no `.eh_frame` there), and the library ships without it.

## The conversion

An `.eh_frame` entry and a `.debug_frame` entry differ in two words: a CIE's id is 0 in one and
0xffffffff in the other, and an FDE's CIE pointer is the distance back from the pointer to its CIE
in one and the CIE's offset from the start of the section in the other. Every other byte is kept,
the augmentation and its pointer encodings with it: the section was linked at address 0, so a
pointer relative to its own place (`DW_EH_PE_pcrel`) reads the same address from the debug file's
section, which also lies at address 0, as long as each entry keeps its offset. The converted
entries therefore come first, and the descriptions the link wrote to `.debug_frame` itself (the C
compiled without unwind tables, the compiler's helpers) follow them, their CIE pointers moved by the
length put before them. What a debugger could not read the same way is refused, never passed over:
a 64-bit entry, a CIE version other than 1 or 3, an augmentation letter other than z, R, P, L and
S, a pointer encoding relative to anything but its own place, an FDE whose CIE pointer names no CIE
of the section, and bytes after the terminator that are not padding.

## The contract

`contract_findings` holds a shipped library and its debug file to what this buys: the library
carries no `.eh_frame`, `.eh_frame_hdr` or routed section, and the debug file's `.debug_frame` is
readable and covers every function of wz's own crates its symbol table names. `wz_package.py`
refuses a release-form C library that breaks it. `--prove-debugger` is the proof that a debugger
reads what the package writes: a probe library linked in the release form by GNU ld and by the
toolchain's lld, packaged by `wz_package.strip_debug`, walked by GDB from a stop to `main` with
its debug file, and, the control, not without it. It needs a C compiler and GDB, so it runs in a
lane of its own (scripts/run-ci.sh, `layer_c1uw_unwind_frames_in_the_debug_file`).
"""
from __future__ import annotations

import bisect
import os
import pathlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import elf_facts  # noqa: E402

#: The output section the link routes the unwind tables into.
ROUTED_SECTION = ".wz_eh_frame"
DEBUG_FRAME = ".debug_frame"
CIE_ID_EH = 0
CIE_ID_DEBUG = 0xFFFFFFFF
#: The letters of a CIE's augmentation string the conversion keeps, each read in its place.
AUGMENTATION_LETTERS = frozenset("zRPLS")
#: DW_EH_PE value formats: the size of each fixed one, None for a LEB128.
POINTER_FORMATS = {0x00: 8, 0x01: None, 0x02: 2, 0x03: 4, 0x04: 8, 0x09: None, 0x0A: 2, 0x0B: 4, 0x0C: 8}
SIGNED_FORMATS = frozenset({0x09, 0x0A, 0x0B, 0x0C})
DW_EH_PE_PCREL = 0x10
DW_EH_PE_INDIRECT = 0x80
DW_EH_PE_OMIT = 0xFF


class FrameError(Exception):
    """The section holds an entry the conversion does not keep readable."""


class Fde:
    __slots__ = ("offset", "pc_begin", "pc_range")

    def __init__(self, offset: int, pc_begin: int, pc_range: int) -> None:
        self.offset = offset
        self.pc_begin = pc_begin
        self.pc_range = pc_range


def _uleb(data: bytes, pos: int) -> tuple[int, int]:
    value = shift = 0
    while True:
        if pos >= len(data):
            raise FrameError("a LEB128 number runs past its entry")
        byte = data[pos]
        pos += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if not byte & 0x80:
            return value, pos


def _sleb(data: bytes, pos: int) -> tuple[int, int]:
    start = pos
    value, pos = _uleb(data, pos)
    bits = 7 * (pos - start)
    if data[pos - 1] & 0x40:
        value -= 1 << bits
    return value, pos


def _pointer(data: bytes, pos: int, encoding: int, base: int, what: str) -> tuple[int, int]:
    """The address a pointer of `encoding` at `pos` of `data` names, the section's offset 0 being
    address `base`, and the position after it."""
    form = encoding & 0x0F
    if form not in POINTER_FORMATS:
        raise FrameError(f"{what}: pointer format {form:#x} is not one the conversion reads")
    size = POINTER_FORMATS[form]
    if size is None:
        value, end = (_sleb if form in SIGNED_FORMATS else _uleb)(data, pos)
    else:
        if pos + size > len(data):
            raise FrameError(f"{what}: a pointer runs past its entry")
        code = {2: "h", 4: "i", 8: "q"}[size]
        value = struct.unpack_from("<" + (code if form in SIGNED_FORMATS else code.upper()), data, pos)[0]
        end = pos + size
    if encoding & DW_EH_PE_PCREL:
        value += base + pos
    return value & 0xFFFFFFFFFFFFFFFF, end


def _encoding(byte: int, what: str, may_omit: bool, may_indirect: bool) -> int:
    if byte == DW_EH_PE_OMIT:
        if not may_omit:
            raise FrameError(f"{what}: an omitted encoding where a pointer is required")
        return byte
    application = byte & 0x70
    if application not in (0x00, DW_EH_PE_PCREL):
        raise FrameError(f"{what}: encoding {byte:#x} is relative to a base the debug file does not hold")
    if byte & DW_EH_PE_INDIRECT and not may_indirect:
        raise FrameError(f"{what}: encoding {byte:#x} is indirect")
    if (byte & 0x0F) not in POINTER_FORMATS:
        raise FrameError(f"{what}: encoding {byte:#x} has a format the conversion does not read")
    return byte


def _cie(entry: bytes, offset: int, body: int, base: int) -> tuple[int, bool]:
    """The FDE pointer encoding of the CIE at `offset` (`entry` its bytes, `body` where its
    version is) and whether its FDEs carry augmentation data; refused when not readable."""
    what = f"the CIE at {offset:#x}"
    version = entry[body]
    if version not in (1, 3):
        raise FrameError(f"{what}: version {version}")
    end = entry.find(b"\x00", body + 1)
    if end < 0:
        raise FrameError(f"{what}: its augmentation string is not terminated")
    augmentation = entry[body + 1:end].decode("ascii", "replace")
    unknown = sorted(set(augmentation) - AUGMENTATION_LETTERS)
    if unknown or (augmentation and augmentation[0] != "z") or augmentation.count("z") > 1:
        raise FrameError(f"{what}: augmentation {augmentation!r} is not one the conversion reads")
    pos = end + 1
    _, pos = _uleb(entry, pos)  # code alignment
    _, pos = _sleb(entry, pos)  # data alignment
    if version == 1:
        pos += 1
    else:
        _, pos = _uleb(entry, pos)
    fde_encoding = 0x00
    if augmentation:
        length, pos = _uleb(entry, pos)
        stop = pos + length
        for letter in augmentation[1:]:
            if letter == "R":
                fde_encoding = _encoding(entry[pos], what, False, False)
                pos += 1
            elif letter == "L":
                _encoding(entry[pos], what, True, False)
                pos += 1
            elif letter == "P":
                personality = _encoding(entry[pos], what, False, True)
                _, pos = _pointer(entry, pos + 1, personality, base + offset, what)
        if pos > stop:
            raise FrameError(f"{what}: its augmentation data is longer than it states")
    return fde_encoding, bool(augmentation)


def entries(data: bytes, eh: bool) -> list[tuple[int, int, bool]]:
    """Each entry of a frame section as (offset, length of the whole entry, is a CIE), held to
    the format: `eh` for `.eh_frame` (CIE id 0, relative CIE pointers), else `.debug_frame`."""
    out = []
    pos = 0
    while pos < len(data):
        if pos + 4 > len(data):
            if any(data[pos:]):
                raise FrameError(f"{len(data) - pos} byte(s) at {pos:#x} are not an entry")
            break
        (length,) = struct.unpack_from("<I", data, pos)
        if length == 0:
            if eh:
                if any(data[pos:]):
                    raise FrameError(f"bytes after the terminator at {pos:#x} are not padding")
                break
            raise FrameError(f"an entry of length 0 at {pos:#x} in .debug_frame")
        if length == 0xFFFFFFFF:
            raise FrameError(f"the entry at {pos:#x} is a 64-bit one")
        if pos + 4 + length > len(data) or length < 4:
            raise FrameError(f"the entry at {pos:#x} runs past the section")
        (ident,) = struct.unpack_from("<I", data, pos + 4)
        out.append((pos, 4 + length, ident == (CIE_ID_EH if eh else CIE_ID_DEBUG)))
        pos += 4 + length
    return out


def frames(data: bytes, eh: bool) -> list[Fde]:
    """The FDEs of a frame section linked at address 0, each with the code it describes, every CIE
    and FDE held to what the conversion keeps readable (`entries`, `_cie`)."""
    listed = entries(data, eh)
    cies = {offset: _cie(data[offset:offset + size], offset, 8, 0) for offset, size, is_cie in listed if is_cie}
    out = []
    for offset, size, is_cie in listed:
        if is_cie:
            continue
        (pointer,) = struct.unpack_from("<I", data, offset + 4)
        cie = offset + 4 - pointer if eh else pointer
        if cie not in cies:
            raise FrameError(f"the FDE at {offset:#x} names no CIE (offset {cie:#x})")
        encoding, _ = cies[cie]
        entry = data[offset:offset + size]
        what = f"the FDE at {offset:#x}"
        pc_begin, pos = _pointer(entry, 8, encoding, offset, what)
        pc_range, _ = _pointer(entry, pos, encoding & 0x0F, offset, what)
        out.append(Fde(offset, pc_begin, pc_range))
    return out


def debug_frame_of(eh_frame: bytes, debug_frame: bytes = b"") -> tuple[bytes, list[Fde]]:
    """`eh_frame`, linked at address 0, as `.debug_frame` entries at the same offsets, followed by
    the entries of the `debug_frame` the link wrote, their CIE pointers moved past them; and the
    FDEs of the converted part with the code each describes."""
    fdes = frames(eh_frame, eh=True)
    frames(debug_frame, eh=False)
    out = bytearray()
    for offset, size, is_cie in entries(eh_frame, eh=True):
        entry = bytearray(eh_frame[offset:offset + size])
        if is_cie:
            struct.pack_into("<I", entry, 4, CIE_ID_DEBUG)
        else:
            (back,) = struct.unpack_from("<I", entry, 4)
            struct.pack_into("<I", entry, 4, offset + 4 - back)
        out += entry
    moved = len(out)
    for offset, size, is_cie in entries(debug_frame, eh=False):
        entry = bytearray(debug_frame[offset:offset + size])
        if not is_cie:
            (cie,) = struct.unpack_from("<I", entry, 4)
            struct.pack_into("<I", entry, 4, cie + moved)
        out += entry
    return bytes(out), fdes


def section_of(data: bytes, name: str) -> bytes | None:
    """The bytes of the section `name` of an ELF, None when it has none."""
    found = next((s for s in elf_facts.sections(data) if s.name == name), None)
    return None if found is None else elf_facts.section_bytes(data, found)


def debug_frame_for(built: bytes) -> bytes | None:
    """The `.debug_frame` the debug file of `built` carries: its routed unwind tables converted,
    then the frame descriptions its link wrote; None for a file whose link routed none."""
    routed = section_of(built, ROUTED_SECTION)
    if routed is None:
        return None
    return debug_frame_of(routed, section_of(built, DEBUG_FRAME) or b"")[0]


#: A crate root of a Rust symbol, legacy (`_ZN<len><name>`) or v0 (`C[s<disambiguator>_]<len><name>`).
CRATE_ROOT = re.compile(r"(?:^_ZN|C(?:s[0-9A-Za-z]*_)?)(\d+)")
#: The crates of wz's own: a function of one is a function the debug file describes.
OWN_CRATE = re.compile(r"^(wz|sce)_")
SHT_SYMTAB = 2
STT_FUNC = 2
SHF_EXECINSTR = 0x4


def names_own_crate(symbol: str) -> bool:
    """Whether a mangled Rust symbol names a crate of wz's own in any of its paths."""
    for match in CRATE_ROOT.finditer(symbol):
        name = symbol[match.end():match.end() + int(match.group(1))]
        if OWN_CRATE.match(name):
            return True
    return False


def own_functions(data: bytes, wanted=names_own_crate) -> list[tuple[str, int]]:
    """(name, address) of each function `wanted` takes (by default, of a crate of wz's own) in the
    symbol table of a 64-bit little-endian ELF that has one, defined in an executable section with
    a size."""
    secs = elf_facts.sections(data)
    table = next((s for s in secs if s.kind == SHT_SYMTAB), None)
    if table is None:
        return []
    names = elf_facts.section_bytes(data, secs[table.link])
    body = elf_facts.section_bytes(data, table)
    out = []
    for pos in range(0, len(body) - 23, 24):
        name_off, info, _, shndx, value, size = struct.unpack_from("<IBBHQQ", body, pos)
        if info & 0xF != STT_FUNC or size == 0 or not 0 < shndx < len(secs):
            continue
        if not secs[shndx].flags & SHF_EXECINSTR:
            continue
        end = names.find(b"\x00", name_off)
        name = names[name_off:end].decode("utf-8", "replace")
        if wanted(name):
            out.append((name, value))
    return out


def uncovered(functions: list[tuple[str, int]], described: list[Fde]) -> list[str]:
    """The names of `functions` whose address no FDE of `described` covers."""
    spans = sorted((f.pc_begin, f.pc_begin + f.pc_range) for f in described)
    starts = [s for s, _ in spans]
    missing = []
    for name, address in functions:
        i = bisect.bisect_right(starts, address) - 1
        if i < 0 or not spans[i][0] <= address < spans[i][1]:
            missing.append(name)
    return missing


def contract_findings(shipped: bytes, debug: bytes, wanted=names_own_crate) -> list[str]:
    """What a library shipped without unwind tables and its debug file break of their contract:
    the library loads no unwind table and carries no routed one, and the debug file describes the
    frames of every function of wz's own crates in a `.debug_frame` a debugger reads."""
    found = []
    for section in elf_facts.sections(shipped):
        if section.name in (".eh_frame", ".eh_frame_hdr", ROUTED_SECTION) and section.size:
            found.append(f"the shipped library carries {section.name} ({section.size} bytes)")
    frame = section_of(debug, DEBUG_FRAME)
    if not frame:
        return found + ["the debug file has no .debug_frame"]
    try:
        described = frames(frame, eh=False)
    except FrameError as e:
        return found + [f"the debug file's .debug_frame is not readable: {e}"]
    functions = own_functions(debug, wanted)
    if not functions:
        return found + ["the debug file names no function it should describe"]
    missing = uncovered(functions, described)
    if missing:
        found.append(f"{len(missing)} of {len(functions)} function(s) have no frame "
                     f"description in the debug file, {', '.join(missing[:3])} among them")
    return found


ROOT = pathlib.Path(__file__).resolve().parents[2]
#: The link script of the release form, the one the library is linked with.
LINK_SCRIPT = ROOT / "crates" / "wz-capi-pico" / "link" / "discard-unwind-tables.ld"
#: A library whose frames a debugger can walk only by their descriptions: no frame pointer, and
#: each function moves the stack pointer by its own amount.
PROBE_LIBRARY = r"""
#include <signal.h>
#include <string.h>
__attribute__((noinline)) void stop_here(volatile char *p) { p[0] = 1; raise(SIGTRAP); }
__attribute__((noinline)) int f1(int n) { volatile char b[600]; memset((char *)b, n, sizeof b); stop_here(b); return b[3] + n; }
__attribute__((noinline)) int f2(int n) { volatile char b[300]; b[0] = n; return f1(n + b[0]) * 3; }
__attribute__((noinline)) int f3(int n) { volatile long b[90]; b[1] = n; return f2((int)b[1]) + 1; }
"""
PROBE_PROGRAM = "int f3(int);\nint main(void) { return f3(2) == 0; }\n"
#: The frames a walk from the stop reads, innermost first.
PROBE_FRAMES = ("stop_here", "f1", "f2", "f3", "main")
FRAME_LINE = re.compile(r"^#\d+\s+(?:0x[0-9a-f]+ in )?([A-Za-z_][A-Za-z0-9_]*)")


def _run(argv: list[str], cwd: pathlib.Path, env: dict[str, str] | None = None) -> str:
    proc = subprocess.run(argv, cwd=cwd, capture_output=True, text=True, env=env)
    if proc.returncode != 0:
        raise RuntimeError(f"{' '.join(argv)} failed ({proc.returncode}): {proc.stdout[-400:]}{proc.stderr[-400:]}")
    return proc.stdout


def _backtrace(program: pathlib.Path, debug_dir: pathlib.Path) -> list[str]:
    """The functions of the frames GDB walks from the probe's stop, with the debug files of
    `debug_dir` and no others."""
    env = dict(os.environ, LC_ALL="C")
    proc = subprocess.run(["gdb", "-nx", "-batch", "-iex", "set debuginfod enabled off",
                           "-iex", f"set debug-file-directory {debug_dir}", "-ex", "run", "-ex", "bt",
                           str(program)], cwd=program.parent, capture_output=True, text=True, env=env)
    return [m.group(1) for m in (FRAME_LINE.match(line) for line in proc.stdout.splitlines()) if m]


def _walks_to_main(names: list[str]) -> bool:
    if PROBE_FRAMES[0] not in names:
        return False
    start = names.index(PROBE_FRAMES[0])
    return tuple(names[start:start + len(PROBE_FRAMES)]) == PROBE_FRAMES


def prove_debugger() -> int:
    """Link a probe library in the release form by GNU ld and by the toolchain's lld, package it
    as the C library is packaged (`wz_package.strip_debug`), and hold the result to the contract
    (`contract_findings` on the probe's functions) and to GDB: with the debug file it walks from the
    stop to `main`; without it, the control, it does not."""
    import wz_package
    objcopy = wz_package.toolchain_objcopy()
    sysroot = _run(["rustc", "--print", "sysroot"], ROOT / "crates").strip()
    host = next(line.split(":", 1)[1].strip() for line in _run(["rustc", "-vV"], ROOT / "crates").splitlines()
                if line.startswith("host:"))
    lld_dir = pathlib.Path(sysroot) / "lib" / "rustlib" / host / "bin" / "gcc-ld"
    probe_functions = set(PROBE_FRAMES[:-1])
    failures = []
    for linker, link_args in (("bfd", ["-fuse-ld=bfd"]), ("lld", ["-B", str(lld_dir), "-fuse-ld=lld"])):
        with tempfile.TemporaryDirectory() as tmp:
            work = pathlib.Path(tmp)
            for sub in ("built", "ship", "debug", "none"):
                (work / sub).mkdir()
            (work / "lib.c").write_text(PROBE_LIBRARY, encoding="utf-8")
            (work / "main.c").write_text(PROBE_PROGRAM, encoding="utf-8")
            _run(["cc", "-O2", "-g", "-fPIC", "-fomit-frame-pointer", "-fasynchronous-unwind-tables",
                  "-c", "lib.c", "-o", "lib.o"], work)
            built = work / "built" / "libt.so"
            _run(["cc", "-shared", *link_args, "-Wl,--build-id", f"-Wl,-T,{LINK_SCRIPT}", "-o", str(built),
                  "lib.o"], work)
            shipped = work / "ship" / "libt.so"
            debug = work / "built" / "libt.so.debug"
            wz_package.strip_debug(built, shipped, debug, objcopy, strip_all=True)
            findings = contract_findings(shipped.read_bytes(), debug.read_bytes(),
                                         wanted=lambda name: name in probe_functions)
            build_id = next((n.desc.hex() for n in elf_facts.notes(shipped.read_bytes())
                             if n.owner == "GNU" and n.kind == 3), None)
            if build_id is None:
                findings.append("the shipped probe library has no build id")
            else:
                placed = work / "debug" / ".build-id" / build_id[:2] / f"{build_id[2:]}.debug"
                placed.parent.mkdir(parents=True)
                shutil.copyfile(debug, placed)
            _run(["cc", "-g", "-o", str(work / "ship" / "main"), "main.c", "-L", str(work / "ship"), "-lt",
                  "-Wl,-rpath,$ORIGIN"], work)
            walked = _backtrace(work / "ship" / "main", work / "debug")
            control = _backtrace(work / "ship" / "main", work / "none")
            if not _walks_to_main(walked):
                findings.append(f"GDB with the debug file walked {walked}, not {list(PROBE_FRAMES)}")
            if "f1" not in control or "main" in control:
                findings.append(f"the control without the debug file walked {control}: it should "
                                "reach the frame it stopped in and stop short of main")
            for finding in findings:
                failures.append(f"{linker}: {finding}")
            print(f"  unwind-debug-frame: {linker}: with the debug file {' > '.join(walked)}; "
                  f"without it {' > '.join(control)}")
    for failure in failures:
        print(f"  unwind-debug-frame FAIL: {failure}", file=sys.stderr)
    return 1 if failures else 0


def _cie_bytes(augmentation: bytes, data: bytes = b"", eh: bool = True, version: int = 1) -> bytes:
    """A CIE for the selftest: code alignment 1, data alignment -8, return address 16."""
    body = struct.pack("<I", CIE_ID_EH if eh else CIE_ID_DEBUG) + bytes([version]) + augmentation + b"\x00"
    body += b"\x01\x78\x10"
    if augmentation:
        body += bytes([len(data)]) + data
    body += b"\x0c\x07\x08\x90\x01"  # def_cfa rsp+8, offset r16
    body += b"\x00" * (-(len(body) + 4) % 8)
    return struct.pack("<I", len(body)) + body


def _fde_bytes(here: int, cie: int, pc: int, size: int, pcrel: bool = True, eh: bool = True,
               aug: bool = True) -> bytes:
    pointer = (cie if not eh else here + 4 - cie)
    begin = pc - (here + 8) if pcrel else pc
    body = struct.pack("<I", pointer) + (struct.pack("<iI", begin, size) if pcrel else struct.pack("<QQ", begin, size))
    if aug:
        body += b"\x00"
    body += b"\x00" * (-(len(body) + 4) % 8)
    return struct.pack("<I", len(body)) + body


def selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  unwind-debug-frame selftest FAIL: {name}", file=sys.stderr)

    def refused(why: str, eh: bytes, debug: bytes = b"") -> bool:
        try:
            debug_frame_of(eh, debug)
        except FrameError as e:
            return why in str(e)
        return False

    zr = _cie_bytes(b"zR", b"\x1b")
    eh = zr + _fde_bytes(len(zr), 0, 0x1000, 0x40)
    second = len(eh)
    eh += _fde_bytes(second, 0, 0x1100, 0x20) + b"\x00" * 4
    converted, fdes = debug_frame_of(eh)
    expect("a CIE's id becomes the .debug_frame one", struct.unpack_from("<I", converted, 4)[0] == CIE_ID_DEBUG)
    expect("an FDE's CIE pointer becomes the CIE's offset from the start",
           struct.unpack_from("<I", converted, len(zr) + 4)[0] == 0
           and struct.unpack_from("<I", converted, second + 4)[0] == 0)
    expect("every other byte stays at its offset, the terminator left out",
           len(converted) == len(eh) - 4
           and all(converted[o + 8:o + s] == eh[o + 8:o + s] for o, s, _ in entries(eh, eh=True)))
    expect("each FDE's code is read through its CIE's pcrel encoding",
           [(f.pc_begin, f.pc_range) for f in fdes] == [(0x1000, 0x40), (0x1100, 0x20)])
    expect("padding after the terminator is passed, other bytes after it are refused",
           debug_frame_of(eh + b"\x00" * 8)[0] == converted
           and refused("not padding", eh + b"\x01\x00\x00\x00"))
    expect("a section that ends without a terminator is read to its end",
           debug_frame_of(eh[:-4])[0] == converted)
    personality = b"\x9b" + struct.pack("<i", 0x200)
    zplr = _cie_bytes(b"zPLR", personality + b"\x1b\x1b")
    with_lsda = zplr + _fde_bytes(len(zplr), 0, 0x2000, 0x10, aug=False)
    expect("a CIE with a personality and an LSDA, pcrel and indirect, is kept",
           [(f.pc_begin, f.pc_range) for f in debug_frame_of(with_lsda)[1]] == [(0x2000, 0x10)])
    expect("an augmentation letter the conversion does not know is refused",
           refused("augmentation 'zRB'", _cie_bytes(b"zRB", b"\x1b")))
    expect("an augmentation without its leading z is refused", refused("augmentation 'R'", _cie_bytes(b"R")))
    expect("the GCC 'eh' augmentation is refused", refused("augmentation 'eh'", _cie_bytes(b"eh")))
    expect("a pointer relative to a data or text base is refused",
           refused("relative to a base", _cie_bytes(b"zR", b"\x3b"))
           and refused("relative to a base", _cie_bytes(b"zR", b"\x2b")))
    expect("an indirect FDE encoding is refused", refused("is indirect", _cie_bytes(b"zR", b"\x9b")))
    expect("a CIE version other than 1 or 3 is refused", refused("version 4", _cie_bytes(b"zR", b"\x1b", version=4)))
    expect("a version 3 CIE is read", debug_frame_of(_cie_bytes(b"zR", b"\x1b", version=3))[0] != b"")
    expect("an FDE whose CIE pointer names no CIE is refused",
           refused("names no CIE", zr + _fde_bytes(len(zr), 4, 0x1000, 0x40)))
    expect("a 64-bit entry is refused", refused("64-bit", b"\xff\xff\xff\xff" + b"\x00" * 12))
    expect("an entry that runs past the section is refused", refused("runs past", eh[:len(zr) + 6]))
    linked = _cie_bytes(b"", eh=False)
    linked += _fde_bytes(len(linked), 0, 0x3000, 0x8, pcrel=False, eh=False, aug=False)
    merged, _ = debug_frame_of(eh, linked)
    expect("the link's own .debug_frame follows, its CIE pointers moved past the converted part",
           merged[:len(converted)] == converted
           and struct.unpack_from("<I", merged, len(converted) + len(_cie_bytes(b"", eh=False)) + 4)[0]
           == len(converted)
           and entries(merged, eh=False)[-1][2] is False)
    expect("a .debug_frame FDE that names no CIE is refused",
           refused("names no CIE", eh, _cie_bytes(b"", eh=False)
                   + _fde_bytes(24, 8, 0x3000, 8, pcrel=False, eh=False, aug=False)))
    expect("a Rust symbol names a crate of wz's own by its crate root, v0 or legacy",
           names_own_crate("_RNvCs2K89lUAp4vs_16wz_keyexpr_match15keyexpr_matches")
           and names_own_crate("_RNvMs_Cs1a_15wz_session_coreNtB4_4Lane4push")
           and names_own_crate("_ZN15wz_session_core4send4push17h0123456789abcdefE")
           and names_own_crate("_RINvNtCs1_4core3ptr13drop_in_placeNtCs2_9wz_codecs3KeyEB4_")
           and not names_own_crate("_RNvNtCs1_4core3fmt5write")
           and not names_own_crate("_RNvCs1_5wzabc3foo")
           and not names_own_crate("mbedtls_ssl_read"))
    probe = [Fde(0, 0x1000, 0x40), Fde(0, 0x1100, 0x20)]
    expect("a function is described when an FDE covers its address",
           uncovered([("a", 0x1000), ("b", 0x103F), ("c", 0x1110)], probe) == []
           and uncovered([("d", 0x1040), ("e", 0x0FFF), ("f", 0x1120)], probe) == ["d", "e", "f"]
           and uncovered([("g", 0x10)], []) == ["g"])
    plain = elf_facts.build_elf([(".text", 1, b"\x90" * 16, None)])
    loaded = elf_facts.build_elf([(".eh_frame", 1, eh, None)])
    routed = elf_facts.build_elf([(ROUTED_SECTION, 1, eh, None)])
    expect("a shipped library that loads or carries unwind tables breaks the contract",
           any(".eh_frame (" in f for f in contract_findings(loaded, plain))
           and any(ROUTED_SECTION in f for f in contract_findings(routed, plain))
           and not any("shipped" in f for f in contract_findings(plain, plain)))
    expect("a debug file without a readable .debug_frame breaks the contract",
           contract_findings(plain, plain) == ["the debug file has no .debug_frame"]
           and "not readable" in contract_findings(plain, elf_facts.build_elf(
               [(DEBUG_FRAME, 1, b"\xff\xff\xff\xff" + b"\x00" * 12, None)]))[0])
    expect("a debug file whose .debug_frame reads but names no function to describe breaks it",
           contract_findings(plain, elf_facts.build_elf([(DEBUG_FRAME, 1, converted, None)]))
           == ["the debug file names no function it should describe"])
    expect("the debugger's walk reaches main only through every probe frame in order",
           _walks_to_main(["raise", "stop_here", "f1", "f2", "f3", "main"])
           and not _walks_to_main(["raise", "f1", "??", "??"])
           and not _walks_to_main(["stop_here", "f1", "f3", "main"]))
    print(f"  unwind-debug-frame selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--prove-debugger"]:
        return prove_debugger()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
