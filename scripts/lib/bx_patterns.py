#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the patterns bx.toml names an action's inputs and outputs by, read as bx
reads them (bx_agent::glob): a component is a literal, has `*` (any run of characters but `/`) or `?` (one
character), or is `**` (any number of whole components, none included); a pattern covers a path it matches
or a path under one it matches. derive_outputs_gate.py --selftest holds them, and derived_merge.py --selftest
the files one covers (`files_covered`).

It imports nothing of the tree, so a gate that judges one action's patterns reads no other action's code."""

from __future__ import annotations

import functools
import os
import pathlib
import re
from collections.abc import Iterable, Iterator


def problem(pattern: str) -> str | None:
    """Why 'pattern' is not a pattern bx takes, or None."""
    if not pattern or pattern.startswith("/") or any(c in pattern for c in "\n\\[]{}"):
        return "is empty, absolute or holds a character a pattern does not"
    for c in pattern.split("/"):
        if c in ("", ".", ".."):
            return "has an empty, `.` or `..` component"
        if "**" in c and c != "**":
            return f"has `{c}`: `**` stands for whole components and is written alone"
    return None


def component(pattern: str) -> re.Pattern[str]:
    return re.compile("".join("[^/]*" if c == "*" else "[^/]" if c == "?" else re.escape(c) for c in pattern))


@functools.lru_cache(maxsize=4096)
def _reads(pattern: str) -> re.Pattern[str]:
    """What matches, from its start, a path written with a `/` after each component when 'pattern' covers it."""
    return re.compile("".join("(?:[^/]+/)*" if c == "**" else component(c).pattern + "/" for c in pattern.split("/")))


def covers(pattern: str, path: str) -> bool:
    """Whether 'pattern' covers the concrete 'path': matches it or a directory above it."""
    return _reads(pattern).match(path + "/") is not None


def covered(patterns: Iterable[str], path: str) -> bool:
    """Whether one of 'patterns' covers 'path'."""
    return any(covers(p, path) for p in patterns)


def files_covered(root: pathlib.Path, pattern: str) -> Iterator[str]:
    """Each file under `root` a pattern of an action's inputs covers, by its path there: walked from
    the part of the pattern before its first wildcard, into no directory the pattern's next part does not
    match, git's own directories left out."""
    parts = pattern.split("/")
    static: list[str] = []
    for part in parts:
        if any(c in part for c in "*?["):
            break
        static.append(part)
    base = root.joinpath(*static)
    if base.is_file():
        if covers(pattern, "/".join(static)):
            yield "/".join(static)
        return
    for here, dirs, names in os.walk(base):
        # The part a directory below here stands for: none once the pattern ended, whose match covers what
        # is under it, or from its first `**` on, which any directory may be.
        ahead = parts[:parts.index("**")] if "**" in parts else parts
        depth = len(static) + len(pathlib.Path(here).relative_to(base).parts)
        fits = component(ahead[depth]) if depth < len(ahead) else None
        dirs[:] = [d for d in dirs if d != ".git" and d != "__pycache__" and (fits is None or fits.fullmatch(d))]
        for name in names:
            rel = pathlib.Path(here, name).relative_to(root).as_posix()
            if name != ".git" and covers(pattern, rel):
                yield rel


def is_wild(pattern: str) -> bool:
    return "*" in pattern or "?" in pattern


def may_overlap(a: str, b: str) -> bool:
    """Whether some path could be covered by both patterns, as bx reads two (bx_agent::glob::may_overlap):
    component by component, two literals meet when equal, a literal and a wildcard when the wildcard
    matches it, two wildcards always, and `**` meets anything; once one pattern is used up the two
    meet, since it covers what is under it. It errs toward saying two meet."""
    for x, y in zip(a.split("/"), b.split("/")):
        if x == "**" or y == "**":
            return True
        if is_wild(x) and is_wild(y):
            continue
        if is_wild(x) or is_wild(y):
            wild, literal = (x, y) if is_wild(x) else (y, x)
            if not component(wild).fullmatch(literal):
                return False
        elif x != y:
            return False
    return True


def minimal(patterns: list[str]) -> list[str]:
    """'patterns' without repeats and without a literal path another of them covers."""
    unique = sorted(set(patterns))
    return [p for p in unique if is_wild(p) or not any(q != p and covers(q, p) for q in unique)]
