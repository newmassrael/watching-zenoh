#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a shell's `git_tree.scratch_objects`: a command run with its git writes in a scope of its own.

  python3 scripts/lib/git_scratch.py <root> -- <command>...

`scripts/wz-verify.sh` calls it on every run of a gate, so it is in the key of every lane that runs
one, and a program run is keyed by its whole text where a module it imports is keyed by what is
reached of it (`lane_digest.py`). It is a program of its own for that: as a mode of `git_tree.py` it
put the files that module's selftest and scope rule read in each of those keys. `git_tree.py
--selftest` drives it.
"""

from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import git_tree  # noqa: E402
import tool_memory  # noqa: E402


def main(argv: list[str]) -> int:
    """The status of the command run with this process's environment and the object variables of a
    scope of the root, which keeps the caller's own index and repository variables."""
    if len(argv) < 3 or argv[1] != "--":
        print("usage: git_scratch.py <root> -- <command>...", file=sys.stderr)
        return 2
    root = Path(argv[0])
    with git_tree.scratch_objects(root):
        return subprocess.run(argv[2:], env={**os.environ, **git_tree.scope_env(root)}, check=False).returncode


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
