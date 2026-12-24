#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- every form of main compiles: the postsubmit tier's part of the forms.

    postsubmit_forms.py --start          take a turn apart from the caller, and end
    postsubmit_forms.py --ask            take a turn now, in this process
    postsubmit_forms.py --show           what the tier knows, a hole in it said as red
    postsubmit_forms.py --rows <file>    write the red forms as rows of that copy of deploy/red-lanes.json
    postsubmit_forms.py --selftest

## Why

Pre-push gate 1l compiles the first `leg_forms.LAND_FIRST` forms a landing reaches, and chooses them by what
the change touched. A form it cut, or one its rules do not know to ask for, is compiled here, after the landing
and in front of nothing. This is the one place that does it.

## A turn

One runs at a time in a clone and one more waits (`queue_forms.turn`); scripts/land.sh starts one after each
submission and scripts/postsubmit.sh takes one at each tip it judges, so none needs a machine of its own. It does
not start while the queue makes a candidate (`making`), whose derives and compiles hold a landing. It judges main's
newest tip:

1. The landings since the last one read are read, each alone, for every form its change asks for
   (`leg_forms.forms`): those forms are OWED, with the landing that asked first.
2. The forms are taken in this order: the red ones, the owed ones (each landing's first `leg_forms.LAND_FIRST`
   before the rest of any), then the one that has gone longest without an
   answer, one of which goes after each `OLDEST_AFTER` owed ones. `TURN_FORMS` of them are compiled.
3. A form that compiled over the same command and the same inputs (`leg_forms.read_key`, the derivation its bx unit
   is given) is answered by that verdict and compiled no more. One whose run read past those inputs answers no
   other tree (`leg_forms.judged_key`). The verdicts are this tier's receipts, beside its
   others in the clone's store; bx's own cache is not asked and not changed.

Main moves faster than its forms compile, so a tip is given an answer of some forms and never of all: what is said
is how old the oldest answer is and how many forms have none.

## A red form

It is charged to the landing it starts failing at: the landings between the last commit it compiled at, or the
parent of the landing that owed it, and the tip are halved (`queue_forms.starts_failing`). One that fails at the first
of them already is older than what the tier knows, and is said to be. A failure in which the compiler named no
error is the machine's and is no verdict. It stays red until it compiles, or no leg names it.

## A hole is red

A layer that ends without an answer and says nothing is what this one replaces. So `--show`, which land.sh prints at
the end of a submission and in `--status`, says RED where the last turn got no answer at all, with why, and where a
landing of main has gone `GRACE_SECS` with no turn at it or after it.

Exit codes: 0 answered, started, shown, or (--rows) nothing to write; 2 usage, or git or the file could not be
read; 10 (--rows) written.
"""

from __future__ import annotations

import argparse
import contextlib
import datetime as dt
import io
import itertools
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path
from typing import Callable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import gate_ledger as ledger  # noqa: E402
import land_preflight as preflight  # noqa: E402
import leg_forms  # noqa: E402
import queue_forms  # noqa: E402
import red_lanes  # noqa: E402
import row_table  # noqa: E402
from git_tree import FIXTURE_COMMIT_ENV, Fixture, GitError, GitTree, git  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
EXIT_OK, EXIT_USAGE, EXIT_WRITTEN = 0, 2, 10
#: The tier's directory in the clone's receipt store, and its files there.
HOME = ("postsubmit", "forms")
KNOWN, LOG = "known.json", "log"
MAIN_REF = "refs/wz/postsubmit-forms/main"
#: How many forms a turn compiles.
TURN_FORMS = 10
#: After how many forms a landing asked for one goes that has waited longest: landings may ask for forms
#: faster than turns compile them, and a form none of them asks for would then never be compiled.
OLDEST_AFTER = 4
#: How many landings a turn reads, and the seconds it gives to choosing: what is left is the next turn's.
TURN_LANDINGS, CHOOSE_SECS = 20, 300.0
#: What the queue does with a candidate while no turn starts, and how often and how long a turn waits for its end.
HOLDS = frozenset({"making"})
HOLD_PAUSE, HOLD_SECS = 30.0, 1800.0
#: How long a landing of main may be without a turn at it or after it.
GRACE_SECS = 3600
#: How many tips' results are kept, and how far back on main's first parents they are looked for.
TIPS_KEPT = 200
#: What separates a row's command from the compiler's error in its note.
NOTE = " -- does not compile on main: "


def home(root: Path) -> Path:
    return ledger.store_root(root).joinpath(*HOME)


def fresh() -> dict:
    """What a tier that judged nothing knows: of each form its last pass (`passed`), who asked for it and was not
    answered (`owed`) and where it fails (`red`); of each tip what a turn at it got; the last landing read; the
    forms of the last tip."""
    return {"v": 1, "passed": {}, "owed": {}, "red": {}, "tips": {}, "read": "", "last": "", "forms": []}


def read(at: Path) -> dict:
    try:
        doc = json.loads((at / KNOWN).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return fresh()
    sound = isinstance(doc, dict) and doc.get("v") == 1 and all(type(doc.get(k)) is type(v) for k, v in fresh().items())
    return doc if sound else fresh()


def keep(at: Path, doc: dict) -> None:
    made = at / f"{KNOWN}.{os.getpid()}.tmp"
    made.write_text(json.dumps(doc, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    os.replace(made, at / KNOWN)


# -- a turn -----------------------------------------------------------------------------------------


class Chosen(NamedTuple):
    #: the forms to compile, each with its key
    run: list[tuple[leg_forms.Form, str]]
    #: how many were answered by a verdict of the same key
    kept: int


def order(doc: dict, every: dict[str, leg_forms.Form]) -> list[str]:
    """The forms in the order a turn takes them: the red ones, then the owed ones, what a landing ranks among its first
    `leg_forms.LAND_FIRST` before what any ranks past them, with one of the others after each `OLDEST_AFTER` of them,
    then the rest of the others, the longest unanswered first."""
    def since(unit: str) -> tuple[float, str]:
        return doc["passed"].get(unit, {}).get("at", 0), unit

    out = sorted(u for u in doc["red"] if u in every)
    others = iter(sorted((u for u in every if u not in doc["red"] and u not in doc["owed"]), key=since))
    owed = sorted((u for u in doc["owed"] if u in every and u not in doc["red"]),
                  key=lambda u: doc["owed"][u]["rank"] > leg_forms.LAND_FIRST)
    for n, unit in enumerate(owed, 1):
        out.append(unit)
        if n % OLDEST_AFTER == 0:
            out += itertools.islice(others, 1)
    return out + list(others)


def choose(doc: dict, every: dict[str, leg_forms.Form], tip: str, now: float, key_of: Callable[[leg_forms.Form], str],
           first: int, clock: Callable[[], float]) -> Chosen:
    """Walk `order` until `first` forms are to compile, answering each a kept verdict of its key answers."""
    until = clock() + CHOOSE_SECS
    run: list[tuple[leg_forms.Form, str]] = []
    kept = 0
    for unit in order(doc, every):
        if len(run) == first or clock() > until:
            break
        key = key_of(every[unit])
        passed = doc["passed"].get(unit)
        if doc["red"].get(unit, {}).get("key") == key:
            kept += 1
        elif unit not in doc["red"] and passed is not None and passed["key"] == key:
            passed.update(commit=tip, at=now)
            kept += 1
        else:
            run.append((every[unit], key))
            continue
        doc["owed"].pop(unit, None)
    return Chosen(run, kept)


def owe(root: Path, doc: dict, tip: str, report_of: Callable[[str], leg_forms.Report]) -> list[str]:
    """The landings since the last one read, oldest first, each asked for all its forms; what could not be read is
    said and left to the longest-unanswered order, which holds every form. A tier that read none starts at the tip."""
    said: list[str] = []
    last = doc["read"]
    if not last or not ledger.is_ancestor(root, last, tip):
        doc["read"] = tip
        return said
    for landing in _first_parents(root, last, tip)[:TURN_LANDINGS]:
        try:
            for rank, form, _ in report_of(landing).part():
                row = doc["owed"].setdefault(form.unit_id(), {"by": landing, "rank": rank})
                row["rank"] = min(row["rank"], rank)
        except (GitError, leg_forms.Unread, ValueError) as err:
            said.append(f"the forms the landing {landing[:12]} asks for could not be read: {err}")
        doc["read"] = landing
    return said


def _first_parents(root: Path, after: str, tip: str) -> list[str]:
    """Main's tips after `after`, oldest first."""
    return git(root, "rev-list", "--first-parent", "--reverse", f"{after}..{tip}").decode().split()


def landed_item(root: Path, landing: str) -> tuple[str, str]:
    """A landing's item and who owns a red it left: (its Change-Id or "", the owner's words). The
    queue lands an item as a merge whose second parent is the item's commit; a landing that is no
    merge is its own item. The branches of this clone that hold the item are named when there are."""
    parents = git(root, "rev-list", "--parents", "-n", "1", landing).decode().split()
    item = parents[2] if len(parents) > 2 else landing
    message = git(root, "log", "-1", "--format=%B", item).decode("utf-8", "replace")
    subject = message.strip().splitlines()[0] if message.strip() else ""
    change = next((m.group(1) for m in re.finditer(r"^Change-Id: (I[0-9a-f]{40})\s*$", message, re.M)), "")
    branches = git(root, "branch", "--format=%(refname:short)", "--contains", item).decode().split()[:3]
    return change, f"the item {item[:12]} ({subject})" + (f", branch {', '.join(branches)}" if branches else "")


def blame(root: Path, doc: dict, tip: str, broke: list[tuple[leg_forms.Form, str, str]], run) -> None:
    """Write each form that broke at the tip as red, with the landing it starts failing at (the module's words)."""
    known: dict[str, list[leg_forms.Form]] = {}
    for form, _, _ in broke:
        unit = form.unit_id()
        low = doc["passed"].get(unit, {}).get("commit", "")
        if not low and unit in doc["owed"]:
            low = git(root, "rev-parse", f"{doc['owed'][unit]['by']}^1").decode().strip()
        if low and low != tip and ledger.is_ancestor(root, low, tip):
            known.setdefault(low, []).append(form)
    where: dict[str, tuple[str, str]] = {}
    for low, forms in known.items():
        tips = [low, *_first_parents(root, low, tip)]
        for unit, (good, bad) in queue_forms.starts_failing(root, tips, forms, run).items():
            where[unit] = (tips[good] if good >= 0 else "", tips[bad])
    for form, key, error in broke:
        unit = form.unit_id()
        good, bad = where.get(unit, ("", tip))
        # Only two neighbours name a landing: with a tip between them that was not measured it is one of several.
        named = bool(good) and git(root, "rev-parse", f"{bad}^1").decode().strip() == good
        change, owner = landed_item(root, bad) if named else ("", "")
        doc["red"][unit] = {"command": form.command(), "error": error, "key": key, "tip": bad, "good": good,
                            "named": named, "change": change, "owner": owner}
        doc["passed"].pop(unit, None)
        doc["owed"].pop(unit, None)


def judge(root: Path, tip: str, doc: dict, now: float, clock: Callable[[], float] = time.monotonic,
          run=leg_forms.bx_run, first: int = TURN_FORMS, report_of: Callable[[str], leg_forms.Report] | None = None,
          save: Callable[[dict], None] = lambda _doc: None) -> dict:
    """One turn at the commit `tip` over what the tier knows, `doc`, which it moves on and returns."""
    def asked_by(landing: str) -> leg_forms.Report:
        tree, base, changed = leg_forms.of_range(root, f"{landing}^1..{landing}")
        return leg_forms.forms(tree, base, changed, tree.text(row_table.LEGS_TABLE) or "")

    said = owe(root, doc, tip, report_of or asked_by)
    tree = GitTree(root, tip)
    every = {f.unit_id(): f for f in leg_forms.every_form(tree)}
    doc["forms"] = sorted(every)
    for part in ("passed", "owed", "red"):
        doc[part] = {unit: row for unit, row in doc[part].items() if unit in every}
    chosen = choose(doc, every, tip, now, lambda form: leg_forms.read_key(form, tree), first, clock)
    save(doc)
    got = {"at": int(now), "kept": chosen.kept, "passed": 0, "failed": 0, "unmeasured": 0, "why": ""}
    if chosen.run:
        ran = run(root, tip, [leg_forms.unit(form, tree) for form, _ in chosen.run])
        errors = {f.unit_id(): error for _, f, error in leg_forms.failed([(0, f, 0) for f, _ in chosen.run], ran)}
        broke = []
        for form, key in chosen.run:
            unit = form.unit_id()
            key = leg_forms.judged_key(form, key, ran.results.get(unit, {}), tree)
            if ran.results.get(unit, {}).get("exit") == 0:
                doc["passed"][unit] = {"key": key, "commit": tip, "at": now}
                doc["red"].pop(unit, None)
                doc["owed"].pop(unit, None)
                got["passed"] += 1
            elif errors.get(unit):
                got["failed"] += 1
                # One red already keeps the landing it was charged to.
                if unit in doc["red"]:
                    doc["red"][unit].update(key=key, error=errors[unit])
                else:
                    broke.append((form, key, errors[unit]))
            else:
                got["unmeasured"] += 1
        blame(root, doc, tip, broke, run)
        if got["unmeasured"]:
            got["why"] = f"{got['unmeasured']} of {len(chosen.run)} form(s) were not measured, and the set ended {ran.status}"
    elif not chosen.kept:
        got["why"] = "no form was chosen" if every else "the tip has no form"
    ended(doc, tip, got)
    for line in said:
        print(f"postsubmit-forms: {line}")
    return doc


def ended(doc: dict, tip: str, got: dict) -> None:
    """Keep what a turn at a tip got, on top of what earlier turns at it did."""
    before = doc["tips"].get(tip)
    if before:
        got.update({k: got[k] + before[k] for k in ("kept", "passed", "failed")})
    doc["tips"][tip] = got
    doc["last"] = tip
    newest = sorted(doc["tips"], key=lambda t: doc["tips"][t]["at"])[-TIPS_KEPT:]
    doc["tips"] = {t: doc["tips"][t] for t in newest}


def held(queue: dict) -> bool:
    """Whether the queue, as `bx --land-queue --json` says it, does what a turn waits for."""
    plan = queue.get("plan")
    candidates = plan.get("candidates") if isinstance(plan, dict) else None
    return any(isinstance(c, dict) and c.get("stage") in HOLDS for c in candidates or [])


def wait_clear(ask_queue: Callable[[], dict], pause: Callable[[float], None], clock: Callable[[], float]) -> str:
    """Wait until the queue makes no candidate; why a turn may not start, or nothing."""
    until = clock() + HOLD_SECS
    while True:
        try:
            if not held(ask_queue()):
                return ""
        except (OSError, ValueError, subprocess.CalledProcessError) as err:
            return f"the landing queue could not be read: {err}"
        if clock() >= until:
            return f"the queue made a candidate the whole {HOLD_SECS:.0f} s the turn waited"
        pause(HOLD_PAUSE)


def ask(root: Path) -> int:
    at = home(root)
    at.mkdir(parents=True, exist_ok=True)
    os.environ.setdefault("BX_PRIORITY", queue_forms.BAND)
    with queue_forms.turn(at) as mine:
        if not mine:
            print("postsubmit-forms: one turn runs and one waits for it, which reads main then")
            return EXIT_OK
        bx = preflight.find_bx()

        def queue() -> dict:
            if bx is None:
                raise OSError("no bx on PATH or at ~/.local/bin/bx")
            doc = json.loads(subprocess.run([bx, "--land-queue", "--json"], cwd=root, stdout=subprocess.PIPE,
                                            check=True).stdout)
            if not isinstance(doc, dict):
                raise ValueError("it is no object")
            return doc

        why = wait_clear(queue, time.sleep, time.monotonic)
        doc = read(at)
        try:
            git(root, "fetch", "-q", "--refmap=", "--no-tags", "--no-write-fetch-head", preflight.REMOTE,
                f"+refs/heads/{preflight.TARGET}:{MAIN_REF}")
            tip = git(root, "rev-parse", MAIN_REF).decode().strip()
        except GitError as err:
            print(f"postsubmit-forms: main could not be fetched: {err}", file=sys.stderr)
            return EXIT_USAGE
        if not why:
            try:
                keep(at, judge(root, tip, doc, time.time(), save=lambda d: keep(at, d)))
                return EXIT_OK
            except (GitError, leg_forms.Unread, ValueError, subprocess.CalledProcessError) as err:
                why = f"the forms could not be read or judged: {err}"
                doc = read(at)
        # A turn that ended with nothing is kept as one: the hole is what `--show` says.
        ended(doc, tip, {"at": int(time.time()), "kept": 0, "passed": 0, "failed": 0, "unmeasured": 0, "why": why})
        keep(at, doc)
        print(f"postsubmit-forms: no form was answered at {tip[:12]}: {why}", file=sys.stderr)
    return EXIT_USAGE


def start(root: Path) -> int:
    at = home(root)
    at.mkdir(parents=True, exist_ok=True)
    with open(at / LOG, "a", encoding="utf-8") as said:
        subprocess.Popen([sys.executable, "-I", "-B", str(Path(__file__).resolve()), "--ask"], cwd=root,
                         stdin=subprocess.DEVNULL, stdout=said, stderr=said, start_new_session=True)
    print(f"postsubmit-forms: main's forms are compiled apart from this call; the log is {at / LOG}")
    return EXIT_OK


# -- what is said -----------------------------------------------------------------------------------


def answers(got: dict | None) -> int:
    return 0 if got is None else got["kept"] + got["passed"] + got["failed"]


def _span(secs: float) -> str:
    return f"{secs / 3600:.1f} h" if secs >= 3600 else f"{max(secs, 0) / 60:.0f} min"


def holes(doc: dict, chain: list[tuple[str, int]], now: float) -> list[str]:
    """What the tier left unanswered: `chain` is main's first parents and when each landed, newest first."""
    if not doc["last"]:
        return ["no turn has ended in this clone, so no form of main has an answer here"]
    out = []
    last = doc["tips"][doc["last"]]
    if not answers(last):
        out.append(f"the last turn, at {doc['last'][:12]} {_span(now - last['at'])} ago, got no answer: {last['why']}")
    waiting = []
    for tip, landed in chain:
        if answers(doc["tips"].get(tip)):
            break
        waiting.append((tip, landed))
    if waiting and now - waiting[-1][1] > GRACE_SECS:
        tip, landed = waiting[-1]
        out.append(f"{len(waiting)} landing(s) of main have no turn at them or after them, the oldest {tip[:12]}, "
                   f"{_span(now - landed)} ago")
    return out


def show(doc: dict, chain: list[tuple[str, int]], now: float) -> list[str]:
    out = [f"RED: {line}" for line in holes(doc, chain, now)]
    if doc["last"]:
        # A red form was answered; what neither passed nor failed has none.
        none = len(doc["forms"]) - len(doc["passed"]) - len(doc["red"])
        oldest = min((row["at"] for row in doc["passed"].values()), default=now)
        got = doc["tips"][doc["last"]]
        out.append(f"{len(doc['forms'])} form(s): {len(doc['passed'])} compiled, the oldest answer {_span(now - oldest)} old, "
                   f"{len(doc['red'])} red, {none} never answered; {len(doc['owed'])} asked for by a landing and waiting; "
                   f"at {doc['last'][:12]} {got['passed'] + got['failed']} compiled, {got['kept']} kept"
                   + (f"; {got['why']}" if got["why"] else ""))
    for unit, row in sorted(doc["red"].items()):
        since = f"since {row['tip'][:12]}, {row['owner']}" if row["named"] else \
            f"since a landing after {row['good'][:12]}, up to {row['tip'][:12]}" if row["good"] else \
            f"already at {row['tip'][:12]}, the first commit it was compiled at"
        out += [f"red {unit} {since}", f"    command: {row['command']}", f"    first error: {row['error']}"]
    return out


def chain_of(root: Path) -> list[tuple[str, int]]:
    said = git(root, "log", "--first-parent", f"-{TIPS_KEPT}", "--format=%H %ct", f"{preflight.REMOTE}/{preflight.TARGET}")
    return [(tip, int(at)) for tip, at in (line.split() for line in said.decode().splitlines())]


def rows_text(text: str | None, doc: dict, today: dt.date) -> tuple[str, list[str], list[str]]:
    """The text of deploy/red-lanes.json with a row for each red form that has none and without the row of each
    form that compiled since or that no leg names any more, with the units opened and closed. A row's owner, once
    written, is left as it is."""
    rows, problems = red_lanes.load(text)
    if problems:
        raise ValueError("; ".join(problems))
    out = text or red_lanes._text([])
    opened, closed = [], []
    for row in rows:
        unit = str(row.get("lane"))
        gone = bool(doc["forms"]) and unit not in doc["forms"]
        if row.get("source") == "land" and (unit in doc["passed"] or gone):
            out = red_lanes.opened(out, unit)
            closed.append(unit)
    for unit, red in sorted(doc["red"].items()):
        if red_lanes.row_of(rows, unit) is None:
            row = {"lane": unit, "digest": red["key"], "tip": red["tip"], "culprit": red["change"] or None,
                   "since": today.isoformat(), "note": f"{red['command']}{NOTE}{red['error']}", "source": "land"}
            out = red_lanes.closed(out, {**row, "owner": red["owner"]} if red["owner"] else row)
            opened.append(unit)
    return out, opened, closed


def rows(root: Path, path: Path) -> int:
    try:
        text, opened, closed = rows_text(path.read_text(encoding="utf-8") if path.is_file() else None, read(home(root)),
                                         ledger.today_utc())
    except ValueError as err:
        print(f"postsubmit-forms: {path}: {err}", file=sys.stderr)
        return EXIT_USAGE
    if not opened and not closed:
        return EXIT_OK
    path.write_text(text, encoding="utf-8")
    print(f"postsubmit-forms: rows opened: {', '.join(opened) or 'none'}; closed: {', '.join(closed) or 'none'}")
    return EXIT_WRITTEN


# -- the selftest -----------------------------------------------------------------------------------


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: object, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"postsubmit_forms selftest: {name} FAILED {detail}")
        cases += 1

    asked: list[tuple[str, list[str]]] = []
    silent: set[str] = set()
    wordless: set[str] = set()
    noted: set[str] = set()

    def fleet(root: Path, commit: str, units: list[dict]) -> leg_forms.Ran:
        """Compiles nothing: says of each unit what a compiler would of its package (`queue_forms._broken`)."""
        tree = GitTree(root, commit)
        names = {u["name"]: u["argv"][u["argv"].index("-p") + 1] for u in units}
        asked.append((commit, sorted(names)))
        if commit in silent:
            return leg_forms.Ran(2, {}, {})
        why = {n: queue_forms._broken(tree, p) for n, p in names.items()}
        rows = {n: {"name": n, "exit": 1 if w or commit in wordless else 0, "note": "it read x" if n in noted else ""}
                for n, w in why.items()}
        return leg_forms.Ran(1 if any(r["exit"] for r in rows.values()) else 0, rows,
                             {f"host-{n.replace(':', '_')}.log": f"FAIL\n{w}\n" for n, w in why.items() if w})

    plain, extra, app = (leg_forms.Form("w", "", package, tokens).unit_id()
                         for package, tokens in (("engine", ()), ("engine", ("extra",)), ("app", ())))
    lib = queue_forms.TREE["w/engine/src/lib.rs"]
    use = queue_forms.TREE["w/app/src/lib.rs"].replace("rows", "table")
    with Fixture() as fx, contextlib.redirect_stdout(io.StringIO()) as said:
        root = fx.root
        now = [1000.0]

        def forms_at(tip: str) -> dict[str, leg_forms.Form]:
            return {f.unit_id(): f for f in leg_forms.every_form(GitTree(root, tip))}

        def turn_at(tip: str, doc: dict, first: int = TURN_FORMS, asks: dict[str, list[str]] | None = None) -> dict:
            asked.clear()
            now[0] += 100

            def report_of(landing: str) -> leg_forms.Report:
                if landing not in asks:
                    raise ValueError("a landing with no words")
                named = [f for u, f in forms_at(tip).items() if u in asks[landing]]
                return leg_forms.Report([(f, 1) for f in named], {}, set(), [], {}, [], 0)

            # What is kept is what the next turn reads: a turn goes through the file's own text.
            return json.loads(json.dumps(judge(root, tip, json.loads(json.dumps(doc)), now[0], lambda: 0.0, fleet, first,
                                               report_of if asks is not None else None)))

        first = fx.commit({**queue_forms.TREE, "w/app/src/lib.rs": use, "scripts/run-ci.sh": "",
                           ".github/workflows/ci.yml": "jobs: {}\n", "scripts/lib/shape_runner.py": "",
                           "rust-toolchain.toml": ""})
        expect("every form of the tree is one of the tier's", set(forms_at(first)) == {plain, extra, app}, forms_at(first))
        doc = turn_at(first, fresh(), first=2)
        one = asked[0][1]
        expect("a turn compiles no more than it is given, and a tip is answered by them",
               len(one) == 2 and len(asked) == 1 and answers(doc["tips"][first]) == 2 and doc["read"] == first, (asked, doc))
        doc = turn_at(first, doc, first=1)
        expect("the form nobody answered is the next one", asked == [(first, sorted({plain, extra, app} - set(one)))], asked)
        doc = turn_at(first, doc)
        # Red if the same command over the same inputs is compiled twice.
        expect("a tip that did not move is answered by what is kept", asked == [] and doc["tips"][first]["kept"] == 3, (asked, doc))
        note = fx.commit({"docs/x.md": "words\n"})
        doc = turn_at(note, doc)
        expect("a landing no form reads moves no form, and the tip is answered",
               asked == [] and answers(doc["tips"][note]) == 3 and doc["passed"][app]["commit"] == note, (asked, doc))
        noted.add(extra)
        wide = turn_at(note, turn_at(note, fresh()))
        # Red if a verdict taken over the whole tree answers for the files the form was declared to read.
        expect("a form whose run read past its inputs is compiled again", asked == [(note, [extra])], (asked, wide))
        noted.clear()
        old = {**doc, "passed": {**doc["passed"], extra: {**doc["passed"][extra], "at": 1}}}
        turn_at(fx.commit({"w/engine/src/lib.rs": "//! one\n" + lib}), old, first=1, asks={})
        expect("the longest unanswered goes first", [names for _, names in asked] == [[extra]], asked)
        expect("a landing whose forms could not be read is said", "could not be read: a landing with no words" in said.getvalue())

        # Three landings, of which the second takes away what the application calls.
        quiet = fx.commit({"w/engine/src/lib.rs": "//! two\n" + lib})
        fx.commit({"w/engine/src/lib.rs": lib.replace("    pub fn table(&self) {}\n", "")})
        git(root, "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "-q", "--amend", "-m",
            f"fix: Take the table\n\nChange-Id: I{'c' * 40}", env=FIXTURE_COMMIT_ENV)
        breaks = git(root, "rev-parse", "HEAD").decode().strip()
        later = fx.commit({"w/engine/README.md": "words\n"})
        red = turn_at(later, doc)
        got = red["red"].get(app, {})
        expect("a red form is charged to the landing it starts failing at, with its item",
               set(red["red"]) == {app} and got["named"] and got["tip"] == breaks and got["good"] == quiet
               and got["change"] == "I" + "c" * 40 and "fix: Take the table" in got["owner"] and "table" in got["error"],
               (red["red"], asked))
        expect("and is no longer one that compiles", app not in red["passed"] and plain in red["passed"], red)
        shown = show(red, [(later, 0)], 1.0)
        expect("what is shown names the landing, the command and the compiler's words",
               any(f"red {app} since {breaks[:12]}" in x for x in shown) and any("cargo clippy" in x for x in shown)
               and any("first error: error" in x for x in shown) and not any(x.startswith("RED") for x in shown), shown)
        still = turn_at(later, red)
        expect("a red over the same inputs is answered, stays, and is not compiled again",
               asked == [] and still["red"] == red["red"] and still["tips"][later]["kept"] == 3, (asked, still))
        # Another file of its inputs moves and it still fails: it keeps the landing it was charged to.
        moved = turn_at(fx.commit({"w/app/src/lib.rs": "//! more\n" + use}), red)
        expect("a red that fails again keeps its landing", len(asked) == 1 and moved["red"][app]["tip"] == breaks
               and moved["red"][app]["key"] != got["key"], (asked, moved["red"]))
        back = turn_at(fx.commit({"w/engine/src/lib.rs": lib}), moved)
        expect("a red form that compiles is red no more", back["red"] == {} and app in back["passed"], back)

        # A form failing at the first commit it is compiled at: nobody landed it as far as the tier knows.
        broken = fx.commit({"w/engine/src/lib.rs": lib.replace("table", "sheet")})
        unknown = turn_at(broken, fresh())["red"][app]
        expect("a form red where it is first compiled is charged to nobody", not unknown["named"] and unknown["owner"] == ""
               and unknown["tip"] == broken, unknown)
        # The same with a landing that asked for it: it is compiled at that landing's parent.
        parent = git(root, "rev-parse", f"{broken}^1").decode().strip()
        owed = turn_at(broken, {**fresh(), "read": parent}, first=1, asks={broken: [app]})
        expect("a form a landing asks for goes first, and is compiled at its parent when it fails",
               owed["red"][app]["named"] and owed["red"][app]["tip"] == broken and asked[0] == (broken, [app])
               and owed["owed"] == {} and owed["read"] == broken, (owed, asked))
        some = {**fresh(), "red": {app: {}}, "owed": {extra: {"by": "x", "rank": 1}}, "passed": {plain: {"at": 5}}}
        every = forms_at(broken)
        expect("the red come first, then the owed, then the rest", order(some, every) == [app, extra, plain], order(some, every))
        many = {f"u{n}": None for n in range(12)}
        waiting = {**fresh(), "owed": {f"u{n}": {"by": "x", "rank": 1} for n in range(9)}, "passed": {f"u{n}": {"at": 20 - n} for n in range(9, 12)}}
        # Red if forms no landing asks for wait until none is asked for.
        expect("one that waited longest goes after each few a landing asked for",
               order(waiting, many) == ["u0", "u1", "u2", "u3", "u11", "u4", "u5", "u6", "u7", "u10", "u8", "u9"],
               order(waiting, many))
        ranked = {**fresh(), "owed": {"u0": {"by": "x", "rank": leg_forms.LAND_FIRST + 1}, "u1": {"by": "y", "rank": 1}}}
        # Red if the many forms one landing asks for last go before the first of the next.
        expect("what a landing ranks first goes before what another ranks past the cut",
               order(ranked, {"u0": None, "u1": None}) == ["u1", "u0"], order(ranked, {"u0": None, "u1": None}))
        ticks = iter([0.0, 0.0, CHOOSE_SECS + 1])
        got_one = choose(fresh(), every, broken, 1.0, lambda f: f.package, 9, lambda: next(ticks))
        expect("choosing ends by the clock", len(got_one.run) == 1, got_one)
        gone = turn_at(fx.commit({row_table.LEGS_TABLE: row_table.legs_text([])}),
                       {**doc, "red": {extra: got}, "owed": {extra: {"by": broken, "rank": 1}}, "read": broken}, asks={})
        expect("a form no leg names any more is neither red nor owed",
               extra not in {**gone["red"], **gone["owed"], **gone["passed"]} and gone["forms"] == sorted([plain, app]), gone)

        # Red if a set that measured nothing, or a machine's failure, is an answer.
        start_at = git(root, "rev-parse", "HEAD").decode().strip()
        dead = fx.commit({"w/engine/src/lib.rs": "//! three\n" + lib})
        silent.add(dead)
        nothing = turn_at(dead, {**fresh(), "read": start_at}, asks={dead: [app]})
        expect("a turn no machine answered is no answer, and what a landing asked stays asked",
               answers(nothing["tips"][dead]) == 0 and nothing["owed"] == {app: {"by": dead, "rank": 1}} and nothing["red"] == {}
               and "the set ended 2" in nothing["tips"][dead]["why"], nothing)
        silent.clear()
        wordless.add(dead)
        machine = turn_at(dead, fresh())
        expect("a failure with no compiler's error is no red", machine["red"] == {} and answers(machine["tips"][dead]) == 0, machine)
        wordless.clear()

        # The hole.
        chain = [(dead, 5000), (broken, 4000), (later, 3000)]
        shown = show(nothing, chain, 5001.0)
        expect("a last turn with no answer is red, with why",
               any(x.startswith("RED: the last turn") and "were not measured" in x for x in shown), shown)
        expect("a tier that never ended a turn is red", show(fresh(), chain, 0.0)[0].startswith("RED: no turn has ended"))
        judged = {**fresh(), "last": broken, "tips": {broken: {"at": 4000, "kept": 1, "passed": 0, "failed": 0, "why": ""}}}
        late = 5000.0 + GRACE_SECS
        expect("a landing past its hour with no turn is red, and one within it is not",
               len(holes(judged, chain, late + 1)) == 1 and not holes(judged, chain, late)
               and "1 landing(s)" in holes(judged, chain, late + 1)[0], holes(judged, chain, late + 1))
        ended(judged, broken, {"at": 6000, "kept": 0, "passed": 0, "failed": 0, "unmeasured": 0, "why": "x"})
        expect("a turn that got nothing takes no answer of the tip away", answers(judged["tips"][broken]) == 1, judged)

        # The rows.
        day = dt.date(2026, 12, 24)
        text, opened, closed = rows_text(None, red, day)
        row = red_lanes.load(text)[0][0]
        expect("a red form is a row its item owns", opened == [app] and closed == [] and row["culprit"] == "I" + "c" * 40
               and row["owner"] == got["owner"] and row["tip"] == breaks and red_lanes.check(json.loads(text), set()) == [], text)
        expect("a row that stands is written once", rows_text(text, red, day)[1:] == ([], []))
        expect("a row whose form was not answered stays", rows_text(text, fresh(), day)[1:] == ([], []))
        cleared, _, went = rows_text(text, back, day)
        expect("a row goes when its form compiles", went == [app] and red_lanes.load(cleared)[0] == [], cleared)
        orphan = rows_text(None, {**fresh(), "red": {extra: got}}, day)[0]
        expect("a row goes when no leg names its form", rows_text(orphan, gone, day)[2] == [extra]
               and rows_text(orphan, fresh(), day)[2] == [], orphan)
        nobody, _, _ = rows_text(None, {**fresh(), "red": {app: unknown}}, day)
        expect("a red nobody is charged with has no owner in its row", "owner" not in red_lanes.load(nobody)[0][0]
               and red_lanes.check(json.loads(nobody), set()) == [], nobody)
        at = root / ".git" / "tier"
        at.mkdir()
        unknown_yet = read(at)
        (at / KNOWN).write_text('{"v": 1, "passed": []}', encoding="utf-8")
        expect("no file, and a file this did not write, read as nothing known", unknown_yet == read(at) == fresh())
        keep(at, red)
        expect("what is kept is read back", read(at) == red)

    # A turn and a candidate.
    def queue(*stages: str) -> dict:
        return {"plan": {"candidates": [{"stage": s} for s in stages]}}

    expect("a candidate in the making holds a turn, and one judged does not",
           held(queue("passed", "making")) and not held(queue("judging", "passed")) and not held({"plan": None}) and not held({}))
    seen = iter([queue("making"), queue("making"), queue("judging")])
    paused: list[float] = []
    expect("a turn waits until it is made", wait_clear(lambda: next(seen), paused.append, lambda: 0.0) == "" and len(paused) == 2)
    clock = iter(x * HOLD_SECS / 2 for x in range(9))
    expect("and not for ever, which it says",
           "the whole" in wait_clear(lambda: queue("making"), lambda _s: None, lambda: next(clock)))

    def unread() -> dict:
        raise ValueError("not JSON")

    expect("a queue that is not read starts no turn", "not JSON" in wait_clear(unread, paused.append, lambda: 0.0))
    print(f"postsubmit_forms selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    what = parser.add_mutually_exclusive_group(required=True)
    for flag in ("--start", "--ask", "--show", "--selftest"):
        what.add_argument(flag, action="store_true")
    what.add_argument("--rows", metavar="FILE", type=Path)
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.start:
        return start(ROOT)
    if args.ask:
        return ask(ROOT)
    if args.rows:
        return rows(ROOT, args.rows)
    try:
        chain = chain_of(ROOT)
    except GitError as err:
        print(f"postsubmit-forms: main could not be read: {err}", file=sys.stderr)
        return EXIT_USAGE
    for line in show(read(home(ROOT)), chain, time.time()):
        print(f"postsubmit-forms: {line}")
    return EXIT_OK


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
