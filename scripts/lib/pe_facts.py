#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the section table of a PE image, read from its bytes, without a
tool of the toolchain's.

The one reader of a PE image's section table for the tools of scripts/lib, in the standard library
only, as `elf_facts.py` is for an ELF: the Windows package's sizes and tables
(`pico_windows_package.pe_sections`, `pe_directories`) read the same rows. The check of a packaged
file's names (`shipped_names.pe_code_spans`) reads the table itself, beside the data directories
it holds a code section to.

A row is a section's name, its address and size in memory, the bytes the file stores of it and
where, and its characteristics, whose `SCN_MEM_EXECUTE` bit says its bytes run. Bytes that are no PE image, or whose section table runs past the file, are a
`PeError` naming what is missing, never an empty table.
"""

from __future__ import annotations

from dataclasses import dataclass

#: A section whose bytes run (IMAGE_SCN_MEM_EXECUTE).
SCN_MEM_EXECUTE = 0x20000000


class PeError(ValueError):
    """The bytes are no PE image this reader can read."""


@dataclass(frozen=True)
class Section:
    """A row of the section table: name, address and size in memory, the bytes stored of it and
    their file offset, and its characteristics."""
    name: str
    rva: int
    size: int
    stored: int
    offset: int
    flags: int



def sections(image: bytes) -> list[Section]:
    """Every row of the section table of a PE image, in its order."""
    if len(image) < 0x40 or image[:2] != b"MZ":
        raise PeError("not a PE image: no MZ header")
    pe = int.from_bytes(image[0x3C:0x40], "little")
    if image[pe:pe + 4] != b"PE\0\0":
        raise PeError("not a PE image: no PE signature where the MZ header points")
    coff = pe + 4
    count = int.from_bytes(image[coff + 2:coff + 4], "little")
    optional = int.from_bytes(image[coff + 16:coff + 18], "little")
    table = coff + 20 + optional
    out: list[Section] = []
    for i in range(count):
        row = image[table + 40 * i:table + 40 * (i + 1)]
        if len(row) < 40:
            raise PeError("not a PE image: its section table runs past the file")
        out.append(Section(row[:8].rstrip(b"\0").decode("ascii", "replace"),
                           int.from_bytes(row[12:16], "little"), int.from_bytes(row[8:12], "little"),
                           int.from_bytes(row[16:20], "little"), int.from_bytes(row[20:24], "little"),
                           int.from_bytes(row[36:40], "little")))
    return out

