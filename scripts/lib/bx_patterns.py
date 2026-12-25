#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the patterns bx.toml names an action's inputs and outputs by, read as bx
reads them (bx_agent::glob): a component is a literal, has `*` (any run of characters but `/`) or `?` (one
character), or is `**` (any number of whole components, none included); a pattern covers a path it matches
or a path under one it matches. derive_outputs_gate.py --selftest holds them.

It imports nothing of the tree, so a gate that judges one action's patterns reads no other action's code."""

from __future__ import annotations

import re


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


def matches(pattern: list[str], path: list[str]) -> bool:
    if not pattern:
        return not path
    head, rest = pattern[0], pattern[1:]
    if head == "**":
        return any(matches(rest, path[n:]) for n in range(len(path) + 1))
    return bool(path) and bool(component(head).fullmatch(path[0])) and matches(rest, path[1:])


def covers(pattern: str, path: str) -> bool:
    """Whether 'pattern' covers the concrete 'path': matches it or a directory above it."""
    parts, comps = pattern.split("/"), path.split("/")
    return any(matches(parts, comps[:n]) for n in range(1, len(comps) + 1))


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
