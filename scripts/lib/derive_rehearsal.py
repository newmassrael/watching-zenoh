#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- whether the landing's derives take an item, asked before it is
submitted.

    derive_rehearsal.py --range BASE..HEAD   in a checkout of HEAD
    derive_rehearsal.py --selftest

The landing queue runs the actions of bx.toml's `[land] derive` on the candidate, and one that refuses the
tree ends the turn of every item judged beside it. Most of them build nothing: they read files and write
files, so what they say of a candidate is known the moment the candidate is. On 2026-12-25 a batch ended
after twenty minutes in one that takes seconds: a new module of the integration tests was no shape
crossimpl_corpus.py follows.

## What it runs

Each action of `[land] derive` that the range moves an input of, and whose `when`, where it has one, names a
file that is there: as bx calls it (bx RFC 0024, 4.5d). It is the action's own command, in a copy of the
tree that holds the action's declared inputs and nothing else, as bx runs it. So a rehearsal needs no mode
of the program it runs, a file the declaration misses is missing here too, and what is written goes with
the copy. The programs run side by side.

An action is rehearsed unless `LEFT` names it with the reason, so one that joins the landing is asked with
no word here. A name there that the landing does not derive is a finding.

Exit 0 when each takes it, 1 when one refuses it, with its words; 2 when the range cannot be read.
"""

from __future__ import annotations

import concurrent.futures
import os
import pathlib
import subprocess
import sys
import tempfile
import time
from typing import Callable, Iterable, NamedTuple

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from derive_outputs_gate import covers  # noqa: E402 -- after the path insert
from derived_merge import _input_files, read_decl_toml  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
BX_TOML = "bx.toml"
#: The derives not rehearsed, each with why.
LEFT = {
    "regen-codegen": "it builds the generator; land_preflight.py asks whether a kept run took the item",
    "formal-transport-models": "it builds the generator; land_preflight.py asks whether a kept run took the item",
    "abi-file": "gate `abi` says what its records add",
    "file-round": "land.sh runs file-round.sh --check over the round it writes",
    "feature-models": "gate `model` asks it",
}
#: The variable bx names the action by to its run: a filing that no hand may run asks for it.
BX_ACTION = "BX_ACTION"
#: How many of the last lines of a refusal are shown.
SAID_LINES = 12


class Action(NamedTuple):
    name: str
    run: str
    inputs: tuple[str, ...]
    when: tuple[str, ...]


class Ran(NamedTuple):
    status: int
    said: str
    secs: float


def rehearsed(bx_text: str) -> tuple[list[Action], list[str]]:
    """The derives of the landing that are rehearsed, and the names of `LEFT` it does not derive."""
    decl = read_decl_toml(bx_text)
    names = (decl.get("land") or {}).get("derive") or []
    actions = decl.get("actions") or {}
    return ([Action(name, a["run"], tuple(a.get("inputs") or ()), tuple(a.get("when") or ()))
             for name in names if name not in LEFT and (a := actions.get(name))],
            sorted(set(LEFT) - set(names)))


def called(actions: Iterable[Action], moved: Iterable[str], there: Callable[[str], bool]) -> list[tuple[Action, str]]:
    """Each action the landing would call for a candidate that moves the paths `moved`, with the first of its
    inputs among them; `there` says whether a file of the candidate is one a pattern covers."""
    moved = list(moved)
    out = []
    for action in actions:
        path = next((p for p in moved if any(covers(pattern, p) for pattern in action.inputs)), None)
        if path is not None and (not action.when or any(there(pattern) for pattern in action.when)):
            out.append((action, path))
    return out


def rehearse(root: pathlib.Path, action: Action) -> tuple[int, str]:
    """The action's command run in a copy of the inputs it declares, which is gone with what it wrote."""
    with tempfile.TemporaryDirectory(prefix="wz-rehearsal-") as held:
        tree = pathlib.Path(held, "tree")
        for rel in {rel for pattern in action.inputs for rel in _input_files(root, pattern)}:
            (tree / rel).parent.mkdir(parents=True, exist_ok=True)
            (tree / rel).write_bytes((root / rel).read_bytes())
            (tree / rel).chmod((root / rel).stat().st_mode & 0o777)
        tree.mkdir(exist_ok=True)
        # No variable of a hook's git: the copy is no checkout, and would be read as the one they name.
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")} | {BX_ACTION: action.name}
        done = subprocess.run(["bash", "-c", action.run], cwd=tree, env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", check=False)
        return done.returncode, done.stdout.replace(f"{tree}/", "")


def told(ran: list[tuple[Action, str, Ran]], stray: list[str]) -> tuple[int, list[str]]:
    """The exit status and the lines for the actions run and the names of `LEFT` no derive has."""
    out = []
    for action, path, (status, said, secs) in ran:
        verdict = "ok" if status == 0 else f"FAIL rc={status}"
        out.append(f"  {verdict:10s} {action.name} ({secs:.1f} s; it reads {path})")
        if status != 0:
            out.append(f"FAIL [actions.{action.name}] refuses the item, and the landing would return it:")
            out += [f"    {line}" for line in said.strip().split("\n")[-SAID_LINES:]]
    out += [f"FAIL LEFT names {name}, which is no derive of the landing: take it out" for name in stray]
    failed = sum(status != 0 for _, _, (status, _, _) in ran)
    out.append(f"derive-rehearsal: {len(ran)} derive(s) of the landing asked, {failed} refuse the item")
    return int(bool(failed or stray)), out


def judge(root: pathlib.Path, diff_range: str) -> int:
    def timed(asked: tuple[Action, str]) -> Ran:
        began = time.monotonic()
        status, said = rehearse(root, asked[0])
        return Ran(status, said, time.monotonic() - began)

    listed = subprocess.run(["git", "-C", str(root), "diff", "--name-only", "--no-renames", "-z", diff_range],
                            capture_output=True, text=True, check=False)
    if listed.returncode != 0:
        print(f"derive-rehearsal: {diff_range} cannot be read: {listed.stderr.strip()}", file=sys.stderr)
        return 2
    actions, stray = rehearsed((root / BX_TOML).read_text(encoding="utf-8"))
    asked = called(actions, [path for path in listed.stdout.split("\0") if path],
                   lambda pattern: next(iter(_input_files(root, pattern)), None) is not None)
    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, len(asked))) as pool:
        ran = list(pool.map(timed, asked))
    status, lines = told([(action, path, got) for (action, path), got in zip(asked, ran)], stray)
    print("\n".join(lines), file=sys.stderr if status else sys.stdout)
    return status


def selftest() -> int:
    cases = 0

    def expect(what: str, holds: bool, got: object = "") -> None:
        nonlocal cases
        cases += 1
        if not holds:
            raise AssertionError(f"derive-rehearsal selftest: {what}: {got!r}")

    left = next(iter(LEFT))
    text = ('[actions.one]\nrun = "r1"\ninputs = ["a/*.txt", "s.py"]\n\n[actions.two]\nrun = "r2"\ninputs = ["p/*.toml"]\n'
            'when = ["p/*.toml"]\n\n[actions.other]\nrun = "r3"\ninputs = ["a/**"]\n\n'
            f'[actions.{left}]\nrun = "r4"\ninputs = ["a/**"]\n\n[land]\nderive = ["one", "two", "{left}"]\n')
    actions, stray = rehearsed(text)
    # Red if a derive that joins the landing is not asked, or an action that is no derive is.
    expect("each derive but those left out is rehearsed", [a.name for a in actions] == ["one", "two"], actions)
    expect("a name left out that is no derive is named", stray == sorted(set(LEFT) - {left}), stray)
    one, two = actions
    everything = lambda pattern: True  # noqa: E731 -- a stub of one word
    expect("an action is called by an input the item moves",
           called(actions, ["z", "a/b.txt"], everything) == [(one, "a/b.txt")])
    expect("and by none of its own", called(actions, ["a/deep/b.txt", "b"], everything) == [])
    # Red if an action that waits on a pending file is run for a change of its script alone.
    expect("one with a `when` is called only where the file is there",
           called(actions, ["p/x.toml"], everything) == [(two, "p/x.toml")]
           and called(actions, ["p/x.toml"], lambda pattern: False) == [])
    status, lines = told([(one, "s.py", Ran(0, "", 0.1)), (two, "p/x.toml", Ran(3, "read\nit is no shape\n", 0.2))], [])
    expect("a refusal is told in the action's words", status == 1 and "    it is no shape" in lines
           and lines[0].split()[:2] == ["ok", "one"] and lines[-1].endswith("2 derive(s) of the landing asked, 1 refuse the item"),
           lines)
    expect("each taken is a pass", told([(one, "s.py", Ran(0, "", 0.1))], [])[0] == 0)
    expect("a stray name fails", told([], ["gone"])[0] == 1)

    with tempfile.TemporaryDirectory(prefix="wz-rehearsal-selftest-") as held:
        root = pathlib.Path(held)
        (root / "a").mkdir()
        (root / "a/b.txt").write_text("b", encoding="utf-8")
        (root / "hidden").write_text("h", encoding="utf-8")
        # Red if the run is made in the tree itself, or reads there what its action does not declare.
        got = rehearse(root, one._replace(run='test ! -e hidden && cat a/b.txt && echo "$BX_ACTION" && echo x > a/b.txt'))
        expect("the command runs as the action, in a copy of its inputs", got == (0, "bone\n"), got)
        expect("and what it writes is gone", (root / "a/b.txt").read_text(encoding="utf-8") == "b")
        got = rehearse(root, one._replace(run="cat hidden"))
        expect("a file its inputs miss is missing", got[0] != 0, got)
    print(f"derive-rehearsal selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) == 2 and argv[0] == "--range" and ".." in argv[1]:
        return judge(ROOT, argv[1])
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
