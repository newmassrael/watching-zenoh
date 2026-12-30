#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the reference facts of the pico C ABI library, exported as versioned
data, and the renderer and judge of a manual made from them.

## What this tree gives

The facts a manual of the library is made from, never written by hand: the units of every header a
package holds ('zext.h', each header of 'zext/', 'zext_spi.h'), their declarations and comments, the
codes of the errors header, the capabilities and the revision history of
'docs/abi/capi-pico/register.toml', the limits and policies of 'deploy/wz-config.toml' and the
schema of a message catalog. '--export OUT' writes them as one JSON document of the schema
'deploy/capi-reference.schema.json' (EXPORT_SCHEMA), each text with the hash a translation of it is
keyed by, so a manual kept elsewhere reads them at the commit it pins.

'--check' with no manual is the landing gate, and judges the facts alone:

- every public declaration of a package header ('zext_*', 'ZEXT_*', not 'zext_internal_*') has a
  comment: one above its block (the declarations with no blank line between them), one after it
  on its line, or, for the owned, loaned and moved types of a handle and its loan, move and drop
  functions, the comment of its owned type;
- no comment of a package header and no help of a limit or a policy says a word of the core's own
  design (shipped_names.DESIGN_WORDS): a rule's id, after 'rule' or bare as a heading of the
  conventions names it (CONVENTIONS), a round or an item of its debt register, 'door' for a
  function, a path of its design documents; and no comment of a header another library of a
  package holds, every header under the 'include/' of the crate of each bundle of
  'deploy/offline-build.json' (BUNDLES), says one either, its rule ids read after 'rule' alone;
- no comment, string or character literal, or word of an identifier of a text of a library's
  contract says a word of the core's own implementation (shipped_names.IMPLEMENTATION_WORDS): an
  engine's name, the core's words for what runs a session and for the end of a link in it, the
  language the library is written in, a component of the library, and what every other build of it
  does. Those texts are the package headers, the examples a package holds
  (EXAMPLES) and the headers of the zenoh-c ABI's library: another implementation implements the
  same headers, so a behaviour is stated by the capability, the policy or the value that states it;
- no text a package's library says in its log or as a refusal says a word of the core's own
  implementation: the string literals of the crates it is built from, but an assertion's
  (`log_vocabulary_findings`);
- no comment, literal or word of an identifier of those texts says a word of the core's own
  verification (shipped_names.VERIFICATION_WORDS): its continuous integration and its runs, a check
  it runs on itself, a tool of its own, the landing that took a change in, its own record of the ABI,
  or the library's own tests and their files: a program's author has the package, not the runs
  that judged it;
- the register reads;
- the export holds to its committed schema, and the schema to its version: its digest is the one
  'deploy/capi-reference-versions.json' recorded for that version, and every version recorded at
  the main an item lands on keeps its digest, so a schema that changes takes the next version. That
  last is a question of the item: '--versions-kept BASE' asks it of the commit whoever asks names
  (land_preflight.py, gate `manual`), and '--check' reads this tree alone.

## A manual

A manual is its maker's, given as a directory ('--manual DIR'): its 'manual.toml', the hand-written
pages, one Markdown file a page and a language under 'en/' and 'ko/', the Korean of the reference
under 'ko/reference/' (a catalog a header, '<page>.toml', whose entries are keyed by the declaration
and carry the hash of the English they translate), and its assets ('style.css', 'manual.js'). The
reference pages are made from the facts above, all but the revision history: a manual carries none
(owner, 2026-12-09), so what a revision says reaches the export alone. The maker renders the manual
it makes with a renderer of its own, from the export.

'--check --manual DIR' judges the English of that manual: every 'zext_*' and 'ZEXT_*' a page names
is in the headers, and every 'z_*', 'zp_*' and 'Z_*' in zenoh-pico's headers
('vendor/zenoh-pico/include'); a name ending in '*' is a prefix that must name something;
'manual.toml' lists every page there is and no page that is not; every link reaches a page and a
heading of it, every picture is there, every arm passage is closed; and the manual renders, in each
threading arm, as one HTML file that opens with no network (a table of contents, a search, a light
and a dark theme, English and Korean behind one switch).

'--check-translations --manual DIR' is the judgement of a finished manual: every page has its
Korean, made from the English as it is now (the hash of the English page its first comment states),
with the headings of the English and names and links that hold; every comment of the reference has
its catalog entry made from the comment as it is now, and no entry translates what is gone. A page
or an entry that is missing or stale is shown in the Korean manual as the English with a mark that
its translation is pending, so a manual never waits on a translation.

'--extra DIR' adds the pages of another directory of the same shape (its 'manual.toml', 'en/',
'ko/', 'img/'), each of its sections in a slot the manual's 'manual.toml' declares, in the order of
its 'order' within the slot. The text uses the library's default names, and a package writes its
own over the finished file ('named_text' of 'pico_windows_package.py'); no id, link or stored key of
the file holds those names, so the renaming leaves every link working.

  python3 scripts/lib/capi_manual.py --check
  python3 scripts/lib/capi_manual.py --versions-kept BASE
  python3 scripts/lib/capi_manual.py --export OUT.json
  python3 scripts/lib/capi_manual.py --check --manual DIR [--extra DIR]...
  python3 scripts/lib/capi_manual.py --check-translations --manual DIR [--extra DIR]...
  python3 scripts/lib/capi_manual.py --source-hash PAGE --manual DIR [--extra DIR]...
  python3 scripts/lib/capi_manual.py --translation-skeleton PAGE --manual DIR
  python3 scripts/lib/capi_manual.py --selftest

Exit codes: 0 the facts or the manual hold (or were written); 1 findings, one a line, and '--export'
writes nothing; 2 usage, or a source the judgement needs and cannot read (zenoh-pico's
headers in a clone whose submodules were not checked out, for a manual): not a pass.
"""

from __future__ import annotations

import base64
import hashlib
import html
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from decl_toml import read_decl_toml  # noqa: E402
from wz_config import ZEXT_INCLUDE  # noqa: E402
import abi_register  # noqa: E402  (the register's reader, and what a revision says to a reader)
import capi_abi_baseline_gate  # noqa: E402  (the header rules of a guard and an error name, one each)
import capi_headers  # noqa: E402  (a header as a package holds it, each note's revision written in)
import lane_graph  # noqa: E402  (the reader of a Rust text's test items)
import shipped_names  # noqa: E402  (the words of the core's design no package text says)

ROOT = Path(__file__).resolve().parents[2]
# The export of the reference facts (`--export`): its schema, whose `$id` names its version, and the
# digest of the schema of each version, recorded once and never changed, so a schema that changes moves
# its version (`schema_version_findings`).
REFERENCE_SCHEMA = Path("deploy/capi-reference.schema.json")
REFERENCE_VERSIONS = Path("deploy/capi-reference-versions.json")
EXPORT_SCHEMA = "wz-capi-reference/2"
CATALOG_SCHEMA = Path("deploy/message-catalog.schema.json")
WORKSPACE_MANIFEST = Path("Cargo.toml")
ERRORS_HEADER = "zext/errors.h"
INCLUDE = Path(ZEXT_INCLUDE)
EXT_HEADER = "zext.h"
EXT_DIR = "zext"
SPI_HEADER = "zext_spi.h"
REGISTER = Path("docs/abi/capi-pico/register.toml")
PICO_INCLUDE = Path("vendor/zenoh-pico/include")
# The C examples a package holds: a name of the library's they define (an environment variable an
# example reads, say) is one a page may name, as the package carries it.
EXAMPLES = Path("crates/wz-capi-pico/examples/c")
# The other texts of a library's contract a package carries beside its headers and EXAMPLES: the
# program-supplied transport and the single-threaded program it carries as examples and the
# configuration documents (pico_windows_package.py's TRANSPORT_EXAMPLE, SINGLE_THREAD_EXAMPLE and
# FIXED_FILES), read for the words of the implementation as the headers are. The usage and release
# notes a package carries are its maker's (pico_windows_package.py's NOTES_OPTION), as its manual is,
# and read where the maker writes them.
CONTRACT_TEXTS = (Path("crates/wz-capi-pico/tests/c/pico_app_transport.c"), Path("deploy/wz-config.schema.json"),
                  CATALOG_SCHEMA,
                  Path("crates/wz-capi-pico/tests/c/pico_single_thread.c"),
                  Path("crates/wz-app-frame/catalog/synthetic.json5"))
SCHEMA = "wz-manual/1"
LANGS = ("en", "ko")
ARMS = {"multi": capi_headers.MULTI_THREADED, "single": capi_headers.SINGLE_THREADED}
ASSETS = ("style.css", "manual.js")
PAGE_ID = re.compile(r"[a-z0-9][a-z0-9-]*")
# The ids the generated pages take; a page of a directory may not take one. The revisions of the
# register are no page: a manual carries no revision history.
GENERATED = ("capabilities",)
REF_PREFIX = "ref-"
SOURCE_MARK = re.compile(r"<!--\s*source-sha256:\s*([0-9a-f]{64})\s*-->")
ARM_MARK = re.compile(r"^<!-- arm: (multi-threaded|single-threaded|end) -->$")
HTML_COMMENT = re.compile(r"<!--.*?-->", re.S)
# A name of the interface as a page writes it: not inside a longer word, a path or a file name.
NAME_TOKEN = re.compile(r"(?<![\w./\\-])((?:zext|ZEXT|zp|z|Z)_\w*)(\*?)(?![\w*]|\.[A-Za-z])")
CODE_SPAN = re.compile("\x60([^\x60]+)\x60")
ESCAPED = re.compile(r"\\([\\\x60*_\[\]{}()#+.!|-])")
LIST_ITEM = re.compile(r"^( *)([-*]|\d+\.) +(.*)$")
TABLE_RULE = re.compile(r"^\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?$")
FEATURE = re.compile(r"\b(ZEXT_FEATURE_\w+|Z_FEATURE_\w+)\b")
FAMILY_TYPE = re.compile(r"zext_(?:owned|loaned|moved)_(\w+)_t")
FAMILY_FN = re.compile(r"zext_(\w+?)_(?:loan|loan_mut|move|drop|take|clone)")
CALLOUTS = {"Note": "note", "Tip": "tip", "Caution": "caution", "Warning": "warning",
            "참고": "note", "팁": "tip", "주의": "caution", "경고": "warning"}
IMAGE_TYPES = {".png": "image/png", ".jpg": "image/jpeg", ".svg": "image/svg+xml"}
# The words the manual itself says, in each language.
UI = {
    "en": {"search": "Search", "contents": "Contents", "on_this_page": "On this page",
           "prev": "Previous", "next": "Next", "pending": "Translation pending",
           "pending_page": "The Korean of this page is pending; the English is shown.",
           "capability": "Capability", "switch": "zenoh-pico switch", "family": "handle family of",
           "pointer": "the pointer type of",
           "copy": "Copy", "copied": "Copied", "theme": "Light or dark", "other_lang": "한국어",
           "capabilities": "Capabilities", "id": "Id", "name": "Name", "macro": "Macro", "decls": "Declarations",
           "retired": "retired at revision", "no_results": "No results",
           "cap_lead": "Every capability of the library by its stable id, with the declarations a "
                       "build without it leaves out.",
           "ref_lead": "The declarations of this header, with their comments."},
    "ko": {"search": "검색", "contents": "목차", "on_this_page": "이 페이지의 내용",
           "prev": "이전", "next": "다음", "pending": "번역 대기",
           "pending_page": "이 페이지의 한국어 번역이 아직 없어 영어 원문을 표시합니다.",
           "capability": "기능", "switch": "zenoh-pico 스위치", "family": "다음 핸들 묶음에 속합니다:",
           "pointer": "다음 함수의 포인터 형식입니다:",
           "copy": "복사", "copied": "복사됨", "theme": "밝게 또는 어둡게", "other_lang": "English",
           "capabilities": "기능 목록", "id": "ID", "name": "이름", "macro": "매크로", "decls": "선언",
           "retired": "폐기된 리비전", "no_results": "결과가 없습니다",
           "cap_lead": "라이브러리의 모든 기능을 고정 ID 순으로 보여 줍니다. 각 기능이 빠진 빌드에서 "
                       "선언되지 않는 항목도 함께 표시합니다.",
           "ref_lead": "이 헤더의 선언과 그 설명입니다."},
}


class Refusal(Exception):
    """The judgement cannot be made: a usage error or a source it cannot read (exit 2)."""


def sha256(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def short_hash(text: str) -> str:
    return sha256(text)[:16]


def slug(text: str) -> str:
    plain = re.sub(r"[\x60*\[\]()]", "", text)
    return re.sub(r"[^a-z0-9]+", "-", plain.lower()).strip("-") or "section"


def read_toml(path: Path, shown: str) -> tuple[dict | None, list[str]]:
    if not path.is_file():
        return None, [f"{shown}: missing"]
    try:
        return read_decl_toml(path.read_text(encoding="utf-8")), []
    except (ValueError, UnicodeDecodeError) as err:
        return None, [f"{shown}: does not read as TOML: {err}"]


# ---------------------------------------------------------------------------
# The headers
# ---------------------------------------------------------------------------


@dataclass
class Decl:
    names: list[str]
    code: str
    line: int
    trailing: bool = False
    guard: tuple[str, ...] = ()


@dataclass
class Unit:
    kind: str  # intro, section, note or decls
    uid: str
    line: int
    title: str = ""
    doc: str = ""
    decls: list[Decl] = field(default_factory=list)
    under_section: bool = False

    @property
    def source(self) -> str:
        return short_hash(self.title + "\n\n" + self.doc if self.kind == "section" else self.doc)

    @property
    def names(self) -> list[str]:
        return [n for d in self.decls for n in d.names]


@dataclass
class Header:
    shown: str  # the path a program includes it by
    path: Path
    page: str
    units: list[Unit]
    text: str  # each note's revision written in (capi_headers.numbered_text), its lines the file's


def is_public(name: str) -> bool:
    return (name.startswith(("zext_", "ZEXT_"))
            and not re.match(r"(?:zext_(?:pfn_)?internal_|ZEXT_INTERNAL_)", name))


def comment_text(raw: str) -> str:
    """The words of a C comment: its delimiters and the leading stars of its lines gone, the
    common indent of the lines after the first removed, no blank line at either end."""
    body = raw[2:-2] if raw.endswith("*/") else raw[2:]
    lines = body.split("\n")
    rest = []
    for line in lines[1:]:
        starred = re.match(r"^\s*\*(?!/) ?(.*)$", line)
        rest.append(starred.group(1).rstrip() if starred else line.rstrip())
    text = lines[0].strip()
    if rest:
        text += "\n" + textwrap.dedent("\n".join(rest))
    return text.strip("\n").rstrip()


def strip_c_comments(code: str) -> str:
    return re.sub(r"/\*.*?\*/|//[^\n]*", " ", code, flags=re.S)


def code_names(code: str) -> list[str]:
    """The names a C statement declares."""
    text = strip_c_comments(code)
    text = re.sub(r"^\s*#.*$", " ", text, flags=re.M)
    text = " ".join(text.split())
    if text.startswith("typedef"):
        pointer = re.search(r"\(\s*(?:ZEXT_CALL\s*)?\*\s*(\w+)\s*\)\s*\(", text)
        if pointer and "{" not in text:
            return [pointer.group(1)]
        tail = text[text.rfind("}") + 1:] if "}" in text else text[len("typedef"):]
        return re.findall(r"(\w+)\s*(?:\[[^\]]*\]\s*)*[,;]", tail)
    tagged = re.match(r"(?:struct|union|enum)\s+(\w+)\s*\{", text)
    if tagged:
        return [tagged.group(1)]
    head = text.split("{", 1)[0]
    called = re.search(r"(\w+)\s*\(", head)
    if called:
        return [called.group(1)]
    return re.findall(r"(\w+)\s*(?:\[[^\]]*\])?\s*;", head)[-1:]


def lex(text: str) -> list[tuple]:
    """The header as a list of events: ('blank', line), ('comment', line, col, raw),
    ('pp', line, directive), ('code', line, end_line, statement)."""
    events: list[tuple] = []
    n, i, line = len(text), 0, 1
    start = None
    start_line = 0
    depth = 0
    first_brace = -1
    extern_c = 0

    def column(pos: int) -> int:
        return pos - (text.rfind("\n", 0, pos) + 1)

    def at_line_start(pos: int) -> bool:
        return text[text.rfind("\n", 0, pos) + 1:pos].strip() == ""

    while i < n:
        if text.startswith("/*", i):
            end = text.find("*/", i + 2)
            if end < 0:
                raise ValueError(f"line {line}: a comment that does not end")
            raw = text[i:end + 2]
            if start is None:
                events.append(("comment", line, column(i) if at_line_start(i) else -1, raw))
            line += raw.count("\n")
            i = end + 2
            continue
        if text.startswith("//", i):
            end = text.find("\n", i)
            end = n if end < 0 else end
            if start is None:
                events.append(("comment", line, column(i) if at_line_start(i) else -1,
                               "/*" + text[i + 2:end] + " */"))
            i = end
            continue
        c = text[i]
        if c == "\n":
            line += 1
            i += 1
            if start is None:
                nxt = text.find("\n", i)
                if nxt >= 0 and text[i:nxt].strip() == "" and (not events or events[-1][0] != "blank"):
                    events.append(("blank", line))
            continue
        if c == "#" and start is None and at_line_start(i):
            j, begin = i, line
            while j < n and text[j] != "\n":
                if text.startswith("/*", j):
                    close = text.find("*/", j + 2)
                    if close < 0:
                        raise ValueError(f"line {line}: a comment that does not end")
                    line += text[j:close].count("\n")
                    j = close + 2
                    continue
                if text[j] == "\\" and text[j + 1:j + 2] == "\n":
                    line += 1
                    j += 2
                    continue
                j += 1
            events.append(("pp", begin, text[i:j]))
            i = j
            continue
        if c.isspace():
            i += 1
            continue
        if start is None:
            start, start_line, depth, first_brace = i, line, 0, -1
        if c in "\"'":
            j = i + 1
            while j < n and text[j] != c:
                j += 2 if text[j] == "\\" else 1
            i = j + 1
            continue
        if c == "{":
            head = text[start:i].strip()
            if depth == 0 and re.fullmatch(r'extern\s+"C"', head):
                extern_c += 1
                start = None
                i += 1
                continue
            if depth == 0 and first_brace < 0:
                first_brace = i
            depth += 1
        elif c == "(":
            depth += 1
        elif c in ")}":
            if c == "}" and depth == 0 and extern_c and text[start:i].strip() == "":
                extern_c -= 1
                start = None
                i += 1
                continue
            depth -= 1
            if c == "}" and depth == 0 and first_brace >= 0:
                head = text[start:first_brace]
                if "(" in head and not re.match(r"\s*(typedef|struct|union|enum)\b", head):
                    events.append(("code", start_line, line, text[start:i + 1]))
                    start = None
        elif c == ";" and depth == 0:
            events.append(("code", start_line, line, text[start:i + 1]))
            start = None
        i += 1
    if start is not None and text[start:].strip():
        raise ValueError(f"line {start_line}: a statement that does not end")
    return events


def parse_header(text: str, shown: str, page: str, lines: list[int] | None = None) -> tuple[list[Unit], list[str]]:
    """The units of a header: its opening comment, its sections (a comment whose first line is a
    rule of '=' or '-'), its notes (a comment with no declaration under it) and its blocks of
    declarations, each with the comment above it. 'lines' is the line of the file each line of
    'text' is, where 'text' is not the whole file (capi_headers.arm_text): every line said is the
    file's."""
    try:
        events = lex(text)
    except ValueError as err:
        return [], [f"{shown}: {err}"]
    units: list[Unit] = []
    findings: list[str] = []
    frames: list[dict] = []
    current: Unit | None = None
    pending: tuple[int, str] | None = None
    last_decl: Decl | None = None
    last_end = -10
    seen_comment = False
    guard_name: str | None = None
    banner_open = False
    used: dict[str, int] = {}

    def at(line: int) -> int:
        return line if lines is None else lines[line - 1]

    def uid(base: str) -> str:
        used[base] = used.get(base, 0) + 1
        return base if used[base] == 1 else f"{base}@{used[base]}"

    def anchor() -> str:
        for unit in reversed(units):
            if unit.kind != "note":
                return unit.uid
        return "intro"

    def flush_pending() -> None:
        nonlocal pending
        if pending is not None:
            line, doc = pending
            units.append(Unit("note", uid(f"note:{anchor()}"), line, doc=doc))
            pending = None

    def close() -> None:
        nonlocal current
        if current is not None:
            if current.names:
                units.append(current)
            current = None

    def skipped() -> bool:
        return any(frame["skip"] for frame in frames)

    def guard() -> tuple[str, ...]:
        out: list[str] = []
        for frame in frames:
            out += [f for f in frame["feats"] if f not in out]
        return tuple(out)

    def add(decl: Decl) -> None:
        nonlocal current, pending, last_decl, last_end
        if current is None:
            doc = pending[1] if pending else ""
            current = Unit("decls", "", decl.line, doc=doc, under_section=banner_open and not pending)
            pending = None
        current.decls.append(decl)
        if not current.uid and decl.names:
            current.uid = uid(decl.names[0])
        last_decl = decl

    for event in events:
        kind = event[0]
        if kind == "pp":
            directive = event[2]
            word = re.match(r"#\s*(\w+)\s*(.*)", directive, re.S)
            if not word:
                continue
            verb, rest = word.group(1), " ".join(word.group(2).replace("\\\n", " ").split())
            rest = strip_c_comments(rest).strip()
            if verb in ("if", "ifdef", "ifndef"):
                guard_name = rest if verb == "ifndef" else None
                positive_cplus = verb != "ifndef" and rest in ("__cplusplus", "defined(__cplusplus)")
                frames.append({"skip": positive_cplus, "cplus": positive_cplus,
                               "feats": () if verb == "ifndef" else tuple(dict.fromkeys(FEATURE.findall(rest)))})
            elif verb == "elif" and frames:
                frames[-1].update(skip=False, feats=tuple(dict.fromkeys(FEATURE.findall(rest))))
            elif verb == "else" and frames:
                frames[-1].update(skip=False, feats=())
            elif verb == "endif":
                if not frames:
                    findings.append(f"{shown}:{at(event[1])}: an #endif with no #if")
                else:
                    frames.pop()
            elif verb == "define" and not skipped():
                name = re.match(r"(\w+)", rest)
                if name and name.group(1) == guard_name and rest == name.group(1):
                    guard_name = None
                    continue
                if name and is_public(name.group(1)):
                    add(Decl([name.group(1)], directive, event[1],
                             trailing="/*" in directive or "//" in directive, guard=guard()))
                    last_end = event[1] + directive.count("\n")
            continue
        if skipped():
            continue
        if kind == "blank":
            close()
            flush_pending()
            banner_open = False
            continue
        if kind == "comment":
            line, col, raw = event[1], event[2], event[3]
            follows = last_decl is not None and current is not None
            if col == -1 or (col > 0 and follows and line <= last_end + 1):
                if follows:
                    last_decl.trailing = True
                    last_end = line + raw.count("\n")
                continue
            close()
            flush_pending()
            banner_open = False
            doc = comment_text(raw)
            if not seen_comment and not units:
                seen_comment = True
                intro = "\n".join(l for l in doc.split("\n") if not l.lstrip().startswith("SPDX-"))
                intro = intro.strip("\n")
                if intro.strip():
                    units.append(Unit("intro", "intro", line, doc=textwrap.dedent(intro)))
                continue
            seen_comment = True
            first, _, body = doc.partition("\n")
            rule = re.match(r"^[=\-]{3,}\s*(.*?)\s*[=\-]*$", first)
            if rule:
                title = rule.group(1).strip()
                body = textwrap.dedent(body).strip("\n")
                units.append(Unit("section", uid(f"section:{slug(title)}"), line, title=title,
                                  doc=body))
                banner_open = bool(body.strip())
                continue
            pending = (line, doc)
            continue
        if kind == "code":
            names = [n for n in code_names(event[3]) if is_public(n)]
            add(Decl(names, event[3], event[1], guard=guard()))
            last_end = event[2]
    close()
    flush_pending()
    if frames:
        findings.append(f"{shown}: an #if that does not end")
    for unit in units:
        unit.line = at(unit.line)
        for decl in unit.decls:
            decl.line = at(decl.line)
    return units, findings


def header_paths(root: Path) -> list[tuple[str, Path, str]]:
    """(shown path, file, page id) of each header a package holds."""
    include = root / INCLUDE
    out = [(EXT_HEADER, include / EXT_HEADER, REF_PREFIX + "zext")]
    for path in sorted((include / EXT_DIR).glob("*.h")):
        out.append((f"{EXT_DIR}/{path.name}", path, REF_PREFIX + path.stem))
    out.append((SPI_HEADER, include / SPI_HEADER, REF_PREFIX + "spi"))
    return out


def documentation_findings(headers: list[Header], rel: str) -> list[str]:
    """A public name with no comment at any of its declarations, and no handle family's."""
    documented: set[str] = set()
    first_site: dict[str, tuple[str, int]] = {}
    for header in headers:
        for unit in header.units:
            for decl in unit.decls:
                for name in decl.names:
                    first_site.setdefault(name, (header.shown, decl.line))
                    if unit.doc.strip() or unit.under_section or decl.trailing:
                        documented.add(name)
    out = []
    for name, (shown, line) in first_site.items():
        if covered(name, documented):
            continue
        out.append(f"{rel}/{shown}:{line}: {name} has no comment (one above its block, one after "
                   "it on its line, or its handle family's above its owned type)")
    return out


def decl_kind(decl: Decl) -> str:
    """What a declaration of a header declares: a macro, a type, a function or another declaration."""
    text = " ".join(strip_c_comments(decl.code).split())
    if text.startswith("#"):
        return "macro"
    if re.match(r"(?:typedef|struct|union|enum)\b", text):
        return "type"
    return "function" if "(" in text else "declaration"


def guard_rule_findings(headers: list[Header]) -> list[str]:
    """The ABI baseline's rule that only a function stands under a ZEXT_FEATURE_* guard
    (`capi_abi_baseline_gate.guard_findings`), asked of the package headers' text with no compiler:
    the baseline asks it of the declarations one probe compiles, so an arm whose probes leave a
    capability off, or a host no lane builds before the landing, met it only after."""
    decls, code = [], {}
    for header in headers:
        path = str(header.path)
        code[path] = capi_abi_baseline_gate.split_comments(header.text.split("\n"))[0]
        for unit in header.units:
            for decl in unit.decls:
                kind = decl_kind(decl)
                if kind != "macro":
                    decls += [(kind, name, path, decl.line) for name in decl.names]
    return capi_abi_baseline_gate.guard_findings(decls, code)


# An integer constant as a header's text defines it, read with no compiler: an object-like macro that
# has a value, or an enumerator (its name first in the body of an enum or after a comma there).
OBJECT_MACRO = re.compile(r"^[ \t]*#[ \t]*define[ \t]+([A-Za-z_]\w*)(?![\w(])[ \t]*\S", re.M)
ENUM_BODY = re.compile(r"\benum\b[^{;]*\{([^}]*)\}")
ENUMERATOR = re.compile(r"(?:^|,)\s*([A-Za-z_]\w*)\s*(?==|,|$)")
# The error names zext's headers alone define (capi_abi_baseline_gate.ERROR_NAME_RE holds them too).
OWN_ERROR_PREFIX = "ZEXT_ERR_"


def defined_constants(texts: list[str]) -> set[str]:
    """The names the C headers of 'texts' define as an integer constant (OBJECT_MACRO, ENUMERATOR)."""
    names: set[str] = set()
    for text in texts:
        code = strip_c_comments(text)
        names.update(OBJECT_MACRO.findall(code))
        for body in ENUM_BODY.findall(code):
            names.update(ENUMERATOR.findall(body))
    return names


def error_rule_findings(root: Path, headers: list[Header]) -> list[str]:
    """The ABI baseline's rule that an error a comment of the package headers names is an integer
    constant a package header defines (`capi_abi_baseline_gate.error_findings`), asked of the
    headers' text and zenoh-pico's with no compiler: the baseline asks it only where a lane runs the
    pinned compiler, so a door's text that names a code no program can compare with by that name
    reached a package before the core refused it. Where zenoh-pico's headers are absent (the
    reference is judged without them) only zext's own names (ZEXT_ERR_*) are asked, which no header
    but zext's defines; the rest stay the baseline's."""
    try:
        pico = [p.read_text(encoding="utf-8", errors="replace") for p in pico_headers(root)]
    except Refusal:
        pico = None
    defined = defined_constants([h.text for h in headers] + (pico or []))

    def undefined(names: set[str]) -> set[str]:
        asked = names if pico is not None else {n for n in names if n.startswith(OWN_ERROR_PREFIX)}
        return asked - defined

    notes = {str(h.path): capi_abi_baseline_gate.split_comments(h.text.split("\n"))[1] for h in headers}
    return capi_abi_baseline_gate.error_findings(notes, undefined)


# The document the rules' ids are the headings of ('### E2. ...'): an id a comment names bare, with
# no 'rule' before it ('the L2 forms'), is read against them (`shipped_names.design_words`).
CONVENTIONS = Path("docs/design/zext-conventions.md")
RULE_HEADING = re.compile(r"^### ([A-Z][0-9]+[a-z]?)\. ", re.M)
C_COMMENT = re.compile(r"/\*.*?\*/|//[^\n]*", re.S)
CONFIG_ROWS = (("limits", "limit"), ("policies", "policy"))
# The bundles built beside this package (`offline_build.py`): the C headers
# under the `include/` of a bundle's crate reach the program that links its library as this
# package's headers do, so their comments are held to the same words (`bundle_vocabulary_findings`).
BUNDLES = Path("deploy/offline-build.json")
CRATES = Path("crates")
# The library a package holds, whose log and refusals its program's author reads
# (`log_vocabulary_findings`).
LIBRARY = "wz-capi-pico"
# What a Rust text is read by for its literals: its comments and character literals are passed over.
RUST_TOKEN = re.compile(r"""//[^\n]*|/\*.*?\*/|\b[bc]?r(?P<fence>#*)(?P<raw>".*?")(?P=fence)|(?P<said>"(?:[^"\\]|\\.)*")"""
                        r"""|'(?:[^'\\\n]|\\[^\n]{1,9}?)'|(?P<open>[(\[{])|(?P<close>[)\]}])""", re.S)
RUST_WRAP = re.compile(r"\s*\\\n\s*")
CALLED = re.compile(r"(#!?|\w+!?)\s*\Z")
UNTOLD = re.compile(r"(?:debug_)?assert(?:_eq|_ne)?!|panic!|unreachable!|todo!|unimplemented!|compile_error!"
                    r"|expect|expect_err|#!?")
UNSAID = re.compile(r"\{[^{}]*\}|\bcrate::")
# A manifest's `[package]` name: the first `name` of the table, before the next table starts.
PACKAGE_NAME = re.compile(r'^\[package\][ \t]*$(?:(?!^\[).)*?^name\s*=\s*"([^"]+)"', re.M | re.S)


def rule_ids(root: Path) -> tuple[str, ...]:
    """The ids of the rules `CONVENTIONS` states, none where it is not in the tree."""
    path = root / CONVENTIONS
    return tuple(RULE_HEADING.findall(path.read_text(encoding="utf-8"))) if path.is_file() else ()


def vocabulary_findings(headers: list[Header], config: dict, rel: str, ids: tuple[str, ...] = ()) -> list[str]:
    """Each word of the core's design (`shipped_names.design_words`), and each rule id of `ids` named
    bare, in a comment of a package header or in the help of a limit or a policy of the declaration:
    the texts a package's headers and a manual carry to a program's author."""
    out = []
    for header in headers:
        out += comment_findings(header.text, f"{rel}/{header.shown}", ids)
    for key, noun in CONFIG_ROWS:
        for row in config.get(key, []):
            for _, word, why in shipped_names.design_words(str(row.get("help", "")), ids):
                out.append(f"deploy/wz-config.toml: the help of {noun} {row.get('id')} says {word!r}, {why}")
    return out


def comment_findings(text: str, shown: str, ids: tuple[str, ...] = ()) -> list[str]:
    """Each word of the core's design, and each rule id of `ids` named bare, in a comment of the C
    text `text`, by the line of the file `shown` names."""
    out = []
    for comment in C_COMMENT.finditer(text):
        first = text.count("\n", 0, comment.start())
        for line, word, why in shipped_names.design_words(comment.group(0), ids):
            out.append(f"{shown}:{first + line}: says {word!r}, {why}")
    return out


# What a program's author reads of a C text, in one scan: its comments, its string and character
# literals, and the identifiers of its code.
C_TOKEN = re.compile(r"""(?P<comment>/\*.*?\*/|//[^\n]*)|(?P<literal>"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*')"""
                     r"|(?P<name>[A-Za-z_]\w*)", re.S)


def word_findings(text: str, shown: str, words: Callable[[str], list[tuple[int, str, str]]], kind: str) -> list[str]:
    """Each word `words` finds in what the C text `text` says to a program's author, by the line of
    the file `shown` names, as `kind`: in a comment, in a string or character literal, or as a word
    of an identifier of its code or named in its prose, whose words its underscores part
    (zext_engine_t says 'engine')."""
    out = []
    for token in C_TOKEN.finditer(text):
        said = token.group(0).replace("_", " ")
        first = text.count("\n", 0, token.start())
        for line, word, why in words(said):
            out.append(f"{shown}:{first + line}: says {word!r}, {kind}: {why}")
    return out


def implementation_findings(text: str, shown: str) -> list[str]:
    """Each word of the core's implementation (`shipped_names.implementation_words`) the C text
    `text` says to a program's author (`word_findings`)."""
    return word_findings(text, shown, shipped_names.implementation_words, shipped_names.IMPLEMENTATION_WORD_KIND)


def verification_findings(text: str, shown: str) -> list[str]:
    """Each word of the core's verification (`shipped_names.verification_words`) the C text `text`
    says to a program's author (`word_findings`)."""
    return word_findings(text, shown, shipped_names.verification_words, shipped_names.VERIFICATION_WORD_KIND)


def contract_texts(root: Path, headers: list[Header], rel: str) -> list[tuple[str, str]]:
    """(text, shown path) of every text of a library's contract: the package headers (`headers`,
    under `rel`), every file of the examples a package holds (`EXAMPLES`), the headers of the
    zenoh-c ABI's library (`abi_register.CAPI_C.headers`) and the texts a package carries beside
    them (`CONTRACT_TEXTS`, those of a tree that has them)."""
    out = [(header.text, f"{rel}/{header.shown}") for header in headers]
    paths = [path for path in sorted((root / EXAMPLES).iterdir()) if path.is_file()] if (root / EXAMPLES).is_dir() else []
    top = root / abi_register.CAPI_C.headers
    paths += sorted(top.glob("*.h")) if top.is_dir() else []
    paths += [root / text for text in CONTRACT_TEXTS if (root / text).is_file()]
    out += [(path.read_text(encoding="utf-8"), path.relative_to(root).as_posix()) for path in paths]
    return out


def implementation_vocabulary_findings(root: Path, headers: list[Header], rel: str) -> list[str]:
    """`implementation_findings` of every text of a library's contract (`contract_texts`)."""
    return [found for text, shown in contract_texts(root, headers, rel) for found in implementation_findings(text, shown)]


def verification_vocabulary_findings(root: Path, headers: list[Header], rel: str) -> list[str]:
    """`verification_findings` of every text of a library's contract (`contract_texts`)."""
    return [found for text, shown in contract_texts(root, headers, rel) for found in verification_findings(text, shown)]


def library_build(root: Path) -> dict[str, tuple[Path, frozenset[str]]]:
    """{crate: (its directory, the features of it the library may be built with)} of the crates of
    `CRATES` a package's library (`LIBRARY`) is built from, whatever features it is asked for: a
    crate that a feature of the library brings is among them with the features that one asks of it,
    and not with those only another product of the workspace asks."""
    manifests = {}
    for path in sorted((root / CRATES).glob("*/Cargo.toml")):
        text = path.read_text(encoding="utf-8")
        found = PACKAGE_NAME.search(text)
        if found:
            manifests[found.group(1)] = (path.parent, text)
    shared = root / WORKSPACE_MANIFEST
    workspace = shared.read_text(encoding="utf-8") if shared.is_file() else ""
    asked: dict[str, tuple[set[str], bool]] = {LIBRARY: (set(), True)} if LIBRARY in manifests else {}
    out = {}
    work = list(asked)
    while work:
        name = work.pop()
        model = lane_graph.feature_model(manifests[name][1], workspace)
        features, default = asked[name]
        brings = model and lane_graph._enabled(model, features, default, name == LIBRARY)
        if brings is None:
            raise ValueError(f"{(manifests[name][0] / 'Cargo.toml').relative_to(root).as_posix()}: "
                             "a manifest whose features are not read")
        every = {*features, *model.features} if name == LIBRARY else features
        out[name] = (manifests[name][0], lane_graph._features_on(model, every, default))
        for dep in model.deps:
            if dep.kind != "normal" or dep.name not in brings or dep.package not in manifests:
                continue
            held, by_default = asked.get(dep.package, (None, False))
            wants = (held or set()) | set(dep.features) | brings[dep.name]
            if held is None or wants != held or (dep.default and not by_default):
                asked[dep.package] = (wants, by_default or dep.default)
                work.append(dep.package)
    return out


def compiled(path: Path, features: frozenset[str], scans: dict[Path, lane_graph.RustScan]) -> bool:
    """Whether a build with `features` that is no test's may compile the source `path` of a crate:
    not where the `mod` that loads it, or one above it, is a test's or asks a feature that is not
    among them. A module whose `mod` is not found where its name says is read as compiled. `scans`
    keeps what a source that loads others says, for the next that asks."""
    while path.name not in ("lib.rs", "main.rs"):
        name, above = (path.parent.name, path.parent.parent) if path.name == "mod.rs" else (path.stem, path.parent)
        loads = [at for at in (above.with_suffix(".rs"), above / "mod.rs", above / "lib.rs") if at.is_file() and at != path]
        if not loads:
            return True
        path = loads[0]
        if path not in scans:
            scans[path] = lane_graph.rust_scan(path.read_text(encoding="utf-8"))
        scan = scans[path]
        asks = [needs for module, needs in scan.mod_cfgs if module == name]
        if name in {module for module, _ in scan.test_mods} \
                or (asks and not any(features.issuperset(way) for needs in asks for way in needs)):
            return False
    return True


def told_texts(text: str) -> list[tuple[int, str]]:
    """(line, text) of each string literal of more than one word the Rust text `text` may tell a
    program's author, in its log or as a refusal: not one an assertion or an attribute holds
    (`UNTOLD`), a literal's own wraps (a `\\` at a line's end) left out of it."""
    out = []
    held = [False]
    for token in RUST_TOKEN.finditer(text):
        if token["open"]:
            named = CALLED.search(text, max(0, token.start() - 40), token.start())
            held.append(held[-1] or bool(named and UNTOLD.fullmatch(named[1])))
        elif token["close"]:
            if len(held) > 1:
                held.pop()
        elif (token["said"] or token["raw"]) and not held[-1]:
            said = RUST_WRAP.sub(" ", token["said"]) if token["said"] else token["raw"]
            if " " in said:
                out.append((text.count("\n", 0, token.start()) + 1, said))
    return out


def _log_words(text: str) -> list[tuple[int, str, str, str]]:
    """(line, text, word, why) of each word of `log_vocabulary_findings` in a text of `text`."""
    return [(line, said, word, why) for line, said in told_texts(text)
            for _, word, why in shipped_names.implementation_words(UNSAID.sub(" ", said))]


def log_vocabulary_findings(root: Path) -> list[str]:
    """Each word of the core's implementation a text of a package's library (`library_build`,
    `told_texts`) says to a program's author. What a brace of a format holds is its argument's name
    and `crate::` a path a generator writes: neither is said."""
    out = []
    try:
        build = library_build(root)
    except ValueError as refused:
        return [str(refused)]
    scans: dict[Path, lane_graph.RustScan] = {}
    for where, features in build.values():
        for path in sorted((where / "src").rglob("*.rs")):
            text = path.read_text(encoding="utf-8")
            found = _log_words(text)
            if not found or not compiled(path, features, scans):
                continue
            kept = lane_graph.without_test_items(text)
            told = {said for _, said, _, _ in (found if kept is None else _log_words(kept))}
            out += [f"{path.relative_to(root).as_posix()}:{line}: says {word!r}, "
                    f"{shipped_names.IMPLEMENTATION_WORD_KIND}: {why}"
                    for line, said, word, why in found if said in told]
    return sorted(out)


def bundle_headers(root: Path) -> tuple[list[Path], list[str]]:
    """The C headers the bundles of `BUNDLES` hold: every '.h' under the `include/` of the crate
    of `CRATES` whose manifest names a bundle's package; and a finding for a declaration that is
    not there and for a bundle whose package no crate is, whose headers would go unread."""
    try:
        bundles = json.loads((root / BUNDLES).read_text(encoding="utf-8"))["bundles"]
    except (OSError, ValueError, KeyError, TypeError):
        return [], [f"{BUNDLES.as_posix()}: no list of bundles to read, so no header a bundle holds is read"]
    crates = {}
    for manifest in sorted((root / CRATES).glob("*/Cargo.toml")):
        found = PACKAGE_NAME.search(manifest.read_text(encoding="utf-8"))
        if found:
            crates[found.group(1)] = manifest.parent
    headers: list[Path] = []
    out = []
    for bundle in bundles:
        package = bundle.get("package") if isinstance(bundle, dict) else None
        crate = crates.get(package)
        if crate is None:
            out.append(f"{BUNDLES.as_posix()}: a bundle names the package {package!r}, which no crate of "
                       f"{CRATES.as_posix()}/ is, so its headers are not read")
            continue
        headers += sorted(p for p in (crate / "include").rglob("*.h") if p.is_file())
    return headers, out


def bundle_vocabulary_findings(root: Path) -> list[str]:
    """Each word of the core's design in a comment of a header a bundle holds (`bundle_headers`).
    The ids of `CONVENTIONS` are this package's rules and are not read bare there: in another
    library's header the same letters name something else (a link layer, a placeholder)."""
    headers, out = bundle_headers(root)
    for path in headers:
        out += comment_findings(path.read_text(encoding="utf-8"), path.relative_to(root).as_posix())
    return out


def covered(name: str, documented: set) -> bool:
    """Whether a name has its comment: its own, its handle family's (the owned type's), or, for
    the pointer type of a door (zext_pfn_X_t), the door's."""
    if name in documented:
        return True
    owner = family_owner(name)
    if owner and owner in documented:
        return True
    door = pointer_door(name)
    return bool(door) and covered(door, documented)


def pointer_door(name: str) -> str | None:
    pointer = re.fullmatch(r"zext_pfn_(\w+)_t", name)
    return f"zext_{pointer.group(1)}" if pointer else None


def family_owner(name: str) -> str | None:
    typed = FAMILY_TYPE.fullmatch(name)
    if typed:
        return f"zext_owned_{typed.group(1)}_t"
    called = FAMILY_FN.fullmatch(name)
    if called:
        return f"zext_owned_{called.group(1)}_t"
    return None


# ---------------------------------------------------------------------------
# The manual's sources
# ---------------------------------------------------------------------------


@dataclass
class Section:
    sid: str
    labels: dict
    pages: list
    origin: Path | None
    generate: bool = False


@dataclass
class Source:
    pid: str
    origin: Path
    shown: str
    en: str | None
    ko: str | None


@dataclass
class Manual:
    root: Path
    title: dict
    sections: list
    pages: dict
    headers: list
    capabilities: list
    catalogs: dict
    catalog_files: dict
    public: dict
    known: list
    pico: set
    assets: dict
    findings: list
    directory: Path

    @property
    def order(self) -> list[str]:
        return [pid for section in self.sections for pid in section.pages]


def shown_dir(root: Path, path: Path) -> str:
    try:
        return path.resolve().relative_to(root.resolve()).as_posix()
    except ValueError:
        return str(path)


def _labels(row: dict, where: str, findings: list[str]) -> dict:
    labels = {lang: row.get(lang) for lang in LANGS}
    for lang, label in labels.items():
        if not isinstance(label, str) or not label.strip():
            findings.append(f"{where}: no {lang} label")
            labels[lang] = labels.get("en") or "?"
    return labels


def load_sections(root: Path, directory: Path, extras: list[Path]) -> tuple[dict, list[Section], list[str]]:
    core = directory
    shown = f"{shown_dir(root, core)}/manual.toml"
    data, findings = read_toml(core / "manual.toml", shown)
    if data is None:
        return {"en": "?", "ko": "?"}, [], findings
    if data.get("schema") != SCHEMA:
        findings.append(f"{shown}: schema is not {SCHEMA!r}")
    title = data.get("title")
    title = _labels(title if isinstance(title, dict) else {}, f"{shown}: [title]", findings)
    sections: list[Section] = []
    seen: set[str] = set()
    for row in data.get("section", []):
        sid = row.get("id")
        where = f"{shown}: section {sid!r}"
        if not isinstance(sid, str) or not PAGE_ID.fullmatch(sid) or sid in seen:
            findings.append(f"{where}: an id that is no id or is taken twice")
            continue
        seen.add(sid)
        unknown = set(row) - {"id", "en", "ko", "pages", "generate"}
        if unknown:
            findings.append(f"{where}: keys it does not know: {', '.join(sorted(unknown))}")
        labels = _labels(row, where, findings)
        if row.get("generate") is not None:
            if row.get("generate") != "reference" or "pages" in row:
                findings.append(f"{where}: generate is \"reference\", with no pages")
            sections.append(Section(sid, labels, [], None, generate=True))
            continue
        pages = row.get("pages")
        if not isinstance(pages, list) or not pages:
            findings.append(f"{where}: no pages")
            pages = []
        sections.append(Section(sid, labels, list(pages), core))
    slots: list[tuple[str, str]] = []
    for row in data.get("slot", []):
        sid, after = row.get("id"), row.get("after")
        if not isinstance(sid, str) or not PAGE_ID.fullmatch(sid) or sid in dict(slots):
            findings.append(f"{shown}: slot {sid!r}: an id that is no id or is taken twice")
            continue
        if after not in seen:
            findings.append(f"{shown}: slot {sid!r}: after {after!r}, which is no section")
            continue
        slots.append((sid, after))
    placed: dict[str, list[tuple[int, Section, str]]] = {sid: [] for sid, _ in slots}
    for directory in extras:
        where_file = f"{directory}/manual.toml"
        extra, more = read_toml(directory / "manual.toml", where_file)
        findings += more
        if extra is None:
            continue
        if extra.get("schema") != SCHEMA:
            findings.append(f"{where_file}: schema is not {SCHEMA!r}")
        for key in ("title", "slot"):
            if key in extra:
                findings.append(f"{where_file}: [{key}] is the core manual's alone")
        for row in extra.get("section", []):
            sid = row.get("id")
            where = f"{where_file}: section {sid!r}"
            if not isinstance(sid, str) or not PAGE_ID.fullmatch(sid) or sid in seen:
                findings.append(f"{where}: an id that is no id or is taken twice")
                continue
            seen.add(sid)
            unknown = set(row) - {"id", "en", "ko", "pages", "slot", "order"}
            if unknown:
                findings.append(f"{where}: keys it does not know: {', '.join(sorted(unknown))}")
            slot, order = row.get("slot"), row.get("order")
            if slot not in placed:
                findings.append(f"{where}: slot {slot!r}, which the core manual does not declare")
                continue
            if not isinstance(order, int) or isinstance(order, bool):
                findings.append(f"{where}: no whole-number order")
                continue
            taken = [s.sid for o, s, _ in placed[slot] if o == order]
            if taken:
                findings.append(f"{where}: order {order} of slot {slot!r} is section {taken[0]!r}'s too")
                continue
            pages = row.get("pages")
            if not isinstance(pages, list) or not pages:
                findings.append(f"{where}: no pages")
                pages = []
            placed[slot].append((order, Section(sid, _labels(row, where, findings), list(pages), directory),
                                 where_file))
    ordered: list[Section] = []
    for section in sections:
        ordered.append(section)
        for slot, after in slots:
            if after == section.sid:
                ordered += [s for _, s, _ in sorted(placed[slot], key=lambda item: item[0])]
    return title, ordered, findings


def pico_headers(root: Path) -> list[Path]:
    """zenoh-pico's headers, the config template among them; none is a Refusal."""
    include = root / PICO_INCLUDE
    files = sorted(list(include.rglob("*.h")) + list(include.rglob("*.h.in"))) if include.is_dir() else []
    if not files:
        raise Refusal(f"{PICO_INCLUDE.as_posix()} holds no header: zenoh-pico's names cannot be read "
                      "(git submodule update --init vendor/zenoh-pico)")
    return files


C_NAME = r"[A-Za-z_][A-Za-z0-9_]*"
PASTED = re.compile(r"\w+(?:\s*##\s*\w+)+")


def call_arguments(code: str, opened: int) -> tuple[list[str], int] | None:
    """The arguments of the call whose '(' is at `opened`, and where the text after it starts; None
    for one that is not closed."""
    out, depth, start = [], 0, opened + 1
    for at in range(opened, len(code)):
        if code[at] == "(":
            depth += 1
        elif code[at] == ")":
            depth -= 1
            if depth == 0:
                return out + [code[start:at].strip()], at + 1
        elif code[at] == "," and depth == 1:
            out.append(code[start:at].strip())
            start = at + 1
    return None


def made_names(texts: list[str]) -> set[str]:
    """The names the calls in `texts`, C headers with no comments, make by pasting ('##'): zenoh-pico
    declares the functions and types of its owned types so, and none of them is written out. A macro
    the headers define more than once, an arm of the configuration each, is read in every one."""
    macros: dict[str, list[tuple[list[str], str]]] = {}
    code = []
    for text in texts:
        lines = re.sub(r"\\\r?\n", " ", text).split("\n")
        for line in lines:
            given = re.match(rf"\s*#\s*define\s+({C_NAME})\(([^)]*)\)(.*)", line)
            if given:
                one = ([p.strip() for p in given[2].split(",")], given[3])
                if one not in macros.setdefault(given[1], []):
                    macros[given[1]].append(one)
        code.append("\n".join(line for line in lines if not line.lstrip().startswith("#")))
    # The macros that paste, or reach one that does: the others make no name.
    pasting = {name for name, given in macros.items() if any("##" in body for _, body in given)}
    grown = True
    while grown:
        more = {name for name, given in macros.items() if name not in pasting
                and any(pasting & set(re.findall(C_NAME, body)) for _, body in given)}
        pasting |= more
        grown = bool(more)
    names: set[str] = set()

    def read(text: str, inside: frozenset[str]) -> None:
        for call in re.finditer(rf"({C_NAME})\s*\(", text):
            if call[1] not in pasting or call[1] in inside:
                continue
            given = call_arguments(text, call.end() - 1)
            for params, body in macros[call[1]] if given else []:
                if len(params) != len(given[0]):
                    continue
                stated = dict(zip(params, given[0]))
                made = re.sub(r"\w+", lambda word: stated.get(word[0], word[0]), body)
                made = re.sub(r"\s*##\s*", "", made)
                names.update(re.findall(C_NAME, made))
                read(made, inside | {call[1]})

    for text in code:
        read(text, frozenset())
    return names


def pico_names(root: Path) -> set[str]:
    """The names zenoh-pico's headers hold: those written in them, a part of a pasted one being none,
    and those their macros make (made_names)."""
    texts = [strip_c_comments(path.read_text(encoding="utf-8", errors="replace"))
             for path in pico_headers(root)]
    names = made_names(texts)
    for text in texts:
        names.update(re.findall(C_NAME, PASTED.sub(" ", text)))
    return names


def read_catalog(path: Path, shown: str) -> tuple[dict, list[str]]:
    data, findings = read_toml(path, shown)
    if data is None:
        return {}, findings
    entries: dict[str, dict] = {}
    for row in data.get("entry", []):
        uid = row.get("id")
        unknown = set(row) - {"id", "source", "title", "text"}
        if not isinstance(uid, str) or not uid:
            findings.append(f"{shown}: an entry with no id")
            continue
        if unknown:
            findings.append(f"{shown}: entry {uid!r}: keys it does not know: {', '.join(sorted(unknown))}")
        if not isinstance(row.get("source"), str) or not re.fullmatch(r"[0-9a-f]{16}", row["source"]):
            findings.append(f"{shown}: entry {uid!r}: source is not 16 hex digits")
        if not isinstance(row.get("text", ""), str) or not isinstance(row.get("title", ""), str):
            findings.append(f"{shown}: entry {uid!r}: title and text are strings")
        if uid in entries:
            findings.append(f"{shown}: entry {uid!r} is there twice")
        entries[uid] = row
    return entries, findings


def reference_facts(root: Path) -> tuple[list[Header], dict | None, list[str]]:
    """The facts of the reference, made from the package headers and the register alone: the headers
    read into their units, the register with its corrections applied (None when it does not read),
    and what does not read."""
    findings: list[str] = []
    headers: list[Header] = []
    for shown, path, page in header_paths(root):
        if not path.is_file():
            findings.append(f"{INCLUDE.as_posix()}/{shown}: missing")
            continue
        try:
            # Line ends as a text read is given them, as the header was read before it was staged. The
            # facts are of the library in either threading arm, so each unit holds the lines of both,
            # each block after a line that says whose it is.
            text = capi_headers.numbered_text(path, root).replace("\r\n", "\n")
            both_arms, lines = capi_headers.arm_text(text, capi_headers.BOTH, f"{INCLUDE.as_posix()}/{shown}")
        except capi_headers.Unshippable as err:
            findings.append(str(err))
            continue
        units, more = parse_header(both_arms, shown, page, lines)
        findings += [f"{INCLUDE.as_posix()}/{f}" for f in more]
        headers.append(Header(shown, path, page, units, text))
    try:
        register = abi_register.corrected_register(root)
    except abi_register.Refusal as err:
        findings.append(str(err))
        register = None
    return headers, register, findings


def load(root: Path, directory: Path, extras: list[Path] | tuple = ()) -> Manual:
    """Everything the manual in `directory` (its manual.toml, en/, ko/, ko/reference/ and assets) is
    made of, with the reference facts. A source missing or malformed is a finding (and the manual
    does not hold); zenoh-pico's headers missing is a Refusal."""
    directory = Path(directory)
    extras = [Path(e) for e in extras]
    title, sections, findings = load_sections(root, directory, extras)
    pico = pico_names(root)
    headers, register, more = reference_facts(root)
    findings += more
    public: dict[str, str] = {}
    known: set[str] = set()
    for header in headers:
        for unit in header.units:
            for name in unit.names:
                public.setdefault(name, header.page)
        code = strip_c_comments(header.text)
        known.update(n for n in re.findall(r"\b(?:zext|ZEXT)_[A-Za-z0-9_]*", code) if is_public(n))
    known.update(public)
    for path in sorted((root / EXAMPLES).glob("*.[ch]")) if (root / EXAMPLES).is_dir() else []:
        known.update(re.findall(r"\b(?:zext|ZEXT)_[A-Za-z0-9_]*", path.read_text(encoding="utf-8")))
    capabilities: list[dict] = [] if register is None else register["rows"]
    pages: dict[str, Source] = {}
    for section in sections:
        if section.generate:
            section.pages = [h.page for h in headers] + list(GENERATED)
            continue
        origin = section.origin
        for pid in section.pages:
            where = shown_dir(root, origin)
            if not isinstance(pid, str) or not PAGE_ID.fullmatch(pid):
                findings.append(f"{where}/manual.toml: page {pid!r} is no page id")
                continue
            if pid.startswith(REF_PREFIX) or pid in GENERATED:
                findings.append(f"{where}/manual.toml: page {pid!r} takes an id of a generated page")
                continue
            if pid in pages:
                findings.append(f"{where}/manual.toml: page {pid!r} is listed twice")
                continue
            en, ko = origin / "en" / f"{pid}.md", origin / "ko" / f"{pid}.md"
            if not en.is_file():
                findings.append(f"{where}/en/{pid}.md: listed in manual.toml and missing")
            pages[pid] = Source(pid, origin, where, en.read_text(encoding="utf-8") if en.is_file() else None,
                                ko.read_text(encoding="utf-8") if ko.is_file() else None)
    for book in [directory] + extras:
        where = shown_dir(root, book)
        for path in sorted((book / "en").glob("*.md")) if (book / "en").is_dir() else []:
            if path.stem not in pages or pages[path.stem].origin != book:
                findings.append(f"{where}/en/{path.name}: a page manual.toml does not list")
    catalogs: dict[str, dict] = {}
    catalog_files: dict[str, str] = {}
    reference = directory / "ko" / "reference"
    for page in [h.page for h in headers]:
        name = page[len(REF_PREFIX):]
        path = reference / f"{name}.toml"
        shown = f"{shown_dir(root, directory)}/ko/reference/{name}.toml"
        catalog_files[page] = shown
        if path.is_file():
            catalogs[page], more = read_catalog(path, shown)
            findings += more
        else:
            catalogs[page] = {}
    assets: dict[str, str] = {}
    for asset in ASSETS:
        path = directory / asset
        if path.is_file():
            assets[asset] = path.read_text(encoding="utf-8")
        else:
            findings.append(f"{shown_dir(root, directory)}/{asset}: missing")
            assets[asset] = ""
    return Manual(root, title, sections, pages, headers, capabilities, catalogs, catalog_files,
                  public, sorted(known), pico, assets, findings, directory)


# ---------------------------------------------------------------------------
# Markdown
# ---------------------------------------------------------------------------


def arm_select(text: str, arm: str | None, shown: str) -> tuple[str, list[str]]:
    """The text of one threading arm ('multi', 'single'), or of both (None), with the markers and
    the other arm's passages blanked so line numbers hold."""
    lines = text.split("\n")
    out: list[str] = []
    findings: list[str] = []
    inside: str | None = None
    for number, line in enumerate(lines, 1):
        stripped = line.strip()
        mark = ARM_MARK.match(stripped)
        if stripped.startswith("<!-- arm:") and not mark:
            findings.append(f"{shown}:{number}: an arm marker that names no threading arm")
            out.append("")
            continue
        if mark:
            word = mark.group(1)
            if word == "end":
                if inside is None:
                    findings.append(f"{shown}:{number}: an arm passage closed without its other marker")
                inside = None
            else:
                if inside is not None:
                    findings.append(f"{shown}:{number}: an arm passage opened inside another")
                inside = word
            out.append("")
            continue
        keep = inside is None or arm is None or ARMS[arm] == inside
        out.append(line if keep else "")
    if inside is not None:
        findings.append(f"{shown}: an arm passage opened without its other marker")
    return "\n".join(out), findings


def without_comments(text: str) -> str:
    return HTML_COMMENT.sub(lambda m: "\n" * m.group().count("\n"), text)


def page_names(text: str) -> list[tuple[int, str, str]]:
    out = []
    for number, line in enumerate(without_comments(text).split("\n"), 1):
        for match in re.finditer(r"(?<![A-Za-z0-9_./\\-])((?:zext|ZEXT|zp|z|Z)_[A-Za-z0-9_]*)(\*?)"
                                 r"(?![A-Za-z0-9_*]|\.[A-Za-z])", line):
            if len(match.group(1)) > 2 or match.group(2):
                out.append((number, match.group(1), match.group(2)))
    return out


def name_findings(shown: str, text: str, manual: Manual) -> list[str]:
    out = []
    for number, name, star in page_names(text):
        ours = name.startswith(("zext_", "ZEXT_"))
        if star:
            ok = any(n.startswith(name) for n in (manual.known if ours else manual.pico))
        else:
            ok = name in (manual.known if ours else manual.pico) or (not ours and name in manual.known)
        if not ok:
            where = "the library's headers and examples" if ours else "zenoh-pico's headers"
            what = f"{name}{star}"
            out.append(f"{shown}:{number}: names {what}, which {where} do not declare"
                       + (" (a prefix of nothing)" if star else ""))
    return out


def plain_text(text: str) -> str:
    text = re.sub(r"\[([^\]]+)\]\([^)\s]+\)", r"\1", text)
    return re.sub(r"[\x60*]|\\(?=[\\\x60*_\[\]{}()#+.!|-])", "", text).strip()


def split_cells(row: str) -> list[str]:
    cells, cell, code, i = [], "", False, 0
    while i < len(row):
        c = row[i]
        if c == "\\" and i + 1 < len(row) and row[i + 1] == "|":
            cell += "|"
            i += 2
            continue
        if c == "\x60":
            code = not code
        if c == "|" and not code:
            cells.append(cell)
            cell = ""
        else:
            cell += c
        i += 1
    cells.append(cell)
    if cells and not cells[0].strip():
        cells = cells[1:]
    if cells and not cells[-1].strip():
        cells = cells[:-1]
    return [c.strip() for c in cells]


def indent_of(line: str) -> int:
    return len(line) - len(line.lstrip(" "))


@dataclass
class Rendered:
    title: str
    summary: str
    body: str
    headings: list
    links: list
    findings: list
    shown: str = ""


class Markdown:
    """The Markdown the pages are written in, rendered for one page of one language. 'ids' gives
    the headings their ids by position (a translation takes the ids of its English)."""

    def __init__(self, lang: str, page: str, shown: str, public: dict, img: Path | None,
                 ids: list | None = None):
        self.lang, self.page, self.shown, self.public, self.img, self.ids = lang, page, shown, public, img, ids
        self.headings: list[tuple[int, str, str]] = []
        self.links: list[tuple[int, str, str | None]] = []
        self.findings: list[str] = []
        self.used: set[str] = set()

    def find(self, line: int, what: str) -> None:
        self.findings.append(f"{self.shown}:{line}: {what}")

    def render(self, text: str) -> Rendered:
        lines = text.split("\n")
        i = 0
        while i < len(lines) and not lines[i].strip():
            i += 1
        title = self.page
        if i < len(lines) and lines[i].startswith("# "):
            title = plain_text(lines[i][2:])
            i += 1
        else:
            self.find(i + 1, "a page starts with its '# ' title")
        while i < len(lines) and not lines[i].strip():
            i += 1
        lead: list[str] = []
        start = i
        while i < len(lines) and lines[i].strip() and self.plain(lines[i]):
            lead.append(lines[i].strip())
            i += 1
        summary = self.inline(" ".join(lead), start + 1) if lead else ""
        body = self.blocks(lines[i:], i, True)
        if self.ids is not None and len(self.headings) != len(self.ids):
            self.find(1, f"{len(self.headings)} headings where the English has {len(self.ids)}")
        return Rendered(title, summary, body, self.headings, self.links, self.findings)

    @staticmethod
    def plain(line: str) -> bool:
        s = line.strip()
        return not re.match(r"(#|\x60\x60\x60|>|\||!\[|:::)", s) and not LIST_ITEM.match(line)

    def heading_id(self, text: str, line: int) -> str:
        if self.ids is not None:
            k = len(self.headings)
            if k < len(self.ids):
                return self.ids[k]
        base = slug(plain_text(text))
        hid, n = base, 2
        while hid in self.used:
            hid, n = f"{base}-{n}", n + 1
        self.used.add(hid)
        return hid

    def blocks(self, lines: list[str], offset: int, top: bool) -> str:
        out: list[str] = []
        para: list[str] = []
        para_line = 0
        i, n = 0, len(lines)

        def flush() -> None:
            if para:
                out.append(f"<p>{self.inline(' '.join(para), para_line)}</p>")
                para.clear()

        while i < n:
            raw = lines[i]
            s = raw.strip()
            number = offset + i + 1
            if not s:
                flush()
                i += 1
                continue
            if s.startswith("\x60\x60\x60"):
                flush()
                depth = indent_of(raw)
                j, code = i + 1, []
                while j < n and not lines[j].strip().startswith("\x60\x60\x60"):
                    code.append(lines[j][depth:] if lines[j][:depth].strip() == "" else lines[j].lstrip())
                    j += 1
                if j >= n:
                    self.find(number, "a code block that does not end")
                out.append(self.code_block(code))
                i = j + 1
                continue
            heading = re.match(r"(#{1,6}) +(.*)$", s)
            if heading:
                flush()
                level = len(heading.group(1))
                if not top or level not in (2, 3):
                    self.find(number, f"a heading of level {level}: a page's headings are ## and ###")
                    level = 2 if level < 3 else 3
                text = heading.group(2).strip()
                hid = self.heading_id(text, number)
                self.headings.append((level, hid, plain_text(text)))
                out.append(f'<h{level} id="{self.lang}--{self.page}--{hid}">{self.inline(text, number)}'
                            f'<a class="anchor" href="#{self.page}/{hid}" aria-hidden="true">#</a></h{level}>')
                i += 1
                continue
            if s.startswith(">"):
                flush()
                callout = re.match(r">\s*([^\s:]+):\s*(.*)$", s)
                parts = [callout.group(2) if callout else s.lstrip("> ")]
                i += 1
                while i < n and lines[i].strip().startswith(">"):
                    parts.append(re.sub(r"^\s*> ?", "", lines[i]))
                    i += 1
                if not callout or callout.group(1) not in CALLOUTS:
                    self.find(number, "a quote that is no callout (Note:, Tip:, Caution:, Warning: "
                                      "or 참고:, 팁:, 주의:, 경고:)")
                    word, kind = "", "note"
                else:
                    word, kind = callout.group(1), CALLOUTS[callout.group(1)]
                inner = self.blocks(parts, number - 1, False)
                out.append(f'<aside class="callout {kind}"><div class="callout-title">{html.escape(word)}'
                           f'</div>{inner}</aside>')
                continue
            if s.startswith("|"):
                flush()
                rows = []
                while i < n and lines[i].strip().startswith("|"):
                    rows.append((offset + i + 1, lines[i].strip()))
                    i += 1
                out.append(self.table(rows))
                continue
            if s == "::: cards":
                flush()
                i += 1
                cards = []
                while i < n and lines[i].strip() != ":::":
                    card = re.match(r"-\s+\[([^\]]+)\]\(([^)\s]+)\)\s*(.*)$", lines[i].strip())
                    if card:
                        href = self.href(card.group(2), offset + i + 1)
                        cards.append(f'<a class="card" href="{html.escape(href)}"><strong>'
                                     f'{self.inline(card.group(1), offset + i + 1)}</strong><span>'
                                     f'{self.inline(card.group(3), offset + i + 1)}</span></a>')
                    elif lines[i].strip():
                        self.find(offset + i + 1, "a card is '- [title](page.md) words'")
                    i += 1
                if i >= n:
                    self.find(number, "a card group that does not end with ':::'")
                out.append(f'<div class="cards">{"".join(cards)}</div>')
                i += 1
                continue
            image = re.fullmatch(r"!\[([^\]]*)\]\(([^)\s]+)\)", s)
            if image:
                flush()
                out.append(self.image(image.group(1), image.group(2), number))
                i += 1
                continue
            item = LIST_ITEM.match(raw)
            if item and not item.group(1):
                flush()
                consumed, rendered = self.list_block(lines[i:], offset + i)
                out.append(rendered)
                i += consumed
                continue
            if not para:
                para_line = number
            para.append(s)
            i += 1
        flush()
        return "".join(out)

    def list_block(self, lines: list[str], offset: int) -> tuple[int, str]:
        ordered = LIST_ITEM.match(lines[0]).group(2)[0].isdigit()
        items: list[str] = []
        i, n = 0, len(lines)
        while i < n:
            item = LIST_ITEM.match(lines[i])
            if not item or item.group(1) or item.group(2)[0].isdigit() != ordered:
                break
            width = len(item.group(2)) + 1
            body, start = [item.group(3)], i
            i += 1
            while i < n:
                line = lines[i]
                if not line.strip():
                    k = i + 1
                    while k < n and not lines[k].strip():
                        k += 1
                    if k < n and indent_of(lines[k]) >= 2:
                        body += [""] * (k - i)
                        i = k
                        continue
                    break
                if indent_of(line) >= 2:
                    body.append(line[min(indent_of(line), width):])
                    i += 1
                    continue
                break
            inner = self.blocks(body, offset + start, False)
            if inner.startswith("<p>") and inner.count("<p>") == 1 and inner.endswith("</p>"):
                inner = inner[3:-4]
            items.append(f"<li>{inner}</li>")
        tag = "ol" if ordered else "ul"
        return i, f"<{tag}>{''.join(items)}</{tag}>"

    def table(self, rows: list[tuple[int, str]]) -> str:
        head = split_cells(rows[0][1])
        body = rows[1:]
        if body and TABLE_RULE.match(body[0][1]):
            body = body[1:]
        cells = "".join(f"<th>{self.inline(c, rows[0][0])}</th>" for c in head)
        out = [f"<thead><tr>{cells}</tr></thead><tbody>"]
        for number, row in body:
            values = split_cells(row)
            if len(values) != len(head):
                self.find(number, f"a row of {len(values)} cells under a head of {len(head)}")
            out.append("<tr>" + "".join(f"<td>{self.inline(c, number)}</td>" for c in values) + "</tr>")
        return f'<div class="table"><table>{"".join(out)}</tbody></table></div>'

    def code_block(self, code: list[str]) -> str:
        return ('<div class="code"><button class="copy" type="button"><span data-l="en">'
                f'{UI["en"]["copy"]}</span><span data-l="ko">{UI["ko"]["copy"]}</span></button>'
                f'<pre><code>{html.escape(chr(10).join(code))}</code></pre></div>')

    def image(self, alt: str, target: str, line: int) -> str:
        name = target[len("../img/"):] if target.startswith("../img/") else None
        kind = IMAGE_TYPES.get(Path(target).suffix.lower())
        if not name or "/" in name or kind is None:
            self.find(line, f"a picture is ../img/<name>.png, .jpg or .svg, not {target}")
            return ""
        path = self.img / name if self.img is not None else None
        if path is None or not path.is_file():
            self.find(line, f"the picture {target} is not there")
            return ""
        data = base64.b64encode(path.read_bytes()).decode("ascii")
        return f'<figure><img alt="{html.escape(alt)}" src="data:{kind};base64,{data}"></figure>'

    def href(self, target: str, line: int) -> str:
        if re.match(r"(https?://|mailto:)", target):
            return target
        page_link = re.fullmatch(r"([a-z0-9][a-z0-9-]*)\.md(?:#([A-Za-z0-9_-]+))?", target)
        if page_link:
            page, anchor = page_link.group(1), page_link.group(2)
        elif re.fullmatch(r"#[A-Za-z0-9_-]+", target):
            page, anchor = self.page, target[1:]
        else:
            self.find(line, f"a link to {target}, which is no page of the manual (page.md#heading)")
            return "#"
        self.links.append((line, page, anchor))
        return f"#{page}" + (f"/{anchor}" if anchor else "")

    def code(self, text: str, linkable: bool) -> str:
        escaped = html.escape(text)
        if linkable and text in self.public:
            return f'<a class="sym" href="#{self.public[text]}/{escaped}"><code>{escaped}</code></a>'
        return f"<code>{escaped}</code>"

    def inline(self, text: str, line: int) -> str:
        codes: list[str] = []

        def take(match: re.Match) -> str:
            codes.append(match.group(1))
            return f"\x00{len(codes) - 1}\x00"

        text = CODE_SPAN.sub(take, text)
        text = ESCAPED.sub(lambda m: f"\x01{ord(m.group(1))}\x01", text)
        text = html.escape(text, quote=False)

        def link(match: re.Match) -> str:
            href = self.href(html.unescape(match.group(2)), line)
            label = re.sub("\x00(\\d+)\x00", "\x02\\1\x02", match.group(1))
            return f'<a href="{html.escape(href)}">{label}</a>'

        text = re.sub(r"\[([^\]]+)\]\(([^)\s]+)\)", link, text)
        text = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", text)
        text = re.sub("\x00(\\d+)\x00", lambda m: self.code(codes[int(m.group(1))], True), text)
        text = re.sub("\x02(\\d+)\x02", lambda m: self.code(codes[int(m.group(1))], False), text)
        return re.sub("\x01(\\d+)\x01", lambda m: html.escape(chr(int(m.group(1)))), text)


# ---------------------------------------------------------------------------
# The judgements
# ---------------------------------------------------------------------------


def render_hand(manual: Manual, src: Source, lang: str, arm: str | None, ids: list | None = None,
                out_lang: str | None = None) -> Rendered:
    """A hand-written page in 'lang' (its English or its Korean) for 'arm', its ids those of
    'out_lang' (the language the article is shown in)."""
    text = src.en if lang == "en" else src.ko
    shown = f"{src.shown}/{lang}/{src.pid}.md"
    selected, arm_findings = arm_select(text or "", arm, shown)
    md = Markdown(out_lang or lang, src.pid, shown, manual.public, src.origin / "img", ids)
    rendered = md.render(without_comments(selected))
    rendered.findings = arm_findings + rendered.findings
    rendered.shown = shown
    return rendered


def section_anchor(uid: str) -> str:
    return "s-" + uid.split(":", 1)[1].replace("@", "-")


def reference_anchors(manual: Manual) -> dict[str, set]:
    out: dict[str, set] = {}
    for header in manual.headers:
        names: set[str] = set()
        for unit in header.units:
            names.update(unit.names)
            if unit.kind == "section":
                names.add(section_anchor(unit.uid))
        out[header.page] = names
    out["capabilities"] = {f"cap-{row.get('name')}" for row in manual.capabilities}
    return out


def link_findings(rendered: Rendered, manual: Manual, heading_ids: dict, anchors: dict) -> list[str]:
    out = []
    pages = set(manual.order)
    where = rendered.shown
    for line, page, anchor in rendered.links:
        if page not in pages:
            out.append(f"{where}:{line}: a link to page {page}, which the manual does not have")
        elif anchor and anchor not in heading_ids.get(page, anchors.get(page, set())):
            out.append(f"{where}:{line}: a link to {page}#{anchor}, a heading or name that page does not have")
    return out


def english(manual: Manual, arm: str) -> dict[str, Rendered]:
    out = {}
    for pid, src in manual.pages.items():
        if src.en is not None:
            out[pid] = render_hand(manual, src, "en", arm)
    return out


def unique(items: list[str]) -> list[str]:
    seen: set[str] = set()
    return [x for x in items if not (x in seen or seen.add(x))]


def english_findings(manual: Manual) -> list[str]:
    """What '--check' reports: the English and the interface it names."""
    out = list(manual.findings)
    out += documentation_findings(manual.headers, INCLUDE.as_posix())
    anchors = reference_anchors(manual)
    for arm in ARMS:
        rendered = english(manual, arm)
        ids = {pid: {h[1] for h in r.headings} for pid, r in rendered.items()}
        for r in rendered.values():
            out += r.findings
            out += link_findings(r, manual, ids, anchors)
    for pid, src in manual.pages.items():
        if src.en is not None:
            out += name_findings(f"{src.shown}/en/{pid}.md", src.en, manual)
    return unique(out)


def korean(manual: Manual, src: Source, arm: str, en: Rendered, anchors: dict,
           en_ids: dict) -> tuple[Rendered | None, list[str]]:
    """The Korean of a page for 'arm' when it holds (present, made from the English as it is,
    with the English's headings, and links that reach), with what does not."""
    shown = f"{src.shown}/ko/{src.pid}.md"
    if src.ko is None:
        return None, [f"{shown}: no Korean page (translate {src.shown}/en/{src.pid}.md)"]
    findings = []
    mark = SOURCE_MARK.search(src.ko)
    now = sha256(src.en or "")
    if not mark:
        findings.append(f"{shown}: states no <!-- source-sha256: ... --> of the English it translates")
    elif mark.group(1) != now:
        findings.append(f"{shown}: translates the English of {mark.group(1)[:12]}; the English is now "
                        f"{now[:12]} (--source-hash {src.pid})")
    rendered = render_hand(manual, src, "ko", arm, [h[1] for h in en.headings])
    findings += rendered.findings
    if [h[0] for h in rendered.headings] != [h[0] for h in en.headings]:
        findings.append(f"{shown}: its headings are not the English's, level for level")
    findings += link_findings(rendered, manual, en_ids, anchors)
    return (None if findings else rendered), findings


def has_prose(unit: Unit) -> bool:
    return bool(unit.doc.strip() or (unit.kind == "section" and unit.title.strip()))


def catalog_findings(manual: Manual, page: str, units: list[Unit], shown_of: str) -> list[str]:
    out = []
    catalog = manual.catalogs.get(page, {})
    where = manual.catalog_files[page]
    wanted = {}
    for unit in units:
        if not has_prose(unit):
            continue
        wanted[unit.uid] = unit
        entry = catalog.get(unit.uid)
        at = f" ({shown_of}:{unit.line})" if unit.line else ""
        if entry is None:
            out.append(f"{where}: {unit.uid} has no translation{at}")
        elif entry.get("source") != unit.source:
            out.append(f"{where}: {unit.uid} translates the English of {entry.get('source')}; the English is "
                       f"now {unit.source}{at}")
        elif unit.kind == "section" and not entry.get("title"):
            out.append(f"{where}: {unit.uid} gives no title for the section")
    for uid in catalog:
        if uid not in wanted:
            out.append(f"{where}: {uid} translates nothing the English has")
    return out


def translation_findings(manual: Manual) -> list[str]:
    """What '--check-translations' reports: the Korean that is missing, stale or broken."""
    out: list[str] = []
    anchors = reference_anchors(manual)
    for arm in ARMS:
        rendered = english(manual, arm)
        ids = {pid: {h[1] for h in r.headings} for pid, r in rendered.items()}
        for pid, src in manual.pages.items():
            if pid in rendered:
                out += korean(manual, src, arm, rendered[pid], anchors, ids)[1]
    for pid, src in manual.pages.items():
        if src.ko is not None:
            out += name_findings(f"{src.shown}/ko/{pid}.md", src.ko, manual)
    for directory in {src.origin for src in manual.pages.values()}:
        ko = directory / "ko"
        for path in sorted(ko.glob("*.md")) if ko.is_dir() else []:
            if path.stem not in manual.pages or manual.pages[path.stem].origin != directory:
                out.append(f"{shown_dir(manual.root, directory)}/ko/{path.name}: translates no page")
    for header in manual.headers:
        out += catalog_findings(manual, header.page, header.units, f"{INCLUDE.as_posix()}/{header.shown}")
    reference = manual.directory / "ko" / "reference"
    known_files = set(manual.catalog_files.values())
    for path in sorted(reference.glob("*.toml")) if reference.is_dir() else []:
        shown = f"{shown_dir(manual.root, manual.directory)}/ko/reference/{path.name}"
        if shown not in known_files:
            out.append(f"{shown}: translates no page")
    return unique(out)


# ---------------------------------------------------------------------------
# The HTML
# ---------------------------------------------------------------------------


def autolink(escaped: str, public: dict, own: tuple = ()) -> str:
    def one(match: re.Match) -> str:
        name = match.group(0)
        if name in public and name not in own:
            return f'<a class="sym" href="#{public[name]}/{name}">{name}</a>'
        return name
    return re.sub(r"\b(?:zext|ZEXT)_[A-Za-z0-9_]+\b", one, escaped)


def prose(text: str, public: dict) -> str:
    out = []
    for para in re.split(r"\n\s*\n", text.strip("\n")):
        lines = para.split("\n")
        if not para.strip():
            continue
        if any(line.startswith(" ") for line in lines):
            out.append(f'<pre class="doc">{autolink(html.escape(para), public)}</pre>')
        else:
            joined = " ".join(line.strip() for line in lines)
            out.append(f"<p>{autolink(html.escape(joined), public)}</p>")
    return "".join(out)


def reference_text(manual: Manual, page: str, unit: Unit, lang: str) -> tuple[str, str, bool]:
    if lang == "en":
        return unit.title, unit.doc, False
    entry = manual.catalogs.get(page, {}).get(unit.uid)
    if entry and entry.get("source") == unit.source and (unit.kind != "section" or entry.get("title")):
        return str(entry.get("title", "")), str(entry.get("text", "")).strip("\n"), False
    return unit.title, unit.doc, has_prose(unit)


def badges(manual: Manual, guard: list[str], lang: str) -> str:
    names = {str(row.get("name")) for row in manual.capabilities}
    out = []
    for macro in guard:
        if macro.startswith("ZEXT_FEATURE_"):
            cap = macro[len("ZEXT_FEATURE_"):].lower().replace("_", "-")
            if cap in names:
                out.append(f'<a class="badge" href="#capabilities/cap-{cap}">{UI[lang]["capability"]}: '
                           f"{html.escape(cap)}</a>")
                continue
            out.append(f'<span class="badge">{html.escape(macro)}</span>')
        else:
            out.append(f'<span class="badge">{UI[lang]["switch"]}: {html.escape(macro)}</span>')
    return f'<div class="badges">{"".join(out)}</div>' if out else ""


# How a page or an entry shown as its English instead of its Korean opens its mark (`pending_mark`):
# what a reader of a built manual counts (`pending_marks`). Every other `<` of a page is its
# markup or escaped text, so nothing else of the manual writes it.
PENDING_OPEN = '<span class="pending">'


def pending_mark(lang: str) -> str:
    return f'{PENDING_OPEN}{UI[lang]["pending"]}</span>'


def pending_marks(site: str) -> int:
    """How many pages and entries of a built manual `site` are shown as their English, their
    translation pending."""
    return site.count(PENDING_OPEN)


def heading(level: int, lang: str, page: str, aid: str, inner: str) -> str:
    return (f'<h{level} id="{lang}--{page}--{aid}">{inner}<a class="anchor" href="#{page}/{aid}" '
            f'aria-hidden="true">#</a></h{level}>')


def render_reference(manual: Manual, header: Header, lang: str) -> tuple[str, list]:
    parts, heads, placed = [], [], set()
    for unit in header.units:
        title, doc, pending = reference_text(manual, header.page, unit, lang)
        mark = pending_mark(lang) if pending else ""
        if unit.kind in ("intro", "note"):
            parts.append(f'<div class="prose {unit.kind}">{mark}{prose(doc, manual.public)}</div>')
            continue
        if unit.kind == "section":
            aid = section_anchor(unit.uid)
            heads.append((2, aid, title or aid))
            parts.append(heading(2, lang, header.page, aid, html.escape(title or aid) + mark))
            if doc:
                parts.append(f'<div class="prose">{prose(doc, manual.public)}</div>')
            continue
        names = unique(unit.names)
        fresh = [n for n in names if n not in placed]
        placed.update(fresh)
        ids = "".join(f'<span class="name-anchor" id="{lang}--{header.page}--{n}"></span>' for n in fresh)
        guard: list[str] = []
        for decl in unit.decls:
            guard += [g for g in decl.guard if g not in guard]
        label = ", ".join(f"<code>{html.escape(n)}</code>" for n in names)
        if doc:
            body = mark + prose(doc, manual.public)
        else:
            body = "".join(see_also(manual, n, lang) for n in names)
        code = "\n".join(textwrap.dedent(d.code).strip("\n") for d in unit.decls)
        parts.append(f'<div class="decl">{ids}<div class="decl-names">{label}</div>{badges(manual, guard, lang)}'
                     f'<div class="prose">{body}</div><pre class="decl-code"><code>'
                     f"{autolink(html.escape(code), manual.public, tuple(names))}</code></pre></div>")
    return "".join(parts), heads


def see_also(manual: Manual, name: str, lang: str) -> str:
    """The line an undocumented name of a family or a door's pointer type shows in place of its
    comment, naming the declaration whose comment it takes."""
    door = pointer_door(name)
    if door and door in manual.public:
        label, target = UI[lang]["pointer"], door
    else:
        target = family_owner(name)
        label = UI[lang]["family"]
        if not target:
            return ""
    page = manual.public.get(target)
    link = (f'<a class="sym" href="#{page}/{target}"><code>{target}</code></a>' if page
            else f"<code>{target}</code>")
    return f'<p class="family"><code>{name}</code>: {label} {link}</p>'


def render_capabilities(manual: Manual, lang: str) -> str:
    guarded: dict[str, list[str]] = {}
    for header in manual.headers:
        for unit in header.units:
            for decl in unit.decls:
                for macro in decl.guard:
                    guarded.setdefault(macro, [])
                    guarded[macro] += [n for n in decl.names if n not in guarded[macro]]
    ui = UI[lang]
    rows = []
    for row in sorted(manual.capabilities, key=lambda r: (r.get("id") or 0)):
        name = str(row.get("name"))
        macro = "ZEXT_CAP_" + name.upper().replace("-", "_")
        macro_html = (f'<a class="sym" href="#{manual.public[macro]}/{macro}"><code>{macro}</code></a>'
                      if macro in manual.public else f"<code>{macro}</code>")
        decls = guarded.get("ZEXT_FEATURE_" + name.upper().replace("-", "_"), [])
        listed = ", ".join(f'<a class="sym" href="#{manual.public[n]}/{n}"><code>{n}</code></a>'
                           for n in decls if n in manual.public)
        retired = f' <span class="badge">{ui["retired"]} {row["retired"]}</span>' if row.get("retired") else ""
        rows.append(f'<tr id="{lang}--capabilities--cap-{html.escape(name)}"><td>{row.get("id")}</td>'
                    f"<td><code>{html.escape(name)}</code>{retired}</td><td>{macro_html}</td><td>{listed}</td></tr>")
    return (f'<div class="table"><table><thead><tr><th>{ui["id"]}</th><th>{ui["name"]}</th><th>{ui["macro"]}</th>'
            f'<th>{ui["decls"]}</th></tr></thead><tbody>{"".join(rows)}</tbody></table></div>')


def toc(lang: str, page: str, heads: list) -> str:
    if not heads:
        return ""
    links = "".join(f'<a class="l{level}" href="#{page}/{aid}">{html.escape(text)}</a>' for level, aid, text in heads)
    return f'<nav class="toc"><div class="toc-title">{UI[lang]["on_this_page"]}</div>{links}</nav>'


def both(labels: dict) -> str:
    return "".join(f'<span data-l="{lang}">{html.escape(labels[lang])}</span>' for lang in LANGS)


HEAD_SCRIPT = (
    "(function(){var d=document.documentElement,s=null;try{s=window.localStorage}catch(e){}"
    "var l=s&&s.getItem('manual-lang');l=l==='ko'?'ko':'en';d.setAttribute('data-lang',l);d.lang=l;"
    "var t=s&&s.getItem('manual-theme');if(t!=='dark'&&t!=='light'){t=window.matchMedia&&"
    "window.matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light'}"
    "d.setAttribute('data-theme',t)})();"
)
ICON_MENU = ('<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><path d="M3 6h18M3 12h18M3 18h18" '
             'stroke="currentColor" stroke-width="2" fill="none"/></svg>')
ICON_THEME = ('<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><circle cx="12" cy="12" r="8" '
              'stroke="currentColor" stroke-width="2" fill="none"/><path d="M12 4a8 8 0 0 1 0 16z" '
              'fill="currentColor"/></svg>')


def render_site(manual: Manual, arm: str) -> str:
    order = manual.order
    anchors = reference_anchors(manual)
    en = english(manual, arm)
    en_ids = {pid: {h[1] for h in r.headings} for pid, r in en.items()}
    ko = {pid: korean(manual, src, arm, en[pid], anchors, en_ids)[0] for pid, src in manual.pages.items()}
    headers = {h.page: h for h in manual.headers}
    titles: dict[str, dict[str, str]] = {"en": {}, "ko": {}}
    for pid in order:
        for lang in LANGS:
            if pid in manual.pages:
                chosen = ko[pid] if lang == "ko" and ko[pid] is not None else en[pid]
                titles[lang][pid] = chosen.title
            elif pid in headers:
                titles[lang][pid] = headers[pid].shown
            else:
                titles[lang][pid] = UI[lang][pid]
    articles = []
    for lang in LANGS:
        ui = UI[lang]
        for k, pid in enumerate(order):
            banner, summary = "", ""
            if pid in manual.pages:
                src = manual.pages[pid]
                if lang == "ko" and ko[pid] is not None:
                    rendered = ko[pid]
                else:
                    rendered = en[pid] if lang == "en" else render_hand(manual, src, "en", arm, out_lang="ko")
                    if lang == "ko":
                        banner = f'<div class="pending-page">{pending_mark(lang)} {ui["pending_page"]}</div>'
                body, heads, summary = rendered.body, rendered.headings, rendered.summary
            elif pid in headers:
                body, heads = render_reference(manual, headers[pid], lang)
                summary = ui["ref_lead"]
            else:
                body, heads, summary = render_capabilities(manual, lang), [], ui["cap_lead"]
            pager = []
            if k > 0:
                pager.append(f'<a class="prev" href="#{order[k - 1]}"><span>{ui["prev"]}</span>'
                             f"<strong>{html.escape(titles[lang][order[k - 1]])}</strong></a>")
            if k + 1 < len(order):
                pager.append(f'<a class="next" href="#{order[k + 1]}"><span>{ui["next"]}</span>'
                             f"<strong>{html.escape(titles[lang][order[k + 1]])}</strong></a>")
            lead = f'<p class="lead">{summary}</p>' if summary else ""
            articles.append(
                f'<article class="page" data-page="{pid}" data-l="{lang}" hidden><div class="page-main">'
                f"{banner}<h1>{html.escape(titles[lang][pid])}</h1>{lead}{body}"
                f'<nav class="pager">{"".join(pager)}</nav></div>{toc(lang, pid, heads)}</article>')
    nav = []
    for section in manual.sections:
        items = "".join(f'<li><a href="#{pid}" data-page="{pid}">'
                        + both({lang: titles[lang][pid] for lang in LANGS}) + "</a></li>"
                        for pid in section.pages)
        nav.append(f'<div class="nav-section"><div class="nav-title">{both(section.labels)}</div><ul>{items}</ul></div>')
    data = {"first": order[0] if order else "",
            "titles": titles,
            "site": manual.title,
            "ui": {lang: {"no_results": UI[lang]["no_results"], "copied": UI[lang]["copied"],
                          "search": UI[lang]["search"]} for lang in LANGS}}
    data_json = json_text(data)
    return (
        "<!DOCTYPE html>\n"
        '<html lang="en" data-lang="en" data-theme="light"><head><meta charset="utf-8">'
        '<meta name="viewport" content="width=device-width, initial-scale=1">'
        '<meta name="color-scheme" content="light dark">'
        f"<title>{html.escape(manual.title['en'])}</title><script>{HEAD_SCRIPT}</script>"
        f"<style>{manual.assets['style.css']}</style></head><body>"
        f'<header class="bar"><button class="icon" id="menu" type="button" aria-label="{UI["en"]["contents"]}">'
        f'{ICON_MENU}</button><a class="brand" href="#{data["first"]}">{both(manual.title)}</a>'
        '<div class="search"><input id="search" type="search" autocomplete="off" spellcheck="false" '
        f'placeholder="{UI["en"]["search"]}"><div id="results" class="results" hidden></div></div>'
        f'<button class="lang" id="lang" type="button">{both({l: UI[l]["other_lang"] for l in LANGS})}</button>'
        f'<button class="icon" id="theme" type="button" aria-label="{UI["en"]["theme"]}">{ICON_THEME}</button>'
        f'</header><div class="layout"><nav class="side" id="side">{"".join(nav)}</nav>'
        f'<main id="main">{"".join(articles)}</main></div>'
        f'<script type="application/json" id="manual-data">{data_json}</script>'
        f"<script>{manual.assets['manual.js']}</script></body></html>\n"
    )


def json_text(value: object) -> str:
    return json.dumps(value, ensure_ascii=False, sort_keys=True).replace("</", "<\\/")


def write_atomically(path: Path, text: str) -> None:
    if path.is_dir():
        raise Refusal(f"{path} is a directory; --export writes one file")
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, temp = tempfile.mkstemp(prefix=".manual-", dir=str(path.parent))
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(text)
        os.replace(temp, path)
    except BaseException:
        if os.path.exists(temp):
            os.unlink(temp)
        raise


def skeleton(manual: Manual, page: str) -> str:
    """The catalog entries a page of the reference still needs, with the English to translate."""
    header = next((h for h in manual.headers if h.page == page), None)
    if header is None:
        raise Refusal(f"{page} is no page of the reference ({', '.join(h.page for h in manual.headers)})")
    units = header.units
    catalog = manual.catalogs.get(page, {})
    out = []
    for unit in units:
        entry = catalog.get(unit.uid)
        if not has_prose(unit) or (entry and entry.get("source") == unit.source):
            continue
        out.append("[[entry]]")
        out.append(f'id = "{unit.uid}"')
        out.append(f'source = "{unit.source}"')
        if unit.kind == "section":
            out.append(f"title = '''{unit.title}'''")
        out.append("text = '''")
        out.append(unit.doc)
        out.append("'''")
        out.append("")
    return "\n".join(out)


# ---------------------------------------------------------------------------
# The export of the reference facts
# ---------------------------------------------------------------------------


def workspace_version(root: Path) -> str | None:
    """The version of the workspace's crates ([workspace.package] of Cargo.toml), or None."""
    path = root / WORKSPACE_MANIFEST
    if not path.is_file():
        return None
    match = re.search(r'(?ms)^\[workspace\.package\]$.*?^version\s*=\s*"([^"]+)"', path.read_text(encoding="utf-8"))
    return match.group(1) if match else None


def unit_fact(unit: Unit) -> dict:
    return {"kind": unit.kind, "uid": unit.uid, "line": unit.line, "title": unit.title, "text": unit.doc,
            "hash": unit.source, "under_section": unit.under_section,
            "declarations": [{"names": list(d.names), "code": d.code, "line": d.line, "trailing": d.trailing,
                              "guard": list(d.guard)} for d in unit.decls]}


def error_facts(headers: list[Header]) -> list[dict]:
    """The codes the errors header names by a value of its own: each `#define NAME (VALUE)` there, with
    the unit whose text says what it is."""
    out = []
    for header in headers:
        if header.shown != ERRORS_HEADER:
            continue
        for unit in header.units:
            for decl in unit.decls:
                for name in decl.names:
                    found = re.search(rf"#\s*define\s+{re.escape(name)}\s+\(?\s*(-?\d+)\s*\)?", decl.code)
                    if found:
                        out.append({"name": name, "value": int(found.group(1)), "unit": unit.uid})
    return out


def config_facts(root: Path) -> dict:
    """The limits and policies a build and a run's configuration state, as the declaration states them."""
    data = read_decl_toml((root / "deploy" / "wz-config.toml").read_text(encoding="utf-8"))
    limit_keys = ("id", "kconfig", "kind", "default", "range", "scope")
    policy_keys = ("id", "kconfig", "kind", "choices", "default", "scope", "mutability")
    def fact(row: dict, keys: tuple[str, ...]) -> dict:
        text = str(row.get("help", "")).strip("\n")
        return {**{key: row[key] for key in keys if key in row}, "help": text, "hash": short_hash(text)}
    return {"limits": [fact(row, limit_keys) for row in data.get("limit", [])],
            "policies": [fact(row, policy_keys) for row in data.get("policy", [])]}


def export_document(root: Path) -> tuple[dict, list[str]]:
    """The reference facts a manual is made from, as data of the schema `EXPORT_SCHEMA`: the version of
    the library they are of, the units of every package header with the hash of each text, the codes
    of the errors header, the capabilities and the revisions of the register, the limits and policies
    of the declaration and the schema of a message catalog. Every text carries the hash a translation
    of it is keyed by (`short_hash`), so a translation kept elsewhere is judged against this export
    as the catalogs are (`catalog_findings`)."""
    headers, register, findings = reference_facts(root)
    findings += documentation_findings(headers, INCLUDE.as_posix())
    config = config_facts(root)
    findings += vocabulary_findings(headers, config, INCLUDE.as_posix(), rule_ids(root))
    findings += implementation_vocabulary_findings(root, headers, INCLUDE.as_posix())
    findings += verification_vocabulary_findings(root, headers, INCLUDE.as_posix())
    findings += guard_rule_findings(headers)
    findings += error_rule_findings(root, headers)
    revisions = [] if register is None else [
        dict(row, summary=abi_register.shown_summary(register, row["revision"])) for row in register["revisions"]]
    last = revisions[-1] if revisions else {}
    catalog_text = (root / CATALOG_SCHEMA).read_text(encoding="utf-8")
    doc = {
        "schema": EXPORT_SCHEMA,
        "version": {"workspace": workspace_version(root),
                    "family": abi_register.PICO.name,
                    "revision": last.get("revision"), "major": last.get("major"),
                    "released_majors": [] if register is None else sorted(register.get("released", []))},
        "headers": [{"path": header.shown, "page": header.page, "units": [unit_fact(u) for u in header.units]}
                    for header in headers],
        "errors": error_facts(headers),
        "capabilities": [] if register is None else [dict(row) for row in register["rows"]],
        "revisions": [{"revision": row["revision"], "major": row["major"],
                       "summary": str(row["summary"]).strip("\n"),
                       "hash": short_hash(str(row["summary"]).strip("\n"))} for row in revisions],
        "config": config,
        "catalog": {"path": CATALOG_SCHEMA.as_posix(), "hash": short_hash(catalog_text),
                    "schema": json.loads(catalog_text)},
    }
    return doc, findings


def schema_findings(value: object, schema: dict, defs: dict, where: str = "$") -> list[str]:
    """Where `value` breaks `schema`, of the part of JSON Schema the export's schema is written in:
    $ref into $defs, type, const, enum, required, properties, additionalProperties and items."""
    if "$ref" in schema:
        return schema_findings(value, defs[schema["$ref"].rsplit("/", 1)[-1]], defs, where)
    out: list[str] = []
    kinds = schema.get("type")
    if kinds is not None:
        kinds = [kinds] if isinstance(kinds, str) else kinds
        is_kind = {"object": lambda v: isinstance(v, dict), "array": lambda v: isinstance(v, list),
                   "string": lambda v: isinstance(v, str), "boolean": lambda v: isinstance(v, bool),
                   "integer": lambda v: isinstance(v, int) and not isinstance(v, bool),
                   "number": lambda v: isinstance(v, (int, float)) and not isinstance(v, bool),
                   "null": lambda v: v is None}
        if not any(is_kind[k](value) for k in kinds):
            return [f"{where}: is not {' or '.join(kinds)}"]
    if "const" in schema and value != schema["const"]:
        out.append(f"{where}: is not {schema['const']!r}")
    if "enum" in schema and value not in schema["enum"]:
        out.append(f"{where}: is not one of {schema['enum']}")
    if isinstance(value, dict):
        for key in schema.get("required", []):
            if key not in value:
                out.append(f"{where}: has no {key}")
        props = schema.get("properties", {})
        extra = schema.get("additionalProperties", True)
        for key, item in value.items():
            if key in props:
                out += schema_findings(item, props[key], defs, f"{where}.{key}")
            elif extra is False:
                out.append(f"{where}: has {key}, which the schema does not name")
            elif isinstance(extra, dict):
                out += schema_findings(item, extra, defs, f"{where}.{key}")
    if isinstance(value, list) and isinstance(schema.get("items"), dict):
        for index, item in enumerate(value):
            out += schema_findings(item, schema["items"], defs, f"{where}[{index}]")
    return out


def git_show(root: Path, spec: str) -> str | None:
    done = subprocess.run(["git", "show", spec], cwd=root, capture_output=True, text=True, encoding="utf-8")
    return done.stdout if done.returncode == 0 else None


def schema_version_findings(root: Path, base_versions: str | None = None) -> list[str]:
    """The export's schema keeps its version honest: its `$id` is `EXPORT_SCHEMA`, the versions file
    records the digest of the schema of every version and the newest is this one, the schema read now
    is the digest recorded for its version (a schema changed under the version it had is a finding:
    give it the next version and record its digest), and every version `base_versions` (the versions
    file of the commit '--versions-kept' names) records keeps its digest."""
    out: list[str] = []
    schema_path, versions_path = root / REFERENCE_SCHEMA, root / REFERENCE_VERSIONS
    if not schema_path.is_file() or not versions_path.is_file():
        return [f"{REFERENCE_SCHEMA.as_posix()} and {REFERENCE_VERSIONS.as_posix()} are the export's schema and "
                "the record of its versions; one is missing"]
    text = schema_path.read_text(encoding="utf-8")
    try:
        schema = json.loads(text)
        versions = json.loads(versions_path.read_text(encoding="utf-8")).get("versions")
    except (ValueError, AttributeError) as err:
        return [f"{REFERENCE_SCHEMA.as_posix()} or {REFERENCE_VERSIONS.as_posix()} does not read: {err}"]
    if schema.get("$id") != EXPORT_SCHEMA:
        out.append(f"{REFERENCE_SCHEMA.as_posix()}: its $id is {schema.get('$id')!r}, and the export is "
                   f"{EXPORT_SCHEMA!r}")
    if not isinstance(versions, dict) or not versions or not all(
            k.isdigit() and isinstance(v, str) for k, v in versions.items()):
        return out + [f"{REFERENCE_VERSIONS.as_posix()}: versions is no object of version numbers and digests"]
    number = EXPORT_SCHEMA.rsplit("/", 1)[-1]
    if max(versions, key=int) != number:
        out.append(f"{REFERENCE_VERSIONS.as_posix()}: the newest version recorded is {max(versions, key=int)}, "
                   f"and the export is of version {number}")
    digest = sha256(text)
    if versions.get(number) != digest:
        out.append(f"{REFERENCE_SCHEMA.as_posix()} reads {digest[:12]}, and version {number} was recorded "
                   f"as {str(versions.get(number))[:12]}: a schema that changes takes the next version "
                   f"(EXPORT_SCHEMA and its $id) and records its digest")
    if base_versions is not None:
        try:
            before = json.loads(base_versions).get("versions") or {}
        except (ValueError, AttributeError):
            before = {}
        for key, value in sorted(before.items()):
            if versions.get(key) != value:
                out.append(f"{REFERENCE_VERSIONS.as_posix()}: version {key} was recorded as {str(value)[:12]} "
                           "at the base, and a recorded version never changes")
    return out


def reference_check(root: Path) -> tuple[dict, list[str]]:
    """What '--check' judges with no manual: the export and its findings, the export held to its
    schema, and the schema's version."""
    doc, findings = export_document(root)
    findings += bundle_vocabulary_findings(root)
    findings += log_vocabulary_findings(root)
    findings += schema_version_findings(root)
    try:
        schema = json.loads((root / REFERENCE_SCHEMA).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        schema = None
    if isinstance(schema, dict):
        findings += [f"the export: {f}" for f in schema_findings(doc, schema, schema.get("$defs", {}))]
    return doc, unique(findings)


# ---------------------------------------------------------------------------
# The command
# ---------------------------------------------------------------------------

USAGE = ("usage: capi_manual.py --check [--manual DIR [--extra DIR]...] | --versions-kept BASE | --export OUT | "
         "--check-translations --manual DIR | "
         "--source-hash PAGE --manual DIR | --translation-skeleton PAGE --manual DIR | --selftest; "
         "--extra DIR... goes with --manual")
# The modes that read a manual, which --manual names: the reference facts alone are this tree's.
NEEDS_MANUAL = ("--check-translations", "--source-hash", "--translation-skeleton")


def parse_args(argv: list[str]) -> tuple[str, str | None, Path | None, list[Path]]:
    mode: str | None = None
    value: str | None = None
    manual: Path | None = None
    extras: list[Path] = []
    i = 0
    while i < len(argv):
        word = argv[i]
        if word in ("--check", "--check-translations", "--selftest"):
            if mode:
                raise Refusal(f"{word} after {mode}: one judgement a run. {USAGE}")
            mode = word
            i += 1
            continue
        if word in ("--export", "--versions-kept", "--source-hash", "--translation-skeleton", "--extra", "--manual"):
            if i + 1 >= len(argv):
                raise Refusal(f"{word} takes a value. {USAGE}")
            given = argv[i + 1]
            if word == "--manual":
                if manual is not None:
                    raise Refusal("--manual is given once")
                manual = Path(given)
            elif word == "--extra":
                extras.append(Path(given))
            else:
                if mode:
                    raise Refusal(f"{word} after {mode}: one judgement a run. {USAGE}")
                mode, value = word, given
            i += 2
            continue
        raise Refusal(f"{word} is no option. {USAGE}")
    if mode is None:
        raise Refusal(USAGE)
    if mode in NEEDS_MANUAL and manual is None:
        raise Refusal(f"{mode} reads a manual: name its directory with --manual DIR")
    if manual is not None and mode in ("--selftest", "--export", "--versions-kept"):
        raise Refusal(f"--manual does not go with {mode}")
    if extras and manual is None:
        raise Refusal("--extra adds to a manual: name it with --manual DIR")
    if extras and mode == "--translation-skeleton":
        raise Refusal(f"--extra does not go with {mode}")
    return mode, value, manual, extras


def report(findings: list[str], out) -> int:
    for finding in findings:
        print(finding, file=out)
    print(f"capi_manual: {len(findings)} finding(s)", file=out)
    return 1


def run(argv: list[str], root: Path = ROOT, out=None, err=None,
        show: Callable[[Path, str], str | None] = lambda _root, _spec: None) -> int:
    """The command. `show` reads the file `<commit>:<path>` names, None where there is none to read."""
    out = out or sys.stdout
    err = err or sys.stderr
    try:
        mode, value, directory, extras = parse_args(argv)
        if mode == "--selftest":
            return selftest()
        if mode == "--versions-kept":
            before = show(root, f"{value}:{REFERENCE_VERSIONS.as_posix()}")
            if before is None:
                raise Refusal(f"{value} holds no {REFERENCE_VERSIONS.as_posix()} to hold this tree's to")
            findings = schema_version_findings(root, before)
            if findings:
                return report(findings, out)
            print(f"capi_manual: every version of the export {value} records keeps its digest", file=out)
            return 0
        if mode in ("--check", "--export") and directory is None:
            doc, findings = reference_check(root)
            if findings:
                return report(findings, out)
            if mode == "--export":
                write_atomically(Path(value), json.dumps(doc, ensure_ascii=False, indent=1, sort_keys=True) + "\n")
                print(f"capi_manual: wrote {value} ({EXPORT_SCHEMA})", file=out)
                return 0
            units = sum(len(header["units"]) for header in doc["headers"])
            print(f"capi_manual: the reference holds ({len(doc['headers'])} headers, {units} units, "
                  f"{len(doc['revisions'])} revisions; {EXPORT_SCHEMA})", file=out)
            return 0
        for path in [directory] + extras:
            if not (path / "manual.toml").is_file():
                raise Refusal(f"{path} holds no manual.toml")
        manual = load(root, directory, extras)
        if mode == "--check":
            findings = english_findings(manual)
            if findings:
                return report(findings, out)
            documented = len(manual.public)
            # A manual that reads but does not render is refused here too, not at its first build.
            size = {arm: len(render_site(manual, arm)) for arm in ARMS}
            print(f"capi_manual: the manual holds ({len(manual.order)} pages, {documented} names documented; "
                  + ", ".join(f"{arm}-threaded {n} characters" for arm, n in size.items()) + ")", file=out)
            return 0
        if mode == "--check-translations":
            findings = unique(english_findings(manual) + translation_findings(manual))
            if findings:
                return report(findings, out)
            print(f"capi_manual: every page and every comment has its Korean ({len(manual.order)} pages)",
                  file=out)
            return 0
        if mode == "--source-hash":
            src = manual.pages.get(value)
            if src is None or src.en is None:
                raise Refusal(f"{value} is no hand-written page of the manual")
            print(sha256(src.en), file=out)
            return 0
        print(skeleton(manual, value), file=out)
        return 0
    except Refusal as refusal:
        print(f"capi_manual: {refusal}", file=err)
        return 2


# ---------------------------------------------------------------------------
# Selftest
# ---------------------------------------------------------------------------

BT = "\x60"
FIXTURE_A = """/*
 * SPDX-License-Identifier: X
 *
 * zext/a.h -- a domain of the fixture.
 */

#ifndef INCLUDE_ZEXT_A_H
#define INCLUDE_ZEXT_A_H

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ the functions
 *
 * What the functions of this section do. */

/* How a thing is driven. */
typedef uint8_t zext_drive_t;
#define ZEXT_DRIVE_ONE ((zext_drive_t)0) /* one */
#define ZEXT_DRIVE_TWO ((zext_drive_t)1)

/* ================================================ a section over its declarations
 *
 * The words of the section, which the declarations right under it take. */
#define ZEXT_UNDER_SECTION 4

#define ZEXT_ALONE 3 /* a number documented on its line */
#define ZEXT_ERR_FAR (-120)
                     /* documented on the line under it */

/* A handle, opaque.
 *
 *   held  while it is open
 *   gone  once it is dropped */
typedef struct zext_owned_thing_t {
  void *_handle; /* opaque */
} zext_owned_thing_t;
typedef struct zext_loaned_thing_t { void *_handle; } zext_loaned_thing_t;

ZEXT_API void ZEXT_CALL zext_thing_drop(zext_owned_thing_t *this_);

/* ================================================ pointer types of the functions */

typedef void (ZEXT_CALL *zext_pfn_thing_drop_t)(zext_owned_thing_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_thing_null_t)(zext_owned_thing_t *this_);

/* Open a thing named name; see zext_drive_t. */
#if defined(ZEXT_FEATURE_THING) && ZEXT_FEATURE_THING == 1
ZEXT_API z_result_t ZEXT_CALL zext_thing_open(zext_owned_thing_t *this_,
                                              const char *name);
#endif

static inline int zext_internal_thing_check(void) { return 0; }

#if defined(__cplusplus)
inline void zext_loan(int x) { (void)x; }
#endif

/* A note under no declaration. */

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_A_H */
"""
FIXTURE_ZEXT = """/*
 * SPDX-License-Identifier: X
 *
 * zext.h -- the fixture's functions.
 */

#ifndef INCLUDE_ZEXT_H
#define INCLUDE_ZEXT_H
#include "zext/a.h"
#endif
"""
FIXTURE_SPI = """/*
 * SPDX-License-Identifier: X
 *
 * zext_spi.h -- the extension interface.
 */

/* The version of the interface. */
#define ZEXT_SPI_VERSION 1
"""
FIXTURE_REGISTER = ("family = \"capi-pico\"\nreleased_majors = []\n\n[[revision]]\nrevision = 1\nmajor = 1\n"
                    "summary = '''\nThe first revision, with " + BT + "zext_thing_open" + BT + ".\n'''\n\n"
                    "[[revision]]\nrevision = 2\nmajor = 1\nsummary = '''\nThe second.\n'''\n\n"
                    "[[correction]]\nrevision = 2\nsummary = '''\nThe second, as corrected.\n'''\n"
                    "reason = '''\nwhy\n'''\napproved_by = \"the coordinator\"\n\n"
                    "[[capability]]\nid = 1\nname = \"thing\"\n")
# Its last line declares, as zenoh-pico's own headers do, functions whose names two macros paste.
FIXTURE_PICO = ("typedef int z_result_t;\nz_result_t z_open(void *s);\n#define Z_OK 0\nvoid zp_read(void);\n"
                "#define _Z_DEF_PREFIX(prefix, name) \\\n    void prefix##_##name##_drop(prefix##_moved_##name##_t *obj);\n"
                "#define _Z_DEF(name) _Z_DEF_PREFIX(z, name) \\\n    void z_internal_##name##_null(void);\n"
                "_Z_DEF(session)\n")
FIXTURE_TOML = """schema = "wz-manual/1"

[title]
en = "Fixture manual"
ko = "시험 설명서"

[[section]]
id = "start"
en = "Start"
ko = "시작"
pages = ["index", "use"]

[[section]]
id = "reference"
en = "Reference"
ko = "참조"
generate = "reference"

[[slot]]
id = "after-start"
after = "start"
"""
FIXTURE_INDEX = ("<!-- SPDX-License-Identifier: X -->\n# Overview\n\nThe fixture's library, for the selftest.\n\n"
                 "## Doors\n\nOpen with " + BT + "zext_thing_open" + BT + ", and " + BT + "z_open" + BT
                 + " upstream; every " + BT + "zext_thing_*" + BT + " door, in " + BT + "zext_pico.dll" + BT
                 + " beside " + BT + "example_common.h" + BT + ". See [the steps](use.md#steps) and "
                 "[the open](ref-a.md#zext_thing_open).\n\n"
                 "<!-- arm: multi-threaded -->\nMulti words.\n<!-- arm: end -->\n"
                 "<!-- arm: single-threaded -->\nSingle words.\n<!-- arm: end -->\n\n"
                 "> Note: a callout.\n\n| Name | What |\n|---|---|\n| " + BT + "ZEXT_ALONE" + BT + " | a number |\n\n"
                 "1. a step\n   that wraps\n2. another\n\n" + BT * 3 + "c\nz_open(&s);\n" + BT * 3 + "\n")
FIXTURE_USE = "# Using it\n\nWhen the fixture is used.\n\n## Steps\n\n- one\n- two\n"
FIXTURE_KO_INDEX = ("# 개요\n\n시험용 라이브러리입니다.\n\n## 문\n\n" + BT + "zext_thing_open" + BT
                    + " 으로 엽니다. [단계](use.md#steps)를 봅니다.\n\n<!-- arm: multi-threaded -->\n다중 스레드.\n"
                    "<!-- arm: end -->\n<!-- arm: single-threaded -->\n단일 스레드.\n<!-- arm: end -->\n")
# The directory the fixture's manual is laid in, as a package's own manual is: any directory.
FIXTURE_BOOK = Path("book")
FIXTURE_DECL = ("[[limit]]\nid = \"MAX_A\"\nkconfig = \"WZ_LIMIT_MAX_A\"\nkind = \"bound\"\ndefault = 4\n"
                "scope = \"session\"\nhelp = '''\nThe most of a.\n'''\n\n[[policy]]\nid = \"b\"\nkind = \"bool\"\n"
                "kconfig = \"WZ_POLICY_B\"\ndefault = \"off\"\nscope = \"session\"\nhelp = '''\nWhether b.\n'''\n")
# A bundle's crate and the header it holds: an identifier that spells the word, and a letter and a
# digit that are a rule's id only in this package's conventions, are no finding there.
FIXTURE_BUNDLE_CRATE = CRATES / "wz-x"
FIXTURE_BUNDLE_HEADER = ("/* x.h -- the functions of library x. */\n"
                         "int x_door_count(void); /* How many, on a link of the L2 kind. */\n")
# A header of the zenoh-c ABI's library.
FIXTURE_C_HEADER = "/* c.h -- the functions of the zenoh-c ABI's library. */\nint zc_count(void);\n"
FIXTURE_KO_USE = "# 사용하기\n\n시험용 라이브러리를 사용할 때 읽습니다.\n\n## 단계\n\n- 하나\n- 둘\n"


def put(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def lay_fixture(root: Path) -> None:
    include = root / INCLUDE
    put(include / EXT_HEADER, FIXTURE_ZEXT)
    put(include / EXT_DIR / "a.h", FIXTURE_A)
    put(include / SPI_HEADER, FIXTURE_SPI)
    put(root / REGISTER, FIXTURE_REGISTER)
    put(root / PICO_INCLUDE / "zenoh-pico.h", FIXTURE_PICO)
    put(root / EXAMPLES / "demo.c", '#include "zext.h"\nconst char *port = getenv("ZEXT_EXAMPLE_PORT");\n')
    put(root / "deploy" / "wz-config.toml", FIXTURE_DECL)
    put(root / CATALOG_SCHEMA, '{"title": "Message catalog", "type": "object"}\n')
    put(root / BUNDLES, json.dumps({"bundles": [{"id": "x", "package": "wz-x"}]}))
    put(root / FIXTURE_BUNDLE_CRATE / "Cargo.toml", '[package]\nversion = "1.0.0"\nname = "wz-x"\n\n[lib]\nname = "x"\n')
    put(root / FIXTURE_BUNDLE_CRATE / "include" / "x.h", FIXTURE_BUNDLE_HEADER)
    put(root / abi_register.CAPI_C.headers / "c.h", FIXTURE_C_HEADER)
    put(root / WORKSPACE_MANIFEST, '[workspace.package]\nversion = "9.8.7"\n')
    schema_text = (ROOT / REFERENCE_SCHEMA).read_text(encoding="utf-8")
    put(root / REFERENCE_SCHEMA, schema_text)
    put(root / REFERENCE_VERSIONS, json.dumps({"versions": {EXPORT_SCHEMA.rsplit("/", 1)[-1]: sha256(schema_text)}}))
    manual = root / FIXTURE_BOOK
    put(manual / "manual.toml", FIXTURE_TOML)
    put(manual / "style.css", "body{}\n")
    put(manual / "manual.js", "void 0;\n")
    put(manual / "en" / "index.md", FIXTURE_INDEX)
    put(manual / "en" / "use.md", FIXTURE_USE)
    translate_fixture(root)


def translate_fixture(root: Path) -> None:
    """The Korean of every page and every comment, as made from the English now."""
    manual = root / FIXTURE_BOOK
    for pid, text in (("index", FIXTURE_KO_INDEX), ("use", FIXTURE_KO_USE)):
        english_text = (manual / "en" / f"{pid}.md").read_text(encoding="utf-8")
        put(manual / "ko" / f"{pid}.md", f"<!-- source-sha256: {sha256(english_text)} -->\n{text}")
    loaded = load(root, manual)
    for header in loaded.headers:
        page, rows = header.page, []
        for unit in header.units:
            if has_prose(unit):
                rows.append(f'[[entry]]\nid = "{unit.uid}"\nsource = "{unit.source}"\n'
                            + (f"title = '''제목 {unit.uid}'''\n" if unit.kind == "section" else "")
                            + f"text = '''\n번역 {unit.uid}\n'''\n")
        put(manual / "ko" / "reference" / f"{page[len(REF_PREFIX):]}.toml", "\n".join(rows))


def selftest() -> int:
    failures: list[str] = []
    passed = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal passed
        if ok:
            passed += 1
        else:
            failures.append(f"FAIL {name}: {detail}")

    def has(findings: list[str], *needles: str) -> bool:
        return any(all(n in f for n in needles) for f in findings)

    expect("a comment's words lose its stars and keep an indented table",
           comment_text("/* One line\n * two\n *   a  table\n */") == "One line\ntwo\n  a  table")
    expect("the names a statement declares",
           code_names("typedef struct zext_x_t { int a; } zext_x_t;") == ["zext_x_t"]
           and code_names("typedef void(ZEXT_CALL *zext_pfn_t)(void *);") == ["zext_pfn_t"]
           and code_names("ZEXT_API z_result_t ZEXT_CALL zext_open(int a,\n int b);") == ["zext_open"]
           and code_names("typedef uint8_t zext_kind_t;") == ["zext_kind_t"])
    expect("a header whose comment does not end is a finding, not a crash",
           has(parse_header("/* open\n", "zext/x.h", "ref-x")[1], "does not end"))

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        lay_fixture(root)
        book = root / FIXTURE_BOOK
        manual = load(root, book)
        header = next(h for h in manual.headers if h.page == "ref-a")
        kinds = [(u.kind, u.uid) for u in header.units]
        expect("a header reads as its intro, sections, notes and blocks, the C++ arm and internal "
               "declarations left out",
               ("intro", "intro") in kinds and ("section", "section:the-functions") in kinds
               and ("decls", "zext_drive_t") in kinds and ("decls", "zext_thing_open") in kinds
               and any(k == "note" for k, _ in kinds) and "zext_loan" not in manual.public
               and "zext_internal_thing_check" not in manual.public, kinds)
        expect("a door's pointer type takes the door's comment, through its family",
               "zext_pfn_thing_drop_t" in manual.public and "zext_pfn_internal_thing_null_t" not in manual.public
               and covered("zext_pfn_thing_drop_t", {"zext_owned_thing_t"}) and not covered("zext_pfn_x_t", set()))
        expect("a section's words document the block right under it",
               next(u for u in header.units if u.uid == "ZEXT_UNDER_SECTION").under_section)
        expect("a declaration under a feature switch carries it",
               next(u for u in header.units if u.uid == "zext_thing_open").decls[0].guard
               == ("ZEXT_FEATURE_THING",))
        expect("the clean fixture holds, in English and in Korean",
               english_findings(manual) == [] and translation_findings(manual) == [],
               english_findings(manual) + translation_findings(manual))
        multi, single = render_site(manual, "multi"), render_site(manual, "single")
        expect("each arm keeps its passages and drops the other's",
               "Multi words." in multi and "Single words." not in multi
               and "Single words." in single and "Multi words." not in single)
        expect("the Korean article takes the English heading's id and its own words",
               'id="ko--index--doors"' in multi and "다중 스레드." in multi and 'id="en--index--doors"' in multi)
        expect("the reference links a name to its declaration and shows its capability and family",
               'href="#ref-a/zext_thing_open"' in multi and "#capabilities/cap-thing" in multi
               and "handle family of" in multi and 'id="en--capabilities--cap-thing"' in multi)
        for arm, site in (("multi", multi), ("single", single)):
            expect(f"the {arm}-threaded manual carries no revision history: no page of it, and neither "
                   "what a revision filed nor what its correction says",
                   'data-page="revisions"' not in site and "#revisions" not in site
                   and "The first revision, with" not in site and "The second." not in site
                   and "The second, as corrected." not in site)
        for name in (EXT_HEADER, "zext_pico", "wz_capi_pico"):
            attributes = re.findall(r'\s[a-z-]+="([^"]*)"', multi)
            scripts = re.findall(r"<script>(.*?)</script>", multi, re.S)
            expect(f"no id, link or script holds the default name {name}, so renaming the text keeps them",
                   not any(name in a for a in attributes) and not any(name in s for s in scripts))

        def findings_with(path: Path, text: str, korean_too: bool = False) -> list[str]:
            before = path.read_text(encoding="utf-8") if path.is_file() else None
            put(path, text)
            try:
                m = load(root, book)
                return english_findings(m) + (translation_findings(m) if korean_too else [])
            finally:
                if before is None:
                    path.unlink()
                else:
                    put(path, before)

        a_path = root / INCLUDE / EXT_DIR / "a.h"
        found = findings_with(a_path, FIXTURE_A.replace("#endif /* INCLUDE_ZEXT_A_H */",
                                                       "ZEXT_API void ZEXT_CALL zext_thing_bare(void);\n\n"
                                                       "#endif /* INCLUDE_ZEXT_A_H */"))
        expect("a public declaration with no comment is a finding at its line",
               has(found, "zext/a.h:", "zext_thing_bare has no comment"), found)
        found = findings_with(a_path, FIXTURE_A.replace("/* A handle, opaque.", "/* A handle, see below."))
        expect("a comment's change is no finding of the English", found == [], found)

        def guards(text: str) -> list[str]:
            units, _ = parse_header(text, "zext/a.h", "ref-a")
            return guard_rule_findings([Header("zext/a.h", a_path, "ref-a", units, text)])

        found = guards(FIXTURE_A.replace(
            "#endif /* INCLUDE_ZEXT_A_H */",
            "#if defined(ZEXT_FEATURE_THING) && ZEXT_FEATURE_THING == 1\n"
            "/* A limit of a thing. */\n#define ZEXT_THING_LIMIT 4\n"
            "/* A thing's kind. */\ntypedef uint8_t zext_thing_kind_t;\n"
            "/* Whether a thing has a kind. */\n#define ZEXT_HAS_THING_KIND 1\n#endif\n\n"
            "#endif /* INCLUDE_ZEXT_A_H */"))
        expect("RED: a macro and a type under a feature guard are each a finding",
               has(found, "a.h:", "macro ZEXT_THING_LIMIT stands under", "ZEXT_FEATURE_THING")
               and has(found, "a.h:", "type zext_thing_kind_t stands under"), found)
        expect("a function and a capability macro under one are not",
               not has(found, "zext_thing_open") and not has(found, "ZEXT_HAS_THING_KIND"), found)
        expect("CONTROL: a guard that holds a function alone is no finding", guards(FIXTURE_A) == [],
               guards(FIXTURE_A))
        expect("a header's integer constants are its valued object-like macros and its enumerators",
               defined_constants(["#define A_ONE (-1) /* x */\n#define A_EMPTY\n#define A_FN(x) (x)\n"
                                  "/* #define A_SAID 2 */\ntypedef enum { _A_TWO = -2, A_THREE,\n"
                                  "  A_FOUR = (A_THREE - 1) } a_t;\n"])
               == {"A_ONE", "_A_TWO", "A_THREE", "A_FOUR"})

        def errors(text: str) -> list[str]:
            units, _ = parse_header(text, "zext/a.h", "ref-a")
            return error_rule_findings(root, [Header("zext/a.h", a_path, "ref-a", units, text)])

        pico_codes = root / PICO_INCLUDE / "zenoh-pico" / "utils" / "result.h"
        put(pico_codes, "typedef enum { _Z_ERR_GENERIC = -128, Z_EINVAL = -75 } _z_res_t;\n")
        try:
            said = FIXTURE_A.replace("/* How a thing is driven. */",
                                     "/* How a thing is driven: Z_EINVAL for an unknown one,\n"
                                     " * ZEXT_ERR_FAR when it is too far, _Z_ERR_GENERIC otherwise. */")
            expect("CONTROL: an error a comment names that zext's or zenoh-pico's headers define is no "
                   "finding", errors(said) == [], errors(said))
            line = said.split("\n").index(" * ZEXT_ERR_FAR when it is too far, _Z_ERR_GENERIC otherwise. */") + 1
            found = errors(said.replace("ZEXT_ERR_FAR when", "ZEXT_ERR_NEAR when"))
            expect("RED: an error a comment names that no package header defines is a finding at its line",
                   has(found, f"error name: a.h:{line}:", "names ZEXT_ERR_NEAR"), found)
            found = errors(said.replace("_Z_ERR_GENERIC otherwise", "Z_ERR_GENERIC otherwise"))
            expect("RED: zenoh-pico's reserved name without its underscore is none it defines",
                   has(found, "names Z_ERR_GENERIC") and not has(found, "_Z_ERR_GENERIC"), found)
            pico_include, pico_aside = root / PICO_INCLUDE, root / "pico-aside"
            pico_include.rename(pico_aside)
            try:
                found = errors(said.replace("_Z_ERR_GENERIC otherwise", "Z_ERR_GENERIC otherwise")
                               .replace("ZEXT_ERR_FAR when", "ZEXT_ERR_NEAR when"))
                expect("without zenoh-pico's headers only zext's own error names are asked",
                       has(found, "names ZEXT_ERR_NEAR") and not has(found, "Z_EINVAL")
                       and not has(found, "names Z_ERR_GENERIC"), found)
            finally:
                pico_aside.rename(pico_include)
        finally:
            pico_codes.unlink()
        index = book / "en" / "index.md"
        for bad, needle in (("Call " + BT + "zext_nothing" + BT + ".", "names zext_nothing"),
                            ("Call " + BT + "zext_none_*" + BT + ".", "a prefix of nothing"),
                            ("Call " + BT + "z_nothing" + BT + ".", "zenoh-pico's headers"),
                            ("Call " + BT + "z_other_drop" + BT + ".", "names z_other_drop"),
                            ("Call " + BT + "z_internal_" + BT + ".", "names z_internal_"),
                            ("See [x](gone.md).", "page gone"),
                            ("See [x](use.md#nowhere).", "use#nowhere"),
                            ("See [x](ref-a.md#zext_gone).", "ref-a#zext_gone"),
                            ("See [x](../use.md).", "no page of the manual"),
                            ("<!-- arm: multi-threaded -->\nx\n", "without its other marker"),
                            ("> Quote: no callout.", "no callout"),
                            ("![x](../img/none.png)", "is not there"),
                            ("#### deep", "a heading of level 4")):
            found = findings_with(index, FIXTURE_INDEX + "\n" + bad + "\n")
            expect(f"a page with {bad!r} is a finding ({needle})", has(found, "en/index.md", needle), found)
        found = findings_with(index, FIXTURE_INDEX + "\nSet " + BT + "ZEXT_EXAMPLE_PORT" + BT + ".\n")
        expect("a name a package example defines is one a page may name", found == [], found)
        made = ", ".join(BT + name + BT for name in ("z_session_drop", "z_moved_session_t",
                                                     "z_internal_session_null", "z_internal_*"))
        found = findings_with(index, FIXTURE_INDEX + f"\nCall {made}.\n")
        expect("a name zenoh-pico's macros make is one its headers declare", found == [], found)
        found = findings_with(book / "en" / "extra.md", "# Extra\n")
        expect("a page manual.toml does not list is a finding", has(found, "extra.md", "does not list"), found)
        found = findings_with(book / "manual.toml", FIXTURE_TOML.replace('"use"]', '"use", "gone"]'))
        expect("a listed page that is missing is a finding", has(found, "gone.md", "missing"), found)

        found = findings_with(index, FIXTURE_INDEX + "\nMore words.\n", korean_too=True)
        expect("an English page moved past its Korean is a translation finding and no English one",
               has(found, "ko/index.md", "translates the English of")
               and not any("en/index.md" in f for f in found), found)
        put(index, FIXTURE_INDEX + "\nMore words.\n")
        stale_site = render_site(load(root, book), "multi")
        put(index, FIXTURE_INDEX)
        ko_index = stale_site[stale_site.index('data-page="index" data-l="ko"'):]
        expect("a stale Korean page is shown as its English with the pending mark",
               "pending-page" in ko_index[:4000] and "Open with" in ko_index[:4000], ko_index[:300])
        ko_path = book / "ko" / "index.md"
        ko_text = ko_path.read_text(encoding="utf-8")
        ko_path.unlink()
        found = translation_findings(load(root, book))
        put(ko_path, ko_text)
        expect("a page with no Korean is a translation finding", has(found, "ko/index.md", "no Korean page"), found)
        found = findings_with(ko_path, ko_text.replace("## 문", "### 문"), korean_too=True)
        expect("a Korean page whose headings are not the English's is a finding",
               has(found, "ko/index.md", "not the English's"), found)
        found = findings_with(a_path, FIXTURE_A.replace("/* A handle, opaque.", "/* A handle, see below."),
                              korean_too=True)
        expect("a comment moved past its catalog entry is a translation finding",
               has(found, "a.toml", "zext_owned_thing_t translates the English of"), found)
        put(a_path, FIXTURE_A.replace("/* A handle, opaque.", "/* A handle, see below."))
        site = render_site(load(root, book), "multi")
        put(a_path, FIXTURE_A)
        ko_ref = site[site.index('data-page="ref-a" data-l="ko"'):]
        expect("a stale catalog entry is shown as its English with the pending mark",
               "A handle, see below." in ko_ref and UI["ko"]["pending"] in ko_ref)
        whole = pending_marks(render_site(load(root, book), "multi"))
        expect("a stale page and a stale entry each add one mark a check reads, and nothing else "
               "of a site counts as one",
               pending_marks(stale_site) == whole + 1 and pending_marks(site) == whole + 1,
               (whole, pending_marks(stale_site), pending_marks(site)))
        found = findings_with(book / "ko" / "reference" / "revisions.toml",
                              '[[entry]]\nid = "revision-1"\nsource = "0000000000000000"\ntext = \'\'\'x\'\'\'\n',
                              korean_too=True)
        expect("a catalog of the revision history translates no page",
               has(found, "ko/reference/revisions.toml", "translates no page"), found)
        catalog = book / "ko" / "reference" / "a.toml"
        found = findings_with(catalog, catalog.read_text(encoding="utf-8")
                              + '\n[[entry]]\nid = "zext_gone"\nsource = "0000000000000000"\ntext = \'\'\'x\'\'\'\n',
                              korean_too=True)
        expect("a catalog entry that translates nothing is a finding", has(found, "zext_gone", "translates nothing"),
               found)

        extra = root / "extra"
        put(extra / "en" / "first.md", "# First\n\nThe first.\n\nSee [the overview](index.md#doors).\n")
        put(extra / "en" / "second.md", "# Second\n\nThe second.\n")
        put(extra / "manual.toml", 'schema = "wz-manual/1"\n\n[[section]]\nid = "late"\nen = "Late"\nko = "나중"\n'
                                   'slot = "after-start"\norder = 2\npages = ["second"]\n\n[[section]]\nid = "early"\n'
                                   'en = "Early"\nko = "먼저"\nslot = "after-start"\norder = 1\npages = ["first"]\n')
        joined = load(root, book, [extra])
        expect("a directory's sections take their slot in their order",
               [s.sid for s in joined.sections] == ["start", "early", "late", "reference"]
               and english_findings(joined) == [], ([s.sid for s in joined.sections], english_findings(joined)))
        expect("a directory's pages are held to the same Korean as the core's",
               has(translation_findings(joined), "extra/ko/first.md", "no Korean page"))
        for text, needle in (('slot = "nowhere"', "the core manual does not declare"),
                             ("order = 2", "is section 'late'"),
                             ('pages = ["first"]', None)):
            if needle is None:
                continue
            put(extra / "manual.toml", (extra / "manual.toml").read_text(encoding="utf-8")
                .replace('slot = "after-start"\norder = 1', text.replace("order = 2", 'slot = "after-start"\norder = 2')
                         if text == "order = 2" else text + "\norder = 1"))
            found = english_findings(load(root, book, [extra]))
            expect(f"a directory's section with {text} is a finding", has(found, needle), found)
            put(extra / "manual.toml", 'schema = "wz-manual/1"\n\n[[section]]\nid = "late"\nen = "Late"\nko = "나중"\n'
                                       'slot = "after-start"\norder = 2\npages = ["second"]\n\n[[section]]\nid = "early"\n'
                                       'en = "Early"\nko = "먼저"\nslot = "after-start"\norder = 1\npages = ["first"]\n')
        for pid, needle in (("index", "listed twice"), ("capabilities", "generated page")):
            put(extra / "manual.toml", f'schema = "wz-manual/1"\n\n[[section]]\nid = "x"\nen = "X"\nko = "X"\n'
                                       f'slot = "after-start"\norder = 1\npages = ["{pid}"]\n')
            put(extra / "en" / f"{pid}.md", "# X\n")
            found = english_findings(load(root, book, [extra]))
            expect(f"a directory's page {pid} is a finding ({needle})", has(found, needle), found)
        put(extra / "manual.toml", 'schema = "wz-manual/1"\n\n[title]\nen = "x"\nko = "x"\n')
        expect("a directory may not name the title", has(english_findings(load(root, book, [extra])), "core manual's alone"))

        out_path = root / "out" / "manual.html"
        sink = open(os.devnull, "w", encoding="utf-8")
        with_book = ["--manual", str(book)]
        try:
            expect("--check of the clean fixture's manual exits 0", run(["--check"] + with_book, root, sink, sink) == 0)
            expect("--build is no option: the maker renders the manual it makes, and nothing is written",
                   run(["--build", str(out_path), "--arm", "multi"] + with_book, root, sink, sink) == 2
                   and not out_path.exists())
            put(index, FIXTURE_INDEX + "\n" + BT + "zext_nothing" + BT + "\n")
            expect("--check of it exits 1", run(["--check"] + with_book, root, sink, sink) == 1)
            expect("--check with no manual judges the reference alone, which a broken page does not move",
                   run(["--check"], root, sink, sink) == 0)
            put(index, FIXTURE_INDEX)
            for argv in (["--check", "--arm", "multi"], ["--frob"], [],
                         ["--check", "--extra", str(root / "none")],
                         ["--check", "--manual", str(root / "none")],
                         ["--check-translations"],
                         ["--export", str(root / "x.json")] + with_book):
                expect(f"{argv} is a usage error (2)", run(argv, root, sink, sink) == 2)
            exported = root / "out" / "reference.json"
            expect("--export writes the reference facts", run(["--export", str(exported)], root, sink, sink) == 0
                   and json.loads(exported.read_text(encoding="utf-8"))["schema"] == EXPORT_SCHEMA)
            doc = json.loads(exported.read_text(encoding="utf-8"))
            unit = next(u for h in doc["headers"] if h["page"] == "ref-a" for u in h["units"]
                        if u["uid"] == "zext_owned_thing_t")
            expect("an exported unit carries the hash a catalog entry of it is keyed by",
                   unit["hash"] == next(u for h in load(root, book).headers if h.page == "ref-a" for u in h.units
                                        if u.uid == "zext_owned_thing_t").source, unit)
            expect("the export states the version and the facts of the tree",
                   doc["version"] == {"workspace": "9.8.7", "family": abi_register.PICO.name, "revision": 2,
                                      "major": 1, "released_majors": []}
                   and [r["summary"] for r in doc["revisions"]] == ["The first revision, with " + BT
                                                                     + "zext_thing_open" + BT + ".",
                                                                     "The second, as corrected."]
                   and [row["id"] for row in doc["config"]["limits"]] == ["MAX_A"]
                   and doc["config"]["policies"][0]["help"] == "Whether b."
                   and doc["catalog"]["schema"]["title"] == "Message catalog", doc["version"])
            schema = json.loads((root / REFERENCE_SCHEMA).read_text(encoding="utf-8"))
            expect("the export holds to its committed schema, and a fact the schema does not name breaks it",
                   schema_findings(doc, schema, schema["$defs"]) == []
                   and has(schema_findings(dict(doc, extra=1), schema, schema["$defs"]), "$: has extra")
                   and has(schema_findings(dict(doc, errors=[{"name": "X", "value": "1", "unit": "u"}]), schema,
                                           schema["$defs"]), "$.errors[0].value: is not integer"))
            versions = root / REFERENCE_VERSIONS
            recorded = versions.read_text(encoding="utf-8")
            schema_path = root / REFERENCE_SCHEMA
            schema_text = schema_path.read_text(encoding="utf-8")
            # The version the export is of, and the record of every version before it, as the tree holds them.
            number = int(EXPORT_SCHEMA.rsplit("/", 1)[-1])
            earlier = {key: value for key, value in json.loads(recorded)["versions"].items() if int(key) != number}
            expect("a schema read as its version was recorded holds, at a base that recorded it so",
                   schema_version_findings(root, recorded) == [] and schema_version_findings(root, None) == [])
            put(schema_path, schema_text.replace('"title"', '"title" ', 1))
            changed = schema_version_findings(root, None)
            expect("a schema that changed under its version is a finding, and --check exits 1",
                   has(changed, "a schema that changes takes the next version")
                   and run(["--check"], root, sink, sink) == 1, changed)
            put(versions, json.dumps({"versions": {**earlier,
                                                   str(number): sha256(schema_path.read_text(encoding="utf-8"))}}))
            moved = schema_version_findings(root, recorded)
            expect("a recorded version's digest written over is a finding against the base",
                   has(moved, f"version {number} was recorded as", "never changes"), moved)
            put(versions, json.dumps({"versions": {**earlier, str(number): sha256(schema_text),
                                                   str(number + 1): "f" * 64}}))
            ahead = schema_version_findings(root, recorded)
            expect("a version recorded past the export's is a finding",
                   has(ahead, f"the newest version recorded is {number + 1}"), ahead)
            put(schema_path, schema_text)
            put(versions, recorded)
            # Red if the tree is held to another commit than the one named, or a base that was not read is a pass.
            held = {f"{base}:{REFERENCE_VERSIONS.as_posix()}": text for base, text in (
                ("same", recorded), ("other", json.dumps({"versions": {**earlier, str(number): "0" * 64}})))}
            asked = {base: run(["--versions-kept", base], root, sink, sink, lambda _root, spec: held.get(spec))
                     for base in ("same", "other", "origin/main")}
            expect("--versions-kept holds the versions file to the one the commit named holds",
                   list(asked.values()) == [0, 1, 2], asked)
            expect("and goes with no manual", run(["--versions-kept", "HEAD"] + with_book, root, sink, sink) == 2)
            codes = ("/* The codes. */\n\n/* Gone. */\n#define ZEXT_ERR_GONE (-140)\n"
                     "#define ZEXT_ERR_LATE (-141) /* late */\n")
            errors = error_facts([Header(ERRORS_HEADER, root, "ref-errors",
                                         parse_header(codes, ERRORS_HEADER, "ref-errors")[0], codes)])
            expect("the errors header's codes are read with their values and units",
                   [(e["name"], e["value"]) for e in errors] == [("ZEXT_ERR_GONE", -140), ("ZEXT_ERR_LATE", -141)],
                   errors)
            (root / PICO_INCLUDE / "zenoh-pico.h").unlink()
            expect("no zenoh-pico header is exit 2 for a manual, not a pass",
                   run(["--check"] + with_book, root, sink, sink) == 2)
            expect("the reference is judged without zenoh-pico's headers", run(["--check"], root, sink, sink) == 0)

            def reference_with(path: Path, text: str) -> list[str]:
                before = path.read_text(encoding="utf-8")
                put(path, text)
                try:
                    return reference_check(root)[1]
                finally:
                    put(path, before)

            armed = FIXTURE_A.replace(
                "/* A handle, opaque.\n", "/* A handle, opaque.\n * @arm(multi-threaded)\n * m.\n"
                " * @arm-end\n * @arm(single-threaded)\n * s, by zp_spin.\n * @arm-end\n")
            put(a_path, armed)
            read = next(h for h in reference_facts(root)[0] if h.shown == "zext/a.h")
            handle = next(u for u in read.units if u.uid == "zext_owned_thing_t")
            under = armed.split("\n").index("  void *_handle; /* opaque */")
            expect("a unit of the reference holds the lines of both threading arms, each after whose they are",
                   handle.doc.startswith("A handle, opaque.\nIn the multi-threaded library:\nm.\n"
                                         "In the single-threaded library:\ns, by zp_spin.\n"),
                   handle.doc)
            expect("a line past a mark is the header's own", handle.line == under, (handle.line, under))
            expect("a header with a block of each arm is no finding", reference_check(root)[1] == [],
                   reference_check(root)[1])
            put(a_path, armed.replace(" * @arm-end\n", "", 1))
            found = reference_check(root)[1]
            expect("a mark that is refused is one finding, and --check exits 1",
                   len(found) == 1 and has(found, "zext/a.h:", "inside the one")
                   and run(["--check"], root, sink, sink) == 1, found)
            put(a_path, FIXTURE_A)
            expect("the clean fixture's reference says no word of the core's design",
                   not any("says" in f for f in reference_check(root)[1]), reference_check(root)[1])
            put(root / CONVENTIONS, "# Conventions\n\n### L2. Every handle has the full set of forms\n")
            found = reference_with(a_path, FIXTURE_A.replace("/* A handle, opaque.", "/* A handle (the L2 forms), opaque."))
            expect("the ids are the headings of the conventions in the tree, read bare in a package comment",
                   rule_ids(root) == ("L2",) and has(found, "zext/a.h:", "says 'L2'", "named bare"), found)
            (root / CONVENTIONS).unlink()
            found = reference_with(a_path, FIXTURE_A.replace("/* A handle, opaque.", "/* A handle (rule L2), opaque."))
            line = FIXTURE_A.split("\n").index("/* A handle, opaque.") + 1
            expect("a rule's id in a package comment is a finding at its line, and --check exits 1",
                   has(found, f"zext/a.h:{line}: says 'rule L2'") and len(found) == 1, found)
            put(a_path, FIXTURE_A.replace("/* A handle, opaque.", "/* A handle (rule L2), opaque."))
            expect("--check exits 1 on such a comment", run(["--check"], root, sink, sink) == 1)
            put(a_path, FIXTURE_A)
            found = reference_with(a_path, FIXTURE_A.replace("void *_handle; /* opaque */",
                                                             "void *_handle; /* the door's own */"))
            expect("'door' in a member's comment is a finding", has(found, "zext/a.h:", "says 'door'"), found)
            found = reference_with(root / INCLUDE / SPI_HEADER,
                                   FIXTURE_SPI.replace("/* The version of the interface. */",
                                                       "/* The version of the interface (docs/design/x.md). */"))
            expect("every package header is read, zext_spi.h too", has(found, "zext_spi.h:", "docs/design/"), found)
            found = reference_with(a_path, FIXTURE_A.replace("/* How a thing is driven. */",
                                                             "/* How a thing is driven, with switch-doors. */"))
            expect("a capability whose name spells the word is no finding", found == [], found)
            decl = root / "deploy" / "wz-config.toml"
            found = reference_with(decl, FIXTURE_DECL.replace("The most of a.", "The most of a door."))
            expect("'door' in the help of a limit is a finding naming the limit",
                   has(found, "the help of limit MAX_A says 'door'"), found)
            found = reference_with(decl, FIXTURE_DECL.replace("Whether b.", "Whether b, as rule N1 asks."))
            expect("a rule's id in the help of a policy is a finding naming the policy",
                   has(found, "the help of policy b says 'rule N1'"), found)
            expect("a manifest's package name is its [package] table's, not another table's",
                   [m.group(1) for m in PACKAGE_NAME.finditer('[lib]\nname = "a"\n[package]\nedition = "2021"\n'
                                                              'name = "b"\n[bin]\nname = "c"\n')] == ["b"]
                   and PACKAGE_NAME.search('[package]\nversion = "1"\n[lib]\nname = "a"\n') is None)
            x_path = root / FIXTURE_BUNDLE_CRATE / "include" / "x.h"
            expect("the header a bundle holds is read",
                   bundle_headers(root) == ([x_path], []), bundle_headers(root))
            found = reference_with(x_path, FIXTURE_BUNDLE_HEADER.replace("the functions of library x",
                                                                          "the doors of library x (R2300)"))
            expect("a word of the core's design in a comment of a bundle's header is a finding at its line",
                   has(found, "crates/wz-x/include/x.h:1: says 'doors'")
                   and has(found, "crates/wz-x/include/x.h:1: says 'R2300'") and len(found) == 2, found)
            put(x_path, FIXTURE_BUNDLE_HEADER.replace("the functions", "the doors"))
            expect("--check exits 1 on such a bundle header", run(["--check"], root, sink, sink) == 1)
            put(x_path, FIXTURE_BUNDLE_HEADER)
            put(root / CONVENTIONS, "# Conventions\n\n### L2. Every handle has the full set of forms\n")
            found = reference_with(x_path, FIXTURE_BUNDLE_HEADER.replace("the L2 kind", "the L2 kind (rule L2)"))
            expect("in a bundle's header the conventions' ids are read after 'rule' alone",
                   [f for f in found if "says" in f] == [f"crates/wz-x/include/x.h:2: says 'rule L2', "
                                                         f"{shipped_names.DESIGN_WORDS[0][1]}"], found)
            (root / CONVENTIONS).unlink()
            driven = FIXTURE_A.split("\n").index("/* How a thing is driven. */") + 1
            found = reference_with(a_path, FIXTURE_A.replace("/* How a thing is driven. */",
                                                             "/* How the tokio engine drives a thing. */"))
            expect("an engine's name and the core's word for it in a package comment are findings at their line",
                   has(found, f"zext/a.h:{driven}: says 'tokio'") and has(found, f"zext/a.h:{driven}: says 'engine'")
                   and len(found) == 2, found)
            put(a_path, FIXTURE_A.replace("/* How a thing is driven. */", "/* How a Rust thing is driven. */"))
            expect("--check exits 1 on such a comment", run(["--check"], root, sink, sink) == 1)
            put(a_path, FIXTURE_A)
            found = reference_with(a_path, FIXTURE_A.replace(
                "#define ZEXT_DRIVE_TWO ((zext_drive_t)1)",
                '#define ZEXT_DRIVE_TWO ((zext_drive_t)1)\n#define ZEXT_ENGINE_TWO ((zext_drive_t)2) /* two */\n'
                '#define ZEXT_DRIVE_MODULE "sce" /* a module */'))
            expect("a word of an identifier and a string literal of a package header are findings",
                   has(found, "zext/a.h:", "says 'ENGINE'") and has(found, "zext/a.h:", "says 'sce'")
                   and len(found) == 2, found)
            found = reference_with(a_path, FIXTURE_A.replace(
                "/* How a thing is driven. */", "/* How a thing is driven, with switch-engines, trusted. */"))
            expect("a capability whose name spells an implementation word, and a longer word, are no finding",
                   found == [], found)
            found = reference_with(a_path, FIXTURE_A.replace(
                "/* How a thing is driven. */", "/* How a thing is driven, as in every other\n * library: at its max\n * faces. */"))
            expect("words of an implementation a comment breaks over two lines are findings",
                   has(found, f"zext/a.h:{driven}: says 'every other library'")
                   and has(found, f"zext/a.h:{driven + 1}: says 'max faces'") and len(found) == 2, found)

            said = 'fn say() {\n    warn!("the engine\\\n        said so");\n}\n'
            library, log = root / CRATES / "pico", "src/log.rs"
            put(library / "Cargo.toml", f'[package]\nname = "{LIBRARY}"\n\n[features]\nmore = ["dep:wz-more", "wz-more/some"]\n\n'
                                        '[dependencies]\nwz-more = { workspace = true, optional = true }\n\n'
                                        '[dev-dependencies]\nwz-tried = { path = "../tried" }\n')
            put(library / "src" / "lib.rs", 'mod log;\n#[cfg(test)]\nmod tests;\n#[cfg(feature = "more")]\nmod more;\n')
            for module in ("tests", "more"):
                put(library / "src" / f"{module}.rs", "")
            put(root / CRATES / "more" / "Cargo.toml", '[package]\nname = "wz-more"\n\n[features]\nsome = []\nother = []\n')
            put(root / CRATES / "more" / "src" / "lib.rs",
                '#[cfg(feature = "some")]\npub mod some;\n#[cfg(feature = "other")]\npub mod other;\n')
            put(root / CRATES / "tried" / "Cargo.toml", '[package]\nname = "wz-tried"\n')
            put(root / WORKSPACE_MANIFEST, '[workspace.package]\nversion = "9.8.7"\n\n'
                                           '[workspace.dependencies]\nwz-more = { path = "more" }\n')

            def logged(path: str, text: str) -> list[str]:
                held = (root / CRATES / path).read_text(encoding="utf-8") if (root / CRATES / path).is_file() else ""
                put(root / CRATES / path, held + text)
                got = log_vocabulary_findings(root)
                put(root / CRATES / path, held)
                return got

            why = next(why for _, word, why in shipped_names.implementation_words("engine") if word == "engine")
            expect("a word of the implementation in a text the library's log says is a finding at the text's line",
                   logged(f"pico/{log}", said) == [f"crates/pico/{log}:2: says 'engine', "
                                                   f"{shipped_names.IMPLEMENTATION_WORD_KIND}: {why}"],
                   logged(f"pico/{log}", said))
            expect("a phrase a text's wrap breaks is read whole",
                   has(logged(f"pico/{log}", 'const A: &str = "in every other \\\n    library";\n'),
                       f"{log}:1: says 'every other library'"))
            for path in ("pico/src/more.rs", "more/src/some.rs"):
                expect(f"what a feature of the library brings is read: {path}", len(logged(path, said)) == 1, logged(path, said))
            for path in ("pico/src/tests.rs", "more/src/other.rs", "tried/src/lib.rs"):
                expect(f"what no build of the library says is not read: {path}", logged(path, said) == [], logged(path, said))
            for text in ('fn a() {\n    assert!(b, "the engine {}", c(1));\n}\n', "// the engine's own\n", 'const A: &str = "engine";\n',
                         '#[doc = "the engine is"]\nfn a() {}\n', 'fn a() {\n    warn!("of {engine} here");\n}\n',
                         f"#[cfg(test)]\nmod tests {{\n{said}}}\n"):
                expect(f"what the library tells no one is not read: {text!r}", logged(f"pico/{log}", text) == [],
                       logged(f"pico/{log}", text))
            put(library / log, said)
            expect("--check exits 1 on such a text", run(["--check"], root, sink, sink) == 1)
            put(library / log, "")
            put(library / "Cargo.toml", f'[package]\nname = "{LIBRARY}"\n\n[features]\nmore = ["dep:wz-gone"]\n')
            expect("a manifest whose features are not read is a finding",
                   has(log_vocabulary_findings(root), "crates/pico/Cargo.toml", "features are not read"))
            for held in (library, root / CRATES / "more", root / CRATES / "tried"):
                shutil.rmtree(held)
            put(root / WORKSPACE_MANIFEST, '[workspace.package]\nversion = "9.8.7"\n')

            demo = root / EXAMPLES / "demo.c"
            demo_text = demo.read_text(encoding="utf-8")
            found = reference_with(demo, demo_text + "/* Written in Rust. */\n")
            expect("a comment of an example a package holds is a finding at its line",
                   has(found, f"{EXAMPLES.as_posix()}/{demo.name}:{demo_text.count(chr(10)) + 1}: says 'Rust'")
                   and len(found) == 1, found)
            c_path = root / abi_register.CAPI_C.headers / "c.h"
            found = reference_with(c_path, FIXTURE_C_HEADER.replace("library. */", "library, on the coop engine. */"))
            expect("a comment of a header of the zenoh-c ABI's library is a finding",
                   has(found, f"{c_path.name}:", "says 'coop'") and has(found, f"{c_path.name}:", "says 'engine'")
                   and len(found) == 2, found)
            schema = root / CATALOG_SCHEMA
            found = reference_with(schema, '{"title": "Message catalog", "description": "Read by the coop engine"}\n')
            expect("a configuration document a package carries is read as a header is",
                   has(found, f"{CATALOG_SCHEMA.as_posix()}:1: says 'coop'")
                   and has(found, f"{CATALOG_SCHEMA.as_posix()}:1: says 'engine'") and len(found) == 2, found)
            found = reference_with(demo, demo_text + "/* Its open does it so (src/net/open.c). */\n")
            expect("a file of a library's sources an example names is a finding",
                   has(found, f"{demo.name}:", "says 'src/net/open.c'") and len(found) == 1, found)
            found = reference_with(demo, demo_text + "/* The hosted runs build it, as tests/c/x.c shows. */\n")
            expect("a word of the core's verification an example says is a finding at its line",
                   has(found, f"{EXAMPLES.as_posix()}/{demo.name}:{demo_text.count(chr(10)) + 1}: says 'hosted runs', "
                       f"{shipped_names.VERIFICATION_WORD_KIND}")
                   and has(found, f"{demo.name}:", "says 'tests/c/x.c'") and len(found) == 2, found)
            found = reference_with(a_path, FIXTURE_A.replace(
                "/* How a thing is driven. */", "/* How a thing is driven, past the link-history-gate, a lane. */"))
            expect("a capability or a lane of the library whose name spells a verification word is no finding",
                   found == [], found)
            sample = root / CONTRACT_TEXTS[-1]
            sample.parent.mkdir(parents=True, exist_ok=True)
            put(sample, "{}\n")
            found = reference_with(sample, "// A catalog for the tests of the reader.\n{}\n")
            expect("the catalog sample a package carries is read as an example is",
                   has(found, f"{CONTRACT_TEXTS[-1].as_posix()}:1: says 'the tests'") and len(found) == 1, found)
            sample.unlink()
            found = reference_with(root / BUNDLES, json.dumps({"bundles": [{"id": "x", "package": "wz-x"},
                                                                          {"id": "z", "package": "wz-z"}]}))
            expect("a bundle whose package no crate is is a finding, not a header left unread",
                   has(found, "deploy/offline-build.json:", "'wz-z'", "no crate of crates/") and len(found) == 1, found)
            found = reference_with(root / BUNDLES, '{"firmware": []}')
            expect("a declaration with no bundles is a finding",
                   has(found, "deploy/offline-build.json: no list of bundles") and len(found) == 1, found)
        finally:
            sink.close()

    for failure in failures:
        print(failure)
    print(f"capi_manual selftest: {passed} passed, {len(failures)} failed")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    return run(argv, show=git_show)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
