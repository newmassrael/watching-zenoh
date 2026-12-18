#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the shipped image, entity by entity: which layers hold each
entity's code, what each of the five axes spends, and whether the bodies a structural step says it
deleted are gone from the image of the tree that carries it.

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
A step could delete two bodies and grow a third by as much, and an entity could stay spread over
the door, the engine, the core and the runtime while every step said it was collapsing. zenoh-pico
keeps an entity's state in one row of one layer; this holds the shipped image to that shape, read
off the image, not off the source.

## The readings

The gate builds nothing. It reads the explain readings the measurement of this checkout wrote,
scripts/size-explain.sh (size_ledger_gate.py --explain), as products: `explain-<case>.json` under
`artifact("target/size-ledger")` (artifact_root.py: the checkout's target/, or
`$WZ_ARTIFACT_ROOT/target/`), and the readings of the item's base, when the measurement made them,
under its `base/`. A reading proves which tree it is of: its `measured.tree` is the tree of the
commit measured and `measured.changed` says whether that tree had changes not committed; a reading
is judged only when its tree is this checkout's `HEAD^{tree}` and it had none.

## The classifier

The one classifier of a body; docs/size/steps/one-owner.md sections 3.1 and 3.6 state its rules in
prose and this is them as code. Its input is an explain reading, the JSON that
scripts/size-explain.sh writes (size_ledger_gate.py --explain, target/size-ledger/explain-<case>.json):
for each area and side the bodies (symbols: name, bytes, the owners of their lines largest first)
and the owners (each with the bodies that hold the most of its bytes). A row is one body's bytes of
one owner: exact where the owner's list names the body; the rest of the body's bytes go to the
largest of its owners the lists do not name (the explain reading lists at most twenty bodies an
owner), which the totals report as placed by rule.

- **Layer.** wz: the crate of the row's owner (LAYERS); zenoh-pico: the directory of its file
  (PICO_LAYERS), `other` for the rest.
- **Entity.** The codec area is the entity `codec`; a row whose owner is a row-storage module
  (CONTAINER_MODULES, zenoh-pico's `collections`) or whose area is the heap is `containers`;
  else the first entity of ENTITIES one of whose words starts a word of the row's text (wz: the
  name without generic arguments and the owner module; zenoh-pico: the function and its file);
  else `language` where LANGUAGE finds the text; else `other`, which `--classify` prints as
  unclassified.
- **Axis.** The first of: the areas `language`, `heap`, `keyexpr` and the two areas of bytes
  no owner placed are not assigned; the codec area is axis 4; a door's body is axis 1 where it
  keeps an entity's record (DOOR_RECORD), else axis 3; a body that builds a second form of a value
  (SECOND_FORM) is axis 3; a body of the read's turn, its waits or its deadlines (DRIVE) is axis 2;
  a wz body that admits, refuses or undoes (REFUSAL) is axis 5 (zenoh-pico keeps those lines inside
  the owner's body, so it has none); else the size register's family of the body (`family_of`):
  DRIVE_FAMILIES axis 2, WIRE_FAMILIES axis 4, ENTITY_FAMILIES axis 1, any other not assigned.

Names are read by pattern, so a body can sit one entity or one axis off; the totals are the
reading's to the byte.

## The verdict (red, not refusing)

Per case, per entity of the protocol (not NOT_HELD, which are judged by their bytes alone): the
layers that hold it are the layers where it has FLOOR bytes or more of axis 1 (a record or a holder); the door's axis-3 bodies (a type mapping) and the engine's axis-2
bodies (the drive) do not hold the entity, as section 4 of one-owner.md has them. GREEN only when
at most one layer holds it and its bytes are at most its target in TABLE, zenoh-pico's bytes of the
same entity in the same case; RED otherwise, with the layers and their bytes. Per axis, a count of
its own, GREEN when the count and the bytes are at most TABLE's targets, zenoh-pico's:

- axis 1: the entities held in more than one layer (target 0);
- axis 2: the bodies of the drive, the read loops, their waits and timers;
- axis 3: the door's bodies that only map one type to another;
- axis 4: the bodies that dispatch around the codec (axis 4 outside the codec area);
- axis 5: the bodies that refuse or undo after a write (target 0).

TABLE is committed: per case, zenoh-pico's pin, each entity's target and the most layers it may be
held in, each axis's targets. Its targets are zenoh-pico's figures of a reading, by this
classifier; a row the table lacks is refused with the row to commit, and a target that is not the
reading's zenoh-pico figure under the same pin is refused, so the targets stay zenoh-pico's.

## The refusals

1. a reading that is not of this checkout's tree (above, "The readings"): a claim is judged on the
   image of the tree that makes it or not at all;
2. a body a step deletes still in the image: every name in the `deletes` of each step this
   tree's pending records file (deploy/size-steps/pending/*.toml, the step's file under
   deploy/size-steps/register) has 0 bytes in every reading;
3. with the base's readings, a wz body of FLOOR bytes or more that no base reading holds and that
   no pending step names in its `adds`; and, with or without them, a name in `adds` that has no
   bytes in any reading;
4. an entity held in more layers than TABLE gives it in that case: the layer count may not rise
   (a lower count is said, for TABLE to take);
5. a case TABLE has no row of, a reading of another zenoh-pico pin than TABLE's, and a target that
   is not the reading's zenoh-pico figure.

Bytes rising is not refused: a structural replacement's step may grow the image in between and is
judged when the replacement is complete (owner, 2026-12-17); it is red in the verdict.

## The claims

A name matches a body when its `::`-separated parts are consecutive parts of the body's path
(wz: generic arguments removed; `<A as B>::f` read as `A::f` and `B::f`; closures and shims
are part of the function that holds them) ending at the body's function, or, for a name that starts
with a type (an upper-case letter), anywhere: a type's methods and its trait methods are its bodies.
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
from wz_config import read_decl_toml  # noqa: E402  the floor interpreter's TOML reader
import size_register_gate as register_gate  # noqa: E402  the register: families, steps, pending records

ROOT = pathlib.Path(__file__).resolve().parents[2]
TABLE = pathlib.Path("deploy/entity_image.toml")
TABLE_HEAD = ("# The shipped image entity by entity and axis by axis: written by "
              "scripts/lib/entity_image_gate.py --write, never by hand.")
#: The bytes from which a layer holds an entity and a new body is one a step must name: below it a
#: body is a call's glue, and the classifier reads names, so it is a few bytes off either way.
FLOOR = 64
SIDES = ("wz", "pico")
UNCLASSIFIED_AREA = "(unclassified)"
UNATTRIBUTED_AREA = "(unattributed)"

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
#: The layer of a zenoh-pico row: the directory of its file, under src/ or include/zenoh-pico/.
PICO_LAYERS = ("api", "net", "session", "transport", "other")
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
#: What the language gives (formatting, panics, the C library's memory and string calls).
LANGUAGE = ("fmt", "panic", "mem", "str", "abort", "alloc", "malloc", "free", "libc", "stdlib")
#: What a row is given that no entity of the protocol holds: judged by their bytes alone.
NOT_HELD = ("codec", "containers", "language", "other")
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


def pico_layer(owner: str) -> str:
    parts = owner.split("/")
    if parts[:2] == ["include", "zenoh-pico"]:
        parts = parts[2:]
    elif parts[:1] == ["src"]:
        parts = parts[1:]
    else:
        return "other"
    return parts[0] if parts and parts[0] in PICO_LAYERS else "other"


def entity_of(side: str, area: str, key: str, owner: str) -> str:
    """The entity of one row (the module doc, "The classifier")."""
    if area == "codec":
        return "codec"
    if area == "heap":
        return "containers"
    if side == "wz":
        if CONTAINER_MODULES & set(owner.split("::")):
            return "containers"
    elif PICO_CONTAINERS in owner.split("/"):
        return "containers"
    words = _words(f"{key} {owner}")
    for entity, needles in ENTITIES:
        if _finds(words, needles):
            return entity
    if side == "pico" and owner.startswith("allocator/"):
        return "language"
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
    bytes: int
    exact: bool
    entity: str
    layer: str
    axis: str


def split_rows(sides: dict) -> list[tuple[str, str, int, bool]]:
    """One area's bodies of one side as (name, owner, bytes, exact) rows: a body's bytes of an owner
    where the owner's list names it, the rest of the body's bytes to the largest owner of it that no
    list names (or, all being named, to its largest)."""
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


def classify(report: dict, families: list[dict]) -> list[Row]:
    """Every row of an explain reading, classified."""
    out: list[Row] = []
    for area, sides in report["areas"].items():
        for side in SIDES:
            if side not in sides:
                continue
            for name, owner, size, exact in split_rows(sides[side]):
                key = generic_key(name) if side == "wz" else name
                family = (register_gate.family_of(families, side, area, name)
                          if area not in UNASSIGNED_AREAS and area != "codec" else "")
                layer = wz_layer(owner) if side == "wz" else pico_layer(owner)
                out.append(Row(side, area, name, key, owner, size, exact,
                               entity_of(side, area, key, owner), layer, axis_of(side, area, key, family)))
    return out


@dataclass
class Figures:
    """A case's figures: per side, entity and layer the bytes, and of them the bytes of axis 1;
    per side and axis the bytes and the axis's count."""
    entity_bytes: dict
    holding: dict
    axis_bytes: dict
    axis_count: dict


def holders(held: dict) -> dict:
    """The layers that hold an entity: FLOOR bytes of axis 1 or more."""
    return {layer: size for layer, size in sorted(held.items()) if size >= FLOOR}


def figures(rows: list[Row]) -> Figures:
    entity_bytes: dict = {s: {} for s in SIDES}
    holding: dict = {s: {} for s in SIDES}
    axis_bytes: dict = {s: {a: 0 for a in AXES} for s in SIDES}
    bodies: dict = {s: {a: set() for a in AXES} for s in SIDES}
    for row in rows:
        layers = entity_bytes[row.side].setdefault(row.entity, {})
        layers[row.layer] = layers.get(row.layer, 0) + row.bytes
        if row.axis == "1":
            held = holding[row.side].setdefault(row.entity, {})
            held[row.layer] = held.get(row.layer, 0) + row.bytes
        if row.axis in AXES:
            axis_bytes[row.side][row.axis] += row.bytes
            counted = (row.axis in ("2", "5")
                       or (row.axis == "3" and row.area == "doors")
                       or (row.axis == "4" and row.area != "codec"))
            if counted:
                bodies[row.side][row.axis].add(row.key)
    axis_count = {s: {a: len(bodies[s][a]) for a in AXES} for s in SIDES}
    for side in SIDES:
        axis_count[side]["1"] = sum(1 for e in holding[side]
                                    if e not in NOT_HELD and len(holders(holding[side][e])) > 1)
    return Figures(entity_bytes, holding, axis_bytes, axis_count)


# ---- the table and the verdict -----------------------------------------------------------------

def measured_rows(case: str, fig: Figures) -> tuple[list[dict], list[dict]]:
    """A case's entity and axis rows as one reading gives them: the wz figures, the layers that hold
    each entity, and zenoh-pico's figures, which are the targets."""
    entities = []
    for entity in ENTITY_IDS:
        wz = fig.entity_bytes["wz"].get(entity, {})
        pico = fig.entity_bytes["pico"].get(entity, {})
        if not wz and not pico:
            continue
        held = {} if entity in NOT_HELD else holders(fig.holding["wz"].get(entity, {}))
        pico_held = {} if entity in NOT_HELD else holders(fig.holding["pico"].get(entity, {}))
        entities.append({"case": case, "entity": entity, "wz": sum(wz.values()), "pico": sum(pico.values()),
                         "held": held, "pico_held": pico_held,
                         "by_layer": {layer: wz[layer] for layer in WZ_LAYERS if wz.get(layer)}})
    axes = [{"case": case, "axis": int(axis), "wz": fig.axis_bytes["wz"][axis],
             "count": fig.axis_count["wz"][axis],
             "pico": 0 if axis == "5" else fig.axis_bytes["pico"][axis],
             "pico_count": 0 if axis in ("1", "5") else fig.axis_count["pico"][axis]} for axis in AXES]
    return entities, axes


def table_text(pin: str, entities: list[dict], axes: list[dict]) -> str:
    """TOML rows of TABLE for measured rows: what a lacking row is refused with, to commit."""
    out: list[str] = []
    for row in entities:
        out += ["[[entity]]", f"case = {json.dumps(row['case'])}", f"entity = {json.dumps(row['entity'])}",
                f"pin = {json.dumps(pin)}", f"target = {row['pico']}", f"layers = {max(len(row['held']), 1)}", ""]
    for row in axes:
        out += ["[[axis]]", f"case = {json.dumps(row['case'])}", f"axis = {row['axis']}", f"pin = {json.dumps(pin)}",
                f"target = {row['pico']}", f"target_count = {row['pico_count']}", ""]
    return "\n".join(out)


def read_table(text: str) -> dict:
    tables = read_decl_toml(text)
    for kind in ("entity", "axis"):
        tables.setdefault(kind, [])
    return tables


def entity_red(row: dict, target: int) -> bool:
    return len(row["held"]) > 1 or row["wz"] > target


def axis_red(row: dict, target: int, target_count: int) -> bool:
    return row["count"] > target_count or row["wz"] > target


def judge(reports: dict[str, dict], tree: str, deletes: list[str], adds: list[str], table: dict,
          families: list[dict], base: dict[str, dict] | None = None
          ) -> tuple[list[str], list[str], list[str], int]:
    """The verdict lines, what is refused, what is only said, and the count of red rows (the module
    doc, "The verdict" and "The refusals")."""
    lines: list[str] = []
    refused: list[str] = []
    said: list[str] = []
    red = 0
    for case, report in sorted(reports.items()):
        measured = report.get("measured") or {}
        if measured.get("tree") != tree:
            refused.append(f"{case}: the reading is of tree {measured.get('tree')} (commit "
                           f"{measured.get('commit')}), not of this checkout's tree {tree}")
        elif measured.get("changed") is not False:
            refused.append(f"{case}: the reading was measured on a tree with changes not committed")
    for claim in deletes:
        sizes = bytes_of(claim, reports)
        left = {case: size for case, size in sizes.items() if size}
        if left:
            refused.append(f"deleted {claim!r} is still in the image: "
                           + ", ".join(f"{case} {size} B" for case, size in sorted(left.items())))
        elif base is not None and not any(bytes_of(claim, base).values()):
            said.append(f"deleted {claim!r}: no body of its own in the base's image either, so the image "
                        "does not show its deletion")
        else:
            was = bytes_of(claim, base) if base is not None else {}
            said.append(f"deleted {claim!r}: 0 B in " + ", ".join(
                f"{case}" + (f" (base {was[case]} B)" if was.get(case) else "") for case in sorted(sizes)))
    for claim in adds:
        sizes = bytes_of(claim, reports)
        if not any(sizes.values()):
            refused.append(f"new {claim!r} has no bytes in any reading: the name finds no body")
        else:
            said.append(f"new {claim!r}: " + ", ".join(f"{c} {s} B" for c, s in sorted(sizes.items())))
    if base is None:
        said.append("no reading of the base: new bodies not judged")
    else:
        made = new_bodies(reports, base)
        said.append(f"{len(made)} wz bod(ies) of {FLOOR} B or more that no base reading holds")
        for key, size in sorted(made.items()):
            if not any(matches(claim, key) for claim in adds):
                refused.append(f"new body {key!r} ({size} B) is named by no pending step's adds")
    for case, report in sorted(reports.items()):
        entities, axes = measured_rows(case, figures(classify(report, families)))
        pin = str(report.get("pin"))
        held_rows = {r["entity"]: r for r in table["entity"] if r["case"] == case}
        axis_rows = {r["axis"]: r for r in table["axis"] if r["case"] == case}
        lacking_e = [r for r in entities if r["entity"] not in held_rows]
        lacking_a = [r for r in axes if r["axis"] not in axis_rows]
        if lacking_e or lacking_a:
            refused.append(f"{case}: {TABLE.as_posix()} lacks {len(lacking_e) + len(lacking_a)} row(s); "
                           "as this reading gives them:\n" + table_text(pin, lacking_e, lacking_a))
        lines.append(f"== {case} (commit {str(report['measured'].get('commit'))[:12]}, "
                     f"tree {str(report['measured'].get('tree'))[:12]}, zenoh-pico {pin})")
        lines.append("  entity        verdict       wz   target      over  layers  held (axis 1) | by layer "
                     "| zenoh-pico held (axis 1)")
        for row in entities:
            want = held_rows.get(row["entity"])
            if want is not None:
                if want.get("pin") != pin:
                    refused.append(f"{case}: {row['entity']}: TABLE's targets are of zenoh-pico {want.get('pin')}, "
                                   f"the reading's of {pin}")
                elif want["target"] != row["pico"]:
                    refused.append(f"{case}: {row['entity']}: target {want['target']} is not zenoh-pico's "
                                   f"{row['pico']} in this reading")
                if len(row["held"]) > want["layers"]:
                    refused.append(f"{case}: {row['entity']} is held in {len(row['held'])} layers "
                                   f"({' '.join(f'{k}={v}' for k, v in row['held'].items())}), "
                                   f"at most {want['layers']} in {TABLE.as_posix()}")
                elif max(len(row["held"]), 1) < want["layers"]:
                    said.append(f"{case}: {row['entity']} is held in {len(row['held'])} layer(s), "
                                f"{want['layers']} in {TABLE.as_posix()}: lower its row")
            target = row["pico"] if want is None else want["target"]
            bad = entity_red(row, target)
            red += bad
            lines.append(f"  {row['entity']:<13} {'RED  ' if bad else 'GREEN'}   {row['wz']:>8} {target:>8} "
                         f"{row['wz'] - target:>+9}  {len(row['held']):>6}  "
                         f"{' '.join(f'{k}={v}' for k, v in row['held'].items()) or '-'}"
                         f" | {' '.join(f'{k}={v}' for k, v in row['by_layer'].items())}"
                         f" | {' '.join(f'{k}={v}' for k, v in row['pico_held'].items()) or '-'}")
        lines.append("  axis  verdict       wz   target      over  count  target count")
        for row in axes:
            want = axis_rows.get(row["axis"])
            if want is not None and want.get("pin") == pin and (want["target"], want["target_count"]) != (
                    row["pico"], row["pico_count"]):
                refused.append(f"{case}: axis {row['axis']}: targets {want['target']} B, {want['target_count']} "
                               f"are not zenoh-pico's {row['pico']} B, {row['pico_count']} in this reading")
            target, count = ((row["pico"], row["pico_count"]) if want is None
                             else (want["target"], want["target_count"]))
            bad = axis_red(row, target, count)
            red += bad
            lines.append(f"  {row['axis']:<5} {'RED  ' if bad else 'GREEN'}   {row['wz']:>8} {target:>8} "
                         f"{row['wz'] - target:>+9}  {row['count']:>5}  {count:>5}")
    return lines, refused, said, red


# ---- the readings --------------------------------------------------------------------------------

def readings_dir() -> pathlib.Path:
    import artifact_root  # noqa: PLC0415 -- the one rule of where a product is
    return artifact_root.artifact("target/size-ledger")


def load_readings(place: pathlib.Path) -> dict[str, dict]:
    """The explain readings at 'place' (a file, or a directory's explain-<case>.json), by case."""
    paths = [place] if place.is_file() else sorted(place.glob("explain-*.json"))
    out: dict[str, dict] = {}
    for path in paths:
        report = json.loads(path.read_text(encoding="utf-8"))
        out[report["case"]] = report
    return out


def families_at(root: pathlib.Path) -> list[dict]:
    text, found = register_gate.compose(register_gate.disk(root))
    register, problems = register_gate.parse(text) if text is not None and not found else (None, [])
    if register is None:
        raise SystemExit("  entity-image: the size register does not read: " + "; ".join(found + problems))
    return register.all("family")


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


def bytes_of(claim: str, reports: dict[str, dict]) -> dict[str, int]:
    """A claimed name's wz bytes in each reading, by case."""
    out: dict[str, int] = {}
    for case, report in reports.items():
        total = 0
        for sides in report["areas"].values():
            for body in sides.get("wz", {}).get("symbols", []):
                if matches(claim, generic_key(body["name"])):
                    total += body["bytes"]
        out[case] = total
    return out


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


def new_bodies(reports: dict[str, dict], base: dict[str, dict]) -> dict[str, int]:
    """The wz bodies of FLOOR bytes or more in a reading that no base reading holds, by name, with
    their largest bytes in one case."""
    held = {generic_key(b["name"]) for r in base.values() for s in r["areas"].values()
            for b in s.get("wz", {}).get("symbols", [])}
    found: dict[str, int] = {}
    for report in reports.values():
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


# ---- the commands --------------------------------------------------------------------------------

def classify_lines(report: dict, rows: list[Row]) -> list[str]:
    fig = figures(rows)
    lines = [f"== {report['case']} commit {report['measured']['commit']} tree {report['measured']['tree']}"]
    for side, layers in (("wz", WZ_LAYERS), ("pico", PICO_LAYERS)):
        lines.append(f"-- {side}: entity | " + " | ".join(layers) + " | total | holders (axis 1)")
        for entity in ENTITY_IDS:
            got = fig.entity_bytes[side].get(entity)
            if not got:
                continue
            held = holders(fig.holding[side].get(entity, {}))
            lines.append(f"  {entity:<13} " + " ".join(f"{got.get(layer, 0):>7}" for layer in layers)
                         + f" {sum(got.values()):>8}  {' '.join(f'{k}={v}' for k, v in held.items()) or '-'}")
    lines.append("-- axes: axis | wz bytes | wz count | pico bytes | pico count")
    for axis in AXES:
        lines.append(f"  {axis}  {fig.axis_bytes['wz'][axis]:>8} {fig.axis_count['wz'][axis]:>5} "
                     f"{fig.axis_bytes['pico'][axis]:>8} {fig.axis_count['pico'][axis]:>5}")
    lines += unplaced_lines(rows)
    return lines


def unplaced_lines(rows: list[Row]) -> list[str]:
    """Per side: the bytes, the bytes no entity finds, the bytes placed by rule, and the bytes of
    each reason no axis is assigned."""
    lines = []
    for side in SIDES:
        total = sum(r.bytes for r in rows if r.side == side)
        other = sum(r.bytes for r in rows if r.side == side and r.entity == "other")
        rule = sum(r.bytes for r in rows if r.side == side and not r.exact)
        unassigned: dict[str, int] = {}
        for r in rows:
            if r.side == side and r.axis not in AXES:
                unassigned[r.axis[1:]] = unassigned.get(r.axis[1:], 0) + r.bytes
        lines.append(f"-- {side}: {total} B; unclassified (entity other) {other} B; placed by rule {rule} B; "
                     "no axis: " + ", ".join(f"{k} {v}" for k, v in sorted(unassigned.items())))
    return lines


def run(root: pathlib.Path, refusing_only: bool) -> int:
    place = readings_dir()
    reports = load_readings(place) if place.is_dir() else {}
    if not reports:
        print(f"  entity-image: no explain reading under {place}: scripts/size-explain.sh writes them",
              file=sys.stderr)
        return 1
    done = subprocess.run(["git", "-C", str(root), "rev-parse", "HEAD^{tree}"], capture_output=True, text=True)
    if done.returncode != 0:
        print("  entity-image: git gives no tree of HEAD", file=sys.stderr)
        return 1
    table_path = root / TABLE
    table = read_table(table_path.read_text(encoding="utf-8")) if table_path.is_file() else read_table("")
    steps, deletes, adds, bad = pending_claims(root)
    base_place = place / "base"
    base = load_readings(base_place) if base_place.is_dir() else None
    families = families_at(root)
    lines, refused, said, red = judge(reports, done.stdout.strip(), deletes, adds, table, families, base or None)
    refused = bad + refused
    if not refusing_only:
        print("\n".join(lines))
        for case, report in sorted(reports.items()):
            print(f"-- {case}")
            print("\n".join(unplaced_lines(classify(report, families))))
    print(f"  entity-image: readings {', '.join(sorted(reports))} under {place}; "
          f"steps pending: {', '.join(steps) or 'none'}")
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
        print("\n".join(classify_lines(report, classify(report, families_at(ROOT)))))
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


def reading(tree: str, areas: dict, case: str = "pico-client-coop-nostd") -> dict:
    """A synthetic explain reading: 'areas' maps an area to its wz and zenoh-pico bodies."""
    out: dict = {"case": case, "pin": "p1", "measured": {"commit": "c" * 40, "tree": tree, "changed": False},
                 "areas": {}}
    for area, sides in areas.items():
        out["areas"][area] = {}
        for side in SIDES:
            bodies = sides.get(side, [])
            owners: dict[str, list] = {}
            for b in bodies:
                first = b["owner"].split(" + ")[0]
                owners.setdefault(first, []).append({"symbol": b["name"], "bytes": b["bytes"]})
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
    expect("the session's place in the door is axis 1",
           axis_of("wz", "doors", "wz_capi_pico::session::place_session", "rest") == "1")
    expect("a door that only maps a call is axis 3",
           axis_of("wz", "doors", "wz_capi_pico::query::order_get", "rest") == "3")
    expect("a second form of a value is axis 3",
           axis_of("wz", "sessions", "<wz_capi_coop::send::ChainWriter>::write_all", "rest") == "3")
    expect("the read's turn, its waits and its looks are axis 2",
           all(axis_of("wz", "sessions", k, "rest") == "2" for k in (
               "<wz_capi_coop::engine::Session>::seat_wait", "<wz_session_core::SessionState>::look",
               "<wz_capi_coop::engine::Session>::session_turn", "<wz_capi_coop::engine::Session>::pump")))
    expect("a body of the read-turn family is axis 2",
           axis_of("wz", "transport", "<wz_runtime_coop::StreamFlow>::receive", "read-turn") == "2")
    expect("zenoh-pico's read and lease tasks are axis 2",
           axis_of("pico", "transport", "_zp_unicast_read_task_fn", "rest") == "2"
           and axis_of("pico", "transport", "_zp_unicast_lease_task_fn", "rest") == "2")
    expect("admitting, refusing and undoing are axis 5, on the wz side alone",
           axis_of("wz", "sessions", "<wz_session_core::SessionTables>::admit_listener", "declare") == "5"
           and axis_of("wz", "sessions", "<wz_session_core::SessionState as LinkPlan>::port_refused", "rest") == "5"
           and axis_of("wz", "sessions", "<wz_session_core::SessionTables>::give_back", "rest") == "5"
           and axis_of("pico", "sessions", "_z_undo_thing", "rest") == "-rest")
    expect("the codec area is the codec entity and axis 4",
           entity_of("wz", "codec", "lend_view", "wz_codecs::x") == "codec" and axis_of("wz", "codec", "x", "") == "4")
    expect("the language, heap and keyexpr areas are not assigned",
           [axis_of("wz", a, "x", "") for a in ("language", "heap", "keyexpr")] == ["-language", "-heap", "-keyexpr"])
    expect("a row of a row-storage module is the containers', whatever its body",
           entity_of("wz", "sessions", "<wz_capi_coop::engine::Session>::declare_row",
                     "wz_session_core::slot_map") == "containers"
           and entity_of("pico", "sessions", "_z_list_push", "src/collections/list.c") == "containers")
    expect("the first entity in order wins: an advanced subscriber's declaration is advanced's",
           entity_of("pico", "doors", "ze_declare_advanced_subscriber", "src/api/advanced_subscriber.c") == "advanced")
    expect("a word must start the match: thread is no read, output no put",
           entity_of("wz", "sessions", "wz_x::thread_output", "wz_x") == "other")
    expect("a row nothing finds is other, the unclassified",
           entity_of("wz", "sessions", "wz_x::frobnicate", "wz_x") == "other")
    expect("layers: a crate gives a wz row's, a directory a zenoh-pico row's",
           [wz_layer(o) for o in ("wz_capi_pico::x", "wz_capi_coop::engine", "wz_session_core::s",
                                  "wz_runtime_coop::f", "wz_host_sync::raw", "wz_codecs::c")]
           == ["door", "engine", "core", "runtime", "platform", "other"]
           and [pico_layer(o) for o in ("src/net/session.c", "include/zenoh-pico/session/utils.h",
                                        "src/protocol/codec.c", "allocator/libc/stdlib")]
           == ["net", "session", "other", "other"])

    # Rows: an owner's list names a body's bytes; the rest goes to its largest unnamed owner.
    area = {"symbols": [body("f", 100, ["a::x", "b::y", "c::z"])],
            "owners": [{"owner": "b::y", "bytes": 30, "symbols": [{"symbol": "f", "bytes": 30}]}]}
    expect("a body's bytes split by its owners, the rest to the largest unnamed one",
           sorted(split_rows(area)) == [("f", "a::x", 70, False), ("f", "b::y", 30, True)])

    # Names: a body's path, read through its qualified form, ends at the claimed function.
    expect("a function's name finds its body, its closures, and a trait's method",
           matches("Session::seat_wait", "<wz_capi_coop::engine::Session>::seat_wait")
           and matches("seat_wait", "<wz_capi_coop::engine::Session>::seat_wait::{closure#0}")
           and matches("IdleWait::wait", "<wz_runtime_posix::Poll as wz_runtime_coop::IdleWait>::wait"))
    expect("a function's name finds no longer one and no function inside a module of its name",
           not matches("pump", "<wz_capi_coop::engine::Session>::pump_wait")
           and not matches("seat_wait", "wz_capi_coop::engine::seat_wait::helper"))
    expect("a type's name finds its methods and its trait methods",
           matches("SeatHead", "<wz_runtime_coop::faces::SeatHead>::advance")
           and matches("SeatHead", "<wz_runtime_coop::faces::SeatHead as core::ops::Drop>::drop"))

    tree = "1" * 40
    one_layer = {"sessions": {
        "wz": [body("<wz_session_core::SessionTables>::declare", 400, ["wz_session_core::session_tables"]),
               body("wz_capi_pico::z_put", 40, ["wz_capi_pico::put"])],
        "pico": [body("_z_declare_subscriber", 500, ["src/net/primitives.c"])]}}
    spread = {"sessions": {
        "wz": [body("<wz_session_core::SessionTables>::declare", 400, ["wz_session_core::session_tables"]),
               body("<wz_capi_coop::engine::Session>::declare_row", 300, ["wz_capi_coop::engine"]),
               body("<wz_capi_coop::engine::Session>::seat_wait", 200, ["wz_capi_coop::engine"])],
        "pico": [body("_z_declare_subscriber", 500, ["src/net/primitives.c"])]}}
    fam = FAMILIES
    case = "pico-client-coop-nostd"

    def rows_of(areas: dict) -> tuple[list[dict], list[dict]]:
        return measured_rows(case, figures(classify(reading(tree, areas), fam)))

    def table_of(areas: dict) -> dict:
        return read_table(table_text("p1", *rows_of(areas)))

    def judged(areas: dict, table: dict, deletes: tuple = (), adds: tuple = (), base: dict | None = None,
               at: str = tree) -> tuple[list[str], list[str], list[str], int]:
        return judge({case: reading(at, areas)}, tree, list(deletes), list(adds), table, fam, base)

    decl = next(r for r in rows_of(one_layer)[0] if r["entity"] == "decl")
    expect("an entity one layer holds, within zenoh-pico's bytes, is green",
           decl["held"] == {"core": 400} and not entity_red(decl, 500))
    decl = next(r for r in rows_of(spread)[0] if r["entity"] == "decl")
    expect("an entity two layers hold is red, with the layers",
           entity_red(decl, 10_000) and decl["held"] == {"core": 400, "engine": 300})
    expect("an entity one layer holds above its target is red",
           entity_red(dict(decl, held={"core": 600}, wz=600), 500))

    # The verdict and the refusals.
    held = table_of(one_layer)
    lines, refused, said, red = judged(one_layer, held)
    expect("a reading of this tree, its table complete, no claim and no rise: nothing refused",
           refused == [] and any("decl" in line and "GREEN" in line for line in lines))
    _, refused, _, _ = judged(one_layer, held, at="2" * 40)
    expect("a reading of another tree is refused", any("not of this checkout's tree" in r for r in refused))
    dirty = reading(tree, one_layer)
    dirty["measured"]["changed"] = True
    _, refused, _, _ = judge({case: dirty}, tree, [], [], held, fam)
    expect("a reading of a tree with changes not committed is refused", any("not committed" in r for r in refused))
    _, refused, _, _ = judged(spread, table_of(spread), deletes=("Session::seat_wait",))
    expect("a claimed deletion still in the image is refused",
           any("'Session::seat_wait' is still in the image: pico-client-coop-nostd 200 B" in r for r in refused))
    _, refused, said, _ = judged(one_layer, held, deletes=("Session::seat_wait",))
    expect("a claimed deletion gone from the image passes and is said",
           refused == [] and any("deleted 'Session::seat_wait': 0 B" in s for s in said))
    lines, refused, _, red = judged(spread, held)
    expect("a rise of an entity's layer count is refused, and the entity is red",
           any("decl is held in 2 layers" in r for r in refused)
           and any("decl" in line and "RED" in line for line in lines) and red >= 1)
    lowered = dict(held, entity=[dict(r, layers=3) if r["entity"] == "decl" else r for r in held["entity"]])
    _, refused, said, _ = judged(one_layer, lowered)
    expect("a fall of the layer count is said, for the table to take", refused == []
           and any("decl is held in 1 layer(s), 3 in" in s for s in said))
    grown = {"sessions": {"wz": [body("<wz_session_core::SessionTables>::declare", 900,
                                      ["wz_session_core::session_tables"])],
                          "pico": [body("_z_declare_subscriber", 500, ["src/net/primitives.c"])]}}
    lines, refused, _, red = judged(grown, held)
    expect("bytes rising is not refused and is red", refused == [] and red >= 1
           and any("decl" in line and "RED" in line and "+400" in line for line in lines))
    _, refused, _, _ = judged(one_layer, read_table(""))
    expect("a case the table has no row of is refused with the rows to commit",
           any("lacks" in r and 'entity = "decl"' in r and "target = 500" in r for r in refused))
    other_pin = dict(held, entity=[dict(r, pin="p0") for r in held["entity"]])
    _, refused, _, _ = judged(one_layer, other_pin)
    expect("targets of another zenoh-pico pin are refused", any("zenoh-pico p0" in r for r in refused))
    edited = dict(held, entity=[dict(r, target=r["target"] + 1) for r in held["entity"]])
    _, refused, _, _ = judged(one_layer, edited)
    expect("a target that is not zenoh-pico's figure is refused", any("is not zenoh-pico's" in r for r in refused))
    base = {case: reading(tree, one_layer)}
    _, refused, _, _ = judged(spread, table_of(spread), base=base)
    expect("a new body no pending step names in adds is refused",
           any("new body '<wz_capi_coop::engine::Session>::declare_row' (300 B)" in r for r in refused))
    _, refused, said, _ = judged(spread, table_of(spread), adds=("Session::declare_row", "Session::seat_wait"),
                                 base=base)
    expect("a new body a step names is said with its bytes", refused == []
           and any(f"new 'Session::declare_row': {case} 300 B" in s for s in said))
    _, refused, said, _ = judged(one_layer, held, deletes=("Session::seat_wait", "FacesWaited"),
                                 base={case: reading(tree, spread)})
    expect("a deletion the base held is said with its base bytes; one with no body in the base is said "
           "to be unshown", refused == []
           and any("'Session::seat_wait': 0 B in pico-client-coop-nostd (base 200 B)" in s for s in said)
           and any("'FacesWaited': no body of its own in the base's image" in s for s in said))
    _, refused, _, _ = judged(one_layer, held, adds=("Session::nowhere",))
    expect("a body a step calls new that the image does not hold is refused",
           any("'Session::nowhere' has no bytes" in r for r in refused))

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
        expect("a pending record of no step is said",
               any("'S9' is no step" in b for b in pending_claims(root)[3]))

    print(f"  entity-image selftest: {'FAIL' if failures else 'ok'} ({len(failures)} failing)")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
