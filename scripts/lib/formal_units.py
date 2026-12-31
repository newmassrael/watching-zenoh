#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the units of Layer FM: each run the judge of the pinned SCE
makes of the models of docs/formal, a unit of the lane of its own.

A unit is what `sce-codegen formal models --manifest <manifest> --list` prints one line for (SCE
docs/adr/0226; the schema `LIST_SCHEMA` of the pinned SCE): the declaration of the manifest,
`<manifest file>/declaration`, then each run TLC searches, inductive run, Houdini entry and
symbolic run, and of a judgement of one machine's properties what it says of the machine, each
guarantee and each invariant (SCE's `units_of`), named `<module>/<unit>` as `--unit` takes it, with its weight,
the files the judge reads to judge it (the modules of its EXTENDS and INSTANCE closure, those
imported from another manifest, its configuration, each where the judge read it, with the sha256
of its content) and its key, under the definition the word `UNIT_KEY_SCHEME` names. Which files
those are is the judge's to say, never this module's: a closure computed here could differ from
what the judge reads. A line is read as that schema states it and no other way (`_list_unit`);
the judge is run from the root, so each path it names is a path of the repository once
normalised (`repo_path`).

THE PRODUCT. The units of a commit are a function of the SCE commit its gitlink names and the
files of docs/formal, so they are made once for those, by bx's product action `formal-units`
(bx.toml; bx docs/rfc/0105), and kept by that key in the fleet: `PRODUCT_FILE` under
`PRODUCT_DIR`, a JSON document of schema `PRODUCT_SCHEMA` whose entries are the units the lines
of the list name, each with its manifest and its part (`product`). A planner reads them by commit (`units_at`,
`bx --product formal-units --at <commit>`) and keeps them by that key, where a machine with no bx
reads them; one with neither has no units of the lane, never units of another key. A plan the
fleet runs has them laid in its copy (`parts`).

THE MEMORY OF A UNIT. The judge gives the tools it runs a heap of the memory it is told (`formal
models --memory`), so what a unit is given is said here, with the unit, and is the same on every
machine: an entry of the product carries `mem_gb`, the whole GB the unit's plan line asks and the
lane hands the judge, and `memory`, what that rests on (`basis`, one of `BASES`) with the
measurement there is:

    measured    the judge ended as declared at `mem_gb`, which is above `max_kb`, the most KB
                `samples` runs of this very unit (its `key`) held, measured at `commit`;
    stale       `samples`, `max_kb` and `commit` are of the unit before its key moved: no
                measurement of this one, which is given `UNMEASURED_GB` or what that one asked,
                whichever is more;
    unmeasured  no measurement: `UNMEASURED_GB`, a bound chosen for every unit and no reading.

The measurements are `MEMORY_RECORD`, a file of the models' directory, so the product's key holds
them; scripts/formal/unit_memory.py takes them and no hand writes one. `read_memory` reads it.

A READER OF THE PRODUCT IGNORES A FIELD IT DOES NOT KNOW, of the document and of an entry: a field
is added under the same schema word, and the word moves only when a field a reader has is taken
away or comes to say something else. `mem_gb` and `memory` were added so, neither without the
other. An entry with neither is one a commit from before them made, and its unit asks what the
lane's entry of lanes.toml declares.

A PART is the name a unit is planned by, `FM:<part>`: `<manifest>.<module>.<unit>`, the
manifest its directory under docs/formal (`root` for docs/formal/models.json), when that is of
the characters a unit name holds and fits `runci_plan.UNIT_NAME_MAX`; else those characters
alone, cut to fit, and `-` and the first ten hexadecimal digits of the sha256 of the name in
full, so a model is never refused for its name. Two units of one part, or of parts that differ
only in case, are a plan this module refuses: the lane names a unit's leg by its part in lowercase. The lane's trace checker is the part `API_TRACE_PART`.

Hosted, a job takes the units by `WZ_FM_SHARD` of `WZ_FM_SHARDS` (`slice_units`): in rounds of N
from the heaviest down, the K-th of each round counted forward in even rounds and back in odd ones.

    python3 scripts/lib/formal_units.py parts              the parts, from the product laid here, a
                                                       line each: `<part>`, and `TAB <GB>` where
                                                       its unit says its memory
    python3 scripts/lib/formal_units.py units --bin BIN [--part P | --shard K --shards N]
                                                       each unit of this tree the pinned judge BIN
                                                       lists, `<part> TAB <manifest> TAB <unit> TAB
                                                       <GB>`
    python3 scripts/lib/formal_units.py product --bin BIN --out FILE
                                                       the product, as the action writes it
    python3 scripts/lib/formal_units.py units-at --at COMMIT
                                                       the units of a commit of the repository this
                                                       runs in, whatever tree is checked out
    python3 scripts/lib/formal_units.py --selftest

UNITS-AT is how another program reads a commit's units, and its answer is a contract: on stdout one
line, a JSON document of schema `PRODUCT_SCHEMA`, the product of the commit's inputs (`units_at`:
the one kept for them, else the one bx lays), and the exit status

    0  answered: the line is on stdout;
    2  refused: no commit of that name here, a product that is not of that schema, or a usage error;
    3  unavailable: the product is not kept here and bx did not lay it (no bx, or its call failed),
       which says nothing of the commit: another machine, or a later call, may answer.

Why is on stderr, and stdout is empty unless the status is 0. Any other status is of no answer.

THE CONSTANTS. TLC starts no search where a module declares a constant its configuration gives no value, and
says so only of the run it was asked for; the modules of the transport chart are written again by the landing
that moves the SCE pin, so a generator that declares one constant more leaves every configuration beside them
short of it, unread until the lane's night. `--check` compares the two with no TLC (`constant_findings`): each
configuration of docs/formal, with the module its manifest runs it on (or, for one no manifest names, the one
module of its directory), gives every constant that module and those it extends declare, and no other name but a
model value: one given as itself (`a = a`) that the value of a constant holds (`Senders = {a, b}`), which TLC
makes with no declaration. The events a manifest states as `outside` are the value of `Outside`, as the judge
gives them.

    python3 scripts/lib/formal_units.py --check
"""

from __future__ import annotations

import contextlib
import hashlib
import io
import json
import os
import posixpath
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Callable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import plan_store  # noqa: E402

#: How the judge is asked for the units of a manifest (`formal models --manifest M --list`, SCE
#: docs/adr/0226), and the schema of a line of its answer, a file of the pinned SCE tree.
LIST_FLAG = "--list"
LIST_SCHEMA = "schemas/sce-formal-unit-list.v1.schema.json"
#: What `LIST_SCHEMA` says of a line of `formal models`: every one of its fields and no other, the kinds of
#: unit, the word of the definition of its key, and its anchored patterns, each matched whole. The selftest
#: holds them to the pinned file, and runs where the pin moves (`ARM_READS`).
LIST_FIELDS = ("unit", "kind", "weight", "inputs", "key", "scheme", "generator")
LIST_KINDS = ("declaration", "run", "inductive", "houdini", "symbolic", "machine", "guarantee", "invariant")
UNIT_KEY_SCHEME = "sce-formal-unit-key.1"
LIST_PATTERNS = {"unit": "^[^/]+/.+$", "key": "^[0-9a-f]{64}$", "generator": "^([0-9a-f]{64}|unavailable)$",
                 "sha256": "^[0-9a-f]{64}$"}
#: What the schema says only of the list of a seams manifest (`formal seams --list-units`, SCE docs/adr/0238), which
#: wz does not ask for: the kind of its units, and the registry packages a Rust body is built from. Known and not
#: used: a line that holds either is refused as one of another shape.
SEAMS_FIELDS = ("packages",)
SEAMS_KINDS = ("implementation",)
#: What the build-free arm reads of the tree (`changed_gate_selftests.py`): the pin, whose schema the reader is held to.
#: And what `--check` reads: the models and their configurations, and the pin, whose modules the generated ones extend.
ARM_READS = {"--selftest": ("vendor/sce",),
             "--check": ("docs/formal/**/*.tla", "docs/formal/**/*.cfg", "docs/formal/**/models.json", "vendor/sce")}
#: The schema word of the product.
PRODUCT_SCHEMA = "wz-formal-units/1"
#: The product action of bx.toml that makes the units, and where it lays them.
PRODUCT_ACTION = "formal-units"
PRODUCT_DIR = "products/formal-units"
PRODUCT_FILE = "units.json"
#: The flag of bx that lays a product (bx docs/rfc/0105).
PRODUCT_FLAG = "--product"
#: The plan store the products are kept in by their key (`plan_store.store`).
STORE = "lane-digest/formal-units"
#: The lane, the directory of its models and the part of its trace checker.
LANE = "FM"
FORMAL_ROOT = "docs/formal/"
API_TRACE_PART = "api-trace"
#: What the product is a function of: the models, the judge (its gitlink, whose commit fixes its
#: sources and its Cargo.lock) and the code that reads its list. The other inputs of the action
#: `formal-units` (bx.toml) only find or build that judge.
PRODUCT_INPUTS = ("docs/formal", "vendor/sce", "scripts/lib/formal_units.py")
#: The manifests the judge reads, as the lane globs them (`layer_fm_formal_models`).
MANIFEST_GLOBS = ("docs/formal/models.json", "docs/formal/*/models.json")
#: What a unit's name may hold and how long it may be (`runci_plan.UNIT_NAME`, `UNIT_NAME_MAX`).
UNIT_NAME_MAX = 128
_PART_CHARS = re.compile(r"[A-Za-z0-9._-]+")
_NOT_PART = re.compile(r"[^A-Za-z0-9._-]+")
_SUFFIX_HEX = 10
_SHA256 = re.compile(r"[0-9a-f]{64}")
#: What `unit_line` prefixes the hash of a unit's entry with, as the digest of a part lists it.
UNIT_LINE = "formal-unit:"
#: The measurements of what each unit holds (module docstring, THE MEMORY OF A UNIT), and their schema.
MEMORY_RECORD = "docs/formal/unit-memory.json"
MEMORY_SCHEMA = "wz-formal-unit-memory/1"
#: The GB of a unit nothing measured: the `mem_gb` the lane's entry of lanes.toml declares, which
#: the selftest of scripts/formal/unit_memory.py holds it to.
UNMEASURED_GB = 8
#: What a unit's memory rests on.
MEASURED, STALE, UNMEASURED = BASES = ("measured", "stale", "unmeasured")
KB_OF_GB = 1 << 20


class Memory(NamedTuple):
    """The memory of one unit (module docstring, THE MEMORY OF A UNIT): its GB, what they rest on,
    and the measurement, None in each field where there is none."""
    mem_gb: int
    basis: str
    samples: int | None = None
    max_kb: int | None = None
    commit: str | None = None


class Unit(NamedTuple):
    """One unit of the product: its part, its manifest, the judge's name of it, its kind and
    weight, its key, each file the judge reads for it, a path of the repository with the sha256 of
    its content, and its memory, None in a product of before it was said."""
    part: str
    manifest: str
    unit: str
    kind: str
    weight: int
    key: str
    inputs: tuple[tuple[str, str], ...]
    memory: Memory | None = None

    @property
    def mem_gb(self) -> int | None:
        """The GB its memory is, None where it says none."""
        return None if self.memory is None else self.memory.mem_gb


class Refused(ValueError):
    """A plan or a product this module does not take, said by what is wrong."""


class Unavailable(Refused):
    """No product can be had here: the machine has no bx to make or read it (a hosted runner)."""


def part_name(manifest: str, unit: str) -> str:
    """The part a unit of `manifest` named `unit` (`<module>/<unit>`) is planned by (module
    docstring)."""
    if not manifest.startswith(FORMAL_ROOT) or not manifest.endswith("models.json"):
        raise Refused(f"{manifest} is no manifest of {FORMAL_ROOT}")
    module, slash, rest = unit.partition("/")
    if not slash or not module or not rest:
        raise Refused(f"{manifest}: unit {unit!r} is no <module>/<unit>")
    where = manifest[len(FORMAL_ROOT):-len("models.json")].strip("/")
    raw = f"{where.replace('/', '.') if where else 'root'}.{module}.{rest}"
    budget = UNIT_NAME_MAX - len(LANE) - 1
    if _PART_CHARS.fullmatch(raw) and raw[0].isalnum() and len(raw) <= budget:
        return raw
    suffix = "-" + hashlib.sha256(raw.encode("utf-8")).hexdigest()[:_SUFFIX_HEX]
    clean = _NOT_PART.sub("-", raw)
    if not clean[0].isalnum():
        clean = "u" + clean
    return clean[:budget - len(suffix)] + suffix


def repo_path(manifest: str, path: object) -> str:
    """A path the judge names for a unit of `manifest`, where it read the file from the root it
    was run in (`list_with`), as a path of the repository; Refused for one that is absolute,
    leaves the repository or names no file."""
    if not isinstance(path, str) or not path or path.startswith("/") or "\\" in path:
        raise Refused(f"{manifest}: input {path!r} is no relative path")
    joined = posixpath.normpath(path)
    if joined in (".", "..") or joined.startswith("../"):
        raise Refused(f"{manifest}: input {path!r} leaves the repository")
    return joined


def _matches(field: str, value: object) -> bool:
    """Whether `value` is a string the anchored pattern `LIST_PATTERNS[field]` matches whole."""
    return isinstance(value, str) and re.fullmatch(LIST_PATTERNS[field][1:-1], value) is not None


def _count(value: object) -> int | None:
    """`value` as the schema's integer from 1 (a number with no fraction), else None."""
    if isinstance(value, float) and value.is_integer():
        value = int(value)
    if not isinstance(value, int) or isinstance(value, bool) or value < 1:
        return None
    return value


def _list_unit(manifest: str, line: object) -> tuple[str, str, int, str, tuple[tuple[str, str], ...]]:
    """(unit, kind, weight, key, inputs) of one line of the judge's list, the inputs as paths of
    the repository, sorted; Refused for a line `LIST_SCHEMA` does not admit, or one that names a
    file twice."""
    if not isinstance(line, dict) or set(line) != set(LIST_FIELDS):
        held = set(line) if isinstance(line, dict) else set()
        lacking, other = sorted(set(LIST_FIELDS) - held), sorted(held - set(LIST_FIELDS))
        said = "".join([f", lacking {', '.join(lacking)}" if lacking else "",
                        f", with {', '.join(other)}" if other else ""])
        raise Refused(f"{manifest}: a list line of no schema {LIST_SCHEMA}{said}: {line!r}")
    unit, kind, key, inputs = (line[k] for k in ("unit", "kind", "key", "inputs"))
    if line["scheme"] != UNIT_KEY_SCHEME:
        raise Refused(f"{manifest}: a list line keys its unit under {line['scheme']!r}, not {UNIT_KEY_SCHEME}")
    if not _matches("unit", unit):
        raise Refused(f"{manifest}: unit {unit!r} is no <module>/<unit>")
    if not isinstance(kind, str) or kind not in LIST_KINDS:
        raise Refused(f"{manifest}: unit {unit}: kind {kind!r} is none of {', '.join(LIST_KINDS)}")
    weight = _count(line["weight"])
    if weight is None:
        raise Refused(f"{manifest}: unit {unit}: weight {line['weight']!r} is no count from 1")
    if not _matches("key", key):
        raise Refused(f"{manifest}: unit {unit}: key {key!r} is no sha256")
    if not _matches("generator", line["generator"]):
        raise Refused(f"{manifest}: unit {unit}: generator {line['generator']!r} is no digest of its sources")
    if not isinstance(inputs, list):
        raise Refused(f"{manifest}: unit {unit}: inputs {inputs!r} is no list")
    read: dict[str, str] = {}
    for given in inputs:
        if not isinstance(given, dict) or set(given) != {"path", "sha256"}:
            raise Refused(f"{manifest}: unit {unit}: input {given!r} is no {{path, sha256}}")
        if not _matches("sha256", given["sha256"]):
            raise Refused(f"{manifest}: unit {unit}: input {given['path']!r} has no sha256")
        path = repo_path(manifest, given["path"])
        if path in read:
            raise Refused(f"{manifest}: unit {unit}: input {path} is listed twice")
        read[path] = given["sha256"]
    return unit, kind, weight, key, tuple(sorted(read.items()))


class Measured(NamedTuple):
    """One measurement of `MEMORY_RECORD`: the key of the unit it was taken of, the GB the judge
    ended as declared at, how many runs, the most KB one held, the workers each was given and the
    commit they ran at."""
    key: str
    mem_gb: int
    samples: int
    max_kb: int
    workers: int
    commit: str


#: The measurements by (manifest, unit).
Measurements = dict[tuple[str, str], Measured]


def gb_above(max_kb: int) -> int:
    """The least whole GB above `max_kb` KB."""
    return max_kb // KB_OF_GB + 1


def _whole(value: object) -> bool:
    """Whether `value` is an integer from 1."""
    return isinstance(value, int) and not isinstance(value, bool) and value >= 1


def _is_commit(value: object) -> bool:
    return isinstance(value, str) and re.fullmatch("[0-9a-f]{40}", value) is not None


def read_memory(text: str) -> Measurements:
    """The measurements `text` (a `MEMORY_RECORD`) holds; Refused for one of another schema, a row
    of another shape, a unit measured twice, or one whose GB are not above what it held."""
    try:
        doc = json.loads(text)
    except ValueError as err:
        raise Refused(f"{MEMORY_RECORD} is no JSON: {err}") from err
    if not isinstance(doc, dict) or doc.get("schema") != MEMORY_SCHEMA or not isinstance(doc.get("units"), list):
        raise Refused(f"{MEMORY_RECORD} is no {MEMORY_SCHEMA} document")
    out: Measurements = {}
    for row in doc["units"]:
        if not isinstance(row, dict) or set(row) != {"manifest", "unit", *Measured._fields}:
            raise Refused(f"{MEMORY_RECORD}: a row of another shape: {row!r}")
        at = (row["manifest"], row["unit"])
        if not all(isinstance(name, str) and name for name in at):
            raise Refused(f"{MEMORY_RECORD}: a row names no manifest and unit: {row!r}")
        if at in out:
            raise Refused(f"{MEMORY_RECORD}: {at[0]}: unit {at[1]} is measured twice")
        counts = all(_whole(row[k]) for k in ("mem_gb", "samples", "max_kb", "workers"))
        if not counts or not _matches("key", row["key"]) or not _is_commit(row["commit"]):
            raise Refused(f"{MEMORY_RECORD}: {at[0]}: unit {at[1]}: no measurement: {row!r}")
        if row["mem_gb"] < gb_above(row["max_kb"]):
            raise Refused(f"{MEMORY_RECORD}: {at[0]}: unit {at[1]}: {row['mem_gb']} GB are not above the "
                          f"{row['max_kb']} KB it held")
        out[at] = Measured(**{k: row[k] for k in Measured._fields})
    return out


def memory_text(rows: Measurements) -> str:
    """The one text of `MEMORY_RECORD` holding `rows`, by manifest and unit."""
    units = [{"manifest": m, "unit": u, **rows[m, u]._asdict()} for m, u in sorted(rows)]
    return json.dumps({"schema": MEMORY_SCHEMA, "units": units}, indent=1) + "\n"


def measurements(root: Path) -> Measurements:
    """What the tree at `root` records; none where it holds no record."""
    try:
        text = (root / MEMORY_RECORD).read_text(encoding="utf-8")
    except FileNotFoundError:
        return {}
    return read_memory(text)


def memory_of(rows: Measurements, manifest: str, unit: str, key: str) -> Memory:
    """The memory of the unit keyed `key`, of what `rows` measured (module docstring)."""
    row = rows.get((manifest, unit))
    if row is None:
        return Memory(UNMEASURED_GB, UNMEASURED)
    if row.key == key:
        return Memory(row.mem_gb, MEASURED, row.samples, row.max_kb, row.commit)
    return Memory(max(row.mem_gb, UNMEASURED_GB), STALE, row.samples, row.max_kb, row.commit)


def product(lists: dict[str, list[object]], rows: Measurements | None = None) -> dict:
    """The product (module docstring) of the list lines of each manifest: every unit with its
    part and its memory by the measurements `rows`, the heaviest first. Refused for a line that does not read, a unit named twice in a
    manifest, a unit that reads no file, or two units of one part."""
    units: list[Unit] = []
    for manifest in sorted(lists):
        seen: set[str] = set()
        for line in lists[manifest]:
            unit, kind, weight, key, inputs = _list_unit(manifest, line)
            if unit in seen:
                raise Refused(f"{manifest}: unit {unit} is listed twice")
            seen.add(unit)
            # The part's digest reads what its unit reads; one that reads nothing is no unit the
            # judge lists, every one of which reads its module or its configuration.
            if not inputs:
                raise Refused(f"{manifest}: unit {unit}: no inputs, though the judge reads its modules")
            units.append(Unit(part_name(manifest, unit), manifest, unit, kind, weight, key, inputs,
                              memory_of(rows or {}, manifest, unit, key)))
    _distinct(units)
    units.sort(key=lambda u: (-u.weight, u.part))
    return document(units)


def document(units: list[Unit]) -> dict:
    """The product whose units are `units`, in their order, as `read_product` reads it."""
    return {"schema": PRODUCT_SCHEMA,
            "units": [{"part": u.part, "manifest": u.manifest, "unit": u.unit, "kind": u.kind,
                       "weight": u.weight, "key": u.key,
                       "inputs": [{"path": p, "sha256": h} for p, h in u.inputs],
                       **({} if u.memory is None else {"mem_gb": u.memory.mem_gb, "memory": {
                           k: v for k, v in u.memory._asdict().items() if k != "mem_gb" and v is not None}})}
                      for u in units]}


def _entry_memory(manifest: str, unit: str, entry: dict) -> Memory | None:
    """The memory an entry of the product says, the fields of `memory` this reader does not know left
    unread; None for an entry that says none. Refused for one that does not say both its GB and what
    they rest on, or lacks the measurement that basis has."""
    if "mem_gb" not in entry and "memory" not in entry:
        return None
    mem_gb, said = entry.get("mem_gb"), entry.get("memory")
    if not isinstance(said, dict) or not _whole(mem_gb) or said.get("basis") not in BASES:
        raise Refused(f"{manifest}: unit {unit}: memory {mem_gb!r}, {said!r} says no GB and what they rest on")
    if said["basis"] == UNMEASURED:
        return Memory(mem_gb, UNMEASURED)
    samples, max_kb, commit = (said.get(k) for k in ("samples", "max_kb", "commit"))
    if not _whole(samples) or not _whole(max_kb) or not _is_commit(commit):
        raise Refused(f"{manifest}: unit {unit}: memory {said!r} names no measurement")
    return Memory(mem_gb, said["basis"], samples, max_kb, commit)


def _product_unit(entry: object) -> Unit:
    """One unit of the product; Refused for an entry of another shape, inputs that are not sorted
    paths of the repository, or a part that is not its unit's name."""
    if not isinstance(entry, dict) or not isinstance(entry.get("manifest"), str):
        raise Refused(f"a unit of the product names no manifest: {entry!r}")
    manifest = entry["manifest"]
    unit, kind, key, given = (entry.get(k) for k in ("unit", "kind", "key", "inputs"))
    if not isinstance(unit, str) or not isinstance(kind, str) or not kind:
        raise Refused(f"{manifest}: a product entry names no unit and kind: {entry!r}")
    weight = entry.get("weight")
    if not isinstance(weight, int) or isinstance(weight, bool) or weight < 1:
        raise Refused(f"{manifest}: unit {unit}: weight {weight!r} is no count from 1")
    if not isinstance(key, str) or not key:
        raise Refused(f"{manifest}: unit {unit}: no key")
    if not isinstance(given, list) or not given:
        raise Refused(f"{manifest}: unit {unit}: no inputs, though the judge reads its modules")
    inputs: list[tuple[str, str]] = []
    for item in given:
        if not isinstance(item, dict) or set(item) != {"path", "sha256"}:
            raise Refused(f"{manifest}: unit {unit}: input {item!r} is no {{path, sha256}}")
        path, digest = item["path"], item["sha256"]
        if not _matches("sha256", digest):
            raise Refused(f"{manifest}: unit {unit}: input {path!r} has no sha256")
        whole = isinstance(path, str) and path != "" and "\\" not in path and all(
            s not in ("", ".", "..") for s in path.split("/"))
        if not whole or (inputs and inputs[-1][0] >= path):
            raise Refused(f"{manifest}: unit {unit}: the product's inputs are no sorted paths of the repository")
        inputs.append((path, digest))
    if entry.get("part") != part_name(manifest, unit):
        raise Refused(f"{manifest}: unit {unit} is part {entry.get('part')!r}, not {part_name(manifest, unit)!r}")
    return Unit(entry["part"], manifest, unit, kind, weight, key, tuple(inputs), _entry_memory(manifest, unit, entry))


def _distinct(units: list[Unit]) -> None:
    """Refused for two units of one part, or of parts that differ only in case: the lane names a
    unit's leg by its part in lowercase (`layer_fm_formal_models`)."""
    parts: dict[str, Unit] = {}
    for u in units:
        if u.part.lower() == API_TRACE_PART:
            raise Refused(f"{u.manifest}: unit {u.unit} takes the part {API_TRACE_PART}, the trace checker's")
        other = parts.setdefault(u.part.lower(), u)
        if other is not u:
            raise Refused(f"units {other.manifest}:{other.unit} and {u.manifest}:{u.unit} are both part {u.part}"
                          + ("" if other.part == u.part else f" ({other.part}) in lowercase"))


def read_product(text: str) -> list[Unit]:
    """The units of a product, in its order; Refused for one of another schema or shape, or one
    whose part is not the name of its unit (`part_name`)."""
    try:
        doc = json.loads(text)
    except ValueError as err:
        raise Refused(f"the product is no JSON: {err}") from err
    if not isinstance(doc, dict) or doc.get("schema") != PRODUCT_SCHEMA or not isinstance(doc.get("units"), list):
        raise Refused(f"the product is no {PRODUCT_SCHEMA} document")
    units = [_product_unit(entry) for entry in doc["units"]]
    _distinct(units)
    return units


def unit_line(unit: Unit) -> str:
    """What the digest of the unit's part lists the product with in place of its file: the unit's
    entry alone, hashed field by field. Its memory is not
    of them: the part's plan line, which the digest holds too, says it (`mem_of`)."""
    fields = [unit.part, unit.manifest, unit.unit, unit.kind, str(unit.weight), unit.key]
    fields += [f"{p}\0{h}" for p, h in unit.inputs]
    return UNIT_LINE + hashlib.sha256("\0".join(fields).encode("utf-8")).hexdigest()


def parts_of(units: list[Unit]) -> list[str]:
    """The parts of the lane: the trace checker's, then each unit's."""
    return [API_TRACE_PART, *(u.part for u in units)]


def mem_of(units: list[Unit]) -> dict[str, int]:
    """The GB of each part whose unit says its memory; the trace checker's, and a unit of a product
    from before it was said, ask what the lane declares."""
    return {u.part: u.mem_gb for u in units if u.mem_gb is not None}


def slice_units(units: list[Unit], shard: int, shards: int) -> list[Unit]:
    """The units job `shard` of `shards` takes (module docstring), of units the heaviest first."""
    if not 0 <= shard < shards:
        raise Refused(f"shard {shard} of {shards} is no shard")
    out: list[Unit] = []
    for start in range(0, len(units), shards):
        at = start + (shard if (start // shards) % 2 == 0 else shards - 1 - shard)
        if at < len(units):
            out.append(units[at])
    return out


def manifests(root: Path) -> list[str]:
    """The manifests of the tree at `root` the judge reads, sorted."""
    found = {p.relative_to(root).as_posix() for g in MANIFEST_GLOBS for p in root.glob(g) if p.is_file()}
    return sorted(found)


#: Where the pinned SCE tree holds the modules the generated ones extend and this repository does not: its semantics,
#: and the folds the judge writes beside each run.
SEMANTICS_ROOTS = ("vendor/sce/docs/formal", "vendor/sce/sce-build/crates/formal/src/formal/iteration")
#: The modules of the tools themselves, which declare no constant.
TOOL_MODULES = frozenset({"Apalache", "Bags", "FiniteSets", "Integers", "Naturals", "Reals", "Sequences", "TLAPS",
                          "TLC", "TLCExt", "Variants"})
#: The constant the judge gives a run from the events its manifest states (SCE docs/adr/0146).
OUTSIDE = "Outside"
#: The words a configuration's statements begin with, each of which ends the constants before it.
CONFIG_WORDS = ("ACTION_CONSTRAINT", "ACTION_CONSTRAINTS", "ALIAS", "CHECK_DEADLOCK", "CONSTANT", "CONSTANTS",
                "CONSTRAINT", "CONSTRAINTS", "INIT", "INVARIANT", "INVARIANTS", "NEXT", "POSTCONDITION",
                "PROPERTIES", "PROPERTY", "SPECIFICATION", "SYMMETRY", "VIEW")
_CONFIG_WORD = re.compile(r"\b(" + "|".join(sorted(CONFIG_WORDS, key=len, reverse=True)) + r")\b")
_QUIET = re.compile(r'"(?:\\.|[^"\\])*"|\\\*[^\n]*|\(\*')
_COMMENT_EDGE = re.compile(r"\(\*|\*\)")
_TLA_NAME = r"[A-Za-z_]\w*"
_CONSTANT = rf"{_TLA_NAME}(?:\s*\(\s*_(?:\s*,\s*_)*\s*\))?"
_CONSTANTS = re.compile(rf"^[ \t]*CONSTANTS?\s+({_CONSTANT}(?:\s*,\s*{_CONSTANT})*)", re.M)
_EXTENDS = re.compile(rf"^[ \t]*EXTENDS\s+({_TLA_NAME}(?:\s*,\s*{_TLA_NAME})*)", re.M)
_DEFINED = re.compile(rf"^[ \t]*({_TLA_NAME})[ \t]*(?:\([^)]*\))?[ \t]*==(?!=)", re.M)
_GIVEN = re.compile(rf"({_TLA_NAME})\s*(=|<-)")
_AS_ITSELF = re.compile(rf"\b({_TLA_NAME})\s*=\s*\1\b")


def tla_code(text: str) -> str:
    """`text`, a module or a configuration, with its comments and what its strings hold left out."""
    out: list[str] = []
    depth = at = 0
    while at < len(text):
        m = (_COMMENT_EDGE if depth else _QUIET).search(text, at)
        if not depth:
            out.append(text[at:m.start() if m else len(text)])
        if m is None:
            break
        at = m.end()
        depth += (m.group() == "(*") - (m.group() == "*)")
        if m.group()[0] == '"':
            out.append('""')
    return "".join(out)


class Module(NamedTuple):
    """What a TLA+ module says of its own: the modules it extends, the constants it declares and the
    operators it defines."""

    extends: tuple[str, ...]
    constants: frozenset[str]
    defines: frozenset[str]


def read_module(text: str) -> Module:
    code = tla_code(text)
    return Module(tuple(n for m in _EXTENDS.finditer(code) for n in re.findall(_TLA_NAME, m[1])),
                  frozenset(re.match(_TLA_NAME, c.strip())[0] for m in _CONSTANTS.finditer(code)
                            for c in re.findall(_CONSTANT, m[1])),
                  frozenset(_DEFINED.findall(code)))


def _given(text: str) -> str:
    """What stands under the CONSTANTS of a configuration."""
    parts = _CONFIG_WORD.split(tla_code(text))
    return "\n".join(body for word, body in zip(parts[1::2], parts[2::2]) if word in ("CONSTANT", "CONSTANTS"))


def read_config(text: str) -> dict[str, str]:
    """The names the CONSTANTS of a configuration give, each with the word it gives it by, `=` or `<-`."""
    return dict(_GIVEN.findall(_given(text)))


def model_values(text: str) -> frozenset[str]:
    """The names the CONSTANTS of a configuration give as themselves and another's value there holds."""
    given = _given(text)
    held = set(re.findall(_TLA_NAME, _GIVEN.sub(" ", _AS_ITSELF.sub(" ", given))))
    return frozenset(_AS_ITSELF.findall(given)) & held


def runs_of(manifest: dict) -> dict[tuple[str, str], bool]:
    """Each configuration the runs of a manifest name with the module it is of, and whether the judge gives it
    `Outside`: a run states the module, or is of its model's, and a symbolic run has the events of the run it names."""
    runs: dict[tuple[str, str], bool] = {}

    def walk(at: object, module: str, outside: frozenset[str]) -> None:
        if isinstance(at, list):
            for x in at:
                walk(x, module, outside)
        elif isinstance(at, dict):
            module = at.get("module", module)
            if isinstance(at.get("config"), str):
                key = (at["config"], module)
                runs[key] = runs.get(key, False) or "outside" in at or at.get("run") in outside
            for x in at.values():
                walk(x, module, outside)

    for model in manifest.get("models") or []:
        walk(model, "", frozenset(r["config"] for r in model.get("runs") or [] if "outside" in r))
    return runs


def constant_findings(root: Path) -> tuple[list[str], int]:
    """Each configuration of the models under `root` that does not give the constants its module and those it extends
    declare, or that gives another name, and how many were compared; Refused for a module or a file that cannot be read."""
    formal = root / FORMAL_ROOT
    read: dict[Path, Module] = {}

    def text_of(path: Path) -> str:
        try:
            return path.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as err:
            raise Refused(f"{path.relative_to(root)}: {err}") from err

    def closure(name: str, near: Path) -> tuple[frozenset[str], frozenset[str]]:
        """What `name`, extended by a module of the directory `near`, declares and defines with all it extends."""
        places = [near, *(p for p in near.parents if p == formal or formal in p.parents),
                  *(root / r for r in SEMANTICS_ROOTS)]
        constants: set[str] = set()
        defines: set[str] = set()
        todo, seen = [name], set()
        while todo:
            at = todo.pop()
            if at in seen or at in TOOL_MODULES:
                continue
            seen.add(at)
            path = next((p / f"{at}.tla" for p in places if (p / f"{at}.tla").is_file()), None)
            if path is None:
                raise Refused(f"{near.relative_to(root)}: the module {at}, which {name} extends or is, is neither here"
                              f" nor in the pinned SCE tree")
            if path not in read:
                read[path] = read_module(text_of(path))
            constants |= read[path].constants
            defines |= read[path].defines
            todo += read[path].extends
        return frozenset(constants), frozenset(defines)

    of: dict[tuple[Path, str], bool] = {}
    for manifest in manifests(root):
        near = (root / manifest).parent
        try:
            told = runs_of(json.loads(text_of(root / manifest)))
        except ValueError as err:
            raise Refused(f"{manifest} is no JSON: {err}") from err
        of.update({(near / config, module): outside for (config, module), outside in told.items()})
    named = {config for config, _ in of}
    for config in sorted(formal.rglob("*.cfg")):
        if config not in named:
            beside = sorted(config.parent.glob("*.tla"))
            if len(beside) != 1:
                raise Refused(f"{config.relative_to(root)}: no manifest names it, and its directory holds"
                              f" {len(beside)} modules, so which it is of is not said")
            of[config, beside[0].stem] = False
    if not of:
        raise Refused(f"no configuration under {FORMAL_ROOT}")
    findings = []
    for (config, module), outside in sorted(of.items()):
        declared, defined = closure(module, config.parent)
        said = text_of(config)
        given, values = read_config(said), model_values(said)
        where = f"{config.relative_to(root)} ({module})"
        short = sorted(declared - given.keys() - ({OUTSIDE} if outside else set()))
        if short:
            findings.append(f"{where} gives no value to {', '.join(short)}, which TLC starts no search without")
        # An operator may be replaced by another (`<-`), and by nothing else.
        spare = sorted(n for n, how in given.items()
                       if n not in declared | values and not (how == "<-" and n in defined))
        if spare:
            findings.append(f"{where} gives {', '.join(spare)}, which neither the module nor one it extends declares")
    return findings, len(of)


#: How a program is run: its argv and the directory it runs in, to its end, its output kept;
#: OSError when it cannot start. `system_run` is the machine's, and only `main`'s caller and
#: `bx_product` hand it on, so the selftest runs no program.
Run = Callable[[list[str], Path], subprocess.CompletedProcess]


def system_run(argv: list[str], cwd: Path) -> subprocess.CompletedProcess:
    """`Run` on this machine, in an environment that names no repository a hook named, so git
    and bx find the one `cwd` is in."""
    return subprocess.run(argv, cwd=cwd, capture_output=True, text=True, check=False, env=_git_env())


def list_with(binary: str, root: Path, run: Run) -> dict:
    """The product of the tree at `root` as the judge `binary` lists its units, each manifest
    asked once from `root` (`formal models --manifest M --list`), and as the tree records what each
    holds (`measurements`); Refused for a manifest the judge cannot list."""
    lists: dict[str, list[object]] = {}
    for manifest in manifests(root):
        done = run([binary, "formal", "models", "--manifest", manifest, LIST_FLAG], root)
        if done.returncode != 0:
            raise Refused(f"{manifest}: the judge could not list its units (exit {done.returncode}): "
                          f"{(done.stderr or done.stdout).strip()}")
        lines: list[object] = []
        for text in done.stdout.splitlines():
            if text.strip():
                try:
                    lines.append(json.loads(text))
                except ValueError as err:
                    raise Refused(f"{manifest}: a list line is no JSON: {err}: {text!r}") from err
        lists[manifest] = lines
    if not lists:
        raise Refused(f"no manifest of {FORMAL_ROOT} at {root}")
    return product(lists, measurements(root))


#: The units each product read in this process, by `product_key` (`units_at`).
_AT: dict[str, list[Unit]] = {}


def bx_product(root: Path, commit: str, into: Path) -> Path:
    """The product of `commit` laid into `into` by bx, which makes it once for its key and keeps
    it (`bx --product`, bx docs/rfc/0105): the path of its file."""
    return _product_by(shutil.which("bx"), system_run, root, commit, into)


def _product_by(bx: str | None, run: Run, root: Path, commit: str, into: Path) -> Path:
    """`bx_product` by the bx at `bx` (None: there is none here), run by `run`. Any failure of
    it is no product to be had here, never a tree refused: no bx says in a form a program reads
    whether it makes products, and one that does not fails the call as one whose judge fails it
    does, so the two cannot be told apart."""
    if bx is None:
        raise Unavailable(f"no bx on PATH here to have the product of {commit[:12]} made or read")
    argv = [bx, PRODUCT_FLAG, PRODUCT_ACTION, "--at", commit, "--into", str(into)]
    try:
        done = run(argv, root)
    except OSError as err:
        raise Unavailable(f"`{' '.join(argv)}` cannot be run: {err}") from err
    if done.returncode != 0:
        raise Unavailable(f"`{' '.join(argv)}` failed (exit {done.returncode}): "
                          f"{(done.stderr or done.stdout).strip()}")
    return into / PRODUCT_DIR / PRODUCT_FILE


#: What a caller hands `units_at` to have a commit's product laid: (root, commit, into) to the
#: path of the product's file under `into`.
Lay = Callable[[Path, str, Path], Path]
#: How a caller of `units_at` has a commit's product laid: `bx_product`, or a selftest's.
LAY: Lay = bx_product


def product_key(root: Path, commit: str, run: Run) -> str:
    """What names the product of `commit` here: the object of each of `PRODUCT_INPUTS` there, as
    git lists them, so two commits that leave them alike share one product."""
    done = run(["git", "-C", str(root), "ls-tree", "--full-tree", commit, "--", *PRODUCT_INPUTS], root)
    if done.returncode != 0:
        raise Refused(f"git cannot list {commit[:12]}: {done.stderr.strip()}")
    return done.stdout


def _git_env() -> dict[str, str]:
    """The environment git is run in: none of the repository a hook names, so `-C` finds it."""
    return {k: v for k, v in os.environ.items() if k not in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE")}


def stored_at(store: Path, key: str) -> Path:
    """Where `store` keeps the product named `key`: the sha256 of the key."""
    return store / f"{hashlib.sha256(key.encode('utf-8', 'surrogateescape')).hexdigest()}.json"


def units_at(root: Path, commit: str, key: str, store: Path | None, lay: Lay) -> list[Unit]:
    """The units of `commit` of the repository at `root`, once a process for each product: `key`,
    its `product_key` as the caller's git lists it (one that reads objects of its own, as a plan of
    a changed tree does). The product is the one `store` keeps under that key, else the one `lay`
    lays, which `store` then keeps: a product is named by what it is made of, so one kept is the
    one bx would lay, and a machine with no bx reads it there. With neither, `Unavailable`: there
    is no other way to these units, and none to another key."""
    if key not in _AT:
        kept = None if store is None else stored_at(store, key)
        text = None
        if kept is not None:
            try:
                text = plan_store.read_text(kept)
            except OSError:
                text = None
        if text is None:
            with tempfile.TemporaryDirectory(prefix="wz-formal-units-") as tmp:
                laid = lay(Path(root), commit, Path(tmp))
                try:
                    text = laid.read_text(encoding="utf-8")
                except OSError as err:
                    raise Refused(f"the product of {commit[:12]} is not where it is laid ({laid}): {err}") from err
            units = read_product(text)
            if kept is not None:
                try:
                    plan_store.write_text(kept, text)
                except OSError:
                    pass  # a store that cannot keep it keeps nothing; the next plan lays it again
        else:
            units = read_product(text)
        _AT[key] = units
    return _AT[key]



def commit_of(root: Path, rev: str, run: Run) -> str:
    """The id of the commit `rev` names in the repository at `root`; Refused when it names none."""
    argv = ["git", "-C", str(root), "rev-parse", "--verify", "--quiet", "--end-of-options", f"{rev}^{{commit}}"]
    try:
        done = run(argv, root)
    except OSError as err:
        raise Refused(f"git cannot be run: {err}") from err
    if done.returncode != 0:
        raise Refused(f"{rev!r} names no commit of the repository at {root}")
    return done.stdout.strip()


def product_store() -> Path:
    """Where the products are kept on this machine (`STORE`); Refused where the environment names no
    store that can be."""
    try:
        return plan_store.store(STORE)
    except ValueError as err:
        raise Refused(str(err)) from err


#: The statuses `main` ends with (module docstring, UNITS-AT).
ANSWERED, REFUSED, UNAVAILABLE = 0, 2, 3


def main(argv: list[str], here: Path, run: Run, lay: Lay, store: Path | None = None) -> int:
    """The command `argv` names, run from the tree at `here`, its programs by `run`; a commit's
    product laid by `lay` and kept in `store` (`product_store` when not given)."""
    import argparse

    ap = argparse.ArgumentParser(prog="formal_units.py", description=__doc__.split("\n\n")[0])
    ap.add_argument("command", nargs="?", choices=("parts", "units", "product", "units-at"))
    ap.add_argument("--at", metavar="COMMIT")
    ap.add_argument("--bin", metavar="BIN")
    ap.add_argument("--part", metavar="PART")
    ap.add_argument("--shard", type=int, default=0)
    ap.add_argument("--shards", type=int, default=1)
    ap.add_argument("--out", metavar="FILE")
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--check", action="store_true")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.check:
        if len(argv) != 1:
            ap.error("--check takes nothing beside it")
        try:
            findings, compared = constant_findings(here)
        except Refused as err:
            print(f"formal-units: {err}", file=sys.stderr)
            return REFUSED
        for finding in findings:
            print(f"formal-units: FAIL {finding}")
        if not findings:
            print(f"formal-units: OK, {compared} configurations give the constants their modules declare")
        return int(bool(findings))
    if (args.command == "units-at") != (args.at is not None):
        ap.error("units-at takes --at COMMIT, and no other command does")
    try:
        if args.command == "units-at":
            if args.bin or args.part or args.out or args.shard or args.shards != 1:
                ap.error("units-at takes --at alone")
            commit = commit_of(here, args.at, run)
            units = units_at(here, commit, product_key(here, commit, run), store or product_store(), lay)
            print(json.dumps(document(units), sort_keys=True))
            return ANSWERED
        if args.command == "parts":
            laid = here / PRODUCT_DIR / PRODUCT_FILE
            try:
                text = laid.read_text(encoding="utf-8")
            except OSError as err:
                raise Refused(f"no product of action {PRODUCT_ACTION} is laid here ({laid}): the plan uses "
                              f"it (bx.toml, plan_uses): {err}") from err
            laid_units = read_product(text)
            mem = mem_of(laid_units)
            for part in parts_of(laid_units):
                print(f"{part}\t{mem[part]}" if part in mem else part)
            return ANSWERED
        if args.command not in ("units", "product") or not args.bin:
            ap.error("parts, units or product with --bin, or units-at")
        if args.command == "units" and args.part == API_TRACE_PART:
            return ANSWERED
        made = list_with(args.bin, here, run)
        if args.command == "product":
            if not args.out:
                ap.error("product takes --out")
            Path(args.out).parent.mkdir(parents=True, exist_ok=True)
            Path(args.out).write_text(json.dumps(made, indent=1, sort_keys=True) + "\n", encoding="utf-8")
            return ANSWERED
        units = read_product(json.dumps(made))
        if args.part is not None:
            if args.shards != 1 or args.shard != 0:
                ap.error("--part names one part; --shard and --shards take a slice of them all")
            units = [u for u in units if u.part == args.part]
            if not units:
                raise Refused(f"part {args.part} is no unit of this tree's plan")
        else:
            units = slice_units(units, args.shard, args.shards)
        mem = mem_of(units)
        for u in units:
            print(f"{u.part}\t{u.manifest}\t{u.unit}\t{mem[u.part]}")
        return ANSWERED
    except Refused as err:
        print(f"formal-units: {err}", file=sys.stderr)
        return UNAVAILABLE if isinstance(err, Unavailable) else REFUSED


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"formal_units selftest: {name} FAILED {detail!r}")
        cases += 1

    def refused(call: Callable[[], object]) -> str:
        try:
            call()
        except Refused as err:
            return str(err)
        return ""

    h = {c: c * 64 for c in "abcdef"}
    conn, root = "docs/formal/conn-events/models.json", "docs/formal/models.json"

    def line(unit: str, weight: int, *inputs: tuple[str, str], kind: str = "run", key: str = "k") -> dict:
        return {"unit": unit, "kind": kind, "weight": weight, "inputs": [{"path": p, "sha256": s} for p, s in inputs],
                "key": hashlib.sha256((key + unit).encode()).hexdigest(), "scheme": UNIT_KEY_SCHEME,
                "generator": "unavailable"}

    # The name of a part. Red if a plain name is changed, a name of another character or past the
    # length is refused or kept as it is, or the shortened name loses its digest.
    expect("a plain unit keeps its name", part_name(conn, "ConnEvents/ConnEvents.cfg") == "conn-events.ConnEvents.ConnEvents.cfg")
    expect("the root manifest is named root", part_name(root, "WzApi/WzApi_samples.cfg") == "root.WzApi.WzApi_samples.cfg")
    odd = part_name(conn, "ConnEvents/inductive:Typed one")
    raw = "conn-events.ConnEvents.inductive:Typed one"
    expect("a name of another character is cleaned and keeps the digest of the whole",
           odd == "conn-events.ConnEvents.inductive-Typed-one-" + hashlib.sha256(raw.encode()).hexdigest()[:10], odd)
    long = part_name(conn, "M/" + "x" * 200)
    expect("a long name is cut to fit with its digest", len(LANE) + 1 + len(long) == UNIT_NAME_MAX
           and long.startswith("conn-events.M.xxx") and long[-11] == "-", long)
    expect("two long names that share their start are two parts",
           part_name(conn, "M/" + "x" * 200 + "a") != part_name(conn, "M/" + "x" * 200 + "b"))
    expect("a unit that is no <module>/<unit> is refused", "is no <module>/<unit>" in refused(lambda: part_name(conn, "M")))
    expect("a manifest outside docs/formal is refused", "is no manifest" in refused(lambda: part_name("x/models.json", "M/u")))

    # The product. Red if a unit is not resolved to the repository's paths, the order is not the
    # heaviest first, or a list line of another shape is taken.
    # Each path as the judge read it, run from the root: the directory of the manifest it was given
    # joined with the file's name, an import's through the directory of the manifest that names it.
    here_conn, here_root = "docs/formal/conn-events/", "docs/formal/"
    plans = {conn: [line("models.json/declaration", 1, (here_conn + "ConnEvents.tla", h["a"]),
                         (here_conn + "ConnEvents.cfg", h["c"]), (here_conn + "ConnEvents_without_x.cfg", h["d"]),
                         (here_conn + "../WzApi.tla", h["b"]), kind="declaration"),
                    line("ConnEvents/ConnEvents.cfg", 3300, (here_conn + "ConnEvents.cfg", h["c"]),
                         (here_conn + "ConnEvents.tla", h["a"]), (here_conn + "../WzApi.tla", h["b"])),
                    line("ConnEvents/ConnEvents_without_x.cfg", 1, (here_conn + "ConnEvents.tla", h["a"]),
                         (here_conn + "ConnEvents_without_x.cfg", h["d"]))],
             root: [line("WzApi/WzApi_samples.cfg", 40, (here_root + "WzApi.tla", h["b"]),
                         (here_root + "WzApi_samples.cfg", h["e"]))]}
    made = product(plans)
    units = read_product(json.dumps(made))
    decl = "conn-events.models.json.declaration"
    expect("the units, heaviest first", [u.part for u in units] == [
        "conn-events.ConnEvents.ConnEvents.cfg", "root.WzApi.WzApi_samples.cfg",
        "conn-events.ConnEvents.ConnEvents_without_x.cfg", decl], units)
    expect("an input is a sorted path of the repository", units[0].inputs == (
        ("docs/formal/WzApi.tla", h["b"]), ("docs/formal/conn-events/ConnEvents.cfg", h["c"]),
        ("docs/formal/conn-events/ConnEvents.tla", h["a"])), units[0].inputs)
    expect("the declaration is a unit of its own kind", units[3].unit == "models.json/declaration"
           and units[3].kind == "declaration" and len(units[3].inputs) == 4, units[3])
    expect("the parts are the trace checker's and each unit's",
           parts_of(units) == [API_TRACE_PART, *(u.part for u in units)])
    # The memory of a unit. Red if a unit nothing measured is given no bound or passes for a measured
    # one; if a measurement of the unit before its key moved is read as one of this unit, or lets it
    # fall under the bound of an unmeasured one; or if the product loses what its memory rests on.
    at = "1" * 40
    samples_key = plans[root][0]["key"]
    row = Measured(samples_key, 4, 3, 3 * KB_OF_GB + 5, 8, at)
    samples_at = (root, "WzApi/WzApi_samples.cfg")
    expect("a unit nothing measured is given the bound, and says so",
           {u.memory for u in units} == {Memory(UNMEASURED_GB, UNMEASURED)}
           and all((e["mem_gb"], e["memory"]) == (8, {"basis": "unmeasured"}) for e in made["units"]), made["units"][0])
    weighed = product(plans, {samples_at: row})
    expect("an entry says its GB itself, and its evidence under memory",
           (weighed["units"][1]["mem_gb"], weighed["units"][1]["memory"]) == (
               4, {"basis": "measured", "samples": 3, "max_kb": 3 * KB_OF_GB + 5, "commit": at}), weighed["units"][1])
    held = read_product(json.dumps(weighed))
    expect("a measured unit is given its own, with its evidence, and the others are not",
           held[1].memory == Memory(4, MEASURED, 3, 3 * KB_OF_GB + 5, at)
           and {u.memory for u in held if u is not held[1]} == {Memory(UNMEASURED_GB, UNMEASURED)}, held[1])
    for was, gives in ((4, UNMEASURED_GB), (9, 9)):
        old_row = row._replace(key=h["f"], mem_gb=was)
        got = memory_of({samples_at: old_row}, *samples_at, samples_key)
        expect(f"a measurement of another key is stale, {was} GB then",
               got == Memory(gives, STALE, 3, 3 * KB_OF_GB + 5, at), got)
    expect("the GB of each part, the trace checker's the lane's",
           mem_of(held)[held[1].part] == 4 and API_TRACE_PART not in mem_of(held), mem_of(held))
    expect("a unit's line is the same whatever its memory",
           [unit_line(u) for u in held] == [unit_line(u) for u in units])
    expect("a whole GB is above a maximum that is one", [gb_above(k) for k in (1, KB_OF_GB - 1, KB_OF_GB)] == [1, 1, 2])
    # Red if a reader refuses a field it does not know, or an entry from before `memory` was said.
    more = json.loads(json.dumps(product(plans, {samples_at: row})))
    more["later"] = 1
    for entry in more["units"]:
        entry["later"] = {"x": 1}
        entry["memory"]["later"] = 1
    expect("a field this reader does not know is left unread", read_product(json.dumps(more)) == held)
    before = json.loads(json.dumps(made))
    for entry in before["units"]:
        del entry["memory"], entry["mem_gb"]
    bare = read_product(json.dumps(before))
    expect("an entry that says no memory asks the lane's, and is written as it was read",
           {(u.memory, u.mem_gb) for u in bare} == {(None, None)} and mem_of(bare) == {}
           and document(bare) == before, bare[0])
    bound = {"basis": "unmeasured"}
    for name, said in [("no object", {"mem_gb": 4, "memory": 4}), ("no GB", {"memory": bound}),
                       ("no basis", {"mem_gb": 4}), ("a GB of none", {"mem_gb": 0, "memory": bound}),
                       ("a GB that is a boolean", {"mem_gb": True, "memory": bound}),
                       ("another basis", {"mem_gb": 4, "memory": {"basis": "guessed"}})]:
        spoiled = {**before, "units": [{**before["units"][0], **said}]}
        got = refused(lambda: read_product(json.dumps(spoiled)))
        expect(f"a memory of {name} is refused", "says no GB" in got, got)
    for lost in ("samples", "max_kb", "commit"):
        evidence = {"basis": "measured", "samples": 3, "max_kb": 5, "commit": at}
        before["units"][0] |= {"mem_gb": 4, "memory": {k: v for k, v in evidence.items() if k != lost}}
        got = refused(lambda: read_product(json.dumps(before)))
        expect(f"a measured memory without its {lost} is refused", "names no measurement" in got, got)
    # The record. Red if its text does not read back, or a row that is no measurement, or whose GB
    # are not above what it held, is taken.
    expect("the record reads as it is written", read_memory(memory_text({samples_at: row})) == {samples_at: row}
           and read_memory(memory_text({})) == {})
    one_row = json.loads(memory_text({samples_at: row}))["units"][0]
    for name, rows, says in [
        ("a field lacking", [{k: v for k, v in one_row.items() if k != "workers"}], "another shape"),
        ("a field more", [{**one_row, "note": "x"}], "another shape"),
        ("no unit named", [{**one_row, "unit": ""}], "names no manifest and unit"),
        ("a unit twice", [one_row, one_row], "measured twice"),
        ("no samples", [{**one_row, "samples": 0}], "no measurement"),
        ("a key that is no sha256", [{**one_row, "key": "k"}], "no measurement"),
        ("a commit that is none", [{**one_row, "commit": "main"}], "no measurement"),
        ("GB its maximum passes", [{**one_row, "mem_gb": 3}], "are not above"),
    ]:
        got = refused(lambda: read_memory(json.dumps({"schema": MEMORY_SCHEMA, "units": rows})))
        expect(f"a record with {name} is refused", says in got, got)
    expect("a record of another schema is refused",
           "is no wz-formal-unit-memory/1" in refused(lambda: read_memory('{"schema": "x", "units": []}')))
    expect("a record that is no JSON is refused", "is no JSON" in refused(lambda: read_memory("{")))

    # Red if a line the pinned schema admits is refused, or one it does not admit is taken: the
    # list of the judge this module was written for, read before the pin moved, is among them.
    sample = plans[root][0]
    lacking = {k: v for k, v in sample.items() if k != "generator"}
    old = {"schema": "sce-formal-plan/1", **{k: sample[k] for k in ("unit", "kind", "weight", "key", "inputs")}}
    for name, broken, says in [
        ("a line of the plan the pinned judge does not print", old, "lacking generator, scheme, with schema"),
        ("a line with a field the schema does not admit", {**sample, "at": 1}, "with at"),
        ("a line of a seams manifest, by its packages", {**sample, "packages": [{"name": "a", "version": "1", "source": "s"}]},
         "with packages"),
        ("a line of a seams manifest, by its kind", {**sample, "kind": SEAMS_KINDS[0]}, "is none of"),
        ("a line lacking a field", lacking, "lacking generator"),
        ("a line that is no object", ["x"], "of no schema"),
        ("a key of another definition", {**sample, "scheme": "sce-formal-unit-key.0"}, "keys its unit under"),
        ("a unit that is no module/unit", {**sample, "unit": "WzApi"}, "is no <module>/<unit>"),
        ("a unit name across lines", {**sample, "unit": "WzApi/a\nb"}, "is no <module>/<unit>"),
        ("a kind the schema does not name", {**sample, "kind": "proof"}, "is none of"),
        ("a weight of none", {**sample, "weight": 0}, "no count from 1"),
        ("a weight that is a boolean", {**sample, "weight": True}, "no count from 1"),
        ("a weight with a fraction", {**sample, "weight": 1.5}, "no count from 1"),
        ("a key that is no sha256", {**sample, "key": "k"}, "is no sha256"),
        ("a key in capitals", {**sample, "key": sample["key"].upper()}, "is no sha256"),
        ("a generator that is no digest", {**sample, "generator": "x"}, "no digest of its sources"),
        ("inputs that are no list", {**sample, "inputs": {}}, "is no list"),
        ("no inputs", {**sample, "inputs": []}, "no inputs"),
        ("an input with no sha256", {**sample, "inputs": [{"path": "docs/formal/WzApi.tla", "sha256": "x"}]},
         "has no sha256"),
        ("an input with another field",
         {**sample, "inputs": [{"path": "docs/formal/WzApi.tla", "sha256": h["a"], "at": 1}]}, "is no {path, sha256}"),
        ("an input with an empty path", {**sample, "inputs": [{"path": "", "sha256": h["a"]}]}, "no relative path"),
        ("an input out of the repository", {**sample, "inputs": [{"path": "docs/../../x.tla", "sha256": h["a"]}]},
         "leaves the repository"),
        ("an input that names the root", {**sample, "inputs": [{"path": "docs/..", "sha256": h["a"]}]},
         "leaves the repository"),
        ("an absolute input", {**sample, "inputs": [{"path": "/etc/x", "sha256": h["a"]}]}, "no relative path"),
        ("an input listed twice", {**sample, "inputs": [{"path": "docs/formal/WzApi.tla", "sha256": h["a"]},
                                                        {"path": "docs/formal/./WzApi.tla", "sha256": h["a"]}]},
         "listed twice"),
    ]:
        got = refused(lambda b=broken: product({root: [b]}))
        expect(f"{name} is refused", says in got, (name, got))
    whole = product({root: [{**sample, "weight": 40.0, "generator": "0" * 64}]})
    expect("a weight with no fraction and a generator's digest are what the schema admits",
           whole["units"][0]["weight"] == 40 and isinstance(whole["units"][0]["weight"], int), whole)
    expect("a unit listed twice is refused",
           "listed twice" in refused(lambda: product({root: [plans[root][0], plans[root][0]]})))
    x, xm = "docs/formal/x/", "docs/formal/x.M/"
    clash = refused(lambda: product({x + "models.json": [line("M.N/c", 1, (x + "a.tla", h["a"]))],
                                     xm + "models.json": [line("N/c", 1, (xm + "a.tla", h["a"]))]}))
    expect("two units of one part are refused", "are both part x.M.N.c" in clash, clash)
    cased = refused(lambda: product({root: [line("M/c", 1, (here_root + "a.tla", h["a"])),
                                            line("m/c", 1, (here_root + "a.tla", h["a"]))]}))
    expect("two units whose parts differ only in case are refused", "in lowercase" in cased, cased)

    # The schema of the pinned judge's list. Red if the pin moves to a judge whose list holds
    # other fields, kinds, patterns or another word for its key than this reader takes.
    pinned = Path(__file__).resolve().parents[2] / "vendor" / "sce" / LIST_SCHEMA
    if pinned.is_file():
        schema = json.loads(pinned.read_text(encoding="utf-8"))
        props = schema.get("properties") or {}
        expect("the pinned schema's fields are the reader's",
               sorted(schema.get("required") or []) == sorted(LIST_FIELDS)
               and sorted(props) == sorted(LIST_FIELDS + SEAMS_FIELDS)
               and schema.get("additionalProperties") is False, (schema.get("required"), sorted(props)))
        expect("the pinned schema's kinds and word are the reader's",
               props["kind"].get("enum") == list(LIST_KINDS + SEAMS_KINDS) and props["scheme"].get("const") == UNIT_KEY_SCHEME,
               (props["kind"], props["scheme"]))
        item = (props["inputs"].get("items") or {})
        said = {"unit": props["unit"].get("pattern"), "key": props["key"].get("pattern"),
                "generator": props["generator"].get("pattern"),
                "sha256": (item.get("properties") or {}).get("sha256", {}).get("pattern")}
        expect("the pinned schema's patterns are the reader's", said == LIST_PATTERNS, said)
        expect("the pinned schema's counts and inputs are the reader's",
               props["weight"] == {**props["weight"], "type": "integer", "minimum": 1}
               and props["inputs"].get("type") == "array" and "minItems" not in props["inputs"]
               and sorted(item.get("required") or []) == ["path", "sha256"] and item.get("additionalProperties") is False
               and (item.get("properties") or {}).get("path", {}).get("minLength") == 1, (props["weight"], item))
    else:
        print(f"formal_units selftest: {pinned} is not checked out; the reader is not held to it here")

    # What a module declares and a configuration gives. Red if a comment, a string or the list's end is read as a
    # constant, a definition of a bound name as one of the module's, or the statements after the constants as given.
    said_of = read_module('---- MODULE M ----\nEXTENDS N, \\* no Z\n    Naturals\nCONSTANTS A, \\* CONSTANT X\n'
                          '    (* B, (* C *) \\* *) D,\n    F(_, _)\nCONSTANT E\nVARIABLE v\nP(x) == "CONSTANT Y" /\\ x = A\n====\n')
    expect("a module's own names are read", said_of == Module(("N", "Naturals"), frozenset("ADEF"), frozenset("P")), said_of)
    gave = read_config('SPECIFICATION Spec\nCONSTANTS A = {a1, a2} \\* Z = 1\n  D <- Doc E = "Q = 1"\nINVARIANTS I\nCONSTANT F = 1\n')
    expect("a configuration's names are read", gave == {"A": "=", "D": "<-", "E": "=", "F": "="}, gave)
    # Red if a name given as itself that no value holds is read as a model value, or one whose name begins another's.
    values = model_values('CONSTANTS a = a b = b c = cc d = d A = {a} B = b D = {dd}\nINVARIANTS d\nCONSTANT e = e E <- e\n')
    expect("a configuration's model values are read", values == frozenset("abe"), values)

    def constants_of(config: str, module: str = "CONSTANTS A, B\nOp == 1\n", run: dict | None = None,
                     more: dict[str, str] | None = None) -> tuple[list[str], int] | str:
        """The findings over one manifest of one model M, whose module extends Base of the pinned SCE tree."""
        with tempfile.TemporaryDirectory(prefix="wz-formal-constants-selftest-") as tmp:
            at = Path(tmp)
            files = {root: json.dumps({"models": [{"module": "M", "runs": [{"config": "M.cfg", **(run or {})}]}]}),
                     "docs/formal/M.tla": f"---- MODULE M ----\nEXTENDS Base, Naturals\n{module}====\n",
                     "docs/formal/M.cfg": config,
                     f"{SEMANTICS_ROOTS[0]}/Base.tla": "---- MODULE Base ----\nCONSTANT Part\n====\n", **(more or {})}
            for path, text in files.items():
                (at / path).parent.mkdir(parents=True, exist_ok=True)
                (at / path).write_text(text, encoding="utf-8")
            try:
                return constant_findings(at)
            except Refused as err:
                return str(err)

    # Red if a constant left out is passed over, of the module's own or of one it extends, a name none declares is
    # taken, `Outside` is asked of a run whose manifest gives it, or a configuration no manifest names is not read.
    whole = "CONSTANTS\n  A = 1\n  B = 2\n  Part = TRUE\nINVARIANT I\n"
    expect("a configuration that gives every constant holds", constants_of(whole) == ([], 1), constants_of(whole))
    for name, got, says in [
        ("the module's own constant left out", constants_of(whole.replace("  B = 2\n", "")), "no value to B,"),
        ("an extended module's constant left out", constants_of(whole.replace("  Part = TRUE\n", "")), "no value to Part,"),
        ("a name no module declares", constants_of(whole.replace("B = 2", "B = 2\n  Gone = 3")), "gives Gone, which"),
        ("a name given as itself that no value holds", constants_of(whole.replace("B = 2", "B = 2\n  v = v")), "gives v, which"),
        ("an operator given a value", constants_of(whole.replace("B = 2", "B = 2\n  Op = 3")), "gives Op, which"),
        ("Outside where the manifest states no events", constants_of(whole, "CONSTANTS A, B, Outside\n"), "no value to Outside,"),
        ("a constant of a configuration no manifest names",
         constants_of(whole, more={"docs/formal/x/K.tla": "CONSTANT C\n", "docs/formal/x/K_2.cfg": "INIT Init\n"}), "no value to C,"),
    ]:
        expect(f"{name} is found", isinstance(got, tuple) and len(got[0]) == 1 and says in got[0][0], got)
    for name, got in [
        ("an operator replaced by another", constants_of(whole.replace("B = 2", "B = 2\n  Op <- Other"))),
        ("Outside given by the manifest", constants_of(whole, "CONSTANTS A, B, Outside\n", {"outside": ["e"]})),
        ("a model value a constant's value holds", constants_of(whole.replace("B = 2", "v = v\n  B = {v}"))),
    ]:
        expect(f"{name} holds", got == ([], 1), got)
    for name, got, says in [
        ("a module that is nowhere", constants_of(whole, "EXTENDS Lost\n"), "the module Lost"),
        ("a configuration of no one module", constants_of(whole, more={"docs/formal/x/K.cfg": "INIT Init\n"}), "holds 0 modules"),
    ]:
        expect(f"{name} is refused", isinstance(got, str) and says in got, got)

    # Reading the product. Red if one of another schema, a part that is not its unit's name or
    # inputs that are not the repository's sorted paths are read.
    entry = made["units"][0]
    for name, doc, says in [
        ("another schema", {**made, "schema": "wz-formal-units/0"}, "no wz-formal-units/1"),
        ("a part that is not the unit's name", {**made, "units": [{**entry, "part": "conn-events.other"}]}, "is part"),
        ("unsorted inputs", {**made, "units": [{**entry, "inputs": entry["inputs"][::-1]}]}, "no sorted paths"),
        ("an input that is no path of the repository",
         {**made, "units": [{**entry, "inputs": [{"path": "docs/formal/../x.tla", "sha256": h["a"]}]}]}, "no sorted paths"),
        ("an input listed twice", {**made, "units": [{**entry, "inputs": [entry["inputs"][0]] * 2}]}, "no sorted paths"),
        ("no inputs", {**made, "units": [{**entry, "inputs": []}]}, "no inputs"),
        ("a weight with a fraction", {**made, "units": [{**entry, "weight": 1.0}]}, "no count from 1"),
        ("no key", {**made, "units": [{**entry, "key": ""}]}, "no key"),
        ("an entry that names no manifest", {**made, "units": [{**entry, "manifest": 1}]}, "names no manifest"),
    ]:
        expect(f"a product with {name} is refused", says in refused(lambda d=doc: read_product(json.dumps(d))), name)
    expect("a product that is no JSON is refused", "no JSON" in refused(lambda: read_product("{")))

    # The line a part's digest reads. Red if it moves with what is not its unit's, or holds still
    # when its own input or key moves.
    first = unit_line(units[0])
    expect("a unit's line is its entry's, each field of it hashed",
           first == UNIT_LINE + hashlib.sha256("\0".join([
               units[0].part, conn, units[0].unit, "run", "3300", hashlib.sha256(b"kConnEvents/ConnEvents.cfg").hexdigest(),
               f"docs/formal/WzApi.tla\0{h['b']}", f"docs/formal/conn-events/ConnEvents.cfg\0{h['c']}",
               f"docs/formal/conn-events/ConnEvents.tla\0{h['a']}"]).encode()).hexdigest(), first)
    moved = units[0]._replace(inputs=(("docs/formal/WzApi.tla", h["f"]), *units[0].inputs[1:]))
    expect("a unit's line moves with an input and its key",
           unit_line(moved) != first and unit_line(units[0]._replace(key="other")) != first)
    again = read_product(json.dumps(product({**plans, root: [line("WzApi/WzApi_samples.cfg", 40,
                                                                  (here_root + "WzApi.tla", h["f"]),
                                                                  (here_root + "WzApi_samples.cfg", h["e"]))]})))
    expect("a unit's line holds when only another unit moves",
           unit_line(next(u for u in again if u.part == units[0].part)) == first)

    # The hosted slices. Red if a unit is taken twice or not at all, or the rounds do not turn.
    seven = [units[0]._replace(part=str(n)) for n in range(7)]
    got = [[u.part for u in slice_units(seven, k, 3)] for k in range(3)]
    expect("three jobs take the units in rounds, back in the odd ones", got == [["0", "5", "6"], ["1", "4"], ["2", "3"]], got)
    expect("a shard past the count is refused", "is no shard" in refused(lambda: slice_units(seven, 3, 3)))

    with tempfile.TemporaryDirectory(prefix="wz-formal-units-selftest-") as tmp:
        here = Path(tmp)
        for path in (conn, root, "docs/formal/README.md"):
            (here / path).parent.mkdir(parents=True, exist_ok=True)
            (here / path).write_text("{}\n", encoding="utf-8")
        expect("the manifests are the lane's globs", manifests(here) == [conn, root], manifests(here))

        # The judge's list, read. Red if a manifest is asked of another command, or a judge that
        # cannot list one is taken for an empty list.
        asked: list[list[str]] = []

        def judge(argv: list[str], cwd: Path) -> subprocess.CompletedProcess:
            asked.append(argv)
            text = "".join(json.dumps(x) + "\n" for x in plans[argv[4]])
            return subprocess.CompletedProcess(argv, 0, text, "")

        expect("the judge lists every manifest", list_with("judge", here, judge) == made
               and asked == [["judge", "formal", "models", "--manifest", m, "--list"] for m in (conn, root)], asked)
        failing = refused(lambda: list_with("judge", here, lambda a, c: subprocess.CompletedProcess(a, 1, "", "no")))
        expect("a manifest the judge cannot list is refused", "could not list its units (exit 1): no" in failing,
               failing)
        garbled = refused(lambda: list_with("judge", here, lambda a, c: subprocess.CompletedProcess(a, 0, "{\n", "")))
        expect("a list line that is no JSON is refused", "a list line is no JSON" in garbled, garbled)

        # A commit's name for its product. The repository's commits are names here, and what git
        # lists of the product's inputs at each is its listing: two commits that leave the inputs
        # alike list them alike. Red if the key is asked of git for other paths than the product's
        # inputs, or a commit git cannot list is given a key.
        listings = {
            "first": f"040000 tree {h['a'][:40]}\tdocs/formal\n160000 commit {h['b'][:40]}\tvendor/sce\n",
            "model": f"040000 tree {h['c'][:40]}\tdocs/formal\n160000 commit {h['b'][:40]}\tvendor/sce\n",
            "gone": f"040000 tree {h['d'][:40]}\tdocs/formal\n160000 commit {h['b'][:40]}\tvendor/sce\n",
        }
        listings["elsewhere"] = listings["first"]
        git_asked: list[list[str]] = []

        def git(argv: list[str], cwd: Path) -> subprocess.CompletedProcess:
            git_asked.append(argv)
            listed = listings.get(argv[5]) if len(argv) > 5 else None
            if listed is None:
                return subprocess.CompletedProcess(argv, 128, "", f"fatal: not a tree object: {argv[5:6]}")
            return subprocess.CompletedProcess(argv, 0, listed, "")

        def key(commit: str) -> str:
            return product_key(here, commit, git)

        expect("a commit's product is named by what git lists of the product's inputs there",
               key("model") == listings["model"]
               and git_asked == [["git", "-C", str(here), "ls-tree", "--full-tree", "model", "--", *PRODUCT_INPUTS]],
               git_asked)
        expect("a commit git cannot list is refused", "git cannot list" in refused(lambda: key("f" * 40)))

        # A commit's units, laid. Red if a commit is laid twice in a process or a product that is
        # not where it is laid is read as none.
        laid: list[str] = []

        def lay(at: Path, commit: str, into: Path) -> Path:
            laid.append(commit)
            (into / PRODUCT_DIR).mkdir(parents=True)
            (into / PRODUCT_DIR / PRODUCT_FILE).write_text(json.dumps(made), encoding="utf-8")
            return into / PRODUCT_DIR / PRODUCT_FILE

        try:
            # Red if a commit that moves none of the product's inputs lays it again, or one that
            # moves a model does not.
            got = [units_at(here, c, key(c), None, lay) for c in ("first", "elsewhere", "model", "model")]
            expect("a product is laid once for every commit that shares it",
                   all(g == units for g in got) and laid == ["first", "model"], laid)
            # Red if a caller's own listing of a commit git here cannot read is not taken.
            expect("a key the caller lists names the product",
                   units_at(here, "e" * 40, key("model"), None, lay) == units and laid == ["first", "model"], laid)
            # Red if a product laid is not kept under its key, a kept one is laid again, or a machine
            # with no bx and none kept is given anything but Unavailable.
            store = here / "store"
            _AT.clear()
            units_at(here, "model", key("model"), store, lay)
            kept = stored_at(store, key("model"))
            expect("a product laid is kept under its key", kept.is_file() and laid == ["first", "model", "model"], laid)
            _AT.clear()

            def no_bx(at: Path, c: str, into: Path) -> Path:
                raise Unavailable("no bx")

            expect("a kept product is read where no bx is", units_at(here, "model", key("model"), store, no_bx) == units)
            _AT.clear()
            unkept = refused(lambda: units_at(here, "first", key("first"), store, no_bx))
            expect("with no bx and none kept the units are unavailable", unkept == "no bx", unkept)
            kept.write_text("{", encoding="utf-8")
            _AT.clear()
            expect("a kept product that does not read is refused",
                   "no JSON" in refused(lambda: units_at(here, "model", key("model"), store, no_bx)))
            _AT.clear()
            nowhere = refused(lambda: units_at(here, "gone", key("gone"), None, lambda at, c, into: into / "none"))
            expect("a product not laid is refused", "is not where it is laid" in nowhere, nowhere)
        finally:
            _AT.clear()

        # `units-at`, whose document and statuses another program reads. Red if the document is not the
        # commit's product, a product that cannot be had is a refusal or a refusal one that may be had
        # later, or a status that is no answer leaves anything on stdout.
        def programs(argv: list[str], cwd: Path) -> subprocess.CompletedProcess:
            if argv[3] != "rev-parse":
                return git(argv, cwd)
            named = argv[-1].removesuffix("^{commit}")
            return subprocess.CompletedProcess(argv, *((0, named + "\n", "") if named in listings else (1, "", "")))

        def at_command(*argv: str, by: Lay = lay, runs: Run = programs) -> tuple[int, str, str]:
            out, err = io.StringIO(), io.StringIO()
            _AT.clear()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                try:
                    status = main(list(argv), here, runs, by, here / "units-at")
                except SystemExit as stop:
                    status = stop.code if isinstance(stop.code, int) else 2
            _AT.clear()
            return status, out.getvalue(), err.getvalue()

        def no_git(argv: list[str], cwd: Path) -> subprocess.CompletedProcess:
            raise OSError("no such file")

        def lay_other(at: Path, commit: str, into: Path) -> Path:
            path = lay(at, commit, into)
            path.write_text(json.dumps({**made, "schema": "wz-formal-units/0"}), encoding="utf-8")
            return path

        without = at_command("units-at", "--at", "model", by=no_bx)
        expect("a product that cannot be had is unavailable", without == (3, "", "formal-units: no bx\n"), without)
        other = at_command("units-at", "--at", "model", by=lay_other)
        expect("a product of another schema is refused", other[:2] == (2, "") and PRODUCT_SCHEMA in other[2], other)
        answered = at_command("units-at", "--at", "model")
        expect("units-at prints the commit's product on one line",
               (answered[0], answered[2], answered[1].count("\n")) == (0, "", 1) and json.loads(answered[1]) == made
               and made["schema"] == "wz-formal-units/1" and read_product(answered[1]) == units, answered)
        expect("a product kept is answered where no bx is",
               at_command("units-at", "--at", "model", by=no_bx) == answered)
        unnamed = at_command("units-at", "--at", "f" * 40)
        expect("a name of no commit is refused", unnamed[:2] == (2, "") and "names no commit" in unnamed[2], unnamed)
        ungit = at_command("units-at", "--at", "model", runs=no_git)
        expect("a git that cannot be run is refused", ungit[:2] == (2, "") and "git cannot be run" in ungit[2], ungit)
        misused = [at_command(*argv) for argv in (
            ("units-at",), ("parts", "--at", "model"), ("units-at", "--at", "model", "--bin", "judge"),
            ("units-at", "--at", "model", "--shards", "2"))]
        expect("units-at without --at, another command with it, and units-at with more are usage errors",
               all(got[:2] == (2, "") and got[2].startswith("usage:") for got in misused), misused)

        # bx's product call. Red if a failed, unrunnable or absent bx is read as a tree refused
        # rather than no product to be had, a call that ends 0 is read as a failure, or the call
        # asks for another action, commit or place than the one the product is laid from.
        bx_asked: list[tuple[list[str], Path]] = []

        def bx(argv: list[str], cwd: Path) -> subprocess.CompletedProcess:
            bx_asked.append((argv, cwd))
            if argv[0] == "gone":
                raise OSError("no such file")
            return subprocess.CompletedProcess(argv, 2 if argv[0] == "fails" else 0, "", "said\n")

        def by(path: str | None) -> object:
            try:
                return _product_by(path, bx, here, "model", here / "into")
            except Refused as err:
                return err

        failed = by("fails")
        expect("a failed product call is no product to be had",
               isinstance(failed, Unavailable) and "exit 2" in str(failed) and "said" in str(failed), failed)
        expect("a bx that cannot be run is no product to be had", isinstance(by("gone"), Unavailable))
        expect("a call that ends 0 names where it laid the product",
               by("lays") == here / "into" / PRODUCT_DIR / PRODUCT_FILE
               and bx_asked[-1] == (["lays", PRODUCT_FLAG, PRODUCT_ACTION, "--at", "model", "--into",
                                     str(here / "into")], here), bx_asked[-1:])
        asked_before = len(bx_asked)
        none = by(None)
        expect("a machine with no bx has no product and runs nothing",
               isinstance(none, Unavailable) and "no bx on PATH" in str(none) and len(bx_asked) == asked_before, none)

        # The commands. Red if `parts` reads anything but the laid product, or `units` takes
        # a part the plan does not hold.
        def command(*argv: str) -> tuple[int, str, str]:
            out, err = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                try:
                    status = main(list(argv), here, judge, lay)
                except SystemExit as stop:
                    status = stop.code if isinstance(stop.code, int) else 2
            return status, out.getvalue(), err.getvalue()

        missing = command("parts")
        expect("parts with no product laid fails", missing[0] == 2 and "is laid here" in missing[2], missing)
        (here / PRODUCT_DIR).mkdir(parents=True)
        (here / PRODUCT_DIR / PRODUCT_FILE).write_text(json.dumps(made), encoding="utf-8")
        listed = command("parts")
        expect("parts lists the trace checker's and each unit's with its GB",
               listed[1].splitlines() == [API_TRACE_PART, *(f"{u.part}\t8" for u in units)], listed)

        def units_cmd(*more: str) -> tuple[int, str, str]:
            return command("units", "--bin", "judge", *more)

        one = units_cmd("--part", units[1].part)
        expect("a part names its manifest, unit and GB",
               one[1] == f"{units[1].part}\t{root}\tWzApi/WzApi_samples.cfg\t8\n", one)
        # Red if what the tree records does not reach what the lane hands the judge.
        (here / MEMORY_RECORD).parent.mkdir(parents=True, exist_ok=True)
        (here / MEMORY_RECORD).write_text(memory_text({samples_at: row}), encoding="utf-8")
        own = units_cmd("--part", units[1].part)
        expect("a measured unit names its own GB", own[1].endswith("\tWzApi/WzApi_samples.cfg\t4\n"), own)
        (here / MEMORY_RECORD).write_text("{}", encoding="utf-8")
        spoilt = units_cmd("--part", units[1].part)
        expect("a record that does not read fails", spoilt[0] == 2 and MEMORY_SCHEMA in spoilt[2], spoilt)
        (here / MEMORY_RECORD).unlink()
        expect("the trace checker's part names no unit", units_cmd("--part", API_TRACE_PART)[1] == "")
        unknown = units_cmd("--part", "root.Gone.gone.cfg")
        expect("a part the plan does not hold fails", unknown[0] == 2 and "is no unit" in unknown[2], unknown)
        sliced = units_cmd("--shard", "1", "--shards", "2")
        expect("a hosted job takes its slice", [x.split("\t")[0] for x in sliced[1].splitlines()] == [units[1].part, units[2].part],
               sliced)
        both = units_cmd("--part", units[1].part, "--shards", "2")
        expect("a part and a slice together are refused", both[0] == 2, both)
    print(f"formal_units selftest: {cases} cases pass")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:], Path.cwd(), system_run, LAY))
