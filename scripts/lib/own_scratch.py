#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a scratch directory named by the process that made it, so that one a killed
run left is taken away by the next run and a live run's never is. derived_merge.py --selftest holds it.

It imports nothing of the tree, so an action over it is made again for a change to it alone."""

from __future__ import annotations

import contextlib
import os
import pathlib
import re
import shutil
import tempfile
from typing import Iterator

#: The one parent of every such directory, in the system's temporary directory, one for each user so that no user's directory blocks another's. A directory under it is
#: named by the process that made it (`_owner_tag`): a run that a SIGKILL or a lost terminal ended
#: runs no `finally`, and the next run tells its directories from a live run's by that name.
SCRATCH_PARENT = "wz-derived"
_SCRATCH_NAME = re.compile(r"(\d+)-(\d+|x)-")
_swept: list[pathlib.Path] = []


def scratch_parent() -> pathlib.Path:
    uid = getattr(os, "getuid", None)
    name = SCRATCH_PARENT if uid is None else f"{SCRATCH_PARENT}-{uid()}"
    return pathlib.Path(tempfile.gettempdir()) / name


def process_start(pid: int) -> str | None:
    """When process `pid` started, as field 22 of /proc/<pid>/stat (clock ticks since boot), which a
    later process given the same pid does not share; None when no process has the pid; "" when it
    lives and the system does not say when it started. A system that cannot be asked keeps it."""
    try:
        text = pathlib.Path(f"/proc/{pid}/stat").read_text(encoding="ascii", errors="replace")
    except FileNotFoundError:
        if pathlib.Path("/proc/self/stat").is_file():
            return None
    except OSError:
        return ""
    else:
        # The command's name, field 2, is in parentheses and may hold spaces or parentheses itself.
        fields = text[text.rfind(")") + 1:].split()
        return fields[19] if len(fields) > 19 else ""
    if os.name == "nt":
        # os.kill there ends the process it names whatever the signal.
        return ""
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return None
    except OSError:
        return ""
    return ""


def _owner_tag(pid: int) -> str:
    return f"{pid}-{process_start(pid) or 'x'}"


def _lives(pid: int, start: str) -> bool:
    now = process_start(pid)
    if now is None:
        return False
    return start == "x" or now == "" or now == start


def sweep_scratch(parent: pathlib.Path) -> list[pathlib.Path]:
    """Take away every directory under `parent` whose process no longer runs: the pid it is named by
    names no process, or one that started at another time. The directories taken away."""
    gone: list[pathlib.Path] = []
    if not parent.is_dir():
        return gone
    for entry in sorted(parent.iterdir()):
        named = _SCRATCH_NAME.match(entry.name)
        if named is None or _lives(int(named.group(1)), named.group(2)):
            continue
        shutil.rmtree(entry, ignore_errors=True)
        gone.append(entry)
    return gone


def scratch_dir(prefix: str, parent: pathlib.Path | None = None) -> pathlib.Path:
    """A new directory of this process under `parent` (`scratch_parent()`), for the caller to take
    away. The first of a process's directories takes away the ones dead runs left there."""
    parent = scratch_parent() if parent is None else parent
    parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    if parent not in _swept:
        _swept.append(parent)
        sweep_scratch(parent)
    return pathlib.Path(tempfile.mkdtemp(prefix=f"{_owner_tag(os.getpid())}-{prefix}-", dir=parent))


@contextlib.contextmanager
def in_scratch(prefix: str, parent: pathlib.Path | None = None) -> Iterator[pathlib.Path]:
    """A directory of this process (`scratch_dir`), taken away when the block ends, however it ends."""
    made = scratch_dir(prefix, parent)
    try:
        yield made
    finally:
        shutil.rmtree(made, ignore_errors=True)
