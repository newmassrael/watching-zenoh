#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the size register: the one source of what each losing cell of
the size ledger is made of, which readings and designs took it apart, and the steps that take it
back, with the state of each.

    size_register_gate.py --check [--branches] [--explain DIR]
                                                    the register and the documents it names
                                                    (below), not the view; with DIR, its rows
                                                    against the explain reports kept there; with
                                                    --branches, in the clone that holds the lanes'
                                                    branches, a branch a step names is judged
    size_register_gate.py --refresh DIR --commit SHA
                                                    write the readings and rows of the cases DIR's
                                                    explain reports of SHA hold (READINGS)
    size_register_gate.py --render                  print the view (docs/size/README.md)
    size_register_gate.py --write-view              write the view: the landing's derive (below)
    size_register_gate.py --file-landed             file the steps the landing lands: the landing's
                                                    derive alone (below, "Landing"); refused
                                                    anywhere else
    size_register_gate.py --measured                each landed step's measurement: the record this
                                                    clone's store keeps of the landing that brought
                                                    its change, or what its step file states (below,
                                                    "Measurement")
    size_register_gate.py --check-at REV [--against BASE]
                                                    --check of the register the commit REV holds,
                                                    its history REV's, read off its objects; with
                                                    --against, only what BASE's own check does not
                                                    find: what the landing's preflight asks of the
                                                    merge the queue would make of an item
    size_register_gate.py --unfiled BASE..HEAD      the steps whose change the commits of the range
                                                    carry and HEAD files nowhere, and the files the
                                                    range adds under docs/size that no document of
                                                    HEAD's register names: what the landing's
                                                    preflight asks of an item before it is submitted
    size_register_gate.py --selftest                every rule on fixtures, the git checks and two
                                                    lanes' merge on temporary repositories, and
                                                    the view's derive as bx.toml declares it

## What is where

The register holds the size work as data, in files: `deploy/size_register.toml` the families,
the accepted cells and the documents; `deploy/size-steps/register/<id>.toml` one step each, its
keys but the id, which is the file's name; `deploy/size-steps/readings/<case>.toml` the reading of
one case and its rows, as `--refresh` writes them. A lane that adds a step, or changes one, writes
that step's file and no line another lane's step stands on, so two lanes meet only in a step both
change; a step that must follow another says so in its own file (`after`). Every reader takes the
register as the one text the files compose (`compose`), the text it was before it was files.

`deploy/size_ledger.json` stays what it is, the cases, the areas, the owner rules and the ceilings
the size lanes grade; the register
names its cases and areas by the ledger's keys and repeats none of its numbers. A row of the
register is one cell, (case, area, family): the wz and zenoh-pico bytes of the bodies of one family
of work inside one area of one case, read from the explain report the size ledger writes
(`size_ledger_gate.py --explain <case>`, `explain-<case>.json`), never written by hand.

- `[[family]]`: a family of work, named by the bodies that do it. `wz` and `zenoh-pico` bodies
  are given to the first family, in the file's order, one of whose patterns (`re.search`) finds
  the body's name, the wz name with its generic arguments taken off (`generic_key` of the ledger,
  so `Session<..>::look` is `Session::look`); `areas` are the areas the family is read in. The
  family `rest` is last, has no patterns and every area: what no family names. `kind` is the
  structural cause as the work census reads it (P: both do the work, wz in more code; M: the
  no-heap form's work; W: work zenoh-pico does not do; PM: both; unread).
- `[[step]]`: one change that takes bytes back, with the design that states it (`design`, a note
  under `docs/`: a size step's under `docs/size/`, a lane's where the lane keeps it; and `section`
  when the design holds several), its `status` as decided (branch, not-started, folded: carried
  by the steps it names in `into`, withdrawn; none once it landed, below), the branch it is
  built on, the `families` and `cases` it reaches (`*` every case), its estimate before measurement (`estimate`, bytes
  removed, low and high), what was measured (`measured`, `<image>=+-bytes` of an image the landing's
  verdict judges, `nostd`, `pdef`, `api` or `ship` as scripts/size-verdict.sh names them (or by
  the case `size_image.py` builds it as), or
  `<case>=+-bytes` of a case of the ledger it names; the view gives each image a column), its `owner`, the
  `change` that carries it (the Change-Id of the commit that completes it, or of the last one built
  of it), which a step on a branch names, the
  bodies it deletes (`deletes`), the bodies it makes (`adds`, which entity_image_gate.py holds to
  the image), the steps it follows (`after`) and, on a withdrawn step only,
  why it was withdrawn (`reason`).
- `[[accept]]`: a losing cell no step is to take back, with the reason (an owner's ruling).
- `[[generic]]`: the owner of one generic function's copies (`function`, the name the explain
  report gives it, its generic arguments taken off), in the `cases` it names (`*` every case):
  the lane (`owner`), the steps of the register that make its copies one body (`steps`) and why
  what no step still to land takes stays (`reason`: an owner's ruling, the reading a design gives
  of copies that each hold their own work, or the step of another lane not yet a row of this
  register); one of the two at least.
- `[[document]]`: every document under `docs/size/`, with what it is and what it replaces.
- `[[reading]]`, `[[row]]` and `[[instance]]`: a case's file under the readings, written by
  `--refresh`; below the mark in the composed text. An instance row is one generic function whose
  copies in the case's image hold `excess` bytes past the largest copy of each area (the explain
  report's `generics`), over `bodies` copies, written where the excess is `INSTANCE_FLOOR` bytes
  or more.

## Landing

Whether a step landed is a fact of the order in which changes reach main, which only the landing
queue knows, so no line a lane writes states it, as no lane writes a ledger round's number or an
ABI revision (`scripts/file-round.sh`, `docs/design/abi-revision-at-landing.md`). An item that
lands a step commits a pending record, `deploy/size-steps/pending/<name>.toml`, holding the
`step` and the `change` that carries it, the Change-Id of its commit (`COMMIT_FORMAT.md` 3a), the
name a change keeps on main whatever the queue does to its commit (bx RFC 0087). The landing's
derive `size-file` of bx.toml (`--file-landed`) writes each record as a row of
`deploy/size-steps/landed.toml` and deletes it, on the candidate; nothing else writes that file,
and `--file-landed` refuses to run outside that action. The filing reads the records and the files
it writes alone, no history, so it is a function of the candidate's tree as every derive is; the
history judges what was filed: a landed row's change is in the checked tree's history, and a
record whose change main already holds is one the landing did not file. A step with a landed row
is landed whatever status it states, the status its lane gave it before it landed. A landed step
has a measurement (below, "Measurement").

The record is a file a lane writes, so a lane can land its change and forget it, and the register
then says of a body main holds that it waits on a branch. So a step on a branch names its `change`
too, and a tree whose history holds that change and files the step nowhere is refused: by
`--unfiled` of the item's own commits before it is submitted (`land_preflight.py`, gate `size`),
and by `--check` of whatever tree it reaches. A step that states `not-started` while its code is
written is seen by neither: nothing in a commit says which step it builds until the register does.

A step whose change landed unfiled is filed late, by a record that also names the `commit` of main
that carries the change, and its row keeps it. The history judges that name wherever it is read:
the commit is in the tree's history and carries the record's change. That main held it before the
item, so that an item files late only what landed before it and never its own change, is a question
of the item and not of a tree: `--check-at` asks it of BASE, the main the landing's preflight names,
and `--check`, which is named none, says it asked nothing of main. A clone's own `origin/main` is as
old as its last fetch, and the landing queue's clone fetches into none. Only a step filed late may say why it has no measurement of its own
(`unmeasured`), as one read together with others in one verdict, whose figure is then given whole in
that reason and to no step: a step the landing files as it lands is measured by the record of its
landing.

## Measurement

The postsubmit tier reads the four images of the verdict at every landing of main against its first
parent and keeps the record in the clone's store, with the Change-Ids the landing brought (Layer
C1ls, `scripts/lib/landing_size.py`, docs/design/size-per-landing.md). That record is a landed
step's measurement: `--measured` finds it by the step's `change` and no step file copies it, since a
copy drifts from what it copies. A step file states `measured` only for a step that landed before
those records, and a record of a step that states one is refused there. The record arrives after
the landing that files the step, in the clone whose store keeps it, so `--check`, a function of the
tree, does not ask for it, and `--measured` says which landed steps it has not read yet.

## The checks

(a) every losing row (wz above zenoh-pico) is reached by a step still to land (branch or
not-started) or accepted with a reason; (b) every design, section, commit and branch a step names
exists, every landed row's change is in the checked tree's history, the landed rows are as the
filing writes them, a pending record names a step not landed and a change the tree holds and main
does not, the commit a record or a row names is main's and carries its change, a step on a branch
names its change and none whose change the history holds is left unfiled, and every file under
`docs/size/` is a document of the register and every document a file; (c) every landed step has a
measurement a step states is of an image of the verdict or a case it names, and none where its landed
row says why it has none (whether a landed step has its record is `--measured`'s); (d) the rows are what the explain reports give (with `--explain`), and every
row's case has its reading; (e) no two steps still to land delete one body of one family and case
unless one follows the other (`after`), so no byte is counted twice; (f) every instance row is owned by a generic of the register
whose step is still to land or which gives a reason, so a generic compiled into copies anew is
refused at the reading that finds them, and with `--explain` the instance rows are the reports'.
A clone with no history (shallow) or no branches cannot answer (b) for commits
or branches: the gate says so and checks the rest. A lane's branch lives in the clone its lane works
in, not in a hosted checkout or the landing's: a branch the clone lacks is said, and refused only
with `--branches`, which the clone that holds the lanes' branches runs.

## The view

`docs/size/README.md` is a derived file: the register rendered (`render_view`), a function of the
register and the landed rows alone. The landing queue's integrator writes it on every landing, by the derive action
`size-view` of bx.toml (`--write-view`), and a conflict on it is settled by deriving it again on
the merged tree (bx RFC 0024, 4.5a). So a lane commits the register and never the view, and two
lanes that change different rows of the register do not meet in it. `--check` does not read the
view: a lane's tree holds the view main last derived, and that is not a fault of the lane. The
action reads only the register and the modules the run imports, so this module imports the size
ledger's where it is used, not at its head.
"""

from __future__ import annotations

import bisect
import io
import json
import os
import pathlib
import posixpath
import re
import shlex
import subprocess
import sys
import tarfile
import tempfile
from dataclasses import dataclass
from typing import Callable

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from decl_toml import read_decl_toml  # noqa: E402  the floor interpreter's TOML reader
import size_image  # noqa: E402  the images the verdict builds, and the package DLL's name

ROOT = pathlib.Path(__file__).resolve().parents[2]
REGISTER = pathlib.Path("deploy/size_register.toml")
#: The steps, a file each: `<id>.toml` holds one step's keys but its id, which is the file's name.
STEPS = pathlib.Path("deploy/size-steps/register")
#: The readings, a file a case: `<case>.toml` holds the case's reading and rows, as --refresh writes it.
READINGS = pathlib.Path("deploy/size-steps/readings")
READING_HEAD = "# The reading of {case} and its rows: written by size_register_gate.py --refresh, never by hand."
#: A header of an array of tables, as the register's text writes one.
HEADER = re.compile(r"^\[\[([A-Za-z_]+)\]\]\s*$")
LEDGER = pathlib.Path("deploy/size_ledger.json")
DOCS = pathlib.Path("docs/size")
DESIGNS = pathlib.Path("docs")
VIEW = DOCS / "README.md"
BX_TOML = pathlib.Path("bx.toml")
#: The derive action of bx.toml that writes the view on every landing, and the command it runs.
VIEW_ACTION = "size-view"
WRITE_VIEW_RUN = "python3 -I scripts/lib/size_register_gate.py --write-view"

STATUSES = ("landed", "branch", "not-started", "folded", "withdrawn")
#: The statuses a step states; `landed` is its row in LANDED, which the landing files.
STATED = ("branch", "not-started", "folded", "withdrawn")
LIVE = ("branch", "not-started")
#: The steps that landed, written by the filing alone, and the records an item commits for it.
LANDED = pathlib.Path("deploy/size-steps/landed.toml")
PENDING = pathlib.Path("deploy/size-steps/pending")
#: The landing's derive that files them, the command it runs, and what bx names the action it runs
#: in (`BX_ACTION`), the one place the filing runs.
FILE_ACTION = "size-file"
FILE_LANDED_RUN = "python3 -I scripts/lib/size_register_gate.py --file-landed"
CHANGE_ID = re.compile(r"I[0-9a-f]{40}")
LANDED_HEAD = """# The size steps that landed, each named by the Change-Id of the change that carries it: written
# whole by `size_register_gate.py --file-landed` alone, the landing's derive `size-file` of
# bx.toml, from the pending records an item commits under deploy/size-steps/pending/ (the gate's
# module doc, "Landing"). Never edited by hand. A row that also names a commit was filed late, after
# that commit of main landed its change.
"""
KINDS = ("P", "M", "W", "PM", "unread")
REST = "rest"
#: The excess, in bytes past the largest copy, from which a generic's copies are an instance row of
#: a reading: below it the copies are a call's glue, which no step takes apart.
INSTANCE_FLOOR = 100
SIDES = ("wz", "pico")
MARK = "# ---- readings and rows: written by size_register_gate.py --refresh, never by hand ----"
MEASURED = re.compile(r"([A-Za-z0-9_.-]+)=([+-]\d+)")
#: The images a landing is judged by, by the names scripts/size-verdict.sh gives them (its `ACTION`),
#: each with the case of the cost gate it is built as, None for the package DLL, which is no case:
#: read from the program that builds them (`size_image.py`, `IMAGES` and `SHIP`), so a name is
#: written once. A step's `measured` names a verdict's images so, or by that case, whether or not
#: the step reaches the case: a verdict measures every image of the tip it judges, and a growth of an
#: image no step reaches is the one a register must not lose.
VERDICT_IMAGES: dict[str, str | None] = {**size_image.IMAGES, size_image.SHIP: None}
#: The script whose `ACTION` names the verdict's images (`VERDICT_IMAGES` is held to it).
VERDICT_SCRIPT = pathlib.Path("scripts/size-verdict.sh")
STEP_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*")

KEYS = {
    "family": {"id": str, "kind": str, "areas": list, "wz": list, "pico": list, "about": str},
    "step": {"id": str, "title": str, "design": str, "status": str, "families": list,
             "cases": list, "owner": str, "section": str, "branch": str,
             "estimate": list, "measured": list, "deletes": list, "adds": list, "after": list,
             "into": list, "reason": str, "change": str},
    "accept": {"case": str, "area": str, "family": str, "reason": str},
    "generic": {"function": str, "cases": list, "owner": str, "steps": list, "reason": str},
    "document": {"path": str, "about": str, "replaces": list},
    "reading": {"case": str, "commit": str, "date": str, "pin": str},
    "row": {"case": str, "area": str, "family": str, "wz": int, "pico": int},
    "instance": {"case": str, "function": str, "excess": int, "bodies": int},
}
REQUIRED = {
    "family": ("id", "kind", "areas", "wz", "pico", "about"),
    "step": ("id", "title", "design", "families", "cases", "owner"),
    "accept": ("case", "area", "family", "reason"),
    "generic": ("function", "cases", "owner"),
    "document": ("path", "about"),
    "reading": ("case", "commit", "date", "pin"),
    "row": ("case", "area", "family", "wz", "pico"),
    "instance": ("case", "function", "excess", "bodies"),
}


@dataclass
class Register:
    tables: dict

    def all(self, kind: str) -> list[dict]:
        return self.tables.get(kind, [])


class Git:
    """The questions the register asks of the history: what the checked tree holds."""

    def __init__(self, root: pathlib.Path, head: str = "HEAD",
                 histories: dict[str, dict[str, str] | None] | None = None, main: str | None = None):
        self.root = root
        #: the commit main is at, None where whoever asks names none
        self.main = main
        #: the commit whose history is the tree's: the checkout's, or a commit judged off its objects
        self.head = head
        #: each history read (`history`), by its revision; one two trees are judged over is read once
        self.histories = {} if histories is None else histories
        self._ids: dict[str, list[str]] = {}

    def _run(self, *args: str) -> subprocess.CompletedProcess:
        return subprocess.run(["git", "-C", str(self.root), *args], capture_output=True, text=True)

    def shallow(self) -> bool:
        done = self._run("rev-parse", "--is-shallow-repository")
        return done.returncode != 0 or done.stdout.strip() != "false"

    def has_commit(self, sha: str) -> bool:
        return self._run("cat-file", "-e", f"{sha}^{{commit}}").returncode == 0

    def history(self, rev: str) -> dict[str, str] | None:
        """Each commit of the history of 'rev', the oldest first, to the Change-Ids it carries; None when
        the clone holds no 'rev'. Read in one call of git: a landed row names a commit, the rows are
        hundreds, and a call of git for each question of each row took the check past any time a landing
        gives it."""
        if rev not in self.histories:
            done = self._run("log", "--reverse", "--format=%H%x09%(trailers:key=Change-Id,valueonly,separator=%x20)",
                             rev, "--")
            self.histories[rev] = None if done.returncode != 0 else {
                sha: names.strip() for sha, _, names in (line.partition("\t") for line in done.stdout.splitlines())}
        return self.histories[rev]

    def _in(self, rev: str, sha: str) -> str | None:
        """The one commit of the history of 'rev' whose id is 'sha' or starts with it."""
        if rev not in self._ids:
            self._ids[rev] = sorted(self.history(rev) or {})
        ids = self._ids[rev]
        at = bisect.bisect_left(ids, sha)
        named = [commit for commit in ids[at:at + 2] if sha and commit.startswith(sha)]
        return named[0] if len(named) == 1 else None

    def landed(self, sha: str) -> bool:
        return self._in(self.head, sha) is not None

    def on_main(self, sha: str) -> bool | None:
        """Whether main holds the commit 'sha'; None where no main was named."""
        return None if self.main is None or self.history(self.main) is None else self._in(self.main, sha) is not None

    def changes(self, rev: str) -> dict[str, str] | None:
        """Each Change-Id the history of 'rev' carries, to the first commit that carries it (the
        oldest); None when the clone holds no 'rev'."""
        history = self.history(rev)
        if history is None:
            return None
        held: dict[str, str] = {}
        for sha, names in history.items():
            for name in names.split():
                held.setdefault(name, sha)
        return held

    def head_changes(self) -> dict[str, str]:
        return self.changes(self.head) or {}

    def main_changes(self) -> dict[str, str] | None:
        return None if self.main is None else self.changes(self.main)

    def change_of(self, sha: str) -> str:
        """The Change-Id the commit 'sha' carries, empty for none."""
        held = self._in(self.head, sha)
        if held is not None:
            return (self.history(self.head) or {})[held]
        done = self._run("log", "-1", "--format=%(trailers:key=Change-Id,valueonly,separator=%x20)", sha, "--")
        return done.stdout.strip() if done.returncode == 0 else ""

    def text_at(self, rev: str, path: pathlib.Path) -> str | None:
        """The file 'path' of the commit 'rev'; None when it holds none."""
        done = self._run("show", f"{rev}:{path.as_posix()}")
        return done.stdout if done.returncode == 0 else None

    def added(self, span: str, directory: pathlib.Path) -> list[str] | None:
        """The files under 'directory' that the tree of the range 'span' (BASE..HEAD) holds and its
        BASE does not, a renamed file at its new name; None when the clone holds no 'span'."""
        done = self._run("diff", "--name-only", "--no-renames", "--diff-filter=A", span, "--",
                         f"{directory.as_posix()}/")
        return done.stdout.splitlines() if done.returncode == 0 else None

    def files_at(self, rev: str, directory: pathlib.Path) -> list[pathlib.Path]:
        done = self._run("ls-tree", "--name-only", rev, "--", f"{directory.as_posix()}/")
        return [pathlib.Path(p) for p in done.stdout.splitlines()] if done.returncode == 0 else []

    def branches(self) -> set[str] | None:
        """Every branch name the clone holds, local or of a remote; None when it holds none but the
        one checked out, as a hosted checkout does, which cannot answer."""
        done = self._run("for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes")
        if done.returncode != 0:
            return None
        names = set()
        for ref in done.stdout.split():
            parts = ref.split("/")
            names.add("/".join(parts[2:]) if parts[1] == "heads" else "/".join(parts[3:]))
        names.discard("HEAD")
        return names if len(names) > 1 else None


def parse(text: str) -> tuple[Register | None, list[str]]:
    """The register's tables, and every way the text breaks the shape the module doc gives."""
    try:
        tables = read_decl_toml(text)
    except ValueError as err:
        return None, [f"the register does not read: {err}"]
    found: list[str] = []
    for kind in tables:
        if kind not in KEYS or not isinstance(tables[kind], list):
            found.append(f"`{kind}` is no table of the register (it holds {', '.join(KEYS)})")
    for kind, keys in KEYS.items():
        entries = tables.get(kind, [])
        for at, entry in enumerate(entries if isinstance(entries, list) else []):
            label = f"{kind} {at + 1}"
            for key in REQUIRED[kind]:
                if key not in entry:
                    found.append(f"{label}: `{key}` is missing")
            for key, value in entry.items():
                want = keys.get(key)
                if want is None:
                    found.append(f"{label}: `{key}` is no key of a {kind}")
                elif not isinstance(value, want) or (want is int and isinstance(value, bool)):
                    found.append(f"{label}: `{key}` is not a {want.__name__}")
    return (Register(tables) if not found else None), found


# The register as files: the head (families, accepts, documents), a file a step and a file a case's
# reading. Every reader takes the register as one text, composed of them (`compose`), the text the
# register was before it was files, so its rules read one shape wherever the files come from.

@dataclass(frozen=True)
class Tree:
    """Where the register's files are read: `read` gives a file's text (None where there is none)
    and `names` the names of the files right under a directory."""
    read: Callable[[pathlib.Path], str | None]
    names: Callable[[pathlib.Path], list[str]]


def disk(root: pathlib.Path) -> Tree:
    """The register's files in the checkout at 'root'."""
    def read(path: pathlib.Path) -> str | None:
        target = root / path
        return target.read_text(encoding="utf-8") if target.is_file() else None

    def names(directory: pathlib.Path) -> list[str]:
        place = root / directory
        return sorted(p.name for p in place.iterdir() if p.is_file()) if place.is_dir() else []
    return Tree(read, names)


def render_reading(reading: dict, rows: list[dict], instances: list[dict] | tuple = ()) -> str:
    """A case's file under READINGS: its reading, its rows by area and family, and its instance rows
    by function."""
    out = [READING_HEAD.format(case=reading["case"]), ""]
    out += [f"{key} = {toml_string(reading[key])}" for key in REQUIRED["reading"] if key != "case"]
    for row in sorted(rows, key=lambda r: (r["area"], r["family"])):
        out += ["", "[[row]]", f"area = {toml_string(row['area'])}", f"family = {toml_string(row['family'])}",
                f"wz = {row['wz']}", f"pico = {row['pico']}"]
    for instance in sorted(instances, key=lambda r: r["function"]):
        out += ["", "[[instance]]", f"function = {toml_string(instance['function'])}",
                f"excess = {instance['excess']}", f"bodies = {instance['bodies']}"]
    return "\n".join(out) + "\n"


def compose(tree: Tree) -> tuple[str | None, list[str]]:
    """The register's text from its files, and every way the files break their layout: the head
    holds a step, a reading, a row or the mark; a step file does not read, is not named by a step
    id, states an `id` or holds a table; a reading's file does not read or is not as --refresh
    writes it. A file that breaks it is left out of the text. None where the head is not there or
    does not read."""
    head = tree.read(REGISTER)
    if head is None:
        return None, [f"{REGISTER.as_posix()} is not there"]
    try:
        tables = read_decl_toml(head)
    except ValueError as err:
        return None, [f"{REGISTER.as_posix()} does not read: {err}"]
    found = [f"{REGISTER.as_posix()}: a {kind} stands here; it is a file under "
             f"{(STEPS if kind == 'step' else READINGS).as_posix()}"
             for kind in ("step", "reading", "row", "instance") if kind in tables]
    if MARK in head:
        found.append(f"{REGISTER.as_posix()}: holds the mark; the readings are files under {READINGS.as_posix()}")
    parts = [head.rstrip("\n")]
    for name in tree.names(STEPS):
        label = (STEPS / name).as_posix()
        step = name.removesuffix(".toml")
        if step == name or not STEP_ID.fullmatch(step):
            found.append(f"{label}: a step's file is <id>.toml, its id letters, digits, `.`, `_` and `-`")
            continue
        text = tree.read(STEPS / name) or ""
        try:
            keys = read_decl_toml(text)
        except ValueError as err:
            found.append(f"{label}: does not read: {err}")
            continue
        if "id" in keys:
            found.append(f"{label}: states an `id`; a step's id is its file's name")
            continue
        tabled = sorted(k for k, v in keys.items()
                        if isinstance(v, dict) or (isinstance(v, list) and any(isinstance(x, dict) for x in v)))
        if tabled:
            found.append(f"{label}: holds the table {', '.join(tabled)}; a step's file is its keys alone")
            continue
        parts.append(f"[[step]]\nid = {toml_string(step)}\n{text.strip()}")
    readings: list[dict] = []
    rows: list[dict] = []
    instances: list[dict] = []
    for name in tree.names(READINGS):
        label = (READINGS / name).as_posix()
        case = name.removesuffix(".toml")
        if case == name:
            found.append(f"{label}: a reading's file is <case>.toml")
            continue
        text = tree.read(READINGS / name) or ""
        try:
            keys = read_decl_toml(text)
        except ValueError as err:
            found.append(f"{label}: does not read: {err}")
            continue
        own = keys.pop("row", [])
        copies = keys.pop("instance", [])
        reading = {"case": case, **keys}
        mine = [{"case": case, **row} for row in own if isinstance(row, dict)]
        mine_copies = [{"case": case, **row} for row in copies if isinstance(row, dict)]
        try:
            again = render_reading(reading, mine, mine_copies)
        except (KeyError, TypeError):
            again = None
        if text != again:
            found.append(f"{label}: is not as --refresh writes it: written by hand?")
            continue
        readings.append(reading)
        rows += mine
        instances += mine_copies
    return "\n\n".join(parts) + "\n\n" + render_records(readings, rows, instances), found


def split(text: str) -> tuple[str, dict[str, str], dict[str, str]]:
    """A register's text as its files: the head's text, each step's file by its id and each case's
    file by its case. A comment right above a table goes with that table, one among a step's keys
    with the step, and one that stands alone (a blank line after it) in the head. ValueError where a
    step states no id."""
    above, records = split_text(text)
    head: list[str] = []
    steps: dict[str, str] = {}
    current: list[str] = head
    step: list[str] | None = None
    step_id: str | None = None
    pending: list[str] = []

    def close() -> None:
        if step is not None:
            if step_id is None:
                raise ValueError(f"a step states no id: {' '.join(step)[:80]}")
            steps[step_id] = "\n".join(step).strip("\n") + "\n"

    for line in above.splitlines():
        match = HEADER.match(line)
        if match:
            close()
            if match.group(1) == "step":
                step, step_id = list(pending), None
                current = step
            else:
                step, step_id = None, None
                head.extend(pending + [line])
                current = head
            pending = []
        elif line.startswith("#"):
            pending.append(line)
        elif not line.strip():
            head.extend(pending)
            pending = []
            current.append(line)
        elif step is not None and step_id is None and re.match(r"id\s*=", line):
            current.extend(pending)
            pending = []
            step_id = read_decl_toml(line)["id"]
        else:
            current.extend(pending)
            pending = []
            current.append(line)
    close()
    head.extend(pending)
    readings = read_records(records, "reading") if MARK in records else []
    rows = read_records(records, "row") if MARK in records else []
    instances = read_records(records, "instance") if MARK in records else []
    stray = sorted({row["case"] for row in rows + instances} - {reading["case"] for reading in readings})
    if stray:
        raise ValueError(f"rows of a case with no reading: {', '.join(stray)}")
    cases = {r["case"]: render_reading(r, [row for row in rows if row["case"] == r["case"]],
                                       [i for i in instances if i["case"] == r["case"]]) for r in readings}
    return re.sub(r"\n{3,}", "\n\n", "\n".join(head)).strip("\n") + "\n", steps, cases


def write_files(root: pathlib.Path, directory: pathlib.Path, files: dict[str, str]) -> None:
    """The files of 'directory' under 'root' made exactly 'files' (name without .toml to text)."""
    place = root / directory
    place.mkdir(parents=True, exist_ok=True)
    for old in place.glob("*.toml"):
        if old.stem not in files:
            old.unlink()
    for name, text in files.items():
        with open(place / f"{name}.toml", "w", encoding="utf-8", newline="\n") as out:
            out.write(text)


def write_register(root: pathlib.Path, text: str) -> None:
    """The register's text written as its files under 'root': the head, the steps and the readings."""
    head, steps, cases = split(text)
    (root / REGISTER).parent.mkdir(parents=True, exist_ok=True)
    with open(root / REGISTER, "w", encoding="utf-8", newline="\n") as out:
        out.write(head)
    write_files(root, STEPS, steps)
    write_files(root, READINGS, cases)


def check_tree(root: pathlib.Path, git: Git, reports: dict[str, dict] | None = None,
               branches_held: bool = False) -> tuple[list[str], list[str]]:
    """`check` of the register the checkout at 'root' holds, with what its files' layout breaks."""
    text, found = compose(disk(root))
    if text is None:
        return found, []
    more, notes = check(text, root, git, reports, branches_held)
    return found + more, notes


LANDED_KEYS = {"step": str, "change": str, "commit": str, "unmeasured": str}
PENDING_KEYS = LANDED_KEYS
#: What a record must hold; the other keys are of a step filed late ("Landing" of the module doc).
PENDING_REQUIRED = ("step", "change")


def render_landed(rows: list[dict]) -> str:
    """deploy/size-steps/landed.toml as the filing writes it: its head, then each row in the order
    it was filed."""
    out = [LANDED_HEAD.rstrip("\n")]
    for row in rows:
        out += ["", "[[landed]]", f"step = {toml_string(row['step'])}",
                f"change = {toml_string(row['change'])}"]
        if "commit" in row:
            out.append(f"commit = {toml_string(row['commit'])}")
        if "unmeasured" in row:
            out.append(f"unmeasured = {toml_string(row['unmeasured'])}")
    return "\n".join(out) + "\n"


def entry_problems(label: str, entry: dict, keys: dict, required: tuple) -> list[str]:
    found = [f"{label}: `{key}` is missing" for key in required if key not in entry]
    for key, value in entry.items():
        if key not in keys:
            found.append(f"{label}: `{key}` is no key of it")
        elif not isinstance(value, keys[key]):
            found.append(f"{label}: `{key}` is not a {keys[key].__name__}")
    if isinstance(entry.get("change"), str) and not CHANGE_ID.fullmatch(entry["change"]):
        found.append(f"{label}: change {entry['change']!r} is no Change-Id (`I` and 40 hex digits)")
    return found


def read_landed(root: pathlib.Path) -> tuple[list[dict], list[str]]:
    """The landed rows under 'root', and every way the file breaks the shape the filing writes."""
    path = root / LANDED
    if not path.is_file():
        return [], []
    text = path.read_text(encoding="utf-8")
    try:
        tables = read_decl_toml(text)
    except ValueError as err:
        return [], [f"{LANDED}: does not read: {err}"]
    found = [f"{LANDED}: `{kind}` is no table of it" for kind in tables if kind != "landed"]
    rows = tables.get("landed", [])
    for at, row in enumerate(rows):
        found += entry_problems(f"{LANDED} row {at + 1}", row, LANDED_KEYS, ("step", "change"))
    if not found and text != render_landed(rows):
        found.append(f"{LANDED}: not as the filing writes it: written by hand?")
    return (rows if not found else []), found


def read_pending(root: pathlib.Path) -> tuple[list[tuple[pathlib.Path, dict]], list[str]]:
    """The pending records under 'root', each with its path, and every way one breaks its shape."""
    records: list[tuple[pathlib.Path, dict]] = []
    found: list[str] = []
    for path in sorted((root / PENDING).glob("*.toml")):
        label = path.relative_to(root).as_posix()
        try:
            record = read_decl_toml(path.read_text(encoding="utf-8"))
        except ValueError as err:
            found.append(f"{label}: does not read: {err}")
            continue
        problems = entry_problems(label, record, PENDING_KEYS, PENDING_REQUIRED)
        found += problems
        if not problems:
            records.append((path, record))
    return records, found


def file_landed(root: pathlib.Path) -> list[str]:
    """File the pending records under 'root' as landed rows and delete them, as the landing's derive
    does: what is refused, and nothing written then; else nothing. A record of no step of the
    register, of a step already landed, or twice for one step is refused. The filing reads the
    register, the records and the landed rows, nothing of the history."""
    records, found = read_pending(root)
    if not records and not found:
        return []
    text, problems = compose(disk(root))
    found += problems
    register, problems = parse(text) if text is not None else (None, [])
    found += problems
    rows, problems = read_landed(root)
    found += problems
    if register is None or found:
        return found
    steps = {s["id"] for s in register.all("step")}
    landed = {r["step"] for r in rows}
    for path, record in records:
        label = path.relative_to(root).as_posix()
        if record["step"] not in steps:
            found.append(f"{label}: `{record['step']}` is no step of the register")
        elif record["step"] in landed:
            found.append(f"{label}: step `{record['step']}` is landed already")
        landed.add(record["step"])
    if found:
        return found
    rows += [{key: r[key] for key in LANDED_KEYS if key in r} for _, r in records]
    (root / LANDED).parent.mkdir(parents=True, exist_ok=True)
    with open(root / LANDED, "w", encoding="utf-8", newline="\n") as out:
        out.write(render_landed(rows))
    for path, _ in records:
        path.unlink()
    return []


def ledger_keys(root: pathlib.Path) -> tuple[list[str], list[str]]:
    data = json.loads((root / LEDGER).read_text(encoding="utf-8"))
    return list(data["cases"]), [area["id"] for area in data["areas"]]


def family_of(families: list[dict], side: str, area: str, name: str) -> str:
    """The family a body of one side in one area is given (the module doc)."""
    import size_ledger_gate as ledger  # noqa: PLC0415 -- the view's derive reads no ledger module
    if side == "wz":
        name = ledger.generic_key(name)
    for family in families:
        if area not in family["areas"]:
            continue
        if any(re.search(pattern, name) for pattern in family[side]):
            return family["id"]
    return REST


def rows_of(families: list[dict], report: dict) -> dict[tuple[str, str], list[int]]:
    """A case's cells from its explain report: (area, family) to the wz and zenoh-pico bytes."""
    import size_ledger_gate as ledger  # noqa: PLC0415 -- the view's derive reads no ledger module
    cells: dict[tuple[str, str], list[int]] = {}
    for area, sides in report["areas"].items():
        # The report explains the bytes no owner placed as two areas of its own; the ledger holds
        # them to its own bound, and a row is a cell of one of its areas.
        if area in (ledger.UNCLASSIFIED_AREA, ledger.UNATTRIBUTED_AREA):
            continue
        for index, side in enumerate(SIDES):
            for body in sides[side]["symbols"]:
                key = (area, family_of(families, side, area, body["name"]))
                cells.setdefault(key, [0, 0])[index] += body["bytes"]
    return cells


def instances_of(report: dict) -> dict[str, tuple[int, int]]:
    """A case's instance rows from its explain report: each generic function whose copies hold
    INSTANCE_FLOOR bytes or more past the largest copy of each area, to that excess and the most
    copies an area holds."""
    import size_ledger_gate as ledger  # noqa: PLC0415 -- the view's derive reads no ledger module
    held: dict[str, list[int]] = {}
    for area, sides in report["areas"].items():
        if area in (ledger.UNCLASSIFIED_AREA, ledger.UNATTRIBUTED_AREA):
            continue
        for generic in sides["wz"].get("generics", []):
            cell = held.setdefault(generic["function"], [0, 0])
            cell[0] += generic["bytes"] - generic["largest"]
            cell[1] = max(cell[1], generic["bodies"])
    return {name: (excess, bodies) for name, (excess, bodies) in held.items() if excess >= INSTANCE_FLOOR}


def toml_string(value: str) -> str:
    return json.dumps(value, ensure_ascii=False)


def render_records(readings: list[dict], rows: list[dict], instances: list[dict] | tuple = ()) -> str:
    """The text below the mark: the readings by case, the rows by case, area and family, and the
    instance rows by case and function."""
    out = [MARK, ""]
    for reading in sorted(readings, key=lambda r: r["case"]):
        out.append("[[reading]]")
        for key in REQUIRED["reading"]:
            out.append(f"{key} = {toml_string(reading[key])}")
        out.append("")
    for row in sorted(rows, key=lambda r: (r["case"], r["area"], r["family"])):
        out.append("[[row]]")
        out.append(f"case = {toml_string(row['case'])}")
        out.append(f"area = {toml_string(row['area'])}")
        out.append(f"family = {toml_string(row['family'])}")
        out.append(f"wz = {row['wz']}")
        out.append(f"pico = {row['pico']}")
        out.append("")
    for instance in sorted(instances, key=lambda r: (r["case"], r["function"])):
        out.append("[[instance]]")
        out.append(f"case = {toml_string(instance['case'])}")
        out.append(f"function = {toml_string(instance['function'])}")
        out.append(f"excess = {instance['excess']}")
        out.append(f"bodies = {instance['bodies']}")
        out.append("")
    return "\n".join(out).rstrip("\n") + "\n"


def split_text(text: str) -> tuple[str, str]:
    """The hand-written part and the written part of the register's text."""
    head, mark, tail = text.partition(MARK)
    return head, mark + tail


def refresh(text: str, reports: dict[str, dict], commit: str) -> str:
    """The register with the readings and rows of the cases `reports` holds taken from them, the
    other cases' kept as they were."""
    register, found = parse(text)
    if register is None:
        raise ValueError("; ".join(found))
    families = register.all("family")
    readings = [r for r in register.all("reading") if r["case"] not in reports]
    rows = [r for r in register.all("row") if r["case"] not in reports]
    instances = [r for r in register.all("instance") if r["case"] not in reports]
    for case, report in reports.items():
        readings.append({"case": case, "commit": commit, "date": report["date"],
                         "pin": report["pin"]})
        for (area, family), (wz, pico) in sorted(rows_of(families, report).items()):
            rows.append({"case": case, "area": area, "family": family, "wz": wz, "pico": pico})
        for function, (excess, bodies) in sorted(instances_of(report).items()):
            instances.append({"case": case, "function": function, "excess": excess, "bodies": bodies})
    head, _ = split_text(text)
    return head.rstrip("\n") + "\n\n" + render_records(readings, rows, instances)


def reach(step: dict, case: str, family: str) -> bool:
    return family in step["families"] and ("*" in step["cases"] or case in step["cases"])


def landed_steps(rows: list[dict]) -> set[str]:
    return {row["step"] for row in rows}


def state_of(step: dict, landed: set[str]) -> str | None:
    """A step's status: landed where the landing filed it, else the one it states."""
    return "landed" if step["id"] in landed else step.get("status")


def image_of(key: str) -> str:
    """The verdict's image a `measured` key names: itself, or the image built as that case, or the
    case."""
    return next((image for image, case in VERDICT_IMAGES.items() if case == key), key)


def measured_problems(label: str, step: dict, cases: list[str]) -> list[str]:
    """What a step's `measured` breaks: each is `<image>=+-bytes` of an image of the verdict
    (`VERDICT_IMAGES`), or `<case>=+-bytes` of a case of the ledger the step names, and no image
    is measured twice, under one name or under its image's and its case's."""
    found = []
    named: dict[str, str] = {}
    for measured in step.get("measured", []):
        match = MEASURED.fullmatch(measured)
        if not match:
            found.append(f"{label}: measured {measured!r} is not `<image or case>=<+ or -><bytes>`")
            continue
        key = match.group(1)
        if image_of(key) not in VERDICT_IMAGES and (key not in cases or ("*" not in step["cases"]
                                                                         and key not in step["cases"])):
            found.append(f"{label}: measured on `{key}`, no image of the verdict "
                         f"({', '.join(VERDICT_IMAGES)}) and no case of the ledger it names")
            continue
        image = image_of(key)
        if image in named:
            found.append(f"{label}: measured `{named[image]}` and `{key}`, one image twice")
        named[image] = key
    return found


def measured_cells(step: dict) -> tuple[dict[str, str], list[str]]:
    """A step's `measured` as the view shows it: the change of each image of the verdict, by its
    name, and the measurements of the other cases of the ledger as they are written."""
    images: dict[str, str] = {}
    other: list[str] = []
    for measured in step.get("measured", []):
        match = MEASURED.fullmatch(measured)
        image = image_of(match.group(1)) if match else None
        if image in VERDICT_IMAGES:
            images[image] = match.group(2)
        else:
            other.append(measured)
    return images, other


def landing_measurements(steps: list[dict], rows: list[dict], records: dict[str, dict],
                         cells: Callable[[dict], dict[str, str]]) -> tuple[list[str], list[str]]:
    """Each landed step's measurement as `--measured` says it, from the record of the landing that
    brought its change ('records', by Change-Id; 'cells' gives a record's images), and what it
    refuses: a step file that states a measurement its landing's record also gives."""
    by_id = {step["id"]: step for step in steps}
    lines: list[str] = []
    found: list[str] = []
    for row in rows:
        step = by_id.get(row["step"])
        if step is None:
            continue
        label = f"step `{row['step']}`"
        rec = records.get(row["change"])
        stated = step.get("measured")
        if rec is not None:
            got = cells(rec)
            lines.append(f"{label}: landing {rec['landing'][:12]}: "
                         + ", ".join(f"{image}={got.get(image, 'not read')}" for image in VERDICT_IMAGES))
            if stated:
                found.append(f"{label}: states `measured` and the record of landing {rec['landing'][:12]} "
                             "measures it: the record is its measurement, and a step file states one only "
                             "for a step that landed before the records")
        elif "unmeasured" in row:
            lines.append(f"{label}: filed late, measured with others: {row['unmeasured']}")
        elif stated:
            lines.append(f"{label}: as its step file states, landed before the records: {', '.join(stated)}")
        else:
            lines.append(f"{label}: not read: this clone's store holds no record of the landing that brought "
                         f"{row['change'][:12]} (postsubmit keeps one once it judges a tip that holds it)")
    return lines, found


def verdict_images_of(script: str) -> list[str]:
    """The images the text of scripts/size-verdict.sh judges: the keys of its `ACTION`."""
    match = re.search(r"^declare -A ACTION=\((.*)\)$", script, re.M)
    return re.findall(r"\[([a-z]+)\]=", match.group(1)) if match else []


def reason_problems(label: str, entry: dict) -> list[str]:
    """What an `unmeasured` of a row or a record breaks: only a step filed late gives it, with a
    reason."""
    if "unmeasured" not in entry:
        return []
    found = []
    if "commit" not in entry:
        found.append(f"{label}: says why nothing was measured and names no `commit`: only a step filed "
                     "after its change landed does, and one filed as it lands is measured")
    if not entry["unmeasured"].strip():
        found.append(f"{label}: `unmeasured` says no reason")
    return found


def late_problems(label: str, entry: dict, git: Git, notes: list[str]) -> list[str]:
    """What the commit a row or a record names breaks: main holds it, and it carries the change."""
    if "commit" not in entry:
        return []
    commit = entry["commit"]
    if not git.landed(commit):
        return [f"{label}: commit {commit} is not in this tree's history"]
    on_main = git.on_main(commit)
    if on_main is None:
        note = "no main was named: no commit a landed step names was asked of main"
        if note not in notes:
            notes.append(note)
    elif not on_main:
        return [f"{label}: commit {commit} is not on main: a step is filed late only once its change "
                "landed"]
    if git.change_of(commit) != entry["change"]:
        return [f"{label}: commit {commit} carries another change than {entry['change']}"]
    return []


def unfiled_problems(steps: list[dict], filed: set[str], held: dict[str, str],
                     main: dict[str, str] | None) -> list[str]:
    """The steps whose `change` the history 'held' carries and that 'filed', the steps of the landed
    rows and the pending records, does not name."""
    found = []
    for step in steps:
        change = step.get("change")
        if change not in held or step["id"] in filed or step.get("status") in ("folded", "withdrawn"):
            continue
        record = f'step = "{step["id"]}", change = "{change}"'
        if main is not None and change in main:
            record += f', commit = "{main[change][:10]}"'
        found.append(f"step `{step['id']}`: its change {change} is in commit {held[change][:10]} of this "
                     f"history and nothing files the step: commit {PENDING.as_posix()}/{step['id']}.toml "
                     f"({record})")
    return found


def stray_documents(documents: list[str], files: list[str]) -> list[str]:
    """The files of 'files' that no document of 'documents' names, the view aside: what a tree or
    an item may not hold under `docs/size/`."""
    return [f"{path} is under {DOCS.as_posix()}/ and no document of the register"
            for path in files if path != VIEW.as_posix() and path not in documents]


def landing_problems(rows: list[dict], records: list[tuple[pathlib.Path, dict]], step_ids: list[str],
                     git: Git, shallow: bool, notes: list[str]) -> list[str]:
    """What the landed rows and the pending records break ("Landing" of the module doc): each names a
    step of the register, a step lands once, and the history holds what was filed and nothing main
    holds unfiled."""
    found: list[str] = []
    landed: set[str] = set()
    for row in rows:
        label = f"{LANDED}: step `{row['step']}`"
        if row["step"] not in step_ids:
            found.append(f"{label}: no step of the register")
        if row["step"] in landed:
            found.append(f"{label}: landed twice")
        landed.add(row["step"])
        found += reason_problems(label, row)
    for path, record in records:
        label = f"{PENDING.as_posix()}/{path.name}"
        if record["step"] not in step_ids:
            found.append(f"{label}: `{record['step']}` is no step of the register")
        elif record["step"] in landed:
            found.append(f"{label}: step `{record['step']}` is landed already")
        found += reason_problems(label, record)
    if shallow or not (rows or records):
        return found
    head = git.head_changes()
    for row in rows:
        label = f"{LANDED}: step `{row['step']}`"
        if row["change"] not in head:
            found.append(f"{label}: its change {row['change']} is in no commit of this tree's history")
        found += late_problems(label, row, git, notes)
    if records:
        main = git.main_changes()
        if main is None:
            notes.append("no main was named: no pending record was asked whether main holds its change")
        for path, record in records:
            label = f"{PENDING.as_posix()}/{path.name}"
            if record["change"] not in head:
                found.append(f"{label}: its change {record['change']} is in no commit of this tree's "
                             "history, so the item does not carry it")
            if "commit" in record:
                found += late_problems(label, record, git, notes)
            elif main is not None and record["change"] in main:
                found.append(f"{label}: its change {record['change']} is on main and the landing did "
                             f"not file it: a record that names the commit that landed it "
                             f"({main[record['change']][:10]}) files it late")
    return found


def check(text: str, root: pathlib.Path, git: Git,
          reports: dict[str, dict] | None = None,
          branches_held: bool = False) -> tuple[list[str], list[str]]:
    """Every rule of the module doc on a register's text: what is refused, and what could not be
    asked of this clone."""
    import size_ledger_gate as ledger  # noqa: PLC0415 -- the view's derive reads no ledger module
    register, found = parse(text)
    if register is None:
        return found, []
    notes: list[str] = []
    cases, areas = ledger_keys(root)
    families = register.all("family")
    family_ids = [f["id"] for f in families]
    steps = register.all("step")
    step_ids = [s["id"] for s in steps]

    for kind, ids in (("family", family_ids), ("step", step_ids)):
        for name in sorted({i for i in ids if ids.count(i) > 1}):
            found.append(f"{kind} `{name}` is there twice")
    if not families or families[-1]["id"] != REST or families[-1]["wz"] or families[-1]["pico"] \
            or sorted(families[-1]["areas"]) != sorted(areas):
        found.append(f"the last family is `{REST}`, with no patterns and every area of the ledger")
    for family in families:
        if family["kind"] not in KINDS:
            found.append(f"family `{family['id']}`: kind `{family['kind']}` is none of {', '.join(KINDS)}")
        for area in family["areas"]:
            if area not in areas:
                found.append(f"family `{family['id']}`: `{area}` is no area of the ledger")
        for side in SIDES:
            for pattern in family[side]:
                try:
                    re.compile(pattern)
                except re.error as err:
                    found.append(f"family `{family['id']}`: {side} pattern {pattern!r}: {err}")

    head, records = split_text(text)
    if MARK not in text:
        found.append("the register has no mark before its readings and rows")
    else:
        again = render_records(read_records(records, "reading"), read_records(records, "row"),
                               read_records(records, "instance"))
        if records.rstrip("\n") + "\n" != again:
            found.append("the readings and rows are not as --refresh writes them: written by hand?")
        if any(kind in read_decl_toml(head) for kind in ("reading", "row", "instance")):
            found.append("a reading or a row stands above the mark")

    read_cases = {r["case"] for r in register.all("reading")}
    for reading in register.all("reading"):
        if reading["case"] not in cases:
            found.append(f"reading of `{reading['case']}`: no case of the ledger")
    seen: set[tuple[str, str, str]] = set()
    for row in register.all("row"):
        key = (row["case"], row["area"], row["family"])
        label = "/".join(key)
        if key in seen:
            found.append(f"row {label} is there twice")
        seen.add(key)
        if row["case"] not in read_cases:
            found.append(f"row {label}: its case has no reading")
        if row["area"] not in areas:
            found.append(f"row {label}: no area of the ledger")
        if row["family"] not in family_ids:
            found.append(f"row {label}: no family of the register")
    copies_seen: set[tuple[str, str]] = set()
    for instance in register.all("instance"):
        key = (instance["case"], instance["function"])
        label = "/".join(key)
        if key in copies_seen:
            found.append(f"instance {label} is there twice")
        copies_seen.add(key)
        if instance["case"] not in read_cases:
            found.append(f"instance {label}: its case has no reading")
    generics = register.all("generic")
    owned: dict[tuple[str, str], int] = {}
    for at, generic in enumerate(generics):
        label = f"generic {at + 1} ({generic['function']})"
        if not generic["function"].strip():
            found.append(f"{label}: names no function")
        for case in generic["cases"]:
            if case != "*" and case not in cases:
                found.append(f"{label}: `{case}` is no case of the ledger")
        for case in cases if "*" in generic["cases"] else set(generic["cases"]) & set(cases):
            owned[(case, generic["function"])] = owned.get((case, generic["function"]), 0) + 1
        if not generic.get("steps") and "reason" not in generic:
            found.append(f"{label}: names neither the steps that make it one body nor a reason")
        for step in generic.get("steps", []):
            if step not in step_ids:
                found.append(f"{label}: step `{step}` is no step of the register")
        if "reason" in generic and not generic["reason"].strip():
            found.append(f"{label}: an empty reason")
    for (case, function), count in sorted(owned.items()):
        if count > 1:
            found.append(f"generic {function}: owned twice in `{case}`")

    status_known = True
    shallow = git.shallow()
    branches = git.branches()
    if shallow:
        notes.append("this clone is shallow: no commit a step names was looked for")
    if branches is None:
        notes.append("this clone holds no branches: no branch a step names was looked for")
    rows, problems = read_landed(root)
    found += problems
    records, problems = read_pending(root)
    found += problems
    # Judged as the filing of the records leaves it: a tree that passes with its records pending
    # passes once the landing files them.
    filed = rows + [record for _, record in records]
    landed = landed_steps(filed)
    unmeasured = {row["step"] for row in filed if "unmeasured" in row}
    found += landing_problems(rows, records, step_ids, git, shallow, notes)
    if not shallow and any("change" in step for step in steps):
        found += unfiled_problems(steps, landed, git.head_changes(), git.main_changes())
    for step in steps:
        label = f"step `{step['id']}`"
        stated = step.get("status")
        if not STEP_ID.fullmatch(step["id"]):
            found.append(f"{label}: an id is letters, digits, `.`, `_` and `-`")
        if stated == "landed":
            found.append(f"{label}: states it landed: a step lands by its row in {LANDED}, which the "
                         "landing files, never by its own status")
        elif stated is None and step["id"] not in landed:
            found.append(f"{label}: states no status and has no row in {LANDED}")
        elif stated is not None and stated not in STATED:
            found.append(f"{label}: status `{stated}` is none of {', '.join(STATED)}")
            status_known = False
        if step["id"] in landed and stated in ("folded", "withdrawn"):
            found.append(f"{label}: is {stated} and has a row in {LANDED}")
        for family in step["families"]:
            if family not in family_ids:
                found.append(f"{label}: `{family}` is no family of the register")
        for case in step["cases"]:
            if case != "*" and case not in cases:
                found.append(f"{label}: `{case}` is no case of the ledger")
        for other in step.get("after", []):
            if other not in step_ids or other == step["id"]:
                found.append(f"{label}: follows `{other}`, no other step of the register")
        if stated == "folded" and not step.get("into"):
            found.append(f"{label}: folded into no step")
        if stated != "folded" and "into" in step:
            found.append(f"{label}: names what it went into and is not folded")
        if "reason" in step:
            if stated != "withdrawn":
                found.append(f"{label}: gives a reason and is not withdrawn")
            elif not step["reason"].strip():
                found.append(f"{label}: withdrawn with an empty reason")
        for other in step.get("into", []):
            if other not in step_ids or other == step["id"]:
                found.append(f"{label}: folded into `{other}`, no other step of the register")
        design = root / step["design"]
        if not step["design"].startswith(f"{DESIGNS.as_posix()}/") or not design.is_file():
            found.append(f"{label}: design {step['design']} is no file under {DESIGNS.as_posix()}/")
        elif "section" in step:
            heading = re.compile(rf"^#{{1,6}}\s+(?:§\s*)?{re.escape(step['section'])}(?=[.:\s]|$)", re.M)
            if not heading.search(design.read_text(encoding="utf-8")):
                found.append(f"{label}: {step['design']} has no section {step['section']}")
        estimate = step.get("estimate")
        if estimate is not None and (len(estimate) != 2 or not all(isinstance(x, int) for x in estimate)
                                     or estimate[0] > estimate[1]):
            found.append(f"{label}: an estimate is two integers, the low first")
        if step.get("measured") and step["id"] in unmeasured:
            found.append(f"{label}: measured, and its landed row says nothing was")
        if "change" in step and not CHANGE_ID.fullmatch(step["change"]):
            found.append(f"{label}: change {step['change']!r} is no Change-Id (`I` and 40 hex digits)")
        if stated == "branch" and step["id"] not in landed:
            if "change" not in step:
                found.append(f"{label}: on a branch and names no `change`, the Change-Id of the commit "
                             "that carries it: without it no check can tell the day it lands")
            if "branch" not in step:
                found.append(f"{label}: on a branch it does not name")
            elif branches is not None and step["branch"] not in branches:
                if branches_held:
                    found.append(f"{label}: branch {step['branch']} is not in this clone")
                else:
                    notes.append(f"{label}: branch {step['branch']} is not in this clone, which may not "
                                 "hold the lanes' branches (--branches judges it)")
        found += measured_problems(label, step, cases)

    for accept in register.all("accept"):
        if (accept["case"], accept["area"], accept["family"]) not in seen:
            found.append(f"accept {accept['case']}/{accept['area']}/{accept['family']}: no such row")
        if not accept["reason"].strip():
            found.append(f"accept {accept['case']}/{accept['area']}/{accept['family']}: no reason")
    accepted = {(a["case"], a["area"], a["family"]) for a in register.all("accept")}
    if status_known:
        live = [s for s in steps if state_of(s, landed) in LIVE]
        for row in register.all("row"):
            key = (row["case"], row["area"], row["family"])
            if row["wz"] > row["pico"] and key not in accepted \
                    and not any(reach(s, row["case"], row["family"]) for s in live):
                found.append(f"row {'/'.join(key)} loses ({row['wz']} B against {row['pico']} B) and "
                             "no step to land reaches it, nor is it accepted")
        live_ids = {s["id"] for s in live}
        for instance in register.all("instance"):
            if instance["excess"] < INSTANCE_FLOOR:
                continue
            owners = [g for g in generics if g["function"] == instance["function"]
                      and ("*" in g["cases"] or instance["case"] in g["cases"])]
            label = f"instance {instance['case']}/{instance['function']}"
            if not owners:
                found.append(f"{label}: {instance['excess']} B past its largest copy, over "
                             f"{instance['bodies']} copies, and no generic of the register owns it")
            elif not any("reason" in g or set(g.get("steps", [])) & live_ids for g in owners):
                found.append(f"{label}: {instance['excess']} B past its largest copy, and no step "
                             f"that owns it ({', '.join(s for g in owners for s in g.get('steps', []))}) "
                             "is still to land")
        for first_at, first in enumerate(live):
            for second in live[first_at + 1:]:
                if first["id"] in second.get("after", []) or second["id"] in first.get("after", []):
                    continue
                shared = sorted(set(first.get("deletes", [])) & set(second.get("deletes", [])))
                common = [f for f in first["families"] if f in second["families"]]
                cases_met = "*" in first["cases"] or "*" in second["cases"] \
                    or set(first["cases"]) & set(second["cases"])
                if shared and common and cases_met:
                    found.append(f"steps `{first['id']}` and `{second['id']}` both delete "
                                 f"{', '.join(shared)} of {', '.join(common)}: one follows the other "
                                 "(`after`) or the body is one step's")

    documents = register.all("document")
    paths = [d["path"] for d in documents]
    for path in sorted({p for p in paths if paths.count(p) > 1}):
        found.append(f"document {path} is there twice")
    for document in documents:
        if not document["path"].startswith(f"{DOCS.as_posix()}/") or not (root / document["path"]).is_file():
            found.append(f"document {document['path']} is no file under {DOCS.as_posix()}/")
        for old in document.get("replaces", []):
            if (root / old).exists():
                found.append(f"document {document['path']} replaces {old}, which is still there")
    on_disk = sorted(p.relative_to(root).as_posix() for p in (root / DOCS).rglob("*")
                     if p.is_file()) if (root / DOCS).is_dir() else []
    found += stray_documents(paths, on_disk)

    if reports is not None:
        for case, report in sorted(reports.items()):
            if report.get("schema") != ledger.EXPLAIN_SCHEMA:
                found.append(f"explain report of {case}: schema {report.get('schema')}, the ledger "
                             f"writes {ledger.EXPLAIN_SCHEMA}")
                continue
            want = {k: v for k, v in rows_of(families, report).items()}
            have = {(r["area"], r["family"]): [r["wz"], r["pico"]]
                    for r in register.all("row") if r["case"] == case}
            if want != have:
                moved = sorted(set(want) ^ set(have) | {k for k in want if k in have and want[k] != have[k]})
                found.append(f"rows of {case} are not its explain report's (at {', '.join('/'.join(k) for k in moved[:6])}"
                             f"{', ...' if len(moved) > 6 else ''}): --refresh")
            want_copies = instances_of(report)
            have_copies = {r["function"]: (r["excess"], r["bodies"])
                           for r in register.all("instance") if r["case"] == case}
            if want_copies != have_copies:
                moved_copies = sorted(set(want_copies) ^ set(have_copies)
                                      | {k for k in want_copies if want_copies[k] != have_copies.get(k)})
                found.append(f"instance rows of {case} are not its explain report's (at "
                             f"{', '.join(moved_copies[:4])}{', ...' if len(moved_copies) > 4 else ''}): "
                             "--refresh")
            reading = next((r for r in register.all("reading") if r["case"] == case), None)
            if reading is not None and reading["pin"] != report["pin"]:
                found.append(f"reading of {case}: pin {reading['pin']}, the report's {report['pin']}")

    return found, notes


#: What `check` reads of a tree beside the designs and the replaced paths its register names.
CHECKED = (REGISTER, STEPS, READINGS, LEDGER, LANDED, PENDING, DOCS)


def laid_at(root: pathlib.Path, rev: str, place: pathlib.Path, paths: list[str]) -> bool:
    """Each of 'paths' the commit 'rev' holds, with what is under it, written under 'place'; False where git
    cannot answer. In one call: the register is hundreds of files, and a call of git for each took a check
    half of its time."""
    held = Git(root)._run("ls-tree", "--name-only", rev, "--", *paths) if paths else None
    if held is None:
        return True
    if held.returncode != 0:
        return False
    present = held.stdout.splitlines()
    if not present:
        return True
    done = subprocess.run(["git", "-C", str(root), "archive", "--format=tar", rev, "--", *present],
                          capture_output=True)
    if done.returncode != 0:
        return False
    with tarfile.open(fileobj=io.BytesIO(done.stdout)) as archive:
        archive.extractall(place, **({"filter": "data"} if hasattr(tarfile, "data_filter") else {}))
    return True


def tree_at(root: pathlib.Path, rev: str, place: pathlib.Path) -> bool:
    """The files `check` reads of the commit `rev`, written under `place`: those of `CHECKED` and
    each design and replaced path its register names, read off the commit's objects, so a commit no
    checkout holds (a merge made only to be judged) is judged as one would be; False where git
    cannot answer."""
    if not laid_at(root, rev, place, [p.as_posix() for p in CHECKED]):
        return False
    text, _ = compose(disk(place))
    register = parse(text)[0] if text is not None else None
    if register is None:
        return True
    named = {s["design"] for s in register.all("step") if isinstance(s.get("design"), str)}
    named |= {old for d in register.all("document") for old in d.get("replaces", []) if isinstance(old, str)}
    return laid_at(root, rev, place, sorted(path for path in named if not (place / path).exists()))


def check_at(root: pathlib.Path, rev: str, against: str | None = None) -> list[str] | None:
    """What `check` finds of the register the commit `rev` holds, its history the commit's, read
    off its objects (`tree_at`); with `against`, only what the same check of `against` does not
    find, so a finding the base already holds stops no item merged onto it, and `against` is the main
    a step filed late is asked of. None where git cannot answer. The landing's preflight asks it of the merge the queue would make of an item: a row
    and the change it names can land in two items, and neither item's own tree holds both."""
    histories: dict[str, dict[str, str] | None] = {}

    def judged(at: str) -> list[str] | None:
        with tempfile.TemporaryDirectory(prefix="wz-size-at-") as tmp:
            place = pathlib.Path(tmp)
            if not tree_at(root, at, place):
                return None
            return check_tree(place, Git(root, at, histories, against))[0]

    found = judged(rev)
    # The base is asked only of a finding, as the check of a whole register takes seconds.
    before = judged(against) if found and against is not None else []
    if found is None or before is None:
        return None
    return [finding for finding in found if finding not in before]


def unfiled(root: pathlib.Path, span: str) -> list[str] | None:
    """What an item's own commits, the range 'span' (BASE..HEAD), carry and HEAD files nowhere
    (`unfiled_problems`), and the files under `docs/size/` the range adds that no document of
    HEAD's register names (`stray_documents`), read off HEAD's objects and not the checkout; None
    where git cannot answer. A file the range does not add is BASE's and judged where it landed."""
    git = Git(root)
    base, dots, head = span.partition("..")
    held = git.changes(span) if base and dots and head else None
    added = git.added(span, DOCS) if held is not None else None
    if held is None or added is None or git.text_at(head, REGISTER) is None:
        return None
    with tempfile.TemporaryDirectory(prefix="wz-size-at-") as tmp:
        place = pathlib.Path(tmp)
        if not laid_at(root, head, place, [p.as_posix() for p in (REGISTER, STEPS, READINGS)]):
            return None
        text, found = compose(disk(place))
    register, problems = parse(text) if text is not None else (None, [])
    if register is None or found:
        return found + problems
    landed = git.text_at(head, LANDED) or ""
    records = [git.text_at(head, path) for path in git.files_at(head, PENDING) if path.suffix == ".toml"]
    try:
        filed = {row["step"] for row in read_decl_toml(landed).get("landed", [])}
        filed |= {read_decl_toml(record or "").get("step") for record in records}
    except ValueError as err:
        return [f"the records of {head} do not read: {err}"]
    return unfiled_problems(register.all("step"), filed, held, git.changes(base)) + stray_documents(
        [document["path"] for document in register.all("document")], added)


def read_records(records: str, kind: str) -> list[dict]:
    body = records.replace(MARK, "", 1)
    return read_decl_toml(body).get(kind, [])


def ratio(wz: int, pico: int) -> str:
    return f"{wz / pico:.2f}" if pico else "-"


def bytes_range(low: int, high: int) -> str:
    return f"{low:,}" if low == high else f"{low:,} to {high:,}"


def render_view(register: Register, landed_rows: list[dict] | tuple = ()) -> str:
    """docs/size/README.md: the register as tables, written from it and the rows of the steps that
    landed, and from nothing else."""
    steps = register.all("step")
    filed = {row["step"]: row for row in landed_rows}
    landed = set(filed)
    kinds = {f["id"]: f["kind"] for f in register.all("family")}
    accepted = {(a["case"], a["area"], a["family"]): a["reason"] for a in register.all("accept")}
    out = [
        "# Size work: the register's view",
        "",
        f"Written from `{REGISTER.as_posix()}`, the steps under `{STEPS.as_posix()}` and the readings under",
        f"`{READINGS.as_posix()}` on every landing by the landing's derive",
        "(`size_register_gate.py --write-view`, the action `size-view` of bx.toml): edit the register,",
        "never this file, and do not commit it. The rows are the explain reports' bytes of each family of",
        "work in each area of",
        "each case (wz against zenoh-pico); the steps are the ones their designs state. A landed step's",
        "images that read `record` are measured by the record of its landing, which",
        "`size_register_gate.py --measured` reads by the step's change.",
        "",
    ]
    readings = {r["case"]: r for r in register.all("reading")}
    for case in sorted(readings):
        reading = readings[case]
        rows = [r for r in register.all("row") if r["case"] == case]
        out += [f"## {case}", "",
                f"Read at `{reading['commit']}` on {reading['date']}, zenoh-pico `{reading['pin']}`.", ""]
        gap = sum(r["wz"] - r["pico"] for r in rows if r["wz"] > r["pico"])
        wz_total = sum(r["wz"] for r in rows)
        pico_total = sum(r["pico"] for r in rows)
        out += [f"The image: wz {wz_total:,} B against zenoh-pico {pico_total:,} B "
                f"({ratio(wz_total, pico_total)}); at 1.0 wz is {pico_total:,} B, "
                f"{wz_total - pico_total:,} B less.", ""]
        live = [s for s in steps if state_of(s, landed) in LIVE
                and ("*" in s["cases"] or case in s["cases"]) and "estimate" in s]
        low = sum(s["estimate"][0] for s in live)
        high = sum(s["estimate"][1] for s in live)
        out += [f"Over zenoh-pico in its losing cells: {gap:,} B. The steps still to land that name this "
                f"case estimate {bytes_range(low, high)} B.", "",
                "| area | family | kind | wz | pico | ratio | over | steps |",
                "|---|---|---|---:|---:|---:|---:|---|"]
        for row in sorted(rows, key=lambda r: (-(r["wz"] - r["pico"]), r["area"], r["family"])):
            key = (case, row["area"], row["family"])
            named = [f"{s['id']} ({state_of(s, landed)})" for s in steps if reach(s, case, row["family"])]
            if key in accepted:
                named.append("accepted")
            over = row["wz"] - row["pico"]
            out.append(f"| {row['area']} | {row['family']} | {kinds.get(row['family'], '?')} | "
                       f"{row['wz']:,} | {row['pico']:,} | {ratio(row['wz'], row['pico'])} | "
                       f"{over:,} | {', '.join(named) or '-'} |")
        out.append("")
    out += ["## Steps", "",
            f"| step | status | families | cases | estimate | {' | '.join(VERDICT_IMAGES)} | measured on a case "
            "| design | owner |",
            "|---|---|---|---|---:|" + "---:|" * len(VERDICT_IMAGES) + "---|---|---|"]
    order = {status: at for at, status in enumerate(STATUSES)}
    for step in sorted(steps, key=lambda s: (order.get(state_of(s, landed), 9), s["id"])):
        estimate = bytes_range(*step["estimate"]) if "estimate" in step else "-"
        where = step["design"].removeprefix(f"{DOCS.as_posix()}/")
        link = posixpath.relpath(step["design"], DOCS.as_posix())
        if "section" in step:
            where += f" {step['section']}"
        state = state_of(step, landed) or "-"
        if step["id"] in filed:
            row = filed[step["id"]]
            state += f" `{row['commit'] if 'commit' in row else row['change'][:12]}`"
        elif "branch" in step:
            state += f" `{step['branch']}`"
        elif "into" in step:
            state += f" into {', '.join(step['into'])}"
        if "reason" in step:
            state += f": {step['reason']}"
        images, other = measured_cells(step)
        if step["id"] in filed and not step.get("measured") and "unmeasured" not in filed[step["id"]]:
            images = dict.fromkeys(VERDICT_IMAGES, "record")
        out.append(f"| {step['id']}: {step['title']} | {state} | {', '.join(step['families'])} | "
                   f"{', '.join(step['cases'])} | {estimate} | "
                   + "".join(f"{images.get(image, '-')} | " for image in VERDICT_IMAGES)
                   + f"{', '.join(other) or '-'} | [{where}]({link}) | {step['owner']} |")
    copies = register.all("instance")
    if copies:
        out += ["", "## Generic copies", "",
                f"Each generic function whose copies hold {INSTANCE_FLOOR} B or more past the largest copy of each",
                "area, and the lane and steps that make them one body.", "",
                "| case | function | copies | excess | owner | steps |", "|---|---|---:|---:|---|---|"]
        for instance in sorted(copies, key=lambda r: (r["case"], -r["excess"], r["function"])):
            owners = [g for g in register.all("generic") if g["function"] == instance["function"]
                      and ("*" in g["cases"] or instance["case"] in g["cases"])]
            steps_named = [s for g in owners for s in g.get("steps", [])]
            if any("reason" in g for g in owners):
                steps_named.append("reason")
            out.append(f"| {instance['case']} | `{instance['function']}` | {instance['bodies']} | "
                       f"{instance['excess']:,} | {', '.join(g['owner'] for g in owners) or '-'} | "
                       f"{', '.join(steps_named) or '-'} |")
    out += ["", "## Documents", "", "| document | what it is | replaces |", "|---|---|---|"]
    for document in sorted(register.all("document"), key=lambda d: d["path"]):
        where = document["path"].removeprefix(f"{DOCS.as_posix()}/")
        out.append(f"| [{where}]({where}) | {document['about']} | "
                   f"{', '.join(document.get('replaces', [])) or '-'} |")
    return "\n".join(out) + "\n"


def write_view(root: pathlib.Path) -> list[str]:
    """Write the view of the register under 'root', as the landing's derive does (`--write-view`):
    what the register's shape refuses, and nothing written then; else nothing. The view is a
    function of the register and the landed rows alone, whatever the file held before."""
    text, found = compose(disk(root))
    register, problems = parse(text) if text is not None else (None, [])
    found += problems
    rows, problems = read_landed(root)
    found += problems
    if register is None or found:
        return found
    (root / VIEW).parent.mkdir(parents=True, exist_ok=True)
    with open(root / VIEW, "w", encoding="utf-8", newline="\n") as out:
        out.write(render_view(register, rows))
    return []


def load_reports(directory: pathlib.Path) -> dict[str, dict]:
    reports = {}
    for path in sorted(directory.glob("explain-*.json")):
        if path.name.endswith(".previous.json"):
            continue
        report = json.loads(path.read_text(encoding="utf-8"))
        reports[report["case"]] = report
    return reports


# ---------------------------------------------------------------------------------------------
# selftest
# ---------------------------------------------------------------------------------------------

FIXTURE_HEAD = """# a register of one family

[[family]]
id = "declare"
kind = "P"
areas = ["sessions"]
wz = ["declare"]
pico = ["_z_declare"]
about = "declarations"

[[family]]
id = "rest"
kind = "unread"
areas = ["sessions", "codec"]
wz = []
pico = []
about = "what no family names"

[[step]]
id = "S1"
title = "one declare"
design = "docs/size/steps/s1.md"
section = "2"
status = "not-started"
families = ["declare"]
cases = ["peer"]
owner = "size"
estimate = [100, 300]
deletes = ["Session::declare_row"]

[[generic]]
function = "a::Session::lend"
cases = ["*"]
owner = "size"
reason = "the owner ruled it"

[[document]]
path = "docs/size/steps/s1.md"
about = "the declare"
"""


def fixture_tree(base: pathlib.Path) -> pathlib.Path:
    (base / "deploy").mkdir(parents=True)
    (base / LEDGER).write_text(json.dumps({"cases": {"peer": {}, "client": {}},
                                            "areas": [{"id": "sessions", "title": "sessions"},
                                                      {"id": "codec", "title": "codec"}]}),
                             encoding="utf-8")
    (base / DOCS / "steps").mkdir(parents=True)
    (base / DOCS / "steps" / "s1.md").write_text("# S1\n\n## 2. The step\n", encoding="utf-8")
    (base / "docs" / "design").mkdir(parents=True)
    (base / "docs" / "design" / "lane.md").write_text("# a lane\n\n## 3. Steps\n", encoding="utf-8")
    return base


def fixture_report(declare_wz: int, lend_wz: int = 500) -> dict:
    import size_ledger_gate as ledger  # noqa: PLC0415 -- the view's derive reads no ledger module
    return {"schema": ledger.EXPLAIN_SCHEMA, "case": "peer", "pin": "abc", "date": "2026-12-10",
            "areas": {"sessions": {"wz": {"symbols": [
                {"name": "<a::Session<b::C>>::declare_row::<X>", "bytes": declare_wz},
                {"name": "a::other", "bytes": 50}],
                "generics": [{"function": "a::Session::lend", "bytes": lend_wz, "bodies": 3, "largest": 200},
                             {"function": "a::small", "bytes": 120, "bodies": 2, "largest": 60}]},
                "pico": {"symbols": [{"name": "_z_declare_subscriber", "bytes": 200},
                                     {"name": "_z_open", "bytes": 70}]}},
                "codec": {"wz": {"symbols": [{"name": "a::encode", "bytes": 30}],
                                 "generics": [{"function": "a::Session::lend", "bytes": 90, "bodies": 2,
                                               "largest": 50}]},
                          "pico": {"symbols": [{"name": "_z_encode", "bytes": 40}]}},
                ledger.UNCLASSIFIED_AREA: {"wz": {"symbols": [{"name": "a::stray", "bytes": 8}]},
                                           "pico": {"symbols": []}}}}


class NoGit(Git):
    """A clone that answers every question of history as the fixture says."""

    def __init__(self, landed: set[str] = frozenset(), branches: set[str] | None = None,
                 head: dict[str, str] | None = None, main: dict[str, str] | None = None,
                 carried: dict[str, str] | None = None, on_main: set[str] | None = frozenset()):
        super().__init__(pathlib.Path("."))
        self._landed = set(landed)
        self._branches = branches
        self._head = dict(head or {})
        self._main = main
        self._carried = dict(carried or {})
        self._on_main = on_main

    def head_changes(self) -> dict[str, str]:
        return self._head

    def main_changes(self) -> dict[str, str] | None:
        return self._main

    def change_of(self, sha: str) -> str:
        return self._carried.get(sha, "")

    def shallow(self) -> bool:
        return False

    def has_commit(self, sha: str) -> bool:
        return sha in self._landed or sha.startswith("c")

    def landed(self, sha: str) -> bool:
        return sha in self._landed

    def on_main(self, sha: str) -> bool | None:
        return None if self._on_main is None else sha in self._on_main

    def branches(self) -> set[str] | None:
        return self._branches


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        if not ok:
            failures.append(f"{name}: {detail}")

    with tempfile.TemporaryDirectory() as tmp:
        root = fixture_tree(pathlib.Path(tmp))
        change, other = "I" + "1" * 40, "I" + "2" * 40
        git = NoGit(landed={"aaa111"}, branches={"main", "lane-x"}, head={change: "aaa111"}, main={},
                    carried={"aaa111": change})
        text = refresh(FIXTURE_HEAD + "\n" + MARK + "\n", {"peer": fixture_report(400)}, "abc123")
        register, _ = parse(text)
        view = render_view(register)
        found, notes = check(text, root, git, {"peer": fixture_report(400)})
        expect("a whole register passes", found == [] and notes == [], found)
        expect("the rows are the report's, by family, and none of the bytes no owner placed",
               [(r["area"], r["family"], r["wz"], r["pico"]) for r in register.all("row")]
               == [("codec", "rest", 30, 40), ("sessions", "declare", 400, 200),
                   ("sessions", "rest", 50, 70)], register.all("row"))

        # The tree's own families, read as the derive reads them: a body is given by its own path, so
        # a type its generic arguments name (a link's body, the ip stack) gives it no family; and the
        # lease's pattern finds a lease, never the `lease` in a `release`.
        own_text, own_found = compose(disk(ROOT))
        own, own_problems = parse(own_text) if own_text is not None else (None, own_found)
        families = own.all("family") if own is not None else []
        expect("the tree's register reads", own is not None and not own_found and not own_problems,
               own_found + own_problems)
        runtime = ("wz_runtime_coop::runtime_impl::CoopRuntime<wz_runtime_posix::PosixClock, "
                   "wz_runtime_coop::link_body::LinkBody<wz_runtime_coop::erased_socket::StackSockets<"
                   "wz_runtime_posix::net::PosixUdpSocket>>, wz_runtime_coop::ip_stack::IpLinks<u8>>")
        given = {name: family_of(families, side, area, name) for side, area, name in (
            ("wz", "transport", f"<wz_session_core::transport_timers::TransportTimers>::read_due::<{runtime}>"),
            ("wz", "sessions", f"wz_session_core::drive::lease_deadlines::<{runtime}>"),
            ("wz", "transport", f"wz_session_core::drive::keepalive_deadlines::<{runtime}>"),
            ("pico", "transport", "_zp_unicast_lease_task_fn"))}
        # Red if a body's generic arguments were searched (links), or the lease's pattern lost a
        # lease written after an underscore or a path's separator.
        expect("a lease body is the lease's whatever types its generic arguments name",
               set(given.values()) == {"lease"}, given)
        released = {name: family_of(families, "wz", area, name) for area, name in (
            ("sessions", "wz_capi_pico::connectivity::release_listener"),
            ("driver", "wz_capi_pico::session::release_handle"),
            ("sessions", "wz_capi_pico::entity_handle::release_entity_handle"),
            ("transport", f"<wz_session_core::session_actions::SessionActionsBinding<{runtime}> as "
                          "wz_session_core::session_fsm_unicast::SessionFsmUnicastActions>::release_link"))}
        # Red if `lease` matched inside `release`: a handle's or a listener's release would be a lease.
        expect("a release is no lease", "lease" not in released.values(), released)

        def refused(name: str, changed: str, needle: str, reports: dict | None = None) -> None:
            found_now, _ = check(changed, root, git, reports)
            expect(name, any(needle in f for f in found_now), found_now)

        def tree_found(at: pathlib.Path) -> list[str]:
            found_at, _ = check_tree(at, git)
            return found_at

        def unwritten(at: pathlib.Path) -> None:
            (at / REGISTER).unlink()
            for directory in (STEPS, READINGS):
                for path in (at / directory).glob("*.toml"):
                    path.unlink()

        # The register as files: the text composes again from them, and every reader reads it.
        write_register(root, text)
        composed, layout = compose(disk(root))
        expect("the register written as files composes the text it was written from",
               layout == [] and composed is not None and parse(composed)[0] is not None
               and parse(composed)[0].tables == register.tables, layout)
        expect("each step is a file named by its id that states no id, the head holds none",
               sorted(p.name for p in (root / STEPS).iterdir()) == ["S1.toml"]
               and "id =" not in (root / STEPS / "S1.toml").read_text(encoding="utf-8")
               and "[[step]]" not in (root / REGISTER).read_text(encoding="utf-8")
               and MARK not in (root / REGISTER).read_text(encoding="utf-8"),
               sorted(p.name for p in (root / STEPS).iterdir()))
        expect("each case's reading is a file as --refresh writes it",
               sorted(p.name for p in (root / READINGS).iterdir()) == ["peer.toml"]
               and (root / READINGS / "peer.toml").read_text(encoding="utf-8").startswith(
                   READING_HEAD.format(case="peer")), sorted(p.name for p in (root / READINGS).iterdir()))
        expect("a register written as files passes --check", tree_found(root) == [], tree_found(root))
        commented = text.replace('[[step]]\nid = "S1"', '# why the step\n[[step]]\nid = "S1"\n# among its keys', 1)
        head_now, steps_now, _ = split(commented)
        expect("a comment above a step and among its keys goes with the step",
               steps_now["S1"].startswith("# why the step\n") and "# among its keys" in steps_now["S1"]
               and "why the step" not in head_now, steps_now)
        step_file = root / STEPS / "S1.toml"
        held_step = step_file.read_text(encoding="utf-8")

        def layout_refused(name: str, needle: str) -> None:
            _, said = compose(disk(root))
            expect(name, any(needle in f for f in said) and any(needle in f for f in tree_found(root)), said)

        step_file.write_text('id = "S1"\n' + held_step, encoding="utf-8")
        layout_refused("a step's file that states an id is refused", "states an `id`")
        step_file.write_text(held_step + '\n[[row]]\narea = "a"\n', encoding="utf-8")
        layout_refused("a step's file that holds a table is refused", "holds the table row")
        step_file.write_text(held_step, encoding="utf-8")
        (root / STEPS / "S2.txt").write_text(held_step, encoding="utf-8")
        layout_refused("a step's file not named <id>.toml is refused", "a step's file is <id>.toml")
        (root / STEPS / "S2.txt").unlink()
        held_head = (root / REGISTER).read_text(encoding="utf-8")
        (root / REGISTER).write_text(held_head + '\n[[step]]\nid = "S2"\ntitle = "x"\n', encoding="utf-8")
        layout_refused("a step in the head is refused", "a step stands here")
        (root / REGISTER).write_text(held_head + "\n" + MARK + "\n", encoding="utf-8")
        layout_refused("the mark in the head is refused", "holds the mark")
        (root / REGISTER).write_text(held_head, encoding="utf-8")
        reading_file = root / READINGS / "peer.toml"
        held_reading = reading_file.read_text(encoding="utf-8")
        reading_file.write_text(held_reading + "\n", encoding="utf-8")
        layout_refused("a reading's file not as --refresh writes it is refused", "not as --refresh writes it")
        reading_file.write_text(held_reading, encoding="utf-8")
        (root / REGISTER).unlink()
        expect("a tree with no head is refused", compose(disk(root)) == (None, [f"{REGISTER.as_posix()} is not there"]))
        (root / REGISTER).write_text(held_head, encoding="utf-8")
        unwritten(root)

        # (a) a losing row with no step to land.
        refused("a losing row no step reaches is refused",
                text.replace('status = "not-started"', 'status = "withdrawn"'), "no step to land")
        accepted = text.replace('# a register of one family\n', '# a register of one family\n\n'
                                '[[accept]]\ncase = "peer"\narea = "sessions"\nfamily = "declare"\n'
                                'reason = "the owner ruled it"\n', 1)
        accepted = accepted.replace('status = "not-started"', 'status = "withdrawn"')
        found_now, _ = check(accepted, root, git)
        expect("an accepted losing row passes", found_now == [], found_now)
        # (b) designs, sections, commits, branches, documents.
        refused("a design that is not there is refused",
                text.replace("docs/size/steps/s1.md\"\nsection", "docs/size/steps/s9.md\"\nsection"),
                "is no file under")
        refused("a section the design lacks is refused", text.replace('section = "2"', 'section = "7"'),
                "has no section 7")
        elsewhere = text.replace('status = "not-started"',
                                 f'status = "branch"\nbranch = "lane-y"\nchange = "{other}"')
        found_now, notes = check(elsewhere, root, git)
        expect("a branch the clone lacks is said, not judged, where the lanes' branches are not",
               found_now == [] and any("branch lane-y" in n for n in notes), (found_now, notes))
        found_now, _ = check(elsewhere, root, git, branches_held=True)
        expect("a branch the clone lacks is refused where the lanes' branches are held",
               any("branch lane-y is not in this clone" in f for f in found_now), found_now)
        (root / DOCS / "steps" / "stray.md").write_text("# stray\n", encoding="utf-8")
        refused("a file under docs/size that is no document is refused", text, "no document of the register")
        (root / DOCS / "steps" / "stray.md").unlink()
        refused("a design outside docs/ is refused",
                text.replace('design = "docs/size/steps/s1.md"', 'design = "scripts/s1.md"'), "is no file under docs/")
        lane = text.replace('design = "docs/size/steps/s1.md"\nsection = "2"',
                            'design = "docs/design/lane.md"\nsection = "3"')
        reg, _ = parse(lane)
        found_now, _ = check(lane, root, git)
        expect("a step whose design is a lane's note under docs/ passes", found_now == [], found_now)
        expect("the view gives each case's image and its distance to 1.0",
               "wz 480 B against zenoh-pico 310 B (1.55); at 1.0 wz is 310 B, 170 B less" in view, view)
        expect("the view links a lane's note from its own directory", "(../design/lane.md)" in render_view(reg),
               render_view(reg))
        # a step folded into another.
        folded = text.replace("[[document]]", '[[step]]\nid = "S0"\ntitle = "the ranking\'s first"\n'
                              'design = "docs/size/steps/s1.md"\nstatus = "folded"\ninto = ["S1"]\n'
                              'families = ["declare"]\ncases = ["peer"]\nowner = "size"\n\n[[document]]', 1)
        reg, _ = parse(folded)
        found_now, _ = check(folded, root, git)
        expect("a step folded into another passes", found_now == [], found_now)
        expect("the view says what a folded step went into", "folded into S1" in render_view(reg),
               render_view(reg))
        refused("a folded step that names no step is refused", folded.replace('into = ["S1"]\n', ''),
                "folded into no step")
        refused("a step folded into one the register lacks is refused",
                folded.replace('into = ["S1"]', 'into = ["S9"]'), "folded into `S9`")
        refused("a folded step reaches no losing row",
                folded.replace('status = "not-started"', 'status = "withdrawn"'), "no step to land")
        withdrawn = text.replace(
            "[[document]]", '[[step]]\nid = "S0"\ntitle = "the ranking\'s first"\n'
            'design = "docs/size/steps/s1.md"\nstatus = "withdrawn"\nreason = "its reading refused it"\n'
            'families = ["declare"]\ncases = ["peer"]\nowner = "size"\n\n[[document]]', 1)
        reg, _ = parse(withdrawn)
        found_now, _ = check(withdrawn, root, git)
        expect("a withdrawn step with its reason passes", found_now == [], found_now)
        expect("the view gives a withdrawn step's reason",
               "withdrawn: its reading refused it" in render_view(reg), render_view(reg))
        refused("a reason on a step that is not withdrawn is refused",
                text.replace('status = "not-started"', 'status = "not-started"\nreason = "x"'),
                "gives a reason and is not withdrawn")
        refused("a withdrawn step with an empty reason is refused",
                withdrawn.replace('reason = "its reading refused it"', 'reason = " "'),
                "withdrawn with an empty reason")
        refused("a step that is not folded names nothing it went into",
                text.replace('status = "not-started"', 'status = "not-started"\ninto = ["S1"]'),
                "is not folded")
        # Landing: a step lands by its row in LANDED, which the filing writes, and the history
        # judges what was filed.
        def landed_file(rows: list[dict], extra: str = "") -> None:
            (root / LANDED).parent.mkdir(parents=True, exist_ok=True)
            (root / LANDED).write_text(render_landed(rows) + extra, encoding="utf-8")

        def pending_file(body: str) -> pathlib.Path:
            (root / PENDING).mkdir(parents=True, exist_ok=True)
            (root / PENDING / "s1.toml").write_text(body, encoding="utf-8")
            return root / PENDING / "s1.toml"

        filed = accepted.replace('status = "withdrawn"\n', 'measured = ["peer=-120"]\n')
        landed_file([{"step": "S1", "change": change}])
        found_now, _ = check(filed, root, git)
        expect("a step with a landed row whose change the history holds is landed", found_now == [],
               found_now)
        rows, _ = read_landed(root)
        expect("the view gives a landed step its change",
               f"| landed `{change[:12]}` |" in render_view(parse(filed)[0], rows),
               render_view(parse(filed)[0], rows))
        refused("a step that states it landed is refused",
                filed.replace('measured = ["peer=-120"]', 'status = "landed"\nmeasured = ["peer=-120"]'),
                "states it landed")
        # (c) a landed step is measured by its landing's record, which the tree does not hold.
        bare_landed = filed.replace('measured = ["peer=-120"]\n', '')
        found_now, _ = check(bare_landed, root, git)
        # Red if the tree check asked for a measurement that arrives only after the landing.
        expect("a landed step that states no measurement passes", found_now == [], found_now)
        view = render_view(parse(bare_landed)[0], rows)
        expect("the view reads such a step's images off its landing's record",
               "| record | record | record | record |" in view, view)
        expect("... and a step that states its measurement keeps it",
               "| record |" not in render_view(parse(filed)[0], rows), render_view(parse(filed)[0], rows))
        steps_of = parse(filed)[0].all("step")
        rec = {"landing": "c" * 40, "images": {}}
        cells = {"nostd": "+64", "ship": "unmeasured"}
        lines, found_now = landing_measurements(steps_of, rows, {change: rec}, lambda _rec: cells)
        # Red if a measurement were kept twice, in the record and in the step file that copies it.
        expect("a step file that states what its landing's record measures is refused",
               len(found_now) == 1 and "the record is its measurement" in found_now[0], found_now)
        expect("... and the record's images are said, each image of the verdict",
               lines == ["step `S1`: landing cccccccccccc: nostd=+64, pdef=not read, api=not read, "
                         "ship=unmeasured"], lines)
        lines, found_now = landing_measurements(parse(bare_landed)[0].all("step"), rows, {change: rec},
                                                lambda _rec: cells)
        expect("a step measured by its record alone passes", found_now == [] and len(lines) == 1,
               (lines, found_now))
        lines, found_now = landing_measurements(steps_of, rows, {}, lambda _rec: cells)
        expect("a step landed before the records is measured as its file states",
               found_now == [] and lines == ["step `S1`: as its step file states, landed before the "
                                             "records: peer=-120"], (lines, found_now))
        lines, found_now = landing_measurements(parse(bare_landed)[0].all("step"), rows, {}, lambda _rec: cells)
        # Red if a record not yet kept were a refusal: it arrives after the landing, in one clone.
        expect("a landed step with no record yet is said as not read and refused nowhere",
               found_now == [] and len(lines) == 1 and "not read" in lines[0], (lines, found_now))
        lines, _ = landing_measurements(steps_of, [{"step": "S9", "change": other}], {}, lambda _rec: cells)
        expect("a landed row of no step of the register is the check's, not said here", lines == [], lines)
        refused("a folded or withdrawn step with a landed row is refused",
                accepted, "is withdrawn and has a row in")
        # The verdict's images: measured by their names on any step, each once, and shown each in a
        # column of its own.
        images = filed.replace('measured = ["peer=-120"]', 'measured = ["peer=-120", "pdef=+12", "ship=+2772"]')
        found_now, _ = check(images, root, git)
        # Red if pdef or ship were held to the cases the step reaches, as the ledger's cases are.
        expect("a step measured on the verdict's pdef and ship, which no case of the ledger is, passes",
               found_now == [], found_now)
        view = render_view(parse(images)[0], rows)
        expect("the view gives each image of the verdict a column and the other cases one",
               "| estimate | nostd | pdef | api | ship | measured on a case |" in view
               and "| - | +12 | - | +2772 | peer=-120 |" in view, view)
        # Red if an image were known by its verdict's name alone, and not by the case it is built as.
        by_case = filed.replace('measured = ["peer=-120"]', 'measured = ["peer=-120", "pico-default=-1064"]')
        found_now, _ = check(by_case, root, git)
        expect("a step measured on an image by the case size_image.py builds it as passes",
               found_now == [], found_now)
        expect("the view gives an image measured by its case in the image's column",
               "| - | -1064 | - | - | peer=-120 |" in render_view(parse(by_case)[0], rows),
               render_view(parse(by_case)[0], rows))
        refused("a step measured on a name that is no image and no case is refused",
                filed.replace('"peer=-120"', '"peer=-120", "zz=+1"'), "no image of the verdict (nostd, pdef, api, ship)")
        refused("a step measured on a case of the ledger it does not name is refused",
                filed.replace('"peer=-120"', '"peer=-120", "client=-1"'), "no case of the ledger it names")
        refused("a step that measures one image twice is refused",
                filed.replace('"peer=-120"', '"peer=-120", "ship=+1", "ship=+2"'), "`ship` and `ship`, one image twice")
        ledger_text = (root / LEDGER).read_text(encoding="utf-8")
        (root / LEDGER).write_text(json.dumps({**json.loads(ledger_text), "cases": {
            **json.loads(ledger_text)["cases"], "pico-client-coop-nostd": {}}}), encoding="utf-8")
        both = filed.replace('cases = ["peer"]', 'cases = ["*"]').replace(
            '"peer=-120"', '"peer=-120", "pico-client-coop-nostd=-1", "nostd=-1"')
        # Red if an image were measured once by its case's name and once by its own.
        refused("a step that measures an image by its name and by its case's is refused", both,
                "`pico-client-coop-nostd` and `nostd`, one image twice")
        (root / LEDGER).write_text(ledger_text, encoding="utf-8")
        expect("a case of the ledger that is an image of the verdict is shown in that image's column",
               measured_cells({"measured": ["pico-api-coop-nostd=-5", "peer=+1", "bad"]})
               == ({"api": "-5"}, ["peer=+1", "bad"]))
        script = (ROOT / VERDICT_SCRIPT).read_text(encoding="utf-8")
        # Red if size-verdict.sh judged an image the register cannot record, or named one otherwise.
        expect("the verdict's images are the ones scripts/size-verdict.sh judges, by its names",
               verdict_images_of(script) == list(VERDICT_IMAGES), verdict_images_of(script))
        expect("a script with no ACTION judges no image", verdict_images_of("echo\n") == [])
        landed_file([{"step": "S1", "change": other}])
        refused("a landed row whose change the history lacks is refused", filed, "is in no commit")
        landed_file([{"step": "S1", "change": change, "commit": "aaa111"}])
        # Filed late: the row names the commit of main that carries its change.
        def over(**answers: object) -> NoGit:
            return NoGit(**{"landed": {"aaa111"}, "branches": {"main", "lane-x"}, "head": {change: "aaa111"},
                            "main": {change: "aaa111"}, "carried": {"aaa111": change},
                            "on_main": {"aaa111"}, **answers})

        def judged(name: str, stated: str, clone: NoGit, needle: str | None) -> None:
            found_by, _ = check(stated, root, clone)
            expect(name, any(needle in f for f in found_by) if needle else found_by == [], found_by)

        judged("a row filed late passes where main holds its commit, which carries its change", filed,
               over(), None)
        # Red if an item files its own change late, which no measurement would then have to answer.
        judged("a row whose commit main does not hold is refused", filed, over(on_main=set()),
               "commit aaa111 is not on main")
        judged("a row whose commit this history does not hold is refused", filed, over(landed=set()),
               "commit aaa111 is not in this tree's history")
        judged("a row whose commit carries another change is refused", filed, over(carried={"aaa111": other}),
               "carries another change")
        found_now, notes = check(filed, root, over(on_main=None))
        expect("a clone with no main says it asked no commit of it",
               found_now == [] and sum("was asked of main" in n for n in notes) == 1, (found_now, notes))
        # Only a step filed late may say why it has no measurement of its own.
        late = {"step": "S1", "change": change, "commit": "aaa111", "unmeasured": "read with S0 in one verdict"}
        bare = filed.replace('measured = ["peer=-120"]\n', '')
        landed_file([late])
        judged("a step filed late that says why nothing was measured passes", bare, over(), None)
        judged("a step measured whose landed row says nothing was is refused", filed, over(),
               "its landed row says nothing was")
        landed_file([{**late, "unmeasured": " "}])
        judged("an unmeasured row with no reason is refused", bare, over(), "says no reason")
        # Red if a step filed as it lands may stand without a measurement by saying why.
        landed_file([{key: late[key] for key in ("step", "change", "unmeasured")}])
        judged("a row that says why nothing was measured and names no commit is refused", bare, over(),
               "names no `commit`")
        landed_file([{"step": "S1", "change": change}, {"step": "S1", "change": change}])
        refused("a step landed twice is refused", filed, "landed twice")
        landed_file([{"step": "S1", "change": change}], "# an edit\n")
        refused("landed rows written by hand are refused", filed, "not as the filing writes it")
        (root / LANDED).unlink()
        refused("a step that states no status and has no landed row is refused", filed,
                "states no status and has no row")
        # A step on a branch names the change that carries it, and one the history holds is filed.
        on_branch = text.replace('status = "not-started"',
                                 f'status = "branch"\nbranch = "lane-x"\nchange = "{other}"')
        judged("a step on a branch whose change the history lacks passes", on_branch, over(), None)
        refused("a step on a branch that names no change is refused",
                on_branch.replace(f'change = "{other}"\n', ''), "names no `change`")
        refused("a step whose change is no Change-Id is refused", on_branch.replace(other, "I12"),
                "is no Change-Id")
        reached = on_branch.replace(other, change)
        # Red if a landing leaves the register saying of a body main holds that it waits on a branch.
        judged("a step on a branch whose change main holds and nothing files is refused, its record told",
               reached, over(), f'(step = "S1", change = "{change}", commit = "aaa111")')
        judged("a step on a branch whose change the item alone carries is refused, no commit told",
               reached, over(main={}), f'(step = "S1", change = "{change}")')
        judged("a withdrawn step is not asked for a record", accepted.replace(
            'status = "withdrawn"', f'status = "withdrawn"\nchange = "{change}"'), over(), None)
        pending_file(f'step = "S1"\nchange = "{change}"\ncommit = "aaa111"\n')
        judged("a step on a branch whose change a record files passes", filed.replace(
            'measured = ["peer=-120"]', f'status = "branch"\nbranch = "lane-x"\nchange = "{change}"\n'
            'measured = ["peer=-120"]'), over(), None)
        (root / PENDING / "s1.toml").unlink()
        landed_file([{"step": "S1", "change": change}])
        judged("a landed step that still states its branch passes", filed.replace(
            'measured = ["peer=-120"]', f'status = "branch"\nbranch = "lane-x"\nchange = "{change}"\n'
            'measured = ["peer=-120"]'), over(), None)
        (root / LANDED).unlink()
        # A pending record: a step the item lands, by the change that carries it. The tree is judged as
        # its filing leaves it.
        landing = filed.replace('measured = ["peer=-120"]', 'status = "not-started"\nmeasured = ["peer=-120"]')
        record = pending_file(f'step = "S1"\nchange = "{change}"\n')
        found_now, _ = check(landing, root, git)
        expect("a record of a step not landed, whose change the item carries and main lacks, passes",
               found_now == [], found_now)
        # Red if what the filing would break is said of main and not of the item that breaks it.
        found_now, _ = check(landing.replace('measured = ["peer=-120"]\n', ''), root, git)
        expect("a record of a step that states no measurement passes: its landing measures it",
               found_now == [], found_now)
        refused("a record that leaves a losing row to no step is refused before it lands", text,
                "no step to land reaches it")
        found_now, _ = check(text, root, NoGit(branches={"main", "lane-x"}, head={change: "aaa111"},
                                               main={change: "aaa111"}))
        # Red if a change main holds stays unfiled: the landing that carried it did not file it.
        expect("a record whose change is on main and was not filed is refused",
               any("is on main and the landing did not file it" in f and "(aaa111)" in f for f in found_now),
               found_now)
        found_now, _ = check(text, root, NoGit(branches={"main", "lane-x"}, head={}, main={}))
        expect("a record whose change the item does not carry is refused",
               any("the item does not carry it" in f for f in found_now), found_now)
        # A record of a step filed late is judged as its row is, and the filing keeps what it names.
        late_text = (f'step = "S1"\nchange = "{change}"\ncommit = "aaa111"\n'
                     'unmeasured = "read with S0 in one verdict"\n')
        pending_file(late_text)
        judged("a record that names the commit of main that carries its change passes",
               accepted.replace('status = "withdrawn"', 'status = "not-started"'), over(), None)
        judged("a record whose commit main does not hold is refused", text, over(on_main=set(), main={}),
               "commit aaa111 is not on main")
        judged("a record whose commit carries another change is refused", text, over(carried={"aaa111": other}),
               "carries another change")
        pending_file(late_text.replace('commit = "aaa111"\n', ''))
        judged("a record that says why nothing was measured and names no commit is refused", text,
               over(main={}), "names no `commit`")
        write_register(root, text)
        pending_file(late_text)
        expect("the filing writes a late record's commit and reason into its row",
               file_landed(root) == [] and not record.exists() and read_landed(root) == ([late], []),
               read_landed(root))
        (root / LANDED).unlink()
        unwritten(root)
        pending_file(f'step = "S9"\nchange = "{change}"\n')
        refused("a record of no step is refused", text, "is no step of the register")
        pending_file(f'step = "S1"\nchange = "{change}"\nwhen = "now"\n')
        refused("a record with a key it does not hold is refused", text, "`when` is no key of it")
        pending_file('step = "S1"\nchange = "abc"\n')
        refused("a record whose change is no Change-Id is refused", text, "is no Change-Id")
        pending_file(f'step = "S1"\nchange = "{change}"\n')
        landed_file([{"step": "S1", "change": change}])
        refused("a record of a step landed already is refused", filed, "is landed already")
        # The filing: each record a row, the record deleted; nothing written where it refuses.
        write_register(root, text)
        expect("the filing refuses a record of a step landed already and writes nothing",
               any("is landed already" in f for f in file_landed(root)) and record.is_file()
               and read_landed(root)[0] == [{"step": "S1", "change": change}])
        (root / LANDED).unlink()
        expect("the filing writes each record as a landed row and deletes it",
               file_landed(root) == [] and not record.exists()
               and read_landed(root) == ([{"step": "S1", "change": change}], []), read_landed(root))
        before_now = (root / LANDED).read_text(encoding="utf-8")
        expect("a filing with no record writes nothing",
               file_landed(root) == [] and (root / LANDED).read_text(encoding="utf-8") == before_now)
        (root / LANDED).unlink()
        unwritten(root)
        # (d) the rows are the report's and written by --refresh.
        refused("rows another report gives are refused", text, "are not its explain report's",
                {"peer": fixture_report(401)})
        blocks = text.split("[[row]]")
        reordered = "[[row]]".join([blocks[0], blocks[2], blocks[1].rstrip("\n") + "\n\n", blocks[3]])
        refused("a row out of the order --refresh writes is refused", reordered,
                "not as --refresh writes them")
        # (e) two steps deleting one body.
        second = text.replace("[[document]]", '[[step]]\nid = "S2"\ntitle = "again"\n'
                              'design = "docs/size/steps/s1.md"\nstatus = "not-started"\n'
                              'families = ["declare"]\ncases = ["*"]\nowner = "other"\n'
                              'deletes = ["Session::declare_row"]\n\n[[document]]', 1)
        refused("two steps deleting one body of one family are refused", second, "both delete")
        found_now, _ = check(second.replace('owner = "other"', 'owner = "other"\nafter = ["S1"]'), root, git)
        expect("a step that follows the other passes", found_now == [], found_now)
        # (f) the copies of a generic function and their owner.
        expect("an instance row is a generic's excess past its largest copy in each area, summed, "
               "and none below the floor",
               [(r["function"], r["excess"], r["bodies"]) for r in register.all("instance")]
               == [("a::Session::lend", 340, 3)], register.all("instance"))
        owned = text.replace('reason = "the owner ruled it"\n\n[[document]]', 'steps = ["S1"]\n\n[[document]]', 1)
        found_now, _ = check(owned, root, git)
        expect("an instance owned by a step still to land passes", found_now == [], found_now)
        refused("an instance whose owning step is withdrawn is refused",
                owned.replace('status = "not-started"', 'status = "withdrawn"\nreason = "measured"')
                .replace("[[step]]", '[[accept]]\ncase = "peer"\narea = "sessions"\nfamily = "declare"\n'
                         'reason = "ruled"\n\n[[step]]', 1),
                "is still to land")
        refused("an instance no generic owns is refused",
                text.replace('function = "a::Session::lend"', 'function = "a::Session::other"', 1),
                "no generic of the register owns it")
        refused("a generic of a case not its instance's does not own it",
                text.replace('cases = ["*"]\nowner = "size"', 'cases = ["client"]\nowner = "size"'),
                "no generic of the register owns it")
        refused("a generic naming no step and no reason is refused",
                text.replace('reason = "the owner ruled it"\n\n[[document]]', '\n[[document]]', 1),
                "names neither the steps")
        refused("a generic naming a step the register lacks is refused",
                owned.replace('steps = ["S1"]', 'steps = ["S9"]'), "step `S9` is no step of the register")
        refused("a generic owned twice in one case is refused",
                text.replace("[[document]]", '[[generic]]\nfunction = "a::Session::lend"\ncases = ["peer"]\n'
                             'owner = "other"\nreason = "again"\n\n[[document]]', 1), "owned twice")
        refused("instance rows another report gives are refused", text, "instance rows of peer",
                {"peer": fixture_report(400, 501)})
        dropped = text.replace('[[instance]]\ncase = "peer"\nfunction = "a::Session::lend"\nexcess = 340\n'
                               'bodies = 3\n', "")
        refused("instance rows the --refresh did not write are refused", dropped, "instance rows of peer",
                {"peer": fixture_report(400)})
        expect("the view lists the copies and their owner",
               "| peer | `a::Session::lend` | 3 | 340 | size | reason |" in view, view[-600:])
        # the view is the landing's derive, not a fact --check judges.
        (root / VIEW).write_text(view + "edited\n", encoding="utf-8")
        found_now, _ = check(text, root, git)
        expect("a view other than the register's render passes: the landing writes it", found_now == [],
               found_now)
        (root / VIEW).unlink()
        # the shape.
        # Red if a table that is no array of tables ends the gate in an error of its own.
        reg, found_now = parse("[family]\nid = \"declare\"\n")
        expect("a kind that is no array of tables is refused",
               reg is None and found_now == ["`family` is no table of the register "
                                             f"(it holds {', '.join(KEYS)})"], found_now)
        _, found_now = parse(text.replace('owner = "size"', 'owner = "size"\nweight = 3'))
        expect("a key the register does not hold is refused", any("no key of a step" in f for f in found_now),
               found_now)
        # Two lanes that change different rows of the register. Each lane's own tree passes --check
        # with the view main last derived, so neither commits the view; their commits merge with no
        # conflict, and the landing's derive on the merged tree writes the view of both rows.
        lanes = pathlib.Path(tmp) / "lanes"
        fixture_tree(lanes)
        git_in = lambda *a: subprocess.run(["git", "-C", str(lanes), "-c", "user.name=t", "-c",
                                            "user.email=t@t", *a], capture_output=True, text=True)
        two = text.replace("[[document]]", '[[step]]\nid = "S2"\ntitle = "the other row"\n'
                           'design = "docs/size/steps/s1.md"\nstatus = "not-started"\n'
                           'families = ["declare"]\ncases = ["peer"]\nowner = "other"\n\n[[document]]', 1)
        row_a = ("estimate = [100, 300]", "estimate = [150, 300]")
        row_b = ('owner = "other"', 'owner = "lane-b"')
        write_register(lanes, two)
        write_view(lanes)
        git_in("init", "-q", "-b", "main")
        git_in("add", "-A")
        git_in("commit", "-q", "-m", "main")

        def lane(name: str, row: tuple[str, str], with_view: bool) -> list[str]:
            git_in("switch", "-q", "-c", name, "main")
            write_register(lanes, two.replace(*row))
            if with_view:
                write_view(lanes)
            git_in("commit", "-q", "-am", name)
            return tree_found(lanes)

        found_a = lane("lane-a", row_a, False)
        found_b = lane("lane-b", row_b, False)
        expect("a lane's tree passes --check with the view main last derived", found_a == found_b == [],
               (found_a, found_b))
        git_in("switch", "-q", "lane-a")
        merged = git_in("merge", "-q", "--no-edit", "lane-b")
        expect("two lanes that change different rows and not the view merge with no conflict",
               merged.returncode == 0, merged.stdout + merged.stderr)
        expect("the derive on the merged tree writes the view of both rows",
               write_view(lanes) == [] and (lanes / VIEW).read_text(encoding="utf-8")
               == render_view(parse(two.replace(*row_a).replace(*row_b))[0])
               and "150 to 300" in (lanes / VIEW).read_text(encoding="utf-8")
               and "lane-b" in (lanes / VIEW).read_text(encoding="utf-8"), merged.returncode)
        derived = (lanes / VIEW).read_text(encoding="utf-8")
        (lanes / VIEW).write_text("a side the integrator took\n", encoding="utf-8")
        write_view(lanes)
        expect("the derive writes the same view whatever the file held before",
               (lanes / VIEW).read_text(encoding="utf-8") == derived)
        git_in("checkout", "-q", "--", VIEW.as_posix())
        lane("lane-c", row_a, True)
        lane("lane-d", row_b, True)
        met = git_in("merge", "-q", "--no-edit", "lane-c")
        unmerged = git_in("diff", "--name-only", "--diff-filter=U").stdout.split()
        expect("two lanes that each commit the view meet in a conflict confined to the view",
               met.returncode != 0 and unmerged == [VIEW.as_posix()], (met.returncode, unmerged))
        git_in("merge", "--abort")

        # a clone that cannot answer says so.
        found_now, notes = check(text, root, NoGit(branches=None))
        expect("a clone with no branches is said, not judged",
               found_now == [] and any("no branches" in n for n in notes), (found_now, notes))
        # the git questions on a real repository.
        repo = pathlib.Path(tmp) / "repo"
        repo.mkdir()
        run = lambda *a: subprocess.run(["git", "-C", str(repo), "-c", "user.name=t", "-c",
                                         "user.email=t@t", *a], capture_output=True, text=True)
        run("init", "-q", "-b", "main")
        run("commit", "-q", "--allow-empty", "-m", "one")
        first = run("rev-parse", "HEAD").stdout.strip()
        run("switch", "-q", "-c", "side")
        run("commit", "-q", "--allow-empty", "-m", "two")
        side = run("rev-parse", "HEAD").stdout.strip()
        run("switch", "-q", "main")
        run("commit", "-q", "--allow-empty", "-m", f"three\n\nChange-Id: {change}")
        third = run("rev-parse", "HEAD").stdout.strip()
        real = Git(repo)
        expect("a real clone answers its history",
               real.landed(first) and not real.landed(side) and real.has_commit(side)
               and not real.has_commit("0" * 40) and real.branches() == {"main", "side"}
               and not real.shallow(), (real.branches(), real.shallow()))
        expect("a real clone names the commit that carries each Change-Id of its history",
               real.head_changes() == {change: third} and real.change_of(third) == change
               and real.change_of(first) == "", (real.head_changes(), real.change_of(third)))
        # Red if a clone's own main, however old, answers for the one nobody named.
        run("update-ref", "refs/remotes/origin/main", first)
        expect("a history asked with no main named cannot say what main holds",
               real.main_changes() is None and real.on_main(first) is None)
        real = Git(repo, main=first)
        expect("the main named is asked of its own commits",
               real.on_main(first) is True and real.on_main(third) is False, real.on_main(third))
        real = Git(repo, main=third)
        expect("the main named is asked of its own history",
               real.main_changes() == {change: third}, real.main_changes())
        calls: list[tuple[str, ...]] = []

        class Counted(Git):
            def _run(self, *args: str) -> subprocess.CompletedProcess:
                calls.append(args)
                return super()._run(*args)

        counted = Counted(repo, main=third)
        said = [(counted.landed(sha[:n]), counted.on_main(sha[:n]), counted.change_of(sha[:n]))
                for sha in (first, third) for n in (40, 12)]
        # Red when a landed row costs a call of git of its own: five hundred rows took the check past the
        # time the landing's preflight gave it, and the preflight passed what it had not judged.
        expect("the rows of a register are asked of two reads of the history, however many they are",
               said == [(True, True, "")] * 2 + [(True, True, change)] * 2 and len(calls) == 2, (said, calls))
        expect("an id the history does not hold, or an empty one, names no commit",
               not counted.landed(side) and not counted.landed("") and not counted.landed("0" * 40))
        # --unfiled reads the item's commits alone, and the register and records its tip holds.
        (repo / "deploy").mkdir()
        write_register(repo, text.replace(
            'status = "not-started"', f'status = "branch"\nbranch = "side"\nchange = "{other}"'))
        run("add", "-A")
        run("commit", "-q", "-m", "the register")
        before_item = run("rev-parse", "HEAD").stdout.strip()
        run("commit", "-q", "--allow-empty", "-m", f"the step\n\nChange-Id: {other}")
        told = unfiled(repo, f"{before_item}..HEAD")
        expect("an item that carries a step's change and files it nowhere is told so",
               told is not None and len(told) == 1 and f'(step = "S1", change = "{other}")' in told[0], told)
        expect("an item that carries none is not", unfiled(repo, f"{first}..{before_item}") == [],
               unfiled(repo, f"{first}..{before_item}"))
        (repo / PENDING).mkdir(parents=True)
        (repo / PENDING / "S1.toml").write_text(f'step = "S1"\nchange = "{other}"\n', encoding="utf-8")
        told = unfiled(repo, f"{before_item}..HEAD")
        expect("a record the checkout holds and the tip does not is not the item's",
               told is not None and len(told) == 1, told)
        run("add", "-A")
        run("commit", "-q", "-m", "the record")
        expect("an item that files the step it carries passes", unfiled(repo, f"{before_item}..HEAD") == [],
               unfiled(repo, f"{before_item}..HEAD"))
        (repo / DOCS / "steps").mkdir(parents=True)
        (repo / DOCS / "steps" / "s1.md").write_text("the declare\n", encoding="utf-8")
        run("add", "-A")
        run("commit", "-q", "-m", "the document")
        expect("an item that adds a document of the register passes",
               unfiled(repo, f"{before_item}..HEAD") == [], unfiled(repo, f"{before_item}..HEAD"))
        (repo / DOCS / "steps" / "stray.md").write_text("no row\n", encoding="utf-8")
        run("add", "-A")
        run("commit", "-q", "-m", "a stray")
        stray = run("rev-parse", "HEAD").stdout.strip()
        told = unfiled(repo, f"{before_item}..HEAD")
        expect("an item that adds a file under docs/size that is no document is refused",
               told == [f"{DOCS.as_posix()}/steps/stray.md is under {DOCS.as_posix()}/ and no document "
                        "of the register"], told)
        run("commit", "-q", "--allow-empty", "-m", "after")
        expect("a stray file its base holds is not the item's",
               unfiled(repo, f"{stray}..HEAD") == [], unfiled(repo, f"{stray}..HEAD"))
        expect("a range git cannot read is not answered",
               unfiled(repo, "HEAD") is None and unfiled(repo, f"{'0' * 40}..HEAD") is None)

        # --check-at judges the merge the queue would make: a row on main naming the change of a code
        # item made before the row is no finding of the item's own range, and is one of the merge.
        cand = pathlib.Path(tmp) / "candidate"
        fixture_tree(cand)
        at = lambda *a: subprocess.run(["git", "-C", str(cand), "-c", "user.name=t", "-c",
                                        "user.email=t@t", *a], capture_output=True, text=True)
        tip = lambda: at("rev-parse", "HEAD").stdout.strip()
        at("init", "-q", "-b", "main")
        write_register(cand, text)
        at("add", "-A")
        at("commit", "-q", "-m", "the register")
        start = tip()
        at("switch", "-q", "-c", "code")
        at("commit", "-q", "--allow-empty", "-m", f"the code\n\nChange-Id: {other}")
        code = tip()
        (cand / PENDING).mkdir(parents=True)
        (cand / PENDING / "S1.toml").write_text(f'step = "S1"\nchange = "{other}"\n', encoding="utf-8")
        at("switch", "-q", "-c", "filed")
        at("add", "-A")
        at("commit", "-q", "-m", "the record")
        filed = tip()
        at("switch", "-q", "main")
        write_register(cand, text.replace(
            'status = "not-started"', f'status = "branch"\nbranch = "code"\nchange = "{other}"'))
        at("add", "-A")
        at("commit", "-q", "-m", "the row")
        row = tip()
        at("merge", "-q", "--no-ff", "--no-edit", code)
        merged = tip()
        told = check_at(cand, merged, row)
        expect("an item whose own tree has no row for the change it carries passes --unfiled",
               unfiled(cand, f"{start}..{code}") == [], unfiled(cand, f"{start}..{code}"))
        expect("the merge of that item onto a main whose row names its change is refused at the merge",
               told is not None and any(f'(step = "S1", change = "{other}")' in f for f in told), told)
        before = check_at(cand, row)
        expect("main with the row and without the item has no such finding",
               before is not None and not any('step = "S1", change' in f for f in before), before)
        at("reset", "-q", "--hard", row)
        at("merge", "-q", "--no-ff", "--no-edit", filed)
        told = check_at(cand, tip(), row)
        expect("the merge of an item that files the step the row names is not refused for it",
               told is not None and not any('step = "S1", change' in f for f in told), told)
        # A step filed late, by an item that lands the change itself and by one whose change main holds: the
        # clone's own main is older than either. Red if it is what the row is held to.
        at("update-ref", "refs/remotes/origin/main", start)
        late = lambda sha: (cand / PENDING / "S1.toml").write_text(
            f'step = "S1"\nchange = "{other}"\ncommit = "{sha}"\nunmeasured = "with another"\n', encoding="utf-8")
        late(code)
        at("commit", "-q", "-a", "-m", "filed late")
        own = check_at(cand, tip(), row)
        expect("an item that files its own change late is refused at the merge",
               own is not None and any(f"commit {code} is not on main" in f for f in own), own)
        filed_late = check_at(cand, tip(), merged)
        expect("and one whose change landed before it is not",
               filed_late is not None and not any("is not on main" in f for f in filed_late), filed_late)
        expect("a commit git does not have is not answered", check_at(cand, "0" * 40, row) is None)
        expect("a merge nothing is found of is answered without its base",
               before == [] and check_at(cand, row, "0" * 40) == [], before)
        expect("a finding whose base git does not have is not answered",
               check_at(cand, merged, "0" * 40) is None)

    # The landing's derive of the view, as bx.toml declares it: the integrator runs it on every
    # landing, and in a copy that holds only its declared inputs (as bx runs a kept action) it
    # writes the view the register renders and no other file.
    decl = read_decl_toml((ROOT / BX_TOML).read_text(encoding="utf-8"))
    action = (decl.get("actions") or {}).get(VIEW_ACTION) or {}
    inputs = action.get("inputs") or []
    derive = (decl.get("land") or {}).get("derive") or []
    expect("the landing derives the view", VIEW_ACTION in derive, derive)
    expect("the view's action runs --write-view and writes the view alone",
           action.get("run") == WRITE_VIEW_RUN and action.get("outputs") == [VIEW.as_posix()], action)
    expect("the view's action reads the register's head, its steps and its readings",
           REGISTER.as_posix() in inputs and f"{STEPS.as_posix()}/*.toml" in inputs
           and f"{READINGS.as_posix()}/*.toml" in inputs, inputs)
    with tempfile.TemporaryDirectory() as tmp:
        copy = pathlib.Path(tmp)
        for pattern in inputs:
            for path in ROOT.glob(pattern):
                if path.is_file() and "__pycache__" not in path.relative_to(ROOT).parts:
                    target = copy / path.relative_to(ROOT)
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(path.read_bytes())
        fixture = refresh(FIXTURE_HEAD + "\n" + MARK + "\n", {"peer": fixture_report(400)}, "abc123")
        write_register(copy, fixture)

        def files() -> dict[str, bytes]:
            held = {}
            for p in copy.rglob("*"):
                rel = p.relative_to(copy)
                if p.is_file() and "__pycache__" not in rel.parts:
                    held[rel.as_posix()] = p.read_bytes()
            return held

        before = files()
        done = subprocess.run([sys.executable, *shlex.split(WRITE_VIEW_RUN)[1:]], cwd=copy,
                              capture_output=True, text=True)
        after = files()
        changed = sorted(p for p in set(before) | set(after) if before.get(p) != after.get(p))
        expect("the view's action runs on its declared inputs alone", done.returncode == 0,
               done.stdout + done.stderr)
        expect("the view's action writes the view and nothing else", changed == [VIEW.as_posix()], changed)
        expect("the view's action writes the view the register renders",
               after.get(VIEW.as_posix()) == render_view(parse(fixture)[0]).encode("utf-8"))

    # The landing's filing, as bx.toml declares it: the derive `size-file` before the view's, run
    # only where a candidate carries a record, in a copy that holds only its declared inputs; it
    # files the record and writes nothing else, and refuses to run outside that action.
    filing = (decl.get("actions") or {}).get(FILE_ACTION) or {}
    expect("the landing files the steps before it derives the view",
           FILE_ACTION in derive and VIEW_ACTION in derive
           and derive.index(FILE_ACTION) < derive.index(VIEW_ACTION), derive)
    expect("the filing runs --file-landed, writes the landed rows and the records it deletes, and runs "
           "only where a record is",
           filing.get("run") == FILE_LANDED_RUN
           and sorted(filing.get("outputs") or []) == sorted([LANDED.as_posix(), f"{PENDING.as_posix()}/*.toml"])
           and filing.get("when") == [f"{PENDING.as_posix()}/*.toml"], filing)
    expect("the view reads the landed rows", LANDED.as_posix() in inputs, inputs)

    def files_of(top: pathlib.Path) -> dict[str, bytes]:
        # The bytes of each file under `top` by its path there, bytecode left out: tested on the
        # path below `top`, so a directory above it named like one left out leaves nothing out.
        return {p.relative_to(top).as_posix(): p.read_bytes() for p in top.rglob("*")
                if p.is_file() and "__pycache__" not in p.relative_to(top).parts}

    with tempfile.TemporaryDirectory() as tmp:
        copy = pathlib.Path(tmp)
        for pattern in filing.get("inputs") or []:
            for path in ROOT.glob(pattern):
                if path.is_file() and "__pycache__" not in path.relative_to(ROOT).parts:
                    target = copy / path.relative_to(ROOT)
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(path.read_bytes())
        for path in list((copy / PENDING).glob("*.toml")) if (copy / PENDING).is_dir() else []:
            path.unlink()
        write_register(copy, refresh(FIXTURE_HEAD + "\n" + MARK + "\n", {"peer": fixture_report(400)}, "abc123"))
        (copy / LANDED).unlink(missing_ok=True)
        (copy / PENDING).mkdir(parents=True, exist_ok=True)
        (copy / PENDING / "s1.toml").write_text(f'step = "S1"\nchange = "{"I" + "1" * 40}"\n', encoding="utf-8")
        held = files_of(copy)
        env = {k: v for k, v in os.environ.items() if k != "BX_ACTION"}
        by_hand = subprocess.run([sys.executable, *shlex.split(FILE_LANDED_RUN)[1:]], cwd=copy, env=env,
                                 capture_output=True, text=True)
        now = files_of(copy)
        # Red if the filing can be run by hand: a step would land when a command says so.
        expect("the filing refuses to run outside the landing's derive and writes nothing",
               by_hand.returncode == 2 and now == held, by_hand.stdout + by_hand.stderr)
        done = subprocess.run([sys.executable, *shlex.split(FILE_LANDED_RUN)[1:]], cwd=copy,
                              env={**env, "BX_ACTION": FILE_ACTION}, capture_output=True, text=True)
        now = files_of(copy)
        changed = sorted(p for p in set(held) | set(now) if held.get(p) != now.get(p))
        expect("the filing runs on its declared inputs alone", done.returncode == 0, done.stdout + done.stderr)
        expect("the filing writes the landed rows and deletes the record, and nothing else",
               changed == sorted([LANDED.as_posix(), f"{PENDING.as_posix()}/s1.toml"])
               and f"{PENDING.as_posix()}/s1.toml" not in now, changed)

    for failure in failures:
        print(f"  size-register selftest FAIL: {failure}", file=sys.stderr)
    print(f"  size-register selftest: {'FAIL' if failures else 'ok'}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--write-view"]:
        found = write_view(ROOT)
        for finding in found:
            print(f"  size-register FAIL: {finding}", file=sys.stderr)
        return 1 if found else 0
    if argv == ["--file-landed"]:
        if os.environ.get("BX_ACTION") != FILE_ACTION:
            print(f"  size-register: --file-landed is the landing's derive `{FILE_ACTION}` alone "
                  "(bx.toml): a step lands when the queue lands it, not when a command says so",
                  file=sys.stderr)
            return 2
        found = file_landed(ROOT)
        for finding in found:
            print(f"  size-register FAIL: {finding}", file=sys.stderr)
        return 1 if found else 0
    if argv == ["--render"]:
        text, found = compose(disk(ROOT))
        register, problems = parse(text) if text is not None and not found else (None, [])
        found += problems
        rows, problems = read_landed(ROOT)
        if register is None or problems:
            print("\n".join(found + problems), file=sys.stderr)
            return 1
        sys.stdout.write(render_view(register, rows))
        return 0
    if len(argv) == 4 and argv[0] == "--refresh" and argv[2] == "--commit":
        reports = load_reports(pathlib.Path(argv[1]))
        if not reports:
            print(f"  size-register: no explain report in {argv[1]}", file=sys.stderr)
            return 1
        text, found = compose(disk(ROOT))
        if text is None or found:
            print("\n".join(found), file=sys.stderr)
            return 1
        _head, _steps, cases = split(refresh(text, reports, argv[3]))
        write_files(ROOT, READINGS, cases)
        print(f"  size-register: wrote the readings of {', '.join(sorted(reports))} under {READINGS.as_posix()}")
        return 0
    if argv == ["--measured"]:
        import landing_size  # noqa: E402  the store's records, read only where they are asked for

        text, found = compose(disk(ROOT))
        register, problems = parse(text) if text is not None and not found else (None, [])
        found += problems
        rows, problems = read_landed(ROOT)
        found += problems
        if register is None or found:
            print("\n".join(found), file=sys.stderr)
            return 1
        lines, found = landing_measurements(register.all("step"), rows, landing_size.records_by_change(ROOT),
                                            landing_size.image_cells)
        for line in lines:
            print(f"  size-register: {line}")
        for finding in found:
            print(f"  size-register FAIL: {finding}", file=sys.stderr)
        return 1 if found else 0
    if len(argv) == 2 and argv[0] == "--unfiled":
        found = unfiled(ROOT, argv[1])
        if found is None:
            print(f"  size-register: git does not answer for the range {argv[1]}", file=sys.stderr)
            return 2
        for finding in found:
            print(f"  size-register FAIL: {finding}", file=sys.stderr)
        return 1 if found else 0
    if argv[:1] == ["--check-at"] and (len(argv) == 2 or (len(argv) == 4 and argv[2] == "--against")):
        found = check_at(ROOT, argv[1], argv[3] if len(argv) == 4 else None)
        if found is None:
            print(f"  size-register: git does not answer for {' '.join(argv[1:])}", file=sys.stderr)
            return 2
        for finding in found:
            print(f"  size-register FAIL: {finding}", file=sys.stderr)
        return 1 if found else 0
    held = "--branches" in argv[1:2]
    rest = argv[2:] if held else argv[1:]
    if argv[:1] == ["--check"] and (rest == [] or (len(rest) == 2 and rest[0] == "--explain")):
        reports = load_reports(pathlib.Path(rest[1])) if rest else None
        found, notes = check_tree(ROOT, Git(ROOT), reports, branches_held=held)
        for note in notes:
            print(f"  size-register: not asked: {note}")
        for finding in found:
            print(f"  size-register FAIL: {finding}", file=sys.stderr)
        print(f"  size-register: {'FAIL' if found else 'ok'} ({REGISTER.as_posix()}, {STEPS.as_posix()}, "
              f"{READINGS.as_posix()})")
        return 1 if found else 0
    print(__doc__.split("## What is where")[0], file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
