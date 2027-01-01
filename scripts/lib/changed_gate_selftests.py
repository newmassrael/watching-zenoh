#!/usr/bin/env python3
"""A gate module runs its arms where a change touches its source or what it declares it reads.

R2582 (no register item) — the citation is `no register item` for the reason
the gate `round_fed_gate_reach` (`scripts/wz-verify.sh`) gives for its own: the class this closes is recorded
in the operator's agent-memory register, which has no store `debt-` id for
`gate_provenance_lint` to resolve.

## The defect, measured

R2577 edited `upstream_citation_anchor_gate.py`, writing two upstream path
literals into a budget comment. That gate's `--selftest` refuses its own
source carrying an upstream path literal, and hosted Layer C0 runs the selftest
with `|| return 1` -- so the layer died on it at 259s for FIVE pushes, R2577
through R2582, while every local gate stayed green. The pre-push hook ran that
gate's `--check` (gate 2f) and never its `--selftest`.

The general shape: a gate's selftest validates the GATE's own logic, which only
changes when the gate's source changes. Running every selftest on every push
would pay for 80-odd suites to check files nobody touched; running NONE of them
locally means a commit can break a gate's self-consistency and learn of it from
a hosted run five rounds later. The right population is exactly the gates the
push itself edits.

## The population is DERIVED, and the tighter-looking rule was the wrong one

A module is a member when the push changes it AND `--selftest` occurs in it as
a string CONSTANT in code (AST, so a mention in a comment is not a member).

MEASURED before this was written, over all 136 modules under `scripts/lib`: 81
carry the constant, 0 carry it only in text. A TIGHTER rule was tried first --
"accepts it via `add_argument('--selftest')` or a `== '--selftest'` compare" --
and it matched 77. The four it dropped (`binary_freshness_lint.py`,
`hook_script_reference_gate.py`, `hosted_pending_kind.py`,
`prose_build_closure_gate.py`) were then RUN with `--selftest` and all four
accepted it and passed. So the stricter rule would have silently skipped real
selftests: it encoded the dispatch shapes its author thought of, and missed the
ones he did not. The looser rule's only possible error is a module that names
the constant without accepting it, and that fails LOUDLY here as an unknown
argument -- the safe direction for a gate to be wrong in.

## A gate module also runs where what it reads changes

R2582's rule selects a module by its own source alone. A commit that changes a table
another module reads, and not that module, met the module's selftest only in a lane after
it landed: 8da76b6b9c added a limit whose default follows another (`deploy/wz-config.toml`)
and `pico_windows_package.py --selftest` went red in Layer C0; 34faa837a9 added a feature
to `crates/wz-session-core/Cargo.toml` and `feature_gate_diagnostic.py` went red in Layer
C1bn. Neither author changed the module that judged the change.

So a module may declare, at its top level, what each arm of it that builds nothing reads of
the tree, as a literal table (`ARM_READS`):

    ARM_READS = {"--selftest": ("deploy/wz-config.toml", "configs/**")}

an arm (`--selftest`, `--check`) to the globs of the tracked paths it reads (`*` within a
name, `**` across directories). Of a file that changes all day for others' reasons an arm may read one
part, and declares it as the path and the pattern of the part (`("bx.toml", r"^\\[tools\\.x\\](?:\\n(?!\\[).*)*")`):
it reads it by `decl_toml.read_part`, which gives it that text alone, and is selected where that text
changed. The audit below tells a read of a part from one of the file, so an arm that comes to open the
whole file is refused until it declares that. An arm declared so is selected where the change touches a
path one of its globs names, or the source of a module of scripts/lib it imports,
transitively (`import_closure`, its own source among them). Declaring an arm says it builds
nothing and ends in seconds: the selection runs before a landing (`land_preflight.py`), where
an arm that builds, as Layer C1bn's probes do, has no place. A module that declares nothing
is selected by its own source alone, as before.

## What imports a changed module is asked too

A module with no table is asked where a module it imports by name changes, one step up and no further: f4c0d61a446 took
an attribute from a class of `gate_ledger.py`, a class of `dll_lanes.py` stood on that one, and only the selftest of
`dll_lanes.py` said so, in Layer C0 after the landing (`importers`). It is asked where a name it says of that module moved: one
whose top-level statement says another thing than at the range's start, a comment aside, or uses a name that moved, to the end
(`moved_names`). What cannot be told by names is asked: an importer that hands the module on (`getattr`, a value, a star), asks
where its file is or does not parse, and every importer of a module that is new, gone, or changed in a statement that gives no
name a value. Of those that say a moved name only in what they do as a program, as every tool starts under `tool_memory`, one is asked for
all.

Of the 345 items that changed a module in the three days to 2026-12-27, half would have asked for one selftest and the
widest for 34; by the seconds each took a hosted runner, eight at once end within 2 s, and within 12 s at the widest.
Choosing them took a second for half and 15 s at the widest. They are the selftests that are a leg of the static gates' lane (Layer
C0), which build nothing, less the thirteen of `LONG`, which take longer than all the others together; a line names those left out.

## A declaration is measured, not believed (`--check`)

`--check` holds every declaration of the tree: a literal table of arms the module accepts,
each glob naming a tracked path, and each declared arm run under an audit of what it opens
(`sys.addaudithook`, the `open` event), side by side: a tracked file it reads that neither its globs nor
its import closure name is a finding, so a declaration that misses an input is refused
where it is checked, not found by the next commit that changes that input. A program the
arm starts (cargo, another python) is not seen into; it is named, and what it reads is the
globs' to name. That an arm fails is its own leg's to say, and is noted here. `--range` runs each declared arm it selects under the same audit and refuses it by
the same rule, so a module that comes to read a file its table leaves out is refused before it
lands and not by Layer C0 after. It prints how many of the modules with a `--selftest` declare what it
reads: the population the input rule does not reach yet.

## A red main has is main's

A gate can be red on main already, from an item of another. An arm that fails is run again in a
checkout of the range's start, by that commit's own copy of the module: where main's run fails
too and says every line the change's does (`brought`: numbers and ids aside, and lines that say a
pass), the red is said and refuses nothing. A line main does not say is the change's, and refuses
it. So a gate that has been red for a week keeps out what would make it redder, and stops nobody
for what it has. The second run is made only where an arm failed.

## A selftest that passed over the same content is not run again

The author runs the door before he submits, and the submission runs it again. A `--selftest` whose
module declares what it reads is named by the content of all of it, the interpreter and the day
(`Checkout.pass_key`), and a pass is kept under that name in the machine's plan store. A
`--check` is always run: some read what git says of main beside the tree.

## A shell script's selftest runs where the script changes

A shell script below `scripts/` that takes `--selftest` is selected by its own source alone, as a
module with no declaration is: the audit sees into no shell. `scripts/wz-verify.sh` is one, which
the hook's gates and every filing of a round run: its selftest ran only in Layer C0, after the
landing, so a change that broke it would have stopped every landing before any verdict named it.
Taking the word is told by the text (`takes_selftest`), not by its presence, which is the rule of
the modules: `scripts/run-ci.sh` hands the word to over a hundred programs and takes it itself
nowhere, so presence would run it with an argument it refuses.

    python3 scripts/lib/changed_gate_selftests.py --range A..B   the arms A..B selects, run
    python3 scripts/lib/changed_gate_selftests.py --check        every declaration, audited
    python3 scripts/lib/changed_gate_selftests.py --selftest

## What this does not do

It runs the arms selected and nothing wider: a module's `--check` runs here only where the
module declares it, and a changed module with neither a `--selftest` arm nor a declaration
is not a member. A module that declares nothing is selected by no module it reaches through another, nor
a shell script by what it sources: whether its selftest builds, or takes minutes, is not known
until it declares. A gate whose `--check` takes more than half a minute and reads the crates or the
scripts declares none, since nearly every change would wait for it: Layer C0 asks those.
"""

from __future__ import annotations

import argparse
import ast
import collections
import concurrent.futures
import functools
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from types import MappingProxyType
from typing import Callable, Iterable, Mapping, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import plan_store  # noqa: E402
from decl_toml import part_of_text, read_part  # noqa: E402
from first_error import SAYS_FAIL, SAYS_PASS, why_shown  # noqa: E402
from git_tree import GitError, checkout_apart, clean_env  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]
LIB_PREFIX = "scripts/lib/"
SHELL_PREFIX = "scripts/"
SELFTEST = "--selftest"
#: The name of the top-level table a module declares what its build-free arms read by.
ARM_READS_NAME = "ARM_READS"
#: Where a pattern of `READ_THROUGH` stands for the file names of the modules an arm imports or names (`all_reads`).
TOOLS = "{tools}"
#: What a module of scripts/lib reads whoever imports it, by the module's path: what every arm
#: whose import closure holds the module reads too (`tool_memory.hold` reads the budgets beside it).
#: Said here and not in `tool_memory.py`: every tool imports that module, so a file it named each
#: tool would be read as reading; and an install of bx.toml runs it (`install_inputs`), with no table
#: beside it and none needed, so a change to its text repeats that install on every machine.
READ_THROUGH = {
    # Of the budgets, the rows of the tools the arm can be or start: no other bears on what it says.
    "scripts/lib/tool_memory.py": (("scripts/lib/tool_budgets.toml", r'^\[tool\."(?:{tools})(?: [^"]*)?"\]\n.*\n.*$'),),
    "scripts/lib/lane_units.py": ("scripts/lib/lane_units.toml",),
}
#: Where a machine keeps the passes of the selftests that declare what they read (plan_store.py).
PASSES_STORE = "gate-arms"
#: How many lines of a failed arm's output are shown (`why_shown`), and how many undeclared reads are named.
ARM_LINES_SHOWN = 8
NAMED_READS = 6

#: What an arm reads of the tree: a glob of tracked paths, or a tracked path and the pattern of the part of it.
Part = tuple[str, str]
Read = str | Part


def carries_constant(source: str, word: str) -> bool:
    """True when `word` is a string constant somewhere in the code."""
    try:
        tree = ast.parse(source)
    except SyntaxError:
        # A gate that does not parse cannot be skipped: its selftest is run and
        # fails, which is the loud answer a broken gate file deserves.
        return True
    return any(isinstance(node, ast.Constant) and node.value == word for node in ast.walk(tree))


def carries_selftest_constant(source: str) -> bool:
    """True when `--selftest` is a string constant somewhere in the code."""
    return carries_constant(source, SELFTEST)


#: Where a shell text takes `--selftest` as an argument of its own: compared with one (`= --selftest`),
#: or a pattern of a `case`, which only other patterns precede on its line. A program handed the word
#: has the program's name before it.
_TAKES_SELFTEST = re.compile(
    r"""(?:^|\s)==?\s+["']?--selftest(?![\w-])"""
    r"""|^\s*\(?\s*(?:["']?[^\s"'|()]+["']?\s*\|\s*)*["']?--selftest["']?\s*(?:\)|\|(?!\|))""", re.M)


def takes_selftest(text: str) -> bool:
    """True when the shell text takes `--selftest` as an argument, its comment lines left out."""
    return _TAKES_SELFTEST.search("\n".join(
        line for line in text.split("\n") if not line.lstrip().startswith("#"))) is not None


def shell_members(changed: list[str], read) -> list[str]:
    """Changed shell scripts below scripts/ that take a selftest arm. Pure, as `members` is."""
    return sorted(rel for rel in changed if rel.startswith(SHELL_PREFIX) and rel.endswith(".sh")
                  and takes_selftest(read(rel) or ""))


def is_lib_module(rel: str) -> bool:
    """A python module directly under scripts/lib."""
    return rel.startswith(LIB_PREFIX) and rel.endswith(".py") and "/" not in rel[len(LIB_PREFIX):]


def members(changed: list[str], read) -> list[str]:
    """Changed paths that are gate modules carrying a selftest arm.

    Pure over `changed` and `read` (path -> source or None), so the selftest
    drives the rule without a repository.
    """
    out = []
    for rel in changed:
        if not is_lib_module(rel):
            continue
        source = read(rel)
        if source is None:
            # Deleted or renamed away in this push: nothing left to test.
            continue
        if carries_selftest_constant(source):
            out.append(rel)
    return sorted(out)


def _top_level_value(source: str, name: str) -> ast.expr | None:
    """The value a top-level assignment of the module gives `name`, or None where none does. A
    module that does not parse is a ValueError."""
    if name not in source:
        return None
    try:
        tree = ast.parse(source)
    except SyntaxError as err:
        raise ValueError(f"does not parse ({err.msg}, line {err.lineno})") from None
    for node in tree.body:
        if isinstance(node, ast.Assign):
            targets = node.targets
        elif isinstance(node, ast.AnnAssign) and node.value is not None:
            targets = [node.target]
        else:
            continue
        if any(isinstance(t, ast.Name) and t.id == name for t in targets):
            return node.value
    return None


def _is_path(value: object) -> bool:
    return isinstance(value, str) and value != "" and not value.startswith("/")


def _is_part(value: object) -> bool:
    if not (isinstance(value, tuple) and len(value) == 2 and _is_path(value[0]) and isinstance(value[1], str)):
        return False
    try:
        re.compile(value[1], re.MULTILINE)
    except re.error:
        return False
    return True


def _reads(value: object, said: str) -> tuple[Read, ...]:
    if not isinstance(value, tuple) or not value or not all(_is_path(read) or _is_part(read) for read in value):
        raise ValueError(f"{said} no tuple of relative globs and of parts, (path, pattern)")
    return value


def whole(reads: tuple[Read, ...]) -> tuple[str, ...]:
    """The globs of the files the reads name whole."""
    return tuple(read for read in reads if isinstance(read, str))


def parts(reads: tuple[Read, ...]) -> tuple[Part, ...]:
    """The reads that name a part of a file."""
    return tuple(read for read in reads if not isinstance(read, str))


def path_of(read: Read) -> str:
    return read if isinstance(read, str) else read[0]


def said_read(read: Read) -> str:
    return read if isinstance(read, str) else f"the part {read[1]!r} of {read[0]}"


def declared_reads(source: str) -> dict[str, tuple[Read, ...]]:
    """The module's `ARM_READS`: each arm it declares and what it reads; empty
    where it declares none. A table that is no literal mapping of an arm (`--word`) to a
    non-empty tuple of globs and parts is a ValueError, so a declaration nobody can read does not
    select nothing in silence."""
    node = _top_level_value(source, ARM_READS_NAME)
    if node is None:
        return {}
    try:
        table = ast.literal_eval(node)
    except ValueError:
        raise ValueError(f"{ARM_READS_NAME} is no literal table") from None
    if not isinstance(table, dict) or not table:
        raise ValueError(f"{ARM_READS_NAME} is no table of arms")
    out: dict[str, tuple[Read, ...]] = {}
    for arm, reads in table.items():
        if not isinstance(arm, str) or not re.fullmatch(r"--[a-z][a-z0-9-]*", arm):
            raise ValueError(f"{ARM_READS_NAME} names {arm!r}, which is no arm (--word)")
        out[arm] = _reads(reads, f"{ARM_READS_NAME} gives {arm}")
    return out


def inherited_reads(closure: set[str], through: dict[str, tuple[Read, ...]]) -> tuple[Read, ...]:
    """What an arm whose import closure is `closure` reads through a module of it."""
    return tuple(read for rel in sorted(closure) for read in through.get(rel, ()))


def all_reads(declared: tuple[Read, ...], closure: set[str], modules: Iterable[str],
              through: dict[str, tuple[Read, ...]] = READ_THROUGH) -> tuple[Read, ...]:
    """What an arm reads beside its import closure: what it declares, and what it reads through a module it
    imports, `TOOLS` there being each of `modules` the arm imports or names, one it starts among them."""
    named = {rel for rel in modules if rel in closure or matches(rel, whole(declared))}
    tools = "|".join(re.escape(rel.rpartition("/")[2]) for rel in sorted(named))
    return declared + tuple(read if isinstance(read, str) else (read[0], read[1].replace(TOOLS, tools))
                            for read in inherited_reads(closure, through))


def read_through_findings(through: dict[str, tuple[Read, ...]], modules: set[str], paths: set[str]) -> list[str]:
    """What is wrong with the table of reads through a module: a row of no module, a glob of no path."""
    out = [f"READ_THROUGH names {rel}, which is no module of scripts/lib" for rel in sorted(through)
           if rel not in modules]
    return out + [f"READ_THROUGH gives {rel} {glob}, which names no tracked path" for rel in sorted(through)
                  for glob in map(path_of, through[rel]) if not any(matches(path, (glob,)) for path in paths)]


@functools.lru_cache(maxsize=None)
def glob_regex(pattern: str) -> re.Pattern[str]:
    """A glob of tracked paths as a regex: `*` and `?` within one name, `**` across names
    (`a/**` every path below a, `**/x` x at any depth)."""
    out, i = [], 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            out.append("(?:[^/]+/)*")
            i += 3
        elif pattern.startswith("**", i):
            out.append(".*")
            i += 2
        elif pattern[i] == "*":
            out.append("[^/]*")
            i += 1
        elif pattern[i] == "?":
            out.append("[^/]")
            i += 1
        else:
            out.append(re.escape(pattern[i]))
            i += 1
    return re.compile("".join(out))


def matches(path: str, globs: tuple[str, ...]) -> bool:
    return any(glob_regex(g).fullmatch(path) for g in globs)


#: A line that imports a module by a bare name: `import a`, `import a, b`, `from a import x`.
#: Read as text, so an import in a docstring is read too: a name no module of scripts/lib has
#: is no sibling, and one more than the code imports only selects more.
_IMPORT = re.compile(
    r"^[ \t]*(?:from[ \t]+([A-Za-z_]\w*)[ \t]+import\b|import[ \t]+([A-Za-z_]\w*(?:[ \t]*,[ \t]*[A-Za-z_]\w*)*))",
    re.M)


def sibling_imports(source: str, siblings: set[str]) -> set[str]:
    """The modules of scripts/lib (`siblings`, their paths) `source` imports by name."""
    out: set[str] = set()
    for m in _IMPORT.finditer(source):
        for name in (m.group(1) or m.group(2)).split(","):
            rel = f"{LIB_PREFIX}{name.strip()}.py"
            if rel in siblings:
                out.add(rel)
    return out


def import_closure(rel: str, read, siblings: set[str]) -> set[str]:
    """`rel` and every module of scripts/lib it imports, transitively."""
    seen: set[str] = set()
    todo = [rel]
    while todo:
        at = todo.pop()
        if at in seen:
            continue
        seen.add(at)
        source = read(at)
        if source is not None:
            todo.extend(sibling_imports(source, siblings) - seen)
    return seen


class Arm(NamedTuple):
    module: str
    arm: str
    why: str


#: The dispatch script and the lane of the static gates in it, whose legs build nothing: the selftests of the modules that
#: declare nothing are asked by no other lane before a landing.
RUNCI, STATIC_LANE = "scripts/run-ci.sh", "layer_c0_test_discipline"
#: The selftests that took a hosted runner of four cores 20 s to 309 s on 2026-12-26, and those that take one minutes each
#: (`gate_turn.SLOW`): before a landing they are asked for where their own source changes alone.
LONG = frozenset({
    "apt_package_census", "capability_cost_gate", "capi_abi_baseline_gate", "derived_merge", "land_preflight", "lane_digest",
    "lane_verdicts", "leg_forms", "merge_keeps_parents_gate", "pico_upstream_programs", "pico_windows_package",
    "reason_citation_gate", "verdict_ledger"})


def static_legs(runci: str) -> set[str]:
    """The modules whose `--selftest` is a leg of the static gates' lane."""
    body = runci.partition(f"\n{STATIC_LANE}() {{\n")[2].partition("\n}\n")[0]
    return set(re.findall(rf"(?m)^\s*_runci_leg .*-- python3 ({LIB_PREFIX}\w+\.py) {SELFTEST}(?=\s|$)", body))


#: What reads a module's names by text: a definition that calls one may reach any other of its module.
_BY_TEXT = frozenset({"globals", "vars", "eval", "exec"})


class Statement(NamedTuple):
    """A top-level statement of a module: its lines as they are written, and what they parse to."""
    text: str
    node: ast.stmt

    def says(self, names: Iterable[str]) -> bool:
        """Whether one of `names` is a word of it: every name its code holds is one."""
        return bool(names) and re.search(rf"\b(?:{'|'.join(map(re.escape, sorted(names)))})\b", self.text) is not None


def _statements(source: str | None) -> tuple[ast.Module, tuple[Statement, ...]] | None:
    """A module and its top-level statements; None where there is no text or it does not parse."""
    try:
        tree = ast.parse(source) if source is not None else None
    except (SyntaxError, ValueError):
        return None
    if source is None or tree is None:
        return None
    lines = source.split("\n")
    return tree, tuple(
        Statement("\n".join(lines[min([node.lineno, *(at.lineno for at in getattr(node, "decorator_list", []))]) - 1:node.end_lineno]), node)
        for node in tree.body)


def _bound(statement: Statement) -> set[str]:
    """The names of its module a top-level statement gives a value or changes one of; empty where it does something else."""
    out: set[str] = set()
    has_global = statement.says(("global",))
    todo: list[ast.AST] = [statement.node]
    while todo:
        node = todo.pop()
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            out.add(node.name)
            if has_global:
                out |= {name for sub in ast.walk(node) if isinstance(sub, ast.Global) for name in sub.names}
            continue
        if isinstance(node, (ast.Import, ast.ImportFrom)):
            out |= {alias.asname or alias.name.partition(".")[0] for alias in node.names}
        elif isinstance(node, (ast.Attribute, ast.Subscript)) and isinstance(node.ctx, ast.Store):
            whose: ast.expr = node
            while isinstance(whose, (ast.Attribute, ast.Subscript)):
                whose = whose.value
            out |= {whose.id} if isinstance(whose, ast.Name) else set()
        elif isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store):
            out.add(node.id)
        todo.extend(ast.iter_child_nodes(node))
    return out


def _of_program(statement: ast.stmt) -> bool:
    """Whether the statement is what the module does as a program: `if __name__ == "__main__":`."""
    return isinstance(statement, ast.If) and any(isinstance(node, ast.Name) and node.id == "__name__"
                                                 for node in ast.walk(statement.test))


def moved_names(now: str | None, before: str | None) -> set[str] | None:
    """The names of a module that mean another thing to whoever imports it than they did: each a top-level statement of
    `now` or of `before` gives another value, and each whose statement uses one of those, to the end. None where that is
    not told by names: a side that is not there or does not parse, or a statement that gives no name a value and is another
    or uses a moved one. What a comment says moves nothing."""
    sides = (_statements(now), _statements(before))
    if sides[0] is None or sides[1] is None:
        return None
    given: list[dict[str, list[Statement]]] = []
    uses: list[tuple[set[str], Statement]] = []
    docs: list[str] = []
    for tree, statements in sides:
        docs.append(ast.get_docstring(tree, clean=False) or "")
        said: dict[str, list[Statement]] = {}
        for at, statement in enumerate(statements):
            if _of_program(statement.node) or (at == 0 and docs[-1]):
                continue
            bound = _bound(statement) or {""}
            for name in bound:
                said.setdefault(name, []).append(statement)
            uses.append((bound, statement))
        given.append(said)
    moved = {name for name in {*given[0], *given[1]} if not _alike(given[0].get(name, []), given[1].get(name, []))}
    if docs[0] != docs[1]:
        moved.add("__doc__")
    more = set(moved)
    while more:
        # What a statement says is read of its code only where its text holds the word.
        more = {name for bound, statement in uses if not bound <= moved and statement.says(more | _BY_TEXT)
                and {node.id for node in ast.walk(statement.node) if isinstance(node, ast.Name)} & (more | _BY_TEXT)
                for name in bound} - moved
        moved |= more
    return None if "" in moved else moved


def _alike(now: list[Statement], before: list[Statement]) -> bool:
    """Whether the statements are the same ones but for what they are written like."""
    return len(now) == len(before) and all(a.text == b.text or _same(a.node, b.node) for a, b in zip(now, before))


def _same(one: object, other: object) -> bool:
    """Whether two trees say the same, their places aside. It ends at the first thing they do not, where `ast.dump` would write
    out both: the statement most changes move is a selftest of a thousand lines."""
    todo = [(one, other)]
    while todo:
        a, b = todo.pop()
        if type(a) is not type(b):
            return False
        if isinstance(a, ast.AST):
            todo += [(getattr(a, field, None), getattr(b, field, None)) for field in a._fields]
        elif isinstance(a, list):
            if len(a) != len(b):
                return False
            todo += zip(a, b)
        # By their text: 0.0 equals -0.0.
        elif a is not b and repr(a) != repr(b):
            return False
    return True


class Said(NamedTuple):
    """What some statements of a module say: each `import` with the name it gives, each name of each `from`, each name an
    attribute is read of with that attribute, and the names that stand by themselves."""
    imports: set[tuple[str, str]]
    froms: set[tuple[str, str]]
    attributes: set[tuple[str, str]]
    alone: set[str]


def _said(statements: Iterable[Statement]) -> Said:
    out = Said(set(), set(), set(), set())
    of_one: set[int] = set()
    for node in (node for statement in statements for node in ast.walk(statement.node)):
        if isinstance(node, ast.Import):
            out.imports.update((alias.name, alias.asname or alias.name) for alias in node.names)
        elif isinstance(node, ast.ImportFrom) and node.module and not node.level:
            out.froms.update((node.module, alias.name) for alias in node.names)
        # A node is walked before what it holds, so an attribute of a name before the name.
        elif isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name):
            out.attributes.add((node.value.id, node.attr))
            of_one.add(id(node.value))
        elif isinstance(node, ast.Name) and id(node) not in of_one:
            out.alone.add(node.id)
    return out


def names_used(source: str, stem: str) -> tuple[set[str], set[str]] | None:
    """The names of the module `stem` that `source`, which imports it, says: in what it defines, and in what it does as a
    program alone. None where that is not told by them: it hands the module itself on (`getattr`, a value, a star), asks
    where its file is, or names it in no import of its code."""
    read = _statements(source)
    if read is None:
        return None
    names = {name for module, name in _said(part for part in read[1] if part.says((stem,))).imports if module == stem}
    # Only what holds the module's name, or one an import gives it, says anything of it.
    of_it = [part for part in read[1] if part.says({stem, *names})]
    sides = [_said(part for part in of_it if _of_program(part.node) is program) for program in (False, True)]
    if any(names & said.alone for said in sides):
        return None
    code, program = ({name for module, name in said.froms if module == stem} | {name for whose, name in said.attributes if whose in names}
                     for said in sides)
    if not (names or code or program) or any(name == "*" or (name.startswith("__") and name != "__doc__") for name in code | program):
        return None
    return code, program - code


#: What a module does as a program, where that is the end of its text: a line at the margin begins it and only indented ones follow.
_PROGRAM_END = re.compile(r"""^if __name__ == ["']__main__["']:[^\n]*\n(?:(?:[ \t][^\n]*)?(?:\n|\Z))*\Z""", re.M)


def reached_names(source: str, stem: str) -> tuple[set[str], set[str]] | None:
    """What `names_used` says, of the end of the text alone where nothing before it spells `stem`: every tool names
    `tool_memory` there and nowhere else, and reading them all whole takes longer than most of the selftests."""
    end = _PROGRAM_END.search(source)
    if end is not None and re.search(rf"\b{stem}\b", source[:end.start()]) is None:
        return names_used(source[end.start():], stem)
    return names_used(source, stem)


def says_none_of(source: str, stem: str, moved: set[str]) -> bool:
    """Whether the text of an importer of `stem` shows by itself, before it is parsed, that no name of `moved` is said there
    and the module is not handed on: none of them is a word of it, and the module's name, or the one an import gives it, is
    followed by a name of its own wherever it stands outside an import. A comment that breaks that costs a parse."""
    if moved.intersection(re.findall(r"\w+", source)) or re.search(rf"\bfrom[ \t]+{stem}[ \t]+import[ \t(]*\*", source):
        return False
    called = {stem, *re.findall(rf"\b{stem}[ \t]+as[ \t]+(\w+)", source)}
    name = "|".join(map(re.escape, sorted(called)))
    return re.search(rf"(?m)^(?![ \t]*(?:import|from)[ \t][^;\n]*$).*?\b(?:{name})\b(?!\.[A-Za-z]\w*)", source) is None


def importers(changed: list[str], read, modules: list[str], was=lambda rel: None) -> tuple[list[Arm], list[str]]:
    """(the `--selftest` of each module of `modules` that imports a changed one by name and says a name of it that the
    change moved, or cannot be told not to (`names_used`, `moved_names`), declares nothing of what that arm reads and is a
    leg of the static gates; the names of those left out for `LONG`). Of those that say one only in what they do as a
    program, the first is asked for all: they say it alike, and none of their cases does. `was` is read as `selection`
    reads it."""
    of_change = {rel for rel in changed if is_lib_module(rel)}
    legs = static_legs(read(RUNCI) or "") if of_change else set()
    moved = {rel: moved_names(read(rel), was(rel)) for rel in sorted(of_change)}
    picked: list[Arm] = []
    long: list[str] = []
    as_program: dict[str, Arm] = {}
    for rel in sorted(legs.intersection(modules) - of_change):
        source = read(rel) or ""
        imported = sorted(sibling_imports(source, of_change))
        if not imported or SELFTEST in declared_reads(source):
            continue
        why = ""
        for hit in imported:
            names = moved[hit]
            if names is not None and says_none_of(source, Path(hit).stem, names):
                continue
            used = reached_names(source, Path(hit).stem)
            if used is None:
                why = f"it imports {hit}"
            elif names is None:
                why = f"it imports {hit}" if used[0] or not used[1] else ""
            elif said := sorted(names & used[0]):
                why = f"it uses {said[0]} of {hit}"
            if why:
                break
            if used is not None and used[1] and (names is None or names & used[1]) and Path(rel).stem not in LONG:
                as_program.setdefault(hit, Arm(rel, SELFTEST, f"it starts by {hit}, as others do"))
        if why and Path(rel).stem in LONG:
            long.append(Path(rel).stem)
        elif why:
            picked.append(Arm(rel, SELFTEST, why))
    asked = {arm.module for arm in picked}
    picked += {arm.module: arm for arm in as_program.values() if arm.module not in asked}.values()
    return sorted(picked), long


def part_changed(part: Part, read, was) -> bool:
    """Whether the part's text is another in `read` than in `was` (each path -> source or None). A file either
    side has not is a change of every part of it."""
    now, before = read(part[0]), was(part[0])
    return now is None or before is None or part_of_text(now, part[1]) != part_of_text(before, part[1])


def selection(changed: list[str], read, modules: list[str],
              through: dict[str, tuple[Read, ...]] = READ_THROUGH, was=lambda rel: None) -> list[Arm]:
    """The arms a change of `changed` selects among `modules` (the modules of scripts/lib):
    the `--selftest` of a changed module or shell script that has one, and each declared arm whose globs, whose
    reads through a module it imports (`through`), or whose import closure hold a changed path, or that
    reads a part a changed file has another text in than `was` gives.
    A declaration that cannot be read is a ValueError naming its module. Pure over `read` and `was`
    (path -> source or None: the change's, and what it is made on)."""
    siblings = set(modules)
    picked: dict[tuple[str, str], str] = {}
    for rel in members(changed, read) + shell_members(changed, read):
        picked[(rel, SELFTEST)] = "its source changed"
    for rel in modules:
        source = read(rel)
        if source is None:
            continue
        try:
            reads = declared_reads(source)
        except ValueError as err:
            raise ValueError(f"{rel}: {err}") from None
        if not reads:
            continue
        closure = import_closure(rel, read, siblings)
        for arm, declared in reads.items():
            arm_reads = all_reads(declared, closure, modules, through)
            hit = next((p for p in changed if p in closure or matches(p, whole(arm_reads))), None)
            if hit is not None:
                picked.setdefault((rel, arm), f"it reads {hit}")
                continue
            moved = next((part for part in parts(arm_reads)
                          if part[0] in changed and part_changed(part, read, was)), None)
            if moved is not None:
                picked.setdefault((rel, arm), f"it reads a part of {moved[0]} that changed")
    return [Arm(module, arm, why) for (module, arm), why in sorted(picked.items())]


def git_lines(root: Path, *args: str) -> list[str]:
    result = subprocess.run(["git", *args], cwd=root, capture_output=True, text=True, check=False, env=clean_env())
    if result.returncode != 0:
        raise SystemExit(f"changed-gate-selftests: git {' '.join(args)} failed "
                         f"(rc={result.returncode}): {result.stderr.strip()}")
    return [line for line in result.stdout.split("\n") if line]


def reader_at(root: Path, revision: str) -> Callable[[str], str | None]:
    """The text a tracked path has at the revision, read as `read_tracked` reads one on disk; None where the
    revision has no such path."""
    @functools.lru_cache(maxsize=None)
    def read(rel: str) -> str | None:
        result = subprocess.run(["git", "cat-file", "blob", f"{revision}:{rel}"], cwd=root, capture_output=True,
                                text=True, encoding="utf-8", check=False, env=clean_env())
        return result.stdout if result.returncode == 0 else None

    return read


def read_tracked(rel: str, root: Path = REPO_ROOT) -> str | None:
    path = root / rel
    return path.read_text(encoding="utf-8") if path.is_file() else None


class Checkout:
    """A checkout the arms are run in: what git tracks there, and its modules of scripts/lib."""

    def __init__(self, root: Path, listing: list[str], moved: list[str],
                 read: Callable[[str], str | None]) -> None:
        """Of the lines of `git ls-files -s` there and the paths whose files are not the index's."""
        self.root = root
        self.read = read
        rows = [line.split("\t", 1) for line in listing]
        #: The id git gives each tracked path's content.
        self.oids = {path: said.split()[1] for said, path in rows}
        self.gitlinks = {path for said, path in rows if said.startswith("160000 ")}
        self.moved = set(moved) - self.gitlinks
        self.modules = sorted(rel for rel in self.oids if is_lib_module(rel))

    def closure(self, rel: str) -> set[str]:
        return import_closure(rel, self.read, set(self.modules))

    def reads(self, arm: Arm) -> tuple[Read, ...] | None:
        """What the arm's module declares it reads, or None where it declares nothing."""
        return declared_reads(self.read(arm.module) or "").get(arm.arm) if is_lib_module(arm.module) else None

    def reads_nothing(self, rel: str, arm: str, declared: tuple[Read, ...]) -> list[str]:
        """Each read the arm declares that names no tracked path, or no text of one."""
        out = [f"{glob} names no tracked path" for glob in whole(declared)
               if not any(matches(path, (glob,)) for path in self.oids)]
        out += [f"{said_read(part)} is no text of the tree" for part in parts(declared)
                if part[0] not in self.oids or not part_of_text(self.read(part[0]) or "", part[1])]
        return [f"{rel} {arm}: {said}, so it declares a read of nothing" for said in out]

    def judge(self, arm: Arm) -> tuple[int, str]:
        """The arm's status and what it said, one that declares its reads run under the audit and refused
        where it reads past them, or declares one of nothing."""
        declared = self.reads(arm)
        if declared is None:
            result = subprocess.run(arm_command(arm), cwd=self.root, capture_output=True, text=True,
                                    stdin=subprocess.DEVNULL, check=False)
            return result.returncode, result.stdout + result.stderr
        if nothing := self.reads_nothing(arm.module, arm.arm, declared):
            return 1, "\n".join(nothing)
        status, reads, _, output = audit_arm(self, arm.module, arm.arm)
        return audited_verdict(status, output,
                               missed_reads(arm.module, arm.arm, reads, self.closure(arm.module), declared))

    def pass_key(self, arm: Arm, day: str, said_of_it: tuple[Read, ...] | None = None) -> str | None:
        """The name a pass of `arm` is kept under on `day`: the content of all it reads, by what its module declares
        of its selftest, or by `said_of_it` where another table says it of any arm. None where neither does, or where
        a file it reads is not on disk as the index has it."""
        declared = said_of_it if said_of_it is not None else self.reads(arm) if arm.arm == SELFTEST else None
        if declared is None:
            return None
        closure = self.closure(arm.module)
        reads = all_reads(declared, closure, self.modules)
        globs = whole(reads)
        inputs = sorted(rel for rel in self.oids if rel in closure or matches(rel, globs))
        if self.moved.intersection(inputs):
            return None
        said = [self.read(f"{LIB_PREFIX}{Path(__file__).name}"), sys.version, day, arm.module, arm.arm,
                [[rel, self.oids[rel]] for rel in inputs],
                [[rel, pattern, part_of_text(self.read(rel) or "", pattern)] for rel, pattern in parts(reads)]]
        return hashlib.sha256(json.dumps(said).encode("utf-8")).hexdigest()


def checkout_at(root: Path) -> Checkout:
    return Checkout(root, git_lines(root, "ls-files", "-s"), git_lines(root, "diff", "--name-only"),
                    lambda rel: read_tracked(rel, root))


def run_arms(arms: list[Arm], run: Callable[[Arm], tuple[int, str]]) -> dict[Arm, Ran]:
    """Each arm run by `run` (its status and its output), side by side, with its seconds."""
    def timed(arm: Arm) -> Ran:
        began = time.monotonic()
        return (*run(arm), time.monotonic() - began)

    width = max(1, min(len(arms), os.cpu_count() or 1))
    with concurrent.futures.ThreadPoolExecutor(max_workers=width) as pool:
        return dict(zip(arms, pool.map(timed, arms)))


def arm_command(arm: Arm) -> list[str]:
    runner = ["bash"] if arm.module.endswith(".sh") else [sys.executable, "-B"]
    return [*runner, arm.module, arm.arm]


#: What of a line two runs of one arm differ in: a number, an id, a name made for one run.
_OF_ONE_RUN = re.compile(r"\b[0-9a-f]{7,64}\b|[0-9]+")


def _comparable(output: str, root: Path) -> list[tuple[str, str]]:
    """Each line of an arm's output that says no pass: as two runs of the arm in two checkouts say it alike,
    and as it was said."""
    made = re.compile(re.escape(tempfile.gettempdir()) + r"/[^\s'\":]+")
    out = []
    for line in output.split("\n"):
        if line.strip() and not SAYS_PASS.match(line):
            out.append((_OF_ONE_RUN.sub("#", made.sub("<tmp>", line.replace(str(root), "<tree>"))).strip(), line))
    return out


def brought(output: str, root: Path, mains: str, mains_root: Path) -> list[str]:
    """The lines of a failed arm's output that main's own failed run of it (`mains`) does not say, a line it
    says twice where main says it once among them: what the change brings to a gate red on main."""
    has = collections.Counter(key for key, _ in _comparable(mains, mains_root))
    out = []
    for key, line in _comparable(output, root):
        if has[key] > 0:
            has[key] -= 1
        else:
            out.append(line)
    return out


def reason(output: str) -> str:
    """The first line of a failed arm's output that says what fails, or its last line where none does."""
    lines = [line.strip() for line in output.split("\n") if line.strip() and not SAYS_PASS.match(line)]
    return next((line for line in lines if SAYS_FAIL.search(line)), lines[-1] if lines else "no word")


#: A run of an arm: its status, what it said and its seconds.
Ran = tuple[int, str, float]


def refusals(ran: dict[Arm, Ran], root: Path, mains: dict[Arm, Ran], mains_root: Path) -> dict[Arm, str]:
    """Each arm the change is refused for, with what is shown of it: one that failed where main's run of it
    passes or was not made, and one that says more than main's failed run says."""
    out: dict[Arm, str] = {}
    for arm, (status, output, _) in ran.items():
        if status == 0:
            continue
        mains_status, mains_output, _ = mains.get(arm, (0, "", 0.0))
        if mains_status == 0:
            out[arm] = "\n".join(why_shown(output, ARM_LINES_SHOWN))
        elif new := brought(output, root, mains_output, mains_root):
            out[arm] = "it is red on main too, and does not say there:\n" + "\n".join(why_shown("\n".join(new), ARM_LINES_SHOWN))
    return out


def told(arms: list[Arm], ran: dict[Arm, Ran], refused: dict[Arm, str]) -> list[str]:
    """A line for each selected arm, one that was not run being kept, and the line that sums them."""
    out = []
    for arm in arms:
        if arm not in ran:
            out.append(f"  {'ok':10s} {arm.module} {arm.arm} (kept: it passed today over the same content; {arm.why})")
            continue
        status, output, secs = ran[arm]
        verdict = "ok" if status == 0 else f"FAIL rc={status}" if arm in refused else "main's red"
        # Main's red is said with its reason: one the checkout itself makes would else guard nothing unseen.
        why = f": {reason(output)}" if status != 0 and arm not in refused else ""
        out.append(f"  {verdict:10s} {arm.module} {arm.arm} ({secs:.1f} s; {arm.why}){why}")
    mains = sum(status != 0 for status, _, _ in ran.values()) - len(refused)
    return [*out, f"changed-gate-selftests: {len(arms)} arm(s) selected, {len(refused)} failed, "
                  f"{mains} red on main and no worse"]


def run(diff_range: str, root: Path = REPO_ROOT) -> int:
    """The arms the range selects, run in the checkout at `root`, which holds the range's end."""
    here = checkout_at(root)
    changed = git_lines(root, "diff", "--name-only", diff_range)
    was = reader_at(root, diff_range.partition("..")[0])
    try:
        arms = selection(changed, here.read, here.modules, was=was)
        users, long = importers(changed, here.read, here.modules, was)
        arms = sorted([*arms, *users])
    except ValueError as err:
        print(f"changed-gate-selftests: FAIL -- a declaration cannot be read: {err}", file=sys.stderr)
        return 1
    if long:
        print(f"  not asked before a landing, too long: the selftest of {', '.join(long)}, which import(s) what changed")
    if not arms:
        print(f"changed-gate-selftests: no gate module or shell script with a {SELFTEST} changed in {diff_range}, "
              "and no declared arm reads what it changes")
        return 0
    passes = plan_store.store(PASSES_STORE, checkout=root)
    day = time.strftime("%Y-%m-%d", time.gmtime())
    kept = {arm: passes / key for arm in arms if (key := here.pass_key(arm, day)) is not None}
    known = {arm for arm, path in kept.items() if path.is_file()}
    ran = run_arms([arm for arm in arms if arm not in known], here.judge)
    red = [arm for arm, (status, _, _) in ran.items() if status != 0]
    with tempfile.TemporaryDirectory(prefix="wz-arms-base-") as held:
        at = Path(held, "tree")
        mains: dict[Arm, Ran] = {}
        if red:
            try:
                base = git_lines(root, "rev-parse", "--verify", f"{diff_range.partition('..')[0]}^{{commit}}")[0]
                checkout_apart(root, base, at)
                mains = run_arms(red, checkout_at(at).judge)
            except (GitError, OSError) as err:
                print(f"changed-gate-selftests: main's own run of what failed could not be made: {err}", file=sys.stderr)
        refused = refusals(ran, root, mains, at)
    for arm, path in kept.items():
        if arm in ran and ran[arm][0] == 0:
            plan_store.write_text(path, f"{arm.module} {arm.arm}\n")
    print("\n".join(told(arms, ran, refused)))
    for arm, said in refused.items():
        # Indented, as whoever shows a part of this reads a finding by its head and what is under it.
        print(f"FAIL {arm.module} {arm.arm}:\n" + "\n".join(f"    {line}" for line in said.split("\n")), file=sys.stderr)
    return 1 if refused else 0


#: What writes, by `write`, each audit event that says what an arm reads or starts, a line each: a file it opens to
#: read by its path, a program it starts as `spawn <name>`. With `parts`, a read of a part of a file
#: (`decl_toml.PART_READ`) is `part <[path, pattern] in JSON>`, the open the same thread makes of that file next
#: being that read's, and what `tool_memory.hold` opens is `held <path>`: the one read of the budgets that is of the
#: tool's own row. Its names are its own, since an interpreter that ends clears a module's before its last events.
RECORDER = r'''
def recorder(write, parts):
    import json, os, sys, threading
    parted, me, frame_at = {}, threading.get_ident, sys._getframe

    def holds(frame):
        while frame is not None:
            if frame.f_code.co_name == "hold" and os.path.basename(frame.f_code.co_filename) == "tool_memory.py":
                return True
            frame = frame.f_back
        return False

    def hook(event, args):
        if event == "open" and args and isinstance(args[0], (str, bytes, os.PathLike)):
            mode, flags = args[1], (args[2] if len(args) > 2 else 0)
            if isinstance(mode, str):
                writing = any(c in mode for c in "wax") and "+" not in mode
            else:
                writing = isinstance(flags, int) and flags & 3 == os.O_WRONLY
            if not writing:
                path = os.path.abspath(os.fsdecode(args[0]))
                if parted.pop(me(), None) != path:
                    write(("held " if parts and holds(frame_at(1)) else "") + path)
        elif event == "wz.read-part" and parts:
            parted[me()] = args[0]
            write("part " + json.dumps(list(args)))
        elif event == "subprocess.Popen" and args:
            write("spawn " + os.path.basename(os.fsdecode(args[0] or "?")))
    return hook
'''


#: What stands for `os.stat` in an arm whose looks are asked for: no audit event tells of one, and what asks
#: whether a file is there asks os.stat for it. An object and no function, as os.stat is none of python's: a
#: class that keeps it as its own, as pathlib of 3.10 does, binds it to nothing.
LOOKER = r'''
def looker(write, stat, os):
    class Look:
        def __call__(self, path, *args, **kwargs):
            if isinstance(path, (str, bytes, os.PathLike)):
                write("look " + os.path.abspath(os.fsdecode(path)))
            return stat(path, *args, **kwargs)
    return Look()
'''


#: Run as `python3 -c AUDIT <module> <arm>`: the arm, with what it reads and starts written (`RECORDER`) to
#: `$WZ_ARM_READS_OUT`; where looks are asked for a part of a file is the file, as it is to bx.
AUDIT = RECORDER + LOOKER + r'''
import os, runpy, sys
_out = open(os.environ["WZ_ARM_READS_OUT"], "w", encoding="utf-8")
def _write(line, _out=_out):
    _out.write(line + "\n")
    _out.flush()
sys.addaudithook(recorder(_write, not os.environ.get("WZ_ARM_LOOKS")))
if os.environ.get("WZ_ARM_LOOKS"):
    os.stat = looker(_write, os.stat, os)
_module, *_arm = sys.argv[1:]
sys.path.insert(0, os.path.dirname(os.path.abspath(_module)))
sys.argv = [_module, *_arm]
runpy.run_path(_module, run_name="__main__")
'''


def tracked_reads(lines: list[str], root: str, tracked: set[str], gitlinks: set[str]) -> tuple[set[Read], set[str]]:
    """What an audit's lines say an arm read of the tree (each path below `root` that is
    tracked, whole or by a part, or the gitlink a path inside a submodule is under), and the programs it started."""
    reads: set[Read] = set()
    spawned: set[str] = set()
    prefix = root.rstrip("/") + "/"
    for line in lines:
        if line.startswith("spawn "):
            spawned.add(line[len("spawn "):])
            continue
        if line.startswith("held "):
            # Every arm of a tool that holds itself: `READ_THROUGH` says which rows bear on which arm.
            continue
        path, pattern = json.loads(line[len("part "):]) if line.startswith("part ") else (line.removeprefix("look "), None)
        path = os.path.normpath(path)
        if not path.startswith(prefix):
            continue
        rel = path[len(prefix):]
        if rel in tracked:
            reads.add(rel if pattern is None else (rel, pattern))
            continue
        link = next((g for g in gitlinks if rel.startswith(g + "/")), None)
        if link is not None:
            reads.add(link)
    return reads, spawned


def audited(rel: str, arm: str, python: str, env: Mapping[str, str], out: str, looks: bool = False
            ) -> tuple[list[str], dict[str, str]]:
    """The command and the environment of an arm run under the audit, which writes what it opened to `out`, and
    with `looks` what it asked the presence, the kind or the size of too."""
    return ([python, "-B", "-c", AUDIT, rel, *arm.split()],
            {**os.environ, **env, "WZ_ARM_READS_OUT": out, "WZ_ARM_LOOKS": "1" if looks else ""})


def audit_arm(tree: Checkout, rel: str, arm: str, python: str = sys.executable,
              env: Mapping[str, str] = MappingProxyType({}), looks: bool = False) -> tuple[int, set[Read], set[str], str]:
    """The arm run in `tree` under the audit: its status, what it read of the tree, the programs it
    started, and what it printed. `python` runs it, with `env` added to this process's own: a reading of what an
    arm reads where another program starts it names both as that program does. With `looks` a file it only looked at is
    read, as it is to bx, which refuses an action's run that looks at a file it does not declare."""
    with tempfile.TemporaryDirectory(prefix="wz-arm-reads-") as held:
        out = Path(held, "reads")
        argv, given = audited(rel, arm, python, env, str(out), looks)
        result = subprocess.run(argv, cwd=tree.root, capture_output=True, text=True, stdin=subprocess.DEVNULL,
                                check=False, env=given)
        lines = out.read_text(encoding="utf-8").splitlines() if out.is_file() else []
    reads, spawned = tracked_reads(lines, str(tree.root), set(tree.oids) - tree.gitlinks, tree.gitlinks)
    return result.returncode, reads, spawned, result.stdout + result.stderr


def undeclared(reads: set[Read], closure: set[str], declared: tuple[Read, ...]) -> list[str]:
    """What an arm read that neither its declaration nor its import closure names. A part is named by itself or
    by the whole file; a whole file by no part of it."""
    globs, named = whole(declared), set(parts(declared))

    def says(read: Read) -> bool:
        path = path_of(read)
        return path in closure or matches(path, globs) or read in named

    return sorted(said_read(read) for read in reads if not says(read))


def missed_reads(rel: str, arm: str, reads: set[Read], closure: set[str], declared: tuple[Read, ...],
                 through: dict[str, tuple[Read, ...]] = READ_THROUGH) -> tuple[int, str]:
    """How many reads of the arm its declaration leaves out, and the finding that names them
    ('' where there is none)."""
    missed = undeclared(reads, closure, declared + inherited_reads(closure, through))
    if not missed:
        return 0, ""
    more = f" and {len(missed) - NAMED_READS} more" if len(missed) > NAMED_READS else ""
    return len(missed), (f"{rel} {arm} reads what {ARM_READS_NAME} does not name: "
                         f"{', '.join(missed[:NAMED_READS])}{more}")


def audited_verdict(status: int, output: str, missed: tuple[int, str]) -> tuple[int, str]:
    """The status and the words of an arm run under the audit: its own where it failed, else a
    failure where it read what it does not declare."""
    count, finding = missed
    return (1, finding) if status == 0 and count else (status, output)


def check() -> int:
    tree = checkout_at(REPO_ROOT)
    findings = read_through_findings(READ_THROUGH, set(tree.modules), set(tree.oids))
    with_selftest = 0
    declared: dict[Arm, tuple[Read, ...]] = {}
    for rel in tree.modules:
        source = tree.read(rel)
        if source is None:
            continue
        with_selftest += carries_selftest_constant(source)
        try:
            reads = declared_reads(source)
        except ValueError as err:
            findings.append(f"{rel}: {err}")
            continue
        for arm, arm_reads in reads.items():
            if not carries_constant(source, arm):
                findings.append(f"{rel}: {ARM_READS_NAME} declares {arm}, an arm the module does not accept")
                continue
            findings += tree.reads_nothing(rel, arm, arm_reads)
            declared[Arm(rel, arm, "")] = arm_reads

    def audited(arm: Arm) -> tuple[int, str]:
        status, reads, spawned, _ = audit_arm(tree, arm.module, arm.arm)
        missed, finding = missed_reads(arm.module, arm.arm, reads, tree.closure(arm.module), declared[arm])
        if missed:
            findings.append(finding)
        started = f"; it started {', '.join(sorted(spawned))}, whose reads the globs name" if spawned else ""
        # Its red is its own leg's to say, and a finding here would say it twice.
        ended = f"; it ended rc={status}, and what it reads past there is not seen" if status else ""
        return missed, f"{len(reads)} tracked path(s) read, {missed} undeclared{started}{ended}"

    for arm, (_, said, secs) in run_arms(sorted(declared), audited).items():
        print(f"  {arm.module} {arm.arm}: {said} ({secs:.1f} s)")
    if findings:
        print("changed-gate-selftests: FAIL", file=sys.stderr)
        for finding in sorted(findings):
            print(f"  - {finding}", file=sys.stderr)
        return 1
    selftests_declared = len({one.module for one in declared if one.arm == SELFTEST})
    print(f"changed-gate-selftests: {len(declared)} declared arm(s) read what they declare; "
          f"{selftests_declared} of the {with_selftest} module(s) of scripts/lib with a --selftest declare what "
          "it reads, and the rest are selected by their own source alone")
    return 0


#: The changes that met a gate module's arm only in a lane after they landed, by the paths
#: their commits changed, and the arm each selects now.
INCIDENTS = (
    ("a limit whose default follows another (8da76b6b9c)",
     ("crates/wz-conformance-build/src/items_generated.rs", "crates/wz-conformance-build/statement_vectors.json",
      "crates/wz-session-core/src/caps.rs", "crates/wz-session-core/src/caps_binding_generated.rs",
      "crates/wz-session-core/src/caps_generated.rs", "crates/wz-session-core/src/limits_generated.rs",
      "deploy/Kconfig.limits", "deploy/wz-config.toml", "scripts/lib/wz_config.py"),
     ("scripts/lib/pico_windows_package.py", SELFTEST)),
    ("the same limit with its reader's module unchanged",
     ("deploy/Kconfig.limits", "deploy/wz-config.toml", "crates/wz-session-core/src/caps_generated.rs"),
     ("scripts/lib/pico_windows_package.py", SELFTEST)),
    ("a feature of the session core (34faa837a9)",
     ("crates/wz-capi-coop/Cargo.toml", "crates/wz-session-core/Cargo.toml", "deploy/size_register.toml",
      "docs/size/steps/group-face-kind.md", "sources/features/wz-session-core.scxml",
      "sources/session/unicast_link.scxml"),
     ("scripts/lib/feature_gate_diagnostic.py", "--check")),
)


def lib_modules_on_disk() -> list[str]:
    """The modules of scripts/lib in this checkout, read off the directory (the selftest asks
    no program)."""
    return sorted(p.relative_to(REPO_ROOT).as_posix() for p in (REPO_ROOT / LIB_PREFIX).glob("*.py"))


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, got: object = None) -> None:
        print(f"  [{'ok' if ok else 'FAIL'}] {name}" + ("" if ok else f": {got!r}"))
        if not ok:
            failures.append(name)

    sources = {
        "scripts/lib/argparse_gate.py": 'p.add_argument("--selftest")\n',
        "scripts/lib/compare_gate.py": 'if sys.argv[1:] == ["--selftest"]:\n    pass\n',
        "scripts/lib/comment_only.py": "# run with --selftest\nX = 1\n",
        "scripts/lib/no_arm.py": "X = 1\n",
        "scripts/lib/broken.py": "def (\n",
        "scripts/lib/nested/deep.py": 'p.add_argument("--selftest")\n',
        "crates/wz/src/lib.rs": '"--selftest"\n',
    }
    read = sources.get
    for name, changed, want in (
        ("an argparse arm is a member", ["scripts/lib/argparse_gate.py"], ["scripts/lib/argparse_gate.py"]),
        ("a hand-rolled compare arm is a member -- the shape the tighter rule MISSED",
         ["scripts/lib/compare_gate.py"], ["scripts/lib/compare_gate.py"]),
        ("a mention in a COMMENT is not a member", ["scripts/lib/comment_only.py"], []),
        ("a gate with no selftest arm is not a member", ["scripts/lib/no_arm.py"], []),
        ("a gate that does not PARSE is a member, so its failure is loud",
         ["scripts/lib/broken.py"], ["scripts/lib/broken.py"]),
        ("a file outside scripts/lib is not a member", ["crates/wz/src/lib.rs"], []),
        ("a nested path under scripts/lib is not a member", ["scripts/lib/nested/deep.py"], []),
        ("a path the push DELETED is not a member", ["scripts/lib/gone.py"], []),
        ("the population is exactly the changed members, sorted",
         ["scripts/lib/no_arm.py", "scripts/lib/compare_gate.py", "scripts/lib/argparse_gate.py"],
         ["scripts/lib/argparse_gate.py", "scripts/lib/compare_gate.py"]),
    ):
        got = members(changed, read)
        expect(name, got == want, got)

    # A shell script. Red when one that takes the word is passed over, or one that only hands it to a
    # program is run with an argument it refuses.
    for name, text, want in (
        ("a compare", 'if [ "${1:-}" = "--selftest" ]; then\n', True),
        ("a bash compare with the word bare", 'if [[ "${1:-}" == --selftest ]]; then\n', True),
        ("a pattern of a case", "case $1 in\n    --selftest)\n", True),
        ("one pattern among others", "    --plan | --check | --selftest)\n", True),
        ("a pattern others follow", '    "--selftest" | --check)\n', True),
        ("a call of a program", "    python3 scripts/lib/a.py --selftest || return 1\n", False),
        ("a call into a pipe", "python3 scripts/lib/a.py --selftest | tail -1\n", False),
        ("a call in a substitution", 'out="$(bash scripts/b.sh --selftest)"\n', False),
        ("a comment", '# [ "$1" = "--selftest" ]\n', False),
        ("a compare that excludes it", '[[ "$1" != --selftest ]] || usage\n', False),
        ("another word that begins as it does", "    --selftest-only)\n", False),
    ):
        expect(f"{name} {'takes' if want else 'does not take'} the arm", takes_selftest(text) is want)
    shells = {"scripts/a.sh": "    --selftest) selftest ;;\n", "scripts/lib/deep/b.sh": '[ "$1" = --selftest ]\n',
              "scripts/caller.sh": "bash scripts/a.sh --selftest\n", "tools/c.sh": "    --selftest) x ;;\n"}
    picked = selection([*shells, "scripts/gone.sh"], shells.get, [])
    expect("a changed shell script below scripts/ that takes the arm is selected, at any depth, and no other",
           picked == [Arm(rel, SELFTEST, "its source changed") for rel in ("scripts/a.sh", "scripts/lib/deep/b.sh")],
           picked)
    ran = [arm_command(Arm(rel, SELFTEST, ""))[-3:] for rel in ("scripts/a.sh", "scripts/lib/a.py")]
    expect("it is run by bash, and a module by python",
           ran == [["bash", "scripts/a.sh", SELFTEST], ["-B", "scripts/lib/a.py", SELFTEST]], ran)

    # The declaration. Red when a table the module states is not read as stated, or one that
    # cannot be read passes as no declaration.
    stated = 'ARM_READS = {"--selftest": ("deploy/a.toml", "configs/**"), "--check": ("crates/*/Cargo.toml",)}\n'
    expect("a literal table is read as its arms and globs",
           declared_reads(stated) == {"--selftest": ("deploy/a.toml", "configs/**"),
                                      "--check": ("crates/*/Cargo.toml",)}, declared_reads(stated))
    expect("a part of a file is read as its path and pattern",
           declared_reads('ARM_READS = {"--check": ("a", ("b.toml", r"^x$"))}\n') == {"--check": ("a", ("b.toml", "^x$"))})
    expect("an annotated table is read too",
           declared_reads('ARM_READS: dict = {"--check": ("a",)}\n') == {"--check": ("a",)})
    expect("a module that names the table only in a comment or a string declares nothing",
           declared_reads('# ARM_READS = {"--check": ("a",)}\nX = "ARM_READS"\n') == {})
    expect("a table inside a function is no declaration of the module",
           declared_reads('def f():\n    ARM_READS = {"--check": ("a",)}\n') == {})
    for name, text, words in (
        ("a computed table", 'ARM_READS = dict(x=("a",))\n', "no literal table"),
        ("an empty table", "ARM_READS = {}\n", "no table of arms"),
        ("a key that is no arm", 'ARM_READS = {"check": ("a",)}\n', "no arm"),
        ("a list in place of a tuple", 'ARM_READS = {"--check": ["a"]}\n', "no tuple"),
        ("no glob", 'ARM_READS = {"--check": ()}\n', "no tuple"),
        ("an absolute glob", 'ARM_READS = {"--check": ("/etc/x",)}\n', "no tuple"),
        ("a part with no pattern", 'ARM_READS = {"--check": (("a",),)}\n', "no tuple"),
        ("a part of an absolute path", 'ARM_READS = {"--check": (("/etc/x", "a"),)}\n', "no tuple"),
        ("a part whose pattern is none", 'ARM_READS = {"--check": (("a", "("),)}\n', "no tuple"),
        ("a module that does not parse", "ARM_READS = {\n", "does not parse"),
    ):
        try:
            declared_reads(text)
            expect(f"{name} is refused", False, "read")
        except ValueError as err:
            expect(f"{name} is refused, saying why ({err})", words in str(err), str(err))

    # The globs. Red when a star crosses a directory, or a double star does not.
    for glob, path, want in (
        ("deploy/Kconfig.*", "deploy/Kconfig.limits", True),
        ("deploy/Kconfig.*", "deploy/Kconfig", False),
        ("configs/**", "configs/profiles/host-peer.conf", True),
        ("crates/*/Cargo.toml", "crates/wz-session-core/Cargo.toml", True),
        ("crates/*/Cargo.toml", "crates/a/b/Cargo.toml", False),
        ("**/Cargo.toml", "Cargo.toml", True),
        ("**/Cargo.toml", "crates/a/b/Cargo.toml", True),
        ("deploy/wz-config.toml", "deploy/wz-config.toml.bak", False),
        ("a?c", "abc", True),
        ("a?c", "a/c", False),
    ):
        expect(f"{glob} {'names' if want else 'does not name'} {path}", matches(path, (glob,)) == want)

    # The import closure: what an arm reads of its siblings' code.
    lib = {
        "scripts/lib/top.py": "import os\nimport mid  # noqa\nfrom json import loads\n",
        "scripts/lib/mid.py": "from low import x\n",
        "scripts/lib/low.py": '"""A note: import library of the DLL."""\nimport mid, os\n',
        "scripts/lib/other.py": "import json\n",
    }
    siblings = set(lib)
    expect("the closure is the module and every sibling it imports, transitively, through a cycle",
           import_closure("scripts/lib/top.py", lib.get, siblings)
           == {"scripts/lib/top.py", "scripts/lib/mid.py", "scripts/lib/low.py"},
           import_closure("scripts/lib/top.py", lib.get, siblings))
    expect("a standard module and a word no sibling has are no siblings",
           sibling_imports(lib["scripts/lib/low.py"], siblings) == {"scripts/lib/mid.py"})

    # The selection over a fixture library. Red when a declared arm is not selected by its globs
    # or its imports, when one is selected by what it does not read, or when a changed module's
    # own selftest is lost.
    lib = {
        "scripts/lib/judge.py": 'import helper\nARM_READS = {"--selftest": ("deploy/table.toml",), '
                                '"--check": ("crates/*/Cargo.toml",)}\np.add_argument("--selftest")\n',
        "scripts/lib/helper.py": "VALUE = 1\n",
        "scripts/lib/alone.py": 'p.add_argument("--selftest")\n',
        "scripts/lib/bad.py": "ARM_READS = {1: 2}\n",
    }
    modules = sorted(set(lib) - {"scripts/lib/bad.py"})
    for name, changed, want in (
        ("a glob of the arm names the change", ["deploy/table.toml"], [("scripts/lib/judge.py", SELFTEST)]),
        ("a module the arms import changed", ["scripts/lib/helper.py"],
         [("scripts/lib/judge.py", "--check"), ("scripts/lib/judge.py", SELFTEST)]),
        ("the declaring module itself changed", ["scripts/lib/judge.py"],
         [("scripts/lib/judge.py", "--check"), ("scripts/lib/judge.py", SELFTEST)]),
        ("another arm's glob", ["crates/wz-a/Cargo.toml"], [("scripts/lib/judge.py", "--check")]),
        ("a module the arms import reads the change", ["deploy/helped.toml"],
         [("scripts/lib/judge.py", "--check"), ("scripts/lib/judge.py", SELFTEST)]),
        ("nothing an arm reads", ["deploy/other.toml", "crates/wz-a/src/lib.rs"], []),
        ("an undeclared module, by its own source alone", ["scripts/lib/alone.py", "deploy/table.toml"],
         [("scripts/lib/alone.py", SELFTEST), ("scripts/lib/judge.py", SELFTEST)]),
    ):
        got = [(a.module, a.arm) for a in selection(changed, lib.get, modules,
                                                    {"scripts/lib/helper.py": ("deploy/helped.toml",)})]
        expect(f"selected where {name}", got == want, got)
    why = selection(["deploy/table.toml"], lib.get, modules)
    expect("a selected arm says the path it reads", [a.why for a in why] == ["it reads deploy/table.toml"], why)
    try:
        selection(["x"], lib.get, sorted(lib))
        expect("a declaration that cannot be read stops the selection", False)
    except ValueError as err:
        expect("a declaration that cannot be read stops the selection, naming its module",
               str(err).startswith("scripts/lib/bad.py: "), str(err))

    # A part of a file. Red when a change beside the part asks the arm, or one in it, or one that cannot be told,
    # does not.
    parted = {"scripts/lib/part.py": 'ARM_READS = {"--selftest": (("t.toml", r"^x = .*$"),)}\n', "t.toml": "x = 1\ny = 1\n"}
    for name, before, want in (
        ("beside it", "x = 1\ny = 2\nz = 3\n", []),
        ("in it", "x = 2\ny = 1\n", ["it reads a part of t.toml that changed"]),
        ("that gave it its text", "y = 1\n", ["it reads a part of t.toml that changed"]),
        ("that made the file", None, ["it reads a part of t.toml that changed"]),
    ):
        got = [arm.why for arm in selection(["t.toml"], parted.get, ["scripts/lib/part.py"], {}, {"t.toml": before}.get)]
        expect(f"an arm that reads a part of a file is {'' if want else 'not '}asked for a change {name}", got == want, got)

    inherited = inherited_reads({"lib/a.py", "lib/b.py"}, {"lib/b.py": ("t.toml",), "lib/c.py": ("u.toml",)})
    expect("an arm reads through the modules of its closure alone", inherited == ("t.toml",), inherited)
    found = read_through_findings({"lib/a.py": ("t/*.toml",), "lib/gone.py": ("t/b.toml", "t/none.toml")},
                                  {"lib/a.py"}, {"t/b.toml"})
    expect("a row of reads through no module, and one of no path, are each named", found == [
        "READ_THROUGH names lib/gone.py, which is no module of scripts/lib",
        "READ_THROUGH gives lib/gone.py t/none.toml, which names no tracked path"], found)
    # The budgets. Red when the row of a tool the arm is, imports or starts does not ask it, or another tool's does.
    held_by = {"scripts/lib/arm.py": 'import tool_memory, helper\nARM_READS = {"--check": ("scripts/lib/started.py",)}\n',
               "scripts/lib/helper.py": "", "scripts/lib/started.py": "", "scripts/lib/other.py": "",
               "scripts/lib/tool_memory.py": ""}
    budgets = "scripts/lib/tool_budgets.toml"
    rows = {name: f'[tool."{name}"]\nmem_mb = 1\nwhere = "bx"\n'
            for name in ("arm.py", "arm.py --check", "arm.pyx", "helper.py", "other.py", "started.py --write")}
    held_by[budgets] = "# of the tools\n\n" + "\n".join(rows.values())
    asked_by = {name: [arm.arm for arm in selection(
        [budgets], held_by.get, sorted(rel for rel in held_by if rel.endswith(".py")),
        was={budgets: held_by[budgets].replace(row, row.replace("= 1", "= 2"))}.get)] for name, row in rows.items()}
    expect("a budget asks the arms of the tool it holds and of those that import or start it, and no other",
           asked_by == {name: [] if name in ("arm.pyx", "other.py") else ["--check"] for name in rows}, asked_by)
    of_judge = parts(all_reads((), {"scripts/lib/tool_memory.py", "scripts/lib/changed_gate_selftests.py"},
                               lib_modules_on_disk()))
    expect("and the rows of a tool of the tree are found in the tree's table", any(
        'changed_gate_selftests.py --selftest"]' in part_of_text(read_tracked(path) or "", pattern)
        for path, pattern in of_judge), of_judge)
    expect("an arm that opens the table for itself reads all of it, which the rows it is held by do not say",
           missed_reads("scripts/lib/arm.py", "--check", {budgets}, {"scripts/lib/tool_memory.py"}, (), READ_THROUGH)[0]
           == 1)

    # The audit's reading of its lines.
    root = "/w/tree"
    argv, given = audited("scripts/lib/a.py", "--arm", "/tools/python", {"WHERE": "there"}, "/scratch/reads")
    # Red when an arm another program starts is read with this process's interpreter or without that one's words.
    expect("an arm is audited by the interpreter and with the environment it is asked with",
           (argv[0], argv[-2:], given["WHERE"], given["WZ_ARM_READS_OUT"])
           == ("/tools/python", ["scripts/lib/a.py", "--arm"], "there", "/scratch/reads"), (argv[0], argv[-2:]))
    # Red when every audit takes a look for a read, or none can.
    expect("a look is told where it is asked for alone", (given["WZ_ARM_LOOKS"], audited(
        "scripts/lib/a.py", "--arm", "python3", {}, "/scratch/reads", True)[1]["WZ_ARM_LOOKS"]) == ("", "1"))
    of_looks: dict[str, Callable] = {}
    exec(LOOKER, of_looks)
    seen: list[str] = []

    class Keeps:
        stat = of_looks["looker"](seen.append, lambda path, follow_symlinks: (path, follow_symlinks), os)

    # Red when os.stat is told by a function, which a class that keeps it hands itself to.
    expect("a class that keeps os.stat as its own looks as it did, and is told",
           (Keeps().stat("/w/looked", follow_symlinks=True), seen) == (("/w/looked", True), ["look /w/looked"]), seen)
    reads, spawned = tracked_reads(
        ["/w/tree/deploy/a.toml", "/w/tree/./configs/p.conf", "/usr/lib/python3/json/__init__.py",
         "/w/tree/scripts/lib/__pycache__/x.pyc", "/w/tree/vendor/sub/include/a.h", "/w/treeish/deploy/a.toml",
         "look /w/tree/configs/looked.toml", "look /w/tree/configs", "spawn cargo"],
        root, {"deploy/a.toml", "configs/p.conf", "configs/looked.toml"}, {"vendor/sub"})
    expect("an audit reads the tracked paths below the root, looked at or opened, a submodule's file as its gitlink, and "
           "the programs started",
           (reads, spawned) == ({"deploy/a.toml", "configs/p.conf", "configs/looked.toml", "vendor/sub"}, {"cargo"}),
           (reads, spawned))
    expect("a read neither the globs nor the closure name is undeclared, and only that",
           undeclared({"deploy/a.toml", "scripts/lib/helper.py", "configs/p.conf"}, {"scripts/lib/helper.py"},
                      ("deploy/*.toml",)) == ["configs/p.conf"])

    row = ("deploy/a.toml", "^x$")
    expect("a part is named by itself or by its file, and a file by no part of it",
           [undeclared({read}, set(), (declared,)) for read, declared in (
               (row, row), (row, "deploy/*.toml"), ("deploy/a.toml", row), (row, ("deploy/a.toml", "^y$")))]
           == [[], [], ["deploy/a.toml"], ["the part '^x$' of deploy/a.toml"]])
    # The recorder, over what this process does. Red when an arm that opens a file whole beside its part of it is
    # taken at its declaration, a read by the part is taken for one of the file, or what a tool opens beside its
    # own budget is taken for that.
    made: dict[str, Callable] = {}
    exec(RECORDER, made)
    with tempfile.TemporaryDirectory(prefix="wz-arm-part-") as held:
        there = Path(held).resolve()
        for name in ("t.toml", "u.toml"):
            (there / name).write_text("x = 1\ny = 1\nx = 2\n", encoding="utf-8")
        t, u, pattern = there / "t.toml", there / "u.toml", "^x = .*$"
        tool: dict[str, Callable] = {}
        exec(compile("def hold(path):\n    open(path).close()\n\n\ndef own(path):\n    open(path).close()\n",
                     str(there / "tool_memory.py"), "exec"), tool)

        def recorded(act: Callable[[], object], by_part: bool = True) -> set[Read]:
            lines: list[str] = []
            hook = made["recorder"](lines.append, by_part)
            on = [True]
            # A hook is there until the process ends, so it is told when to stop.
            sys.addaudithook(lambda event, args: hook(event, args) if on[0] else None)
            act()
            on[0] = False
            return tracked_reads(lines, str(there), {"t.toml", "u.toml"}, set())[0]

        given_part: list[str] = []
        for name, act, by_part, want in (
            ("a part of a file", lambda: given_part.append(read_part(t, pattern)), True, {("t.toml", pattern)}),
            ("a part of a file, then the file", lambda: (read_part(t, pattern), t.read_text(encoding="utf-8")), True,
             {("t.toml", pattern), "t.toml"}),
            ("a part of one file and the whole of another", lambda: (read_part(t, pattern), u.read_bytes()), True,
             {("t.toml", pattern), "u.toml"}),
            ("a part where bx is asked, which knows files", lambda: read_part(t, pattern), False, {"t.toml"}),
            ("a file to write it", lambda: open(u, "a").close(), True, set()),
            ("its own budget", lambda: tool["hold"](str(t)), True, set()),
            ("a file by the module that holds it, past that", lambda: tool["own"](str(t)), True, {"t.toml"}),
        ):
            got = recorded(act, by_part)
            expect(f"an arm that opens {name} is recorded so", got == want, got)
        expect("and it is given the part's text alone", given_part == ["x = 1\nx = 2"], given_part)

    # What a landing's run of a declared arm refuses it for. Red while an arm that passes and reads past
    # its table is taken for good, or a failed arm's words are lost to what it read.
    table = ("crates/**/Cargo.toml",)
    root_manifest = missed_reads("scripts/lib/g.py", SELFTEST, {"Cargo.toml", "crates/a/Cargo.toml", "t.toml"},
                                 {"scripts/lib/g.py", "scripts/lib/h.py"}, table, {"scripts/lib/h.py": ("t.toml",)})
    expect("an arm that reads a file its table leaves out is refused by that file", audited_verdict(0, "ok", root_manifest)
           == (1, f"scripts/lib/g.py --selftest reads what {ARM_READS_NAME} does not name: Cargo.toml"), root_manifest)
    expect("an arm that failed is told by its own words", audited_verdict(3, "boom", root_manifest) == (3, "boom"))
    expect("an arm that reads what it declares passes", audited_verdict(0, "ok", missed_reads(
        "scripts/lib/g.py", SELFTEST, {"crates/a/Cargo.toml"}, set(), table, {})) == (0, "ok"))

    # A gate red on main and on the change. Red while a line main says is laid at the change, or one the change
    # brings is taken for main's.
    ours, mains = Path("/w/ours"), Path("/w/mains")
    said = "gate: 3 of 41 rows\n  /w/mains/a.rs:12 is wrong\n  [ok] a case\n"
    for name, output, want in (
        ("the same findings, on other lines and in another checkout",
         "gate: 3 of 44 rows\n  /w/ours/a.rs:19 is wrong\n", []),
        ("one more case that passes", "gate: 3 of 41 rows\n  /w/ours/a.rs:12 is wrong\n  [ok] b case\n", []),
        ("a finding main has not", "  /w/ours/a.rs:12 is wrong\n  /w/ours/b.rs:1 is wrong\n", ["  /w/ours/b.rs:1 is wrong"]),
        ("a finding main has once and the change twice", "  /w/ours/a.rs:12 is wrong\n  /w/ours/a.rs:30 is wrong\n",
         ["  /w/ours/a.rs:30 is wrong"]),
        ("another end than main's findings", "Traceback (most recent call last):\n", ["Traceback (most recent call last):"]),
    ):
        got = brought(output, ours, said, mains)
        expect(f"what a change brings to a red of main: {name}", got == want, got)

    green, red, worse, lost = (Arm(f"scripts/lib/{name}.py", "--check", "it reads t") for name in "abcd")
    ran = {green: (0, "", 0.1), red: (1, "t:3 is wrong\n", 0.2), worse: (1, "t:3 is wrong\nu:1 is wrong\n", 0.3),
           lost: (2, "boom\n", 0.4)}
    mains = {red: (1, "t:9 is wrong\n", 0.2), worse: (1, "t:9 is wrong\n", 0.2), lost: (0, "", 0.2)}
    got = refusals(ran, ours, mains, mains_root=Path("/w/mains"))
    expect("a change is refused for the red it makes and the line it adds, and not for main's red",
           got == {worse: "it is red on main too, and does not say there:\nu:1 is wrong", lost: "boom"}, got)
    # An arm says more on its error stream after the case that failed, as what it ran says there.
    case = "  gate selftest FAIL: two plays meet {'a': False}"
    got = refusals({lost: (1, "\n".join([case, *(f"provisioned {n}" for n in range(30))]), 0.1)}, ours, {}, Path("/w/mains"))
    expect("a refused arm is shown by the case that failed, whatever it says after it",
           got[lost].split("\n")[0] == case and len(got[lost].split("\n")) == ARM_LINES_SHOWN, got)
    got = refusals({red: ran[red]}, ours, {}, Path("/w/mains"))
    expect("a red main's run was not made of is the change's", got == {red: "t:3 is wrong"}, got)
    kept = Arm("scripts/lib/e.py", SELFTEST, "it reads t")
    lines = told([red], {red: (1, "read 3\nt: FAIL -- wrong\nend\n", 0.2)}, {})
    expect("main's red is told with what it says fails", lines[0].endswith("(0.2 s; it reads t): t: FAIL -- wrong"), lines)
    got = [line.split(" (")[0].split() for line in told([green, red, worse, kept], {a: ran[a] for a in (green, red, worse)},
                                                        {worse: "x"})]
    expect("each arm is told by its verdict, main's red and a kept pass among them", got[:4] == [
        ["ok", green.module, "--check"], ["main's", "red", red.module, "--check"],
        ["FAIL", "rc=1", worse.module, "--check"], ["ok", kept.module, SELFTEST]], got)

    # The name a pass is kept under. Red while a change of what the arm reads finds the old pass.
    files = {"scripts/lib/judge.py": 'import helper\nARM_READS = {"--selftest": ("t/*",), "--check": ("t/*",)}\n',
             "scripts/lib/helper.py": "", "scripts/lib/alone.py": 'p.add_argument("--selftest")\n',
             "scripts/lib/changed_gate_selftests.py": "", "t/a": "", "u/other": ""}

    def name(arm: str = SELFTEST, module: str = "judge", day: str = "d", moved: tuple[str, ...] = (),
             table: tuple[str, ...] | None = None, **ids: str) -> str | None:
        listing = [f"100644 {ids.get(Path(rel).stem, '1')} 0\t{rel}" for rel in files]
        return Checkout(ours, listing, list(moved), files.get).pass_key(Arm(f"scripts/lib/{module}.py", arm, ""), day, table)

    # Red if a read that names nothing is taken for one: it selects its arm for no change.
    held = Checkout(ours, [f"100644 1 0\t{rel}" for rel in files], [], files.get)
    got = held.reads_nothing("scripts/lib/judge.py", "--check", ("t", "t/*"))
    expect("an arm that declares a directory by its name alone declares a read of nothing",
           got == ["scripts/lib/judge.py --check: t names no tracked path, so it declares a read of nothing"], got)
    parted = [held.reads_nothing("m.py", "--check", ((path, pattern),)) for path, pattern in (("t/a", "x"), ("gone", "x"))]
    expect("so is one that names a part no file has", [len(one) for one in parted] == [1, 1], parted)
    first = name()
    expect("a pass is found over the same content, whatever else moved", first is not None and first == name(other="2"))
    expect("and not once a path it reads, a module it imports or the day is another",
           len({first, name(a="2"), name(helper="2"), name(day="e")}) == 4)
    expect("no pass is kept of a check, of a selftest that declares nothing, or of files the index has not",
           [name("--check"), name(module="alone"), name(moved=("t/a",))] == [None] * 3 and name(moved=("u/other",)) == first)
    alone = [name(module="alone", table=table, **ids) for table, ids in ((("t/*",), {}), (("t/*",), {"a": "2"}), ((), {}), ((), {"a": "2"}))]
    expect("one that declares nothing is named by what another table says it reads, a check too",
           len(set(alone[:3])) == 3 and alone[2] == alone[3] is not None and name("--check", table=("t/*",)) not in {None, first}, alone)
    files |= {"scripts/lib/part.py": 'ARM_READS = {"--selftest": (("u/other", r"^x = .*$"),)}\n', "u/other": "x = 1\ny = 1\n"}
    first = name(module="part")
    files["u/other"] = "x = 1\ny = 2\n"
    beside = name(module="part", other="2")
    files["u/other"] = "x = 2\ny = 2\n"
    expect("a pass of an arm that reads a part is found where the file changed beside it, and not where the part did",
           first is not None and first == beside != name(module="part", other="3"))

    # What imports what changed. Red while a module that stands on a changed one is asked by no landing, or one that is asked
    # builds, takes minutes, or declares what it reads and is asked by that.
    word = 'p.add_argument("--selftest")\n'
    using = {"scripts/lib/base.py": word, "scripts/lib/user.py": f"import base\n{word}", "scripts/lib/late.py": f"def f():\n    from base import x\n{word}",
             "scripts/lib/far.py": f"import user\n{word}", "scripts/lib/legless.py": f"import base\n{word}", "scripts/lib/builds.py": f"import base\n{word}",
             "scripts/lib/stated.py": f'import base\nARM_READS = {{"--selftest": ("t",)}}\n{word}',
             f"scripts/lib/{min(LONG)}.py": f"import base\n{word}",
             RUNCI: "layer_x() {\n    _runci_leg builds.selftest -- python3 scripts/lib/builds.py --selftest\n}\n" + f"{STATIC_LANE}() {{\n" + "".join(
                 f"    _runci_leg {name}.selftest -- python3 scripts/lib/{name}.py --selftest{end}\n"
                 for name, end in (("base", ""), ("user", " >/dev/null"), ("late", ""), ("far", ""), ("stated", ""), (min(LONG), ""))) + "}\n"}
    modules = [rel for rel in using if rel != RUNCI]
    got = importers(["scripts/lib/base.py", "README.md"], using.get, modules)
    expect("a change of a module asks those that import it by name, one step up, with no table and as legs of the static gates",
           got == ([Arm(f"scripts/lib/{name}.py", SELFTEST, "it imports scripts/lib/base.py") for name in ("late", "user")], [min(LONG)]), got)
    got = importers(["scripts/lib/base.py", "scripts/lib/user.py"], using.get, modules)[0]
    expect("one that changed itself is asked for that, and not twice", [a.module for a in got] == ["scripts/lib/far.py", "scripts/lib/late.py"], got)
    gone = {rel: text for rel, text in using.items() if rel != "scripts/lib/base.py"}
    got = importers(["scripts/lib/base.py"], gone.get, [rel for rel in modules if rel in gone])[0]
    expect("one the change deleted asks them too", [a.module for a in got] == ["scripts/lib/late.py", "scripts/lib/user.py"], got)
    expect("a change of no module asks none", importers(["README.md", RUNCI], using.get, modules) == ([], []))

    # Which names of a module a change moves. Red where one that reaches a changed definition is taken for unmoved.
    before = ("import re\nLIMIT = 3\nA, B = 1, 2\nT = {}\nT['k'] = 1\n\n\ndef inner(n):\n    return n < LIMIT\n\n\n"
              "def outer(n):\n    return inner(n)\n\n\nclass K:\n    x = 1\n\n\ndef make():\n    return K()\n\n\ndef apart():\n    return 1\n\n\n"
              "def sets():\n    global STATE\n    STATE = 1\n\n\ndef by_text():\n    return globals()['apart']\n\n\n"
              "if re:\n    WHERE = apart()\n\nif __name__ == '__main__':\n    make()\n")
    for said, old, new, want in (
            ("a comment moves none", "LIMIT = 3", "# three\nLIMIT = 3", set()),
            ("what it does as a program moves none", "    make()\n", "    outer(1)\n", set()),
            ("a constant moves what reads it, to the end", "LIMIT = 3", "LIMIT = 4", {"LIMIT", "inner", "outer", "by_text"}),
            ("an attribute of a class moves what makes one", "    x = 1", "    y = 1", {"K", "make", "by_text"}),
            ("a value given in a block, or to several names", "def apart():\n    return 1", "def apart():\n    return 2", {"apart", "WHERE", "by_text"}),
            ("one name of several moves them all", "A, B = 1, 2", "A, B = 1, 3", {"A", "B", "by_text"}),
            ("an entry of a table moves the table", "T['k'] = 1", "T['k'] = 2", {"T", "by_text"}),
            ("a name a function sets is moved with it", "    STATE = 1", "    STATE = 2", {"sets", "STATE", "by_text"}),
            ("a name taken away is moved", "def make():", "def made():", {"make", "made", "by_text"}),
            ("another way to write a constant moves none", "LIMIT = 3", "LIMIT = (0x3)", set()),
            ("a constant of another kind moves it", "A, B = 1, 2", "A, B = 1, 2.0", {"A", "B", "by_text"}),
            ("one more argument moves the function", "def make():", "def make(x=1):", {"make", "by_text"}),
            ("a statement that gives no name a value is told by none", "LIMIT = 3", "LIMIT = 3\nre.purge()", None),
            ("a text that does not parse is told by none", "LIMIT = 3", "LIMIT =", None)):
        got = moved_names(before.replace(old, new), before)
        expect(f"moved names: {said}", old in before and got == want, got)
    expect("moved names: a module that was not there is told by none", moved_names(before, None) is None and moved_names(None, before) is None)
    expect("moved names: the docstring is one", moved_names('"""b"""\nX = 1\n', '"""a"""\nX = 1\n') == {"__doc__"})
    for said, text, want in (
            ("an attribute of it, by any name it is given", "import base as b\nb.f(b.C.x)\n", {"f", "C"}),
            ("a name taken from it", "def f():\n    from base import x as y, z\n", {"x", "z"}),
            ("a name read by its text", "import base\ngetattr(base, 'x')\n", None),
            ("the module handed on", "import base\nfor m in (base,):\n    m.f()\n", None),
            ("every name", "from base import *\n", None),
            ("where its file is", "import base\nopen(base.__file__)\n", None),
            ("an import only its text holds", "PROGRAM = '''\nimport base\nbase.f()\n'''\n", None)):
        got = names_used(text, "base")
        expect(f"names used: {said}", got == (None if want is None else (want, set())), got)
    start = "\n\nif __name__ == '__main__':\n    import base\n\n    base.make()\n"
    for said, text, want in (("what it does as a program is told apart", "X = 1" + start, (set(), {"make"})),
                             ("a name its code says too is of its code", "import base\nbase.make()" + start, ({"make"}, set())),
                             ("the module handed on as it starts", "X = 1" + start.replace("base.make()", "run(base)"), None),
                             ("a text whose program is not its end", "X = 1" + start + "import base\nbase.apart()\n", ({"apart"}, {"make"}))):
        got = reached_names(text, "base")
        expect(f"names used: {said}", got == want and got == names_used(text, "base"), got)
    for said, text, want in (
            ("another name of it", "import base\n# base.py says why\nbase.f(base.C)\n", True), ("no name of it, taken by name", "from base import f, C\nf(C)\n", True),
            ("the moved name", "import base\nbase.f(base.LIMIT)\n", False), ("the moved name in a string", "import base\nrun(base.f, 'LIMIT')\n", False),
            ("every name", "from base import *\n", False), ("the module handed on", "import base\nrun(base)\n", False),
            ("the module handed on by another name", "import base as b\nrun(b)\n", False), ("it on the line that imports it", "import base; run(base)\n", False),
            ("where its file is", "import base\nopen(base.__file__)\n", False), ("another name of it, by another name", "import base as b\nb.f()\n", True)):
        expect(f"said by the text alone: {said}", says_none_of(text, "base", {"LIMIT"}) is want
               and (not want or not {"LIMIT"} & set().union(*names_used(text, "base") or ({"LIMIT"},))), text)
    asked = {"scripts/lib/base.py": before.replace("LIMIT = 3", "LIMIT = 4"), "scripts/lib/other.py": "Y = 2\n",
             "scripts/lib/calls.py": f"import base\nbase.outer(1)\n{word}", "scripts/lib/idle.py": f"import base\nbase.make()\n{word}",
             "scripts/lib/text.py": f"import base\ngetattr(base, name)\n{word}", "scripts/lib/two.py": f"import base\nimport other\nbase.make(other.Y)\n{word}",
             RUNCI: f"\n{STATIC_LANE}() {{\n" + "".join(f"    _runci_leg {name}.selftest -- python3 scripts/lib/{name}.py --selftest\n"
                                                      for name in ("calls", "idle", "text", "two")) + "}\n"}
    was = {"scripts/lib/base.py": before, "scripts/lib/other.py": "Y = 1\n"}
    got = {a.module: a.why for a in importers(["scripts/lib/base.py", "scripts/lib/other.py"], asked.get, [*asked], was.get)[0]}
    expect("an importer is asked for a moved name it uses, of any changed module, or where it cannot be told; one that uses none is not",
           got == {"scripts/lib/calls.py": "it uses outer of scripts/lib/base.py", "scripts/lib/text.py": "it imports scripts/lib/base.py",
                   "scripts/lib/two.py": "it uses Y of scripts/lib/other.py"}, got)
    starts = {"scripts/lib/base.py": before.replace("    x = 1", "    y = 1"), RUNCI: asked[RUNCI],
              **{f"scripts/lib/{name}.py": word + start for name in ("calls", "idle", "text")}, "scripts/lib/two.py": f"import base\nbase.apart()\n{word}{start}"}
    got = {name: [(a.module, a.why) for a in importers(["scripts/lib/base.py"], starts.get, [*starts], old.get)[0]]
           for name, old in (("told", was), ("untold", {}), ("unused", {"scripts/lib/base.py": starts["scripts/lib/base.py"].replace("LIMIT = 3", "LIMIT = 4")}))}
    first = ("scripts/lib/calls.py", "it starts by scripts/lib/base.py, as others do")
    expect("of those that say it only as they start, one is asked for all", got == {
        "told": [first], "untold": [first, ("scripts/lib/two.py", "it imports scripts/lib/base.py")], "unused": []}, got)

    # The two changes of 2026-12-12, on this tree's own declarations. Red while the module that
    # judged each declares nothing of what it reads.
    # Each text is read as it is asked for: those of every module together are most of what this holds.
    modules = lib_modules_on_disk()
    for name, changed, arm in INCIDENTS:
        got = [(a.module, a.arm) for a in selection(list(changed), read_tracked, modules)]
        expect(f"{name} selects {arm[0]} {arm[1]}", arm in got, got)
    got = [(a.module, a.arm) for a in selection(["scripts/wz-verify.sh", "scripts/run-ci.sh"], read_tracked, modules)
           if a.module.endswith(".sh")]
    expect("the script the landing's gates are run by is selected where it changes, and the lanes' is not",
           got == [("scripts/wz-verify.sh", SELFTEST)], got)
    # Red once the lane of the static gates is called or written otherwise, so that no importer is asked.
    ledger = read_tracked("scripts/lib/gate_ledger.py") or ""
    changed_class = {"scripts/lib/gate_ledger.py": re.sub(r"(?m)^(class \w+[^\n]*:)$", r"\1\n    ANOTHER = 1", ledger)}
    got = {arm.module for arm in importers(["scripts/lib/gate_ledger.py"], read_tracked, modules, changed_class.get)[0]}
    expect("a change of the ledger's classes asks what stands on them (f4c0d61a446)", "scripts/lib/dll_lanes.py" in got, got)
    unknown = LONG - {Path(rel).stem for rel in static_legs(read_tracked(RUNCI) or "")}
    expect("each selftest left out for its length is a leg of the static gates", not unknown, unknown)
    got = selection(["LICENSE"], read_tracked, modules)
    expect("CONTROL: a change no arm reads selects nothing", got == [], got)

    if failures:
        print(f"changed-gate-selftests selftest: {len(failures)} arm(s) FAILED")
        return 1
    print("changed-gate-selftests selftest: every arm passes")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--selftest", action="store_true", help="drive the membership rule")
    parser.add_argument("--check", action="store_true", help="hold every declaration of what an arm reads")
    parser.add_argument("--range", dest="diff_range", help="the change's diff range, A..B")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    if args.check:
        return check()
    if not args.diff_range:
        parser.error("--range A..B is required unless --selftest or --check")
    return run(args.diff_range)

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    raise SystemExit(main())
