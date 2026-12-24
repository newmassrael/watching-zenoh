#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- one commit's images measured once and kept by what was read:
the explanation of the cases zenoh-pico is compared in, the verdict of each entity's holders, the
image entity by entity, and for a lane's tip the size verdict against its merge base.

## Why

What a landing did to the images was read by one session by hand: it ran the explanation, the
entity gates and the size verdict at a commit it chose and wrote the figures into a message, so a
figure came late, came from a base someone picked, and was never kept where the next reader finds
it. The postsubmit tier measures every new tip of main with this (scripts/postsubmit.sh,
`keep_measures`) and a session measures its own tip with the same command, and both write the same
receipts.

## What is measured

- explain: the report of scripts/size-explain.sh (`size_ledger_gate.py --explain --lines`, every
  body listed) of each case of CASES, built in the fleet with the pinned C compiler as the declared
  command `measure-explain` (bx.toml). The receipt keeps, per case, the wz and zenoh-pico bytes (the
  sum of the report's areas, the whole library), their difference, each area's two sides, the wz
  bytes by crate (the crate of the body's source file; the bytes of no source file as NO_SOURCE)
  and zenoh-pico's by part of its source (src/<part>); the reports themselves are blobs of the
  store, which the receipt names.
- entities: `scripts/wz-verify.sh fact_owner_gate --check`: each entity GREEN or RED with how many
  hold it, and how many of all are GREEN.
- image: `entity_image_gate.py --check` over those reports: its red rows, its refusals and each
  case's axis rows.
- verdict (`run --verdict`): scripts/size-verdict.sh, which computes the merge base and refuses a
  head it cannot judge; its exit and output.

A measurement is a reading: an entity that is RED or an image row that is red is measured, and only
a measurement that could not be made is an exit 2.

## The key

Each receipt is kept in the clone's store (gate_ledger.py, "Measurements") under the digest of
what its measurement read, so an input that did not move is measured once, from any worktree of the
clone. The explanation and the entities read the code tree of the commit
(`size_ledger_gate.code_tree`: its tree less the readings and the prose, its submodules' commits
among it). The explanation is a build, whose reads `lane_digest.program_digest` does not key, and
the code tree is what a reading proves it is of (`measured.code_tree`, which entity_image_gate.py
holds to the checkout's). The image reads the explanation and the files the code tree leaves out
that it judges by (IMAGE_TABLES), so its key is both. The verdict reads the two trees it compares.
The key over-approximates: a change to a script no measurement runs measures again, and nothing
inherits what it did not read.

## Against the main tip before

The line `run` ends with and `show` prints gives each figure against the newest main tip
measured before the one read, which is the reading people want: did it shrink. A commit of main
(an ancestor of the main ref) is read against its first parent's line, any other against its
merge base with main, walked back along first parents at most DEPTH commits.

## Modes

    measure_tier.py run [--verdict] [--tip T] [--main REF]
        measure HEAD (committed, clean; with --tip, HEAD must be T, which is then a tip of main),
        each measurement inherited where its key holds a receipt; exit 0, 2 when one could not be
        made
    measure_tier.py show [--rev R] [--main REF]
        the line of R (HEAD) from its receipts, and the wz bytes of each case by crate; exit 4
        when R has no explanation
    measure_tier.py --check     the cases and the declared command agree with this module
    measure_tier.py --selftest
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zlib
from collections.abc import Callable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gate_ledger as ledger  # noqa: E402  -- the receipt store

ROOT = Path(__file__).resolve().parents[2]
#: The cases zenoh-pico is compared in, by the short names a line gives them, in their order;
#: scripts/size-explain.sh --tier builds the same (TIER_CASES there, held by --check).
CASES = {"pico-api-coop-nostd": "api", "pico-client-coop-nostd": "client", "pico-peer-coop": "peer"}
#: The declared command of bx.toml that builds and explains them in the fleet.
COMMAND = "measure-explain"
COMMAND_RUN = "bash scripts/size-explain.sh --tier"
EXPLAIN_SCRIPT = "scripts/size-explain.sh"
BX_TOML = "bx.toml"
#: Where the command's products come back, from the checkout's root.
READINGS = "target/size-ledger"
LINES = "target/sz/explain-lines.txt"
LINES_NAME = "explain-lines.txt"
#: What the image gate judges by that the code tree leaves out: its table and the size register,
#: whose pending steps name the bodies a step deletes.
IMAGE_TABLES = ("deploy/entity_image.toml", "deploy/size_register.toml", "deploy/size-steps")
ENTITIES_ARGV = ["bash", "scripts/wz-verify.sh", "fact_owner_gate", "--check"]
IMAGE_ARGV = ["python3", "scripts/lib/entity_image_gate.py", "--check"]
VERDICT_ARGV = ["bash", "scripts/size-verdict.sh"]
KINDS = ("explain", "entities", "image", "verdict")
SCHEMA = "wz-measure/1"
#: How many first parents a walk for the main tip measured before reads.
DEPTH = 40
#: The prefix the build's paths carry for the checkout (build_normalization.py).
BUILD_ROOT = "/wz/"
NO_SOURCE = "(no source)"
OTHER = "(other)"
#: How many lines of a verdict's output its receipt keeps; the whole output is a blob.
VERDICT_LINES = 60
#: Exit codes.
MEASURED, UNMEASURED, NOTHING = 0, 2, 4

_TIER_CASES = re.compile(r"^TIER_CASES=\(([^)]*)\)$", re.M)
_ENTITIES = re.compile(r"^fact-owner entities: (GREEN|RED) -- (\d+) of (\d+) entities.*?; (\d+) group", re.M)
_ENTITY = re.compile(r"^  ([^:\s]+): (GREEN|RED) -- (\d+) (\w+)\(s\);", re.M)
_IMAGE = re.compile(r"entity-image: (\d+) red row\(s\), (\d+) refused")
_IMAGE_CASE = re.compile(r"^== (\S+) \(commit ")
_AXIS = re.compile(r"^  ([1-5])\s+(RED|GREEN)\s+(-?\d+)\s+(-?\d+)\s+([+-]?\d+)\s+(\d+)\s+(\d+)\s*$")


class Unmeasured(Exception):
    """A measurement that could not be made, with why."""


# -- the readings --------------------------------------------------------------------------------

def crate_of(path: str) -> str:
    """The crate a wz source file is of: crates/<crate>/..., and out/<dir>/... as out/<dir>."""
    rel = path[len(BUILD_ROOT):] if path.startswith(BUILD_ROOT) else path
    parts = rel.split("/")
    if len(parts) > 2 and parts[0] == "crates":
        return parts[1]
    if len(parts) > 2 and parts[0] == "out":
        return f"out/{parts[1]}"
    return OTHER


def part_of(owner: str) -> str:
    """The part of zenoh-pico's source a file is of: src/<part>/..., include/zenoh-pico/<part>/..."""
    parts = owner.split("/")
    if len(parts) > 2 and parts[0] == "src":
        return parts[1]
    if len(parts) > 3 and parts[:2] == ["include", "zenoh-pico"]:
        return parts[2]
    return OTHER


def _split(rows: list[dict], key: Callable[[dict], str], total: int) -> dict[str, int]:
    """The bytes of `rows` by `key`, the largest first, and what of `total` no row holds."""
    out: dict[str, int] = {}
    for row in rows:
        out[key(row)] = out.get(key(row), 0) + int(row["bytes"])
    if total > sum(out.values()):
        out[NO_SOURCE] = total - sum(out.values())
    return dict(sorted(out.items(), key=lambda kv: (-kv[1], kv[0])))


def case_summary(report: dict) -> dict:
    """What a receipt keeps of one case's explain report (see "What is measured")."""
    areas = {area: {side: int(sides[side]["bytes"]) for side in ("wz", "pico")}
             for area, sides in report["areas"].items()}
    wz = sum(a["wz"] for a in areas.values())
    pico = sum(a["pico"] for a in areas.values())
    return {"wz": wz, "pico": pico, "diff": wz - pico, "areas": areas,
            "crates": _split(report["sources"]["wz"], lambda row: crate_of(str(row["file"])), wz),
            "pico_parts": _split(report["sources"]["pico"], lambda row: part_of(str(row["owner"])), pico),
            "pin": report.get("pin"), "toolchain": report.get("toolchain")}


def entities_reading(text: str) -> dict:
    """The verdict of each entity as fact_owner_gate --check says it."""
    head = _ENTITIES.search(text)
    if head is None:
        raise Unmeasured("fact_owner_gate --check printed no verdict of the entities")
    rows = {m.group(1): {"verdict": m.group(2), "holders": int(m.group(3)), "of": m.group(4)}
            for m in _ENTITY.finditer(text)}
    if len(rows) != int(head.group(3)):
        raise Unmeasured(f"fact_owner_gate --check named {len(rows)} entities and counted {head.group(3)}")
    return {"verdict": head.group(1), "green": int(head.group(2)), "entities": int(head.group(3)),
            "duplicates": int(head.group(4)), "rows": rows}


def image_reading(text: str) -> dict:
    """The verdict of entity_image_gate.py --check as its output says it: its red rows, its
    refusals and each case's axis rows."""
    tail = _IMAGE.search(text)
    if tail is None:
        raise Unmeasured("entity_image_gate.py --check printed no count of red rows")
    axes: dict[str, dict[str, dict]] = {}
    case = None
    for line in text.splitlines():
        m = _IMAGE_CASE.match(line)
        if m is not None:
            case = m.group(1)
            continue
        m = _AXIS.match(line)
        if m is not None and case is not None:
            axes.setdefault(case, {})[m.group(1)] = {
                "verdict": m.group(2), "wz": int(m.group(3)), "target": int(m.group(4)),
                "over": int(m.group(5)), "count": int(m.group(6)), "target_count": int(m.group(7))}
    refusals = [line.split("REFUSED: ", 1)[1] for line in text.splitlines() if "entity-image REFUSED: " in line]
    return {"red": int(tail.group(1)), "refused": int(tail.group(2)), "refusals": refusals, "axes": axes}


# -- the store -----------------------------------------------------------------------------------

def canon_sha(value: object) -> str:
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def keep_blob(root: Path, data: bytes) -> dict:
    """`data` kept in the store by its SHA-256, compressed: {"sha256", "ref"}."""
    sha = hashlib.sha256(data).hexdigest()
    ref = f"{ledger.LOGS_DIR}/{sha}.z"
    ledger.publish(ledger.store_root(root) / ref, zlib.compress(data, 9))
    return {"sha256": sha, "ref": ref}


def read_blob(root: Path, blob: dict) -> bytes:
    """A kept blob's bytes; Unmeasured where it is gone or is not what its name says."""
    try:
        data = zlib.decompress((ledger.store_root(root) / blob["ref"]).read_bytes())
    except (OSError, zlib.error, KeyError, TypeError) as err:
        raise Unmeasured(f"the kept blob {blob!r} does not read: {err}") from err
    if hashlib.sha256(data).hexdigest() != blob.get("sha256"):
        raise Unmeasured(f"the kept blob {blob.get('ref')} is not the bytes its name says")
    return data


def newest(root: Path, kind: str, digest: str | None) -> dict | None:
    if digest is None:
        return None
    found = ledger.measure_receipts(root, kind, digest)
    return found[-1] if found else None


def receipt(root: Path, kind: str, digest: str, commit: str, code: str, body: dict) -> dict:
    rec = {"schema": SCHEMA, "kind": kind, "digest": digest, "commit": commit, "code_tree": code,
           "clone": ledger.clone_id(root), "ended": ledger.now(), "recorded_ns": ledger.recorded_ns(), **body}
    ledger.write_measure_receipt(root, rec)
    return rec


# -- the keys ------------------------------------------------------------------------------------

def git(root: Path, *words: str, check: bool = True) -> str:
    done = subprocess.run(["git", "-C", str(root), *words], capture_output=True, text=True,
                          env=ledger.git_env())
    if check and done.returncode != 0:
        raise Unmeasured(f"git {' '.join(words)}: {done.stderr.strip()}")
    return done.stdout.strip() if done.returncode == 0 else ""


def code_tree(root: Path, rev: str) -> str | None:
    import size_ledger_gate  # noqa: PLC0415 -- the one function of a reading's code tree

    return size_ledger_gate.code_tree(root, rev)


def image_key(root: Path, rev: str, code: str) -> str:
    """The key of the image: the code tree and the object of each of IMAGE_TABLES at `rev`."""
    held = [git(root, "rev-parse", "--verify", "--quiet", f"{rev}:{path}", check=False) or "-"
            for path in IMAGE_TABLES]
    return canon_sha(["image", code, dict(zip(IMAGE_TABLES, held))])


def verdict_key(root: Path, rev: str, bases: list[str]) -> str:
    """The key of a size verdict: the trees of its merge bases and of its head."""
    trees = [git(root, "rev-parse", f"{c}^{{tree}}") for c in [*bases, rev]]
    return canon_sha(["verdict", trees[:-1], trees[-1]])


def merge_bases(root: Path, rev: str, main: str) -> list[str]:
    return git(root, "merge-base", "--all", rev, main, check=False).split()


# -- the runs ------------------------------------------------------------------------------------

#: How a measurement runs a program: its words and the variables added, to its exit and output.
Call = Callable[[list[str], "dict[str, str] | None"], "tuple[int, str]"]


def call(argv: list[str], env: dict[str, str] | None = None) -> tuple[int, str]:
    """Run `argv` in the checkout, its output read whole."""
    done = subprocess.run(argv, cwd=ROOT, env={**os.environ, **(env or {})}, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, check=False)
    return done.returncode, done.stdout


def bx_argv() -> list[str]:
    bx = shutil.which("bx") or str(Path.home() / ".local/bin/bx")
    return [bx, "--command", COMMAND]


def product(root: Path, rel: str) -> Path:
    """Where a product of the declared command is, by the artifact root's rule."""
    import artifact_root  # noqa: PLC0415 -- the one rule of where a product is

    return artifact_root.artifact(rel) if artifact_root.root_set() else root / rel


def measure_explain(root: Path, commit: str, code: str, run: Call) -> dict:
    places = [product(root, f"{READINGS}/explain-{case}.json") for case in CASES] + [product(root, LINES)]
    for place in places:
        place.unlink(missing_ok=True)
    rc, out = run(bx_argv(), None)
    print("\n".join(out.splitlines()[-20:]))
    if rc != 0:
        raise Unmeasured(f"bx --command {COMMAND} ended {rc} (above)")
    cases, blobs = {}, {}
    for case, place in zip(CASES, places):
        try:
            data = place.read_bytes()
            report = json.loads(data)
        except (OSError, ValueError) as err:
            raise Unmeasured(f"{case}: no explain report came back at {place}: {err}") from err
        measured = report.get("measured") or {}
        if measured.get("code_tree") != code or measured.get("changed") is not False:
            raise Unmeasured(f"{case}: the report is of code tree {measured.get('code_tree')}"
                             f" (changed {measured.get('changed')}), not of {code}")
        cases[case] = case_summary(report)
        blobs[case] = keep_blob(root, data)
    try:
        blobs[LINES_NAME] = keep_blob(root, places[-1].read_bytes())
    except OSError as err:
        raise Unmeasured(f"the printed report did not come back at {places[-1]}: {err}") from err
    return receipt(root, "explain", code, commit, code,
                   {"cases": cases, "blobs": blobs, "log": keep_blob(root, out.encode())})


def measure_entities(root: Path, commit: str, code: str, run: Call) -> dict:
    rc, out = run(ENTITIES_ARGV, None)
    if rc not in (0, 1):
        print(out)
        raise Unmeasured(f"fact_owner_gate --check ended {rc} (above)")
    return receipt(root, "entities", code, commit, code,
                   {"exit": rc, **entities_reading(out), "log": keep_blob(root, out.encode())})


def measure_image(root: Path, commit: str, code: str, key: str, explain: dict, run: Call) -> dict:
    with tempfile.TemporaryDirectory(prefix="measure-tier-") as tmp:
        place = Path(tmp) / READINGS
        place.mkdir(parents=True)
        for case in CASES:
            (place / f"explain-{case}.json").write_bytes(read_blob(root, explain["blobs"][case]))
        (place / LINES_NAME).write_bytes(read_blob(root, explain["blobs"][LINES_NAME]))
        rc, out = run(IMAGE_ARGV, {"WZ_ARTIFACT_ROOT": tmp})
    if rc not in (0, 1):
        print(out)
        raise Unmeasured(f"entity_image_gate.py --check ended {rc} (above)")
    return receipt(root, "image", key, commit, code,
                   {"exit": rc, **image_reading(out), "log": keep_blob(root, out.encode())})


def measure_verdict(root: Path, commit: str, code: str, key: str, bases: list[str], run: Call) -> dict:
    rc, out = run(VERDICT_ARGV, None)
    print(out.rstrip())
    if rc not in (0, 1):
        raise Unmeasured(f"scripts/size-verdict.sh ended {rc} (above)")
    return receipt(root, "verdict", key, commit, code, {
        "exit": rc, "bases": bases, "grew": rc == 1, "lines": out.splitlines()[-VERDICT_LINES:],
        "log": keep_blob(root, out.encode())})


def measure(root: Path, commit: str, main: str, verdict: bool, run: Call) -> tuple[dict, list[str]]:
    """Each receipt of `commit` (checked out), measured where its key holds none; and what could
    not be measured."""
    code = code_tree(root, commit)
    if code is None:
        raise Unmeasured(f"git gives no code tree of {commit}")
    got: dict[str, dict | None] = {k: None for k in KINDS}
    failed: list[str] = []

    def take(kind: str, key: str, make: Callable[[], dict]) -> None:
        kept = newest(root, kind, key)
        if kept is not None:
            print(f"measure-tier: {kind} inherited from {str(kept.get('commit'))[:12]} (key {key[:12]})")
            got[kind] = kept
            return
        print(f"measure-tier: {kind} measured at {commit[:12]} (key {key[:12]})")
        try:
            got[kind] = make()
        except Unmeasured as err:
            failed.append(f"{kind}: {err}")

    take("explain", code, lambda: measure_explain(root, commit, code, run))
    take("entities", code, lambda: measure_entities(root, commit, code, run))
    explain = got["explain"]
    if explain is not None:
        ikey = image_key(root, commit, code)
        take("image", ikey, lambda: measure_image(root, commit, code, ikey, explain, run))
    if verdict:
        bases = merge_bases(root, commit, main)
        vkey = verdict_key(root, commit, bases)
        take("verdict", vkey, lambda: measure_verdict(root, commit, code, vkey, bases, run))
    return got, failed


# -- the line ------------------------------------------------------------------------------------

def held(root: Path, rev: str, main: str | None) -> dict[str, dict | None]:
    """The receipts the store holds of `rev`, by kind, with no measurement run; the verdict only
    where a main ref gives its merge base."""
    commit = git(root, "rev-parse", "--verify", f"{rev}^{{commit}}")
    code = code_tree(root, commit)
    out: dict[str, dict | None] = {k: None for k in KINDS}
    if code is None:
        return out
    out["explain"] = newest(root, "explain", code)
    out["entities"] = newest(root, "entities", code)
    out["image"] = newest(root, "image", image_key(root, commit, code))
    if main is not None:
        bases = merge_bases(root, commit, main)
        out["verdict"] = newest(root, "verdict", verdict_key(root, commit, bases)) if bases else None
    return out


def before(root: Path, rev: str, main: str | None) -> tuple[str, dict[str, dict | None]] | None:
    """The newest main tip measured before `rev`, with its receipts (see "Against the main tip
    before"); None when none of DEPTH is."""
    commit = git(root, "rev-parse", "--verify", f"{rev}^{{commit}}")
    on_main = main is None or subprocess.run(
        ["git", "-C", str(root), "merge-base", "--is-ancestor", commit, main],
        capture_output=True, env=ledger.git_env()).returncode == 0
    if on_main:
        start = git(root, "rev-parse", "--verify", "--quiet", f"{commit}^1", check=False)
    else:
        bases = merge_bases(root, commit, str(main))
        start = bases[0] if len(bases) == 1 else ""
    if not start:
        return None
    for c in git(root, "rev-list", "--first-parent", f"--max-count={DEPTH}", start).split():
        got = held(root, c, None)
        if got["explain"] is not None:
            return c, got
    return None


def _delta(now: int, was: int | None) -> str:
    return "" if was is None else f" ({now - was:+d})"


def line(commit: str, got: dict[str, dict | None], prior: tuple[str, dict[str, dict | None]] | None) -> str:
    """The one line of a commit's measurements, each figure against `prior`'s."""
    was = prior[1] if prior is not None else {}
    words = []
    cases = (got.get("explain") or {}).get("cases", {})
    past = (was.get("explain") or {}).get("cases", {})
    for case, short in CASES.items():
        c = cases.get(case)
        if c is None:
            words.append(f"{short} unmeasured")
            continue
        p = past.get(case) or {}
        words.append(f"{short} wz {c['wz']} pico {c['pico']} diff {c['diff']:+d}{_delta(c['diff'], p.get('diff'))}")
    ent, pent = got.get("entities"), was.get("entities")
    words.append("entities unmeasured" if ent is None else
                 f"entities {ent['verdict']} {ent['green']}/{ent['entities']}"
                 + _delta(ent["green"], None if pent is None else pent["green"]))
    img, pimg = got.get("image"), was.get("image")
    words.append("image unmeasured" if img is None else
                 f"image red {img['red']}{_delta(img['red'], None if pimg is None else pimg['red'])}"
                 f" refused {img['refused']}")
    if got.get("verdict") is not None:
        words.append("verdict " + ("an image grew" if got["verdict"]["grew"] else "no image grew"))
    since = f" (since {prior[0][:12]})" if prior is not None else " (no main tip measured before)"
    return f"measure-tier {commit[:12]}{since}: " + "; ".join(words)


def crate_lines(got: dict[str, dict | None], prior: tuple[str, dict[str, dict | None]] | None,
                shown: int = 8) -> list[str]:
    """Each case's wz bytes by crate, the largest first, against `prior`'s."""
    explain = got.get("explain")
    if explain is None:
        return []
    past = (prior[1].get("explain") or {}).get("cases", {}) if prior is not None else {}
    out = []
    for case, short in CASES.items():
        c = explain["cases"].get(case)
        if c is None:
            continue
        was = past.get(case)
        out.append(f"  {short} wz by crate: " + ", ".join(
            f"{crate} {size}{_delta(size, None if was is None else was['crates'].get(crate, 0))}"
            for crate, size in list(c["crates"].items())[:shown]))
    return out


# -- the modes -----------------------------------------------------------------------------------

def fetch_main(root: Path) -> str | None:
    """origin's main fetched into FETCH_HEAD alone: a remote-tracking ref is every worktree's, and
    two fetches that move it race."""
    if subprocess.run(["git", "-C", str(root), "fetch", "-q", "--refmap=", "origin", "main"],
                      capture_output=True, env=ledger.git_env()).returncode != 0:
        return None
    return git(root, "rev-parse", "--verify", "FETCH_HEAD^{commit}", check=False) or None


def run_mode(root: Path, verdict: bool, tip: str | None, main: str | None, run: Call) -> int:
    head = git(root, "rev-parse", "--verify", "HEAD^{commit}")
    if tip is not None and git(root, "rev-parse", "--verify", f"{tip}^{{commit}}") != head:
        print(f"measure-tier: HEAD is {head[:12]}, not the tip {tip}", file=sys.stderr)
        return UNMEASURED
    if git(root, "status", "--porcelain", "--untracked-files=no", "--ignore-submodules=all"):
        print("measure-tier: HEAD has uncommitted changes; a measurement is of a commit", file=sys.stderr)
        return UNMEASURED
    if main is None:
        main = head if tip is not None else fetch_main(root)
    if main is None:
        print("measure-tier: origin main could not be fetched, so no merge base is known", file=sys.stderr)
        return UNMEASURED
    got, failed = measure(root, head, main, verdict, run)
    print(line(head, got, before(root, head, main)))
    for why in failed:
        print(f"measure-tier: NOT MEASURED {why}", file=sys.stderr)
    return UNMEASURED if failed else MEASURED


def show_mode(root: Path, rev: str, main: str | None) -> int:
    if main is None and git(root, "rev-parse", "--verify", "--quiet", "origin/main", check=False):
        main = "origin/main"
    got = held(root, rev, main)
    if got["explain"] is None and got["entities"] is None:
        print(f"measure-tier: nothing of {rev} is measured in this clone", file=sys.stderr)
        return NOTHING
    prior = before(root, rev, main)
    print(line(git(root, "rev-parse", "--verify", f"{rev}^{{commit}}"), got, prior))
    for text in crate_lines(got, prior):
        print(text)
    return MEASURED


def check(root: Path) -> list[str]:
    """What of the tree disagrees with this module: the cases size-explain.sh builds, and the
    declared command's run and products."""
    problems = []
    m = _TIER_CASES.search((root / EXPLAIN_SCRIPT).read_text(encoding="utf-8"))
    if m is None or m.group(1).split() != list(CASES):
        problems.append(f"{EXPLAIN_SCRIPT}: TIER_CASES is not {' '.join(CASES)}")
    text = (root / BX_TOML).read_text(encoding="utf-8")
    table = re.search(r"^\[commands\.%s\]\n(.*?)(?=^\[|\Z)" % re.escape(COMMAND), text, re.M | re.S)
    if table is None:
        return [*problems, f"{BX_TOML} declares no [commands.{COMMAND}]"]
    body = table.group(1)
    if f'run = "{COMMAND_RUN}"' not in body:
        problems.append(f"[commands.{COMMAND}] does not run {COMMAND_RUN}")
    named = re.search(r"^artifacts = \[(.*?)\]", body, re.M | re.S)
    want = sorted([f"{READINGS}/explain-{case}.json" for case in CASES] + [LINES])
    if named is None or sorted(re.findall(r'"([^"]+)"', named.group(1))) != want:
        problems.append(f"[commands.{COMMAND}] does not bring back {', '.join(want)}")
    return problems


# -- the selftest ---------------------------------------------------------------------------------

_ENTITY_OUT = (
    "fact-owner: OK -- 3 holder(s) of rows in 1 crate(s) above L3: 2 in the layer that owns their fact\n"
    "  wz-capi-demo (L4): 2 owned, 1 held for another layer\n"
    "fact-owner entities: RED -- 1 of 2 entities kept in one place, their owner's; 0 group(s) of types"
    " that keep one state twice\n"
    "  link: RED -- 4 holder(s); placed at a | b; owner x; lane ONE-link (y); pico z\n"
    "  key: GREEN -- 2 holder(s); placed nowhere; owner k; lane ONE-key (y); pico z\n")
_IMAGE_OUT = (
    "== pico-api-coop-nostd (commit 0123456789ab, zenoh-pico 6a881c21dad1)\n"
    "  entity        verdict       wz     pico      over  layers wz/pico  parts over (wz/limit)  | a | b\n"
    "  link          RED        5000     2000     +3000       3/1       doors=1/0  | door | doors\n"
    "  axis  verdict       wz   target      over  count  target count\n"
    "  1     GREEN       100      200      -100      2      3\n"
    "  5     RED          40        0       +40      1      0\n"
    "  entity-image: readings pico-api-coop-nostd under x; steps pending: none\n"
    "  entity-image: 1 red row(s), 0 refused\n")


def _report(code: str | None, wz: int, pico: int) -> dict:
    return {"schema": 6, "case": "x", "pin": "p", "toolchain": "t", "date": "d",
            "measured": {"commit": "c" * 40, "tree": "t", "code_tree": code, "changed": False},
            "areas": {"sessions": {"wz": {"bytes": wz - 10}, "pico": {"bytes": pico}},
                      "(unclassified)": {"wz": {"bytes": 10}, "pico": {"bytes": 0}}},
            "sources": {"wz": [{"file": "/wz/crates/wz-capi-pico/src/a.rs", "bytes": wz - 30},
                               {"file": "/wz/out/wz-codecs/b.rs", "bytes": 10}],
                        "pico": [{"owner": "src/api/api.c", "bytes": pico - 5},
                                 {"owner": "include/zenoh-pico/session/s.h", "bytes": 5}]}}


def _refuses(fn: Callable[[], object]) -> bool:
    try:
        fn()
    except Unmeasured:
        return True
    return False


def selftest() -> int:
    import contextlib
    import io

    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  measure-tier selftest -- {name}: {'ok' if ok else 'FAIL ' + str(detail)}")
        if not ok:
            failures.append(name)

    s = case_summary(_report("k", 1000, 400))
    # Red when the totals are not the areas' sum, or the crates and parts do not add up to them.
    expect("a case is the sum of its areas on each side, and their difference",
           (s["wz"], s["pico"], s["diff"]) == (1000, 400, 600), s)
    expect("the wz bytes are split by crate, the rest as no source",
           s["crates"] == {"wz-capi-pico": 970, NO_SOURCE: 20, "out/wz-codecs": 10}, s["crates"])
    expect("zenoh-pico's bytes are split by the part of its source",
           s["pico_parts"] == {"api": 395, "session": 5}, s["pico_parts"])
    e = entities_reading(_ENTITY_OUT)
    expect("the entities' verdict is read with each entity's holders",
           (e["verdict"], e["green"], e["entities"], e["rows"]["link"])
           == ("RED", 1, 2, {"verdict": "RED", "holders": 4, "of": "holder"}), e)
    expect("an entity the count names and no line gives is no reading",
           _refuses(lambda: entities_reading(_ENTITY_OUT.replace("  key: GREEN", "  key GREEN"))))
    i = image_reading(_IMAGE_OUT)
    expect("the image's red rows and each case's axes are read, and not its entity rows",
           (i["red"], i["refused"], sorted(i["axes"]["pico-api-coop-nostd"]),
            i["axes"]["pico-api-coop-nostd"]["5"]["over"]) == (1, 0, ["1", "5"], 40), i)
    expect("an image output with no count is no reading", _refuses(lambda: image_reading("== x (commit y)\n")))

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        env = {**ledger.git_env(), "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@invalid",
               "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@invalid"}

        def commit(path: str, text: str) -> str:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text)
            subprocess.run(["git", "-C", tmp, "add", "-A"], check=True, env=env)
            subprocess.run(["git", "-C", tmp, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", path],
                           check=True, env=env)
            return git(root, "rev-parse", "HEAD")

        subprocess.run(["git", "-C", tmp, "init", "-q"], check=True, env=env)
        (root / ".gitignore").write_text("target/\n")
        c1 = commit("crates/a/src/lib.rs", "fn a() {}\n")
        calls: list[str] = []
        sizes = {"wz": 1000}

        def fake(argv: list[str], extra: dict[str, str] | None) -> tuple[int, str]:
            calls.append(COMMAND if argv[1] == "--command" else argv[1])
            if argv[1] == "--command":
                for case in CASES:
                    place = product(root, f"{READINGS}/explain-{case}.json")
                    place.parent.mkdir(parents=True, exist_ok=True)
                    place.write_text(json.dumps(_report(code_tree(root, "HEAD"), sizes["wz"], 400)))
                product(root, LINES).parent.mkdir(parents=True, exist_ok=True)
                product(root, LINES).write_text("lines\n")
                return 0, "made\n"
            if argv[1] == "scripts/wz-verify.sh":
                return 1, _ENTITY_OUT
            if argv[1] == "scripts/lib/entity_image_gate.py":
                laid = Path((extra or {})["WZ_ARTIFACT_ROOT"]) / READINGS
                ok = (laid / LINES_NAME).is_file() and all((laid / f"explain-{c}.json").is_file() for c in CASES)
                return (1, _IMAGE_OUT) if ok else (2, "no readings laid")
            return 0, "size-verdict: no image grew\n"

        def quiet(fn: Callable[[], int]) -> tuple[int, str]:
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
                rc = fn()
            return rc, out.getvalue()

        rc, _ = quiet(lambda: run_mode(root, False, c1, None, fake))
        # Red when a measurement is not made, or the image is judged on readings it was not laid.
        expect("a first run measures the explanation, the entities and the image",
               rc == MEASURED and calls == [COMMAND, "scripts/wz-verify.sh", "scripts/lib/entity_image_gate.py"],
               (rc, calls))
        calls.clear()
        rc, _ = quiet(lambda: run_mode(root, False, c1, None, fake))
        # Red when an unchanged input is measured twice.
        expect("a second run of the same commit inherits all three and runs nothing",
               rc == MEASURED and calls == [], (rc, calls))
        c2 = commit("docs/note.md", "prose\n")
        rc, out = quiet(lambda: run_mode(root, False, c2, None, fake))
        expect("a commit that moves only prose inherits all three", rc == MEASURED and calls == [], calls)
        expect("and reads no move against the tip before it",
               f"since {c1[:12]}" in out and "diff +600 (+0)" in out, out)
        c3 = commit("deploy/entity_image.toml", "[x]\n")
        rc, _ = quiet(lambda: run_mode(root, False, c3, None, fake))
        # Red when the image is not judged again when its table moves, or when the build is.
        expect("a change of the image's table judges the image again and builds nothing",
               calls == ["scripts/lib/entity_image_gate.py"], calls)
        calls.clear()
        sizes["wz"] = 900
        c4 = commit("crates/a/src/lib.rs", "fn a() { b() }\n")
        rc, out = quiet(lambda: run_mode(root, False, c4, None, fake))
        # Red when a move is said against another tip than the one measured before, or not said.
        expect("a change of the code measures again, and says the move against the tip before",
               rc == MEASURED and calls[:1] == [COMMAND] and f"since {c3[:12]}" in out
               and "api wz 900 pico 400 diff +500 (-100)" in out and "entities RED 1/2 (+0)" in out, out)
        rc, out = quiet(lambda: show_mode(root, c4, None))
        expect("show reads the same line from the receipts alone, with the crates",
               rc == MEASURED and "diff +500 (-100)" in out and "wz-capi-pico 870 (-100)" in out, out)
        rc, out = quiet(lambda: run_mode(root, True, c4, None, fake))
        expect("a run with the verdict keeps it beside the three it inherits",
               rc == MEASURED and "verdict no image grew" in out, out)
        calls.clear()
        sizes["wz"] = 800
        c5 = commit("crates/a/src/lib.rs", "fn a() { c() }\n")

        def lost(argv: list[str], extra: dict[str, str] | None) -> tuple[int, str]:
            calls.append(argv[1])
            return (3, "no machine") if argv[1] == "--command" else fake(argv, extra)

        rc, out = quiet(lambda: run_mode(root, False, c5, None, lost))
        # Red when a run bx could not make is kept, or the image is judged without it.
        expect("an explanation bx could not make is no receipt and no image, and exits 2",
               rc == UNMEASURED and newest(root, "explain", code_tree(root, c5)) is None
               and "scripts/lib/entity_image_gate.py" not in calls and "api unmeasured" in out, (rc, calls, out))
        c6 = commit("crates/a/src/lib.rs", "fn a() { d() }\n")
        rc, _ = quiet(lambda: show_mode(root, c6, None))
        expect("show of a commit nothing measured exits 4", rc == NOTHING, rc)
        (root / "crates/a/src/lib.rs").write_text("dirty\n")
        rc, _ = quiet(lambda: run_mode(root, False, None, "HEAD", fake))
        expect("a checkout with uncommitted changes is not measured", rc == UNMEASURED, rc)
        rc, _ = quiet(lambda: run_mode(root, False, c1, None, fake))
        expect("a tip that is not HEAD is not measured", rc == UNMEASURED, rc)

    print(f"  measure-tier selftest: {'FAIL' if failures else 'ok'} ({len(failures)} failing)")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        problems = check(ROOT)
        for problem in problems:
            print(f"measure-tier: {problem}", file=sys.stderr)
        print(f"measure-tier --check: {'FAIL' if problems else 'ok'}")
        return 1 if problems else 0
    parser = argparse.ArgumentParser(prog="measure_tier.py", description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="mode", required=True)
    rn = sub.add_parser("run")
    rn.add_argument("--verdict", action="store_true")
    rn.add_argument("--tip")
    rn.add_argument("--main")
    sh = sub.add_parser("show")
    sh.add_argument("--rev", default="HEAD")
    sh.add_argument("--main")
    args = parser.parse_args(argv)
    try:
        if args.mode == "run":
            return run_mode(ROOT, args.verdict, args.tip, args.main, call)
        return show_mode(ROOT, args.rev, args.main)
    except Unmeasured as err:
        print(f"measure-tier: {err}", file=sys.stderr)
        return UNMEASURED


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
