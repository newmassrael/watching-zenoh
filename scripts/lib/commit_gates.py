#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the delta gates of a landing, asked of each commit being made.

The pre-push hook and `land_preflight.py` refuse what a landing adds by gates that compare two commits
(`--range`, `--new-legs`). A lane met them only after the commit, and one landing collected the
refusals of many lanes. This runs the same gates of the commit being made: the index as a commit on its
parents, made in an object directory of this call's own, so no ref and no loose object of the clone
holds that commit (its tree is the caller's, written by the hook, which the gates of tools/wz-verify read:
their git takes no object directory from a caller), and each gate run by its own command line, unchanged.

What refuses is what the commit adds:

  * a gate's finding is the commit's only where every parent's comparison finds it, so a merge is not
    charged with what a side brought;
  * a count a branch raises under a row an earlier commit of it brought is the landing's to pass, so a
    gate that reads such rows (`since_main`) is asked again of where the branch left main before it
    refuses;
  * a gate that also judges the whole of the later tree (`whole`) is asked a second time, of the parent
    against itself, and what it says there is no finding of the commit. That second run is made only
    where the first refused.

A gate whose script this checkout does not hold is not asked. One that says no binary of the gates of
tools/wz-verify is kept for it builds nothing (`WZ_TOOL_BUILD=none`) and is named as not asked. Any
other run that did not judge refuses.

  python3 scripts/lib/commit_gates.py --judge TREE PARENT... a tree against the parents named
  python3 scripts/lib/commit_gates.py --selftest

Exit codes: 0 nothing is added that a gate refuses; 1 something is; 2 usage or git failed.
"""

from __future__ import annotations

import concurrent.futures
import contextlib
import io
import os
import re
import runpy
import shutil
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from git_tree import (  # noqa: E402
    FIXTURE_COMMIT_ENV,
    Fixture,
    GitError,
    clean_env,
    git,
    objects_beside,
    repo_env,
    scope_env,
    temporaries_passing,
)

EXIT_OK, EXIT_FAIL, EXIT_USAGE = 0, 1, 2
#: The seconds after which a gate is given up, which is then no pass.
ENDS_SECS = 300
#: What a gate says where it was told to build nothing and no binary is kept.
NONE_MADE = "WZ_TOOL_BUILD=none"
#: The identity of the commit made only to be read.
READ_COMMIT_ENV = {f"GIT_{who}_{what}": value for who in ("AUTHOR", "COMMITTER")
                   for what, value in (("NAME", "commit-gates"), ("EMAIL", "commit-gates@invalid"),
                                       ("DATE", "@0 +0000"))}


@dataclass(frozen=True)
class Gate:
    """A gate asked of the commit: its name, its script, and its arguments, in which `{base}` is a parent
    and `{head}` the commit. `reads` are the prefixes of the paths it judges by, none for every path: a
    commit that moves none of them is not asked. `whole` says it also judges the whole of `{head}`.
    `since_main` says the gate reads what a branch brought to justify itself, which its parent holds
    already: a refusal is asked again of where the branch left main, as the landing will ask it."""

    name: str
    script: str
    args: tuple[str, ...]
    reads: tuple[str, ...] = ()
    whole: bool = False
    since_main: bool = False


#: The gates of the landing that compare two commits and build nothing. Each is the command the pre-push
#: hook or `land_preflight.TIP_GATES` runs, which the selftest holds.
GATES = (
    Gate("rows", "scripts/lib/row_table.py", ("--new-legs", "{base}..{head}"),
         reads=("scripts/lib/nondefault_test_legs.toml",)),
    Gate("legs", "scripts/lib/leg_filter_gate.py", ("--range", "{base}..{head}")),
    Gate("basis (1m)", "scripts/lib/neutral_basis_gate.py", ("--range", "{base}..{head}"), whole=True),
    Gate("held counts (1o)", "scripts/lib/held_counts.py", ("--range", "{base}..{head}"), since_main=True),
)


def moved_paths(root: Path, tree: str, parents: list[str]) -> set[str]:
    """The paths whose content in `tree` is that of no parent."""
    sets = [set(git(root, "diff", "--name-only", "--no-renames", "-z", parent, tree).decode().split("\0")) - {""}
            for parent in parents]
    return set.intersection(*sets)


def left_main(root: Path, parent: str) -> str | None:
    """Where the history of `parent` left origin/main, or None where that says nothing new."""
    try:
        at = git(root, "merge-base", parent, "refs/remotes/origin/main").decode().strip()
    except GitError:
        return None
    return at if at != parent else None


def finding_lines(output: str, ids: list[str]) -> list[tuple[str, str]]:
    """The findings a gate printed, each as (key, line): the key without the ids of the commits it was run
    on and without line numbers, which differ between parents for one finding."""
    out = []
    for line in output.splitlines():
        if not re.match(r"^[A-Za-z_-]+: FAIL ", line):
            continue
        key = line
        for commit in ids:
            for length in (len(commit), 12, 10):
                key = key.replace(commit[:length], "X")
        out.append((re.sub(r":\d+", ":N", key), line))
    return out


def run_gate(root: Path, objects: Path, gate: Gate, base: str, head: str) -> tuple[int, str]:
    """The exit code and the output of one gate over `base..head`, which reads the commits of `objects`."""
    argv = [sys.executable, "-I", "-B", str(Path(__file__).resolve()), "--run", str(root), str(objects),
            str(root / gate.script), *(word.format(base=base, head=head) for word in gate.args)]
    env = {**clean_env(), "WZ_TOOL_BUILD": "none"}
    try:
        done = subprocess.run(argv, cwd=root, env=env, capture_output=True, text=True, errors="replace",
                              timeout=ENDS_SECS, check=False)
    except subprocess.TimeoutExpired:
        return 2, f"{gate.name}: did not end in {ENDS_SECS} s"
    return done.returncode, done.stdout + done.stderr


@dataclass
class Answer:
    """What a gate said of the commit: the findings it added, why it was not asked, why it did not judge."""

    gate: Gate
    findings: list[str]
    unasked: str = ""
    unjudged: str = ""
    took: float = 0.0


def ask(root: Path, objects: Path, gate: Gate, parents: list[str], head: str) -> Answer:
    began = time.monotonic()
    answer = Answer(gate, [])
    kept: list[tuple[str, str]] | None = None
    for parent in parents:
        code, said = run_gate(root, objects, gate, parent, head)
        if code == 0:
            kept = []
            break
        if NONE_MADE in said:
            answer.unasked = "no binary of tools/wz-verify is kept for this checkout"
            break
        found = finding_lines(said, [parent, head])
        if code != 1 or not found:
            answer.unjudged = "\n".join(said.strip().splitlines()[-8:]) or f"ended in {code} and said nothing"
            break
        if gate.since_main and (left := left_main(root, parent)) is not None:
            if run_gate(root, objects, gate, left, head)[0] == 0:
                kept = []
                break
        if gate.whole:
            _, stood = run_gate(root, objects, gate, parent, parent)
            had = {key for key, _ in finding_lines(stood, [parent, head])}
            found = [(key, line) for key, line in found if key not in had]
        keys = {key for key, _ in found}
        kept = found if kept is None else [(key, line) for key, line in kept if key in keys]
        if not kept:
            break
    if not (answer.unasked or answer.unjudged):
        answer.findings = [line for _, line in kept or []]
    answer.took = time.monotonic() - began
    return answer


def judge(root: Path, tree: str, parents: list[str], gates: tuple[Gate, ...] = GATES,
          out=None, err=None) -> int:
    """0 where the tree object `tree` adds to `parents` nothing a gate refuses, 1 where it does."""
    out, err = out or sys.stdout, err or sys.stderr
    if not parents:
        return EXIT_OK
    with tempfile.TemporaryDirectory(prefix="wz-commit-gates-") as objects, objects_beside(root, Path(objects)):
        commit = git(root, "commit-tree", tree, *(word for p in parents for word in ("-p", p)), "-m",
                     "the commit being made", env={**repo_env(root), **READ_COMMIT_ENV}).decode().strip()
        moved = moved_paths(root, commit, parents)
        asked = [g for g in gates if (root / g.script).is_file()
                 and any(not g.reads or path.startswith(g.reads) for path in moved)]
        with concurrent.futures.ThreadPoolExecutor(max(1, len(asked))) as pool:
            answers = list(pool.map(lambda g: ask(root, Path(objects), g, parents, commit), asked))
    refused = False
    for answer in answers:
        name = f"commit-gates: {answer.gate.name}"
        if answer.unasked:
            print(f"{name}: not asked, {answer.unasked}; the landing asks it ({answer.took:.1f} s)", file=err)
        elif answer.unjudged:
            refused = True
            print(f"{name}: NOT JUDGED ({answer.took:.1f} s):\n{answer.unjudged}", file=err)
        elif answer.findings:
            refused = True
            print(f"{name}: FAIL -- what no parent of this commit has ({answer.took:.1f} s):", file=err)
            for line in answer.findings:
                print(f"  - {line}", file=err)
        else:
            print(f"{name}: OK ({answer.took:.1f} s)", file=out)
    return EXIT_FAIL if refused else EXIT_OK


def run_inside(root: Path, objects: Path, script: str, argv: list[str]) -> None:
    """`script` run as a program in the object scope `objects`, which the git it calls reads."""
    with objects_beside(root, objects):
        os.environ.update(scope_env(root))
        sys.argv = [script, *argv]
        sys.path[0] = str(Path(script).parent)
        runpy.run_path(script, run_name="__main__")


# -- selftest -----------------------------------------------------------------------------------------------

#: A gate of the shape the real ones have: it refuses each line of `list.txt` of the later commit that starts
#: with "bad", whether the change added it or not.
WHOLE_GATE = """import subprocess, sys
base, head = sys.argv[2].split("..")
text = subprocess.run(["git", "show", head + ":list.txt"], capture_output=True, text=True).stdout
bad = [line for line in text.splitlines() if line.startswith("bad")]
for line in bad:
    print("fake: FAIL " + line)
sys.exit(1 if bad else 0)
"""


def selftest() -> int:
    import land_preflight
    import row_table

    told: list[bool] = []

    def expect(what: str, ok: bool, got: object = "") -> None:
        told.append(ok)
        if not ok:
            print(f"commit-gates selftest: FAIL {what}: {got!r}")

    hook = (Path(__file__).resolve().parents[2] / ".githooks" / "pre-push").read_text(encoding="utf-8")
    tips = {gate.script: gate.command for gate in land_preflight.TIP_GATES}
    for gate in GATES:
        # Red when the landing runs a gate by other words than these.
        run_by_tip = tips.get(gate.script, ())[3:] == (gate.script, *gate.args)
        run_by_hook = f"{gate.script} {gate.args[0]} " in hook
        expect(f"{gate.name} is asked as the landing asks it", run_by_tip or run_by_hook, gate.args)

    commit_hook = (Path(__file__).resolve().parents[2] / ".githooks" / "pre-commit").read_text(encoding="utf-8")
    # Red when the commit hook stops asking.
    expect("the commit hook asks this", 'scripts/lib/commit_gates.py --judge "$change_tree"' in commit_hook)

    rows_gate = tuple(g for g in GATES if g.name == "rows")
    whole = (Gate("whole", "fake_gate.py", ("--range", "{base}..{head}"), whole=True),)
    legs = row_table.LEGS_TABLE
    base_legs = row_table.legs_text(["base|hook||"])
    named = f"gate:room:{row_table.cksum(b'room'):08x}"
    with_leg = row_table.legs_text(["base|hook||", "gate|hook|room|room|"])
    misnamed = with_leg.replace("gate:room:1", "gate:room:oddly")
    well_named = with_leg.replace("gate:room:1", named)
    with Fixture() as fx:
        root = fx.root
        shutil.copytree(Path(__file__).resolve().parent, root / "scripts" / "lib",
                        ignore=shutil.ignore_patterns("__pycache__", legs.rsplit("/", 1)[-1]))
        (root / "fake_gate.py").write_text(WHOLE_GATE, encoding="utf-8")
        start = fx.commit({legs: base_legs, "list.txt": "ok\n"})

        def judged(files: dict[str, str], parents: list[str], gates: tuple[Gate, ...]) -> tuple[int, str]:
            for path, text in files.items():
                (root / path).write_text(text, encoding="utf-8")
                git(root, "add", "--", path)
            said = io.StringIO()
            tree = git(root, "write-tree").decode().strip()
            code = judge(root, tree, parents, gates, out=said, err=said)
            return code, said.getvalue()

        def loose() -> str:
            return git(root, "count-objects").decode().split()[0]

        code, said = judged({legs: misnamed}, [start], rows_gate)
        expect("RED: a leg its rows do not name refuses the commit", code == 1 and "gate:room:oddly" in said,
               (code, said))
        held = loose()
        code, said = judged({legs: misnamed}, [start], rows_gate)
        expect("and the commit made to be read is no object of the repository", loose() == held, (held, loose()))
        code, said = judged({legs: well_named}, [start], rows_gate)
        expect("CONTROL: the leg its rows name passes", code == 0 and "rows: OK" in said, (code, said))
        odd = fx.commit({legs: misnamed})
        code, said = judged({legs: misnamed.replace("# legs", "# legs, edited")}, [odd], rows_gate)
        expect("a leg the parent has is the parent's", code == 0, (code, said))
        code, said = judged({legs: misnamed}, [start, odd], rows_gate)
        expect("a merge is not charged with what a side brought", code == 0, (code, said))
        code, said = judged({"list.txt": "ok\n"}, [odd], rows_gate)
        expect("a commit that moves nothing a gate reads is not asked", code == 0 and said == "", (code, said))

        code, said = judged({"list.txt": "ok\nbad one\n"}, [odd], whole)
        expect("RED: a line a whole-tree gate refuses is the commit's where it adds it",
               code == 1 and "bad one" in said, (code, said))
        had = fx.commit({"list.txt": "ok\nbad one\n"})
        code, said = judged({"list.txt": "ok\nbad one\nmore\n"}, [had], whole)
        expect("one the parent has is not", code == 0, (code, said))
        code, said = judged({"list.txt": "bad one\nbad two\n"}, [had], whole)
        expect("and a second beside it is", code == 1 and "bad two" in said and "bad one" not in said,
               (code, said))
        # A branch's own justification: refused against the parent, and passed against main.
        since = (Gate("since", "fake_gate.py", ("--range", "{base}..{head}"), since_main=True),)
        (root / "fake_gate.py").write_text(
            "import subprocess, sys\n"
            "base, head = sys.argv[2].split('..')\n"
            "text = subprocess.run(['git', 'show', base + ':list.txt'], capture_output=True, text=True).stdout\n"
            "sys.exit(0) if 'bad' not in text else (print('fake: FAIL no row'), sys.exit(1))\n",
            encoding="utf-8")
        git(root, "update-ref", "refs/remotes/origin/main", start)
        code, said = judged({"list.txt": "ok\nraised\n"}, [had], since)
        expect("a refusal the branch's own range passes is no refusal", code == 0, (code, said))
        git(root, "update-ref", "refs/remotes/origin/main", had)
        code, said = judged({"list.txt": "ok\nraised\n"}, [had], since)
        expect("RED: one it does not pass either refuses", code == 1 and "no row" in said, (code, said))
        (root / "fake_gate.py").write_text("import sys\nsys.exit(2)\n", encoding="utf-8")
        code, said = judged({"list.txt": "x\n"}, [had], whole)
        expect("RED: a gate that did not judge is no pass", code == 1 and "NOT JUDGED" in said, (code, said))
        (root / "fake_gate.py").write_text(f"import sys\nprint('{NONE_MADE}')\nsys.exit(2)\n",
                                           encoding="utf-8")
        code, said = judged({"list.txt": "y\n"}, [had], whole)
        expect("one with no binary kept is named and passes", code == 0 and "not asked" in said, (code, said))

    print(f"commit-gates selftest: {sum(told)}/{len(told)} arm(s) pass")
    return EXIT_OK if all(told) else EXIT_FAIL


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        with temporaries_passing("wz-commit-gates-"):
            return selftest()
    if argv[:1] == ["--run"] and len(argv) >= 4:
        run_inside(Path(argv[1]), Path(argv[2]), argv[3], argv[4:])
        return EXIT_OK
    if argv[:1] == ["--judge"] and len(argv) >= 3:
        try:
            root = Path(git(Path.cwd(), "rev-parse", "--show-toplevel").decode().strip())
            return judge(root, argv[1], argv[2:])
        except (GitError, OSError) as err:
            print(f"commit-gates: NOT JUDGED -- {err}", file=sys.stderr)
            return EXIT_USAGE
    print("usage: commit_gates.py --judge TREE PARENT... | --selftest", file=sys.stderr)
    return EXIT_USAGE


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
