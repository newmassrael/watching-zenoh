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

The `ship` image is a DLL (scripts/lib/ship_image.py), whose parts follow its sections' flags
(`pe_part`): what executes is `text`, what is written `data` or, with no initial image, `bss`, and
every other section the loader keeps is `rodata`, the unwind and import tables among them. A DLL is
shipped with them, and the release's row of deploy/pico_host_ceiling.json counts them in its text, so
this image has no `other` and its `text` and `rodata` are that row's text.

FLASH is text + rodata + data.rel.ro + data, and RAM is data + bss. An image grew when its flash or
its RAM grew. `other` is printed and not judged: it is what a host shared library carries for its
loader and its unwinder, which the device images these libraries stand for do not.

## The receipt

What one build of an image prints, which bx keeps as the product of the image's action
(scripts/lib/size_image.py) and `scripts/size-verdict.sh` keeps here: one `RSEC <line>` for each
line of `readelf -SW` of the library, one `SYM <size> <kind> <name>` for each defined symbol of
`nm -S -C --defined-only` (kinds tTrRdDbB), and `FP <key> <value>` lines, the fingerprint of the
machine that built it. The section lines are kept as readelf writes them and read here, so the
program a build runs, which is the measured tree's, holds no reader of its own. Its first two lines
are the verdict's: `HOST <alias>`, the machine bx placed the build on (`-` when bx named none), which
nothing reads, and `TOOLCHAIN <fingerprint>`, what bx calls the set of system tools the build was
bound to (bx docs/rfc/0078, 4.10; `-` when the verdict bound none).

A receipt is kept under `<receipts>/<tree>/<image>.r3.<key>` (`keep`), `<key>` the digest of its
fingerprint (`fingerprint_key`): one tree has a receipt for each fingerprint it was built under,
and a build under a new one replaces none. The receipts are the verdict's record of what it read;
what is built again is bx's to say, by the product's key.

## A capability turned on

The shipped profile gains capabilities, and a verdict that only reads its size would call each one
growth, or, if it passed the growth, hide what every other capability grew beside it. So a `ship`
receipt names the capabilities it was built with (`CAP` lines), and where the base's and the head's
differ (`common`) the two are compared as built with the capabilities both have: that pair must not
grow, as any image's must not. What the head's whole DLL holds over its own DLL of the common
capabilities is the value of those the change turned on, and it is stated with them (`value`): a row
of deploy/ship_capabilities.toml (scripts/lib/row_table.py),

    "<capability>[, <capability>...]" = "flash <bytes>, ram <bytes>: <why the release carries it>"

one row for each capability turned on or one for several, the several in order. The rows of what was
turned on must sum to the value read, within `near`; a capability with no row, a row that says
another value and a row of a capability the head's profile does not have are findings, each printed
with the row to commit. The row stays as the record of what the capability cost when it came in.

## Only images of one fingerprint compare

The same tree built on two machines is not always the same image: one pair of builds of one
source, one on a workstation and one on a build machine, read `.text` +16 and `.rodata` -8 with
every symbol the same size. A difference of where it was built is no change of the tree, and
judging it as one is wrong both ways. So a receipt names what wrote the image: the compiler
(`rustc -vV`), the linkers and the C driver (`ld.bfd`, `ld`, `cc`, each `--version`), the C
library (`getconf GNU_LIBC_VERSION`), the digest of each start file and static library the C
driver links into a shared library (`crt`), the linker cargo was pointed at (`linker`), and the
digest of the library's `.comment`, where its compiler and linker name themselves. Two receipts
whose fingerprints differ in any line are not compared: exit 2, with the lines that differ. One
line is of the base alone, `lints` (see "A base a new compiler would refuse").

## One toolchain for every image of a verdict

A size does not move with a machine's load, so what a pair needs is one set of tools and never one
machine. bx keys every product by the set of system tools it is bound to, and a call that names
none is bound to the one most of the fleet holds (bx docs/rfc/0078, 4.10). The verdict asks that
one once (`bx --explain-toolchain`) and binds each of its builds to it (`BX_TOOLCHAIN`), so a base
and a head are built under one, wherever bx places each: on 2026-12-13 two machines carried `cc
(Ubuntu 13.3.0-6ubuntu2~24.04.1)` and `~24.04.2`, with other start files, and a pair of one of each
does not compare. The compiler is the tree's (`rust-toolchain.toml`), and the receipt's fingerprint
is still what proves a pair: a pair whose lines differ is exit 2, as above.

## A landing that moves the toolchain

The compiler is the tree's, not the machine's: `rust-toolchain.toml` names it, and the fingerprint's
`rustc` lines (`rustc -vV`, run in the tree) say which one a build used. When the base and the head
name other channels, every base of the verdict is built with the head's `rust-toolchain.toml` (the
action's `toolchain` source), so the head is judged against the base under its own compiler and the
verdict judges the change of the code. The base built by its own compiler gives the toolchain's
share (`share`): one line of each image, the flash and RAM the compiler moved, which the landing's
record keeps and nothing judges.

## A base a new compiler would refuse

wz's workspace denies every warning, and a newer compiler warns of code an older one took: the base
of a landing that moves the toolchain then does not compile by the head's, whatever it weighs
(rust 1.100 deprecated `fetch_update`, which a base of 1.97 calls). So a base built by the head's
toolchain is built with the lints its workspace denies or forbids brought down to warnings
(scripts/lib/size_image.py). A lint level is no argument of code generation, and the same tree built
both ways has the same sections and the same symbols.

The build is said in its receipt: `FP lints warned`. So it is a receipt of its own beside one of the
same tree with its lints held, and it stands for a base alone (`stands_for`): it compares with a
head whose every other line it shares, and a receipt that has the line is never a head, whose lints
hold as the landing's own build holds them. The head is always built as its tree states it.

## Modes

- `compare --label L --diff FILE BASE HEAD`: print the verdict of one image from two receipts,
  write the symbols that moved to FILE (`<delta>TAB<kind> <name>`, largest first); exit 0 when
  neither flash nor RAM grew, 1 when one grew, 2 when a receipt cannot be read or the two were
  built by machines of different fingerprints.
- `common --receipts DIR --image I --base-tree T --head-tree T BASE HEAD`: from the receipts of two
  whole images, one tab-separated line: `same`, or `split <image> <capabilities> <base> <head>`, the
  name the pair of the common capabilities is kept under, those capabilities, comma-separated, and
  for each side the receipt of that pair when its whole image is it already (a side that has no
  other capability, kept under that name too), else `-`: that side's DLL of them is to be built.
- `value --label L --rows FILE BASE COMMON HEAD`: hold the rows of FILE to what HEAD holds over
  COMMON, the head built with the capabilities it shares with BASE (HEAD itself when it turned none
  on); exit 0 when they state it, 1 on a finding, 2 when a file cannot be read.
- `keep --receipts DIR --tree T --image I FILE`: keep FILE, one build's receipt, under the key of
  its fingerprint, and print where.
- `share OWN JUDGED`: the toolchain's share of one image, from OWN, the base's receipt by its own
  compiler, and JUDGED, its receipt by the head's: one tab-separated line, `share <line>`, or `none
  <why>` when the two differ in more than the toolchain's lines (`TOOLCHAIN_KEYS`); exit 2 when a
  receipt cannot be read.
- `--selftest`: the verdict of synthetic receipts, a literal moved into a named table among them,
  the receipts kept, and verdicts of `scripts/size-verdict.sh` itself over a repository and a bx of
  its own that makes each product from the commit it is given.
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import io
import os
import re
import subprocess
import sys
import tempfile
from collections import defaultdict
from collections.abc import Callable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import instrumentation  # noqa: E402  (what an image shows of a build that is no product)
import row_table  # noqa: E402  (the form of the capabilities' values)

#: The parts flash and RAM are made of, in the order they are printed.
FLASH = ("text", "rodata", "data.rel.ro", "data")
RAM = ("data", "bss")
PARTS = ("text", "rodata", "data.rel.ro", "data", "bss", "other")
#: The characteristics of a section of a DLL (PE/COFF) its part is read from.
PE_UNINITIALIZED, PE_DISCARDABLE = 0x00000080, 0x02000000
PE_EXECUTE, PE_WRITE = 0x20000000, 0x80000000
#: The value a row of deploy/ship_capabilities.toml states.
STATED = re.compile(r"flash (-?[0-9]+), ram (-?[0-9]+): (\S.*)")
#: A crate's disambiguator in a demangled name: a hash of its version and features, so it moves when a
#: capability is turned on and no body did.
DISAMBIGUATOR = re.compile(r"(?<=\w)\[[0-9a-f]{9,16}\]")
#: How near the value read a stated one is: this many bytes, or this share of it when that is more.
#: The same capability reads a little differently over another base.
NEAR_BYTES, NEAR_SHARE = 256, 0.02
#: The symbols of a library the verdict lists, the kinds `nm` gives code, constants and data.
SYMBOL_KINDS = frozenset("tTrRdDbB")
SHOWN = 5
#: The form of a receipt, in its file name: a receipt of another form is never read.
FORM = "r3"
#: What bx names a set of system tools by (bx docs/rfc/0078, 4.10).
TOOLCHAIN = re.compile(r"[0-9a-f]{16}")
#: The fingerprint's lines a toolchain move changes: the compiler, and the digest of the library's
#: `.comment`, where the compiler names itself.
TOOLCHAIN_KEYS = frozenset(("rustc", "comment"))


#: The fingerprint's line of a base built with its denied lints brought down to warnings
#: (scripts/lib/size_image.py).
LINTS_KEY = "lints"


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


def pe_part(flags: int) -> str | None:
    """The part a section of a DLL with the characteristics `flags` counts in; `None` for one the
    loader drops once the image is placed (`.reloc`)."""
    if flags & PE_DISCARDABLE:
        return None
    if flags & PE_UNINITIALIZED:
        return "bss"
    if flags & PE_WRITE:
        return "data"
    return "text" if flags & PE_EXECUTE else "rodata"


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
    """One image's receipt: the bytes of each part and each defined symbol's. One of an image built under a
    sanitizer or coverage is refused (`instrumentation.marks`), so none is kept or compared."""

    def __init__(self, text: str, what: str) -> None:
        self.parts: dict[str, int] = {p: 0 for p in PARTS}
        self.symbols: dict[str, int] = defaultdict(int)
        self.fingerprint: dict[str, list[str]] = defaultdict(list)
        self.toolchain: str | None = None
        self.capabilities: frozenset[str] = frozenset(
            line[4:].strip() for line in text.splitlines() if line.startswith("CAP "))
        sections = symbols = 0
        named: set[str] = set()
        for line in text.splitlines():
            if line.startswith("TOOLCHAIN "):
                self.toolchain = toolchain_named(line[10:])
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
                named.add(name)
                where = part(name, kind, flags)
                if where is not None:
                    self.parts[where] += size
                    sections += 1
            elif line.startswith("PSEC "):
                p = line.split()
                if len(p) != 4 or not p[2].isdigit() or not re.fullmatch(r"[0-9a-f]+", p[3]):
                    raise Unreadable(f"{what}: a DLL's section line is not `PSEC <name> <size> <flags>`: {line!r}")
                named.add(p[1])
                where = pe_part(int(p[3], 16))
                if where is not None:
                    self.parts[where] += int(p[2])
                    sections += 1
            elif line.startswith("SYM "):
                p = line.split(None, 3)
                if len(p) != 4 or not p[1].isdigit():
                    raise Unreadable(f"{what}: a symbol line is not `SYM <size> <kind> <name>`: {line!r}")
                named.add(p[3])
                if p[2] in SYMBOL_KINDS:
                    self.symbols[f"{p[2]} {DISAMBIGUATOR.sub('', p[3])}"] += int(p[1])
                    symbols += 1
        held = instrumentation.marks(named, named)
        if held:
            raise Unreadable(f"{what}: its image was built instrumented (it holds {', '.join(held[:3])}), and what "
                             "instrumentation weighs is no library's: build it without")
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


def stands_for(fingerprint: dict[str, list[str]], side: str) -> dict[str, list[str]] | None:
    """The fingerprint a receipt compares by as `side`: its own less `LINTS_KEY` for the base;
    `None` for a head that has that line, which is no head (see "A base a new compiler would refuse")."""
    if LINTS_KEY not in fingerprint:
        return fingerprint
    return {k: v for k, v in fingerprint.items() if k != LINTS_KEY} if side == "base" else None


def unlike(base: Receipt, head: Receipt) -> list[str]:
    """Each line of the fingerprint that keeps the two receipts apart, `<key>: <base> | <head>`."""
    keys = list(base.fingerprint) + [k for k in head.fingerprint if k not in base.fingerprint]
    return [f"{k}: {'; '.join(base.fingerprint.get(k, ['-']))} | {'; '.join(head.fingerprint.get(k, ['-']))}"
            for k in keys if (k in head.fingerprint if k == LINTS_KEY
                              else base.fingerprint.get(k) != head.fingerprint.get(k))]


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


# -- a capability turned on -----------------------------------------------------------------------

def common_name(image: str, capabilities: list[str]) -> str:
    """The name the pair of `image` built with `capabilities` alone is kept under."""
    return f"{image}-at-{hashlib.sha256(','.join(capabilities).encode()).hexdigest()[:12]}"


def common_main(args: argparse.Namespace) -> int:
    try:
        base = Receipt(args.base.read_text(), str(args.base))
        head = Receipt(args.head.read_text(), str(args.head))
        if base.capabilities == head.capabilities:
            print("same")
            return 0
        both = sorted(base.capabilities & head.capabilities)
        if not both:
            raise Unreadable(f"{args.base} and {args.head} share no capability, so no pair of them compares")
        name = common_name(args.image, both)
        at = [str(keep(args.receipts, tree, name, path)) if receipt.capabilities == frozenset(both) else "-"
              for tree, path, receipt in ((args.base_tree, args.base, base), (args.head_tree, args.head, head))]
    except (OSError, Unreadable) as err:
        print(f"size-verdict: {err}", file=sys.stderr)
        return 2
    print("\t".join(["split", name, ",".join(both), *at]))
    return 0


def near(stated: int, read: int) -> bool:
    """Whether a stated value says the value read."""
    return abs(stated - read) <= max(NEAR_BYTES, NEAR_SHARE * abs(read))


def value_findings(rows: dict[str, str], base: Receipt, common: Receipt, head: Receipt) -> list[str]:
    """What `rows` (capabilities -> value) do not say of the capabilities `head` has and `base` does
    not, whose value is what `head` holds over `common`."""
    on = head.capabilities - base.capabilities
    flash, ram = head.flash() - common.flash(), head.ram() - common.ram()
    findings: list[str] = []
    covered: set[str] = set()
    said_flash = said_ram = 0
    for key, value in rows.items():
        names = key.split(", ")
        stated = STATED.fullmatch(value)
        if stated is None or names != sorted(set(names)):
            findings.append(f'the row "{key}" is not "<capability>[, <capability>...]", in order and each once, '
                            '= "flash <bytes>, ram <bytes>: <why>"')
            continue
        absent = [n for n in names if n not in head.capabilities]
        if absent:
            findings.append(f'the row "{key}" names {", ".join(absent)}, which the profile does not have: '
                            "it leaves with the capability")
            continue
        new = [n for n in names if n in on]
        if not new:
            continue
        if len(new) != len(names):
            findings.append(f'the row "{key}" states one value for what this change turns on ({", ".join(new)}) and '
                            "what the base already has: give what it turns on a row of its own")
            continue
        twice = [n for n in names if n in covered]
        if twice:
            findings.append(f'the row "{key}" states {", ".join(twice)} a second time')
            continue
        covered.update(names)
        said_flash += int(stated.group(1))
        said_ram += int(stated.group(2))
    if findings:
        return findings
    owed = sorted(on - covered)
    if owed:
        return [f"{', '.join(owed)} turned on with no value stated; the row to commit, with why the release "
                f'carries it: "{", ".join(owed)}" = "flash {flash - said_flash}, ram {ram - said_ram}: <why>"']
    if on and not (near(said_flash, flash) and near(said_ram, ram)):
        return [f"{', '.join(sorted(on))} read flash {flash}, ram {ram}, and the rows state flash {said_flash}, "
                f"ram {said_ram}: state what is read"]
    return []


def value_main(args: argparse.Namespace) -> int:
    try:
        rows = row_table.parse(args.rows.read_text(encoding="utf-8")).values()
        base, common, head = (Receipt(p.read_text(), str(p)) for p in (args.base, args.common, args.head))
        differ = unlike(common, head)
        if differ:
            raise Unreadable(f"{args.label}: the head and the head of the common capabilities were built by "
                             f"different tools: {'; '.join(differ)[:400]}")
    except (OSError, ValueError, Unreadable) as err:
        print(f"size-verdict: {err}", file=sys.stderr)
        return 2
    on, off = sorted(head.capabilities - base.capabilities), sorted(base.capabilities - head.capabilities)
    if on:
        print(f"  {args.label:<6} turned on {', '.join(on)}: flash {head.flash() - common.flash():+d}  "
              f"ram {head.ram() - common.ram():+d}")
    if off:
        print(f"  {args.label:<6} turned off {', '.join(off)}, so the base is read without them")
    findings = value_findings(rows, base, common, head)
    for finding in findings:
        print(f"      {finding}")
    return 1 if findings else 0


# -- the receipts of a tree, by fingerprint -----------------------------------------------------

def toolchain_named(word: str) -> str | None:
    """The toolchain a `TOOLCHAIN` line names, `None` for one that names none (`-`)."""
    word = word.strip()
    return word if TOOLCHAIN.fullmatch(word) else None


def fingerprint_key(fingerprint: dict[str, list[str]]) -> str:
    """The key a receipt is kept under: equal for two fingerprints `unlike` finds no line between."""
    canon = "".join(f"{k}\t{v}\n" for k in sorted(fingerprint) for v in fingerprint[k])
    return hashlib.sha256(canon.encode()).hexdigest()[:16]



def keep(receipts: Path, tree: str, image: str, source: Path) -> Path:
    """Keep the receipt in `source` under its tree and the key of its fingerprint; where it lies.
    A receipt that does not read is not kept (`Unreadable`)."""
    text = source.read_text()
    key = fingerprint_key(Receipt(text, str(source)).fingerprint)
    folder = receipts / tree
    folder.mkdir(parents=True, exist_ok=True)
    out = folder / f"{image}.{FORM}.{key}"
    part = folder / f"{out.name}.part{os.getpid()}"
    part.write_text(text)
    os.replace(part, out)
    return out


# -- the toolchain's share -----------------------------------------------------------------------

def held(fingerprint: dict[str, list[str]], name: str) -> str:
    """The first line the fingerprint holds of `name`."""
    return (fingerprint.get(name) or ["absent"])[0]


def toolchain_only(a: dict[str, list[str]], b: dict[str, list[str]]) -> bool:
    """Whether two fingerprints of one base differ, and only in the toolchain's lines."""
    a, b = (stands_for(f, "base") or {} for f in (a, b))
    moved = {k for k in set(a) | set(b) if a.get(k) != b.get(k)}
    return bool(moved) and moved <= TOOLCHAIN_KEYS


def share_line(own: Receipt, judged: Receipt) -> tuple[str, str]:
    """The toolchain's share of one image (see "A landing that moves the toolchain"), from `own`, the
    base by its own compiler, and `judged`, the base by the head's: `("share", line)`, or
    `("none", why)` when the two were built by more than another compiler."""
    if not toolchain_only(own.fingerprint, judged.fingerprint):
        differ = "; ".join(unlike(own, judged)) or "no line"
        return ("none", f"the base by its own toolchain and by the head's differ in more than the "
                        f"compiler: {differ}"[:400])
    return ("share", f"toolchain share: flash {judged.flash() - own.flash():+d}  "
                     f"ram {judged.ram() - own.ram():+d}  ({held(own.fingerprint, 'rustc')} -> "
                     f"{held(judged.fingerprint, 'rustc')})")


def share_main(args: argparse.Namespace) -> int:
    try:
        own = Receipt(args.own.read_text(), str(args.own))
        judged = Receipt(args.judged.read_text(), str(args.judged))
    except (OSError, Unreadable) as err:
        print(f"size-verdict: {err}", file=sys.stderr)
        return 2
    print("\t".join(share_line(own, judged)))
    return 0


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

    # -- receipts: kept under their tree and the key of their fingerprint --
    fp_a = FINGERPRINT + "FP ld GNU ld (GNU Binutils for Ubuntu) 2.42\n"
    fp_b = fp_a.replace("cc (Ubuntu 13.3.0) 13.3.0", "cc (Ubuntu 13.3.0-6ubuntu2~24.04.2) 13.3.0")
    ta = "a" * 16

    with tempfile.TemporaryDirectory() as tmp:
        store = Path(tmp) / "receipts"
        src = Path(tmp) / "src"

        def put(tree: str, fingerprint: str, toolchain: str | None,
                sections: dict[str, int] = BASE_SECTIONS) -> Path:
            src.write_text("HOST -\n" + (f"TOOLCHAIN {toolchain}\n" if toolchain is not None else "")
                           + _receipt(sections, BASE_SYMBOLS, fingerprint))
            return keep(store, tree, "x", src)

        key_a = fingerprint_key(Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, fp_a), "a").fingerprint)
        key_b = fingerprint_key(Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, fp_b), "b").fingerprint)
        expect("two fingerprints have two keys, one fingerprint one", key_a != key_b and key_a == fingerprint_key(
            Receipt(_receipt(BASE_SECTIONS, {"T f": 1}, fp_a), "a2").fingerprint), (key_a, key_b))
        a_base = put("T1", fp_a, ta)
        expect("a receipt is kept under its tree and the key of its fingerprint",
               a_base == store / "T1" / f"x.{FORM}.{key_a}"
               and a_base.read_text().startswith(f"HOST -\nTOOLCHAIN {ta}\n"), a_base)
        expect("its TOOLCHAIN is read, and is no line of its fingerprint",
               Receipt(a_base.read_text(), "a").toolchain == ta and "TOOLCHAIN" not in Receipt(
                   a_base.read_text(), "a").fingerprint)
        expect("a TOOLCHAIN that names none is none", [toolchain_named(w) for w in ("-", "", "pc1", ta + "0")]
               == [None] * 4)
        again = put("T1", fp_a, ta, {**BASE_SECTIONS, ".text": 4100})
        expect("a tree built again under its fingerprint keeps the newer receipt in its place",
               again == a_base and Receipt(again.read_text(), "a").parts["text"] == 4100)
        b_base = put("T1", fp_b, ta)
        expect("a build under another fingerprint replaces none", b_base != a_base and a_base.is_file())
        src.write_text("SYM 4 T f\n")
        try:
            keep(store, "T1", "x", src)
            failures.append("a receipt that does not read is kept")
        except Unreadable:
            pass

        # A landing that moves the toolchain: the base by its own compiler and by the head's.
        fp_new = fp_a.replace("rustc 1.100.0", "rustc 1.101.0").replace("aaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbb")
        own_base = put("T13", fp_a, ta)
        new_base = put("T13", fp_new, ta, {**BASE_SECTIONS, ".text": 4160, ".bss": 120})
        own, new = (Receipt(p.read_text(), str(p)) for p in (own_base, new_base))
        got = share_line(own, new)
        expect("the toolchain's share is the base's move from its own compiler to the head's",
               got == ("share", "toolchain share: flash +64  ram -8  "
                                "(rustc 1.100.0 (0ef1bc386 2026-11-27) -> rustc 1.101.0 (0ef1bc386 2026-11-27))"), got)
        expect("two fingerprints differ in the toolchain alone, not when one, not when another tool",
               toolchain_only(own.fingerprint, new.fingerprint)
               and not toolchain_only(own.fingerprint, own.fingerprint)
               and not toolchain_only(Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, fp_b), "b").fingerprint,
                                      new.fingerprint))
        other = Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, fp_b), "b")
        got = share_line(other, new)
        expect("a base by its own compiler under other tools gives no share, and says the lines",
               got[0] == "none" and "cc:" in got[1], got)

        # A base the head's compiler would refuse, built with its denied lints as warnings.
        fp_warned = fp_new + f"FP {LINTS_KEY} warned\n"
        lax_base = put("T17", fp_warned, ta)
        new_head = put("T18", fp_new, ta)
        expect("a base whose lints were warned is a receipt of its own", lax_base.name != new_head.name
               and put("T17", fp_new, ta) != lax_base, lax_base)
        lax, strict = (Receipt(p.read_text(), str(p)) for p in (lax_base, new_head))
        expect("... whose toolchain's share is read as any base's", share_line(own, lax)[0] == "share")
        expect("compare takes the lints' line from the base alone",
               unlike(lax, strict) == [] and unlike(strict, lax) == ["lints: - | warned"]
               and unlike(lax, lax) == ["lints: warned | warned"], (unlike(strict, lax), unlike(lax, lax)))

        said, quiet = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(quiet):
            share_rc = main(["share", str(own_base), str(new_base)])
            unread_rc = main(["share", str(own_base), str(src) + ".absent"])
        expect("share prints one tab-separated line, exit 0",
               share_rc == 0 and said.getvalue().startswith("share\ttoolchain share: flash +64"), said.getvalue())
        expect("share exits 2 when a receipt cannot be read", unread_rc == 2, unread_rc)

    selftest_instrumented(expect)
    selftest_ship(expect)
    selftest_script(expect)

    for failure in failures:
        print(f"size_verdict selftest: FAIL {failure}")
    print(f"size_verdict selftest: {'FAIL' if failures else 'ok'} ({len(failures)} failure(s))")
    return 1 if failures else 0


#: A bx for a verdict of the selftest. `--explain-toolchain` says the toolchain of the file chosen beside
#: it, when there is one. `--product` makes the product of the action it names from the commits its
#: sources name, as the repository's file bytes says and with the compiler its rust-toolchain.toml
#: names, the DLL's capabilities those of its file caps its peer's file caps has too; it fails when the
#: file fail is beside it, and the cc of its fingerprint is the file cc's, or another one for every
#: product when that file says `each`. Each call is a line of the file calls: its words but the
#: directory it lays in, and the toolchain it is bound to.
_BX = r'''#!/usr/bin/env python3
import json, os, pathlib, re, subprocess, sys
here = pathlib.Path(__file__).resolve().parent
argv = sys.argv[1:]
bound = os.environ.get("BX_TOOLCHAIN", "-")
with (here / "calls").open("a") as calls:
    words = [w for i, w in enumerate(argv) if w != "--into" and (i == 0 or argv[i - 1] != "--into")]
    calls.write(" ".join(words) + f" bound={bound}\n")
if argv == ["--explain-toolchain"]:
    if (here / "chosen").is_file():
        print(f"chosen fingerprint={(here / 'chosen').read_text().strip()} hosts=pc2 held_by=1 of=1")
    sys.exit(0)
if argv[:1] != ["--product"]:
    sys.exit("bx: this bx makes products alone")
if (here / "fail").is_file():
    sys.exit("bx: the run of the action failed")
action, into = argv[1], pathlib.Path(argv[argv.index("--into") + 1])
sources = dict(argv[i + 1].split("=", 1) for i, w in enumerate(argv) if w == "--source")
def show(commit, path):
    return subprocess.run(["git", "show", f"{commit}:{path}"], capture_output=True, text=True, check=False).stdout
def channel(commit):
    return re.search(r'channel = "([^"]+)"', show(commit, "rust-toolchain.toml")).group(1)
measured, given = sources["measured"], sources["toolchain"]
size = int(show(measured, "bytes"))
lines = []
if action == "size-ship":
    peer = show(sources["peer"], "caps").split()
    caps = [c for c in show(measured, "caps").split() if c in peer]
    size += 100 * len(caps)
    lines += [f"CAP {c}" for c in caps]
n = len((here / "calls").read_text().splitlines())
cc = (here / "cc").read_text().strip()
lines = [f"PSEC .text {size} 60000020", "PSEC .data 8 c0000040", f"SYM {size} T f", *lines,
         f"FP rustc rustc {channel(given)}", f"FP cc {n if cc == 'each' else cc}"]
if channel(given) != channel(measured):
    lines.append("FP lints warned")
out = into / "products" / action
out.mkdir(parents=True)
(out / "receipt").write_text("".join(f"{line}\n" for line in lines))
print(json.dumps({"key": "k" * 64, "digest": "d" * 64, "made": True, "runs": 1}))
'''


def _script_verdict(root: Path, name: str, words: list[str], cc: str = "cc-a", chosen: str | None = "a" * 16,
                    fail: bool = False) -> tuple[int, str, list[str], Path]:
    """scripts/size-verdict.sh with `words` over the repository of `root` with a bx of its own: its
    exit, what it said, bx's calls with each commit named by its subject, and its store of receipts."""
    import git_tree

    bin_dir, store, repo = root / name, root / f"{name}.receipts", root / "repo"
    bin_dir.mkdir()
    (bin_dir / "bx").write_text(_BX)
    (bin_dir / "bx").chmod(0o755)
    (bin_dir / "calls").write_text("")
    (bin_dir / "cc").write_text(cc)
    if chosen is not None:
        (bin_dir / "chosen").write_text(chosen)
    if fail:
        (bin_dir / "fail").write_text("")
    env = {**git_tree.clean_env(), "PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}",
           "WZ_SIZE_RECEIPTS": str(store), "GIT_CONFIG_GLOBAL": os.devnull}
    env.pop("BX_TOOLCHAIN", None)
    script = Path(__file__).resolve().parents[1] / "size-verdict.sh"
    ran = subprocess.run(["bash", str(script), *words], cwd=repo, env=env, capture_output=True, text=True,
                         check=False)
    log = subprocess.run(["git", "log", "--format=%H %s"], cwd=repo, env=env, capture_output=True, text=True,
                         check=True).stdout.split("\n")
    calls = (bin_dir / "calls").read_text()
    for line in log:
        if line:
            sha, subject = line.split(" ", 1)
            calls = calls.replace(sha, subject)
    return ran.returncode, ran.stdout + ran.stderr, calls.splitlines(), store


def selftest_script(expect: Callable[..., None]) -> None:
    """scripts/size-verdict.sh itself: each image a product of HEAD's action, of the commit measured,
    every one bound to one toolchain."""
    import git_tree

    ta = "a" * 16
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        repo = root / "repo"
        env = {**git_tree.clean_env(), "GIT_CONFIG_GLOBAL": os.devnull, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t",
               "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"}

        def git(*words: str) -> str:
            return subprocess.run(["git", *words], cwd=repo, env=env, check=True, capture_output=True,
                                  text=True).stdout.strip()

        def commit(subject: str, size: int, channel: str = "1.100.0", caps: str = "a") -> None:
            (repo / "rust-toolchain.toml").write_text(f'[toolchain]\nchannel = "{channel}"\n')
            (repo / "bytes").write_text(f"{size}\n")
            (repo / "caps").write_text(f"{caps}\n")
            git("add", "bytes", "caps", "rust-toolchain.toml")
            git("commit", "-q", "-m", subject)

        repo.mkdir()
        git("init", "-q", "-b", "main")
        commit("A", 4096)
        git("clone", "-q", "--bare", ".", str(root / "origin"))
        git("remote", "add", "origin", str(root / "origin"))
        commit("B", 4000)
        lib = repo / "scripts" / "lib"
        lib.mkdir(parents=True)
        for tool in ("size_verdict.py", "elf_facts.py", "instrumentation.py", "row_table.py", "tool_memory.py"):
            (lib / tool).write_text((Path(__file__).resolve().parent / tool).read_text())

        rc, said, calls, store = _script_verdict(root, "plain", ["nostd"])
        expect("a base and a head are products of HEAD's action, of the commit measured, by the head's "
               "toolchain file, every one bound to the toolchain bx would choose",
               rc == 0 and "delta -96" in said and calls == [
                   "--explain-toolchain bound=-",
                   f"--product size-nostd --at B --source measured=A --source toolchain=B bound={ta}",
                   f"--product size-nostd --at B --source measured=B --source toolchain=B bound={ta}"], (rc, said, calls))
        kept_base = list((store / git("rev-parse", "HEAD~1^{tree}")).glob(f"nostd.{FORM}.*"))
        expect("... and each receipt is kept under its tree, with the toolchain it was bound to",
               len(kept_base) == 1 and kept_base[0].read_text().startswith(f"HOST -\nTOOLCHAIN {ta}\n"), kept_base)
        expect("... and the diff is written where it was",
               any(p.name.endswith("-nostd.txt") for p in (store / "diff").iterdir()), list((store / "diff").iterdir()))

        rc, said, calls, _ = _script_verdict(root, "unbound", ["nostd"], chosen=None)
        expect("a fleet that records no toolchain leaves the builds unbound",
               rc == 0 and calls[1].endswith("bound=-") and "every build bound to toolchain none" in said, (rc, calls))
        rc, said, calls, _ = _script_verdict(root, "failed", ["nostd"], fail=True)
        expect("a product bx could not make is exit 2, with what bx said",
               rc == 2 and "could not be measured" in said and "the run of the action failed" in said
               and len(calls) == 2, (rc, said))
        rc, said, _, _ = _script_verdict(root, "unlike", ["nostd"], cc="each")
        expect("images of two fingerprints are not compared, though bx bound both to one toolchain",
               rc == 2 and "built by different tools" in said and "delta" not in said, said)
        rc, said, _, _ = _script_verdict(root, "nothing", ["other"])
        expect("an image the verdict does not judge is refused", rc == 2 and "no image 'other'" in said, said)
        # Red if a base can be named by hand again: a landed change is read against its first
        # parent by the postsubmit tier (scripts/lib/landing_size.py).
        rc, said, calls, _ = _script_verdict(root, "named", ["--base", "HEAD", "nostd"])
        expect("a base named by hand is refused, and nothing is measured",
               rc == 2 and "no image '--base'" in said and calls == [], (rc, said, calls))

        def land() -> None:
            """origin's main moved to HEAD, as a landing moves it, so HEAD's merge base is HEAD."""
            subprocess.run(["git", "-C", str(root / "origin"), "fetch", "-q", "--refmap=", str(repo), "HEAD:refs/heads/main"],
                           env=env, check=True, capture_output=True)

        land()
        commit("C", 4000, channel="1.101.0")
        rc, said, calls, _ = _script_verdict(root, "moved", ["nostd"])
        expect("when the toolchain moves, the base is built by the head's and its share by its own",
               rc == 0 and "toolchain moves (1.100.0 -> 1.101.0)" in said and "delta +0" in said
               and "toolchain share: flash +0" in said and calls[1:] == [
                   f"--product size-nostd --at C --source measured=B --source toolchain=C bound={ta}",
                   f"--product size-nostd --at C --source measured=C --source toolchain=C bound={ta}",
                   f"--product size-nostd --at C --source measured=B --source toolchain=B bound={ta}"], (rc, said, calls))

        land()
        commit("D", 4000, channel="1.101.0", caps="a b")
        rc, said, calls, _ = _script_verdict(root, "ship", ["ship"])
        expect("a capability turned on judges the DLLs of the common ones, the head's built with the base as "
               "its peer and the base's its whole one, and asks for the row of its value",
               rc == 1 and "share the capabilities a" in said and "turned on b: flash +100" in said
               and '"b" = "flash 100, ram 0: <why>"' in said and calls[1:] == [
                   f"--product size-ship --at D --source measured=C --source toolchain=D --source peer=C bound={ta}",
                   f"--product size-ship --at D --source measured=D --source toolchain=D --source peer=D bound={ta}",
                   f"--product size-ship --at D --source measured=D --source toolchain=D --source peer=C bound={ta}"],
               (rc, said, calls))

        # Red where a head of two merge bases is measured against one of them: either alone counts
        # what main already holds as the head's. M1 lands on main and H1 on the head over D, each
        # side merges the other's, and the bases of the head and main are M1 and H1.
        land()
        git("checkout", "-q", "-b", "mainline")
        (repo / "m").write_text("m\n")
        git("add", "m")
        git("commit", "-q", "-m", "M1")
        git("checkout", "-q", "main")
        (repo / "h").write_text("h\n")
        git("add", "h")
        git("commit", "-q", "-m", "H1")
        git("merge", "-q", "--no-ff", "-m", "H2", "mainline")
        git("checkout", "-q", "mainline")
        git("merge", "-q", "--no-ff", "-m", "M2", "main^1")
        subprocess.run(["git", "-C", str(root / "origin"), "fetch", "-q", "--refmap=", str(repo), "mainline:refs/heads/main"],
                       env=env, check=True, capture_output=True)
        git("checkout", "-q", "main")
        named = {git("rev-parse", "--short=10", f"{side}") for side in ("main^1", "mainline^1")}
        rc, said, calls, _ = _script_verdict(root, "crossed", ["nostd"])
        expect("a head of two merge bases with main is refused, the bases named, and nothing is measured",
               rc == 2 and "HEAD has 2 merge bases" in said and all(b in said for b in named)
               and "merge origin/main into HEAD" in said and calls == [], (rc, said, calls))
        git("merge", "-q", "--no-ff", "-m", "H3", "mainline")
        rc, said, calls, _ = _script_verdict(root, "one", ["nostd"])
        expect("... and once main is merged into it, the one base is what it is measured against",
               rc == 0 and f"against merge base {git('rev-parse', '--short=10', 'mainline')}" in said
               and calls[1:] == [
                   f"--product size-nostd --at H3 --source measured=M2 --source toolchain=H3 bound={ta}",
                   f"--product size-nostd --at H3 --source measured=H3 --source toolchain=H3 bound={ta}"],
               (rc, said, calls))


def selftest_instrumented(expect: Callable[..., None]) -> None:
    """A receipt of an instrumented library is refused by what the image holds, its form whatever."""
    plain = _receipt(BASE_SECTIONS, BASE_SYMBOLS)
    map_line = "RSEC   [40] __llvm_covmap     PROGBITS        0000000000000000 000000 000100 00      0   0  8\n"
    counters = map_line.replace("__llvm_covmap ", "__llvm_prf_cnts").replace("     0   0  8", " WA  0   0  8")
    for label, text, mark in (
            ("coverage's map, which the loader does not place", map_line + plain, "__llvm_covmap"),
            ("coverage's counters", counters + plain, "__llvm_prf_cnts"),
            ("a sanitizer's constructor", "SYM 40 t asan.module_ctor\n" + plain, "asan.module_ctor"),
            ("a fuzzer's counters in a DLL", "PSEC .SCOV 64 c0000040\n" + _dll(1000, "a"), ".SCOV"),
            ("coverage's map in a DLL", "PSEC .lcovmap 64 40000040\n" + _dll(1000, "a"), ".lcovmap")):
        try:
            Receipt(text, "the library")
            said = ""
        except Unreadable as err:
            said = str(err)
        expect(f"an image is not weighed where it holds {label}", "instrumented" in said and mark in said, said)


def _dll(text: int, capabilities: str, data: int = 64, compiler: str = "rustc 1.100.0") -> str:
    """The receipt of a DLL of `text` bytes of code, with each of `capabilities`."""
    return (f"PSEC .text {text} 60000020\nPSEC .rdata 1000 40000040\nPSEC .pdata 200 40000040\n"
            f"PSEC .data {data} c0000040\nPSEC .bss 32 c0000080\nPSEC .reloc 90 42000040\n"
            f"SYM {text} t wz::step\n" + "".join(f"CAP {c}\n" for c in capabilities.split())
            + f"FP rustc {compiler}\n")


def selftest_ship(expect: Callable[..., None]) -> None:
    """The `ship` image: a DLL's parts, the pair of the common capabilities and the stated values."""
    dll = Receipt(_dll(5000, "a b"), "dll")
    expect("a DLL's parts follow its sections' flags, and what the loader drops is none", dll.parts == {
        "text": 5000, "rodata": 1200, "data.rel.ro": 0, "data": 64, "bss": 32, "other": 0}, dll.parts)
    named = Receipt(_dll(1, "a").replace("wz::step", "<wz_x[ea89d7e34cdedb59]::S<[u8; 16]>>::step"), "named")
    expect("a name is read without its crates' hashes, which move with the capabilities",
           list(named.symbols) == ["t <wz_x::S<[u8; 16]>>::step"], list(named.symbols))
    expect("a DLL names its capabilities", dll.capabilities == {"a", "b"}, dll.capabilities)
    try:
        Receipt("PSEC .text many 60000020\nSYM 1 t x\nFP rustc y\n", "bad")
        expect("a DLL's section line that is none is refused", False)
    except Unreadable:
        pass
    def findings(rows: dict[str, str], base: str, common: str, head: str) -> list[str]:
        return value_findings(rows, *(Receipt(t, "r") for t in (base, common, head)))

    base, common, head = _dll(5000, "a b"), _dll(4990, "a b"), _dll(9090, "a b c", 80)
    expect("a capability's value is read over the head without it", findings(
        {"c": "flash 4116, ram 16: a door"}, base, common, head) == [], findings(
        {"c": "flash 4116, ram 16: a door"}, base, common, head))
    expect("... within what another base moves it by", findings(
        {"c": "flash 3900, ram 0: a door"}, base, common, head) == [])
    expect("one that states another value is a finding", "state what is read" in "".join(findings(
        {"c": "flash 1000, ram 16: a door"}, base, common, head)))
    expect("... a larger one too", "state what is read" in "".join(findings(
        {"c": "flash 9000, ram 16: a door"}, base, common, head)))
    expect("one with no row is a finding that prints the row", findings({}, base, common, head)[0].endswith(
        '"c" = "flash 4116, ram 16: <why>"'), findings({}, base, common, head))
    two = _dll(9090, "a b c d", 80)
    expect("two rows, and one row of two, sum to the value", findings(
        {"c": "flash 4000, ram 16: x", "d": "flash 116, ram 0: y"}, base, common, two) == []
        and findings({"c, d": "flash 4116, ram 16: x"}, base, common, two) == [])
    expect("the row asked for is what the stated ones leave", findings(
        {"c": "flash 4000, ram 16: x"}, base, common, two)[0].endswith('"d" = "flash 116, ram 0: <why>"'))
    expect("a row of what the base has says nothing of this change", findings(
        {"a": "flash 1, ram 0: x"}, base, base, base) == [])
    for what, rows in (("of a capability the profile does not have", {"z": "flash 1, ram 0: x"}),
                       ("across what is turned on and what was", {"b, c": "flash 4116, ram 16: x"}),
                       ("with no reason", {"c": "flash 4116, ram 16: "}),
                       ("whose capabilities are not in order", {"d, c": "flash 4116, ram 16: x"}),
                       ("beside another of one capability", {"c": "flash 4000, ram 16: x", "c, d": "flash 116, ram 0: y"})):
        expect(f"a row {what} is a finding", len(findings(rows, base, common, two)) == 1,
               findings(rows, base, common, two))

    with tempfile.TemporaryDirectory() as tmp:
        store = Path(tmp) / "receipts"
        src = Path(tmp) / "one"

        def put(tree: str, text: str) -> Path:
            src.write_text(text)
            return keep(store, tree, "ship", src)

        def said(*argv: str) -> tuple[int, str]:
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
                rc = main(list(argv))
            return rc, out.getvalue()

        def common_of(b: Path, h: Path) -> tuple[int, str]:
            return said("common", "--receipts", str(store), "--image", "ship", "--base-tree", "B",
                        "--head-tree", "H", str(b), str(h))

        b, h = put("B", base), put("H", head)
        name = common_name("ship", ["a", "b"])
        at = store / "B" / f"{name}.{FORM}.{b.name.rsplit('.', 1)[1]}"
        expect("one set of capabilities is one pair", common_of(b, b) == (0, "same\n"), common_of(b, b))
        expect("a capability turned on asks for the pair of the common ones, whose base is the whole base, "
               "kept under its name, and whose head is to be built",
               common_of(b, h) == (0, f"split\t{name}\ta,b\t{at}\t-\n") and at.read_text() == b.read_text()
               and not (store / "H" / name).exists() and not list((store / "H").glob(f"{name}.*")), common_of(b, h))
        expect("... and is no other receipt of the whole image", len(list((store / "B").glob(f"ship.{FORM}.*"))) == 1)
        away = put("B", _dll(5000, "a x"))
        expect("a capability turned off leaves both sides to build", common_of(away, h)
               == (0, f"split\t{common_name('ship', ['a'])}\ta\t-\t-\n")
               and not list((store / "B").glob(f"{common_name('ship', ['a'])}.*")), common_of(away, h))
        expect("two images of no common capability do not compare",
               common_of(put("B", _dll(5000, "x")), h)[0] == 2)

        rows, at = Path(tmp) / "rows.toml", Path(tmp) / "at"
        at.write_text(common)
        b = put("B", base)
        for text, rc in (('# rows\n\n"c" = "flash 4116, ram 16: a door"\n', 0), ("# rows\n\n", 1), ("no table", 2)):
            rows.write_text(text)
            got = said("value", "--label", "ship", "--rows", str(rows), str(b), str(at), str(h))
            expect(f"value exits {rc}", got[0] == rc, got)
        at.write_text(_dll(4990, "a b", compiler="rustc 1.97.0"))
        rows.write_text('# rows\n\n"c" = "flash 4116, ram 16: a door"\n')
        expect("a value is read of one fingerprint", said("value", "--label", "ship", "--rows", str(rows),
                                                          str(b), str(at), str(h))[0] == 2)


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
    cm = sub.add_parser("common")
    cm.add_argument("--receipts", required=True, type=Path)
    cm.add_argument("--image", required=True)
    cm.add_argument("--base-tree", required=True)
    cm.add_argument("--head-tree", required=True)
    cm.add_argument("base", type=Path)
    cm.add_argument("head", type=Path)
    vl = sub.add_parser("value")
    vl.add_argument("--label", required=True)
    vl.add_argument("--rows", required=True, type=Path)
    vl.add_argument("base", type=Path)
    vl.add_argument("common", type=Path)
    vl.add_argument("head", type=Path)
    kp = sub.add_parser("keep")
    kp.add_argument("--receipts", required=True, type=Path)
    kp.add_argument("--tree", required=True)
    kp.add_argument("--image", required=True)
    kp.add_argument("file", type=Path)
    sh = sub.add_parser("share")
    sh.add_argument("own", type=Path)
    sh.add_argument("judged", type=Path)
    args = parser.parse_args(argv)
    if args.mode == "share":
        return share_main(args)
    if args.mode == "common":
        return common_main(args)
    if args.mode == "value":
        return value_main(args)
    if args.mode == "keep":
        try:
            print(keep(args.receipts, args.tree, args.image, args.file))
        except (OSError, Unreadable) as err:
            print(f"size-verdict: {err}", file=sys.stderr)
            return 2
        return 0
    return compare(args.label, args.base, args.head, args.diff)


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
