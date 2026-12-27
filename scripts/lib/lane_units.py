#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the reader of `scripts/lib/lane_units.toml`: what a lane asks of a
machine that no line of it says, how it is cut into parts, and what a machine holds for a flag a lane arms.

The table states its own shape, and has two readers: this module, and the armed-oracle gate of `tools/wz-verify`,
which reads its armings and what provides them. `runci_plan.py` and `armed_oracle_census.py` name its columns as their
own tables, which is where the rest of the tree reads them; `runci_plan.py --selftest` holds this reader."""

from __future__ import annotations

import sys
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
from decl_toml import read_decl_toml  # noqa: E402

LANE_UNITS = "scripts/lib/lane_units.toml"
#: What a part of a lane reads less of the tree than the lane, as `part_reads` says it.
PART_READS = ("legs", "feature", "crate", "table-leg", "product", "verification")
ORACLE_KINDS = ("file", "program", "python-module")

_LISTS = ("needs", "packages", "tools", "modules", "parts")
_WORDS = ("id", "part_key", "part_reads", "product")


class Units(NamedTuple):
    #: What each lane asks, by its id, of the lanes that ask any: the four columns of that name.
    needs: dict[str, list[str]]
    packages: dict[str, list[str]]
    tools: dict[str, list[str]]
    modules: dict[str, list[str]]
    #: Each lane cut into parts: the variable that names a part, and the command that lists them.
    parted: dict[str, tuple[str, list[str]]]
    #: What a part of each lane reads, a word of PART_READS, of the lanes whose parts read less than they do.
    part_reads: dict[str, str]
    #: The action whose product parts a lane, of the lanes parted by one.
    product: dict[str, str]
    guarded: tuple[str, ...]
    #: Each arming flag: the test that reads it, and its oracles as (kind, name).
    armings: dict[str, tuple[str, tuple[tuple[str, str], ...]]]
    #: The package that provides each oracle that is no program.
    provided: dict[tuple[str, str], str]


def _held(what: str, entry: object, words: tuple[str, ...], lists: tuple[str, ...]) -> dict:
    """`entry` as a table of the keys `words`, each a string, and `lists`, each an array of strings, none empty."""
    if not isinstance(entry, dict):
        raise ValueError(f"{LANE_UNITS}: {what} is no table")
    for key, value in entry.items():
        if key in words:
            good = isinstance(value, str) and value != ""
        else:
            good = (key in lists and isinstance(value, list) and value != []
                    and all(isinstance(v, str) and v for v in value))
        if not good:
            raise ValueError(f"{LANE_UNITS}: {what}: `{key}` is no key of it, or holds what the key does not")
    return entry


def _entries(doc: dict, name: str, key: str, words: tuple[str, ...], lists: tuple[str, ...]) -> dict[str, dict]:
    """The `[[name]]` entries of the document by their `key`, which each holds and no two share."""
    out: dict[str, dict] = {}
    for at, entry in enumerate(doc.get(name, []), 1):
        entry = _held(f"[[{name}]] {at}", entry, words, lists)
        if key not in entry or entry[key] in out:
            raise ValueError(f"{LANE_UNITS}: [[{name}]] {at} names no {key}, or one an entry before it names")
        out[entry[key]] = entry
    if not out:
        raise ValueError(f"{LANE_UNITS}: no [[{name}]] entry")
    return out


def read(text: str) -> Units:
    """The table of `text`. ValueError for a key it does not know, an entry named twice, a parted lane short of its
    key or its lister, a part that reads what no word of PART_READS says, or an oracle of no kind."""
    doc = read_decl_toml(text)
    unknown = sorted(set(doc) - {"lane", "guarded", "arming", "provided"})
    if unknown:
        raise ValueError(f"{LANE_UNITS}: no table of it is named {', '.join(unknown)}")
    lanes = _entries(doc, "lane", "id", _WORDS, _LISTS)
    for lane, entry in lanes.items():
        if len(entry) == 1:
            raise ValueError(f"{LANE_UNITS}: lane {lane} says nothing")
        if ("parts" in entry) != ("part_key" in entry) or ("part_reads" in entry and "parts" not in entry):
            raise ValueError(f"{LANE_UNITS}: lane {lane}: a lane in parts names its part_key and its parts")
        if entry.get("part_reads", PART_READS[0]) not in PART_READS:
            raise ValueError(f"{LANE_UNITS}: lane {lane}: part_reads is one of {', '.join(PART_READS)}")
        if (entry.get("part_reads") == "product") != ("product" in entry):
            raise ValueError(f"{LANE_UNITS}: lane {lane}: a lane parted by a product names it, and no other does")
    armings: dict[str, tuple[str, tuple[tuple[str, str], ...]]] = {}
    for flag, entry in _entries(doc, "arming", "flag", ("flag", "test"), ("oracles",)).items():
        oracles = tuple((kind, name) for kind, _, name in (o.partition(":") for o in entry.get("oracles", ())))
        if "test" not in entry or not oracles or any(k not in ORACLE_KINDS or not n for k, n in oracles):
            raise ValueError(f"{LANE_UNITS}: the arming {flag} names its test and its oracles, each "
                             f"`<kind>:<name>` of the kinds {', '.join(ORACLE_KINDS)}")
        armings[flag] = (entry["test"], oracles)
    provided: dict[tuple[str, str], str] = {}
    for name, entry in _entries(doc, "provided", "name", ("kind", "name", "package"), ()).items():
        if entry.get("kind") not in ORACLE_KINDS or "package" not in entry:
            raise ValueError(f"{LANE_UNITS}: the provider of {name} names its kind and its package")
        provided[(entry["kind"], name)] = entry["package"]
    guarded = _held("[guarded]", doc.get("guarded"), (), ("scripts",))
    if "scripts" not in guarded:
        raise ValueError(f"{LANE_UNITS}: [guarded] names its scripts")

    def column(key: str) -> dict:
        return {lane: entry[key] for lane, entry in lanes.items() if key in entry}

    return Units(column("needs"), column("packages"), column("tools"), column("modules"),
                 {lane: (entry["part_key"], entry["parts"]) for lane, entry in lanes.items() if "parts" in entry},
                 column("part_reads"), column("product"), tuple(guarded["scripts"]), armings, provided)


#: The table of the checkout this module is in.
UNITS = read((Path(__file__).resolve().parents[2] / LANE_UNITS).read_text(encoding="utf-8"))


def parted_by(*reads: str) -> tuple[str, ...]:
    """The lanes whose parts read what one of `reads` says, in the table's order."""
    return tuple(lane for lane, word in UNITS.part_reads.items() if word in reads)
