#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4618 (no register item) -- the release proof of the pico C ABI Windows DLL, held to zenoh-pico's
own surface and to the lanes it cites.

    release_proof_ledger_gate.py --check
    release_proof_ledger_gate.py --selftest

## What it holds

The owner's release criteria of 2026-11-23 for the Windows DLL (no_std, no heap after open,
os-host, the one library of the package profile host-peer-ext-admin, and its single-threaded arm
host-peer-ext-admin-st, the release's second library) ask for a run of every zenoh-pico
feature on that DLL and production evidence for every door zenoh-pico does not have.
`docs/release-proof-pico-windows.md` is the ledger of that evidence: for every public function,
build switch, example and test of zenoh-pico at the pin, and every `zext_*` door, the lanes that
run it and whether one of them runs the release form. This gate keeps the ledger from saying more
than the tree does:

* POPULATIONS. The API rows claim every function zenoh-pico's header declares whose name starts
  `z_`, `zp_` or `ze_` (read by `drop_in_header_gate.upstream_functions`, the one reader of that
  header) and every generic macro of `api/macros.h`, each name by the first row one of whose
  `fnmatch` patterns it matches, and every pattern claims a name. The switch rows are exactly the
  `Z_FEATURE_*` switches of zenoh-pico's CMake (`upstream_switch_map.pico_switches`), each with its
  default. The example and test rows are exactly the programs of those directories (the tests'
  with the C++ programs of `tests/cpp`). The door rows
  claim every `zext_*` function `zext.h` declares through the `zext/` headers it includes, and
  `zext_spi.h` beside it (`EXT_APART`), every `#if` arm kept. The test doors of `zext_testing.h`
  are no door of a release (rule H4 of docs/design/zext-conventions.md) and claim no row.
* LANES. Every source file and workflow job a lane names exists, every program pattern matches a
  file, and `release form` is `yes` exactly when the host is Windows, the form `nostd`, the
  profile a release library's (`host-peer-ext-admin` or `host-peer-ext-admin-st`), the library
  `single` and the build `whole` (`RELEASE`). The
  library is what the lane's programs run against: `single`, the one library a release ships;
  `split`, the core and the additional library built apart; `crate`, the Rust crate linked into a
  Rust program (its tests, a fuzz target), which is no C library. The build is how the profile
  reaches it: `whole`, its features with its limits and policies, as `wz_config.py
  --resolve-build` resolves them; `features`, its features alone over the build's default limits
  and policies. Each is a column of its own, so the profile cell names a profile and nothing else.
* STATUSES. `proven`, `observed`, `unproven` and `none` are derived from the cited lanes (a gated
  lane of the release form, one that is not gated, lanes of other forms only, no lane) and a row
  stating another is refused. An instrumented lane (build `instrumented`) is of the release form
  only as the release library's twin: every other column the release form's, and the digest its run
  recorded of its resolved build (`deploy/release_proof_builds.json`) that of the profile's resolved
  build in this tree, so a release build that moved leaves the lane no proof until it runs again.
* PARITY. A criterion of like-for-like parity (the `parity` table) is read against the ceiling rows it
  names, and against lanes of the like-for-like form (`LIKE`: the release's twin or zenoh-pico's
  preset, without std on Windows), never the release form's: it is proven only by a gated lane of that
  form while every row it names is a WIN, so a lane cited over a loss proves nothing. A lane whose
  `gated` is `declared` (its host, conditions and command written, no runner running it yet) proves
  and observes nothing. A lane cited on an API row names one of the row's names in its
  programs (comments removed); a lane cited on an example or test row runs that program.
* GAPS. A row short of `proven` names a work item (`W<nn>`), an `n/a` row gives its reason, every
  cited work item exists and every work item is cited.

An empty population or a missing table fails: a reader that stopped matching reads as a ledger
with nothing to prove, which is the one answer this gate must never give.

Exit 0 when the ledger holds, 1 on a finding, 2 on a usage error.
"""

from __future__ import annotations

import fnmatch
import json
import pathlib
import re
import shutil
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import drop_in_header_gate as dig  # noqa: E402  the one reader of zenoh-pico's header
import upstream_switch_map as usm  # noqa: E402  the one reader of zenoh-pico's switches
import wz_config  # noqa: E402  the declaration, whose rows say which switches Windows' port has not

ROOT = pathlib.Path(__file__).resolve().parents[2]
LEDGER = ROOT / "docs" / "release-proof-pico-windows.md"
PICO = ROOT / "vendor" / "zenoh-pico"
EXT = ROOT / "crates" / "wz-capi-core" / "include" / "zext.h"
# The headers beside zext.h that declare doors a release library exports too, which zext.h does not
# include: the interface the additional doors read the core through (rule H3 of
# docs/design/zext-conventions.md). `zext_testing.h` is not one: its doors are wz's test hooks, which
# no release profile builds and no package ships (rule H4), so the ledger of a release has no row of
# them.
EXT_APART = ("zext_spi.h",)

PUBLIC = re.compile(r"(?:z|zp|ze)_\w+")
MACRO = re.compile(r"^\s*#\s*define\s+((?:z|zp|ze)_\w+)", re.M)
NAME_REF = re.compile(r"\b(?:z|zp|ze)_\w+\b")
BLOCK_COMMENT = re.compile(r"/\*.*?\*/", re.S)
LINE_COMMENT = re.compile(r"//[^\n]*")
EXAMPLE_DIRS = ("examples/unix/c11", "examples/unix/c99", "examples/windows")
TEST_SUFFIXES = (".c", ".py", ".sh")
EXT_PREFIX = "zext_"

MARKER = re.compile(r"^<!-- release-proof: ([a-z]+) -->\s*$")
TICKS = re.compile(r"\x60([^\x60]+)\x60")
ANCHORED = re.compile(r"(\x60[^\x60]+\x60)\s*@\s*\x60[^\x60]*\x60")
LANE_ID = re.compile(r"\bL\d{2}\b")
WORK_ID = re.compile(r"\bW\d{2}\b")
LANE_LIST = re.compile(r"L\d{2}(?:,\s*L\d{2})*")
SEPARATOR = re.compile(r":?-{3,}:?")
NOTHING = "—"

TABLES = {
    "lanes": ("lane", "what runs", "programs", "source", "host", "form", "profile", "library", "build", "gated",
              "release form"),
    "api": ("row", "feature", "names", "lanes", "status", "gap"),
    "switches": ("switch", "pico default", "pico on Windows", "wz", "lanes", "status", "gap"),
    "examples": ("program", "lanes", "status", "gap"),
    "tests": ("program", "kind", "lanes", "status", "gap"),
    "criteria": ("row", "cell", "reading", "lanes", "status", "gap"),
    "parity": ("row", "cell", "reading", "ceiling", "lanes", "status", "gap"),
    "ext": ("row", "feature", "doors", "release DLL", "tests", "fuzz", "sanitizer", "coverage floor", "docs", "gap"),
    "work": ("item", "priority", "what", "estimate", "files"),
}
ROW_KEY = {"api": "row", "criteria": "row", "parity": "row", "ext": "row", "work": "item", "lanes": "lane"}
ROW_SHAPE = {"api": r"A\d{2}", "criteria": r"C\d{2}", "parity": r"C\d{2}", "ext": r"E\d{2}", "work": r"W\d{2}",
             "lanes": r"L\d{2}"}

HOSTS = ("linux", "windows", "macos")
FORMS = ("std", "nostd")
LIBRARIES = ("single", "split", "crate")
BUILDS = ("whole", "features", "instrumented")
# `declared`: a lane written with its host, its conditions and its command that no runner runs yet; it
# proves and observes nothing until it runs.
GATED = ("gate", "observed", "manual", "declared")
# The lane columns that make the release form, each with the one value it reads there.
# A lane runs the release form when every column reads one of its values there: the profile is either
# library a release ships, the release library of each of zenoh-pico's threading arms
# (pico_windows_package.RELEASE_PROFILES, which the selftest holds this to).
RELEASE = {"host": ("windows",), "form": ("nostd",), "profile": ("host-peer-ext-admin", "host-peer-ext-admin-st"),
           "library": ("single",), "build": ("whole",)}
# The lane columns of the like-for-like form a parity row is proven in: the release's twin (zenoh-pico's
# preset with the switches the release turns on, pico_windows_package.LIKE_PROFILE) or zenoh-pico's
# preset itself, built whole without std on Windows as the one library. The release DLL is not like for
# like, so a lane of the release form proves no parity row.
LIKE = {"host": ("windows",), "form": ("nostd",), "profile": ("host-peer-admin", "zenoh-pico"),
        "library": ("single",), "build": ("whole",)}
# An instrumented lane is of the release form when it is the release form in every column but the
# build, and its build is the release library's own but for the instrumentation: the record its run
# wrote of the digest of its resolved build (pico_windows_package.build_digest) is the digest of that
# profile's resolved build in this tree. A record that no longer is leaves the lane no proof.
BUILD_RECORDS = pathlib.Path("deploy") / "release_proof_builds.json"
# A ceiling a criterion is read against: such a criterion is a parity row, read from the ceiling's rows.
CEILING_FILE = re.compile(r"(?:^|/)pico_(?:host|perf)_ceiling\w*\.json$")
BUILD_RECORDS_SCHEMA = "wz-release-proof-builds/1"
DERIVED = ("proven", "observed", "unproven", "none")
# A criterion that a release's own refusal proves names the refusal in its reading:
# `release judgement \x60<name>\x60`, each name one of the judgements `pico_windows_package.py --release`
# holds every package to (`RELEASE_JUDGEMENTS`). A name that is not one proves nothing, so its row's
# lanes are read as none, and a judgement no criterion names is a finding: the release proof is red
# the moment its release stops running what a criterion says it runs.
JUDGEMENT = re.compile(r"release judgement \x60([a-z][a-z-]*)\x60")
STATED = ("absent", "n/a")
TEST_KINDS = ("api", "program", "internal", "script")
PRIORITIES = ("P0", "P1", "P2")
EVIDENCE = ("tests", "fuzz", "sanitizer", "coverage floor", "docs")


def cells(line: str) -> list[str]:
    return [c.strip() for c in line.strip().strip("|").split("|")]


def ticks(cell: str) -> list[str]:
    return TICKS.findall(cell)


def paths(cell: str) -> list[str]:
    """The files a cell names: its tokens in backticks, each anchored citation (a path, an at sign
    and a needle, the form upstream_citation_anchor_gate.py resolves against the submodule) read
    as its path alone."""
    return ticks(ANCHORED.sub(lambda m: m.group(1), cell))


def tables(text: str) -> tuple[dict[str, list[dict[str, str]]], list[str]]:
    """Each marked table of the ledger as rows of {column: cell}, and findings."""
    lines = text.splitlines()
    out: dict[str, list[dict[str, str]]] = {}
    findings: list[str] = []
    i = 0
    while i < len(lines):
        match = MARKER.match(lines[i])
        i += 1
        if not match:
            continue
        name = match.group(1)
        block = []
        while i < len(lines) and lines[i].startswith("|"):
            block.append(lines[i])
            i += 1
        if name not in TABLES:
            findings.append(f"a marker names a table this gate does not know: {name}")
            continue
        if name in out:
            findings.append(f"table {name} is marked twice")
            continue
        out[name] = []
        if len(block) < 2 or not all(SEPARATOR.fullmatch(c) for c in cells(block[1])):
            findings.append(f"table {name}: no header and separator line right after its marker")
            continue
        header = tuple(cells(block[0]))
        if header != TABLES[name]:
            findings.append(f"table {name}: columns {list(header)}, expected {list(TABLES[name])}")
            continue
        for line in block[2:]:
            row = cells(line)
            if len(row) != len(header):
                findings.append(f"table {name}: a row of {len(row)} cells where {len(header)} are expected: {line}")
                continue
            out[name].append(dict(zip(header, row)))
    for name in TABLES:
        if name not in out:
            findings.append(f"table {name} is missing (no <!-- release-proof: {name} --> marker)")
        elif not out[name]:
            findings.append(f"table {name} has no row")
    return out, findings


def strip_comments(path: str, text: str) -> str:
    if path.endswith((".c", ".h", ".cpp")):
        return LINE_COMMENT.sub(" ", BLOCK_COMMENT.sub(" ", text))
    return text


def lane_list(cell: str, where: str, findings: list[str]) -> list[str]:
    if cell == NOTHING:
        return []
    if not LANE_LIST.fullmatch(cell):
        findings.append(f"{where}: lanes are {NOTHING} or a comma-separated list of lane ids, not '{cell}'")
        return []
    return LANE_ID.findall(cell)


def build_records(root: pathlib.Path, findings: list[str]) -> dict[str, dict]:
    """The records of the instrumented lanes' builds, by lane (`BUILD_RECORDS`)."""
    path = root / BUILD_RECORDS
    if not path.is_file():
        findings.append(f"{BUILD_RECORDS} is missing")
        return {}
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except ValueError as err:
        findings.append(f"{BUILD_RECORDS} is not JSON: {err}")
        return {}
    if not isinstance(data, dict) or data.get("schema") != BUILD_RECORDS_SCHEMA \
            or not isinstance(data.get("lanes"), dict):
        findings.append(f"{BUILD_RECORDS} is not of schema {BUILD_RECORDS_SCHEMA} with an object of lanes")
        return {}
    records = {}
    for lid, record in data["lanes"].items():
        if not (isinstance(record, dict) and isinstance(record.get("profile"), str)
                and isinstance(record.get("digest"), str)):
            findings.append(f"{BUILD_RECORDS}: {lid} does not state the profile and the digest of its build")
            continue
        records[lid] = record
    return records


def read_lanes(rows: list[dict[str, str]], root: pathlib.Path, findings: list[str],
               build_digest=None) -> dict[str, dict]:
    """The lanes of the ledger. `build_digest` gives the digest of a profile's resolved build in this
    tree, which an instrumented lane's record is held to."""
    lanes: dict[str, dict] = {}
    records = build_records(root, findings)
    for lid in sorted(set(records) - {row["lane"] for row in rows if row["build"] == "instrumented"}):
        findings.append(f"{BUILD_RECORDS}: {lid} is no instrumented lane of the ledger")
    for row in rows:
        lid = row["lane"]
        where = f"lane {lid}"
        for column, allowed in (("host", HOSTS), ("form", FORMS), ("library", LIBRARIES), ("build", BUILDS),
                                ("gated", GATED), ("release form", ("yes", "no"))):
            if row[column] not in allowed:
                findings.append(f"{where}: {column} '{row[column]}' is not one of {', '.join(allowed)}")
        release = all(row[column] in values for column, values in RELEASE.items())
        twin_of_release = row["build"] == "instrumented" and all(
            row[column] in values for column, values in RELEASE.items() if column != "build")
        if twin_of_release:
            record = records.get(lid)
            if record is None:
                why = f"no record of its build in {BUILD_RECORDS}"
            elif record["profile"] != row["profile"]:
                why = f"its build's record is of {record['profile']}, not {row['profile']}"
            elif build_digest is None or record["digest"] != build_digest(row["profile"]):
                why = (f"its build's digest {record['digest'][:12]} is not that of {row['profile']}'s "
                       "resolved build in this tree: run the lane and write its record")
            else:
                why = None
            release = why is None
            if row["release form"] == "yes" and why is not None:
                findings.append(f"{where}: release form 'yes', but {why}")
            elif row["release form"] == "no" and why is None:
                findings.append(f"{where}: release form 'no', but its build is the release library's own "
                                "but for the instrumentation")
        elif (row["release form"] == "yes") != release:
            stated = ", ".join(f"{column} {row[column]}" for column in RELEASE)
            findings.append(f"{where}: release form '{row['release form']}', but {stated} make it "
                            f"{'yes' if release else 'no'}")
        like = all(row[column] in values for column, values in LIKE.items())
        sources = ticks(row["source"])
        if not sources:
            findings.append(f"{where}: names no source")
        for source in sources:
            rel, _, job = source.partition("#")
            path = root / rel
            if not path.is_file():
                findings.append(f"{where}: source {rel} does not exist")
                continue
            if job and not re.search(rf"(?m)^  {re.escape(job)}:\s*$", path.read_text(encoding="utf-8")):
                findings.append(f"{where}: {rel} has no job {job}")
        files: set[str] = set()
        if row["programs"] != NOTHING:
            patterns = paths(row["programs"])
            if not patterns:
                findings.append(f"{where}: programs are {NOTHING} or paths in backticks")
            for pattern in patterns:
                if any(ch in pattern for ch in "*?["):
                    matched = {p.relative_to(root).as_posix() for p in root.glob(pattern) if p.is_file()}
                else:
                    matched = {pattern} if (root / pattern).is_file() else set()
                if not matched:
                    findings.append(f"{where}: program {pattern} matches no file")
                files |= matched
        names: set[str] = set()
        for rel in sorted(files):
            names |= set(NAME_REF.findall(strip_comments(rel, (root / rel).read_text(encoding="utf-8", errors="replace"))))
        lanes[lid] = {"release": release, "like": like, "gated": row["gated"], "files": files, "names": names}
    return lanes


def derived_status(cited: list[str], lanes: dict[str, dict]) -> str:
    release = [lanes[lid] for lid in cited
               if lid in lanes and lanes[lid]["release"] and lanes[lid]["gated"] != "declared"]
    if any(lane["gated"] == "gate" for lane in release):
        return "proven"
    if release:
        return "observed"
    return "unproven" if cited else "none"


def ceiling_reading(cell: str, root: pathlib.Path, where: str, findings: list[str]) -> list[str]:
    """The rows a parity row's ceiling cell names that are no WIN: the cell is a ceiling file in
    backticks followed by the `fnmatch` patterns of its rows, as many files as it reads. A host
    ceiling's case is a WIN locked at `{"verdict": "win"}` (pico_host_ceiling.py), a performance
    table's row holds `{"locked": true}` (`{"held": ..., "debt": ...}`, perf_matrix.py); a ratchet, a
    budget and a row not filled are none."""
    groups: list[tuple[str, list[str]]] = []
    for token in ticks(cell):
        if token.endswith(".json"):
            groups.append((token, []))
        elif groups:
            groups[-1][1].append(token)
        else:
            findings.append(f"{where}: ceiling pattern {token} follows no ceiling file")
    if not groups:
        findings.append(f"{where}: its ceiling names no ceiling file")
    losing: list[str] = []
    for rel, patterns in groups:
        path = root / rel
        if not patterns:
            findings.append(f"{where}: ceiling {rel} names no row")
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as err:
            findings.append(f"{where}: ceiling {rel} cannot be read: {err}")
            continue
        if isinstance(data.get("cases"), dict):
            rows, won = data["cases"], (lambda r: isinstance(r, dict) and r.get("verdict") == "win")
        elif isinstance(data.get("rows"), dict):
            rows, won = data["rows"], (lambda r: isinstance(r, dict) and r.get("held") == {"locked": True})
        else:
            findings.append(f"{where}: ceiling {rel} is no host ceiling (cases) and no performance table (rows)")
            continue
        for pattern in patterns:
            matched = [key for key in rows if fnmatch.fnmatchcase(key, pattern)]
            if not matched:
                findings.append(f"{where}: ceiling pattern {pattern} matches no row of {rel}")
            losing += [f"{rel}:{key}" for key in matched if not won(rows[key])]
    return sorted(set(losing))


def parity_status(cited: list[str], lanes: dict[str, dict], losing: list[str]) -> str:
    """A parity row's status: proven by a gated lane of the like-for-like form whose ceiling rows are
    every one a WIN, observed by such a lane that is not gated; a row that loses anywhere, or is read by
    no lane of that form, is unproven."""
    like = [lanes[lid] for lid in cited if lid in lanes and lanes[lid]["like"] and lanes[lid]["gated"] != "declared"]
    if like and not losing:
        return "proven" if any(lane["gated"] == "gate" for lane in like) else "observed"
    return "unproven" if cited else "none"


def judge_status(where: str, row: dict[str, str], cited: list[str], lanes: dict[str, dict],
                 findings: list[str], want: str | None = None) -> None:
    status, gap = row["status"], row["gap"]
    if status not in DERIVED + STATED:
        findings.append(f"{where}: status '{status}' is not one of {', '.join(DERIVED + STATED)}")
        return
    if status in DERIVED:
        want = derived_status(cited, lanes) if want is None else want
        if status != want:
            findings.append(f"{where}: status {status}, but its lanes make it {want}")
    if status == "proven":
        if gap != NOTHING:
            findings.append(f"{where}: proven, so its gap is {NOTHING}, not '{gap}'")
    elif status == "n/a":
        if gap in ("", NOTHING):
            findings.append(f"{where}: n/a with no reason in its gap")
    elif not WORK_ID.search(gap):
        findings.append(f"{where}: {status} and its gap names no work item")


def claim(rows: list[dict[str, str]], key: str, column: str, population: set[str], what: str,
          findings: list[str]) -> dict[str, set[str]]:
    """Each name of the population to the first row one of whose patterns matches it."""
    patterns = {row[key]: ticks(row[column]) for row in rows}
    claimed: dict[str, set[str]] = {row[key]: set() for row in rows}
    if not population:
        findings.append(f"the population of {what} is empty: its reader stopped matching")
    for name in sorted(population):
        for row in rows:
            if any(fnmatch.fnmatchcase(name, p) for p in patterns[row[key]]):
                claimed[row[key]].add(name)
                break
        else:
            findings.append(f"{what}: {name} is claimed by no row")
    for row in rows:
        if not patterns[row[key]]:
            findings.append(f"{what} {row[key]}: names no pattern")
        for pattern in patterns[row[key]]:
            if not any(fnmatch.fnmatchcase(n, pattern) for n in claimed[row[key]]):
                findings.append(f"{what} {row[key]}: pattern {pattern} claims no name (an earlier row "
                                f"took them, or none is declared)")
    return claimed


def program_rows(rows: list[dict[str, str]], population: set[str], what: str, lanes: dict[str, dict],
                 findings: list[str]) -> set[str]:
    seen: set[str] = set()
    cited_all: set[str] = set()
    for row in rows:
        named = paths(row["program"])
        if len(named) != 1:
            findings.append(f"{what}: a row names {len(named)} programs, not one: {row['program']}")
            continue
        program = named[0]
        where = f"{what} {program}"
        if program in seen:
            findings.append(f"{where}: two rows")
        seen.add(program)
        cited = lane_list(row["lanes"], where, findings)
        cited_all |= set(cited)
        for lid in cited:
            if lid in lanes and lanes[lid]["files"] and program not in lanes[lid]["files"]:
                findings.append(f"{where}: cites {lid}, which does not run it")
        judge_status(where, row, cited, lanes, findings)
        if what == "tests":
            if row["kind"] not in TEST_KINDS:
                findings.append(f"{where}: kind '{row['kind']}' is not one of {', '.join(TEST_KINDS)}")
            elif row["kind"] == "internal" and row["status"] != "n/a":
                findings.append(f"{where}: a test of zenoh-pico's private code reads n/a, not {row['status']}")
    for program in sorted(population - seen):
        findings.append(f"{what}: {program} has no row")
    for program in sorted(seen - population):
        findings.append(f"{what}: {program} is a row and not a program of zenoh-pico at the pin")
    return cited_all


def check(text: str, pops: dict, root: pathlib.Path) -> list[str]:
    """Findings of the ledger `text` against the populations `pops` (api, switches, switch_defaults,
    examples, tests, ext) and the files under `root`."""
    found, findings = tables(text)
    for name, key in ROW_KEY.items():
        ids = [row[key] for row in found.get(name, [])]
        for rid in ids:
            if not re.fullmatch(ROW_SHAPE[name], rid):
                findings.append(f"table {name}: row id '{rid}' is not of the form {ROW_SHAPE[name]}")
        for rid in sorted({r for r in ids if ids.count(r) > 1}):
            findings.append(f"table {name}: {rid} is two rows")
    lanes = read_lanes(found.get("lanes", []), root, findings, pops.get("build_digest"))
    cited_lanes: set[str] = set()

    api_rows = found.get("api", [])
    claimed = claim(api_rows, "row", "names", pops["api"], "the API", findings)
    for row in api_rows:
        where = f"API {row['row']}"
        cited = lane_list(row["lanes"], where, findings)
        cited_lanes |= set(cited)
        for lid in cited:
            if lid in lanes and lanes[lid]["files"] and not claimed.get(row["row"], set()) & lanes[lid]["names"]:
                findings.append(f"{where}: cites {lid}, whose programs name none of its names")
        judge_status(where, row, cited, lanes, findings)

    seen_switches: set[str] = set()
    for row in found.get("switches", []):
        named = ticks(row["switch"])
        switch = named[0] if len(named) == 1 else row["switch"]
        where = f"switch {switch}"
        if switch in seen_switches:
            findings.append(f"{where}: two rows")
        seen_switches.add(switch)
        default = pops["switch_defaults"].get(switch)
        if row["pico default"] not in ("on", "off"):
            findings.append(f"{where}: pico default '{row['pico default']}' is not on or off")
        elif default is not None and (row["pico default"] == "on") != (default == "1"):
            findings.append(f"{where}: pico default {row['pico default']}, but zenoh-pico's CMake sets {default}")
        # The column states the declaration's `upstream_absent_on` of the switch's row: the
        # Windows platforms named there, all of them or none, as the column is one for both widths.
        absent = pops["windows_absent"].get(switch)
        if row["pico on Windows"] not in ("yes", "no"):
            findings.append(f"{where}: pico on Windows '{row['pico on Windows']}' is not yes or no")
        elif absent is not None and absent != pops["windows"]:
            findings.append(f"{where}: the declaration's row names {sorted(absent)} of the Windows "
                            f"platforms {sorted(pops['windows'])} in upstream_absent_on, and the "
                            f"column is one for all of them")
        elif (row["pico on Windows"] == "no") != (absent is not None):
            findings.append(f"{where}: pico on Windows '{row['pico on Windows']}', and the declaration's "
                            f"row {'names' if absent else 'does not name'} the Windows platforms in "
                            f"upstream_absent_on (deploy/wz-config.toml), which the column states")
        elif row["pico on Windows"] == "no" and row["status"] != "n/a":
            findings.append(f"{where}: zenoh-pico has no such feature on Windows, so it reads n/a, not {row['status']}")
        cited = lane_list(row["lanes"], where, findings)
        cited_lanes |= set(cited)
        judge_status(where, row, cited, lanes, findings)
    if not pops["switches"]:
        findings.append("the population of switches is empty: its reader stopped matching")
    for switch in sorted(pops["switches"] - seen_switches):
        findings.append(f"switches: {switch} has no row")
    for switch in sorted(seen_switches - pops["switches"]):
        findings.append(f"switches: {switch} is a row and not a switch of zenoh-pico at the pin")

    cited_lanes |= program_rows(found.get("examples", []), pops["examples"], "examples", lanes, findings)
    cited_lanes |= program_rows(found.get("tests", []), pops["tests"], "tests", lanes, findings)

    named_judgements: set[str] = set()
    for row in found.get("criteria", []):
        where = f"criterion {row['row']}"
        cited = lane_list(row["lanes"], where, findings)
        cited_lanes |= set(cited)
        judgements = JUDGEMENT.findall(row["reading"])
        named_judgements |= set(judgements)
        ceilings = [token for token in ticks(row["cell"] + " " + row["reading"]) if CEILING_FILE.search(token)]
        if ceilings:
            findings.append(f"{where}: it is read against {', '.join(ceilings)}, so it is a row of the parity "
                            "table, which reads that ceiling's rows")
        unrun = [name for name in judgements if name not in pops["judgements"]]
        if unrun and row["status"] != "none":
            findings.append(f"{where}: release judgement {', '.join(unrun)} is not one "
                            "`pico_windows_package.py --release` runs, so no lane proves it")
        judge_status(where, row, [] if unrun else cited, lanes, findings)
    for name in sorted(pops["judgements"] - named_judgements):
        findings.append(f"release judgement {name}, which `pico_windows_package.py --release` runs, "
                        "is named by no criterion")
    criterion_ids = [row["row"] for name in ("criteria", "parity") for row in found.get(name, [])]
    for rid in sorted({r for r in criterion_ids if criterion_ids.count(r) > 1}):
        findings.append(f"criterion {rid} is a row of both the criteria and the parity table")
    for row in found.get("parity", []):
        where = f"criterion {row['row']}"
        cited = lane_list(row["lanes"], where, findings)
        cited_lanes |= set(cited)
        losing = ceiling_reading(row["ceiling"], root, where, findings)
        if losing and row["status"] in ("proven", "observed"):
            findings.append(f"{where}: {len(losing)} of its ceiling rows are no WIN ({', '.join(losing[:3])}"
                            f"{', ...' if len(losing) > 3 else ''}), so no lane proves it")
        judge_status(where, row, cited, lanes, findings, want=parity_status(cited, lanes, losing))

    ext_rows = found.get("ext", [])
    claim(ext_rows, "row", "doors", pops["ext"], "the doors", findings)
    for row in ext_rows:
        where = f"door row {row['row']}"
        carried = row["release DLL"]
        if carried not in ("yes", "no"):
            findings.append(f"{where}: release DLL '{carried}' is not yes or no")
            continue
        if carried == "no":
            if row["gap"] in ("", NOTHING):
                findings.append(f"{where}: not in the release DLL, and its gap gives no reason")
            continue
        for column in EVIDENCE:
            cell = row[column]
            if cell in ("", NOTHING):
                findings.append(f"{where}: carried by the release DLL and its {column} cell is empty")
            elif cell.startswith("none") and not WORK_ID.search(row["gap"]):
                findings.append(f"{where}: {column} reads none and its gap names no work item")
            for token in ticks(cell):
                if "/" in token and not (root / token).exists():
                    findings.append(f"{where}: {column} names {token}, which does not exist")
            cited_lanes |= set(LANE_ID.findall(cell))

    work_rows = found.get("work", [])
    items = {row["item"] for row in work_rows}
    for row in work_rows:
        if row["priority"] not in PRIORITIES:
            findings.append(f"work {row['item']}: priority '{row['priority']}' is not one of {', '.join(PRIORITIES)}")
    cited_work: set[str] = set()
    for name in ("api", "switches", "examples", "tests", "criteria", "parity", "ext"):
        for row in found.get(name, []):
            cited_work |= set(WORK_ID.findall(row["gap"]))
            for cell in row.values():
                for lid in LANE_ID.findall(cell):
                    if lid not in lanes:
                        findings.append(f"table {name}: cites {lid}, which is not a lane")
    for item in sorted(cited_work - items):
        findings.append(f"{item} is cited and is not a work item")
    for item in sorted(items - cited_work):
        findings.append(f"work {item} is cited by no row")
    for lid in sorted(set(lanes) - cited_lanes):
        findings.append(f"lane {lid} is cited by no row")
    return findings


def ext_headers(ext: pathlib.Path, findings: list[str]) -> list[pathlib.Path]:
    """The headers whose doors the door rows claim: `ext` (`zext.h`) with the `zext/` headers it
    includes, and each header of `EXT_APART` beside it; one of those missing is a finding, not a
    header with no doors."""
    apart = [ext.parent / name for name in EXT_APART]
    findings += [f"{path}: a header of doors a release library exports is missing"
                 for path in apart if not path.is_file()]
    return [*dig.ext_headers(ext), *(path for path in apart if path.is_file())]


def ext_doors(header: str) -> set[str]:
    """The `zext_*` functions a header declares in any of its `#if` arms: its text with the
    comments removed, read by the drop-in gate's declaration reader."""
    text = LINE_COMMENT.sub(" ", BLOCK_COMMENT.sub(" ", header))
    return {n for n in dig.declared_functions(text)
            if n.startswith(EXT_PREFIX) and not n.endswith(("_fn", "_t"))}


def release_build_digest(profile: str) -> str:
    """The digest of the registered profile `profile`'s resolved build in this tree."""
    import pico_windows_package  # the packager is large; only a reading of the tree needs it
    return pico_windows_package.build_digest(
        pico_windows_package.resolve_profile(wz_config.load_decl(), profile))


def release_judgements() -> set[str]:
    """The names of the judgements `pico_windows_package.py --release` runs."""
    import pico_windows_package  # the packager is large; only a reading of the tree needs it
    return {name for name, _ in pico_windows_package.RELEASE_JUDGEMENTS}


def populations(root: pathlib.Path, pico: pathlib.Path, ext: pathlib.Path) -> tuple[dict, list[str]]:
    findings: list[str] = []
    upstream, more = dig.upstream_functions(pico)
    findings += more
    api = {n for n in upstream if PUBLIC.fullmatch(n) and not n.endswith("_t")}
    macros = pico / "include" / "zenoh-pico" / "api" / "macros.h"
    api |= set(MACRO.findall(macros.read_text(encoding="utf-8")))
    try:
        _, switches = usm.pico_switches(pico)
    except usm.InputError as exc:
        findings.append(str(exc))
        switches = set()
    defaults = usm.cmake_defaults(usm.pico_cmake_text(pico))
    try:
        decl = wz_config.load_decl(root / "deploy" / "wz-config.toml")
    except ValueError as exc:
        findings.append(f"the declaration does not validate, so which switches Windows' port has "
                        f"not is unread: {exc}")
        decl = {"platforms": [], "switches": []}
    windows = {p["id"] for p in decl["platforms"] if p["os"] == "windows"}
    examples = {p.relative_to(root).as_posix() for d in EXAMPLE_DIRS for p in (pico / d).glob("*.c")}
    tests = {p.relative_to(root).as_posix() for p in (pico / "tests").iterdir()
             if p.is_file() and p.suffix in TEST_SUFFIXES}
    tests |= {p.relative_to(root).as_posix() for p in (pico / "tests" / "cpp").glob("*.cpp")}
    return {
        "api": api,
        "switches": {s for s in switches if s.startswith("Z_FEATURE_")},
        "switch_defaults": {k: v for k, v in defaults.items() if k.startswith("Z_FEATURE_")},
        "windows": windows,
        "windows_absent": {row["switch"]: set(row["upstream_absent_on"]) & windows
                           for row in decl["switches"] if row.get("original") == "zenoh-pico"
                           and set(row.get("upstream_absent_on", [])) & windows},
        "examples": examples,
        "tests": tests,
        "ext": ext_doors("\n".join(p.read_text(encoding="utf-8") for p in ext_headers(ext, findings))),
        "judgements": release_judgements(),
        "build_digest": release_build_digest,
    }, findings


def tally(text: str) -> str:
    found, _ = tables(text)
    parts = []
    for name in ("api", "switches", "examples", "tests", "criteria", "parity"):
        counts: dict[str, int] = {}
        for row in found.get(name, []):
            counts[row["status"]] = counts.get(row["status"], 0) + 1
        parts.append(f"{name} " + ", ".join(f"{k} {v}" for k, v in sorted(counts.items())))
    return "; ".join(parts)


def cmd_check() -> int:
    if shutil.which("cc") is None:
        print("  release-proof FAIL: no `cc` on PATH: zenoh-pico's header cannot be preprocessed, and "
              "nothing here was read", file=sys.stderr)
        return 1
    if not LEDGER.is_file():
        print(f"  release-proof FAIL: {LEDGER.relative_to(ROOT)} is missing", file=sys.stderr)
        return 1
    pops, findings = populations(ROOT, PICO, EXT)
    text = LEDGER.read_text(encoding="utf-8")
    findings += check(text, pops, ROOT)
    for finding in findings:
        print(f"  release-proof FAIL: {finding}", file=sys.stderr)
    if findings:
        return 1
    print(f"  release-proof: {LEDGER.relative_to(ROOT)} holds against zenoh-pico at the pin "
          f"({len(pops['api'])} public names, {len(pops['switches'])} switches, {len(pops['examples'])} "
          f"examples, {len(pops['tests'])} tests, {len(pops['ext'])} doors); {tally(text)}")
    return 0


# ---------------------------------------------------------------------------
# selftest
# ---------------------------------------------------------------------------

def fixture_tables() -> dict[str, list[list[str]]]:
    return {
        "lanes": [
            ["L01", "a lane of another form", "\x60t/a.c\x60", "\x60src/x.rs\x60", "linux", "std", "p", "single",
             "features", "gate", "no"],
            ["L02", "the release form", "\x60t/a.c\x60 \x60ex/*.c\x60", "\x60wf.yml#job1\x60", "windows", "nostd",
             "host-peer-ext-admin", "single", "whole", "gate", "yes"],
            ["L03", "a lane of other names", "\x60t/b.c\x60", "\x60src/x.rs\x60", "linux", "std", "p", "crate",
             "features", "observed", "no"],
            ["L06", "the twin", NOTHING, "\x60wf.yml#job1\x60", "windows", "nostd", "host-peer-admin", "single",
             "whole", "gate", "no"],
            ["L07", "the release library instrumented", NOTHING, "\x60src/x.rs\x60", "windows", "nostd",
             "host-peer-ext-admin", "single", "instrumented", "gate", "yes"],
        ],
        "api": [
            ["A01", "put", "\x60z_put\x60 \x60z_put_*\x60", "L01, L02", "proven", NOTHING],
            ["A02", "open", "\x60z_open*\x60", "L01", "unproven", "W01"],
        ],
        "switches": [
            ["\x60Z_FEATURE_X\x60", "on", "yes", "\x60c/x\x60", "L02", "proven", NOTHING],
            ["\x60Z_FEATURE_Y\x60", "off", "no", "n/a", NOTHING, "n/a", "pico's Windows port refuses it"],
        ],
        "examples": [
            ["\x60ex/z_put.c\x60", "L02", "proven", NOTHING],
        ],
        "tests": [
            ["\x60ts/z_api_t.c\x60", "api", NOTHING, "none", "W01"],
            ["\x60ts/z_priv.c\x60", "internal", NOTHING, "n/a", "tests a private module"],
        ],
        "criteria": [
            ["C01", "size", "a reading", "L03", "unproven", "W01"],
            ["C02", "a refusal", "release judgement \x60j-one\x60 of the packager", "L02", "proven", NOTHING],
            ["C04", "a twin's run", "an instrumented build", "L07", "proven", NOTHING],
        ],
        "parity": [
            ["C03", "size", "like for like", "\x60c/host.json\x60 \x60a-*\x60 \x60c/perf.json\x60 \x60t/*\x60", "L06",
             "proven", NOTHING],
        ],
        "ext": [
            ["E01", "f", "\x60zext_a*\x60", "yes", "\x60src/x.rs\x60", "none", "none", "none", "\x60src/x.rs\x60", "W01"],
            ["E02", "g", "\x60zext_b\x60", "no", NOTHING, NOTHING, NOTHING, NOTHING, NOTHING, "not in the release DLL"],
        ],
        "work": [
            ["W01", "P0", "do it", "small", "\x60src/x.rs\x60"],
        ],
    }


def render(tabs: dict[str, list[list[str]]], drop: str | None = None,
           header: tuple[str, list[str]] | None = None) -> str:
    out = ["# fixture", ""]
    for name, rows in tabs.items():
        if name == drop:
            continue
        columns = list(TABLES[name])
        if header is not None and header[0] == name:
            columns = header[1]
        out.append(f"<!-- release-proof: {name} -->")
        out.append("| " + " | ".join(columns) + " |")
        out.append("|" + "|".join("---" for _ in columns) + "|")
        out.extend("| " + " | ".join(row) + " |" for row in rows)
        out.append("")
    return "\n".join(out)


def fixture_pops() -> dict:
    return {
        "api": {"z_put", "z_put_options_default", "z_open", "z_open_options_default"},
        "switches": {"Z_FEATURE_X", "Z_FEATURE_Y"},
        "switch_defaults": {"Z_FEATURE_X": "1", "Z_FEATURE_Y": "0"},
        "windows": {"win-a", "win-b"},
        "windows_absent": {"Z_FEATURE_Y": {"win-a", "win-b"}},
        "examples": {"ex/z_put.c"},
        "tests": {"ts/z_api_t.c", "ts/z_priv.c"},
        "ext": {"zext_a1", "zext_a2", "zext_b"},
        "judgements": {"j-one"},
        "build_digest": lambda profile: f"digest-of-{profile}",
    }


def cmd_selftest() -> int:
    ok = bad = 0

    def expect(name: str, cond: bool, detail: object = "") -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  release-proof selftest FAIL: {name} {detail}", file=sys.stderr)

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        files = {
            "t/a.c": "int main(void) { z_open(0); z_put(0); /* z_sub(0) */ return 0; }\n",
            "t/b.c": "int main(void) { z_sub(0); // z_open(0)\n return 0; }\n",
            "ex/z_put.c": "int main(void) { z_put(0); return 0; }\n",
            "src/x.rs": "// a source\n",
            "wf.yml": "jobs:\n  job1:\n    runs-on: x\n",
            "c/host.json": json.dumps({"cases": {"a-x64": {"verdict": "win"}, "a-x86": {"verdict": "win"},
                                                 "b-x64": {"ratio_at_most": 1.5}}}),
            "c/perf.json": json.dumps({"rows": {"t/1": {"held": {"locked": True}, "debt": None},
                                                "u/1": {"held": {"ratio_at_most": 1.1}, "debt": "debt-x"}}}),
            str(BUILD_RECORDS): json.dumps({"schema": BUILD_RECORDS_SCHEMA, "lanes": {
                "L07": {"profile": "host-peer-ext-admin", "digest": "digest-of-host-peer-ext-admin"}}}),
        }
        for rel, body in files.items():
            (root / rel).parent.mkdir(parents=True, exist_ok=True)
            (root / rel).write_text(body, encoding="utf-8")

        def run(change=None, pops_change=None, drop=None, header=None) -> list[str]:
            tabs = fixture_tables()
            if change is not None:
                change(tabs)
            pops = fixture_pops()
            if pops_change is not None:
                pops_change(pops)
            return check(render(tabs, drop, header), pops, root)

        def has(findings: list[str], needle: str) -> bool:
            return any(needle in f for f in findings)

        clean = run()
        expect("the fixture holds", clean == [], clean)
        import pico_windows_package
        expect("the release form's profiles are the libraries a release ships",
               RELEASE["profile"] == pico_windows_package.RELEASE_PROFILES,
               (RELEASE["profile"], pico_windows_package.RELEASE_PROFILES))
        expect("the judgements read are the ones the packager's --release runs",
               release_judgements() == {name for name, _ in pico_windows_package.RELEASE_JUDGEMENTS},
               release_judgements())

        def unrun(pops: dict) -> None:
            pops["judgements"] = set()

        dropped = run(pops_change=unrun)
        expect("a criterion that names a judgement the release no longer runs is red, and says why",
               has(dropped, "criterion C02: release judgement j-one is not one")
               and has(dropped, "criterion C02: status proven, but its lanes make it none"), dropped)
        honest = run(lambda t: t["criteria"][1].__setitem__(slice(4, 6), ["none", "W01"]), pops_change=unrun)
        expect("that criterion holds once it says none and names its work item", honest == [], honest)
        expect("a judgement the release runs that no criterion names",
               has(run(pops_change=lambda p: p["judgements"].add("j-two")),
                   "release judgement j-two, which"))

        def set_cell(table: str, index: int, column: str, value: str):
            def change(tabs):
                tabs[table][index][list(TABLES[table]).index(column)] = value
            return change

        def add_row(table: str, row: list[str]):
            def change(tabs):
                tabs[table].append(row)
            return change

        losing = run(set_cell("parity", 0, "ceiling", "\x60c/host.json\x60 \x60*-x64\x60"))
        expect("a parity row over a ceiling row that is no WIN is red however its lanes read",
               has(losing, "criterion C03: 1 of its ceiling rows are no WIN (c/host.json:b-x64)")
               and has(losing, "criterion C03: status proven, but its lanes make it unproven"), losing)
        honest = run(lambda t: (set_cell("parity", 0, "ceiling", "\x60c/host.json\x60 \x60*-x64\x60")(t),
                                t["parity"][0].__setitem__(slice(5, 7), ["unproven", "W01"])))
        expect("that row holds once it says unproven and names its work item", honest == [], honest)
        expect("a performance row that is no WIN is a loss too",
               has(run(set_cell("parity", 0, "ceiling", "\x60c/perf.json\x60 \x60*\x60")),
                   "no WIN (c/perf.json:u/1)"))
        declared = run(set_cell("lanes", 3, "gated", "declared"))
        expect("a declared lane of the like-for-like form, its ceiling all WIN, proves nothing",
               has(declared, "criterion C03: status proven, but its lanes make it unproven"), declared)
        cited_alone = run(set_cell("parity", 0, "lanes", "L02"))
        expect("a lane of the release form proves no parity row, its ceiling all WIN or not",
               has(cited_alone, "criterion C03: status proven, but its lanes make it unproven"), cited_alone)
        expect("a parity ceiling pattern that matches no row",
               has(run(set_cell("parity", 0, "ceiling", "\x60c/host.json\x60 \x60z-*\x60")),
                   "pattern z-* matches no row of c/host.json"))
        expect("a parity ceiling that is no file",
               has(run(set_cell("parity", 0, "ceiling", "\x60c/none.json\x60 \x60a-*\x60")),
                   "ceiling c/none.json cannot be read"))
        expect("a criterion of the criteria table read against a ceiling is refused, so no citation proves it",
               has(run(set_cell("criteria", 0, "reading", "rows of \x60deploy/pico_host_ceiling.json\x60")),
                   "criterion C01: it is read against deploy/pico_host_ceiling.json, so it is a row of the parity"))
        expect("a criterion that is a row of both tables",
               has(run(add_row("parity", ["C01", "x", "y", "\x60c/host.json\x60 \x60a-*\x60", "L06", "proven",
                                          NOTHING])), "criterion C01 is a row of both"))

        def moved(pops: dict) -> None:
            pops["build_digest"] = lambda profile: "digest-of-another-build"

        stale = run(pops_change=moved)
        expect("an instrumented lane whose recorded build is not the release build now proves nothing",
               has(stale, "lane L07: release form 'yes', but its build's digest")
               and has(stale, "criterion C04: status proven, but its lanes make it unproven"), stale)
        unrecorded = run(set_cell("lanes", 4, "profile", "host-peer-ext-admin-st"))
        expect("an instrumented lane of another profile than its record's",
               has(unrecorded, "lane L07: release form 'yes', but its build's record is of host-peer-ext-admin"),
               unrecorded)
        expect("an instrumented lane of another form than the release's is no release form, and says no",
               run(lambda t: (set_cell("lanes", 4, "host", "linux")(t), set_cell("lanes", 4, "release form", "no")(t),
                              t["criteria"][2].__setitem__(slice(4, 6), ["unproven", "W01"]))) == [])
        records = root / BUILD_RECORDS
        kept = records.read_text(encoding="utf-8")
        records.write_text(json.dumps({"schema": BUILD_RECORDS_SCHEMA, "lanes": {
            "L07": {"profile": "host-peer-ext-admin", "digest": "digest-of-host-peer-ext-admin"},
            "L01": {"profile": "p", "digest": "d"}}}), encoding="utf-8")
        orphan = run()
        records.unlink()
        missing = run()
        records.write_text(kept, encoding="utf-8")
        expect("a record of a lane that is not instrumented", has(orphan, "L01 is no instrumented lane"), orphan)
        expect("no record file", has(missing, f"{BUILD_RECORDS} is missing")
               and has(missing, "lane L07: release form 'yes', but no record of its build"), missing)
        import pico_host_ceiling
        expect("a host ceiling's WIN is the one pico_host_ceiling.py locks",
               pico_host_ceiling.LOCKED[pico_host_ceiling.TARGET_WIN] == "win")
        expect("the twin of the like-for-like form is the packager's",
               pico_windows_package.LIKE_PROFILE in LIKE["profile"]
               and set(pico_windows_package.PRESETS) <= set(LIKE["profile"]))

        expect("a public name no row claims",
               has(run(pops_change=lambda p: p["api"].add("z_delete")), "z_delete is claimed by no row"))
        expect("a pattern that claims no name",
               has(run(set_cell("api", 1, "names", "\x60z_open*\x60 \x60z_close\x60")), "pattern z_close claims no name"))
        expect("a name an earlier row took leaves the later pattern with nothing",
               has(run(set_cell("api", 0, "names", "\x60z_put\x60 \x60z_put_*\x60 \x60z_open*\x60")),
                   "pattern z_open* claims no name"))
        expect("a stated status its lanes do not make",
               has(run(set_cell("api", 1, "status", "observed")), "its lanes make it unproven"))
        expect("a release lane that is not gated makes a row observed, not proven",
               has(run(set_cell("lanes", 1, "gated", "observed")), "but its lanes make it observed"))
        expect("a lane of the release's single-threaded library is of the release form too",
               not has(run(set_cell("lanes", 1, "profile", "host-peer-ext-admin-st")), "release form"))
        expect("a lane of a profile no release ships is not of the release form",
               has(run(set_cell("lanes", 1, "profile", "host-peer-ext")),
                   "L02: release form 'yes', but host windows, form nostd, profile host-peer-ext, "
                   "library single, build whole make it no"))
        expect("a release form the lane's columns do not make",
               has(run(set_cell("lanes", 0, "release form", "yes")), "make it no"))
        expect("the split form is not the release form, whatever else it shares with it",
               has(run(set_cell("lanes", 1, "library", "split")),
                   "L02: release form 'yes', but host windows, form nostd, profile host-peer-ext-admin, "
                   "library split, build whole make it no"))
        expect("the crate linked into a Rust program is not the release form either",
               has(run(set_cell("lanes", 1, "library", "crate")), "library crate, build whole make it no"))
        expect("the profile's features over the build's default limits and policies are not the release form",
               has(run(set_cell("lanes", 1, "build", "features")), "library single, build features make it no"))
        expect("the release form's own columns make it yes, and a lane of them stating no is refused",
               has(run(set_cell("lanes", 1, "release form", "no")),
                   "L02: release form 'no', but host windows, form nostd, profile host-peer-ext-admin, "
                   "library single, build whole make it yes"))
        expect("a library outside the vocabulary",
               has(run(set_cell("lanes", 1, "library", "dll")), "library 'dll' is not one of single, split, crate"))
        expect("a build outside the vocabulary",
               has(run(set_cell("lanes", 1, "build", "partial")), "build 'partial' is not one of whole, features"))
        expect("a lane whose programs name none of a row's names (comments do not count)",
               has(run(set_cell("api", 1, "lanes", "L01, L03")), "cites L03, whose programs name none"))
        expect("a source that does not exist",
               has(run(set_cell("lanes", 0, "source", "\x60src/nope.rs\x60")), "source src/nope.rs does not exist"))
        expect("a workflow job that does not exist",
               has(run(set_cell("lanes", 1, "source", "\x60wf.yml#job2\x60")), "has no job job2"))
        expect("an anchored program reads as its path, its needle as no program",
               paths("\x60t/a.c\x60 @ \x60int main(\x60 \x60t/b.c\x60") == ["t/a.c", "t/b.c"])
        expect("a program pattern that matches no file",
               has(run(set_cell("lanes", 2, "programs", "\x60t/none.c\x60")), "matches no file"))
        expect("a switch of zenoh-pico with no row",
               has(run(pops_change=lambda p: p["switches"].add("Z_FEATURE_Z")), "Z_FEATURE_Z has no row"))
        expect("a switch row zenoh-pico does not have",
               has(run(pops_change=lambda p: p["switches"].discard("Z_FEATURE_Y")), "Z_FEATURE_Y is a row and not"))
        expect("a switch default that is not zenoh-pico's",
               has(run(set_cell("switches", 0, "pico default", "off")), "but zenoh-pico's CMake sets 1"))
        expect("a switch zenoh-pico refuses on Windows reads n/a",
               has(run(set_cell("switches", 1, "status", "none")), "reads n/a, not none"))
        expect("the column states the declaration's absence on Windows, both ways",
               has(run(set_cell("switches", 1, "pico on Windows", "yes")), "row names the Windows")
               and has(run(pops_change=lambda p: p["windows_absent"].pop("Z_FEATURE_Y")),
                       "row does not name the Windows"))
        expect("an absence on one Windows width alone is a finding, the column being one for both",
               has(run(pops_change=lambda p: p["windows_absent"].update(Z_FEATURE_Y={"win-a"})),
                   "column is one for all of them"))
        expect("an example whose cited lane does not run it",
               has(run(set_cell("examples", 0, "lanes", "L01, L02")), "cites L01, which does not run it"))
        expect("an example of zenoh-pico with no row",
               has(run(pops_change=lambda p: p["examples"].add("ex/z_sub.c")), "ex/z_sub.c has no row"))
        expect("a test of private code that does not read n/a",
               has(run(set_cell("tests", 1, "status", "none")), "reads n/a, not none"))
        expect("a test kind outside the vocabulary",
               has(run(set_cell("tests", 0, "kind", "unit")), "kind 'unit'"))
        expect("a gap that names no work item",
               has(run(set_cell("api", 1, "gap", "later")), "names no work item"))
        expect("a proven row with a gap",
               has(run(set_cell("api", 0, "gap", "W01")), "proven, so its gap"))
        expect("an n/a row with no reason",
               has(run(set_cell("tests", 1, "gap", NOTHING)), "n/a with no reason"))
        expect("a work item cited and missing",
               has(run(set_cell("api", 1, "gap", "W09")), "W09 is cited and is not a work item"))
        expect("a work item nobody cites",
               has(run(add_row("work", ["W02", "P1", "x", "y", NOTHING])), "work W02 is cited by no row"))
        expect("a priority outside the vocabulary",
               has(run(set_cell("work", 0, "priority", "high")), "priority 'high'"))
        expect("a lane cited that does not exist",
               has(run(set_cell("criteria", 0, "lanes", "L09")), "cites L09, which is not a lane"))
        expect("a lane no row cites",
               has(run(add_row("lanes", ["L04", "idle", NOTHING, "\x60src/x.rs\x60", "linux", "std", "p", "crate",
                                         "features", "gate", "no"])),
                   "lane L04 is cited by no row"))
        expect("a door no row claims",
               has(run(pops_change=lambda p: p["ext"].add("zext_c")), "zext_c is claimed by no row"))
        expect("a carried door with an empty evidence cell",
               has(run(set_cell("ext", 0, "docs", NOTHING)), "docs cell is empty"))
        expect("a carried door reading none with no work item",
               has(run(set_cell("ext", 0, "gap", "later")), "fuzz reads none and its gap names no work item"))
        expect("a carried door naming a file that does not exist",
               has(run(set_cell("ext", 0, "tests", "\x60src/gone.rs\x60")), "src/gone.rs, which does not exist"))
        expect("a door left out with no reason",
               has(run(set_cell("ext", 1, "gap", NOTHING)), "gives no reason"))
        expect("a row id of the wrong shape",
               has(run(set_cell("api", 1, "row", "B2")), "row id 'B2'"))
        expect("a row id twice",
               has(run(add_row("criteria", ["C01", "x", "y", NOTHING, "none", "W01"])), "C01 is two rows"))
        expect("a table that is missing",
               has(run(drop="work"), "table work is missing"))
        expect("a table with other columns",
               has(run(header=("examples", ["program", "lanes", "state", "gap"])), "table examples: columns"))
        expect("a lanes cell that is not a list of lane ids",
               has(run(set_cell("api", 1, "lanes", "L01 and L03")), "comma-separated list"))
        expect("an empty population fails rather than passing",
               has(run(pops_change=lambda p: p["api"].clear()), "population of the API is empty"))
        expect("the door reader keeps every #if arm and drops comments, function types and types",
               ext_doors("/* zext_old(void); */\nint zext_a(void);\n#if X\nint zext_b(int x);\n#endif\n"
                         "typedef int zext_cb_fn(void *c);\n// zext_c(void);\n")
               == {"zext_a", "zext_b"})
        expect("comments of a C program are not names it calls",
               NAME_REF.findall(strip_comments("p.c", "z_a(); /* z_b() */ // z_c()\n")) == ["z_a"])
        expect("comments of a C++ program are not names it calls either",
               NAME_REF.findall(strip_comments("p.cpp", "z_a(); /* z_b() */ // z_c()\n")) == ["z_a"])
    print(f"  release-proof selftest: {ok}/{ok + bad} arm(s) pass")
    return 1 if bad else 0


def main(argv: list[str]) -> int:
    if argv == ["--check"]:
        return cmd_check()
    if argv == ["--selftest"]:
        return cmd_selftest()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
