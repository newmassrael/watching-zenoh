#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- every C header wz writes is ASCII.

cl reads a source file that does not open with the UTF-8 byte order mark in the code page of its
host, so a byte outside ASCII in a header a program includes is warning C4819 where that page
cannot map it, and an error in a build with /WX. A header wz writes is compiled on hosts of any code
page, so it is written in ASCII, with no mark. The headers of other projects' trees keep their own
bytes; a package that ships one outside ASCII gives it the mark (`pico_windows_package.cl_read_alike`).

The headers wz writes are every file the checkout tracks (`git ls-files`) whose name ends in one of
`SUFFIXES`, but those under a directory of `NOT_OURS`:

  vendor/        the submodules and the vendored sources of other projects
  third-party/   ring's C sources

A header a generator writes and the checkout tracks (the revision headers `abi_register` writes) is
read as it is committed, which holds its generator; one written at build time is held where a
package ships it (`pico_windows_package.header_encoding_findings`).

  python3 scripts/lib/c_header_ascii_gate.py --check
  python3 scripts/lib/c_header_ascii_gate.py --selftest

Exit codes: 0 every header wz writes is ASCII, or the selftest passed; 1 a header that is not (one
line each, its first line outside ASCII), or a checkout git cannot list; 2 usage.
"""

from __future__ import annotations

import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
#: The names of a C header.
SUFFIXES = (".h", ".h.in")
#: The directories, from the root, whose headers are other projects' and keep their bytes.
NOT_OURS = ("vendor/", "third-party/")


def ours(names: list[str]) -> list[str]:
    """The headers wz writes among `names`, paths from the root as git lists them, sorted."""
    return sorted(name for name in names if name.endswith(SUFFIXES) and not name.startswith(NOT_OURS))


def tracked(root: Path) -> list[str]:
    """Every file the checkout at `root` tracks, by its path from the root; a checkout git cannot
    list is refused (`RuntimeError`)."""
    done = subprocess.run(["git", "-C", str(root), "ls-files", "-z"], capture_output=True)
    if done.returncode != 0:
        raise RuntimeError(f"git cannot list the files of {root}: "
                           f"{done.stderr.decode('utf-8', errors='replace').strip()}")
    return [name for name in done.stdout.decode("utf-8").split("\0") if name]


def ascii_findings(name: str, data: bytes) -> list[str]:
    """What keeps the header `name` with the bytes `data` from being read alike in every code page:
    the first of its lines with a byte outside ASCII, the character it starts and how many lines
    hold one. A byte order mark is such a byte: a header wz writes needs none."""
    if data.isascii():
        return []
    lines = data.split(b"\n")
    bad = [number for number, line in enumerate(lines, 1) if not line.isascii()]
    first = lines[bad[0] - 1]
    at = next(column for column, byte in enumerate(first) if byte > 0x7F)
    char = first[at:].decode("utf-8", errors="replace")[:1]
    return [f"{name}, line {bad[0]}, column {at + 1}: U+{ord(char):04X} is outside ASCII ({len(bad)} line(s) "
            "hold such a byte): cl reads the header in its host's code page, warning C4819 where that page cannot map "
            "it and an error under /WX; write it in ASCII"]


def header_findings(root: Path, names: list[str]) -> list[str]:
    """`ascii_findings` of each header of `names` (paths from `root`), in their order."""
    out: list[str] = []
    for name in names:
        out += ascii_findings(name, (root / name).read_bytes())
    return out


def check(root: Path) -> int:
    try:
        names = ours(tracked(root))
    except RuntimeError as err:
        print(f"  c-header-ascii: {err}", file=sys.stderr)
        return 1
    found = header_findings(root, names)
    for finding in found:
        print(f"  c-header-ascii: {finding}", file=sys.stderr)
    print(f"  c-header-ascii: {len(names)} header(s) wz writes, {len(found)} outside ASCII: "
          f"{'FAIL' if found else 'OK'}")
    return 1 if found else 0


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool) -> None:
        if not ok:
            failures.append(what)

    expect("a header wz writes is one by its name outside the other projects' directories",
           ours(["b.h", "a/x.h.in", "vendor/other/include/other.h", "third-party/ring/x.h",
                 "a/vendor/y.h", "notes.md", "a.c", "x.hpp.bak"])
           == ["a/vendor/y.h", "a/x.h.in", "b.h"])
    expect("an ASCII header is no finding", ascii_findings("a.h", b"/* a - b */\r\nint a;\n") == [])
    found = ascii_findings("a.h", "/* one */\n/* a \u2014 b */\nint a;\n/* \u2026 */\n".encode("utf-8"))
    expect(f"a header with a byte outside ASCII is a finding at its first such line and column, by the "
           f"character, with how many lines hold one ({found})",
           len(found) == 1 and found[0].startswith("a.h, line 2, column 6: U+2014 is outside ASCII (2 line(s)")
           and "C4819" in found[0])
    found = ascii_findings("m.h", b"\xef\xbb\xbf/* marked */\n")
    expect(f"a header wz writes opened with the byte order mark is a finding: it needs none ({found})",
           len(found) == 1 and found[0].startswith("m.h, line 1, column 1: U+FEFF"))
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "inc").mkdir()
        (root / "inc" / "plain.h").write_bytes(b"int plain;\n")
        (root / "inc" / "dash.h").write_bytes("/* \u2500\u2500 */\n".encode("utf-8"))
        found = header_findings(root, ["inc/dash.h", "inc/plain.h"])
        expect(f"each header is read from the root, a finding by its path ({found})",
               len(found) == 1 and found[0].startswith("inc/dash.h, line 1, column 4: U+2500"))
    for failure in failures:
        print(f"  c_header_ascii_gate selftest FAIL: {failure}", file=sys.stderr)
    print(f"  c_header_ascii_gate selftest: {'FAIL' if failures else 'OK'}")
    return 1 if failures else 0


def main() -> int:
    argv = sys.argv[1:]
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check(ROOT)
    print("usage: c_header_ascii_gate.py --check | --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
