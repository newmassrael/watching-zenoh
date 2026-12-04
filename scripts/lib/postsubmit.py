#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3353 (no register item) -- the postsubmit tier: every lane once per new tip of main.

The citation is the round that first kept verification receipts: this module reads and writes
that store (`scripts/lib/gate_ledger.py`), and the register item of the tier lives in the
operator's notes, which have no store id.

## Why a second tier

`scripts/verify-once.sh` is the presubmit tier: an author runs the lanes a change moved, and the
queue admits by the pre-push hook. Most lanes are too long to stand in front of every item
(docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md, section 7), so the
whole set runs after the landing, once per new tip of main: the post-submit stage of Google's TAP
(Software Engineering at Google, chapter 23), which runs what landed in batches and finds the
change that broke a target afterwards. A tip is judged once, and a lane whose digest already
holds a pass in the receipt store is inherited from whatever commit it was judged on, so a
landing that moved three lanes costs three runs.

## What `scripts/postsubmit.sh` does with this module

    plan     the lanes of G(tip) and, for each, what the store holds at D(L, tip): inherited (a
             pass and no fail), or run (no verdict, or a fail). An S lane is deferred to its
             sample, as `verify-once.sh` defers it.
    record   a receipt per unit bx ran (`gate_ledger.record`), with the log of the bx call kept
             in the store by its SHA-256 (`logs/<sha256>.log`) and named by every receipt of the
             call.
    close    each lane's outcome at the tip, read from the store, written as the tip's record
             under `postsubmit/<tip>/`; a tip that has a record is not judged again unless asked.
    show     the newest record of a tip.

Everything a run decides is a function of the receipts at each lane's digest, so a second run of
the same tip, from any worktree of the clone, decides the same and runs nothing that was judged.

## What it does not do

It moves no branch and reverts nothing: a red on main is a debt paid in a round of its own (RFC
0001, section 7). It admits nothing either: the queue's admission never reads a receipt.

Usage:
    python3 scripts/lib/postsubmit.py plan --head <tip> [--ids-out <file>]
    python3 scripts/lib/postsubmit.py record --head <commit> --mode postsubmit \\
        --results <results.jsonl> --ids <ids> [--log <file>] [--started <time>]
    python3 scripts/lib/postsubmit.py close --head <tip>
    python3 scripts/lib/postsubmit.py show --head <tip>
    python3 scripts/lib/postsubmit.py --selftest
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gate_ledger as ledger  # noqa: E402

REPO_ROOT = ledger.REPO_ROOT
#: The tips' records and the kept logs, beside the lanes' directories of the store.
TIPS_DIR = "postsubmit"
LOGS_DIR = "logs"
#: The mode a receipt of a tip's run carries.
RECORD_MODES = ("postsubmit",)
TIP_SCHEMA = 1
#: Exit codes of `close` and `show`: every lane passed; a lane is red or unmeasured; usage or a
#: store that cannot be read; the tip has no record (`show`).
GREEN, RED, USAGE, NO_RECORD = 0, 1, 2, 4
#: The outcomes that make a tip red.
NOT_GREEN = ("red", "unmeasured")


# ---------------------------------------------------------------------------
# the judgement: functions of the receipts, held by the selftest
# ---------------------------------------------------------------------------


def verdicts_of(receipts: list[dict]) -> list[str]:
    """The measured verdicts of one key's receipts, oldest first; an unmeasured run is none."""
    return [str(r["verdict"]) for r in receipts if r.get("verdict") in ("pass", "fail")]


def plan_state(cls: str, verdicts: list[str]) -> str:
    """What a tip's run does with a lane, from its class and the verdicts its digest holds."""
    if cls == "S":
        return "deferred"
    if verdicts and all(v == "pass" for v in verdicts):
        return "inherited"
    return "run"


def outcome(verdicts: list[str]) -> str:
    """A lane's outcome at a tip, from the verdicts its digest holds after the tip's run."""
    if not verdicts:
        return "unmeasured"
    return "pass" if verdicts[-1] == "pass" else "red"


def describe(lane_id: str, state: str, digest: str, receipts: list[dict]) -> str:
    """One line of the plan."""
    if state == "deferred":
        return f"  deferred   {lane_id}  class S: judged by its sample, not here"
    measured = [r for r in receipts if r.get("verdict") in ("pass", "fail")]
    last = measured[-1] if measured else None
    if state == "inherited" and last is not None:
        return (f"  inherited  {lane_id}  pass on {str(last.get('commit'))[:12]} "
                f"(digest {digest[:12]}, {last.get('ended')})")
    if last is None:
        return f"  run        {lane_id}  no verdict at digest {digest[:12]}"
    return (f"  run        {lane_id}  {last.get('verdict')} on {str(last.get('commit'))[:12]} "
            f"at {last.get('ended')} (digest {digest[:12]})")


def tip_record(tip: str, lanes: dict[str, dict], ended: str, ns: int) -> dict:
    """The record of one judged tip: each lane's outcome and the lanes that keep it from green."""
    return {
        "schema": TIP_SCHEMA,
        "tip": tip,
        "ended": ended,
        "recorded_ns": ns,
        "lanes": lanes,
        "red": sorted(i for i, lane in lanes.items() if lane.get("outcome") in NOT_GREEN),
    }


def tip_code(record: dict) -> int:
    return RED if record.get("red") else GREEN


def tip_lines(record: dict) -> list[str]:
    """What a tip's record says: a count per outcome, then every lane that is not a pass."""
    lanes = record.get("lanes") or {}
    counts: dict[str, int] = {}
    for lane in lanes.values():
        counts[str(lane.get("outcome"))] = counts.get(str(lane.get("outcome")), 0) + 1
    said = ", ".join(f"{n} {o}" for o, n in sorted(counts.items())) or "no lane"
    out = [f"postsubmit: {str(record.get('tip'))[:12]} judged {record.get('ended')}: {said}"]
    for lane_id in sorted(lanes):
        lane = lanes[lane_id]
        if lane.get("outcome") in ("pass", "deferred"):
            continue
        out.append(f"  {str(lane.get('outcome')):10} {lane_id}  digest {str(lane.get('digest'))[:12]}")
    return out


# ---------------------------------------------------------------------------
# the facts: the store and the lane set
# ---------------------------------------------------------------------------


def receipt_id(receipt: dict) -> str:
    """A receipt's name in the store: the SHA-256 of its bytes."""
    return hashlib.sha256(ledger.encode(receipt)).hexdigest()


def lane_facts(root: Path, provider, head_sha: str) -> list[tuple[dict, str, list[dict]]]:
    """(lane, D(L, head), its receipts) for every lane of G(head); an S lane has no digest here."""
    out = []
    for lane_id, lane in sorted(ledger.lane_table(provider, head_sha).items()):
        if lane["class"] == "S":
            out.append((lane, "", []))
            continue
        digest = provider.digest(head_sha, lane_id)
        out.append((lane, digest, ledger.receipts(root, lane_id, digest)))
    return out


def plan(root: Path, provider, head: str, ids_out: Path | None) -> int:
    head_sha = ledger.resolve(root, head)
    rows = [(lane["id"], plan_state(lane["class"], verdicts_of(recs)), digest, recs)
            for lane, digest, recs in lane_facts(root, provider, head_sha)]
    counts: dict[str, int] = {}
    for _, state, _, _ in rows:
        counts[state] = counts.get(state, 0) + 1
    said = ", ".join(f"{n} {s}" for s, n in sorted(counts.items())) or "no lane"
    print(f"postsubmit: {head_sha[:12]}: {said}")
    for lane_id, state, digest, recs in rows:
        if state != "inherited":
            print(describe(lane_id, state, digest, recs))
    run = [lane_id for lane_id, state, _, _ in rows if state == "run"]
    if ids_out is not None:
        ids_out.write_text(",".join(run), encoding="utf-8")
    return 1 if run else 0


def keep_log(root: Path, log: Path) -> dict | None:
    """The log of a bx call, kept in the store by its SHA-256; None when there is no log."""
    if not log.is_file():
        return None
    data = log.read_bytes()
    sha = hashlib.sha256(data).hexdigest()
    ref = f"{LOGS_DIR}/{sha}.log"
    ledger.publish(ledger.store_root(root) / ref, data)
    return {"sha256": sha, "ref": ref}


def record(root: Path, provider, mode: str, head: str, results: Path, ids: list[str],
           log: Path | None, started: str) -> int:
    kept = keep_log(root, log) if log is not None else None
    if log is not None and kept is None:
        print(f"postsubmit: no log at {log}; the receipts name none", file=sys.stderr)
    return ledger.record(root, provider, mode, head, results, ids, None, started, log=kept)


def tips_dir(root: Path, tip: str) -> Path:
    return ledger.store_root(root) / TIPS_DIR / tip


def newest_record(root: Path, tip: str) -> dict | None:
    """The newest sound record of a tip; one whose bytes do not hash to its name, or that names
    another tip, is reported and left out."""
    here = tips_dir(root, tip)
    if not here.is_dir():
        return None
    found = []
    for path in sorted(here.glob("*.json")):
        data = path.read_bytes()
        try:
            rec = json.loads(data)
        except ValueError:
            rec = None
        if not (isinstance(rec, dict) and hashlib.sha256(data).hexdigest() == path.stem
                and rec.get("tip") == tip):
            print(f"postsubmit: ignored record {path}: its bytes or its tip are not its key",
                  file=sys.stderr)
            continue
        found.append(rec)
    found.sort(key=lambda r: int(r.get("recorded_ns") or 0))
    return found[-1] if found else None


def close(root: Path, provider, head: str) -> int:
    head_sha = ledger.resolve(root, head)
    lanes: dict[str, dict] = {}
    for lane, digest, recs in lane_facts(root, provider, head_sha):
        if lane["class"] == "S":
            lanes[lane["id"]] = {"class": "S", "outcome": "deferred"}
            continue
        lanes[lane["id"]] = {
            "class": lane["class"],
            "digest": digest,
            "outcome": outcome(verdicts_of(recs)),
            "receipts": [receipt_id(r) for r in recs],
        }
    rec = tip_record(head_sha, lanes, ledger.now(), ledger.recorded_ns())
    data = ledger.encode(rec)
    ledger.publish(tips_dir(root, head_sha) / (hashlib.sha256(data).hexdigest() + ".json"), data)
    for line in tip_lines(rec):
        print(line)
    return tip_code(rec)


def show(root: Path, head: str) -> int:
    head_sha = ledger.resolve(root, head)
    rec = newest_record(root, head_sha)
    if rec is None:
        print(f"postsubmit: {head_sha[:12]} has no record; it was not judged here")
        return NO_RECORD
    for line in tip_lines(rec):
        print(line)
    return tip_code(rec)


# ---------------------------------------------------------------------------
# self test: literals only
# ---------------------------------------------------------------------------


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + str(detail)}")
        if not ok:
            failures.append(name)

    def receipt(verdict: str, commit: str = "c" * 40, ended: str = "t") -> dict:
        return {"lane_id": "A", "verdict": verdict, "commit": commit, "ended": ended}

    # Red when an unmeasured run counts as a verdict: it would be inherited as a pass or a fail.
    got = verdicts_of([receipt("pass"), receipt("unmeasured"), receipt("fail")])
    expect("an unmeasured run is no verdict", got == ["pass", "fail"], got)

    # Red when a lane with a pass is run again, or one with a fail or nothing is inherited.
    cases = [("D", [], "run"), ("E", ["pass"], "inherited"), ("D", ["pass", "pass"], "inherited"),
             ("D", ["fail"], "run"), ("E", ["pass", "fail"], "run"), ("S", [], "deferred"),
             ("S", ["pass"], "deferred")]
    for cls, verdicts, want in cases:
        got = plan_state(cls, verdicts)
        expect(f"plan of class {cls} over {verdicts} is {want}", got == want, got)

    # Red when the outcome reads the first verdict instead of the newest, or calls none a pass.
    for verdicts, want in (([], "unmeasured"), (["fail", "pass"], "pass"), (["pass", "fail"], "red")):
        got = outcome(verdicts)
        expect(f"outcome of {verdicts} is {want}", got == want, got)

    # Red when the plan's line stops naming why a lane runs.
    line = describe("A", "run", "d" * 64, [receipt("fail", "e" * 40, "t1")])
    expect("a lane run again names its fail and the digest", "fail on eeeeeeeeeeee" in line
           and "digest dddddddddddd" in line, line)
    line = describe("A", "run", "d" * 64, [])
    expect("a lane run for the first time says it has no verdict", "no verdict" in line, line)
    line = describe("A", "inherited", "d" * 64, [receipt("pass", "f" * 40)])
    expect("an inherited lane names the commit it was judged on", "ffffffffffff" in line, line)

    # Red when a tip with an unmeasured lane reads green, or a deferred lane makes it red.
    rec = tip_record("a" * 40, {"A": {"outcome": "pass"}, "B": {"outcome": "unmeasured"},
                                "C": {"outcome": "red"}, "M": {"outcome": "deferred"}}, "t", 1)
    expect("the red of a tip are its red and unmeasured lanes, sorted",
           rec["red"] == ["B", "C"] and tip_code(rec) == RED, rec["red"])
    green = tip_record("a" * 40, {"A": {"outcome": "pass"}, "M": {"outcome": "deferred"}}, "t", 1)
    expect("a tip whose lanes pass is green, a deferred lane aside", tip_code(green) == GREEN)
    lines = tip_lines(rec)
    expect("a tip's lines count the outcomes and name each lane not passed",
           "1 pass" in lines[0] and "1 red" in lines[0] and len(lines) == 3
           and lines[1].split() == ["unmeasured", "B", "digest", "None"], lines)

    # Red when a receipt's name in the tip record is not the name the store gives it.
    r = receipt("pass")
    expect("a receipt is named by the SHA-256 of its bytes",
           receipt_id(r) == hashlib.sha256(ledger.encode(r)).hexdigest())

    print(f"postsubmit selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


# ---------------------------------------------------------------------------
# main
# ---------------------------------------------------------------------------


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--selftest", action="store_true")
    sub = parser.add_subparsers(dest="cmd")
    p = sub.add_parser("plan")
    p.add_argument("--head", default="HEAD")
    p.add_argument("--ids-out", type=Path, help="write the ids of the lanes to run here, comma-separated")
    p = sub.add_parser("record")
    p.add_argument("--head", default="HEAD")
    p.add_argument("--mode", choices=RECORD_MODES, required=True)
    p.add_argument("--results", type=Path, required=True)
    p.add_argument("--ids", required=True)
    p.add_argument("--log", type=Path)
    p.add_argument("--started", default="")
    p = sub.add_parser("close")
    p.add_argument("--head", default="HEAD")
    p = sub.add_parser("show")
    p.add_argument("--head", default="HEAD")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    if args.cmd is None:
        parser.print_help()
        return USAGE
    try:
        if args.cmd == "show":
            return show(REPO_ROOT, args.head)
        provider = ledger.LaneDigest(REPO_ROOT)
        if args.cmd == "plan":
            return plan(REPO_ROOT, provider, args.head, args.ids_out)
        if args.cmd == "record":
            ids = [i for i in args.ids.split(",") if i]
            return record(REPO_ROOT, provider, args.mode, args.head, args.results, ids, args.log,
                          args.started or ledger.now())
        return close(REPO_ROOT, provider, args.head)
    except ledger.LedgerError as exc:
        print(f"postsubmit: {exc}", file=sys.stderr)
        return USAGE


if __name__ == "__main__":
    sys.exit(main())
