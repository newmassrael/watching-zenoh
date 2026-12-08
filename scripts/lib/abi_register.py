#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4969 (no register item) -- the numbers of each C ABI of the repository, kept in one register a
family and written into the files that state them by this program alone.

Design: docs/design/abi-revision-at-landing.md. The revision, the major and the rows of a family
(the id of each pico capability, the revision each wz-capi-c door arrived at) are facts of the order
in which changes reach main, which only the landing queue knows, so a lane never writes one. A lane
declares its change in a pending record; the landing numbers it into its family's register; every
file that states a number is generated from the register.

    abi_register.py generate     write the generated files from the registers and the pending
                                 records, each record numbered as a landing on this tree would
                                 number it: what a verification tree runs before its lanes
    abi_register.py file         file the pending records as a landing does (section Filing):
                                 the bx action `abi-file` runs it through scripts/abi-file.sh
    abi_register.py --pending    print the names of the checkout's pending records, one a line:
                                 scripts/abi-file.sh asks it before it needs any tool
    abi_register.py --check [S]  the registers, the pending records, the generated files, the
                                 catalogs and the tokens (section Check), of the checkout, or of
                                 the index (S ':', the pre-commit hook) or a commit (S '<rev>:');
                                 reads no compiler
    abi_register.py --landed S   refuse a commit (S '<rev>:') that holds a pending record: main
                                 never does, because the landing filed them (pre-push gate 1b)
    abi_register.py --selftest   every rule on fixture trees, and two landings on a temporary
                                 git repository

## The families

FAMILIES names each C ABI whose numbers a register holds, and for each: its register, the kind of
its rows, its catalog (what a lane edits, read with no compiler), its generated files and the
directories its token may stand in.

  capi-pico  docs/abi/capi-pico/register.toml. Rows: [[capability]], each numbered by an id. The
             catalog is the [[capability]] rows of deploy/wz-config.toml whose abis hold "pico".
             Generated: zext/revision.h, revision_generated.rs and capabilities_generated.rs. Its
             baselines are written at filing by capi_abi_baseline_gate.py --write.
  capi-c     docs/abi/capi-c/register.toml. Rows: [[symbol]], each a wz_capi_c_* door with the
             revision that brought it. The catalog is the doors crates/wz-capi-c/include/wz_capi_c.h
             declares with the prefix its include guard names (capi_c_wz_door_header.declared);
             that the built library exports exactly these is capi_c_abi_pin.py's, a lane's, which
             reads the library with nm and asks its revision. Generated: wz_capi_c_revision.h and
             crates/wz-capi-c/src/revision_generated.rs. It has no baselines.

The other C libraries keep their own pins (section 11 of the design says why): wz-capi-dissect
(capi_abi_pin.py) and wz-capi-replay (capi_replay_abi_pin.py), whose tables a port in
tools/wz-verify reads too; wz-capi-pico-lib and wz-capi-pico-ext are forms of the pico ABI.

## The register

docs/abi/<family>/register.toml, in the one form render_register writes:

    family = "<family>"
    released_majors = [<major>, ...]     the majors a release has shipped, ascending

    [[revision]]                         one row a revision, from 1, one by one
    revision = <n>
    major = <m>                          the row before's, or one more; 1 at the first
    records = ["<name>", ...]            optional: the pending records it was filed from
    summary = '''...'''                  what the revision added or changed

    [[correction]]                       optional: one row a correction, appended (Corrections)
    revision = <n>                       the filed revision whose words it corrects
    records = ["<name>", ...]            optional: the pending record it was filed from
    summary = '''...'''                  the words a reader is told in place of the revision's
    reason = '''...'''                   why
    approved_by = "..."                  who approved it, on one line

    [[capability]]                       capi-pico: one row an id ever given, ascending
    id = <id>
    name = "<catalog id>"
    since = <n>                          optional: the revision that gave the id
    retired = <n>                        optional: the revision that retired it

    [[symbol]]                           capi-c: one row a door ever exported, in the order
    name = "<door>"                      of their since
    since = <n>                          the revision that brought it
    retired = <n>                        optional: the revision that took it out

The current revision and major are the last row's. A retired row stays, so an id is never given
again and a door's history is kept.

## A pending record

docs/abi/pending/<name>.toml, the change a lane declares, with exactly these keys:

    summary = '''...'''                  required
    change = "addition"                  required: "addition", "meaning" or "break"
    family = "capi-c"                    the family it changes; a record without one is capi-pico's
    reason = "..."                       required of a meaning and a break, refused of an addition
    approved_by = "..."                  required of a meaning and a break, refused of an addition:
                                         who approved it (the coordinator), on one line
    adds = ["<catalog name>", ...]       rows of the family's catalog to give a row
    retires = ["<catalog name>", ...]    rows of the register to retire
    release = true                       the current major has shipped
    corrects = <n>                       a correction's: the filed revision it corrects
    korean = '''...'''                   the Korean of what the revision says of this record: its
                                         summary and, of a meaning or a break, its approval line.
                                         Required of a record of the family whose revision history
                                         the package's manual translates (capi_manual.py REGISTER)
                                         that makes a revision, refused of any other: a correction's
                                         Korean is the catalog's entry itself, in its commit

The kinds of change, which capi_abi_baseline_gate.py holds to what the pico headers show (its
section Declared changes):
  addition  new names only: a function, a type, a macro, an enumerator of an open enum, a member
            appended to a sized struct, or a row it gives;
  meaning   what a door or a value does changes as its documentation states it, and no signature,
            value or layout changes;
  break     a signature, a value or a layout changes, or a row is retired.
  correction  nothing of the ABI changes: the words a filed revision says to a reader are wrong
            (section Corrections); it takes no adds, retires or release.
A meaning, a break and a correction are a decision of the coordinator: the record names who
approved it and why.
The register's row keeps both with the record's summary, and a pico break's reason goes to the
baselines' changes as well.

## How a landing numbers the pending records (assign)

All the records of one family on one tree make one revision of that family, its last + 1. A
release records the current major as released; then a break moves the major by one when the
current major is released, so two breaks of an unreleased major leave it. Each added capability
takes the largest id ever given + 1, records in name order and ids in the order a record lists
them; each added door is a row since the new revision, in the same order. A retired row is marked
with the new revision.

## Filing

A landing runs `file` on the candidate: for each family that has a pending record it numbers them
(assign), writes the register and the generated files and puts the new revision where a header or
a source of the family's token directories holds the token @abi-revision; for capi-pico it writes
the baselines with `capi_abi_baseline_gate.py --write` from the headers as filed (the breaks'
reasons are the baseline's reason). For the family whose revision history the package's manual
translates, it appends the new revision's entry to the Korean catalog of that history: its id
`revision-<n>`, the manual's key of the English it was filed with, and its records' Korean, joined as
their summaries are; the number is the landing's, so the entry is the filing's to write and the
Korean the lane's, carried by its record. Then it deletes the records. The baselines need the pinned
compiler, which bx places the action by; when the gate refuses, or a record of that family carries
no Korean, every file the filing wrote is put back as it was and the item is returned. A tree with
no pending record writes nothing.

## Corrections

A filed revision never changes (check 6): its summary is the record of what the landing said. When
its words must not reach a reader (the release notes and the manual of a package read them), a
correction record files a [[correction]] row, appended as revisions are, and numbers nothing: no
revision, no generated file, no baseline, and a token beside a correction alone is refused. What a
reader is told of a revision is its last correction's summary, else its own (shown_summary).

## Check

For each family:
1. the register reads by the rules above and is in the form render_register writes;
2. each pending record reads by the rules above, against its family's register and catalog;
3. the generated files are, all of them, what generate writes from the register, or all of them
   what it writes from the register and the family's pending records (a verification tree);
4. the catalog is the rows of the register that are not retired, less the ones a pending record
   retires, and the ones a pending record adds;
5. the token @abi-revision stands in the family's directories only in a tree that holds a pending
   record of the family;
6. against the merge base with origin/main, the register only grows (growth_findings): no row
   the base holds changes, but for the retired mark of a new revision, new revisions and rows
   follow the base's last ones, and the released majors start with the base's.

   The merge base's corrections are the first rows of the register's, as its revisions are;
8. for each family a package ships (SHIPPED_ABI_FAMILIES of pico_windows_package.py), what every
   revision says to a reader, its pending records numbered and corrections applied, holds no name
   of the core by the package's own judge of a shipped text (shipped_core_names); nor, where the
   package's manual translates that history, does the Korean a reader is told: each revision's
   entry of the catalog and each pending record's korean (korean_core_name_findings).
9. for the family whose revision history the package's manual translates (capi_manual.py REGISTER),
   what every filed revision says to a reader, its pending corrections applied, is what the Korean
   catalog of that history translates (translation_findings): its entry names the English by the
   manual's own key, so a correction lands in one commit with its translation; and each pending
   record of that family that makes a revision carries its Korean (korean), which the filing writes
   as the new revision's entry, while a record of a family no manual translates carries none.

7. (--landed) main holds no pending record: a filing deletes the ones it numbers.

The index, a commit and the merge base are read with git by --check and --landed alone; the
selftest reads its fixtures, and runs git only on the repository its landing arms make.
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

# The repository's reader of TOML for the floor interpreter, as round_descriptor.py reads it.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from wz_config import read_decl_toml  # noqa: E402
import capi_c_wz_door_header  # noqa: E402  the reader of wz_capi_c.h's declared doors

ROOT = Path(__file__).resolve().parents[2]
PENDING = Path("docs/abi/pending")
TOKEN = "@abi-revision"
TOKEN_SUFFIXES = (".h", ".rs")
NAME_RE = re.compile(r"[a-z0-9][a-z0-9-]*")
CHANGES = ("addition", "meaning", "break", "correction")
# The kinds the coordinator approves: each names who approved it and why.
APPROVED = ("meaning", "break")
# The words a revision's approval line opens with, by its kind: a sentence a reader of the release
# notes and the manual reads, never the register's word for the kind set into a frame.
APPROVAL_OPENING = {"meaning": "A change of meaning", "break": "A break"}
# The kind that numbers nothing: it corrects the words of a filed revision (section Corrections).
CORRECTION = "correction"
REVISION_KEYS = ("revision", "major", "records", "summary")
REVISION_REQUIRED = ("revision", "major", "summary")
CAPABILITY_KEYS = ("id", "name", "since", "retired")
SYMBOL_KEYS = ("name", "since", "retired")
CORRECTION_KEYS = ("revision", "records", "summary", "reason", "approved_by")
CORRECTION_REQUIRED = ("revision", "summary", "reason", "approved_by")
RECORD_KEYS = ("summary", "change", "family", "reason", "approved_by", "adds", "retires", "release",
               "corrects", "korean")
# The family of a record that names none: every record was the pico ABI's before capi-c joined.
DEFAULT_FAMILY = "capi-pico"
#: What a ''' string cannot hold as it is (round_descriptor.py says why).
_NOT_LITERAL = re.compile("'''|[\x00-\x08\x0b-\x1f\x7f\x85\U00002028\U00002029]")

# The pico family's files.
CATALOG = Path("deploy/wz-config.toml")
ABI = "pico"
REVISION_H = Path("crates/wz-capi-core/include/zext/revision.h")
REVISION_RS = Path("crates/wz-capi-pico/src/revision_generated.rs")
CAPABILITIES_RS = Path("crates/wz-capi-pico/src/capabilities_generated.rs")
# The baselines' directory, which a filing writes through capi_abi_baseline_gate.py --write.
BASELINES = Path("docs/abi/capi-pico")

# The capi-c family's files.
C_HEADER = Path("crates/wz-capi-c/include/wz_capi_c.h")
C_REVISION_H = Path("crates/wz-capi-c/include/wz_capi_c_revision.h")
C_REVISION_RS = Path("crates/wz-capi-c/src/revision_generated.rs")
C_DOOR_RE = re.compile(r"wz_capi_c_[a-z0-9_]+")

PICO_HEAD = (
    "# The numbers of the pico C ABI: each revision with its major and what it changed, and the id\n"
    "# of each capability. Written by the landing of each change (scripts/lib/abi_register.py),\n"
    "# never by hand; every file that states a number is generated from it\n"
    "# (docs/design/abi-revision-at-landing.md).\n"
)
C_HEAD = (
    "# The numbers of wz-capi-c's own C ABI: each revision with its major and what it changed, and\n"
    "# each wz_capi_c_* door with the revision that brought it. Written by the landing of each\n"
    "# change (scripts/lib/abi_register.py), never by hand; the revision the library and its header\n"
    "# state is generated from it (docs/design/abi-revision-at-landing.md).\n"
    "#\n"
    "# The doors are the functions crates/wz-capi-c/include/wz_capi_c.h declares with the prefix\n"
    "# its include guard names (capi_c_wz_door_header.declared), read with no compiler. That the\n"
    "# built library exports exactly these, in every profile, and answers this revision from\n"
    "# wz_capi_c_abi_version is held by scripts/lib/capi_c_abi_pin.py, which reads the library\n"
    "# with nm and loads it. The z_* / zc_* / ze_* doors are upstream zenoh-c's contract and have\n"
    "# no row; a change of what one does, as wz_capi_c.h states it, is a revision of meaning.\n"
)


def rust_head(register: Path) -> str:
    return (
        "// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial\n"
        "// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael\n"
        "//\n"
        f"// GENERATED from {register.as_posix()} by scripts/lib/abi_register.py.\n"
        "// Do not edit: `abi_register.py --check` fails when this file is stale.\n"
    )


class Refusal(Exception):
    """The tree does not hold its ABI numbers as this program states; the message names the rule."""


@dataclass(frozen=True)
class Family:
    """One C ABI whose numbers a register holds (section The families)."""

    name: str
    register: Path
    # "capability": rows numbered by an id; "symbol": rows named by an exported door.
    rows: str
    head: str
    catalog: Path
    read_catalog: Callable[[str, str], list[str]]
    # What a name of the catalog is, in a finding: "a <catalog_noun>".
    catalog_noun: str
    row_re: re.Pattern
    render: Callable[[dict], dict[Path, str]]
    token_dirs: tuple[Path, ...]
    # The directory capi_abi_baseline_gate.py --write writes at filing, or None.
    baselines: Path | None

    @property
    def numbered(self) -> bool:
        return self.rows == "capability"


def _toml(text: str, where: str) -> dict:
    try:
        return read_decl_toml(text)
    except ValueError as err:
        raise Refusal(f"{where}: not a TOML document: {err}") from err


def _count(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value >= 1


def _prose(value: object) -> bool:
    return isinstance(value, str) and bool(value.strip()) and not _NOT_LITERAL.search(value)


def _line(value: object) -> bool:
    return _prose(value) and "\n" not in value.strip()


def _names(value: object, pattern: re.Pattern = NAME_RE) -> bool:
    return (isinstance(value, list) and all(isinstance(v, str) and pattern.fullmatch(v) for v in value)
            and len(set(value)) == len(value))


def _keys(row: dict, known: tuple[str, ...], required: tuple[str, ...], where: str) -> None:
    unknown = sorted(set(row) - set(known))
    if unknown:
        raise Refusal(f"{where}: unknown key(s) {', '.join(unknown)}; it takes {', '.join(known)}")
    missing = [key for key in required if key not in row]
    if missing:
        raise Refusal(f"{where}: key(s) {', '.join(missing)} missing")


def read_register(text: str, family: Family | None = None, where: str | None = None) -> dict:
    """The register of 'family' (the pico one by default) as {released, revisions, rows}, or
    Refusal naming the rule broken."""
    family = family or PICO
    where = where or str(family.register)
    data = _toml(text, where)
    keys = ("family", "released_majors", "revision", "correction", family.rows)
    _keys(data, keys, keys[:2], where)
    if data["family"] != family.name:
        raise Refusal(f"{where}: family is {data['family']!r}, not {family.name!r}")
    released = data["released_majors"]
    if not isinstance(released, list) or not all(_count(m) for m in released) \
            or released != sorted(set(released)):
        raise Refusal(f"{where}: released_majors must be ascending majors, each once and 1 or more")
    if not isinstance(data.get("revision"), list) or not data["revision"]:
        raise Refusal(f"{where}: no [[revision]] row")
    revisions: list[dict] = []
    for at, row in enumerate(data["revision"], start=1):
        here = f"{where}: revision row {at}"
        _keys(row, REVISION_KEYS, REVISION_REQUIRED, here)
        if row["revision"] != at:
            raise Refusal(f"{here}: revision {row['revision']!r}; the revisions run from 1, one by one")
        before = revisions[-1]["major"] if revisions else 1
        if not _count(row["major"]) or row["major"] not in ((before, before + 1) if revisions else (1,)):
            raise Refusal(f"{here}: major {row['major']!r}; it is the row before's or one more, 1 at "
                          "the first")
        if "records" in row and (not _names(row["records"]) or not row["records"]):
            raise Refusal(f"{here}: records must be the names of the records it was filed from")
        if not _prose(row["summary"]):
            raise Refusal(f"{here}: summary must be prose a ''' string holds")
        revisions.append({"revision": at, "major": row["major"], "records": row.get("records"),
                          "summary": row["summary"].strip("\n") + "\n"})
    last = revisions[-1]["revision"]
    corrections = data.get("correction", [])
    if not isinstance(corrections, list):
        raise Refusal(f"{where}: correction must be [[correction]] rows")
    fixed: list[dict] = []
    for at, row in enumerate(corrections, start=1):
        here = f"{where}: correction row {at}"
        _keys(row, CORRECTION_KEYS, CORRECTION_REQUIRED, here)
        if not _count(row["revision"]) or row["revision"] > last:
            raise Refusal(f"{here}: revision {row['revision']!r} is no revision of the register")
        if "records" in row and (not _names(row["records"]) or not row["records"]):
            raise Refusal(f"{here}: records must be the names of the records it was filed from")
        for key in ("summary", "reason"):
            if not _prose(row[key]):
                raise Refusal(f"{here}: {key} must be prose a ''' string holds")
        if not _line(row["approved_by"]):
            raise Refusal(f"{here}: approved_by names who approved it, on one line")
        fixed.append({"revision": row["revision"], "records": row.get("records"),
                      "summary": row["summary"].strip("\n") + "\n", "reason": row["reason"].strip("\n") + "\n",
                      "approved_by": row["approved_by"].strip()})
    rows = data.get(family.rows, [])
    if not isinstance(rows, list):
        raise Refusal(f"{where}: {family.rows} must be [[{family.rows}]] rows")
    out: list[dict] = []
    for at, row in enumerate(rows, start=1):
        here = f"{where}: {family.rows} row {at}"
        if family.numbered:
            _keys(row, CAPABILITY_KEYS, CAPABILITY_KEYS[:2], here)
            if not _count(row["id"]) or (out and row["id"] <= out[-1]["id"]):
                raise Refusal(f"{here}: id {row['id']!r}; the ids ascend, each given once")
        else:
            _keys(row, SYMBOL_KEYS, SYMBOL_KEYS[:2], here)
        if not isinstance(row["name"], str) or not family.row_re.fullmatch(row["name"]) \
                or any(r["name"] == row["name"] for r in out):
            raise Refusal(f"{here}: name {row['name']!r}; each {family.rows} has one row, named by "
                          "its name in the catalog")
        for key in ("since", "retired"):
            if key in row and (not _count(row[key]) or row[key] > last):
                raise Refusal(f"{here}: {key} {row[key]!r} is no revision of the register")
        if "since" in row and "retired" in row and row["retired"] <= row["since"]:
            raise Refusal(f"{here}: retired at {row['retired']}, not after it was given at {row['since']}")
        if not family.numbered and out and row["since"] < out[-1]["since"]:
            raise Refusal(f"{here}: since {row['since']} after a row since {out[-1]['since']}; the rows "
                          "run in the order the revisions gave them")
        out.append({"id": row.get("id"), "name": row["name"], "since": row.get("since"),
                    "retired": row.get("retired")})
    if released and released[-1] > revisions[-1]["major"]:
        raise Refusal(f"{where}: released major {released[-1]} is past the major {revisions[-1]['major']}")
    return {"released": list(released), "revisions": revisions, "rows": out, "corrections": fixed}


def shown_summary(register: dict, revision: int) -> str:
    """What the register says of 'revision' to a reader (the release notes, the manual): the
    summary of its last correction, else its own."""
    for row in reversed(register.get("corrections", [])):
        if row["revision"] == revision:
            return row["summary"]
    return register["revisions"][revision - 1]["summary"]


def _ints(values: list[int]) -> str:
    return "[" + ", ".join(str(v) for v in values) + "]"


def render_register(register: dict, family: Family | None = None) -> str:
    """The register's text: the one form read_register reads back as register."""
    family = family or PICO
    out = [family.head, f'family = "{family.name}"\n', f"released_majors = {_ints(register['released'])}\n"]
    for row in register["revisions"]:
        out.append(f"\n[[revision]]\nrevision = {row['revision']}\nmajor = {row['major']}\n")
        if row["records"] is not None:
            out.append(f"records = {json.dumps(row['records'])}\n")
        out.append(f"summary = '''\n{row['summary']}'''\n")
    for row in register.get("corrections", []):
        out.append(f"\n[[correction]]\nrevision = {row['revision']}\n")
        if row["records"] is not None:
            out.append(f"records = {json.dumps(row['records'])}\n")
        out.append(f"summary = '''\n{row['summary']}'''\nreason = '''\n{row['reason']}'''\n"
                   f"approved_by = {json.dumps(row['approved_by'])}\n")
    for row in register["rows"]:
        out.append(f"\n[[{family.rows}]]\n")
        if family.numbered:
            out.append(f"id = {row['id']}\n")
        out.append(f"name = {json.dumps(row['name'])}\n")
        for key in ("since", "retired"):
            if row[key] is not None:
                out.append(f"{key} = {row[key]}\n")
    return "".join(out)


def catalog_pico(text: str, where: str = str(CATALOG)) -> list[str]:
    """The catalog ids of the capabilities the pico ABI carries, in catalog order."""
    rows = _toml(text, where).get("capability")
    if not isinstance(rows, list) or not rows:
        raise Refusal(f"{where}: no [[capability]] row")
    return [row["id"] for row in rows if ABI in row.get("abis", [])]


def catalog_capi_c(text: str, where: str = str(C_HEADER)) -> list[str]:
    """The wz-own doors wz_capi_c.h declares, by the prefix its include guard names, sorted."""
    try:
        prefix = capi_c_wz_door_header.prefix_of(text, where)
    except capi_c_wz_door_header.Fatal as err:
        raise Refusal(str(err)) from err
    doors = sorted(capi_c_wz_door_header.declared(text, prefix))
    if not doors:
        raise Refusal(f"{where}: declares no {prefix}* door, so the reader has stopped reading it")
    return doors


def read_record(text: str, name: str, trees: dict[str, dict]) -> dict:
    """The pending record 'name', or Refusal naming the rule broken; 'trees' holds each family's
    register and catalog by its name (_trees)."""
    where = (PENDING / f"{name}.toml").as_posix()
    if not NAME_RE.fullmatch(name):
        raise Refusal(f"{where}: a record is named by lowercase letters, digits and '-'")
    data = _toml(text, where)
    _keys(data, RECORD_KEYS, RECORD_KEYS[:2], where)
    family_name = data.get("family", DEFAULT_FAMILY)
    if family_name not in trees:
        raise Refusal(f"{where}: family {family_name!r}; it is one of {', '.join(sorted(trees))}")
    family, register, catalog = (trees[family_name][key] for key in ("family", "register", "catalog"))
    if not _prose(data["summary"]):
        raise Refusal(f"{where}: summary must be prose a ''' string holds")
    change = data["change"]
    if change not in CHANGES:
        raise Refusal(f"{where}: change {change!r}; it is one of {', '.join(CHANGES)}")
    if change in APPROVED or change == CORRECTION:
        if not _prose(data.get("reason")):
            raise Refusal(f"{where}: a {change} names its reason")
        if not _line(data.get("approved_by")):
            raise Refusal(f"{where}: a {change} names who approved it (approved_by), on one line")
    for key in ("reason", "approved_by"):
        if change == "addition" and key in data:
            raise Refusal(f"{where}: an addition has no {key}; it is a meaning's or a break's")
    lists = {}
    for key in ("adds", "retires"):
        lists[key] = data.get(key, [])
        if not _names(lists[key], family.row_re):
            raise Refusal(f"{where}: {key} must be names of the {family.name} catalog, each once")
    release = data.get("release", False)
    if not isinstance(release, bool):
        raise Refusal(f"{where}: release is true or false")
    corrects = data.get("corrects")
    if change == CORRECTION:
        if not _count(corrects) or corrects > register["revisions"][-1]["revision"]:
            raise Refusal(f"{where}: a correction names the filed revision it corrects (corrects), "
                          f"not {corrects!r}")
        if lists["adds"] or lists["retires"] or release:
            raise Refusal(f"{where}: a correction numbers nothing: no adds, retires or release")
    elif corrects is not None:
        raise Refusal(f"{where}: corrects is a correction's; a {change} makes a revision of its own")
    korean = data.get("korean")
    if korean is not None and not _prose(korean):
        raise Refusal(f"{where}: korean must be prose a ''' string holds")
    if korean is not None and change == CORRECTION:
        raise Refusal(f"{where}: a correction carries no korean: its Korean is the entry of the revision "
                      "it corrects in the catalog of the history's translation, in the same commit")
    held = {row["name"]: row for row in register["rows"]}
    # A record the register's last revision names is one a landing is filing: file_tree writes the
    # register, then has the baseline gate read the records against the headers, then deletes them.
    # What that revision gave or retired is this record's own work, not a clash with the register.
    last = register["revisions"][-1]
    filing = name in (last["records"] or [])
    for item in lists["adds"]:
        if item in held and filing and held[item]["since"] == last["revision"]:
            continue
        if item in held:
            given = f"numbered as id {held[item]['id']}" if family.numbered \
                else f"holds since revision {held[item]['since']}"
            raise Refusal(f"{where}: adds {item}, which the register {given}")
        if item not in catalog:
            raise Refusal(f"{where}: adds {item}, which the catalog does not hold as a {family.catalog_noun}")
    for item in lists["retires"]:
        if item not in held:
            raise Refusal(f"{where}: retires {item}, which the register never "
                          + ("numbered" if family.numbered else "held"))
        if held[item]["retired"] is not None and not (filing and held[item]["retired"] == last["revision"]):
            raise Refusal(f"{where}: retires {item}, which revision {held[item]['retired']} retired")
    major = last["major"]
    if release and major in register["released"] and not filing:
        raise Refusal(f"{where}: releases major {major}, which the register records as released")
    return {"name": name, "family": family_name, "summary": data["summary"].strip("\n") + "\n",
            "change": change, "reason": data.get("reason"), "approved_by": data.get("approved_by"),
            "adds": lists["adds"], "retires": lists["retires"], "release": release, "corrects": corrects,
            "korean": None if korean is None else korean.strip("\n") + "\n"}


def approval(record: dict) -> str:
    """What a record of a kind the coordinator approves states of it, a line of its own: its kind,
    who approved it and why; empty for an addition."""
    if record["change"] not in APPROVED:
        return ""
    return (f"{APPROVAL_OPENING[record['change']]}, approved by {record['approved_by'].strip()}: "
            f"{record['reason'].strip()}\n")


def pending_records(read, names: list[str], trees: dict[str, dict]) -> list[dict]:
    """The pending records 'names' (each a file of PENDING without its suffix, in name order),
    read with 'read', which answers a path's text or None."""
    records = []
    for name in sorted(names):
        text = read(PENDING / f"{name}.toml")
        if text is None:
            raise Refusal(f"{(PENDING / name).as_posix()}.toml: cannot be read")
        records.append(read_record(text, name, trees))
    for key in ("adds", "retires"):
        seen: dict[tuple[str, str], str] = {}
        for record in records:
            for item in record[key]:
                if (record["family"], item) in seen:
                    raise Refusal(f"{item}: {key} by two records, {seen[record['family'], item]} and "
                                  f"{record['name']}")
                seen[record["family"], item] = record["name"]
    return records


def assign(register: dict, records: list[dict], family: Family | None = None) -> dict:
    """The register of 'family' once a landing has numbered its records among 'records' on it: one
    revision for all of them."""
    family = family or PICO
    records = [record for record in records if record["family"] == family.name]
    if not records:
        return register
    corrections = [dict(row) for row in register.get("corrections", [])]
    corrections += [{"revision": record["corrects"], "records": [record["name"]], "summary": record["summary"],
                     "reason": record["reason"].strip("\n") + "\n", "approved_by": record["approved_by"].strip()}
                    for record in records if record["change"] == CORRECTION]
    records = [record for record in records if record["change"] != CORRECTION]
    revisions = [dict(row) for row in register["revisions"]]
    rows = [dict(row) for row in register["rows"]]
    released = list(register["released"])
    if not records:
        return {"released": released, "revisions": revisions, "rows": rows, "corrections": corrections}
    revision = revisions[-1]["revision"] + 1
    major = revisions[-1]["major"]
    if any(record["release"] for record in records) and major not in released:
        released.append(major)
    if any(record["change"] == "break" for record in records) and major in released:
        major += 1
    by_name = {row["name"]: row for row in rows}
    next_id = max((row["id"] for row in rows), default=0) + 1 if family.numbered else None
    for record in records:
        for name in record["adds"]:
            rows.append({"id": next_id, "name": name, "since": revision, "retired": None})
            if next_id is not None:
                next_id += 1
        for name in record["retires"]:
            by_name[name]["retired"] = revision
    revisions.append({"revision": revision, "major": major,
                      "records": [record["name"] for record in records],
                      "summary": "\n".join(record["summary"] + approval(record) for record in records)})
    return {"released": released, "revisions": revisions, "rows": rows, "corrections": corrections}


def cap_macro(name: str) -> str:
    return "ZEXT_CAP_" + name.upper().replace("-", "_")


def render_header(register: dict) -> str:
    last = register["revisions"][-1]
    live = [cap for cap in register["rows"] if cap["retired"] is None]
    retired = [cap for cap in register["rows"] if cap["retired"] is not None]
    lines = [
        "/*",
        " * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial",
        " * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael",
        " *",
        " * zext/revision.h -- the numbers of this library's ABI: its major, its",
        " * revision and the id of each capability, whose meaning zext/version.h",
        " * states.",
        " *",
        " * GENERATED from the register of the ABI; do not edit. The landing of",
        " * each change numbers it.",
        " *",
        " * Part of zext.h, whose opening comment states the rules every declaration",
        " * here follows; a program includes zext.h after zenoh-pico.h.",
        " */",
        "",
        "#ifndef INCLUDE_ZEXT_REVISION_H",
        "#define INCLUDE_ZEXT_REVISION_H",
        "",
        "/* The ABI major and the revision of this header, whose meaning",
        " * zext/version.h states (THE VERSION). */",
        f"#define ZEXT_ABI_MAJOR {last['major']}",
        f"#define ZEXT_ABI_REVISION {last['revision']}",
        "",
    ]
    if retired:
        lines.append("/* The retired capability ids, each with the revision that retired it:")
        lines += [f" *   {cap['id']}  {cap['name']}, revision {cap['retired']}" for cap in retired]
        lines[-1] += " */"
    else:
        lines.append("/* No capability id has been retired. */")
    lines += ["", "/* The id of each capability not retired, the one zext_capability_present",
              " * takes (zext/version.h). */"]
    lines += [f"#define {cap_macro(cap['name'])} ((zext_capability_t){cap['id']})" for cap in live]
    lines += ["", "#endif /* INCLUDE_ZEXT_REVISION_H */", ""]
    return "\n".join(lines)


def render_revision_rs(register: dict) -> str:
    last = register["revisions"][-1]
    return (rust_head(PICO_REGISTER)
            + "// Included by `revision.rs`, which says what each number means.\n"
            + "\n"
            + "/// The ABI major: what a program compiled against `ZEXT_ABI_MAJOR` runs on.\n"
            + f"pub const WZ_CAPI_PICO_ABI_MAJOR: u32 = {last['major']};\n"
            + "\n"
            + "/// The ABI majors a release has shipped, ascending.\n"
            + f"pub const WZ_CAPI_PICO_RELEASED_MAJORS: &[u32] = &{_ints(register['released'])};\n"
            + "\n"
            + "/// The revision the stamp carries, `ZEXT_ABI_REVISION`.\n"
            + f"pub const WZ_CAPI_PICO_ABI_REVISION: u32 = {last['revision']};\n")


def render_capabilities_rs(register: dict) -> str:
    live = [cap for cap in register["rows"] if cap["retired"] is None]
    retired = [cap for cap in register["rows"] if cap["retired"] is not None]
    # Both lists are macro calls in braces, which rustfmt leaves as written, so the text is the same
    # whatever the number of rows.
    return (rust_head(PICO_REGISTER)
            + "// Included by `capability.rs`: every id given and not retired, and the retired ones.\n"
            + "\n"
            + "capabilities! {\n"
            + "".join(f'    {cap["id"]} "{cap["name"]}"\n' for cap in live)
            + "}\n"
            + "\n"
            + ("retired_capabilities! {\n"
               + "".join(f'    {cap["id"]} "{cap["name"]}"\n' for cap in retired)
               + "}\n" if retired else "retired_capabilities! {}\n"))


def render_c_header(register: dict) -> str:
    last = register["revisions"][-1]
    return "\n".join([
        "/*",
        " * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial",
        " * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael",
        " *",
        " * wz_capi_c_revision.h -- the revision of this library's wz-own door set,",
        " * whose meaning wz_capi_c.h states.",
        " *",
        " * GENERATED from the register of the ABI; do not edit. The landing of",
        " * each change numbers it.",
        " *",
        " * Part of wz_capi_c.h, which includes it; a program includes wz_capi_c.h.",
        " */",
        "",
        "#ifndef WZ_CAPI_C_REVISION_H",
        "#define WZ_CAPI_C_REVISION_H",
        "",
        f"#define WZ_CAPI_C_ABI_REVISION {last['revision']}",
        "",
        "#endif /* WZ_CAPI_C_REVISION_H */",
        "",
    ])


def render_c_revision_rs(register: dict) -> str:
    last = register["revisions"][-1]
    return (rust_head(C_REGISTER)
            + "// Included by `abi.rs`, which says what the number is about.\n"
            + "\n"
            + "/// The revision `wz_capi_c_abi_version` reports and `wz_capi_c.h` states as\n"
            + "/// `WZ_CAPI_C_ABI_REVISION`; what each revision changed is its row of the register.\n"
            + f"pub const WZ_CAPI_C_ABI_REVISION: i32 = {last['revision']};\n")


PICO_REGISTER = Path("docs/abi/capi-pico/register.toml")
C_REGISTER = Path("docs/abi/capi-c/register.toml")
PICO = Family(
    name="capi-pico", register=PICO_REGISTER, rows="capability", head=PICO_HEAD, catalog=CATALOG,
    read_catalog=catalog_pico, catalog_noun="pico capability", row_re=NAME_RE,
    render=lambda register: {REVISION_H: render_header(register),
                             REVISION_RS: render_revision_rs(register),
                             CAPABILITIES_RS: render_capabilities_rs(register)},
    token_dirs=(Path("crates/wz-capi-core/include"), Path("crates/wz-capi-pico/src")),
    baselines=BASELINES)
CAPI_C = Family(
    name="capi-c", register=C_REGISTER, rows="symbol", head=C_HEAD, catalog=C_HEADER,
    read_catalog=catalog_capi_c, catalog_noun="door wz_capi_c.h declares", row_re=C_DOOR_RE,
    render=lambda register: {C_REVISION_H: render_c_header(register),
                             C_REVISION_RS: render_c_revision_rs(register)},
    token_dirs=(Path("crates/wz-capi-c/include"), Path("crates/wz-capi-c/src")),
    baselines=None)
FAMILIES = (PICO, CAPI_C)
BY_NAME = {family.name: family for family in FAMILIES}


def generated(register: dict, family: Family | None = None) -> dict[Path, str]:
    """Each generated file of 'family' (the pico one by default), from 'register'."""
    return (family or PICO).render(register)


# The tree a check reads, as three functions: the text of a path (None when there is none), the
# names of the pending records and the files of a family that hold the token. The checkout's are
# below; the index's and a commit's are read with git (`read_git`), by --check alone.

def read_fs(root: Path):
    def read_file(path: Path) -> str | None:
        try:
            return (root / path).read_text(encoding="utf-8")
        except (FileNotFoundError, IsADirectoryError, NotADirectoryError):
            return None
    return read_file


def pending_fs(root: Path) -> list[str]:
    directory = root / PENDING
    return sorted(path.stem for path in directory.glob("*.toml")) if directory.is_dir() else []


def tokens_fs(root: Path, family: Family | None = None) -> list[str]:
    """The files of the token directories of 'family' under 'root' that hold the token."""
    found = []
    for directory in (family or PICO).token_dirs:
        for path in sorted((root / directory).rglob("*")):
            if path.is_file() and path.suffix in TOKEN_SUFFIXES \
                    and TOKEN in path.read_text(encoding="utf-8", errors="replace"):
                found.append(path.relative_to(root).as_posix())
    return found


def growth_findings(base: dict, now: dict, family: Family | None = None) -> list[str]:
    """How the register 'now' grew from the merge base's 'base' other than by appending."""
    family = family or PICO
    out = []
    old = base["revisions"]
    for row in old:
        at = row["revision"]
        if at > len(now["revisions"]) or now["revisions"][at - 1] != row:
            out.append(f"revision {at} is not the merge base's: a filed revision never changes")
    first_new = len(old) + 1

    def key(row: dict) -> object:
        return row["id"] if family.numbered else row["name"]

    def label(row: dict) -> str:
        return f"id {row['id']} ({row['name']})" if family.numbered else row["name"]

    kept = "an id stays given" if family.numbered else "a row stays in the register"
    old_rows = {key(row): row for row in base["rows"]}
    new_rows = {key(row): row for row in now["rows"]}
    for k, row in old_rows.items():
        have = new_rows.get(k)
        if have is None:
            out.append(f"{label(row)} is gone: {kept}")
        elif dict(have, retired=row["retired"]) != row:
            out.append(f"{label(row)} changed: a given {'id' if family.numbered else 'row'} keeps its row")
        elif have["retired"] != row["retired"] and (row["retired"] is not None
                                                    or have["retired"] < first_new):
            out.append(f"{label(row)} took a retired mark of no new revision")
    if family.numbered:
        next_id = max(old_rows, default=0) + 1
        for cap_id in sorted(set(new_rows) - set(old_rows)):
            if cap_id != next_id:
                out.append(f"{label(new_rows[cap_id])} is not the next free id, {next_id}")
            next_id = cap_id + 1
    elif [key(row) for row in now["rows"][:len(base["rows"])]] != [key(row) for row in base["rows"]]:
        out.append("the merge base's rows are not the first rows: a new row is appended")
    for k in [key(row) for row in now["rows"] if key(row) not in old_rows]:
        row = new_rows[k]
        if row["since"] is None or row["since"] < first_new:
            out.append(f"{label(row)} names no new revision as its since")
    if now["released"][:len(base["released"])] != base["released"]:
        out.append("the released majors do not start with the merge base's: a release stays recorded")
    old_fixes = base.get("corrections", [])
    if now.get("corrections", [])[:len(old_fixes)] != old_fixes:
        out.append("the merge base's corrections are not the first ones: a filed correction never "
                   "changes, and a new one is appended")
    return out


def shipped_judge() -> tuple[tuple[str, ...], Callable[[str], list[str]]]:
    """The families a package ships the revision history of and the judge of a text it ships, both
    the package script's (`SHIPPED_ABI_FAMILIES`, `shipped_core_names`): one list and one rule
    for the package and this check. Imported here alone, as only --check reads them."""
    import pico_windows_package

    return pico_windows_package.SHIPPED_ABI_FAMILIES, pico_windows_package.shipped_core_names


def core_name_findings(register: dict, family: Family, judge: Callable[[str], list[str]]) -> list[str]:
    """The revisions of 'register' whose words to a reader (`shown_summary`) hold a name of the
    core by 'judge': the register of a family a package ships, its pending records numbered."""
    out = []
    for row in register["revisions"]:
        names = judge(shown_summary(register, row["revision"]))
        if names:
            out.append(f"{family.register}: revision {row['revision']} says {', '.join(map(repr, names))} to "
                       "a reader, a name of the core no package ships: a pending record of change = "
                       '"correction" corrects a filed one, and a pending one is written without it')
    return out


def korean_core_name_findings(catalog_text: str | None, where: str, records: list[dict],
                              judge: Callable[[str], list[str]]) -> list[str]:
    """The Korean of the revision history that holds a name of the core by 'judge', as the English
    of a family a package ships is held (core_name_findings): each revision's entry of the catalog
    of that history, 'catalog_text' at 'where', and the korean of each pending record in 'records',
    which the filing writes as its revision's entry. A catalog that does not read is
    translation_findings' to report."""
    out = []
    try:
        entries = _toml(catalog_text, where).get("entry", []) if catalog_text is not None else []
    except Refusal:
        entries = []
    for entry in entries if isinstance(entries, list) else []:
        if not isinstance(entry, dict) or not str(entry.get("id", "")).startswith("revision-"):
            continue
        names = judge(str(entry.get("text", "")))
        if names:
            out.append(f"{where}: {entry['id']} says {', '.join(map(repr, names))} to a reader in Korean, a "
                       "name of the core no package ships: the entry is written again without it, with a "
                       'record of change = "correction" in the same commit where the English says it too')
    for record in records:
        names = judge(record["korean"]) if record["korean"] is not None else []
        if names:
            out.append(f"{(PENDING / (record['name'] + '.toml')).as_posix()}: its korean says "
                       f"{', '.join(map(repr, names))} to a reader, a name of the core no package ships: "
                       "a pending one is written without it")
    return out


def translation_judge() -> tuple[Path, Path, Callable[[str], str]]:
    """The register whose revision history the package's manual translates, the catalog of that
    history's Korean, and the key an entry of it names the English it translates by, all the
    manual script's (`capi_manual.REGISTER`, `MANUAL`, `short_hash`): one rule for the manual
    and this check. Imported here alone, as only --check reads them."""
    import capi_manual

    return (capi_manual.REGISTER, capi_manual.MANUAL / "ko" / "reference" / "revisions.toml",
            capi_manual.short_hash)


def translation_findings(register: dict, catalog_text: str | None, where: str,
                         key: Callable[[str], str]) -> list[str]:
    """The revisions of 'register' whose words to a reader (`shown_summary`) the catalog of their
    translation, 'catalog_text' at 'where', does not translate as they are now: the entry
    `revision-<n>` of each names those words by 'key' in its `source`, as the manual reads it."""
    if catalog_text is None:
        return [f"{where}: no catalog of the revision history's translation"]
    try:
        entries = _toml(catalog_text, where).get("entry", [])
    except Refusal as err:
        return [str(err)]
    sources = {entry.get("id"): entry.get("source") for entry in entries if isinstance(entry, dict)} \
        if isinstance(entries, list) else {}
    out = []
    for row in register["revisions"]:
        uid = f"revision-{row['revision']}"
        words = shown_summary(register, row["revision"]).strip("\n")
        if not words.strip():
            continue
        if uid not in sources:
            out.append(f"{where}: {uid} has no translation of what the revision says")
        elif sources[uid] != key(words):
            out.append(f"{where}: {uid} translates the English of {sources[uid]}; the English is now "
                       f"{key(words)}: a correction lands with its translation, in one commit")
    return out


def korean_findings(records: list[dict], translated: bool) -> list[str]:
    """The pending records of one family whose Korean is missing or out of place (check 9): each that
    makes a revision of the family whose history the manual translates ('translated') carries it, as
    the filing writes the revision's entry from it; a record of any other family carries none."""
    out = []
    for record in records:
        where = (PENDING / f"{record['name']}.toml").as_posix()
        if translated and record["change"] != CORRECTION and record["korean"] is None:
            out.append(f"{where}: carries no korean, the Korean of what its revision says, which the "
                       "filing writes as the revision's entry of the history's translation")
        elif not translated and record["korean"] is not None:
            out.append(f"{where}: korean is the Korean of a revision a manual translates, and no manual "
                       f"translates {record['family']}'s")
    return out


def translation_entry(row: dict, records: list[dict], key: Callable[[str], str]) -> str:
    """The entry of the history's Korean catalog that the filing of 'row' from 'records' appends: its
    id, the key of the English it was filed with, and the records' Korean joined as assign joins
    their summaries; Refusal when a record that makes it carries none, as the revision would then be
    filed with no translation of what it says."""
    makers = [record for record in records if record["change"] != CORRECTION]
    missing = [record["name"] for record in makers if record["korean"] is None]
    if missing:
        raise Refusal(f"{', '.join(missing)}: carries no korean, so revision {row['revision']} would be "
                      "filed with no translation of what it says")
    source = json.dumps(key(row["summary"].strip("\n")), ensure_ascii=False)
    text = "\n".join(record["korean"] for record in makers)
    return f"[[entry]]\nid = \"revision-{row['revision']}\"\nsource = {source}\ntext = '''\n{text}'''\n"


def _trees(read, families: tuple[Family, ...] = FAMILIES) -> dict[str, dict]:
    """Each family's register text, register and catalog by its name, read with 'read'."""
    trees = {}
    for family in families:
        text = read(family.register)
        if text is None:
            raise Refusal(f"{family.register}: no register")
        catalog_text = read(family.catalog)
        if catalog_text is None:
            raise Refusal(f"{family.catalog}: no catalog")
        trees[family.name] = {"family": family, "text": text, "register": read_register(text, family),
                              "catalog": family.read_catalog(catalog_text, str(family.catalog))}
    return trees


def corrected_register(root: Path, family: Family | None = None) -> dict:
    """The register of 'family' (the pico one by default) in the checkout at 'root' with its pending
    corrections filed: what a reader of it is told on this tree (a manual built from it). The other
    pending records number nothing here; they are the landing's to number."""
    family = family or PICO
    read = read_fs(root)
    text = read(family.register)
    if text is None:
        raise Refusal(f"{family.register}: no register")
    register = read_register(text, family)
    trees = {family.name: {"family": family, "register": register, "catalog": []}}
    fixes = []
    for name in pending_fs(root):
        body = read(PENDING / f"{name}.toml") or ""
        data = _toml(body, (PENDING / f"{name}.toml").as_posix())
        if data.get("change") == CORRECTION and data.get("family", DEFAULT_FAMILY) == family.name:
            fixes.append(read_record(body, name, trees))
    return assign(register, fixes, family)


def check(read, names: list[str], tokens: dict[str, list[str]], bases: dict[str, str | None],
          families: tuple[Family, ...] = FAMILIES,
          shipped: tuple[tuple[str, ...], Callable[[str], list[str]]] | None = None,
          translated: tuple[Path, Path, Callable[[str], str]] | None = None) -> list[str]:
    """The findings of a tree (section Check), read with 'read', whose pending records are 'names';
    'tokens' are the files of each family that hold the token and 'bases' the merge base's register
    of each family, by its name; 'shipped' the families a package ships and the judge of its texts
    (`shipped_judge` when None); 'translated' the register a manual translates, its catalog and
    key (`translation_judge` when None)."""
    shipped_families, judge = shipped if shipped is not None else shipped_judge()
    translated_register, translation, key = translated if translated is not None else translation_judge()
    try:
        trees = _trees(read, families)
        records = pending_records(read, names, trees)
    except Refusal as err:
        return [str(err)]
    findings = []
    for family in families:
        text, register, catalog = (trees[family.name][key] for key in ("text", "register", "catalog"))
        mine = [record for record in records if record["family"] == family.name]
        if text != render_register(register, family):
            findings.append(f"{family.register}: not in the form render_register writes")
        now = generated(register, family)
        preview = generated(assign(register, mine, family), family)
        have = {path: read(path) for path in now}
        if have != now and have != preview:
            want = preview if mine else now
            stale = [path.as_posix() for path in now if have[path] != want[path]]
            findings.append(f"{', '.join(stale)}: not what `abi_register.py generate` writes from the "
                            "register" + (" and the pending records" if mine else ""))
        retiring = {item for record in mine for item in record["retires"]}
        want_rows = {row["name"] for row in register["rows"] if row["retired"] is None} - retiring
        want_rows |= {item for record in mine for item in record["adds"]}
        held = "numbered by the register" if family.numbered else "held by the register"
        unheld = "no id numbers" if family.numbered else "no row of the register holds"
        for item in sorted(want_rows - set(catalog)):
            findings.append(f"{item}: {held} or added by a record, and no {family.catalog_noun}")
        for item in sorted(set(catalog) - want_rows):
            findings.append(f"{item}: a {family.catalog_noun} that {unheld} and no pending record adds")
        if not [record for record in mine if record["change"] != CORRECTION]:
            findings += [f"{path}: holds {TOKEN} and no pending record of {family.name} numbers it"
                         for path in tokens.get(family.name, [])]
        if family.name in shipped_families:
            findings += core_name_findings(assign(register, mine, family), family, judge)
            if family.register == translated_register:
                findings += korean_core_name_findings(read(translation), translation.as_posix(), mine, judge)
        findings += korean_findings(mine, family.register == translated_register)
        if family.register == translated_register:
            fixes = [record for record in mine if record["change"] == CORRECTION]
            findings += translation_findings(assign(register, fixes, family), read(translation),
                                             translation.as_posix(), key)
        base_text = bases.get(family.name)
        if base_text is not None:
            try:
                findings += growth_findings(read_register(base_text, family, "the merge base's register"),
                                            register, family)
            except Refusal as err:
                findings.append(str(err))
    return findings


def generate(root: Path, families: tuple[Family, ...] = FAMILIES) -> list[str]:
    """Write the generated files from the registers and the pending records; the ones written."""
    read = read_fs(root)
    trees = _trees(read, families)
    records = pending_records(read, pending_fs(root), trees)
    written = []
    for family in families:
        for path, text in generated(assign(trees[family.name]["register"], records, family), family).items():
            if read(path) != text:
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text, encoding="utf-8")
                written.append(path.as_posix())
    return written


def records_fs(root: Path, family: str = DEFAULT_FAMILY,
               families: tuple[Family, ...] = FAMILIES) -> list[dict]:
    """The pending records of 'family' in the checkout at 'root', every record held to the rules of
    a record: what capi_abi_baseline_gate.py holds to the pico headers."""
    read = read_fs(root)
    return [record for record in pending_records(read, pending_fs(root), _trees(read, families))
            if record["family"] == family]


def stated_register(root: Path, family: str) -> dict:
    """The register of 'family' as the generated files of the checkout at 'root' state it: with the
    family's pending records numbered when `generate` has numbered them (a verification tree,
    section 6.1 of the design), else as filed. What a gate of the built library pins."""
    read = read_fs(root)
    trees = _trees(read)
    chosen = BY_NAME[family]
    register = trees[family]["register"]
    preview = assign(register, pending_records(read, pending_fs(root), trees), chosen)
    if preview is not register and all(read(path) == text for path, text in generated(preview, chosen).items()):
        return preview
    return register


def file_tree(root: Path, write_baselines, families: tuple[Family, ...] = FAMILIES,
              translated: tuple[Path, Path, Callable[[str], str]] | None = None) -> list[tuple[str, dict]]:
    """File the pending records of the checkout at 'root', as a landing does (section Filing): the
    family and revision row of each family it filed, none when there is no pending record and
    nothing is written. 'write_baselines(root, reason)' writes the pico baselines from the headers
    as they now stand and raises Refusal when it cannot; 'translated' is the register a manual
    translates, its catalog and key (`translation_judge` when None). On any refusal every file is
    put back as it was."""
    translated_register, translation, key = translated if translated is not None else translation_judge()
    read = read_fs(root)
    trees = _trees(read, families)
    records = pending_records(read, pending_fs(root), trees)
    if not records:
        return []
    writes: dict[Path, str] = {}
    filed_rows: list[tuple[str, dict]] = []
    baselines: list[tuple[Path, str | None]] = []
    for family in families:
        mine = [record for record in records if record["family"] == family.name]
        if not mine:
            continue
        filed = assign(trees[family.name]["register"], mine, family)
        writes[family.register] = render_register(filed, family)
        fixes = [(family.name, row) for row in filed["corrections"]
                 if row["records"] and set(row["records"]) <= {record["name"] for record in mine}]
        if all(record["change"] == CORRECTION for record in mine):
            filed_rows += fixes
            continue
        row = filed["revisions"][-1]
        writes.update(generated(filed, family))
        if family.register == translated_register:
            catalog_text = read(translation)
            if catalog_text is None:
                raise Refusal(f"{translation.as_posix()}: no catalog of the revision history's translation")
            if re.search(rf'^id = "revision-{row["revision"]}"$', catalog_text, re.M):
                raise Refusal(f"{translation.as_posix()}: revision-{row['revision']} is translated before "
                              "the landing filed it")
            writes[translation] = catalog_text.rstrip("\n") + "\n\n" + translation_entry(row, mine, key)
        for name in tokens_fs(root, family):
            text = read(Path(name))
            if text is not None:
                writes[Path(name)] = text.replace(TOKEN, str(row["revision"]))
        filed_rows.append((family.name, row))
        filed_rows += fixes
        if family.baselines is not None:
            breaks = [f"{record['name']}: {approval(record).strip()}" for record in mine
                      if record["change"] == "break"]
            baselines.append((family.baselines, "; ".join(breaks) or None))
    gone = [PENDING / f"{record['name']}.toml" for record in records]
    in_baselines = {path.relative_to(root) for directory, _ in baselines
                    for path in (root / directory).glob("*") if path.is_file()}
    held = sorted(set(writes) | set(gone) | in_baselines)
    before = {path: (root / path).read_bytes() if (root / path).is_file() else None for path in held}
    try:
        for path, text in writes.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text, encoding="utf-8")
        for _, reason in baselines:
            write_baselines(root, reason)
        for path in gone:
            (root / path).unlink()
    except BaseException:
        for directory, _ in baselines:
            for path in sorted((root / directory).glob("*")):
                if path.is_file() and path.relative_to(root) not in before:
                    path.unlink()
        for path, data in before.items():
            if data is None:
                (root / path).unlink(missing_ok=True)
            else:
                (root / path).write_bytes(data)
        raise
    return filed_rows


def write_baselines_with_the_gate(root: Path, reason: str | None) -> None:
    """The baselines written by `capi_abi_baseline_gate.py --write`, judged against the ones the
    tree holds; a refusal of the gate, or a compiler it lacks, is a Refusal."""
    command = [sys.executable, "-I", "-B", str(root / "scripts/lib/capi_abi_baseline_gate.py"), "--write"]
    if reason:
        command += ["--reason", reason]
    done = subprocess.run(command, cwd=root)
    if done.returncode != 0:
        raise Refusal(f"capi_abi_baseline_gate.py --write exited {done.returncode}: the baselines "
                      "are not written, so nothing is filed")


def merge_base_register(family: Family, head: str = "HEAD") -> tuple[str | None, str]:
    """The register of 'family' at the merge base of 'head' with origin/main, and what was
    compared."""
    done = subprocess.run(["git", "merge-base", head, "origin/main"], cwd=ROOT,
                          capture_output=True, text=True)
    if done.returncode != 0:
        return None, "no merge base with origin/main: the register's growth is not judged"
    base = done.stdout.strip()
    shown = subprocess.run(["git", "show", f"{base}:{family.register.as_posix()}"], cwd=ROOT,
                           capture_output=True, text=True, encoding="utf-8")
    if shown.returncode != 0:
        return None, f"the merge base {base[:10]} holds no register: nothing it grew from"
    return shown.stdout, f"the register grew from the merge base {base[:10]}"


def read_git(spec: str):
    """The reader of the index (spec ':') or of a commit ('<rev>:'), by `git show`."""
    def read_blob(path: Path) -> str | None:
        done = subprocess.run(["git", "show", f"{spec}{path.as_posix()}"], cwd=ROOT,
                              capture_output=True, text=True, encoding="utf-8")
        return done.stdout if done.returncode == 0 else None
    return read_blob


def pending_git(spec: str) -> list[str]:
    if spec == ":":
        command = ["git", "ls-files", "--", PENDING.as_posix()]
    else:
        command = ["git", "ls-tree", "-r", "--name-only", spec[:-1], "--", PENDING.as_posix()]
    done = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    if done.returncode != 0:
        raise Refusal(f"{' '.join(command)} exited {done.returncode}")
    paths = [Path(line) for line in done.stdout.splitlines() if line]
    return sorted(path.stem for path in paths if path.parent == PENDING and path.suffix == ".toml")


def tokens_git(spec: str, family: Family | None = None) -> list[str]:
    index, rev = (["--cached"], []) if spec == ":" else ([], [spec[:-1]])
    done = subprocess.run(["git", "grep", "-l", *index, "-F", "-e", TOKEN, *rev, "--",
                           *(d.as_posix() for d in (family or PICO).token_dirs)],
                          cwd=ROOT, capture_output=True, text=True)
    if done.returncode not in (0, 1):
        raise Refusal(f"git grep for {TOKEN} exited {done.returncode}")
    found = [line.split(":", 1)[1] if spec != ":" else line for line in done.stdout.splitlines() if line]
    return sorted(path for path in found if Path(path).suffix in TOKEN_SUFFIXES)


def landed_findings(names: list[str]) -> list[str]:
    """Check 7 of a commit to land on main, whose pending records are 'names'."""
    return [f"{(PENDING / name).as_posix()}.toml: a pending record on main; the landing files it "
            "(scripts/abi-file.sh) and deletes it" for name in names]


# ---------------------------------------------------------------------------------------------
# Selftest

CATALOG_FIXTURE = "".join(
    f'[[capability]]\nid = "{name}"\nabis = {json.dumps(abis)}\n\n'
    for name, abis in (("alpha", ["core", "pico"]), ("beta", ["pico"]), ("core-only", ["core"]),
                       ("delta", ["pico"]), ("epsilon", ["pico", "c"])))


# What the arms that judge something else than the translation of the history give the check: a
# register no fixture's is, so no catalog of a translation is read.
UNTRANSLATED = (Path("no-manual/register.toml"), Path("no-manual/revisions.toml"), str)


def fixture_register() -> dict:
    return {"released": [],
            "revisions": [{"revision": 1, "major": 1, "records": None, "summary": "First.\n"},
                          {"revision": 2, "major": 1, "records": None, "summary": "Second.\n"}],
            "rows": [{"id": 1, "name": "alpha", "since": None, "retired": None},
                             {"id": 2, "name": "beta", "since": None, "retired": None},
                             {"id": 3, "name": "gamma", "since": 1, "retired": 2}],
            "corrections": []}


def record_text(change: str = "addition", **keys: object) -> str:
    out = f"summary = '''\nWhat it does.\n'''\nchange = \"{change}\"\n"
    for key, value in keys.items():
        out += f"{key} = {json.dumps(value)}\n"
    return out


def selftest() -> int:
    failed = 0
    total = 0

    def arm(name: str, ok: bool, detail: object = "") -> None:
        nonlocal failed, total
        total += 1
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}" + ("" if ok else f": {detail}"))

    def refused(text_or_call, needle: str) -> tuple[bool, str]:
        try:
            text_or_call()
        except Refusal as err:
            return needle in str(err), str(err)
        return False, "not refused"

    base = fixture_register()
    text = render_register(base)
    arm("the register reads back as it is written", read_register(text) == base, text)
    arm("a written register is written again byte for byte", render_register(read_register(text)) == text)
    head = PICO_HEAD + 'family = "capi-pico"\nreleased_majors = []\n'
    row1 = "\n[[revision]]\nrevision = 1\nmajor = 1\nsummary = '''\nFirst.\n'''\n"
    register_refusals = [
        ("an unknown key", head + "next_id = 4\n" + row1, "unknown key(s) next_id"),
        ("another family", head.replace("capi-pico", "capi-c") + row1, "not 'capi-pico'"),
        ("no revision row", head, "no [[revision]] row"),
        ("a revision out of order", head + row1.replace("revision = 1", "revision = 2"), "one by one"),
        ("a first major other than 1", head + row1.replace("major = 1", "major = 2"), "1 at the first"),
        ("a major that moves by two", head + row1 + row1.replace("1\nmajor = 1", "2\nmajor = 3"),
         "or one more"),
        ("a major that moves back", text.replace("revision = 2\nmajor = 1", "revision = 2\nmajor = 0"),
         "or one more"),
        ("an id given twice", text.replace("id = 2\n", "id = 1\n"), "each given once"),
        ("a name given twice", text.replace('name = "beta"', 'name = "alpha"'), "one row"),
        ("a retired mark past the last revision", text.replace("retired = 2", "retired = 3"),
         "no revision of the register"),
        ("a retired mark not after since", text.replace("since = 1", "since = 2"), "not after"),
        ("a released major past the major", text.replace("released_majors = []", "released_majors = [2]"),
         "past the major"),
        ("unsorted released majors", text.replace("released_majors = []", "released_majors = [1, 1]"),
         "ascending"),
    ]
    for name, bad, needle in register_refusals:
        ok, detail = refused(lambda bad=bad: read_register(bad), needle)
        arm(f"register: {name} is refused", ok, detail)

    catalog = catalog_pico(CATALOG_FIXTURE)

    def pico_trees(register: dict) -> dict[str, dict]:
        return {PICO.name: {"family": PICO, "register": register, "catalog": catalog}}

    arm("the catalog's pico capabilities are read in order", catalog == ["alpha", "beta", "delta", "epsilon"],
        catalog)
    record_refusals = [
        ("an unknown key", "r", record_text(round=4), "unknown key(s) round"),
        ("no summary", "r", 'change = "addition"\n', "summary missing"),
        ("no change", "r", "summary = '''\nx\n'''\n", "change missing"),
        ("a change of no kind", "r", record_text("rename"), "one of addition, meaning, break"),
        ("a break with no reason", "r", record_text("break"), "a break names its reason"),
        ("a break with no approval", "r", record_text("break", reason="why"), "names who approved it"),
        ("a meaning with no reason", "r", record_text("meaning", approved_by="the coordinator"), "a meaning names its reason"),
        ("a meaning with no approval", "r", record_text("meaning", reason="why"), "names who approved it"),
        ("an approval on two lines", "r", record_text("meaning", reason="why", approved_by="a\nb"),
         "on one line"),
        ("an addition with a reason", "r", record_text(reason="why"), "has no reason"),
        ("an addition with an approval", "r", record_text(approved_by="the coordinator"), "has no approved_by"),
        ("an id the catalog lacks", "r", record_text(adds=["zeta"]), "does not hold"),
        ("an id of the core alone", "r", record_text(adds=["core-only"]), "does not hold"),
        ("an id the register numbered", "r", record_text(adds=["alpha"]), "numbered as id 1"),
        ("an id added twice", "r", record_text(adds=["delta", "delta"]), "each once"),
        ("a retire of an id never numbered", "r", record_text(retires=["delta"]), "never numbered"),
        ("a retire of a retired id", "r", record_text(retires=["gamma"]), "revision 2 retired"),
        ("a release that is not true or false", "r", record_text(release="yes"), "true or false"),
        ("a name of capitals", "Big", record_text(), "lowercase"),
    ]
    for name, stem, bad, needle in record_refusals:
        ok, detail = refused(lambda stem=stem, bad=bad: read_record(bad, stem, pico_trees(base)), needle)
        arm(f"record: {name} is refused", ok, detail)
    released = dict(base, released=[1])
    ok, detail = refused(lambda: read_record(record_text(release=True), "r", pico_trees(released)),
                         "records as released")
    arm("record: a release of a released major is refused", ok, detail)

    def record(name: str, change: str = "addition", **keys: object) -> dict:
        return read_record(record_text(change, **keys), name, pico_trees(base))

    arm("assign: no record changes nothing", assign(base, []) == base)
    one = assign(base, [record("one", adds=["delta"])])
    arm("assign: one record is the next revision, its id the next after the retired one",
        one["revisions"][-1]["revision"] == 3 and one["revisions"][-1]["records"] == ["one"]
        and one["rows"][-1] == {"id": 4, "name": "delta", "since": 3, "retired": None}, one)
    two = assign(base, [record("a-one", adds=["delta"]), record("b-two", adds=["epsilon"])])
    arm("assign: two records are one revision, ids in record-name order",
        [r["revision"] for r in two["revisions"]] == [1, 2, 3]
        and [(c["id"], c["name"]) for c in two["rows"][3:]] == [(4, "delta"), (5, "epsilon")]
        and two["revisions"][-1]["summary"] == "What it does.\n\nWhat it does.\n", two)
    retire = assign(base, [record("r", retires=["beta"])])
    arm("assign: a retire marks the row with the new revision and keeps its id",
        retire["rows"][1] == {"id": 2, "name": "beta", "since": None, "retired": 3}, retire)
    unreleased = assign(base, [record("a", "break", reason="why", approved_by="the coordinator"),
                               record("b", "break", reason="why", approved_by="the coordinator")])
    arm("assign: breaks of an unreleased major leave the major", unreleased["revisions"][-1]["major"] == 1)
    moved = assign(released, [read_record(record_text("break", reason="why", approved_by="the coordinator"), "a",
                                          pico_trees(released))])
    arm("assign: a break of a released major moves it by one", moved["revisions"][-1]["major"] == 2)
    meant = assign(released, [read_record(record_text("meaning", reason="Sends in place.", approved_by="the coordinator"),
                                          "m", pico_trees(released))])
    arm("assign: a meaning of a released major moves the revision and leaves the major",
        meant["revisions"][-1]["revision"] == 3 and meant["revisions"][-1]["major"] == 1, meant)
    arm("assign: the row keeps the kind, the approval and the reason of a meaning",
        meant["revisions"][-1]["summary"]
        == "What it does.\nA change of meaning, approved by the coordinator: Sends in place.\n",
        meant["revisions"][-1]["summary"])
    mixed = assign(base, [record("a", adds=["delta"]), record("b", "break", reason="why", approved_by="the coordinator")])
    arm("assign: an addition's summary carries no approval line",
        mixed["revisions"][-1]["summary"]
        == "What it does.\n\nWhat it does.\nA break, approved by the coordinator: why\n",
        mixed["revisions"][-1]["summary"])
    arm("approval: each kind the coordinator approves opens its line with words of its own, and a "
        "break's line is a sentence, not the kind set into a frame",
        set(APPROVAL_OPENING) == set(APPROVED)
        and approval({"change": "break", "approved_by": "the owner", "reason": "why"})
        == "A break, approved by the owner: why\n"
        and approval({"change": "meaning", "approved_by": "the owner", "reason": "why"})
        == "A change of meaning, approved by the owner: why\n"
        and approval({"change": "addition", "approved_by": None, "reason": None}) == "")
    shipped = assign(base, [record("a", release=True)])
    arm("assign: a release records the major", shipped["released"] == [1]
        and shipped["revisions"][-1]["major"] == 1)
    a_first = assign(assign(base, [record("lane-a", adds=["delta"])]),
                     [read_record(record_text(adds=["epsilon"]), "lane-b",
                                  pico_trees(assign(base, [record("lane-a", adds=["delta"])])))])
    b_first = assign(assign(base, [record("lane-b", adds=["epsilon"])]),
                     [read_record(record_text(adds=["delta"]), "lane-a",
                                  pico_trees(assign(base, [record("lane-b", adds=["epsilon"])])))])
    arm("assign: two lanes from one base are numbered in the order they land",
        [(c["id"], c["name"]) for c in a_first["rows"][3:]] == [(4, "delta"), (5, "epsilon")]
        and [(c["id"], c["name"]) for c in b_first["rows"][3:]] == [(4, "epsilon"), (5, "delta")]
        and a_first["revisions"][-1]["revision"] == b_first["revisions"][-1]["revision"] == 4)

    files = generated(base)
    header = files[REVISION_H]
    arm("generate: the header states the last revision and major",
        "#define ZEXT_ABI_REVISION 2\n" in header and "#define ZEXT_ABI_MAJOR 1\n" in header, header)
    arm("generate: the header defines the live ids and lists the retired one",
        "#define ZEXT_CAP_BETA ((zext_capability_t)2)\n" in header and "ZEXT_CAP_GAMMA" not in header
        and " *   3  gamma, revision 2 */\n" in header, header)
    arm("generate: the Rust constants are the package script's lines",
        "pub const WZ_CAPI_PICO_ABI_REVISION: u32 = 2;\n" in files[REVISION_RS]
        and "pub const WZ_CAPI_PICO_RELEASED_MAJORS: &[u32] = &[];\n" in files[REVISION_RS],
        files[REVISION_RS])
    arm("generate: the table rows are the live ids, the retired ones apart",
        'capabilities! {\n    1 "alpha"\n    2 "beta"\n}\n' in files[CAPABILITIES_RS]
        and 'retired_capabilities! {\n    3 "gamma"\n}\n' in files[CAPABILITIES_RS], files[CAPABILITIES_RS])
    none_retired = generated(dict(base, rows=base["rows"][:2], released=[1]))
    arm("generate: no retired id and a released major",
        "/* No capability id has been retired. */\n" in none_retired[REVISION_H]
        and "retired_capabilities! {}\n" in none_retired[CAPABILITIES_RS]
        and "= &[1];\n" in none_retired[REVISION_RS])

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)

        def put(path: Path, content: str) -> None:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(content, encoding="utf-8")

        def clean() -> None:
            for path in sorted(root.rglob("*"), reverse=True):
                path.unlink() if path.is_file() else path.rmdir()
            put(PICO_REGISTER, text)
            put(CATALOG, CATALOG_FIXTURE.replace('id = "delta"\nabis = ["pico"]', 'id = "delta"\nabis = []')
                .replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]'))
            for path, content in generated(base).items():
                put(path, content)

        def findings() -> list[str]:
            return check(read_fs(root), pending_fs(root), {PICO.name: tokens_fs(root)}, {}, (PICO,),
                         translated=UNTRANSLATED)

        clean()
        arm("check: a tree as generate writes it passes", findings() == [], findings())
        put(REVISION_RS, files[REVISION_RS].replace("= 2;", "= 3;"))
        arm("check: a generated file edited by hand is refused",
            any("revision_generated.rs" in f for f in findings()), findings())
        clean()
        put(PICO_REGISTER, text + "\n")
        arm("check: a register in another form is refused", any("not in the form" in f for f in findings()))
        clean()
        put(CATALOG, CATALOG_FIXTURE)
        arm("check: a catalog capability no id numbers is refused",
            any(f.startswith("delta: a pico capability") for f in findings()), findings())
        put(PENDING / "lane.toml", record_text(adds=["delta", "epsilon"]))
        arm("check: a pending record numbers it, and the generated files may stay as committed",
            findings() == [], findings())
        arm("records: the checkout's records are read as a landing reads them",
            [(r["name"], r["change"], r["adds"]) for r in records_fs(root, families=(PICO,))]
            == [("lane", "addition", ["delta", "epsilon"])])
        written = generate(root, (PICO,))
        arm("check: generate numbers the record on this tree, and the tree passes",
            written == [p.as_posix() for p in generated(base)] and findings() == []
            and "#define ZEXT_CAP_EPSILON ((zext_capability_t)5)" in (root / REVISION_H).read_text(),
            findings())
        put(REVISION_RS, files[REVISION_RS])
        arm("check: generated files from two sources at once are refused",
            any("not what" in f for f in findings()), findings())
        clean()
        put(CATALOG, CATALOG_FIXTURE.replace('id = "alpha"\nabis = ["core", "pico"]', 'id = "alpha"\nabis = []')
            .replace('id = "delta"\nabis = ["pico"]', 'id = "delta"\nabis = []')
            .replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]'))
        arm("check: a numbered capability the catalog lost is refused",
            any(f.startswith("alpha: numbered") for f in findings()), findings())
        clean()
        put(Path("crates/wz-capi-pico/src/door.rs"), "/// Since revision " + TOKEN + ".\n")
        arm("check: a token with no pending record is refused",
            any("door.rs: holds" in f for f in findings()), findings())
        put(CATALOG, CATALOG_FIXTURE.replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]'))
        put(PENDING / "door.toml", record_text(adds=["delta"]))
        arm("check: a token beside a pending record is not refused", findings() == [], findings())
        clean()
        put(PENDING / "x.toml", record_text(adds=["beta"]))
        arm("check: a pending record that does not read is refused",
            any("numbered as id 2" in f for f in findings()), findings())

    grew = assign(base, [record("g", adds=["delta"], retires=["beta"])])
    arm("growth: an appended revision, its id and its retired mark are growth",
        growth_findings(base, grew) == [], growth_findings(base, grew))
    arm("growth: the same register is growth", growth_findings(base, base) == [])
    changed = dict(base, revisions=[base["revisions"][0], dict(base["revisions"][1], summary="Other.\n")])
    growth_refusals = [
        ("a filed revision rewritten", changed, "never changes"),
        ("an id gone", dict(base, rows=base["rows"][:2]), "is gone"),
        ("an id renamed", dict(base, rows=[dict(base["rows"][0], name="omega")]
                                + base["rows"][1:]), "keeps its row"),
        ("a retired mark of a filed revision", dict(base, rows=[
            base["rows"][0], dict(base["rows"][1], retired=2), base["rows"][2]]),
         "no new revision"),
        ("a new id past the next free one", dict(grew, rows=grew["rows"][:3]
                                                  + [dict(grew["rows"][3], id=7)]), "next free id"),
        ("a new id with no since", dict(grew, rows=grew["rows"][:3]
                                         + [dict(grew["rows"][3], since=None)]), "no new revision"),
        ("a release forgotten", dict(released, released=[]), "stays recorded"),
    ]
    for name, now, needle in growth_refusals:
        old = released if name == "a release forgotten" else base
        found = growth_findings(old, now)
        arm(f"growth: {name} is refused", any(needle in f for f in found), found)

    arm("check 7: a commit holding no pending record may land on main", landed_findings([]) == [])
    found = landed_findings(["lane"])
    arm("check 7: a commit holding a pending record may not",
        len(found) == 1 and "docs/abi/pending/lane.toml" in found[0], found)
    filing_arms(arm, base, text)
    korean_arms(arm, base, text)
    correction_arms(arm, base, text)
    landing_arms(arm, base, text)
    capi_c_arms(arm, base, text)

    print(f"abi_register selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def filing_arms(arm, base: dict, text: str) -> None:
    """The filer on a fixture checkout: what it writes, and that a refusal writes nothing."""
    door = Path("crates/wz-capi-pico/src/door.rs")
    baseline = BASELINES / "arm--target.json"
    catalog_text = CATALOG_FIXTURE.replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]')
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)

        def lay(*pending: tuple[str, str]) -> None:
            for path in sorted(root.rglob("*"), reverse=True):
                path.unlink() if path.is_file() else path.rmdir()
            files = {PICO_REGISTER: text, CATALOG: catalog_text, baseline: "{}\n",
                     door: "/// Since revision " + TOKEN + ".\n", **generated(base)}
            files.update({PENDING / f"{name}.toml": record for name, record in pending})
            for path, content in files.items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(content, encoding="utf-8")

        def tree() -> dict:
            return {path.relative_to(root): path.read_bytes() for path in root.rglob("*") if path.is_file()}

        reasons: list[str | None] = []

        def writer(at: Path, reason: str | None) -> None:
            reasons.append(reason)
            (at / baseline).write_text('{"revision": 3}\n', encoding="utf-8")

        lay(("lane", record_text(adds=["delta"])), ("fix", record_text("break", reason="why", approved_by="the coordinator")))
        filed_rows = file_tree(root, writer, (PICO,), UNTRANSLATED)
        row = filed_rows[0][1] if len(filed_rows) == 1 and filed_rows[0][0] == PICO.name else filed_rows
        filed = read_register((root / PICO_REGISTER).read_text(encoding="utf-8"))
        arm("file: the records are one revision, numbered on the tree",
            row == filed["revisions"][-1] and row["revision"] == 3 and row["records"] == ["fix", "lane"]
            and filed["rows"][-1] == {"id": 4, "name": "delta", "since": 3, "retired": None}, row)
        arm("file: the generated files are the filed register's",
            all((root / path).read_text(encoding="utf-8") == content
                for path, content in generated(filed).items()))
        arm("file: the token is replaced by the revision",
            (root / door).read_text(encoding="utf-8") == "/// Since revision 3.\n")
        arm("file: the pending records are gone", pending_fs(root) == [])
        approved = "fix: A break, approved by the coordinator: why"
        arm("file: the baselines are written once, with the breaks' reasons and approvals",
            reasons == [approved] and (root / baseline).read_text(encoding="utf-8") == '{"revision": 3}\n',
            reasons)
        found = check(read_fs(root), pending_fs(root), {PICO.name: tokens_fs(root)}, {PICO.name: text}, (PICO,),
                      translated=UNTRANSLATED)
        arm("file: the filed tree passes the check and grew from the one before", found == [], found)
        arm("file: a tree with no pending record files nothing",
            file_tree(root, writer, (PICO,), UNTRANSLATED) == [] and reasons == [approved])

        lay(("lane", record_text(adds=["delta"])))
        read_back: list[object] = []

        def rereading(at: Path, reason: str | None) -> None:
            # What capi_abi_baseline_gate.py --write does: read the pending records on the tree the
            # filer has written the register of.
            try:
                read_back.append(sorted(r["name"] for r in records_fs(at, PICO.name, (PICO,))))
            except Refusal as err:
                read_back.append(str(err))

        file_tree(root, rereading, (PICO,), UNTRANSLATED)
        arm("file: the records being filed read on the tree that filed them",
            read_back == [["lane"]] and pending_fs(root) == [], read_back)

        lay(("lane", record_text(adds=["delta"])))
        held = tree()

        def refusing(at: Path, reason: str | None) -> None:
            (at / baseline).write_text("half written\n", encoding="utf-8")
            (at / BASELINES / "new--target.json").write_text("{}\n", encoding="utf-8")
            raise Refusal("the baseline gate refused")

        try:
            file_tree(root, refusing, (PICO,), UNTRANSLATED)
            refused = False
        except Refusal:
            refused = True
        arm("file: a refused filing leaves every file as it was", refused and tree() == held)


def korean_arms(arm, base: dict, text: str) -> None:
    """The Korean of the revision history: a record that makes a revision of the translated family
    carries it, and the filing writes it as the new revision's entry of the catalog."""
    key = translation_judge()[2]
    translated = (PICO_REGISTER, Path("ko/revisions.toml"), key)
    catalog_text = CATALOG_FIXTURE.replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]')
    history = "".join(f'[[entry]]\nid = "revision-{n}"\nsource = "{key(words)}"\ntext = \'\'\'\n{words}\n\'\'\'\n\n'
                      for n, words in ((1, "First."), (2, "Second.")))
    trees = {PICO.name: {"family": PICO, "register": base, "catalog": catalog_pico(catalog_text)}}
    for name, body, needle in (
            ("on a correction", record_text(CORRECTION, corrects=1, reason="why", approved_by="the coordinator",
                                            korean="고침."), "a correction carries no korean"),
            ("that a ''' string cannot hold", record_text(korean="a ''' b"), "korean must be prose")):
        try:
            read_record(body, "r", trees)
            ok, detail = False, "not refused"
        except Refusal as err:
            ok, detail = needle in str(err), str(err)
        arm(f"korean: a record's korean {name} is refused", ok, detail)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)

        def lay(*pending: tuple[str, str]) -> None:
            for path in sorted(root.rglob("*"), reverse=True):
                path.unlink() if path.is_file() else path.rmdir()
            files = {PICO_REGISTER: text, CATALOG: catalog_text, translated[1]: history, **generated(base)}
            files.update({PENDING / f"{name}.toml": body for name, body in pending})
            for path, content in files.items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(content, encoding="utf-8")

        def core(words: str) -> list[str]:
            return ["core"] if "core" in words else []

        def findings(judged: tuple[Path, Path, Callable[[str], str]] = translated,
                     shipped: tuple[str, ...] = ()) -> list[str]:
            return check(read_fs(root), pending_fs(root), {PICO.name: tokens_fs(root)}, {}, (PICO,),
                         (shipped, core), judged)

        def tree() -> dict:
            return {path.relative_to(root): path.read_bytes() for path in root.rglob("*") if path.is_file()}

        lay(("lane", record_text(adds=["delta"])))
        found = findings()
        arm("korean: check refuses a record of the translated family that carries no korean",
            len(found) == 1 and "docs/abi/pending/lane.toml: carries no korean" in found[0], found)
        lay(("lane", record_text(adds=["delta"], korean="델타를 더합니다.")))
        arm("korean: the record with its korean passes", findings() == [], findings())
        found = findings(UNTRANSLATED)
        arm("korean: check refuses korean on a record of a family no manual translates",
            len(found) == 1 and "no manual translates capi-pico's" in found[0], found)
        arm("korean: Korean of no core name passes a shipped family's judge",
            findings(shipped=(PICO.name,)) == [], findings(shipped=(PICO.name,)))
        lay(("lane", record_text(adds=["delta"], korean="core 의 함수를 더합니다.")))
        found = findings(shipped=(PICO.name,))
        arm("korean: a pending record whose korean names the core is refused, as its English would be",
            len(found) == 1 and "lane.toml: its korean says 'core'" in found[0], found)
        arm("korean: a family no package ships is not judged", findings() == [], findings())
        lay(("lane", record_text(adds=["delta"], korean="델타를 더합니다.")))
        (root / translated[1]).write_text(history.replace("Second.\n'''", "core 의 두 번째.\n'''"), encoding="utf-8")
        found = findings(shipped=(PICO.name,))
        arm("korean: a filed revision's entry that names the core is refused, its English apart",
            len(found) == 1 and "revision-2 says 'core' to a reader in Korean" in found[0], found)

        lay(("lane", record_text(adds=["delta"], korean="델타를 더합니다.")),
            ("fix", record_text("break", reason="why", approved_by="the coordinator",
                                korean="깨지는 변경입니다. 조정자가 승인했습니다.")))
        rows = file_tree(root, lambda at, reason: None, (PICO,), translated)
        filed = read_register((root / PICO_REGISTER).read_text(encoding="utf-8"))
        words = filed["revisions"][-1]["summary"].strip("\n")
        want = (history.rstrip("\n") + '\n\n[[entry]]\nid = "revision-3"\nsource = "' + key(words) + '"\n'
                "text = '''\n깨지는 변경입니다. 조정자가 승인했습니다.\n\n델타를 더합니다.\n'''\n")
        written = (root / translated[1]).read_text(encoding="utf-8")
        arm("korean: the filing appends the revision's entry: its id, the key of its English, the Korean "
            "of its records in their order",
            [row["revision"] for _, row in rows] == [3] and written == want, written)
        arm("korean: the filed tree's history is translated as it reads", findings() == [], findings())

        lay(("lane", record_text(adds=["delta"], korean="델타를 더합니다.")), ("bare", record_text()))
        held = tree()
        try:
            file_tree(root, lambda at, reason: None, (PICO,), translated)
            ok, detail = False, "not refused"
        except Refusal as err:
            ok, detail = "bare: carries no korean, so revision 3" in str(err), str(err)
        arm("korean: a filing with a record that carries no korean refuses, and nothing is written",
            ok and tree() == held, detail)

        lay(("lane", record_text(adds=["delta"], korean="델타를 더합니다.")))
        (root / translated[1]).write_text(history + '[[entry]]\nid = "revision-3"\nsource = "0"\ntext = "t"\n',
                                          encoding="utf-8")
        held = tree()
        try:
            file_tree(root, lambda at, reason: None, (PICO,), translated)
            ok, detail = False, "not refused"
        except Refusal as err:
            ok, detail = "revision-3 is translated before the landing filed it" in str(err), str(err)
        arm("korean: a filing whose revision the catalog already translates refuses, and nothing is written",
            ok and tree() == held, detail)


def correction_arms(arm, base: dict, text: str) -> None:
    """A correction of a filed revision's words: read, numbered, judged, grown and filed."""
    catalog = catalog_pico(CATALOG_FIXTURE)
    trees = {PICO.name: {"family": PICO, "register": base, "catalog": catalog}}

    def fix(name: str = "fix", **keys: object) -> str:
        keys = {"corrects": 1, "reason": "why", "approved_by": "the coordinator", **keys}
        return record_text(CORRECTION, **{k: v for k, v in keys.items() if v is not None})

    for name, bad, needle in (
            ("with no revision it corrects", fix(corrects=None), "names the filed revision"),
            ("of a revision not filed", fix(corrects=3), "names the filed revision"),
            ("with no reason", fix(reason=None), "a correction names its reason"),
            ("with no approval", fix(approved_by=None), "names who approved it"),
            ("that adds a row", fix(adds=["delta"]), "numbers nothing"),
            ("that releases", fix(release=True), "numbers nothing")):
        try:
            read_record(bad, "fix", trees)
            ok, detail = False, "not refused"
        except Refusal as err:
            ok, detail = needle in str(err), str(err)
        arm(f"correction: a record {name} is refused", ok, detail)
    try:
        read_record(record_text(corrects=1), "add", trees)
        ok, detail = False, "not refused"
    except Refusal as err:
        ok, detail = "a correction's" in str(err), str(err)
    arm("correction: an addition that names a revision it corrects is refused", ok, detail)

    record = read_record(fix(), "fix", trees)
    fixed = assign(base, [record])
    arm("correction: it makes no revision and appends a correction, the filed words kept",
        fixed["revisions"] == base["revisions"] and fixed["rows"] == base["rows"]
        and fixed["corrections"] == [{"revision": 1, "records": ["fix"], "summary": "What it does.\n",
                                      "reason": "why\n", "approved_by": "the coordinator"}], fixed)
    arm("correction: a reader is told the correction's words, the other revisions their own",
        shown_summary(fixed, 1) == "What it does.\n" and shown_summary(fixed, 2) == "Second.\n"
        and shown_summary(base, 1) == "First.\n")
    written = render_register(fixed)
    arm("correction: a register with a correction reads back as it is written, byte for byte",
        read_register(written) == fixed and render_register(read_register(written)) == written, written)
    for name, bad, needle in (
            ("a correction of no filed revision", written.replace("[[correction]]\nrevision = 1",
                                                                   "[[correction]]\nrevision = 3"),
             "no revision of the register"),
            ("a correction with no approval", written.replace('approved_by = "the coordinator"\n', ""),
             "approved_by missing")):
        try:
            read_register(bad)
            ok, detail = False, "not refused"
        except Refusal as err:
            ok, detail = needle in str(err), str(err)
        arm(f"correction: a register with {name} is refused", ok, detail)
    arm("correction: an appended correction is growth", growth_findings(base, fixed) == [])
    rewritten = dict(fixed, corrections=[dict(fixed["corrections"][0], summary="Else.\n")])
    arm("correction: a filed correction rewritten is refused",
        any("never changes" in f for f in growth_findings(fixed, rewritten)), growth_findings(fixed, rewritten))

    def judge(words: str) -> list[str]:
        return ["core"] if "core" in words else []

    named = dict(base, revisions=[dict(base["revisions"][0], summary="The core's doors.\n"), base["revisions"][1]])
    named_text = render_register(named)
    catalog_text = CATALOG_FIXTURE.replace('id = "delta"\nabis = ["pico"]', 'id = "delta"\nabis = []') \
        .replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]')
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)

        def lay(register_text: str, *pending: tuple[str, str], token: bool = False,
                catalog: str = catalog_text) -> None:
            for path in sorted(root.rglob("*"), reverse=True):
                path.unlink() if path.is_file() else path.rmdir()
            files = {PICO_REGISTER: register_text, CATALOG: catalog, **generated(base)}
            files.update({PENDING / f"{name}.toml": body for name, body in pending})
            if token:
                files[Path("crates/wz-capi-pico/src/door.rs")] = "/// Since revision " + TOKEN + ".\n"
            for path, content in files.items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(content, encoding="utf-8")

        def findings(shipped: tuple[str, ...] = (PICO.name,),
                     translated: tuple[Path, Path, Callable[[str], str]] = UNTRANSLATED) -> list[str]:
            return check(read_fs(root), pending_fs(root), {PICO.name: tokens_fs(root)}, {}, (PICO,),
                         (shipped, judge), translated)

        lay(named_text)
        found = findings()
        arm("correction: check refuses a shipped family's revision that names the core to a reader",
            len(found) == 1 and "revision 1 says 'core'" in found[0], found)
        arm("correction: a family no package ships is not judged", findings(()) == [], findings(()))
        # The translation of the history: an entry names the English it translates by its key.
        translated = (PICO_REGISTER, Path("ko/revisions.toml"), str.upper)

        def translate(*sources: str) -> None:
            entries = [f'[[entry]]\nid = "revision-{n}"\nsource = "{source}"\ntext = "t"\n'
                       for n, source in enumerate(sources, start=1)]
            (root / translated[1]).parent.mkdir(parents=True, exist_ok=True)
            (root / translated[1]).write_text("\n".join(entries), encoding="utf-8")

        lay(text)
        translate("FIRST.", "SECOND.")
        arm("translation: a history whose every revision is translated as it reads passes",
            findings(translated=translated) == [], findings(translated=translated))
        lay(text, ("fix", fix()))
        translate("FIRST.", "SECOND.")
        found = findings(translated=translated)
        arm("translation: a pending correction whose translation still names the words it corrects is refused",
            len(found) == 1 and "revision-1 translates the English of FIRST.; the English is now WHAT IT DOES." in found[0],
            found)
        translate("WHAT IT DOES.", "SECOND.")
        arm("translation: the correction and its translation in one tree pass",
            findings(translated=translated) == [], findings(translated=translated))
        translate("WHAT IT DOES.")
        found = findings(translated=translated)
        arm("translation: a revision with no entry is refused",
            len(found) == 1 and "revision-2 has no translation" in found[0], found)
        (root / translated[1]).unlink()
        found = findings(translated=translated)
        arm("translation: a tree with no catalog of the translation is refused",
            len(found) == 1 and "no catalog" in found[0], found)
        arm("translation: a register no manual translates is not judged", findings() == [], findings())
        lay(named_text, ("fix", fix()))
        arm("correction: a pending correction of it passes", findings() == [], findings())
        told = corrected_register(root)
        arm("correction: the register a reader is told on the tree has the pending correction filed",
            shown_summary(told, 1) == "What it does.\n" and told["revisions"] == named["revisions"], told)
        lay(named_text, ("fix", fix()), token=True)
        arm("correction: a token beside a correction alone is refused, as it numbers nothing",
            any("door.rs: holds" in f for f in findings()), findings())
        lay(text, ("lane", record_text(adds=["delta"]).replace("What it does.", "Adds the core's door.")),
            catalog=CATALOG_FIXTURE.replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]'))
        found = findings()
        arm("correction: a pending record whose words name the core is refused before it is filed",
            len(found) == 1 and "revision 3 says 'core'" in found[0], found)

        lay(named_text, ("fix", fix()), token=True)
        held = generated(base)
        reasons: list[object] = []
        rows = file_tree(root, lambda at, reason: reasons.append(reason), (PICO,), UNTRANSLATED)
        filed = read_register((root / PICO_REGISTER).read_text(encoding="utf-8"))
        arm("file: a correction alone is filed as a correction row, and numbers nothing",
            rows == [(PICO.name, filed["corrections"][0])] and filed["revisions"] == named["revisions"]
            and shown_summary(filed, 1) == "What it does.\n" and pending_fs(root) == []
            and reasons == [] and all((root / p).read_text(encoding="utf-8") == c for p, c in held.items())
            and TOKEN in (root / "crates/wz-capi-pico/src/door.rs").read_text(encoding="utf-8"), rows)
        found = growth_findings(named, filed)
        arm("file: the filed correction is growth of the register before it", found == [], found)
    real_register, real_catalog, real_key = translation_judge()
    arm("translation: the register, the catalog and the key are the manual script's",
        real_register == PICO_REGISTER and real_catalog.as_posix().endswith("/ko/reference/revisions.toml")
        and real_key("words") == real_key("words") != real_key("other words"))
    real_families, real_judge = shipped_judge()
    arm("correction: the families judged and the judge are the package script's",
        PICO.name in real_families and real_judge("with wz's doors") == ["wz"]
        and real_judge("the library's own doors") == [])


def landing_arms(arm, base: dict, text: str) -> None:
    """Two lanes from one base, each adding a capability, merged by git onto the trunk in either
    order and filed after each merge, as the queue lands them."""
    catalog_text = (CATALOG_FIXTURE.replace('id = "delta"\nabis = ["pico"]', 'id = "delta"\nabis = []')
                    .replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]'))
    lanes = {"lane-a": ("delta", 'id = "delta"\nabis = []', 'id = "delta"\nabis = ["pico"]'),
             "lane-b": ("epsilon", 'id = "epsilon"\nabis = ["c"]', 'id = "epsilon"\nabis = ["pico", "c"]')}
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp)

        def git(*args: str) -> int:
            return subprocess.run(["git", "-C", str(repo), "-c", "user.name=selftest",
                                   "-c", "user.email=selftest@invalid", "-c", "commit.gpgsign=false",
                                   "-c", "core.hooksPath=/dev/null", *args],
                                  capture_output=True, text=True).returncode

        def put(path: Path, content: str) -> None:
            (repo / path).parent.mkdir(parents=True, exist_ok=True)
            (repo / path).write_text(content, encoding="utf-8")

        steps = [git("init", "-q"), git("checkout", "-q", "-b", "trunk")]
        for path, content in {PICO_REGISTER: text, CATALOG: catalog_text, **generated(base)}.items():
            put(path, content)
        steps += [git("add", "-A"), git("commit", "-q", "-m", "trunk")]
        for lane, (cap, was, now) in lanes.items():
            steps.append(git("checkout", "-q", "-b", lane, "trunk"))
            put(CATALOG, catalog_text.replace(was, now))
            put(PENDING / f"{lane}.toml", record_text(adds=[cap]))
            steps += [git("add", "-A"), git("commit", "-q", "-m", lane)]
        arm("landing: the fixture repository is made", steps == [0] * len(steps), steps)

        def land(order: list[str]) -> tuple[list[int], list[str], list[tuple[str, int, int]]]:
            codes = [git("checkout", "-q", "-B", "landed-" + "-".join(order), "trunk")]
            findings, filed = [], []
            for lane in order:
                codes.append(git("merge", "-q", "--no-edit", lane))
                rows = file_tree(repo, lambda at, reason: None, (PICO,), UNTRANSLATED)
                row = rows[0][1] if rows else None
                codes += [git("add", "-A"), git("commit", "-q", "-m", f"filed {lane}")]
                register = read_register((repo / PICO_REGISTER).read_text(encoding="utf-8"))
                filed.append((lane, row and row["revision"], register["rows"][-1]["id"]))
                findings += check(read_fs(repo), pending_fs(repo), {PICO.name: tokens_fs(repo)}, {PICO.name: text}, (PICO,),
                                  translated=UNTRANSLATED)
            return codes, findings, filed

        for order in (["lane-a", "lane-b"], ["lane-b", "lane-a"]):
            codes, findings, filed = land(order)
            arm(f"landing: {' then '.join(order)} merge without a conflict and pass the check",
                codes == [0] * len(codes) and findings == [], (codes, findings))
            arm(f"landing: {' then '.join(order)} take revisions 3 and 4 and ids 4 and 5 in queue order",
                filed == [(order[0], 3, 4), (order[1], 4, 5)], filed)


C_HEADER_FIXTURE = (
    "#ifndef WZ_CAPI_C_H\n#define WZ_CAPI_C_H\n"
    "/* wz_capi_c_mentioned(void) is prose, not a declaration. */\n"
    "int32_t wz_capi_c_abi_version(void);\n"
    "size_t wz_capi_c_layout(size_t *out, size_t cap);\n"
    "#endif\n"
)


def fixture_c_register() -> dict:
    return {"released": [],
            "revisions": [{"revision": 1, "major": 1, "records": None, "summary": "First.\n"},
                          {"revision": 2, "major": 1, "records": None, "summary": "Second.\n"}],
            "rows": [{"id": None, "name": "wz_capi_c_abi_version", "since": 1, "retired": None},
                     {"id": None, "name": "wz_capi_c_old", "since": 1, "retired": 2},
                     {"id": None, "name": "wz_capi_c_layout", "since": 2, "retired": None}],
            "corrections": []}


def capi_c_arms(arm, pico_base: dict, pico_text: str) -> None:
    """The capi-c family: rows named by doors, its catalog read from a header, and a tree that holds
    both families, checked, generated and filed together."""

    def refused(call, needle: str) -> tuple[bool, str]:
        try:
            call()
        except Refusal as err:
            return needle in str(err), str(err)
        return False, "not refused"

    base = fixture_c_register()
    text = render_register(base, CAPI_C)
    arm("capi-c: the register reads back as it is written", read_register(text, CAPI_C) == base, text)
    arm("capi-c: a written register is written again byte for byte",
        render_register(read_register(text, CAPI_C), CAPI_C) == text)
    arm("capi-c: the register's head names the header its doors are read from",
        text.startswith(C_HEAD) and "wz_capi_c.h" in C_HEAD and "nm" in C_HEAD)
    register_refusals = [
        ("a row with an id", text.replace('name = "wz_capi_c_layout"', 'id = 3\nname = "wz_capi_c_layout"'),
         "unknown key(s) id"),
        ("a row with no since", text.replace("since = 2\n", ""), "since missing"),
        ("a row before one it follows",
         text.replace('name = "wz_capi_c_abi_version"\nsince = 1', 'name = "wz_capi_c_abi_version"\nsince = 2'),
         "in the order the revisions gave them"),
        ("a name that is no door", text.replace('"wz_capi_c_layout"', '"z_put"'), "each symbol has one row"),
        ("the pico family's name", text.replace('family = "capi-c"', 'family = "capi-pico"'), "not 'capi-c'"),
        ("a capability row", text + '\n[[capability]]\nid = 1\nname = "alpha"\n', "unknown key(s) capability"),
    ]
    for name, bad, needle in register_refusals:
        ok, detail = refused(lambda bad=bad: read_register(bad, CAPI_C), needle)
        arm(f"capi-c: register: {name} is refused", ok, detail)

    catalog = catalog_capi_c(C_HEADER_FIXTURE)
    arm("capi-c: the catalog is the doors the header declares, a mention in prose not among them",
        catalog == ["wz_capi_c_abi_version", "wz_capi_c_layout"], catalog)
    for name, bad, needle in [
        ("a header with no guard", "size_t wz_capi_c_layout(void);\n", "guard"),
        ("a header declaring no door", "#ifndef WZ_CAPI_C_H\n#endif\n", "declares no wz_capi_c_* door"),
    ]:
        ok, detail = refused(lambda bad=bad: catalog_capi_c(bad), needle)
        arm(f"capi-c: catalog: {name} is refused", ok, detail)

    pico_catalog = catalog_pico(CATALOG_FIXTURE)
    trees = {PICO.name: {"family": PICO, "register": pico_base, "catalog": pico_catalog},
             CAPI_C.name: {"family": CAPI_C, "register": base, "catalog": catalog + ["wz_capi_c_new"]}}

    def c_record(change: str = "addition", **keys: object) -> str:
        return record_text(change, family="capi-c", **keys)

    record_refusals = [
        ("a family of no register", record_text(family="capi-x"), "family 'capi-x'; it is one of capi-c, capi-pico"),
        ("a door the header lacks", c_record(adds=["wz_capi_c_absent"]), "does not hold as a door"),
        ("a door the register holds", c_record(adds=["wz_capi_c_layout"]), "holds since revision 2"),
        ("a name that is no door", c_record(adds=["alpha"]), "must be names of the capi-c catalog"),
        ("a retire of a door never held", c_record("break", reason="why", approved_by="the coordinator",
                                                   retires=["wz_capi_c_new"]), "never held"),
        ("a retire of a retired door", c_record("break", reason="why", approved_by="the coordinator",
                                                retires=["wz_capi_c_old"]), "revision 2 retired"),
        ("a meaning with no approval", c_record("meaning", reason="why"), "names who approved it"),
        ("a meaning with no reason", c_record("meaning", approved_by="the owner"), "names its reason"),
        ("a pico capability", record_text(family="capi-c", adds=["delta"]), "must be names of the capi-c catalog"),
    ]
    for name, bad, needle in record_refusals:
        ok, detail = refused(lambda bad=bad: read_record(bad, "r", trees), needle)
        arm(f"capi-c: record: {name} is refused", ok, detail)
    plain = read_record(record_text(adds=["delta"]), "p", trees)
    arm("capi-c: a record that names no family is the pico family's", plain["family"] == PICO.name, plain)
    ok, detail = refused(lambda: pending_records(lambda path: c_record(adds=["wz_capi_c_new"]), ["a", "b"], trees),
                         "adds by two records")
    arm("capi-c: one door added by two records is refused", ok, detail)
    same = pending_records(lambda path: record_text(adds=["delta"]) if path.stem == "a"
                           else c_record(adds=["wz_capi_c_new"]), ["a", "b"], trees)
    arm("capi-c: records of two families are read together", [r["family"] for r in same] == ["capi-pico", "capi-c"],
        same)

    added = assign(base, [read_record(c_record(adds=["wz_capi_c_new"]), "n", trees)], CAPI_C)
    arm("capi-c: an added door is a row since the new revision, with no id",
        added["revisions"][-1]["revision"] == 3 and added["rows"][-1]
        == {"id": None, "name": "wz_capi_c_new", "since": 3, "retired": None}, added)
    meant = assign(base, [read_record(c_record("meaning", reason="Answers in place.", approved_by="the owner"),
                                      "m", trees)], CAPI_C)
    arm("capi-c: a meaning moves the revision, leaves the major and keeps its approval",
        meant["revisions"][-1]["revision"] == 3 and meant["revisions"][-1]["major"] == 1
        and meant["revisions"][-1]["summary"]
        == "What it does.\nA change of meaning, approved by the owner: Answers in place.\n", meant)
    arm("capi-c: a pico record numbers nothing of capi-c",
        assign(base, [plain], CAPI_C) is base and assign(pico_base, [read_record(
            c_record(adds=["wz_capi_c_new"]), "n", trees)], PICO) is pico_base)
    retired = assign(base, [read_record(c_record("break", reason="why", approved_by="the owner",
                                                 retires=["wz_capi_c_layout"]), "b", trees)], CAPI_C)
    arm("capi-c: a retire marks the row and keeps it; a break of an unreleased major leaves it",
        retired["rows"][2]["retired"] == 3 and retired["revisions"][-1]["major"] == 1, retired)

    files = generated(base, CAPI_C)
    arm("capi-c: the header and the Rust constant state the last revision",
        "#define WZ_CAPI_C_ABI_REVISION 2\n" in files[C_REVISION_H]
        and "pub const WZ_CAPI_C_ABI_REVISION: i32 = 2;\n" in files[C_REVISION_RS]
        and "GENERATED from docs/abi/capi-c/register.toml" in files[C_REVISION_RS], files)

    arm("capi-c: growth: an appended row and a retired mark of a new revision are growth",
        growth_findings(base, added, CAPI_C) == [] and growth_findings(base, retired, CAPI_C) == [])
    growth_refusals = [
        ("a row gone", dict(base, rows=base["rows"][:2]), "is gone"),
        ("a row put before the base's", dict(added, rows=[added["rows"][3]] + added["rows"][:3]), "first rows"),
        ("a new row of a filed revision", dict(added, rows=added["rows"][:3] + [dict(added["rows"][3], since=2)]),
         "no new revision"),
        ("a since moved", dict(base, rows=[dict(base["rows"][0], since=2)] + base["rows"][1:]), "keeps its row"),
    ]
    for name, now, needle in growth_refusals:
        found = growth_findings(base, now, CAPI_C)
        arm(f"capi-c: growth: {name} is refused", any(needle in f for f in found), found)

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        door = Path("crates/wz-capi-c/src/door.rs")
        pico_door = Path("crates/wz-capi-pico/src/door.rs")
        with_delta = CATALOG_FIXTURE.replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]')
        without_delta = with_delta.replace('id = "delta"\nabis = ["pico"]', 'id = "delta"\nabis = []')
        c_three = dict(base, revisions=base["revisions"] + [
            {"revision": 3, "major": 1, "records": None, "summary": "Third.\n"}])

        def put(path: Path, content: str) -> None:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(content, encoding="utf-8")

        def lay(*pending: tuple[str, str], header: str = C_HEADER_FIXTURE, c_register: dict = base) -> None:
            for path in sorted(root.rglob("*"), reverse=True):
                path.unlink() if path.is_file() else path.rmdir()
            pico_adds = any("family" not in record for _, record in pending)
            files = {PICO_REGISTER: pico_text, CATALOG: with_delta if pico_adds else without_delta,
                     C_REGISTER: render_register(c_register, CAPI_C), C_HEADER: header,
                     BASELINES / "arm--target.json": "{}\n", **generated(pico_base),
                     **generated(c_register, CAPI_C)}
            files.update({PENDING / f"{name}.toml": record for name, record in pending})
            for path, content in files.items():
                put(path, content)

        def findings() -> list[str]:
            return check(read_fs(root), pending_fs(root), {f.name: tokens_fs(root, f) for f in FAMILIES},
                         {PICO.name: pico_text, CAPI_C.name: text}, translated=UNTRANSLATED)

        with_new = C_HEADER_FIXTURE.replace("#endif", "int wz_capi_c_new(void);\n#endif")
        lay()
        arm("capi-c: check: a tree of both families as generate writes them passes", findings() == [], findings())
        put(C_REVISION_RS, files[C_REVISION_RS].replace("= 2;", "= 3;"))
        arm("capi-c: check: its generated file edited by hand is refused",
            any("crates/wz-capi-c/src/revision_generated.rs" in f for f in findings()), findings())
        lay(header=with_new)
        arm("capi-c: check: a door the header declares and no row holds is refused",
            any(f.startswith("wz_capi_c_new: a door wz_capi_c.h declares that no row") for f in findings()),
            findings())
        lay(header=C_HEADER_FIXTURE.replace("size_t wz_capi_c_layout(size_t *out, size_t cap);\n", ""))
        arm("capi-c: check: a door the header lost is refused",
            any(f.startswith("wz_capi_c_layout: held by the register") for f in findings()), findings())
        lay(("lane", c_record(adds=["wz_capi_c_new"])), header=with_new)
        arm("capi-c: check: a pending record adds it, and the generated files may stay as committed",
            findings() == [], findings())
        arm("capi-c: records: the baseline gate's reading is the pico family's records alone",
            records_fs(root) == [] and [r["name"] for r in records_fs(root, CAPI_C.name)] == ["lane"])
        arm("capi-c: stated: a tree as committed states the register", stated_register(root, CAPI_C.name) == base)
        written = generate(root)
        arm("capi-c: generate writes the capi-c files alone, numbered on this tree",
            written == [C_REVISION_H.as_posix(), C_REVISION_RS.as_posix()] and findings() == []
            and "#define WZ_CAPI_C_ABI_REVISION 3\n" in (root / C_REVISION_H).read_text(), (written, findings()))
        stated = stated_register(root, CAPI_C.name)
        arm("capi-c: stated: a tree after generate states the record numbered",
            stated["revisions"][-1]["revision"] == 3 and stated["rows"][-1]["name"] == "wz_capi_c_new"
            and stated_register(root, PICO.name) == pico_base, stated["revisions"][-1])
        lay(("lane", record_text(adds=["delta"])))
        put(door, "/// Since revision " + TOKEN + ".\n")
        arm("capi-c: check: its token beside a record of the other family alone is refused",
            any("crates/wz-capi-c/src/door.rs: holds" in f and "of capi-c" in f for f in findings()), findings())

        lay(("pico-lane", record_text(adds=["delta"])), ("c-lane", c_record(adds=["wz_capi_c_new"])),
            ("c-meaning", c_record("meaning", reason="why", approved_by="the owner")), header=with_new,
            c_register=c_three)
        put(door, "/// Since revision " + TOKEN + ".\n")
        put(pico_door, "/// Since revision " + TOKEN + ".\n")
        reasons: list[str | None] = []
        rows = file_tree(root, lambda at, reason: reasons.append(reason), translated=UNTRANSLATED)
        c_filed = read_register((root / C_REGISTER).read_text(encoding="utf-8"), CAPI_C)
        arm("capi-c: file: one revision a family, the baselines written once, for the pico family",
            [(name, row["revision"], row["records"]) for name, row in rows]
            == [("capi-pico", 3, ["pico-lane"]), ("capi-c", 4, ["c-lane", "c-meaning"])] and reasons == [None], rows)
        arm("capi-c: file: the door is a row since the revision, and the meaning is on its line",
            c_filed["rows"][-1] == {"id": None, "name": "wz_capi_c_new", "since": 4, "retired": None}
            and "A change of meaning, approved by the owner: why\n" in c_filed["revisions"][-1]["summary"],
            c_filed["revisions"][-1])
        arm("capi-c: file: each family's token takes its family's revision, and the records are gone",
            (root / door).read_text() == "/// Since revision 4.\n"
            and (root / pico_door).read_text() == "/// Since revision 3.\n" and pending_fs(root) == [])
        found = check(read_fs(root), pending_fs(root), {f.name: tokens_fs(root, f) for f in FAMILIES},
                      {PICO.name: pico_text, CAPI_C.name: render_register(c_three, CAPI_C)},
                      translated=UNTRANSLATED)
        arm("capi-c: file: the filed tree passes the check and grew from the one before", found == [], found)

        lay(("c-lane", c_record(adds=["wz_capi_c_new"])), header=with_new)
        held = {path.relative_to(root): path.read_bytes() for path in root.rglob("*") if path.is_file()}

        def broken(at: Path, reason: str | None) -> None:
            raise Refusal("never asked")

        try:
            file_tree(root, broken, (PICO, CAPI_C, Family(
                name="capi-x", register=Path("docs/abi/capi-x/register.toml"), rows="symbol", head="",
                catalog=C_HEADER, read_catalog=catalog_capi_c, catalog_noun="door", row_re=C_DOOR_RE,
                render=lambda register: {}, token_dirs=(), baselines=None)), UNTRANSLATED)
            gone = False
        except Refusal:
            gone = True
        arm("capi-c: file: a family whose register is missing refuses, and nothing is written",
            gone and held == {path.relative_to(root): path.read_bytes() for path in root.rglob("*") if path.is_file()})


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["generate"]:
        try:
            written = generate(ROOT)
        except (OSError, Refusal) as err:
            print(f"abi_register: REFUSED {err}", file=sys.stderr)
            return 1
        print(f"abi_register: wrote {', '.join(written)}" if written else "abi_register: nothing to write")
        return 0
    if argv == ["--pending"]:
        for name in pending_fs(ROOT):
            print(name)
        return 0
    if argv == ["file"]:
        try:
            rows = file_tree(ROOT, write_baselines_with_the_gate)
        except (OSError, Refusal) as err:
            print(f"abi_register: REFUSED {err}; every file is as it was", file=sys.stderr)
            return 1
        if not rows:
            print("abi_register: no pending record; nothing to file")
        for family, row in rows:
            if "major" not in row:
                print(f"abi_register: filed {', '.join(row['records'])} as a correction of {family} "
                      f"revision {row['revision']}")
                continue
            print(f"abi_register: filed {', '.join(row['records'])} as {family} revision {row['revision']}, "
                  f"major {row['major']}")
        return 0
    if argv[:1] == ["--check"] and len(argv) <= 2:
        spec = argv[1] if len(argv) == 2 else None
        if spec is not None and not spec.endswith(":"):
            print("abi_register: --check takes ':' (the index) or '<rev>:' (a commit)", file=sys.stderr)
            return 2
        try:
            if spec is None:
                read, names = read_fs(ROOT), pending_fs(ROOT)
                tokens = {family.name: tokens_fs(ROOT, family) for family in FAMILIES}
            else:
                read, names = read_git(spec), pending_git(spec)
                tokens = {family.name: tokens_git(spec, family) for family in FAMILIES}
        except Refusal as err:
            print(f"abi_register: FAIL {err}", file=sys.stderr)
            return 1
        bases = {}
        for family in FAMILIES:
            bases[family.name], compared = merge_base_register(family, "HEAD" if spec in (None, ":") else spec[:-1])
            print(f"abi_register: {family.name}: {compared}")
        findings = check(read, names, tokens, bases)
        for finding in findings:
            print(f"abi_register: FAIL {finding}", file=sys.stderr)
        if findings:
            return 1
        trees = _trees(read)
        records = pending_records(read, names, trees)
        for family in FAMILIES:
            register = trees[family.name]["register"]
            last = register["revisions"][-1]
            print(f"abi_register: PASS {family.name} revision {last['revision']}, major {last['major']}, "
                  f"{len(register['rows'])} {family.rows} row(s), "
                  f"{sum(r['family'] == family.name for r in records)} pending record(s)")
        return 0
    if len(argv) == 2 and argv[0] == "--landed" and argv[1].endswith(":") and argv[1] != ":":
        try:
            findings = landed_findings(pending_git(argv[1]))
        except Refusal as err:
            findings = [str(err)]
        for finding in findings:
            print(f"abi_register: FAIL {finding}", file=sys.stderr)
        if findings:
            return 1
        print(f"abi_register: PASS {argv[1][:12]} holds no pending record")
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
