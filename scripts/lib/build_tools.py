#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the tools a build on this machine is made with, named, and the
key a kept build is filed under so that one kept from other tools is never read as this machine's.

## Why

A build kept and read again (a target directory, a reference library) is the product of its
inputs and of the tools that made it. Cargo rebuilds when `rustc` changes and not
when the C compiler, the linker or the C library's start files do: the C driver of one machine went
from `13.3.0-6ubuntu2~24.04.1` to `~24.04.2` within a session, and what had been kept from the
first was read on as if the second had made it. A kept build is therefore filed under the key of
the tools (`key`), so other tools find nothing kept and build again, and nothing is removed by
hand.

## What names the tools (`identity`)

One `(name, value)` line each: the Rust compiler (`rustc -vV`, each line, at the toolchain the
checkout pins), the linkers and the C driver (`ld.bfd`, `ld`, `cc`, each `--version`'s first
line), the C library (`getconf GNU_LIBC_VERSION`) and the digest of each start file and static
library the C driver links into a shared library (`crt`). A tool that is absent reads `absent`.
`scripts/size-verdict.sh` writes lines of the same names from the program it runs in the measured
tree, which may be older than this module, with the linker cargo was pointed at and the image's
`.comment` beside them, and `scripts/lib/size_verdict.py` keys its receipts by all of them, with a
key of its own (`fingerprint_key`).

Usage:
    build_tools.py --print      the lines of this machine and their key
    build_tools.py --selftest
"""

from __future__ import annotations

import functools
import hashlib
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Iterable, Mapping

ROOT = Path(__file__).resolve().parents[2]

#: The tools named by the first line of their `--version`.
VERSIONED = ("ld.bfd", "ld", "cc")
#: The start files and static libraries the C driver links into a shared library.
LINKED_OBJECTS = ("crti.o", "crtn.o", "crtbeginS.o", "crtendS.o", "libgcc.a", "libgcc_s.so",
                  "libc_nonshared.a")
ABSENT = "absent"


def said(cmd: list[str], env: Mapping[str, str] | None = None, cwd: Path | None = None) -> list[str]:
    """The non-empty lines `cmd` prints, stripped, or `[ABSENT]` when it cannot run or fails."""
    try:
        got = subprocess.run(cmd, capture_output=True, text=True, env=None if env is None else dict(env),
                             cwd=cwd, check=True)
    except (OSError, subprocess.CalledProcessError):
        return [ABSENT]
    return [line.strip() for line in got.stdout.splitlines() if line.strip()] or [ABSENT]


def file_digest(path: str) -> str:
    """The first 16 hex digits of the SHA-256 of the file at `path`, or `ABSENT` when `path`
    names no file (the C driver answers a name it does not find with the name itself)."""
    if not os.path.isabs(path) or not os.path.isfile(path):
        return ABSENT
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()[:16]


def identity(env: Mapping[str, str] | None = None, cwd: Path = ROOT) -> list[tuple[str, str]]:
    """The lines that name the tools a build in `env` from `cwd` is made with (module doc)."""
    lines = [("rustc", line) for line in said(["rustc", "-vV"], env, cwd)]
    lines += [(tool, said([tool, "--version"], env, cwd)[0]) for tool in VERSIONED]
    lines.append(("glibc", said(["getconf", "GNU_LIBC_VERSION"], env, cwd)[0]))
    for name in LINKED_OBJECTS:
        lines.append(("crt", f"{name} {file_digest(said(['cc', '-print-file-name=' + name], env, cwd)[0])}"))
    return lines


def key(lines: Iterable[tuple[str, str]]) -> str:
    """The key of `lines`: the first 16 hex digits of the SHA-256 of them, each `name value`, in
    the order of their names and, under one name, in the order given (a name's lines are one
    reading, `rustc -vV`'s or the start files in turn)."""
    ordered = sorted(enumerate(lines), key=lambda item: (item[1][0], item[0]))
    text = "\n".join(f"{name} {value}" for _, (name, value) in ordered)
    return hashlib.sha256(text.encode()).hexdigest()[:16]


@functools.cache
def machine_key(c_only: bool = False) -> str:
    """The key of this machine's tools, for a build in this process's environment from the
    checkout, read once a process; of its C tools alone (no `rustc`) with `c_only`, for a build
    of C."""
    return key([line for line in identity() if not (c_only and line[0] == "rustc")])


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool, got: object = "") -> None:
        if not ok:
            failures.append(f"{what}: {got!r}")

    lines = [("rustc", "rustc 1.100.0"), ("rustc", "host: x86_64-unknown-linux-gnu"),
             ("cc", "cc (Ubuntu 13.3.0-6ubuntu2~24.04.1) 13.3.0"), ("ld", "GNU ld 2.42"),
             ("crt", "crti.o 0123456789abcdef"), ("crt", "crtn.o fedcba9876543210")]
    k = key(lines)
    expect("a key is 16 hex digits", len(k) == 16 and all(c in "0123456789abcdef" for c in k), k)
    expect("the same lines are the same key", key(list(lines)) == k)
    # Red if the key reads the order the names come in, which is how the lines are written, not what.
    expect("the order of the names is not the key's",
           key([lines[2], lines[3], lines[0], lines[1], lines[4], lines[5]]) == k)
    # Red if the C driver's package revision, the change this module was made for, keys nothing.
    bumped = [(n, v.replace("~24.04.1", "~24.04.2")) for n, v in lines]
    expect("another revision of the C driver is another key", key(bumped) != k)
    expect("another start file is another key",
           key([*lines[:5], ("crt", "crtn.o 0000000000000000")]) != k)
    expect("another linker is another key", key([*lines[:3], ("ld", "GNU ld 2.44"), *lines[4:]]) != k)
    # Red if two lines under one name may trade places: `rustc -vV` is one reading, line by line.
    expect("a name's lines are read in their order",
           key([lines[1], lines[0], *lines[2:]]) != k)
    expect("a command that cannot run is absent", said(["/nonexistent/tool", "--version"]) == [ABSENT])
    expect("a name the C driver did not find is absent", file_digest("crti.o") == ABSENT)
    with tempfile.TemporaryDirectory() as tmp:
        f = Path(tmp) / "crti.o"
        f.write_bytes(b"x")
        expect("a start file is read by its bytes",
               file_digest(str(f)) == hashlib.sha256(b"x").hexdigest()[:16], file_digest(str(f)))
    expect("the C tools alone are another key than every tool", machine_key(c_only=True) != machine_key())
    named = [n for n, _ in identity()]
    # Red if a tool the module doc names is not read.
    expect("this machine's identity names every tool",
           {"rustc", "ld.bfd", "ld", "cc", "glibc", "crt"} <= set(named)
           and named.count("crt") == len(LINKED_OBJECTS), named)
    for failure in failures:
        print(f"build_tools selftest: FAIL {failure}")
    print(f"build_tools selftest: {'FAIL' if failures else 'ok'} ({len(failures)} failure(s))")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--print"]:
        lines = identity()
        for name, value in lines:
            print(f"FP {name} {value}")
        print(f"key {key(lines)}")
        return 0
    print("usage: build_tools.py --print | --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
