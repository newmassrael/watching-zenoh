#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the units of Layer FM: each run the judge of the pinned SCE
makes of the models of docs/formal, a unit of the lane of its own.

A unit is what `sce-codegen formal models --manifest <manifest> --plan` prints one line for: a run
TLC searches, an inductive run, a Houdini entry or a symbolic run (SCE's `units_of`), named
`<module>/<unit>`, with its weight, the files the judge reads to judge it (the modules of its
EXTENDS and INSTANCE closure, those imported from another manifest, its configuration, each with
the sha256 of its content) and its key. Which files those are is the judge's to say, never this
module's: a closure computed here could differ from what the judge reads.

THE PRODUCT. The units of a commit are a function of the SCE commit its gitlink names and the
files of docs/formal, so they are made once for those, by bx's product action `formal-units`
(bx.toml; bx docs/rfc/0105), and kept by that key in the fleet: `PRODUCT_FILE` under
`PRODUCT_DIR`, a JSON document of schema `PRODUCT_SCHEMA` whose entries are the plan lines,
each with its manifest and its part (`product`). A planner reads them by commit (`units_at`,
`bx --product formal-units --at <commit>`) and keeps them by that key, where a machine with no bx
reads them; one with neither has no units of the lane, never units of another key. A plan the
fleet runs has them laid in its copy (`parts`).

A PART is the name a unit is planned by, `FM:<part>`: `<manifest>.<module>.<unit>`, the
manifest its directory under docs/formal (`root` for docs/formal/models.json), when that is of
the characters a unit name holds and fits `runci_plan.UNIT_NAME_MAX`; else those characters
alone, cut to fit, and `-` and the first ten hexadecimal digits of the sha256 of the name in
full, so a model is never refused for its name. Two units of one part, or of parts that differ
only in case, are a plan this module refuses: the lane names a unit's leg by its part in lowercase. The lane's trace checker is the part `API_TRACE_PART`.

Hosted, a job takes the units by `WZ_FM_SHARD` of `WZ_FM_SHARDS` (`slice_units`): in rounds of N
from the heaviest down, the K-th of each round counted forward in even rounds and back in odd ones.

    python3 scripts/lib/formal_units.py parts              the parts, from the product laid here
    python3 scripts/lib/formal_units.py units --bin BIN [--part P | --shard K --shards N]
                                                       each unit of this tree's plan the pinned judge
                                                       BIN makes, `<part> TAB <manifest> TAB <unit>`
    python3 scripts/lib/formal_units.py product --bin BIN --out FILE
                                                       the product, as the action writes it
    python3 scripts/lib/formal_units.py --selftest
"""

from __future__ import annotations

import hashlib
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

#: The schema word of a line of the judge's plan (`formal models --plan`).
PLAN_SCHEMA = "sce-formal-plan/1"
#: The schema word of the product.
PRODUCT_SCHEMA = "wz-formal-units/1"
#: The product action of bx.toml that makes the units, and where it lays them.
PRODUCT_ACTION = "formal-units"
PRODUCT_DIR = "products/formal-units"
PRODUCT_FILE = "units.json"
#: The flag of bx that lays a product (bx docs/rfc/0105).
PRODUCT_FLAG = "--product"
#: The lane, the directory of its models and the part of its trace checker.
LANE = "FM"
FORMAL_ROOT = "docs/formal/"
API_TRACE_PART = "api-trace"
#: What the product is a function of (bx.toml, the inputs of `formal-units`): the models, the judge
#: (its gitlink, whose commit fixes its sources and its Cargo.lock) and the code that writes it.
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


class Unit(NamedTuple):
    """One unit of the product: its part, its manifest, the judge's name of it, its kind and
    weight, its key, and each file the judge reads for it, a path of the repository with the
    sha256 of its content."""
    part: str
    manifest: str
    unit: str
    kind: str
    weight: int
    key: str
    inputs: tuple[tuple[str, str], ...]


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


def repo_path(manifest: str, path: str) -> str:
    """A path the judge names, relative to the directory of `manifest`, as a path of the
    repository; Refused for one that is absolute or leaves the repository."""
    if not isinstance(path, str) or not path or path.startswith("/") or "\\" in path:
        raise Refused(f"{manifest}: input {path!r} is no relative path")
    joined = posixpath.normpath(posixpath.join(posixpath.dirname(manifest), path))
    if joined == ".." or joined.startswith("../"):
        raise Refused(f"{manifest}: input {path!r} leaves the repository")
    return joined


def _plan_unit(manifest: str, line: object) -> tuple[str, str, int, str, tuple[tuple[str, str], ...]]:
    """(unit, kind, weight, key, inputs) of one line of the judge's plan; Refused for a line of
    another schema or shape."""
    if not isinstance(line, dict) or line.get("schema") != PLAN_SCHEMA:
        raise Refused(f"{manifest}: a plan line of no schema {PLAN_SCHEMA}: {line!r}")
    unit, kind, weight, key, inputs = (line.get(k) for k in ("unit", "kind", "weight", "key", "inputs"))
    if not isinstance(unit, str) or not isinstance(kind, str) or not kind:
        raise Refused(f"{manifest}: a plan line names no unit and kind: {line!r}")
    if not isinstance(weight, int) or isinstance(weight, bool) or weight < 1:
        raise Refused(f"{manifest}: unit {unit}: weight {weight!r} is no count from 1")
    if not isinstance(key, str) or not key:
        raise Refused(f"{manifest}: unit {unit}: no key")
    if not isinstance(inputs, list) or not inputs:
        raise Refused(f"{manifest}: unit {unit}: no inputs, though the judge reads its modules")
    read: dict[str, str] = {}
    for given in inputs:
        if not isinstance(given, dict) or set(given) != {"path", "sha256"}:
            raise Refused(f"{manifest}: unit {unit}: input {given!r} is no {{path, sha256}}")
        digest = given["sha256"]
        if not isinstance(digest, str) or not _SHA256.fullmatch(digest):
            raise Refused(f"{manifest}: unit {unit}: input {given['path']!r} has no sha256")
        path = repo_path(manifest, given["path"])
        if path in read:
            raise Refused(f"{manifest}: unit {unit}: input {path} is listed twice")
        read[path] = digest
    return unit, kind, weight, key, tuple(sorted(read.items()))


def product(plans: dict[str, list[object]]) -> dict:
    """The product (module docstring) of the plan lines of each manifest: every unit with its
    part, the heaviest first. Refused for a line that does not read, a unit named twice in a
    manifest, or two units of one part."""
    units: list[Unit] = []
    for manifest in sorted(plans):
        seen: set[str] = set()
        for line in plans[manifest]:
            unit, kind, weight, key, inputs = _plan_unit(manifest, line)
            if unit in seen:
                raise Refused(f"{manifest}: unit {unit} is planned twice")
            seen.add(unit)
            units.append(Unit(part_name(manifest, unit), manifest, unit, kind, weight, key, inputs))
    _distinct(units)
    units.sort(key=lambda u: (-u.weight, u.part))
    return {"schema": PRODUCT_SCHEMA,
            "units": [{"part": u.part, "manifest": u.manifest, "unit": u.unit, "kind": u.kind,
                       "weight": u.weight, "key": u.key,
                       "inputs": [{"path": p, "sha256": h} for p, h in u.inputs]} for u in units]}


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
    units: list[Unit] = []
    for entry in doc["units"]:
        if not isinstance(entry, dict) or not isinstance(entry.get("manifest"), str):
            raise Refused(f"a unit of the product names no manifest: {entry!r}")
        manifest = entry["manifest"]
        given = entry.get("inputs")
        # The product holds paths of the repository, which read as relative to the root.
        line = {**{k: v for k, v in entry.items() if k not in ("part", "manifest")}, "schema": PLAN_SCHEMA}
        unit, kind, weight, key, inputs = _plan_unit("models.json", line)
        if not isinstance(given, list) or [i.get("path") for i in given] != [p for p, _ in inputs]:
            raise Refused(f"{manifest}: unit {unit}: the product's inputs are no sorted paths of the repository")
        if entry.get("part") != part_name(manifest, unit):
            raise Refused(f"{manifest}: unit {unit} is part {entry.get('part')!r}, not {part_name(manifest, unit)!r}")
        units.append(Unit(entry["part"], manifest, unit, kind, weight, key, inputs))
    _distinct(units)
    return units


def unit_line(unit: Unit) -> str:
    """What the digest of the unit's part lists the product with in place of its file: the unit's
    entry alone, hashed field by field (the Rust planner hashes the same bytes)."""
    fields = [unit.part, unit.manifest, unit.unit, unit.kind, str(unit.weight), unit.key]
    fields += [f"{p}\0{h}" for p, h in unit.inputs]
    return UNIT_LINE + hashlib.sha256("\0".join(fields).encode("utf-8")).hexdigest()


def parts_of(units: list[Unit]) -> list[str]:
    """The parts of the lane: the trace checker's, then each unit's."""
    return [API_TRACE_PART, *(u.part for u in units)]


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


def plan_with(binary: str, root: Path,
              run: Callable[[list[str], Path], subprocess.CompletedProcess] | None = None) -> dict:
    """The product of the tree at `root` as the judge `binary` plans it, each manifest asked
    once (`formal models --plan`); Refused for a manifest the judge cannot plan."""
    run = run or (lambda argv, cwd: subprocess.run(argv, cwd=cwd, capture_output=True, text=True, check=False))
    plans: dict[str, list[object]] = {}
    for manifest in manifests(root):
        done = run([binary, "formal", "models", "--manifest", manifest, "--plan"], root)
        if done.returncode != 0:
            raise Refused(f"{manifest}: the judge could not plan it (exit {done.returncode}): "
                          f"{(done.stderr or done.stdout).strip()}")
        lines: list[object] = []
        for text in done.stdout.splitlines():
            if text.strip():
                try:
                    lines.append(json.loads(text))
                except ValueError as err:
                    raise Refused(f"{manifest}: a plan line is no JSON: {err}: {text!r}") from err
        plans[manifest] = lines
    if not plans:
        raise Refused(f"no manifest of {FORMAL_ROOT} at {root}")
    return product(plans)


#: The units each product read in this process, by `product_key` (`units_at`).
_AT: dict[str, list[Unit]] = {}


def bx_product(root: Path, commit: str, into: Path) -> Path:
    """The product of `commit` laid into `into` by bx, which makes it once for its key and keeps
    it (`bx --product`, bx docs/rfc/0105): the path of its file."""
    if shutil.which("bx") is None:
        raise Unavailable(f"no bx on PATH here to have the product of {commit[:12]} made or read")
    return _product_by("bx", root, commit, into)


def _product_by(bx: str, root: Path, commit: str, into: Path) -> Path:
    """`bx_product` by the bx `bx` runs. Any failure of it is no product to be had here, never a
    tree refused: no bx says in a form a program reads whether it makes products, and one that
    does not fails the call as one whose judge fails it does, so the two cannot be told apart."""
    argv = [bx, PRODUCT_FLAG, PRODUCT_ACTION, "--at", commit, "--into", str(into)]
    try:
        done = subprocess.run(argv, cwd=root, capture_output=True, text=True, check=False)
    except OSError as err:
        raise Unavailable(f"`{' '.join(argv)}` cannot be run: {err}") from err
    if done.returncode != 0:
        raise Unavailable(f"`{' '.join(argv)}` failed (exit {done.returncode}): "
                          f"{(done.stderr or done.stdout).strip()}")
    return into / PRODUCT_DIR / PRODUCT_FILE


#: How `units_at` has a commit's product laid: `bx_product`, or a selftest's.
LAY: Callable[[Path, str, Path], Path] = bx_product


def product_key(root: Path, commit: str) -> str:
    """What names the product of `commit` here: the object of each of `PRODUCT_INPUTS` there, as
    git lists them, so two commits that leave them alike share one product."""
    done = subprocess.run(["git", "-C", str(root), "ls-tree", "--full-tree", commit, "--", *PRODUCT_INPUTS],
                          capture_output=True, text=True, check=False, env=_git_env())
    if done.returncode != 0:
        raise Refused(f"git cannot list {commit[:12]}: {done.stderr.strip()}")
    return done.stdout


def _git_env() -> dict[str, str]:
    """The environment git is run in: none of the repository a hook names, so `-C` finds it."""
    return {k: v for k, v in os.environ.items() if k not in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE")}


def stored_at(store: Path, key: str) -> Path:
    """Where `store` keeps the product named `key`: the sha256 of the key, so the Rust planner
    keeps it at the same place (`tools/wz-verify/wz-plan/src/formal_units.rs`)."""
    return store / f"{hashlib.sha256(key.encode('utf-8', 'surrogateescape')).hexdigest()}.json"


def units_at(root: Path, commit: str, key: str | None = None, store: Path | None = None) -> list[Unit]:
    """The units of `commit` of the repository at `root`, once a process for each product: `key`,
    its `product_key` as a caller's git lists it (one that reads objects of its own, as a plan of a
    changed tree does), else as this module's does. The product is the one `store` keeps under
    that key, else the one `LAY` lays, which `store` then keeps: a product is named by what it is
    made of, so one kept is the one bx would lay, and a machine with no bx reads it there. With
    neither, `Unavailable`: there is no other way to these units, and none to another key."""
    key = product_key(root, commit) if key is None else key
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
                laid = LAY(Path(root), commit, Path(tmp))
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



def main(argv: list[str]) -> int:
    import argparse

    ap = argparse.ArgumentParser(prog="formal_units.py", description=__doc__.split("\n\n")[0])
    ap.add_argument("command", nargs="?", choices=("parts", "units", "product"))
    ap.add_argument("--bin", metavar="BIN")
    ap.add_argument("--part", metavar="PART")
    ap.add_argument("--shard", type=int, default=0)
    ap.add_argument("--shards", type=int, default=1)
    ap.add_argument("--out", metavar="FILE")
    ap.add_argument("--selftest", action="store_true")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    try:
        if args.command == "parts":
            laid = Path(PRODUCT_DIR) / PRODUCT_FILE
            try:
                text = laid.read_text(encoding="utf-8")
            except OSError as err:
                raise Refused(f"no product of action {PRODUCT_ACTION} is laid here ({laid}): the plan uses "
                              f"it (bx.toml, plan_uses): {err}") from err
            print("\n".join(parts_of(read_product(text))))
            return 0
        if args.command not in ("units", "product") or not args.bin:
            ap.error("parts, or units or product with --bin")
        if args.command == "units" and args.part == API_TRACE_PART:
            return 0
        made = plan_with(args.bin, Path.cwd())
        if args.command == "product":
            if not args.out:
                ap.error("product takes --out")
            Path(args.out).parent.mkdir(parents=True, exist_ok=True)
            Path(args.out).write_text(json.dumps(made, indent=1, sort_keys=True) + "\n", encoding="utf-8")
            return 0
        units = read_product(json.dumps(made))
        if args.part is not None:
            if args.shards != 1 or args.shard != 0:
                ap.error("--part names one part; --shard and --shards take a slice of them all")
            units = [u for u in units if u.part == args.part]
            if not units:
                raise Refused(f"part {args.part} is no unit of this tree's plan")
        else:
            units = slice_units(units, args.shard, args.shards)
        for u in units:
            print(f"{u.part}\t{u.manifest}\t{u.unit}")
        return 0
    except Refused as err:
        print(f"formal-units: {err}", file=sys.stderr)
        return 2


def selftest() -> int:
    global LAY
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
        return {"schema": PLAN_SCHEMA, "unit": unit, "kind": kind, "weight": weight, "key": key + unit,
                "inputs": [{"path": p, "sha256": s} for p, s in inputs]}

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
    # heaviest first, or a plan line of another shape is taken.
    plans = {conn: [line("ConnEvents/ConnEvents.cfg", 3300, ("ConnEvents.tla", h["a"]), ("../WzApi.tla", h["b"]),
                         ("ConnEvents.cfg", h["c"])),
                    line("ConnEvents/ConnEvents_without_x.cfg", 1, ("ConnEvents.tla", h["a"]),
                         ("ConnEvents_without_x.cfg", h["d"]))],
             root: [line("WzApi/WzApi_samples.cfg", 40, ("WzApi.tla", h["b"]), ("WzApi_samples.cfg", h["e"]))]}
    made = product(plans)
    units = read_product(json.dumps(made))
    expect("the units, heaviest first", [u.part for u in units] == [
        "conn-events.ConnEvents.ConnEvents.cfg", "root.WzApi.WzApi_samples.cfg",
        "conn-events.ConnEvents.ConnEvents_without_x.cfg"], units)
    expect("an input is a sorted path of the repository", units[0].inputs == (
        ("docs/formal/WzApi.tla", h["b"]), ("docs/formal/conn-events/ConnEvents.cfg", h["c"]),
        ("docs/formal/conn-events/ConnEvents.tla", h["a"])), units[0].inputs)
    expect("the parts are the trace checker's and each unit's",
           parts_of(units) == [API_TRACE_PART, *(u.part for u in units)])
    for name, broken, says in [
        ("a line of another schema", {**plans[root][0], "schema": "sce-formal-plan/0"}, "no schema"),
        ("a weight of none", {**plans[root][0], "weight": 0}, "no count from 1"),
        ("a weight that is a boolean", {**plans[root][0], "weight": True}, "no count from 1"),
        ("no inputs", {**plans[root][0], "inputs": []}, "no inputs"),
        ("an input with no sha256", {**plans[root][0], "inputs": [{"path": "WzApi.tla", "sha256": "x"}]}, "has no sha256"),
        ("an input with another field", {**plans[root][0], "inputs": [{"path": "WzApi.tla", "sha256": h["a"], "at": 1}]},
         "is no {path, sha256}"),
        ("an input out of the repository", {**plans[root][0], "inputs": [{"path": "../../../x.tla", "sha256": h["a"]}]},
         "leaves the repository"),
        ("an absolute input", {**plans[root][0], "inputs": [{"path": "/etc/x", "sha256": h["a"]}]}, "no relative path"),
        ("an input listed twice", {**plans[root][0], "inputs": [{"path": "WzApi.tla", "sha256": h["a"]},
                                                               {"path": "./WzApi.tla", "sha256": h["a"]}]}, "listed twice"),
        ("no key", {**plans[root][0], "key": ""}, "no key"),
    ]:
        expect(f"{name} is refused", says in refused(lambda b=broken: product({root: [b]})), name)
    expect("a unit planned twice is refused",
           "planned twice" in refused(lambda: product({root: [plans[root][0], plans[root][0]]})))
    clash = refused(lambda: product({"docs/formal/x/models.json": [line("M.N/c", 1, ("a.tla", h["a"]))],
                                     "docs/formal/x.M/models.json": [line("N/c", 1, ("a.tla", h["a"]))]}))
    expect("two units of one part are refused", "are both part x.M.N.c" in clash, clash)
    cased = refused(lambda: product({root: [line("M/c", 1, ("a.tla", h["a"])), line("m/c", 1, ("a.tla", h["a"]))]}))
    expect("two units whose parts differ only in case are refused", "in lowercase" in cased, cased)

    # Reading the product. Red if one of another schema, a part that is not its unit's name or
    # inputs that are not the repository's sorted paths are read.
    entry = made["units"][0]
    for name, doc, says in [
        ("another schema", {**made, "schema": "wz-formal-units/0"}, "no wz-formal-units/1"),
        ("a part that is not the unit's name", {**made, "units": [{**entry, "part": "conn-events.other"}]}, "is part"),
        ("unsorted inputs", {**made, "units": [{**entry, "inputs": entry["inputs"][::-1]}]}, "no sorted paths"),
        ("an input that is no path of the repository",
         {**made, "units": [{**entry, "inputs": [{"path": "docs/formal/../x.tla", "sha256": h["a"]}]}]}, "no sorted paths"),
    ]:
        expect(f"a product with {name} is refused", says in refused(lambda d=doc: read_product(json.dumps(d))), name)
    expect("a product that is no JSON is refused", "no JSON" in refused(lambda: read_product("{")))

    # The line a part's digest reads. Red if it moves with what is not its unit's, or holds still
    # when its own input or key moves; the value is the Rust planner's too.
    first = unit_line(units[0])
    expect("a unit's line is its entry's, as the Rust planner hashes it",
           first == UNIT_LINE + hashlib.sha256("\0".join([
               units[0].part, conn, units[0].unit, "run", "3300", "kConnEvents/ConnEvents.cfg",
               f"docs/formal/WzApi.tla\0{h['b']}", f"docs/formal/conn-events/ConnEvents.cfg\0{h['c']}",
               f"docs/formal/conn-events/ConnEvents.tla\0{h['a']}"]).encode()).hexdigest(), first)
    moved = units[0]._replace(inputs=(("docs/formal/WzApi.tla", h["f"]), *units[0].inputs[1:]))
    expect("a unit's line moves with an input and its key",
           unit_line(moved) != first and unit_line(units[0]._replace(key="other")) != first)
    again = read_product(json.dumps(product({**plans, root: [line("WzApi/WzApi_samples.cfg", 40, ("WzApi.tla", h["f"]),
                                                                  ("WzApi_samples.cfg", h["e"]))]})))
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

        # The judge's plan, read. Red if a manifest is asked of another command, or a judge that
        # cannot plan one is taken for an empty plan.
        asked: list[list[str]] = []

        def judge(argv: list[str], cwd: Path) -> subprocess.CompletedProcess:
            asked.append(argv)
            text = "".join(json.dumps(x) + "\n" for x in plans[argv[4]])
            return subprocess.CompletedProcess(argv, 0, text, "")

        expect("the judge plans every manifest", plan_with("judge", here, judge) == made
               and asked[0] == ["judge", "formal", "models", "--manifest", conn, "--plan"], asked)
        failing = refused(lambda: plan_with("judge", here, lambda a, c: subprocess.CompletedProcess(a, 1, "", "no")))
        expect("a manifest the judge cannot plan is refused", "could not plan it (exit 1): no" in failing, failing)

        # A commit's units, laid by bx. Red if a commit is laid twice in a process or a product
        # that is not where it is laid is read as none.
        laid: list[str] = []

        def lay(at: Path, commit: str, into: Path) -> Path:
            laid.append(commit)
            (into / PRODUCT_DIR).mkdir(parents=True)
            (into / PRODUCT_DIR / PRODUCT_FILE).write_text(json.dumps(made), encoding="utf-8")
            return into / PRODUCT_DIR / PRODUCT_FILE

        def git(*args: str) -> str:
            return subprocess.run(["git", "-C", str(here), *args], capture_output=True, text=True, check=True,
                                  env={**_git_env(), "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t",
                                       "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"}).stdout.strip()

        def commit(path: str, text: str) -> str:
            (here / path).parent.mkdir(parents=True, exist_ok=True)
            (here / path).write_text(text, encoding="utf-8")
            git("add", "--", path)
            git("commit", "-q", "-m", path)
            return git("rev-parse", "HEAD")

        git("init", "-q")
        git("add", "--", "docs")
        git("commit", "-q", "-m", "models")
        first = git("rev-parse", "HEAD")
        elsewhere = commit("crates/x.rs", "x\n")
        model = commit("docs/formal/A.tla", "a\n")
        held, LAY = LAY, lay
        try:
            # Red if a commit that moves none of the product's inputs lays it again, or one that
            # moves a model does not.
            got = [units_at(here, c) for c in (first, elsewhere, model, model)]
            expect("a product is laid once for every commit that shares it",
                   all(g == units for g in got) and laid == [first, model], laid)
            # Red if a caller's own listing of a commit git here cannot read is not taken.
            expect("a key the caller lists names the product",
                   units_at(here, "e" * 40, product_key(here, model)) == units and laid == [first, model], laid)
            # Red if a product laid is not kept under its key, a kept one is laid again, or a machine
            # with no bx and none kept is given anything but Unavailable.
            store = here / "store"
            _AT.clear()
            units_at(here, model, store=store)
            kept = stored_at(store, product_key(here, model))
            expect("a product laid is kept under its key", kept.is_file() and laid == [first, model, model], laid)
            _AT.clear()

            def no_bx(at: Path, c: str, into: Path) -> Path:
                raise Unavailable("no bx")

            LAY = no_bx
            expect("a kept product is read where no bx is", units_at(here, model, store=store) == units)
            _AT.clear()
            unkept = refused(lambda: units_at(here, first, store=store))
            expect("with no bx and none kept the units are unavailable", unkept == "no bx", unkept)
            kept.write_text("{", encoding="utf-8")
            _AT.clear()
            expect("a kept product that does not read is refused", "no JSON" in refused(lambda: units_at(here, model, store=store)))
            LAY = lay
            # Red if a failed or unrunnable product call is read as a tree refused rather than no
            # product to be had, or a call that ends 0 is read as a failure.
            fakes = here / "fakes"
            fakes.mkdir()
            for name, end in (("fails", 2), ("lays", 0)):
                (fakes / name).write_text(f"#!/bin/sh\necho said >&2\nexit {end}\n", encoding="utf-8")
                (fakes / name).chmod(0o755)

            def by(bx: str) -> object:
                try:
                    return _product_by(bx, here, model, here / "into")
                except Refused as err:
                    return err

            failed = by(str(fakes / "fails"))
            expect("a failed product call is no product to be had",
                   isinstance(failed, Unavailable) and "exit 2" in str(failed), failed)
            expect("a bx that cannot be run is no product to be had", isinstance(by(str(fakes / "gone")), Unavailable))
            expect("a call that ends 0 names where it laid the product",
                   by(str(fakes / "lays")) == here / "into" / PRODUCT_DIR / PRODUCT_FILE)
            expect("a model moves the product's name, a file elsewhere does not",
                   product_key(here, first) == product_key(here, elsewhere) != product_key(here, model))
            LAY = lambda at, c, into: into / "none"  # noqa: E731
            gone = commit("docs/formal/B.tla", "b\n")
            expect("a product not laid is refused", "is not where it is laid" in refused(lambda: units_at(here, gone)))
            expect("a commit git cannot list is refused", "git cannot list" in refused(lambda: units_at(here, "f" * 40)))
        finally:
            LAY = held
            _AT.clear()
        # Red if a machine with no bx is told the product failed rather than that none can be had
        # there, which a planner reads as the lane planned whole.
        path = os.environ.get("PATH", "")
        os.environ["PATH"] = str(here / "no-bin")
        try:
            none = ""
            try:
                bx_product(here, first, here)
            except Unavailable as err:
                none = str(err)
            expect("a machine with no bx has no product", "no bx on PATH" in none, none)
        finally:
            os.environ["PATH"] = path

        # The commands. Red if `parts` reads anything but the laid product, or `units` takes
        # a part the plan does not hold.
        me = [sys.executable, "-I", str(Path(__file__).resolve())]
        missing = subprocess.run([*me, "parts"], cwd=here, capture_output=True, text=True, check=False)
        expect("parts with no product laid fails", missing.returncode == 2 and "is laid here" in missing.stderr, missing)
        (here / PRODUCT_DIR).mkdir(parents=True)
        (here / PRODUCT_DIR / PRODUCT_FILE).write_text(json.dumps(made), encoding="utf-8")
        listed = subprocess.run([*me, "parts"], cwd=here, capture_output=True, text=True, check=False)
        expect("parts lists the trace checker's and each unit's", listed.stdout.split() == parts_of(units), listed)
        fake = here / "judge.py"
        fake.write_text("import json, sys\nplans = " + json.dumps(json.dumps(plans)) + "\n"
                        "for x in json.loads(plans)[sys.argv[sys.argv.index('--manifest') + 1]]:\n"
                        "    print(json.dumps(x))\n", encoding="utf-8")
        binary = here / "judge"
        binary.write_text(f"#!/bin/sh\nexec {sys.executable} {fake} \"$@\"\n", encoding="utf-8")
        binary.chmod(0o755)

        def units_cmd(*more: str) -> subprocess.CompletedProcess:
            return subprocess.run([*me, "units", "--bin", str(binary), *more], cwd=here, capture_output=True,
                                  text=True, check=False)

        one = units_cmd("--part", units[1].part)
        expect("a part names its manifest and unit", one.stdout == f"{units[1].part}\t{root}\tWzApi/WzApi_samples.cfg\n", one)
        expect("the trace checker's part names no unit", units_cmd("--part", API_TRACE_PART).stdout == "")
        unknown = units_cmd("--part", "root.Gone.gone.cfg")
        expect("a part the plan does not hold fails", unknown.returncode == 2 and "is no unit" in unknown.stderr, unknown)
        sliced = units_cmd("--shard", "1", "--shards", "2")
        expect("a hosted job takes its slice", [x.split("\t")[0] for x in sliced.stdout.splitlines()] == [units[1].part, units[2].part],
           sliced)
        both = units_cmd("--part", units[1].part, "--shards", "2")
        expect("a part and a slice together are refused", both.returncode == 2, both)
    print(f"formal_units selftest: {cases} cases pass")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
