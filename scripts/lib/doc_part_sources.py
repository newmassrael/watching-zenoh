#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) — the sources of a crate that one part of Layer C1bzr reads,
a crate and a feature.

A part `<crate>.<feature>` documents the crate's reduced configurations that give the feature up
(`reduced_docs_gate.py measure --only CRATE --without FEATURE`), and rustdoc judges them. Its key
(`lane_digest.py`) holds, of the crate's own sources under `src/`, only those that can make or
break a doc link in those configurations. This module says which, from the texts alone:

(a) a source that names the feature (`feature = "F"`, as a cfg, a cfg_attr or a doc(cfg) writes
    it), and every source of a module whose `mod` declaration the feature gates, with the modules
    below it: what such a source holds is what giving the feature up can take away;
(b) a source whose doc links (`[`path`]`, `](path)`, `[name]: path`, in `///`, `//!` or
    `doc = "..."`) name an item an (a) source defines (`fn`, `struct`, `enum`, `trait`, `type`,
    an upper-case `const`, `static`, `union`, `macro_rules!`) or a module the feature gates.

A change that moves an item under the feature's cfg changes an (a) source or makes one; a change
that adds a link to an item the feature can take away changes a (b) source or makes one. A source
neither reads is left out, and a change to it moves no part of that feature. The reading is
textual, so it is a selection and never a verdict: an item gated by a cfg a build script derives
from a feature (`wz_*`) or by a dependency's feature is not seen here, and the lane run whole (the
nightly run of every configuration) is what holds those. `wz-plan`'s `doc_part_sources.rs` reads
the same, and `wz-plan parity` holds the two to the same digests.

    python3 scripts/lib/doc_part_sources.py --selftest
"""

from __future__ import annotations

import re
import sys

# A feature as a cfg names it.
FEATURE = re.compile(r'feature\s*=\s*"([A-Za-z0-9_-]+)"')
# A `mod name;` declaration, whose source is a file of its own.
MOD = re.compile(r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+([A-Za-z_][A-Za-z0-9_]*)[ \t]*;", re.M)
# An item a doc link can name. A `const` is upper case, so `const fn` is read as its `fn`.
DEFINE = re.compile(
    r"\b(?:fn|struct|enum|trait|type|static|union)[ \t\r\n]+(?:mut[ \t\r\n]+)?([A-Za-z_][A-Za-z0-9_]*)"
    r"|\bconst[ \t\r\n]+([A-Z_][A-Z0-9_]*)\b"
    r"|\bmacro_rules![ \t]*([A-Za-z_][A-Za-z0-9_]*)"
)
# The text of a doc comment line, or of a `doc = "..."` attribute.
DOC = re.compile(r'^[ \t]*(?:///|//!)(.*)$|\bdoc[ \t]*=[ \t]*"(.*)"', re.M)
# A link of a doc text: `[`path`]` with its target if it has one, `](path)`, `[name]: path`.
LINK = re.compile(r"\[\x60([^\x60\]]+)\x60\](?:\(([^)\s]+)\))?|\]\(([^)\s]+)\)|^[ \t]*\[[^\]]+\]:[ \t]*(\S+)")
IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
# The words of a path that name no item.
NOT_ITEMS = frozenset({"crate", "self", "Self", "super"})
# The sources a module's own children sit beside rather than below.
ROOTS = ("lib.rs", "main.rs", "mod.rs")


class Facts:
    """What one source says: the features it names, the modules it declares (each its source and
    the features its declaration names), the items it defines and the words its doc links name."""

    def __init__(self, path: str, text: str, paths: set[str]) -> None:
        self.features = set(FEATURE.findall(text))
        head, _, base = path.rpartition("/")
        below = head if base in ROOTS else path[: -len(".rs")]
        self.children: list[tuple[str, str, set[str]]] = []
        for m in MOD.finditer(text):
            # The declaration's attributes: what lies between the item before it and its `mod`.
            start = max(text.rfind(";", 0, m.start()), text.rfind("{", 0, m.start()),
                        text.rfind("}", 0, m.start())) + 1
            gates = set(FEATURE.findall(text[start:m.start()]))
            for candidate in (f"{below}/{m.group(1)}.rs", f"{below}/{m.group(1)}/mod.rs"):
                if candidate in paths:
                    self.children.append((candidate, m.group(1), gates))
                    break
        self.defined = {next(g for g in m.groups() if g) for m in DEFINE.finditer(text)}
        linked: set[str] = set()
        for m in DOC.finditer(text):
            line = m.group(1) if m.group(1) is not None else m.group(2)
            for link in LINK.finditer(line):
                for target in link.groups():
                    if target:
                        linked.update(IDENT.findall(target))
        self.linked = linked - NOT_ITEMS


def facts(texts: dict[str, str]) -> dict[str, Facts]:
    """The facts of each source of `texts` (path to text, the crate's `src/**.rs`)."""
    paths = set(texts)
    return {path: Facts(path, text, paths) for path, text in texts.items()}


def selected(read: dict[str, Facts], feature: str) -> set[str]:
    """The sources of `read` a part of `feature` reads: (a) and (b) of the module docstring."""
    taken = {path for path, f in read.items() if feature in f.features}
    names: set[str] = set()
    below: list[str] = []
    for f in read.values():
        for child, name, gates in f.children:
            if feature in gates:
                below.append(child)
                names.add(name)
    seen: set[str] = set()
    while below:
        path = below.pop()
        if path in seen:
            continue
        seen.add(path)
        taken.add(path)
        below.extend(child for child, _, _ in read[path].children)
    for path in taken:
        names |= read[path].defined
    return taken | {path for path, f in read.items() if not f.linked.isdisjoint(names)}


# -- the selftest ----------------------------------------------------------------------------------

#: A crate in which each rule has a case: `a.rs` gates an item, `lib.rs` gates the module `m`
#: (with `m/x.rs` below it), `c.rs` links an item of `b.rs`, and `d.rs` links nothing gated.
FIXTURE: dict[str, str] = {
    "crates/k/src/lib.rs": 'pub mod a;\n#[cfg(feature = "f")]\npub mod m;\npub mod b;\npub mod c;\npub mod d;\n',
    "crates/k/src/a.rs": '#[cfg(feature = "f")]\npub fn gated() {}\npub const fn open() {}\n',
    "crates/k/src/m.rs": "pub mod x;\npub struct Inner;\n",
    "crates/k/src/m/x.rs": "pub fn deep() {}\n",
    "crates/k/src/b.rs": "/// Plain; a; b.\npub fn plain() {}\n",
    "crates/k/src/c.rs": "/// Calls [\x60crate::b::plain\x60].\npub fn caller() {}\n",
    "crates/k/src/d.rs": "/// Unrelated.\npub fn other() {}\n",
}


def selftest() -> int:
    def pick(changes: dict[str, str], feature: str = "f") -> set[str]:
        texts = {**FIXTURE, **changes}
        return {path.removeprefix("crates/k/src/") for path in selected(facts(texts), feature)}

    gated = {"lib.rs", "a.rs", "m.rs", "m/x.rs"}
    cases = [
        # The sources that name the feature and the module it gates, with what is below it; no
        # link of the others names what they define.
        ("the feature's sources and its gated module", pick({}), gated),
        # A cfg moved onto an item of `b.rs` makes it a source of the part, and `c.rs`, whose link
        # names that item, too.
        ("a cfg moved onto another item", pick({"crates/k/src/b.rs": '#[cfg(feature = "f")]\npub fn plain() {}\n'}),
         gated | {"b.rs", "c.rs"}),
        # A link added to an item the feature gates makes the linking source one.
        ("a new link to a gated item", pick({"crates/k/src/d.rs": "/// See [\x60gated\x60].\npub fn other() {}\n"}),
         gated | {"d.rs"}),
        # A link through a gated module's name, and one written with its target.
        ("a link through the gated module",
         pick({"crates/k/src/d.rs": "/// See [\x60Inner\x60](crate::m::Inner).\npub fn other() {}\n"}), gated | {"d.rs"}),
        ("a reference link to a gated item",
         pick({"crates/k/src/d.rs": "//! [the item]: crate::a::gated\npub fn other() {}\n"}), gated | {"d.rs"}),
        # Another feature reads none of it.
        ("a feature nothing names", pick({}, "g"), set()),
    ]
    failed = [f"{name}: got {sorted(got)}, want {sorted(want)}" for name, got, want in cases if got != want]
    # `const fn` is a function: its name is defined, the word `fn` is not.
    read = facts(FIXTURE)["crates/k/src/a.rs"]
    if read.defined != {"gated", "open"}:
        failed.append(f"defined: got {sorted(read.defined)}")
    if failed:
        for line in failed:
            print(f"doc-part-sources selftest FAIL: {line}", file=sys.stderr)
        return 1
    print(f"doc-part-sources selftest: OK ({len(cases) + 1} cases)")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    print("usage: doc_part_sources.py --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    import pathlib
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
