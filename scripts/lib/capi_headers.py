#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the C headers, and the texts beside them, as a package holds
them: each note's revision written in and the text of its threading arm alone.

A note of a header that says since which revision a declaration is there names the pending record
that brought it, `@abi-revision(<record>)` (abi_register.token_of), and holds no number: the
number is a fact of the landing, which the family's register records as the revision whose row
lists the record. A number the landing wrote into a header an item edits was settled with main's
side on a conflict (docs/design/derived-values-in-derived-files.md), so the landing writes none
there. The number is written here, into the copy a package holds, by abi_register.resolve, the
one rule; every program that packages a header or makes a text of one reads it through this module:

  scripts/pico-additional-forms.sh   stage: the include tree of the two library forms
  capi_library_build.py              stage: the headers of the pico library it builds
  pico_windows_package.py            shipped_text: each header, example and configuration document
                                     of a package
  capi_manual.py                     numbered_text and arm_text: the headers the reference facts are
                                     read from, of no one package

The revisions are the checkout's (abi_register.record_numbers), as its generated files state them: a
copy states no revision past the one its own zext/revision.h and the library built of the tree do.
In a tree before its landing a pending record is numbered as the next revision once
`abi_register.py generate` has numbered it, and has the last one filed until then. A token that names no record is refused, so no package copy holds one.
A text with no token is its bytes as they are, line ends kept, and reads no register.

A package holds the library of one threading arm of zenoh-pico (Z_FEATURE_MULTI_THREAD 1 or 0), and
its headers say what that library does and nothing of the other's. Both are written in the one
source header. The lines of a comment that speak of one arm stand between two marks, each a whole
line of that comment:

   * @arm(single-threaded)
   * A call of a session's functions on another thread is ...
   * @arm-end

The copy a package of that arm holds has the lines without the marks, a package of the other arm
neither, and a text of no one package (BOTH) the lines of both arms, each block after a line that
says which library it is of, written from its mark (arm_text). No line names an arm, in a block or
out of one: the reader of a package has one library, and a line that says which it is tells them of
another. A line in no block is true of both arms. A block holds lines of one comment and nothing
else: one that is opened inside another, that is left open where its comment ends, or whose mark is
no whole line of a comment is refused by its file and line, so no copy holds a mark and no
declaration is ever of one arm: which functions a library has, the preprocessor says.

The rule and the marks are those of every text a package copies from this tree, the headers, the
examples and the configuration documents alike. A text that only one arm's packages have a use for,
an example of that arm, is left out of the other's whole, not emptied by marks.

arm_findings holds the texts to it, asked by pico_windows_package.py --check, which knows the texts a
package carries and of which arm: a text as a package of one arm holds it that names an arm.
What names an arm is its word, the switch, and, of the other arm, a function its builds alone have,
which the sources of the ABI say (arm_functions), and a text its packages alone carry. Read in the
words of a text, its comments and its literals: a preprocessor line that asks Z_FEATURE_MULTI_THREAD
is code, and so is what stands under it, a comment there too, which may name the functions of the arm
that has it. A text the packages of one arm alone carry may name that arm, and is read whole, code
and all, for the other: a branch of the other arm in it runs in no package.

  python3 scripts/lib/capi_headers.py stage DST CONFIG_H   the pico headers (PICO_INCLUDE) under
                                                           DST, as a package of the build whose
                                                           config.h is CONFIG_H holds them: the
                                                           arm is the one CONFIG_H states
  python3 scripts/lib/capi_headers.py --selftest

Exit codes: 0 staged, or the selftest passed; 1 a token that names no record, a mark that is refused,
a config.h that states no arm, a register that does not read or a file that cannot be read or
written, and nothing is staged; 2 usage.
"""

from __future__ import annotations

import contextlib
import io
import re
import shutil
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import abi_register  # noqa: E402  (the registers, and the rule a token is resolved by)

ROOT = Path(__file__).resolve().parents[2]
#: The headers the pico library's packages hold: zext.h, its zext/ headers and zext_spi.h.
PICO_INCLUDE = Path(abi_register.ZEXT_INCLUDE)

#: The threading arms a library is built in, each by the word a mark, a text and a package name it by.
MULTI_THREADED, SINGLE_THREADED = "multi-threaded", "single-threaded"
ARMS = (MULTI_THREADED, SINGLE_THREADED)
#: The arm of a text that is no one package's: the lines of both.
BOTH = None
#: zenoh-pico's switch of the arm, and its value where a config.h defines it.
THREAD_MACRO = "Z_FEATURE_MULTI_THREAD"
THREAD_DEFINE = re.compile(rf"^[ \t]*#[ \t]*define[ \t]+{THREAD_MACRO}[ \t]+([0-9]+)[ \t]*$", re.M)
#: The word of a mark wherever it stands, and a mark as it is written: a whole line of a comment.
MARK = re.compile(r"(?<![\w.])@arm\b")
MARK_LINE = re.compile(r"[ \t]*\*?[ \t]*@arm(?:\((?P<arm>[^()\s]*)\)|(?P<end>-end))[ \t]*\r?")
MARK_NAME = re.compile(r"@arm\([^()]*\)")
#: A preprocessor line of a conditional, by its word, with the lines it is continued on.
CONDITIONAL = re.compile(r"^[ \t]*#[ \t]*(?P<word>if|ifdef|ifndef|endif)\b(?P<asked>(?:\\\r?\n|[^\n])*)", re.M)
#: The words of a C or a JSON5 text, its comments and its literals; the block comments by name.
C_TEXT = re.compile(r"""(?P<comment>/\*.*?\*/)|//[^\n]*|"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'""", re.S)
#: A function of the pico ABI that the builds of one arm alone have, as its source defines it.
ARM_FUNCTION = re.compile(r'^#\[cfg\((?P<single>not\()?feature = "multi-thread"\)?\)\]\n#\[no_mangle\]\n'
                          r'pub (?:unsafe )?extern "C" fn (?P<name>\w+)\(', re.M)
ABI_SOURCES = Path("crates/wz-capi-pico/src")


def _named(stem: str, value: str, threads: str) -> str:
    """The pattern of the words a comment names an arm by, wrapped over two lines of it or not: its
    own, the switch at its value, and that there is a choice of arms, which a package leaves no one:
    one of several, or the one a program or a library is of. An arm of another thing, a task's or a
    macro's, is none. A library or a build told apart by how many threads or whether tasks it has is
    an arm said in other words; a program of one thread, or a thread among several, is none."""
    return (rf"\b{stem}[-\s*]*thread(?:ed|ing)\b|\b{stem}-thread\b|\bthreading[\s*]+arms?\b"
            r"|\b(?:one|same|another|other|each|every|either|both|which)[\s*]+arms?\b"
            r"|\bthe[\s*]+arm(?:'s[\s*]+(?:rule|contract)|[\s*]+(?:it|the[\s*]+library))\b"
            rf"|\b(?:librar(?:y|ies)|builds?)[\s*]+(?:of[\s*]+{threads}|with(?:out)?[\s*]+(?:tasks|threads))\b"
            rf"|\b{THREAD_MACRO}[\s*=]+{value}\b")


ARM_WORDS = {MULTI_THREADED: _named("multi", "1", r"(?:several|many|two)[\s*]+threads"),
             SINGLE_THREADED: _named("single", "0", r"(?:one|a[\s*]+single)[\s*]+thread")}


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


def numbered_text(path: Path, root: Path = ROOT, numbers: Numbers | None = None) -> str:
    """The text of the header or source at 'path', of the checkout at 'root', with each token the
    revision of its record and its marks as they are: its bytes decoded as UTF-8 with their line
    ends, each line the line of the file."""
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


def arm_of(config_h: str) -> str:
    """The threading arm of the build whose config.h is the text 'config_h'."""
    stated = THREAD_DEFINE.findall(config_h)
    if len(stated) != 1:
        raise Unshippable(f"the config.h of the build defines {THREAD_MACRO} {len(stated)} times, not once, "
                          "so it states no threading arm")
    return SINGLE_THREADED if stated[0] == "0" else MULTI_THREADED


def _comment_lines(text: str) -> dict[int, int]:
    """The whole lines of the block comments of the C text 'text', by number, each with the line its
    comment opens on: the lines between the one that opens a comment and the one that ends it."""
    out: dict[int, int] = {}
    line, at = 1, 0
    for found in C_TEXT.finditer(text):
        first = line + text.count("\n", at, found.start())
        last = first + found.group().count("\n")
        if found["comment"]:
            out.update((number, first) for number in range(first + 1, last))
        line, at = last, found.end()
    return out


def _asked_spans(text: str) -> list[tuple[int, int]]:
    """The spans of the C text 'text' under a conditional that asks the switch of the arm, each from
    its first line's start to its last's: what the preprocessor gives the builds of one arm alone."""
    out: list[tuple[int, int]] = []
    open_at: list[int | None] = []
    comments = [said.span() for said in C_TEXT.finditer(text) if said["comment"]]
    for found in CONDITIONAL.finditer(text):
        if any(first <= found.start("word") < last for first, last in comments):
            continue
        if found["word"] != "endif":
            open_at.append(found.start() if THREAD_MACRO in found["asked"] else None)
        elif open_at and (start := open_at.pop()) is not None:
            out.append((start, found.end()))
    return out


def arm_text(text: str, arm: str | None, shown: str) -> tuple[str, list[int]]:
    """The C text 'text' of the file 'shown' as a package of the threading arm 'arm' holds it, and the
    line of 'text' each of its lines is: without the marks, and without the lines of the other
    arm's blocks; for BOTH, with a line that says whose a block is where its first mark stands. A
    mark that is no whole line of a comment, that names no arm, that opens a block inside another or
    ends none, and a block its comment ends in are refused."""
    if arm is not BOTH and arm not in ARMS:
        raise Unshippable(f"{arm!r} is no threading arm ({', '.join(ARMS)})")
    lines = text.split("\n")
    if not MARK.search(text):
        return text, list(range(1, len(lines) + 1))
    comments = _comment_lines(text)
    kept: list[str] = []
    numbers: list[int] = []
    opened: tuple[str, int] | None = None
    for number, line in enumerate(lines, 1):
        comment = comments.get(number)
        if opened is not None and comment != comments[opened[1]]:
            raise Unshippable(f"{shown}:{opened[1]}: the block this mark opens has no `@arm-end` in its comment")
        if MARK.search(line):
            mark = MARK_LINE.fullmatch(line)
            if comment is None or mark is None:
                raise Unshippable(f"{shown}:{number}: a mark of a threading arm is a whole line of a comment, "
                                  "` * @arm(<arm>)` or ` * @arm-end`")
            if mark["end"]:
                if opened is None:
                    raise Unshippable(f"{shown}:{number}: this mark ends a block no mark opened")
                opened = None
            elif opened is not None:
                raise Unshippable(f"{shown}:{number}: this mark opens a block inside the one line {opened[1]} opened")
            elif mark["arm"] not in ARMS:
                raise Unshippable(f"{shown}:{number}: {mark['arm']!r} is no threading arm ({', '.join(ARMS)})")
            else:
                opened = (mark["arm"], number)
                if arm is BOTH:
                    kept.append(MARK_NAME.sub(f"In the {mark['arm']} library:", line, count=1))
                    numbers.append(number)
            continue
        if opened is None or arm is BOTH or opened[0] == arm:
            kept.append(line)
            numbers.append(number)
    return "\n".join(kept), numbers


def shipped_text(path: Path, arm: str | None, root: Path = ROOT, numbers: Numbers | None = None) -> str:
    """The text of the header or source at 'path', of the checkout at 'root', as a package of the
    threading arm 'arm' holds it, or a text of no one package where it is BOTH: numbered_text, and
    of it what arm_text keeps."""
    shown = path.resolve()
    if shown.is_relative_to(root.resolve()):
        shown = shown.relative_to(root.resolve())
    return arm_text(numbered_text(path, root, numbers), arm, shown.as_posix())[0]


def carried_headers(root: Path = ROOT) -> dict[Path, tuple[str, ...]]:
    """The headers of PICO_INCLUDE at 'root', as arm_findings is given the texts packages carry: the
    packages of both threading arms hold every one."""
    return {path.relative_to(root): ARMS for path in sorted((root / PICO_INCLUDE).rglob("*.h"))}


def arm_functions(root: Path = ROOT) -> dict[str, set[str]]:
    """The functions of the pico ABI the builds of one threading arm alone have, by arm, as the
    sources of the ABI at 'root' define them."""
    out: dict[str, set[str]] = {arm: set() for arm in ARMS}
    for path in sorted((root / ABI_SOURCES).rglob("*.rs")):
        for found in ARM_FUNCTION.finditer(path.read_text(encoding="utf-8")):
            out[SINGLE_THREADED if found["single"] else MULTI_THREADED].add(found["name"])
    return out


def arm_findings(root: Path, carried: dict[Path, tuple[str, ...]]) -> list[str]:
    """Each name of a threading arm in the words of a text as a package holds it, by the line of the
    text, and each mark that is refused; of a text one arm's packages alone carry, each name of the
    other arm, in the code too. 'carried' is each text of the tree at 'root' a package copies, by its
    path there, with the arms whose packages carry it."""
    functions = arm_functions(root)
    out = [f"{ABI_SOURCES.as_posix()}: defines no function the {arm} arm alone has, as they are read "
           "(arm_functions), so a text that names one is not found" for arm in ARMS if not functions[arm]]
    alone = {arm: sorted(functions[arm]) + sorted(path.name for path, arms in carried.items() if arms == (arm,))
             for arm in ARMS}
    for path, arms in sorted(carried.items()):
        shown = path.as_posix()
        source = (root / path).read_text(encoding="utf-8")
        for arm in arms:
            other = SINGLE_THREADED if arm == MULTI_THREADED else MULTI_THREADED
            try:
                text, lines = arm_text(source, arm, shown)
            except Unshippable as err:
                out.append(str(err))
                break
            others = "|".join(rf"\b{re.escape(name)}\b" for name in alone[other])
            # A text of this arm's packages alone has no use for the other's code or for a block, and
            # may say which arm it is of.
            alone_here = arms == (arm,)
            either = rf"{ARM_WORDS[other]}|{ARM_WORDS[arm]}|\b{THREAD_MACRO}\b"
            words = re.compile(ARM_WORDS[other] if alone_here else either, re.I)
            functions_of_other = re.compile(others, re.I) if others else None
            asked_spans = [] if alone_here else _asked_spans(text)
            spoken = [(0, text)] if alone_here else [(said.start(), said.group()) for said in C_TEXT.finditer(text)]
            for start, said in spoken:
                under = any(first <= start < last for first, last in asked_spans)
                found_here = [(found, "an arm", "say what it says without the arm's name" if not alone_here else
                               "no package that carries the text has a use for it, so leave it out")
                              for found in words.finditer(said)]
                if functions_of_other is not None and not under:
                    found_here += [(found, f"what the {other} one alone has",
                                    "no package that carries the text has a use for it, so leave it out" if alone_here
                                    else f"give the lines that speak of it a block (` * @arm({other})` ... "
                                    "` * @arm-end`)") for found in functions_of_other.finditer(said)]
                for found, what, asked in found_here:
                    line = lines[text.count("\n", 0, start + found.start())]
                    out.append(f"{shown}:{line}: a package of the {arm} library holds "
                               f"{' '.join(found.group().replace('*', ' ').split())!r} here, which names {what}: "
                               f"{asked}")
    return out


def stage(dst: Path, arm: str | None, root: Path = ROOT, source: Path = PICO_INCLUDE,
          numbers: Numbers | None = None) -> list[Path]:
    """Write every file under 'root'/'source' under 'dst' as a package of the threading arm 'arm'
    holds it, a header or a source by shipped_text and any other file byte for byte; the files, from
    'dst'. Every text is read before anything is written, so a refusal writes nothing."""
    numbers = numbers or Numbers(root)
    top = root / source
    files = sorted(path for path in top.rglob("*") if path.is_file()) if top.is_dir() else []
    if not files:
        raise Unshippable(f"{source.as_posix()} holds no file to stage")
    texts = {path: shipped_text(path, arm, root, numbers) for path in files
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
        # Red if a filed record's revision is not written, or the line ends of the checkout are changed.
        shipped = shipped_text(note, BOTH, root, numbers)
        expect("a note's token is the revision of the record it names, line ends kept",
               shipped.startswith("/* Since revision 3. */\r\n"), shipped)

        # One copy states one revision. Red where a note is numbered past the revision the copy's own
        # zext/revision.h and the library of the same tree state.
        def stated_by_a_copy(where: str) -> tuple[set[str], str]:
            copied = Path(tmp) / where
            stage(copied, BOTH, root, numbers=Numbers(root, pico))
            rust = (root / abi_register.REVISION_RS).read_text(encoding="utf-8")
            return ({re.search(r"revision ([0-9]+)\. \*/\r\n$", (copied / "zext" / "a.h").read_bytes().decode())[1],
                     re.search(r"ZEXT_ABI_REVISION ([0-9]+)\n", (copied / "zext" / "revision.h").read_text())[1]},
                    re.search(r"ABI_REVISION: u32 = ([0-9]+);", rust)[1])

        files = {path: (root / path).read_bytes() for path in abi_register.generated(filed)}
        said = stated_by_a_copy("committed")
        expect("a copy of a tree whose pending records are not numbered states its library's revision alone",
               said == ({"3"}, "3"), said)
        abi_register.generate(root, pico)
        said = stated_by_a_copy("generated")
        expect("a copy of a tree whose pending records are numbered states the next one alone",
               said == ({"4"}, "4"), said)
        for path, held in files.items():
            put(path, held)
        expect("a text with no token and no mark is its bytes, whichever arm it is shipped for",
               all(shipped_text(plain, arm, root, numbers) == "/* No note. */\n" for arm in (*ARMS, BOTH)))
        outside = Path(tmp) / "outside.h"
        outside.write_text("/* no token */\n", encoding="utf-8")
        expect("a text with no token outside the checkout reads no register",
               shipped_text(outside, BOTH, root, Numbers(Path(tmp) / "none")) == "/* no token */\n")
        outside.write_text(abi_register.token_of("one") + "\n", encoding="utf-8")
        expect("a token outside the checkout is refused",
               "not in the checkout" in (refused(lambda: shipped_text(outside, BOTH, root, numbers)) or ""))
        put(PICO_INCLUDE / "zext" / "b.h", "/* " + abi_register.token_of("gone") + " */\n")
        why = refused(lambda: stage(out, BOTH, root, numbers=Numbers(root, pico)))
        expect("a token that names no record is refused, by its file, and nothing is staged",
               why is not None and why.startswith(f"{PICO_INCLUDE.as_posix()}/zext/b.h:")
               and not out.exists(), why)
        (root / PICO_INCLUDE / "zext" / "b.h").unlink()
        written = stage(out, BOTH, root, numbers=Numbers(root, pico))
        expect("stage writes every file of the tree, the headers as packaged and the rest unchanged",
               sorted(p.as_posix() for p in written) == ["notes.txt", "zext.h", "zext/a.h", "zext/revision.h"]
               and (out / "zext" / "a.h").read_bytes()
               == b"/* Since revision 3. */\r\n/* Since revision 3. */\r\n"
               and (out / "notes.txt").read_text(encoding="utf-8").endswith(abi_register.TOKEN + "\n"),
               written)
        expect("a header outside every family's token directories is refused",
               refused(lambda: family_of(Path("docs/x.h"))) is not None)
        expect("a header of the capi-c directories is the capi-c family's",
               family_of(Path("crates/wz-capi-c/include/wz_capi_c.h")) is abi_register.CAPI_C)
        expect("staging a tree with no file is refused",
               refused(lambda: stage(out, BOTH, root, Path("missing"), Numbers(root, pico))) is not None)

        # The lines of one threading arm. Red where a block of the other arm is kept, a mark is, or a
        # line end changes.
        marked = ("/* Both.\r\n * @arm(multi-threaded)\r\n * m.\r\n * @arm-end\r\n"
                  "   @arm(single-threaded)\r\n   s.\r\n\r\n   @arm-end\r\n"
                  " * After. */\r\nint f(void); /* '@' */\r\n")
        head, tail = "/* Both.\r\n", " * After. */\r\nint f(void); /* '@' */\r\n"
        of_multi, of_single = " * m.\r\n", "   s.\r\n\r\n"
        sentence = put(PICO_INCLUDE / "zext" / "arms.h", marked)
        expect("a package holds the lines of both arms and of its own, without the marks, and none of the other's",
               shipped_text(sentence, MULTI_THREADED, root, numbers) == head + of_multi + tail
               and shipped_text(sentence, SINGLE_THREADED, root, numbers) == head + of_single + tail)
        expect("a text of no one package holds the lines of both arms, each block after whose it is",
               shipped_text(sentence, BOTH, root, numbers)
               == head + " * In the multi-threaded library:\r\n" + of_multi
               + "   In the single-threaded library:\r\n" + of_single + tail)
        expect("each line kept is known by its line of the header",
               [arm_text(marked, arm, "a.h")[1] for arm in (MULTI_THREADED, SINGLE_THREADED, BOTH)]
               == [[1, 3, 9, 10, 11], [1, 6, 7, 9, 10, 11], [1, 2, 3, 5, 6, 7, 9, 10, 11]])
        staged = Path(tmp) / "multi"
        stage(staged, MULTI_THREADED, root, numbers=Numbers(root, pico))
        expect("stage writes the headers of the arm it is given",
               (staged / "zext" / "arms.h").read_bytes() == (head + of_multi + tail).encode("utf-8"))
        why = refused(lambda: arm_text("/* a */\n", "threaded", "a.h"))
        expect("a package of no threading arm is refused", why is not None and "no threading arm" in why, why)
        for name, text, line, said in (
                ("a mark that names no arm", "/*\n * @arm(threaded)\n * x\n * @arm-end\n */\n", 2, "no threading arm"),
                ("a block opened inside another",
                 "/*\n * @arm(multi-threaded)\n * @arm(single-threaded)\n * @arm-end\n */\n", 3, "inside the one line 2"),
                ("a block its comment ends in", "/*\n * @arm(multi-threaded)\n * x */\nint f(void);\n", 2, "no `@arm-end`"),
                ("a block around a declaration",
                 "/*\n * @arm(multi-threaded)\n */\nint f(void);\n/*\n * @arm-end\n */\n", 2, "no `@arm-end`"),
                ("an end with no block", "/*\n * x\n * @arm-end\n */\n", 3, "no mark opened"),
                ("a mark on the line that opens its comment",
                 "/* @arm(multi-threaded)\n * x\n * @arm-end\n */\n", 1, "a whole line of a comment"),
                ("a mark beside words", "/*\n * @arm(multi-threaded) x\n * @arm-end\n */\n", 2, "a whole line of a comment"),
                ("a mark of another shape", "/*\n * @arm-start\n * @arm-end\n */\n", 2, "a whole line of a comment"),
                ("a mark in code", "int a;\n@arm(multi-threaded)\n@arm-end\n", 2, "a whole line of a comment"),
                ("a mark in a line comment", "// a\n// @arm-end\n", 2, "a whole line of a comment")):
            why = refused(lambda: arm_text(text, BOTH, "a.h"))
            expect(f"{name} is refused, by its file and line",
                   why is not None and why.startswith(f"a.h:{line}: ") and said in why, why)
        for name, config_h, arm in (("1", f"#define {THREAD_MACRO} 1\n", MULTI_THREADED),
                                    ("0", f"#define {THREAD_MACRO} 0\n", SINGLE_THREADED),
                                    ("no value", "#define Z_FEATURE_QUERY 1\n", None),
                                    ("two values", f"#define {THREAD_MACRO} 1\n#define {THREAD_MACRO} 0\n", None)):
            if arm is None:
                expect(f"a config.h that states {name} of the switch states no arm, and is refused",
                       "no threading arm" in (refused(lambda: arm_of(config_h)) or ""))
            else:
                expect(f"a config.h that states {name} is the {arm} arm's", arm_of(config_h) == arm)

        # What a package of one arm holds of the arms. Red where a name of either is not found, or a line
        # that names none is a finding.
        def findings() -> list[str]:
            return arm_findings(root, carried_headers(root))

        why = findings()
        expect("sources that define no function of one arm alone are a finding for each arm",
               len(why) == len(ARMS) and all(ABI_SOURCES.as_posix() in finding for finding in why), why)
        put(ABI_SOURCES / "session.rs",
            '#[cfg(feature = "multi-thread")]\n#[no_mangle]\npub unsafe extern "C" fn zp_start(a: u8) {}\n'
            '#[cfg(not(feature = "multi-thread"))]\n#[no_mangle]\npub unsafe extern "C" fn zp_spin(a: u8) {}\n'
            '#[no_mangle]\npub unsafe extern "C" fn z_open(a: u8) {}\n')
        expect("the functions of one arm alone are read from the sources of the ABI",
               arm_functions(root) == {MULTI_THREADED: {"zp_start"}, SINGLE_THREADED: {"zp_spin"}}, arm_functions(root))
        expect("a header whose lines of one arm stand in its block names no arm", findings() == [],
               findings())
        for name, text, line in (
                ("the word of the single-threaded arm", "/*\n * x\n * In the single-threaded arm. */\n", 3),
                ("the word of the multi-threaded arm", "/* Multi-threaded: x */\n", 1),
                ("a word wrapped over two lines", "/* The single-\n * threaded arm. */\n", 1),
                ("the switch at its value", f"/* a\n * ({THREAD_MACRO} 0) */\n", 2),
                ("the switch", f"/* a\n * Requires: {THREAD_MACRO}. */\n", 2),
                ("the choice of an arm", "/* In either\n * threading arm. */\n", 2),
                ("an arm among several", "/* The library is one arm of the header. */\n", 1),
                ("the arm a program is of", "/* a\n * the arm it was compiled against. */\n", 2),
                ("a library of another arm", "/* a library of another\n * arm. */\n", 1),
                ("a library of one thread", "/* x\n * dropped in a library of one\n * thread. */\n", 2),
                ("libraries of several threads", "/* Libraries of several threads wait. */\n", 1),
                ("a build with tasks", "/* x\n * a\n * build with tasks polls. */\n", 3)):
            put(PICO_INCLUDE / "zext" / "b.h", text)
            why = findings()
            expect(f"{name} in a comment is a finding in a package of each arm, at its line",
                   len(why) == len(ARMS)
                   and all(finding.startswith(f"{PICO_INCLUDE.as_posix()}/zext/b.h:{line}: ")
                           and "which names an arm" in finding for finding in why), why)
        put(PICO_INCLUDE / "zext" / "b.h",
            "/*\n * @arm(multi-threaded)\n * In the multi-threaded arm m.\n * @arm-end\n */\n")
        why = findings()
        expect("a block that names the arm it is of is a finding, at its line, in a package of that arm",
               len(why) == 1 and why[0].startswith(f"{PICO_INCLUDE.as_posix()}/zext/b.h:3: ")
               and f"a package of the {MULTI_THREADED} library" in why[0] and "which names an arm" in why[0], why)
        put(PICO_INCLUDE / "zext" / "b.h", "/* Arm a task, or withdraw the arm of task index; the default arms do. */\n")
        expect("an arm of another thing is no finding", findings() == [], findings())
        put(PICO_INCLUDE / "zext" / "b.h",
            "/* A program of one thread, one of several threads, and a build with the task-stop capability. */\n")
        expect("a program of one thread and a build with a capability are no finding", findings() == [], findings())
        for name, text, line, of in (
                ("a function of the single-threaded arm", "/* x\n * zp_spin() reads. */\n", 2, SINGLE_THREADED),
                ("a function of the multi-threaded arm", "/* zp_start reads. */\n", 1, MULTI_THREADED),
                ("a function above the conditional of its arm",
                 f"/* zp_start reads. */\n#if {THREAD_MACRO} == 1\nint zp_start(void);\n#endif\n", 1, MULTI_THREADED),
                ("a name past a block, by its line of the header",
                 "/*\n * @arm(multi-threaded)\n * m\n * @arm-end\n * zp_spin. */\n", 5, SINGLE_THREADED)):
            put(PICO_INCLUDE / "zext" / "b.h", text)
            why = findings()
            expect(f"{name} in a comment is a finding, at its line",
                   len(why) == 1 and why[0].startswith(f"{PICO_INCLUDE.as_posix()}/zext/b.h:{line}: ")
                   and f"which names what the {of} one alone has" in why[0], why)
        put(PICO_INCLUDE / "zext" / "b.h",
            f"/* Of every build:\n#if is a word here. */\n#if defined(Z_X) && \\\n    {THREAD_MACRO} == 1\n#ifdef Z_Y\n"
            "/* zp_start and zp_starts. */\n#endif\nint zp_start(void);\n/* zp_start again. */\n#endif\n"
            "/* zp_spin_twice */\n")
        expect("code is no text, a comment under the conditional of an arm may name its functions, and a longer "
               "name is another", findings() == [], findings())
        put(PICO_INCLUDE / "zext" / "b.h", "/*\n * @arm(multi-threaded)\n * x */\n")
        why = findings()
        expect("a mark that is refused is one finding",
               len(why) == 1 and why[0].startswith(f"{PICO_INCLUDE.as_posix()}/zext/b.h:2: "), why)

        # A text the packages of one arm alone carry. Red where it is read as a text of both, or its
        # own name is not found in a text of the other arm's.
        example, beside = Path("examples") / "m.c", Path("examples") / "s.json5"
        both = PICO_INCLUDE / "zext" / "b.h"

        def beside_header(header: str, of_multi_text: str, of_single_text: str) -> list[str]:
            for path, text in ((both, header), (example, of_multi_text), (beside, of_single_text)):
                put(path, text)
            return arm_findings(root, {both: ARMS, example: (MULTI_THREADED,), beside: (SINGLE_THREADED,)})

        why = beside_header("/* x */\n", "/* Multi-threaded: zp_start(). */\n", "// single-threaded: zp_spin\n{}\n")
        expect("a text the packages of one arm alone carry may name that arm", why == [], why)
        why = beside_header("/* x */\n", 'puts("a");\nputs("the single-threaded arm");\n', "{}\n// zp_start reads.\n")
        expect("it may not name the other, in a literal or a line comment, and is found at its line",
               len(why) == 2 and why[0].startswith(f"{example.as_posix()}:2: ")
               and why[1].startswith(f"{beside.as_posix()}:2: ") and "'zp_start'" in why[1], why)
        why = beside_header("/* x */\n", "/* m */\n#if Z_FEATURE_MULTI_THREAD == 1\nzp_start();\n#else\nzp_spin();\n#endif\n",
                            "{}\n")
        expect("nor in its code, which its own arm's names may stand in",
               len(why) == 1 and why[0].startswith(f"{example.as_posix()}:5: ") and "'zp_spin'" in why[0], why)
        why = beside_header("/* See m.c. */\n", "/* m */\n", "{}\n")
        expect("a text a package of the other arm holds may not name it",
               len(why) == 1 and why[0].startswith(f"{both.as_posix()}:1: ") and "holds 'm.c' here" in why[0]
               and f"a package of the {SINGLE_THREADED} library" in why[0], why)

        # The headers of this tree. Red where one names an arm, or what a package of an arm holds of a
        # header differs from it outside the comments, so that a package's declarations are the tree's.
        why = arm_findings(ROOT, carried_headers(ROOT))
        expect("no header of this tree names an arm in a package of either", why == [], why)

        def code(text: str) -> list[str]:
            return C_TEXT.sub(lambda said: " " if said["comment"] else said.group(), text).split()

        differ = [f"{path.as_posix()} ({arm})" for path in carried_headers(ROOT) for arm in ARMS
                  for source in [(ROOT / path).read_text(encoding="utf-8")]
                  if code(arm_text(source, arm, path.as_posix())[0]) != code(source)]
        expect("the code of each header of this tree is the same in a package of either arm", differ == [], differ)

        # The command, over a tree of its own. Red where the arm is not the one CONFIG_H states, or a
        # refusal leaves a header behind.
        tree, config_h = Path(tmp) / "command", Path(tmp) / "config.h"
        (tree / PICO_INCLUDE).mkdir(parents=True)
        (tree / PICO_INCLUDE / "zext.h").write_bytes(marked.encode("utf-8"))

        def command(dst: Path, *more: str) -> int:
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                return main(["stage", str(dst), *more], tree)

        for value, own in ((1, of_multi), (0, of_single)):
            config_h.write_text(f"#define {THREAD_MACRO} {value}\n", encoding="utf-8")
            held = Path(tmp) / f"held-{value}"
            expect(f"stage DST CONFIG_H writes the headers of the arm a config.h of {THREAD_MACRO} {value} states",
                   command(held, str(config_h)) == 0
                   and (held / "zext.h").read_bytes() == (head + own + tail).encode("utf-8"))
        config_h.write_text("", encoding="utf-8")
        nothing = Path(tmp) / "nothing"
        expect("stage of a config.h that states no arm, and of one that is missing, exits 1 and writes nothing",
               command(nothing, str(config_h)) == 1 and command(nothing, str(config_h) + ".gone") == 1
               and not nothing.exists())
        expect("stage with no CONFIG_H is a usage error", command(nothing) == 2 and not nothing.exists())

    print(f"capi-headers selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str], root: Path = ROOT) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) == 3 and argv[0] == "stage":
        try:
            arm = arm_of(Path(argv[2]).read_text(encoding="utf-8"))
            written = stage(Path(argv[1]), arm, root)
        except (Unshippable, OSError, UnicodeDecodeError) as err:
            print(f"capi-headers: FAIL {err}", file=sys.stderr)
            return 1
        print(f"capi-headers: {len(written)} file(s) of {PICO_INCLUDE.as_posix()} staged under {argv[1]}, "
              f"of the {arm} library")
        return 0
    print("usage: capi_headers.py stage DST CONFIG_H | --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
