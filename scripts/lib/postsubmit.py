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
             pass and no fail), run (no verdict, or one fail), red (two fails and no pass) or
             flaky (both; below). An S lane is deferred to its sample, as `verify-once.sh`
             defers it.
    retry    the lanes of a run that failed once at their digest, to run again (below).
    record   a receipt per unit bx ran (`gate_ledger.record`), with the log of the bx call kept
             in the store by its SHA-256 (`logs/<sha256>.log`) and named by every receipt of the
             call.
    close    each lane's outcome at the tip, read from the store, written as the tip's record
             under `postsubmit/<tip>/`; a tip that has a record is not judged again unless asked.
    show     the newest record of a tip.
    culprit  for a lane red at the tip, the landing that turned it red (below).

## Flakes

A failure is never reused (`gate_ledger.py`: a lane whose latest receipt at its digest failed
runs again), and a pass after it is not allowed to hide it either. A lane that fails at a tip is
confirmed once at the same digest in the same run (RFC 0001, 8.2: re-execution classifies, it
never turns a fail into a pass), the way bx's landing queue confirms a failure: `bx --checks ci
--unit <lane> --confirm <first run's observation>` (bx RFC 0083, 4.6), which judges that unit's
key alone and, when it passes now, blocks the key in bx's own verdict cache. The receipts at that
digest decide:

    fail, fail    red: the lane fails at these inputs, and its culprit is searched for; said as
                  red (same host) when both fails ran on one machine, which then had a part in
                  neither run that the other could separate
    fail, pass    flaky: recorded with both runs' logs and machines under
                  `postsubmit/flakes/<lane>/<digest>/`, printed, and the tip exits 3, never 0

bx chooses the confirmation's machine; it takes no request to avoid the first one yet
(`docs/design/postsubmit.bx-request.md`), so each receipt names its `host` and the verdict says
when the two runs shared one. A receipt's `retried` is bx's count of machines that returned no
verdict of the unit before one did (bx RFC 0004, a lost machine): the unit ran to one verdict, so
it is not a second run and classifies nothing; it is kept as a fact of the run.

A digest that holds both verdicts is flaky from then on, at every tip that shares it: it is not
run again there and never read as a pass, here or by the culprit search. What leaves that state is
a change of the lane's inputs (a fix moves the digest). Meanwhile the lane can be quarantined
(`deploy/quarantine.json`, held by `scripts/lib/quarantine_gate.py`, RFC 0001, 8.3), an entry
citing the flake record as its evidence: `close` reads the list from the tip's own tree, and a
red or a flake of a lane an unexpired entry holds is `quarantined`, printed with its debt and
keeping nothing from green. It still runs at every new digest, as an observation.

## Finding the culprit

A lane red at tip T is walked back along main's first parents, one landing a step (the queue
merges each item, so a first parent is the tip before a landing), to the newest tip S whose digest
for the lane holds a pass. Between S and T only the landings that moved the lane's digest can have
turned it red (RFC 0001, 6.3): when one did, it is the culprit and nothing runs. When several did,
they are bisected, the lane alone run at each midpoint and recorded like any other receipt (mode
`bisect`), so a step whose digest was already judged is a lookup. The bisection assumes the lane
stays red once a landing turned it red; RFC 0001, 6.3 says when that holds, and a later landing
that touched the same inputs and repaired it would hide an earlier culprit.

The finding becomes a round the way every round does, through `scripts/land.sh`'s append-round
arguments: `culprit` writes the round's decision, verification and carry files under
`postsubmit/repay/<lane>/<tip>/` of the store and prints the `land.sh` line that files them with
the fix, whose changes file and impact ids are the fixer's. The verification file is the receipts
that decided it, by address. Nothing is written into the tree: a red found after a landing is not
the landing's, and the round that pays it is the fix's.

Everything a run decides is a function of the receipts at each lane's digest, so a second run of
the same tip, from any worktree of the clone, decides the same and runs nothing that was judged.

## What it does not do

It moves no branch and reverts nothing: a red on main is a debt paid in a round of its own (RFC
0001, section 7). It admits nothing either: the queue's admission never reads a receipt.

Usage:
    python3 scripts/lib/postsubmit.py plan --head <tip> [--ids-out <file>]
    python3 scripts/lib/postsubmit.py record --head <commit> --mode postsubmit|confirm|bisect \\
        --results <results.jsonl> --ids <ids> [--log <file>] [--started <time>]
    python3 scripts/lib/postsubmit.py retry --head <tip> --ids <ids> --results <file> --out <file>
    python3 scripts/lib/postsubmit.py close --head <tip> [--red-out <file>]
    python3 scripts/lib/postsubmit.py show --head <tip>
    python3 scripts/lib/postsubmit.py culprit --lane <id> --tip <tip> [--depth N] [--next-out <file>]
    python3 scripts/lib/postsubmit.py --selftest
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from datetime import date
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gate_ledger as ledger  # noqa: E402
import quarantine_gate  # noqa: E402

REPO_ROOT = ledger.REPO_ROOT
#: The tips' records and the kept logs, beside the lanes' directories of the store.
TIPS_DIR = "postsubmit"
LOGS_DIR = "logs"
#: The mode a receipt carries: a tip's run, a failed lane's confirmation at the tip, or one lane
#: run on a landing between two tips.
RECORD_MODES = ("postsubmit", "confirm", "bisect")
TIP_SCHEMA = 1
#: Exit codes of `close` and `show`: every lane passed; a lane is red or unmeasured; usage or a
#: store that cannot be read; no lane is red and a lane is flaky; the tip has no record (`show`).
GREEN, RED, USAGE, FLAKY, NO_RECORD = 0, 1, 2, 3, 4
FLAKES_DIR = "flakes"
#: Exit codes of `culprit`: the culprit is named (0); a landing is to be judged first, its commit
#: in `--next-out`; no culprit can be named from what the store and the history hold.
NAMED, JUDGE, UNNAMED = 0, 5, 6
REPAY_DIR = "repay"
DIGESTS_DIR = "digests"
#: How many landings `culprit` walks back from the tip for the lane's last pass.
DEPTH = 40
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
    if "pass" in verdicts and "fail" in verdicts:
        return "flaky"
    if verdicts and all(v == "pass" for v in verdicts):
        return "inherited"
    if verdicts.count("fail") >= 2:
        return "red"
    return "run"


def outcome(verdicts: list[str]) -> str:
    """A lane's outcome at a tip, from the verdicts its digest holds after the tip's run: a pass
    beside a fail at the same inputs is a flake, whichever came last."""
    if not verdicts:
        return "unmeasured"
    if "pass" in verdicts and "fail" in verdicts:
        return "flaky"
    return "pass" if verdicts[-1] == "pass" else "red"


def same_host(receipts: list[dict]) -> bool:
    """Whether every fail at a digest ran on one machine, which bx named, and there are two: the
    second run then says nothing the first did not of the machine's part in it."""
    hosts = [r.get("host") for r in receipts if r.get("verdict") == "fail"]
    return len(hosts) >= 2 and None not in hosts and len(set(hosts)) == 1


def observation(row: dict) -> dict | None:
    """What `bx --checks --confirm` is given of a unit's first run: the run bx observed and the key
    it ran on (bx RFC 0083, 4.6); None when bx observed no run of it."""
    if not row.get("observed"):
        return None
    return {"observed": row["observed"], "key": row.get("key")}


def retry_wanted(verdicts: list[str]) -> bool:
    """Whether a lane is run once more at the same digest: its one verdict there is a fail."""
    return verdicts == ["fail"]


def flake_record(lane_id: str, digest: str, receipts: list[dict], ids: list[str]) -> dict:
    """The evidence that a lane is flaky at one digest: every measured run there, each with the
    receipt that holds it (`ids`, in the order of `receipts`) and the log the run kept."""
    runs: dict[str, list[dict]] = {"fail": [], "pass": []}
    for rec, rid in zip(receipts, ids):
        if rec.get("verdict") in runs:
            runs[str(rec["verdict"])].append({
                "receipt": rid, "commit": rec.get("commit"), "ended": rec.get("ended"),
                "mode": rec.get("mode"), "log_ref": rec.get("log_ref"),
                "host": rec.get("host"), "retried": rec.get("retried"),
            })
    return {"schema": TIP_SCHEMA, "lane_id": lane_id, "digest": digest, **runs}


def describe(lane_id: str, state: str, digest: str, receipts: list[dict]) -> str:
    """One line of the plan."""
    if state == "deferred":
        return f"  deferred   {lane_id}  class S: judged by its sample, not here"
    if state == "flaky":
        return f"  flaky      {lane_id}  passed and failed at digest {digest[:12]}; not run again here"
    if state == "red":
        return f"  red        {lane_id}  failed twice at digest {digest[:12]}; not run again here"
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
        "flaky": sorted(i for i, lane in lanes.items() if lane.get("outcome") == "flaky"),
    }


def tip_code(record: dict) -> int:
    if record.get("red"):
        return RED
    return FLAKY if record.get("flaky") else GREEN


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
        said_outcome = str(lane.get("outcome")) + (" (same host)" if lane.get("same_host") else "")
        out.append(f"  {said_outcome:10} {lane_id}  digest {str(lane.get('digest'))[:12]}"
                   + (f"  ({lane.get('observed')}; owned by {lane['debt']})" if lane.get("debt") else ""))
    return out


def bisect_step(candidates: list[str], verdicts: dict[str, str | None]) -> tuple[str, str]:
    """The next step of the culprit search: ("judge", c) for the landing to run the lane at next,
    or ("culprit", c). `candidates` are the landings after the last green tip that moved the lane's
    digest, oldest first; the newest shares the red tip's digest, so it is red. `verdicts` holds
    what the store says at each one's digest (None: no verdict there yet)."""
    if not candidates:
        raise ValueError("no landing moved the lane's digest, so none can have turned it red")
    lo, hi = -1, len(candidates) - 1
    while hi - lo > 1:
        mid = (lo + hi) // 2
        verdict = verdicts.get(candidates[mid])
        if verdict is None:
            return ("judge", candidates[mid])
        if verdict == "pass":
            lo = mid
        else:
            hi = mid
    return ("culprit", candidates[hi])


def repay_texts(lane_id: str, tip: str, good: str, landings: int, culprit: str, subject: str,
                candidates: list[str], judged: int, rows: list[tuple[str, str, str]],
                commits: list[str]) -> dict[str, str]:
    """The decision, verification and carry of the round that repays a red found after a landing.
    `rows` are (commit, digest, verdict) of the receipts that decided it, oldest first; `commits`
    the culprit landing's own commits, one `<sha> <subject>` a line."""
    if len(candidates) == 1:
        how = ("named by its digest alone: no other landing between the two moved the lane's "
               "inputs, and nothing was run to find it")
    else:
        how = (f"found by bisecting the {len(candidates)} landings between the two that moved "
               f"the lane's inputs, the lane alone judged at {judged} of them")
    decision = (
        f"Lane {lane_id} is red on main at {tip[:12]} and passed at {good[:12]}, {landings} "
        f"landing(s) before it. The first landing that turns it red is {culprit[:12]} "
        f"({subject}), {how}. The fix lands in this round; nothing was reverted, as a red found "
        f"after a landing is a debt paid in a round of its own "
        f"(docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md, section 7).\n"
    )
    lines = [f"The receipts of lane {lane_id} that name the culprit (commit, digest, verdict;"
             f" the whole digests are in the store's culprit.json):"]
    lines += [f"- {c[:12]} {d[:12]} {v}" for c, d, v in rows]
    lines.append(f"The commits of landing {culprit[:12]}:")
    lines += [f"- {c}" for c in commits] or ["- (the landing is a single commit)"]
    return {
        "decision.txt": decision,
        "verification.txt": "\n".join(lines) + "\n",
        "carry.txt": "None.\n",
    }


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


def first_parents(root: Path, tip: str, depth: int) -> list[str]:
    """The tip and the `depth` tips of main before it, newest first."""
    return ledger.git(root, "rev-list", "--first-parent", f"--max-count={depth + 1}", tip).split()


def cache_key(lane_id: str, tree: str, decls_tree: str, tip_digest: str) -> str:
    """The key a lane's digest at a commit is kept under between runs: the lane, the commit's tree,
    the tree whose declaration reads it and the lane's digest at the tip computed in this run, which
    holds the machine's toolchain, so a new toolchain misses every key kept before it."""
    return hashlib.sha256(f"{lane_id}\0{tree}\0{decls_tree}\0{tip_digest}".encode()).hexdigest()


class Digests:
    """D(L, c) for the commits a culprit search reads, read with the tip's declaration, kept in
    the store under `cache_key`: each step of a search is its own process and walks the same
    landings, and a digest costs a read of the commit's tree."""

    def __init__(self, root: Path, provider, lane_id: str, tip: str) -> None:
        self.root, self.provider, self.lane_id, self.tip = root, provider, lane_id, tip
        self.tip_digest = provider.digest(tip, lane_id, decls_from=tip)
        self.decls_tree = self.tree(tip)
        self.dir = ledger.store_root(root) / TIPS_DIR / DIGESTS_DIR / ledger.safe(lane_id)

    def tree(self, commit: str) -> str:
        return ledger.git(self.root, "rev-parse", f"{commit}^{{tree}}").strip()

    def __call__(self, commit: str) -> str:
        if commit == self.tip:
            return self.tip_digest
        path = self.dir / (cache_key(self.lane_id, self.tree(commit), self.decls_tree,
                                     self.tip_digest) + ".txt")
        if path.is_file():
            kept = path.read_text(encoding="utf-8").strip()
            if re.fullmatch(r"[0-9a-f]{64}", kept):
                return kept
        digest = self.provider.digest(commit, self.lane_id, decls_from=self.tip)
        ledger.publish(path, (digest + "\n").encode())
        return digest


def search_verdict(verdicts: list[str]) -> str | None:
    """What the culprit search reads at a digest: pass, fail, flaky (both there, never read as a
    pass) or None (nothing measured)."""
    return {"pass": "pass", "red": "fail", "flaky": "flaky"}.get(outcome(verdicts))


def lane_at(root: Path, digests: Digests, commit: str) -> tuple[str, str | None]:
    """D(L, commit) and what the receipts there say, as `search_verdict` reads them."""
    digest = digests(commit)
    return digest, search_verdict(verdicts_of(ledger.receipts(root, digests.lane_id, digest)))


def culprit(root: Path, provider, lane_id: str, tip: str, depth: int, next_out: Path | None) -> int:
    tip_sha = ledger.resolve(root, tip)
    digest_of = Digests(root, provider, lane_id, tip_sha)
    tip_digest, tip_verdict = lane_at(root, digest_of, tip_sha)
    if tip_verdict != "fail":
        print(f"postsubmit: {lane_id} is not red at {tip_sha[:12]} (the store reads {tip_verdict} there;"
              f" a flaky lane has no culprit to find)")
        return UNNAMED
    chain = first_parents(root, tip_sha, depth)
    digests = {tip_sha: tip_digest}
    good = None
    for commit in chain[1:]:
        try:
            digest, verdict = lane_at(root, digest_of, commit)
        except ledger.LedgerError as exc:
            print(f"postsubmit: {lane_id} cannot be read at {commit[:12]} ({exc}); the walk stops there")
            break
        digests[commit] = digest
        if verdict == "pass":
            good = commit
            break
    if good is None:
        print(f"postsubmit: no tip of the {len(digests) - 1} before {tip_sha[:12]} holds a pass of "
              f"{lane_id}; the culprit cannot be named (--depth walks further)")
        return UNNAMED
    span = list(reversed(chain[: chain.index(good)]))
    candidates: list[str] = []
    previous = digests[good]
    for commit in span:
        if digests[commit] != previous:
            candidates.append(commit)
        previous = digests[commit]
    if not candidates:
        print(f"postsubmit: no landing between {good[:12]} and {tip_sha[:12]} moved the inputs of "
              f"{lane_id}, yet it passed at one and failed at the other: a flake, the machine, or "
              f"an input its key does not hold")
        return UNNAMED
    verdicts = {c: lane_at(root, digest_of, c)[1] for c in candidates}
    step, commit = bisect_step(candidates, verdicts)
    if step == "judge":
        print(f"postsubmit: {lane_id}: {len(candidates)} landing(s) between {good[:12]} and "
              f"{tip_sha[:12]} moved its inputs; judging it at {commit[:12]} next")
        if next_out is not None:
            next_out.write_text(commit, encoding="utf-8")
        return JUDGE
    judged = sum(1 for c in candidates[:-1] if verdicts[c] is not None)
    rows = [(good, digests[good], "pass")]
    rows += [(c, digests[c], str(verdicts[c])) for c in candidates if verdicts[c] is not None]
    if rows[-1][0] != tip_sha:
        rows.append((tip_sha, tip_digest, "fail"))
    subject = ledger.git(root, "log", "-1", "--format=%s", commit).strip()
    first = ledger.git(root, "rev-parse", f"{commit}^1", check=False).strip()
    commits = ledger.git(root, "log", "--no-merges", "--format=%h %s", f"{first}..{commit}").splitlines() \
        if first else []
    texts = repay_texts(lane_id, tip_sha, good, len(span), commit, subject, candidates, judged, rows,
                        commits)
    here = ledger.store_root(root) / TIPS_DIR / REPAY_DIR / ledger.safe(lane_id) / tip_sha
    here.mkdir(parents=True, exist_ok=True)
    for name, text in texts.items():
        (here / name).write_text(text, encoding="utf-8")
    (here / "culprit.json").write_text(json.dumps({
        "lane_id": lane_id, "tip": tip_sha, "good": good, "culprit": commit,
        "candidates": candidates, "verdicts": verdicts,
        "digests": {c: d for c, d, _ in rows}}, indent=1, sort_keys=True) + "\n",
        encoding="utf-8")
    print(texts["decision.txt"].rstrip())
    print(f"postsubmit: the round's files are in {here}; land the fix with")
    print(f"  bash scripts/land.sh -- --decision-file {here}/decision.txt "
          f"--verification-file {here}/verification.txt --carry-file {here}/carry.txt "
          f"--changes-file <the fix's changes> --impact <store section ids>")
    return NAMED


def keep_flake(root: Path, lane_id: str, digest: str, recs: list[dict]) -> Path:
    """The flake record of a lane at a digest, in the store by its SHA-256; the same receipts
    give the same name, so a tip that shares the digest adds nothing."""
    data = ledger.encode(flake_record(lane_id, digest, recs, [receipt_id(r) for r in recs]))
    path = (ledger.store_root(root) / TIPS_DIR / FLAKES_DIR / ledger.safe(lane_id) / digest
            / (hashlib.sha256(data).hexdigest() + ".json"))
    ledger.publish(path, data)
    return path


def retry(root: Path, provider, head: str, ids: list[str], results: Path, out: Path) -> int:
    """Write to `out` one line per lane of `ids` whose one verdict at its digest is a fail, those
    to confirm: the lane id, a tab, and the file of its first run's observation (empty when bx
    observed none), written beside `out`."""
    head_sha = ledger.resolve(root, head)
    wanted = set(ids)
    rows: dict[str, dict] = {}
    if results.is_file():
        for line in results.read_text(encoding="utf-8").splitlines():
            if line.strip():
                row = json.loads(line)
                rows[str(row.get("name"))] = row
    again = [lane["id"] for lane, _, recs in lane_facts(root, provider, head_sha)
             if lane["id"] in wanted and retry_wanted(verdicts_of(recs))]
    lines = []
    for lane_id in again:
        seen = observation(rows.get(lane_id, {}))
        path = ""
        if seen is not None:
            obs = out.with_name(f"{out.name}.{ledger.safe(lane_id)}.observed")
            obs.write_text(json.dumps(seen, sort_keys=True), encoding="utf-8")
            path = str(obs)
        lines.append(f"{lane_id}\t{path}")
    out.write_text("".join(line + "\n" for line in lines), encoding="utf-8")
    if again:
        print(f"postsubmit: {', '.join(again)} failed once at {head_sha[:12]}; run once more to "
              f"tell a red from a flake")
    return 0


def quarantined(outcome_word: str, entry: dict | None) -> str:
    """A lane's outcome once the tip's quarantine list is read: a red or a flake of a lane the list
    holds is an observation (RFC 0001, 8.3), which keeps nothing from green."""
    return "quarantined" if entry is not None and outcome_word in ("red", "flaky") else outcome_word


def quarantine_at(root: Path, tip: str) -> list[dict]:
    """The entries of the quarantine list as the tip's tree holds it; none when it holds no list.
    An entry the gate would refuse quarantines nothing it does not name."""
    text = ledger.git(root, "show", f"{tip}:{quarantine_gate.QUARANTINE}", check=False)
    entries, problems = quarantine_gate.load(text or None)
    for problem in problems:
        print(f"postsubmit: {problem}; no lane is quarantined at {tip[:12]}", file=sys.stderr)
    return entries


def close(root: Path, provider, head: str, red_out: Path | None = None) -> int:
    head_sha = ledger.resolve(root, head)
    entries = quarantine_at(root, head_sha)
    today = date.today()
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
            "hosts": [r.get("host") for r in recs if r.get("verdict") in ("pass", "fail")],
        }
        if lanes[lane["id"]]["outcome"] == "red" and same_host(recs):
            lanes[lane["id"]]["same_host"] = True
        if lanes[lane["id"]]["outcome"] == "flaky":
            kept = keep_flake(root, lane["id"], digest, recs)
            print(f"postsubmit: {lane['id']} is flaky at digest {digest[:12]}; both runs: {kept}")
        entry = quarantine_gate.active(entries, lane["id"], digest, today)
        said = quarantined(lanes[lane["id"]]["outcome"], entry)
        if said != lanes[lane["id"]]["outcome"]:
            lanes[lane["id"]].update(outcome=said, observed=lanes[lane["id"]]["outcome"],
                                     debt=entry.get("debt") if entry else None)
    rec = tip_record(head_sha, lanes, ledger.now(), ledger.recorded_ns())
    data = ledger.encode(rec)
    ledger.publish(tips_dir(root, head_sha) / (hashlib.sha256(data).hexdigest() + ".json"), data)
    for line in tip_lines(rec):
        print(line)
    if red_out is not None:
        red_out.write_text(",".join(i for i in rec["red"] if lanes[i].get("outcome") == "red"),
                           encoding="utf-8")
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
             ("D", ["fail"], "run"), ("E", ["pass", "fail"], "flaky"), ("D", ["fail", "pass"], "flaky"),
             ("D", ["fail", "fail"], "red"), ("S", [], "deferred"), ("S", ["pass"], "deferred")]
    for cls, verdicts, want in cases:
        got = plan_state(cls, verdicts)
        expect(f"plan of class {cls} over {verdicts} is {want}", got == want, got)

    # Red when the outcome reads the first verdict instead of the newest, calls none a pass, or
    # lets a pass after a fail at the same inputs hide the fail.
    for verdicts, want in (([], "unmeasured"), (["pass"], "pass"), (["fail", "fail"], "red"),
                           (["fail", "pass"], "flaky"), (["pass", "fail"], "flaky")):
        got = outcome(verdicts)
        expect(f"outcome of {verdicts} is {want}", got == want, got)

    # Red when a lane is run again after anything but one fail, or the search reads a flake as a
    # pass.
    for verdicts, want in (([], False), (["fail"], True), (["fail", "fail"], False),
                           (["fail", "pass"], False), (["pass"], False)):
        expect(f"a lane over {verdicts} is run again: {want}", retry_wanted(verdicts) is want)
    for verdicts, want in (([], None), (["pass"], "pass"), (["fail"], "fail"), (["pass", "fail"], "flaky")):
        got = search_verdict(verdicts)
        expect(f"the search reads {verdicts} as {want}", got == want, got)
    got = bisect_step(["a", "b", "c"], {"b": "flaky", "c": "fail"})
    expect("a flaky landing is not read as a pass by the search", got == ("judge", "a"), got)

    # Red when two fails on unnamed or different machines are said to share one, or one fail is.
    def on(verdict: str, host: str | None) -> dict:
        return dict(receipt(verdict), host=host)
    for recs, want in (([on("fail", "h1"), on("fail", "h1")], True), ([on("fail", "h1"), on("fail", "h2")], False),
                       ([on("fail", "h1")], False), ([on("fail", None), on("fail", None)], False),
                       ([on("fail", "h1"), on("pass", "h2"), on("fail", "h1")], True)):
        expect(f"fails on {[r['host'] for r in recs if r['verdict'] == 'fail']} share a host: {want}",
               same_host(recs) is want)
    red_rec = tip_record("a" * 40, {"R": {"outcome": "red", "same_host": True, "digest": "d" * 64}}, "t", 1)
    expect("a red on one machine twice is said as such", "red (same host) R" in " ".join(tip_lines(red_rec)),
           tip_lines(red_rec))

    # Red when a confirmation is given an observation bx did not make, or loses its key.
    expect("no observation when bx observed no run", observation({"name": "A", "observed": None}) is None)
    got = observation({"name": "A", "observed": {"run": "r"}, "key": "k"})
    expect("the observation and the key go to --confirm", got == {"observed": {"run": "r"}, "key": "k"}, got)

    # Red when a quarantine hides a pass or an unmeasured run, or misses a red or a flake.
    entry = {"lane": "A", "scope": "lane"}
    for word, want in (("red", "quarantined"), ("flaky", "quarantined"), ("pass", "pass"),
                       ("unmeasured", "unmeasured")):
        expect(f"a quarantined {word} reads {want}", quarantined(word, entry) == want)
    expect("a red with no entry stays red", quarantined("red", None) == "red")
    held = tip_record("a" * 40, {"A": {"outcome": "pass"}, "Q": {"outcome": "quarantined"}}, "t", 1)
    expect("a quarantined lane keeps no tip from green", tip_code(held) == GREEN, held)

    # Red when a flake record loses a run, its log or which verdict it was.
    flaky_recs = [dict(receipt("fail", "e" * 40, "t1"), log_ref="logs/1.log", mode="postsubmit"),
                  dict(receipt("pass", "e" * 40, "t2"), log_ref="logs/2.log", mode="postsubmit"),
                  receipt("unmeasured", "e" * 40, "t3")]
    rec = flake_record("C1x", "d" * 64, flaky_recs, ["r1", "r2", "r3"])
    expect("a flake record keeps the fail and the pass with their logs",
           [r["log_ref"] for r in rec["fail"]] == ["logs/1.log"]
           and [r["log_ref"] for r in rec["pass"]] == ["logs/2.log"]
           and rec["fail"][0]["receipt"] == "r1" and rec["pass"][0]["receipt"] == "r2", rec)
    expect("a flake record names no unmeasured run", "unmeasured" not in rec, rec)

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
    flaky = tip_record("a" * 40, {"A": {"outcome": "pass"}, "F": {"outcome": "flaky"}}, "t", 1)
    expect("a flaky lane keeps a tip from green without making it red",
           tip_code(flaky) == FLAKY and flaky["red"] == [] and flaky["flaky"] == ["F"], flaky)
    both = tip_record("a" * 40, {"F": {"outcome": "flaky"}, "R": {"outcome": "red"}}, "t", 1)
    expect("a red lane beside a flaky one makes the tip red", tip_code(both) == RED, both)
    lines = tip_lines(rec)
    expect("a tip's lines count the outcomes and name each lane not passed",
           "1 pass" in lines[0] and "1 red" in lines[0] and len(lines) == 3
           and lines[1].split() == ["unmeasured", "B", "digest", "None"], lines)

    # Red when the search judges a landing it already has a verdict for, or names a culprit
    # before the verdicts bound it: candidates a..e, e the red tip's own digest.
    marks = ["a", "b", "c", "d", "e"]
    got = bisect_step(marks, {"e": "fail"})
    expect("the first step judges the middle of the span before the red tip", got == ("judge", "b"), got)
    got = bisect_step(marks, {"b": "pass", "e": "fail"})
    expect("a pass in the middle moves the search after it", got == ("judge", "c"), got)
    got = bisect_step(marks, {"b": "pass", "c": "fail", "e": "fail"})
    expect("the first red after the last pass is the culprit", got == ("culprit", "c"), got)
    got = bisect_step(marks, {"b": "fail", "e": "fail"})
    expect("a fail in the middle moves the search before it", got == ("judge", "a"), got)
    got = bisect_step(marks, {"a": "fail", "b": "fail", "e": "fail"})
    expect("the oldest landing can be the culprit", got == ("culprit", "a"), got)
    got = bisect_step(["e"], {"e": "fail"})
    expect("a single landing that moved the digest is named without a run", got == ("culprit", "e"), got)
    try:
        bisect_step([], {})
        refused = False
    except ValueError:
        refused = True
    expect("no landing that moved the digest names no culprit", refused)

    # Red when the round's files lose the culprit, the receipts or the landing's commits, or
    # when a culprit named by its digest alone is said to have been bisected.
    texts = repay_texts("C1x", "t" * 40, "g" * 40, 3, "c" * 40, "Merge commit x", ["c" * 40], 0,
                        [("g" * 40, "1" * 64, "pass"), ("c" * 40, "2" * 64, "fail")],
                        ["abc1234 fix(x): y"])
    expect("the round's files are the three append-round takes besides changes",
           sorted(texts) == ["carry.txt", "decision.txt", "verification.txt"], sorted(texts))
    expect("the decision names the lane, the culprit and how it was found",
           "C1x" in texts["decision.txt"] and "cccccccccccc" in texts["decision.txt"]
           and "digest alone" in texts["decision.txt"], texts["decision.txt"])
    expect("the verification lists the receipts by digest and the landing's commits",
           f"- gggggggggggg {'1' * 12} pass" in texts["verification.txt"]
           and "- abc1234 fix(x): y" in texts["verification.txt"], texts["verification.txt"])
    texts = repay_texts("C1x", "t" * 40, "g" * 40, 9, "c" * 40, "s", ["b" * 40, "c" * 40], 1, [], [])
    expect("a bisected culprit says how many landings were judged",
           "bisecting the 2 landings" in texts["decision.txt"] and "at 1 of them" in texts["decision.txt"],
           texts["decision.txt"])

    # Red when a kept digest outlives a new toolchain, or two lanes or trees share a key.
    key = cache_key("A", "t" * 40, "u" * 40, "1" * 64)
    expect("a kept digest is keyed by lane, tree, declaring tree and the tip's digest",
           len({key, cache_key("B", "t" * 40, "u" * 40, "1" * 64), cache_key("A", "s" * 40, "u" * 40, "1" * 64),
                cache_key("A", "t" * 40, "v" * 40, "1" * 64), cache_key("A", "t" * 40, "u" * 40, "2" * 64)}) == 5
           and key == cache_key("A", "t" * 40, "u" * 40, "1" * 64))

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
    p.add_argument("--red-out", type=Path, help="write the ids of the red lanes here, comma-separated")
    p = sub.add_parser("retry")
    p.add_argument("--head", default="HEAD")
    p.add_argument("--ids", required=True)
    p.add_argument("--results", type=Path, required=True, help="the first run's bx --results file")
    p.add_argument("--out", type=Path, required=True)
    p = sub.add_parser("culprit")
    p.add_argument("--lane", required=True)
    p.add_argument("--tip", default="HEAD")
    p.add_argument("--depth", type=int, default=DEPTH)
    p.add_argument("--next-out", type=Path, help="write the commit to judge next here")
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
        if args.cmd == "retry":
            return retry(REPO_ROOT, provider, args.head, [i for i in args.ids.split(",") if i],
                         args.results, args.out)
        if args.cmd == "culprit":
            return culprit(REPO_ROOT, provider, args.lane, args.tip, args.depth, args.next_out)
        return close(REPO_ROOT, provider, args.head, args.red_out)
    except ledger.LedgerError as exc:
        print(f"postsubmit: {exc}", file=sys.stderr)
        return USAGE


if __name__ == "__main__":
    sys.exit(main())
