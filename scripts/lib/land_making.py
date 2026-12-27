#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what the landing derives of an item, made apart from the call that asks for it.

    land_making.py --start <commit> (--key <key> | --judge <base> [--ledger-only]) --bx <path>
                   [--submit [--kept <file>] [--land-after <item>]...] [--secs <n>]
                                     start the making apart from the caller; with --submit, wait <n> seconds for its end
    land_making.py --make ...        the making, asked by --start
    land_making.py --wait <commit>   wait for the end of the making of a commit submitted so
    land_making.py --cancel <commit> what is being made of the commit is not submitted when it ends
    land_making.py --taken <commit> [--item <words>]
                                     the queue took the commit from a call that needed no making; <words> are its own for it
    land_making.py --show            the makings that run, and those of the last day whose commit was not submitted
    land_making.py --selftest

## Why

An item that changes what a generator of the landing reads (`land_preflight.GENERATORS`) is derived once before the
queue takes it, minutes of the fleet where nobody has made that result. The queue's integrator would make it in the
item's turn, while every item behind waits; the call that submits would make it while every submission behind waits, as it
did until 2026-12-26 (845.7 s of one submission's 902). Neither holds anyone here: the call hands the item to a process
of its own and ends, and that process submits the item once the result is kept. Nobody comes back to submit it again.

So with an item that changes the gates of tools/wz-verify themselves, or whose merge puts together two changes of them: the
binary that judges it is of sources nobody had before, and the call that submits held its caller for that build, up to the
600 seconds after which nothing was submitted.

## What is asked

`land_preflight.previewed`: the landing's own actions run on the commit put on main, each result kept for the
integrator by what the action read. 0 submits the item; 1 is what the queue would return it for, and 2
no answer, and neither submits. The item's gates were asked before this and are not asked again: a main that moved
since is the integrator's to judge, as it is for an item that waits in the queue.

With `--judge <base>` the item's gates were not all asked: `land_preflight.run_check` asks everything of the commit put on that
base, waiting for the binary, and derives it after. It is asked once: the base is the one the submission met, and
a main that moved while the binary was made begins nothing again. The program is main's (scripts/land.sh runs the door's copy
of this file, which the maker holds so that no sweep takes it).

A lane's `land_preflight.py --tip` starts the same with no `--submit`, so that the result is kept, or on its way, when the item is
submitted; with `--judge` that is the binary alone, by which the lane's next `--tip` is answered. A submission's is asked of bx in
the band of what a landing waits for (`asked_for`), a lane's in its caller's. Two of one key (`land_preflight.generator_key`) run one after the other, and the second takes what the first kept.

## What is kept

One file for each making in the clone's git directory: its state, the words it ended with, the item it became. The process
holds the lock beside it for as long as it lives, so one that was killed is told from one that runs. The file is on the disk
before --start answers, and one that has no end, its process killed or its machine turned off, is shown, with the call that
goes on with it, until the commit is submitted again, cancelled, or in main: no submission is lost without a word. What was
made before that is kept by what it was made of, and is not made again.

A cancel is a file beside it, read under a second lock that the maker holds from that read until the queue's answer is
kept. So a cancel that says so is before the submission, and one that comes later hears the item. The derive is not stopped:
a round written again leaves what the generators read as it was, and the next submission takes what this one keeps. Submitting the
commit again takes the cancel back.

Exit codes of --start and --wait: 0 submitted, the queue's words for the item on stdout (none: main holds the commit already);
1 the queue would return it; 3 not submitted for another reason, which is said; 4 (--start) not ended in the seconds given; 5 (--wait)
no making of that commit is known. --start without --submit: 0 started, 3 not. --cancel: 0 it is not submitted, 1 it was
already, 3 its maker was killed at the submission, so only the queue knows, 5 no making of that commit is known.
"""

from __future__ import annotations

import argparse
import contextlib
import io
import json
import os
import re
import shlex
import signal
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path
from typing import IO, Callable, Iterator

sys.path.insert(0, str(Path(__file__).resolve().parent))
import land_preflight as preflight  # noqa: E402
import tool_memory  # noqa: E402
from apart import loaded, started  # noqa: E402
from git_tree import Fixture, GitError, clean_env, git  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
EXIT_OK, EXIT_RETURNED, EXIT_NOT, EXIT_RUNS, EXIT_UNKNOWN = 0, 1, 3, 4, 5
MAKING, MADE, SUBMITTED, HELD, RETURNED, NOT = "making", "made", "submitted", "held", "returned", "not submitted"
#: Being given to the queue, and cancelled before that.
HANDED, CANCELLED = "handed", "cancelled"
#: The states of a making nobody ended: what of these does not run was killed.
OPEN = (MAKING, HANDED)
#: What the queue says of an item it took: its number (`-` before it has one) and its id.
ITEM = re.compile(r"^item \S+ (\S+)", re.MULTILINE)
#: How often a wait with an end looks.
LOOK_SECS = 0.2
KEEP_SECS, SHOWN_SECS = 3 * 86400, 86400
LINES_SHOWN = 20
#: The variable bx reads the band of a machine's queue from, and the band of what a landing waits for.
BAND_ENV, LANDING = "BX_PRIORITY", "land"
KILLED = "its making did not end: its process was killed, or the machine turned off"
UNSURE = "its maker was killed as it submitted the item; the queue (bx --land-queue) shows whether it has it:"


def home(root: Path) -> Path:
    return preflight.common_dir_of(root) / preflight.MAKING_HOME


@dataclass(frozen=True)
class What:
    """What is made of a commit: what the generators of `key` write of it, or the judgment of it on `judge`."""
    key: str = ""
    judge: str = ""
    ledger_only: bool = False

    def argv(self) -> list[str]:
        return ["--key", self.key] if self.key else ["--judge", self.judge, *(["--ledger-only"] if self.ledger_only else [])]


def again(root: Path, commit: str, what: What, after: list[str]) -> str:
    """The call that submits `commit` once more, from the folder it was submitted from."""
    more = [*(["--ledger-only"] if what.ledger_only else []), *(word for item in after for word in ("--land-after", item))]
    return f"cd {shlex.quote(str(root))} && {' '.join(['bash scripts/land.sh --commit', commit, *more])}"


def named(commit: str, submit: bool) -> str:
    """The name of a making: a lane's own of a commit is not the submission of it."""
    return commit if submit else f"tip-{commit}"


def read(at: Path, name: str) -> dict | None:
    try:
        row = json.loads((at / f"{name}.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return row if isinstance(row, dict) and "state" in row else None


def keep(at: Path, name: str, row: dict) -> None:
    """The row of `name`, on the disk when this returns: a machine that is turned off then has it or the one before it."""
    made = at / f"{name}.{os.getpid()}.tmp"
    with open(made, "w", encoding="utf-8") as out:
        out.write(json.dumps(row, indent=1, sort_keys=True) + "\n")
        out.flush()
        os.fsync(out.fileno())
    os.replace(made, at / f"{name}.json")
    held = os.open(at, os.O_RDONLY)
    try:
        os.fsync(held)
    finally:
        os.close(held)


def locked(held: IO[str], *, alone: bool, waits: bool) -> bool:
    """Whether the lock `held` was taken, by its maker alone or beside others that wait for one."""
    import fcntl  # noqa: PLC0415 -- not on Windows, where nothing submits

    try:
        fcntl.flock(held, (fcntl.LOCK_EX if alone else fcntl.LOCK_SH) | (0 if waits else fcntl.LOCK_NB))
    except BlockingIOError:
        return False
    return True


def runs(at: Path, name: str) -> bool:
    with open(at / f"{name}.lock", "a", encoding="utf-8") as held:
        return not locked(held, alone=False, waits=False)


def ended(at: Path, name: str, secs: float | None) -> bool:
    """Wait for the maker of `name` to end, for `secs` at most (None: until it does)."""
    with open(at / f"{name}.lock", "a", encoding="utf-8") as held:
        if secs is None:
            return locked(held, alone=False, waits=True)
        until = time.monotonic() + secs
        while not locked(held, alone=False, waits=False):
            if time.monotonic() >= until:
                return False
            time.sleep(LOOK_SECS)
        return True


@contextlib.contextmanager
def deciding(at: Path, commit: str) -> Iterator[Path]:
    """Alone with whether the commit is submitted; yields the file that says it was cancelled."""
    with open(at / f"{commit}.hand", "a", encoding="utf-8") as held:
        locked(held, alone=True, waits=True)
        yield at / f"{commit}.cancel"


def handed(root: Path, commit: str, bx: str, after: list[str], kept: Path | None) -> dict:
    """The commit given to the queue, and what that came to."""
    more = [word for item in after for word in ("--land-after", item)]
    done = subprocess.run([bx, "--land", commit, "--submit", *more], cwd=root, env=clean_env(), stdin=subprocess.DEVNULL,
                          capture_output=True, text=True, check=False)
    if done.returncode != 0:
        said = (done.stdout + done.stderr).splitlines()[-LINES_SHOWN:]
        return {"state": NOT, "said": [f"the queue did not take the item: bx --land ended {done.returncode}", *said]}
    if not done.stdout.strip():
        return {"state": HELD, "said": []}
    item = ITEM.search(done.stdout)
    if item is None:
        return {"state": NOT, "said": ["bx --land did not say the item it submitted; the queue shows it", done.stdout.strip()]}
    if kept is not None:
        _, seq, its_id = item.group(0).split()
        with open(kept, "a", encoding="utf-8") as lines:
            lines.write(f"{its_id} {seq} {commit}\n")
    return {"state": SUBMITTED, "said": [item.group(0)]}


def judged(root: Path, commit: str, base: str, bx: str, ledger_only: bool, within: float) -> tuple[str, str]:
    """What the queue would return `commit` for on `base`, and why there is no answer, where there is none: all the door asks
    (`land_preflight.run_check`), what has to be built for it made."""
    with io.StringIO() as words:
        with contextlib.redirect_stderr(words):
            rc = preflight.run_check(root, bx, ledger_only=ledger_only, head=commit, base=base, reader=preflight.find_bx("bx-fleet"),
                                     clock=time.monotonic, within=within)
        said = words.getvalue().rstrip()
    print(said, file=sys.stderr)
    if rc == preflight.EXIT_OK:
        return "", ""
    said = said or f"the preflight ended {rc} with no word"
    return (said, "") if rc == preflight.EXIT_FAIL else ("", said)


def hold_program() -> int:
    """Hold the tree this program was started from, as scripts/land.sh holds a door it reads: a sweep of the doors passes it by."""
    import fcntl  # noqa: PLC0415 -- not on Windows, where nothing submits

    held = os.open(ROOT, os.O_RDONLY)
    fcntl.flock(held, fcntl.LOCK_SH)
    return held


@contextlib.contextmanager
def asked_for(landing: bool) -> Iterator[None]:
    """What is made here meanwhile is asked of bx as what a landing waits for, where one does (`landing`): in the band every
    run has that names none, two items waited 48 minutes behind the runs of the lanes on 2026-12-27."""
    before = os.environ.get(BAND_ENV)
    if landing:
        os.environ[BAND_ENV] = LANDING
    try:
        yield
    finally:
        if before is None:
            os.environ.pop(BAND_ENV, None)
        else:
            os.environ[BAND_ENV] = before


def make(root: Path, commit: str, what: What, bx: str, submit: bool, after: list[str], kept: Path | None,
         within: float = preflight.GENERATES_SECS) -> int:
    at, name = home(root), named(commit, submit)
    at.mkdir(exist_ok=True)
    with open(at / f"{name}.lock", "a", encoding="utf-8") as held:
        if not locked(held, alone=True, waits=False):
            print(f"land-making: {commit[:12]} is being made already")
            loaded()
            return EXIT_OK
        row = {"v": 1, "commit": commit, "state": MAKING, "at": time.time(), "said": [], "pid": os.getpid(),
               "again": again(root, commit, what, after)}
        keep(at, name, row)
        # Once the lock is held and not before: who waits for the end reads it as the maker's life.
        loaded()
        with asked_for(landing=submit):
            if what.key:
                returned, unasked = preflight.previewed(root, commit, what.key, bx, within)
            elif submit:
                returned, unasked = judged(root, commit, what.judge, bx, what.ledger_only, within)
            else:
                returned, unasked = "", preflight.binary_made(root, commit, what.judge, within)
        if returned:
            row |= {"state": RETURNED, "said": returned.splitlines()}
        elif unasked:
            row |= {"state": NOT, "said": unasked.splitlines()}
        elif not submit:
            row |= {"state": MADE}
        else:
            with deciding(at, commit) as cancel:
                if cancel.exists():
                    row |= {"state": CANCELLED}
                else:
                    keep(at, name, {**row, "state": HANDED})
                    row |= handed(root, commit, bx, after, kept)
                keep(at, name, {**row, "ended": time.time()})
        keep(at, name, {**row, "ended": time.time()})
    print(f"land-making: {commit[:12]}: {row['state']}")
    if row["state"] == SUBMITTED:
        # The tree's the item was submitted from, as scripts/land.sh asks it: the one here may be the preflight's own copy.
        subprocess.run([sys.executable, "-I", "-B", "scripts/lib/queue_forms.py", "--start"], cwd=root, stdin=subprocess.DEVNULL,
                       check=False)
    return EXIT_OK


def goes_on(row: dict) -> list[str]:
    """How the submission of a making that was killed goes on."""
    return [f"to go on with it: {row['again']}"] if "again" in row else []


def told(at: Path, commit: str) -> int:
    """How the making of a commit to submit ended, in words and as an exit code."""
    row = read(at, commit)
    if row is None:
        return EXIT_UNKNOWN
    if row["state"] in (SUBMITTED, HELD):
        for line in row["said"]:
            print(line)
        return EXIT_OK
    killed = [f"its log is {at / commit}.log", *goes_on(row)] if row["state"] in OPEN else []
    said = {RETURNED: "the queue would return the item, so it was not submitted:",
            NOT: "the item was not submitted:", CANCELLED: "it was cancelled, so the item was not submitted:",
            HANDED: UNSURE}.get(row["state"], f"{KILLED}, so the item was not submitted:")
    print("\n".join([f"land-making: {commit[:12]}: {said}", *(f"  {line}" for line in [*row["said"], *killed])]), file=sys.stderr)
    return EXIT_RETURNED if row["state"] == RETURNED else EXIT_NOT


def taken(at: Path, commit: str, said: str) -> int:
    """End what a killed maker left open of a commit that a later call gave the queue itself: a wait for the commit is a wait
    for that item from now on. The gate the maker had begun may have ended after it, and then nothing was left to make."""
    with deciding(at, commit):
        row = read(at, commit)
        if row is not None and row["state"] in OPEN and not runs(at, commit):
            keep(at, commit, {**row, "state": SUBMITTED if said else HELD, "said": [said] if said else [], "ended": time.time()})
    return EXIT_OK


def cancelled(at: Path, commit: str) -> int:
    """Keep the commit from being submitted, or say that it was."""
    if read(at, commit) is None:
        print(f"land-making: {commit[:12]}: no making of that commit is known", file=sys.stderr)
        return EXIT_UNKNOWN
    with deciding(at, commit) as cancel:
        row = read(at, commit) or {"state": MAKING, "said": []}
        if row["state"] == SUBMITTED:
            its_id = (ITEM.search("\n".join(row["said"])) or ["", "?"])[1]
            print(f"land-making: {commit[:12]} is an item of the queue already: `bx --land-cancel {its_id}` takes it back", file=sys.stderr)
            return EXIT_RETURNED
        if row["state"] == HELD:
            print(f"land-making: {commit[:12]}: main holds the commit already", file=sys.stderr)
            return EXIT_RETURNED
        if row["state"] == HANDED:
            print(f"land-making: {commit[:12]}: {UNSURE}", file=sys.stderr)
            return EXIT_NOT
        if row["state"] == MAKING and runs(at, commit):
            cancel.touch()
        elif row["state"] == MAKING:
            keep(at, commit, {**row, "state": CANCELLED, "ended": time.time()})
    print(f"land-making: {commit[:12]} is not submitted" + ("" if row["state"] != MAKING else "; what is being made of it is kept"))
    return EXIT_OK


def start(root: Path, commit: str, what: What, bx: str, submit: bool, after: list[str], kept: Path | None, secs: float) -> int:
    at, name = home(root), named(commit, submit)
    at.mkdir(exist_ok=True)
    for old in at.iterdir():
        with contextlib.suppress(OSError):
            if time.time() - old.stat().st_mtime > KEEP_SECS and not runs(at, old.stem) and not lost(root, at, old.stem):
                old.unlink()
    if submit:
        # Asked for again, by whoever submits it now.
        with deciding(at, commit) as cancel:
            cancel.unlink(missing_ok=True)
    argv = [str(Path(__file__).resolve()), "--make", commit, *what.argv(), "--bx", bx, *(["--submit"] if submit else []),
            *(["--kept", str(kept)] if kept is not None else []), *(word for item in after for word in ("--land-after", item))]
    why = started(argv, root, at / f"{name}.log")
    if why:
        print(f"land-making: the making of {commit[:12]} was started and {why}; its log is {at / name}.log", file=sys.stderr)
        return EXIT_NOT
    if not submit:
        print((f"what the landing derives of {commit[:12]} is being made apart from this call, and is kept for its submission") if what.key
              else f"it is being made apart from this call, and who asks of {commit[:12]} once more finds it; bash scripts/land.sh "
                   "--status names it until then")
        return EXIT_OK
    return told(at, commit) if ended(at, name, secs) else EXIT_RUNS


def lost(root: Path, at: Path, name: str) -> bool:
    """Whether `name` is the submission of a commit that was killed, and not cancelled, and is not in main since."""
    row = read(at, name)
    return (row is not None and row["state"] in OPEN and not name.startswith("tip-") and not runs(at, name)
            and not (at / f"{name}.cancel").exists()
            and not preflight._is_ancestor(root, row["commit"], preflight.BASE))


def show(root: Path, now: float) -> list[str]:
    at, out = home(root), []
    for path in sorted(at.glob("*.json")) if at.is_dir() else []:
        row = read(at, path.stem)
        if row is None:
            out.append(f"land-making: {path.stem[:16]}: its record cannot be read ({path}), so whether it was submitted is not known here")
            continue
        killed = lost(root, at, path.stem)
        if row["state"] in (MADE, SUBMITTED, HELD, CANCELLED) or (now - row["at"] > SHOWN_SECS and not killed):
            continue
        commit, lane = row["commit"][:12], path.stem.startswith("tip-")
        when = time.strftime("%m-%d %H:%M", time.localtime(row["at"]))
        if row["state"] == MAKING and runs(at, path.stem):
            then = ("kept for its submission" if lane else
                    "cancelled, and not submitted" if (at / f"{path.stem}.cancel").exists() else "submitted once it is made")
            out.append(f"land-making: {commit}: what its landing needs is being made since {when}; it is {then}")
            continue
        if row["state"] == HANDED and runs(at, path.stem):
            out.append(f"land-making: {commit}: it is being submitted")
            continue
        if row["state"] in OPEN and not (killed or lane):
            continue
        what = {MAKING: KILLED, HANDED: UNSURE}.get(row["state"], row["state"])
        out.append(f"land-making: {commit}, asked at {when}{' by its lane' if lane else ''}: {what}")
        out += [f"  {line}" for line in row["said"][:LINES_SHOWN]]
        out += [f"  {len(row['said']) - LINES_SHOWN} line(s) more: bash scripts/land.sh --wait {row['commit']}"] if len(row["said"]) > LINES_SHOWN else []
        out += [f"  {line}" for line in (*goes_on(row), f"to take it off: bash scripts/land.sh --cancel {row['commit']}")] if killed else []
    return out


# -- the selftest -----------------------------------------------------------------------------------


@contextlib.contextmanager
def _heard() -> Iterator[io.StringIO]:
    with io.StringIO() as words, contextlib.redirect_stdout(words), contextlib.redirect_stderr(words):
        yield words


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  {'ok' if ok else 'FAIL'}: {name}" + ("" if ok else f"\n    {detail}"))
        if not ok:
            failures.append(name)

    with Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-land-making-", ignore_cleanup_errors=True) as scratch:
        root, tools = fx.root, Path(scratch)
        git(root, "config", "gc.auto", "0")
        # A run bx was asked for in a band says it to what it runs.
        os.environ.pop(BAND_ENV, None)
        fx.commit({"scripts/lib/queue_forms.py": "import os, pathlib, sys\nassert sys.argv[1:] == ['--start']\n"
                                                "pathlib.Path('compiled').write_text(os.environ.get('BX_PRIORITY', 'none'))\n"})
        commits = [fx.commit({"a": f"{n}\n"}) for n in range(9)]
        at, kept, bx = home(root), tools / "submitted", tools / "bx"
        at.mkdir()
        (at / "k.on").write_text(f"{commits[0]} gen\n", encoding="utf-8")
        # bx: a preview waits while the file `hold` is there and ends as `preview` says; a submission as `land` says.
        bx.write_text(f'#!/bin/sh\ncd {tools}\necho "$*" >>ran\necho "$1 ${{BX_PRIORITY:-none}}" >>bands\ncase "$1" in\n'
                      '--actions) while [ -f hold ]; do sleep 0.05; done; echo "src/a:1: no such state"; exit "$(cat preview)" ;;\n'
                      '--land) [ ! -f slow ] || sleep 1; cat item; exit "$(cat land)" ;;\n*) exit 2 ;;\nesac\n', encoding="utf-8")
        bx.chmod(0o755)

        def says(preview: int = 0, land: int = 0, item: str = "item 9 id9\n") -> None:
            for name, text in (("preview", f"{preview}\n"), ("land", f"{land}\n"), ("item", item), ("ran", ""), ("bands", "")):
                (tools / name).write_text(text, encoding="utf-8")

        def until(there: Callable[[], bool]) -> bool:
            for _ in range(200):
                if there():
                    return True
                time.sleep(LOOK_SECS)
            return False

        def ran() -> list[str]:
            return (tools / "ran").read_text(encoding="utf-8").splitlines()

        def bands() -> list[str]:
            return (tools / "bands").read_text(encoding="utf-8").splitlines()

        def asked(commit: str, submit: bool = True, secs: float = 60.0, after: tuple[str, ...] = (),
                  what: What = What("k")) -> tuple[int, str]:
            with _heard() as words:
                return start(root, commit, what, str(bx), submit, list(after), kept, secs), words.getvalue()

        def waited(commit: str) -> tuple[int, str]:
            with _heard() as words:
                ended(home(root), commit, None)
                return told(home(root), commit), words.getvalue()

        def cancel(commit: str) -> tuple[int, str]:
            with _heard() as words:
                return cancelled(at, commit), words.getvalue()

        says()
        asks = ["--actions -- gen", f"--land {commits[0]} --submit --land-after id3"]
        rc, words = asked(commits[0], after=("id3",))
        # Red when the item is submitted before its preview ended, or not at all.
        expect("an item whose result is kept is submitted in the same call", rc == EXIT_OK and words == "item 9 id9\n"
               and ran() == asks, (rc, words, ran()))
        # Red when what a landing waits for stands in the queue behind the runs of the lanes.
        expect("its making is asked of bx as a landing's", bands()[:1] == ["--actions land"], bands())
        expect("and the worktree's line of it is written", kept.read_text(encoding="utf-8") == f"id9 9 {commits[0]}\n")

        says()
        (tools / "hold").touch()
        rc, words = asked(commits[1], secs=0.0)
        # Red when the call holds its caller for the making, or the item is submitted while it is made.
        expect("a making that takes longer ends the call and not the item", rc == EXIT_RUNS and not any("--submit" in ln for ln in ran()),
               (rc, words, ran()))
        expect("and it is shown", any("submitted once it is made" in ln for ln in show(root, time.time())), show(root, time.time()))
        again = asked(commits[1], secs=0.0)
        (tools / "hold").unlink()
        rc, words = waited(commits[1])
        # Red when somebody has to come back for the item to be submitted, or a second call submits it twice.
        expect("it submits the item itself once made, and once", again[0] == EXIT_RUNS and rc == EXIT_OK and words == "item 9 id9\n"
               and [ln.split()[0] for ln in ran()] == ["--actions", "--land"], (again, rc, words, ran()))

        # Red when the forms of an item submitted so are compiled by nobody.
        expect("and has the queue's tip compiled, by the tree it came from", until(lambda: (root / "compiled").exists()))
        # Red when the compile nobody waits for takes the place of a landing.
        expect("which is asked as nobody's landing", until(lambda: (root / "compiled").read_text(encoding="utf-8") == "none"),
               (root / "compiled").read_text(encoding="utf-8"))

        for name, preview, land, code, word in (("what the queue would return", 1, 0, EXIT_RETURNED, "no such state"),
                                                ("one with no answer", 2, 0, EXIT_NOT, "ended 2"),
                                                ("one the queue does not take", 0, 4, EXIT_NOT, "bx --land ended 4")):
            says(preview, land)
            commit = commits[2 + (preview or 3) - 1]
            rc, words = asked(commit)
            expect(f"{name} is not submitted, and said why", rc == code and word in words
                   and any("--submit" in ln for ln in ran()) == (preview == 0), (rc, words, ran()))
            # Red when a refusal nobody waited for is told to nobody.
            expect(f"{name} is shown", any(commit[:12] in ln for ln in show(root, time.time()))
                   and not any(commit[:12] in ln for ln in show(root, time.time() + 2 * SHOWN_SECS)), show(root, time.time()))
        says(item="")
        rc, words = asked(commits[5])
        expect("a commit main holds already ends as submitted, with no item", (rc, words) == (EXIT_OK, ""), (rc, words))

        says()
        rc, words = asked(commits[6], submit=False)
        ended(at, named(commits[6], False), None)
        # Red when a lane that asks before anybody lands its commit lands it.
        expect("a lane's making submits nothing", rc == EXIT_OK and "is being made apart" in words
               and [ln.split()[0] for ln in ran()] == ["--actions"], (rc, words, ran()))
        # Red when every lane that asks of its commit goes before what is being landed.
        expect("it is asked of bx in its caller's band", bands() == ["--actions none"], bands())
        expect("and is no answer to a wait for its submission", told(at, commits[6]) == EXIT_UNKNOWN)
        keep(at, commits[6], {"v": 1, "commit": commits[6], "state": MAKING, "at": time.time(), "said": []})
        rc, words = waited(commits[6])
        # Red when the making of a machine that was restarted is waited for, or taken for one that runs.
        expect("one that was killed is told from one that runs", rc == EXIT_NOT and "did not end" in words
               and any("did not end" in ln for ln in show(root, time.time())), (rc, words))
        keep(at, commits[6], {"v": 1, "commit": commits[6], "state": HANDED, "at": time.time(), "said": []})
        rc, words = waited(commits[6])
        # Red when an item the queue may hold is said not to be submitted.
        expect("one killed as it submitted is not said to be no item", rc == EXIT_NOT and "the queue" in words
               and "was not submitted" not in words and cancel(commits[6])[0] == EXIT_NOT, (rc, words))

        says()
        (tools / "hold").touch()
        asked(commits[7], secs=0.0)
        rc, words = cancel(commits[7])
        expect("one that is made is cancelled, and shown so", rc == EXIT_OK and "is not submitted" in words
               and any("cancelled, and not submitted" in ln for ln in show(root, time.time())), (rc, words, show(root, time.time())))
        (tools / "hold").unlink()
        rc, words = waited(commits[7])
        # Red when what a person was told is not submitted is submitted once made.
        expect("and is not submitted when it ends", rc == EXIT_NOT and "cancelled" in words
               and [ln.split()[0] for ln in ran()] == ["--actions"], (rc, words, ran()))
        rc, words = asked(commits[7])
        # Red when a cancel outlives the wish for it.
        expect("submitted again it is an item", rc == EXIT_OK and words == "item 9 id9\n", (rc, words))
        rc, words = cancel(commits[7])
        expect("one that is an item is not cancelled here, and its item named", rc == EXIT_RETURNED
               and "bx --land-cancel id9" in words, (rc, words))
        expect("a commit nobody makes is none to cancel", cancel(commits[8])[0] == EXIT_UNKNOWN)
        # The maker is past its look at the cancel, and the queue has not answered: the cancel waits for the answer.
        says()
        (tools / "slow").touch()
        asked(commits[8], secs=0.0)
        until(lambda: any("--submit" in ln for ln in ran()))
        # Red when a maker at its submission is shown as one that was killed there.
        expect("one at its submission is shown so", any("is being submitted" in ln for ln in show(root, time.time())), show(root, time.time()))
        rc, words = cancel(commits[8])
        # Red when a cancel says it was in time while the item is on its way to the queue.
        expect("a cancel beside the submission hears the item", rc == EXIT_RETURNED and "bx --land-cancel id9" in words, (rc, words))
        ended(at, commits[8], None)

        rc = start(root, commits[6], What("k"), str(tools / "nowhere"), True, [], None, 60.0)
        expect("a bx that does not start submits nothing", rc == EXIT_NOT, rc)

        # What the door hands on where the gates' binary is made first: here the gate `change` asks for it, and ends as `verdict`.
        says()
        bx.write_text(bx.read_text(encoding="utf-8").replace("*) exit 2 ;;", "--land-queue) echo '{\"order\": [], \"items\": []}' ;;\n*) exit 2 ;;"),
                      encoding="utf-8")
        (tools / "verdict").write_text("0\n", encoding="utf-8")
        base = fx.commit({preflight.WZ_VERIFY: f'cd {tools}\n[ "$1" != --build ] || {{ echo "${{BX_PRIORITY:-none}}" >built; exit; }}\n[ "$1" = change ] || exit 0\n'
                                               f'echo "$3" >>judged\necho "$1 ${{BX_PRIORITY:-none}}" >>bands\nwhile [ -f hold ]; do sleep 0.05; done\necho a rule; exit "$(cat verdict)"\n'})
        git(root, "update-ref", f"refs/remotes/{preflight.BASE}", base)
        mine = [fx.commit({"b": f"{n}\n"}) for n in range(4)]
        onto = What(judge=base)

        def judgments() -> list[str]:
            return (tools / "judged").read_text(encoding="utf-8").split() if (tools / "judged").exists() else []

        (tools / "hold").touch()
        rc, words = asked(mine[0], secs=0.0, what=onto)
        expect("one that is judged here holds its caller for nothing", rc == EXIT_RUNS, (rc, words))
        until(lambda: judgments() != [])
        git(root, "reset", "-q", "--hard", base)
        git(root, "update-ref", f"refs/remotes/{preflight.BASE}", fx.commit({"c": "main moved\n"}))
        (tools / "hold").unlink()
        rc, words = waited(mine[0])
        # Red when a main that moves meanwhile begins the judgment again, which a busy main would do for ever.
        expect("it is judged once, on the main it was handed on with, and submitted", rc == EXIT_OK and words == "item 9 id9\n"
               and judgments() == [base] and [ln for ln in ran() if ln.startswith("--land ")] == [f"--land {mine[0]} --submit"],
               (rc, words, judgments(), ran()))
        expect("what judges it is asked of bx as a landing's too", "change land" in bands(), bands())
        says()
        (tools / "verdict").write_text("1\n", encoding="utf-8")
        rc, words = asked(mine[1], what=onto)
        # Red when what the gates refuse once they can judge is submitted, or refused with no word.
        expect("one its gates refuse is not submitted, and said why", rc == EXIT_RETURNED and "GATE change" in words and "a rule" in words
               and not any("--submit" in ln for ln in ran()) and any("GATE change" in ln for ln in show(root, time.time())), (rc, words, ran()))
        (tools / "verdict").write_text("2\n", encoding="utf-8")
        rc, words = asked(mine[1], what=onto)
        expect("nor one they do not judge", rc == EXIT_NOT and "NOT JUDGED" in words and not any("--submit" in ln for ln in ran()), (rc, words))
        (tools / "verdict").write_text("0\n", encoding="utf-8")
        judged_by = len(judgments())
        rc, words = asked(mine[1], submit=False, what=onto)
        ended(at, named(mine[1], False), None)
        expect("a lane's has the binary made, and nothing judged or submitted", rc == EXIT_OK and (tools / "built").exists()
               and (read(at, named(mine[1], False)) or {}).get("state") == MADE and len(judgments()) == judged_by
               and not any("--submit" in ln for ln in ran()), (rc, words))
        expect("in its caller's band", (tools / "built").read_text(encoding="utf-8") == "none\n", (tools / "built").read_text(encoding="utf-8"))

        # Killed while it judges, as by a machine that is turned off.
        says()
        (tools / "hold").touch()
        asked(mine[2], secs=0.0, after=("id3",), what=onto)
        until(lambda: len(judgments()) > judged_by)
        os.kill((read(at, mine[2]) or {})["pid"], signal.SIGKILL)
        ended(at, mine[2], None)
        (tools / "hold").unlink()
        line = f"bash scripts/land.sh --commit {mine[2]} --land-after id3"
        # Red when a submission that was lost is said for a day only, or by nothing.
        expect("one that was killed is shown until somebody ends it, with the call that goes on with it",
               all(any("did not end" in ln for ln in shown) and any(line in ln for ln in shown)
                   for shown in (show(root, time.time()), show(root, time.time() + 99 * SHOWN_SECS))), show(root, time.time()))
        rc, words = waited(mine[2])
        expect("and a wait for it says the same", rc == EXIT_NOT and line in words, (rc, words))
        for old in at.glob(f"{mine[2]}.*"):
            os.utime(old, (0, 0))
        says()
        asked(mine[3], what=onto)
        # Red when the sweep of what is old takes the one word of it.
        expect("nor is it swept as old", (at / f"{mine[2]}.json").exists())
        says()
        rc, words = asked(mine[2], what=onto)
        expect("submitted again it goes on, and is an item once", rc == EXIT_OK and [ln for ln in ran() if ln.startswith("--land ")]
               == [f"--land {mine[2]} --submit"] and not any(mine[2][:12] in ln for ln in show(root, time.time())), (rc, words, ran()))
        for said, then in (("item 9 id9", (EXIT_OK, "item 9 id9\n")), ("", (EXIT_OK, ""))):
            keep(at, mine[3], {"v": 1, "commit": mine[3], "state": MAKING, "at": 0.0, "said": []})
            taken(at, mine[3], said)
            # Red when a commit the queue took from a later call is still told as one whose maker was killed.
            expect(f"one killed and then {'taken by the queue' if said else 'in main'} is waited for as that", waited(mine[3]) == then
                   and not any(mine[3][:12] in ln for ln in show(root, time.time())), (waited(mine[3]), show(root, time.time())))
        keep(at, mine[3], {"v": 1, "commit": mine[3], "state": RETURNED, "at": 0.0, "said": ["a rule"]})
        taken(at, mine[3], "item 9 id9")
        expect("a making that ended keeps its own end", waited(mine[3])[0] == EXIT_RETURNED, waited(mine[3]))
        for state, ends in ((MAKING, EXIT_OK), (HANDED, EXIT_NOT)):
            keep(at, mine[3], {"v": 1, "commit": mine[3], "state": state, "at": 0.0, "said": []})
            lines = show(root, time.time())
            rc, words = cancel(mine[3])
            # Red when one that was killed can be taken off by nobody, or an item the queue may hold is taken off here.
            expect(f"one killed as {state} is shown, and a cancel {'takes it off' if ends == EXIT_OK else 'leaves it'}",
                   any(mine[3][:12] in ln for ln in lines) and rc == ends
                   and any(mine[3][:12] in ln for ln in show(root, time.time())) == (ends != EXIT_OK), (lines, rc, words))
        git(root, "update-ref", f"refs/remotes/{preflight.BASE}", mine[3])
        expect("and one main holds is no longer shown", not any(mine[3][:12] in ln for ln in show(root, time.time())), show(root, time.time()))
        (at / "torn.json").write_text("", encoding="utf-8")
        # Red when the record of a submission is unreadable and nobody hears of it.
        expect("a record that cannot be read is said", any("cannot be read" in ln for ln in show(root, time.time())), show(root, time.time()))

    print(f"land-making selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    what = parser.add_mutually_exclusive_group(required=True)
    for flag in ("--start", "--make", "--wait", "--cancel", "--taken"):
        what.add_argument(flag, metavar="COMMIT")
    for flag in ("--show", "--selftest"):
        what.add_argument(flag, action="store_true")
    parser.add_argument("--item", default="")
    parser.add_argument("--key", default="")
    parser.add_argument("--judge", default="")
    parser.add_argument("--ledger-only", action="store_true")
    parser.add_argument("--bx", default="")
    parser.add_argument("--submit", action="store_true")
    parser.add_argument("--kept", type=Path)
    parser.add_argument("--land-after", action="append", default=[])
    parser.add_argument("--secs", type=float, default=0.0)
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    root = Path.cwd()
    if args.show:
        print("\n".join(show(root, time.time())))
        return EXIT_OK
    if args.cancel:
        return cancelled(home(root), args.cancel)
    if args.taken:
        return taken(home(root), args.taken, args.item)
    if args.wait:
        if read(home(root), args.wait) is None:
            return EXIT_UNKNOWN
        ended(home(root), args.wait, None)
        return told(home(root), args.wait)
    whole = re.compile(r"[0-9a-f]{40,64}")
    if (not whole.fullmatch(args.start or args.make) or not args.bx or bool(args.key) == bool(args.judge)
            or (args.judge and not whole.fullmatch(args.judge)) or (args.ledger_only and not args.judge)):
        parser.error("--start and --make take a whole commit id, with --bx and either --key or --judge, a whole commit id too")
    what = What(args.key, args.judge, args.ledger_only)
    if args.make:
        hold_program()
        return make(root, args.make, what, args.bx, args.submit, args.land_after, args.kept)
    return start(root, args.start, what, args.bx, args.submit, args.land_after, args.kept, args.secs)


if __name__ == "__main__":
    tool_memory.hold(__file__)
    try:
        sys.exit(main(sys.argv[1:]))
    except GitError as err:
        print(f"land-making: {err}", file=sys.stderr)
        sys.exit(EXIT_NOT)
