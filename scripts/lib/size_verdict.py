#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the size verdict of one image (`scripts/size-verdict.sh`): its
flash and its static RAM, read off the sections of the shipped library at a base and at a head,
with the defined symbols that moved as the attribution of the move.

## Why sections and not symbols

A symbol's bytes are what the library names. Bytes no symbol names are counted by no sum of
symbols: a literal the compiler merged into `.rodata` or left as a local `.L` constant. When such
a literal is moved into a table the code names, its bytes appear under the table's symbol while
the image is the same size, and a sum of symbols reads that as growth (and the opposite move as a
shrink). Measured on the merge `65d49bbf7b`: the sum of the symbols of each of the three images
grew by 1,109, `ENCODING_NAMES` alone by 860, strings that had no name before; the sections moved
by `.text` +240, `.rodata` +104 and `.data.rel.ro` -848, -504 in all. The sections are the
image; the symbols only say where its bytes are.

## What is judged

Each allocated section of the library is one part, by its flags, type and name (`part`):

- `text`: what executes (SHF_EXECINSTR);
- `rodata`: `.rodata` and its pieces;
- `data.rel.ro`: tables that hold addresses, constant once loaded;
- `data`: written data that has an initial image (`.data` and its pieces, `.tdata`);
- `bss`: written data that has none (SHT_NOBITS);
- `other`: every other allocated section: unwind tables, the tables of the dynamic linker,
  the GOT, the init arrays.

FLASH is text + rodata + data.rel.ro + data, and RAM is data + bss. An image grew when its flash or
its RAM grew. `other` is printed and not judged: it is what a host shared library carries for its
loader and its unwinder, which the device images these libraries stand for do not.

## The receipt

What one build of an image prints and `scripts/size-verdict.sh` keeps: one `RSEC <line>` for each
line of `readelf -SW` of the library, one `SYM <size> <kind> <name>` for each defined symbol of
`nm -S -C --defined-only` (kinds tTrRdDbB), and `FP <key> <value>` lines, the fingerprint of the
machine that built it. The section lines are kept as readelf writes them and read here, so the
program a build runs, which is the measured tree's, holds no reader of its own.

## Only images of one fingerprint compare

The same tree built on two machines is not always the same image: one pair of builds of one
source, one on a workstation and one on a build machine, read `.text` +16 and `.rodata` -8 with
every symbol the same size. A difference of where it was built is no change of the tree, and
judging it as one is wrong both ways. So a receipt names what wrote the image: the compiler
(`rustc -vV`), the linkers and the C driver (`ld.bfd`, `ld`, `cc`, each `--version`), the C
library (`getconf GNU_LIBC_VERSION`), the digest of each start file and static library the C
driver links into a shared library (`crt`), the linker cargo was pointed at (`linker`), and the
digest of the library's `.comment`, where its compiler and linker name themselves. Two receipts
whose fingerprints differ in any line are not compared: exit 2, with the lines that differ.

## Filed by the tools that built them

A receipt is filed as `<tree>/<image>.<key>.<form>`, the key that of its tools (`tools_key`:
`build_tools.key` of its fingerprint, `comment` left out, which is read off the image). A tree
measured once is read, never built again, only by the tools that measured it: when a machine's C
driver, linker, start files or Rust compiler move, the receipts kept from the old tools are of
another key, a verdict finds no base and head of one key (`pair`), and the side it lacks is
built again by itself (`scripts/size-verdict.sh`). A receipt also names the machine that built
it (`HOST`, bx's name of it), so the side built again is built where the other was.

## Modes

- `compare --label L --diff FILE BASE HEAD`: print the verdict of one image from two receipts,
  write the symbols that moved to FILE (`<delta>TAB<kind> <name>`, largest first); exit 0 when
  neither flash nor RAM grew, 1 when one grew, 2 when a receipt cannot be read or the two were
  built by machines of different fingerprints.
- `key RECEIPT`: the key of the tools that built it, the name it is filed under.
- `pair --form F BASE_DIR HEAD_DIR IMAGE`: the base's and the head's receipts of one key, the
  newest head's first, a line each; exit 1 when the two trees share no tools, naming the lines the
  newest receipts of the two differ in.
- `host --form F DIR IMAGE`: the machine that built the newest receipt of IMAGE in DIR, or "".
- `--selftest`: the verdict of synthetic receipts, a literal moved into a named table among them.
"""

from __future__ import annotations

import argparse
import contextlib
import io
import os
import re
import sys
import tempfile
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_tools  # noqa: E402  (the key of a machine's tools, one definition)

#: The parts flash and RAM are made of, in the order they are printed.
FLASH = ("text", "rodata", "data.rel.ro", "data")
RAM = ("data", "bss")
PARTS = ("text", "rodata", "data.rel.ro", "data", "bss", "other")
#: The symbols of a library the verdict lists, the kinds `nm` gives code, constants and data.
SYMBOL_KINDS = frozenset("tTrRdDbB")
SHOWN = 5


class Unreadable(Exception):
    """A receipt that holds no section or no symbol, or a line that is not what a build prints."""


def part(name: str, kind: str, flags: str) -> str | None:
    """The part a section of `name`, of the section type `kind` and `flags` (readelf's letters),
    counts in; `None` for one the loader does not place (not SHF_ALLOC)."""
    if "A" not in flags:
        return None
    if "X" in flags:
        return "text"
    if kind == "NOBITS":
        return "bss"
    if name.startswith(".data.rel.ro"):
        return "data.rel.ro"
    if name.startswith(".rodata"):
        return "rodata"
    if name in (".data", ".tdata") or name.startswith(".data."):
        return "data"
    return "other"


def section_line(line: str) -> tuple[str, str, int, str] | None:
    """One line of `readelf -SW`: its name, type, size and flags; `None` for the null section and
    for a line that is not a section's."""
    head, sep, rest = line.partition("]")
    if not sep or not head.strip().startswith("[") or not head.strip()[1:].strip().isdigit():
        return None
    t = rest.split()
    # name type address offset size es [flags] link info align; the null section has no name.
    if len(t) == 10:
        name, kind, size, flags = t[0], t[1], t[4], t[6]
    elif len(t) == 9:
        name, kind, size, flags = t[0], t[1], t[4], ""
    else:
        return None
    try:
        return name, kind, int(size, 16), flags
    except ValueError as err:
        raise Unreadable(f"a section's size is not hex: {line.strip()!r}") from err


class Receipt:
    """One image's receipt: the bytes of each part and each defined symbol's."""

    def __init__(self, text: str, what: str) -> None:
        self.parts: dict[str, int] = {p: 0 for p in PARTS}
        self.symbols: dict[str, int] = defaultdict(int)
        self.fingerprint: dict[str, list[str]] = defaultdict(list)
        self.host = ""
        sections = symbols = 0
        for line in text.splitlines():
            if line.startswith("HOST "):
                self.host = line[5:].strip()
                continue
            if line.startswith("FP "):
                key, _, value = line[3:].partition(" ")
                self.fingerprint[key].append(value)
                continue
            if line.startswith("RSEC "):
                got = section_line(line[5:])
                if got is None:
                    continue
                name, kind, size, flags = got
                where = part(name, kind, flags)
                if where is not None:
                    self.parts[where] += size
                    sections += 1
            elif line.startswith("SYM "):
                p = line.split(None, 3)
                if len(p) != 4 or not p[1].isdigit():
                    raise Unreadable(f"{what}: a symbol line is not `SYM <size> <kind> <name>`: {line!r}")
                if p[2] in SYMBOL_KINDS:
                    self.symbols[f"{p[2]} {p[3]}"] += int(p[1])
                    symbols += 1
        if not sections:
            raise Unreadable(f"{what}: no allocated section (a receipt of the symbols alone is an old "
                             "one, which the verdict no longer reads)")
        if not symbols:
            raise Unreadable(f"{what}: no symbol")
        if not self.fingerprint:
            raise Unreadable(f"{what}: no fingerprint of the machine that built it (a receipt of an "
                             "older form, which the verdict no longer reads)")

    def flash(self) -> int:
        return sum(self.parts[p] for p in FLASH)

    def ram(self) -> int:
        return sum(self.parts[p] for p in RAM)

    def symbol_sum(self) -> int:
        return sum(self.symbols.values())


def moved_symbols(base: Receipt, head: Receipt) -> list[tuple[int, str]]:
    """Each symbol whose bytes moved, with the move, largest growth first."""
    moved = [(head.symbols.get(k, 0) - v, k) for k, v in base.symbols.items()
             if head.symbols.get(k, 0) != v]
    moved += [(v, k) for k, v in head.symbols.items() if k not in base.symbols]
    return sorted(moved, key=lambda m: (-m[0], m[1]))


#: The fingerprint lines that name no tool: `comment` is read off the image, so it keys nothing.
NOT_A_TOOL = frozenset({"comment"})
#: A filed receipt's name: `<image>.<key of its tools>.<form>`.
FILED = re.compile(r"^(?P<image>[A-Za-z0-9_-]+)\.(?P<key>[0-9a-f]{16})\.(?P<form>r[0-9]+)$")


def tools_key(receipt: Receipt) -> str:
    """The key of the tools that built the image (`build_tools.key` of its fingerprint, the lines
    read off the image left out): a receipt is filed under it, so one of other tools is never read
    in its place."""
    return build_tools.key([(name, value) for name, values in receipt.fingerprint.items()
                            if name not in NOT_A_TOOL for value in values])


def filed(directory: Path, image: str, form: str) -> list[tuple[str, Path]]:
    """The receipts of `image` in the form `form` filed in `directory` (one tree's), each with
    the key of its tools, the newest first."""
    found = []
    if directory.is_dir():
        for path in directory.iterdir():
            m = FILED.match(path.name)
            if m and m["image"] == image and m["form"] == form and path.stat().st_size:
                found.append((path.stat().st_mtime, m["key"], path))
    return [(key, path) for _, key, path in sorted(found, key=lambda f: (-f[0], f[1]))]


def pair(base_dir: Path, head_dir: Path, image: str, form: str) -> tuple[Path, Path] | None:
    """A receipt of the base and one of the head built by the same tools, the newest head's first,
    or None when the two trees share no tools."""
    bases = dict(filed(base_dir, image, form))
    for key, head in filed(head_dir, image, form):
        if key in bases:
            return bases[key], head
    return None


def newest_host(directory: Path, image: str, form: str) -> str:
    """The machine that built the newest receipt of `image` in `directory` (its `HOST` line), or
    "" when there is none or it names none."""
    for _, path in filed(directory, image, form):
        for line in path.read_text().splitlines():
            if line.startswith("HOST "):
                return line[5:].strip()
        return ""
    return ""


def unlike(base: Receipt, head: Receipt) -> list[str]:
    """Each line of the fingerprint the two receipts do not share, `<key>: <base> | <head>`."""
    keys = list(base.fingerprint) + [k for k in head.fingerprint if k not in base.fingerprint]
    return [f"{k}: {'; '.join(base.fingerprint.get(k, ['-']))} | {'; '.join(head.fingerprint.get(k, ['-']))}"
            for k in keys if base.fingerprint.get(k) != head.fingerprint.get(k)]


def verdict(label: str, base: Receipt, head: Receipt) -> tuple[bool, list[str]]:
    """Whether the image grew, and the lines that say so."""
    def moves(names: tuple[str, ...]) -> str:
        return " ".join(f"{p} {head.parts[p] - base.parts[p]:+d}" for p in names)

    flash, ram = head.flash() - base.flash(), head.ram() - base.ram()
    lines = [
        f"  {label:<6} flash base {base.flash()}  head {head.flash()}  delta {flash:+d}  ({moves(FLASH)})",
        f"  {'':<6} ram   base {base.ram()}  head {head.ram()}  delta {ram:+d}  ({moves(RAM)})",
        f"  {'':<6} not judged: other {head.parts['other'] - base.parts['other']:+d}, "
        f"symbols {head.symbol_sum() - base.symbol_sum():+d}",
    ]
    return flash > 0 or ram > 0, lines


def compare(label: str, base_path: Path, head_path: Path, diff: Path) -> int:
    try:
        base = Receipt(base_path.read_text(), str(base_path))
        head = Receipt(head_path.read_text(), str(head_path))
    except (OSError, Unreadable) as err:
        print(f"size-verdict: {err}", file=sys.stderr)
        return 2
    differ = unlike(base, head)
    if differ:
        print(f"size-verdict: {label}: the base and the head were built by different tools, so their "
              "sizes do not compare; build both on machines of one fingerprint:", file=sys.stderr)
        for line in differ:
            print(f"      {line}"[:200], file=sys.stderr)
        return 2
    grew, lines = verdict(label, base, head)
    moved = moved_symbols(base, head)
    diff.write_text("".join(f"{d}\t{k}\n" for d, k in moved))
    for line in lines:
        print(line)
    if grew:
        for d, k in moved[:SHOWN]:
            print(f"      {d}\t{k}"[:166])
    return 1 if grew else 0


# -- selftest ---------------------------------------------------------------------------------

_HEADER = ("RSEC Section Headers:\n"
           "RSEC   [Nr] Name              Type            Address          Off    Size   ES Flg Lk Inf Al\n"
           "RSEC   [ 0]                   NULL            0000000000000000 000000 000000 00      0   0  0\n")


FINGERPRINT = ("FP rustc rustc 1.100.0 (0ef1bc386 2026-11-27)\nFP rustc host: x86_64-unknown-linux-gnu\n"
               "FP ld.bfd GNU ld (GNU Binutils for Ubuntu) 2.42\nFP cc cc (Ubuntu 13.3.0) 13.3.0\n"
               "FP glibc glibc 2.39\nFP crt crti.o 0123456789abcdef\nFP crt crtn.o fedcba9876543210\n"
               "FP linker default\nFP comment aaaaaaaaaaaaaaaa\n")


def _receipt(sections: dict[str, int], symbols: dict[str, int], fingerprint: str = FINGERPRINT) -> str:
    kinds = {".text": ("PROGBITS", "AX"), ".rodata": ("PROGBITS", "A"),
             ".eh_frame": ("PROGBITS", "A"), ".rela.dyn": ("RELA", "A"),
             ".data.rel.ro": ("PROGBITS", "WA"), ".data": ("PROGBITS", "WA"),
             ".bss": ("NOBITS", "WA"), ".shstrtab": ("STRTAB", "")}
    out = [_HEADER]
    for i, (name, size) in enumerate(sections.items(), 1):
        kind, flags = kinds[name]
        out.append(f"RSEC   [{i:2}] {name:<17} {kind:<15} {0:016x} {0:06x} {size:06x} 00 {flags:>3}  0   0  8\n")
    out += [f"SYM {size} {k}\n" for k, size in symbols.items()]
    return "".join(out) + fingerprint


BASE_SECTIONS = {".text": 4096, ".rodata": 2048, ".eh_frame": 512, ".rela.dyn": 240,
                 ".data.rel.ro": 1024, ".data": 64, ".bss": 128, ".shstrtab": 300}
BASE_SYMBOLS = {"T wz::step": 4000, "r wz::ENCODING_NAMES": 140, "d wz::TABLE": 1000,
                "D wz::CONFIG": 64, "B wz::STATE": 128}


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool, got: object = "") -> None:
        if not ok:
            failures.append(f"{what}: {got!r}")

    def judge(sections: dict[str, int], symbols: dict[str, int]) -> tuple[bool, Receipt, Receipt]:
        base = Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS), "base")
        head = Receipt(_receipt({**BASE_SECTIONS, **sections}, {**BASE_SYMBOLS, **symbols}), "head")
        return verdict("x", base, head)[0], base, head

    base = Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS), "base")
    expect("each part is read off its section", base.parts == {
        "text": 4096, "rodata": 2048, "data.rel.ro": 1024, "data": 64, "bss": 128,
        "other": 752}, base.parts)
    expect("flash is text, rodata, data.rel.ro and data", base.flash() == 4096 + 2048 + 1024 + 64,
           base.flash())
    expect("RAM is data and bss", base.ram() == 64 + 128, base.ram())

    grew, b, h = judge({}, {"r wz::ENCODING_NAMES": 1000})
    expect("a literal moved into a named table is no growth", not grew
           and h.flash() == b.flash() and h.ram() == b.ram())
    expect("... and its symbols say where it went", moved_symbols(b, h) == [(860, "r wz::ENCODING_NAMES")],
           moved_symbols(b, h))
    grew, b, h = judge({}, {"r wz::ENCODING_NAMES": 0})
    expect("a table whose literal lost its name is no shrink", not grew and h.flash() == b.flash())
    grew, b, h = judge({".text": 4096 + 240, ".rodata": 2048 + 104, ".data.rel.ro": 1024 - 848},
                       {"r wz::ENCODING_NAMES": 1000, "T wz::step": 4249})
    expect("the merge that read +1,109 by its symbols reads -504 by its sections",
           not grew and h.flash() - b.flash() == -504 and h.symbol_sum() - b.symbol_sum() == 1109,
           (h.flash() - b.flash(), h.symbol_sum() - b.symbol_sum()))
    grew, b, h = judge({".text": 4112}, {})
    expect("code that grew grows flash", grew and h.flash() - b.flash() == 16)
    grew, b, h = judge({".bss": 160}, {})
    expect("bss that grew grows RAM and not flash", grew and h.ram() - b.ram() == 32
           and h.flash() == b.flash())
    grew, b, h = judge({".data": 72}, {})
    expect("data that grew grows flash and RAM", grew and h.flash() - b.flash() == 8
           and h.ram() - b.ram() == 8)
    grew, b, h = judge({".data.rel.ro": 1040}, {})
    expect("an address table that grew grows flash and not RAM", grew and h.ram() == b.ram())
    grew, b, h = judge({".eh_frame": 900, ".rela.dyn": 480}, {})
    expect("unwind and relocation tables are not judged", not grew
           and h.parts["other"] - b.parts["other"] == 628, h.parts)
    grew, b, h = judge({".text": 4000, ".bss": 160}, {})
    expect("RAM that grew is growth while flash shrank", grew)
    grew, b, h = judge({".shstrtab": 9000}, {})
    expect("a section the loader does not place counts in no part", not grew
           and h.parts == b.parts)

    expect("the null section and a header line are no section",
           section_line("  [ 0]                   NULL            0000000000000000 000000 000000 00      0   0  0") is None
           and section_line("  [Nr] Name              Type            Address") is None)
    expect("a section with no flags is read",
           section_line("  [29] .shstrtab         STRTAB          0000000000000000 01b0c4 00011f 00      0   0  1")
           == (".shstrtab", "STRTAB", 0x11F, ""))
    expect("a name readelf runs into its type is read",
           section_line("  [ 1] .note.gnu.property NOTE            00000000000002a8 0002a8 000020 00   A  0   0  8")
           == (".note.gnu.property", "NOTE", 0x20, "A"))
    expect("the fingerprint is read line by line, a key's lines in order",
           base.fingerprint["crt"] == ["crti.o 0123456789abcdef", "crtn.o fedcba9876543210"]
           and base.fingerprint["ld.bfd"] == ["GNU ld (GNU Binutils for Ubuntu) 2.42"], base.fingerprint)
    other_ld = Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS,
                                FINGERPRINT.replace("Ubuntu) 2.42", "Ubuntu) 2.44")), "head")
    expect("another linker's version is a difference of the fingerprint",
           unlike(base, other_ld) == ["ld.bfd: GNU ld (GNU Binutils for Ubuntu) 2.42 | "
                                      "GNU ld (GNU Binutils for Ubuntu) 2.44"], unlike(base, other_ld))
    other_crt = Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS,
                                 FINGERPRINT.replace("crtn.o fedcba9876543210", "crtn.o 0000000000000000")),
                        "head")
    expect("another start file is a difference of the fingerprint",
           [line.split(":")[0] for line in unlike(base, other_crt)] == ["crt"], unlike(base, other_crt))
    more = Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, FINGERPRINT + "FP linker2 bx-link\n"), "head")
    expect("a line only one side has is a difference", unlike(base, more) == ["linker2: - | bx-link"],
           unlike(base, more))
    expect("one fingerprint is no difference", unlike(base, Receipt(_receipt(BASE_SECTIONS, {
        **BASE_SYMBOLS, "T wz::step": 1}), "head")) == [])
    for what, text in (("a receipt of the symbols alone", "SYM 4 T f\n"),
                       ("a receipt of no fingerprint", _receipt(BASE_SECTIONS, BASE_SYMBOLS, "")),
                       ("a receipt of no symbol", _receipt(BASE_SECTIONS, {})),
                       ("a symbol line of no size", _receipt(BASE_SECTIONS, BASE_SYMBOLS) + "SYM x T f\n")):
        try:
            Receipt(text, what)
            failures.append(f"{what} is read")
        except Unreadable:
            pass

    with tempfile.TemporaryDirectory() as tmp:
        d = Path(tmp)
        (d / "b").write_text(_receipt(BASE_SECTIONS, BASE_SYMBOLS))
        (d / "h").write_text(_receipt({**BASE_SECTIONS, ".text": 4112}, {**BASE_SYMBOLS, "T wz::new": 16}))
        (d / "old").write_text("SYM 4 T f\n")
        (d / "elsewhere").write_text(_receipt({**BASE_SECTIONS, ".text": 4112}, BASE_SYMBOLS,
                                              FINGERPRINT.replace("Ubuntu) 2.42", "Ubuntu) 2.44")))
        quiet = io.StringIO()
        with contextlib.redirect_stdout(quiet), contextlib.redirect_stderr(quiet):
            grew_rc = compare("x", d / "b", d / "h", d / "diff")
            same_rc = compare("x", d / "b", d / "b", d / "diff2")
            old_rc = compare("x", d / "old", d / "h", d / "diff3")
            elsewhere_rc = compare("x", d / "b", d / "elsewhere", d / "diff4")
        expect("an image that grew exits 1", grew_rc == 1, grew_rc)
        expect("... and its diff names the symbol", (d / "diff").read_text() == "16\tT wz::new\n",
               (d / "diff").read_text())
        expect("an image that did not grow exits 0", same_rc == 0, same_rc)
        expect("an old receipt is unreadable, exit 2", old_rc == 2, old_rc)
        expect("an image built by other tools is not compared, exit 2, even where it grew",
               elsewhere_rc == 2 and not (d / "diff4").exists(), elsewhere_rc)

        old_cc = FINGERPRINT
        new_cc = FINGERPRINT.replace("cc (Ubuntu 13.3.0) 13.3.0", "cc (Ubuntu 13.3.0-2) 13.3.0")
        k_old = tools_key(Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, old_cc), "a"))
        k_new = tools_key(Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, new_cc), "b"))
        # Red if a new C driver files its receipt where the old one's lies: the base is never rebuilt.
        expect("another C driver is another key", k_old != k_new, (k_old, k_new))
        expect("what is read off the image keys nothing, the sizes nothing",
               tools_key(Receipt(_receipt({**BASE_SECTIONS, ".text": 1}, BASE_SYMBOLS,
                                          old_cc.replace("comment aaaa", "comment bbbb")), "c")) == k_old)
        base_dir, head_dir = d / "base-tree", d / "head-tree"
        base_dir.mkdir()
        head_dir.mkdir()

        def file_as(directory: Path, fp: str, when: int, image: str = "img", form: str = "r4",
                    host: str = "") -> Path:
            text = _receipt(BASE_SECTIONS, BASE_SYMBOLS, fp) + (f"HOST {host}\n" if host else "")
            path = directory / f"{image}.{tools_key(Receipt(text, 'x'))}.{form}"
            path.write_text(text)
            os.utime(path, (when, when))
            return path

        old_base = file_as(base_dir, old_cc, 100, host="pc6")
        file_as(base_dir, new_cc, 50, image="other")
        file_as(base_dir, new_cc, 60, form="r3")
        new_head = file_as(head_dir, new_cc, 200, host="hkl001")
        # Red if a base of other tools, of another image or of another form pairs with the head.
        expect("a base kept from other tools pairs with no head", pair(base_dir, head_dir, "img", "r4") is None)
        quiet = io.StringIO()
        with contextlib.redirect_stdout(quiet), contextlib.redirect_stderr(quiet):
            unpaired_rc = paired(base_dir, head_dir, "img", "r4")
        expect("... exit 1, naming the tools the newest of each side do not share",
               unpaired_rc == 1 and "cc: cc (Ubuntu 13.3.0) 13.3.0 | cc (Ubuntu 13.3.0-2) 13.3.0"
               in quiet.getvalue(), (unpaired_rc, quiet.getvalue()))
        expect("the newest receipt names the machine that built it",
               newest_host(head_dir, "img", "r4") == "hkl001" and newest_host(base_dir, "img", "r4") == "pc6"
               and newest_host(d / "none", "img", "r4") == "", newest_host(head_dir, "img", "r4"))
        new_base = file_as(base_dir, new_cc, 300)
        expect("a base built again by the head's tools pairs with it",
               pair(base_dir, head_dir, "img", "r4") == (new_base, new_head),
               pair(base_dir, head_dir, "img", "r4"))
        newer_head = file_as(head_dir, new_cc.replace("2.39", "2.40"), 400)
        # Red if the newest head is taken whatever its tools: it shares none with a base.
        expect("the newest head the base shares tools with is the one paired",
               pair(base_dir, head_dir, "img", "r4") == (new_base, new_head) and newer_head.exists())
        old_head = file_as(head_dir, old_cc, 10)
        expect("of two pairs the newest head's is taken", pair(base_dir, head_dir, "img", "r4")
               == (new_base, new_head) and old_base.exists() and old_head.exists())
        (head_dir / "img.0000000000000000.r4").write_text("")
        expect("an empty receipt, a build that left nothing, is not filed",
               all(p.stat().st_size for _, p in filed(head_dir, "img", "r4")))

    for failure in failures:
        print(f"size_verdict selftest: FAIL {failure}")
    print(f"size_verdict selftest: {'FAIL' if failures else 'ok'} ({len(failures)} failure(s))")
    return 1 if failures else 0


def paired(base_dir: Path, head_dir: Path, image: str, form: str) -> int:
    """`pair` as a mode: the two paths, base then head, exit 0; or exit 1 naming, from the newest
    receipt of each side, the lines of the tools they do not share."""
    found = pair(base_dir, head_dir, image, form)
    if found is not None:
        print(found[0])
        print(found[1])
        return 0
    newest = [filed(d, image, form) for d in (base_dir, head_dir)]
    if all(newest):
        try:
            base, head = (Receipt(side[0][1].read_text(), str(side[0][1])) for side in newest)
        except (OSError, Unreadable) as err:
            print(f"size-verdict: {err}", file=sys.stderr)
            return 1
        for line in unlike(base, head):
            print(f"      {line}"[:200], file=sys.stderr)
    return 1


def keyed(path: Path) -> int:
    """`key` as a mode: the key of the tools that built the receipt at `path`; exit 2 for a
    receipt that cannot be read."""
    try:
        print(tools_key(Receipt(path.read_text(), str(path))))
    except (OSError, Unreadable) as err:
        print(f"size-verdict: {err}", file=sys.stderr)
        return 2
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    parser = argparse.ArgumentParser(prog="size_verdict.py")
    sub = parser.add_subparsers(dest="mode", required=True)
    cmp = sub.add_parser("compare")
    cmp.add_argument("--label", required=True)
    cmp.add_argument("--diff", required=True, type=Path)
    cmp.add_argument("base", type=Path)
    cmp.add_argument("head", type=Path)
    key_of = sub.add_parser("key")
    key_of.add_argument("receipt", type=Path)
    for name in ("pair", "host"):
        mode = sub.add_parser(name)
        mode.add_argument("--form", required=True)
        if name == "pair":
            mode.add_argument("base_dir", type=Path)
            mode.add_argument("head_dir", type=Path)
        else:
            mode.add_argument("dir", type=Path)
        mode.add_argument("image")
    args = parser.parse_args(argv)
    if args.mode == "key":
        return keyed(args.receipt)
    if args.mode == "pair":
        return paired(args.base_dir, args.head_dir, args.image, args.form)
    if args.mode == "host":
        print(newest_host(args.dir, args.image, args.form))
        return 0
    return compare(args.label, args.base, args.head, args.diff)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
