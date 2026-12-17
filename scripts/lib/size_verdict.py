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

What one build of an image prints and `scripts/size-verdict.sh` keeps: one `RSEC <line>` for each
line of `readelf -SW` of the library, one `SYM <size> <kind> <name>` for each defined symbol of
`nm -S -C --defined-only` (kinds tTrRdDbB), and `FP <key> <value>` lines, the fingerprint of the
machine that built it. The section lines are kept as readelf writes them and read here, so the
program a build runs, which is the measured tree's, holds no reader of its own. Its first two lines
are `HOST <alias>`, the machine bx placed the build on (`.` for this one, `-` when bx named none),
which nothing reads, and `TOOLCHAIN <fingerprint>`, what bx calls the set of system tools that machine
held as the build started (bx docs/rfc/0078, 4.10; `-` when bx recorded none), which says what the
receipt's fingerprint can be built under again.

A receipt is kept under `<receipts>/<tree>/<image>.r3.<key>` (`keep`), `<key>` the digest of its
fingerprint (`fingerprint_key`): one tree has a receipt for each fingerprint it was built under,
and a build under a new one replaces none. A receipt of the older name `<image>.r3` is read as one
more receipt of its tree, of the fingerprint it holds. One with no `TOOLCHAIN` line, of before bx
recorded it, compares as any other and says nothing of how to build its fingerprint again.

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

## A pair is chosen, or built, under one fingerprint

A size does not move with a machine's load, so what a pair needs is one set of tools and never one
machine. bx has that need: a run given `--toolchain <fingerprint>` goes only to a machine that holds
that set of system tools, which bx chooses and asks again as the run starts. The compiler is the
tree's, so bx's fingerprint of the system tools and the tree give the image's. The fleet holds its
tools at one revision (bx docs/rfc/0078, 4.11), but a machine can be behind the pin or out of it (on
2026-12-13 two carried `cc (Ubuntu 13.3.0-6ubuntu2~24.04.1)` and `~24.04.2`, with other start
files), so the base and the head a verdict asks for can have been built under two fingerprints, and
a verdict that only reads the receipt of each tree stalls. `plan` decides the next step of one image
from every receipt of the two trees:

- a fingerprint both trees have a receipt under: compare that pair (the pair whose older receipt
  is newest, when there are several);
- else build the side that lacks one under the fingerprint of the newest receipt of the other side:
  under the toolchain that receipt says, then each other one a receipt of the image under that
  fingerprint says, of any tree. One a build of this verdict was already sent to for that side is
  not asked again. The fingerprint of the newest receipt is the one the fleet built last, so it is
  tried first; then each older one;
- else, when no toolchain is left for any fingerprint (no machine holds it now, or the receipts are
  of before bx recorded one), build one side where bx places it, once per side: the next step then
  builds the other side again under the toolchain that build recorded, and keeps it as one more
  receipt, so a base is built again once when the fleet's tools move;
- else nothing can be built that would pair: exit 2, naming each fingerprint the verdict looked
  for, the tools it holds and why nothing was built under it.

No machine is named to bx, and no reason to name one is given: where a run goes is bx's to say. The
receipt a build leaves is what proves its fingerprint: a build that came back under another, its
toolchain the one asked for or not, is one more receipt, never compared with a receipt of another
fingerprint.

## A landing that moves the toolchain

The compiler is the tree's, not the machine's: `rust-toolchain.toml` names it, and the fingerprint's
`rustc` lines (`rustc -vV`, run in the tree) say which one a build used. So the base built by the
head's toolchain is one more receipt of the base's tree, under its own fingerprint, and no other
key is needed: two channels that name one compiler build one image under one key, and two that do
not are two keys. What the fingerprint cannot say is how to build a side under it: a build gives
the base the head's compiler only when the base is built with the head's `rust-toolchain.toml`.
When the two name other channels (`plan --toolchain-moved`), every base is built with the head's
(`scripts/size-verdict.sh`), so the head is judged against the base under its own compiler and the
verdict judges the change of the code; a base receipt is never wanted for the head, whose compiler
is its own, so a head is not built to a fingerprint it cannot have. The base built by its own
compiler gives the toolchain's share (`share`): one line of each image, the flash and RAM the
compiler moved, which the landing's record keeps and nothing judges.

## A base a new compiler would refuse

wz's workspace denies every warning, and a newer compiler warns of code an older one took: the base
of a landing that moves the toolchain then does not compile by the head's, whatever it weighs
(rust 1.100 deprecated `fetch_update`, which a base of 1.97 calls). So a base built by the head's
toolchain is built with the lints its workspace denies or forbids brought down to warnings
(`warned`), in the manifest of the base worktree for that build alone. A lint level is no argument
of code generation, and the same tree built both ways has the same sections and the same symbols.

The build is said in its receipt: `FP lints warned`. So it is a receipt of its own beside one of the
same tree with its lints held, and it stands for a base alone (`stands_for`): it compares with a
head whose every other line it shares, and a receipt that has the line is never a head, whose lints
hold as the landing's own build holds them. The head is always built as its tree states it.

## Modes

- `compare --label L --diff FILE BASE HEAD`: print the verdict of one image from two receipts,
  write the symbols that moved to FILE (`<delta>TAB<kind> <name>`, largest first); exit 0 when
  neither flash nor RAM grew, 1 when one grew, 2 when a receipt cannot be read or the two were
  built by machines of different fingerprints.
- `plan --receipts DIR --image I [--tried SIDE@TOOLCHAIN[=WHY]]... BASE HEAD`: the next step of the
  verdict of one image between the trees BASE and HEAD, one tab-separated line: `compare <base
  receipt> <head receipt>` or `build <side> <toolchain|-> <why>` (`-`: under whichever toolchain bx
  places it); exit 2 with the fingerprints looked for and why when no pair can be built. `--tried`
  names each build this verdict already sent, with why when bx placed nothing under it.
  `--toolchain-moved`: the two trees name other toolchains, and every base is built with the head's.
- `common --receipts DIR --image I --base-tree T --head-tree T BASE HEAD`: from the receipts of two
  whole images, one tab-separated line: `same`, or `split <image> <capabilities>`, the name the pair
  of the common capabilities is kept under and those capabilities, comma-separated. A side that has
  no other capability is that pair's receipt already, and is kept under that name too.
- `value --label L --rows FILE BASE COMMON HEAD`: hold the rows of FILE to what HEAD holds over
  COMMON, the head built with the capabilities it shares with BASE (HEAD itself when it turned none
  on); exit 0 when they state it, 1 on a finding, 2 when a file cannot be read.
- `keep --receipts DIR --tree T --image I FILE`: keep FILE, one build's receipt, under the key of
  its fingerprint, and print where.
- `share --receipts DIR --image I [--built] BASE JUDGED`: the toolchain's share
  of one image: from JUDGED, the base's receipt under the head's toolchain, and a receipt of the tree
  BASE whose fingerprint differs from it in the toolchain's lines alone (`TOOLCHAIN_KEYS`), one
  tab-separated line: `share <line>`, or `build <toolchain|-> <why>` to build the base by its own
  compiler under the system tools JUDGED was built with (`-`: those bx places it on), or, with `--built` (that build was
  made), `none <why>`; exit 2 when a receipt cannot be read.
- `warned`: the workspace manifest on stdin, printed with the lints it denies or forbids brought
  down to warnings.
- `--selftest`: the verdict of synthetic receipts, a literal moved into a named table among them,
  the plans of synthetic stores of receipts, and verdicts of `scripts/size-verdict.sh` itself over a
  repository and a bx of its own.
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
from typing import NamedTuple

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
#: The two trees of a verdict, in the order a plan tries to build them when neither names a toolchain.
SIDES = ("base", "head")
#: The fingerprint's keys a plan that ends names a fingerprint by.
NAMED = ("cc", "ld", "ld.bfd", "rustc")
#: What bx names a set of system tools by (bx docs/rfc/0078, 4.10).
TOOLCHAIN = re.compile(r"[0-9a-f]{16}")
#: The fingerprint's lines a toolchain move changes: the compiler, and the digest of the library's
#: `.comment`, where the compiler names itself.
TOOLCHAIN_KEYS = frozenset(("rustc", "comment"))


#: The fingerprint's line of a base built with its denied lints brought down to warnings, and its value.
LINTS_KEY, LINTS_WARNED = "lints", "warned"
#: The header of a manifest's table, and one that states lint levels.
_TABLE = re.compile(r"^\s*\[")
_LINT_TABLE = re.compile(r"^\s*\[(?:workspace\.)?lints[.\]]")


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


def warned(manifest: str) -> str:
    """`manifest` with every lint its lint tables deny or forbid brought down to a warning."""
    out, lints = [], False
    for line in manifest.splitlines(keepends=True):
        if _TABLE.match(line):
            lints = _LINT_TABLE.match(line) is not None
        elif lints and not line.lstrip().startswith("#"):
            line = re.sub(r'"(?:deny|forbid)"', '"warn"', line)
        out.append(line)
    return "".join(out)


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
        for tree, path, receipt in ((args.base_tree, args.base, base), (args.head_tree, args.head, head)):
            if receipt.capabilities == frozenset(both):
                keep(args.receipts, tree, name, path)
    except (OSError, Unreadable) as err:
        print(f"size-verdict: {err}", file=sys.stderr)
        return 2
    print(f"split\t{name}\t{','.join(both)}")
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


def kept_name(image: str) -> re.Pattern[str]:
    """The file name of a receipt of `image` kept under a key, the key its group."""
    return re.compile(rf"{re.escape(image)}\.{FORM}\.([0-9a-f]{{16}})")


class Kept(NamedTuple):
    """One receipt of a tree: where it lies, its key, the toolchain bx built it under, when."""
    path: Path
    key: str
    toolchain: str | None
    mtime: float
    fingerprint: dict[str, list[str]]


def kept(receipts: Path, tree: str, image: str, notes: list[str]) -> list[Kept]:
    """Every receipt of `tree` for `image` that reads, one for each fingerprint, newest first. A
    receipt that does not read, or whose name holds another key than its fingerprint's, is said in
    `notes` and passed over: it is built again."""
    folder = receipts / tree
    named = kept_name(image)
    found: dict[str, Kept] = {}
    paths = sorted(p for p in folder.glob(f"{image}.{FORM}.*") if named.fullmatch(p.name))
    legacy = folder / f"{image}.{FORM}"
    for path in paths + ([legacy] if legacy.is_file() else []):
        try:
            got = Receipt(path.read_text(), str(path))
            mtime = path.stat().st_mtime
        except (OSError, Unreadable) as err:
            notes.append(f"passed over: {err}")
            continue
        key = fingerprint_key(got.fingerprint)
        m = named.fullmatch(path.name)
        if m and m.group(1) != key:
            notes.append(f"passed over: {path} holds the fingerprint {key}, not the one of its name")
            continue
        if key not in found:
            found[key] = Kept(path, key, got.toolchain, mtime, dict(got.fingerprint))
    return sorted(found.values(), key=lambda k: (-k.mtime, k.key))


def toolchains(receipts: Path, image: str) -> dict[str, list[str]]:
    """For each key, the toolchains bx built a receipt of `image` under that key with, of any tree,
    the newest first. Only a receipt's first two lines are read: its `HOST` and its `TOOLCHAIN`."""
    named = kept_name(image)
    seen: dict[str, list[tuple[float, str]]] = defaultdict(list)
    for path in receipts.glob(f"*/{image}.{FORM}.*"):
        m = named.fullmatch(path.name)
        if not m:
            continue
        try:
            with path.open() as f:
                lines = [f.readline(), f.readline()]
            mtime = path.stat().st_mtime
        except OSError:
            continue
        for line in lines:
            toolchain = toolchain_named(line[10:]) if line.startswith("TOOLCHAIN ") else None
            if toolchain is not None:
                seen[m.group(1)].append((mtime, toolchain))
    return {key: list(dict.fromkeys(t for _, t in sorted(rows, key=lambda r: (-r[0], r[1]))))
            for key, rows in seen.items()}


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


# -- the next step of one image's verdict -----------------------------------------------------

def other_side(side: str) -> str:
    return "head" if side == "base" else "base"


def held(fingerprint: dict[str, list[str]], name: str) -> str:
    """The first line the fingerprint holds of `name`."""
    return (fingerprint.get(name) or ["absent"])[0]


def toolchains_for(want: Kept, side: str, built: dict[str, list[str]],
                   tried: dict[tuple[str, str], str]) -> tuple[list[str], list[str]]:
    """The toolchains `side` can be built under to have `want`'s fingerprint, the one `want` says
    first, and why each other one is none."""
    named = list(dict.fromkeys(([want.toolchain] if want.toolchain else []) + built.get(want.key, [])))
    unfit = [f"toolchain {t}: {tried[(side, t)] or f'this verdict built the {side} under it already'}"
             for t in named if (side, t) in tried]
    if not named:
        unfit.append("no receipt says the toolchain bx built it under")
    return [t for t in named if (side, t) not in tried], unfit


def plan(base: list[Kept], head: list[Kept], built: dict[str, list[str]],
         tried: dict[tuple[str, str], str], toolchain_moved: bool = False) -> tuple[str, ...]:
    """The next step of one image's verdict (see "A pair is chosen, or built, under one
    fingerprint"): `("compare", base, head)`, `("build", side, toolchain or "-", why)` or
    `("cannot", why)`. Two receipts of different keys are never given to compare. When the toolchain
    moved, a base receipt is never wanted for the head (see "A landing that moves the toolchain"),
    and one whose lints were warned never is: the compiler that built it is not its tree's."""
    head = [h for h in head if stands_for(h.fingerprint, "head") is not None]
    pairs = [(min(b.mtime, h.mtime), b.key, b, h) for b in base for h in head
             if stands_for(b.fingerprint, "base") == h.fingerprint]
    if pairs:
        _, _, b, h = max(pairs, key=lambda p: (p[0], p[1]))
        return ("compare", str(b.path), str(h.path))
    trees = {"base": base, "head": head}
    wanted = sorted(((k, side) for side in SIDES for k in trees[side]
                     if side == "head" or not (toolchain_moved or LINTS_KEY in k.fingerprint)), key=lambda t: (-t[0].mtime, t[1]))
    looked: list[str] = []
    for want, side in wanted:
        build = other_side(side)
        fit, unfit = toolchains_for(want, build, built, tried)
        if fit:
            return ("build", build, fit[0],
                    f"the {build} under the fingerprint {want.key} of the {side}'s receipt, by toolchain {fit[0]}")
        tools = "; ".join(f"{n} {held(want.fingerprint, n)}" for n in NAMED)
        looked.append(f"fingerprint {want.key} of the {side}'s receipt ({tools}), for the {build}:")
        looked += [f"  {line}" for line in unfit]
    # Where the toolchain moved, a base first is built for a head that can still land under another
    # fingerprint and is never built to the base's.
    order = sorted(reversed(SIDES) if toolchain_moved else SIDES, key=lambda s: bool(trees[s]))
    for side in order:
        if (side, "-") not in tried:
            return ("build", side, "-", f"the {side} where bx places it: no toolchain is left for a "
                    "fingerprint of the other side's receipts" if wanted else
                    f"the {side} where bx places it: " + ("no receipt is one a head is built to" if trees["base"]
                                                          else "neither tree has a receipt"))
    for side in SIDES:
        if tried[(side, "-")]:
            looked.append(f"the {side} where bx places it: {tried[(side, '-')]}")
    return ("cannot", "no base and head of one fingerprint can be built:\n" + "\n".join(looked))


def tried_builds(words: list[str]) -> dict[tuple[str, str], str]:
    """`--tried SIDE@TOOLCHAIN[=WHY]`: each build this verdict sent, with why when bx placed nothing."""
    out: dict[tuple[str, str], str] = {}
    for word in words:
        where, _, why = word.partition("=")
        side, sep, toolchain = where.partition("@")
        if not sep or side not in SIDES or not (toolchain == "-" or TOOLCHAIN.fullmatch(toolchain)):
            raise ValueError(f"--tried {word!r}: not SIDE@TOOLCHAIN[=WHY] with SIDE base or head")
        out[(side, toolchain)] = why
    return out


def plan_main(args: argparse.Namespace) -> int:
    notes: list[str] = []
    try:
        tried = tried_builds(args.tried)
    except ValueError as err:
        print(f"size-verdict: {err}", file=sys.stderr)
        return 2
    base = kept(args.receipts, args.base, args.image, notes)
    head = kept(args.receipts, args.head, args.image, notes)
    step = plan(base, head, toolchains(args.receipts, args.image), tried, args.toolchain_moved)
    for note in notes:
        print(f"size-verdict: {args.image}: {note}", file=sys.stderr)
    if step[0] == "cannot":
        print(f"size-verdict: {args.image}: {step[1]}", file=sys.stderr)
        return 2
    print("\t".join(step))
    return 0


# -- the toolchain's share -----------------------------------------------------------------------

def toolchain_only(a: dict[str, list[str]], b: dict[str, list[str]]) -> bool:
    """Whether two fingerprints of one base differ, and only in the toolchain's lines."""
    a, b = (stands_for(f, "base") or {} for f in (a, b))
    moved = {k for k in set(a) | set(b) if a.get(k) != b.get(k)}
    return bool(moved) and moved <= TOOLCHAIN_KEYS


def share_step(own: list[Kept], judged: Kept, built: bool) -> tuple[str, ...]:
    """The toolchain's share of one image (see "A landing that moves the toolchain"): `("share",
    line)` from the newest of `own`, the base's receipts, whose fingerprint differs from `judged`'s
    in the toolchain's lines alone; else `("build", toolchain or "-", why)`, the base by its own
    compiler under the system tools `judged` was built with; else, once that build was made
    (`built`), `("none", why)`."""
    for k in own:
        if toolchain_only(k.fingerprint, judged.fingerprint):
            old = Receipt(k.path.read_text(), str(k.path))
            new = Receipt(judged.path.read_text(), str(judged.path))
            return ("share", f"toolchain share: flash {new.flash() - old.flash():+d}  "
                             f"ram {new.ram() - old.ram():+d}  ({held(k.fingerprint, 'rustc')} -> "
                             f"{held(judged.fingerprint, 'rustc')})")
    if built:
        return ("none", f"no receipt of the base by its own toolchain differs from {judged.key} in "
                        "the toolchain alone")
    why = f"the base by its own toolchain, beside {judged.key}"
    if judged.toolchain is None:
        return ("build", "-", f"{why}, where bx places it")
    return ("build", judged.toolchain, f"{why}, by the system tools it was built with, {judged.toolchain}")


def share_main(args: argparse.Namespace) -> int:
    notes: list[str] = []
    try:
        got = Receipt(args.judged.read_text(), str(args.judged))
        mtime = args.judged.stat().st_mtime
    except (OSError, Unreadable) as err:
        print(f"size-verdict: {err}", file=sys.stderr)
        return 2
    judged = Kept(args.judged, fingerprint_key(got.fingerprint), got.toolchain, mtime, dict(got.fingerprint))
    step = share_step(kept(args.receipts, args.base, args.image, notes), judged, args.built)
    for note in notes:
        print(f"size-verdict: {args.image}: {note}", file=sys.stderr)
    print("\t".join(step))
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


MANIFEST = """[workspace]
members = ["a"]  # "deny" is a word of a member's here
[workspace.lints.rust]
# "deny" in a comment stays
warnings = "deny"
unsafe_code = { level = "forbid", priority = 1 }
unused = "allow"
[workspace.lints.clippy]
all = "deny"
[profile.release]
panic = "deny"
"""


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool, got: object = "") -> None:
        if not ok:
            failures.append(f"{what}: {got!r}")

    changed = [(a, b) for a, b in zip(MANIFEST.splitlines(), warned(MANIFEST).splitlines()) if a != b]
    expect("each lint denied or forbidden is warned of, in the lint tables alone",
           len(warned(MANIFEST).splitlines()) == len(MANIFEST.splitlines())
           and [b for _, b in changed] == ['warnings = "warn"', 'unsafe_code = { level = "warn", priority = 1 }',
                                           'all = "warn"'], changed)
    expect("a package's own lint table is read as the workspace's",
           warned('[lints.rust]\nwarnings = "deny"\n') == '[lints.rust]\nwarnings = "warn"\n')
    expect("a manifest that denies nothing stays as it is", warned("[package]\nname = \"deny\"\n")
           == "[package]\nname = \"deny\"\n")
    said_manifest, stdin = io.StringIO(), sys.stdin
    sys.stdin = io.StringIO(MANIFEST)
    try:
        with contextlib.redirect_stdout(said_manifest):
            warned_rc = main(["warned"])
    finally:
        sys.stdin = stdin
    expect("warned prints the manifest of its stdin", warned_rc == 0 and said_manifest.getvalue() == warned(MANIFEST),
           said_manifest.getvalue())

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

    # -- plans: a pair is chosen, or built, under one fingerprint --
    fp_a = FINGERPRINT + "FP ld GNU ld (GNU Binutils for Ubuntu) 2.42\n"
    fp_b = fp_a.replace("cc (Ubuntu 13.3.0) 13.3.0", "cc (Ubuntu 13.3.0-6ubuntu2~24.04.2) 13.3.0")
    ta, tb, tc = "a" * 16, "b" * 16, "c" * 16

    with tempfile.TemporaryDirectory() as tmp:
        store = Path(tmp) / "receipts"
        src = Path(tmp) / "src"
        clock = [1_000_000.0]

        def put(tree: str, fingerprint: str, toolchain: str | None,
                sections: dict[str, int] = BASE_SECTIONS) -> Path:
            src.write_text("HOST pc1\n" + (f"TOOLCHAIN {toolchain}\n" if toolchain is not None else "")
                           + _receipt(sections, BASE_SYMBOLS, fingerprint))
            path = keep(store, tree, "x", src)
            clock[0] += 60
            os.utime(path, (clock[0], clock[0]))
            return path

        def step(base_tree: str, head_tree: str, tried: dict[tuple[str, str], str] | None = None,
                 moved: bool = False) -> tuple[str, ...]:
            notes: list[str] = []
            return plan(kept(store, base_tree, "x", notes), kept(store, head_tree, "x", notes),
                        toolchains(store, "x"), tried or {}, moved)

        key_a = fingerprint_key(Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, fp_a), "a").fingerprint)
        key_b = fingerprint_key(Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, fp_b), "b").fingerprint)
        expect("two fingerprints have two keys, one fingerprint one", key_a != key_b and key_a == fingerprint_key(
            Receipt(_receipt(BASE_SECTIONS, {"T f": 1}, fp_a), "a2").fingerprint), (key_a, key_b))
        a_base = put("T1", fp_a, ta)
        expect("a receipt is kept under its tree and the key of its fingerprint",
               a_base == store / "T1" / f"x.{FORM}.{key_a}"
               and a_base.read_text().startswith(f"HOST pc1\nTOOLCHAIN {ta}\n"), a_base)
        expect("its TOOLCHAIN is read, and is no line of its fingerprint",
               Receipt(a_base.read_text(), "a").toolchain == ta and a_base.name.endswith(key_a))
        expect("a TOOLCHAIN that names none is none", [toolchain_named(w) for w in ("-", "", "pc1", ta + "0")]
               == [None] * 4)

        got = step("T1", "T2")
        expect("a head with no receipt is built under the toolchain the base's receipt says, and no "
               "machine is named", got[:3] == ("build", "head", ta) and key_a in got[3] and "pc1" not in got[3], got)
        b_head = put("T2", fp_b, tb)
        got = step("T1", "T2")
        expect("a pair with different fingerprints is never compared: the older side is built again "
               "under the newest one, by its toolchain", got[:3] == ("build", "base", tb), got)
        b_base = put("T1", fp_b, tb)
        got = step("T1", "T2")
        expect("a common fingerprint receipt pair is chosen when it exists",
               got == ("compare", str(b_base), str(b_head)), got)
        expect("... and the other fingerprint's receipt of the base is kept beside it",
               a_base.exists() and len(kept(store, "T1", "x", [])) == 2)
        a_head = put("T2", fp_a, ta)
        got = step("T1", "T2")
        expect("of two common fingerprints, the pair whose older receipt is newest is chosen",
               got == ("compare", str(b_base), str(b_head)), got)
        for base_tree, head_tree in (("T1", "T2"), ("T2", "T1")):
            got = step(base_tree, head_tree)
            if got[0] == "compare":
                keys = {kept_name("x").fullmatch(Path(p).name).group(1) for p in got[1:]}
                expect("a compared pair shares one key", len(keys) == 1, got)

        put("T3", fp_a, ta)
        away = "bx: no build machine can take it: it holds toolchain " + tb
        got = step("T3", "T4", {("head", ta): away})
        expect("when no machine holds the toolchain of the base's receipt, the head is built where bx "
               "places it", got[:3] == ("build", "head", "-"), got)
        put("T4", fp_b, tb)
        got = step("T3", "T4", {("head", ta): away, ("head", "-"): ""})
        expect("... and the base is built again under the toolchain that build recorded",
               got[:3] == ("build", "base", tb) and key_b in got[3], got)
        put("T3", fp_b, tb)
        got = step("T3", "T4", {("head", ta): away, ("head", "-"): "", ("base", tb): ""})
        expect("... which is kept beside the old one, and the pair compared",
               got[0] == "compare" and len(kept(store, "T3", "x", [])) == 2, got)

        put("T5a", fp_a, ta)
        put("T5b", fp_a, tc)
        put("T5", fp_a, ta)
        got = step("T5", "T6", {("head", ta): away})
        expect("another toolchain a receipt of the fingerprint says is built under before bx chooses",
               got[:3] == ("build", "head", tc), got)
        expect("the toolchains of a key are read off every tree's receipts, the newest first, each once",
               toolchains(store, "x")[key_a] == [ta, tc], toolchains(store, "x"))

        got = step("T9", "T10")
        expect("when neither tree has a receipt, the base is built where bx places it",
               got[:3] == ("build", "base", "-"), got)
        got = step("T9", "T10", {("base", "-"): "bx: no machine can take the run now"})
        expect("... and the head, when the base could not be placed", got[:3] == ("build", "head", "-"), got)

        fp_c = fp_a.replace("rustc 1.100.0", "rustc 1.101.0")
        key_c = fingerprint_key(Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, fp_c), "c").fingerprint)
        put("T11", fp_c, None)
        got = step("T11", "T12")
        expect("a receipt of before bx recorded a toolchain leaves the other side to bx",
               got[:3] == ("build", "head", "-"), got)
        got = step("T11", "T12", {("head", "-"): "", ("base", "-"): "bx: no machine can take the run now"})
        expect("when nothing that would pair can be built, the plan says so",
               got[0] == "cannot" and key_c in got[1] and "cc (Ubuntu 13.3.0) 13.3.0" in got[1]
               and "no receipt says the toolchain" in got[1] and "no machine can take the run now" in got[1], got)
        put("T12", fp_a.replace("glibc 2.39", "glibc 2.40"), ta)
        got = step("T11", "T12", {("base", ta): away, ("base", "-"): "", ("head", "-"): ""})
        expect("... with why each toolchain was none, and two fingerprints still do not compare",
               got[0] == "cannot" and f"toolchain {ta}: {away}" in got[1], got)
        got = step("T11", "T12", {("base", ta): "", ("base", "-"): "", ("head", "-"): ""})
        expect("a toolchain whose build came back under another fingerprint is not asked again",
               got[0] == "cannot" and f"toolchain {ta}: this verdict built the base under it already" in got[1], got)

        # A landing that moves the toolchain: the base is judged under the head's compiler.
        fp_new = fp_a.replace("rustc 1.100.0", "rustc 1.101.0").replace("aaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbb")
        key_new = fingerprint_key(Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, fp_new), "n").fingerprint)
        own_base = put("T13", fp_a, ta)
        got = step("T13", "T14")
        expect("a head is built under a base's fingerprint while the toolchain stays",
               got[:3] == ("build", "head", ta), got)
        got = step("T13", "T14", moved=True)
        expect("when the toolchain moved, no base receipt is wanted for the head: bx places the head",
               got[:3] == ("build", "head", "-"), got)
        new_head = put("T14", fp_new, tb)
        got = step("T13", "T14", moved=True)
        expect("... and the base is built under the head's fingerprint, by the toolchain the head was built with",
               got[:3] == ("build", "base", tb) and key_new in got[3], got)
        new_base = put("T13", fp_new, tb, {**BASE_SECTIONS, ".text": 4160, ".bss": 120})
        got = step("T13", "T14", moved=True)
        expect("... and the head is judged against the base under its own compiler",
               got == ("compare", str(new_base), str(new_head)), got)

        def judged_of(path: Path) -> Kept:
            r = Receipt(path.read_text(), str(path))
            return Kept(path, fingerprint_key(r.fingerprint), r.toolchain, path.stat().st_mtime, dict(r.fingerprint))

        got = share_step(kept(store, "T13", "x", []), judged_of(new_base), False)
        expect("the toolchain's share is the base's move from its own compiler to the head's",
               got == ("share", "toolchain share: flash +64  ram -8  "
                                "(rustc 1.100.0 (0ef1bc386 2026-11-27) -> rustc 1.101.0 (0ef1bc386 2026-11-27))"), got)
        expect("two fingerprints differ in the toolchain alone, not when one, not when another tool",
               toolchain_only(Receipt(own_base.read_text(), "o").fingerprint, Receipt(new_base.read_text(), "n").fingerprint)
               and not toolchain_only(Receipt(own_base.read_text(), "o").fingerprint,
                                      Receipt(own_base.read_text(), "o").fingerprint)
               and not toolchain_only(Receipt(_receipt(BASE_SECTIONS, BASE_SYMBOLS, fp_b), "b").fingerprint,
                                      Receipt(new_base.read_text(), "n").fingerprint))
        put("T15", fp_a.replace("cc (Ubuntu 13.3.0) 13.3.0", "cc (Ubuntu 13.3.0-9) 13.3.0"), ta)
        new_base15 = put("T15", fp_new, tb)
        got = share_step(kept(store, "T15", "x", []), judged_of(new_base15), False)
        expect("a base by its own compiler under other tools gives no share: it is built under the "
               "toolchain of the judged base", got[:2] == ("build", tb) and key_new in got[2], got)
        got = share_step(kept(store, "T15", "x", []), judged_of(new_base15), True)
        expect("... and once that build was made, the share is said to be none, not judged",
               got[0] == "none" and key_new in got[1], got)
        old_base = put("T16", fp_new, None)
        got = share_step(kept(store, "T16", "x", []), judged_of(old_base), False)
        expect("a judged base that says no toolchain gives a build bx places", got[:2] == ("build", "-"), got)

        # A base the head's compiler would refuse, built with its denied lints as warnings.
        fp_warned = fp_new + f"FP {LINTS_KEY} {LINTS_WARNED}\n"
        new_head18 = put("T18", fp_new, tb)
        own_base17 = put("T17", fp_a, ta)
        lax_base = put("T17", fp_warned, tb)
        expect("a base whose lints were warned is a receipt of its own", lax_base.name != new_head18.name
               and own_base17 != lax_base, lax_base)
        got = step("T21", "T22", moved=True)
        expect("with no receipt of either, the head is built first when the toolchain moved",
               got[:3] == ("build", "head", "-") and "neither tree has a receipt" in got[3], got)
        expect("... and the base when it stays", step("T21", "T22")[:3] == ("build", "base", "-"))
        got = step("T17", "T22", moved=True)
        expect("... and a base's receipt is not said to be missing", got[:3] == ("build", "head", "-")
               and "neither" not in got[3], got)
        got = step("T17", "T18", moved=True)
        expect("... which the head whose every other line it shares is judged against",
               got == ("compare", str(lax_base), str(new_head18)), got)
        got = share_step(kept(store, "T17", "x", []), judged_of(lax_base), False)
        expect("... and the toolchain's share is read from it", got[0] == "share", got)
        held_base = put("T17", fp_new, tb)
        got = share_step([k for k in kept(store, "T17", "x", []) if k.path != own_base17], judged_of(lax_base),
                         True)
        expect("the same base with its lints held is no base by another toolchain",
               got[0] == "none" and held_base.exists(), got)
        put("T19", fp_warned, tb)
        got = step("T18", "T19", moved=True)
        expect("a receipt whose lints were warned is never the head: the head is built as its tree states it",
               got[:2] == ("build", "head"), got)
        got = step("T19", "T20")
        expect("... and, built by another toolchain than its tree's, is never wanted for a head",
               got[0] == "build" and got[2] == "-", got)
        lax, strict = (Receipt(p.read_text(), str(p)) for p in (lax_base, new_head18))
        expect("compare takes the lints' line from the base alone",
               unlike(lax, strict) == [] and unlike(strict, lax) == ["lints: - | warned"]
               and unlike(lax, lax) == ["lints: warned | warned"], (unlike(strict, lax), unlike(lax, lax)))

        legacy = store / "T7" / f"x.{FORM}"
        legacy.parent.mkdir(parents=True)
        legacy.write_text(_receipt(BASE_SECTIONS, BASE_SYMBOLS, fp_b))
        os.utime(legacy, (clock[0] + 600, clock[0] + 600))
        got = step("T7", "T2")
        expect("a receipt of the older name is read under the fingerprint it holds",
               got == ("compare", str(legacy), str(b_head)), got)
        got = step("T7", "T8")
        expect("... and is built against under a toolchain another receipt of its key says",
               got[:3] == ("build", "head", tb), got)

        wrong = store / "T8" / f"x.{FORM}.{key_b}"
        wrong.parent.mkdir(parents=True, exist_ok=True)
        wrong.write_text("HOST pc9\nTOOLCHAIN " + tc + "\n" + _receipt(BASE_SECTIONS, BASE_SYMBOLS, fp_a))
        notes = []
        expect("a receipt whose name holds another key is passed over, and said",
               kept(store, "T8", "x", notes) == [] and "not the one of its name" in " ".join(notes), notes)
        expect("--tried is read", tried_builds([f"base@{ta}=it does not answer", "head@-"])
               == {("base", ta): "it does not answer", ("head", "-"): ""})
        for word in (f"middle@{ta}", "head@pc1"):
            try:
                tried_builds([word])
                failures.append(f"--tried {word} is read")
            except ValueError:
                pass

        quiet = io.StringIO()
        with contextlib.redirect_stdout(quiet), contextlib.redirect_stderr(quiet):
            same_rc = main(["plan", "--receipts", str(store), "--image", "x", "T1", "T2"])
            cannot_rc = main(["plan", "--receipts", str(store), "--image", "x", "--tried", "head@-",
                              "--tried", "base@-=refused", "T11", "T22"])
        expect("plan prints one tab-separated step, exit 0",
               same_rc == 0 and quiet.getvalue().startswith(f"compare\t{b_base}\t{b_head}\n"), quiet.getvalue())
        expect("plan exits 2 when nothing that would pair can be built", cannot_rc == 2, cannot_rc)
        said = io.StringIO()
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(quiet):
            share_rc = main(["share", "--receipts", str(store), "--image", "x", "T13", str(new_base)])
            moved_rc = main(["plan", "--receipts", str(store), "--image", "x", "--toolchain-moved", "T13", "T14"])
            unread_rc = main(["share", "--receipts", str(store), "--image", "x", "T13", str(src) + ".absent"])
        expect("share prints one tab-separated line, exit 0, and plan reads --toolchain-moved",
               share_rc == 0 and moved_rc == 0 and said.getvalue().startswith("share\ttoolchain share: flash +64")
               and f"compare\t{new_base}\t{new_head}" in said.getvalue(), said.getvalue())
        expect("share exits 2 when the judged receipt cannot be read", unread_rc == 2, unread_rc)

    selftest_instrumented(expect)
    selftest_ship(expect)
    selftest_script(expect)

    for failure in failures:
        print(f"size_verdict selftest: FAIL {failure}")
    print(f"size_verdict selftest: {'FAIL' if failures else 'ok'} ({len(failures)} failure(s))")
    return 1 if failures else 0


#: A bx for a verdict of the selftest: its machines are the lines of the file fleet beside it, each
#: an alias, the toolchain it holds and its cc's revision (`each`: another one for every build). It
#: places a run on the first machine the run can go to, or on none, and builds an image as large as the
#: tree's file bytes says. Each call is a line of the file calls: its label, its toolchain, its machine.
_BX = r'''#!/usr/bin/env python3
import os, pathlib, sys
here = pathlib.Path(__file__).resolve().parent
words = sys.argv[1:sys.argv.index("--")] if "--" in sys.argv else ["--asked", " ".join(sys.argv[1:])]
opts = dict(zip(words[::2], words[1::2]))
toolchain, named = opts.get("--toolchain", "-"), opts.get("--host") or os.environ.get("BX_HOST_REASON")
with (here / "calls").open("a") as calls:
    calls.write(f"{opts.get('--label', opts.get('--asked'))} {toolchain} {'named' if named else 'bx'}\n")
fleet = [line.split() for line in (here / "fleet").read_text().splitlines()]
fit = [m for m in fleet if toolchain in ("-", m[1]) and opts.get("--host", m[0]) == m[0]]
if not fit:
    print("bx: BX_RUN_CAUSE=unplaced scope=fleet")
    sys.exit("bx: no build machine can take it. Nothing was run.")
alias, holds, cc = fit[0]
n = len((here / "calls").read_text().splitlines())
size = int(pathlib.Path("bytes").read_text())
log = here / f"log{n}"
log.write_text(f"# bx\nPSEC .text {size} 60000020\nPSEC .data 8 c0000040\nSYM {size} T f\n"
               f"# toolchain: {holds} host={alias}\nFP rustc rustc 1\nFP cc {n if cc == 'each' else cc}\n")
print(f"bx: WHERE=remote host={alias}  quote as: {alias}\nbx: exit=0 in 1s - full log: {log}")
'''


def _script_verdict(root: Path, name: str, fleet: list[str], kept_base: str | None) -> tuple[int, str, list[str], list[str]]:
    """scripts/size-verdict.sh of the `nostd` image over the repository of `root` with a bx whose
    machines are `fleet`, the base's receipt `kept_base` (its first lines and its fingerprint's) kept
    before it: its exit, what it said, bx's calls without their tree, and the cc of each receipt of
    the base after it."""
    import git_tree

    bin_dir, store, repo = root / name, root / f"{name}.receipts", root / "repo"
    bin_dir.mkdir()
    for tool, text in (("bx", _BX), ("bx-wt", "#!/bin/sh\n")):
        (bin_dir / tool).write_text(text)
        (bin_dir / tool).chmod(0o755)
    (bin_dir / "fleet").write_text("".join(f"{m}\n" for m in fleet))
    (bin_dir / "calls").write_text("")
    env = {**git_tree.clean_env(), "PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}",
           "WZ_SIZE_RECEIPTS": str(store), "WZ_SIZE_BASE_WT": str(root / "base"), "GIT_CONFIG_GLOBAL": os.devnull}
    env.pop("BX_HOST_REASON", None)
    tree = subprocess.run(["git", "rev-parse", "HEAD~1^{tree}"], cwd=repo, env=env, capture_output=True, text=True,
                          check=True).stdout.strip()
    if kept_base is not None:
        receipt = root / f"{name}.kept"
        receipt.write_text(kept_base + "PSEC .text 4096 60000020\nPSEC .data 8 c0000040\nSYM 4096 T f\n")
        keep(store, tree, "nostd", receipt)
    script = Path(__file__).resolve().parents[1] / "size-verdict.sh"
    ran = subprocess.run(["bash", str(script), "--base", "HEAD~1", "nostd"], cwd=repo, env=env, capture_output=True,
                         text=True, check=False)
    calls = [re.sub(r"^size-nostd-[0-9a-f]{10} ", "", line) for line in (bin_dir / "calls").read_text().splitlines()]
    compilers = sorted(k.fingerprint["cc"][0] for k in kept(store, tree, "nostd", []))
    return ran.returncode, ran.stdout + ran.stderr, calls, compilers


def selftest_script(expect: Callable[..., None]) -> None:
    """scripts/size-verdict.sh itself: a pair needs one set of tools and no machine by name."""
    import git_tree

    ta, tb = "a" * 16, "b" * 16
    old = f"HOST pc6\nTOOLCHAIN {ta}\nFP rustc rustc 1\nFP cc cc-a\n"
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        repo = root / "repo"
        env = {**git_tree.clean_env(), "GIT_CONFIG_GLOBAL": os.devnull, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t",
               "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"}

        def git(*words: str) -> None:
            subprocess.run(["git", *words], cwd=repo, env=env, check=True, capture_output=True)

        repo.mkdir()
        git("init", "-q", "-b", "main")
        (repo / "rust-toolchain.toml").write_text('channel = "1.100.0"\n')
        for size in (4096, 4000):
            (repo / "bytes").write_text(f"{size}\n")
            git("add", "bytes", "rust-toolchain.toml")
            git("commit", "-q", "-m", f"{size}")
        git("clone", "-q", "--bare", ".", str(root / "origin"))
        git("remote", "add", "origin", str(root / "origin"))
        git("worktree", "add", "-q", "--detach", str(root / "base"))
        lib = repo / "scripts" / "lib"
        lib.mkdir(parents=True)
        for tool in ("size_verdict.py", "elf_facts.py", "instrumentation.py", "row_table.py", "tool_memory.py"):
            (lib / tool).write_text((Path(__file__).resolve().parent / tool).read_text())

        got = _script_verdict(root, "lent", [f"pc2 {ta} cc-a", f"pc3 {tb} cc-b"], old)
        expect("a base another machine built, which the fleet has lent out, is judged with no machine named",
               got[0] == 0 and got[2] == [f"{ta} bx"] and "delta -96" in got[1], got)
        got = _script_verdict(root, "moved", [f"pc3 {tb} cc-b"], old)
        expect("when no machine holds the base's tools, the base is built once again under the head's, and kept",
               got[0] == 0 and got[2] == [f"{ta} bx", "- bx", f"{tb} bx"] and got[3] == ["cc-a", "cc-b"], got)
        got = _script_verdict(root, "unsaid", [f"pc2 {ta} cc-a"], old.replace(f"TOOLCHAIN {ta}\n", ""))
        expect("a receipt of before bx recorded its toolchain is judged against where the head's is its own",
               got[0] == 0 and got[2] == ["- bx"] and got[3] == ["cc-a"], got)
        got = _script_verdict(root, "unlike", [f"pc2 {ta} each"], old)
        expect("images of two fingerprints are not compared, though bx says one toolchain of both",
               got[0] == 2 and "no base and head of one fingerprint" in got[1] and "delta" not in got[1]
               and len(got[3]) == 3 and all(c.endswith(" bx") for c in got[2]), got)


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
        expect("one set of capabilities is one pair", common_of(b, b) == (0, "same\n"), common_of(b, b))
        expect("a capability turned on asks for the pair of the common ones",
               common_of(b, h) == (0, f"split\t{name}\ta,b\n"), common_of(b, h))
        expect("... whose base is the whole base, built already, and whose head is not",
               len(kept(store, "B", name, [])) == 1 and not kept(store, "H", name, []))
        expect("... and is no receipt of the whole image", len(kept(store, "B", "ship", [])) == 1)
        away = put("B", _dll(5000, "a x"))
        expect("a capability turned off leaves both sides to build", common_of(away, h)
               == (0, f"split\t{common_name('ship', ['a'])}\ta\n")
               and not kept(store, "B", common_name("ship", ["a"]), []), common_of(away, h))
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
    sub.add_parser("warned")
    cmp = sub.add_parser("compare")
    cmp.add_argument("--label", required=True)
    cmp.add_argument("--diff", required=True, type=Path)
    cmp.add_argument("base", type=Path)
    cmp.add_argument("head", type=Path)
    pln = sub.add_parser("plan")
    pln.add_argument("--receipts", required=True, type=Path)
    pln.add_argument("--image", required=True)
    pln.add_argument("--tried", action="append", default=[])
    pln.add_argument("--toolchain-moved", action="store_true")
    pln.add_argument("base")
    pln.add_argument("head")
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
    sh.add_argument("--receipts", required=True, type=Path)
    sh.add_argument("--image", required=True)
    sh.add_argument("--built", action="store_true")
    sh.add_argument("base")
    sh.add_argument("judged", type=Path)
    args = parser.parse_args(argv)
    if args.mode == "warned":
        sys.stdout.write(warned(sys.stdin.read()))
        return 0
    if args.mode == "plan":
        return plan_main(args)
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
