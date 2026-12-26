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
import subprocess
import sys
from pathlib import Path

#: The descriptor a program started apart says it is loaded on.
LOADED_ENV = "WZ_FORMS_LOADED_FD"


def started(argv: list[str], root: Path, log: Path) -> str:
    """Start a python program apart from the caller, its words in `log`, and wait until it is `loaded`: the tree it was
    started from may be moved then. "" when it is, else what it ended with. No clock ends the wait: the program holds the only
    other end of the pipe, so its word or its end closes it, and a loaded machine that makes it slow is no reason to say
    that nothing came of it."""
    told, tells = os.pipe()
    with open(log, "a", encoding="utf-8") as said:
        child = subprocess.Popen([sys.executable, "-I", "-B", *argv], cwd=root, stdin=subprocess.DEVNULL, stdout=said,
                                 stderr=said, start_new_session=True, pass_fds=(tells,), env={**os.environ, LOADED_ENV: str(tells)})
    os.close(tells)
    try:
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
