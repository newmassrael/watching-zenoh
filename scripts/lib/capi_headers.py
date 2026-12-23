#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the C headers as a package holds them, each note's revision
written in.

A note of a header that says since which revision a declaration is there names the pending record
that brought it, `@abi-revision(<record>)` (abi_register.token_of), and holds no number: the
number is a fact of the landing, which the family's register records as the revision whose row
lists the record. A number the landing wrote into a header an item edits was settled with main's
side on a conflict (docs/design/derived-values-in-derived-files.md), so the landing writes none
there. The number is written here, into the copy a package holds, by abi_register.resolve, the
one rule; every program that packages a header or makes a text of one reads it through this module:

  scripts/pico-additional-forms.sh   stage: the include tree of the two library forms
  pico_windows_package.py            shipped_text: each header of a package
  capi_manual.py                     shipped_text: the headers the reference facts are read from

The revisions are the checkout's (abi_register.record_numbers): its registers, and its pending
records numbered as a landing on it would number them, so a tree before its landing writes the
numbers it will land with. A token that names no record is refused, so no package copy holds one.
A text with no token is its bytes as they are, line ends kept, and reads no register.

  python3 scripts/lib/capi_headers.py stage DST   the pico headers (PICO_INCLUDE) under DST, as a
                                                  package holds them
  python3 scripts/lib/capi_headers.py --selftest

Exit codes: 0 staged, or the selftest passed; 1 a token that names no record, a register that does
not read or a file that cannot be read or written, and nothing is staged; 2 usage.
"""

from __future__ import annotations

import shutil
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import abi_register  # noqa: E402  (the registers, and the rule a token is resolved by)

ROOT = Path(__file__).resolve().parents[2]
#: The headers the pico library's packages hold: zext.h, its zext/ headers and zext_spi.h.
PICO_INCLUDE = Path("crates/wz-capi-core/include")


class Unshippable(Exception):
    """A header cannot be written as a package holds it; the message names the file and why."""


def family_of(rel: Path, families: tuple[abi_register.Family, ...] = abi_register.FAMILIES) -> abi_register.Family:
    """The family whose token directories hold 'rel', a path from the checkout's root."""
    for family in families:
        if any(rel.is_relative_to(directory) for directory in family.token_dirs):
            return family
    raise Unshippable(f"{rel.as_posix()} is in no family's token directories, so no register numbers "
                      "the records its tokens name")


class Numbers:
    """The revision of each record of the checkout at 'root', by family, read once, when a text
    first holds a token."""

    def __init__(self, root: Path, families: tuple[abi_register.Family, ...] = abi_register.FAMILIES):
        self.root = root
        self.families = families
        self._numbers: dict[str, dict[str, int]] | None = None

    def of(self, family: abi_register.Family) -> dict[str, int]:
        if self._numbers is None:
            try:
                self._numbers = abi_register.record_numbers(self.root, self.families)
            except abi_register.Refusal as err:
                raise Unshippable(f"the registers do not read: {err}") from err
        return self._numbers[family.name]


def shipped_text(path: Path, root: Path = ROOT, numbers: Numbers | None = None) -> str:
    """The text of the header or source at 'path', of the checkout at 'root', as a package holds
    it: its bytes decoded as UTF-8 with their line ends, each token the revision of its record."""
    text = path.read_bytes().decode("utf-8")
    if abi_register.TOKEN not in text:
        return text
    try:
        rel = path.resolve().relative_to(root.resolve())
    except ValueError:
        raise Unshippable(f"{path} holds {abi_register.TOKEN} and is not in the checkout at {root}, "
                          "so no register numbers it") from None
    numbers = numbers or Numbers(root)
    family = family_of(rel, numbers.families)
    try:
        return abi_register.resolve(text, numbers.of(family))
    except abi_register.Refusal as err:
        raise Unshippable(f"{rel.as_posix()}: {err}") from err


def stage(dst: Path, root: Path = ROOT, source: Path = PICO_INCLUDE,
          numbers: Numbers | None = None) -> list[Path]:
    """Write every file under 'root'/'source' under 'dst' as a package holds it, a header or a
    source by shipped_text and any other file byte for byte; the files, from 'dst'. Every text is
    read before anything is written, so a refusal writes nothing."""
    numbers = numbers or Numbers(root)
    top = root / source
    files = sorted(path for path in top.rglob("*") if path.is_file()) if top.is_dir() else []
    if not files:
        raise Unshippable(f"{source.as_posix()} holds no file to stage")
    texts = {path: shipped_text(path, root, numbers) for path in files
             if path.suffix in abi_register.TOKEN_SUFFIXES}
    written = []
    for path in files:
        rel = path.relative_to(top)
        out = dst / rel
        out.parent.mkdir(parents=True, exist_ok=True)
        if path in texts:
            out.write_bytes(texts[path].encode("utf-8"))
        else:
            shutil.copyfile(path, out)
        written.append(rel)
    return written


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + repr(detail)}")
        if not ok:
            failures.append(name)

    def refused(fn) -> str | None:
        try:
            fn()
        except Unshippable as err:
            return str(err)
        return None

    pico = (abi_register.PICO,)
    base = abi_register.fixture_register()
    filed = dict(base, revisions=base["revisions"] + [
        {"revision": 3, "major": 1, "records": ["one"], "summary": "Third.\n"}])
    with tempfile.TemporaryDirectory() as tmp:
        root, out = Path(tmp) / "tree", Path(tmp) / "out"

        def put(path: Path, content: str | bytes) -> Path:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            data = content if isinstance(content, bytes) else content.encode("utf-8")
            (root / path).write_bytes(data)
            return root / path

        put(abi_register.PICO_REGISTER, abi_register.render_register(filed))
        put(abi_register.CATALOG, abi_register.CATALOG_FIXTURE)
        for path, content in abi_register.generated(filed).items():
            put(path, content)
        put(abi_register.PENDING / "two.toml", abi_register.record_text(adds=["delta"]))
        note = put(PICO_INCLUDE / "zext" / "a.h",
                   "/* Since revision " + abi_register.token_of("one") + ". */\r\n"
                   "/* Since revision " + abi_register.token_of("two") + ". */\r\n")
        plain = put(PICO_INCLUDE / "zext.h", "/* No note. */\n")
        put(PICO_INCLUDE / "notes.txt", "kept as it is " + abi_register.TOKEN + "\n")
        numbers = Numbers(root, pico)
        # Red if a filed record's revision or a pending record's next one is not written, or the
        # line ends of the checkout are changed.
        shipped = shipped_text(note, root, numbers)
        expect("a note's token is the revision of the record it names, a pending one as its landing "
               "would number it, line ends kept",
               shipped == "/* Since revision 3. */\r\n/* Since revision 4. */\r\n", shipped)
        expect("a text with no token is its bytes", shipped_text(plain, root, numbers) == "/* No note. */\n")
        outside = Path(tmp) / "outside.h"
        outside.write_text("/* no token */\n", encoding="utf-8")
        expect("a text with no token outside the checkout reads no register",
               shipped_text(outside, root, Numbers(Path(tmp) / "none")) == "/* no token */\n")
        outside.write_text(abi_register.token_of("one") + "\n", encoding="utf-8")
        expect("a token outside the checkout is refused",
               "not in the checkout" in (refused(lambda: shipped_text(outside, root, numbers)) or ""))
        put(PICO_INCLUDE / "zext" / "b.h", "/* " + abi_register.token_of("gone") + " */\n")
        why = refused(lambda: stage(out, root, numbers=Numbers(root, pico)))
        expect("a token that names no record is refused, by its file, and nothing is staged",
               why is not None and why.startswith("crates/wz-capi-core/include/zext/b.h:")
               and not out.exists(), why)
        (root / PICO_INCLUDE / "zext" / "b.h").unlink()
        written = stage(out, root, numbers=Numbers(root, pico))
        expect("stage writes every file of the tree, the headers as packaged and the rest unchanged",
               sorted(p.as_posix() for p in written) == ["notes.txt", "zext.h", "zext/a.h", "zext/revision.h"]
               and (out / "zext" / "a.h").read_bytes()
               == b"/* Since revision 3. */\r\n/* Since revision 4. */\r\n"
               and (out / "notes.txt").read_text(encoding="utf-8").endswith(abi_register.TOKEN + "\n"),
               written)
        expect("a header outside every family's token directories is refused",
               refused(lambda: family_of(Path("docs/x.h"))) is not None)
        expect("a header of the capi-c directories is the capi-c family's",
               family_of(Path("crates/wz-capi-c/include/wz_capi_c.h")) is abi_register.CAPI_C)
        expect("staging a tree with no file is refused",
               refused(lambda: stage(out, root, Path("missing"), Numbers(root, pico))) is not None)

    print(f"capi-headers selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main() -> int:
    argv = sys.argv[1:]
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) == 2 and argv[0] == "stage":
        try:
            written = stage(Path(argv[1]))
        except (Unshippable, OSError, UnicodeDecodeError) as err:
            print(f"capi-headers: FAIL {err}", file=sys.stderr)
            return 1
        print(f"capi-headers: {len(written)} file(s) of {PICO_INCLUDE.as_posix()} staged under {argv[1]}")
        return 0
    print("usage: capi_headers.py stage DST | --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
