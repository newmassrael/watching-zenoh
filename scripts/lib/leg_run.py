#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- plan and run the legs of a table: what `nondefault-tests-gate.sh` calls.

  python3 scripts/lib/leg_run.py plan --records <file> --weights <tsv> --build-weights <tsv> [...]
  python3 scripts/lib/leg_run.py shard ...   the table indices of one shard's legs
  python3 scripts/lib/leg_run.py run ...     build and run them

The three are `nondefault_legs.legs_mode`, whose module says what each does. This is a program of its
own because each leg is a unit, and a program run is in the unit's key by its whole text, where a
module it imports is there by what is reached of it (`lane_digest.py`): `nondefault_legs.py` also
derives the forms a change asks for, which loads the planner of every lane.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import nondefault_legs  # noqa: E402
import tool_memory  # noqa: E402


def arguments() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Plan and run the legs of a table.")
    nondefault_legs.run_arguments(parser.add_subparsers(dest="mode", required=True))
    return parser


def main(argv: list[str]) -> int:
    return nondefault_legs.legs_mode(arguments().parse_args(argv))


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
