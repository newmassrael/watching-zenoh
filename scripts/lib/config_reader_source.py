#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- where the configuration reader's source is: the one path every gate that reads it names.

The reader of a node's configuration document (zenoh's JSON5 read into wz's typed form, the keys
wz honours, the policies a document's `zext` member resolves over) is
`crates/wz-open-plan/src/zenoh_config.rs`. Gates read that file as text: the honoured keys, the
layout pin, the deep-enable audit's probes, the policy creators. Each names it through this
constant, so a move of the file is one line here (and its twin in
`tools/wz-verify/wz-verify/src/pylib/config_reader_source.rs`).

A helper its importers read the reader through. Its selftest holds the one line to the tree: the
path is a file of the checkout, and the Rust twin names the same path, so the round that moves the
reader and forgets this line, or moves this line and forgets the twin, is refused where it lands.

  python3 scripts/lib/config_reader_source.py --selftest
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# The reader's source, relative to the repository's root.
ZENOH_CONFIG_RS = "crates/wz-open-plan/src/zenoh_config.rs"

# The Rust twin of this file, and the literal its macro expands to.
RUST_TWIN = "tools/wz-verify/wz-verify/src/pylib/config_reader_source.rs"
TWIN_LITERAL = re.compile(r'macro_rules!\s*zenoh_config_rs\s*\{\s*\(\)\s*=>\s*\{\s*"([^"]+)"')


def twin_path(text: str) -> str | None:
    """The path the Rust twin's macro names, or None for a text that holds no such macro."""
    found = TWIN_LITERAL.search(text)
    return found.group(1) if found else None


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        if not ok:
            failures.append(f"{name}: {detail}")

    # Red if the twin reader stops finding the macro, or reads a literal outside it.
    probe = 'const A: &str = "elsewhere";\nmacro_rules! zenoh_config_rs {\n    () => {\n        "a/b.rs"\n    };\n}\n'
    expect("the twin's macro literal is read", twin_path(probe) == "a/b.rs", twin_path(probe))
    expect("a text with no macro names no path", twin_path('const A: &str = "a/b.rs";') is None)

    expect("the reader's source is a file of the checkout", (ROOT / ZENOH_CONFIG_RS).is_file(),
           ZENOH_CONFIG_RS)
    twin = ROOT / RUST_TWIN
    named = twin_path(twin.read_text(encoding="utf-8")) if twin.is_file() else None
    expect("the Rust twin names the same path", named == ZENOH_CONFIG_RS,
           f"{RUST_TWIN} names {named!r}")

    for failure in failures:
        print(f"config_reader_source selftest FAIL: {failure}", file=sys.stderr)
    if failures:
        return 1
    print("config_reader_source selftest: ok")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    print("usage: config_reader_source.py --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
