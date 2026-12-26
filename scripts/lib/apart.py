# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a program of scripts/lib started apart from the call that starts it, which goes on once it is loaded.

The caller's tree may be moved to another commit as soon as the caller ends, and python reads a module when it is imported: a
program that is still loading then reads half of each tree. So the program says when it read everything (`loaded`), and
who starts it waits for that word and no longer (`started`). What it holds to: the selftests of queue_forms.py and
land_making.py, which start their work so.
"""

from __future__ import annotations

import contextlib
import os
import select
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from merge_keeps_parents_gate import end_group  # noqa: E402

#: The descriptor a program started apart says it is loaded on, and how long who started it waits for the word.
LOADED_ENV, LOADED_SECS = "WZ_FORMS_LOADED_FD", 20.0


def started(argv: list[str], root: Path, log: Path, secs: float = LOADED_SECS, ends: bool = False) -> str:
    """Start a python program apart from the caller, its words in `log`, and wait until it is `loaded`: the tree it was
    started from may be moved then. "" when it is, else what came of it; one that only waits for memory runs on, or is ended
    where its caller says that nothing came of it (`ends`)."""
    told, tells = os.pipe()
    with open(log, "a", encoding="utf-8") as said:
        child = subprocess.Popen([sys.executable, "-I", "-B", *argv], cwd=root, stdin=subprocess.DEVNULL, stdout=said,
                                 stderr=said, start_new_session=True, pass_fds=(tells,), env={**os.environ, LOADED_ENV: str(tells)})
    os.close(tells)
    try:
        if not select.select([told], [], [], secs)[0]:
            if ends:
                end_group(child)
            return f"it is not loaded after {secs:.0f} s"
        if os.read(told, 1):
            return ""
    finally:
        os.close(told)
    return f"it ended {child.wait()} before it was loaded"


def loaded() -> None:
    """Tell who started this program that it reads nothing more of the tree it was started from."""
    said = os.environ.pop(LOADED_ENV, "")
    if said.isdigit():
        with contextlib.suppress(OSError):
            os.write(int(said), b".")
            os.close(int(said))
