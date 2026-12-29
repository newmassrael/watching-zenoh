#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4494 (no register item) -- how long a landing takes, phase by phase, read from the
landing queue's log; and how long the local hooks take, section by section. The citation is
the round from which main is moved only by the queue's integrator, whose flow this measures.

The owner decision of 2026-12-05 bounds local verification and a landing to five minutes
each. A change to the flow (a gate leaving the hook, a step leaving the integrator) is judged
by these numbers before and after it, not by an estimate.

## Where the numbers come from (`flow`)

The queue's log (`refs/bx-land/main/log` of the remote, fetched as it is read; `--log` names
another ref or a commit) is a chain of commits whose
subjects are `submit <id> <commit>`, `land <seq>... as <candidate>`, `return <seq> <reason>`
and `cancel <seq> by <machine>`, and whose tree holds one TOML file per item: `[submit]` (the
item's commit, its base, `at`), then `[land]` (the candidate pushed, the base it was put on,
the items landed `with` it, `at`), `[return]` (reason, `at`) or `[cancel]`. An item's file is
read as the last commit that wrote it left it.

The log does not record when the integrator PICKED an item, so the pick is derived: the later
of the end of the integrator's previous attempt (the newest land or return before it) and the
newest submit of what it landed. That is the earliest the integrator could have started; a
return inside a batch's attempt makes the next pick read earlier than it was.

A landing's phases are read from the integrator's account of each attempt (`bx-fleet land
account read m<id>:<item>/attempt-<n>.log`; the id is the one a returned item's `report` names,
the attempt the newest the integrator holds). It merges the batch's items one by one and runs
the derive actions after each (`land: derive:`, a bx job whose id carries the second it started,
ended by the `actions: ...; <secs>s` line), then the last item's account has the hook's judgement
and the push. So per landing: derive, the sum of its items' derive runs; judge+push, the end of
the last derive run to the land; merge, the rest of the attempt (the merges, the submodules, the
derive's own placement before its job). An attempt whose accounts each say no derive action had
work (`land: derive: no derive action has work`) derived for 0 s; with no derive job to time, its
merge and its judge+push are not told apart, and its whole attempt is its own row (merge+judge+push,
no derive). Where an account cannot be read (the machine holding it
unreachable, a landing older than the accounts, `--no-accounts`) the phases are inferred from
the integrator's own commits: the first-parent commits of the candidate that no item of the
landing reaches (the merges, and a ledger round when the derive filed one). The newest of them
ends merge+derive; a derive that writes no commit ends unrecorded, and its time falls in
judge+push. A candidate that is the item's own commit (a fast-forward) has no commit of the
integrator, and only its whole attempt is read.

Per item: (a) author latency, the item commit's committer time to its submit; (b) queue wait,
submit to the derived pick; (e) total, submit to landed. Per landing (a batch): (c) merge and
derive, (d) judge+push, as above, the attempt (the pick to the land), and the items it held.
(f) Returns by cause: conflict, derive (`derive-failed`), judge (`violated`: no prefix of the
queue holding the item passed), other. (g) Re-submits per change: items whose own commits
(submit base to item commit) share a `Change-Id` are one change submitted again. Each is given
as count, p50, p90 and max (nearest rank). A landing, a return and an item belong to the window
its land or return time falls in; the queue's length is replayed from the start of the log and
weighted by time.

`--since`, `--until` and `--split` take a time (epoch seconds, or ISO 8601; no zone is UTC) or a
commit, which stands for the time of the first landing whose candidate holds it: when it took
effect on main. Each `--split` cuts the window, and the windows print side by side.

## By day (`daily`)

One line a UTC day of three measures, each as count, p50, p90 and max: submit to landed of each
item that landed that day (the queue's log, as `flow` reads it); the red dwell of each row of
`deploy/red-lanes.json` that went that day, from its tip's time (when the unit first failed on
main) to the tip whose pass opened it (the parent of the sheriff's commit that removed it), read
from the file's history along main's first parents; and the plan at a new commit, the first plan
`verify-once.sh` kept for each head (`gate_ledger.py plan-time`, this clone's store alone). The
rows still standing follow, each with how long it has been red.

## The hooks (`hooks`)

The hooks print no timing, so their sections are timed from bash's own trace: each hook runs
under `bash -x` with a trace prompt carrying `EPOCHREALTIME`, the file and the line, and the
time from one traced line of the hook to the next is its section's. The section a line sits
under is the nearest `# ─── <title>` header above it, and a command a section calls (a sourced
library, a program) is that section's time. The tree must be clean and at the commit:
pre-push is run as a push of that commit to a branch (gate 0p grades only a push to main, the
integrator's), and pre-commit with HEAD moved, detached, to the commit's first parent, so that
what is staged is the commit's change; HEAD is put back, and a branch checked out again,
however the hook ends.

## The submit side (`submit`)

`scripts/land.sh` keeps one JSON line per step it runs on the machine an item is submitted from,
in `wz-land-steps.jsonl` of the clone's common git directory (`--records` names another file):
`run` (one call of land.sh), `head`, `step`, `secs`, `rc` and `at` (epoch seconds of the step's
end). Per window, as `flow` cuts them (`--since`, `--until`, `--split`; a commit stands for the
time its first landing took effect), each step's seconds are given as count, p50, p90 and max, then
the time a run spent on this machine (every step but `wait`, `land.sh --wait`'s time on the queue)
and the runs a step refused, with how many of them each name refused (`by`: a gate, or the judgment of
the preflight). Where the steps say the load of the machine as they ended (`load`), that time and the
preflight's are given again by it, the runs in four equal groups. A run belongs to the window its first step ended in. A line that is
not a step of this form is counted and passed over (docs/design/land-submit-side.md, 6).

Usage:
    land_flow_stats.py flow [--log REF] [--since T] [--until T] [--split T]... [--no-accounts]
    land_flow_stats.py daily [--log REF] [--main REF] [--since T] [--until T]
    land_flow_stats.py hooks --commit C [--tree DIR] [--hook pre-commit|pre-push|both]
                             [--base REF]
    land_flow_stats.py submit [--records FILE] [--since T] [--until T] [--split T]...
    land_flow_stats.py --selftest
Exit: 0 printed; 1 the log, a commit or a hook could not be read or run, or a hook refused;
2 usage.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import statistics
import subprocess
import sys
import tempfile
import time
from collections import Counter
from collections.abc import Callable
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import jobs as wz_jobs  # noqa: E402  (the one count of every pool's workers)

#: The landing queue's log, read where the queue writes it: on the remote, by its own name. A local
#: ref holds what some fetch once brought and goes stale without a word; `--log` takes a ref or a
#: commit to read instead.
LOG_REFS = ("refs/bx-land/main/log", "refs/heads/bx-land/main/log")
ITEM_REFS = ("refs/bx-land/main/items/", "refs/heads/bx-land/main/items/")
REMOTE = "origin"
#: The rows of the units red on main (`red_lanes.py`), whose history gives the red dwell.
RED_LANES = "deploy/red-lanes.json"
FIVE_MINUTES = 300
CAUSES = {"conflict": "conflict", "derive-failed": "derive", "violated": "judge"}
CAUSE_ORDER = ("conflict", "derive", "judge", "other")
SECTION = re.compile(r"^# ─── (.+?)\s*─*\s*$")
TRACE = re.compile(r"^\++(\d+\.\d+)\|([^|]*)\|(\d+)\| ")
ACCOUNT_LINE = "land: | "
ACCOUNT_JOB = re.compile(r"\bbx: job (\d{8}T\d{6}Z)-")
#: What an account says when every derive action's `when` found nothing: no job ran.
ACCOUNT_IDLE = "land: derive: no derive action has work"
ACCOUNT_DERIVED = re.compile(r"^actions: \d+ unit\(s\): .*; exit \d+; (\d+(?:\.\d+)?)s$")
REPORT_ID = re.compile(r"^(m[0-9a-f]+):")
PS4 = "+${EPOCHREALTIME}|${BASH_SOURCE[0]}|${LINENO}| "
#: The file of the submit side's steps, in the clone's common git directory (`scripts/land.sh`).
STEPS_FILE = "wz-land-steps.jsonl"
#: The steps in the order land.sh runs them; a step of another name follows them, by name.
STEP_ORDER = ("fetch", "door", "descriptor", "round", "ahead", "readings", "tests", "preflight", "descriptor-commit", "submit", "wait", "settle")
#: The steps that wait on the queue and spend nothing of the machine they run on.
QUEUE_WAITS = ("wait",)


class ReadError(RuntimeError):
    """The log, a commit or a hook could not be read or run."""


# -- the item file ---------------------------------------------------------------------------

_KEY = re.compile(r"^([a-z_]+)\s*=\s*(.+)$")


def parse_item(text: str) -> dict:
    """The item TOML the queue writes: top-level keys, then `[section]`s of keys whose values
    are an integer, a string or a list of integers. Anything else is refused, so a change of the
    format is an error here and not a silent gap."""
    out: dict = {}
    table = out
    for no, raw in enumerate(text.split("\n"), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            table = out.setdefault(line[1:-1].strip(), {})
            continue
        m = _KEY.match(line)
        if not m:
            raise ValueError(f"line {no}: {raw!r} is not a key and value")
        table[m.group(1)] = _value(m.group(2).strip(), no)
    return out


def _value(text: str, no: int):
    if re.fullmatch(r"-?\d+", text):
        return int(text)
    if len(text) >= 2 and text[0] == text[-1] == '"':
        return text[1:-1]
    if text.startswith("[") and text.endswith("]"):
        inner = text[1:-1].strip()
        if not inner:
            return []
        parts = re.split(r"\s*,\s*", inner)
        if all(re.fullmatch(r"-?\d+", x) for x in parts):
            return [int(x) for x in parts]
    raise ValueError(f"line {no}: the value {text!r} is not an integer, a string or a list of them")


# -- events ----------------------------------------------------------------------------------


@dataclass
class Event:
    at: int
    kind: str
    seqs: list[int] = field(default_factory=list)
    reason: str = ""


def parse_subject(at: int, subject: str) -> Event | None:
    words = subject.split()
    if not words:
        return None
    if words[0] == "submit":
        return Event(at, "submit")
    if words[0] == "land" and "as" in words:
        return Event(at, "land", [int(w) for w in words[1 : words.index("as")]])
    if words[0] == "return" and len(words) >= 2:
        return Event(at, "return", [int(words[1])], words[2] if len(words) > 2 else "")
    if words[0] == "cancel" and len(words) >= 2:
        return Event(at, "cancel", [int(words[1])])
    return None


def cause(reason: str) -> str:
    return CAUSES.get(reason, "other")


# -- the arithmetic --------------------------------------------------------------------------


def nearest_rank(values: list[float], p: int) -> float:
    ordered = sorted(values)
    return ordered[max(0, math.ceil(p / 100 * len(ordered)) - 1)]


def summary(values: list[float], unit=None) -> str:
    """count: p50/p90/max, each a span of seconds, or by `unit` (a count is `str`)."""
    if not values:
        return "0"
    show = unit or span
    return (f"{len(values)}: {show(nearest_rank(values, 50))}/{show(nearest_rank(values, 90))}"
            f"/{show(max(values))}")


def span(secs: float) -> str:
    s = int(round(secs))
    sign = "-" if s < 0 else ""
    s = abs(s)
    if s < 90:
        return f"{sign}{s}s"
    if s < 5400:
        return f"{sign}{s // 60}m{s % 60:02d}s"
    return f"{sign}{s // 3600}h{s % 3600 // 60:02d}m"


def window_of(at: int, cuts: list[int]) -> int:
    return sum(1 for c in cuts if at >= c)


def queue_length(events: list[Event], start: int, end: int) -> tuple[int, float]:
    """(max, time-weighted mean) of the items waiting in [start, end), replayed from the first
    event so that the length at `start` counts what was already queued."""
    step = {"submit": 1, "land": None, "return": -1, "cancel": -1}
    n = 0
    peak = None
    area = 0.0
    last = start
    for e in sorted(events, key=lambda e: e.at):
        if e.at >= end:
            break
        if e.at >= start:
            area += n * (e.at - last)
            last = e.at
            peak = n if peak is None else max(peak, n)
        n = max(0, n + (-len(e.seqs) if step[e.kind] is None else step[e.kind]))
        if e.at >= start:
            peak = max(peak, n)
    if peak is None:
        peak = n
    area += n * max(0, end - last)
    return peak, area / (end - start) if end > start else 0.0


def change_groups(changes: dict[int, set[str]]) -> dict[int, int]:
    """seq -> the smallest seq of its change: items sharing a Change-Id are one change."""
    parent = {s: s for s in changes}

    def root(s: int) -> int:
        while parent[s] != s:
            parent[s] = parent[parent[s]]
            s = parent[s]
        return s

    owner: dict[str, int] = {}
    for seq in sorted(changes):
        for cid in sorted(changes[seq]):
            if cid in owner:
                a, b = root(seq), root(owner[cid])
                parent[max(a, b)] = min(a, b)
            else:
                owner[cid] = seq
    return {s: root(s) for s in changes}


@dataclass
class Account:
    """What an attempt's account says of its derive runs (start, seconds) and its judgement, and
    whether it says no derive action had work (`idle`)."""
    derives: list[tuple[int, float]]
    judged: bool
    idle: bool = False


def parse_account(text: str) -> Account:
    derives: list[tuple[int, float]] = []
    judged = False
    idle = False
    start = None
    deriving = False
    for raw in text.split("\n"):
        line = raw[len(ACCOUNT_LINE):] if raw.startswith(ACCOUNT_LINE) else raw
        if line.startswith(ACCOUNT_IDLE):
            idle = True
        elif line.startswith("land: derive:"):
            deriving, start = True, None
        elif line.startswith("land: judged by the pre-push hook"):
            judged = True
        elif deriving:
            job = ACCOUNT_JOB.search(line)
            if start is None and job:
                start = int(datetime.strptime(job.group(1), "%Y%m%dT%H%M%SZ")
                            .replace(tzinfo=timezone.utc).timestamp())
            done = ACCOUNT_DERIVED.match(line)
            if done and start is not None:
                derives.append((start, float(done.group(1))))
                deriving = False
    return Account(derives, judged, idle)


def account_phases(at: int, pick: int, seqs: list[int],
                   accounts: dict[int, Account]
                   ) -> tuple[float | None, float, float | None, list[float]] | None:
    """(merge, derive, judge+push, each item's derive) of a landing from its items' accounts;
    merge and judge+push None when every account says no derive action had work (derive 0, and
    nothing times where the merge ends); None when an account is missing, the last holds no
    judgement, or none ran a derive and one does not say why."""
    if any(accounts.get(s) is None for s in seqs) or not accounts[seqs[-1]].judged:
        return None
    runs = [d for s in seqs for d in accounts[s].derives]
    if not runs:
        if all(accounts[s].idle for s in seqs):
            return None, 0.0, None, [0.0] * len(seqs)
        return None
    derive = sum(secs for _, secs in runs)
    judge = at - max(start + secs for start, secs in runs)
    per_item = [sum(secs for _, secs in accounts[s].derives) for s in seqs]
    return at - pick - derive - judge, derive, judge, per_item


@dataclass
class Landing:
    at: int
    pick: int
    seqs: list[int]
    integrator: list[tuple[int, str]]  # (committer time, subject), oldest first


def landings(events: list[Event], items: dict[int, dict],
             integrator: dict[int, list[tuple[int, str]]]) -> tuple[list[Landing], list[tuple]]:
    """The landings with their derived picks, and the returns as (at, pick, seq, cause)."""
    out: list[Landing] = []
    returns: list[tuple] = []
    prev_end = None
    for e in sorted(events, key=lambda e: e.at):
        if e.kind not in ("land", "return") or not e.seqs:
            continue
        subs = [items[s]["submit"]["at"] for s in e.seqs if "submit" in items.get(s, {})]
        pick = max([x for x in [prev_end, *subs] if x is not None], default=e.at)
        if e.kind == "land":
            at = items.get(e.seqs[-1], {}).get("land", {}).get("at", e.at)
            out.append(Landing(at, pick, e.seqs, integrator.get(e.seqs[-1], [])))
        else:
            at = items.get(e.seqs[0], {}).get("return", {}).get("at", e.at)
            returns.append((at, pick, e.seqs[0], cause(e.reason)))
        prev_end = e.at
    return out, returns


@dataclass
class Window:
    start: int
    end: int
    author: list[float] = field(default_factory=list)
    wait: list[float] = field(default_factory=list)
    merge: list[float] = field(default_factory=list)
    derive: list[float] = field(default_factory=list)
    derive_item: list[float] = field(default_factory=list)
    judge: list[float] = field(default_factory=list)
    merge_inferred: list[float] = field(default_factory=list)
    judge_inferred: list[float] = field(default_factory=list)
    #: attempts that derived nothing, whose merge and judge+push are not told apart
    undivided: list[float] = field(default_factory=list)
    attempt: list[float] = field(default_factory=list)
    batch_items: list[float] = field(default_factory=list)
    total: list[float] = field(default_factory=list)
    resubmits: list[float] = field(default_factory=list)
    returns: dict[str, int] = field(default_factory=lambda: {c: 0 for c in CAUSE_ORDER})
    landed_batches: int = 0
    landed_items: int = 0
    derive_commits: int = 0
    fast_forwards: int = 0
    queue_max: int = 0
    queue_mean: float = 0.0


def tally(events: list[Event], items: dict[int, dict], committed: dict[int, int],
          integrator: dict[int, list[tuple[int, str]]], changes: dict[int, set[str]],
          start: int, end: int, cuts: list[int],
          accounts: dict[int, Account] | None = None) -> list[Window]:
    """The windows [start, cut1), [cut1, cut2), ..., [cutN, end) and what fell in each."""
    bounds = [start, *cuts, end]
    windows = [Window(bounds[i], bounds[i + 1]) for i in range(len(bounds) - 1)]
    groups = change_groups(changes)
    per_group: dict[int, int] = {}
    for seq in changes:
        per_group[groups[seq]] = per_group.get(groups[seq], 0) + 1
    batches, returns = landings(events, items, integrator)
    for b in batches:
        if not start <= b.at < end:
            continue
        w = windows[window_of(b.at, cuts)]
        w.landed_batches += 1
        w.landed_items += len(b.seqs)
        w.batch_items.append(len(b.seqs))
        w.attempt.append(b.at - b.pick)
        read = account_phases(b.at, b.pick, b.seqs, accounts or {})
        if read:
            merge, derive, judge, per_item = read
            w.derive.append(derive)
            w.derive_item.extend(per_item)
            if merge is None or judge is None:
                w.undivided.append(b.at - b.pick)
            else:
                w.merge.append(merge)
                w.judge.append(judge)
        elif b.integrator:
            last = b.integrator[-1][0]
            w.merge_inferred.append(last - b.pick)
            w.judge_inferred.append(b.at - last)
        if b.integrator:
            w.derive_commits += sum(1 for _, s in b.integrator if not s.startswith("Merge "))
        else:
            w.fast_forwards += 1
        for seq in b.seqs:
            sub = items.get(seq, {}).get("submit", {}).get("at")
            if sub is None:
                continue
            w.wait.append(b.pick - sub)
            w.total.append(b.at - sub)
            if seq in committed:
                w.author.append(sub - committed[seq])
            if seq in groups and groups[seq] in per_group:
                w.resubmits.append(per_group.pop(groups[seq]) - 1)
    for at, _pick, _seq, why in returns:
        if start <= at < end:
            windows[window_of(at, cuts)].returns[why] += 1
    for w in windows:
        w.queue_max, w.queue_mean = queue_length(events, w.start, w.end)
    return windows


def render(windows: list[Window], ref: str) -> list[str]:
    def stamp(t: int) -> str:
        return datetime.fromtimestamp(t, timezone.utc).strftime("%Y-%m-%d %H:%M")

    def hours(w: Window) -> float:
        return max((w.end - w.start) / 3600, 1e-9)

    rows: list[tuple[str, list[str]]] = [
        ("window (UTC)", [f"{stamp(w.start)} .. {stamp(w.end)}" for w in windows]),
        ("landings (batches/items)", [f"{w.landed_batches}/{w.landed_items}" for w in windows]),
        ("landings per hour", [f"{w.landed_batches / hours(w):.2f}" for w in windows]),
        ("items per batch mean/max",
         [f"{sum(w.batch_items) / len(w.batch_items):.2f}/{max(w.batch_items)}"
          if w.batch_items else "-" for w in windows]),
        ("queue length max/mean", [f"{w.queue_max}/{w.queue_mean:.2f}" for w in windows]),
        ("(a) author latency", [summary(w.author) for w in windows]),
        ("(b) queue wait", [summary(w.wait) for w in windows]),
        ("(c) merge", [summary(w.merge) for w in windows]),
        ("(c) derive", [summary(w.derive) for w in windows]),
        ("    derive per item", [summary(w.derive_item) for w in windows]),
        ("(d) judge+push", [summary(w.judge) for w in windows]),
        ("(c+d) merge+judge+push, no derive", [summary(w.undivided) for w in windows]),
        ("(c) merge+derive, inferred", [summary(w.merge_inferred) for w in windows]),
        ("(d) judge+push, inferred", [summary(w.judge_inferred) for w in windows]),
        ("    attempt (pick..land)", [summary(w.attempt) for w in windows]),
        ("(e) total (submit..land)", [summary(w.total) for w in windows]),
        ("(e) p90 within 5 minutes",
         [("yes" if nearest_rank(w.total, 90) <= FIVE_MINUTES else "no") if w.total else "-"
          for w in windows]),
        ("(f) returns", [str(sum(w.returns.values())) for w in windows]),
        *[(f"    {c}", [str(w.returns[c]) for w in windows]) for c in CAUSE_ORDER],
        ("(g) re-submits per change", [summary(w.resubmits, str) for w in windows]),
        ("derive commits/fast-forwards",
         [f"{w.derive_commits}/{w.fast_forwards}" for w in windows]),
    ]
    width = max(len(name) for name, _ in rows)
    colw = [max(len(r[1][i]) for r in rows) for i in range(len(windows))]
    out = [f"land-flow: {ref}; a cell is count: p50/p90/max"]
    for name, cells in rows:
        out.append(("  " + name.ljust(width) + "  " + " | ".join(
            c.ljust(colw[i]) for i, c in enumerate(cells))).rstrip())
    return out


# -- the hooks' trace ------------------------------------------------------------------------


def sections(hook_text: str) -> list[tuple[int, str]]:
    """(first line, title) of each `# ─── <title>` section, after a `<preamble>` from line 1."""
    out = [(1, "<preamble>")]
    for no, line in enumerate(hook_text.split("\n"), 1):
        m = SECTION.match(line)
        if m:
            out.append((no, m.group(1)))
    return out


def section_at(table: list[tuple[int, str]], line: int) -> str:
    title = table[0][1]
    for first, name in table:
        if first > line:
            break
        title = name
    return title


def section_seconds(trace: str, hook_name: str, table: list[tuple[int, str]],
                    end: float) -> list[tuple[str, float]]:
    """Seconds per section, in the order sections were first entered: the time from each traced
    line to the next goes to the section of the newest traced line of the hook itself."""
    order: list[str] = []
    secs: dict[str, float] = {}
    current = None
    last = None
    for line in trace.split("\n"):
        m = TRACE.match(line)
        if not m:
            continue
        at = float(m.group(1))
        if current is not None and last is not None:
            secs[current] += at - last
        last = at
        if m.group(2).endswith(".githooks/" + hook_name):
            current = section_at(table, int(m.group(3)))
            if current not in secs:
                secs[current] = 0.0
                order.append(current)
    if current is not None and last is not None:
        secs[current] += max(0.0, end - last)
    return [(name, round(secs[name], 6)) for name in order]


# -- reading git -----------------------------------------------------------------------------


def git(root: Path, *args: str, stdin: str | None = None) -> str:
    r = subprocess.run(["git", "-C", str(root), *args], input=stdin, capture_output=True,
                       text=True)
    if r.returncode != 0:
        raise ReadError(f"git {' '.join(args[:3])}: {r.stderr.strip()[:300] or 'failed'}")
    return r.stdout


def remote_log(root: Path, remote: str = REMOTE, items: bool = False) -> str:
    """The commit the remote's landing queue log is at now, fetched (no ref is written: the commit
    is read by its id). With `items`, the commits of the queue's open items too, so that what a
    returned item carried can be read."""
    for ref, item_prefix in zip(LOG_REFS, ITEM_REFS):
        listed = git(root, "ls-remote", remote, ref, item_prefix + "*").split("\n")
        rows = [ln.split("\t") for ln in listed if "\t" in ln]
        tip = next((sha for sha, name in rows if name == ref), None)
        if tip is None:
            continue
        wanted = [ref]
        if items:
            have = present(root, [sha for sha, name in rows if name != ref])
            wanted += [name for sha, name in rows if name != ref and sha not in have]
        for i in range(0, len(wanted), 200):
            git(root, "fetch", "-q", "--refmap=", "--no-write-fetch-head", remote, *wanted[i:i + 200])
        if not present(root, [tip]):
            raise ReadError(f"{remote} {ref} is at {tip[:12]}, which the fetch did not bring")
        return tip
    raise ReadError(f"{remote} holds no landing queue log ({' or '.join(LOG_REFS)})")


def log_commit(root: Path, log: str | None) -> str:
    """The log to read: the one `--log` names, else the remote's own, fetched now."""
    return log if log else remote_log(root)


def read_events(root: Path, ref: str) -> list[Event]:
    out = []
    for line in git(root, "log", "--reverse", "--format=%ct%x09%s", ref).split("\n"):
        if "\t" not in line:
            continue
        at, subject = line.split("\t", 1)
        e = parse_subject(int(at), subject)
        if e:
            out.append(e)
    return out


def read_items(root: Path, ref: str) -> dict[int, dict]:
    newest: dict[str, str] = {}
    commit = None
    for line in git(root, "log", "--format=%x00%H", "--name-only", "--diff-filter=AM", ref,
                    "--", "items/").split("\n"):
        if line.startswith("\x00"):
            commit = line[1:]
        elif line.startswith("items/") and commit and line not in newest:
            newest[line] = commit
    # Bytes, because the batch's sizes count bytes and a detail may hold more than ASCII.
    r = subprocess.run(["git", "-C", str(root), "cat-file", "--batch"], capture_output=True,
                       input="".join(f"{c}:{p}\n" for p, c in sorted(newest.items())).encode())
    if r.returncode != 0:
        raise ReadError(f"git cat-file --batch: {r.stderr.decode(errors='replace')[:300]}")
    blob = r.stdout
    items: dict[int, dict] = {}
    pos = 0
    while pos < len(blob):
        nl = blob.index(b"\n", pos)
        header = blob[pos:nl].split()
        if len(header) < 3 or header[1] != b"blob":
            raise ReadError(f"an item file could not be read: {blob[pos:nl]!r}")
        size = int(header[2])
        try:
            item = parse_item(blob[nl + 1 : nl + 1 + size].decode())
        except ValueError as exc:
            raise ReadError(f"{header[0].decode()}: {exc}") from exc
        items[int(item["seq"])] = item
        pos = nl + 1 + size + 1
    return items


def present(root: Path, shas: list[str]) -> set[str]:
    if not shas:
        return set()
    out = git(root, "cat-file", "--batch-check",
              stdin="".join(f"{s}^{{commit}}\n" for s in shas)).split("\n")
    return {s for s, line in zip(shas, out) if not line.endswith(" missing")}


def read_commits(root: Path, items: dict[int, dict]) -> tuple[
        dict[int, int], dict[int, set[str]], dict[int, list[tuple[int, str]]]]:
    """(committer time of each item's commit, the Change-Ids of its own commits, the integrator's
    commits of each landing keyed by its last item)."""
    subs = {s: i["submit"]["commit"] for s, i in items.items() if "commit" in i.get("submit", {})}
    bases = {i["submit"]["base"] for i in items.values() if "base" in i.get("submit", {})}
    cands = {i["land"]["candidate"] for i in items.values() if "candidate" in i.get("land", {})}
    lands = {i["land"]["base"] for i in items.values() if "base" in i.get("land", {})}
    have = present(root, sorted(set(subs.values()) | bases | cands | lands))
    committed: dict[int, int] = {}
    changes: dict[int, set[str]] = {}
    for seq, sha in sorted(subs.items()):
        if sha not in have:
            continue
        base = items[seq]["submit"].get("base")
        rng = [sha, "--not", base] if base in have else [sha, "-1"]
        out = git(root, "log", "--format=%ct%x09%(trailers:key=Change-Id,valueonly,separator=%x2C)",
                  *rng)
        rows = [ln.split("\t", 1) for ln in out.split("\n") if "\t" in ln]
        committed[seq] = int(git(root, "show", "-s", "--format=%ct", sha).strip())
        changes[seq] = {c.strip() for _, ids in rows for c in ids.split(",") if c.strip()}
    integrator: dict[int, list[tuple[int, str]]] = {}
    for seq, item in sorted(items.items()):
        land = item.get("land", {})
        cand = land.get("candidate")
        if cand not in have or land.get("with", [seq])[-1] != seq:
            continue
        neg = [x for x in [land.get("base"), *(subs.get(s) for s in land.get("with", [seq]))]
               if x in have]
        out = git(root, "log", "--first-parent", "--reverse", "--format=%ct%x09%s", cand,
                  "--not", *neg)
        integrator[seq] = [(int(a), s) for a, s in
                           (ln.split("\t", 1) for ln in out.split("\n") if "\t" in ln)]
    return committed, changes, integrator


def integrator_ids(items: dict[int, dict]) -> list[str]:
    """The integrators' ids the returns' reports name, the newest first."""
    seen: list[tuple[int, str]] = []
    for item in items.values():
        ret = item.get("return", {})
        m = REPORT_ID.match(str(ret.get("report", "")))
        if m:
            seen.append((int(ret.get("at", 0)), m.group(1)))
    out: list[str] = []
    for _, mid in sorted(seen, reverse=True):
        if mid not in out:
            out.append(mid)
    return out


def read_accounts(root: Path, items: dict[int, dict], landed: list[int]) -> dict[int, Account]:
    """The account of each landed item's last attempt, where the integrator's machine answers."""
    def read(report: str) -> str | None:
        try:
            r = subprocess.run(["bx-fleet", "land", "account", "read", "--repo", str(root),
                                "--lines", "4000", report], capture_output=True, text=True,
                               timeout=120)
        except (OSError, subprocess.TimeoutExpired):
            return None
        return r.stdout if r.returncode == 0 else None

    return accounts_read(items, landed, read, wz_jobs.thread_pool)


def accounts_read(items: dict[int, dict], landed: list[int], read: Callable[[str], str | None],
                  pool: wz_jobs.PoolOf) -> dict[int, Account]:
    """`read_accounts` by `read`, which gives a report's text or None where none answers: the
    items are asked on `pool` (`wz_jobs.thread_pool` for a run), which the accounts read do not
    depend on."""
    ids = integrator_ids(items)

    def one(seq: int) -> tuple[int, Account | None]:
        stem = f"{seq:010d}-{items[seq].get('id', '')}"
        for mid in ids:
            text, n = None, 1
            while (found := read(f"{mid}:{stem}/attempt-{n}.log")) is not None:
                text, n = found, n + 1
            if text is not None:
                return seq, parse_account(text)
        return seq, None

    with pool(len(landed)) as running:
        got = dict(running.map(one, landed))
    return {s: a for s, a in got.items() if a is not None}


def point(root: Path, text: str, items: dict[int, dict]) -> int:
    """A time, or the time of the first landing whose candidate holds the commit `text` names."""
    if re.fullmatch(r"\d{9,}", text):
        return int(text)
    try:
        dt = datetime.fromisoformat(text.replace("Z", "+00:00"))
        return int((dt if dt.tzinfo else dt.replace(tzinfo=timezone.utc)).timestamp())
    except ValueError:
        pass
    sha = git(root, "rev-parse", "--verify", f"{text}^{{commit}}").strip()
    lands = sorted((i["land"]["at"], i["land"]["candidate"]) for i in items.values()
                   if "candidate" in i.get("land", {}))
    have = present(root, [c for _, c in lands])
    lands = [(at, c) for at, c in lands if c in have]
    lo, hi = 0, len(lands)
    while lo < hi:
        mid = (lo + hi) // 2
        r = subprocess.run(["git", "-C", str(root), "merge-base", "--is-ancestor", sha,
                            lands[mid][1]], capture_output=True)
        if r.returncode == 0:
            hi = mid
        else:
            lo = mid + 1
    if lo == len(lands):
        raise ReadError(f"no landing of the log holds {text} ({sha[:12]})")
    return lands[lo][0]


def flow(root: Path, args) -> int:
    log = log_commit(root, args.log)
    events = read_events(root, log)
    items = read_items(root, log)
    if not events or not items:
        raise ReadError(f"{args.log or log} holds no event or no item")
    committed, changes, integrator = read_commits(root, items)
    start = point(root, args.since, items) if args.since else events[0].at
    end = point(root, args.until, items) + 1 if args.until else events[-1].at + 1
    cuts = sorted(point(root, s, items) for s in args.split)
    if any(not start < c < end for c in cuts):
        raise ReadError("a --split falls outside --since .. --until")
    landed = sorted(s for s, i in items.items() if start <= i.get("land", {}).get("at", -1) < end)
    accounts = {} if args.no_accounts else read_accounts(root, items, landed)
    print("\n".join(render(tally(events, items, committed, integrator, changes, start, end,
                                 cuts, accounts), args.log or f"{REMOTE} {LOG_REFS[0]} at {log[:12]}")))
    print(f"  accounts read for {len(accounts)} of {len(landed)} landed item(s); a landing missing "
          f"one is read from the integrator's commits (the inferred rows)")
    return 0


# -- the submit side ---------------------------------------------------------------------------


def parse_steps(text: str) -> tuple[list[dict], int]:
    """The step lines of a records file, and how many lines were not one."""
    steps: list[dict] = []
    bad = 0
    for line in text.splitlines():
        if not line.strip():
            continue
        try:
            row = json.loads(line)
        except ValueError:
            bad += 1
            continue
        if (not isinstance(row, dict) or row.get("v") != 1
                or not all(isinstance(row.get(k), str) and row.get(k) for k in ("run", "step"))
                or not isinstance(row.get("secs"), (int, float)) or isinstance(row.get("secs"), bool)
                or row["secs"] < 0
                or not all(isinstance(row.get(k), int) and not isinstance(row.get(k), bool)
                           for k in ("rc", "at"))):
            bad += 1
            continue
        steps.append(row)
    return steps, bad


def submit_runs(steps: list[dict]) -> dict[str, dict]:
    """Each run: `at` (its first step's end), `steps` ({step: [secs, ...]}) and `refused` (a step
    that ended non-zero)."""
    runs: dict[str, dict] = {}
    for row in steps:
        run = runs.setdefault(row["run"], {"at": row["at"], "steps": {}, "refused": False, "by": [], "loads": []})
        run["at"] = min(run["at"], row["at"])
        run["steps"].setdefault(row["step"], []).append(float(row["secs"]))
        run["refused"] = run["refused"] or row["rc"] != 0
        by, load = row.get("by"), row.get("load")
        run["by"] += [name for name in by if isinstance(name, str)] if isinstance(by, list) else []
        run["loads"] += [float(load)] if isinstance(load, (int, float)) and not isinstance(load, bool) else []
    return runs


def here_secs(run: dict) -> float:
    """What the run took on the machine it was called on."""
    return sum(s for step, held in run["steps"].items() if step not in QUEUE_WAITS for s in held)


def by_load(held: list[dict]) -> list[str]:
    """The seconds of the runs that say the machine's load, in four equal groups of the median of what each says."""
    said = sorted((run for run in held if run["loads"]), key=lambda run: statistics.median(run["loads"]))
    out: list[str] = []
    for no in range(4):
        group = said[no * len(said) // 4:(no + 1) * len(said) // 4]
        if group:
            low, high = (statistics.median(run["loads"]) for run in (group[0], group[-1]))
            out.append(f"    load {f'{low:.0f}-{high:.0f}':<13} {summary([here_secs(run) for run in group], secs_said)}; preflight "
                       f"{summary([s for run in group for s in run['steps'].get('preflight', [])], secs_said)}")
    return out


def secs_said(secs: float) -> str:
    """A step's seconds: tenths below ten seconds, else `span`."""
    return f"{secs:.1f}s" if secs < 10 else span(secs)


def render_submit(runs: dict[str, dict], start: int, end: int, cuts: list[int], source: str,
                  bad: int) -> list[str]:
    windows: list[list[dict]] = [[] for _ in range(len(cuts) + 1)]
    for run in runs.values():
        if start <= run["at"] < end:
            windows[window_of(run["at"], cuts)].append(run)
    bounds = [start, *cuts, end]
    names = [s for s in STEP_ORDER if any(s in r["steps"] for r in runs.values())]
    names += sorted({s for r in runs.values() for s in r["steps"]} - set(STEP_ORDER))
    out = [f"land submit side, read from {source}"]
    for no, held in enumerate(windows):
        lo = datetime.fromtimestamp(bounds[no], timezone.utc).strftime("%Y-%m-%dT%H:%MZ")
        hi = datetime.fromtimestamp(bounds[no + 1], timezone.utc).strftime("%Y-%m-%dT%H:%MZ")
        out.append(f"  window {no + 1}: {lo} .. {hi}: {len(held)} run(s), "
                   f"{sum(1 for r in held if r['refused'])} refused by a step")
        for name in names:
            values = [s for r in held for s in r["steps"].get(name, [])]
            out.append(f"    {name:<18} {summary(values, secs_said)}")
        out.append(f"    {'on this machine':<18} {summary([here_secs(r) for r in held], secs_said)}")
        out += by_load(held)
        refusers = Counter(name for r in held for name in r["by"])
        out += [f"    refused by {name}: {count}" for name, count in sorted(refusers.items(), key=lambda one: (-one[1], one[0]))]
    if bad:
        out.append(f"  {bad} line(s) of the file are no step of this form and were passed over")
    return out


def submit(root: Path, args) -> int:
    path = Path(args.records) if args.records else Path(
        git(root, "rev-parse", "--path-format=absolute", "--git-common-dir").strip()) / STEPS_FILE
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as exc:
        raise ReadError(f"{path}: cannot be read: {exc}") from exc
    steps, bad = parse_steps(text)
    if not steps:
        raise ReadError(f"{path} holds no step")
    runs = submit_runs(steps)
    items: dict[int, dict] = {}

    def at(text: str) -> int:
        nonlocal items
        if not re.fullmatch(r"\d{9,}", text) and not items:
            try:
                datetime.fromisoformat(text.replace("Z", "+00:00"))
            except ValueError:
                items = read_items(root, log_commit(root, None))
        return point(root, text, items)

    start = at(args.since) if args.since else min(r["at"] for r in runs.values())
    end = at(args.until) + 1 if args.until else max(r["at"] for r in runs.values()) + 1
    cuts = sorted(at(s) for s in args.split)
    if any(not start < c < end for c in cuts):
        raise ReadError("a --split falls outside --since .. --until")
    print("\n".join(render_submit(runs, start, end, cuts, str(path), bad)))
    return 0


def run_traced(tree: Path, hook: Path, argv: list[str], stdin: str) -> tuple[str, int, float]:
    with tempfile.TemporaryFile(mode="w+") as trace:
        env = dict(os.environ, PS4=PS4, BASH_XTRACEFD=str(trace.fileno()))
        r = subprocess.run(["bash", "-x", str(hook), *argv], cwd=tree, input=stdin, env=env,
                           capture_output=True, text=True, pass_fds=(trace.fileno(),))
        end = time.time()
        trace.seek(0)
        text = trace.read()
    if r.returncode != 0:
        sys.stderr.write(r.stdout[-2000:] + r.stderr[-2000:])
    return text, r.returncode, end


def staged_as_commit(tree: Path, sha: str, hook: Path) -> tuple[str, int, float]:
    branch = subprocess.run(["git", "-C", str(tree), "symbolic-ref", "-q", "--short", "HEAD"],
                            capture_output=True, text=True).stdout.strip()
    parent = git(tree, "rev-parse", f"{sha}^").strip()
    print(f"pre-commit: HEAD moves to {parent[:12]} and back; if this stops, run: git -C {tree} "
          f"update-ref --no-deref HEAD {sha}"
          + (f" && git -C {tree} checkout -q {branch}" if branch else ""))
    git(tree, "checkout", "-q", "--detach")
    try:
        git(tree, "update-ref", "--no-deref", "HEAD", parent)
        return run_traced(tree, hook, [], "")
    finally:
        git(tree, "update-ref", "--no-deref", "HEAD", sha)
        if branch:
            git(tree, "checkout", "-q", branch)


def hooks(root: Path, args) -> int:
    tree = Path(args.tree).resolve() if args.tree else root
    sha = git(tree, "rev-parse", "--verify", f"{args.commit}^{{commit}}").strip()
    if git(tree, "rev-parse", "HEAD").strip() != sha:
        raise ReadError(f"{tree} is not at {args.commit}: check the commit out there first")
    if git(tree, "status", "--porcelain", "--untracked-files=no").strip():
        raise ReadError(f"{tree} has uncommitted changes, which the hooks would grade too")
    total = 0.0
    refused = 0
    for name in (["pre-commit", "pre-push"] if args.hook == "both" else [args.hook]):
        hook = tree / ".githooks" / name
        if name == "pre-push":
            base = git(tree, "merge-base", sha, args.base).strip()
            url = git(tree, "remote", "get-url", "origin").strip()
            trace, rc, end = run_traced(tree, hook, ["origin", url],
                                        f"HEAD {sha} refs/heads/land-flow-bench {base}\n")
        else:
            trace, rc, end = staged_as_commit(tree, sha, hook)
        rows = section_seconds(trace, name, sections(hook.read_text()), end)
        took = sum(s for _, s in rows)
        total += took
        refused = refused or rc
        print(f"{name}: {took:.1f}s, exit {rc}")
        for title, s in rows:
            print(f"  {s:8.1f}s  {title}")
    print(f"hooks: {total:.1f}s together; within 5 minutes: "
          f"{'yes' if total <= FIVE_MINUTES else 'no'}")
    return 1 if refused else 0


# -- by day (`daily`) -------------------------------------------------------------------------


def day_of(at: int) -> str:
    return datetime.fromtimestamp(at, timezone.utc).strftime("%Y-%m-%d")


def land_times(items: dict[int, dict]) -> list[tuple[int, float]]:
    """(landed at, submit to landed) of each landed item."""
    out = []
    for item in items.values():
        sub, land = item.get("submit", {}).get("at"), item.get("land", {}).get("at")
        if isinstance(sub, int) and isinstance(land, int):
            out.append((land, float(land - sub)))
    return out


def red_dwells(states: list[tuple[int, list[dict]]], red_at: dict[str, int]
               ) -> tuple[list[tuple[int, float]], list[tuple[str, int]]]:
    """From the red lanes file's states along main (when each took effect, its rows), oldest
    first: (opened at, red_at to the pass that opened it) of each row that went, and (unit,
    red_at) of each still standing. A row's red_at is its tip's time (`red_at`); a row whose tip
    has none is left out."""
    went: list[tuple[int, float]] = []
    before: list[dict] = []
    for at, rows in states:
        now = {str(r.get("lane")) for r in rows}
        for r in before:
            since = red_at.get(str(r.get("tip")))
            if str(r.get("lane")) not in now and since is not None:
                went.append((at, float(at - since)))
        before = rows
    standing = [(str(r.get("lane")), red_at[str(r.get("tip"))]) for r in before if str(r.get("tip")) in red_at]
    return went, standing


def first_plans(records: list[dict]) -> list[tuple[int, float]]:
    """(when, seconds) of the first kept plan of each head: its plan at a new commit."""
    seen: set[str] = set()
    out = []
    for rec in sorted(records, key=lambda r: int(r.get("recorded_ns") or 0)):
        head = str(rec.get("head"))
        if head in seen:
            continue
        seen.add(head)
        try:
            at = int(datetime.fromisoformat(str(rec.get("at")).replace("Z", "+00:00")).timestamp())
        except ValueError:
            continue
        out.append((at, float(rec["seconds"])))
    return out


def render_daily(lands: list[tuple[int, float]], dwells: list[tuple[int, float]],
                 standing: list[tuple[str, int]], plans: list[tuple[int, float]], now: int) -> list[str]:
    """One line a UTC day: submit to landed, red dwell (red_at to the pass that opened the row)
    and the plan at a new commit, each as count: p50/p90/max; then each row still standing."""
    days = sorted({day_of(at) for at, _ in (*lands, *dwells, *plans)})

    def on(rows: list[tuple[int, float]], day: str) -> list[float]:
        return [v for at, v in rows if day_of(at) == day]

    out = [f"{d}  submit-to-land {summary(on(lands, d))}  red dwell {summary(on(dwells, d))}  "
           f"plan at a new commit {summary(on(plans, d))}" for d in days]
    out += [f"  red now: {unit} since {day_of(since)} ({span(now - since)})" for unit, since in standing]
    return out or ["no landing, red row or plan in the window"]


def red_states(root: Path, main: str) -> tuple[list[tuple[int, list[dict]]], dict[str, int]]:
    """The red lanes file's states along `main`'s first parents, each with the time of the tip
    the sheriff judged when it wrote it (the parent of its own commit), and the time of each row's
    tip."""
    commits = git(root, "rev-list", "--first-parent", "--reverse", main).split()
    checks = git(root, "cat-file", "--batch-check",
                 stdin="".join(f"{c}:{RED_LANES}\n" for c in commits)).split("\n")
    states: list[tuple[int, list[dict]]] = []
    blob = None
    for commit, line in zip(commits, checks):
        oid = None if line.endswith(" missing") else line.split(" ", 1)[0]
        if oid == blob:
            continue
        blob = oid
        rows: list[dict] = []
        if oid is not None:
            try:
                doc = json.loads(git(root, "cat-file", "-p", oid))
                rows = [r for r in doc.get("rows", []) if isinstance(r, dict)]
            except (ValueError, AttributeError):
                rows = []
        parents = git(root, "show", "-s", "--format=%P", commit).split()
        judged = (git(root, "rev-parse", "--verify", "--quiet", f"{parents[1]}^1").strip()
                  if len(parents) > 1 else (parents[0] if parents else commit))
        at = int(git(root, "show", "-s", "--format=%ct", judged or commit).strip())
        states.append((at, rows))
    tips = sorted({str(r.get("tip")) for _, rows in states for r in rows})
    red_at: dict[str, int] = {}
    for tip in tips:
        try:
            red_at[tip] = int(git(root, "show", "-s", "--format=%ct", tip).strip())
        except (ReadError, ValueError):
            continue
    return states, red_at


def daily(root: Path, args) -> int:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import gate_ledger  # noqa: PLC0415 -- the receipt store's plan times, read only here

    items = read_items(root, log_commit(root, args.log))
    states, red_at = red_states(root, args.main)
    dwells, standing = red_dwells(states, red_at)
    plans = first_plans(gate_ledger.plan_times(root))
    start = point(root, args.since, items) if args.since else 0
    end = point(root, args.until, items) + 1 if args.until else 2 ** 62

    def inside(rows: list[tuple[int, float]]) -> list[tuple[int, float]]:
        return [(at, v) for at, v in rows if start <= at < end]

    print("\n".join(render_daily(inside(land_times(items)), inside(dwells), standing, inside(plans),
                                 int(time.time()))))
    print(f"  plans read from {gate_ledger.store_root(root) / gate_ledger.PLANS_DIR}: this clone's alone")
    return 0


# -- selftest --------------------------------------------------------------------------------

_LANDED = """seq = 8
id = "aaaaaaaaaaaa"

[submit]
commit = "c8"
base = "b0"
machine = "m1"
at = 1000

[land]
candidate = "k8"
base = "b0"
with = [7, 8]
at = 1600
"""

_RETURNED = """seq = 9
id = "bbbbbbbbbbbb"

[submit]
commit = "c9"
base = "b0"
machine = "m1"
at = 1100

[return]
reason = "conflict"
detail = "a.rs"
report = "m:9/attempt-1.log"
at = 1700
"""


def _fixture():
    items = {
        7: {"seq": 7, "submit": {"commit": "c7", "at": 900},
            "land": {"candidate": "k8", "with": [7, 8], "at": 1600}},
        8: parse_item(_LANDED),
        9: parse_item(_RETURNED),
        10: {"seq": 10, "submit": {"commit": "c10", "at": 1750},
             "land": {"candidate": "k10", "with": [10], "at": 2100}},
        11: {"seq": 11, "submit": {"commit": "c11", "at": 1800}, "cancel": {"at": 1900}},
    }
    events = [
        Event(900, "submit"), Event(1000, "submit"), Event(1100, "submit"),
        Event(1600, "land", [7, 8]), Event(1700, "return", [9], "conflict"),
        Event(1750, "submit"), Event(1800, "submit"), Event(1900, "cancel", [11]),
        Event(2100, "land", [10]),
    ]
    committed = {7: 850, 8: 940, 10: 1700}
    integrator = {8: [(1300, "Merge commit 'c7' into HEAD"), (1400, "Merge commit 'c8' into HEAD"),
                      (1450, "docs: File the ledger round of the landed item")]}
    changes = {7: {"I7"}, 8: {"I8"}, 9: {"I10", "I9"}, 10: {"I10"}, 11: {"I11"}}
    return events, items, committed, integrator, changes


_HOOK = "#!/usr/bin/env bash\nset -u\n# ─── gate 0 — one ───\necho a\n# ─── gate 1 — two ───\necho b\n"
_TRACE = "\n".join([
    "+100.000000|.githooks/pre-push|2| set -u",
    "+100.500000|.githooks/pre-push|4| echo a",
    "++101.000000|scripts/lib/x.sh|9| python3 y.py",
    "a continuation line of a traced command",
    "+103.000000|.githooks/pre-push|6| echo b",
])


def selftest() -> int:
    arms = []

    def expect(name: str, got, want) -> None:
        ok = got == want
        arms.append(ok)
        print(f"  [{'ok' if ok else 'FAIL'}] {name}" + ("" if ok else f": {got!r}, want {want!r}"))

    item = parse_item(_LANDED)
    expect("an item's sections and values are read",
           (item["seq"], item["land"]["with"], item["submit"]["commit"]), (8, [7, 8], "c8"))
    for name, text in (("a value of another form is refused", "seq = 1\nx = {a = 1}\n"),
                       ("a line that is no key is refused", "seq = 1\nnonsense\n"),
                       ("a list of strings is refused", 'with = ["a"]\n')):
        try:
            parse_item(text)
            expect(name, "read", "refused")
        except ValueError:
            expect(name, "refused", "refused")
    expect("the four subjects are read",
           [(e.kind, e.seqs, e.reason) for e in (
               parse_subject(1, "submit aa c8"), parse_subject(1, "land 7 8 as k8"),
               parse_subject(1, "return 9 violated"), parse_subject(1, "cancel 11 by m1"))],
           [("submit", [], ""), ("land", [7, 8], ""), ("return", [9], "violated"),
            ("cancel", [11], "")])
    expect("an unknown subject is no event", parse_subject(1, "rebuild queue"), None)
    expect("the causes of a return",
           [cause(r) for r in ("conflict", "derive-failed", "violated", "refused")],
           ["conflict", "derive", "judge", "other"])
    ten = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
    expect("nearest rank", (nearest_rank(ten, 50), nearest_rank(ten, 90), nearest_rank([5], 90)),
           (5, 9, 5))
    expect("spans", [span(s) for s in (59, 90, 3661, 7200)], ["59s", "1m30s", "61m01s", "2h00m"])

    events, items, committed, integrator, changes = _fixture()
    batches, returns = landings(events, items, integrator)
    expect("a pick is the later of the newest submit and the previous attempt's end",
           [(b.seqs, b.pick) for b in batches], [([7, 8], 1000), ([10], 1750)])
    expect("a return's pick and cause", returns, [(1700, 1600, 9, "conflict")])
    expect("items sharing a Change-Id are one change", change_groups(changes),
           {7: 7, 8: 8, 9: 9, 10: 9, 11: 11})
    # 1 item for 100s, 2 for 100s, 3 for 500s, 1 for 100s, 0 for 50s, 1 for 50s, 2 for 100s,
    # 1 for 200s, 0 for the last 1s: 2350 item-seconds over 1201s, peak 3.
    peak, mean = queue_length(events, 900, 2101)
    expect("the queue length, replayed and weighted by time", (peak, round(mean, 4)),
           (3, round(2350 / 1201, 4)))
    expect("a window opening mid-queue counts what was queued", queue_length(events, 1650, 1700),
           (1, 1.0))

    a, b = tally(events, items, committed, integrator, changes, 900, 2101, [1650])
    expect("a landing's batch phases, inferred from the integrator's commits",
           (a.merge_inferred, a.judge_inferred, a.attempt), ([450], [150], [600]))
    expect("a landing's item phases", (sorted(a.author), sorted(a.wait), sorted(a.total)),
           ([50, 60], [0, 100], [600, 700]))
    expect("a derive commit is counted", (a.derive_commits, a.fast_forwards), (1, 0))
    expect("a landing with no integrator commit is a fast-forward",
           (b.merge, b.judge, b.attempt, b.fast_forwards), ([], [], [350], 1))
    expect("a change submitted again is counted once, where it landed",
           (a.resubmits, b.resubmits), ([0, 0], [1]))
    expect("a return falls in the window of its time", (sum(a.returns.values()), b.returns),
           (0, {"conflict": 1, "derive": 0, "judge": 0, "other": 0}))
    lines = render([a, b], "log")
    expect("the table has a column per window", lines[1].count(" | "), 1)
    expect("the 5-minute line reads the p90 of the total",
           [ln for ln in lines if "within 5" in ln][0].split()[-3:], ["no", "|", "no"])
    expect("a time on a cut is after it", (window_of(1649, [1650]), window_of(1650, [1650])),
           (0, 1))

    table = sections(_HOOK)
    expect("the hook's sections", table,
           [(1, "<preamble>"), (3, "gate 0 — one"), (5, "gate 1 — two")])
    expect("seconds per section, a called script's time its caller's",
           section_seconds(_TRACE, "pre-push", table, 104.0),
           [("<preamble>", 0.5), ("gate 0 — one", 2.5), ("gate 1 — two", 1.0)])
    expect("another file's lines open no section",
           section_seconds("+1.0|other/pre-commit|4| x", "pre-push", table, 2.0), [])

    account = "\n".join([
        "land: the attempt's account, from pc4: m1:0000000008-aaaaaaaaaaaa/attempt-1.log",
        "land: | Merge made by the 'ort' strategy.",
        "land: | land: derive: bx --actions -- abi-file file-round",
        "land: | bx: job 19700101T000700Z-worktree-e6cc91 (bx --wait follows it)",
        "land: | bx: actions: hkl001: 1/1 unit(s) measured in 75.0s",
        "land: | [pass 0] abi-file on hkl001, 58.8s",
        "land: | actions: 2 unit(s): 2 pass, 0 fail, 0 not measured, 0 skipped; exit 0; 100.0s",
        "land: | land: judged by the pre-push hook for the line k8 k8 refs/heads/main b0",
    ])
    read = parse_account(account)
    expect("an account's derive run and judgement", (read.derives, read.judged),
           ([(420, 100.0)], True))
    expect("an account with no derive run", parse_account("land: | Merge made").derives, [])
    idle = parse_account("\n".join([
        "land: | land: derive: action `file-round`: no file matches its `when`: nothing to do",
        "land: | land: derive: no derive action has work on this candidate: nothing ran",
        "land: | land: judged by the pre-push hook for the line k9 k9 refs/heads/main b0",
    ]))
    # Red if `parse_account` stops reading ACCOUNT_IDLE.
    expect("an account that says no derive action had work", (idle.derives, idle.judged, idle.idle),
           ([], True, True))
    # Red if `account_phases` drops a landing that derived nothing instead of giving it 0 s.
    expect("a landing whose accounts derived nothing derives 0 s, its merge and judgement untold",
           account_phases(1600, 1000, [7, 8], {7: Account([], False, True), 8: idle}),
           (None, 0.0, None, [0.0, 0.0]))
    # Red if an account that says nothing of its derive is read as having derived nothing.
    expect("an account silent about its derive is not read as 0 s",
           account_phases(1600, 1000, [7, 8], {7: Account([], False), 8: idle}), None)
    first = Account([(1100, 50.0)], False)
    phases = account_phases(1600, 1000, [7, 8], {7: first, 8: read})
    # Derives of 50s and 100s, the later ending at 1150: judge+push 450s, merge 600 - 150 - 450.
    expect("a landing's phases from its items' accounts", phases, (0.0, 150.0, 450.0,
                                                                   [50.0, 100.0]))
    expect("a landing missing an item's account is not read from accounts",
           account_phases(1600, 1000, [7, 8], {8: read}), None)
    expect("a landing whose last account holds no judgement is not read from accounts",
           account_phases(1600, 1000, [8, 7], {7: first, 8: read}), None)
    accounts = {7: Account([(1100, 50.0)], False), 8: Account([(1300, 100.0)], True)}
    c, _ = tally(events, items, committed, integrator, changes, 900, 2101, [1650], accounts)
    expect("an accounted landing's phases replace the inference",
           (c.merge, c.derive, c.derive_item, c.judge, c.merge_inferred),
           ([250.0], [150.0], [50.0, 100.0], [200.0], []))
    idles = {7: Account([], False, True), 8: Account([], True, True)}
    c, _ = tally(events, items, committed, integrator, changes, 900, 2101, [1650], idles)
    # Red if `tally` leaves a landing with no derive out of (c) derive, or splits its attempt.
    expect("a landing with no derive counts 0 s of derive and its attempt whole",
           (c.derive, c.derive_item, c.undivided, c.merge, c.judge, c.merge_inferred),
           ([0.0], [0.0, 0.0], [600.0], [], [], []))
    expect("items per batch", (a.batch_items, b.batch_items), ([2], [1]))
    expect("a count is printed as one", summary([0, 1, 10], str), "3: 1/10/10")
    expect("the integrators, the newest first",
           integrator_ids({1: {"return": {"report": "ma:1/attempt-1.log", "at": 5}},
                           2: {"return": {"report": "mb:2/attempt-2.log", "at": 9}},
                           3: {"return": {"report": "ma:3/attempt-1.log", "at": 2}}}), ["mb", "ma"])
    asked = {7: {"id": "a7", "return": {"report": "mb:7/attempt-1.log", "at": 9}},
             8: {"id": "a8", "return": {"report": "ma:8/attempt-1.log", "at": 2}}, 9: {"id": "a9"}}
    reports = {"mb:0000000007-a7/attempt-1.log": "land: | Merge made",
               "mb:0000000007-a7/attempt-2.log": account,
               "ma:0000000008-a8/attempt-1.log": "land: | " + ACCOUNT_IDLE}
    read_back = accounts_read(asked, [7, 8, 9], reports.get, wz_jobs.SerialPool)
    # Red if an item's account is not its last attempt's, is read from an integrator that holds
    # none, or depends on the order the items' reads end in (the serial pool runs them last first).
    expect("each item's last attempt is read, whatever order the reads end in", read_back,
           {7: parse_account(account), 8: Account([], False, True)})

    # By day: an item counts on the day it landed; a row's dwell runs from its tip to the pass that
    # removed it, a row still standing is listed and not counted; a head's first plan alone counts.
    day = 86400 * 20000
    expect("submit to landed of each landed item", sorted(land_times(items)), [(1600, 600.0), (1600, 700.0),
                                                                                (2100, 350.0)])
    states = [(day + 10, [{"lane": "A", "tip": "t1"}]),
              (day + 50, [{"lane": "A", "tip": "t1"}, {"lane": "B", "tip": "t2"}]),
              (day + 90, [{"lane": "B", "tip": "t2"}]),
              (day + 99, [{"lane": "B", "tip": "t2"}, {"lane": "C", "tip": "gone"}])]
    expect("a row's dwell is red_at to the pass that removed it; a standing row is listed",
           red_dwells(states, {"t1": day, "t2": day + 40}), ([(day + 90, 90.0)], [("B", day + 40)]))
    plans = [{"head": "h1", "at": "2024-10-04T00:00:10Z", "recorded_ns": 1, "seconds": 55.0},
             {"head": "h1", "at": "2024-10-04T00:05:00Z", "recorded_ns": 2, "seconds": 3.0},
             {"head": "h2", "at": "2024-10-05T00:00:00Z", "recorded_ns": 3, "seconds": 19.5}]
    firsts = first_plans(plans)
    expect("only the first plan of a head is a plan at a new commit", [s for _, s in firsts], [55.0, 19.5])
    lines = render_daily([(firsts[0][0], 600.0)], [(firsts[0][0], 90.0)], [("B", firsts[0][0])], firsts,
                         firsts[0][0] + 3600)
    expect("one line a day, then the rows standing",
           [ln.split("  ")[0] for ln in lines], ["2024-10-04", "2024-10-05", ""])
    expect("a day's line says each measure",
           lines[0], "2024-10-04  submit-to-land 1: 10m00s/10m00s/10m00s  red dwell 1: 1m30s/1m30s/1m30s  "
                     "plan at a new commit 1: 55s/55s/55s")

    # The log is read from the remote by its own name, the item commits it names fetched with it.
    with tempfile.TemporaryDirectory() as tmp:
        env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t",
                   GIT_COMMITTER_EMAIL="t@t", GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")

        def g(repo: Path, *args: str) -> str:
            return subprocess.run(["git", "-C", str(repo), "-c", "core.hooksPath=" + os.devnull, *args],
                                  capture_output=True, text=True, check=True, env=env).stdout.strip()

        far, near = Path(tmp) / "far", Path(tmp) / "near"
        for repo in (far, near):
            repo.mkdir()
            g(repo, "init", "-q")
        g(far, "commit", "-q", "--allow-empty", "-m", "item")
        item = g(far, "rev-parse", "HEAD")
        g(far, "update-ref", "refs/bx-land/main/items/aaaaaaaaaaaa", item)
        g(far, "commit", "-q", "--allow-empty", "-m", "submit aaaaaaaaaaaa x")
        tip = g(far, "rev-parse", "HEAD")
        g(far, "update-ref", "refs/bx-land/main/log", tip)
        # Red if the log is read from a local ref, or the item's commit is not fetched with it.
        expect("the log is the remote's, fetched with its items' commits",
               (remote_log(near, str(far), items=True), sorted(present(near, [tip, item]))),
               (tip, sorted([tip, item])))
        g(far, "update-ref", "-d", "refs/bx-land/main/log")
        try:
            remote_log(near, str(far))
            expect("a remote with no log is an error", "read", "refused")
        except ReadError:
            expect("a remote with no log is an error", "refused", "refused")

    # The submit side. Red when a line that is no step is read as one, when the queue's wait is
    # counted as this machine's time, or when a run is put in the window of its last step.
    lines = [
        '{"v":1,"run":"r1","head":"h","step":"preflight","secs":1.5,"rc":0,"at":1000}',
        '{"v":1,"run":"r1","head":"h","step":"descriptor","secs":40.25,"rc":0,"at":1041}',
        '{"v":1,"run":"r1","head":"h","step":"wait","secs":300.0,"rc":0,"at":1341}',
        '{"v":1,"run":"r2","head":"h","step":"preflight","secs":2.0,"rc":1,"at":2000}',
        '{"v":1,"run":"r3","head":"h","step":"preflight","secs":0.5,"rc":0,"at":2999}',
        '{"v":1,"run":"r3","head":"h","step":"cleanup","secs":0.25,"rc":0,"at":3001}',
        "not json",
        '{"v":2,"run":"r9","step":"preflight","secs":1,"rc":0,"at":1}',
        '{"v":1,"run":"r9","step":"preflight","secs":-1,"rc":0,"at":1}',
        '{"v":1,"run":"r9","step":"preflight","secs":true,"rc":0,"at":1}',
        "",
    ]
    steps, bad = parse_steps("\n".join(lines))
    expect("the step lines are read and every other line is counted", (len(steps), bad), (6, 4))
    runs = submit_runs(steps)
    expect("a run is dated by its first step and keeps a refusal",
           (runs["r1"]["at"], runs["r2"]["refused"], runs["r1"]["refused"]), (1000, True, False))
    said = render_submit(runs, 1000, 3002, [2500], "f", bad)
    expect("each window holds the runs its first step ended in",
           [ln for ln in said if ln.startswith("  window")],
           ["  window 1: 1970-01-01T00:16Z .. 1970-01-01T00:41Z: 2 run(s), 1 refused by a step",
            "  window 2: 1970-01-01T00:41Z .. 1970-01-01T00:50Z: 1 run(s), 0 refused by a step"])
    expect("the queue's wait is not this machine's time",
           [ln.split("machine")[1].strip() for ln in said if "on this machine" in ln],
           ["2: 2.0s/42s/42s", "1: 0.8s/0.8s/0.8s"])
    expect("a step of another name follows the known ones",
           [ln.split()[0] for ln in said[2:9]],
           ["descriptor", "preflight", "wait", "cleanup", "on", "window", "descriptor"])
    expect("the lines passed over are said", said[-1].strip().startswith("4 line(s)"), True)
    # Red when a run is put by another load than its own, or a refusal is counted for a window it is not of.
    lines = [json.dumps({"v": 1, "run": f"r{no}", "head": "h", "step": step, "secs": secs, "rc": len(by), "at": 1000 + no, "load": load,
                         **({"by": by} if by else {})})
             for no, load in enumerate((80.5, 3.0, 40.0, 9.0, 20.0)) for step, secs, by in (
                 ("round", 1.0, []), ("preflight", load / 2, ["gate:2", "size-register"][:no] if no < 2 or no == 4 else []))]
    loaded = render_submit(submit_runs(parse_steps("\n".join(lines))[0]), 1000, 1005, [1003], "f", 0)
    expect("the runs are given by the load they said, and what refused them by its name",
           [" ".join(ln.split()) for ln in loaded if ln.startswith(("    load", "    refused"))],
           ["load 3-3 1: 2.5s/2.5s/2.5s; preflight 1: 1.5s/1.5s/1.5s", "load 40-40 1: 21s/21s/21s; preflight 1: 20s/20s/20s",
            "load 80-80 1: 41s/41s/41s; preflight 1: 40s/40s/40s", "refused by gate:2: 1",
            "load 9-9 1: 5.5s/5.5s/5.5s; preflight 1: 4.5s/4.5s/4.5s", "load 20-20 1: 11s/11s/11s; preflight 1: 10s/10s/10s",
            "refused by gate:2: 1", "refused by size-register: 1"])

    failed = arms.count(False)
    print(f"land-flow-stats selftest: {len(arms) - failed}/{len(arms)} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    p = argparse.ArgumentParser(prog="land_flow_stats.py")
    sub = p.add_subparsers(dest="mode", required=True)
    f = sub.add_parser("flow")
    f.add_argument("--log", help="a ref or commit of the log; the remote's own by default")
    f.add_argument("--since")
    f.add_argument("--until")
    f.add_argument("--split", action="append", default=[])
    f.add_argument("--no-accounts", action="store_true")
    d = sub.add_parser("daily")
    d.add_argument("--log", help="a ref or commit of the log; the remote's own by default")
    d.add_argument("--main", default="origin/main")
    d.add_argument("--since")
    d.add_argument("--until")
    h = sub.add_parser("hooks")
    h.add_argument("--commit", required=True)
    h.add_argument("--tree")
    h.add_argument("--hook", choices=["pre-commit", "pre-push", "both"], default="both")
    h.add_argument("--base", default="origin/main")
    s = sub.add_parser("submit")
    s.add_argument("--records", help="a file of land.sh's steps; the clone's own by default")
    s.add_argument("--since")
    s.add_argument("--until")
    s.add_argument("--split", action="append", default=[])
    args = p.parse_args(argv)
    try:
        root = Path(git(Path.cwd(), "rev-parse", "--show-toplevel").strip())
        if args.mode == "daily":
            return daily(root, args)
        if args.mode == "submit":
            return submit(root, args)
        return flow(root, args) if args.mode == "flow" else hooks(root, args)
    except ReadError as exc:
        print(f"land-flow-stats: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
