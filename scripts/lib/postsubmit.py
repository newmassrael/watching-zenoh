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
             flaky (both; below). An S lane's verdicts there are its samples (below); one that
             passed at another tip is not reused (RFC 0001, 5.5), and the lane is deferred.
    units    the `bx --checks ci` units of the lanes to run: a D or E lane's unit, an S lane's
             unit once per run of its sample.
    retry    the lanes of a run that failed once at their digest, to run again (below).
    record   a receipt per unit bx ran (`gate_ledger.record`), with the log of the bx call kept
             in the store by its SHA-256 (`logs/<sha256>.log`) and named by every receipt of the
             call.
    close    each lane's outcome at the tip, read from the store, written as the tip's record
             under `postsubmit/<tip>/` with which reds are new and which carried from the tip
             judged before (`turned`); a tip that has a record is not judged again unless asked.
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
(`docs/design/bx-request-postsubmit.md`), so each receipt names its `host` and the verdict says
when the two runs shared one. A receipt's `retried` is bx's count of machines that returned no
verdict of the unit before one did (bx RFC 0004, a lost machine): the unit ran to one verdict, so
it is not a second run and classifies nothing; it is kept as a fact of the run.

A lane main already knows is red is not confirmed again. Where the runs of the landings before the
tip end in a confirmed red with no pass after it (`reds_before`), one failure at inputs that moved
is red, its landing the one named when it was confirmed: it is run when what it reads moves, once,
and neither its flake nor its culprit is looked for. What a red gate newly finds is so not told
apart from what it found before.

A digest that holds both verdicts is flaky from then on, at every tip that shares it: it is not
run again there and never read as a pass, here or by the culprit search. What leaves that state is
a change of the lane's inputs (a fix moves the digest). Meanwhile the lane can be quarantined
(`deploy/quarantine.json`, held by `scripts/lib/quarantine_gate.py`, RFC 0001, 8.3), an entry
citing the flake record as its evidence: `close` reads the list from the tip's own tree, and a
red or a flake of a lane an unexpired entry holds is `quarantined`, printed with the entry's line
(`gate_ledger.held_line`: its debt and expiry) and keeping nothing from green. It still runs at
every new digest, as an observation.

## Samples

An S lane is a statistic (RFC 0001, 5.5): its entry in `scripts/lib/lanes.toml` declares a sample,
`runs` runs at one tree of which at least `passes` must pass (`lane_decl.sample_rule`, every run by
default). Its runs are units of their own names (`<lane>.run<i>`) in the one bx call, so they run
side by side, and one receipt holds the sample: its verdict, the rule, and each run as bx reported
it. A sample is a fail when too few runs can have passed, and unmeasured while enough runs bx did
not measure could still make it a pass. From there it is judged as a D or E lane's run is: a failed
sample is confirmed by a second one, two are red, a fail and a pass are flaky, and a red lane's
culprit is searched for with a sample at each step.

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

## The sheriff

One clone writes main's red rows (`deploy/red-lanes.json`, `red_lanes.py`), the one whose git
configuration says `wz.postsubmit-sheriff = true`, as one clone is main's writer (gate 0p's
`wz.land-integrator`). After a tip is judged, `rows` reads its record and the file at the tip and
writes a row for each unit red there that has none: its digest, the first tip of main it failed at
(the landing the culprit search named, else the tip judged), that landing's Change-Id when it is
named, and the day. A row goes when its unit passes at a tip that carries a commit after the
row's tip saying `Repays: <unit>` (`cleared_rows`): the claim alone opens nothing, and a pass
nothing claimed may be a flake of a red unit. `scripts/postsubmit.sh` commits the file and lands it
through `scripts/land.sh`; gate 0t holds no landing that changes that file alone. In any other
clone `rows` writes nothing and says so.

The sheriff also keeps the size ledger's ratchet (docs/design/api-twin-reading-per-landing.md): at a
tip where the twin's lane (`TWIN_LANE`, Layer C1tw) passed, `ceilings` reads the lane's reading
from its kept log, which `scripts/postsubmit.sh` asks bx for (`--show-passing`), and writes each
job ceiling of `deploy/size_ledger.json` lowered to it (`size_ledger_gate.lowered_text`). The
script commits it with the red rows of the same tip, in one commit, and gate 0t holds no landing
that changes those two files and only lowers ceilings in the ledger.

Hosted CI runs on each push to main until the sheriff has judged the newest three tips of main one
after another (`schedule-ready`, which reads the sheriff's records of main's first parents and is
0 then); only after it says so does the workflow leave the push for a daily run at 00:00 UTC and a
manual one. Asked in another clone it answers nothing, as those records are not the sheriff's.

## The images of each landing

Every clone, not the sheriff's alone, reads the four images a landing is judged by at each landing
since the last one read, against its first parent (`scripts/lib/landing_size.py`,
docs/design/size-per-landing.md): `scripts/postsubmit.sh` runs the size lane at each commit whose
reading the store does not hold, recorded in the mode `reading`, and the records go under
`postsubmit/<landing>/size/`, which `newest_record` does not read.

## What it holds

A plan of a tip asks for an analysis of every lane, and an analysis holds what it read: the planner
of a hosted run at `8e94dc5bee33`, which had no analysis kept, ended with 814 MB of its own beside
workers of up to 450 MB each. This tool holds the rows of a plan, so it makes no analysis:
`LaneReader` asks `lane_digest.py --keyed`, a process that ends with what it read and is held to
that tool's budget, and keeps a line per unit. A command that names its units asks for those alone,
and no other lane is analysed.

## Some units of the newest tip

`scripts/postsubmit.sh --only <unit>[,<unit>...]` judges the units named and no other: a parted
lane's id names every part of it. They are planned, run, confirmed, recorded and searched for
their culprit as a tip's run does it, so a later run of the whole tip inherits their receipts.
`close --only` says each one's outcome, a pass too, and writes no record of the tip, since a tip
is judged when every lane of it is: no row, ceiling or test record is kept from it. A name that
is no unit of the tip is refused, so a misspelt one never reads as green. The run is made at the commit
(`bx --checks --at`): it needs no checkout of the tip, and its receipts are the commit's by the commit
bx names on each line (`gate_ledger.ran_at`).

## What it does not do

It moves no branch and reverts nothing: a red on main is a debt paid in a round of its own (RFC
0001, section 7). It admits nothing either: the queue's admission never reads a receipt.

Usage:
    python3 scripts/lib/postsubmit.py plan --head <tip> [--only <ids>] [--ids-out <file>]
    python3 scripts/lib/postsubmit.py units --head <commit> --ids <ids>
    python3 scripts/lib/postsubmit.py record --head <commit> --mode postsubmit|confirm|bisect|reading \\
        --results <results.jsonl> --ids <ids> [--log <file>] [--started <time>]
    python3 scripts/lib/postsubmit.py retry --head <tip> --ids <ids> --results <file> --out <file>
    python3 scripts/lib/postsubmit.py close --head <tip> [--only <ids>] [--red-out <file>] [--outcomes-out <file>]
    python3 scripts/lib/postsubmit.py show --head <tip>
    python3 scripts/lib/postsubmit.py culprit --lane <id> --tip <tip> [--depth N] [--next-out <file>]
    python3 scripts/lib/postsubmit.py rows --head <tip> --write <file>
    python3 scripts/lib/postsubmit.py ceilings --head <tip> [--log <file> --write <file>]
    python3 scripts/lib/postsubmit.py schedule-ready [--head <ref>] [--count N]
    python3 scripts/lib/postsubmit.py --selftest
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import re
import subprocess
import sys
from collections.abc import Callable
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gate_ledger as ledger  # noqa: E402
import lane_decl  # noqa: E402
import leg_words  # noqa: E402
import quarantine_gate  # noqa: E402
import red_lanes  # noqa: E402

REPO_ROOT = ledger.REPO_ROOT
#: The tool whose process reads the lanes for this one (`LaneReader`).
LANE_DIGEST = Path(__file__).resolve().with_name("lane_digest.py")
#: The tips' records and the kept logs, beside the lanes' directories of the store.
TIPS_DIR = "postsubmit"
LOGS_DIR = "logs"
#: The mode a receipt carries: a tip's run, a failed lane's confirmation at the tip, one lane run on
#: a landing between two tips in a culprit search, or the size lane run at a landing or its first
#: parent for the landing's reading (scripts/lib/landing_size.py).
RECORD_MODES = ("postsubmit", "confirm", "bisect", "reading")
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
#: Between an S lane's id and the number of one run of its sample, in the run's unit name.
SAMPLE_RUN = ".run"
#: The git configuration that marks the one clone whose tier writes the red rows of main
#: (`red_lanes.py`), as `wz.land-integrator` marks main's one writer (pre-push gate 0p).
SHERIFF_KEY = "wz.postsubmit-sheriff"
#: Exit codes of `rows`: the file holds what the tip's record asks for; it was written; this
#: clone is not the sheriff's, and wrote nothing.
ROWS_KEPT, ROWS_WRITTEN, NOT_SHERIFF = 0, 10, 7
#: How many consecutive tips of main the sheriff's records must hold before hosted CI leaves the
#: push to main for a daily schedule (`schedule-ready`).
SCHEDULE_AFTER = 3
#: The lane that reads the API twin's jobs at a tip (Layer C1tw), and the size ledger whose job
#: ceilings the sheriff lowers to the lane's passing reading (`ceilings`).
TWIN_LANE = "C1tw"
SIZE_LEDGER = "deploy/size_ledger.json"
#: Exit codes of `ceilings`: the ledger holds the reading already; it was written; there is no
#: reading to lower to (the lane did not pass at the tip, or its log carries no reading).
CEILINGS_KEPT, CEILINGS_WRITTEN, CEILINGS_UNREAD = 0, 10, 8


# ---------------------------------------------------------------------------
# the judgement: functions of the receipts, held by the selftest
# ---------------------------------------------------------------------------


def plan_state(cls: str, verdicts: list[str], sampled_here: bool = False, carried: bool = False) -> str:
    """What a tip's run does with a lane, from its class and the verdicts its digest holds
    (`gate_ledger.verdicts_of`): one fail is run once more, two are red, and so is one of a lane
    `carried` red from a tip before (`reds_before`). An S lane's verdicts
    are its samples (`sample_verdict`), and a passing sample is never reused (RFC 0001, 5.5):
    taken at another tip, it is no pass here, and the lane is deferred to the next tip that
    moves its inputs; `sampled_here` says it was taken at this tip."""
    stands = ledger.standing(verdicts)
    if stands == "flaky":
        return "flaky"
    if stands == "pass":
        return "inherited" if cls != "S" or sampled_here else "deferred"
    if stands == "fail" and (len(verdicts) >= 2 or carried):
        return "red"
    return "run"


def outcome(verdicts: list[str], cls: str = "D", sampled_here: bool = False) -> str:
    """A lane's outcome at a tip, from the verdicts its digest holds after the tip's run, as
    `gate_ledger.standing` reads them, in the tip's words. An S lane's passing sample taken at
    another tip is no pass here (`plan_state`): the lane is deferred."""
    words = {None: "unmeasured", "pass": "pass", "fail": "red", "flaky": "flaky"}
    said = words[ledger.standing(verdicts)]
    return "deferred" if said == "pass" and cls == "S" and not sampled_here else said


def sampled_here(receipts: list[dict], commit: str) -> bool:
    """Whether a passing sample of the lane was taken at `commit`."""
    return any(r.get("verdict") == "pass" and r.get("commit") == commit for r in receipts)


def run_names(lane_id: str, runs: int) -> list[str]:
    """The units of one sample of an S lane: the lane's unit `runs` times, each under a name of
    its own, so one `bx --checks ci` call runs them side by side and reports each."""
    return [f"{lane_id}{SAMPLE_RUN}{i}" for i in range(1, runs + 1)]


def sample_verdict(run_verdicts: list[str], rule: tuple[int, int]) -> tuple[str, str | None]:
    """A sample's verdict from its runs' (`gate_ledger.run_verdict`, one per run, "unmeasured"
    for a run bx reported nothing of): a pass when at least `passes` of the runs passed, a fail
    when too few can have, else unmeasured, with why."""
    runs, passes = rule
    passed = run_verdicts.count("pass")
    open_ = runs - passed - run_verdicts.count("fail")
    if passed >= passes:
        return "pass", None
    if passed + open_ >= passes:
        return "unmeasured", f"{open_} of {runs} runs not measured; {passed} passed, {passes} needed"
    return "fail", None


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


def retry_wanted(verdicts: list[str], carried: bool = False) -> bool:
    """Whether a lane is run once more at the same digest: its one verdict there is a fail, and the
    lane is not `carried` red from a tip before (`reds_before`)."""
    return verdicts == ["fail"] and not carried


def confirmed_at(runs: list[dict], chain: list[str]) -> str:
    """The tip a lane's red was confirmed at, from its measured receipts `runs` at every digest and
    the tips before the one asked about, `chain`, newest first: "" where the nearest digest that
    says anything does not say red, or no tip confirmed one. One failure at a digest says nothing
    alone, and the digest before it is read."""
    order = {commit: n for n, commit in enumerate(chain)}
    keys: dict[str, list[dict]] = {}
    for rec in runs:
        if rec["commit"] in order:
            keys.setdefault(str(rec.get("digest")), []).append(rec)
    for recs in sorted(keys.values(), key=lambda recs: min(order[r["commit"]] for r in recs)):
        verdicts = ledger.verdicts_of(recs)
        if ledger.standing(verdicts) != "fail":
            return ""
        if len(verdicts) >= 2:
            return min((r["commit"] for r in recs), key=order.__getitem__)
    return ""


def reds_before(root: Path, facts: list[tuple[dict, str, list[dict]]], tip: str) -> dict[str, str]:
    """Of each lane of `facts` (`lane_facts` at `tip`) whose digest says fail, the tip before on
    main's first parents it was confirmed red at (`confirmed_at`), "" where its red is new."""
    failed = [lane["id"] for lane, _, recs in facts if ledger.standing(ledger.verdicts_of(recs)) == "fail"]
    if not failed:
        return {}
    before = ledger.git(root, "rev-list", "--first-parent", tip).split()[1:]
    return {lane_id: confirmed_at(runs, before) for lane_id, runs in ledger.measured_receipts(root, failed).items()}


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
        took = next((r for r in reversed(receipts) if r.get("verdict") == "pass"), {})
        return (f"  deferred   {lane_id}  class S: its sample passed on {str(took.get('commit'))[:12]} "
                f"(digest {digest[:12]}); a sample is not reused at another tip")
    if state == "flaky":
        return f"  flaky      {lane_id}  passed and failed at digest {digest[:12]}; not run again here"
    if state == "red":
        times = "twice" if len(ledger.verdicts_of(receipts)) >= 2 else "again, red at a tip before,"
        return f"  red        {lane_id}  failed {times} at digest {digest[:12]}; not run again here"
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


def turned(before: dict | None, record: dict, rowed: set[str]) -> dict:
    """How the tip's reds stand against the tip judged before it on main's first parents (`before`,
    None when none was): `carried`, the units red at both that have a row on main (`rowed`, the
    units of the tip's `deploy/red-lanes.json`); `new`, every other unit red at the tip; `gone`,
    the units red before that are not now. A unit the tip before passed, or did not judge, is new
    though a row stands for it: a landing between broke it again, or it is a unit of its own. One
    with no row is new as well, since nothing on main yet names when it went red or who did it,
    so the carried set takes a unit only from the reds the tip before carried or said new.
    With no tip before, a row is what says a unit was red already. `new_legs` names, of each
    carried unit, the legs it failed that the tip before did not (`legs` of a lane's entry,
    `legs_in_report`), where both tips read them: a part of a ledger holds a gate and the legs
    it leans on, and one of those can turn red under the part's standing row."""
    lanes = record.get("lanes") or {}
    red = sorted(u for u, lane in lanes.items() if lane.get("outcome") == "red")
    if before is None:
        carried = [u for u in red if u in rowed]
        gone: list[str] = []
    else:
        was = before.get("lanes") or {}
        carried = [u for u in red if u in rowed and u in was and was[u].get("outcome") != "pass"]
        gone = sorted(u for u, lane in was.items() if lane.get("outcome") == "red" and u not in red)
    new_legs: dict[str, list[str]] = {}
    for u in carried:
        now_legs = lanes[u].get("legs")
        then = ((before or {}).get("lanes") or {}).get(u, {}).get("legs")
        if isinstance(now_legs, list) and isinstance(then, list):
            grew = [leg for leg in now_legs if leg not in then]
            if grew:
                new_legs[u] = grew
    return {"from": before.get("tip") if before is not None else None,
            "new": [u for u in red if u not in carried], "carried": carried, "gone": gone,
            "new_legs": new_legs}


def legs_in_report(report: str, lane_id: str) -> list[str] | None:
    """The legs the output of unit `lane_id` in a bx report says its ledger failed
    (`leg_words.failed_legs`), for a part of a lane parted by its legs; None for any other unit,
    one the report holds no output of, or an output that does not name them whole."""
    import runci_plan  # noqa: PLC0415 -- read on use: it reads the dispatch tables, which most commands need not
    import test_sets  # noqa: PLC0415

    lane, part = ledger.split_id(lane_id)
    if part is None or lane not in runci_plan.LEG_PARTED:
        return None
    output = test_sets.unit_outputs(report).get(lane_id)
    return leg_words.failed_legs("\n".join(output[0]), lane) if output is not None else None


def kept_legs(root: Path, lane_id: str, recs: list[dict]) -> list[str] | None:
    """The legs the newest failed run of `lane_id` among its receipts `recs` failed, read from the
    log that run kept in the store (`legs_in_report`); None when it kept none, or one that is not
    the bytes its name is the hash of."""
    if ledger.split_id(lane_id)[1] is None:
        return None
    fail = next((r for r in reversed(recs) if r.get("verdict") == "fail" and r.get("log_ref")), None)
    if fail is None:
        return None
    ref = str(fail["log_ref"])
    try:
        data = (ledger.store_root(root) / ref).read_bytes()
    except OSError:
        return None
    if hashlib.sha256(data).hexdigest() != Path(ref).stem:
        return None
    return legs_in_report(data.decode("utf-8", "replace"), lane_id)


def tip_lines(record: dict) -> list[str]:
    """What a tip's record says: a count per outcome, which of its reds are new and which carried
    (`turned`, in a record that holds it), then every lane that is not a pass."""
    lanes = record.get("lanes") or {}
    counts: dict[str, int] = {}
    for lane in lanes.values():
        counts[str(lane.get("outcome"))] = counts.get(str(lane.get("outcome")), 0) + 1
    said = ", ".join(f"{n} {o}" for o, n in sorted(counts.items())) or "no lane"
    out = [f"postsubmit: {str(record.get('tip'))[:12]} judged {record.get('ended')}: {said}"]
    turn = record.get("turned") if isinstance(record.get("turned"), dict) else None
    new, carried = set(), set()
    if turn is not None:
        new, carried = set(turn.get("new") or []), set(turn.get("carried") or [])
        since = str(turn["from"])[:12] if turn.get("from") else "no tip judged before"
        if new or carried:
            out.append(f"postsubmit: red at {str(record.get('tip'))[:12]}: "
                       f"new {' '.join(sorted(new)) if new else 'none'}; {len(carried)} carried from {since}")
        for unit, legs in sorted((turn.get("new_legs") or {}).items()):
            out.append(f"postsubmit: new red leg(s) in carried {unit}: {' '.join(legs)}")
        if turn.get("gone"):
            out.append(f"postsubmit: no longer red since {since}: {' '.join(turn['gone'])}")
    for lane_id in sorted(lanes):
        lane = lanes[lane_id]
        if lane.get("outcome") in ("pass", "deferred"):
            continue
        notes = (["new"] if lane_id in new else ["carried"] if lane_id in carried else []) \
            + (["same host"] if lane.get("same_host") else [])
        said_outcome = str(lane.get("outcome")) + (f" ({', '.join(notes)})" if notes else "")
        out.append(f"  {said_outcome:10} {lane_id}  digest {str(lane.get('digest'))[:12]}")
        if lane.get("held"):
            out.append(f"             {lane.get('observed')}: {lane['held']}")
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


class LaneReader:
    """The lane set, each lane's class and unit, and D(L, t), as `gate_ledger.LaneDigest` gives them
    to this module, read from `lane_digest.py` in a process of its own (see "What it holds").
    `units` are the units a command names (a unit, or a lane for every part of it): the lane set
    is those alone, and every unit where it is None."""

    def __init__(self, root: Path, units: list[str] | None = None,
                 run: Callable[[list[str]], tuple[int, str]] | None = None) -> None:
        self.root, self.units = root, units
        self.run = run or self._run
        self._digests: dict[tuple[str, str | None, str], str] = {}

    @staticmethod
    def _run(argv: list[str]) -> tuple[int, str]:
        # Its stderr is this command's: a reader that fails, or is stopped at its budget, says why there.
        done = subprocess.run(argv, stdout=subprocess.PIPE, text=True, check=False)
        return done.returncode, done.stdout

    def _ask(self, rev: str, decls_from: str | None, *words: str) -> str:
        code, said = self.run([sys.executable, "-I", str(LANE_DIGEST), "--root", str(self.root), "--rev", rev,
                               *([] if decls_from is None else ["--decls-from", decls_from]), *words])
        if code != 0:
            raise ledger.LedgerError(f"{LANE_DIGEST.name} could not read the lanes of {rev[:12]} "
                                     f"(exit {code}; its lines above say why)")
        return said

    def _keep(self, rev: str, decls_from: str | None, lane_id: str, digest: object) -> str:
        if not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest):
            raise ledger.LedgerError(f"{LANE_DIGEST.name} gave {lane_id} at {rev[:12]} no digest: {digest!r}")
        self._digests[(rev, decls_from, lane_id)] = digest
        return digest

    def lanes(self, rev: str, *, decls_from: str | None = None, judged: bool = True) -> list[dict]:
        if not judged:
            raise ledger.LedgerError("the postsubmit tier plans no tree that is only compared")
        out = []
        asked = ["--keyed", *([] if self.units is None else [",".join(self.units)])]
        # No unit is named by an empty list, where --keyed with no id is every unit.
        for line in self._ask(rev, decls_from, *asked).splitlines() if self.units != [] else ():
            lane = json.loads(line)
            self._keep(rev, decls_from, lane["id"], lane.pop("digest", None))
            out.append(lane)
        return out

    def digest(self, rev: str, lane_id: str, *, decls_from: str | None = None) -> str:
        kept = self._digests.get((rev, decls_from, lane_id))
        if kept is not None:
            return kept
        return self._keep(rev, decls_from, lane_id, self._ask(rev, decls_from, "--digest", lane_id).strip())

    def reader_version(self) -> str:
        return ledger.LaneDigest(self.root).reader_version()


def chosen(lane_ids: list[str], only: list[str] | None) -> list[str]:
    """The units of `lane_ids` that `only` names, in their order: one by its id, every part of a
    parted lane by the lane's; all of them when `only` is None. LedgerError for a name that is
    none of them."""
    if only is None:
        return lane_ids
    named: set[str] = set()
    for name in only:
        units_named = {i for i in lane_ids if name in (i, ledger.split_id(i)[0])}
        if not units_named:
            raise ledger.LedgerError(f"`{name}` names no unit of the tip's lane set")
        named |= units_named
    if not named:
        raise ledger.LedgerError("no unit is named")
    return [i for i in lane_ids if i in named]


def lane_facts(root: Path, provider, head_sha: str,
               only: list[str] | None = None) -> list[tuple[dict, str, list[dict]]]:
    """(lane, D(L, head), its receipts) for every lane of G(head), or those `only` names
    (`chosen`); an S lane's receipts are its samples."""
    out = []
    table = ledger.lane_table(provider, head_sha)
    for lane_id in chosen(sorted(table), only):
        lane = table[lane_id]
        digest = provider.digest(head_sha, lane_id)
        out.append((lane, digest, ledger.receipts(root, lane_id, digest)))
    return out


def plan(root: Path, provider, head: str, ids_out: Path | None, only: list[str] | None = None) -> int:
    head_sha = ledger.resolve(root, head)
    facts = lane_facts(root, provider, head_sha, only)
    carried = reds_before(root, facts, head_sha)
    rows = [(lane["id"], plan_state(lane["class"], ledger.verdicts_of(recs), sampled_here(recs, head_sha),
                                    bool(carried.get(lane["id"]))), digest, recs)
            for lane, digest, recs in facts]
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


def sample_rules(root: Path, rev: str) -> dict[str, tuple[int, int]]:
    """Each S lane's sample as the tree of `rev` declares it (`lane_decl.sample_rule`); a lane
    whose entry does not read is given none here, and `units` refuses it."""
    text = ledger.git(root, "show", f"{rev}:{lane_decl.DECL_PATH}", check=False)
    entries, _ = lane_decl.parse(text or "")
    return {e.id: rule for e in entries if (rule := lane_decl.sample_rule(e)) is not None}


def units(root: Path, provider, head: str, ids: list[str]) -> list[dict]:
    """The `bx --checks ci` units of `ids` at `head`: a D or E lane's unit
    (`gate_ledger.units_for_root`), and for an S lane one unit per run of its sample
    (`run_names`)."""
    head_sha = ledger.resolve(root, head)
    lanes = ledger.lane_table(provider, head_sha)
    rules = sample_rules(root, head_sha)
    sampled = [i for i in ids if i in lanes and lanes[i]["class"] == "S"]
    single = [i for i in ids if i not in sampled]
    out = ledger.units_for_root(root, provider, head_sha, single) if single else []
    for lane_id in sampled:
        lane = lanes[lane_id]
        if lane_id not in rules:
            raise ledger.LedgerError(f"lane {lane_id} is class S and {lane_decl.DECL_PATH} at "
                                     f"{head_sha[:12]} gives it no sample to run")
        out += [dict(lane["unit"], name=name) for name in run_names(lane_id, rules[lane_id][0])]
    return out


def sample_receipt(lane: dict, digest: str, rule: tuple[int, int], rows: dict[str, dict]) -> dict:
    """The fields of one sample's receipt that are its own: the verdict of the sample, the rule it
    was judged by, and each run as bx reported it (`gate_ledger.run_verdict`)."""
    runs = []
    for name in run_names(lane["id"], rule[0]):
        row = rows.get(name)
        verdict, exit_status, why = ledger.run_verdict(row) if row is not None else (
            "unmeasured", None, "bx reported no unit of it")
        host = row.get("host") if row is not None else None
        runs.append({"name": name, "verdict": verdict, "exit": exit_status, "unmeasured_why": why,
                     "host": host if isinstance(host, str) else None})
    verdict, why = sample_verdict([r["verdict"] for r in runs], rule)
    return {"verdict": verdict, "unmeasured_why": why, "digest": digest,
            "sample": {"runs": rule[0], "passes": rule[1], "taken": runs}}


def record_samples(root: Path, provider, mode: str, head_sha: str, results: Path, ids: list[str],
                   log: dict | None, started: str) -> int:
    """A receipt per sample of the S lanes `ids`, as `gate_ledger.record` writes one per run of a
    D or E lane (its fields, and the sample's of `sample_receipt`). A sample that is not a pass
    fails the call unless the tip's quarantine list holds the lane."""
    rows = ledger.rows_of(results)
    lanes = ledger.lane_table(provider, head_sha)
    rules = sample_rules(root, head_sha)
    entries = ledger.quarantine_at(root, head_sha)
    today = ledger.today_utc()
    failed = 0
    for lane_id in ids:
        lane, rule = lanes.get(lane_id), rules.get(lane_id)
        if lane is None or rule is None:
            print(f"  NO RESULT  {lane_id}: {'not in the lane set' if lane is None else 'no sample rule'}")
            failed += 1
            continue
        own = sample_receipt(lane, provider.digest(head_sha, lane_id), rule, rows)
        receipt = {
            "schema": ledger.SCHEMA, "lane": lane_id, "lane_id": lane_id, "part_or_leg": None,
            "class": "S", "digest": own["digest"], "manifest": lane.get("manifest"),
            "argv": list(lane["unit"].get("argv", [])), "verdict": own["verdict"], "exit": None,
            "unmeasured_why": own["unmeasured_why"], "ran": None,
            "log_sha256": log["sha256"] if log else None, "log_ref": log["ref"] if log else None,
            "host": None, "retried": None,
            "executor": {"kind": "author", "clone": ledger.clone_id(root)},
            "tools": lane.get("tools"), "started": started, "ended": ledger.now(), "commit": head_sha,
            "recorded_ns": ledger.recorded_ns(), "mode": mode, "reason": None, "sample": own["sample"],
        }
        ledger.write_receipt(root, receipt)
        passed = sum(1 for r in own["sample"]["taken"] if r["verdict"] == "pass")
        print(f"  {own['verdict']:10} {lane_id}  sample: {passed} of {rule[0]} runs passed, {rule[1]} needed"
              + (f" ({own['unmeasured_why']})" if own["unmeasured_why"] else ""))
        if own["verdict"] != "pass":
            entry = quarantine_gate.active(entries, lane_id, own["digest"], today)
            if entry is not None:
                print(f"  quarantined {lane_id}  {ledger.held_line(entry)}")
            else:
                failed += 1
    return 1 if failed else 0


def record(root: Path, provider, mode: str, head: str, results: Path, ids: list[str],
           log: Path | None, started: str) -> int:
    """`gate_ledger.record` for the D and E lanes of `ids`, `record_samples` for the S lanes."""
    kept = keep_log(root, log) if log is not None else None
    if log is not None and kept is None:
        print(f"postsubmit: no log at {log}; the receipts name none", file=sys.stderr)
    head_sha = ledger.resolve(root, head)
    classes = {i: lane["class"] for i, lane in ledger.lane_table(provider, head_sha).items()}
    sampled = [i for i in ids if classes.get(i) == "S"]
    single = [i for i in ids if i not in sampled]
    rc = ledger.record(root, provider, mode, head, results, single, None, started, log=kept) if single else 0
    if sampled:
        if not ledger.ran_at(root, head_sha, ledger.rows_of(results)):
            print("postsubmit: the checkout changed while the lanes ran (dirty, untracked or HEAD moved), "
                  "or the run judged another commit; no sample is recorded for bytes that were not the "
                  "ones judged", file=sys.stderr)
            return 1
        rc = max(rc, record_samples(root, provider, mode, head_sha, results, sampled, kept, started))
    return rc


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


#: How far back on main's first parents a tip's reds are compared with a judged tip: past it, a
#: gap in the judging is taken as none judged before, and only a row says a unit was red already.
BEFORE_DEPTH = 64


def judged_before(root: Path, tip: str) -> dict | None:
    """The newest record of the nearest tip before `tip` on main's first parents that was judged
    here, within `BEFORE_DEPTH` tips; None when none was."""
    for earlier in first_parents(root, tip, BEFORE_DEPTH)[1:]:
        rec = newest_record(root, earlier)
        if rec is not None:
            return rec
    return None


def rowed_at(root: Path, tip: str) -> set[str]:
    """The units `deploy/red-lanes.json` at `tip` holds a row of. A file that does not read holds
    none, so every red is said new rather than carried under rows nobody can read."""
    rows, problems = red_lanes.load(ledger.git(root, "show", f"{tip}:{red_lanes.RED_LANES}", check=False) or None)
    if problems:
        print(f"postsubmit: {red_lanes.RED_LANES} at {tip[:12]} does not read ({'; '.join(problems)}); "
              f"every red is said new", file=sys.stderr)
        return set()
    return {str(r.get("lane")) for r in rows}


def first_parents(root: Path, tip: str, depth: int) -> list[str]:
    """The tip and the `depth` tips of main before it, newest first."""
    return ledger.git(root, "rev-list", "--first-parent", f"--max-count={depth + 1}", tip).split()


def cache_key(lane_id: str, tree: str, decls_tree: str, tip_digest: str, reader: str) -> str:
    """The key a lane's digest at a commit is kept under between runs: the lane, the commit's tree,
    the tree whose declaration reads it, the lane's digest at the tip computed in this run, which
    holds the machine's toolchain, so a new toolchain misses every key kept before it, and the
    version of the reader that computes it, so a digest one reader made is never compared with
    another's."""
    return hashlib.sha256(f"{lane_id}\0{tree}\0{decls_tree}\0{tip_digest}\0{reader}".encode()).hexdigest()


class Digests:
    """D(L, c) for the commits a culprit search reads, read with the tip's declaration by this
    reader, kept in the store under `cache_key`: each step of a search is its own process and walks
    the same landings, and a digest costs a read of the commit's tree. These say which landings
    moved the lane's inputs, one reader comparing every commit; the receipts of a run at a commit are
    read by the digest that commit's own reader made (`own`), the key they were written under."""

    def __init__(self, root: Path, provider, lane_id: str, tip: str) -> None:
        self.root, self.provider, self.lane_id, self.tip = root, provider, lane_id, tip
        self.tip_digest = provider.digest(tip, lane_id, decls_from=tip)
        self.decls_tree = self.tree(tip)
        self.reader = provider.reader_version()
        self.dir = ledger.store_root(root) / TIPS_DIR / DIGESTS_DIR / ledger.safe(lane_id)
        self._own: dict[str, str] = {}

    def tree(self, commit: str) -> str:
        return ledger.git(self.root, "rev-parse", f"{commit}^{{tree}}").strip()

    def __call__(self, commit: str) -> str:
        if commit == self.tip:
            return self.tip_digest
        path = self.dir / (cache_key(self.lane_id, self.tree(commit), self.decls_tree,
                                     self.tip_digest, self.reader) + ".txt")
        if path.is_file():
            kept = path.read_text(encoding="utf-8").strip()
            if re.fullmatch(r"[0-9a-f]{64}", kept):
                return kept
        digest = self.provider.digest(commit, self.lane_id, decls_from=self.tip)
        ledger.publish(path, (digest + "\n").encode())
        return digest

    def own(self, commit: str) -> str:
        """The digest `commit`'s own reader makes of the lane with its own declaration
        (`dll_lanes.own_digests`): the key the receipts of a run at `commit` were written under."""
        if commit not in self._own:
            import dll_lanes  # noqa: PLC0415 -- read on use, as it imports this module

            try:
                got = dll_lanes.own_digests(self.root, commit, [self.lane_id]).get(self.lane_id)
            except dll_lanes.Refusal as exc:
                raise ledger.LedgerError(str(exc)) from exc
            if not isinstance(got, str):
                why = got.get("error") if isinstance(got, dict) else "it names no such unit"
                raise ledger.LedgerError(f"{commit[:12]}'s own reader cannot digest {self.lane_id}: {why}")
            self._own[commit] = got
        return self._own[commit]


def search_verdict(verdicts: list[str]) -> str | None:
    """What the culprit search reads at a digest: pass, fail, flaky (both there, never read as a
    pass) or None (nothing measured)."""
    return {"pass": "pass", "red": "fail", "flaky": "flaky"}.get(outcome(verdicts))


def lane_at(root: Path, digests: Digests, commit: str) -> tuple[str, str | None]:
    """D(L, commit) as the search compares it, and what the receipts of the commit's own key say
    (`Digests.own`), as `search_verdict` reads them."""
    digest = digests(commit)
    return digest, search_verdict(ledger.verdicts_of(ledger.receipts(root, digests.lane_id, digests.own(commit))))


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
    rows = [(good, digests[good], "pass")]
    rows += [(c, digests[c], str(verdicts[c])) for c in candidates if verdicts[c] is not None]
    if rows[-1][0] != tip_sha:
        rows.append((tip_sha, tip_digest, "fail"))
    here, texts = keep_repay(root, lane_id, tip_sha, good, commit, candidates, verdicts, rows, len(span))
    print(texts["decision.txt"].rstrip())
    print(repay_line(here))
    return NAMED


def keep_repay(root: Path, lane_id: str, tip: str, good: str, commit: str, candidates: list[str],
               verdicts: dict[str, str | None], rows: list[tuple[str, str, str]],
               landings: int) -> tuple[Path, dict[str, str]]:
    """Write the files of the round that repays a red whose culprit search named `commit`, under
    `postsubmit/repay/<lane>/<tip>/` of the store, with `culprit.json` (which `first_red` reads
    the culprit's Change-Id through); the directory and the texts. Every culprit search writes
    here, the fleet's (`culprit`) and the hosted push runs' (`scripts/lib/hosted_ranges.py`), so a
    repay has one shape whoever found it."""
    judged = sum(1 for c in candidates[:-1] if verdicts.get(c) is not None)
    subject = ledger.git(root, "log", "-1", "--format=%s", commit).strip()
    first = ledger.git(root, "rev-parse", f"{commit}^1", check=False).strip()
    commits = ledger.git(root, "log", "--no-merges", "--format=%h %s", f"{first}..{commit}").splitlines() \
        if first else []
    texts = repay_texts(lane_id, tip, good, landings, commit, subject, candidates, judged, rows, commits)
    here = ledger.store_root(root) / TIPS_DIR / REPAY_DIR / ledger.safe(lane_id) / tip
    here.mkdir(parents=True, exist_ok=True)
    for name, text in texts.items():
        (here / name).write_text(text, encoding="utf-8")
    (here / "culprit.json").write_text(json.dumps({
        "lane_id": lane_id, "tip": tip, "good": good, "culprit": commit,
        "candidates": candidates, "verdicts": verdicts,
        "digests": {c: d for c, d, _ in rows}}, indent=1, sort_keys=True) + "\n",
        encoding="utf-8")
    return here, texts


def repay_line(here: Path) -> str:
    """Where a repay's files are, and the `scripts/land.sh` line that files them with the fix."""
    return (f"postsubmit: the round's files are in {here}; land the fix with\n"
            f"  bash scripts/land.sh --commit <the fix's commit> -- --decision-file {here}/decision.txt "
            f"--verification-file {here}/verification.txt --carry-file {here}/carry.txt "
            f"--changes-file <the fix's changes> --impact <store section ids>")


def red_rows(rows: list[dict], record: dict, firsts: dict[str, tuple[str, str | None]],
             today: str) -> list[dict]:
    """`rows` with a row added for each unit the tip's `record` says is red (two failures at its
    digest; a quarantined, flaky or unmeasured unit is none) that has no row yet. `firsts` gives
    each such unit the first tip of main it failed at and that landing's Change-Id, when the culprit
    search named one; else the tip judged and no Change-Id."""
    out = list(rows)
    lanes = record.get("lanes") or {}
    for unit in record.get("red") or []:
        lane = lanes.get(unit) or {}
        if lane.get("outcome") != "red" or red_lanes.row_of(out, unit) is not None:
            continue
        tip, change = firsts.get(unit, (str(record.get("tip")), None))
        out.append({"lane": unit, "digest": lane.get("digest"), "tip": tip, "culprit": change,
                    "since": today})
    return out


def cleared_rows(rows: list[dict], record: dict, repaid: set[str]) -> list[dict]:
    """`rows` without the row of each unit the tip's `record` observed pass whose repay the tip
    carries (`repaid`): a repay's claim alone opens nothing, and neither does a pass of a unit
    nothing said it repays, which may be a flake of a red one."""
    lanes = record.get("lanes") or {}
    return [r for r in rows
            if not (r.get("lane") in repaid and (lanes.get(r.get("lane")) or {}).get("outcome") == "pass")]


def repaid_at(root: Path, row: dict, tip: str) -> bool:
    """Whether a commit main took after the row's first red tip, up to `tip`, says it repays the
    row's unit (`Repays: <unit>`, COMMIT_FORMAT.md 3a)."""
    said = ledger.git(root, "log", "--format=%B%x00", f"{row.get('tip')}..{tip}", check=False)
    return any(row.get("lane") in red_lanes.repays_of(m) for m in said.split("\0") if m.strip())


def first_red(root: Path, unit: str, tip: str) -> tuple[str, str | None]:
    """The first tip of main `unit` failed at, read from the culprit search's record at `tip`:
    the landing it named, with the Change-Id of the item that landing merged; the tip itself and
    none while the search has named no landing."""
    path = ledger.store_root(root) / TIPS_DIR / REPAY_DIR / ledger.safe(unit) / tip / "culprit.json"
    try:
        named = json.loads(path.read_text(encoding="utf-8")).get("culprit")
    except (OSError, ValueError, AttributeError):
        return tip, None
    if not (isinstance(named, str) and red_lanes.COMMIT.match(named)):
        return tip, None
    said = ledger.git(root, "log", "-1", "--format=%(trailers:key=Change-Id,valueonly,separator=%x20)",
                      f"{named}^2", check=False).split()
    change = next((c for c in said if red_lanes.CHANGE_ID.match(c)), None)
    return named, change


def judged_run(chain: list[str], judged: Callable[[str], bool]) -> int:
    """How many tips of `chain` (main's first parents, newest first) in a row from the newest the
    store holds a record of."""
    n = 0
    for tip in chain:
        if not judged(tip):
            break
        n += 1
    return n


def schedule_ready(root: Path, head: str, count: int) -> int:
    """0 when the sheriff's clone holds a record of each of the `count` newest tips of main, one
    after another: the condition for hosted CI to run on a schedule instead of on each push. 1
    while it does not; NOT_SHERIFF in any other clone, whose records are not the sheriff's."""
    if count < 1:
        raise ledger.LedgerError(f"--count is how many tips in a row, at least 1 (got {count})")
    if not is_sheriff(root):
        print(f"postsubmit: this clone is not the postsubmit sheriff's (git config {SHERIFF_KEY}); "
              f"its records do not say what the sheriff judged")
        return NOT_SHERIFF
    chain = first_parents(root, ledger.resolve(root, head), count - 1)
    n = judged_run(chain, lambda tip: newest_record(root, tip) is not None)
    for i, tip in enumerate(chain):
        print(f"  {tip[:12]}  {'judged' if i < n else 'not judged'}")
    if n < count:
        print(f"postsubmit: the sheriff judged {n} of the {count} newest tips of main in a row; hosted CI "
              f"stays on each push to main")
        return RED
    print(f"postsubmit: the sheriff judged the {count} newest tips of main; hosted CI may run daily")
    return GREEN


def is_sheriff(root: Path) -> bool:
    return ledger.git(root, "config", "--type=bool", "--get", SHERIFF_KEY, check=False).strip() == "true"


def rows(root: Path, head: str, write: Path) -> int:
    """As the sheriff's clone, the red rows of main the tip's record asks for (`red_rows`,
    `cleared_rows`), written to `write` when they differ from the tip's own file; any other clone
    writes none."""
    if not is_sheriff(root):
        print(f"postsubmit: this clone is not the postsubmit sheriff's (git config {SHERIFF_KEY}); "
              f"it writes no row of {red_lanes.RED_LANES}")
        return NOT_SHERIFF
    head_sha = ledger.resolve(root, head)
    rec = newest_record(root, head_sha)
    if rec is None:
        raise ledger.LedgerError(f"{head_sha[:12]} has no record; a tip is judged before its rows are written")
    text = ledger.git(root, "show", f"{head_sha}:{red_lanes.RED_LANES}", check=False) or None
    have, problems = red_lanes.load(text)
    if problems:
        raise ledger.LedgerError(f"{red_lanes.RED_LANES} at {head_sha[:12]} does not read: {'; '.join(problems)}")
    firsts = {unit: first_red(root, unit, rec["lanes"][unit].get("red_at") or head_sha) for unit in rec.get("red") or []}
    want = red_rows(have, rec, firsts, ledger.today_utc().isoformat())
    want = cleared_rows(want, rec, {str(r.get("lane")) for r in have if repaid_at(root, r, head_sha)})
    added = [r for r in want if red_lanes.row_of(have, r["lane"]) is None]
    gone = [r for r in have if red_lanes.row_of(want, str(r.get("lane"))) is None]
    if not added and not gone:
        print(f"postsubmit: {red_lanes.RED_LANES} at {head_sha[:12]} holds what the tip's record says")
        return ROWS_KEPT
    for row in gone:
        text = red_lanes.opened(text, str(row.get("lane")))
        print(f"postsubmit: {row.get('lane')} passed at {head_sha[:12]}, which carries its repay; its row "
              f"opens the queue again")
    for row in added:
        try:
            text = red_lanes.closed(text, row)
        except ValueError as exc:
            raise ledger.LedgerError(f"the row of {row['lane']} is not one {red_lanes.RED_LANES} holds: {exc}") from exc
        print(f"postsubmit: {row['lane']} is red on main since {str(row['tip'])[:12]}; its row closes the queue "
              f"to the landings that move it")
    write.write_text(text, encoding="utf-8")
    return ROWS_WRITTEN


def twin_passed(record: dict) -> bool:
    """Whether the twin's lane passed at the tip a record judged."""
    lane = (record.get("lanes") or {}).get(TWIN_LANE)
    return isinstance(lane, dict) and lane.get("outcome") == "pass"


def twin_ceilings(ledger_text: str, log_text: str) -> tuple[str, list[str]]:
    """The size ledger's text with each case's ceilings lowered to its reading in a log of the
    twin's lane, and a line per ceiling moved (`size_ledger_gate.lowered_text`); ValueError when
    the log carries no reading or one that is not of this ledger."""
    import size_ledger_gate  # noqa: E402  (its readers are heavy; only this step needs them)

    readings = size_ledger_gate.landing_readings(log_text)
    if not readings:
        raise ValueError(f"the log carries no `{size_ledger_gate.LANDING_LINE.strip()}` line")
    return size_ledger_gate.lowered_text(ledger_text, readings)


def ceilings(root: Path, head: str, log: Path | None, write: Path | None) -> int:
    """As the sheriff's clone, the size ledger's job ceilings at the tip lowered to the twin lane's
    passing reading in `log` (the unit's kept log), written to `write` when one moves. Without a
    log it prints the lane whose log it wants and says whether it wants one. Any other clone
    writes none."""
    if not is_sheriff(root):
        print(f"postsubmit: this clone is not the postsubmit sheriff's (git config {SHERIFF_KEY}); "
              f"it lowers no ceiling of {SIZE_LEDGER}", file=sys.stderr)
        return NOT_SHERIFF
    head_sha = ledger.resolve(root, head)
    rec = newest_record(root, head_sha)
    if rec is None:
        raise ledger.LedgerError(f"{head_sha[:12]} has no record; a tip is judged before its ceilings move")
    if not twin_passed(rec):
        print(f"postsubmit: {TWIN_LANE} did not pass at {head_sha[:12]}; no ceiling of {SIZE_LEDGER} "
              f"moves", file=sys.stderr)
        return CEILINGS_UNREAD
    if log is None or write is None:
        print(TWIN_LANE)
        return CEILINGS_KEPT
    text = ledger.git(root, "show", f"{head_sha}:{SIZE_LEDGER}")
    try:
        lowered, said = twin_ceilings(text, log.read_text(encoding="utf-8", errors="replace"))
    except (OSError, ValueError) as exc:
        print(f"postsubmit: {TWIN_LANE}'s reading at {head_sha[:12]} cannot lower {SIZE_LEDGER}: {exc}",
              file=sys.stderr)
        return CEILINGS_UNREAD
    if not said:
        print(f"postsubmit: {SIZE_LEDGER} at {head_sha[:12]} holds {TWIN_LANE}'s reading already")
        return CEILINGS_KEPT
    write.write_text(lowered, encoding="utf-8")
    for line in said:
        print(f"postsubmit: lowered {line}")
    return CEILINGS_WRITTEN


def keep_flake(root: Path, lane_id: str, digest: str, recs: list[dict]) -> Path:
    """The flake record of a lane at a digest, in the store by its SHA-256; the same receipts
    give the same name, so a tip that shares the digest adds nothing."""
    data = ledger.encode(flake_record(lane_id, digest, recs, [receipt_id(r) for r in recs]))
    path = (ledger.store_root(root) / TIPS_DIR / FLAKES_DIR / ledger.safe(lane_id) / digest
            / (hashlib.sha256(data).hexdigest() + ".json"))
    ledger.publish(path, data)
    return path


def retry(root: Path, provider, head: str, ids: list[str], results: Path, out: Path) -> int:
    """Write to `out` one line per lane of `ids` whose one verdict at its digest is a fail and that
    no tip before confirmed red, those to confirm: the lane id, a tab, `unit` or `sample`, a tab, and the file of its first run's
    observation (empty when bx observed none), written beside `out`. The possibly empty field is
    last, since `read` joins adjacent tabs. A D or E lane is confirmed as one unit
    (`bx --unit --confirm`); an S lane by a second sample, whose runs are units of their own, so
    there is no one observation to confirm."""
    head_sha = ledger.resolve(root, head)
    wanted = set(ids)
    rows: dict[str, dict] = {}
    if results.is_file():
        for line in results.read_text(encoding="utf-8").splitlines():
            if line.strip():
                row = json.loads(line)
                rows[str(row.get("name"))] = row
    facts = [f for f in lane_facts(root, provider, head_sha) if f[0]["id"] in wanted]
    carried = reds_before(root, facts, head_sha)
    again = [(lane["id"], lane["class"]) for lane, _, recs in facts
             if retry_wanted(ledger.verdicts_of(recs), bool(carried.get(lane["id"])))]
    lines = []
    for lane_id, cls in again:
        seen = observation(rows.get(lane_id, {})) if cls != "S" else None
        path = ""
        if seen is not None:
            obs = out.with_name(f"{out.name}.{ledger.safe(lane_id)}.observed")
            obs.write_text(json.dumps(seen, sort_keys=True), encoding="utf-8")
            path = str(obs)
        lines.append(again_line(lane_id, cls, path))
    out.write_text("".join(line + "\n" for line in lines), encoding="utf-8")
    if again:
        print(f"postsubmit: {', '.join(i for i, _ in again)} failed once at {head_sha[:12]}; run once "
              f"more to tell a red from a flake")
    return 0


def again_line(lane_id: str, cls: str, observed: str) -> str:
    """One line of `retry`'s file (its docstring says the fields)."""
    return f"{lane_id}\t{'sample' if cls == 'S' else 'unit'}\t{observed}"


def quarantined(outcome_word: str, entry: dict | None) -> str:
    """A lane's outcome once the tip's quarantine list is read: a red or a flake of a lane the list
    holds is an observation (RFC 0001, 8.3), which keeps nothing from green."""
    return "quarantined" if entry is not None and outcome_word in ("red", "flaky") else outcome_word


class Clock(NamedTuple):
    """What `close` reads of the time: the date a quarantine row is held to, and a record's time and
    order. `main` hands the ledger's, the selftest a time of its own."""
    today: Callable[[], datetime.date]
    now: Callable[[], str]
    recorded_ns: Callable[[], int]


def close(root: Path, provider, head: str, clock: Clock, red_out: Path | None = None,
          only: list[str] | None = None, outcomes: Path | None = None) -> int:
    """Each lane's outcome at the tip, said and written as the tip's record; of the units `only`
    names, said alone, as a tip is judged when every lane of it is. `outcomes` is given the same
    record, for a caller that asked for those units (`postsubmit_forms.py`). `red_out` names the
    reds whose landing is to be found: one red at a tip before had its own search there (`red_at`)."""
    head_sha = ledger.resolve(root, head)
    entries = ledger.quarantine_at(root, head_sha)
    today = clock.today()
    lanes: dict[str, dict] = {}
    facts = lane_facts(root, provider, head_sha, only)
    carried = reds_before(root, facts, head_sha)
    for lane, digest, recs in facts:
        lanes[lane["id"]] = {
            "class": lane["class"],
            "digest": digest,
            "outcome": outcome(ledger.verdicts_of(recs), lane["class"], sampled_here(recs, head_sha)),
            "receipts": [receipt_id(r) for r in recs],
            "hosts": [r.get("host") for r in recs if r.get("verdict") in ("pass", "fail")],
        }
        if lanes[lane["id"]]["outcome"] == "red" and same_host(recs):
            lanes[lane["id"]]["same_host"] = True
        if lanes[lane["id"]]["outcome"] == "red":
            if carried.get(lane["id"]):
                lanes[lane["id"]]["red_at"] = carried[lane["id"]]
            legs = kept_legs(root, lane["id"], recs)
            if legs is not None:
                lanes[lane["id"]]["legs"] = legs
        if lanes[lane["id"]]["outcome"] == "flaky":
            kept = keep_flake(root, lane["id"], digest, recs)
            print(f"postsubmit: {lane['id']} is flaky at digest {digest[:12]}; both runs: {kept}")
        entry = quarantine_gate.active(entries, lane["id"], digest, today)
        said = quarantined(lanes[lane["id"]]["outcome"], entry)
        if said != lanes[lane["id"]]["outcome"]:
            lanes[lane["id"]].update(outcome=said, observed=lanes[lane["id"]]["outcome"],
                                     held=ledger.held_line(entry) if entry else None)
    rec = tip_record(head_sha, lanes, clock.now(), clock.recorded_ns())
    if only is None:
        rec["turned"] = turned(judged_before(root, head_sha), rec, rowed_at(root, head_sha))
        data = ledger.encode(rec)
        ledger.publish(tips_dir(root, head_sha) / (hashlib.sha256(data).hexdigest() + ".json"), data)
    for line in tip_lines(rec):
        print(line)
    if only is not None:
        for lane_id in sorted(i for i, lane in lanes.items() if lane["outcome"] == "pass"):
            print(f"  pass       {lane_id}  digest {lanes[lane_id]['digest'][:12]}")
    if outcomes is not None:
        outcomes.write_bytes(ledger.encode(rec))
    if red_out is not None:
        red_out.write_text(",".join(i for i in rec["red"] if lanes[i].get("outcome") == "red"
                                    and "red_at" not in lanes[i]), encoding="utf-8")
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
    got = ledger.verdicts_of([receipt("pass"), receipt("unmeasured"), receipt("fail")])
    expect("an unmeasured run is no verdict", got == ["pass", "fail"], got)

    # Red when a lane with a pass is run again, or one with a fail or nothing is inherited.
    cases = [("D", [], "run"), ("E", ["pass"], "inherited"), ("D", ["pass", "pass"], "inherited"),
             ("D", ["fail"], "run"), ("E", ["pass", "fail"], "flaky"), ("D", ["fail", "pass"], "flaky"),
             ("D", ["fail", "fail"], "red"), ("S", [], "run"), ("S", ["fail"], "run"),
             ("S", ["fail", "fail"], "red"), ("S", ["fail", "pass"], "flaky"), ("S", ["pass"], "deferred")]
    for cls, verdicts, want in cases:
        got = plan_state(cls, verdicts)
        expect(f"plan of class {cls} over {verdicts} is {want}", got == want, got)
    # Red when a passing sample taken at another tip is reused as a pass here, or one taken at this
    # tip is run again.
    expect("an S lane sampled at this tip is not run again", plan_state("S", ["pass"], True) == "inherited")
    expect("a D lane's pass is inherited wherever it was judged", plan_state("D", ["pass"], False) == "inherited")
    for verdicts, here, want in ((["pass"], False, "deferred"), (["pass"], True, "pass"), (["fail", "fail"], False, "red"),
                                 (["pass", "fail"], False, "flaky"), ([], False, "unmeasured")):
        got = outcome(verdicts, "S", here)
        expect(f"an S lane over {verdicts} sampled here {here} reads {want}", got == want, got)
    expect("only a pass at the tip's commit is a sample taken here",
           sampled_here([receipt("pass", "a" * 40), receipt("fail", "b" * 40)], "a" * 40)
           and not sampled_here([receipt("fail", "a" * 40), receipt("pass", "b" * 40)], "a" * 40))

    # Red when a sample is judged by anything but at least `passes` of its runs passing, or a run
    # bx reported nothing of counts as a pass or a fail.
    for runs, rule, want in ((["pass"] * 5, (5, 5), "pass"), (["pass"] * 4 + ["fail"], (5, 5), "fail"),
                             (["pass"] * 4 + ["fail"], (5, 4), "pass"), (["pass"] * 4 + ["unmeasured"], (5, 5), "unmeasured"),
                             (["pass"] * 4, (5, 5), "unmeasured"), (["pass", "fail", "fail"], (3, 2), "fail"),
                             (["pass", "unmeasured", "fail"], (3, 2), "unmeasured")):
        got = sample_verdict(runs, rule)
        expect(f"a sample of {runs} under {rule} is {want}", got[0] == want and (got[1] is None) == (want != "unmeasured"), got)
    expect("a sample's runs are units of their own names", run_names("M", 3) == ["M.run1", "M.run2", "M.run3"])
    lane_m = {"id": "M", "class": "S", "unit": {"name": "M", "argv": ["run", "M"]}}
    rows_m = {"M.run1": {"name": "M.run1", "exit": 0, "state": "pass", "host": "h1"},
              "M.run2": {"name": "M.run2", "exit": 1, "state": "fail", "host": "h2"}}
    own = sample_receipt(lane_m, "d" * 64, (3, 2), rows_m)
    # Red when a run bx did not report is dropped from the sample instead of kept as unmeasured.
    expect("a sample receipt keeps every run, a missing one unmeasured, and the rule",
           [r["verdict"] for r in own["sample"]["taken"]] == ["pass", "fail", "unmeasured"]
           and own["sample"]["taken"][2]["unmeasured_why"] == "bx reported no unit of it"
           and own["sample"]["taken"][0]["host"] == "h1" and (own["sample"]["runs"], own["sample"]["passes"]) == (3, 2)
           and own["verdict"] == "unmeasured", own)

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

    # Red when a lane main already knows is red is asked twice, when a red nobody confirmed or one a
    # pass came after is taken as known, or when a digest judged only off main's tips is read.
    expect("one fail of a lane red before is red, not run again, and one of any other lane is run again",
           plan_state("D", ["fail"], False, True) == "red" and plan_state("D", ["fail"]) == "run"
           and plan_state("D", [], False, True) == "run" and plan_state("D", ["fail", "pass"], False, True) == "flaky"
           and not retry_wanted(["fail"], True) and retry_wanted(["fail"]))

    def runs(*rows: tuple[str, str, str]) -> list[dict]:
        return [{"commit": c, "digest": d, "verdict": v} for c, d, v in rows]
    for what, recs, want in (
            ("confirmed at the tip before", runs(("t3", "c", "fail"), ("t3", "c", "fail")), "t3"),
            ("failed once since it was confirmed", runs(("t1", "a", "fail"), ("t1", "a", "fail"), ("t2", "b", "fail"),
                                                        ("t3", "c", "fail")), "t1"),
            ("failed once and never confirmed", runs(("t2", "b", "fail")), ""),
            ("passed since it was confirmed", runs(("t1", "a", "fail"), ("t1", "a", "fail"), ("t2", "b", "pass")), ""),
            ("flaky since it was confirmed", runs(("t1", "a", "fail"), ("t1", "a", "fail"), ("t2", "b", "fail"),
                                                  ("t2", "b", "pass")), ""),
            ("confirmed on a branch alone", runs(("x", "a", "fail"), ("x", "a", "fail")), ""),
            ("never judged", [], "")):
        got = confirmed_at(recs, ["t3", "t2", "t1"])
        expect(f"a lane {what} is known red from {want or 'nowhere'}", got == want, got)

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

    # Red when the field that may be empty is not last: `read` joins adjacent tabs, and the shell
    # would read an S lane's kind as its observation.
    expect("a confirmation line ends on the observation, its kind before it",
           again_line("M", "S", "") == "M\tsample\t" and again_line("A", "D", "/o") == "A\tunit\t/o")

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
    # Red when a quarantined lane's line stops saying what it observed and which entry holds it.
    said = ledger.held_line({"lane": "Q", "scope": "lane", "debt": "D-1", "expires": "2026-12-31"})
    shown = tip_lines(tip_record("a" * 40, {"Q": {"outcome": "quarantined", "observed": "red", "held": said,
                                                  "digest": "d" * 64}}, "t", 1))
    expect("a quarantined lane prints what it observed and the entry's line",
           any(line.strip() == f"red: {said}" for line in shown) and "debt D-1" in said, shown)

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

    # Red when a kept digest outlives a new toolchain or a new reader, or two lanes or trees share a key.
    key = cache_key("A", "t" * 40, "u" * 40, "1" * 64, "r")
    expect("a kept digest is keyed by lane, tree, declaring tree, the tip's digest and the reader",
           len({key, cache_key("B", "t" * 40, "u" * 40, "1" * 64, "r"), cache_key("A", "s" * 40, "u" * 40, "1" * 64, "r"),
                cache_key("A", "t" * 40, "v" * 40, "1" * 64, "r"), cache_key("A", "t" * 40, "u" * 40, "2" * 64, "r"),
                cache_key("A", "t" * 40, "u" * 40, "1" * 64, "q")}) == 6
           and key == cache_key("A", "t" * 40, "u" * 40, "1" * 64, "r"))

    # Red when the culprit search reads a commit's receipts by the digest it compares commits with
    # and not by the one the commit's own reader made, the key a run there wrote them under.
    import git_tree  # noqa: PLC0415

    fake = ("def digest(root, rev, unit):\n    return 'own-' + unit + '-' + rev[:7]\n")

    class Running:
        def digest(self, commit: str, lane_id: str, *, decls_from: str | None = None) -> str:
            return hashlib.sha256(f"running {commit} {lane_id}".encode()).hexdigest()

        def reader_version(self) -> str:
            return "r"

    with git_tree.Fixture() as fx:
        before = fx.commit({"scripts/lib/lane_digest.py": fake})
        after = fx.commit({"scripts/lib/lane_digest.py": fake.replace("'own-'", "'mine-'")})
        searched = Digests(fx.root, Running(), "L", after)
        base = {"lane": "L", "lane_id": "L", "class": "D", "exit": 0, "commit": before}
        ledger.write_receipt(fx.root, {**base, "digest": searched.own(before), "verdict": "pass"})
        ledger.write_receipt(fx.root, {**base, "digest": searched(before), "verdict": "fail", "exit": 1})
        got = lane_at(fx.root, searched, before)
        expect("a commit's receipts are read by its own reader's digest, compared by this reader's",
               got == (searched(before), "pass") and searched.own(before) == f"own-L-{before[:7]}"
               and searched.own(after) == f"mine-L-{after[:7]}", (got, searched.own(before)))

    # Red when a receipt's name in the tip record is not the name the store gives it.
    r = receipt("pass")
    expect("a receipt is named by the SHA-256 of its bytes",
           receipt_id(r) == hashlib.sha256(ledger.encode(r)).hexdigest())

    # Red when a unit red at the tip gets no row, a unit that already has one gets a second, a
    # unit only unmeasured, flaky or quarantined gets one, or the culprit's tip and Change-Id are
    # not the row's.
    tip = "e" * 40
    record = {"tip": tip, "red": ["A", "B", "C", "D"],
              "lanes": {"A": {"outcome": "red", "digest": "1" * 64},
                        "B": {"outcome": "red", "digest": "2" * 64},
                        "C": {"outcome": "unmeasured", "digest": "3" * 64},
                        "D": {"outcome": "quarantined", "observed": "red", "digest": "4" * 64},
                        "E": {"outcome": "flaky", "digest": "5" * 64}}}
    kept = [{"lane": "B", "digest": "9" * 64, "tip": "d" * 40, "culprit": None, "since": "2026-12-01"}]
    got = red_rows(kept, record, {"A": ("c" * 40, "I" + "a" * 40)}, "2026-12-05")
    expect("a unit red at the tip gets one row, at the first tip it failed at, and no other unit does",
           got == kept + [{"lane": "A", "digest": "1" * 64, "tip": "c" * 40, "culprit": "I" + "a" * 40,
                           "since": "2026-12-05"}], got)
    unnamed = red_rows([], record, {}, "2026-12-05")
    expect("a red unit whose culprit is not named is red since the tip judged, with no culprit",
           [(r["lane"], r["tip"], r["culprit"]) for r in unnamed] == [("A", tip, None), ("B", tip, None)], unnamed)
    # Red when a row is opened by a pass with no repay, by a repay with no pass (the unit still red
    # or unmeasured), or kept after a pass of the unit at a tip that carries its repay.
    seen = {"tip": tip, "lanes": {"A": {"outcome": "pass"}, "B": {"outcome": "red"},
                                  "C": {"outcome": "pass"}, "D": {"outcome": "unmeasured"}}}
    open_rows = [{"lane": u} for u in ("A", "B", "C", "D")]
    expect("only a pass at a tip that carries the unit's repay opens its row",
           cleared_rows(open_rows, seen, {"A", "B", "D"}) == [{"lane": "B"}, {"lane": "C"}, {"lane": "D"}],
           cleared_rows(open_rows, seen, {"A", "B", "D"}))
    # Red when a tip judged after a gap counts toward the run, or the run does not stop at the
    # first tip with no record.
    judged = {"a", "b", "d"}
    expect("the sheriff's run is the judged tips from the newest, stopping at the first gap",
           judged_run(["a", "b", "c", "d"], judged.__contains__) == 2
           and judged_run(["c", "a"], judged.__contains__) == 0
           and judged_run(["a", "b", "d"], judged.__contains__) == 3)
    try:
        held = all(red_lanes.closed(None, r) for r in got[1:] + unnamed)
    except ValueError as exc:
        held = False
        print(f"postsubmit selftest: {exc}", file=sys.stderr)
    expect("every row written is one the red lanes file holds", held)

    # Red when the sheriff lowers the ratchet at a tip where the twin's lane did not pass, or reads
    # another line of its log as the reading, or moves a ceiling up.
    expect("the twin's ceilings move only at a tip where its lane passed",
           twin_passed({"lanes": {TWIN_LANE: {"outcome": "pass"}}})
           and not twin_passed({"lanes": {TWIN_LANE: {"outcome": "red"}}})
           and not twin_passed({"lanes": {}}))
    small_ledger = ('{\n  "jobs": {\n    "ceilings": {\n      "c": {\n        "date": "2026-12-01",\n'
                    '        "wz_at_most": {"a": 10, "b": 10}\n      }\n    }\n  }\n}\n')
    twin_log = ("  size-ledger: c: something else\n"
                '  size-ledger-landing: {"case": "c", "date": "2026-12-08", "jobs": {"a": 7, "b": 10}}\n')
    got = twin_ceilings(small_ledger, twin_log)
    expect("the sheriff lowers each ceiling to the twin's reading and raises none",
           got[1] == ["c: job a 10 -> 7"] and json.loads(got[0])["jobs"]["ceilings"]["c"]
           == {"date": "2026-12-08", "wz_at_most": {"a": 7, "b": 10}}, got)
    red_log = twin_log.replace('"b": 10', '"b": 11')
    expect("a reading with a job over its ceiling lowers none of its case's ceilings",
           twin_ceilings(small_ledger, red_log) == (small_ledger, []))
    try:
        twin_ceilings(small_ledger, "no reading here\n")
        expect("a log with no reading lowers nothing", False)
    except ValueError:
        expect("a log with no reading lowers nothing", True)
    # Red when a unit that turns red at a tip where others are already red is not said new: the
    # count of red lanes moves by one and nothing names it. Red too when a unit is carried that has
    # no row (nothing on main says it is red, so no search was asked for its culprit), or that
    # passed at the tip before, or when the carried set holds a unit the tip before did not fail.
    before = {"tip": "a" * 40, "lanes": {"C0:x": {"outcome": "red"}, "C0:y": {"outcome": "red"},
                                         "C0:z": {"outcome": "pass"}, "C0:w": {"outcome": "unmeasured"}}}
    now = {"C0:x": {"outcome": "red"}, "C0:y": {"outcome": "red"}, "C0:z": {"outcome": "red"},
           "C0:w": {"outcome": "red"}, "C0:v": {"outcome": "red"}, "C0:u": {"outcome": "pass"}}
    got = turned(before, tip_record("b" * 40, now, "t", 2), {"C0:x", "C0:z", "C0:w"})
    expect("a unit red at the tip is carried only when the tip before did not pass it and it has a row",
           got == {"from": "a" * 40, "new": ["C0:v", "C0:y", "C0:z"], "carried": ["C0:w", "C0:x"], "gone": [],
                  "new_legs": {}},
           got)
    said = tip_lines({**tip_record("b" * 40, now, "t", 2), "turned": got})
    expect("the tip's lines name each new red and count the carried ones",
           any(line.startswith("postsubmit: red at bbbbbbbbbbbb: new C0:v C0:y C0:z; 2 carried from aaaaaaaaaaaa")
               for line in said)
           and "  red (new)  C0:v  digest None" in said and "  red (carried) C0:x  digest None" in said, said)
    walk = [{"tip": "1" * 40, "lanes": {"A": {"outcome": "red"}, "B": {"outcome": "red"}}},
            {"tip": "2" * 40, "lanes": {"A": {"outcome": "red"}, "B": {"outcome": "pass"}, "C": {"outcome": "red"}}},
            {"tip": "3" * 40, "lanes": {"A": {"outcome": "pass"}, "B": {"outcome": "red"}, "C": {"outcome": "red"}}},
            {"tip": "4" * 40, "lanes": {"B": {"outcome": "red"}, "C": {"outcome": "red"}, "D": {"outcome": "red"}}}]
    rowed = {"A", "B", "C"}
    held, why = True, []
    prev, carried_before = walk[0], None
    for rec in walk[1:]:
        step = turned(prev, rec, rowed)
        red_before = {u for u, lane in ((prev or {}).get("lanes") or {}).items() if lane.get("outcome") != "pass"}
        if not set(step["carried"]) <= red_before or not set(step["carried"]) <= rowed:
            held, why = False, why + [rec["tip"][:1], step]
        if carried_before is not None and not set(step["carried"]) <= carried_before | set(prev_new):
            held, why = False, why + [rec["tip"][:1], step]
        prev, carried_before, prev_new = rec, set(step["carried"]), step["new"]
    expect("the carried set only shrinks: it takes a unit only from the tip before's carried or new reds, "
           "and only one with a row", held and turned(walk[2], walk[3], rowed)["new"] == ["D"]
           and turned(walk[0], walk[1], rowed) == {"from": "1" * 40, "new": ["C"], "carried": ["A"], "gone": ["B"],
                                                "new_legs": {}},
           why or turned(walk[2], walk[3], rowed))
    expect("with no tip judged before, a red unit with a row is carried and one without is new",
           turned(None, walk[1], {"A"}) == {"from": None, "new": ["C"], "carried": ["A"], "gone": [], "new_legs": {}},
           turned(None, walk[1], {"A"}))

    # Red when a leg that turns red inside a part already red is not said: the part's row stands
    # and its count of reds does not move. Red too when legs are compared with a tip whose legs
    # of that part were not read, which would call every leg new.
    before = {"tip": "a" * 40, "lanes": {"C0:p": {"outcome": "red", "legs": ["a"]},
                                         "C0:q": {"outcome": "red"}, "C0:r": {"outcome": "red", "legs": ["c"]}}}
    now = {"C0:p": {"outcome": "red", "legs": ["a", "a.check"]}, "C0:q": {"outcome": "red", "legs": ["b"]},
           "C0:r": {"outcome": "red", "legs": ["c"]}}
    got = turned(before, tip_record("b" * 40, now, "t", 2), {"C0:p", "C0:q", "C0:r"})
    expect("a leg red now that the tip before did not fail in a carried part is a new leg",
           got["carried"] == ["C0:p", "C0:q", "C0:r"] and got["new_legs"] == {"C0:p": ["a.check"]}, got)
    said = tip_lines({**tip_record("b" * 40, now, "t", 2), "turned": got})
    expect("the tip's lines name a new leg of a carried part",
           "postsubmit: new red leg(s) in carried C0:p: a.check" in said, said)
    report = ("[fail 1] C0:p\n    | gate says no\n    | runci legs failed: C0 a.check\n"
              "    | runci legs closed: C0 1\n[fail 1] C0:q\n    | runci legs failed: C0 b\n[pass 0] C1\n")
    expect("the legs a part failed are read from its own output in the run's report, and none from "
           "an output that lost the count or a lane not parted by its legs",
           legs_in_report(report, "C0:p") == ["a.check"] and legs_in_report(report, "C0:q") is None
           and legs_in_report(report, "C1") is None and legs_in_report(report, "C0:z") is None,
           [legs_in_report(report, u) for u in ("C0:p", "C0:q", "C1")])

    # Red when a tip's reds are compared with a tip judged after it or off main's first parents, with
    # no tip when one before it was judged past a gap, or when a red-lanes file that does not read
    # gives rows: those reds would be carried under rows nobody can read.
    import contextlib  # noqa: PLC0415
    import io  # noqa: PLC0415
    import tempfile  # noqa: PLC0415 -- the selftest's own repository

    def quiet(fn):
        with contextlib.redirect_stderr(io.StringIO()):
            return fn()

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)

        def sh(*args: str) -> str:
            return ledger.git(root, "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false",
                              "-c", "core.hooksPath=/dev/null", *args)

        def at(rows: str | None) -> str:
            if rows is not None:
                (root / "deploy").mkdir(exist_ok=True)
                (root / red_lanes.RED_LANES).write_text(rows, encoding="utf-8")
            sh("commit", "-q", "--allow-empty", "-m", "c")
            if rows is not None:
                sh("add", "-A")
                sh("commit", "-q", "--amend", "-m", "c")
            return ledger.resolve(root, "HEAD")

        def judge(tip: str, n: int) -> None:
            data = ledger.encode(tip_record(tip, {"A": {"outcome": "red"}}, "t", n))
            ledger.publish(tips_dir(root, tip) / (hashlib.sha256(data).hexdigest() + ".json"), data)

        sh("init", "-q", "-b", "main")
        one = {"lane": "A", "digest": "1" * 64, "tip": "c" * 40, "culprit": None, "since": "2026-12-13"}
        c1 = at(None)
        c2 = at(None)
        c3 = at(red_lanes.closed(None, one))
        c4 = at("{not json")
        judge(c1, 1)
        judge(c2, 2)
        judge(c4, 3)
        report = b"[fail 1] C0:p\n    | runci legs failed: C0 a\n    | runci legs closed: C0 1\n"
        ref = f"{ledger.LOGS_DIR}/{hashlib.sha256(report).hexdigest()}.log"
        ledger.publish(ledger.store_root(root) / ref, report)
        forged = f"{ledger.LOGS_DIR}/{'0' * 64}.log"
        ledger.publish(ledger.store_root(root) / forged, report)
        failed_run = {"verdict": "fail", "log_ref": ref}
        expect("a red part's legs are read from the log its newest failed run kept, and from no forged "
               "log, no passing run and no lane that is not a part",
               kept_legs(root, "C0:p", [failed_run, {"verdict": "pass", "log_ref": forged}]) == ["a"]
               and kept_legs(root, "C0:p", [{"verdict": "fail", "log_ref": forged}]) is None
               and kept_legs(root, "C0:p", [{"verdict": "pass", "log_ref": ref}]) is None
               and kept_legs(root, "C0", [failed_run]) is None,
               kept_legs(root, "C0:p", [failed_run]))
        found = judged_before(root, c4)
        expect("the tip judged before is the nearest judged first parent, past a gap",
               found is not None and found.get("tip") == c2 and judged_before(root, c1) is None,
               (found or {}).get("tip"))
        expect("the rows at a tip are the units its red-lanes file holds; a file that does not read holds none",
               quiet(lambda: (rowed_at(root, c3), rowed_at(root, c4), rowed_at(root, c1)))
               == ({"A"}, set(), set()), quiet(lambda: (rowed_at(root, c3), rowed_at(root, c4))))

    # Red when a part's failure is said of another part, a run over some units writes the tip's
    # record (the tip would read as judged), a name that is no unit reads as green, or a lane's
    # id misses a part of it. `Vasan:a.x` failed twice, `Vasan:b.y` passed, `Other` has no run.
    parts_set = ["Other", "Vasan:a.x", "Vasan:b.y"]

    class Parts:
        def lanes(self, rev: str, decls_from: str | None = None, judged: bool = True) -> list[dict]:
            return [{"id": i, "class": "D", "unit": {"name": i, "argv": ["run", i]}} for i in parts_set]

        def digest(self, rev: str, lane_id: str, decls_from: str | None = None) -> str:
            return hashlib.sha256(lane_id.encode()).hexdigest()

    with tempfile.TemporaryDirectory() as tmp:
        root, provider = Path(tmp), Parts()
        ledger.git(root, "init", "-q", "-b", "main")
        ledger.git(root, "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false",
                   "-c", "core.hooksPath=/dev/null", "commit", "-q", "--allow-empty", "-m", "c")
        tip = ledger.resolve(root, "HEAD")
        for n, (lane_id, verdict) in enumerate((("Vasan:a.x", "fail"), ("Vasan:a.x", "fail"), ("Vasan:b.y", "pass"))):
            ledger.write_receipt(root, {
                "schema": ledger.SCHEMA, "lane": "Vasan", "lane_id": lane_id, "part_or_leg": lane_id[6:],
                "class": "D", "digest": provider.digest(tip, lane_id), "verdict": verdict, "commit": tip,
                "host": f"h{n}", "ended": f"t{n}", "recorded_ns": n + 1, "mode": "postsubmit"})
        red_out = root / "red"
        clock = Clock(lambda: datetime.date(2026, 1, 2), lambda: "2026-01-02T00:00:00Z", lambda: 9)

        def told(fn) -> tuple[object, str]:
            said = io.StringIO()
            with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
                try:
                    got = fn()
                except ledger.LedgerError as exc:
                    got = str(exc)
            return got, said.getvalue()

        kept = root / "outcomes.json"
        code, said = told(lambda: close(root, provider, tip, clock, red_out, ["Vasan"], kept))
        read = json.loads(kept.read_text(encoding="utf-8"))
        expect("who asked for the units is given each one's outcome and the tip",
               read["tip"] == tip and {i: r["outcome"] for i, r in read["lanes"].items()}
               == {"Vasan:a.x": "red", "Vasan:b.y": "pass"}, read)
        expect("a lane's id judges every part of it: the red one is red and the other says its pass",
               code == RED and red_out.read_text(encoding="utf-8") == "Vasan:a.x"
               and any(ln.split()[:2] == ["red", "Vasan:a.x"] for ln in said.splitlines())
               and any(ln.split()[:2] == ["pass", "Vasan:b.y"] for ln in said.splitlines())
               and "Other" not in said, (code, said))
        # The next tip, which moved what each part reads: the red part failed there once, the other too.
        ledger.git(root, "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false",
                   "-c", "core.hooksPath=/dev/null", "commit", "-q", "--allow-empty", "-m", "d")
        later = ledger.resolve(root, "HEAD")

        class Moved(Parts):
            def digest(self, rev: str, lane_id: str, decls_from: str | None = None) -> str:
                return hashlib.sha256(f"{lane_id} moved".encode()).hexdigest()

        for n, lane_id in enumerate(("Vasan:a.x", "Vasan:b.y")):
            ledger.write_receipt(root, {
                "schema": ledger.SCHEMA, "lane": "Vasan", "lane_id": lane_id, "part_or_leg": lane_id[6:],
                "class": "D", "digest": Moved().digest(later, lane_id), "verdict": "fail", "commit": later,
                "host": "h9", "ended": "t9", "recorded_ns": n + 10, "mode": "postsubmit"})
        again = root / "again"
        told(lambda: retry(root, Moved(), later, ["Vasan:a.x", "Vasan:b.y"], root / "nowhere", again))
        expect("of two parts that failed at the next tip the one not red before is confirmed, and that one alone",
               again.read_text(encoding="utf-8") == "Vasan:b.y\tunit\t\n", again.read_text(encoding="utf-8"))
        ids = root / "ids"
        code, _ = told(lambda: plan(root, Moved(), later, ids, ["Vasan"]))
        expect("a plan runs the known red no more at that digest", code == 1 and ids.read_text(encoding="utf-8") == "Vasan:b.y",
               ids.read_text(encoding="utf-8"))
        told(lambda: close(root, Moved(), later, clock, red_out, ["Vasan"], kept))
        read = json.loads(kept.read_text(encoding="utf-8"))["lanes"]
        expect("the known red names the tip it was confirmed at, and the landing of the new one alone is searched for",
               read["Vasan:a.x"].get("red_at") == tip and "red_at" not in read["Vasan:b.y"]
               and red_out.read_text(encoding="utf-8") == "Vasan:b.y", read)
        code, said = told(lambda: close(root, provider, tip, clock, red_out, ["Vasan:b.y"]))
        expect("a red part keeps no other part from green", code == GREEN and not red_out.read_text(encoding="utf-8")
               and "Vasan:a.x" not in said, (code, said))
        expect("a run over some units leaves the tip without a record", newest_record(root, tip) is None)
        ids = root / "ids"
        code, said = told(lambda: plan(root, provider, tip, ids, ["Other", "Vasan:a.x"]))
        expect("a plan over some units runs the one without a verdict alone",
               code == 1 and ids.read_text(encoding="utf-8") == "Other" and "Vasan:b.y" not in said, (code, said))
        for bad in (["Vasan:a"], ["Other", "Nope"], []):
            got = [told(lambda: plan(root, provider, tip, None, bad))[0],
                   told(lambda: close(root, provider, tip, clock, None, bad))[0]]
            expect(f"{bad} names no unit and is refused", all(isinstance(g, str) for g in got), got)
        code, _ = told(lambda: close(root, provider, tip, clock))
        rec = newest_record(root, tip)
        expect("a run over every lane writes the record", code == RED and rec is not None
               and sorted(rec["lanes"]) == parts_set and rec["recorded_ns"] == 9, rec)

        # Red when a plan of named units asks for every lane, when a digest the lane set gave is asked
        # for again, when the analysis is made in this process, or when a reader that failed or was
        # stopped at its budget reads as a lane set.
        asked: list[list[str]] = []

        def reads(argv: list[str]) -> tuple[int, str]:
            asked.append(argv[argv.index("--rev") + 1:])
            if "--digest" in argv:
                return 0, "d" * 64 + "\n"
            named = argv[argv.index("--keyed") + 1:]
            return 0, "".join(json.dumps({**lane, "digest": provider.digest(tip, lane["id"])}) + "\n"
                              for lane in provider.lanes(tip)
                              if not named or lane["id"] in named[0].split(","))

        reader = LaneReader(root, ["Other", "Vasan:a.x"], reads)
        code, said = told(lambda: plan(root, reader, tip, ids, ["Other", "Vasan:a.x"]))
        expect("a plan of named units reads those alone, once, and plans as over the whole lane set",
               code == 1 and ids.read_text(encoding="utf-8") == "Other"
               and asked == [[tip, "--keyed", "Other,Vasan:a.x"]], (code, said, asked))
        asked.clear()
        expect("a plan of the tip reads every unit", told(lambda: plan(root, LaneReader(root, None, reads), tip, None))[0] == 1
               and asked == [[tip, "--keyed"]], asked)
        asked.clear()
        expect("a digest no lane set gave is asked for, with the declaration it is read by",
               reader.digest("e" * 40, "Other", decls_from=tip) == "d" * 64
               and asked == [["e" * 40, "--decls-from", tip, "--digest", "Other"]], asked)
        asked.clear()
        expect("no unit named asks nothing and is refused",
               isinstance(told(lambda: plan(root, LaneReader(root, [], reads), tip, None, []))[0], str) and not asked, asked)
        for answer in ((75, ""), (2, ""), (0, '{"id": "Other", "class": "D", "unit": {"name": "Other"}}\n')):
            got, _ = told(lambda: plan(root, LaneReader(root, None, lambda argv: answer), tip, None))
            expect(f"a reader that answers {answer} gives no plan", isinstance(got, str), got)
        expect("no analysis is made in this process", "lane_digest" not in sys.modules)
        flags = ("--root", "--rev", "--keyed", "--digest", "--decls-from")
        text = LANE_DIGEST.read_text(encoding="utf-8")
        expect("the reader is asked by the flags it has", all(f'add_argument("{flag}"' in text for flag in flags), flags)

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
    p.add_argument("--only", help="the units to plan, comma-separated; a parted lane's id is every part of it")
    p = sub.add_parser("units")
    p.add_argument("--head", default="HEAD")
    p.add_argument("--ids", required=True)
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
    p.add_argument("--only", help="the units to say the outcomes of, as `plan` takes them; writes no record")
    p.add_argument("--outcomes-out", type=Path, help="write what was said here too, as a tip's record is written")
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
    p = sub.add_parser("schedule-ready")
    p.add_argument("--head", default="origin/main")
    p.add_argument("--count", type=int, default=SCHEDULE_AFTER)
    p = sub.add_parser("rows")
    p.add_argument("--head", default="HEAD")
    p.add_argument("--write", type=Path, required=True, help="the red lanes file to write when it changes")
    p = sub.add_parser("ceilings")
    p.add_argument("--head", default="HEAD")
    p.add_argument("--log", type=Path, help="the twin lane's kept log; without it, the lane is printed")
    p.add_argument("--write", type=Path, help="the size ledger to write when a ceiling moves")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    if args.cmd is None:
        parser.print_help()
        return USAGE
    try:
        if args.cmd == "show":
            return show(REPO_ROOT, args.head)
        if args.cmd == "rows":
            return rows(REPO_ROOT, args.head, args.write)
        if args.cmd == "ceilings":
            if (args.log is None) != (args.write is None):
                print("postsubmit: ceilings takes --log and --write together, or neither", file=sys.stderr)
                return USAGE
            return ceilings(REPO_ROOT, args.head, args.log, args.write)
        if args.cmd == "schedule-ready":
            return schedule_ready(REPO_ROOT, args.head, args.count)
        named = getattr(args, "only", None)
        only = None if named is None else [i for i in named.split(",") if i]
        ids = [i for i in getattr(args, "ids", "").split(",") if i]
        provider = LaneReader(REPO_ROOT, ids if args.cmd in ("units", "record", "retry") else only)
        if args.cmd == "plan":
            return plan(REPO_ROOT, provider, args.head, args.ids_out, only)
        if args.cmd == "units":
            for unit in units(REPO_ROOT, provider, args.head, ids):
                print(json.dumps(unit, separators=(",", ":")))
            return 0
        if args.cmd == "record":
            return record(REPO_ROOT, provider, args.mode, args.head, args.results, ids, args.log,
                          args.started or ledger.now())
        if args.cmd == "retry":
            return retry(REPO_ROOT, provider, args.head, ids, args.results, args.out)
        if args.cmd == "culprit":
            return culprit(REPO_ROOT, provider, args.lane, args.tip, args.depth, args.next_out)
        clock = Clock(ledger.today_utc, ledger.now, ledger.recorded_ns)
        return close(REPO_ROOT, provider, args.head, clock, args.red_out, only, args.outcomes_out)
    except ledger.LedgerError as exc:
        print(f"postsubmit: {exc}", file=sys.stderr)
        return USAGE


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
