#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- zenoh-c's headers in an ABI arm no package installs.

A C program is compiled against an arm by three things of zenoh-c's headers: the `Z_FEATURE_*`
switches `zenoh_configure.h` defines, the declarations the other headers put under them, and the
size and alignment `zenoh_opaque.h` gives each opaque type. The published package has them for one
arm. Building zenoh-c for another costs its whole dependency graph, and gives the same declarations:
only the switches and the opaque sizes differ, and upstream's own generator prints the sizes of
every arm (the `zenoh-c-opaque-tables` test fixture), which
scripts/check-capi-c-opaque-arms.sh holds to the installed header on the arm that is installed.

    python3 scripts/lib/zenoh_c_arm_headers.py --from <include dir> --table <arm>.stderr \
        --arm <arm> --out <new dir>
    python3 scripts/lib/zenoh_c_arm_headers.py --selftest

writes the headers of `--from` to `--out` as `<arm>` has them. Exit 1, nothing left in `--out`, where
an input does not say what the arm needs: no size record, no opaque type the table knows, or an
installed arm that lacks an axis `<arm>` has, whose declarations the package may not hold.
"""

from __future__ import annotations

import argparse
import pathlib
import re
import shutil
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import capi_c_opaque_arms  # noqa: E402
import tool_memory  # noqa: E402
import zenoh_c_archive_arm  # noqa: E402

CONFIGURE = "zenoh_configure.h"
OPAQUE = "zenoh_opaque.h"
OPAQUE_TYPE = re.compile(
    r"typedef struct ALIGN\(\d+\) (?P<name>\w+) \{\s*uint8_t _0\[\d+\];\s*\} (?P=name);")


class Refused(Exception):
    """An input that does not say what the arm needs."""


def configured(text: str, arm: str) -> str:
    """`zenoh_configure.h` with the switch of each axis `arm` lacks taken out."""
    for axis, on in zenoh_c_archive_arm.arm_axes(arm).items():
        switch = re.compile(rf"^[ \t]*#define[ \t]+Z_FEATURE_{axis}[ \t]*\n", re.M)
        if on and not switch.search(text):
            raise Refused(f"the installed headers lack Z_FEATURE_{axis}, which the {arm} arm has")
        if not on:
            text = switch.sub("", text)
    return text


def sized(text: str, sizes: dict[str, tuple[int, int]]) -> str:
    """`zenoh_opaque.h` with each type the table names of the table's size and alignment."""
    known = 0

    def of_the_arm(found: re.Match[str]) -> str:
        nonlocal known
        name = found.group("name")
        if name not in sizes:
            return found.group(0)
        known += 1
        size, align = sizes[name]
        return f"typedef struct ALIGN({align}) {name} {{\n  uint8_t _0[{size}];\n}} {name};"

    out = OPAQUE_TYPE.sub(of_the_arm, text)
    if not known:
        raise Refused("no opaque type of the installed headers is in the size table")
    return out


def write(installed: pathlib.Path, table: pathlib.Path, arm: str, out: pathlib.Path) -> None:
    sizes = capi_c_opaque_arms.upstream_sizes(table)
    if not sizes:
        raise Refused(f"{table} holds no size record")
    configure = configured((installed / CONFIGURE).read_text(), arm)
    opaque = sized((installed / OPAQUE).read_text(), sizes)
    out.mkdir(parents=True)
    for header in sorted(installed.glob("zenoh*.h")):
        shutil.copyfile(header, out / header.name)
    (out / CONFIGURE).write_text(configure)
    (out / OPAQUE).write_text(opaque)


def selftest() -> int:
    failures = []

    def expect(what: str, got: object, want: object) -> None:
        if got != want:
            failures.append(f"{what}: got {got!r}, want {want!r}")

    def refused(what: str, installed: pathlib.Path, table: pathlib.Path, arm: str,
                out: pathlib.Path) -> None:
        try:
            write(installed, table, arm, out)
        except Refused:
            expect(f"{what} leaves nothing behind", out.exists(), False)
        else:
            failures.append(f"{what} is refused")

    configure = ('#pragma once\n#define ZENOH_C "1.0.0"\n#define Z_FEATURE_SHARED_MEMORY\n'
                 "#define Z_FEATURE_TRANSPORT_WS\n#define Z_FEATURE_UNSTABLE_API\n")
    opaque = ("typedef struct ALIGN(8) z_owned_bytes_t {\n  uint8_t _0[40];\n} z_owned_bytes_t;\n"
              "typedef struct ALIGN(8) z_owned_other_t {\n  uint8_t _0[24];\n} z_owned_other_t;\n")
    with tempfile.TemporaryDirectory() as scratch:
        root = pathlib.Path(scratch)
        installed = root / "include"
        installed.mkdir()
        (installed / CONFIGURE).write_text(configure)
        (installed / OPAQUE).write_text(opaque)
        (installed / "zenoh.h").write_text("whole\n")
        table = root / "arm.stderr"
        table.write_text("error: type: z_owned_bytes_t, align: 4, size: 32\n")

        write(installed, table, "nounstable", root / "stable")
        read = {path.name: path.read_text() for path in (root / "stable").iterdir()}
        expect("neither switch is in the arm without both", read[CONFIGURE],
               '#pragma once\n#define ZENOH_C "1.0.0"\n#define Z_FEATURE_TRANSPORT_WS\n')
        expect("a type of the table has its size there, another keeps the installed one",
               read[OPAQUE], opaque.replace("ALIGN(8) z_owned_bytes_t", "ALIGN(4) z_owned_bytes_t")
               .replace("_0[40]", "_0[32]"))
        expect("any other header is copied as it is", read["zenoh.h"], "whole\n")

        write(installed, table, "unstable", root / "unstable")
        expect("an axis the arm has stays", "Z_FEATURE_UNSTABLE_API" in
               (root / "unstable" / CONFIGURE).read_text(), True)

        empty = root / "empty.stderr"
        empty.write_text("error: could not compile\n")
        refused("a table with no size record", installed, empty, "nounstable", root / "a")
        other = root / "other.stderr"
        other.write_text("type: z_owned_absent_t, align: 8, size: 8\n")
        refused("a table of no installed type", installed, other, "nounstable", root / "b")
        refused("an arm with an axis the package lacks", root / "stable", table, "unstable",
                root / "c")
    for line in failures:
        print(f"zenoh_c_arm_headers selftest FAIL: {line}", file=sys.stderr)
    if not failures:
        print("zenoh_c_arm_headers selftest: ok")
    return 1 if failures else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--selftest", action="store_true")
    parser.add_argument("--from", dest="installed", type=pathlib.Path)
    parser.add_argument("--table", type=pathlib.Path)
    parser.add_argument("--arm", choices=zenoh_c_archive_arm.ARMS)
    parser.add_argument("--out", type=pathlib.Path)
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    if None in (args.installed, args.table, args.arm, args.out):
        parser.error("--from, --table, --arm and --out are all needed")
    try:
        write(args.installed, args.table, args.arm, args.out)
    except (Refused, OSError) as why:
        print(f"zenoh_c_arm_headers FAIL: {why}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main())
