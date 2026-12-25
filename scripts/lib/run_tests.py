#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- build and run one `cargo test` under the run lock, keeping its messages.

  python3 scripts/lib/run_tests.py --profile DIR --messages FILE -- test ...
  python3 scripts/lib/run_tests.py --selftest

It is `artifact_reap.run_tests`, which says what the lock is held against. It is a program of its own
because `nondefault_legs.py` runs it for a leg, and a program run is in the leg's key by its whole
text, the cases of a reaper's selftest among it, where a module is there by what is reached of it.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import artifact_reap  # noqa: E402
import tool_memory  # noqa: E402


def asked(argv: list[str]) -> tuple[Path, Path, list[str]] | None:
    """The profile's directory, the messages' file and cargo's words, which are every word after the
    first `--`, a later `--` among them; None where no `--` parts them."""
    if "--" not in argv:
        return None
    cut = argv.index("--")
    parser = argparse.ArgumentParser(description="build and run a cargo test under the run lock, keeping its messages")
    parser.add_argument("--profile", required=True, type=Path)
    parser.add_argument("--messages", required=True, type=Path)
    args = parser.parse_args(argv[:cut])
    return args.profile, args.messages, argv[cut + 1:]


def selftest() -> int:
    # Red if a harness's own words, after a second `--`, are cut from cargo's or read as this program's.
    words = ["--profile", "t/debug", "--messages", "m.json", "--", "test", "-p", "a", "--", "--exact", "--profile"]
    assert asked(words) == (Path("t/debug"), Path("m.json"), words[5:]), asked(words)
    # Red if a call that names no cargo words builds something.
    assert asked(words[:4]) is None, asked(words[:4])
    print("run-tests selftest: 2 cases pass")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    call = asked(argv)
    if call is None:
        print("usage: run_tests.py --profile DIR --messages FILE -- test ...", file=sys.stderr)
        return 2
    return artifact_reap.run_tests(*call)


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
