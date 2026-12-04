#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R2366 (no register item) -- the reader of test-only Rust code, kept for the
modules that import it. This file is NOT the gate.

The subsystem spawn gate is the wz-verify port of this module
(`tools/wz-verify`), and the pre-push hook and Layer C0 run it as
`bash scripts/wz-verify.sh subsystem_spawn_gate`. The rule and the selftest
are the port's and nowhere else.

The file stays only until its importers are ported, and holds only what they use:

    cfg_test_spans, cfg_test_files   coop_critical_section_gate, host_lock_gate,
                                     limit_read_gate, log_facade_gate,
                                     policy_read_gate, totality_debt_gate

Their minimal closure stays with them: `cfg_requires_test` and `_split_top`,
which read a `cfg` predicate by its structure; `_test_cfg_attrs`, which finds
the attributes whose predicate requires a test build; and `cfg_test_mod_decls`
and `module_file` with their two patterns, which resolve an out-of-line test
module to its file. The reader is a second copy of the port's, which is the
residue this file carries until its importers are ported: a reading changed in
the port is changed here in the same commit, or the gates disagree about what
test code is.
"""

from __future__ import annotations

import re
from pathlib import Path


def _split_top(args: str) -> list[str]:
    """The comma-separated arguments of a cfg combinator, at depth zero only."""
    parts, depth, start = [], 0, 0
    for i, ch in enumerate(args):
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(args[start:i])
            start = i + 1
    parts.append(args[start:])
    return [p.strip() for p in parts if p.strip()]


def cfg_requires_test(predicate: str) -> bool:
    """Whether a `cfg(...)` predicate holds ONLY in a test build: `test` itself, an `all(..)` with
    one argument that requires it, or an `any(..)` every argument of which does. `not(..)` and a
    feature never do. Read by the predicate's structure and not its spelling, because a test module
    gated on a feature as well (`cfg(all(test, feature = "engine-tokio"))`) is as test-only as a
    `cfg(test)` one, and was read as production when only the bare spelling was matched.
    """
    p = predicate.strip()
    if p == "test":
        return True
    m = re.fullmatch(r"(all|any)\s*\((.*)\)", p, re.S)
    if m is None:
        return False
    args = _split_top(m.group(2))
    if m.group(1) == "all":
        return any(cfg_requires_test(a) for a in args)
    return bool(args) and all(cfg_requires_test(a) for a in args)


def _test_cfg_attrs(text: str):
    """Every `#[cfg(<predicate>)]` attribute in `text` whose predicate requires a test build."""
    for m in re.finditer(r"#\[cfg\(", text):
        depth, j = 1, m.end()
        while j < len(text) and depth:
            if text[j] == "(":
                depth += 1
            elif text[j] == ")":
                depth -= 1
            j += 1
        if depth == 0 and text.startswith("]", j) and cfg_requires_test(text[m.end() : j - 1]):
            yield m.start(), j + 1


def cfg_test_spans(text: str) -> list[tuple[int, int]]:
    """Character spans of every item under a `cfg` that requires a test build
    ([`cfg_requires_test`]), by brace matching."""
    spans: list[tuple[int, int]] = []
    for start, end in _test_cfg_attrs(text):
        i = text.find("{", end)
        # An item with no body (`type ..;`, `use ..;`, `mod tests;`) ends at its `;`: the next
        # block is not its own, and the item itself is test code (a test-only `type` alias naming a
        # host's lock was read as production). The out-of-line module's file is `cfg_test_files`'s.
        semi = text.find(";", end)
        if semi >= 0 and (i < 0 or semi < i):
            spans.append((start, semi + 1))
            continue
        if i < 0:
            continue
        depth = 0
        j = i
        while j < len(text):
            if text[j] == "{":
                depth += 1
            elif text[j] == "}":
                depth -= 1
                if depth == 0:
                    break
            j += 1
        spans.append((start, j))
    return spans


TEST_MOD_DECL_RE = re.compile(
    r"\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;"
)


def cfg_test_mod_decls(text: str) -> list[str]:
    """The names of the out-of-line modules (`mod <name>;`) declared under a `cfg` that requires a
    test build ([`cfg_requires_test`]), other attributes between the two allowed."""
    names = []
    for _, end in _test_cfg_attrs(text):
        m = TEST_MOD_DECL_RE.match(text, end)
        if m is not None:
            names.append(m.group(1))
    return names
PLAIN_MOD_RE = re.compile(
    r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;", re.M
)


def module_file(declarer: Path, name: str) -> Path | None:
    """The file a `mod <name>;` in `declarer` resolves to, or None.

    Both Rust spellings, because both occur in this tree: a declaration in
    `mod.rs` / `lib.rs` / `main.rs` resolves beside it, and one in `foo.rs`
    resolves under `foo/`.
    """
    base = (
        declarer.parent
        if declarer.name in {"mod.rs", "lib.rs", "main.rs"}
        else declarer.with_suffix("")
    )
    for cand in (base / f"{name}.rs", base / name / "mod.rs"):
        if cand.is_file():
            return cand
    return None


def cfg_test_files(roots: list[Path]) -> set[Path]:
    """Every source file that exists only under `#[cfg(test)]`.

    R2703 — [`cfg_test_spans`] strips `#[cfg(test)]` blocks that carry their
    own braces, which is every INLINE test module. A test module in its OWN
    FILE (`#[cfg(test)] mod tests;`) has no braces at the declaration and no
    marker at all inside the file it names, so that whole file was read as
    production. This gate's contract says production is these sources "minus
    `#[cfg(test)]` blocks" and the span walk alone does not deliver it; an
    asserted binding is not a binding until something binds it.

    TRANSITIVE, because the property is inherited: a module a test-only file
    declares is reachable only from a test-only file, so it is test-only too.
    Stopping at depth one would leave the same hole one level down.
    """
    frontier: list[Path] = []
    for path in roots:
        text = path.read_text(encoding="utf-8", errors="replace")
        for name in cfg_test_mod_decls(text):
            child = module_file(path, name)
            if child is not None:
                frontier.append(child)
    seen: set[Path] = set()
    while frontier:
        path = frontier.pop()
        resolved = path.resolve()
        if resolved in seen:
            continue
        seen.add(resolved)
        if not path.is_file():
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        for m in PLAIN_MOD_RE.finditer(text):
            child = module_file(path, m.group(1))
            if child is not None:
                frontier.append(child)
    return seen
