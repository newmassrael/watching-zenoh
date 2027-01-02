#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4392 (no register item) -- lane commits merged onto an integration branch at once, judged as the landing
judges them. The citation is the round of the landing queue whose merge and gates this asks.

    bash scripts/int-merge.sh <ref> <sha>...
    python3 -I -B scripts/lib/int_merge.py --selftest

Nothing here is a second way to merge or to judge:

  1. each commit not already in `<ref>` is merged onto it in order as the integrator merges
     (`land_preflight.merging`), in a checkout of its own (`git_tree.checkout_apart`), so no tree
     anyone works in is touched. A conflict stops the call before anything is judged and moves nothing.
     A generated path the landing would derive again is a conflict here: nothing derives it on this branch.
  2. the result is judged once: the static gates `land_preflight.py --tip` asks of it against
     origin/main (`run_check`), and, where they pass, the builds pre-push gate 1p waits for from where it
     left origin/main (`land_compiles.asked_of`, run by `leg_forms.bx_run` in the set `land-compiles`).
     Not `bx --checks land-compiles --at` bare, whose plan is the set asked after a landing.
  3. where it is red, the failing gates and builds alone are asked of `<ref>` itself (red there, no commit
     is blamed) and then by halves of the merged commits; the first red commit is left out, with those that
     hold it, the rest are merged again, and the whole is judged again.
  4. `<ref>` moves, by compare-and-swap, only to a commit whose own whole judgment passed.

A build no machine measured and a gate that did not judge are neither red nor green: nothing moves.

Output: one line a commit on stdout, `int-merge: sha=<12> result=<word> ...`, then the ref's line; everything
else goes to stderr. result is merged, contained, conflict (files=), red (unit=), skipped (why=) or
unjudged. Exit: 0 every commit is in the ref; 1 one is not; 2 refused or not judged.
"""

from __future__ import annotations

import contextlib
import fcntl
import io
import os
import shutil
import sys
import tempfile
import time
from pathlib import Path
from typing import Callable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import land_compiles  # noqa: E402
import land_preflight as preflight  # noqa: E402
import leg_forms  # noqa: E402
from git_tree import (  # noqa: E402
    Fixture,
    GitError,
    checkout_apart,
    common_dir_of,
    git,
    scope_env,
    scratch_objects,
    temporaries_passing,
)
from merge_keeps_parents_gate import checkout_land_merges  # noqa: E402

EXIT_OK, EXIT_RED, EXIT_REFUSED = 0, 1, 2
#: Held while a call runs, below the clone's common git directory.
LOCK = "wz-int-merge.lock"
#: The ref that keeps the commits being judged from a collection; gone when the call ends.
HELD_REF = "refs/wz-int-merge/candidate"
#: What a build's name begins with (`leg_forms.Form.unit_id` of a plain form); every other red name is the gates'.
BUILD = f"{leg_forms.COMPILE_UNIT}:"


class Refused(Exception):
    """The call cannot be made."""


class Unjudged(Exception):
    """No answer, red or green, was given."""


def _text(root: Path, *args: str) -> str:
    return git(root, *args).decode("utf-8", "replace").strip()


class Step(NamedTuple):
    """What the merge of one commit came to: `word` is merged, contained or conflict."""

    sha: str
    word: str
    commit: str = ""
    files: tuple[str, ...] = ()


def publish(root: Path, at: Path) -> None:
    """The objects the scope of `at` wrote, put into the clone's store."""
    made = Path(scope_env(at)["GIT_OBJECT_DIRECTORY"])
    store = Path(_text(root, "rev-parse", "--path-format=absolute", "--git-path", "objects"))
    for one in made.rglob("*"):
        to = store / one.relative_to(made)
        if one.is_file() and not to.exists():
            to.parent.mkdir(parents=True, exist_ok=True)
            part = to.with_name(f"{to.name}.int-merge")
            shutil.copyfile(one, part)
            os.replace(part, to)


def stack(root: Path, tip: str, shas: list[str], within: float = preflight.ENDS_SECS) -> list[Step]:
    """`shas` merged onto `tip` in order, ending at the first that conflicts. The commits are in the clone."""
    steps: list[Step] = []
    with tempfile.TemporaryDirectory(prefix="wz-int-merge-", ignore_cleanup_errors=True) as held:
        at = Path(held, "tree")
        checkout_apart(root, tip, at)
        taken: set[str] = set()
        with scratch_objects(at):
            merge = preflight.merging(at, tip, checkout_land_merges(at), time.monotonic() + within * max(1, len(shas)),
                                      time.monotonic, {}, taken)
            for sha in shas:
                if preflight._is_ancestor(at, sha, tip):
                    steps.append(Step(sha, "contained"))
                    continue
                taken.clear()
                tree, conflicted = merge(tip, sha)
                if conflicted or taken:
                    steps.append(Step(sha, "conflict", files=tuple(sorted(conflicted | taken))))
                    break
                tip = _text(at, "commit-tree", tree, "-p", tip, "-p", sha, "-m", f"Merge commit '{sha[:11]}' into HEAD")
                steps.append(Step(sha, "merged", tip))
            publish(root, at)
    return steps


class Checks:
    """What is red of a commit: the landing's static gates and the builds it waits for, each by its name."""

    def __init__(self, root: Path, run: Callable[..., leg_forms.Ran] = leg_forms.bx_run,
                 asked: Callable[..., object] = land_compiles.asked_of,
                 gates: Callable[..., int] = preflight.run_check) -> None:
        self.root, self.run, self.asked, self.gates = root, run, asked, gates

    def __call__(self, commit: str, only: set[str] | None = None) -> set[str]:
        """The names red at `commit`, of `only` where given. Unjudged where there is no answer."""
        red: set[str] = set()
        if only is None or any(not name.startswith(BUILD) for name in only):
            red = self._static(commit)
            if only is not None:
                red &= only
        # Builds take minutes: none is asked of what a gate refused already.
        if only is None and not red or only is not None and any(name.startswith(BUILD) for name in only):
            red |= self._builds(commit, only)
        return red

    def _static(self, commit: str) -> set[str]:
        names: list[str] = []
        code = self.gates(self.root, None, head=commit, base=preflight.BASE, reader=preflight.find_bx("bx-fleet"),
                          clock=time.monotonic, alone=True, tells=names.extend)
        if code == preflight.EXIT_OK:
            return set()
        if code == preflight.EXIT_FAIL and names:
            return set(names) - {"not-judged"}
        raise Unjudged(f"the static gates did not judge {commit[:12]} (rc {code})")

    def _builds(self, commit: str, only: set[str] | None) -> set[str]:
        base = _text(self.root, "merge-base", preflight.BASE, commit)
        asked = self.asked(self.root, base, commit)
        forms = [form for form in asked.asked() if only is None or form.unit_id() in only]
        if not forms:
            return set()
        print(f"int-merge: {len(forms)} build(s) of {commit[:12]}", file=sys.stderr, flush=True)
        ran = self.run(self.root, commit, [asked.line(form) for form in forms], door=land_compiles.DOOR)
        bad = leg_forms.failed([(n, form, 0) for n, form in enumerate(forms, 1)], ran)
        for _, form, error in bad:
            print(f"int-merge: {form.unit_id()} at {commit[:12]}: {error}", file=sys.stderr)
        if not bad and ran.status != 0:
            raise Unjudged(f"bx ended {ran.status} on the builds of {commit[:12]}, and none failed")
        return {form.unit_id() for _, form, _ in bad}


@contextlib.contextmanager
def alone(root: Path):
    """One call at a time in a clone."""
    path = common_dir_of(root) / LOCK
    with open(path, "a+", encoding="utf-8") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            lock.seek(0)
            raise Refused(f"another int-merge runs in this clone ({lock.read().strip() or 'no pid'}, {path})") from None
        lock.seek(0)
        lock.truncate()
        lock.write(f"pid {os.getpid()}\n")
        lock.flush()
        yield


def branch_of(root: Path, ref: str) -> str:
    """The branch `ref` names, which no checkout holds and which is not main."""
    full = ref if ref.startswith("refs/") else f"refs/heads/{ref}"
    if not full.startswith("refs/heads/"):
        raise Refused(f"{ref} is no branch")
    if full == f"refs/heads/{preflight.TARGET}":
        raise Refused(f"{preflight.TARGET} is moved by the landing queue alone (scripts/land.sh)")
    at = ""
    for line in _text(root, "worktree", "list", "--porcelain").splitlines():
        at = line.removeprefix("worktree ") if line.startswith("worktree ") else at
        if line == f"branch {full}":
            raise Refused(f"{full} is checked out at {at}, which would be left behind its branch")
    return full


def commit_of(root: Path, rev: str) -> str:
    try:
        return _text(root, "rev-parse", "--verify", "--end-of-options", f"{rev}^{{commit}}")
    except GitError:
        raise Refused(f"{rev} names no commit of this clone") from None


class Result(NamedTuple):
    sha: str
    word: str
    note: str = ""


def integrate(root: Path, old: str, shas: list[str], checks: Callable[..., set[str]],
              merge: Callable[..., list[Step]] = stack) -> tuple[str, list[Result]]:
    """The commit the ref is to move to (`old` where nowhere) and what became of each of `shas`."""
    out: dict[str, Result] = {}

    def held(commit: str) -> str:
        git(root, "update-ref", HELD_REF, commit)
        return commit

    def end(tip: str) -> tuple[str, list[Result]]:
        return tip, [out[sha] for sha in dict.fromkeys(shas)]

    def unmerged(left: list[str], word: str, note: str) -> tuple[str, list[Result]]:
        for sha in left:
            out.setdefault(sha, Result(sha, word, note))
        return end(old)

    left = list(dict.fromkeys(shas))
    first = True
    try:
        while True:
            steps = merge(root, old, left)
            if steps and steps[-1].word == "conflict":
                bad = steps[-1]
                out[bad.sha] = Result(bad.sha, "conflict", f"files={','.join(bad.files)}")
                if first:
                    return unmerged(left, "skipped", f"why=conflict-of-{bad.sha[:12]}")
                # Made by leaving a red commit out: this one is left out too, and the rest is judged.
                left = [sha for sha in left if sha != bad.sha]
                continue
            first = False
            merged = [step for step in steps if step.word == "merged"]
            done = [Result(step.sha, step.word) for step in steps]
            if not merged:
                out.update({r.sha: r for r in done})
                return end(old)
            tip = held(merged[-1].commit)
            red = checks(tip)
            if not red:
                out.update({r.sha: r for r in done})
                return end(tip)
            print(f"int-merge: red: {' '.join(sorted(red))}; asking which commit made it", file=sys.stderr, flush=True)
            stood = checks(old, red)
            if stood:
                return unmerged(left, "skipped", f"why=ref-red unit={','.join(sorted(stood))}")
            green, bad_at, seen = 0, len(merged), red
            while bad_at - green > 1:
                middle = (green + bad_at) // 2
                found = checks(held(merged[middle - 1].commit), red)
                if found:
                    bad_at, seen = middle, found
                else:
                    green = middle
            culprit = merged[bad_at - 1].sha
            out[culprit] = Result(culprit, "red", f"unit={','.join(sorted(seen))}")
            for sha in [s for s in left if s != culprit and preflight._is_ancestor(root, culprit, s)]:
                out[sha] = Result(sha, "skipped", f"why=holds-{culprit[:12]}")
            left = [sha for sha in left if sha not in out or out[sha].word not in ("red", "skipped")]
    # A merge or a judgment that could not be made or read (TookTooLong, land_compiles' Unread) is no answer.
    except (Unjudged, GitError, OSError, ValueError, KeyError) as err:
        print(f"int-merge: not judged: {err!r}", file=sys.stderr)
        return unmerged(left, "unjudged", "")


def lines_of(results: list[Result]) -> list[str]:
    return [f"int-merge: sha={r.sha[:12]} result={r.word}{' ' if r.note else ''}{r.note}" for r in results]


def run(root: Path, ref: str, revs: list[str], out, checks: Callable[..., set[str]] | None = None) -> int:
    try:
        with alone(root):
            full = branch_of(root, ref)
            old = commit_of(root, full)
            shas = [commit_of(root, rev) for rev in revs]
            try:
                tip, results = integrate(root, old, shas, checks or Checks(root))
            finally:
                git(root, "update-ref", "-d", HELD_REF)
            if tip != old:
                branch_of(root, full)
                try:
                    git(root, "update-ref", "-m", "int-merge", full, tip, old)
                except GitError as err:
                    raise Refused(f"{full} left {old[:12]} while this ran, so it is not moved: {err}") from None
    except (Refused, GitError, OSError) as err:
        print(f"int-merge: refused: {err}", file=out, flush=True)
        return EXIT_REFUSED
    for line in lines_of(results):
        print(line, file=out)
    print(f"int-merge: ref={full} old={old[:12]} new={tip[:12]} moved={'yes' if tip != old else 'no'}", file=out, flush=True)
    words = {r.word for r in results}
    if "unjudged" in words:
        return EXIT_REFUSED
    return EXIT_OK if words <= {"merged", "contained"} else EXIT_RED


# -- selftest -----------------------------------------------------------------------------------------------


def selftest() -> int:
    told: list[bool] = []

    def expect(what: str, ok: bool, got: object = "") -> None:
        told.append(ok)
        if not ok:
            print(f"int-merge selftest: FAIL {what}: {got!r}")

    with Fixture() as fx:
        root = fx.root
        for key in ("name", "email"):
            git(root, "config", f"user.{key}", "int-merge@invalid")
        start = fx.commit({"base.txt": "base\n"})
        git(root, "update-ref", "refs/remotes/origin/main", start)

        def lane(files: dict[str, str], on: str = start) -> str:
            git(root, "checkout", "-q", "--detach", "--force", on)
            return fx.commit(files)

        a, b, c = lane({"a.txt": "a\n"}), lane({"b.txt": "b\n"}), lane({"c.txt": "c\n"})
        bad, worse = lane({"bad.txt": "x\n"}), lane({"worse.txt": "x\n"})
        on_bad = lane({"d.txt": "d\n"}, bad)
        one, other = lane({"same.txt": "one\n"}), lane({"same.txt": "other\n"})
        git(root, "checkout", "-q", "--detach", "--force", start)
        asked: list[tuple[str, frozenset[str] | None]] = []

        def files_of(commit: str) -> set[str]:
            return set(_text(root, "ls-tree", "--name-only", commit).split())

        def checks(commit: str, only: set[str] | None = None) -> set[str]:
            asked.append((commit, None if only is None else frozenset(only)))
            red = {f"compile:{p[:-4]}" for p in files_of(commit) & {"bad.txt", "worse.txt"}}
            return red if only is None else red & only

        def went(revs: list[str], ref: str = "int", at: str = start, judge=checks) -> tuple[int, str, str]:
            git(root, "update-ref", "refs/heads/int", at)
            asked.clear()
            said = io.StringIO()
            with contextlib.redirect_stderr(io.StringIO()):
                code = run(root, ref, revs, said, judge)
            return code, said.getvalue(), _text(root, "rev-parse", "refs/heads/int")

        def word(said: str, sha: str) -> str:
            return next((line.split("result=")[1] for line in said.splitlines() if f"sha={sha[:12]}" in line), "")

        code, said, tip = went([a, b, c])
        expect("all green: the ref holds each, judged once",
               code == 0 and {"a.txt", "b.txt", "c.txt"} <= files_of(tip) and len(asked) == 1 and word(said, b) == "merged",
               (code, said, asked))
        code, said, after = went([a, b], at=tip)
        expect("what the ref holds is contained, and nothing is judged",
               code == 0 and after == tip and not asked and word(said, a) == "contained" and "moved=no" in said, (code, said))
        code, said, tip = went([on_bad, bad], at=start, judge=lambda *_: set())
        expect("one held through an earlier one is contained", code == 0 and word(said, bad) == "contained", said)
        code, said, tip = went([a, one, other, c])
        expect("RED: a conflict stops before any judgment and moves nothing",
               code == 1 and tip == start and not asked and word(said, other) == "conflict files=same.txt"
               and word(said, c).startswith("skipped") and word(said, a).startswith("skipped"), (code, said))
        code, said, tip = went([a, b, bad, c])
        expect("one red in the middle is named and the others merged",
               code == 1 and word(said, bad) == "red unit=compile:bad" and word(said, c) == "merged"
               and "bad.txt" not in files_of(tip) and {"a.txt", "b.txt", "c.txt"} <= files_of(tip), (code, said))
        expect("the ref moved to a commit that was judged whole", (tip, None) in asked, asked)
        code, said, tip = went([worse, a, bad, b])
        expect("two reds are each named",
               code == 1 and word(said, bad).startswith("red") and word(said, worse).startswith("red")
               and {"a.txt", "b.txt"} <= files_of(tip) and not {"bad.txt", "worse.txt"} & files_of(tip), (code, said))
        code, said, tip = went([a, bad, on_bad, b])
        expect("one that holds the red commit is left out with it",
               code == 1 and word(said, on_bad) == f"skipped why=holds-{bad[:12]}" and "d.txt" not in files_of(tip)
               and "b.txt" in files_of(tip), (code, said))
        code, said, tip = went([a, b], at=bad)
        expect("RED: a ref red already blames no commit",
               code == 1 and tip == bad and word(said, a) == "skipped why=ref-red unit=compile:bad", (code, said))

        def unread(*_: object) -> object:
            raise ValueError("no tree to read")

        clean = lambda *_, **__: preflight.EXIT_OK
        code, said, tip = went([a], judge=Checks(root, asked=unread, gates=clean))
        expect("RED: builds that cannot be read are no answer", code == 2 and tip == start and word(said, a) == "unjudged",
               (code, said))

        def silent(commit: str, only: set[str] | None = None) -> set[str]:
            raise Unjudged("no machine")

        code, said, tip = went([a], judge=silent)
        expect("RED: no answer is not green", code == 2 and tip == start and word(said, a) == "unjudged", (code, said))

        def races(commit: str, only: set[str] | None = None) -> set[str]:
            git(root, "update-ref", "refs/heads/int", c)
            return set()

        code, said, tip = went([a], judge=races)
        expect("RED: a ref moved meanwhile is left where it is", code == 2 and tip == c and "while this ran" in said, (code, said))
        expect("the ref that held the candidates is gone", not _text(root, "for-each-ref", "refs/wz-int-merge"))
        with alone(root):
            code, said, tip = went([a])
        expect("RED: a second call is refused", code == 2 and "another int-merge" in said and tip == start, (code, said))
        code, said, _ = went([a], ref="main")
        expect("RED: main is refused", code == 2 and "landing queue" in said, said)
        code, said, _ = went(["0" * 40])
        expect("RED: a name of no commit is refused", code == 2 and "names no commit" in said, said)
        git(root, "update-ref", "refs/heads/busy", start)
        with tempfile.TemporaryDirectory(prefix="wz-int-merge-busy-") as held:
            git(root, "worktree", "add", "-q", str(Path(held, "w")), "busy")
            code, said, _ = went([a], ref="busy")
            expect("RED: a branch a worktree holds is refused", code == 2 and "checked out at" in said, said)
            git(root, "worktree", "remove", "--force", str(Path(held, "w")))

        # A file a derive of the landing writes: git's merge of it conflicts, the integrator keeps one side and
        # derives it again, and nothing does on this branch.
        derives = fx.commit({"bx.toml": '[land]\nderive = ["gen"]\n\n[actions.gen]\ninputs = ["src.txt"]\n'
                                        'outputs = ["out/**"]\n', "out/made.txt": "0\n"})
        mine, theirs = lane({"out/made.txt": "1\n"}, derives), lane({"out/made.txt": "2\n"}, derives)
        git(root, "checkout", "-q", "--detach", "--force", start)
        code, said, tip = went([mine, theirs], at=derives)
        expect("RED: a derived file two commits wrote is a conflict here",
               code == 1 and tip == derives and word(said, theirs) == "conflict files=out/made.txt", (code, said))

        # The real judgment, over stand-ins for the gates and for bx.
        sent: list[tuple[str, list[str], tuple[str, ...]]] = []
        forms = [leg_forms.Form("", "k", name, (), lint=False, plain=True) for name in ("one", "two")]

        class Range:
            def asked(self) -> list[leg_forms.Form]:
                return forms

            def line(self, form: leg_forms.Form) -> dict:
                return {"name": form.unit_id()}

        def real(gate_code: int, gate_names: list[str], status: int, exits: dict[str, int], only=None):
            def gates(_root, _bx, *, tells, alone, head, **_rest) -> int:
                tells(gate_names)
                return gate_code

            def bx(_root, commit, units, door):
                sent.append((commit, [u["name"] for u in units], door))
                return leg_forms.Ran(status, {u["name"]: {"exit": exits.get(u["name"], 0)} for u in units}, {})

            sent.clear()
            try:
                with contextlib.redirect_stderr(io.StringIO()):
                    return Checks(root, bx, lambda *_: Range(), gates)(a, only)
            except Unjudged:
                return "unjudged"

        u1, u2 = (form.unit_id() for form in forms)
        got = real(0, [], 0, {})
        expect("the builds are asked of the commit in the landing's set", got == set() and sent == [(a, [u1, u2], land_compiles.DOOR)], (got, sent))
        got = real(1, ["gate:rows"], 0, {})
        expect("RED: a refusing gate is named and no build is asked", got == {"gate:rows"} and not sent, (got, sent))
        got = real(0, [], 1, {u2: 101})
        expect("RED: a failed build is named", got == {u2}, got)
        got = real(0, [], 1, {u2: 101}, only={u2})
        expect("a half is asked only what failed", got == {u2} and sent[0][1] == [u2], (got, sent))
        expect("a build no machine measured is no answer", real(0, [], 2, {}) == "unjudged")
        expect("nor is a gate that did not judge", real(2, ["not-judged"], 0, {}) == "unjudged")

    print(f"int-merge selftest: {sum(told)}/{len(told)} arm(s) pass")
    return EXIT_OK if all(told) else 1


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        with temporaries_passing("wz-int-merge-"):
            return selftest()
    if len(argv) < 2 or argv[0].startswith("-"):
        print("usage: int-merge.sh <ref> <sha>... | int_merge.py --selftest", file=sys.stderr)
        return EXIT_REFUSED
    root = Path(_text(Path.cwd(), "rev-parse", "--show-toplevel"))
    # Every other writer, bx and the gates among them, writes to stderr; stdout holds the summary alone.
    sys.stdout.flush()
    with os.fdopen(os.dup(1), "w", encoding="utf-8") as out:
        os.dup2(2, 1)
        return run(root, argv[0], argv[1:], out)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
