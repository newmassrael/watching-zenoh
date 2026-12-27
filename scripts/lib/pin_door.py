#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- whether the pin of the codec engine may move: one door that reads what
was judged of a candidate and answers, building and measuring nothing.

    pin_door.py judge [--base REV] [--head REV] [--made FILE] [--pairs FILE...] [--receipts DIR]
    pin_door.py made --out FILE      in a clean checkout of the candidate
    pin_door.py --selftest

## The question

The owner moves the pin (`vendor/sce`) where four conditions hold: every test passes, none of the four
images grows, neither RAM nor the stack grows, and no cell is newly behind the reference by more than the
measure's error. Each was read by hand off another program's words, and a hand reads an absent answer as
a good one. The door reads all four and says one of

- MAY MOVE (exit 0): each condition was read and holds;
- BLOCKED (exit 1): one was read and does not hold, named with its figures;
- UNKNOWN (exit 2): none was read to fail, and one was not read, named with what would answer it.

What it cannot read is UNKNOWN and never a pass: no receipt, a table of another commit, a value read under
too few link orders, a word it does not know.

## Asked first: does the candidate build anything else

An image, its RAM, its stack and its instructions are what they are built from. Where the candidate gives
the same inputs, each of those answers is the base's, and nothing is measured. The inputs are the same when

- the generated tree (`out/**`), made again at the candidate's pin, is the base's in every byte;
- the engine's packages an image is linked with, whatever its features, hold the same files at both pins,
  tests and what cargo reads nothing of (`unread`) left out;
- the engine's workspace manifest is the same but for what cargo reads of the workspace it builds alone,
  which is ours: its members and its profiles (`inherited`);
- the lock is the same in the entries an image's packages reach (`lock_entries`), and in its own head;
- the rest of what the images are built from (`size_inputs.project`) is the same but for the pin.

Only what is known to reach no image is left out: a file, a table or a lock of another shape is a difference.

The candidate carries the base's generated tree, since the landing makes it, so the tree of the commit
proves nothing: `made` runs the action that makes it and writes each file's id with the commit it was made
at, and `--made` hands that to the judgement.

An engine package outside the images can still have moved, and a test then runs other code. The lanes
that run what uses it are named by the sources that name the package and the functions of
`scripts/run-ci.sh` that name those, and their receipts are the tests asked for. Where the inputs differ,
every lane the candidate moves is asked (`gate_ledger.make_plan`). A lane that runs by its own schedule
(class S) has no receipt here and is counted in the words, not judged.

## The table of cells

One tab-separated file per form of the library (`FORMS`), its head `# name<TAB>value`: `before` and `after`
(the commits measured), `form`, `cells` (the rows below), `links` (how many link orders each value is the mean
of), `setup`. A row is a cell's metric: its values at both commits and of the reference, and the ends of the
95 % interval of three differences, `change` (after - before), `gap_before` and `gap_after` (ours - the
reference's). An interval below 0 is won, above 0 lost, exactly 0 a tie, and one that holds 0 undecided. The door reads the
verdict from the interval and answers UNKNOWN where the table's own word is another.

- A cell is newly behind when it was not lost before, is lost after, and its change is above 0.
- The stack is `stack-peak` of the two sessions, and what a process holds `memory`: neither may change above 0.
- A miss count moves with the order of the link (`BY_LAYOUT`), so one read under fewer than `LINKS` orders is
  no verdict: equal under two orders, it says nothing of the twenty. The door asks for them, and names
  the cells that would be newly behind if the values stood.
"""

from __future__ import annotations

import argparse
import math
import posixpath
import re
import subprocess
import sys
from collections.abc import Callable, Iterable
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gate_ledger  # noqa: E402
import git_tree  # noqa: E402
import lane_digest  # noqa: E402
import lane_graph  # noqa: E402
import runci_plan  # noqa: E402
import sce_autoroll  # noqa: E402
import size_inputs  # noqa: E402
import size_verdict  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
ENGINE = sce_autoroll.SUBMODULE
LOCK = sce_autoroll.COMPILE_LOCK
RUNCI = "scripts/run-ci.sh"
#: The generated tree, and the action that makes it.
GENERATED, ACTION = "out/", "regen-codegen"
IMAGES = ("nostd", "pdef", "api", "ship")
FORMS = ("st-default", "st-profile", "mt-default", "mt-profile")
#: The files of a package another build tool reads and cargo does not: Bazel's.
OTHER_TOOLS = frozenset(("BUILD.bazel",))
#: What a workspace's manifest says of the build of that workspace: no package of it built as another
#: workspace's dependency is built by it.
OF_ITS_OWN_BUILD = {"": ("profile",), "workspace": ("members", "default-members", "exclude")}
#: How many link orders the mean of a value the layout moves is taken over.
LINKS = 20
#: The metrics the layout of a link moves, whatever its values under a few orders say.
BY_LAYOUT = frozenset(("L1-misses", "LL-misses", "mispredicts"))
#: The metrics neither of which may grow, and what each row is one of.
HELD = {"stack-peak": "the stack", "memory": "the memory"}
METRICS = BY_LAYOUT | set(HELD) | {"Ir", "system-calls", "allocations", "allocated-bytes", "heap-peak"}
#: The rows of the held metrics a table is not whole without.
HELD_ROWS = (("session-1", "stack-peak"), ("session-2", "stack-peak"), ("open", "memory"), ("run", "memory"))
#: The words of a cell the door reads against the reference, and of one the table only keeps.
JUDGED, KEPT = frozenset(("won", "tie", "undecided", "lost")), frozenset(("recorded", "set-aside"))
SPANS = ("change", "gap_before", "gap_after")
COLUMNS = ("cell", "metric", "before", "after", "peer", "verdict_before", "verdict_after",
           *(f"{span}{end}" for span in SPANS for end in ("", "_lo", "_hi")))
HEAD = ("before", "after", "form", "cells", "links", "setup")
#: How many names one line of the answer holds.
SHOWN = 6
MAY_MOVE, BLOCKED, UNKNOWN = 0, 1, 2


class Unread(Exception):
    """Something the door was handed that it cannot read, with what is wrong with it."""


@dataclass
class Answer:
    """What was read of the candidate: what does not hold, what was not read, and what was."""

    blocks: list[str] = field(default_factory=list)
    unknown: list[str] = field(default_factory=list)
    said: list[str] = field(default_factory=list)

    def code(self) -> int:
        return BLOCKED if self.blocks else UNKNOWN if self.unknown else MAY_MOVE


def some(names: Iterable[str]) -> str:
    names = list(names)
    return ", ".join(names[:SHOWN]) + (f" and {len(names) - SHOWN} more" if len(names) > SHOWN else "")


# -- the inputs ---------------------------------------------------------------------------------------


def engine_packages(*trees) -> dict[str, set[str]]:
    """Each package of the engine's workspace and the directories it has in any of `trees`."""
    found: dict[str, set[str]] = {}
    for tree in trees:
        root = tree.text("Cargo.toml")
        if root is None:
            raise Unread(f"the engine has no Cargo.toml at {tree.commit[:12]}")
        for member in sce_autoroll.workspace_members(root):
            pattern = re.compile(re.escape(member).replace(r"\*", "[^/]+") + r"/Cargo\.toml")
            for path in tree.entries:
                name = sce_autoroll.package_name(tree.text(path) or "") if pattern.fullmatch(path) else None
                if name:
                    found.setdefault(name, set()).add(path.rpartition("/")[0])
    return found


def unread(path: str, place: str, *trees) -> bool:
    """Whether cargo reads nothing of `path` as it builds the package in `place`, in any of `trees`: a file
    of another tool's, where the package runs no build script, which may read any file, and neither its manifest
    nor a source of it names the file or takes in a directory."""
    if posixpath.basename(path) not in OTHER_TOOLS:
        return False
    names = re.compile(rf"{re.escape(posixpath.basename(path))}|\binclude_dir!")
    package = lane_graph.Package("", place, "", "", "", (place,), (), False)
    for tree in trees:
        manifest = f"{place}/Cargo.toml"
        if manifest in tree.entries and lane_graph.runs_build_script(tree, package):
            return False
        sources = [one for one in tree.under(place) if one.endswith(".rs") and sce_autoroll._built_part_of(one, place)]
        if any(names.search(tree.text(one) or "") for one in (manifest, *sources)):
            return False
    return True


def moved_packages(before, after) -> set[str]:
    """The engine's packages whose files a dependent builds differ between two of its trees. The templates
    are the generator's own, wherever they lie."""
    changed = [path for path in before.entries.keys() | after.entries.keys()
               if before.entries.get(path) != after.entries.get(path)]
    moved = {name for name, places in engine_packages(before, after).items()
             if any(sce_autoroll._built_part_of(path, place) and not unread(path, place, before, after)
                    for path in changed for place in places)}
    if any(path.startswith(sce_autoroll.TEMPLATES) for path in changed):
        moved.add(sce_autoroll.GENERATOR_PACKAGE)
    return moved


def inherited(manifest: str) -> dict:
    """A workspace's manifest without what it says of its own build (`OF_ITS_OWN_BUILD`): what a package of
    it takes from it wherever it is built, and every table the door does not know."""
    said = lane_graph.read_toml(manifest)
    for table, names in OF_ITS_OWN_BUILD.items():
        held = said.get(table) if table else said
        for name in names if isinstance(held, dict) else ():
            held.pop(name, None)
    return said


def manifest_moved(before: str, after: str) -> bool:
    if before == after:
        return False
    try:
        return inherited(before) != inherited(after)
    except lane_graph.TomlError:
        return True


def lock_entries(lock: str) -> dict[str, tuple]:
    """The entries of a lock the packages `size_inputs.BUILT` reach, each by its name, version and source, with
    every field of it and the entries it depends on; and its head, whose words hold for each. An entry is
    not read by how it names another, which a second version of that name changes."""
    head, *tables = lock.split("[[package]]")
    if re.search(r"^\s*\[", head + "".join(re.sub(_LISTED, "", table) for table in tables), re.M):
        raise lane_graph.GraphError("a table of another kind than [[package]]")
    read = lane_graph.parse_lock(lock, LOCK)
    by_name: dict[str, list[dict]] = {}
    for entry in read:
        by_name.setdefault(entry["name"], []).append(entry)
    fields = {lane_graph._key(entry): re.sub(_LISTED, "", table).strip() for entry, table in zip(read, tables, strict=True)}
    todo = [entry for name in size_inputs.BUILT for entry in by_name.get(name, ())]
    if not todo:
        raise lane_graph.GraphError("no package an image is built from")
    out: dict[str, tuple] = {"its head": (head.strip(),)}
    while todo:
        entry = todo.pop()
        key = lane_graph._key(entry)
        if key not in out:
            on = [lane_graph._dep_target(one, by_name, LOCK) for one in entry["dependencies"]]
            out[key] = (fields[key], frozenset(map(lane_graph._key, on)))
            todo += on
    return out


#: The list of what an entry of a lock depends on, whose brackets open no table.
_LISTED = re.compile(r"^dependencies\s*=\s*\[.*?\]", re.S | re.M)


def lock_apart(before: str, after: str) -> list[str]:
    """The entries of a lock an image is built from that differ between two of them."""
    if before == after:
        return []
    try:
        was, now = lock_entries(before), lock_entries(after)
    except lane_graph.GraphError as why:
        return [f"what does not read ({why})"]
    return sorted(key for key in was.keys() | now.keys() if was.get(key) != now.get(key))


def pin_of(tree) -> str:
    entry = tree.entries.get(ENGINE)
    if entry is None or entry.kind != "commit":
        raise Unread(f"{tree.commit[:12]} has no {ENGINE}")
    return entry.oid


def listed(tree) -> dict[str, str]:
    """The generated files a commit carries, each with its blob's id."""
    return {path: entry.oid for path, entry in tree.entries.items() if path.startswith(GENERATED)}


def read_made(text: str, head: str, pin: str) -> dict[str, str]:
    """The generated files of a statement `made` wrote, each with its blob's id."""
    said: dict[str, str] = {}
    files: dict[str, str] = {}
    for line in text.splitlines():
        first, tab, second = line.partition("\t")
        if not tab:
            raise Unread(f"the statement of the generated tree holds a line with no value: {line!r}")
        if first.startswith("# "):
            said[first[2:]] = second
        else:
            files[second] = first
    if said.get("head") != head or said.get("pin") != pin or said.get("action") != ACTION:
        raise Unread(f"the statement of the generated tree is of {said.get('head', 'no commit')[:12]} with the engine at "
                     f"{said.get('pin', 'none')[:12]}, not of the candidate {head[:12]} with it at {pin[:12]}")
    if not files:
        raise Unread("the statement of the generated tree names no file")
    return files


@dataclass
class Inputs:
    """What the candidate builds from against the base: `differ` why it is not the same (none where it is),
    and the engine's packages that moved, those an image is linked with and those it is not."""

    differ: list[str]
    linked: set[str]
    beside: set[str]
    files: int = 0


def inputs(base, head, engine_base, engine_head, made: dict[str, str] | None, built_base: dict, built_head: dict) -> Inputs:
    """`built_*`: the entries an image is built from at each side (`size_inputs.project`)."""
    lock = head.text(LOCK)
    if lock is None:
        raise Unread(f"{head.commit[:12]} has no {LOCK}")
    held = sce_autoroll.path_packages(lock)
    moved = moved_packages(engine_base, engine_head)
    engine = set(engine_packages(engine_base, engine_head)) & held
    images = set().union(*(sce_autoroll.lock_closure(lock, name) for name in size_inputs.BUILT if name in held))
    # A package that depends on one that moved is another build too: what the generator writes into it is.
    reached = {name for name in engine if sce_autoroll.lock_closure(lock, name) & moved}
    out = Inputs([], reached & images, reached - images)
    if out.linked:
        out.differ.append(f"the engine's {some(sorted(out.linked))}, which an image is linked with, moved")
    if manifest_moved(engine_base.text("Cargo.toml") or "", engine_head.text("Cargo.toml") or ""):
        out.differ.append("the engine's workspace manifest moved in what its packages inherit")
    entries = lock_apart(base.text(LOCK) or "", lock)
    if entries:
        out.differ.append(f"{len(entries)} entries of the lock an image is built from differ: {some(entries)}")
    apart = sorted(path for path in built_base.keys() | built_head.keys()
                   if path not in (ENGINE, LOCK) and not path.startswith(GENERATED) and built_base.get(path) != built_head.get(path))
    if apart:
        out.differ.append(f"{len(apart)} other file(s) an image is built from differ: {some(apart)}")
    if made is None:
        out.differ.append("the generated tree was not made at the candidate's pin (pin_door.py made, then --made)")
    else:
        was = listed(base)
        out.files = len(made)
        other = sorted(path for path in was.keys() | made.keys() if was.get(path) != made.get(path))
        if other:
            out.differ.append(f"{len(other)} of {len(was.keys() | made.keys())} generated file(s) differ: {some(other)}")
    return out


# -- the lanes that run what moved beside the images ----------------------------------------------------


def users(tree, packages: set[str]) -> set[str]:
    """The words a lane names what runs one of `packages` by: a package of the workspace whose library uses
    it, and each test module whose source does, transitively over the libraries."""
    manifests: dict[str, tuple[str, str]] = {}
    for path in tree.entries:
        if path.startswith("crates/") and path.endswith("/Cargo.toml"):
            text = tree.text(path) or ""
            name = sce_autoroll.package_name(text)
            if name:
                manifests[name] = (path.rpartition("/")[0], text)
    words: set[str] = set()
    todo = sorted(packages)
    seen = set(todo)
    while todo:
        used = todo.pop()
        named = re.compile(rf"^\s*(?:{re.escape(used)}\s*[=.]|\[.*dependencies\.{re.escape(used)}\]|.*package\s*=\s*\"{re.escape(used)}\")", re.M)
        ident = re.compile(rf"\b{re.escape(used.replace('-', '_'))}\b")
        for name, (place, text) in manifests.items():
            if not named.search(text):
                continue
            sources = [path for path in tree.under(place)
                       if path.endswith(".rs") and ident.search(tree.text(path) or "")]
            words |= {Path(path).stem for path in sources if path.startswith(f"{place}/tests/")} - {"main", "mod"}
            if any(path.startswith(f"{place}/src/") for path in sources) and name not in seen:
                seen.add(name)
                words.add(name)
                todo.append(name)
    return words


def lanes_of(runci: str, words: set[str]) -> dict[str, set[str]]:
    """The lanes of a dispatch script whose functions name one of `words`, each with those they name."""
    funcs = lane_digest.parse_shell(runci).funcs
    out: dict[str, set[str]] = {}
    for m in runci_plan.DISPATCH.finditer(runci):
        text = "\n".join(funcs[name] for name in lane_digest.function_closure(funcs, {m.group(2)}))
        named = set(re.findall(r"[\w-]+", text)) & words
        if named:
            out[m.group(1)] = named
    return out


# -- the four conditions ------------------------------------------------------------------------------


def judge_tests(answer: Answer, read: dict[str, str | None], why: str) -> None:
    """`read`: each lane asked and what its receipts at the candidate's digest say together."""
    failed = sorted(lane for lane, verdict in read.items() if verdict == "fail")
    absent = sorted(lane for lane, verdict in read.items() if verdict not in ("pass", "fail"))
    if failed:
        answer.blocks.append(f"tests: {len(failed)} lane(s) failed at the candidate: {some(failed)}")
    if absent:
        answer.unknown.append(f"tests: {len(absent)} lane(s) have no pass at the candidate's digest: {some(absent)}; "
                              "scripts/verify-once.sh runs them and keeps their receipts")
    if not failed and not absent:
        answer.said.append(f"tests: {len(read)} lane(s) passed at the candidate, {why}")


def judge_image(answer: Answer, image: str, bases: list, heads: list) -> None:
    """One image, from the receipts kept of it at each side: a pair of one set of tools is read."""
    pair = next(((b, h) for b in bases for h in heads if not size_verdict.unlike(b, h)), None)
    if pair is None:
        have = "no receipt" if not bases or not heads else "no two receipts of one set of tools"
        answer.unknown.append(f"images: {image} has {have} at the base and the candidate; scripts/size-verdict.sh {image} makes them")
        return
    base, head = pair
    flash, ram = head.flash() - base.flash(), head.ram() - base.ram()
    line = f"images: {image} {flash:+d} bytes, RAM {ram:+d}"
    (answer.blocks if flash > 0 or ram > 0 else answer.said).append(line)


@dataclass
class Row:
    cell: str
    metric: str
    words: dict[str, str]
    #: The value of each number of the row, by its column.
    of: dict[str, float]

    @property
    def name(self) -> str:
        return f"{self.cell} {self.metric}"

    def verdict(self, span: str) -> str:
        lo, hi = self.of[f"{span}_lo"], self.of[f"{span}_hi"]
        return "won" if hi < 0 else "lost" if lo > 0 else "tie" if lo == hi == 0 else "undecided"

    def by_layout(self) -> bool:
        return self.metric in BY_LAYOUT or any(self.of[f"{s}_lo"] != self.of[f"{s}_hi"] for s in SPANS)

    def newly_behind(self) -> bool:
        return self.verdict("gap_after") == "lost" != self.verdict("gap_before") and self.of["change_lo"] > 0


@dataclass
class Table:
    head: dict[str, str]
    rows: list[Row]


def read_table(text: str) -> Table:
    """One form's table, each figure read and held to the others of its row; Unread names the first that is not."""
    said: dict[str, str] = {}
    lines = text.splitlines()
    while lines and lines[0].startswith("# "):
        name, _, value = lines.pop(0)[2:].partition("\t")
        said[name] = value
    lacks = [name for name in HEAD if not said.get(name)]
    if lacks:
        raise Unread(f"its head has no {', '.join(lacks)}")
    if not said["cells"].isdigit() or not said["links"].isdigit():
        raise Unread(f"its head counts {said['cells']!r} cells under {said['links']!r} link orders")
    columns = lines[0].split("\t") if lines else []
    absent = [name for name in COLUMNS if name not in columns]
    if absent:
        raise Unread(f"it has no column {some(absent)}")
    rows: list[Row] = []
    seen: set[str] = set()
    for line in lines[1:]:
        cells = line.split("\t")
        if len(cells) != len(columns):
            raise Unread(f"a row of {len(cells)} values under {len(columns)} columns: {line[:60]!r}")
        words = dict(zip(columns, cells))
        row = Row(words["cell"], words["metric"], words, {})
        if row.metric not in METRICS:
            raise Unread(f"{row.name}: a metric the door does not know")
        if row.name in seen:
            raise Unread(f"{row.name} is there twice")
        seen.add(row.name)
        for name in ("before", "after", "peer", *COLUMNS[7:]):
            try:
                row.of[name] = float(words[name])
            except ValueError:
                raise Unread(f"{row.name}: {name} is {words[name]!r}, not measured") from None
            if not math.isfinite(row.of[name]):
                raise Unread(f"{row.name}: {name} is {words[name]!r}")
        hold(row)
        rows.append(row)
    if len(rows) != int(said["cells"]):
        raise Unread(f"it holds {len(rows)} rows and its head says {said['cells']}")
    gone = [f"{cell} {metric}" for cell, metric in HELD_ROWS if f"{cell} {metric}" not in seen]
    if gone:
        raise Unread(f"it has no row {some(gone)}")
    return Table(said, rows)


def written(value: float) -> float:
    """How far a figure may lie from what it was read as: it is written to three places and six digits."""
    return max(0.0005, 0.5 * 10.0 ** (math.floor(math.log10(abs(value))) - 5)) if value else 0.0005


def hold(row: Row) -> None:
    """The figures of one row against each other: a table whose words and values disagree is not read."""
    of = row.of
    for span, value in (("change", of["after"] - of["before"]), ("gap_before", of["before"] - of["peer"]),
                        ("gap_after", of["after"] - of["peer"])):
        off = 1.01 * (written(of[span]) + sum(written(of[side]) for side in ("before", "after", "peer")))
        if abs(of[span] - value) > off or not of[f"{span}_lo"] - off <= of[span] <= of[f"{span}_hi"] + off:
            raise Unread(f"{row.name}: {span} is {row.words[span]} of [{row.words[f'{span}_lo']}, "
                         f"{row.words[f'{span}_hi']}], and its values differ by {value:.3f}")
    before, after = row.words["verdict_before"], row.words["verdict_after"]
    for word, span in ((before, "gap_before"), (after, "gap_after")):
        if word not in JUDGED | KEPT:
            raise Unread(f"{row.name}: {word!r} is no verdict the door knows")
        if word in JUDGED and word != row.verdict(span):
            raise Unread(f"{row.name}: the table says {word}, and its interval {row.verdict(span)}")
    if (before in KEPT or after in KEPT) and before != after:
        raise Unread(f"{row.name}: {before} before and {after} after, so one side alone is judged")


def judge_table(answer: Answer, table: Table) -> None:
    form, links = table.head["form"], int(table.head["links"])
    asked = [row for row in table.rows if links < LINKS and row.by_layout()]
    left_out = {row.name for row in asked}
    held = [row for row in table.rows if row.metric in HELD and row.name not in left_out]
    grew = [row for row in held if row.of["change_lo"] > 0]
    behind = [row for row in table.rows if row.metric not in HELD and row.words["verdict_after"] in JUDGED and row.newly_behind()]
    answer.blocks += [f"{HELD[row.metric]} of {form}: {row.cell} {row.words['before']} -> {row.words['after']} "
                      f"({row.of['change']:+g})" for row in grew]
    lost = [row for row in behind if row.name not in left_out]
    answer.blocks += [f"cells of {form}: {row.name} is newly behind, {row.words['before']} -> {row.words['after']} "
                      f"against {row.words['peer']}" for row in lost]
    if asked:
        would = [row.name for row in behind if row.name in left_out]
        answer.unknown.append(
            f"cells of {form}: {len(asked)} value(s) the layout of a link moves were read under {links} link order(s), "
            f"which is no verdict; measure them under {LINKS}"
            + (f" ({some(would)}: newly behind if these values stood)" if would else ""))
    if not grew:
        answer.said.append(f"the stack and the memory of {form}: none of {len(held)} grew")
    if not lost and not asked:
        open_ = sum(row.words["verdict_after"] in JUDGED and row.verdict("gap_after") == "undecided" for row in table.rows)
        answer.said.append(f"cells of {form}: none of {len(table.rows)} is newly behind ({open_} undecided)")


def judge_tables(answer: Answer, texts: dict[str, str], base: str, head: str) -> None:
    """`texts`: each file handed in, by its name."""
    forms: set[str] = set()
    for name, text in sorted(texts.items()):
        try:
            table = read_table(text)
            form = table.head["form"]
            if form not in FORMS or form in forms:
                raise Unread(f"its form is {form}, " + ("which another table is of" if form in forms else "which the door does not know"))
            if (table.head["before"], table.head["after"]) != (base, head):
                raise Unread(f"it measures {table.head['before'][:12]} against {table.head['after'][:12]}, "
                             f"not {base[:12]} against {head[:12]}")
        except Unread as why:
            answer.unknown.append(f"cells: {name} does not read: {why}")
            continue
        forms.add(form)
        judge_table(answer, table)
    lacks = [form for form in FORMS if form not in forms]
    if lacks:
        answer.unknown.append(f"stack and cells: no table that reads of {', '.join(lacks)}")


# -- the door -----------------------------------------------------------------------------------------


def git(root: Path, *words: str) -> str:
    done = subprocess.run(["git", "-C", str(root), *words], capture_output=True, text=True, env=git_tree.clean_env())
    if done.returncode:
        raise Unread(f"git {' '.join(words[:2])}: {done.stderr.strip()}")
    return done.stdout.strip()


def receipts(directory: Path, tree: str, image: str) -> list:
    """The receipts kept of one image at one tree that read, whatever tools built each."""
    out = []
    for path in sorted((directory / tree).glob(f"{image}.{size_verdict.FORM}.*")):
        try:
            out.append(size_verdict.Receipt(path.read_text(encoding="utf-8"), str(path)))
        except (OSError, size_verdict.Unreadable) as err:
            print(f"pin-door: {err}", file=sys.stderr)
    return out


def lane_verdicts(root: Path, head: str, only: set[str]) -> dict[str, str | None]:
    """What the receipts of each unit of the lanes `only` say together at the candidate's digest."""
    return {unit["id"]: gate_ledger.standing(gate_ledger.verdicts_of(gate_ledger.receipts(root, unit["id"], unit["digest"])))
            for unit in lane_digest.keyed_lanes(root, head, sorted(only))}


def judge(root: Path, base_rev: str | None, head_rev: str, made: Path | None, pairs: list[Path], kept: Path) -> Answer:
    answer = Answer()
    head_id = git(root, "rev-parse", f"{head_rev}^{{commit}}")
    base_id = git(root, "merge-base", base_rev or "origin/main", head_id) if base_rev is None else git(root, "rev-parse", f"{base_rev}^{{commit}}")
    base, head = git_tree.GitTree(root, base_id), git_tree.GitTree(root, head_id)
    pins = pin_of(base), pin_of(head)
    if pins[0] == pins[1]:
        raise Unread(f"{head_id[:12]} holds the engine at {pins[1][:12]}, as its base does: no pin moves")
    engine = [git_tree.GitTree(root / ENGINE, pin) for pin in pins]
    built = [size_inputs.project(tree).entries for tree in (base, head)]
    files = read_made(made.read_text(encoding="utf-8"), head_id, pins[1]) if made else None
    got = inputs(base, head, *engine, files, *built)
    if got.beside:
        answer.said.append(f"beside the images: the engine's {some(sorted(got.beside))} moved")
    if got.differ:
        answer.said += [f"measured, since the inputs are not shown the same: {why}" for why in got.differ]
        plan = gate_ledger.make_plan(root, gate_ledger.LaneDigest(root), "changed", base_id, head_id)
        read = {row.id: "pass" if row.state == "inherited" else row.stands for row in plan.rows if row.state not in ("unchanged", "deferred")}
        judge_tests(answer, read, "each lane its change moves")
        own = sum(row.state == "deferred" for row in plan.rows)
        answer.said.append(f"tests: {own} lane(s) run by their own schedule and are not judged here")
        trees = [git(root, "rev-parse", f"{side}^{{tree}}") for side in (base_id, head_id)]
        for image in IMAGES:
            judge_image(answer, image, *(receipts(kept, tree, image) for tree in trees))
        judge_tables(answer, {path.name: path.read_text(encoding="utf-8") for path in pairs}, base_id, head_id)
        return answer
    answer.said.append(f"images, RAM, stack and cells: the base's, since the {got.files} generated files, the engine's "
                       "packages an image is linked with and every other input of one are the same in every byte")
    judge_beside(answer, head, got.beside, lambda lanes: lane_verdicts(root, head_id, lanes))
    return answer


def judge_beside(answer: Answer, head, beside: set[str], verdicts: Callable[[set[str]], dict[str, str | None]]) -> None:
    """The tests of a candidate that builds the same images: those of what moved beside them."""
    if not beside:
        answer.said.append("tests: nothing a lane builds moved")
        return
    words = users(head, beside)
    lanes = lanes_of(head.text(RUNCI) or "", words)
    if not words:
        answer.said.append(f"tests: no source of the workspace names {some(sorted(beside))}")
    elif not lanes:
        answer.unknown.append(f"tests: no lane names what uses {some(sorted(beside))} ({some(sorted(words))})")
    else:
        judge_tests(answer, verdicts(set(lanes)), "those that run what moved beside the images")


def make(root: Path, out: Path, run: Callable[[list[str]], int]) -> None:
    """Makes the generated tree at the checkout's commit and writes what it is to `out`."""
    if git(root, "status", "--porcelain"):
        raise Unread("the checkout is not the commit it stands at: commit, or set its submodules")
    head = git(root, "rev-parse", "HEAD")
    pin = pin_of(git_tree.GitTree(root, head))
    if git(root / ENGINE, "rev-parse", "HEAD") != pin:
        raise Unread(f"{ENGINE} is checked out at another commit than {pin[:12]}, the candidate's")
    status = run(["bx", "--actions", "--", ACTION])
    if status:
        raise Unread(f"{ACTION} ended with {status}: nothing is said of the generated tree")
    files = sorted(path for path in (root / GENERATED).rglob("*") if path.is_file())
    lines = [f"# head\t{head}", f"# pin\t{pin}", f"# action\t{ACTION}",
             *(f"{git_tree.blob_id(path.read_bytes())}\t{path.relative_to(root).as_posix()}" for path in files)]
    out.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"pin-door: {len(files)} generated files of {head[:12]}: {out}")


def render(answer: Answer) -> str:
    word = {MAY_MOVE: "MAY MOVE", BLOCKED: "BLOCKED", UNKNOWN: "UNKNOWN"}[answer.code()]
    return "\n".join([f"pin-door: {word}", *(f"  blocks:  {line}" for line in answer.blocks),
                      *(f"  unknown: {line}" for line in answer.unknown), *(f"  read:    {line}" for line in answer.said)])


# -- selftest -----------------------------------------------------------------------------------------

_BEFORE, _AFTER = "a" * 40, "b" * 40


def _table(form: str = "st-default", links: int = LINKS, rows: Iterable[tuple] = (), **head: str) -> str:
    """A table of one form: the held rows as they were, and `rows` of (cell, metric, before, after, peer) with
    the half-width of each interval, 0 where it is not named; a row named twice takes the later one."""
    made = {f"{c} {m}": (c, m, 4000, 4000, 9000) for c, m in HELD_ROWS}
    made.update((f"{r[0]} {r[1]}", r) for r in rows)
    said = {"before": _BEFORE, "after": _AFTER, "form": form, "cells": str(len(made)), "links": str(links), "setup": "one", **head}
    lines = [f"# {name}\t{value}" for name, value in said.items() if value] + ["\t".join(COLUMNS)]
    for cell, metric, before, after, peer, *half in made.values():
        spans = [(value, value - (half or [0])[0], value + (half or [0])[0])
                 for value in (after - before, before - peer, after - peer)]
        words = ["won" if hi < 0 else "lost" if lo > 0 else "tie" if lo == hi == 0 else "undecided" for _v, lo, hi in spans]
        lines.append("\t".join(map(str, (cell, metric, before, after, peer, words[1], words[2], *(n for s in spans for n in s)))))
    return "\n".join(lines) + "\n"


def _of(*texts: str) -> Answer:
    answer = Answer()
    judge_tables(answer, {f"t{at}": text for at, text in enumerate(texts)}, _BEFORE, _AFTER)
    return answer


def _forms(**one: object) -> list[str]:
    """The four forms' tables, the first of them made with `one`."""
    return [_table(FORMS[0], **one), *(_table(form) for form in FORMS[1:])]


def _locked(name: str, *on: str, version: str = "0.1.0", more: str = "") -> str:
    listed = "dependencies = [\n" + "".join(f' "{one}",\n' for one in on) + "]\n" if on else ""
    return f'\n[[package]]\nname = "{name}"\nversion = "{version}"\n{more}{listed}'


_CRATES = 'source = "registry+crates"\nchecksum = "{}"\n'.format
_LOCK = ("version = 4\n" + _locked("wz-capi-pico", "eng-codec") + _locked("eng-codec", "log")
         + _locked("log", version="0.4.1", more=_CRATES("1a")) + _locked("sce-build")
         + _locked("eng-mesh", "sce-build") + _locked("wz-client", "eng-mesh"))
_RUNCI = ('layer_m() {\n    _helper\n}\n\n_helper() {\n    cargo test -p wz-tests -- the_client_meets_the_kit\n}\n\n'
          'layer_o() {\n    cargo test -p wz-tests -- another\n}\n\nrun_layer M layer_m || overall=1\nrun_layer O layer_o || overall=1\n')


def _wz(pin: str, files: dict[str, str] | None = None) -> git_tree.MemoryTree:
    return git_tree.MemoryTree({
        LOCK: _LOCK, RUNCI: _RUNCI, "out/a.rs": "fn a() {}\n",
        "crates/wz-client/Cargo.toml": '[package]\nname = "wz-client"\n[dependencies]\neng-mesh = { path = "x" }\n',
        "crates/wz-client/src/lib.rs": "use eng_mesh::Inbox;\n",
        "crates/wz-tests/Cargo.toml": '[package]\nname = "wz-tests"\n[dev-dependencies]\nwz-client = { path = "x" }\n',
        "crates/wz-tests/tests/it/the_client_meets_the_kit.rs": "use wz_client::Client;\n",
        "crates/wz-tests/tests/it/another.rs": "fn other() {}\n", **(files or {})}, {ENGINE: pin})


def _engine(files: dict[str, str] | None = None) -> git_tree.MemoryTree:
    name = "[package]\nname = \"{}\"\n[target.'cfg(not(any(target_os = \"none\", loom)))'.dependencies]\nlog = \"0.4\"\n".format
    return git_tree.MemoryTree({
        "Cargo.toml": '[workspace]\nmembers = [\n  "rust/*",\n  "build",\n]\n',
        "rust/codec/Cargo.toml": name("eng-codec"), "rust/codec/src/lib.rs": "one", "rust/codec/tests/t.rs": "one",
        "rust/mesh/Cargo.toml": name("eng-mesh"), "rust/mesh/src/lib.rs": "one",
        "build/Cargo.toml": name("sce-build"), "build/src/lib.rs": "one",
        f"{sce_autoroll.TEMPLATES}rust.txt": "one", "docs/read.md": "one", **(files or {})})


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool, got: object = "") -> None:
        if not ok:
            failures.append(f"{what}: {got!r}")

    def of(after, made: dict | None, base: dict | None = None, head: dict | None = None, was=None, lock: str = _LOCK) -> Inputs:
        return inputs(_wz("1" * 40), _wz("2" * 40, {LOCK: lock}), was or _engine(), after, made, base or {}, head or {})

    # -- the inputs
    same = listed(_wz("1" * 40))
    unmoved = _engine({"docs/read.md": "two", "rust/codec/tests/t.rs": "two"})
    got = of(unmoved, same)
    expect("documents and tests of the engine are no input of an image", got == Inputs([], set(), set(), 1), got)
    # Red when the mesh is read as an image's, or its move as none.
    got = of(_engine({"rust/mesh/src/lib.rs": "two"}), same)
    expect("a package no image is linked with leaves the inputs the same", got == Inputs([], set(), {"eng-mesh"}, 1), got)
    for path in ("build/src/lib.rs", f"{sce_autoroll.TEMPLATES}rust.txt"):
        got = of(_engine({path: "two"}), same)
        expect(f"{path} moves the generator, and a package it writes into with it",
               not got.differ and got.beside == {"sce-build", "eng-mesh"}, got)
    got = of(_engine({"rust/codec/src/lib.rs": "two"}), same)
    expect("a package an image is linked with is measured", got.linked == {"eng-codec"} and len(got.differ) == 1, got)
    # A file of another build tool's. Red when one cargo may read is taken for one it does not.
    bazel = "rust/codec/BUILD.bazel"
    script = {"rust/codec/build.rs": "fn main() {}"}
    named = '[package]\nname = "eng-codec"\nbuild = "make.rs"\n'
    for what, path, beside_it, reads in (
            ("of a package with no build script", bazel, {}, False),
            ("a test of the package names", bazel, {"rust/codec/tests/t.rs": 'include_str!("../BUILD.bazel")'}, False),
            ("of a package with a build script", bazel, script, True),
            ("of a package whose manifest names its build script", bazel, {"rust/codec/Cargo.toml": named}, True),
            ("of a package whose manifest does not read", bazel, {"rust/codec/Cargo.toml": '[package]\nname = "eng-codec"\n=\n'}, True),
            ("a source of the package names", bazel, {"rust/codec/src/lib.rs": 'include_str!("../BUILD.bazel")'}, True),
            ("of a package that takes in a directory", bazel, {"rust/codec/src/lib.rs": 'include_dir!("$CARGO_MANIFEST_DIR")'}, True),
            ("of a kind the door does not know", "rust/codec/words.txt", {}, True),
            ("that is the package's manifest", "rust/codec/Cargo.toml", {}, True)):
        name = '[package]\nname = "eng-codec"\n'
        got = of(_engine({**beside_it, path: name + "# two\n"}), same, was=_engine({**beside_it, path: name}))
        expect(f"a moved file {what} is " + ("measured" if reads else "no input"),
               (got.linked, len(got.differ)) == (({"eng-codec"}, 1) if reads else (set(), 0)), got)
    got = of(_engine({bazel: "two", **script}), same, was=_engine({bazel: "one"}))
    expect("a build script at one side alone may read it", got.linked == {"eng-codec"}, got)

    # The engine's workspace manifest. Red when what a package inherits, or a table the door does not know, moves unseen.
    space = ('[workspace]\nmembers = [\n  "rust/*",\n  # the `generator\'s` "own"\n  "build",\n]\n[workspace.lints.rust]\n'
             "unexpected_cfgs = { level = \"warn\", check-cfg = ['cfg(loom)', 'cfg(kani)'] }\n[workspace.dependencies]\n"
             'data = { version = "=2.2.0", default-features = false, features = ["one"] }\n')
    for what, text, moves in (
            ("a member more", space.replace('"build"', '"build", "more"'), False), ("a member left out", space.replace("[workspace.lints", 'exclude = ["x"]\n[workspace.lints'), False),
            ("a profile", space + "[profile.dev.package.sce-build]\ndebug = false\n", False), ("a comment", "# read\n" + space, False),
            ("a package key", space + '[workspace.package]\nedition = "2024"\n', True),
            ("a dependency", space + 'log = "0.4"\n', True), ("a feature of a dependency", space.replace('["one"]', '["two"]'), True),
            ("a lint", space.replace("'cfg(kani)'", "'cfg(other)'"), True), ("a resolver", space.replace("members", 'resolver = "3"\nmembers'), True),
            ("a patch", space + '[patch.crates-io]\nlog = { path = "x" }\n', True), ("what does not read", space + "=\n", True)):
        got = of(_engine({"Cargo.toml": text}), same, was=_engine({"Cargo.toml": space}))
        expect(f"{what} in the engine's workspace manifest is " + ("an input" if moves else "none"),
               (len(got.differ) == 1 and "manifest" in got.differ[0]) if moves else not got.differ, got)

    # The lock. Red when an entry an image reaches moves unseen, or one it does not is measured.
    beside_log = _LOCK.replace(' "log",', ' "log 0.4.1",') + _locked("log", version="0.3.0", more=_CRATES("2b"))
    for what, text, moves in (
            ("a package no image reaches", _LOCK.replace(_locked("sce-build"), _locked("sce-build", "gen-core")) + _locked("gen-core"), False),
            ("a second version of a name, reached by neither", beside_log, False),
            ("the other version reached", beside_log.replace(' "log 0.4.1",', ' "log 0.3.0",'), True),
            ("another version", _LOCK.replace("0.4.1", "0.4.2"), True), ("another checksum", _LOCK.replace("1a", "1b"), True),
            ("another source", _LOCK.replace("registry+crates", "git+crates"), True),
            ("a dependency more", _LOCK.replace(' "log",', ' "log",\n "sce-build",'), True),
            ("a dependency more on what is reached", _LOCK.replace(' "eng-codec",', ' "eng-codec",\n "log",'), True),
            ("a dependency less", _LOCK.replace(_locked("eng-codec", "log"), _locked("eng-codec")), True),
            ("a field the door does not know", _LOCK.replace('checksum = "1a"\n', 'checksum = "1a"\nreplace = "x"\n'), True),
            ("another form of lock", _LOCK.replace("version = 4", "version = 5"), True),
            ("a table of another kind", _LOCK + '\n[[patch.unused]]\nname = "x"\n', True),
            ("a dependency it does not hold", _LOCK.replace(' "log",', ' "gone",'), True)):
        got = of(unmoved, same, lock=text)
        expect(f"{what} in the lock is " + ("an input" if moves else "none"),
               (len(got.differ) == 1 and "the lock" in got.differ[0]) if moves else not got.differ, got)
    changed = {LOCK: git_tree.Entry("100644", "blob", "4" * 40)}
    got = of(unmoved, same, head=changed)
    expect("the lock is judged by its entries", not got.differ, got)
    # Red when the generated tree a commit carries stands for the one its pin makes.
    got = of(unmoved, None)
    expect("a tree not made again is not the same", len(got.differ) == 1 and "not made" in got.differ[0], got)
    for what, files in (("changed", {"out/a.rs": "f" * 40}), ("new", {**same, "out/b.rs": "f" * 40}), ("gone", {"out/b.rs": same["out/a.rs"]})):
        got = of(unmoved, files)
        expect(f"a generated file {what} is measured", len(got.differ) == 1 and "generated file(s) differ" in got.differ[0], got)
    entry = git_tree.Entry
    got = of(unmoved, same, base={ENGINE: entry("160000", "commit", "1" * 40), "out/a.rs": entry("100644", "blob", "3" * 40)},
             head={ENGINE: entry("160000", "commit", "2" * 40)})
    expect("the pin and the carried generated tree are judged by their own", not got.differ, got)
    got = of(unmoved, same, head={"crates/x.rs": entry("100644", "blob", "3" * 40)})
    expect("another file of an image is measured", len(got.differ) == 1 and "crates/x.rs" in got.differ[0], got)

    # -- the statement of the generated tree
    head, pin = "c" * 40, "d" * 40
    said = f"# head\t{head}\n# pin\t{pin}\n# action\t{ACTION}\n{'e' * 40}\tout/a.rs\n"
    expect("a statement is each file's id", read_made(said, head, pin) == {"out/a.rs": "e" * 40})
    for what, text in (("of another commit", said.replace("c" * 40, "9" * 40)), ("of another pin", said.replace("d" * 40, "9" * 40)),
                       ("of no action", said.replace(f"# action\t{ACTION}\n", "")), ("of no file", said[:said.index("e" * 40)]),
                       ("with a line of no value", said + "word\n")):
        try:
            read_made(text, head, pin)
            expect(f"a statement {what} is refused", False)
        except Unread:
            pass

    # -- the lanes of what moved beside the images
    tree = _wz("2" * 40)
    words = users(tree, {"eng-mesh"})
    expect("a package is named by the library that uses it and the tests that use that one",
           words == {"wz-client", "the_client_meets_the_kit"}, words)
    lanes = lanes_of(_RUNCI, words)
    expect("a lane is named by the functions its own calls", lanes == {"M": {"the_client_meets_the_kit"}}, lanes)

    def beside(tree, moved: set[str], verdict: str | None) -> Answer:
        answer = Answer()
        judge_beside(answer, tree, moved, lambda asked: {unit: verdict for unit in asked})
        return answer

    for verdict, code in (("pass", MAY_MOVE), ("fail", BLOCKED), ("flaky", UNKNOWN), (None, UNKNOWN)):
        answer = beside(tree, {"eng-mesh"}, verdict)
        expect(f"a lane of what moved that says {verdict} is {code}", answer.code() == code, answer)
        expect(f"a lane that says {verdict} is named unless it passed", verdict == "pass" or ": M" in str(answer), answer)
    expect("nothing moved asks no test", beside(tree, set(), None).code() == MAY_MOVE)
    expect("a package no source names asks no test", beside(tree, {"eng-other"}, None).code() == MAY_MOVE)
    answer = beside(_wz("2" * 40, {RUNCI: _RUNCI.replace("the_client_meets_the_kit", "gone")}), {"eng-mesh"}, "pass")
    expect("what moved and no lane runs is unknown", answer.code() == UNKNOWN and "no lane" in answer.unknown[0], answer)

    # -- the images
    def image(flash: int, ram: int = 128, by: str = size_verdict.FINGERPRINT):
        return size_verdict.Receipt(size_verdict._receipt({".text": flash, ".bss": ram}, {"T a": 1}, by), "fixture")

    other = size_verdict.FINGERPRINT.replace("2.42", "2.43")
    for what, bases, heads, code in (
            ("as large", [image(96)], [image(96)], MAY_MOVE), ("smaller", [image(96)], [image(80)], MAY_MOVE),
            ("larger", [image(96)], [image(112)], BLOCKED), ("of more RAM", [image(96)], [image(80, 144)], BLOCKED),
            ("not made", [image(96)], [], UNKNOWN), ("of other tools", [image(96)], [image(96, by=other)], UNKNOWN),
            ("whose pair is the second", [image(96, by=other), image(96)], [image(112)], BLOCKED)):
        answer = Answer()
        judge_image(answer, "nostd", bases, heads)
        expect(f"an image {what} is {code}", answer.code() == code, answer)

    # -- the tables
    expect("four forms with nothing moved may move", _of(*_forms()).code() == MAY_MOVE, _of(*_forms()))
    answer = _of(*_forms()[1:])
    expect("a form with no table is unknown", answer.code() == UNKNOWN and FORMS[0] in answer.unknown[0], answer)
    expect("no table is unknown", _of().code() == UNKNOWN)
    # Red when a loss that was there, one the change did not make or one not told from 0 is a new one.
    for what, row, code in (
            ("newly behind", ("get", "Ir", 100, 110, 105), BLOCKED), ("from a tie", ("get", "Ir", 100, 101, 100), BLOCKED),
            ("behind before", ("get", "Ir", 107, 110, 105), MAY_MOVE), ("ahead still", ("get", "Ir", 100, 104, 105), MAY_MOVE),
            ("now a tie", ("get", "Ir", 100, 105, 105), MAY_MOVE),
            ("newly behind past the error", ("get", "L1-misses", 100, 110, 105, 2), BLOCKED),
            ("within the error", ("get", "L1-misses", 100, 106, 105, 2), MAY_MOVE),
            ("of a stack that grew", ("session-1", "stack-peak", 3592, 3624, 9000), BLOCKED),
            ("of a stack that shrank", ("session-1", "stack-peak", 3592, 3560, 3000), MAY_MOVE),
            ("of memory that grew", ("run", "memory", 4096, 8192, 90000), BLOCKED)):
        answer = _of(*_forms(rows=[row]))
        expect(f"a cell {what} is {code}", answer.code() == code, answer)
    # A pin whose stack grew and whose misses were read under two orders. Red when two orders judge a miss count, or
    # when the answer they lack hides the one that was read.
    pair = [("session-1", "stack-peak", 3592, 3624, 3000), ("token", "L1-misses", 582, 605.375, 566, 17),
            ("cancel", "LL-misses", 0, 0.125, 0), ("ended", "L1-misses", 700, 706, 705, 9)]
    answer = _of(*_forms(links=2, rows=pair))
    expect("a stack that grew blocks whatever else is not read",
           answer.code() == BLOCKED and len(answer.blocks) == 1 and "3592 -> 3624" in answer.blocks[0], answer)
    expect("misses under two orders ask for twenty and name those that would be behind",
           len(answer.unknown) == 1 and "3 value(s)" in answer.unknown[0]
           and f"measure them under {LINKS} (token L1-misses, cancel LL-misses: newly" in answer.unknown[0], answer.unknown)
    expect("with the stack held they are unknown", _of(*_forms(links=2, rows=pair[1:])).code() == UNKNOWN)
    answer = _of(*_forms(rows=pair[1:]))
    expect("under twenty the same are judged", answer.code() == BLOCKED and len(answer.blocks) == 2, answer)

    whole = _table(rows=[("get", "Ir", 100, 104, 105)])
    for what, text, why in (
            ("a table of another commit", _table(after="9" * 40), "not aaaaaaaaaaaa against bbbbbbbbbbbb"),
            ("a form the door does not know", _table("st-other"), "does not know"), ("a form twice", _table(FORMS[1]), "another table is of"),
            ("a table cut short", _table(cells="9"), "its head says 9"), ("a head with no setup", _table(setup=""), "no setup"),
            ("a table with no column", whole.replace("change_lo", "other"), "no column change_lo"),
            ("a row cut short", whole.rpartition("\t")[0], "under"),
            ("a word that is not its interval's", whole.replace("\twon\twon\t4\t", "\twon\tlost\t4\t"), "its interval won"),
            ("a value not measured", whole.replace("get\tIr\t100", "get\tIr\t"), "not measured"),
            ("a value that is no number", whole.replace("get\tIr\t100", "get\tIr\tnan"), "nan"),
            ("a difference its values do not have", whole.replace("\twon\twon\t4\t", "\twon\twon\t1\t"), "change is 1"),
            ("a metric it does not know", whole.replace("\tIr\t", "\tseconds\t"), "a metric"),
            ("one side set aside", whole.replace("\twon\twon\t4\t", "\twon\tset-aside\t4\t"), "one side alone"),
            ("a verdict it does not know", whole.replace("\twon\twon\t4\t", "\tgood\tgood\t4\t"), "no verdict"),
            ("a cell twice", whole.replace("# cells\t5", "# cells\t6") + whole.splitlines()[-1] + "\n", "twice"),
            ("a table with no stack", _table().replace("session-1\t", "session-9\t"), "no row session-1 stack-peak")):
        answer = _of(text, *(_table(form) for form in FORMS[1:]))
        expect(f"{what} is unknown", answer.code() == UNKNOWN and any(why in line for line in answer.unknown), answer)
    # Red when a figure is held to more places than it is written to.
    rounded = _table(rows=[("get", "Ir", 1125.875, 1125.875, 9000)]).replace("\t1125.875\t1125.875\t", "\t1125.88\t1125.88\t")
    expect("a figure of six digits is held to six", _of(rounded, *(_table(form) for form in FORMS[1:])).code() == MAY_MOVE)
    kept = _table(rows=[("get", "Ir", 100, 110, 105)]).replace("\twon\tlost\t", "\trecorded\trecorded\t")
    expect("a cell the table only keeps is not judged", _of(kept, *(_table(form) for form in FORMS[1:])).code() == MAY_MOVE)

    text = render(Answer(["one"], ["two"], ["three"]))
    expect("the answer is its first line", text.splitlines()[0] == "pin-door: BLOCKED" and "unknown: two" in text, text)
    for line in failures:
        print(f"SELFTEST-FAIL pin-door: {line}", file=sys.stderr)
    if not failures:
        print("pin-door selftest: ok")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    parser = argparse.ArgumentParser(description="whether the pin of the codec engine may move", epilog="--selftest: judge fixtures")
    doors = parser.add_subparsers(dest="door", required=True)
    ask = doors.add_parser("judge", help="read what was judged of a candidate and answer")
    ask.add_argument("--base", help="the commit it moves from (default: its merge base with origin/main)")
    ask.add_argument("--head", default="HEAD", help="the candidate")
    ask.add_argument("--made", type=Path, help="the statement of its generated tree that `made` wrote")
    ask.add_argument("--pairs", type=Path, nargs="*", default=[], help="the tables of its cells, one a form")
    ask.add_argument("--receipts", type=Path, default=Path.home() / ".cache/watching-zenoh/size-receipts", help="scripts/size-verdict.sh's")
    making = doors.add_parser("made", help="make the generated tree in this checkout and write what it is")
    making.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        if args.door == "made":
            make(ROOT, args.out, lambda words: subprocess.run(words, cwd=ROOT, check=False).returncode)
            return 0
        answer = judge(ROOT, args.base, args.head, args.made, args.pairs, args.receipts)
    except (Unread, OSError, ValueError, git_tree.GitError, gate_ledger.LedgerError, lane_digest.DigestError,
            lane_digest.lane_graph.GraphError, sce_autoroll.Refused) as why:
        print(f"pin-door: UNKNOWN\n  unknown: {why}")
        return UNKNOWN
    print(render(answer))
    return answer.code()


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
