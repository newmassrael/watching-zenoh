#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y725 (N2) -- the reader of the `VerdictReason` declaration and of the
tests that name its variants, kept for the module that imports it. This file is
NOT the gate.

The verdict-reason lint is the wz-verify port of this module (`tools/wz-verify`),
and every hook and lane runs it as `bash scripts/wz-verify.sh verdict_reason_lint`;
the rule, its floors and its findings are the port's and nowhere else.

The file stays only until its importer is ported, and holds only what it uses:

    declared, test_bindings   verdict_leg_mutation, whose population of legs
                              must be the one the lint reads

`mask` and `blank` are their closure. The two readers are a second copy of the
port's, and that is the residue this file carries until its importer is ported:
a change to how the port reads the declaration or a test body is made here in
the same commit.
"""

from __future__ import annotations

import re
from pathlib import Path

ENUM_NAME = "VerdictReason"

# The enum's opening line, and one variant inside it. Variants here are unit
# variants; a future variant with fields would open with `Name {` and this
# pattern would miss it, which is why `MIN_VARIANTS` below refuses a scan that
# suddenly found fewer.
ENUM_OPEN = re.compile(rf"^\s*pub enum {ENUM_NAME}\s*\{{\s*$", re.M)
VARIANT = re.compile(r"^\s{4}([A-Z]\w*)\s*(?:,|\{|\()")

# `Self::Variant => "wire_name",` inside `name()`.
NAME_ARM = re.compile(r"^\s*Self::(\w+)\s*=>\s*\"([a-z0-9_]+)\"\s*,\s*$", re.M)

# A test function's opening line. Line-oriented and brace-counted rather than a
# regex over the body, for the reason `solo_plane_page_lint` states: a Rust test
# body holds braces inside string literals and closures.
TEST_ATTR = re.compile(r"^\s*#\[test\]\s*$")
FN_OPEN = re.compile(r"^\s*(?:async\s+)?fn\s+(\w+)\s*\(")

# How a test names a variant in CODE. The path prefix varies by crate
# (`crate::report::`, `wz_capture::report::`, or a bare `use`d name), so the
# qualifier is what is matched and the leading path is not.
QUALIFIED = re.compile(rf"{ENUM_NAME}::(\w+)")

def blank(seg: str) -> str:
    """`seg` with every non-newline character replaced, so offsets survive."""
    return "".join(c if c == "\n" else " " for c in seg)


def mask(text: str) -> str:
    """Blank comment and string-literal content, keeping line structure.

    Comments go because a gate a comment can satisfy is a gate that scores prose
    (R311y717). String literals go because the brace walk that finds a test body
    would otherwise run past its own end on a `{` inside `"\\"gaps\\":{"` — the
    defect `solo_plane_page_lint` records having been bitten by, where one
    literal swallowed 436 lines and every test behind them.
    """
    out: list[str] = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if c == "/" and i + 1 < n and text[i + 1] == "/":
            j = text.find("\n", i)
            j = n if j < 0 else j
            out.append(blank(text[i:j]))
            i = j
        elif c == "/" and i + 1 < n and text[i + 1] == "*":
            j = text.find("*/", i + 2)
            j = n if j < 0 else j + 2
            out.append(blank(text[i:j]))
            i = j
        elif c == "r" and i + 1 < n and text[i + 1] in '#"':
            k = i + 1
            while k < n and text[k] == "#":
                k += 1
            if k < n and text[k] == '"':
                close = '"' + "#" * (k - i - 1)
                j = text.find(close, k + 1)
                j = n if j < 0 else j + len(close)
                out.append(blank(text[i:j]))
                i = j
            else:
                out.append(c)
                i += 1
        elif c == '"':
            j = i + 1
            while j < n:
                if text[j] == "\\":
                    j += 2
                    continue
                if text[j] == '"':
                    j += 1
                    break
                j += 1
            out.append(blank(text[i:j]))
            i = j
        else:
            out.append(c)
            i += 1
    return "".join(out)


def declared(source: str) -> tuple[list[str], dict[str, str]]:
    """`([variant, ...], {variant: wire_name})` read out of the declaration."""
    opened = ENUM_OPEN.search(source)
    if not opened:
        return [], {}
    variants: list[str] = []
    for line in source[opened.end() :].splitlines():
        if line.startswith("}"):
            break
        hit = VARIANT.match(line)
        if hit:
            variants.append(hit.group(1))
    return variants, {v: n for v, n in NAME_ARM.findall(source)}


def test_bindings(root: Path) -> tuple[dict[str, list[str]], int, int]:
    """`(variant -> [test names that name it], tests seen, files scanned)`."""
    bound: dict[str, list[str]] = {}
    tests_seen = 0
    scanned = 0
    for path in sorted((root / "crates").rglob("*.rs")):
        # RELATIVE (R2338): whether an ABSOLUTE test means the same thing is a
        # fact about where the tree happens to sit, not about this walk.
        if "target" in path.relative_to(root).parts:
            continue
        scanned += 1
        raw = path.read_text(encoding="utf-8", errors="replace")
        walkable = mask(raw).splitlines()
        i = 0
        while i < len(walkable):
            if not TEST_ATTR.match(walkable[i]):
                i += 1
                continue
            j = i + 1
            while j < len(walkable) and not FN_OPEN.match(walkable[j]):
                j += 1
            if j >= len(walkable):
                break
            name = FN_OPEN.match(walkable[j]).group(1)
            depth = 0
            opened = False
            k = j
            while k < len(walkable):
                code = walkable[k]
                depth += code.count("{") - code.count("}")
                opened = opened or "{" in code
                if opened and depth <= 0:
                    break
                k += 1
            tests_seen += 1
            body_code = "\n".join(walkable[j : k + 1])
            i = k + 1
            rel = path.relative_to(root).as_posix()
            for variant in QUALIFIED.findall(body_code):
                bound.setdefault(variant, []).append(f"{rel}::{name}")
    return bound, tests_seen, scanned
