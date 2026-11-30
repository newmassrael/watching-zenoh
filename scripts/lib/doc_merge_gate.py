#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4768 (no register item) -- a module is documented in its own file: a `mod NAME;` whose file
opens with inner docs (`//!`) carries no outer doc (`///`) of its own.

The round cited is main's at the commit this gate was written on: the convention it holds is the
one Layer C1bz's notes in `scripts/run-ci.sh` record under R311y711, applied by hand since, and no
register item named it.

## Why

rustdoc reads the outer doc of a `mod NAME;` declaration and the inner doc at the top of the
module's file as one text, and resolves the intra-doc links of that text in one scope, chosen by
its first doc attribute: an inner one resolves in the module, an outer one in the module's parent.
The outer doc comes first, so a module documented in both places has the links of its own `//!`
resolved against its parent, where what the module defines or imports is not in scope, and a
finding about a text that spans two files carries no source location. Layers C1bz and C1bzr count
those findings after a documentation build; this gate refuses the shape that makes them before
any build, for every module and not only the ones a link has already broken.

## What is refused

A `mod NAME;` declaration, at any depth of inline modules, with an outer doc in the run of
attributes, comments and blank lines above it (`///`, `/** */`, `#[doc = ..]`, or `doc = ..` under
`cfg_attr`), when the file the compiler reads the module from opens with an inner doc (`//!`,
`/*! */`, `#![doc = ..]`). That file is `NAME.rs` or `NAME/mod.rs` beside a crate root or a
`mod.rs`, under `<stem>/` beside any other file, under the directories of the inline modules
around the declaration, or the file a `#[path]` names. The fix writes the declaration's doc as a
`//` comment, which keeps its text beside the declaration and its `cfg`, or moves what it says
into the module's own doc.

A declaration whose module file is in none of those places is refused too: this reader has lost
the layout, and a module it cannot find is one it would pass unread.

An outer doc alone, an inner doc alone and an outer `//` comment pass: each is one text, resolved
where it is written.

## The population

Every tracked `.rs` file under `crates/` (the repository's own `git ls-files`), but those under a
`vendor`, `out` or `target` directory. A file is read for declarations when its text holds one;
its comments and literals are blanked first (`rust_comments`), so a `mod NAME;` quoted in a doc
example or a string is not a declaration.

What this cannot see, stated rather than implied: a module a macro's expansion declares, a doc a
macro attaches, and a crate root a manifest names somewhere other than `lib.rs`, `main.rs`,
`build.rs`, `src/bin/` or a crate's `tests`, `examples`, `benches` and `fuzz_targets` directories
(a declaration there is looked up as a non-root file's).

Usage:
    python3 scripts/lib/doc_merge_gate.py --check
    python3 scripts/lib/doc_merge_gate.py --selftest
"""

from __future__ import annotations

import posixpath
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path, PurePosixPath
from typing import Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))

import rust_comments  # noqa: E402  -- after the path insert that finds it

REPO_ROOT = Path(__file__).resolve().parents[2]

#: The tree graded, relative to the root.
CORPUS = "crates"
#: A file under a directory of one of these names is not graded: vendored sources, generated
#: output and build trees.
SKIPPED_DIRS = frozenset({"vendor", "out", "target"})
#: Files whose `mod NAME;` the compiler looks up beside them (`NAME.rs`), not under their stem.
MOD_RS_NAMES = frozenset({"lib.rs", "main.rs", "mod.rs", "build.rs"})
#: A crate's directories whose direct `.rs` files are crate roots: cargo's own, and the fuzz
#: targets this workspace's manifests declare there. `bin` counts only under `src`.
ROOT_DIRS = frozenset({"tests", "examples", "benches", "fuzz_targets"})

_VIS = r"(?:pub(?:\s*\([^)]*\))?\s+)?(?:unsafe\s+)?"
_NAME = r"(?:r#)?([A-Za-z_][A-Za-z0-9_]*)"
#: `mod NAME;`, in code whose comments and literals are blanked.
MOD_DECL = re.compile(_VIS + r"mod\s+" + _NAME + r"\s*;")
#: `mod NAME {`: an inline module, a directory for the declarations inside it.
MOD_INLINE = re.compile(_VIS + r"mod\s+" + _NAME + r"\s*\{")
#: An outer doc comment opening a line: `///` (not `////`) or `/**` (not `/***` or `/**/`).
OUTER_DOC_LINE = re.compile(r"(?:///(?!/)|/\*\*(?![*/]))")
#: An inner doc comment opening a line.
INNER_DOC_LINE = re.compile(r"(?://!|/\*!)")
#: An outer attribute that is a doc: `#[doc = ..]`, or a `doc = ..` under `cfg_attr`.
DOC_ATTR = re.compile(r"#\[\s*(?:doc\s*=|cfg_attr\s*\(.*\bdoc\s*=)", re.S)
#: The same as an inner attribute.
INNER_DOC_ATTR = re.compile(r"#!\[\s*(?:doc\s*=|cfg_attr\s*\(.*\bdoc\s*=)", re.S)
#: A `#[path = ..]` attribute, and its value read from the text as written.
PATH_ATTR = re.compile(r"#\[\s*path\s*=")
PATH_VALUE = re.compile(r'#\[\s*path\s*=\s*"([^"]*)"\s*\]')
#: Whether a text can hold a declaration at all; only such a text is scanned.
ANY_DECL = re.compile(r"\bmod\s+(?:r#)?[A-Za-z_][A-Za-z0-9_]*\s*;")


class InputError(Exception):
    """The corpus could not be read."""


@dataclass(frozen=True)
class Decl:
    """One `mod NAME;` declaration, with what decides where its file is and whether its doc
    merges with the file's."""

    line: int
    name: str
    outer_doc: bool
    path: str | None
    inline: tuple[str, ...]


def _close(text: str, depth: int) -> tuple[int, int]:
    """(the index just past the `]` that brings `depth` to zero, or -1; the depth after `text`)."""
    for index, char in enumerate(text):
        if char == "[":
            depth += 1
        elif char == "]":
            depth -= 1
            if depth == 0:
                return index + 1, 0
    return -1, depth


def declarations(text: str) -> list[Decl]:
    """Every `mod NAME;` of `text`, each with whether an outer doc is attached to it.

    An outer doc attaches to the next item whatever attributes, comments and blank lines stand
    between them, so the run above a declaration is read back to the item before it."""
    raw_lines = text.split("\n")
    code_lines = rust_comments.strip_comments(text, blank_literals=True).split("\n")
    found: list[Decl] = []
    outer = False
    path: str | None = None
    in_attr = False
    attr_depth = 0
    attr_code: list[str] = []
    attr_raw: list[str] = []
    inline: list[tuple[str, int]] = []
    depth = 0
    for number, (raw, code) in enumerate(zip(raw_lines, code_lines), start=1):
        rest = code.strip()
        if in_attr:
            attr_raw.append(raw)
        elif not rest and OUTER_DOC_LINE.match(raw.strip()):
            outer = True
        while rest:
            if not in_attr:
                if not rest.startswith("#["):
                    break
                in_attr, attr_depth, attr_code, attr_raw = True, 0, [], [raw]
            end, attr_depth = _close(rest, attr_depth)
            if end < 0:
                attr_code.append(rest)
                rest = ""
                continue
            attr_code.append(rest[:end])
            rest = rest[end:].strip()
            in_attr = False
            attribute = " ".join(attr_code)
            if DOC_ATTR.match(attribute):
                outer = True
            if PATH_ATTR.match(attribute):
                value = PATH_VALUE.search("\n".join(attr_raw))
                path = value.group(1) if value else None
        if rest and not in_attr:
            decl = MOD_DECL.match(rest)
            if decl:
                names = tuple(name for name, _ in inline)
                found.append(Decl(number, decl.group(1), outer, path, names))
            else:
                opened = MOD_INLINE.match(rest)
                if opened:
                    inline.append((opened.group(1), depth + 1))
            outer, path = False, None
        depth += code.count("{") - code.count("}")
        while inline and depth < inline[-1][1]:
            inline.pop()
    return found


def has_inner_docs(text: str) -> bool:
    """Whether `text` opens with an inner doc: before its first item, past any licence header,
    other comment and inner attribute."""
    in_block = False
    attr_depth = 0
    for raw in text.split("\n"):
        line = raw.strip()
        if in_block:
            in_block = "*/" not in line
            continue
        if attr_depth:
            attr_depth = _close(line, attr_depth)[1]
            continue
        if not line:
            continue
        if INNER_DOC_LINE.match(line):
            return True
        if line.startswith("//"):
            continue
        if line.startswith("/*"):
            in_block = "*/" not in line[2:]
            continue
        if line.startswith("#!["):
            if INNER_DOC_ATTR.match(line):
                return True
            attr_depth = _close(line, 0)[1]
            continue
        return False
    return False


def is_mod_rs(rel: str) -> bool:
    """Whether a `mod NAME;` of `rel` is looked up beside it (a crate root or a `mod.rs`)."""
    path = PurePosixPath(rel)
    parent = path.parent
    if path.name in MOD_RS_NAMES:
        return True
    if parent.name == "bin" and parent.parent.name == "src":
        return True
    return parent.name in ROOT_DIRS and "src" not in parent.relative_to(CORPUS).parts


def module_file(parent: str, decl: Decl, exists: Callable[[str], bool]) -> str | None:
    """The file the compiler reads `decl`'s module from, or None when no candidate exists."""
    here = PurePosixPath(parent).parent
    own = here if is_mod_rs(parent) else here / PurePosixPath(parent).stem
    nested = own.joinpath(*decl.inline)
    if decl.path is not None:
        base = nested if decl.inline else here
        candidates = [posixpath.normpath(str(base / decl.path))]
    else:
        candidates = [str(nested / f"{decl.name}.rs"), str(nested / decl.name / "mod.rs")]
    return next((c for c in candidates if exists(c)), None)


def grade(tree: dict[str, str]) -> tuple[list[str], int]:
    """(findings, declarations read) over `tree`: repository-relative path -> text."""
    findings: list[str] = []
    read = 0
    inner: dict[str, bool] = {}
    for rel in sorted(tree):
        text = tree[rel]
        if not ANY_DECL.search(text):
            continue
        for decl in declarations(text):
            read += 1
            child = module_file(rel, decl, tree.__contains__)
            if child is None:
                findings.append(
                    f"{rel}:{decl.line}: `mod {decl.name};` -- its file is in none of the places "
                    "the compiler looks; this reader has lost the layout and would pass the module "
                    "unread"
                )
                continue
            if not decl.outer_doc:
                continue
            if child not in inner:
                inner[child] = has_inner_docs(tree[child])
            if inner[child]:
                findings.append(
                    f"{rel}:{decl.line}: `mod {decl.name};` carries an outer doc and {child} opens "
                    "with an inner doc: rustdoc reads them as one text and resolves its links in the "
                    "parent's scope; write the outer doc as a `//` comment, or move what it says into "
                    "the module's doc"
                )
    return findings, read


def graded(rel: str) -> bool:
    """Whether a tracked path is in the population."""
    path = PurePosixPath(rel)
    return path.suffix == ".rs" and not SKIPPED_DIRS.intersection(path.parts[:-1])


def corpus(root: Path) -> dict[str, str]:
    """Every graded file under `root`, path relative to it -> text."""
    listed = subprocess.run(
        ["git", "ls-files", "-z", "--", CORPUS],
        cwd=root,
        capture_output=True,
        text=True,
        check=False,
    )
    if listed.returncode != 0:
        raise InputError(f"git ls-files failed: {listed.stderr.strip()}")
    tree: dict[str, str] = {}
    for rel in listed.stdout.split("\0"):
        if not rel or not graded(rel):
            continue
        path = root / rel
        if path.is_file():
            tree[rel] = path.read_text(encoding="utf-8", errors="replace")
    if not tree:
        raise InputError(f"no tracked .rs file under {CORPUS}/")
    return tree


def check() -> int:
    try:
        tree = corpus(REPO_ROOT)
    except InputError as e:
        print(f"doc-merge: FAIL -- cannot grade: {e}", file=sys.stderr)
        return 1
    findings, read = grade(tree)
    if not read:
        findings.append(f"no `mod NAME;` declaration in {len(tree)} file(s); this measured nothing")
    if findings:
        print("doc-merge: FAIL", file=sys.stderr)
        for line in findings:
            print(f"  - {line}", file=sys.stderr)
        return 1
    print(
        f"doc-merge: OK -- {read} `mod NAME;` declaration(s) in {len(tree)} file(s), none "
        "documented both above it and in its module's file"
    )
    return 0


LIB = "crates/demo/src/lib.rs"
#: The files every fixture row starts from; a row's own files replace or add to them.
BASE: dict[str, str] = {
    "crates/demo/src/inner.rs": "//! Inner docs, linking [`f`] in the module.\npub fn f() {}\n",
    "crates/demo/src/plain.rs": "pub fn g() {}\n",
    "crates/demo/src/nested/mod.rs": "// A licence header.\n\n#![allow(dead_code)]\n//! Nested.\n",
}
#: The finding a merged `inner` gives: where it is declared, and what it says about the file.
MERGED = (f"{LIB}:2: ", "carries an outer doc and crates/demo/src/inner.rs opens")

#: (name, the crate root's text, the row's own files, the substrings its one finding carries, or
#: None for no finding).
ROWS: list[tuple[str, str, dict[str, str], tuple[str, ...] | None]] = [
    ("a merged pair", "/// Outer.\npub mod inner;\n", {}, MERGED),
    ("an outer `//` comment", "// Outer.\npub mod inner;\n", {}, None),
    ("an inner doc alone", "pub mod inner;\n", {}, None),
    ("an outer doc alone", "/// Outer.\npub mod plain;\n", {}, None),
    ("a doc attribute", '#[doc = "Outer."]\nmod inner;\n', {}, MERGED),
    (
        "a doc under cfg_attr",
        '#[cfg_attr(feature = "a", doc = "Outer.")]\nmod inner;\n',
        {},
        MERGED,
    ),
    ("a block doc", "/** Outer. */\nmod inner;\n", {}, MERGED),
    (
        "a cfg that is not a doc",
        '#[cfg_attr(docsrs, doc(cfg(feature = "a")))]\nmod inner;\n',
        {},
        None,
    ),
    (
        "a doc above a cfg across lines",
        '/// Outer.\n#[cfg(all(\n    feature = "a",\n    feature = "b"\n))]\n'
        "pub(crate) mod inner;\n",
        {},
        (f"{LIB}:6: ", "crates/demo/src/inner.rs opens"),
    ),
    ("the doc of the item before", "/// Of f.\npub fn f() {}\npub mod inner;\n", {}, None),
    (
        "a declaration inside a string",
        'pub const S: &str = "\n/// Outer.\nmod inner;\n";\n',
        {},
        None,
    ),
    (
        "an inner doc past a header and an inner attribute",
        "/// Outer.\npub mod nested;\n",
        {},
        ("crates/demo/src/nested/mod.rs opens",),
    ),
    (
        "the child of a file that is not a root",
        "pub mod plain;\n",
        {
            "crates/demo/src/plain.rs": "/// Outer.\nmod sub;\n",
            "crates/demo/src/plain/sub.rs": "//! Sub.\n",
        },
        ("crates/demo/src/plain/sub.rs opens",),
    ),
    (
        "a module directory named like a root's is not one",
        "pub mod tests;\n",
        {
            "crates/demo/src/tests.rs": "/// Outer.\nmod case;\n",
            "crates/demo/src/tests/case.rs": "//! Case.\n",
        },
        ("crates/demo/src/tests/case.rs opens",),
    ),
    (
        "a test target's module",
        "",
        {
            "crates/demo/tests/it.rs": "/// Outer.\nmod support;\n",
            "crates/demo/tests/support.rs": "//! Support.\n",
        },
        ("crates/demo/tests/it.rs:2: ", "carries an outer doc and crates/demo/tests/support.rs"),
    ),
    (
        "inside an inline module",
        "#[cfg(test)]\nmod tests {\n    /// Outer.\n    mod case;\n}\n",
        {"crates/demo/src/tests/case.rs": "//! Case.\n"},
        (f"{LIB}:4: ", "carries an outer doc and crates/demo/src/tests/case.rs"),
    ),
    (
        "after an inline module closes",
        "mod tests {\n    fn t() {}\n}\n/// Outer.\nmod inner;\n",
        {},
        (f"{LIB}:5: ", "crates/demo/src/inner.rs opens"),
    ),
    (
        "a path attribute",
        '/// Outer.\n#[path = "elsewhere/named.rs"]\nmod alias;\n',
        {"crates/demo/src/elsewhere/named.rs": "//! Named.\n"},
        ("crates/demo/src/elsewhere/named.rs opens",),
    ),
    ("a module found nowhere", "mod missing;\n", {}, ("none of the places the compiler looks",)),
]


def selftest() -> int:
    """Drive every rule over in-memory trees, in both directions."""
    failures: list[str] = []
    for name, lib, extra, want in ROWS:
        tree = {**BASE, LIB: lib, **extra}
        findings, _ = grade(tree)
        if want is None:
            if findings:
                failures.append(f"{name}: want no finding, got {findings}")
        elif len(findings) != 1 or not all(part in findings[0] for part in want):
            failures.append(f"{name}: want one finding carrying {want!r}, got {findings}")

    # The control: a clean tree is read, not skipped. Without it every row that wants no finding
    # is satisfied by a reader that finds no declaration at all.
    lib = "pub mod inner;\n// Outer.\npub mod plain;\n/// Outer.\npub mod nested;\n"
    findings, read = grade({**BASE, LIB: lib, "crates/demo/src/nested/mod.rs": "pub fn n() {}\n"})
    if findings or read != 3:
        failures.append(
            f"the control: want 3 declarations read and no finding, got {read} and {findings}"
        )

    for rel, want in (
        ("crates/demo/src/lib.rs", True),
        ("crates/demo/tests/it.rs", True),
        ("crates/demo/vendor/lib.rs", False),
        ("crates/demo/out/generated.rs", False),
        ("crates/target/debug/build/x/out.rs", False),
        ("crates/demo/Cargo.toml", False),
    ):
        if graded(rel) != want:
            failures.append(f"the population: {rel} graded {not want}, want {want}")

    if failures:
        for line in failures:
            print(f"doc-merge: SELFTEST FAIL -- {line}", file=sys.stderr)
        return 1
    print(f"doc-merge: selftest OK -- {len(ROWS)} fixture rows, the control and the population")
    return 0


def main(argv: list[str]) -> int:
    modes = {"--check": check, "--selftest": selftest}
    if len(argv) != 2 or argv[1] not in modes:
        print(
            "usage: doc_merge_gate.py --check | --selftest "
            "(a mode is required; there is no default)",
            file=sys.stderr,
        )
        return 2
    return modes[argv[1]]()


if __name__ == "__main__":
    sys.exit(main(sys.argv))
