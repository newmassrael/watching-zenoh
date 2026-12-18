#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- every function of zenoh-pico's C API that wz's pico ABI carries,
held to a table of the input classes of its parameters, each cell compared against zenoh-pico or
exempt with a reason, and the number of functions not yet compared, held as a ratchet.

Design: docs/capi-pico-differential.md, sections 2, 3, 5 and 9.4 (the cell runner).

    capi_pico_differential.py --check      the findings of the tree, then the number
    capi_pico_differential.py --selftest   every rule on fixtures, and the two mutations of the
                                           real tables that must turn the check red
    capi_pico_differential.py --program OUT FUNCTION...
                                           the C program of every cell of the functions
    capi_pico_differential.py --compare REFERENCE WZ
                                           the two arms' records judged by each cell's row

## The inventory

The ABI baselines of the pico C ABI (`docs/abi/capi-pico/<arm>--<target>.json`) are zenoh-pico's
headers, and wz's, read through the config.h of every pico-ABI arm for every target by the pinned
compiler (docs/design/capi-abi-baseline.md, sections 2 and 3). Their functions named `z_`, `zp_` or
`ze_` are zenoh-pico's API as wz carries it (the baselines keep no `ze_` name yet, so zenoh-pico's
serialization API is outside the inventory; design, 2.2): wz's own doors are `zext_*`, and that wz names no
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


# --- the cell runner: one C program for both arms, and the judgement of its records ---------------
#
# Design sections 4.1 and 4.2. The program is written from the inventory, the families and the rows,
# compiled once against zenoh-pico's headers and linked twice, against the oracle libzenohpico and
# against wz's library of the same arm; each cell runs in a child of its own, so a crash is an
# outcome. Its records are compared by --compare under the verdict of each cell's row.

#: The prefix of every name the program defines, so none meets a name of zenoh-pico.
_P = "wzd"
#: The byte an object of the junk class is filled with, and the length of the over-limit text.
JUNK = 0xA5
OVER_LIMIT = 65536
#: How long a cell's child may run before it is stopped, in seconds: a stop is its outcome.
CELL_SECONDS = 10

#: The class a parameter takes in a cell that varies another: the first of these the runner can
#: make. A family absent here is not made yet, and its functions' cells are unmade.
TYPICAL = {
    "owned-target": ("gravestone", "junk"),
    "owned-read": ("live", "live-empty", "gravestone"),
    "moved": ("live", "gravestone"),
    "loaned-read": ("typical", "boundary", "live-empty", "loan-of-gravestone"),
    "loaned-write": ("typical", "boundary", "live-empty", "loan-of-gravestone"),
    "view-target": ("junk",),
    "text": ("typical",),
    "bytes-read": ("typical",),
    "unsigned": ("typical",),
    "signed": ("one",),
    "out-value": ("valid",),
    "value-read": ("typical",),
}

#: A role (design, 3.2): a parameter that is the length of the buffer another one points to, by
#: (function, parameter): its classes are read against that buffer, and a length past it reads
#: memory neither library owns, so such a cell is not run.
LENGTH_OF = {
    ("z_bytes_copy_from_buf", 3): 2,
    ("z_keyexpr_is_canon", 2): 1,
    ("z_slice_copy_from_buf", 3): 2,
    ("z_string_copy_from_substr", 3): 2,
    ("z_view_slice_from_buf", 3): 2,
}
PAST_BUFFER = "a length past its buffer reads memory neither library owns"

#: How a value of an owned type is made, by the type's stem: live, live-empty and boundary (one
#: byte). A stem absent here (a reply error, which only a session makes) has those classes unmade.
_LIVE = {
    "string": ('z_string_copy_from_str(&{v}, "live")', "z_string_empty(&{v})", 'z_string_copy_from_str(&{v}, "a")'),
    "slice": ('z_slice_copy_from_buf(&{v}, (const uint8_t *)"live", 4)', "z_slice_empty(&{v})",
              'z_slice_copy_from_buf(&{v}, (const uint8_t *)"a", 1)'),
    "bytes": ('z_bytes_copy_from_buf(&{v}, (const uint8_t *)"live", 4)', "z_bytes_empty(&{v})",
              'z_bytes_copy_from_buf(&{v}, (const uint8_t *)"a", 1)'),
}
#: What is read of a loaned value, by its stem: each a field and the C that prints it from the
#: loan {l} under the record key {k}.
_READERS = {
    "string": ('{p}_size({k}, "{f}.len", z_string_len({l}));',
               '{p}_hex({k}, "{f}.data", z_string_data({l}), z_string_len({l}));'),
    "slice": ('{p}_size({k}, "{f}.len", z_slice_len({l}));',
              '{p}_hex({k}, "{f}.data", z_slice_data({l}), z_slice_len({l}));'),
    "bytes": ('{p}_size({k}, "{f}.len", z_bytes_len({l}));',),
    "reply_err": ('{p}_size({k}, "{f}.payload-len", z_bytes_len(z_reply_err_payload({l})));',),
}
#: What is read of a plain value an out parameter receives, by its type.
_VALUE_READERS = {
    "z_entity_global_id_t": ('{p}_size({k}, "{f}.eid", (size_t)z_entity_global_id_eid({v}));',
                             '{{ z_id_t {p}_z = z_entity_global_id_zid({v}); {p}_hex({k}, "{f}.zid", &{p}_z, sizeof {p}_z); }}'),
}
#: A text or a buffer of each class, and its length; NULL is given the typical length, so the
#: cell asks what a NULL where the buffer was does.
_TEXT = {"null": ("NULL", 14), "empty": ('""', 0), "one-byte": ('"a"', 1), "typical": ('"demo/example/a"', 14),
         "invalid-utf8": ('"\\xff\\xfe"', 2), "over-limit": (f"{_P}_over_limit", OVER_LIMIT)}
_BYTES = {"null": ("NULL", 10), "one-byte": ('(const uint8_t *)"\\x01"', 1), "typical": ('(const uint8_t *)"live-bytes"', 10)}
_UNSIGNED_MAX = {"size_t": "SIZE_MAX", "unsigned long": "ULONG_MAX", "uint32_t": "UINT32_MAX", "uint8_t": "UINT8_MAX"}
_SIGNED = {"int": ("INT_MIN", "INT_MAX"), "int64_t": ("INT64_MIN", "INT64_MAX")}
_STEM = re.compile(r"(?:const )?z_(owned|loaned|moved|view)_([a-z0-9_]+)_t [*]")
_PLAIN = re.compile(r"(?:const )?([a-z_0-9]+) [*]")


@dataclass
class Made:
    """One argument of a cell: the C that makes it, the expression passed, the object behind it a
    returned pointer is placed against, what is read of it after the call, and, for a buffer, its
    length."""

    decls: list[str]
    arg: str
    base: str | None = None
    after: list[str] | None = None
    length: int | None = None


def _readers(stem: str, loan: str, field: str, key: str) -> list[str]:
    return [r.format(p=_P, k=key, f=field, l=loan) for r in _READERS.get(stem, ())]


def make(fn: str, at: int, spelling: str, family: str, cls: str, key: str, buffers: dict[int, int]) -> Made | str:
    """The argument of parameter 'at' of 'fn' in the class 'cls', or why it cannot be made."""
    v, f = f"a{at}", f"a{at}"
    stem_m = _STEM.fullmatch(spelling)
    stem = stem_m.group(2) if stem_m else ""
    if family == "text":
        text, length = _TEXT[cls]
        return Made([], text, length=length)
    if family == "bytes-read":
        data, length = _BYTES[cls]
        return Made([], data, length=length)
    if cls == "null":
        return Made([], "NULL")
    if family in ("unsigned", "signed"):
        ctype = spelling
        if (fn, at) in LENGTH_OF:
            own = buffers.get(LENGTH_OF[(fn, at)], 0)
            value = {"zero": 0, "one": 1, "typical": own}.get(cls)
            if value is None or value > own:
                return PAST_BUFFER
            return Made([], f"({ctype}){value}")
        if family == "unsigned":
            top = _UNSIGNED_MAX[ctype]
            value = {"zero": "0", "one": "1", "typical": "42", "max-minus-one": f"{top} - 1", "max": top}[cls]
        else:
            low, top = _SIGNED[ctype]
            value = {"min": low, "minus-one": "-1", "zero": "0", "one": "1", "max": top}[cls]
        return Made([], f"({ctype})({value})")
    if family in ("owned-target", "owned-read", "moved", "loaned-read", "loaned-write"):
        owned = f"z_owned_{stem}_t"
        o = v if family == "owned-target" else f"o{at}"
        decls = [f"{owned} {o};", f"z_internal_{stem}_null(&{o});"]
        made = {"live": 0, "typical": 0, "live-empty": 1, "boundary": 2}
        if cls == "junk":
            decls = [f"{owned} {o};", f"memset(&{o}, {JUNK}, sizeof {o});"]
        elif cls in made:
            if stem not in _LIVE:
                return f"no {cls} {stem} is made without a session"
            decls.append(_LIVE[stem][made[cls]].format(v=o) + ";")
        elif cls in ("moved-from", "dropped"):
            if stem in _LIVE:
                decls.append(_LIVE[stem][0].format(v=o) + ";")
            if cls == "moved-from":
                decls += [f"{owned} {o}_to;", f"z_{stem}_take(&{o}_to, z_{stem}_move(&{o}));"]
            else:
                decls.append(f"z_{stem}_drop(z_{stem}_move(&{o}));")
        elif cls not in ("gravestone", "loan-of-gravestone"):
            return f"the class {cls} of {family} is not made yet"
        if family == "owned-target":
            after = [f'{_P}_int({key}, "{f}.check", z_internal_{stem}_check(&{o}));',
                     f"if (z_internal_{stem}_check(&{o}) && {_P}_ok) {{",
                     *("    " + r for r in _readers(stem, f"z_{stem}_loan(&{o})", f, key)), "}"]
            return Made(decls, f"&{o}", f"&{o}", after)
        if family == "owned-read":
            return Made(decls, f"&{o}", f"&{o}")
        if family == "moved":
            return Made(decls, f"z_{stem}_move(&{o})", f"&{o}",
                        [f'{_P}_int({key}, "{f}.source-check", z_internal_{stem}_check(&{o}));'])
        loan = f"z_{stem}_loan(&{o})" if family == "loaned-read" else f"z_{stem}_loan_mut(&{o})"
        return Made(decls, loan, f"&{o}")
    if family == "view-target":
        if cls != "junk":
            return f"the class {cls} of {family} is not made yet"
        view = f"z_view_{stem}_t"
        decls = [f"{view} {v};", f"memset(&{v}, {JUNK}, sizeof {v});", f"{view} {v}_was;",
                 f"memcpy(&{v}_was, &{v}, sizeof {v});"]
        after = [f'{_P}_int({key}, "{f}.untouched", memcmp(&{v}, &{v}_was, sizeof {v}) == 0);',
                 f"if ({_P}_ok) {{", *("    " + r for r in _readers(stem, f"z_view_{stem}_loan(&{v})", f, key)), "}"]
        return Made(decls, f"&{v}", f"&{v}", after)
    plain = _PLAIN.fullmatch(spelling)
    if family in ("out-value", "value-read") and plain:
        ctype = plain.group(1)
        decls = [f"{ctype} {v};"]
        if family == "out-value":
            decls += [f"memset(&{v}, {JUNK}, sizeof {v});", f"{ctype} {v}_was;", f"memcpy(&{v}_was, &{v}, sizeof {v});"]
            readers = [r.format(p=_P, k=key, f=f, v=f"&{v}") for r in _VALUE_READERS.get(ctype, ())]
            after = [f'{_P}_int({key}, "{f}.untouched", memcmp(&{v}, &{v}_was, sizeof {v}) == 0);',
                     f"if ({_P}_ok) {{", *("    " + r for r in readers or (f'{_P}_hex({key}, "{f}.value", &{v}, sizeof {v});',)), "}"]
            return Made(decls, f"&{v}", f"&{v}", after)
        fill = {"zero": f"memset(&{v}, 0, sizeof {v});", "all-ones": f"memset(&{v}, 0xff, sizeof {v});",
                "typical": f"for (size_t {v}_i = 0; {v}_i < sizeof {v}; {v}_i++) ((uint8_t *)&{v})[{v}_i] = (uint8_t)({v}_i + 1);"}
        decls.append(fill[cls])
        return Made(decls, f"&{v}", f"&{v}")
    return f"the family {family} is not made yet"


def _family(spelling: str, families: dict[str, tuple[re.Pattern[str], tuple[str, ...]]]) -> str:
    return next(name for name, (pattern, _) in families.items() if pattern.fullmatch(spelling))


def _return_type(fn: str, proto: str) -> str:
    return proto[:proto.index(f"{fn}(")].strip()


def cell_body(fn: str, proto: str, cell: str, families: dict[str, tuple[re.Pattern[str], tuple[str, ...]]]) -> list[str]:
    """The C statements of one cell, which print its record under the key '<fn> <cell>'."""
    key = f'"{fn} {cell}"'
    params = parameters(fn, proto) or []
    at, _, cls = cell.partition(" ")
    varied = int(at)
    # A length is made after the buffer it is the length of.
    order = sorted(range(1, len(params) + 1), key=lambda i: ((fn, i) in LENGTH_OF, i))
    made: dict[int, Made] = {}
    buffers: dict[int, int] = {}
    used = []
    for i in order:
        spelling = params[i - 1]
        family = _family(spelling, families)
        if i == varied:
            got = make(fn, i, spelling, family, cls, key, buffers)
            if isinstance(got, str):
                return [f'{_P}_say({key}, "unmade", "{got}");']
        else:
            got = "no typical class is made"
            for typical in TYPICAL.get(family, ()):
                got = make(fn, i, spelling, family, typical, key, buffers)
                if isinstance(got, Made):
                    used.append(f"{i}:{typical}")
                    break
            if isinstance(got, str):
                return [f'{_P}_say({key}, "unmade", "parameter {i}: {got}");']
        if got.length is not None:
            buffers[i] = got.length
        made[i] = got
    ret = _return_type(fn, proto)
    args = ", ".join(made[i].arg for i in range(1, len(params) + 1))
    out = [d for i in range(1, len(params) + 1) for d in made[i].decls]
    if used:
        out.append(f'{_P}_say({key}, "with", "{" ".join(used)}");')
    bases = [(i, made[i].base) for i in range(1, len(params) + 1) if made[i].base]
    if ret == "void":
        out += [f"{fn}({args});", f"int {_P}_ok = 1;"]
    elif ret == "z_result_t":
        out += [f"z_result_t {_P}_r = {fn}({args});", f'{_P}_int({key}, "rc", (long long){_P}_r);',
                f"int {_P}_ok = {_P}_r == 0;"]
    elif ret in ("_Bool", "bool", "int"):
        out += [f'{_P}_int({key}, "ret", (long long){fn}({args}));', f"int {_P}_ok = 1;"]
    elif ret in _UNSIGNED_MAX:
        out += [f'{_P}_size({key}, "ret", (size_t){fn}({args}));', f"int {_P}_ok = 1;"]
    elif ret.endswith("*"):
        out.append(f"const void *{_P}_p = (const void *){fn}({args});")
        where = " else ".join(
            f'if ({_P}_p == (const void *){b}) {_P}_say({key}, "ret", "arg{i}"); '
            f'else if ((const char *){_P}_p > (const char *){b} && (const char *){_P}_p < (const char *){b} + sizeof *{b}) '
            f'{_P}_say({key}, "ret", "inside-arg{i}");' for i, b in bases)
        out.append(f'if ({_P}_p == NULL) {_P}_say({key}, "ret", "null"); else {where + " else " if where else ""}'
                   f'{_P}_say({key}, "ret", "other");')
        loaned = _STEM.fullmatch(ret)
        if loaned and loaned.group(1) == "loaned":
            out += [f"if ({_P}_p != NULL) {{",
                    *("    " + r for r in _readers(loaned.group(2), f"(const z_loaned_{loaned.group(2)}_t *){_P}_p", "ret", key)),
                    "}"]
        out.append(f"int {_P}_ok = 1;")
    else:
        return [f'{_P}_say({key}, "unmade", "the return type {ret} is not read yet");']
    for i in range(1, len(params) + 1):
        out += made[i].after or []
    out.append(f"(void){_P}_ok;")
    return out


_PRELUDE = r'''// Written by scripts/lib/capi_pico_differential.py --program; compiled once and linked twice.
#include <limits.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#include "zenoh-pico.h"

static char @_over_limit[@OVER + 1];

static void @_say(const char *k, const char *f, const char *v) { printf("%s\t%s=%s\n", k, f, v); }
static void @_int(const char *k, const char *f, long long v) { printf("%s\t%s=%lld\n", k, f, v); }
static void @_size(const char *k, const char *f, size_t v) { printf("%s\t%s=%zu\n", k, f, v); }
static void @_hex(const char *k, const char *f, const void *p, size_t n) {
    const unsigned char *b = (const unsigned char *)p;
    printf("%s\t%s=", k, f);
    if (b == NULL) {
        printf("null\n");
        return;
    }
    if (n > 64) {
        printf("%zu:", n);
        n = 64;
    }
    printf("[");
    for (size_t i = 0; i < n; i++) printf("%02x", b[i]);
    printf("]\n");
}
'''


def program(inputs: Inputs, functions: list[str]) -> str:
    """The C program of every cell of 'functions': one child a cell, a record line a field, the
    cells an exemption row names left out, and a last line that counts the cells."""
    families, _ = families_of(inputs.families)
    cells, _ = cells_of(inputs)
    out = [_PRELUDE.replace("@OVER", str(OVER_LIMIT)).replace("@", _P)]
    table = []
    for fn in functions:
        for n, cell in enumerate(cells[fn]):
            name = f"{_P}_{fn}_{n}"
            key = f"{fn} {cell}"
            if inputs.cells.get(key, "").startswith("exempt "):
                body = [f'{_P}_say("{key}", "skipped", "exempt");']
            else:
                body = cell_body(fn, inputs.inventory[fn], cell, families)
            out += [f"static void {name}(void) {{", *("    " + line for line in body), "}", ""]
            table.append((key, name))
    out += ["static const struct {", "    const char *key;", "    void (*run)(void);", f"}} {_P}_cells[] = {{",
            *(f'    {{"{key}", {name}}},' for key, name in table), "};", "",
            "int main(void) {",
            "    setvbuf(stdout, NULL, _IONBF, 0);",
            f"    memset({_P}_over_limit, 'a', {OVER_LIMIT});",
            f'    printf("{_P}\\terr-null=%d\\terr-invalid=%d\\n", (int)_Z_ERR_NULL, (int)_Z_ERR_INVALID);',
            f"    size_t n = sizeof {_P}_cells / sizeof {_P}_cells[0];",
            "    for (size_t i = 0; i < n; i++) {",
            "        pid_t child = fork();",
            "        if (child == 0) {",
            f"            alarm({CELL_SECONDS});",
            f"            {_P}_cells[i].run();",
            "            _exit(0);",
            "        }",
            "        int status = 0;",
            "        if (child < 0 || waitpid(child, &status, 0) != child) {",
            f'            printf("%s\\tharness=no child\\n", {_P}_cells[i].key);',
            "            continue;",
            "        }",
            "        if (WIFSIGNALED(status)) {",
            f'            printf("%s\\tsignal=%d\\n", {_P}_cells[i].key, WTERMSIG(status));',
            "        } else if (WEXITSTATUS(status) != 0) {",
            f'            printf("%s\\texit=%d\\n", {_P}_cells[i].key, WEXITSTATUS(status));',
            "        }",
            "    }",
            f'    printf("{_P}\\tcells=%zu\\n", n);',
            "    return 0;",
            "}", ""]
    return "\n".join(out)


def records(text: str) -> tuple[dict[str, list[str]], dict[str, str]]:
    """The records of a run (cell key to its fields in order) and the program's own fields."""
    cells: dict[str, list[str]] = {}
    own: dict[str, str] = {}
    for line in text.splitlines():
        key, tab, rest = line.partition("\t")
        if not tab:
            continue
        if key == _P:
            own.update(part.partition("=")[::2] for part in rest.split("\t"))
        else:
            cells.setdefault(key, []).append(rest)
    return cells, own


def _stronger(record: list[str], cls: str, own: dict[str, str]) -> str | None:
    """Why 'record', wz's in a cell zenoh-pico leaves undefined, is not the stronger guarantee."""
    fields = dict(part.partition("=")[::2] for part in record)
    if "signal" in fields or "exit" in fields:
        return "it ended by a signal or an exit"
    want = own.get("err-null") if cls == "null" else own.get("err-invalid")
    if "rc" in fields and fields["rc"] != want:
        return f"rc={fields['rc']}, not {want}"
    held = [name for name, value in fields.items() if name.endswith(".check") and value != "0"]
    if held:
        return f"{', '.join(held)} is not the gravestone"
    written = [name for name, value in fields.items() if name.endswith(".untouched") and value != "1"]
    if written:
        return f"{', '.join(written)}: a plain out parameter was written"
    return None


def compare(reference: str, wz: str, rows: dict[str, str]) -> tuple[list[str], list[str]]:
    """What the two runs say under each cell's row: the lines to print, and the failures. A cell
    with no row is told and judges nothing; its function is in the not-compared list."""
    ref, ref_own = records(reference)
    got, got_own = records(wz)
    told, failed = [], []
    if "cells" not in ref_own or int(ref_own["cells"]) != len(ref):
        failed.append(f"the reference arm recorded {len(ref)} cell(s) and said {ref_own.get('cells', 'nothing')}: it did not run whole")
    if got_own.get("cells") != ref_own.get("cells"):
        failed.append(f"the wz arm said {got_own.get('cells', 'nothing')} cell(s), the reference {ref_own.get('cells', 'nothing')}")
    for key in sorted(set(got) - set(ref)):
        failed.append(f"{key}: the wz arm recorded a cell the reference did not")
    counts = {"equal": 0, "differ": 0, "unmade": 0}
    for key, expected in ref.items():
        actual = got.get(key)
        row = rows.get(key, "")
        verdict = row.split(" ", 1)[0] if row else ""
        unmade = any(f.startswith(("unmade=", "skipped=")) for f in expected)
        if actual is None:
            failed.append(f"{key}: the wz arm recorded nothing")
            continue
        if unmade:
            counts["unmade"] += 1
            if actual != expected:
                failed.append(f"{key}: an unmade cell reads otherwise on the two arms: {actual} and {expected}")
            told.append(f"{key}: {'; '.join(expected)}")
            continue
        same = actual == expected
        counts["equal" if same else "differ"] += 1
        said = f"{key}: {'equal' if same else 'DIFFER'} ({verdict or 'no row'})\n    pico: {'; '.join(expected)}"
        if not same:
            said += f"\n    wz:   {'; '.join(actual)}"
        told.append(said)
        if verdict == "compared" and not same:
            failed.append(f"{key}: its row says compared and the records differ")
        elif verdict == "pico-defect" and same:
            failed.append(f"{key}: its row says pico-defect and the records are equal: the row is stale")
        elif verdict == "stronger":
            why = _stronger(actual, key.rsplit(" ", 1)[1], got_own)
            if why:
                failed.append(f"{key}: its row says stronger and wz's record is not: {why}")
    told.append(f"{len(ref)} cell(s): {counts['equal']} equal, {counts['differ']} differ, {counts['unmade']} unmade or skipped")
    return told, failed


def run_program(root: pathlib.Path, out: str, functions: list[str]) -> int:
    try:
        inputs, findings = load(root)
    except (OSError, ValueError) as err:
        print(f"capi-pico-differential: FAIL: {err}", file=sys.stderr)
        return 2
    unknown = [fn for fn in functions if fn not in inputs.inventory]
    if findings or unknown:
        for line in findings + [f"{fn} is not a function of the inventory" for fn in unknown]:
            print(f"capi-pico-differential: {line}", file=sys.stderr)
        return 2
    pathlib.Path(out).write_text(program(inputs, functions), encoding="utf-8")
    return 0


def run_compare(root: pathlib.Path, reference: str, wz: str) -> int:
    try:
        inputs, _ = load(root)
        told, failed = compare(pathlib.Path(reference).read_text(encoding="utf-8"),
                               pathlib.Path(wz).read_text(encoding="utf-8"), inputs.cells)
    except (OSError, ValueError) as err:
        print(f"capi-pico-differential: FAIL: {err}")
        return 2
    for line in told:
        print(line)
    for line in failed:
        print(f"capi-pico-differential: FAIL {line}")
    return 1 if failed else 0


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

    failures.extend(_runner_selftest())
    for line in failures:
        print(f"capi-pico-differential selftest: FAIL: {line}")
    if failures:
        return 1
    print("capi-pico-differential selftest: OK")
    return 0


#: The functions whose program the runner's selftest writes from the tree: one of each kind of
#: parameter the runner makes, and one whose live values only a session makes.
_RUNNER_FUNCTIONS = ("z_keyexpr_is_canon", "z_reply_err_loan", "z_bytes_get_contiguous_view",
                     "z_entity_global_id_new", "z_string_copy_from_str", "z_slice_copy_from_buf")


def _runner_selftest() -> list[str]:
    failures = []
    own = f"{_P}\terr-null=-127\terr-invalid=-75\n"

    def run(*cells: tuple[str, str]) -> str:
        return own + "".join(f"{key}\t{field}\n" for key, field in cells) + f"{_P}\tcells={len({k for k, _ in cells})}\n"

    k = "z_f 1 null"
    for what, ref, wz, rows, needle in (
        ("equal records and no row", run((k, "rc=0")), run((k, "rc=0")), {}, None),
        ("records that differ and no row", run((k, "signal=11")), run((k, "rc=-127")), {}, None),
        ("a compared row whose records are equal", run((k, "rc=0")), run((k, "rc=0")), {k: "compared t::x"}, None),
        ("a compared row whose records differ", run((k, "rc=0")), run((k, "rc=-1")), {k: "compared t::x"},
         "its row says compared"),
        ("a pico-defect row whose records are equal", run((k, "rc=0")), run((k, "rc=0")), {k: "pico-defect x"},
         "the row is stale"),
        ("a stronger row wz holds", run((k, "signal=11")), run((k, "rc=-127"), (k, "a1.check=0")), {k: "stronger t::x"}, None),
        ("a stronger row with the code of another class", run((k, "signal=11")), run((k, "rc=-75")),
         {k: "stronger t::x"}, "rc=-75, not -127"),
        ("a stronger row wz crashes in", run((k, "signal=11")), run((k, "signal=11")), {k: "stronger t::x"},
         "by a signal"),
        ("a stronger row whose target is not the gravestone", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a1.check=1")), {k: "stronger t::x"}, "a1.check is not the gravestone"),
        ("a stronger row whose plain out value was written", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a2.untouched=0")), {k: "stronger t::x"}, "a plain out parameter was written"),
        ("a stronger row whose plain out value stood", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a2.untouched=1")), {k: "stronger t::x"}, None),
        ("a reference that did not run whole", own + f"{k}\trc=0\n", run((k, "rc=0")), {}, "did not run whole"),
        ("a cell the wz arm did not record", run((k, "rc=0")), own + f"{_P}\tcells=1\n", {}, "recorded nothing"),
        ("a cell only the wz arm recorded", run((k, "rc=0")), run((k, "rc=0"), ("z_g 0 call", "rc=0")), {},
         "the reference did not"),
        ("an unmade cell read otherwise", run((k, "unmade=x")), run((k, "unmade=y")), {}, "an unmade cell"),
    ):
        told, failed = compare(ref, wz, rows)
        if (needle is None and failed) or (needle is not None and not any(needle in line for line in failed)):
            failures.append(f"--compare, {what}: expected {needle or 'no failure'}, got {failed}")
        if not told or "cell(s):" not in told[-1]:
            failures.append(f"--compare, {what}: no count of the cells was told")

    try:
        real, _ = load(ROOT)
    except (OSError, ValueError) as err:
        return failures + [f"the tree's tables do not load for the runner: {err}"]
    cells, _ = cells_of(real)
    # Without the tree's rows, so an exemption row does not leave out a cell this asks about.
    text = program(_with(real, cells={}), list(_RUNNER_FUNCTIONS))
    keys = [f"{fn} {cell}" for fn in _RUNNER_FUNCTIONS for cell in cells[fn]]
    missing = [key for key in keys if f'{{"{key}", ' not in text]
    if missing:
        failures.append(f"--program: cells with no entry in the program's table: {missing[:3]}")
    for needle, what in (
        ('z_keyexpr_is_canon(NULL, (size_t)14)', "a NULL text is given the typical length"),
        ('"z_keyexpr_is_canon 2 max", "unmade", "' + PAST_BUFFER, "a length past its buffer is not run"),
        ('z_slice_copy_from_buf(&a1, (const uint8_t *)"live-bytes", (size_t)0)', "a length of zero is run"),
        ('z_string_copy_from_str(&a1, "")', "the empty text is a cell"),
        ('"z_reply_err_loan 1 live", "unmade", "no live reply_err is made without a session"',
         "a value only a session makes is unmade, and says why"),
        ('"z_reply_err_loan 1 gravestone", "ret", "inside-arg1"', "a returned pointer is placed against the arguments"),
        ('z_bytes_empty(&o1)', "the empty payload is made for the contiguous view"),
        ('"z_entity_global_id_new 1 valid", "a1.untouched"', "an out value is read for being untouched"),
        ('"z_string_copy_from_str 1 gravestone", "a1.check"', "an owned target's check is recorded"),
        ("pid_t child = fork();", "each cell runs in a child"),
        (f'"{_P}\\tcells=%zu\\n"', "the program counts its cells"),
    ):
        if needle not in text:
            failures.append(f"--program: {what}: {needle!r} is not in the program")
    first = keys[0]
    skipped = program(_with(real, cells={**real.cells, first: "exempt a reason of words"}), list(_RUNNER_FUNCTIONS))
    if f'{_P}_say("{first}", "skipped", "exempt");' not in skipped:
        failures.append("--program: a cell an exemption row names is run")
    return failures


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--added", metavar="BASE..HEAD")
    mode.add_argument("--program", nargs="+", metavar=("OUT", "FUNCTION"))
    mode.add_argument("--compare", nargs=2, metavar=("REFERENCE", "WZ"))
    args = parser.parse_args(argv)
    if args.added is not None:
        return run_added(ROOT, args.added)
    if args.program is not None:
        if len(args.program) < 2:
            parser.error("--program takes the file to write and one function at least")
        return run_program(ROOT, args.program[0], args.program[1:])
    if args.compare is not None:
        return run_compare(ROOT, *args.compare)
    return selftest() if args.selftest else run_check(ROOT)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
