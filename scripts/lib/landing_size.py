#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the four images a landing is judged by, read at every landing
of main against its first parent (docs/design/size-per-landing.md).

## Why at every landing, against the first parent

The landing queue merges one item at a time, so a step along main's first parents is one landing
and its first parent is main just before it: the base of a landing is a fact of the history. A
reading of a landed change against a base a person picked judged another change's bytes as its own,
and a reading made when someone remembered it came days after the landing. So the postsubmit tier
reads every landing, against its first parent, and keeps the record beside the tip's.

## A reading per tree, a delta per landing

Layer C1ls (`read`) builds the images of one tree and prints them into its log, the only channel
the tier needs (bx hands a kept pass's log back to `bx --checks ci --show-passing` and runs nothing).
The delta of a landing is composed from two such readings (`record`). A reading of one tree is a
function of the lane's digest, so a landing that moves nothing an image is built from shares its
parent's digest and kept reading and is read as no move, with no build.

## The reading

Each image is built by the program its bx product is built with (`size_image.image_argv`) and read
by `size_verdict.Receipt`: its parts, flash (text, rodata, data.rel.ro, data), static RAM (data,
bss), symbols and the fingerprint of the tools that built it. The lane prints, per image, one summary
line (`SUMMARY`) and the whole receipt compressed in lines of at most `CHUNK` characters
(`RECEIPT_LINE`), so the log alone carries what a comparison reads. The DLL is linked on Linux by
the toolchain's own linker; a toolchain without the standard library of its target prints
`UNMEASURED_LINE` for it and no number. A build or receipt that fails is a red of the lane.

## The record

`plan` walks main's first parents back from the tip to the newest landing that has a record, at
most `DEPTH` landings, and to no commit whose tree does not declare the lane; it names each commit
whose reading is needed, one per digest, and whether the clone's store holds a pass there (`show`)
or the lane is to run there (`run`). `scripts/postsubmit.sh` (`keep_sizes`) checks each out and
asks bx for the lane's log. `record` writes, per landing, `<store>/postsubmit/<landing>/size/
<sha256>.json` (`postsubmit.tips_dir`): per image its state, `measured` (flash and RAM of both
sides, each part's move, the symbols that moved most, the capabilities turned on or off),
`unmeasured` (a side has no reading, with why) or `incomparable` (the two were built by different
tools: `size_verdict.unlike`'s lines, never a number); the Change-Ids of the commits the landing
brought; the register's steps it filed (rows of `deploy/size-steps/landed.toml` its parent does not
have) and those whose `change` it carries unfiled. A record is the measurement of the steps whose
change it names: the size register reads it by that change (`records_by_change`,
`size_register_gate.py --measured`) and copies it into no step file.

## Modes

    landing_size.py read [IMAGE ...]      Layer C1ls: build and print the images (all four by
                                          default); exit 1 when one could not be read
    landing_size.py plan --tip T [--depth N] --reads-out F --plan-out P
                                          the landings to record and the readings they need:
                                          F one `<commit> TAB <digest> TAB show|run` a line, P
                                          the plan; prints the lane id; exit 0, or 7 when there
                                          is nothing to record
    landing_size.py record --plan P --logs DIR
                                          each landing of P recorded from the logs
                                          DIR/bx-size-<digest>.log, and printed
    landing_size.py show --landing C      the newest record of a landing; exit 4 when none
    landing_size.py --selftest
"""

from __future__ import annotations

import argparse
import base64
import binascii
import hashlib
import json
import re
import subprocess
import sys
import tempfile
import zlib
from collections.abc import Callable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import git_tree  # noqa: E402  -- git without the variables that locate another repository
import size_image  # noqa: E402  -- how each image is built
import size_verdict  # noqa: E402  -- how a receipt is read and two are compared

ROOT = Path(__file__).resolve().parents[2]
#: The lane that reads the images (scripts/run-ci.sh, scripts/lib/lanes.toml).
LANE = "C1ls"
#: The images, by the names scripts/size-verdict.sh and the register give them, in their order.
IMAGES = (*size_image.IMAGES, size_image.SHIP)
#: The lines of the lane's log: an image's summary, a piece of its receipt, an image not read.
SUMMARY = "landing-size: "
RECEIPT_LINE = "landing-size-receipt: "
UNMEASURED_LINE = "landing-size-unmeasured: "
#: The most characters of a receipt one line of the log carries.
CHUNK = 3000
#: How many landings one run walks back for the newest one recorded.
DEPTH = 8
#: Where a landing's records are kept, under its tip's directory of the postsubmit store.
SIZE_DIR = "size"
SCHEMA = "wz-landing-size/1"
#: How many symbols that grew, and that shrank, a record keeps of an image.
SHOWN = 10
#: Exit codes of `plan` and `show`.
READS, NOTHING, USAGE, NO_RECORD = 0, 7, 2, 4
#: The state of an image in a record.
MEASURED, UNMEASURED, INCOMPARABLE = "measured", "unmeasured", "incomparable"
#: The tree git names for no files, which every repository reads.
EMPTY_TREE = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
_CHANGE_LINE = re.compile(r"^Change-Id: (I[0-9a-f]{40})\s*$", re.M)
_STEP_CHANGE = re.compile(r'^[^:]+:(?P<path>[^:]+):change = "(?P<change>I[0-9a-f]{40})"\s*$')


class Unread(Exception):
    """A plan, a log or a history this cannot read."""


# -- the lane: a reading of one tree -------------------------------------------------------------

def ship_target_absent(root: Path) -> str | None:
    """Why the DLL cannot be linked here, None when it can: the toolchain the tree names holds the
    standard library of the DLL's target."""
    import pico_windows_package  # noqa: E402  (the packager names the target of each width)
    import ship_image  # noqa: E402

    triple = pico_windows_package.ARCHES[ship_image.ARCH][0]
    got = subprocess.run(["rustc", "--print", "target-libdir", "--target", triple], cwd=root,
                         capture_output=True, text=True, check=False)
    if got.returncode != 0:
        return f"rustc names no library directory of {triple}: {(got.stderr or got.stdout).strip()[:200]}"
    where = Path(got.stdout.strip())
    if not where.is_dir():
        return f"the toolchain holds no standard library of {triple} ({where})"
    return None


def receipt_chunks(image: str, text: str) -> list[str]:
    """The lines of the log that carry the receipt `text` of `image`, compressed."""
    data = base64.b64encode(zlib.compress(text.encode("utf-8"), 9)).decode("ascii")
    parts = [data[i:i + CHUNK] for i in range(0, len(data), CHUNK)] or [""]
    return [f"{RECEIPT_LINE}{image} {n}/{len(parts)} {part}" for n, part in enumerate(parts, 1)]


def summary_line(image: str, receipt: size_verdict.Receipt) -> str:
    parts = " ".join(f"{p} {receipt.parts[p]}" for p in size_verdict.PARTS)
    return (f"{SUMMARY}{image} flash {receipt.flash()} ram {receipt.ram()} {parts} "
            f"fingerprint {size_verdict.fingerprint_key(receipt.fingerprint)}")


def read(root: Path, images: list[str], run: Callable[[Path, list[str]], str] = size_image.run_in,
         absent: Callable[[Path], str | None] = ship_target_absent) -> int:
    """Build each of `images` in the tree at `root` and print its reading; 1 when one was not read."""
    failed = []
    for image in images:
        if image == size_image.SHIP:
            why = absent(root)
            if why is not None:
                print(f"{UNMEASURED_LINE}{image} {why}")
                continue
        try:
            out = run(root, size_image.image_argv(image, root))
            text = "".join(f"{line}\n" for line in size_image.receipt_lines(out))
            receipt = size_verdict.Receipt(text, image)
        except (size_image.Unbuilt, size_verdict.Unreadable, OSError) as err:
            print(f"  {LANE} FAIL: {image}: {err}", file=sys.stderr)
            failed.append(image)
            continue
        print(summary_line(image, receipt))
        for line in receipt_chunks(image, text):
            print(line)
    if failed:
        print(f"  {LANE} FAIL: not read: {', '.join(failed)}", file=sys.stderr)
    return 1 if failed else 0


# -- a log: the readings it carries -------------------------------------------------------------

def readings(log: str) -> dict[str, tuple[str, str]]:
    """Each image a log of the lane carries: `("receipt", text)`, `("unmeasured", why)` as the lane
    printed it, or `("unreadable", why)` where the log holds two readings of it that differ."""
    whole: dict[str, list[str]] = {}
    said: dict[str, list[str]] = {}
    open_: dict[str, tuple[int, list[str]]] = {}
    for line in log.splitlines():
        at = line.find(RECEIPT_LINE)
        if at >= 0:
            words = line[at + len(RECEIPT_LINE):].split(" ", 2)
            if len(words) != 3 or not re.fullmatch(r"[0-9]+/[0-9]+", words[1]):
                continue
            image, (n, of), piece = words[0], map(int, words[1].split("/")), words[2].strip()
            if n == 1:
                open_[image] = (of, [])
            held = open_.get(image)
            if held is None or held[0] != of or len(held[1]) != n - 1:
                open_.pop(image, None)
                continue
            held[1].append(piece)
            if n == of:
                del open_[image]
                try:
                    text = zlib.decompress(base64.b64decode("".join(held[1]), validate=True)).decode("utf-8")
                except (binascii.Error, zlib.error, UnicodeDecodeError):
                    continue
                whole.setdefault(image, []).append(text)
            continue
        at = line.find(UNMEASURED_LINE)
        if at >= 0:
            image, _, why = line[at + len(UNMEASURED_LINE):].partition(" ")
            if image:
                said.setdefault(image, []).append(why.strip())
    out: dict[str, tuple[str, str]] = {}
    for image in sorted(set(whole) | set(said)):
        kinds = {("receipt", t) for t in whole.get(image, [])} | {("unmeasured", w) for w in said.get(image, [])}
        if len(kinds) == 1:
            out[image] = kinds.pop()
        else:
            out[image] = ("unreadable", f"the log holds {len(kinds)} readings of {image} that differ")
    return out


# -- a landing: two readings compared -----------------------------------------------------------

def compare_image(image: str, parent: tuple[str, str] | None, landing: tuple[str, str] | None) -> dict:
    """The record of one image of a landing, from the reading of its first parent and its own."""
    receipts = []
    for side, got in (("the parent", parent), ("the landing", landing)):
        if got is None:
            return {"state": UNMEASURED, "why": f"no reading of {image} at {side}"}
        kind, value = got
        if kind != "receipt":
            return {"state": UNMEASURED, "why": f"{image} at {side}: {value}"}
        try:
            receipts.append(size_verdict.Receipt(value, f"{image} at {side}"))
        except size_verdict.Unreadable as err:
            return {"state": UNMEASURED, "why": str(err)}
    base, head = receipts
    differ = size_verdict.unlike(base, head)
    if differ:
        return {"state": INCOMPARABLE, "why": "built by different tools", "lines": differ}
    moved = size_verdict.moved_symbols(base, head)
    out = {
        "state": MEASURED,
        "flash": [base.flash(), head.flash()],
        "ram": [base.ram(), head.ram()],
        "parts": {p: head.parts[p] - base.parts[p] for p in size_verdict.PARTS},
        "grew": [[d, k] for d, k in moved if d > 0][:SHOWN],
        "shrank": [[d, k] for d, k in sorted(moved) if d < 0][:SHOWN],
        "fingerprint": size_verdict.fingerprint_key(head.fingerprint),
    }
    if base.capabilities != head.capabilities:
        out["capabilities"] = {"on": sorted(head.capabilities - base.capabilities),
                               "off": sorted(base.capabilities - head.capabilities)}
    return out


def measured_line(images: dict[str, dict]) -> str | None:
    """The `measured` line of a register step the landing carries: each measured image's flash move."""
    words = [f'"{image}={rec["flash"][1] - rec["flash"][0]:+d}"' for image, rec in images.items()
             if rec.get("state") == MEASURED]
    return f"measured = [{', '.join(words)}]" if words else None


def image_cells(rec: dict) -> dict[str, str]:
    """A record's images as the size register says a step's: each measured image's flash move, and
    the state of one that was not measured."""
    return {image: (f"{one['flash'][1] - one['flash'][0]:+d}" if one.get("state") == MEASURED else one["state"])
            for image, one in rec["images"].items()}


def record_lines(rec: dict) -> list[str]:
    """A record as the tier prints it."""
    lines = [f"{SUMMARY}{rec['landing'][:12]} against its first parent {rec['parent'][:12]}"]
    if rec.get("changes"):
        lines.append(f"  changes: {', '.join(rec['changes'])}")
    for key, said in (("filed", "steps filed"), ("carried", "steps carried, not filed")):
        if rec.get(key):
            lines.append(f"  {said}: {', '.join(rec[key])}")
    for image in IMAGES:
        one = rec["images"].get(image)
        if one is None:
            continue
        if one["state"] != MEASURED:
            lines.append(f"  {image:<6} {one['state']}: {one['why']}")
            lines.extend(f"         {line}"[:200] for line in one.get("lines", []))
            continue
        (fb, fh), (rb, rh) = one["flash"], one["ram"]
        moves = " ".join(f"{p} {one['parts'][p]:+d}" for p in size_verdict.PARTS)
        lines.append(f"  {image:<6} flash {fb} -> {fh} ({fh - fb:+d})  ram {rb} -> {rh} ({rh - rb:+d})  {moves}")
        for key in ("grew", "shrank"):
            if one[key]:
                lines.append(f"         {key}: " + "; ".join(f"{d:+d} {k}" for d, k in one[key][:3])[:180])
        if "capabilities" in one:
            lines.append(f"         capabilities on: {', '.join(one['capabilities']['on']) or '-'}; "
                         f"off: {', '.join(one['capabilities']['off']) or '-'}")
    line = measured_line(rec["images"])
    if line is not None and (rec.get("filed") or rec.get("carried")):
        lines.append(f"  the measurement of its steps, read by their change: {line}")
    return lines


# -- the history: what a landing brought --------------------------------------------------------

def git(root: Path, *words: str, check: bool = True) -> str:
    """What git prints of `words` in the repository at `root`; Unread when it fails and `check`."""
    got = subprocess.run(["git", "-C", str(root), *words], capture_output=True, text=True, check=False,
                         env=git_tree.clean_env())
    if got.returncode != 0 and not check:
        return ""
    if got.returncode != 0:
        raise Unread(f"git {' '.join(words)}: {(got.stderr or got.stdout).strip()[:300]}")
    return got.stdout


def changes(root: Path, parent: str, landing: str) -> list[str]:
    """The Change-Ids of the commits the landing brought, oldest first, each once."""
    out: list[str] = []
    for change in _CHANGE_LINE.findall(git(root, "log", "--reverse", "--format=%B", f"{parent}..{landing}")):
        if change not in out:
            out.append(change)
    return out


def landed_rows(root: Path, rev: str) -> list[tuple[str, str]]:
    """The (step, change) rows of the register's landed file at `rev`; none where it has no file."""
    from wz_config import read_decl_toml  # noqa: E402
    import size_register_gate  # noqa: E402

    text = git(root, "show", f"{rev}:{size_register_gate.LANDED.as_posix()}", check=False)
    if not text:
        return []
    try:
        doc = read_decl_toml(text)
    except ValueError as err:
        raise Unread(f"{size_register_gate.LANDED} at {rev[:12]} does not read: {err}") from err
    return [(str(r.get("step")), str(r.get("change"))) for r in doc.get("landed", []) if isinstance(r, dict)]


def step_changes(root: Path, rev: str) -> dict[str, str]:
    """Each register step at `rev` that names its change, by its id."""
    import size_register_gate  # noqa: E402

    found = git(root, "grep", "-e", "^change = ", rev, "--", size_register_gate.STEPS.as_posix(), check=False)
    out = {}
    for line in found.splitlines():
        m = _STEP_CHANGE.match(line)
        if m:
            out[Path(m.group("path")).stem] = m.group("change")
    return out


def register_facts(root: Path, parent: str, landing: str) -> tuple[list[str], list[str], list[str]]:
    """The Change-Ids the landing brought, the steps it filed, and the steps whose change it
    carries that it did not file."""
    brought = changes(root, parent, landing)
    before = set(landed_rows(root, parent))
    filed = [step for step, change in landed_rows(root, landing) if (step, change) not in before]
    carried = sorted(step for step, change in step_changes(root, landing).items()
                     if change in brought and step not in filed)
    return brought, filed, carried


# -- the store ------------------------------------------------------------------------------------

def records_dir(root: Path, landing: str) -> Path:
    import postsubmit  # noqa: E402

    return postsubmit.tips_dir(root, landing) / SIZE_DIR


def newest(where: Path, landing: str) -> dict | None:
    """The newest sound record of a landing in `where`; one whose bytes do not hash to its name or
    that names another landing is left out."""
    if not where.is_dir():
        return None
    found = []
    for path in sorted(where.glob("*.json")):
        data = path.read_bytes()
        try:
            rec = json.loads(data)
        except ValueError:
            continue
        if isinstance(rec, dict) and hashlib.sha256(data).hexdigest() == path.stem and rec.get("landing") == landing:
            found.append(rec)
    found.sort(key=lambda r: int(r.get("recorded_ns") or 0))
    return found[-1] if found else None


def record_bytes(where: Path, rec: dict) -> tuple[Path, bytes]:
    """Where a record is kept in `where`, by the digest of its bytes, and those bytes (the store's
    encoding of a record, `gate_ledger.encode`)."""
    import gate_ledger  # noqa: E402

    data = gate_ledger.encode(rec)
    return where / f"{hashlib.sha256(data).hexdigest()}.json", data


def by_change(records: list[dict]) -> dict[str, dict]:
    """The record of the landing that brought each Change-Id, the newest where two name one."""
    out: dict[str, dict] = {}
    for rec in sorted(records, key=lambda r: int(r.get("recorded_ns") or 0)):
        for change in rec.get("changes") or []:
            out[change] = rec
    return out


def records_by_change(root: Path) -> dict[str, dict]:
    """`by_change` over the newest record of every landing this clone's store holds: what the size
    register reads a landed step's measurement from, by the step's change."""
    import postsubmit  # noqa: E402

    tips = postsubmit.tips_dir(root, "x").parent
    records = []
    for where in sorted(tips.glob(f"*/{SIZE_DIR}")) if tips.is_dir() else ():
        rec = newest(where, where.parent.name)
        if rec is not None:
            records.append(rec)
    return by_change(records)


def keep(where: Path, rec: dict) -> Path:
    """Keep a record in `where` (`record_bytes`), never over one of the same name."""
    import gate_ledger  # noqa: E402

    path, data = record_bytes(where, rec)
    gate_ledger.publish(path, data)
    return path


# -- plan and record ------------------------------------------------------------------------------

def walk(chain: list[str], recorded: Callable[[str], bool], depth: int) -> list[tuple[str, str]]:
    """The landings to record, newest first: each (landing, first parent) of `chain` (main's first
    parents, newest first) down to the newest one recorded, at most `depth`."""
    out: list[tuple[str, str]] = []
    for landing, parent in zip(chain, chain[1:]):
        if len(out) >= depth or recorded(landing):
            break
        out.append((landing, parent))
    return out


def reads_of(landings: list[tuple[str, str]], digest: Callable[[str], str | None],
             passed: Callable[[str], bool]) -> tuple[list[dict], list[tuple[str, str, str]], str | None]:
    """The landings whose two sides can be read (each with both digests), and the readings they
    need, one per digest at its newest commit, `show` where the store holds a pass there and `run`
    elsewhere; the landings stop at the first commit whose tree does not declare the lane
    (`digest` None), and why."""
    planned: list[dict] = []
    reads: dict[str, tuple[str, str, str]] = {}
    stopped = None
    for landing, parent in landings:
        sides = {"landing": digest(landing), "parent": digest(parent)}
        missing = [c for c, d in ((landing, sides["landing"]), (parent, sides["parent"])) if d is None]
        if missing:
            stopped = f"{LANE} is not declared at {missing[0][:12]}; no landing before it is read"
            break
        planned.append({"landing": landing, "parent": parent, "digests": sides})
        for commit, d in ((landing, sides["landing"]), (parent, sides["parent"])):
            if d not in reads:
                reads[d] = (commit, d, "show" if passed(d) else "run")
    return planned, list(reads.values()), stopped


def plan(root: Path, tip: str, depth: int, reads_out: Path, plan_out: Path) -> int:
    import gate_ledger as ledger  # noqa: E402
    import postsubmit  # noqa: E402

    tip = ledger.resolve(root, tip)
    chain = postsubmit.first_parents(root, tip, depth)
    landings = walk(chain, lambda c: newest(records_dir(root, c), c) is not None, depth)
    if not landings:
        print(f"landing-size: {tip[:12]} is recorded already", file=sys.stderr)
        return NOTHING
    provider = postsubmit.LaneReader(root, [LANE])
    known: dict[str, str | None] = {}

    def digest(commit: str) -> str | None:
        if commit not in known:
            try:
                table = ledger.lane_table(provider, commit)
                known[commit] = provider.digest(commit, LANE) if LANE in table else None
            except ledger.LedgerError as err:
                print(f"landing-size: the lanes of {commit[:12]} do not read: {err}", file=sys.stderr)
                known[commit] = None
        return known[commit]

    def passed(d: str) -> bool:
        return ledger.standing(ledger.verdicts_of(ledger.receipts(root, LANE, d))) == "pass"

    planned, reads, stopped = reads_of(landings, digest, passed)
    if stopped:
        print(f"landing-size: {stopped}", file=sys.stderr)
    if not planned:
        return NOTHING
    reads_out.write_text("".join(f"{c}\t{d}\t{how}\n" for c, d, how in reads), encoding="utf-8")
    plan_out.write_text(json.dumps({"tip": tip, "lane": LANE, "landings": planned}, indent=1) + "\n",
                        encoding="utf-8")
    print(f"landing-size: {len(planned)} landing(s) to record from {len(reads)} reading(s): "
          f"{sum(1 for r in reads if r[2] == 'run')} to run", file=sys.stderr)
    print(LANE)
    return READS


def landing_record(planned: dict, logs: dict[str, dict[str, tuple[str, str]] | None],
                   facts: tuple[list[str], list[str], list[str]], recorded: str, ns: int) -> dict:
    """The record of one planned landing from the readings of each digest's log (None: no log)."""
    sides = planned["digests"]
    images = {}
    for image in IMAGES:
        got = [(logs.get(sides[s]) or {}).get(image) for s in ("parent", "landing")]
        images[image] = compare_image(image, *got)
        for s in ("parent", "landing"):
            if logs.get(sides[s]) is None and images[image]["state"] == UNMEASURED:
                images[image]["why"] = f"the lane left no log at the {s} (digest {sides[s][:12]})"
    brought, filed, carried = facts
    return {"schema": SCHEMA, "lane": LANE, "landing": planned["landing"], "parent": planned["parent"],
            "digests": sides, "changes": brought, "filed": filed, "carried": carried, "images": images,
            "recorded": recorded, "recorded_ns": ns}


def record(root: Path, plan_file: Path, logs_dir: Path) -> int:
    import gate_ledger as ledger  # noqa: E402

    try:
        plan_doc = json.loads(plan_file.read_text(encoding="utf-8"))
        planned = plan_doc["landings"]
    except (OSError, ValueError, KeyError, TypeError) as err:
        print(f"landing-size: the plan {plan_file} does not read: {err}", file=sys.stderr)
        return USAGE
    logs: dict[str, dict[str, tuple[str, str]] | None] = {}
    for one in planned:
        for d in one["digests"].values():
            if d not in logs:
                path = logs_dir / f"bx-size-{d}.log"
                logs[d] = readings(path.read_text(encoding="utf-8", errors="replace")) if path.is_file() else None
    for one in planned:
        try:
            facts = register_facts(root, one["parent"], one["landing"])
        except Unread as err:
            print(f"landing-size: what {one['landing'][:12]} brought does not read: {err}", file=sys.stderr)
            facts = ([], [], [])
        rec = landing_record(one, logs, facts, ledger.now(), ledger.recorded_ns())
        kept = keep(records_dir(root, one["landing"]), rec)
        for line in record_lines(rec):
            print(line)
        print(f"  kept: {kept}")
    return 0


def show(root: Path, landing: str) -> int:
    sha = git(root, "rev-parse", "--verify", f"{landing}^{{commit}}").strip()
    rec = newest(records_dir(root, sha), sha)
    if rec is None:
        print(f"landing-size: {sha[:12]} has no record here")
        return NO_RECORD
    for line in record_lines(rec):
        print(line)
    return 0


# -- selftest -------------------------------------------------------------------------------------

_FP = "FP rustc rustc 1.100.0\nFP cc cc 13.3.0\n"


def _receipt(text: int, rodata: int, bss: int, symbols: dict[str, int], fp: str = _FP, caps: str = "") -> str:
    """A receipt of a library of these sections and symbols, as a build prints it."""
    head = ("RSEC Section Headers:\n"
            "RSEC   [Nr] Name              Type            Address          Off    Size   ES Flg Lk Inf Al\n"
            "RSEC   [ 0]                   NULL            0000000000000000 000000 000000 00      0   0  0\n")
    rows = ((".text", "PROGBITS", text, "AX"), (".rodata", "PROGBITS", rodata, "A"), (".bss", "NOBITS", bss, "WA"))
    sections = "".join(f"RSEC   [{n}] {name:<17} {kind:<15} 0000000000001000 001000 {size:06x} 00  {flags:<2}  0   0 16\n"
                       for n, (name, kind, size, flags) in enumerate(rows, 1))
    syms = "".join(f"SYM {size} {key}\n" for key, size in symbols.items())
    return head + sections + syms + caps + fp


def selftest() -> int:
    failures: list[str] = []
    cases = 0

    def expect(what: str, ok: bool, got: object = "") -> None:
        nonlocal cases
        cases += 1
        if not ok:
            failures.append(f"{what}: {got!r}"[:600])

    base = _receipt(4096, 1024, 64, {"T wz::a": 3000, "T wz::b": 1000, "r wz::K": 1000})
    grown = _receipt(4096 + 96, 1024 - 32, 64, {"T wz::a": 3100, "T wz::b": 990, "r wz::K": 960})

    # A receipt survives the log: red if the pieces are cut, joined or decoded otherwise.
    big = _receipt(4096, 1024, 64, {f"T wz::f{hashlib.sha256(str(i).encode()).hexdigest()}": i + 1 for i in range(400)})
    chunks = receipt_chunks("nostd", big)
    expect("a long receipt is cut into lines of at most CHUNK characters, numbered of their count",
           len(chunks) > 1 and all(len(c.split(" ", 3)[3]) <= CHUNK for c in chunks)
           and chunks[-1].split(" ")[2] == f"{len(chunks)}/{len(chunks)}", [c[:40] for c in chunks])
    log = "\n".join(["noise", *(f"[C1ls] {c}" for c in chunks), "landing-size-unmeasured: ship no target here"])
    got = readings(log)
    expect("the log gives the receipt back whole, behind a prefix bx writes, and the image said unmeasured",
           got.get("nostd") == ("receipt", big) and got.get("ship") == ("unmeasured", "no target here"), got)
    expect("a receipt whose last piece is missing is no reading",
           "nostd" not in readings("\n".join(chunks[:-1])), list(readings("\n".join(chunks[:-1]))))
    expect("pieces out of their order are no reading",
           "nostd" not in readings("\n".join([chunks[1], chunks[0], *chunks[2:]])))
    expect("the same reading twice is one reading",
           readings("\n".join([*chunks, *chunks])).get("nostd") == ("receipt", big))
    other = receipt_chunks("nostd", grown)
    expect("two readings of one image that differ are unreadable, never one of them",
           readings("\n".join([*chunks, *other])).get("nostd", ("",))[0] == "unreadable")
    broken = receipt_chunks("api", base)[0].rsplit(" ", 1)[0] + " !!!notbase64"
    expect("a piece that does not decode is no reading", "api" not in readings(broken))

    # The comparison: red if a delta is read off a pair the tools keep apart, or a side is invented.
    one = compare_image("nostd", ("receipt", base), ("receipt", grown))
    expect("a pair of one fingerprint is measured: flash, RAM and each part's move",
           one["state"] == MEASURED and one["flash"] == [5120, 5184] and one["ram"] == [64, 64]
           and one["parts"]["text"] == 96 and one["parts"]["rodata"] == -32, one)
    expect("... with the symbols that grew and shrank, largest first",
           one["grew"] == [[100, "T wz::a"]] and one["shrank"] == [[-40, "r wz::K"], [-10, "T wz::b"]], one)
    other_tools = _receipt(4096, 1024, 64, {"T wz::a": 3000}, fp="FP rustc rustc 1.100.0\nFP cc cc 13.3.1\n")
    apart = compare_image("nostd", ("receipt", base), ("receipt", other_tools))
    expect("a pair of two fingerprints is incomparable, with the lines that differ, and no number",
           apart["state"] == INCOMPARABLE and "flash" not in apart and any("cc" in line for line in apart["lines"]),
           apart)
    expect("a side with no reading is unmeasured, said which",
           compare_image("pdef", None, ("receipt", base)) == {"state": UNMEASURED,
                                                              "why": "no reading of pdef at the parent"})
    expect("a side the lane said unmeasured is unmeasured, with its why",
           "no target here" in compare_image("ship", ("receipt", base), ("unmeasured", "no target here"))["why"])
    expect("a side that is no receipt is unmeasured",
           compare_image("api", ("receipt", "SYM 1 T x\n"), ("receipt", base))["state"] == UNMEASURED)
    capped = compare_image("ship", ("receipt", _receipt(4096, 0, 0, {"T f": 4096}, caps="CAP a\n")),
                           ("receipt", _receipt(4200, 0, 0, {"T f": 4200}, caps="CAP a\nCAP b\n")))
    expect("a capability turned on is named beside the DLL's move",
           capped["state"] == MEASURED and capped["capabilities"] == {"on": ["b"], "off": []}, capped)
    images = {"nostd": one, "pdef": compare_image("pdef", ("receipt", base), ("receipt", base)),
              "api": apart, "ship": {"state": UNMEASURED, "why": "x"}}
    expect("a step's line names each measured image's flash move and no other",
           measured_line(images) == 'measured = ["nostd=+64", "pdef=+0"]', measured_line(images))
    expect("... and there is none when nothing was measured",
           measured_line({"ship": {"state": UNMEASURED, "why": "x"}}) is None)
    # Red if the register said an image not measured with a number, or a measured one by its state.
    cells = image_cells({"images": {**images, "ship": {"state": UNMEASURED, "why": "x"}}})
    expect("the register's cells: the flash move of a measured image, the state of another",
           cells.get("nostd") == "+64" and cells.get("pdef") == "+0" and cells.get("ship") == UNMEASURED, cells)

    # The lane's reading: red if an image is left out, a failure passes, or the DLL is read where
    # it cannot be linked.
    built: list[str] = []

    def named(argv: list[str]) -> str:
        """The image a build's command builds."""
        if argv[4:5] == ["build"]:
            return size_image.SHIP
        return next(k for k, v in size_image.IMAGES.items() if repr(v) in argv[2])

    def run(_root: Path, argv: list[str]) -> str:
        built.append(named(argv))
        return "cargo noise\n" + grown

    out = _capture(lambda: read(ROOT, list(IMAGES), run, lambda _r: None))
    expect("the lane reads every image, each printed with its summary and its receipt",
           out[0] == 0 and built == ["nostd", "pdef", "api", "ship"]
           and all(readings(out[1]).get(i) == ("receipt", grown) for i in IMAGES)
           and f"{SUMMARY}nostd flash 5184 ram 64" in out[1], (out[0], built))
    built.clear()
    out = _capture(lambda: read(ROOT, list(IMAGES), run, lambda _r: "no standard library of the target"))
    expect("a toolchain without the DLL's target leaves it unmeasured and builds it not",
           out[0] == 0 and built == ["nostd", "pdef", "api"]
           and readings(out[1]).get("ship") == ("unmeasured", "no standard library of the target"), (out, built))

    def fails(_root: Path, argv: list[str]) -> str:
        if named(argv) == size_image.SHIP:
            raise size_image.Unbuilt("the link failed")
        return grown

    out = _capture(lambda: read(ROOT, list(IMAGES), fails, lambda _r: None))
    expect("an image that does not build is a red of the lane, the others still read",
           out[0] == 1 and "ship" not in readings(out[1]) and "nostd" in readings(out[1])
           and "C1ls FAIL: ship: the link failed" in out[2], out)
    out = _capture(lambda: read(ROOT, ["api"], lambda _r, _a: "SYM 1 T x\n", lambda _r: None))
    expect("a receipt that does not read is a red of the lane", out[0] == 1 and "api" not in readings(out[1]), out)

    # The walk and the readings it needs: red if a landing is skipped, read twice, or read across a
    # tree without the lane.
    chain = ["e", "d", "c", "b", "a"]
    expect("the walk stops at the newest landing recorded",
           walk(chain, lambda c: c == "c", 8) == [("e", "d"), ("d", "c")])
    expect("... and at the depth", walk(chain, lambda _c: False, 2) == [("e", "d"), ("d", "c")])
    expect("... and records nothing when the tip is recorded", walk(chain, lambda c: c == "e", 8) == [])
    digests = {"e": "D2", "d": "D1", "c": "D1", "b": "D0", "a": None}
    planned, reads, stopped = reads_of(walk(chain, lambda _c: False, 8), digests.get, lambda d: d == "D1")
    expect("one reading per digest, at its newest commit, shown where the store holds a pass",
           reads == [("e", "D2", "run"), ("d", "D1", "show"), ("b", "D0", "run")], reads)
    expect("the landings stop at a commit that does not declare the lane, and say so",
           [p["landing"] for p in planned] == ["e", "d", "c"] and stopped and "a" in stopped, (planned, stopped))

    # A history and a store of their own: red if a landing's changes or steps are read off another
    # range, or a record is kept where another landing's is read.
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp) / "repo"
        repo.mkdir()
        env_git = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "core.hooksPath=/dev/null"]

        def sh(*words: str) -> str:
            return subprocess.run(["git", "-C", str(repo), *env_git, *words], capture_output=True, text=True,
                                  check=True, env=git_tree.clean_env()).stdout.strip()

        def put(path: str, text: str) -> None:
            (repo / path).parent.mkdir(parents=True, exist_ok=True)
            (repo / path).write_text(text)

        sh("init", "-q", "-b", "main")
        put("deploy/size-steps/landed.toml", '# h\n\n[[landed]]\nstep = "old"\nchange = "I' + "0" * 40 + '"\n')
        put("deploy/size-steps/register/s1.toml", 'title = "x"\nchange = "I' + "1" * 40 + '"\n')
        put("deploy/size-steps/register/s2.toml", 'title = "y"\nchange = "I' + "2" * 40 + '"\n')
        sh("add", "-A")
        sh("commit", "-q", "-m", "base")
        parent = sh("rev-parse", "HEAD")
        sh("switch", "-q", "-c", "item")
        put("a", "1\n")
        sh("add", "a")
        sh("commit", "-q", "-m", "fix(x): one\n\nChange-Id: I" + "1" * 40)
        put("a", "2\n")
        sh("add", "a")
        sh("commit", "-q", "-m", "fix(x): two\n\nChange-Id: I" + "2" * 40)
        sh("switch", "-q", "main")
        sh("merge", "-q", "--no-ff", "-m", "Merge commit into HEAD", "item")
        put("deploy/size-steps/landed.toml", '# h\n\n[[landed]]\nstep = "old"\nchange = "I' + "0" * 40
            + '"\n\n[[landed]]\nstep = "s1"\nchange = "I' + "1" * 40 + '"\n')
        sh("add", "-A")
        sh("commit", "-q", "-m", "docs: file")
        landing = sh("rev-parse", "HEAD")
        facts = register_facts(repo, parent, landing)
        expect("a landing brings its commits' Change-Ids, files its new landed rows, and carries the rest",
               facts == (["I" + "1" * 40, "I" + "2" * 40], ["s1"], ["s2"]), facts)
        expect("the landed rows of a tree are read as its file holds them",
               landed_rows(repo, parent) == [("old", "I" + "0" * 40)], landed_rows(repo, parent))
        expect("a tree with no landed file has no rows", landed_rows(repo, EMPTY_TREE) == [])
        rec = landing_record({"landing": landing, "parent": parent, "digests": {"landing": "D2", "parent": "D1"}},
                             {"D1": {"nostd": ("receipt", base)}, "D2": {"nostd": ("receipt", grown)}, },
                             facts, "2026-12-17T00:00:00Z", 1)
        expect("a record holds both sides' digests, what the landing brought and each image",
               rec["images"]["nostd"]["state"] == MEASURED and rec["images"]["pdef"]["state"] == UNMEASURED
               and rec["filed"] == ["s1"] and rec["digests"] == {"landing": "D2", "parent": "D1"}, rec)
        missing = landing_record({"landing": landing, "parent": parent, "digests": {"landing": "D2", "parent": "D9"}},
                                 {"D9": None, "D2": {"nostd": ("receipt", grown)}}, facts, "t", 2)
        expect("a side whose lane left no log is said so",
               "no log at the parent" in missing["images"]["nostd"]["why"], missing["images"]["nostd"])
        lines = record_lines(rec)
        expect("the printed record names the landing, its steps, each image and the step files' line",
               lines[0].startswith(f"{SUMMARY}{landing[:12]}") and any("steps filed: s1" in x for x in lines)
               and any(x.startswith("  nostd  flash 5120 -> 5184 (+64)") for x in lines)
               and lines[-1] == '  the measurement of its steps, read by their change: measured = ["nostd=+64"]', lines)
        where = Path(tmp) / "store" / landing / SIZE_DIR
        where.mkdir(parents=True)
        later = dict(rec, recorded_ns=5)
        for one in (rec, later):
            path, data = record_bytes(where, one)
            path.write_bytes(data)
        (where / ("0" * 64 + ".json")).write_text(json.dumps(dict(rec, recorded_ns=9)))
        path, data = record_bytes(where, rec)
        expect("a record is named by the digest of its bytes, and the newest sound one is read",
               path.stem == hashlib.sha256(data).hexdigest() and json.loads(data) == rec
               and newest(where, landing) == later)
        expect("... and never one that names another landing", newest(where, parent) is None)
        # Red if a step's measurement is read off a landing that did not bring its change, or off an
        # older record of the one that did.
        other_landing = dict(rec, landing="b" * 40, changes=["I" + "3" * 40], recorded_ns=7)
        found = by_change([later, other_landing, rec])
        expect("each Change-Id leads to the newest record of the landing that brought it",
               found["I" + "1" * 40] is later and found["I" + "2" * 40] is later
               and found["I" + "3" * 40] is other_landing and len(found) == 3, sorted(found))

    for failure in failures:
        print(f"landing_size selftest: FAIL {failure}")
    print(f"landing_size selftest: {'FAIL' if failures else 'ok'} ({cases} cases, {len(failures)} failure(s))")
    return 1 if failures else 0


def _capture(call: Callable[[], int]) -> tuple[int, str, str]:
    """What `call` returns and prints on its standard output and error."""
    import contextlib
    import io

    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        rc = call()
    return rc, out.getvalue(), err.getvalue()


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    parser = argparse.ArgumentParser(prog="landing_size.py", description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="mode", required=True)
    rd = sub.add_parser("read")
    rd.add_argument("images", nargs="*")
    pl = sub.add_parser("plan")
    pl.add_argument("--tip", required=True)
    pl.add_argument("--depth", type=int, default=DEPTH)
    pl.add_argument("--reads-out", type=Path, required=True)
    pl.add_argument("--plan-out", type=Path, required=True)
    rc = sub.add_parser("record")
    rc.add_argument("--plan", type=Path, required=True)
    rc.add_argument("--logs", type=Path, required=True)
    sh = sub.add_parser("show")
    sh.add_argument("--landing", required=True)
    args = parser.parse_args(argv)
    try:
        if args.mode == "read":
            unknown = [i for i in args.images if i not in IMAGES]
            if unknown:
                print(f"landing-size: no image {', '.join(unknown)}: name {', '.join(IMAGES)}", file=sys.stderr)
                return USAGE
            return read(ROOT, args.images or list(IMAGES))
        if args.mode == "plan":
            return plan(ROOT, args.tip, args.depth, args.reads_out, args.plan_out)
        if args.mode == "record":
            return record(ROOT, args.plan, args.logs)
        return show(ROOT, args.landing)
    except Unread as err:
        print(f"landing-size: {err}", file=sys.stderr)
        return USAGE


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
