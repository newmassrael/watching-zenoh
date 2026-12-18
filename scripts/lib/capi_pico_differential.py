#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- every function of zenoh-pico's C API that wz's pico ABI carries,
held to a table of the input classes of its parameters, each cell compared against zenoh-pico or
exempt with a reason, and the number of functions not yet compared, held as a ratchet.

Design: docs/capi-pico-differential.md, sections 2, 3 and 5.

    capi_pico_differential.py --check      the findings of the tree, then the number
    capi_pico_differential.py --selftest   every rule on fixtures, and the two mutations of the
                                           real tables that must turn the check red

## The inventory

The ABI baselines of the pico C ABI (`docs/abi/capi-pico/<arm>--<target>.json`) are zenoh-pico's
headers, and wz's, read through the config.h of every pico-ABI arm for every target by the pinned
compiler (docs/design/capi-abi-baseline.md, sections 2 and 3). Their functions named `z_`, `zp_` or
`ze_` are zenoh-pico's API as wz carries it: wz's own doors are `zext_*`, and that wz names no
pico-prefixed function zenoh-pico does not declare is the census's
(`wz_exports_nothing_upstream_does_not_declare` in pico_abi_symbol_census.rs). The inventory is
read from those files at every check and written nowhere else, so there is one reading of it. A
name whose prototype differs between two files is a finding: a cell is a parameter by position.

## The families

`FAMILIES`, a row table (row_table.py): `"<family> match"`, a regular expression the whole spelling
of a parameter type matches, and `"<family> classes"`, its input classes. Every spelling of the
inventory matches exactly one family. A function of no parameter has the one cell `call`.

## The cells

`CELLS`, a row table: one row a cell, `"<function> <parameter> <class>" = "<verdict> ..."`, the
parameter counted from 1 (0 for `call`). The verdicts:

    compared <path>::<test>       the cell runs against zenoh-pico and the records are equal
    stronger <path>::<test>       zenoh-pico's behaviour is undefined there; the test holds wz to
                                  the stronger guarantee of the design's section 4.3
    pico-defect `vendor/zenoh-pico/<path>` @ `<text>` by <path>::<test>
                                  zenoh-pico is the defective side, at that place
    exempt <reason>               not compared, and why

A test's file is a path of this tree that names the test and the function. A zenoh-pico place is
the tree's anchor form, its text found in that file at the pin.

## The ratchet

`NOT_COMPARED`, a row table: `"<function>" = "not compared"`, one row a function no cell row
names. A function of the inventory is compared whole (a row for every cell) or listed; one that is
neither is red, so an export that arrives is red until its cells have rows or a line of the list
names it. That line is allowed for an export a pin move of zenoh-pico brought and for no other
cause (owner 2026-12-18). A listed function that has rows, or that the inventory no longer has, is
red too, so the number the list states is the number measured.

## The cause of a line the list gains (--added)

`--check` reads one tree and cannot tell why a line is there. `--added BASE..HEAD` reads the two
commits: a line HEAD's list has and BASE's lacks is refused unless the gitlink of
`vendor/zenoh-pico` differs between them and BASE's inventory lacks the function, that is, unless
the pin move brought the export. A function BASE exported and compared, listed again, is a
comparison taken away, whatever else the range moves. The landing's preflight asks it of the item
(`land_preflight.py`, gate `pico-diff`), as it asks `abi_register.py --added`. A BASE that has no
list judges nothing: the list is born in the range.

    capi_pico_differential.py --added BASE..HEAD   the lines HEAD adds to the list that no pin
                                                   move brought
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import subprocess
import sys
from collections.abc import Callable
from dataclasses import dataclass

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import row_table  # noqa: E402  the form of the three tables

ROOT = pathlib.Path(__file__).resolve().parents[2]
BASELINES = "docs/abi/capi-pico"
FAMILIES = "deploy/capi-pico-differential/families.toml"
CELLS = "deploy/capi-pico-differential/cells.toml"
NOT_COMPARED = "deploy/capi-pico-differential/not-compared.toml"
PICO_ROOT = "vendor/zenoh-pico/"
#: The gitlink whose move is the one cause a line of the list may be added for.
PICO_PIN = PICO_ROOT.rstrip("/")

#: A name of zenoh-pico's API, as the census counts one.
PICO_NAME = re.compile(r"(?:z|zp|ze)_[A-Za-z0-9_]+")
#: The class of the one cell of a function of no parameter.
CALL = "call"
NOT_COMPARED_VALUE = "not compared"
_NAME = re.compile(r"[a-z0-9][a-z0-9-]*")
_EVIDENCE = r"(?P<path>[\w./-]+)::(?P<test>\w+)"
VERDICTS = {
    "compared": re.compile(rf"compared {_EVIDENCE}"),
    "stronger": re.compile(rf"stronger {_EVIDENCE}"),
    "pico-defect": re.compile(
        rf"pico-defect \x60(?P<place>{re.escape(PICO_ROOT)}[\w./-]+)\x60 @ \x60(?P<text>[^\x60]+)\x60 by {_EVIDENCE}"
    ),
    "exempt": re.compile(r"exempt (?P<reason>\S+(?: \S+){2,})"),
}

#: What the check reads of a path of the tree: its text, or None where there is no such file.
Reader = Callable[[str], "str | None"]


@dataclass(frozen=True)
class Inputs:
    """What the check judges: the inventory (name to prototype) and the three tables' rows."""

    inventory: dict[str, str]
    families: dict[str, str]
    cells: dict[str, str]
    not_compared: dict[str, str]


def inventory_of(baselines: dict[str, dict]) -> tuple[dict[str, str], list[str]]:
    """The pico-named functions of the baselines (file name to its JSON) with their prototypes,
    and a finding for each name two files spell otherwise."""
    protos: dict[str, str] = {}
    where: dict[str, str] = {}
    findings = []
    for name in sorted(baselines):
        for fn, proto in sorted(baselines[name].get("functions", {}).items()):
            if not PICO_NAME.fullmatch(fn):
                continue
            if fn in protos and protos[fn] != proto:
                findings.append(f"{fn}: {where[fn]} declares {protos[fn]!r} and {name} {proto!r}")
                continue
            protos[fn] = proto
            where.setdefault(fn, name)
    return protos, findings


def parameters(name: str, proto: str) -> list[str] | None:
    """The spellings of the parameters of `proto`, the prototype of `name`, in order; None where
    the prototype is not of that name."""
    m = re.fullmatch(rf"(.*?)\b{re.escape(name)}\((.*)\)", proto)
    if m is None:
        return None
    text = m.group(2).strip()
    if text in ("", "void"):
        return []
    out, depth, cur = [], 0, ""
    for ch in text:
        depth += (ch == "(") - (ch == ")")
        if ch == "," and depth == 0:
            out.append(cur.strip())
            cur = ""
        else:
            cur += ch
    out.append(cur.strip())
    return out


def families_of(rows: dict[str, str]) -> tuple[dict[str, tuple[re.Pattern[str], tuple[str, ...]]], list[str]]:
    """The families of the table's rows (name to its pattern and classes), and the findings of a
    row that is not one of the two of a family, a family missing one of them, a pattern that is no
    regular expression, and classes that are not names or repeat."""
    findings = []
    parts: dict[str, dict[str, str]] = {}
    for key, value in rows.items():
        family, _, part = key.rpartition(" ")
        if part not in ("match", "classes") or not _NAME.fullmatch(family):
            findings.append(f"{FAMILIES}: the row {key!r} is no \"<family> match\" or \"<family> classes\"")
            continue
        parts.setdefault(family, {})[part] = value
    out = {}
    for family, got in sorted(parts.items()):
        if set(got) != {"match", "classes"}:
            findings.append(f"{FAMILIES}: the family {family} has no {'match' if 'match' not in got else 'classes'} row")
            continue
        try:
            pattern = re.compile(got["match"])
        except re.error as err:
            findings.append(f"{FAMILIES}: the pattern of {family} is no regular expression: {err}")
            continue
        classes = tuple(got["classes"].split(" "))
        if len(set(classes)) != len(classes) or not all(_NAME.fullmatch(c) for c in classes):
            findings.append(f"{FAMILIES}: the classes of {family} are not distinct names: {got['classes']!r}")
            continue
        out[family] = (pattern, classes)
    return out, findings


def cells_of(inputs: Inputs) -> tuple[dict[str, list[str]], list[str]]:
    """Every cell of every inventory function (function to its cell keys, `"<parameter> <class>"`),
    and the findings of a prototype that cannot be read and a spelling no family or two match."""
    families, findings = families_of(inputs.families)
    out: dict[str, list[str]] = {}
    for fn, proto in sorted(inputs.inventory.items()):
        params = parameters(fn, proto)
        if params is None:
            findings.append(f"{fn}: the prototype {proto!r} is not one of {fn}")
            continue
        keys = [f"0 {CALL}"] if not params else []
        for at, spelling in enumerate(params, 1):
            hits = [f for f, (pattern, _) in families.items() if pattern.fullmatch(spelling)]
            if len(hits) != 1:
                said = "no family" if not hits else "the families " + ", ".join(hits)
                findings.append(f"{fn}: parameter {at} {spelling!r} matches {said}; {FAMILIES} matches each spelling once")
                continue
            keys.extend(f"{at} {cls}" for cls in families[hits[0]][1])
        out[fn] = keys
    return out, findings


def row_findings(key: str, value: str, read: Reader) -> list[str]:
    """What is wrong with the verdict `value` of the cell row `key`."""
    fn = key.split(" ", 1)[0]
    verdict = value.split(" ", 1)[0]
    form = VERDICTS.get(verdict)
    if form is None:
        return [f"{CELLS}: {key}: the verdict {verdict!r} is none of {', '.join(VERDICTS)}"]
    m = form.fullmatch(value)
    if m is None:
        return [f"{CELLS}: {key}: {value!r} is not in the form of a {verdict} row (an exemption gives a reason of three words at least)"]
    found = []
    if "path" in m.groupdict():
        text = read(m["path"])
        if text is None:
            found.append(f"{CELLS}: {key}: the evidence {m['path']} is no file of the tree")
        elif m["test"] not in text or fn not in text:
            found.append(f"{CELLS}: {key}: {m['path']} does not name both the test {m['test']} and {fn}")
    if "place" in m.groupdict():
        text = read(m["place"])
        if text is None or m["text"] not in text:
            found.append(f"{CELLS}: {key}: the text {m['text']!r} is not in {m['place']} at the pin")
    return found


def check(inputs: Inputs, read: Reader) -> tuple[list[str], int]:
    """The findings of `inputs`, and the number of inventory functions no cell row names."""
    cells, findings = cells_of(inputs)
    rowed: dict[str, set[str]] = {}
    for key, value in sorted(inputs.cells.items()):
        fn, _, cell = key.partition(" ")
        if fn not in inputs.inventory:
            findings.append(f"{CELLS}: {key}: {fn} is not a function of the inventory")
            continue
        if fn in cells and cell not in cells[fn]:
            findings.append(f"{CELLS}: {key}: {fn} has no cell {cell!r} (its cells: {', '.join(cells[fn])})")
            continue
        rowed.setdefault(fn, set()).add(cell)
        findings.extend(row_findings(key, value, read))
    for fn, have in sorted(rowed.items()):
        for cell in cells.get(fn, []):
            if cell not in have:
                findings.append(f"{CELLS}: {fn} {cell}: the cell has no row; a function is compared whole or listed in {NOT_COMPARED}")
    for fn, value in sorted(inputs.not_compared.items()):
        if value != NOT_COMPARED_VALUE:
            findings.append(f"{NOT_COMPARED}: {fn}: the value is {value!r}, not {NOT_COMPARED_VALUE!r}")
        if fn not in inputs.inventory:
            findings.append(f"{NOT_COMPARED}: {fn} is no longer a function of the inventory: take its row out")
        elif fn in rowed:
            findings.append(f"{NOT_COMPARED}: TIGHTER: {fn} has cell rows: take its row out in the same commit")
    for fn in sorted(inputs.inventory):
        if fn not in rowed and fn not in inputs.not_compared:
            findings.append(f"NEW: {fn} is exported and compared with zenoh-pico nowhere: give each of its cells a row in "
                            f"{CELLS}, or, when a pin move of zenoh-pico brought it, a line in {NOT_COMPARED}")
    missing = sum(1 for fn in inputs.inventory if fn not in rowed)
    return findings, missing


def table_rows(text: str, path: str) -> dict[str, str]:
    """The rows of the row table `text`, read from `path`; ValueError naming the path otherwise."""
    try:
        return row_table.parse(text).values()
    except ValueError as err:
        raise ValueError(f"{path}: {err}") from err


def load(root: pathlib.Path) -> tuple[Inputs, list[str]]:
    """The tree's inputs, and the findings of reading them."""
    files = sorted((root / BASELINES).glob("*--*.json"))
    baselines = {path.name: json.loads(path.read_text(encoding="utf-8")) for path in files}
    inventory, findings = inventory_of(baselines)
    if not inventory:
        findings.append(f"{BASELINES}: no baseline names a pico function: the inventory is empty")
    tables = [table_rows((root / path).read_text(encoding="utf-8"), path)
              for path in (FAMILIES, CELLS, NOT_COMPARED)]
    return Inputs(inventory, *tables), findings


def tree_reader(root: pathlib.Path) -> Reader:
    def read(path: str) -> str | None:
        target = root / path
        if ".." in pathlib.PurePosixPath(path).parts or not target.is_file():
            return None
        return target.read_text(encoding="utf-8", errors="replace")
    return read


def added_findings(before: dict[str, str] | None, after: dict[str, str], exported_before: dict[str, str],
                   pin_before: str | None, pin_after: str | None) -> list[str]:
    """The lines of the list `after` (HEAD's) that `before` (BASE's, None where BASE has no list)
    lacks and no pin move brought: the pin of zenoh-pico is the same at both, or BASE's inventory
    `exported_before` already has the function."""
    if before is None:
        return []
    found = []
    for fn in sorted(set(after) - set(before)):
        if pin_before == pin_after:
            found.append(f"{NOT_COMPARED}: {fn}: a line the range adds while the gitlink of {PICO_PIN} stays at "
                         f"{(pin_before or 'none')[:12]}; only an export a pin move brings is listed, so give its "
                         f"cells rows in {CELLS}")
        elif fn in exported_before:
            found.append(f"{NOT_COMPARED}: {fn}: a line the range adds for a function the base already exported, "
                         f"so the pin move did not bring it; give its cells rows in {CELLS}")
    return found


def _git(root: pathlib.Path, *args: str, stdin: bytes | None = None) -> bytes:
    done = subprocess.run(["git", *args], cwd=root, input=stdin, capture_output=True, check=False)
    if done.returncode != 0:
        said = done.stderr.decode("utf-8", "replace").strip().splitlines()[-1:]
        raise LookupError(f"git {' '.join(args)} ended {done.returncode}: {said[0] if said else 'no word'}")
    return done.stdout


def _blobs(root: pathlib.Path, rev: str, paths: list[str]) -> dict[str, bytes]:
    """The content of each of `paths` at the commit `rev`, read by one `git cat-file --batch`."""
    out: dict[str, bytes] = {}
    if not paths:
        return out
    data = _git(root, "cat-file", "--batch", stdin="".join(f"{rev}:{p}\n" for p in paths).encode("utf-8"))
    at = 0
    for path in paths:
        end = data.index(b"\n", at)
        header = data[at:end].split(b" ")
        if len(header) != 3 or header[1] != b"blob":
            raise LookupError(f"{rev}:{path} is no blob ({data[at:end].decode('utf-8', 'replace')})")
        size = int(header[2])
        out[path] = data[end + 1:end + 1 + size]
        at = end + 1 + size + 1
    return out


def at_commit(root: pathlib.Path, rev: str) -> tuple[dict[str, str] | None, dict[str, str], str | None]:
    """At the commit `rev`: the rows of the list (None where it has none), the inventory, and the
    commit the gitlink of zenoh-pico names (None where it has none)."""
    listed = _git(root, "ls-tree", "--name-only", rev, "--", NOT_COMPARED).decode("utf-8").strip()
    names = [p for p in _git(root, "ls-tree", "-r", "--name-only", rev, "--", f"{BASELINES}/").decode("utf-8").splitlines()
             if re.fullmatch(rf"{re.escape(BASELINES)}/[^/]*--[^/]*\.json", p)]
    blobs = _blobs(root, rev, names + ([NOT_COMPARED] if listed else []))
    rows = table_rows(blobs[NOT_COMPARED].decode("utf-8"), f"{rev[:12]}:{NOT_COMPARED}") if listed else None
    inventory, _ = inventory_of({pathlib.PurePosixPath(p).name: json.loads(blobs[p]) for p in names})
    entry = _git(root, "ls-tree", rev, "--", PICO_PIN).decode("utf-8").split()
    pin = entry[2] if len(entry) >= 3 and entry[1] == "commit" else None
    return rows, inventory, pin


def run_added(root: pathlib.Path, range_: str) -> int:
    base, dots, head = range_.partition("..")
    if not base or not dots or not head or head.startswith("."):
        print("capi-pico-differential: --added takes '<base>..<commit>'", file=sys.stderr)
        return 2
    try:
        before, exported, pin_before = at_commit(root, base)
        after, _, pin_after = at_commit(root, head)
    except (LookupError, ValueError) as err:
        print(f"capi-pico-differential: could not read the range: {err}", file=sys.stderr)
        return 2
    if after is None:
        print(f"capi-pico-differential: PASS {head[:12]} holds no {NOT_COMPARED}; --check judges that")
        return 0
    if before is None:
        print(f"capi-pico-differential: PASS {base[:12]} holds no {NOT_COMPARED}: the list is born in the range")
        return 0
    findings = added_findings(before, after, exported, pin_before, pin_after)
    for line in findings:
        print(f"capi-pico-differential: FAIL {line}")
    if findings:
        return 1
    print(f"capi-pico-differential: PASS {head[:12]} adds {len(set(after) - set(before))} line(s) to "
          f"{NOT_COMPARED} against {base[:12]}, each brought by a pin move")
    return 0


def run_check(root: pathlib.Path) -> int:
    try:
        inputs, findings = load(root)
    except (OSError, ValueError) as err:
        print(f"capi-pico-differential: FAIL: {err}")
        return 1
    more, missing = check(inputs, tree_reader(root))
    findings += more
    cells, _ = cells_of(inputs)
    for line in findings:
        print(f"capi-pico-differential: {line}")
    total = len(inputs.inventory)
    print(f"capi-pico-differential: {missing} of {total} exported zenoh-pico functions not compared with zenoh-pico "
          f"({sum(len(c) for c in cells.values())} cells, {len(inputs.cells)} with a row)")
    if findings:
        print(f"capi-pico-differential: FAIL ({len(findings)} finding(s))")
        return 1
    print("capi-pico-differential: OK")
    return 0


# --- selftest -------------------------------------------------------------------------------------

_FIXTURE_FAMILIES = {
    "loaned-read match": "const z_loaned_[a-z0-9_]+_t [*]",
    "loaned-read classes": "null typical",
    "owned-target match": "z_owned_[a-z0-9_]+_t [*]",
    "owned-target classes": "null gravestone",
    "text match": "(const )?char [*]",
    "text classes": "null empty",
}
_FIXTURE_INVENTORY = {
    "z_bytes_len": "size_t z_bytes_len(const z_loaned_bytes_t *)",
    "zp_tick": "void zp_tick(void)",
    "z_string_copy_from_str": "z_result_t z_string_copy_from_str(z_owned_string_t *, const char *)",
}
_FIXTURE_FILES = {
    "t/bytes.rs": "fn bytes_len_cells() { z_bytes_len }",
    # Spelled in parts, so the citation gate does not read the fixture's file as a cited one.
    PICO_ROOT + "src/api/api" + ".c": "size_t z_bytes_len(const z_loaned_bytes_t *b) {",
}


def _fixture() -> Inputs:
    return Inputs(
        dict(_FIXTURE_INVENTORY),
        dict(_FIXTURE_FAMILIES),
        {
            "z_bytes_len 1 null": "stronger t/bytes.rs::bytes_len_cells",
            "z_bytes_len 1 typical": "compared t/bytes.rs::bytes_len_cells",
            "zp_tick 0 call": "exempt a platform tick no record can compare",
        },
        {"z_string_copy_from_str": NOT_COMPARED_VALUE},
    )


def _with(inputs: Inputs, **change: dict[str, str]) -> Inputs:
    return Inputs(**{**inputs.__dict__, **change})


def _drop(rows: dict[str, str], key: str) -> dict[str, str]:
    return {k: v for k, v in rows.items() if k != key}


def selftest() -> int:
    failures = []

    def expect(what: str, inputs: Inputs, needle: str | None, missing: int | None = None) -> None:
        findings, got = check(inputs, _FIXTURE_FILES.get)
        if needle is None:
            if findings:
                failures.append(f"{what}: expected no finding, got {findings}")
        elif not any(needle in line for line in findings):
            failures.append(f"{what}: expected a finding with {needle!r}, got {findings}")
        if missing is not None and got != missing:
            failures.append(f"{what}: expected {missing} not compared, got {got}")

    base = _fixture()
    expect("the fixture", base, None, 1)
    expect("a cell row taken out", _with(base, cells=_drop(base.cells, "z_bytes_len 1 null")),
           "z_bytes_len 1 null: the cell has no row")
    expect("a new export", _with(base, inventory={**base.inventory, "z_new": "void z_new(void)"}), "NEW: z_new")
    expect("a function left off both tables", _with(base, not_compared={}), "NEW: z_string_copy_from_str", 1)
    expect("a listed function with rows",
           _with(base, not_compared={**base.not_compared, "z_bytes_len": NOT_COMPARED_VALUE}), "TIGHTER: z_bytes_len")
    expect("a listed function no longer exported",
           _with(base, not_compared={**base.not_compared, "z_gone": NOT_COMPARED_VALUE}), "z_gone is no longer")
    expect("a listed function of another value",
           _with(base, not_compared={"z_string_copy_from_str": "later"}), "not 'not compared'")
    expect("a spelling no family matches",
           _with(base, inventory={**base.inventory, "z_odd": "void z_odd(struct odd *)"}), "matches no family")
    expect("a spelling two families match",
           _with(base, families={**base.families, "any match": ".*", "any classes": "x"}), "matches the families")
    expect("a family without classes", _with(base, families=_drop(base.families, "text classes")),
           "the family text has no classes row")
    expect("a pattern that is no regular expression",
           _with(base, families={**base.families, "text match": "(char"}), "is no regular expression")
    expect("repeated classes", _with(base, families={**base.families, "text classes": "null null"}),
           "are not distinct names")
    expect("a row of another function", _with(base, cells={**base.cells, "z_other 1 null": "exempt a b c"}),
           "z_other is not a function")
    expect("a row of another class", _with(base, cells={**base.cells, "z_bytes_len 1 junk": "exempt a b c"}),
           "has no cell '1 junk'")
    expect("an unknown verdict", _with(base, cells={**base.cells, "z_bytes_len 1 null": "pending"}),
           "the verdict 'pending'")
    expect("an exemption with no reason", _with(base, cells={**base.cells, "zp_tick 0 call": "exempt later"}),
           "not in the form of a exempt row")
    expect("evidence that is no file",
           _with(base, cells={**base.cells, "z_bytes_len 1 typical": "compared t/none.rs::bytes_len_cells"}),
           "is no file of the tree")
    expect("evidence that does not name the test",
           _with(base, cells={**base.cells, "z_bytes_len 1 typical": "compared t/bytes.rs::another_test"}),
           "does not name both")
    fixture_place = PICO_ROOT + "src/api/api" + ".c"
    place = "\x60" + fixture_place + "\x60 @ \x60{}\x60 by t/bytes.rs::bytes_len_cells"
    expect("a pico defect at its place",
           _with(base, cells={**base.cells, "z_bytes_len 1 typical": "pico-defect " + place.format("size_t z_bytes_len(")}),
           None, 1)
    expect("a pico defect whose text is not at the pin",
           _with(base, cells={**base.cells, "z_bytes_len 1 typical": "pico-defect " + place.format("gone(")}),
           "is not in " + fixture_place)
    protos, found = inventory_of({"a.json": {"functions": {"z_f": "void z_f(int)", "zext_g": "void zext_g(void)"}},
                                  "b.json": {"functions": {"z_f": "void z_f(long)"}}})
    if set(protos) != {"z_f"} or not any("z_f" in line for line in found):
        failures.append(f"two prototypes of one name: {protos}, {found}")
    if parameters("z_d", "void z_d(void (*)(void *, void *), void *)") != ["void (*)(void *, void *)", "void *"]:
        failures.append("a function pointer parameter is cut at its own comma")

    # The cause of a line the list gains (--added).
    listed = {"z_old": NOT_COMPARED_VALUE}
    grown = {**listed, "z_new": NOT_COMPARED_VALUE}
    exported = {"z_old": "void z_old(void)", "z_compared": "void z_compared(void)"}
    for what, args, needle in (
        ("a list that gains nothing", (listed, listed, exported, "a", "a"), None),
        ("a line taken out", (grown, listed, exported, "a", "a"), None),
        ("a base with no list", (None, grown, exported, "a", "a"), None),
        ("a line a pin move brought", (listed, grown, exported, "a", "b"), None),
        ("a line with the pin unmoved", (listed, grown, exported, "a", "a"), "z_new: a line the range adds while"),
        ("a line with no pin at either side", (listed, grown, exported, None, None), "stays at none"),
        ("a compared function listed again at a pin move",
         (listed, {**listed, "z_compared": NOT_COMPARED_VALUE}, exported, "a", "b"), "z_compared: a line the range adds for"),
    ):
        got = added_findings(*args)
        if (needle is None and got) or (needle is not None and not any(needle in line for line in got)):
            failures.append(f"--added, {what}: expected {needle or 'no finding'}, got {got}")

    # The two mutations of the real tables the check must turn red: one line taken out of the list,
    # and one export added to the inventory.
    try:
        real, _ = load(ROOT)
    except (OSError, ValueError) as err:
        failures.append(f"the tree's tables do not load: {err}")
    else:
        read = tree_reader(ROOT)
        before, missing = check(real, read)
        if missing != len(real.not_compared) and not before:
            failures.append("the tree's number differs from its list while the check is clean")
        if real.not_compared:
            gone = sorted(real.not_compared)[0]
            after, _ = check(_with(real, not_compared=_drop(real.not_compared, gone)), read)
            if f"NEW: {gone} is exported" not in "\n".join(after) or len(after) <= len(before):
                failures.append(f"a line taken out of {NOT_COMPARED} ({gone}) did not turn the check red")
        added, _ = check(_with(real, inventory={**real.inventory, "z_selftest_export": "void z_selftest_export(void)"}), read)
        if "NEW: z_selftest_export" not in "\n".join(added):
            failures.append("an export added to the inventory did not turn the check red")
        # The real list as HEAD's, a base that lacked one of its lines: red unless the pin moved
        # and the base's inventory lacked the function too.
        if real.not_compared:
            gone = sorted(real.not_compared)[0]
            base_list = _drop(real.not_compared, gone)
            if not added_findings(base_list, real.not_compared, real.inventory, "a", "a"):
                failures.append(f"a line ({gone}) added with the pin unmoved did not turn --added red")
            if not added_findings(base_list, real.not_compared, real.inventory, "a", "b"):
                failures.append(f"a line ({gone}) the base exported, added at a pin move, did not turn --added red")
            if added_findings(base_list, real.not_compared, _drop(real.inventory, gone), "a", "b"):
                failures.append(f"a line ({gone}) a pin move brought turned --added red")

    for line in failures:
        print(f"capi-pico-differential selftest: FAIL: {line}")
    if failures:
        return 1
    print("capi-pico-differential selftest: OK")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--added", metavar="BASE..HEAD")
    args = parser.parse_args(argv)
    if args.added is not None:
        return run_added(ROOT, args.added)
    return selftest() if args.selftest else run_check(ROOT)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
