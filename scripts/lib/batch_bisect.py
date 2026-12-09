#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4954 (no register item) -- split a red integration batch by the keys its members move, so that
the part that passes lands first (docs/design/verify-incremental.md, 7).

The citation is the round that first compiled the lanes' build shapes alone; their verdicts, kept by
key, are half of what this reads.

## The batch

An integration batch is a base B and the commits of its first-parent line from B to the head H, in
order: a merge brings its second parent (a member that is a branch), and a commit of the line is a
member of its own (applied as a cherry-pick, against its first parent). B is an ancestor of H.

## The plan

1. **The red units**: the lanes whose receipts at their digest at H stand failed, and the build
   shapes whose newest measured receipt, judged on H or an ancestor of it, failed at the key the
   shape has at H (`gate_ledger.py`, "Build shapes"). A unit whose key at B is the failing key fails
   at B's inputs: it is printed RED@BASE, and no member is suspected of it.
2. **Culprit by key.** Each member m is merged alone on B, as a commit object (`git merge-tree
   --write-tree`, `git commit-tree`; no checkout, no ref). m is a suspect of a red unit U when U's key
   at B+m differs from its key at B. A key is a digest of what the unit reads, so a member that
   moves no red unit's key changes none of its inputs. A member that does not merge on B alone (it
   needs another member first) is a suspect of every red unit.
3. **The clean candidate**: B with every member that is a suspect of no red unit, merged in batch
   order (one that conflicts there joins the suspects). Each red unit's key at it is read: B's key is
   green by B's admission; a key with a pass is inherited; the failing key is red with no run (the
   clean members carry it together, which no content key should allow; the plan then halves the clean
   members); any other key is to run. The candidate is an ordinary branch: the commands printed make
   it with `git merge` and `git cherry-pick`, the tree they must give is printed, and
   `verify-once.sh` on it runs only what has no pass at its keys.
4. **Bisection.** Where more than one member is suspected, the next candidate is the clean one with
   the first half of the suspects, in batch order, judged the same way; where one is, it is the
   culprit. The halving is sound for a unit whose base is green and that no later suspect moves
   again (RFC 0001 6.3, item 2); elsewhere the order is a guess and the run decides.

The candidates' commits are made with a fixed identity and the head's commit date, so the same batch
gives the same commits, and nothing refers to them: `git gc` removes them.

Usage:
    python3 scripts/lib/batch_bisect.py plan --base origin/main --head HEAD [--json]
    python3 scripts/lib/batch_bisect.py --selftest

Exit: 0 no unit is red at the head; 1 a plan of a red batch was printed; 2 usage, a base that is not
an ancestor of the head, or a tree the planners could not read.
"""

from __future__ import annotations

import argparse
import json
import shlex
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Protocol

sys.path.insert(0, str(Path(__file__).resolve().parent))

SAY = "batch-bisect:"
#: Who the candidates' commits name: no person made them.
IDENTITY = {"GIT_AUTHOR_NAME": "batch-bisect", "GIT_AUTHOR_EMAIL": "batch-bisect@invalid",
            "GIT_COMMITTER_NAME": "batch-bisect", "GIT_COMMITTER_EMAIL": "batch-bisect@invalid"}


class BisectError(Exception):
    """A batch this cannot read: its sentence is the reason, never a traceback."""


@dataclass(frozen=True)
class Member:
    sha: str  # the commit of the batch's first-parent line that brought it
    tip: str  # what is merged: a merge's second parent, or the commit itself
    parent: str  # the first parent of sha
    merge: bool
    subject: str

    def command(self) -> list[str]:
        """The command that brings it onto a branch at the candidate before it."""
        return ["git", "merge", "--no-ff", "--no-edit", self.tip] if self.merge else ["git", "cherry-pick", self.sha]


@dataclass(frozen=True)
class Unit:
    kind: str  # "lane" or "shape"
    name: str
    failing: str  # its key at the head, where it stands failed
    spec: dict | None = field(default=None, compare=False, hash=False)  # what a shape's key is made of


class Keys(Protocol):
    def red(self, head: str) -> list[Unit]: ...

    def key(self, unit: Unit, commit: str) -> str: ...

    def passed(self, unit: Unit, key: str) -> bool: ...


class Repo:
    """The batch's commits and its candidates, as git makes them."""

    def __init__(self, root: Path, config: list[str] | None = None) -> None:
        self.root = root
        self.config = config or []

    def git(self, *args: str, env: dict[str, str] | None = None, check: bool = True) -> subprocess.CompletedProcess:
        import os

        run = subprocess.run(["git", "-C", str(self.root), *self.config, *args], capture_output=True, text=True,
                             env={**os.environ, **env} if env else None)
        if check and run.returncode != 0:
            raise BisectError(f"git {' '.join(args)} ended {run.returncode}: {run.stderr.strip()}")
        return run

    def resolve(self, rev: str) -> str:
        return self.git("rev-parse", "--verify", "--quiet", f"{rev}^{{commit}}").stdout.strip()

    def members(self, base: str, head: str) -> list[Member]:
        if self.git("merge-base", "--is-ancestor", base, head, check=False).returncode != 0:
            raise BisectError(f"the base {base[:12]} is not an ancestor of the head {head[:12]}: no batch")
        out: list[Member] = []
        log = self.git("log", "--first-parent", "--reverse", "--format=%H%x00%P%x00%s", f"{base}..{head}").stdout
        for line in log.splitlines():
            sha, parents, subject = line.split("\0", 2)
            ps = parents.split()
            out.append(Member(sha, ps[1] if len(ps) > 1 else sha, ps[0], len(ps) > 1, subject))
        return out

    def candidate(self, base: str, members: list[Member], date: str) -> tuple[str | None, Member | None]:
        """(the commit of `base` with `members` merged in order, None) or (None, the first that
        conflicts)."""
        env = {**IDENTITY, "GIT_AUTHOR_DATE": date, "GIT_COMMITTER_DATE": date}
        cur = base
        for m in members:
            args = ["merge-tree", "--write-tree", "--no-messages"]
            args += [cur, m.tip] if m.merge else ["--merge-base", m.parent, cur, m.sha]
            run = self.git(*args, check=False)
            if run.returncode == 1:
                return None, m
            if run.returncode != 0:
                raise BisectError(f"git merge-tree of {m.sha[:12]} ended {run.returncode}: {run.stderr.strip()}")
            tree = run.stdout.split()[0]
            parents = ["-p", cur] + (["-p", m.tip] if m.merge else [])
            cur = self.git("commit-tree", tree, *parents, "-m", f"batch-bisect candidate: {m.subject}",
                           env=env).stdout.strip()
        return cur, None

    def tree(self, commit: str) -> str:
        return self.git("rev-parse", f"{commit}^{{tree}}").stdout.strip()

    def date(self, commit: str) -> str:
        return self.git("log", "-1", "--format=%cI", commit).stdout.strip()


#: What a red unit's key at a candidate says of it.
STATES = ("base", "inherited", "run", "red")


def judge(unit: Unit, key: str, at_base: str, passed: bool) -> str:
    if key == at_base:
        return "base"
    if key == unit.failing:
        return "red"
    return "inherited" if passed else "run"


@dataclass
class Candidate:
    members: list[Member]
    commit: str
    tree: str
    states: dict[str, tuple[str, str]]  # unit name -> (state, key)

    def red(self) -> list[str]:
        return [n for n, (s, _) in self.states.items() if s == "red"]


@dataclass
class Plan:
    base: str
    head: str
    members: list[Member]
    red: list[Unit]
    red_at_base: list[Unit] = field(default_factory=list)
    suspects: dict[str, list[tuple[Member, str]]] = field(default_factory=dict)
    conflicts: list[Member] = field(default_factory=list)
    clean: Candidate | None = None
    next: Candidate | None = None
    next_why: str = ""
    culprit: Member | None = None


def _candidate(repo: Repo, keys: Keys, base: str, members: list[Member], red: list[Unit], at_base: dict[str, str],
               date: str) -> tuple[Candidate | None, Member | None]:
    commit, bad = repo.candidate(base, members, date)
    if commit is None:
        return None, bad
    states: dict[str, tuple[str, str]] = {}
    for u in red:
        k = keys.key(u, commit)
        states[u.name] = (judge(u, k, at_base[u.name], keys.passed(u, k)), k)
    return Candidate(list(members), commit, repo.tree(commit), states), None


def bisect(repo: Repo, keys: Keys, base_rev: str, head_rev: str) -> Plan:
    base, head = repo.resolve(base_rev), repo.resolve(head_rev)
    if not base or not head:
        raise BisectError(f"{base_rev if not base else head_rev} names no commit")
    members = repo.members(base, head)
    plan = Plan(base, head, members, [])
    date = repo.date(head)
    at_base: dict[str, str] = {}
    for u in keys.red(head):
        at_base[u.name] = keys.key(u, base)
        (plan.red_at_base if at_base[u.name] == u.failing else plan.red).append(u)
    if not plan.red:
        return plan
    plan.suspects = {u.name: [] for u in plan.red}
    for m in members:
        commit, _bad = repo.candidate(base, [m], date)
        if commit is None:
            plan.conflicts.append(m)
            continue
        for u in plan.red:
            k = keys.key(u, commit)
            if k != at_base[u.name]:
                plan.suspects[u.name].append((m, k))
    suspected = {m.sha for moved in plan.suspects.values() for m, _ in moved} | {m.sha for m in plan.conflicts}
    clean = [m for m in members if m.sha not in suspected]
    while True:
        cand, bad = _candidate(repo, keys, base, clean, plan.red, at_base, date)
        if cand is not None:
            break
        assert bad is not None
        # It merges on B alone but not after the clean members before it: their order matters.
        plan.conflicts.append(bad)
        suspected.add(bad.sha)
        clean = [m for m in clean if m.sha != bad.sha]
    plan.clean = cand
    ordered = [m for m in members if m.sha in suspected]
    if cand.red() and len(clean) > 1:
        half = clean[: len(clean) // 2]
        plan.next, _ = _candidate(repo, keys, base, half, plan.red, at_base, date)
        plan.next_why = (f"the clean members carry {', '.join(cand.red())} together; the first half of them "
                         f"({len(half)} of {len(clean)})")
    elif len(ordered) > 1:
        half = ordered[: len(ordered) // 2]
        chosen = {m.sha for m in clean} | {m.sha for m in half}
        plan.next, bad = _candidate(repo, keys, base, [m for m in members if m.sha in chosen], plan.red, at_base, date)
        plan.next_why = (f"the clean members and the first half of the suspects ({len(half)} of {len(ordered)})"
                         if plan.next is not None else f"{bad.sha[:12] if bad else '?'} does not merge there")
    elif len(ordered) == 1:
        plan.culprit = ordered[0]
    return plan


def _cand_lines(name: str, cand: Candidate, base: str, units: list[Unit]) -> list[str]:
    lines = [f"{name:10} {len(cand.members)} member(s): commit {cand.commit[:12]}, tree {cand.tree[:12]}"]
    for u in units:
        state, key = cand.states[u.name]
        lines.append(f"             {u.kind} {u.name}: {state} (key {key[:12]})")
    return lines


def commands(plan: Plan, cand: Candidate, branch: str) -> list[list[str]]:
    """What makes `cand` a branch, judges it and lands it."""
    return ([["git", "switch", "-c", branch, plan.base]] + [m.command() for m in cand.members]
            + [["bash", "scripts/verify-once.sh"], ["bash", "scripts/land.sh"]])


def render(plan: Plan) -> list[str]:
    lines = [f"{SAY} base {plan.base[:12]}, head {plan.head[:12]}: {len(plan.members)} member(s), "
             f"{len(plan.red)} red unit(s) the batch brought, {len(plan.red_at_base)} red at the base"]
    for u in plan.red:
        lines.append(f"RED        {u.kind} {u.name} (key {u.failing[:12]} at the head)")
    for u in plan.red_at_base:
        lines.append(f"RED@BASE   {u.kind} {u.name}: its key at the base is the failing key; no member brought it")
    for m in plan.members:
        lines.append(f"MEMBER     {m.sha[:12]} {m.subject}" + (f" (merge of {m.tip[:12]})" if m.merge else ""))
    for name, moved in plan.suspects.items():
        for m, key in moved:
            lines.append(f"SUSPECT    {m.sha[:12]} moves {name} to key {key[:12]}")
    for m in plan.conflicts:
        lines.append(f"CONFLICT   {m.sha[:12]} does not merge there alone; a suspect of every red unit")
    if plan.clean is not None:
        lines += _cand_lines("CLEAN", plan.clean, plan.base, plan.red)
        branch = f"batch-clean-{plan.head[:12]}"
        lines.append(f"{SAY} to judge and land the clean candidate (its tree must be {plan.clean.tree}):")
        lines += ["  " + shlex.join(c) for c in commands(plan, plan.clean, branch)]
    if plan.next is not None:
        lines.append(f"{SAY} next: {plan.next_why}")
        lines += _cand_lines("NEXT", plan.next, plan.base, plan.red)
    elif plan.next_why:
        lines.append(f"{SAY} no next candidate: {plan.next_why}")
    if plan.culprit is not None:
        lines.append(f"CULPRIT    {plan.culprit.sha[:12]} {plan.culprit.subject}: the one member suspected")
    return lines


def to_json(plan: Plan) -> dict:
    def cand(c: Candidate | None) -> dict | None:
        return None if c is None else {"members": [m.sha for m in c.members], "commit": c.commit, "tree": c.tree,
                                       "states": {n: {"state": s, "key": k} for n, (s, k) in c.states.items()}}

    return {"base": plan.base, "head": plan.head, "members": [m.__dict__ for m in plan.members],
            "red": [{"kind": u.kind, "name": u.name, "key": u.failing} for u in plan.red],
            "red_at_base": [u.name for u in plan.red_at_base],
            "suspects": {n: [{"member": m.sha, "key": k} for m, k in moved] for n, moved in plan.suspects.items()},
            "conflicts": [m.sha for m in plan.conflicts], "clean": cand(plan.clean), "next": cand(plan.next),
            "culprit": plan.culprit.sha if plan.culprit else None}


class LedgerKeys:
    """The red units and their keys from the clone's receipt store and the planners that make keys."""

    def __init__(self, root: Path) -> None:
        import gate_ledger
        import lane_digest
        import preflight_shapes

        self.root = root
        self.ledger = gate_ledger
        self.lane_digest = lane_digest
        self.runner = preflight_shapes.RUNNER
        self.provider = gate_ledger.LaneDigest(root)

    def _stands(self, records: list[dict]) -> str | None:
        measured = [r for r in records if r.get("verdict") in ("pass", "fail")]
        return self.ledger.standing(self.ledger.verdicts_of(measured))

    def red(self, head: str) -> list[Unit]:
        out: list[Unit] = []
        for lane in self.provider.lanes(head):
            digest = self.provider.digest(head, lane["id"])
            if self._stands(self.ledger.receipts(self.root, lane["id"], digest)) == "fail":
                out.append(Unit("lane", lane["id"], digest))
        shapes = self.ledger.store_root(self.root) / self.ledger.SHAPES_DIR
        seen: set[str] = set()
        for directory in sorted(p for p in shapes.glob("*/*") if p.is_dir()) if shapes.is_dir() else []:
            records = self.ledger.shape_receipts(self.root, directory.name)
            measured = [r for r in records if r.get("verdict") in ("pass", "fail")]
            if not measured or self._stands(records) != "fail" or measured[-1]["name"] in seen:
                continue
            last = measured[-1]
            if not isinstance(last.get("commit"), str) or not self.ledger.is_ancestor(self.root, last["commit"], head):
                continue
            unit = Unit("shape", last["name"], directory.name,
                        {"build": last.get("build"), "argv": last.get("argv"), "channel": last.get("channel")})
            if self.key(unit, head) == directory.name:
                seen.add(unit.name)
                out.append(unit)
        return out

    def key(self, unit: Unit, commit: str) -> str:
        try:
            if unit.kind == "lane":
                return self.provider.digest(commit, unit.name)
            spec = unit.spec or {}
            build = {k: tuple(v) if isinstance(v, list) else v for k, v in (spec.get("build") or {}).items()}
            return self.lane_digest.build_digest(self.root, commit, self.lane_digest.Call(**build),
                                                 argv=list(spec.get("argv") or []), runner=self.runner,
                                                 channel=spec.get("channel"))
        except (self.ledger.LedgerError, self.lane_digest.DigestError, self.lane_digest.GitError, TypeError) as err:
            # A unit the commit has no key for (a lane it does not declare, a record of an older
            # form) differs from every key it has elsewhere.
            return f"absent: {err}"

    def passed(self, unit: Unit, key: str) -> bool:
        records = (self.ledger.receipts(self.root, unit.name, key) if unit.kind == "lane"
                   else self.ledger.shape_receipts(self.root, key))
        return self._stands(records) == "pass"


# -- the selftest ----------------------------------------------------------------------------------


class FakeKeys:
    """Units that each read the blobs of some paths: a key is the list of those blobs at a commit,
    or what `rule` makes of the commit."""

    def __init__(self, repo: Repo, reads: dict[str, list[str]], red: list[str], head: str,
                 rules: dict[str, object] | None = None, passes: set[tuple[str, str]] | None = None) -> None:
        self.repo, self.reads, self.rules, self.passes = repo, reads, rules or {}, passes or set()
        self.names = red
        self.head = head

    def key(self, unit: Unit, commit: str) -> str:
        rule = self.rules.get(unit.name)
        if rule is not None:
            return rule(commit)  # type: ignore[operator]
        return ",".join(self.repo.git("rev-parse", f"{commit}:{p}").stdout.strip() for p in self.reads[unit.name])

    def red(self, head: str) -> list[Unit]:
        return [Unit("lane", n, self.key(Unit("lane", n, ""), head)) for n in self.names]

    def passed(self, unit: Unit, key: str) -> bool:
        return (unit.name, key) in self.passes


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"batch_bisect selftest: {name}: {detail}")
        cases += 1

    config = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c",
              "core.hooksPath=/dev/null", "-c", "init.defaultBranch=main", "-c", "merge.conflictStyle=merge"]
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        repo = Repo(root, config)
        repo.git("init", "-q")

        def put(path: str, text: str, message: str) -> str:
            (root / path).write_text(text, encoding="utf-8")
            repo.git("add", path)
            repo.git("commit", "-q", "-m", message)
            return repo.resolve("HEAD")

        for name in ("a", "b", "c", "d", "z"):
            (root / f"{name}.txt").write_text("0\n", encoding="utf-8")
        repo.git("add", "-A")
        repo.git("commit", "-q", "-m", "base")
        base = repo.resolve("HEAD")
        branches = {"m1": [("a.txt", "1\n"), ("z2.txt", "x\n")], "m2": [("b.txt", "1\n")], "m3": [("c.txt", "1\n")]}
        for branch, edits in branches.items():
            repo.git("checkout", "-q", "-b", branch, base)
            for path, text in edits:
                put(path, text, f"{branch} {path}")
        repo.git("checkout", "-q", "-b", "batch", base)
        for branch in branches:
            repo.git("merge", "-q", "--no-ff", "--no-edit", branch)
        mid = put("d.txt", "1\n", "direct d")
        # It edits what m1 brought, so it does not apply to the base alone.
        head = put("a.txt", "2\n", "direct a")
        tips = {b: repo.resolve(b) for b in branches}

        members = repo.members(base, head)
        # Red when the members are read off every commit of the range (m1's own two commits), or a
        # commit of the line is read as a merge.
        expect("the members are the first-parent line's merges and commits, in order",
               [(m.merge, m.tip) for m in members] == [(True, tips["m1"]), (True, tips["m2"]), (True, tips["m3"]),
                                                      (False, members[3].sha), (False, head)], members)
        try:
            repo.members(head, base)
            expect("a base that is not an ancestor of the head is refused", False)
        except BisectError:
            expect("a base that is not an ancestor of the head is refused", True)

        reads = {"A": ["a.txt"], "C": ["c.txt"], "Z": ["z.txt"], "B": ["b.txt"]}
        plan = bisect(repo, FakeKeys(repo, reads, ["C"], mid), base, mid)
        # Red when a member that moves no red unit is suspected, or the one that does is not.
        expect("the member that moves a red unit's key is its only suspect",
               [m.tip for m, _ in plan.suspects["C"]] == [tips["m3"]] and plan.culprit is not None
               and plan.culprit.tip == tips["m3"] and plan.conflicts == [], (plan.suspects, plan.conflicts))
        clean = plan.clean
        expect("the clean candidate holds every other member, and the red unit is green there by the base",
               clean is not None
               and [m.sha for m in clean.members] == [m.sha for m in members[:4] if m.tip != tips["m3"]]
               and clean.states["C"][0] == "base", clean)
        # Red when the printed commands make another tree than the one the plan keyed.
        assert clean is not None
        for cmd in commands(plan, clean, "made")[:-2]:
            repo.git(*cmd[1:])
        expect("the commands printed make the clean candidate's tree", repo.tree("HEAD") == clean.tree,
               (repo.tree("HEAD"), clean.tree))
        repo.git("checkout", "-q", "batch")
        again = bisect(repo, FakeKeys(repo, reads, ["C"], mid), base, mid)
        expect("the same batch gives the same candidate commits", again.clean is not None
               and again.clean.commit == clean.commit)

        plan = bisect(repo, FakeKeys(repo, reads, ["A"], head), base, head)
        # Red when a member that needs another first is merged alone, or left among the clean.
        expect("a member that does not merge on the base alone is a suspect of every red unit",
               [m.sha for m in plan.conflicts] == [head] and [m.tip for m, _ in plan.suspects["A"]] == [tips["m1"]]
               and plan.culprit is None, (plan.conflicts, plan.suspects))
        nxt = plan.next
        # Red when the halving takes the second half, or drops the clean members.
        expect("the next candidate is the clean members and the first half of the suspects",
               nxt is not None and tips["m1"] in [m.tip for m in nxt.members] and head not in [m.sha for m in nxt.members]
               and nxt.states["A"][0] == "run" and "first half of the suspects (1 of 2)" in plan.next_why,
               (nxt, plan.next_why))

        plan = bisect(repo, FakeKeys(repo, reads, ["Z"], head), base, head)
        # Red when a unit failing at the base's own inputs is blamed on a member.
        expect("a unit whose key at the base is the failing key is red at the base, and no member's",
               [u.name for u in plan.red_at_base] == ["Z"] and plan.red == [] and plan.clean is None)
        expect("a batch with no red unit has no plan", bisect(repo, FakeKeys(repo, reads, [], head), base, head).red == [])

        def both(commit: str) -> str:
            moved = [repo.git("rev-parse", f"{commit}:{p}").stdout.strip() != repo.git("rev-parse", f"{base}:{p}").stdout.strip()
                     for p in ("b.txt", "d.txt")]
            return "both" if all(moved) else "one"

        plan = bisect(repo, FakeKeys(repo, reads, ["X"], head, rules={"X": both}), base, head)
        # Red when a key the clean members make together is read as green: no run judged it.
        expect("a failing key the clean members carry together is red, and the clean members are halved",
               plan.clean is not None and plan.clean.states["X"][0] == "red" and plan.next is not None
               and len(plan.next.members) == len(members) // 2 and "together" in plan.next_why,
               (plan.clean, plan.next_why))

        u = Unit("lane", "U", "f")
        # Red when a key with a pass is run again, or a key with none is inherited.
        expect("a candidate's key reads as the base's, inherited, red or to run",
               [judge(u, "b", "b", False), judge(u, "k", "b", True), judge(u, "f", "b", True), judge(u, "k", "b", False)]
               == ["base", "inherited", "red", "run"])
        lines = render(bisect(repo, FakeKeys(repo, reads, ["C"], mid), base, mid))
        expect("the plan names the commands that judge and land the clean candidate",
               any(line.strip() == "bash scripts/land.sh" for line in lines)
               and any(line.startswith("CULPRIT") for line in lines), lines)
    print(f"batch_bisect selftest: {cases} cases pass")
    return 0


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if args == ["--selftest"]:
        return selftest()
    ap = argparse.ArgumentParser(prog="batch_bisect.py", description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("plan")
    p.add_argument("--base", default="origin/main")
    p.add_argument("--head", default="HEAD")
    p.add_argument("--json", action="store_true")
    ns = ap.parse_args(args)
    root = Path(subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True,
                               check=True).stdout.strip())
    try:
        import gate_ledger

        keys = LedgerKeys(root)
        plan = bisect(Repo(root), keys, ns.base, ns.head)
    except (BisectError, gate_ledger.LedgerError) as err:
        print(f"{SAY} {err}", file=sys.stderr)
        return 2
    print(json.dumps(to_json(plan), indent=1) if ns.json else "\n".join(render(plan)))
    return 1 if plan.red else 0


if __name__ == "__main__":
    sys.exit(main())
