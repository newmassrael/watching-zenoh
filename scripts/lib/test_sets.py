#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a test leg is judged by the names its harness lists, and a
layer's tests may only go away by a row that says why.

## The defect

A leg of `scripts/run-ci.sh` asserted a number its author wrote: `_runci_guarded_test C1ay 395
cargo test ...` passed when libtest printed `395 passed`. A test added under the filter turned
the leg red until someone counted again (2026-12-08: twenty in C1ay, six in C1cb, one in C1i in
one repair), and four gates (`count_guard_lint`, `guarded_count_gate`,
`guarded_count_lattice_gate`, `guarded_count_shell`) existed only to find a stale number before
its lane did. The number was never the fact a leg needs: a leg needs every test its command
selects to run and pass, at least one of them, and none to vanish without a reason.

## The verdict of a leg (`verdict`)

The harness says what a command selects. `_runci_guarded_test <label> <command>` runs the command
twice, as `argv` writes it: once listing (`--list` among libtest's arguments) and once running,
both with `--format pretty`, so the names are printed whatever a `-q` after the `--` asked
(libtest's `get_format` lets an explicit format win), and without cargo's own `-q`, which hides
the `Running <target>` line that says which binary a name belongs to. Both outputs are read per
test binary (`Running <target> (<path>)`, `Doc-tests <crate>`), and the leg passes when, in every
binary, the names run are the names listed, none failed, at least one test is listed and at
least one passed. A filter that matches nothing, a binary whose tests all cfg out, a test the run
skipped and a test that failed are each red, named. The names the leg ran are left in the run's
directory of sets (`--sets`), one file a leg.

A name is `<package>|<target>|<test path>`: the package the command names (`-p`, `--package`,
or the directory of `--manifest-path`), else the binary's crate; the target as cargo prints it
(`src/lib.rs`, `tests/x.rs`, `doc`); the test path as libtest lists it.

## The record of a layer, judged outside the lane (`close`, `--pend`, `--file-pending`)

`deploy/test-sets/<layer>.txt` is a row table (`scripts/lib/row_table.py`) of the names each leg
of the layer has run, a row `"<label> :: <name>"`. No lane reads it: a lane's digest keys its
verdict by what it reads, and a record that moves with every landing would make each lane run
again for nothing. When a layer ends, `close` prints the rows its legs ran (`test-sets ran:`) and
a line that closes the block with their count and digest (`test-sets closed:`), and judges
nothing. The judgement is `--pend`'s, over the log of a verification run
(`scripts/verify-once.sh`): every name the record holds under a label that ran this time must be
among the names some leg of the layer ran now, so a test moved from one leg to another has not
gone. A name that has gone is red unless `deploy/test-sets/removed.toml` holds the row
`"<layer> :: <name>" = "<why>"`; a name listed again while its row stands is red too. A label
that did not run this time (a leg its host declined) is not judged, nor a layer whose block the
log holds only part of. The names ran that the record lacks are no failure. `--pend` writes the
grown rows to `deploy/test-sets/pending/` and the gone ones to `pending/gone/`, replacing the
layer's pending files of an earlier run, and the verification run commits them. The landing
queue's `test-sets` action (`--file-pending`), a function of the candidate's tree alone, refuses
a gone row with no removed row, and makes each record its rows and the grown ones less the
names removed.toml lets the layer drop: a union and a difference, so two landings whose pending
files overlap file the same record in either order.

## The count guards are refused (`--check`)

`--check` refuses what the record replaces: a `_runci_guarded_test` given a count before its
command, a libtest summary matched for a number of passed tests in a script or workflow, and the
four retired gates. It also reads the record tables and `removed.toml`. It builds and runs
nothing.

## Timings

A lane that times its pieces prints `test-sets timed: <layer> <tier> <key> <stamp> <seconds>`
(the tier is the class of machine, `[a-z0-9][a-z0-9.-]*`; a key holds no space; the stamp is
ISO 8601 UTC to the second). `--pend` writes them beside the grown names (`pending/times/`),
keyed `<tier>/<key>`, `--file-pending` folds them into `deploy/test-sets/times/<layer>.txt`,
and `--timed <layer> --tier <tier>` prints the record and its pending files folded,
`<key> <seconds rounded up>` a line, for a planner that weighs the keys: a key read on the tier
at its reading, any other scaled from the tier sharing the most keys with it, by the median
ratio over those keys (`--same-tier`: the tier's own readings alone, for a count of shards). The fold keeps every key and, of two values, the
larger, which is the later reading: as with the names, order and repetition do not change it.

Usage:
    test_sets.py argv list|run -- ARGV...
    test_sets.py verdict --list LIST --run RUN --rc N --label L --layer Y --sets DIR -- ARGV...
    test_sets.py close --layer Y --sets DIR
    test_sets.py --pend --log FILE [--log FILE...] --pending DIR
    test_sets.py --file-pending DIR
    test_sets.py --timed LAYER --tier TIER [--same-tier]
    test_sets.py --bootstrap LAYER [--plan]
    test_sets.py --check [--tree :]
    test_sets.py --selftest
"""

from __future__ import annotations

import argparse
import hashlib
import math
import os
import pathlib
import re
import shlex
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import row_table  # noqa: E402
import runci_sandbox  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
RUNCI = "scripts/run-ci.sh"
_DISPATCH = re.compile(r"^run_layer ([A-Za-z0-9]+) ([A-Za-z_][A-Za-z0-9_]*) \|\| overall=1$", re.M)
_SHELL_STOP = {"||", "&&", "|", ";", "&"}
# A library the dispatch script sources by its path from the root.
_SOURCED = re.compile(r"^source (scripts/lib/[A-Za-z0-9_.-]+\.sh)$", re.M)
RECORD_DIR = ROOT / "deploy" / "test-sets"
PENDING_DIR = RECORD_DIR / "pending"
RECORD_HEADER = ("# The names the legs of one layer of scripts/run-ci.sh have run, a row each:",
                 "# \"<leg label> :: <package>|<target>|<test path>\" (scripts/lib/test_sets.py).",
                 "# Filed by the landing queue's test-sets action; a name leaves only by a row of",
                 "# removed.toml.")
REMOVED_HEADER = ("# A test a layer's record names and its legs no longer list: a row",
                  "# \"<layer> :: <package>|<target>|<test path>\" = \"<why it went>\"",
                  "# (scripts/lib/test_sets.py, close).")
SEP = " :: "
RAN = "test-sets ran"
CLOSED = "test-sets closed"
GONE_DIR = "gone"
TIMED = "test-sets timed"
# What a leg of a layer took, the latest reading a key: a row "<key>" = "<stamp> <seconds>", the
# stamp ISO 8601 UTC to the second, so the larger value of two is the later reading.
TIMES_DIR = RECORD_DIR / "times"
TIMES_HEADER = ("# How long each keyed piece of one layer of scripts/run-ci.sh took, the latest reading:",
                "# \"<key>\" = \"<YYYY-MM-DDTHH:MM:SSZ> <seconds>\" (scripts/lib/test_sets.py).",
                "# Filed by the landing queue's test-sets action; read by test_sets.py --timed.")
_STAMP = re.compile(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$")
_SECONDS = re.compile(r"^\d+(?:\.\d+)?$")
# The class of machine a timing was read on: `hosted-<image>` for a hosted runner, `host-<name>`
# for a machine of the fleet. A row's key is `<tier>/<key>`.
_TIER = re.compile(r"^[a-z0-9][a-z0-9.-]*$")
# The modules of the gates the record retires; a script of one of these names under scripts/lib
# is refused.
RETIRED = ("count_guard_lint", "guarded_count_gate", "guarded_count_lattice_gate", "guarded_count_shell")
# The texts a count guard is written in.
GUARDED_FILES = ("scripts/*.sh", "scripts/lib/*.sh", "scripts/lib/*.py", ".github/workflows/*.yml",
                 ".githooks/*")

_RUNNING = re.compile(r"^\s*Running (?:unittests )?(\S.*?) \((.+)\)\s*$")
_DOCTESTS = re.compile(r"^\s*Doc-tests (\S+)\s*$")
_LISTED = re.compile(r"^(.+): (?:test|benchmark)\s*$")
_RAN = re.compile(r"^test (.+?) \.\.\. ")
_FAILED = re.compile(r"^test (.+?) \.\.\. FAILED\s*$")
_SUMMARY = re.compile(r"^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed")
_HASH = re.compile(r"-[0-9a-f]{16}$")
# A count before the command of a guarded test: digits, '+', or a plain variable (an array's
# expansion is a command).
_COUNT_ARG = re.compile(r"""^["']?(?:\+|[0-9]+|\$\{?[A-Za-z_][A-Za-z0-9_]*\}?)["']?$""")
# The shell helper that summed libtest's `passed` counts, retired with the count guards; its name
# is assembled so this file does not hold it.
_SUMMARY_READER_NAME = "_runci_" + "passed_count"
_SUMMARY_READER = re.compile(rf"\b{_SUMMARY_READER_NAME}\b")
_GUARD_CALL = re.compile(r"""_runci_guarded_test\s+("[^"]*"|'[^']*'|\S+)\s+(\S+)""")
# A libtest summary matched for a number of passed tests. In python only a regex's escaped dot is
# a match: an unescaped one is a fixture of libtest's output, which parsers of it test against.
_PASSED_COUNT = re.compile(r"ok\\{0,2}\.\s*(?:\[1-9\]\[0-9\]\*|[0-9]+|\$\{?\w+\}?)\s+passed")
_PASSED_COUNT_PY = re.compile(r"ok\\{1,2}\.\s*(?:\[1-9\]\[0-9\]\*|[0-9]+|\$\{?\w+\}?|\{\w+\})\s+passed")


# ---------------------------------------------------------------------------
# the two commands of a leg
# ---------------------------------------------------------------------------

def leg_argv(argv: list[str], listing: bool) -> list[str]:
    """The command a leg runs to list (`listing`) or to run its tests: `argv` without cargo's own
    `-q` / `--quiet` and with `--format pretty` (and `--list`) among libtest's arguments, after
    its `--`, one added when it has none. A command with no cargo runs a test binary, whose
    every argument is libtest's: the words are added at its end."""
    at = next((i for i, w in enumerate(argv) if pathlib.PurePath(w).name in ("cargo", "cargo.exe")),
              None)
    if at is None:
        return argv + ["--format", "pretty"] + (["--list"] if listing else [])
    end = argv.index("--", at) if "--" in argv[at:] else len(argv)
    cargo = [w for w in argv[at:end] if w not in ("-q", "--quiet")]
    libtest: list[str] = []
    rest = iter(argv[end + 1:])
    for word in rest:
        if word == "--format":
            next(rest, None)
        elif word.startswith("--format=") or word == "--list":
            continue
        else:
            libtest.append(word)
    libtest += ["--format", "pretty"] + (["--list"] if listing else [])
    return argv[:at] + cargo + ["--"] + libtest


# ---------------------------------------------------------------------------
# names
# ---------------------------------------------------------------------------

def escape(text: str) -> str:
    """`text` with the characters a row table's key may not hold written as %XX."""
    out = []
    for ch in text:
        if ch in '%"\\' or ord(ch) < 0x20 or ord(ch) == 0x7F:
            out.append(f"%{ord(ch):02X}")
        else:
            out.append(ch)
    return "".join(out).strip(" ")


def package_of(argv: list[str]) -> str | None:
    """The one package a cargo command names, or None: `-p X`, `-pX`, `--package X`,
    `--package=X`, else the directory of `--manifest-path` when it is not the workspace's."""
    named: list[str] = []
    manifest = None
    i = 0
    while i < len(argv):
        word = argv[i]
        if word == "--":
            break
        value = argv[i + 1] if i + 1 < len(argv) else None
        if word in ("-p", "--package") and value is not None:
            named.append(value)
            i += 1
        elif word.startswith("--package="):
            named.append(word.split("=", 1)[1])
        elif word.startswith("-p") and len(word) > 2 and not word.startswith("--"):
            named.append(word[2:])
        elif word == "--manifest-path" and value is not None:
            manifest = value
            i += 1
        elif word.startswith("--manifest-path="):
            manifest = word.split("=", 1)[1]
        i += 1
    if len(named) == 1:
        return named[0]
    if not named and manifest:
        parent = pathlib.PurePath(manifest).parent.name
        if parent and parent != "crates":
            return parent
    return None


def binary_key(argv: list[str]) -> str:
    """The key of the one binary a command that runs a test binary itself prints for: the file's
    name without its hash, the last word naming a built test binary, else the first path."""
    paths = [w for w in argv if "/" in w and not w.startswith("-")]
    built = [w for w in paths if _HASH.search(pathlib.PurePath(w).name)]
    word = (built or paths or argv[:1] or ["test"])[-1 if built else 0]
    return f"{_HASH.sub('', pathlib.PurePath(word).name)}|bin"


def binaries(text: str, single: str | None = None) -> dict[str, list[str]]:
    """The lines of a cargo test output each binary printed, keyed `<crate>|<target>`: the
    crate the binary's file is named after (its hash taken off) and the target cargo names.
    An output that names no binary is one binary's, keyed `single` when it is given."""
    out: dict[str, list[str]] = {}
    current: list[str] | None = [] if single is not None else None
    if current is not None:
        out[single] = current
    for line in text.splitlines():
        m = _RUNNING.match(line)
        if m:
            if single is not None and out.get(single) is current and not _ran_any(current):
                del out[single]
            stem = _HASH.sub("", pathlib.PurePath(m.group(2).strip()).name.removesuffix(".exe"))
            current = out.setdefault(f"{stem}|{m.group(1).strip()}", [])
            continue
        m = _DOCTESTS.match(line)
        if m:
            if single is not None and out.get(single) is current and not _ran_any(current):
                del out[single]
            current = out.setdefault(f"{m.group(1)}|doc", [])
            continue
        if current is not None:
            current.append(line)
    return out


def _ran_any(lines: list[str]) -> bool:
    return any(_LISTED.match(line) or _RAN.match(line) for line in lines)


def listed(lines: list[str]) -> set[str]:
    return {m.group(1).rstrip() for line in lines if (m := _LISTED.match(line))}


def ran(lines: list[str], names: set[str]) -> tuple[set[str], set[str]]:
    """The listed names a binary's run printed, and the names it printed that no listing holds.
    libtest prints a test's mode after its name (` - should panic`, ` - compile fail`), so a
    printed name is the listed one it starts with followed by ` - `."""
    seen: set[str] = set()
    stray: set[str] = set()
    for line in lines:
        m = _RAN.match(line)
        if not m:
            continue
        name = m.group(1).rstrip()
        while name not in names and " - " in name:
            name = name.rsplit(" - ", 1)[0].rstrip()
        (seen if name in names else stray).add(name)
    return seen, stray


def failed(lines: list[str]) -> set[str]:
    return {m.group(1).rstrip() for line in lines if (m := _FAILED.match(line))}


def summed(text: str) -> tuple[int, int]:
    """The passed and failed tests of every libtest summary in `text`."""
    p = f = 0
    for line in text.splitlines():
        m = _SUMMARY.match(line)
        if m:
            p += int(m.group(1))
            f += int(m.group(2))
    return p, f


# ---------------------------------------------------------------------------
# the verdict of a leg
# ---------------------------------------------------------------------------

def judge(list_text: str, run_text: str, rc: int, argv: list[str]) -> tuple[list[str], list[str]]:
    """The findings of one leg and the names it ran (`<package>|<target>|<test path>`)."""
    findings: list[str] = []
    if rc != 0:
        findings.append(f"the command exited {rc}")
    package = package_of(argv)
    single = None if any(pathlib.PurePath(w).name in ("cargo", "cargo.exe") for w in argv) \
        else binary_key(argv)
    want = {key: listed(lines) for key, lines in binaries(list_text, single).items()}
    got = binaries(run_text, single)
    names: list[str] = []
    for key in sorted(set(want) | set(got)):
        crate, target = key.split("|", 1)
        listed_here = want.get(key)
        if listed_here is None:
            findings.append(f"{key}: the run printed a binary the listing did not")
            continue
        lines = got.get(key)
        if lines is None:
            if listed_here:
                findings.append(f"{key}: listed {len(listed_here)} test(s), and the run never "
                                "started the binary")
            continue
        seen, stray = ran(lines, listed_here)
        for name in sorted(listed_here - seen):
            findings.append(f"{key}: listed and not run: {name}")
        for name in sorted(stray):
            findings.append(f"{key}: run and not listed: {name}")
        for name in sorted(failed(lines)):
            findings.append(f"{key}: failed: {name}")
        names.extend(f"{package or crate}|{target}|{name}" for name in seen)
    if not any(want.values()):
        findings.append("the command lists no test: its filter, features or cfg select nothing")
    p, f = summed(run_text)
    if f:
        findings.append(f"libtest reports {f} failed")
    if any(want.values()) and p == 0:
        findings.append("no test passed: every one listed was ignored")
    return findings, sorted(set(names))


def leg_file(sets: pathlib.Path, layer: str, label: str, argv: list[str]) -> pathlib.Path:
    digest = hashlib.sha256("\0".join([label, *argv]).encode()).hexdigest()[:12]
    slug = re.sub(r"[^A-Za-z0-9_.-]+", "_", label).strip("_")[:60] or "leg"
    return sets / layer / f"{slug}.{digest}.txt"


def write_leg(path: pathlib.Path, label: str, names: list[str]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join([f"# {label}\n", *(f"{n}\n" for n in names)]), encoding="utf-8")


def read_legs(directory: pathlib.Path) -> dict[str, set[str]]:
    """The names each label ran, from the leg files of one layer's directory."""
    out: dict[str, set[str]] = {}
    if not directory.is_dir():
        return out
    for path in sorted(directory.glob("*.txt")):
        lines = path.read_text(encoding="utf-8").splitlines()
        if not lines or not lines[0].startswith("# "):
            continue
        out.setdefault(lines[0][2:], set()).update(line for line in lines[1:] if line)
    return out


# ---------------------------------------------------------------------------
# the record of a layer
# ---------------------------------------------------------------------------

def row_key(label: str, name: str) -> str:
    return f"{escape(label)}{SEP}{escape(name)}"


def record_rows(text: str | None) -> set[str]:
    if text is None:
        return set()
    return {row.key for row in row_table.parse(text).rows}


def render_record(keys: set[str], header: tuple[str, ...] = RECORD_HEADER) -> str:
    return row_table.render(row_table.Table(header, tuple(row_table.Row(k, "") for k in sorted(keys))))


def judge_layer(layer: str, ran: set[str], record: set[str],
                removed: set[str]) -> tuple[list[str], set[str], set[str]]:
    """(findings, grown rows, gone rows) of the rows a layer ran against its record and the names
    removed.toml lets it drop. Only a label that ran is judged: a leg a layer skipped says nothing
    of its tests. A recorded name no leg lists now is gone, red without its removed row; a name
    listed again while its removed row stands is red too, since the fold would drop it."""
    labels = {row.partition(SEP)[0] for row in ran}
    now = {row.partition(SEP)[2] for row in ran}
    findings: list[str] = []
    gone = set()
    for key in sorted(record):
        label, _, name = key.partition(SEP)
        if label not in labels or name in now:
            continue
        gone.add(key)
        if name not in removed:
            findings.append(f"{layer}: {name} (leg {label}) is in deploy/test-sets/{layer}.txt and no "
                            f"leg of the layer lists it now; a row \"{layer}{SEP}{name}\" = \"<why>\" "
                            "in deploy/test-sets/removed.toml says why it went")
    for name in sorted(now & removed):
        findings.append(f"{layer}: {name} is listed again; delete its row from "
                        "deploy/test-sets/removed.toml")
    grown = {row for row in ran - record if row.partition(SEP)[2] not in removed}
    return findings, grown, gone


def _rows_digest(rows: set[str]) -> str:
    return hashlib.sha256("".join(f"{k}\n" for k in sorted(rows)).encode()).hexdigest()[:12]


def ran_lines(layer: str, legs: dict[str, set[str]]) -> str:
    """What a layer prints of the tests its legs ran, a row a line, and the line that closes the
    block with its count and digest, so a reader of a log that lost lines knows it did."""
    rows = {row_key(label, name) for label, names in legs.items() for name in names}
    return ("".join(f"{RAN}: {layer} {key}\n" for key in sorted(rows))
            + f"{CLOSED}: {layer} {len(rows)} {_rows_digest(rows)}\n")


def ran_from_log(text: str) -> tuple[dict[str, set[str]], list[str]]:
    """The rows each layer a log printed (`ran_lines`), the last whole block of each, and a line
    for each layer whose block the log holds only part of (a runner that kept the start and the
    end of a long output and left out its middle)."""
    blocks: dict[str, set[str]] = {}
    open_: dict[str, set[str]] = {}
    cut: set[str] = set()
    ran, closed = f"{RAN}: ", f"{CLOSED}: "
    for line in text.splitlines():
        at = line.find(ran)
        if at >= 0:
            layer, _, key = line[at + len(ran):].rstrip().partition(" ")
            if layer and SEP in key:
                open_.setdefault(layer, set()).add(key)
            continue
        at = line.find(closed)
        if at < 0:
            continue
        layer, count, digest = (line[at + len(closed):].split() + ["", "", ""])[:3]
        rows = open_.pop(layer, set())
        if count == str(len(rows)) and digest == _rows_digest(rows):
            blocks[layer] = rows
            cut.discard(layer)
        else:
            cut.add(layer)
    cut |= set(open_) - set(blocks)
    return blocks, [f"{layer}: the log holds part of the tests the layer ran, so it is not judged; "
                    "read the lane's whole output" for layer in sorted(cut)]
def pending_name(layer: str, rows: set[str]) -> str:
    return f"{layer}.{_rows_digest(rows)}.txt"
def write_pending(directory: pathlib.Path, grown: dict[str, set[str]]) -> list[pathlib.Path]:
    """One pending file a layer, named by its rows, so two runs that grew alike write one file."""
    written = []
    for layer, rows in sorted(grown.items()):
        if not rows:
            continue
        directory.mkdir(parents=True, exist_ok=True)
        path = directory / pending_name(layer, rows)
        path.write_text(render_record(rows), encoding="utf-8")
        written.append(path)
    return written




def write_gone(directory: pathlib.Path, gone: dict[str, set[str]]) -> list[pathlib.Path]:
    """The gone rows of each layer, under `directory/gone/`, as `write_pending` writes grown ones."""
    return write_pending(directory / GONE_DIR, gone)


def removed_names(table: dict[str, str], layer: str) -> set[str]:
    """The names removed.toml's rows let `layer` drop."""
    return {key.partition(SEP)[2] for key in table if key.partition(SEP)[0] == escape(layer)}


def pend_logs(texts: list[str], records: pathlib.Path,
         pending: pathlib.Path) -> tuple[list[str], list[pathlib.Path]]:
    """Judge the rows each layer the logs printed against its record, and write what the landing
    files: the grown rows and the gone ones, a layer's pending files of an earlier run replaced,
    and the timings. (findings, files written)."""
    blocks: dict[str, set[str]] = {}
    findings: list[str] = []
    times: dict[str, dict[str, str]] = {}
    for text in texts:
        got, cut = ran_from_log(text)
        blocks.update(got)
        findings += cut
        for layer, table in times_from_log(text).items():
            times[layer] = fold_times(times.get(layer, {}), table)
    removed_path = records / "removed.toml"
    removed = row_table.parse(removed_path.read_text(encoding="utf-8")).values() \
        if removed_path.is_file() else {}
    grown: dict[str, set[str]] = {}
    gone: dict[str, set[str]] = {}
    for layer, rows in sorted(blocks.items()):
        target = records / f"{layer}.txt"
        record = record_rows(target.read_text(encoding="utf-8")) if target.is_file() else set()
        said, grown[layer], gone[layer] = judge_layer(layer, rows, record, removed_names(removed, layer))
        findings += said
        for old in [*pending.glob(f"{layer}.*.txt"), *(pending / GONE_DIR).glob(f"{layer}.*.txt")]:
            old.unlink()
    written = write_pending(pending, grown) + write_gone(pending, gone)
    return findings, written + write_times_pending(pending / "times", times)
def time_value(value: str) -> bool:
    """Whether `value` is a timing row's value, `<stamp> <seconds>`."""
    stamp, _, seconds = value.partition(" ")
    return bool(_STAMP.match(stamp) and _SECONDS.match(seconds))


def timed_lines(layer: str, tier: str, rows: dict[str, str]) -> str:
    return "".join(f"{TIMED}: {layer} {tier} {key} {value}\n" for key, value in sorted(rows.items()))

def times_from_log(text: str) -> dict[str, dict[str, str]]:
    """The timing rows of each layer a run's log printed (`timed_lines`), keyed `<tier>/<key>`,
    folded."""
    out: dict[str, dict[str, str]] = {}
    prefix = f"{TIMED}: "
    for line in text.splitlines():
        at = line.find(prefix)
        if at < 0:
            continue
        layer, _, rest = line[at + len(prefix):].rstrip().partition(" ")
        tier, _, rest = rest.partition(" ")
        words = rest.rsplit(" ", 2)
        if not layer or not _TIER.match(tier) or len(words) != 3 or not words[0] or " " in words[0]:
            continue
        value = f"{words[1]} {words[2]}"
        if time_value(value):
            out[layer] = fold_times(out.get(layer, {}), {f"{tier}/{words[0]}": value})
    return out

def fold_times(*tables: dict[str, str]) -> dict[str, str]:
    """The keys of every table, each with its largest value: the latest reading. A union and a
    maximum, so the order and the number of tables folded give the same answer."""
    out: dict[str, str] = {}
    for table in tables:
        for key, value in table.items():
            if key not in out or value > out[key]:
                out[key] = value
    return out


def times_rows(text: str | None) -> dict[str, str]:
    return {} if text is None else row_table.parse(text).values()


def render_times(rows: dict[str, str]) -> str:
    return row_table.render(row_table.Table(TIMES_HEADER, tuple(row_table.Row(k, rows[k])
                                                                  for k in sorted(rows))))


def write_times_pending(directory: pathlib.Path,
                        timed: dict[str, dict[str, str]]) -> list[pathlib.Path]:
    """One pending file a layer under `directory`, named by its rows (`write_pending`)."""
    written = []
    for layer, rows in sorted(timed.items()):
        if not rows:
            continue
        directory.mkdir(parents=True, exist_ok=True)
        path = directory / pending_name(layer, {f"{k}={v}" for k, v in rows.items()})
        path.write_text(render_times(rows), encoding="utf-8")
        written.append(path)
    return written


def timed(records: pathlib.Path, layer: str) -> dict[str, dict[str, float]]:
    """The seconds of each key of a layer by the tier it was read on: its times record and pending
    files, folded."""
    texts = [records / "times" / f"{layer}.txt",
             *sorted((records / "pending" / "times").glob(f"{layer}.*.txt"))]
    rows = fold_times(*(times_rows(p.read_text(encoding="utf-8")) for p in texts if p.is_file()))
    out: dict[str, dict[str, float]] = {}
    for row_key, value in rows.items():
        tier, _, key = row_key.partition("/")
        out.setdefault(tier, {})[key] = float(value.partition(" ")[2])
    return out


def ratios(by_tier: dict[str, dict[str, float]], tier: str) -> dict[str, tuple[float, int]]:
    """For each other tier that shares a key with `tier`: how many seconds on `tier` one second
    there is, the median over the shared keys, and how many keys it shares. A tier that shares
    none has no ratio, and nothing of it is used."""
    mine = by_tier.get(tier, {})
    out = {}
    for other, theirs in by_tier.items():
        if other == tier:
            continue
        shared = sorted(mine[k] / theirs[k] for k in mine.keys() & theirs.keys() if theirs[k] > 0)
        if shared:
            mid = len(shared) // 2
            median = shared[mid] if len(shared) % 2 else (shared[mid - 1] + shared[mid]) / 2
            out[other] = (median, len(shared))
    return out


def weights(records: pathlib.Path, layer: str, tier: str, same_tier: bool = False,
            by_tier: dict[str, dict[str, float]] | None = None) -> dict[str, float]:
    """The seconds of each key of a layer on `tier`: its own reading there, and, unless
    `same_tier`, a key `tier` has not read scaled from the tier that shares the most keys with
    `tier` (by name when two share as many) among those that read it (`ratios`)."""
    by_tier = timed(records, layer) if by_tier is None else by_tier
    out = dict(by_tier.get(tier, {}))
    if same_tier:
        return out
    scale = ratios(by_tier, tier)
    order = sorted(scale, key=lambda o: (-scale[o][1], o))
    for other in order:
        for key, seconds in by_tier[other].items():
            out.setdefault(key, seconds * scale[other][0])
    return out

def timed_report(records: pathlib.Path, layer: str, tier: str,
                 same_tier: bool = False) -> tuple[str, str]:
    """`--timed`: a line a key, `<key> <whole seconds, rounded up>`, in key order (`weights`),
    and a line for each ratio it scaled by, for stderr."""
    by_tier = timed(records, layer)
    rows = weights(records, layer, tier, same_tier, by_tier)
    said = "" if same_tier else "".join(
        f"test-sets: {layer}: {other} scaled to {tier} by {r:.3f} over {n} shared key(s)\n"
        for other, (r, n) in sorted(ratios(by_tier, tier).items()))
    return "".join(f"{key} {math.ceil(seconds)}\n" for key, seconds in sorted(rows.items())), said

def file_pending(pending: pathlib.Path, records: pathlib.Path) -> tuple[list[str], list[str]]:
    """File every pending file into its layer's record and delete it: (what it filed, findings).
    A layer's record becomes its rows and the grown ones less the names removed.toml lets it drop,
    a union and a difference, so the order the files are filed in, and how many landings they
    came in, give the same record. A gone row whose name has no removed row is a finding, and then
    nothing is filed."""
    removed_path = records / "removed.toml"
    removed = row_table.parse(removed_path.read_text(encoding="utf-8")).values() \
        if removed_path.is_file() else {}
    grown_files = sorted(pending.glob("*.txt")) if pending.is_dir() else []
    gone_files = sorted((pending / GONE_DIR).glob("*.txt")) if (pending / GONE_DIR).is_dir() else []
    findings = []
    for path in gone_files:
        layer = path.name.rsplit(".", 2)[0]
        let_go = removed_names(removed, layer)
        for key in sorted(record_rows(path.read_text(encoding="utf-8"))):
            name = key.partition(SEP)[2]
            if name not in let_go:
                findings.append(f"{layer}: {name} went (pending/{GONE_DIR}/{path.name}) and "
                                f"deploy/test-sets/removed.toml has no row \"{layer}{SEP}{name}\"")
    if findings:
        return [], findings
    said = []
    grown: dict[str, set[str]] = {}
    for path in grown_files:
        grown.setdefault(path.name.rsplit(".", 2)[0], set()).update(
            record_rows(path.read_text(encoding="utf-8")))
    layers = set(grown) | {p.name.rsplit(".", 2)[0] for p in gone_files}
    for layer in sorted(layers):
        target = records / f"{layer}.txt"
        old = record_rows(target.read_text(encoding="utf-8")) if target.is_file() else set()
        let_go = removed_names(removed, layer)
        new = {row for row in old | grown.get(layer, set()) if row.partition(SEP)[2] not in let_go}
        records.mkdir(parents=True, exist_ok=True)
        target.write_text(render_record(new), encoding="utf-8")
        said.append(f"{layer}: {len(new - old)} name(s) filed, {len(old - new)} let go")
    for path in grown_files + gone_files:
        path.unlink()
    times = pending / "times"
    for path in sorted(times.glob("*.txt")) if times.is_dir() else []:
        layer = path.name.rsplit(".", 2)[0]
        target = records / "times" / f"{layer}.txt"
        old_times = times_rows(target.read_text(encoding="utf-8")) if target.is_file() else {}
        folded = fold_times(old_times, times_rows(path.read_text(encoding="utf-8")))
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(render_times(folded), encoding="utf-8")
        path.unlink()
        said.append(f"{layer}: {sum(old_times.get(k) != v for k, v in folded.items())} timing(s) "
                    f"filed from times/{path.name}")
    return said, findings
def recorded(records: pathlib.Path, layer: str) -> set[str]:
    """The names a layer's record and its pending files hold, less the names removed.toml lets go:
    what the tree says the layer's legs run, read without running them."""
    texts = [records / f"{layer}.txt", *sorted((records / "pending").glob(f"{layer}.*.txt"))]
    names = {key.partition(SEP)[2] for path in texts if path.is_file()
             for key in record_rows(path.read_text(encoding="utf-8"))}
    removed = records / "removed.toml"
    gone = set()
    if removed.is_file():
        gone = {row.key.partition(SEP)[2]
                for row in row_table.parse(removed.read_text(encoding="utf-8")).rows
                if row.key.partition(SEP)[0] == escape(layer)}
    return names - gone


# ---------------------------------------------------------------------------
# --bootstrap: a layer's record from its legs' listings, the layer not run
# ---------------------------------------------------------------------------

def static_words(text: str, lineno: int) -> list[str]:
    """The words of the guarded call that starts at line `lineno` of `text` as written, its
    quotes kept, from `_runci_guarded_test` to the end of its command."""
    lines = text.split("\n")
    logical = ""
    n = lineno - 1
    while n < len(lines):
        line = lines[n].rstrip()
        if line.endswith("\\"):
            logical += line[:-1] + " "
            n += 1
            continue
        logical += line
        break
    try:
        words = shlex.split(logical, posix=False, comments=True)
    except ValueError:
        return []
    if "_runci_guarded_test" not in words:
        return []
    words = words[words.index("_runci_guarded_test") + 1:]
    for i, word in enumerate(words):
        if word in _SHELL_STOP:
            return words[:i]
    return words


def bootstrap_legs(text: str, calls, lister) -> tuple[dict[str, set[str]], list[str]]:
    """The names each label's command lists, and what could not be listed. `calls` are the
    sandbox's (`runci_sandbox.Call`); a call whose words the shell did not assemble faithfully is
    skipped by name. `lister(argv)` returns (exit status, output) of a listing run in crates/."""
    legs: dict[str, set[str]] = {}
    said: list[str] = []
    seen: set[tuple[str, ...]] = set()
    for call in calls:
        if call.kind != "helper" or tuple(call.args) in seen or len(call.args) < 2:
            continue
        seen.add(tuple(call.args))
        label, command = call.args[0], call.args[1:]
        ok, why = runci_sandbox.match_call(static_words(text, call.line), call.args)
        if not ok:
            said.append(f"{RUNCI}:{call.line}: {label}: not listed, {why}; its first run records it")
            continue
        rc, output = lister(leg_argv(command, True))
        if rc != 0:
            said.append(f"{RUNCI}:{call.line}: {label}: the listing exited {rc}")
            continue
        single = None if any(pathlib.PurePath(w).name in ("cargo", "cargo.exe") for w in command) \
            else binary_key(command)
        package = package_of(command)
        names = {f"{package or key.split('|', 1)[0]}|{key.split('|', 1)[1]}|{name}"
                 for key, lines in binaries(output, single).items() for name in listed(lines)}
        if not names:
            said.append(f"{RUNCI}:{call.line}: {label}: the listing names no test")
            continue
        legs.setdefault(label, set()).update(names)
    return legs, said


def lane_function(text: str, layer: str) -> str | None:
    return next((m.group(2) for m in _DISPATCH.finditer(text) if m.group(1) == layer), None)


def list_in_crates(argv: list[str]) -> tuple[int, str]:
    run = subprocess.run(argv, cwd=ROOT / "crates", stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                         text=True, errors="replace", check=False)
    return run.returncode, run.stdout


def bootstrap(layer: str, plan: bool = False) -> int:
    text = (ROOT / RUNCI).read_text(encoding="utf-8")
    fn = lane_function(text, layer)
    if fn is None:
        print(f"test-sets: {RUNCI} dispatches no layer {layer}", file=sys.stderr)
        return 2
    libraries = [ROOT / m.group(1) for m in _SOURCED.finditer(text) if (ROOT / m.group(1)).is_file()]
    calls = runci_sandbox.record_lane(text, runci_sandbox.functions(text), fn, libraries=libraries,
                                      repo_root=ROOT)
    if calls is None:
        print(f"test-sets: the sandbox could not run {fn}", file=sys.stderr)
        return 1
    if plan:
        def lister(argv: list[str]) -> tuple[int, str]:
            print("test-sets: would list: (cd crates && " + shlex.join(argv) + ")")
            return 1, ""
        bootstrap_legs(text, calls, lister)
        return 0
    legs, said = bootstrap_legs(text, calls, list_in_crates)
    for line in said:
        print(f"test-sets: {line}")
    rows = {row_key(label, name) for label, names in legs.items() for name in names}
    rows -= record_rows((RECORD_DIR / f"{layer}.txt").read_text(encoding="utf-8")) \
        if (RECORD_DIR / f"{layer}.txt").is_file() else set()
    for path in write_pending(PENDING_DIR, {layer: rows}):
        print(f"test-sets: pending {path.relative_to(ROOT)} ({len(rows)} name(s))")
    print(f"test-sets: {layer}: {len(legs)} leg label(s) listed, {len(said)} left to the first run")
    return 0


# ---------------------------------------------------------------------------
# --check
# ---------------------------------------------------------------------------

def _code(line: str) -> str:
    """A shell or python line without its comment (a `#` at a word's start)."""
    m = re.search(r"(?:^|\s)#", line)
    return line if m is None else line[:m.start()]


def guard_findings(path: str, text: str) -> list[str]:
    passed_count = _PASSED_COUNT_PY if path.endswith(".py") else _PASSED_COUNT
    out = []
    for n, line in enumerate(text.splitlines(), 1):
        code = _code(line)
        for m in _GUARD_CALL.finditer(code):
            if _COUNT_ARG.match(m.group(2)):
                out.append(f"{path}:{n}: _runci_guarded_test is given a count ({m.group(2)}); the "
                           "leg is judged by the names its harness lists (scripts/lib/test_sets.py)")
        if passed_count.search(code):
            out.append(f"{path}:{n}: a libtest summary is matched for a number of passed tests; run "
                       "the command through _runci_guarded_test, which judges the names it lists")
        if _SUMMARY_READER.search(code):
            out.append(f"{path}:{n}: {_SUMMARY_READER_NAME} read a count out of libtest's summary "
                       "and is retired; run the command through _runci_guarded_test")
    return out


def _table_findings(rel: str, text: str, removed: bool) -> list[str]:
    try:
        table = row_table.parse(text)
    except ValueError as err:
        return [f"{rel}: {err}"]
    out = []
    for row in table.rows:
        if removed and (SEP not in row.key or not row.value.strip()):
            out.append(f"{rel}: the row {row.key!r} names no layer and test, or no reason")
        elif not removed and (SEP not in row.key or row.value):
            out.append(f"{rel}: the row {row.key!r} is not \"<label> :: <name>\" = \"\"")
    return out


def _times_findings(rel: str, text: str) -> list[str]:
    try:
        table = row_table.parse(text)
    except ValueError as err:
        return [f"{rel}: {err}"]

    def keyed(key: str) -> bool:
        tier, slash, rest = key.partition("/")
        return bool(slash and _TIER.match(tier) and rest and " " not in rest)

    return [f"{rel}: the row {row.key!r} is not \"<tier>/<key>\" = \"<YYYY-MM-DDTHH:MM:SSZ> <seconds>\""
            for row in table.rows if not keyed(row.key) or not time_value(row.value)]


RECORD_FILES = ("deploy/test-sets/*.txt", "deploy/test-sets/pending/*.txt",
                "deploy/test-sets/pending/gone/*.txt", "deploy/test-sets/times/*.txt",
                "deploy/test-sets/pending/times/*.txt", "deploy/test-sets/removed.toml")


def _glob(pattern: str) -> re.Pattern[str]:
    """A path pattern whose `*` matches within one directory, as a regex of the whole path."""
    return re.compile(re.escape(pattern).replace(r"\*", "[^/]*") + r"\Z")


_CHECKED = tuple(_glob(p) for p in GUARDED_FILES + RECORD_FILES)


def worktree_texts(root: pathlib.Path) -> dict[str, str]:
    """The checked files of the checkout at `root`, by their path from it."""
    out = {}
    for pattern in GUARDED_FILES + RECORD_FILES:
        for path in root.glob(pattern):
            if path.is_file():
                out[path.relative_to(root).as_posix()] = path.read_text(encoding="utf-8",
                                                                        errors="replace")
    return out


def index_texts(root: pathlib.Path, env: dict[str, str] | None = None) -> dict[str, str]:
    """The checked files as the index of the repository at `root` holds them: what a commit
    carries, read in one `git cat-file --batch`. In a hook the inherited GIT_INDEX_FILE names the
    index being committed (`git commit -- <paths>` builds one of its own)."""
    listed = subprocess.run(["git", "ls-files", "-z", "--cached"], cwd=root, check=True, env=env,
                            stdout=subprocess.PIPE).stdout.decode("utf-8", "replace").split("\0")
    wanted = [p for p in listed if p and any(rx.match(p) for rx in _CHECKED)]
    blob = subprocess.run(["git", "cat-file", "--batch"], cwd=root, check=True, env=env,
                          input="".join(f":{p}\n" for p in wanted).encode(),
                          stdout=subprocess.PIPE).stdout
    out, at = {}, 0
    for path in wanted:
        end = blob.index(b"\n", at)
        head = blob[at:end].split()
        at = end + 1
        if len(head) != 3:
            continue
        size = int(head[2])
        out[path] = blob[at:at + size].decode("utf-8", "replace")
        at += size + 1
    return out


def check(root: pathlib.Path = ROOT, texts: dict[str, str] | None = None) -> list[str]:
    """The findings over the checked files: `texts` (path -> text) when given, else the checkout's."""
    files = worktree_texts(root) if texts is None else texts
    findings = []
    me = f"scripts/lib/{pathlib.Path(__file__).name}"
    guarded = tuple(_glob(p) for p in GUARDED_FILES)
    for rel in sorted(files):
        if rel != me and any(rx.match(rel) for rx in guarded):
            findings += guard_findings(rel, files[rel])
    for name in RETIRED:
        if f"scripts/lib/{name}.py" in files:
            findings.append(f"scripts/lib/{name}.py: a count gate the record retired is back")
    for rel in sorted(files):
        if any(_glob(p).match(rel) for p in ("deploy/test-sets/*.txt", "deploy/test-sets/pending/*.txt",
                                             "deploy/test-sets/pending/gone/*.txt")):
            findings += _table_findings(rel, files[rel], False)
    for rel in sorted(files):
        if rel.startswith(("deploy/test-sets/times/", "deploy/test-sets/pending/times/")):
            findings += _times_findings(rel, files[rel])
    if "deploy/test-sets/removed.toml" in files:
        findings += _table_findings("deploy/test-sets/removed.toml",
                                    files["deploy/test-sets/removed.toml"], True)
    return findings


# ---------------------------------------------------------------------------
# self test
# ---------------------------------------------------------------------------

LIST_OUT = """\
   Compiling wz-x v0.1.0
     Running unittests src/lib.rs (target/debug/deps/wz_x-0123456789abcdef)
a::one: test
a::two: test
a::slow: test

3 tests, 0 benchmarks
     Running tests/e2e.rs (target/debug/deps/e2e-fedcba9876543210)
walks: test
panics: test

2 tests, 0 benchmarks
   Doc-tests wz_x
src/lib.rs - Thing (line 3): test

1 test, 0 benchmarks
"""

RUN_OUT = """\
     Running unittests src/lib.rs (target/debug/deps/wz_x-0123456789abcdef)

running 3 tests
test a::one ... ok
test a::two ... ok
test a::slow ... ignored, takes a minute

test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out
     Running tests/e2e.rs (target/debug/deps/e2e-fedcba9876543210)

running 2 tests
test walks ... printed by the test
ok
test panics - should panic ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
   Doc-tests wz_x

running 1 test
test src/lib.rs - Thing (line 3) - compile fail ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
"""


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, cond: bool, detail: object = "") -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  test-sets selftest FAIL: {name} {detail}", file=sys.stderr)

    expect("the listing drops cargo's quiet and adds the format and --list after the --",
           leg_argv(["env", "A=1", "cargo", "test", "-p", "a", "--quiet", "--", "x", "--format=terse",
                     "-q"], True)
           == ["env", "A=1", "cargo", "test", "-p", "a", "--", "x", "-q", "--format", "pretty",
               "--list"], leg_argv(["env", "A=1", "cargo", "test", "-p", "a", "--quiet", "--", "x"],
                                   True))
    expect("a command with no -- is given one, and the run has no --list",
           leg_argv(["timeout", "600", "/x/bin/cargo", "test", "-q", "--lib", "f"], False)
           == ["timeout", "600", "/x/bin/cargo", "test", "--lib", "f", "--", "--format", "pretty"])
    expect("a test binary run by itself takes the words at its end",
           leg_argv(["sudo", "-E", "target/debug/deps/t-0123456789abcdef", "f", "--ignored"], True)
           == ["sudo", "-E", "target/debug/deps/t-0123456789abcdef", "f", "--ignored", "--format",
               "pretty", "--list"])
    binary = ["sudo", "-E", "target/debug/deps/wz_tap-0123456789abcdef", "live::"]
    findings, names = judge("live::a: test\nlive::b: test\n",
                            "running 2 tests\ntest live::a ... ok\ntest live::b ... ok\n"
                            "test result: ok. 2 passed; 0 failed; 0 ignored\n", 0, binary)
    expect("a binary's own output, which names no binary, is that binary's",
           findings == [] and names == ["wz_tap|bin|live::a", "wz_tap|bin|live::b"], (findings, names))

    argv = ["cargo", "test", "-p", "wz-x", "--", "a::"]
    findings, names = judge(LIST_OUT, RUN_OUT, 0, argv)
    expect("a leg that ran what it listed passes", findings == [], findings)
    expect("its names carry the package, the target and the test path",
           names == ["wz-x|doc|src/lib.rs - Thing (line 3)", "wz-x|src/lib.rs|a::one",
                     "wz-x|src/lib.rs|a::slow", "wz-x|src/lib.rs|a::two",
                     "wz-x|tests/e2e.rs|panics", "wz-x|tests/e2e.rs|walks"], names)
    _, by_crate = judge(LIST_OUT, RUN_OUT, 0, ["cargo", "test", "--workspace"])
    expect("without one named package the binary's crate names it",
           "wz_x|src/lib.rs|a::one" in by_crate and "e2e|tests/e2e.rs|walks" in by_crate, by_crate)
    skipped = RUN_OUT.replace("test a::two ... ok\n", "")
    findings, _ = judge(LIST_OUT, skipped, 0, argv)
    expect("a listed test the run never printed is red",
           any("listed and not run: a::two" in f for f in findings), findings)
    failing = RUN_OUT.replace("test a::two ... ok", "test a::two ... FAILED").replace(
        "2 passed; 0 failed; 1 ignored", "1 passed; 1 failed; 1 ignored")
    findings, _ = judge(LIST_OUT, failing, 101, argv)
    expect("a failed test is red by name and by the exit",
           any("failed: a::two" in f for f in findings) and any("exited 101" in f for f in findings),
           findings)
    head = "     Running unittests src/lib.rs (target/debug/deps/wz_x-0123456789abcdef)\n"
    findings, _ = judge(head + "\n0 tests, 0 benchmarks\n",
                        head + "\nrunning 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; "
                        "0 measured; 9 filtered out\n", 0, argv)
    expect("a command that lists nothing is red though it exits 0",
           any("lists no test" in f for f in findings), findings)
    head = "     Running tests/t.rs (target/debug/deps/t-0123456789abcdef)\n"
    findings, _ = judge(head + "slow: test\n",
                        head + "test slow ... ignored\ntest result: ok. 0 passed; 0 failed; 1 ignored; "
                        "0 measured; 0 filtered out\n", 0, argv)
    expect("a leg whose every test was ignored is red", any("no test passed" in f for f in findings),
           findings)
    stray = RUN_OUT.replace("test a::one ... ok", "test a::one ... ok\ntest a::three ... ok")
    findings, _ = judge(LIST_OUT, stray, 0, argv)
    expect("a test run and not listed is red",
           any("run and not listed: a::three" in f for f in findings), findings)
    findings, _ = judge(LIST_OUT, RUN_OUT.split("   Doc-tests")[0], 0, argv)
    expect("a binary listed and never started is red",
           any("wz_x|doc: listed 1 test(s), and the run never started" in f for f in findings),
           findings)
    expect("the package is read from each spelling cargo takes",
           [package_of(a) for a in (["test", "-p", "a"], ["test", "-pa"], ["test", "--package=a"],
                                     ["test", "--package", "a", "--", "-p", "b"],
                                     ["test", "--manifest-path", "../tools/a/Cargo.toml"],
                                     ["test", "--manifest-path", "Cargo.toml"],
                                     ["test", "-p", "a", "-p", "b"])]
           == ["a", "a", "a", "a", "a", None, None])

    runci = ('layer_x() {\n'
             '    wz_test_args p one\n'
             '    _runci_guarded_test "X $kind" \\\n'
             '        cargo test -p p "${WZ_TEST_ARGS[@]}" -- --ignored || return 1\n'
             '    _runci_guarded_test X2 cargo test -p p --lib "$(f)" || return 1\n'
             '}\n')
    expect("a call's words are read as written, from its label to its command's end",
           static_words(runci, 3) == ['"X $kind"', "cargo", "test", "-p", "p",
                                      '"${WZ_TEST_ARGS[@]}"', "--", "--ignored"],
           static_words(runci, 3))
    expect("an array's expansion stands for any number of words, a variable for one or more",
           runci_sandbox.match_call(static_words(runci, 3),
                                    ["X a", "cargo", "test", "-p", "p", "--test", "it", "files::one::",
                                     "--", "--ignored"])[0]
           and runci_sandbox.match_call(static_words(runci, 3),
                                        ["X a", "cargo", "test", "-p", "p", "--", "--ignored"])[0]
           and not runci_sandbox.match_call(static_words(runci, 3),
                                            ["X ", "cargo", "test", "-p", "p", "--", "--ignored"])[0])

    class Call:
        def __init__(self, line, args):
            self.kind, self.line, self.args = "helper", line, args

    asked: list[list[str]] = []

    def lister(argv: list[str]) -> tuple[int, str]:
        asked.append(argv)
        return 0, ("     Running tests/it/main.rs (target/debug/deps/it-0123456789abcdef)\n"
                   "files::one::a: test\nfiles::one::b: test\n")

    one = ["X a", "cargo", "test", "-p", "p", "--test", "it", "files::one::", "--", "--ignored"]
    legs_, said = bootstrap_legs(runci, [Call(3, one), Call(3, one), Call(5, ["X2", "cargo", "test",
                                                                               "-p", "p", "--lib", ""])],
                                 lister)
    expect("a layer's legs are listed without running them, each command once",
           legs_ == {"X a": {"p|tests/it/main.rs|files::one::a", "p|tests/it/main.rs|files::one::b"}}
           and asked == [leg_argv(one[1:], True)], (legs_, asked))
    expect("a call the shell did not assemble faithfully is left to the first run, by name",
           len(said) == 1 and ":5: X2:" in said[0] and "command substitution" in said[0], said)
    with tempfile.TemporaryDirectory() as scratch:
        records = pathlib.Path(scratch)
        (records / "C1x.txt").write_text(render_record({row_key("l", "p|t|a"), row_key("l", "p|t|b")}))
        write_pending(records / "pending", {"C1x": {row_key("m", "p|t|c")}, "C1y": {row_key("m", "p|t|d")}})
        (records / "removed.toml").write_text(row_table.render(row_table.Table(
            REMOVED_HEADER, (row_table.Row(f"C1x{SEP}p|t|b", "merged into a"),
                             row_table.Row(f"C1y{SEP}p|t|a", "another layer's")))))
        expect("a layer's recorded names are its record and pending files less its removed rows",
               recorded(records, "C1x") == {"p|t|a", "p|t|c"}, recorded(records, "C1x"))

    def rows(legs: dict[str, set[str]]) -> set[str]:
        return {row_key(label, name) for label, names in legs.items() for name in names}

    legs = {"C1x one": {"p|src/lib.rs|a", "p|src/lib.rs|b"}, "C1x two": {"p|tests/t.rs|c"}}
    record = rows(legs)
    findings, grown, gone = judge_layer("C1x", rows(legs), record, set())
    expect("a layer that ran its record passes and grows nothing",
           (findings, grown, gone) == ([], set(), set()), (findings, grown, gone))
    moved = {"C1x one": {"p|src/lib.rs|a"}, "C1x two": {"p|tests/t.rs|c", "p|src/lib.rs|b"}}
    findings, grown, gone = judge_layer("C1x", rows(moved), record, set())
    expect("a test moved to another leg has not gone, and the move is recorded",
           findings == [] and grown == {row_key("C1x two", "p|src/lib.rs|b")} and gone == set(),
           (findings, grown, gone))
    went = {"C1x one": {"p|src/lib.rs|a", "p|src/lib.rs|d"}, "C1x two": {"p|tests/t.rs|c"}}
    findings, grown, gone = judge_layer("C1x", rows(went), record, set())
    expect("a test gone without a row is red, and a new one is grown, not red",
           len(findings) == 1 and "p|src/lib.rs|b" in findings[0]
           and grown == {row_key("C1x one", "p|src/lib.rs|d")}
           and gone == {row_key("C1x one", "p|src/lib.rs|b")}, (findings, grown, gone))
    findings, _, gone = judge_layer("C1x", rows(went), record, {"p|src/lib.rs|b"})
    expect("a removed row lets the test go, and the row still goes to the landing",
           findings == [] and gone == {row_key("C1x one", "p|src/lib.rs|b")}, (findings, gone))
    findings, grown, _ = judge_layer("C1x", rows(legs), record - {row_key("C1x one", "p|src/lib.rs|b")},
                                     {"p|src/lib.rs|b"})
    expect("a removed test listed again is red, and is not grown",
           len(findings) == 1 and "listed again" in findings[0] and grown == set(), (findings, grown))
    findings, _, gone = judge_layer("C1x", rows({"C1x one": {"p|src/lib.rs|a", "p|src/lib.rs|b"}}),
                                    record, set())
    expect("a label that did not run is not judged", (findings, gone) == ([], set()), (findings, gone))
    expect("a name with a quote or a backslash is a key a row table takes",
           record_rows(render_record({row_key("l", 'p|doc|src/a.rs - "x\\y" (line 1)')}))
           == {"l :: p|doc|src/a.rs - %22x%5Cy%22 (line 1)"})

    block = ran_lines("C1x", legs)
    log = "noise\n" + "".join(f"    | {line}\n" for line in block.splitlines()) \
        + ran_lines("C1y", {"m": {"p|t|b"}})
    expect("the rows a layer ran are read back from a log, by layer, whatever leads each line",
           ran_from_log(log) == ({"C1x": rows(legs), "C1y": {row_key("m", "p|t|b")}}, []),
           ran_from_log(log))
    lines = block.splitlines()
    cut_log = "\n".join(lines[:1] + lines[2:]) + "\n" + ran_lines("C1y", {"m": {"p|t|b"}})
    blocks, said = ran_from_log(cut_log + "\n".join(lines[:2]) + "\n")
    expect("a block the log lost a line of, or never closed, is not judged and is named",
           blocks == {"C1y": {row_key("m", "p|t|b")}} and len(said) == 1 and said[0].startswith("C1x:"),
           (blocks, said))
    expect("a later whole block of a layer stands for it",
           ran_from_log(cut_log + block)[0]["C1x"] == rows(legs) and not ran_from_log(cut_log + block)[1])
    with tempfile.TemporaryDirectory() as scratch:
        base = pathlib.Path(scratch)
        records, pending = base / "records", base / "pending"
        records.mkdir()
        (records / "C1x.txt").write_text(render_record(record), encoding="utf-8")
        write_pending(pending, {"C1x": {row_key("old", "p|t|z")}})
        findings, written = pend_logs([ran_lines("C1x", went)], records, pending)
        names = sorted(p.relative_to(pending).as_posix() for p in pending.rglob("*.txt"))
        expect("--pend judges a layer's rows, and writes its grown and gone rows in place of its "
               "earlier pending files",
               len(findings) == 1 and "p|src/lib.rs|b" in findings[0]
               and len(names) == 2 and names[0].startswith("C1x.") and names[1].startswith("gone/C1x.")
               and record_rows((pending / names[0]).read_text()) == {row_key("C1x one", "p|src/lib.rs|d")}
               and record_rows((pending / names[1]).read_text()) == {row_key("C1x one", "p|src/lib.rs|b")}
               and sorted(p.relative_to(pending).as_posix() for p in written) == names, (findings, names))
        said, findings = file_pending(pending, records)
        expect("the landing refuses a gone row with no removed row, and files nothing",
               said == [] and len(findings) == 1 and "p|src/lib.rs|b" in findings[0]
               and record_rows((records / "C1x.txt").read_text()) == record
               and len(list(pending.rglob("*.txt"))) == 2, (said, findings))
        (records / "removed.toml").write_text(row_table.render(row_table.Table(
            REMOVED_HEADER, (row_table.Row(f"C1x{SEP}p|src/lib.rs|b", "merged into a"),))))
        said, findings = file_pending(pending, records)
        expect("with its removed row the landing files the grown row and lets the gone one go",
               findings == [] and record_rows((records / "C1x.txt").read_text())
               == (record | {row_key("C1x one", "p|src/lib.rs|d")}) - {row_key("C1x one", "p|src/lib.rs|b")}
               and not list(pending.rglob("*.txt")), (said, findings))

    with tempfile.TemporaryDirectory() as scratch:
        base = pathlib.Path(scratch)
        start = {row_key("l", "p|t|a")}
        one = {"C1x": {row_key("l", "p|t|b"), row_key("l", "p|t|c")}}
        two = {"C1x": {row_key("l", "p|t|c"), row_key("m", "p|t|d")}, "C1y": {row_key("n", "p|t|e")}}
        results = []
        for n, order in enumerate(((one, two), (two, one), None)):
            records = base / f"r{n}"
            records.mkdir()
            (records / "C1x.txt").write_text(render_record(start), encoding="utf-8")
            left: list[pathlib.Path] = []
            if order is None:
                pend = base / f"p{n}"
                write_pending(pend, one)
                write_pending(pend, two)
                file_pending(pend, records)
                left += pend.glob("*.txt")
            else:
                for m, rows in enumerate(order):
                    pend = base / f"p{n}-{m}"
                    write_pending(pend, rows)
                    file_pending(pend, records)
                    left += pend.glob("*.txt")
            results.append(({p.name: p.read_text(encoding="utf-8") for p in sorted(records.glob("*.txt"))},
                            left))
        expect("two landings' overlapping pending files file the same record in either order, "
               "or in one landing", results[0] == results[1] == results[2]
               and not any(r[1] for r in results), results)
        expect("the filed record is the union",
               record_rows(results[0][0]["C1x.txt"]) == start | one["C1x"] | two["C1x"]
               and record_rows(results[0][0]["C1y.txt"]) == two["C1y"], results[0][0])
        same = base / "same"
        expect("two runs that grew alike write one pending file",
               len({p.name for p in write_pending(same, one) + write_pending(same, one)}) == 1)

    log = ("x test-sets timed: C1cn hosted-ubuntu22 wz-a:population 2026-12-08T10:00:00Z 41.5\n"
           f"{TIMED}: C1cn hosted-ubuntu22 leg-b 2026-12-08T09:00:00Z 7\n"
           f"{TIMED}: C1cn hosted-ubuntu22 leg-b 2026-12-08T11:00:00Z 9\n"
           f"{TIMED}: C1cn host-a leg-b 2026-12-08T11:00:00Z 3\n"
           f"{TIMED}: C1cn Host/A leg-b 2026-12-08T11:00:00Z 3\n"
           f"{TIMED}: C1cn hosted-ubuntu22 leg-c yesterday 3\n"
           f"{TIMED}: C1cn leg-d 2026-12-08T11:00:00Z 3\n")
    expect("timed lines are read from a log by tier, the latest reading a key, a malformed one "
           "dropped", times_from_log(log) == {"C1cn": {
               "hosted-ubuntu22/wz-a:population": "2026-12-08T10:00:00Z 41.5",
               "hosted-ubuntu22/leg-b": "2026-12-08T11:00:00Z 9",
               "host-a/leg-b": "2026-12-08T11:00:00Z 3"}}, times_from_log(log))
    expect("a timed line printed is a timed line read",
           times_from_log(timed_lines("C1cn", "host-a", {"k": "2026-12-08T10:00:00Z 2"}))
           == {"C1cn": {"host-a/k": "2026-12-08T10:00:00Z 2"}})
    with tempfile.TemporaryDirectory() as scratch:
        base = pathlib.Path(scratch)
        early = {"C1cn": {"h/k": "2026-12-08T09:00:00Z 5", "h/j": "2026-12-08T09:00:00Z 2"}}
        late = {"C1cn": {"h/k": "2026-12-08T10:00:00Z 3", "h/m": "2026-12-08T10:00:00Z 1.2"}}
        filed = []
        for n, order in enumerate(((early, late), (late, early), None)):
            records = base / f"t{n}"
            if order is None:
                pend = base / f"tp{n}"
                write_times_pending(pend / "times", early)
                write_times_pending(pend / "times", late)
                file_pending(pend, records)
            else:
                for m, rows in enumerate(order):
                    pend = base / f"tp{n}-{m}"
                    write_times_pending(pend / "times", rows)
                    file_pending(pend, records)
            filed.append((records / "times" / "C1cn.txt").read_text(encoding="utf-8"))
        expect("timings filed in either order, or in one landing, keep the latest reading a key",
               filed[0] == filed[1] == filed[2]
               and times_rows(filed[0]) == {"h/j": "2026-12-08T09:00:00Z 2",
                                            "h/k": "2026-12-08T10:00:00Z 3",
                                            "h/m": "2026-12-08T10:00:00Z 1.2"}, filed)
        write_times_pending(base / "t0" / "pending" / "times",
                            {"C1cn": {"h/j": "2026-12-08T12:00:00Z 8"}})
        expect("a layer's timings are its record and its pending files folded, rounded up when told",
               timed_report(base / "t0", "C1cn", "h") == ("j 8\nk 3\nm 2\n", ""),
               timed_report(base / "t0", "C1cn", "h"))
        stamp = "2026-12-08T10:00:00Z"
        tiers = {"C1cn": {"t/a": f"{stamp} 10", "t/b": f"{stamp} 20", "t/c": f"{stamp} 90",
                          "o/a": f"{stamp} 5", "o/b": f"{stamp} 10", "o/c": f"{stamp} 10",
                          "o/x": f"{stamp} 4", "p/a": f"{stamp} 1", "p/x": f"{stamp} 100",
                          "p/y": f"{stamp} 3", "q/z": f"{stamp} 7"}}
        write_times_pending(base / "t3" / "pending" / "times", tiers)
        rows, said = timed_report(base / "t3", "C1cn", "t")
        expect("a key the tier has not read is scaled from the tier sharing the most keys with it, by "
               "the median ratio; a tier sharing none is not used",
               rows == "a 10\nb 20\nc 90\nx 8\ny 30\n"
               and said == ("test-sets: C1cn: o scaled to t by 2.000 over 3 shared key(s)\n"
                            "test-sets: C1cn: p scaled to t by 10.000 over 1 shared key(s)\n"),
               (rows, said))
        expect("--same-tier weighs the tier's own readings alone",
               timed_report(base / "t3", "C1cn", "t", True) == ("a 10\nb 20\nc 90\n", ""),
               timed_report(base / "t3", "C1cn", "t", True))

    count = "_runci_guarded_test"
    shell = (f'    {count} "C1ay x" 395 \\\n'
             "        cargo test -p a\n"
             f"    {count} C1b + cargo test -p a\n"
             f'    {count} C1c "$expect" cargo test -p a\n'
             f'    {count} C1d "$' + '{wrap[@]}" cargo test -p a\n'
             f"    {count} C1e cargo test -p a -- x\n"
             f"    {count} C1f env A=1 cargo test -p a\n"
             f"    # the old {count} C1g 3 cargo test, in prose\n"
             "    grep -qE '^test result: ok\\. 2 passed' <<<\"$out\"\n"
             "    grep -q '^test result: ok. 1 passed' log\n"
             f"    n=\"$({_SUMMARY_READER_NAME} <<<\"$out\")\"\n")
    found = guard_findings("x.sh", shell)
    expect("a count before the command and a matched number of passed tests are refused",
           [f.split(":")[1] for f in found] == ["1", "3", "4", "9", "10", "11"], found)
    fixture = ('    OUT = "test result: ok. 2 passed; 0 failed"\n'
               "    PAT = r'^test result: ok\\. 2 passed'\n"
               "    PAT = f'^test result: ok\\\\. {n} passed'\n")
    found = guard_findings("x.py", fixture)
    expect("in python a regex is refused and a fixture of libtest's output is not",
           [f.split(":")[1] for f in found] == ["2", "3"], found)
    with tempfile.TemporaryDirectory() as scratch:
        root = pathlib.Path(scratch)
        (root / "scripts" / "lib").mkdir(parents=True)
        (root / "scripts" / "run-ci.sh").write_text(f"{count} C1e cargo test -p a -- x\n")
        expect("a tree with no count guard passes", check(root) == [], check(root))
        (root / "scripts" / "lib" / f"{RETIRED[1]}.py").write_text("")
        (root / "deploy" / "test-sets").mkdir(parents=True)
        (root / "deploy" / "test-sets" / "removed.toml").write_text(
            row_table.render(row_table.Table(REMOVED_HEADER, (row_table.Row(f"C1x{SEP}p|t|a", ""),))))
        found = check(root)
        expect("a retired gate back and a removed row without a reason are refused",
               len(found) == 2 and RETIRED[1] in found[0] and "no reason" in found[1], found)
        (root / "deploy" / "test-sets" / "times").mkdir()
        (root / "deploy" / "test-sets" / "times" / "C1cn.txt").write_text(
            render_times({"h/k": "2026-12-08T10:00:00Z 3", "h/a key": "2026-12-08T10:00:00Z 1",
                          "h/m": "yesterday 4", "n": "2026-12-08T10:00:00Z 2"}))
        found = [f for f in check(root) if f.startswith("deploy/test-sets/times/")]
        expect("the files a commit carries are checked as the checkout's are",
               check(root, worktree_texts(root)) == check(root)
               and check(root, {"scripts/x.sh": "    grep -q 'test result: ok. 3 passed' log\n",
                                "docs/y.sh": "    grep -q 'test result: ok. 3 passed' log\n"})
               == ["scripts/x.sh:1: a libtest summary is matched for a number of passed tests; run "
                   "the command through _runci_guarded_test, which judges the names it lists"],
               check(root, worktree_texts(root)))
        # A hook's GIT_DIR and GIT_INDEX_FILE would aim these at the repository being committed.
        alone = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        git = ["git", "-C", str(root)]
        subprocess.run(git + ["init", "-q"], check=True, env=alone)
        subprocess.run(git + ["add", "-A"], check=True, env=alone)
        (root / "scripts" / "late.sh").write_text("    grep -q 'test result: ok. 3 passed' log\n")
        staged = index_texts(root, alone)
        expect("the index's texts are what is staged, not what the checkout has since",
               "scripts/late.sh" not in staged
               and staged == {k: v for k, v in worktree_texts(root).items() if k != "scripts/late.sh"},
               sorted(staged))
        (root / "scripts" / "late.sh").unlink()
        expect("a timing row whose key has no tier or holds a space, or whose value is not a stamp "
               "and seconds, is refused",
               len(found) == 3 and "'h/a key'" in found[0] and "'h/m'" in found[1]
               and "'n'" in found[2], found)

    print(f"  test-sets selftest: {ok}/{ok + bad} arm(s) pass")
    return 1 if bad else 0


# ---------------------------------------------------------------------------
# main
# ---------------------------------------------------------------------------

def split_command(argv: list[str]) -> tuple[list[str], list[str]]:
    """The options before the first `--` and the command after it."""
    if "--" not in argv:
        return argv, []
    at = argv.index("--")
    return argv[:at], argv[at + 1:]


def main_argv(argv: list[str]) -> int:
    opts, command = split_command(argv)
    if len(opts) != 1 or opts[0] not in ("list", "run") or not command:
        print("test-sets: argv takes list|run -- ARGV...", file=sys.stderr)
        return 2
    words = leg_argv(command, opts[0] == "list")
    sys.stdout.write("".join(f"{w}\0" for w in words))
    return 0


def main_verdict(argv: list[str]) -> int:
    opts, command = split_command(argv)
    p = argparse.ArgumentParser(prog="test_sets.py verdict")
    p.add_argument("--list", type=pathlib.Path, required=True)
    p.add_argument("--run", type=pathlib.Path, required=True)
    p.add_argument("--rc", type=int, required=True)
    p.add_argument("--label", required=True)
    p.add_argument("--layer", required=True)
    p.add_argument("--sets", type=pathlib.Path, required=True)
    p.add_argument("--ran", type=pathlib.Path,
                   help="write the number of the tests the leg ran as listed here")
    args = p.parse_args(opts)
    findings, names = judge(args.list.read_text(encoding="utf-8", errors="replace"),
                            args.run.read_text(encoding="utf-8", errors="replace"), args.rc, command)
    write_leg(leg_file(args.sets, args.layer, args.label, command), args.label, names)
    if args.ran is not None:
        args.ran.write_text(f"{0 if findings else len(names)}\n", encoding="utf-8")
    for line in findings:
        print(f"  {args.label} FAIL: {line}")
    if not findings:
        print(f"  {args.label}: {len(names)} test(s) listed, run and passed")
    return 1 if findings else 0


def main_close(argv: list[str]) -> int:
    p = argparse.ArgumentParser(prog="test_sets.py close")
    p.add_argument("--layer", required=True)
    p.add_argument("--sets", type=pathlib.Path, required=True)
    args = p.parse_args(argv)
    legs = read_legs(args.sets / args.layer)
    if legs:
        sys.stdout.write(ran_lines(args.layer, legs))
    return 0


def main(argv: list[str]) -> int:
    sub = {"argv": main_argv, "verdict": main_verdict, "close": main_close}
    if argv[:1] and argv[0] in sub:
        return sub[argv[0]](argv[1:])
    p = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = p.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--pend", action="store_true")
    mode.add_argument("--file-pending", type=pathlib.Path, metavar="DIR")
    mode.add_argument("--timed", metavar="LAYER",
                      help="print each timed key of LAYER and its seconds on --tier, rounded up")
    mode.add_argument("--bootstrap", metavar="LAYER",
                      help="write a pending record of LAYER from its legs' listings, the layer not run")
    p.add_argument("--plan", action="store_true",
                   help="with --bootstrap: print each leg's listing command and list nothing")
    p.add_argument("--tier", help="with --timed: the class of machine the seconds are of")
    p.add_argument("--same-tier", action="store_true",
                   help="with --timed: only the keys read on --tier, none scaled from another")
    p.add_argument("--tree", choices=[":"],
                   help="with --check: read the files the index holds (what a commit carries)")
    p.add_argument("--log", type=pathlib.Path, action="append", default=[])
    p.add_argument("--pending", type=pathlib.Path)
    args = p.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.pend:
        if not args.log or args.pending is None:
            print("test-sets: --pend takes --log FILE (one or more) and --pending DIR", file=sys.stderr)
            return 2
        findings, written = pend_logs([log.read_text(encoding="utf-8", errors="replace")
                                  for log in args.log], RECORD_DIR, args.pending)
        for path in written:
            print(f"test-sets: pending {path}")
        for line in findings:
            print(f"test-sets: FAIL {line}")
        return 1 if findings else 0
    if args.timed:
        if not args.tier or not _TIER.match(args.tier):
            print("test-sets: --timed takes --tier TIER ([a-z0-9][a-z0-9.-]*)", file=sys.stderr)
            return 2
        rows, said = timed_report(RECORD_DIR, args.timed, args.tier, args.same_tier)
        sys.stderr.write(said)
        sys.stdout.write(rows)
        return 0
    if args.bootstrap:
        return bootstrap(args.bootstrap, plan=args.plan)
    if args.file_pending is not None:
        said, findings = file_pending(args.file_pending, RECORD_DIR)
        for line in said:
            print(f"test-sets: {line}")
        for line in findings:
            print(f"test-sets: FAIL {line}")
        return 1 if findings else 0
    findings = check(ROOT, index_texts(ROOT) if args.tree == ":" else None)
    for line in findings:
        print(f"test-sets: FAIL {line}")
    if findings:
        return 1
    print("test-sets: PASS -- no count guard, and the records are in their form")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
