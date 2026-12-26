#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- print a lane's forms, and hold a build's features to their row.

  python3 scripts/lib/lane_forms.py --forms PATH... SET [BASE]
        the forms of SET in the tables PATH (each ends in `.toml`), one a line: the member, a
        tab, and its feature list, the features of BASE first when it is named
  python3 scripts/lib/lane_forms.py --form PATH... SET MEMBER
        the feature list of one form
  python3 scripts/lib/lane_forms.py --hold PATH... SET MEMBER ACTUAL WHAT
        0 when the form's row says ACTUAL, else 1 and the sentence a lane fails with, WHAT naming
        where ACTUAL was read

It is `row_table.forms`, `form` and `hold`, the one reader of these rows, and a program of its own
because every lane that builds forms runs it: a program run is in a lane's key by its whole text and
what that text names, and `row_table.py` names every table it checks and merges, the ledger's
documents among them, where a module is in the key by what is reached of it.
"""

from __future__ import annotations

import itertools
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import row_table  # noqa: E402
import tool_memory  # noqa: E402

#: Each mode's words after the tables: how many it takes, and what they are.
MODES = {
    "--forms": ((1, 2), "PATH... SET [BASE]"),
    "--form": ((2,), "PATH... SET MEMBER"),
    "--hold": ((4,), "PATH... SET MEMBER ACTUAL WHAT"),
}


def main(argv: list[str]) -> int:
    if not argv or argv[0] not in MODES:
        print(f"usage: lane_forms.py {' | '.join(f'{mode} {words}' for mode, (_, words) in MODES.items())}",
              file=sys.stderr)
        return 2
    mode, words = argv[0], argv[1:]
    counts, usage = MODES[mode]
    paths = list(itertools.takewhile(lambda word: word.endswith(".toml"), words))
    tail = words[len(paths):]
    if not paths or len(tail) not in counts:
        print(f"lane_forms: FAIL {mode} takes {usage}", file=sys.stderr)
        return 1
    try:
        texts = [(path, Path(path).read_text(encoding="utf-8")) for path in paths]
        if mode == "--hold":
            why = row_table.hold(texts, *tail)
            if why is not None:
                print(f"lane_forms: FAIL {why}", file=sys.stderr)
                return 1
            return 0
        tables = [row_table.parse(text) for _, text in texts]
        if mode == "--form":
            print(row_table.form(tables, *tail))
            return 0
        for member, features in row_table.forms(tables, *tail):
            print(f"{member}\t{features}")
    except (OSError, ValueError) as err:
        print(f"lane_forms: FAIL {' '.join(paths)}: {err}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
