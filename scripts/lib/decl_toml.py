#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the TOML of this tree's declarations, read on the floor python.

`tomllib` is stdlib from python 3.11 and the hosted floor is 3.10. `_read_toml` says which shapes of TOML it
reads: those the tree writes. wz_config.py --selftest holds it.

It imports nothing of the tree, so a program that reads one declaration (a landing's derive, whose key is what
it reads) is not made again for a change to the generator of another (wz_config.py).

A program that needs one table or one line of a file others change all day reads it by `read_part`, which gives it
that text alone and says so to an audit: such a program is asked again where that text changed and not where the
rest of the file did (changed_gate_selftests.py)."""

from __future__ import annotations

import functools
import json
import os
import pathlib
import pickle
import re
import sys

#: The audit event of a read of part of a file: the file's absolute path and the pattern of the part.
PART_READ = "wz.read-part"


def part_of_text(text: str, pattern: str) -> str:
    """The part of `text` the pattern names: all it finds, line by line (`re.MULTILINE`), in the text's order."""
    return "\n".join(found.group() for found in re.finditer(pattern, text, re.MULTILINE))


def read_part(path: pathlib.Path, pattern: str) -> str:
    """The part of the file at `path` that `pattern` names (`part_of_text`), the read announced as one of that part."""
    sys.audit(PART_READ, os.path.abspath(path), pattern)
    return part_of_text(path.read_text(encoding="utf-8"), pattern)


#: The platform of bx.toml this tree's runs are (bx RFC 0002, section 7): every lane is a Linux run.
BX_PLATFORM = "linux"


def bx_tools(doc: dict) -> dict:
    """The tool tables of a read bx.toml, by name: the Linux platform's (`[platform.linux.tools.<name>]`) in the
    form of platform tables, the top level's (`[tools.<name>]`) in the shorthand, which is that one platform."""
    if "platform" in doc:
        return ((doc.get("platform") or {}).get(BX_PLATFORM) or {}).get("tools") or {}
    return doc.get("tools") or {}


def tool_table_text(text: str, name: str) -> str | None:
    """The lines of bx.toml's text that are the tool `name`'s table, its header to the next one (`bx_tools`'s
    place in either form), or None when the file declares no such tool."""
    lines = text.splitlines()
    for header in (f"[platform.{BX_PLATFORM}.tools.{name}]", f"[tools.{name}]"):
        if header in lines:
            start = lines.index(header)
            end = next((i for i in range(start + 1, len(lines)) if lines[i].startswith("[")), len(lines))
            return "\n".join(lines[start:end])
    return None


def tool_table_part(name: str) -> str:
    """The pattern of the part of bx.toml `tool_table_text` reads for the tool `name` (`read_part`)."""
    return rf"^\[(?:platform\.{BX_PLATFORM}\.)?tools\.{re.escape(name)}\](?:\n(?!\[).*)*"


def tool_entry(text: str, name: str) -> dict | None:
    """The tool `name`'s table of bx.toml's text (`tool_table_text`), read with `read_decl_toml`, or None when
    the file declares no such tool. Only the table's own lines are read: the rest of the file has shapes this
    reader refuses, and no other table bears on the tool."""
    table = tool_table_text(text, name)
    return None if table is None else bx_tools(read_decl_toml(table))[name]


# A key of a table header as the reader takes it: bare, or quoted with no escape in it.
TOML_HEADER_KEY = r"[A-Za-z0-9_-]+|'[^'\n]*'|\"[^\"\\\n]*\""


def _header_key(written: str) -> str:
    """The key a header names: a quoted one without its quotes."""
    return written[1:-1] if written[:1] in ("'", '"') else written


_INLINE_KEY = re.compile(r"\s*([A-Za-z0-9_-]+)\s*=\s*")
_INLINE_STRING = re.compile(r'"(?:[^"\\\n]|\\.)*"')
_INLINE_INTEGER = re.compile(r"-?[0-9]+(?![0-9A-Za-z_.:+-])")
_INLINE_BOOLEAN = re.compile(r"(?:true|false)(?![A-Za-z0-9_-])")


def _inline_value(text: str, at: int, number: int) -> tuple[object, int]:
    """The value of `text` that starts at `at` past any blank, of the shapes an inline table holds
    (`read_decl_toml`), and where it ends: a basic string, an integer, a boolean, an inline table
    of bare keys, each once, to such values, or an array of such values, the last comma there or
    not."""
    at = len(text) - len(text[at:].lstrip())
    if text.startswith("{", at):
        table: dict = {}
        at = len(text) - len(text[at + 1:].lstrip())
        if text.startswith("}", at):
            return table, at + 1
        while True:
            key = _INLINE_KEY.match(text, at)
            if key is None:
                raise ValueError(f"line {number}: an inline table's key is bare: {text[at:]!r}")
            if key.group(1) in table:
                raise ValueError(f"line {number}: key `{key.group(1)}` of an inline table is set twice")
            table[key.group(1)], at = _inline_value(text, key.end(), number)
            at = len(text) - len(text[at:].lstrip())
            if text.startswith(",", at):
                at += 1
                continue
            if text.startswith("}", at):
                return table, at + 1
            raise ValueError(f"line {number}: an inline table's entries are parted by commas and it "
                             f"closes on its line: {text[at:]!r}")
    if text.startswith("[", at):
        items: list = []
        at += 1
        while True:
            at = len(text) - len(text[at:].lstrip())
            if text.startswith("]", at):
                return items, at + 1
            item, at = _inline_value(text, at, number)
            items.append(item)
            at = len(text) - len(text[at:].lstrip())
            if text.startswith(",", at):
                at += 1
            elif not text.startswith("]", at):
                raise ValueError(f"line {number}: an array's elements are parted by commas and it "
                                 f"closes on its line: {text[at:]!r}")
    for shape, read in ((_INLINE_STRING, json.loads), (_INLINE_INTEGER, int),
                        (_INLINE_BOOLEAN, lambda word: word == "true")):
        found = shape.match(text, at)
        if found:
            return read(found.group(0)), found.end()
    raise ValueError(f"line {number}: not a string, an integer, a boolean, an inline table or an "
                     f"array: {text[at:]!r}")


def _inline_line(rest: str, number: int) -> object:
    """The value `rest`, the whole of what follows a key's `=` on line `number`: an inline table
    or an array of inline tables (`_inline_value`), nothing after it."""
    value, end = _inline_value(rest, 0, number)
    if rest[end:].strip():
        raise ValueError(f"line {number}: something follows an inline value: {rest[end:].strip()!r}")
    return value


#: How many texts `read_decl_toml` keeps the reading of: more than a run over one tree asks again and
#: again (the declaration, the registers and their pending records), and few enough that one over
#: many commits holds little.
TOML_TEXTS_KEPT = 64


@functools.lru_cache(maxsize=TOML_TEXTS_KEPT)
def _toml_read(text: str) -> bytes:
    """`_read_toml` of `text`, as bytes a caller's copy is made from."""
    return pickle.dumps(_read_toml(text), pickle.HIGHEST_PROTOCOL)


def read_decl_toml(text: str) -> dict:
    """The TOML of `text` (`_read_toml`), a copy of the caller's own: one text is read once a process
    however many ask, since one run resolves many builds from one declaration."""
    return pickle.loads(_toml_read(text))


def _read_toml(text: str) -> dict:
    """The declaration file's TOML, read without `tomllib`.

    `tomllib` is stdlib from python 3.11 and the hosted floor is 3.10, so importing it died in
    Layer C0 on the first hosted run of the reader this one grew from. The declaration uses one
    small shape and this reads exactly that: `[table]` and `[[array of tables]]` headers, and
    `[array.table]`, a table of the last element of an array of tables opened before it (a
    profile's `[profile.policies]`), or of a table, which it defines when nothing has, as TOML
    does (a cargo configuration's `[target.<triple>]`), and so on for a header of more keys, each
    key before the last a table it defines when nothing has (a cargo configuration's
    `[profile.<name>.package.<crate>]`); a header's key bare, or quoted with no
    escape in it (`[target.'cfg(unix)']`), the quotes not part of it; `key = value` on ONE
    line, the value a string, an integer, a boolean, an array of strings or a non-empty array of
    integers (a limit's `range`), or an inline table of bare keys, each once, to strings, integers,
    booleans, inline tables and arrays of them (a policy's `wire_codes`), or an array of such tables
    (an action's `sources` in bx.toml), each on its line; an
    array of strings that runs over lines, its strings parted by commas, as many to a line as the lines
    hold, the last comma there or not, whether its first string is on the line of its `[` or after it
    (a Cargo.lock's `dependencies`, which `derived_merge.py` reads with this, or bx.toml's
    `[land.merge.<name>] paths`, which `merge_keeps_parents_gate.py` reads); a `'''`
    literal string whose lines run to the closing `'''` (the newline right after the opening
    delimiter is not part of it, as TOML says), or one closed on the line it opens (`'''text'''`,
    with no `'''` inside); a one-line literal string `'...'` with no `'` in it (a regular
    expression of bx.toml, `kconfig_tool_prefix`); `#` comments on lines of their own. Anything else is refused by line
    number rather than skipped, so the file cannot grow a shape this reader silently drops.
    `--selftest` holds it to `tomllib` wherever the interpreter has one.

    It is the repository's one reader of TOML for a script that runs on the floor interpreter:
    a ledger round's descriptor (`round_descriptor.py`) and the cargo configuration files a size
    case names (`capability_cost_gate.read_config_tables`) are read with it too.
    """
    root: dict = {}
    table = root
    lines = text.splitlines()
    number = 0
    while number < len(lines):
        raw = lines[number]
        number += 1
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        header = re.fullmatch(rf"\[\[({TOML_HEADER_KEY})\]\]|\[({TOML_HEADER_KEY})\]", line)
        if header:
            if header.group(1) is not None:
                name = _header_key(header.group(1))
                tables = root.setdefault(name, [])
                if not isinstance(tables, list):
                    raise ValueError(f"line {number}: `[[{name}]]` names a key set before it as "
                                     "no array of tables")
                table = {}
                tables.append(table)
            else:
                name = _header_key(header.group(2))
                table = root.setdefault(name, {})
                if not isinstance(table, dict):
                    raise ValueError(f"line {number}: `[{name}]` names a key set before it as "
                                     "no table")
            continue
        sub = re.fullmatch(rf"\[((?:{TOML_HEADER_KEY})(?:\.(?:{TOML_HEADER_KEY}))+)\]", line)
        if sub:
            keys = [_header_key(key) for key in re.findall(TOML_HEADER_KEY, sub.group(1))]
            owner = root
            for depth, key in enumerate(keys[:-1]):
                node = owner.setdefault(key, {})
                if isinstance(node, list):
                    node = node[-1] if node else None
                if not isinstance(node, dict):
                    raise ValueError(f"line {number}: `[{'.'.join(keys)}]` names a value at "
                                     f"`{'.'.join(keys[:depth + 1])}`, not a table or an array of tables")
                owner = node
            child = keys[-1]
            if child in owner:
                raise ValueError(f"line {number}: `{child}` of `{'.'.join(keys[:-1])}` is set twice")
            table = owner[child] = {}
            continue
        pair = re.fullmatch(r"([A-Za-z0-9_-]+)\s*=\s*(.+)", line)
        if not pair:
            raise ValueError(f"line {number}: not a shape this reader knows: {line!r}")
        key, rest = pair.group(1), pair.group(2)
        if rest == "'''":
            start = number
            body: list[str] = []
            while number < len(lines) and lines[number] != "'''":
                body.append(lines[number])
                number += 1
            if number == len(lines):
                raise ValueError(f"line {start}: a ''' string is never closed")
            number += 1
            value: object = "\n".join(body) + "\n"
        elif re.fullmatch(r"'''(?:(?!''').)*'''", rest):
            value = rest[3:-3]
        elif rest.startswith("'''"):
            raise ValueError(f"line {number}: a ''' string opens a line of its own")
        elif re.fullmatch(r"'[^'\n]*'", rest):
            value = rest[1:-1]
        elif rest.startswith("{") or re.match(r"\[\s*\{", rest):
            # An inline table on one line (a policy's `wire_codes`), or an array of them (bx.toml's
            # `sources` of an action).
            value = _inline_line(rest, number)
        else:
            try:
                value = json.loads(rest)
            except ValueError:
                if not rest.startswith("["):
                    raise ValueError(
                        f"line {number}: value is not a one-line string, integer, boolean or array"
                    ) from None
                value, number = _string_array_lines(lines, number, rest[1:])
            # `true` and `false` are spelled alike in TOML and JSON; a bool is an int to Python, so it
            # is named first and on purpose.
            if not (
                isinstance(value, (bool, str, int))
                or (isinstance(value, list) and all(isinstance(x, str) for x in value))
                or (isinstance(value, list) and value
                    and all(isinstance(x, int) and not isinstance(x, bool) for x in value))
            ):
                raise ValueError(f"line {number}: value is not a string, integer, boolean, string "
                                 "array or integer array")
        if key in table:
            raise ValueError(f"line {number}: key `{key}` is set twice")
        table[key] = value
    return root


_ARRAY_STRING = re.compile(r'\s*("(?:[^"\\\n]|\\.)*")\s*(,?)')


def _string_array_lines(lines: list[str], opened: int, first: str) -> tuple[list[str], int]:
    """The strings of the array whose `[` opens on line `opened` (1-based), `first` being what
    follows the `[` there, and the line of the `]` that closes it: strings parted by commas, as
    many to a line as the lines hold, the last comma there or not."""
    items: list[str] = []
    parted = True
    for number in range(opened, len(lines) + 1):
        text = (first if number == opened else lines[number - 1]).strip()
        at = 0
        while at < len(text):
            if text[at] == "]":
                if text[at + 1:].strip():
                    raise ValueError(f"line {number}: something follows the `]` that closes an array: "
                                     f"{text[at + 1:].strip()!r}")
                return items, number
            m = _ARRAY_STRING.match(text, at)
            if m is None:
                raise ValueError(f"line {number}: an element of an array that runs over lines is a "
                                 f"string: {text[at:]!r}")
            if not parted:
                raise ValueError(f"line {number}: no comma parts this element from the one before it")
            item = json.loads(m.group(1))
            if not isinstance(item, str):
                raise ValueError(f"line {number}: an element of an array that runs over lines is a string")
            items.append(item)
            parted = m.group(2) == ","
            at = m.end()
            while at < len(text) and text[at].isspace():
                at += 1
    raise ValueError(f"line {opened}: an array that runs over lines is never closed")
