#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a library's defined symbols, by the names a reader writes.

LTO ends the name of a function another unit calls with `.llvm.<n>`, and a binutils older than 2.39
reads no v0 name that ends so: its `nm -C` prints it mangled. A gate that looks such a function up by
its Rust name finds it on one machine and not on another, and where the gate asks that a function be
GONE it reads the unread name as gone. So the suffix is cut before a name is read, whatever binutils
the machine has.

The size images (scripts/lib/size_image.py) are read by `nm -C` of the binutils their compiler is
pinned with, which reads every name whole.

    symbol_listing.py LIBRARY        the listing of `nm --defined-only`, its names demangled
    symbol_listing.py --selftest
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
from pathlib import Path
from typing import Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))

import tool_memory  # noqa: E402

#: A v0 name that ends a line of a listing, and what a toolchain put after it.
SUFFIXED = re.compile(r"(?m)(?<= )(_R[0-9A-Za-z_]+)\.\S*$")


def without_suffixes(listing: str) -> str:
    """`listing`, an `nm` listing, with nothing after a v0 name."""
    return SUFFIXED.sub(r"\1", listing)


def said(command: list[str], given: str | None) -> str:
    """What `command` prints when it is given `given` on its standard input."""
    return subprocess.run(command, input=given, capture_output=True, text=True, check=True).stdout


def listed(ask: Callable[[list[str], str | None], str], library: str, flags: tuple[str, ...]) -> str:
    """The listing `defined` gives, of the programs `ask` runs."""
    listing = ask(["nm", "--defined-only", *flags, library], None)
    return ask(["c++filt", "--no-verbose"], without_suffixes(listing))


def defined(library: str | os.PathLike[str], *flags: str) -> str:
    """The defined symbols of `library` as `nm` lists them under `flags`, each by the name a reader
    writes."""
    return listed(said, os.fspath(library), flags)


def selftest() -> int:
    ran, failed = 0, []

    def expect(what: str, got: object, want: object) -> None:
        nonlocal ran
        ran += 1
        if got != want:
            failed.append(f"{what}: {got!r}, not {want!r}")

    row = "0000000000001000 0000000000000010 t "
    v0 = "_RNvNtCs1234_4wz_a1b4send"
    expect("a v0 name", without_suffixes(f"{row}{v0}\n"), f"{row}{v0}\n")
    expect("a v0 name LTO ended with a suffix", without_suffixes(f"{row}{v0}.llvm.1234567\n"), f"{row}{v0}\n")
    expect("a C name keeps what follows its dot", without_suffixes(f"{row}main.cold\n"), f"{row}main.cold\n")
    expect("every line is read and none is lost",
           without_suffixes(f"{row}{v0}.llvm.1\n{row}main\n{row}{v0}.cold\n"), f"{row}{v0}\n{row}main\n{row}{v0}\n")

    asked: list[tuple[list[str], str | None]] = []

    def answer(command: list[str], given: str | None) -> str:
        asked.append((command, given))
        return f"{row}{v0}.llvm.7\n" if command[0] == "nm" else f"{row}wz_a::b::send\n"

    expect("the listing is the demangler's", listed(answer, "lib.so", ("-S",)), f"{row}wz_a::b::send\n")
    expect("nm is asked under the caller's flags, and the demangler of names with no suffix", asked,
           [(["nm", "--defined-only", "-S", "lib.so"], None), (["c++filt", "--no-verbose"], f"{row}{v0}\n")])
    for line in failed:
        print(f"  selftest FAIL {line}")
    print(f"symbol_listing selftest: {'FAIL' if failed else 'OK'} ({ran} arms)")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) != 1 or argv[0].startswith("-"):
        print("usage: symbol_listing.py LIBRARY | --selftest", file=sys.stderr)
        return 2
    try:
        sys.stdout.write(defined(argv[0]))
    except (OSError, subprocess.CalledProcessError) as why:
        print(f"symbol_listing: {argv[0]} was not read: {why}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
