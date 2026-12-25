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
name, `**` across directories). An arm declared so is selected where the change touches a
path one of its globs names, or the source of a module of scripts/lib it imports,
transitively (`import_closure`, its own source among them). Declaring an arm says it builds
nothing and ends in seconds: the selection runs before a landing (`land_preflight.py`), where
an arm that builds, as Layer C1bn's probes do, has no place. A module that declares nothing
is selected by its own source alone, as before.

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

## Gates of tools/wz-verify that any path can turn red

`wz-verify change`, which the commit hook and the door ask, answers for a gate only what the moved paths
hold. Of the gates in `PORTS` the answer is in no moved path: a name some prose spells goes from the last
file that carried it. They read the tree whole, in one process (`wz-verify ask`), beside the arms, and a
red is held to main's own run as an arm's is. Any other gate stays with Layer C0, or `change`. A range
that moves only `docs/`, which none of them reads for what it judges, asks none. Where the tool could not be
asked the range is not judged and the run ends 2.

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
is not a member. A module that declares nothing is not selected by what it imports either, nor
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
from typing import Callable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import plan_store  # noqa: E402
from git_tree import GitError, checkout_apart, clean_env  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]
LIB_PREFIX = "scripts/lib/"
SHELL_PREFIX = "scripts/"
SELFTEST = "--selftest"
#: The name of the top-level table a module declares what its build-free arms read by.
ARM_READS_NAME = "ARM_READS"
#: What a module of scripts/lib reads whoever imports it, by the module's path: the globs every arm
#: whose import closure holds the module reads too (`tool_memory.hold` reads the budgets beside it).
#: Said here and not in `tool_memory.py`: every tool imports that module, so a file it named each
#: tool would be read as reading; and an install of bx.toml runs it (`install_inputs`), with no table
#: beside it and none needed, so a change to its text repeats that install on every machine.
READ_THROUGH = {
    "scripts/lib/tool_memory.py": ("scripts/lib/tool_budgets.toml",),
    "scripts/lib/lane_units.py": ("tools/wz-verify/wz-plan/lane_units.toml",),
}
#: What runs a gate of tools/wz-verify, and those asked of every range ("Gates of tools/wz-verify that any path can
#: turn red"): text is all they read, and every one of them makes each landing wait for it.
WZ_VERIFY = "scripts/wz-verify.sh"
PORTS = ("completeness_gate", "prose_named_identifier_gate")
#: Where nothing a gate of `PORTS` judges is.
UNASKED = "docs/"
#: Where a machine keeps the passes of the selftests that declare what they read (plan_store.py).
PASSES_STORE = "gate-arms"
#: How many lines of a failed arm's output are shown, and how many undeclared reads are named.
TAIL_LINES = 8
NAMED_READS = 6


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


def _globs(value: object, said: str) -> tuple[str, ...]:
    if (not isinstance(value, tuple) or not value
            or not all(isinstance(g, str) and g and not g.startswith("/") for g in value)):
        raise ValueError(f"{said} no tuple of relative globs")
    return value


def declared_reads(source: str) -> dict[str, tuple[str, ...]]:
    """The module's `ARM_READS`: each arm it declares and the globs of what it reads; empty
    where it declares none. A table that is no literal mapping of an arm (`--word`) to a
    non-empty tuple of globs is a ValueError, so a declaration nobody can read does not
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
    out: dict[str, tuple[str, ...]] = {}
    for arm, globs in table.items():
        if not isinstance(arm, str) or not re.fullmatch(r"--[a-z][a-z0-9-]*", arm):
            raise ValueError(f"{ARM_READS_NAME} names {arm!r}, which is no arm (--word)")
        out[arm] = _globs(globs, f"{ARM_READS_NAME} gives {arm}")
    return out


def inherited_reads(closure: set[str], through: dict[str, tuple[str, ...]]) -> tuple[str, ...]:
    """The globs an arm whose import closure is `closure` reads through a module of it."""
    return tuple(glob for rel in sorted(closure) for glob in through.get(rel, ()))


def read_through_findings(through: dict[str, tuple[str, ...]], modules: set[str], paths: set[str]) -> list[str]:
    """What is wrong with the table of reads through a module: a row of no module, a glob of no path."""
    out = [f"READ_THROUGH names {rel}, which is no module of scripts/lib" for rel in sorted(through)
           if rel not in modules]
    return out + [f"READ_THROUGH gives {rel} {glob}, which names no tracked path" for rel in sorted(through)
                  for glob in through[rel] if not any(matches(path, (glob,)) for path in paths)]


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


def selection(changed: list[str], read, modules: list[str],
              through: dict[str, tuple[str, ...]] = READ_THROUGH) -> list[Arm]:
    """The arms a change of `changed` selects among `modules` (the modules of scripts/lib):
    the `--selftest` of a changed module or shell script that has one, and each declared arm whose globs, whose
    reads through a module it imports (`through`), or whose import closure hold a changed path.
    A declaration that cannot be read is a ValueError naming its module. Pure over `read`
    (path -> source or None)."""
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
        inherited = inherited_reads(closure, through)
        for arm, globs in reads.items():
            hit = next((p for p in changed if p in closure or matches(p, globs + inherited)), None)
            if hit is not None:
                picked.setdefault((rel, arm), f"it reads {hit}")
    return [Arm(module, arm, why) for (module, arm), why in sorted(picked.items())]


def git_lines(root: Path, *args: str) -> list[str]:
    result = subprocess.run(["git", *args], cwd=root, capture_output=True, text=True, check=False, env=clean_env())
    if result.returncode != 0:
        raise SystemExit(f"changed-gate-selftests: git {' '.join(args)} failed "
                         f"(rc={result.returncode}): {result.stderr.strip()}")
    return [line for line in result.stdout.split("\n") if line]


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

    def globs(self, arm: Arm) -> tuple[str, ...] | None:
        """What the arm's module declares it reads, or None where it declares nothing."""
        return declared_reads(self.read(arm.module) or "").get(arm.arm) if is_lib_module(arm.module) else None

    def judge(self, arm: Arm) -> tuple[int, str]:
        """The arm's status and what it said, one that declares its reads run under the audit and refused
        where it reads past them."""
        globs = self.globs(arm)
        if globs is None:
            result = subprocess.run(arm_command(arm), cwd=self.root, capture_output=True, text=True,
                                    stdin=subprocess.DEVNULL, check=False)
            return result.returncode, result.stdout + result.stderr
        status, reads, _, output = audit_arm(self, arm.module, arm.arm)
        return audited_verdict(status, output,
                               missed_reads(arm.module, arm.arm, reads, self.closure(arm.module), globs))

    def pass_key(self, arm: Arm, day: str) -> str | None:
        """The name a pass of the selftest `arm` is kept under on `day`: the content of all it reads. None
        where it declares no reads, or where a file it reads is not on disk as the index has it."""
        globs = self.globs(arm)
        if arm.arm != SELFTEST or globs is None:
            return None
        closure = self.closure(arm.module)
        globs += inherited_reads(closure, READ_THROUGH)
        inputs = sorted(rel for rel in self.oids if rel in closure or matches(rel, globs))
        if self.moved.intersection(inputs):
            return None
        said = [self.read(f"{LIB_PREFIX}{Path(__file__).name}"), sys.version, day, arm.module, arm.arm,
                [[rel, self.oids[rel]] for rel in inputs]]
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
#: What a line that says what fails says.
_FAILS = re.compile(r"\b(?:FAIL|FAILED|ERROR)\b")
#: A line that says a case of a selftest passed.
_PASSED = re.compile(r"\s*\[?(?:selftest )?(?:ok|pass)\b", re.IGNORECASE)


def _comparable(output: str, root: Path) -> list[tuple[str, str]]:
    """Each line of an arm's output that says no pass: as two runs of the arm in two checkouts say it alike,
    and as it was said."""
    made = re.compile(re.escape(tempfile.gettempdir()) + r"/[^\s'\":]+")
    out = []
    for line in output.split("\n"):
        if line.strip() and not _PASSED.match(line):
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
    lines = [line.strip() for line in output.split("\n") if line.strip() and not _PASSED.match(line)]
    return next((line for line in lines if _FAILS.search(line)), lines[-1] if lines else "no word")


def tail(output: str) -> str:
    return "\n".join(output.strip().split("\n")[-TAIL_LINES:])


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
            out[arm] = tail(output)
        elif new := brought(output, root, mains_output, mains_root):
            out[arm] = "it is red on main too, and does not say there:\n" + "\n".join(new[:TAIL_LINES])
    return out


class Unasked(Exception):
    """tools/wz-verify gave no answer, so nothing is known of its gates."""


def ports_of(changed: list[str]) -> list[Arm]:
    """The gates of tools/wz-verify a range that moves `changed` is asked."""
    why = next((path for path in changed if not path.startswith(UNASKED)), None)
    return [Arm(WZ_VERIFY, gate, f"{why} moved") for gate in PORTS] if why is not None else []


def ports_said(arms: list[Arm], printed: str) -> dict[Arm, Ran]:
    """The run of each gate of `arms` in what `wz-verify ask` `printed`."""
    try:
        of = {one["gate"]: (one["code"], one["said"], one["secs"]) for one in json.loads(printed)["gates"]}
        return {arm: of[arm.arm] for arm in arms}
    except (KeyError, TypeError, ValueError) as err:
        raise Unasked(f"wz-verify ask printed no answer: {err!r}") from err


def ask_ports(arms: list[Arm], root: Path) -> dict[Arm, Ran]:
    """Each gate of `arms` run over the checkout at `root`, all in one process of its own tool."""
    if not arms:
        return {}
    done = subprocess.run(["bash", WZ_VERIFY, "ask", *(arm.arm for arm in arms)], cwd=root, capture_output=True, text=True,
                          stdin=subprocess.DEVNULL, check=False)
    if done.returncode != 0:
        raise Unasked(f"wz-verify ask ended {done.returncode}: {tail(done.stderr)}")
    return ports_said(arms, done.stdout)


def run_all(arms: list[Arm], ports: list[Arm], here: Checkout) -> dict[Arm, Ran]:
    """The arms and the gates of tools/wz-verify, run in the checkout `here` side by side."""
    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as beside:
        asked = beside.submit(ask_ports, ports, here.root)
        return {**run_arms(arms, here.judge), **asked.result()}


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
    ports = ports_of(changed)
    try:
        arms = selection(changed, here.read, here.modules)
    except ValueError as err:
        print(f"changed-gate-selftests: FAIL -- a declaration cannot be read: {err}", file=sys.stderr)
        return 1
    if not arms and not ports:
        print(f"changed-gate-selftests: no gate module or shell script with a {SELFTEST} changed in {diff_range}, "
              "and no declared arm reads what it changes")
        return 0
    passes = plan_store.store(PASSES_STORE, checkout=root)
    day = time.strftime("%Y-%m-%d", time.gmtime())
    kept = {arm: passes / key for arm in arms if (key := here.pass_key(arm, day)) is not None}
    known = {arm for arm, path in kept.items() if path.is_file()}
    try:
        ran = run_all([arm for arm in arms if arm not in known], ports, here)
    except Unasked as err:
        print(f"changed-gate-selftests: not judged: {err}", file=sys.stderr)
        return 2
    red = [arm for arm, (status, _, _) in ran.items() if status != 0]
    with tempfile.TemporaryDirectory(prefix="wz-arms-base-") as held:
        at = Path(held, "tree")
        mains: dict[Arm, Ran] = {}
        if red:
            try:
                base = git_lines(root, "rev-parse", "--verify", f"{diff_range.partition('..')[0]}^{{commit}}")[0]
                checkout_apart(root, base, at)
                mains = run_all([arm for arm in red if arm not in ports], [arm for arm in ports if arm in red], checkout_at(at))
            except (GitError, OSError, Unasked) as err:
                print(f"changed-gate-selftests: main's own run of what failed could not be made: {err}", file=sys.stderr)
        refused = refusals(ran, root, mains, at)
    for arm, path in kept.items():
        if arm in ran and ran[arm][0] == 0:
            plan_store.write_text(path, f"{arm.module} {arm.arm}\n")
    print("\n".join(told([*arms, *ports], ran, refused)))
    for arm, said in refused.items():
        # Indented, as whoever shows a part of this reads a finding by its head and what is under it.
        print(f"FAIL {arm.module} {arm.arm}:\n" + "\n".join(f"    {line}" for line in said.split("\n")), file=sys.stderr)
    return 1 if refused else 0


#: Run as `python3 -c AUDIT <module> <arm>`: the arm, with every file it opens to read written,
#: a line each, to `$WZ_ARM_READS_OUT`, and every program it starts as `spawn <name>`.
AUDIT = r'''
import os, runpy, sys
_out = open(os.environ["WZ_ARM_READS_OUT"], "w", encoding="utf-8")
def _hook(event, args, _out=_out, _os=os):
    if event == "open" and args and isinstance(args[0], (str, bytes, _os.PathLike)):
        mode, flags = args[1], (args[2] if len(args) > 2 else 0)
        if isinstance(mode, str):
            writing = any(c in mode for c in "wax") and "+" not in mode
        else:
            writing = isinstance(flags, int) and flags & 3 == _os.O_WRONLY
        if not writing:
            _out.write(_os.path.abspath(_os.fsdecode(args[0])) + "\n")
            _out.flush()
    elif event == "subprocess.Popen" and args:
        _out.write("spawn " + _os.path.basename(_os.fsdecode(args[0] or "?")) + "\n")
        _out.flush()
sys.addaudithook(_hook)
_module, _arm = sys.argv[1], sys.argv[2]
sys.path.insert(0, os.path.dirname(os.path.abspath(_module)))
sys.argv = [_module, _arm]
runpy.run_path(_module, run_name="__main__")
'''


def tracked_reads(lines: list[str], root: str, tracked: set[str], gitlinks: set[str]) -> tuple[set[str], set[str]]:
    """What an audit's lines say an arm read of the tree (each path below `root` that is
    tracked, or the gitlink a path inside a submodule is under), and the programs it started."""
    reads: set[str] = set()
    spawned: set[str] = set()
    prefix = root.rstrip("/") + "/"
    for line in lines:
        if line.startswith("spawn "):
            spawned.add(line[len("spawn "):])
            continue
        path = os.path.normpath(line)
        if not path.startswith(prefix):
            continue
        rel = path[len(prefix):]
        if rel in tracked:
            reads.add(rel)
            continue
        link = next((g for g in gitlinks if rel.startswith(g + "/")), None)
        if link is not None:
            reads.add(link)
    return reads, spawned


def audit_arm(tree: Checkout, rel: str, arm: str) -> tuple[int, set[str], set[str], str]:
    """The arm run in `tree` under the audit: its status, what it read of the tree, the programs it
    started, and what it printed."""
    with tempfile.TemporaryDirectory(prefix="wz-arm-reads-") as held:
        out = Path(held, "reads")
        result = subprocess.run([sys.executable, "-B", "-c", AUDIT, rel, arm], cwd=tree.root, capture_output=True,
                                text=True, stdin=subprocess.DEVNULL, check=False,
                                env={**os.environ, "WZ_ARM_READS_OUT": str(out)})
        lines = out.read_text(encoding="utf-8").splitlines() if out.is_file() else []
    reads, spawned = tracked_reads(lines, str(tree.root), set(tree.oids) - tree.gitlinks, tree.gitlinks)
    return result.returncode, reads, spawned, result.stdout + result.stderr


def undeclared(reads: set[str], closure: set[str], globs: tuple[str, ...]) -> list[str]:
    """The paths an arm read that neither its globs nor its import closure name."""
    return sorted(p for p in reads if p not in closure and not matches(p, globs))


def missed_reads(rel: str, arm: str, reads: set[str], closure: set[str], globs: tuple[str, ...],
                 through: dict[str, tuple[str, ...]] = READ_THROUGH) -> tuple[int, str]:
    """How many paths the arm read that its declaration leaves out, and the finding that names them
    ('' where there is none)."""
    missed = undeclared(reads, closure, globs + inherited_reads(closure, through))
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
    declared: dict[Arm, tuple[str, ...]] = {}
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
        for arm, globs in reads.items():
            if not carries_constant(source, arm):
                findings.append(f"{rel}: {ARM_READS_NAME} declares {arm}, an arm the module does not accept")
                continue
            for glob in globs:
                if not any(matches(path, (glob,)) for path in tree.oids):
                    findings.append(f"{rel} {arm}: {glob} names no tracked path, so it declares a read of nothing")
            declared[Arm(rel, arm, "")] = globs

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

    inherited = inherited_reads({"lib/a.py", "lib/b.py"}, {"lib/b.py": ("t.toml",), "lib/c.py": ("u.toml",)})
    expect("an arm reads through the modules of its closure alone", inherited == ("t.toml",), inherited)
    found = read_through_findings({"lib/a.py": ("t/*.toml",), "lib/gone.py": ("t/b.toml", "t/none.toml")},
                                  {"lib/a.py"}, {"t/b.toml"})
    expect("a row of reads through no module, and one of no path, are each named", found == [
        "READ_THROUGH names lib/gone.py, which is no module of scripts/lib",
        "READ_THROUGH gives lib/gone.py t/none.toml, which names no tracked path"], found)
    expect("the tools that hold themselves read their budgets through what holds them",
           inherited_reads({"scripts/lib/tool_memory.py"}, READ_THROUGH) == ("scripts/lib/tool_budgets.toml",))

    # The audit's reading of its lines.
    root = "/w/tree"
    reads, spawned = tracked_reads(
        ["/w/tree/deploy/a.toml", "/w/tree/./configs/p.conf", "/usr/lib/python3/json/__init__.py",
         "/w/tree/scripts/lib/__pycache__/x.pyc", "/w/tree/vendor/sub/include/a.h", "/w/treeish/deploy/a.toml",
         "spawn cargo"],
        root, {"deploy/a.toml", "configs/p.conf"}, {"vendor/sub"})
    expect("an audit reads the tracked paths below the root, a submodule's file as its gitlink, and the "
           "programs started", (reads, spawned) == ({"deploy/a.toml", "configs/p.conf", "vendor/sub"}, {"cargo"}),
           (reads, spawned))
    expect("a read neither the globs nor the closure name is undeclared, and only that",
           undeclared({"deploy/a.toml", "scripts/lib/helper.py", "configs/p.conf"}, {"scripts/lib/helper.py"},
                      ("deploy/*.toml",)) == ["configs/p.conf"])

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

    # The gates of tools/wz-verify. Red if a range is asked none for a file one of them reads, or a red main has refuses it.
    expect("a range that moves a page alone asks no gate of tools/wz-verify", ports_of(["docs/a.md"]) == [] and ports_of([]) == [])
    ports = ports_of(["docs/a.md", "crates/a/src/lib.rs"])
    expect("any other asks them all, and says for what", [(arm.module, arm.arm, arm.why) for arm in ports]
           == [(WZ_VERIFY, gate, "crates/a/src/lib.rs moved") for gate in PORTS], ports)
    printed = json.dumps({"gates": [{"gate": arm.arm, "why": "", "code": n, "secs": 0.5, "said": f"a.rs:3 is wrong {arm.arm}\n"}
                                    for n, arm in enumerate(ports)], "left": []})
    said = ports_said(ports, printed)
    expect("each is told its own answer", [said[arm][0] for arm in ports] == list(range(len(ports))), said)
    expect("and one main says too refuses nothing", refusals(said, Path("/w/ours"), said, Path("/w/mains")) == {}
           and list(refusals(said, Path("/w/ours"), {}, Path("/w/mains"))) == ports[1:])
    for left in ("", "{}", json.dumps({"gates": []})):
        try:
            ports_said(ports, left)
            expect("an answer that names not every gate is none", False, left)
        except Unasked:
            pass

    # The name a pass is kept under. Red while a change of what the arm reads finds the old pass.
    files = {"scripts/lib/judge.py": 'import helper\nARM_READS = {"--selftest": ("t/*",), "--check": ("t/*",)}\n',
             "scripts/lib/helper.py": "", "scripts/lib/alone.py": 'p.add_argument("--selftest")\n',
             "scripts/lib/changed_gate_selftests.py": "", "t/a": "", "u/other": ""}

    def name(arm: str = SELFTEST, module: str = "judge", day: str = "d", moved: tuple[str, ...] = (), **ids: str) -> str | None:
        listing = [f"100644 {ids.get(Path(rel).stem, '1')} 0\t{rel}" for rel in files]
        return Checkout(ours, listing, list(moved), files.get).pass_key(Arm(f"scripts/lib/{module}.py", arm, ""), day)

    first = name()
    expect("a pass is found over the same content, whatever else moved", first is not None and first == name(other="2"))
    expect("and not once a path it reads, a module it imports or the day is another",
           len({first, name(a="2"), name(helper="2"), name(day="e")}) == 4)
    expect("no pass is kept of a check, of a selftest that declares nothing, or of files the index has not",
           [name("--check"), name(module="alone"), name(moved=("t/a",))] == [None] * 3 and name(moved=("u/other",)) == first)

    # The two changes of 2026-12-12, on this tree's own declarations. Red while the module that
    # judged each declares nothing of what it reads.
    modules = lib_modules_on_disk()
    on_disk = {rel: read_tracked(rel) for rel in [*modules, "scripts/wz-verify.sh", "scripts/run-ci.sh"]}
    for name, changed, arm in INCIDENTS:
        got = [(a.module, a.arm) for a in selection(list(changed), on_disk.get, modules)]
        expect(f"{name} selects {arm[0]} {arm[1]}", arm in got, got)
    got = [(a.module, a.arm) for a in selection(["scripts/wz-verify.sh", "scripts/run-ci.sh"], on_disk.get, modules)
           if a.module.endswith(".sh")]
    expect("the script the landing's gates are run by is selected where it changes, and the lanes' is not",
           got == [("scripts/wz-verify.sh", SELFTEST)], got)
    got = selection(["LICENSE"], on_disk.get, modules)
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
