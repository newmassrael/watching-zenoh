# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the line a text of a TOML document stands on:
`wz_config.read_decl_toml` gives the values of a descriptor and not where they were written, and a
refusal of one names its line."""

from __future__ import annotations

import re

#: The line a key begins on, with the quote its text runs to when it is one that may hold line ends.
_ENTRY = re.compile(r"""(\w+)\s*=\s*('''|\"""\")?""")
_TABLE = re.compile(r"\[\[\s*['\"]?([A-Za-z0-9_-]+)['\"]?\s*\]\]")


def tables(text: str) -> list[tuple[str, int]]:
    """Each `[[name]]` of the document in order, with its line; one inside a string is text."""
    found: list[tuple[str, int]] = []
    until: str | None = None
    for at, line in enumerate(text.split("\n"), 1):
        if until is not None:
            until = None if until in line else until
        elif header := _TABLE.fullmatch(line.strip()):
            found.append((header[1], at))
        elif (entry := _ENTRY.match(line)) and entry[2] and entry[2] not in line[entry.end():]:
            until = entry[2]
    return found


def line_of(text: str, key: str, nth: int = 1, table: int = 0) -> int:
    """The line of the document `text` holding line `nth` of `key`'s text, the text of a `'''`
    string less the empty lines before it: of the key in the table whose header is line `table`, or
    before any table when it is 0. A string on one line is on its key's; a key that is not there is
    on its table's."""
    lines = text.split("\n")
    until: str | None = None
    for at, line in enumerate(lines[table:], table + 1):
        if until is not None:
            if until in line:
                until = None
            continue
        if _TABLE.fullmatch(line.strip()):
            break
        entry = _ENTRY.match(line)
        if entry is None:
            continue
        quote, rest = entry[2], line[entry.end():]
        if entry[1] != key:
            until = quote if quote and quote not in rest else None
            continue
        if not quote:
            return at
        first = at if rest else at + 1
        while not rest and first < len(lines) and not lines[first - 1]:
            first += 1
        return first + nth - 1
    return table or 1
