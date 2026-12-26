#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- print the legs of a table of legs, one a line.

  python3 scripts/lib/leg_table.py PATH   the name, a tab, and `package|scope|tokens|filter|handoff`
                                          with the tokens joined by commas

It is `row_table.legs`, the one reader and the one judge of a leg's rows. It is a program of its own
because each leg of the table is a unit, and a program run is in the unit's key by its whole text,
the other tables `row_table.py` checks and merges among it, where a module is there by what is
reached of it.
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import row_table  # noqa: E402
import tool_memory  # noqa: E402


def main(argv: list[str]) -> int:
    if len(argv) != 1:
        print("usage: leg_table.py PATH", file=sys.stderr)
        return 2
    try:
        listed = row_table.legs(row_table.parse(Path(argv[0]).read_text(encoding="utf-8")))
    except (OSError, ValueError) as err:
        print(f"leg_table: FAIL {argv[0]}: {err}", file=sys.stderr)
        return 1
    for leg in listed:
        print(f"{leg.name}\t{leg.row}")
    return 0


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
