#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4969 (no register item) -- the numbers of the pico C ABI, kept in one register and written into
the files that state them by this program alone.

Design: docs/design/abi-revision-at-landing.md. The revision, the major and the id of each
capability are facts of the order in which changes reach main, which only the landing queue knows,
so a lane never writes one. A lane declares its change in a pending record; the landing numbers it
into the register; every file that states a number is generated from the register.

    abi_register.py generate     write the generated files from the register and the pending
                                 records, each record numbered as a landing on this tree would
                                 number it: what a verification tree runs before its lanes
    abi_register.py file         file the pending records as a landing does (section Filing):
                                 the bx action `abi-file` runs it through scripts/abi-file.sh
    abi_register.py --pending    print the names of the checkout's pending records, one a line:
                                 scripts/abi-file.sh asks it before it needs any tool
    abi_register.py --check [S]  the register, the pending records, the generated files, the
                                 catalog and the tokens (section Check), of the checkout, or of
                                 the index (S ':', the pre-commit hook) or a commit (S '<rev>:');
                                 reads no compiler
    abi_register.py --landed S   refuse a commit (S '<rev>:') that holds a pending record: main
                                 never does, because the landing filed them (pre-push gate 1b)
    abi_register.py --selftest   every rule on fixture trees, and two landings on a temporary
                                 git repository

## The register

docs/abi/capi-pico/register.toml, in the one form render_register writes:

    family = "capi-pico"
    released_majors = [<major>, ...]     the majors a release has shipped, ascending

    [[revision]]                         one row a revision, from 1, one by one
    revision = <n>
    major = <m>                          the row before's, or one more; 1 at the first
    records = ["<name>", ...]            optional: the pending records it was filed from
    summary = '''...'''                  what the revision added or changed

    [[capability]]                       one row an id ever given, ascending
    id = <id>
    name = "<catalog id>"
    since = <n>                          optional: the revision that gave the id
    retired = <n>                        optional: the revision that retired it

The current revision and major are the last row's. A retired row keeps its id, so the id is never
given again.

## A pending record

docs/abi/pending/<name>.toml, the change a lane declares, with exactly these keys:

    summary = '''...'''                  required
    change = "addition"                  required: "addition", "meaning" or "break"
    reason = "..."                       required of a meaning and a break, refused of an addition
    approved_by = "..."                  required of a meaning and a break, refused of an addition:
                                         who approved it (the coordinator), on one line
    adds = ["<catalog id>", ...]         pico capabilities of the catalog to number
    retires = ["<catalog id>", ...]      numbered capabilities to retire
    release = true                       the current major has shipped

The kinds of change, which capi_abi_baseline_gate.py holds to what the headers show (its section
Declared changes):
  addition  new names only: a function, a type, a macro, an enumerator of an open enum, a member
            appended to a sized struct, or a capability it numbers;
  meaning   what a door or a value does changes as its documentation states it, and no signature,
            value or layout changes;
  break     a signature, a value or a layout changes, or a capability is retired.
A meaning and a break are a decision of the coordinator: the record names who approved it and why.
The register's row keeps both with the record's summary, and a break's reason goes to the
baselines' changes as well.

## How a landing numbers the pending records (assign)

All the records of one tree make one revision, the last + 1. A release records the current major
as released; then a break moves the major by one when the current major is released, so two
breaks of an unreleased major leave it. Each added capability takes the largest id ever given + 1,
records in name order and ids in the order a record lists them. A retired row is marked with the
new revision.

## Filing

A landing runs `file` on the candidate: it numbers the pending records (assign), writes the register
and the generated files, puts the new revision where a header or a source holds the token
@abi-revision, writes the baselines with `capi_abi_baseline_gate.py --write` from the headers as
filed (the breaks' reasons are the baseline's reason), and deletes the records. The baselines need
the pinned compiler, which bx places the action by; when the gate refuses, every file the filing
wrote is put back as it was and the item is returned. A tree with no pending record writes nothing.

## Check

1. the register reads by the rules above and is in the form render_register writes;
2. each pending record reads by the rules above, against the register and the catalog;
3. the generated files are, all of them, what generate writes from the register, or all of them
   what it writes from the register and the pending records (a verification tree);
4. the pico capabilities of the catalog are the ids of the register that are not retired, less
   the ones a pending record retires, and the ones a pending record adds;
5. the token @abi-revision stands only in a tree that holds a pending record;
6. against the merge base with origin/main, the register only grows (growth_findings): no row
   the base holds changes, but for the retired mark of a new revision, new revisions and ids
   follow the base's last ones, and the released majors start with the base's.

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
from pathlib import Path

# The repository's reader of TOML for the floor interpreter, as round_descriptor.py reads it.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from wz_config import read_decl_toml  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
FAMILY = "capi-pico"
ABI = "pico"
REGISTER = Path("docs/abi/capi-pico/register.toml")
PENDING = Path("docs/abi/pending")
CATALOG = Path("deploy/wz-config.toml")
REVISION_H = Path("crates/wz-capi-core/include/zext/revision.h")
REVISION_RS = Path("crates/wz-capi-pico/src/revision_generated.rs")
CAPABILITIES_RS = Path("crates/wz-capi-pico/src/capabilities_generated.rs")
GENERATED = (REVISION_H, REVISION_RS, CAPABILITIES_RS)
# The baselines' directory, which a filing writes through capi_abi_baseline_gate.py --write.
BASELINES = Path("docs/abi/capi-pico")
TOKEN = "@abi-revision"
TOKEN_DIRS = (Path("crates/wz-capi-core/include"), Path("crates/wz-capi-pico/src"))
TOKEN_SUFFIXES = (".h", ".rs")
NAME_RE = re.compile(r"[a-z0-9][a-z0-9-]*")
CHANGES = ("addition", "meaning", "break")
# The kinds the coordinator approves: each names who approved it and why.
APPROVED = ("meaning", "break")
REGISTER_KEYS = ("family", "released_majors", "revision", "capability")
REVISION_KEYS = ("revision", "major", "records", "summary")
REVISION_REQUIRED = ("revision", "major", "summary")
CAPABILITY_KEYS = ("id", "name", "since", "retired")
RECORD_KEYS = ("summary", "change", "reason", "approved_by", "adds", "retires", "release")
#: What a ''' string cannot hold as it is (round_descriptor.py says why).
_NOT_LITERAL = re.compile("'''|[\x00-\x08\x0b-\x1f\x7f\x85\U00002028\U00002029]")

REGISTER_HEAD = (
    "# The numbers of the pico C ABI: each revision with its major and what it changed, and the id\n"
    "# of each capability. Written by the landing of each change (scripts/lib/abi_register.py),\n"
    "# never by hand; every file that states a number is generated from it\n"
    "# (docs/design/abi-revision-at-landing.md).\n"
)
RUST_HEAD = (
    "// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial\n"
    "// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael\n"
    "//\n"
    "// GENERATED from docs/abi/capi-pico/register.toml by scripts/lib/abi_register.py.\n"
    "// Do not edit: `abi_register.py --check` fails when this file is stale.\n"
)


class Refusal(Exception):
    """The tree does not hold its ABI numbers as this program states; the message names the rule."""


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


def _names(value: object) -> bool:
    return (isinstance(value, list) and all(isinstance(v, str) and NAME_RE.fullmatch(v) for v in value)
            and len(set(value)) == len(value))


def _keys(row: dict, known: tuple[str, ...], required: tuple[str, ...], where: str) -> None:
    unknown = sorted(set(row) - set(known))
    if unknown:
        raise Refusal(f"{where}: unknown key(s) {', '.join(unknown)}; it takes {', '.join(known)}")
    missing = [key for key in required if key not in row]
    if missing:
        raise Refusal(f"{where}: key(s) {', '.join(missing)} missing")


def read_register(text: str, where: str = str(REGISTER)) -> dict:
    """The register as {released, revisions, capabilities}, or Refusal naming the rule broken."""
    data = _toml(text, where)
    _keys(data, REGISTER_KEYS, REGISTER_KEYS[:2], where)
    if data["family"] != FAMILY:
        raise Refusal(f"{where}: family is {data['family']!r}, not {FAMILY!r}")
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
    rows = data.get("capability", [])
    if not isinstance(rows, list):
        raise Refusal(f"{where}: capability must be [[capability]] rows")
    capabilities: list[dict] = []
    for at, row in enumerate(rows, start=1):
        here = f"{where}: capability row {at}"
        _keys(row, CAPABILITY_KEYS, CAPABILITY_KEYS[:2], here)
        if not _count(row["id"]) or (capabilities and row["id"] <= capabilities[-1]["id"]):
            raise Refusal(f"{here}: id {row['id']!r}; the ids ascend, each given once")
        if not isinstance(row["name"], str) or not NAME_RE.fullmatch(row["name"]) \
                or any(c["name"] == row["name"] for c in capabilities):
            raise Refusal(f"{here}: name {row['name']!r}; each capability has one row, named by its "
                          "catalog id")
        for key in ("since", "retired"):
            if key in row and (not _count(row[key]) or row[key] > last):
                raise Refusal(f"{here}: {key} {row[key]!r} is no revision of the register")
        if "since" in row and "retired" in row and row["retired"] <= row["since"]:
            raise Refusal(f"{here}: retired at {row['retired']}, not after it was given at {row['since']}")
        capabilities.append({"id": row["id"], "name": row["name"], "since": row.get("since"),
                             "retired": row.get("retired")})
    if released and released[-1] > revisions[-1]["major"]:
        raise Refusal(f"{where}: released major {released[-1]} is past the major {revisions[-1]['major']}")
    return {"released": list(released), "revisions": revisions, "capabilities": capabilities}


def _ints(values: list[int]) -> str:
    return "[" + ", ".join(str(v) for v in values) + "]"


def render_register(register: dict) -> str:
    """The register's text: the one form read_register reads back as register."""
    out = [REGISTER_HEAD, f'family = "{FAMILY}"\n', f"released_majors = {_ints(register['released'])}\n"]
    for row in register["revisions"]:
        out.append(f"\n[[revision]]\nrevision = {row['revision']}\nmajor = {row['major']}\n")
        if row["records"] is not None:
            out.append(f"records = {json.dumps(row['records'])}\n")
        out.append(f"summary = '''\n{row['summary']}'''\n")
    for cap in register["capabilities"]:
        out.append(f"\n[[capability]]\nid = {cap['id']}\nname = {json.dumps(cap['name'])}\n")
        for key in ("since", "retired"):
            if cap[key] is not None:
                out.append(f"{key} = {cap[key]}\n")
    return "".join(out)


def catalog_pico(text: str, where: str = str(CATALOG)) -> list[str]:
    """The catalog ids of the capabilities the pico ABI carries, in catalog order."""
    rows = _toml(text, where).get("capability")
    if not isinstance(rows, list) or not rows:
        raise Refusal(f"{where}: no [[capability]] row")
    return [row["id"] for row in rows if ABI in row.get("abis", [])]


def read_record(text: str, name: str, register: dict, catalog: list[str]) -> dict:
    """The pending record 'name', or Refusal naming the rule broken."""
    where = (PENDING / f"{name}.toml").as_posix()
    if not NAME_RE.fullmatch(name):
        raise Refusal(f"{where}: a record is named by lowercase letters, digits and '-'")
    data = _toml(text, where)
    _keys(data, RECORD_KEYS, RECORD_KEYS[:2], where)
    if not _prose(data["summary"]):
        raise Refusal(f"{where}: summary must be prose a ''' string holds")
    change = data["change"]
    if change not in CHANGES:
        raise Refusal(f"{where}: change {change!r}; it is one of {', '.join(CHANGES)}")
    if change in APPROVED:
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
        if not _names(lists[key]):
            raise Refusal(f"{where}: {key} must be catalog ids, each once")
    release = data.get("release", False)
    if not isinstance(release, bool):
        raise Refusal(f"{where}: release is true or false")
    numbered = {cap["name"]: cap for cap in register["capabilities"]}
    for cap in lists["adds"]:
        if cap in numbered:
            raise Refusal(f"{where}: adds {cap}, which the register numbered as id {numbered[cap]['id']}")
        if cap not in catalog:
            raise Refusal(f"{where}: adds {cap}, which the catalog does not hold as a pico capability")
    for cap in lists["retires"]:
        if cap not in numbered:
            raise Refusal(f"{where}: retires {cap}, which the register never numbered")
        if numbered[cap]["retired"] is not None:
            raise Refusal(f"{where}: retires {cap}, which revision {numbered[cap]['retired']} retired")
    major = register["revisions"][-1]["major"]
    if release and major in register["released"]:
        raise Refusal(f"{where}: releases major {major}, which the register records as released")
    return {"name": name, "summary": data["summary"].strip("\n") + "\n", "change": change,
            "reason": data.get("reason"), "approved_by": data.get("approved_by"),
            "adds": lists["adds"], "retires": lists["retires"], "release": release}


def approval(record: dict) -> str:
    """What a record of a kind the coordinator approves states of it, a line of its own: its kind,
    who approved it and why; empty for an addition."""
    if record["change"] not in APPROVED:
        return ""
    return (f"A change of {record['change']}, approved by {record['approved_by'].strip()}: "
            f"{record['reason'].strip()}\n")


def pending_records(read, names: list[str], register: dict, catalog: list[str]) -> list[dict]:
    """The pending records 'names' (each a file of PENDING without its suffix, in name order),
    read with 'read', which answers a path's text or None."""
    records = []
    for name in sorted(names):
        text = read(PENDING / f"{name}.toml")
        if text is None:
            raise Refusal(f"{(PENDING / name).as_posix()}.toml: cannot be read")
        records.append(read_record(text, name, register, catalog))
    for key in ("adds", "retires"):
        seen: dict[str, str] = {}
        for record in records:
            for cap in record[key]:
                if cap in seen:
                    raise Refusal(f"{cap}: {key} by two records, {seen[cap]} and {record['name']}")
                seen[cap] = record["name"]
    return records


def assign(register: dict, records: list[dict]) -> dict:
    """The register once a landing has numbered 'records' on it: one revision for all of them."""
    if not records:
        return register
    revisions = [dict(row) for row in register["revisions"]]
    capabilities = [dict(cap) for cap in register["capabilities"]]
    released = list(register["released"])
    revision = revisions[-1]["revision"] + 1
    major = revisions[-1]["major"]
    if any(record["release"] for record in records) and major not in released:
        released.append(major)
    if any(record["change"] == "break" for record in records) and major in released:
        major += 1
    by_name = {cap["name"]: cap for cap in capabilities}
    next_id = max((cap["id"] for cap in capabilities), default=0) + 1
    for record in records:
        for name in record["adds"]:
            capabilities.append({"id": next_id, "name": name, "since": revision, "retired": None})
            next_id += 1
        for name in record["retires"]:
            by_name[name]["retired"] = revision
    revisions.append({"revision": revision, "major": major,
                      "records": [record["name"] for record in records],
                      "summary": "\n".join(record["summary"] + approval(record) for record in records)})
    return {"released": released, "revisions": revisions, "capabilities": capabilities}


def cap_macro(name: str) -> str:
    return "ZEXT_CAP_" + name.upper().replace("-", "_")


def render_header(register: dict) -> str:
    last = register["revisions"][-1]
    live = [cap for cap in register["capabilities"] if cap["retired"] is None]
    retired = [cap for cap in register["capabilities"] if cap["retired"] is not None]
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
    lines += [f"#define {cap_macro(cap['name'])} ((zext_capability_t){cap['id']})" for cap in live]
    lines += ["", "#endif /* INCLUDE_ZEXT_REVISION_H */", ""]
    return "\n".join(lines)


def render_revision_rs(register: dict) -> str:
    last = register["revisions"][-1]
    return (RUST_HEAD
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
    live = [cap for cap in register["capabilities"] if cap["retired"] is None]
    retired = [cap for cap in register["capabilities"] if cap["retired"] is not None]
    # Both lists are macro calls in braces, which rustfmt leaves as written, so the text is the same
    # whatever the number of rows.
    return (RUST_HEAD
            + "// Included by `capability.rs`: every id given and not retired, and the retired ones.\n"
            + "\n"
            + "capabilities! {\n"
            + "".join(f'    {cap["id"]} "{cap["name"]}"\n' for cap in live)
            + "}\n"
            + "\n"
            + ("retired_capabilities! {\n"
               + "".join(f'    {cap["id"]} "{cap["name"]}"\n' for cap in retired)
               + "}\n" if retired else "retired_capabilities! {}\n"))


def generated(register: dict) -> dict[Path, str]:
    """Each generated file's text, from 'register'."""
    return {REVISION_H: render_header(register), REVISION_RS: render_revision_rs(register),
            CAPABILITIES_RS: render_capabilities_rs(register)}


# The tree a check reads, as three functions: the text of a path (None when there is none), the
# names of the pending records and the files that hold the token. The checkout's are below; the
# index's and a commit's are read with git (`read_git`), by --check alone.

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


def tokens_fs(root: Path) -> list[str]:
    """The files of the token directories under 'root' that hold the token."""
    found = []
    for directory in TOKEN_DIRS:
        for path in sorted((root / directory).rglob("*")):
            if path.is_file() and path.suffix in TOKEN_SUFFIXES \
                    and TOKEN in path.read_text(encoding="utf-8", errors="replace"):
                found.append(path.relative_to(root).as_posix())
    return found


def growth_findings(base: dict, now: dict) -> list[str]:
    """How the register 'now' grew from the merge base's 'base' other than by appending."""
    out = []
    old = base["revisions"]
    for row in old:
        at = row["revision"]
        if at > len(now["revisions"]) or now["revisions"][at - 1] != row:
            out.append(f"revision {at} is not the merge base's: a filed revision never changes")
    first_new = len(old) + 1
    old_caps = {cap["id"]: cap for cap in base["capabilities"]}
    new_caps = {cap["id"]: cap for cap in now["capabilities"]}
    for cap_id, cap in old_caps.items():
        have = new_caps.get(cap_id)
        if have is None:
            out.append(f"id {cap_id} ({cap['name']}) is gone: an id stays given")
        elif dict(have, retired=cap["retired"]) != cap:
            out.append(f"id {cap_id} ({cap['name']}) changed: a given id keeps its row")
        elif have["retired"] != cap["retired"] and (cap["retired"] is not None
                                                    or have["retired"] < first_new):
            out.append(f"id {cap_id} ({cap['name']}) took a retired mark of no new revision")
    next_id = max(old_caps, default=0) + 1
    for cap_id in sorted(set(new_caps) - set(old_caps)):
        cap = new_caps[cap_id]
        if cap_id != next_id:
            out.append(f"id {cap_id} ({cap['name']}) is not the next free id, {next_id}")
        if cap["since"] is None or cap["since"] < first_new:
            out.append(f"id {cap_id} ({cap['name']}) names no new revision as its since")
        next_id = cap_id + 1
    if now["released"][:len(base["released"])] != base["released"]:
        out.append("the released majors do not start with the merge base's: a release stays recorded")
    return out


def check(read, names: list[str], tokens: list[str], base_text: str | None) -> list[str]:
    """The findings of a tree (section Check), read with 'read', whose pending records are 'names'
    and whose files holding the token are 'tokens'; 'base_text' is the merge base's register."""
    try:
        text = read(REGISTER)
        if text is None:
            raise Refusal(f"{REGISTER}: no register")
        register = read_register(text)
        catalog_text = read(CATALOG)
        if catalog_text is None:
            raise Refusal(f"{CATALOG}: no catalog")
        catalog = catalog_pico(catalog_text)
        records = pending_records(read, names, register, catalog)
    except Refusal as err:
        return [str(err)]
    findings = []
    if text != render_register(register):
        findings.append(f"{REGISTER}: not in the form render_register writes")
    have = {path: read(path) for path in GENERATED}
    now = generated(register)
    preview = generated(assign(register, records))
    if have != now and have != preview:
        want = preview if records else now
        stale = [path.as_posix() for path in GENERATED if have[path] != want[path]]
        findings.append(f"{', '.join(stale)}: not what `abi_register.py generate` writes from the "
                        "register" + (" and the pending records" if records else ""))
    retiring = {cap for record in records for cap in record["retires"]}
    want_caps = {cap["name"] for cap in register["capabilities"] if cap["retired"] is None} - retiring
    want_caps |= {cap for record in records for cap in record["adds"]}
    for cap in sorted(want_caps - set(catalog)):
        findings.append(f"{cap}: numbered by the register or added by a record, and no pico "
                        "capability of the catalog")
    for cap in sorted(set(catalog) - want_caps):
        findings.append(f"{cap}: a pico capability of the catalog that no id numbers and no pending "
                        "record adds")
    if not records:
        findings += [f"{path}: holds {TOKEN} and no pending record numbers it" for path in tokens]
    if base_text is not None:
        try:
            findings += growth_findings(read_register(base_text, "the merge base's register"), register)
        except Refusal as err:
            findings.append(str(err))
    return findings


def generate(root: Path) -> list[str]:
    """Write the generated files from the register and the pending records; the ones written."""
    read = read_fs(root)
    register, records = _tree(read, pending_fs(root))
    written = []
    for path, text in generated(assign(register, records)).items():
        if read(path) != text:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text, encoding="utf-8")
            written.append(path.as_posix())
    return written


def _tree(read, names: list[str]) -> tuple[dict, list[dict]]:
    text = read(REGISTER)
    catalog_text = read(CATALOG)
    if text is None or catalog_text is None:
        raise Refusal(f"{REGISTER} or {CATALOG} cannot be read")
    register = read_register(text)
    return register, pending_records(read, names, register, catalog_pico(catalog_text))


def records_fs(root: Path) -> list[dict]:
    """The pending records of the checkout at 'root', each held to the rules of a record."""
    return _tree(read_fs(root), pending_fs(root))[1]


def file_tree(root: Path, write_baselines) -> dict | None:
    """File the pending records of the checkout at 'root', as a landing does (section Filing): the
    revision row it filed, or None when there is no pending record and nothing is written.
    'write_baselines(root, reason)' writes the baselines from the headers as they now stand and
    raises Refusal when it cannot. On any refusal every file is put back as it was."""
    read = read_fs(root)
    register, records = _tree(read, pending_fs(root))
    if not records:
        return None
    filed = assign(register, records)
    row = filed["revisions"][-1]
    writes = {REGISTER: render_register(filed), **generated(filed)}
    for name in tokens_fs(root):
        text = read(Path(name))
        if text is not None:
            writes[Path(name)] = text.replace(TOKEN, str(row["revision"]))
    gone = [PENDING / f"{record['name']}.toml" for record in records]
    held = sorted(set(writes) | set(gone) | {path.relative_to(root) for path in (root / BASELINES).glob("*")
                                              if path.is_file()})
    before = {path: (root / path).read_bytes() if (root / path).is_file() else None for path in held}
    breaks = [f"{record['name']}: {approval(record).strip()}" for record in records
              if record["change"] == "break"]
    try:
        for path, text in writes.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text, encoding="utf-8")
        write_baselines(root, "; ".join(breaks) or None)
        for path in gone:
            (root / path).unlink()
    except BaseException:
        for path in sorted((root / BASELINES).glob("*")):
            if path.is_file() and path.relative_to(root) not in before:
                path.unlink()
        for path, data in before.items():
            if data is None:
                (root / path).unlink(missing_ok=True)
            else:
                (root / path).write_bytes(data)
        raise
    return row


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


def merge_base_register(head: str = "HEAD") -> tuple[str | None, str]:
    """The register at the merge base of 'head' with origin/main, and what was compared."""
    done = subprocess.run(["git", "merge-base", head, "origin/main"], cwd=ROOT,
                          capture_output=True, text=True)
    if done.returncode != 0:
        return None, "no merge base with origin/main: the register's growth is not judged"
    base = done.stdout.strip()
    shown = subprocess.run(["git", "show", f"{base}:{REGISTER.as_posix()}"], cwd=ROOT,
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


def tokens_git(spec: str) -> list[str]:
    index, rev = (["--cached"], []) if spec == ":" else ([], [spec[:-1]])
    done = subprocess.run(["git", "grep", "-l", *index, "-F", "-e", TOKEN, *rev, "--",
                           *(d.as_posix() for d in TOKEN_DIRS)],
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


def fixture_register() -> dict:
    return {"released": [],
            "revisions": [{"revision": 1, "major": 1, "records": None, "summary": "First.\n"},
                          {"revision": 2, "major": 1, "records": None, "summary": "Second.\n"}],
            "capabilities": [{"id": 1, "name": "alpha", "since": None, "retired": None},
                             {"id": 2, "name": "beta", "since": None, "retired": None},
                             {"id": 3, "name": "gamma", "since": 1, "retired": 2}]}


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
    head = REGISTER_HEAD + 'family = "capi-pico"\nreleased_majors = []\n'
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
        ok, detail = refused(lambda stem=stem, bad=bad: read_record(bad, stem, base, catalog), needle)
        arm(f"record: {name} is refused", ok, detail)
    released = dict(base, released=[1])
    ok, detail = refused(lambda: read_record(record_text(release=True), "r", released, catalog),
                         "records as released")
    arm("record: a release of a released major is refused", ok, detail)

    def record(name: str, change: str = "addition", **keys: object) -> dict:
        return read_record(record_text(change, **keys), name, base, catalog)

    arm("assign: no record changes nothing", assign(base, []) == base)
    one = assign(base, [record("one", adds=["delta"])])
    arm("assign: one record is the next revision, its id the next after the retired one",
        one["revisions"][-1]["revision"] == 3 and one["revisions"][-1]["records"] == ["one"]
        and one["capabilities"][-1] == {"id": 4, "name": "delta", "since": 3, "retired": None}, one)
    two = assign(base, [record("a-one", adds=["delta"]), record("b-two", adds=["epsilon"])])
    arm("assign: two records are one revision, ids in record-name order",
        [r["revision"] for r in two["revisions"]] == [1, 2, 3]
        and [(c["id"], c["name"]) for c in two["capabilities"][3:]] == [(4, "delta"), (5, "epsilon")]
        and two["revisions"][-1]["summary"] == "What it does.\n\nWhat it does.\n", two)
    retire = assign(base, [record("r", retires=["beta"])])
    arm("assign: a retire marks the row with the new revision and keeps its id",
        retire["capabilities"][1] == {"id": 2, "name": "beta", "since": None, "retired": 3}, retire)
    unreleased = assign(base, [record("a", "break", reason="why", approved_by="the coordinator"),
                               record("b", "break", reason="why", approved_by="the coordinator")])
    arm("assign: breaks of an unreleased major leave the major", unreleased["revisions"][-1]["major"] == 1)
    moved = assign(released, [read_record(record_text("break", reason="why", approved_by="the coordinator"), "a", released,
                                          catalog)])
    arm("assign: a break of a released major moves it by one", moved["revisions"][-1]["major"] == 2)
    meant = assign(released, [read_record(record_text("meaning", reason="Sends in place.", approved_by="the coordinator"),
                                          "m", released, catalog)])
    arm("assign: a meaning of a released major moves the revision and leaves the major",
        meant["revisions"][-1]["revision"] == 3 and meant["revisions"][-1]["major"] == 1, meant)
    arm("assign: the row keeps the kind, the approval and the reason of a meaning",
        meant["revisions"][-1]["summary"]
        == "What it does.\nA change of meaning, approved by the coordinator: Sends in place.\n",
        meant["revisions"][-1]["summary"])
    mixed = assign(base, [record("a", adds=["delta"]), record("b", "break", reason="why", approved_by="the coordinator")])
    arm("assign: an addition's summary carries no approval line",
        mixed["revisions"][-1]["summary"]
        == "What it does.\n\nWhat it does.\nA change of break, approved by the coordinator: why\n",
        mixed["revisions"][-1]["summary"])
    shipped = assign(base, [record("a", release=True)])
    arm("assign: a release records the major", shipped["released"] == [1]
        and shipped["revisions"][-1]["major"] == 1)
    a_first = assign(assign(base, [record("lane-a", adds=["delta"])]),
                     [read_record(record_text(adds=["epsilon"]), "lane-b",
                                  assign(base, [record("lane-a", adds=["delta"])]), catalog)])
    b_first = assign(assign(base, [record("lane-b", adds=["epsilon"])]),
                     [read_record(record_text(adds=["delta"]), "lane-a",
                                  assign(base, [record("lane-b", adds=["epsilon"])]), catalog)])
    arm("assign: two lanes from one base are numbered in the order they land",
        [(c["id"], c["name"]) for c in a_first["capabilities"][3:]] == [(4, "delta"), (5, "epsilon")]
        and [(c["id"], c["name"]) for c in b_first["capabilities"][3:]] == [(4, "epsilon"), (5, "delta")]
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
    none_retired = generated(dict(base, capabilities=base["capabilities"][:2], released=[1]))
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
            put(REGISTER, text)
            put(CATALOG, CATALOG_FIXTURE.replace('id = "delta"\nabis = ["pico"]', 'id = "delta"\nabis = []')
                .replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]'))
            for path, content in generated(base).items():
                put(path, content)

        def findings() -> list[str]:
            return check(read_fs(root), pending_fs(root), tokens_fs(root), None)

        clean()
        arm("check: a tree as generate writes it passes", findings() == [], findings())
        put(REVISION_RS, files[REVISION_RS].replace("= 2;", "= 3;"))
        arm("check: a generated file edited by hand is refused",
            any("revision_generated.rs" in f for f in findings()), findings())
        clean()
        put(REGISTER, text + "\n")
        arm("check: a register in another form is refused", any("not in the form" in f for f in findings()))
        clean()
        put(CATALOG, CATALOG_FIXTURE)
        arm("check: a catalog capability no id numbers is refused",
            any(f.startswith("delta: a pico capability") for f in findings()), findings())
        put(PENDING / "lane.toml", record_text(adds=["delta", "epsilon"]))
        arm("check: a pending record numbers it, and the generated files may stay as committed",
            findings() == [], findings())
        arm("records: the checkout's records are read as a landing reads them",
            [(r["name"], r["change"], r["adds"]) for r in records_fs(root)]
            == [("lane", "addition", ["delta", "epsilon"])])
        written = generate(root)
        arm("check: generate numbers the record on this tree, and the tree passes",
            written == [p.as_posix() for p in GENERATED] and findings() == []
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
        ("an id gone", dict(base, capabilities=base["capabilities"][:2]), "is gone"),
        ("an id renamed", dict(base, capabilities=[dict(base["capabilities"][0], name="omega")]
                                + base["capabilities"][1:]), "keeps its row"),
        ("a retired mark of a filed revision", dict(base, capabilities=[
            base["capabilities"][0], dict(base["capabilities"][1], retired=2), base["capabilities"][2]]),
         "no new revision"),
        ("a new id past the next free one", dict(grew, capabilities=grew["capabilities"][:3]
                                                  + [dict(grew["capabilities"][3], id=7)]), "next free id"),
        ("a new id with no since", dict(grew, capabilities=grew["capabilities"][:3]
                                         + [dict(grew["capabilities"][3], since=None)]), "no new revision"),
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
    landing_arms(arm, base, text)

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
            files = {REGISTER: text, CATALOG: catalog_text, baseline: "{}\n",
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
        row = file_tree(root, writer)
        filed = read_register((root / REGISTER).read_text(encoding="utf-8"))
        arm("file: the records are one revision, numbered on the tree",
            row == filed["revisions"][-1] and row["revision"] == 3 and row["records"] == ["fix", "lane"]
            and filed["capabilities"][-1] == {"id": 4, "name": "delta", "since": 3, "retired": None}, row)
        arm("file: the generated files are the filed register's",
            all((root / path).read_text(encoding="utf-8") == content
                for path, content in generated(filed).items()))
        arm("file: the token is replaced by the revision",
            (root / door).read_text(encoding="utf-8") == "/// Since revision 3.\n")
        arm("file: the pending records are gone", pending_fs(root) == [])
        approved = "fix: A change of break, approved by the coordinator: why"
        arm("file: the baselines are written once, with the breaks' reasons and approvals",
            reasons == [approved] and (root / baseline).read_text(encoding="utf-8") == '{"revision": 3}\n',
            reasons)
        found = check(read_fs(root), pending_fs(root), tokens_fs(root), text)
        arm("file: the filed tree passes the check and grew from the one before", found == [], found)
        arm("file: a tree with no pending record files nothing",
            file_tree(root, writer) is None and reasons == [approved])

        lay(("lane", record_text(adds=["delta"])))
        held = tree()

        def refusing(at: Path, reason: str | None) -> None:
            (at / baseline).write_text("half written\n", encoding="utf-8")
            (at / BASELINES / "new--target.json").write_text("{}\n", encoding="utf-8")
            raise Refusal("the baseline gate refused")

        try:
            file_tree(root, refusing)
            refused = False
        except Refusal:
            refused = True
        arm("file: a refused filing leaves every file as it was", refused and tree() == held)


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
        for path, content in {REGISTER: text, CATALOG: catalog_text, **generated(base)}.items():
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
                row = file_tree(repo, lambda at, reason: None)
                codes += [git("add", "-A"), git("commit", "-q", "-m", f"filed {lane}")]
                register = read_register((repo / REGISTER).read_text(encoding="utf-8"))
                filed.append((lane, row and row["revision"], register["capabilities"][-1]["id"]))
                findings += check(read_fs(repo), pending_fs(repo), tokens_fs(repo), text)
            return codes, findings, filed

        for order in (["lane-a", "lane-b"], ["lane-b", "lane-a"]):
            codes, findings, filed = land(order)
            arm(f"landing: {' then '.join(order)} merge without a conflict and pass the check",
                codes == [0] * len(codes) and findings == [], (codes, findings))
            arm(f"landing: {' then '.join(order)} take revisions 3 and 4 and ids 4 and 5 in queue order",
                filed == [(order[0], 3, 4), (order[1], 4, 5)], filed)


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
            row = file_tree(ROOT, write_baselines_with_the_gate)
        except (OSError, Refusal) as err:
            print(f"abi_register: REFUSED {err}; every file is as it was", file=sys.stderr)
            return 1
        if row is None:
            print("abi_register: no pending record; nothing to file")
        else:
            print(f"abi_register: filed {', '.join(row['records'])} as revision {row['revision']}, "
                  f"major {row['major']}")
        return 0
    if argv[:1] == ["--check"] and len(argv) <= 2:
        spec = argv[1] if len(argv) == 2 else None
        if spec is not None and not spec.endswith(":"):
            print("abi_register: --check takes ':' (the index) or '<rev>:' (a commit)", file=sys.stderr)
            return 2
        try:
            if spec is None:
                read, names, tokens = read_fs(ROOT), pending_fs(ROOT), tokens_fs(ROOT)
            else:
                read, names, tokens = read_git(spec), pending_git(spec), tokens_git(spec)
        except Refusal as err:
            print(f"abi_register: FAIL {err}", file=sys.stderr)
            return 1
        base_text, compared = merge_base_register("HEAD" if spec in (None, ":") else spec[:-1])
        findings = check(read, names, tokens, base_text)
        print(f"abi_register: {compared}")
        for finding in findings:
            print(f"abi_register: FAIL {finding}", file=sys.stderr)
        if findings:
            return 1
        register = read_register(read(REGISTER))
        last = register["revisions"][-1]
        print(f"abi_register: PASS revision {last['revision']}, major {last['major']}, "
              f"{len(register['capabilities'])} id(s), {len(names)} pending record(s)")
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
