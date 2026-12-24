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
(`sys.addaudithook`, the `open` event): a tracked file it reads that neither its globs nor
its import closure name is a finding, so a declaration that misses an input is refused
where it is checked, not found by the next commit that changes that input. A program the
arm starts (cargo, another python) is not seen into; it is named, and what it reads is the
globs' to name. `--range` runs each declared arm it selects under the same audit and refuses it by
the same rule, so a module that comes to read a file its table leaves out is refused before it
lands and not by Layer C0 after. It prints how many of the modules with a `--selftest` declare what it
reads: the population the input rule does not reach yet.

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
until it declares.
"""

from __future__ import annotations

import argparse
import ast
import concurrent.futures
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Callable, NamedTuple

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
READ_THROUGH = {"scripts/lib/tool_memory.py": ("scripts/lib/tool_budgets.toml",)}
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


def git_lines(*args: str) -> list[str]:
    result = subprocess.run(["git", *args], cwd=REPO_ROOT, capture_output=True, text=True, check=False)
    if result.returncode != 0:
        raise SystemExit(f"changed-gate-selftests: git {' '.join(args)} failed "
                         f"(rc={result.returncode}): {result.stderr.strip()}")
    return [line for line in result.stdout.split("\n") if line]


def changed_paths(diff_range: str) -> list[str]:
    return git_lines("diff", "--name-only", diff_range)


def lib_modules() -> list[str]:
    return sorted(rel for rel in git_lines("ls-files", "--", f"{LIB_PREFIX}*.py") if is_lib_module(rel))


def read_tracked(rel: str) -> str | None:
    path = REPO_ROOT / rel
    if not path.is_file():
        return None
    return path.read_text(encoding="utf-8")


def committed(rev: str, paths: list[str]) -> dict[str, str]:
    """The text of each of `paths` the commit `rev` holds."""
    asked = "".join(f"{rev}:{rel}\n" for rel in paths)
    done = subprocess.run(["git", "cat-file", "--batch"], cwd=REPO_ROOT, input=asked.encode(), capture_output=True, check=False)
    if done.returncode != 0:
        raise SystemExit(f"changed-gate-selftests: git cat-file failed (rc={done.returncode}): "
                         f"{done.stderr.decode('utf-8', 'replace').strip()}")
    return batch_texts(paths, done.stdout)


def batch_texts(paths: list[str], said: bytes) -> dict[str, str]:
    """`git cat-file --batch`'s answer for `paths`, in their order: a line `<id> blob <size>` and the content,
    or a line that ends in `missing`."""
    out: dict[str, str] = {}
    at = 0
    for rel in paths:
        end = said.index(b"\n", at)
        head = said[at:end].split()
        at = end + 1
        if head[-1] == b"missing":
            continue
        size = int(head[-1])
        if head[-2] == b"blob":
            out[rel] = said[at:at + size].decode("utf-8", "replace")
        at += size + 1
    return out


def selected(diff_range: str) -> int:
    """Print the arms `run` would run of `diff_range`, a line each and none where there is none, by what its
    last commit holds and not by the checkout; run nothing."""
    changed = changed_paths(diff_range)
    rev = diff_range.rpartition("..")[2] or "HEAD"
    modules = sorted(rel for rel in git_lines("ls-tree", "--name-only", rev, "--", LIB_PREFIX) if is_lib_module(rel))
    texts = committed(rev, sorted({*modules, *(rel for rel in changed if rel.startswith(SHELL_PREFIX))}))
    try:
        arms = selection(changed, texts.get, modules)
    except ValueError as err:
        print(f"changed-gate-selftests: FAIL -- a declaration cannot be read: {err}", file=sys.stderr)
        return 1
    for arm in arms:
        print(f"{arm.module} {arm.arm}")
    return 0


def run_arms(arms: list[Arm], run: Callable[[Arm], tuple[int, str, float]]) -> list[tuple[Arm, int, str, float]]:
    """Each arm run by `run` (its status, its output and its seconds), side by side, in order."""
    width = max(1, min(len(arms), os.cpu_count() or 1))
    with concurrent.futures.ThreadPoolExecutor(max_workers=width) as pool:
        return [(arm, *done) for arm, done in zip(arms, pool.map(run, arms))]


def arm_command(arm: Arm) -> list[str]:
    runner = ["bash"] if arm.module.endswith(".sh") else [sys.executable, "-B"]
    return [*runner, arm.module, arm.arm]


def run_one(arm: Arm) -> tuple[int, str, float]:
    began = time.monotonic()
    result = subprocess.run(arm_command(arm), cwd=REPO_ROOT, capture_output=True, text=True,
                            stdin=subprocess.DEVNULL, check=False)
    return result.returncode, result.stdout + result.stderr, time.monotonic() - began


def run(diff_range: str) -> int:
    modules = lib_modules()
    try:
        arms = selection(changed_paths(diff_range), read_tracked, modules)
    except ValueError as err:
        print(f"changed-gate-selftests: FAIL -- a declaration cannot be read: {err}", file=sys.stderr)
        return 1
    if not arms:
        print(f"changed-gate-selftests: no gate module or shell script with a {SELFTEST} changed in {diff_range}, "
              "and no declared arm reads what it changes")
        return 0
    failed = []
    tracked, gitlinks = tracked_paths()

    def one(arm: Arm) -> tuple[int, str, float]:
        globs = (declared_reads(read_tracked(arm.module) or "").get(arm.arm) if is_lib_module(arm.module)
                 else None)
        if globs is None:
            return run_one(arm)
        began = time.monotonic()
        status, reads, _, tail = audit_arm(arm.module, arm.arm, tracked, gitlinks)
        missed = missed_reads(arm.module, arm.arm, reads, import_closure(arm.module, read_tracked, set(modules)), globs)
        return (*audited_verdict(status, tail, missed), time.monotonic() - began)

    for arm, status, output, secs in run_arms(arms, one):
        verdict = "ok" if status == 0 else f"FAIL rc={status}"
        print(f"  {verdict:10s} {arm.module} {arm.arm} ({secs:.1f} s; {arm.why})")
        if status != 0:
            failed.append((arm, output))
    print(f"changed-gate-selftests: {len(arms)} arm(s) selected, {len(failed)} failed")
    for arm, output in failed:
        tail = "\n".join(output.strip().split("\n")[-TAIL_LINES:])
        print(f"--- {arm.module} {arm.arm} ---\n{tail}", file=sys.stderr)
    return 1 if failed else 0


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


def audit_arm(rel: str, arm: str, tracked: set[str], gitlinks: set[str]) -> tuple[int, set[str], set[str], str]:
    """The arm run under the audit: its status, what it read of the tree, the programs it
    started, and the end of what it printed."""
    with tempfile.TemporaryDirectory(prefix="wz-arm-reads-") as held:
        out = Path(held, "reads")
        result = subprocess.run([sys.executable, "-B", "-c", AUDIT, rel, arm], cwd=REPO_ROOT, capture_output=True,
                                text=True, stdin=subprocess.DEVNULL, check=False,
                                env={**os.environ, "WZ_ARM_READS_OUT": str(out)})
        lines = out.read_text(encoding="utf-8").splitlines() if out.is_file() else []
    reads, spawned = tracked_reads(lines, str(REPO_ROOT), tracked, gitlinks)
    tail = "\n".join((result.stdout + result.stderr).strip().split("\n")[-TAIL_LINES:])
    return result.returncode, reads, spawned, tail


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


def audited_verdict(status: int, tail: str, missed: tuple[int, str]) -> tuple[int, str]:
    """The status and the words of an arm run under the audit: its own where it failed, else a
    failure where it read what it does not declare."""
    count, finding = missed
    return (1, finding) if status == 0 and count else (status, tail)


def tracked_paths() -> tuple[set[str], set[str]]:
    """The paths git tracks, and those of them that are a submodule."""
    return (set(git_lines("ls-files")),
            {line.split("\t", 1)[1] for line in git_lines("ls-files", "-s") if line.startswith("160000 ")})


def check() -> int:
    modules = lib_modules()
    siblings = set(modules)
    tracked, gitlinks = tracked_paths()
    findings = read_through_findings(READ_THROUGH, siblings, tracked | gitlinks)
    with_selftest = 0
    declared: list[tuple[str, str, tuple[str, ...]]] = []
    for rel in modules:
        source = read_tracked(rel)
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
                if not any(matches(path, (glob,)) for path in tracked | gitlinks):
                    findings.append(f"{rel} {arm}: {glob} names no tracked path, so it declares a read of nothing")
            declared.append((rel, arm, globs))
    for rel, arm, globs in declared:
        status, reads, spawned, tail = audit_arm(rel, arm, tracked, gitlinks)
        if status != 0:
            findings.append(f"{rel} {arm} ended rc={status} under the audit, so what it reads was not all "
                            "seen:\n      " + tail.replace("\n", "\n      "))
        missed, finding = missed_reads(rel, arm, reads, import_closure(rel, read_tracked, siblings), globs)
        if missed:
            findings.append(finding)
        started = f"; it started {', '.join(sorted(spawned))}, whose reads the globs name" if spawned else ""
        print(f"  {rel} {arm}: {len(reads)} tracked path(s) read, {missed} undeclared{started}")
    if findings:
        print("changed-gate-selftests: FAIL", file=sys.stderr)
        for finding in findings:
            print(f"  - {finding}", file=sys.stderr)
        return 1
    selftests_declared = len({rel for rel, arm, _ in declared if arm == SELFTEST})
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

    # What the commit holds of the asked paths: a file with a newline at its end and one without, a path it
    # lacks, and a directory. Red when one answer's end is read as the next one's start.
    said = b"a1 blob 4\nx\ny\n\nrev:gone missing\na2 tree 3\n\x00\n\xff\na3 blob 0\n\na4 blob 2\nzz\n"
    got = batch_texts(["a", "gone", "dir", "empty", "z"], said)
    expect("the texts of a commit are read each to its own path", got == {"a": "x\ny\n", "empty": "", "z": "zz"}, got)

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

    # The two changes of 2026-12-12, on this tree's own declarations. Red while the module that
    # judged each declares nothing of what it reads.
    on_disk = lib_modules_on_disk()
    for name, changed, arm in INCIDENTS:
        got = [(a.module, a.arm) for a in selection(list(changed), read_tracked, on_disk)]
        expect(f"{name} selects {arm[0]} {arm[1]}", arm in got, got)
    got = [(a.module, a.arm) for a in selection(["scripts/wz-verify.sh", "scripts/run-ci.sh"], read_tracked, on_disk)]
    expect("the script the landing's gates are run by is selected where it changes, and the lanes' is not",
           got == [("scripts/wz-verify.sh", SELFTEST)], got)
    got = selection(["docs/notes.md"], read_tracked, on_disk)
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
    parser.add_argument("--selected", action="store_true",
                        help="with --range: print the arms it would run, by the commits alone, and run none")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    if args.check:
        return check()
    if not args.diff_range:
        parser.error("--range A..B is required unless --selftest or --check")
    return selected(args.diff_range) if args.selected else run(args.diff_range)


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    raise SystemExit(main())
