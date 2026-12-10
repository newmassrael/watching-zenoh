#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the life of each unit red on main, from the run that saw it red
to the run that saw it go, read from the hosted runs, the rows of `deploy/red-lanes.json` and the
`Repays:` trailers of main's history (docs/design/red-lifecycle.md).

    red_life.py [--repo OWNER/NAME] [--days N] [--json]
    red_life.py --sheriff [--apply] [--repo OWNER/NAME] [--days N]
    red_life.py --own UNIT --owner NAME
    red_life.py --selftest

## What is read

- **Observations.** Every finished run of the hosted workflows (`lane_verdicts.WORKFLOWS`) on main
  of the last `--days` days (`DAYS` by default): its jobs, its plan, and the workflow file it ran,
  each read as `commit_verdict.observe` reads it at the commit it judged. A lane step's verdict is
  its lane's (`<lane>`), a job unit's is `job:<job id>` (`red_lanes.JOB`). The fingerprint of an
  observation is the digest the run's plan gave the unit (a reused pass has its source's).
- **Main's order.** The first-parent commits of `HEAD`, oldest first. A run that judged a commit
  off that line says nothing here.
- **Claims.** Each commit of main whose trailer says `Repays: <unit>` (`red_lanes.repays_of`), placed
  at the first-parent commit that landed it.
- **Rows.** `deploy/red-lanes.json` of the tree, and its history on main's first parents for the
  recurrences.

## The states (`life`, red-lifecycle.md 4)

At each commit the observations of a unit fold as one verdict: a fail when any run failed it there,
so a pass after a fail at one commit is a fail (red-lifecycle.md 8). From the row's `tip` on:

    claimed    a claim landed at L and no run judged the unit at L or later
    verified   the first verdict at L or later passed, at a fingerprint none of its fails had
    still red  the first verdict at L or later failed
    flaky      a pass at a fingerprint it failed at (a retry), or a pass and a fail at one commit,
               and nothing since passed at new inputs
    cleared    no claim, and a pass at a fingerprint none of its fails had
    open       none of these

A pass whose fingerprint was not read (a run with no plan kept) closes nothing and is said so.

## The sheriff (red-lifecycle.md 5)

`--sheriff` is what the landing queue's derive action `red-sheriff` runs on every candidate. It
opens a row (`source: hosted`) for each unit whose newest verdict is a fail and that has no row, with
the first commit of the red streak as its `tip`, its newest failing fingerprint as its `digest` and
the run, job, hosted unit and first failing line as its `evidence` (the failed job's first error
annotation, red-lifecycle.md 3). It removes the row of a hosted red that is `verified` or `cleared`.
A row it did not write (the fleet's postsubmit tier's) it never touches; a row's owner it keeps; a
unit `deploy/quarantine.json` holds gets no row. With `--apply` it writes the file; without, it
prints what it would write. When the runs cannot be read, it changes no row and writes the reason
in the file's `sheriff` note (`red_lanes.with_sheriff`), and it exits 0: a reading that failed is
no verdict and holds no landing.

## Exit codes

0 answered (a red is data); 3 answered with some runs unread; 4 the runs could not be read; 2 usage
or a file that does not read. `--sheriff` exits 0 unless its file does not read (2).
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import re
import subprocess
import sys
from pathlib import Path
from typing import Callable, Iterable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import red_lanes  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = "wz-red-life/1"
#: The days of hosted runs read by default.
DAYS = 14
#: A row opened again within this many days of its unit's last row closing is a recurrence.
RECUR_DAYS = 14
#: The one file the sheriff writes (the landing's derive action `red-sheriff`, held to it by
#: derive_outputs_gate.py): a file items write too, merged by its rows (`red_lanes.py --merge`).
WRITES = red_lanes.RED_LANES
#: The longest first failing line kept in a row.
LINE_MAX = 200

PASS, FAIL = "pass", "fail"
OPEN, CLAIMED, VERIFIED, STILL_RED, FLAKY, CLEARED = "open", "claimed", "verified", "still red", "flaky", "cleared"
#: The states whose row the sheriff removes.
CLOSED = (VERIFIED, CLEARED)
EXIT_OK, EXIT_USAGE, EXIT_PARTIAL, EXIT_UNREAD = 0, 2, 3, 4

DIGEST = re.compile(r"^[0-9a-f]{64}$")


class Seen(NamedTuple):
    """One run's verdict of a unit at the commit it judged."""
    unit: str
    commit: str
    verdict: str
    digest: str | None
    run: int
    attempt: int
    job: str
    hosted: str
    when: str
    #: the API's id of the job (its check run), for its annotations; None for a reused pass
    job_id: int | None = None


class Life(NamedTuple):
    state: str
    why: str
    #: the landing that claims the repay, or ""
    claim: str = ""
    #: the commit whose verdict decided the state, or ""
    at: str = ""
    run: int | None = None


# -- the derivation --------------------------------------------------------------------------------


def unit_name(lane: str, job_id: str) -> str:
    """A hosted unit's row unit: its lane, or `job:<job id>` for a job that runs no lane step."""
    return lane if lane else f"{red_lanes.JOB}:{job_id}"


def by_commit(seen: Iterable[Seen], order: list[str]) -> list[tuple[str, list[Seen]]]:
    """The observations on main's first parents, grouped by commit, oldest commit first."""
    pos = {c: i for i, c in enumerate(order)}
    groups: dict[str, list[Seen]] = {}
    for s in seen:
        if s.commit in pos:
            groups.setdefault(s.commit, []).append(s)
    return sorted(groups.items(), key=lambda kv: pos[kv[0]])


def verdict_at(group: list[Seen]) -> str:
    """The verdict of a unit at one commit: a fail when any run failed it there."""
    return FAIL if any(s.verdict == FAIL for s in group) else PASS


def life(row: dict, order: list[str], seen: list[Seen], claims: list[str]) -> Life:
    """The state of a row (module docstring): `seen` its unit's observations, `claims` the landings
    whose commits say they repay it."""
    pos = {c: i for i, c in enumerate(order)}
    tip = pos.get(str(row.get("tip")), -1)
    groups = [(c, g) for c, g in by_commit(seen, order) if pos[c] >= tip]
    failed = {str(row.get("digest"))} | {s.digest for _, g in groups for s in g if s.verdict == FAIL and s.digest}
    landed = [c for c in claims if c in pos and pos[c] > tip]
    claim = max(landed, key=lambda c: pos[c]) if landed else ""

    def newest_fail(g: list[Seen]) -> Seen:
        return max((s for s in g if s.verdict == FAIL), key=lambda s: (s.when, s.run))

    if claim:
        after = [(c, g) for c, g in groups if pos[c] >= pos[claim]]
        if not after:
            return Life(CLAIMED, "the repay landed and no run has judged the unit since", claim)
        c, g = after[0]
        if verdict_at(g) == FAIL:
            both = any(s.verdict == PASS for s in g)
            return Life(STILL_RED, "the first run after the repay failed it" + (" (and another passed it: flaky)"
                                                                               if both else ""),
                        claim, c, newest_fail(g).run)
        digests = {s.digest for s in g}
        if None in digests:
            return Life(CLAIMED, "the first run after the repay passed it, and its fingerprint was not read",
                        claim, c, g[0].run)
        if digests & failed:
            return Life(FLAKY, "the first run after the repay passed it at inputs it failed at: a retry, not a "
                        "repair", claim, c, g[0].run)
        return Life(VERIFIED, "the first run after the repay passed it at new inputs", claim, c, g[0].run)
    flaky: Life | None = None
    for c, g in groups:
        if pos[c] == tip and verdict_at(g) == FAIL and not any(s.verdict == PASS for s in g):
            continue
        if verdict_at(g) == FAIL:
            if any(s.verdict == PASS for s in g):
                flaky = Life(FLAKY, "a run passed it and another failed it at one commit", "", c, newest_fail(g).run)
            continue
        digests = {s.digest for s in g}
        if None in digests:
            continue
        if digests & failed:
            flaky = Life(FLAKY, "a run passed it at inputs it failed at: a retry, not a repair", "", c, g[0].run)
            continue
        return Life(CLEARED, "a run passed it at new inputs, and no commit says it repays it", "", c, g[0].run)
    return flaky or Life(OPEN, "no repay has landed, and no run has passed it since")


def red_streak(groups: list[tuple[str, list[Seen]]]) -> tuple[str, list[Seen]] | None:
    """The first commit of the red at the newest commit a run judged the unit, and that commit's
    observations; None when the newest verdict passed."""
    if not groups or verdict_at(groups[-1][1]) != FAIL:
        return None
    first = groups[-1]
    for c, g in reversed(groups):
        if verdict_at(g) != FAIL:
            break
        first = (c, g)
    return first


def recurred(history: list[tuple[str, list[str]]], days: int = RECUR_DAYS) -> set[str]:
    """The units of the newest rows that were opened again within `days` of their last row closing:
    `history` is the file's units at each commit that changed it, oldest first, as (day, units)."""
    closed: dict[str, dt.date] = {}
    again: set[str] = set()
    present: set[str] = set()
    for day, units in history:
        when = dt.date.fromisoformat(day)
        now = set(units)
        for unit in present - now:
            closed[unit] = when
            again.discard(unit)
        for unit in now - present:
            if unit in closed and (when - closed[unit]).days <= days:
                again.add(unit)
        present = now
    return again & present


class Sheriffed(NamedTuple):
    text: str
    opened: list[dict]
    closed: list[tuple[str, Life]]
    skipped: list[str]


def sheriff(text: str | None, order: list[str], seen: dict[str, list[Seen]], claims: dict[str, list[str]],
            today: dt.date, quarantined: Callable[[str, str], bool], lane_ids: set[str],
            job_ids: dict[str, list[str]] | None, line_of: Callable[[Seen], str]) -> Sheriffed:
    """The file after the sheriff's reading (module docstring); ValueError when `text` does not read."""
    rows, problems = red_lanes.load(text)
    if problems:
        raise ValueError("; ".join(problems))
    out = red_lanes.with_sheriff(text, None, today.isoformat())
    closed: list[tuple[str, Life]] = []
    for row in rows:
        unit = str(row.get("lane"))
        if row.get("source") != "hosted":
            continue
        got = life(row, order, seen.get(unit, []), claims.get(unit, []))
        if got.state in CLOSED:
            out = red_lanes.opened(out, unit)
            closed.append((unit, got))
    opened: list[dict] = []
    skipped: list[str] = []
    for unit in sorted(seen):
        if red_lanes.row_of(rows, unit) is not None:
            continue
        streak = red_streak(by_commit(seen[unit], order))
        if streak is None:
            continue
        tip, group = streak
        newest = by_commit(seen[unit], order)[-1][1]
        fail = max((s for s in newest if s.verdict == FAIL), key=lambda s: (s.when, s.run))
        digest = next((s.digest for s in sorted(newest, key=lambda s: (s.when, s.run), reverse=True)
                       if s.verdict == FAIL and s.digest and DIGEST.match(s.digest)), None)
        if digest is None:
            skipped.append(f"{unit}: red at {fail.commit[:12]} (run {fail.run}), and no fingerprint of it was read")
            continue
        if quarantined(unit, digest):
            skipped.append(f"{unit}: red at {fail.commit[:12]}, held by deploy/quarantine.json")
            continue
        first = min((s for s in group if s.verdict == FAIL), key=lambda s: (s.when, s.run))
        evidence = {"run": first.run, "job": first.job, "unit": first.hosted}
        line = line_of(first)
        if line:
            evidence["line"] = line[:LINE_MAX]
        row = {"lane": unit, "digest": digest, "tip": tip, "culprit": None,
               "since": (first.when[:10] if re.match(r"^\d{4}-\d{2}-\d{2}", first.when) else today.isoformat()),
               "source": "hosted", "evidence": evidence}
        bad = red_lanes.check_row(0, row, lane_ids, job_ids)
        if bad:
            skipped.append(f"{unit}: its row would not hold: {'; '.join(bad)}")
            continue
        out = red_lanes.closed(out, row)
        opened.append(row)
    return Sheriffed(out, opened, closed, skipped)


def summary(states: list[tuple[dict, Life]], again: set[str]) -> dict:
    """The counts the coordinator reads (red-lifecycle.md 4)."""
    count = {s: 0 for s in (OPEN, CLAIMED, VERIFIED, STILL_RED, FLAKY, CLEARED)}
    for _, got in states:
        count[got.state] += 1
    unowned = sum(1 for row, got in states if got.state == OPEN and not row.get("owner"))
    return {"open": count[OPEN], "unowned": unowned, "claimed": count[CLAIMED], "still_red": count[STILL_RED],
            "flaky": count[FLAKY], "verified": count[VERIFIED], "cleared": count[CLEARED],
            "recurred": len({str(r.get("lane")) for r, _ in states} & again)}


def summary_line(s: dict) -> str:
    return (f"open {s['open']} (unowned {s['unowned']}), claimed {s['claimed']}, still red after a repay "
            f"{s['still_red']}, flaky {s['flaky']}, recurred {s['recurred']}; to close: verified {s['verified']}, "
            f"cleared {s['cleared']}")


def row_line(row: dict, got: Life) -> str:
    seen = row.get("evidence") or {}
    parts = [f"{row.get('lane')}@{str(row.get('tip'))[:12]}", got.state, f"owner {row.get('owner') or '-'}"]
    if seen:
        parts.append(f"run {seen.get('run')} / {seen.get('job')}" + (f' "{seen["line"]}"' if seen.get("line") else ""))
    if got.claim:
        parts.append(f"repay landed at {got.claim[:12]}")
    parts.append(got.why)
    return "  ".join(parts)


def owned(text: str | None, unit: str, owner: str) -> str:
    """The file with `owner` as the owner of `unit` 's row; ValueError when it has none."""
    rows, problems = red_lanes.load(text)
    if problems:
        raise ValueError("; ".join(problems))
    row = red_lanes.row_of(rows, unit)
    if row is None:
        raise ValueError(f"{unit} has no row in {red_lanes.RED_LANES}")
    return red_lanes.closed(text, {**row, "owner": owner})


# -- reading ---------------------------------------------------------------------------------------


class Unread(Exception):
    """The hosted runs could not be read."""


def git(root: Path, *args: str) -> str:
    done = subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True, check=False)
    if done.returncode != 0:
        raise ValueError(f"git {' '.join(args)}: {done.stderr.strip()}")
    return done.stdout


def first_parents(root: Path, head: str, since: dt.date) -> list[str]:
    """Main's first-parent commits since the day, oldest first."""
    return git(root, "rev-list", "--first-parent", "--reverse", f"--since={since.isoformat()}", head).split()


def claims_of(root: Path, order: list[str]) -> dict[str, list[str]]:
    """For each unit, the first-parent commits that landed a commit saying it repays it."""
    if not order:
        return {}
    pos = set(order)
    out: dict[str, list[str]] = {}
    base = f"{order[0]}^" if git(root, "rev-list", "--parents", "-n", "1", order[0]).split()[1:] else order[0]
    text = git(root, "log", "--format=%H%x00%B%x01", "--grep=^Repays: ", f"{base}..{order[-1]}")
    for chunk in text.split("\x01"):
        sha, _, message = chunk.strip("\n").partition("\x00")
        units = red_lanes.repays_of(message)
        if not sha or not units:
            continue
        landing = sha if sha in pos else next(
            (c for c in reversed(git(root, "rev-list", "--first-parent", "--ancestry-path",
                                     f"{sha}..{order[-1]}").split()) if c in pos), "")
        for unit in units:
            if landing:
                out.setdefault(unit, []).append(landing)
    return out


def file_history(root: Path, head: str, since: dt.date) -> list[tuple[str, list[str]]]:
    """The units of `deploy/red-lanes.json` at each first-parent commit that changed it, oldest first."""
    out: list[tuple[str, list[str]]] = []
    for line in git(root, "log", "--first-parent", "--reverse", "--format=%H %cs", f"--since={since.isoformat()}",
                    head, "--", red_lanes.RED_LANES).splitlines():
        sha, day = line.split()
        text = subprocess.run(["git", "-C", str(root), "show", f"{sha}:{red_lanes.RED_LANES}"],
                              capture_output=True, text=True).stdout or None
        rows, _ = red_lanes.load(text)
        out.append((day, [str(r.get("lane")) for r in rows]))
    return out


def observations(read, unit_ids: dict[tuple[str, str], str] | None = None) -> list[Seen]:
    """What one run (a `commit_verdict.RunRead`) says of each unit at the commit it judged."""
    import commit_verdict

    commit = commit_verdict.judged_commit(read.run)
    obs, ids = commit_verdict.observe(read._replace(head=None))
    unit_ids = unit_ids if unit_ids is not None else commit_verdict.unit_ids_of(read)
    job_ids = {str(j.get("name") or ""): j.get("id") for j in read.jobs}
    out: list[Seen] = []
    for row, got in obs.items():
        job_id, lane = ids[row]
        hosted = commit_verdict.uid_of(row, ids, unit_ids)
        for s in got:
            verdict = FAIL if s.outcome in commit_verdict.RED else \
                PASS if s.outcome in commit_verdict.JUDGED + (commit_verdict.REUSED,) else None
            if verdict is None:
                continue
            out.append(Seen(unit_name(lane, job_id), commit, verdict, s.digest, s.run, s.attempt, row[1], hosted,
                            s.when, job_ids.get(row[1]) if s.outcome != commit_verdict.REUSED else None))
    return out


def read_runs(root: Path, repo: str, since: dt.date, order: list[str]) -> tuple[dict[str, list[Seen]], list[str]]:
    """Every unit's observations in the finished runs of main since the day, and what could not be
    read of a single run. Unread when the run lists cannot be read."""
    import commit_verdict
    import lane_verdicts
    import plan_store

    commit_verdict.read_from(root)
    fetch = commit_verdict.KeptFetch(commit_verdict.gh_fetch, plan_store.store(commit_verdict.API_STORE, checkout=root))
    show = commit_verdict.git_show(root)
    nights = show(order[-1], commit_verdict.NIGHTS) if order else None
    dispatched = commit_verdict.kinds_of(nights) if nights else {}
    pos = set(order)
    seen: dict[str, list[Seen]] = {}
    unread: list[str] = []
    for wf in lane_verdicts.WORKFLOWS:
        path = f"{commit_verdict.WORKFLOW_DIR}/{wf}"
        runs: list[dict] = []
        page = 1
        try:
            while True:
                got = json.loads(fetch(f"repos/{repo}/actions/workflows/{wf}/runs?branch=main"
                                       f"&created=%3E%3D{since.isoformat()}&per_page=100&page={page}"))
                runs += got.get("workflow_runs") or []
                if len(got.get("workflow_runs") or []) < 100:
                    break
                page += 1
        except (commit_verdict.Unreadable, ValueError, AttributeError) as err:
            raise Unread(f"the runs of {wf}: {err}") from err
        for run in runs:
            if run.get("status") != "completed" or commit_verdict.judged_commit(run) not in pos:
                continue
            head = str(run.get("head_sha") or "")
            text = show(head, path)
            doc = commit_verdict.workflow_doc(text) if text else {}
            kinds = commit_verdict.contexts_of(wf, doc, dispatched)
            kind = commit_verdict.kind_of_run(run, kinds)
            if kind is None or not doc:
                continue
            try:
                read = commit_verdict.RunRead(run, wf, kind, commit_verdict.read_jobs(fetch, repo, int(run["id"])),
                                              commit_verdict.read_plan(fetch, repo, int(run["id"])), doc)
            except commit_verdict.Unreadable as err:
                unread.append(f"run {run.get('id')}: {err}")
                continue
            for s in observations(read):
                seen.setdefault(s.unit, []).append(s)
    return seen, unread


def first_failure(annotations: list[dict]) -> str:
    """The first failure annotation's title and the first line of its message."""
    for a in annotations:
        if isinstance(a, dict) and a.get("annotation_level") == "failure":
            message = str(a.get("message") or "").strip().splitlines()
            return ": ".join(x for x in (str(a.get("title") or "").strip(), message[0].strip() if message else "") if x)
    return ""


def annotation_line(repo: str) -> Callable[[Seen], str]:
    """The first error annotation of an observation's failed job, its first line; "" when none."""
    import commit_verdict

    def line(s: Seen) -> str:
        if s.job_id is None:
            return ""
        try:
            got = json.loads(commit_verdict.gh_fetch(f"repos/{repo}/check-runs/{s.job_id}/annotations?per_page=50"))
        except (commit_verdict.Unreadable, ValueError):
            return ""
        return first_failure(got if isinstance(got, list) else [])

    return line


def quarantine_reader(root: Path, today: dt.date) -> Callable[[str, str], bool]:
    import quarantine_gate

    path = root / quarantine_gate.QUARANTINE
    entries, _ = quarantine_gate.load(path.read_text(encoding="utf-8") if path.is_file() else None)
    return lambda unit, digest: quarantine_gate.active(entries, unit, digest, today) is not None


# -- commands --------------------------------------------------------------------------------------


def read_all(root: Path, repo: str, days: int, today: dt.date) -> tuple[list[str], dict[str, list[Seen]],
                                                                           dict[str, list[str]], list[str]]:
    since = today - dt.timedelta(days=days)
    order = first_parents(root, "HEAD", since)
    seen, unread = read_runs(root, repo, since, order)
    return order, seen, claims_of(root, order), unread


def cmd_read(root: Path, repo: str, days: int, as_json: bool, today: dt.date) -> int:
    path = root / red_lanes.RED_LANES
    rows, problems = red_lanes.load(path.read_text(encoding="utf-8") if path.is_file() else None)
    if problems:
        print(f"red-life: {'; '.join(problems)}", file=sys.stderr)
        return EXIT_USAGE
    try:
        order, seen, claims, unread = read_all(root, repo, days, today)
    except (Unread, ValueError) as err:
        print(f"red-life: the runs could not be read: {err}", file=sys.stderr)
        return EXIT_UNREAD
    states = [(row, life(row, order, seen.get(str(row.get("lane")), []), claims.get(str(row.get("lane")), [])))
              for row in rows]
    again = recurred(file_history(root, "HEAD", today - dt.timedelta(days=days + RECUR_DAYS)))
    counts = summary(states, again)
    if as_json:
        print(json.dumps({"schema": SCHEMA, "summary": counts, "unread": unread,
                          "rows": [{**row, "state": got.state, "why": got.why, "claim": got.claim or None,
                                    "decided_at": got.at or None, "decided_by": got.run,
                                    "recurred": str(row.get("lane")) in again} for row, got in states]},
                         sort_keys=True))
    else:
        print(summary_line(counts))
        for row, got in states:
            print("  " + row_line(row, got) + ("  (recurred)" if str(row.get("lane")) in again else ""))
        for line in unread:
            print(f"  unread: {line}")
    return EXIT_PARTIAL if unread else EXIT_OK


def cmd_sheriff(root: Path, repo: str | None, days: int, apply: bool, today: dt.date) -> int:
    import lane_decl

    path = root / WRITES
    text = path.read_text(encoding="utf-8") if path.is_file() else None
    _, problems = red_lanes.load(text)
    if problems:
        print(f"red-sheriff: {'; '.join(problems)}", file=sys.stderr)
        return EXIT_USAGE
    def read() -> Sheriffed:
        import commit_verdict

        named = repo or commit_verdict.origin_repo(root)
        order, seen, claims, unread = read_all(root, named, days, today)
        if unread:
            raise Unread("; ".join(unread[:3]) + (f" and {len(unread) - 3} more" if len(unread) > 3 else ""))
        lane_ids = set(lane_decl.ids((root / lane_decl.DECL_PATH).read_text(encoding="utf-8")))
        return sheriff(text, order, seen, claims, today, quarantine_reader(root, today), lane_ids,
                       red_lanes.hosted_jobs(root), annotation_line(named))

    got, said = sheriffed(text, read, today)
    for line in said:
        print(line)
    if apply and got.text != (text or ""):
        path.write_text(got.text, encoding="utf-8")
    elif not apply and got.text != (text or ""):
        print("red-sheriff: would write the file (dry run)")
    return EXIT_OK


def sheriffed(text: str | None, read: Callable[[], Sheriffed], today: dt.date) -> tuple[Sheriffed, list[str]]:
    """The sheriff's file and what it says: `read()`'s reading, or, when the runs cannot be read
    (any failure of the reading), the rows as they are with the reason in the file's note."""
    try:
        got = read()
    except Exception as err:  # noqa: BLE001 -- any failure to read is no verdict, and holds no landing
        why = f"{type(err).__name__}: {err}".splitlines()[0][:LINE_MAX]
        return (Sheriffed(red_lanes.with_sheriff(text, why, today.isoformat()), [], [], []),
                [f"red-sheriff: the hosted runs could not be read, no row changed: {why}"])
    said: list[str] = []
    for row in got.opened:
        said.append(f"red-sheriff: opens {row['lane']} red since {row['tip'][:12]} (run {row['evidence']['run']})")
    for unit, why in got.closed:
        said.append(f"red-sheriff: closes {unit}: {why.state}, {why.why} (run {why.run})")
    for line in got.skipped:
        said.append(f"red-sheriff: no row for {line}")
    return got, said


def cmd_own(root: Path, unit: str, owner: str) -> int:
    path = root / red_lanes.RED_LANES
    try:
        text = owned(path.read_text(encoding="utf-8") if path.is_file() else None, unit, owner)
    except ValueError as err:
        print(f"red-life: {err}", file=sys.stderr)
        return EXIT_USAGE
    path.write_text(text, encoding="utf-8")
    print(f"red-life: {unit} is owned by {owner}")
    return EXIT_OK


# -- selftest --------------------------------------------------------------------------------------


def selftest() -> int:
    import tempfile

    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  {'ok  ' if ok else 'FAIL'} {name}" + ("" if ok else f" ({detail})"))
        if not ok:
            failures.append(name)

    order = [f"{i}" * 40 for i in range(8)]
    c = order
    red_d, new_d = "a" * 64, "b" * 64

    def s(commit: str, verdict: str, digest: str | None = red_d, run: int = 1, unit: str = "Z8",
          when: str = "2026-12-09T00:00:00Z") -> Seen:
        return Seen(unit, commit, verdict, digest, run, 1, "test", f"test/{unit}", when, 900 + run)

    row = {"lane": "Z8", "digest": red_d, "tip": c[1], "culprit": None, "since": "2026-12-09", "source": "hosted"}
    fails = [s(c[1], FAIL, run=1), s(c[2], FAIL, run=2)]
    # Red when a state is read off the wrong observation, or a retry or an unread pass closes a red.
    cases = [
        ("a red with no repay and no pass since is open", fails, [], OPEN),
        ("a repay landed with no run since is claimed", fails, [c[3]], CLAIMED),
        ("a pass at new inputs after the repay is verified", fails + [s(c[4], PASS, new_d, 3)], [c[3]], VERIFIED),
        ("a fail after the repay is still red", fails + [s(c[4], FAIL, new_d, 3)], [c[3]], STILL_RED),
        ("a pass after the repay at inputs it failed at is a flake, not a repair",
         fails + [s(c[4], PASS, red_d, 3)], [c[3]], FLAKY),
        ("a fail and a pass after the repay at one commit are still red",
         fails + [s(c[4], PASS, new_d, 3), s(c[4], FAIL, new_d, 4)], [c[3]], STILL_RED),
        ("a retry that passes after a fail at one commit leaves it still red",
         fails + [s(c[4], FAIL, new_d, 3), s(c[4], PASS, new_d, 4)], [c[3]], STILL_RED),
        ("a pass whose inputs were not read closes nothing", fails + [s(c[4], PASS, None, 3)], [c[3]], CLAIMED),
        ("a pass and a fail at one commit, no repay, is flaky", fails + [s(c[2], PASS, red_d, 3)], [], FLAKY),
        ("a retry's pass with no repay is flaky", fails + [s(c[3], PASS, red_d, 3)], [], FLAKY),
        ("a pass at new inputs with no repay clears it", fails + [s(c[4], PASS, new_d, 3)], [], CLEARED),
        ("a repay landed before the red is no repay of it", fails, [c[0]], OPEN),
        ("a later repay is the one judged", fails + [s(c[4], FAIL, new_d, 3), s(c[6], PASS, "c" * 64, 4)],
         [c[3], c[5]], VERIFIED),
    ]
    for name, seen, claims, want in cases:
        got = life(row, order, seen, claims)
        expect(name, got.state == want, got)
    got = life(row, order, fails + [s(c[4], PASS, new_d, 3)], [c[3]])
    expect("a verified red names the repay and the run that judged it",
           got.claim == c[3] and got.at == c[4] and got.run == 3, got)
    expect("the red of the newest verdict starts at the first fail after the last pass",
           red_streak(by_commit([s(c[0], PASS), s(c[1], FAIL), s(c[3], FAIL)], order))[0] == c[1]
           and red_streak(by_commit([s(c[1], FAIL), s(c[2], PASS)], order)) is None
           and red_streak([]) is None)
    # Red when a reopening within the window is missed, or one outside it, or a closing alone, counts.
    expect("a row opened again within RECUR_DAYS recurs",
           recurred([("2026-12-01", ["A", "B"]), ("2026-12-03", ["B"]), ("2026-12-05", ["A", "B"])]) == {"A"})
    expect("one opened again after RECUR_DAYS, or closed for good, does not",
           recurred([("2026-11-01", ["A"]), ("2026-11-02", []), ("2026-12-05", ["A"])]) == set()
           and recurred([("2026-12-01", ["A"]), ("2026-12-02", [])]) == set())

    lanes = {"Z8", "C1", "Q1", "N1"}
    postsubmit_row = {"lane": "C1", "digest": red_d, "tip": c[1], "culprit": None, "since": "2026-12-09"}
    owned_row = {**row, "lane": "Q1", "owner": "reds-1210"}
    text = red_lanes.with_sheriff(red_lanes.closed(red_lanes.closed(red_lanes.closed(None, row), postsubmit_row),
                                                   owned_row), "gh: HTTP 502", "2026-12-08")
    seen = {"Z8": fails + [s(c[4], PASS, new_d, 3)],
            "C1": [s(c[1], FAIL, unit="C1"), s(c[4], PASS, new_d, 3, unit="C1")],
            "Q1": [s(c[1], FAIL, unit="Q1")],
            "N1": [s(c[0], PASS, unit="N1"), s(c[2], FAIL, unit="N1", run=7, when="2026-12-10T01:00:00Z"),
                   s(c[3], FAIL, new_d, unit="N1", run=8)],
            "job:w": [s(c[2], FAIL, unit="job:w")],
            "P1": [s(c[2], FAIL, None, unit="P1")],
            "G1": [s(c[1], FAIL, unit="G1"), s(c[2], PASS, new_d, unit="G1")]}
    got = sheriff(text, order, seen, {"Z8": [c[3]]}, dt.date(2026, 12, 10),
                  lambda unit, _d: unit == "job:w", lanes, {"w": ["ci.yml"]},
                  lambda o: f"[A4-3] run {o.run}")
    rows, _ = red_lanes.load(got.text)
    by = {r["lane"]: r for r in rows}
    # Red when a verified hosted row stays, a fleet row is touched, or an owner is lost.
    expect("the sheriff closes a verified hosted row, keeps a fleet row, and keeps an owner",
           "Z8" not in by and "C1" in by and by.get("Q1", {}).get("owner") == "reds-1210"
           and [u for u, _ in got.closed] == ["Z8"], (sorted(by), got.closed))
    n1 = by.get("N1", {})
    # Red when a new red's row names the wrong tip, digest, day or evidence.
    expect("the sheriff opens a row of a new red at its first red commit, with its newest fingerprint and "
           "the first red's evidence",
           n1.get("tip") == c[2] and n1.get("digest") == new_d and n1.get("since") == "2026-12-10"
           and n1.get("source") == "hosted" and n1.get("culprit") is None
           and n1.get("evidence") == {"run": 7, "job": "test", "unit": "test/N1", "line": "[A4-3] run 7"}, n1)
    expect("no row for a quarantined unit, a unit with no fingerprint read, or one green now",
           "job:w" not in by and "P1" not in by and "G1" not in by
           and any("quarantine" in x for x in got.skipped) and any("no fingerprint" in x for x in got.skipped),
           got.skipped)
    expect("a reading that succeeds removes the sheriff's note, and the file it writes holds",
           red_lanes.sheriff_of(got.text) is None and red_lanes.check(json.loads(got.text), lanes) == [],
           red_lanes.check(json.loads(got.text), lanes))
    again = sheriff(got.text, order, seen, {"Z8": [c[3]]}, dt.date(2026, 12, 10), lambda *_: False, lanes,
                    {"w": ["ci.yml"]}, lambda o: "")
    expect("a second reading of the same runs opens nothing it opened", "N1" not in [r["lane"] for r in again.opened],
           again.opened)
    states = [(r, life(r, order, seen.get(r["lane"], []), {"Z8": [c[3]]}.get(r["lane"], []))) for r in rows]
    counts = summary(states, {"Q1"})
    expect("the summary counts the open, the unowned and the recurred",
           counts["open"] == 2 and counts["unowned"] == 1 and counts["recurred"] == 1 and counts["claimed"] == 0
           and summary_line(counts).startswith("open 2 (unowned 1), claimed 0"), counts)
    expect("an owner is written to a unit's row, and a unit with none is refused",
           red_lanes.row_of(red_lanes.load(owned(got.text, "N1", "reds-1210"))[0], "N1").get("owner") == "reds-1210")
    try:
        owned(got.text, "Z9", "x")
        expect("an owner of a unit with no row is refused", False)
    except ValueError:
        expect("an owner of a unit with no row is refused", True)
    expect("the first failure annotation is read as its title and first line",
           first_failure([{"annotation_level": "warning", "message": "w"},
                          {"annotation_level": "failure", "title": "Layer A4", "message": "[A4-3] x\nmore"}])
           == "Layer A4: [A4-3] x" and first_failure([]) == "")

    import commit_verdict

    doc = {"jobs": {"test": {"name": "test", "steps": [{"name": "Layer C1", "run": "bash scripts/run-ci.sh --layer C1"}]},
                    "w": {"name": "w", "steps": [{"run": "true"}]}}}
    run = {"id": 55, "run_attempt": 1, "created_at": "2026-12-10T00:00:00Z", "head_sha": c[4], "event": "push",
           "display_title": "x", "status": "completed", "conclusion": "failure"}
    jobs = [{"id": 1001, "name": "test", "status": "completed", "conclusion": "success",
             "completed_at": "2026-12-10T01:00:00Z", "steps": [{"name": "Layer C1", "conclusion": "success"}]},
            {"id": 1002, "name": "w", "status": "completed", "conclusion": "failure",
             "completed_at": "2026-12-10T01:00:00Z", "steps": []}]
    obs = {o.unit: o for o in observations(commit_verdict.RunRead(run, "ci.yml", commit_verdict.PUSH, jobs, None, doc))}
    # Red when a lane step is not read as its lane's verdict, or a job unit as job:<id> with its job.
    expect("a run is read as its lanes' and its job units' verdicts at the commit it judged",
           obs.get("C1", Seen("", "", "", None, 0, 0, "", "", "")).verdict == PASS and obs["C1"].commit == c[4]
           and obs.get("job:w") is not None and obs["job:w"].verdict == FAIL and obs["job:w"].job_id == 1002,
           obs)

    with tempfile.TemporaryDirectory() as scratch:
        repo = Path(scratch)

        def g(*args: str) -> str:
            return git(repo, "-c", "user.name=fixture", "-c", "user.email=fixture@invalid",
                       "-c", "commit.gpgsign=false", *args).strip()

        def commit(files: dict[str, str], message: str) -> str:
            for name, body in files.items():
                (repo / name).parent.mkdir(parents=True, exist_ok=True)
                (repo / name).write_text(body, encoding="utf-8")
            g("add", "-A")
            g("commit", "-q", "-m", message)
            return g("rev-parse", "HEAD")

        g("init", "-q", "-b", "main")
        first = commit({"a": "0", red_lanes.RED_LANES: red_lanes.closed(None, row)}, "base")
        direct = commit({"a": "1"}, "fix: a\n\n- b\n\nRepays: Z8\n")
        g("checkout", "-q", "-b", "side")
        commit({"b": "1"}, "fix: b\n\n- c\n\nRepays: job:w\n")
        g("checkout", "-q", "main")
        commit({"c": "1", red_lanes.RED_LANES: red_lanes.opened(red_lanes.closed(None, row), "Z8")}, "chore: c")
        g("merge", "-q", "--no-ff", "-m", "merge side", "side")
        landing = g("rev-parse", "HEAD")
        line = first_parents(repo, "HEAD", dt.date(2000, 1, 1))
        got_claims = claims_of(repo, line)
        # Red when a repay is placed at the commit that wrote it rather than the landing that brought it.
        expect("a repay is placed at the first-parent commit that landed it",
               got_claims == {"Z8": [direct], "job:w": [landing]} and line[0] == first and line[-1] == landing,
               (got_claims, line))
        history = file_history(repo, "HEAD", dt.date(2000, 1, 1))
        expect("the file's history is its units at each commit that changed it",
               [units for _, units in history] == [["Z8"], []], history)


    def refused() -> Sheriffed:
        raise Unread("gh: HTTP 401")

    unread_got, unread_said = sheriffed(text, refused, dt.date(2026, 12, 10))
    after = unread_got.text
    # Red when an unread reading changes a row, or leaves no reason.
    expect("an unread reading changes no row and says why in the file, keeping the day it began",
           red_lanes.load(after)[0] == red_lanes.load(text)[0]
           and (red_lanes.sheriff_of(after) or {}).get("unread", "").startswith("Unread: gh: HTTP 401")
           and (red_lanes.sheriff_of(after) or {}).get("since") == "2026-12-08"
           and "no row changed" in unread_said[0], (red_lanes.sheriff_of(after), unread_said))
    read_got, read_said = sheriffed(text, lambda: got, dt.date(2026, 12, 10))
    expect("a reading's file and lines are what the sheriff says",
           read_got.text == got.text and any(x.startswith("red-sheriff: opens N1") for x in read_said)
           and any(x.startswith("red-sheriff: closes Z8") for x in read_said), read_said)

    print(f"red-life selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="red_life.py", description=__doc__.splitlines()[0])
    parser.add_argument("--selftest", action="store_true")
    parser.add_argument("--sheriff", action="store_true")
    parser.add_argument("--apply", action="store_true")
    parser.add_argument("--own")
    parser.add_argument("--owner")
    parser.add_argument("--repo")
    parser.add_argument("--days", type=int, default=DAYS)
    parser.add_argument("--json", action="store_true")
    try:
        args = parser.parse_args(argv)
    except SystemExit:
        return EXIT_USAGE
    today = dt.datetime.now(dt.timezone.utc).date()
    if args.selftest:
        return selftest()
    if args.own or args.owner:
        if not (args.own and args.owner):
            print("red-life: --own UNIT --owner NAME", file=sys.stderr)
            return EXIT_USAGE
        return cmd_own(ROOT, args.own, args.owner)
    if args.sheriff:
        return cmd_sheriff(ROOT, args.repo, args.days, args.apply, today)
    if args.apply:
        print("red-life: --apply goes with --sheriff", file=sys.stderr)
        return EXIT_USAGE
    try:
        import commit_verdict

        repo = args.repo or commit_verdict.origin_repo(ROOT)
    except Exception as err:  # noqa: BLE001 -- commit_verdict.Refusal: named on stderr
        print(f"red-life: {err}", file=sys.stderr)
        return EXIT_USAGE
    return cmd_read(ROOT, repo, args.days, args.json, today)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
