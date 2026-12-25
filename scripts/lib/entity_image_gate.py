#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the packaged image, entity by entity: which layers hold each
entity's code against the layers zenoh-pico holds it in, what each of the five axes spends, where
bytes moved from one entity to another, and whether the bodies a structural step says it deleted
are gone from the image of the code that carries it.

    entity_image_gate.py --check        the verdict and the refusals of the readings of this
                                        checkout (READINGS): a red row per entity and per axis
                                        against TABLE, and what is refused; non-zero while any row
                                        is red or anything is refused
    entity_image_gate.py --refuse       the refusals alone: non-zero only when something is
                                        refused (what a landing may hold an item to)
    entity_image_gate.py --classify FILE
                                        every body of one explain reading as (entity, layer, axis)
                                        rows, the totals, and the bytes the classifier could not
                                        place
    entity_image_gate.py --selftest     every rule on synthetic readings

## Why

A structural step names the bodies it deletes and the size register files it, but nothing read the
image to see that the bodies went and that the entity they belonged to is now held in fewer places.
A step could delete two bodies and grow a third by as much, the bytes moving from one entity to
another, and an entity could stay spread over the door, the engine, the core and the runtime while
every step said it was collapsing. This holds the packaged image to zenoh-pico's shape of each
entity, read off the image, not off the source; who holds an entity's state in the source is
fact_owner_gate's (the holders of each entity, from the syn graph), not this gate's.

## The readings

The gate builds nothing. It reads what scripts/size-explain.sh writes (size_ledger_gate.py
--explain --lines), as products under `artifact("target/size-ledger")` (artifact_root.py: the
checkout's target/, or `$WZ_ARTIFACT_ROOT/target/`): the explain report of each case,
`explain-<case>.json`, and the printed report with every body's bytes by file and line,
`explain-lines.txt` there or at `artifact("target/sz/explain-lines.txt")`, where the script
leaves it (run with the pattern `.`, so every body is listed); and the same of the item's base,
when the measurement made them, under `base/`. A case with no lines is read from its report alone,
the bytes of a body its owners' lists do not name placed by rule (below) and said.

A reading proves which code it is of: its `measured.code_tree` is size_ledger_gate.code_tree of
the commit measured, the tree less the readings and the prose (CODE_TREE_EXCLUDED there), so a
reading committed beside the code, or a document, leaves it as it was; the gate asks the same
function of this checkout's HEAD and judges a reading only when the two are one and the reading's
tree had no change not committed (`measured.changed`). A reading written before the field is
judged by the code tree of the commit it names, when this clone holds that commit and the commit's
tree is the one it names.

## The classifier

The one classifier of a body; docs/size/steps/one-owner.md sections 3.1 and 3.6 state its rules in
prose and this is them as code. A row is one body's bytes of one owner and one source file: exact
from the lines; from the report alone, exact where the owner's list names the body, the rest of the
body's bytes going to the largest of its owners the lists do not name (the report lists at most
twenty bodies an owner), which the totals report as placed by rule.

- **Layer.** wz: the crate of the row's owner (LAYERS); zenoh-pico: the directory of its file,
  read as the part of zenoh-pico's shape it is (PICO_PARTS).
- **Entity.** The codec area is the entity `codec`; a row whose owner is a row-storage module
  (CONTAINER_MODULES, zenoh-pico's `collections`) or whose area is the heap is `containers`;
  else the first entity of ENTITIES one of whose words starts a word of the row's text (wz: the
  name without generic arguments, the owner module and the source file; zenoh-pico: the function
  and its file); else the first of SOURCE_ENTITIES whose word starts a word of the owner module or
  the file alone (the module or file a body's code is written in, where its name says nothing);
  else `language` where LANGUAGE finds the text; else `other`, the unclassified.
- **Axis.** The first of: the areas `language`, `heap`, `keyexpr` and the two areas of bytes
  no owner placed are not assigned; the codec area is axis 4; a door's body is axis 1 where it
  keeps an entity's record (DOOR_RECORD), else axis 3; a body that builds a second form of a value
  (SECOND_FORM) is axis 3; a body of the read's turn, its waits or its deadlines (DRIVE) is axis 2;
  a wz body that admits, refuses or undoes (REFUSAL) is axis 5 (zenoh-pico keeps those lines inside
  the owner's body, so it has none); else the size register's family of the body (`family_of`):
  DRIVE_FAMILIES axis 2, WIRE_FAMILIES axis 4, ENTITY_FAMILIES axis 1, any other not assigned.

Names are read by pattern, so a row can sit one entity or one axis off; the totals are the
reading's to the byte. The check prints the unclassified and the placed-by-rule bytes of each case
and the twenty bodies that hold the most of them.

## The verdict (red, not refusing)

zenoh-pico's shape of an entity is the parts of it that hold FLOOR bytes or more of it: its doors
(src/api), its owner (src/net and src/session), its drive (src/transport, src/link, src/runtime),
its platform (src/system), the rest. A wz layer is read as the part it stands for (SHAPE: the door
as the doors, the core as the owner, the engine and the runtime as the drive, the platform as the
platform). Per case, an entity is GREEN when the wz layers that hold FLOOR bytes or more of it are
no more than zenoh-pico's parts that do, and each part's wz bytes are at most zenoh-pico's bytes of
it plus the wz-only features TABLE names for that entity and part (`[[allow]]`); RED otherwise,
with the layers and the parts over. The entities that are no entity of the protocol (NOT_HELD) are
judged by their bytes alone. Per axis, a count of its own, GREEN when the count and the bytes are
at most TABLE's targets, zenoh-pico's:

- axis 1: its bytes alone (who holds an entity's state is the source gate's);
- axis 2: the bodies of the drive, the read loops, their waits and timers;
- axis 3: the door's bodies that only map one type to another;
- axis 4: the bodies that dispatch around the codec (axis 4 outside the codec area);
- axis 5: the bodies that refuse or undo after a write (target 0).

With the base's readings, each entity's change is split in two: the bytes that moved, code of one
owner module counted in this entity in one reading and in another entity in the other (`moved`,
in less out, with the largest moves named), and the rest, its own (`own`).

TABLE is committed: per case, zenoh-pico's pin, each entity's zenoh-pico parts with their bytes
and the most wz layers it may be held in, each axis's targets, and the wz-only features. Its
targets are zenoh-pico's figures of a reading, by this classifier; a row the table lacks is refused
with the row to commit, and a target that is not the reading's zenoh-pico figure under the same pin
is refused, so the targets stay zenoh-pico's.

## The refusals

1. a reading that is not of this checkout's code (above, "The readings"): a claim is judged on the
   image of the code that makes it or not at all;
2. a body a step deletes still in the image: for every name in the `deletes` of each step this
   tree's pending records file (deploy/size-steps/pending/*.toml, the step's file under
   deploy/size-steps/register), the bytes of the bodies it names and, with the lines, the bytes
   the reading gives the lines of its definition in the source of the commit measured (a function's
   body, or a type's definition and every `impl` of it: "The claims") are 0, so a function
   inlined into another, which has no symbol of its own, is judged by its lines;
3. with the base's readings, a wz body of FLOOR bytes or more that no base reading holds and that
   no pending step names in its `adds`; and, with or without them, a name in `adds` that has no
   bytes in any reading;
4. an entity held in more wz layers than TABLE gives it in that case: the count may not rise (a
   lower count is said, for TABLE to take);
5. a case TABLE has no row of, a reading of another zenoh-pico pin than TABLE's, and a target that
   is not the reading's zenoh-pico figure.

Bytes rising is not refused: a structural replacement's step may grow the image in between and is
judged when the replacement is complete (owner, 2026-12-17); it is red in the verdict.

## The claims

A name matches a body when its `::`-separated parts are consecutive parts of the body's path
(wz: generic arguments removed; `<A as B>::f` read as `A::f` and `B::f`; closures and shims
are part of the function that holds them) ending at the body's function, or, for a name that starts
with a type (an upper-case letter), anywhere: a type's methods and its trait methods are its bodies.
A name's definition is read from the Rust files the reading's lines name, at the commit measured:
for `f` or `m::f` every `fn f`, for `T::f` the `fn f` inside an `impl` or `trait`
whose header names `T`, for `T` its `struct`, `enum`, `union`, `type` or `trait` and
every `impl` of it; each from its first line to the line that closes it.
"""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from decl_toml import read_decl_toml  # noqa: E402  the floor interpreter's TOML reader
import size_register_gate as register_gate  # noqa: E402  the register: families, steps, pending records

ROOT = pathlib.Path(__file__).resolve().parents[2]
TABLE = pathlib.Path("deploy/entity_image.toml")
#: The bytes from which a layer holds an entity and a new body is one a step must name: below it a
#: body is a call's glue, and the classifier reads names, so it is a few bytes off either way.
FLOOR = 64
SIDES = ("wz", "pico")
UNCLASSIFIED_AREA = "(unclassified)"
UNATTRIBUTED_AREA = "(unattributed)"
#: The owner label of bytes no line and no frame places, as the report and the lines name it.
BY_SYMBOL = "(no source line, placed by its symbol)"
#: The prefix the build's paths carry for the checkout (build_normalization.py maps the tree there).
BUILD_ROOT = "/wz/"
LINES_NAME = "explain-lines.txt"

#: The layer of a wz row: the crate of its line (one-owner.md 3.1).
LAYERS = {
    "wz_capi_pico": "door", "wz_capi_port": "door",
    "wz_capi_coop": "engine",
    "wz_session_core": "core",
    "wz_runtime_coop": "runtime",
    "wz_runtime_posix": "platform", "wz_host_sync": "platform", "wz_platform": "platform",
    "wz_session_mcu": "platform",
}
WZ_LAYERS = ("door", "engine", "core", "runtime", "platform", "other")
#: zenoh-pico's shape: the part each directory of its source is, under src/ or include/zenoh-pico/.
PICO_PARTS = {"api": "doors", "net": "owner", "session": "owner", "transport": "drive",
              "link": "drive", "runtime": "drive", "system": "platform"}
PARTS = ("doors", "owner", "drive", "platform", "other")
#: The part of zenoh-pico's shape a wz layer stands for.
SHAPE = {"door": "doors", "core": "owner", "engine": "drive", "runtime": "drive", "platform": "platform",
         "other": "other"}
#: The modules that store rows for every entity, and zenoh-pico's directory that does.
CONTAINER_MODULES = frozenset((
    "slot_map", "bounded", "row_pool", "key_arena", "tx_buf", "byte_cells", "runtime_cell",
    "core", "alloc", "heapless", "wz_heap", "wz_own"))
PICO_CONTAINERS = "collections"
#: The entities in the order a row is given to the first that finds it, each by the words one of
#: which must start a word of the row's text (camel case and underscores split words; a word ending
#: in $ must be the whole word).
ENTITIES: tuple[tuple[str, tuple[str, ...]], ...] = (
    ("advanced", ("advanced",)),
    ("admin", ("admin",)),
    ("scout", ("scout", "hello")),
    ("connectivity", ("connectivity", "info")),
    ("interest", ("interest", "replay")),
    ("decl", ("declar", "undeclar", "regist", "unregist", "admission")),
    ("token", ("token", "liveliness")),
    ("query", ("get$", "querier", "quer", "repl")),
    ("publisher", ("put", "publish", "write", "filter", "matching")),
    ("subscriber", ("sample", "push", "hand", "subscri")),
    ("keyexpr", ("key", "resource", "canon", "resolve")),
    ("value", ("bytes", "encoding", "slice", "string", "str$", "text", "endpoint")),
    ("group", ("multicast", "group")),
    ("link", ("link", "face", "transport", "handshake", "lease", "read", "accept", "dial", "socket")),
    ("session", ("session", "open", "close", "arena", "region", "clock")),
)
#: The entities a module or a file is written for where the body's name says nothing: read after
#: ENTITIES and LANGUAGE, on the owner module and the source file alone.
SOURCE_ENTITIES: tuple[tuple[str, tuple[str, ...]], ...] = (
    ("query", ("selector", "time range")),
    ("publisher", ("pubsub", "send place", "send batch", "chain from")),
    ("subscriber", ("direct", "deliver")),
    ("connectivity", ("zid",)),
    ("admin", ("json",)),
    ("link", ("reach", "peer", "locator", "credential")),
    ("value", ("serde", "byte run", "ascii", "timestamp", "ntp", "atomic64")),
    ("link", ("sn$",)),
    ("system", ("net$", "interfaces", "os$", "unix", "platform", "sync", "thread", "time$", "system", "sleep")),
    ("value", ("serialization",)),
    ("containers", ("iobuf",)),
    ("language", ("checksum", "endianness", "pointers")),
    ("abi", ("ffi", "abi", "callbacks", "owned", "refusal", "lodge", "look up", "thin call", "image",
             "column")),
    ("session", ("engine$", "executor", "drive", "driver", "periodic", "deadline", "rows$", "runtime",
                 "seat", "config", "process")),
)
#: The entity of a crate written for one thing, where neither the name nor the module says it: the
#: last rule before the unclassified.
CRATE_ENTITIES = {
    "wz_host_sync": "system", "wz_runtime_posix": "system", "wz_platform": "system",
    "wz_cdylib_runtime": "system", "portable_atomic": "system", "sce_portable_bytes": "value",
    "wz_keyexpr_match": "keyexpr",
}
#: What the language gives (formatting, panics, drop glue, the C library's memory and string calls).
LANGUAGE = ("fmt", "panic", "mem", "str", "abort", "alloc", "malloc", "free", "libc", "stdlib", "ptr$",
            "drop glue", "drop in place")
#: What a row is given that no entity of the protocol is: judged by their bytes alone. `system` is
#: the platform's (sockets, threads, clocks, locks), `abi` the C door's own (handles, ownership,
#: callbacks, the image of the C types), neither an entity's.
NOT_HELD = ("codec", "containers", "system", "abi", "language", "other")
ENTITY_IDS = tuple(e for e, _ in ENTITIES) + NOT_HELD

UNASSIGNED_AREAS = frozenset(("language", "heap", "keyexpr", UNCLASSIFIED_AREA, UNATTRIBUTED_AREA))
DOOR_RECORD = ("declar", "undeclar", "open", "close", "drop", "handle", "place", "state")
SECOND_FORM = ("send parts", "sample parts", "get moved", "query marshal", "sample marshal",
               "chain writer", "keep copy", "bytes chain")
DRIVE = ("turn", "look", "walk", "pump", "wait", "deadline", "timer", "task", "keep alive", "keepalive")
REFUSAL = ("admit", "refus", "undo", "untell", "give back")
DRIVE_FAMILIES = frozenset(("read-turn", "tasks", "lease"))
WIRE_FAMILIES = frozenset(("publish-tx", "inbound", "payload"))
ENTITY_FAMILIES = frozenset((
    "declare", "matching", "multicast", "peers", "open-close", "transport", "links", "query",
    "interest-replay", "liveliness", "connectivity", "scouting", "advanced", "admin", "sieve"))
AXES = ("1", "2", "3", "4", "5")


def _words(text: str) -> str:
    """The text as lower-case words, each preceded by a space: camel case and every character that
    is not a letter or a digit part them."""
    text = re.sub(r"([a-z0-9])([A-Z])", r"\1 \2", text)
    text = re.sub(r"([A-Z]+)([A-Z][a-z])", r"\1 \2", text)
    return " " + " ".join(re.sub(r"[^a-z0-9]+", " ", text.lower()).split()) + " "


def _finds(words: str, needles: tuple[str, ...]) -> bool:
    """Whether a needle starts a word of 'words' (a $ at its end: is the whole word; a space inside
    it: consecutive words)."""
    for needle in needles:
        pattern = " " + needle[:-1] + " " if needle.endswith("$") else " " + needle
        if pattern in words:
            return True
    return False


def generic_key(name: str) -> str:
    import size_ledger_gate as ledger  # noqa: PLC0415 -- read only where a wz name is
    return ledger.generic_key(name)


def wz_layer(owner: str) -> str:
    return LAYERS.get(owner.split("::", 1)[0], "other")


def pico_part(owner: str) -> str:
    """The part of zenoh-pico's shape a file is (PICO_PARTS), by its directory."""
    parts = owner.split(" + ")[0].split("/")
    if parts[:2] == ["include", "zenoh-pico"]:
        parts = parts[2:]
    elif parts[:1] == ["src"]:
        parts = parts[1:]
    else:
        return "other"
    return PICO_PARTS.get(parts[0], "other") if parts else "other"


def repo_path(source: str) -> str | None:
    """A build's path of a source file as the tree's, or None for a file outside the tree."""
    return source[len(BUILD_ROOT):] if source.startswith(BUILD_ROOT) else None


#: A path's first segment: its crate, in a demangled name or a type's path inside one.
_CRATE = re.compile(r"(?:(?<=^)|(?<=[<\s&(,\[*]))[a-z_][a-z0-9_]*::")


def name_path(key: str) -> str:
    """A wz name less the crate of each path in it: a crate's name (wz_session_core) is no word of
    the entity a body is, so only modules, types and functions are read."""
    return _CRATE.sub("", key)


def module_file(source: str) -> str:
    """A wz source file as the module it is: its path under the crate's src/, the crate's
    directory left out as its name is (name_path)."""
    path = repo_path(source) or ""
    return path.split("/src/", 1)[1] if "/src/" in path else ""


def entity_of(side: str, area: str, key: str, owner: str, source: str = "") -> str:
    """The entity of one row (the module doc, "The classifier")."""
    if area == "codec":
        return "codec"
    if area == "heap":
        return "containers"
    if side == "wz":
        if CONTAINER_MODULES & set(owner.split("::")):
            return "containers"
    elif PICO_CONTAINERS in owner.split("/") or "/collections/" in source:
        return "containers"
    crate = owner.partition("::")[0]
    if side == "wz":
        key, owner, source = name_path(key), owner.partition("::")[2], module_file(source)
    else:
        source = ""
    words = _words(f"{key} {owner} {source}")
    for entity, needles in ENTITIES:
        if _finds(words, needles):
            return entity
    if _finds(_words(key), LANGUAGE) or (side == "pico" and crate.startswith("allocator/")):
        return "language"
    place = _words(f"{owner} {source}")
    for entity, needles in SOURCE_ENTITIES:
        if _finds(place, needles):
            return entity
    if side == "wz" and crate in CRATE_ENTITIES:
        return CRATE_ENTITIES[crate]
    if _finds(words, LANGUAGE):
        return "language"
    return "other"


def axis_of(side: str, area: str, key: str, family: str) -> str:
    """The axis of one row, "1" to "5", or "-<what>" where none is (the module doc)."""
    if area in UNASSIGNED_AREAS:
        return f"-{area}"
    if area == "codec":
        return "4"
    words = _words(key)
    if area == "doors":
        return "1" if _finds(words, DOOR_RECORD) else "3"
    if _finds(words, SECOND_FORM):
        return "3"
    if _finds(words, DRIVE):
        return "2"
    if side == "wz" and _finds(words, REFUSAL):
        return "5"
    if family in DRIVE_FAMILIES:
        return "2"
    if family in WIRE_FAMILIES:
        return "4"
    if family in ENTITY_FAMILIES:
        return "1"
    return f"-{family}"


@dataclass(frozen=True)
class Row:
    side: str
    area: str
    name: str
    key: str
    owner: str
    source: str
    line: int | None
    bytes: int
    exact: bool
    entity: str
    layer: str
    axis: str

    @property
    def part(self) -> str:
        return SHAPE[self.layer] if self.side == "wz" else self.layer


# ---- the lines -----------------------------------------------------------------------------------

LINES_CASE = re.compile(r"size-ledger: every row of these lists is at \S*explain-([A-Za-z0-9_.-]+)\.json")
LINES_SIDE = re.compile(r"^\s*size-ledger lines: (wz|pico): ")
LINES_BODY = re.compile(r"^ {4}\s*(\d+) B  (.+)$")
LINES_ROW = re.compile(r"^ {6}\s*(\d+)  (.+?)  (\S+):(\d+|-)(?:  \[(.+)\])?$")
LINES_NONE = re.compile(r"^ {6}\s*(\d+)  \(no source line or frame: by the body's symbols\)$")


def parse_lines(text: str) -> dict[str, dict[str, dict[str, list[tuple[str, str, int | None, int]]]]]:
    """The printed report of --explain --lines: by case, side and body name, the body's rows
    (owner, source file, line or None, bytes); the bytes of no source line or frame are the
    owner BY_SYMBOL's, of no file."""
    out: dict = {}
    case = side = name = None
    for line in text.splitlines():
        found = LINES_CASE.search(line)
        if found:
            case, side, name = found.group(1), None, None
            continue
        found = LINES_SIDE.match(line)
        if found and case is not None:
            side, name = found.group(1), None
            out.setdefault(case, {}).setdefault(side, {})
            continue
        if side is None:
            continue
        found = LINES_BODY.match(line)
        if found:
            name = found.group(2)
            out[case][side].setdefault(name, [])
            continue
        if name is None:
            continue
        found = LINES_NONE.match(line)
        if found:
            out[case][side][name].append((BY_SYMBOL, "", None, int(found.group(1))))
            continue
        found = LINES_ROW.match(line)
        if found:
            out[case][side][name].append((found.group(2), found.group(3),
                                          None if found.group(4) == "-" else int(found.group(4)),
                                          int(found.group(1))))
    return out


def split_rows(sides: dict) -> list[tuple[str, str, int, bool]]:
    """One area's bodies of one side as (name, owner, bytes, exact) rows from the report alone: a
    body's bytes of an owner where the owner's list names it, the rest of the body's bytes to the
    largest owner of it that no list names (or, all being named, to its largest)."""
    known: dict[tuple[str, str], int] = {}
    for owner in sides.get("owners", []):
        for held in owner.get("symbols", []):
            pair = (held["symbol"], owner["owner"])
            known[pair] = known.get(pair, 0) + held["bytes"]
    bodies: dict[str, list] = {}
    for body in sides.get("symbols", []):
        entry = bodies.setdefault(body["name"], [0, []])
        entry[0] += body["bytes"]
        for owner in body["owner"].split(" + ") if body["owner"] else ["(no owner)"]:
            if owner not in entry[1]:
                entry[1].append(owner)
    rows: list[tuple[str, str, int, bool]] = []
    for name, (size, owners) in bodies.items():
        placed = 0
        for owner in owners:
            if (name, owner) in known:
                rows.append((name, owner, known[(name, owner)], True))
                placed += known[(name, owner)]
        rest = size - placed
        if rest:
            unnamed = [o for o in owners if (name, o) not in known] or owners
            rows.append((name, unnamed[0], rest, False))
    return rows


def raw_rows(report: dict, lines: dict | None) -> tuple[list[tuple], list[str]]:
    """Every (side, area, name, owner, source, line, bytes, exact) of a case: from its lines where
    they list the body, each row in the area whose bodies of that name hold its owner; else from
    the report (`split_rows`). What does not agree is said: a body the lines give other bytes
    than the report."""
    out: list[tuple] = []
    said: list[str] = []
    for side in SIDES:
        listed = (lines or {}).get(side, {})
        areas_of: dict[str, dict[str, int]] = {}
        owners_in: dict[tuple[str, str], set[str]] = {}
        for area, sides in report["areas"].items():
            for body in sides.get(side, {}).get("symbols", []):
                sizes = areas_of.setdefault(body["name"], {})
                sizes[area] = sizes.get(area, 0) + body["bytes"]
                owners_in.setdefault((body["name"], area), set()).update(body["owner"].split(" + "))
        uneven = 0
        for name, sizes in areas_of.items():
            rows = listed.get(name)
            if rows is None or sum(r[3] for r in rows) != sum(sizes.values()):
                uneven += rows is not None
                continue
            largest = max(sizes, key=lambda a: (sizes[a], a))
            for owner, source, line, size in rows:
                area = next((a for a in sorted(sizes) if owner in owners_in[(name, a)]), largest)
                out.append((side, area, name, owner, source, line, size, True))
            sizes.clear()
        if uneven:
            said.append(f"{side}: {uneven} bod(ies) the lines give other bytes than the report: read "
                        "from the report")
        for area, sides in report["areas"].items():
            if side not in sides:
                continue
            left = {n for n, s in areas_of.items() if s}
            part = {"symbols": [b for b in sides[side].get("symbols", []) if b["name"] in left],
                    "owners": sides[side].get("owners", [])}
            for name, owner, size, exact in split_rows(part):
                out.append((side, area, name, owner, "", None, size, exact))
    return out, said


def symbol_owner(key: str) -> str:
    """The module a wz body's name is in: the owner of its bytes that no line and no frame places
    (the lines give them "by the body's symbols"), its first path less its types and function."""
    path = re.split(r"[<>\s]", key.lstrip("<"), maxsplit=1)[0].split("::")
    modules = []
    for part in path:
        if not part or not (part[0].islower() or part[0] == "_"):
            break
        modules.append(part)
    if len(modules) == len(path):
        modules.pop()
    return "::".join(modules) or BY_SYMBOL


def classify(report: dict, families: list[dict], lines: dict | None = None) -> tuple[list[Row], list[str]]:
    """Every row of a case, classified, and what its reading of the lines said."""
    raw, said = raw_rows(report, lines)
    out: list[Row] = []
    keys: dict[str, str] = {}
    fams: dict[tuple[str, str, str], str] = {}
    for side, area, name, owner, source, line, size, exact in raw:
        if side == "wz" and owner == BY_SYMBOL:
            owner = symbol_owner(generic_key(name))
        if side == "wz":
            if name not in keys:
                keys[name] = generic_key(name)
            key = keys[name]
        else:
            key = name
        fam_key = (side, area, name)
        if fam_key not in fams:
            fams[fam_key] = (register_gate.family_of(families, side, area, name)
                             if area not in UNASSIGNED_AREAS and area != "codec" else "")
        layer = wz_layer(owner) if side == "wz" else pico_part(owner)
        out.append(Row(side, area, name, key, owner, source, line, size, exact,
                       entity_of(side, area, key, owner, source), layer,
                       axis_of(side, area, key, fams[fam_key])))
    return out, said


@dataclass
class Figures:
    """A case's figures: per side and entity, the bytes by layer (wz) or part (zenoh-pico) and by
    part; per side and axis the bytes and the axis's count; per wz owner module the bytes of each
    entity (what `moved` reads)."""
    by_layer: dict
    by_part: dict
    axis_bytes: dict
    axis_count: dict
    by_owner: dict


def figures(rows: list[Row]) -> Figures:
    by_layer: dict = {s: {} for s in SIDES}
    by_part: dict = {s: {} for s in SIDES}
    axis_bytes: dict = {s: {a: 0 for a in AXES} for s in SIDES}
    bodies: dict = {s: {a: set() for a in AXES} for s in SIDES}
    by_owner: dict = {}
    for row in rows:
        layers = by_layer[row.side].setdefault(row.entity, {})
        layers[row.layer] = layers.get(row.layer, 0) + row.bytes
        parts = by_part[row.side].setdefault(row.entity, {})
        parts[row.part] = parts.get(row.part, 0) + row.bytes
        if row.side == "wz":
            held = by_owner.setdefault(row.owner, {})
            held[row.entity] = held.get(row.entity, 0) + row.bytes
        if row.axis in AXES:
            axis_bytes[row.side][row.axis] += row.bytes
            counted = (row.axis in ("2", "5")
                       or (row.axis == "3" and row.area == "doors")
                       or (row.axis == "4" and row.area != "codec"))
            if counted:
                bodies[row.side][row.axis].add(row.key)
    axis_count = {s: {a: len(bodies[s][a]) for a in AXES} for s in SIDES}
    return Figures(by_layer, by_part, axis_bytes, axis_count, by_owner)


def holding(sizes: dict) -> dict:
    """The layers or parts that hold an entity: FLOOR bytes of it or more."""
    return {k: v for k, v in sorted(sizes.items()) if v >= FLOOR}


def measured_rows(case: str, fig: Figures) -> tuple[list[dict], list[dict]]:
    """A case's entity and axis rows as one reading gives them."""
    entities = []
    for entity in ENTITY_IDS:
        wz = fig.by_layer["wz"].get(entity, {})
        pico = fig.by_part["pico"].get(entity, {})
        if not wz and not pico:
            continue
        entities.append({"case": case, "entity": entity, "wz": sum(wz.values()), "pico": sum(pico.values()),
                         "layers": holding(wz), "wz_parts": dict(fig.by_part["wz"].get(entity, {})),
                         "pico_parts": {p: pico[p] for p in PARTS if pico.get(p)}})
    axes = [{"case": case, "axis": int(axis), "wz": fig.axis_bytes["wz"][axis],
             "count": 0 if axis == "1" else fig.axis_count["wz"][axis],
             "pico": 0 if axis == "5" else fig.axis_bytes["pico"][axis],
             "pico_count": 0 if axis in ("1", "5") else fig.axis_count["pico"][axis]} for axis in AXES]
    return entities, axes


def over_parts(row: dict, allowed: dict[str, int]) -> dict[str, tuple[int, int]]:
    """The parts where an entity's wz bytes pass zenoh-pico's plus the features TABLE allows there:
    each with the two figures."""
    out = {}
    for part, size in sorted(row["wz_parts"].items()):
        limit = row["pico_parts"].get(part, 0) + allowed.get(part, 0)
        if size >= FLOOR and size > limit:
            out[part] = (size, limit)
    return out


def entity_red(row: dict, allowed: dict[str, int]) -> bool:
    """RED: held in more wz layers than zenoh-pico's parts, or a part over (the module doc); an
    entity of NOT_HELD by its bytes alone."""
    if row["entity"] in NOT_HELD:
        return row["wz"] > row["pico"] + sum(allowed.values())
    return len(row["layers"]) > max(len(holding(row["pico_parts"])), 1) or bool(over_parts(row, allowed))


def axis_red(row: dict, target: int, target_count: int) -> bool:
    return row["count"] > target_count or row["wz"] > target


def moved(base: Figures, tip: Figures) -> tuple[dict[str, int], list[tuple[str, str, str, int]]]:
    """The bytes that moved between entities from base to tip: per wz owner module, the bytes one
    entity lost and another gained, paired largest with largest; each entity's in less out, and the
    moves (from, to, owner, bytes)."""
    net: dict[str, int] = {}
    moves: list[tuple[str, str, str, int]] = []
    for owner in sorted(set(base.by_owner) | set(tip.by_owner)):
        was, now = base.by_owner.get(owner, {}), tip.by_owner.get(owner, {})
        change = {e: now.get(e, 0) - was.get(e, 0) for e in set(was) | set(now)}
        lost = sorted(((-d, e) for e, d in change.items() if d < 0), reverse=True)
        won = sorted(((d, e) for e, d in change.items() if d > 0), reverse=True)
        lost_left = [[size, e] for size, e in lost]
        won_left = [[size, e] for size, e in won]
        i = j = 0
        while i < len(lost_left) and j < len(won_left):
            size = min(lost_left[i][0], won_left[j][0])
            source, target = lost_left[i][1], won_left[j][1]
            moves.append((source, target, owner, size))
            net[source] = net.get(source, 0) - size
            net[target] = net.get(target, 0) + size
            lost_left[i][0] -= size
            won_left[j][0] -= size
            i += lost_left[i][0] == 0
            j += won_left[j][0] == 0
    return net, moves


# ---- the table -----------------------------------------------------------------------------------

def table_text(pin: str, entities: list[dict], axes: list[dict]) -> str:
    """TOML rows of TABLE for measured rows: what a lacking row is refused with, to commit."""
    out: list[str] = []
    for row in entities:
        parts = ", ".join(json.dumps(f"{p}={s}") for p, s in row["pico_parts"].items())
        out += ["[[entity]]", f"case = {json.dumps(row['case'])}", f"entity = {json.dumps(row['entity'])}",
                f"pin = {json.dumps(pin)}", f"target = {row['pico']}", f"parts = [{parts}]",
                f"layers = {max(len(row['layers']), 1)}", ""]
    for row in axes:
        out += ["[[axis]]", f"case = {json.dumps(row['case'])}", f"axis = {row['axis']}", f"pin = {json.dumps(pin)}",
                f"target = {row['pico']}", f"target_count = {row['pico_count']}", ""]
    return "\n".join(out)


def read_table(text: str) -> dict:
    tables = read_decl_toml(text)
    for kind in ("entity", "axis", "allow"):
        tables.setdefault(kind, [])
    return tables


def allowances(table: dict, case: str, entity: str) -> dict[str, int]:
    """The bytes TABLE's wz-only features add to an entity's parts in a case."""
    out: dict[str, int] = {}
    for row in table["allow"]:
        if row["case"] == case and row["entity"] == entity:
            out[row["part"]] = out.get(row["part"], 0) + row["bytes"]
    return out


def parts_text(parts: dict) -> str:
    return " ".join(f"{k}={v}" for k, v in parts.items()) or "-"


# ---- the claims ----------------------------------------------------------------------------------

def _paths(key: str) -> list[list[str]]:
    """The paths a body's name is read as (the module doc, "The claims")."""
    key = re.sub(r"::\{[^}]*\}", "", key)
    found = re.fullmatch(r"<(.+?)(?: as (.+))?>::(.+)", key)
    heads = [key] if found is None else [f"{found.group(1)}::{found.group(3)}"] + (
        [f"{found.group(2)}::{found.group(3)}"] if found.group(2) else [])
    return [[part for part in re.split(r"::|[<>]", head) if part] for head in heads]


def matches(claim: str, key: str) -> bool:
    want = [part for part in claim.split("::") if part]
    anywhere = want[0][:1].isupper()
    for path in _paths(key):
        for start in range(len(path) - len(want) + 1):
            if path[start:start + len(want)] == want and (anywhere or start + len(want) == len(path)):
                return True
    return False


def symbol_bytes(claim: str, report: dict) -> int:
    """A claimed name's wz bytes in a report, by the bodies it names."""
    return sum(body["bytes"] for sides in report["areas"].values()
               for body in sides.get("wz", {}).get("symbols", []) if matches(claim, generic_key(body["name"])))


_NOISE = re.compile(r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])\'|//.*$')
_FN = re.compile(r'^(\s*)(?:pub(?:\s*\([^)]*\))?\s+)?(?:default\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?'
                 r'(?:extern\s+"[^"]*"\s+)?fn\s+(\w+)')
_HOLDER = re.compile(r"^(\s*)(?:pub(?:\s*\([^)]*\))?\s+)?(?:unsafe\s+)?(impl|trait)\b")
_ITEM = re.compile(r"^\s*(?:pub(?:\s*\([^)]*\))?\s+)?(?:struct|enum|union|type|trait)\s+(\w+)\b")


def block_end(lines: list[str], start: int) -> int:
    """The index of the line that closes the item opening at 'start': its braces balanced, or its
    ';' where it opens none."""
    depth, opened = 0, False
    for at in range(start, len(lines)):
        for ch in _NOISE.sub("", lines[at]):
            if ch == "{":
                depth, opened = depth + 1, True
            elif ch == "}":
                depth -= 1
            elif ch == ";" and not opened:
                return at
        if opened and depth <= 0:
            return at
    return len(lines) - 1


def _header(lines: list[str], start: int) -> str:
    """An item's header: its lines from 'start' to its first brace or ';'."""
    out = []
    for at in range(start, min(start + 12, len(lines))):
        text = _NOISE.sub("", lines[at])
        out.append(text.split("{")[0])
        if "{" in text or ";" in text:
            break
    return " ".join(out)


def _self_type(header: str) -> str:
    """What an impl header implements for: the type after `for`, else after the generics."""
    rest = header.split(" for ", 1)[1] if " for " in header else re.sub(r"^\s*(?:unsafe\s+)?impl\s*", "", header)
    if " for " not in header and rest.startswith("<"):
        depth = 0
        for at, ch in enumerate(rest):
            depth += (ch == "<") - (ch == ">")
            if depth == 0:
                rest = rest[at + 1:]
                break
    return rest.strip()


def definitions(text: str, claim: str) -> list[tuple[int, int]]:
    """The 1-based line ranges that define a claimed name in one Rust file (the module doc, "The
    claims")."""
    lines = text.splitlines()
    parts = [p for p in claim.split("::") if p]
    last, holder = parts[-1], (parts[-2] if len(parts) > 1 and parts[-2][:1].isupper() else None)
    word = re.compile(rf"\b{re.escape(last)}\b")
    found: list[tuple[int, int]] = []
    if last[:1].isupper():
        for at, line in enumerate(lines):
            item = _ITEM.match(line)
            if item and item.group(1) == last:
                found.append((at + 1, block_end(lines, at) + 1))
            elif _HOLDER.match(line) and _HOLDER.match(line).group(2) == "impl":
                if re.match(rf"(?:[\w:]+::)?{re.escape(last)}\b", _self_type(_header(lines, at))):
                    found.append((at + 1, block_end(lines, at) + 1))
        return found
    for at, line in enumerate(lines):
        fn = _FN.match(line)
        if not fn or fn.group(2) != last:
            continue
        if holder is not None:
            indent = len(fn.group(1))
            inside = None
            for up in range(at - 1, -1, -1):
                held = _HOLDER.match(lines[up])
                if held and len(held.group(1)) < indent:
                    inside = up
                    break
            if inside is None or block_end(lines, inside) < at or not re.search(
                    rf"\b{re.escape(holder)}\b", _header(lines, inside)):
                continue
        if word.search(line):
            found.append((at + 1, block_end(lines, at) + 1))
    return found


def line_bytes(claim: str, wz_lines: dict, source_at) -> tuple[int, list[str]]:
    """The bytes a reading's lines give the lines that define a claimed name in the source the
    reading was measured from ('source_at(path)' gives a file's text), and the ranges, as
    `path:first-last`."""
    rows_by_file: dict[str, list[tuple[int, int]]] = {}
    for rows in wz_lines.values():
        for _owner, source, line, size in rows:
            path = repo_path(source)
            if path and path.endswith(".rs") and line is not None:
                rows_by_file.setdefault(path, []).append((line, size))
    parts = [p for p in claim.split("::") if p]
    module = parts[-2] if len(parts) > 1 and not parts[-2][:1].isupper() else None
    total, ranges = 0, []
    for path in sorted(rows_by_file):
        if module is not None and module not in re.sub(r"(?:/mod)?\.rs$", "", path).split("/")[-1:]:
            continue
        text = source_at(path)
        if text is None:
            continue
        for first, last in definitions(text, claim):
            ranges.append(f"{path}:{first}-{last}")
            total += sum(size for line, size in rows_by_file[path] if first <= line <= last)
    return total, ranges


def pending_claims(root: pathlib.Path) -> tuple[list[str], list[str], list[str], list[str]]:
    """The steps the pending records under 'root' file, their deletes and their adds, and what does
    not read."""
    text, found = register_gate.compose(register_gate.disk(root))
    register, problems = register_gate.parse(text) if text is not None and not found else (None, [])
    if register is None:
        return [], [], [], found + problems
    steps = {s["id"]: s for s in register.all("step")}
    records, bad = register_gate.read_pending(root)
    ids: list[str] = []
    deletes: list[str] = []
    adds: list[str] = []
    for path, record in records:
        step = steps.get(record["step"])
        if step is None:
            bad.append(f"{path.relative_to(root).as_posix()}: {record['step']!r} is no step of the register")
            continue
        ids.append(step["id"])
        deletes += [d for d in step.get("deletes", []) if d not in deletes]
        adds += [a for a in step.get("adds", []) if a not in adds]
    return ids, deletes, adds, bad


def new_bodies(reports: list[dict], base: list[dict]) -> dict[str, int]:
    """The wz bodies of FLOOR bytes or more in a report that no base report holds, by name, with
    their largest bytes in one case."""
    held = {generic_key(b["name"]) for r in base for s in r["areas"].values()
            for b in s.get("wz", {}).get("symbols", [])}
    found: dict[str, int] = {}
    for report in reports:
        sizes: dict[str, int] = {}
        for sides in report["areas"].values():
            for body in sides.get("wz", {}).get("symbols", []):
                key = generic_key(body["name"])
                if key not in held:
                    sizes[key] = sizes.get(key, 0) + body["bytes"]
        for key, size in sizes.items():
            if size >= FLOOR:
                found[key] = max(found.get(key, 0), size)
    return found


# ---- the readings and the judgment ---------------------------------------------------------------

@dataclass
class Reading:
    """One case's reading: its report, its lines (by side and body) or None, its rows classified,
    their figures, and what reading them said."""
    case: str
    report: dict
    lines: dict | None
    rows: list[Row]
    fig: Figures
    said: list[str]


def read_case(case: str, report: dict, lines: dict | None, families: list[dict]) -> Reading:
    rows, said = classify(report, families, lines)
    return Reading(case, report, lines, rows, figures(rows), said)


def readings_dir() -> pathlib.Path:
    import artifact_root  # noqa: PLC0415 -- the one rule of where a product is
    return artifact_root.artifact("target/size-ledger")


def load_readings(place: pathlib.Path, families: list[dict], lines_at: list[pathlib.Path]) -> dict[str, Reading]:
    """The readings at 'place': each explain-<case>.json with its lines from the first of
    'lines_at' that is a file, by case."""
    lines_text = next((p.read_text(encoding="utf-8") for p in lines_at if p.is_file()), "")
    lines = parse_lines(lines_text)
    out: dict[str, Reading] = {}
    for path in sorted(place.glob("explain-*.json")):
        report = json.loads(path.read_text(encoding="utf-8"))
        out[report["case"]] = read_case(report["case"], report, lines.get(report["case"]), families)
    return out


def code_tree_of(root: pathlib.Path, rev: str) -> str | None:
    import size_ledger_gate as ledger  # noqa: PLC0415 -- the one function of the code tree
    return ledger.code_tree(root, rev)


def reading_code_tree(root: pathlib.Path, measured: dict) -> str | None:
    """The code tree a reading names: its own, or, for a reading written before it, the code tree
    of the commit it names where that commit's tree is the tree it names."""
    if measured.get("code_tree"):
        return str(measured["code_tree"])
    commit = measured.get("commit")
    if not commit:
        return None
    done = subprocess.run(["git", "-C", str(root), "rev-parse", f"{commit}^{{tree}}"], capture_output=True,
                          text=True)
    if done.returncode != 0 or done.stdout.strip() != measured.get("tree"):
        return None
    return code_tree_of(root, str(commit))


def source_reader(root: pathlib.Path, commit: str | None):
    """A file's text at 'commit' (git show), each read once; None for a file it does not hold."""
    held: dict[str, str | None] = {}

    def read(path: str) -> str | None:
        if path not in held:
            done = subprocess.run(["git", "-C", str(root), "show", f"{commit}:{path}"], capture_output=True)
            held[path] = done.stdout.decode("utf-8", "replace") if commit and done.returncode == 0 else None
        return held[path]
    return read


def _dash(value: int | None) -> str:
    return "-" if value is None else str(value)


def judge_claims(readings: dict[str, Reading], base: dict[str, Reading] | None, deletes: list[str],
                 sources) -> tuple[list[str], list[str], list[str]]:
    """The table lines, the refusals and what is said of each claimed deletion ('sources(reading)'
    gives the file reader of the source a reading was measured from)."""
    lines = ["  deleted name                    case                         base sym  base lines  "
             "sym  lines  verdict  definition"] if deletes else []
    refused: list[str] = []
    said: list[str] = []
    for claim in deletes:
        for case, now in sorted(readings.items()):
            was = (base or {}).get(case)
            sym = symbol_bytes(claim, now.report)
            at, ranges = line_bytes(claim, (now.lines or {}).get("wz", {}), sources(now)) if now.lines else (0, [])
            was_sym = symbol_bytes(claim, was.report) if was else None
            was_at, was_ranges = (line_bytes(claim, (was.lines or {}).get("wz", {}), sources(was))
                                  if was is not None and was.lines else (None, []))
            gone = sym == 0 and at == 0
            if not gone:
                refused.append(f"deleted {claim!r} is still in the image of {case}: {sym} B of its bodies, "
                               f"{at} B of its definition's lines ({', '.join(ranges) or 'none'})")
            if now.lines is None:
                said.append(f"{case}: no lines read: {claim!r} judged by its bodies alone, not where it "
                            "was inlined")
            if was is not None and was_at is not None and not was_ranges:
                said.append(f"{case}: {claim!r} has no definition in the source the base was measured "
                            "from: the image cannot show its deletion")
            verdict = "STILL" if not gone else ("GONE" if was_sym or was_at else "NOTHING")
            lines.append(f"  {claim:<31} {case:<28} {_dash(was_sym):>8}  {_dash(was_at):>10}  {sym:>3}  {at:>5}"
                         f"  {verdict:<7}  {', '.join(was_ranges or ranges) or '-'}")
    return lines, refused, said


def residual_lines(reading: Reading) -> list[str]:
    """The bytes the classifier did not place (entity `other`) and the bytes placed by rule, their
    share of the wz image, and the twenty bodies that hold the most of them."""
    wz = [r for r in reading.rows if r.side == "wz"]
    total = sum(r.bytes for r in wz)
    other = sum(r.bytes for r in wz if r.entity == "other")
    rule = sum(r.bytes for r in wz if not r.exact)
    both = sum(r.bytes for r in wz if r.entity == "other" or not r.exact)
    held: dict[str, list] = {}
    for r in wz:
        if r.entity == "other" or not r.exact:
            entry = held.setdefault(r.key, [0, {}])
            entry[0] += r.bytes
            entry[1][r.owner] = entry[1].get(r.owner, 0) + r.bytes
    share = 100.0 * both / total if total else 0.0
    lines = [f"-- {reading.case}: wz {total} B; unclassified {other} B, placed by rule {rule} B; together "
             f"{both} B, {share:.2f}% of the image; the twenty bodies holding the most of it:"]
    for key, (size, owners) in sorted(held.items(), key=lambda kv: (-kv[1][0], kv[0]))[:20]:
        owner = max(owners, key=lambda o: (owners[o], o))
        lines.append(f"   {size:>7}  {key[:110]}  [{owner}]")
    return lines


def judge(readings: dict[str, Reading], code: str, tree_of, sources, deletes: list[str], adds: list[str],
          table: dict, base: dict[str, Reading] | None = None) -> tuple[list[str], list[str], list[str], int]:
    """The verdict lines, what is refused, what is only said, and the count of red rows (the module
    doc, "The verdict" and "The refusals"): 'tree_of(measured)' is the code tree a reading names
    (reading_code_tree), 'sources(reading)' the reader of the source it was measured from."""
    lines: list[str] = []
    refused: list[str] = []
    said: list[str] = []
    red = 0
    for case, reading in sorted(readings.items()):
        measured = reading.report.get("measured") or {}
        named = tree_of(measured)
        if named is None or named != code:
            refused.append(f"{case}: the reading is of code tree {named} (commit {measured.get('commit')}), "
                           f"not of this checkout's code tree {code}")
        elif measured.get("changed") is not False:
            refused.append(f"{case}: the reading was measured on a tree with changes not committed")
        said += [f"{case}: {s}" for s in reading.said]
        if reading.lines is None:
            said.append(f"{case}: no lines read: bodies the report's lists do not name placed by rule, and "
                        f"the targets of {TABLE.as_posix()} not compared (they are of a reading with lines)")
    claim_lines, claim_refused, claim_said = judge_claims(readings, base, deletes, sources)
    refused += claim_refused
    said += claim_said
    for claim in adds:
        sizes = {case: symbol_bytes(claim, r.report) for case, r in readings.items()}
        if not any(sizes.values()):
            refused.append(f"new {claim!r} has no bytes in any reading: the name finds no body")
        else:
            said.append(f"new {claim!r}: " + ", ".join(f"{c} {s} B" for c, s in sorted(sizes.items())))
    if base is None:
        said.append("no reading of the base: new bodies and moves not read")
    else:
        made = new_bodies([r.report for r in readings.values()], [r.report for r in base.values()])
        said.append(f"{len(made)} wz bod(ies) of {FLOOR} B or more that no base reading holds")
        for key, size in sorted(made.items()):
            if not any(matches(claim, key) for claim in adds):
                refused.append(f"new body {key!r} ({size} B) is named by no pending step's adds")
    for case, reading in sorted(readings.items()):
        entities, axes = measured_rows(case, reading.fig)
        pin = str(reading.report.get("pin"))
        held_rows = {r["entity"]: r for r in table["entity"] if r["case"] == case}
        axis_rows = {r["axis"]: r for r in table["axis"] if r["case"] == case}
        lacking_e = [r for r in entities if r["entity"] not in held_rows]
        lacking_a = [r for r in axes if r["axis"] not in axis_rows]
        if lacking_e or lacking_a:
            refused.append(f"{case}: {TABLE.as_posix()} lacks {len(lacking_e) + len(lacking_a)} row(s); "
                           "as this reading gives them:\n" + table_text(pin, lacking_e, lacking_a))
        was = (base or {}).get(case)
        net, moves = moved(was.fig, reading.fig) if was is not None else ({}, [])
        before = {r["entity"]: r["wz"] for r in measured_rows(case, was.fig)[0]} if was is not None else {}
        lines.append(f"== {case} (commit {str(reading.report['measured'].get('commit'))[:12]}, zenoh-pico {pin})"
                     + (f", against the base {str(was.report['measured'].get('commit'))[:12]}" if was else ""))
        lines.append("  entity        verdict       wz     pico      over  layers wz/pico  parts over (wz/limit)"
                     + ("     delta    moved      own" if was else "") + "  | wz by layer | zenoh-pico by part")
        for row in entities:
            want = held_rows.get(row["entity"])
            allowed = allowances(table, case, row["entity"])
            if want is not None:
                stated = [f"{p}={s}" for p, s in row["pico_parts"].items()]
                if reading.lines is None:
                    pass
                elif want.get("pin") != pin:
                    refused.append(f"{case}: {row['entity']}: TABLE's targets are of zenoh-pico {want.get('pin')}, "
                                   f"the reading's of {pin}")
                elif (want["target"], list(want.get("parts", []))) != (row["pico"], stated):
                    refused.append(f"{case}: {row['entity']}: target {want['target']} {want.get('parts')} is not "
                                   f"zenoh-pico's {row['pico']} {stated} in this reading")
                if len(row["layers"]) > want["layers"]:
                    refused.append(f"{case}: {row['entity']} is held in {len(row['layers'])} wz layers "
                                   f"({parts_text(row['layers'])}), at most {want['layers']} in {TABLE.as_posix()}")
                elif max(len(row["layers"]), 1) < want["layers"]:
                    said.append(f"{case}: {row['entity']} is held in {len(row['layers'])} wz layer(s), "
                                f"{want['layers']} in {TABLE.as_posix()}: lower its row")
            bad = entity_red(row, allowed)
            red += bad
            over = over_parts(row, allowed) if row["entity"] not in NOT_HELD else {}
            pico_held = len(holding(row["pico_parts"]))
            change = ""
            if was is not None:
                delta = row["wz"] - before.get(row["entity"], 0)
                shift = net.get(row["entity"], 0)
                change = f"  {delta:>+8} {shift:>+8} {delta - shift:>+8}"
            lines.append(f"  {row['entity']:<13} {'RED  ' if bad else 'GREEN'}   {row['wz']:>8} {row['pico']:>8} "
                         f"{row['wz'] - row['pico']:>+9}  {len(row['layers']):>6}/{pico_held:<6}  "
                         f"{' '.join(f'{p}={a}/{b}' for p, (a, b) in over.items()) or '-':<22}{change}"
                         f"  | {parts_text(row['layers'])} | {parts_text(row['pico_parts'])}")
        if moves:
            paired: dict[tuple[str, str], list] = {}
            for source, target, owner, size in moves:
                entry = paired.setdefault((source, target), [0, {}])
                entry[0] += size
                entry[1][owner] = entry[1].get(owner, 0) + size
            lines.append("  moved between entities (from -> to, bytes, the owner module that moved most):")
            for (source, target), (size, owners) in sorted(paired.items(), key=lambda kv: -kv[1][0])[:12]:
                top = max(owners, key=lambda o: (owners[o], o))
                lines.append(f"    {source} -> {target}  {size} B  ({top} {owners[top]} B)")
        lines.append("  axis  verdict       wz   target      over  count  target count")
        for row in axes:
            want = axis_rows.get(row["axis"])
            if want is not None and reading.lines is not None and want.get("pin") == pin and (
                    want["target"], want["target_count"]) != (
                    row["pico"], row["pico_count"]):
                refused.append(f"{case}: axis {row['axis']}: targets {want['target']} B, {want['target_count']} "
                               f"are not zenoh-pico's {row['pico']} B, {row['pico_count']} in this reading")
            target, count = ((row["pico"], row["pico_count"]) if want is None
                             else (want["target"], want["target_count"]))
            bad = axis_red(row, target, count)
            red += bad
            lines.append(f"  {row['axis']:<5} {'RED  ' if bad else 'GREEN'}   {row['wz']:>8} {target:>8} "
                         f"{row['wz'] - target:>+9}  {row['count']:>5}  {count:>5}")
        lines += residual_lines(reading)
    lines += claim_lines
    return lines, refused, said, red


# ---- the commands --------------------------------------------------------------------------------

def families_at(root: pathlib.Path) -> list[dict]:
    text, found = register_gate.compose(register_gate.disk(root))
    register, problems = register_gate.parse(text) if text is not None and not found else (None, [])
    if register is None:
        raise SystemExit("  entity-image: the size register does not read: " + "; ".join(found + problems))
    return register.all("family")


def classify_lines(reading: Reading) -> list[str]:
    fig = reading.fig
    measured = reading.report.get("measured") or {}
    lines = [f"== {reading.case} commit {measured.get('commit')} code tree {measured.get('code_tree')}"]
    for side, places in (("wz", WZ_LAYERS), ("pico", PARTS)):
        lines.append(f"-- {side}: entity | " + " | ".join(places) + " | total")
        for entity in ENTITY_IDS:
            got = fig.by_layer[side].get(entity)
            if got:
                lines.append(f"  {entity:<13} " + " ".join(f"{got.get(p, 0):>7}" for p in places)
                             + f" {sum(got.values()):>8}")
    lines.append("-- axes: axis | wz bytes | wz count | pico bytes | pico count")
    for axis in AXES:
        lines.append(f"  {axis}  {fig.axis_bytes['wz'][axis]:>8} {fig.axis_count['wz'][axis]:>5} "
                     f"{fig.axis_bytes['pico'][axis]:>8} {fig.axis_count['pico'][axis]:>5}")
    return lines + residual_lines(reading)


def run(root: pathlib.Path, refusing_only: bool) -> int:
    place = readings_dir()
    families = families_at(root)
    readings = load_readings(place, families, [place / LINES_NAME, place.parent / "sz" / LINES_NAME]) \
        if place.is_dir() else {}
    if not readings:
        print(f"  entity-image: no explain reading under {place}: scripts/size-explain.sh writes them",
              file=sys.stderr)
        return 1
    code = code_tree_of(root, "HEAD")
    if code is None:
        print("  entity-image: git gives no code tree of HEAD", file=sys.stderr)
        return 1
    table_path = root / TABLE
    table = read_table(table_path.read_text(encoding="utf-8")) if table_path.is_file() else read_table("")
    steps, deletes, adds, bad = pending_claims(root)
    base_place = place / "base"
    base = load_readings(base_place, families, [base_place / LINES_NAME]) if base_place.is_dir() else {}
    readers: dict = {}

    def sources(reading: Reading):
        commit = (reading.report.get("measured") or {}).get("commit")
        if commit not in readers:
            readers[commit] = source_reader(root, commit)
        return readers[commit]

    lines, refused, said, red = judge(readings, code, lambda measured: reading_code_tree(root, measured), sources,
                                      deletes, adds, table, base or None)
    refused = bad + refused
    if not refusing_only:
        print("\n".join(lines))
    print(f"  entity-image: readings {', '.join(sorted(readings))} under {place}"
          + (f", base {', '.join(sorted(base))}" if base else "")
          + f"; steps pending: {', '.join(steps) or 'none'}")
    for line in said:
        print(f"  entity-image: {line}")
    for line in refused:
        print(f"  entity-image REFUSED: {line}", file=sys.stderr)
    if not refusing_only:
        print(f"  entity-image: {red} red row(s), {len(refused)} refused")
    return 1 if refused or (red and not refusing_only) else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv in (["--check"], ["--refuse"]):
        return run(ROOT, argv == ["--refuse"])
    if len(argv) == 2 and argv[0] == "--classify":
        report = json.loads(pathlib.Path(argv[1]).read_text(encoding="utf-8"))
        print("\n".join(classify_lines(read_case(report["case"], report, None, families_at(ROOT)))))
        return 0
    print(__doc__.split("## Why")[0], file=sys.stderr)
    return 2


# ---- the selftest --------------------------------------------------------------------------------

FAMILIES = [
    {"id": "read-turn", "areas": ["sessions", "transport", "driver"], "wz": ["StreamFlow::receive"], "pico": []},
    {"id": "declare", "areas": ["sessions", "transport", "driver"], "wz": ["declare"], "pico": ["declare"]},
    {"id": "rest", "areas": ["sessions", "transport", "driver", "doors"], "wz": [], "pico": []},
]


def body(name: str, size: int, owners: list[str]) -> dict:
    return {"bytes": size, "aliases": 0, "owner": " + ".join(owners), "name": name}


def report_of(code: str, areas: dict, case: str = "pico-client-coop-nostd", commit: str = "c" * 40) -> dict:
    """A synthetic explain report: 'areas' maps an area to its wz and zenoh-pico bodies."""
    out: dict = {"case": case, "pin": "p1", "areas": {},
                 "measured": {"commit": commit, "tree": "t" * 40, "code_tree": code, "changed": False}}
    for area, sides in areas.items():
        out["areas"][area] = {}
        for side in SIDES:
            bodies = sides.get(side, [])
            owners: dict[str, list] = {}
            for b in bodies:
                owners.setdefault(b["owner"].split(" + ")[0], []).append({"symbol": b["name"], "bytes": b["bytes"]})
            out["areas"][area][side] = {"symbols": bodies, "owners": [
                {"owner": o, "bytes": sum(s["bytes"] for s in syms), "symbols": syms} for o, syms in owners.items()]}
    return out


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool) -> None:
        print(f"  {'ok' if ok else 'FAIL'}: {what}")
        if not ok:
            failures.append(what)

    # The classifier, on the bodies one-owner.md 3.6 names for each axis.
    expect("a declaration row of the engine is the declaration's, axis 1 by its family",
           entity_of("wz", "sessions", "<wz_capi_coop::engine::Session>::declare_row", "wz_capi_coop::engine") == "decl"
           and axis_of("wz", "sessions", "<wz_capi_coop::engine::Session>::declare_row", "declare") == "1")
    expect("the session's place in the door is axis 1, a door that only maps a call axis 3",
           axis_of("wz", "doors", "wz_capi_pico::session::place_session", "rest") == "1"
           and axis_of("wz", "doors", "wz_capi_pico::query::order_get", "rest") == "3")
    expect("a second form of a value is axis 3",
           axis_of("wz", "sessions", "<wz_capi_coop::send::ChainWriter>::write_all", "rest") == "3")
    expect("the read's turn, its waits and its looks are axis 2, and a body of the read-turn family",
           all(axis_of("wz", "sessions", k, "rest") == "2" for k in (
               "<wz_capi_coop::engine::Session>::seat_wait", "<wz_session_core::SessionState>::look",
               "<wz_capi_coop::engine::Session>::session_turn", "<wz_capi_coop::engine::Session>::pump"))
           and axis_of("wz", "transport", "<wz_runtime_coop::StreamFlow>::receive", "read-turn") == "2"
           and axis_of("pico", "transport", "_zp_unicast_read_task_fn", "rest") == "2")
    expect("admitting, refusing and undoing are axis 5, on the wz side alone",
           axis_of("wz", "sessions", "<wz_session_core::SessionTables>::admit_listener", "declare") == "5"
           and axis_of("wz", "sessions", "<wz_session_core::SessionState as LinkPlan>::port_refused", "rest") == "5"
           and axis_of("pico", "sessions", "_z_undo_thing", "rest") == "-rest")
    expect("the codec area is the codec entity and axis 4; language, heap and keyexpr have no axis",
           entity_of("wz", "codec", "lend_view", "wz_codecs::x") == "codec" and axis_of("wz", "codec", "x", "") == "4"
           and [axis_of("wz", a, "x", "") for a in ("language", "heap", "keyexpr")]
           == ["-language", "-heap", "-keyexpr"])
    expect("a row of a row-storage module is the containers', whatever its body",
           entity_of("wz", "sessions", "<wz_capi_coop::engine::Session>::declare_row",
                     "wz_session_core::slot_map") == "containers"
           and entity_of("pico", "sessions", "_z_list_push", "src/collections/list.c") == "containers")
    expect("the first entity in order wins, a word must start the match, and nothing found is other",
           entity_of("pico", "doors", "ze_declare_advanced_subscriber", "src/api/advanced_subscriber.c") == "advanced"
           and entity_of("wz", "sessions", "wz_x::thread_output", "wz_x") == "other"
           and entity_of("wz", "sessions", "wz_x::frobnicate", "wz_x") == "other")
    # Red if a crate's name is read as words: wz_session_core would make every body of the core a
    # session's, and its directory under crates/ the same.
    expect("a crate's name is no word of the entity: in the name, the owner and the file",
           entity_of("wz", "sessions", "<wz_session_core::Tables as wz_session_core::Walk>::frobnicate",
                     "wz_session_core::tables", "/wz/crates/wz-session-core/src/tables.rs") == "other"
           and entity_of("wz", "sessions", "wz_session_core::session::frobnicate", "wz_session_core::session") == "session")
    expect("the source file is read too: a body of no telling name in a file that names its entity",
           entity_of("wz", "sessions", "wz_x::frobnicate", "wz_x", "/wz/crates/x/src/subscriber.rs") == "subscriber")
    expect("layers: a crate gives a wz row's, a directory a zenoh-pico row's part",
           [wz_layer(o) for o in ("wz_capi_pico::x", "wz_capi_coop::engine", "wz_session_core::s",
                                  "wz_runtime_coop::f", "wz_host_sync::raw", "wz_codecs::c")]
           == ["door", "engine", "core", "runtime", "platform", "other"]
           and [pico_part(o) for o in ("src/api/api.c", "src/net/session.c", "include/zenoh-pico/session/utils.h",
                                       "src/transport/unicast.c", "src/link/link.c", "src/system/unix/a.c",
                                       "src/protocol/codec.c", "allocator/libc/stdlib")]
           == ["doors", "owner", "owner", "drive", "drive", "platform", "other", "other"])
    area = {"symbols": [body("f", 100, ["a::x", "b::y", "c::z"])],
            "owners": [{"owner": "b::y", "bytes": 30, "symbols": [{"symbol": "f", "bytes": 30}]}]}
    expect("bytes no line places are the module of the body's own name",
           [symbol_owner(k) for k in ("<wz_session_core::send_place::PlaceState>::chain_from",
                                      "wz_ext_pubsub::pico_time_range::parse", "<impl Foo>::x", "_z_x")]
           == ["wz_session_core::send_place", "wz_ext_pubsub::pico_time_range", BY_SYMBOL, BY_SYMBOL])
    expect("from the report alone, a body's bytes split by its owners, the rest to the largest unnamed one",
           sorted(split_rows(area)) == [("f", "a::x", 70, False), ("f", "b::y", 30, True)])

    # The lines: a body's bytes by owner, file and line, exact.
    text = "\n".join([
        "  size-ledger: every row of these lists is at /t/size-ledger/explain-pico-client-coop-nostd.json",
        "  size-ledger lines: wz: 1 bodies whose name matches '.', each byte by the file and line its owner is read from",
        "         100 B  f",
        "            70  a::x  /wz/crates/a/src/x.rs:12",
        "            20  b::y  /wz/crates/b/src/y.rs:3  [core::ptr]",
        "            10  (no source line or frame: by the body's symbols)",
        "  size-ledger lines: pico: 0 bodies whose name matches '.', each byte by the file and line its owner is read from"])
    parsed = parse_lines(text)
    expect("the printed lines read by case, side and body, each row its owner, file, line and bytes",
           parsed == {"pico-client-coop-nostd": {"wz": {"f": [
               ("a::x", "/wz/crates/a/src/x.rs", 12, 70), ("b::y", "/wz/crates/b/src/y.rs", 3, 20),
               (BY_SYMBOL, "", None, 10)]}, "pico": {}}})
    report = {"areas": {"sessions": {"wz": {"symbols": [body("f", 100, ["a::x", "b::y", BY_SYMBOL])],
                                            "owners": []}}}}
    raw, said = raw_rows(report, parsed["pico-client-coop-nostd"])
    expect("a body the lines list is read from them, exact, nothing placed by rule",
           all(r[7] for r in raw) and sum(r[6] for r in raw) == 100 and said == [])
    report["areas"]["sessions"]["wz"]["symbols"][0]["bytes"] = 101
    raw, said = raw_rows(report, parsed["pico-client-coop-nostd"])
    expect("a body the lines give other bytes than the report is read from the report, and said",
           sum(r[6] for r in raw) == 101 and any("other bytes than the report" in s for s in said))

    # Definitions in the source: a function's body, a type and its impls.
    source = "\n".join([
        "pub struct SeatHead {",           # 1
        "    at: u8,",                     # 2
        "}",                               # 3
        "impl<T> Session<T> {",            # 4
        "    pub fn seat_wait(&mut self) {",  # 5
        "        let s = \"}\";",          # 6
        "    }",                           # 7
        "}",                               # 8
        "impl Drop for SeatHead {",        # 9
        "    fn drop(&mut self) {}",       # 10
        "}",                               # 11
        "impl Other {",                    # 12
        "    fn seat_wait(&self) {}",      # 13
        "}",                               # 14
        "fn turn_rows() {",                # 15
        "}",                               # 16
    ])
    expect("a function is read from its first line to its closing brace, a brace in a string skipped",
           definitions(source, "Session::seat_wait") == [(5, 7)]
           and definitions(source, "seat_wait") == [(5, 7), (13, 13)] and definitions(source, "turn_rows") == [(15, 16)])
    files_of = {"crates/c/src/direct.rs": "fn walk_rows() {\n    x();\n}\n",
                "crates/c/src/at_once.rs": "fn walk_rows() {\n}\n"}
    rows_of = {"f": [("o", "/wz/crates/c/src/direct.rs", 2, 7), ("o", "/wz/crates/c/src/at_once.rs", 1, 5)]}
    expect("a bare name is every function of that name; a module-qualified name is its module's alone",
           line_bytes("walk_rows", rows_of, files_of.get)[0] == 12
           and line_bytes("direct::walk_rows", rows_of, files_of.get) == (7, ["crates/c/src/direct.rs:1-3"]))
    expect("a type is its definition and every impl of it", definitions(source, "SeatHead") == [(1, 3), (9, 11)])

    fam = FAMILIES
    case = "pico-client-coop-nostd"
    code = "1" * 64
    one_layer = {"sessions": {
        "wz": [body("<wz_session_core::SessionTables>::declare", 400, ["wz_session_core::session_tables"]),
               body("wz_capi_pico::z_put", 40, ["wz_capi_pico::put"])],
        "pico": [body("_z_declare_subscriber", 500, ["src/net/primitives.c"])]}}
    spread = {"sessions": {
        "wz": [body("<wz_session_core::SessionTables>::declare", 400, ["wz_session_core::session_tables"]),
               body("<wz_capi_coop::engine::Session>::declare_row", 300, ["wz_capi_coop::engine"]),
               body("<wz_capi_coop::engine::Session>::seat_wait", 200, ["wz_capi_coop::engine"])],
        "pico": [body("_z_declare_subscriber", 500, ["src/net/primitives.c"])]}}

    def read(areas: dict, at: str = code, lines: dict | None = None, commit: str = "c" * 40) -> Reading:
        return read_case(case, report_of(at, areas, case, commit), lines, fam)

    def table_of(areas: dict) -> dict:
        return read_table(table_text("p1", *measured_rows(case, read(areas).fig)))

    def judged(now: Reading, table: dict, deletes: tuple = (), adds: tuple = (), base: Reading | None = None,
               sources=None) -> tuple[list[str], list[str], list[str], int]:
        return judge({case: now}, code, lambda measured: measured.get("code_tree"),
                     sources or (lambda r: (lambda path: None)), list(deletes), list(adds), table,
                     {case: base} if base else None)

    decl = next(r for r in measured_rows(case, read(one_layer).fig)[0] if r["entity"] == "decl")
    expect("an entity held where zenoh-pico holds it, within its bytes, is green",
           decl["layers"] == {"core": 400} and decl["pico_parts"] == {"owner": 500} and not entity_red(decl, {}))
    decl = next(r for r in measured_rows(case, read(spread).fig)[0] if r["entity"] == "decl")
    expect("an entity held in more wz layers than zenoh-pico's parts is red, and the drive's part over",
           entity_red(decl, {}) and decl["layers"] == {"core": 400, "engine": 300}
           and over_parts(decl, {}) == {"drive": (300, 0)})
    expect("a wz-only feature TABLE names lifts its part's limit, not the layer count",
           over_parts(decl, {"drive": 300}) == {} and entity_red(decl, {"drive": 300}))

    held = table_of(one_layer)
    lines, refused, said, red = judged(read(one_layer), held)
    expect("a reading of this code, its table complete, no claim and no rise: nothing refused",
           refused == [] and any("decl" in line and "GREEN" in line for line in lines))
    _, refused, _, _ = judged(read(one_layer, at="2" * 64), held)
    expect("a reading of other code is refused", any("not of this checkout's code tree" in r for r in refused))
    dirty = read(one_layer)
    dirty.report["measured"]["changed"] = True
    _, refused, _, _ = judged(dirty, held)
    expect("a reading of a tree with changes not committed is refused", any("not committed" in r for r in refused))
    _, refused, _, _ = judged(read(spread), table_of(spread), deletes=("Session::seat_wait",))
    expect("a claimed deletion whose body is still in the image is refused",
           any("'Session::seat_wait' is still in the image" in r and "200 B of its bodies" in r for r in refused))
    inlined = {"wz": {"<wz_session_core::SessionTables>::declare": [
        ("wz_session_core::session_tables", "/wz/crates/c/src/s.rs", 6, 30),
        ("wz_session_core::session_tables", "/wz/crates/c/src/t.rs", 1, 370)],
        "wz_capi_pico::z_put": [("wz_capi_pico::put", "/wz/crates/p/src/put.rs", 1, 40)]}}
    files = {"crates/c/src/s.rs": source}
    lines, refused, _, _ = judged(read(one_layer, lines=inlined), held, deletes=("Session::seat_wait",),
                                  sources=lambda r: files.get)
    expect("a claimed deletion inlined into another body, with no symbol, is refused by its lines",
           any("0 B of its bodies, 30 B of its definition's lines (crates/c/src/s.rs:5-7)" in r for r in refused))
    gone_lines = {"wz": {k: [(o, "/wz/crates/c/src/t.rs", ln, s) for o, _, ln, s in v]
                         for k, v in inlined["wz"].items()}}
    lines, refused, _, _ = judged(read(one_layer, lines=gone_lines), held, deletes=("Session::seat_wait",),
                                  base=read(one_layer, lines=inlined), sources=lambda r: files.get)
    expect("a deletion whose lines held bytes in the base and hold none now passes, its base lines shown",
           refused == [] and any("Session::seat_wait" in line and "GONE" in line and "30" in line for line in lines))
    _, refused, said, _ = judged(read(one_layer, lines=gone_lines), held, deletes=("FacesWaited",),
                                 base=read(one_layer, lines=gone_lines), sources=lambda r: files.get)
    expect("a deletion with no definition in the base's source is said: the image cannot show it",
           refused == [] and any("'FacesWaited' has no definition" in s for s in said))
    lines, refused, said, red = judged(read(spread), held)
    expect("a rise of an entity's layer count is refused, and the entity is red",
           any("decl is held in 2 wz layers" in r for r in refused)
           and any("decl" in line and "RED" in line for line in lines) and red >= 1)
    lowered = dict(held, entity=[dict(r, layers=3) if r["entity"] == "decl" else r for r in held["entity"]])
    _, refused, said, _ = judged(read(one_layer), lowered)
    expect("a fall of the layer count is said, for the table to take",
           refused == [] and any("decl is held in 1 wz layer(s), 3 in" in s for s in said))
    grown = {"sessions": {"wz": [body("<wz_session_core::SessionTables>::declare", 900,
                                      ["wz_session_core::session_tables"])],
                          "pico": [body("_z_declare_subscriber", 500, ["src/net/primitives.c"])]}}
    lines, refused, _, red = judged(read(grown), held)
    expect("bytes rising is not refused and is red", refused == [] and red >= 1
           and any("decl" in line and "RED" in line and "+400" in line for line in lines))
    _, refused, _, _ = judged(read(one_layer), read_table(""))
    expect("a case the table has no row of is refused with the rows to commit",
           any("lacks" in r and 'entity = "decl"' in r and 'parts = ["owner=500"]' in r for r in refused))
    other_pin = dict(held, entity=[dict(r, pin="p0") for r in held["entity"]])
    _, refused, _, _ = judged(read(one_layer, lines=inlined), other_pin)
    expect("targets of another zenoh-pico pin are refused", any("zenoh-pico p0" in r for r in refused))
    edited = dict(held, entity=[dict(r, target=r["target"] + 1) for r in held["entity"]])
    _, refused, _, _ = judged(read(one_layer, lines=inlined), edited)
    expect("a target that is not zenoh-pico's figure is refused", any("is not zenoh-pico's" in r for r in refused))
    _, refused, said, _ = judged(read(one_layer), edited)
    expect("without lines the targets are not compared, and that is said",
           refused == [] and any("targets of" in s and "not compared" in s for s in said))
    _, refused, _, _ = judged(read(spread), table_of(spread), base=read(one_layer))
    expect("a new body no pending step names in adds is refused",
           any("new body '<wz_capi_coop::engine::Session>::declare_row' (300 B)" in r for r in refused))
    _, refused, said, _ = judged(read(spread), table_of(spread), adds=("Session::declare_row", "Session::seat_wait"),
                                 base=read(one_layer))
    expect("a new body a step names is said with its bytes",
           refused == [] and any(f"new 'Session::declare_row': {case} 300 B" in s for s in said))
    _, refused, _, _ = judged(read(one_layer), held, adds=("Session::nowhere",))
    expect("a body a step calls new that the image does not hold is refused",
           any("'Session::nowhere' has no bytes" in r for r in refused))

    # Moves: one owner module's code counted in one entity before and another after.
    before = {"transport": {"wz": [body("<wz_capi_coop::engine::Face>::link_wait", 300, ["wz_runtime_coop::rows"])],
                            "pico": []}}
    after = {"transport": {"wz": [body("<wz_capi_coop::engine::Session>::session_turn", 250, ["wz_runtime_coop::rows"]),
                                  body("<wz_runtime_coop::Face>::link_up", 80, ["wz_runtime_coop::rows"])], "pico": []}}
    net, moves = moved(read(before).fig, read(after).fig)
    expect("bytes of one owner leaving one entity for another are a move, the rest its own change",
           moves == [("link", "session", "wz_runtime_coop::rows", 220)]
           and net == {"link": -220, "session": 220})
    lines, _, _, _ = judged(read(after), read_table(table_text("p1", *measured_rows(case, read(after).fig))),
                            base=read(before))
    expect("the verdict gives each entity's change, what of it moved and its own",
           any(line.startswith("  link ") and "-220" in line and "+0" in line for line in lines)
           and any(line.startswith("  session ") and "+250" in line and "+220" in line and "+30" in line
                   for line in lines)
           and any("link -> session  220 B" in line for line in lines))
    expect("the residue of a case is its unclassified and placed-by-rule bytes, with its bodies",
           any("unclassified 0 B, placed by rule 0 B" in line for line in residual_lines(read(one_layer))))

    # The pending records: each step's deletes and adds.
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        (root / register_gate.REGISTER).parent.mkdir(parents=True, exist_ok=True)
        (root / register_gate.REGISTER).write_text((ROOT / register_gate.REGISTER).read_text(encoding="utf-8"),
                                                   encoding="utf-8")
        (root / register_gate.STEPS).mkdir(parents=True)
        (root / register_gate.STEPS / "S1.toml").write_text(
            'title = "t"\ndesign = "docs/size/README.md"\nstatus = "branch"\nfamilies = ["declare"]\n'
            'cases = ["*"]\nowner = "o"\ndeletes = ["Session::seat_wait"]\nadds = ["Session::pump"]\n',
            encoding="utf-8")
        (root / register_gate.PENDING).mkdir(parents=True)
        (root / register_gate.PENDING / "s1.toml").write_text(f'step = "S1"\nchange = "I{"0" * 40}"\n',
                                                              encoding="utf-8")
        expect("a pending record's step gives its deletes and adds",
               pending_claims(root) == (["S1"], ["Session::seat_wait"], ["Session::pump"], []))
        (root / register_gate.PENDING / "s2.toml").write_text(f'step = "S9"\nchange = "I{"1" * 40}"\n',
                                                              encoding="utf-8")
        expect("a pending record of no step is said", any("'S9' is no step" in b for b in pending_claims(root)[3]))

    print(f"  entity-image selftest: {'FAIL' if failures else 'ok'} ({len(failures)} failing)")
    return 1 if failures else 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
