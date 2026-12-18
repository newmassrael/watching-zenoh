#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the nights of `main` are started when `main` has moved, not
when a schedule fires.

## The defect

`nightly.yml` ran on a schedule (`13 0 * * *`), and `ci.yml`'s night on another (`13 12 * * *`).
GitHub delays scheduled events under load and drops some (docs.github.com, "Events that trigger
workflows", `schedule`): from 2026-12-04 to 2026-12-08 09:00Z the first was given once of five
asked, the second once of four, so every nightly lane's red went unjudged for days and nothing
said so (docs/design/hosted-verdict-flow.md, 2.4).

## The rule

`.github/workflows/night-dispatch.yml` runs this when a run of `ci.yml` on `main` ends, an
event GitHub does not drop, and every hour as the net. A night is a run on `main` of a workflow
`nights.json` names, beside this file, by the name it carries: a run of `nightly.yml` named
"Nightly"; a run of `ci.yml` dispatched
with `night` (named "CI night"); a run of `platform.yml` over both hosts and every target of
their legs (named "Platform night"; a dispatch narrowed by `host` or `only` is not one); a run
of `mutation.yml` named "Mutation" (Layer Cmut, every scope of its table). The
table is data so that the gates that need a workflow to be a night read the same one:
`platform_trigger_paths_gate` holds `platform.yml` to a whole night there. One is due (`due`) when no night of it is in flight, the newest night that
ran (a run with a job: a pending run replaced by a newer one ran nothing) did not judge the commit
`main` is at now, and that night was created at least `PERIOD_H` hours ago. The runs are read,
not the event that made them: a manual dispatch of a night is a night as a scheduled one was.

One night runs at a time (`choose`): while a night of any workflow is in flight none is
dispatched, and of the nights due the one whose newest night is oldest goes first. The account's
runners are shared, and two nights at once only queue against each other; the schedules spread
them twelve hours apart for the same reason. A dispatch is confirmed by the run it made appearing
(`seen`), so the next dispatcher reads it as in flight and asks for no second.

## The push tier goes first

The account's runners are one queue served in the order jobs become ready, with no priority. A
night (43 to 52 jobs) or an asked run dispatched while a push run of `main` is in flight puts its
jobs ahead of the push jobs that become ready after them, and the push verdict waits for the night
to drain. So a night or an ask that is due yields while a push run of `main` is in flight
(`push_in_flight`, `yields`), and goes when the push group is idle: the dispatcher runs when a CI
run ends and every hour, so it is asked again at each gap. A run that has been due `AGING_H` hours
goes anyway (aging): a day of landings with no gap cannot keep the nights from running. Why the
bound is what it is: docs/design/hosted-verdict-flow.md, 4.2, "The push tier goes first".

## A candidate

A release is judged on one commit, with no ref of its own: a package pins the commit, and every
hosted run a release owes runs on it. Those runs are the candidate's (`CANDIDATE`): each night of
the table and each entry of its `candidate` list (`ci.yml`'s push run), dispatched on `BRANCH`
with `sha` set to the commit. Each workflow checks that commit out in every job and names the run
`<title> @ <sha>` (`candidate_title`); that name is the only thing that ties a run to the commit,
since a dispatched run's `head_sha` is the branch's head. `--sha` asks for them (below);
`--verdict` reads, for each, the newest run of that name and folds them into one
verdict (`fold`): red when any run ended other than in success, naming its jobs; otherwise not
yet while one is missing or in flight; otherwise green. The branch's nights are named without a
commit, so no reader of them takes a candidate's run for one, and the dispatcher's rule above
never sees one.

## Change runs

A change run is the night of a workflow at one commit of the branch, less the jobs of a lane whose
cadence is nightly (scripts/lib/lanes.toml; their `if` holds `!inputs.change`): the `change` list
of the table, each entry its night's inputs and `change`, named `<title> @ <sha>`. Its plan
reuses every unit whose key holds a pass, so it runs what the commit moved, and every commit it
reaches carries a verdict of every lane but the nightly ones (docs/design/commit-verdicts.md).
One is owed (`change_owed`) for each entry while no run of its workflow judged the commit the
branch is at as it would: its own run there, a candidate's night there, or the branch's night at
that head. The dispatcher serves them after the asks and before the nights, at the head: when
landings come faster than the runs, the commits between are not run, and a unit there is judged
by the key it shares with a commit that was (`commit_verdict.py`), or asked for by the culprit
search of a red (`hosted_ranges.py`). A night that has been due `AGING_H` hours goes before them,
so a day of landings cannot keep the nightly lanes from being judged.

A change run waits since the oldest landing its workflow has not judged landed, not since the head
did (`change_since`). Read off the head, the wait began again with each landing, so a day of them kept
every change run behind the push runs for as long as it lasted, past any `AGING_H`.

## Asked runs go first

A commit's runs are asked for, not dispatched at once (`ask`): `--sha` dispatches the dispatcher
itself with the commit and the runs' names, a run named `Ask <names> @ <sha>` (`ask_title`), and
that run is the whole record of the ask. Every dispatcher reads the asks among its own dispatched
runs and serves them through the rule the nights keep, one run at a time (`busy`: a night or an
asked run of any workflow in flight holds the next), and before any night (`next_run`): oldest ask
first, its runs in the order it names them. A run answers an ask when it carries the asked name and
was made at or after the ask (`owed`), so asking again for a commit that has run asks for another
run of it. Two askers use this: a release candidate, which owes every run of the table, and the
culprit search of a red push run (`scripts/lib/hosted_ranges.py`), which asks for `ci.yml`'s push
jobs ("CI") at the landing it bisects at, or twice at one commit to tell a flake. The push runs
themselves are not in this queue: they keep their own group and their six runners. The dispatcher
runs when any run of the table ends (`workflow_run` of each workflow's `name`), so the queue moves
on at once; the hourly net stays.

    night_dispatch.py --repo <owner/name> [--apply]
        says which night is due and why; dispatches it with --apply; exit 0, or 1 when the runs
        could not be read or a dispatch made no run
    night_dispatch.py --sha <commit> [--runs "<name>, <name>"] --repo <owner/name> [--apply]
        asks for the runs of the commit, every run of a candidate by default (a dry run without
        --apply), prints the ask's run id, then the same as one JSON line; exit 0, 1 when the ask
        was refused or made no run, 2 for a name no run of the table carries
    night_dispatch.py --verdict <commit> --repo <owner/name>
        one JSON line: the candidate's verdict and each run's; exit 0 green, 1 red, 3 not yet
        (a run missing or in flight), 4 when the runs could not be read
    night_dispatch.py --ended <run id> --repo <owner/name>
        one line, `ran=true` or `ran=false`: whether the run whose end started this one ran a job,
        or another of the table's workflows that ended since this workflow's run before; a read that
        fails says true
    night_dispatch.py --check
        each workflow of a candidate takes the dispatch the table makes, names its night and a
        candidate's run as they are read, checks the candidate's commit out in every job, saves
        no cache from a candidate's run (in an action of this repository a job runs too), and
        starts on no schedule, and the dispatcher takes an ask and runs when any of them ends;
        exit 0, or 1 naming what does not
    night_dispatch.py --selftest
"""

from __future__ import annotations

import datetime as dt
import functools
import json
import re
import subprocess
import sys
import time
from pathlib import Path
from typing import Callable, NamedTuple


class Night(NamedTuple):
    #: The workflow file.
    workflow: str
    #: The inputs its dispatch takes to run the night, as (name, value).
    inputs: tuple[tuple[str, str], ...]
    #: The name (`run-name`) its nights carry; a candidate's run carries it with ` @ <sha>` after.
    title: str
    #: The event its nights are made by, which the API filters on; None for every event.
    event: str | None


#: The table of nights, beside this file (the dispatcher's checkout carries it too).
TABLE = Path(__file__).with_name("nights.json")
#: Where the workflows are, from the root of the tree.
WORKFLOWS = ".github/workflows"
#: The dispatcher's own workflow, and the name of a run of it that asks for runs of a commit
#: (`ask`): the names of the runs asked for, parted by `ASK_SEP`, and the commit.
DISPATCHER = "night-dispatch.yml"
ASK = re.compile(r"^Ask (.+) @ ([0-9a-f]{40})$")
ASK_SEP = ", "


def _entries(doc: dict, key: str) -> tuple[Night, ...]:
    out = []
    for entry in doc.get(key, []):
        try:
            inputs = tuple((str(k), str(v)) for k, v in entry["inputs"].items())
            title = entry["title"]
            if not isinstance(title, str) or not title:
                raise TypeError("no title, so a candidate's run of it could not be named")
            out.append(Night(str(entry["workflow"]), inputs, title, entry["event"]))
        except (KeyError, AttributeError, TypeError) as err:
            raise ValueError(f"{TABLE.name}: an entry without its fields ({err}): {entry!r}") from err
    return tuple(out)


#: The input that makes a night a change run (lane_verdicts.SELECTING, lanes_gate.CHANGE_INPUT).
CHANGE_INPUT = ("change", "true")


def load(text: str) -> tuple[tuple[Night, ...], tuple[Night, ...], tuple[Night, ...]]:
    """The nights of the table's text, the runs a candidate owes besides them, and the change
    runs; ValueError when an entry lacks a field, a workflow has two nights or two change runs, a
    change run is not its workflow's night with `CHANGE_INPUT`, or two runs share a name."""
    doc = json.loads(text)
    nights, others, changes = _entries(doc, "nights"), _entries(doc, "candidate"), _entries(doc, "change")
    names = [night.workflow for night in nights]
    if len(set(names)) != len(names):
        raise ValueError(f"{TABLE.name}: a workflow is named twice: {names}")
    changed = [change.workflow for change in changes]
    if len(set(changed)) != len(changed):
        raise ValueError(f"{TABLE.name}: a workflow has two change runs: {changed}")
    by_workflow = {night.workflow: night for night in nights}
    for change in changes:
        night = by_workflow.get(change.workflow)
        if night is None or sorted(change.inputs) != sorted(night.inputs + (CHANGE_INPUT,)):
            raise ValueError(f"{TABLE.name}: the change run {change.title!r} is not the night of {change.workflow} "
                             f"with {CHANGE_INPUT[0]}={CHANGE_INPUT[1]}, so its pass would not be the night's")
    titles = [(run.workflow, run.title) for run in nights + others + changes]
    if len(set(titles)) != len(titles):
        raise ValueError(f"{TABLE.name}: two runs of a workflow share a name: {titles}")
    bare = [title for _, title in titles]
    if len(set(bare)) != len(bare):
        raise ValueError(f"{TABLE.name}: two runs share a name, and an ask names its runs by name alone: {bare}")
    for title in bare:
        if ASK_SEP.strip() in title or " @ " in title:
            raise ValueError(f"{TABLE.name}: the name {title!r} holds a separator of an ask's name")
    return nights, others, changes


NIGHTS, OTHERS, CHANGES = load(TABLE.read_text(encoding="utf-8"))
#: Every run a candidate owes.
CANDIDATE = NIGHTS + OTHERS
#: Every run a commit can be asked for: a candidate's, and a change run (the culprit search's).
ASKABLE = CANDIDATE + CHANGES
#: A candidate is a whole commit id: a dispatch checks it out as given, and a run is found by it.
SHA = re.compile(r"^[0-9a-f]{40}$")
#: The branch the nights judge.
BRANCH = "main"
#: How long after a night the next one is due: the period the schedules asked for.
PERIOD_H = 24
#: A run in one of these states has not ended: a dispatch now would queue a second night.
IN_FLIGHT = ("queued", "in_progress", "requested", "waiting", "pending")
#: How many of the newest finished runs of a workflow `--ended` reads.
ENDED_READ = 30
#: How many of the dispatcher's dispatched runs are read for asks.
ASKS_READ = 100
#: How long a night or an asked run due while a push run of `main` is in flight yields to it, at
#: most, in hours; past it, it is dispatched though the push run is in flight
#: (docs/design/hosted-verdict-flow.md, 4.2, "The push tier goes first").
AGING_H = 12
#: The push runs of `main`, one for each landing: those the dispatcher yields to, and what tells when
#: a landing landed. How many a page of them holds.
PUSH_WORKFLOW = "ci.yml"
PUSH_READ = 100
#: How long a dispatch waits for the run it made to appear, and how often it looks.
SEEN_WITHIN_S = 90
SEEN_EVERY_S = 10

Runs = list[tuple[dict, "int | None"]]


def _when(stamp: str) -> dt.datetime:
    return dt.datetime.fromisoformat(stamp.replace("Z", "+00:00"))


def is_night(run: dict, night: Night) -> bool:
    """Whether a run of the night's workflow is one of the branch's nights."""
    return run.get("display_title") == night.title


def candidate_title(night: Night, sha: str) -> str:
    """The name a run owed to the candidate `sha` carries."""
    return f"{night.title} @ {sha}"


def in_flight(runs: Runs) -> dict | None:
    """The first run that has not ended, or None."""
    for run, _ in runs:
        if run.get("status") in IN_FLIGHT:
            return run
    return None


def newest_ran(runs: Runs) -> dict | None:
    """The newest run that ran a job: a run that ended cancelled with none was replaced pending."""
    for run, jobs in runs:
        if run.get("status") in IN_FLIGHT or (run.get("conclusion") == "cancelled" and not jobs):
            continue
        return run
    return None


def due(runs: Runs, head: str, now: dt.datetime, period_h: int = PERIOD_H) -> tuple[bool, str]:
    """Whether a night is due, and why. `runs` are its nights on the branch, newest first, each
    with its job count, or None where it was not read (a run that did not end cancelled needs
    none: it ran). `head` is the commit the branch is at."""
    flying = in_flight(runs)
    if flying is not None:
        return False, f"run {flying['id']} is {flying['status']}"
    run = newest_ran(runs)
    if run is None:
        return True, f"no night of {BRANCH} has run"
    if run.get("head_sha") == head:
        return False, f"the newest night, run {run['id']}, judged {head[:12]}, the commit {BRANCH} is at"
    hours = (now - _when(run["created_at"])).total_seconds() / 3600
    if hours < period_h:
        return False, f"the newest night, run {run['id']}, is {hours:.1f} h old, under {period_h} h"
    return True, f"the newest night, run {run['id']}, is {hours:.1f} h old and judged {run['head_sha'][:12]}"


def choose(states: list[tuple[Night, Runs]], head: str, now: dt.datetime) -> tuple[Night | None, list[str]]:
    """The night to dispatch now, or None, and a line for each night saying why."""
    lines: list[str] = []
    for night, runs in states:
        flying = in_flight(runs)
        if flying is not None:
            lines.append(f"{night.workflow}: run {flying['id']} is {flying['status']}")
            return None, lines + ["one night runs at a time: nothing is dispatched while one is in flight"]
    ready: list[tuple[str, Night]] = []
    for night, runs in states:
        is_due, why = due(runs, head, now)
        lines.append(f"{night.workflow}: {'due' if is_due else 'not due'}: {why}")
        if is_due:
            last = newest_ran(runs)
            ready.append((last["created_at"] if last else "", night))
    if not ready:
        return None, lines
    return min(ready, key=lambda pair: pair[0])[1], lines


def seen(runs: list[dict], since: dt.datetime, title: str) -> int | None:
    """The id of a run named `title` dispatched at or after `since`, or None."""
    for run in runs:
        if (run.get("event") == "workflow_dispatch" and run.get("display_title") == title
                and _when(run["created_at"]) >= since):
            return run["id"]
    return None


class Ask(NamedTuple):
    """A run of the dispatcher that asks for runs of one commit (`ask`)."""
    id: int
    created_at: str
    titles: tuple[str, ...]
    sha: str


def ask_title(titles: list[str] | tuple[str, ...], sha: str) -> str:
    """The name of a run of the dispatcher that asks for the runs `titles` of the commit `sha`."""
    return f"Ask {ASK_SEP.join(titles)} @ {sha}"


def asks_of(runs: list[dict]) -> list[Ask]:
    """The asks among the dispatcher's runs, oldest first."""
    out = []
    for run in runs:
        m = ASK.match(str(run.get("display_title", "")))
        if m and run.get("event") == "workflow_dispatch":
            out.append(Ask(run["id"], run["created_at"], tuple(t for t in m.group(1).split(ASK_SEP) if t),
                           m.group(2)))
    return sorted(out, key=lambda a: (a.created_at, a.id))


def owed(asks: list[Ask], dispatched: dict[str, list[dict]],
         table: tuple[Night, ...] = ASKABLE) -> tuple[list[tuple[Ask, Night]], list[str]]:
    """The asked runs no run answers yet, oldest ask first and each ask's runs in the order it names
    them, and a line for each name no run of the table carries. A run answers an ask when it carries
    the asked name with the ask's commit and was made at or after the ask, so an ask of a commit that
    has run asks for another run of it: a verdict read twice at one commit, which tells a flake."""
    by_title = {night.title: night for night in table}
    out: list[tuple[Ask, Night]] = []
    lines: list[str] = []
    for one in asks:
        since = _when(one.created_at)
        for title in one.titles:
            night = by_title.get(title)
            if night is None:
                lines.append(f"ask {one.id}: no run of the table is named {title!r}, so none is dispatched for it")
                continue
            if seen(dispatched.get(night.workflow, []), since, candidate_title(night, one.sha)) is None:
                out.append((one, night))
    return out, lines


def busy(dispatched: dict[str, list[dict]], table: tuple[Night, ...] = ASKABLE) -> dict | None:
    """A night or an asked run of any workflow that has not ended: one runs at a time. A run of a
    workflow under another name (a dispatch of `platform.yml` narrowed to one target) is neither."""
    titles = {night.title for night in table}
    for runs in dispatched.values():
        for run in runs:
            title = str(run.get("display_title", ""))
            asked = re.fullmatch(r"(.+) @ [0-9a-f]{40}", title)
            if run.get("status") in IN_FLIGHT and (title in titles or (asked and asked.group(1) in titles)):
                return run
    return None


class ChangeOwed(NamedTuple):
    """A change run owed at the head, and since when (`change_since`)."""
    night: Night
    since: dt.datetime


def judges(change: Night, night: Night | None, runs: list[dict], sha: str) -> bool:
    """Whether one of `runs`, its workflow's dispatched runs, judged `sha` as the change run would: its
    run named for `sha`, a candidate's night of `sha`, or the branch's `night` run at `sha`."""
    named = {candidate_title(change, sha)} | ({candidate_title(night, sha)} if night else set())
    return any(str(r.get("display_title", "")) in named
               or (night is not None and is_night(r, night) and r.get("head_sha") == sha) for r in runs)


def change_since(judged: Callable[[str], bool], pushes: list[dict], head_at: dt.datetime) -> dt.datetime:
    """Since when a change run owed at the head has been due: since the oldest landing past the newest
    one `judged` landed. `pushes` are `main`'s push runs, newest first, one for each landing;
    `head_at`, the head's own time, answers where the head has no push run yet."""
    since = head_at
    for run in pushes:
        if run.get("event") != "push":
            continue
        if judged(str(run.get("head_sha", ""))):
            break
        since = min(since, _when(run["created_at"]))
    return since


def change_owed(changes: tuple[Night, ...], nights: tuple[Night, ...], dispatched: dict[str, list[dict]],
                head: str, head_at: dt.datetime, pushes: list[dict]) -> list[ChangeOwed]:
    """The change runs owed at `head`: each of `changes` whose workflow has no dispatched run that
    judged `head` as it would (`judges`), the one whose newest change run is oldest first."""
    night_of = {night.workflow: night for night in nights}
    out: list[tuple[str, ChangeOwed]] = []
    for change in changes:
        runs = dispatched.get(change.workflow, [])
        judged = functools.partial(judges, change, night_of.get(change.workflow), runs)
        if judged(head):
            continue
        newest = max((str(r.get("created_at", "")) for r in runs
                      if str(r.get("display_title", "")).startswith(f"{change.title} @ ")), default="")
        out.append((newest, ChangeOwed(change, change_since(judged, pushes, head_at))))
    return [owed for _, owed in sorted(out, key=lambda pair: pair[0])]


def landings(page: Callable[[int], list[dict]], now: dt.datetime) -> list[dict]:
    """`main`'s push runs, newest first, read by pages until one is older than `AGING_H`: a run due
    since before that goes whatever its wait is, so nothing older moves what is dispatched."""
    out: list[dict] = []
    number = 1
    while True:
        runs = page(number)
        out += runs
        if len(runs) < PUSH_READ or now - _when(runs[-1]["created_at"]) >= dt.timedelta(hours=AGING_H):
            return out
        number += 1


def push_in_flight(runs: list[dict]) -> dict | None:
    """The newest push run of `main` that has not ended (`runs` newest first), or None."""
    for run in runs:
        if run.get("event") == "push" and run.get("status") in IN_FLIGHT:
            return run
    return None


def waited_since(night: Night, runs: Runs, sha: str, owed_runs: list[tuple[Ask, Night]]) -> dt.datetime | None:
    """Since when the run `next_run` chose has been due: an asked run since its ask, a night since its
    newest night that ran turned `PERIOD_H` old. None for a night that has never run, which has
    waited longer than any bound."""
    if sha:
        return _when(owed_runs[0][0].created_at)
    last = newest_ran(runs)
    if last is None:
        return None
    return _when(last["created_at"]) + dt.timedelta(hours=PERIOD_H)


def yields(push: dict | None, since: dt.datetime | None, now: dt.datetime,
           aging_h: int = AGING_H) -> tuple[bool, str]:
    """Whether a run due since `since` yields to the push run in flight, and why. The push tier goes
    first: a night's or an ask's jobs enter the one queue of the account's runners ahead of the push
    jobs that become ready after them. A run that has waited `aging_h` hours goes anyway, so a day of
    landings without a gap cannot keep the nights from running."""
    if push is None:
        return False, "no push run of main is in flight"
    waited = None if since is None else (now - since).total_seconds() / 3600
    if waited is not None and waited < aging_h:
        return True, (f"push run {push['id']} is {push['status']}: the push tier goes first "
                      f"(due {waited:.1f} h, under the {aging_h} h it yields at most)")
    said = "never ran" if waited is None else f"due {waited:.1f} h"
    return False, (f"push run {push['id']} is {push['status']}, and this {said}, past the {aging_h} h it "
                   "yields at most: dispatched")


def next_run(flying: dict | None, owed_runs: list[tuple[Ask, Night]], states: list[tuple[Night, Runs]],
             head: str, now: dt.datetime, push: dict | None = None,
             changes: list[ChangeOwed] | None = None) -> tuple[Night | None, str, list[str]]:
    """What to dispatch now: nothing while a run is in flight; else the oldest asked run owed, at its
    commit, before any night (a release's verdict, or a culprit search's step, waits on it); else the
    first change run owed at the head (`changes`, `change_owed`), unless the night `choose` names
    has been due `AGING_H` hours; else that night, at the branch's head (""). Each yields to a push
    run of `main` in flight (`push`) until it has waited `AGING_H` (`yields`), a change run since
    the oldest landing its workflow has not judged (`ChangeOwed.since`). With a line for each reason."""
    if flying is not None:
        return None, "", [f"run {flying['id']} ('{flying.get('display_title')}') is {flying['status']}: "
                          "one night or asked run at a time"]
    since: dt.datetime | None
    if owed_runs:
        first, night = owed_runs[0]
        sha = first.sha
        since = _when(first.created_at)
        lines = [f"ask {first.id} goes before the nights: '{candidate_title(night, first.sha)}'"
                 f" ({len(owed_runs)} asked run(s) owed)"]
    else:
        chosen, lines = choose(states, head, now)
        runs = next((r for n, r in states if n == chosen), [])
        night_since = waited_since(chosen, runs, "", []) if chosen is not None else None
        aged = chosen is not None and (night_since is None or (now - night_since).total_seconds() / 3600 >= AGING_H)
        if changes and not aged:
            night, sha, since = changes[0].night, head, changes[0].since
            lines = lines + [f"the change run '{candidate_title(night, head)}' goes before the nights"
                             f" ({len(changes)} change run(s) owed at {head[:12]})"]
        elif chosen is None:
            return None, "", lines
        else:
            night, sha, since = chosen, "", night_since
            if changes:
                lines = lines + [f"{chosen.workflow}'s night has been due {AGING_H} h or more: it goes before "
                                 f"the {len(changes)} change run(s) owed"]
    wait, why = yields(push, since, now)
    if push is not None:
        lines = lines + [why]
    return (None, "", lines) if wait else (night, sha, lines)


#: A job that ended so did not pass.
RED_JOB = ("failure", "timed_out", "cancelled", "startup_failure", "action_required")


def run_verdict(run: dict | None, jobs: list[dict]) -> tuple[str, list[str]]:
    """One run's verdict, "green", "red", "pending" or "missing", and its red jobs."""
    if run is None:
        return "missing", []
    if run.get("status") in IN_FLIGHT:
        return "pending", []
    if run.get("conclusion") == "success":
        return "green", []
    red = sorted(str(job.get("name")) for job in jobs if job.get("conclusion") in RED_JOB)
    return "red", red or [f"the run ended {run.get('conclusion')} with no job that failed"]


def fold(verdicts: list[str]) -> str:
    """The candidate's verdict from its runs': red wins, then a run not judged yet."""
    for word in ("red", "missing", "pending"):
        if word in verdicts:
            return word
    return "green"


#: A checkout of this repository in a workflow of a candidate: the commit the dispatch names.
CHECKOUT_REF = "${{ inputs.sha }}"
#: The one job whose checkout is the workflow's own revision: the plan's, which holds the planner
#: and judges the candidate's commit by name (scripts/lib/lane_verdicts.py, `check_plan_job`), so
#: a candidate older than the workflow never runs a planner that does not know its call.
PLANNER_JOB, PLANNER_REF = "plan", "${{ github.workflow_sha }}"


def unpinned_checkouts(doc: dict) -> list[str]:
    """The jobs of a workflow with a checkout of this repository that does not check out the
    candidate's commit, but the plan's checkout of its planner."""
    out = []
    for name, job in (doc.get("jobs") or {}).items():
        for step in (job or {}).get("steps") or []:
            uses = str((step or {}).get("uses", ""))
            given = (step or {}).get("with") or {}
            ref = given.get("ref")
            if uses.startswith("actions/checkout@") and "repository" not in given and ref != CHECKOUT_REF \
                    and not (str(name) == PLANNER_JOB and ref == PLANNER_REF):
                out.append(str(name))
    return out


#: An action of this repository a step runs (`uses: ./.github/actions/<name>`), by that path; None
#: when it is not there to read. Its steps run in the job, so a cache it saves is the job's.
Actions = Callable[[str], "dict | None"]

#: How deep an action of this repository may run another before the reading stops.
ACTION_DEPTH = 8


def _guards(cond: str, inputs: frozenset[str] | None) -> bool:
    """Whether a save's condition keeps a candidate's run from saving. In a workflow (`inputs` is
    None) it holds `!inputs.sha`. In an action, whose `inputs` are its own and never the
    dispatch's, it holds `!github.event.inputs.sha` (the dispatch's input, read from the event),
    or reads one of `inputs`: the inputs its caller gave such a condition."""
    if inputs is None:
        return "!inputs.sha" in cond
    return "!github.event.inputs.sha" in cond \
        or any(re.search(rf"\binputs\.{re.escape(name)}\b", cond) for name in inputs)


def _saves(steps: list | None, inputs: frozenset[str] | None, actions: Actions,
           depth: int = 0) -> tuple[bool, list[str]]:
    """Whether `steps` hold a cache save a candidate's run would make, reading into each action of
    this repository they run, and the actions among them that could not be read."""
    unguarded, unread = False, []
    for step in steps or []:
        step = step or {}
        uses = str(step.get("uses", ""))
        if uses.startswith("actions/cache/save@"):
            cond = str(step.get("if", ""))
        elif uses.startswith("Swatinem/rust-cache@"):
            cond = str((step.get("with") or {}).get("save-if", ""))
            if cond.strip().lower() == "false":
                continue
        elif uses.startswith("./"):
            action = actions(uses) if depth < ACTION_DEPTH else None
            if action is None:
                unread.append(uses)
                continue
            given = step.get("with") or {}
            passed = frozenset(str(k) for k, v in given.items() if _guards(str(v), inputs))
            inner, missing = _saves((action.get("runs") or {}).get("steps"), passed, actions, depth + 1)
            unguarded = unguarded or inner
            unread += missing
            continue
        else:
            continue
        if not _guards(cond, inputs):
            unguarded = True
    return unguarded, unread


def unguarded_saves(doc: dict, actions: Actions = lambda _uses: None) -> tuple[list[str], list[str]]:
    """The jobs of a workflow with a cache save that a candidate's run would make too: a run of
    another commit dispatched on main, whose entries main's own runs would then restore. A save
    inside an action of this repository counts as the job's. Second, `<job>: <action>` for each
    such action that could not be read, whose saves are therefore not known."""
    out, unread = [], []
    for name, job in (doc.get("jobs") or {}).items():
        unguarded, missing = _saves((job or {}).get("steps"), None, actions)
        if unguarded:
            out.append(str(name))
        unread += [f"{name}: {uses}" for uses in missing]
    return sorted(set(out)), sorted(set(unread))


def findings(nights: tuple[Night, ...], docs: dict[str, dict | None],
             actions: Actions = lambda _uses: None) -> list[str]:
    """What keeps a run of a candidate, or a night, from being dispatched and read as the table
    says. `docs` are the workflows by file name, parsed, None for one that is missing; `actions`
    reads an action of this repository a step runs."""
    out: list[str] = []
    done: set[str] = set()
    for night in nights:
        doc = docs.get(night.workflow)
        if doc is None:
            out.append(f"{night.workflow}: no such workflow, so its night is never dispatched")
            continue
        on = doc.get("on", doc.get(True)) or {}
        on = {on: None} if isinstance(on, str) else on if isinstance(on, dict) else {k: None for k in on}
        if "workflow_dispatch" not in on:
            out.append(f"{night.workflow}: takes no workflow_dispatch, so the dispatch of its night is refused")
            continue
        declared = ((on.get("workflow_dispatch") or {}).get("inputs") or {})
        for name, _ in night.inputs:
            if name not in declared:
                out.append(f"{night.workflow}: its dispatch declares no input `{name}`, which the night is dispatched with")
        run_name = str(doc.get("run-name", ""))
        if f"'{night.title}'" not in run_name:
            out.append(f"{night.workflow}: its run-name does not name its run '{night.title}', "
                       "so the dispatcher would not see the run it made")
        if night.workflow in done:
            continue
        done.add(night.workflow)
        if "sha" not in declared:
            out.append(f"{night.workflow}: its dispatch declares no input `sha`, so a candidate's commit "
                       "cannot be run")
        if "inputs.sha" not in run_name or " @ {" not in run_name:
            out.append(f"{night.workflow}: its run-name does not name a candidate's run '<title> @ <sha>', "
                       "so --verdict would not find it")
        unpinned = unpinned_checkouts(doc)
        if unpinned:
            out.append(f"{night.workflow}: job(s) {', '.join(unpinned)} check out this repository without "
                       f"`ref: {CHECKOUT_REF}`, so a candidate's run would judge the branch's head")
        unguarded, unread = unguarded_saves(doc, actions)
        if unguarded:
            out.append(f"{night.workflow}: job(s) {', '.join(unguarded)} save a cache with no `!inputs.sha` in "
                       "the condition, so a candidate's run would write entries main's runs restore")
        if unread:
            out.append(f"{night.workflow}: {', '.join(unread)} cannot be read, so whether a candidate's run "
                       "would save a cache there is not known")
        if "schedule" in on:
            out.append(f"{night.workflow}: a schedule starts it too; its night is the dispatcher's, and "
                       "a scheduled run is either a second night no rule asked for or a run no reader names")
    return out


#: The inputs a run of the dispatcher that asks for runs is dispatched with (`ask`).
ASK_INPUTS = ("apply", "sha", "runs")


def dispatcher_findings(doc: dict | None, names: list[str]) -> list[str]:
    """What keeps the dispatcher from taking an ask, or from running when a night or an asked run
    ends. `names` are the workflows' names (`name:`) of the table's runs."""
    if doc is None:
        return [f"{DISPATCHER}: no such workflow, so no night and no asked run is dispatched"]
    out: list[str] = []
    on = doc.get("on", doc.get(True)) or {}
    on = on if isinstance(on, dict) else {}
    declared = ((on.get("workflow_dispatch") or {}).get("inputs") or {})
    for name in ASK_INPUTS:
        if name not in declared:
            out.append(f"{DISPATCHER}: its dispatch declares no input `{name}`, which an ask is dispatched with")
    if "'Ask {0} @ {1}'" not in str(doc.get("run-name", "")):
        out.append(f"{DISPATCHER}: its run-name does not name an ask 'Ask <runs> @ <sha>', so no dispatcher "
                   "reads it")
    listened = set(((on.get("workflow_run") or {}).get("workflows")) or [])
    missing = [name for name in names if name not in listened]
    if missing:
        out.append(f"{DISPATCHER}: its workflow_run does not list {', '.join(missing)}, so the next run waits "
                   "for the hourly net when one of those ends")
    return out


def check(root: Path) -> int:
    import yaml  # PyYAML, as lanes_gate.py reads the workflows; the dispatcher does not need it

    def read(name: str) -> dict | None:
        path = root / WORKFLOWS / name
        return (yaml.safe_load(path.read_text(encoding="utf-8")) or {}) if path.is_file() else None

    def action(uses: str) -> dict | None:
        for name in ("action.yml", "action.yaml"):
            path = root / uses / name
            if path.is_file():
                return yaml.safe_load(path.read_text(encoding="utf-8")) or {}
        return None

    docs: dict[str, dict | None] = {night.workflow: read(night.workflow) for night in ASKABLE}
    names = sorted({str(doc.get("name")) for doc in docs.values() if doc and doc.get("name")})
    found = findings(ASKABLE, docs, action) + dispatcher_findings(read(DISPATCHER), names)
    for line in found:
        print(f"night-dispatch: FAIL -- {line}")
    if found:
        return 1
    print(f"night-dispatch: ok -- {len(NIGHTS)} night(s), {len(CANDIDATE)} run(s) of a candidate and "
          f"{len(CHANGES)} change run(s), each "
          "dispatched as its workflow takes it, named as it is read, checking the candidate out and "
          f"saving no cache from it; {DISPATCHER} takes an ask and runs when any of them ends")
    return 0


def gh(*args: str) -> str:
    return subprocess.run(["gh", *args], capture_output=True, text=True, check=True).stdout


def read_runs(repo: str, night: Night, title: str | None = None) -> list[dict]:
    """The runs on the branch named `title`, the night's own name by default, newest first."""
    title = night.title if title is None else title
    query = f"repos/{repo}/actions/workflows/{night.workflow}/runs?branch={BRANCH}&per_page=30"
    if night.event:
        query += f"&event={night.event}"
    return [r for r in json.loads(gh("api", query))["workflow_runs"] if r.get("display_title") == title]


def _dispatch(repo: str, night: Night, sha: str = "") -> None:
    fields = ["-f", f"ref={BRANCH}"]
    for name, value in night.inputs + ((("sha", sha),) if sha else ()):
        fields += ["-f", f"inputs[{name}]={value}"]
    gh("api", "-X", "POST", f"repos/{repo}/actions/workflows/{night.workflow}/dispatches", *fields)


def _await_run(repo: str, night: Night, title: str, asked: dt.datetime) -> int | None:
    deadline = time.monotonic() + SEEN_WITHIN_S
    while time.monotonic() < deadline:
        time.sleep(SEEN_EVERY_S)
        try:
            made = seen(read_runs(repo, night, title), asked, title)
        except (subprocess.CalledProcessError, KeyError, ValueError):
            made = None
        if made is not None:
            return made
    return None


def with_jobs(repo: str, runs: list[dict]) -> Runs:
    """Each run with its job count, read only for a run that ended cancelled, up to the first
    night that ran: what `due` reads past it does not change its answer."""
    out: Runs = []
    for run in runs:
        jobs = None
        if run.get("conclusion") == "cancelled":
            jobs = int(json.loads(gh("api", f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=1"))["total_count"])
        out.append((run, jobs))
        if run.get("status") not in IN_FLIGHT and (run.get("conclusion") != "cancelled" or jobs):
            break
    return out


def ran(run: dict, jobs: int | None) -> bool:
    """Whether a finished run ran a job: one that ended cancelled with none was replaced pending."""
    return run.get("conclusion") != "cancelled" or bool(jobs)


def listened_since(listeners: list[dict]) -> str | None:
    """When the dispatcher's newest run that a finished run or the net started, and that ran, was
    made; None when none is read. A run the group replaced read nothing, so what ended for it is
    for the next to read; a dispatched one may be a dry run."""
    made = [str(r.get("created_at")) for r in listeners
            if r.get("status") == "completed" and r.get("conclusion") in ("success", "failure")
            and r.get("event") in ("workflow_run", "schedule")]
    return max(made, default=None)


def ended_ran(repo: str, run_id: str) -> bool:
    """`--ended`: whether something a run judged may have changed since the dispatcher last ran."""
    def jobs(run: dict) -> int | None:
        if run.get("conclusion") != "cancelled":
            return None
        return int(json.loads(gh("api", f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=1&filter=all"))["total_count"])

    run = json.loads(gh("api", f"repos/{repo}/actions/runs/{run_id}"))
    if ran(run, jobs(run)):
        return True
    since = listened_since(json.loads(gh(
        "api", f"repos/{repo}/actions/workflows/{DISPATCHER}/runs?status=completed&per_page={ENDED_READ}"))["workflow_runs"])
    if since is None:
        return True
    for workflow in dict.fromkeys(night.workflow for night in ASKABLE):
        got = json.loads(gh("api", f"repos/{repo}/actions/workflows/{workflow}/runs?branch={BRANCH}"
                            f"&status=completed&per_page={ENDED_READ}"))["workflow_runs"]
        if any(ran(r, jobs(r)) for r in got if str(r["id"]) != run_id and str(r.get("updated_at")) >= since):
            return True
    return False


def cmd_ended(repo: str, run_id: str) -> int:
    try:
        said = ended_ran(repo, run_id)
    except (subprocess.CalledProcessError, KeyError, ValueError) as err:
        print(f"night-dispatch: whether run {run_id} ran could not be read ({err})", file=sys.stderr)
        said = True
    print(f"ran={'true' if said else 'false'}")
    return 0


def read_dispatched(repo: str, workflow: str, count: int = 30) -> list[dict]:
    """The runs of `workflow` on the branch made by a dispatch, newest first: the nights, the asked
    runs, and (of the dispatcher) the asks."""
    query = f"repos/{repo}/actions/workflows/{workflow}/runs?branch={BRANCH}&event=workflow_dispatch&per_page={count}"
    return json.loads(gh("api", query))["workflow_runs"]


def dispatch(repo: str, apply: bool) -> int:
    try:
        commit = json.loads(gh("api", f"repos/{repo}/commits/{BRANCH}"))
        head, head_at = commit["sha"], _when(commit["commit"]["committer"]["date"])
        states = [(night, with_jobs(repo, read_runs(repo, night))) for night in NIGHTS]
        dispatched = {w: read_dispatched(repo, w) for w in dict.fromkeys(night.workflow for night in ASKABLE)}
        asks = asks_of(read_dispatched(repo, DISPATCHER, ASKS_READ))
        now = dt.datetime.now(dt.timezone.utc)
        pushes = landings(lambda number: json.loads(gh(
            "api", f"repos/{repo}/actions/workflows/{PUSH_WORKFLOW}/runs?branch={BRANCH}&event=push"
            f"&per_page={PUSH_READ}&page={number}"))["workflow_runs"], now)
    except (subprocess.CalledProcessError, KeyError, ValueError) as err:
        print(f"night-dispatch: the nights could not be read ({err}); nothing dispatched")
        return 1
    owed_runs, notes = owed(asks, dispatched)
    changes = change_owed(CHANGES, NIGHTS, dispatched, head, head_at, pushes)
    night, sha, lines = next_run(busy(dispatched), owed_runs, states, head, now, push_in_flight(pushes), changes)
    for line in notes + lines:
        print(f"night-dispatch: {line}")
    if night is None:
        return 0
    title = candidate_title(night, sha) if sha else night.title
    if not apply:
        print(f"night-dispatch: would dispatch {night.workflow} on {BRANCH} as '{title}' (dry run)")
        return 0
    asked = now.replace(microsecond=0)
    try:
        _dispatch(repo, night, sha)
    except subprocess.CalledProcessError as err:
        print(f"night-dispatch: the dispatch of {night.workflow} was refused: {(err.stderr or '').strip() or err}")
        return 1
    made = _await_run(repo, night, title, asked)
    if made is not None:
        print(f"night-dispatch: DISPATCHED {night.workflow} '{title}' on {BRANCH} at {(sha or head)[:12]}, run {made}")
        return 0
    print(f"night-dispatch: dispatched {night.workflow}, and no run '{title}' appeared within {SEEN_WITHIN_S} s")
    return 1


def ask(repo: str, sha: str, titles: list[str], apply: bool) -> int:
    """Ask the dispatcher for the runs `titles` of the commit `sha`: a run of it named for them
    (`ask_title`), which it and every later dispatcher read and serve before the nights, one at a
    time. The run is the record of the ask; nothing else holds it."""
    known = [night.title for night in ASKABLE]
    unknown = [title for title in titles if title not in known]
    if unknown or not titles:
        print(f"night-dispatch: {unknown or 'no run'} is none of the runs a commit can be asked for: {known}",
              file=sys.stderr)
        return 2
    name = ask_title(titles, sha)
    if not apply:
        print(f"night-dispatch: would ask '{name}' (dry run)")
        return 0
    asked = dt.datetime.now(dt.timezone.utc).replace(microsecond=0)
    fields = ["-f", f"ref={BRANCH}", "-f", "inputs[apply]=true", "-f", f"inputs[sha]={sha}",
              "-f", f"inputs[runs]={ASK_SEP.join(titles)}"]
    try:
        gh("api", "-X", "POST", f"repos/{repo}/actions/workflows/{DISPATCHER}/dispatches", *fields)
    except subprocess.CalledProcessError as err:
        print(f"night-dispatch: the ask was refused: {(err.stderr or '').strip() or err}")
        return 1
    deadline = time.monotonic() + SEEN_WITHIN_S
    made = None
    while made is None and time.monotonic() < deadline:
        time.sleep(SEEN_EVERY_S)
        try:
            made = seen(read_dispatched(repo, DISPATCHER, 10), asked, name)
        except (subprocess.CalledProcessError, KeyError, ValueError):
            made = None
    if made is None:
        print(f"night-dispatch: no run '{name}' appeared within {SEEN_WITHIN_S} s")
        return 1
    print(f"night-dispatch: ASKED '{name}', run {made}")
    print(json.dumps({"sha": sha, "runs": list(titles), "ask": made}, sort_keys=True))
    return 0


def read_jobs(repo: str, run_id: int) -> list[dict]:
    """Every job of a run, page by page; ValueError when the pages hold fewer than they count."""
    out: list[dict] = []
    page = 1
    while True:
        doc = json.loads(gh("api", f"repos/{repo}/actions/runs/{run_id}/jobs?per_page=100&page={page}"))
        out.extend(doc["jobs"])
        if len(out) >= int(doc["total_count"]) or not doc["jobs"]:
            break
        page += 1
    if len(out) < int(doc["total_count"]):
        raise ValueError(f"run {run_id}: read {len(out)} of {doc['total_count']} job(s)")
    return out


def verdict_of(repo: str, sha: str) -> tuple[str, list[dict]]:
    """The candidate's verdict and each run's, read from the API."""
    runs = []
    for night in CANDIDATE:
        title = candidate_title(night, sha)
        found = read_runs(repo, night, title)
        run = found[0] if found else None
        jobs: list[dict] = []
        if run is not None and run.get("status") not in IN_FLIGHT and run.get("conclusion") != "success":
            jobs = read_jobs(repo, run["id"])
        word, red = run_verdict(run, jobs)
        entry = {"workflow": night.workflow, "title": title, "verdict": word}
        if run is not None:
            entry.update(id=run["id"], url=run.get("html_url"), status=run.get("status"),
                         conclusion=run.get("conclusion"))
        if red:
            entry["red_jobs"] = red
        runs.append(entry)
    return fold([entry["verdict"] for entry in runs]), runs


#: --verdict's exit codes by the candidate's verdict.
VERDICT_EXIT = {"green": 0, "red": 1, "pending": 3, "missing": 3}


def verdict(repo: str, sha: str) -> int:
    try:
        word, runs = verdict_of(repo, sha)
    except (subprocess.CalledProcessError, KeyError, ValueError, TypeError) as err:
        print(json.dumps({"sha": sha, "verdict": "unreadable", "error": str(err)}, sort_keys=True))
        return 4
    print(json.dumps({"sha": sha, "verdict": word, "runs": runs}, sort_keys=True))
    return VERDICT_EXIT[word]


def selftest() -> int:
    now = dt.datetime(2026, 12, 8, 9, 0, tzinfo=dt.timezone.utc)
    head, old = "a" * 40, "b" * 40

    def run(run_id: int, created: str, sha: str = old, status: str = "completed",
            conclusion: str | None = "failure", event: str = "schedule", title: str = "Nightly") -> dict:
        return {"id": run_id, "created_at": created, "head_sha": sha, "status": status,
                "conclusion": conclusion, "event": event, "display_title": title}

    day_old, hours_old = "2026-12-07T07:54:22Z", "2026-12-08T02:00:00Z"
    failed = total = 0

    def check(name: str, ok: bool, detail: object = "") -> None:
        nonlocal failed, total
        total += 1
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}{f' ({detail})' if detail else ''}")

    arms = [
        ("no night has run: due", [], True),
        ("a night a day old on another commit: due", [(run(1, day_old), None)], True),
        ("a night under a day old: not due", [(run(1, hours_old), None)], False),
        ("a night of the commit main is at: not due, however old", [(run(1, day_old, sha=head), None)], False),
        ("a night queued: not due", [(run(2, hours_old, status="queued", conclusion=None), None),
                                     (run(1, day_old), None)], False),
        ("a night in progress: not due", [(run(2, hours_old, status="in_progress", conclusion=None), None)], False),
        ("a pending run replaced with no job is not a night", [(run(2, hours_old, conclusion="cancelled"), 0),
                                                               (run(1, day_old), None)], True),
        ("a night cancelled after it ran is a night", [(run(2, hours_old, conclusion="cancelled"), 12),
                                                       (run(1, day_old), None)], False),
        ("a manual dispatch is a night as a scheduled one is",
         [(run(1, hours_old, event="workflow_dispatch"), None)], False),
        ("a green night counts as a red one does", [(run(1, hours_old, conclusion="success"), None)], False),
    ]
    for name, runs, want in arms:
        got, why = due(runs, head, now)
        check(name, got == want, why)
    by_name = {night.workflow: night for night in NIGHTS}
    nightly, ci = by_name["nightly.yml"], by_name["ci.yml"]
    # Red if a run that is not the branch's night (a push run, a dispatch of the push run's jobs,
    # a candidate's run) is read as one, or a night is not.
    check("a run named as the night is ci.yml's night", is_night(run(1, day_old, title="CI night"), ci))
    check("a run of ci.yml named otherwise is not its night", not is_night(run(1, day_old, title="CI"), ci))
    check("a run of nightly.yml named Nightly is its night", is_night(run(1, day_old), nightly))
    check("a candidate's run is not the branch's night",
          not is_night(run(1, day_old, title=candidate_title(nightly, head)), nightly))
    # Red if two nights are dispatched together, or the older one does not go first.
    old_night, new_night = [(run(1, day_old), None)], [(run(2, "2026-12-07T09:00:00Z", title="CI night"), None)]
    flying = [(run(3, hours_old, status="in_progress", conclusion=None, title="CI night"), None)]
    got, _ = choose([(nightly, old_night), (ci, new_night)], head, now)
    check("of two nights due, the one whose last night is older goes first", got is nightly, got)
    got, _ = choose([(nightly, new_night), (ci, old_night)], head, now)
    check("the order of NIGHTS does not decide it", got is ci, got)
    got, _ = choose([(nightly, []), (ci, old_night)], head, now)
    check("a night that never ran goes before one that did", got is nightly, got)
    got, lines = choose([(nightly, old_night), (ci, flying)], head, now)
    check("no night is dispatched while another is in flight", got is None, lines[-1])
    got, _ = choose([(nightly, [(run(1, hours_old), None)]), (ci, [(run(2, hours_old), None)])], head, now)
    check("nothing is dispatched when no night is due", got is None, got)
    asked = dt.datetime(2026, 12, 8, 9, 0, tzinfo=dt.timezone.utc)
    check("the dispatched night appears",
          seen([run(5, "2026-12-08T09:00:04Z", event="workflow_dispatch")], asked, nightly.title) == 5)
    check("a dispatch from before the ask is not this one",
          seen([run(5, "2026-12-08T08:59:00Z", event="workflow_dispatch")], asked, nightly.title) is None)
    check("a scheduled run is not the dispatch",
          seen([run(5, "2026-12-08T09:00:04Z")], asked, nightly.title) is None)
    check("a dispatch of ci.yml that is not its night is not the one asked for",
          seen([run(5, "2026-12-08T09:00:04Z", event="workflow_dispatch", title="CI")], asked, ci.title) is None)
    rc_title = candidate_title(ci, head)
    check("a candidate's run is named by its commit after the night's name", rc_title == f"CI night @ {head}")
    check("the candidate's dispatched run appears by that name",
          seen([run(6, "2026-12-08T09:00:04Z", event="workflow_dispatch", title=rc_title)], asked, rc_title) == 6)
    check("a run of another candidate is not this one's",
          seen([run(6, "2026-12-08T09:00:04Z", event="workflow_dispatch",
                    title=candidate_title(ci, old))], asked, rc_title) is None)
    check("a candidate is a whole commit id", bool(SHA.match(head)) and not SHA.match(head[:12])
          and not SHA.match(head.upper()))
    # Red if a candidate is called green with a run red, missing or running, or a red run's jobs
    # are not named.
    green = run(7, day_old, conclusion="success")
    check("a run that succeeded is green", run_verdict(green, []) == ("green", []))
    check("a run not made yet is missing", run_verdict(None, []) == ("missing", []))
    check("a run in flight is pending",
          run_verdict(run(7, day_old, status="in_progress", conclusion=None), []) == ("pending", []))
    jobs = [{"name": "b", "conclusion": "failure"}, {"name": "a", "conclusion": "timed_out"},
            {"name": "c", "conclusion": "success"}, {"name": "d", "conclusion": "skipped"}]
    check("a red run names its red jobs, and no other", run_verdict(run(7, day_old), jobs) == ("red", ["a", "b"]))
    word, red = run_verdict(run(7, day_old, conclusion="cancelled"), [])
    check("a run that ended other than in success with no red job is red still", word == "red" and red, red)
    check("one red run makes the candidate red", fold(["green", "pending", "red", "missing"]) == "red")
    check("a missing run keeps it from green", fold(["green", "missing", "pending"]) == "missing")
    check("a running run keeps it from green", fold(["green", "pending"]) == "pending")
    check("every run green is green", fold(["green", "green"]) == "green")
    # Red if the table and a workflow drift apart unnoticed, or a workflow that agrees is refused.
    pinned = {"steps": [{"uses": "actions/checkout@v4", "with": {"ref": CHECKOUT_REF, "submodules": True}},
                        {"uses": "actions/checkout@v4", "with": {"repository": "other/repo"}},
                        {"uses": "Swatinem/rust-cache@v2", "with": {"save-if": "false"}},
                        {"uses": "Swatinem/rust-cache@v2",
                         "with": {"save-if": "${{ github.ref == 'refs/heads/main' && !inputs.sha }}"}},
                        {"uses": "actions/cache/save@v4", "if": "github.ref == 'refs/heads/main' && !inputs.sha"}]}
    sha_in = {"sha": {"type": "string"}}
    agreeing = {"nightly.yml": {True: {"workflow_dispatch": {"inputs": dict(sha_in)}},
                                "run-name": "${{ inputs.sha && format('Nightly @ {0}', inputs.sha) || 'Nightly' }}",
                                "jobs": {"j": pinned}},
                "ci.yml": {True: {"push": None, "workflow_dispatch": {"inputs": {"night": {"type": "boolean"},
                                                                                 **sha_in}}},
                           "run-name": "${{ inputs.sha && format('{0} @ {1}', inputs.night && 'CI night' || 'CI', "
                                       "inputs.sha) || (inputs.night && 'CI night' || ' ') }}",
                           "jobs": {"j": pinned, PLANNER_JOB: {"steps": [
                                    {"uses": "actions/checkout@v4", "with": {"ref": PLANNER_REF}}]}}}}
    pair = (nightly, ci)
    check("workflows that take their runs as the table says pass", findings(pair, agreeing) == [],
          findings(pair, agreeing))

    def with_ci(change: dict) -> dict:
        return {**agreeing, "ci.yml": {**agreeing["ci.yml"], **change}}

    drifted = [
        ("a night's workflow that is missing", {"ci.yml": agreeing["ci.yml"]}, "no such workflow"),
        ("a workflow with no dispatch", {**agreeing, "nightly.yml": {**agreeing["nightly.yml"], True: {"push": None}}},
         "takes no workflow_dispatch"),
        ("a dispatch input the workflow does not declare",
         with_ci({True: {"workflow_dispatch": {"inputs": dict(sha_in)}}}), "no input `night`"),
        ("a dispatch with no `sha`",
         with_ci({True: {"workflow_dispatch": {"inputs": {"night": {}}}}}), "no input `sha`"),
        ("a schedule beside the dispatcher",
         {**agreeing, "nightly.yml": {**agreeing["nightly.yml"],
                                      True: {"workflow_dispatch": {"inputs": dict(sha_in)},
                                             "schedule": [{"cron": "1 1 * * *"}]}}},
         "a schedule starts it too"),
        ("a run-name that does not name the night", with_ci({"run-name": "${{ inputs.sha && format('X @ {0}', "
                                                                           "inputs.sha) || 'X' }}"}),
         "does not name its run"),
        ("a run-name that does not name a candidate's run", with_ci({"run-name": "${{ inputs.night && 'CI night' "
                                                                                  "|| ' ' }}"}),
         "does not name a candidate's run"),
        ("a checkout of the branch's head", with_ci({"jobs": {"k": {"steps": [{"uses": "actions/checkout@v4"}]}}}),
         "job(s) k check out"),
        # Red if the planner's revision is taken by a job that judges what it checks out.
        ("a checkout of the workflow's revision outside the plan",
         with_ci({"jobs": {"k": {"steps": [{"uses": "actions/checkout@v4", "with": {"ref": PLANNER_REF}}]}}}),
         "job(s) k check out"),
        ("a rust-cache a candidate's run would save",
         with_ci({"jobs": {"k": {"steps": [{"uses": "Swatinem/rust-cache@v2",
                                            "with": {"save-if": "${{ github.ref == 'refs/heads/main' }}"}}]}}}),
         "job(s) k save a cache"),
        ("a cache save a candidate's run would make",
         with_ci({"jobs": {"k": {"steps": [{"uses": "actions/cache/save@v4",
                                            "if": "github.ref == 'refs/heads/main'"}]}}}),
         "job(s) k save a cache"),
    ]
    for name, docs, want in drifted:
        got = findings(pair, docs)
        check(f"refused: {name}", len(got) == 1 and want in got[0], got)
    # Red if a save inside an action of this repository escapes the reading, or one its caller
    # guards is refused.
    saves_when_asked = {"runs": {"steps": [
        {"uses": "actions/cache/restore@v4", "id": "c"},
        {"uses": "actions/cache/save@v4", "if": "inputs.save == 'true' && steps.c.outputs.cache-hit != 'true'"}]}}
    library = {"./a": saves_when_asked,
               "./outer": {"runs": {"steps": [{"uses": "./a", "with": {"save": "${{ inputs.keep }}"}}]}},
               "./b": {"runs": {"steps": [{"uses": "actions/cache/save@v4", "if": "github.ref == 'refs/heads/main'"}]}},
               "./c": {"runs": {"steps": [{"uses": "actions/cache/save@v4",
                                           "if": "github.ref == 'refs/heads/main' && !github.event.inputs.sha"}]}}}

    def calls(uses: str, given: dict) -> dict:
        return with_ci({"jobs": {"k": {"steps": [{"uses": uses, "with": given}]}}})

    guarded = "${{ github.ref == 'refs/heads/main' && !inputs.sha }}"
    got = findings(pair, calls("./a", {"save": guarded}), library.get)
    check("an action whose save reads an input its caller guards passes", got == [], got)
    got = findings(pair, calls("./outer", {"keep": guarded}), library.get)
    check("so does one that hands that input to the action that saves", got == [], got)
    got = findings(pair, calls("./c", {}), library.get)
    check("so does an action whose save reads the dispatch's `sha` from the event", got == [], got)
    for name, docs, want in [
        ("an action whose save its caller does not guard",
         calls("./a", {"save": "${{ github.ref == 'refs/heads/main' }}"}), "job(s) k save a cache"),
        ("an action that saves on main whatever its caller says", calls("./b", {"save": guarded}),
         "job(s) k save a cache"),
        ("an action that is not there to read", calls("./gone", {"save": guarded}), "k: ./gone cannot be read"),
    ]:
        got = findings(pair, docs, library.get)
        check(f"refused: {name}", len(got) == 1 and want in got[0], got)
    for name, text, want in [
        ("a table naming a workflow's night twice",
         '{"nights": [{"workflow": "a.yml", "inputs": {}, "title": "A", "event": null},'
         ' {"workflow": "a.yml", "inputs": {}, "title": "B", "event": null}]}', "twice"),
        ("two runs of a workflow with one name",
         '{"nights": [{"workflow": "a.yml", "inputs": {}, "title": "A", "event": null}],'
         ' "candidate": [{"workflow": "a.yml", "inputs": {}, "title": "A", "event": null}]}', "share a name"),
        ("a table entry without its fields", '{"nights": [{"workflow": "a.yml"}]}', "without its fields"),
        ("a table entry with no title",
         '{"nights": [{"workflow": "a.yml", "inputs": {}, "title": null, "event": null}]}', "no title"),
    ]:
        try:
            load(text)
            check(f"refused: {name}", False)
        except ValueError as err:
            check(f"refused: {name}", want in str(err), err)
    nights, others, _ = load('{"nights": [{"workflow": "a.yml", "inputs": {}, "title": "A", "event": null}],'
                             ' "candidate": [{"workflow": "a.yml", "inputs": {"x": "1"}, "title": "A2", "event": null}]}')
    check("a candidate owes the nights and the table's other runs", len(nights) == 1 and len(others) == 1
          and others[0].inputs == (("x", "1"),))
    a_night = '{"nights": [{"workflow": "a.yml", "inputs": {"n": "1"}, "title": "A", "event": null}], "change": ['
    _, _, read_changes = load(a_night + '{"workflow": "a.yml", "inputs": {"change": "true", "n": "1"}, '
                              '"title": "A change", "event": null}]}')
    check("a change run is read with its night's inputs and the change input",
          [c.title for c in read_changes] == ["A change"], read_changes)
    # Red if a change run that is not its night with the change input is read: its pass would be
    # keyed as the night's and judge other jobs.
    for name, text, want in [
        ("a change run of a workflow with no night",
         a_night + '{"workflow": "b.yml", "inputs": {"change": "true"}, "title": "B change", "event": null}]}',
         "is not the night of b.yml"),
        ("a change run missing its night's inputs",
         a_night + '{"workflow": "a.yml", "inputs": {"change": "true"}, "title": "A change", "event": null}]}',
         "is not the night of a.yml"),
        ("a change run with no change input",
         a_night + '{"workflow": "a.yml", "inputs": {"n": "1"}, "title": "A change", "event": null}]}',
         "is not the night of a.yml"),
        ("two change runs of a workflow",
         a_night + '{"workflow": "a.yml", "inputs": {"change": "true", "n": "1"}, "title": "A1", "event": null},'
         ' {"workflow": "a.yml", "inputs": {"change": "true", "n": "1"}, "title": "A2", "event": null}]}',
         "two change runs"),
    ]:
        try:
            load(text)
            check(f"refused: {name}", False)
        except ValueError as err:
            check(f"refused: {name}", want in str(err), err)
    # Red if an asked run waits behind a night, two runs go at once, an answered ask is asked
    # again, or an ask is read from a run that is not one.
    sha2 = "c" * 40
    ask_runs = [run(20, "2026-12-08T08:00:00Z", event="workflow_dispatch", title=ask_title(["CI", "Nightly"], sha2)),
                run(21, "2026-12-08T08:30:00Z", event="workflow_dispatch", title="Night dispatch"),
                run(22, "2026-12-08T08:10:00Z", title=ask_title(["CI"], head))]
    asks = asks_of(ask_runs)
    check("an ask is read from a dispatched run of its name, and nothing else is one",
          [(a.id, a.titles, a.sha) for a in asks] == [(20, ("CI", "Nightly"), sha2)], asks)
    ci_push = {night.title: night for night in CANDIDATE}["CI"]
    pending, notes = owed(asks, {})
    check("an ask no run answers owes each run it names, in its order",
          [(a.id, n.title) for a, n in pending] == [(20, "CI"), (20, "Nightly")] and not notes, pending)

    def asked_run(run_id: int, created: str, night: Night, sha: str, status: str = "completed") -> dict:
        return run(run_id, created, status=status, conclusion=None if status != "completed" else "failure",
                   event="workflow_dispatch", title=candidate_title(night, sha))

    pending, _ = owed(asks, {ci_push.workflow: [asked_run(30, "2026-12-08T08:05:00Z", ci_push, sha2)]})
    check("a run of the asked name and commit made after the ask answers it",
          [n.title for _, n in pending] == ["Nightly"], pending)
    pending, _ = owed(asks, {ci_push.workflow: [asked_run(30, "2026-12-08T07:05:00Z", ci_push, sha2)]})
    check("a run of the commit made before the ask does not answer it: an ask again is a run again",
          [n.title for _, n in pending] == ["CI", "Nightly"], pending)
    pending, _ = owed(asks, {ci_push.workflow: [asked_run(30, "2026-12-08T08:05:00Z", ci_push, head)]})
    check("a run of another commit does not answer it", [n.title for _, n in pending] == ["CI", "Nightly"], pending)
    pending, notes = owed(asks_of([run(23, "2026-12-08T08:00:00Z", event="workflow_dispatch",
                                       title=ask_title(["Nope"], sha2))]), {})
    check("a name no run of the table carries is said, and owes nothing", pending == [] and len(notes) == 1, notes)
    pending, _ = owed(asks_of([run(24, "2026-12-08T07:00:00Z", event="workflow_dispatch",
                                   title=ask_title(["Mutation"], head))] + ask_runs), {})
    check("the oldest ask is served first", pending[0][0].id == 24, pending)
    flying_ask = {ci_push.workflow: [asked_run(31, hours_old, ci_push, sha2, status="in_progress")]}
    check("an asked run in flight holds the queue", busy(flying_ask) is not None)
    check("a night in flight holds the queue",
          busy({nightly.workflow: [run(32, hours_old, status="queued", conclusion=None,
                                       event="workflow_dispatch")]}) is not None)
    check("a run under another name (a narrowed dispatch) does not hold it",
          busy({"platform.yml": [run(33, hours_old, status="in_progress", conclusion=None,
                                     event="workflow_dispatch", title="Platform")]}) is None)
    states_due = [(nightly, old_night), (ci, new_night)]
    pending, _ = owed(asks, {})
    got, got_sha, _ = next_run(None, pending, states_due, head, now)
    check("an asked run goes before a night that is due", got is ci_push and got_sha == sha2, (got, got_sha))
    got, got_sha, _ = next_run(None, [], states_due, head, now)
    check("with nothing asked the nights go as before", got is nightly and got_sha == "", got)
    got, _, lines = next_run(busy(flying_ask), pending, states_due, head, now)
    check("nothing goes while a night or an asked run is in flight", got is None, lines)
    # Red if a night or an ask goes ahead of a push run in flight before it has waited AGING_H, waits
    # past it, or waits when no push run is in flight.
    push = {"id": 90, "event": "push", "status": "in_progress"}
    got, _, lines = next_run(None, [], states_due, head, now, push)
    check("a night due 1 h yields to a push run in flight", got is None and "push tier goes first" in lines[-1], lines)
    got, got_sha, lines = next_run(None, pending, states_due, head, now, push)
    check("an ask made 1 h ago yields to a push run in flight", got is None and got_sha == "", lines)
    aged = [(nightly, [(run(3, "2026-12-06T08:00:00Z"), None)])]
    got, _, lines = next_run(None, [], aged, head, now, push)
    check("a night due past AGING_H goes though a push run is in flight", got is nightly and "dispatched" in lines[-1],
          lines)
    got, _, lines = next_run(None, [], [(nightly, [])], head, now, push)
    check("a night that never ran goes though a push run is in flight", got is nightly, lines)
    got, _, _ = next_run(None, [], states_due, head, now, None)
    check("with no push run in flight a due night goes", got is nightly, got)
    check("a push run that ended is not in flight, nor a dispatched run",
          push_in_flight([{"id": 1, "event": "push", "status": "completed"},
                          {"id": 2, "event": "workflow_dispatch", "status": "queued"}]) is None
          and push_in_flight([{"id": 3, "event": "push", "status": "pending"}])["id"] == 3)
    check("a run due under AGING_H yields, one past it does not",
          yields(push, now - dt.timedelta(hours=AGING_H - 1), now)[0]
          and not yields(push, now - dt.timedelta(hours=AGING_H + 1), now)[0])
    # Red if the dispatcher stops taking asks or stops running when a run of the table ends.
    names = ["CI", "Nightly"]
    dispatcher = {True: {"workflow_run": {"workflows": list(names)},
                         "workflow_dispatch": {"inputs": {name: {} for name in ASK_INPUTS}}},
                  "run-name": "${{ inputs.sha && format('Ask {0} @ {1}', inputs.runs, inputs.sha) || 'Night dispatch' }}"}
    check("a dispatcher that takes an ask and runs when each run ends passes",
          dispatcher_findings(dispatcher, names) == [], dispatcher_findings(dispatcher, names))
    for name, doc, want in [
        ("no dispatcher", None, "no such workflow"),
        ("a dispatcher that does not run when one of the runs ends",
         {**dispatcher, True: {**dispatcher[True], "workflow_run": {"workflows": ["CI"]}}}, "does not list Nightly"),
        ("a dispatcher whose dispatch takes no `runs`",
         {**dispatcher, True: {**dispatcher[True], "workflow_dispatch": {"inputs": {"apply": {}, "sha": {}}}}},
         "no input `runs`"),
        ("a dispatcher whose run-name names no ask", {**dispatcher, "run-name": "Night dispatch"}, "does not name an ask"),
    ]:
        got = dispatcher_findings(doc, names)
        check(f"refused: {name}", len(got) == 1 and want in got[0], got)
    for name, text, want in [
        ("two runs of two workflows with one name",
         '{"nights": [{"workflow": "a.yml", "inputs": {}, "title": "A", "event": null},'
         ' {"workflow": "b.yml", "inputs": {}, "title": "A", "event": null}]}', "by name alone"),
        ("a name holding an ask's separator",
         '{"nights": [{"workflow": "a.yml", "inputs": {}, "title": "A, B", "event": null}]}', "separator"),
    ]:
        try:
            load(text)
            check(f"refused: {name}", False)
        except ValueError as err:
            check(f"refused: {name}", want in str(err), err)
    _selftest_changes(check, run, now, head, old)
    print(f"night-dispatch selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def _selftest_changes(check: Callable[..., None], run: Callable[..., dict], now: dt.datetime, head: str,
                      old: str) -> None:
    """The change runs: which are owed at the head, and where they go in the queue; `check` counts
    the arms."""
    by_title = {c.title: c for c in CHANGES}
    ci_change, nightly_change = by_title["CI change"], by_title["Nightly change"]
    nights = {n.workflow: n for n in NIGHTS}

    def made(run_id: int, created: str, title: str, sha: str = old, status: str = "completed") -> dict:
        return run(run_id, created, sha=sha, status=status, event="workflow_dispatch", title=title)

    pair = (ci_change, nightly_change)
    landed = now - dt.timedelta(minutes=10)

    def owed_at(dispatched: dict[str, list[dict]]) -> list[Night]:
        return [owed.night for owed in change_owed(pair, NIGHTS, dispatched, head, landed, [])]

    # Red if a change run is owed at a head some run already judged as it would, or not owed at one
    # no run judged.
    check("a change run is owed at a head no run judged",
          owed_at({}) == [ci_change, nightly_change])
    for name, runs in [
        ("its own run there", [made(1, "2026-12-08T08:00:00Z", candidate_title(ci_change, head))]),
        ("a candidate's night there", [made(1, "2026-12-08T08:00:00Z", candidate_title(nights["ci.yml"], head))]),
        ("the branch's night at that head", [made(1, "2026-12-08T08:00:00Z", "CI night", sha=head)]),
    ]:
        check(f"no change run is owed at a head judged by {name}",
              owed_at({"ci.yml": runs}) == [nightly_change])
    check("a change run of an older commit does not answer the head",
          owed_at({"ci.yml": [made(1, "2026-12-08T08:00:00Z", candidate_title(ci_change, old))]})
          == [nightly_change, ci_change])
    check("a candidate's push-jobs run there is not the change run",
          ci_change in owed_at({"ci.yml": [made(1, "2026-12-08T08:00:00Z", f"CI @ {head}")]}))

    def listener(created: str, event: str, conclusion: str | None, status: str = "completed") -> dict:
        return {"created_at": created, "event": event, "conclusion": conclusion, "status": status}

    # Red if a listener the group replaced, or one still running, is read as having read what ended.
    check("what ended is read since the newest listener that ran, not since one replaced or a dry run",
          listened_since([listener("2026-12-08T06:00:00Z", "workflow_run", None, "in_progress"),
                          listener("2026-12-08T05:00:00Z", "workflow_run", "cancelled"),
                          listener("2026-12-08T04:00:00Z", "workflow_dispatch", "success"),
                          listener("2026-12-08T03:00:00Z", "schedule", "failure"),
                          listener("2026-12-08T02:00:00Z", "workflow_run", "success")]) == "2026-12-08T03:00:00Z"
          and listened_since([]) is None)
    check("a run that ended cancelled with no job ran nothing; any other ran",
          [ran({"conclusion": c}, n) for c, n in (("cancelled", 0), ("cancelled", 2), ("failure", None))]
          == [False, True, True])
    # Red if a change run waits behind a night under AGING_H, goes before an ask or before a night
    # past AGING_H, or goes while a run is in flight.
    day_due = [(nights["nightly.yml"], [(run(1, "2026-12-07T07:00:00Z"), None)])]
    aged = [(nights["nightly.yml"], [(run(1, "2026-12-06T07:00:00Z"), None)])]
    due_ci, due_nightly = [ChangeOwed(ci_change, landed)], [ChangeOwed(nightly_change, landed)]
    got, sha, lines = next_run(None, [], day_due, head, now, None, due_ci)
    check("a change run goes at the head before a night due under AGING_H", got is ci_change and sha == head, lines)
    got, sha, lines = next_run(None, [], aged, head, now, None, due_ci)
    check("a night due past AGING_H goes before the change runs", got is nights["nightly.yml"] and sha == "", lines)
    got, sha, lines = next_run(None, [], [], head, now, None, due_ci)
    check("a change run goes when no night is due", got is ci_change and sha == head, lines)
    ask = Ask(7, "2026-12-08T08:00:00Z", ("CI",), old)
    ci_push = {n.title: n for n in CANDIDATE}["CI"]
    got, sha, _ = next_run(None, [(ask, ci_push)], day_due, head, now, None, due_ci)
    check("an asked run goes before a change run", got is ci_push and sha == old, (got, sha))
    push = {"id": 90, "event": "push", "status": "in_progress"}
    got, _, lines = next_run(None, [], [], head, now, push, due_ci)
    check("a change run of a head that landed 10 min ago yields to a push run", got is None, lines)
    # Red if a landing starts the wait of a change run again: a day of them, a push run in flight all
    # the while, then keeps it from ever running.
    def landing(hours: int) -> dict:
        return {"id": 100 - hours, "event": "push", "status": "completed" if hours else "in_progress",
                "head_sha": f"{hours:040x}" if hours else head,
                "created_at": (now - dt.timedelta(hours=hours)).strftime("%Y-%m-%dT%H:%M:%SZ")}

    def in_a_day_of_landings(dispatched: dict[str, list[dict]]) -> Night | None:
        pushes = [landing(hours) for hours in range(AGING_H + 3)]
        owing = change_owed((ci_change,), NIGHTS, dispatched, head, now, pushes)
        return next_run(None, [], [], head, now, push_in_flight(pushes), owing)[0]

    def judged_at(hours: int, title: str = "CI change") -> dict[str, list[dict]]:
        return {"ci.yml": [made(1, "2026-12-08T01:00:00Z", f"{title} @ {landing(hours)['head_sha']}")]}

    check("landings each hour do not start a change run's wait again: it goes past AGING_H",
          in_a_day_of_landings({}) is ci_change and in_a_day_of_landings(judged_at(AGING_H + 1)) is ci_change)
    check("it waits since the oldest landing its workflow has not judged, not since one before that",
          in_a_day_of_landings(judged_at(AGING_H)) is None and in_a_day_of_landings(judged_at(2)) is None)
    check("a candidate's night of a landing judged it, and its push jobs did not",
          in_a_day_of_landings(judged_at(2, "CI night")) is None
          and in_a_day_of_landings(judged_at(2, "CI")) is ci_change)
    check("a head with no push run yet has waited since it landed",
          change_since(lambda _: False, [], landed) == landed
          and change_since(lambda _: True, [landing(3)], landed) == landed)
    # Red if the landings are read past what moves the answer, or not as far as it.
    asked: list[int] = []

    def page(number: int) -> list[dict]:
        asked.append(number)
        return [{"created_at": (now - dt.timedelta(hours=5 * number)).strftime("%Y-%m-%dT%H:%M:%SZ")}] * PUSH_READ

    check("the push runs are read by pages until one is AGING_H old",
          len(landings(page, now)) == 3 * PUSH_READ and asked == [1, 2, 3], asked)
    check("a page that is not full is the last", landings(lambda _: [landing(1)], now) == [landing(1)])
    flying = busy({"ci.yml": [made(2, "2026-12-08T08:30:00Z", candidate_title(ci_change, old), status="in_progress")]})
    check("a change run in flight holds the queue", flying is not None)
    got, _, _ = next_run(flying, [], [], head, now, None, due_nightly)
    check("nothing goes while a change run is in flight", got is None)
    check("a change run can be asked for (the culprit search's)", "CI change" in [n.title for n in ASKABLE])


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check(Path(__file__).resolve().parents[2])
    repo, apply, sha, judge, runs, ended = None, False, None, None, None, None
    it = iter(argv)
    for key in it:
        if key == "--repo":
            repo = next(it, None)
        elif key == "--apply":
            apply = True
        elif key == "--sha":
            sha = next(it, None)
        elif key == "--runs":
            runs = next(it, None)
        elif key == "--verdict":
            judge = next(it, None)
        elif key == "--ended":
            ended = next(it, None)
        else:
            print(__doc__, file=sys.stderr)
            return 2
    commit = sha if sha is not None else judge
    if not repo or (sha is not None and judge is not None) or (judge is not None and apply) \
            or (runs is not None and sha is None) \
            or (ended is not None and (apply or commit is not None or not ended.isdigit())):
        print(__doc__, file=sys.stderr)
        return 2
    if ended is not None:
        return cmd_ended(repo, ended)
    if commit is not None and not SHA.match(commit):
        print(f"night-dispatch: {commit!r} is not a whole commit id (40 lowercase hex digits)", file=sys.stderr)
        return 2
    if sha is not None:
        titles = [night.title for night in CANDIDATE] if runs is None else \
            [title.strip() for title in runs.split(",") if title.strip()]
        return ask(repo, sha, titles, apply)
    if judge is not None:
        return verdict(repo, judge)
    return dispatch(repo, apply)


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
